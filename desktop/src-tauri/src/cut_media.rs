//! "按素材出片" (P3-3) in the app: the same steps as `vimmer generate-from-media`
//! (`vimmer_storyboard::cut`), run in the background with progress and cancel. The result is a
//! proposal (timeline, scene list, cost); the editor applies it as one undo step or drops it.
//! Nothing is written here.
//!
//! Money: nothing is sent before the user has seen `cut_from_media_estimate` and confirmed
//! (`cut_from_media_start` refuses without `confirmed`). Only text is sent — the selected files'
//! names, lengths, stored descriptions and transcripts — never a picture, a path or the project
//! name (asserted by `vimmer_storyboard::cut` tests on the request itself).
//!
//! The API key: as for "generate from text" ([`crate::api_key`]); every returned text is scrubbed
//! of it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};
use vimmer_dsl::MAX_DURATION_SECS;
use vimmer_media::{Limits, ManifestEntry, TtsEngine};
use vimmer_storyboard::cut::{self, CutEstimate, CutOptions, CutProgress, MAX_INTENT_CHARS, MODELS};
use vimmer_storyboard::edit_claude::failure_json;
use vimmer_storyboard::generate::{FailureKind, LlmHelper};
use vimmer_storyboard::{Language, Orientation};

use crate::api_key::{helper_key, scrub, NO_KEY_MESSAGE};

pub const PROGRESS_EVENT: &str = "cut-from-media-progress";
pub const FINISHED_EVENT: &str = "cut-from-media-finished";

/// The running cuts, by job (each with its cancel flag).
#[derive(Default)]
pub struct CutState {
    jobs: Mutex<HashMap<String, Arc<AtomicBool>>>,
}

static SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CutArgs {
    pub intent: String,
    /// The files to use; absent: every analyzed video and picture.
    #[serde(default)]
    pub ids: Option<Vec<String>>,
    #[serde(default)]
    pub target_seconds: Option<u32>,
    /// `landscape`, `portrait`, or absent (from the files).
    #[serde(default)]
    pub orientation: Option<String>,
    pub model: String,
    /// The user saw the estimate and pressed the confirm button.
    #[serde(default)]
    pub confirmed: bool,
}

/// Checks the dialog's values; returns the problem in words.
pub fn check_args(a: &CutArgs) -> Result<(), String> {
    if a.intent.trim().is_empty() {
        return Err("Say what the video should be (one sentence).".into());
    }
    if a.intent.chars().count() > MAX_INTENT_CHARS {
        return Err(format!("The request is longer than {MAX_INTENT_CHARS} characters."));
    }
    if !MODELS.contains(&a.model.as_str()) {
        return Err(format!("Unknown model {}.", a.model));
    }
    if a.target_seconds.is_some_and(|s| !(3..=MAX_DURATION_SECS).contains(&u64::from(s))) {
        return Err(format!("The target length must be between 3 and {MAX_DURATION_SECS} seconds."));
    }
    if a.ids.as_ref().is_some_and(|ids| ids.is_empty() || ids.len() > 200) {
        return Err("Select between 1 and 200 files.".into());
    }
    orientation(a)?;
    Ok(())
}

fn orientation(a: &CutArgs) -> Result<Option<Orientation>, String> {
    match a.orientation.as_deref() {
        None | Some("") | Some("auto") => Ok(None),
        Some("landscape") => Ok(Some(Orientation::Landscape)),
        Some("portrait") => Ok(Some(Orientation::Portrait)),
        Some(o) => Err(format!("Unknown orientation `{o}`.")),
    }
}

/// The library's options for these arguments.
pub fn options(a: &CutArgs, language: Language, tts: TtsEngine) -> Result<CutOptions, String> {
    check_args(a)?;
    let mut o = CutOptions::new(a.intent.trim(), language);
    o.ids = a.ids.clone();
    o.target_seconds = a.target_seconds;
    o.orientation = orientation(a)?;
    o.model = a.model.clone();
    o.tts = tts;
    Ok(o)
}

/// `cut_from_media_estimate`'s reply: the library's estimate, what stops a start (no key, no
/// helper, nothing usable), and the fact the confirmation states.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EstimateView {
    #[serde(flatten)]
    pub estimate: CutEstimate,
    pub problem: Option<String>,
    /// Always false: only text descriptions and transcripts are sent.
    pub sends_images: bool,
    /// Where the request would go (no secret value): the confirmation says so.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<crate::api_key::EndpointReport>,
}

/// The estimate for `entries` (the project's media list). No request.
pub fn estimate_view(entries: &[ManifestEntry], a: &CutArgs, language: Language, problem: Option<String>) -> Result<EstimateView, String> {
    let o = options(a, language, TtsEngine::Kokoro)?;
    let picked = cut::pick(entries, o.ids.as_deref());
    let estimate = cut::estimate(&picked, &o)?;
    let problem = problem.or_else(|| {
        (estimate.files == 0).then(|| {
            if o.ids.is_none() {
                "No videos or images in this project have been analyzed yet: analyze media in the Media panel first, or select the files to use.".to_string()
            } else {
                "None of the selected files can be used (audio, icons, fonts, or files no longer in the project).".to_string()
            }
        })
    });
    Ok(EstimateView { estimate, problem, sends_images: false, endpoint: None })
}

/// What a run needs besides the arguments. Tests pass a stand-in helper.
pub struct CutEnv {
    pub helper: LlmHelper,
    pub work_dir: PathBuf,
    pub tts: TtsEngine,
}

/// Runs a cut: the proposal JSON (`vimmer generate-from-media --json`'s), or a failure JSON with
/// a kind the editor explains. `secret` is removed from everything returned.
pub fn run_cut(
    env: &CutEnv,
    entries: &[ManifestEntry],
    a: &CutArgs,
    language: Language,
    limits: &Limits,
    secret: Option<&str>,
    on_progress: &dyn Fn(CutProgress),
) -> Value {
    let result = (|| {
        let o = match options(a, language, env.tts) {
            Ok(o) => o,
            Err(e) => return json!({"ok": false, "error": {"kind": "input", "message": e}}),
        };
        let r = cut::generate_from_media(&env.helper, entries, &o, &env.work_dir, limits, true, on_progress);
        let _ = std::fs::remove_dir_all(&env.work_dir);
        match r {
            Ok(p) => cut::proposal_json(&p),
            Err(f) => {
                let mut v = failure_json(&f);
                if f.kind == FailureKind::Helper && f.message.contains("install_llm.sh") {
                    v["error"]["kind"] = "helper_missing".into();
                }
                if f.kind == FailureKind::Api("auth".into()) {
                    let m = v["error"]["message"].as_str().unwrap_or_default().to_string();
                    v["error"]["message"] = crate::api_key::with_key_note(&m, &crate::api_key::endpoint_report()).into();
                }
                v
            }
        }
    })();
    match secret {
        Some(s) if !s.trim().is_empty() => serde_json::from_str(&scrub(&result.to_string(), Some(s.trim()))).unwrap_or(result),
        _ => result,
    }
}

fn project_entries(app: &AppHandle, dir: &str) -> Result<(PathBuf, Vec<ManifestEntry>), String> {
    let studio = crate::studio::studio(app)?;
    let project = studio.project(dir)?;
    let manifest = studio.project_manifest(&project)?;
    Ok((project, manifest.assets))
}

fn language_of(project: &Path) -> Language {
    cut::project_language(project)
}

/// What a cut would send and cost. No request, the key is not read.
#[tauri::command]
pub async fn cut_from_media_estimate(app: AppHandle, dir: String, args: CutArgs) -> Result<EstimateView, String> {
    crate::studio::blocking(move || {
        let (project, entries) = project_entries(&app, &dir)?;
        let problem = match crate::prefs::llm_helper() {
            Err(e) => Some(e),
            Ok(_) if helper_key().is_none() => Some(NO_KEY_MESSAGE.to_string()),
            Ok(_) => None,
        };
        let mut view = estimate_view(&entries, &args, language_of(&project), problem)?;
        view.endpoint = Some(crate::api_key::endpoint_report());
        Ok(view)
    })
    .await
}

#[derive(Debug, Clone, Serialize)]
pub struct Started {
    pub job: String,
}

/// Starts a cut in the background (after the user confirmed the estimate). Progress and the
/// result come as events carrying the job.
#[tauri::command]
pub fn cut_from_media_start(app: AppHandle, state: State<'_, CutState>, dir: String, args: CutArgs) -> Result<Started, String> {
    if !args.confirmed {
        return Err("This sends the files' descriptions to Claude and costs money: confirm the estimate first.".into());
    }
    check_args(&args)?;
    let (project, entries) = project_entries(&app, &dir)?;
    let job = format!("cut-{}", SEQ.fetch_add(1, Ordering::Relaxed));
    let cancelled = Arc::new(AtomicBool::new(false));
    state.jobs.lock().unwrap_or_else(|e| e.into_inner()).insert(job.clone(), cancelled.clone());
    let cache = app.path().app_cache_dir().map_err(|e| format!("No cache folder: {e}"))?;
    let id = job.clone();
    std::thread::spawn(move || {
        let finished = (|| {
            let Some(key) = helper_key() else {
                return json!({"ok": false, "error": {"kind": "no_api_key", "message": NO_KEY_MESSAGE}});
            };
            let mut helper = match crate::prefs::llm_helper() {
                Ok(h) => h,
                Err(e) => return json!({"ok": false, "error": {"kind": "helper_missing", "message": e}}),
            };
            crate::api_key::prepare_helper(&key, &mut helper);
            let env = CutEnv {
                helper,
                work_dir: cache.join(format!("{id}-{}", crate::render::unix_millis())),
                tts: crate::prefs::new_project_engine()
                    .and_then(|e| TtsEngine::parse(&e))
                    .unwrap_or_else(|| crate::render::default_engine(&crate::render::vimmer_env).0),
            };
            let flag = cancelled.clone();
            let limits = Limits { timeout: None, cancelled: Arc::new(move || flag.load(Ordering::Relaxed)) };
            let progress_app = app.clone();
            let progress_job = id.clone();
            run_cut(&env, &entries, &args, language_of(&project), &limits, key.secret(), &move |p| {
                let _ = progress_app.emit(PROGRESS_EVENT, json!({"job": progress_job, "stage": p.stage, "attempt": p.attempt, "message": p.message}));
            })
        })();
        app.state::<CutState>().jobs.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
        let _ = app.emit(FINISHED_EVENT, json!({"job": id, "result": finished}));
    });
    Ok(Started { job })
}

/// Stops a running cut (the call in flight is abandoned; its tokens are not counted).
#[tauri::command]
pub fn cut_from_media_cancel(state: State<'_, CutState>, job: String) -> bool {
    match state.jobs.lock().unwrap_or_else(|e| e.into_inner()).get(&job) {
        Some(flag) => {
            flag.store(true, Ordering::Relaxed);
            true
        }
        None => false,
    }
}

#[cfg(test)]
#[path = "cut_media_tests.rs"]
mod tests;
