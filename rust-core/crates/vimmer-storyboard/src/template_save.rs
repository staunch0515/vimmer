//! Save as template: a finished project becomes a video template of the user's own
//! ([`crate::template`]), so a good video can be made again with other words and pictures.
//!
//! [`propose`] reads the project's timeline and decides, by rules (local, nothing is sent), what
//! is content and becomes a field, and what is design and stays as it is; the user corrects that
//! on a review screen ([`Choices`]), and [`build`] writes the template. [`save_project`] does the
//! whole of it for a project folder: it copies the files the template needs, so the folder is a
//! normal template folder that can be copied to another computer.
//!
//! The rules (see `docs/另存为模板-报告.md` for the reasoning, with examples):
//!
//! - **Content**: what is written or shown in one scene: texts (text layers, the scene text,
//!   lower thirds, chart and ring labels), narration, pictures and clips, numbers that stand
//!   alone (counters, chart values, rings), the logo, and the brand colours (the one or two
//!   saturated colours the video uses in several places). **Design**: shapes, fixed labels,
//!   backgrounds as colours, sounds, music, the scene masters' own layouts, positions, timing.
//! - **One field per thing**: the same text in several places (the title in the intro and the
//!   outro; a narration that says exactly what the screen shows) is one field, as is the same
//!   picture, clip or colour. A narration that only contains a screen text stays its own field.
//! - **Repeated parts**: the instances of one scene master, and runs of consecutive scenes with
//!   the same layout, are a group ("Repeats 3 times: can be 2 to 6"). Within a group, a text that
//!   is the same in every item and short ("Step", "PRO TIP") or that only numbers the items
//!   ("Step 1", "02") stays fixed; one that is the same in every item and longer is one field for
//!   all. More items than the project had are copies of its items (their examples in turn).
//! - **Narration**: one spoken field per scene (what the scene says), because the narration sets
//!   each scene's length and a model writes it scene by scene; a repeated item carries its own.
//! - **Limits**: a text may grow by about half (at least a few characters), never past what the
//!   box holds at its font size (text in Vimmer does not shrink to fit); a scene master's own
//!   limit is kept. Numbers keep their number of digits.
//!
//! The template's timeline is the project's source: instance scenes are written as their master,
//! values and overrides (their derived layers are not kept), shared layers once; files named by
//! id become paths of the template's own `assets/`. Filled with its examples it gives the
//! project's video again ([`same_video`] checks that).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::template::{self, text_length, Slot, SlotKind, Template, TemplateMeta, FULL_WIDTH, MAX_GOOD_FOR, MAX_SUMMARY, MAX_TAG, SCHEMA};
use crate::template_groups::{Group, ITEM_KEY};

/// Where user templates live: a folder of this name in the projects folder.
pub const USER_TEMPLATES_DIR: &str = "My templates";
/// Most items a repeated part may get.
pub const MAX_ITEMS: usize = 12;
/// The least a repeated part keeps.
pub const MIN_ITEMS: usize = 2;
/// Longest template name.
pub const MAX_NAME: usize = 60;

// ---------------------------------------------------------------------------------------------
// The proposal

/// One proposed field (a slot of the template), or a thing that stays fixed (`keep: false`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Field {
    pub id: String,
    pub label: String,
    pub kind: SlotKind,
    /// The project's content: what the field holds when left blank.
    pub example: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    /// The text is spoken (narration).
    #[serde(default)]
    pub spoken: bool,
    /// The text is also spoken (a narration that says exactly this).
    #[serde(default)]
    pub also_spoken: bool,
    #[serde(default = "yes")]
    pub required: bool,
    /// A field (true) or fixed (false).
    pub keep: bool,
    /// The scene it is first shown in (index); none for the whole video (colours, shared layers).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<usize>,
    /// Every scene it is used in.
    #[serde(default)]
    pub scenes: Vec<usize>,
    /// The group and the 1-based item it belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<usize>,
    /// Its place in the group's items: fields of the items at the same place are one choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<String>,
    /// The reason for the proposal, in a few words ("Same in every tip", "Shown in 2 scenes").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// What the form says under the field.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hint: String,
    /// The example with the group's count in place of its number (`{{count.tip}} tips`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counted: Option<String>,
    /// Where it is in the prepared timeline (JSON pointers; informative: saving proposes again).
    #[serde(default)]
    pub places: Vec<String>,
    /// Only numbers the items: renumbered in copies.
    #[serde(skip)]
    positional: bool,
}

fn yes() -> bool {
    true
}

/// A repeated part.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupProposal {
    pub id: String,
    /// "Tips".
    pub label: String,
    /// "tip".
    pub item: String,
    /// The scenes of each item (indexes), in order.
    pub scenes: Vec<Vec<usize>>,
    /// The project's number of items (the sample).
    pub count: usize,
    pub min: usize,
    pub max: usize,
    /// `master`: instances of one scene master; `layout`: scenes laid out the same.
    pub source: String,
    pub keep: bool,
}

/// A scene as the review shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneProposal {
    pub index: usize,
    pub id: String,
    pub label: String,
    pub duration_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<usize>,
    /// It may be offered as a part that can be left out: it is in the middle and has fields of
    /// its own.
    pub can_be_optional: bool,
    pub optional: bool,
}

/// What Vimmer proposes for a project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Proposal {
    pub name: String,
    pub description: String,
    pub summary: String,
    pub good_for: Vec<String>,
    pub guidance: String,
    pub orientation: String,
    pub duration_s: u32,
    /// `full-width` when the texts are mostly Chinese, Japanese or Korean.
    pub limits: String,
    pub poster_ms: u64,
    pub scenes: Vec<SceneProposal>,
    pub fields: Vec<Field>,
    pub groups: Vec<GroupProposal>,
    /// Things worth knowing that are kept as they are (hand-written subtitles, recordings).
    pub notes: Vec<String>,
}

/// The user's corrections. Anything left out keeps the proposal.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Choices {
    pub name: Option<String>,
    pub description: Option<String>,
    pub summary: Option<String>,
    pub good_for: Option<Vec<String>>,
    pub guidance: Option<String>,
    pub poster_ms: Option<u64>,
    /// About how long the video is (the editor knows it after narration).
    pub duration_s: Option<u32>,
    pub fields: BTreeMap<String, FieldChoice>,
    pub groups: BTreeMap<String, GroupChoice>,
    /// Scenes (ids) that may be left out.
    pub optional: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FieldChoice {
    pub keep: Option<bool>,
    pub label: Option<String>,
    pub max: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GroupChoice {
    pub keep: Option<bool>,
    pub min: Option<usize>,
    pub max: Option<usize>,
}

// ---------------------------------------------------------------------------------------------
// JSON pointers

fn esc(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

/// Sets the value at `ptr`, adding missing keys (and objects) on the way.
fn set_at(v: &mut Value, ptr: &str, new: Value) -> bool {
    if let Some(slot) = v.pointer_mut(ptr) {
        *slot = new;
        return true;
    }
    let Some((parent, last)) = ptr.rsplit_once('/') else { return false };
    let key = last.replace("~1", "/").replace("~0", "~");
    if v.pointer(parent).is_none() && !parent.is_empty() && !set_at(v, parent, Value::Object(Map::new())) {
        return false;
    }
    match v.pointer_mut(parent) {
        Some(Value::Object(o)) => {
            o.insert(key, new);
            true
        }
        Some(p @ Value::Null) => {
            let mut o = Map::new();
            o.insert(key, new);
            *p = Value::Object(o);
            true
        }
        _ => false,
    }
}

// ---------------------------------------------------------------------------------------------
// Preparing the timeline: its source form

/// The project's timeline as a template keeps it: instance scenes as their master, values,
/// overrides and own layers; the shared layers only in `components`; nothing only a render
/// writes. Files must already be named by path. Deriving it again ([`vimmer_dsl::components::materialize`])
/// gives the same scenes.
pub fn source_form(timeline: &Value) -> Value {
    let mut out = timeline.clone();
    let masters: Vec<Value> = out["components"]["scenes"].as_array().cloned().unwrap_or_default();
    let shared: BTreeSet<String> = out["components"]["layers"].as_array().into_iter().flatten().filter_map(|l| l["id"].as_str().map(str::to_string)).collect();
    let mut errors = Vec::new();
    let flat = vimmer_dsl::components::flattened(&masters, &mut errors);
    for scene in out["scenes"].as_array_mut().into_iter().flatten() {
        let Some(o) = scene.as_object_mut() else { continue };
        o.remove("text_pages");
        o.remove("avatar_clip");
        let layers: Vec<Value> = o.get("layers").and_then(Value::as_array).cloned().unwrap_or_default();
        let mut layers: Vec<Value> = layers.into_iter().filter(|l| !l["id"].as_str().is_some_and(|id| shared.contains(id))).collect();
        if let Some(f) = o.get("master").and_then(Value::as_str).and_then(|m| flat.get(m)) {
            let master_layers: Vec<Value> = f.master["scene"]["layers"].as_array().cloned().unwrap_or_default();
            let ids: BTreeSet<String> = master_layers.iter().filter_map(|l| l["id"].as_str().map(str::to_string)).collect();
            let each: Vec<String> = master_layers.iter().filter(|l| l.get("$each").is_some()).filter_map(|l| l["id"].as_str().map(str::to_string)).collect();
            layers.retain(|l| {
                let id = l["id"].as_str().unwrap_or("");
                !ids.contains(id) && !each.iter().any(|b| is_copy_of(id, b))
            });
            let mut own = Map::new();
            for key in ["id", "master", "values", "overrides"] {
                if let Some(v) = o.get(key) {
                    own.insert(key.into(), v.clone());
                }
            }
            if !layers.is_empty() {
                own.insert("layers".into(), Value::Array(layers));
            }
            *o = own;
        } else {
            o.insert("layers".into(), Value::Array(layers));
        }
    }
    out
}

fn is_copy_of(id: &str, base: &str) -> bool {
    id.strip_prefix(base).and_then(|r| r.strip_prefix('-')).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

// ---------------------------------------------------------------------------------------------
// Candidates

/// One place with content, before fields are merged.
#[derive(Debug, Clone)]
struct Cand {
    kind: SlotKind,
    value: Value,
    /// Where it is (JSON pointers); more than one for a bound text.
    places: Vec<String>,
    /// Its place in the scene, the same in a scene laid out alike or another instance of its master.
    pos: String,
    scene: Option<usize>,
    /// "Title", "Voice", a master slot's label.
    role: String,
    /// A slug for ids ("title", "headline").
    key: String,
    spoken: bool,
    /// Limit from the box (text) or a master slot (text, number).
    max: Option<f64>,
    min: Option<f64>,
    /// A master slot's own limit: kept as it is.
    fixed_max: bool,
    required: bool,
}

fn humanize(id: &str) -> Option<String> {
    let words: Vec<&str> = id.split(|c: char| c == '-' || c == '_' || c == ' ').filter(|w| !w.is_empty()).collect();
    if words.is_empty() || words.iter().any(|w| !w.chars().all(|c| c.is_alphabetic())) {
        return None;
    }
    let generic = ["text", "txt", "layer", "l", "t", "img", "image", "pic", "video", "clip", "copy", "new", "scene", "s", "shape", "counter", "num", "item"];
    if words.iter().all(|w| generic.contains(&w.to_lowercase().as_str())) || words.iter().any(|w| w.len() > 14) {
        return None;
    }
    let known: &[(&str, &str)] = &[
        ("cta", "Button"),
        ("cta label", "Button"),
        ("kicker", "Line above the title"),
        ("eyebrow", "Line above the title"),
        ("body", "Text"),
        ("copy", "Text"),
        ("desc", "Description"),
        ("hero", "Main picture"),
        ("bg", "Background picture"),
        ("site", "Web address"),
        ("url", "Web address"),
        ("link", "Web address"),
        ("stat", "Number"),
        ("num", "Number"),
        ("sub", "Subtitle"),
        ("subhead", "Subtitle"),
        ("tagline", "Tagline"),
        ("cap", "Caption"),
    ];
    let lower = words.join(" ").to_lowercase();
    if let Some((_, h)) = known.iter().find(|(k, _)| *k == lower) {
        return Some((*h).to_string());
    }
    let s = words.join(" ");
    let mut c = s.chars();
    Some(c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default())
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('_') && !out.is_empty() {
            out.push('_');
        }
    }
    let out = out.trim_end_matches('_').to_string();
    if out.is_empty() {
        "x".into()
    } else {
        out.chars().take(24).collect::<String>().trim_end_matches('_').to_string()
    }
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF)
}

/// Context for the limits: the frame, and whether limits count full-width characters.
#[derive(Clone, Copy)]
struct Frame {
    w: f64,
    h: f64,
    full_width: bool,
}

/// How much text a text layer's box holds, in the limit's units.
fn text_capacity(layer: &Value, frame: Frame, now: f64) -> f64 {
    let font = layer["font_size"].as_f64().unwrap_or(0.05).max(0.005) * frame.h;
    let width = layer["width"].as_f64().unwrap_or(0.8).max(0.02) * frame.w;
    let line_h = layer["line_height"].as_f64().unwrap_or(1.2).max(0.8) * font;
    // A full-width character is about 1 em wide; a letter about half (as `text_length` counts).
    let per_line = if frame.full_width { width / font } else { width / (font * 0.55) };
    let per_line = per_line.max(1.0);
    let lines_now = (now / per_line).ceil().max(1.0);
    let lines = match layer["height"].as_f64() {
        Some(h) if h > 0.0 => (h * frame.h / line_h).floor().max(1.0),
        // A big headline keeps its lines; smaller text may take one more.
        _ if layer["font_size"].as_f64().unwrap_or(0.05) >= 0.06 => lines_now,
        _ => lines_now + 1.0,
    };
    let room_below = ((1.0 - layer["y"].as_f64().unwrap_or(0.0)) * frame.h / line_h).floor().max(1.0);
    (per_line * lines.min(room_below).min(8.0) * 0.92).floor()
}

/// A text's limit: about half again its length (at least a few characters more), within `cap`.
fn text_limit(len: f64, cap: Option<f64>) -> f64 {
    let grown = (len * 1.5).max(len + 10.0);
    let grown = (grown / 5.0).ceil() * 5.0;
    let limit = match cap {
        Some(c) => grown.min(c),
        None => grown,
    };
    limit.max(len.ceil()).max(1.0)
}

fn spoken_limit(len: f64, fixed_ms: Option<u64>, full_width: bool) -> f64 {
    let grown = ((len * 1.5).max(len + 20.0) / 10.0).ceil() * 10.0;
    // A scene of a fixed length holds about 15 letters (4.5 full-width characters) a second.
    let cap = fixed_ms.map(|ms| ms as f64 / 1000.0 * if full_width { 4.5 } else { 15.0 });
    match cap {
        Some(c) => grown.min(c.floor()).max(len.ceil()),
        None => grown,
    }
}

fn number_max(v: f64) -> f64 {
    let digits = (v.abs().trunc().max(1.0)).log10().floor() + 1.0;
    (10f64.powf(digits) - 1.0).max(99.0)
}

fn is_media_path(s: &str) -> bool {
    !s.is_empty() && !s.starts_with('/') && !s.contains("://") && !s.contains("..") && !s.starts_with("asset:") && !s.contains('\\') && !s.contains('%')
}

/// Collects the candidates of one layer at `base` (a JSON pointer to it).
fn layer_cands(layer: &Value, base: &str, scene: Option<usize>, frame: Frame, out: &mut Vec<Cand>) {
    let id = layer["id"].as_str().unwrap_or("");
    let name = humanize(id);
    let text = |field: &str, role: String, key: String, cap_from: Option<&Value>, out: &mut Vec<Cand>| {
        let Some(s) = layer[field].as_str() else { return };
        if s.trim().is_empty() || s.contains("{{") || s.contains("[[") {
            return;
        }
        let len = text_length(s.trim(), frame.full_width);
        let cap = cap_from.map(|l| text_capacity(l, frame, len));
        out.push(Cand {
            kind: SlotKind::Text,
            value: Value::String(s.trim().to_string()),
            places: vec![format!("{base}/{field}")],
            pos: String::new(),
            scene,
            role,
            key,
            spoken: false,
            max: Some(text_limit(len, cap)),
            min: None,
            fixed_max: false,
            required: true,
        });
    };
    let number = |field: &str, role: String, key: String, max: f64, out: &mut Vec<Cand>| {
        let Some(n) = layer[field].as_f64() else { return };
        out.push(Cand {
            kind: SlotKind::Number,
            value: layer[field].clone(),
            places: vec![format!("{base}/{field}")],
            pos: String::new(),
            scene,
            role,
            key,
            spoken: false,
            max: Some(max.max(n)),
            min: Some(if n < 0.0 { -number_max(n) } else { 0.0 }),
            fixed_max: false,
            required: true,
        });
    };
    match layer["kind"].as_str().unwrap_or("") {
        "text" => {
            let role = name.clone().unwrap_or_else(|| "Text".into());
            text("text", role, slug(id), Some(layer), out);
        }
        "image" | "video" => {
            let Some(src) = layer["src"].as_str() else { return };
            if !is_media_path(src) {
                return;
            }
            let video = layer["kind"] == "video";
            let logo = id.to_lowercase().contains("logo") || src.to_lowercase().contains("logo");
            let role = if logo { "Logo".to_string() } else { name.clone().unwrap_or_else(|| if video { "Clip".into() } else { "Picture".into() }) };
            out.push(Cand {
                kind: if video { SlotKind::Video } else { SlotKind::Image },
                value: Value::String(src.to_string()),
                places: vec![format!("{base}/src")],
            pos: String::new(),
                scene,
                key: slug(&role),
                role,
                spoken: false,
                max: None,
                min: None,
                fixed_max: false,
                required: true,
                });
        }
        "lower_third" => {
            let role = name.clone().unwrap_or_else(|| "Name".into());
            let font = json!({"font_size": layer["font_size"].as_f64().unwrap_or(0.045), "width": layer["width"], "y": layer["y"], "height": 0.12});
            text("title", role.clone(), slug(&role), Some(&font), out);
            let small = json!({"font_size": layer["font_size"].as_f64().unwrap_or(0.045) * 0.7, "width": layer["width"], "y": layer["y"], "height": 0.08});
            text("subtitle", format!("{role} detail"), format!("{}_detail", slug(&role)), Some(&small), out);
        }
        "counter" => {
            let role = name.clone().unwrap_or_else(|| "Number".into());
            let to = layer["to"].as_f64().unwrap_or(0.0);
            number("to", role.clone(), slug(&role), number_max(to), out);
        }
        "progress_ring" => {
            let role = name.clone().unwrap_or_else(|| "Ring".into());
            let v = layer["value"].as_f64().unwrap_or(0.0);
            // A ring without its number shown is a decoration.
            if !layer["show_label"].as_bool().unwrap_or(false) && layer["label"].as_str().is_none_or(|l| l.trim().is_empty()) {
                return;
            }
            number("value", format!("{role} value"), format!("{}_value", slug(&role)), if v <= 100.0 { 100.0 } else { number_max(v) }, out);
            let font = json!({"font_size": 0.04, "width": layer["width"], "y": layer["y"], "height": 0.06});
            text("label", format!("{role} label"), format!("{}_label", slug(&role)), Some(&font), out);
        }
        "bar_chart" => {
            let bars = layer["bars"].as_array().cloned().unwrap_or_default();
            let top = bars.iter().filter_map(|b| b["value"].as_f64()).fold(0.0, f64::max);
            let max = layer["max"].as_f64().unwrap_or_else(|| number_max(top * 2.0));
            let width = layer["width"].as_f64().unwrap_or(0.6) / bars.len().max(1) as f64;
            for (k, b) in bars.iter().enumerate() {
                let bb = format!("{base}/bars/{k}");
                if let Some(label) = b["label"].as_str().filter(|s| !s.trim().is_empty() && !s.contains("{{") && !s.contains("[[")) {
                    let len = text_length(label.trim(), frame.full_width);
                    let cap = text_capacity(&json!({"font_size": layer["font_size"].as_f64().unwrap_or(0.03), "width": width.max(0.08), "y": 0.9, "height": 0.08}), frame, len);
                    out.push(Cand {
                        kind: SlotKind::Text,
                        value: Value::String(label.trim().to_string()),
                        places: vec![format!("{bb}/label")],
            pos: String::new(),
                        scene,
                        role: format!("Bar {} label", k + 1),
                        key: format!("bar_{}_label", k + 1),
                        spoken: false,
                        max: Some(text_limit(len, Some(cap))),
                        min: None,
                        fixed_max: false,
                        required: true,
                                });
                }
                if let Some(v) = b["value"].as_f64() {
                    out.push(Cand {
                        kind: SlotKind::Number,
                        value: b["value"].clone(),
                        places: vec![format!("{bb}/value")],
            pos: String::new(),
                        scene,
                        role: format!("Bar {} value", k + 1),
                        key: format!("bar_{}_value", k + 1),
                        spoken: false,
                        max: Some(max.max(v)),
                        min: Some(0.0f64.min(v)),
                        fixed_max: false,
                        required: true,
                                });
                }
            }
        }
        _ => {}
    }
}

/// The candidates of scene `i` (a scene of the prepared timeline), in a fixed order: the scene's
/// own fields, then its layers.
fn scene_cands(tl: &Value, i: usize, frame: Frame, masters: &BTreeMap<String, vimmer_dsl::components::Flat>, notes: &mut Vec<String>) -> Vec<Cand> {
    let scene = &tl["scenes"][i];
    let base = format!("/scenes/{i}");
    let mut out = Vec::new();
    let fixed_ms = (scene["duration_mode"] == "fixed").then(|| scene["duration_ms"].as_u64()).flatten();
    let recorded = scene["audio"].is_object();
    if let Some(master) = scene["master"].as_str().and_then(|m| masters.get(m)) {
        let values = scene["values"].as_object().cloned().unwrap_or_default();
        for slot in master.master["slots"].as_array().into_iter().flatten() {
            let Some(sid) = slot["id"].as_str() else { continue };
            let kind: SlotKind = serde_json::from_value(slot["kind"].clone()).unwrap_or(SlotKind::Text);
            let spoken = slot["spoken"].as_bool().unwrap_or(false);
            if spoken && recorded {
                continue;
            }
            let value = values.get(sid).filter(|v| !v.is_null()).cloned().unwrap_or_else(|| slot["example"].clone());
            if value.as_str().is_some_and(|s| s.contains("{{") || s.contains("[[")) {
                continue;
            }
            if matches!(kind, SlotKind::Image | SlotKind::Video) && !value.as_str().is_some_and(is_media_path) {
                continue;
            }
            let value = match (&value, kind) {
                (Value::String(s), SlotKind::Text) => Value::String(s.trim().to_string()),
                _ => value,
            };
            let len = value.as_str().map_or(0.0, |s| text_length(s, frame.full_width));
            let own_max = slot["max"].as_f64();
            let max = match kind {
                SlotKind::Text if spoken => Some(own_max.unwrap_or_else(|| spoken_limit(len, fixed_ms, frame.full_width)).max(len.ceil())),
                SlotKind::Text => Some(own_max.unwrap_or_else(|| text_limit(len, None)).max(len.ceil())),
                SlotKind::Number => own_max.or_else(|| value.as_f64().map(number_max)),
                _ => None,
            };
            out.push(Cand {
                kind,
                places: vec![format!("{base}/values/{}", esc(sid))],
                pos: format!("slot:{sid}"),
                scene: Some(i),
                role: slot["label"].as_str().unwrap_or(sid).to_string(),
                key: slug(sid),
                spoken,
                max,
                min: slot["min"].as_f64().or(if kind == SlotKind::Number { Some(0.0f64.min(value.as_f64().unwrap_or(0.0))) } else { None }),
                fixed_max: own_max.is_some(),
                required: slot["required"].as_bool().unwrap_or(true) && !value.as_str().is_some_and(|s| s.is_empty()),
                value,
                });
        }
    } else {
        if let Some(text) = scene["text"].as_str().filter(|t| !t.trim().is_empty() && !t.contains("{{") && !t.contains("[[")) {
            let len = text_length(text.trim(), frame.full_width);
            out.push(Cand {
                kind: SlotKind::Text,
                value: Value::String(text.trim().to_string()),
                places: vec![format!("{base}/text")],
            pos: "scene:text".into(),
                scene: Some(i),
                role: "Text".into(),
                key: "text".into(),
                spoken: false,
                max: Some(text_limit(len, Some(len.max(400.0)))),
                min: None,
                fixed_max: false,
                required: true,
                });
        }
        if let Some(said) = scene["narration"]["text"].as_str().filter(|t| !t.trim().is_empty() && !t.contains("{{") && !t.contains("[[")) {
            if !recorded {
                let len = text_length(said.trim(), frame.full_width);
                out.push(Cand {
                    kind: SlotKind::Text,
                    value: Value::String(said.trim().to_string()),
                    places: vec![format!("{base}/narration/text")],
            pos: "scene:voice".into(),
                    scene: Some(i),
                    role: "Voice".into(),
                    key: "voice".into(),
                    spoken: true,
                    max: Some(spoken_limit(len, fixed_ms, frame.full_width)),
                    min: None,
                    fixed_max: false,
                    required: true,
                        });
            }
        }
        if let Some(img) = scene["image"].as_str().filter(|s| is_media_path(s)) {
            out.push(Cand {
                kind: SlotKind::Image,
                value: Value::String(img.into()),
                places: vec![format!("{base}/image")],
            pos: "scene:image".into(),
                scene: Some(i),
                role: "Picture".into(),
                key: "picture".into(),
                spoken: false,
                max: None,
                min: None,
                fixed_max: false,
                required: true,
                });
        }
        if let Some(src) = scene["video"]["src"].as_str().filter(|s| is_media_path(s)) {
            out.push(Cand {
                kind: SlotKind::Video,
                value: Value::String(src.into()),
                places: vec![format!("{base}/video/src")],
            pos: "scene:video".into(),
                scene: Some(i),
                role: "Clip".into(),
                key: "clip".into(),
                spoken: false,
                max: None,
                min: None,
                fixed_max: false,
                required: true,
                });
        }
    }
    if recorded && scene["narration"].is_object() {
        notes.push(format!("Scene {} plays its own recording, which the template keeps.", i + 1));
    }
    // Bound fields (a text that follows a master's count) keep their binding: the field is the
    // bound value, and the layer's own copy (derived from it) gets the same placeholder.
    let bound: Vec<(usize, Value)> = tl["components"]["bound"].as_array().into_iter().flatten().cloned().enumerate().filter(|(_, b)| b["scene"] == scene["id"]).collect();
    for (k, layer) in scene["layers"].as_array().into_iter().flatten().enumerate() {
        let lb = format!("{base}/layers/{k}");
        let mut own = Vec::new();
        layer_cands(layer, &lb, Some(i), frame, &mut own);
        // Bound texts hold `[[…]]`, so they are not candidates yet: take them from the bound value.
        for (b, bv) in bound.iter().filter(|(_, b)| b["layer"] == layer["id"]) {
            let Some(field) = bv["field"].as_str() else { continue };
            own.retain(|c| c.places[0] != format!("{lb}/{field}"));
            let Some(v) = bv["value"].as_str().filter(|_| layer["kind"] == "text" && field == "text") else { continue };
            let len = text_length(v, frame.full_width);
            out.push(Cand {
                kind: SlotKind::Text,
                value: Value::String(v.trim().to_string()),
                places: vec![format!("/components/bound/{b}/value"), format!("{lb}/{field}")],
                pos: format!("layer:{k}:{field}"),
                scene: Some(i),
                role: humanize(layer["id"].as_str().unwrap_or("")).unwrap_or_else(|| "Text".into()),
                key: slug(layer["id"].as_str().unwrap_or("text")),
                spoken: false,
                max: Some(text_limit(len, Some(text_capacity(layer, frame, len)))),
                min: None,
                fixed_max: false,
                required: true,
            });
        }
        for mut c in own {
            c.pos = format!("layer:{k}:{}", c.places[0].strip_prefix(&lb).unwrap_or(""));
            out.push(c);
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Groups

fn round(x: Option<f64>, scale: f64) -> i64 {
    x.map_or(-1, |v| (v * scale).round() as i64)
}

/// What makes two plain scenes "laid out the same": their layers' kinds, boxes and sizes, and
/// which scene fields they use.
fn layout_of(scene: &Value) -> Option<String> {
    if scene.get("master").is_some() {
        return None;
    }
    let mut parts = vec![format!(
        "t{} n{} i{} v{} a{}",
        scene["text"].is_string() as u8,
        scene["narration"].is_object() as u8,
        scene["image"].is_string() as u8,
        scene["video"].is_object() as u8,
        scene["audio"].is_object() as u8
    )];
    for l in scene["layers"].as_array().into_iter().flatten() {
        parts.push(format!(
            "{}:{},{},{},{},{}",
            l["kind"].as_str().unwrap_or(""),
            round(l["x"].as_f64(), 100.0),
            round(l["y"].as_f64(), 100.0),
            round(l["width"].as_f64(), 100.0),
            round(l["height"].as_f64(), 100.0),
            round(l["font_size"].as_f64(), 1000.0)
        ));
    }
    Some(parts.join("|"))
}

/// The digits of `s` that number item `k` (`Step 2`, `02`, `2/5`): the text with them taken out.
fn positional_shape(s: &str, k: usize) -> Option<String> {
    let mut out = String::new();
    let mut found = false;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() {
            let mut num = String::from(c);
            while let Some(d) = chars.peek().filter(|d| d.is_ascii_digit()) {
                num.push(*d);
                chars.next();
            }
            if !found && num.parse::<usize>().ok() == Some(k) {
                found = true;
                out.push('#');
            } else {
                out.push_str(&num);
            }
        } else {
            out.push(c);
        }
    }
    let letters = out.chars().filter(|c| c.is_alphabetic()).count();
    (found && letters <= 12).then_some(out)
}

/// `s` with the first number `from` (its zero padding kept) written as `to`.
fn renumber(s: &str, from: usize, to: usize) -> String {
    let mut out = String::new();
    let mut done = false;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() {
            let mut num = String::from(c);
            while let Some(d) = chars.peek().filter(|d| d.is_ascii_digit()) {
                num.push(*d);
                chars.next();
            }
            if !done && num.parse::<usize>().ok() == Some(from) {
                done = true;
                out.push_str(&format!("{:0width$}", to, width = num.len()));
            } else {
                out.push_str(&num);
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// A role as said in a scene: "Wrap title" in the scene "Wrap" is its "Title".
fn role_in(scene: &str, role: &str) -> String {
    let (s, r) = (scene.to_lowercase(), role.to_lowercase());
    let stem = s.trim_end_matches(|c: char| c.is_ascii_digit() || c == ' ');
    for prefix in [s.as_str(), stem] {
        if !prefix.is_empty() && r.starts_with(prefix) && r.len() > prefix.len() + 1 && r.as_bytes()[prefix.len()] == b' ' {
            let rest = &role[prefix.len() + 1..];
            let mut c = rest.chars();
            return c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default();
        }
    }
    if r == s || r == stem {
        return "Text".into();
    }
    role.to_string()
}

fn is_label(s: &str) -> bool {
    s.chars().count() <= 14 && s.split_whitespace().count() <= 2
}

fn plural(word: &str) -> String {
    if word.is_empty() {
        return "Parts".into();
    }
    let mut c = word.chars();
    let first: String = c.next().map(|f| f.to_uppercase().collect()).unwrap_or_default();
    let rest = c.as_str();
    if !word.is_ascii() {
        return format!("{first}{rest}");
    }
    if word.ends_with('s') || word.ends_with('x') {
        format!("{first}{rest}es")
    } else if word.ends_with('y') && !word.ends_with("ay") && !word.ends_with("ey") && !word.ends_with("oy") {
        format!("{first}{}ies", &rest[..rest.len().saturating_sub(1)])
    } else {
        format!("{first}{rest}s")
    }
}

/// The common stem of scene ids `tip-1`, `tip-2` → `tip`.
fn id_stem(ids: &[&str]) -> Option<String> {
    let stems: BTreeSet<String> = ids
        .iter()
        .map(|id| id.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches(['-', '_']).to_string())
        .collect();
    let stem = stems.into_iter().next().filter(|_| ids.iter().all(|id| id.chars().any(|c| c.is_ascii_digit())))?;
    let generic = ["s", "scene", "sc", "page", "p", ""];
    (!generic.contains(&stem.to_lowercase().as_str()) && stem.chars().all(|c| c.is_alphabetic() || c == '-' || c == '_'))
        .then(|| stem.replace(['-', '_'], " ").to_lowercase())
}

// ---------------------------------------------------------------------------------------------
// Propose

/// What a project is called and where its files are, for the proposal's texts.
#[derive(Debug, Clone, Default)]
pub struct ProjectInfo {
    pub name: String,
}

/// Vimmer's proposal for a prepared timeline (files by path, [`source_form`]).
pub fn propose(source: &Value, info: &ProjectInfo) -> Proposal {
    let tl = source;
    let scenes = tl["scenes"].as_array().cloned().unwrap_or_default();
    let n = scenes.len();
    let (fw, fh) = (tl["resolution"]["width"].as_f64().unwrap_or(1920.0), tl["resolution"]["height"].as_f64().unwrap_or(1080.0));
    let orientation = if fh > fw { "portrait" } else { "landscape" };
    // Limits in full-width characters when most of the text is CJK.
    let mut all = Vec::new();
    template::walk_strings(&tl["scenes"], &mut all);
    let letters: usize = all.iter().map(|s| s.chars().filter(|c| c.is_alphabetic()).count()).sum();
    let cjk: usize = all.iter().map(|s| s.chars().filter(|c| is_cjk(*c)).count()).sum();
    let full_width = letters > 0 && cjk * 10 >= letters * 3;
    let frame = Frame { w: fw, h: fh, full_width };
    let masters_raw: Vec<Value> = tl["components"]["scenes"].as_array().cloned().unwrap_or_default();
    let mut errors = Vec::new();
    let masters = vimmer_dsl::components::flattened(&masters_raw, &mut errors);
    let master_name = |id: &str| -> String {
        masters_raw.iter().find(|m| m["id"].as_str() == Some(id)).and_then(|m| m["name"].as_str()).map(str::to_string).or_else(|| humanize(id)).unwrap_or_else(|| "Part".into())
    };
    let mut notes = Vec::new();

    // Scene labels.
    let mut instance_no: BTreeMap<String, usize> = BTreeMap::new();
    let mut scene_props: Vec<SceneProposal> = Vec::new();
    for (i, s) in scenes.iter().enumerate() {
        let id = s["id"].as_str().unwrap_or("").to_string();
        let label = match s["master"].as_str() {
            Some(m) => {
                let k = instance_no.entry(m.to_string()).or_insert(0);
                *k += 1;
                format!("{} {k}", master_name(m))
            }
            None => {
                // The id's name without its number (numbers are added below where names repeat).
                let stem = id.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches(['-', '_']);
                let named = match stem.to_lowercase().as_str() {
                    "cta" => Some("Call to action".to_string()),
                    "bg" | "hero" | "body" | "copy" | "site" | "url" | "link" | "stat" => None,
                    _ => humanize(stem),
                };
                named.unwrap_or_else(|| format!("Scene {}", i + 1))
            }
        };
        let duration_ms = s["duration_ms"].as_u64().unwrap_or_else(|| s["master"].as_str().and_then(|m| masters.get(m)).and_then(|f| f.master["scene"]["duration_ms"].as_u64()).unwrap_or(0));
        scene_props.push(SceneProposal { index: i, id, label, duration_ms, group: None, item: None, can_be_optional: false, optional: false });
    }
    // A name several ordinary scenes share is numbered: "Chapter 1", "Chapter 2".
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for s in scene_props.iter().filter(|s| scenes[s.index].get("master").is_none()) {
        *seen.entry(s.label.clone()).or_insert(0) += 1;
    }
    let mut nth: BTreeMap<String, usize> = BTreeMap::new();
    for s in scene_props.iter_mut().filter(|s| scenes[s.index].get("master").is_none()) {
        if seen[&s.label] > 1 {
            let k = nth.entry(s.label.clone()).or_insert(0);
            *k += 1;
            s.label = format!("{} {k}", s.label);
        }
    }

    // Candidates, scene by scene, then the shared layers and the brand.
    let mut per_scene: Vec<Vec<Cand>> = (0..n).map(|i| scene_cands(tl, i, frame, &masters, &mut notes)).collect();
    let mut shared_cands = Vec::new();
    for (k, l) in tl["components"]["layers"].as_array().into_iter().flatten().enumerate() {
        let base = format!("/components/layers/{k}");
        layer_cands(l, &base, None, frame, &mut shared_cands);
        for (key, patch) in l["per_scene"].as_object().into_iter().flatten() {
            let mut own = Vec::new();
            let merged = {
                let mut m = l.clone();
                for (f, v) in patch.as_object().into_iter().flatten() {
                    m[f] = v.clone();
                }
                m
            };
            layer_cands(&merged, &format!("{base}/per_scene/{}", esc(key)), None, frame, &mut own);
            // Only what the patch itself says.
            own.retain(|c| patch.get(c.places[0].rsplit('/').next().unwrap_or("")).is_some());
            shared_cands.extend(own);
        }
    }
    for c in shared_cands.iter_mut() {
        c.role = humanize(tl.pointer(c.places[0].rsplit_once('/').map_or("", |(p, _)| p)).and_then(|l| l["id"].as_str()).unwrap_or("")).map_or(c.role.clone(), |h| if c.kind == SlotKind::Text { h } else { c.role.clone() });
    }
    if let Some(src) = tl["brand"]["logo"]["src"].as_str().filter(|s| is_media_path(s)) {
        shared_cands.push(Cand {
            kind: SlotKind::Image,
            value: Value::String(src.into()),
            places: vec!["/brand/logo/src".into()],
            pos: String::new(),
            scene: None,
            role: "Logo".into(),
            key: "logo".into(),
            spoken: false,
            max: None,
            min: None,
            fixed_max: false,
            required: true,
        });
    }

    // Repeated parts. (scenes of each item, label, item name, source)
    struct G {
        id: String,
        label: String,
        item: String,
        scenes: Vec<usize>,
        source: &'static str,
    }
    let mut gs: Vec<G> = Vec::new();
    let mut in_group = vec![false; n];
    let mut by_master: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, s) in scenes.iter().enumerate() {
        if let Some(m) = s["master"].as_str().filter(|m| masters.contains_key(*m)) {
            by_master.entry(m.to_string()).or_default().push(i);
        }
    }
    let mut ordered: Vec<(String, Vec<usize>)> = by_master.into_iter().filter(|(_, v)| v.len() >= 2).collect();
    ordered.sort_by_key(|(_, v)| v[0]);
    for (m, items) in ordered {
        let name = master_name(&m);
        let item = name.to_lowercase();
        for &i in &items {
            in_group[i] = true;
        }
        gs.push(G { id: slug(&m), label: plural(&name), item, scenes: items, source: "master" });
    }
    let mut i = 0;
    while i < n {
        let Some(layout) = (!in_group[i]).then(|| layout_of(&scenes[i])).flatten() else {
            i += 1;
            continue;
        };
        let mut j = i + 1;
        while j < n && !in_group[j] && layout_of(&scenes[j]).as_deref() == Some(layout.as_str()) {
            j += 1;
        }
        let run: Vec<usize> = (i..j).collect();
        let shapes: BTreeSet<Vec<(String, String, bool)>> = run.iter().map(|&k| per_scene[k].iter().map(|c| (c.pos.clone(), format!("{:?}", c.kind), c.spoken)).collect()).collect();
        if run.len() >= 2 && shapes.len() == 1 && shapes.iter().next().is_some_and(|s| !s.is_empty()) {
            let ids: Vec<&str> = run.iter().map(|&k| scenes[k]["id"].as_str().unwrap_or("")).collect();
            // "tip-1", "tip-2": tips. A layout's name ("feature left", from the scene library) or
            // no common name: parts.
            let item = id_stem(&ids).filter(|w| !w.contains(' ')).unwrap_or_else(|| "part".into());
            for &k in &run {
                in_group[k] = true;
            }
            gs.push(G { id: slug(&item), label: plural(&item), item, scenes: run, source: "layout" });
        }
        i = j;
    }
    // Unique group ids.
    let mut used_ids: BTreeSet<String> = BTreeSet::new();
    for g in gs.iter_mut() {
        let mut id = g.id.clone();
        let mut k = 2;
        while used_ids.contains(&id) || id == "accent_color" || id == "second_color" {
            id = format!("{}_{k}", g.id);
            k += 1;
        }
        used_ids.insert(id.clone());
        g.id = id;
    }

    // The scenes of a layout group are called by its items: "Part 1", "Part 2".
    for g in gs.iter().filter(|g| g.source == "layout") {
        let mut c = g.item.chars();
        let name: String = c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default();
        for (k, &s) in g.scenes.iter().enumerate() {
            scene_props[s].label = format!("{name} {}", k + 1);
        }
    }
    // Item positions: the same place in each item. Equal everywhere: a label (fixed) or one field
    // for all; numbering the items: fixed and renumbered in copies.
    let mut fields: Vec<Field> = Vec::new();
    let mut loose: Vec<Cand> = Vec::new(); // to be merged (one field per thing)
    let mut groups: Vec<GroupProposal> = Vec::new();
    for g in gs.iter() {
        let count = g.scenes.len();
        // The places every item has, in the first item's order; the others are each scene's own.
        let positions: Vec<String> = per_scene[g.scenes[0]]
            .iter()
            .map(|c| c.pos.clone())
            .filter(|pos| g.scenes.iter().all(|&s| per_scene[s].iter().filter(|c| &c.pos == pos).count() == 1))
            .collect();
        for &s in &g.scenes {
            let (shared, own): (Vec<Cand>, Vec<Cand>) = per_scene[s].drain(..).partition(|c| positions.contains(&c.pos));
            per_scene[s] = shared;
            loose.extend(own.into_iter().filter(|c| !c.value.as_str().is_some_and(str::is_empty)));
        }
        let mut keep_any = false;
        let mut item_fields: Vec<Field> = Vec::new();
        let mut item_keys: BTreeSet<String> = BTreeSet::new();
        for (p, pos) in positions.iter().enumerate() {
            let cands: Vec<Cand> = g.scenes.iter().map(|&s| per_scene[s].iter().find(|c| &c.pos == pos).cloned().expect("every item has it")).collect();
            let texts: Vec<String> = cands.iter().map(|c| match &c.value {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            }).collect();
            let pos_key = {
                let mut k = cands[0].key.clone();
                let mut n = 2;
                while item_keys.contains(&k) {
                    k = format!("{}_{n}", cands[0].key);
                    n += 1;
                }
                item_keys.insert(k.clone());
                k
            };
            let all_equal = texts.iter().all(|t| t == &texts[0]);
            if all_equal && texts[0].is_empty() {
                continue; // nothing in any item: stays as it is
            }
            if all_equal && !(cands[0].kind == SlotKind::Text && is_label(&texts[0])) {
                // One thing shown in every item: one field (merged with the rest below).
                for c in cands {
                    loose.push(c);
                }
                continue;
            }
            let positional = cands[0].kind == SlotKind::Text && {
                let shapes: Vec<Option<String>> = texts.iter().enumerate().map(|(k, t)| positional_shape(t, k + 1)).collect();
                shapes.iter().all(|s| s.is_some()) && shapes.iter().all(|s| s == &shapes[0])
            };
            let label_fixed = all_equal; // a short label, the same in every item
            let keep = !positional && !label_fixed;
            keep_any |= keep;
            for (k, c) in cands.into_iter().enumerate() {
                let scene_label = &scene_props[g.scenes[k]].label;
                let why = if positional {
                    format!("Numbers the {}s", g.item)
                } else if label_fixed {
                    format!("Same in every {}", g.item)
                } else {
                    String::new()
                };
                let label = if c.spoken { format!("Voice: {}", scene_label.to_lowercase()) } else { format!("{scene_label}: {}", role_in(scene_label, &c.role)) };
                item_fields.push(Field {
                    id: format!("{}_{}_{}", g.id, k + 1, pos_key),
                    label,
                    kind: c.kind,
                    example: c.value.clone(),
                    max: c.max,
                    min: c.min,
                    spoken: c.spoken,
                    also_spoken: false,
                    required: c.required,
                    keep,
                    scene: c.scene,
                    scenes: c.scene.into_iter().collect(),
                    group: Some(g.id.clone()),
                    item: Some(k + 1),
                    position: Some(format!("{p}:{pos_key}")),
                    why,
                    hint: String::new(),
                    counted: None,
                    places: c.places.clone(),
                    positional,
                });
            }
        }
        // Items of one shape: the widest limit of a place applies to all of its items.
        let mut widest: BTreeMap<String, f64> = BTreeMap::new();
        for f in &item_fields {
            if let (Some(p), Some(m)) = (&f.position, f.max) {
                let e = widest.entry(p.clone()).or_insert(m);
                *e = e.max(m);
            }
        }
        for f in item_fields.iter_mut() {
            if let Some(m) = f.position.as_ref().and_then(|p| widest.get(p)) {
                f.max = Some(*m);
            }
            if f.kind == SlotKind::Text && f.example.as_str().is_some_and(str::is_empty) {
                f.required = false;
            }
        }
        // Required: one value for every item at a place.
        let mut optional_pos: BTreeSet<String> = BTreeSet::new();
        for f in &item_fields {
            if !f.required {
                optional_pos.insert(f.position.clone().unwrap_or_default());
            }
        }
        for f in item_fields.iter_mut() {
            if optional_pos.contains(f.position.as_deref().unwrap_or("")) {
                f.required = false;
            }
        }
        let max = (count * 2).min(count + 3).clamp(count, MAX_ITEMS.max(count));
        groups.push(GroupProposal {
            id: g.id.clone(),
            label: g.label.clone(),
            item: g.item.clone(),
            scenes: g.scenes.iter().map(|&s| vec![s]).collect(),
            count,
            min: MIN_ITEMS.min(count),
            max,
            source: g.source.into(),
            keep: keep_any,
        });
        for (k, &s) in g.scenes.iter().enumerate() {
            scene_props[s].group = Some(g.id.clone());
            scene_props[s].item = Some(k + 1);
        }
        fields.extend(item_fields);
    }
    // Scenes not in a group: their candidates are loose.
    for (s, cands) in per_scene.iter_mut().enumerate() {
        if !in_group[s] {
            loose.extend(cands.drain(..).filter(|c| !c.value.as_str().is_some_and(str::is_empty)));
        }
    }
    loose.extend(shared_cands);

    // Colours: the brand's, else the one or two saturated colours used in several places.
    let mut color_places: BTreeMap<String, (Vec<String>, BTreeSet<usize>)> = BTreeMap::new();
    collect_colors(tl, "", None, &mut color_places);
    let mut colors: Vec<(String, String)> = Vec::new(); // (hex, label)
    if let Some(p) = tl["brand"]["colors"]["primary"].as_str().filter(|c| template::is_color(c)) {
        colors.push((p.to_string(), "Brand color".into()));
    }
    let mut ranked: Vec<(&String, usize, usize)> = color_places
        .iter()
        .filter(|(hex, _)| saturated(hex))
        .map(|(hex, (places, scenes))| (hex, scenes.len(), places.len()))
        .filter(|(_, scenes, places)| *scenes >= 2 || *places >= 3)
        .collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then(b.2.cmp(&a.2)).then(a.0.cmp(b.0)));
    for (hex, _, _) in ranked {
        if colors.len() >= 2 {
            break;
        }
        if colors.iter().any(|(h, _)| h.eq_ignore_ascii_case(hex)) {
            continue;
        }
        let label = if colors.is_empty() { "Accent color" } else { "Second color" };
        colors.push((hex.clone(), label.into()));
    }
    for (k, (hex, label)) in colors.iter().enumerate() {
        let Some((places, scenes)) = color_places.get(hex) else { continue };
        // A group's item colour equal everywhere was merged above; per-item colours stay theirs.
        let taken: BTreeSet<&String> = fields.iter().flat_map(|f| f.places.iter()).collect();
        let places: Vec<String> = places.iter().filter(|p| !taken.contains(p)).cloned().collect();
        let id = if k == 0 { "accent_color" } else { "second_color" };
        loose.retain(|c| !(c.kind == SlotKind::Color && c.value.as_str() == Some(hex.as_str()) && c.places.iter().all(|x| places.contains(x))));
        fields.push(Field {
            id: id.into(),
            label: label.clone(),
            kind: SlotKind::Color,
            example: Value::String(hex.clone()),
            max: None,
            min: None,
            spoken: false,
            also_spoken: false,
            required: true,
            keep: true,
            scene: None,
            scenes: scenes.iter().copied().collect(),
            group: None,
            item: None,
            position: None,
            why: format!("Used in {} places", places.len()),
            hint: "Used for the accents of the whole video.".into(),
            counted: None,
            places,
            positional: false,
        });
    }

    // One field per thing: the same text (shown or spoken), picture or clip.
    let mut merged: Vec<(String, Vec<Cand>)> = Vec::new();
    for c in loose {
        if c.kind == SlotKind::Color && colors.iter().any(|(h, _)| c.value.as_str() == Some(h.as_str())) {
            // Taken by the colour above.
            if let Some(f) = fields.iter_mut().find(|f| f.kind == SlotKind::Color && f.example == c.value) {
                for x in &c.places {
                    if !f.places.contains(x) {
                        f.places.push(x.clone());
                    }
                }
            }
            continue;
        }
        let key = match (&c.kind, &c.value) {
            (SlotKind::Text, Value::String(s)) => format!("text:{s}"),
            (SlotKind::Image | SlotKind::Video, Value::String(s)) => format!("file:{s}"),
            (SlotKind::Color, Value::String(s)) => format!("color:{s}"),
            _ => format!("one:{}", c.places[0]),
        };
        match merged.iter_mut().find(|(k, _)| *k == key) {
            Some((_, list)) => list.push(c),
            None => merged.push((key, vec![c])),
        }
    }
    let mut used: BTreeSet<String> = fields.iter().map(|f| f.id.clone()).collect();
    // The ids of the items a group may get (copies) are taken too.
    for g in &groups {
        for f in fields.iter().filter(|f| f.group.as_deref() == Some(g.id.as_str()) && f.item == Some(1)) {
            for k in 1..=g.max {
                used.insert(f.id.replacen(&format!("{}_1_", g.id), &format!("{}_{k}_", g.id), 1));
            }
        }
    }
    used.extend(groups.iter().map(|g| g.id.clone()));
    for (_, list) in merged {
        // The first shown place names it; a spoken one only when it is only spoken.
        let first = list.iter().find(|c| !c.spoken).unwrap_or(&list[0]).clone();
        let spoken = list.iter().all(|c| c.spoken);
        let also_spoken = !spoken && list.iter().any(|c| c.spoken);
        let mut scenes_of: Vec<usize> = list.iter().filter_map(|c| c.scene).collect();
        scenes_of.sort();
        scenes_of.dedup();
        let scene_label = first.scene.map(|s| scene_props[s].label.clone());
        let label = match (&scene_label, spoken) {
            (Some(s), true) => format!("Voice: {}", s.to_lowercase()),
            (Some(s), false) => format!("{s}: {}", role_in(s, &first.role)),
            (None, _) if first.kind == SlotKind::Text => format!("{} (every scene)", first.role),
            (None, _) => first.role.clone(),
        };
        let base_id = match (first.scene, spoken) {
            (Some(s), true) => format!("voice_{}", slug(&scene_props[s].id)),
            (Some(s), false) => format!("{}_{}", slug(&scene_props[s].id), first.key),
            (None, _) => first.key.clone(),
        };
        let mut id = base_id.clone();
        let mut k = 2;
        while used.contains(&id) || !id.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
            id = format!("{}_{k}", base_id.trim_start_matches(|c: char| !c.is_ascii_alphabetic()).trim_start_matches('_'));
            if id.starts_with('_') || id.is_empty() || id.starts_with(|c: char| c.is_ascii_digit()) {
                id = format!("f{id}");
            }
            k += 1;
        }
        used.insert(id.clone());
        let max = if first.fixed_max {
            first.max
        } else {
            list.iter().filter_map(|c| c.max).reduce(f64::min)
        };
        let value_text = first.value.as_str().unwrap_or("").to_string();
        let symbols = first.kind == SlotKind::Text && !value_text.chars().any(|c| c.is_alphanumeric());
        let number_label = first.kind == SlotKind::Text && value_text.chars().count() <= 3 && !value_text.chars().any(|c| c.is_alphabetic());
        // A small heading in capitals ("THE PROBLEM", "NEW"): a label of the design.
        let caps_label = first.kind == SlotKind::Text
            && !first.spoken
            && is_label(&value_text)
            && value_text.chars().any(|c| c.is_alphabetic())
            && !value_text.chars().any(|c| c.is_lowercase())
            && value_text.chars().filter(|c| c.is_alphabetic()).all(|c| c.is_ascii_uppercase());
        let keep = !(symbols || number_label || caps_label);
        let why = if symbols {
            "Only symbols".to_string()
        } else if number_label {
            "A number label".to_string()
        } else if caps_label {
            "A heading of the design".to_string()
        } else if scenes_of.len() > 1 {
            format!("Shown in {} scenes", scenes_of.len())
        } else if list.len() > 1 && also_spoken {
            "Shown and spoken".into()
        } else if list.len() > 1 {
            format!("Used in {} places", list.len())
        } else {
            String::new()
        };
        let hint = if also_spoken {
            "Also what the narration says.".to_string()
        } else if scenes_of.len() > 1 {
            format!("Shown in {}.", scenes_of.iter().map(|s| scene_props[*s].label.clone()).collect::<Vec<_>>().join(", "))
        } else {
            String::new()
        };
        fields.push(Field {
            id,
            label,
            kind: first.kind,
            example: first.value.clone(),
            max: max.map(|m| m.max(first.value.as_str().map_or(0.0, |s| text_length(s, full_width).ceil()))).filter(|_| matches!(first.kind, SlotKind::Text | SlotKind::Number)),
            min: first.min,
            spoken,
            also_spoken,
            required: list.iter().all(|c| c.required) && !value_text.is_empty() || first.kind != SlotKind::Text,
            keep,
            scene: scenes_of.first().copied(),
            scenes: scenes_of,
            group: None,
            item: None,
            position: None,
            why,
            hint,
            counted: None,
            places: list.iter().flat_map(|c| c.places.iter().cloned()).collect(),
            positional: false,
        });
    }
    // A text that a scene master's own layout also shows (the topic, small on every point) is
    // that field there too: otherwise the master would keep the old words.
    for (m, master) in tl["components"]["scenes"].as_array().into_iter().flatten().enumerate() {
        let mut strings = Vec::new();
        design_texts(&master["scene"], &format!("/components/scenes/{m}/scene"), &mut strings);
        for (place, text) in strings {
            if let Some(f) = fields.iter_mut().find(|f| f.kind == SlotKind::Text && f.group.is_none() && f.example.as_str() == Some(text.trim())) {
                if !f.places.contains(&place) {
                    f.places.push(place);
                }
            }
        }
        // Its slots' examples (what a new instance starts with): the first item's own content,
        // as the built-in templates write them.
        for (k, slot) in master["slots"].as_array().into_iter().flatten().enumerate() {
            let Some(example) = slot["example"].as_str().filter(|e| !e.trim().is_empty() && !e.contains("{{")) else { continue };
            let place = format!("/components/scenes/{m}/slots/{k}/example");
            if let Some(f) = fields.iter_mut().filter(|f| f.example.as_str() == Some(example.trim()) && f.kind != SlotKind::Color).min_by_key(|f| f.item.unwrap_or(0)) {
                if !f.places.contains(&place) {
                    f.places.push(place);
                }
            }
        }
    }
    // A text outside a group that says how many items it has ("3 tips"): its example follows the count.
    for g in &groups {
        let word = |s: &str| s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect::<Vec<_>>();
        for f in fields.iter_mut().filter(|f| f.group.is_none() && f.kind == SlotKind::Text && !f.spoken) {
            let Some(s) = f.example.as_str() else { continue };
            if f.scenes.iter().any(|s| scene_props[*s].group.is_some()) {
                continue;
            }
            let words = word(s);
            let numbers: Vec<usize> = (0..words.len()).filter(|&k| words[k].chars().all(|c| c.is_ascii_digit())).collect();
            // Exactly one number, the count, unpadded and followed by a word: "3 tips", "5 ways to".
            let says_count = numbers.len() == 1 && {
                let k = numbers[0];
                words[k].parse::<usize>().ok() == Some(g.count) && !words[k].starts_with('0') && words.get(k + 1).is_some_and(|w| w.chars().all(char::is_alphabetic))
            };
            if says_count {
                f.counted = Some(renumber_token(s, g.count, &format!("{{{{count.{}}}}}", g.id)));
                f.hint = format!("Its number follows how many {} there are.", g.label.to_lowercase());
            }
        }
    }
    // The order of the form: by scene, the whole-video fields last.
    let order = |f: &Field| (f.scene.unwrap_or(usize::MAX), f.group.is_some() as u8, f.item.unwrap_or(0));
    fields.sort_by_key(|f| order(f));

    // Scenes that may be left out: in the middle, not repeated, with fields of their own.
    for s in scene_props.iter_mut() {
        if s.group.is_some() || s.index == 0 || s.index + 1 == n {
            continue;
        }
        s.can_be_optional = fields.iter().any(|f| f.keep && f.group.is_none() && f.scenes == vec![s.index] && f.scene == Some(s.index) && f.kind != SlotKind::Color);
    }

    if tl["subtitles"].as_array().is_some_and(|a| !a.is_empty()) {
        notes.push("The video has subtitles written by hand; the template keeps them as they are (turn on automatic subtitles to have them follow the narration).".into());
    }
    if tl["voiceover"].as_array().is_some_and(|a| !a.is_empty()) {
        notes.push("Voice-over recordings are kept as they are.".into());
    }

    let total_ms: u64 = scene_props.iter().map(|s| s.duration_ms).sum();
    let name = if info.name.trim().is_empty() { "My template".to_string() } else { info.name.trim().chars().take(MAX_NAME).collect() };
    let mut p = Proposal {
        name,
        description: String::new(),
        summary: String::new(),
        good_for: Vec::new(),
        guidance: String::new(),
        orientation: orientation.into(),
        duration_s: (total_ms as f64 / 1000.0).round().max(1.0) as u32,
        limits: if full_width { FULL_WIDTH.into() } else { String::new() },
        poster_ms: scene_props.first().map_or(template::DEFAULT_POSTER_MS, |s| (s.duration_ms * 6 / 10).max(500)),
        scenes: scene_props,
        fields,
        groups,
        notes,
    };
    p.description = describe(&p);
    p.summary = summarize(&p);
    p.good_for = good_for(&p);
    p.guidance = guidance(&p);
    p
}

/// The text layers' texts of a master's scene (and of the layers a variant adds), with their places.
fn design_texts(scene: &Value, at: &str, out: &mut Vec<(String, String)>) {
    for (k, l) in scene["layers"].as_array().into_iter().flatten().enumerate() {
        for field in ["text", "title", "subtitle", "label"] {
            if let Some(t) = l[field].as_str().filter(|t| !t.trim().is_empty() && !t.contains("[[") && !t.contains("{{")) {
                out.push((format!("{at}/layers/{k}/{field}"), t.to_string()));
            }
        }
    }
    for (id, patch) in scene["overrides"]["layers"].as_object().into_iter().flatten() {
        for field in ["text", "title", "subtitle", "label"] {
            if let Some(t) = patch[field].as_str().filter(|t| !t.trim().is_empty() && !t.contains("[[") && !t.contains("{{")) {
                out.push((format!("{at}/overrides/layers/{}/{field}", esc(id)), t.to_string()));
            }
        }
    }
}

fn renumber_token(s: &str, n: usize, with: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    let mut done = false;
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() {
            let mut num = String::from(c);
            while let Some(d) = chars.peek().filter(|d| d.is_ascii_digit()) {
                num.push(*d);
                chars.next();
            }
            if !done && num.parse::<usize>().ok() == Some(n) {
                out.push_str(with);
                done = true;
            } else {
                out.push_str(&num);
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn saturated(hex: &str) -> bool {
    let Some([r, g, b, _]) = vimmer_dsl::brand::parse_hex(hex) else { return false };
    let (r, g, b) = (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    let s = if max == min { 0.0 } else { (max - min) / (1.0 - (2.0 * l - 1.0).abs()) };
    s >= 0.3 && (0.12..=0.88).contains(&l)
}

/// Every string that is a colour, by colour: its places and the scenes it is in. Instance values
/// are left out (a repeated item's colour is its own).
fn collect_colors(v: &Value, at: &str, scene: Option<usize>, out: &mut BTreeMap<String, (Vec<String>, BTreeSet<usize>)>) {
    match v {
        Value::String(s) if template::is_color(s) => {
            let e = out.entry(s.clone()).or_default();
            e.0.push(at.to_string());
            if let Some(i) = scene {
                e.1.insert(i);
            }
        }
        Value::Array(a) => {
            for (k, x) in a.iter().enumerate() {
                let scene = if at == "/scenes" { Some(k) } else { scene };
                collect_colors(x, &format!("{at}/{k}"), scene, out);
            }
        }
        Value::Object(o) => {
            for (k, x) in o {
                if k == "values" && scene.is_some() {
                    continue;
                }
                // A master's colours count in every scene it makes; count them as one more scene.
                let scene = if at.starts_with("/components/") { Some(usize::MAX - 1) } else { scene };
                collect_colors(x, &format!("{at}/{}", esc(k)), scene, out);
            }
        }
        _ => {}
    }
}

fn describe(p: &Proposal) -> String {
    let format = if p.orientation == "portrait" { "vertical" } else { "landscape" };
    let mut s = format!("A {format} video of {} scenes (about {} s)", p.scenes.len(), p.duration_s);
    let labels: Vec<String> = p.scenes.iter().filter(|s| s.item.is_none_or(|k| k == 1)).map(|s| match &s.group {
        Some(g) => p.groups.iter().find(|x| &x.id == g).map_or(s.label.clone(), |x| format!("{} {}", x.count, x.label.to_lowercase())),
        None => s.label.to_lowercase(),
    }).collect();
    if !labels.is_empty() {
        s.push_str(": ");
        s.push_str(&labels.join(", "));
    }
    s.push('.');
    for g in p.groups.iter().filter(|g| g.keep) {
        s.push_str(&format!(" The {} can be {} to {}.", g.label.to_lowercase(), g.min, g.max));
    }
    if p.fields.iter().any(|f| f.spoken || f.also_spoken) {
        s.push_str(" With narration.");
    }
    s
}

fn summarize(p: &Proposal) -> String {
    let mut s = format!("Your own {} scenes", p.scenes.len());
    if let Some(g) = p.groups.iter().find(|g| g.keep) {
        s = format!("{s}, with {} to {} {}", g.min, g.max, g.label.to_lowercase());
    }
    let s = format!("{s}.");
    s.chars().take(MAX_SUMMARY).collect()
}

fn good_for(p: &Proposal) -> Vec<String> {
    let mut out = vec!["My videos".to_string()];
    if p.orientation == "portrait" {
        out.push("Shorts and Reels".into());
    }
    if p.groups.iter().any(|g| g.keep) {
        out.push("Lists".into());
    }
    if p.fields.iter().any(|f| f.kind == SlotKind::Video && f.keep) {
        out.push("Clips".into());
    }
    out.truncate(MAX_GOOD_FOR);
    out
}

fn guidance(p: &Proposal) -> String {
    let mut s = String::from("Write in the language and tone of the examples; keep each field about as long as its example, and never longer than its limit. Every field is about the topic in the description, not about the examples.");
    if p.fields.iter().any(|f| f.spoken) {
        s.push_str(" Each narration line is spoken over its scene: one or two sentences that say the scene's point in other words than its screen text.");
    }
    for g in p.groups.iter().filter(|g| g.keep) {
        s.push_str(&format!(" Write {} to {} {}s (as many as the description supports), in a sensible order, each with all of its parts.", g.min, g.max, g.item));
    }
    if p.fields.iter().any(|f| f.counted.is_some()) {
        s.push_str(" A line that says how many there are uses the number of items you write.");
    }
    s.push_str(" No hashtags, no emoji.");
    s
}

// ---------------------------------------------------------------------------------------------
// Build

/// The proposal with the user's choices applied: what [`build`] makes.
pub fn apply(mut p: Proposal, c: &Choices) -> Proposal {
    if let Some(v) = c.name.as_ref().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        p.name = v.chars().take(MAX_NAME).collect();
    }
    if let Some(v) = &c.description {
        p.description = v.trim().to_string();
    }
    if let Some(v) = &c.summary {
        p.summary = v.trim().chars().take(MAX_SUMMARY).collect();
    }
    if let Some(v) = &c.good_for {
        p.good_for = v.iter().map(|t| t.trim().chars().take(MAX_TAG).collect::<String>()).filter(|t| !t.is_empty()).take(MAX_GOOD_FOR).collect();
    }
    if let Some(v) = &c.guidance {
        p.guidance = v.trim().to_string();
    }
    if let Some(v) = c.poster_ms {
        p.poster_ms = v;
    }
    if let Some(v) = c.duration_s.filter(|d| *d > 0) {
        p.duration_s = v;
    }
    for g in p.groups.iter_mut() {
        if let Some(gc) = c.groups.get(&g.id) {
            if let Some(k) = gc.keep {
                g.keep = k;
            }
            if let Some(m) = gc.min {
                g.min = m.clamp(1, g.count);
            }
            if let Some(m) = gc.max {
                g.max = m.clamp(g.count, MAX_ITEMS.max(g.count));
            }
        }
    }
    // Fields: a place of a group decides for all of its items (by item 1's choice).
    let mut by_position: BTreeMap<(String, String), bool> = BTreeMap::new();
    for f in p.fields.iter_mut() {
        if let Some(fc) = c.fields.get(&f.id) {
            if let Some(k) = fc.keep {
                f.keep = k;
            }
            if let Some(l) = fc.label.as_ref().map(|l| l.trim()).filter(|l| !l.is_empty()) {
                f.label = l.chars().take(80).collect();
            }
            if let Some(m) = fc.max.filter(|m| m.is_finite() && *m >= 1.0) {
                let len = f.example.as_str().map_or(0.0, |s| text_length(s, p.limits == FULL_WIDTH));
                f.max = Some(m.floor().max(len.ceil()));
            }
        }
        if let (Some(g), Some(pos), Some(1)) = (&f.group, &f.position, f.item) {
            by_position.insert((g.clone(), pos.clone()), f.keep);
        }
    }
    for f in p.fields.iter_mut() {
        if let (Some(g), Some(pos)) = (&f.group, &f.position) {
            if let Some(k) = by_position.get(&(g.clone(), pos.clone())) {
                f.keep = *k;
            }
        }
    }
    // A group with no field left is not a group.
    for g in p.groups.iter_mut() {
        if !p.fields.iter().any(|f| f.keep && f.group.as_deref() == Some(g.id.as_str())) {
            g.keep = false;
        }
    }
    if let Some(opt) = &c.optional {
        for s in p.scenes.iter_mut() {
            s.optional = s.can_be_optional && opt.contains(&s.id);
        }
    }
    p
}

fn max_of(f: &Field) -> Option<f64> {
    match f.kind {
        SlotKind::Text | SlotKind::Number => f.max,
        _ => None,
    }
}

fn slot_of(f: &Field, id: &str, label: &str, example: Value) -> Slot {
    Slot {
        id: id.to_string(),
        label: label.to_string(),
        kind: f.kind,
        example,
        hint: f.hint.clone(),
        max: max_of(f),
        min: if f.kind == SlotKind::Number { f.min } else { None },
        required: f.required,
        spoken: f.spoken,
        full_width: false,
    }
}

fn rename_placeholders(v: &Value, map: &BTreeMap<String, String>) -> Value {
    match v {
        Value::String(s) => {
            let mut out = s.clone();
            for (from, to) in map {
                out = out.replace(&format!("{{{{{from}}}}}"), &format!("{{{{{to}}}}}"));
            }
            Value::String(out)
        }
        Value::Array(a) => Value::Array(a.iter().map(|x| rename_placeholders(x, map)).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), rename_placeholders(x, map))).collect()),
        other => other.clone(),
    }
}

fn renumber_literals(v: &Value, places: &BTreeSet<String>, at: &str, from: usize, to: usize) -> Value {
    match v {
        Value::String(s) if places.contains(at) => Value::String(renumber(s, from, to)),
        Value::Array(a) => Value::Array(a.iter().enumerate().map(|(k, x)| renumber_literals(x, places, &format!("{at}/{k}"), from, to)).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), renumber_literals(x, places, &format!("{at}/{}", esc(k)), from, to))).collect()),
        other => other.clone(),
    }
}

/// A free scene id like `base` (`tip-4` after `tip-1`…`tip-3`).
fn free_scene_id(taken: &BTreeSet<String>, like: &str, k: usize) -> String {
    let stem = like.trim_end_matches(|c: char| c.is_ascii_digit());
    let mut id = if stem.len() < like.len() { format!("{stem}{k}") } else { format!("{like}-{k}") };
    let mut extra = 2;
    while taken.contains(&id) {
        id = format!("{stem}{k}-{extra}");
        extra += 1;
    }
    id
}

/// The template a proposal makes from its prepared timeline: `template.json` and `timeline.json`
/// (not yet written; `dir` is where it will be). The template is checked ([`Template::check`]).
pub fn build(source: &Value, p: &Proposal, id: &str, dir: &Path) -> Result<Template, String> {
    let mut tl = source.clone();
    let full_width = p.limits == FULL_WIDTH;
    let kept: Vec<&Field> = p.fields.iter().filter(|f| f.keep).collect();
    // 1. Placeholders where the kept fields are.
    for f in &kept {
        for place in &f.places {
            if !set_at(&mut tl, place, Value::String(format!("{{{{{}}}}}", f.id))) {
                return Err(format!("could not put “{}” in its place", f.label));
            }
        }
    }
    let mut slots: Vec<Slot> = Vec::new();
    let mut groups: Vec<Group> = Vec::new();
    let group_kept = |g: &str| p.groups.iter().any(|x| x.id == g && x.keep);
    for f in &kept {
        let example = match (&f.counted, &f.group) {
            (Some(c), _) if p.groups.iter().any(|g| g.keep && c.contains(&format!("count.{}", g.id))) => Value::String(c.clone()),
            _ => f.example.clone(),
        };
        slots.push(slot_of(f, &f.id, &f.label, example));
    }
    // 2. Repeated parts: each item's scenes say which item they are; more items are copies.
    let scene_count = tl["scenes"].as_array().map_or(0, Vec::len);
    let mut taken: BTreeSet<String> = tl["scenes"].as_array().into_iter().flatten().filter_map(|s| s["id"].as_str().map(str::to_string)).collect();
    // Copies go in after the last scene of their group; collect, then insert from the back.
    let mut inserts: Vec<(usize, Vec<Value>)> = Vec::new();
    for g in p.groups.iter().filter(|g| g.keep) {
        for (k, item) in g.scenes.iter().enumerate() {
            for &s in item {
                tl["scenes"][s][ITEM_KEY] = Value::String(format!("{}.{}", g.id, k + 1));
            }
        }
        let item_fields = |k: usize| -> Vec<&Field> { kept.iter().copied().filter(|f| f.group.as_deref() == Some(g.id.as_str()) && f.item == Some(k)).collect() };
        let mut items: Vec<Vec<String>> = (1..=g.count).map(|k| item_fields(k).iter().map(|f| f.id.clone()).collect()).collect();
        let mut copies = Vec::new();
        for k in g.count + 1..=g.max {
            let from = (k - 1) % g.count + 1;
            let mut map = BTreeMap::new();
            let mut new_ids = Vec::new();
            for f in item_fields(from) {
                let new_id = f.id.replacen(&format!("{}_{from}_", g.id), &format!("{}_{k}_", g.id), 1);
                map.insert(f.id.clone(), new_id.clone());
                let mut example = f.example.clone();
                if f.positional {
                    example = Value::String(renumber(example.as_str().unwrap_or(""), from, k));
                }
                let label = renumber(&f.label, from, k);
                slots.push(slot_of(f, &new_id, &label, example));
                new_ids.push(new_id);
            }
            items.push(new_ids);
            // Literal texts that number the items are renumbered in the copy.
            let literal: BTreeSet<String> = p.fields.iter().filter(|f| !f.keep && f.positional && f.group.as_deref() == Some(g.id.as_str()) && f.item == Some(from)).flat_map(|f| f.places.iter().cloned()).collect();
            for &s in &g.scenes[from - 1] {
                let src = tl["scenes"][s].clone();
                let mut copy = rename_placeholders(&renumber_literals(&src, &literal, &format!("/scenes/{s}"), from, k), &map);
                let old_id = src["id"].as_str().unwrap_or("").to_string();
                let like = g.scenes.last().and_then(|i| i.first()).and_then(|i| tl["scenes"][*i]["id"].as_str()).unwrap_or(&old_id).to_string();
                let new_id = free_scene_id(&taken, &like, k);
                taken.insert(new_id.clone());
                copy["id"] = Value::String(new_id.clone());
                copy[ITEM_KEY] = Value::String(format!("{}.{k}", g.id));
                // A shared layer that names the source scene shows in the copy too, alike.
                if let Some(layers) = tl.get_mut("components").and_then(|c| c.get_mut("layers")).and_then(Value::as_array_mut) {
                    for l in layers {
                        for key in ["only", "except"] {
                            if let Some(list) = l.get_mut("show_in").and_then(|v| v.get_mut(key)).and_then(Value::as_array_mut) {
                                if list.iter().any(|x| x.as_str() == Some(old_id.as_str())) {
                                    list.push(Value::String(new_id.clone()));
                                }
                            }
                        }
                        if let Some(patch) = l.get("per_scene").and_then(|p| p.get(&old_id)).cloned() {
                            l["per_scene"][&new_id] = rename_placeholders(&patch, &map);
                        }
                    }
                }
                if let Some(bound) = tl.get_mut("components").and_then(|c| c.get_mut("bound")).and_then(Value::as_array_mut) {
                    let extra: Vec<Value> = bound.iter().filter(|b| b["scene"].as_str() == Some(old_id.as_str())).map(|b| {
                        let mut b = rename_placeholders(b, &map);
                        b["scene"] = Value::String(new_id.clone());
                        b
                    }).collect();
                    bound.extend(extra);
                }
                copies.push(copy);
            }
        }
        let last = g.scenes.iter().flatten().copied().max().unwrap_or(0);
        if !copies.is_empty() {
            inserts.push((last + 1, copies));
        }
        groups.push(Group {
            id: g.id.clone(),
            label: g.label.clone(),
            item: g.item.clone(),
            min: g.min.min(g.count),
            items,
            sample: (g.max > g.count).then_some(g.count),
        });
    }
    // 3. Scenes that may be left out: a group of one item each, its own fields.
    for s in p.scenes.iter().filter(|s| s.optional && s.can_be_optional && s.group.is_none()) {
        let own: Vec<String> = kept.iter().filter(|f| f.group.is_none() && f.scenes == vec![s.index] && f.kind != SlotKind::Color).map(|f| f.id.clone()).collect();
        if own.is_empty() {
            continue;
        }
        let mut gid = format!("opt_{}", slug(&s.id));
        while slots.iter().any(|x| x.id == gid) || groups.iter().any(|g| g.id == gid) {
            gid.push('_');
        }
        tl["scenes"][s.index][ITEM_KEY] = Value::String(format!("{gid}.1"));
        groups.push(Group { id: gid, label: s.label.clone(), item: "scene".into(), min: 0, items: vec![own], sample: None });
    }
    // Item slots go together in the form, in order.
    let item_of: BTreeMap<String, (usize, usize, usize)> = groups
        .iter()
        .enumerate()
        .flat_map(|(gi, g)| g.items.iter().enumerate().flat_map(move |(k, it)| it.iter().enumerate().map(move |(j, id)| (id.clone(), (gi, k, j)))))
        .collect();
    let first_pos: BTreeMap<usize, usize> = {
        let mut m = BTreeMap::new();
        for (i, s) in slots.iter().enumerate() {
            if let Some((gi, _, _)) = item_of.get(&s.id) {
                m.entry(*gi).or_insert(i);
            }
        }
        m
    };
    let mut keyed: Vec<((usize, usize, usize), Slot)> = slots
        .into_iter()
        .enumerate()
        .map(|(i, s)| match item_of.get(&s.id) {
            Some((gi, k, j)) => ((first_pos[gi], *k + 1, *j), s),
            None => ((i, 0, 0), s),
        })
        .collect();
    keyed.sort_by_key(|(k, _)| *k);
    let slots: Vec<Slot> = keyed.into_iter().map(|(_, s)| s).collect();
    for (at, copies) in inserts.into_iter().rev() {
        if let Some(list) = tl["scenes"].as_array_mut() {
            for (j, c) in copies.into_iter().enumerate() {
                list.insert((at + j).min(list.len()), c);
            }
        }
    }
    let _ = scene_count;
    let _ = group_kept;
    let meta = TemplateMeta {
        schema: SCHEMA.into(),
        id: id.to_string(),
        name: p.name.clone(),
        description: if p.description.is_empty() { p.name.clone() } else { p.description.clone() },
        orientation: p.orientation.clone(),
        duration_s: p.duration_s,
        summary: p.summary.chars().take(MAX_SUMMARY).collect(),
        good_for: p.good_for.clone(),
        poster_ms: Some(p.poster_ms),
        guidance: p.guidance.clone(),
        limits: p.limits.clone(),
        slots: slots.into_iter().map(|mut s| {
            s.full_width = full_width;
            s
        }).collect(),
        groups,
    };
    let t = Template { dir: dir.to_path_buf(), meta, timeline: tl };
    t.check().map_err(|e| e.to_string())?;
    Ok(t)
}

// ---------------------------------------------------------------------------------------------
// A project folder

/// A project's timeline with files by path ready for a template: files of the project become
/// `assets/…` paths of the template (`copies`: from, to), the rest stays.
#[derive(Debug, Clone)]
pub struct Prepared {
    pub source: Value,
    /// (file on disk, path in the template folder)
    pub copies: Vec<(PathBuf, String)>,
    pub info: ProjectInfo,
    pub missing: Vec<String>,
}

/// Reads a project folder (or a lone timeline file) for saving as a template.
pub fn prepare_project(path: &Path) -> Result<Prepared, String> {
    let (dir, file) = if path.is_dir() { (path.to_path_buf(), path.join("timeline.json")) } else { (path.parent().unwrap_or(Path::new(".")).to_path_buf(), path.to_path_buf()) };
    let raw = fs::read_to_string(&file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    let mut tl: Value = serde_json::from_str(&raw).map_err(|e| format!("{} is not a timeline: {e}", file.display()))?;
    let index = match vimmer_media::read_manifest(&dir) {
        vimmer_media::ManifestRead::Read(m) => Some(m.index(None)),
        _ => None,
    };
    vimmer_dsl::media_ref::json_ids_to_paths(&mut tl, index.as_ref());
    let name = fs::read_to_string(dir.join("project.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v["name"].as_str().map(str::to_string))
        .unwrap_or_else(|| dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    let mut copies: Vec<(PathBuf, String)> = Vec::new();
    let mut missing = Vec::new();
    let mut taken: BTreeSet<String> = BTreeSet::new();
    vimmer_dsl::media_ref::for_each_media_ref_json(&mut tl, &mut |_, r| {
        if r.is_empty() || r.contains("://") || r.starts_with("asset:") || r.starts_with("data:") {
            if r.starts_with("asset:") {
                missing.push(r.clone());
            }
            return;
        }
        let on_disk = if Path::new(r.as_str()).is_absolute() { PathBuf::from(r.as_str()) } else { dir.join(r.as_str()) };
        if !on_disk.is_file() {
            return; // a file of the app's own library (sounds, music), or missing
        }
        if let Some((_, to)) = copies.iter().find(|(from, _)| *from == on_disk) {
            *r = to.clone();
            return;
        }
        let rel = r.trim_start_matches("./").to_string();
        let mut to = if !Path::new(&rel).is_absolute() && rel.starts_with("assets/") && !rel.contains("..") {
            rel
        } else {
            format!("assets/project/{}", on_disk.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into()))
        };
        let mut k = 2;
        while taken.contains(&to) {
            let (stem, ext) = to.rsplit_once('.').map_or((to.clone(), String::new()), |(s, e)| (s.to_string(), format!(".{e}")));
            to = format!("{stem}-{k}{ext}");
            k += 1;
        }
        taken.insert(to.clone());
        copies.push((on_disk, to.clone()));
        *r = to;
    });
    Ok(Prepared { source: source_form(&tl), copies, info: ProjectInfo { name }, missing })
}

/// A free folder name for a template called `name` in `root` (its id).
pub fn free_id(root: &Path, name: &str) -> String {
    let base: String = {
        let mut s = String::new();
        for c in name.chars() {
            if c.is_ascii_alphanumeric() {
                s.push(c.to_ascii_lowercase());
            } else if !s.ends_with('-') && !s.is_empty() {
                s.push('-');
            }
        }
        let s = s.trim_end_matches('-').chars().take(40).collect::<String>();
        if s.is_empty() { "my-template".into() } else { s.trim_end_matches('-').to_string() }
    };
    let mut id = base.clone();
    let mut k = 2;
    while root.join(&id).exists() {
        id = format!("{base}-{k}");
        k += 1;
    }
    id
}

/// Writes `t` with its files into its folder (`t.dir`, which must not exist yet): through a
/// hidden folder next to it, so a half-written template never shows in the gallery.
pub fn write_template(t: &Template, copies: &[(PathBuf, String)]) -> Result<(), String> {
    let dir = &t.dir;
    if dir.exists() {
        return Err(format!("{} already exists", dir.display()));
    }
    let parent = dir.parent().ok_or("no folder to write into")?;
    fs::create_dir_all(parent).map_err(|e| format!("cannot make {}: {e}", parent.display()))?;
    let tmp = parent.join(format!(".saving-{}-{}", std::process::id(), dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
    let _ = fs::remove_dir_all(&tmp);
    let result = (|| -> Result<(), String> {
        fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
        let used = {
            let mut all = Vec::new();
            template::walk_strings(&t.timeline, &mut all);
            all.extend(t.meta.slots.iter().filter_map(|s| s.example.as_str()));
            all.join("\n")
        };
        for (from, to) in copies {
            if !used.contains(to.as_str()) {
                continue; // only in a part that is no longer there
            }
            let target = tmp.join(to);
            if let Some(p) = target.parent() {
                fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            fs::copy(from, &target).map_err(|e| format!("cannot copy {}: {e}", from.display()))?;
        }
        let meta = serde_json::to_string_pretty(&t.meta).map_err(|e| e.to_string())? + "\n";
        fs::write(tmp.join("template.json"), meta).map_err(|e| e.to_string())?;
        let timeline = serde_json::to_string_pretty(&t.timeline).map_err(|e| e.to_string())? + "\n";
        fs::write(tmp.join("timeline.json"), timeline).map_err(|e| e.to_string())?;
        fs::rename(&tmp, dir).map_err(|e| format!("cannot write {}: {e}", dir.display()))
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&tmp);
    }
    result
}

/// What saving made.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Saved {
    pub id: String,
    pub dir: String,
    pub name: String,
    pub fields: usize,
    pub groups: usize,
    pub files: usize,
}

/// Saves the project at `project` as a template in `root` (a new folder there), with `choices`
/// over Vimmer's proposal. The template's picture and preview are the caller's.
pub fn save_project(project: &Path, choices: &Choices, root: &Path) -> Result<(Template, Saved), String> {
    let prepared = prepare_project(project)?;
    let p = apply(propose(&prepared.source, &prepared.info), choices);
    let id = free_id(root, &p.name);
    let t = build(&prepared.source, &p, &id, &root.join(&id))?;
    write_template(&t, &prepared.copies)?;
    let files = template::asset_files(&t.dir).len();
    // The fields of the sample: an item beyond it (room to add more) is not counted.
    let spare: usize = t.meta.groups.iter().map(|g| g.items.iter().skip(g.sample_count()).map(Vec::len).sum::<usize>()).sum();
    let saved = Saved {
        id: id.clone(),
        dir: t.dir.display().to_string(),
        name: t.meta.name.clone(),
        fields: t.meta.slots.len() - spare,
        groups: t.meta.groups.len(),
        files,
    };
    Ok((t, saved))
}

// ---------------------------------------------------------------------------------------------
// The round trip

/// The video a timeline makes, as data that compares: components expanded, every file by a hash
/// of its bytes (`dir` is where its paths start; files not found stay by path), texts trimmed,
/// numbers as numbers, the order-only `$item` marks gone.
pub fn comparable(timeline: &Value, dir: &Path) -> Result<Value, String> {
    let mut v = timeline.clone();
    let index = match vimmer_media::read_manifest(dir) {
        vimmer_media::ManifestRead::Read(m) => Some(m.index(None)),
        _ => None,
    };
    vimmer_dsl::media_ref::json_ids_to_paths(&mut v, index.as_ref());
    let groups_free = crate::template_groups::prune_timeline(&v, &Default::default());
    let mut typed: vimmer_dsl::VideoTimeline = serde_json::from_value(groups_free).map_err(|e| format!("not a timeline: {e}"))?;
    vimmer_dsl::expand(&mut typed).map_err(|e| e.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("; "))?;
    let mut out = serde_json::to_value(&typed).map_err(|e| e.to_string())?;
    vimmer_dsl::media_ref::for_each_media_ref_json(&mut out, &mut |_, r| {
        let file = dir.join(r.as_str());
        if let Ok(bytes) = fs::read(&file) {
            *r = format!("file:{:016x}:{}", fnv(&bytes), bytes.len());
        }
    });
    fn norm(v: &mut Value) {
        match v {
            Value::String(s) => *s = s.trim().to_string(),
            Value::Number(n) => {
                if let Some(f) = n.as_f64() {
                    *v = json!((f * 1e6).round() / 1e6);
                }
            }
            Value::Array(a) => a.iter_mut().for_each(norm),
            Value::Object(o) => {
                o.remove(ITEM_KEY);
                o.values_mut().for_each(norm);
            }
            _ => {}
        }
    }
    norm(&mut out);
    // The definitions are not the video; the scenes are.
    if let Some(o) = out.as_object_mut() {
        o.remove("components");
    }
    for s in out["scenes"].as_array_mut().into_iter().flatten() {
        if let Some(o) = s.as_object_mut() {
            o.remove("values");
            o.remove("overrides");
        }
    }
    Ok(out)
}

fn fnv(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Where two comparable videos differ (empty: the same).
pub fn differences(a: &Value, b: &Value) -> Vec<String> {
    fn walk(a: &Value, b: &Value, at: &str, out: &mut Vec<String>) {
        if out.len() >= 20 {
            return;
        }
        match (a, b) {
            (Value::Object(x), Value::Object(y)) => {
                let keys: BTreeSet<&String> = x.keys().chain(y.keys()).collect();
                for k in keys {
                    walk(x.get(k).unwrap_or(&Value::Null), y.get(k).unwrap_or(&Value::Null), &format!("{at}/{k}"), out);
                }
            }
            (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
                for (k, (i, j)) in x.iter().zip(y).enumerate() {
                    walk(i, j, &format!("{at}/{k}"), out);
                }
            }
            (Value::Array(x), Value::Array(y)) if x.iter().chain(y).all(|i| i["id"].is_string()) => {
                let ids = |l: &Vec<Value>| l.iter().filter_map(|i| i["id"].as_str().map(str::to_string)).collect::<Vec<_>>();
                out.push(format!("{at}: ids {:?} ≠ {:?}", ids(x), ids(y)));
            }
            _ if a == b => {}
            _ => out.push(format!("{at}: {} ≠ {}", short(a), short(b))),
        }
    }
    fn short(v: &Value) -> String {
        let s = v.to_string();
        if s.chars().count() > 80 { format!("{}…", s.chars().take(80).collect::<String>()) } else { s }
    }
    let mut out = Vec::new();
    walk(a, b, "", &mut out);
    out
}

/// Fills the template at `template_dir` with its examples in a new folder `work` (its files
/// copied in) and says where the video differs from the project's (empty: the same video).
pub fn same_video(project: &Path, template_dir: &Path, work: &Path) -> Result<Vec<String>, String> {
    let t = template::load(template_dir).map_err(|e| e.to_string())?;
    let filled = t.fill(&Map::new()).map_err(|e| e.to_string())?;
    fs::create_dir_all(work).map_err(|e| e.to_string())?;
    t.copy_assets(work).map_err(|e| e.to_string())?;
    fs::write(work.join("timeline.json"), serde_json::to_string_pretty(&filled).unwrap_or_default()).map_err(|e| e.to_string())?;
    let (dir, file) = if project.is_dir() { (project.to_path_buf(), project.join("timeline.json")) } else { (project.parent().unwrap_or(Path::new(".")).to_path_buf(), project.to_path_buf()) };
    let original: Value = serde_json::from_str(&fs::read_to_string(&file).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let a = comparable(&original, &dir)?;
    let b = comparable(&filled, work)?;
    Ok(differences(&a, &b))
}

// ---------------------------------------------------------------------------------------------
// User templates

/// A folder of the user templates folder that could not be used, and why, in plain words.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Broken {
    pub folder: String,
    pub why: String,
}

/// The templates in a user templates folder, by name, and the folders that are not usable
/// templates (with the reason). Hidden folders (a save in progress) are skipped.
pub fn list_user(root: &Path) -> (Vec<Template>, Vec<Broken>) {
    let mut found = Vec::new();
    let mut broken = Vec::new();
    let Ok(entries) = fs::read_dir(root) else { return (found, broken) };
    let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    dirs.sort();
    for dir in dirs {
        let folder = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if folder.starts_with('.') {
            continue;
        }
        if !dir.join("template.json").is_file() {
            broken.push(Broken { folder, why: "It has no template.json, so it is not a template folder.".into() });
            continue;
        }
        match template::load(&dir) {
            Ok(t) => {
                let missing: Vec<String> = t
                    .meta
                    .slots
                    .iter()
                    .filter(|s| matches!(s.kind, SlotKind::Image | SlotKind::Video))
                    .filter_map(|s| s.example.as_str())
                    .filter(|p| !p.starts_with("asset:") && !dir.join(p).is_file())
                    .map(str::to_string)
                    .collect();
                if !missing.is_empty() {
                    broken.push(Broken { folder, why: format!("Files it needs are missing: {}.", missing.join(", ")) });
                } else if t.meta.id != folder && !folder.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                    broken.push(Broken { folder, why: "Its folder name must be letters, digits, “-” and “_” only.".into() });
                } else {
                    found.push(t);
                }
            }
            Err(e) => broken.push(Broken { folder, why: e.to_string() }),
        }
    }
    found.sort_by(|a, b| a.meta.name.to_lowercase().cmp(&b.meta.name.to_lowercase()));
    (found, broken)
}

/// Renames the user template in `dir` (its `template.json` name; the folder stays).
pub fn rename_user(dir: &Path, name: &str) -> Result<Template, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("A template needs a name.".into());
    }
    let mut t = template::load(dir).map_err(|e| e.to_string())?;
    t.meta.name = name.chars().take(MAX_NAME).collect();
    let text = serde_json::to_string_pretty(&t.meta).map_err(|e| e.to_string())? + "\n";
    let tmp = dir.join(".template.json.tmp");
    fs::write(&tmp, text).map_err(|e| e.to_string())?;
    fs::rename(&tmp, dir.join("template.json")).map_err(|e| e.to_string())?;
    Ok(t)
}

#[cfg(test)]
#[path = "template_save_tests.rs"]
mod tests;
