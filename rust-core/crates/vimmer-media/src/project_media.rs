//! The media files of a project folder and its media list (`media.json`) brought in line with
//! them: what the desktop app, `vimmer assets` and the prepare stage of a render share. Also the
//! two edits that rely on ids being stable: renaming a file and replacing its content.

use std::fs;
use std::path::{Component, Path};
use std::time::UNIX_EPOCH;

use vimmer_dsl::media_ref::MediaIndex;

use crate::media_cache::write_atomic;
use crate::media_manifest::{
    read_manifest, reconcile, write_manifest, FileFacts, Manifest, ManifestEntry, ManifestRead, Probed, MANIFEST_FILE,
};

/// Top-level names of a project folder that are not media: renders, generation sources, the
/// thumbnail, the timeline's saved versions (`history/`), what the storyboard works with (`drama/`) and
/// the project's own files.
pub const NOT_MEDIA: [&str; 8] = ["drama", "renders", "source", "history", "thumb.jpg", "project.json", "timeline.json", MANIFEST_FILE];

/// Hidden copy of a `media.json` that could not be read, kept before it is rebuilt.
pub const UNREADABLE_MANIFEST: &str = ".media.json.unreadable";

/// The kind of a file by its extension; `None` for anything a timeline cannot use.
pub fn kind_of(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" => "image",
        "svg" => "icon",
        "mp4" | "mov" | "m4v" | "webm" => "video",
        "wav" | "mp3" | "m4a" | "aac" | "aif" | "aiff" => "audio",
        "ttf" | "otf" | "woff" | "woff2" => "font",
        _ => return None,
    })
}

/// Media files of the project, relative to its folder (`/`-separated), sorted: everything under
/// it except [`NOT_MEDIA`] and hidden files.
pub fn media_files(dir: &Path) -> Vec<String> {
    fn walk(dir: &Path, rel: &Path, out: &mut Vec<String>) {
        let Ok(entries) = fs::read_dir(dir.join(rel)) else { return };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(text) = name.to_str() else { continue };
            if text.starts_with('.') {
                continue;
            }
            if rel.as_os_str().is_empty() && NOT_MEDIA.contains(&text) {
                continue;
            }
            let child = rel.join(&name);
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => walk(dir, &child, out),
                Ok(kind) if kind.is_file() && kind_of(&child).is_some() => out.push(child.display().to_string()),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, Path::new(""), &mut out);
    out.sort();
    out
}

/// Change time of a file in ms since the epoch (0 when unknown).
pub fn modified_ms(path: &Path) -> u64 {
    fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// What [`reconcile`] needs to know about each media file of the project.
pub fn file_facts(dir: &Path) -> Vec<FileFacts> {
    media_files(dir)
        .into_iter()
        .filter_map(|rel| {
            let file = dir.join(&rel);
            let kind = kind_of(&file)?;
            let bytes = fs::metadata(&file).ok()?.len();
            Some(FileFacts {
                kind: kind.to_string(),
                bytes,
                modified_ms: modified_ms(&file),
                path: rel,
            })
        })
        .collect()
}

/// What a file is, for the media list: size of an image, length, size and more of a video, length
/// of an audio file (each read with ffmpeg / the image header; nothing for an unreadable file).
pub fn probe_facts(ffmpeg: &Path, file: &Path, kind: &str) -> Probed {
    match kind {
        "image" => match image::image_dimensions(file) {
            Ok((w, h)) => Probed {
                width: Some(w),
                height: Some(h),
                ..Probed::default()
            },
            Err(_) => Probed::default(),
        },
        "video" => match crate::probe_video(ffmpeg, file) {
            Ok(info) => Probed {
                duration_ms: Some(info.duration_ms),
                width: Some(info.width),
                height: Some(info.height),
                rotation: Some(info.rotation),
                fps: info.fps,
                has_audio: Some(info.has_audio),
                hdr: Some(info.is_hdr),
            },
            Err(_) => Probed::default(),
        },
        "audio" => {
            use crate::AudioProbe;
            let probe = crate::FfmpegProbe {
                binary: ffmpeg.to_path_buf(),
            };
            match probe.duration_ms(file) {
                Ok(ms) => Probed {
                    duration_ms: Some(ms),
                    has_audio: Some(true),
                    ..Probed::default()
                },
                Err(_) => Probed::default(),
            }
        }
        _ => Probed::default(),
    }
}

/// The project's media list brought in line with its files. With `write`, a list that changed is
/// saved (and one that cannot be read is first kept aside as [`UNREADABLE_MANIFEST`]); without
/// it nothing on disk changes. Returns the list and whether it changed.
pub fn refresh_manifest(
    dir: &Path,
    key_of: &mut dyn FnMut(&Path) -> Option<String>,
    probe: &mut dyn FnMut(&Path, &str) -> Probed,
    now_ms: u64,
    write: bool,
) -> Result<(Manifest, bool), String> {
    let (mut manifest, mut changed) = match read_manifest(dir) {
        ManifestRead::Read(m) => (m, false),
        ManifestRead::Absent => (Manifest::default(), true),
        ManifestRead::Unreadable(text) => {
            if write {
                let _ = fs::write(dir.join(UNREADABLE_MANIFEST), text);
            }
            (Manifest::default(), true)
        }
    };
    changed |= reconcile(
        &mut manifest,
        &file_facts(dir),
        &mut |f| key_of(&dir.join(&f.path)),
        &mut |f| probe(&dir.join(&f.path), &f.kind),
        now_ms,
    );
    if changed && write {
        write_manifest(dir, &manifest)
            .map_err(|e| format!("Could not write the media list of {}: {e}", dir.display()))?;
    }
    Ok((manifest, changed))
}

impl Manifest {
    /// What references need of the list. With `dir`, an entry whose file is not there counts
    /// as missing even when the list does not say so yet.
    pub fn index(&self, dir: Option<&Path>) -> MediaIndex {
        let gone: Vec<bool> = self
            .assets
            .iter()
            .map(|e| e.missing || dir.is_some_and(|d| !d.join(&e.path).is_file()))
            .collect();
        MediaIndex::new(
            self.assets
                .iter()
                .zip(gone)
                .map(|(e, missing)| (e.id.as_str(), e.path.as_str(), missing)),
        )
    }

    pub fn entry(&self, id: &str) -> Option<&ManifestEntry> {
        self.assets.iter().find(|e| e.id == id)
    }
}

/// "an image", "a video", ... for messages.
fn a_kind(kind: &str) -> &'static str {
    match kind {
        "image" => "an image",
        "icon" => "an SVG icon",
        "video" => "a video",
        "audio" => "an audio file",
        "font" => "a font",
        _ => "a media file",
    }
}

/// Why `name` cannot be a file name inside a project folder.
fn name_problem(name: &str) -> Option<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Some("The name is empty.".into());
    }
    if trimmed != name {
        return Some("The name has leading or trailing spaces.".into());
    }
    if name.starts_with('.') || name.contains(['/', '\\', ':', '%']) || name.chars().any(char::is_control) {
        return Some(format!("“{name}” cannot be a file name (no leading dot, `/`, `\\`, `:` or `%`)."));
    }
    None
}

/// True when `rel` is a plain relative path inside the project folder.
fn inside(rel: &str) -> bool {
    !rel.is_empty() && Path::new(rel).components().all(|c| matches!(c, Component::Normal(_)))
}

/// Renames the file of `id` to `new_name` in the same folder and records the new path under
/// the same id, so every reference by id keeps working with no change to the timeline. The
/// file kind cannot change (`photo.png` can become `face.jpg`, not `face.mp4`). The file is
/// moved first and the list written after (atomically); when the list cannot be written the
/// file is moved back. Returns the updated entry.
pub fn rename_media(dir: &Path, id: &str, new_name: &str) -> Result<ManifestEntry, String> {
    if let Some(problem) = name_problem(new_name) {
        return Err(problem);
    }
    let mut manifest = match read_manifest(dir) {
        ManifestRead::Read(m) => m,
        _ => return Err(format!("The project has no readable media list ({MANIFEST_FILE}).")),
    };
    let Some(i) = manifest.assets.iter().position(|e| e.id == id) else {
        return Err(format!("No file with id {id} in the project."));
    };
    let entry = manifest.assets[i].clone();
    let from = dir.join(&entry.path);
    if entry.missing || !from.is_file() {
        return Err(format!("{} is missing from the project.", entry.path));
    }
    let new_rel = match entry.path.rsplit_once('/') {
        Some((folder, _)) => format!("{folder}/{new_name}"),
        None => new_name.to_string(),
    };
    if new_rel == entry.path {
        return Ok(entry);
    }
    if kind_of(Path::new(new_name)) != Some(entry.kind.as_str()) {
        return Err(format!("“{new_name}” is not a name for {}; keep its kind of extension.", a_kind(&entry.kind)));
    }
    let to = dir.join(&new_rel);
    // A different file of that name (a case-only rename on a case-insensitive disk is the same file).
    let same_file = to.exists() && entry.path.eq_ignore_ascii_case(&new_rel);
    if to.exists() && !same_file {
        return Err(format!("{new_rel} already exists in the project."));
    }
    if manifest.assets.iter().any(|e| e.path == new_rel && e.id != id) {
        return Err(format!("{new_rel} is already in the project's media list."));
    }
    fs::rename(&from, &to).map_err(|e| format!("Could not rename {}: {e}", entry.path))?;
    let updated = {
        let e = &mut manifest.assets[i];
        e.path = new_rel.clone();
        e.modified_ms = modified_ms(&to);
        e.clone()
    };
    if let Err(e) = write_manifest(dir, &manifest) {
        let _ = fs::rename(&to, &from);
        return Err(format!("Could not write the media list: {e}"));
    }
    Ok(updated)
}

/// What [`replace_media`] did.
#[derive(Debug, Clone, PartialEq)]
pub struct Replaced {
    pub entry: ManifestEntry,
    /// The previous file, when the new content has another extension and so another path: the
    /// caller moves it to the Trash (it is no longer in the media list).
    pub old_file: Option<String>,
}

/// Puts the content of `source` (a file anywhere) under the id `id`: the project's file is
/// replaced (written next to it, then renamed over it); a different extension of the same kind
/// gives the file that extension (`clip.mov` → `clip.mp4`). The entry keeps its id and gets the
/// new key, size and probe, so every scene that uses it follows on the next resolve and the
/// derived files are made for the new key.
pub fn replace_media(
    dir: &Path,
    id: &str,
    source: &Path,
    key_of: &mut dyn FnMut(&Path) -> Option<String>,
    probe: &mut dyn FnMut(&Path, &str) -> Probed,
) -> Result<Replaced, String> {
    let mut manifest = match read_manifest(dir) {
        ManifestRead::Read(m) => m,
        _ => return Err(format!("The project has no readable media list ({MANIFEST_FILE}).")),
    };
    let Some(i) = manifest.assets.iter().position(|e| e.id == id) else {
        return Err(format!("No file with id {id} in the project."));
    };
    let entry = manifest.assets[i].clone();
    if !inside(&entry.path) {
        return Err(format!("{} is not inside the project.", entry.path));
    }
    let new_kind = kind_of(source).unwrap_or("unknown");
    if new_kind != entry.kind {
        let what = a_kind(&entry.kind);
        let mut what_cap = what.to_string();
        what_cap[..1].make_ascii_uppercase();
        return Err(format!("{what_cap} can only be replaced by {what} ({} is not one).", source.display()));
    }
    if !source.is_file() {
        return Err(format!("{} is not a file.", source.display()));
    }
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_string();
    let old_ext = Path::new(&entry.path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_string();
    let new_rel = if ext.eq_ignore_ascii_case(&old_ext) {
        entry.path.clone()
    } else {
        let stem = entry.path.rsplit_once('.').map(|(s, _)| s).unwrap_or(&entry.path);
        let mut candidate = format!("{stem}.{ext}");
        let mut n = 2;
        while dir.join(&candidate).exists() || manifest.assets.iter().any(|e| e.path == candidate && e.id != id) {
            candidate = format!("{stem}-{n}.{ext}");
            n += 1;
        }
        candidate
    };
    let target = dir.join(&new_rel);
    if fs::canonicalize(source).ok() == fs::canonicalize(&target).ok() {
        return Err("That is the file itself; pick another file.".into());
    }
    let bytes = fs::read(source).map_err(|e| format!("Could not read {}: {e}", source.display()))?;
    write_atomic(&target, &bytes).map_err(|e| format!("Could not write {new_rel}: {e}"))?;
    let key = key_of(&target).ok_or_else(|| format!("Could not read {new_rel} back."))?;
    let probed = probe(&target, new_kind);
    let updated = {
        let e = &mut manifest.assets[i];
        e.path = new_rel.clone();
        e.key = key;
        e.bytes = bytes.len() as u64;
        e.modified_ms = modified_ms(&target);
        e.missing = false;
        e.set_probe(probed);
        e.clone()
    };
    write_manifest(dir, &manifest).map_err(|e| format!("Could not write the media list: {e}"))?;
    let old_file = (new_rel != entry.path && dir.join(&entry.path).is_file()).then(|| entry.path.clone());
    Ok(Replaced { entry: updated, old_file })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quick_fingerprint;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("vimmer-project-media-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("assets")).unwrap();
        dir
    }

    fn key(p: &Path) -> Option<String> {
        quick_fingerprint(p).ok()
    }

    fn no_probe(_: &Path, _: &str) -> Probed {
        Probed::default()
    }

    fn refresh(dir: &Path) -> Manifest {
        refresh_manifest(dir, &mut key, &mut no_probe, 1, true).unwrap().0
    }

    #[test]
    fn the_project_folder_is_scanned_without_its_own_files() {
        let dir = scratch("scan");
        for f in ["assets/a.png", "assets/sub/b.mp4", "renders/r.mp4", "thumb.jpg", "assets/.hidden.png", "assets/notes.txt"] {
            fs::create_dir_all(dir.join(f).parent().unwrap()).unwrap();
            fs::write(dir.join(f), f).unwrap();
        }
        fs::write(dir.join("timeline.json"), "{}").unwrap();
        assert_eq!(media_files(&dir), ["assets/a.png", "assets/sub/b.mp4"]);
        let m = refresh(&dir);
        assert!(dir.join(MANIFEST_FILE).is_file());
        assert_eq!(m.assets.len(), 2);
        let index = m.index(Some(&dir));
        let id = m.assets[0].id.clone();
        assert_eq!(index.id_of("assets/a.png"), Some(id.as_str()));
        fs::remove_file(dir.join("assets/a.png")).unwrap();
        assert!(m.index(Some(&dir)).get(&id).unwrap().missing, "a file gone counts as missing");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn renaming_keeps_the_id_and_moves_the_file_and_the_entry_together() {
        let dir = scratch("rename");
        fs::write(dir.join("assets/a.png"), b"pic").unwrap();
        fs::write(dir.join("assets/taken.png"), b"other").unwrap();
        let m = refresh(&dir);
        let id = m.assets.iter().find(|e| e.path == "assets/a.png").unwrap().id.clone();
        let renamed = rename_media(&dir, &id, "face.png").unwrap();
        assert_eq!((renamed.id.as_str(), renamed.path.as_str()), (id.as_str(), "assets/face.png"));
        assert!(dir.join("assets/face.png").is_file() && !dir.join("assets/a.png").exists());
        let ManifestRead::Read(on_disk) = read_manifest(&dir) else { panic!() };
        assert_eq!(on_disk.entry(&id).unwrap().path, "assets/face.png");
        // Reading the list again changes nothing: the id stays with the file.
        assert_eq!(refresh(&dir).entry(&id).unwrap().path, "assets/face.png");

        assert_eq!(rename_media(&dir, &id, "taken.png").unwrap_err(), "assets/taken.png already exists in the project.");
        assert!(rename_media(&dir, &id, "face.mp4").unwrap_err().contains("is not a name for an image"));
        assert!(rename_media(&dir, &id, "../x.png").is_err());
        assert!(rename_media(&dir, "m_nope", "x.png").unwrap_err().contains("No file with id m_nope"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn replacing_keeps_the_id_with_new_content_and_key() {
        let dir = scratch("replace");
        let outside = dir.join("new.png");
        fs::write(dir.join("assets/a.png"), b"old picture").unwrap();
        fs::write(&outside, b"a brand new picture").unwrap();
        let m = refresh(&dir);
        let before = m.assets[0].clone();
        let r = replace_media(&dir, &before.id, &outside, &mut key, &mut no_probe).unwrap();
        assert_eq!((r.entry.id.as_str(), r.entry.path.as_str()), (before.id.as_str(), "assets/a.png"));
        assert_ne!(r.entry.key, before.key);
        assert_eq!(r.old_file, None);
        assert_eq!(fs::read(dir.join("assets/a.png")).unwrap(), b"a brand new picture");
        assert_eq!(refresh(&dir).entry(&before.id).unwrap().key, r.entry.key, "the list agrees on reading");

        // Another extension of the same kind: the file takes it; the old one is left for the Trash.
        let jpg = dir.join("new.jpg");
        fs::write(&jpg, b"jpeg bytes").unwrap();
        let r = replace_media(&dir, &before.id, &jpg, &mut key, &mut no_probe).unwrap();
        assert_eq!(r.entry.path, "assets/a.jpg");
        assert_eq!(r.old_file.as_deref(), Some("assets/a.png"));
        // Another kind is refused.
        let mp4 = dir.join("clip.mp4");
        fs::write(&mp4, b"v").unwrap();
        assert!(replace_media(&dir, &before.id, &mp4, &mut key, &mut no_probe)
            .unwrap_err()
            .starts_with("An image can only be replaced by an image ("));
        let _ = fs::remove_dir_all(dir);
    }
}
