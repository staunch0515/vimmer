//! The check on a resolved timeline (`CheckOptions::resolved`, design C.1 step 6): the time
//! checks read the resolution instead of estimating, say when what they read is an estimate, and
//! report `resolve`'s own issues only where no check does. The resolutions are made with
//! `vimmer_dsl::resolve::resolve` and hand-written measurements (no TTS, no probing).

use std::path::{Path, PathBuf};
use std::process::Command;

use vimmer_check::{check_timeline, CheckOptions, Finding, Severity};
use vimmer_dsl::resolve::{resolve, ClipFacts, Measure, Measurements, ResolvedTimeline};
use vimmer_dsl::VideoTimeline;

fn timeline(v: serde_json::Value) -> VideoTimeline {
    serde_json::from_value(v).unwrap()
}

fn speech(ms: u64, estimated: bool, engine: &str) -> Measure {
    Measure {
        ms,
        estimated,
        key: format!("{engine}:voice:0123456789abcdef"),
        source: (!estimated).then(|| "generated/tts/x.wav".to_string()),
    }
}

fn check(t: &VideoTimeline, public: Option<&Path>, r: Option<ResolvedTimeline>) -> Vec<Finding> {
    let opts = CheckOptions {
        public_dir: public.map(Path::to_path_buf),
        resolved: r,
        ..CheckOptions::default()
    };
    check_timeline(t, &opts)
}

fn of<'a>(fs: &'a [Finding], code: &str) -> Vec<&'a Finding> {
    fs.iter().filter(|f| f.code == code).collect()
}

fn have_ffmpeg() -> bool {
    let ok = Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok {
        eprintln!("ffmpeg not found: skipping");
    }
    ok
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vimmer-check-r-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn repo_public() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../remotion-renderer/public")
}

fn two_narrated() -> VideoTimeline {
    timeline(serde_json::json!({
        "fps": 30, "resolution": {"width": 1920, "height": 1080}, "subtitles": [],
        "scenes": [
            {"id": "a", "duration_ms": 3000, "text": "Short.", "narration": {"voice": null}},
            {"id": "b", "duration_ms": 3000, "text": "Also short.", "narration": {"voice": null}}
        ]
    }))
}

#[test]
fn narration_reads_the_resolved_speech_and_says_when_it_is_estimated() {
    let t = two_narrated();
    let mut m = Measurements::default();
    m.speech.insert("a".into(), speech(3130, false, "say"));
    m.speech.insert("b".into(), speech(4000, true, "kokoro"));
    let r = resolve(&t, &m);
    let fs = check(&t, None, Some(r.clone()));
    let n = of(&fs, "narration.too_long");
    assert_eq!(n.len(), 2, "{fs:#?}");
    // Measured (in the cache, or synthesized by --synth): exact.
    assert_eq!(n[0].scene_id.as_deref(), Some("a"));
    assert_eq!(n[0].severity, Severity::Warning);
    assert_eq!(
        n[0].message,
        "measured narration is 3130 ms (+300 ms tail): the render stretches the scene from 3000 to 3430 ms"
    );
    assert_eq!(
        n[0].suggestion.path.as_deref(),
        Some("/scenes/0/duration_ms")
    );
    assert_eq!(n[0].suggestion.value, Some(serde_json::json!(3430)));
    // Estimated by `measure`: said so, with the engine of the measurement.
    assert_eq!(n[1].scene_id.as_deref(), Some("b"));
    assert!(
        n[1].message.starts_with(
            "narration is estimated at about 4300 ms for a 3000 ms scene (en, kokoro)"
        ),
        "{}",
        n[1].message
    );
    assert_eq!(
        n[1].severity,
        Severity::Warning,
        "even 20% faster (3500 ms) does not fit"
    );
    assert_eq!(n[1].suggestion.value, Some(serde_json::json!(4300)));
    // `scene.extended` is the same thing: not reported a second time.
    assert!(of(&fs, "scene.extended").is_empty());

    // A resolution of some other timeline is ignored: the check estimates as before.
    let mut other = t.clone();
    other.scenes[1].id = "z".into();
    let before = check(&t, None, None);
    assert_eq!(check(&t, None, Some(resolve(&other, &m))), before);
    assert!(
        of(&before, "narration.too_long").is_empty(),
        "the old estimate fits: {before:#?}"
    );
}

#[test]
fn a_clip_freezes_for_as_long_as_the_stretched_scene_holds_it() {
    if !have_ffmpeg() {
        return;
    }
    let t = timeline(serde_json::json!({
        "fps": 30, "resolution": {"width": 1920, "height": 1080}, "subtitles": [],
        "scenes": [{"id": "a", "duration_ms": 3000, "text": "Talk over a clip.", "narration": {"voice": null},
                    "video": {"src": "assets/clips/counter-6s.mp4", "trim_end_ms": 2000, "fit_time": "freeze"}}]
    }));
    let public = repo_public();
    let freezes = |r: Option<ResolvedTimeline>| -> Vec<String> {
        check(&t, Some(&public), r)
            .into_iter()
            .filter(|f| f.code == "video.freezes")
            .map(|f| f.message)
            .collect()
    };
    assert_eq!(
        freezes(None),
        ["background video: the clip lasts 2.00 s (trimmed, at 1x) but is shown 3.00 s, so its last frame holds for 1.00 s"]
    );
    let mut m = Measurements::default();
    m.clips.insert(
        "assets/clips/counter-6s.mp4".into(),
        ClipFacts {
            duration_ms: 6000,
            has_audio: false,
        },
    );
    m.speech.insert("a".into(), speech(4400, false, "say"));
    assert_eq!(
        freezes(Some(resolve(&t, &m))),
        ["background video: the clip lasts 2.00 s (trimmed, at 1x) but is shown 4.70 s, so its last frame holds for 2.70 s"]
    );
    m.speech.insert("a".into(), speech(4400, true, "say"));
    let estimated = freezes(Some(resolve(&t, &m)));
    assert_eq!(estimated.len(), 1);
    assert!(
        estimated[0].ends_with("holds for 2.70 s; the scene length is estimated (its narration is not synthesized yet; run with --synth to measure)"),
        "{estimated:?}"
    );
}

#[test]
fn a_rendered_file_is_expected_at_the_resolved_length() {
    if !have_ffmpeg() {
        return;
    }
    let dir = temp_dir("rendered");
    let mp4 = dir.join("out.mp4");
    let ok = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
        ])
        .arg("color=c=gray:s=1920x1080:r=30:d=4.7")
        .args([
            "-f",
            "lavfi",
            "-i",
            "sine=f=440:d=4.7",
            "-shortest",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
        ])
        .arg(&mp4)
        .status()
        .unwrap()
        .success();
    assert!(ok);
    let t = timeline(serde_json::json!({
        "fps": 30, "resolution": {"width": 1920, "height": 1080}, "subtitles": [],
        "scenes": [{"id": "a", "duration_ms": 3000, "text": "Talk.", "narration": {"voice": null}}]
    }));
    let duration = |r: Option<ResolvedTimeline>| -> Vec<Finding> {
        let opts = CheckOptions {
            rendered: Some(mp4.clone()),
            resolved: r,
            ..CheckOptions::default()
        };
        check_timeline(&t, &opts)
            .into_iter()
            .filter(|f| f.code == "rendered.duration")
            .collect()
    };
    // Before: the saved 3 s, narration unmeasured, so a warning that it probably stretched.
    let old = duration(None);
    assert_eq!(old.len(), 1);
    assert_eq!(old[0].severity, Severity::Warning);
    assert!(
        old[0]
            .message
            .contains("narration probably stretched scenes"),
        "{}",
        old[0].message
    );
    // Resolved to 4.7 s (estimated or measured): the file is as long as expected.
    let mut m = Measurements::default();
    m.speech.insert("a".into(), speech(4400, true, "say"));
    assert!(duration(Some(resolve(&t, &m))).is_empty());
    // Measured at 2 s, so 3 s: a 4.7 s file is wrong, and an error.
    m.speech.insert("a".into(), speech(2000, false, "say"));
    let f = duration(Some(resolve(&t, &m)));
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].severity, Severity::Error);
    assert!(
        f[0].message
            .contains("the timeline as the render resolves it is 3000 ms"),
        "{}",
        f[0].message
    );
    // Estimated at 2 s: the same mismatch, but it rests on an estimate, so a warning that says so.
    m.speech.insert("a".into(), speech(2000, true, "say"));
    let f = duration(Some(resolve(&t, &m)));
    assert_eq!(f[0].severity, Severity::Warning);
    assert!(
        f[0].message.contains("rests on estimates"),
        "{}",
        f[0].message
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_cuts_are_the_resolutions_and_estimated_ones_say_so() {
    let dir = temp_dir("beats");
    // Only its existence is checked: a hand-written grid needs no decoding once resolved.
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    std::fs::write(dir.join("assets/kick.wav"), b"not decoded").unwrap();
    let t = |narrated: bool| {
        let mut b = serde_json::json!({"id": "b", "duration_ms": 1700, "text": "two"});
        if narrated {
            b["narration"] = serde_json::json!({"voice": null});
        }
        timeline(serde_json::json!({
            "fps": 30, "resolution": {"width": 1920, "height": 1080}, "subtitles": [],
            "music": {"source": "assets/kick.wav", "volume": 0.3, "fade_in_ms": 0, "fade_out_ms": 0,
                      "beats": {"bpm": 120, "offset_ms": 0}, "beat_sync": {"max_shift_ms": 100}},
            "scenes": [
                {"id": "a", "duration_ms": 2050, "text": "one"},
                b,
                {"id": "c", "duration_ms": 2000, "text": "three"}
            ]
        }))
    };
    let mut m = Measurements::default();
    m.audio_ms.insert("assets/kick.wav".into(), 8000);
    // As `beat_sync_confidence_and_unsnapped_cuts` in checks.rs: cut 1 at 2067 ms snaps to 2000,
    // cut 2 at 3767 ms is 233 ms from the nearest beat.
    let plain = t(false);
    let fs = check(&plain, Some(&dir), Some(resolve(&plain, &m)));
    let stuck = of(&fs, "beats.unsnapped");
    assert_eq!(stuck.len(), 1, "{fs:#?}");
    assert_eq!(stuck[0].scene_id.as_deref(), Some("c"));
    assert_eq!(stuck[0].time_ms, Some(3_767));
    assert!(
        stuck[0].message.ends_with("no beat within 100 ms"),
        "{}",
        stuck[0].message
    );
    assert_eq!(
        stuck[0].suggestion.path.as_deref(),
        Some("/music/beat_sync/max_shift_ms")
    );
    let summary = of(&fs, "beats.summary");
    assert_eq!(summary.len(), 1);
    assert!(summary[0]
        .message
        .starts_with("beat sync: 1 of 2 cuts on a beat"));
    // Neither is reported a second time under `resolve`'s codes.
    assert!(of(&fs, "beat_sync.off_beat").is_empty() && of(&fs, "beat_sync.summary").is_empty());

    // Scene `b` narrated, its speech only estimated: the cuts may still move, and say so.
    let narrated = t(true);
    m.speech.insert("b".into(), speech(1000, true, "say"));
    let fs = check(&narrated, Some(&dir), Some(resolve(&narrated, &m)));
    let summary = of(&fs, "beats.summary");
    assert!(
        summary[0]
            .message
            .contains("(estimated: some narration is not synthesized yet"),
        "{}",
        summary[0].message
    );
    assert!(of(&fs, "beats.unsnapped")
        .iter()
        .all(|f| f.message.contains("(estimated:")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn resolve_issues_without_a_check_are_reported_once() {
    // 599 s saved; narration stretches the first scene by 2 s, over the 600 s cap.
    let t = |first_ms: u64| {
        timeline(serde_json::json!({
            "fps": 30, "resolution": {"width": 1920, "height": 1080}, "subtitles": [],
            "scenes": [
                {"id": "a", "duration_ms": first_ms, "text": "Talk.", "narration": {"voice": null}},
                {"id": "b", "duration_ms": 500000, "text": "Still."}
            ]
        }))
    };
    let saved = t(99000);
    let mut m = Measurements::default();
    m.speech.insert("a".into(), speech(100700, true, "say"));
    let fs = check(&saved, None, Some(resolve(&saved, &m)));
    assert!(
        of(&fs, "dsl.invalid").is_empty(),
        "the saved timeline is valid: {fs:#?}"
    );
    let w = of(&fs, "dsl.too_long_estimated");
    assert_eq!(w.len(), 1, "{fs:#?}");
    assert_eq!(w[0].severity, Severity::Warning);
    assert!(w[0].message.contains("estimated"), "{}", w[0].message);
    // Measured: the render would refuse it.
    m.speech.insert("a".into(), speech(100700, false, "say"));
    let fs = check(&saved, None, Some(resolve(&saved, &m)));
    let e = of(&fs, "dsl.invalid");
    assert_eq!(e.len(), 1, "{fs:#?}");
    assert!(
        e[0].message.contains("as the render resolves it"),
        "{}",
        e[0].message
    );
    // Already over the cap as saved: the check's own errors only.
    let long = t(101000);
    let fs = check(&long, None, Some(resolve(&long, &m)));
    let own = of(&check(&long, None, None), "dsl.invalid").len();
    assert!(own >= 1);
    assert_eq!(of(&fs, "dsl.invalid").len(), own, "{fs:#?}");
    assert!(of(&fs, "dsl.invalid")
        .iter()
        .all(|f| !f.message.contains("as the render resolves it")));
    assert!(of(&fs, "dsl.too_long_estimated").is_empty());
}

#[test]
fn a_spoken_line_paces_the_text_over_its_resolved_length() {
    const LONG: &str = "咖啡豆要新鲜研磨，香气才会完整地保留下来。水温控制在九十度左右最合适，太烫会带出苦味。最后慢慢注水，耐心等待萃取完成，然后就可以享用了！";
    let t = |paging: &str| {
        timeline(serde_json::json!({
            "fps": 30, "resolution": {"width": 1920, "height": 1080}, "subtitles": [],
            "scenes": [{"id": "a", "duration_ms": 4000, "text": LONG,
                        "text_layout": {"size": 160, "paging": paging},
                        "narration": {"voice": null, "text": "短。"}}]
        }))
    };
    for paging in ["auto", "off"] {
        let tl = t(paging);
        let before = of(&check(&tl, None, None), "text.reading_speed").len();
        assert!(before > 0, "{paging}: 4 s is too short to read it");
        // The spoken line is long once measured: the scene, and the text, last 60 s.
        let mut m = Measurements::default();
        m.speech.insert("a".into(), speech(59700, false, "say"));
        let fs = check(&tl, None, Some(resolve(&tl, &m)));
        assert!(
            of(&fs, "text.reading_speed").is_empty(),
            "{paging}: {fs:#?}"
        );
        // A short estimate: still too fast, and the message says the length is estimated.
        m.speech.insert("a".into(), speech(1000, true, "say"));
        let fs = check(&tl, None, Some(resolve(&tl, &m)));
        let r = of(&fs, "text.reading_speed");
        assert!(!r.is_empty(), "{paging}");
        assert!(
            r.iter()
                .all(|f| f.message.contains("the scene length is estimated")),
            "{r:#?}"
        );
    }
}
