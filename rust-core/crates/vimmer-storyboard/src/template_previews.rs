//! The gallery picture (`thumb.jpg`) and moving preview (`preview.mp4`) of a template, made by
//! ffmpeg from a render of its sample: `vimmer template previews` and the desktop app's
//! "Save as template" use the same arguments.

use std::path::Path;

/// The gallery picture's width (landscape) or height (portrait), in px.
pub const THUMB_LONG_SIDE: u32 = 640;
/// The moving preview's long side in px, frame rate, speed-up and longest length.
pub const PREVIEW_LONG_SIDE: u32 = 480;
pub const PREVIEW_FPS: u32 = 15;
pub const PREVIEW_SPEED: f64 = 2.0;
pub const PREVIEW_MAX_S: f64 = 18.0;
/// What the files may weigh: a few tens of KB, and well under 1 MB.
pub const THUMB_MAX_BYTES: u64 = 80_000;
pub const PREVIEW_MAX_BYTES: u64 = 900_000;

/// `-vf` scale for a long side of `long` px, keeping the aspect (even sizes for H.264).
fn scale(portrait: bool, long: u32) -> String {
    if portrait {
        format!("scale=-2:{long}:flags=lanczos")
    } else {
        format!("scale={long}:-2:flags=lanczos")
    }
}

/// ffmpeg arguments that write the poster frame of `video` at `at_ms` to `out` (JPEG).
pub fn thumb_args(video: &Path, at_ms: u64, portrait: bool, out: &Path) -> Vec<String> {
    vec![
        "-y".into(),
        "-v".into(),
        "error".into(),
        "-ss".into(),
        format!("{:.3}", at_ms as f64 / 1000.0),
        "-i".into(),
        video.display().to_string(),
        "-frames:v".into(),
        "1".into(),
        "-vf".into(),
        scale(portrait, THUMB_LONG_SIDE),
        "-q:v".into(),
        "3".into(),
        out.display().to_string(),
    ]
}

/// ffmpeg arguments that write the preview of `video` (`duration_s` long) to `out`: sped up,
/// at most [`PREVIEW_MAX_S`], no sound, H.264 for every webview.
pub fn preview_args(video: &Path, duration_s: f64, portrait: bool, out: &Path) -> Vec<String> {
    let length = (duration_s / PREVIEW_SPEED).min(PREVIEW_MAX_S);
    vec![
        "-y".into(),
        "-v".into(),
        "error".into(),
        "-i".into(),
        video.display().to_string(),
        "-an".into(),
        "-vf".into(),
        format!("setpts=PTS/{PREVIEW_SPEED},fps={PREVIEW_FPS},{}", scale(portrait, PREVIEW_LONG_SIDE)),
        "-t".into(),
        format!("{length:.2}"),
        "-c:v".into(),
        "libx264".into(),
        "-preset".into(),
        "slow".into(),
        "-crf".into(),
        "26".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-movflags".into(),
        "+faststart".into(),
        out.display().to_string(),
    ]
}


/// A library scene's picture: its long side in px, and the most it may weigh.
pub const SCENE_THUMB_LONG_SIDE: u32 = 480;
pub const SCENE_THUMB_MAX_BYTES: u64 = 60_000;
/// A library scene's moving preview: long side, frame rate, and the most it may weigh. Real
/// speed: a scene is a few seconds long, and its animation is what the preview is for.
pub const SCENE_PREVIEW_LONG_SIDE: u32 = 400;
pub const SCENE_PREVIEW_FPS: u32 = 15;
pub const SCENE_PREVIEW_MAX_BYTES: u64 = 300_000;

/// ffmpeg arguments for a library scene's picture: the frame of `video` at `at_ms`
/// (`vimmer scene-template previews`, and "Save to my library" from a project's render).
pub fn scene_thumb_args(video: &Path, at_ms: u64, portrait: bool, out: &Path) -> Vec<String> {
    let mut a: Vec<String> = ["-y", "-v", "error", "-ss"].map(String::from).to_vec();
    a.push(format!("{:.3}", at_ms as f64 / 1000.0));
    a.extend(["-i".into(), video.display().to_string(), "-frames:v".into(), "1".into(), "-vf".into(), scale(portrait, SCENE_THUMB_LONG_SIDE), "-q:v".into(), "4".into()]);
    a.push(out.display().to_string());
    a
}

/// ffmpeg arguments for a library scene's preview: `video` from `start_ms` for `length_ms`,
/// silent, H.264.
pub fn scene_preview_args(video: &Path, start_ms: u64, length_ms: u64, portrait: bool, out: &Path) -> Vec<String> {
    let mut a: Vec<String> = ["-y", "-v", "error", "-ss"].map(String::from).to_vec();
    a.push(format!("{:.3}", start_ms as f64 / 1000.0));
    a.extend(["-t".into(), format!("{:.3}", length_ms as f64 / 1000.0), "-i".into(), video.display().to_string(), "-an".into(), "-vf".into()]);
    a.push(format!("fps={SCENE_PREVIEW_FPS},{}", scale(portrait, SCENE_PREVIEW_LONG_SIDE)));
    for s in ["-c:v", "libx264", "-preset", "slow", "-crf", "28", "-pix_fmt", "yuv420p", "-movflags", "+faststart"] {
        a.push(s.into());
    }
    a.push(out.display().to_string());
    a
}
