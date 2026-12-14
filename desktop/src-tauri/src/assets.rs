//! Media files used by the timeline. They are copied into the Remotion public folder, where the
//! renderer can read them, and the timeline stores the public-relative path.

use std::fs;
use std::path::{Path, PathBuf};

use tauri::Manager;

use crate::project_assets::{import_converted, same_content};

/// The Remotion public folder: where timeline assets live.
pub fn public_dir() -> PathBuf {
    if let Some(renderer) = crate::runtime::renderer() {
        return renderer.join("public");
    }
    let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../remotion-renderer/public");
    here.canonicalize().unwrap_or(here)
}

/// Absolute path of the public folder, so the webview can build asset URLs.
#[tauri::command]
pub fn asset_root() -> Result<String, String> {
    Ok(public_dir().display().to_string())
}

/// Copies `source` into `public/assets/` and returns its public-relative path (`assets/<name>`).
/// If that name is taken by a different file, a numeric suffix is added. Identical files are reused.
/// A video in another container (`.mkv`, `.avi`, ...) is converted to `.mp4`. Runs off the main
/// thread (a conversion can take a while); `cancel_import` stops a conversion.
#[tauri::command]
pub async fn import_asset(source: String) -> Result<String, String> {
    crate::studio::blocking(move || {
        let ffmpeg = crate::prefs::ffmpeg();
        import_into(&public_dir(), Path::new(&source), &ffmpeg)
    })
    .await
}

/// The copy logic, for a given public folder. Files are copied and compared as streams, never
/// read into memory whole.
pub fn import_into(public: &Path, src: &Path, ffmpeg: &Path) -> Result<String, String> {
    let source = src.display().to_string();
    let name = src
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| format!("Not a file name: {source}"))?
        .to_string();
    let dir = public.join("assets");
    fs::create_dir_all(&dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    let bytes = fs::metadata(src)
        .map_err(|e| format!("Could not read {source}: {e}"))?
        .len();
    if vimmer_media::needs_mp4_conversion(src) {
        let (file, _) = import_converted(ffmpeg, &dir, src)?;
        return Ok(format!("assets/{file}"));
    }

    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) => (s.to_string(), format!(".{e}")),
        None => (name.clone(), String::new()),
    };
    let mut candidate = name.clone();
    let mut n = 2;
    loop {
        let target = dir.join(&candidate);
        match fs::metadata(&target) {
            Err(_) => {
                fs::copy(src, &target)
                    .map_err(|e| format!("Could not copy to {}: {e}", target.display()))?;
                return Ok(format!("assets/{candidate}"));
            }
            Ok(existing) if existing.len() == bytes && same_content(&target, src) => {
                return Ok(format!("assets/{candidate}"))
            }
            Ok(_) => {
                candidate = format!("{stem}-{n}{ext}");
                n += 1;
            }
        }
    }
}

/// The sound track of the video `file` (an absolute path) as an `.m4a` the preview can decode, or
/// `None` when the video has no sound. The system WebView cannot decode the audio inside a video
/// file such as an iPhone `.MOV` (`decodeAudioData` fails), so it is the media cache's
/// `audio.m4a` (`public/generated/media/<key>/audio.m4a`, see `media.rs`): the import-time
/// processing usually has made it already; if not, it is extracted here and now. Returns the
/// absolute path of the audio file.
#[tauri::command]
pub async fn clip_audio(file: String) -> Result<Option<String>, String> {
    crate::studio::blocking(move || {
        let ffmpeg = crate::prefs::ffmpeg();
        extract_clip_audio(&crate::media::cache_root(&public_dir()), Path::new(&file), &ffmpeg)
            .map(|p| p.map(|p| p.display().to_string()))
    })
    .await
}

/// The extraction behind [`clip_audio`], into the media cache `root` (`<root>/<key>/audio.m4a`).
pub fn extract_clip_audio(root: &Path, src: &Path, ffmpeg: &Path) -> Result<Option<PathBuf>, String> {
    let name = src.file_name().and_then(|n| n.to_str()).unwrap_or("the video").to_string();
    let key = vimmer_media::quick_fingerprint(src).map_err(|e| format!("Could not read {name}: {e}"))?;
    let dir = vimmer_media::cache_dir(root, &key);
    let target = dir.join(vimmer_media::AUDIO_FILE);
    if target.is_file() {
        return Ok(Some(target));
    }
    if vimmer_media::read_meta(&dir).is_some_and(|m| !m.has_audio) {
        return Ok(None);
    }
    let info = vimmer_media::probe_video(ffmpeg, src).map_err(|e| format!("{name}: {e}"))?;
    if !info.has_audio {
        return Ok(None);
    }
    vimmer_media::ensure_audio(ffmpeg, src, &dir, &vimmer_media::Limits::none())
        .map(Some)
        .map_err(|e| match e {
            vimmer_media::MediaError::Video { reason, .. } => format!("The sound of {name} could not be read: {reason}"),
            other => format!("The sound of {name} could not be read: {other}"),
        })
}

/// Lets the webview load files from the public folder through Tauri's asset protocol.
pub fn allow_public_dir(app: &tauri::App) {
    let _ = app.asset_protocol_scope().allow_directory(public_dir(), true);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vimmer-import-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn clip_sound_is_extracted_once_and_a_silent_clip_has_none() {
        let ffmpeg = crate::render::find_in_path("ffmpeg", &crate::render::user_path());
        let run = |args: &[&str]| std::process::Command::new(&ffmpeg).args(["-hide_banner", "-loglevel", "error", "-y"]).args(args).output();
        if !run(&["-version"]).is_ok_and(|o| o.status.success()) {
            eprintln!("ffmpeg not found: skipping");
            return;
        }
        let root = scratch("clip-audio");
        let (loud, silent, out) = (root.join("Loud Clip.MOV"), root.join("silent.mp4"), root.join("out"));
        run(&["-f", "lavfi", "-i", "testsrc2=s=160x120:r=30:d=1", "-f", "lavfi", "-i", "sine=f=440:d=1", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest", loud.to_str().unwrap()]).unwrap();
        run(&["-f", "lavfi", "-i", "testsrc2=s=160x120:r=30:d=1", "-c:v", "libx264", "-pix_fmt", "yuv420p", silent.to_str().unwrap()]).unwrap();

        let first = extract_clip_audio(&out, &loud, &ffmpeg).unwrap().expect("a sound file");
        assert_eq!(first.extension().and_then(|e| e.to_str()), Some("m4a"));
        let probe = vimmer_media::FfmpegProbe { binary: ffmpeg.clone() };
        use vimmer_media::AudioProbe;
        let ms = probe.duration_ms(&first).unwrap();
        assert!((900..=1200).contains(&ms), "{ms}");
        let stamp = fs::metadata(&first).unwrap().modified().unwrap();
        assert_eq!(extract_clip_audio(&out, &loud, &ffmpeg).unwrap(), Some(first.clone()));
        assert_eq!(fs::metadata(&first).unwrap().modified().unwrap(), stamp, "not extracted twice");
        assert_eq!(fs::read_dir(&out).unwrap().count(), 1, "one cache folder");
        assert_eq!(fs::read_dir(first.parent().unwrap()).unwrap().count(), 1, "no .part file left");
        assert_eq!(first.file_name().and_then(|n| n.to_str()), Some("audio.m4a"));
        assert_eq!(extract_clip_audio(&out, &silent, &ffmpeg).unwrap(), None);
        assert!(extract_clip_audio(&out, &root.join("missing.mp4"), &ffmpeg).is_err());
    }

    #[test]
    fn copies_into_assets_and_reuses_identical_files() {
        let root = scratch("reuse");
        let public = root.join("public");
        let src = root.join("pic.png");
        fs::write(&src, b"same").unwrap();
        assert_eq!(import_into(&public, &src, Path::new("ffmpeg")).unwrap(), "assets/pic.png");
        assert_eq!(fs::read(public.join("assets/pic.png")).unwrap(), b"same");
        // Same name, same bytes: no new copy.
        assert_eq!(import_into(&public, &src, Path::new("ffmpeg")).unwrap(), "assets/pic.png");
        assert!(!public.join("assets/pic-2.png").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn suffixes_a_different_file_with_the_same_name() {
        let root = scratch("clash");
        let public = root.join("public");
        let first = root.join("a").join("pic.png");
        let second = root.join("b").join("pic.png");
        fs::create_dir_all(first.parent().unwrap()).unwrap();
        fs::create_dir_all(second.parent().unwrap()).unwrap();
        fs::write(&first, b"one").unwrap();
        fs::write(&second, b"two").unwrap();
        assert_eq!(import_into(&public, &first, Path::new("ffmpeg")).unwrap(), "assets/pic.png");
        assert_eq!(import_into(&public, &second, Path::new("ffmpeg")).unwrap(), "assets/pic-2.png");
        assert_eq!(fs::read(public.join("assets/pic-2.png")).unwrap(), b"two");
        let _ = fs::remove_dir_all(root);
    }
}
