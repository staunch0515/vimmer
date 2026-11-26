//! `vimmer resolve --json` prints exactly the `vimmer-resolve/1` object of the library call
//! (`vimmer_scheduler::resolve_without_render`), which the desktop command `resolve_timeline`
//! returns too (`docs/P1-解析接口.md`). Inputs are fixed where they can be: each run gets a fresh
//! public dir (`assets` linked to the real one, no narration or beat cache), so narration is
//! estimated (a pure formula), beats are pending, and only the committed clips are probed (real
//! ffprobe; those tests are skipped without one).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use serde_json::{json, Value};
use vimmer_media::{FfmpegProbe, SaySpeech, TtsEngine};
use vimmer_scheduler::{
    resolve_without_render, MeasureEnv, MeasureMode, RenderOptions, RESOLVE_SCHEMA,
};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// ffmpeg with an ffprobe next to it, from PATH.
fn ffmpeg() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join("ffmpeg"))
        .find(|p| p.is_file() && p.with_file_name("ffprobe").is_file())
}

/// A fresh public dir with `assets` linked to the real one; removed on drop.
struct Sandbox {
    root: PathBuf,
    public: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("vimmer-cli-resolve-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let public = root.join("public");
        fs::create_dir_all(&public).unwrap();
        std::os::unix::fs::symlink(
            repo()
                .join("remotion-renderer/public/assets")
                .canonicalize()
                .unwrap(),
            public.join("assets"),
        )
        .unwrap();
        Sandbox { root, public }
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn fixture(name: &str) -> String {
    fs::read_to_string(repo().join(format!("fixtures/{name}.json"))).unwrap()
}

/// `vimmer resolve <timeline> --tts say --public-dir … [--ffmpeg …] <extra>`, the timeline on stdin
/// when `file` is `None`.
fn cli(sb: &Sandbox, file: Option<&Path>, stdin: &str, extra: &[&str]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_vimmer"));
    cmd.arg("resolve")
        .arg(file.map_or_else(|| PathBuf::from("-"), Path::to_path_buf))
        .arg("--public-dir")
        .arg(&sb.public)
        .args(extra);
    if !extra.contains(&"--tts") {
        cmd.args(["--tts", "say"]);
    }
    if let Some(f) = ffmpeg() {
        cmd.arg("--ffmpeg").arg(f);
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn json_of(out: &Output) -> Value {
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "not JSON ({e}): {}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    })
}

/// The library call the CLI makes, with the CLI's settings for a timeline on stdin.
fn library(sb: &Sandbox, timeline: &str, mode: MeasureMode) -> Value {
    let opts = RenderOptions {
        tts: Some(TtsEngine::Say),
        ..RenderOptions::default()
    };
    let settings = serde_json::from_str::<vimmer_dsl::VideoTimeline>(timeline)
        .ok()
        .and_then(|t| t.settings);
    let mut cfg = opts.config(
        settings.as_ref(),
        &vimmer_scheduler::process_env,
        sb.root.join("w"),
        sb.root.join("o.mp4"),
        sb.root.clone(),
    );
    cfg.public_dir = sb.public.clone();
    if let Some(f) = ffmpeg() {
        cfg.ffmpeg = f;
    }
    let cfg = cfg.absolutized().unwrap();
    let probe = Arc::new(FfmpegProbe {
        binary: cfg.ffmpeg.clone(),
    });
    let speech = Arc::new(SaySpeech {
        ffmpeg: cfg.ffmpeg.clone(),
        ..SaySpeech::default()
    });
    let env = MeasureEnv::new(cfg, probe, speech);
    let tl = serde_json::from_str(timeline).unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let r = rt
        .block_on(resolve_without_render(&tl, &env, mode))
        .unwrap();
    // Through the text, as every caller gets it (`to_value` would widen the f32 fields).
    serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap()
}

fn scene<'a>(v: &'a Value, id: &str) -> &'a Value {
    v["resolved"]["scenes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == id)
        .unwrap_or_else(|| panic!("no scene `{id}`"))
}

/// The CLI's JSON is the library's object, for the four fixtures the step names.
#[test]
fn json_is_the_library_resolution() {
    let clips_ok = ffmpeg().is_some();
    for name in [
        "spoken-lines-demo",
        "beats-sfx-demo",
        "video-clips-demo",
        "brand-templates-demo",
    ] {
        if name.starts_with("video-") && !clips_ok {
            eprintln!("{name}: skipped, no ffmpeg/ffprobe on PATH");
            continue;
        }
        let raw = fixture(name);
        let cli_sb = Sandbox::new(&format!("cli-{name}"));
        let out = cli(&cli_sb, None, &raw, &["--json"]);
        assert_eq!(
            out.status.code(),
            Some(0),
            "{name}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let got = json_of(&out);
        let lib_sb = Sandbox::new(&format!("lib-{name}"));
        let want = library(&lib_sb, &raw, MeasureMode::Fast);
        assert_eq!(got, want, "{name}: CLI and library differ");
        assert_eq!(got["schema"], RESOLVE_SCHEMA);
        assert_eq!(got["ok"], true);
        assert_eq!(got["mode"], "fast");
        assert_eq!(got["has_errors"], false, "{name}: {}", got["problems"]);
        // Fast on a cold cache synthesizes nothing and makes no narration cache.
        assert_eq!(got["stats"]["synthesized"], 0);
        assert!(!cli_sb.public.join("generated/tts").exists(), "{name}");
    }
}

#[test]
fn fixed_inputs_give_known_answers() {
    // Narration is estimated on a cold cache: the scene is marked, and so is the whole.
    let sb = Sandbox::new("spoken");
    let v = json_of(&cli(&sb, None, &fixture("spoken-lines-demo"), &["--json"]));
    let headline = scene(&v, "headline");
    assert_eq!(headline["stored_ms"], 3000);
    assert_eq!(headline["mode"], "speech");
    assert_eq!(headline["driver"]["kind"], "speech");
    assert_eq!(headline["driver"]["estimated"], true);
    assert_eq!(headline["estimated"], true);
    assert_eq!(v["resolved"]["estimated"], true);
    assert_eq!(v["stats"]["estimated"], 3);
    assert!(v["measurements"]["speech"]["headline"]["source"].is_null());
    // An estimate is not attached as the scene's audio.
    let tl_scene = &v["resolved"]["timeline"]["scenes"][0];
    assert!(
        tl_scene.get("audio").is_none_or(Value::is_null),
        "{tl_scene}"
    );

    // Beats are not cached: pending, cuts not snapped, and that is an estimate too.
    let sb = Sandbox::new("beats");
    let v = json_of(&cli(&sb, None, &fixture("beats-sfx-demo"), &["--json"]));
    assert_eq!(v["beats"]["state"], "pending");
    assert_eq!(v["resolved"]["beats_pending"], true);
    assert_eq!(v["resolved"]["estimated"], true);
    assert!(v["resolved"]["scenes"]
        .as_array()
        .unwrap()
        .iter()
        .all(|s| s.get("snapped").is_none()));
    assert!(v["problems"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["code"] == "beat_sync.pending" && p["estimated"] == true));

    // Template scenes are expanded in the resolved timeline.
    let sb = Sandbox::new("brand");
    let v = json_of(&cli(
        &sb,
        None,
        &fixture("brand-templates-demo"),
        &["--json"],
    ));
    for s in v["resolved"]["timeline"]["scenes"].as_array().unwrap() {
        assert!(s.get("template").is_none_or(Value::is_null), "{}", s["id"]);
    }

    // Clips: the committed files, probed.
    if ffmpeg().is_some() {
        let sb = Sandbox::new("clips");
        let v = json_of(&cli(&sb, None, &fixture("video-clips-demo"), &["--json"]));
        let looped = &scene(&v, "loop")["clip"];
        assert_eq!(looped["fit_time"], "loop");
        assert_eq!(looped["span_frames"], 54);
        assert_eq!(looped["play_frames"], 40);
        assert_eq!(looped["hold_frames"], 14);
        let frozen = &scene(&v, "freeze")["clip"];
        assert_eq!(frozen["fit_time"], "freeze");
        assert_eq!(frozen["hold_frames"], 24);
        assert_eq!(v["resolved"]["total_frames"], 375);
        assert_eq!(v["resolved"]["estimated"], false);
    }
}

#[test]
fn the_human_report_lists_scenes_total_and_problems() {
    let sb = Sandbox::new("human");
    let out = cli(&sb, None, &fixture("spoken-lines-demo"), &[]);
    assert_eq!(out.status.code(), Some(0));
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        text.starts_with("resolved (fast), 3 scenes at 30 fps, narration engine say (--tts)\n"),
        "{text}"
    );
    assert!(text.contains("headline"), "{text}");
    assert!(text.contains("3.00 s → ≈"), "{text}");
    assert!(text.contains("(estimated): stretched to fit"), "{text}");
    assert!(text.contains("\ntotal: ≈"), "{text}");
    assert!(text.contains("problems:\n"), "{text}");
}

#[test]
fn exit_codes() {
    let sb = Sandbox::new("exit");
    // An error in the result: exit 1, still the full JSON.
    let bad = r#"{"fps":30,"resolution":{"width":1920,"height":1080},
      "scenes":[{"id":"a","duration_ms":0,"text":"a"},{"id":"b","duration_ms":1000,"text":"b"}]}"#;
    let out = cli(&sb, None, bad, &["--json"]);
    assert_eq!(out.status.code(), Some(1));
    let v = json_of(&out);
    assert_eq!(v["ok"], true);
    assert_eq!(v["has_errors"], true);
    let p = v["problems"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["severity"] == "error")
        .unwrap();
    assert_eq!(p["scene"], "a");
    assert_eq!(p["from"], "resolve");
    // Not a timeline: exit 2, `ok: false`.
    let out = cli(&sb, None, "{", &["--json"]);
    assert_eq!(out.status.code(), Some(2));
    let v = json_of(&out);
    assert_eq!(
        v,
        json!({"schema": RESOLVE_SCHEMA, "ok": false, "errors": [v["errors"][0].clone()]})
    );
    assert!(v["errors"][0]
        .as_str()
        .unwrap()
        .starts_with("cannot parse the timeline"));
    // Strict narration that cannot be made: exit 2, `ok: false`, the render's message.
    let narrated = r#"{"fps":30,"resolution":{"width":1920,"height":1080},
      "scenes":[{"id":"a","duration_ms":1000,"text":"Hello there","narration":{}}]}"#;
    let out = cli(
        &sb,
        None,
        narrated,
        &[
            "--json",
            "--mode",
            "strict",
            "--tts",
            "kokoro",
            "--kokoro-python",
            "/nonexistent/python",
            "--kokoro-models",
            "/nonexistent/models",
        ],
    );
    assert_eq!(
        out.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let v = json_of(&out);
    assert_eq!(v["ok"], false);
    assert!(!v["errors"][0].as_str().unwrap().is_empty());
}

/// A Studio project: its files are found in the project, and their lengths come from its
/// `media.json` (a length the probe would not give proves it), without a probe.
#[test]
fn a_project_takes_lengths_from_its_media_list() {
    if ffmpeg().is_none() {
        eprintln!("skipped, no ffmpeg/ffprobe on PATH");
        return;
    }
    let sb = Sandbox::new("project");
    let project = sb.root.join("Film");
    fs::create_dir_all(project.join("assets")).unwrap();
    fs::write(project.join("project.json"), "{}").unwrap();
    let clip = project.join("assets/clip.mp4");
    fs::copy(
        repo().join("remotion-renderer/public/assets/clips/gradients-2s.mp4"),
        &clip,
    )
    .unwrap();
    let meta = fs::metadata(&clip).unwrap();
    let modified_ms = meta
        .modified()
        .unwrap()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let manifest = json!({"version": 1, "assets": [{
        "id": "m_1", "path": "assets/clip.mp4", "kind": "video", "key": "k",
        "bytes": meta.len(), "modifiedMs": modified_ms, "durationMs": 1500, "hasAudio": false,
    }]});
    fs::write(project.join("media.json"), manifest.to_string()).unwrap();
    let timeline = project.join("timeline.json");
    fs::write(
        &timeline,
        r#"{"fps":30,"resolution":{"width":1920,"height":1080},"scenes":[
          {"id":"a","duration_ms":3000,"video":{"src":"assets/clip.mp4","fit_time":"freeze"}}]}"#,
    )
    .unwrap();
    let out = cli(&sb, Some(&timeline), "", &["--json"]);
    let v = json_of(&out);
    assert_eq!(out.status.code(), Some(0), "{v}");
    assert_eq!(v["stats"]["manifest_hits"], 1, "{}", v["stats"]);
    assert_eq!(v["stats"]["probes"], 0);
    assert_eq!(
        v["measurements"]["clips"]["assets/clip.mp4"]["duration_ms"],
        1500
    );
    let fit = &scene(&v, "a")["clip"];
    assert_eq!(fit["source_ms"], 1500);
    assert_eq!(fit["play_frames"], 45);
    assert_eq!(fit["hold_frames"], 45);
    // Paths stay as the timeline writes them (nothing is staged).
    assert_eq!(
        v["resolved"]["timeline"]["scenes"][0]["video"]["src"],
        "assets/clip.mp4"
    );
    assert!(!sb.public.join("generated/project").exists());
}
