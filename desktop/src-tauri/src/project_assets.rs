//! The media files of a project: what is there, what uses it, importing and removing.
//!
//! Imported files are copied into `<project>/assets/`; the timeline names them by their
//! project-relative path (`assets/pic.png`). A file that is already in the project (same bytes,
//! any name) is not copied again. Videos in containers the timeline and the preview do not take
//! (`.mkv`, `.avi`, `.mts`, ...) are converted to an `.mp4` instead (H.264 + AAC), once per
//! source: `assets/.converted.json` remembers which source became which file. Removing means
//! moving to the Trash, and only files the timeline does not use can be removed.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use serde::Serialize;
use serde_json::Value;
use tauri::AppHandle;
use vimmer_media::{needs_mp4_conversion, AudioProbe, Limits, MediaError};

use crate::paths::for_each_asset;
use vimmer_dsl::media_ref::MediaIndex;
use crate::renders::modified_ms;
use crate::studio::{blocking, studio, Studio, ASSETS_DIR};
#[cfg(test)]
use crate::studio::{PROJECT_FILE, THUMB_FILE, TIMELINE_FILE};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetInfo {
    /// Project-relative path (the file's current place).
    pub path: String,
    /// Its id in the project's media list: the timeline names the file `asset:<id>`. `None` when
    /// the list could not be read or written.
    pub id: Option<String>,
    pub name: String,
    /// `image`, `icon` (SVG), `video`, `audio` or `font`.
    pub kind: &'static str,
    pub bytes: u64,
    pub modified_ms: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<u64>,
    /// A video: whether it has a sound track. `None` for other kinds and unreadable files.
    pub has_audio: Option<bool>,
    /// Scene ids (and `Music`, `Brand`) that use the file in the timeline given.
    pub used_by: Vec<String>,
    /// Absolute path, for the preview.
    pub file: String,
    /// P3: description, transcript and their states (`understanding.rs`); absent without an id.
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub insight: Option<crate::understanding::AssetInsight>,
    /// A stock file: its credit ("Photo by … on Pexels"), from the project's `credits.json`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credit: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedAsset {
    pub source: String,
    /// Project-relative path of the file in the project.
    pub path: String,
    /// Its id in the project's media list (`None` when the list could not be written): new
    /// references to it are `asset:<id>`.
    pub id: Option<String>,
    /// The file was already in the project; nothing was copied.
    pub reused: bool,
}

/// The kind of a file by its extension; `None` for anything a timeline cannot use.
pub use vimmer_media::kind_of;

/// Which scenes (and `Music`, `Brand`, ...) use each file of the timeline, by its current path:
/// a reference by id counts for the file the media list `index` gives it (an id it does not know
/// is listed under the reference itself).
pub fn usage(timeline_json: &str, index: Option<&MediaIndex>) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    if let Ok(mut timeline) = serde_json::from_str::<Value>(timeline_json) {
        for_each_asset(&mut timeline, &mut |reference, user| {
            let path = match vimmer_dsl::media_ref::asset_id(reference) {
                Some(id) => index.and_then(|i| i.get(id)).map(|e| e.path.clone()).unwrap_or_else(|| reference.clone()),
                None => reference.clone(),
            };
            let users = out.entry(path).or_default();
            if !users.iter().any(|u| u == user) {
                users.push(user.to_string());
            }
        });
    }
    out
}

/// Media files of the project, relative to its folder: everything under it except the renders,
/// the generation sources, the thumbnail, the project's own files and hidden files.
pub(crate) use vimmer_media::media_files;

/// Width, height and length of a file, where it has them.
type Probed = (Option<u32>, Option<u32>, Option<u64>, Option<bool>);
/// Keyed by path, size and change time.
type ProbeCache = Mutex<HashMap<(PathBuf, u64, u64), Probed>>;

/// Size in pixels and length of a media file. Probing audio and video starts ffmpeg, so results
/// are remembered for as long as the file does not change.
fn probe(ffmpeg: &Path, file: &Path, kind: &str, bytes: u64, modified: u64) -> Probed {
    static CACHE: OnceLock<ProbeCache> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let key = (file.to_path_buf(), bytes, modified);
    if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return *hit;
    }
    let found: Probed = match kind {
        "image" => match image::image_dimensions(file) {
            Ok((w, h)) => (Some(w), Some(h), None, None),
            Err(_) => (None, None, None, None),
        },
        "video" => match vimmer_media::probe_video(ffmpeg, file) {
            Ok(info) => (Some(info.width), Some(info.height), Some(info.duration_ms), Some(info.has_audio)),
            Err(_) => (None, None, None, None),
        },
        "audio" => {
            let probe = vimmer_media::FfmpegProbe { binary: ffmpeg.to_path_buf() };
            (None, None, probe.duration_ms(file).ok(), None)
        }
        _ => (None, None, None, None),
    };
    cache.lock().unwrap_or_else(|e| e.into_inner()).insert(key, found);
    found
}

/// Where the converted imports are remembered, inside an assets folder (hidden: not a media file).
pub(crate) const CONVERTED_MANIFEST: &str = ".converted.json";

/// Set by `cancel_import`: a running conversion stops.
static IMPORT_CANCELLED: AtomicBool = AtomicBool::new(false);

/// A cheap identity of a source file: its size and its first and last MiB (now in `vimmer_media`,
/// where it also keys the media cache).
pub(crate) use vimmer_media::quick_fingerprint;

fn read_manifest(folder: &Path) -> BTreeMap<String, String> {
    fs::read_to_string(folder.join(CONVERTED_MANIFEST))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// A free file name in `folder`: `name`, else `stem-2.ext`, `stem-3.ext`, ...
pub(crate) fn free_name(folder: &Path, name: &str) -> String {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) => (s.to_string(), format!(".{e}")),
        None => (name.to_string(), String::new()),
    };
    let mut candidate = name.to_string();
    let mut n = 2;
    while folder.join(&candidate).exists() {
        candidate = format!("{stem}-{n}{ext}");
        n += 1;
    }
    candidate
}

/// Converts the video `src` (a container the timeline does not take) into `folder` as
/// `<stem>.mp4`, or finds the copy an earlier import made of the same source. Returns the file
/// name in `folder` and whether it was reused. Runs ffmpeg, so call it off the main thread; a
/// `cancel_import` stops it. Errors name the file.
pub(crate) fn import_converted(ffmpeg: &Path, folder: &Path, src: &Path) -> Result<(String, bool), String> {
    let name = src.file_name().and_then(|n| n.to_str()).unwrap_or("the file");
    let key = quick_fingerprint(src).map_err(|e| format!("Could not read {}: {e}", src.display()))?;
    let mut manifest = read_manifest(folder);
    if let Some(done) = manifest.get(&key).filter(|f| folder.join(f).is_file()) {
        return Ok((done.clone(), true));
    }
    let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("video");
    let target = free_name(folder, &format!("{stem}.mp4"));
    let limits = Limits { timeout: None, cancelled: Arc::new(|| IMPORT_CANCELLED.load(Ordering::Relaxed)) };
    vimmer_media::convert_to_mp4(ffmpeg, src, &folder.join(&target), &limits).map_err(|e| match e {
        MediaError::Cancelled => format!("The import of {name} was cancelled."),
        MediaError::Video { reason, .. } => format!("{name} could not be imported: {reason}"),
        other => format!("{name} could not be imported: {other}"),
    })?;
    manifest.insert(key, target.clone());
    if let Ok(text) = serde_json::to_string_pretty(&manifest) {
        let _ = fs::write(folder.join(CONVERTED_MANIFEST), text);
    }
    Ok((target, false))
}

/// True when the two files have the same bytes.
pub(crate) fn same_content(a: &Path, b: &Path) -> bool {
    let (Ok(mut fa), Ok(mut fb)) = (fs::File::open(a), fs::File::open(b)) else { return false };
    let (mut ba, mut bb) = (vec![0u8; 1 << 16], vec![0u8; 1 << 16]);
    loop {
        let (Ok(na), Ok(nb)) = (read_full(&mut fa, &mut ba), read_full(&mut fb, &mut bb)) else { return false };
        if na != nb || ba[..na] != bb[..nb] {
            return false;
        }
        if na == 0 {
            return true;
        }
    }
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

/// What uses each file: the timeline, and in a short drama its people, props, pictures, shots and
/// screenshots. Those are paid for and needed for the next picture or shot, in the timeline or not.
fn users_in(dir: &Path, timeline_json: &str, index: Option<&MediaIndex>) -> BTreeMap<String, Vec<String>> {
    let mut users = usage(timeline_json, index);
    for rel in drama_files(dir) {
        users.entry(rel).or_default().push("Storyboard".into());
    }
    users
}

/// The files the drama in `dir` names: the current result of every item, and the user's pictures in
/// its script and of the versions Undo goes back to. With a state that cannot be read, every
/// file of the drama counts.
fn drama_files(dir: &Path) -> BTreeSet<String> {
    let folder = dir.join("drama");
    let read = |file: &Path| fs::read_to_string(file).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
    let mut out = BTreeSet::new();
    let state = folder.join("state.json");
    if state.exists() {
        match read(&state).as_ref().and_then(|s| s["jobs"].as_object()) {
            Some(jobs) => out.extend(jobs.values().filter_map(|j| j["file"].as_str()).map(|f| format!("assets/drama/{f}"))),
            None => out.extend(media_files(dir).into_iter().filter(|rel| rel.starts_with("assets/drama/"))),
        }
    }
    let earlier = fs::read_dir(folder.join("earlier")).into_iter().flatten().flatten().map(|e| e.path());
    for script in earlier.chain([folder.join("drama.json")]) {
        let Some(script) = read(&script) else { continue };
        out.extend(script["shots"].as_array().into_iter().flatten().filter_map(|s| s["own"].as_str()).filter(|f| !f.is_empty()).map(String::from));
        let screens = script["shots"].as_array().into_iter().flatten().filter_map(|s| s["screens"].as_array()).flatten();
        out.extend(screens.filter_map(|x| x["file"].as_str()).map(String::from));
        let pics = script["shots"].as_array().into_iter().flatten().filter_map(|s| s["pics"].as_array()).flatten();
        out.extend(pics.filter_map(Value::as_str).chain(script["music"]["file"].as_str()).filter(|f| !f.is_empty()).map(String::from));
        let cast = ["characters", "props"].into_iter().flat_map(|k| script[k].as_array().into_iter().flatten());
        out.extend(cast.filter_map(|x| x["image"].as_str()).filter(|f| !f.is_empty()).map(String::from));
    }
    out
}

/// A project-relative path the webview names must stay inside the project.
fn inside(rel: &str) -> bool {
    !rel.is_empty() && Path::new(rel).components().all(|c| matches!(c, Component::Normal(_)))
}

impl Studio {
    /// The project's media files, with what uses each in `timeline_json` (the editor's current
    /// document, saved or not).
    pub fn assets(&self, dir: &str, timeline_json: &str) -> Result<Vec<AssetInfo>, String> {
        let dir = self.project(dir)?;
        let manifest = self.project_manifest(&dir).ok();
        let index = manifest.as_ref().map(|m| m.index(Some(&dir)));
        let users = users_in(&dir, timeline_json, index.as_ref());
        let id_of = |rel: &str| index.as_ref().and_then(|i| i.id_of(rel)).map(String::from);
        let files = media_files(&dir);
        self.probe_all(&dir, &files);
        Ok(files
            .into_iter()
            .filter_map(|rel| {
                let file = dir.join(&rel);
                let kind = kind_of(&file)?;
                let bytes = fs::metadata(&file).ok()?.len();
                let modified = modified_ms(&file);
                let (width, height, duration_ms, has_audio) = probe(&self.ffmpeg, &file, kind, bytes, modified);
                Some(AssetInfo {
                    name: file.file_name()?.to_string_lossy().into_owned(),
                    kind,
                    bytes,
                    modified_ms: modified,
                    width,
                    height,
                    duration_ms,
                    has_audio,
                    used_by: users.get(&rel).cloned().unwrap_or_default(),
                    file: file.display().to_string(),
                    insight: id_of(&rel)
                        .and_then(|id| manifest.as_ref().and_then(|m| m.entry(&id)))
                        .map(|e| crate::understanding::insight(e, false, None, None)),
                    credit: None,
                    id: id_of(&rel),
                    path: rel,
                })
            })
            .collect())
    }

    /// Reads the facts of `files` side by side into the memory of [`probe`]: each clip starts an
    /// ffmpeg, and one after another a project with many of them took seconds to open.
    fn probe_all(&self, dir: &Path, files: &[String]) {
        let next = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..files.len().min(6) {
                s.spawn(|| {
                    while let Some(rel) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let file = dir.join(rel);
                        if let (Some(kind), Ok(meta)) = (kind_of(&file), fs::metadata(&file)) {
                            probe(&self.ffmpeg, &file, kind, meta.len(), modified_ms(&file));
                        }
                    }
                });
            }
        });
    }

    /// Copies files into `<project>/assets/`. A file whose bytes are already in the project is
    /// reused under its existing path; a different file with a taken name gets a numeric suffix.
    /// A video in another container (`.mkv`, `.avi`, ...) is converted to `.mp4` (see the module
    /// docs); `cancel_import` stops a conversion.
    pub fn import_assets(&self, dir: &str, sources: &[String]) -> Result<Vec<ImportedAsset>, String> {
        let dir = self.project(dir)?;
        let folder = dir.join(ASSETS_DIR);
        fs::create_dir_all(&folder).map_err(|e| format!("Could not create {}: {e}", folder.display()))?;
        IMPORT_CANCELLED.store(false, Ordering::Relaxed);
        let mut out = Vec::new();
        for source in sources {
            let src = Path::new(source);
            let name = src.file_name().and_then(|n| n.to_str()).ok_or_else(|| format!("Not a file name: {source}"))?;
            if needs_mp4_conversion(src) {
                if !src.is_file() {
                    return Err(format!("Could not read {source}: file not found"));
                }
                let (file, reused) = import_converted(&self.ffmpeg, &folder, src)?;
                out.push(ImportedAsset { source: source.clone(), path: format!("{ASSETS_DIR}/{file}"), id: None, reused });
                continue;
            }
            if kind_of(src).is_none() {
                return Err(format!("{name} is not an image, video, audio, SVG or font file."));
            }
            let bytes = fs::metadata(src).map_err(|e| format!("Could not read {source}: {e}"))?.len();
            let existing = media_files(&dir).into_iter().find(|rel| {
                let file = dir.join(rel);
                fs::metadata(&file).is_ok_and(|m| m.len() == bytes) && same_content(&file, src)
            });
            if let Some(path) = existing {
                out.push(ImportedAsset { source: source.clone(), path, id: None, reused: true });
                continue;
            }
            let candidate = free_name(&folder, name);
            let target = folder.join(&candidate);
            fs::copy(src, &target).map_err(|e| format!("Could not copy to {}: {e}", target.display()))?;
            out.push(ImportedAsset { source: source.clone(), path: format!("{ASSETS_DIR}/{candidate}"), id: None, reused: false });
        }
        // Registered at once, so the editor can name the new files by id.
        if let Ok(manifest) = self.project_manifest(&dir) {
            let index = manifest.index(Some(&dir));
            for a in &mut out {
                a.id = index.id_of(&a.path).map(String::from);
            }
        }
        Ok(out)
    }

    /// Moves one unused media file to the Trash.
    pub fn trash_asset(&self, dir: &str, path: &str, timeline_json: &str) -> Result<(), String> {
        let dir = self.project(dir)?;
        if !inside(path) || !media_files(&dir).iter().any(|rel| rel == path) {
            return Err(format!("{path} is not a media file of this project."));
        }
        let index = crate::paths::project_index(&dir);
        if let Some(users) = users_in(&dir, timeline_json, index.as_ref()).get(path) {
            return Err(format!("{path} is used by {}.", users.join(", ")));
        }
        (self.trash)(&dir.join(path))
    }

    /// Moves every media file neither the timeline nor the drama uses to the Trash; returns their paths.
    pub fn trash_unused_assets(&self, dir: &str, timeline_json: &str) -> Result<Vec<String>, String> {
        let dir = self.project(dir)?;
        if serde_json::from_str::<Value>(timeline_json).is_err() {
            return Err("The timeline is not valid JSON, so what it uses is unknown.".into());
        }
        let index = self.project_manifest(&dir).ok().map(|m| m.index(Some(&dir)));
        let users = users_in(&dir, timeline_json, index.as_ref());
        let mut removed = Vec::new();
        for rel in media_files(&dir) {
            if !users.contains_key(&rel) {
                (self.trash)(&dir.join(&rel))?;
                removed.push(rel);
            }
        }
        Ok(removed)
    }
}

/// A file renamed or replaced under the same id.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangedAsset {
    pub id: String,
    /// The file's path now.
    pub path: String,
    /// Its path before.
    pub old_path: String,
    /// Its content key now (new after a replace: the derived files are made for it).
    pub key: String,
}

impl Studio {
    /// Renames the file of `id` (in its folder) to `name`, keeping its id: every reference by id
    /// keeps working with no change to the timeline. The media list is written with the move.
    pub fn rename_asset(&self, dir: &str, id: &str, name: &str) -> Result<ChangedAsset, String> {
        let dir = self.project(dir)?;
        let manifest = self.project_manifest(&dir)?;
        let old_path = manifest.entry(id).map(|e| e.path.clone()).ok_or_else(|| format!("No file with id {id} in the project."))?;
        if drama_files(&dir).contains(&old_path) {
            return Err("The storyboard uses this file, so it keeps its name.".into());
        }
        let entry = crate::media::with_manifest_lock(|| vimmer_media::rename_media(&dir, id, name))?;
        Ok(ChangedAsset { id: entry.id, path: entry.path, old_path, key: entry.key })
    }

    /// Puts the content of `source` under the id `id` (see `vimmer_media::replace_media`); the
    /// previous file goes to the Trash when the new content got another extension.
    pub fn replace_asset(&self, dir: &str, id: &str, source: &str) -> Result<ChangedAsset, String> {
        let dir = self.project(dir)?;
        let manifest = self.project_manifest(&dir)?;
        let old_path = manifest.entry(id).map(|e| e.path.clone()).ok_or_else(|| format!("No file with id {id} in the project."))?;
        let replaced = crate::media::with_manifest_lock(|| {
            vimmer_media::replace_media(&dir, id, Path::new(source), &mut |p| crate::media::key_of(p), &mut |p, kind| {
                vimmer_media::probe_facts(&self.ffmpeg, p, kind)
            })
        })?;
        if let Some(old) = &replaced.old_file {
            (self.trash)(&dir.join(old))?;
        }
        let e = replaced.entry;
        Ok(ChangedAsset { id: e.id, path: e.path, old_path, key: e.key })
    }
}

#[tauri::command]
pub async fn rename_asset(app: AppHandle, dir: String, id: String, name: String) -> Result<ChangedAsset, String> {
    let studio = studio(&app)?;
    blocking(move || studio.rename_asset(&dir, &id, &name)).await
}

/// Also queues the new content's preview files (in the background).
#[tauri::command]
pub async fn replace_asset(app: AppHandle, dir: String, id: String, source: String) -> Result<ChangedAsset, String> {
    let studio = studio(&app)?;
    let project = dir.clone();
    let changed = blocking(move || studio.replace_asset(&dir, &id, &source)).await?;
    crate::media::refresh_in_background(&app, project);
    Ok(changed)
}

/// The ids of project files by path (`None` for a path the media list does not have), after the
/// list is brought in line with the folder: for a file the editor just wrote (a recording).
#[tauri::command]
pub async fn asset_ids(app: AppHandle, dir: String, paths: Vec<String>) -> Result<Vec<Option<String>>, String> {
    let studio = studio(&app)?;
    blocking(move || {
        let dir = studio.project(&dir)?;
        let index = studio.project_manifest(&dir)?.index(Some(&dir));
        Ok(paths.iter().map(|p| index.id_of(p).map(String::from)).collect())
    })
    .await
}

#[tauri::command]
pub async fn list_assets(app: AppHandle, dir: String, timeline_json: String) -> Result<Vec<AssetInfo>, String> {
    let studio = studio(&app)?;
    blocking(move || {
        let mut list = studio.assets(&dir, &timeline_json)?;
        // Stock files: their credit.
        if let Ok(p) = studio.project(&dir) {
            let credits = crate::stock::credits(&p);
            for a in &mut list {
                a.credit = a.id.as_ref().and_then(|id| credits.get(id)).map(|c| c.credit.clone());
            }
        }
        // P3: what the queues say (analyzing, transcribing), and missing transcripts queued.
        if let Ok(m) = studio.project(&dir).and_then(|p| studio.project_manifest(&p)) {
            let mut by_id = crate::understanding::insights(&app, &dir, &m.assets);
            for a in &mut list {
                if let Some(i) = a.id.as_ref().and_then(|id| by_id.remove(id)) {
                    a.insight = Some(i);
                }
            }
        }
        Ok(list)
    })
    .await
}

/// Also brings the project's media list up to date and queues the new files' preview files, in
/// the background: the import does not wait for that.
#[tauri::command]
pub async fn import_assets(app: AppHandle, dir: String, sources: Vec<String>) -> Result<Vec<ImportedAsset>, String> {
    let studio = studio(&app)?;
    let project = dir.clone();
    let imported = blocking(move || studio.import_assets(&dir, &sources)).await?;
    crate::media::refresh_in_background(&app, project);
    Ok(imported)
}

/// Stops a running video conversion of `import_assets` (the import returns an error saying so).
#[tauri::command]
pub fn cancel_import() {
    IMPORT_CANCELLED.store(true, Ordering::Relaxed);
}

#[tauri::command]
pub async fn trash_asset(app: AppHandle, dir: String, path: String, timeline_json: String) -> Result<(), String> {
    let studio = studio(&app)?;
    blocking(move || studio.trash_asset(&dir, &path, &timeline_json)).await
}

#[tauri::command]
pub async fn trash_unused_assets(app: AppHandle, dir: String, timeline_json: String) -> Result<Vec<String>, String> {
    let studio = studio(&app)?;
    blocking(move || studio.trash_unused_assets(&dir, &timeline_json)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::tests::Fixture;

    /// A 3x2 PNG, so the size can be read without ffmpeg.
    fn tiny_png() -> Vec<u8> {
        let mut bytes = Vec::new();
        let img = image::RgbImage::from_pixel(3, 2, image::Rgb([200, 30, 30]));
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        bytes
    }

    const TIMELINE: &str = r#"{"fps":30,"resolution":{"width":1920,"height":1080},"scenes":[
        {"id":"intro","duration_ms":1000,"image":"assets/pic.png"},
        {"id":"second","duration_ms":1000,"image":"assets/pic.png","sfx":[{"src":"assets/pop.wav"}]}],
        "brand":{"logo":{"src":"assets/pic.png"}}}"#;

    #[test]
    fn import_copies_dedupes_by_content_and_suffixes_a_name_clash() {
        let fx = Fixture::new("assets-import");
        let made = fx.studio.create("P", None, "landscape").unwrap();
        let dir = PathBuf::from(&made.dir);
        let outside = fx.root.join("downloads");
        fs::create_dir_all(outside.join("other")).unwrap();
        fs::write(outside.join("pic.png"), tiny_png()).unwrap();
        fs::write(outside.join("same-bytes.png"), tiny_png()).unwrap();
        fs::write(outside.join("other/pic.png"), b"a different picture").unwrap();
        fs::write(outside.join("notes.txt"), b"text").unwrap();
        let s = |name: &str| outside.join(name).display().to_string();

        let got = fx.studio.import_assets(&made.dir, &[s("pic.png")]).unwrap();
        assert_eq!((got[0].path.as_str(), got[0].reused), ("assets/pic.png", false));
        assert_eq!(fs::read(dir.join("assets/pic.png")).unwrap(), tiny_png());
        // The same bytes under another name: nothing is copied.
        let again = fx.studio.import_assets(&made.dir, &[s("pic.png"), s("same-bytes.png")]).unwrap();
        assert!(again.iter().all(|a| a.path == "assets/pic.png" && a.reused), "{again:?}");
        // The same name with other bytes: a suffix.
        let other = fx.studio.import_assets(&made.dir, &[s("other/pic.png")]).unwrap();
        assert_eq!((other[0].path.as_str(), other[0].reused), ("assets/pic-2.png", false));
        assert_eq!(fs::read_dir(dir.join("assets")).unwrap().count(), 2);
        // Not media: refused, and the original files are untouched.
        assert!(fx.studio.import_assets(&made.dir, &[s("notes.txt")]).unwrap_err().contains("notes.txt"));
        assert!(outside.join("pic.png").is_file());
    }

    #[test]
    fn the_list_has_kind_size_and_who_uses_each_file() {
        let fx = Fixture::new("assets-list");
        let made = fx.studio.create("P", None, "landscape").unwrap();
        let dir = PathBuf::from(&made.dir);
        fs::write(dir.join("assets/pic.png"), tiny_png()).unwrap();
        fs::write(dir.join("assets/pop.wav"), b"not really audio").unwrap();
        fs::write(dir.join("assets/star.svg"), b"<svg/>").unwrap();
        fs::write(dir.join("assets/readme.txt"), b"ignored").unwrap();
        fs::write(dir.join("assets/.hidden.png"), b"ignored").unwrap();
        fs::create_dir_all(dir.join("generated/illustrations")).unwrap();
        fs::write(dir.join("generated/illustrations/a.png"), tiny_png()).unwrap();
        fs::write(dir.join("renders/out.mp4"), b"a render is not an asset").unwrap();
        fs::write(dir.join(THUMB_FILE), b"jpg").unwrap();

        let list = fx.studio.assets(&made.dir, TIMELINE).unwrap();
        let paths: Vec<&str> = list.iter().map(|a| a.path.as_str()).collect();
        assert_eq!(paths, ["assets/pic.png", "assets/pop.wav", "assets/star.svg", "generated/illustrations/a.png"]);
        let pic = &list[0];
        assert_eq!((pic.kind, pic.width, pic.height), ("image", Some(3), Some(2)));
        assert_eq!(pic.bytes, tiny_png().len() as u64);
        assert_eq!(pic.used_by, ["intro", "second", "Brand"]);
        assert_eq!(pic.file, dir.join("assets/pic.png").display().to_string());
        assert_eq!((list[1].kind, list[1].used_by.clone()), ("audio", vec!["second".to_string()]));
        assert_eq!(list[1].duration_ms, None, "an unreadable file still lists");
        assert_eq!((list[2].kind, list[2].used_by.is_empty()), ("icon", true));
        // A broken document: everything lists as unused.
        assert!(fx.studio.assets(&made.dir, "{").unwrap().iter().all(|a| a.used_by.is_empty()));
    }

    fn ffmpeg_runs(fx: &Fixture) -> bool {
        let ok = std::process::Command::new(&fx.studio.ffmpeg).arg("-version").output().is_ok_and(|o| o.status.success());
        if !ok {
            eprintln!("ffmpeg not found: skipping");
        }
        ok
    }

    fn ffmpeg(fx: &Fixture, args: &[&str]) {
        let out = std::process::Command::new(&fx.studio.ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-y"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }

    #[test]
    fn other_video_containers_are_converted_to_mp4_once() {
        let fx = Fixture::new("assets-convert");
        if !ffmpeg_runs(&fx) {
            return;
        }
        let made = fx.studio.create("P", None, "landscape").unwrap();
        let dir = PathBuf::from(&made.dir);
        let outside = fx.root.join("downloads");
        fs::create_dir_all(&outside).unwrap();
        let avi = outside.join("Camera Clip.AVI");
        ffmpeg(&fx, &[
            "-f", "lavfi", "-i", "testsrc2=s=320x240:r=25:d=1",
            "-f", "lavfi", "-i", "sine=f=440:d=1",
            "-c:v", "mpeg4", "-c:a", "pcm_s16le", "-shortest", avi.to_str().unwrap(),
        ]);
        let s = |p: &Path| p.display().to_string();

        let got = fx.studio.import_assets(&made.dir, &[s(&avi)]).unwrap();
        assert_eq!((got[0].path.as_str(), got[0].reused), ("assets/Camera Clip.mp4", false));
        let info = vimmer_media::probe_video(&fx.studio.ffmpeg, &dir.join("assets/Camera Clip.mp4")).unwrap();
        assert_eq!((info.codec.as_deref(), info.width, info.height, info.has_audio), (Some("h264"), 320, 240, true));
        // The same source again: no second conversion.
        let again = fx.studio.import_assets(&made.dir, &[s(&avi)]).unwrap();
        assert_eq!((again[0].path.as_str(), again[0].reused), ("assets/Camera Clip.mp4", true));
        let list = fx.studio.assets(&made.dir, TIMELINE).unwrap();
        let paths: Vec<&str> = list.iter().map(|a| a.path.as_str()).collect();
        assert_eq!(paths, ["assets/Camera Clip.mp4"], "the manifest is not an asset");
        assert_eq!((list[0].kind, list[0].width, list[0].height), ("video", Some(320), Some(240)));
        assert!(list[0].duration_ms.is_some_and(|ms| (900..=1100).contains(&ms)), "{:?}", list[0].duration_ms);

        // Not a video ffmpeg can read: the error names the file, nothing is left behind.
        let bad = outside.join("broken.mkv");
        fs::write(&bad, b"not a matroska file").unwrap();
        let err = fx.studio.import_assets(&made.dir, &[s(&bad)]).unwrap_err();
        assert!(err.contains("broken.mkv"), "{err}");
        let names: Vec<String> = fs::read_dir(dir.join("assets")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert!(!names.iter().any(|n| n.starts_with("broken") || n.contains("part")), "{names:?}");
    }

    #[test]
    fn a_rotated_phone_clip_lists_with_its_display_size() {
        let fx = Fixture::new("assets-rotated");
        if !ffmpeg_runs(&fx) {
            return;
        }
        let made = fx.studio.create("P", None, "landscape").unwrap();
        let dir = PathBuf::from(&made.dir);
        let raw = fx.root.join("raw.mp4");
        ffmpeg(&fx, &["-f", "lavfi", "-i", "testsrc2=s=320x240:r=30:d=1", "-c:v", "libx264", "-preset", "ultrafast", raw.to_str().unwrap()]);
        let phone = dir.join("assets/phone.mp4");
        ffmpeg(&fx, &["-display_rotation", "-90", "-i", raw.to_str().unwrap(), "-c", "copy", phone.to_str().unwrap()]);
        let list = fx.studio.assets(&made.dir, TIMELINE).unwrap();
        assert_eq!((list[0].path.as_str(), list[0].width, list[0].height), ("assets/phone.mp4", Some(240), Some(320)));
    }

    #[test]
    fn only_unused_files_go_to_the_trash() {
        let fx = Fixture::new("assets-trash");
        let made = fx.studio.create("P", None, "landscape").unwrap();
        let dir = PathBuf::from(&made.dir);
        for name in ["pic.png", "pop.wav", "old.png", "spare.mp3"] {
            fs::write(dir.join("assets").join(name), name.as_bytes()).unwrap();
        }
        let err = fx.studio.trash_asset(&made.dir, "assets/pic.png", TIMELINE).unwrap_err();
        assert!(err.contains("intro"), "{err}");
        for bad in ["../outside.png", "project.json", "timeline.json", "assets/none.png", "/etc/hosts", ""] {
            assert!(fx.studio.trash_asset(&made.dir, bad, TIMELINE).is_err(), "{bad}");
        }
        fx.studio.trash_asset(&made.dir, "assets/old.png", TIMELINE).unwrap();
        assert!(!dir.join("assets/old.png").exists());
        assert_eq!(fx.trashed(), ["old.png"]);

        // With a document that does not parse, nothing is removed.
        assert!(fx.studio.trash_unused_assets(&made.dir, "{").is_err());
        assert!(dir.join("assets/spare.mp3").is_file());
        let removed = fx.studio.trash_unused_assets(&made.dir, TIMELINE).unwrap();
        assert_eq!(removed, ["assets/spare.mp3"]);
        assert_eq!(fx.trashed(), ["old.png", "spare.mp3"]);
        assert!(dir.join("assets/pic.png").is_file() && dir.join("assets/pop.wav").is_file());
        assert!(dir.join(TIMELINE_FILE).is_file() && dir.join(PROJECT_FILE).is_file());
    }

    #[test]
    fn a_dramas_pictures_are_used_though_no_scene_shows_them() {
        let fx = Fixture::new("assets-drama");
        let made = fx.studio.create("P", None, "portrait").unwrap();
        let dir = PathBuf::from(&made.dir);
        fs::create_dir_all(dir.join("assets/drama")).unwrap();
        fs::create_dir_all(dir.join("drama/earlier")).unwrap();
        for name in ["drama/character-a-1.png", "drama/character-a-2.png", "phone.png", "own-phone.png", "before.png", "me.png", "app.png", "pic.png", "song.mp3", "spare.png"] {
            fs::write(dir.join("assets").join(name), name.as_bytes()).unwrap();
        }
        let screens = |f: &str| format!(r#"{{"music":{{"file":"assets/song.mp3"}},"characters":[{{"id":"a","image":"assets/me.png"}},{{"id":"b","image":""}}],"props":[{{"id":"c","image":"assets/app.png"}}],"shots":[{{"id":"shot-1","own":"assets/own-{f}","pics":["","assets/pic.png"]}},{{"id":"shot-2","screens":[{{"file":"assets/{f}"}}]}}]}}"#);
        fs::write(dir.join("drama/drama.json"), screens("phone.png")).unwrap();
        fs::write(dir.join("drama/earlier/0001.json"), screens("before.png")).unwrap();
        fs::write(dir.join("drama/state.json"), "{").unwrap();
        // A state that cannot be read: none of the drama's files is thrown away.
        assert!(fx.studio.trash_asset(&made.dir, "assets/drama/character-a-1.png", TIMELINE).is_err());

        fs::write(dir.join("drama/state.json"), r#"{"jobs":{"character-a":{"status":"done","file":"character-a-2.png"},"shot-1":{"status":"sent"}}}"#).unwrap();
        let listed = fx.studio.assets(&made.dir, TIMELINE).unwrap();
        let used = |p: &str| listed.iter().find(|a| a.path == p).unwrap().used_by.clone();
        assert_eq!(used("assets/drama/character-a-2.png"), ["Storyboard"]);
        assert!(fx.studio.trash_asset(&made.dir, "assets/phone.png", TIMELINE).unwrap_err().contains("used by Storyboard"));
        // An earlier take and a file nothing names still go.
        fs::write(fx.root.join("named.png"), b"x").unwrap();
        let named = fx.studio.import_assets(&made.dir, &[fx.root.join("named.png").display().to_string()]).unwrap()[0].id.clone().unwrap();
        let script = fs::read_to_string(dir.join("drama/drama.json")).unwrap();
        fs::write(dir.join("drama/drama.json"), script.replace("assets/app.png", "assets/named.png")).unwrap();
        assert!(fx.studio.rename_asset(&made.dir, &named, "x.png").unwrap_err().contains("keeps its name"));
        fs::write(dir.join("drama/drama.json"), script).unwrap();
        fs::remove_file(dir.join("assets/named.png")).unwrap();
        let mut removed = fx.studio.trash_unused_assets(&made.dir, TIMELINE).unwrap();
        removed.sort();
        assert_eq!(removed, ["assets/drama/character-a-1.png", "assets/spare.png"]);
        assert!(dir.join("assets/before.png").is_file());
    }

    #[test]
    fn files_named_by_id_are_used_renamed_and_replaced_without_touching_the_timeline() {
        let fx = Fixture::new("assets-ids");
        let made = fx.studio.create("P", None, "landscape").unwrap();
        let dir = PathBuf::from(&made.dir);
        let outside = fx.root.join("downloads");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("pic.png"), tiny_png()).unwrap();
        fs::write(outside.join("other.png"), b"unused").unwrap();
        let s = |name: &str| outside.join(name).display().to_string();

        let got = fx.studio.import_assets(&made.dir, &[s("pic.png"), s("other.png")]).unwrap();
        let id = got[0].id.clone().expect("an imported file gets an id at once");
        assert!(id.starts_with("m_") && got[1].id.is_some() && got[1].id != got[0].id, "{got:?}");
        let timeline = format!(r#"{{"scenes":[{{"id":"intro","image":"asset:{id}"}}],"brand":{{"logo":{{"src":"asset:{id}"}}}}}}"#);

        let pic = |assets: &[AssetInfo]| assets.iter().find(|a| a.id.as_deref() == Some(&id)).cloned().unwrap();
        let listed = fx.studio.assets(&made.dir, &timeline).unwrap();
        assert_eq!(pic(&listed).used_by, ["intro", "Brand"]);
        assert_eq!(pic(&listed).path, "assets/pic.png");
        assert!(fx.studio.trash_asset(&made.dir, "assets/pic.png", &timeline).unwrap_err().contains("used by intro, Brand"));

        // Rename: the same id, the file and the list moved together, still used.
        let renamed = fx.studio.rename_asset(&made.dir, &id, "face.png").unwrap();
        assert_eq!((renamed.old_path.as_str(), renamed.path.as_str()), ("assets/pic.png", "assets/face.png"));
        assert!(dir.join("assets/face.png").is_file() && !dir.join("assets/pic.png").exists());
        let listed = fx.studio.assets(&made.dir, &timeline).unwrap();
        assert_eq!((pic(&listed).path.as_str(), pic(&listed).used_by.len()), ("assets/face.png", 2));
        assert!(fx.studio.rename_asset(&made.dir, &id, "other.png").unwrap_err().contains("already exists"));

        // Replace: new content under the same id (and the same path), a new key.
        fs::write(outside.join("new.png"), b"new picture bytes").unwrap();
        let replaced = fx.studio.replace_asset(&made.dir, &id, &s("new.png")).unwrap();
        assert_eq!((replaced.id.as_str(), replaced.path.as_str()), (id.as_str(), "assets/face.png"));
        assert_ne!(replaced.key, renamed.key);
        assert_eq!(fs::read(dir.join("assets/face.png")).unwrap(), b"new picture bytes");
        assert!(fx.trashed().is_empty(), "nothing is thrown away by a same-type replace");

        // Removing the unused files keeps the one used by id.
        let removed = fx.studio.trash_unused_assets(&made.dir, &timeline).unwrap();
        assert_eq!(removed, ["assets/other.png"]);
        assert!(dir.join("assets/face.png").is_file());
    }

}
