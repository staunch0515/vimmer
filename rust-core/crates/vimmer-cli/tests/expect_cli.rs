//! `vimmer <timeline> --expect <digest>` (step 8, design B.1): when the measured time differs from
//! the expected one in a way the render may not accept on its own, it stops before rendering and
//! exits non-zero, saying which scene and by how much. (Going on within the tolerance is tested in
//! `vimmer_scheduler::resolution::seen_tests`, through the render's plan.)

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::json;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn on_path(name: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(name).is_file()))
}

#[test]
fn a_measured_scene_that_changed_stops_before_rendering() {
    if !on_path("say") || !on_path("ffmpeg") {
        eprintln!("skipped: needs `say` and ffmpeg");
        return;
    }
    let root = std::env::temp_dir().join(format!("vimmer-cli-expect-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let public = root.join("remotion/public");
    fs::create_dir_all(&public).unwrap();
    std::os::unix::fs::symlink(
        repo().join("remotion-renderer/public/assets").canonicalize().unwrap(),
        public.join("assets"),
    )
    .unwrap();
    let timeline = root.join("t.json");
    fs::write(
        &timeline,
        json!({"fps": 30, "resolution": {"width": 1920, "height": 1080}, "scenes": [
            {"id": "said", "duration_ms": 500, "text": "Hello there", "narration": {"voice": "Samantha"}},
            {"id": "quiet", "duration_ms": 1000, "text": "Silent"}
        ]})
        .to_string(),
    )
    .unwrap();
    // The editor "showed" `said` as measured, 15 frames (0.5 s): the narration is longer.
    let digest = root.join("seen.json");
    fs::write(
        &digest,
        json!({"schema": "vimmer-seen/1", "fingerprint": "0", "fps": 30, "total_frames": 45,
               "scenes": [{"id": "said", "frames": 15, "estimated": false, "key": "say:Samantha:x"},
                          {"id": "quiet", "frames": 30, "estimated": false}]})
        .to_string(),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_vimmer"))
        .arg(&timeline)
        .arg("-o")
        .arg(root.join("out.mp4"))
        .arg("--remotion-dir")
        .arg(root.join("remotion"))
        .arg("--work-dir")
        .arg(root.join("work"))
        .args(["--tts", "say", "--word-subtitles", "off", "--expect"])
        .arg(&digest)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{stderr}");
    assert!(stderr.contains("scene `said` was shown as measured and changed"), "{stderr}");
    assert!(stderr.contains("scene `said`: expected 500 ms (measured), measured "), "{stderr}");
    assert!(stderr.contains("nothing was rendered"), "{stderr}");
    assert!(!root.join("out.mp4").exists());
    assert!(!root.join("work/chunks").exists());

    // A digest that is not one is refused before anything runs.
    fs::write(&digest, "{\"schema\": \"nope\"}").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_vimmer"))
        .arg(&timeline)
        .arg("-o")
        .arg(root.join("out.mp4"))
        .arg("--expect")
        .arg(&digest)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(stderr.contains("expected vimmer-seen/1 or vimmer-resolve/1"), "{stderr}");
    let _ = fs::remove_dir_all(&root);
}
