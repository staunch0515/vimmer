//! "按素材出片" in the app, with a stand-in Python (it prints `reply.json` with `@ENV@` replaced
//! by the key it was given). No network, no real key.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::Mutex as StdMutex;

use super::*;
use vimmer_storyboard::generate::ENV_API_KEY;

const FAKE_PYTHON: &str = r#"#!/bin/sh
dir=$(dirname "$0")
echo run >> "$dir/runs"
while [ $# -gt 0 ]; do
  if [ "$1" = "--request" ]; then cp "$2" "$dir/request.json"; fi
  shift
done
sed "s/@ENV@/$ANTHROPIC_API_KEY/g" "$dir/reply.json"
"#;
const FAKE_KEY: &str = "sk-fake-test-value-000";

fn entries() -> Vec<ManifestEntry> {
    serde_json::from_value(json!([
        {"id": "m_sea", "path": "assets/sea.mp4", "kind": "video", "key": "k1", "bytes": 1, "modifiedMs": 1, "durationMs": 20000,
         "width": 1920, "height": 1080, "hasAudio": false,
         "understanding": {"key": "k1", "summary": "海边日落", "tags": ["海"], "shots": [{"startMs": 0, "endMs": 20000, "text": "远景"}]}},
        {"id": "m_raw", "path": "assets/raw.mp4", "kind": "video", "key": "k2", "bytes": 1, "modifiedMs": 1, "durationMs": 8000,
         "width": 1920, "height": 1080, "hasAudio": true},
        {"id": "m_song", "path": "assets/song.mp3", "kind": "audio", "key": "k3", "bytes": 1, "modifiedMs": 1, "durationMs": 8000}
    ]))
    .unwrap()
}

fn args(ids: Option<&[&str]>) -> CutArgs {
    CutArgs {
        intent: "10 秒的海边小样".into(),
        ids: ids.map(|i| i.iter().map(|s| s.to_string()).collect()),
        target_seconds: Some(10),
        orientation: None,
        model: "claude-sonnet-5-5".into(),
        confirmed: true,
    }
}

struct Fixture {
    dir: PathBuf,
}

impl Fixture {
    fn new(name: &str, cut: &Value) -> Self {
        let dir = std::env::temp_dir().join(format!("vimmer-desktop-cut-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let python = dir.join("python");
        fs::write(&python, FAKE_PYTHON).unwrap();
        fs::set_permissions(&python, fs::Permissions::from_mode(0o755)).unwrap();
        let reply = json!({"ok": true, "reply_json": cut.to_string(), "model": "claude-sonnet-5-5", "stop_reason": "end_turn",
            "warnings": ["a note with @ENV@ inside"],
            "usage": {"input_tokens": 2000, "output_tokens": 500, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0, "cost_usd": 0.009}});
        fs::write(dir.join("reply.json"), reply.to_string() + "\n").unwrap();
        Self { dir }
    }

    fn env(&self) -> CutEnv {
        let mut helper = LlmHelper::locate(Some(&self.dir.join("python"))).unwrap();
        helper.dir = self.dir.join("files");
        helper.env.set(ENV_API_KEY, FAKE_KEY);
        CutEnv { helper, work_dir: self.dir.join("work"), tts: TtsEngine::Say }
    }

    fn runs(&self) -> usize {
        fs::read_to_string(self.dir.join("runs")).map_or(0, |s| s.lines().count())
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn good() -> Value {
    json!({"status": "ok", "explanation": "海边 @ENV@", "title": "海边", "scenes": [
        {"asset": "asset:m_sea", "start_ms": 0, "end_ms": 6000, "text": "海边", "narration": "", "reason": "日落远景"},
        {"asset": "asset:m_raw", "start_ms": 0, "end_ms": 4000, "text": "", "narration": "", "reason": "名字看起来是海边"}]})
}

#[test]
fn a_cut_comes_back_as_the_cli_proposal_with_the_key_scrubbed() {
    let fx = Fixture::new("ok", &good());
    let stages = StdMutex::new(Vec::new());
    let v = run_cut(&fx.env(), &entries(), &args(Some(&["m_sea", "m_raw"])), Language::Zh, &Limits::none(), Some(FAKE_KEY), &|p| {
        stages.lock().unwrap().push(p.stage)
    });
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["totalMs"], 10_000);
    assert_eq!(v["unanalyzed"], 1);
    assert_eq!(v["scenes"][1]["analyzed"], false);
    assert_eq!(v["timeline"]["scenes"][0]["duration_mode"], "clip");
    assert_eq!(*stages.lock().unwrap(), ["asking", "checking"]);
    let text = v.to_string();
    assert!(!text.contains(FAKE_KEY), "the key is scrubbed");
    // The request: text only, no path of this machine, no image data.
    let req = fs::read_to_string(fx.dir.join("request.json")).unwrap();
    assert!(!req.contains(FAKE_KEY));
    assert!(!req.contains(fx.dir.to_str().unwrap()));
    assert!(!req.contains("image/jpeg") && !req.contains("base64"));
    assert_eq!(fx.runs(), 1);
}

#[test]
fn a_cancelled_run_stops_without_a_proposal() {
    let fx = Fixture::new("cancel", &good());
    let limits = Limits { timeout: None, cancelled: Arc::new(|| true) };
    let v = run_cut(&fx.env(), &entries(), &args(None), Language::Zh, &limits, None, &|_| {});
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"]["kind"], "cancelled");
}

#[test]
fn bad_values_never_reach_the_helper() {
    let fx = Fixture::new("bad", &good());
    for (a, want) in [
        (CutArgs { intent: " ".into(), ..args(None) }, "Say what the video should be"),
        (CutArgs { model: "gpt-9".into(), ..args(None) }, "Unknown model gpt-9."),
        (CutArgs { target_seconds: Some(601), ..args(None) }, "between 3 and 600 seconds"),
        (CutArgs { orientation: Some("square".into()), ..args(None) }, "Unknown orientation `square`."),
        (CutArgs { ids: Some(vec![]), ..args(None) }, "Select between 1 and 200 files."),
    ] {
        let v = run_cut(&fx.env(), &entries(), &a, Language::Zh, &Limits::none(), None, &|_| {});
        assert_eq!(v["error"]["kind"], "input");
        assert!(v["error"]["message"].as_str().unwrap().contains(want), "{v}");
    }
    assert_eq!(fx.runs(), 0);
}

#[test]
fn the_estimate_says_what_is_sent_and_what_stops_a_start() {
    let view = estimate_view(&entries(), &args(Some(&["m_sea", "m_raw", "m_song"])), Language::Zh, None).unwrap();
    assert_eq!((view.estimate.files, view.estimate.unanalyzed), (2, 1));
    assert_eq!(view.estimate.skipped.len(), 1);
    assert!(!view.sends_images);
    assert!(view.problem.is_none());
    let v = serde_json::to_value(&view).unwrap();
    assert_eq!(v["sendsImages"], false);
    assert!(v["typicalUsd"].as_f64().unwrap() > 0.0);
    let none = estimate_view(&entries(), &args(Some(&["m_song"])), Language::Zh, None).unwrap();
    assert!(none.problem.unwrap().contains("None of the selected files can be used"));
    let nothing_analyzed = estimate_view(&entries()[1..], &args(None), Language::Zh, None).unwrap();
    assert!(nothing_analyzed.problem.unwrap().contains("have been analyzed yet"));
    let no_key = estimate_view(&entries(), &args(None), Language::Zh, Some(NO_KEY_MESSAGE.into())).unwrap();
    assert_eq!(no_key.problem.as_deref(), Some(NO_KEY_MESSAGE));
}
