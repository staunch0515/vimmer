//! Step 9 of `docs/P1-时间解析设计.md`: the per-scene `duration_mode` (B.3).
//!
//! 1. A table over the three modes (and `auto`) × narration / own audio / background clip
//!    (shorter, longer, each `fit_time`, trim, speed) / nothing to follow: resolved length, the
//!    policy record (`mode`, `requested`, `driver`, `floor`, `length_by`) and the issues.
//! 2. Beat sync holds a flexible scene for its driver; template layers follow the policy length.
//! 3. The model: the field is never written when absent; unknown values do not load; validation
//!    rules 2 and 5.
//! 4. Every fixture resolves exactly as it did before the field existed (none has it).

use std::path::PathBuf;

use serde_json::{json, Value};
use vimmer_dsl::{
    expand_templates, resolve_timeline, validate, ClipFacts, DriverKind, DurationMode, LengthBy,
    Measure, Measurements, ResolvedScene, ResolvedTimeline, Severity, ValidationError,
    VideoTimeline,
};

fn timeline(scenes: Value) -> VideoTimeline {
    timeline_with(scenes, Value::Null)
}

fn timeline_with(scenes: Value, music: Value) -> VideoTimeline {
    serde_json::from_value(json!({
        "fps": 30,
        "resolution": { "width": 1920, "height": 1080 },
        "scenes": scenes,
        "subtitles": [],
        "music": music,
    }))
    .expect("test timeline parses")
}

/// What the cases may measure.
#[derive(Clone, Copy, Default)]
struct Facts {
    /// The narration of scene `s`: ms, estimated.
    speech: Option<(u64, bool)>,
    /// `a.wav`.
    audio_ms: Option<u64>,
    /// `c.mp4`.
    clip_ms: Option<u64>,
}

fn measurements(f: Facts) -> Measurements {
    let mut m = Measurements::default();
    if let Some((ms, estimated)) = f.speech {
        m.speech.insert(
            "s".into(),
            Measure {
                ms,
                estimated,
                key: "say:v:abc".into(),
                source: (!estimated).then(|| "generated/tts/s.wav".into()),
            },
        );
    }
    if let Some(ms) = f.audio_ms {
        m.audio_ms.insert("a.wav".into(), ms);
    }
    if let Some(ms) = f.clip_ms {
        m.clips.insert(
            "c.mp4".into(),
            ClipFacts {
                duration_ms: ms,
                has_audio: false,
            },
        );
    }
    m
}

/// One scene `s` (with a text so it is never empty), `extra` merged in, after a plain first
/// scene so transitions and beat sync have somewhere to go.
fn one(mode: Option<&str>, extra: Value) -> VideoTimeline {
    let mut s = json!({ "id": "s", "duration_ms": 2000, "text": "Hello there" });
    if let Some(mode) = mode {
        s["duration_mode"] = json!(mode);
    }
    for (k, v) in extra.as_object().unwrap() {
        s[k] = v.clone();
    }
    timeline(json!([s]))
}

fn scene(r: &ResolvedTimeline) -> &ResolvedScene {
    &r.scenes[0]
}

fn codes(r: &ResolvedTimeline) -> Vec<(String, Severity)> {
    r.issues
        .iter()
        .filter(|i| i.code != "beat_sync.summary")
        .map(|i| (i.code.clone(), i.severity))
        .collect()
}

struct Case {
    name: &'static str,
    mode: Option<&'static str>,
    extra: Value,
    facts: Facts,
    /// Resolved length in ms.
    ms: u64,
    /// The policy in effect.
    effective: DurationMode,
    driver: Option<(DriverKind, u64)>,
    length_by: Option<LengthBy>,
    /// Issue codes (besides the beat-sync summary), in order.
    issues: &'static [(&'static str, Severity)],
}

fn narration() -> Value {
    json!({ "narration": {} })
}

fn audio(offset: u64) -> Value {
    json!({ "audio": { "source": "a.wav", "offset_ms": offset } })
}

fn clip(more: Value) -> Value {
    let mut v = json!({ "src": "c.mp4" });
    for (k, x) in more.as_object().unwrap() {
        v[k] = x.clone();
    }
    json!({ "video": v })
}

fn merge(a: Value, b: Value) -> Value {
    let mut a = a;
    for (k, v) in b.as_object().unwrap() {
        a[k] = v.clone();
    }
    a
}

use DurationMode::{Clip, Fixed, Speech};
use Severity::{Error, Info, Warning};

fn cases() -> Vec<Case> {
    let long_speech = Facts {
        speech: Some((4000, false)),
        ..Facts::default()
    };
    let short_speech = Facts {
        speech: Some((1000, false)),
        ..Facts::default()
    };
    let own = Facts {
        audio_ms: Some(3000),
        ..Facts::default()
    };
    let clip6 = Facts {
        clip_ms: Some(6000),
        ..Facts::default()
    };
    let clip1 = Facts {
        clip_ms: Some(1000),
        ..Facts::default()
    };
    vec![
        // ---- narration longer than the saved 2000 ms (4000 + 300 tail) ----
        Case {
            name: "auto + long narration follows it (today)",
            mode: None,
            extra: narration(),
            facts: long_speech,
            ms: 4300,
            effective: Speech,
            driver: Some((DriverKind::Speech, 4300)),
            length_by: None,
            issues: &[("scene.extended", Info)],
        },
        Case {
            name: "speech + long narration follows it",
            mode: Some("speech"),
            extra: narration(),
            facts: long_speech,
            ms: 4300,
            effective: Speech,
            driver: Some((DriverKind::Speech, 4300)),
            length_by: Some(LengthBy::Driver),
            issues: &[("scene.extended", Info)],
        },
        Case {
            name: "fixed + long narration is cut (error past 250 ms)",
            mode: Some("fixed"),
            extra: narration(),
            facts: long_speech,
            ms: 2000,
            effective: Fixed,
            driver: Some((DriverKind::Speech, 4300)),
            length_by: None,
            issues: &[("speech.cut", Error)],
        },
        Case {
            name: "fixed + narration 200 ms too long is a warning",
            mode: Some("fixed"),
            extra: narration(),
            facts: Facts {
                speech: Some((2200, false)),
                ..Facts::default()
            },
            ms: 2000,
            effective: Fixed,
            driver: Some((DriverKind::Speech, 2500)),
            length_by: None,
            issues: &[("speech.cut", Warning)],
        },
        Case {
            name: "fixed + estimated long narration is only a warning",
            mode: Some("fixed"),
            extra: narration(),
            facts: Facts {
                speech: Some((4000, true)),
                ..Facts::default()
            },
            ms: 2000,
            effective: Fixed,
            driver: Some((DriverKind::Speech, 4300)),
            length_by: None,
            issues: &[("speech.cut", Warning)],
        },
        Case {
            name: "clip without a video is a model error",
            mode: Some("clip"),
            extra: narration(),
            facts: long_speech,
            ms: 2000,
            effective: Clip,
            driver: None,
            length_by: Some(LengthBy::Minimum),
            issues: &[
                ("speech.cut", Error),
                ("validation.clip_mode_without_video", Error),
            ],
        },
        // ---- narration shorter than the saved length ----
        Case {
            name: "auto + short narration keeps the saved length",
            mode: None,
            extra: narration(),
            facts: short_speech,
            ms: 2000,
            effective: Speech,
            driver: Some((DriverKind::Speech, 1300)),
            length_by: None,
            issues: &[],
        },
        Case {
            name: "speech + short narration: the saved length is the minimum",
            mode: Some("speech"),
            extra: narration(),
            facts: short_speech,
            ms: 2000,
            effective: Speech,
            driver: Some((DriverKind::Speech, 1300)),
            length_by: Some(LengthBy::Minimum),
            issues: &[],
        },
        Case {
            name: "speech + short narration with minimum 1000 follows the speech",
            mode: Some("speech"),
            extra: merge(narration(), json!({ "duration_ms": 1000 })),
            facts: short_speech,
            ms: 1300,
            effective: Speech,
            driver: Some((DriverKind::Speech, 1300)),
            length_by: Some(LengthBy::Driver),
            issues: &[("scene.extended", Info)],
        },
        Case {
            name: "speech + narration not measured keeps the minimum, estimated",
            mode: Some("speech"),
            extra: narration(),
            facts: Facts::default(),
            ms: 2000,
            effective: Speech,
            driver: None,
            length_by: Some(LengthBy::Minimum),
            issues: &[("speech.missing", Warning)],
        },
        // ---- the scene's own audio (3000 ms at offset 500) ----
        Case {
            name: "auto + own audio keeps the saved length (cut is vimmer check's)",
            mode: None,
            extra: audio(500),
            facts: own,
            ms: 2000,
            effective: Fixed,
            driver: None,
            length_by: None,
            issues: &[],
        },
        Case {
            name: "speech + own audio follows offset + length + tail",
            mode: Some("speech"),
            extra: audio(500),
            facts: own,
            ms: 3800,
            effective: Speech,
            driver: Some((DriverKind::Speech, 3800)),
            length_by: Some(LengthBy::Driver),
            issues: &[("scene.extended", Info)],
        },
        Case {
            name: "fixed + own audio is cut",
            mode: Some("fixed"),
            extra: audio(500),
            facts: own,
            ms: 2000,
            effective: Fixed,
            driver: None,
            length_by: None,
            issues: &[("speech.cut", Error)],
        },
        Case {
            name: "speech + own audio not measured",
            mode: Some("speech"),
            extra: audio(0),
            facts: Facts::default(),
            ms: 2000,
            effective: Speech,
            driver: None,
            length_by: Some(LengthBy::Minimum),
            issues: &[("measure.missing", Warning)],
        },
        Case {
            name: "speech with nothing to say degrades to its minimum",
            mode: Some("speech"),
            extra: json!({}),
            facts: Facts::default(),
            ms: 2000,
            effective: Speech,
            driver: None,
            length_by: Some(LengthBy::Minimum),
            issues: &[("duration.nothing_to_follow", Warning)],
        },
        // ---- background clip ----
        Case {
            name: "clip + longer clip (freeze) plays it whole",
            mode: Some("clip"),
            extra: clip(json!({})),
            facts: clip6,
            ms: 6000,
            effective: Clip,
            driver: Some((DriverKind::Clip, 6000)),
            length_by: Some(LengthBy::Driver),
            issues: &[("scene.extended", Info)],
        },
        Case {
            name: "clip + loop: same length",
            mode: Some("clip"),
            extra: clip(json!({ "fit_time": "loop" })),
            facts: clip6,
            ms: 6000,
            effective: Clip,
            driver: Some((DriverKind::Clip, 6000)),
            length_by: Some(LengthBy::Driver),
            issues: &[("scene.extended", Info)],
        },
        Case {
            name: "clip + stretch counts at speed 1",
            mode: Some("clip"),
            extra: clip(json!({ "fit_time": "stretch", "speed": 2.0 })),
            facts: clip6,
            ms: 6000,
            effective: Clip,
            driver: Some((DriverKind::Clip, 6000)),
            length_by: Some(LengthBy::Driver),
            issues: &[("scene.extended", Info)],
        },
        Case {
            name: "clip + speed 2 halves it",
            mode: Some("clip"),
            extra: clip(json!({ "speed": 2.0 })),
            facts: clip6,
            ms: 3000,
            effective: Clip,
            driver: Some((DriverKind::Clip, 3000)),
            length_by: Some(LengthBy::Driver),
            issues: &[("scene.extended", Info)],
        },
        Case {
            name: "clip + trim 1000..4500",
            mode: Some("clip"),
            extra: clip(json!({ "trim_start_ms": 1000, "trim_end_ms": 4500 })),
            facts: clip6,
            ms: 3500,
            effective: Clip,
            driver: Some((DriverKind::Clip, 3500)),
            length_by: Some(LengthBy::Driver),
            issues: &[("scene.extended", Info)],
        },
        Case {
            name: "clip + shorter clip: the minimum wins, the clip freezes",
            mode: Some("clip"),
            extra: clip(json!({})),
            facts: clip1,
            ms: 2000,
            effective: Clip,
            driver: Some((DriverKind::Clip, 1000)),
            length_by: Some(LengthBy::Minimum),
            issues: &[],
        },
        Case {
            name: "clip not measured keeps the minimum, estimated",
            mode: Some("clip"),
            extra: clip(json!({})),
            facts: Facts::default(),
            ms: 2000,
            effective: Clip,
            driver: None,
            length_by: Some(LengthBy::Minimum),
            issues: &[("measure.missing", Warning)],
        },
        Case {
            name: "clip + narration longer than the clip: the narration is cut",
            mode: Some("clip"),
            extra: merge(
                clip(json!({})),
                merge(narration(), json!({ "duration_ms": 1000 })),
            ),
            facts: Facts {
                speech: Some((4000, false)),
                clip_ms: Some(3000),
                ..Facts::default()
            },
            ms: 3000,
            effective: Clip,
            driver: Some((DriverKind::Clip, 3000)),
            length_by: Some(LengthBy::Driver),
            issues: &[("scene.extended", Info), ("speech.cut", Error)],
        },
        Case {
            name: "fixed + longer clip keeps its length",
            mode: Some("fixed"),
            extra: clip(json!({})),
            facts: clip6,
            ms: 2000,
            effective: Fixed,
            driver: None,
            length_by: None,
            issues: &[],
        },
        Case {
            name: "auto + longer clip keeps its length (today)",
            mode: None,
            extra: clip(json!({})),
            facts: clip6,
            ms: 2000,
            effective: Fixed,
            driver: None,
            length_by: None,
            issues: &[],
        },
        Case {
            name: "speech + clip without speech: nothing to follow",
            mode: Some("speech"),
            extra: clip(json!({})),
            facts: clip6,
            ms: 2000,
            effective: Speech,
            driver: None,
            length_by: Some(LengthBy::Minimum),
            issues: &[("duration.nothing_to_follow", Warning)],
        },
        // ---- the scene floor ----
        Case {
            name: "speech: a keyframe at 2500 ms holds the scene (floor)",
            mode: Some("speech"),
            extra: merge(
                narration(),
                json!({ "duration_ms": 1000, "image": "i.png", "keyframes": [
                    { "at_ms": 0 }, { "at_ms": 2500, "scale": 1.2 }
                ] }),
            ),
            facts: short_speech,
            ms: 2500,
            effective: Speech,
            driver: Some((DriverKind::Speech, 1300)),
            length_by: Some(LengthBy::Floor),
            issues: &[("scene.extended", Info)],
        },
    ]
}

#[test]
fn modes_table() {
    for c in cases() {
        let tl = one(c.mode, c.extra.clone());
        let r = resolve_timeline(&tl, &measurements(c.facts));
        let s = scene(&r);
        assert_eq!(s.ms, c.ms, "{}: length", c.name);
        assert_eq!(
            r.timeline.scenes[0].duration_ms, c.ms,
            "{}: timeline",
            c.name
        );
        assert_eq!(s.mode, c.effective, "{}: mode", c.name);
        let requested = c.mode.map(|m| serde_json::from_value(json!(m)).unwrap());
        assert_eq!(s.requested, requested, "{}: requested", c.name);
        assert_eq!(
            s.driver.as_ref().map(|d| (d.kind, d.ms)),
            c.driver,
            "{}: driver",
            c.name
        );
        assert_eq!(s.length_by, c.length_by, "{}: length_by", c.name);
        assert_eq!(
            s.floor.is_some(),
            requested.is_some_and(DurationMode::is_flexible),
            "{}: floor only on explicit speech/clip",
            c.name
        );
        let want: Vec<(String, Severity)> =
            c.issues.iter().map(|(c, s)| (c.to_string(), *s)).collect();
        assert_eq!(codes(&r), want, "{}: issues {:#?}", c.name, r.issues);
        // A measured narration is played under every policy.
        let attached = r.timeline.scenes[0]
            .audio
            .as_ref()
            .map(|a| a.source.as_str());
        if matches!(c.facts.speech, Some((_, false))) && c.extra.get("narration").is_some() {
            assert_eq!(attached, Some("generated/tts/s.wav"), "{}: audio", c.name);
        }
        // An unmeasured driver makes the scene estimated.
        let unmeasured = c
            .issues
            .iter()
            .any(|(code, _)| *code == "measure.missing" || *code == "speech.missing");
        let estimated_speech = matches!(c.facts.speech, Some((_, true)));
        assert_eq!(
            s.estimated,
            unmeasured || (estimated_speech && s.mode != Fixed),
            "{}: estimated",
            c.name
        );
    }
}

#[test]
fn clip_policy_plays_the_whole_clip_and_a_shorter_one_holds() {
    let longer = resolve_timeline(
        &one(Some("clip"), clip(json!({}))),
        &measurements(Facts {
            clip_ms: Some(6000),
            ..Facts::default()
        }),
    );
    let fit = scene(&longer).clip.as_ref().expect("planned");
    assert_eq!((fit.play_frames, fit.hold_frames), (180, 0));
    let shorter = resolve_timeline(
        &one(Some("clip"), clip(json!({ "fit_time": "loop" }))),
        &measurements(Facts {
            clip_ms: Some(1000),
            ..Facts::default()
        }),
    );
    let fit = scene(&shorter).clip.as_ref().expect("planned");
    assert_eq!((fit.play_frames, fit.hold_frames), (30, 30));
    assert_eq!(fit.fit_time, vimmer_dsl::FitTime::Loop);
}

/// B.3 "踩点": beat sync may move any cut, but not into a flexible scene's driver.
#[test]
fn beat_sync_holds_a_flexible_scene_for_its_driver() {
    // Cut at 2000 ms; the only beat in reach is 2200 ms, which takes 200 ms off scene `s`.
    let music = json!({
        "source": "m.m4a",
        "beats": { "bpm": 60, "offset_ms": 2200 },
        "beat_sync": { "enabled": true, "every": 1, "max_shift_ms": 250, "mode": "nearest" }
    });
    let run = |s: Value, facts: Facts| {
        let tl = timeline_with(
            json!([{ "id": "a", "duration_ms": 2000, "text": "A" }, s]),
            music.clone(),
        );
        let mut m = measurements(facts);
        m.audio_ms.insert("m.m4a".into(), 20_000);
        resolve_timeline(&tl, &m)
    };
    let own = Facts {
        audio_ms: Some(3000),
        ..Facts::default()
    };
    // `speech` + own audio: 3000 + 300 tail = 3300; the snap would leave 3100.
    let held = run(
        json!({ "id": "s", "duration_ms": 1000, "text": "S", "duration_mode": "speech",
                "audio": { "source": "a.wav" } }),
        own,
    );
    let snap = held.scenes[1].snapped.as_ref().unwrap();
    assert!(!snap.moved(), "{snap:?}");
    assert!(
        snap.reason.as_deref().unwrap().contains("its audio"),
        "{snap:?}"
    );
    assert_eq!(held.scenes[1].frames, 99);
    // `fixed` 3300 with the same audio: only the audio itself (3000) holds it, so it snaps.
    let snapped = run(
        json!({ "id": "s", "duration_ms": 3300, "text": "S", "duration_mode": "fixed",
                "audio": { "source": "a.wav" } }),
        own,
    );
    let snap = snapped.scenes[1].snapped.as_ref().unwrap();
    assert!(snap.moved(), "{snap:?}");
    assert_eq!(snapped.scenes[1].frames, 93);
    // `clip` with a looping 3300 ms clip: held for the clip.
    let clip_held = run(
        json!({ "id": "s", "duration_ms": 1000, "duration_mode": "clip",
                "video": { "src": "c.mp4", "fit_time": "loop" } }),
        Facts {
            clip_ms: Some(3300),
            ..Facts::default()
        },
    );
    let snap = clip_held.scenes[1].snapped.as_ref().unwrap();
    assert!(!snap.moved(), "{snap:?}");
    assert!(snap.reason.as_deref().unwrap().contains("clip"), "{snap:?}");
    // The same scene under `fixed`: a looping clip does not hold it.
    let clip_free = run(
        json!({ "id": "s", "duration_ms": 3300, "duration_mode": "fixed",
                "video": { "src": "c.mp4", "fit_time": "loop" } }),
        Facts {
            clip_ms: Some(3300),
            ..Facts::default()
        },
    );
    assert!(clip_free.scenes[1].snapped.as_ref().unwrap().moved());
}

/// Decision 3: `auto` expands a template at the saved length; an explicit policy at its own.
#[test]
fn template_layers_follow_the_policy_length() {
    let tpl = json!({ "name": "intro", "params": { "title": "Hello" } });
    let facts = Facts {
        speech: Some((5000, false)),
        ..Facts::default()
    };
    let expanded_at = |ms: u64| {
        let mut t = timeline(
            json!([{ "id": "s", "duration_ms": ms, "template": tpl.clone(),
                                      "narration": { "text": "Five seconds of words" } }]),
        );
        expand_templates(&mut t).unwrap();
        t.scenes[0].layers.clone()
    };
    for (mode, layers_at) in [(None, 2000), (Some("speech"), 5300), (Some("fixed"), 2000)] {
        let tl = one(
            mode,
            json!({ "text": null, "template": tpl.clone(),
                    "narration": { "text": "Five seconds of words" } }),
        );
        let r = resolve_timeline(&tl, &measurements(facts));
        assert_eq!(
            r.timeline.scenes[0].layers,
            expanded_at(layers_at),
            "{mode:?}: layers at {layers_at} ms"
        );
        assert!(r.timeline.scenes[0].template.is_none());
    }
    // A template scene saved with 0 takes the template default, then the policy.
    let tl = one(
        Some("speech"),
        json!({ "duration_ms": 0, "text": null, "template": tpl.clone(),
                "narration": { "text": "x" } }),
    );
    let r = resolve_timeline(
        &tl,
        &measurements(Facts {
            speech: Some((500, false)),
            ..Facts::default()
        }),
    );
    assert_eq!(scene(&r).base_ms, 4000);
    assert_eq!(scene(&r).ms, 4000);
    assert_eq!(scene(&r).length_by, Some(LengthBy::Minimum));
}

/// B.3 "200 秒上限" (600 s since P4): a cap passed only through an estimated driver is a warning.
#[test]
fn length_cap_counts_estimated_drivers_as_a_warning() {
    let tl = timeline(json!([
        { "id": "a", "duration_ms": 550_000, "text": "A" },
        { "id": "s", "duration_ms": 1000, "text": "S", "duration_mode": "speech", "narration": {} }
    ]));
    let est = resolve_timeline(
        &tl,
        &measurements(Facts {
            speech: Some((60_000, true)),
            ..Facts::default()
        }),
    );
    let cap = est
        .issues
        .iter()
        .find(|i| i.code == "validation.too_long")
        .unwrap();
    assert_eq!((cap.severity, cap.estimated), (Warning, true));
    assert_eq!(
        cap.message,
        "timeline is 610300 ms; maximum is 600000 ms (estimated: the narration is not synthesized yet)"
    );
    // 599 s in all, measured: no cap issue at all.
    let under = resolve_timeline(
        &tl,
        &measurements(Facts {
            speech: Some((48_700, false)),
            ..Facts::default()
        }),
    );
    assert_eq!(under.timeline.total_duration_ms(), 599_000);
    assert!(under.issues.iter().all(|i| !i.code.starts_with("validation.too_")), "{:?}", under.issues);
    let real = resolve_timeline(
        &tl,
        &measurements(Facts {
            speech: Some((60_000, false)),
            ..Facts::default()
        }),
    );
    let cap = real
        .issues
        .iter()
        .find(|i| i.code == "validation.too_long")
        .unwrap();
    assert_eq!(cap.severity, Error);
}

#[test]
fn the_field_is_not_written_when_absent_and_unknown_values_do_not_load() {
    let tl = one(None, json!({}));
    let out = serde_json::to_value(&tl).unwrap();
    assert!(out["scenes"][0].get("duration_mode").is_none(), "{out}");
    for mode in ["fixed", "speech", "clip"] {
        let tl = one(Some(mode), json!({}));
        let out = serde_json::to_value(&tl).unwrap();
        assert_eq!(out["scenes"][0]["duration_mode"], json!(mode));
    }
    let bad = serde_json::from_value::<VideoTimeline>(json!({
        "fps": 30, "resolution": { "width": 1920, "height": 1080 },
        "scenes": [{ "id": "s", "duration_ms": 1000, "text": "x", "duration_mode": "auto" }],
        "subtitles": [], "music": null
    }))
    .unwrap_err()
    .to_string();
    assert!(bad.contains("unknown variant `auto`"), "{bad}");
    // Absent in the record too (auto scenes keep the step-5 JSON shape).
    let r = resolve_timeline(&tl_auto_narrated(), &Measurements::default());
    let v = serde_json::to_value(&r.scenes[0]).unwrap();
    for key in ["requested", "floor", "length_by"] {
        assert!(v.get(key).is_none(), "{key}: {v}");
    }
}

fn tl_auto_narrated() -> VideoTimeline {
    one(None, narration())
}

#[test]
fn validation_rules_two_and_five() {
    // Rule 2: `clip` needs a background video.
    let errs = validate(&one(Some("clip"), json!({}))).unwrap_err();
    assert_eq!(
        errs,
        vec![ValidationError::ClipModeWithoutVideo("s".into())]
    );
    assert!(validate(&one(Some("clip"), clip(json!({})))).is_ok());
    // Rule 5: a keyframe past `duration_ms` is fine when that is a minimum, not when it is the
    // length.
    let kf = json!({ "duration_ms": 1000, "image": "i.png", "keyframes": [
        { "at_ms": 0 }, { "at_ms": 2500, "scale": 1.2 } ], "narration": {} });
    for (mode, ok) in [
        (None, false),
        (Some("fixed"), false),
        (Some("speech"), true),
    ] {
        let res = validate(&one(mode, kf.clone()));
        assert_eq!(res.is_ok(), ok, "{mode:?}: {res:?}");
    }
    // Rule 4 stands under every mode.
    let zero = validate(&one(Some("speech"), json!({ "duration_ms": 0 }))).unwrap_err();
    assert!(zero.contains(&ValidationError::ZeroDuration("s".into())));
}

// ---- every fixture resolves as before -----------------------------------------------------------

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// Plausible measurements for any timeline: every narrated scene, audio file, music and clip.
fn measure_all(tl: &VideoTimeline) -> Measurements {
    let mut m = Measurements::default();
    for s in &tl.scenes {
        if vimmer_dsl::will_be_narrated(s) {
            let ms = 900 + 70 * s.spoken_text().unwrap().chars().count() as u64;
            let measured = s.id.len() % 2 == 0; // a mix of measured and estimated
            m.speech.insert(
                s.id.clone(),
                Measure {
                    ms,
                    estimated: !measured,
                    key: format!("k:{}", s.id),
                    source: measured.then(|| format!("generated/tts/{}.wav", s.id)),
                },
            );
        }
        if let Some(a) = &s.audio {
            m.audio_ms.insert(a.source.clone(), 2500);
        }
        if let Some(v) = &s.video {
            m.clips.insert(
                v.src.clone(),
                ClipFacts {
                    duration_ms: 3000,
                    has_audio: true,
                },
            );
        }
    }
    if let Some(music) = &tl.music {
        m.audio_ms.insert(music.source_path().to_string(), 17_000);
        let mut beats = Vec::new();
        let mut t = 120.0;
        while t < 17_000.0 {
            beats.push(t);
            t += 470.0;
        }
        m.beats = Some(vimmer_dsl::Beats {
            beats_ms: beats,
            downbeat: 0,
            file_ms: 17_000.0,
            confidence: 0.9,
        });
    }
    m
}

fn strip_mode(v: &mut Value) {
    if let Some(scenes) = v.get_mut("scenes").and_then(Value::as_array_mut) {
        for s in scenes {
            if let Some(o) = s.as_object_mut() {
                o.remove("duration_mode");
            }
        }
    }
}

#[test]
fn every_fixture_resolves_as_before() {
    let dir = repo().join("fixtures");
    let mut n = 0;
    let mut names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|f| f.ends_with(".json") && !f.starts_with("._") && !f.starts_with("brand."))
        .collect();
    names.sort();
    for name in names {
        let raw: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join(&name)).unwrap()).unwrap();
        let Ok(tl) = serde_json::from_value::<VideoTimeline>(raw.clone()) else {
            continue; // not a timeline
        };
        n += 1;
        assert!(
            tl.scenes.iter().all(|s| s.duration_mode.is_none()),
            "{name}: fixtures have no duration_mode"
        );
        // Saving writes nothing new.
        let saved = serde_json::to_value(&tl).unwrap();
        assert!(!saved.to_string().contains("duration_mode"), "{name}");
        // "Before": the same file with the field stripped (it has none) resolves identically,
        // and the record carries none of the step-9 fields; every scene is `auto`.
        let mut stripped = raw.clone();
        strip_mode(&mut stripped);
        let before: VideoTimeline = serde_json::from_value(stripped).unwrap();
        let m = measure_all(&tl);
        let (a, b) = (resolve_timeline(&tl, &m), resolve_timeline(&before, &m));
        assert_eq!(
            serde_json::to_value(&a).unwrap(),
            serde_json::to_value(&b).unwrap(),
            "{name}"
        );
        let json = serde_json::to_string(&a).unwrap();
        for key in [
            "\"requested\"",
            "\"floor\"",
            "\"length_by\"",
            "\"duration_mode\"",
        ] {
            assert!(!json.contains(key), "{name}: {key}");
        }
        assert!(!a.issues.iter().any(|i| i.code == "speech.cut"
            || i.code == "duration.nothing_to_follow"
            || i.code == "validation.clip_mode_without_video"));
        // And `auto` is exactly today's rule: narrated scenes max(saved, speech + 300), others
        // the saved length (before beat sync).
        for (s, r) in tl.scenes.iter().zip(&a.scenes) {
            let want = match m.speech.get(&s.id) {
                Some(sp) if vimmer_dsl::will_be_narrated(s) => {
                    vimmer_dsl::speech_length_ms(r.base_ms, sp.ms)
                }
                _ => r.base_ms,
            };
            assert_eq!(r.policy_ms, want, "{name}: {}", s.id);
        }
    }
    assert!(n >= 20, "only {n} fixtures read");
}
