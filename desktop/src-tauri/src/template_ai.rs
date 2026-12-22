//! "Fill with AI" for video templates: Claude writes a template's text and number slots from the
//! user's description (`vimmer_storyboard::template_ai`). The result is values for the form; the
//! user edits them and the project is made by `templates::create_from_template`. Nothing is
//! written here.
//!
//! Money: `template_fill_estimate` computes the cost locally and sends nothing; the editor shows
//! it and calls `template_fill` only after the user confirms. Only text is sent: the template's
//! name, description, guidance and its text and number slots, and the description (asserted by
//! `vimmer_storyboard::template_ai` tests on the request itself). No file, no path.
//!
//! The API key and the endpoint: as for every other model call here ([`crate::api_key`]); every
//! returned text is scrubbed of the key.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tauri::{AppHandle, Manager, State};
use vimmer_media::Limits;
use vimmer_storyboard::edit_claude::failure_kind_name;
use vimmer_storyboard::generate::{FailureKind, LlmHelper};
use vimmer_storyboard::template_ai::{self, FillOptions, DEFAULT_MODEL, MAX_DESCRIPTION_CHARS, MODELS};
use vimmer_storyboard::Language;

use crate::api_key::{helper_key, scrub, no_key_message};

/// The running fills (each with its cancel flag).
#[derive(Default)]
pub struct FillState {
    jobs: Mutex<HashMap<u64, Arc<AtomicBool>>>,
}

static SEQ: AtomicU64 = AtomicU64::new(1);

/// Why a fill (or its estimate) did not happen. `kind` is one the editor explains: `input`,
/// `no_api_key`, `helper_missing`, `helper`, `auth`, `permission`, `not_found`, `rate_limit`,
/// `bad_request`, `api_error`, `timeout`, `connection`, `refusal`, `max_tokens`, `no_text`,
/// `timed_out`, `cancelled`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FillError {
    pub kind: String,
    pub message: String,
}

impl FillError {
    fn new(kind: &str, message: impl Into<String>) -> Self {
        Self { kind: kind.into(), message: message.into() }
    }
    fn input(message: impl Into<String>) -> Self {
        Self::new("input", message)
    }
}

/// `template_fill_estimate`'s reply.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EstimateView {
    pub usd: f64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub model: String,
}

/// `template_fill`'s reply: the values for the form, what was not taken and why, and the cost.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FillView {
    /// Slot id to value (a string, or a number for a number slot). A slot that is not here was
    /// left for the user.
    pub values: Map<String, Value>,
    pub rejected: Vec<String>,
    pub note: Option<String>,
    pub usd: f64,
    pub model: String,
}

/// Checks the dialog's values and makes the library's options.
pub fn options(description: &str, language: &str, model: Option<&str>) -> Result<FillOptions, FillError> {
    let description = description.trim();
    if description.is_empty() {
        return Err(FillError::input("Describe what the video is about."));
    }
    if description.chars().count() > MAX_DESCRIPTION_CHARS {
        return Err(FillError::input(format!("The description is longer than {MAX_DESCRIPTION_CHARS} characters.")));
    }
    let language = match language {
        "zh" => Language::Zh,
        "en" => Language::En,
        "ja" => Language::Ja,
        other => return Err(FillError::input(format!("Unknown language `{other}`."))),
    };
    let model = model.map(str::trim).filter(|m| !m.is_empty()).unwrap_or(DEFAULT_MODEL);
    if !MODELS.contains(&model) {
        return Err(FillError::input(format!("Unknown model {model}.")));
    }
    let mut o = FillOptions::new(description, language);
    o.model = model.to_string();
    Ok(o)
}

fn template_of(root: &Path, id: &str) -> Result<vimmer_storyboard::template::Template, FillError> {
    crate::templates::find(root, id).map_err(FillError::input)
}

/// What filling template `id` of `root` would cost. No request, the key is not read.
pub fn estimate_view(root: &Path, id: &str, description: &str, language: &str, model: Option<&str>) -> Result<EstimateView, FillError> {
    let o = options(description, language, model)?;
    let t = template_of(root, id)?;
    if let Some(why) = template_ai::problem(&t, &o) {
        return Err(FillError::input(why));
    }
    let e = template_ai::estimate(&t, &o).map_err(FillError::input)?;
    Ok(EstimateView { usd: e.usd, input_tokens: e.input_tokens, output_tokens: e.output_tokens, model: e.model })
}

/// What a run needs besides the arguments. Tests pass a stand-in helper.
pub struct FillEnv {
    pub helper: LlmHelper,
    pub work_dir: PathBuf,
}

/// Asks the model and returns the values, or a failure with a kind the editor explains.
/// `secret` is removed from everything returned.
#[allow(clippy::too_many_arguments)]
pub fn run_fill(
    env: &FillEnv,
    root: &Path,
    id: &str,
    description: &str,
    language: &str,
    model: Option<&str>,
    limits: &Limits,
    secret: Option<&str>,
) -> Result<FillView, FillError> {
    let clean = |text: &str| match secret {
        Some(s) if !s.trim().is_empty() => scrub(text, Some(s.trim())),
        _ => text.to_string(),
    };
    let o = options(description, language, model)?;
    let t = template_of(root, id)?;
    if let Some(why) = template_ai::problem(&t, &o) {
        return Err(FillError::input(why));
    }
    let r = template_ai::fill_with_model(&env.helper, &t, &o, &env.work_dir, limits, true);
    let _ = std::fs::remove_dir_all(&env.work_dir);
    match r {
        Ok(f) => {
            let view = FillView { values: f.values, rejected: f.rejected, note: f.note, usd: f.usd, model: f.model };
            // The key cannot be in a model's reply, but nothing leaves here unscrubbed.
            let text = serde_json::to_string(&view).expect("serializes");
            Ok(serde_json::from_str(&clean(&text)).unwrap_or(view))
        }
        Err(f) => {
            let kind = if f.kind == FailureKind::Helper && f.message.contains("install_llm.sh") {
                "helper_missing".to_string()
            } else {
                failure_kind_name(&f.kind)
            };
            Err(FillError { kind, message: clean(&f.message) })
        }
    }
}

/// What a fill would cost. Sends nothing.
#[tauri::command]
pub async fn template_fill_estimate(template_id: String, description: String, language: String, model: Option<String>) -> Result<EstimateView, FillError> {
    tauri::async_runtime::spawn_blocking(move || {
        estimate_view(&crate::templates::templates_dir(), &template_id, &description, &language, model.as_deref())
    })
    .await
    .map_err(|e| FillError::new("helper", format!("The task stopped: {e}")))?
}

/// Asks Claude for the template's values (after the user confirmed the estimate in the editor).
/// Runs until the answer is back, or `template_fill_cancel` stops it.
#[tauri::command]
pub async fn template_fill(
    app: AppHandle,
    state: State<'_, FillState>,
    template_id: String,
    description: String,
    language: String,
    model: Option<String>,
) -> Result<FillView, FillError> {
    // Bad values are refused before the key is looked up or a job exists.
    options(&description, &language, model.as_deref())?;
    let cache = app.path().app_cache_dir().map_err(|e| FillError::new("helper", format!("No cache folder: {e}")))?;
    let job = SEQ.fetch_add(1, Ordering::Relaxed);
    let cancelled = Arc::new(AtomicBool::new(false));
    state.jobs.lock().unwrap_or_else(|e| e.into_inner()).insert(job, cancelled.clone());
    let result = tauri::async_runtime::spawn_blocking(move || {
        let Some(key) = helper_key() else {
            return Err(FillError::new("no_api_key", no_key_message()));
        };
        let mut helper = crate::prefs::llm_helper().map_err(|e| FillError::new("helper_missing", e))?;
        crate::api_key::prepare_helper(&key, &mut helper);
        let env = FillEnv { helper, work_dir: cache.join(format!("template-fill-{job}-{}", crate::render::unix_millis())) };
        let limits = Limits { timeout: None, cancelled: Arc::new(move || cancelled.load(Ordering::Relaxed)) };
        run_fill(&env, &crate::templates::templates_dir(), &template_id, &description, &language, model.as_deref(), &limits, key.secret()).map_err(|mut e| {
            if e.kind == "auth" {
                e.message = crate::api_key::with_key_note(&e.message, &crate::api_key::endpoint_report());
            }
            e
        })
    })
    .await
    .unwrap_or_else(|e| Err(FillError::new("helper", format!("The task stopped: {e}"))));
    state.jobs.lock().unwrap_or_else(|e| e.into_inner()).remove(&job);
    result
}

/// Stops the running fill (the call in flight is abandoned; its tokens are not counted). True
/// when one was running; `template_fill` then ends with kind `cancelled`.
#[tauri::command]
pub fn template_fill_cancel(state: State<'_, FillState>) -> bool {
    let jobs = state.jobs.lock().unwrap_or_else(|e| e.into_inner());
    for flag in jobs.values() {
        flag.store(true, Ordering::Relaxed);
    }
    !jobs.is_empty()
}

#[cfg(test)]
#[path = "template_ai_tests.rs"]
mod tests;
