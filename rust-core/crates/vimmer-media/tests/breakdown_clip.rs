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
        ocr_helper: None,
        text: false,
        transcriber: None,
        transcriber_missing: None,
        language: None,
        music: false,
        force: false,
        limits: Limits::none(),
        progress: &progress,
        counted: None,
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

/// A card (three white rows on a lilac page) whose second row gets a gold frame from 1.0 to
/// 2.0 s and whose third row gets one from 2.5 to 3.5 s: one shot, two steps, without text
/// recognition (so the pixels decide that the highlight switching on and off is not a cut).
#[test]
fn a_card_with_a_moving_highlight_is_one_shot_with_steps() {
    if !Command::new("ffmpeg").arg("-version").output().is_ok_and(|o| o.status.success()) {
        eprintln!("ffmpeg not found: skipping");
        return;
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test-scratch/breakdown-card");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let clip = dir.join("card.mp4");
    let rows = (0..3).map(|r| format!("drawbox=x=30:y={}:w=300:h=110:color=white:t=fill,drawbox=x=60:y={}:w=180:h=24:color=0x333333:t=fill", 80 + 150 * r, 120 + 150 * r));
    let lit = |r: u32, a: f64, b: f64| format!("drawbox=x=22:y={}:w=316:h=126:color=0xf59e0b:t=8:enable='between(t,{a},{b})'", 72 + 150 * r);
    let filters: Vec<String> = rows.chain([lit(1, 1.0, 2.0), lit(2, 2.5, 3.5)]).collect();
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "color=c=0xd9d6f2:s=360x640:r=30:d=4.5"])
        .args(["-vf", &format!("{},format=yuv420p", filters.join(","))])
        .args(["-c:v", "libx264", "-crf", "18"])
        .arg(&clip)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let progress = |_: &str| {};
    let opts = BreakdownOptions {
        ffmpeg: "ffmpeg".into(),
        cache_root: dir.join("cache"),
        helper_cache: dir.join("helper"),
        ocr_helper: None,
        text: false,
        transcriber: None,
        transcriber_missing: None,
        language: None,
        music: false,
        force: false,
        limits: Limits::none(),
        progress: &progress,
        counted: None,
    };
    let doc = breakdown(&clip, &opts).unwrap().0;
    assert_eq!(doc.shots.len(), 1, "{:?}", doc.shots.iter().map(|s| s.start_frame).collect::<Vec<_>>());
    let steps: Vec<(usize, usize, f32)> = doc.shots[0].steps.iter().map(|s| (s.start_frame, s.end_frame, s.region.y)).collect();
    assert_eq!(steps.len(), 2, "{steps:?}");
    assert!(steps[0].0.abs_diff(30) <= 1 && steps[0].1.abs_diff(60) <= 1, "{steps:?}");
    assert!(steps[1].0.abs_diff(75) <= 1 && steps[1].1.abs_diff(105) <= 1, "{steps:?}");
    // Around the second and the third row (y 230 and 380 of 640).
    assert!((steps[0].2 - 222.0 / 640.0).abs() < 0.03 && (steps[1].2 - 372.0 / 640.0).abs() < 0.03, "{steps:?}");
    assert!(doc.shots[0].steps.iter().all(|s| s.kind == vimmer_media::breakdown::steps::StepKind::Highlight));
}

/// Frame decoding counts the frames as it goes and stops (ffmpeg killed) when cancelled; before
/// step 3 a cancel during this stage waited for the whole video to be decoded.
#[test]
fn decoding_the_frames_counts_them_and_stops_on_cancel() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;
    use vimmer_media::breakdown::frames::{decode_frames_with, COUNT_EVERY};
    use vimmer_media::MediaError;
    if !Command::new("ffmpeg").arg("-version").output().is_ok_and(|o| o.status.success()) {
        eprintln!("ffmpeg not found: skipping");
        return;
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test-scratch/breakdown-cancel");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let clip = dir.join("clip.mp4");
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=s=160x90:r=30:d=30", "-c:v", "libx264", "-pix_fmt", "yuv420p"])
        .arg(&clip)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let ffmpeg = Path::new("ffmpeg");
    let seen = AtomicUsize::new(0);
    let f = decode_frames_with(ffmpeg, &clip, 160, 90, 30.0, &Limits::none(), &|n| seen.store(n, Ordering::SeqCst)).unwrap();
    assert_eq!(f.stats.len(), 900);
    assert_eq!(seen.load(Ordering::SeqCst), 900 / COUNT_EVERY * COUNT_EVERY);
    // Cancelled after the first count: it stops there.
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let limits = Limits { timeout: None, cancelled: Arc::new(move || flag.load(Ordering::SeqCst)) };
    let counted = AtomicUsize::new(0);
    let r = decode_frames_with(ffmpeg, &clip, 160, 90, 30.0, &limits, &|n| {
        counted.store(n, Ordering::SeqCst);
        stop.store(true, Ordering::SeqCst);
    });
    assert!(matches!(r, Err(MediaError::Cancelled)), "{:?}", r.map(|f| f.stats.len()));
    assert_eq!(counted.load(Ordering::SeqCst), COUNT_EVERY);
}
