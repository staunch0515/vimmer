//! The timeline's `settings` through the real binary (design B.4, decision 7): `--tts` beats the
//! timeline, the timeline beats `$VIMMER_TTS`, and a timeline asking for an engine this machine
//! lacks fails with the override to use once. Only `fast` estimates and a missing Kokoro are
//! used, so nothing is synthesized.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

use serde_json::{json, Value};

fn public(tag: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("vimmer-cli-settings-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn timeline(settings: Option<Value>) -> String {
    let mut t = json!({
        "fps": 30, "resolution": {"width": 1920, "height": 1080},
        "scenes": [{"id": "a", "duration_ms": 1000, "text": "The settings choose the engine.", "narration": {}}],
        "subtitles": []
    });
    if let Some(s) = settings {
        t["settings"] = s;
    }
    t.to_string()
}

fn resolve(public: &PathBuf, stdin: &str, env_tts: Option<&str>, extra: &[&str]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_vimmer"));
    cmd.args(["resolve", "-", "--json", "--public-dir"])
        .arg(public)
        .args(extra)
        .env_remove("VIMMER_TTS")
        // Kokoro is never located: a Kokoro scene is estimated (fast) or fails (strict).
        .env("VIMMER_KOKORO_PYTHON", "/nonexistent/python");
    if let Some(v) = env_tts {
        cmd.env("VIMMER_TTS", v);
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

/// The engine that spoke scene `a`: the prefix of its measurement key.
fn engine(out: &Output) -> String {
    let v = json_of(out);
    let key = v["measurements"]["speech"]["a"]["key"]
        .as_str()
        .unwrap_or_else(|| panic!("{v}"));
    key.split(':').next().unwrap().to_string()
}

#[test]
fn flag_beats_timeline_beats_environment() {
    let dir = public("precedence");
    let say = timeline(Some(json!({"tts": {"engine": "say"}})));
    let plain = timeline(None);
    // (case, timeline, $VIMMER_TTS, extra flags, engine that speaks)
    type Row<'a> = (&'a str, &'a str, Option<&'a str>, &'a [&'a str], &'a str);
    let rows: [Row; 6] = [
        (
            "timeline over $VIMMER_TTS",
            &say,
            Some("kokoro"),
            &[],
            "say",
        ),
        (
            "--tts over the timeline",
            &say,
            Some("say"),
            &["--tts", "kokoro"],
            "kokoro",
        ),
        ("timeline, no environment", &say, None, &[], "say"),
        ("no settings: $VIMMER_TTS", &plain, Some("say"), &[], "say"),
        (
            "no settings, no environment: Kokoro",
            &plain,
            None,
            &[],
            "kokoro",
        ),
        (
            "no settings: --tts",
            &plain,
            Some("kokoro"),
            &["--tts", "say"],
            "say",
        ),
    ];
    for (name, t, env, extra, want) in rows {
        let out = resolve(&dir, t, env, extra);
        assert_eq!(engine(&out), want, "{name}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_timeline_engine_this_machine_lacks_says_how_to_override_it() {
    let dir = public("missing");
    let kokoro = timeline(Some(json!({"tts": {"engine": "kokoro"}})));
    // Strict (as a render): fails, names the engine and the override; nothing switches to say.
    let out = resolve(&dir, &kokoro, Some("say"), &["--mode", "strict"]);
    assert_eq!(out.status.code(), Some(2));
    let v = json_of(&out);
    let error = v["errors"][0].as_str().unwrap();
    assert!(error.contains("Kokoro is not installed"), "{error}");
    assert!(
        error.contains("settings.tts.engine") && error.contains("`--tts say`"),
        "{error}"
    );
    assert!(!dir
        .join("generated/tts")
        .read_dir()
        .is_ok_and(|mut d| d.next().is_some()));
    // Fast: estimated, with a warning that the render will fail and how to override it.
    let v = json_of(&resolve(&dir, &kokoro, None, &[]));
    let warned = v["problems"].as_array().unwrap().iter().any(|p| {
        p["code"] == "measure.warning"
            && p["severity"] == "warning"
            && p["message"].as_str().unwrap().contains("`--tts say`")
    });
    assert!(warned, "{}", v["problems"]);
    // The override works once: the same timeline with --tts say resolves with say.
    assert_eq!(
        engine(&resolve(&dir, &kokoro, None, &["--tts", "say"])),
        "say"
    );
    let _ = std::fs::remove_dir_all(dir);
}
