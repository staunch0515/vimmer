//! 偏好设置: the application's machine settings (tool paths, the engine of new projects,
//! background synthesis, render defaults), in `preferences.json` in the app's config folder (the
//! file background synthesis already kept its switch in). Nothing here is in a timeline: what
//! changes a video's content lives in the timeline's `settings` (docs/P1-第10步-报告.md).
//!
//! **Precedence**, for every tool path: a preference set here > the environment variable of this
//! process (`$VIMMER_KOKORO_PYTHON`, …) > the login shell's value of it > the built-in default.
//! The environment stays the fallback, so a set-up made with variables keeps working.
//!
//! **One accessor**: [`env_override`] is consulted first by `render::vimmer_env`, the lookup
//! every scheduler config is built with (render, check, resolve, listen, background synthesis,
//! avatar, align); [`ffmpeg`] replaces every `find_in_path("ffmpeg", …)`; [`llm_helper`] every
//! `LlmHelper::locate(None)` (generate, estimate, assistant). They read the current preferences
//! on each call, so a changed path takes effect without restarting the app.
//!
//! The API key is never stored: the status only says whether the environment has one.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{OnceLock, RwLock};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The file, in the app's config folder.
pub const FILE_NAME: &str = "preferences.json";

/// Largest accepted job count.
pub const MAX_JOBS: usize = 32;

/// `preferences.json`. Every field is optional; keys this version does not know are kept.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preferences {
    /// Background synthesis of narration (synth.rs). Missing: on.
    #[serde(default = "on")]
    pub background_narration: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ffmpeg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whisper_cli: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whisper_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kokoro_python: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kokoro_models: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub llm_python: Option<String>,
    /// `kokoro` or `say`: written into the `settings.tts.engine` of a NEW project (blank or
    /// generated). Missing: new projects get no engine (the render falls back to `$VIMMER_TTS`,
    /// else Kokoro, as before).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_project_engine: Option<String>,
    /// Render defaults: used when the render panel leaves the value at "default".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chunk_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_jobs: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub render_jobs: Option<usize>,
    /// The model "分析素材" describes media with (P3): one of
    /// `vimmer_storyboard::understand::MODELS`. Missing: `claude-haiku-5-5`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub understanding_model: Option<String>,
    /// "接口地址 API endpoint": `anthropic`, `environment` or `other` ([`crate::api_key::EndpointMode`]).
    /// Missing: `anthropic`, i.e. the helpers never see `ANTHROPIC_BASE_URL` or
    /// `ANTHROPIC_AUTH_TOKEN`, however the app was started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_endpoint: Option<String>,
    /// With `apiEndpoint: other` (`ai_service.rs`): the service's address and the model every AI
    /// feature uses. Kept when another endpoint is chosen. The key is in the system keychain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai_base_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai_model: Option<String>,
    /// Keys of a newer version, kept when this one saves.
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

fn on() -> bool {
    true
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            background_narration: true,
            ffmpeg: None,
            whisper_cli: None,
            whisper_model: None,
            kokoro_python: None,
            kokoro_models: None,
            llm_python: None,
            new_project_engine: None,
            chunk_ms: None,
            image_jobs: None,
            render_jobs: None,
            understanding_model: None,
            api_endpoint: None,
            ai_base_url: None,
            ai_model: None,
            other: Map::new(),
        }
    }
}

/// A tool path the preferences can set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Ffmpeg,
    WhisperCli,
    WhisperModel,
    KokoroPython,
    KokoroModels,
    LlmPython,
}

pub const TOOLS: [Tool; 6] =
    [Tool::Ffmpeg, Tool::WhisperCli, Tool::WhisperModel, Tool::KokoroPython, Tool::KokoroModels, Tool::LlmPython];

impl Tool {
    /// The key in `preferences.json` (and in the editor).
    pub fn key(self) -> &'static str {
        match self {
            Tool::Ffmpeg => "ffmpeg",
            Tool::WhisperCli => "whisperCli",
            Tool::WhisperModel => "whisperModel",
            Tool::KokoroPython => "kokoroPython",
            Tool::KokoroModels => "kokoroModels",
            Tool::LlmPython => "llmPython",
        }
    }

    /// The environment variable that set it before preferences existed (still the fallback).
    /// ffmpeg never had one: it is looked for on the login shell's PATH.
    pub fn env_name(self) -> Option<&'static str> {
        match self {
            Tool::Ffmpeg => None,
            Tool::WhisperCli => Some("VIMMER_WHISPER_CLI"),
            Tool::WhisperModel => Some("VIMMER_WHISPER_MODEL"),
            Tool::KokoroPython => Some("VIMMER_KOKORO_PYTHON"),
            Tool::KokoroModels => Some("VIMMER_KOKORO_MODELS"),
            Tool::LlmPython => Some("VIMMER_LLM_PYTHON"),
        }
    }

    pub fn for_env(name: &str) -> Option<Tool> {
        TOOLS.into_iter().find(|t| t.env_name() == Some(name))
    }

    pub fn of(self, p: &Preferences) -> Option<&str> {
        match self {
            Tool::Ffmpeg => p.ffmpeg.as_deref(),
            Tool::WhisperCli => p.whisper_cli.as_deref(),
            Tool::WhisperModel => p.whisper_model.as_deref(),
            Tool::KokoroPython => p.kokoro_python.as_deref(),
            Tool::KokoroModels => p.kokoro_models.as_deref(),
            Tool::LlmPython => p.llm_python.as_deref(),
        }
    }

    /// What is used when nothing is set: a name looked for on PATH, or a path under the home
    /// folder (the install scripts' places).
    pub fn builtin(self, home: Option<&Path>) -> Option<String> {
        let under_home = |rel: &str| home.map(|h| h.join(rel).display().to_string());
        match self {
            Tool::Ffmpeg => Some("ffmpeg".into()),
            Tool::WhisperCli => Some("whisper-cli".into()),
            Tool::WhisperModel => under_home(vimmer_media::transcribe::DEFAULT_MODEL_IN_HOME),
            Tool::KokoroPython => under_home(vimmer_media::kokoro::DEFAULT_KOKORO_PYTHON_IN_HOME),
            Tool::KokoroModels => under_home(vimmer_media::kokoro::DEFAULT_KOKORO_MODELS_IN_HOME),
            Tool::LlmPython => under_home(vimmer_storyboard::generate::DEFAULT_LLM_PYTHON_IN_HOME),
        }
    }
}

/// Where an effective value comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Origin {
    /// Set in 偏好设置.
    Preference,
    /// This process's environment variable.
    Environment,
    /// The login shell's value of the variable (an app started from Finder has no environment).
    LoginShell,
    /// Nothing set: the built-in default.
    Default,
}

fn clean(v: Option<&str>) -> Option<String> {
    v.map(str::trim).filter(|v| !v.is_empty()).map(String::from)
}

/// The precedence, as one pure function: preference > process environment > login shell.
/// `None`: nothing is set (the built-in default applies).
pub fn pick(pref: Option<&str>, process: Option<&str>, shell: Option<&str>) -> Option<(String, Origin)> {
    clean(pref)
        .map(|v| (v, Origin::Preference))
        .or_else(|| clean(process).map(|v| (v, Origin::Environment)))
        .or_else(|| clean(shell).map(|v| (v, Origin::LoginShell)))
}

/// A variable lookup: the process's or the login shell's.
pub type Lookup<'a> = &'a dyn Fn(&str) -> Option<String>;

/// One tool's effective value and where it comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Effective {
    pub key: &'static str,
    pub env: Option<&'static str>,
    /// The value in use; for [`Origin::Default`] the built-in one (a name on PATH or a path).
    pub value: Option<String>,
    pub origin: Origin,
}

pub fn effective_with(tool: Tool, prefs: &Preferences, process: Lookup, shell: Lookup, home: Option<&Path>) -> Effective {
    let env = tool.env_name();
    let (value, origin) = match pick(tool.of(prefs), env.and_then(process).as_deref(), env.and_then(shell).as_deref()) {
        Some((v, o)) => (Some(v), o),
        None => (tool.builtin(home), Origin::Default),
    };
    Effective { key: tool.key(), env, value, origin }
}

/// The engine of new projects and where that comes from. Only [`Origin::Preference`] is written
/// into new projects; otherwise they get no engine and follow `$VIMMER_TTS` / Kokoro.
pub fn new_project_engine_with(prefs: &Preferences, process: Lookup, shell: Lookup) -> (String, Origin) {
    let known = |v: Option<String>| v.and_then(|v| vimmer_media::TtsEngine::parse(v.trim())).map(|e| e.as_str().to_string());
    if let Some(e) = known(clean(prefs.new_project_engine.as_deref())) {
        return (e, Origin::Preference);
    }
    if let Some(e) = known(process("VIMMER_TTS")) {
        return (e, Origin::Environment);
    }
    if let Some(e) = known(shell("VIMMER_TTS")) {
        return (e, Origin::LoginShell);
    }
    ("kokoro".into(), Origin::Default)
}

/// Render machine defaults (chunk length, image jobs, render jobs) and whether each is a
/// preference: the preference, else the CLI's default.
pub fn render_defaults_with(prefs: &Preferences) -> RenderMachineDefaults {
    let d = vimmer_scheduler::RenderOptions::default();
    RenderMachineDefaults {
        chunk_ms: prefs.chunk_ms.unwrap_or(d.chunk_ms),
        image_jobs: prefs.image_jobs.unwrap_or(d.preprocess_jobs),
        render_jobs: prefs.render_jobs.unwrap_or(d.render_jobs),
        builtin_chunk_ms: d.chunk_ms,
        builtin_image_jobs: d.preprocess_jobs,
        builtin_render_jobs: d.render_jobs,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderMachineDefaults {
    pub chunk_ms: u64,
    pub image_jobs: usize,
    pub render_jobs: usize,
    pub builtin_chunk_ms: u64,
    pub builtin_image_jobs: usize,
    pub builtin_render_jobs: usize,
}

/// Checks and tidies preferences the editor sends: blank paths are unset, an engine must be one
/// the render knows, counts must be sensible. Unknown keys of the stored file are kept.
pub fn validated(mut next: Preferences, stored: &Preferences) -> Result<Preferences, String> {
    for slot in [
        &mut next.ffmpeg,
        &mut next.whisper_cli,
        &mut next.whisper_model,
        &mut next.kokoro_python,
        &mut next.kokoro_models,
        &mut next.llm_python,
        &mut next.new_project_engine,
        &mut next.understanding_model,
        &mut next.api_endpoint,
        &mut next.ai_base_url,
        &mut next.ai_model,
    ] {
        *slot = clean(slot.as_deref());
    }
    if let Some(m) = &next.api_endpoint {
        match crate::api_key::EndpointMode::parse(m) {
            Some(mode) => next.api_endpoint = Some(mode.as_str().into()),
            None => return Err(format!("Unknown API endpoint `{m}` (anthropic, environment or other).")),
        }
    }
    if next.api_endpoint.as_deref() == Some("other") {
        next.ai_base_url = Some(crate::ai_service::clean_base_url(next.ai_base_url.as_deref().unwrap_or_default())?);
        if next.ai_model.is_none() {
            return Err("Enter the name of the AI model to use.".into());
        }
    }
    if let Some(m) = &next.understanding_model {
        if !vimmer_storyboard::understand::MODELS.contains(&m.as_str()) {
            return Err(format!(
                "Unknown model `{m}` for describing media ({}).",
                vimmer_storyboard::understand::MODELS.join(", ")
            ));
        }
    }
    if let Some(e) = &next.new_project_engine {
        match vimmer_media::TtsEngine::parse(e) {
            Some(engine) => next.new_project_engine = Some(engine.as_str().into()),
            None => return Err(format!("Unknown voice engine `{e}` (kokoro or say).")),
        }
    }
    if next.chunk_ms.is_some_and(|ms| ms < 1000) {
        return Err("The chunk length must be at least 1000 ms.".into());
    }
    for (name, jobs) in [("image jobs", next.image_jobs), ("render jobs", next.render_jobs)] {
        if jobs.is_some_and(|n| n == 0 || n > MAX_JOBS) {
            return Err(format!("The number of {name} must be 1 to {MAX_JOBS}."));
        }
    }
    next.other = stored.other.clone();
    Ok(next)
}

// ---- Storage ------------------------------------------------------------------------------------

/// The file's preferences; defaults when it is missing or unreadable.
pub fn load(file: &Path) -> Preferences {
    std::fs::read_to_string(file).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn save(file: &Path, prefs: &Preferences) -> Result<(), String> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    }
    let body = serde_json::to_string_pretty(prefs).map_err(|e| e.to_string())? + "\n";
    crate::studio::write_atomic(file, body.as_bytes())
}

/// The preferences in memory and the file they are saved to.
#[derive(Debug, Default)]
pub struct Store {
    file: Option<PathBuf>,
    prefs: Preferences,
}

impl Store {
    pub fn open(file: PathBuf) -> Self {
        Self { prefs: load(&file), file: Some(file) }
    }

    pub fn get(&self) -> &Preferences {
        &self.prefs
    }

    pub fn file(&self) -> Option<&Path> {
        self.file.as_deref()
    }

    /// Changes, checks and saves; the memory changes only when the file was written.
    pub fn update(&mut self, change: impl FnOnce(&mut Preferences)) -> Result<Preferences, String> {
        let mut next = self.prefs.clone();
        change(&mut next);
        let next = validated(next, &self.prefs)?;
        if let Some(file) = &self.file {
            save(file, &next)?;
        }
        self.prefs = next.clone();
        Ok(next)
    }

    /// Sets one key among [`Preferences::other`] (settings the preferences panel does not show,
    /// so it keeps them when it saves) and saves.
    pub fn set_other(&mut self, key: &str, value: Value) -> Result<Preferences, String> {
        let mut next = self.prefs.clone();
        next.other.insert(key.to_string(), value);
        if let Some(file) = &self.file {
            save(file, &next)?;
        }
        self.prefs = next.clone();
        Ok(next)
    }
}

fn store() -> &'static RwLock<Store> {
    static STORE: OnceLock<RwLock<Store>> = OnceLock::new();
    STORE.get_or_init(|| RwLock::new(Store::default()))
}

/// Reads the app's file (at start-up).
pub fn init(file: PathBuf) {
    *store().write().unwrap_or_else(|e| e.into_inner()) = Store::open(file);
}

/// The current preferences (defaults before [`init`], e.g. in tests).
pub fn current() -> Preferences {
    store().read().unwrap_or_else(|e| e.into_inner()).get().clone()
}

pub fn update(change: impl FnOnce(&mut Preferences)) -> Result<Preferences, String> {
    store().write().unwrap_or_else(|e| e.into_inner()).update(change)
}

fn settings_file() -> Option<PathBuf> {
    store().read().unwrap_or_else(|e| e.into_inner()).file().map(Path::to_path_buf)
}

// ---- The accessors ------------------------------------------------------------------------------

/// The preference that stands for a `VIMMER_*` variable, when set (`render::vimmer_env` asks this
/// before the environment).
pub fn env_override(name: &str) -> Option<String> {
    Tool::for_env(name).and_then(|t| clean(t.of(&current())))
}

fn process_env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn home() -> Option<PathBuf> {
    vimmer_media::platform::home_dir()
}

/// The effective value of a tool now.
pub fn effective(tool: Tool) -> Effective {
    effective_with(tool, &current(), &process_env, &crate::render::shell_var, home().as_deref())
}

/// The ffmpeg every desktop command runs: the preference (a path, or a name looked for on the
/// login shell's PATH), else `ffmpeg` on that PATH.
pub fn ffmpeg() -> PathBuf {
    let path = crate::render::user_path();
    match clean(current().ffmpeg.as_deref()) {
        Some(p) => vimmer_media::transcribe::find_executable(&p, Some(&path)).unwrap_or_else(|| PathBuf::from(p)),
        None => crate::render::find_in_path("ffmpeg", &path),
    }
}

/// The Python of the Claude helper: preference > `$VIMMER_LLM_PYTHON` (process, login shell);
/// `None`: the helper's default venv.
pub fn llm_python() -> Option<PathBuf> {
    match effective(Tool::LlmPython) {
        Effective { value: Some(v), origin, .. } if origin != Origin::Default => Some(PathBuf::from(v)),
        _ => None,
    }
}

/// `LlmHelper::locate` with the effective interpreter.
pub fn llm_helper() -> Result<vimmer_storyboard::generate::LlmHelper, String> {
    vimmer_storyboard::generate::LlmHelper::locate(llm_python().as_deref())
}

/// The engine new projects get written into their `settings`, when the preference is set.
/// The model media are described with: the preference, else `claude-haiku-5-5`.
pub fn understanding_model() -> String {
    understanding_model_of(&current())
}

pub fn understanding_model_of(p: &Preferences) -> String {
    clean(p.understanding_model.as_deref())
        .filter(|m| vimmer_storyboard::understand::MODELS.contains(&m.as_str()))
        .unwrap_or_else(|| vimmer_storyboard::understand::DEFAULT_MODEL.to_string())
}

/// Where the Claude helpers send requests: the preference, else `anthropic`.
pub fn api_endpoint() -> crate::api_key::EndpointMode {
    api_endpoint_of(&current())
}

pub fn api_endpoint_of(p: &Preferences) -> crate::api_key::EndpointMode {
    p.api_endpoint.as_deref().and_then(crate::api_key::EndpointMode::parse).unwrap_or_default()
}

pub fn new_project_engine() -> Option<String> {
    clean(current().new_project_engine.as_deref())
}

/// Render defaults now.
pub fn render_defaults() -> RenderMachineDefaults {
    render_defaults_with(&current())
}

/// The render cache's size bound in bytes (P4, `vimmer_scheduler::chunk_cache`), kept under this
/// key among the preferences' other keys: the preferences panel does not show it and keeps it
/// when it saves. `0`: no render cache.
pub const RENDER_CACHE_MAX_KEY: &str = "renderCacheMaxBytes";

/// The bound in `prefs`; missing or unreadable: the scheduler's default (4 GiB).
pub fn render_cache_max_of(prefs: &Preferences) -> u64 {
    prefs
        .other
        .get(RENDER_CACHE_MAX_KEY)
        .and_then(Value::as_u64)
        .unwrap_or(vimmer_scheduler::chunk_cache::DEFAULT_MAX_BYTES)
}

pub fn render_cache_max() -> u64 {
    render_cache_max_of(&current())
}

/// Saves the bound (`None`: back to the default).
pub fn set_render_cache_max(bytes: Option<u64>) -> Result<u64, String> {
    let value = bytes.map_or(Value::Null, Value::from);
    let saved = store().write().unwrap_or_else(|e| e.into_inner()).set_other(RENDER_CACHE_MAX_KEY, value)?;
    Ok(render_cache_max_of(&saved))
}

/// Writes `engine` as the timeline's `settings.tts.engine` unless it names one already.
pub fn stamp_engine(timeline: &mut Value, engine: Option<&str>) {
    let Some(engine) = engine else { return };
    let Some(root) = timeline.as_object_mut() else { return };
    let settings = root.entry("settings").or_insert_with(|| Value::Object(Map::new()));
    let Some(settings) = settings.as_object_mut() else { return };
    let tts = settings.entry("tts").or_insert_with(|| Value::Object(Map::new()));
    if let Some(tts) = tts.as_object_mut() {
        tts.entry("engine").or_insert_with(|| Value::String(engine.into()));
    }
}

/// The same for a parsed timeline (generation).
pub fn stamp_engine_typed(timeline: &mut vimmer_dsl::VideoTimeline, engine: Option<&str>) {
    let Some(engine) = engine.and_then(|e| serde_json::from_value::<vimmer_dsl::EngineName>(Value::String(e.into())).ok()) else {
        return;
    };
    let tts = timeline.settings.get_or_insert_with(Default::default).tts.get_or_insert_with(Default::default);
    if tts.engine.is_none() {
        tts.engine = Some(engine);
    }
}

// ---- Status -------------------------------------------------------------------------------------

/// One line of the read-only status list.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolStatus {
    pub id: &'static str,
    pub label: &'static str,
    pub found: bool,
    /// The file in use (never the API key).
    pub path: Option<String>,
    pub version: Option<String>,
    /// Where the setting comes from (for the API key: the environment or the login shell).
    pub origin: Origin,
    /// What to do when it is missing, or a note (a missing model language).
    pub hint: Option<String>,
}

fn first_line(out: &std::process::Output) -> Option<String> {
    let text = if out.stdout.is_empty() { &out.stderr } else { &out.stdout };
    String::from_utf8_lossy(text).lines().map(str::trim).find(|l| !l.is_empty()).map(|l| l.chars().take(120).collect())
}

fn version_of(program: &Path, arg: &str) -> Option<String> {
    Command::new(program).arg(arg).output().ok().filter(|o| o.status.success()).and_then(|o| first_line(&o))
}

fn origin_of(tools: &[Tool]) -> Origin {
    tools.iter().map(|t| effective(*t).origin).find(|o| *o != Origin::Default).unwrap_or(Origin::Default)
}

/// whisper-cli and its model as the preferences give them (else `$VIMMER_WHISPER_*`, the login
/// shell's PATH and the usual model in the home folder), for local speech recognition.
pub fn whisper() -> Result<vimmer_media::transcribe::WhisperCli, String> {
    let path = crate::render::user_path();
    vimmer_media::transcribe::WhisperCli::locate(given(Tool::WhisperCli).as_deref(), given(Tool::WhisperModel).as_deref(), Some(&path)).map_err(|e| e.to_string())
}

fn given(tool: Tool) -> Option<PathBuf> {
    let e = effective(tool);
    (e.origin != Origin::Default).then(|| e.value.map(PathBuf::from)).flatten()
}

/// Each tool: found or not, the path and version in use, where the setting comes from, the
/// install hint when missing. Runs the tools (`-version`), so call it off the main thread.
pub fn status() -> Vec<ToolStatus> {
    let path = crate::render::user_path();
    let mut out = Vec::new();

    let ffmpeg = ffmpeg();
    let version = version_of(&ffmpeg, "-version");
    out.push(ToolStatus {
        id: "ffmpeg",
        label: "ffmpeg",
        found: version.is_some(),
        path: Some(ffmpeg.display().to_string()),
        version,
        origin: origin_of(&[Tool::Ffmpeg]),
        hint: None,
    });
    if !out[0].found {
        out[0].hint = Some("ffmpeg was not found: install it (`brew install ffmpeg`) or set its path above.".into());
    }

    let whisper = vimmer_media::transcribe::WhisperCli::locate(
        given(Tool::WhisperCli).as_deref(),
        given(Tool::WhisperModel).as_deref(),
        Some(&path),
    );
    out.push(match whisper {
        Ok(w) => ToolStatus {
            id: "whisper",
            label: "whisper-cli",
            found: true,
            path: Some(w.binary.display().to_string()),
            version: w.model.file_name().map(|n| format!("model {}", n.to_string_lossy())),
            origin: origin_of(&[Tool::WhisperCli, Tool::WhisperModel]),
            hint: None,
        },
        Err(e) => ToolStatus {
            id: "whisper",
            label: "whisper-cli",
            found: false,
            path: None,
            version: None,
            origin: origin_of(&[Tool::WhisperCli, Tool::WhisperModel]),
            hint: Some(e.to_string()),
        },
    });

    let kokoro =
        vimmer_media::KokoroSpeech::locate(given(Tool::KokoroPython).as_deref(), given(Tool::KokoroModels).as_deref(), Some(&path));
    out.push(match kokoro {
        Ok(k) => {
            use vimmer_media::KokoroLang;
            let missing: Vec<String> = [KokoroLang::Zh, KokoroLang::En, KokoroLang::Ja]
                .into_iter()
                .filter_map(|l| k.check_models(&[l]).err().map(|e| e.to_string()))
                .collect();
            ToolStatus {
                id: "kokoro",
                label: "Kokoro",
                found: true,
                path: Some(k.python.display().to_string()),
                version: version_of(&k.python, "--version").map(|v| format!("{v} · models {}", k.models.display())),
                origin: origin_of(&[Tool::KokoroPython, Tool::KokoroModels]),
                hint: (!missing.is_empty()).then(|| missing.join("; ")),
            }
        }
        Err(e) => ToolStatus {
            id: "kokoro",
            label: "Kokoro",
            found: false,
            path: None,
            version: None,
            origin: origin_of(&[Tool::KokoroPython, Tool::KokoroModels]),
            hint: Some(e.to_string()),
        },
    });

    out.push(match llm_helper() {
        Ok(h) => ToolStatus {
            id: "llm",
            label: "AI helper (Python)",
            found: true,
            path: Some(h.python.display().to_string()),
            version: version_of(&h.python, "--version"),
            origin: origin_of(&[Tool::LlmPython]),
            hint: None,
        },
        Err(e) => ToolStatus {
            id: "llm",
            label: "AI helper (Python)",
            found: false,
            path: None,
            version: None,
            origin: origin_of(&[Tool::LlmPython]),
            hint: Some(e),
        },
    });

    // Presence only: which credential variable the helpers will use, never its value (for the
    // endpoint preference in force).
    let endpoint = crate::api_key::endpoint_report();
    out.push(ToolStatus {
        id: "apiKey",
        label: endpoint.credential_var,
        found: endpoint.credential_present,
        path: None,
        version: None,
        origin: endpoint.credential_origin,
        hint: (!endpoint.credential_present).then(|| crate::api_key::no_key_message()),
    });

    // `say` is macOS's own narrator: Windows has none, so it is not listed there at all.
    if cfg!(windows) {
        return out;
    }
    let say = crate::render::find_in_path("say", &path);
    out.push(ToolStatus {
        id: "say",
        label: "say (macOS)",
        found: say.is_file(),
        path: say.is_file().then(|| say.display().to_string()),
        version: None,
        origin: Origin::Default,
        hint: (!say.is_file()).then(|| "macOS `say` was not found: the say engine is unavailable.".to_string()),
    });
    out
}

// ---- Commands -----------------------------------------------------------------------------------

/// What the preferences panel shows.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreferencesView {
    /// As stored (unset fields missing).
    pub stored: Preferences,
    /// Every tool path in use and where it comes from.
    pub effective: Vec<Effective>,
    /// The engine new projects get, and whether it is written into them (only a preference is).
    pub new_project_engine: String,
    pub new_project_engine_origin: Origin,
    pub render: RenderMachineDefaults,
    /// The settings file (shown so it can be found).
    pub file: Option<String>,
}

pub fn view() -> PreferencesView {
    let prefs = current();
    let (engine, engine_origin) = new_project_engine_with(&prefs, &process_env, &crate::render::shell_var);
    PreferencesView {
        effective: TOOLS.into_iter().map(effective).collect(),
        new_project_engine: engine,
        new_project_engine_origin: engine_origin,
        render: render_defaults_with(&prefs),
        file: settings_file().map(|f| f.display().to_string()),
        stored: prefs,
    }
}

#[tauri::command]
pub fn get_preferences() -> PreferencesView {
    view()
}

/// Saves the preferences (all fields; a missing one is unset). Background synthesis follows its
/// switch at once.
#[tauri::command]
pub fn set_preferences(app: tauri::AppHandle, preferences: Preferences) -> Result<PreferencesView, String> {
    let before = current().background_narration;
    let saved = update(|p| *p = preferences)?;
    if saved.background_narration != before {
        crate::synth::apply_enabled(&app, saved.background_narration)?;
    }
    Ok(view())
}

#[tauri::command]
pub async fn preferences_status() -> Result<Vec<ToolStatus>, String> {
    tauri::async_runtime::spawn_blocking(status).await.map_err(|e| format!("The status check stopped: {e}"))
}

/// Where the Claude helpers will send requests and which credential they use (no secret value).
#[tauri::command]
pub async fn endpoint_report() -> Result<crate::api_key::EndpointReport, String> {
    tauri::async_runtime::spawn_blocking(crate::api_key::endpoint_report)
        .await
        .map_err(|e| format!("The endpoint check stopped: {e}"))
}

/// "测试连接": a TCP connect to the endpoint's host and port (3 s timeout), off the UI thread.
/// No request is sent and no credential is read into the request.
#[tauri::command]
pub async fn endpoint_check() -> Result<crate::api_key::Reachability, String> {
    tauri::async_runtime::spawn_blocking(|| {
        crate::api_key::check_reachability(&crate::api_key::endpoint_report(), std::time::Duration::from_secs(3))
    })
    .await
    .map_err(|e| format!("The connection test stopped: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_render_cache_bound_survives_a_save_of_the_panel() {
        let file = temp_dir("cache-bound").join("preferences.json");
        let mut store = Store::open(file.clone());
        assert_eq!(render_cache_max_of(store.get()), vimmer_scheduler::chunk_cache::DEFAULT_MAX_BYTES);
        store.set_other(RENDER_CACHE_MAX_KEY, Value::from(1u64 << 30)).unwrap();
        assert_eq!(render_cache_max_of(store.get()), 1 << 30);
        // The preferences panel saves what it shows, without the key: it stays.
        let shown = Preferences { render_jobs: Some(3), ..Preferences::default() };
        store.update(|p| *p = shown).unwrap();
        assert_eq!(render_cache_max_of(store.get()), 1 << 30);
        assert_eq!(render_cache_max_of(&load(&file)), 1 << 30);
        store.set_other(RENDER_CACHE_MAX_KEY, Value::from(0u64)).unwrap();
        assert_eq!(render_cache_max_of(&load(&file)), 0);
        store.set_other(RENDER_CACHE_MAX_KEY, Value::Null).unwrap();
        assert_eq!(render_cache_max_of(&load(&file)), vimmer_scheduler::chunk_cache::DEFAULT_MAX_BYTES);
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    fn none(_: &str) -> Option<String> {
        None
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vimmer-prefs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Preference > process environment > login shell > built-in, for every tool; blanks count
    /// as unset at every level.
    #[test]
    fn precedence_table() {
        use Origin::*;
        let cases: [(Option<&str>, Option<&str>, Option<&str>, Option<(&str, Origin)>); 9] = [
            (Some("/p"), Some("/e"), Some("/s"), Some(("/p", Preference))),
            (Some("/p"), None, None, Some(("/p", Preference))),
            (None, Some("/e"), Some("/s"), Some(("/e", Environment))),
            (Some("  "), Some("/e"), None, Some(("/e", Environment))),
            (None, None, Some("/s"), Some(("/s", LoginShell))),
            (None, Some(""), Some("/s"), Some(("/s", LoginShell))),
            (Some(" /p "), None, None, Some(("/p", Preference))),
            (None, None, None, None),
            (Some(""), Some(" "), Some(""), None),
        ];
        for (i, (p, e, s, want)) in cases.into_iter().enumerate() {
            assert_eq!(pick(p, e, s), want.map(|(v, o)| (v.to_string(), o)), "case {i}");
        }

        let home = Path::new("/Users/me");
        for tool in TOOLS {
            let mut prefs = Preferences::default();
            let env_of = |name: &str| (Some(name) == tool.env_name()).then(|| format!("/env/{name}"));
            let shell_of = |name: &str| (Some(name) == tool.env_name()).then(|| format!("/shell/{name}"));
            let builtin = effective_with(tool, &prefs, &none, &none, Some(home));
            assert_eq!(builtin.origin, Default, "{tool:?}");
            assert_eq!(builtin.value, tool.builtin(Some(home)));
            let shell = effective_with(tool, &prefs, &none, &shell_of, Some(home));
            let env = effective_with(tool, &prefs, &env_of, &shell_of, Some(home));
            match tool.env_name() {
                Some(name) => {
                    assert_eq!((shell.value.as_deref(), shell.origin), (Some(format!("/shell/{name}").as_str()), LoginShell));
                    assert_eq!((env.value.as_deref(), env.origin), (Some(format!("/env/{name}").as_str()), Environment));
                }
                // ffmpeg has no variable: only the preference changes it.
                None => assert_eq!(env.origin, Default),
            }
            let slot = match tool {
                Tool::Ffmpeg => &mut prefs.ffmpeg,
                Tool::WhisperCli => &mut prefs.whisper_cli,
                Tool::WhisperModel => &mut prefs.whisper_model,
                Tool::KokoroPython => &mut prefs.kokoro_python,
                Tool::KokoroModels => &mut prefs.kokoro_models,
                Tool::LlmPython => &mut prefs.llm_python,
            };
            *slot = Some("/pref/x".into());
            let pref = effective_with(tool, &prefs, &env_of, &shell_of, Some(home));
            assert_eq!((pref.value.as_deref(), pref.origin), (Some("/pref/x"), Preference), "{tool:?}");
            if let Some(name) = tool.env_name() {
                assert_eq!(Tool::for_env(name), Some(tool));
            }
        }
    }

    #[test]
    fn new_project_engine_precedence() {
        let env = |v: &'static str| move |name: &str| (name == "VIMMER_TTS").then(|| v.to_string());
        let say = Preferences { new_project_engine: Some("say".into()), ..Preferences::default() };
        let cases: [(&Preferences, Lookup, Lookup, (&str, Origin)); 5] = [
            (&say, &env("kokoro"), &none, ("say", Origin::Preference)),
            (&Preferences::default(), &env("Say"), &env("kokoro"), ("say", Origin::Environment)),
            (&Preferences::default(), &none, &env("say"), ("say", Origin::LoginShell)),
            (&Preferences::default(), &env("espeak"), &none, ("kokoro", Origin::Default)),
            (&Preferences::default(), &none, &none, ("kokoro", Origin::Default)),
        ];
        for (i, (p, e, s, (want, origin))) in cases.into_iter().enumerate() {
            assert_eq!(new_project_engine_with(p, e, s), (want.to_string(), origin), "case {i}");
        }
    }

    #[test]
    fn render_defaults_follow_the_preferences() {
        let d = vimmer_scheduler::RenderOptions::default();
        let plain = render_defaults_with(&Preferences::default());
        assert_eq!((plain.chunk_ms, plain.image_jobs, plain.render_jobs), (d.chunk_ms, d.preprocess_jobs, d.render_jobs));
        let set = Preferences { chunk_ms: Some(5000), image_jobs: Some(6), render_jobs: Some(3), ..Preferences::default() };
        let r = render_defaults_with(&set);
        assert_eq!((r.chunk_ms, r.image_jobs, r.render_jobs), (5000, 6, 3));
        assert_eq!(r.builtin_render_jobs, d.render_jobs);
    }

    #[test]
    fn bad_values_are_refused_and_blanks_unset() {
        let stored = Preferences::default();
        let bad = |p: Preferences| validated(p, &stored).unwrap_err();
        assert!(bad(Preferences { new_project_engine: Some("espeak".into()), ..Preferences::default() }).contains("espeak"));
        assert!(bad(Preferences { chunk_ms: Some(10), ..Preferences::default() }).contains("1000"));
        assert!(bad(Preferences { render_jobs: Some(0), ..Preferences::default() }).contains("render jobs"));
        assert!(bad(Preferences { understanding_model: Some("gpt-9".into()), ..Preferences::default() }).contains("gpt-9"));
        assert_eq!(understanding_model_of(&Preferences::default()), "claude-haiku-5-5");
        let opus = Preferences { understanding_model: Some("claude-opus-5-5".into()), ..Preferences::default() };
        assert_eq!(understanding_model_of(&opus), "claude-opus-5-5");
        assert!(bad(Preferences { image_jobs: Some(MAX_JOBS + 1), ..Preferences::default() }).contains("image jobs"));
        assert!(bad(Preferences { api_endpoint: Some("ollama".into()), ..Preferences::default() }).contains("ollama"));
        let ok = validated(
            Preferences { ffmpeg: Some("  ".into()), kokoro_python: Some(" /k/python ".into()), new_project_engine: Some("Say".into()), ..Preferences::default() },
            &stored,
        )
        .unwrap();
        assert_eq!(ok.ffmpeg, None);
        assert_eq!(ok.kokoro_python.as_deref(), Some("/k/python"));
        assert_eq!(ok.new_project_engine.as_deref(), Some("say"));
    }

    /// Saved, read back after a "restart", the old file (background switch only) still read,
    /// unknown keys kept, a failed check leaving file and memory alone.
    #[test]
    fn persistence() {
        let dir = temp_dir("persist");
        let file = dir.join(FILE_NAME);
        // The file background synthesis wrote before preferences existed.
        std::fs::write(&file, "{\n  \"backgroundNarration\": false,\n  \"fromANewerVersion\": [1, 2]\n}\n").unwrap();
        let mut store = Store::open(file.clone());
        assert!(!store.get().background_narration);
        assert_eq!(store.get().ffmpeg, None);

        store
            .update(|p| {
                p.kokoro_python = Some("/opt/k/bin/python".into());
                p.render_jobs = Some(4);
                p.background_narration = true;
            })
            .unwrap();
        let written: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(written["kokoroPython"], "/opt/k/bin/python");
        assert_eq!(written["renderJobs"], 4);
        assert_eq!(written["backgroundNarration"], true);
        assert_eq!(written["fromANewerVersion"], serde_json::json!([1, 2]), "unknown keys are kept");
        assert!(written.get("ffmpeg").is_none(), "unset fields are left out");

        let reopened = Store::open(file.clone());
        assert_eq!(reopened.get(), store.get());

        let before = std::fs::read_to_string(&file).unwrap();
        assert!(store.update(|p| p.chunk_ms = Some(1)).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
        assert_eq!(store.get().chunk_ms, None);

        // Unset again: the key leaves the file and the environment decides once more.
        store.update(|p| p.kokoro_python = None).unwrap();
        let env = |name: &str| (name == "VIMMER_KOKORO_PYTHON").then(|| "/env/python".to_string());
        let e = effective_with(Tool::KokoroPython, store.get(), &env, &none, None);
        assert_eq!((e.value.as_deref(), e.origin), (Some("/env/python"), Origin::Environment));

        // A missing or broken file reads as defaults.
        assert_eq!(load(&dir.join("nope.json")), Preferences::default());
        std::fs::write(&file, "not json").unwrap();
        assert_eq!(load(&file), Preferences::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// "接口地址": `anthropic` unless the file says `environment`; saved, read back, unset again.
    #[test]
    fn another_ai_service_needs_an_address_and_a_model() {
        let other = |url: Option<&str>, model: Option<&str>| {
            let p = Preferences { api_endpoint: Some("other".into()), ai_base_url: url.map(Into::into), ai_model: model.map(Into::into), ..Preferences::default() };
            validated(p, &Preferences::default())
        };
        let ok = other(Some("https://api.deepseek.com/v1/"), Some(" deepseek-chat ")).unwrap();
        assert_eq!((ok.ai_base_url.as_deref(), ok.ai_model.as_deref()), (Some("https://api.deepseek.com/v1"), Some("deepseek-chat")));
        assert!(other(None, Some("m")).is_err());
        assert!(other(Some("https://api.deepseek.com/v1"), Some(" ")).is_err());
        // Switching back to Claude keeps both for the next time.
        let back = validated(Preferences { api_endpoint: None, ..ok }, &Preferences::default()).unwrap();
        assert_eq!(back.ai_model.as_deref(), Some("deepseek-chat"));
    }

    #[test]
    fn the_api_endpoint_preference_defaults_to_anthropic_and_persists() {
        use crate::api_key::EndpointMode;
        assert_eq!(api_endpoint_of(&Preferences::default()), EndpointMode::Anthropic);
        assert_eq!(api_endpoint(), EndpointMode::Anthropic, "no preferences file: the default");
        let garbage = Preferences { api_endpoint: Some("nonsense".into()), ..Preferences::default() };
        assert_eq!(api_endpoint_of(&garbage), EndpointMode::Anthropic, "an unknown stored value falls back");

        let dir = temp_dir("endpoint");
        let file = dir.join(FILE_NAME);
        std::fs::write(&file, "{\n  \"backgroundNarration\": true\n}\n").unwrap();
        let mut store = Store::open(file.clone());
        assert_eq!(api_endpoint_of(store.get()), EndpointMode::Anthropic, "an older file");
        store.update(|p| p.api_endpoint = Some(" environment ".into())).unwrap();
        let written: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(written["apiEndpoint"], "environment");
        assert_eq!(api_endpoint_of(Store::open(file.clone()).get()), EndpointMode::Environment);
        assert!(store.update(|p| p.api_endpoint = Some("localhost".into())).is_err());
        assert_eq!(api_endpoint_of(store.get()), EndpointMode::Environment, "a refused value changes nothing");
        store.update(|p| p.api_endpoint = Some("anthropic".into())).unwrap();
        assert_eq!(api_endpoint_of(Store::open(file.clone()).get()), EndpointMode::Anthropic);
        store.update(|p| p.api_endpoint = None).unwrap();
        let written: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert!(written.get("apiEndpoint").is_none());
        assert_eq!(api_endpoint_of(store.get()), EndpointMode::Anthropic);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn new_projects_get_the_engine_only_when_set() {
        let mut blank = crate::studio::blank_timeline("x", "landscape");
        stamp_engine(&mut blank, None);
        assert!(blank.get("settings").is_none());
        stamp_engine(&mut blank, Some("say"));
        assert_eq!(blank["settings"]["tts"]["engine"], "say");
        stamp_engine(&mut blank, Some("kokoro"));
        assert_eq!(blank["settings"]["tts"]["engine"], "say", "an engine already named is kept");
        let t: vimmer_dsl::VideoTimeline = serde_json::from_value(blank).unwrap();
        assert_eq!(t.settings.unwrap().tts.unwrap().engine, Some(vimmer_dsl::EngineName::Say));

        let mut typed: vimmer_dsl::VideoTimeline =
            serde_json::from_value(crate::studio::blank_timeline("y", "portrait")).unwrap();
        stamp_engine_typed(&mut typed, Some("kokoro"));
        assert_eq!(typed.settings.as_ref().unwrap().tts.as_ref().unwrap().engine, Some(vimmer_dsl::EngineName::Kokoro));
        let mut untouched: vimmer_dsl::VideoTimeline =
            serde_json::from_value(crate::studio::blank_timeline("z", "portrait")).unwrap();
        stamp_engine_typed(&mut untouched, None);
        assert!(untouched.settings.is_none());
    }
}
