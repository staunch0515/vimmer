//! Renders the timeline from the desktop app. Progress and the final result are sent to the
//! webview as events; only one render runs at a time. The render panel's options and the
//! timeline's own `settings` become a scheduler config through [`scheduler_config`], i.e.
//! `vimmer_scheduler::RenderOptions::config`, the same builder the CLI uses (so a panel override
//! beats the timeline, which beats `$VIMMER_TTS`), and `check_before_render` runs the
//! `vimmer check` rules on the timeline first.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use vimmer_dsl::VideoTimeline;
use vimmer_check::{check_timeline, CheckOptions, Report};
use vimmer_media::{FfmpegProbe, SaySpeech, Speech, TtsEngine};
use vimmer_scheduler::{
    render_timeline_with, resolve_without_render, AutoSubtitles, CancelHandle, MeasureEnv, MeasureMode, ProbeMemo,
    Progress, RenderContext, RenderOptions, SchedulerConfig, SchedulerError,
};

pub const PROGRESS_EVENT: &str = "render-progress";
pub const FINISHED_EVENT: &str = "render-finished";
/// The render stopped before rendering: the measured time needs the user's look (design B.1).
/// Also in `render-finished` as `needsReview`.
pub const NEEDS_REVIEW_EVENT: &str = "render-needs-review";

#[derive(Default)]
pub struct RenderState {
    current: Mutex<Option<Arc<CancelHandle>>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartArgs {
    /// The timeline as the editor holds it, including unsaved edits.
    pub timeline_json: String,
    /// Destination MP4 path, chosen by the user. May be left out for a project: the render then
    /// goes to `<project>/renders/<date-time>.mp4`.
    #[serde(default)]
    pub output: Option<String>,
    /// The render panel's choices. Missing fields keep the CLI's defaults.
    #[serde(default)]
    pub options: PanelOptions,
    /// The Studio project being rendered. Its files win over the public folder, and the finished
    /// render is added to its history. Missing: a plain timeline file, rendered as before.
    #[serde(default)]
    pub project_dir: Option<String>,
    /// The time the editor showed when Render was pressed: a `vimmer-seen/1` digest
    /// (`docs/P1-解析接口.md` section 7). The render compares the time it measures with it before
    /// rendering. Missing: rendered without comparing, as before.
    #[serde(default)]
    pub seen: Option<serde_json::Value>,
}

/// What the render panel sends; mirrors `toPanelArgs` in remotion-renderer/editor/src/renderOptions.ts.
/// Every field is optional so an older editor (or an empty object) renders like the CLI without
/// flags.
///
/// `tts`, `autoSubtitles`, `wordSubtitles` and `whisperLanguage` are overrides, like the CLI's
/// flags: given, they beat the timeline's `settings` for this call only. The editor no longer
/// sends them (it keeps these choices in the timeline, design B.4); an older editor still may.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PanelOptions {
    /// `say` or `kokoro`. Missing: the timeline's `settings.tts.engine`, else `$VIMMER_TTS` (from
    /// the login shell too), else Kokoro.
    pub tts: Option<String>,
    /// `off`, `on` or `all`. Missing: the timeline's setting, else `off`.
    pub auto_subtitles: Option<String>,
    /// Missing: the timeline's setting, else on.
    pub word_subtitles: Option<bool>,
    pub chunk_ms: Option<u64>,
    pub preprocess_jobs: Option<usize>,
    pub render_jobs: Option<usize>,
    /// A whisper code or `auto`. Missing or empty: the timeline's setting, else guessed from the
    /// text.
    pub whisper_language: Option<String>,
    /// The narrator avatar: `show` (default: ready clips, missing ones left out), `require` (stop
    /// when a clip is missing, 「必须带数字人」) or `off` (「不带数字人渲染」).
    pub avatar: Option<String>,
    /// The user agreed to the cost of the paid (Azure) clips this makes.
    #[serde(default)]
    pub allow_paid_voices: Option<bool>,
}

/// Defaults the panel shows before the user picks anything.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderDefaults {
    /// The engine a render uses without a choice: `$VIMMER_TTS`, else Kokoro.
    pub tts: &'static str,
    /// Whether that came from `$VIMMER_TTS`.
    pub tts_from_env: bool,
    pub chunk_ms: u64,
    pub preprocess_jobs: usize,
    pub render_jobs: usize,
}

/// Environment variables the scheduler reads. A GUI app started from Finder does not inherit
/// them, so values from the login shell fill the gaps (only these names are ever read).
const SHELL_VARS: [&str; 7] = [
    "VIMMER_TTS",
    "VIMMER_AVATAR_HOME",
    "VIMMER_KOKORO_PYTHON",
    "VIMMER_KOKORO_MODELS",
    "VIMMER_WHISPER_CLI",
    "VIMMER_WHISPER_MODEL",
    "VIMMER_LLM_PYTHON",
];

/// Turns the panel's choices into render options (overrides only where the panel gave one).
/// `env` looks up a `VIMMER_*` variable. Machine values the panel leaves at "default" (chunk
/// length, image and render jobs) come from 偏好设置 (`prefs.rs`), else the CLI's defaults.
pub fn render_options(panel: &PanelOptions, env: &dyn Fn(&str) -> Option<String>) -> Result<RenderOptions, String> {
    render_options_with(panel, env, &crate::prefs::render_defaults())
}

/// [`render_options`] with given machine defaults.
pub fn render_options_with(
    panel: &PanelOptions,
    env: &dyn Fn(&str) -> Option<String>,
    machine: &crate::prefs::RenderMachineDefaults,
) -> Result<RenderOptions, String> {
    let tts = match panel.tts.as_deref() {
        Some(name) => Some(TtsEngine::parse(name).ok_or_else(|| format!("Unknown voice engine `{name}`."))?),
        None => None,
    };
    let mut opts = RenderOptions {
        tts,
        chunk_ms: machine.chunk_ms,
        preprocess_jobs: machine.image_jobs,
        render_jobs: machine.render_jobs,
        ..RenderOptions::default()
    };
    if let Some(mode) = &panel.auto_subtitles {
        opts.auto_subtitles = Some(match mode.as_str() {
            "off" => AutoSubtitles::Off,
            "on" => AutoSubtitles::On,
            "all" => AutoSubtitles::All,
            other => return Err(format!("Unknown auto-subtitles mode `{other}`.")),
        });
    }
    opts.word_subtitles = panel.word_subtitles;
    if let Some(ms) = panel.chunk_ms {
        if ms < 1000 {
            return Err("Chunk size must be at least 1000 ms.".into());
        }
        opts.chunk_ms = ms;
    }
    if let Some(n) = panel.preprocess_jobs {
        opts.preprocess_jobs = n.max(1);
    }
    if let Some(n) = panel.render_jobs {
        opts.render_jobs = n.max(1);
    }
    opts.whisper_language = panel.whisper_language.as_deref().map(str::trim).filter(|l| !l.is_empty()).map(String::from);
    let path = |name: &str| env(name).filter(|v| !v.trim().is_empty()).map(PathBuf::from);
    opts.kokoro_python = path("VIMMER_KOKORO_PYTHON");
    opts.kokoro_models = path("VIMMER_KOKORO_MODELS");
    opts.whisper_cli = path("VIMMER_WHISPER_CLI");
    opts.whisper_model = path("VIMMER_WHISPER_MODEL");
    opts.allow_paid_voices = panel.allow_paid_voices.unwrap_or(false);
    Ok(opts)
}

/// The scheduler config for the panel's choices and a timeline with `settings`: panel overrides >
/// the timeline's settings > `$VIMMER_TTS` (process or login shell, through `env`) > the default
/// (`vimmer_scheduler::RenderOptions::config`). Every desktop entry point builds its config here:
/// the render, the pre-render check, `resolve_timeline`, background synthesis and "Listen".
pub fn scheduler_config(
    panel: &PanelOptions,
    settings: Option<&vimmer_dsl::Settings>,
    env: &dyn Fn(&str) -> Option<String>,
    work_dir: PathBuf,
    output: PathBuf,
    remotion_dir: PathBuf,
) -> Result<SchedulerConfig, String> {
    let mut cfg = render_options(panel, env)?.config(settings, env, work_dir, output, remotion_dir);
    // An installed app renders with its own Node.
    cfg.node = crate::runtime::node();
    // Azure's key, when the environment above did not give it (the app started from Finder).
    if cfg.tts.azure.is_none() {
        cfg.tts.azure = crate::paid_voices::azure_key();
    }
    Ok(cfg)
}

/// The panel's avatar choice; missing: `show`, as the CLI without `--avatar`.
pub fn avatar_mode(panel: &PanelOptions) -> Result<vimmer_scheduler::AvatarMode, String> {
    match panel.avatar.as_deref() {
        None => Ok(vimmer_scheduler::AvatarMode::Show),
        Some(m) => vimmer_scheduler::AvatarMode::parse(m).ok_or_else(|| format!("Unknown avatar mode `{m}`.")),
    }
}

/// `$VIMMER_TTS` when it names an engine, else Kokoro (scenes that name a `say` voice still use
/// `say`); and whether the variable decided it.
pub(crate) fn default_engine(env: &dyn Fn(&str) -> Option<String>) -> (TtsEngine, bool) {
    let e = RenderOptions::default().effective(None, env);
    (e.tts, e.tts_from == vimmer_scheduler::Source::Env)
}

#[tauri::command]
pub fn render_defaults() -> RenderDefaults {
    let (engine, from_env) = default_engine(&vimmer_env);
    // The panel's "default" is the preference when one is set (偏好设置), else the CLI's.
    let d = crate::prefs::render_defaults();
    RenderDefaults {
        tts: engine.as_str(),
        tts_from_env: from_env,
        chunk_ms: d.chunk_ms,
        preprocess_jobs: d.image_jobs,
        render_jobs: d.render_jobs,
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckArgs {
    pub timeline_json: String,
    /// An engine override (an older editor sends the panel's engine). Missing: as the render
    /// chooses it (the timeline's `settings`, else `$VIMMER_TTS`, else Kokoro).
    pub tts: Option<String>,
    /// The Studio project the timeline belongs to, so its own files are found. Missing: only the
    /// public folder is looked in, as before.
    #[serde(default)]
    pub project_dir: Option<String>,
}

/// The `vimmer check` rules on the timeline as the editor holds it (the same report as
/// `vimmer check --json`, without a rendered file and without synthesizing narration).
#[tauri::command]
pub async fn check_before_render(app: AppHandle, args: CheckArgs) -> Result<Report, String> {
    let project = match &args.project_dir {
        Some(dir) => Some(crate::studio::studio(&app)?.project(dir)?),
        None => None,
    };
    check_timeline_in(args, project).await
}

/// The check, with the project folder already resolved.
pub async fn check_timeline_in(args: CheckArgs, project: Option<PathBuf>) -> Result<Report, String> {
    let public_dir = Some(default_remotion_dir().join("public")).filter(|p| p.is_dir());
    check_with_public_dir(args, project, public_dir).await
}

/// The check against a given public folder. The timeline's time is resolved first, as the render
/// will resolve it (`Fast`: what the narration and beat caches know, the rest estimated; beats not
/// cached yet are detected into the cache, as the check always did), and the check reads
/// narration stretches, text pages, clip fits and cuts from that (`CheckOptions::resolved`). A
/// project's own files are staged into the public folder the way a project render stages them
/// (a project file wins over a public one), so the check reads exactly the files the render will,
/// and findings name them by the paths the timeline uses.
pub async fn check_with_public_dir(
    args: CheckArgs,
    project: Option<PathBuf>,
    public_dir: Option<PathBuf>,
) -> Result<Report, String> {
    let mut timeline: VideoTimeline =
        serde_json::from_str(&args.timeline_json).map_err(|e| format!("The timeline is not valid JSON: {e}"))?;
    // Files named by id become their current paths first, as in the render; an id that names no
    // file is an error finding.
    let dirs: Vec<PathBuf> = project.iter().cloned().collect();
    let (_, id_errors) = vimmer_scheduler::localize::resolve_asset_refs(&mut timeline, &dirs, &mut Vec::new());
    let id_findings = vimmer_check::asset_id_findings(&id_errors);
    let panel = PanelOptions { tts: args.tts.clone(), ..PanelOptions::default() };
    let tts = render_options(&panel, &vimmer_env)?.effective(timeline.settings.as_ref(), &vimmer_env).tts;
    let ffmpeg = crate::prefs::ffmpeg();
    let resolved = match &public_dir {
        Some(public) => resolve_for_check(&timeline, &panel, project.as_deref(), public, &ffmpeg).await,
        None => None,
    };
    let opts = CheckOptions { public_dir, rendered: None, ffmpeg, tts, resolved };
    // Staging hashes the files and the asset checks read them; keep that off the main thread.
    tauri::async_runtime::spawn_blocking(move || {
        let mut timeline = timeline;
        let renamed = match (&project, &opts.public_dir) {
            (Some(dir), Some(public)) => {
                vimmer_scheduler::localize::stage_project_for_check(&mut timeline, dir, public)
            }
            _ => Vec::new(),
        };
        let mut findings = id_findings;
        findings.extend(check_timeline(&timeline, &opts));
        vimmer_check::restore_paths(&mut findings, &renamed);
        Report::new(findings, None, None)
    })
    .await
    .map_err(|e| format!("The check stopped: {e}"))
}

/// Lengths of asset files probed by earlier checks (by path, size and change time), so checking
/// again after an edit does not probe unchanged files.
fn check_memo() -> Arc<ProbeMemo> {
    static MEMO: OnceLock<Arc<ProbeMemo>> = OnceLock::new();
    MEMO.get_or_init(Arc::default).clone()
}

/// `resolve_without_render(Fast)` for the check, set up as `resolve_timeline` sets it up for the
/// same engine and project (`resolve.rs`). When the result waits for the music's beats, they are
/// detected into the render's beat cache and the timeline resolved again. `None` when it cannot
/// be resolved: the check then estimates, as before.
async fn resolve_for_check(
    timeline: &VideoTimeline,
    panel: &PanelOptions,
    project: Option<&Path>,
    public: &Path,
    ffmpeg: &Path,
) -> Option<vimmer_dsl::resolve::ResolvedTimeline> {
    let unused = std::env::temp_dir().join("vimmer-check-unused");
    let mut cfg = scheduler_config(
        panel,
        timeline.settings.as_ref(),
        &vimmer_env,
        unused.clone(),
        unused.join("unused.mp4"),
        default_remotion_dir(),
    )
    .ok()?;
    cfg.public_dir = public.to_path_buf();
    let path = user_path();
    cfg.ffmpeg = ffmpeg.to_path_buf();
    cfg.child_path = Some(path.clone());
    if let Some(dir) = project {
        cfg.project_files_first(dir.to_path_buf());
    }
    let mut env =
        MeasureEnv::with_system_tools(cfg, project.map(Path::to_path_buf), Some(find_in_path("say", &path)));
    env.memo = check_memo();
    let mut resolved = resolve_without_render(timeline, &env, MeasureMode::Fast).await.ok()?.resolved;
    if let Some(rel) = vimmer_check::sfx::beats_to_detect(&resolved) {
        let file = project.map(|p| p.join(&rel)).filter(|f| f.is_file()).unwrap_or_else(|| public.join(&rel));
        let (ffmpeg, cache) = (ffmpeg.to_path_buf(), public.join("generated").join("beats"));
        // A failure is reported by the beat check itself (`beats.undetected`).
        let detected = tauri::async_runtime::spawn_blocking(move || vimmer_media::detect_beats_cached(&ffmpeg, &file, &cache))
            .await
            .is_ok_and(|r| r.is_ok());
        if detected {
            if let Ok(r) = resolve_without_render(timeline, &env, MeasureMode::Fast).await {
                resolved = r.resolved;
            }
        }
    }
    Some(resolved)
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Finished {
    pub ok: bool,
    pub cancelled: bool,
    pub output: Option<String>,
    pub error: Option<String>,
    /// For a project render: its new history entry and the project as the Home screen shows it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub render: Option<crate::studio::RenderRecord>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<crate::studio::ProjectSummary>,
    /// What the render noted (which music track, a project file used instead of a public one).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// The render went on although some scenes (shown as estimates) measured other lengths than
    /// shown, within the tolerance: which ones ("3 个场景的时长与预览不同").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_changes: Option<vimmer_scheduler::resolution::TimeChanges>,
    /// The render stopped before rendering: the scenes whose length differs and why. The editor
    /// asks "按新的时长渲染" / "取消"; the measurements are cached, so it resolves again first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needs_review: Option<vimmer_scheduler::resolution::TimeReview>,
    /// A finished render: how many chunks came from the render cache and how many were rendered
    /// (「复用 9 块，渲染 3 块」).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chunks: Option<ChunkCounts>,
}

/// Chunks of a finished render: taken from the render cache, and rendered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChunkCounts {
    pub reused: usize,
    pub rendered: usize,
}

impl ChunkCounts {
    pub fn of(report: &vimmer_scheduler::RunReport) -> Self {
        Self { reused: report.reused_chunks, rendered: report.rendered_chunks() }
    }
}

/// The render panel's options as the history keeps them, with the chunk counts under
/// `chunkCache` (`{"reused": 9, "rendered": 3}`).
pub fn history_options(panel: serde_json::Value, counts: ChunkCounts) -> serde_json::Value {
    let mut map = match panel {
        serde_json::Value::Object(map) => map,
        _ => serde_json::Map::new(),
    };
    map.insert("chunkCache".into(), serde_json::to_value(counts).unwrap_or_default());
    serde_json::Value::Object(map)
}

/// Where the render goes: the path given, else the project's `renders/` folder.
pub fn output_for(output: Option<&str>, project: Option<&Path>) -> Result<PathBuf, String> {
    match (output.map(str::trim).filter(|o| !o.is_empty()), project) {
        (Some(path), _) => Ok(PathBuf::from(path)),
        (None, Some(dir)) => Ok(crate::renders::default_output(dir)),
        (None, None) => Err("No output file was chosen.".into()),
    }
}

#[tauri::command]
pub fn start_render(app: AppHandle, state: State<'_, RenderState>, args: StartArgs) -> Result<(), String> {
    let timeline: VideoTimeline =
        serde_json::from_str(&args.timeline_json).map_err(|e| format!("The timeline is not valid JSON: {e}"))?;
    let remotion_dir = default_remotion_dir();
    if !remotion_dir.join("package.json").exists() {
        return Err(format!("Remotion project not found at {}", remotion_dir.display()));
    }
    let studio = crate::studio::studio(&app)?;
    let project = match &args.project_dir {
        Some(dir) => Some(studio.project(dir)?),
        None => None,
    };
    let output = output_for(args.output.as_deref(), project.as_deref())?;
    let panel_options = serde_json::to_value(&args.options).unwrap_or_default();
    let seen = seen_digest(args.seen.as_ref())?;

    let cancel = Arc::new(CancelHandle::default());
    {
        let mut current = state.current.lock().unwrap_or_else(|e| e.into_inner());
        if current.is_some() {
            return Err("A render is already running.".into());
        }
        *current = Some(cancel.clone());
    }

    let setup = || -> Result<(SchedulerConfig, PathBuf, Arc<dyn Speech>), String> {
        let cache = app.path().app_cache_dir().map_err(|e| format!("No cache folder: {e}"))?;
        let work_dir = cache.join(format!("render-{}", unix_millis()));
        let mut cfg = scheduler_config(
            &args.options,
            timeline.settings.as_ref(),
            &vimmer_env,
            work_dir.clone(),
            output.clone(),
            remotion_dir.clone(),
        )?;
        cfg.avatar.mode = avatar_mode(&args.options)?;
        cfg.seen = seen.clone();
        if let Some(dir) = &project {
            // A project's own files come first, as `vimmer <project>/timeline.json` does.
            cfg.project_files_first(dir.clone());
        }
        let path = user_path();
        cfg.ffmpeg = crate::prefs::ffmpeg();
        // Rendered chunks are kept under the public folder (`render_cache_dir`), bounded by the
        // preference; `0` renders every chunk.
        cfg.chunk_cache.max_bytes = crate::prefs::render_cache_max();
        let speech: Arc<dyn Speech> = Arc::new(SaySpeech {
            say: find_in_path("say", &path),
            ffmpeg: cfg.ffmpeg.clone(),
        });
        cfg.child_path = Some(path);
        Ok((cfg, work_dir, speech))
    };
    let (cfg, work_dir, speech) = match setup() {
        Ok(v) => v,
        Err(e) => {
            clear_current(&app);
            return Err(e);
        }
    };
    let probe = Arc::new(FfmpegProbe { binary: cfg.ffmpeg.clone() });

    let progress_app = app.clone();
    let ctx = RenderContext {
        cancel: cancel.clone(),
        progress: Arc::new(move |p: Progress| {
            let _ = progress_app.emit(PROGRESS_EVENT, p);
        }),
    };

    // Background narration (`synth.rs`) stops while the render synthesizes what it needs.
    crate::synth::render_started(&app);
    let task_app = app.clone();
    tauri::async_runtime::spawn(async move {
        let result = render_timeline_with(timeline, cfg, probe, speech, ctx).await;
        let _ = std::fs::remove_dir_all(&work_dir);
        clear_current(&task_app);
        crate::synth::render_finished(&task_app);
        let failed = |cancelled: bool, error: Option<String>| Finished {
            ok: false,
            cancelled,
            output: None,
            error,
            render: None,
            project: None,
            notes: Vec::new(),
            time_changes: None,
            needs_review: None,
            chunks: None,
        };
        let finished = match result {
            Ok(report) => {
                let counts = ChunkCounts::of(&report);
                // A project render goes into the project's history; a problem there must not
                // turn a finished render into a failed one.
                let recorded = match project {
                    Some(dir) => {
                        let out = report.output.clone();
                        tauri::async_runtime::spawn_blocking(move || {
                            let options = history_options(panel_options, counts);
                            let record = crate::renders::record_render(&studio, &dir, &out, options, false).ok()?;
                            let meta = crate::studio::read_meta(&dir).ok()?;
                            Some((record, crate::studio::summary(&dir, &meta)))
                        })
                        .await
                        .ok()
                        .flatten()
                    }
                    None => None,
                };
                let (render, project) = recorded.map_or((None, None), |(r, p)| (Some(r), Some(p)));
                Finished {
                    ok: true,
                    cancelled: false,
                    output: Some(report.output.display().to_string()),
                    error: None,
                    render,
                    project,
                    notes: report.notes,
                    time_changes: report.time_changes,
                    needs_review: None,
                    chunks: Some(counts),
                }
            }
            Err(SchedulerError::Cancelled) => failed(true, None),
            Err(SchedulerError::NeedsReview(review)) => {
                let _ = task_app.emit(NEEDS_REVIEW_EVENT, &*review);
                Finished { needs_review: Some(*review), ..failed(false, Some(NEEDS_REVIEW_ERROR.into())) }
            }
            Err(e) => failed(false, Some(e.to_string())),
        };
        let _ = task_app.emit(FINISHED_EVENT, finished);
    });
    Ok(())
}

/// `render-finished`'s `error` when the render stopped for a review (an editor without the review
/// dialog shows this).
pub const NEEDS_REVIEW_ERROR: &str =
    "Durations differ from the preview, so nothing was rendered: confirm the new durations, then render again.";

/// `start_render`'s `seen`, read as a digest.
pub fn seen_digest(seen: Option<&serde_json::Value>) -> Result<Option<vimmer_scheduler::resolution::SeenDigest>, String> {
    seen.map(|v| vimmer_scheduler::resolution::SeenDigest::parse(&v.to_string()).map_err(|e| format!("`seen`: {e}")))
        .transpose()
}

/// The render cache folder of the app's renders: under the Remotion public folder, on the
/// repository's disk (`vimmer_scheduler::chunk_cache::CACHE_DIR`).
pub fn render_cache_dir() -> PathBuf {
    default_remotion_dir().join("public").join(vimmer_scheduler::chunk_cache::CACHE_DIR)
}

/// What the render panel shows about the render cache.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderCacheInfo {
    pub dir: String,
    pub entries: usize,
    pub bytes: u64,
    /// The bound; `0`: the cache is off.
    pub max_bytes: u64,
    /// Bytes the last clear freed (only from `clear_render_cache`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub freed_bytes: Option<u64>,
}

pub fn render_cache_info_in(dir: &Path, max_bytes: u64) -> Result<RenderCacheInfo, String> {
    let stats = vimmer_scheduler::ChunkStore::new(dir.to_path_buf(), max_bytes)
        .stats()
        .map_err(|e| format!("The render cache cannot be read: {e}"))?;
    Ok(RenderCacheInfo {
        dir: dir.display().to_string(),
        entries: stats.entries,
        bytes: stats.bytes,
        max_bytes,
        freed_bytes: None,
    })
}

/// Empties the render cache folder; refused while a render runs (it is storing chunks there).
pub fn clear_render_cache_in(dir: &Path, max_bytes: u64) -> Result<RenderCacheInfo, String> {
    let freed = vimmer_scheduler::ChunkStore::new(dir.to_path_buf(), max_bytes)
        .clear()
        .map_err(|e| format!("The render cache could not be cleared: {e}"))?;
    Ok(RenderCacheInfo { freed_bytes: Some(freed), ..render_cache_info_in(dir, max_bytes)? })
}

#[tauri::command]
pub async fn render_cache_info() -> Result<RenderCacheInfo, String> {
    tauri::async_runtime::spawn_blocking(|| render_cache_info_in(&render_cache_dir(), crate::prefs::render_cache_max()))
        .await
        .map_err(|e| e.to_string())?
}

/// 「清除渲染缓存」.
#[tauri::command]
pub async fn clear_render_cache(state: State<'_, RenderState>) -> Result<RenderCacheInfo, String> {
    if state.current.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
        return Err("A render is running: clear the render cache after it finishes.".into());
    }
    tauri::async_runtime::spawn_blocking(|| clear_render_cache_in(&render_cache_dir(), crate::prefs::render_cache_max()))
        .await
        .map_err(|e| e.to_string())?
}

/// Sets the render cache's bound (`None`: the default, `0`: off) and trims the cache to it.
#[tauri::command]
pub async fn set_render_cache_max(max_bytes: Option<u64>) -> Result<RenderCacheInfo, String> {
    let max = crate::prefs::set_render_cache_max(max_bytes)?;
    tauri::async_runtime::spawn_blocking(move || {
        let dir = render_cache_dir();
        if max > 0 {
            let _ = vimmer_scheduler::ChunkStore::new(dir.clone(), max).trim(&Default::default());
        }
        render_cache_info_in(&dir, max)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn cancel_render(state: State<'_, RenderState>) -> bool {
    let current = state.current.lock().unwrap_or_else(|e| e.into_inner());
    match current.as_ref() {
        Some(cancel) => {
            cancel.cancel();
            true
        }
        None => false,
    }
}

/// Shows a file in Finder with its folder open.
#[tauri::command]
pub fn reveal_in_finder(path: String) -> Result<(), String> {
    if !Path::new(&path).exists() {
        return Err(format!("{path} does not exist"));
    }
    crate::platform::reveal(Path::new(&path))?;
    Ok(())
}

fn clear_current(app: &AppHandle) {
    if let Some(state) = app.try_state::<RenderState>() {
        let mut current = state.current.lock().unwrap_or_else(|e| e.into_inner());
        *current = None;
    }
}

/// The Remotion project: the installed app's copy, else the one next to this repository.
pub(crate) fn default_remotion_dir() -> PathBuf {
    if let Some(renderer) = crate::runtime::renderer() {
        return renderer;
    }
    let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../remotion-renderer");
    here.canonicalize().unwrap_or(here)
}

/// A GUI app inherits a minimal PATH, so `npx` and `ffmpeg` would not be found. This asks the
/// user's login shell for its PATH once and reuses it for every child process.
pub(crate) fn user_path() -> String {
    static PATH: OnceLock<String> = OnceLock::new();
    PATH.get_or_init(|| {
        if cfg!(windows) {
            return crate::platform::windows_path();
        }
        let shell_path = Command::new("/bin/zsh")
            .args(["-lc", "printf %s \"$PATH\""])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|p| !p.is_empty());
        let fallback = "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin";
        shell_path.unwrap_or_else(|| fallback.to_string())
    })
    .clone()
}

/// A `VIMMER_*` variable: the preference that stands for it (偏好设置, `prefs.rs`), else this
/// process's value, else the login shell's. Every scheduler config is built with this lookup,
/// and it reads the preferences on each call: a changed path needs no restart.
pub(crate) fn vimmer_env(name: &str) -> Option<String> {
    crate::prefs::env_override(name)
        .or_else(|| std::env::var(name).ok().filter(|v| !v.is_empty()))
        .or_else(|| shell_var(name))
}

/// The login shell's value of one of `SHELL_VARS` (asked once).
pub(crate) fn shell_var(name: &str) -> Option<String> {
    let i = SHELL_VARS.iter().position(|v| *v == name)?;
    shell_vars()[i].clone()
}

/// The login shell's values of `SHELL_VARS`, asked once. Only these names are expanded, so no
/// other variable (an API key, say) is ever read.
fn shell_vars() -> &'static [Option<String>; SHELL_VARS.len()] {
    static VARS: OnceLock<[Option<String>; SHELL_VARS.len()]> = OnceLock::new();
    VARS.get_or_init(|| {
        if cfg!(windows) {
            return SHELL_VARS.map(crate::platform::user_var);
        }
        let script = SHELL_VARS.iter().map(|v| format!("\"${v}\"")).collect::<Vec<_>>().join(" ");
        let out = Command::new("/bin/zsh")
            .args(["-lc", &format!("printf '%s\\0' {script}")])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        let mut values = out.split('\0').map(|v| Some(v.trim().to_string()).filter(|v| !v.is_empty()));
        std::array::from_fn(|_| values.next().flatten())
    })
}

/// `name` in the directories of `path` (`;`-separated on Windows, where `.exe` is tried too), else
/// the bare name.
pub(crate) fn find_in_path(name: &str, path: &str) -> PathBuf {
    vimmer_media::platform::find_in_path_var(name, path).unwrap_or_else(|| PathBuf::from(name))
}

pub(crate) fn unix_millis() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_env(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn empty_panel_renders_like_the_cli_without_flags() {
        let opts = render_options(&PanelOptions::default(), &no_env).unwrap();
        assert_eq!(opts, RenderOptions::default(), "no override of the timeline's settings");
    }

    #[test]
    fn missing_engine_follows_vimmer_tts() {
        let env = |name: &str| (name == "VIMMER_TTS").then(|| "Say".to_string());
        let cfg = scheduler_config(&PanelOptions::default(), None, &env, "w".into(), "o".into(), "r".into()).unwrap();
        assert_eq!(cfg.tts.engine, Some(TtsEngine::Say), "the login shell's $VIMMER_TTS reaches the scheduler");
        assert_eq!(default_engine(&env), (TtsEngine::Say, true));
        let junk = |_: &str| Some("espeak".to_string());
        assert_eq!(default_engine(&junk), (TtsEngine::Kokoro, false), "the default is Kokoro");
        assert_eq!(default_engine(&no_env), (TtsEngine::Kokoro, false));
    }

    #[test]
    fn panel_choices_reach_the_options() {
        let panel: PanelOptions = serde_json::from_str(
            r#"{"tts":"kokoro","autoSubtitles":"on","wordSubtitles":false,"chunkMs":5000,
                "preprocessJobs":0,"renderJobs":3,"whisperLanguage":" ja "}"#,
        )
        .unwrap();
        let env = |name: &str| match name {
            "VIMMER_TTS" => Some("say".to_string()),
            "VIMMER_KOKORO_PYTHON" => Some("/k/python".to_string()),
            "VIMMER_WHISPER_MODEL" => Some(String::new()),
            _ => None,
        };
        let opts = render_options(&panel, &env).unwrap();
        assert_eq!(opts.tts, Some(TtsEngine::Kokoro), "an explicit choice beats $VIMMER_TTS");
        assert_eq!(opts.auto_subtitles, Some(AutoSubtitles::On));
        assert_eq!(opts.word_subtitles, Some(false));
        assert_eq!(opts.chunk_ms, 5000);
        assert_eq!(opts.preprocess_jobs, 1, "zero jobs would never finish");
        assert_eq!(opts.render_jobs, 3);
        assert_eq!(opts.whisper_language.as_deref(), Some("ja"));
        assert_eq!(opts.kokoro_python, Some(PathBuf::from("/k/python")));
        assert_eq!(opts.whisper_model, None, "an empty variable is unset");
        let cfg = opts.config(None, &env, "w".into(), "o.mp4".into(), "r".into());
        assert_eq!(cfg.word_subtitles.auto_subtitles, AutoSubtitles::On);
        assert_eq!(cfg.tts.engine, Some(TtsEngine::Kokoro));
    }

    /// Design B.4: the timeline's settings beat `$VIMMER_TTS` (process or login shell); a panel
    /// override (an older editor) beats the timeline; a timeline without settings is as before.
    #[test]
    fn the_timeline_settings_decide_unless_overridden() {
        let settings: vimmer_dsl::Settings = serde_json::from_value(serde_json::json!({
            "tts": { "engine": "say", "voices": { "en": "Daniel" } },
            "subtitles": { "auto": "all", "word_timing": false, "language": "en" }
        }))
        .unwrap();
        let env = |name: &str| (name == "VIMMER_TTS").then(|| "kokoro".to_string());
        let cfg = |panel: &PanelOptions, s: Option<&vimmer_dsl::Settings>| {
            scheduler_config(panel, s, &env, "w".into(), "o.mp4".into(), "r".into()).unwrap()
        };
        let from_timeline = cfg(&PanelOptions::default(), Some(&settings));
        assert_eq!(from_timeline.tts.engine, Some(TtsEngine::Say));
        assert_eq!(from_timeline.tts.source, vimmer_scheduler::Source::Timeline);
        assert_eq!(from_timeline.tts.voices.get("en"), Some("Daniel"));
        assert_eq!(from_timeline.word_subtitles.auto_subtitles, AutoSubtitles::All);
        assert!(!from_timeline.word_subtitles.enabled);
        assert_eq!(from_timeline.word_subtitles.language.as_deref(), Some("en"));

        let panel: PanelOptions = serde_json::from_str(r#"{"tts":"kokoro","wordSubtitles":true}"#).unwrap();
        let overridden = cfg(&panel, Some(&settings));
        assert_eq!(overridden.tts.engine, Some(TtsEngine::Kokoro));
        assert_eq!(overridden.tts.source, vimmer_scheduler::Source::Flag);
        assert!(overridden.word_subtitles.enabled);
        assert_eq!(overridden.word_subtitles.auto_subtitles, AutoSubtitles::All, "not overridden");

        let plain = cfg(&PanelOptions::default(), None);
        assert_eq!(plain.tts.engine, Some(TtsEngine::Kokoro));
        assert_eq!(plain.tts.source, vimmer_scheduler::Source::Env);
        assert_eq!(plain.word_subtitles.auto_subtitles, AutoSubtitles::Off);
        assert!(plain.word_subtitles.enabled);
    }

    #[test]
    fn bad_values_are_refused() {
        let bad = |json: &str| render_options(&serde_json::from_str(json).unwrap(), &no_env).unwrap_err();
        assert!(bad(r#"{"tts":"espeak"}"#).contains("espeak"));
        assert!(bad(r#"{"autoSubtitles":"some"}"#).contains("some"));
        assert!(bad(r#"{"chunkMs":10}"#).contains("1000"));
    }

    #[test]
    fn the_check_returns_the_vimmer_check_report_for_the_chosen_engine() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/word-subtitles-demo.json");
        let mut timeline: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(fixture).unwrap()).unwrap();
        timeline["scenes"][0]["duration_ms"] = 300.into(); // far too short for its narration
        // A line no render has synthesized: the check resolves the time first, and narration in
        // the public folder's cache would be reported as measured, not estimated per engine.
        timeline["scenes"][0]["narration"]["text"] = "Only this test speaks this line, so it is never cached.".into();
        timeline["scenes"][1]["image"] = "missing/nope.png".into(); // an error
        let run_on = |timeline: &serde_json::Value, tts: &str| {
            let args = CheckArgs { timeline_json: timeline.to_string(), tts: Some(tts.into()), project_dir: None };
            serde_json::to_value(tauri::async_runtime::block_on(check_timeline_in(args, None)).unwrap()).unwrap()
        };
        let find = |report: &serde_json::Value, code: &str| {
            report["findings"].as_array().unwrap().iter().find(|f| f["code"] == code).cloned().unwrap()
        };
        let run = |tts: &str| run_on(&timeline, tts);
        let say = run("say");
        assert_eq!(say["schema"], "vimmer-check/1");
        assert!(say["summary"]["errors"].as_u64().unwrap() > 0);
        let missing = find(&say, "assets.missing_image");
        assert_eq!(missing["severity"], "error");
        assert_eq!(missing["suggestion"]["path"], "/scenes/1/image");
        let too_long = find(&say, "narration.too_long");
        assert_eq!(too_long["suggestion"]["path"], "/scenes/0/duration_ms");
        assert!(too_long["message"].as_str().unwrap().contains("say"));
        // The fixture's scene names the `say` voice Samantha: it keeps `say` under Kokoro too.
        let kokoro = run("kokoro");
        assert!(find(&kokoro, "narration.too_long")["message"].as_str().unwrap().contains(", say)"));
        // With an automatic voice the scene is estimated as Kokoro.
        let mut auto = timeline.clone();
        auto["scenes"][0]["narration"]["voice"] = serde_json::Value::Null;
        let kokoro = run_on(&auto, "kokoro");
        assert!(find(&kokoro, "narration.too_long")["message"].as_str().unwrap().contains("kokoro"));

        let bad = CheckArgs { timeline_json: "{}".into(), tts: None, project_dir: None };
        assert!(tauri::async_runtime::block_on(check_timeline_in(bad, None)).is_err());
    }

    #[test]
    fn the_check_reads_the_resolved_time() {
        // Narration already in the render's cache is checked as the measured length (the check
        // resolves the time first, `Fast`), with no synthesis.
        let ffmpeg = find_in_path("ffmpeg", &user_path());
        if !ffmpeg.is_file() {
            eprintln!("ffmpeg not found: skipping");
            return;
        }
        let dir = std::env::temp_dir().join(format!("vimmer-check-resolved-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let public = dir.join("public");
        let text = "Hello there.";
        let wav = public.join("generated/tts").join(vimmer_scheduler::narrate::say_file_name("s1", "Samantha", text));
        std::fs::create_dir_all(wav.parent().unwrap()).unwrap();
        let ok = Command::new(&ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "sine=f=300:d=2.5", "-c:a", "pcm_s16le"])
            .arg(&wav)
            .status()
            .unwrap()
            .success();
        assert!(ok);
        let timeline = serde_json::json!({
            "fps": 30, "resolution": {"width": 1920, "height": 1080}, "subtitles": [],
            "scenes": [{"id": "s1", "duration_ms": 1000, "text": text, "narration": {"voice": "Samantha"}}]
        });
        let report = check_report(&timeline, None, Some(public));
        let n: Vec<_> = report["findings"].as_array().unwrap().iter().filter(|f| f["code"] == "narration.too_long").collect();
        assert_eq!(n.len(), 1, "{report:#}");
        assert_eq!(
            n[0]["message"],
            "measured narration is 2500 ms (+300 ms tail): the render stretches the scene from 1000 to 2800 ms"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn start_args_without_options_still_parse() {
        let args: StartArgs = serde_json::from_str(r#"{"timelineJson":"{}","output":"o.mp4"}"#).unwrap();
        assert!(args.options.tts.is_none());
        // What the editor sends for a plain timeline file: no project, the chosen path.
        assert!(args.project_dir.is_none());
        assert_eq!(output_for(args.output.as_deref(), None).unwrap(), PathBuf::from("o.mp4"));
        assert!(output_for(None, None).is_err(), "a plain file needs a chosen path");
        assert!(output_for(Some("  "), None).is_err());
    }

    /// The editor's `seen` (`docs/P1-解析接口.md` section 7) reaches the render as a digest; a
    /// broken one is refused before anything starts; a review comes back in `render-finished`.
    #[test]
    fn seen_is_read_as_a_digest_and_a_review_is_reported() {
        let args: StartArgs = serde_json::from_str(
            r#"{"timelineJson":"{}","output":"o.mp4","seen":{"schema":"vimmer-seen/1","fingerprint":"f","fps":30,
                "total_frames":90,"scenes":[{"id":"a","frames":90,"estimated":true,"key":"say:Samantha:1"}]}}"#,
        )
        .unwrap();
        let seen = seen_digest(args.seen.as_ref()).unwrap().unwrap();
        assert_eq!((seen.scenes[0].id.as_str(), seen.scenes[0].frames, seen.scenes[0].estimated), ("a", 90, true));
        assert_eq!(seen_digest(None).unwrap(), None);
        let bad = serde_json::json!({"schema": "vimmer-seen/1", "scenes": "no"});
        assert!(seen_digest(Some(&bad)).unwrap_err().starts_with("`seen`: not a vimmer-seen/1 digest"));

        // Measured 4 s (120 frames) where 90 frames were shown: beyond the 9-frame tolerance.
        let t: VideoTimeline = serde_json::from_str(
            r#"{"fps":30,"resolution":{"width":1920,"height":1080},"scenes":[{"id":"a","duration_ms":4000,"text":"a"}]}"#,
        )
        .unwrap();
        let now = vimmer_dsl::resolve::resolve(&t, &Default::default());
        let vimmer_scheduler::resolution::SeenVerdict::NeedsReview(review) =
            vimmer_scheduler::resolution::compare_seen(&seen, &now)
        else {
            panic!("expected a review")
        };
        let finished = Finished {
            ok: false,
            cancelled: false,
            output: None,
            error: Some(NEEDS_REVIEW_ERROR.into()),
            render: None,
            project: None,
            notes: Vec::new(),
            time_changes: None,
            needs_review: Some(review),
            chunks: None,
        };
        let v = serde_json::to_value(&finished).unwrap();
        assert_eq!(v["needsReview"]["changes"]["scenes"][0]["seen_ms"], 3000);
        assert_eq!(v["needsReview"]["changes"]["scenes"][0]["ms"], 4000);
        assert_eq!(v["needsReview"]["reasons"][0]["kind"], "beyond_tolerance");
        // +30 frames in total is exactly the 1 s allowed: not a reason of its own.
        assert_eq!(v["needsReview"]["reasons"].as_array().unwrap().len(), 1);
        assert!(v.get("timeChanges").is_none());
    }

    #[test]
    fn a_project_render_defaults_to_its_renders_folder() {
        let args: StartArgs = serde_json::from_str(r#"{"timelineJson":"{}","projectDir":"/p/Film"}"#).unwrap();
        assert_eq!(args.project_dir.as_deref(), Some("/p/Film"));
        let out = output_for(args.output.as_deref(), Some(Path::new("/p/Film"))).unwrap();
        assert!(out.starts_with("/p/Film/renders") && out.extension().unwrap() == "mp4", "{}", out.display());
        // A path the user chose wins.
        assert_eq!(output_for(Some("/tmp/x.mp4"), Some(Path::new("/p/Film"))).unwrap(), PathBuf::from("/tmp/x.mp4"));
    }

    #[test]
    fn the_check_finds_a_projects_own_files() {
        let dir = std::env::temp_dir().join(format!("vimmer-check-project-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        let img = image::RgbImage::from_pixel(64, 36, image::Rgb([40, 40, 40]));
        img.save(dir.join("assets/mine.png")).unwrap();
        let timeline = serde_json::json!({"fps": 30, "resolution": {"width": 1920, "height": 1080},
            "scenes": [{"id": "a", "duration_ms": 3000, "text": "Hello", "image": "assets/mine.png"},
                       {"id": "b", "duration_ms": 3000, "text": "World", "image": "assets/sample.jpeg"}]});
        let codes = |project: Option<PathBuf>| {
            let args = CheckArgs { timeline_json: timeline.to_string(), tts: Some("say".into()), project_dir: None };
            let report = serde_json::to_value(tauri::async_runtime::block_on(check_timeline_in(args, project)).unwrap()).unwrap();
            report["findings"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|f| f["code"] == "assets.missing_image")
                .map(|f| f["suggestion"]["path"].as_str().unwrap_or("").to_string())
                .collect::<Vec<_>>()
        };
        // Without the project the file is unknown; with it, found. The public file is found both ways.
        assert_eq!(codes(None), ["/scenes/0/image"]);
        assert!(codes(Some(dir.clone())).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Copies files of the renderer's public folder into `dir` under new names.
    fn copy_public(dir: &Path, files: &[(&str, &str)]) {
        let public = default_remotion_dir().join("public");
        for (from, to) in files {
            let target = dir.join(to);
            std::fs::create_dir_all(target.parent().unwrap()).unwrap();
            std::fs::copy(public.join(from), &target).unwrap();
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vimmer-check-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn check_report(timeline: &serde_json::Value, project: Option<PathBuf>, public: Option<PathBuf>) -> serde_json::Value {
        let args = CheckArgs { timeline_json: timeline.to_string(), tts: Some("say".into()), project_dir: None };
        serde_json::to_value(tauri::async_runtime::block_on(check_with_public_dir(args, project, public)).unwrap()).unwrap()
    }

    fn codes_of(report: &serde_json::Value) -> Vec<String> {
        report["findings"].as_array().unwrap().iter().map(|f| f["code"].as_str().unwrap().to_string()).collect()
    }

    const MISSING: [&str; 9] = [
        "assets.missing_font",
        "assets.missing_icon",
        "assets.missing_image",
        "assets.missing_logo",
        "audio.missing",
        "sfx.missing",
        "video.missing",
        "voiceover.missing",
        "music.library_file_missing",
    ];

    /// A project that uses its own files for every kind of asset the DSL validates (brand logo,
    /// layer image, icon and clip) and the ones it does not (scene video and audio, music, the
    /// voice-over): the check must not call any of them invalid or missing.
    fn project_timeline() -> serde_json::Value {
        serde_json::json!({"fps": 30, "resolution": {"width": 1920, "height": 1080},
            "brand": {"logo": {"src": "assets/Gemini_Generated_Image_logo.jpeg", "corner": "top_right", "size": 0.1}},
            "scenes": [
                {"id": "a", "duration_ms": 3000, "image": "assets/photo.png",
                 "audio": {"source": "recordings/take-1.wav"},
                 "layers": [
                    {"id": "pic", "kind": "image", "src": "assets/photo.png", "x": 0.6, "y": 0.1, "width": 0.3, "height": 0.3},
                    {"id": "star", "kind": "icon", "src": "assets/star.svg", "color": "#facc15", "x": 0.1, "y": 0.6, "width": 0.09, "height": 0.16},
                    {"id": "pip", "kind": "video", "src": "assets/pip.webm", "x": 0.1, "y": 0.1, "width": 0.3, "height": 0.3}]},
                {"id": "b", "duration_ms": 3000, "video": {"src": "assets/clip.mp4"}}],
            "music": {"source": "assets/song.wav", "volume": 0.3},
            "voiceover": [{"id": "vo", "source": "recordings/vo-1.wav", "start_ms": 0}]})
    }

    fn make_project(dir: &Path) {
        copy_public(dir, &[
            ("assets/sample.jpeg", "assets/Gemini_Generated_Image_logo.jpeg"),
            ("assets/sample.png", "assets/photo.png"),
            ("assets/icons/star.svg", "assets/star.svg"),
            ("assets/clips/pip-cellauto-2s.webm", "assets/pip.webm"),
            ("assets/clips/gradients-2s.mp4", "assets/clip.mp4"),
            ("assets/voiceover-demo.wav", "recordings/take-1.wav"),
            ("assets/voiceover-demo.wav", "recordings/vo-1.wav"),
            ("assets/voiceover-demo.wav", "assets/song.wav"),
        ]);
    }

    #[test]
    fn project_files_are_not_invalid_or_missing_and_findings_name_them_as_written() {
        let root = scratch("project-all");
        let (project, public) = (root.join("Film"), root.join("public"));
        std::fs::create_dir_all(&public).unwrap();
        make_project(&project);
        let timeline = project_timeline();
        let report = check_report(&timeline, Some(project.clone()), Some(public.clone()));
        let codes = codes_of(&report);
        assert!(!codes.iter().any(|c| c == "dsl.invalid"), "{report:#}");
        assert!(!codes.iter().any(|c| MISSING.contains(&c.as_str())), "{report:#}");
        // Messages name the files by the timeline's paths, never by where they were staged.
        assert!(!report.to_string().contains("generated/project"), "{report:#}");
        // The files were staged where a render stages them.
        assert!(public.join(vimmer_scheduler::localize::STAGE_DIR).is_dir());

        // Without the project, every one of them is missing (the check really looked).
        let without = codes_of(&check_report(&timeline, None, Some(public.clone())));
        for code in ["assets.missing_logo", "assets.missing_image", "assets.missing_icon", "video.missing", "audio.missing", "voiceover.missing"] {
            assert!(without.iter().any(|c| c == code), "{code} in {without:?}");
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn real_path_problems_in_a_project_are_still_reported() {
        let root = scratch("project-bad");
        let (project, public) = (root.join("Film"), root.join("public"));
        std::fs::create_dir_all(&public).unwrap();
        make_project(&project);
        let mut timeline = project_timeline();
        // A file that is not in the project.
        timeline["scenes"][0]["layers"][0]["src"] = "assets/gone.png".into();
        timeline["voiceover"][0]["source"] = "recordings/gone.wav".into();
        // Paths typed by hand that a render would not take from the project.
        let logo = project.join("assets/Gemini_Generated_Image_logo.jpeg").display().to_string();
        timeline["brand"]["logo"]["src"] = logo.into();
        timeline["scenes"][0]["layers"][1]["src"] = "../Film/assets/star.svg".into();
        let report = check_report(&timeline, Some(project.clone()), Some(public));
        let findings = report["findings"].as_array().unwrap();
        let has = |code: &str, path: &str| {
            findings.iter().any(|f| f["code"] == code && f["message"].as_str().unwrap().contains(path))
        };
        assert!(has("assets.missing_image", "assets/gone.png"), "{report:#}");
        assert!(has("voiceover.missing", "recordings/gone.wav"), "{report:#}");
        let invalid: Vec<&str> =
            findings.iter().filter(|f| f["code"] == "dsl.invalid").map(|f| f["message"].as_str().unwrap()).collect();
        assert!(invalid.iter().any(|m| m.contains("leading `/`")), "{invalid:?}");
        assert!(invalid.iter().any(|m| m.contains("`..`")), "{invalid:?}");
        assert_eq!(invalid.len(), 2, "{invalid:?}");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_timeline_without_a_project_is_checked_as_before() {
        // Fixtures with public images, icons, a logo and a voice-over: the report is exactly
        // what `check_timeline` gives on the public folder (no project: nothing is staged or
        // renamed). The CLI's reports on every fixture are compared with main by the gates.
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
        let public = Some(default_remotion_dir().join("public"));
        let mut checked = 0;
        for name in ["sample-timeline.json", "layers-demo.json", "check-logo-overlap.json", "voiceover-demo.json"] {
            let path = fixtures.join(name);
            let raw = std::fs::read_to_string(&path).unwrap();
            let timeline: VideoTimeline = serde_json::from_str(&raw).unwrap();
            let opts = CheckOptions {
                public_dir: public.clone(),
                rendered: None,
                ffmpeg: find_in_path("ffmpeg", &user_path()),
                tts: TtsEngine::Say,
                resolved: None,
            };
            // Resolving their time first (the command does) changes nothing on these fixtures.
            let expected = serde_json::to_value(Report::new(check_timeline(&timeline, &opts), None, None)).unwrap();
            let got = check_report(&serde_json::from_str(&raw).unwrap(), None, public.clone());
            assert_eq!(got, expected, "{}", path.display());
            checked += 1;
        }
        assert_eq!(checked, 4);
    }
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    #[test]
    fn the_history_records_reused_and_rendered_chunks() {
        let counts = ChunkCounts { reused: 9, rendered: 3 };
        let options = history_options(serde_json::json!({"tts": "say", "chunkMs": 3000}), counts);
        assert_eq!(options, serde_json::json!({"tts": "say", "chunkMs": 3000, "chunkCache": {"reused": 9, "rendered": 3}}));
        // An older or empty panel object still gets the counts.
        assert_eq!(history_options(serde_json::Value::Null, counts)["chunkCache"]["rendered"], 3);
        let finished = serde_json::to_value(Finished {
            ok: true,
            cancelled: false,
            output: Some("/o.mp4".into()),
            error: None,
            render: None,
            project: None,
            notes: Vec::new(),
            time_changes: None,
            needs_review: None,
            chunks: Some(counts),
        })
        .unwrap();
        assert_eq!(finished["chunks"], serde_json::json!({"reused": 9, "rendered": 3}));
    }

    #[test]
    fn the_cache_info_and_clear_read_the_cache_folder() {
        let base = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("render-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let dir = base.join("cache");
        let info = render_cache_info_in(&dir, 1 << 30).unwrap();
        assert_eq!((info.entries, info.bytes, info.max_bytes), (0, 0, 1 << 30));
        let src = base.join("chunk.mp4");
        std::fs::write(&src, vec![1u8; 100]).unwrap();
        let store = vimmer_scheduler::ChunkStore::new(dir.clone(), 1 << 30);
        store.insert("k", "m", &src, 1, &Default::default()).unwrap();
        let info = render_cache_info_in(&dir, 1 << 30).unwrap();
        assert_eq!((info.entries, info.bytes), (1, 101));
        let json = serde_json::to_value(&info).unwrap();
        assert_eq!(json["maxBytes"], 1u64 << 30);
        assert!(json.get("freedBytes").is_none());
        let cleared = clear_render_cache_in(&dir, 1 << 30).unwrap();
        assert_eq!((cleared.entries, cleared.bytes, cleared.freed_bytes), (0, 0, Some(101)));
        assert!(render_cache_dir().ends_with("remotion-renderer/public/generated/render-cache"));
        let _ = std::fs::remove_dir_all(&base);
    }
}
