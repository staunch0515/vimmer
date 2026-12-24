//! "Make from…" in the app: recipes (`vimmer-recipe/1`, docs/recipe-格式说明.md), the same
//! engine as `vimmer recipe run` (`vimmer_storyboard::{recipe, recipe_read, recipe_run}`), run in
//! the background with progress and cancel, ending in one project per video and language.
//!
//! 1. `list_recipes` / `import_recipe`: the shipped recipes (`$VIMMER_RECIPES`, else the
//!    repository's `recipes/`) and the imported ones (the app's data folder, `recipes/`).
//! 2. `recipe_read_start`: reads the address (a list page: each item) or the file, free. The
//!    sources are kept here under a read id.
//! 3. `recipe_estimate`: what Claude costs for the chosen items and languages.
//! 4. `recipe_make_start` (refused without `confirmed`): each item's video, then its
//!    translations; each becomes a project in the projects root as soon as it is made.
//!
//! Money: nothing is sent before the user has seen the estimate and confirmed. The API key: as
//! for every other model call here ([`crate::api_key`]); every returned text is scrubbed of it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};
use vimmer_media::Limits;
use vimmer_storyboard::edit_claude::failure_kind_name;
use vimmer_storyboard::generate::{FailureKind, GenerateFailure, LlmHelper, Usage};
use vimmer_storyboard::product_fetch::{self, Tools};
use vimmer_storyboard::product_pipeline::Cost;
use vimmer_storyboard::product_video::Row;
use vimmer_storyboard::recipe::{self, InputKind, Loaded};
use vimmer_storyboard::recipe_read::{self, Source, UrlUse};
use vimmer_storyboard::recipe_run::{self, RecipePlan};
use vimmer_storyboard::template::Template;
use vimmer_storyboard::template_ai::MODELS;
use vimmer_storyboard::template_batch;
use vimmer_storyboard::Language;

use crate::api_key::{helper_key, scrub, no_key_message};
use crate::studio::{ProjectSummary, Studio};

pub const PROGRESS_EVENT: &str = "recipe-progress";
pub const READ_EVENT: &str = "recipe-read";
pub const FINISHED_EVENT: &str = "recipe-finished";

/// The running job (one at a time) with its cancel flag, and the sources read, by read id.
#[derive(Default)]
pub struct RecipeState {
    jobs: Mutex<HashMap<String, Arc<AtomicBool>>>,
    reads: Mutex<HashMap<String, Arc<ReadSources>>>,
}

/// One read: the recipe and its sources.
pub struct ReadSources {
    pub loaded: Loaded,
    pub sources: Vec<Source>,
}

static SEQ: AtomicU64 = AtomicU64::new(1);

fn code(l: Language) -> &'static str {
    vimmer_storyboard::template_translate::language_code(l)
}

fn language_label(l: Language) -> &'static str {
    match l {
        Language::Zh => "Chinese",
        Language::Ja => "Japanese",
        Language::En => "English",
    }
}

fn language(c: &str) -> Result<Language, String> {
    recipe_run::language(c).ok_or_else(|| format!("Unknown language `{c}` (zh, ja or en)."))
}

/// The shipped recipes: `$VIMMER_RECIPES`, else the repository's `recipes/`.
pub fn shipped_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("VIMMER_RECIPES").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    if let Some(dir) = crate::runtime::bundled("recipes") {
        return dir;
    }
    let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../recipes");
    here.canonicalize().unwrap_or(here)
}

fn imported_dir(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_data_dir().map_err(|e| format!("No data folder: {e}"))?.join("recipes"))
}

/// The programs a page read runs, found the way the rest of the app finds them.
pub(crate) fn tools() -> Tools {
    let path = crate::render::user_path();
    let ffmpeg = crate::prefs::ffmpeg();
    let beside = vimmer_media::platform::existing_program(&ffmpeg.with_file_name("ffprobe"));
    Tools {
        // Windows 10 and 11 come with curl.exe in System32.
        curl: if cfg!(windows) { crate::render::find_in_path("curl", &path) } else { "/usr/bin/curl".into() },
        ffprobe: beside.unwrap_or_else(|| crate::render::find_in_path("ffprobe", &path)),
        ffmpeg,
        node: std::env::var_os("VIMMER_NODE").map(PathBuf::from).or_else(crate::runtime::node).unwrap_or_else(|| crate::render::find_in_path("node", &path)),
        chrome: None,
    }
}

// ---- 1. The recipes ----

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RecipeView {
    pub id: String,
    pub name: String,
    pub description: String,
    pub button: String,
    /// `url`, `table`, `json`.
    pub kind: String,
    pub prompt: String,
    pub placeholder: String,
    pub formats: Vec<String>,
    pub pick_rows: bool,
    /// The standard language (`zh`, `ja`, `en`; `source`: the source's) and the others offered.
    pub standard: String,
    pub offer: Vec<String>,
    /// Whether Claude writes part of the video (it then costs money).
    pub claude: bool,
    pub see_pictures: bool,
    pub model: String,
    /// Imported by the user (else shipped).
    pub imported: bool,
    /// What `vimmer recipe check` finds; a recipe with problems cannot be used.
    pub problems: Vec<String>,
}

fn view(l: &Loaded, imported: bool, templates: &Path) -> RecipeView {
    let r = &l.recipe;
    let claude = r.fill.claude.as_ref();
    RecipeView {
        id: r.id.clone(),
        name: r.name.clone(),
        description: r.description.clone(),
        button: if r.button.is_empty() { r.name.clone() } else { r.button.clone() },
        kind: match r.input.kind {
            InputKind::Url => "url",
            InputKind::Table => "table",
            InputKind::Json => "json",
        }
        .into(),
        prompt: r.input.prompt.clone(),
        placeholder: r.input.placeholder.clone(),
        formats: if r.input.formats.is_empty() && r.input.kind == InputKind::Table { vec!["csv".into(), "xlsx".into()] } else { r.input.formats.clone() },
        pick_rows: r.input.pick_rows,
        standard: r.languages.standard.clone(),
        offer: r.languages.offer.clone(),
        claude: claude.is_some(),
        see_pictures: claude.is_some_and(|c| c.see_pictures),
        model: claude.and_then(|c| c.model.clone()).unwrap_or_else(|| vimmer_storyboard::template_ai::DEFAULT_MODEL.to_string()),
        imported,
        problems: recipe::check(l, templates),
    }
}

/// Every recipe: the imported ones first (one with a shipped recipe's id replaces it).
pub fn list(shipped: &Path, imported: &Path, templates: &Path) -> Vec<RecipeView> {
    let mut out: Vec<RecipeView> = Vec::new();
    for (dir, is_imported) in [(imported, true), (shipped, false)] {
        let Ok(entries) = std::fs::read_dir(dir) else { continue };
        let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.join(recipe::RECIPE_FILE).is_file()).collect();
        dirs.sort();
        for d in dirs {
            if let Ok(l) = recipe::load(&d) {
                if !out.iter().any(|v| v.id == l.recipe.id) {
                    out.push(view(&l, is_imported, templates));
                }
            }
        }
    }
    out
}

fn find(shipped: &Path, imported: &Path, id: &str) -> Result<Loaded, String> {
    if id.is_empty() || id.contains(['/', '\\']) || id.starts_with('.') {
        return Err(format!("`{id}` is not a recipe."));
    }
    for dir in [imported, shipped] {
        let d = dir.join(id);
        if d.join(recipe::RECIPE_FILE).is_file() {
            return recipe::load(&d);
        }
    }
    Err(format!("There is no recipe `{id}`."))
}

#[tauri::command]
pub async fn list_recipes(app: AppHandle) -> Result<Vec<RecipeView>, String> {
    let imported = imported_dir(&app)?;
    tauri::async_runtime::spawn_blocking(move || list(&shipped_dir(), &imported, &crate::templates::templates_dir())).await.map_err(|e| format!("The task stopped: {e}"))
}

/// Checks the recipe in `from` and copies it into `imported` (replacing one with its id).
pub fn import(from: &Path, imported: &Path, templates: &Path) -> Result<RecipeView, String> {
    let l = recipe::load(from).map_err(|e| format!("Not a recipe: {e}"))?;
    let bad = recipe::check(&l, templates);
    if !bad.is_empty() {
        return Err(format!("The recipe was not imported:\n- {}", bad.join("\n- ")));
    }
    let to = imported.join(&l.recipe.id);
    if to.exists() {
        std::fs::remove_dir_all(&to).map_err(|e| format!("Could not replace {}: {e}", to.display()))?;
    }
    copy_dir(from, &to).map_err(|e| format!("Could not copy the recipe: {e}"))?;
    let copied = recipe::load(&to)?;
    Ok(view(&copied, true, templates))
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let name = e.file_name();
        if name.to_string_lossy().starts_with("._") || name == ".DS_Store" {
            continue;
        }
        let p = e.path();
        if p.is_dir() {
            copy_dir(&p, &to.join(&name))?;
        } else {
            std::fs::copy(&p, to.join(&name))?;
        }
    }
    Ok(())
}

/// "Import a recipe…": the folder the user picked (the one with recipe.json).
#[tauri::command]
pub async fn import_recipe(app: AppHandle, path: String) -> Result<RecipeView, String> {
    let imported = imported_dir(&app)?;
    tauri::async_runtime::spawn_blocking(move || import(Path::new(&path), &imported, &crate::templates::templates_dir())).await.map_err(|e| format!("The task stopped: {e}"))?
}

// ---- 2. Reading ----

#[derive(Debug, Clone, Serialize)]
pub struct Started {
    pub job: String,
}

fn start_job(state: &RecipeState) -> Result<(String, Arc<AtomicBool>), String> {
    let mut jobs = state.jobs.lock().unwrap_or_else(|e| e.into_inner());
    if !jobs.is_empty() {
        return Err("A video is already being made; wait for it or cancel it.".into());
    }
    let id = format!("recipe-{}", SEQ.fetch_add(1, Ordering::Relaxed));
    let flag = Arc::new(AtomicBool::new(false));
    jobs.insert(id.clone(), flag.clone());
    Ok((id, flag))
}

fn end_job(app: &AppHandle, job: &str) {
    app.state::<RecipeState>().jobs.lock().unwrap_or_else(|e| e.into_inner()).remove(job);
}

/// One item read, as the dialog lists it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ItemView {
    pub index: usize,
    pub name: String,
    /// The page's address, or the table row.
    pub source: String,
    pub fields: usize,
    pub pictures: usize,
    /// Required fields not found.
    pub missing: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ReadView {
    pub id: String,
    pub recipe: String,
    pub items: Vec<ItemView>,
    /// The standard language this read gets unless the user picks another.
    pub language: String,
}

/// Reads `input` (an address, or a file) for recipe `l`. Sources from the web go under `store`.
/// A source that cannot make a video ([`recipe_read::unusable`]) is refused (one) or left out
/// with a warning (several), before anything is paid for.
pub fn read(l: &Loaded, input: &str, store: &Path, templates: &Path, tools: &Tools, log: &mut dyn FnMut(&str), cancelled: &dyn Fn() -> bool) -> Result<Vec<Source>, String> {
    let t = l.template(templates)?;
    let all = read_all(l, input, store, tools, log, cancelled)?;
    let several = all.len() > 1;
    let mut out = Vec::new();
    for s in all {
        match recipe_read::unusable(&s, &t) {
            None => out.push(s),
            Some(why) if !several => return Err(why),
            Some(why) => log(&format!("warning: {} left out: {why}", s.url.clone().unwrap_or_else(|| format!("row {}", s.line.unwrap_or(0))))),
        }
    }
    Ok(out)
}

fn read_all(l: &Loaded, input: &str, store: &Path, tools: &Tools, log: &mut dyn FnMut(&str), cancelled: &dyn Fn() -> bool) -> Result<Vec<Source>, String> {
    let r = &l.recipe;
    match r.input.kind {
        InputKind::Url => {
            let urls = match recipe_read::url_use(r, input)? {
                UrlUse::Item => vec![input.trim().to_string()],
                UrlUse::List => {
                    log(&format!("Reading the list {}", input.trim()));
                    let via = recipe_read::import_options(r).via;
                    let html = product_fetch::fetch_page(input.trim(), via, r.read.fetch.wait_css.as_deref(), tools, log, cancelled)?;
                    let links = recipe_read::list_links(r, input.trim(), &html);
                    if links.is_empty() {
                        return Err("The list page has no items this recipe knows.".into());
                    }
                    log(&format!("{} item(s) on the list", links.len()));
                    links
                }
            };
            let mut out = Vec::new();
            let n = urls.len();
            for (k, u) in urls.iter().enumerate() {
                if cancelled() {
                    return Err(product_fetch::CANCELLED.into());
                }
                if n > 1 {
                    log(&format!("Item {} of {n}", k + 1));
                }
                let dir = store.join(&r.id).join(product_fetch::folder_name(u));
                match recipe_read::read_page(l, u, &dir, tools, log, cancelled) {
                    Ok(s) => out.push(s),
                    Err(e) if e == product_fetch::CANCELLED => return Err(e),
                    Err(e) if n == 1 => return Err(e),
                    Err(e) => log(&format!("warning: {u}: {e}")),
                }
            }
            Ok(out)
        }
        InputKind::Table | InputKind::Json => {
            if input.contains("://") {
                return Err(format!("{} takes a file, not an address.", r.name));
            }
            recipe_read::read_data(l, Path::new(input.trim()))
        }
    }
}

fn read_view(id: &str, l: &Loaded, sources: &[Source]) -> ReadView {
    let standard = recipe_run::language(&l.recipe.languages.standard).or_else(|| sources.first().map(Source::language)).unwrap_or(Language::En);
    ReadView {
        id: id.into(),
        recipe: l.recipe.id.clone(),
        items: sources
            .iter()
            .enumerate()
            .map(|(k, s)| ItemView {
                index: k,
                name: vimmer_storyboard::recipe_fill::video_name(&l.recipe, s),
                source: s.url.clone().unwrap_or_else(|| format!("row {}", s.line.unwrap_or(k + 1))),
                fields: s.fields.len(),
                pictures: s.pictures.len(),
                missing: s.missing.clone(),
            })
            .collect(),
        language: code(standard).into(),
    }
}

/// Reads the address or file (free). Progress: `recipe-progress` events (`stage: "read"`); the
/// result: one `recipe-read` event `{job, ok, read?, error?, cancelled}`.
#[tauri::command]
pub fn recipe_read_start(app: AppHandle, state: State<'_, RecipeState>, recipe: String, input: String) -> Result<Started, String> {
    let l = find(&shipped_dir(), &imported_dir(&app)?, &recipe)?;
    let bad = recipe::check(&l, &crate::templates::templates_dir());
    if !bad.is_empty() {
        return Err(format!("This recipe has problems:\n- {}", bad.join("\n- ")));
    }
    if l.recipe.input.kind == InputKind::Url {
        recipe_read::url_use(&l.recipe, &input)?;
    }
    let store = app.path().app_data_dir().map_err(|e| format!("No data folder: {e}"))?.join("recipe-sources");
    let (job, flag) = start_job(&state)?;
    let id = job.clone();
    std::thread::spawn(move || {
        let progress_app = app.clone();
        let progress_job = id.clone();
        let mut log = |line: &str| {
            let _ = progress_app.emit(PROGRESS_EVENT, json!({"job": progress_job, "stage": "read", "message": line}));
        };
        let stop = flag.clone();
        let result = read(&l, &input, &store, &crate::templates::templates_dir(), &tools(), &mut log, &move || stop.load(Ordering::Relaxed));
        let payload = match result {
            Ok(sources) if sources.is_empty() => json!({"job": id, "ok": false, "error": "Nothing was found to make a video from.", "cancelled": false}),
            Ok(sources) => {
                let view = read_view(&id, &l, &sources);
                app.state::<RecipeState>().reads.lock().unwrap_or_else(|e| e.into_inner()).insert(id.clone(), Arc::new(ReadSources { loaded: l, sources }));
                json!({"job": id, "ok": true, "read": view, "cancelled": false})
            }
            Err(e) => json!({"job": id, "ok": false, "error": e, "cancelled": e == product_fetch::CANCELLED}),
        };
        end_job(&app, &id);
        let _ = app.emit(READ_EVENT, payload);
    });
    Ok(Started { job })
}

// ---- 3. The cost ----

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MakeArgs {
    /// The read (from `recipe-read`).
    pub read: String,
    /// Which items (default: all).
    #[serde(default)]
    pub items: Option<Vec<usize>>,
    /// The standard language (default: the read's).
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub also: Vec<String>,
    #[serde(default)]
    pub model: Option<String>,
    /// Show Claude the pictures (default: the recipe's choice).
    #[serde(default)]
    pub pictures: Option<bool>,
    #[serde(default)]
    pub confirmed: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CostView {
    pub usd: f64,
    pub calls: usize,
    pub input_tokens: u64,
    pub output_tokens: u64,
}

impl From<Cost> for CostView {
    fn from(c: Cost) -> Self {
        Self { usd: c.usd, calls: c.calls, input_tokens: c.input_tokens, output_tokens: c.output_tokens }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EstimateView {
    pub videos: usize,
    pub standard: CostView,
    pub translations: CostView,
    pub total: CostView,
    pub model: String,
}

/// The template, each chosen item's plan (with its index), and the other languages.
pub type Plans = (Template, Vec<(usize, RecipePlan)>, Vec<Language>);

/// Progress: stage, item, language, message.
pub type Emit<'a> = &'a mut dyn FnMut(&str, usize, Option<Language>, &str);

/// The plans for the chosen items, and the other languages.
pub fn plans(read: &ReadSources, templates: &Path, a: &MakeArgs, work_dir: &Path) -> Result<Plans, String> {
    if let Some(m) = &a.model {
        if !MODELS.contains(&m.as_str()) {
            return Err(format!("Unknown model {m} (one of {}).", MODELS.join(", ")));
        }
    }
    let standard = a.language.as_deref().map(language).transpose()?;
    let t = read.loaded.template(templates)?;
    let mut out = Vec::new();
    for (k, s) in read.sources.iter().enumerate() {
        if a.items.as_ref().is_some_and(|i| !i.contains(&k)) {
            continue;
        }
        out.push((k, RecipePlan::new(&read.loaded, t.clone(), s.clone(), standard, a.model.as_deref(), a.pictures, &work_dir.join(format!("{k}")))?));
    }
    if out.is_empty() {
        return Err("Choose at least one item.".into());
    }
    let mut others: Vec<Language> = Vec::new();
    for c in &a.also {
        let l = language(c)?;
        if !others.contains(&l) {
            others.push(l);
        }
    }
    Ok((t, out, others))
}

pub fn estimate(read: &ReadSources, templates: &Path, a: &MakeArgs, work_dir: &Path) -> Result<EstimateView, String> {
    let (_, plans, others) = plans(read, templates, a, work_dir)?;
    let model = plans[0].1.model.clone();
    let (mut first, mut translations) = (Cost::default(), Cost::default());
    for (_, p) in &plans {
        first.add(&p.cost()?);
        for &l in &others {
            translations.add(&recipe_run::translation_cost(&read.loaded, p, l, &model)?);
        }
    }
    let mut total = first;
    total.add(&translations);
    Ok(EstimateView { videos: plans.len(), standard: first.into(), translations: translations.into(), total: total.into(), model })
}

fn get_read(app: &AppHandle, id: &str) -> Result<Arc<ReadSources>, String> {
    app.state::<RecipeState>().reads.lock().unwrap_or_else(|e| e.into_inner()).get(id).cloned().ok_or_else(|| "Read the source again: this read is no longer here.".to_string())
}

#[tauri::command]
pub async fn recipe_estimate(app: AppHandle, args: MakeArgs) -> Result<EstimateView, String> {
    let read = get_read(&app, &args.read)?;
    let cache = app.path().app_cache_dir().map_err(|e| format!("No cache folder: {e}"))?;
    tauri::async_runtime::spawn_blocking(move || estimate(&read, &crate::templates::templates_dir(), &args, &cache.join("recipe-estimate"))).await.map_err(|e| format!("The task stopped: {e}"))?
}

// ---- 4. The videos ----

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MadeProject {
    pub dir: String,
    pub name: String,
    pub language: String,
    pub item: usize,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Finished {
    pub ok: bool,
    pub projects: Vec<MadeProject>,
    pub problems: Vec<String>,
    pub cost_usd: f64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub error: Option<String>,
    pub error_kind: Option<String>,
    pub cancelled: bool,
}

/// What a run needs besides the arguments. Tests pass a stand-in helper.
pub struct Env {
    /// `None`: no Claude (a recipe that does not ask it).
    pub helper: Option<LlmHelper>,
    pub ffmpeg: PathBuf,
    pub work_dir: PathBuf,
    pub key_present: bool,
    pub engine: Option<String>,
    pub secret: Option<String>,
}

/// `row` with `secret` removed from its texts.
fn scrubbed(row: &Row, secret: Option<&str>) -> Row {
    let mut out = row.clone();
    if secret.is_some_and(|s| !s.trim().is_empty()) {
        for v in out.values.values_mut() {
            if let Value::String(text) = v {
                *text = scrub(text, secret.map(str::trim));
            }
        }
    }
    out
}

/// Makes `row` a project in the root, named `name` (the template filled as `vimmer template
/// batch` fills it; the pictures copied in). `files`: the folder relative picture paths are in.
pub fn row_project(studio: &Studio, t: &Template, row: &Row, files: &Path, name: &str, engine: Option<&str>) -> Result<ProjectSummary, String> {
    let table_row = template_batch::Row { line: 1, cells: row.values.clone() };
    let mut p = template_batch::prepare(t, &table_row, files)?;
    let root = studio.root();
    std::fs::create_dir_all(&root).map_err(|e| format!("Could not create {}: {e}", root.display()))?;
    let dir = crate::studio::unique_dir(&root, &crate::studio::sanitize_name(name));
    p.name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("Video").to_string();
    let (timeline, _) = template_batch::make(t, &p, &root)?;
    if engine.is_some() {
        let raw = std::fs::read_to_string(&timeline).map_err(|e| e.to_string())?;
        let mut v: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        crate::prefs::stamp_engine(&mut v, engine);
        crate::studio::write_atomic(&timeline, (serde_json::to_string_pretty(&v).expect("serializes") + "\n").as_bytes())?;
    }
    Ok(studio.open_folder(&dir.to_string_lossy())?.project)
}

fn add_usage(f: &mut Finished, u: &Usage) {
    f.input_tokens += u.input_tokens + u.cache_creation_input_tokens + u.cache_read_input_tokens;
    f.output_tokens += u.output_tokens;
    f.cost_usd += u.cost_usd;
}

/// Each chosen item's video, then its translations; each made a project as soon as it is made.
/// An item or a translation that fails is reported and the others go on; a stop ends the job.
pub fn run_make(env: &Env, studio: &Studio, read: &ReadSources, templates: &Path, a: &MakeArgs, limits: &Limits, emit: Emit) -> Finished {
    let mut f = Finished::default();
    let stopped = |f: &mut Finished, e: Option<&GenerateFailure>| {
        f.cancelled = true;
        f.error = Some(e.map_or_else(|| "Stopped.".to_string(), |e| e.message.clone()));
        f.error_kind = Some("cancelled".into());
    };
    let (t, mut plans, others) = match plans(read, templates, a, &env.work_dir) {
        Ok(x) => x,
        Err(e) => {
            f.error = Some(e);
            return f;
        }
    };
    let model = plans[0].1.model.clone();
    let several = plans.len() > 1;
    for (k, plan) in plans.iter_mut() {
        if (limits.cancelled)() {
            stopped(&mut f, None);
            return f;
        }
        let k = *k;
        let label = |l: Language| if several { format!("{} ({})", plan_name(&read.sources[k], &read.loaded), language_label(l)) } else { language_label(l).to_string() };
        let standard = plan.language;
        let display = plan_name(&read.sources[k], &read.loaded);
        emit("write", k, Some(standard), &format!("{}: {}", display, if plan.asks_claude() { "writing" } else { "filling" }));
        let made = match plan.run(env.helper.as_ref(), &env.ffmpeg, &env.work_dir.join(format!("{k}")), limits, env.key_present, &mut |line| emit("write", k, Some(standard), line)) {
            Ok((made, usage)) => {
                add_usage(&mut f, &usage);
                made
            }
            Err(e) => {
                add_usage(&mut f, &e.usage);
                if e.kind == FailureKind::Cancelled {
                    stopped(&mut f, Some(&e));
                    return f;
                }
                if !several {
                    f.error = Some(e.message.clone());
                    f.error_kind = Some(failure_kind_name(&e.kind));
                    return f;
                }
                f.problems.push(format!("{display}: not made: {}", e.message));
                continue;
            }
        };
        let row = scrubbed(&recipe_run::row(&made), env.secret.as_deref());
        f.problems.extend(row.problems.iter().map(|p| format!("{}: {p}", label(standard))));
        let files = read.sources[k].dir.clone();
        emit("project", k, Some(standard), "Creating the project");
        match row_project(studio, &t, &row, &files, &format!("{display} ({})", language_label(standard)), env.engine.as_deref()) {
            Ok(p) => f.projects.push(MadeProject { dir: p.dir, name: p.name, language: code(standard).into(), item: k }),
            Err(e) => {
                f.problems.push(format!("{}: could not be made a project: {e}", label(standard)));
                continue;
            }
        }
        for &l in others.iter().filter(|&&l| l != standard) {
            if (limits.cancelled)() {
                stopped(&mut f, None);
                return f;
            }
            let Some(helper) = env.helper.as_ref() else {
                f.problems.push(format!("{}: not translated: the AI is not set up", label(l)));
                continue;
            };
            emit("translate", k, Some(l), &format!("{display}: translating into {}", language_label(l)));
            let mut tp = match recipe_run::translate(&read.loaded, &t, &row.values, l, &model) {
                Ok(p) => p,
                Err(e) => {
                    f.problems.push(format!("{}: {e}", label(l)));
                    continue;
                }
            };
            match tp.run(helper, &env.work_dir.join(format!("{k}-{}", code(l))), limits, env.key_present, &mut |line| emit("translate", k, Some(l), line)) {
                Ok((r, usage)) => {
                    add_usage(&mut f, &usage);
                    let r = scrubbed(&r, env.secret.as_deref());
                    f.problems.extend(r.problems.iter().map(|p| format!("{}: {p}", label(l))));
                    emit("project", k, Some(l), "Creating the project");
                    match row_project(studio, &t, &r, &files, &format!("{display} ({})", language_label(l)), env.engine.as_deref()) {
                        Ok(p) => f.projects.push(MadeProject { dir: p.dir, name: p.name, language: code(l).into(), item: k }),
                        Err(e) => f.problems.push(format!("{}: could not be made a project: {e}", label(l))),
                    }
                }
                Err(e) => {
                    add_usage(&mut f, &e.usage);
                    if e.kind == FailureKind::Cancelled {
                        stopped(&mut f, Some(&e));
                        return f;
                    }
                    f.problems.push(format!("{}: not translated: {}", label(l), e.message));
                }
            }
        }
    }
    f.ok = !f.projects.is_empty();
    if !f.ok && f.error.is_none() {
        f.error = Some(if f.problems.is_empty() { "No video was made.".to_string() } else { format!("No video was made: {}", f.problems.join("; ")) });
    }
    f
}

/// A source's display name: the recipe's `video.name`, else the product's, else the recipe's.
fn plan_name(s: &Source, l: &Loaded) -> String {
    if let Some(n) = l.recipe.video.name.as_ref().and_then(|n| vimmer_storyboard::recipe_fill::Expr::parse(n).ok()).and_then(|e| e.eval(&s.fields, None)) {
        let text = n.as_str().map_or_else(|| n.to_string(), str::to_string);
        if !text.trim().is_empty() {
            return text.trim().to_string();
        }
    }
    vimmer_storyboard::recipe_fill::video_name(&l.recipe, s)
}

/// Makes the videos (after the user confirmed the estimate). Progress: `recipe-progress`
/// events (`stage`: `write`, `translate`, `project`; `item`; `language`; `message`); the result:
/// one `recipe-finished` event ([`Finished`] with `job`).
#[tauri::command]
pub fn recipe_make_start(app: AppHandle, state: State<'_, RecipeState>, args: MakeArgs) -> Result<Started, String> {
    if !args.confirmed {
        return Err("The cost must be confirmed first.".into());
    }
    let read = get_read(&app, &args.read)?;
    let studio = crate::studio::studio(&app)?;
    let cache = app.path().app_cache_dir().map_err(|e| format!("No cache folder: {e}"))?;
    let (job, flag) = start_job(&state)?;
    let id = job.clone();
    std::thread::spawn(move || {
        let progress_app = app.clone();
        let progress_job = id.clone();
        let mut emit = |stage: &str, item: usize, l: Option<Language>, message: &str| {
            let _ = progress_app.emit(PROGRESS_EVENT, json!({"job": progress_job, "stage": stage, "item": item, "language": l.map(code), "message": message}));
        };
        let wants_claude = read.loaded.recipe.fill.claude.is_some() || !args.also.is_empty();
        let key = helper_key();
        let helper = if wants_claude { Some(crate::prefs::llm_helper()) } else { None };
        let finished = match (wants_claude, &key, helper) {
            (true, None, _) => Finished { error: Some(no_key_message()), error_kind: Some("no_api_key".into()), ..Finished::default() },
            (true, _, Some(Err(e))) => Finished { error: Some(e), error_kind: Some("helper_missing".into()), ..Finished::default() },
            (_, key, helper) => {
                let helper = helper.and_then(Result::ok).map(|mut h| {
                    if let Some(k) = key {
                        crate::api_key::prepare_helper(k, &mut h);
                    }
                    h
                });
                let env = Env {
                    helper,
                    ffmpeg: crate::prefs::ffmpeg(),
                    work_dir: cache.join(format!("{id}-{}", crate::render::unix_millis())),
                    key_present: key.is_some(),
                    engine: crate::prefs::new_project_engine(),
                    secret: key.as_ref().and_then(|k| k.secret()).map(str::to_string),
                };
                let stop = flag.clone();
                let limits = Limits { timeout: None, cancelled: Arc::new(move || stop.load(Ordering::Relaxed)) };
                let mut f = run_make(&env, &studio, &read, &crate::templates::templates_dir(), &args, &limits, &mut emit);
                let _ = std::fs::remove_dir_all(&env.work_dir);
                let secret = env.secret.as_deref();
                if let Some(e) = &f.error {
                    let e = scrub(e, secret);
                    f.error = Some(if f.error_kind.as_deref() == Some("auth") { crate::api_key::with_key_note(&e, &crate::api_key::endpoint_report()) } else { e });
                }
                f.problems = f.problems.iter().map(|p| scrub(p, secret)).collect();
                f
            }
        };
        crate::studio::allow_root(&app);
        end_job(&app, &id);
        let mut payload = serde_json::to_value(&finished).expect("serializes");
        payload["job"] = json!(id);
        let _ = app.emit(FINISHED_EVENT, payload);
    });
    Ok(Started { job })
}

/// Stops the running read or make. True when one was running.
#[tauri::command]
pub fn recipe_cancel(state: State<'_, RecipeState>) -> bool {
    let jobs = state.jobs.lock().unwrap_or_else(|e| e.into_inner());
    for flag in jobs.values() {
        flag.store(true, Ordering::Relaxed);
    }
    !jobs.is_empty()
}

#[cfg(test)]
#[path = "recipes_tests.rs"]
mod tests;
