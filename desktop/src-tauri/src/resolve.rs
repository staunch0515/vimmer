//! `resolve_timeline`: the time a render will use, for the editor's preview and ruler and for the
//! quality check, without rendering (`docs/P1-时间解析设计.md` C.1 step 5). Returns the
//! `vimmer-resolve/1` JSON of `docs/P1-解析接口.md`, the same object as `vimmer resolve --json`.
//!
//! The editor calls it ~150 ms after every edit in `fast` mode (caches only, no synthesis); a
//! newer call supersedes an older one of the same mode: the older one is cancelled (a `strict`
//! synthesis stops its processes) and answers `{"ok": false, "cancelled": true, "superseded":
//! true}`, which the caller drops. `fast` and `strict` calls do not supersede each other.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::Deserialize;
use tauri::{AppHandle, State};
use vimmer_dsl::VideoTimeline;
use vimmer_media::{FfmpegProbe, SaySpeech};
use vimmer_scheduler::{
    resolve_failure_json, resolve_without_render, CancelHandle, MeasureEnv, MeasureMode, ProbeMemo, RenderContext,
    SchedulerError,
};

use crate::render::{default_remotion_dir, find_in_path, scheduler_config, user_path, vimmer_env, PanelOptions};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolveArgs {
    /// The timeline as the editor holds it, including unsaved edits.
    pub timeline_json: String,
    /// The open Studio project: its files win over the public folder's and its `media.json`
    /// gives their lengths. Missing: a plain timeline, files from the public folder.
    #[serde(default)]
    pub project_dir: Option<String>,
    /// `fast` (default) or `strict`.
    #[serde(default)]
    pub mode: Option<String>,
    /// The render panel's choices: machine options, and overrides of the timeline's `settings`
    /// (an older editor sends the engine here; the current one keeps it in the timeline). Only
    /// the narration engine changes the time today.
    #[serde(default)]
    pub options: PanelOptions,
}

/// One mode's latest request.
#[derive(Default)]
pub(crate) struct Lane {
    generation: AtomicU64,
    current: Mutex<Option<Arc<CancelHandle>>>,
}

/// A request's place in its lane.
pub(crate) struct Ticket {
    generation: u64,
    pub(crate) cancel: Arc<CancelHandle>,
}

impl Lane {
    /// Starts a request: the one before it in this lane is cancelled.
    pub(crate) fn begin(&self) -> Ticket {
        let cancel = Arc::new(CancelHandle::default());
        let mut current = self.current.lock().unwrap_or_else(|e| e.into_inner());
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(old) = current.replace(cancel.clone()) {
            old.cancel();
        }
        Ticket { generation, cancel }
    }

    fn is_current(&self, t: &Ticket) -> bool {
        self.generation.load(Ordering::SeqCst) == t.generation
    }
}

/// Kept for the app's lifetime: the lanes, and the asset lengths already probed (so a resolve
/// after an edit does not probe unchanged files again, with or without a media list).
#[derive(Default)]
pub struct ResolveState {
    fast: Lane,
    strict: Lane,
    memo: Arc<ProbeMemo>,
}

impl ResolveState {
    /// The `strict` lane: background synthesis (`synth.rs`) runs on it.
    pub(crate) fn strict_lane(&self) -> &Lane {
        &self.strict
    }
}

fn superseded() -> serde_json::Value {
    let mut v = resolve_failure_json(&["superseded by a newer resolve_timeline request".into()], true);
    v["superseded"] = true.into();
    v
}

/// The command. Errors (`Err`) only for a project folder that is not a project; everything else
/// is in the returned JSON (`ok: false` with `errors`).
#[tauri::command]
pub async fn resolve_timeline(
    app: AppHandle,
    state: State<'_, ResolveState>,
    args: ResolveArgs,
) -> Result<serde_json::Value, String> {
    let project = match &args.project_dir {
        Some(dir) => Some(crate::studio::studio(&app)?.project(dir)?),
        None => None,
    };
    let public_dir = default_remotion_dir().join("public");
    // After a good `fast` resolution, background synthesis (`synth.rs`) looks at its narration.
    let fast = matches!(args.mode.as_deref(), None | Some("fast"));
    let request = fast.then(|| crate::synth::Request {
        timeline_json: args.timeline_json.clone(),
        project: project.clone(),
        options: args.options.clone(),
    });
    let reply = resolve_in(&state, args, project, public_dir.clone()).await;
    if let Some(request) = request.filter(|_| reply["ok"] == true) {
        // The speech a render would recognize and whether it is (background recognition).
        let speech: Vec<crate::synth::SpeechItem> =
            serde_json::from_value(reply["speech"].clone()).unwrap_or_default();
        crate::synth::observe(&app, request, public_dir, speech);
    }
    Ok(reply)
}

/// How `resolve_timeline` measures (and background synthesis synthesizes): the engine as the
/// render chooses it (panel override, else the timeline's `settings`, else `$VIMMER_TTS`, else
/// Kokoro; `render::scheduler_config`) and the default voices, Kokoro paths, the app's PATH and
/// ffmpeg, a project's files first.
pub(crate) fn measure_env(
    options: &PanelOptions,
    settings: Option<&vimmer_dsl::Settings>,
    project: Option<PathBuf>,
    public_dir: PathBuf,
    memo: Arc<ProbeMemo>,
) -> Result<MeasureEnv, String> {
    let unused = std::env::temp_dir().join("vimmer-resolve-unused");
    let mut cfg = scheduler_config(
        options,
        settings,
        &vimmer_env,
        unused.clone(),
        unused.join("unused.mp4"),
        default_remotion_dir(),
    )?;
    cfg.public_dir = public_dir;
    let path = user_path();
    cfg.ffmpeg = find_in_path("ffmpeg", &path);
    cfg.child_path = Some(path.clone());
    if let Some(dir) = &project {
        // As a project render: the project's own files come first (`render.rs` `start_render`).
        cfg.asset_dirs = vec![dir.clone()];
        cfg.asset_dirs_first = true;
    }
    let probe = Arc::new(FfmpegProbe { binary: cfg.ffmpeg.clone() });
    let speech = Arc::new(SaySpeech { say: find_in_path("say", &path), ffmpeg: cfg.ffmpeg.clone() });
    let mut env = MeasureEnv::new(cfg, probe, speech);
    env.project_dir = project;
    env.memo = memo;
    Ok(env)
}

/// The command with the project folder already checked, against a given public folder.
pub async fn resolve_in(
    state: &ResolveState,
    args: ResolveArgs,
    project: Option<PathBuf>,
    public_dir: PathBuf,
) -> serde_json::Value {
    // `recognize`: `fast`, but the speech subtitles need is recognized (the editor's
    // "识别视频原声"); it takes the strict lane, as background work does.
    let (mode, recognize) = match args.mode.as_deref() {
        None | Some("fast") => (MeasureMode::Fast, false),
        Some("strict") => (MeasureMode::Strict, false),
        Some("recognize") => (MeasureMode::Fast, true),
        Some(other) => {
            return resolve_failure_json(&[format!("Unknown mode `{other}` (fast, strict or recognize).")], false)
        }
    };
    let lane = match (mode, recognize) {
        (MeasureMode::Fast, false) => &state.fast,
        _ => &state.strict,
    };
    let ticket = lane.begin();
    let reply = run(state, &args, project, public_dir, mode, recognize, ticket.cancel.clone()).await;
    if !lane.is_current(&ticket) {
        return superseded();
    }
    reply
}

async fn run(
    state: &ResolveState,
    args: &ResolveArgs,
    project: Option<PathBuf>,
    public_dir: PathBuf,
    mode: MeasureMode,
    recognize: bool,
    cancel: Arc<CancelHandle>,
) -> serde_json::Value {
    let fail = |e: String| resolve_failure_json(&[e], false);
    let timeline: VideoTimeline = match serde_json::from_str(&args.timeline_json) {
        Ok(t) => t,
        Err(e) => return fail(format!("The timeline is not valid JSON: {e}")),
    };
    let mut env = match measure_env(&args.options, timeline.settings.as_ref(), project, public_dir, state.memo.clone()) {
        Ok(env) => env,
        Err(e) => return fail(e),
    };
    env.ctx = RenderContext { cancel, progress: Arc::new(|_| {}) };
    env.recognize_speech = recognize;
    match resolve_without_render(&timeline, &env, mode).await {
        // Through the text: the f32 fields keep their short form (`to_value` would widen them).
        Ok(r) => match serde_json::to_string(&r).map(|s| serde_json::from_str(&s)) {
            Ok(Ok(v)) => v,
            Ok(Err(e)) | Err(e) => fail(e.to_string()),
        },
        Err(SchedulerError::Cancelled) => resolve_failure_json(&["The resolve was cancelled.".into()], true),
        Err(e) => fail(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::{Instant, UNIX_EPOCH};

    use serde_json::{json, Value};

    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vimmer-resolve-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A public folder with `assets` linked to the renderer's.
    fn public_in(root: &Path) -> PathBuf {
        let public = root.join("public");
        std::fs::create_dir_all(&public).unwrap();
        std::os::unix::fs::symlink(
            default_remotion_dir().join("public/assets").canonicalize().unwrap(),
            public.join("assets"),
        )
        .unwrap();
        public
    }

    fn args(timeline: &Value, mode: Option<&str>) -> ResolveArgs {
        ResolveArgs {
            timeline_json: timeline.to_string(),
            project_dir: None,
            mode: mode.map(String::from),
            options: PanelOptions { tts: Some("say".into()), ..PanelOptions::default() },
        }
    }

    fn block<T>(f: impl std::future::Future<Output = T>) -> T {
        tauri::async_runtime::block_on(f)
    }

    fn fixture(name: &str) -> Value {
        let path = default_remotion_dir().join(format!("../fixtures/{name}.json"));
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn returns_the_vimmer_resolve_json() {
        let root = scratch("json");
        let public = public_in(&root);
        let state = ResolveState::default();
        let v = block(resolve_in(&state, args(&fixture("spoken-lines-demo"), None), None, public.clone()));
        assert_eq!(v["schema"], "vimmer-resolve/1");
        assert_eq!(v["ok"], true, "{v}");
        assert_eq!(v["mode"], "fast");
        assert_eq!(v["resolved"]["scenes"][0]["id"], "headline");
        assert_eq!(v["resolved"]["scenes"][0]["estimated"], true);
        // f32 fields keep the form the timeline wrote.
        assert!(!v.to_string().contains("0.800000011920929"), "widened floats");
        // Fast on a cold cache makes no narration.
        assert!(!public.join("generated/tts").exists());

        let bad = block(resolve_in(&state, args(&json!({"fps": 30}), None), None, public.clone()));
        assert_eq!(bad["ok"], false);
        assert!(bad["errors"][0].as_str().unwrap().contains("not valid JSON"), "{bad}");
        let bad = block(resolve_in(&state, args(&fixture("spoken-lines-demo"), Some("slow")), None, public));
        assert!(bad["errors"][0].as_str().unwrap().contains("Unknown mode"), "{bad}");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_newer_request_supersedes_the_older_one_of_its_mode() {
        let state = ResolveState::default();
        let a = state.fast.begin();
        let s = state.strict.begin();
        let b = state.fast.begin();
        assert!(a.cancel.is_cancelled(), "the older fast request is cancelled");
        assert!(!state.fast.is_current(&a));
        assert!(state.fast.is_current(&b) && !b.cancel.is_cancelled());
        assert!(state.strict.is_current(&s) && !s.cancel.is_cancelled(), "fast does not supersede strict");

        // A cancelled request answers `cancelled` (and starts nothing).
        let root = scratch("cancel");
        let public = public_in(&root);
        let cancel = Arc::new(CancelHandle::default());
        cancel.cancel();
        let v = block(run(&state, &args(&fixture("spoken-lines-demo"), Some("strict")), None, public, MeasureMode::Strict, false, cancel));
        assert_eq!(v["ok"], false, "{v}");
        assert_eq!(v["cancelled"], true);
        assert_eq!(superseded()["superseded"], true);
        let _ = std::fs::remove_dir_all(root);
    }

    fn stamp(path: &Path) -> (u64, u64) {
        let m = std::fs::metadata(path).unwrap();
        (m.len(), m.modified().unwrap().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64)
    }

    /// A project of 20 scenes: 14 narrated, a background clip and scene audio from the project,
    /// music with a hand-written beat grid; its `media.json` lists the project's files.
    fn project_of_20(dir: &Path) -> Value {
        let public = default_remotion_dir().join("public");
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(dir.join("project.json"), "{}").unwrap();
        let files = [
            ("assets/clips/gradients-2s.mp4", "assets/clip.mp4", "video", 2_000, false),
            ("assets/voiceover-demo.wav", "assets/voice.wav", "audio", 1_234, true),
            ("assets/music/beat-120bpm.m4a", "assets/song.m4a", "audio", 20_000, true),
        ];
        let mut assets = Vec::new();
        for (i, (from, to, kind, ms, sound)) in files.iter().enumerate() {
            std::fs::copy(public.join(from), dir.join(to)).unwrap();
            let (bytes, modified) = stamp(&dir.join(to));
            assets.push(json!({"id": format!("m_{i}"), "path": to, "kind": kind, "key": "k",
                "bytes": bytes, "modifiedMs": modified, "durationMs": ms, "hasAudio": sound}));
        }
        std::fs::write(dir.join("media.json"), json!({"version": 1, "assets": assets}).to_string()).unwrap();
        let scenes: Vec<Value> = (0..20)
            .map(|i| {
                let mut s = json!({"id": format!("s{i:02}"), "duration_ms": 2500 + 100 * i,
                    "text": format!("Scene number {i} says a sentence of a moderate length here.")});
                if i % 3 != 2 {
                    s["narration"] = json!({"voice": "Samantha"});
                }
                s
            })
            .collect();
        let mut tl = json!({"fps": 30, "resolution": {"width": 1920, "height": 1080}, "scenes": scenes,
            "music": {"source": "assets/song.m4a", "volume": 0.4, "beats": {"bpm": 120, "offset_ms": 0},
                      "beat_sync": {"enabled": true, "max_shift_ms": 250}}});
        tl["scenes"][2]["video"] = json!({"src": "assets/clip.mp4", "fit_time": "freeze"});
        tl["scenes"][5]["audio"] = json!({"source": "assets/voice.wav"});
        tl
    }

    /// The editor's case: a project, `fast`, after every edit. Lengths come from `media.json`
    /// (no probe at all), and the whole command (parse, measure, resolve, JSON) is timed.
    #[test]
    fn fast_on_a_20_scene_project_uses_its_media_list_and_is_cheap() {
        let root = scratch("project20");
        let public = public_in(&root);
        let project = root.join("Film");
        let tl = project_of_20(&project);
        let state = ResolveState::default();
        let mut times = Vec::new();
        let mut last = Value::Null;
        for _ in 0..11 {
            let t = Instant::now();
            last = block(resolve_in(&state, args(&tl, None), Some(project.clone()), public.clone()));
            times.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        let v = last;
        assert_eq!(v["ok"], true, "{v}");
        assert_eq!(v["has_errors"], false, "{}", v["problems"]);
        assert_eq!(v["stats"]["manifest_hits"], 3, "{}", v["stats"]);
        assert_eq!(v["stats"]["probes"], 0);
        assert_eq!(v["stats"]["estimated"], 14);
        assert_eq!(v["beats"]["state"], "grid");
        assert_eq!(v["measurements"]["audio_ms"]["assets/voice.wav"], 1234, "the media list's length");
        assert_eq!(v["resolved"]["scenes"].as_array().unwrap().len(), 20);
        // Paths as the timeline writes them.
        assert_eq!(v["resolved"]["timeline"]["scenes"][2]["video"]["src"], "assets/clip.mp4");
        assert!(!public.join("generated/project").exists(), "nothing is staged");
        let mut rest = times[1..].to_vec();
        rest.sort_by(|x, y| x.partial_cmp(y).unwrap());
        eprintln!(
            "resolve_timeline fast, 20 scenes (debug build): first {:.1} ms, then median {:.1} ms, max {:.1} ms",
            times[0],
            rest[rest.len() / 2],
            rest[rest.len() - 1]
        );
        assert!(rest[rest.len() / 2] < 150.0, "fast resolve too slow: {times:?}");
        let _ = std::fs::remove_dir_all(root);
    }
}
