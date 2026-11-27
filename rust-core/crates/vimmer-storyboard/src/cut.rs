//! "按素材出片" (P3-3): a video cut from a project's own files. The user picks files (or "all
//! analyzed files") and writes one sentence of intent; Claude answers with an ordered list of
//! pieces (`asset:<id>`, a time range of that file, optional on-screen text and narration line,
//! a reason) through `scripts/cut_from_media.py`; this module checks the reply and turns it into
//! a timeline by fixed rules.
//!
//! **What is sent** (and nothing else): the intent, the target length, frame and language, and
//! per file its id, base name, kind, length, size, sound flag and the stored text — description
//! and transcript segments ([`crate::media_catalog`], [`Caps::CUT`]). No image, no path, no
//! project name.
//!
//! **Checks** ([`check`]), each failure a message the model can act on, sent back through the
//! repair loop: the status and the scene list agree; every id is one of the selected files; a
//! video piece lies inside its file (end up to [`END_SLACK_MS`] past the end is clamped), lasts
//! [`MIN_PIECE_MS`]..60 s; a picture is shown 1.5–10 s; a piece where someone speaks has no
//! narration; a narration line is at most [`MAX_NARRATION_RATIO`] times as long as its piece; the
//! total is within the DSL's length cap ([`MAX_TOTAL_MS`], 10 minutes) and — once — within the
//! target's tolerance ([`tolerance_ms`]); a second miss on length only is accepted with a warning.
//!
//! **Conversion** ([`to_timeline`]), deterministic:
//!
//! | piece | scene |
//! |---|---|
//! | video, someone speaks in it | `video` trimmed to the piece, `volume` 1, `duration_mode: "clip"`, no narration |
//! | video, no speech, with a narration line | `video` trimmed, muted, `fit_time: "stretch"`, `narration.text` = the line; no `duration_mode` (the scene grows to fit its narration, as narration-driven scenes always do) |
//! | video, no speech, no narration | `video` trimmed, `duration_mode: "clip"`, `volume` [`AMBIENT_VOLUME`] when it has sound |
//! | picture | `image`, `duration_ms` = the asked length, a slow zoom (in, out, in …), narration as above |
//!
//! `duration_ms` is the piece's length in every case; `trim_end_ms` is left out when the piece
//! runs to the file's end. The length of a narrated piece is planned as the longer of the piece
//! and its estimated narration ([`crate::estimate_duration_ms`] minus the render's padding).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use vimmer_media::{rough_tokens, run_limited, Limits, ManifestEntry, MediaError, TtsEngine};

use crate::estimate::estimate_duration_ms;
use crate::generate::{tail, Attempt, FailureKind, GenerateFailure, LlmHelper, Usage, ENV_API_KEY};
use crate::media_catalog::{clip, fit, secs, Caps, Fitted, MediaInsight};
use crate::model::{Language, Orientation};

pub const DEFAULT_MODEL: &str = "claude-opus-5-5";
pub const MODELS: [&str; 3] = ["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5"];
pub const DEFAULT_EFFORT: &str = "medium";
pub const DEFAULT_MAX_RETRIES: u32 = 2;
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(300);
pub const MAX_INTENT_CHARS: usize = 1_000;
/// Most pieces in one cut: a 10-minute video of 3 s pieces.
pub const MAX_SCENES: usize = 200;
/// Shortest piece of a video.
pub const MIN_PIECE_MS: u64 = 700;
/// Longest piece (a scene's `duration_ms` limit).
pub const MAX_PIECE_MS: u64 = 60_000;
/// How long a picture may be shown.
pub const IMAGE_MS: std::ops::RangeInclusive<u64> = 1_500..=10_000;
/// A piece may end this much past its file's end; it is then clamped to the end.
pub const END_SLACK_MS: u64 = 100;
/// Speech overlapping a piece by this much (or a whole shorter segment) makes it a speech piece.
pub const SPEECH_OVERLAP_MS: u64 = 300;
/// Volume of a piece's own sound when it has neither speech nor narration.
pub const AMBIENT_VOLUME: f64 = 0.6;
/// A narration line may need at most this many times its piece's length (the clip is slowed).
pub const MAX_NARRATION_RATIO: f64 = 1.6;
/// Longest video (the DSL's limit).
pub const MAX_TOTAL_MS: u64 = vimmer_dsl::MAX_DURATION_MS;
/// The render's padding after narration that [`estimate_duration_ms`] includes beyond the
/// scene's own 300 ms tail.
const NARRATION_PAD_MS: u64 = 300;

/// Fixed input of every request (instructions and schema), for the estimate.
pub const PROMPT_TOKENS: u64 = 2_400;
/// Output allowance: thinking plus the JSON's frame, and per scene.
pub const OUTPUT_TOKENS_BASE: u64 = 2_500;
pub const OUTPUT_TOKENS_PER_SCENE: u64 = 120;

/// The allowed distance from the target: 15 % of it, at least 3 s.
pub fn tolerance_ms(target_ms: u64) -> u64 {
    (target_ms * 15 / 100).max(3_000)
}

/// What to ask for.
#[derive(Debug, Clone)]
pub struct CutOptions {
    pub intent: String,
    /// The files to use; `None`: every analyzed video and picture of the project.
    pub ids: Option<Vec<String>>,
    pub target_seconds: Option<u32>,
    /// `None`: from the files (portrait when most of them are).
    pub orientation: Option<Orientation>,
    /// The language of text and narration (the project's).
    pub language: Language,
    pub model: String,
    pub effort: String,
    pub max_tokens: Option<u32>,
    pub max_retries: u32,
    pub timeout: Duration,
    pub record_dir: Option<PathBuf>,
    /// The engine narration will be spoken with (sizes narrated pieces).
    pub tts: TtsEngine,
}

impl CutOptions {
    pub fn new(intent: impl Into<String>, language: Language) -> Self {
        Self {
            intent: intent.into(),
            ids: None,
            target_seconds: None,
            orientation: None,
            language,
            model: DEFAULT_MODEL.into(),
            effort: DEFAULT_EFFORT.into(),
            max_tokens: None,
            max_retries: DEFAULT_MAX_RETRIES,
            timeout: DEFAULT_TIMEOUT,
            record_dir: None,
            tts: TtsEngine::Kokoro,
        }
    }

    pub fn target_ms(&self) -> Option<u64> {
        self.target_seconds.map(|s| u64::from(s) * 1000)
    }
}

/// A selected file that cannot be used, and why (a sentence for the user).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Skipped {
    pub id: String,
    pub reason: String,
}

/// The files a cut may use.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Picked {
    pub entries: Vec<ManifestEntry>,
    pub skipped: Vec<Skipped>,
}

impl Picked {
    /// Picked files without a fresh description.
    pub fn unanalyzed(&self) -> usize {
        self.entries.iter().filter(|e| !MediaInsight::of(e).analyzed()).count()
    }
}

/// The files of `entries` to use: `ids` (in that order; others are skipped with a reason), or
/// every analyzed video and picture when `ids` is `None`.
pub fn pick(entries: &[ManifestEntry], ids: Option<&[String]>) -> Picked {
    let usable = |e: &ManifestEntry| -> Result<(), String> {
        if e.missing {
            return Err("The file is no longer in the project".into());
        }
        match e.kind.as_str() {
            "video" if e.duration_ms.unwrap_or(0) == 0 => Err("Cannot read the video length".into()),
            "video" | "image" => Ok(()),
            "audio" => Err("Audio files are not used as pictures (cut from media uses only videos and images)".into()),
            "icon" => Err("SVG icons are not used as pictures".into()),
            _ => Err("Fonts are not pictures".into()),
        }
    };
    let mut out = Picked::default();
    match ids {
        None => {
            out.entries = entries
                .iter()
                .filter(|e| usable(e).is_ok() && MediaInsight::of(e).analyzed())
                .cloned()
                .collect();
        }
        Some(ids) => {
            for id in ids {
                if out.entries.iter().any(|e| &e.id == id) {
                    continue;
                }
                match entries.iter().find(|e| &e.id == id) {
                    None => out.skipped.push(Skipped { id: id.clone(), reason: "This file is not in the media list".into() }),
                    Some(e) => match usable(e) {
                        Ok(()) => out.entries.push(e.clone()),
                        Err(reason) => out.skipped.push(Skipped { id: id.clone(), reason }),
                    },
                }
            }
        }
    }
    out
}

fn name_of(e: &ManifestEntry) -> &str {
    e.path.rsplit(['/', '\\']).next().unwrap_or(&e.path)
}

/// The file lines sent to the model, and what fitting them under [`Caps::CUT`] did.
pub fn catalog(entries: &[ManifestEntry]) -> (Vec<String>, Fitted) {
    let insights: Vec<MediaInsight> = entries.iter().map(MediaInsight::of).collect();
    let items: Vec<(&str, Option<&MediaInsight>)> =
        entries.iter().zip(&insights).map(|(e, i)| (e.kind.as_str(), Some(i))).collect();
    let fitted = fit(&items, Caps::CUT);
    let mut lines = Vec::new();
    for (e, about) in entries.iter().zip(&fitted.lines) {
        let mut bits = vec![e.kind.clone()];
        if e.kind == "video" {
            if let Some(d) = e.duration_ms {
                bits.push(format!("{} s", secs(d)));
            }
        }
        if let (Some(w), Some(h)) = (e.width, e.height) {
            bits.push(format!("{w}×{h}"));
        }
        if e.kind == "video" {
            bits.push(match e.has_audio {
                Some(false) => "no sound".into(),
                Some(true) => "sound".into(),
                None => "sound unknown".into(),
            });
        }
        lines.push(format!("- asset:{} — {}, {}", e.id, name_of(e), bits.join(", ")));
        lines.extend(about.iter().map(|l| format!("    {l}")));
    }
    (lines, fitted)
}

/// The orientation of the cut: the requested one, else portrait when most files are taller than
/// wide, else landscape.
pub fn orientation_for(entries: &[ManifestEntry], asked: Option<Orientation>) -> Orientation {
    if let Some(o) = asked {
        return o;
    }
    let sized: Vec<(u32, u32)> = entries.iter().filter_map(|e| Some((e.width?, e.height?))).collect();
    let tall = sized.iter().filter(|(w, h)| h > w).count();
    if !sized.is_empty() && tall * 2 > sized.len() {
        Orientation::Portrait
    } else {
        Orientation::Landscape
    }
}

fn lang_code(l: Language) -> &'static str {
    match l {
        Language::Zh => "zh",
        Language::En => "en",
        Language::Ja => "ja",
    }
}

fn orientation_code(o: Orientation) -> &'static str {
    match o {
        Orientation::Landscape => "landscape",
        Orientation::Portrait => "portrait",
    }
}

// ---------------------------------------------------------------------------------------------
// The estimate

/// What a cut would cost (nothing is sent to compute it).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CutEstimate {
    pub model: String,
    /// Files that would be sent.
    pub files: usize,
    /// Of those, files without a description (only name, length and transcript).
    pub unanalyzed: usize,
    pub skipped: Vec<Skipped>,
    /// Characters of the file descriptions sent.
    pub catalog_chars: usize,
    /// Files described more tersely to fit.
    pub shortened: usize,
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// One call (the usual case), USD.
    pub typical_usd: f64,
    /// Every correction used, USD.
    pub worst_usd: f64,
}

fn expected_scenes(files: usize, target_seconds: Option<u32>) -> u64 {
    match target_seconds {
        Some(s) => (u64::from(s) / 3).clamp(3, MAX_SCENES as u64),
        None => (files as u64 * 2).clamp(3, 12),
    }
}

/// The estimate for a cut over `picked` with `opts`. No request, no file read.
pub fn estimate(picked: &Picked, opts: &CutOptions) -> Result<CutEstimate, String> {
    let (p_in, p_out) = crate::understand::prices(&opts.model)
        .ok_or_else(|| format!("Unknown model {} (one of {}).", opts.model, MODELS.join(", ")))?;
    let (lines, fitted) = catalog(&picked.entries);
    let text: String = lines.join("\n");
    let input = PROMPT_TOKENS + rough_tokens(&text) + rough_tokens(&opts.intent) + 120;
    let output = OUTPUT_TOKENS_BASE + OUTPUT_TOKENS_PER_SCENE * expected_scenes(picked.entries.len(), opts.target_seconds);
    let first = ((input as f64 + PROMPT_TOKENS as f64 * 0.25) * p_in + output as f64 * p_out) / 1e6;
    // A correction resends everything, plus the rejected reply and the checker's message.
    let retry = (((input + output + 300) as f64) * p_in + output as f64 * p_out) / 1e6;
    let round = |x: f64| (x * 1e6).round() / 1e6;
    Ok(CutEstimate {
        model: opts.model.clone(),
        files: picked.entries.len(),
        unanalyzed: picked.unanalyzed(),
        skipped: picked.skipped.clone(),
        catalog_chars: fitted.chars,
        shortened: fitted.shortened,
        input_tokens: input,
        output_tokens: output,
        typical_usd: round(first),
        worst_usd: round(first + retry * f64::from(opts.max_retries)),
    })
}

// ---------------------------------------------------------------------------------------------
// The reply, its checks and the timeline

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CutStatus {
    Ok,
    /// Nothing in the files fits the intent; no scenes.
    NoMatch,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct CutReply {
    status: CutStatus,
    explanation: String,
    #[serde(default)]
    title: String,
    scenes: Vec<ReplyScene>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplyScene {
    asset: String,
    start_ms: i64,
    end_ms: i64,
    #[serde(default)]
    text: String,
    #[serde(default)]
    narration: String,
    #[serde(default)]
    reason: String,
}

/// What a piece's own sound does in the cut.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Sound {
    /// Someone speaks: kept at full volume, no narration.
    Speech,
    /// No speech, no narration: kept quietly.
    Ambient,
    /// Under narration: muted.
    Muted,
    /// A picture, or a clip without a sound track.
    None,
}

/// One scene of a checked cut.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedScene {
    pub scene_id: String,
    pub asset_id: String,
    /// The file's base name.
    pub name: String,
    /// `video` or `image`.
    pub kind: String,
    /// The piece of the file (a picture: 0 and how long it is shown).
    pub start_ms: u64,
    pub end_ms: u64,
    /// How long the scene is expected to last (the longer of piece and narration).
    pub length_ms: u64,
    pub text: Option<String>,
    pub narration: Option<String>,
    pub sound: Sound,
    /// What is said in the piece (speech pieces), clipped.
    pub speech: Option<String>,
    pub reason: String,
    /// The file has a fresh description.
    pub analyzed: bool,
}

/// Everything the checks and the conversion need.
pub struct CutContext<'a> {
    pub entries: &'a [ManifestEntry],
    insights: HashMap<String, MediaInsight>,
    pub language: Language,
    pub orientation: Orientation,
    pub target_ms: Option<u64>,
    pub tts: TtsEngine,
}

impl<'a> CutContext<'a> {
    pub fn new(entries: &'a [ManifestEntry], language: Language, orientation: Orientation, target_ms: Option<u64>, tts: TtsEngine) -> Self {
        let insights = entries.iter().map(|e| (e.id.clone(), MediaInsight::of(e))).collect();
        Self { entries, insights, language, orientation, target_ms, tts }
    }

    fn entry(&self, reference: &str) -> Option<&ManifestEntry> {
        let id = vimmer_dsl::media_ref::asset_id(reference)?;
        self.entries.iter().find(|e| e.id == id)
    }

    fn ids_hint(&self) -> String {
        self.entries.iter().map(|e| format!("asset:{} ({})", e.id, name_of(e))).collect::<Vec<_>>().join(", ")
    }
}

/// A reply the checks rejected.
#[derive(Debug, Clone, PartialEq)]
pub struct Rejected {
    pub problems: Vec<String>,
    /// The only problem is the total length.
    pub length_only: bool,
}

impl Rejected {
    pub fn message(&self) -> String {
        self.problems.join("\n")
    }
}

/// A checked cut, before it becomes a timeline.
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    pub status: CutStatus,
    pub explanation: String,
    pub title: String,
    pub scenes: Vec<PlannedScene>,
    pub total_ms: u64,
    pub warnings: Vec<String>,
}

/// How long narration `text` keeps a scene, at least (speech plus the render's tail).
fn narration_ms(text: &str, ctx: &CutContext) -> u64 {
    estimate_duration_ms(text, ctx.language, ctx.tts).saturating_sub(NARRATION_PAD_MS)
}

/// Checks a reply (see the module docs). `check_length`: the total must be within the target's
/// tolerance (off for the attempt after a length repair).
pub fn check(raw: &str, ctx: &CutContext, check_length: bool) -> Result<Checked, Rejected> {
    let reject = |p: String| Rejected { problems: vec![p], length_only: false };
    let reply: CutReply = serde_json::from_str(raw).map_err(|e| reject(format!("the reply is not valid JSON in the required shape: {e}")))?;
    let explanation = reply.explanation.trim().to_string();
    if explanation.is_empty() {
        return Err(reject("`explanation` is empty; say how the video is built (or why nothing fits)".into()));
    }
    match reply.status {
        CutStatus::NoMatch if !reply.scenes.is_empty() => {
            return Err(reject("status is `no_match`, so `scenes` must be empty; or use `ok` with the scenes".into()))
        }
        CutStatus::NoMatch => {
            return Ok(Checked { status: CutStatus::NoMatch, explanation, title: reply.title.trim().to_string(), scenes: vec![], total_ms: 0, warnings: vec![] })
        }
        CutStatus::Ok if reply.scenes.is_empty() => {
            return Err(reject("status is `ok` but there are no scenes; give the scenes, or use `no_match` and say what the files show".into()))
        }
        CutStatus::Ok if reply.scenes.len() > MAX_SCENES => {
            return Err(reject(format!("{} scenes is too many; use at most {MAX_SCENES}", reply.scenes.len())))
        }
        CutStatus::Ok => {}
    }
    let mut problems = Vec::new();
    let mut scenes = Vec::new();
    for (i, s) in reply.scenes.iter().enumerate() {
        let n = i + 1;
        let Some(e) = ctx.entry(&s.asset) else {
            problems.push(format!("scene {n}: `{}` is not one of the selected files; use one of: {}", s.asset, ctx.ids_hint()));
            continue;
        };
        let name = name_of(e).to_string();
        let insight = &ctx.insights[&e.id];
        let text = Some(s.text.trim().to_string()).filter(|t| !t.is_empty());
        let narration = Some(s.narration.trim().to_string()).filter(|t| !t.is_empty());
        for (field, value) in [("text", &text), ("narration", &narration)] {
            if value.as_ref().is_some_and(|v| v.chars().count() > 400) {
                problems.push(format!("scene {n}: `{field}` is longer than 400 characters; shorten it"));
            }
        }
        if s.start_ms < 0 || s.end_ms < 0 {
            problems.push(format!("scene {n}: start_ms and end_ms must be 0 or more"));
            continue;
        }
        let (start, mut end) = (s.start_ms as u64, s.end_ms as u64);
        let narration_need = narration.as_deref().map(|t| narration_ms(t, ctx));
        let (sound, speech, piece_ms) = if e.kind == "image" {
            if start != 0 || !IMAGE_MS.contains(&end) {
                problems.push(format!(
                    "scene {n}: {name} is a picture: give start_ms 0 and end_ms = how long to show it, {}–{} ms (got {start}–{end})",
                    IMAGE_MS.start(),
                    IMAGE_MS.end()
                ));
                continue;
            }
            (Sound::None, None, end)
        } else {
            let len = e.duration_ms.unwrap_or(0);
            if start >= len {
                problems.push(format!(
                    "scene {n}: start_ms {start} is at or past the end of {name} ({len} ms = {} s long); use a start inside 0–{len}",
                    secs(len)
                ));
                continue;
            }
            if end > len + END_SLACK_MS {
                problems.push(format!(
                    "scene {n}: end_ms {end} is past the end of {name} ({len} ms = {} s long); use at most {len}",
                    secs(len)
                ));
                continue;
            }
            end = end.min(len);
            if end <= start {
                problems.push(format!("scene {n}: end_ms {end} must be after start_ms {start}"));
                continue;
            }
            let piece = end - start;
            if piece < MIN_PIECE_MS {
                problems.push(format!("scene {n}: the piece of {name} is {piece} ms long; make it at least {MIN_PIECE_MS} ms or drop the scene"));
                continue;
            }
            if piece > MAX_PIECE_MS {
                problems.push(format!("scene {n}: the piece of {name} is {piece} ms long; make it at most {MAX_PIECE_MS} ms (split it into several scenes)"));
                continue;
            }
            let heard = insight.speech_in(start, end, SPEECH_OVERLAP_MS);
            if !heard.is_empty() {
                let words = clip(&heard.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join(" "), 60);
                if narration.is_some() {
                    problems.push(format!(
                        "scene {n}: someone speaks in {name} {}–{} s (“{words}”), so this piece keeps its own sound and gets no narration: make `narration` \"\", or choose a part without speech for the narration",
                        secs(start),
                        secs(end)
                    ));
                    continue;
                }
                (Sound::Speech, Some(words), piece)
            } else if narration.is_some() {
                (Sound::Muted, None, piece)
            } else if e.has_audio == Some(false) {
                (Sound::None, None, piece)
            } else {
                (Sound::Ambient, None, piece)
            }
        };
        if let Some(need) = narration_need {
            if need as f64 > piece_ms as f64 * MAX_NARRATION_RATIO + 500.0 {
                let chars = narration.as_deref().map_or(0, |t| t.chars().count());
                let fits = ((chars as f64) * piece_ms as f64 * MAX_NARRATION_RATIO / need as f64).floor() as usize;
                problems.push(format!(
                    "scene {n}: its narration takes about {} s but the piece of {name} is {} s; shorten the line to about {fits} characters or use a longer piece",
                    secs(need),
                    secs(piece_ms)
                ));
                continue;
            }
        }
        let length_ms = piece_ms.max(narration_need.unwrap_or(0));
        scenes.push(PlannedScene {
            scene_id: format!("scene-{:02}", scenes.len() + 1),
            asset_id: e.id.clone(),
            name,
            kind: e.kind.clone(),
            start_ms: start,
            end_ms: end,
            length_ms,
            text,
            narration,
            sound,
            speech,
            reason: s.reason.trim().to_string(),
            analyzed: insight.analyzed(),
        });
    }
    if !problems.is_empty() {
        return Err(Rejected { problems, length_only: false });
    }
    let total: u64 = scenes.iter().map(|s| s.length_ms).sum();
    if total > MAX_TOTAL_MS {
        return Err(reject(format!("the scenes add up to {} s; a video is at most {} s: drop or shorten scenes", secs(total), secs(MAX_TOTAL_MS))));
    }
    let mut warnings = Vec::new();
    if let Some(target) = ctx.target_ms {
        let tol = tolerance_ms(target);
        if total.abs_diff(target) > tol {
            let what = if total > target {
                "drop scenes or shorten pieces (and their narration)"
            } else {
                "add scenes from the shots listed or lengthen pieces"
            };
            let message = format!(
                "the scenes add up to {} s but the target is {} s (±{} s): {what}",
                secs(total),
                secs(target),
                secs(tol)
            );
            if check_length {
                return Err(Rejected { problems: vec![message], length_only: true });
            }
            warnings.push(format!("Total length {} s differs from the {} s target by more than {} s (the model was asked to fix it once)", secs(total), secs(target), secs(tol)));
        }
    }
    Ok(Checked { status: CutStatus::Ok, explanation, title: reply.title.trim().to_string(), scenes, total_ms: total, warnings })
}

/// The timeline of a checked cut (see the module docs for the rules).
pub fn to_timeline(scenes: &[PlannedScene], ctx: &CutContext) -> Value {
    let (w, h) = match ctx.orientation {
        Orientation::Landscape => (1920, 1080),
        Orientation::Portrait => (1080, 1920),
    };
    let mut images = 0;
    let out: Vec<Value> = scenes
        .iter()
        .map(|s| {
            let entry = ctx.entries.iter().find(|e| e.id == s.asset_id);
            let src = format!("asset:{}", s.asset_id);
            let mut scene = json!({
                "id": s.scene_id,
                "duration_ms": s.end_ms - s.start_ms,
                "text": s.text,
                "highlights": [],
                "image": Value::Null,
                "motion": "static",
                "audio": Value::Null,
                "narration": s.narration.as_ref().map(|t| json!({"voice": Value::Null, "text": t})),
                "transition_in": Value::Null,
            });
            if s.kind == "image" {
                scene["image"] = json!(src);
                scene["duration_ms"] = json!(s.end_ms);
                scene["motion"] = json!(if images % 2 == 0 { "zoom_in" } else { "zoom_out" });
                images += 1;
                return scene;
            }
            let mut video = json!({"src": src});
            if s.start_ms > 0 {
                video["trim_start_ms"] = json!(s.start_ms);
            }
            if entry.and_then(|e| e.duration_ms) != Some(s.end_ms) {
                video["trim_end_ms"] = json!(s.end_ms);
            }
            match s.sound {
                Sound::Speech => video["volume"] = json!(1),
                Sound::Ambient => video["volume"] = json!(AMBIENT_VOLUME),
                Sound::Muted | Sound::None => {}
            }
            if s.narration.is_some() {
                video["fit_time"] = json!("stretch");
            } else {
                scene["duration_mode"] = json!("clip");
            }
            scene["video"] = video;
            scene
        })
        .collect();
    json!({"fps": 30, "resolution": {"width": w, "height": h}, "scenes": out, "subtitles": []})
}

// ---------------------------------------------------------------------------------------------
// The helper and the repair loop

/// What the run is doing, for a progress line.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CutProgress {
    pub attempt: u32,
    /// `asking` (a call is out), `checking`, `repairing` (a rejected reply is sent back).
    pub stage: &'static str,
    pub message: String,
}

/// A cut that passed the checks. Nothing has been written.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CutProposal {
    pub status: CutStatus,
    pub explanation: String,
    pub title: String,
    /// The timeline (`None` for `no_match`).
    pub timeline: Option<Value>,
    pub scenes: Vec<PlannedScene>,
    pub total_ms: u64,
    pub target_ms: Option<u64>,
    pub tolerance_ms: Option<u64>,
    pub orientation: &'static str,
    /// Files sent, and of those without a description.
    pub files: usize,
    pub unanalyzed: usize,
    pub skipped: Vec<Skipped>,
    pub warnings: Vec<String>,
    pub attempts: Vec<Attempt>,
    pub usage: Usage,
}

#[derive(Serialize)]
struct Turn {
    assistant: String,
    feedback: String,
}

#[derive(Deserialize)]
struct HelperReply {
    ok: bool,
    #[serde(default)]
    reply_json: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    stop_reason: Option<String>,
    #[serde(default)]
    usage: Option<Usage>,
    #[serde(default)]
    warnings: Vec<String>,
    #[serde(default)]
    error: Option<HelperError>,
}

#[derive(Deserialize)]
struct HelperError {
    kind: String,
    message: String,
}

/// The helper's request (everything that is sent; see the module docs).
pub fn request(opts: &CutOptions, picked: &Picked, orientation: Orientation, history: &[(String, String)]) -> Value {
    let (lines, fitted) = catalog(&picked.entries);
    let target = opts.target_ms();
    json!({
        "intent": opts.intent.trim(),
        "language": lang_code(opts.language),
        "orientation": orientation_code(orientation),
        "target_seconds": opts.target_seconds,
        "tolerance_seconds": target.map(|t| tolerance_ms(t) as f64 / 1000.0),
        "catalog": lines,
        "media_note": fitted.note(),
        "ids": picked.entries.iter().map(|e| format!("asset:{}", e.id)).collect::<Vec<_>>(),
        "model": opts.model,
        "effort": opts.effort,
        "max_tokens": opts.max_tokens,
        "timeout_secs": opts.timeout.as_secs().max(1),
        "history": history.iter().map(|(a, f)| Turn { assistant: a.clone(), feedback: f.clone() }).collect::<Vec<_>>(),
    })
}

/// Asks Claude for a cut over `entries` (the project's media list) and checks it.
#[allow(clippy::too_many_arguments)]
pub fn generate_from_media(
    helper: &LlmHelper,
    entries: &[ManifestEntry],
    opts: &CutOptions,
    work_dir: &Path,
    limits: &Limits,
    key_present: bool,
    on_progress: &dyn Fn(CutProgress),
) -> Result<CutProposal, GenerateFailure> {
    let mut attempts: Vec<Attempt> = Vec::new();
    let mut usage = Usage::default();
    let fail = |kind: FailureKind, message: String, attempts: &[Attempt], usage: Usage| GenerateFailure {
        kind,
        message,
        attempts: attempts.to_vec(),
        usage,
    };
    let intent = opts.intent.trim();
    if intent.is_empty() {
        return Err(fail(FailureKind::Helper, "the intent is empty".into(), &attempts, usage));
    }
    if intent.chars().count() > MAX_INTENT_CHARS {
        return Err(fail(FailureKind::Helper, format!("the intent is longer than {MAX_INTENT_CHARS} characters"), &attempts, usage));
    }
    if !MODELS.contains(&opts.model.as_str()) {
        return Err(fail(FailureKind::Helper, format!("unknown model {}", opts.model), &attempts, usage));
    }
    let picked = pick(entries, opts.ids.as_deref());
    if picked.entries.is_empty() {
        let why = if opts.ids.is_none() {
            "no analyzed video or picture in the project; analyse files first or select them".to_string()
        } else {
            format!(
                "none of the selected files can be used ({})",
                picked.skipped.iter().map(|s| format!("{}: {}", s.id, s.reason)).collect::<Vec<_>>().join("; ")
            )
        };
        return Err(fail(FailureKind::Helper, why, &attempts, usage));
    }
    if !key_present {
        return Err(fail(
            FailureKind::NoApiKey,
            format!("{ENV_API_KEY} is not set; export it in ~/.zshrc and open a new shell (see README)"),
            &attempts,
            usage,
        ));
    }
    let setup = |e: std::io::Error| fail(FailureKind::Helper, format!("cannot prepare the Claude helper: {e}"), &[], Usage::default());
    helper.install_files().map_err(setup)?;
    fs::create_dir_all(work_dir).map_err(setup)?;
    if let Some(dir) = &opts.record_dir {
        fs::create_dir_all(dir).map_err(setup)?;
    }
    let orientation = orientation_for(&picked.entries, opts.orientation);
    let ctx = CutContext::new(&picked.entries, opts.language, orientation, opts.target_ms(), opts.tts);
    let mut history: Vec<(String, String)> = Vec::new();
    let mut length_repaired = false;
    let call_limits = limits.with_timeout(opts.timeout);
    for number in 1..=opts.max_retries + 1 {
        on_progress(CutProgress {
            attempt: number,
            stage: if number == 1 { "asking" } else { "repairing" },
            message: if number == 1 {
                format!("Asking {} for a cut from {} files", opts.model, picked.entries.len())
            } else {
                format!("Sending the problems back (correction {})", number - 1)
            },
        });
        let body = request(opts, &picked, orientation, &history);
        let request_file = work_dir.join(format!("cut-request-{}-{number}.json", std::process::id()));
        fs::write(&request_file, body.to_string())
            .map_err(|e| fail(FailureKind::Helper, format!("cannot write {}: {e}", request_file.display()), &attempts, usage))?;
        let record = opts.record_dir.as_ref().map(|d| d.join(format!("cut-reply-{number}.json")));
        let output = run_limited(helper.cut_command(&request_file, record.as_deref()), &call_limits);
        let _ = fs::remove_file(&request_file);
        let output = match output {
            Ok(o) => o,
            Err(MediaError::Cancelled) => {
                return Err(fail(
                    FailureKind::Cancelled,
                    format!("cancelled during attempt {number}; tokens of that call are not counted"),
                    &attempts,
                    usage,
                ))
            }
            Err(MediaError::TimedOut { secs }) => {
                return Err(fail(FailureKind::TimedOut, format!("Claude did not answer within {secs} s (attempt {number})"), &attempts, usage))
            }
            Err(e) => return Err(fail(FailureKind::Helper, format!("cannot run {}: {e}", helper.python.display()), &attempts, usage)),
        };
        let stdout = String::from_utf8_lossy(&output.stdout);
        let reply: Option<HelperReply> =
            stdout.lines().rev().find(|l| !l.trim().is_empty()).and_then(|l| serde_json::from_str(l).ok());
        let Some(reply) = reply else {
            return Err(fail(
                FailureKind::Helper,
                format!(
                    "the Claude helper exited with {} and printed no result: {}",
                    output.status,
                    tail(&String::from_utf8_lossy(&output.stderr), 3)
                ),
                &attempts,
                usage,
            ));
        };
        let call_usage = reply.usage.unwrap_or_default();
        usage.add(&call_usage);
        let mut attempt = Attempt {
            attempt: number,
            model: reply.model,
            stop_reason: reply.stop_reason,
            usage: call_usage,
            error: None,
            warnings: reply.warnings,
        };
        if !reply.ok {
            let (kind, message) = reply
                .error
                .map_or_else(|| ("unknown".to_string(), "the Claude helper reported a failure".to_string()), |e| (e.kind, e.message));
            attempt.error = Some(message.clone());
            attempts.push(attempt);
            let kind = match kind.as_str() {
                "no_api_key" => FailureKind::NoApiKey,
                "sdk_missing" | "usage" | "input" => FailureKind::Helper,
                _ => FailureKind::Api(kind),
            };
            return Err(fail(kind, message, &attempts, usage));
        }
        on_progress(CutProgress { attempt: number, stage: "checking", message: "Checking the cut".into() });
        let raw = reply.reply_json.unwrap_or_default();
        match check(&raw, &ctx, !length_repaired) {
            Ok(checked) => {
                attempts.push(attempt);
                let timeline = (checked.status == CutStatus::Ok).then(|| to_timeline(&checked.scenes, &ctx));
                if let Some(t) = &timeline {
                    // The rules make valid timelines; a failure here is a bug, reported plainly.
                    let typed: Result<vimmer_dsl::VideoTimeline, _> = serde_json::from_value(t.clone());
                    match typed.map_err(|e| e.to_string()).and_then(|t| {
                        vimmer_dsl::validate(&t).map_err(|errs| errs.iter().map(ToString::to_string).collect::<Vec<_>>().join("; "))
                    }) {
                        Ok(()) => {}
                        Err(e) => return Err(fail(FailureKind::Invalid, format!("the cut made an invalid timeline: {e}"), &attempts, usage)),
                    }
                }
                let target = opts.target_ms();
                return Ok(CutProposal {
                    status: checked.status,
                    explanation: checked.explanation,
                    title: checked.title,
                    timeline,
                    unanalyzed: checked.scenes.iter().filter(|s| !s.analyzed).map(|s| &s.asset_id).collect::<std::collections::HashSet<_>>().len(),
                    scenes: checked.scenes,
                    total_ms: checked.total_ms,
                    target_ms: target,
                    tolerance_ms: target.map(tolerance_ms),
                    orientation: orientation_code(orientation),
                    files: picked.entries.len(),
                    skipped: picked.skipped.clone(),
                    warnings: checked.warnings,
                    attempts,
                    usage,
                });
            }
            Err(rejected) => {
                if rejected.length_only {
                    length_repaired = true;
                }
                let message = rejected.message();
                attempt.error = Some(message.clone());
                attempts.push(attempt);
                history.push((raw, message));
            }
        }
    }
    let last = attempts.last().and_then(|a| a.error.clone()).unwrap_or_default();
    Err(fail(
        FailureKind::Invalid,
        format!("Claude's cut still failed the checks after {} attempt(s): {last}", attempts.len()),
        &attempts,
        usage,
    ))
}

/// A proposal as `vimmer generate-from-media --json` prints it (and the desktop app returns):
/// the [`CutProposal`] fields plus `ok: true` and `retries`.
pub fn proposal_json(p: &CutProposal) -> Value {
    let mut v = serde_json::to_value(p).expect("a proposal serializes");
    v["ok"] = Value::Bool(true);
    v["retries"] = (p.attempts.len().saturating_sub(1) as u32).into();
    v
}

/// The language of a project (`project.json` `lang`), Chinese when it names none.
pub fn project_language(project: &Path) -> Language {
    match vimmer_media::project_language(project).as_deref() {
        Some("en") => Language::En,
        Some("ja") => Language::Ja,
        _ => Language::Zh,
    }
}

#[cfg(test)]
#[path = "cut_tests.rs"]
mod tests;
