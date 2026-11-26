//! `vimmer generate-from-media` with a stand-in helper (no network, no real key), and the
//! end-to-end check without the API: two generated clips with a hand-written `understanding`, a
//! canned model reply → `--out timeline.json` → `vimmer resolve` gives the expected frames.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

use serde_json::{json, Value};
use vimmer_storyboard::generate::ENV_API_KEY;

/// ffmpeg with an ffprobe next to it, from PATH.
fn ffmpeg() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join("ffmpeg"))
        .find(|p| p.is_file() && p.with_file_name("ffprobe").is_file())
}

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Self {
        let d = std::env::temp_dir().join(format!("vimmer-cli-cut-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("proj/assets")).unwrap();
        fs::create_dir_all(d.join("public")).unwrap();
        fs::write(d.join("proj/project.json"), r#"{"name": "旅行小样", "lang": "zh"}"#).unwrap();
        let python = d.join("python");
        // Saves the request it got, prints the prepared reply.
        fs::write(&python, "#!/bin/sh\nd=$(dirname \"$0\")\nwhile [ $# -gt 0 ]; do [ \"$1\" = --request ] && cp \"$2\" \"$d/request.json\"; shift; done\ncat \"$d/reply.json\"\n").unwrap();
        fs::set_permissions(&python, fs::Permissions::from_mode(0o755)).unwrap();
        Dir(d)
    }
    fn proj(&self) -> PathBuf {
        self.0.join("proj")
    }
    fn reply(&self, cut: &Value) {
        let body = json!({"ok": true, "reply_json": cut.to_string(), "model": "claude-opus-5-5", "stop_reason": "end_turn", "warnings": [],
            "usage": {"input_tokens": 3000, "output_tokens": 800, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0, "cost_usd": 0.028}});
        fs::write(self.0.join("reply.json"), body.to_string() + "\n").unwrap();
    }
    fn run(&self, extra: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_vimmer"))
            .arg("generate-from-media")
            .arg(self.proj())
            .args(["--intent", "10 秒的海边小样，配上原声", "--tts", "say", "--llm-python"])
            .arg(self.0.join("python"))
            .args(extra)
            .env(ENV_API_KEY, "sk-fake-test-value-000")
            .output()
            .unwrap()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn json_of(out: &Output) -> Value {
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!("not JSON ({e}): {}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
    })
}

/// A media list written by hand (no ffmpeg needed): one analyzed clip with speech.
fn hand_manifest(d: &Dir) {
    fs::write(d.proj().join("assets/talk.mp4"), b"x").unwrap();
    let m = json!({"version": 1, "assets": [{"id": "m_talk0001", "path": "assets/talk.mp4", "kind": "video", "key": "k1", "bytes": 1,
        "modifiedMs": 1, "durationMs": 9000, "width": 1920, "height": 1080, "hasAudio": true, "addedMs": 1,
        "understanding": {"key": "k1", "summary": "一个人在海边说话", "tags": ["海边"], "shots": [{"startMs": 0, "endMs": 9000, "text": "中景"}]},
        "transcript": {"key": "k1", "text": "这里的海真美", "segments": [{"startMs": 1000, "endMs": 3500, "text": "这里的海真美"}]}}]});
    fs::write(d.proj().join("media.json"), m.to_string()).unwrap();
}

#[test]
fn the_cli_prints_the_checked_proposal_and_sends_only_text() {
    let d = Dir::new("json");
    hand_manifest(&d);
    d.reply(&json!({"status": "ok", "explanation": "保留原声。", "title": "海边", "scenes": [
        {"asset": "asset:m_talk0001", "start_ms": 900, "end_ms": 3800, "text": "海边", "narration": "", "reason": "她说这里的海真美"}]}));
    let out = d.run(&["--json", "--seconds", "10"]);
    let v = json_of(&out);
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["scenes"][0]["sound"], "speech");
    assert_eq!(v["scenes"][0]["speech"], "这里的海真美");
    assert_eq!(v["timeline"]["scenes"][0]["video"], json!({"src": "asset:m_talk0001", "trim_start_ms": 900, "trim_end_ms": 3800, "volume": 1}));
    assert_eq!(v["usage"]["cost_usd"], 0.056, "two calls");
    // 2.9 s against a 10 s target: one repair, then a warning (the stand-in always says the same).
    assert_eq!(v["retries"], 1);
    assert_eq!(v["warnings"].as_array().unwrap().len(), 1);
    let req = fs::read_to_string(d.0.join("request.json")).unwrap();
    for absent in [d.0.to_str().unwrap(), "旅行小样", "assets/", "base64", "image/jpeg"] {
        assert!(!req.contains(absent), "the request contains {absent}");
    }
    assert!(req.contains("这里的海真美"));
}

#[test]
fn the_estimate_sends_nothing_and_a_project_without_a_list_is_explained() {
    let d = Dir::new("estimate");
    let out = d.run(&["--json"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(json_of(&out)["error"]["message"].as_str().unwrap().contains("has no media list (media.json); run `vimmer assets scan"));
    hand_manifest(&d);
    let out = d.run(&["--estimate", "--seconds", "30"]);
    assert!(out.status.success());
    let e = json_of(&out);
    assert_eq!((e["files"].as_u64(), e["unanalyzed"].as_u64()), (Some(1), Some(0)));
    assert!(e["typicalUsd"].as_f64().unwrap() > 0.0);
    assert!(!d.0.join("request.json").exists(), "nothing was sent");
}

/// End to end without the API: real clips, the real media list, a canned reply, `vimmer resolve`.
#[test]
fn a_canned_cut_over_two_generated_clips_resolves_to_the_expected_frames() {
    let Some(ffmpeg) = ffmpeg() else {
        eprintln!("skipped, no ffmpeg/ffprobe on PATH");
        return;
    };
    let d = Dir::new("e2e");
    let make = |name: &str, args: &[&str]| {
        let ok = Command::new(&ffmpeg).args(["-v", "error", "-y"]).args(args).arg(d.proj().join("assets").join(name)).status().unwrap();
        assert!(ok.success(), "ffmpeg {name}");
    };
    // talk.mp4: 4 s with a tone (stands for speech); sea.mp4: 3 s, no sound.
    make("talk.mp4", &["-f", "lavfi", "-i", "testsrc2=size=320x180:rate=30:duration=4", "-f", "lavfi", "-i", "sine=frequency=440:duration=4", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"]);
    make("sea.mp4", &["-f", "lavfi", "-i", "testsrc=size=320x180:rate=30:duration=3", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-an"]);
    let scan = Command::new(env!("CARGO_BIN_EXE_vimmer")).args(["assets", "scan"]).arg(d.proj()).arg("--ffmpeg").arg(&ffmpeg).output().unwrap();
    assert!(scan.status.success(), "{}", String::from_utf8_lossy(&scan.stderr));

    // The descriptions a model would have written, with the files' real content keys.
    let path = d.proj().join("media.json");
    let mut m: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let mut ids = std::collections::HashMap::new();
    for e in m["assets"].as_array_mut().unwrap() {
        let key = e["key"].as_str().unwrap().to_string();
        let name = e["path"].as_str().unwrap().rsplit('/').next().unwrap().to_string();
        ids.insert(name.clone(), e["id"].as_str().unwrap().to_string());
        if name == "talk.mp4" {
            e["understanding"] = json!({"key": key, "summary": "一个人对着镜头说话", "tags": ["人物"], "shots": [{"startMs": 0, "endMs": 4000, "text": "中景，人物讲话"}]});
            e["transcript"] = json!({"key": key, "text": "欢迎来到海边", "segments": [{"startMs": 500, "endMs": 3000, "text": "欢迎来到海边"}]});
        } else {
            e["understanding"] = json!({"key": key, "summary": "海浪", "tags": ["海"], "shots": [{"startMs": 0, "endMs": 3000, "text": "海浪近景"}]});
        }
    }
    fs::write(&path, serde_json::to_string_pretty(&m).unwrap()).unwrap();
    let (talk, sea) = (&ids["talk.mp4"], &ids["sea.mp4"]);
    assert_eq!(m["assets"][0]["durationMs"].as_u64().map(|_| ()), Some(()));

    d.reply(&json!({"status": "ok", "explanation": "先说话，再接海浪。", "title": "海边", "scenes": [
        {"asset": format!("asset:{talk}"), "start_ms": 0, "end_ms": 3500, "text": "", "narration": "", "reason": "开场的讲话"},
        {"asset": format!("asset:{sea}"), "start_ms": 1000, "end_ms": 3000, "text": "海边", "narration": "", "reason": "海浪收尾"}]}));
    let out = d.run(&["--json", "--seconds", "6", "--out"]);
    assert!(!out.status.success(), "--out needs a value");
    let timeline_path = d.proj().join("timeline.json");
    let out = d.run(&["--json", "--seconds", "6", "--out", timeline_path.to_str().unwrap()]);
    let v = json_of(&out);
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["retries"], 0);
    assert_eq!(v["totalMs"], 5500);
    assert_eq!(v["scenes"][0]["sound"], "speech");
    assert_eq!(v["scenes"][1]["sound"], "none");

    let res = Command::new(env!("CARGO_BIN_EXE_vimmer"))
        .arg("resolve")
        .arg(&timeline_path)
        .args(["--json", "--tts", "say", "--public-dir"])
        .arg(d.0.join("public"))
        .arg("--ffmpeg")
        .arg(&ffmpeg)
        .output()
        .unwrap();
    let r = json_of(&res);
    assert_eq!(r["ok"], true, "{r}");
    let scenes = r["resolved"]["scenes"].as_array().unwrap();
    let frames: Vec<u64> = scenes.iter().map(|s| s["frames"].as_u64().unwrap()).collect();
    // 3.5 s of talk.mp4 (its own sound, follows the clip) and 2 s of sea.mp4: 105 + 60 frames.
    assert_eq!(frames, [105, 60]);
    assert_eq!(r["resolved"]["total_frames"], 165);
    assert_eq!(scenes[0]["mode"], "clip");
    assert_eq!(scenes[0]["clip"]["play_frames"], 105);
    assert_eq!(scenes[1]["clip"]["hold_frames"], 0);
    assert_eq!(r["resolved"]["timeline"]["scenes"][0]["video"]["volume"], 1.0);
}
