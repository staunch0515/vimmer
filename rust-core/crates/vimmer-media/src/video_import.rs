//! Importing a video in a container the timeline and the preview do not take (`.mkv`, `.avi`,
//! camcorder `.mts`, ...): it is converted once to an H.264 + AAC `.mp4` that both play.
//!
//! The copy keeps the picture's size and frame timing (normalization makes it constant later),
//! turns it upright, deinterlaces interlaced frames (camcorder footage), and tone-maps HDR to
//! BT.709 SDR when ffmpeg can, so the preview shows the colours the render will.

use std::path::Path;
use std::process::Command;

use crate::process::{run_limited, Limits};
use crate::video_norm::ToneMap;
use crate::video_probe::{probe_video, tone_mapper};
use crate::MediaError;

/// Video extensions (lower case) that are converted to `.mp4` on import.
pub const CONVERTED_VIDEO_EXTENSIONS: &[&str] = &[
    "mkv", "avi", "mts", "m2ts", "flv", "wmv", "mpg", "mpeg", "3gp",
];

/// True when `path` has an extension that is converted to `.mp4` on import.
pub fn needs_mp4_conversion(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| CONVERTED_VIDEO_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// The ffmpeg arguments that convert `src` to `dst` (an `.mp4`). `tone_map` is set for an HDR
/// source when ffmpeg can tone-map; `has_audio` maps the first audio stream.
pub fn mp4_import_args(
    src: &Path,
    dst: &Path,
    tone_map: Option<&ToneMap>,
    has_audio: bool,
) -> Vec<String> {
    // Deinterlace only the frames flagged interlaced; even sizes for yuv420p.
    let mut filter = String::from("bwdif=mode=send_frame:deint=interlaced");
    filter.push_str(",scale=trunc(iw/2)*2:trunc(ih/2)*2");
    if let Some(t) = tone_map {
        filter.push(',');
        filter.push_str(&t.filter());
        filter
            .push_str(",setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709:range=tv");
    }
    filter.push_str(",format=yuv420p");
    let mut args: Vec<String> = ["-y", "-hide_banner", "-nostdin", "-loglevel", "error", "-i"]
        .map(String::from)
        .to_vec();
    args.push(src.display().to_string());
    args.extend(["-map", "0:v:0"].map(String::from));
    if has_audio {
        args.extend(["-map", "0:a:0"].map(String::from));
    }
    args.extend(
        [
            "-vf", &filter, "-c:v", "libx264", "-preset", "veryfast", "-crf", "18", "-pix_fmt",
            "yuv420p",
        ]
        .map(String::from),
    );
    if has_audio {
        args.extend(["-c:a", "aac", "-b:a", "192k", "-ac", "2"].map(String::from));
    } else {
        args.push("-an".into());
    }
    args.extend(["-sn", "-dn", "-movflags", "+faststart"].map(String::from));
    args.push(dst.display().to_string());
    args
}

/// Converts `src` to the `.mp4` `dst` (see the module docs). The file is written next to `dst`
/// under a hidden name and renamed when complete, so a stopped conversion leaves nothing behind.
/// A file ffmpeg cannot read is a [`MediaError::Video`] naming it.
pub fn convert_to_mp4(
    ffmpeg: &Path,
    src: &Path,
    dst: &Path,
    limits: &Limits,
) -> Result<(), MediaError> {
    let info = probe_video(ffmpeg, src)?;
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
    let name = dst
        .file_name()
        .map_or_else(|| "import.mp4".into(), |n| n.to_string_lossy().into_owned());
    let part = dst.with_file_name(format!(".{name}.part.mp4"));
    let mut cmd = Command::new(ffmpeg);
    cmd.args(mp4_import_args(
        src,
        &part,
        tone_map.as_ref(),
        info.has_audio,
    ));
    let result = run_limited(cmd, limits);
    let output = match result {
        Ok(output) => output,
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
    };
    if !output.status.success() {
        let _ = std::fs::remove_file(&part);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let last = stderr
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("")
            .trim();
        return Err(MediaError::Video {
            path: src.display().to_string(),
            reason: format!("ffmpeg could not convert it to mp4 ({last})"),
        });
    }
    std::fs::rename(&part, dst)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video_probe::ToneMapper;

    #[test]
    fn converted_extensions_ignore_case_and_leave_mp4_alone() {
        for name in [
            "a.mkv", "b.AVI", "c.MTS", "d.m2ts", "e.flv", "f.wmv", "g.mpg", "h.mpeg", "i.3gp",
        ] {
            assert!(needs_mp4_conversion(Path::new(name)), "{name}");
        }
        for name in ["a.mp4", "b.mov", "c.webm", "d.m4v", "e.png", "noext"] {
            assert!(!needs_mp4_conversion(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn import_args_map_audio_and_tone_map_hdr() {
        let s =
            mp4_import_args(Path::new("/in/a.mkv"), Path::new("/p/a.mp4"), None, true).join(" ");
        assert!(
            s.contains("-i /in/a.mkv -map 0:v:0 -map 0:a:0 -vf bwdif"),
            "{s}"
        );
        assert!(s.contains("-c:v libx264") && s.contains("-c:a aac"), "{s}");
        assert!(s.ends_with("-movflags +faststart /p/a.mp4"), "{s}");
        let tone = ToneMap {
            mapper: ToneMapper::Zscale,
            transfer: "smpte2084".into(),
            primaries: Some("bt2020".into()),
            matrix: Some("bt2020nc".into()),
        };
        let s =
            mp4_import_args(Path::new("a.mkv"), Path::new("a.mp4"), Some(&tone), false).join(" ");
        assert!(
            s.contains("zscale=tin=smpte2084") && s.contains("color_trc=bt709"),
            "{s}"
        );
        assert!(s.contains(" -an ") && !s.contains("0:a:0"), "{s}");
    }
}
