//! The media list of a project (`media.json`) and the background processing that makes each
//! file's preview files (proxy, sound, filmstrip, waveform) in `public/generated/media/<key>/`.
//! The files themselves are made by `vimmer_media::derive_media`; see `vimmer_media::media_cache`
//! and `docs/P1-接口约定.md`.
//!
//! Processing runs on its own threads, at most [`MAX_JOBS`] at a time, one job per content key
//! however often it is asked for. It starts when an import adds a file and when `media_manifest`
//! or `media_derived` find files not made yet; it is cancelled when the app exits. A failure is
//! remembered for the rest of the run: `media_manifest` does not ask again, an explicit
//! `media_derived` retries once. Each change of state is sent as a `media-progress` event.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use vimmer_media::{
    cache_dir, has_derived_files, quick_fingerprint, read_meta, FileFacts, Limits, ManifestEntry, ManifestRead,
    MediaError, Probed, PruneReport, AUDIO_FILE, MEDIA_CACHE_DIR, PROXY_FILE, STRIP_FILE, WAVE_FILE,
};

use crate::project_assets::{kind_of, media_files};
use crate::renders::modified_ms;
use crate::studio::{blocking, now_ms, studio, Studio};

/// The event sent when a file's processing changes state.
pub const PROGRESS_EVENT: &str = "media-progress";
/// Files processed at the same time.
pub const MAX_JOBS: usize = 2;
/// The P0 folder of clip sounds, now replaced by `audio.m4a` in the media cache.
pub const LEGACY_PREVIEW_AUDIO_DIR: &str = "generated/preview-audio";

/// Payload of [`PROGRESS_EVENT`].
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaProgress {
    pub key: String,
    /// Absolute path of the file being processed.
    pub file: String,
    /// `pending`, `ready` or `failed`.
    pub state: &'static str,
    /// 0..1.
    pub progress: f64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StripView {
    pub file: String,
    pub tiles: u32,
    pub tile_width: u32,
    pub tile_height: u32,
    pub interval_ms: u64,
}

/// The preview files of one media file (`MediaDerived` of the contract).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaDerived {
    /// `ready`, `pending`, `failed` or `none` (a kind without derived files).
    pub state: &'static str,
    pub error: Option<String>,
    pub proxy: Option<String>,
    pub audio: Option<String>,
    pub strip: Option<StripView>,
    pub wave: Option<String>,
}

impl MediaDerived {
    fn none() -> Self {
        Self { state: "none", error: None, proxy: None, audio: None, strip: None, wave: None }
    }
}

/// One entry of the project's media list with its preview files (`MediaAsset` of the contract).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaAsset {
    pub id: String,
    pub path: String,
    pub kind: String,
    pub key: String,
    pub bytes: u64,
    pub modified_ms: u64,
    pub duration_ms: Option<u64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub rotation: Option<u32>,
    pub fps: Option<f64>,
    pub has_audio: Option<bool>,
    pub hdr: Option<bool>,
    pub missing: bool,
    /// Absolute path.
    pub file: String,
    pub derived: MediaDerived,
}

// ---------------------------------------------------------------------------------------------
// The queue

/// Where a key stands in the queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Not queued, not running, not failed.
    Idle,
    Waiting,
    Running,
    Failed(String),
}

/// The queue's bookkeeping, without threads: what waits, what runs, what failed.
pub struct QueueState<J> {
    limit: usize,
    waiting: VecDeque<(String, J)>,
    running: HashSet<String>,
    failed: HashMap<String, String>,
    /// Keys already retried once after a failure.
    retried: HashSet<String>,
    closed: bool,
}

impl<J> QueueState<J> {
    pub fn new(limit: usize) -> Self {
        Self {
            limit: limit.max(1),
            waiting: VecDeque::new(),
            running: HashSet::new(),
            failed: HashMap::new(),
            retried: HashSet::new(),
            closed: false,
        }
    }

    pub fn status(&self, key: &str) -> Status {
        if self.running.contains(key) {
            Status::Running
        } else if self.waiting.iter().any(|(k, _)| k == key) {
            Status::Waiting
        } else if let Some(error) = self.failed.get(key) {
            Status::Failed(error.clone())
        } else {
            Status::Idle
        }
    }

    /// Queues `job` for `key` unless it waits or runs already. A key that failed is queued again
    /// only on an `explicit` request, and only once. Returns true when it was queued.
    pub fn request(&mut self, key: &str, job: J, explicit: bool) -> bool {
        if self.closed {
            return false;
        }
        match self.status(key) {
            Status::Waiting | Status::Running => return false,
            Status::Failed(_) => {
                if !explicit || self.retried.contains(key) {
                    return false;
                }
                self.retried.insert(key.to_string());
                self.failed.remove(key);
            }
            Status::Idle => {}
        }
        self.waiting.push_back((key.to_string(), job));
        true
    }

    /// The next job to start, when fewer than the limit run.
    pub fn next(&mut self) -> Option<(String, J)> {
        if self.closed || self.running.len() >= self.limit {
            return None;
        }
        let (key, job) = self.waiting.pop_front()?;
        self.running.insert(key.clone());
        Some((key, job))
    }

    /// A job ended.
    pub fn finish(&mut self, key: &str, result: Result<(), String>) {
        self.running.remove(key);
        match result {
            Ok(()) => {
                self.failed.remove(key);
            }
            Err(error) => {
                self.failed.insert(key.to_string(), error);
            }
        }
    }

    pub fn running(&self) -> usize {
        self.running.len()
    }

    /// Keys waiting or running.
    pub fn busy_keys(&self) -> HashSet<String> {
        self.running.iter().cloned().chain(self.waiting.iter().map(|(k, _)| k.clone())).collect()
    }

    /// No more jobs start; the waiting ones are dropped.
    pub fn close(&mut self) {
        self.closed = true;
        self.waiting.clear();
    }
}

/// What one job processes.
#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    pub key: String,
    pub file: PathBuf,
    pub kind: String,
}

pub type EmitFn = Arc<dyn Fn(MediaProgress) + Send + Sync>;
pub type WorkFn = Arc<dyn Fn(&Job, &Limits, &dyn Fn(f64)) -> Result<(), String> + Send + Sync>;

/// The queue with its worker threads.
pub struct MediaQueue {
    state: Mutex<QueueState<Job>>,
    changed: Condvar,
    cancelled: Arc<AtomicBool>,
    emit: EmitFn,
    work: WorkFn,
}

impl MediaQueue {
    pub fn new(emit: EmitFn, work: WorkFn) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(QueueState::new(MAX_JOBS)),
            changed: Condvar::new(),
            cancelled: Arc::new(AtomicBool::new(false)),
            emit,
            work,
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, QueueState<Job>> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn status(&self, key: &str) -> Status {
        self.lock().status(key)
    }

    pub fn busy_keys(&self) -> HashSet<String> {
        self.lock().busy_keys()
    }

    /// Queues `job` (see [`QueueState::request`]) and starts it when a slot is free. Never waits
    /// for the work. Returns the key's status afterwards.
    pub fn request(self: &Arc<Self>, job: Job, explicit: bool) -> Status {
        let (key, file) = (job.key.clone(), job.file.display().to_string());
        let queued = self.lock().request(&key, job, explicit);
        if queued {
            (self.emit)(MediaProgress { key: key.clone(), file, state: "pending", progress: 0.0, error: None });
            self.pump();
        }
        self.status(&key)
    }

    /// Starts waiting jobs while slots are free, each on its own thread.
    fn pump(self: &Arc<Self>) {
        let mut state = self.lock();
        while let Some((key, job)) = state.next() {
            let queue = Arc::clone(self);
            std::thread::spawn(move || queue.run(key, job));
        }
    }

    fn run(self: Arc<Self>, key: String, job: Job) {
        let file = job.file.display().to_string();
        let cancelled = self.cancelled.clone();
        let limits = Limits { timeout: None, cancelled: Arc::new(move || cancelled.load(Ordering::Relaxed)) };
        let progress = |p: f64| {
            (self.emit)(MediaProgress {
                key: key.clone(),
                file: file.clone(),
                state: "pending",
                progress: p.clamp(0.0, 0.99),
                error: None,
            });
        };
        let result = (self.work)(&job, &limits, &progress);
        let event = match &result {
            Ok(()) => MediaProgress { key: key.clone(), file, state: "ready", progress: 1.0, error: None },
            Err(e) => MediaProgress { key: key.clone(), file, state: "failed", progress: 1.0, error: Some(e.clone()) },
        };
        self.lock().finish(&key, result);
        (self.emit)(event);
        self.changed.notify_all();
        self.pump();
    }

    /// Stops everything: nothing new starts, running ffmpeg processes are killed. Waits up to
    /// `wait` for the running jobs to clean up (their part files).
    pub fn shutdown(&self, wait: Duration) {
        self.cancelled.store(true, Ordering::Relaxed);
        let deadline = Instant::now() + wait;
        let mut state = self.lock();
        state.close();
        while state.running() > 0 {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            state = self.changed.wait_timeout(state, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

/// A readable error for a failed job, naming the file.
pub fn job_error(file: &Path, error: &MediaError) -> String {
    let name = file.file_name().map_or_else(|| file.display().to_string(), |n| n.to_string_lossy().into_owned());
    match error {
        MediaError::Cancelled => format!("Processing {name} was cancelled."),
        MediaError::Video { reason, .. } => format!("{name} could not be prepared for the preview: {reason}"),
        other => format!("{name} could not be prepared for the preview: {other}"),
    }
}

/// The real work: every derived file of the job's file, in the cache under `cache_root`.
pub fn derive_work(cache_root: PathBuf, ffmpeg: PathBuf) -> WorkFn {
    Arc::new(move |job: &Job, limits: &Limits, progress: &dyn Fn(f64)| {
        let dir = cache_dir(&cache_root, &job.key);
        vimmer_media::derive_media(&ffmpeg, &job.file, &job.kind, &job.key, &dir, limits, progress)
            .map(|_| ())
            .map_err(|e| job_error(&job.file, &e))
    })
}

/// The media cache folder.
pub fn cache_root(public_dir: &Path) -> PathBuf {
    public_dir.join(MEDIA_CACHE_DIR)
}

/// The queue for the running app: events go to the webview, files to the public folder.
pub fn app_queue(app: &AppHandle) -> Arc<MediaQueue> {
    let emitter = app.clone();
    let emit: EmitFn = Arc::new(move |p| {
        let _ = emitter.emit(PROGRESS_EVENT, p);
    });
    let ffmpeg = crate::render::find_in_path("ffmpeg", &crate::render::user_path());
    MediaQueue::new(emit, derive_work(cache_root(&crate::assets::public_dir()), ffmpeg))
}

/// Registers the queue and lets the webview load the cache (it is inside the public folder,
/// which is allowed already; this keeps it allowed if that changes).
pub fn setup(app: &tauri::App) {
    app.manage(app_queue(app.handle()));
    let root = cache_root(&crate::assets::public_dir());
    let _ = fs::create_dir_all(&root);
    let _ = app.asset_protocol_scope().allow_directory(root, true);
}

/// Called when the app exits: running ffmpeg processes are stopped (they lead their own process
/// groups, so they would outlive the app).
pub fn shutdown(app: &AppHandle) {
    if let Some(queue) = app.try_state::<Arc<MediaQueue>>() {
        queue.shutdown(Duration::from_secs(3));
    }
}

fn queue(app: &AppHandle) -> Result<Arc<MediaQueue>, String> {
    app.try_state::<Arc<MediaQueue>>().map(|q| Arc::clone(&q)).ok_or_else(|| "The media queue is not running.".into())
}

// ---------------------------------------------------------------------------------------------
// Views

/// The preview files of `key` as they are now. `status` is the queue's; a folder with its
/// `meta.json` is ready whatever the queue says.
pub fn derived_view(cache_root: &Path, key: &str, kind: &str, status: &Status) -> MediaDerived {
    if !has_derived_files(kind) {
        return MediaDerived::none();
    }
    let dir = cache_dir(cache_root, key);
    let existing = |name: &str| {
        let path = dir.join(name);
        path.is_file().then(|| path.display().to_string())
    };
    let meta = read_meta(&dir);
    let strip = meta.as_ref().and_then(|m| m.strip).and_then(|g| {
        existing(STRIP_FILE).map(|file| StripView {
            file,
            tiles: g.tiles,
            tile_width: g.tile_width,
            tile_height: g.tile_height,
            interval_ms: g.interval_ms,
        })
    });
    let (state, error) = match (&meta, status) {
        (Some(_), _) => ("ready", None),
        (None, Status::Failed(e)) => ("failed", Some(e.clone())),
        (None, _) => ("pending", None),
    };
    MediaDerived {
        state,
        error,
        proxy: if kind == "video" { existing(PROXY_FILE) } else { None },
        audio: existing(AUDIO_FILE),
        strip,
        wave: existing(WAVE_FILE),
    }
}

/// True when `key` has no finished derived files.
fn needs_work(cache_root: &Path, key: &str, kind: &str) -> bool {
    has_derived_files(kind) && read_meta(&cache_dir(cache_root, key)).is_none()
}

/// What a file is, for the media list.
fn probe_facts(ffmpeg: &Path, file: &Path, kind: &str) -> Probed {
    match kind {
        "image" => match image::image_dimensions(file) {
            Ok((w, h)) => Probed { width: Some(w), height: Some(h), ..Probed::default() },
            Err(_) => Probed::default(),
        },
        "video" => match vimmer_media::probe_video(ffmpeg, file) {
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
            use vimmer_media::AudioProbe;
            let probe = vimmer_media::FfmpegProbe { binary: ffmpeg.to_path_buf() };
            match probe.duration_ms(file) {
                Ok(ms) => Probed { duration_ms: Some(ms), has_audio: Some(true), ..Probed::default() },
                Err(_) => Probed::default(),
            }
        }
        _ => Probed::default(),
    }
}

/// The content key of a file, remembered for as long as its size and change time stay the same.
fn key_of(file: &Path) -> Option<String> {
    type Keys = Mutex<HashMap<(PathBuf, u64, u64), String>>;
    static KEYS: OnceLock<Keys> = OnceLock::new();
    let keys = KEYS.get_or_init(Default::default);
    let bytes = fs::metadata(file).ok()?.len();
    let stamp = (file.to_path_buf(), bytes, modified_ms(file));
    if let Some(hit) = keys.lock().unwrap_or_else(|e| e.into_inner()).get(&stamp) {
        return Some(hit.clone());
    }
    let key = quick_fingerprint(file).ok()?;
    keys.lock().unwrap_or_else(|e| e.into_inner()).insert(stamp, key.clone());
    Some(key)
}

/// `media.json` is read, changed and written by one call at a time.
static MANIFEST_LOCK: Mutex<()> = Mutex::new(());

/// Hidden copy of a `media.json` that could not be read, kept before it is rebuilt.
pub const UNREADABLE_MANIFEST: &str = ".media.json.unreadable";

impl Studio {
    /// The project's media list, brought in line with its files (and saved when it changed), with
    /// each file's preview files; files without finished ones are queued.
    pub fn media_manifest(&self, dir: &str, queue: &Arc<MediaQueue>) -> Result<Vec<MediaAsset>, String> {
        let dir = self.project(dir)?;
        let root = cache_root(&self.public_dir);
        let manifest = {
            let _guard = MANIFEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let (mut manifest, mut changed) = match vimmer_media::read_manifest(&dir) {
                ManifestRead::Read(m) => (m, false),
                ManifestRead::Absent => (Default::default(), true),
                ManifestRead::Unreadable(text) => {
                    let _ = fs::write(dir.join(UNREADABLE_MANIFEST), text);
                    (Default::default(), true)
                }
            };
            let files: Vec<FileFacts> = media_files(&dir)
                .into_iter()
                .filter_map(|rel| {
                    let file = dir.join(&rel);
                    let kind = kind_of(&file)?;
                    let bytes = fs::metadata(&file).ok()?.len();
                    Some(FileFacts { kind: kind.to_string(), bytes, modified_ms: modified_ms(&file), path: rel })
                })
                .collect();
            changed |= vimmer_media::reconcile(
                &mut manifest,
                &files,
                &mut |f| key_of(&dir.join(&f.path)),
                &mut |f| probe_facts(&self.ffmpeg, &dir.join(&f.path), &f.kind),
                now_ms(),
            );
            if changed {
                vimmer_media::write_manifest(&dir, &manifest)
                    .map_err(|e| format!("Could not write the media list of {}: {e}", dir.display()))?;
            }
            manifest
        };
        Ok(manifest.assets.into_iter().map(|entry| self.asset_view(&dir, &root, entry, queue)).collect())
    }

    fn asset_view(&self, dir: &Path, root: &Path, e: ManifestEntry, queue: &Arc<MediaQueue>) -> MediaAsset {
        let file = dir.join(&e.path);
        let derived = if e.missing {
            let mut view = derived_view(root, &e.key, &e.kind, &Status::Idle);
            if view.state == "pending" {
                view.state = "failed";
                view.error = Some(format!("{} is missing from the project.", e.path));
            }
            view
        } else {
            let status = if needs_work(root, &e.key, &e.kind) {
                queue.request(Job { key: e.key.clone(), file: file.clone(), kind: e.kind.clone() }, false)
            } else {
                Status::Idle
            };
            derived_view(root, &e.key, &e.kind, &status)
        };
        MediaAsset {
            id: e.id,
            path: e.path,
            kind: e.kind,
            key: e.key,
            bytes: e.bytes,
            modified_ms: e.modified_ms,
            duration_ms: e.duration_ms,
            width: e.width,
            height: e.height,
            rotation: e.rotation,
            fps: e.fps,
            has_audio: e.has_audio,
            hdr: e.hdr,
            missing: e.missing,
            file: file.display().to_string(),
            derived,
        }
    }

    /// The content keys every project's media list names.
    pub fn media_keys_in_use(&self) -> HashSet<String> {
        let mut keys = HashSet::new();
        for project in self.list() {
            if let ManifestRead::Read(m) = vimmer_media::read_manifest(Path::new(&project.dir)) {
                keys.extend(m.assets.into_iter().map(|e| e.key));
            }
        }
        keys
    }
}

/// The preview files of any media file (an absolute path); queued (explicitly: a failure is
/// retried once) when not made yet.
pub fn derived_for_file(root: &Path, queue: &Arc<MediaQueue>, file: &Path) -> Result<MediaDerived, String> {
    let Some(kind) = kind_of(file) else { return Ok(MediaDerived::none()) };
    if !has_derived_files(kind) {
        return Ok(MediaDerived::none());
    }
    if !file.is_absolute() || !file.is_file() {
        return Err(format!("{} is not a file.", file.display()));
    }
    let key = key_of(file).ok_or_else(|| format!("Could not read {}.", file.display()))?;
    let status = if needs_work(root, &key, kind) {
        queue.request(Job { key: key.clone(), file: file.to_path_buf(), kind: kind.to_string() }, true)
    } else {
        Status::Idle
    };
    Ok(derived_view(root, &key, kind, &status))
}

/// Bytes the media cache takes (and the P0 clip-sound folder, while it is there).
pub fn cache_bytes(public_dir: &Path) -> u64 {
    vimmer_media::cache_size(&cache_root(public_dir)) + vimmer_media::cache_size(&public_dir.join(LEGACY_PREVIEW_AUDIO_DIR))
}

/// Removes the cache entries no project's media list names (and not being made right now), and
/// the P0 clip-sound folder, which the cache replaces.
pub fn prune(studio: &Studio, busy: &HashSet<String>) -> Result<PruneReport, String> {
    let mut keep = studio.media_keys_in_use();
    keep.extend(busy.iter().cloned());
    let root = cache_root(&studio.public_dir);
    let mut report =
        vimmer_media::prune_cache(&root, &keep).map_err(|e| format!("Could not clean {}: {e}", root.display()))?;
    let legacy = studio.public_dir.join(LEGACY_PREVIEW_AUDIO_DIR);
    if legacy.is_dir() {
        let bytes = vimmer_media::cache_size(&legacy);
        if fs::remove_dir_all(&legacy).is_ok() {
            report.removed_entries += 1;
            report.freed_bytes += bytes;
        }
    }
    Ok(report)
}

// ---------------------------------------------------------------------------------------------
// Commands

/// The project's media list with each file's preview files; adds new files and queues missing
/// preview files. Returns at once: processing runs in the background.
#[tauri::command]
pub async fn media_manifest(app: AppHandle, dir: String) -> Result<Vec<MediaAsset>, String> {
    let studio = studio(&app)?;
    let queue = queue(&app)?;
    blocking(move || studio.media_manifest(&dir, &queue)).await
}

/// The preview files of one media file (absolute path), for timelines without a project; queued
/// when not made yet. Returns at once.
#[tauri::command]
pub async fn media_derived(app: AppHandle, file: String) -> Result<MediaDerived, String> {
    let studio = studio(&app)?;
    let queue = queue(&app)?;
    blocking(move || derived_for_file(&cache_root(&studio.public_dir), &queue, Path::new(&file))).await
}

/// Bytes the media cache takes.
#[tauri::command]
pub async fn media_cache_size(app: AppHandle) -> Result<u64, String> {
    let studio = studio(&app)?;
    blocking(move || Ok(cache_bytes(&studio.public_dir))).await
}

/// Removes cache entries no project uses; returns what was freed.
#[tauri::command]
pub async fn media_cache_prune(app: AppHandle) -> Result<PruneReport, String> {
    let studio = studio(&app)?;
    let busy = queue(&app)?.busy_keys();
    blocking(move || prune(&studio, &busy)).await
}

/// After an import: brings the project's media list up to date and queues the new files, in the
/// background (the import does not wait).
pub fn refresh_in_background(app: &AppHandle, dir: String) {
    let (Ok(studio), Ok(queue)) = (studio(app), queue(app)) else { return };
    tauri::async_runtime::spawn_blocking(move || {
        let _ = studio.media_manifest(&dir, &queue);
    });
}

#[cfg(test)]
#[path = "media_tests.rs"]
mod tests;
