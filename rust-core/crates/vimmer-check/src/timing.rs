//! Durations: DSL validation, audio offsets, subtitle cue timing, transitions, and narration
//! that will not fit its scene.
//!
//! * Cue shorter than [`MIN_CUE_MS`] (833 ms, Netflix's 5/6 s minimum): warning. Shorter than
//!   [`CUE_FADE_MS`] (400 ms): error, since the renderer's 6-frame fade-in and fade-out never let
//!   the cue reach full opacity.
//! * Overlapping cues: the renderer shows only the first matching cue, so the overlapped part of
//!   the later cue is hidden. Warning; error when a cue is hidden completely.
//! * A transition longer than the previous scene: warning (the held last frame shows longer than
//!   that scene did). Longer than its own scene is a validation error.
//! * Narration estimate: the shared estimator ([`vimmer_media::estimate_speech_ms`]), fitted on
//!   the default `say` and Kokoro voices per language (`vimmer-media/calibration/`), for the engine
//!   the render will use ([`crate::CheckOptions::tts`]), plus the speech tail `resolve` adds
//!   ([`SPEECH_TAIL_MS`]). On the calibration corpus it is within about 20% per sentence, and
//!   other voices differ more, so a scene is flagged (warning) only when even a 20% faster voice
//!   would not fit, and as info when only the plain estimate does not. With a resolved timeline
//!   (`CheckOptions::resolved`) the speech is the resolution's: measured whenever the narration is
//!   in the render's cache, else `measure`'s estimate, reported as an estimate as above;
//!   `vimmer check --synth` resolves `Strict`, so every narration is measured.

use serde_json::json;
use vimmer_dsl::resolve::{DriverKind, ResolvedTimeline, SPEECH_TAIL_MS};
use vimmer_dsl::{validate, ValidationError, VideoTimeline};
use vimmer_media::{SpeechLang, TtsEngine};

use crate::text::Lang;
use crate::{cue_path, scene_path, scene_starts_ms, Finding, Severity, Suggestion};

pub const MIN_CUE_MS: u64 = 833;
pub const CUE_FADE_MS: u64 = 400;
/// Narration speed margin (see the module docs).
pub const NARRATION_MARGIN: f64 = 0.80;

/// DSL validation errors, except those the checks below report in more detail.
pub fn validation(timeline: &VideoTimeline) -> Vec<Finding> {
    let Err(errors) = validate(timeline) else {
        return Vec::new();
    };
    errors
        .into_iter()
        .filter(|e| {
            !matches!(
                e,
                ValidationError::SubtitleOutOfRange { .. }
                    | ValidationError::WordOutOfCue { .. }
                    | ValidationError::WordsNotMonotonic { .. }
            )
        })
        .map(|e| {
            Finding::new(
                Severity::Error,
                "dsl.invalid",
                format!("the timeline is invalid and will not render: {e}"),
                Suggestion::text("fix the field named in the message"),
            )
        })
        .collect()
}

pub fn check(timeline: &VideoTimeline) -> Vec<Finding> {
    let mut out = Vec::new();
    let starts = scene_starts_ms(timeline);
    let total = timeline.total_duration_ms();

    for (i, scene) in timeline.scenes.iter().enumerate() {
        if let Some(audio) = &scene.audio {
            if audio.offset_ms >= scene.duration_ms && scene.duration_ms > 0 {
                out.push(
                    Finding::new(
                        Severity::Error,
                        "audio.offset_past_end",
                        format!(
                            "audio starts {} ms into a {} ms scene, so it never plays",
                            audio.offset_ms, scene.duration_ms
                        ),
                        Suggestion::set(
                            "start the audio with the scene",
                            scene_path(i, "audio/offset_ms"),
                            json!(0),
                        ),
                    )
                    .scene(&scene.id)
                    .at(starts[i]),
                );
            }
            if scene.narration.is_some() {
                out.push(
                    Finding::new(
                        Severity::Info,
                        "audio.narration_ignored",
                        "the scene has both audio and narration; the audio plays and no narration is synthesized",
                        Suggestion::set("drop the narration setting", scene_path(i, "narration"), serde_json::Value::Null),
                    )
                    .scene(&scene.id)
                    .at(starts[i]),
                );
            }
        }
        if i > 0 {
            if let Some(t) = scene.transition_in {
                let prev = &timeline.scenes[i - 1];
                if t.duration_ms > prev.duration_ms {
                    let fixed = (prev.duration_ms.min(scene.duration_ms) / 2).max(1);
                    out.push(
                        Finding::new(
                            Severity::Warning,
                            "transition.too_long",
                            format!(
                                "transition is {} ms, longer than the previous scene `{}` ({} ms)",
                                t.duration_ms, prev.id, prev.duration_ms
                            ),
                            Suggestion::set(
                                format!("shorten the transition to {fixed} ms"),
                                scene_path(i, "transition_in/duration_ms"),
                                json!(fixed),
                            ),
                        )
                        .scene(&scene.id)
                        .at(starts[i]),
                    );
                }
            }
        }
    }

    for (i, cue) in timeline.subtitles.iter().enumerate() {
        if cue.start_ms >= cue.end_ms {
            continue; // validation error
        }
        if cue.start_ms >= total {
            out.push(
                Finding::new(
                    Severity::Error,
                    "subtitle.outside_timeline",
                    format!(
                        "cue starts at {} ms, after the video ends at {total} ms; it never shows",
                        cue.start_ms
                    ),
                    Suggestion::text(format!(
                        "remove subtitles[{i}] or move it before {total} ms"
                    )),
                )
                .cue(i)
                .at(cue.start_ms),
            );
            continue;
        } else if cue.end_ms > total {
            out.push(
                Finding::new(
                    Severity::Error,
                    "subtitle.outside_timeline",
                    format!("cue ends at {} ms, after the video ends at {total} ms (the timeline does not validate)", cue.end_ms),
                    Suggestion::set(format!("end the cue at {total} ms"), cue_path(i, "end_ms"), json!(total)),
                )
                .cue(i)
                .at(cue.start_ms),
            );
        }

        let dur = cue.end_ms - cue.start_ms;
        if dur < MIN_CUE_MS {
            let next_start = timeline.subtitles.get(i + 1).map_or(total, |n| n.start_ms);
            let end = (cue.start_ms + MIN_CUE_MS).min(total);
            let suggestion = if end <= next_start && end > cue.end_ms {
                Suggestion::set(
                    format!("end the cue at {end} ms"),
                    cue_path(i, "end_ms"),
                    json!(end),
                )
            } else {
                Suggestion::text("merge the cue with a neighbour")
            };
            out.push(
                Finding::new(
                    if dur < CUE_FADE_MS {
                        Severity::Error
                    } else {
                        Severity::Warning
                    },
                    "subtitle.too_short",
                    format!(
                        "cue shows for {dur} ms; under {MIN_CUE_MS} ms it is hard to read{}",
                        if dur < CUE_FADE_MS {
                            ", and under 400 ms it never fades fully in"
                        } else {
                            ""
                        }
                    ),
                    suggestion,
                )
                .cue(i)
                .at(cue.start_ms),
            );
        }

        if let Some(next) = timeline.subtitles.get(i + 1) {
            if next.start_ms < cue.end_ms && next.start_ms >= cue.start_ms {
                let hidden_completely = next.end_ms <= cue.end_ms;
                out.push(
                    Finding::new(
                        if hidden_completely { Severity::Error } else { Severity::Warning },
                        "subtitle.overlap",
                        format!(
                            "cue overlaps the next cue by {} ms; the renderer shows only one cue at a time, so the next one is hidden {}",
                            cue.end_ms.min(next.end_ms) - next.start_ms,
                            if hidden_completely { "completely" } else { "until this one ends" }
                        ),
                        Suggestion::set(
                            format!("end this cue at {} ms", next.start_ms),
                            cue_path(i, "end_ms"),
                            json!(next.start_ms),
                        ),
                    )
                    .cue(i)
                    .at(next.start_ms),
                );
            } else if next.start_ms < cue.start_ms {
                out.push(
                    Finding::new(
                        Severity::Warning,
                        "subtitle.out_of_order",
                        format!(
                            "the next cue starts earlier ({} ms) than this one",
                            next.start_ms
                        ),
                        Suggestion::text("sort the subtitles by start_ms"),
                    )
                    .cue(i)
                    .at(cue.start_ms),
                );
            }
        }

        let mut prev_end = cue.start_ms;
        for (w, word) in cue.words.iter().enumerate() {
            let outside = word.start_ms < cue.start_ms
                || word.end_ms > cue.end_ms
                || word.end_ms < word.start_ms;
            let unordered = word.start_ms < prev_end && w > 0;
            if outside || unordered {
                out.push(
                    Finding::new(
                        Severity::Error,
                        if outside {
                            "subtitle.word_outside_cue"
                        } else {
                            "subtitle.words_out_of_order"
                        },
                        format!(
                            "word {w} `{}` ({}..{} ms) {} (the timeline does not validate)",
                            word.text.trim(),
                            word.start_ms,
                            word.end_ms,
                            if outside {
                                format!(
                                    "lies outside its cue ({}..{} ms)",
                                    cue.start_ms, cue.end_ms
                                )
                            } else {
                                "starts before the previous word ends".to_string()
                            }
                        ),
                        Suggestion::set(
                            "drop the word timing; the next render times the cue again",
                            cue_path(i, "words"),
                            json!([]),
                        ),
                    )
                    .cue(i)
                    .at(word.start_ms),
                );
                break;
            }
            prev_end = word.end_ms;
        }
    }
    out
}

/// Estimated speech length in ms (without the tail) of `text` read by `engine`: the shared
/// estimator [`vimmer_media::estimate_speech_ms`], in the language the engine reads it.
pub fn estimate_speech_ms(text: &str, engine: TtsEngine) -> u64 {
    vimmer_media::estimate_speech_ms(text, SpeechLang::of(text), engine)
}

/// Scenes whose narration is synthesized at render time, with what it says (the spoken line,
/// else the scene text).
fn narrated(timeline: &VideoTimeline) -> impl Iterator<Item = (usize, &vimmer_dsl::Scene, &str)> {
    timeline.scenes.iter().enumerate().filter_map(|(i, s)| {
        let text = s.spoken_text()?;
        s.audio.is_none().then_some((i, s, text))
    })
}

/// The voice a narrated scene names, if any.
fn voice_of(scene: &vimmer_dsl::Scene) -> Option<&str> {
    scene.narration.as_ref().and_then(|n| n.voice.as_deref())
}

/// What is known about how long a scene's narration is.
enum Said {
    /// Measured (synthesized) speech, without the tail.
    Measured(u64),
    /// Estimated speech, without the tail, for the engine that will speak it.
    Estimated { speech: u64, engine: TtsEngine },
}

/// The estimate of scene `scene`'s narration without a resolution: the shared estimator (the one
/// `measure` estimates with), for the engine that will speak it (a `say` voice keeps `say` under
/// Kokoro). Kept for checks without a resolution (`vimmer check` without a public dir, or a
/// resolution that failed; see `CheckOptions::resolved`), and for a scene the resolution has no
/// speech for.
fn estimated(scene: &vimmer_dsl::Scene, text: &str, engine: TtsEngine) -> Said {
    let engine = vimmer_media::engine_for_voice(engine, voice_of(scene));
    Said::Estimated {
        speech: estimate_speech_ms(text, engine),
        engine,
    }
}

/// Narration longer than its scene, estimated (no resolution: nothing is measured).
pub fn narration(timeline: &VideoTimeline, engine: TtsEngine) -> Vec<Finding> {
    narration_with(timeline, |_, scene, text| estimated(scene, text, engine))
}

/// [`narration`] on the resolved time: each narrated scene's speech is the resolution's driver
/// (measured when the narration is in the cache or `--synth` made it, else `measure`'s estimate,
/// marked as such). A scene the resolution has no speech for is estimated as before.
pub fn narration_resolved(
    timeline: &VideoTimeline,
    resolved: &ResolvedTimeline,
    engine: TtsEngine,
) -> Vec<Finding> {
    narration_with(timeline, |i, scene, text| {
        let driver = resolved
            .scenes
            .get(i)
            .and_then(|s| s.driver.as_ref())
            .filter(|d| d.kind == DriverKind::Speech);
        match driver {
            Some(d) if !d.estimated => Said::Measured(d.ms.saturating_sub(SPEECH_TAIL_MS)),
            Some(d) => Said::Estimated {
                speech: d.ms.saturating_sub(SPEECH_TAIL_MS),
                // The key is `engine:voice:digest` (`vimmer_scheduler::speech_key`).
                engine: d
                    .key
                    .split(':')
                    .next()
                    .and_then(TtsEngine::parse)
                    .unwrap_or_else(|| vimmer_media::engine_for_voice(engine, voice_of(scene))),
            },
            None => estimated(scene, text, engine),
        }
    })
}

fn narration_with(
    timeline: &VideoTimeline,
    said: impl Fn(usize, &vimmer_dsl::Scene, &str) -> Said,
) -> Vec<Finding> {
    let mut out = Vec::new();
    let starts = scene_starts_ms(timeline);
    let has_cues = !timeline.subtitles.is_empty();
    for (i, scene, text) in narrated(timeline) {
        let shift_note = |extra: u64| {
            if has_cues && i + 1 < timeline.scenes.len() {
                format!("; later scenes start {extra} ms later but subtitle cues keep their times, so cues after it drift")
            } else {
                String::new()
            }
        };
        let (speech, engine) = match said(i, scene, text) {
            Said::Measured(speech) => {
                let needed = speech + SPEECH_TAIL_MS;
                if needed > scene.duration_ms {
                    out.push(
                        Finding::new(
                            Severity::Warning,
                            "narration.too_long",
                            format!(
                                "measured narration is {speech} ms (+{SPEECH_TAIL_MS} ms tail): the render stretches the scene from {} to {needed} ms{}",
                                scene.duration_ms,
                                shift_note(needed - scene.duration_ms)
                            ),
                            Suggestion::set(format!("set the scene to {needed} ms"), scene_path(i, "duration_ms"), json!(needed)),
                        )
                        .scene(&scene.id)
                        .at(starts[i]),
                    );
                }
                continue;
            }
            Said::Estimated { speech, engine } => (speech, engine),
        };
        let nominal = speech + SPEECH_TAIL_MS;
        let optimistic = (speech as f64 * NARRATION_MARGIN) as u64 + SPEECH_TAIL_MS;
        if nominal <= scene.duration_ms {
            continue;
        }
        let needed = nominal.div_ceil(100) * 100;
        out.push(
            Finding::new(
                if optimistic > scene.duration_ms { Severity::Warning } else { Severity::Info },
                "narration.too_long",
                format!(
                    "narration is estimated at about {nominal} ms for a {} ms scene ({}, {}); the render would stretch the scene{}",
                    scene.duration_ms,
                    Lang::of(text).code(),
                    engine.as_str(),
                    shift_note(nominal - scene.duration_ms)
                ),
                Suggestion::set(
                    format!("set the scene to about {needed} ms (run with --synth to measure)"),
                    scene_path(i, "duration_ms"),
                    json!(needed),
                ),
            )
            .scene(&scene.id)
            .at(starts[i]),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn each_scene_is_estimated_with_the_engine_that_speaks_it() {
        let t: VideoTimeline = serde_json::from_value(serde_json::json!({
            "fps": 30, "resolution": {"width": 1920, "height": 1080},
            "scenes": [
                {"id": "auto", "duration_ms": 500, "text": "This sentence is far too long for half a second.", "narration": {"voice": null}},
                {"id": "old", "duration_ms": 500, "text": "This sentence is far too long for half a second.", "narration": {"voice": "Samantha"}}
            ]
        }))
        .unwrap();
        let f = narration(&t, TtsEngine::Kokoro);
        assert_eq!(f.len(), 2);
        assert!(f[0].message.contains(", kokoro)"), "{}", f[0].message);
        assert!(f[1].message.contains(", say)"), "an old say voice keeps say: {}", f[1].message);
        let f = narration(&t, TtsEngine::Say);
        assert!(f.iter().all(|x| x.message.contains(", say)")));
    }

    use super::*;

    #[test]
    fn estimates_use_the_shared_estimator_in_the_language_of_the_text() {
        for (text, lang) in [
            ("西安钟楼，始建于明代。", SpeechLang::Zh),
            ("こんにちは、世界。", SpeechLang::Ja),
            ("The quick brown fox", SpeechLang::En),
        ] {
            for engine in [TtsEngine::Say, TtsEngine::Kokoro] {
                assert_eq!(
                    estimate_speech_ms(text, engine),
                    vimmer_media::estimate_speech_ms(text, lang, engine)
                );
            }
        }
        // Kokoro reads short text more slowly than `say` (its lead-in is longer).
        assert!(
            estimate_speech_ms("你好。", TtsEngine::Kokoro)
                > estimate_speech_ms("你好。", TtsEngine::Say)
        );
    }
}
