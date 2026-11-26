//! Parity of `resolve`'s beat sync, text page timing and clip planning with today's render, on
//! the fixtures of `docs/P1-时间解析设计.md` C.1 ("拉长 + 踩点", "分页", "片段适配", plus the
//! step-0 fixture `video-narration-demo`).
//!
//! The scheduler cannot be called from here. Two kinds of expectation instead:
//!
//! 1. **The render's own output**: the golden files of step 0
//!    (`vimmer-scheduler/tests/golden/<fixture>/plan.json` and `chunk-000.json`) were produced by
//!    the real pipeline (`run.rs` `plan_render`) with fixed fakes. `resolve` gets the same fixed
//!    values as measurements (the fakes of `vimmer-scheduler/tests/golden.rs`, repeated below),
//!    and must give the same scene lengths, frames, start frames, text pages, beat-sync log lines
//!    and normalized clips.
//! 2. **Today's rule, written out**: the order of `run.rs` `plan_render` (expand → validate →
//!    `narrate_scenes` → `apply_beat_sync` → … → `add_text_pages` → … → `preprocess_videos`) with
//!    the functions those stages call, which now live in this crate (`snap_to_beats`,
//!    `sound_need`, `resolve_text_pages`, `plan_clip_timing`); `resolve` must give the same snap
//!    record, pages and clip plans.
//!
//! The scheduler's unit tests (`vimmer-scheduler/src/{beatsync,pages,video}.rs`) also run the
//! scheduler's async stages themselves against `resolve`.

use std::collections::HashMap;
use std::path::PathBuf;

use serde_json::Value;
use vimmer_dsl::beatsync::TTS_DIR_PREFIX;
use vimmer_dsl::clip_plan::{normalized_clip, occurrence_clip};
use vimmer_dsl::page_timing::resolve_text_pages;
use vimmer_dsl::{
    clip_occurrences, expand_templates, manual_beats, plan_clip_timing, resolve_music_pick,
    resolve_timeline, snap_to_beats, sound_need, will_be_narrated, AudioMapping, Beats, ClipFacts,
    CutSnap, FitTime, Measure, Measurements, MusicLibrary, ResolvedTimeline, SnapReport,
    VideoTimeline, Word, SPEECH_TAIL_MS,
};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn public() -> PathBuf {
    repo().join("remotion-renderer/public")
}

fn load(name: &str) -> VideoTimeline {
    let raw = std::fs::read_to_string(repo().join("fixtures").join(format!("{name}.json")))
        .expect("fixture readable");
    serde_json::from_str(&raw).expect("fixture parses")
}

fn golden(name: &str, file: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../vimmer-scheduler/tests/golden")
        .join(name)
        .join(file);
    serde_json::from_str(&std::fs::read_to_string(path).expect("golden file")).unwrap()
}

// ---- the golden fakes (`vimmer-scheduler/tests/golden.rs`) ------------------------------------

/// `FakeSpeech`: 900 ms + 70 per character of the spoken text, unless the fixture says otherwise
/// (`FIXTURES[..].speech_ms`).
fn speech_ms(name: &str, id: &str, text: &str) -> u64 {
    let overrides: &[(&str, &str, u64)] = &[("beats-sfx-demo", "narrated", 3_400)];
    overrides
        .iter()
        .find(|(f, s, _)| *f == name && *s == id)
        .map(|o| o.2)
        .unwrap_or(900 + 70 * text.chars().count() as u64)
}

/// `ASSET_MS`: the music files the fixtures use.
const ASSET_MS: &[(&str, u64)] = &[
    ("assets/pad-loop.m4a", 8_000),
    ("assets/music/beat-120bpm.m4a", 20_000),
    ("assets/music/library/happy-clappy-loop.m4a", 17_441),
];

/// `FAKE_FFPROBE`: clip lengths and whether they have sound.
const CLIPS: &[(&str, u64, bool)] = &[
    ("assets/clips/counter-6s.mp4", 6_000, false),
    ("assets/clips/gradients-2s.mp4", 2_000, false),
    ("assets/clips/life-tone-4s.mp4", 4_000, true),
    ("assets/clips/pip-cellauto-2s.webm", 2_000, false),
];

/// The prefilled beat cache: a beat every 470 ms from 120 ms, downbeat 0, confidence 0.9.
fn fake_beats(file_ms: u64) -> Beats {
    let mut beats = Vec::new();
    let mut t = 120.0;
    while t < file_ms as f64 {
        beats.push(t);
        t += 470.0;
    }
    Beats {
        beats_ms: beats,
        downbeat: 0,
        file_ms: file_ms as f64,
        confidence: 0.9,
    }
}

fn tts_path(id: &str) -> String {
    format!("{TTS_DIR_PREFIX}{id}.wav")
}

/// `FAKE_WHISPER` + alignment: the words of the spoken text spread evenly over the clip
/// (`from = i * ms / n`, `to = (i + 1) * ms / n`), relative to the clip start.
fn fake_words(text: &str, ms: u64) -> Vec<Word> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let n = words.len() as u64;
    words
        .iter()
        .enumerate()
        .map(|(i, w)| Word {
            text: w.to_string(),
            start_ms: i as u64 * ms / n,
            end_ms: (i as u64 + 1) * ms / n,
            joined: false,
        })
        .collect()
}

/// A music pick becomes a file as `run.rs` `resolve_music` does it (before anything is measured).
fn prepared(name: &str) -> VideoTimeline {
    let mut tl = load(name);
    if tl.music.as_ref().is_some_and(|m| m.pick.is_some()) {
        let (library, _) = MusicLibrary::load(&public()).unwrap();
        resolve_music_pick(&mut tl, &library).unwrap();
    }
    tl
}

/// What `measure` would hand `resolve` for a fixture, with the golden fakes. `words`: recognized
/// narration of paged scenes (the golden run has whisper).
fn measurements(name: &str, tl: &VideoTimeline, words: bool) -> Measurements {
    let mut m = Measurements::default();
    for scene in &tl.scenes {
        if !will_be_narrated(scene) {
            continue;
        }
        let text = scene.spoken_text().unwrap();
        let ms = speech_ms(name, &scene.id, text);
        let source = tts_path(&scene.id);
        if words {
            m.words.insert(source.clone(), fake_words(text, ms));
        }
        m.speech.insert(
            scene.id.clone(),
            Measure {
                ms,
                estimated: false,
                key: format!("fake-{}", scene.id),
                source: Some(source),
            },
        );
    }
    for &(p, ms) in ASSET_MS {
        m.audio_ms.insert(p.into(), ms);
    }
    for &(p, ms, has_audio) in CLIPS {
        m.clips.insert(
            p.into(),
            ClipFacts {
                duration_ms: ms,
                has_audio,
            },
        );
    }
    if let Some(music) = &tl.music {
        if music.beat_sync_on().is_some() && music.beats.is_none() {
            m.beats = Some(fake_beats(m.audio_ms[music.source_path()]));
        }
    }
    m
}

/// Scene lengths, frames, start frames and text pages equal the golden `plan.json`.
fn assert_matches_golden(name: &str, r: &ResolvedTimeline) {
    let plan = golden(name, "plan.json");
    assert_eq!(
        u64::from(r.total_frames),
        plan["total_frames"].as_u64().unwrap(),
        "{name}: total frames"
    );
    let scenes = plan["scenes"].as_array().unwrap();
    assert_eq!(scenes.len(), r.scenes.len(), "{name}");
    for ((want, got), scene) in scenes.iter().zip(&r.scenes).zip(&r.timeline.scenes) {
        let id = want["id"].as_str().unwrap();
        assert_eq!(got.id, id, "{name}");
        assert_eq!(
            got.ms,
            want["final_ms"].as_u64().unwrap(),
            "{name}/{id}: ms"
        );
        assert_eq!(scene.duration_ms, got.ms, "{name}/{id}");
        assert_eq!(
            u64::from(got.frames),
            want["frames"].as_u64().unwrap(),
            "{name}/{id}: frames"
        );
        assert_eq!(
            u64::from(got.start_frame),
            want["start_frame"].as_u64().unwrap(),
            "{name}/{id}: start"
        );
        let pages: Vec<(u64, String)> = scene
            .text_pages
            .iter()
            .map(|p| (p.start_ms, p.text.clone()))
            .collect();
        let want_pages: Vec<(u64, String)> = want["text_pages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| (p[0].as_u64().unwrap(), p[1].as_str().unwrap().to_string()))
            .collect();
        assert_eq!(pages, want_pages, "{name}/{id}: text pages");
        assert_eq!(
            scene.audio.is_some(),
            !want["audio"].is_null(),
            "{name}/{id}: audio"
        );
    }
}

fn messages<'a>(r: &'a ResolvedTimeline, code: &str) -> Vec<&'a str> {
    r.issues
        .iter()
        .filter(|i| i.code == code)
        .map(|i| i.message.as_str())
        .collect()
}

/// The snap record of `r` as the render's report, for its log lines.
fn report_of(r: &ResolvedTimeline) -> SnapReport {
    SnapReport {
        cuts: r
            .scenes
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let snap = s.snapped.as_ref()?;
                Some(CutSnap {
                    scene: i,
                    scene_id: s.id.clone(),
                    from_frame: snap.from_frame,
                    to_frame: snap.to_frame,
                    beat_ms: snap.beat_ms,
                    reason: snap.reason.clone(),
                })
            })
            .collect(),
    }
}

/// Today's render up to beat sync, by the rule (see the module docs): expand, stretch and attach
/// the narration (`narrate.rs:108-124`), then `apply_beat_sync` (`beatsync.rs`): needs from the
/// probed scene audio and `freeze` clip (`scene_needs`), the grid from the cache or the
/// hand-written beats, `snap_to_beats`.
fn todays_beat_sync(
    name: &str,
    tl: &VideoTimeline,
    m: &Measurements,
) -> (VideoTimeline, SnapReport) {
    let mut t = tl.clone();
    expand_templates(&mut t).unwrap();
    for scene in &mut t.scenes {
        if !will_be_narrated(scene) {
            continue;
        }
        let ms = speech_ms(name, &scene.id, scene.spoken_text().unwrap());
        scene.audio = Some(AudioMapping {
            source: tts_path(&scene.id),
            offset_ms: 0,
        });
        scene.duration_ms = scene.duration_ms.max(ms + SPEECH_TAIL_MS);
    }
    let music = t.music.clone().unwrap();
    let sync = *music.beat_sync_on().unwrap();
    let (beats, downbeat, file_ms) = match &music.beats {
        Some(grid) => {
            let file_ms = m.audio_ms[music.source_path()] as f64;
            (manual_beats(grid, file_ms), 0, file_ms)
        }
        None => {
            let b = m.beats.clone().unwrap();
            (b.beats_ms, b.downbeat, b.file_ms)
        }
    };
    let needs: Vec<(u64, String)> = t
        .scenes
        .iter()
        .map(|s| {
            let audio = s.audio.as_ref().map(|a| {
                m.audio_ms
                    .get(&a.source)
                    .copied()
                    .unwrap_or_else(|| m.speech[&s.id].ms)
            });
            let clip = s
                .video
                .as_ref()
                .filter(|c| c.fit_time == FitTime::Freeze)
                .map(|c| m.clips[&c.src].duration_ms);
            sound_need(s, audio, clip)
        })
        .collect();
    let report = snap_to_beats(&mut t, &beats, downbeat, file_ms, &sync, &needs);
    (t, report)
}

#[test]
fn beat_sync_fixtures_match_the_render() {
    for name in ["beats-sfx-demo", "mood-music-demo"] {
        let tl = prepared(name);
        let m = measurements(name, &tl, false);
        let r = resolve_timeline(&tl, &m);
        assert!(!r.has_errors(), "{name}: {:?}", r.issues);
        assert!(!r.beats_pending && !r.estimated, "{name}");
        assert_matches_golden(name, &r);

        // The render's log lines: the summary and cut lines are notes, the stays are warnings.
        let plan = golden(name, "plan.json");
        let notes: Vec<&str> = plan["notes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n.as_str().unwrap())
            .filter(|n| n.starts_with("beat sync") || n.starts_with("  cut into"))
            .collect();
        let report = report_of(&r);
        let mut got = vec![report.summary(r.timeline.fps)];
        got.extend(report.lines(r.timeline.fps));
        assert_eq!(got, notes, "{name}: beat sync notes");
        assert_eq!(
            messages(&r, "beat_sync.summary"),
            vec![got[0].as_str()],
            "{name}"
        );
        let warnings: Vec<&str> = plan["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n.as_str().unwrap())
            .filter(|n| n.starts_with("beat sync"))
            .collect();
        assert_eq!(
            messages(&r, "beat_sync.off_beat"),
            warnings,
            "{name}: beat sync warnings"
        );

        // Today's rule, stage by stage.
        let (today, report) = todays_beat_sync(name, &tl, &m);
        assert_eq!(report_of(&r), report, "{name}: snap record");
        let lengths =
            |t: &VideoTimeline| t.scenes.iter().map(|s| s.duration_ms).collect::<Vec<_>>();
        assert_eq!(lengths(&r.timeline), lengths(&today), "{name}");
        assert_eq!(r.timeline.subtitles, today.subtitles, "{name}");
        // `policy_ms` is the length before beat sync: the golden stretch, else the saved length.
        let plan_scenes = plan["scenes"].as_array().unwrap();
        for (s, p) in r.scenes.iter().zip(plan_scenes) {
            let stored = p["stored_ms"].as_u64().unwrap();
            let want = match &s.driver {
                Some(d) => stored.max(d.ms),
                None => stored,
            };
            assert_eq!(s.policy_ms, want, "{name}/{}", s.id);
        }
    }
}

#[test]
fn beats_not_detected_yet_leave_the_cuts_and_say_so() {
    let name = "beats-sfx-demo";
    let tl = prepared(name);
    let mut m = measurements(name, &tl, false);
    m.beats = None;
    let r = resolve_timeline(&tl, &m);
    assert!(r.beats_pending && r.estimated);
    assert!(r
        .scenes
        .iter()
        .all(|s| s.snapped.is_none() && s.ms == s.policy_ms));
    assert_eq!(messages(&r, "beat_sync.pending").len(), 1);
    // Unclear beats: skipped with the render's warning, not pending.
    m.beats = Some(Beats {
        confidence: 0.2,
        ..fake_beats(20_000)
    });
    let r = resolve_timeline(&tl, &m);
    assert!(!r.beats_pending);
    assert_eq!(
        messages(&r, "beat_sync.unclear"),
        vec!["beat sync skipped: the beats of `assets/music/beat-120bpm.m4a` are unclear (confidence 0.20); set music.beats {bpm, offset_ms} by hand"]
    );
}

#[test]
fn text_pages_match_the_render() {
    let name = "text-layout-demo";
    let tl = prepared(name);
    // With recognized words (the golden run has a whisper): pages on the words.
    let r = resolve_timeline(&tl, &measurements(name, &tl, true));
    assert!(!r.has_errors(), "{:?}", r.issues);
    assert_matches_golden(name, &r);
    assert!(
        r.scenes.iter().all(|s| !s.pages_estimated),
        "measured, with words"
    );

    // Without words: by length over the narration clip, as `resolve_text_pages` with the probed
    // clip length and no page words (`pages.rs` `add_text_pages`); marked as estimated.
    let m = measurements(name, &tl, false);
    let r = resolve_timeline(&tl, &m);
    let mut today = r.timeline.clone();
    let clip_ms: HashMap<usize, u64> = today
        .scenes
        .iter()
        .enumerate()
        .filter(|(_, s)| s.audio.is_some())
        .map(|(i, s)| (i, m.speech[&s.id].ms))
        .collect();
    let notes = resolve_text_pages(&mut today, &HashMap::new(), &clip_ms);
    assert_eq!(notes.len(), 2);
    assert!(
        notes[0].contains("by length over the narration"),
        "{notes:?}"
    );
    for (got, want) in r.timeline.scenes.iter().zip(&today.scenes) {
        assert_eq!(got.text_pages, want.text_pages, "{}", got.id);
    }
    let flags: Vec<(&str, bool)> = r
        .scenes
        .iter()
        .map(|s| (s.id.as_str(), s.pages_estimated))
        .collect();
    assert_eq!(
        flags,
        vec![
            ("title-top", false),
            ("small-middle", false),
            ("default-bottom", false),
            ("auto-narrated", true),
            ("manual-silent", false)
        ]
    );

    // Narration only estimated: no file to attach, pages by length over the estimate.
    let mut est = m.clone();
    for s in est.speech.values_mut() {
        s.estimated = true;
        s.source = None;
    }
    let r = resolve_timeline(&tl, &est);
    let s = &r.timeline.scenes[3];
    assert!(s.audio.is_none() && r.scenes[3].pages_estimated);
    assert_eq!(
        s.text_pages, today.scenes[3].text_pages,
        "the estimate equals the measured length here, so the pages do too"
    );
}

#[test]
fn clip_plans_match_the_render() {
    for name in [
        "video-clips-demo",
        "video-clips-frames",
        "video-narration-demo",
    ] {
        let tl = prepared(name);
        let m = measurements(name, &tl, false);
        let r = resolve_timeline(&tl, &m);
        assert!(!r.has_errors(), "{name}: {:?}", r.issues);
        assert_matches_golden(name, &r);

        // The normalized clips the renderer got (`chunk-000.json`, the whole video in one
        // chunk): length and fill.
        let chunk = golden(name, "chunk-000.json");
        let fit_name = |f: FitTime| match f {
            FitTime::Freeze => None,
            FitTime::Loop => Some("loop"),
            FitTime::Stretch => Some("stretch"),
        };
        for (s, want) in r.scenes.iter().zip(chunk["scenes"].as_array().unwrap()) {
            let mut got = Vec::new();
            got.extend(s.clip.iter());
            got.extend(s.layer_clips.iter());
            let mut wanted: Vec<&Value> = Vec::new();
            if !want["video"].is_null() {
                wanted.push(&want["video"]);
            }
            for l in want["layers"].as_array().into_iter().flatten() {
                if l["kind"] == "video" {
                    wanted.push(l);
                }
            }
            assert_eq!(got.len(), wanted.len(), "{name}/{}", s.id);
            for (fit, w) in got.iter().zip(wanted) {
                assert_eq!(
                    fit.trim_end_ms,
                    w["trim_end_ms"].as_u64().unwrap(),
                    "{name}/{}",
                    s.id
                );
                assert_eq!(
                    fit_name(fit.fit_time),
                    w["fit_time"].as_str(),
                    "{name}/{}",
                    s.id
                );
            }
        }

        // Today's rule: `plan_clip_timing` on every occurrence of the final timeline.
        let t = &r.timeline;
        let mut want = Vec::new();
        for o in clip_occurrences(t) {
            let clip = occurrence_clip(t, &o);
            let facts = m.clips[&clip.src];
            let timing = plan_clip_timing(clip, facts.duration_ms, o.to - o.from, t.fps).unwrap();
            let n = normalized_clip(clip, timing.frames, t.fps);
            want.push((
                o.scene,
                o.layer.map(|li| t.scenes[o.scene].layers[li].id.clone()),
                (
                    o.from,
                    o.to,
                    timing.span,
                    timing.trim_start_ms,
                    timing.source_ms,
                ),
                timing.speed,
                (timing.frames, timing.span - timing.frames),
                (n.fit_time, n.trim_end_ms.unwrap()),
                clip.volume > 0.0 && facts.has_audio,
            ));
        }
        let mut got = Vec::new();
        for (i, s) in r.scenes.iter().enumerate() {
            for f in s.clip.iter().chain(&s.layer_clips) {
                got.push((
                    i,
                    f.layer.clone(),
                    (
                        f.from_frame,
                        f.to_frame,
                        f.span_frames,
                        f.trim_start_ms,
                        f.source_ms,
                    ),
                    f.speed,
                    (f.play_frames, f.hold_frames),
                    (f.fit_time, f.trim_end_ms),
                    f.heard,
                ));
            }
        }
        assert_eq!(got, want, "{name}");
    }
}

#[test]
fn video_narration_demo_freezes_loops_and_cuts() {
    let name = "video-narration-demo";
    let tl = prepared(name);
    let r = resolve_timeline(&tl, &measurements(name, &tl, false));
    let fits: Vec<(u64, u64, FitTime)> = r
        .scenes
        .iter()
        .map(|s| {
            let c = s.clip.as_ref().unwrap();
            (c.play_frames, c.hold_frames, c.fit_time)
        })
        .collect();
    // 2 s held over a 7.29 s scene; a 2 s loop under 3.58 s; a 6 s clip cut to 4 s.
    assert_eq!(
        fits,
        vec![
            (60, 219 - 60, FitTime::Freeze),
            (60, 107 - 60, FitTime::Loop),
            (120, 0, FitTime::Freeze)
        ]
    );
}

#[test]
fn unmeasured_clips_are_reported_and_bad_trims_are_errors() {
    let name = "video-clips-frames";
    let tl = prepared(name);
    let mut m = measurements(name, &tl, false);
    m.clips.clear();
    let r = resolve_timeline(&tl, &m);
    assert!(r
        .scenes
        .iter()
        .all(|s| s.clip.is_none() && s.layer_clips.is_empty()));
    // One per scene and file (the `loop-and-pip` scene uses the file twice).
    assert_eq!(messages(&r, "measure.missing").len(), 4, "{:?}", r.issues);
    assert!(!r.has_errors());

    m.clips.insert(
        "assets/clips/counter-6s.mp4".into(),
        ClipFacts {
            duration_ms: 1_200,
            has_audio: false,
        },
    );
    let r = resolve_timeline(&tl, &m);
    assert!(r.has_errors());
    let bad = messages(&r, "clip.bad_trim");
    assert_eq!(
        bad,
        vec![
            "scene `trim-speed-freeze` video: trim_start_ms (1500) is at or after the end of the file (1200 ms)",
            "scene `loop-and-pip` layer `pip`: trim_start_ms (3000) is at or after the end of the file (1200 ms)",
            "scene `slow` video: trim_start_ms (3000) is at or after the end of the file (1200 ms)"
        ]
    );
    assert_eq!(
        messages(&r, "clip.trim_past_end").len(),
        1,
        "{:?}",
        r.issues
    );
}
