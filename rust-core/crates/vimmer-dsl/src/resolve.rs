//! Time is resolved once: `resolve(timeline, measurements)` turns a saved timeline plus the
//! facts measured about its media into the timeline that is previewed and rendered, with every
//! scene length final and the problems of that result. See `docs/P1-时间解析设计.md` (B.1, B.3).
//!
//! This module is pure: no IO, no clock, no randomness. Everything it needs to know about files
//! (speech lengths, audio and clip lengths, beats, recognized words) arrives in [`Measurements`],
//! which the caller gathers (`vimmer-scheduler`'s `measure`). Maps are `BTreeMap` and scenes keep
//! timeline order, so the same input always gives the same output, byte for byte.
//!
//! The stages, in their fixed order (B.1 "resolve 内部顺序"):
//!
//! 1. template default lengths (`duration_ms == 0` on a template scene → the template's default);
//! 2. policy lengths (B.3). Only the `auto` policy exists so far: a scene that will be narrated
//!    becomes `max(duration_ms, speech + SPEECH_TAIL_MS)` and gets the narration file as its
//!    audio, every other scene keeps `duration_ms`;
//! 3. template expansion into layers, at the length `auto` uses (the saved one, as today);
//! 4. validation of the result, including the total-length cap;
//! 5. beat sync, 6. derived subtitles, 7. text page timing, 8. clip planning — **not yet**
//!    (step 2 / step 11 of the plan); see the `EXTENSION POINT` comments in [`resolve`].
//!
//! Parity: for timelines without the (future) `duration_mode` field, stages 1–4 give the same
//! lengths, millisecond for millisecond, as today's render path (`vimmer-scheduler`:
//! `run.rs` expands templates and validates, then `narrate.rs::narrate_scenes` stretches).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::model::{AudioMapping, Scene, VideoTimeline, MAX_DURATION_MS, MAX_FRAMES};
use crate::template::{expand_templates, template_info};
use crate::validation::{validate, ValidationError};

/// Pause after speech before a scene may end, so a sentence is not clipped. Same value as
/// `vimmer-scheduler/src/narrate.rs` `TAIL_MS` (and the copies listed in the design, A.2).
pub const SPEECH_TAIL_MS: u64 = 300;

// ---------------------------------------------------------------------------------------------
// Input
// ---------------------------------------------------------------------------------------------

/// Everything `resolve` needs to know about the media of a timeline, gathered by the caller.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Measurements {
    /// Narration of each scene that will be synthesized, by scene id.
    #[serde(default)]
    pub speech: BTreeMap<String, Measure>,
    /// Lengths of audio files (scene audio, voiceover clips, music), by the path in the timeline.
    /// Not read yet (step 2: beat-sync floors, `speech` policy with own audio).
    #[serde(default)]
    pub audio_ms: BTreeMap<String, u64>,
    /// Video files, by path. Not read yet (step 2: clip planning; step 9: `clip` policy).
    #[serde(default)]
    pub clips: BTreeMap<String, ClipFacts>,
    /// Beats of the music when beat sync is on. Not read yet (step 2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beats: Option<Beats>,
    /// Recognized words (relative to the audio's start), by speech-source key. Not read yet
    /// (step 2: page timing; step 11: derived subtitles).
    #[serde(default)]
    pub words: BTreeMap<String, Vec<Word>>,
}

/// One measured (or estimated) length.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Measure {
    pub ms: u64,
    /// `true`: an estimate (nothing synthesized yet); the real length may differ.
    pub estimated: bool,
    /// Digest of what decides this value (narration: engine + voice + text), to tell whether the
    /// resolution a user saw and the one a render makes come from the same input.
    pub key: String,
    /// The synthesized file, relative to the public dir (`generated/tts/…`), when there is one.
    /// A measured narration becomes the scene's `audio` with it; an estimate has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// What is known about a video file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipFacts {
    pub duration_ms: u64,
    pub has_audio: bool,
}

/// The music's beats, as detected (or computed from a hand-written grid).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Beats {
    /// Beat times in milliseconds from the start of the file.
    pub beats_ms: Vec<f64>,
    /// Index into `beats_ms` of the first beat that starts a bar.
    pub downbeat: usize,
    /// Length of the music file in milliseconds.
    pub file_ms: f64,
    /// 0..1.
    pub confidence: f64,
}

/// A recognized word, in milliseconds from the start of its audio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Word {
    pub text: String,
    pub start_ms: u64,
    pub end_ms: u64,
}

// ---------------------------------------------------------------------------------------------
// Output
// ---------------------------------------------------------------------------------------------

/// A timeline with its time resolved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedTimeline {
    /// The timeline to preview and render: templates expanded, scene lengths final, narration
    /// attached as scene audio where it was measured. (Step 2 adds snapped cuts and
    /// `text_pages`; step 11 derived subtitles.)
    pub timeline: VideoTimeline,
    /// One record per scene, in timeline order.
    pub scenes: Vec<ResolvedScene>,
    pub total_frames: u32,
    /// Any scene length rests on an estimate or a missing measurement.
    pub estimated: bool,
    pub issues: Vec<Issue>,
    /// Digest of every scene's frames and the keys of the measurements used: equal fingerprints
    /// mean the same resolved time.
    pub fingerprint: String,
}

impl ResolvedTimeline {
    /// `true` when an error-level issue means this timeline cannot be rendered.
    pub fn has_errors(&self) -> bool {
        self.issues.iter().any(|i| i.severity == Severity::Error)
    }
}

/// How one scene's length was decided.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedScene {
    pub id: String,
    /// `duration_ms` as saved in the file (0 for a template scene that takes the default).
    pub stored_ms: u64,
    /// The length the policy starts from: `stored_ms`, or the template default when that is 0.
    pub base_ms: u64,
    /// The resolved length.
    pub ms: u64,
    pub frames: u32,
    pub start_frame: u32,
    /// The policy in effect (`auto` already decided: `speech` or `fixed`).
    pub mode: DurationMode,
    /// What the policy measured, when it measured something.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver: Option<Driver>,
    /// The length rests on an estimate or on a missing measurement: it may change once the
    /// narration is synthesized. `false` when it comes from the file or from a measurement.
    pub estimated: bool,
    /// EXTENSION POINT (step 2, beat sync): the cut before and after snapping.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapped: Option<Snap>,
    /// EXTENSION POINT (step 2, clip planning): how the background clip fills the scene.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<ClipFit>,
    /// EXTENSION POINT (step 2, text pages): page times rest on estimates. `false` until then.
    #[serde(default)]
    pub pages_estimated: bool,
}

/// A scene length policy (B.3). `auto` (the default, no field in the file) resolves to `speech`
/// or `fixed`; `clip` is only reached through an explicit choice (step 9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DurationMode {
    Fixed,
    Speech,
    Clip,
}

/// The quantity a policy stretches a scene to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Driver {
    pub kind: DriverKind,
    /// The length the scene must reach for it: for speech, the speech length + `SPEECH_TAIL_MS`.
    pub ms: u64,
    pub estimated: bool,
    /// The measurement's [`Measure::key`].
    pub key: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DriverKind {
    Speech,
    Clip,
}

/// PROVISIONAL (step 2 owns its final shape): a cut moved onto a beat.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snap {
    pub before_frames: u32,
    pub after_frames: u32,
    pub beat_ms: f64,
}

/// PROVISIONAL (step 2 owns its final shape): how a background clip fills its scene.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipFit {
    pub play_frames: u32,
    /// Frames held (freeze) or repeated (loop) after the clip's own length.
    pub hold_frames: u32,
    pub speed: f32,
}

/// A problem of the resolved timeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    /// Stable machine code: `validation.<variant>` for the model's checks (`validation.too_long`,
    /// `validation.zero_duration` …), else a resolve code (`speech.missing`, `scene.extended`).
    pub code: String,
    pub severity: Severity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<String>,
    /// The problem rests on an estimate: it may go away (or appear) once measured.
    pub estimated: bool,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Error,
    Warning,
    Info,
}

// ---------------------------------------------------------------------------------------------
// Rules
// ---------------------------------------------------------------------------------------------

/// Whether a render synthesizes narration for this scene: narration on, no audio of its own,
/// something to say. The same test as `vimmer-scheduler/src/narrate.rs::collect_jobs`.
pub fn will_be_narrated(scene: &Scene) -> bool {
    scene.narration.is_some() && scene.audio.is_none() && scene.spoken_text().is_some()
}

/// The `auto` length of a narrated scene: `max(base, speech + tail)`
/// (`vimmer-scheduler/src/narrate.rs` `narrate_scenes`, `needed = duration + TAIL_MS`).
pub fn speech_length_ms(base_ms: u64, speech_ms: u64) -> u64 {
    base_ms.max(speech_ms.saturating_add(SPEECH_TAIL_MS))
}

/// The policy a scene asks for. Step 9 adds `duration_mode` to the model and reads it here;
/// this is the only place that has to learn about the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Policy {
    /// No `duration_mode` in the file: today's behaviour.
    Auto,
    // Step 9: Explicit(DurationMode)
}

fn policy_of(_scene: &Scene) -> Policy {
    Policy::Auto
}

/// The outcome of stage 2 for one scene.
struct PolicyLength {
    ms: u64,
    mode: DurationMode,
    driver: Option<Driver>,
    estimated: bool,
    /// The narration file to attach as the scene's audio.
    audio: Option<String>,
}

/// Stage 2 for one scene.
fn policy_length(
    scene: &Scene,
    base_ms: u64,
    m: &Measurements,
    issues: &mut Vec<Issue>,
) -> PolicyLength {
    match policy_of(scene) {
        Policy::Auto => auto_length(scene, base_ms, m, issues),
    }
}

/// `auto`: a narrated scene follows its speech (only the synthesized narration counts), every
/// other scene keeps its length.
fn auto_length(
    scene: &Scene,
    base_ms: u64,
    m: &Measurements,
    issues: &mut Vec<Issue>,
) -> PolicyLength {
    let fixed = PolicyLength {
        ms: base_ms,
        mode: DurationMode::Fixed,
        driver: None,
        estimated: false,
        audio: None,
    };
    if !will_be_narrated(scene) {
        return fixed;
    }
    let Some(measure) = m.speech.get(&scene.id) else {
        issues.push(Issue {
            code: "speech.missing".into(),
            severity: Severity::Warning,
            scene: Some(scene.id.clone()),
            estimated: true,
            message: format!(
                "scene `{}`: its narration has not been measured, so it keeps {base_ms} ms for now",
                scene.id
            ),
        });
        return PolicyLength {
            mode: DurationMode::Speech,
            estimated: true,
            ..fixed
        };
    };
    let needed = measure.ms.saturating_add(SPEECH_TAIL_MS);
    let ms = speech_length_ms(base_ms, measure.ms);
    if needed > base_ms {
        // Today's warning, word for word (`narrate.rs`), so the CLI can keep printing it.
        issues.push(Issue {
            code: "scene.extended".into(),
            severity: Severity::Info,
            scene: Some(scene.id.clone()),
            estimated: measure.estimated,
            message: format!(
                "scene `{}` was extended from {base_ms} ms to {needed} ms to fit its narration",
                scene.id
            ),
        });
    }
    PolicyLength {
        ms,
        mode: DurationMode::Speech,
        driver: Some(Driver {
            kind: DriverKind::Speech,
            ms: needed,
            estimated: measure.estimated,
            key: measure.key.clone(),
        }),
        estimated: measure.estimated,
        audio: measure.source.clone().filter(|_| !measure.estimated),
    }
}

// ---------------------------------------------------------------------------------------------
// resolve
// ---------------------------------------------------------------------------------------------

/// Resolves the time of `timeline` with what `measurements` says about its media. Never fails:
/// what would stop a render is an error-level [`Issue`] (see [`ResolvedTimeline::has_errors`]).
pub fn resolve(timeline: &VideoTimeline, measurements: &Measurements) -> ResolvedTimeline {
    let mut tl = timeline.clone();
    let mut issues = Vec::new();
    let stored: Vec<u64> = tl.scenes.iter().map(|s| s.duration_ms).collect();

    // Stage 1: template default lengths.
    apply_template_defaults(&mut tl);
    let base: Vec<u64> = tl.scenes.iter().map(|s| s.duration_ms).collect();

    // Stage 2: policy lengths. Decided on the scene as written (before expansion), which is what
    // today's render sees too: expansion adds layers only.
    let lengths: Vec<PolicyLength> = tl
        .scenes
        .iter()
        .zip(&base)
        .map(|(scene, &b)| policy_length(scene, b, measurements, &mut issues))
        .collect();

    // Stage 3: templates become layers, at the length the policy expands with. `auto` uses the
    // base length (today's order: `run.rs` expands before `narrate_scenes` stretches).
    // Step 9: explicit policies expand at their policy length (B.3 "模板默认时长").
    if let Err(errors) = expand_templates(&mut tl) {
        for e in errors {
            issues.push(validation_issue(&ValidationError::BadTemplate {
                scene: e.scene,
                message: e.message,
            }));
        }
    }

    // Under `auto`, the checks against the saved length stay (B.3 validation rule 5): today's
    // render validates the expanded timeline before it stretches, and fails there.
    let before_policy = tl.clone();

    for (scene, len) in tl.scenes.iter_mut().zip(&lengths) {
        scene.duration_ms = len.ms;
        if let Some(source) = &len.audio {
            scene.audio = Some(AudioMapping {
                source: source.clone(),
                offset_ms: 0,
            });
        }
    }

    // EXTENSION POINT (step 2): beat sync — `snap_cuts` with floors from `measurements`
    // (`beats`, `audio_ms`, `clips`); fill `ResolvedScene::snapped`; shift user subtitles.
    // EXTENSION POINT (step 11): derived subtitles from `measurements.words`.
    // EXTENSION POINT (step 2): text page timing (`timed_pages` clocks); `pages_estimated`.
    // EXTENSION POINT (step 2): clip planning (`plan_clip`'s pure part); `ResolvedScene::clip`.
    // Validation below then covers their results too (B.1 puts it before them; moving it after
    // them is step 2's call once they can produce invalid input).

    // Stage 4: validation, and the length cap with its estimate rule.
    let mut seen = std::collections::BTreeSet::new();
    for checked in [&before_policy, &tl] {
        if let Err(errors) = validate(checked) {
            for e in errors {
                if matches!(
                    e,
                    ValidationError::TooLong(_) | ValidationError::TooManyFrames(_)
                ) {
                    continue;
                }
                let issue = validation_issue(&e);
                if seen.insert((
                    issue.code.clone(),
                    issue.scene.clone(),
                    issue.message.clone(),
                )) {
                    issues.push(issue);
                }
            }
        }
    }
    issues.extend(cap_issues(&tl, &base, &lengths));

    // Per-scene records.
    let fps = tl.fps;
    let mut start_frame = 0u32;
    let mut scenes = Vec::with_capacity(tl.scenes.len());
    for (i, (scene, len)) in tl.scenes.iter().zip(lengths).enumerate() {
        let frames = scene.duration_frames(fps);
        scenes.push(ResolvedScene {
            id: scene.id.clone(),
            stored_ms: stored[i],
            base_ms: base[i],
            ms: scene.duration_ms,
            frames,
            start_frame,
            mode: len.mode,
            driver: len.driver,
            estimated: len.estimated,
            snapped: None,
            clip: None,
            pages_estimated: false,
        });
        start_frame = start_frame.saturating_add(frames);
    }

    ResolvedTimeline {
        total_frames: tl.total_frames(),
        estimated: scenes.iter().any(|s| s.estimated),
        fingerprint: fingerprint(&scenes),
        scenes,
        issues,
        timeline: tl,
    }
}

/// Stage 1: a template scene saved with `duration_ms == 0` takes the template's default, as
/// `template::expand_scene` does. Unknown templates are left at 0 (expansion reports them).
fn apply_template_defaults(tl: &mut VideoTimeline) {
    for scene in &mut tl.scenes {
        if scene.duration_ms != 0 {
            continue;
        }
        if let Some(info) = scene.template.as_ref().and_then(|t| template_info(&t.name)) {
            scene.duration_ms = info.default_ms;
        }
    }
}

/// The 200-second cap (and its frame form) on the resolved length (B.3 "200 秒上限"). An error
/// when the length is over the cap even with every estimated stretch left out (it rests on the
/// file and on measurements only); a warning when only the estimates take it over.
fn cap_issues(tl: &VideoTimeline, base: &[u64], lengths: &[PolicyLength]) -> Vec<Issue> {
    let fps = tl.fps;
    let frames_of = |ms: u64| ((ms * u64::from(fps) + 500) / 1000) as u32;
    let certain_ms: Vec<u64> = lengths
        .iter()
        .zip(base)
        .map(|(len, &b)| if len.estimated { b } else { len.ms })
        .collect();
    let total_ms = tl.total_duration_ms();
    let total_frames = tl.total_frames();
    let certain_total_ms: u64 = certain_ms.iter().sum();
    let certain_frames: u32 = certain_ms.iter().map(|&ms| frames_of(ms)).sum();

    let mut out = Vec::new();
    let mut push = |error: ValidationError, certain: bool| {
        let mut issue = validation_issue(&error);
        if !certain {
            issue.severity = Severity::Warning;
            issue.estimated = true;
            issue.message = format!(
                "{} (estimated: the narration is not synthesized yet)",
                issue.message
            );
        }
        out.push(issue);
    };
    if total_ms > MAX_DURATION_MS {
        push(
            ValidationError::TooLong(total_ms),
            certain_total_ms > MAX_DURATION_MS,
        );
    }
    if total_frames > MAX_FRAMES {
        push(
            ValidationError::TooManyFrames(total_frames),
            certain_frames > MAX_FRAMES,
        );
    }
    out
}

/// A model check as an issue: always an error (today's render stops on it).
fn validation_issue(e: &ValidationError) -> Issue {
    Issue {
        code: format!("validation.{}", variant_code(e)),
        severity: Severity::Error,
        scene: error_scene(e),
        estimated: false,
        message: e.to_string(),
    }
}

/// The variant name in snake case (`TooLong` → `too_long`).
fn variant_code(e: &ValidationError) -> String {
    let debug = format!("{e:?}");
    let name: String = debug
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect();
    let mut out = String::with_capacity(name.len() + 4);
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// The scene a model check is about, when it is about one.
fn error_scene(e: &ValidationError) -> Option<String> {
    use ValidationError as V;
    match e {
        V::DuplicateSceneId(s)
        | V::ZeroDuration(s)
        | V::EmptyScene(s)
        | V::EmptyAudioSource(s)
        | V::NothingToSpeak(s)
        | V::TransitionOnFirstScene(s)
        | V::ZeroTransition(s)
        | V::ImageAndVideo(s) => Some(s.clone()),
        V::TransitionTooLong { scene, .. }
        | V::KeyframeOutOfScene { scene, .. }
        | V::KeyframesNotSorted { scene, .. }
        | V::DuplicateKeyframe { scene, .. }
        | V::BadKeyframeScale { scene, .. }
        | V::BadKeyframeOpacity { scene, .. }
        | V::NonFiniteKeyframe { scene, .. }
        | V::TooManyLayers { scene, .. }
        | V::BadSceneVideo { scene, .. }
        | V::TooManyVideoLayers { scene, .. }
        | V::DuplicateLayerId { scene, .. }
        | V::BadLayer { scene, .. }
        | V::BadTemplate { scene, .. }
        | V::BadTextStyle { scene, .. }
        | V::BadSceneLook { scene, .. }
        | V::BadSfx { scene, .. }
        | V::TooManySfx { scene, .. }
        | V::BadSceneAvatar { scene, .. } => Some(scene.clone()),
        _ => None,
    }
}

/// 64-bit FNV-1a over every scene's id and frames and the key of what drove it, as hex.
fn fingerprint(scenes: &[ResolvedScene]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |s: &str| {
        for b in s.bytes().chain(std::iter::once(0)) {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    for s in scenes {
        feed(&s.id);
        feed(&s.frames.to_string());
        match &s.driver {
            Some(d) => feed(&format!("{}:{}", d.key, u8::from(d.estimated))),
            None => feed(if s.estimated { "?" } else { "-" }),
        }
    }
    format!("{h:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn timeline(scenes: serde_json::Value) -> VideoTimeline {
        serde_json::from_value(json!({
            "fps": 30,
            "resolution": { "width": 1920, "height": 1080 },
            "scenes": scenes,
        }))
        .unwrap()
    }

    fn speech(entries: &[(&str, u64, bool)]) -> Measurements {
        let mut m = Measurements::default();
        for &(id, ms, estimated) in entries {
            m.speech.insert(
                id.into(),
                Measure {
                    ms,
                    estimated,
                    key: format!("k-{id}"),
                    source: (!estimated).then(|| format!("generated/tts/{id}.wav")),
                },
            );
        }
        m
    }

    /// The `auto` rule, case by case: (scene JSON, speech ms or none, estimated, expected ms,
    /// expected mode).
    #[test]
    fn auto_rule_table() {
        let narrated = |ms: u64| json!({"id": "s", "duration_ms": ms, "text": "Hello there", "narration": {"voice": null}});
        type Case = (
            &'static str,
            serde_json::Value,
            Option<u64>,
            bool,
            u64,
            DurationMode,
        );
        let cases: Vec<Case> = vec![
            (
                "speech longer than scene",
                narrated(3000),
                Some(4000),
                false,
                4300,
                DurationMode::Speech,
            ),
            (
                "speech + tail exactly the scene",
                narrated(3000),
                Some(2700),
                false,
                3000,
                DurationMode::Speech,
            ),
            (
                "speech + tail one over",
                narrated(3000),
                Some(2701),
                false,
                3001,
                DurationMode::Speech,
            ),
            (
                "speech shorter keeps the scene",
                narrated(3000),
                Some(1000),
                false,
                3000,
                DurationMode::Speech,
            ),
            (
                "estimated speech stretches too",
                narrated(3000),
                Some(5000),
                true,
                5300,
                DurationMode::Speech,
            ),
            (
                "not measured keeps the scene",
                narrated(3000),
                None,
                true,
                3000,
                DurationMode::Speech,
            ),
            (
                "zero-length speech",
                narrated(100),
                Some(0),
                false,
                300,
                DurationMode::Speech,
            ),
            (
                "no narration: fixed, speech ignored",
                json!({"id": "s", "duration_ms": 3000, "text": "Hello"}),
                Some(9000),
                false,
                3000,
                DurationMode::Fixed,
            ),
            (
                "own audio: fixed, speech ignored",
                json!({"id": "s", "duration_ms": 3000, "text": "Hello", "narration": {"voice": null}, "audio": {"source": "a.wav", "offset_ms": 0}}),
                Some(9000),
                false,
                3000,
                DurationMode::Fixed,
            ),
            (
                "nothing to say: fixed",
                json!({"id": "s", "duration_ms": 3000, "image": "a.png", "narration": {"voice": null}}),
                Some(9000),
                false,
                3000,
                DurationMode::Fixed,
            ),
            (
                "spoken line without scene text",
                json!({"id": "s", "duration_ms": 3000, "image": "a.png", "narration": {"voice": null, "text": "Said"}}),
                Some(5000),
                false,
                5300,
                DurationMode::Speech,
            ),
            (
                "template default then stretch",
                json!({"id": "s", "duration_ms": 0, "text": "Hi", "narration": {"voice": null}, "template": {"name": "title_card", "params": {"title": "T"}}}),
                Some(100),
                false,
                template_info("title_card").unwrap().default_ms,
                DurationMode::Speech,
            ),
            (
                "template default, speech longer",
                json!({"id": "s", "duration_ms": 0, "text": "Hi", "narration": {"voice": null}, "template": {"name": "title_card", "params": {"title": "T"}}}),
                Some(20_000),
                false,
                20_300,
                DurationMode::Speech,
            ),
        ];
        for (name, scene, ms, estimated, want_ms, want_mode) in cases {
            let tl = timeline(json!([scene]));
            let m = match ms {
                Some(ms) => speech(&[("s", ms, estimated)]),
                None => Measurements::default(),
            };
            let r = resolve(&tl, &m);
            let s = &r.scenes[0];
            assert_eq!(s.ms, want_ms, "{name}");
            assert_eq!(r.timeline.scenes[0].duration_ms, want_ms, "{name}");
            assert_eq!(s.mode, want_mode, "{name}");
            assert_eq!(s.frames, ((want_ms * 30 + 500) / 1000) as u32, "{name}");
            assert_eq!(
                s.estimated,
                want_mode == DurationMode::Speech && estimated,
                "{name}"
            );
            assert_eq!(r.estimated, s.estimated, "{name}");
        }
    }

    #[test]
    fn template_default_is_recorded_beside_the_saved_length() {
        let tl = timeline(json!([
            {"id": "t", "duration_ms": 0, "template": {"name": "title_card", "params": {"title": "T"}}}
        ]));
        let r = resolve(&tl, &Measurements::default());
        let default_ms = template_info("title_card").unwrap().default_ms;
        assert_eq!(r.scenes[0].stored_ms, 0);
        assert_eq!(r.scenes[0].base_ms, default_ms);
        assert_eq!(r.scenes[0].ms, default_ms);
        assert!(r.timeline.scenes[0].template.is_none(), "expanded");
        assert!(!r.timeline.scenes[0].layers.is_empty());
        assert!(!r.has_errors(), "{:?}", r.issues);
    }

    #[test]
    fn template_layers_use_the_length_before_the_stretch() {
        // `auto` keeps today's order: layers are made for the base length, then the scene grows.
        let scene = json!({"id": "t", "duration_ms": 0, "text": "Hi", "narration": {"voice": null},
            "template": {"name": "title_card", "params": {"title": "T"}}});
        let tl = timeline(json!([scene]));
        let r = resolve(&tl, &speech(&[("t", 20_000, false)]));
        let mut today = tl.clone();
        expand_templates(&mut today).unwrap();
        assert_eq!(r.timeline.scenes[0].layers, today.scenes[0].layers);
    }

    #[test]
    fn measured_narration_becomes_the_scene_audio_and_an_estimate_does_not() {
        let tl = timeline(json!([
            {"id": "a", "duration_ms": 3000, "text": "One", "narration": {"voice": null}},
            {"id": "b", "duration_ms": 3000, "text": "Two", "narration": {"voice": null}}
        ]));
        let r = resolve(&tl, &speech(&[("a", 1000, false), ("b", 1000, true)]));
        let a = r.timeline.scenes[0].audio.as_ref().unwrap();
        assert_eq!(a.source, "generated/tts/a.wav");
        assert_eq!(a.offset_ms, 0);
        assert!(r.timeline.scenes[1].audio.is_none());
        assert!(!r.has_errors(), "{:?}", r.issues);
    }

    #[test]
    fn start_frames_and_total_add_up() {
        let tl = timeline(json!([
            {"id": "a", "duration_ms": 1017, "text": "One"},
            {"id": "b", "duration_ms": 2000, "text": "Two", "narration": {"voice": null}},
            {"id": "c", "duration_ms": 1500, "text": "Three"}
        ]));
        let r = resolve(&tl, &speech(&[("b", 2950, false)]));
        let frames: Vec<u32> = r.scenes.iter().map(|s| s.frames).collect();
        let starts: Vec<u32> = r.scenes.iter().map(|s| s.start_frame).collect();
        assert_eq!(frames, vec![31, 98, 45]);
        assert_eq!(starts, vec![0, 31, 129]);
        assert_eq!(r.total_frames, 174);
        assert_eq!(r.total_frames, r.timeline.total_frames());
        assert_eq!(starts, r.timeline.scene_start_frames());
    }

    #[test]
    fn extension_is_reported_with_todays_words() {
        let tl = timeline(
            json!([{"id": "a", "duration_ms": 3000, "text": "One", "narration": {"voice": null}}]),
        );
        let r = resolve(&tl, &speech(&[("a", 4000, false)]));
        let i = r
            .issues
            .iter()
            .find(|i| i.code == "scene.extended")
            .unwrap();
        assert_eq!(
            i.message,
            "scene `a` was extended from 3000 ms to 4300 ms to fit its narration"
        );
        assert_eq!(i.severity, Severity::Info);
        let r = resolve(&tl, &speech(&[("a", 2700, false)]));
        assert!(
            r.issues.iter().all(|i| i.code != "scene.extended"),
            "no extension at exactly the length"
        );
    }

    #[test]
    fn missing_measurement_is_a_warning_and_estimated() {
        let tl = timeline(
            json!([{"id": "a", "duration_ms": 3000, "text": "One", "narration": {"voice": null}}]),
        );
        let r = resolve(&tl, &Measurements::default());
        assert!(r.estimated);
        let i = r
            .issues
            .iter()
            .find(|i| i.code == "speech.missing")
            .unwrap();
        assert_eq!(
            (i.severity, i.estimated, i.scene.as_deref()),
            (Severity::Warning, true, Some("a"))
        );
        assert!(!r.has_errors());
    }

    #[test]
    fn checks_against_the_saved_length_still_apply_under_auto() {
        // Today `run.rs` validates before narration stretches: a zero-length scene fails there
        // even though its narration would make it long enough.
        let tl = timeline(
            json!([{"id": "a", "duration_ms": 0, "text": "One", "narration": {"voice": null}}]),
        );
        let r = resolve(&tl, &speech(&[("a", 1000, false)]));
        assert_eq!(r.scenes[0].ms, 1300);
        let i = r
            .issues
            .iter()
            .find(|i| i.code == "validation.zero_duration")
            .unwrap();
        assert_eq!(
            (i.severity, i.scene.as_deref()),
            (Severity::Error, Some("a"))
        );
        assert_eq!(
            r.issues
                .iter()
                .filter(|i| i.code == "validation.zero_duration")
                .count(),
            1
        );
    }

    #[test]
    fn length_cap_is_an_error_when_measured_and_a_warning_when_estimated() {
        let scenes = json!([
            {"id": "a", "duration_ms": 100_000, "text": "One", "narration": {"voice": null}},
            {"id": "b", "duration_ms": 90_000, "text": "Two", "narration": {"voice": null}}
        ]);
        let tl = timeline(scenes);
        let cap = |r: &ResolvedTimeline| -> Vec<(String, Severity, bool)> {
            r.issues
                .iter()
                .filter(|i| {
                    i.code == "validation.too_long" || i.code == "validation.too_many_frames"
                })
                .map(|i| (i.code.clone(), i.severity, i.estimated))
                .collect()
        };
        // Under the cap.
        assert!(cap(&resolve(&tl, &speech(&[("a", 1000, false)]))).is_empty());
        // Over it by a measurement: errors, as today after `narrate_scenes`.
        let r = resolve(&tl, &speech(&[("a", 120_000, false)]));
        assert_eq!(
            cap(&r),
            vec![
                ("validation.too_long".into(), Severity::Error, false),
                ("validation.too_many_frames".into(), Severity::Error, false)
            ]
        );
        assert!(r.has_errors());
        assert_eq!(
            r.issues
                .iter()
                .find(|i| i.code == "validation.too_long")
                .unwrap()
                .message,
            "timeline is 210300 ms; maximum is 200000 ms"
        );
        // Over it only by an estimate: warnings.
        let r = resolve(&tl, &speech(&[("a", 120_000, true)]));
        assert_eq!(
            cap(&r),
            vec![
                ("validation.too_long".into(), Severity::Warning, true),
                ("validation.too_many_frames".into(), Severity::Warning, true)
            ]
        );
        assert!(!r.has_errors(), "{:?}", r.issues);
        // A measured stretch already over, plus an estimate: still an error.
        let r = resolve(&tl, &speech(&[("a", 120_000, false), ("b", 95_000, true)]));
        assert!(cap(&r).iter().all(|c| c.1 == Severity::Error));
        // Saved lengths over the cap: an error with no measurement at all.
        let tl = timeline(json!([
            {"id": "a", "duration_ms": 150_000, "text": "One"},
            {"id": "b", "duration_ms": 60_000, "text": "Two"}
        ]));
        let r = resolve(&tl, &Measurements::default());
        assert!(cap(&r).iter().all(|c| c.1 == Severity::Error) && !cap(&r).is_empty());
    }

    #[test]
    fn deterministic_and_fingerprint_follows_frames_and_keys() {
        let tl = timeline(json!([
            {"id": "a", "duration_ms": 3000, "text": "One", "narration": {"voice": null}},
            {"id": "b", "duration_ms": 3000, "text": "Two"}
        ]));
        let m = speech(&[("a", 4000, false)]);
        let r1 = resolve(&tl, &m);
        let r2 = resolve(&tl, &m);
        assert_eq!(
            serde_json::to_string(&r1).unwrap(),
            serde_json::to_string(&r2).unwrap()
        );
        assert_eq!(r1.fingerprint.len(), 16);
        // Same length within the same frame, other key: another fingerprint.
        let mut other = m.clone();
        other.speech.get_mut("a").unwrap().key = "other".into();
        assert_ne!(resolve(&tl, &other).fingerprint, r1.fingerprint);
        // Other frames: another fingerprint.
        assert_ne!(
            resolve(&tl, &speech(&[("a", 5000, false)])).fingerprint,
            r1.fingerprint
        );
        // Estimated vs measured with the same value: another fingerprint.
        assert_ne!(
            resolve(&tl, &speech(&[("a", 4000, true)])).fingerprint,
            r1.fingerprint
        );
    }

    #[test]
    fn json_shape() {
        let tl = timeline(
            json!([{"id": "a", "duration_ms": 3000, "text": "One", "narration": {"voice": null}}]),
        );
        let r = resolve(&tl, &speech(&[("a", 4000, false)]));
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(
            v["scenes"][0],
            json!({
                "id": "a", "stored_ms": 3000, "base_ms": 3000, "ms": 4300, "frames": 129,
                "start_frame": 0, "mode": "speech",
                "driver": {"kind": "speech", "ms": 4300, "estimated": false, "key": "k-a"},
                "estimated": false, "pages_estimated": false
            })
        );
        assert_eq!(v["total_frames"], 129);
        assert_eq!(v["estimated"], false);
        assert_eq!(v["issues"][0]["code"], "scene.extended");
        assert_eq!(v["issues"][0]["severity"], "info");
        let back: ResolvedTimeline = serde_json::from_value(v).unwrap();
        assert_eq!(back, r);
        let m: Measurements = serde_json::from_value(
            json!({"speech": {"a": {"ms": 1, "estimated": true, "key": "k"}}}),
        )
        .unwrap();
        assert_eq!(m.speech["a"].source, None);
        assert!(m.beats.is_none() && m.clips.is_empty());
    }

    #[test]
    fn variant_codes_are_snake_case() {
        assert_eq!(variant_code(&ValidationError::TooLong(1)), "too_long");
        assert_eq!(variant_code(&ValidationError::NoScenes), "no_scenes");
        assert_eq!(
            variant_code(&ValidationError::ZeroDuration("x".into())),
            "zero_duration"
        );
    }
}
