//! Video templates: a whole timeline with named places to fill.
//!
//! A template is a folder:
//!
//! ```text
//! <id>/template.json   name, description, and the slots: what a user (or a model) fills in
//!      timeline.json   a timeline whose strings hold `{{slot_id}}` where a slot's value goes
//!      assets/         files the timeline names (paths relative to the folder)
//! ```
//!
//! Filling it gives an ordinary timeline, so a project made from a template is edited, checked and
//! rendered like any other. A slot left blank takes its `example`, so a template filled with
//! nothing is a complete sample video. The slots are also the whole of what a model may write
//! when it fills a template from a description ([`ai_slots`], [`accept_reply`]): it cannot change
//! the structure, only say what goes in each place, within each slot's limits.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use thiserror::Error;
use vimmer_dsl::VideoTimeline;

pub use crate::template_groups::Group;
use crate::template_groups as groups;

pub const SCHEMA: &str = "vimmer-template/1";
/// Text slots without a `max` hold at most this many characters.
pub const DEFAULT_TEXT_MAX: usize = 200;
/// Longest gallery line (`summary`), in characters.
pub const MAX_SUMMARY: usize = 90;
/// Most `good_for` tags, and the longest one in characters.
pub const MAX_GOOD_FOR: usize = 4;
pub const MAX_TAG: usize = 24;
/// The poster frame's time when a template does not say (frame 0 is usually still empty).
pub const DEFAULT_POSTER_MS: u64 = 2500;
/// The picture and the moving preview a template folder may hold, made by
/// `vimmer template previews` from the sample video.
pub const THUMB_FILE: &str = "thumb.jpg";
pub const PREVIEW_FILE: &str = "preview.mp4";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlotKind {
    /// A line of text (`max` characters).
    Text,
    /// A number (`min`..=`max`); it replaces a string that is exactly its placeholder.
    Number,
    /// `#rgb`, `#rrggbb` or `#rrggbbaa`.
    Color,
    /// A file of the project (a path relative to it).
    Image,
    /// A video file of the project (`.mp4`, `.mov`, `.m4v`, `.webm`): a scene's clip or a `video`
    /// layer's. The template fixes the clip's fields (sound, fit, length policy); the file brings
    /// its picture, sound and length.
    Video,
}

/// The files a video slot takes.
pub const VIDEO_EXTENSIONS: [&str; 4] = ["mp4", "mov", "m4v", "webm"];

/// One place to fill.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Slot {
    pub id: String,
    pub label: String,
    pub kind: SlotKind,
    /// What the slot holds when it is left blank. A string, or a number for a number slot.
    pub example: Value,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hint: String,
    /// Text: most characters. Number: largest value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// Number: smallest value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    /// `false`: may be filled with an empty text (the example is then not used).
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub required: bool,
    /// The text is spoken (narration), not shown.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub spoken: bool,
    /// Its `max` counts full-width characters ([`TemplateMeta::limits`] is `full-width`); set
    /// by [`load`].
    #[serde(skip)]
    pub full_width: bool,
}

/// `limits` of a template whose text limits count full-width characters.
pub const FULL_WIDTH: &str = "full-width";

/// A text's length as a limit counts it: characters, or with `full_width` the width in
/// full-width characters (a Chinese, Japanese or Korean character or a full-width sign is one;
/// a letter, digit, space or other narrow character is half), so a limit written for Chinese
/// holds about twice as many English letters, as the screen does.
pub fn text_length(s: &str, full_width: bool) -> f64 {
    if !full_width {
        return s.chars().count() as f64;
    }
    s.chars().map(|c| if is_wide(c) { 1.0 } else { 0.5 }).sum()
}

fn is_wide(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x115F | 0x2E80..=0x303E | 0x3041..=0x33FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF
        | 0xA000..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6 | 0x20000..=0x3FFFD)
}

fn yes() -> bool {
    true
}
fn is_yes(b: &bool) -> bool {
    *b
}

impl Slot {
    /// The value a slot gets: `given` when it says something, else the example. Checked against
    /// the slot's limits.
    pub fn value(&self, given: Option<&Value>) -> Result<Value, TemplateError> {
        let slot = self;
        let bad = |why: String| TemplateError::Value {
            slot: slot.id.clone(),
            label: slot.label.clone(),
            why,
        };
        let blank = match given {
            None | Some(Value::Null) => true,
            Some(Value::String(s)) => s.trim().is_empty(),
            _ => false,
        };
        // An optional text may be left empty on purpose (the key is there, the text is blank).
        if blank && !slot.required && matches!(given, Some(Value::String(_))) && slot.kind == SlotKind::Text {
            return Ok(Value::String(String::new()));
        }
        let v = if blank { &slot.example } else { given.expect("not blank") };
        match slot.kind {
            SlotKind::Text => {
                let s = match v {
                    Value::String(s) => s.trim().to_string(),
                    Value::Number(n) => n.to_string(),
                    _ => return Err(bad("must be text".into())),
                };
                let max = slot.max.map_or(DEFAULT_TEXT_MAX, |m| m as usize);
                let n = text_length(&s, slot.full_width);
                if n > max as f64 {
                    return Err(bad(if slot.full_width {
                        format!("is {n} wide (a letter or space counts half); at most {max} fit")
                    } else {
                        format!("is {n} characters; at most {max} fit")
                    }));
                }
                if s.contains("{{") {
                    return Err(bad("must not contain `{{`".into()));
                }
                Ok(Value::String(s))
            }
            SlotKind::Number => {
                let n = match v {
                    Value::Number(n) => n.as_f64(),
                    Value::String(s) => s.trim().replace(',', "").parse::<f64>().ok(),
                    _ => None,
                }
                .filter(|n| n.is_finite())
                .ok_or_else(|| bad("must be a number".into()))?;
                if let Some(min) = slot.min.filter(|min| n < *min) {
                    return Err(bad(format!("is {n}; the smallest allowed is {min}")));
                }
                if let Some(max) = slot.max.filter(|max| n > *max) {
                    return Err(bad(format!("is {n}; the largest allowed is {max}")));
                }
                Ok(serde_json::Number::from_f64(n).map(Value::Number).unwrap_or(Value::Null))
            }
            SlotKind::Color => match v {
                Value::String(s) if is_color(s.trim()) => Ok(Value::String(s.trim().to_string())),
                _ => Err(bad("must be a color like #6366f1".into())),
            },
            SlotKind::Image => match v {
                Value::String(s) if is_safe_path(s.trim()) => Ok(Value::String(s.trim().to_string())),
                _ => Err(bad("must be a file of the project".into())),
            },
            SlotKind::Video => match v {
                // A path with a video extension, or a file of the project by id (`asset:<id>`).
                Value::String(s) if is_safe_path(s.trim()) && (is_video_path(s.trim()) || s.trim().starts_with("asset:")) => {
                    Ok(Value::String(s.trim().to_string()))
                }
                _ => Err(bad(format!("must be a video file of the project ({})", VIDEO_EXTENSIONS.join(", ")))),
            },
        }
    }

}

/// `template.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TemplateMeta {
    pub schema: String,
    pub id: String,
    pub name: String,
    pub description: String,
    /// `landscape` or `portrait`.
    pub orientation: String,
    /// About how long the filled video is.
    pub duration_s: u32,
    /// One line for the template's card in the gallery (at most [`MAX_SUMMARY`] characters).
    /// Empty: the gallery shows the start of `description`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summary: String,
    /// What the template is good for, as a few short tags ("Launches", "App stores"): at most
    /// [`MAX_GOOD_FOR`] of at most [`MAX_TAG`] characters.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub good_for: Vec<String>,
    /// The moment of the sample video that `thumb.jpg` shows (`vimmer template previews`).
    /// Absent: [`DEFAULT_POSTER_MS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster_ms: Option<u64>,
    /// What a model is told about writing for this template.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub guidance: String,
    /// `full-width`: text limits count full-width characters, a narrow one counting half
    /// ([`text_length`]), for a template whose limits were written for Chinese or Japanese and
    /// that is also filled in English. Empty: characters.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub limits: String,
    pub slots: Vec<Slot>,
    /// Optional and repeated parts ([`crate::template_groups`]). Absent: every scene is always there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<Group>,
}

/// A template read from its folder.
#[derive(Debug, Clone, PartialEq)]
pub struct Template {
    pub dir: PathBuf,
    pub meta: TemplateMeta,
    /// `timeline.json` as written, placeholders and all.
    pub timeline: Value,
}

#[derive(Debug, Error, PartialEq)]
pub enum TemplateError {
    #[error("cannot read {path}: {why}")]
    Read { path: String, why: String },
    #[error("{path} is not valid: {why}")]
    Parse { path: String, why: String },
    #[error("template `{id}`: {why}")]
    Invalid { id: String, why: String },
    #[error("{label}: {why}")]
    Value { slot: String, label: String, why: String },
    #[error("the filled timeline is not valid: {0}")]
    Timeline(String),
}

fn read(path: &Path) -> Result<String, TemplateError> {
    fs::read_to_string(path).map_err(|e| TemplateError::Read {
        path: path.display().to_string(),
        why: e.to_string(),
    })
}

/// Reads the template in `dir` and checks it ([`Template::check`]).
pub fn load(dir: &Path) -> Result<Template, TemplateError> {
    let meta_path = dir.join("template.json");
    let mut meta: TemplateMeta = serde_json::from_str(&read(&meta_path)?).map_err(|e| TemplateError::Parse {
        path: meta_path.display().to_string(),
        why: e.to_string(),
    })?;
    let full_width = meta.limits == FULL_WIDTH;
    for s in &mut meta.slots {
        s.full_width = full_width;
    }
    let tl_path = dir.join("timeline.json");
    let timeline: Value = serde_json::from_str(&read(&tl_path)?).map_err(|e| TemplateError::Parse {
        path: tl_path.display().to_string(),
        why: e.to_string(),
    })?;
    let template = Template {
        dir: dir.to_path_buf(),
        meta,
        timeline,
    };
    template.check()?;
    Ok(template)
}

/// The templates under `root` (one folder each), by name. A folder that is not a valid template
/// is left out and named in the second list with the reason.
pub fn list(root: &Path) -> (Vec<Template>, Vec<String>) {
    let mut found = Vec::new();
    let mut skipped = Vec::new();
    let Ok(entries) = fs::read_dir(root) else {
        return (found, skipped);
    };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && p.join("template.json").is_file())
        .collect();
    dirs.sort();
    for dir in dirs {
        match load(&dir) {
            Ok(t) => found.push(t),
            Err(e) => skipped.push(e.to_string()),
        }
    }
    found.sort_by(|a, b| a.meta.name.cmp(&b.meta.name));
    (found, skipped)
}

/// Every `{{id}}` in `text`, in order.
pub fn placeholders(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else { break };
        out.push(after[..end].trim());
        rest = &after[end + 2..];
    }
    out
}

pub fn walk_strings<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
    match v {
        Value::String(s) => out.push(s),
        Value::Array(a) => a.iter().for_each(|i| walk_strings(i, out)),
        Value::Object(o) => o.values().for_each(|i| walk_strings(i, out)),
        _ => {}
    }
}

pub fn is_color(s: &str) -> bool {
    let Some(hex) = s.strip_prefix('#') else { return false };
    matches!(hex.len(), 3 | 6 | 8) && hex.chars().all(|c| c.is_ascii_hexdigit())
}

fn is_video_path(s: &str) -> bool {
    s.rsplit_once('.').is_some_and(|(_, ext)| VIDEO_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
}

/// A project-relative path that stays inside the project.
fn is_safe_path(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('/')
        && !s.starts_with('~')
        && !s.contains("..")
        && !s.contains('\\')
        && !s.contains('%')
        && !s.contains("://")
}

impl Template {
    fn invalid(&self, why: impl Into<String>) -> TemplateError {
        TemplateError::Invalid {
            id: self.meta.id.clone(),
            why: why.into(),
        }
    }

    /// `thumb.jpg` of the folder, when it has one.
    pub fn thumb(&self) -> Option<PathBuf> {
        Some(self.dir.join(THUMB_FILE)).filter(|p| p.is_file())
    }

    /// `preview.mp4` of the folder, when it has one.
    pub fn preview(&self) -> Option<PathBuf> {
        Some(self.dir.join(PREVIEW_FILE)).filter(|p| p.is_file())
    }

    /// How many scenes the template's video has (every group at its most).
    pub fn scene_count(&self) -> usize {
        self.timeline["scenes"].as_array().map_or(0, Vec::len)
    }

    /// How many scenes it has with every group at its least.
    pub fn min_scene_count(&self) -> usize {
        let least = self.meta.groups.iter().map(|g| (g.id.clone(), g.min)).collect();
        groups::prune_timeline(&self.timeline, &least)["scenes"].as_array().map_or(0, Vec::len)
    }

    /// When the poster frame is taken, in ms from the start of the sample video.
    pub fn poster_ms(&self) -> u64 {
        self.meta.poster_ms.unwrap_or(DEFAULT_POSTER_MS)
    }

    pub fn slot(&self, id: &str) -> Option<&Slot> {
        self.meta.slots.iter().find(|s| s.id == id)
    }

    /// The template is usable: known schema, unique slot ids, every placeholder names a slot and
    /// every slot is used, every example fits its own slot, and the timeline filled with the
    /// examples is a valid timeline.
    pub fn check(&self) -> Result<(), TemplateError> {
        let m = &self.meta;
        if m.schema != SCHEMA {
            return Err(self.invalid(format!("schema is `{}`, expected `{SCHEMA}`", m.schema)));
        }
        if !m.limits.is_empty() && m.limits != FULL_WIDTH {
            return Err(self.invalid(format!("limits is `{}`; `{FULL_WIDTH}` or nothing", m.limits)));
        }
        if m.id.is_empty() || !m.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err(self.invalid("its id must be letters, digits, `-` and `_`"));
        }
        if !matches!(m.orientation.as_str(), "landscape" | "portrait") {
            return Err(self.invalid("orientation must be `landscape` or `portrait`"));
        }
        if m.summary.chars().count() > MAX_SUMMARY {
            return Err(self.invalid(format!("its summary is longer than {MAX_SUMMARY} characters")));
        }
        if m.good_for.len() > MAX_GOOD_FOR {
            return Err(self.invalid(format!("it has more than {MAX_GOOD_FOR} `good_for` tags")));
        }
        if let Some(tag) = m.good_for.iter().find(|t| t.trim().is_empty() || t.chars().count() > MAX_TAG) {
            return Err(self.invalid(format!("the `good_for` tag `{tag}` must be 1 to {MAX_TAG} characters")));
        }
        let tokens = groups::count_tokens(&m.groups);
        let reserved: Vec<&str> = tokens.iter().map(String::as_str).collect();
        check_slots(&m.slots, &self.timeline, "timeline", &reserved).map_err(|why| self.invalid(why))?;
        groups::check_groups(&m.groups, &m.slots, &self.timeline).map_err(|why| self.invalid(why))?;
        // The examples alone make a valid timeline (and each fits its slot), at every count.
        self.fill(&Map::new()).map_err(|e| self.invalid(format!("its examples do not fill it: {e}")))?;
        let emptied: Map<String, Value> =
            m.slots.iter().filter(|s| !s.required && s.kind == SlotKind::Text).map(|s| (s.id.clone(), Value::String(String::new()))).collect();
        self.fill(&emptied).map_err(|e| self.invalid(format!("it does not fill with its optional texts left empty: {e}")))?;
        for counts in groups::counts_to_check(&m.groups) {
            self.fill(&groups::count_keys(&counts)).map_err(|e| {
                let at: Vec<String> = counts.iter().map(|(g, n)| format!("{n} {g}")).collect();
                self.invalid(format!("its examples do not fill it with {}: {e}", at.join(", ")))
            })?;
        }
        Ok(())
    }

    /// The template's timeline with every slot filled: `values` by slot id, the example where a
    /// value is missing or blank. Unknown keys in `values` are an error (a typo would otherwise
    /// silently leave the example). The result is a valid timeline.
    ///
    /// With groups, a group's id in `values` gives how many of its items are used, and a blank
    /// item is left out rather than filled with its example ([`groups::split_values`]).
    pub fn fill(&self, values: &Map<String, Value>) -> Result<Value, TemplateError> {
        let (values, counts) = groups::split_values(&self.meta.groups, values)?;
        let mut resolved = resolve_counted(&self.meta.slots, &values, &counts).map_err(|e| match e {
            Unknown::Key(k) => self.invalid(format!("`{k}` is not one of its slots")),
            Unknown::Value(e) => e,
        })?;
        resolved.extend(groups::count_values(&counts));
        let mut filled = substitute(&groups::prune_timeline(&self.timeline, &counts), &resolved);
        // An optional text left empty takes its text layer with it (an empty caption would still
        // draw its box), and an empty spoken line the narration, as in the scene library.
        for scene in filled["scenes"].as_array_mut().into_iter().flatten() {
            if let Some(layers) = scene.get_mut("layers").and_then(Value::as_array_mut) {
                layers.retain(|l| !(l["kind"] == "text" && l["text"].as_str().is_some_and(|t| t.trim().is_empty())));
            }
            if scene["narration"]["text"].as_str().is_some_and(|t| t.trim().is_empty()) {
                scene.as_object_mut().map(|o| o.remove("narration"));
            }
        }
        let parsed: VideoTimeline =
            serde_json::from_value(filled.clone()).map_err(|e| TemplateError::Timeline(e.to_string()))?;
        vimmer_dsl::validate(&parsed).map_err(|errors| {
            TemplateError::Timeline(errors.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("; "))
        })?;
        Ok(filled)
    }

    /// The template's own files (under `assets/`), relative to its folder, sorted.
    pub fn asset_files(&self) -> Vec<String> {
        asset_files(&self.dir)
    }

    /// Copies the template's own files into `project_dir` (same relative paths), never over a
    /// file that is already there. Returns what was copied.
    pub fn copy_assets(&self, project_dir: &Path) -> std::io::Result<Vec<String>> {
        copy_assets(&self.dir, project_dir)
    }
}

/// The files under `<dir>/assets/`, relative to `dir`, sorted (macOS `._*` and `.DS_Store` left out).
pub fn asset_files(dir: &Path) -> Vec<String> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<String>) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        for e in entries.flatten() {
            let path = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with("._") || name == ".DS_Store" {
                continue;
            }
            if path.is_dir() {
                walk(&path, root, out);
            } else if let Ok(rel) = path.strip_prefix(root) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut out = Vec::new();
    walk(&dir.join("assets"), dir, &mut out);
    out.sort();
    out
}

/// Copies the files under `<dir>/assets/` into `project_dir` (same relative paths), never over a
/// file that is already there. Returns what was copied.
pub fn copy_assets(dir: &Path, project_dir: &Path) -> std::io::Result<Vec<String>> {
    let mut copied = Vec::new();
    for rel in asset_files(dir) {
        let to = project_dir.join(&rel);
        if to.exists() {
            continue;
        }
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(dir.join(&rel), &to)?;
        copied.push(rel);
    }
    Ok(copied)
}

/// Slot ids are letters, digits and `_`, each defined once; every `{{id}}` in `body` (the `what`) names a slot
/// or one of `reserved` (placeholders the caller fills itself), and every slot is used.
pub fn check_slots(slots: &[Slot], body: &Value, what: &str, reserved: &[&str]) -> Result<(), String> {
    let mut ids = BTreeSet::new();
    for s in slots {
        if s.id.is_empty() || !s.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(format!("slot id `{}` must be letters, digits and `_`", s.id));
        }
        if reserved.contains(&s.id.as_str()) {
            return Err(format!("slot id `{}` is reserved", s.id));
        }
        if !ids.insert(s.id.as_str()) {
            return Err(format!("slot `{}` is defined twice", s.id));
        }
    }
    let mut strings = Vec::new();
    walk_strings(body, &mut strings);
    let mut used = BTreeSet::new();
    for text in strings {
        for id in placeholders(text) {
            if reserved.contains(&id) {
                continue;
            }
            if !ids.contains(id) {
                return Err(format!("the {what} uses `{{{{{id}}}}}`, which is not a slot"));
            }
            used.insert(id);
        }
    }
    if let Some(unused) = slots.iter().find(|s| !used.contains(s.id.as_str())) {
        return Err(format!("slot `{}` is not used by the {what}", unused.id));
    }
    Ok(())
}

/// Why [`resolve_values`] failed: a key that is no slot, or a value that does not fit its slot.
#[derive(Debug)]
pub enum Unknown {
    Key(String),
    Value(TemplateError),
}

/// Every slot's value ([`Slot::value`]): `values` by slot id, the example where a value is
/// missing or blank. A key of `values` that is not a slot is an error (a typo would otherwise
/// silently leave the example).
pub fn resolve_values(slots: &[Slot], values: &Map<String, Value>) -> Result<Map<String, Value>, Unknown> {
    resolve_counted(slots, values, &groups::Counts::new())
}

/// [`resolve_values`] with the groups' counts put into examples that name them (`{{count.point}}`).
pub fn resolve_counted(slots: &[Slot], values: &Map<String, Value>, counts: &groups::Counts) -> Result<Map<String, Value>, Unknown> {
    if let Some(unknown) = values.keys().find(|k| !slots.iter().any(|s| &s.id == *k)) {
        return Err(Unknown::Key(unknown.clone()));
    }
    let numbers = groups::count_values(counts);
    let mut resolved = Map::new();
    for slot in slots {
        let value = match &slot.example {
            Value::String(e) if e.contains("{{") => {
                let mut counted = slot.clone();
                counted.example = substitute(&slot.example, &numbers);
                counted.value(values.get(&slot.id))
            }
            _ => slot.value(values.get(&slot.id)),
        };
        resolved.insert(slot.id.clone(), value.map_err(Unknown::Value)?);
    }
    Ok(resolved)
}

/// `v` with every placeholder replaced. A string that is exactly one placeholder takes the
/// value itself (so a number slot gives a JSON number); inside a longer string the value is
/// written as text.
pub fn substitute(v: &Value, values: &Map<String, Value>) -> Value {
    match v {
        Value::String(s) => {
            let trimmed = s.trim();
            if let Some(id) = trimmed.strip_prefix("{{").and_then(|r| r.strip_suffix("}}")) {
                let id = id.trim();
                if !id.contains("{{") && !id.contains("}}") {
                    if let Some(value) = values.get(id) {
                        return value.clone();
                    }
                }
            }
            let mut out = String::with_capacity(s.len());
            let mut rest = s.as_str();
            while let Some(start) = rest.find("{{") {
                let after = &rest[start + 2..];
                let Some(end) = after.find("}}") else { break };
                out.push_str(&rest[..start]);
                match values.get(after[..end].trim()) {
                    Some(Value::String(text)) => out.push_str(text),
                    Some(other) => out.push_str(&other.to_string()),
                    None => out.push_str(&rest[start..start + 2 + end + 2]),
                }
                rest = &after[end + 2..];
            }
            out.push_str(rest);
            Value::String(out)
        }
        Value::Array(a) => Value::Array(a.iter().map(|i| substitute(i, values)).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, i)| (k.clone(), substitute(i, values))).collect()),
        other => other.clone(),
    }
}

// ---------------------------------------------------------------------------------------------
// A model fills the template

/// One slot as a model is shown it. Only what a model can write: text and numbers. Colors and
/// files stay the user's.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AiSlot {
    pub id: String,
    pub label: String,
    /// `text` or `number`.
    pub kind: SlotKind,
    pub hint: String,
    /// Text: most characters. Number: largest value.
    pub max: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    pub required: bool,
    pub spoken: bool,
    /// Text: `max` counts full-width characters, a narrow one half ([`text_length`]).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub full_width: bool,
    /// The template's own example, to show the form and length (not to copy).
    pub example: Value,
}

/// A group as a model is shown it: how many items to write, and each item's slots (only the
/// ones a model fills).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AiGroup {
    pub id: String,
    pub label: String,
    pub min: usize,
    pub max: usize,
    pub items: Vec<Vec<String>>,
}

/// The template's groups as a model is shown them (empty when it has none).
pub fn ai_groups(meta: &TemplateMeta) -> Vec<AiGroup> {
    let fills = |id: &String| meta.slots.iter().any(|s| &s.id == id && matches!(s.kind, SlotKind::Text | SlotKind::Number));
    meta.groups
        .iter()
        .map(|g| AiGroup {
            id: g.id.clone(),
            label: g.label.clone(),
            min: g.min,
            max: g.max(),
            items: g.items.iter().map(|i| i.iter().filter(|id| fills(id)).cloned().collect()).collect(),
        })
        .collect()
}

/// The slots a model fills, in the template's order.
pub fn ai_slots(meta: &TemplateMeta) -> Vec<AiSlot> {
    meta.slots
        .iter()
        .filter(|s| matches!(s.kind, SlotKind::Text | SlotKind::Number))
        .map(|s| AiSlot {
            id: s.id.clone(),
            label: s.label.clone(),
            kind: s.kind,
            hint: s.hint.clone(),
            max: s.max.unwrap_or(if s.kind == SlotKind::Text { DEFAULT_TEXT_MAX as f64 } else { f64::MAX }),
            min: s.min,
            required: s.required,
            spoken: s.spoken,
            full_width: s.full_width && s.kind == SlotKind::Text,
            example: s.example.clone(),
        })
        .collect()
}

/// What a model's reply gives: the values that fit their slots, and what was turned down (the
/// slot keeps its example, or what the user typed).
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Accepted {
    pub values: Map<String, Value>,
    /// One line per value that was not taken, naming the slot's label and why.
    pub rejected: Vec<String>,
}

/// Takes a model's reply (`{"slot_id": value, ...}`) slot by slot: a value is kept only when its
/// slot is one a model may fill and the value fits it. Nothing else in the reply is read, so a
/// model cannot add scenes, change the structure or set a file or a color. An item of a group is
/// taken whole: when one of its values is turned down or a required one is missing, the others
/// are turned down with it (no half-written point). A group's count is not taken from the reply:
/// the items given decide it when the values fill the template.
pub fn accept_reply(template: &Template, reply: &Value) -> Accepted {
    let mut out = accept_slots(template, reply);
    let Some(map) = reply.as_object() else { return out };
    let given = |id: &str| !groups::is_blank(map.get(id));
    for g in &template.meta.groups {
        for (k, item) in g.items.iter().enumerate() {
            let slots: Vec<&Slot> = item.iter().filter_map(|id| template.slot(id)).filter(|s| matches!(s.kind, SlotKind::Text | SlotKind::Number)).collect();
            if !slots.iter().any(|s| given(&s.id)) {
                continue;
            }
            let missing: Vec<&&Slot> = slots.iter().filter(|s| s.required && !given(&s.id)).collect();
            let refused = slots.iter().any(|s| given(&s.id) && !out.values.contains_key(&s.id));
            if missing.is_empty() && !refused {
                continue;
            }
            let whole = format!("{} {} is taken whole", g.item_name(), k + 1);
            for s in &missing {
                out.rejected.push(format!("{}: missing, and {whole}", s.label));
            }
            for s in &slots {
                if out.values.remove(&s.id).is_some() {
                    out.rejected.push(format!("{}: left out, because {whole}", s.label));
                }
            }
        }
    }
    out
}

fn accept_slots(template: &Template, reply: &Value) -> Accepted {
    let mut out = Accepted::default();
    let Some(map) = reply.as_object() else {
        out.rejected.push("the reply is not an object of slot values".into());
        return out;
    };
    for slot in &template.meta.slots {
        let Some(given) = map.get(&slot.id) else { continue };
        if !matches!(slot.kind, SlotKind::Text | SlotKind::Number) {
            out.rejected.push(format!("{}: only you can set this", slot.label));
            continue;
        }
        match slot.value(Some(given)) {
            Ok(v) => {
                out.values.insert(slot.id.clone(), v);
            }
            Err(e) => out.rejected.push(e.to_string()),
        }
    }
    for key in map.keys().filter(|k| template.slot(k).is_none()) {
        out.rejected.push(format!("`{key}` is not a slot of this template"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn shipped() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../templates")
    }

    fn tiny(timeline: Value, slots: Value) -> Template {
        Template {
            dir: PathBuf::from("/nowhere"),
            meta: serde_json::from_value(json!({
                "schema": SCHEMA, "id": "tiny", "name": "Tiny", "description": "d",
                "orientation": "landscape", "duration_s": 3, "slots": slots,
            }))
            .unwrap(),
            timeline,
        }
    }

    fn scene(text: &str) -> Value {
        json!({"fps": 30, "resolution": {"width": 1920, "height": 1080}, "subtitles": [],
            "scenes": [{"id": "a", "duration_ms": 3000, "text": text, "highlights": [], "image": null, "motion": "static", "audio": null,
                "layers": [{"id": "n", "kind": "counter", "x": 0.1, "y": 0.1, "width": 0.5, "to": "{{count}}", "suffix": "{{unit}}", "color": "{{tint}}"}]}]})
    }

    fn slots() -> Value {
        json!([
            {"id": "title", "label": "Title", "kind": "text", "max": 10, "example": "Hello"},
            {"id": "count", "label": "Count", "kind": "number", "min": 0, "max": 100, "example": 42},
            {"id": "unit", "label": "Unit", "kind": "text", "max": 4, "example": "%", "required": false},
            {"id": "tint", "label": "Tint", "kind": "color", "example": "#ff0000"},
        ])
    }

    #[test]
    fn every_shipped_template_is_valid_and_its_examples_make_a_video() {
        let (found, skipped) = list(&shipped());
        assert_eq!(skipped, Vec::<String>::new());
        let ids: Vec<&str> = found.iter().map(|t| t.meta.id.as_str()).collect();
        assert_eq!(ids, ["before-after", "by-the-numbers", "event-invite", "field-report", "footage-montage", "photo-story", "product-intro", "product-showcase", "profile", "property-listing", "talking-head", "testimonials", "tips-list"], "by name");
        assert!(found.iter().any(|t| t.meta.orientation == "portrait"), "both formats ship");
        for t in &found {
            // The gallery's card and look: a line, tags, a picture and a preview made from the sample.
            assert!(!t.meta.summary.is_empty() && !t.meta.good_for.is_empty(), "{}: summary and good_for", t.meta.id);
            assert!(t.thumb().is_some() && t.preview().is_some(), "{}: run `vimmer template previews {}`", t.meta.id, t.meta.id);
            assert!(t.poster_ms() < u64::from(t.meta.duration_s) * 1000, "{}: the poster is inside the video", t.meta.id);
            assert!(t.scene_count() >= 3, "{}", t.meta.id);
            // Narration is marked (or the user's clips speak), and there is an accent color to make it one's own.
            let clips = t.meta.slots.iter().any(|s| s.kind == SlotKind::Video);
            assert!((clips || t.meta.slots.iter().any(|s| s.spoken)) && t.meta.slots.iter().any(|s| s.kind == SlotKind::Color), "{}", t.meta.id);
            // Templates whose samples are real photographs say where each one comes from.
            let credits = t.dir.join("CREDITS.md");
            if ["profile", "field-report", "testimonials"].contains(&t.meta.id.as_str()) {
                assert!(credits.is_file(), "{}: CREDITS.md names the photos' sources", t.meta.id);
            }
            if let Ok(text) = fs::read_to_string(&credits) {
                for f in t.asset_files().iter().filter(|f| f.ends_with(".jpg")) {
                    assert!(text.contains(&format!("`{f}`")), "{}: CREDITS.md does not name {f}", t.meta.id);
                }
            }
            // The gallery files are not part of a project made from it.
            assert!(t.asset_files().iter().all(|f| f.starts_with("assets/")), "{}", t.meta.id);
            let filled = t.fill(&Map::new()).unwrap_or_else(|e| panic!("{}: {e}", t.meta.id));
            assert!(!filled.to_string().contains("{{"), "{}: a placeholder is left", t.meta.id);
            // Every file the examples name is one the template brings or the shared library has.
            for slot in t.meta.slots.iter().filter(|s| matches!(s.kind, SlotKind::Image | SlotKind::Video)) {
                let path = slot.example.as_str().unwrap();
                assert!(t.dir.join(path).is_file(), "{}: {path} is missing", t.meta.id);
            }
            assert!(!ai_slots(&t.meta).is_empty());
        }
    }

    #[test]
    fn full_width_limits_count_a_letter_as_half() {
        assert_eq!(text_length("丝柔 Dryer。", true), 1.0 + 1.0 + 0.5 * 6.0 + 1.0);
        assert_eq!(text_length("丝柔 Dryer。", false), 9.0);
        let all: Vec<Slot> = serde_json::from_value(slots()).unwrap();
        let mut slot = all.into_iter().find(|s| s.id == "title").unwrap();
        slot.full_width = true;
        let ok = |v: &str| slot.value(Some(&json!(v))).map(|_| ()).map_err(|e| e.to_string());
        assert_eq!(ok("twenty letters fit!!"), Ok(()));
        assert!(ok("twenty-one letters!!!").unwrap_err().contains("is 10.5 wide (a letter or space counts half); at most 10 fit"));
        assert!(ok("十一个汉字太长了吧真的").is_err());
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../templates/product-showcase");
        let t = load(&path).unwrap();
        assert!(t.meta.slots.iter().all(|s| s.full_width) && ai_slots(&t.meta).iter().any(|s| s.full_width));
    }

    #[test]
    fn the_gallery_fields_are_optional_and_the_poster_has_a_default() {
        let t = tiny(scene("{{title}}"), slots());
        assert_eq!((t.meta.summary.as_str(), t.meta.good_for.len(), t.poster_ms()), ("", 0, DEFAULT_POSTER_MS));
        assert_eq!((t.thumb(), t.preview(), t.scene_count()), (None, None, 1));
        // Written back without the empty fields, so older template files stay as they were.
        let text = serde_json::to_string(&t.meta).unwrap();
        assert!(!text.contains("summary") && !text.contains("good_for") && !text.contains("poster_ms"), "{text}");
    }

    #[test]
    fn filling_puts_values_where_the_placeholders_are() {
        let t = tiny(scene("{{title}} world"), slots());
        t.check().unwrap();
        let filled = t.fill(json!({"title": "Hi", "count": "12.5", "unit": ""}).as_object().unwrap()).unwrap();
        let s = &filled["scenes"][0];
        assert_eq!(s["text"], "Hi world");
        assert_eq!(s["layers"][0]["to"], json!(12.5), "a number slot gives a JSON number");
        assert_eq!(s["layers"][0]["suffix"], "", "an optional text may be emptied");
        assert_eq!(s["layers"][0]["color"], "#ff0000", "a missing value takes the example");
        // Blank required values take the example too.
        let blank = t.fill(json!({"title": "  "}).as_object().unwrap()).unwrap();
        assert_eq!(blank["scenes"][0]["text"], "Hello world");
    }

    #[test]
    fn values_outside_a_slots_limits_are_turned_down_by_name() {
        let t = tiny(scene("{{title}}"), slots());
        let err = |v: Value| t.fill(v.as_object().unwrap()).unwrap_err().to_string();
        assert_eq!(err(json!({"title": "far too long a title"})), "Title: is 20 characters; at most 10 fit");
        assert_eq!(err(json!({"count": 101})), "Count: is 101; the largest allowed is 100");
        assert_eq!(err(json!({"count": "many"})), "Count: must be a number");
        assert_eq!(err(json!({"tint": "red"})), "Tint: must be a color like #6366f1");
        assert_eq!(err(json!({"title": "{{count}}"})), "Title: must not contain `{{`");
        assert_eq!(err(json!({"nope": 1})), "template `tiny`: `nope` is not one of its slots");
    }

    #[test]
    fn a_video_slot_takes_a_clip_of_the_project_and_only_the_user_sets_it() {
        let timeline = json!({"fps": 30, "resolution": {"width": 1080, "height": 1920}, "subtitles": [],
            "scenes": [{"id": "talk", "duration_ms": 2000, "duration_mode": "clip", "text": null, "highlights": [], "image": null, "motion": "static", "audio": null,
                "video": {"src": "{{clip}}", "volume": 1, "fit": "cover"},
                "layers": [{"id": "pip", "kind": "video", "src": "{{broll}}", "x": 0.6, "y": 0.1, "width": 0.3, "height": 0.2, "fit_time": "loop"}]}]});
        let t = tiny(timeline, json!([
            {"id": "clip", "label": "Your recording", "kind": "video", "example": "assets/clips/talk.mp4"},
            {"id": "broll", "label": "Cutaway", "kind": "video", "example": "assets/clips/cut.MOV"},
        ]));
        t.check().unwrap();
        let filled = t.fill(json!({"clip": "imports/me.mov"}).as_object().unwrap()).unwrap();
        assert_eq!(filled["scenes"][0]["video"], json!({"src": "imports/me.mov", "volume": 1, "fit": "cover"}), "the template's clip fields stay");
        assert_eq!(filled["scenes"][0]["layers"][0]["src"], "assets/clips/cut.MOV", "a blank slot takes its placeholder");
        let err = |v: Value| t.fill(v.as_object().unwrap()).unwrap_err().to_string();
        assert_eq!(err(json!({"clip": "me.jpg"})), "Your recording: must be a video file of the project (mp4, mov, m4v, webm)");
        assert_eq!(err(json!({"clip": "/Users/me/talk.mp4"})), "Your recording: must be a video file of the project (mp4, mov, m4v, webm)");
        assert_eq!(err(json!({"clip": "../talk.mp4"})), "Your recording: must be a video file of the project (mp4, mov, m4v, webm)");
        assert!(t.fill(json!({"clip": "asset:m-12"}).as_object().unwrap()).is_ok(), "a project file by id");
        // A model never sees or sets it.
        assert!(ai_slots(&t.meta).is_empty());
        assert_eq!(accept_reply(&t, &json!({"clip": "x.mp4"})).rejected, ["Your recording: only you can set this"]);
        assert_eq!(serde_json::to_value(SlotKind::Video).unwrap(), "video");
    }

    #[test]
    fn a_broken_template_says_what_is_wrong() {
        let why = |t: Template| t.check().unwrap_err().to_string();
        assert!(why(tiny(scene("{{titel}}"), slots())).contains("uses `{{titel}}`, which is not a slot"));
        let mut extra = slots();
        extra.as_array_mut().unwrap().push(json!({"id": "spare", "label": "Spare", "kind": "text", "example": "x"}));
        assert!(why(tiny(scene("{{title}}"), extra)).contains("slot `spare` is not used"));
        let mut long = slots();
        long[0]["example"] = json!("an example that does not fit");
        assert!(why(tiny(scene("{{title}}"), long)).contains("its examples do not fill it"));
        let mut t = tiny(scene("{{title}}"), slots());
        t.meta.schema = "other/9".into();
        assert!(why(t).contains("schema is `other/9`"));
        let mut t = tiny(scene("{{title}}"), slots());
        t.meta.summary = "x".repeat(MAX_SUMMARY + 1);
        assert!(why(t).contains("summary is longer than 90"));
        let mut t = tiny(scene("{{title}}"), slots());
        t.meta.good_for = vec!["a".into(), "b".into(), "c".into(), "d".into(), "e".into()];
        assert!(why(t).contains("more than 4 `good_for` tags"));
        let mut t = tiny(scene("{{title}}"), slots());
        t.meta.good_for = vec![" ".into()];
        assert!(why(t).contains("must be 1 to 24 characters"));
    }

    #[test]
    fn a_models_reply_only_fills_text_and_numbers_within_limits() {
        let t = tiny(scene("{{title}}"), slots());
        assert_eq!(ai_slots(&t.meta).iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["title", "count", "unit"]);
        let got = accept_reply(
            &t,
            &json!({"title": "Short", "count": 7, "unit": "a long unit", "tint": "#00ff00", "scenes": [], "extra": "x"}),
        );
        assert_eq!(Value::Object(got.values.clone()), json!({"title": "Short", "count": 7.0}));
        assert_eq!(
            got.rejected,
            [
                "Unit: is 11 characters; at most 4 fit",
                "Tint: only you can set this",
                "`extra` is not a slot of this template",
                "`scenes` is not a slot of this template",
            ]
        );
        // What was accepted fills the template.
        t.fill(&got.values).unwrap();
        assert_eq!(accept_reply(&t, &json!("text")).rejected, ["the reply is not an object of slot values"]);
    }
}
