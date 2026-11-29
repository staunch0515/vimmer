//! "Import a video…" in the app: a finished video becomes a new, editable project made from the
//! scene library, with the video's structure (shots, layouts, text, pacing, narration). Nothing of
//! its pictures or sound goes into the project. The same engine as `vimmer breakdown` (step 1,
//! `vimmer_media::breakdown`) and `vimmer remake` (step 2, `vimmer_storyboard::remake`), called as
//! libraries; reports: `docs/导入成片-第{1,2,3}步-*.md`.
//!
//! 1. `video_import_start`: the local analysis, in the background (`video-import-progress`
//!    events, then one `video-import-analysed` event with the review). Free; nothing is sent.
//!    A video analysed before opens at once (the breakdown is cached by content).
//! 2. The review (the dialog holds the edits): `video_import_remap` gives the mapping of some
//!    scenes to another library scene (a layout's scenes together).
//! 3. `video_import_model_preview`: the exact text a model mapping would send, and its cost.
//!    `video_import_model_map` sends it — refused without `confirmed`, and refused when the text
//!    is not the one the person saw. Pictures are never sent.
//! 4. `video_import_create`: the edited scenes of one part become a project in the projects root.
//!
//! The API key: as for every other model call here ([`crate::api_key`]); returned text is scrubbed.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use tauri::{AppHandle, Emitter, Manager, State};
use vimmer_media::breakdown::{breakdown, breakdown_dir, read_cached, Breakdown, BreakdownOptions};
use vimmer_media::{Limits, MediaError, Transcriber, WhisperCli};
use vimmer_storyboard::generate::{FailureKind, LlmHelper};
use vimmer_storyboard::remake::map::{fit_values, layout_plan, map_row, map_scene, no_examples, Mapping};
use vimmer_storyboard::remake::outline::{OLayout, OScene, Outline, RULES};
use vimmer_storyboard::remake::{self, build, Report};
use vimmer_storyboard::remake_ai::{self, MapOptions};
use vimmer_storyboard::scene_template::{self, Format, SceneTemplate};
use vimmer_storyboard::template::SlotKind;

use crate::api_key::{helper_key, scrub, NO_KEY_MESSAGE};
use crate::studio::{ProjectSummary, Studio};

pub const PROGRESS_EVENT: &str = "video-import-progress";
pub const ANALYSED_EVENT: &str = "video-import-analysed";
/// The analysis of a video of this length takes about `BASE + PER_SECOND * seconds` ms (measured
/// in step 1: 20–35 s for a minute or two, about 8 minutes for 35 minutes).
const ESTIMATE_BASE_MS: f64 = 15_000.0;
const ESTIMATE_PER_SECOND_MS: f64 = 220.0;
/// Where the app keeps the helper it was built with (see `build.rs`), inside its resources.
pub const BUNDLED_OCR_HELPER: &str = "resources/vimmer-ocr";

/// The running analysis (one at a time) with its cancel flag, the model call's cancel flag, and
/// the reviews analysed, by id.
#[derive(Default)]
pub struct ImportState {
    jobs: Mutex<HashMap<String, Arc<AtomicBool>>>,
    model: Mutex<Option<Arc<AtomicBool>>>,
    reviews: Mutex<HashMap<String, Arc<Review>>>,
}

/// One analysed video, kept while its review is open.
pub struct Review {
    pub id: String,
    pub video: PathBuf,
    /// The breakdown's folder (frames, contact sheet).
    pub dir: PathBuf,
    pub breakdown: Breakdown,
    pub outline: Outline,
    pub rules: Vec<Mapping>,
    pub library: Vec<SceneTemplate>,
    pub format: Format,
    pub cached: bool,
}

static SEQ: AtomicU64 = AtomicU64::new(1);

fn format_of(o: &Outline) -> Format {
    if o.orientation == "portrait" {
        Format::Portrait
    } else {
        Format::Landscape
    }
}

/// Estimated analysis time of a video of `duration_ms`, ms.
pub fn estimate_ms(duration_ms: u64) -> u64 {
    (ESTIMATE_BASE_MS + ESTIMATE_PER_SECOND_MS * duration_ms as f64 / 1000.0).round() as u64
}

// ---- 1. Analysis ----

/// What the analysis runs with. Tests give their own.
pub struct AnalyseEnv {
    pub ffmpeg: PathBuf,
    /// `<public>/generated/media`: the breakdown cache, shared with `vimmer breakdown`.
    pub cache_root: PathBuf,
    /// Where the CLI's way compiles the text helper when the app has none built in.
    pub helper_cache: PathBuf,
    pub ocr_helper: Option<PathBuf>,
    pub whisper: Option<WhisperCli>,
    pub whisper_missing: Option<String>,
}

/// One progress event: a stage of the breakdown, and how far it is when that is known.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    /// `frames`, `shots`, `text`, `speech`, `music`, `outline`.
    pub stage: String,
    pub message: String,
    pub done: Option<usize>,
    pub total: Option<usize>,
}

/// The breakdown's progress line as a stage.
pub fn stage_of(line: &str) -> &'static str {
    let l = line.to_lowercase();
    if l.contains("frames") && l.starts_with("reading the") {
        "frames"
    } else if l.ends_with("shots") {
        "shots"
    } else if l.contains("text") {
        "text"
    } else if l.contains("speech") {
        "speech"
    } else if l.contains("beat") || l.contains("music") {
        "music"
    } else {
        "frames"
    }
}

/// The breakdown of `video` (cached by content), reporting progress.
pub fn analyse(video: &Path, env: &AnalyseEnv, limits: &Limits, emit: &(dyn Fn(Progress) + Sync)) -> Result<(Breakdown, PathBuf), String> {
    if !video.is_file() {
        return Err(format!("{} is not a file.", video.display()));
    }
    let progress = |line: &str| emit(Progress { stage: stage_of(line).into(), message: capitalised(line), done: None, total: None });
    let counted = |stage: &str, done: usize, total: usize| {
        let (ui, message) = match stage {
            "frames" => ("frames", format!("Reading the frames: {done} of about {total}")),
            "detect" => ("shots", "Finding where each shot starts".to_string()),
            "extract" => ("text", format!("Taking out the frames to read: {done} of {total}")),
            _ => ("text", format!("Reading the text on screen: {done} of {total} frames")),
        };
        let known = total > 0;
        emit(Progress { stage: ui.into(), message, done: known.then_some(done), total: known.then_some(total) })
    };
    let opts = BreakdownOptions {
        ffmpeg: env.ffmpeg.clone(),
        cache_root: env.cache_root.clone(),
        helper_cache: env.helper_cache.clone(),
        ocr_helper: env.ocr_helper.clone(),
        text: true,
        transcriber: env.whisper.as_ref().map(|w| w as &dyn Transcriber),
        transcriber_missing: env.whisper_missing.clone(),
        language: None,
        music: true,
        force: false,
        limits: limits.clone(),
        progress: &progress,
        counted: Some(&counted),
    };
    breakdown(video, &opts).map_err(|e| match e {
        MediaError::Cancelled => CANCELLED.to_string(),
        e => e.to_string(),
    })
}

pub const CANCELLED: &str = "Stopped.";

fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// The review of an analysed video: the outline, the rules' mapping and the library.
pub fn review(id: &str, video: &Path, dir: &Path, doc: Breakdown, library: Vec<SceneTemplate>, cached: bool) -> Result<Review, String> {
    let outline = remake::outline(&doc);
    if outline.scenes.is_empty() {
        return Err("No shots were found in this video.".into());
    }
    let format = format_of(&outline);
    let rules = remake::map_by_rules(&outline, &library, format);
    Ok(Review { id: id.into(), video: video.to_path_buf(), dir: dir.to_path_buf(), breakdown: doc, outline, rules, library, format, cached })
}

// ---- The review, as the dialog shows it ----

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MappingView {
    pub scene: usize,
    pub template: String,
    /// The rules' reading of the scene (`step_rows`, `card`, …).
    pub shape: String,
    pub values: Map<String, Value>,
    pub gap: Option<String>,
    pub left_out: Vec<String>,
    pub shortened: Vec<String>,
    /// Required fields nothing filled.
    pub examples: Vec<String>,
    /// `rules` or the model's name.
    pub by: String,
}

impl From<&Mapping> for MappingView {
    fn from(m: &Mapping) -> Self {
        Self {
            scene: m.scene,
            template: m.template.clone(),
            shape: serde_json::to_value(m.shape).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default(),
            values: m.values.clone(),
            gap: m.gap.clone(),
            left_out: m.left_out.clone(),
            shortened: m.shortened.clone(),
            examples: m.examples.clone(),
            by: m.by.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StepView {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: Vec<String>,
    pub speech: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TextView {
    pub role: String,
    pub text: String,
    pub phonetic: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SceneView {
    pub n: usize,
    pub start_ms: u64,
    pub duration_ms: u64,
    pub starts: String,
    pub layout: Option<String>,
    /// The reference's frame for this scene (absolute path), when it is there.
    pub frame: Option<String>,
    pub texts: Vec<TextView>,
    pub steps: Vec<StepView>,
    /// `None`: what is said is not known.
    pub speech: Option<String>,
    pub speech_notes: Vec<String>,
    pub uncertain: Vec<String>,
    pub mapping: MappingView,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SlotView {
    pub id: String,
    pub label: String,
    pub max: Option<f64>,
    pub required: bool,
}

/// A library scene the review can choose, with its text fields.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LibraryView {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub category: String,
    pub thumb: Option<String>,
    /// Its text fields (not the narration, not colors or pictures).
    pub slots: Vec<SlotView>,
    /// It has a narration field.
    pub spoken: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PartView {
    /// 1-based.
    pub part: usize,
    /// Scene numbers, first and last.
    pub first: usize,
    pub last: usize,
    pub scenes: usize,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CleaningView {
    pub rule: String,
    pub what: String,
    pub count: usize,
    pub examples: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ReviewView {
    pub id: String,
    /// The video's file name, and its path.
    pub source: String,
    pub video: String,
    pub duration_ms: u64,
    pub orientation: String,
    pub cached: bool,
    /// How long the analysis took when it was made.
    pub analysed_ms: u64,
    pub text_reason: Option<String>,
    pub speech_reason: Option<String>,
    pub language: Option<String>,
    pub scenes: Vec<SceneView>,
    pub layouts: Vec<OLayout>,
    pub parts: Vec<PartView>,
    pub library: Vec<LibraryView>,
    pub cleaning: Vec<CleaningView>,
    /// The name a project gets unless the person gives another (`… (part N of M)` is added).
    pub name: String,
}

pub fn library_view(t: &SceneTemplate, format: Format) -> LibraryView {
    LibraryView {
        id: t.meta.id.clone(),
        name: t.meta.name.clone(),
        summary: t.meta.summary.clone(),
        category: t.meta.category.clone(),
        thumb: t.thumb(format).map(|p| p.display().to_string()),
        slots: text_slots(t).map(|s| SlotView { id: s.id.clone(), label: s.label.clone(), max: s.max, required: s.required }).collect(),
        spoken: t.meta.slots.iter().any(|s| s.spoken),
    }
}

fn text_slots(t: &SceneTemplate) -> impl Iterator<Item = &vimmer_storyboard::template::Slot> {
    t.meta.slots.iter().filter(|s| s.kind == SlotKind::Text && !s.spoken)
}

fn default_name(o: &Outline) -> String {
    let stem = Path::new(&o.source).file_stem().and_then(|s| s.to_str()).unwrap_or("Video").to_string();
    format!("{stem} remake")
}

pub fn parts_of(o: &Outline) -> Vec<std::ops::Range<usize>> {
    build::parts(o, build::DEFAULT_PART_MS)
}

pub fn review_view(r: &Review) -> ReviewView {
    let o = &r.outline;
    let frame = |s: &OScene| {
        r.breakdown.shots.iter().find(|x| x.index == s.shot).map(|x| r.dir.join(&x.frame.file)).filter(|p| p.is_file()).map(|p| p.display().to_string())
    };
    let scenes = o
        .scenes
        .iter()
        .zip(&r.rules)
        .map(|(s, m)| SceneView {
            n: s.n,
            start_ms: s.start_ms,
            duration_ms: s.duration_ms,
            starts: s.starts.clone(),
            layout: s.layout.clone(),
            frame: frame(s),
            texts: s
                .texts
                .iter()
                .map(|t| TextView { role: serde_json::to_value(t.role).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default(), text: t.text.clone(), phonetic: t.phonetic })
                .collect(),
            steps: s.steps.iter().map(|st| StepView { start_ms: st.start_ms, end_ms: st.end_ms, text: st.text.clone(), speech: st.speech.clone() }).collect(),
            speech: s.speech.clone(),
            speech_notes: s.speech_notes.clone(),
            uncertain: s.uncertain.clone(),
            mapping: m.into(),
        })
        .collect();
    let parts = parts_of(o)
        .iter()
        .enumerate()
        .map(|(k, range)| PartView {
            part: k + 1,
            first: o.scenes[range.start].n,
            last: o.scenes[range.end - 1].n,
            scenes: range.len(),
            duration_ms: o.scenes[range.clone()].iter().map(|s| s.duration_ms.max(build::MIN_SCENE_MS)).sum(),
        })
        .collect();
    let mut library: Vec<LibraryView> = r.library.iter().filter(|t| t.supports(r.format)).map(|t| library_view(t, r.format)).collect();
    library.sort_by(|a, b| a.category.cmp(&b.category).then_with(|| a.name.cmp(&b.name)));
    let cleaning = o
        .cleaning
        .iter()
        .filter(|(_, u)| u.count > 0)
        .map(|(rule, u)| CleaningView {
            rule: rule.clone(),
            what: RULES.iter().find(|(id, _)| id == rule).map(|(_, w)| (*w).to_string()).unwrap_or_default(),
            count: u.count,
            examples: u.examples.clone(),
        })
        .collect();
    let d = &r.breakdown;
    ReviewView {
        id: r.id.clone(),
        source: o.source.clone(),
        video: r.video.display().to_string(),
        duration_ms: o.duration_ms,
        orientation: o.orientation.clone(),
        cached: r.cached,
        analysed_ms: d.timings.total_ms,
        text_reason: (!d.text_recognition.available).then(|| d.text_recognition.reason.clone().unwrap_or_else(|| "not available".into())),
        speech_reason: (!d.speech.available).then(|| d.speech.reason.clone().unwrap_or_else(|| "not available".into())),
        language: o.language.clone(),
        scenes,
        layouts: o.layouts.clone(),
        parts,
        library,
        cleaning,
        name: default_name(o),
    }
}

// ---- 2. Edits ----

/// One scene as the person left it in the review.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SceneEdit {
    pub n: usize,
    pub template: String,
    #[serde(default)]
    pub values: Map<String, Value>,
    /// What is said; `None`: unknown (no narration).
    #[serde(default)]
    pub speech: Option<String>,
    #[serde(default)]
    pub dropped: bool,
}

/// The review's scenes after the edits: the outline without the dropped scenes and with the
/// narration given, and each kept scene's mapping (its values made to fit their slots, as the
/// rules' values are). Scenes the edits do not name keep the rules' mapping.
pub fn edited(r: &Review, edits: &[SceneEdit]) -> Result<(Outline, Vec<Mapping>), String> {
    let mut o = r.outline.clone();
    let mut maps: Vec<Mapping> = Vec::new();
    let mut scenes: Vec<OScene> = Vec::new();
    for (s, rule) in r.outline.scenes.iter().zip(&r.rules) {
        let Some(e) = edits.iter().find(|e| e.n == s.n) else {
            scenes.push(s.clone());
            maps.push(rule.clone());
            continue;
        };
        if e.dropped {
            continue;
        }
        let mut s = s.clone();
        s.speech = e.speech.as_ref().map(|t| t.trim().to_string());
        let m = mapping_of(r, rule, e)?;
        scenes.push(s);
        maps.push(m);
    }
    if scenes.is_empty() {
        return Err("Every scene was dropped: keep at least one.".into());
    }
    let kept: Vec<usize> = scenes.iter().map(|s| s.n).collect();
    o.layouts = o
        .layouts
        .iter()
        .map(|l| OLayout { id: l.id.clone(), slots: l.slots.clone(), scenes: l.scenes.iter().copied().filter(|n| kept.contains(n)).collect() })
        .filter(|l| !l.scenes.is_empty())
        .collect();
    o.scenes = scenes;
    Ok((o, maps))
}

/// The mapping an edit gives: its library scene, its values fitted to that scene's text slots
/// (other slots — colors, the accent — kept from the rules when the scene is the same).
fn mapping_of(r: &Review, rule: &Mapping, e: &SceneEdit) -> Result<Mapping, String> {
    let t = r
        .library
        .iter()
        .find(|t| t.meta.id == e.template && t.supports(r.format))
        .ok_or_else(|| format!("Scene {}: the library has no `{}` for {} videos.", e.n, e.template, r.format.name()))?;
    let mut raw = Map::new();
    if t.meta.id == rule.template {
        for (k, v) in &rule.values {
            if t.slot(k).is_some_and(|s| s.kind != SlotKind::Text) {
                raw.insert(k.clone(), v.clone());
            }
        }
    }
    for (k, v) in &e.values {
        if t.slot(k).is_some_and(|s| s.kind == SlotKind::Text && !s.spoken) {
            raw.insert(k.clone(), v.clone());
        }
    }
    let (values, shortened) = fit_values(t, &raw);
    let mut m = Mapping {
        scene: e.n,
        shape: rule.shape,
        template: t.meta.id.clone(),
        role: rule.role.clone(),
        values,
        gap: if t.meta.id == rule.template { rule.gap.clone() } else { None },
        left_out: if t.meta.id == rule.template { rule.left_out.clone() } else { Vec::new() },
        shortened,
        examples: Vec::new(),
        by: if same_values(rule, t, &e.values) { rule.by.clone() } else { "edited".into() },
    };
    no_examples(t, &mut m);
    Ok(m)
}

fn same_values(rule: &Mapping, t: &SceneTemplate, given: &Map<String, Value>) -> bool {
    rule.template == t.meta.id && text_slots(t).all(|s| rule.values.get(&s.id).and_then(Value::as_str).unwrap_or("") == given.get(&s.id).and_then(Value::as_str).unwrap_or(""))
}

/// Scenes `scenes` mapped to library scene `template` by the rules' placement (a layout's rows
/// with the layout's one slot plan, so every card is filled the same way).
pub fn remap(r: &Review, scenes: &[usize], template: &str) -> Result<Vec<MappingView>, String> {
    let t = r
        .library
        .iter()
        .find(|t| t.meta.id == template && t.supports(r.format))
        .ok_or_else(|| format!("The library has no `{template}` for {} videos.", r.format.name()))?;
    let mut plans: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    let mut out = Vec::new();
    for &n in scenes {
        let (s, rule) = r.outline.scenes.iter().zip(&r.rules).find(|(s, _)| s.n == n).ok_or_else(|| format!("There is no scene {n}."))?;
        let m = match s.layout.as_ref().filter(|_| s.steps.len() < 2) {
            Some(l) => {
                let plan = plans.entry(l.clone()).or_insert_with(|| layout_plan(&r.outline, l, t));
                map_row(&r.library, r.format, s, rule.shape, template, plan)
            }
            None => map_scene(&r.library, r.format, s, rule.shape, template),
        };
        out.push(MappingView::from(&m));
    }
    Ok(out)
}

// ---- 3. A model maps the scenes ----

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ModelPreview {
    /// Exactly what is sent (besides the fixed instructions, `prompts/remake_map.md`).
    pub message: String,
    pub units: usize,
    pub scenes: usize,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub usd: f64,
    pub model: String,
    /// An API key is set (the key itself is not read here).
    pub key_present: bool,
    pub no_key_message: Option<String>,
}

pub fn model_preview(r: &Review, edits: &[SceneEdit], model: &str, key_present: bool) -> Result<ModelPreview, String> {
    let (o, maps) = edited(r, edits)?;
    let units = remake_ai::units(&o);
    let message = remake_ai::message(&o, &maps, &r.library, &units);
    let opts = MapOptions { model: model.into(), ..MapOptions::default() };
    let e = remake_ai::estimate(&message, units.len(), &opts)?;
    Ok(ModelPreview {
        message,
        units: units.len(),
        scenes: o.scenes.len(),
        input_tokens: e.input_tokens,
        output_tokens: e.output_tokens,
        usd: e.usd,
        model: e.model,
        key_present,
        no_key_message: (!key_present).then(|| NO_KEY_MESSAGE.to_string()),
    })
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelArgs {
    pub review: String,
    pub edits: Vec<SceneEdit>,
    #[serde(default)]
    pub model: Option<String>,
    /// The text the person saw; nothing is sent when the scenes now give another.
    pub message: String,
    #[serde(default)]
    pub confirmed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub scene: usize,
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ModelResult {
    pub ok: bool,
    /// Every kept scene's mapping (the rules' or the person's where the model's was not taken).
    pub mappings: Vec<MappingView>,
    /// Scenes whose library scene the model changed.
    pub changed: Vec<Change>,
    /// Scenes whose text the model filled differently (same library scene).
    pub refilled: Vec<usize>,
    pub rejected: Vec<String>,
    pub missing: Vec<String>,
    pub usd: f64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub model: String,
    pub error: Option<String>,
    pub error_kind: Option<String>,
}

/// Sends the mapping request (after the person agreed to exactly `a.message`). A failure leaves
/// the mapping as it was; the result says why. `secret` is removed from everything returned.
pub fn run_model(r: &Review, a: &ModelArgs, helper: Option<&LlmHelper>, work_dir: &Path, limits: &Limits, key_present: bool, secret: Option<&str>) -> ModelResult {
    let model = a.model.clone().unwrap_or_else(|| remake_ai::DEFAULT_MODEL.to_string());
    let fail = |kind: &str, error: String| ModelResult { model: model.clone(), error: Some(error), error_kind: Some(kind.into()), ..ModelResult::default() };
    if !a.confirmed {
        return fail("not_confirmed", "Nothing was sent: the request was not confirmed.".into());
    }
    let (o, maps) = match edited(r, &a.edits) {
        Ok(x) => x,
        Err(e) => return fail("input", e),
    };
    let units = remake_ai::units(&o);
    if remake_ai::message(&o, &maps, &r.library, &units) != a.message {
        return fail("changed", "Nothing was sent: the scenes changed since you looked at the request. Look at it again.".into());
    }
    if !key_present {
        return fail("no_api_key", NO_KEY_MESSAGE.into());
    }
    let Some(helper) = helper else {
        return fail("helper_missing", "The Claude helper is not set up.".into());
    };
    let opts = MapOptions { model: model.clone(), ..MapOptions::default() };
    let result = remake_ai::map_with_model(helper, &o, &maps, &r.library, &opts, work_dir, limits, key_present);
    let _ = std::fs::remove_dir_all(work_dir);
    let clean = |t: &str| scrub(t, secret.map(str::trim).filter(|s| !s.is_empty()));
    match result {
        Ok(m) => {
            let mut changed = Vec::new();
            let mut refilled = Vec::new();
            for (before, after) in maps.iter().zip(&m.accepted.maps) {
                if before.template != after.template {
                    changed.push(Change { scene: before.scene, from: before.template.clone(), to: after.template.clone() });
                } else if before.values != after.values {
                    refilled.push(before.scene);
                }
            }
            let view = ModelResult {
                ok: true,
                mappings: m.accepted.maps.iter().map(MappingView::from).collect(),
                changed,
                refilled,
                rejected: m.accepted.rejected.iter().map(|x| clean(x)).collect(),
                missing: m.accepted.missing.clone(),
                usd: m.usage.cost_usd,
                input_tokens: m.usage.input_tokens + m.usage.cache_creation_input_tokens + m.usage.cache_read_input_tokens,
                output_tokens: m.usage.output_tokens,
                model: m.model,
                error: None,
                error_kind: None,
            };
            // The key cannot be in a model's reply, but nothing leaves here unscrubbed.
            let text = clean(&serde_json::to_string(&view).expect("serializes"));
            serde_json::from_str(&text).unwrap_or(view)
        }
        Err(f) => {
            let kind = if f.kind == FailureKind::Helper && f.message.contains("install_llm.sh") { "helper_missing".to_string() } else { vimmer_storyboard::edit_claude::failure_kind_name(&f.kind) };
            ModelResult {
                usd: f.usage.cost_usd,
                input_tokens: f.usage.input_tokens,
                output_tokens: f.usage.output_tokens,
                ..fail(&kind, clean(&f.message))
            }
        }
    }
}

// ---- 4. The project ----

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateArgs {
    pub review: String,
    pub edits: Vec<SceneEdit>,
    /// 1-based; default 1.
    #[serde(default)]
    pub part: Option<usize>,
    pub name: String,
    /// How the mapping was made, for `source/remake.json` (`rules`, or the model's run).
    #[serde(default)]
    pub mapped_by: Option<String>,
    /// The text a model was sent, kept as `source/model-request.txt`.
    #[serde(default)]
    pub model_request: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Created {
    pub project: ProjectSummary,
    /// Scenes built, and those that could not be (number, why).
    pub scenes: usize,
    pub failed: Vec<(usize, String)>,
}

/// The part `part` of the edited scenes as a project in the studio's root: `project.json`,
/// `timeline.json`, the library scenes' own files, and `source/` as `vimmer remake` writes it.
pub fn create(studio: &Studio, r: &Review, a: &CreateArgs, engine: Option<&str>) -> Result<Created, String> {
    let all = parts_of(&r.outline);
    let part = a.part.unwrap_or(1);
    if part == 0 || part > all.len() {
        return Err(format!("There are {} part(s); choose one from 1 to {}.", all.len(), all.len()));
    }
    let range = all[part - 1].clone();
    let in_part: Vec<usize> = r.outline.scenes[range.clone()].iter().map(|s| s.n).collect();
    let (full, full_maps) = edited(r, &a.edits)?;
    // This part's kept scenes, as an outline of their own.
    let mut o = full.clone();
    let keep: Vec<usize> = full.scenes.iter().enumerate().filter(|(_, s)| in_part.contains(&s.n)).map(|(i, _)| i).collect();
    if keep.is_empty() {
        return Err(format!("Every scene of part {part} was dropped: keep at least one."));
    }
    o.scenes = keep.iter().map(|&i| full.scenes[i].clone()).collect();
    let maps: Vec<Mapping> = keep.iter().map(|&i| full_maps[i].clone()).collect();
    let made = build::timeline(&o, &maps, &r.library, 0..o.scenes.len());
    if let Err(problems) = build::check(&made.timeline) {
        return Err(format!("The remade video is not valid (a bug): {}", problems.join("; ")));
    }
    if made.built.is_empty() {
        let why: Vec<String> = made.failed.iter().map(|(n, e)| format!("scene {n}: {e}")).collect();
        return Err(format!("No scene could be made: {}", why.join("; ")));
    }
    let display = a.name.trim();
    let display = if display.is_empty() { default_name(&r.outline) } else { display.to_string() };
    let root = studio.root();
    std::fs::create_dir_all(&root).map_err(|e| format!("Could not create {}: {e}", root.display()))?;
    let root = root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
    let dir = crate::studio::unique_dir(&root, &crate::studio::sanitize_name(&display));
    let name = if dir.file_name().and_then(|n| n.to_str()) == Some(crate::studio::sanitize_name(&display).as_str()) {
        display.clone()
    } else {
        dir.file_name().and_then(|n| n.to_str()).unwrap_or(&display).to_string()
    };
    let edited_by_hand = a.edits.iter().any(|e| e.dropped) || maps.iter().any(|m| m.by == "edited");
    let mut mapped_by = a.mapped_by.clone().unwrap_or_else(|| "rules".into());
    if edited_by_hand {
        mapped_by.push_str("; changed by hand in the review");
    }
    let report = Report {
        source: r.outline.source.clone(),
        part,
        parts: all.len(),
        scenes: o.scenes.iter().map(|s| s.n).collect(),
        built: made.built.clone(),
        mappings: maps.clone(),
        failed: made.failed.clone(),
        mapped_by,
        cleaning: json!(r.outline.cleaning),
    };
    // The rows table covers every scene of the reference, with the part each is in.
    let full_parts: Vec<std::ops::Range<usize>> = all
        .iter()
        .map(|range| {
            let ns: Vec<usize> = r.outline.scenes[range.clone()].iter().map(|s| s.n).collect();
            let idx: Vec<usize> = full.scenes.iter().enumerate().filter(|(_, s)| ns.contains(&s.n)).map(|(i, _)| i).collect();
            idx.first().copied().unwrap_or(0)..idx.last().map_or(0, |l| l + 1)
        })
        .collect();
    let csv = build::rows_csv(&full, &full_maps, &full_parts);
    let extra: Vec<(String, String)> = a.model_request.iter().map(|m| ("model-request.txt".to_string(), m.clone())).collect();
    remake::write_project(&dir, &name, &made, &r.library, &o, &report, &csv, &extra, false)?;
    if engine.is_some() {
        let file = dir.join("timeline.json");
        let raw = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
        let mut v: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        crate::prefs::stamp_engine(&mut v, engine);
        crate::studio::write_atomic(&file, (serde_json::to_string_pretty(&v).expect("serializes") + "\n").as_bytes())?;
    }
    let project = studio.touch_thumbnail(&dir)?;
    Ok(Created { project, scenes: made.built.len(), failed: made.failed })
}

// ---- Commands ----

fn get_review(app: &AppHandle, id: &str) -> Result<Arc<Review>, String> {
    app.state::<ImportState>().reviews.lock().unwrap_or_else(|e| e.into_inner()).get(id).cloned().ok_or_else(|| "Import the video again: this review is no longer here.".to_string())
}

/// The app's own text helper (built with it), when it has one.
pub fn bundled_ocr_helper(app: &AppHandle) -> Option<PathBuf> {
    let p = app.path().resource_dir().ok()?.join(BUNDLED_OCR_HELPER);
    p.is_file().then_some(p)
}

fn home_cache(app: &AppHandle) -> PathBuf {
    // The CLI's place (`~/Library/Caches/vimmer/ocr`), so a helper compiled by either is reused.
    match app.path().home_dir() {
        Ok(h) if cfg!(target_os = "macos") => h.join("Library/Caches/vimmer"),
        Ok(h) => h.join(".cache/vimmer"),
        Err(_) => std::env::temp_dir().join("vimmer"),
    }
}

fn analyse_env(app: &AppHandle) -> AnalyseEnv {
    let ffmpeg = crate::prefs::ffmpeg();
    let (whisper, whisper_missing) = match crate::prefs::whisper() {
        Ok(mut w) => {
            w.ffmpeg = ffmpeg.clone();
            (Some(w), None)
        }
        Err(e) => (None, Some(format!("speech recognition unavailable: {e}"))),
    };
    AnalyseEnv {
        ffmpeg,
        cache_root: crate::media::cache_root(&crate::assets::public_dir()),
        helper_cache: home_cache(app).join("ocr"),
        ocr_helper: bundled_ocr_helper(app),
        whisper,
        whisper_missing,
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Started {
    pub job: String,
    pub source: String,
    /// Analysed before: the review follows at once.
    pub cached: bool,
    pub duration_ms: u64,
    /// About how long the analysis takes (0 when cached).
    pub estimate_ms: u64,
}

/// What starting tells before the work: is it cached, how long, how long it will take.
pub fn look(video: &Path, cache_root: &Path, ffmpeg: &Path) -> Result<(bool, u64), String> {
    if !video.is_file() {
        return Err(format!("{} is not a file.", video.display()));
    }
    let key = vimmer_media::quick_fingerprint(video).map_err(|e| e.to_string())?;
    if let Some(doc) = read_cached(&breakdown_dir(cache_root, &key)) {
        if doc.text_recognition.available && (doc.speech.available || !doc.video.has_audio) {
            return Ok((true, doc.video.duration_ms));
        }
    }
    let info = vimmer_media::probe_video(ffmpeg, video).map_err(|e| format!("This is not a video Vimmer can read: {e}"))?;
    Ok((false, info.duration_ms))
}

/// Starts the analysis of `path` (free, local). Progress: `video-import-progress` events
/// ([`Progress`] with `job`); the result: one `video-import-analysed` event
/// `{job, ok, review?, error?, cancelled}`.
#[tauri::command]
pub async fn video_import_start(app: AppHandle, path: String) -> Result<Started, String> {
    let video = PathBuf::from(&path);
    let env = analyse_env(&app);
    let (cache_root, ffmpeg) = (env.cache_root.clone(), env.ffmpeg.clone());
    let v = video.clone();
    let (cached, duration_ms) = crate::studio::blocking(move || look(&v, &cache_root, &ffmpeg)).await?;
    let (job, flag) = {
        let state = app.state::<ImportState>();
        let mut jobs = state.jobs.lock().unwrap_or_else(|e| e.into_inner());
        if !jobs.is_empty() {
            return Err("A video is already being analysed; wait for it or cancel it.".into());
        }
        let id = format!("import-{}", SEQ.fetch_add(1, Ordering::Relaxed));
        let flag = Arc::new(AtomicBool::new(false));
        jobs.insert(id.clone(), flag.clone());
        (id, flag)
    };
    let source = video.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| path.clone());
    let started = Started { job: job.clone(), source, cached, duration_ms, estimate_ms: if cached { 0 } else { estimate_ms(duration_ms) } };
    // The frames shown in the review are in the public folder's media cache.
    let _ = app.asset_protocol_scope().allow_directory(&env.cache_root, true);
    std::thread::spawn(move || {
        let progress_app = app.clone();
        let progress_job = job.clone();
        let emit = move |p: Progress| {
            let mut v = serde_json::to_value(&p).expect("serializes");
            v["job"] = json!(progress_job);
            let _ = progress_app.emit(PROGRESS_EVENT, v);
        };
        let stop = flag.clone();
        let limits = Limits { timeout: None, cancelled: Arc::new(move || stop.load(Ordering::Relaxed)) };
        let result = analyse(&video, &env, &limits, &emit).and_then(|(doc, dir)| {
            emit(Progress { stage: "outline".into(), message: "Making the list of scenes".into(), done: None, total: None });
            let (library, _) = scene_template::list(&crate::scene_templates::library_dir());
            review(&job, &video, &dir, doc, library, cached)
        });
        let payload = match result {
            Ok(r) => {
                let view = review_view(&r);
                let _ = app.asset_protocol_scope().allow_directory(crate::scene_templates::library_dir(), true);
                app.state::<ImportState>().reviews.lock().unwrap_or_else(|e| e.into_inner()).insert(job.clone(), Arc::new(r));
                json!({"job": job, "ok": true, "review": view, "cancelled": false})
            }
            Err(e) => json!({"job": job, "ok": false, "error": e, "cancelled": e == CANCELLED}),
        };
        app.state::<ImportState>().jobs.lock().unwrap_or_else(|e| e.into_inner()).remove(&job);
        let _ = app.emit(ANALYSED_EVENT, payload);
    });
    Ok(started)
}

/// Stops the running analysis or model call. True when one was running.
#[tauri::command]
pub fn video_import_cancel(state: State<'_, ImportState>) -> bool {
    let jobs = state.jobs.lock().unwrap_or_else(|e| e.into_inner());
    for flag in jobs.values() {
        flag.store(true, Ordering::Relaxed);
    }
    let model = state.model.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(flag) = model.as_ref() {
        flag.store(true, Ordering::Relaxed);
    }
    !jobs.is_empty() || model.is_some()
}

#[tauri::command]
pub async fn video_import_remap(app: AppHandle, review: String, scenes: Vec<usize>, template: String) -> Result<Vec<MappingView>, String> {
    let r = get_review(&app, &review)?;
    crate::studio::blocking(move || remap(&r, &scenes, &template)).await
}

/// What a model mapping would send and cost. Sends nothing; the key is not read, only whether
/// one is set.
#[tauri::command]
pub async fn video_import_model_preview(app: AppHandle, review: String, edits: Vec<SceneEdit>, model: Option<String>) -> Result<ModelPreview, String> {
    let r = get_review(&app, &review)?;
    let model = model.unwrap_or_else(|| remake_ai::DEFAULT_MODEL.to_string());
    if !remake_ai::MODELS.contains(&model.as_str()) {
        return Err(format!("Unknown model {model}."));
    }
    crate::studio::blocking(move || model_preview(&r, &edits, &model, helper_key().is_some())).await
}

/// Sends the mapping request, only with `confirmed` (the confirm button) and only the text the
/// person saw. Runs until the reply is back, or `video_import_cancel` stops it.
#[tauri::command]
pub async fn video_import_model_map(app: AppHandle, args: ModelArgs) -> Result<ModelResult, String> {
    if !args.confirmed {
        return Err("Nothing was sent: the request must be confirmed first.".into());
    }
    let r = get_review(&app, &args.review)?;
    let cache = app.path().app_cache_dir().map_err(|e| format!("No cache folder: {e}"))?;
    let flag = Arc::new(AtomicBool::new(false));
    {
        let state = app.state::<ImportState>();
        let mut model = state.model.lock().unwrap_or_else(|e| e.into_inner());
        if model.is_some() {
            return Err("Claude is already mapping the scenes.".into());
        }
        *model = Some(flag.clone());
    }
    let result = tauri::async_runtime::spawn_blocking(move || {
        let key = helper_key();
        let helper = match (&key, crate::prefs::llm_helper()) {
            (Some(k), Ok(mut h)) => {
                crate::api_key::prepare_helper(k, &mut h);
                Some(h)
            }
            _ => None,
        };
        let stop = flag.clone();
        let limits = Limits { timeout: None, cancelled: Arc::new(move || stop.load(Ordering::Relaxed)) };
        let work = cache.join(format!("remake-map-{}", crate::render::unix_millis()));
        let mut out = run_model(&r, &args, helper.as_ref(), &work, &limits, key.is_some(), key.as_ref().and_then(|k| k.secret()));
        if out.error_kind.as_deref() == Some("auth") {
            if let Some(e) = &out.error {
                out.error = Some(crate::api_key::with_key_note(e, &crate::api_key::endpoint_report()));
            }
        }
        out
    })
    .await
    .map_err(|e| format!("The task stopped: {e}"));
    *app.state::<ImportState>().model.lock().unwrap_or_else(|e| e.into_inner()) = None;
    result
}

/// Makes the project and forgets the review.
#[tauri::command]
pub async fn video_import_create(app: AppHandle, args: CreateArgs) -> Result<Created, String> {
    let r = get_review(&app, &args.review)?;
    let studio = crate::studio::studio(&app)?;
    let engine = crate::prefs::new_project_engine();
    let made = crate::studio::blocking(move || create(&studio, &r, &args, engine.as_deref())).await?;
    crate::studio::allow_root(&app);
    Ok(made)
}

/// Forgets a review (the dialog closed).
#[tauri::command]
pub fn video_import_close(state: State<'_, ImportState>, review: String) {
    state.reviews.lock().unwrap_or_else(|e| e.into_inner()).remove(&review);
}

#[cfg(test)]
#[path = "video_import_tests.rs"]
mod tests;
