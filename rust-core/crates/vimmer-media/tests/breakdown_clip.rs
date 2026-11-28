//! The breakdown of a small generated clip whose structure is known: ffmpeg test pictures with a
//! hard cut at frame 45 and a half-second dissolve from frame 75. Text, speech and music are left
//! out (they need macOS Vision and whisper; the full test set is in the breakdown report). Without
//! ffmpeg the test prints a note and passes.
//!
//! Output stays in `rust-core/target/test-scratch/breakdown-clip` for a look.

use std::path::Path;
use std::process::Command;

use vimmer_media::breakdown::shots::StartKind;
use vimmer_media::breakdown::{breakdown, BreakdownOptions, BREAKDOWN_FILE, SCHEMA, SHEET_FILE};
use vimmer_media::Limits;

#[test]
fn a_cut_and_a_dissolve_are_found_and_the_result_is_cached() {
    if !Command::new("ffmpeg").arg("-version").output().is_ok_and(|o| o.status.success()) {
        eprintln!("ffmpeg not found: skipping");
        return;
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test-scratch/breakdown-clip");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let clip = dir.join("clip.mp4");
    let src = |name: &str| format!("{name}=s=320x180:r=30:d=1.5");
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(["-f", "lavfi", "-i", &src("testsrc2"), "-f", "lavfi", "-i", &src("smptebars"), "-f", "lavfi", "-i", &src("rgbtestsrc")])
        .args([
            "-filter_complex",
            "[0:v]settb=AVTB,format=yuv420p[a];[1:v]settb=AVTB,format=yuv420p[b];[2:v]settb=AVTB,format=yuv420p[c];\
             [a][b]concat=n=2:v=1:a=0,settb=AVTB[ab];[ab][c]xfade=transition=fade:duration=0.5:offset=2.5[v]",
            "-map",
            "[v]",
            "-c:v",
            "libx264",
            "-crf",
            "18",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&clip)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));

    let progress = |_: &str| {};
    let opts = BreakdownOptions {
        ffmpeg: "ffmpeg".into(),
        cache_root: dir.join("cache"),
        helper_cache: dir.join("helper"),
        text: false,
        transcriber: None,
        transcriber_missing: None,
        language: None,
        music: false,
        force: false,
        limits: Limits::none(),
        progress: &progress,
    };
    let (doc, folder) = breakdown(&clip, &opts).unwrap();
    assert_eq!(doc.schema, SCHEMA);
    assert_eq!((doc.video.width, doc.video.height, doc.video.frames), (320, 180, 120));
    assert_eq!(doc.video.orientation, "landscape");
    let starts: Vec<(usize, StartKind)> = doc.shots.iter().map(|s| (s.start_frame, s.starts.kind)).collect();
    assert_eq!(starts.len(), 3, "{starts:?}");
    assert_eq!(starts[0], (0, StartKind::Start));
    assert_eq!(starts[1], (45, StartKind::Cut), "{starts:?}");
    assert_eq!(starts[2].1, StartKind::Dissolve, "{starts:?}");
    assert!(starts[2].0.abs_diff(75) <= 1, "{starts:?}");
    assert!(doc.shots[2].starts.transition_ms.abs_diff(500) <= 70, "{:?}", doc.shots[2].starts);
    assert_eq!(doc.shots[1].start_ms, 1500);
    // The representative frame is inside its shot and not its first frame.
    for s in &doc.shots {
        assert!(s.frame.frame > s.start_frame && s.frame.frame < s.end_frame, "{s:?}");
        assert!(folder.join(&s.frame.file).is_file());
    }
    assert!(!doc.text_recognition.available);
    assert!(!doc.speech.available);
    assert_eq!(doc.speech.reason.as_deref(), Some("the video has no sound"));
    assert!(folder.join(SHEET_FILE).is_file());
    assert!(folder.join(BREAKDOWN_FILE).is_file());

    // The second time it is read from the cache.
    let again = breakdown(&clip, &opts).unwrap().0;
    assert_eq!(again, doc);
}
