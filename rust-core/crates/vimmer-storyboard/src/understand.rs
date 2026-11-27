//! "分析素材": a model describes one media file of a project (`docs/P3-接口约定.md` sections 2
//! and 3) through the Python helper `scripts/understand_media.py`, one file per request.
//!
//! - [`plan`] decides what would be sent for an entry (or why nothing is), with no file read
//!   and no network: the frame count and times ([`vimmer_media::frame_count`]), the image sizes,
//!   the transcript part. [`estimate`] prices a set of plans for a model.
//! - [`frames`] makes the JPEGs with ffmpeg (from the proxy when there is one), [`request`]
//!   builds the helper's request — everything that is sent and nothing else: the file's base
//!   name, kind, length, size, sound flag, the frames, the transcript; no path, no project name,
//!   no other file — and [`describe`] runs the helper.
//! - [`to_understanding`] turns the reply into the `media.json` field, checking it once more.
//!
//! **How the estimate counts.** Images: about one token per 750 pixels of the image as sent
//! (`ceil(w × h / 750)`, the API's published rule; a 768×432 frame ≈ 443 tokens). Text: the
//! fixed instructions and schema ([`PROMPT_TOKENS`]), a label per frame, the facts, and the
//! transcript at one token per CJK character and one per four other characters. Output: a
//! fixed allowance per kind ([`OUTPUT_TOKENS_VIDEO`] …) covering the JSON and the low-effort
//! thinking. The instructions are written to the prompt cache once per request (+25 % on those
//! tokens) — the estimate assumes no cache hits, so it errs high. The allowances were checked
//! against real calls (see `docs/P3-1-素材理解-报告.md`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use vimmer_media::{
    fit_long_edge, frame_args, frame_count, frame_times, rough_tokens, run_limited, Limits, ManifestEntry,
    MediaError, Quality, Span, Understanding, FRAME_LONG_EDGE, IMAGE_LONG_EDGE, MAX_TAGS,
};

use crate::generate::{tail, LlmHelper};
use crate::illustrate::PRICES;

/// The models the preference offers, cheapest first.
pub const MODELS: [&str; 3] = ["claude-haiku-5-5", "claude-sonnet-5-5", "claude-opus-5-5"];
pub const DEFAULT_MODEL: &str = "claude-haiku-5-5";
/// Effort of every request (describing a few frames needs little deliberation).
pub const EFFORT: &str = "low";
pub const MAX_TOKENS: u32 = 8000;
/// Time budget of one request (the SDK's own retries included).
pub const TIMEOUT: Duration = Duration::from_secs(180);
/// Requests running at the same time in a batch.
pub const MAX_PARALLEL: usize = 3;
/// Transcript text sent with one file, at most (longer ones are cut at a segment).
pub const MAX_TRANSCRIPT_CHARS: usize = 6000;

/// Fixed input of every request: the instructions and the reply schema.
pub const PROMPT_TOKENS: u64 = 1_100;
/// A frame's label and the file facts block.
pub const LABEL_TOKENS: u64 = 12;
pub const FACTS_TOKENS: u64 = 80;
/// Output allowance per request (JSON reply and low-effort thinking).
pub const OUTPUT_TOKENS_VIDEO: u64 = 900;
pub const OUTPUT_TOKENS_OTHER: u64 = 500;

/// What would be sent for one file.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub id: String,
    pub kind: String,
    /// Frame times in the file (ms); one `0` for a picture; none for a sound file.
    pub times: Vec<u64>,
    /// Size of each image as sent.
    pub size: (u32, u32),
    /// The transcript part sent (`None`: nothing to send).
    pub transcript: Option<TranscriptPart>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TranscriptPart {
    pub text: String,
    pub segments: Vec<Span>,
    pub truncated: bool,
}

impl Plan {
    pub fn images(&self) -> u32 {
        self.times.len() as u32
    }

    /// Estimated input tokens (see the module docs).
    pub fn input_tokens(&self) -> u64 {
        let (w, h) = self.size;
        let per_image = (u64::from(w) * u64::from(h)).div_ceil(750);
        let transcript = self.transcript.as_ref().map_or(0, |t| {
            t.segments.iter().map(|s| rough_tokens(&s.text) + 10).sum::<u64>().max(rough_tokens(&t.text))
        });
        PROMPT_TOKENS + FACTS_TOKENS + u64::from(self.images()) * (per_image + LABEL_TOKENS) + transcript
    }

    pub fn output_tokens(&self) -> u64 {
        if self.kind == "video" {
            OUTPUT_TOKENS_VIDEO
        } else {
            OUTPUT_TOKENS_OTHER
        }
    }
}

/// The transcript part of a file, cut at a segment past [`MAX_TRANSCRIPT_CHARS`].
fn transcript_part(entry: &ManifestEntry) -> Option<TranscriptPart> {
    let t = entry.fresh_transcript()?;
    if t.text.trim().is_empty() {
        return None;
    }
    let mut chars = 0;
    let mut segments = Vec::new();
    for s in &t.segments {
        chars += s.text.chars().count();
        if chars > MAX_TRANSCRIPT_CHARS {
            break;
        }
        segments.push(s.clone());
    }
    let truncated = segments.len() < t.segments.len() || (t.segments.is_empty() && t.text.chars().count() > MAX_TRANSCRIPT_CHARS);
    let text: String = t.text.chars().take(MAX_TRANSCRIPT_CHARS).collect();
    Some(TranscriptPart { text, segments, truncated })
}

/// What would be sent for `entry`, or why it is skipped (a sentence for the user).
pub fn plan(entry: &ManifestEntry) -> Result<Plan, String> {
    if entry.missing {
        return Err("The file is no longer in the project".into());
    }
    let transcript = transcript_part(entry);
    let (times, size) = match entry.kind.as_str() {
        "video" => {
            let d = entry.duration_ms.filter(|&d| d > 0).ok_or("Cannot read the video length")?;
            let (w, h) = (entry.width.unwrap_or(1280), entry.height.unwrap_or(720));
            (frame_times(d, frame_count(d)), fit_long_edge(w, h, FRAME_LONG_EDGE))
        }
        "image" => {
            let (w, h) = (entry.width.unwrap_or(1024), entry.height.unwrap_or(1024));
            (vec![0], fit_long_edge(w, h, IMAGE_LONG_EDGE))
        }
        "audio" => {
            if transcript.is_none() {
                return Err(match entry.fresh_transcript() {
                    Some(_) => "No speech: audio is analyzed from its transcript only".into(),
                    None => "No local transcript yet (audio is analyzed from its transcript only)".into(),
                });
            }
            (Vec::new(), (0, 0))
        }
        "icon" => return Err("SVG icons are not analyzed".into()),
        _ => return Err("Fonts are not analyzed".into()),
    };
    Ok(Plan { id: entry.id.clone(), kind: entry.kind.clone(), times, size, transcript })
}

/// USD per million tokens (input, output) of `model`.
pub fn prices(model: &str) -> Option<(f64, f64)> {
    PRICES.iter().find(|(m, _, _)| *m == model).map(|(_, i, o)| (*i, *o))
}

/// Estimated cost of one request in USD (no cache hits; the instructions written to the cache).
pub fn plan_cost(plan: &Plan, model: &str) -> Option<f64> {
    let (p_in, p_out) = prices(model)?;
    let input = plan.input_tokens() as f64 + PROMPT_TOKENS as f64 * 0.25;
    Some((input * p_in + plan.output_tokens() as f64 * p_out) / 1e6)
}

/// One file of an estimate.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EstimateItem {
    pub id: String,
    pub images: u32,
    pub input_tokens: u64,
    /// Whether its transcript is sent with it.
    pub transcript: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Skipped {
    pub id: String,
    pub reason: String,
}

/// `understanding_estimate`'s reply (`docs/P3-接口约定.md` section 3).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Estimate {
    pub model: String,
    pub items: Vec<EstimateItem>,
    pub total_usd: f64,
    pub skipped: Vec<Skipped>,
}

/// The estimate for `ids` of `entries` with `model`. No file is read, nothing is sent.
pub fn estimate(entries: &[ManifestEntry], ids: &[String], model: &str) -> Result<(Estimate, Vec<Plan>), String> {
    if prices(model).is_none() {
        return Err(format!("Unknown model {model} (one of {}).", MODELS.join(", ")));
    }
    let mut items = Vec::new();
    let mut skipped = Vec::new();
    let mut plans = Vec::new();
    let mut total = 0.0;
    for id in ids {
        let Some(entry) = entries.iter().find(|e| &e.id == id) else {
            skipped.push(Skipped { id: id.clone(), reason: "This file is not in the media list".into() });
            continue;
        };
        match plan(entry) {
            Ok(p) => {
                total += plan_cost(&p, model).unwrap_or(0.0);
                items.push(EstimateItem {
                    id: id.clone(),
                    images: p.images(),
                    input_tokens: p.input_tokens(),
                    transcript: p.transcript.is_some(),
                });
                plans.push(p);
            }
            Err(reason) => skipped.push(Skipped { id: id.clone(), reason }),
        }
    }
    let estimate = Estimate { model: model.to_string(), items, total_usd: (total * 1e6).round() / 1e6, skipped };
    Ok((estimate, plans))
}

// ---------------------------------------------------------------------------------------------
// Frames and the request

static SEQ: AtomicUsize = AtomicUsize::new(0);

/// The JPEG bytes of every image of `plan`, made from `source` (the proxy of a video when there
/// is one, else the file itself) in `work_dir` (the files are removed again).
pub fn frames(ffmpeg: &Path, source: &Path, plan: &Plan, work_dir: &Path, limits: &Limits) -> Result<Vec<Vec<u8>>, String> {
    fs::create_dir_all(work_dir).map_err(|e| format!("Could not create {}: {e}", work_dir.display()))?;
    let long_edge = if plan.kind == "image" { IMAGE_LONG_EDGE } else { FRAME_LONG_EDGE };
    let mut out = Vec::new();
    for &t in &plan.times {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dst = work_dir.join(format!("frame-{}-{n}.jpg", std::process::id()));
        let at = (plan.kind == "video").then_some(t);
        let mut cmd = Command::new(ffmpeg);
        cmd.args(frame_args(source, at, &dst, long_edge));
        let result = run_limited(cmd, &limits.with_timeout(Duration::from_secs(60)));
        let bytes = fs::read(&dst);
        let _ = fs::remove_file(&dst);
        match result {
            Err(MediaError::Cancelled) => return Err(CANCELLED.into()),
            Err(e) => return Err(format!("ffmpeg could not take a frame: {e}")),
            Ok(o) if !o.status.success() => {
                return Err(format!("ffmpeg could not take a frame: {}", tail(&String::from_utf8_lossy(&o.stderr), 2)))
            }
            Ok(_) => {}
        }
        match bytes {
            Ok(b) if !b.is_empty() => out.push(b),
            _ => return Err(format!("ffmpeg made no frame at {} ms", t)),
        }
    }
    Ok(out)
}

/// The error text of a cancelled request.
pub const CANCELLED: &str = "cancelled";

/// Standard base64 of `bytes`.
pub fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ABC[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The helper's request: everything that is sent, nothing else (see the module docs).
pub fn request(entry: &ManifestEntry, plan: &Plan, images: &[Vec<u8>], model: &str, language: &str) -> Value {
    let name = entry.path.rsplit(['/', '\\']).next().unwrap_or_default();
    let frames: Vec<Value> = plan
        .times
        .iter()
        .zip(images)
        .map(|(t, b)| json!({ "at_ms": t, "media_type": "image/jpeg", "data": base64(b) }))
        .collect();
    let transcript = plan.transcript.as_ref().map(|t| {
        json!({
            "text": t.text,
            "segments": t.segments.iter().map(|s| json!({"start_ms": s.start_ms, "end_ms": s.end_ms, "text": s.text})).collect::<Vec<_>>(),
            "truncated": t.truncated,
        })
    });
    let mut asset = json!({ "name": name, "kind": entry.kind });
    if let Some(d) = entry.duration_ms.filter(|_| entry.kind != "image") {
        asset["duration_ms"] = json!(d);
    }
    if let (Some(w), Some(h)) = (entry.width, entry.height) {
        asset["width"] = json!(w);
        asset["height"] = json!(h);
    }
    if entry.kind == "video" {
        asset["has_audio"] = json!(entry.has_audio);
    }
    json!({
        "model": model,
        "effort": EFFORT,
        "max_tokens": MAX_TOKENS,
        "timeout_secs": TIMEOUT.as_secs(),
        "language": language,
        "asset": asset,
        "frames": frames,
        "transcript": transcript,
    })
}

// ---------------------------------------------------------------------------------------------
// The helper

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct Usage {
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub cache_creation_input_tokens: u64,
    #[serde(default)]
    pub cache_read_input_tokens: u64,
    #[serde(default)]
    pub cost_usd: f64,
}

#[derive(Debug, Clone, Deserialize)]
struct ReplyShot {
    start_ms: f64,
    end_ms: f64,
    text: String,
}

#[derive(Debug, Clone, Deserialize)]
struct ReplyQuality {
    #[serde(default = "yes")]
    usable: bool,
    #[serde(default)]
    notes: String,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Deserialize)]
struct Reply {
    ok: bool,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    shots: Vec<ReplyShot>,
    #[serde(default)]
    quality: Option<ReplyQuality>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    usage: Option<Usage>,
    #[serde(default)]
    warnings: Vec<String>,
    #[serde(default)]
    error: Option<ReplyError>,
}

#[derive(Debug, Deserialize)]
struct ReplyError {
    kind: String,
    message: String,
}

/// A described file, as the helper returned it.
#[derive(Debug, Clone, PartialEq)]
pub struct Described {
    pub model: String,
    pub summary: String,
    pub tags: Vec<String>,
    pub shots: Vec<Span>,
    pub quality: Quality,
    pub usage: Usage,
    pub warnings: Vec<String>,
}

/// A request that did not give a description.
#[derive(Debug, Clone, PartialEq)]
pub struct Failed {
    /// `no_api_key`, `auth`, `rate_limit`, `bad_reply`, `cancelled`, `helper` …
    pub kind: String,
    pub message: String,
    /// What it cost anyway.
    pub usage: Usage,
}

impl Failed {
    fn new(kind: &str, message: impl Into<String>) -> Self {
        Self { kind: kind.into(), message: message.into(), usage: Usage::default() }
    }
    /// No later request of the batch can succeed either.
    pub fn is_fatal(&self) -> bool {
        matches!(self.kind.as_str(), "no_api_key" | "auth" | "permission" | "sdk_missing" | "not_found" | "helper")
    }
}

/// Parses the helper's last stdout line.
pub fn parse_reply(stdout: &str) -> Result<Described, Failed> {
    let reply: Reply = stdout
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .and_then(|l| serde_json::from_str(l).ok())
        .ok_or_else(|| Failed::new("helper", "the description helper printed no result"))?;
    let usage = reply.usage.unwrap_or_default();
    if !reply.ok {
        let (kind, message) = reply.error.map_or(("unknown".into(), "the helper reported a failure".into()), |e| (e.kind, e.message));
        return Err(Failed { kind, message, usage });
    }
    let q = reply.quality.unwrap_or(ReplyQuality { usable: true, notes: String::new() });
    Ok(Described {
        model: reply.model.unwrap_or_default(),
        summary: reply.summary,
        tags: reply.tags,
        shots: reply
            .shots
            .into_iter()
            .map(|s| Span { start_ms: s.start_ms.max(0.0).round() as u64, end_ms: s.end_ms.max(0.0).round() as u64, text: s.text })
            .collect(),
        quality: Quality { usable: q.usable, notes: q.notes },
        usage,
        warnings: reply.warnings,
    })
}

impl LlmHelper {
    /// The description helper invocation.
    pub fn understand_command(&self, request: &Path, record: Option<&Path>) -> Command {
        let mut cmd = Command::new(&self.python);
        cmd.arg("-I").arg(self.understand_script_path()).arg("--request").arg(request);
        if let Some(path) = record {
            cmd.arg("--record").arg(path);
        }
        self.env.apply_to(&mut cmd);
        cmd
    }
}

/// Runs the helper on `request` (written to a private file in `work_dir`, removed after).
pub fn describe(helper: &LlmHelper, request: &Value, work_dir: &Path, limits: &Limits, record: Option<&Path>) -> Result<Described, Failed> {
    if let Err(e) = helper.install_files() {
        return Err(Failed::new("helper", format!("cannot write the helper files: {e}")));
    }
    let _ = fs::create_dir_all(work_dir);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let file: PathBuf = work_dir.join(format!("understand-{}-{n}.json", std::process::id()));
    fs::write(&file, request.to_string()).map_err(|e| Failed::new("helper", format!("cannot write {}: {e}", file.display())))?;
    let output = run_limited(helper.understand_command(&file, record), &limits.with_timeout(TIMEOUT + Duration::from_secs(30)));
    let _ = fs::remove_file(&file);
    let output = match output {
        Ok(o) => o,
        Err(MediaError::Cancelled) => return Err(Failed::new("cancelled", CANCELLED)),
        Err(MediaError::TimedOut { secs }) => return Err(Failed::new("timeout", format!("Claude did not answer within {secs} s"))),
        Err(e) => return Err(Failed::new("helper", format!("cannot run {}: {e}", helper.python.display()))),
    };
    parse_reply(&String::from_utf8_lossy(&output.stdout)).map_err(|mut f| {
        if f.kind == "helper" {
            f.message = format!("{} ({}: {})", f.message, output.status, tail(&String::from_utf8_lossy(&output.stderr), 3));
        }
        f
    })
}

/// The `media.json` field for a file of content `key` and length `duration_ms`, checked again:
/// tags trimmed, unique, at most [`MAX_TAGS`]; shots of a video inside `0..=duration`, in order,
/// not overlapping, not empty; none for other kinds.
pub fn to_understanding(d: &Described, key: &str, kind: &str, duration_ms: Option<u64>, model: &str, at_ms: u64) -> Understanding {
    let mut tags: Vec<String> = Vec::new();
    for t in &d.tags {
        let t = t.trim();
        if !t.is_empty() && !tags.iter().any(|x| x == t) && tags.len() < MAX_TAGS {
            tags.push(t.to_string());
        }
    }
    let mut shots: Vec<Span> = Vec::new();
    if kind == "video" {
        let end = duration_ms.unwrap_or(0);
        let mut raw = d.shots.clone();
        raw.sort_by_key(|s| (s.start_ms, s.end_ms));
        for s in raw {
            let lo = s.start_ms.min(end).max(shots.last().map_or(0, |p| p.end_ms));
            let hi = s.end_ms.min(end);
            if hi > lo && !s.text.trim().is_empty() {
                shots.push(Span { start_ms: lo, end_ms: hi, text: s.text.trim().to_string() });
            }
        }
    }
    Understanding {
        version: vimmer_media::understanding::UNDERSTANDING_VERSION,
        key: key.to_string(),
        model: if d.model.is_empty() { model.to_string() } else { d.model.clone() },
        at_ms,
        summary: d.summary.trim().to_string(),
        tags,
        shots,
        quality: Some(d.quality.clone()),
        extra: Default::default(),
    }
}

/// Where the frames of `entry` come from: its preview proxy in the media cache under
/// `public_dir` when there is one (a video), else the file in `project`.
pub fn frame_source(entry: &ManifestEntry, project: &Path, public_dir: &Path) -> PathBuf {
    if entry.kind == "video" {
        let proxy = vimmer_media::cache_dir(&public_dir.join(vimmer_media::MEDIA_CACHE_DIR), &entry.key).join(vimmer_media::PROXY_FILE);
        if proxy.is_file() {
            return proxy;
        }
    }
    project.join(&entry.path)
}

/// Everything one file needs: what runs one request.
pub struct Job<'a> {
    pub helper: &'a LlmHelper,
    pub ffmpeg: &'a Path,
    pub project: &'a Path,
    pub public_dir: &'a Path,
    pub work_dir: &'a Path,
    pub model: &'a str,
    /// Language of the description (`zh`, `en`, `ja`).
    pub language: &'a str,
    pub limits: &'a Limits,
    /// Save each raw API reply here (debugging).
    pub record_dir: Option<&'a Path>,
}

/// Describes one file: frames, request, helper, field. The caller writes the field to
/// `media.json` (only if the entry still has the same key).
pub fn run_one(job: &Job, entry: &ManifestEntry, plan: &Plan, now_ms: u64) -> Result<(Understanding, Described), Failed> {
    let images = if plan.times.is_empty() {
        Vec::new()
    } else {
        let source = frame_source(entry, job.project, job.public_dir);
        frames(job.ffmpeg, &source, plan, job.work_dir, job.limits).map_err(|e| {
            if e == CANCELLED {
                Failed::new("cancelled", CANCELLED)
            } else {
                Failed::new("frames", e)
            }
        })?
    };
    let req = request(entry, plan, &images, job.model, job.language);
    let record = job.record_dir.map(|d| d.join(format!("understand-{}.json", entry.id)));
    let described = describe(job.helper, &req, job.work_dir, job.limits, record.as_deref())?;
    let u = to_understanding(&described, &entry.key, &entry.kind, entry.duration_ms, job.model, now_ms);
    Ok((u, described))
}

#[cfg(test)]
#[path = "understand_tests.rs"]
mod tests;
