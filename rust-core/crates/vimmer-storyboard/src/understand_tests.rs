use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Value};
use vimmer_media::{transcript_from_words, Limits, ManifestEntry, Span, TimedWord};

use super::*;

fn entry(id: &str, path: &str, kind: &str, duration_ms: Option<u64>, size: (u32, u32)) -> ManifestEntry {
    serde_json::from_value(json!({
        "id": id, "path": path, "kind": kind, "key": format!("key-{id}"), "bytes": 100, "modifiedMs": 1,
        "durationMs": duration_ms, "width": size.0, "height": size.1, "hasAudio": kind != "image",
    }))
    .unwrap()
}

fn with_transcript(mut e: ManifestEntry, text: &str) -> ManifestEntry {
    let words: Vec<TimedWord> = if text.is_empty() {
        Vec::new()
    } else {
        vec![TimedWord { text: text.into(), start_ms: 0, end_ms: 2790 }]
    };
    e.transcript = Some(transcript_from_words(&e.key, Some("zh".into()), &words));
    e
}

fn limits() -> Limits {
    Limits { timeout: None, cancelled: Arc::new(|| false) }
}

#[test]
fn a_video_plan_follows_the_frame_rule_and_the_768_long_edge() {
    let e = entry("m_1", "assets/a.mp4", "video", Some(9_000), (1280, 720));
    let p = plan(&e).unwrap();
    assert_eq!(p.times, [750, 2250, 3750, 5250, 6750, 8250]);
    assert_eq!(p.size, (768, 432));
    assert!(p.transcript.is_none());
    let long = entry("m_2", "assets/b.mp4", "video", Some(95_000), (1080, 1920));
    let p = plan(&long).unwrap();
    assert_eq!((p.images(), p.size), (8, (432, 768)));
    let pic = entry("m_3", "assets/c.jpg", "image", None, (4000, 3000));
    let p = plan(&pic).unwrap();
    assert_eq!((p.times.clone(), p.size), (vec![0], (1024, 768)));
}

#[test]
fn files_that_cannot_be_described_are_skipped_with_a_reason() {
    let audio = entry("m_1", "assets/a.m4a", "audio", Some(5000), (0, 0));
    assert!(plan(&audio).unwrap_err().contains("No local transcript yet"));
    assert!(plan(&with_transcript(audio.clone(), "")).unwrap_err().contains("No speech"));
    assert!(plan(&with_transcript(audio, "你好")).is_ok());
    assert!(plan(&entry("m_2", "assets/i.svg", "icon", None, (10, 10))).is_err());
    assert!(plan(&entry("m_3", "assets/f.ttf", "font", None, (0, 0))).is_err());
    let mut gone = entry("m_4", "assets/x.mp4", "video", Some(1000), (10, 10));
    gone.missing = true;
    assert!(plan(&gone).is_err());
    // A transcript of other content is not sent.
    let mut stale = with_transcript(entry("m_5", "assets/y.mp4", "video", Some(1000), (10, 10)), "你好");
    stale.key = "new".into();
    assert!(plan(&stale).unwrap().transcript.is_none());
}

#[test]
fn estimate_arithmetic() {
    let video = with_transcript(entry("m_1", "assets/a.mp4", "video", Some(9_000), (1280, 720)), "今天我们来看海");
    let pic = entry("m_2", "assets/c.jpg", "image", None, (1024, 768));
    let entries = vec![video.clone(), pic.clone(), entry("m_3", "assets/f.ttf", "font", None, (0, 0))];
    let ids: Vec<String> = ["m_1", "m_2", "m_3", "m_9"].iter().map(|s| s.to_string()).collect();
    let (est, plans) = estimate(&entries, &ids, "claude-haiku-5-5").unwrap();
    assert_eq!(est.model, "claude-haiku-5-5");
    assert_eq!(plans.len(), 2);
    assert_eq!(est.skipped.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["m_3", "m_9"]);
    // Video: 6 frames of 768x432 = ceil(331776 / 750) = 443 tokens + 12 for the label each;
    // the transcript: one segment of 7 CJK characters + 10.
    let v = &est.items[0];
    assert_eq!((v.images, v.transcript), (6, true));
    assert_eq!(v.input_tokens, PROMPT_TOKENS + FACTS_TOKENS + 6 * (443 + 12) + 17);
    // Picture: 1024x768 = 1049 tokens.
    let i = &est.items[1];
    assert_eq!((i.images, i.input_tokens), (1, PROMPT_TOKENS + FACTS_TOKENS + 1049 + 12));
    let cost = |input: u64, output: u64, (p_in, p_out): (f64, f64)| {
        ((input as f64 + PROMPT_TOKENS as f64 * 0.25) * p_in + output as f64 * p_out) / 1e6
    };
    let haiku = (0.10, 0.50);
    let expected = cost(v.input_tokens, OUTPUT_TOKENS_VIDEO, haiku) + cost(i.input_tokens, OUTPUT_TOKENS_OTHER, haiku);
    assert!((est.total_usd - expected).abs() < 2e-6, "{} vs {expected}", est.total_usd);
    // The model changes the price only.
    let (opus, _) = estimate(&entries, &ids, "claude-opus-5-5").unwrap();
    assert_eq!(opus.items, est.items);
    let expected = cost(v.input_tokens, OUTPUT_TOKENS_VIDEO, (4.0, 20.0)) + cost(i.input_tokens, OUTPUT_TOKENS_OTHER, (4.0, 20.0));
    assert!((opus.total_usd - expected).abs() < 2e-6);
    assert!(opus.total_usd > 30.0 * est.total_usd);
    assert!(estimate(&entries, &ids, "gpt-9").is_err());
    for m in MODELS {
        assert!(prices(m).is_some(), "{m} has a price");
    }
}

#[test]
fn a_long_transcript_is_cut_at_a_segment() {
    let words: Vec<TimedWord> = (0..400)
        .map(|i| TimedWord { text: "一二三四五六七八九十十一十二十三十四。".into(), start_ms: i * 1000, end_ms: i * 1000 + 900 })
        .collect();
    let mut e = entry("m_1", "assets/a.mp4", "video", Some(400_000), (1280, 720));
    e.transcript = Some(transcript_from_words(&e.key, None, &words));
    let t = plan(&e).unwrap().transcript.unwrap();
    assert!(t.truncated);
    assert!(t.segments.iter().map(|s| s.text.chars().count()).sum::<usize>() <= MAX_TRANSCRIPT_CHARS);
    assert!(t.text.chars().count() <= MAX_TRANSCRIPT_CHARS);
}

#[test]
fn base64_matches_the_standard() {
    assert_eq!(base64(b""), "");
    assert_eq!(base64(b"f"), "Zg==");
    assert_eq!(base64(b"fo"), "Zm8=");
    assert_eq!(base64(b"foo"), "Zm9v");
    assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    assert_eq!(base64(&[0xff, 0xfe, 0x00]), "//4A");
}

const FAKE_PYTHON: &str = r#"#!/bin/sh
dir="$(dirname "$0")"
while [ $# -gt 0 ]; do
  if [ "$1" = "--request" ]; then cp "$2" "$dir/request.json"; fi
  shift
done
cat "$dir/reply.json"
"#;

fn fake_helper(name: &str) -> (PathBuf, LlmHelper) {
    let dir = std::env::temp_dir().join(format!("vimmer-understand-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let python = dir.join("python");
    fs::write(&python, FAKE_PYTHON).unwrap();
    fs::set_permissions(&python, fs::Permissions::from_mode(0o755)).unwrap();
    let mut helper = LlmHelper::locate(Some(&python)).unwrap();
    helper.dir = dir.join("helper");
    (dir, helper)
}

/// Every string anywhere in `v`.
fn strings(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => out.push(s.clone()),
        Value::Array(a) => a.iter().for_each(|x| strings(x, out)),
        Value::Object(o) => o.iter().for_each(|(k, x)| {
            out.push(k.clone());
            strings(x, out)
        }),
        _ => {}
    }
}

#[test]
fn the_helper_is_given_this_file_only_with_no_path_and_no_project_name() {
    let (dir, helper) = fake_helper("privacy");
    // A project folder whose name and other files must not be sent.
    let project = dir.join("Secret Holiday Project");
    fs::create_dir_all(project.join("assets")).unwrap();
    let mut other = with_transcript(entry("m_other", "assets/OTHER-diary.mp4", "video", Some(4000), (640, 360)), "别的素材的秘密台词");
    other.understanding = Some(to_understanding(
        &Described {
            model: "m".into(),
            summary: "OTHER-SUMMARY".into(),
            tags: vec!["OTHER-TAG".into()],
            shots: vec![],
            quality: Quality { usable: true, notes: String::new() },
            usage: Usage::default(),
            warnings: vec![],
        },
        &other.key,
        "video",
        Some(4000),
        "m",
        1,
    ));
    let mine = with_transcript(entry("m_mine", "assets/sub/beach.mp4", "video", Some(9_000), (1280, 720)), "今天我们来看海。");
    let entries = vec![other, mine.clone()];
    let (_, plans) = estimate(&entries, &["m_mine".to_string()], "claude-haiku-5-5").unwrap();
    let images: Vec<Vec<u8>> = (0..6).map(|i| vec![0xff, 0xd8, i]).collect();
    let req = request(&mine, &plans[0], &images, "claude-haiku-5-5", "zh");
    fs::write(dir.join("reply.json"), json!({"ok": true, "summary": "海", "tags": [], "shots": [], "quality": {"usable": true, "notes": ""}, "usage": {"cost_usd": 0.001}}).to_string()).unwrap();
    describe(&helper, &req, &dir.join("work"), &limits(), None).unwrap();

    // The exact payload the helper was given.
    let given: Value = serde_json::from_str(&fs::read_to_string(dir.join("request.json")).unwrap()).unwrap();
    assert_eq!(given, req);
    let mut all = Vec::new();
    strings(&given, &mut all);
    let text = all.join("\n");
    for forbidden in [
        "/", // no path of any kind: not absolute, not project-relative (the base64 below is checked apart)
        "Secret Holiday Project",
        "Secret",
        project.to_str().unwrap(),
        "assets",
        "OTHER",
        "别的素材",
        "m_other",
        "m_mine",
        "media.json",
    ] {
        // Allowed: the frames' base64 data and their media type.
        let hit = all.iter().any(|s| s != "image/jpeg" && s.contains(forbidden) && !is_base64_frame(&given, s));
        assert!(!hit, "`{forbidden}` was sent:\n{text}");
    }
    let keys: Vec<&String> = given.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["asset", "effort", "frames", "language", "max_tokens", "model", "timeout_secs", "transcript"]);
    assert_eq!(given["asset"], json!({"name": "beach.mp4", "kind": "video", "duration_ms": 9000, "width": 1280, "height": 720, "has_audio": true}));
    assert_eq!(given["transcript"]["text"], "今天我们来看海。");
    let frames = given["frames"].as_array().unwrap();
    assert_eq!(frames.len(), 6);
    for (i, f) in frames.iter().enumerate() {
        assert_eq!(f.as_object().unwrap().len(), 3);
        assert_eq!(f["data"], base64(&images[i]));
    }
    // The request file is not left behind.
    assert!(fs::read_dir(dir.join("work")).unwrap().next().is_none());
    let _ = fs::remove_dir_all(dir);
}

fn is_base64_frame(req: &Value, s: &str) -> bool {
    req["frames"].as_array().is_some_and(|f| f.iter().any(|x| x["data"] == s))
}

#[test]
fn replies_are_parsed_and_failures_keep_their_kind_and_cost() {
    let ok = json!({"ok": true, "model": "claude-haiku-5-5", "summary": "海边", "tags": ["海"],
        "shots": [{"start_ms": 0, "end_ms": 4200, "text": "远景"}], "quality": {"usable": false, "notes": "糊"},
        "usage": {"input_tokens": 3000, "output_tokens": 400, "cost_usd": 0.0005}, "warnings": ["w"]});
    let d = parse_reply(&format!("noise\n{ok}\n")).unwrap();
    assert_eq!(d.shots, [Span { start_ms: 0, end_ms: 4200, text: "远景".into() }]);
    assert_eq!((d.quality.usable, d.usage.cost_usd, d.warnings.len()), (false, 0.0005, 1));
    let bad = json!({"ok": false, "error": {"kind": "rate_limit", "message": "slow"}, "usage": {"cost_usd": 0.0}});
    let f = parse_reply(&bad.to_string()).unwrap_err();
    assert_eq!((f.kind.as_str(), f.is_fatal()), ("rate_limit", false));
    let f = parse_reply(&json!({"ok": false, "error": {"kind": "auth", "message": "no"}}).to_string()).unwrap_err();
    assert!(f.is_fatal());
    assert_eq!(parse_reply("Traceback ...").unwrap_err().kind, "helper");
}

#[test]
fn the_stored_field_is_checked_again() {
    let d = Described {
        model: String::new(),
        summary: "  海边日落 ".into(),
        tags: ["a", "a", " b ", "", "c", "d", "e", "f", "g", "h", "i"].map(String::from).to_vec(),
        shots: vec![
            Span { start_ms: 5000, end_ms: 99_000, text: "late".into() },
            Span { start_ms: 0, end_ms: 6000, text: "first".into() },
            Span { start_ms: 20_000, end_ms: 30_000, text: "outside".into() },
            Span { start_ms: 1000, end_ms: 2000, text: " ".into() },
        ],
        quality: Quality { usable: true, notes: String::new() },
        usage: Usage::default(),
        warnings: vec![],
    };
    let u = to_understanding(&d, "k", "video", Some(9_000), "claude-haiku-5-5", 42);
    assert_eq!((u.key.as_str(), u.model.as_str(), u.at_ms, u.summary.as_str()), ("k", "claude-haiku-5-5", 42, "海边日落"));
    assert_eq!(u.tags, ["a", "b", "c", "d", "e", "f", "g", "h"]);
    assert_eq!(
        u.shots.iter().map(|s| (s.start_ms, s.end_ms, s.text.as_str())).collect::<Vec<_>>(),
        [(0, 6000, "first"), (6000, 9000, "late")]
    );
    assert!(to_understanding(&d, "k", "image", None, "m", 1).shots.is_empty());
}

#[test]
fn the_helper_script_is_installed_with_the_others() {
    let (dir, helper) = fake_helper("install");
    helper.install_files().unwrap();
    let installed = fs::read_to_string(helper.understand_script_path()).unwrap();
    assert_eq!(installed, crate::generate::UNDERSTAND_SCRIPT);
    let cmd = helper.understand_command(Path::new("/r.json"), None);
    let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
    assert_eq!(args[0], "-I");
    assert!(args[1].ends_with("understand_media.py"));
    let _ = fs::remove_dir_all(dir);
}
