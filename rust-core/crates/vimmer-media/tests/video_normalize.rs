//! Normalizes generated clips with the real ffmpeg: a rotated phone clip comes out upright at its
//! display shape, `cover` / `contain` give the planned sizes with the exact frame count, and an
//! HLG clip is tone-mapped and tagged BT.709. Without ffmpeg (or ffprobe / libx265 for the HDR
//! case) the tests print a note and pass.

use std::path::{Path, PathBuf};
use std::process::Command;

use vimmer_dsl::{ImageFit, Resolution};
use vimmer_media::{probe_video, tone_mapper, ClipJob, ToneMap, VideoInfo};

const FFMPEG: &str = "ffmpeg";

fn have(tool: &str) -> bool {
    let ok = Command::new(tool)
        .arg("-version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok {
        eprintln!("{tool} not found: skipping");
    }
    ok
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vimmer-media-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn ffmpeg(args: &[&str]) {
    let out = Command::new(FFMPEG)
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A 2 s 1280x720 clip, left half red and right half blue, stored with a 90° counter-clockwise
/// display matrix (what `-display_rotation 90` writes): it shows as 720x1280 with blue on top.
fn rotated_clip(dir: &Path) -> PathBuf {
    let raw = dir.join("raw.mp4");
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "color=c=red:s=640x720:r=30:d=2",
        "-f",
        "lavfi",
        "-i",
        "color=c=blue:s=640x720:r=30:d=2",
        "-filter_complex",
        "[0][1]hstack",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
        raw.to_str().unwrap(),
    ]);
    let rotated = dir.join("phone.mp4");
    ffmpeg(&[
        "-display_rotation",
        "90",
        "-i",
        raw.to_str().unwrap(),
        "-c",
        "copy",
        rotated.to_str().unwrap(),
    ]);
    rotated
}

fn job(src: &Path, info: &VideoInfo, target: (u32, u32), fit: ImageFit, frames: u64) -> ClipJob {
    ClipJob {
        src: src.to_path_buf(),
        trim_start_ms: 0,
        source_ms: info.duration_ms,
        speed: 1.0,
        fps: 30,
        frames,
        source_size: Resolution {
            width: info.width,
            height: info.height,
        },
        target: Resolution {
            width: target.0,
            height: target.1,
        },
        fit,
        tone_map: None,
    }
}

fn normalize(job: &ClipJob, dst: &Path) {
    let out = Command::new(FFMPEG)
        .args(job.video_args(dst))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Every frame of `path` as RGB24, with the frame size.
fn frames_rgb(path: &Path, w: u32, h: u32) -> Vec<Vec<u8>> {
    let out = Command::new(FFMPEG)
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(path)
        .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .output()
        .unwrap();
    let size = (w * h * 3) as usize;
    assert_eq!(out.stdout.len() % size, 0);
    out.stdout.chunks(size).map(<[u8]>::to_vec).collect()
}

fn pixel(frame: &[u8], w: u32, x: u32, y: u32) -> (u8, u8, u8) {
    let i = ((y * w + x) * 3) as usize;
    (frame[i], frame[i + 1], frame[i + 2])
}

fn is_red(p: (u8, u8, u8)) -> bool {
    p.0 > 180 && p.1 < 80 && p.2 < 80
}

fn is_blue(p: (u8, u8, u8)) -> bool {
    p.2 > 180 && p.0 < 80 && p.1 < 80
}

#[test]
fn a_rotated_phone_clip_is_upright_and_sized_by_its_display_shape() {
    if !have(FFMPEG) {
        return;
    }
    let dir = temp_dir("rotated");
    let src = rotated_clip(&dir);
    let info = probe_video(Path::new(FFMPEG), &src).unwrap();
    assert_eq!((info.coded_width, info.coded_height), (1280, 720));
    assert_eq!((info.width, info.height), (720, 1280), "{info:?}");

    // Cover in a 640x360 landscape box: 640x1137 scaled, the centre 640x360 kept.
    let cover = job(&src, &info, (640, 360), ImageFit::Cover, 45);
    let dst = dir.join("cover.mp4");
    normalize(&cover, &dst);
    let out = probe_video(Path::new(FFMPEG), &dst).unwrap();
    assert_eq!((out.width, out.height, out.rotation), (640, 360, 0));
    assert_eq!(out.color_transfer.as_deref(), Some("bt709"));
    assert_eq!(out.color_primaries.as_deref(), Some("bt709"));
    let frames = frames_rgb(&dst, 640, 360);
    assert_eq!(frames.len(), 45, "exactly the planned frames");
    // Upright: blue above red (the centre band straddles the border).
    assert!(
        is_blue(pixel(&frames[0], 640, 320, 10)),
        "{:?}",
        pixel(&frames[0], 640, 320, 10)
    );
    assert!(
        is_red(pixel(&frames[0], 640, 320, 350)),
        "{:?}",
        pixel(&frames[0], 640, 320, 350)
    );

    // Contain in the same box: 202x360, portrait, still upright.
    let contain = job(&src, &info, (640, 360), ImageFit::Contain, 30);
    let dst = dir.join("contain.mp4");
    normalize(&contain, &dst);
    let out = probe_video(Path::new(FFMPEG), &dst).unwrap();
    assert_eq!((out.width, out.height), (202, 360));
    let frames = frames_rgb(&dst, 202, 360);
    assert_eq!(frames.len(), 30);
    assert!(is_blue(pixel(&frames[0], 202, 100, 20)));
    assert!(is_red(pixel(&frames[0], 202, 100, 340)));

    // A landscape clip (the unrotated one) in a portrait box: covers its height, cut to 9:16.
    let raw = dir.join("raw.mp4");
    let info = probe_video(Path::new(FFMPEG), &raw).unwrap();
    let portrait = job(&raw, &info, (360, 640), ImageFit::Cover, 15);
    let dst = dir.join("portrait.mp4");
    normalize(&portrait, &dst);
    let out = probe_video(Path::new(FFMPEG), &dst).unwrap();
    assert_eq!((out.width, out.height), (360, 640));
    let frames = frames_rgb(&dst, 360, 640);
    assert_eq!(frames.len(), 15);
    // Centre cut of red|blue: red left of the middle, blue right of it.
    assert!(is_red(pixel(&frames[0], 360, 20, 320)));
    assert!(is_blue(pixel(&frames[0], 360, 340, 320)));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_hlg_clip_is_tone_mapped_to_bt709() {
    if !have(FFMPEG) {
        return;
    }
    let Some(mapper) = tone_mapper(Path::new(FFMPEG)) else {
        eprintln!("ffmpeg has no tone mapper: skipping");
        return;
    };
    let encoders = Command::new(FFMPEG)
        .args(["-hide_banner", "-encoders"])
        .output()
        .unwrap();
    if !String::from_utf8_lossy(&encoders.stdout).contains("libx265") {
        eprintln!("no libx265: skipping");
        return;
    }
    let dir = temp_dir("hlg");
    let src = dir.join("hlg.mov");
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc2=s=640x360:r=30:d=1",
        "-vf",
        "format=yuv420p10le",
        "-c:v",
        "libx265",
        "-x265-params",
        "colorprim=bt2020:transfer=arib-std-b67:colormatrix=bt2020nc:log-level=error",
        "-color_primaries",
        "bt2020",
        "-color_trc",
        "arib-std-b67",
        "-colorspace",
        "bt2020nc",
        src.to_str().unwrap(),
    ]);
    let info = probe_video(Path::new(FFMPEG), &src).unwrap();
    assert!(info.is_hdr, "{info:?}");
    assert_eq!(info.bit_depth, Some(10));
    let mut j = job(&src, &info, (1920, 1080), ImageFit::Cover, 30);
    j.tone_map = Some(ToneMap {
        mapper,
        transfer: info.color_transfer.clone().unwrap(),
        primaries: info.color_primaries.clone(),
        matrix: info.color_space.clone(),
    });
    let dst = dir.join("sdr.mp4");
    normalize(&j, &dst);
    let out = probe_video(Path::new(FFMPEG), &dst).unwrap();
    assert!(!out.is_hdr);
    assert_eq!((out.width, out.height), (640, 360), "never enlarged");
    assert_eq!(out.color_transfer.as_deref(), Some("bt709"));
    assert_eq!(out.bit_depth, Some(8));
    assert_eq!(frames_rgb(&dst, 640, 360).len(), 30);
    let _ = std::fs::remove_dir_all(dir);
}
