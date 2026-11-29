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
//! 4. (validation: B.1 puts it here; it runs as stage 9, see there);
//! 5. beat sync: the cuts move onto the music's beats ([`snap_to_beats`], the render's code),
//!    each scene held at least as long as its sound and `freeze` clip need ([`sound_need`], from
//!    `measurements`); user subtitle cues move with their scenes;
//! 6. derived subtitles ([`crate::subtitles_auto::derive`], B.5): word timing for the user's
//!    cues, derived cues (marked, kept while current), `subtitles.pending` where speech is not
//!    recognized yet. It needs the clip plans (a clip's sound), so it runs after stage 8;
//!    nothing before it reads the subtitles it changes;
//! 7. text page timing ([`time_text_pages`], the render's code), clocks from `measurements`;
//! 8. clip planning ([`plan_clip_timing`], the render's code), from `measurements.clips`;
//! 9. validation, once, of the result of all of the above (B.1 numbers it 4; it moved last so it
//!    covers what beat sync and the later stages produce), plus the `auto` checks against the
//!    saved length, and the total-length cap.
//!
//! This is where time is decided: the render (`vimmer-scheduler` `run.rs`, after `measure`),
//! the quality check and the editor all use the result. Until P1 step 12 the render also kept
//! its former stages, which changed time themselves; the stages here were held to give the same
//! lengths, cuts, subtitle times, text pages and clip plans as those for timelines without
//! `duration_mode`, given the same measured values, and the golden test
//! (`vimmer-scheduler/tests/golden.rs`) still pins that output.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use std::collections::{BTreeSet, HashMap};

use crate::beatsync::{
    manual_beats, snap_to_beats, sound_need, unclear_beats_warning, LOW_BEAT_CONFIDENCE,
};
use crate::clip_plan::{
    clip_occurrences, describe_occurrence, normalized_clip, occurrence_clip, plan_clip_timing,
    trim_past_file_warning,
};
use crate::layer::FitTime;
pub use crate::model::DurationMode;
use crate::beatsync::scene_floor;
use crate::layer::VideoClip;
use crate::model::{AudioMapping, Scene, VideoTimeline, MAX_DURATION_MS, MAX_FRAMES};
use crate::page_timing::{own_narration, time_text_pages, PageTiming, PageWords};
use crate::template::template_info;
use crate::validation::{validate, ValidationError};

/// Pause after speech before a scene may end, so a sentence is not clipped. The one definition:
/// the render (through `resolve`), the quality check, the voice-over alignment and the editor's
/// readouts all use it.
pub const SPEECH_TAIL_MS: u64 = 300;

/// Speech cut off by the end of its scene by more than this is an error, less a warning (the
/// same rule as `vimmer-check`'s `audio.cut_off`, `check/audio.rs` `CUT_ERROR_MS`).
pub const CUT_ERROR_MS: u64 = 250;

// ---------------------------------------------------------------------------------------------
// Input
// ---------------------------------------------------------------------------------------------

/// Everything `resolve` needs to know about the media of a timeline, gathered by the caller.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Measurements {
    /// Narration of each scene that will be synthesized, by scene id.
    #[serde(default)]
    pub speech: BTreeMap<String, Measure>,
    /// Lengths of audio files (scene audio, voiceover clips, music), by the path in the timeline
    /// (relative to the public dir). Read for: the beat-sync hold of a scene audio, the
    /// narration clip a text page clock runs over, the music file of a hand-written beat grid.
    /// A measured narration ([`Measure::source`]) needs no entry here: its `ms` stands in.
    #[serde(default)]
    pub audio_ms: BTreeMap<String, u64>,
    /// Video files, by `src` in the timeline: clip planning, the beat-sync hold of a `freeze`
    /// background clip (step 9: the `clip` policy).
    #[serde(default)]
    pub clips: BTreeMap<String, ClipFacts>,
    /// Beats of the music file when beat sync is on and the music has no hand-written grid
    /// (`music.beats`), as detected. `None` then means "not detected yet": beat sync waits
    /// ([`ResolvedTimeline::beats_pending`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beats: Option<Beats>,
    /// Recognized words, aligned to the script (unscripted speech: to what was recognized), in
    /// ms from the start of their audio, by speech source key
    /// ([`crate::subtitles_auto::SpeechSource::key`]): a narration file's path
    /// (`scene.audio.source`, `generated/tts/…`), `recording:<scene>`, `voiceover:<clip>` (from
    /// the clip's first heard ms) or `clip:<src>` (the video file's own sound, from its start).
    /// Read for text page timing and derived subtitles. Only present where the render would
    /// recognize that speech and the recognition is known (`Fast`: cached).
    #[serde(default)]
    pub words: BTreeMap<String, Vec<Word>>,
    /// Every speech source of the timeline that subtitles may be derived from, by the same key as
    /// `words`, whether recognized or not: what its content is, for the derived cues' marker key
    /// ([`crate::model::AutoCue::key`]). Empty when word timing is off.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub speech_sources: BTreeMap<String, SpeechFacts>,
}

/// What is known about one speech source ([`Measurements::speech_sources`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpeechFacts {
    /// A fingerprint of the audio's content (`quick_fingerprint`), or of the video file for a
    /// clip's sound.
    pub content: String,
    /// Recognition ran and heard nothing (the words, if any, are spread over the script).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub heard_nothing: bool,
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
    /// Unscripted speech only: this unit is part of the same recognized token as the one before
    /// it (a CJK character of a multi-character token, the rest of a split word), so a subtitle
    /// line is never broken before it. `false` (and absent) for scripted speech.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub joined: bool,
}

impl Word {
    pub fn new(text: impl Into<String>, start_ms: u64, end_ms: u64) -> Self {
        Self {
            text: text.into(),
            start_ms,
            end_ms,
            joined: false,
        }
    }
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
    /// Beat sync is on but the beats are not known yet (not detected, or the music file not
    /// measured): the cuts have not been snapped, so they may still move. Implies `estimated`.
    #[serde(default)]
    pub beats_pending: bool,
    /// Digest of the subtitle track as drawn (`subtitles_auto::subtitles_digest`): what the
    /// editor showed is compared with what a render resolves.
    #[serde(default)]
    pub subtitles_digest: String,
    /// Some speech would get derived subtitle cues once it is recognized (or synthesized): see
    /// [`ResolvedScene::subtitles_pending`]. No placeholder cues are shown meanwhile.
    #[serde(default)]
    pub subtitles_pending: bool,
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
    /// The length after the policy, before beat sync.
    pub policy_ms: u64,
    /// The resolved length (after beat sync).
    pub ms: u64,
    pub frames: u32,
    pub start_frame: u32,
    /// The policy in effect (`auto` already decided: `speech` or `fixed`).
    pub mode: DurationMode,
    /// The policy written in the file (`duration_mode`); `None` = `auto`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested: Option<DurationMode>,
    /// What the policy measured, when it measured something. Under an explicit `fixed` it is
    /// the scene's speech when it has some (it does not lengthen the scene: compare with `ms`
    /// to see what is cut); under `clip`, the clip's play length.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver: Option<Driver>,
    /// Explicit `speech` / `clip` only: the shortest the scene may be for what is timed inside
    /// it ([`crate::scene_floor`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floor: Option<SceneFloor>,
    /// Explicit `speech` / `clip` only: which of `max(duration_ms, driver, floor)` decided
    /// `policy_ms`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length_by: Option<LengthBy>,
    /// The length rests on an estimate or on a missing measurement: it may change once the
    /// narration is synthesized. `false` when it comes from the file or from a measurement.
    pub estimated: bool,
    /// Beat sync: what happened to the cut into this scene (every scene but the first, when
    /// beat sync ran).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapped: Option<Snap>,
    /// How the background clip fills the scene (when it has one and it was measured).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<ClipFit>,
    /// How each video layer's clip fills its time, in layer order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layer_clips: Vec<ClipFit>,
    /// The scene's text pages are timed from something that may still change: an estimated or
    /// unmeasured narration, or a narration whose words are not recognized yet (pages then
    /// follow the clip by length, and move to the words once they are). `false` for unpaged
    /// scenes.
    #[serde(default)]
    pub pages_estimated: bool,
    /// The render log's line for a paged scene ("scene `a`: text in 3 pages, changing …").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pages_note: Option<String>,
    /// Speech of this scene (its narration, recording, voice-over or clip sound) would get
    /// derived subtitle cues but is not recognized yet (or its narration not synthesized).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub subtitles_pending: bool,
}

/// The shortest a scene may be for what is timed inside it, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneFloor {
    pub ms: u64,
    /// `the minimum scene length`, `its transition`, `its keyframes`, `` layer `id` ``,
    /// `sound effect N` (English, from [`crate::scene_floor`]).
    pub reason: String,
}

/// Which term of `max(duration_ms, driver, floor)` a flexible scene's length comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LengthBy {
    /// `duration_ms`, the minimum the user set (also when nothing was measured).
    Minimum,
    /// The speech or clip ([`ResolvedScene::driver`]).
    Driver,
    /// What is timed inside the scene ([`ResolvedScene::floor`]).
    Floor,
}

/// The quantity a policy stretches a scene to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Driver {
    pub kind: DriverKind,
    /// The length the scene must reach for it: for speech, the speech length (own audio: its
    /// offset + file length) + `SPEECH_TAIL_MS`; for a clip, its play length after trim and
    /// speed (`stretch`: at speed 1).
    pub ms: u64,
    pub estimated: bool,
    /// The measurement's [`Measure::key`]; for a scene's own audio or a clip, its path.
    pub key: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DriverKind {
    Speech,
    Clip,
}

/// Beat sync of the cut into a scene: [`crate::CutSnap`] without the scene.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snap {
    /// Where the cut was and is now, in frames from the video start.
    pub from_frame: u32,
    pub to_frame: u32,
    /// The beat it is on (ms from the video start), or `None` when it stayed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beat_ms: Option<f64>,
    /// Why it stayed off the beat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl Snap {
    /// The cut moved (it can be on a beat without moving).
    pub fn moved(&self) -> bool {
        self.from_frame != self.to_frame
    }
}

/// How a video clip fills its time in its scene: the plan the render normalizes the clip by
/// (`vimmer-scheduler/src/video.rs` `plan_resolved_clip`, its `ClipJob` and the rewritten clip).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipFit {
    /// The video layer's id; `None` for the scene background.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
    pub src: String,
    /// First and end (exclusive) frame of the clip's time, in its scene.
    pub from_frame: u64,
    pub to_frame: u64,
    /// Frames of that time (at least 1).
    pub span_frames: u64,
    /// Source ms used: from `trim_start_ms`, `source_ms` long (cut at the end of the file).
    pub trim_start_ms: u64,
    pub source_ms: u64,
    /// Playback speed (for `stretch`, the one that fits the source into the span).
    pub speed: f64,
    /// Frames the clip itself plays (never more than the span).
    pub play_frames: u64,
    /// Frames after that, held on the last frame (`freeze`) or looped (`loop`).
    pub hold_frames: u64,
    /// How the rest is filled, as the renderer gets it (`stretch` is `freeze` by then).
    pub fit_time: FitTime,
    /// The normalized clip's `trim_end_ms` (its length, from whole frames).
    pub trim_end_ms: u64,
    /// The clip's own sound is mixed in (`volume > 0` and the file has sound).
    pub heard: bool,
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
/// something to say. The same test as `vimmer-scheduler/src/narrate.rs::collect_jobs` (which also
/// picks the voice).
pub fn will_be_narrated(scene: &Scene) -> bool {
    scene.narration.is_some() && scene.audio.is_none() && scene.spoken_text().is_some()
}

/// The `auto` length of a narrated scene: `max(base, speech + tail)`.
pub fn speech_length_ms(base_ms: u64, speech_ms: u64) -> u64 {
    base_ms.max(speech_ms.saturating_add(SPEECH_TAIL_MS))
}

/// The policy a scene asks for: its `duration_mode`, or `auto` without one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Policy {
    /// No `duration_mode` in the file: today's behaviour.
    Auto,
    Explicit(DurationMode),
}

fn policy_of(scene: &Scene) -> Policy {
    scene.duration_mode.map_or(Policy::Auto, Policy::Explicit)
}

/// The outcome of stage 2 for one scene.
struct PolicyLength {
    ms: u64,
    mode: DurationMode,
    requested: Option<DurationMode>,
    driver: Option<Driver>,
    estimated: bool,
    /// The narration file to attach as the scene's audio.
    audio: Option<String>,
    /// The length without what is estimated (for the length cap).
    certain_ms: u64,
    floor: Option<SceneFloor>,
    length_by: Option<LengthBy>,
}

/// Stage 2 for one scene.
fn policy_length(scene: &Scene, base_ms: u64, cx: &mut Cx<'_>) -> PolicyLength {
    match policy_of(scene) {
        Policy::Auto => auto_length(scene, base_ms, cx.m, &mut cx.issues),
        Policy::Explicit(mode) => explicit_length(scene, base_ms, mode, cx),
    }
}

/// How long a clip plays after trim and speed; `stretch` counts at speed 1 (it is stretched to
/// whatever the scene is). The editor's `clipPlayMs` (`editor/src/background.ts`).
pub fn clip_play_ms(clip: &VideoClip, file_ms: u64) -> u64 {
    let end = clip.trim_end_ms.unwrap_or(file_ms).min(file_ms);
    let speed = if clip.fit_time == FitTime::Stretch || clip.speed.is_nan() || clip.speed <= 0.0 {
        1.0
    } else {
        f64::from(clip.speed)
    };
    (end.saturating_sub(clip.trim_start_ms) as f64 / speed).round() as u64
}

/// An explicit `duration_mode` (B.3): `fixed` keeps `duration_ms`; `speech` and `clip` are
/// `max(duration_ms, driver, scene floor)`.
fn explicit_length(scene: &Scene, base_ms: u64, mode: DurationMode, cx: &mut Cx<'_>) -> PolicyLength {
    // A narration is synthesized and played under every policy; measured, it is the audio.
    let narration = will_be_narrated(scene)
        .then(|| cx.m.speech.get(&scene.id))
        .flatten()
        .cloned();
    let audio = narration
        .as_ref()
        .filter(|m| !m.estimated)
        .and_then(|m| m.source.clone());
    let speech_driver = |m: &Measure| Driver {
        kind: DriverKind::Speech,
        ms: m.ms.saturating_add(SPEECH_TAIL_MS),
        estimated: m.estimated,
        key: m.key.clone(),
    };
    let mut out = PolicyLength {
        ms: base_ms,
        mode,
        requested: Some(mode),
        driver: None,
        estimated: false,
        audio,
        certain_ms: base_ms,
        floor: None,
        length_by: None,
    };
    if mode == DurationMode::Fixed {
        out.driver = narration.as_ref().map(speech_driver);
        return out;
    }

    let id = scene.id.clone();
    match mode {
        DurationMode::Speech => {
            if will_be_narrated(scene) {
                match &narration {
                    Some(m) => {
                        out.driver = Some(speech_driver(m));
                        out.estimated = m.estimated;
                    }
                    None => {
                        cx.push(
                            "speech.missing",
                            Severity::Warning,
                            Some(&id),
                            true,
                            format!(
                                "scene `{id}`: its narration has not been measured, so it keeps its minimum length for now"
                            ),
                        );
                        out.estimated = true;
                    }
                }
            } else if let Some(a) = &scene.audio {
                match cx.audio_len(scene, &a.source) {
                    Some(len) => {
                        out.driver = Some(Driver {
                            kind: DriverKind::Speech,
                            ms: a.offset_ms + len + SPEECH_TAIL_MS,
                            estimated: false,
                            key: a.source.clone(),
                        });
                    }
                    None => {
                        cx.not_measured(&id, &a.source, "the scene keeps its minimum length for now");
                        out.estimated = true;
                    }
                }
            } else {
                cx.push(
                    "duration.nothing_to_follow",
                    Severity::Warning,
                    Some(&id),
                    false,
                    format!(
                        "scene `{id}` follows its speech (duration_mode \"speech\") but has no narration to synthesize and no audio, so it keeps its minimum length {base_ms} ms"
                    ),
                );
            }
        }
        DurationMode::Clip => {
            // Without a video the model check (`ClipModeWithoutVideo`) reports it.
            if let Some(clip) = &scene.video {
                match cx.m.clips.get(&clip.src) {
                    Some(f) => {
                        out.driver = Some(Driver {
                            kind: DriverKind::Clip,
                            ms: clip_play_ms(clip, f.duration_ms),
                            estimated: false,
                            key: clip.src.clone(),
                        });
                    }
                    None => {
                        cx.not_measured(&id, &clip.src, "the scene keeps its minimum length for now");
                        out.estimated = true;
                    }
                }
            }
        }
        DurationMode::Fixed => unreachable!(),
    }

    let (floor_ms, reason) = scene_floor(scene);
    let driver_ms = out.driver.as_ref().map_or(0, |d| d.ms);
    out.ms = base_ms.max(driver_ms).max(floor_ms);
    out.length_by = Some(if base_ms >= driver_ms && base_ms >= floor_ms {
        LengthBy::Minimum
    } else if driver_ms >= floor_ms {
        LengthBy::Driver
    } else {
        LengthBy::Floor
    });
    let estimated_driver = out.driver.as_ref().is_some_and(|d| d.estimated);
    out.certain_ms = if estimated_driver {
        base_ms.max(floor_ms)
    } else {
        out.ms
    };
    out.floor = Some(SceneFloor {
        ms: floor_ms,
        reason,
    });
    if out.ms > base_ms {
        let what = match (&out.length_by, mode) {
            (Some(LengthBy::Floor), _) => "what is timed inside it",
            (_, DurationMode::Clip) => "its clip",
            _ => "its speech",
        };
        cx.push(
            "scene.extended",
            Severity::Info,
            Some(&id),
            estimated_driver,
            format!(
                "scene `{id}` was extended from {base_ms} ms to {} ms to fit {what}",
                out.ms
            ),
        );
    }
    out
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
        requested: None,
        driver: None,
        estimated: false,
        audio: None,
        certain_ms: base_ms,
        floor: None,
        length_by: None,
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
        requested: None,
        certain_ms: if measure.estimated { base_ms } else { ms },
        floor: None,
        length_by: None,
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
    // Derived subtitle cues (B.5) are in video time already and are kept or made again by
    // stage 6: they take no part in the stages before it (beat sync moves only the user's cues).
    let mut saved_derived = Vec::new();
    let mut user_index = Vec::new();
    for (i, cue) in std::mem::take(&mut tl.subtitles).into_iter().enumerate() {
        if cue.auto.is_some() {
            saved_derived.push(cue);
        } else {
            user_index.push(i);
            tl.subtitles.push(cue);
        }
    }
    let stored: Vec<u64> = tl.scenes.iter().map(|s| s.duration_ms).collect();

    // Stage 1: template default lengths.
    apply_template_defaults(&mut tl);
    let base: Vec<u64> = tl.scenes.iter().map(|s| s.duration_ms).collect();

    let mut cx = Cx {
        m: measurements,
        issues: Vec::new(),
        missing: BTreeSet::new(),
    };

    // Stage 2: policy lengths. Decided on the scene as written (before expansion), which is what
    // today's render sees too: expansion adds layers only.
    let lengths: Vec<PolicyLength> = tl
        .scenes
        .iter()
        .zip(&base)
        .map(|(scene, &b)| policy_length(scene, b, &mut cx))
        .collect();

    // Stage 3: templates become layers, at the length the policy expands with. `auto` uses the
    // base length (templates are expanded before narration stretches the scene); an
    // explicit policy expands at its policy length (B.3 "模板默认时长", decision 3), so a small
    // minimum does not squeeze the template's animation.
    for (scene, len) in tl.scenes.iter_mut().zip(&lengths) {
        if len.requested.is_some() {
            scene.duration_ms = len.ms;
        }
    }
    if let Err(errors) = crate::components::expand(&mut tl) {
        for e in errors {
            cx.issues.push(validation_issue(&ValidationError::BadTemplate {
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

    let policy_ms: Vec<u64> = tl.scenes.iter().map(|s| s.duration_ms).collect();

    // Stage 5: beat sync (today `run.rs` runs it right after narration). Moves cuts and user
    // subtitle cues; validates each move itself.
    let (snaps, beats_pending) = beat_sync(&mut tl, &lengths, &mut cx);

    // Explicit `fixed` and `clip`: speech longer than the scene is cut (B.3).
    speech_cuts(&tl, &lengths, &mut cx);

    // Stage 7: text page timing, on the final lengths and start frames.
    let (pages_estimated, mut pages_notes) = text_pages(&mut tl, &lengths, &mut cx);

    // Stage 7b: layers that start on words of the narration ([`crate::cue_timing`]).
    cued_layers(&mut tl, &mut cx);

    // Stage 8: clip planning, on the final frames.
    let (mut backgrounds, mut layer_clips) = plan_clips(&tl, &mut cx);

    // Stage 6 (B.5), run after the clip plans it needs for the sound of clips; it changes only
    // `subtitles`, which nothing in stages 7 and 8 reads: derived subtitles and word timing from
    // `measurements.words`.
    let derived = crate::subtitles_auto::derive(
        &mut tl,
        saved_derived,
        &user_index,
        &backgrounds,
        &layer_clips,
        measurements,
    );

    let Cx { mut issues, .. } = cx;
    issues.extend(derived.issues);

    // Stage 9: validation, once, of the final timeline (beat sync, pages and clips included),
    // plus the `auto` checks against the saved length; then the length cap with its estimate
    // rule.
    let mut seen = BTreeSet::new();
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
    issues.extend(cap_issues(&tl, &lengths));

    // Per-scene records.
    let fps = tl.fps;
    let mut start_frame = 0u32;
    let mut scenes = Vec::with_capacity(tl.scenes.len());
    for (i, ((scene, len), snapped)) in tl.scenes.iter().zip(lengths).zip(snaps).enumerate() {
        let frames = scene.duration_frames(fps);
        scenes.push(ResolvedScene {
            id: scene.id.clone(),
            stored_ms: stored[i],
            base_ms: base[i],
            policy_ms: policy_ms[i],
            ms: scene.duration_ms,
            frames,
            start_frame,
            mode: len.mode,
            requested: len.requested,
            driver: len.driver,
            floor: len.floor,
            length_by: len.length_by,
            estimated: len.estimated,
            snapped,
            clip: backgrounds[i].take(),
            layer_clips: std::mem::take(&mut layer_clips[i]),
            pages_estimated: pages_estimated[i],
            pages_note: pages_notes[i].take(),
            subtitles_pending: derived.pending.contains(&i),
        });
        start_frame = start_frame.saturating_add(frames);
    }

    ResolvedTimeline {
        subtitles_digest: crate::subtitles_auto::subtitles_digest(&tl.subtitles),
        subtitles_pending: !derived.pending.is_empty(),
        total_frames: tl.total_frames(),
        estimated: beats_pending || scenes.iter().any(|s| s.estimated),
        fingerprint: fingerprint(&scenes),
        scenes,
        issues,
        timeline: tl,
        beats_pending,
    }
}

/// What the stages after the policy share: the measurements and the issues found so far.
struct Cx<'a> {
    m: &'a Measurements,
    issues: Vec<Issue>,
    /// (scene, path) already reported as not measured.
    missing: BTreeSet<(String, String)>,
}

impl Cx<'_> {
    fn push(
        &mut self,
        code: &str,
        severity: Severity,
        scene: Option<&str>,
        estimated: bool,
        message: String,
    ) {
        self.issues.push(Issue {
            code: code.into(),
            severity,
            scene: scene.map(String::from),
            estimated,
            message,
        });
    }

    /// Reports once per scene and file that a length the resolution needs is not measured.
    fn not_measured(&mut self, scene: &str, path: &str, effect: &str) {
        if self.missing.insert((scene.to_string(), path.to_string())) {
            self.push(
                "measure.missing",
                Severity::Warning,
                Some(scene),
                true,
                format!("scene `{scene}`: the length of `{path}` is not measured, so {effect}"),
            );
        }
    }

    /// The length of a scene's audio file: `audio_ms`, else the scene's measured narration when
    /// that is the file.
    fn audio_len(&self, scene: &Scene, source: &str) -> Option<u64> {
        self.m.audio_ms.get(source).copied().or_else(|| {
            self.m
                .speech
                .get(&scene.id)
                .filter(|s| !s.estimated && s.source.as_deref() == Some(source))
                .map(|s| s.ms)
        })
    }
}

/// Stage 5, beat sync on the measured beats: returns the snap record of each scene's cut and
/// whether the beats are still unknown.
fn beat_sync(
    tl: &mut VideoTimeline,
    lengths: &[PolicyLength],
    cx: &mut Cx<'_>,
) -> (Vec<Option<Snap>>, bool) {
    let mut snaps = vec![None; tl.scenes.len()];
    let Some(music) = tl.music.clone() else {
        return (snaps, false);
    };
    let Some(sync) = music.beat_sync_on().copied() else {
        return (snaps, false);
    };
    if tl.scenes.len() < 2 {
        return (snaps, false);
    }
    let source = music.source_path();
    let pending = |cx: &mut Cx<'_>, what: &str| {
        cx.push(
            "beat_sync.pending",
            Severity::Warning,
            None,
            true,
            format!("beat sync waits: {what}, so the cuts are not on the beat yet"),
        );
        true
    };
    let (beats, downbeat, file_ms) = match &music.beats {
        // A hand-written grid needs only the file length.
        Some(grid) => {
            let file_ms =
                cx.m.audio_ms
                    .get(source)
                    .map(|&ms| ms as f64)
                    .or_else(|| cx.m.beats.as_ref().map(|b| b.file_ms));
            match file_ms {
                Some(file_ms) => (manual_beats(grid, file_ms), 0, file_ms),
                None => {
                    let p = pending(cx, &format!("the length of `{source}` is not measured"));
                    return (snaps, p);
                }
            }
        }
        None => match &cx.m.beats {
            None => {
                let p = pending(cx, &format!("the beats of `{source}` are not detected yet"));
                return (snaps, p);
            }
            Some(b) if b.confidence < LOW_BEAT_CONFIDENCE => {
                let message = unclear_beats_warning(source, b.confidence);
                cx.push("beat_sync.unclear", Severity::Warning, None, false, message);
                return (snaps, false);
            }
            Some(b) => (b.beats_ms.clone(), b.downbeat, b.file_ms),
        },
    };

    // Each scene's hold: `vimmer-scheduler/src/beatsync.rs` `scene_needs`, from measurements.
    let mut needs = Vec::with_capacity(tl.scenes.len());
    for (scene, len) in tl.scenes.iter().zip(lengths) {
        let audio_ms = match &scene.audio {
            Some(audio) => {
                let ms = cx.audio_len(scene, &audio.source);
                if ms.is_none() {
                    cx.not_measured(
                        &scene.id,
                        &audio.source,
                        "beat sync does not hold the scene for it",
                    );
                }
                ms
            }
            None => None,
        };
        let clip_ms = match scene
            .video
            .as_ref()
            .filter(|c| c.fit_time == FitTime::Freeze)
        {
            Some(clip) => {
                let ms = cx.m.clips.get(&clip.src).map(|f| f.duration_ms);
                if ms.is_none() {
                    cx.not_measured(
                        &scene.id,
                        &clip.src,
                        "beat sync does not hold the scene for it",
                    );
                }
                ms
            }
            None => None,
        };
        let mut need = sound_need(scene, audio_ms, clip_ms);
        // Explicit policies (B.3 "踩点"): `speech` holds its scene for its speech + tail (its own
        // audio too), `clip` for its clip's play length (never more than the scene has).
        match (len.requested, &len.driver) {
            (Some(DurationMode::Speech), Some(d)) if d.ms > need.0 => {
                let what = if scene.audio.as_ref().is_some_and(|a| a.source == d.key) {
                    "its audio"
                } else {
                    "its narration"
                };
                need = (d.ms, what.into());
            }
            (Some(DurationMode::Clip), Some(d)) => {
                let natural = d.ms.min(scene.duration_ms);
                if natural > need.0 {
                    need = (natural, "its video clip".into());
                }
            }
            _ => {}
        }
        // A narration only estimated so far is not the scene's audio yet; it holds the scene as
        // the synthesized file will (no render has this case: it always synthesizes first).
        if let Some(d) = len
            .driver
            .as_ref()
            .filter(|d| d.estimated && scene.audio.is_none())
        {
            if d.ms > need.0 {
                need = (d.ms, "its narration".into());
            }
        }
        needs.push(need);
    }

    let fps = tl.fps;
    let report = snap_to_beats(tl, &beats, downbeat, file_ms, &sync, &needs);
    cx.push(
        "beat_sync.summary",
        Severity::Info,
        None,
        false,
        report.summary(fps),
    );
    let stayed = report.cuts.iter().filter(|c| !c.snapped());
    for (cut, warning) in stayed.zip(report.warnings(fps)) {
        cx.push(
            "beat_sync.off_beat",
            Severity::Warning,
            Some(&cut.scene_id),
            false,
            warning,
        );
    }
    for cut in report.cuts {
        snaps[cut.scene] = Some(Snap {
            from_frame: cut.from_frame,
            to_frame: cut.to_frame,
            beat_ms: cut.beat_ms,
            reason: cut.reason,
        });
    }
    (snaps, false)
}

/// Stage 7, text page timing ([`crate::page_timing`]) on the measured clip lengths and
/// recognized words: returns, per scene, whether its pages rest on something that may still
/// change.
fn text_pages(
    tl: &mut VideoTimeline,
    lengths: &[PolicyLength],
    cx: &mut Cx<'_>,
) -> (Vec<bool>, Vec<Option<String>>) {
    let fps = u64::from(tl.fps);
    let starts = tl.scene_start_frames();
    let (brand, res) = (tl.brand.clone(), tl.resolution);
    let mut narration = HashMap::new();
    let mut words = PageWords::new();
    // The clock may still change: estimated or unmeasured narration, or words not recognized.
    let mut unsure = vec![false; tl.scenes.len()];
    let mut no_words = vec![false; tl.scenes.len()];
    for (i, (scene, len)) in tl.scenes.iter().zip(lengths).enumerate() {
        if scene.text_page_texts(brand.as_ref(), res).len() <= 1 {
            continue;
        }
        if let Some((source, offset)) = own_narration(scene) {
            match cx.audio_len(scene, source) {
                Some(clip_ms) => {
                    narration.insert(i, (offset, clip_ms));
                }
                None => {
                    unsure[i] = true;
                    cx.not_measured(&scene.id, source, "its text pages are timed over the scene");
                }
            }
            match cx.m.words.get(source) {
                // The render's page words are in video time: the clip starts at the scene's
                // first frame (in ms) plus the audio offset (`wordsubs.rs` `narration_clips`).
                Some(ws) => {
                    let at = (u64::from(starts[i]) * 1000 + fps / 2) / fps + offset;
                    words.insert(
                        i,
                        ws.iter()
                            .map(|w| (w.text.clone(), at + w.start_ms, at + w.end_ms))
                            .collect(),
                    );
                }
                None => no_words[i] = true,
            }
        } else if will_be_narrated(scene) && scene.spoken_text() == scene.text.as_deref() {
            // Narration of the text that is not synthesized yet (estimated, or not measured at
            // all): by length over the estimate, from the scene start, as the file will be.
            unsure[i] = true;
            if len.estimated {
                if let Some(m) = cx.m.speech.get(&scene.id) {
                    narration.insert(i, (0, m.ms));
                }
            }
        }
    }
    let mut out = vec![false; tl.scenes.len()];
    let mut notes = vec![None; tl.scenes.len()];
    for paged in time_text_pages(tl, &words, &narration) {
        let i = paged.scene;
        out[i] = unsure[i] || (paged.timing != PageTiming::Words && no_words[i]);
        notes[i] = Some(paged.note);
    }
    (out, notes)
}

/// Stage 7b: each scene with cued layers whose narration is synthesized and recognized gets its
/// layers moved onto the words ([`crate::cue_timing`]); otherwise they keep their own times (an
/// info issue says why when the words are there but a cue is not found).
fn cued_layers(tl: &mut VideoTimeline, cx: &mut Cx<'_>) {
    for scene in tl.scenes.iter_mut() {
        if !scene.layers.iter().any(|l| l.cue.is_some()) || scene.narration.is_none() {
            continue;
        }
        let Some(audio) = scene.audio.as_ref().filter(|a| a.source.starts_with(crate::beatsync::TTS_DIR_PREFIX)) else {
            continue;
        };
        let Some(ws) = cx.m.words.get(&audio.source) else {
            continue;
        };
        // The words are in the clip's time; the clip starts `offset_ms` into the scene.
        let words: Vec<(String, u64, u64)> = ws.iter().map(|w| (w.text.clone(), w.start_ms + audio.offset_ms, w.end_ms + audio.offset_ms)).collect();
        let id = scene.id.clone();
        if let Err(why) = crate::cue_timing::time_cued_layers(scene, &words) {
            cx.push("cue.kept", Severity::Info, Some(&id), false, format!("scene `{id}`: layers that follow the narration keep their own times ({why})"));
        }
    }
}

/// Stage 8, clip planning ([`crate::clip_plan`]) on the measured clip lengths: per scene, the
/// background's fit and the video layers' fits, which the render's `preprocess_videos` encodes.
fn plan_clips(tl: &VideoTimeline, cx: &mut Cx<'_>) -> (Vec<Option<ClipFit>>, Vec<Vec<ClipFit>>) {
    let fps = tl.fps;
    let mut backgrounds = vec![None; tl.scenes.len()];
    let mut layers: Vec<Vec<ClipFit>> = vec![Vec::new(); tl.scenes.len()];
    for o in clip_occurrences(tl) {
        let clip = occurrence_clip(tl, &o);
        let scene = &tl.scenes[o.scene];
        let what = describe_occurrence(tl, &o);
        let Some(facts) = cx.m.clips.get(&clip.src).copied() else {
            cx.not_measured(&scene.id, &clip.src, "its clip is not planned");
            continue;
        };
        let timing = match plan_clip_timing(clip, facts.duration_ms, o.to - o.from, fps) {
            Ok(t) => t,
            Err(message) => {
                cx.push(
                    "clip.bad_trim",
                    Severity::Error,
                    Some(&scene.id),
                    false,
                    format!("{what}: {message}"),
                );
                continue;
            }
        };
        if let Some(past) = timing.trim_end_past_file {
            let message = trim_past_file_warning(&what, clip, past, facts.duration_ms);
            cx.push(
                "clip.trim_past_end",
                Severity::Warning,
                Some(&scene.id),
                false,
                message,
            );
        }
        let normalized = normalized_clip(clip, timing.frames, fps);
        let fit = ClipFit {
            layer: o.layer.map(|li| scene.layers[li].id.clone()),
            src: clip.src.clone(),
            from_frame: o.from,
            to_frame: o.to,
            span_frames: timing.span,
            trim_start_ms: timing.trim_start_ms,
            source_ms: timing.source_ms,
            speed: timing.speed,
            play_frames: timing.frames,
            hold_frames: timing.span - timing.frames,
            fit_time: normalized.fit_time,
            trim_end_ms: normalized.trim_end_ms.unwrap_or(0),
            heard: clip.volume > 0.0 && facts.has_audio,
        };
        match o.layer {
            None => backgrounds[o.scene] = Some(fit),
            Some(_) => layers[o.scene].push(fit),
        }
    }
    (backgrounds, layers)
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

/// B.3 `fixed` (and `clip` + narration): speech that runs past the end of its scene is cut by
/// the render; `speech.cut`, an error past [`CUT_ERROR_MS`] (warning below, and when the speech
/// length is only an estimate). Only for explicit policies: under `auto` a narrated scene always
/// fits its narration, and a scene's own audio is `vimmer check`'s `audio.cut_off` as before.
fn speech_cuts(tl: &VideoTimeline, lengths: &[PolicyLength], cx: &mut Cx<'_>) {
    for (scene, len) in tl.scenes.iter().zip(lengths) {
        if !matches!(len.requested, Some(DurationMode::Fixed | DurationMode::Clip)) {
            continue;
        }
        let (end, estimated, what) = match &scene.audio {
            Some(a) => match cx.audio_len(scene, &a.source) {
                Some(l) => (
                    a.offset_ms + l,
                    false,
                    if len.audio.as_deref() == Some(a.source.as_str()) {
                        "its narration"
                    } else {
                        "its audio"
                    },
                ),
                None => continue,
            },
            None => match will_be_narrated(scene)
                .then(|| cx.m.speech.get(&scene.id))
                .flatten()
            {
                Some(m) => (m.ms, m.estimated, "its narration"),
                None => continue,
            },
        };
        let scene_ms = scene.duration_ms;
        if end <= scene_ms {
            continue;
        }
        let cut = end - scene_ms;
        let severity = if !estimated && cut > CUT_ERROR_MS {
            Severity::Error
        } else {
            Severity::Warning
        };
        let policy = match len.requested {
            Some(DurationMode::Clip) => "follows its clip",
            _ => "is fixed",
        };
        cx.push(
            "speech.cut",
            severity,
            Some(&scene.id),
            estimated,
            format!(
                "scene `{}` {policy} at {scene_ms} ms but {what} runs {end} ms{}: the last {cut} ms are cut. Lengthen the scene, or let it follow its speech (duration_mode \"speech\")",
                scene.id,
                if estimated { " (estimated)" } else { "" }
            ),
        );
    }
}

/// The length cap ([`MAX_DURATION_MS`], 10 minutes) and its frame form on the resolved length
/// (B.3 "200 秒上限", raised to 600 s in P4). An error
/// when the length is over the cap even with every estimated stretch left out (it rests on the
/// file and on measurements only); a warning when only the estimates take it over.
fn cap_issues(tl: &VideoTimeline, lengths: &[PolicyLength]) -> Vec<Issue> {
    let fps = tl.fps;
    let frames_of = |ms: u64| ((ms * u64::from(fps) + 500) / 1000) as u32;
    let certain_ms: Vec<u64> = lengths.iter().map(|len| len.certain_ms).collect();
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
        code: format!("validation.{}", e.variant_name()),
        severity: Severity::Error,
        scene: error_scene(e),
        estimated: false,
        message: e.to_string(),
    }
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
        | V::ImageAndVideo(s)
        | V::ClipModeWithoutVideo(s) => Some(s.clone()),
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
        crate::template::expand_templates(&mut today).unwrap();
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
    fn cued_layers_follow_the_narrations_words_once_they_are_known() {
        let said = "Plant the seed. Plant the seed in spring.";
        let hl = |n: u64, cue: &str, start: u64| json!({"id": format!("step-{n}-hl"), "kind": "shape", "x": 0.1, "y": 0.2, "width": 0.8, "height": 0.1,
            "fill": "#ffffff", "start_ms": start, "end_ms": start + 1500, "cue": cue});
        let tl = timeline(json!([{"id": "rows", "duration_ms": 9000, "narration": {"text": said, "voice": null},
            "layers": [hl(1, "Plant the seed.", 500), hl(2, "Plant the seed in spring.", 2000)]}]));
        let at = |r: &ResolvedTimeline| r.timeline.scenes[0].layers.iter().map(|l| (l.start_ms, l.end_ms)).collect::<Vec<_>>();
        // Synthesized, words not recognized yet: the layers keep their times (the preview's case).
        let mut m = speech(&[("rows", 6000, false)]);
        let r = resolve(&tl, &m);
        assert_eq!(at(&r), [(500, Some(2000)), (2000, Some(3500))]);
        // The words: the second sentence is said at 3.2 s.
        let w = |t: &str, a: u64| Word { text: t.into(), start_ms: a, end_ms: a + 300, joined: false };
        m.words.insert("generated/tts/rows.wav".into(), vec![w("Plant", 400), w("the", 800), w("seed.", 1200), w("Plant", 3200), w("the", 3600), w("seed", 4000), w("in", 4400), w("spring.", 4800)]);
        let r = resolve(&tl, &m);
        assert_eq!(at(&r), [(250, Some(3050)), (3050, Some(4550))]);
        assert!(!r.has_errors(), "{:?}", r.issues);
        // Words of something else: nothing moves, and an info note says why.
        m.words.insert("generated/tts/rows.wav".into(), vec![w("Hello", 0), w("there.", 500)]);
        let r = resolve(&tl, &m);
        assert_eq!(at(&r), [(500, Some(2000)), (2000, Some(3500))]);
        assert!(r.issues.iter().any(|i| i.code == "cue.kept" && i.severity == Severity::Info));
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
            {"id": "a", "duration_ms": 300_000, "text": "One", "narration": {"voice": null}},
            {"id": "b", "duration_ms": 290_000, "text": "Two", "narration": {"voice": null}}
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
        // Over it by a measurement: errors (the render stops there).
        let r = resolve(&tl, &speech(&[("a", 320_000, false)]));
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
            "timeline is 610300 ms; maximum is 600000 ms"
        );
        // Over it only by an estimate: warnings.
        let r = resolve(&tl, &speech(&[("a", 320_000, true)]));
        assert_eq!(
            cap(&r),
            vec![
                ("validation.too_long".into(), Severity::Warning, true),
                ("validation.too_many_frames".into(), Severity::Warning, true)
            ]
        );
        assert!(!r.has_errors(), "{:?}", r.issues);
        // A measured stretch already over, plus an estimate: still an error.
        let r = resolve(&tl, &speech(&[("a", 320_000, false), ("b", 95_000, true)]));
        assert!(cap(&r).iter().all(|c| c.1 == Severity::Error));
        // Saved lengths over the cap: an error with no measurement at all.
        let tl = timeline(json!([
            {"id": "a", "duration_ms": 450_000, "text": "One"},
            {"id": "b", "duration_ms": 160_000, "text": "Two"}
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
                "id": "a", "stored_ms": 3000, "base_ms": 3000, "policy_ms": 4300, "ms": 4300, "frames": 129,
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

    fn synced(scenes: serde_json::Value, music: serde_json::Value) -> VideoTimeline {
        let mut tl = timeline(scenes);
        tl.music = Some(serde_json::from_value(music).unwrap());
        tl
    }

    fn grid_beats(period: f64, file_ms: f64) -> Beats {
        let n = (file_ms / period) as usize;
        Beats {
            beats_ms: (0..n).map(|i| i as f64 * period).collect(),
            downbeat: 0,
            file_ms,
            confidence: 0.9,
        }
    }

    #[test]
    fn beat_sync_moves_cuts_and_user_subtitles_as_snap_cuts_does() {
        let mut tl = synced(
            json!([
                {"id": "a", "duration_ms": 1900, "text": "A"},
                {"id": "b", "duration_ms": 2000, "text": "B"},
                {"id": "c", "duration_ms": 2000, "text": "C"}
            ]),
            json!({"source": "m.m4a", "beat_sync": {"enabled": true}}),
        );
        tl.subtitles = vec![
            crate::model::SubtitleCue::new(100, 1_500, "first"),
            crate::model::SubtitleCue::new(1_900, 3_500, "second"),
        ];
        let m = Measurements {
            beats: Some(grid_beats(1_000.0, 20_000.0)),
            ..Measurements::default()
        };
        let r = resolve(&tl, &m);
        let mut today = tl.clone();
        let report = crate::beatsync::snap_to_beats(
            &mut today,
            &m.beats.as_ref().unwrap().beats_ms,
            0,
            20_000.0,
            &crate::model::BeatSync::default(),
            &[(0, String::new()), (0, String::new()), (0, String::new())],
        );
        assert_eq!(r.timeline.subtitles, today.subtitles);
        assert_eq!(
            (
                r.timeline.subtitles[1].start_ms,
                r.timeline.subtitles[1].end_ms
            ),
            (2_000, 3_600)
        );
        let snaps: Vec<_> = r.scenes.iter().map(|s| s.snapped.clone()).collect();
        assert!(snaps[0].is_none());
        for cut in &report.cuts {
            let s = snaps[cut.scene].as_ref().unwrap();
            assert_eq!(
                (s.from_frame, s.to_frame, s.beat_ms),
                (cut.from_frame, cut.to_frame, cut.beat_ms)
            );
        }
        assert_eq!(r.scenes[0].policy_ms, 1_900);
        assert_eq!(r.scenes[0].ms, 2_000);
        assert_eq!(
            r.total_frames,
            tl.total_frames(),
            "beat sync keeps the total"
        );
        assert!(!r.has_errors(), "{:?}", r.issues);
    }

    #[test]
    fn an_estimated_narration_holds_its_scene_like_a_measured_one() {
        let tl = synced(
            json!([
                {"id": "a", "duration_ms": 2100, "text": "A", "narration": {"voice": null}},
                {"id": "b", "duration_ms": 2000, "text": "B"}
            ]),
            json!({"source": "m.m4a", "beat_sync": {"enabled": true}}),
        );
        // Needs 1750 + 300 = 2050 ms; the beat at 1950 ms would leave 1950.
        let mut m = Measurements {
            beats: Some(Beats {
                beats_ms: vec![1_950.0],
                downbeat: 0,
                file_ms: 20_000.0,
                confidence: 0.9,
            }),
            ..Measurements::default()
        };
        for estimated in [false, true] {
            m.speech = speech(&[("a", 1_750, estimated)]).speech;
            m.audio_ms.clear();
            let r = resolve(&tl, &m);
            let s = r.scenes[1].snapped.as_ref().unwrap();
            assert!(!s.moved(), "estimated: {estimated}");
            assert!(
                s.reason
                    .as_deref()
                    .unwrap()
                    .contains("its narration needs (2050 ms)"),
                "{s:?}"
            );
            assert_eq!(r.estimated, estimated);
        }
    }

    #[test]
    fn a_hand_written_grid_needs_the_music_length() {
        let tl = synced(
            json!([
                {"id": "a", "duration_ms": 1900, "text": "A"},
                {"id": "b", "duration_ms": 2000, "text": "B"}
            ]),
            json!({"source": "m.m4a", "beats": {"bpm": 60, "offset_ms": 0}, "beat_sync": {"enabled": true}}),
        );
        let r = resolve(&tl, &Measurements::default());
        assert!(r.beats_pending && r.estimated);
        assert_eq!(r.scenes[1].ms, 2_000);
        let mut m = Measurements::default();
        m.audio_ms.insert("m.m4a".into(), 10_000);
        let r = resolve(&tl, &m);
        assert!(!r.beats_pending && !r.estimated);
        assert_eq!(r.scenes[1].snapped.as_ref().unwrap().beat_ms, Some(2_000.0));
        assert_eq!(r.scenes[0].ms, 2_000);
    }

    #[test]
    fn unmeasured_scene_audio_is_reported_once() {
        let tl = synced(
            json!([
                {"id": "a", "duration_ms": 2000, "text": "A", "audio": {"source": "rec.wav", "offset_ms": 0}},
                {"id": "b", "duration_ms": 2000, "text": "B"}
            ]),
            json!({"source": "m.m4a", "beat_sync": {"enabled": true}}),
        );
        let m = Measurements {
            beats: Some(grid_beats(500.0, 20_000.0)),
            ..Measurements::default()
        };
        let r = resolve(&tl, &m);
        let missing: Vec<_> = r
            .issues
            .iter()
            .filter(|i| i.code == "measure.missing")
            .collect();
        assert_eq!(missing.len(), 1, "{:?}", r.issues);
        assert_eq!(missing[0].scene.as_deref(), Some("a"));
    }

    #[test]
    fn variant_codes_are_snake_case() {
        assert_eq!(ValidationError::TooLong(1).variant_name(), "too_long");
        assert_eq!(ValidationError::NoScenes.variant_name(), "no_scenes");
        assert_eq!(
            ValidationError::ZeroDuration("x".into()).variant_name(),
            "zero_duration"
        );
    }
}
