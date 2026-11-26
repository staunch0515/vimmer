//! What a video file is: probed with `ffprobe` (JSON), or from `ffmpeg -i`'s banner when there is
//! no ffprobe beside ffmpeg or on the PATH.
//!
//! The size callers use is the **display** size: after the sample aspect ratio and the rotation a
//! phone stores in the stream (a portrait iPhone clip is coded 3840x2160 with a 90° display
//! matrix, and shows as 2160x3840). ffmpeg applies that rotation when it decodes, so a normalized
//! clip is upright and has the display size's shape.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde_json::Value;

use crate::audio::parse_ffmpeg_duration_ms;
use crate::MediaError;

/// The video stream's own length wins over the container's when they differ by more than this.
pub const STREAM_DURATION_TOLERANCE_MS: u64 = 100;

/// A video file, as probed.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct VideoInfo {
    /// Length in ms: the video stream's own length when it differs from the container's by more
    /// than [`STREAM_DURATION_TOLERANCE_MS`] (a longer audio track, an edit list), the
    /// container's otherwise.
    pub duration_ms: u64,
    /// Display width: after the sample aspect ratio and the rotation. What callers should use.
    pub width: u32,
    /// Display height, see `width`.
    pub height: u32,
    /// Stored width of the picture, before the rotation.
    pub coded_width: u32,
    /// Stored height of the picture, before the rotation.
    pub coded_height: u32,
    /// Degrees the stored picture is turned clockwise for display: 0, 90, 180 or 270.
    pub rotation: u32,
    /// The video stream's own length, when the file says it.
    pub stream_duration_ms: Option<u64>,
    /// Average frame rate (`30`, `29.97`), when there is one.
    pub fps: Option<f64>,
    pub has_audio: bool,
    /// Codec name (`h264`, `hevc`, `vp9`).
    pub codec: Option<String>,
    /// Pixel format (`yuv420p`, `yuv420p10le`).
    pub pix_fmt: Option<String>,
    /// Bits per sample of the picture (8, 10, 12).
    pub bit_depth: Option<u32>,
    /// Transfer characteristic as ffmpeg names it (`bt709`, `arib-std-b67` for HLG, `smpte2084`
    /// for PQ).
    pub color_transfer: Option<String>,
    /// Colour primaries (`bt709`, `bt2020`).
    pub color_primaries: Option<String>,
    /// YUV matrix (`bt709`, `bt2020nc`, `smpte170m`).
    pub color_space: Option<String>,
    /// `tv` (limited) or `pc` (full).
    pub color_range: Option<String>,
    /// HLG or PQ transfer: the picture needs tone mapping to look right in SDR.
    pub is_hdr: bool,
}

/// True for the HDR transfer characteristics: PQ (`smpte2084`) and HLG (`arib-std-b67`).
pub fn is_hdr_transfer(transfer: &str) -> bool {
    matches!(transfer, "smpte2084" | "arib-std-b67")
}

/// Display size from a stored size, a sample aspect ratio and a clockwise rotation.
fn display_size(coded: (u32, u32), sar: Option<(u32, u32)>, rotation: u32) -> (u32, u32) {
    let (mut w, h) = coded;
    if let Some((n, d)) = sar.filter(|&(n, d)| n > 0 && d > 0 && n != d) {
        w = ((f64::from(w) * f64::from(n) / f64::from(d)).round() as u32).max(1);
    }
    if rotation % 180 == 90 {
        (h, w)
    } else {
        (w, h)
    }
}

/// A rotation in degrees (any sign, any turn) as clockwise 0, 90, 180 or 270.
fn clockwise(degrees: f64) -> u32 {
    let quarter = (degrees / 90.0).round() as i64;
    (quarter.rem_euclid(4) * 90) as u32
}

fn bit_depth_of(pix_fmt: &str) -> u32 {
    for (tag, depth) in [
        ("16", 16),
        ("14", 14),
        ("12", 12),
        ("10", 10),
        ("p010", 10),
        ("9", 9),
    ] {
        if pix_fmt.contains(tag) {
            return depth;
        }
    }
    8
}

fn secs_to_ms(s: &str) -> Option<u64> {
    let v: f64 = s.trim().parse().ok()?;
    (v.is_finite() && v > 0.0).then(|| (v * 1000.0).round() as u64)
}

/// `HH:MM:SS.fffffffff` (Matroska's `DURATION` tag) in ms.
fn hms_to_ms(s: &str) -> Option<u64> {
    let mut parts = s.trim().split(':');
    let h: f64 = parts.next()?.parse().ok()?;
    let m: f64 = parts.next()?.parse().ok()?;
    let sec: f64 = parts.next()?.parse().ok()?;
    let total = (h * 3600.0 + m * 60.0 + sec) * 1000.0;
    (total.is_finite() && total > 0.0).then(|| total.round() as u64)
}

fn rate(s: &str) -> Option<f64> {
    let (n, d) = s.split_once('/')?;
    let (n, d): (f64, f64) = (n.parse().ok()?, d.parse().ok()?);
    (n > 0.0 && d > 0.0).then_some(n / d)
}

fn ratio(s: &str) -> Option<(u32, u32)> {
    let (n, d) = s.split_once(':')?;
    Some((n.parse().ok()?, d.parse().ok()?))
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && *s != "unknown")
        .map(str::to_string)
}

/// Reads `ffprobe -print_format json -show_format -show_streams` output. `None` without a video
/// stream (cover art does not count) or without a length: an audio file, an image, garbage.
pub fn parse_ffprobe_json(json: &str) -> Option<VideoInfo> {
    let root: Value = serde_json::from_str(json).ok()?;
    let streams = root.get("streams")?.as_array()?;
    let is_type = |s: &&Value, t: &str| s.get("codec_type").and_then(Value::as_str) == Some(t);
    let video = streams.iter().find(|s| {
        is_type(s, "video")
            && s.pointer("/disposition/attached_pic")
                .and_then(Value::as_i64)
                != Some(1)
    })?;
    let has_audio = streams.iter().any(|s| is_type(&s, "audio"));

    let dim = |k: &str| video.get(k).and_then(Value::as_u64).map(|v| v as u32);
    let coded = (dim("width")?, dim("height")?);
    if coded.0 == 0 || coded.1 == 0 {
        return None;
    }
    // The display matrix rotation is counter-clockwise; the old `rotate` tag is clockwise.
    let rotation = video
        .get("side_data_list")
        .and_then(Value::as_array)
        .and_then(|list| {
            list.iter()
                .find_map(|d| d.get("rotation").and_then(Value::as_f64))
        })
        .map(|ccw| clockwise(-ccw))
        .or_else(|| {
            video
                .pointer("/tags/rotate")
                .and_then(Value::as_str)
                .and_then(|r| r.parse::<f64>().ok())
                .map(clockwise)
        })
        .unwrap_or(0);
    let sar = text(video, "sample_aspect_ratio").and_then(|s| ratio(&s));
    let (width, height) = display_size(coded, sar, rotation);

    let stream_duration_ms = text(video, "duration")
        .and_then(|d| secs_to_ms(&d))
        .or_else(|| {
            let tags = video.get("tags")?.as_object()?;
            tags.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("duration"))
                .and_then(|(_, v)| hms_to_ms(v.as_str()?))
        });
    let format_ms = root
        .pointer("/format/duration")
        .and_then(Value::as_str)
        .and_then(secs_to_ms);
    let duration_ms = match (stream_duration_ms, format_ms) {
        (Some(s), Some(f)) if s.abs_diff(f) > STREAM_DURATION_TOLERANCE_MS => s,
        (_, Some(f)) => f,
        (Some(s), None) => s,
        (None, None) => return None,
    };

    let fps = text(video, "avg_frame_rate")
        .and_then(|r| rate(&r))
        .or_else(|| text(video, "r_frame_rate").and_then(|r| rate(&r)));
    let pix_fmt = text(video, "pix_fmt");
    let bit_depth = text(video, "bits_per_raw_sample")
        .and_then(|b| b.parse::<u32>().ok())
        .filter(|&b| b > 0)
        .or_else(|| pix_fmt.as_deref().map(bit_depth_of));
    let color_transfer = text(video, "color_transfer");
    let is_hdr = color_transfer.as_deref().is_some_and(is_hdr_transfer);
    Some(VideoInfo {
        duration_ms,
        width,
        height,
        coded_width: coded.0,
        coded_height: coded.1,
        rotation,
        stream_duration_ms,
        fps,
        has_audio,
        codec: text(video, "codec_name"),
        pix_fmt,
        bit_depth,
        color_transfer,
        color_primaries: text(video, "color_primaries"),
        color_space: text(video, "color_space"),
        color_range: text(video, "color_range"),
        is_hdr,
    })
}

/// Reads the first video stream of ffmpeg's banner: `Duration:`, `WxH`, `fps`, the display
/// matrix rotation and the colour tags of the first `Video:` stream line, and whether any `Audio:`
/// stream exists. `None` without a duration or a video stream (an audio file, an image, a broken
/// file). The fallback when there is no ffprobe.
pub fn parse_video_info(banner: &str) -> Option<VideoInfo> {
    let duration_ms = parse_ffmpeg_duration_ms(banner)?;
    let lines: Vec<&str> = banner.lines().collect();
    let at = lines
        .iter()
        .position(|l| l.contains("Stream #") && l.contains("Video:"))?;
    let video = lines[at];
    // Attached pictures (cover art in an audio file) are not a video.
    if video.contains("(attached pic)") {
        return None;
    }
    let after = video.split("Video:").nth(1)?;
    let coded = after
        .split([',', ' '])
        .filter_map(|tok| {
            let (w, h) = tok.split_once('x')?;
            Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?))
        })
        .find(|&(w, h)| w > 0 && h > 0)?;
    let fps = after.split(',').find_map(|part| {
        let part = part.trim();
        part.strip_suffix(" fps")?.trim().parse::<f64>().ok()
    });
    let sar = after
        .split("[SAR ")
        .nth(1)
        .and_then(|s| s.split_whitespace().next())
        .and_then(ratio);
    // `displaymatrix: rotation of -90.00 degrees` in the stream's side data (before the next
    // stream). Counter-clockwise, like ffprobe's.
    let rotation = lines[at + 1..]
        .iter()
        .take_while(|l| !l.contains("Stream #"))
        .find_map(|l| {
            let rest = l.split("rotation of ").nth(1)?;
            rest.split_whitespace().next()?.parse::<f64>().ok()
        })
        .map_or(0, |ccw| clockwise(-ccw));
    let (width, height) = display_size(coded, sar, rotation);
    // `yuv420p10le(tv, bt2020nc/bt2020/arib-std-b67)`: matrix/primaries/transfer.
    let pix_token = after.split_once(',').map_or("", |(_, rest)| {
        let rest = rest.trim_start();
        match (rest.find('('), rest.find(',')) {
            (Some(open), comma) if comma.is_none_or(|c| open < c) => {
                rest.find(')').map_or(rest, |close| &rest[..=close])
            }
            (_, Some(comma)) => &rest[..comma],
            _ => rest,
        }
    });
    let pix_fmt = pix_token
        .split('(')
        .next()
        .filter(|p| !p.is_empty())
        .map(str::to_string);
    let tags: Vec<&str> = pix_token
        .split_once('(')
        .map(|(_, t)| t.trim_end_matches(')'))
        .and_then(|t| t.split(", ").find(|p| p.contains('/')))
        .map(|t| t.split('/').collect())
        .unwrap_or_default();
    let color_transfer = tags.get(2).map(|s| s.to_string());
    let is_hdr = color_transfer.as_deref().is_some_and(is_hdr_transfer)
        || after.contains("smpte2084")
        || after.contains("arib-std-b67");
    let has_audio = banner
        .lines()
        .any(|l| l.contains("Stream #") && l.contains("Audio:"));
    Some(VideoInfo {
        duration_ms,
        width,
        height,
        coded_width: coded.0,
        coded_height: coded.1,
        rotation,
        stream_duration_ms: None,
        fps,
        has_audio,
        codec: after.split_whitespace().next().map(str::to_string),
        bit_depth: pix_fmt.as_deref().map(bit_depth_of),
        pix_fmt,
        color_transfer,
        color_primaries: tags.get(1).map(|s| s.to_string()),
        color_space: tags.first().map(|s| s.to_string()),
        color_range: None,
        is_hdr,
    })
}

/// The ffprobe that belongs to `ffmpeg`: the `ffprobe` beside it when there is one, else
/// `ffprobe` on the PATH.
pub fn ffprobe_path(ffmpeg: &Path) -> PathBuf {
    let name = match ffmpeg.extension() {
        Some(ext) => format!("ffprobe.{}", ext.to_string_lossy()),
        None => "ffprobe".to_string(),
    };
    match ffmpeg.parent() {
        Some(dir) if !dir.as_os_str().is_empty() && dir.join(&name).is_file() => dir.join(name),
        _ => PathBuf::from(name),
    }
}

/// Probes `path` with ffprobe (beside `ffmpeg`, else on the PATH), or with `ffmpeg -i` when there
/// is no ffprobe. A missing file, a file ffmpeg cannot open and a file without a video stream are
/// each a [`MediaError::Video`] with the reason.
pub fn probe_video(ffmpeg: &Path, path: &Path) -> Result<VideoInfo, MediaError> {
    let err = |reason: String| MediaError::Video {
        path: path.display().to_string(),
        reason,
    };
    if !path.is_file() {
        return Err(err("file not found".into()));
    }
    let probed = std::process::Command::new(ffprobe_path(ffmpeg))
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(path)
        .output();
    match probed {
        Ok(output) => {
            let stdout = String::from_utf8_lossy(&output.stdout);
            if let Some(info) = parse_ffprobe_json(&stdout) {
                return Ok(info);
            }
            let stderr = String::from_utf8_lossy(&output.stderr);
            let last = stderr.lines().rev().find(|l| !l.trim().is_empty());
            Err(err(match last {
                Some(line) if !output.status.success() => {
                    format!("not a video ffmpeg can open ({})", line.trim())
                }
                _ => "not a video: no video stream with a duration (an image or an audio file?)"
                    .into(),
            }))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => probe_with_ffmpeg(ffmpeg, path),
        Err(e) => Err(e.into()),
    }
}

/// The fallback probe: `ffmpeg -i`'s banner.
fn probe_with_ffmpeg(ffmpeg: &Path, path: &Path) -> Result<VideoInfo, MediaError> {
    let output = std::process::Command::new(ffmpeg)
        .args(["-hide_banner", "-nostdin", "-i"])
        .arg(path)
        .output()?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    parse_video_info(&stderr).ok_or_else(|| {
        let reason = if !stderr.contains("Duration:") {
            let last = stderr
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty() && !l.contains("output file"))
                .unwrap_or("")
                .trim();
            format!("not a video ffmpeg can open ({last})")
        } else {
            "not a video: no video stream with a duration (an image or an audio file?)".into()
        };
        MediaError::Video {
            path: path.display().to_string(),
            reason,
        }
    })
}

/// How this ffmpeg can turn HDR into SDR.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ToneMapper {
    /// `zscale` (zimg) to linear light, `tonemap`, `zscale` back to BT.709. CPU, deterministic.
    Zscale,
    /// `libplacebo` (needs a Vulkan device at run time).
    Libplacebo,
}

impl ToneMapper {
    pub fn as_str(self) -> &'static str {
        match self {
            ToneMapper::Zscale => "zscale",
            ToneMapper::Libplacebo => "libplacebo",
        }
    }
}

/// Which tone mapper a `ffmpeg -filters` listing offers: `zscale` + `tonemap` first (CPU,
/// deterministic), then `libplacebo`; `None` when neither is built in.
pub fn tone_mapper_from_filters(listing: &str) -> Option<ToneMapper> {
    let names: Vec<&str> = listing
        .lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            let flags = it.next()?;
            // Filter lines start with a flags column (`T.C`, `..`, `.S`), then the name.
            (flags
                .chars()
                .all(|c| matches!(c, '.' | 'T' | 'S' | 'C' | 'A' | 'V' | 'N' | '|')))
            .then(|| it.next())
            .flatten()
        })
        .collect();
    let has = |n: &str| names.contains(&n);
    if has("zscale") && has("tonemap") {
        Some(ToneMapper::Zscale)
    } else if has("libplacebo") {
        Some(ToneMapper::Libplacebo)
    } else {
        None
    }
}

/// The tone mapper `ffmpeg` offers, asked once per binary (`ffmpeg -filters`).
pub fn tone_mapper(ffmpeg: &Path) -> Option<ToneMapper> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Option<ToneMapper>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(ffmpeg) {
        return *hit;
    }
    let found = std::process::Command::new(ffmpeg)
        .args(["-hide_banner", "-nostdin", "-filters"])
        .output()
        .ok()
        .and_then(|o| tone_mapper_from_filters(&String::from_utf8_lossy(&o.stdout)));
    cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(ffmpeg.to_path_buf(), found);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const BANNER: &str = "Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'a.mp4':
  Metadata:
    major_brand     : isom
  Duration: 00:00:04.00, start: 0.000000, bitrate: 412 kb/s
  Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(progressive), 640x360 [SAR 1:1 DAR 16:9], 403 kb/s, 30 fps, 30 tbr, 15360 tbn (default)
  Stream #0:1[0x2](und): Audio: aac (LC) (mp4a / 0x6134706D), 48000 Hz, stereo, fltp, 2 kb/s (default)
At least one output file must be specified";

    #[test]
    fn banner_parses_size_rate_and_audio() {
        let info = parse_video_info(BANNER).unwrap();
        assert_eq!(
            (
                info.duration_ms,
                info.width,
                info.height,
                info.fps,
                info.has_audio
            ),
            (4_000, 640, 360, Some(30.0), true)
        );
        assert_eq!((info.rotation, info.is_hdr), (0, false));
        assert_eq!(info.pix_fmt.as_deref(), Some("yuv420p"));
        let webm = "  Duration: 00:00:02.50, start: 0.000000, bitrate: 1 kb/s
  Stream #0:0: Video: vp9 (Profile 0), yuv420p(tv, progressive), 1280x720, SAR 1:1 DAR 16:9, 29.97 fps, 29.97 tbr, 1k tbn (default)";
        let info = parse_video_info(webm).unwrap();
        assert_eq!(
            (info.width, info.height, info.fps),
            (1280, 720, Some(29.97))
        );
        assert!(!info.has_audio);
    }

    #[test]
    fn banner_reads_rotation_and_hdr_tags() {
        let banner = "  Duration: 00:00:03.00, start: 0.000000, bitrate: 6280 kb/s
  Stream #0:0[0x1](und): Video: hevc (Main 10) (hvc1 / 0x31637668), yuv420p10le(tv, bt2020nc/bt2020/arib-std-b67), 3840x2160, 40000 kb/s, 29.97 fps, 29.97 tbr, 600 tbn (default)
    Side data:
      displaymatrix: rotation of -90.00 degrees
  Stream #0:1[0x2](und): Audio: aac (LC) (mp4a / 0x6134706D), 48000 Hz, stereo, fltp, 69 kb/s (default)";
        let info = parse_video_info(banner).unwrap();
        assert_eq!((info.coded_width, info.coded_height), (3840, 2160));
        assert_eq!((info.width, info.height, info.rotation), (2160, 3840, 90));
        assert!(info.is_hdr);
        assert_eq!(info.color_transfer.as_deref(), Some("arib-std-b67"));
        assert_eq!(info.color_space.as_deref(), Some("bt2020nc"));
        assert_eq!(info.bit_depth, Some(10));
    }

    #[test]
    fn banner_audio_only_and_cover_art_and_garbage_are_not_video() {
        let audio = "  Duration: 00:00:02.00, start: 0.0, bitrate: 1 kb/s
  Stream #0:0: Audio: mp3, 44100 Hz, stereo, fltp, 128 kb/s";
        assert_eq!(parse_video_info(audio), None);
        let art = "  Duration: 00:00:02.00, start: 0.0, bitrate: 1 kb/s
  Stream #0:0: Audio: mp3, 44100 Hz, stereo, fltp, 128 kb/s
  Stream #0:1: Video: mjpeg (Baseline), yuvj420p(pc), 500x500, 90k tbr, 90k tbn (attached pic)";
        assert_eq!(parse_video_info(art), None);
        assert_eq!(parse_video_info("moov atom not found"), None);
    }

    /// A portrait iPhone clip: HEVC 10-bit HLG, coded landscape, display matrix -90°, a container
    /// longer than the picture (the audio runs on).
    const IPHONE: &str = r#"{
      "streams": [
        {"index": 0, "codec_name": "hevc", "codec_type": "video", "profile": "Main 10",
         "width": 3840, "height": 2160, "coded_width": 3840, "coded_height": 2160,
         "sample_aspect_ratio": "1:1", "pix_fmt": "yuv420p10le", "color_range": "tv",
         "color_space": "bt2020nc", "color_transfer": "arib-std-b67", "color_primaries": "bt2020",
         "r_frame_rate": "30/1", "avg_frame_rate": "18000/601", "duration": "4.006667",
         "disposition": {"default": 1, "attached_pic": 0},
         "tags": {"rotate": "90", "handler_name": "Core Media Video"},
         "side_data_list": [
           {"side_data_type": "DOVI configuration record", "dv_profile": 8},
           {"side_data_type": "Display Matrix", "displaymatrix": "...", "rotation": -90}
         ]},
        {"index": 1, "codec_name": "aac", "codec_type": "audio", "duration": "4.250000"},
        {"index": 2, "codec_type": "data", "codec_tag_string": "mebx"}
      ],
      "format": {"format_name": "mov,mp4,m4a,3gp,3g2,mj2", "duration": "4.250000"}
    }"#;

    #[test]
    fn ffprobe_json_reads_an_iphone_portrait_hlg_clip() {
        let info = parse_ffprobe_json(IPHONE).unwrap();
        assert_eq!((info.coded_width, info.coded_height), (3840, 2160));
        assert_eq!((info.width, info.height, info.rotation), (2160, 3840, 90));
        assert_eq!(info.stream_duration_ms, Some(4_007));
        assert_eq!(
            info.duration_ms, 4_007,
            "the picture's own length, not the audio's"
        );
        assert!((info.fps.unwrap() - 29.95).abs() < 0.01);
        assert!(info.has_audio && info.is_hdr);
        assert_eq!(info.bit_depth, Some(10));
        assert_eq!(info.codec.as_deref(), Some("hevc"));
        assert_eq!(info.color_primaries.as_deref(), Some("bt2020"));
        assert_eq!(info.color_space.as_deref(), Some("bt2020nc"));
        assert_eq!(info.color_range.as_deref(), Some("tv"));
    }

    #[test]
    fn ffprobe_json_rotation_sar_tags_and_durations() {
        // Counter-clockwise 90 (ffmpeg -display_rotation 90) is clockwise 270: still portrait.
        let ccw = r#"{"streams":[{"codec_type":"video","codec_name":"h264","width":1920,"height":1080,
            "pix_fmt":"yuv420p","bits_per_raw_sample":"8","avg_frame_rate":"30/1","duration":"3.000000",
            "side_data_list":[{"side_data_type":"Display Matrix","rotation":90}]}],
            "format":{"duration":"3.020000"}}"#;
        let info = parse_ffprobe_json(ccw).unwrap();
        assert_eq!((info.width, info.height, info.rotation), (1080, 1920, 270));
        assert_eq!(
            info.duration_ms, 3_020,
            "within tolerance: the container's length"
        );
        assert!(!info.has_audio && !info.is_hdr);
        assert_eq!(info.bit_depth, Some(8));

        // Only the old `rotate` tag; 180 keeps the shape. Anamorphic DV widens.
        let tag = r#"{"streams":[{"codec_type":"video","width":720,"height":576,
            "sample_aspect_ratio":"16:11","tags":{"rotate":"180"}}],"format":{"duration":"2.5"}}"#;
        let info = parse_ffprobe_json(tag).unwrap();
        assert_eq!((info.width, info.height, info.rotation), (1047, 576, 180));
        assert_eq!(info.fps, None);

        // Matroska: no stream `duration`, a `DURATION` tag; PQ is HDR.
        let mkv = r#"{"streams":[{"codec_type":"video","codec_name":"hevc","width":3840,"height":2160,
            "pix_fmt":"yuv420p10le","color_transfer":"smpte2084","avg_frame_rate":"24000/1001",
            "tags":{"DURATION":"00:00:12.512000000"}}],"format":{"duration":"12.600000"}}"#;
        let info = parse_ffprobe_json(mkv).unwrap();
        assert_eq!(info.stream_duration_ms, Some(12_512));
        assert_eq!(info.duration_ms, 12_600, "88 ms apart: the container's");
        assert!(info.is_hdr);
        assert_eq!(info.bit_depth, Some(10));
    }

    #[test]
    fn ffprobe_json_without_a_video_stream_is_none() {
        let audio = r#"{"streams":[{"codec_type":"audio","codec_name":"mp3"}],"format":{"duration":"2.0"}}"#;
        assert_eq!(parse_ffprobe_json(audio), None);
        let art = r#"{"streams":[{"codec_type":"audio"},{"codec_type":"video","codec_name":"mjpeg",
            "width":500,"height":500,"disposition":{"attached_pic":1}}],"format":{"duration":"2.0"}}"#;
        assert_eq!(parse_ffprobe_json(art), None);
        let image = r#"{"streams":[{"codec_type":"video","codec_name":"png","width":10,"height":10}],
            "format":{"format_name":"png_pipe"}}"#;
        assert_eq!(parse_ffprobe_json(image), None, "no length");
        assert_eq!(parse_ffprobe_json(""), None);
        assert_eq!(parse_ffprobe_json("{}"), None);
    }

    #[test]
    fn ffprobe_sits_beside_ffmpeg_or_on_the_path() {
        assert_eq!(ffprobe_path(Path::new("ffmpeg")), PathBuf::from("ffprobe"));
        assert_eq!(
            ffprobe_path(Path::new("/no/such/dir/ffmpeg")),
            PathBuf::from("ffprobe")
        );
        let dir = std::env::temp_dir().join(format!("vimmer-ffprobe-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ffprobe"), b"").unwrap();
        assert_eq!(ffprobe_path(&dir.join("ffmpeg")), dir.join("ffprobe"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_file_is_a_clear_error() {
        let err = probe_video(Path::new("ffmpeg"), Path::new("/no/such/clip.mp4")).unwrap_err();
        assert_eq!(err.to_string(), "video /no/such/clip.mp4: file not found");
    }

    #[test]
    fn tone_mapper_prefers_zscale_then_libplacebo() {
        let both = " .S zscale            V->V       Apply resizing.\n .S tonemap           V->V       Conversion.\n ... libplacebo        N->V       Apply various GPU filters.";
        assert_eq!(tone_mapper_from_filters(both), Some(ToneMapper::Zscale));
        let gpu = " .. scale             V->V       Scale.\n ... libplacebo        N->V       GPU.\n .S tonemap  V->V x";
        assert_eq!(tone_mapper_from_filters(gpu), Some(ToneMapper::Libplacebo));
        let none = " .S tonemap           V->V       Conversion.\n .. scale V->V x";
        assert_eq!(tone_mapper_from_filters(none), None);
    }
}
