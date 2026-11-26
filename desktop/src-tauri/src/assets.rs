//! Media files used by the timeline. They are copied into the Remotion public folder, where the
//! renderer can read them, and the timeline stores the public-relative path.

use std::fs;
use std::path::{Path, PathBuf};

use tauri::Manager;

use crate::project_assets::{import_converted, same_content};

/// The Remotion public folder: where timeline assets live.
pub fn public_dir() -> PathBuf {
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
        let ffmpeg = crate::render::find_in_path("ffmpeg", &crate::render::user_path());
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

/// Where the sound of video clips goes for the editor's preview, under the public folder.
pub const PREVIEW_AUDIO_DIR: &str = "generated/preview-audio";

/// The sound track of the video `file` (an absolute path) as an `.m4a` the preview can decode, or
/// `None` when the video has no sound. The system WebView cannot decode the audio inside a video
/// file such as an iPhone `.MOV` (`decodeAudioData` fails), so ffmpeg extracts it once into
/// `public/generated/preview-audio/<key>.m4a`; the key follows the file's content, so the same
/// file is extracted once. Returns the absolute path of the audio file.
#[tauri::command]
pub async fn clip_audio(file: String) -> Result<Option<String>, String> {
    crate::studio::blocking(move || {
        let ffmpeg = crate::render::find_in_path("ffmpeg", &crate::render::user_path());
        extract_clip_audio(&public_dir().join(PREVIEW_AUDIO_DIR), Path::new(&file), &ffmpeg)
            .map(|p| p.map(|p| p.display().to_string()))
    })
    .await
}

/// The extraction behind [`clip_audio`], into `dir`.
pub fn extract_clip_audio(dir: &Path, src: &Path, ffmpeg: &Path) -> Result<Option<PathBuf>, String> {
    let name = src.file_name().and_then(|n| n.to_str()).unwrap_or("the video").to_string();
    let info = vimmer_media::probe_video(ffmpeg, src).map_err(|e| format!("{name}: {e}"))?;
    if !info.has_audio {
        return Ok(None);
    }
    let key = crate::project_assets::quick_fingerprint(src).map_err(|e| format!("Could not read {name}: {e}"))?;
    let target = dir.join(format!("{key}.m4a"));
    if target.is_file() {
        return Ok(Some(target));
    }
    fs::create_dir_all(dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    let part = dir.join(format!("{key}.{}.part.m4a", std::process::id()));
    let out = std::process::Command::new(ffmpeg)
        .args(["-y", "-hide_banner", "-nostdin", "-loglevel", "error", "-i"])
        .arg(src)
        .args(["-vn", "-map", "0:a:0", "-ac", "2", "-ar", "48000", "-c:a", "aac", "-b:a", "160k"])
        .arg(&part)
        .output()
        .map_err(|e| format!("Could not run ffmpeg: {e}"))?;
    if !out.status.success() {
        let _ = fs::remove_file(&part);
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(format!("The sound of {name} could not be read: {}", why.lines().last().unwrap_or("").trim()));
    }
    fs::rename(&part, &target).map_err(|e| format!("Could not write {}: {e}", target.display()))?;
    Ok(Some(target))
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
        assert_eq!(fs::read_dir(&out).unwrap().count(), 1, "no .part file left");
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
