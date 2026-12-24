//! P3 "AI understands the media" (`docs/P3-接口约定.md`): local transcripts of a project's media
//! and, only when the user confirms, descriptions by Claude. Both are written into `media.json`
//! (`vimmer_media::understanding`).
//!
//! - **Transcripts** (never sent anywhere): a background queue, one file at a time, fed after an
//!   import and whenever the asset list is read; files with sound and no current transcript are
//!   recognized through the render's own recognition (`vimmer_scheduler::recognize_speech` on a
//!   one-scene timeline holding the file), so the recognition cache gets exactly the entry a
//!   render would read. Whisper missing → the queue says `unavailable` once and stops asking
//!   until `transcribe_assets` is called; no error per file.
//! - **Descriptions**: `understanding_estimate` (no network), `understanding_start` (a job of
//!   files, at most [`MAX_PARALLEL`] requests at once over all jobs), `understanding_cancel`.
//!   Each change is an `understanding-progress` event; each result is written as it arrives.
//!   The bookkeeping is [`Batches`], a pure state machine.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};
use vimmer_media::{
    transcript_from_words, transcription_timeline, update_entry, Freshness, Limits, ManifestEntry, TimedWord,
    Transcript, WhisperCli,
};
use vimmer_storyboard::understand::{self, Estimate, Job as UnderstandJob, MAX_PARALLEL};

use crate::media::with_manifest_lock;
use crate::studio::{blocking, now_ms, studio, Studio};

pub const PROGRESS_EVENT: &str = "understanding-progress";

// ---------------------------------------------------------------------------------------------
// The job bookkeeping, without threads

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemState {
    Pending,
    Running,
    Done,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone)]
struct JobRec {
    job: String,
    dir: String,
    items: Vec<(String, ItemState)>,
    usd: f64,
    cancelled: bool,
    reported: bool,
}

/// What a finished job did.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Summary {
    pub done: usize,
    pub failed: usize,
    pub cancelled: usize,
    pub usd: f64,
}

/// All description jobs: which file runs next (oldest job first, at most `limit` at once over
/// all jobs), cancelling, and the totals.
#[derive(Debug)]
pub struct Batches {
    limit: usize,
    jobs: Vec<JobRec>,
}

impl Batches {
    pub fn new(limit: usize) -> Self {
        Self { limit: limit.max(1), jobs: Vec::new() }
    }

    /// Adds a job of `ids` (a file already waiting or running in another job of the same project
    /// is left out). Returns the ids it holds.
    pub fn add(&mut self, job: &str, dir: &str, ids: &[String]) -> Vec<String> {
        let busy = self.busy(dir);
        let mut seen = HashSet::new();
        let items: Vec<(String, ItemState)> = ids
            .iter()
            .filter(|id| !busy.contains(*id) && seen.insert((*id).clone()))
            .map(|id| (id.clone(), ItemState::Pending))
            .collect();
        let held = items.iter().map(|(id, _)| id.clone()).collect();
        self.jobs.push(JobRec { job: job.into(), dir: dir.into(), items, usd: 0.0, cancelled: false, reported: false });
        held
    }

    fn rec(&mut self, job: &str) -> Option<&mut JobRec> {
        self.jobs.iter_mut().find(|j| j.job == job)
    }

    pub fn running(&self) -> usize {
        self.jobs.iter().flat_map(|j| &j.items).filter(|(_, s)| *s == ItemState::Running).count()
    }

    /// Ids of `dir` waiting or running.
    pub fn busy(&self, dir: &str) -> HashSet<String> {
        self.jobs
            .iter()
            .filter(|j| j.dir == dir)
            .flat_map(|j| &j.items)
            .filter(|(_, s)| matches!(s, ItemState::Pending | ItemState::Running))
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// The next file to start, marked running; `None` when the limit is reached or nothing waits.
    pub fn next(&mut self) -> Option<(String, String, String)> {
        if self.running() >= self.limit {
            return None;
        }
        for j in &mut self.jobs {
            if let Some(item) = j.items.iter_mut().find(|(_, s)| *s == ItemState::Pending) {
                item.1 = ItemState::Running;
                return Some((j.job.clone(), j.dir.clone(), item.0.clone()));
            }
        }
        None
    }

    /// A file ended: done, failed (`Err`), or cancelled (`Err` while its job is cancelled, or
    /// `cancelled`). `usd`: what it cost either way.
    pub fn finish(&mut self, job: &str, id: &str, ok: bool, cancelled: bool, usd: f64) -> Option<ItemState> {
        let rec = self.rec(job)?;
        let was_cancelled = rec.cancelled;
        rec.usd += usd;
        let item = rec.items.iter_mut().find(|(i, s)| i == id && *s == ItemState::Running)?;
        item.1 = if ok {
            ItemState::Done
        } else if cancelled || was_cancelled {
            ItemState::Cancelled
        } else {
            ItemState::Failed
        };
        Some(item.1)
    }

    /// Cancels a job: its waiting files are cancelled at once (returned); running ones end as
    /// cancelled when they stop. Finished files keep their results.
    pub fn cancel(&mut self, job: &str) -> Vec<String> {
        let Some(rec) = self.rec(job) else { return Vec::new() };
        rec.cancelled = true;
        rec.items
            .iter_mut()
            .filter(|(_, s)| *s == ItemState::Pending)
            .map(|item| {
                item.1 = ItemState::Cancelled;
                item.0.clone()
            })
            .collect()
    }

    /// After a failure no later request can survive (no key, rejected key): the job's waiting
    /// files fail with it (returned).
    pub fn fail_waiting(&mut self, job: &str) -> Vec<String> {
        let Some(rec) = self.rec(job) else { return Vec::new() };
        rec.items
            .iter_mut()
            .filter(|(_, s)| *s == ItemState::Pending)
            .map(|item| {
                item.1 = ItemState::Failed;
                item.0.clone()
            })
            .collect()
    }

    #[cfg(test)]
    pub fn is_cancelled(&self, job: &str) -> bool {
        self.jobs.iter().any(|j| j.job == job && j.cancelled)
    }

    /// The summary of `job` once nothing of it waits or runs, the first time it is asked.
    pub fn take_finished(&mut self, job: &str) -> Option<Summary> {
        let rec = self.rec(job)?;
        if rec.reported || rec.items.iter().any(|(_, s)| matches!(s, ItemState::Pending | ItemState::Running)) {
            return None;
        }
        rec.reported = true;
        let count = |st: ItemState| rec.items.iter().filter(|(_, s)| *s == st).count();
        Some(Summary {
            done: count(ItemState::Done),
            failed: count(ItemState::Failed),
            cancelled: count(ItemState::Cancelled),
            usd: (rec.usd * 1e6).round() / 1e6,
        })
    }

    /// Drops reported jobs.
    pub fn prune(&mut self) {
        self.jobs.retain(|j| !j.reported);
    }
}

// ---------------------------------------------------------------------------------------------
// The runner

/// Describes `(dir, id)`; `Ok(usd)` or `Err((message, usd, fatal))`.
pub type DescribeFn = Arc<dyn Fn(&str, &str, &Limits) -> Result<f64, (String, f64, bool)> + Send + Sync>;
pub type EmitFn = Arc<dyn Fn(Value) + Send + Sync>;

pub struct Describer {
    state: Mutex<Batches>,
    changed: Condvar,
    cancels: Mutex<HashMap<String, Arc<AtomicBool>>>,
    /// Last failure per `(dir, id)`, for the asset list (memory only).
    failures: Mutex<HashMap<(String, String), String>>,
    shutting_down: Arc<AtomicBool>,
    seq: AtomicU64,
    emit: EmitFn,
    work: DescribeFn,
}

impl Describer {
    pub fn new(emit: EmitFn, work: DescribeFn) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(Batches::new(MAX_PARALLEL)),
            changed: Condvar::new(),
            cancels: Mutex::default(),
            failures: Mutex::default(),
            shutting_down: Arc::default(),
            seq: AtomicU64::new(0),
            emit,
            work,
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Batches> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn event(&self, job: &str, id: &str, state: ItemState, error: Option<String>, usd: f64) {
        (self.emit)(json!({ "job": job, "id": id, "state": state, "error": error, "usd": usd }));
    }

    /// Starts a job; returns its id. Nothing is sent before this call.
    pub fn start(self: &Arc<Self>, dir: &str, ids: &[String]) -> String {
        let job = format!("u{}-{}", now_ms(), self.seq.fetch_add(1, Ordering::Relaxed));
        self.cancels.lock().unwrap().insert(job.clone(), Arc::default());
        let held = self.lock().add(&job, dir, ids);
        {
            let mut failures = self.failures.lock().unwrap();
            for id in &held {
                failures.remove(&(dir.to_string(), id.clone()));
            }
        }
        for id in &held {
            self.event(&job, id, ItemState::Pending, None, 0.0);
        }
        self.pump();
        self.report_if_finished(&job);
        job
    }

    pub fn cancel(self: &Arc<Self>, job: &str) {
        if let Some(flag) = self.cancels.lock().unwrap().get(job) {
            flag.store(true, Ordering::Relaxed);
        }
        let dropped = self.lock().cancel(job);
        for id in dropped {
            self.event(job, &id, ItemState::Cancelled, None, 0.0);
        }
        self.report_if_finished(job);
    }

    fn report_if_finished(&self, job: &str) {
        let summary = self.lock().take_finished(job);
        if let Some(s) = summary {
            self.cancels.lock().unwrap().remove(job);
            (self.emit)(json!({
                "job": job, "state": "finished", "done": s.done, "failed": s.failed,
                "cancelled": s.cancelled, "usd": s.usd,
            }));
            self.lock().prune();
            self.changed.notify_all();
        }
    }

    fn pump(self: &Arc<Self>) {
        loop {
            if self.shutting_down.load(Ordering::Relaxed) {
                return;
            }
            let Some((job, dir, id)) = self.lock().next() else { return };
            let me = Arc::clone(self);
            std::thread::spawn(move || me.run(job, dir, id));
        }
    }

    fn run(self: Arc<Self>, job: String, dir: String, id: String) {
        self.event(&job, &id, ItemState::Running, None, 0.0);
        let flag = self.cancels.lock().unwrap().get(&job).cloned().unwrap_or_default();
        let down = self.shutting_down.clone();
        let limits = Limits {
            timeout: None,
            cancelled: Arc::new(move || flag.load(Ordering::Relaxed) || down.load(Ordering::Relaxed)),
        };
        let result = (self.work)(&dir, &id, &limits);
        let (ok, usd, error, fatal) = match result {
            Ok(usd) => (true, usd, None, false),
            Err((e, usd, fatal)) => (false, usd, Some(e), fatal),
        };
        let cancelled = error.as_deref() == Some(understand::CANCELLED);
        let state = self.lock().finish(&job, &id, ok, cancelled, usd);
        if let Some(state) = state {
            if state == ItemState::Failed {
                if let Some(e) = &error {
                    self.failures.lock().unwrap().insert((dir.clone(), id.clone()), e.clone());
                }
            }
            self.event(&job, &id, state, error.clone().filter(|_| state == ItemState::Failed), usd);
        }
        if fatal {
            let failed = self.lock().fail_waiting(&job);
            for other in failed {
                self.failures.lock().unwrap().insert((dir.clone(), other.clone()), error.clone().unwrap_or_default());
                self.event(&job, &other, ItemState::Failed, error.clone(), 0.0);
            }
        }
        self.report_if_finished(&job);
        self.changed.notify_all();
        self.pump();
    }

    /// `analyzing` / the last failure of a file, for the asset list.
    pub fn status(&self, dir: &str, id: &str) -> (bool, Option<String>) {
        let busy = self.lock().busy(dir).contains(id);
        (busy, self.failures.lock().unwrap().get(&(dir.to_string(), id.to_string())).cloned())
    }

    /// Stops everything (app exit), waiting up to `wait` for running requests.
    pub fn shutdown(&self, wait: Duration) {
        self.shutting_down.store(true, Ordering::Relaxed);
        let deadline = std::time::Instant::now() + wait;
        let mut state = self.lock();
        while state.running() > 0 {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                break;
            }
            state = self.changed.wait_timeout(state, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The real description work

/// The language descriptions are written in: the project's (`project.json` `lang`), else Chinese.
fn description_language(project: &Path) -> String {
    vimmer_media::project_language(project).unwrap_or_else(|| "zh".into())
}

/// Describes one file of a project for real and writes the result (when the file still has the
/// content it was described for).
fn describe_for_real(studio: &Studio, dir: &str, id: &str, limits: &Limits) -> Result<f64, (String, f64, bool)> {
    let fail = |e: String| (e, 0.0, false);
    let project = studio.project(dir).map_err(fail)?;
    let manifest = studio.project_manifest(&project).map_err(fail)?;
    let entry = manifest.entry(id).cloned().ok_or_else(|| fail(format!("No file with id {id} in the project.")))?;
    let plan = understand::plan(&entry).map_err(fail)?;
    let model = crate::prefs::understanding_model();
    let mut helper = crate::prefs::llm_helper().map_err(|e| (e, 0.0, true))?;
    let key = crate::api_key::helper_key().ok_or_else(|| (crate::api_key::no_key_message(), 0.0, true))?;
    crate::api_key::prepare_helper(&key, &mut helper);
    let work = std::env::temp_dir().join(format!("vimmer-understand-{}", std::process::id()));
    let ffmpeg = crate::prefs::ffmpeg();
    let language = description_language(&project);
    let job = UnderstandJob {
        helper: &helper,
        ffmpeg: &ffmpeg,
        project: &project,
        public_dir: &studio.public_dir,
        work_dir: &work,
        model: &model,
        language: &language,
        limits,
        record_dir: None,
    };
    match understand::run_one(&job, &entry, &plan, now_ms()) {
        Ok((u, d)) => {
            let usd = d.usage.cost_usd;
            let content = entry.key.clone();
            with_manifest_lock(|| {
                update_entry(&project, id, |e| (e.key == content).then(|| e.understanding = Some(u)).is_some())
            })
            .map_err(|e| (e, usd, false))?;
            Ok(usd)
        }
        Err(f) => {
            let mut message = crate::api_key::scrub(&f.message, key.secret());
            if f.kind == "connection" {
                message = crate::api_key::with_endpoint_note(&message, &crate::api_key::endpoint_report());
            }
            if f.kind == "auth" {
                message = crate::api_key::with_key_note(&message, &crate::api_key::endpoint_report());
            }
            Err((message, f.usage.cost_usd, f.is_fatal()))
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Transcripts

/// The transcription queue's bookkeeping, without threads.
#[derive(Debug, Default)]
pub struct TranscribeState {
    waiting: VecDeque<(String, String)>,
    running: Option<(String, String)>,
    failed: HashMap<(String, String), String>,
    /// Whisper could not be found: why. Nothing is queued on its own until an explicit request.
    pub unavailable: Option<String>,
}

impl TranscribeState {
    /// Queues `(dir, id)` unless it waits or runs. An automatic request skips failed files and
    /// does nothing while whisper is unavailable; an explicit one clears both.
    pub fn request(&mut self, dir: &str, id: &str, explicit: bool) -> bool {
        let key = (dir.to_string(), id.to_string());
        if explicit {
            self.unavailable = None;
            self.failed.remove(&key);
        } else if self.unavailable.is_some() || self.failed.contains_key(&key) {
            return false;
        }
        if self.running.as_ref() == Some(&key) || self.waiting.contains(&key) {
            return false;
        }
        self.waiting.push_back(key);
        true
    }

    pub fn next(&mut self) -> Option<(String, String)> {
        if self.running.is_some() || self.unavailable.is_some() {
            return None;
        }
        self.running = self.waiting.pop_front();
        self.running.clone()
    }

    pub fn finish(&mut self, result: Result<(), TranscribeError>) {
        let Some(key) = self.running.take() else { return };
        match result {
            Ok(()) => {}
            Err(TranscribeError::Unavailable(why)) => {
                self.unavailable = Some(why);
                self.waiting.clear();
            }
            Err(TranscribeError::Failed(e)) => {
                self.failed.insert(key, e);
            }
        }
    }

    /// `pending` (waiting or running), `failed: …`, or `unavailable: …` for one file.
    pub fn status(&self, dir: &str, id: &str) -> Option<(&'static str, Option<String>)> {
        let key = (dir.to_string(), id.to_string());
        if self.running.as_ref() == Some(&key) || self.waiting.contains(&key) {
            return Some(("pending", None));
        }
        if let Some(e) = self.failed.get(&key) {
            return Some(("failed", Some(e.clone())));
        }
        self.unavailable.as_ref().map(|why| ("unavailable", Some(why.clone())))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum TranscribeError {
    Unavailable(String),
    Failed(String),
}

pub type TranscribeFn = Arc<dyn Fn(&str, &str) -> Result<(), TranscribeError> + Send + Sync>;

pub struct Transcriber {
    state: Mutex<TranscribeState>,
    work: TranscribeFn,
    /// Called after each file (the asset list may refresh).
    done: Arc<dyn Fn(&str, &str) + Send + Sync>,
}

impl Transcriber {
    pub fn new(work: TranscribeFn, done: Arc<dyn Fn(&str, &str) + Send + Sync>) -> Arc<Self> {
        Arc::new(Self { state: Mutex::default(), work, done })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, TranscribeState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn request(self: &Arc<Self>, dir: &str, ids: &[String], explicit: bool) {
        let start = {
            let mut s = self.lock();
            for id in ids {
                s.request(dir, id, explicit);
            }
            s.running.is_none()
        };
        if start {
            let me = Arc::clone(self);
            std::thread::spawn(move || me.drain());
        }
    }

    fn drain(self: Arc<Self>) {
        loop {
            let Some((dir, id)) = self.lock().next() else { return };
            let result = (self.work)(&dir, &id);
            self.lock().finish(result);
            (self.done)(&dir, &id);
        }
    }

    pub fn status(&self, dir: &str, id: &str) -> Option<(&'static str, Option<String>)> {
        self.lock().status(dir, id)
    }
}

/// What is said in one file of a project, now (recognised on this computer, kept in its media
/// list): the sentences with their times, ms. Empty: nobody speaks.
pub fn sentences(studio: &Studio, dir: &str, id: &str) -> Result<Vec<(u64, u64, String)>, TranscribeError> {
    transcribe_for_real(studio, dir, id)?;
    let project = studio.project(dir).map_err(TranscribeError::Failed)?;
    let manifest = studio.project_manifest(&project).map_err(TranscribeError::Failed)?;
    let spans = manifest.entry(id).and_then(|e| e.transcript.as_ref()).map(|t| t.segments.clone()).unwrap_or_default();
    Ok(spans.into_iter().map(|s| (s.start_ms, s.end_ms, s.text)).collect())
}

/// Transcribes one file for real (see the module docs) and writes the transcript.
fn transcribe_for_real(studio: &Studio, dir: &str, id: &str) -> Result<(), TranscribeError> {
    let failed = |e: String| TranscribeError::Failed(e);
    let project = studio.project(dir).map_err(failed)?;
    let manifest = studio.project_manifest(&project).map_err(failed)?;
    let entry: ManifestEntry = manifest.entry(id).cloned().ok_or_else(|| failed(format!("No file with id {id}.")))?;
    if entry.transcript_freshness() == Freshness::Fresh {
        return Ok(());
    }
    let language = vimmer_media::project_recognition_language(&project);
    let timeline = transcription_timeline(&entry, language.as_deref()).ok_or_else(|| failed("The file has no sound.".into()))?;
    let mut env = crate::resolve::measure_env(
        &crate::render::PanelOptions::default(),
        timeline.settings.as_ref(),
        Some(project.clone()),
        studio.public_dir.clone(),
        Arc::default(),
    )
    .map_err(failed)?;
    if entry.kind == "audio" {
        env.cfg.word_subtitles.recorded_scenes = vec![0];
    }
    let ws = &env.cfg.word_subtitles;
    if let Err(e) = WhisperCli::locate(ws.whisper_cli.as_deref(), ws.model.as_deref(), env.cfg.child_path.as_deref()) {
        return Err(TranscribeError::Unavailable(e.to_string()));
    }
    let language = ws.language.clone().filter(|l| l != "auto");
    let measured = tauri::async_runtime::block_on(vimmer_scheduler::recognize_speech(&timeline, &env))
        .map_err(|e| failed(e.to_string()))?;
    let status = measured.speech.first().ok_or_else(|| failed("The file's sound was not found.".into()))?;
    if !status.recognized {
        let why: Vec<String> = measured.recognition.clip_warnings.iter().chain(&measured.recognition.speech_warnings).cloned().collect();
        return Err(failed(if why.is_empty() { "Recognition gave no result.".into() } else { why.join("; ") }));
    }
    let words: Vec<TimedWord> = measured
        .measurements
        .words
        .get(&status.key)
        .map(|ws| ws.iter().map(|w| TimedWord { text: w.text.clone(), start_ms: w.start_ms, end_ms: w.end_ms }).collect())
        .unwrap_or_default();
    let transcript: Transcript = transcript_from_words(&entry.key, language, &words);
    let content = entry.key.clone();
    with_manifest_lock(|| update_entry(&project, id, |e| (e.key == content).then(|| e.transcript = Some(transcript)).is_some()))
        .map_err(failed)?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Views for the asset list

/// The P3 part of a file of the asset list.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetInsight {
    pub understanding: Option<vimmer_media::Understanding>,
    pub transcript: Option<Transcript>,
    /// `none`, `analyzing`, `done`, `stale`, `failed`.
    pub understanding_state: &'static str,
    pub understanding_error: Option<String>,
    /// `none` (no sound), `pending`, `done`, `stale`, `unavailable`, `failed`.
    pub transcript_state: &'static str,
    pub transcript_error: Option<String>,
}

/// The states of one entry given the queues' answers (pure).
pub fn insight(
    entry: &ManifestEntry,
    analyzing: bool,
    describe_error: Option<String>,
    transcribing: Option<(&'static str, Option<String>)>,
) -> AssetInsight {
    let (understanding_state, understanding_error) = if analyzing {
        ("analyzing", None)
    } else if let Some(e) = describe_error {
        ("failed", Some(e))
    } else {
        match entry.understanding_freshness() {
            Freshness::Absent => ("none", None),
            Freshness::Fresh => ("done", None),
            Freshness::Stale => ("stale", None),
        }
    };
    let (transcript_state, transcript_error) = match (entry.transcript_freshness(), transcribing) {
        (Freshness::Fresh, _) => ("done", None),
        (_, Some((state, error))) => (state, error),
        (Freshness::Stale, None) => ("stale", None),
        (Freshness::Absent, None) => (if entry.may_have_speech() { "pending" } else { "none" }, None),
    };
    AssetInsight {
        understanding: entry.understanding.clone(),
        transcript: entry.transcript.clone(),
        understanding_state,
        understanding_error,
        transcript_state,
        transcript_error,
    }
}

/// The P3 part of every entry of a project, keyed by id; queues the transcripts that are missing.
pub fn insights(app: &AppHandle, dir: &str, entries: &[ManifestEntry]) -> HashMap<String, AssetInsight> {
    let describer = app.try_state::<Arc<Describer>>().map(|d| Arc::clone(&d));
    let transcriber = app.try_state::<Arc<Transcriber>>().map(|t| Arc::clone(&t));
    if let Some(t) = &transcriber {
        let wanted: Vec<String> = entries
            .iter()
            .filter(|e| e.may_have_speech() && e.transcript_freshness() != Freshness::Fresh)
            .map(|e| e.id.clone())
            .collect();
        if !wanted.is_empty() {
            t.request(dir, &wanted, false);
        }
    }
    entries
        .iter()
        .map(|e| {
            let (analyzing, error) = describer.as_ref().map_or((false, None), |d| d.status(dir, &e.id));
            let transcribing = transcriber.as_ref().and_then(|t| t.status(dir, &e.id));
            (e.id.clone(), insight(e, analyzing, error, transcribing))
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Setup and commands

pub fn setup(app: &tauri::App) {
    let handle = app.handle().clone();
    let emitter = handle.clone();
    let emit: EmitFn = Arc::new(move |v| {
        let _ = emitter.emit(PROGRESS_EVENT, v);
    });
    let for_work = handle.clone();
    let work: DescribeFn = Arc::new(move |dir: &str, id: &str, limits: &Limits| {
        let studio = studio(&for_work).map_err(|e| (e, 0.0, true))?;
        describe_for_real(&studio, dir, id, limits)
    });
    app.manage(Describer::new(emit, work));
    let for_transcribe = handle.clone();
    let tw: TranscribeFn = Arc::new(move |dir: &str, id: &str| {
        let studio = studio(&for_transcribe).map_err(TranscribeError::Failed)?;
        transcribe_for_real(&studio, dir, id)
    });
    let notify = handle.clone();
    let done: Arc<dyn Fn(&str, &str) + Send + Sync> = Arc::new(move |dir: &str, id: &str| {
        let _ = notify.emit("transcript-progress", json!({ "dir": dir, "id": id }));
    });
    app.manage(Transcriber::new(tw, done));
}

pub fn shutdown(app: &AppHandle) {
    if let Some(d) = app.try_state::<Arc<Describer>>() {
        d.shutdown(Duration::from_secs(3));
    }
}

fn describer(app: &AppHandle) -> Result<Arc<Describer>, String> {
    app.try_state::<Arc<Describer>>().map(|d| Arc::clone(&d)).ok_or_else(|| "Media description is not running.".into())
}

/// `understanding_estimate`'s reply: the contract's fields and `problem`, what stops a start
/// (no key, no helper) in the words the assistant panel uses.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EstimateView {
    #[serde(flatten)]
    pub estimate: Estimate,
    pub problem: Option<String>,
    /// Where the requests would go (no secret value): the confirmation says so.
    pub endpoint: crate::api_key::EndpointReport,
}

/// What would be sent for `ids` and what it would cost with the preferred model. No request.
#[tauri::command]
pub async fn understanding_estimate(app: AppHandle, dir: String, ids: Vec<String>) -> Result<EstimateView, String> {
    let studio = studio(&app)?;
    blocking(move || {
        let project = studio.project(&dir)?;
        let manifest = studio.project_manifest(&project)?;
        let (estimate, _) = understand::estimate(&manifest.assets, &ids, &crate::prefs::understanding_model())?;
        let problem = match crate::prefs::llm_helper() {
            Err(e) => Some(e),
            Ok(_) if crate::api_key::helper_key().is_none() => Some(crate::api_key::no_key_message()),
            Ok(_) => None,
        };
        Ok(EstimateView { estimate, problem, endpoint: crate::api_key::endpoint_report() })
    })
    .await
}

#[derive(Debug, Clone, Serialize)]
pub struct Started {
    pub job: String,
}

/// Starts describing `ids` (the files the estimate did not skip) in the background.
#[tauri::command]
pub async fn understanding_start(app: AppHandle, dir: String, ids: Vec<String>) -> Result<Started, String> {
    let studio = studio(&app)?;
    let describer = describer(&app)?;
    blocking(move || {
        let project = studio.project(&dir)?;
        crate::prefs::llm_helper()?;
        if crate::api_key::helper_key().is_none() {
            return Err(crate::api_key::no_key_message());
        }
        let manifest = studio.project_manifest(&project)?;
        let (_, plans) = understand::estimate(&manifest.assets, &ids, &crate::prefs::understanding_model())?;
        let ids: Vec<String> = plans.into_iter().map(|p| p.id).collect();
        Ok(Started { job: describer.start(&dir, &ids) })
    })
    .await
}

#[tauri::command]
pub async fn understanding_cancel(app: AppHandle, job: String) -> Result<(), String> {
    describer(&app)?.cancel(&job);
    Ok(())
}

/// Local transcription of `ids` (retrying failed ones, and whisper after it was missing).
#[tauri::command]
pub async fn transcribe_assets(app: AppHandle, dir: String, ids: Vec<String>) -> Result<(), String> {
    let studio = studio(&app)?;
    studio.project(&dir)?;
    let t = app.try_state::<Arc<Transcriber>>().map(|t| Arc::clone(&t)).ok_or("Transcription is not running.")?;
    t.request(&dir, &ids, true);
    Ok(())
}

/// After an import: transcripts of the new files are queued.
pub fn after_import(app: &AppHandle, dir: &str, entries: &[ManifestEntry]) {
    let _ = insights(app, dir, entries);
}

#[cfg(test)]
#[path = "understanding_tests.rs"]
mod tests;
