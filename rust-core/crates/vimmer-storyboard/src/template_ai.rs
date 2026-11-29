//! A model fills a video template's slots from a description.
//!
//! The user says what the video is about; Claude writes one value per text or number slot
//! through `scripts/fill_template.py`. The reply is never trusted: it goes through
//! [`template::accept_reply`], which takes it slot by slot and turns down anything that does not
//! fit (too long, out of range, a color, a file, a key that is not a slot). Values turned down
//! for a slot the model may fill are sent back once with the reason; what was accepted is kept.
//! The model cannot change the template's structure, only say what goes in each place.
//!
//! **What is sent** (and nothing else): the template's name, description and guidance, its text
//! and number slots ([`template::ai_slots`]: id, label, kind, hint, limits, required, spoken,
//! example), the language, the description, and the material when the caller gives one (a
//! product page's text, its pictures named by id), and small copies of those pictures when the
//! caller gives them ([`PictureFile`], sent as images after their ids). No path, no timeline, no
//! project name.
//!
//! Nothing here writes a timeline: the result is the values, for the caller to show, edit and
//! pass to [`Template::fill`].

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use vimmer_media::{rough_tokens, run_limited, Limits, MediaError};

use crate::generate::{tail, Attempt, FailureKind, GenerateFailure, LlmHelper, Usage, ENV_API_KEY};
use crate::model::Language;
use crate::template::{self, AiSlot, SlotKind, Template};

/// A small writing task: the current Sonnet.
pub const DEFAULT_MODEL: &str = "claude-sonnet-5-5";
pub const MODELS: [&str; 3] = crate::cut::MODELS;
pub const DEFAULT_EFFORT: &str = "low";
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);
pub const MAX_DESCRIPTION_CHARS: usize = 4_000;
/// The material (a product page's text and pictures) may be longer than a description.
pub const MAX_MATERIAL_CHARS: usize = 40_000;
/// Pictures shown with the material, at most (`fill_template.py` checks the same).
pub const MAX_PICTURES: usize = 80;

/// A picture shown to the model after its id: a small JPEG the caller made (the helper reads
/// the file and sends it as an image; the path is not sent).
#[derive(Debug, Clone, PartialEq)]
pub struct PictureFile {
    pub id: String,
    pub file: PathBuf,
    pub width: u32,
    pub height: u32,
}

/// What a picture costs in input tokens (about width × height / 750), with its id.
pub fn picture_tokens(p: &PictureFile) -> u64 {
    (u64::from(p.width) * u64::from(p.height)).div_ceil(750) + 6
}
/// Values turned down are sent back this many times.
pub const MAX_RETRIES: u32 = 1;

/// Fixed input of every request (the instructions), for the estimate.
pub const PROMPT_TOKENS: u64 = 1_500;
/// Per slot: its entry in the reply schema (input), and its key and punctuation in the reply.
pub const SCHEMA_TOKENS_PER_SLOT: u64 = 25;
pub const OUTPUT_TOKENS_PER_SLOT: u64 = 12;
/// Output allowance besides the values: thinking at low effort, the note, the JSON's frame.
pub const OUTPUT_TOKENS_BASE: u64 = 700;

/// What to ask for.
#[derive(Debug, Clone)]
pub struct FillOptions {
    /// What the video is about, in the user's words.
    pub description: String,
    /// The language the values are written in.
    pub language: Language,
    pub model: String,
    pub effort: String,
    pub max_tokens: Option<u32>,
    pub timeout: Duration,
    /// When set, each raw API reply is saved here as `fill-reply-<attempt>.json`.
    pub record_dir: Option<PathBuf>,
    /// The source to write from, besides the description: a product page's text and pictures
    /// (`product_video::material`). Sent as data; every fact comes from it.
    pub material: Option<String>,
    /// Pictures shown with the material, each after its id (at most [`MAX_PICTURES`]).
    pub pictures: Vec<PictureFile>,
    /// What earlier calls for the same video wrote (`slot: value` lines), when a template is
    /// written in parts: this call's values fit them.
    pub written: Option<String>,
}

impl FillOptions {
    pub fn new(description: impl Into<String>, language: Language) -> Self {
        Self {
            description: description.into(),
            language,
            model: DEFAULT_MODEL.into(),
            effort: DEFAULT_EFFORT.into(),
            max_tokens: None,
            timeout: DEFAULT_TIMEOUT,
            record_dir: None,
            material: None,
            pictures: Vec::new(),
            written: None,
        }
    }
}

fn lang_code(l: Language) -> &'static str {
    match l {
        Language::Zh => "zh",
        Language::En => "en",
        Language::Ja => "ja",
    }
}

/// What is wrong with `opts` or the template for a fill, in words; `None` when it can be sent.
pub fn problem(template: &Template, opts: &FillOptions) -> Option<String> {
    let description = opts.description.trim();
    if description.is_empty() {
        return Some("the description is empty".into());
    }
    if description.chars().count() > MAX_DESCRIPTION_CHARS {
        return Some(format!("the description is longer than {MAX_DESCRIPTION_CHARS} characters"));
    }
    if opts.material.as_ref().is_some_and(|m| m.chars().count() > MAX_MATERIAL_CHARS) {
        return Some(format!("the material is longer than {MAX_MATERIAL_CHARS} characters"));
    }
    if opts.pictures.len() > MAX_PICTURES {
        return Some(format!("more than {MAX_PICTURES} pictures"));
    }
    if !MODELS.contains(&opts.model.as_str()) {
        return Some(format!("unknown model {} (one of {})", opts.model, MODELS.join(", ")));
    }
    if template::ai_slots(&template.meta).is_empty() {
        return Some(format!("template `{}` has no text or number slot to fill", template.meta.id));
    }
    None
}

/// One slot as the request carries it. A number slot without an upper limit has `max: null`.
fn slot_json(s: &AiSlot) -> Value {
    let mut v = json!({
        "id": s.id,
        "label": s.label,
        "kind": s.kind,
        "hint": s.hint,
        "max": Some(s.max).filter(|m| *m < f64::MAX),
        "min": s.min,
        "required": s.required,
        "spoken": s.spoken,
        "example": s.example,
    });
    if s.full_width {
        v["full_width"] = json!(true);
    }
    v
}

/// The helper's request (everything that is sent; see the module docs).
pub fn request(template: &Template, opts: &FillOptions, history: &[(String, String)]) -> Value {
    let m = &template.meta;
    let mut req = json!({
        "template": {"id": m.id, "name": m.name, "description": m.description, "guidance": m.guidance},
        "slots": template::ai_slots(m).iter().map(slot_json).collect::<Vec<_>>(),
        "description": opts.description.trim(),
        "language": lang_code(opts.language),
        "model": opts.model,
        "effort": opts.effort,
        "max_tokens": opts.max_tokens,
        "timeout_secs": opts.timeout.as_secs().max(1),
        "history": history.iter().map(|(a, f)| json!({"assistant": a, "feedback": f})).collect::<Vec<_>>(),
    });
    // Optional and repeated parts: how many items to write and which slots make one. Only sent
    // when the template has them, so the request of other templates is unchanged.
    let groups = template::ai_groups(m);
    if !groups.is_empty() {
        req["groups"] = serde_json::to_value(groups).expect("serializes");
    }
    if let Some(material) = opts.material.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        req["material"] = json!(material);
    }
    if let Some(w) = opts.written.as_deref().map(str::trim).filter(|w| !w.is_empty()) {
        req["written"] = json!(w);
    }
    if !opts.pictures.is_empty() {
        req["pictures"] = opts.pictures.iter().map(|p| json!({"id": p.id, "file": p.file})).collect();
    }
    req
}

// ---------------------------------------------------------------------------------------------
// The estimate

/// What a fill would cost (nothing is sent to compute it).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FillEstimate {
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// One call (the usual case), USD.
    pub usd: f64,
    pub model: String,
}

/// The estimate for filling `template` with `opts`. No request, no file read.
pub fn estimate(template: &Template, opts: &FillOptions) -> Result<FillEstimate, String> {
    let (p_in, p_out) = crate::understand::prices(&opts.model)
        .ok_or_else(|| format!("Unknown model {} (one of {}).", opts.model, MODELS.join(", ")))?;
    let m = &template.meta;
    let slots = template::ai_slots(m);
    // The user message: the template's own words, a few lines per slot, the description.
    let about = rough_tokens(&m.name) + rough_tokens(&m.description) + rough_tokens(&m.guidance);
    let listed: u64 = slots
        .iter()
        .map(|s| rough_tokens(&s.id) + rough_tokens(&s.label) + rough_tokens(&s.hint) + rough_tokens(&s.example.to_string()) + 20)
        .sum();
    let n = slots.len() as u64;
    let input = PROMPT_TOKENS + SCHEMA_TOKENS_PER_SLOT * n + about + listed + rough_tokens(opts.description.trim()) + opts.material.as_deref().map_or(0, rough_tokens) + opts.pictures.iter().map(picture_tokens).sum::<u64>() + opts.written.as_deref().map_or(0, rough_tokens) + 60;
    // The values: every text slot written to its limit (about 4 characters a token in English,
    // 2 in Chinese and Japanese, whose lines are also shorter than the limits allow).
    let per_token = if opts.language == Language::En { 4 } else { 2 };
    let text: u64 = slots.iter().filter(|s| s.kind == SlotKind::Text).map(|s| (s.max as u64 * if s.full_width && per_token == 4 { 2 } else { 1 }).div_ceil(per_token)).sum();
    let numbers = slots.iter().filter(|s| s.kind == SlotKind::Number).count() as u64 * 4;
    let output = OUTPUT_TOKENS_BASE + OUTPUT_TOKENS_PER_SLOT * n + text + numbers;
    // As `cut::estimate`: no cache hit, the instructions written to the cache.
    let usd = ((input as f64 + PROMPT_TOKENS as f64 * 0.25) * p_in + output as f64 * p_out) / 1e6;
    Ok(FillEstimate {
        input_tokens: input,
        output_tokens: output,
        usd: (usd * 1e6).round() / 1e6,
        model: opts.model.clone(),
    })
}

// ---------------------------------------------------------------------------------------------
// The helper and the one retry

/// What the model wrote, after the checks. Nothing has been written anywhere.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Filled {
    /// The accepted values, by slot id. A slot that is not here keeps its example (or what the
    /// user typed). For a template with groups, also each group's count under its id.
    pub values: Map<String, Value>,
    /// One line per value that was not taken, naming the slot's label and why.
    pub rejected: Vec<String>,
    /// What the model says it left out and why.
    pub note: Option<String>,
    /// Tokens and cost of every call made.
    pub usage: Usage,
    /// `usage.cost_usd`.
    pub usd: f64,
    /// The model that wrote the values (differs from the requested one after a fallback).
    pub model: String,
    pub attempts: Vec<Attempt>,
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

/// One reply, read: the values object as [`template::accept_reply`] takes it, and the note.
struct Read {
    values: Value,
    note: Option<String>,
}

/// Splits a raw reply into its `values` and `note`. A slot the model left blank counts as left
/// out (`accept_reply` would otherwise fill a required slot with the template's example and
/// report that as the model's value); an optional text may still be emptied on purpose.
fn read_reply(raw: &str, template: &Template) -> Read {
    let parsed: Value = serde_json::from_str(raw).unwrap_or(Value::Null);
    let note = parsed
        .get("note")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let mut values = parsed.get("values").cloned().unwrap_or(Value::Null);
    if let Some(map) = values.as_object_mut() {
        map.retain(|id, v| {
            let blank = match v {
                Value::Null => true,
                Value::String(s) => s.trim().is_empty(),
                _ => false,
            };
            let may_be_empty = template.slot(id).is_some_and(|s| !s.required && s.kind == SlotKind::Text) && v.is_string();
            !blank || may_be_empty
        });
    }
    Read { values, note }
}

/// The line of `rejected` about the slot labelled `label`.
fn line_about<'a>(rejected: &'a [String], label: &str) -> Option<&'a String> {
    let prefix = format!("{label}: ");
    rejected.iter().find(|r| r.starts_with(&prefix))
}

/// Asks Claude to fill `template` from `opts.description` and checks the reply.
///
/// `key_present`: whether the helper will have an API key (the caller knows; tests must not
/// depend on the real environment). Failures carry the kinds of every other model call here
/// (`no_api_key`, `auth`, `rate_limit`, `refusal`, `cancelled`, ...).
pub fn fill_with_model(
    helper: &LlmHelper,
    template: &Template,
    opts: &FillOptions,
    work_dir: &Path,
    limits: &Limits,
    key_present: bool,
) -> Result<Filled, GenerateFailure> {
    let mut attempts: Vec<Attempt> = Vec::new();
    let mut usage = Usage::default();
    let fail = |kind: FailureKind, message: String, attempts: &[Attempt], usage: Usage| GenerateFailure {
        kind,
        message,
        attempts: attempts.to_vec(),
        usage,
    };
    if let Some(why) = problem(template, opts) {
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
    let ai_slots = template::ai_slots(&template.meta);
    let call_limits = limits.with_timeout(opts.timeout);
    let mut history: Vec<(String, String)> = Vec::new();
    let mut values: Map<String, Value> = Map::new();
    let mut rejected: Vec<String> = Vec::new();
    // Slots whose value was turned down and sent back (id, label).
    let mut retried: Vec<(String, String)> = Vec::new();
    // What the first reply gave for the retried slots of a group's items: an item is judged whole,
    // so a value that fitted but went with its item stands unless the correction replaces it.
    let mut held = Map::new();
    let mut note = None;
    let mut model = opts.model.clone();
    for number in 1..=MAX_RETRIES + 1 {
        let body = request(template, opts, &history);
        let request_file = work_dir.join(format!("fill-request-{}-{number}.json", std::process::id()));
        fs::write(&request_file, body.to_string())
            .map_err(|e| fail(FailureKind::Helper, format!("cannot write {}: {e}", request_file.display()), &attempts, usage))?;
        let record = opts.record_dir.as_ref().map(|d| d.join(format!("fill-reply-{number}.json")));
        let output = run_limited(helper.fill_command(&request_file, record.as_deref()), &call_limits);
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
            model: reply.model.clone(),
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
        if let Some(m) = reply.model {
            model = m;
        }
        let raw = reply.reply_json.unwrap_or_default();
        let read = read_reply(&raw, template);
        let accepted = template::accept_reply(template, &read.values);
        if number == 1 {
            note = read.note;
            // What the model may fill and was turned down for (or left out of an item it began):
            // worth one more try.
            retried = ai_slots
                .iter()
                .filter(|s| !accepted.values.contains_key(&s.id))
                .filter(|s| read.values.get(&s.id).is_some() || line_about(&accepted.rejected, &s.label).is_some())
                .map(|s| (s.id.clone(), s.label.clone()))
                .collect();
            let in_item = |id: &str| template.meta.groups.iter().any(|g| g.item_of(id).is_some());
            if let Some(first) = read.values.as_object() {
                held = retried.iter().filter(|(id, _)| in_item(id)).filter_map(|(id, _)| Some((id.clone(), first.get(id)?.clone()))).collect();
            }
            values = accepted.values;
            rejected = accepted.rejected;
            if retried.is_empty() {
                attempts.push(attempt);
                break;
            }
            let feedback: Vec<String> = retried
                .iter()
                .map(|(id, label)| match line_about(&rejected, label) {
                    Some(line) => format!("`{id}`: {line}"),
                    None => format!("`{id}`: {label}: does not fit its slot"),
                })
                .collect();
            let feedback = feedback.join("\n");
            attempt.error = Some(feedback.clone());
            attempts.push(attempt);
            history.push((raw, feedback));
        } else {
            // The correction, checked together with what was kept (so an item of a group is
            // judged whole). A slot that is fixed loses its line; one that is still wrong gets the
            // newer reason; one the correction left out keeps its first.
            if read.note.is_some() {
                note = read.note;
            }
            let mut combined = values.clone();
            combined.extend(held.clone());
            if let Some(map) = read.values.as_object() {
                combined.extend(map.clone());
            }
            let accepted = template::accept_reply(template, &Value::Object(combined));
            for (id, label) in &retried {
                let old = line_about(&rejected, label).cloned();
                let newer = line_about(&accepted.rejected, label).cloned();
                if accepted.values.contains_key(id) || newer.is_some() {
                    rejected.retain(|r| Some(r) != old.as_ref());
                }
            }
            for line in accepted.rejected {
                if !rejected.contains(&line) {
                    rejected.push(line);
                }
            }
            values = accepted.values;
            attempts.push(attempt);
        }
    }
    // Groups: the items written, in order, and how many (a group the model left empty is not
    // the full sample but its least). A reply with no value at all says nothing about them.
    let values = if values.is_empty() { values } else { crate::template_groups::settle_counts(&template.meta.groups, &values) };
    Ok(Filled {
        values,
        rejected,
        note,
        usd: (usage.cost_usd * 1e6).round() / 1e6,
        usage,
        model,
        attempts,
    })
}

#[cfg(test)]
#[path = "template_ai_tests.rs"]
mod tests;
