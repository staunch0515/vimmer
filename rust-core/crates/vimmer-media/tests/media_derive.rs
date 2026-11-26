//! Makes the derived preview files of generated clips with the real ffmpeg: a rotated phone clip
//! gets an upright 30 fps proxy with the exact frame count, a filmstrip and a waveform; a clip
//! without sound gets no `audio.m4a`; an HLG clip gets a BT.709 proxy; an audio file only a
//! waveform. Without ffmpeg (or libx265 for the HDR case) the tests print a note and pass.
//!
//! Outputs stay in `rust-core/target/test-scratch/derive-*` (the repository's disk) for a look.

use std::path::{Path, PathBuf};
use std::process::Command;

use vimmer_media::{
    derive_media, probe_video, read_meta, Limits, AUDIO_FILE, META_FILE, PROXY_FILE, STRIP_FILE,
    WAVE_FILE,
};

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

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-scratch")
        .join(format!("derive-{name}"));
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

fn visible(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| !n.starts_with("._"))
        .collect();
    names.sort();
    names
}

/// Frames, frame rate and colour transfer of the first video stream, by ffprobe.
fn stream_facts(path: &Path) -> (u64, String, String, u32, u32) {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-count_frames",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=nb_read_frames,r_frame_rate,color_transfer,width,height",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let s = &v["streams"][0];
    (
        s["nb_read_frames"].as_str().unwrap().parse().unwrap(),
        s["r_frame_rate"].as_str().unwrap().to_string(),
        s["color_transfer"].as_str().unwrap_or("").to_string(),
        s["width"].as_u64().unwrap() as u32,
        s["height"].as_u64().unwrap() as u32,
    )
}

/// One RGB frame of `path` at `secs`, scaled to `w`x`h`.
fn frame_rgb(path: &Path, secs: f64, w: u32, h: u32) -> Vec<u8> {
    let out = Command::new(FFMPEG)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-ss",
            &secs.to_string(),
            "-i",
        ])
        .arg(path)
        .args([
            "-frames:v",
            "1",
            "-vf",
            &format!("scale={w}:{h}"),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "pipe:1",
        ])
        .output()
        .unwrap();
    assert_eq!(out.stdout.len(), (w * h * 3) as usize);
    out.stdout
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
fn a_rotated_phone_clip_gets_an_upright_30_fps_proxy_a_strip_and_a_waveform() {
    if !have(FFMPEG) || !have("ffprobe") {
        return;
    }
    let dir = scratch("rotated");
    // 2 s, 1280x720 at 25 fps, left half red, right half blue, with a tone; stored with a 90°
    // counter-clockwise display matrix: it shows as 720x1280 with blue on top.
    let raw = dir.join("raw.mp4");
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "color=c=red:s=640x720:r=25:d=2",
        "-f",
        "lavfi",
        "-i",
        "color=c=blue:s=640x720:r=25:d=2",
        "-f",
        "lavfi",
        "-i",
        "sine=f=440:d=2",
        "-filter_complex",
        "[0][1]hstack[v]",
        "-map",
        "[v]",
        "-map",
        "2:a",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        "-shortest",
        raw.to_str().unwrap(),
    ]);
    let phone = dir.join("IMG_0001.MOV");
    ffmpeg(&[
        "-display_rotation",
        "90",
        "-i",
        raw.to_str().unwrap(),
        "-c",
        "copy",
        phone.to_str().unwrap(),
    ]);
    let info = probe_video(Path::new(FFMPEG), &phone).unwrap();
    assert_eq!((info.width, info.height, info.rotation), (720, 1280, 270));

    let cache = dir.join("cache/key1");
    let steps = std::sync::Mutex::new(Vec::new());
    let meta = derive_media(
        Path::new(FFMPEG),
        &phone,
        "video",
        "key1",
        &cache,
        &Limits::none(),
        &|p| steps.lock().unwrap().push(p),
    )
    .unwrap();
    assert_eq!(
        visible(&cache),
        [AUDIO_FILE, META_FILE, PROXY_FILE, STRIP_FILE, WAVE_FILE]
    );
    assert_eq!(read_meta(&cache).as_ref(), Some(&meta));
    let steps = steps.into_inner().unwrap();
    assert!(
        steps.windows(2).all(|w| w[0] <= w[1]) && steps.last() == Some(&1.0),
        "{steps:?}"
    );

    // The proxy: upright 720x1280, 60 frames at exactly 30 fps, blue on top.
    let proxy = cache.join(PROXY_FILE);
    let (frames, rate, transfer, w, h) = stream_facts(&proxy);
    assert_eq!((w, h), (720, 1280));
    assert_eq!(frames, 60);
    assert_eq!(rate, "30/1");
    assert_eq!(transfer, "bt709");
    let p = meta.proxy.as_ref().unwrap();
    assert_eq!((p.width, p.height, p.fps, p.frames), (720, 1280, 30, 60));
    let f = frame_rgb(&proxy, 1.0, 72, 128);
    assert!(
        is_blue(pixel(&f, 72, 36, 20)),
        "{:?}",
        pixel(&f, 72, 36, 20)
    );
    assert!(
        is_red(pixel(&f, 72, 36, 108)),
        "{:?}",
        pixel(&f, 72, 36, 108)
    );
    let pinfo = probe_video(Path::new(FFMPEG), &proxy).unwrap();
    assert!(!pinfo.has_audio, "the proxy has no sound");
    assert_eq!(pinfo.rotation, 0);

    // The strip: two tiles (0 s and 1 s) of 51x90 (9:16), upright.
    let strip = meta.strip.unwrap();
    assert_eq!(
        (
            strip.tiles,
            strip.tile_width,
            strip.tile_height,
            strip.interval_ms
        ),
        (2, 51, 90, 1000)
    );
    let img = image::open(cache.join(STRIP_FILE)).unwrap().to_rgb8();
    assert_eq!(img.dimensions(), (102, 90));
    for tile in 0..2 {
        let top = img.get_pixel(tile * 51 + 25, 10).0;
        let bottom = img.get_pixel(tile * 51 + 25, 80).0;
        assert!(is_blue((top[0], top[1], top[2])), "tile {tile} top {top:?}");
        assert!(
            is_red((bottom[0], bottom[1], bottom[2])),
            "tile {tile} bottom {bottom:?}"
        );
    }

    // The sound: AAC 48 kHz stereo, as long as the source; the waveform: 50 a second, loud.
    let audio = cache.join(AUDIO_FILE);
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_name,sample_rate,channels:format=duration",
            "-of",
            "json",
        ])
        .arg(&audio)
        .output()
        .unwrap();
    let a: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(a["streams"][0]["codec_name"], "aac");
    assert_eq!(a["streams"][0]["sample_rate"], "48000");
    assert_eq!(a["streams"][0]["channels"], 2);
    let secs: f64 = a["format"]["duration"].as_str().unwrap().parse().unwrap();
    assert!((secs - 2.0).abs() < 0.1, "{secs}");
    let wave: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(cache.join(WAVE_FILE)).unwrap()).unwrap();
    assert_eq!(wave["per_second"], 50);
    let peaks = wave["peaks"].as_array().unwrap();
    assert!((98..=102).contains(&peaks.len()), "{}", peaks.len());
    // lavfi's sine is at 1/8 of full scale: about 32 of 255.
    let mid = peaks[50].as_u64().unwrap();
    assert!((25..=40).contains(&mid), "{mid}");

    // A second run finds everything there and only rewrites meta.json.
    let stamp = std::fs::metadata(&proxy).unwrap().modified().unwrap();
    derive_media(
        Path::new(FFMPEG),
        &phone,
        "video",
        "key1",
        &cache,
        &Limits::none(),
        &|_| {},
    )
    .unwrap();
    assert_eq!(
        std::fs::metadata(&proxy).unwrap().modified().unwrap(),
        stamp
    );
}

#[test]
fn a_clip_without_sound_gets_no_audio_and_no_waveform() {
    if !have(FFMPEG) || !have("ffprobe") {
        return;
    }
    let dir = scratch("silent");
    let clip = dir.join("silent.mp4");
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc2=s=320x240:r=30:d=1.5",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
        clip.to_str().unwrap(),
    ]);
    let cache = dir.join("cache/k");
    let meta = derive_media(
        Path::new(FFMPEG),
        &clip,
        "video",
        "k",
        &cache,
        &Limits::none(),
        &|_| {},
    )
    .unwrap();
    assert_eq!(visible(&cache), [META_FILE, PROXY_FILE, STRIP_FILE]);
    assert!(!meta.has_audio && meta.audio.is_none() && meta.wave.is_none());
    let (frames, rate, _, w, h) = stream_facts(&cache.join(PROXY_FILE));
    assert_eq!(
        (frames, rate.as_str(), w, h),
        (45, "30/1", 320, 240),
        "not enlarged"
    );
}

#[test]
fn an_hlg_clip_gets_a_bt709_proxy() {
    if !have(FFMPEG) || !have("ffprobe") {
        return;
    }
    let encoders = Command::new(FFMPEG)
        .args(["-hide_banner", "-encoders"])
        .output()
        .unwrap();
    if !String::from_utf8_lossy(&encoders.stdout).contains("libx265") {
        eprintln!("no libx265: skipping");
        return;
    }
    let dir = scratch("hlg");
    let clip = dir.join("hlg.mov");
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc2=s=640x360:r=30:d=1",
        "-c:v",
        "libx265",
        "-pix_fmt",
        "yuv420p10le",
        "-x265-params",
        "colorprim=bt2020:transfer=arib-std-b67:colormatrix=bt2020nc:log-level=error",
        "-color_primaries",
        "bt2020",
        "-color_trc",
        "arib-std-b67",
        "-colorspace",
        "bt2020nc",
        "-tag:v",
        "hvc1",
        clip.to_str().unwrap(),
    ]);
    let info = probe_video(Path::new(FFMPEG), &clip).unwrap();
    assert!(info.is_hdr, "{info:?}");
    let cache = dir.join("cache/h");
    let meta = derive_media(
        Path::new(FFMPEG),
        &clip,
        "video",
        "h",
        &cache,
        &Limits::none(),
        &|_| {},
    )
    .unwrap();
    assert_eq!(meta.hdr, Some(true));
    let proxy = cache.join(PROXY_FILE);
    let pinfo = probe_video(Path::new(FFMPEG), &proxy).unwrap();
    assert_eq!(pinfo.color_transfer.as_deref(), Some("bt709"));
    assert_eq!(pinfo.color_primaries.as_deref(), Some("bt709"));
    assert_eq!(pinfo.color_space.as_deref(), Some("bt709"));
    assert_eq!(pinfo.pix_fmt.as_deref(), Some("yuv420p"));
    assert!(!pinfo.is_hdr);
    let tone_mapped = meta.proxy.unwrap().tone_mapped;
    if vimmer_media::tone_mapper(Path::new(FFMPEG)).is_some() {
        assert!(tone_mapped);
    }
}

#[test]
fn an_audio_file_gets_only_a_waveform() {
    if !have(FFMPEG) {
        return;
    }
    let dir = scratch("audio");
    let wav = dir.join("tone.wav");
    ffmpeg(&["-f", "lavfi", "-i", "sine=f=220:d=1", wav.to_str().unwrap()]);
    let cache = dir.join("cache/a");
    let meta = derive_media(
        Path::new(FFMPEG),
        &wav,
        "audio",
        "a",
        &cache,
        &Limits::none(),
        &|_| {},
    )
    .unwrap();
    assert_eq!(visible(&cache), [META_FILE, WAVE_FILE]);
    assert_eq!(meta.wave.unwrap().count, 50);
    assert!(meta
        .duration_ms
        .is_some_and(|ms| (990..=1010).contains(&ms)));
}

#[test]
fn a_broken_file_fails_naming_it_and_leaves_no_parts() {
    if !have(FFMPEG) {
        return;
    }
    let dir = scratch("broken");
    let bad = dir.join("broken clip.mp4");
    std::fs::write(&bad, b"not a video").unwrap();
    let cache = dir.join("cache/b");
    let err = derive_media(
        Path::new(FFMPEG),
        &bad,
        "video",
        "b",
        &cache,
        &Limits::none(),
        &|_| {},
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("broken clip.mp4"), "{err}");
    assert!(visible(&cache).is_empty());
    assert!(read_meta(&cache).is_none());

    // Cancelled before it starts: nothing is written either.
    let clip = dir.join("ok.mp4");
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc2=s=160x120:r=30:d=1",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        clip.to_str().unwrap(),
    ]);
    let limits = Limits {
        timeout: None,
        cancelled: std::sync::Arc::new(|| true),
    };
    let cache = dir.join("cache/c");
    let err = derive_media(
        Path::new(FFMPEG),
        &clip,
        "video",
        "c",
        &cache,
        &limits,
        &|_| {},
    )
    .unwrap_err();
    assert!(matches!(err, vimmer_media::MediaError::Cancelled), "{err}");
    assert!(visible(&cache).is_empty(), "{:?}", visible(&cache));
}
