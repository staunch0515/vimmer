//! Parity of `resolve` with the render's narration stretch as it was before `resolve` existed, on
//! the fixtures that stretch (`docs/P1-时间解析设计.md` C.1, "旁白拉长").
//!
//! The expectation is that rule written out again, as it stood in
//! `rust-core/crates/vimmer-scheduler/src/` (the stage, `narrate_scenes`, was removed in P1 step
//! 12, when `resolve` had replaced it; line numbers are those of that time):
//!
//! - `run.rs` `render_timeline_with`: templates are expanded (a 0 `duration_ms` takes the
//!   template default) and the timeline validated *before* `narrate_scenes` runs;
//! - `narrate.rs:128-150` `collect_jobs`: a scene is narrated when it has `narration`, no
//!   `audio`, and `Scene::spoken_text()` is `Some`;
//! - `narrate.rs:105-120` `narrate_scenes`: its audio becomes `{source: <file>, offset_ms: 0}`
//!   and `needed = speech_ms + TAIL_MS` (`TAIL_MS = 300`, `narrate.rs:26`); when
//!   `needed > duration_ms` the scene becomes `needed`, else it keeps `duration_ms`;
//! - frames: `Scene::duration_frames` (`(ms * fps + 500) / 1000`, `model.rs:296-298`).

use std::path::PathBuf;

use vimmer_dsl::{
    expand_templates, resolve_timeline, DurationMode, Measure, Measurements, VideoTimeline,
};

fn load(name: &str) -> VideoTimeline {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../fixtures")
        .join(name);
    let raw = std::fs::read_to_string(&path).expect("fixture readable");
    serde_json::from_str(&raw).expect("fixture parses")
}

/// Today's stretch, applied to an already expanded timeline (see the module docs).
fn todays_stretch(expanded: &VideoTimeline, speech_ms: &dyn Fn(usize) -> u64) -> Vec<(u64, bool)> {
    expanded
        .scenes
        .iter()
        .enumerate()
        .map(|(i, scene)| {
            let narrated =
                scene.narration.is_some() && scene.audio.is_none() && scene.spoken_text().is_some();
            if !narrated {
                return (scene.duration_ms, false);
            }
            let needed = speech_ms(i) + 300;
            let ms = if needed > scene.duration_ms {
                needed
            } else {
                scene.duration_ms
            };
            (ms, true)
        })
        .collect()
}

/// Several sets of fixed speech lengths per scene index: shorter than the scene, around the
/// tail boundary, and longer.
fn speech_sets(t: &VideoTimeline) -> Vec<Box<dyn Fn(usize) -> u64>> {
    let durations: Vec<u64> = t.scenes.iter().map(|s| s.duration_ms).collect();
    let d1 = durations.clone();
    let d2 = durations.clone();
    let d3 = durations;
    vec![
        Box::new(|_| 1_000),
        Box::new(move |i| d1[i].saturating_sub(300)), // speech + tail == scene: no stretch
        Box::new(move |i| d2[i].saturating_sub(299)), // one millisecond over
        Box::new(move |i| d3[i] + 1_234 + 17 * i as u64),
        Box::new(|i| 2_345 + 1_111 * i as u64),
    ]
}

fn check(name: &str) {
    let t = load(name);
    let mut expanded = t.clone();
    expand_templates(&mut expanded).expect("fixture templates expand");
    let mut stretched_somewhere = false;
    for speech_ms in speech_sets(&expanded) {
        let expected = todays_stretch(&expanded, &*speech_ms);
        let mut m = Measurements::default();
        for (i, scene) in t.scenes.iter().enumerate() {
            if expected[i].1 {
                m.speech.insert(
                    scene.id.clone(),
                    Measure {
                        ms: speech_ms(i),
                        estimated: false,
                        key: format!("key-{}", scene.id),
                        source: Some(format!("generated/tts/{}.wav", scene.id)),
                    },
                );
            }
        }
        let r = resolve_timeline(&t, &m);
        assert!(!r.has_errors(), "{name}: {:?}", r.issues);
        assert!(!r.estimated, "{name}");
        let mut start = 0u32;
        for (i, (want_ms, narrated)) in expected.iter().copied().enumerate() {
            let s = &r.scenes[i];
            let scene = &r.timeline.scenes[i];
            let want_frames = ((want_ms * u64::from(t.fps) + 500) / 1000) as u32;
            assert_eq!(s.ms, want_ms, "{name} scene {}", s.id);
            assert_eq!(scene.duration_ms, want_ms, "{name} scene {}", s.id);
            assert_eq!(s.frames, want_frames, "{name} scene {}", s.id);
            assert_eq!(s.start_frame, start, "{name} scene {}", s.id);
            assert_eq!(
                s.stored_ms, t.scenes[i].duration_ms,
                "{name} scene {}",
                s.id
            );
            start += want_frames;
            stretched_somewhere |= want_ms > t.scenes[i].duration_ms;
            if narrated {
                assert_eq!(s.mode, DurationMode::Speech);
                let audio = scene.audio.as_ref().expect("narration attached");
                assert_eq!(audio.source, format!("generated/tts/{}.wav", s.id));
                assert_eq!(audio.offset_ms, 0);
            } else {
                assert_eq!(s.mode, DurationMode::Fixed);
                assert_eq!(scene.audio, expanded.scenes[i].audio);
            }
        }
        assert_eq!(r.total_frames, start, "{name}");
        // Everything but lengths and the attached audio is the expanded timeline, unchanged.
        let mut same = r.timeline.clone();
        for (a, b) in same.scenes.iter_mut().zip(&expanded.scenes) {
            a.duration_ms = b.duration_ms;
            a.audio = b.audio.clone();
        }
        assert_eq!(same, expanded, "{name}");
    }
    assert!(
        stretched_somewhere,
        "{name}: the speech sets should stretch some scene"
    );
    assert!(
        expanded.scenes.iter().any(|s| s.narration.is_some()),
        "{name} has narrated scenes"
    );
}

#[test]
fn spoken_lines_demo() {
    check("spoken-lines-demo.json");
}

#[test]
fn music_ducking() {
    check("music-ducking.json");
}

#[test]
fn word_subtitles_demo() {
    check("word-subtitles-demo.json");
}

#[test]
fn word_subtitles_cross_scene() {
    check("word-subtitles-cross-scene.json");
}
