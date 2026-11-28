//! A model maps a remake's scenes to the scene library (the alternative to the rules of
//! [`crate::remake::map`]), only when the person has seen what would be sent and agreed.
//!
//! **What is sent** is one text, [`message`], shown to the person in full before anything is
//! sent: the reference's format and length; the library scenes a remake can use in this format
//! (id, name, one line, their text slots with limits); and one *unit* per scene that stands alone
//! or per layout (each layout once, with at most [`SAMPLE_ROWS`] of its rows): its length, how it
//! starts, its texts by field name, its steps, what is said, and the rules' choice. No picture,
//! no file, no path, no project name. A system prompt (`prompts/remake_map.md`) goes with it.
//!
//! **The reply** (`scripts/remake_map.py` asks for it with a schema of required strings only:
//! optional properties made the API refuse a schema as too complex) is two lists: per unit a
//! `role`, a library `scene` and a `note`; and `fills` of `{unit, slot, from, text}` — a slot takes
//! the unit's field `from`, or the `text` written for it. For a layout, `from` must be a field:
//! the mapping is applied to every row of the layout here, not by the model.
//!
//! **Checks** ([`accept`]): a unit's scene must be one of those offered; a role one of [`ROLES`];
//! a fill's slot a text slot of that scene and its value within the slot's limit; `from` one of
//! the unit's fields. What is turned down is sent back once with the reasons ([`MAX_RETRIES`]).
//! A unit with no acceptable scene keeps the rules' mapping; slots the model left empty keep the
//! rules' values for that scene. If the call fails or nothing usable comes back, the whole
//! mapping is the rules' (the caller says so).

use std::fs;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use vimmer_media::{rough_tokens, run_limited, Limits, MediaError};

use crate::generate::{tail, Attempt, FailureKind, GenerateFailure, LlmHelper, Usage, ENV_API_KEY};
use crate::remake::map::{fit_text, map_scene, Mapping};
use crate::remake::outline::{OScene, Outline};
use crate::scene_template::{Format, SceneTemplate};
use crate::template::SlotKind;

pub const DEFAULT_MODEL: &str = "claude-sonnet-5-5";
pub const MODELS: [&str; 3] = crate::cut::MODELS;
pub const DEFAULT_EFFORT: &str = "low";
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(180);
pub const MAX_RETRIES: u32 = 1;
/// Rows of a layout shown to the model.
pub const SAMPLE_ROWS: usize = 3;
/// What a scene can be for.
pub const ROLES: [&str; 10] = ["hook", "intro", "problem", "point", "example", "explanation", "summary", "call_to_action", "ending", "other"];
/// The system prompt, for the estimate (tokens).
pub const PROMPT_TOKENS: u64 = 900;
/// Output per unit (its choice and three or four fills) and besides (thinking at low effort).
pub const OUTPUT_TOKENS_PER_UNIT: u64 = 140;
pub const OUTPUT_TOKENS_BASE: u64 = 900;

#[derive(Debug, Clone)]
pub struct MapOptions {
    pub model: String,
    pub effort: String,
    pub timeout: Duration,
    /// When set, each raw API reply is saved here as `remake-reply-<attempt>.json`.
    pub record_dir: Option<std::path::PathBuf>,
}

impl Default for MapOptions {
    fn default() -> Self {
        Self { model: DEFAULT_MODEL.into(), effort: DEFAULT_EFFORT.into(), timeout: DEFAULT_TIMEOUT, record_dir: None }
    }
}

/// One thing the model maps: a scene that stands alone, or a layout.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Unit {
    /// `scene 3` or `layout A`.
    pub id: String,
    /// Outline indices of its scenes (all of a layout's).
    pub scenes: Vec<usize>,
    pub layout: Option<String>,
}

/// The units of `o`: each layout once (at the place of its first scene), each other scene.
pub fn units(o: &Outline) -> Vec<Unit> {
    let mut out: Vec<Unit> = Vec::new();
    for (i, s) in o.scenes.iter().enumerate() {
        let shared = s.layout.as_ref().filter(|l| s.steps.len() < 2 && o.scenes.iter().filter(|x| x.layout.as_ref() == Some(l)).count() >= 2);
        match shared {
            Some(l) => match out.iter_mut().find(|u| u.layout.as_ref() == Some(l)) {
                Some(u) => u.scenes.push(i),
                None => out.push(Unit { id: format!("layout {l}"), scenes: vec![i], layout: Some(l.clone()) }),
            },
            None => out.push(Unit { id: format!("scene {}", s.n), scenes: vec![i], layout: None }),
        }
    }
    out
}

/// The fields of one scene, by name: its texts (`title`, `body 1`, ..., `label 1`, ...), each
/// step's (`step 1`, ...) and what is said (`said`). For a layout row, the layout's slot names.
pub fn fields(s: &OScene) -> Vec<(String, String)> {
    if !s.slots.is_empty() {
        let mut f: Vec<(String, String)> = s.slots.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        if let Some(sp) = s.speech.as_deref().filter(|t| !t.is_empty()) {
            f.push(("said".into(), sp.to_string()));
        }
        return f;
    }
    let mut f = Vec::new();
    let mut counts = std::collections::BTreeMap::new();
    for t in &s.texts {
        let role = match t.role {
            crate::remake::outline::Role::Title => "title",
            crate::remake::outline::Role::Body => "body",
            crate::remake::outline::Role::Label => "label",
        };
        let n = counts.entry(role).or_insert(0);
        *n += 1;
        f.push((format!("{role} {n}"), t.text.clone()));
    }
    for (k, st) in s.steps.iter().enumerate() {
        f.push((format!("step {}", k + 1), st.text.join(" / ")));
    }
    if let Some(sp) = s.speech.as_deref().filter(|t| !t.is_empty()) {
        f.push(("said".into(), sp.to_string()));
    }
    f
}

/// The library scenes a remake may use in `format`: those with a version for it and no picture
/// or clip to fill (a remake brings no pictures).
pub fn offered(library: &[SceneTemplate], format: Format) -> Vec<&SceneTemplate> {
    library
        .iter()
        .filter(|t| t.supports(format))
        .filter(|t| !t.meta.slots.iter().any(|s| matches!(s.kind, SlotKind::Image | SlotKind::Video)))
        .collect()
}

fn text_slots(t: &SceneTemplate) -> impl Iterator<Item = &crate::template::Slot> {
    t.meta.slots.iter().filter(|s| s.kind == SlotKind::Text && !s.spoken)
}

fn trunc(s: &str, n: usize) -> String {
    let t: String = s.chars().take(n).collect();
    if s.chars().count() > n {
        format!("{t}…")
    } else {
        t
    }
}

/// The text sent to the model (everything that is sent besides the fixed system prompt).
pub fn message(o: &Outline, rules: &[Mapping], library: &[SceneTemplate], units: &[Unit]) -> String {
    let format = if o.orientation == "portrait" { Format::Portrait } else { Format::Landscape };
    let mut m = String::new();
    m.push_str(&format!(
        "Reference video: {} ({}x{}), {:.0} s, {} shots, speech language: {}.\n\n",
        o.orientation,
        o.width,
        o.height,
        o.duration_ms as f64 / 1000.0,
        o.scenes.len(),
        o.language.as_deref().unwrap_or("unknown")
    ));
    m.push_str("Library scenes you may choose (id: name. what it is. text slots as id (label, max characters, required or optional)):\n");
    for t in offered(library, format) {
        let slots: Vec<String> = text_slots(t)
            .map(|s| format!("{} ({}, {}, {})", s.id, s.label, s.max.map_or(200, |x| x as usize), if s.required { "required" } else { "optional" }))
            .collect();
        m.push_str(&format!("- {}: {}. {} Slots: {}\n", t.meta.id, t.meta.name, t.meta.summary, slots.join("; ")));
    }
    m.push_str(&format!("\nRoles: {}.\n\nUnits:\n", ROLES.join(", ")));
    for u in units {
        let first = &o.scenes[u.scenes[0]];
        let rule = &rules[u.scenes[0]];
        m.push_str(&format!("\n## {}\n", u.id));
        if let Some(l) = &u.layout {
            let total: u64 = u.scenes.iter().map(|&i| o.scenes[i].duration_ms).sum();
            m.push_str(&format!(
                "{} scenes share layout {l} (about {:.0} s each). Map its fields once; the same mapping fills every row. Sample rows:\n",
                u.scenes.len(),
                total as f64 / u.scenes.len() as f64 / 1000.0
            ));
            for &i in u.scenes.iter().take(SAMPLE_ROWS) {
                let s = &o.scenes[i];
                m.push_str(&format!("- row (scene {}):\n", s.n));
                for (k, v) in fields(s) {
                    m.push_str(&format!("    {k}: {}\n", trunc(&v, 160)));
                }
            }
        } else {
            m.push_str(&format!(
                "Scene {} of {}, {:.1} s, starts with a {}{}.\n",
                first.n,
                o.scenes.len(),
                first.duration_ms as f64 / 1000.0,
                first.starts,
                if first.steps.len() >= 2 { format!(", {} parts highlighted in turn", first.steps.len()) } else { String::new() }
            ));
            for (k, v) in fields(first) {
                m.push_str(&format!("  {k}: {}\n", trunc(&v, 400)));
            }
        }
        m.push_str(&format!("  rules' choice: {}\n", rule.template));
    }
    m
}

/// What a mapping by the model would cost, before anything is sent.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Estimate {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub usd: f64,
    pub model: String,
}

pub fn estimate(message: &str, units: usize, opts: &MapOptions) -> Result<Estimate, String> {
    let (p_in, p_out) = crate::understand::prices(&opts.model).ok_or_else(|| format!("unknown model {} (one of {})", opts.model, MODELS.join(", ")))?;
    let input = PROMPT_TOKENS + rough_tokens(message) + 300;
    let output = OUTPUT_TOKENS_BASE + OUTPUT_TOKENS_PER_UNIT * units as u64;
    // One call, the system prompt written to the cache; a retry would add about as much again.
    let usd = ((input as f64 + PROMPT_TOKENS as f64 * 0.25) * p_in + output as f64 * p_out) / 1e6;
    Ok(Estimate { input_tokens: input, output_tokens: output, usd: (usd * 1e6).round() / 1e6, model: opts.model.clone() })
}

// ---------------------------------------------------------------------------------------------
// The reply

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct Choice {
    pub unit: String,
    pub role: String,
    pub scene: String,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct Fill {
    pub unit: String,
    pub slot: String,
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub text: String,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct Reply {
    #[serde(default)]
    pub units: Vec<Choice>,
    #[serde(default)]
    pub fills: Vec<Fill>,
}

/// The checked result: a mapping per outline scene, and what was turned down.
#[derive(Debug, Clone, PartialEq)]
pub struct Accepted {
    pub maps: Vec<Mapping>,
    /// Units the model's choice was taken for.
    pub taken: usize,
    pub rejected: Vec<String>,
    /// Units the reply did not (usably) cover, which keep the rules' mapping.
    pub missing: Vec<String>,
}

/// Checks `reply` against the units and the library and builds every scene's mapping (see the
/// module docs). `rules` is the rules' mapping, kept for whatever the reply does not settle.
pub fn accept(o: &Outline, rules: &[Mapping], library: &[SceneTemplate], units: &[Unit], reply: &Reply, model: &str) -> Accepted {
    let format = if o.orientation == "portrait" { Format::Portrait } else { Format::Landscape };
    let offered = offered(library, format);
    let mut maps = rules.to_vec();
    let mut rejected = Vec::new();
    let mut missing = Vec::new();
    let mut taken = 0;
    for c in &reply.units {
        if !units.iter().any(|u| u.id == c.unit) {
            rejected.push(format!("`{}` is not a unit", c.unit));
        }
    }
    for u in units {
        let Some(c) = reply.units.iter().find(|c| c.unit == u.id) else {
            missing.push(u.id.clone());
            continue;
        };
        let Some(t) = offered.iter().find(|t| t.meta.id == c.scene) else {
            rejected.push(format!("{}: `{}` is not one of the library scenes offered", u.id, c.scene));
            missing.push(u.id.clone());
            continue;
        };
        let role = if ROLES.contains(&c.role.as_str()) {
            Some(c.role.clone())
        } else {
            rejected.push(format!("{}: role `{}` is not one of {}", u.id, c.role, ROLES.join(", ")));
            None
        };
        let fills: Vec<&Fill> = reply.fills.iter().filter(|f| f.unit == u.id).collect();
        // Check the fills once, against the first scene's fields (a layout's rows share names).
        let names: Vec<String> = fields(&o.scenes[u.scenes[0]]).into_iter().map(|(k, _)| k).collect();
        let mut good: Vec<&Fill> = Vec::new();
        for f in fills {
            let Some(slot) = t.slot(&f.slot).filter(|s| s.kind == SlotKind::Text && !s.spoken) else {
                rejected.push(format!("{}: `{}` is not a text slot of {}", u.id, f.slot, t.meta.id));
                continue;
            };
            if !f.from.is_empty() && !names.contains(&f.from) {
                rejected.push(format!("{}: {}: `{}` is not one of its fields ({})", u.id, slot.label, f.from, names.join(", ")));
                continue;
            }
            if f.from.is_empty() {
                let max = slot.max.map_or(200, |m| m as usize);
                if f.text.chars().count() > max {
                    rejected.push(format!("{}: {}: is {} characters; at most {max} fit", u.id, slot.label, f.text.chars().count()));
                    continue;
                }
            }
            good.push(f);
        }
        taken += 1;
        for &i in &u.scenes {
            let s = &o.scenes[i];
            let shape = rules[i].shape;
            // The rules' placement for the chosen scene, then the model's fills over it.
            let mut m = map_scene(library, format, s, shape, &t.meta.id);
            let row: Vec<(String, String)> = fields(s);
            for f in &good {
                let value = if f.from.is_empty() {
                    f.text.clone()
                } else {
                    match row.iter().find(|(k, _)| *k == f.from) {
                        Some((_, v)) => v.clone(),
                        None => continue,
                    }
                };
                // The library scene draws its own quotation marks.
                let value = if f.slot == "quote" || f.slot == "author" {
                    value.trim().trim_matches(|c: char| "“”\"「」『』«»—–- ".contains(c)).to_string()
                } else {
                    value
                };
                let slot = t.slot(&f.slot).expect("checked");
                let max = slot.max.map_or(200, |m| m as usize);
                let (v, cut) = fit_text(&value, max);
                if cut {
                    m.shortened.push(format!("{}: {} → {} characters", slot.label, value.chars().count(), v.chars().count()));
                }
                m.values.insert(f.slot.clone(), Value::String(v));
                m.left_out.retain(|x| *x != value);
            }
            crate::remake::map::no_examples(t, &mut m);
            m.role = role.clone();
            m.by = model.to_string();
            maps[i] = m;
        }
    }
    Accepted { maps, taken, rejected, missing }
}

// ---------------------------------------------------------------------------------------------
// The call

/// What came back from the model, checked. Nothing has been written.
#[derive(Debug, Clone)]
pub struct Mapped {
    pub accepted: Accepted,
    pub usage: Usage,
    pub model: String,
    pub attempts: Vec<Attempt>,
    pub seconds: f64,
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
    error: Option<HelperErr>,
}

#[derive(Deserialize)]
struct HelperErr {
    kind: String,
    message: String,
}

/// The request file the helper reads.
pub fn request(message: &str, opts: &MapOptions, history: &[(String, String)]) -> Value {
    json!({
        "message": message,
        "model": opts.model,
        "effort": opts.effort,
        "timeout_secs": opts.timeout.as_secs().max(1),
        "history": history.iter().map(|(a, f)| json!({"assistant": a, "feedback": f})).collect::<Vec<_>>(),
    })
}

/// Asks the model (after the person agreed; the caller is responsible for asking) and checks
/// the reply, with one retry for what was turned down.
#[allow(clippy::too_many_arguments)]
pub fn map_with_model(
    helper: &LlmHelper,
    o: &Outline,
    rules: &[Mapping],
    library: &[SceneTemplate],
    opts: &MapOptions,
    work_dir: &Path,
    limits: &Limits,
    key_present: bool,
) -> Result<Mapped, GenerateFailure> {
    let started = std::time::Instant::now();
    let mut attempts: Vec<Attempt> = Vec::new();
    let mut usage = Usage::default();
    let fail = |kind: FailureKind, message: String, attempts: &[Attempt], usage: Usage| GenerateFailure { kind, message, attempts: attempts.to_vec(), usage };
    if !MODELS.contains(&opts.model.as_str()) {
        return Err(fail(FailureKind::Helper, format!("unknown model {} (one of {})", opts.model, MODELS.join(", ")), &attempts, usage));
    }
    if !key_present {
        return Err(fail(FailureKind::NoApiKey, format!("{ENV_API_KEY} is not set; export it in ~/.zshrc and open a new shell"), &attempts, usage));
    }
    let setup = |e: std::io::Error| fail(FailureKind::Helper, format!("cannot prepare the Claude helper: {e}"), &[], Usage::default());
    helper.install_files().map_err(setup)?;
    fs::create_dir_all(work_dir).map_err(setup)?;
    if let Some(d) = &opts.record_dir {
        fs::create_dir_all(d).map_err(setup)?;
    }
    let units = units(o);
    let text = message(o, rules, library, &units);
    let mut history: Vec<(String, String)> = Vec::new();
    let mut model = opts.model.clone();
    let mut best: Option<(Reply, Accepted)> = None;
    for number in 1..=MAX_RETRIES + 1 {
        let body = request(&text, opts, &history);
        let file = work_dir.join(format!("remake-request-{}-{number}.json", std::process::id()));
        fs::write(&file, body.to_string()).map_err(|e| fail(FailureKind::Helper, format!("cannot write {}: {e}", file.display()), &attempts, usage))?;
        let record = opts.record_dir.as_ref().map(|d| d.join(format!("remake-reply-{number}.json")));
        let output = run_limited(helper.remake_command(&file, record.as_deref()), &limits.with_timeout(opts.timeout));
        let _ = fs::remove_file(&file);
        let output = match output {
            Ok(o) => o,
            Err(MediaError::Cancelled) => return Err(fail(FailureKind::Cancelled, format!("cancelled during attempt {number}"), &attempts, usage)),
            Err(MediaError::TimedOut { secs }) => return Err(fail(FailureKind::TimedOut, format!("no answer within {secs} s (attempt {number})"), &attempts, usage)),
            Err(e) => return Err(fail(FailureKind::Helper, format!("cannot run {}: {e}", helper.python.display()), &attempts, usage)),
        };
        let stdout = String::from_utf8_lossy(&output.stdout);
        let reply: Option<HelperReply> = stdout.lines().rev().find(|l| !l.trim().is_empty()).and_then(|l| serde_json::from_str(l).ok());
        let Some(reply) = reply else {
            return Err(fail(
                FailureKind::Helper,
                format!("the helper exited with {} and printed no result: {}", output.status, tail(&String::from_utf8_lossy(&output.stderr), 3)),
                &attempts,
                usage,
            ));
        };
        let call = reply.usage.unwrap_or_default();
        usage.add(&call);
        let mut attempt = Attempt { attempt: number, model: reply.model.clone(), stop_reason: reply.stop_reason, usage: call, error: None, warnings: reply.warnings };
        if !reply.ok {
            let (kind, msg) = reply.error.map_or(("unknown".into(), "the helper reported a failure".into()), |e| (e.kind, e.message));
            attempt.error = Some(msg.clone());
            attempts.push(attempt);
            if best.is_some() {
                break;
            }
            let kind = match kind.as_str() {
                "no_api_key" => FailureKind::NoApiKey,
                "sdk_missing" | "usage" | "input" => FailureKind::Helper,
                _ => FailureKind::Api(kind),
            };
            return Err(fail(kind, msg, &attempts, usage));
        }
        if let Some(m) = reply.model {
            model = m;
        }
        let raw = reply.reply_json.unwrap_or_default();
        let parsed: Reply = serde_json::from_str(&raw).unwrap_or_default();
        // The correction is merged over the first reply: its units and fills replace those of
        // the units it covers.
        let merged = match &best {
            Some((first, _)) => {
                let redone: Vec<&str> = parsed.units.iter().map(|c| c.unit.as_str()).collect();
                let mut r = first.clone();
                r.units.retain(|c| !redone.contains(&c.unit.as_str()));
                r.units.extend(parsed.units.clone());
                let refilled: Vec<&str> = parsed.fills.iter().map(|f| f.unit.as_str()).collect();
                r.fills.retain(|f| !refilled.contains(&f.unit.as_str()));
                r.fills.extend(parsed.fills.clone());
                r
            }
            None => parsed,
        };
        let accepted = accept(o, rules, library, &units, &merged, &model);
        let again = !accepted.rejected.is_empty() || !accepted.missing.is_empty();
        if again {
            let mut lines = accepted.rejected.clone();
            lines.extend(accepted.missing.iter().map(|m| format!("{m}: no usable choice")));
            attempt.error = Some(lines.join("\n"));
            history.push((raw, lines.join("\n")));
        }
        attempts.push(attempt);
        best = Some((merged, accepted));
        if !again {
            break;
        }
    }
    let (_, accepted) = best.expect("at least one reply");
    if accepted.taken == 0 {
        return Err(fail(FailureKind::Invalid, format!("no usable choice in the reply: {}", accepted.rejected.join("; ")), &attempts, usage));
    }
    Ok(Mapped { accepted, usage, model, attempts, seconds: started.elapsed().as_secs_f64() })
}
