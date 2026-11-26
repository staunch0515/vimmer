//! The check on the time the render will use (`docs/P1-时间解析设计.md` C.1 step 6).
//!
//! The caller resolves the timeline (`vimmer_scheduler::resolve_without_render`: `Fast`, or
//! `Strict` for `--synth`) and hands the [`ResolvedTimeline`] in through
//! [`crate::CheckOptions::resolved`]; this crate does not measure or resolve itself. The checks
//! that need a scene's final length then read it from here instead of estimating it again:
//! narration that stretches a scene (`timing`), text page windows (`pages`, `text`), clips that
//! freeze (`video`), the expected length of a rendered file (`rendered`) and the cuts on the beat
//! (`sfx`). Without a resolved timeline every check works as before.
//!
//! What `resolve` reports itself is not reported twice: [`import_issues`] adds only the issues the
//! checks have no finding for (the table is in `docs/P1-第6步-报告.md`).

use std::collections::BTreeSet;

use vimmer_dsl::resolve::{ClipFit, ResolvedScene, ResolvedTimeline, Severity as RSeverity};
use vimmer_dsl::{validate, VideoTimeline};

use crate::{scene_starts_ms, Finding, Severity, Suggestion};

/// `resolved` when it is the resolution of `timeline` (same scenes, in the same order), else
/// `None`: a resolution of some other timeline is ignored and the checks run as before.
pub(crate) fn aligned<'a>(
    timeline: &VideoTimeline,
    resolved: Option<&'a ResolvedTimeline>,
) -> Option<&'a ResolvedTimeline> {
    let r = resolved?;
    let same = r.scenes.len() == timeline.scenes.len()
        && r.timeline.scenes.len() == timeline.scenes.len()
        && r.scenes
            .iter()
            .zip(&timeline.scenes)
            .all(|(a, b)| a.id == b.id)
        && r.timeline.fps == timeline.fps;
    same.then_some(r)
}

/// The resolved fit of the background clip (`layer: None`) or of video layer `layer` of scene
/// `scene`.
pub(crate) fn clip_fit<'a>(
    r: &'a ResolvedTimeline,
    scene: usize,
    layer: Option<&str>,
) -> Option<&'a ClipFit> {
    let s = r.scenes.get(scene)?;
    match layer {
        None => s.clip.as_ref(),
        Some(id) => s
            .layer_clips
            .iter()
            .find(|c| c.layer.as_deref() == Some(id)),
    }
}

/// The note a finding gets when the length it rests on is an estimate.
pub(crate) fn estimate_note(s: &ResolvedScene) -> &'static str {
    if s.estimated {
        "; the scene length is estimated (its narration is not synthesized yet; run with --synth to measure)"
    } else {
        ""
    }
}

/// Milliseconds of `frames` at `fps`, rounded.
pub(crate) fn frames_ms(frames: u64, fps: u32) -> u64 {
    let fps = u64::from(fps.max(1));
    (frames * 1000 + fps / 2) / fps
}

/// The snake-case name of a validation error's variant, as `resolve` codes it
/// (`validation.<name>`).
fn variant_name(e: &vimmer_dsl::ValidationError) -> String {
    let debug = format!("{e:?}");
    let mut out = String::new();
    for (i, c) in debug
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .enumerate()
    {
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

/// Validation problems `timing::validation` reports in more detail elsewhere (`subtitle.*`).
const DETAILED: [&str; 3] = [
    "subtitle_out_of_range",
    "word_out_of_cue",
    "words_not_monotonic",
];

/// The issues of `r` that no check reports, as findings (see the module docs):
///
/// * `validation.*`: model errors of the *resolved* timeline that the saved one does not have
///   (a stretch or a cut move made it invalid, or it is over the length cap only once
///   narration stretches it). Same code as the saved timeline's errors, `dsl.invalid`; an
///   over-the-cap length that rests on an estimate is `dsl.too_long_estimated` (warning).
/// * `clip.trim_past_end`: a clip's `trim_end_ms` past the end of its file (the render cuts it
///   there and warns).
///
/// Every other issue has a finding of its own here and is left out.
pub(crate) fn import_issues(timeline: &VideoTimeline, r: &ResolvedTimeline) -> Vec<Finding> {
    let starts = scene_starts_ms(timeline);
    let start_of = |id: Option<&str>| {
        id.and_then(|id| timeline.scenes.iter().position(|s| s.id == id))
            .map(|i| starts[i])
    };
    // What the saved timeline's validation (`dsl.invalid`) already says, by variant and scene.
    let known: BTreeSet<(String, Option<String>)> = match validate(timeline) {
        Ok(()) => BTreeSet::new(),
        Err(errors) => errors
            .iter()
            .map(|e| {
                let issue_scene = scene_of(&e.to_string(), timeline);
                (variant_name(e), issue_scene)
            })
            .collect(),
    };
    // Over the cap in ms and in frames is one problem: say it once.
    let too_long = r.issues.iter().any(|i| i.code == "validation.too_long");
    let mut out = Vec::new();
    for issue in &r.issues {
        let finding = if let Some(variant) = issue.code.strip_prefix("validation.") {
            if DETAILED.contains(&variant) || (variant == "too_many_frames" && too_long) {
                continue;
            }
            let key = (variant.to_string(), issue.scene.clone());
            let loose = (variant.to_string(), scene_of(&issue.message, timeline));
            if known.contains(&key) || known.contains(&loose) {
                continue;
            }
            if issue.severity == RSeverity::Error {
                Finding::new(
                    Severity::Error,
                    "dsl.invalid",
                    format!(
                        "the timeline as the render resolves it (narration stretched, cuts on the beat) is invalid and will not render: {}",
                        issue.message
                    ),
                    Suggestion::text("fix the field named in the message"),
                )
            } else {
                Finding::new(
                    Severity::Warning,
                    "dsl.too_long_estimated",
                    format!(
                        "the timeline may not render once its narration stretches it: {}",
                        issue.message
                    ),
                    Suggestion::text(
                        "shorten the narration or the scenes (run with --synth to measure)",
                    ),
                )
            }
        } else if issue.code == "clip.trim_past_end" {
            Finding::new(
                Severity::Warning,
                "clip.trim_past_end",
                issue.message.clone(),
                Suggestion::text("set trim_end_ms within the file"),
            )
        } else {
            continue;
        };
        let mut finding = finding;
        if let Some(id) = &issue.scene {
            finding = finding.scene(id);
        }
        if let Some(at) = start_of(issue.scene.as_deref()) {
            finding = finding.at(at);
        }
        out.push(finding);
    }
    out
}

/// The scene a validation message names (`scene `id` …`), when it is one of `timeline`'s.
fn scene_of(message: &str, timeline: &VideoTimeline) -> Option<String> {
    let rest = message.strip_prefix("scene `")?;
    let id = rest.split_once('`')?.0;
    timeline
        .scenes
        .iter()
        .any(|s| s.id == id)
        .then(|| id.to_string())
}
