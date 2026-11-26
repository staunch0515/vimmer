//! One test per check, on purpose-built bad timelines (tests/fixtures/bad-*.json) with
//! generated images and audio. Audio tests need ffmpeg; without it they print a note and pass.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;
use vimmer_check::{check_timeline, CheckOptions, Finding, Report, Severity};
use vimmer_dsl::VideoTimeline;

fn fixture(name: &str) -> VideoTimeline {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vimmer-check-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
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

fn ffmpeg(args: &[&str]) {
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A mono 48 kHz 16-bit WAV of `expr` (an aevalsrc expression in t).
fn wav(dir: &Path, rel: &str, expr: &str, secs: f64) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let src = format!("aevalsrc={expr}:s=48000:d={secs}");
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        &src,
        "-c:a",
        "pcm_s16le",
        path.to_str().unwrap(),
    ]);
}

fn png(dir: &Path, rel: &str, w: u32, h: u32) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    image::RgbImage::from_pixel(w, h, image::Rgb([90, 120, 160]))
        .save(path)
        .unwrap();
}

fn run(t: &VideoTimeline, public: Option<&Path>) -> Vec<Finding> {
    let opts = CheckOptions {
        public_dir: public.map(Path::to_path_buf),
        ..CheckOptions::default()
    };
    check_timeline(t, &opts)
}

fn find<'a>(
    fs: &'a [Finding],
    code: &str,
    scene: Option<&str>,
    cue: Option<usize>,
) -> Vec<&'a Finding> {
    fs.iter()
        .filter(|f| f.code == code)
        .filter(|f| scene.is_none() || f.scene_id.as_deref() == scene)
        .filter(|f| cue.is_none() || f.cue_index == cue)
        .collect()
}

fn one<'a>(fs: &'a [Finding], code: &str, scene: Option<&str>, cue: Option<usize>) -> &'a Finding {
    let hits = find(fs, code, scene, cue);
    assert_eq!(
        hits.len(),
        1,
        "expected one {code} for {scene:?}/{cue:?}, got {hits:#?}\nall: {fs:#?}"
    );
    hits[0]
}

/// Applies a finding's suggestion to the timeline JSON (`/subtitles/N` + array splices).
fn apply(t: &VideoTimeline, f: &Finding) -> VideoTimeline {
    let mut v = serde_json::to_value(t).unwrap();
    let path = f.suggestion.path.as_deref().expect("path");
    let value = f.suggestion.value.clone().expect("value");
    if let (Some(rest), Value::Array(cues)) = (path.strip_prefix("/subtitles/"), &value) {
        if let Ok(i) = rest.parse::<usize>() {
            let subs = v["subtitles"].as_array_mut().unwrap();
            subs.splice(i..=i, cues.iter().cloned());
            return serde_json::from_value(v).unwrap();
        }
    }
    *v.pointer_mut(path).expect("pointer exists") = value;
    serde_json::from_value(v).unwrap()
}

#[test]
fn text_overflow_cue_length_and_reading_speed() {
    let t = fixture("bad-text.json");
    let fs = run(&t, None);
    let f = one(&fs, "text.overflow", Some("wall-of-text"), None);
    assert_eq!(f.severity, Severity::Error);
    assert_eq!(f.suggestion.path.as_deref(), Some("/scenes/0/text"));
    assert_eq!(
        one(&fs, "text.overflow", Some("cjk-wall"), None).severity,
        Severity::Error
    );
    assert!(find(&fs, "text.overflow", Some("ok"), None).is_empty());

    // Too long for the band: the split suggestion fixes it.
    let f = one(&fs, "subtitle.too_long", None, Some(0));
    let fixed = apply(&t, f);
    assert_eq!(fixed.subtitles.len(), 4);
    let after = run(&fixed, None);
    assert!(
        find(&after, "subtitle.too_long", None, None).is_empty(),
        "{after:#?}"
    );

    // 48 characters in one second.
    let f = one(&fs, "subtitle.reading_speed", None, Some(1));
    assert_eq!(f.severity, Severity::Warning);
    let fixed = apply(&t, f);
    assert!(find(&run(&fixed, None), "subtitle.reading_speed", None, Some(1)).is_empty());
    // The 300-word scene text is also far too fast for 4 s.
    one(&fs, "text.reading_speed", Some("wall-of-text"), None);
    assert!(find(&fs, "subtitle.reading_speed", None, Some(2)).is_empty());
}

#[test]
fn timing_cues_transitions_and_narration() {
    let t = fixture("bad-timing.json");
    let fs = run(&t, None);
    let f = one(&fs, "subtitle.too_short", None, Some(0));
    assert_eq!(f.severity, Severity::Error);
    assert_eq!(f.suggestion.value, Some(serde_json::json!(833)));

    let f = one(&fs, "subtitle.overlap", None, Some(1));
    assert_eq!(f.severity, Severity::Warning);
    let fixed = apply(&t, f);
    assert!(find(&run(&fixed, None), "subtitle.overlap", None, None).is_empty());

    let f = one(&fs, "subtitle.words_out_of_order", None, Some(3));
    assert_eq!(f.suggestion.value, Some(serde_json::json!([])));
    let f = one(&fs, "subtitle.outside_timeline", None, Some(4));
    assert_eq!(f.suggestion.value, Some(serde_json::json!(7500)));
    // The DSL's own message for the same problems is not repeated.
    assert!(find(&fs, "dsl.invalid", None, None).is_empty(), "{fs:#?}");

    let f = one(&fs, "transition.too_long", Some("b"), None);
    assert_eq!(
        f.suggestion.path.as_deref(),
        Some("/scenes/1/transition_in/duration_ms")
    );
    let f = one(&fs, "audio.offset_past_end", Some("b"), None);
    assert_eq!(f.severity, Severity::Error);

    let f = one(&fs, "narration.too_long", Some("c"), None);
    assert_eq!(f.severity, Severity::Warning);
    assert!(f.message.contains("drift"), "{}", f.message);
    let fixed = apply(&t, f);
    assert!(find(&run(&fixed, None), "narration.too_long", None, None).is_empty());

    // Without a public dir, asset checks say they did not run.
    one(&fs, "assets.public_dir_missing", None, None);
}

#[test]
fn audio_files_missing_and_cut_off() {
    if !have_ffmpeg() {
        return;
    }
    let t = fixture("bad-timing.json");
    let public = temp_dir("timing");
    wav(&public, "audio/long.wav", "0.25*sin(2*PI*330*t)", 3.0);
    let fs = run(&t, Some(&public));
    let f = one(&fs, "audio.missing", Some("d"), None);
    assert_eq!(f.severity, Severity::Error);
    assert_eq!(f.suggestion.path.as_deref(), Some("/scenes/3/audio"));
    let f = one(&fs, "audio.cut_off", Some("a"), None);
    assert_eq!(f.severity, Severity::Error);
    assert_eq!(f.suggestion.value, Some(serde_json::json!(3300)));
    // Scene b's audio starts after the scene ends: reported as offset_past_end, not cut_off.
    assert!(find(&fs, "audio.cut_off", Some("b"), None).is_empty());
    assert!(find(&fs, "assets.public_dir_missing", None, None).is_empty());
}

#[test]
fn audio_levels() {
    if !have_ffmpeg() {
        return;
    }
    let t = fixture("bad-audio.json");
    let public = temp_dir("levels");
    wav(&public, "audio/clipped.wav", "1.6*sin(2*PI*440*t)", 2.0);
    wav(&public, "audio/hot.wav", "sin(2*PI*440*t)", 2.0); // 0 dBFS, not clipped
    wav(&public, "audio/quiet.wav", "0.004*sin(2*PI*440*t)", 2.0);
    wav(&public, "audio/silent.wav", "0", 2.0);
    wav(&public, "audio/clean.wav", "0.2*sin(2*PI*440*t)", 2.0);
    wav(&public, "audio/loud-music.wav", "0.7*sin(2*PI*220*t)", 2.0);
    let fs = run(&t, Some(&public));

    one(&fs, "audio.clipping", Some("clipped"), None);
    assert!(find(&fs, "audio.hot_peak", Some("clipped"), None).is_empty());
    one(&fs, "audio.hot_peak", Some("hot"), None);
    assert!(find(&fs, "audio.clipping", Some("hot"), None).is_empty());
    one(&fs, "audio.quiet", Some("quiet"), None);
    one(&fs, "audio.silent", Some("silent"), None);
    for code in [
        "audio.clipping",
        "audio.hot_peak",
        "audio.quiet",
        "audio.silent",
    ] {
        assert!(
            find(&fs, code, Some("clean"), None).is_empty(),
            "{code} on clean audio"
        );
    }
    let f = one(&fs, "audio.music_too_loud", None, None);
    let v = f.suggestion.value.as_ref().unwrap().as_f64().unwrap();
    assert!(v > 0.0 && v < 0.2, "{v}");
}

#[test]
fn images_motion_and_safe_area() {
    let t = fixture("bad-visual.json");
    let public = temp_dir("visual");
    png(&public, "img/canvas.png", 1080, 1920);
    png(&public, "img/wide.png", 1920, 1080);
    png(&public, "img/tiny.png", 270, 480);
    std::fs::write(public.join("img/broken.png"), b"not a png").unwrap();
    let fs = run(&t, Some(&public));

    let f = one(&fs, "motion.uncovered_edge", Some("tilted"), None);
    let fixed = apply(&t, f);
    assert!(find(
        &run(&fixed, Some(&public)),
        "motion.uncovered_edge",
        None,
        None
    )
    .is_empty());

    let f = one(
        &fs,
        "assets.aspect_ratio",
        Some("landscape-on-portrait"),
        None,
    );
    assert_eq!(f.severity, Severity::Warning);
    assert_eq!(f.suggestion.path.as_deref(), Some("/scenes/1/keyframes"));
    assert!(find(&fs, "assets.aspect_ratio", Some("tilted"), None).is_empty());

    let f = one(&fs, "assets.low_resolution", Some("tiny"), None);
    assert_eq!(f.severity, Severity::Warning);
    assert!(
        f.suggestion.text.contains("1210x2151"),
        "{}",
        f.suggestion.text
    );
    assert_eq!(
        one(&fs, "assets.missing_image", Some("missing"), None).severity,
        Severity::Error
    );
    assert_eq!(
        one(&fs, "assets.unreadable_image", Some("broken"), None).severity,
        Severity::Error
    );

    // 9:16: the renderer's subtitle band sits below the title-safe bottom, reported once.
    let f = one(&fs, "safe_area.subtitle_band", None, None);
    assert_eq!(f.severity, Severity::Info);
}

#[test]
fn rendered_file_checks() {
    if !have_ffmpeg() {
        return;
    }
    let dir = temp_dir("rendered");
    let mp4 = dir.join("short.mp4");
    // 2 s at 640x360 with a clipped tone; the timeline says 3 s at 1920x1080 with music.
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "color=c=gray:s=640x360:r=30:d=2",
        "-f",
        "lavfi",
        "-i",
        "aevalsrc=1.6*sin(2*PI*440*t):s=48000:d=2",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-c:a",
        "pcm_s16le",
        "-shortest",
        dir.join("short.mov").to_str().unwrap(),
    ]);
    std::fs::rename(dir.join("short.mov"), &mp4).unwrap();
    let mut t = fixture("bad-text.json");
    t.scenes.truncate(1);
    t.scenes[0].duration_ms = 3000;
    t.subtitles.clear();
    t.music = Some(vimmer_dsl::Music {
        beats: None,
        beat_sync: None,
        source: Some("m.wav".into()),
        pick: None,
        volume: 0.3,
        fade_in_ms: 0,
        fade_out_ms: 0,
        duck: vimmer_dsl::Duck::default(),
    });
    let opts = CheckOptions {
        rendered: Some(mp4.clone()),
        ..CheckOptions::default()
    };
    let fs = check_timeline(&t, &opts);
    assert_eq!(
        one(&fs, "rendered.duration", None, None).severity,
        Severity::Error
    );
    assert_eq!(
        one(&fs, "rendered.frame_size", None, None).severity,
        Severity::Error
    );
    assert_eq!(
        one(&fs, "rendered.clipping", None, None).severity,
        Severity::Error
    );

    // Video only: no audio stream although the timeline has music.
    let silent = dir.join("video-only.mp4");
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "color=c=gray:s=1920x1080:r=30:d=3",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        silent.to_str().unwrap(),
    ]);
    let opts = CheckOptions {
        rendered: Some(silent),
        ..CheckOptions::default()
    };
    let fs = check_timeline(&t, &opts);
    one(&fs, "rendered.no_audio", None, None);
    assert!(
        find(&fs, "rendered.duration", None, None).is_empty(),
        "{fs:#?}"
    );
    assert!(find(&fs, "rendered.frame_size", None, None).is_empty());
}

#[test]
fn report_counts_and_exit_codes() {
    let fs = run(&fixture("bad-timing.json"), None);
    let report = Report::new(fs, None, None);
    assert!(report.summary.errors > 0);
    assert_eq!(report.exit_code(false), 1);
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["schema"], "vimmer-check/1");
    let first = &json["findings"][0];
    for key in ["severity", "code", "message", "suggestion"] {
        assert!(first.get(key).is_some(), "{key} missing in {first}");
    }

    let warn_only = vec![Finding::new(
        Severity::Warning,
        "x",
        "m",
        vimmer_check::Suggestion::text("s"),
    )];
    let report = Report::new(warn_only, None, None);
    assert_eq!(report.exit_code(false), 0);
    assert_eq!(report.exit_code(true), 1);
}

#[test]
fn layer_text_assets_and_frame() {
    let t = fixture("bad-layers.json");
    vimmer_dsl::validate(&t).expect("the fixture is a valid timeline");
    let public = temp_dir("layers");
    png(&public, "img/tiny.png", 160, 90);
    png(&public, "img/big.png", 800, 800);
    std::fs::create_dir_all(public.join("icons")).unwrap();
    std::fs::write(public.join("icons/fake.svg"), b"\x89PNG not an svg").unwrap();
    std::fs::write(
        public.join("icons/fixed.svg"),
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"><circle cx="12" cy="12" r="10"/></svg>"#,
    )
    .unwrap();
    std::fs::write(
        public.join("icons/good.svg"),
        br#"<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="10"/></svg>"#,
    )
    .unwrap();
    let fs = run(&t, Some(&public));
    let about = |code: &str, layer: &str| -> Vec<&Finding> {
        find(&fs, code, None, None)
            .into_iter()
            .filter(|f| f.message.contains(&format!("`{layer}`")))
            .collect()
    };

    // Text layers: overflow of a fixed box, title-safe area, reading speed.
    let f = about("text.overflow", "crammed");
    assert_eq!(f.len(), 1, "{fs:#?}");
    assert_eq!(f[0].severity, Severity::Error);
    assert_eq!(
        f[0].suggestion.path.as_deref(),
        Some("/scenes/0/layers/1/text")
    );
    assert_eq!(about("safe_area.text", "edge").len(), 1);
    let f = about("text.reading_speed", "rushed");
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].time_ms, Some(3000));
    assert_eq!(
        f[0].suggestion.path.as_deref(),
        Some("/scenes/0/layers/3/end_ms")
    );
    for code in ["text.overflow", "safe_area.text", "text.reading_speed"] {
        assert!(about(code, "ok").is_empty(), "{code} on the good layer");
    }

    // Off frame: never on screen vs. sliding in through keyframes.
    let f = one(&fs, "layer.off_frame", Some("graphics"), None);
    assert!(f.message.contains("`gone`"));
    let fixed = apply(&t, f);
    assert!(find(&run(&fixed, Some(&public)), "layer.off_frame", None, None).is_empty());

    // Assets.
    assert_eq!(
        about("assets.missing_image", "missing")[0].severity,
        Severity::Error
    );
    let f = about("assets.low_resolution", "tiny");
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].severity, Severity::Warning);
    assert!(about("assets.low_resolution", "sharp").is_empty());
    assert_eq!(
        about("assets.missing_icon", "no-icon")[0].severity,
        Severity::Error
    );
    assert_eq!(
        about("assets.unreadable_icon", "fake-icon")[0].severity,
        Severity::Error
    );
    assert_eq!(about("assets.icon_no_viewbox", "fixed-icon").len(), 1);
    assert!(
        fs.iter().all(|f| !f.message.contains("`good-icon`")),
        "{fs:#?}"
    );
}

#[test]
fn layers_demo_fixture_has_no_errors() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../fixtures/layers-demo.json");
    let t: VideoTimeline = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let public = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../remotion-renderer/public");
    let fs = run(&t, Some(&public));
    // The outro's scene text sits over the nearly white `design.png` (the scrim leaves a light
    // gray under it): a real low-contrast spot, reported since `text.contrast_media` exists.
    assert!(one(&fs, "text.contrast_media", Some("outro"), None)
        .message
        .starts_with("the scene text"));
    let bad: Vec<_> = fs
        .iter()
        .filter(|f| f.severity > Severity::Info && f.code != "text.contrast_media")
        .collect();
    assert!(bad.is_empty(), "{bad:#?}");
}

/// A one-scene 16:9 timeline whose scene holds `layers` (a JSON array).
fn with_layers(scene_ms: u64, layers: &str) -> VideoTimeline {
    serde_json::from_str(&format!(
        r#"{{"fps":30,"resolution":{{"width":1920,"height":1080}},"subtitles":[],
            "scenes":[{{"id":"s","duration_ms":{scene_ms},"text":null,"highlights":[],"image":null,
            "motion":"static","audio":null,"layers":{layers}}}]}}"#
    ))
    .unwrap()
}

#[test]
fn typewriter_that_never_finishes_is_a_warning() {
    let t = with_layers(
        3000,
        r#"[{"id":"slow","kind":"text","x":0.1,"y":0.1,"width":0.8,"reveal":"typewriter","typing_cps":10,
             "text":"这是一个很长的句子，打字机需要很久才能打完它。This one is long too.","exit":{"kind":"fade","duration_ms":500}},
            {"id":"quick","kind":"text","x":0.1,"y":0.5,"width":0.8,"reveal":"typewriter","text":"你好 👋🏽"}]"#,
    );
    vimmer_dsl::validate(&t).unwrap();
    let fs = run(&t, None);
    let f = one(&fs, "text.typing_unfinished", Some("s"), None);
    assert!(f.message.contains("`slow`"), "{}", f.message);
    assert_eq!(f.severity, Severity::Warning);
    let fixed = apply(&t, f);
    assert!(find(&run(&fixed, None), "text.typing_unfinished", None, None).is_empty());
}

#[test]
fn lower_third_overflow_and_safe_area() {
    let t = with_layers(
        4000,
        r##"[{"id":"good","kind":"lower_third","x":0.06,"y":0.66,"width":0.5,"title":"Ada Lovelace","subtitle":"Mathematician"},
            {"id":"cramped","kind":"lower_third","x":0.06,"y":0.1,"width":0.3,"height":0.05,
             "title":"A very long title that has to wrap onto several lines in this narrow box","subtitle":"and a subtitle"},
            {"id":"edge","kind":"lower_third","x":0.0,"y":0.9,"width":0.5,"title":"At the edge","background_color":null}]"##,
    );
    vimmer_dsl::validate(&t).unwrap();
    let fs = run(&t, None);
    let about = |code: &str, id: &str| {
        find(&fs, code, None, None)
            .into_iter()
            .filter(|f| f.message.contains(&format!("`{id}`")))
            .count()
    };
    assert_eq!(about("text.overflow", "cramped"), 1, "{fs:#?}");
    assert_eq!(about("safe_area.text", "edge"), 1, "{fs:#?}");
    assert!(fs.iter().all(|f| !f.message.contains("`good`")), "{fs:#?}");
    let f = one(&fs, "text.overflow", Some("s"), None);
    let fixed = apply(&t, f);
    assert!(find(&run(&fixed, None), "text.overflow", None, None).is_empty());
}

#[test]
fn counter_whose_widest_value_overflows_is_a_warning() {
    // Elastic overshoot: 0 -> 900 springs past 1,000, so the widest text is "1,2xx", not "900".
    let t = with_layers(
        3000,
        r##"[{"id":"narrow","kind":"counter","x":0.4,"y":0.3,"width":0.1,"to":900,"ease":"elastic_out"},
            {"id":"roomy","kind":"counter","x":0.3,"y":0.6,"width":0.4,"from":0,"to":12500000,"prefix":"$"}]"##,
    );
    vimmer_dsl::validate(&t).unwrap();
    let fs = run(&t, None);
    let f = one(&fs, "counter.overflow", Some("s"), None);
    assert!(f.message.contains("`narrow`"), "{}", f.message);
    assert!(
        f.message.contains("`1,"),
        "overshoot counted: {}",
        f.message
    );
    let fixed = apply(&t, f);
    assert!(find(&run(&fixed, None), "counter.overflow", None, None).is_empty());
}

#[test]
fn chart_labels_that_do_not_fit_are_warnings() {
    let t = with_layers(
        3000,
        r##"[{"id":"good","kind":"bar_chart","x":0.1,"y":0.1,"width":0.8,"height":0.6,
              "bars":[{"label":"2022","value":10},{"label":"2023","value":24},{"label":"2024","value":31}]},
            {"id":"wordy","kind":"bar_chart","x":0.1,"y":0.1,"width":0.4,"height":0.6,
              "bars":[{"label":"Northern Territories","value":1},{"label":"b","value":2},{"label":"c","value":3},{"label":"d","value":4},{"label":"e","value":5},{"label":"f","value":6}]},
            {"id":"flat","kind":"bar_chart","x":0.1,"y":0.75,"width":0.6,"height":0.1,"orientation":"horizontal",
              "bars":[{"label":"a","value":1},{"label":"b","value":2},{"label":"c","value":3},{"label":"d","value":4}]}]"##,
    );
    vimmer_dsl::validate(&t).unwrap();
    let fs = run(&t, None);
    let about = |code: &str, id: &str| {
        find(&fs, code, None, None)
            .into_iter()
            .filter(|f| f.message.contains(&format!("`{id}`")))
            .count()
    };
    assert_eq!(about("chart.label_overflow", "wordy"), 1, "{fs:#?}");
    assert_eq!(about("chart.cramped", "flat"), 1, "{fs:#?}");
    assert!(fs.iter().all(|f| !f.message.contains("`good`")), "{fs:#?}");
}

#[test]
fn ring_label_wider_than_the_hole_is_a_warning() {
    let t = with_layers(
        3000,
        r##"[{"id":"pct","kind":"progress_ring","x":0.4,"y":0.3,"width":0.2,"height":0.356,"value":0.72},
            {"id":"wordy","kind":"progress_ring","x":0.1,"y":0.3,"width":0.1,"height":0.178,"value":0.5,"thickness":0.3,"label":"Almost there now"}]"##,
    );
    vimmer_dsl::validate(&t).unwrap();
    let fs = run(&t, None);
    let f = one(&fs, "ring.label_overflow", Some("s"), None);
    assert!(f.message.contains("`wordy`"), "{}", f.message);
    assert_eq!(
        f.suggestion.path.as_deref(),
        Some("/scenes/0/layers/1/label")
    );
}

#[test]
fn anim_layers_demo_fixtures_have_no_errors_or_warnings() {
    for name in ["anim-layers-demo.json", "anim-layers-demo-9x16.json"] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../fixtures")
            .join(name);
        let t: VideoTimeline =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        vimmer_dsl::validate(&t).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let public =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../remotion-renderer/public");
        let fs = run(&t, Some(&public));
        let bad: Vec<_> = fs.iter().filter(|f| f.severity > Severity::Info).collect();
        assert!(bad.is_empty(), "{name}: {bad:#?}");
    }
}

fn timeline_json(v: Value) -> VideoTimeline {
    serde_json::from_value(v).unwrap()
}

#[test]
fn sound_effects_missing_cut_and_stacked() {
    if !have_ffmpeg() {
        return;
    }
    let dir = temp_dir("sfx");
    wav(&dir, "assets/a.wav", "'0.9*sin(2*PI*440*t)'", 0.5);
    wav(&dir, "assets/b.wav", "'0.9*sin(2*PI*660*t)'", 0.5);
    let t = timeline_json(serde_json::json!({
        "fps": 30, "resolution": {"width": 1920, "height": 1080}, "subtitles": [],
        "scenes": [
            {"id": "s0", "duration_ms": 2000, "text": "one", "sfx": [
                {"src": "assets/a.wav", "at_ms": 100},
                {"src": "assets/b.wav", "at_ms": 200, "volume": 0.9},
                {"src": "assets/c.wav", "at_ms": 300}
            ]},
            {"id": "s1", "duration_ms": 2000, "text": "two", "sfx": [
                {"src": "assets/a.wav", "at_ms": 1900, "volume": 0.2}
            ]}
        ]
    }));
    let fs = run(&t, Some(&dir));
    let missing = one(&fs, "sfx.missing", Some("s0"), None);
    assert_eq!(missing.time_ms, Some(300));
    assert_eq!(
        missing.suggestion.path.as_deref(),
        Some("/scenes/0/sfx/2/src")
    );
    let clip = one(&fs, "sfx.clipping", Some("s0"), None);
    assert_eq!(clip.time_ms, Some(200));
    assert_eq!(
        clip.suggestion.path.as_deref(),
        Some("/scenes/0/sfx/1/volume")
    );
    // Peaks 0.9 x 0.8 (default volume) + 0.9 x 0.9: the fix leaves 0.28 for the second one.
    let fixed = apply(&t, clip);
    let v = fixed.scenes[0].sfx[1].volume;
    assert!((0.29..=0.31).contains(&v), "{v}");
    assert!(find(&run(&fixed, Some(&dir)), "sfx.clipping", None, None).is_empty());
    let late = one(&fs, "sfx.past_video_end", Some("s1"), None);
    assert!(
        late.message.contains("last 400 ms are cut"),
        "{}",
        late.message
    );
    // Beat sync is off: no beat findings.
    assert!(fs.iter().all(|f| !f.code.starts_with("beats.")));
}

#[test]
fn beat_sync_confidence_and_unsnapped_cuts() {
    if !have_ffmpeg() {
        return;
    }
    let dir = temp_dir("beats");
    // 120 BPM kicks (a beat every 500 ms from 0) and a beatless chord.
    wav(
        &dir,
        "assets/kick.wav",
        "'0.8*sin(2*PI*(50*mod(t,0.5)+2.1*(1-exp(-mod(t,0.5)/0.03))))*exp(-mod(t,0.5)/0.12)'",
        8.0,
    );
    wav(
        &dir,
        "assets/pad.wav",
        "'0.2*sin(2*PI*220*t)+0.2*sin(2*PI*277.18*t)+0.2*sin(2*PI*329.63*t)'",
        8.0,
    );
    let t = |music: &str, max_shift: u64| {
        timeline_json(serde_json::json!({
            "fps": 30, "resolution": {"width": 1920, "height": 1080}, "subtitles": [],
            "music": {"source": music, "volume": 0.3, "fade_in_ms": 0, "fade_out_ms": 0,
                      "beat_sync": {"max_shift_ms": max_shift}},
            "scenes": [
                {"id": "a", "duration_ms": 2050, "text": "one"},
                {"id": "b", "duration_ms": 1700, "text": "two"},
                {"id": "c", "duration_ms": 2000, "text": "three"}
            ]
        }))
    };
    // Cut 1 at 2067 ms (frame 62) snaps to 2000; cut 2 at 3767 ms (frame 113) is 233 ms from
    // the nearest beat.
    let fs = run(&t("assets/kick.wav", 100), Some(&dir));
    let stuck = one(&fs, "beats.unsnapped", Some("c"), None);
    assert!(
        stuck.message.contains("no beat within 100 ms"),
        "{}",
        stuck.message
    );
    assert_eq!(stuck.time_ms, Some(3_767));
    assert!(one(&fs, "beats.summary", None, None)
        .message
        .contains("1 of 2 cuts on a beat"));
    assert!(find(&fs, "beats.low_confidence", None, None).is_empty());
    let fs = run(&t("assets/kick.wav", 250), Some(&dir));
    assert!(
        find(&fs, "beats.unsnapped", None, None).is_empty(),
        "{fs:#?}"
    );
    assert!(
        dir.join("generated/beats").read_dir().unwrap().count() >= 1,
        "cached like a render"
    );

    let fs = run(&t("assets/pad.wav", 250), Some(&dir));
    let low = one(&fs, "beats.low_confidence", None, None);
    assert_eq!(low.suggestion.path.as_deref(), Some("/music/beats"));
    assert!(find(&fs, "beats.summary", None, None).is_empty());
}

#[test]
fn beats_sfx_demo_fixture_has_no_errors() {
    if !have_ffmpeg() {
        return;
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../fixtures/beats-sfx-demo.json");
    let t: VideoTimeline = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let public = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../remotion-renderer/public");
    let fs = run(&t, Some(&public));
    // The outro's white title over the nearly white `design.png`, with no scrim (no scene text):
    // a real 1:1 contrast, reported since `text.contrast_media` exists.
    assert!(one(&fs, "text.contrast_media", Some("outro"), None)
        .message
        .contains("layer `end`"));
    let bad: Vec<_> = fs
        .iter()
        .filter(|f| f.severity >= Severity::Warning && f.code != "text.contrast_media")
        .collect();
    assert!(bad.is_empty(), "{bad:#?}");
    assert!(one(&fs, "beats.summary", None, None)
        .message
        .contains("5 of 5 cuts on a beat"));
}

#[test]
fn music_pick_is_resolved_and_poor_fits_are_reported() {
    if !have_ffmpeg() {
        return;
    }
    let dir = temp_dir("music-pick");
    let lib = dir.join("assets/music/library");
    std::fs::create_dir_all(&lib).unwrap();
    wav(
        &dir,
        "assets/music/library/short.wav",
        "'0.2*sin(2*PI*220*t)'",
        3.0,
    );
    std::fs::write(
        lib.join("library.json"),
        r#"{"tracks":[
            {"id":"short","file":"short.wav","moods":["calm"],"energy":0.1,"duration_ms":3000,"loopable":false},
            {"id":"gone","file":"gone.wav","moods":["calm"],"energy":0.2}]}"#,
    )
    .unwrap();
    let t = |pick: Value| {
        timeline_json(serde_json::json!({
            "fps": 30, "resolution": {"width": 1920, "height": 1080}, "subtitles": [],
            "music": {"pick": pick, "volume": 0.3, "fade_in_ms": 0, "fade_out_ms": 0},
            "scenes": [
                {"id": "a", "duration_ms": 3000, "text": "one"},
                {"id": "b", "duration_ms": 3000, "text": "two"}
            ]
        }))
    };
    let fs = run(
        &t(serde_json::json!({"mood": "Calm", "energy": 0.9})),
        Some(&dir),
    );
    let picked = one(&fs, "music.picked", None, None);
    assert!(
        picked
            .message
            .contains("`short` (assets/music/library/short.wav)"),
        "{}",
        picked.message
    );
    assert!(one(&fs, "music.library_file_missing", None, None)
        .message
        .contains("`gone`"));
    assert!(one(&fs, "music.energy_far", None, None)
        .message
        .contains("has 0.10"));
    assert!(one(&fs, "music.too_short", None, None)
        .message
        .contains("does not loop"));
    // The rest of the check sees the chosen file: it exists, so no audio.missing.
    assert!(find(&fs, "audio.missing", None, None).is_empty());
    let fs = run(&t(serde_json::json!({"mood": "epic"})), Some(&dir));
    let failed = one(&fs, "music.pick_failed", None, None);
    assert_eq!(failed.severity, Severity::Error);
    assert!(
        failed.message.contains("available moods: calm"),
        "{}",
        failed.message
    );
}

fn repo_fixture(name: &str) -> VideoTimeline {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../fixtures")
        .join(name);
    let t: VideoTimeline = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    vimmer_dsl::validate(&t).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    t
}

fn repo_public() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../remotion-renderer/public")
}

#[test]
fn logo_over_text_is_a_warning_and_over_an_icon_info() {
    let t = repo_fixture("check-logo-overlap.json");
    let fs = run(&t, Some(&repo_public()));
    let hits = find(&fs, "brand.logo_overlap", None, None);
    assert_eq!(hits.len(), 2, "{hits:#?}");
    let text = hits
        .iter()
        .find(|f| f.message.contains("`headline`"))
        .unwrap();
    assert_eq!(text.severity, Severity::Warning);
    assert_eq!(text.scene_id.as_deref(), Some("covered"));
    // The logo file is read: no "assumed" width, and the real (wide) box.
    assert!(!text.message.contains("assumed"), "{}", text.message);
    let icon = hits.iter().find(|f| f.message.contains("`badge`")).unwrap();
    assert_eq!(icon.severity, Severity::Info);
    // The fix moves the logo to a free corner; applied, nothing overlaps any more.
    let fixed = apply(&t, text);
    let after = run(&fixed, Some(&repo_public()));
    assert!(find(&after, "brand.logo_overlap", None, None).is_empty());
    assert!(find(&after, "brand.logo_subtitles", None, None).is_empty());
}

#[test]
fn text_over_pale_pictures_and_bright_video_is_low_contrast() {
    if !have_ffmpeg() {
        return;
    }
    let t = repo_fixture("check-contrast-media.json");
    let fs = run(&t, Some(&repo_public()));
    let hits = find(&fs, "text.contrast_media", None, None);
    let named = |s: &str| hits.iter().any(|f| f.message.contains(s));
    assert!(named("layer `white-on-white`"), "{hits:#?}");
    assert!(named("the scene text"), "{hits:#?}");
    assert!(named("layer `pale-label`"), "{hits:#?}");
    assert!(!named("`boxed`") && !named("`on-dark`"), "{hits:#?}");
    assert_eq!(hits.len(), 3, "{hits:#?}");
    assert!(hits.iter().all(|f| f.severity == Severity::Warning));
    // The suggested dark box fixes the white-on-white layer.
    let white = hits
        .iter()
        .find(|f| f.message.contains("white-on-white"))
        .unwrap();
    let after = run(&apply(&t, white), Some(&repo_public()));
    assert!(!find(&after, "text.contrast_media", None, None)
        .iter()
        .any(|f| f.message.contains("white-on-white")));
}

#[test]
fn contrast_over_media_skips_missing_and_remote_pictures() {
    let mut t = repo_fixture("check-contrast-media.json");
    t.scenes.truncate(1);
    t.scenes[0].image = Some("assets/nope.png".into());
    let fs = run(&t, Some(&repo_public()));
    assert!(find(&fs, "text.contrast_media", None, None).is_empty());
    one(&fs, "assets.missing_image", None, None);
    t.scenes[0].image = Some("https://example.com/a.png".into());
    let fs = run(&t, Some(&repo_public()));
    assert!(find(&fs, "text.contrast_media", None, None).is_empty());
    // Without a public dir nothing is sampled.
    let fs = run(&repo_fixture("check-contrast-media.json"), None);
    assert!(find(&fs, "text.contrast_media", None, None).is_empty());
}

#[test]
fn brand_font_widths_are_measured_from_the_font_file() {
    let t = repo_fixture("check-brand-font.json");
    // Measured (Fira Sans Thin): the long lowercase scene text fits in 6 lines, the uppercase
    // wordmark does not fit its box.
    let fs = run(&t, Some(&repo_public()));
    let over = find(&fs, "text.overflow", None, None);
    assert_eq!(over.len(), 1, "{over:#?}");
    assert_eq!(over[0].scene_id.as_deref(), Some("wide-letters"));
    assert_eq!(over[0].severity, Severity::Error);
    assert!(over[0].message.contains("measured in Vimmer Demo Thin"));
    // Without the file (no public dir): the estimate gets both wrong.
    let fs = run(&t, None);
    let over = find(&fs, "text.overflow", None, None);
    assert_eq!(over.len(), 1, "{over:#?}");
    assert_eq!(over[0].scene_id.as_deref(), Some("narrow-letters"));
    assert!(!over[0].message.contains("measured"));
}

#[test]
fn text_style_fixes_contrast_where_it_should_and_only_there() {
    if !have_ffmpeg() {
        return;
    }
    for name in ["text-style-demo.json", "text-style-demo-9x16.json"] {
        let t = repo_fixture(name);
        let fs = run(&t, Some(&repo_public()));
        let hits = find(&fs, "text.contrast_media", None, None);
        let at = |scene: &str| hits.iter().filter(|f| f.scene_id.as_deref() == Some(scene)).count();
        // Outline, box and the brand's default outline fix the text over the pale picture...
        assert_eq!(
            at("outline") + at("boxed") + at("framed") + at("fill-border") + at("brand-default"),
            0,
            "{name}: {hits:#?}"
        );
        // ...a pale outline and a scene that switches the brand outline off do not.
        assert!(hits.iter().any(|f| f.message.contains("`pale-outline`")), "{name}: {hits:#?}");
        assert_eq!(at("unstyled"), 1, "{name}: {hits:#?}");
        assert_eq!(hits.len(), 2, "{name}: {hits:#?}");
        // The suggested black outline fixes the unstyled scene.
        let unstyled = hits.iter().find(|f| f.scene_id.as_deref() == Some("unstyled")).unwrap();
        let after = run(&apply(&t, unstyled), Some(&repo_public()));
        assert!(
            !find(&after, "text.contrast_media", None, None)
                .iter()
                .any(|f| f.scene_id.as_deref() == Some("unstyled")),
            "{name}"
        );
        // Without a picture behind it nothing else about the style warns.
        assert!(find(&fs, "brand.contrast", None, None).is_empty(), "{name}: {fs:#?}");
        assert!(find(&fs, "text.overflow", None, None).is_empty(), "{name}");
    }
}

#[test]
fn box_padding_and_outline_take_room_from_the_scene_text() {
    // Six lines fit at 1920x1080 without a style; a wide box pushes the same text over.
    let mut t = fixture("bad-text.json");
    t.scenes.truncate(1);
    let words = "word ".repeat(60);
    t.scenes[0].text = Some(words.trim().to_string());
    t.scenes[0].narration = None;
    t.scenes[0].duration_ms = 60_000;
    let plain = run(&t, None);
    let fits = find(&plain, "text.overflow", None, None).is_empty();
    t.scenes[0].text_style = Some(
        serde_json::from_str(r##"{"background":{"color":"#000000","padding":1.5},"outline":{"width":16}}"##)
            .unwrap(),
    );
    let styled = run(&t, None);
    let over = find(&styled, "text.overflow", None, None);
    assert!(fits || !over.is_empty());
    if fits {
        assert_eq!(over.len(), 1, "{over:#?}");
        assert!(over[0].message.contains("box padding and outline"), "{}", over[0].message);
    }
}

#[test]
fn brand_text_style_colors_are_contrast_checked() {
    let mut t = fixture("bad-text.json");
    t.scenes.truncate(1);
    t.subtitles.clear();
    t.brand = Some(
        serde_json::from_str(
            r##"{"text_style":{"outline":{"color":"#eeeeee","width":4},"background":{"color":"#dddddd"}}}"##,
        )
        .unwrap(),
    );
    let fs = run(&t, None);
    let hits = find(&fs, "brand.contrast", None, None);
    assert!(
        hits.iter().any(|f| f.suggestion.path.as_deref() == Some("/brand/text_style/outline/color")),
        "{hits:#?}"
    );
    assert!(
        hits.iter().any(|f| f.suggestion.path.as_deref() == Some("/brand/text_style/background/color")),
        "{hits:#?}"
    );
    // Dark ones pass.
    t.brand = Some(
        serde_json::from_str(
            r##"{"text_style":{"outline":{"color":"#000000","width":4},"background":{"color":"#000000cc"}}}"##,
        )
        .unwrap(),
    );
    assert!(find(&run(&t, None), "brand.contrast", None, None).is_empty());
}

#[test]
fn a_border_only_box_is_no_box_for_contrast_but_takes_room() {
    if !have_ffmpeg() {
        return;
    }
    let mut t = repo_fixture("text-style-demo.json");
    let i = t.scenes.iter().position(|s| s.id == "framed").unwrap();
    // Without the brand outline, a frame alone does not make the text readable.
    t.scenes[i].text_style.as_mut().unwrap().outline =
        Some(serde_json::from_str(r#"{"width":0}"#).unwrap());
    let fs = run(&t, Some(&repo_public()));
    assert!(find(&fs, "text.contrast_media", Some("framed"), None).len() == 1, "{fs:#?}");
}


/// A one-scene timeline with an image, `text` on screen and narration saying `line` (when set).
fn spoken(text: Option<&str>, line: Option<&str>, ms: u64) -> VideoTimeline {
    let mut scene = serde_json::json!({
        "id": "a", "duration_ms": ms, "image": "bg.png", "narration": {"voice": null}
    });
    if let Some(t) = text {
        scene["text"] = t.into();
    }
    if let Some(l) = line {
        scene["narration"]["text"] = l.into();
    }
    serde_json::from_value(serde_json::json!({
        "fps": 30, "resolution": {"width": 1920, "height": 1080}, "scenes": [scene]
    }))
    .unwrap()
}

#[test]
fn a_spoken_line_is_what_the_narration_checks_measure() {
    let long_line = "This spoken line goes on for a good while longer than the short headline does, \
                     so the narration needs far more time than the scene has.";
    // Narration length follows the spoken line, not the short on-screen text.
    let fs = run(&spoken(Some("Short."), Some(long_line), 2_000), None);
    one(&fs, "narration.too_long", Some("a"), None);
    let fs = run(&spoken(Some("Short."), Some("Hi."), 2_000), None);
    assert!(find(&fs, "narration.too_long", None, None).is_empty());
    // Without a spoken line the scene text is measured, as before.
    let fs = run(&spoken(Some(long_line), None, 2_000), None);
    one(&fs, "narration.too_long", Some("a"), None);
    // Narration with only a spoken line and no on-screen text is measured too.
    let fs = run(&spoken(None, Some(long_line), 2_000), None);
    one(&fs, "narration.too_long", Some("a"), None);

    // Text read aloud is paced by the narration: no reading-speed warning (as before).
    let wall = "A dense block of on-screen words that nobody could read in one short second at all.";
    let fs = run(&spoken(Some(wall), None, 1_000), None);
    assert!(find(&fs, "text.reading_speed", None, None).is_empty());
    // A different spoken line: viewers must read the text themselves, over the scene as long as
    // the line makes it.
    let fs = run(&spoken(Some(wall), Some("Hi."), 1_000), None);
    one(&fs, "text.reading_speed", Some("a"), None);
    let fs = run(&spoken(Some(wall), Some(long_line), 1_000), None);
    assert!(find(&fs, "text.reading_speed", None, None).is_empty(), "{fs:#?}");

    // A blank spoken line with nothing on screen to speak is invalid.
    let fs = run(&spoken(None, Some(" "), 2_000), None);
    let f = one(&fs, "dsl.invalid", None, None);
    assert!(f.message.contains("spoken line"), "{}", f.message);
}

#[test]
fn bad_look_values_are_invalid_and_a_good_look_adds_no_findings() {
    let mut t = fixture_json_timeline();
    let plain = run(&t, None);
    // A valid look changes nothing in the report (contrast checks ignore grading).
    t.look = Some(
        serde_json::from_str(r#"{"grade":{"preset":"noir"},"overlays":[{"kind":"snow"}]}"#).unwrap(),
    );
    t.scenes[0].look =
        Some(serde_json::from_str(r#"{"grade":{"preset":"auto","strength":0.5}}"#).unwrap());
    assert_eq!(run(&t, None), plain);
    // Unknown preset and kind, out-of-range numbers: one dsl.invalid finding each.
    t.look = Some(
        serde_json::from_str(r#"{"grade":{"preset":"sepia","strength":2},"overlays":[{"kind":"rain"}]}"#)
            .unwrap(),
    );
    t.scenes[0].look =
        Some(serde_json::from_str(r#"{"overlays":[{"kind":"dust","intensity":-1}]}"#).unwrap());
    let fs = run(&t, None);
    let invalid = find(&fs, "dsl.invalid", None, None);
    let all: Vec<&str> = invalid.iter().map(|f| f.message.as_str()).collect();
    assert_eq!(invalid.len(), 4, "{all:#?}");
    for want in ["`sepia` is unknown", "strength 2", "`rain` is unknown", "intensity -1"] {
        assert!(all.iter().any(|m| m.contains(want)), "{want}: {all:#?}");
    }
}

fn fixture_json_timeline() -> VideoTimeline {
    serde_json::from_value(serde_json::json!({
        "fps": 30, "resolution": {"width": 1920, "height": 1080},
        "scenes": [
            {"id": "a", "duration_ms": 3000, "text": "Hello there"},
            {"id": "b", "duration_ms": 3000, "text": "Second scene"}
        ],
        "subtitles": []
    }))
    .unwrap()
}

// ---- Free text position and explicit line breaks (cjk-highlight) ----------------------------

fn portrait_caption(text: &str, position: Value, subtitles: bool) -> VideoTimeline {
    let subs = if subtitles {
        serde_json::json!([{"start_ms": 0, "end_ms": 2000, "text": "字幕"}])
    } else {
        serde_json::json!([])
    };
    serde_json::from_value(serde_json::json!({
        "fps": 30,
        "resolution": {"width": 1080, "height": 1920},
        "scenes": [{"id": "cap", "duration_ms": 4000, "text": text, "highlights": [],
                    "image": null, "motion": "static", "audio": null,
                    "text_layout": {"position": position}}],
        "subtitles": subs
    }))
    .unwrap()
}

#[test]
fn a_caption_at_sixty_percent_is_clean_and_a_low_or_wide_one_is_flagged() {
    let codes = |t: &VideoTimeline| -> Vec<String> {
        run(t, None)
            .iter()
            .filter(|f| f.code == "safe_area.text" || f.code == "text.overflow")
            .map(|f| format!("{}: {}", f.code, f.message))
            .collect()
    };
    let ok = portrait_caption("输入文字\n就能生成视频", serde_json::json!({"y": 0.6}), true);
    assert!(codes(&ok).is_empty(), "{:?}", codes(&ok));
    // Below the title-safe bottom.
    let low = codes(&portrait_caption("输入文字就能生成视频", serde_json::json!({"y": 0.99}), false));
    assert!(
        low.iter().any(|m| m.contains("below the title-safe bottom")),
        "{low:?}"
    );
    // Over the subtitle band (inside the safe area).
    let over = codes(&portrait_caption("输入文字", serde_json::json!({"y": 0.92}), true));
    assert!(over.iter().any(|m| m.contains("covers the subtitles")), "{over:?}");
    // Pushed off the side.
    let side = codes(&portrait_caption("输入文字就能生成视频", serde_json::json!({"y": 0.5, "x": 0.05}), false));
    assert!(side.iter().any(|m| m.contains("past the title-safe sides")), "{side:?}");
    let f = run(&portrait_caption("输入文字", serde_json::json!({"y": 0.99}), false), None);
    let f = find(&f, "safe_area.text", Some("cap"), None);
    assert_eq!(f[0].suggestion.path.as_deref(), Some("/scenes/0/text_layout/position"));
}

#[test]
fn an_explicit_line_break_counts_as_a_line() {
    use vimmer_check::layout::SceneTextArea;
    use vimmer_check::text::scene_text_lines;
    let t = portrait_caption("输入文字", serde_json::json!({"y": 0.6}), false);
    let (area, _) = SceneTextArea::for_scene(&t, 0);
    assert_eq!(scene_text_lines("输入文字就能", &area, 1.0), 1);
    assert_eq!(scene_text_lines("输入文字\n就能", &area, 1.0), 2);
    assert_eq!(scene_text_lines("输入文字\n\n\n就能\n", &area, 1.0), 2, "a run of breaks is one");
    assert_eq!(scene_text_lines("one two\nthree", &area, 1.0), 2);
}

/// A phone clip stored landscape (1920x1080) with a 90° display matrix is portrait: in a portrait
/// 1080x1920 frame it fills the frame at 1x, so no `assets.low_resolution` (the coded size would
/// say it is enlarged 1.8x).
#[test]
fn a_rotated_phone_clip_is_judged_by_its_display_size() {
    if !have_ffmpeg() {
        return;
    }
    let dir = temp_dir("rotated");
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    let raw = dir.join("raw.mp4");
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc2=s=1920x1080:r=30:d=1",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        raw.to_str().unwrap(),
    ]);
    ffmpeg(&[
        "-display_rotation",
        "90",
        "-i",
        raw.to_str().unwrap(),
        "-c",
        "copy",
        dir.join("assets/phone.mp4").to_str().unwrap(),
    ]);
    let info = vimmer_media::probe_video(Path::new("ffmpeg"), &dir.join("assets/phone.mp4")).unwrap();
    assert_eq!((info.width, info.height, info.rotation % 180), (1080, 1920, 90));
    let portrait: VideoTimeline = serde_json::from_value(serde_json::json!({
        "fps": 30, "resolution": {"width": 1080, "height": 1920}, "subtitles": [],
        "scenes": [{"id": "a", "duration_ms": 1000, "motion": "static", "video": {"src": "assets/phone.mp4"}}]
    }))
    .unwrap();
    let f = vimmer_check::video::check(&portrait, &dir, Path::new("ffmpeg"));
    assert!(
        !f.iter().any(|f| f.code == "assets.low_resolution"),
        "{f:#?}"
    );
    // In a landscape frame the same clip is enlarged 1.8x to cover it.
    let mut landscape = portrait.clone();
    landscape.resolution = vimmer_dsl::Resolution { width: 1920, height: 1080 };
    let f = vimmer_check::video::check(&landscape, &dir, Path::new("ffmpeg"));
    let low: Vec<_> = f.iter().filter(|f| f.code == "assets.low_resolution").collect();
    assert_eq!(low.len(), 1, "{f:#?}");
    assert!(low[0].message.contains("1080x1920"), "{}", low[0].message);
    let _ = std::fs::remove_dir_all(dir);
}
