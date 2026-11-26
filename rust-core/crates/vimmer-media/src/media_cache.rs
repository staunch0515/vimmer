//! Files derived once from an imported media file, for the editor's preview: a proxy video, the
//! sound as AAC, a filmstrip and a waveform, plus `meta.json` describing them.
//!
//! They live in `<public>/generated/media/<key>/`, where `<key>` is [`quick_fingerprint`] of the
//! source: the same file in several projects is processed once, and the folder can be deleted at
//! any time. Every file is written next to its final name under a hidden `.part` name and renamed
//! when complete, and `meta.json` is written last: a folder without it (or with an older
//! [`DERIVED_VERSION`]) is not ready, whatever else is in it.
//!
//! * `proxy.mp4`: H.264 yuv420p, long edge at most [`PROXY_LONG_EDGE`] (never enlarged), constant
//!   [`PROXY_FPS`] fps, GOP 15 without B-frames, `+faststart`, no sound; upright and BT.709 SDR.
//!   Frame n is the source at n/30 s. Made by a [`ClipJob`], so rotation and tone mapping are
//!   exactly what normalization does.
//! * `audio.m4a`: AAC 160k, 48 kHz stereo, the first sound track, as long as the source.
//! * `strip.jpg`: tiles [`STRIP_TILE_HEIGHT`] px high at the display aspect, side by side, one
//!   every `max(1 s, duration/120)`, at most [`STRIP_MAX_TILES`] (see [`strip_geometry`]); tile i
//!   shows the source at `i * interval`. Cut from the proxy (already upright and SDR, and cheap to
//!   decode).
//! * `wave.json`: `{"per_second": 50, "peaks": [0..255, ...]}`, absolute peaks of the sound mixed
//!   to mono.
//!
//! A video gets all of them (no `audio.m4a`/`wave.json` without sound); an audio file only
//! `wave.json`; other files nothing.

use std::collections::HashSet;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use vimmer_dsl::{ImageFit, Resolution};

use crate::audio::{AudioProbe, FfmpegProbe};
use crate::process::{run_limited, Limits};
use crate::video_norm::{fingerprint_bytes, fingerprint_str, ClipJob, ToneMap};
use crate::video_probe::{probe_video, tone_mapper, VideoInfo};
use crate::MediaError;

/// The cache folder, relative to the renderer's public folder.
pub const MEDIA_CACHE_DIR: &str = "generated/media";
/// Bumped when a derived file changes its spec: older folders are made again.
pub const DERIVED_VERSION: u32 = 1;
pub const PROXY_FILE: &str = "proxy.mp4";
pub const AUDIO_FILE: &str = "audio.m4a";
pub const STRIP_FILE: &str = "strip.jpg";
pub const WAVE_FILE: &str = "wave.json";
pub const META_FILE: &str = "meta.json";
/// Frame rate of a proxy.
pub const PROXY_FPS: u32 = 30;
/// Longest side of a proxy, px.
pub const PROXY_LONG_EDGE: u32 = 1280;
/// Quality of a proxy (x264 CRF): a preview, not a master; about a third of the size of CRF 18.
pub const PROXY_CRF: u32 = 23;
/// Height of a filmstrip tile, px.
pub const STRIP_TILE_HEIGHT: u32 = 90;
/// Most tiles in a filmstrip.
pub const STRIP_MAX_TILES: u32 = 120;
/// Shortest time between filmstrip tiles, ms.
pub const STRIP_MIN_INTERVAL_MS: u64 = 1000;
/// Peaks per second of a waveform.
pub const WAVE_PER_SECOND: u32 = 50;
/// Sample rate the sound is decoded at for the waveform (160 samples per peak).
pub const WAVE_DECODE_RATE: u32 = 8000;
/// Part files older than this are leftovers of a run that was killed, and are removed by
/// [`prune_cache`].
pub const STALE_PART: Duration = Duration::from_secs(3600);

/// A cheap identity of a file's content: its length and its first and last MiB. Reading a
/// camcorder file of several GB in full would take longer than an import. The cache key of
/// derived files.
pub fn quick_fingerprint(path: &Path) -> std::io::Result<String> {
    const PART: u64 = 1 << 20;
    let mut file = fs::File::open(path)?;
    let len = file.metadata()?.len();
    let mut text = format!("{len}|");
    let mut buf = vec![0u8; PART as usize];
    let n = read_full(&mut file, &mut buf)?;
    text.push_str(&fingerprint_bytes(&buf[..n]));
    if len > PART {
        file.seek(SeekFrom::Start(len.saturating_sub(PART).max(PART)))?;
        let n = read_full(&mut file, &mut buf)?;
        text.push_str(&fingerprint_bytes(&buf[..n]));
    }
    Ok(fingerprint_str(&text))
}

fn read_full(file: &mut fs::File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        match file.read(&mut buf[filled..])? {
            0 => break,
            n => filled += n,
        }
    }
    Ok(filled)
}

/// True for the kinds that get derived files (`video`, `audio`); images, icons and fonts get none.
pub fn has_derived_files(kind: &str) -> bool {
    matches!(kind, "video" | "audio")
}

/// Where the derived files of `key` live, under the cache folder `root`.
pub fn cache_dir(root: &Path, key: &str) -> PathBuf {
    root.join(key)
}

/// How a filmstrip is cut: `tiles` tiles of `tile_width` x `tile_height`, tile i showing the
/// source at `i * interval_ms`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StripGeometry {
    pub tiles: u32,
    pub tile_width: u32,
    pub tile_height: u32,
    pub interval_ms: u64,
}

/// The filmstrip of a picture `width` x `height` (display size) lasting `duration_ms`: one tile
/// every `max(1 s, duration/120)` (rounded up to a whole ms), as many as start before the end, at
/// most 120 and at least one; tiles 90 px high at the display aspect. The strip stays within
/// JPEG's 65535 px width.
pub fn strip_geometry(duration_ms: u64, width: u32, height: u32) -> StripGeometry {
    let interval_ms = STRIP_MIN_INTERVAL_MS.max(duration_ms.div_ceil(u64::from(STRIP_MAX_TILES)));
    let tiles = duration_ms
        .div_ceil(interval_ms)
        .clamp(1, u64::from(STRIP_MAX_TILES)) as u32;
    let aspect = if width > 0 && height > 0 {
        f64::from(width) / f64::from(height)
    } else {
        16.0 / 9.0
    };
    let tile_width =
        ((f64::from(STRIP_TILE_HEIGHT) * aspect).round() as u32).clamp(1, 65_000 / tiles);
    StripGeometry {
        tiles,
        tile_width,
        tile_height: STRIP_TILE_HEIGHT,
        interval_ms,
    }
}

/// ffmpeg arguments that cut the filmstrip `geometry` from `src` (the proxy: constant frame rate,
/// upright, SDR) into the JPEG `dst`. `fps` with `round=up` takes, for tile i, the frame shown at
/// exactly `i * interval`; a short file leaves the last tiles black.
pub fn strip_args(src: &Path, dst: &Path, geometry: &StripGeometry) -> Vec<String> {
    let filter = format!(
        "fps=1000/{interval}:round=up,scale={w}:{h},setsar=1,tile={tiles}x1",
        interval = geometry.interval_ms,
        w = geometry.tile_width,
        h = geometry.tile_height,
        tiles = geometry.tiles,
    );
    let mut args = base_args();
    args.push(src.display().to_string());
    args.extend(
        [
            "-map",
            "0:v:0",
            "-vf",
            &filter,
            "-frames:v",
            "1",
            "-update",
            "1",
            "-q:v",
            "4",
        ]
        .map(String::from),
    );
    args.push(dst.display().to_string());
    args
}

/// The normalization that makes the proxy of a video: the whole file, at its own speed, 30 fps,
/// `ceil(duration * 30)` frames (frame n is the source at n/30 s), contained in a 1280 px square
/// (so the long edge is at most 1280, never enlarged), tone-mapped when `tone_map` is set.
pub fn proxy_job(src: &Path, info: &VideoInfo, tone_map: Option<ToneMap>) -> ClipJob {
    ClipJob {
        src: src.to_path_buf(),
        trim_start_ms: 0,
        source_ms: info.duration_ms.max(1),
        speed: 1.0,
        fps: PROXY_FPS,
        frames: proxy_frames(info.duration_ms),
        source_size: Resolution {
            width: info.width,
            height: info.height,
        },
        target: Resolution {
            width: PROXY_LONG_EDGE,
            height: PROXY_LONG_EDGE,
        },
        fit: ImageFit::Contain,
        tone_map,
    }
}

/// Frames of a proxy of a file lasting `duration_ms` (at least one).
pub fn proxy_frames(duration_ms: u64) -> u64 {
    (duration_ms * u64::from(PROXY_FPS)).div_ceil(1000).max(1)
}

/// ffmpeg arguments that write the proxy of `job` to `dst`: the normalization's own arguments
/// (upright, BT.709, GOP 15, no B-frames, no sound, `+faststart`) at [`PROXY_CRF`].
pub fn proxy_args(job: &ClipJob, dst: &Path) -> Vec<String> {
    let mut args = job.video_args(dst);
    if let Some(i) = args.iter().position(|a| a == "-crf") {
        if let Some(value) = args.get_mut(i + 1) {
            *value = PROXY_CRF.to_string();
        }
    }
    args
}

/// ffmpeg arguments that write the first sound track of `src` to `dst` (an `.m4a`): AAC 160k,
/// 48 kHz stereo.
pub fn audio_args(src: &Path, dst: &Path) -> Vec<String> {
    let mut args = base_args();
    args.push(src.display().to_string());
    args.extend(
        [
            "-map",
            "0:a:0",
            "-vn",
            "-sn",
            "-dn",
            "-ac",
            "2",
            "-ar",
            "48000",
            "-c:a",
            "aac",
            "-b:a",
            "160k",
            "-movflags",
            "+faststart",
        ]
        .map(String::from),
    );
    args.push(dst.display().to_string());
    args
}

/// ffmpeg arguments that decode the first sound track of `src`, mixed to mono, as 16-bit samples
/// at [`WAVE_DECODE_RATE`] on stdout.
pub fn wave_decode_args(src: &Path) -> Vec<String> {
    let mut args = base_args();
    args.push(src.display().to_string());
    args.extend(
        [
            "-map",
            "0:a:0",
            "-vn",
            "-ac",
            "1",
            "-ar",
            &WAVE_DECODE_RATE.to_string(),
            "-f",
            "s16le",
            "-c:a",
            "pcm_s16le",
            "pipe:1",
        ]
        .map(String::from),
    );
    args
}

fn base_args() -> Vec<String> {
    ["-y", "-hide_banner", "-nostdin", "-loglevel", "error", "-i"]
        .map(String::from)
        .to_vec()
}

/// Absolute peaks of mono 16-bit samples at `rate` Hz, `per_second` per second, scaled to 0..=255
/// (full scale is 255). The last peak covers what is left.
pub fn wave_peaks(samples: &[i16], rate: u32, per_second: u32) -> Vec<u8> {
    let window = (rate / per_second.max(1)).max(1) as usize;
    samples
        .chunks(window)
        .map(|chunk| {
            let peak = chunk
                .iter()
                .map(|s| i32::from(*s).unsigned_abs())
                .max()
                .unwrap_or(0);
            ((f64::from(peak) / 32768.0 * 255.0).round() as u32).min(255) as u8
        })
        .collect()
}

/// The `wave.json` text of `peaks`.
pub fn wave_json(peaks: &[u8]) -> String {
    serde_json::json!({ "per_second": WAVE_PER_SECOND, "peaks": peaks }).to_string()
}

/// What `meta.json` says: the probe of the source and the parameters of each derived file
/// (`None`: not made, as for the sound of a silent video).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DerivedMeta {
    pub version: u32,
    pub key: String,
    /// `video` or `audio`.
    pub kind: String,
    /// File name of the source it was made from (any copy with the same key would do).
    pub source: String,
    pub duration_ms: Option<u64>,
    /// Display size (upright).
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub rotation: Option<u32>,
    pub fps: Option<f64>,
    pub has_audio: bool,
    pub hdr: Option<bool>,
    pub proxy: Option<ProxyMeta>,
    pub audio: Option<AudioMeta>,
    pub strip: Option<StripGeometry>,
    pub wave: Option<WaveMeta>,
    pub created_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyMeta {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub frames: u64,
    /// The source was HDR and was tone-mapped (false for an HDR source without a tone mapper).
    pub tone_mapped: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioMeta {
    pub sample_rate: u32,
    pub channels: u32,
    pub bitrate: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaveMeta {
    pub per_second: u32,
    pub count: usize,
}

/// The `meta.json` in `dir`, when it is there, readable and of this [`DERIVED_VERSION`]: the
/// folder is ready.
pub fn read_meta(dir: &Path) -> Option<DerivedMeta> {
    let text = fs::read_to_string(dir.join(META_FILE)).ok()?;
    let meta: DerivedMeta = serde_json::from_str(&text).ok()?;
    (meta.version == DERIVED_VERSION).then_some(meta)
}

/// A hidden name next to `target` for writing it: `.<name>.<pid>-<n>.part.<ext>`. Unique within
/// the process, and it keeps the extension so ffmpeg picks the right format.
pub fn part_path(target: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let name = target
        .file_name()
        .map_or_else(|| "file".into(), |n| n.to_string_lossy().into_owned());
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) => (s.to_string(), format!(".{e}")),
        None => (name.clone(), String::new()),
    };
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    target.with_file_name(format!(".{stem}.{}-{n}.part{ext}", std::process::id()))
}

fn is_part(name: &str) -> bool {
    name.starts_with('.') && name.contains(".part")
}

/// Writes `bytes` to `path` through a part file next to it and a rename: a reader sees the old
/// file or the whole new one, never half of it.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let part = part_path(path);
    if let Err(e) = fs::write(&part, bytes).and_then(|()| fs::rename(&part, path)) {
        let _ = fs::remove_file(&part);
        return Err(e);
    }
    Ok(())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// Runs ffmpeg with `args`, whose output is `part`, and renames `part` to `target` on success.
/// On any failure the part file is removed; ffmpeg's last error line goes in the error, which
/// names `src`.
fn run_to(
    ffmpeg: &Path,
    args: Vec<String>,
    src: &Path,
    part: &Path,
    target: &Path,
    what: &str,
    limits: &Limits,
) -> Result<(), MediaError> {
    let mut cmd = Command::new(ffmpeg);
    cmd.args(args);
    let output = run_limited(cmd, limits).inspect_err(|_| {
        let _ = fs::remove_file(part);
    })?;
    if !output.status.success() || !part.is_file() {
        let _ = fs::remove_file(part);
        return Err(MediaError::Video {
            path: src.display().to_string(),
            reason: format!(
                "ffmpeg could not make the {what} ({})",
                last_line(&output.stderr)
            ),
        });
    }
    fs::rename(part, target).inspect_err(|_| {
        let _ = fs::remove_file(part);
    })?;
    Ok(())
}

fn last_line(stderr: &[u8]) -> String {
    String::from_utf8_lossy(stderr)
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("no message")
        .trim()
        .to_string()
}

/// Writes `audio.m4a` for `src` into `dir` (made if needed) unless it is there; returns its path.
/// The caller knows `src` has sound.
pub fn ensure_audio(
    ffmpeg: &Path,
    src: &Path,
    dir: &Path,
    limits: &Limits,
) -> Result<PathBuf, MediaError> {
    let target = dir.join(AUDIO_FILE);
    if target.is_file() {
        return Ok(target);
    }
    fs::create_dir_all(dir)?;
    let part = part_path(&target);
    run_to(
        ffmpeg,
        audio_args(src, &part),
        src,
        &part,
        &target,
        "preview sound",
        limits,
    )?;
    Ok(target)
}

/// Decodes the sound of `src` and writes `wave.json` into `dir`; returns the number of peaks.
fn write_wave(ffmpeg: &Path, src: &Path, dir: &Path, limits: &Limits) -> Result<usize, MediaError> {
    let mut cmd = Command::new(ffmpeg);
    cmd.args(wave_decode_args(src));
    let output = run_limited(cmd, limits)?;
    if !output.status.success() {
        return Err(MediaError::Video {
            path: src.display().to_string(),
            reason: format!(
                "ffmpeg could not read the sound for the waveform ({})",
                last_line(&output.stderr)
            ),
        });
    }
    let samples: Vec<i16> = output
        .stdout
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes(*b))
        .collect();
    let peaks = wave_peaks(&samples, WAVE_DECODE_RATE, WAVE_PER_SECOND);
    write_atomic(&dir.join(WAVE_FILE), wave_json(&peaks).as_bytes())?;
    Ok(peaks.len())
}

/// Makes every derived file of `src` (a `kind` file whose content key is `key`) in `dir`, skipping
/// those already there, and writes `meta.json` last. `progress` gets 0..1 as steps finish. Errors
/// name the file; a cancelled run leaves no part files.
pub fn derive_media(
    ffmpeg: &Path,
    src: &Path,
    kind: &str,
    key: &str,
    dir: &Path,
    limits: &Limits,
    progress: &dyn Fn(f64),
) -> Result<DerivedMeta, MediaError> {
    if !src.is_file() {
        return Err(MediaError::Video {
            path: src.display().to_string(),
            reason: "file not found".into(),
        });
    }
    fs::create_dir_all(dir)?;
    let mut meta = DerivedMeta {
        version: DERIVED_VERSION,
        key: key.to_string(),
        kind: kind.to_string(),
        source: file_name(src),
        duration_ms: None,
        width: None,
        height: None,
        rotation: None,
        fps: None,
        has_audio: false,
        hdr: None,
        proxy: None,
        audio: None,
        strip: None,
        wave: None,
        created_ms: now_ms(),
    };
    match kind {
        "video" => derive_video(ffmpeg, src, dir, limits, progress, &mut meta)?,
        "audio" => {
            let probe = FfmpegProbe {
                binary: ffmpeg.to_path_buf(),
            };
            meta.duration_ms = Some(probe.duration_ms(src)?);
            meta.has_audio = true;
            progress(0.2);
            let count = write_wave(ffmpeg, src, dir, limits)?;
            meta.wave = Some(WaveMeta {
                per_second: WAVE_PER_SECOND,
                count,
            });
        }
        _ => {}
    }
    let text = serde_json::to_string_pretty(&meta).map_err(std::io::Error::other)?;
    write_atomic(&dir.join(META_FILE), text.as_bytes())?;
    progress(1.0);
    Ok(meta)
}

fn derive_video(
    ffmpeg: &Path,
    src: &Path,
    dir: &Path,
    limits: &Limits,
    progress: &dyn Fn(f64),
    meta: &mut DerivedMeta,
) -> Result<(), MediaError> {
    let info = probe_video(ffmpeg, src)?;
    meta.duration_ms = Some(info.duration_ms);
    meta.width = Some(info.width);
    meta.height = Some(info.height);
    meta.rotation = Some(info.rotation);
    meta.fps = info.fps;
    meta.has_audio = info.has_audio;
    meta.hdr = Some(info.is_hdr);
    progress(0.05);

    let tone_map = if info.is_hdr {
        tone_mapper(ffmpeg).map(|mapper| ToneMap {
            mapper,
            transfer: info.color_transfer.clone().unwrap_or_default(),
            primaries: info.color_primaries.clone(),
            matrix: info.color_space.clone(),
        })
    } else {
        None
    };
    let job = proxy_job(src, &info, tone_map);
    let (width, height) = job.size();
    let proxy = dir.join(PROXY_FILE);
    if !proxy.is_file() {
        let part = part_path(&proxy);
        run_to(
            ffmpeg,
            proxy_args(&job, &part),
            src,
            &part,
            &proxy,
            "preview proxy",
            limits,
        )?;
    }
    meta.proxy = Some(ProxyMeta {
        width,
        height,
        fps: PROXY_FPS,
        frames: job.frames,
        tone_mapped: job.tone_map.is_some(),
    });
    progress(0.7);

    if info.has_audio {
        ensure_audio(ffmpeg, src, dir, limits)?;
        meta.audio = Some(AudioMeta {
            sample_rate: 48_000,
            channels: 2,
            bitrate: 160_000,
        });
        progress(0.8);
    }

    let geometry = strip_geometry(info.duration_ms, info.width, info.height);
    let strip = dir.join(STRIP_FILE);
    if !strip.is_file() {
        let part = part_path(&strip);
        run_to(
            ffmpeg,
            strip_args(&proxy, &part, &geometry),
            src,
            &part,
            &strip,
            "filmstrip",
            limits,
        )?;
    }
    meta.strip = Some(geometry);
    progress(0.9);

    if info.has_audio {
        let count = write_wave(ffmpeg, src, dir, limits)?;
        meta.wave = Some(WaveMeta {
            per_second: WAVE_PER_SECOND,
            count,
        });
    }
    Ok(())
}

/// Bytes of every file under `root` (0 when it does not exist).
pub fn cache_size(root: &Path) -> u64 {
    fn walk(dir: &Path) -> u64 {
        let Ok(entries) = fs::read_dir(dir) else {
            return 0;
        };
        entries
            .flatten()
            .map(|e| match e.file_type() {
                Ok(t) if t.is_dir() => walk(&e.path()),
                Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()),
                _ => 0,
            })
            .sum()
    }
    walk(root)
}

/// What [`prune_cache`] removed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PruneReport {
    pub removed_entries: usize,
    pub freed_bytes: u64,
}

/// Removes every folder under the cache `root` whose key is not in `keep`, and the part files
/// older than [`STALE_PART`] in the ones kept (leftovers of a killed run). Loose files at the top
/// are removed too.
pub fn prune_cache(root: &Path, keep: &HashSet<String>) -> std::io::Result<PruneReport> {
    let mut report = PruneReport::default();
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(report),
        Err(e) => return Err(e),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
        if is_dir && keep.contains(&name) {
            for inner in fs::read_dir(&path)?.flatten() {
                let inner_name = inner.file_name().to_string_lossy().into_owned();
                let old = inner
                    .metadata()
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .is_some_and(|age| age > STALE_PART);
                if is_part(&inner_name) && old {
                    let bytes = inner.metadata().map_or(0, |m| m.len());
                    if fs::remove_file(inner.path()).is_ok() {
                        report.freed_bytes += bytes;
                    }
                }
            }
            continue;
        }
        let bytes = if is_dir {
            cache_size(&path)
        } else {
            entry.metadata().map_or(0, |m| m.len())
        };
        let removed = if is_dir {
            fs::remove_dir_all(&path)
        } else {
            fs::remove_file(&path)
        };
        if removed.is_ok() {
            report.removed_entries += 1;
            report.freed_bytes += bytes;
        }
    }
    Ok(report)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::video_probe::ToneMapper;

    fn info(duration_ms: u64, width: u32, height: u32) -> VideoInfo {
        VideoInfo {
            duration_ms,
            width,
            height,
            ..VideoInfo::default()
        }
    }

    #[test]
    fn strip_geometry_follows_the_spec() {
        // 30.3 s portrait phone clip: one tile a second, 31 tiles, 90 px high at 9:16.
        let g = strip_geometry(30_327, 1080, 1920);
        assert_eq!(
            g,
            StripGeometry {
                tiles: 31,
                tile_width: 51,
                tile_height: 90,
                interval_ms: 1000
            }
        );
        // Exactly 5 s: tiles at 0..4 s.
        assert_eq!(strip_geometry(5_000, 1920, 1080).tiles, 5);
        assert_eq!(strip_geometry(5_000, 1920, 1080).tile_width, 160);
        // Long: duration/120 apart, never more than 120.
        let long = strip_geometry(600_000, 1920, 1080);
        assert_eq!((long.interval_ms, long.tiles), (5000, 120));
        let odd = strip_geometry(600_001, 1920, 1080);
        assert_eq!((odd.interval_ms, odd.tiles), (5001, 120));
        // Shorter than a second, or unknown size: still one tile.
        let tiny = strip_geometry(200, 0, 0);
        assert_eq!((tiny.tiles, tiny.tile_width), (1, 160));
        assert_eq!(strip_geometry(0, 100, 100).tiles, 1);
        // A very wide picture stays within JPEG's width limit.
        let wide = strip_geometry(120_000, 20_000, 10);
        assert!(wide.tiles * wide.tile_width <= 65_535);
    }

    #[test]
    fn strip_args_sample_on_the_interval_and_tile_in_one_row() {
        let g = strip_geometry(30_327, 1080, 1920);
        let s = strip_args(
            Path::new("/c/proxy.mp4"),
            Path::new("/c/.strip.part.jpg"),
            &g,
        )
        .join(" ");
        assert!(
            s.contains("-i /c/proxy.mp4 -map 0:v:0 -vf fps=1000/1000:round=up,scale=51:90,setsar=1,tile=31x1 -frames:v 1 -update 1"),
            "{s}"
        );
        assert!(s.ends_with("/c/.strip.part.jpg"), "{s}");
    }

    #[test]
    fn proxy_is_the_normalization_at_30_fps_inside_1280() {
        let job = proxy_job(Path::new("/a/IMG.mov"), &info(2_000, 2160, 3840), None);
        assert_eq!(job.frames, 60);
        assert_eq!(job.size(), (720, 1280), "long edge 1280, aspect kept");
        // Small sources are not enlarged.
        assert_eq!(
            proxy_job(Path::new("a"), &info(1, 320, 240), None).size(),
            (320, 240)
        );
        assert_eq!(proxy_frames(1), 1);
        assert_eq!(proxy_frames(30_327), 910);
        let s = proxy_args(&job, Path::new("/c/.proxy.part.mp4")).join(" ");
        assert!(s.contains("-ss 0.000 -t 2.000 -i /a/IMG.mov"), "{s}");
        assert!(
            s.contains("setpts=(PTS-STARTPTS)/1.000000,fps=30,scale=720:1280"),
            "{s}"
        );
        assert!(s.contains("-frames:v 60 -r 30"), "{s}");
        assert!(s.contains("-crf 23 "), "{s}");
        assert!(
            s.contains("-g 15 -keyint_min 15 -sc_threshold 0 -bf 0"),
            "{s}"
        );
        assert!(s.contains("-color_trc bt709"), "{s}");
        assert!(
            s.ends_with("-an -movflags +faststart /c/.proxy.part.mp4"),
            "{s}"
        );
        let hdr = proxy_job(
            Path::new("a"),
            &info(1000, 1920, 1080),
            Some(ToneMap {
                mapper: ToneMapper::Zscale,
                transfer: "arib-std-b67".into(),
                primaries: Some("bt2020".into()),
                matrix: Some("bt2020nc".into()),
            }),
        );
        assert!(hdr.video_filter().contains("zscale=tin=arib-std-b67"));
    }

    #[test]
    fn audio_and_wave_args() {
        let s = audio_args(Path::new("/a/v.mov"), Path::new("/c/.audio.part.m4a")).join(" ");
        assert!(
            s.contains("-i /a/v.mov -map 0:a:0 -vn -sn -dn -ac 2 -ar 48000 -c:a aac -b:a 160k"),
            "{s}"
        );
        assert!(s.ends_with("+faststart /c/.audio.part.m4a"), "{s}");
        let w = wave_decode_args(Path::new("/a/v.mov")).join(" ");
        assert!(
            w.ends_with("-map 0:a:0 -vn -ac 1 -ar 8000 -f s16le -c:a pcm_s16le pipe:1"),
            "{w}"
        );
    }

    #[test]
    fn wave_peaks_of_a_synthesized_tone() {
        // One second of a 440 Hz tone at half scale, then half a second of silence, at 8 kHz.
        let rate = 8000;
        let mut samples: Vec<i16> = (0..rate)
            .map(|i| {
                let t = f64::from(i) / f64::from(rate);
                (16384.0 * (2.0 * std::f64::consts::PI * 440.0 * t).sin()).round() as i16
            })
            .collect();
        samples.extend(std::iter::repeat_n(0, rate as usize / 2));
        let peaks = wave_peaks(&samples, rate, 50);
        assert_eq!(peaks.len(), 75);
        // Each 20 ms window of the tone holds several periods: its peak is about half of 255.
        assert!(
            peaks[..50].iter().all(|&p| (125..=128).contains(&p)),
            "{peaks:?}"
        );
        assert!(peaks[50..].iter().all(|&p| p == 0), "{peaks:?}");
        // Full scale, both signs.
        assert_eq!(wave_peaks(&[i16::MIN, 0], rate, 50), vec![255]);
        assert_eq!(wave_peaks(&[i16::MAX], rate, 50), vec![255]);
        assert!(wave_peaks(&[], rate, 50).is_empty());
        // A partial last window still counts.
        assert_eq!(wave_peaks(&[0; 161], rate, 50).len(), 2);
        let json: serde_json::Value = serde_json::from_str(&wave_json(&[0, 128, 255])).unwrap();
        assert_eq!(json["per_second"], 50);
        assert_eq!(json["peaks"], serde_json::json!([0, 128, 255]));
    }

    fn scratch(name: &str) -> PathBuf {
        // Small files only; target/ is on the repository's disk.
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-scratch")
            .join(format!("media-cache-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Names in `dir`, without the `._*` files macOS writes on exFAT and other foreign disks.
    pub(crate) fn visible(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| !n.starts_with("._"))
            .collect();
        names.sort();
        names
    }

    #[test]
    fn part_names_are_hidden_unique_and_keep_the_extension() {
        let a = part_path(Path::new("/c/k/proxy.mp4"));
        let b = part_path(Path::new("/c/k/proxy.mp4"));
        assert_ne!(a, b);
        let name = a.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with(".proxy.") && name.ends_with(".part.mp4") && is_part(name));
        assert!(!is_part("proxy.mp4"));
    }

    #[test]
    fn meta_marks_a_folder_ready_and_atomic_writes_leave_no_parts() {
        let dir = scratch("meta");
        assert!(read_meta(&dir).is_none());
        let meta = DerivedMeta {
            version: DERIVED_VERSION,
            key: "k".into(),
            kind: "audio".into(),
            source: "a.wav".into(),
            duration_ms: Some(1000),
            width: None,
            height: None,
            rotation: None,
            fps: None,
            has_audio: true,
            hdr: None,
            proxy: None,
            audio: None,
            strip: None,
            wave: Some(WaveMeta {
                per_second: 50,
                count: 50,
            }),
            created_ms: 1,
        };
        write_atomic(
            &dir.join(META_FILE),
            serde_json::to_string(&meta).unwrap().as_bytes(),
        )
        .unwrap();
        assert_eq!(read_meta(&dir), Some(meta.clone()));
        assert_eq!(visible(&dir), [META_FILE]);
        // An older spec is not ready.
        let mut old = meta;
        old.version = 0;
        write_atomic(
            &dir.join(META_FILE),
            serde_json::to_string(&old).unwrap().as_bytes(),
        )
        .unwrap();
        assert!(read_meta(&dir).is_none());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn prune_keeps_referenced_keys_and_reports_what_it_freed() {
        let root = scratch("prune");
        for key in ["keep", "drop1", "drop2"] {
            fs::create_dir_all(root.join(key)).unwrap();
            fs::write(root.join(key).join(PROXY_FILE), vec![0u8; 100]).unwrap();
        }
        fs::write(root.join("keep/.proxy.1-1.part.mp4"), b"fresh part").unwrap();
        fs::write(root.join("stray.txt"), b"xx").unwrap();
        // `._*` files (exFAT) count too: they take space.
        let before = cache_size(&root);
        assert!(before >= 312, "{before}");
        let keep: HashSet<String> = ["keep".to_string()].into();
        let report = prune_cache(&root, &keep).unwrap();
        assert!(report.removed_entries >= 3, "{report:?}");
        assert!(report.freed_bytes >= 202, "{report:?}");
        assert_eq!(visible(&root), ["keep"]);
        assert!(root.join("keep").join(PROXY_FILE).is_file());
        assert!(
            root.join("keep/.proxy.1-1.part.mp4").is_file(),
            "a fresh part may belong to a running job"
        );
        assert!(cache_size(&root) < before);
        assert_eq!(
            prune_cache(&root.join("none"), &keep).unwrap(),
            PruneReport::default()
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn quick_fingerprint_reads_the_ends_and_the_length() {
        let dir = scratch("fingerprint");
        let big = vec![7u8; 3 << 20];
        fs::write(dir.join("a"), &big).unwrap();
        let mut middle = big.clone();
        middle[(3 << 20) / 2] = 8;
        fs::write(dir.join("b"), &middle).unwrap();
        let mut end = big.clone();
        *end.last_mut().unwrap() = 8;
        fs::write(dir.join("c"), &end).unwrap();
        fs::write(dir.join("d"), b"small").unwrap();
        let fp = |n: &str| quick_fingerprint(&dir.join(n)).unwrap();
        assert_eq!(fp("a"), fp("b"), "the middle is not read");
        assert_ne!(fp("a"), fp("c"));
        assert_eq!(fp("d").len(), 32);
        assert!(quick_fingerprint(&dir.join("missing")).is_err());
        let _ = fs::remove_dir_all(dir);
    }
}
