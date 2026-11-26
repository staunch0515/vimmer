//! `vimmer check` resolves the timeline's time first (design C.1 step 6) and the check reads it:
//! narration already in the render's cache is reported as measured, without `--synth`; and a
//! `--synth` that cannot synthesize is one warning, after which the check estimates.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{json, Value};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn have_ffmpeg() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_ok_and(|o| o.status.success())
}

/// `vimmer check <timeline> --json --public-dir <public> <extra…>`, parsed.
fn check(timeline: &Path, public: &Path, extra: &[&str]) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_vimmer"))
        .arg("check")
        .arg(timeline)
        .args(["--json", "--public-dir"])
        .arg(public)
        .args(extra)
        .env_remove("VIMMER_TTS")
        .current_dir(repo())
        .output()
        .unwrap();
    serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stdout)))
}

fn narration(report: &Value) -> Vec<String> {
    report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["code"] == "narration.too_long")
        .map(|f| f["message"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn cached_narration_is_checked_as_measured() {
    if !have_ffmpeg() {
        eprintln!("ffmpeg not found: skipping");
        return;
    }
    let root =
        std::env::temp_dir().join(format!("vimmer-cli-check-resolved-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let public = root.join("public");
    fs::create_dir_all(&public).unwrap();
    let text = "Hello there.";
    let timeline = root.join("t.json");
    fs::write(
        &timeline,
        json!({
            "fps": 30, "resolution": {"width": 1920, "height": 1080}, "subtitles": [],
            "scenes": [{"id": "s1", "duration_ms": 1000, "text": text, "narration": {"voice": "Samantha"}}]
        })
        .to_string(),
    )
    .unwrap();
    // Not synthesized yet: estimated, as before.
    let before = narration(&check(&timeline, &public, &["--tts", "say"]));
    assert_eq!(before.len(), 1);
    assert!(
        before[0].starts_with("narration is estimated at about"),
        "{before:?}"
    );

    // The render's cache file for this scene (as the narration step names it), 2.5 s long.
    let wav = public
        .join("generated/tts")
        .join(vimmer_scheduler::narrate::say_file_name("s1", "Samantha", text));
    fs::create_dir_all(wav.parent().unwrap()).unwrap();
    let ok = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=f=300:d=2.5",
            "-c:a",
            "pcm_s16le",
        ])
        .arg(&wav)
        .status()
        .unwrap()
        .success();
    assert!(ok);
    let after = narration(&check(&timeline, &public, &["--tts", "say"]));
    assert_eq!(
        after,
        ["measured narration is 2500 ms (+300 ms tail): the render stretches the scene from 1000 to 2800 ms"]
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn synth_that_cannot_synthesize_is_one_warning_and_the_check_estimates() {
    let root =
        std::env::temp_dir().join(format!("vimmer-cli-check-nosynth-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let public = root.join("public");
    fs::create_dir_all(&public).unwrap();
    let timeline = root.join("t.json");
    fs::write(
        &timeline,
        json!({
            "fps": 30, "resolution": {"width": 1920, "height": 1080}, "subtitles": [],
            "scenes": [{"id": "s1", "duration_ms": 1000, "text": "Hello there, this is long enough.", "narration": {"voice": null}}]
        })
        .to_string(),
    )
    .unwrap();
    // Kokoro where there is none: `Strict` fails as the render would.
    let missing = root.join("no-python");
    let out = Command::new(env!("CARGO_BIN_EXE_vimmer"))
        .arg("check")
        .arg(&timeline)
        .args(["--json", "--synth", "--tts", "kokoro", "--public-dir"])
        .arg(&public)
        .env("VIMMER_KOKORO_PYTHON", &missing)
        .env("VIMMER_KOKORO_MODELS", root.join("no-models"))
        .current_dir(repo())
        .output()
        .unwrap();
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    let findings = report["findings"].as_array().unwrap();
    let failed: Vec<_> = findings
        .iter()
        .filter(|f| f["code"] == "narration.synth_failed")
        .collect();
    assert_eq!(failed.len(), 1, "{findings:#?}");
    assert_eq!(failed[0]["severity"], "warning");
    let n = narration(&report);
    assert_eq!(n.len(), 1, "{findings:#?}");
    assert!(n[0].contains("estimated at about"), "{n:?}");
    let _ = fs::remove_dir_all(&root);
}
