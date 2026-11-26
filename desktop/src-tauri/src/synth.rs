//! Background narration synthesis (`docs/P1-时间解析设计.md` B.2 "改动后后台", C.1 step 8,
//! C.4 decision 4): after the editor's edits settle, narration that is still only estimated is
//! synthesized into the render's cache, so the editor's next `fast` resolution measures it instead
//! of estimating — without the user pressing 试听.
//!
//! - **What**: every `fast` `resolve_timeline` that succeeds reports the timeline's narrated scenes
//!   ([`vimmer_scheduler::measure::narration_files`]: measurement key, cache file, whether it is
//!   there, whether its engine can run here). The scenes not in the cache whose engine can run are
//!   "pending".
//! - **When**: 2 s ([`SETTLE_MS`]) after the pending set last changed (typing in a scene's text
//!   changes its key on every keystroke, so synthesis starts when the typing stops).
//! - **One at a time**: at most one background run; it takes the `strict` lane of
//!   `resolve_timeline` (a newer `strict` request supersedes it, as in contract 1.2) and synthesizes
//!   through `vimmer_scheduler::preview_narration`, so it holds one of the `PREVIEW_SLOTS` (2) that
//!   试听 uses: background + 试听 never run more than two syntheses together.
//! - **Cancelled** when the text or voice of a scene it is synthesizing changes, when a render
//!   starts (the render synthesizes what it needs itself, into the same cache; background waits
//!   until it is over), and when it is switched off.
//! - **Quiet** where it cannot help: scenes whose engine is not installed (Kokoro) stay estimates
//!   and the status says so once; a failed run is not retried for the same scenes and keys.
//! - **Progress**: event `measure-progress` ([`Status`]); while running, `done` counts the cache
//!   files that have appeared. The editor resolves again when `done` grows and when it is over.
//! - **Preference**: `backgroundNarration` in `<app config>/preferences.json`, on by default
//!   (commands `background_narration`, `set_background_narration`).
//!
//! - **Speech recognition** (P1 step 11): with auto-subtitles on (`settings.subtitles.auto`
//!   not `off`), the speech whose derived subtitles wait for recognition (`speech` of the `fast`
//!   resolution: not `recognized`, with a cache file to go to) is pending too, as
//!   `speech:<cache file>`; a run recognizes it after synthesizing (`vimmer_scheduler::recognize_speech`,
//!   which never synthesizes), so the derived cues appear before the render.
//!
//! [`Machine`] is the whole policy, pure (no clock, no threads, no app): tested below. The driver
//! ([`Synth`]) feeds it events, ticks it every 250 ms and carries out its [`Action`]s.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};
use vimmer_dsl::VideoTimeline;
use vimmer_scheduler::measure::{narration_files, NarrationFile};
use vimmer_scheduler::{preview_narration, CancelHandle, RenderContext};

use crate::render::PanelOptions;

/// The editor's event.
pub const PROGRESS_EVENT: &str = "measure-progress";
/// How long the pending scenes must stay the same before synthesis starts.
pub const SETTLE_MS: u64 = 2_000;
const TICK: Duration = Duration::from_millis(250);

// ---- The policy ---------------------------------------------------------------------------------

/// A narrated scene as the latest resolution saw it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spoken {
    pub id: String,
    /// The measurement key: engine, voice, text digest.
    pub key: String,
    /// Its cache file is there (the resolution measured it).
    pub measured: bool,
    /// Its engine can run here.
    pub available: bool,
}

/// One speech source of a `fast` resolution (`vimmer_scheduler::SpeechStatus`, its JSON).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct SpeechItem {
    pub key: String,
    #[serde(default)]
    pub scene: String,
    #[serde(default)]
    pub recognized: bool,
    #[serde(default)]
    pub cache_file: Option<PathBuf>,
}

/// The prefix of a pending recognition's id (the rest is its cache file).
pub const SPEECH_PREFIX: &str = "speech:";

impl Spoken {
    /// Speech to recognize in the background: what has a cache file to go to (a recognizer is
    /// installed and the audio is there). Its id and key are its cache file.
    pub fn from_speech(items: &[SpeechItem]) -> Vec<Spoken> {
        items
            .iter()
            .filter_map(|i| {
                let file = i.cache_file.as_ref()?.display().to_string();
                Some(Spoken { id: format!("{SPEECH_PREFIX}{file}"), key: file, measured: i.recognized, available: true })
            })
            .collect()
    }

    pub fn from_files(files: &[NarrationFile]) -> Vec<Spoken> {
        files
            .iter()
            .map(|f| Spoken { id: f.scene.clone(), key: f.key.clone(), measured: f.cached, available: f.public_rel.is_some() })
            .collect()
    }
}

type SceneKey = (String, String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Switched off in the preferences.
    Off,
    /// Nothing to synthesize.
    Idle,
    /// Scenes are pending; synthesis starts once edits settle.
    Waiting,
    Running,
    /// The last run finished; `done` scenes were synthesized.
    Done,
    /// The last run failed (`message`); not retried for the same scenes.
    Failed,
    /// Estimated scenes whose engine is not installed (`unavailable`, `message` says why).
    Unavailable,
    /// A render is running; background waits.
    Paused,
}

/// The `measure-progress` payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Status {
    pub state: Phase,
    /// Running: cache files made so far; done: scenes synthesized.
    pub done: usize,
    /// Running: scenes in this run; waiting/paused/off: scenes pending.
    pub total: usize,
    /// Estimated scenes whose engine cannot run here (they stay estimates).
    pub unavailable: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// What the driver must do.
#[derive(Debug, Clone, PartialEq)]
pub enum Action<R> {
    Start { generation: u64, request: R, scenes: Vec<String> },
    Cancel { generation: u64 },
    Emit(Status),
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Synthesized,
    Failed(String),
    Cancelled,
}

struct Want<R> {
    request: R,
    pending: Vec<SceneKey>,
    unavailable: usize,
    reason: Option<String>,
    due_ms: u64,
}

struct Running {
    generation: u64,
    scenes: Vec<SceneKey>,
    done: usize,
}

/// The background synthesis policy. `R` is what a run needs to start (the timeline and options).
pub struct Machine<R> {
    enabled: bool,
    rendering: bool,
    want: Option<Want<R>>,
    running: Option<Running>,
    /// Synthesized by a finished run, or failed: not started again while the key stays.
    finished: HashSet<SceneKey>,
    failed: HashSet<SceneKey>,
    failure: Option<String>,
    just_done: Option<usize>,
    generation: u64,
    last: Option<Status>,
}

impl<R: Clone> Machine<R> {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            rendering: false,
            want: None,
            running: None,
            finished: HashSet::new(),
            failed: HashSet::new(),
            failure: None,
            just_done: None,
            generation: 0,
            last: None,
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// A `fast` resolution of `request` succeeded and saw these narrated scenes. `reason`: why some
    /// engine cannot run here, when one cannot.
    pub fn observe(&mut self, request: R, spoken: &[Spoken], reason: Option<String>, now_ms: u64) -> Vec<Action<R>> {
        let mut out = Vec::new();
        let present = |k: &SceneKey| spoken.iter().any(|s| s.id == k.0 && s.key == k.1);
        // The text or voice of a scene being synthesized changed (or the scene went): what is
        // being made is no longer wanted.
        if let Some(run) = &self.running {
            if !run.scenes.iter().all(present) {
                out.push(Action::Cancel { generation: run.generation });
                self.running = None;
            }
        }
        self.finished.retain(present);
        self.failed.retain(present);
        if self.failed.is_empty() {
            self.failure = None;
        }
        let pending: Vec<SceneKey> = spoken
            .iter()
            .filter(|s| !s.measured && s.available)
            .map(|s| (s.id.clone(), s.key.clone()))
            .filter(|k| !self.finished.contains(k) && !self.failed.contains(k))
            .collect();
        let unavailable = spoken.iter().filter(|s| !s.measured && !s.available).count();
        let due_ms = match &self.want {
            Some(w) if w.pending == pending => w.due_ms,
            _ => now_ms + SETTLE_MS,
        };
        if !pending.is_empty() {
            self.just_done = None;
        }
        self.want = (!pending.is_empty() || unavailable > 0).then(|| Want {
            request,
            pending,
            unavailable,
            reason: (unavailable > 0).then_some(reason).flatten(),
            due_ms,
        });
        out.extend(self.status_action());
        out
    }

    /// Time passes: starts a run when one is due.
    pub fn tick(&mut self, now_ms: u64) -> Vec<Action<R>> {
        if !self.enabled || self.rendering || self.running.is_some() {
            return Vec::new();
        }
        let Some(want) = self.want.as_ref().filter(|w| !w.pending.is_empty() && now_ms >= w.due_ms) else {
            return Vec::new();
        };
        self.generation += 1;
        let scenes = want.pending.clone();
        let start = Action::Start {
            generation: self.generation,
            request: want.request.clone(),
            scenes: scenes.iter().map(|k| k.0.clone()).collect(),
        };
        self.running = Some(Running { generation: self.generation, scenes, done: 0 });
        self.just_done = None;
        let mut out = vec![start];
        out.extend(self.status_action());
        out
    }

    /// `done` of the running scenes' files exist now.
    pub fn progress(&mut self, generation: u64, done: usize) -> Vec<Action<R>> {
        match &mut self.running {
            Some(run) if run.generation == generation && run.done != done => {
                run.done = done.min(run.scenes.len());
                self.status_action().into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    /// A run ended. A run already cancelled by the machine (stale generation) is ignored.
    pub fn finished(&mut self, generation: u64, outcome: Outcome, now_ms: u64) -> Vec<Action<R>> {
        let Some(run) = self.running.take_if(|r| r.generation == generation) else {
            return Vec::new();
        };
        let ran = |w: &mut Want<R>| w.pending.retain(|k| !run.scenes.contains(k));
        match outcome {
            Outcome::Synthesized => {
                self.finished.extend(run.scenes.iter().cloned());
                if let Some(w) = &mut self.want {
                    ran(w);
                }
                self.just_done = Some(run.scenes.len());
            }
            Outcome::Failed(message) => {
                self.failed.extend(run.scenes.iter().cloned());
                if let Some(w) = &mut self.want {
                    ran(w);
                }
                self.failure = Some(message);
            }
            // Cancelled from outside (a newer strict request): try again once things settle.
            Outcome::Cancelled => {
                if let Some(w) = &mut self.want {
                    w.due_ms = now_ms + SETTLE_MS;
                }
            }
        }
        self.status_action().into_iter().collect()
    }

    /// The preference changed.
    pub fn set_enabled(&mut self, enabled: bool) -> Vec<Action<R>> {
        let mut out = Vec::new();
        self.enabled = enabled;
        if !enabled {
            if let Some(run) = self.running.take() {
                out.push(Action::Cancel { generation: run.generation });
            }
        }
        out.extend(self.status_action());
        out
    }

    /// A render started: it synthesizes what it needs itself; background stops and waits.
    pub fn render_started(&mut self) -> Vec<Action<R>> {
        let mut out = Vec::new();
        self.rendering = true;
        if let Some(run) = self.running.take() {
            out.push(Action::Cancel { generation: run.generation });
        }
        out.extend(self.status_action());
        out
    }

    /// The render is over (the editor resolves again; what is still pending then goes next).
    pub fn render_finished(&mut self, now_ms: u64) -> Vec<Action<R>> {
        self.rendering = false;
        if let Some(w) = &mut self.want {
            w.due_ms = now_ms + SETTLE_MS;
        }
        self.status_action().into_iter().collect()
    }

    pub fn status(&self) -> Status {
        let (unavailable, reason) = self.want.as_ref().map_or((0, None), |w| (w.unavailable, w.reason.clone()));
        let pending = self.want.as_ref().map_or(0, |w| w.pending.len());
        let s = |state, done, total, message| Status { state, done, total, unavailable, message };
        if !self.enabled {
            return s(Phase::Off, 0, pending, None);
        }
        if let Some(run) = &self.running {
            return s(Phase::Running, run.done, run.scenes.len(), None);
        }
        if pending > 0 {
            return s(if self.rendering { Phase::Paused } else { Phase::Waiting }, 0, pending, None);
        }
        if let Some(message) = &self.failure {
            return s(Phase::Failed, 0, 0, Some(message.clone()));
        }
        if unavailable > 0 {
            return s(Phase::Unavailable, 0, 0, reason);
        }
        if let Some(n) = self.just_done {
            return s(Phase::Done, n, n, None);
        }
        s(Phase::Idle, 0, 0, None)
    }

    /// The status, when it changed since the last one sent.
    fn status_action(&mut self) -> Option<Action<R>> {
        let now = self.status();
        (self.last.as_ref() != Some(&now)).then(|| {
            self.last = Some(now.clone());
            Action::Emit(now)
        })
    }
}

// ---- The driver ---------------------------------------------------------------------------------

/// What a run needs: the timeline as the editor resolved it, its project, the panel's options.
#[derive(Debug, Clone)]
pub struct Request {
    pub timeline_json: String,
    pub project: Option<PathBuf>,
    pub options: PanelOptions,
}

/// Kept for the app's lifetime (`app.manage`).
pub struct Synth {
    machine: Mutex<Machine<Request>>,
    /// The running job's cancel handle, by generation.
    jobs: Mutex<HashMap<u64, Arc<CancelHandle>>>,
    /// The running job's cache files, to count for progress.
    watch: Mutex<Option<(u64, Vec<PathBuf>)>>,
    ticker: OnceLock<()>,
    prefs_loaded: OnceLock<()>,
}

impl Default for Synth {
    fn default() -> Self {
        Self {
            machine: Mutex::new(Machine::new(true)),
            jobs: Mutex::default(),
            watch: Mutex::default(),
            ticker: OnceLock::new(),
            prefs_loaded: OnceLock::new(),
        }
    }
}

fn now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

fn synth(app: &AppHandle) -> Option<tauri::State<'_, Synth>> {
    let s = app.try_state::<Synth>()?;
    s.prefs_loaded.get_or_init(|| {
        let on = read_prefs(app).background_narration;
        lock(&s.machine).set_enabled(on);
    });
    Some(s)
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Called by `resolve_timeline` after a successful `fast` resolution.
pub fn observe(app: &AppHandle, request: Request, public_dir: PathBuf, speech: Vec<SpeechItem>) {
    let Some(state) = synth(app) else { return };
    let Ok(mut timeline) = serde_json::from_str::<VideoTimeline>(&request.timeline_json) else { return };
    // Measurement keys are made from paths, as the resolve that called this made them.
    crate::paths::resolve_ids_lenient(&mut timeline, request.project.as_deref());
    let Ok(env) = crate::resolve::measure_env(&request.options, timeline.settings.as_ref(), request.project.clone(), public_dir, Arc::default()) else {
        return;
    };
    let (files, reason) = narration_files(&timeline, &env);
    let mut spoken = Spoken::from_files(&files);
    if env.cfg.word_subtitles.auto_subtitles != vimmer_scheduler::AutoSubtitles::Off {
        spoken.extend(Spoken::from_speech(&speech));
    }
    let actions = lock(&state.machine).observe(request, &spoken, reason, now_ms());
    apply(app, &state, actions);
    start_ticker(app, &state);
}

pub fn render_started(app: &AppHandle) {
    if let Some(state) = synth(app) {
        let actions = lock(&state.machine).render_started();
        apply(app, &state, actions);
    }
}

pub fn render_finished(app: &AppHandle) {
    if let Some(state) = synth(app) {
        let actions = lock(&state.machine).render_finished(now_ms());
        apply(app, &state, actions);
    }
}

fn start_ticker(app: &AppHandle, state: &Synth) {
    state.ticker.get_or_init(|| {
        let app = app.clone();
        // A plain thread: the policy is cheap and the jobs it starts run on the async runtime.
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(TICK);
                let Some(state) = app.try_state::<Synth>() else { return };
                let mut actions = lock(&state.machine).tick(now_ms());
                let watched = lock(&state.watch).clone();
                if let Some((generation, files)) = watched {
                    let done = files.iter().filter(|f| f.is_file()).count();
                    actions.extend(lock(&state.machine).progress(generation, done));
                }
                apply(&app, &state, actions);
            }
        });
    });
}

fn apply(app: &AppHandle, state: &Synth, actions: Vec<Action<Request>>) {
    for action in actions {
        match action {
            Action::Emit(status) => {
                let _ = app.emit(PROGRESS_EVENT, status);
            }
            Action::Cancel { generation } => {
                if let Some(cancel) = lock(&state.jobs).remove(&generation) {
                    cancel.cancel();
                }
            }
            Action::Start { generation, request, scenes } => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    let outcome = run(&app, generation, request, scenes).await;
                    if let Some(state) = app.try_state::<Synth>() {
                        lock(&state.jobs).remove(&generation);
                        let mut watch = lock(&state.watch);
                        if watch.as_ref().is_some_and(|(g, _)| *g == generation) {
                            *watch = None;
                        }
                        drop(watch);
                        let actions = lock(&state.machine).finished(generation, outcome, now_ms());
                        apply(&app, &state, actions);
                    }
                });
            }
        }
    }
}

/// One run: the render's narration code (`preview_narration`, one of the preview slots) on the
/// strict lane, for `scenes` only.
async fn run(app: &AppHandle, generation: u64, request: Request, scenes: Vec<String>) -> Outcome {
    let (Some(state), Some(resolve)) = (app.try_state::<Synth>(), app.try_state::<crate::resolve::ResolveState>()) else {
        return Outcome::Cancelled;
    };
    let ticket = resolve.strict_lane().begin();
    lock(&state.jobs).insert(generation, ticket.cancel.clone());
    let public_dir = crate::render::default_remotion_dir().join("public");
    let mut timeline: VideoTimeline = match serde_json::from_str(&request.timeline_json) {
        Ok(t) => t,
        Err(e) => return Outcome::Failed(format!("The timeline is not valid JSON: {e}")),
    };
    crate::paths::resolve_ids_lenient(&mut timeline, request.project.as_deref());
    let mut env = match crate::resolve::measure_env(&request.options, timeline.settings.as_ref(), request.project.clone(), public_dir.clone(), Arc::default()) {
        Ok(env) => env,
        Err(e) => return Outcome::Failed(e),
    };
    let (files, _) = narration_files(&timeline, &env);
    let (speech, scenes): (Vec<String>, Vec<String>) = scenes.into_iter().partition(|s| s.starts_with(SPEECH_PREFIX));
    let mut watched: Vec<PathBuf> = files
        .iter()
        .filter(|f| scenes.contains(&f.scene))
        .filter_map(|f| f.public_rel.as_ref().map(|r| public_dir.join(r)))
        .collect();
    watched.extend(speech.iter().map(|s| PathBuf::from(&s[SPEECH_PREFIX.len()..])));
    *lock(&state.watch) = Some((generation, watched));
    // Kokoro writes its batch file into the work dir: one of its own.
    let work = match app.path().app_cache_dir() {
        Ok(dir) => dir.join(format!("narrate-{}", crate::render::unix_millis())),
        Err(e) => return Outcome::Failed(format!("No cache folder: {e}")),
    };
    env.cfg.work_dir = work.clone();
    let _ = std::fs::create_dir_all(&work);
    let ctx = RenderContext { cancel: ticket.cancel.clone(), progress: Arc::new(|_| {}) };
    let mut result = Ok(());
    if !scenes.is_empty() {
        result = preview_narration(&timeline, Some(&scenes), &env.cfg, env.speech.clone(), env.probe.clone(), &ctx)
            .await
            .map(|_| ());
    }
    let _ = std::fs::remove_dir_all(&work);
    if result.is_ok() && !speech.is_empty() {
        // Recognition (step 11): what derived subtitles wait for; never synthesizes.
        env.ctx = ctx.clone();
        result = vimmer_scheduler::recognize_speech(&timeline, &env).await.map(|_| ()).map_err(|e| e.to_string());
    }
    if ticket.cancel.is_cancelled() {
        return Outcome::Cancelled;
    }
    match result {
        Ok(()) => Outcome::Synthesized,
        Err(e) => Outcome::Failed(e),
    }
}

// ---- The preference -----------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Prefs {
    #[serde(default = "on")]
    background_narration: bool,
}

fn on() -> bool {
    true
}

impl Default for Prefs {
    fn default() -> Self {
        Self { background_narration: true }
    }
}

fn prefs_file(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|d| d.join("preferences.json"))
}

fn read_prefs(app: &AppHandle) -> Prefs {
    prefs_file(app)
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// What the narration bar shows for the preference.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundView {
    pub enabled: bool,
    pub status: Status,
}

#[tauri::command]
pub fn background_narration(app: AppHandle) -> Result<BackgroundView, String> {
    let state = synth(&app).ok_or("Background synthesis is not set up.")?;
    let m = lock(&state.machine);
    Ok(BackgroundView { enabled: m.enabled(), status: m.status() })
}

#[tauri::command]
pub fn set_background_narration(app: AppHandle, enabled: bool) -> Result<BackgroundView, String> {
    let state = synth(&app).ok_or("Background synthesis is not set up.")?;
    if let Some(file) = prefs_file(&app) {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let mut prefs = read_prefs(&app);
        prefs.background_narration = enabled;
        let body = serde_json::to_string_pretty(&prefs).map_err(|e| e.to_string())? + "\n";
        std::fs::write(&file, body).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    let actions = lock(&state.machine).set_enabled(enabled);
    apply(&app, &state, actions);
    start_ticker(&app, &state);
    let m = lock(&state.machine);
    Ok(BackgroundView { enabled: m.enabled(), status: m.status() })
}

// ---- Tests: the policy, without threads ---------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn spoken(list: &[(&str, &str, bool)]) -> Vec<Spoken> {
        list.iter()
            .map(|&(id, key, measured)| Spoken { id: id.into(), key: key.into(), measured, available: true })
            .collect()
    }

    fn starts(actions: &[Action<&'static str>]) -> Vec<(u64, &'static str, Vec<String>)> {
        actions
            .iter()
            .filter_map(|a| match a {
                Action::Start { generation, request, scenes } => Some((*generation, *request, scenes.clone())),
                _ => None,
            })
            .collect()
    }

    fn cancels(actions: &[Action<&'static str>]) -> Vec<u64> {
        actions.iter().filter_map(|a| if let Action::Cancel { generation } = a { Some(*generation) } else { None }).collect()
    }

    fn emitted(actions: &[Action<&'static str>]) -> Vec<Status> {
        actions.iter().filter_map(|a| if let Action::Emit(s) = a { Some(s.clone()) } else { None }).collect()
    }

    fn state(m: &Machine<&'static str>) -> (Phase, usize, usize) {
        let s = m.status();
        (s.state, s.done, s.total)
    }

    #[test]
    fn waits_for_edits_to_settle_then_synthesizes_once_and_reports_progress() {
        let mut m = Machine::new(true);
        let a = m.observe("v1", &spoken(&[("a", "k1", false), ("b", "k2", false), ("c", "k3", true)]), None, 0);
        assert_eq!(emitted(&a), vec![Status { state: Phase::Waiting, done: 0, total: 2, unavailable: 0, message: None }]);
        assert!(m.tick(1_999).is_empty(), "not before 2 s");
        // Another edit elsewhere (same pending scenes and keys) does not push the start back.
        assert!(m.observe("v2", &spoken(&[("a", "k1", false), ("b", "k2", false), ("c", "k3", true)]), None, 1_500).is_empty());
        let started = m.tick(2_000);
        assert_eq!(starts(&started), vec![(1, "v2", vec!["a".to_string(), "b".to_string()])]);
        assert_eq!(state(&m), (Phase::Running, 0, 2));
        assert!(m.tick(2_250).is_empty(), "never two at once");
        assert_eq!(emitted(&m.progress(1, 1)), vec![Status { state: Phase::Running, done: 1, total: 2, unavailable: 0, message: None }]);
        assert!(m.progress(1, 1).is_empty(), "same count: nothing new to say");
        let done = m.finished(1, Outcome::Synthesized, 3_000);
        assert_eq!(emitted(&done)[0].state, Phase::Done);
        // The editor's resolution still says estimated until it resolves again: not restarted.
        assert!(m.observe("v2", &spoken(&[("a", "k1", false), ("b", "k2", false)]), None, 3_100).is_empty());
        assert!(m.tick(10_000).is_empty());
        // It resolves again: measured. Nothing more to do.
        m.observe("v2", &spoken(&[("a", "k1", true), ("b", "k2", true)]), None, 3_200);
        assert!(m.tick(20_000).is_empty());
    }

    #[test]
    fn typing_in_a_pending_scene_restarts_the_wait() {
        let mut m = Machine::new(true);
        m.observe("v1", &spoken(&[("a", "k1", false)]), None, 0);
        // Every keystroke changes the key: the 2 s start from the last one.
        m.observe("v2", &spoken(&[("a", "k1x", false)]), None, 1_500);
        assert!(m.tick(2_000).is_empty());
        m.observe("v3", &spoken(&[("a", "k1xy", false)]), None, 3_000);
        assert!(m.tick(4_999).is_empty());
        assert_eq!(starts(&m.tick(5_000)), vec![(1, "v3", vec!["a".to_string()])]);
    }

    #[test]
    fn an_edit_of_a_scene_being_synthesized_cancels_and_restarts() {
        let mut m = Machine::new(true);
        m.observe("v1", &spoken(&[("a", "k1", false), ("b", "k2", false)]), None, 0);
        assert_eq!(starts(&m.tick(2_000)).len(), 1);
        // `b` gets measured mid-run (a file appeared): no change of text or voice, carry on.
        assert!(cancels(&m.observe("v1", &spoken(&[("a", "k1", false), ("b", "k2", true)]), None, 2_500)).is_empty());
        // The text of `a` changes: its run is cancelled…
        let acts = m.observe("v2", &spoken(&[("a", "k1-new", false), ("b", "k2", true)]), None, 3_000);
        assert_eq!(cancels(&acts), vec![1]);
        assert_eq!(state(&m), (Phase::Waiting, 0, 1));
        // …its late end is ignored…
        assert!(m.finished(1, Outcome::Cancelled, 3_100).is_empty());
        // …and a new run starts once the edit settles, with the new text.
        assert!(m.tick(4_999).is_empty());
        assert_eq!(starts(&m.tick(5_000)), vec![(2, "v2", vec!["a".to_string()])]);
        // Deleting the scene being synthesized cancels too.
        assert_eq!(cancels(&m.observe("v3", &spoken(&[("b", "k2", true)]), None, 5_100)), vec![2]);
        assert_eq!(state(&m), (Phase::Idle, 0, 0));
    }

    #[test]
    fn a_render_cancels_and_holds_background_synthesis() {
        let mut m = Machine::new(true);
        m.observe("v1", &spoken(&[("a", "k1", false)]), None, 0);
        m.tick(2_000);
        let acts = m.render_started();
        assert_eq!(cancels(&acts), vec![1]);
        assert_eq!(state(&m), (Phase::Paused, 0, 1));
        assert!(m.tick(60_000).is_empty(), "nothing while rendering");
        m.render_finished(60_000);
        assert!(m.tick(61_000).is_empty(), "the editor resolves again first");
        assert_eq!(starts(&m.tick(62_000)), vec![(2, "v1", vec!["a".to_string()])]);
    }

    #[test]
    fn switched_off_it_does_nothing_and_stops_a_run() {
        let mut m = Machine::new(true);
        m.observe("v1", &spoken(&[("a", "k1", false)]), None, 0);
        m.tick(2_000);
        assert_eq!(cancels(&m.set_enabled(false)), vec![1]);
        assert_eq!(state(&m), (Phase::Off, 0, 1));
        assert!(m.tick(9_000).is_empty());
        m.set_enabled(true);
        assert_eq!(starts(&m.tick(9_250)).len(), 1);
        let mut off = Machine::new(false);
        off.observe("v1", &spoken(&[("a", "k1", false)]), None, 0);
        assert!(off.tick(10_000).is_empty());
    }

    #[test]
    fn without_an_engine_it_stays_quiet_and_a_failure_is_not_retried() {
        let mut m = Machine::new(true);
        let kokoro = vec![Spoken { id: "a".into(), key: "kokoro:af:1".into(), measured: false, available: false }];
        let acts = m.observe("v1", &kokoro, Some("Kokoro could not be located".into()), 0);
        assert_eq!(
            emitted(&acts),
            vec![Status { state: Phase::Unavailable, done: 0, total: 0, unavailable: 1, message: Some("Kokoro could not be located".into()) }]
        );
        assert!(m.tick(10_000).is_empty());
        // The same again after every edit: said once.
        assert!(m.observe("v2", &kokoro, Some("Kokoro could not be located".into()), 100).is_empty());

        let mut m = Machine::new(true);
        m.observe("v1", &spoken(&[("a", "k1", false)]), None, 0);
        m.tick(2_000);
        let acts = m.finished(1, Outcome::Failed("say failed".into()), 2_500);
        assert_eq!(emitted(&acts)[0].state, Phase::Failed);
        m.observe("v1", &spoken(&[("a", "k1", false)]), None, 3_000);
        assert!(m.tick(30_000).is_empty(), "not retried for the same text");
        // A new text is tried again.
        m.observe("v2", &spoken(&[("a", "k9", false)]), None, 31_000);
        assert_eq!(starts(&m.tick(33_000)).len(), 1);
    }

    /// What a background run makes is what the editor's next `fast` resolution measures: the
    /// same cache file (found by name, no synthesis), probed once and then read from
    /// `generated/tts/lengths.json`. Real `say` and ffmpeg (skipped without them).
    #[test]
    fn the_next_fast_resolution_measures_what_was_synthesized() {
        let path = crate::render::user_path();
        let (say, ffmpeg) = (crate::render::find_in_path("say", &path), crate::render::find_in_path("ffmpeg", &path));
        if !say.is_file() || !ffmpeg.is_file() {
            eprintln!("skipped: needs `say` and ffmpeg");
            return;
        }
        let root = std::env::temp_dir().join(format!("vimmer-synth-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let public = root.join("public");
        std::fs::create_dir_all(&public).unwrap();
        let timeline = serde_json::json!({"fps": 30, "resolution": {"width": 1920, "height": 1080}, "scenes": [
            {"id": "a", "duration_ms": 500, "text": "Background synthesis", "narration": {"voice": "Samantha"}},
            {"id": "b", "duration_ms": 500, "text": "Still estimated", "narration": {"voice": "Samantha"}}]});
        let options = PanelOptions { tts: Some("say".into()), ..PanelOptions::default() };
        let args = || crate::resolve::ResolveArgs {
            timeline_json: timeline.to_string(),
            project_dir: None,
            mode: None,
            options: options.clone(),
        };
        let state = crate::resolve::ResolveState::default();
        let fast = || tauri::async_runtime::block_on(crate::resolve::resolve_in(&state, args(), None, public.clone()));
        let v = fast();
        assert_eq!(v["measurements"]["speech"]["a"]["estimated"], true, "{v}");

        // A background run for `a` (what `run` does, without the app).
        let tl: VideoTimeline = serde_json::from_value(timeline.clone()).unwrap();
        let mut env = crate::resolve::measure_env(&options, tl.settings.as_ref(), None, public.clone(), Arc::default()).unwrap();
        let (files, _) = narration_files(&tl, &env);
        let spoken = Spoken::from_files(&files);
        assert!(spoken.iter().all(|s| !s.measured && s.available), "{spoken:?}");
        env.cfg.work_dir = root.join("work");
        std::fs::create_dir_all(&env.cfg.work_dir).unwrap();
        let only = vec!["a".to_string()];
        tauri::async_runtime::block_on(preview_narration(&tl, Some(&only), &env.cfg, env.speech.clone(), env.probe.clone(), &RenderContext::silent())).unwrap();
        assert!(public.join(files[0].public_rel.as_ref().unwrap()).is_file(), "the watched file");

        let v = fast();
        let a = &v["measurements"]["speech"]["a"];
        assert_eq!(a["estimated"], false, "{v}");
        assert_eq!(a["source"], files[0].public_rel.as_deref().unwrap());
        assert_eq!(v["measurements"]["speech"]["b"]["estimated"], true);
        assert_eq!(v["resolved"]["scenes"][0]["estimated"], false);
        assert_eq!(v["stats"]["synthesized"], 0, "fast never synthesizes");
        assert_eq!(v["stats"]["probes"], 1, "{}", v["stats"]);
        // Again: from the length index, no process.
        let v = fast();
        assert_eq!((v["stats"]["index_hits"].as_u64(), v["stats"]["probes"].as_u64()), (Some(1), Some(0)), "{}", v["stats"]);
        assert!(public.join("generated/tts/lengths.json").is_file());
        // And the policy sees it as measured now.
        let (files, _) = narration_files(&tl, &env);
        assert!(files[0].cached && !files[1].cached);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_status_serializes_for_the_editor() {
        let s = Status { state: Phase::Running, done: 3, total: 7, unavailable: 0, message: None };
        assert_eq!(serde_json::to_value(&s).unwrap(), serde_json::json!({"state": "running", "done": 3, "total": 7, "unavailable": 0}));
    }
}
