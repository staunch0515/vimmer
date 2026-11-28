//! Rule-based quality check of a timeline, before or after rendering.
//!
//! Nothing here calls an AI model or the network. The checks are heuristics derived from the
//! renderer source (`remotion-renderer/src/components/*.tsx`, see [`layout`]) and from common
//! subtitle guidelines; each module documents its thresholds and error margin.
//!
//! Every finding names a severity, the scene or cue it is about, the time, what is wrong and a
//! suggested fix. Where the fix is mechanical, [`Suggestion::path`] is a JSON pointer into the
//! timeline and [`Suggestion::value`] the value to write there, so a tool can apply it.

pub mod assets;
pub mod avatar;
pub mod audio;
pub mod brand;
pub mod fonts;
pub mod layers;
pub mod layout;
pub mod logo;
pub mod media;
pub mod motion;
pub mod music;
pub mod pages;
pub mod rendered;
pub mod report;
mod memo;
mod resolved;
mod sfnt;
pub mod sfx;
pub mod text;
pub mod textbox;
pub mod timing;
pub mod video;
pub mod voiceover;

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;
use vimmer_dsl::VideoTimeline;

/// Version tag of the JSON report. Bumped only on incompatible changes.
pub const SCHEMA: &str = "vimmer-check/1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Info,
    Warning,
    Error,
}

impl Severity {
    pub fn label(self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Warning => "warning",
            Severity::Error => "error",
        }
    }
}

/// What to change. `path` is a JSON pointer (RFC 6901) into the timeline, e.g.
/// `/scenes/2/duration_ms`; `value` is the new value, or absent when the change needs a person
/// (for example rewriting text). `/subtitles/3` with an array value means "replace this cue
/// with these cues".
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Suggestion {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
}

impl Suggestion {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            path: None,
            value: None,
        }
    }

    pub fn set(text: impl Into<String>, path: impl Into<String>, value: Value) -> Self {
        Self {
            text: text.into(),
            path: Some(path.into()),
            value: Some(value),
        }
    }

    /// A field to change, without a value that could be computed.
    pub fn field(text: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            path: Some(path.into()),
            value: None,
        }
    }
}

/// One problem found.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Finding {
    pub severity: Severity,
    /// Stable machine-readable id of the check, e.g. `text.overflow`.
    pub code: &'static str,
    /// Scene the finding is about, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene_id: Option<String>,
    /// Index into `subtitles`, if the finding is about a cue.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cue_index: Option<usize>,
    /// Where on the timeline, in milliseconds from the video start.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_ms: Option<u64>,
    pub message: String,
    pub suggestion: Suggestion,
}

/// Findings for `asset:` references that name no file (`vimmer_dsl::media_ref::RefError`):
/// errors at their scene, code `asset.id`.
pub fn asset_id_findings(errors: &[vimmer_dsl::media_ref::RefError]) -> Vec<Finding> {
    let mut out: Vec<Finding> = Vec::new();
    for e in errors {
        let message = e.to_string();
        if out.iter().any(|f| f.message == message) {
            continue;
        }
        let mut f = Finding::new(
            Severity::Error,
            "asset.id",
            message,
            Suggestion::text("Open the timeline in its project, or name the file by its path."),
        );
        if let Some(scene) = &e.site.scene {
            f = f.scene(scene);
        }
        out.push(f);
    }
    out
}

impl Finding {
    pub fn new(
        severity: Severity,
        code: &'static str,
        message: impl Into<String>,
        suggestion: Suggestion,
    ) -> Self {
        Self {
            severity,
            code,
            scene_id: None,
            cue_index: None,
            time_ms: None,
            message: message.into(),
            suggestion,
        }
    }

    pub fn scene(mut self, id: &str) -> Self {
        self.scene_id = Some(id.to_string());
        self
    }

    pub fn cue(mut self, index: usize) -> Self {
        self.cue_index = Some(index);
        self
    }

    pub fn at(mut self, ms: u64) -> Self {
        self.time_ms = Some(ms);
        self
    }
}

/// What to check and where the files are.
#[derive(Debug, Clone)]
pub struct CheckOptions {
    /// Renderer public dir that image and audio sources are relative to. `None`: asset checks
    /// report that they could not run.
    pub public_dir: Option<PathBuf>,
    /// A rendered MP4 of this timeline to check as well.
    pub rendered: Option<PathBuf>,
    pub ffmpeg: PathBuf,
    /// Narration engine the render will use, for the length estimate (the CLI: `--tts`, else
    /// `$VIMMER_TTS`, else Kokoro). Scenes that name a `say` voice are estimated as `say`.
    pub tts: vimmer_media::TtsEngine,
    /// The time the render will use, resolved by the caller (`vimmer_scheduler::
    /// resolve_without_render` on the same timeline, `Fast`, or `Strict` for `vimmer check
    /// --synth`). When given, the narration, text page, frozen clip, rendered length and beat
    /// checks read scene lengths, page windows, clip fits and cuts from it instead of estimating
    /// them, and the issues of the resolution that no check covers are reported too (see
    /// `resolved.rs`). `None` (`vimmer check` without a public dir, where nothing can be measured,
    /// or a resolution that failed): those checks estimate from the saved timeline. A resolution
    /// of a different timeline (other scenes) is ignored.
    pub resolved: Option<vimmer_dsl::resolve::ResolvedTimeline>,
}

impl Default for CheckOptions {
    fn default() -> Self {
        Self {
            public_dir: None,
            rendered: None,
            ffmpeg: PathBuf::from("ffmpeg"),
            tts: vimmer_media::TtsEngine::Kokoro,
            resolved: None,
        }
    }
}

/// The result of a check.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub schema: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeline: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rendered: Option<String>,
    pub summary: Summary,
    pub findings: Vec<Finding>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Summary {
    pub errors: usize,
    pub warnings: usize,
    pub infos: usize,
}

impl Report {
    pub fn new(
        mut findings: Vec<Finding>,
        timeline: Option<&Path>,
        rendered: Option<&Path>,
    ) -> Self {
        // Timeline order, then most severe first; findings without a time come first.
        findings.sort_by(|a, b| {
            a.time_ms
                .cmp(&b.time_ms)
                .then(b.severity.cmp(&a.severity))
                .then(a.code.cmp(b.code))
        });
        let mut summary = Summary::default();
        for f in &findings {
            match f.severity {
                Severity::Error => summary.errors += 1,
                Severity::Warning => summary.warnings += 1,
                Severity::Info => summary.infos += 1,
            }
        }
        Self {
            schema: SCHEMA,
            timeline: timeline.map(|p| p.display().to_string()),
            rendered: rendered.map(|p| p.display().to_string()),
            summary,
            findings,
        }
    }

    /// 0 without errors, 1 with errors (or, when `strict`, with warnings).
    pub fn exit_code(&self, strict: bool) -> u8 {
        if self.summary.errors > 0 || (strict && self.summary.warnings > 0) {
            1
        } else {
            0
        }
    }
}

/// Writes each `(staged, original)` path of `renamed` back as the original in the findings'
/// messages and suggestions, for a timeline whose project files were staged before the check
/// (see `vimmer_scheduler::localize::stage_project_for_check`).
pub fn restore_paths(findings: &mut [Finding], renamed: &[(String, String)]) {
    fn fix(text: &mut String, renamed: &[(String, String)]) {
        for (staged, original) in renamed {
            if text.contains(staged.as_str()) {
                *text = text.replace(staged.as_str(), original);
            }
        }
    }
    fn fix_value(value: &mut Value, renamed: &[(String, String)]) {
        match value {
            Value::String(s) => fix(s, renamed),
            Value::Array(items) => items.iter_mut().for_each(|v| fix_value(v, renamed)),
            Value::Object(map) => map.values_mut().for_each(|v| fix_value(v, renamed)),
            _ => {}
        }
    }
    if renamed.is_empty() {
        return;
    }
    for f in findings {
        fix(&mut f.message, renamed);
        fix(&mut f.suggestion.text, renamed);
        if let Some(value) = &mut f.suggestion.value {
            fix_value(value, renamed);
        }
    }
}

/// The timeline as it will render: components derived and template scenes expanded into layers. Unchanged when a
/// template's params are wrong (the check then reports that).
pub fn expanded(timeline: &VideoTimeline) -> VideoTimeline {
    let mut t = timeline.clone();
    match vimmer_dsl::expand(&mut t) {
        Ok(()) => t,
        Err(_) => timeline.clone(),
    }
}

/// Runs every check on `timeline`. Template scenes are checked as they will render (expanded);
/// findings about template layers point at the template's params.
pub fn check_timeline(timeline: &VideoTimeline, opts: &CheckOptions) -> Vec<Finding> {
    // A music pick is checked as the file it resolves to.
    let (resolved, music_findings) = music::resolve(timeline, opts.public_dir.as_deref());
    let mut findings = check_resolved(&resolved, opts);
    findings.extend(music_findings);
    findings
}

fn check_resolved(timeline: &VideoTimeline, opts: &CheckOptions) -> Vec<Finding> {
    let templates: Vec<_> = timeline.scenes.iter().map(|s| s.template.clone()).collect();
    let mut expanded = timeline.clone();
    if vimmer_dsl::expand(&mut expanded).is_err() {
        // The template errors come from validation; nothing else can be checked meaningfully.
        let mut findings = timing::validation(timeline);
        findings.extend(brand::check(timeline, opts.public_dir.as_deref()));
        return findings;
    }
    let findings = check_expanded(&expanded, opts);
    brand::template_findings(findings, &expanded, &templates)
}

fn check_expanded(timeline: &VideoTimeline, opts: &CheckOptions) -> Vec<Finding> {
    // Each file is probed and measured once in this run, however many scenes use it.
    let _memo = memo::scope();
    let mut findings = Vec::new();
    let resolved = resolved::aligned(timeline, opts.resolved.as_ref());
    let fonts = fonts::Fonts::load(timeline.brand.as_ref(), opts.public_dir.as_deref());
    findings.extend(timing::validation(timeline));
    findings.extend(text::check_resolved(timeline, &fonts, resolved));
    findings.extend(layout::check_with(timeline, &fonts));
    findings.extend(layers::check_with(timeline, &fonts));
    findings.extend(motion::check(timeline));
    findings.extend(video::check_cost(timeline));
    findings.extend(timing::check(timeline));
    match resolved {
        Some(r) => {
            findings.extend(timing::narration_resolved(timeline, r, opts.tts));
            findings.extend(resolved::import_issues(timeline, r));
        }
        None => findings.extend(timing::narration(timeline, opts.tts)),
    }
    findings.extend(brand::contrast(timeline));
    findings.extend(brand::check(timeline, opts.public_dir.as_deref()));
    findings.extend(logo::overlap(timeline, opts.public_dir.as_deref(), &fonts));
    findings.extend(avatar::check(
        timeline,
        opts.public_dir.as_deref(),
        &fonts,
        &|| vimmer_media::avatar_capability(None),
    ));
    match &opts.public_dir {
        Some(dir) => {
            findings.extend(media::check(timeline, dir, &opts.ffmpeg, &fonts));
            findings.extend(assets::check(timeline, dir));
            findings.extend(layers::check_assets(timeline, dir));
            findings.extend(audio::check_sources(timeline, dir, &opts.ffmpeg));
            findings.extend(voiceover::check(timeline, dir, &opts.ffmpeg));
            findings.extend(video::check_resolved(timeline, dir, &opts.ffmpeg, resolved));
            findings.extend(sfx::check(timeline, dir, &opts.ffmpeg));
            findings.extend(sfx::check_beats_resolved(timeline, dir, &opts.ffmpeg, resolved));
        }
        None => findings.push(Finding::new(
            Severity::Warning,
            "assets.public_dir_missing",
            "the renderer's public directory was not found, so images and audio files were not checked",
            Suggestion::text("pass --public-dir remotion-renderer/public (or run from the repository root)"),
        )),
    }
    if let Some(mp4) = &opts.rendered {
        findings.extend(rendered::check_resolved(timeline, mp4, &opts.ffmpeg, resolved));
    }
    findings
}

/// JSON pointer to a scene field.
pub(crate) fn scene_path(index: usize, field: &str) -> String {
    format!("/scenes/{index}/{field}")
}

/// JSON pointer to a cue field.
pub(crate) fn cue_path(index: usize, field: &str) -> String {
    if field.is_empty() {
        format!("/subtitles/{index}")
    } else {
        format!("/subtitles/{index}/{field}")
    }
}

/// Start of each scene in milliseconds.
pub(crate) fn scene_starts_ms(timeline: &VideoTimeline) -> Vec<u64> {
    let mut acc = 0;
    timeline
        .scenes
        .iter()
        .map(|s| {
            let start = acc;
            acc += s.duration_ms;
            start
        })
        .collect()
}

pub(crate) fn is_url(s: &str) -> bool {
    s.starts_with("http://") || s.starts_with("https://")
}

pub(crate) fn secs(ms: u64) -> String {
    format!("{:.2} s", ms as f64 / 1000.0)
}

#[cfg(test)]
mod restore_tests {
    use super::*;

    #[test]
    fn staged_paths_are_named_as_the_timeline_wrote_them() {
        let staged = "generated/project/00ff-10/logo.png".to_string();
        let renamed = vec![(staged.clone(), "assets/logo.png".to_string())];
        let mut findings = vec![
            Finding::new(
                Severity::Warning,
                "brand.logo",
                format!("logo `{staged}` is small"),
                Suggestion::set(format!("use a larger `{staged}`"), "/brand/logo/src", Value::from(vec![staged.clone()])),
            ),
            Finding::new(Severity::Info, "other", "nothing to do with it", Suggestion::text("generated/project/x")),
        ];
        let untouched = findings[1].clone();
        restore_paths(&mut findings, &renamed);
        assert_eq!(findings[0].message, "logo `assets/logo.png` is small");
        assert_eq!(findings[0].suggestion.text, "use a larger `assets/logo.png`");
        assert_eq!(findings[0].suggestion.value, Some(Value::from(vec!["assets/logo.png"])));
        assert_eq!(findings[1], untouched);
    }
}
