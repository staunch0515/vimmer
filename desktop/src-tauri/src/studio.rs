//! Studio projects: one folder per video under the projects root (`~/Documents/Vimmer` unless
//! changed in the settings).
//!
//! ```text
//! <Name>/project.json   name, times, language, orientation, length, render history
//!        timeline.json  the timeline; asset paths are relative to this folder ("assets/x.png")
//!        assets/        imported media
//!        renders/       rendered MP4s
//!        source/        input text, storyboard and usage of a generated project
//!        thumb.jpg      the picture on the Home screen
//! ```
//!
//! Everything here works on plain paths so the tests run in temp folders. The Tauri commands at
//! the bottom build a [`Studio`] from the app's own folders. Deleting always means moving to the
//! Trash.

use std::fs;
use std::path::{Path, PathBuf};
#[cfg(not(windows))]
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

use crate::paths::{for_each_asset, is_local_relative};

pub const SCHEMA: &str = "vimmer-project/1";
pub const PROJECT_FILE: &str = "project.json";
pub const TIMELINE_FILE: &str = "timeline.json";
pub const THUMB_FILE: &str = "thumb.jpg";
pub const ASSETS_DIR: &str = "assets";
pub const RENDERS_DIR: &str = "renders";
pub const SOURCE_DIR: &str = "source";
/// Tracks shipped with the app stay in the public folder; a project refers to them by path.
pub const MUSIC_LIBRARY_PREFIX: &str = "assets/music/library/";
const MAX_RECENT: usize = 12;

/// One finished render of a project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderRecord {
    pub id: String,
    /// Project-relative path, `renders/<name>.mp4`.
    pub file: String,
    pub finished_ms: u64,
    pub bytes: u64,
    pub duration_ms: u64,
    /// The render panel's options, as the editor sent them.
    #[serde(default)]
    pub options: Value,
    /// An existing video the user added, not rendered here.
    #[serde(default)]
    pub imported: bool,
}

/// `project.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectMeta {
    pub schema: String,
    pub id: String,
    pub name: String,
    pub created_ms: u64,
    pub updated_ms: u64,
    /// `zh`, `ja` or `en` when known.
    #[serde(default)]
    pub lang: Option<String>,
    /// `landscape` or `portrait`.
    pub orientation: String,
    #[serde(default)]
    pub duration_ms: u64,
    /// `blank`, `generated` or `imported`.
    pub origin: String,
    /// For an imported project: the timeline file it came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported_from: Option<String>,
    #[serde(default)]
    pub renders: Vec<RenderRecord>,
    /// What `thumb.jpg` was made from (`render:<id>` or `image:<path>`), to skip redoing it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb_source: Option<String>,
}

/// What saving a project wrote.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedProject {
    #[serde(flatten)]
    pub project: ProjectSummary,
    /// The timeline as written: files of the project named by id (`asset:<id>`).
    pub timeline_json: String,
    /// How many references by path were written as ids (0: the text was written as given).
    pub converted: usize,
}

/// What the Home screen shows for a project.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSummary {
    pub dir: String,
    pub name: String,
    pub created_ms: u64,
    pub updated_ms: u64,
    pub lang: Option<String>,
    pub orientation: String,
    pub duration_ms: u64,
    pub origin: String,
    pub renders: usize,
    /// Absolute path of `thumb.jpg` when there is one, and its change time (to refresh the
    /// picture in the webview).
    pub thumb: Option<String>,
    pub thumb_version: u64,
    /// A short drama (drama.rs), written or still to be: the editor has its page.
    pub drama: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenedProject {
    pub project: ProjectSummary,
    pub timeline_json: String,
    pub renders: Vec<RenderRecord>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedProject {
    pub project: ProjectSummary,
    /// Files copied into the project.
    pub copied: Vec<String>,
    /// Paths the timeline names that were found nowhere: not next to it (nor in its `-files`
    /// folder), not in the public folder, not in another project.
    pub missing: Vec<String>,
    /// Files that were not next to the timeline but were found in another project (an export made
    /// before exports carried their files): `{ path, project }`, also listed in `copied`.
    pub borrowed: Vec<BorrowedFile>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BorrowedFile {
    pub path: String,
    /// The name of the project it was copied from.
    pub project: String,
}

/// What "Save as" from a project wrote: the timeline, and the project files it names copied into
/// the `-files` folder next to it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportedTimeline {
    pub path: String,
    /// The folder the files went to (null when the timeline names no project file).
    pub files_dir: Option<String>,
    pub copied: Vec<String>,
    /// Paths the timeline names that are not in the project (nor the public folder).
    pub missing: Vec<String>,
}

/// The folder next to an exported timeline that holds the project files it names:
/// `v04.json` → `v04-files/` (inside, the files keep their project paths, e.g.
/// `v04-files/assets/recordings/voiceover-1.wav`).
pub fn export_files_dir(json: &Path) -> PathBuf {
    let name = json.file_name().and_then(|n| n.to_str()).unwrap_or("timeline.json");
    let stem = name.strip_suffix(".json").unwrap_or(name);
    json.with_file_name(format!("{stem}-files"))
}

/// A relative path that stays inside the folder it is joined to (no `..`, no root).
fn stays_inside(rel: &str) -> bool {
    Path::new(rel).components().all(|c| matches!(c, std::path::Component::Normal(_)))
}

/// The local relative asset paths a timeline names, in order, each once.
fn local_assets(value: &mut Value) -> Vec<String> {
    let mut wanted: Vec<String> = Vec::new();
    for_each_asset(value, &mut |p, _| {
        if is_local_relative(p) && !wanted.contains(p) {
            wanted.push(p.clone());
        }
    });
    wanted
}

fn same_file_bytes(a: &Path, b: &Path) -> bool {
    match (fs::metadata(a), fs::metadata(b)) {
        (Ok(x), Ok(y)) if x.len() == y.len() => fs::read(a).ok() == fs::read(b).ok(),
        _ => false,
    }
}

/// `studio.json` in the app's config folder.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// The projects root; `None`: `~/Documents/Vimmer`.
    pub root: Option<String>,
    /// Project folders, most recently opened first.
    pub recent: Vec<String>,
    /// Project folders outside the root that the user opened with "Open folder" (for example a
    /// folder `vimmer template batch` wrote). They are projects like the ones in the root.
    pub linked: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    pub root: String,
    pub default_root: String,
    pub is_default: bool,
    pub recent: Vec<ProjectSummary>,
}

pub type TrashFn = Arc<dyn Fn(&Path) -> Result<(), String> + Send + Sync>;

/// The folders the studio works in.
#[derive(Clone)]
pub struct Studio {
    pub settings_file: PathBuf,
    /// The renderer's public folder (shipped assets; fallback for timeline paths).
    pub public_dir: PathBuf,
    pub ffmpeg: PathBuf,
    pub home: PathBuf,
    pub trash: TrashFn,
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn new_id() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{nanos:x}-{:x}-{:x}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed))
}

/// A folder name for a project name: no path separators, colons or control characters, no
/// leading dot, at most 80 characters. Never empty.
pub fn sanitize_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if matches!(c, '/' | '\\' | ':' | '\0') || c.is_control() { ' ' } else { c })
        .collect();
    let joined = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed: String = joined.trim_matches(|c: char| c == '.' || c.is_whitespace()).chars().take(80).collect();
    let trimmed = trimmed.trim().to_string();
    if trimmed.is_empty() {
        "Untitled".into()
    } else {
        trimmed
    }
}

/// `root/base`, or `root/base 2`, `root/base 3`, … when taken.
pub fn unique_dir(root: &Path, base: &str) -> PathBuf {
    let first = root.join(base);
    if !first.exists() {
        return first;
    }
    (2..)
        .map(|n| root.join(format!("{base} {n}")))
        .find(|p| !p.exists())
        .expect("some name is free")
}

/// Writes atomically: a sibling temp file first, then a rename over the target.
pub fn write_atomic(target: &Path, bytes: &[u8]) -> Result<(), String> {
    crate::project::write_atomic(target, bytes).map_err(|e| format!("Could not save {}: {e}", target.display()))
}

pub fn read_meta(dir: &Path) -> Result<ProjectMeta, String> {
    let file = dir.join(PROJECT_FILE);
    let raw = fs::read_to_string(&file).map_err(|e| format!("Could not read {}: {e}", file.display()))?;
    serde_json::from_str(&raw).map_err(|e| format!("{} is not a project file: {e}", file.display()))
}

pub fn write_meta(dir: &Path, meta: &ProjectMeta) -> Result<(), String> {
    let body = serde_json::to_string_pretty(meta).expect("meta serializes") + "\n";
    write_atomic(&dir.join(PROJECT_FILE), body.as_bytes())
}

pub fn summary(dir: &Path, meta: &ProjectMeta) -> ProjectSummary {
    let thumb = dir.join(THUMB_FILE);
    let thumb_version = fs::metadata(&thumb)
        .ok()
        .filter(|m| m.is_file())
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64);
    ProjectSummary {
        dir: dir.display().to_string(),
        name: meta.name.clone(),
        created_ms: meta.created_ms,
        updated_ms: meta.updated_ms,
        lang: meta.lang.clone(),
        orientation: meta.orientation.clone(),
        duration_ms: meta.duration_ms,
        origin: meta.origin.clone(),
        renders: meta.renders.len(),
        thumb: thumb_version.map(|_| thumb.display().to_string()),
        thumb_version: thumb_version.unwrap_or(0),
        drama: dir.join("drama").is_dir(),
    }
}

/// Length and orientation of a timeline document, when it parses. Template scenes are expanded
/// first, as a render does.
pub fn timeline_facts(timeline_json: &str) -> Option<(u64, &'static str)> {
    let mut timeline: vimmer_dsl::VideoTimeline = serde_json::from_str(timeline_json).ok()?;
    let _ = vimmer_dsl::expand_templates(&mut timeline);
    let orientation = if timeline.resolution.height > timeline.resolution.width { "portrait" } else { "landscape" };
    Some((timeline.total_duration_ms(), orientation))
}

/// The timeline of a new, empty project: one scene showing the project's name.
pub fn blank_timeline(name: &str, orientation: &str) -> Value {
    let (width, height) = if orientation == "portrait" { (1080, 1920) } else { (1920, 1080) };
    json!({
        "fps": 30,
        "resolution": { "width": width, "height": height },
        "scenes": [{ "id": "scene-1", "duration_ms": 4000, "text": name, "highlights": [], "image": null, "motion": "static", "audio": null }],
        "subtitles": []
    })
}

fn copy_dir(from: &Path, to: &Path, skip: &[&str]) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if skip.iter().any(|s| name.to_str() == Some(*s)) {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_dir(&entry.path(), &to.join(&name), &[])?;
        } else if kind.is_file() {
            fs::copy(entry.path(), to.join(&name))?;
        }
    }
    Ok(())
}

impl Studio {
    pub fn settings(&self) -> Settings {
        fs::read_to_string(&self.settings_file).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    fn save_settings(&self, settings: &Settings) -> Result<(), String> {
        if let Some(dir) = self.settings_file.parent() {
            fs::create_dir_all(dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
        }
        let body = serde_json::to_string_pretty(settings).expect("settings serialize") + "\n";
        write_atomic(&self.settings_file, body.as_bytes())
    }

    pub fn default_root(&self) -> PathBuf {
        self.home.join("Documents").join("Vimmer")
    }

    pub fn root(&self) -> PathBuf {
        self.settings().root.map(PathBuf::from).unwrap_or_else(|| self.default_root())
    }

    /// Changes the projects root (created when missing). Projects are not moved.
    pub fn set_root(&self, root: &str) -> Result<(), String> {
        let path = Path::new(root);
        if !path.is_absolute() {
            return Err("The projects folder must be an absolute path.".into());
        }
        fs::create_dir_all(path).map_err(|e| format!("Could not create {root}: {e}"))?;
        let mut settings = self.settings();
        settings.root = (path != self.default_root()).then(|| root.to_string());
        self.save_settings(&settings)
    }

    pub fn settings_view(&self) -> SettingsView {
        let root = self.root();
        let recent = self
            .settings()
            .recent
            .iter()
            .filter_map(|dir| self.project(dir).ok())
            .filter_map(|dir| read_meta(&dir).ok().map(|m| summary(&dir, &m)))
            .collect();
        SettingsView {
            root: root.display().to_string(),
            default_root: self.default_root().display().to_string(),
            is_default: root == self.default_root(),
            recent,
        }
    }

    /// The folder of a project the webview names. It must be a project directly inside the
    /// projects root, or one the user opened from elsewhere ([`Self::open_folder`]), so a command
    /// can never be pointed at another folder.
    pub fn project(&self, dir: &str) -> Result<PathBuf, String> {
        let not_a_project = || format!("{dir} is not a project in {}", self.root().display());
        let path = Path::new(dir).canonicalize().map_err(|_| not_a_project())?;
        if !path.join(PROJECT_FILE).is_file() {
            return Err(not_a_project());
        }
        let in_root = self.root().canonicalize().is_ok_and(|root| path.parent() == Some(root.as_path()));
        if in_root || self.linked().contains(&path) {
            Ok(path)
        } else {
            Err(not_a_project())
        }
    }

    /// The project folders outside the root that were opened with "Open folder" and still exist.
    pub fn linked(&self) -> Vec<PathBuf> {
        self.settings().linked.iter().filter_map(|d| Path::new(d).canonicalize().ok()).collect()
    }

    /// Opens a project folder the user picked, wherever it is. A folder in the root is opened as
    /// it is. Any other folder with a `timeline.json` (as `vimmer template fill` / `batch` and
    /// `vimmer product video` write them) becomes a project where it is: a `project.json` is
    /// written next to the timeline when it has none, and the folder is remembered, so its files
    /// (paths relative to the folder) load, and saving, assets and renders work as in the root.
    pub fn open_folder(&self, folder: &str) -> Result<OpenedProject, String> {
        let given = Path::new(folder);
        let dir = given.canonicalize().map_err(|_| format!("The folder {folder} does not exist."))?;
        if !dir.is_dir() {
            return Err(format!("{folder} is not a folder."));
        }
        let shown = dir.display().to_string();
        let timeline = dir.join(TIMELINE_FILE);
        if !timeline.is_file() {
            return Err(format!(
                "“{shown}” is not a Vimmer project: it has no {TIMELINE_FILE}. Pick the folder that holds the video's {TIMELINE_FILE} (for a template batch, one of the folders in videos/)."
            ));
        }
        let raw = fs::read_to_string(&timeline).map_err(|e| format!("Could not read {}: {e}", timeline.display()))?;
        if let Err(e) = serde_json::from_str::<vimmer_dsl::VideoTimeline>(&raw) {
            return Err(format!("“{shown}” is not a Vimmer project: its {TIMELINE_FILE} is not a Vimmer timeline ({e})."));
        }
        let meta_file = dir.join(PROJECT_FILE);
        if meta_file.exists() {
            read_meta(&dir)?;
        } else {
            let (duration_ms, orientation) = timeline_facts(&raw).unwrap_or((0, "landscape"));
            let created_ms = fs::metadata(&timeline)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64)
                .unwrap_or_else(now_ms);
            let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("Untitled").to_string();
            let meta = ProjectMeta {
                schema: SCHEMA.into(),
                id: new_id(),
                name,
                created_ms,
                updated_ms: created_ms,
                lang: None,
                orientation: orientation.into(),
                duration_ms,
                origin: "opened".into(),
                imported_from: None,
                renders: Vec::new(),
                thumb_source: None,
            };
            write_meta(&dir, &meta)?;
        }
        let in_root = self.root().canonicalize().is_ok_and(|root| dir.parent() == Some(root.as_path()));
        if !in_root && !self.linked().contains(&dir) {
            let mut settings = self.settings();
            settings.linked.retain(|d| Path::new(d).canonicalize().is_ok_and(|p| p != dir));
            settings.linked.insert(0, shown.clone());
            self.save_settings(&settings)?;
        }
        if !dir.join(THUMB_FILE).is_file() {
            let _ = self.touch_thumbnail(&dir);
        }
        self.open(&shown)
    }

    /// Every project in the root, most recently changed first.
    pub fn list(&self) -> Vec<ProjectSummary> {
        let root = self.root();
        let root = root.canonicalize().unwrap_or(root);
        let mut out: Vec<ProjectSummary> = fs::read_dir(&root)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .chain(self.linked())
            .filter_map(|dir| read_meta(&dir).ok().map(|m| summary(&dir, &m)))
            .collect();
        out.sort_by(|a, b| b.updated_ms.cmp(&a.updated_ms).then_with(|| a.name.cmp(&b.name)));
        out
    }

    /// Makes the project folder with its timeline and returns the folder.
    pub fn create_with(
        &self,
        name: &str,
        timeline_json: &str,
        lang: Option<&str>,
        origin: &str,
        imported_from: Option<&str>,
    ) -> Result<PathBuf, String> {
        let root = self.root();
        fs::create_dir_all(&root).map_err(|e| format!("Could not create {}: {e}", root.display()))?;
        let root = root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
        let display = name.trim();
        let display = if display.is_empty() { "Untitled" } else { display };
        let dir = unique_dir(&root, &sanitize_name(display));
        for sub in [ASSETS_DIR, RENDERS_DIR] {
            fs::create_dir_all(dir.join(sub)).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
        }
        write_atomic(&dir.join(TIMELINE_FILE), timeline_json.as_bytes())?;
        let (duration_ms, orientation) = timeline_facts(timeline_json).unwrap_or((0, "landscape"));
        let now = now_ms();
        let meta = ProjectMeta {
            schema: SCHEMA.into(),
            id: new_id(),
            // A second "Demo" becomes the folder "Demo 2"; show that name too.
            name: if dir.file_name().and_then(|n| n.to_str()) == Some(sanitize_name(display).as_str()) {
                display.to_string()
            } else {
                dir.file_name().and_then(|n| n.to_str()).unwrap_or(display).to_string()
            },
            created_ms: now,
            updated_ms: now,
            lang: lang.map(String::from),
            orientation: orientation.into(),
            duration_ms,
            origin: origin.into(),
            imported_from: imported_from.map(String::from),
            renders: Vec::new(),
            thumb_source: None,
        };
        write_meta(&dir, &meta)?;
        Ok(dir)
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn create(&self, name: &str, lang: Option<&str>, orientation: &str) -> Result<ProjectSummary, String> {
        self.create_with_engine(name, lang, orientation, None)
    }

    /// [`Studio::create`], with `engine` (偏好设置's engine for new projects) written into the
    /// new timeline's `settings.tts.engine`.
    pub fn create_with_engine(
        &self,
        name: &str,
        lang: Option<&str>,
        orientation: &str,
        engine: Option<&str>,
    ) -> Result<ProjectSummary, String> {
        let display = if name.trim().is_empty() { "Untitled" } else { name.trim() };
        let mut blank = blank_timeline(display, orientation);
        crate::prefs::stamp_engine(&mut blank, engine);
        let timeline = serde_json::to_string_pretty(&blank).expect("serializes") + "\n";
        let dir = self.create_with(display, &timeline, lang, "blank", None)?;
        self.touch_thumbnail(&dir)
    }

    pub fn open(&self, dir: &str) -> Result<OpenedProject, String> {
        let dir = self.project(dir)?;
        let meta = read_meta(&dir)?;
        let file = dir.join(TIMELINE_FILE);
        let timeline_json = fs::read_to_string(&file).map_err(|e| format!("Could not read {}: {e}", file.display()))?;
        self.remember(&dir);
        Ok(OpenedProject { project: summary(&dir, &meta), timeline_json, renders: meta.renders })
    }

    fn remember(&self, dir: &Path) {
        let mut settings = self.settings();
        let entry = dir.display().to_string();
        settings.recent.retain(|d| *d != entry);
        settings.recent.insert(0, entry);
        settings.recent.truncate(MAX_RECENT);
        let _ = self.save_settings(&settings);
    }

    fn forget(&self, dir: &Path, replacement: Option<&Path>) {
        let mut settings = self.settings();
        let entry = dir.display().to_string();
        for list in [&mut settings.recent, &mut settings.linked] {
            match replacement {
                Some(new) => {
                    for d in list.iter_mut() {
                        if *d == entry {
                            *d = new.display().to_string();
                        }
                    }
                }
                None => list.retain(|d| *d != entry),
            }
        }
        // A renamed project may land on a path that is already listed (a stale entry of a project
        // that had this name before): keep each folder once.
        let mut seen = std::collections::HashSet::new();
        settings.recent.retain(|d| seen.insert(d.clone()));
        let mut seen = std::collections::HashSet::new();
        settings.linked.retain(|d| seen.insert(d.clone()));
        let _ = self.save_settings(&settings);
    }

    /// Saves the timeline (atomically) and brings `project.json` and the thumbnail up to date.
    #[cfg(test)]
    pub fn save(&self, dir: &str, timeline_json: &str) -> Result<ProjectSummary, String> {
        self.save_with_ids(dir, timeline_json).map(|s| s.project)
    }

    /// The text of a project timeline with every path that names a file of the project's media
    /// list written as `asset:<id>` (same meaning; formatting kept where it can be). Text that is
    /// not JSON, or a project whose list cannot be read or written, is returned as it is.
    pub fn with_ids(&self, dir: &Path, timeline_json: &str) -> (String, usize) {
        if serde_json::from_str::<Value>(timeline_json).is_err() {
            return (timeline_json.to_string(), 0);
        }
        let Ok(manifest) = self.project_manifest(dir) else { return (timeline_json.to_string(), 0) };
        let index = manifest.index(Some(dir));
        vimmer_dsl::media_ref::rewrite_json_text(timeline_json, &|v| vimmer_dsl::media_ref::json_paths_to_ids(v, &index))
            .unwrap_or_else(|_| (timeline_json.to_string(), 0))
    }

    /// [`Self::save`], saying what was written: files of the project are named by id in the
    /// saved timeline (P1 stage 3: an older project's paths become ids on its first save).
    pub fn save_with_ids(&self, dir: &str, timeline_json: &str) -> Result<SavedProject, String> {
        let dir = self.project(dir)?;
        let (timeline_json, converted) = self.with_ids(&dir, timeline_json);
        let timeline_json = timeline_json.as_str();
        write_atomic(&dir.join(TIMELINE_FILE), timeline_json.as_bytes())?;
        let mut meta = read_meta(&dir)?;
        meta.updated_ms = now_ms();
        if let Some((duration_ms, orientation)) = timeline_facts(timeline_json) {
            meta.duration_ms = duration_ms;
            meta.orientation = orientation.into();
        }
        write_meta(&dir, &meta)?;
        let project = self.touch_thumbnail(&dir)?;
        Ok(SavedProject { project, timeline_json: timeline_json.to_string(), converted })
    }

    /// Renames the project and its folder.
    pub fn rename(&self, dir: &str, name: &str) -> Result<ProjectSummary, String> {
        let dir = self.project(dir)?;
        let display = name.trim();
        if display.is_empty() {
            return Err("The name is empty.".into());
        }
        let mut meta = read_meta(&dir)?;
        let folder = sanitize_name(display);
        let mut target = dir.clone();
        if dir.file_name().and_then(|n| n.to_str()) != Some(folder.as_str()) {
            let root = dir.parent().ok_or("The project has no parent folder.")?;
            let wanted = root.join(&folder);
            // A change of letter case only is the same folder on the default macOS file system.
            let same_folder = wanted.exists() && wanted.canonicalize().ok().as_deref() == Some(dir.as_path());
            if wanted.exists() && !same_folder {
                return Err(format!("A project named \"{folder}\" already exists."));
            }
            fs::rename(&dir, &wanted).map_err(|e| format!("Could not rename {}: {e}", dir.display()))?;
            target = wanted.canonicalize().unwrap_or(wanted);
            self.forget(&dir, Some(&target));
        }
        meta.name = display.to_string();
        meta.updated_ms = now_ms();
        write_meta(&target, &meta)?;
        Ok(summary(&target, &meta))
    }

    /// A copy of the project (timeline, assets, source) without its renders.
    /// The copy goes into the projects root, also for a project opened from another folder.
    pub fn duplicate(&self, dir: &str) -> Result<ProjectSummary, String> {
        let name = read_meta(&self.project(dir)?)?.name;
        self.duplicate_as(dir, &format!("{name} copy"))
    }

    /// [`Studio::duplicate`] under a name (a number is added when it is taken).
    pub fn duplicate_as(&self, dir: &str, name: &str) -> Result<ProjectSummary, String> {
        let dir = self.project(dir)?;
        let mut meta = read_meta(&dir)?;
        let root = self.root();
        fs::create_dir_all(&root).map_err(|e| format!("Could not create {}: {e}", root.display()))?;
        let root = root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
        let target = unique_dir(&root, &sanitize_name(name));
        copy_dir(&dir, &target, &[RENDERS_DIR, crate::history::HISTORY_DIR]).map_err(|e| format!("Could not copy {}: {e}", dir.display()))?;
        fs::create_dir_all(target.join(RENDERS_DIR)).map_err(|e| e.to_string())?;
        let now = now_ms();
        meta.id = new_id();
        meta.name = target.file_name().and_then(|n| n.to_str()).unwrap_or(name).to_string();
        meta.created_ms = now;
        meta.updated_ms = now;
        meta.renders.clear();
        write_meta(&target, &meta)?;
        self.touch_thumbnail(&target)
    }

    /// Moves the whole project folder to the Trash.
    pub fn trash_project(&self, dir: &str) -> Result<(), String> {
        let dir = self.project(dir)?;
        (self.trash)(&dir)?;
        self.forget(&dir, None);
        Ok(())
    }

    /// Makes a project from a timeline file. Every file the timeline names is copied into the
    /// project at the same relative path (from next to the timeline first, then from the public
    /// folder); then the project's files are registered and the timeline names them by id (files
    /// it named by id in a project of its own are first given their paths there). The shipped
    /// music library stays where it is.
    pub fn import_timeline(&self, path: &str) -> Result<ImportedProject, String> {
        let file = Path::new(path);
        let raw = fs::read_to_string(file).map_err(|e| format!("Could not read {path}: {e}"))?;
        let mut value: Value = serde_json::from_str(&raw).map_err(|e| format!("{path} is not JSON: {e}"))?;
        // A timeline of another project names its files by id: by path from here on.
        let source_folder = file.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let raw = if vimmer_dsl::media_ref::json_has_asset_refs(&value) {
            let index = match vimmer_media::read_manifest(source_folder) {
                vimmer_media::ManifestRead::Read(m) => Some(m.index(None)),
                _ => None,
            };
            let (text, _) = vimmer_dsl::media_ref::rewrite_json_text(&raw, &|v| {
                vimmer_dsl::media_ref::json_ids_to_paths(v, index.as_ref()).0
            })
            .map_err(|e| format!("{path} is not JSON: {e}"))?;
            value = serde_json::from_str(&text).map_err(|e| format!("{path} is not JSON: {e}"))?;
            text
        } else {
            raw
        };
        serde_json::from_value::<vimmer_dsl::VideoTimeline>(value.clone())
            .map_err(|e| format!("{path} is not a timeline: {e}"))?;
        let folder = file.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("Imported");
        let name = if stem == "timeline" {
            folder.file_name().and_then(|n| n.to_str()).unwrap_or(stem).to_string()
        } else {
            stem.trim_end_matches(".timeline").to_string()
        };
        let lang = fs::read_to_string(folder.join(PROJECT_FILE))
            .ok()
            .and_then(|s| serde_json::from_str::<ProjectMeta>(&s).ok())
            .and_then(|m| m.lang);

        let wanted = local_assets(&mut value);
        let others = self.list();
        let dir = self.create_with(&name, &raw, lang.as_deref(), "imported", Some(path))?;
        let files_dir = export_files_dir(file);
        let mut copied = Vec::new();
        let mut missing = Vec::new();
        let mut borrowed = Vec::new();
        for rel in wanted {
            let inside = stays_inside(&rel);
            let local = folder.join(&rel);
            let exported = files_dir.join(&rel);
            let source = if local.is_file() {
                local
            } else if inside && exported.is_file() {
                exported
            } else if rel.starts_with(MUSIC_LIBRARY_PREFIX) {
                continue;
            } else if self.public_dir.join(&rel).is_file() {
                self.public_dir.join(&rel)
            } else if let Some((from, project)) = inside.then(|| find_in_projects(&others, &rel)).flatten() {
                borrowed.push(BorrowedFile { path: rel.clone(), project });
                from
            } else {
                missing.push(rel);
                continue;
            };
            if !inside {
                // `../x.png` cannot keep its place inside the project; it stays a missing file.
                missing.push(rel);
                continue;
            }
            let target = dir.join(&rel);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("Could not create {}: {e}", parent.display()))?;
            }
            fs::copy(&source, &target).map_err(|e| format!("Could not copy {}: {e}", source.display()))?;
            copied.push(rel);
        }
        let (named, converted) = self.with_ids(&dir, &raw);
        if converted > 0 {
            write_atomic(&dir.join(TIMELINE_FILE), named.as_bytes())?;
        }
        let project = self.touch_thumbnail(&dir)?;
        Ok(ImportedProject { project, copied, missing, borrowed })
    }

    /// "Save as" from a project: writes the timeline to `path` and copies the project files it
    /// names (recordings, voice-over, images, …) into the `-files` folder next to it, so the
    /// export can be imported again, on this Mac or another, with its files.
    pub fn export_timeline(&self, dir: &str, path: &str, contents: &str) -> Result<ExportedTimeline, String> {
        let dir = self.project(dir)?;
        let target = Path::new(path);
        serde_json::from_str::<Value>(contents).map_err(|e| format!("The timeline is not JSON: {e}"))?;
        // Outside the project there is no media list: files are named by their current paths
        // (the `-files` folder below keeps them at those paths).
        let index = crate::paths::project_index(&dir);
        let (contents, _) = vimmer_dsl::media_ref::rewrite_json_text(contents, &|v| {
            vimmer_dsl::media_ref::json_ids_to_paths(v, index.as_ref()).0
        })
        .map_err(|e| format!("The timeline is not JSON: {e}"))?;
        let contents = contents.as_str();
        let mut value: Value = serde_json::from_str(contents).map_err(|e| format!("The timeline is not JSON: {e}"))?;
        write_atomic(target, contents.as_bytes())?;
        let files_dir = export_files_dir(target);
        let mut copied = Vec::new();
        let mut missing = Vec::new();
        for rel in local_assets(&mut value) {
            let source = dir.join(&rel);
            if !stays_inside(&rel) || !source.is_file() {
                // Library music and other public files stay where the app finds them on import.
                if !rel.starts_with(MUSIC_LIBRARY_PREFIX) && !self.public_dir.join(&rel).is_file() {
                    missing.push(rel);
                }
                continue;
            }
            let to = files_dir.join(&rel);
            if to.canonicalize().ok() == source.canonicalize().ok() {
                continue; // saved over the project itself
            }
            if !same_file_bytes(&source, &to) {
                if let Some(parent) = to.parent() {
                    fs::create_dir_all(parent).map_err(|e| format!("Could not create {}: {e}", parent.display()))?;
                }
                fs::copy(&source, &to).map_err(|e| format!("Could not copy {}: {e}", source.display()))?;
            }
            copied.push(rel);
        }
        Ok(ExportedTimeline {
            path: path.to_string(),
            files_dir: (!copied.is_empty()).then(|| files_dir.display().to_string()),
            copied,
            missing,
        })
    }

    /// Refreshes the thumbnail when what it should show has changed, and returns the summary.
    pub fn touch_thumbnail(&self, dir: &Path) -> Result<ProjectSummary, String> {
        let mut meta = read_meta(dir)?;
        if crate::renders::refresh_thumbnail(self, dir, &mut meta) {
            write_meta(dir, &meta)?;
        }
        Ok(summary(dir, &meta))
    }
}

/// A file an imported timeline names but that did not come with it, looked up in the other
/// projects: those whose own timeline names the same path and have the file. Used only when every
/// such project has the same bytes (recordings are numbered per project, so `voiceover-1.wav` may
/// be a different take elsewhere); returns the file and the project's name.
fn find_in_projects(projects: &[ProjectSummary], rel: &str) -> Option<(PathBuf, String)> {
    let mut found: Vec<(PathBuf, String)> = Vec::new();
    for p in projects {
        let dir = Path::new(&p.dir);
        let file = dir.join(rel);
        if !file.is_file() {
            continue;
        }
        let names = fs::read_to_string(dir.join(TIMELINE_FILE))
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .is_some_and(|mut v| {
                crate::paths::ids_to_paths(Some(dir), &mut v);
                local_assets(&mut v).iter().any(|r| r == rel)
            });
        if names {
            found.push((file, p.name.clone()));
        }
    }
    let (first, rest) = found.split_first()?;
    rest.iter().all(|(f, _)| same_file_bytes(&first.0, f)).then(|| first.clone())
}

/// Moves a file or folder to the Trash: `/usr/bin/trash` (macOS 15 and later), else Finder.
pub fn move_to_trash(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("{} does not exist", path.display()));
    }
    #[cfg(windows)]
    {
        crate::platform::recycle(path)
    }
    #[cfg(not(windows))]
    {
        mac_trash(path)
    }
}

/// `/usr/bin/trash` (macOS 15 and later), else Finder.
#[cfg(not(windows))]
fn mac_trash(path: &Path) -> Result<(), String> {
    if Path::new("/usr/bin/trash").is_file() {
        let done = Command::new("/usr/bin/trash").arg(path).output();
        if done.as_ref().is_ok_and(|o| o.status.success()) && !path.exists() {
            return Ok(());
        }
    }
    let script = "on run argv\ntell application \"Finder\" to delete (POSIX file (item 1 of argv) as alias)\nend run";
    let out = Command::new("/usr/bin/osascript")
        .args(["-e", script])
        .arg(path)
        .output()
        .map_err(|e| format!("Could not move {} to the Trash: {e}", path.display()))?;
    if out.status.success() && !path.exists() {
        Ok(())
    } else {
        Err(format!(
            "Could not move {} to the Trash: {}",
            path.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// The studio for the running app.
pub fn studio(app: &AppHandle) -> Result<Studio, String> {
    let config = app.path().app_config_dir().map_err(|e| format!("No settings folder: {e}"))?;
    let home = app.path().home_dir().map_err(|e| format!("No home folder: {e}"))?;
    let studio = Studio {
        settings_file: config.join("studio.json"),
        public_dir: crate::assets::public_dir(),
        ffmpeg: crate::prefs::ffmpeg(),
        home,
        trash: Arc::new(move_to_trash),
    };
    // Template ids of the user's own templates resolve in the projects folder chosen now.
    crate::my_templates::set_user_root(crate::my_templates::root_of(&studio));
    Ok(studio)
}

/// Lets the webview load thumbnails, assets and renders of the projects root and of the project
/// folders opened from elsewhere.
pub fn allow_root(app: &AppHandle) {
    if let Ok(studio) = studio(app) {
        let _ = app.asset_protocol_scope().allow_directory(studio.root(), true);
        for dir in studio.linked() {
            let _ = app.asset_protocol_scope().allow_directory(dir, true);
        }
    }
}

/// Runs file work off the main thread.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|e| format!("The task stopped: {e}"))?
}

#[tauri::command]
pub async fn studio_settings(app: AppHandle) -> Result<SettingsView, String> {
    let studio = studio(&app)?;
    blocking(move || Ok(studio.settings_view())).await
}

#[tauri::command]
pub async fn set_projects_root(app: AppHandle, root: String) -> Result<SettingsView, String> {
    let studio = studio(&app)?;
    let view = blocking(move || {
        studio.set_root(&root)?;
        Ok(studio.settings_view())
    })
    .await?;
    allow_root(&app);
    Ok(view)
}

#[tauri::command]
pub async fn list_projects(app: AppHandle) -> Result<Vec<ProjectSummary>, String> {
    let studio = studio(&app)?;
    blocking(move || Ok(studio.list())).await
}

#[tauri::command]
pub async fn create_project(
    app: AppHandle,
    name: String,
    lang: Option<String>,
    orientation: String,
) -> Result<ProjectSummary, String> {
    let studio = studio(&app)?;
    let engine = crate::prefs::new_project_engine();
    let made = blocking(move || studio.create_with_engine(&name, lang.as_deref(), &orientation, engine.as_deref())).await?;
    allow_root(&app);
    Ok(made)
}

#[tauri::command]
pub async fn open_project(app: AppHandle, dir: String) -> Result<OpenedProject, String> {
    let studio = studio(&app)?;
    blocking(move || studio.open(&dir)).await
}

/// "Open folder": opens a project folder anywhere (see [`Studio::open_folder`]).
#[tauri::command]
pub async fn open_project_folder(app: AppHandle, path: String) -> Result<OpenedProject, String> {
    let studio = studio(&app)?;
    let opened = blocking(move || studio.open_folder(&path)).await?;
    // Its files (thumbnail, assets, renders) load from the folder itself.
    let _ = app.asset_protocol_scope().allow_directory(&opened.project.dir, true);
    Ok(opened)
}

#[tauri::command]
pub async fn save_project(app: AppHandle, dir: String, timeline_json: String, kind: Option<crate::history::SaveKind>) -> Result<SavedProject, String> {
    let studio = studio(&app)?;
    blocking(move || {
        // A project without history yet: what it holds now becomes its first version, so the first
        // save (often an automatic one) does not replace the only copy of the state it was opened in.
        if let Ok(project) = studio.project(&dir) {
            if let Ok(current) = fs::read_to_string(project.join(TIMELINE_FILE)) {
                crate::history::keep_first(&project, &current);
            }
        }
        let saved = studio.save_with_ids(&dir, &timeline_json)?;
        // Every save is also a version the editor can go back to (history.rs; never fails the save).
        crate::history::record(&studio.project(&dir)?, &saved.timeline_json, kind.unwrap_or(crate::history::SaveKind::Manual));
        Ok(saved)
    })
    .await
}

#[tauri::command]
pub async fn rename_project(app: AppHandle, dir: String, name: String) -> Result<ProjectSummary, String> {
    let studio = studio(&app)?;
    blocking(move || studio.rename(&dir, &name)).await
}

#[tauri::command]
pub async fn duplicate_project(app: AppHandle, dir: String) -> Result<ProjectSummary, String> {
    let studio = studio(&app)?;
    blocking(move || studio.duplicate(&dir)).await
}

#[tauri::command]
pub async fn export_timeline(app: AppHandle, dir: String, path: String, contents: String) -> Result<ExportedTimeline, String> {
    let studio = studio(&app)?;
    blocking(move || studio.export_timeline(&dir, &path, &contents)).await
}

#[tauri::command]
pub async fn trash_project(app: AppHandle, dir: String) -> Result<(), String> {
    let studio = studio(&app)?;
    blocking(move || studio.trash_project(&dir)).await
}

#[tauri::command]
pub async fn import_timeline(app: AppHandle, path: String) -> Result<ImportedProject, String> {
    let studio = studio(&app)?;
    let made = blocking(move || studio.import_timeline(&path)).await?;
    allow_root(&app);
    Ok(made)
}

/// Shows a project folder, or a file inside the projects root, in Finder.
#[tauri::command]
pub async fn reveal_path(app: AppHandle, path: String) -> Result<(), String> {
    let studio = studio(&app)?;
    blocking(move || {
        let root = studio.root().canonicalize().map_err(|e| e.to_string())?;
        let target = Path::new(&path).canonicalize().map_err(|_| format!("{path} does not exist"))?;
        if !target.starts_with(&root) && !studio.linked().iter().any(|d| target.starts_with(d)) {
            return Err(format!("{path} is not inside {}", root.display()));
        }
        crate::platform::reveal(&target)?;
        Ok(())
    })
    .await
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A studio in a temp folder. "Trash" is a folder next to it, so nothing leaves the temp dir.
    pub(crate) struct Fixture {
        pub root: PathBuf,
        pub studio: Studio,
    }

    impl Fixture {
        pub(crate) fn new(name: &str) -> Self {
            let base = std::env::temp_dir().join(format!("vimmer-studio-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&base);
            fs::create_dir_all(base.join("public")).unwrap();
            fs::create_dir_all(base.join("trash")).unwrap();
            let base = base.canonicalize().unwrap();
            let trash_dir = base.join("trash");
            let studio = Studio {
                settings_file: base.join("config/studio.json"),
                public_dir: base.join("public"),
                ffmpeg: crate::render::find_in_path("ffmpeg", &crate::render::user_path()),
                home: base.join("home"),
                trash: Arc::new(move |p: &Path| {
                    let name = p.file_name().ok_or("no name")?;
                    fs::rename(p, unique_dir(&trash_dir, &name.to_string_lossy())).map_err(|e| e.to_string())
                }),
            };
            Self { root: base, studio }
        }

        pub(crate) fn trashed(&self) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(self.root.join("trash"))
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn the_default_root_is_documents_vimmer_and_can_be_changed() {
        let fx = Fixture::new("root");
        assert_eq!(fx.studio.root(), fx.root.join("home/Documents/Vimmer"));
        assert!(fx.studio.settings_view().is_default);
        assert!(fx.studio.list().is_empty(), "a missing root lists nothing");
        assert!(!fx.studio.root().exists(), "listing does not create the root");
        assert!(fx.studio.set_root("relative/path").is_err());
        let other = fx.root.join("elsewhere");
        fx.studio.set_root(&other.display().to_string()).unwrap();
        assert_eq!(fx.studio.root(), other);
        assert!(other.is_dir());
        assert!(!fx.studio.settings_view().is_default);
        fx.studio.set_root(&fx.studio.default_root().display().to_string()).unwrap();
        assert_eq!(fx.studio.settings().root, None);
    }

    #[test]
    fn names_become_safe_folder_names() {
        assert_eq!(sanitize_name("  My / Video: one  "), "My Video one");
        assert_eq!(sanitize_name("..hidden"), "hidden");
        assert_eq!(sanitize_name("西安 钟楼"), "西安 钟楼");
        assert_eq!(sanitize_name(" /: "), "Untitled");
        assert_eq!(sanitize_name(&"x".repeat(200)).chars().count(), 80);
    }

    #[test]
    fn create_list_open_save_round_trip() {
        let fx = Fixture::new("create");
        let made = fx.studio.create("Demo", Some("en"), "portrait").unwrap();
        assert_eq!(made.name, "Demo");
        assert_eq!(made.orientation, "portrait");
        assert_eq!(made.duration_ms, 4000);
        assert_eq!(made.origin, "blank");
        let dir = PathBuf::from(&made.dir);
        assert_eq!(dir, fx.studio.root().canonicalize().unwrap().join("Demo"));
        assert!(dir.join("assets").is_dir() && dir.join("renders").is_dir());
        // The blank timeline is one the scheduler accepts.
        let raw = fs::read_to_string(dir.join(TIMELINE_FILE)).unwrap();
        let timeline: vimmer_dsl::VideoTimeline = serde_json::from_str(&raw).unwrap();
        vimmer_dsl::validate(&timeline).unwrap();
        assert_eq!((timeline.resolution.width, timeline.resolution.height), (1080, 1920));

        // The same name again gets its own folder and says so.
        let second = fx.studio.create("Demo", None, "landscape").unwrap();
        assert_eq!(second.name, "Demo 2");
        assert_eq!(fx.studio.list().len(), 2);

        let opened = fx.studio.open(&made.dir).unwrap();
        assert_eq!(opened.timeline_json, raw);
        assert_eq!(fx.studio.settings().recent, vec![made.dir.clone()]);

        let longer = raw.replace("4000", "9000").replace("1080", "X").replace("1920", "1080").replace("X", "1920");
        let saved = fx.studio.save(&made.dir, &longer).unwrap();
        assert_eq!(saved.duration_ms, 9000);
        assert_eq!(saved.orientation, "landscape");
        assert!(saved.updated_ms >= made.updated_ms);
        assert_eq!(fs::read_to_string(dir.join(TIMELINE_FILE)).unwrap(), longer);
        // No temp files are left behind.
        let names: Vec<String> =
            fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert!(names.iter().all(|n| !n.contains(".tmp")), "{names:?}");
        // A half-typed document is still saved; the facts keep their last good values.
        let kept = fx.studio.save(&made.dir, "{ not json").unwrap();
        assert_eq!(kept.duration_ms, 9000);
        assert_eq!(fx.studio.list()[0].dir, made.dir, "most recently changed first");
    }

    #[test]
    fn commands_only_reach_projects_inside_the_root() {
        let fx = Fixture::new("guard");
        let made = fx.studio.create("Inside", None, "landscape").unwrap();
        let outside = fx.root.join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::copy(Path::new(&made.dir).join(PROJECT_FILE), outside.join(PROJECT_FILE)).unwrap();
        for bad in [outside.display().to_string(), fx.studio.root().display().to_string(), "/".into(), format!("{}/assets", made.dir)] {
            assert!(fx.studio.project(&bad).is_err(), "{bad}");
            assert!(fx.studio.trash_project(&bad).is_err(), "{bad}");
            assert!(fx.studio.save(&bad, "{}").is_err(), "{bad}");
        }
        assert!(outside.join(PROJECT_FILE).is_file());
        assert!(fx.studio.project(&made.dir).is_ok());
    }

    #[test]
    fn rename_moves_the_folder_and_refuses_a_taken_name() {
        let fx = Fixture::new("rename");
        let a = fx.studio.create("First", None, "landscape").unwrap();
        fx.studio.create("Second", None, "landscape").unwrap();
        fx.studio.open(&a.dir).unwrap();
        fs::write(Path::new(&a.dir).join("assets/pic.png"), b"png").unwrap();

        assert!(fx.studio.rename(&a.dir, "  ").is_err());
        assert!(fx.studio.rename(&a.dir, "Second").unwrap_err().contains("already exists"));
        let renamed = fx.studio.rename(&a.dir, "Intro: take 2").unwrap();
        assert_eq!(renamed.name, "Intro: take 2");
        assert!(renamed.dir.ends_with("/Intro take 2"), "{}", renamed.dir);
        assert!(!Path::new(&a.dir).exists());
        assert_eq!(fs::read(Path::new(&renamed.dir).join("assets/pic.png")).unwrap(), b"png");
        assert_eq!(fx.studio.settings().recent, vec![renamed.dir.clone()], "recents follow the rename");
        // A stale entry with the name a project is renamed to does not make a double.
        let c = fx.studio.create("Third", None, "landscape").unwrap();
        fx.studio.open(&c.dir).unwrap();
        let mut settings = fx.studio.settings();
        settings.recent.push(format!("{}/Fourth", fx.studio.root().canonicalize().unwrap().display()));
        fx.studio.save_settings(&settings).unwrap();
        let fourth = fx.studio.rename(&c.dir, "Fourth").unwrap();
        assert_eq!(fx.studio.settings().recent, vec![fourth.dir.clone(), renamed.dir.clone()]);
        // Same folder, new display name.
        let again = fx.studio.rename(&renamed.dir, "Intro/take 2").unwrap();
        assert_eq!(again.dir, renamed.dir);
        assert_eq!(again.name, "Intro/take 2");
    }

    #[test]
    fn duplicate_copies_everything_but_the_renders() {
        let fx = Fixture::new("duplicate");
        let a = fx.studio.create("Film", Some("ja"), "landscape").unwrap();
        let dir = Path::new(&a.dir);
        fs::create_dir_all(dir.join("assets/nested")).unwrap();
        fs::write(dir.join("assets/nested/pic.png"), b"png").unwrap();
        fs::create_dir_all(dir.join("source")).unwrap();
        fs::write(dir.join("source/input.txt"), "text").unwrap();
        fs::write(dir.join("renders/one.mp4"), b"video").unwrap();
        let mut meta = read_meta(dir).unwrap();
        meta.renders.push(RenderRecord {
            id: "r1".into(),
            file: "renders/one.mp4".into(),
            finished_ms: 1,
            bytes: 5,
            duration_ms: 1000,
            options: Value::Null,
            imported: false,
        });
        write_meta(dir, &meta).unwrap();

        let copy = fx.studio.duplicate(&a.dir).unwrap();
        assert_eq!(copy.name, "Film copy");
        assert_eq!(copy.renders, 0);
        assert_eq!(copy.lang.as_deref(), Some("ja"));
        let copied = Path::new(&copy.dir);
        assert_eq!(fs::read(copied.join("assets/nested/pic.png")).unwrap(), b"png");
        assert_eq!(fs::read_to_string(copied.join("source/input.txt")).unwrap(), "text");
        assert!(copied.join("renders").is_dir());
        assert!(!copied.join("renders/one.mp4").exists());
        assert_ne!(read_meta(copied).unwrap().id, meta.id);
        assert_eq!(fx.studio.duplicate(&a.dir).unwrap().name, "Film copy 2");
        assert_eq!(read_meta(dir).unwrap().renders.len(), 1, "the original keeps its history");
    }

    #[test]
    fn delete_moves_the_project_to_the_trash() {
        let fx = Fixture::new("trash");
        let a = fx.studio.create("Gone", None, "landscape").unwrap();
        fx.studio.open(&a.dir).unwrap();
        fs::write(Path::new(&a.dir).join("assets/pic.png"), b"png").unwrap();
        fx.studio.trash_project(&a.dir).unwrap();
        assert!(!Path::new(&a.dir).exists());
        assert_eq!(fx.trashed(), ["Gone"]);
        assert_eq!(
            fs::read(fx.root.join("trash/Gone/assets/pic.png")).unwrap(),
            b"png",
            "the files are moved, not removed"
        );
        assert!(fx.studio.list().is_empty());
        assert!(fx.studio.settings().recent.is_empty());
    }

    #[test]
    fn saving_names_project_files_by_id_and_save_as_names_them_by_path() {
        let fx = Fixture::new("save-ids");
        let made = fx.studio.create("P", None, "landscape").unwrap();
        let dir = PathBuf::from(&made.dir);
        fs::write(dir.join("assets/pic.png"), b"pic").unwrap();
        let old = "{\n  \"fps\": 30,\n  \"resolution\": {\"width\": 1920, \"height\": 1080},\n  \"scenes\": [{\"id\": \"a\", \"duration_ms\": 1000, \"image\": \"assets/pic.png\"}],\n  \"music\": {\"source\": \"assets/music/library/calm.mp3\"}\n}\n";
        // Opening does not touch the document.
        fs::write(dir.join(TIMELINE_FILE), old).unwrap();
        assert_eq!(fx.studio.open(&made.dir).unwrap().timeline_json, old);
        assert_eq!(fs::read_to_string(dir.join(TIMELINE_FILE)).unwrap(), old);

        let saved = fx.studio.save_with_ids(&made.dir, old).unwrap();
        assert_eq!(saved.converted, 1, "the project file; the library track keeps its path");
        let vimmer_media::ManifestRead::Read(m) = vimmer_media::read_manifest(&dir) else { panic!() };
        let id = m.assets.iter().find(|e| e.path == "assets/pic.png").unwrap().id.clone();
        let with_id = old.replace("assets/pic.png", &format!("asset:{id}"));
        assert_eq!(saved.timeline_json, with_id, "formatting kept");
        assert_eq!(fs::read_to_string(dir.join(TIMELINE_FILE)).unwrap(), with_id);
        let again = fx.studio.save_with_ids(&made.dir, &with_id).unwrap();
        assert_eq!((again.converted, again.timeline_json.as_str()), (0, with_id.as_str()));

        // Save as: outside the project the file is named by its path (and carried along).
        let out = fx.root.join("out/v1.json");
        fs::create_dir_all(out.parent().unwrap()).unwrap();
        let exported = fx.studio.export_timeline(&made.dir, &out.display().to_string(), &with_id).unwrap();
        assert_eq!(fs::read_to_string(&out).unwrap(), old);
        assert_eq!(exported.copied, ["assets/pic.png"]);
        // Imported again: a new project, its own ids.
        let back = fx.studio.import_timeline(&out.display().to_string()).unwrap();
        let stored = fs::read_to_string(Path::new(&back.project.dir).join(TIMELINE_FILE)).unwrap();
        assert!(stored.contains("\"image\": \"asset:m_"), "{stored}");
    }

    #[test]
    fn importing_a_timeline_copies_what_it_names_and_keeps_the_document() {
        let fx = Fixture::new("import");
        let old = fx.root.join("old");
        fs::create_dir_all(old.join("assets")).unwrap();
        fs::create_dir_all(fx.studio.public_dir.join("assets/music/library")).unwrap();
        fs::create_dir_all(fx.studio.public_dir.join("generated/illustrations")).unwrap();
        fs::write(old.join("assets/pic.png"), b"next to the timeline").unwrap();
        fs::write(fx.studio.public_dir.join("assets/pic.png"), b"public").unwrap();
        fs::write(fx.studio.public_dir.join("assets/logo.png"), b"logo").unwrap();
        fs::write(fx.studio.public_dir.join("assets/music/library/calm.mp3"), b"music").unwrap();
        fs::write(fx.studio.public_dir.join("generated/illustrations/a.png"), b"drawn").unwrap();
        let raw = r#"{ "fps": 30, "resolution": {"width": 1920, "height": 1080},
  "scenes": [
    {"id": "a", "duration_ms": 2000, "image": "assets/pic.png"},
    {"id": "b", "duration_ms": 3000, "image": "generated/illustrations/a.png"},
    {"id": "c", "duration_ms": 1000, "image": "assets/nowhere.png"},
    {"id": "d", "duration_ms": 1000, "image": "https://example.com/x.png"}
  ],
  "music": {"source": "assets/music/library/calm.mp3"},
  "brand": {"logo": {"src": "assets/logo.png"}} }"#;
        let file = old.join("my-video.timeline.json");
        fs::write(&file, raw).unwrap();

        let got = fx.studio.import_timeline(&file.display().to_string()).unwrap();
        assert_eq!(got.project.name, "my-video");
        assert_eq!(got.project.origin, "imported");
        assert_eq!(got.project.duration_ms, 7000);
        assert_eq!(got.copied, ["assets/pic.png", "generated/illustrations/a.png", "assets/logo.png"]);
        assert_eq!(got.missing, ["assets/nowhere.png"]);
        let dir = Path::new(&got.project.dir);
        // The files copied into the project are named by id; everything else stays byte for byte.
        let stored = fs::read_to_string(dir.join(TIMELINE_FILE)).unwrap();
        let vimmer_media::ManifestRead::Read(manifest) = vimmer_media::read_manifest(dir) else { panic!("no media list") };
        let id = |p: &str| format!("asset:{}", manifest.assets.iter().find(|e| e.path == p).unwrap().id);
        let mut expected = raw.to_string();
        for p in ["assets/pic.png", "generated/illustrations/a.png", "assets/logo.png"] {
            expected = expected.replace(&format!("\"{p}\""), &format!("\"{}\"", id(p)));
        }
        assert_eq!(stored, expected, "only the copied files' references change, in place");
        let mut back: Value = serde_json::from_str(&stored).unwrap();
        crate::paths::ids_to_paths(Some(dir), &mut back);
        assert_eq!(back, serde_json::from_str::<Value>(raw).unwrap(), "the same files");
        assert_eq!(fs::read(dir.join("assets/pic.png")).unwrap(), b"next to the timeline");
        assert_eq!(fs::read(dir.join("generated/illustrations/a.png")).unwrap(), b"drawn");
        assert!(!dir.join("assets/music").exists(), "library tracks stay in the public folder");
        assert_eq!(read_meta(dir).unwrap().imported_from.as_deref(), Some(file.display().to_string().as_str()));
        // Nothing was taken away from the old places.
        assert!(old.join("assets/pic.png").is_file() && file.is_file());
        assert!(fx.studio.public_dir.join("assets/logo.png").is_file());

        fs::write(old.join("notes.json"), r#"{"hello": 1}"#).unwrap();
        let err = fx.studio.import_timeline(&old.join("notes.json").display().to_string()).unwrap_err();
        assert!(err.contains("not a timeline"), "{err}");
        assert_eq!(fx.studio.list().len(), 1, "a failed import leaves no project");
    }

    const VO_TIMELINE: &str = r#"{ "fps": 30, "resolution": {"width": 1920, "height": 1080},
  "scenes": [
    {"id": "intro", "duration_ms": 2000, "image": "assets/pic.png", "audio": {"source": "assets/recordings/intro-1.wav", "offset_ms": 0}}
  ],
  "voiceover": [{"id": "vo1", "source": "assets/recordings/voiceover-1.wav", "start_ms": 0}],
  "music": {"source": "assets/music/library/calm.mp3"} }"#;

    /// A project with the files VO_TIMELINE names (voice-over, a scene recording, a picture).
    fn project_with_voiceover(fx: &Fixture, name: &str, take: &[u8]) -> PathBuf {
        let dir = fx.studio.create_with(name, VO_TIMELINE, None, "new", None).unwrap();
        fs::create_dir_all(dir.join("assets/recordings")).unwrap();
        fs::write(dir.join("assets/recordings/voiceover-1.wav"), take).unwrap();
        fs::write(dir.join("assets/recordings/intro-1.wav"), b"intro take").unwrap();
        fs::write(dir.join("assets/pic.png"), b"picture").unwrap();
        dir
    }

    #[test]
    fn save_as_from_a_project_carries_its_files_and_imports_with_them() {
        let fx = Fixture::new("export");
        fs::create_dir_all(fx.studio.public_dir.join("assets/music/library")).unwrap();
        fs::write(fx.studio.public_dir.join("assets/music/library/calm.mp3"), b"music").unwrap();
        let v04 = project_with_voiceover(&fx, "V04", b"the voice-over");
        let downloads = fx.root.join("Downloads");
        fs::create_dir_all(&downloads).unwrap();
        let json = downloads.join("v04timeline.json");

        let out = fx.studio.export_timeline(&v04.display().to_string(), &json.display().to_string(), VO_TIMELINE).unwrap();
        assert_eq!(out.copied, ["assets/pic.png", "assets/recordings/intro-1.wav", "assets/recordings/voiceover-1.wav"]);
        assert!(out.missing.is_empty(), "{:?}", out.missing);
        let files = downloads.join("v04timeline-files");
        assert_eq!(out.files_dir.as_deref(), Some(files.display().to_string().as_str()));
        assert_eq!(fs::read_to_string(&json).unwrap(), VO_TIMELINE);
        assert_eq!(fs::read(files.join("assets/recordings/voiceover-1.wav")).unwrap(), b"the voice-over");
        assert!(!files.join("assets/music").exists(), "library music stays in the app");
        assert!(!downloads.join("assets").exists(), "nothing is written loose next to the JSON");
        // Saving again over the same export is fine.
        fx.studio.export_timeline(&v04.display().to_string(), &json.display().to_string(), VO_TIMELINE).unwrap();

        // The project goes away: the export alone brings everything.
        fs::remove_dir_all(&v04).unwrap();
        let got = fx.studio.import_timeline(&json.display().to_string()).unwrap();
        assert_eq!(got.copied, ["assets/pic.png", "assets/recordings/intro-1.wav", "assets/recordings/voiceover-1.wav"]);
        assert!(got.missing.is_empty() && got.borrowed.is_empty(), "{got:?}");
        let dir = Path::new(&got.project.dir);
        assert_eq!(fs::read(dir.join("assets/recordings/voiceover-1.wav")).unwrap(), b"the voice-over");
    }

    #[test]
    fn importing_an_old_export_finds_its_files_in_the_project_it_came_from() {
        let fx = Fixture::new("borrow");
        project_with_voiceover(&fx, "V04", b"the voice-over");
        let downloads = fx.root.join("Downloads");
        fs::create_dir_all(&downloads).unwrap();
        // Written by the old "Save as": the JSON only.
        let json = downloads.join("v04timeline.json");
        fs::write(&json, VO_TIMELINE).unwrap();

        let got = fx.studio.import_timeline(&json.display().to_string()).unwrap();
        assert!(got.missing.is_empty(), "{:?}", got.missing);
        assert_eq!(got.borrowed.len(), 3);
        assert!(got.borrowed.contains(&BorrowedFile { path: "assets/recordings/voiceover-1.wav".into(), project: "V04".into() }));
        assert_eq!(fs::read(Path::new(&got.project.dir).join("assets/recordings/voiceover-1.wav")).unwrap(), b"the voice-over");

        // Two projects with a different voiceover-1.wav: which one is meant is unknown, so it is
        // reported missing rather than guessed. The files they share are still found.
        project_with_voiceover(&fx, "V05", b"another take");
        let got = fx.studio.import_timeline(&json.display().to_string()).unwrap();
        assert_eq!(got.missing, ["assets/recordings/voiceover-1.wav"]);
        assert_eq!(got.borrowed.len(), 2);

        // A project that only has a file of that name, without naming it, does not count.
        let fx = Fixture::new("borrow-unnamed");
        let other = fx.studio.create_with("Other", r#"{"fps":30,"resolution":{"width":1920,"height":1080},"scenes":[]}"#, None, "new", None).unwrap();
        fs::create_dir_all(other.join("assets/recordings")).unwrap();
        fs::write(other.join("assets/recordings/voiceover-1.wav"), b"unrelated").unwrap();
        let json = fx.root.join("v.json");
        fs::write(&json, VO_TIMELINE).unwrap();
        let got = fx.studio.import_timeline(&json.display().to_string()).unwrap();
        assert!(got.missing.contains(&"assets/recordings/voiceover-1.wav".to_string()), "{got:?}");
    }

    /// A folder as `vimmer template batch` writes it: `timeline.json` and its pictures, no project.json.
    fn cli_folder(base: &Path, name: &str) -> PathBuf {
        let dir = base.join("kinujo-auto/videos").join(name);
        fs::create_dir_all(dir.join("assets/rows")).unwrap();
        fs::write(dir.join("assets/rows/page-01.png"), b"png").unwrap();
        let timeline = r#"{"fps":30,"resolution":{"width":1080,"height":1920},"scenes":[{"id":"s1","duration_ms":3000,"text":"Hi","image":"assets/rows/page-01.png","motion":"static","audio":null}],"subtitles":[]}"#;
        fs::write(dir.join(TIMELINE_FILE), timeline).unwrap();
        dir
    }

    #[test]
    fn a_folder_outside_the_root_opens_in_place_and_stays_a_project() {
        let fx = Fixture::new("open-folder");
        let dir = cli_folder(&fx.root, "silk-dryer");
        let opened = fx.studio.open_folder(&dir.display().to_string()).unwrap();
        assert_eq!(opened.project.dir, dir.display().to_string());
        assert_eq!(opened.project.name, "silk-dryer");
        assert_eq!(opened.project.origin, "opened");
        assert_eq!(opened.project.orientation, "portrait");
        assert_eq!(opened.project.duration_ms, 3000);
        assert!(opened.timeline_json.contains("assets/rows/page-01.png"));
        // Nothing was copied: the folder itself is the project now.
        assert!(dir.join(PROJECT_FILE).is_file());
        assert!(!fx.studio.root().join("silk-dryer").exists());
        assert_eq!(fx.studio.settings().linked, [dir.display().to_string()]);

        // Every command that names a project reaches it, as one in the root.
        assert_eq!(fx.studio.project(&opened.project.dir).unwrap(), dir);
        assert!(fx.studio.list().iter().any(|p| p.dir == opened.project.dir));
        assert_eq!(fx.studio.settings_view().recent[0].dir, opened.project.dir);
        let assets = fx.studio.assets(&opened.project.dir, &opened.timeline_json).unwrap();
        assert!(assets.iter().any(|a| a.path == "assets/rows/page-01.png"), "{assets:?}");
        fx.studio.save(&opened.project.dir, &opened.timeline_json).unwrap();
        assert_eq!(fx.studio.open(&opened.project.dir).unwrap().project.name, "silk-dryer");

        // Opening it again keeps its project.json (and the one entry).
        let id = read_meta(&dir).unwrap().id;
        fx.studio.open_folder(&format!("{}/", dir.display())).unwrap();
        assert_eq!(read_meta(&dir).unwrap().id, id);
        assert_eq!(fx.studio.settings().linked.len(), 1);

        // A copy goes into the root; a rename follows the folder; the Trash forgets it.
        let copy = fx.studio.duplicate(&opened.project.dir).unwrap();
        assert_eq!(Path::new(&copy.dir).parent(), Some(fx.studio.root().canonicalize().unwrap().as_path()));
        let renamed = fx.studio.rename(&opened.project.dir, "Silk dryer").unwrap();
        assert_eq!(Path::new(&renamed.dir), dir.with_file_name("Silk dryer"));
        assert_eq!(fx.studio.settings().linked, [renamed.dir.clone()]);
        assert!(fx.studio.project(&renamed.dir).is_ok());
        fx.studio.trash_project(&renamed.dir).unwrap();
        assert!(fx.studio.settings().linked.is_empty());
    }

    #[test]
    fn a_folder_without_a_timeline_is_not_a_project() {
        let fx = Fixture::new("open-folder-bad");
        let plain = fx.root.join("Pictures");
        fs::create_dir_all(&plain).unwrap();
        let err = fx.studio.open_folder(&plain.display().to_string()).unwrap_err();
        assert!(err.contains("is not a Vimmer project") && err.contains("timeline.json"), "{err}");
        assert!(!plain.join(PROJECT_FILE).exists(), "nothing is written into a folder that is not a project");

        fs::write(plain.join(TIMELINE_FILE), r#"{"name":"some other app"}"#).unwrap();
        let err = fx.studio.open_folder(&plain.display().to_string()).unwrap_err();
        assert!(err.contains("not a Vimmer timeline"), "{err}");
        assert!(!plain.join(PROJECT_FILE).exists());

        let err = fx.studio.open_folder(&fx.root.join("nowhere").display().to_string()).unwrap_err();
        assert!(err.contains("does not exist"), "{err}");
        assert!(fx.studio.settings().linked.is_empty());
        // Still out of reach for every other command.
        assert!(fx.studio.project(&plain.display().to_string()).is_err());
    }

    #[test]
    fn opening_a_folder_of_the_root_is_opening_that_project() {
        let fx = Fixture::new("open-folder-root");
        let made = fx.studio.create("Demo", None, "landscape").unwrap();
        let opened = fx.studio.open_folder(&made.dir).unwrap();
        assert_eq!(opened.project.dir, made.dir);
        assert_eq!(opened.project.origin, "blank");
        assert!(fx.studio.settings().linked.is_empty());
        assert_eq!(fx.studio.list().len(), 1);
    }
}
