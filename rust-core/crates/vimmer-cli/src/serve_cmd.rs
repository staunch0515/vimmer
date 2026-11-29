//! `vimmer serve`: Vimmer as a local service other systems call over HTTP (a school's student
//! system, a shop's back office, an automation tool). They send a recipe and its source (a web
//! address, a file on this machine, or table rows in the request); Vimmer makes the videos in a
//! queue and hands them back. The interface: docs/本地服务-接口说明.md.
//!
//! - Every request but `GET /v1/health` carries the token (`Authorization: Bearer <token>`).
//!   Listens on 127.0.0.1 unless `--host` says otherwise.
//! - One job at a time; jobs are kept in `<dir>/jobs/<id>/` (`job.json`, the sources, the videos)
//!   and listed again after a restart (a job that was running is marked failed).
//! - Money: a job that needs Claude runs only with `max_usd` at or above its estimate (made after
//!   the source is read, before anything is sent); `estimate_only` stops there.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use clap::Parser;
use serde_json::{json, Map, Value};
use vimmer_media::Limits;
use vimmer_storyboard::generate::{api_key_present, FailureKind, LlmHelper};
use vimmer_storyboard::product_fetch::{self, Tools};
use vimmer_storyboard::product_pipeline::Cost;
use vimmer_storyboard::recipe::{self, InputKind, Loaded};
use vimmer_storyboard::recipe_read::{self, Source, UrlUse};
use vimmer_storyboard::recipe_run::{self, RecipePlan};
use vimmer_storyboard::template_batch;
use vimmer_storyboard::Language;

#[derive(Debug, Parser)]
#[command(name = "vimmer serve")]
struct ServeCli {
    /// The address to listen on (0.0.0.0: every network of this machine).
    #[arg(long, default_value = "127.0.0.1")]
    host: String,
    #[arg(long, default_value_t = 8770)]
    port: u16,
    /// The folder for the jobs and the token (default: vimmer-service/ here).
    #[arg(long, default_value = "vimmer-service")]
    dir: PathBuf,
    /// The token callers send (default: VIMMER_SERVE_TOKEN, else one made once and kept in
    /// <dir>/token).
    #[arg(long)]
    token: Option<String>,
    #[arg(long)]
    templates: Option<PathBuf>,
    #[arg(long)]
    recipes: Option<PathBuf>,
    /// Python interpreter with the anthropic SDK.
    #[arg(long)]
    llm_python: Option<PathBuf>,
    /// Arguments for every render, after `--` (for example `-- --tts say`).
    #[arg(last = true)]
    render_args: Vec<String>,
}

pub fn main(args: Vec<std::ffi::OsString>) -> ExitCode {
    let mut rest = args;
    rest.remove(1);
    rest[0] = "vimmer serve".into();
    let cli = ServeCli::parse_from(rest);
    match serve(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// What the service is given once.
#[derive(Clone)]
pub struct Config {
    pub dir: PathBuf,
    pub token: String,
    pub templates: PathBuf,
    pub recipes: PathBuf,
    pub llm_python: Option<PathBuf>,
    pub render_args: Vec<String>,
    /// The program that renders a timeline (`vimmer <timeline> -o <mp4>`).
    pub renderer: PathBuf,
    pub tools: Tools,
}

/// A job as callers see it (`job.json`).
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct Job {
    pub id: String,
    /// `queued`, `reading`, `writing`, `rendering`, `done`, `failed`, `cancelled`.
    pub status: String,
    pub created_ms: u128,
    pub updated_ms: u128,
    pub request: Value,
    /// The last lines of progress.
    pub log: Vec<String>,
    pub estimate: Option<Value>,
    pub cost_usd: f64,
    pub videos: Vec<Video>,
    pub problems: Vec<String>,
    pub error: Option<String>,
    pub error_kind: Option<String>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct Video {
    pub name: String,
    pub language: String,
    pub item: usize,
    /// Relative to the job's folder; served at `/v1/jobs/<id>/files/<file>`.
    pub timeline: String,
    pub video: Option<String>,
}

const FINISHED: [&str; 3] = ["done", "failed", "cancelled"];
const MAX_LOG: usize = 60;
const MAX_BODY: usize = 20 * 1024 * 1024;

#[derive(Default)]
pub struct State {
    pub jobs: BTreeMap<String, Job>,
    queue: VecDeque<String>,
    cancel: HashMap<String, Arc<AtomicBool>>,
}

pub struct Service {
    pub config: Config,
    pub state: Mutex<State>,
    wake: Condvar,
}

fn now_ms() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis())
}

fn new_token() -> String {
    let mut b = [0u8; 24];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        let _ = f.read_exact(&mut b);
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

impl Service {
    pub fn new(config: Config) -> Arc<Self> {
        let mut state = State::default();
        // Jobs kept from before; one that was running did not finish.
        if let Ok(entries) = std::fs::read_dir(config.dir.join("jobs")) {
            for e in entries.flatten() {
                let Ok(text) = std::fs::read_to_string(e.path().join("job.json")) else { continue };
                let Ok(mut job) = serde_json::from_str::<Job>(&text) else { continue };
                if !FINISHED.contains(&job.status.as_str()) {
                    job.status = "failed".into();
                    job.error = Some("The service stopped while this job ran.".into());
                    let _ = std::fs::write(e.path().join("job.json"), serde_json::to_string_pretty(&job).unwrap_or_default());
                }
                state.jobs.insert(job.id.clone(), job);
            }
        }
        Arc::new(Self { config, state: Mutex::new(state), wake: Condvar::new() })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn job_dir(&self, id: &str) -> PathBuf {
        self.config.dir.join("jobs").join(id)
    }

    /// Changes a job and writes its `job.json`.
    fn update(&self, id: &str, f: impl FnOnce(&mut Job)) {
        let mut s = self.lock();
        if let Some(job) = s.jobs.get_mut(id) {
            f(job);
            job.updated_ms = now_ms();
            if job.log.len() > MAX_LOG {
                let cut = job.log.len() - MAX_LOG;
                job.log.drain(..cut);
            }
            let _ = std::fs::create_dir_all(self.job_dir(id));
            let _ = std::fs::write(self.job_dir(id).join("job.json"), serde_json::to_string_pretty(job).unwrap_or_default());
        }
    }

    fn log(&self, id: &str, line: &str) {
        let line = line.to_string();
        self.update(id, |j| j.log.push(line));
    }

    /// Checks a request and queues it; the job.
    pub fn submit(&self, request: Value) -> Result<Job, String> {
        check_request(&request, &self.config)?;
        let id = format!("j{}-{}", now_ms(), &new_token()[..6]);
        let job = Job { id: id.clone(), status: "queued".into(), created_ms: now_ms(), updated_ms: now_ms(), request, ..Job::default() };
        {
            let mut s = self.lock();
            s.jobs.insert(id.clone(), job.clone());
            s.queue.push_back(id.clone());
            s.cancel.insert(id.clone(), Arc::new(AtomicBool::new(false)));
        }
        self.update(&id, |_| {});
        self.wake.notify_all();
        Ok(job)
    }

    /// Stops a job (a queued one at once, a running one at its next step).
    pub fn cancel(&self, id: &str) -> Result<Job, String> {
        let mut s = self.lock();
        let job = s.jobs.get(id).cloned().ok_or("no such job")?;
        if FINISHED.contains(&job.status.as_str()) {
            return Ok(job);
        }
        if let Some(flag) = s.cancel.get(id) {
            flag.store(true, Ordering::Relaxed);
        }
        if job.status == "queued" {
            s.queue.retain(|q| q != id);
            drop(s);
            self.update(id, |j| {
                j.status = "cancelled".into();
                j.error = Some("Cancelled before it started.".into());
            });
        }
        Ok(self.lock().jobs.get(id).cloned().unwrap_or(job))
    }

    /// The worker: one job at a time, forever.
    pub fn work(self: &Arc<Self>) {
        loop {
            let (id, flag) = {
                let mut s = self.lock();
                while s.queue.is_empty() {
                    s = self.wake.wait(s).unwrap_or_else(|e| e.into_inner());
                }
                let id = s.queue.pop_front().expect("not empty");
                let flag = s.cancel.get(&id).cloned().unwrap_or_default();
                (id, flag)
            };
            self.run_job(&id, &flag);
            self.lock().cancel.remove(&id);
            let job = self.lock().jobs.get(&id).cloned();
            if let Some(url) = job.as_ref().and_then(|j| j.request["callback_url"].as_str().map(str::to_string)) {
                callback(&url, job.as_ref().expect("job"), &self.job_dir(&id));
            }
        }
    }

    fn run_job(&self, id: &str, flag: &Arc<AtomicBool>) {
        let request = self.lock().jobs.get(id).map(|j| j.request.clone()).unwrap_or(Value::Null);
        let result = self.make(id, &request, flag);
        let cancelled = flag.load(Ordering::Relaxed);
        self.update(id, |j| match result {
            Ok(()) if cancelled => {
                j.status = "cancelled".into();
                j.error = Some("Cancelled.".into());
            }
            Ok(()) => j.status = "done".into(),
            Err((kind, e)) => {
                j.status = if cancelled || kind == "cancelled" { "cancelled".into() } else { "failed".into() };
                j.error = Some(e);
                j.error_kind = Some(kind);
            }
        });
    }

    /// The job's work: read, estimate, write, translate, render.
    fn make(&self, id: &str, request: &Value, flag: &Arc<AtomicBool>) -> Result<(), (String, String)> {
        let input = |e: String| ("input".to_string(), e);
        let c = &self.config;
        let dir = self.job_dir(id);
        let l = find_recipe(request["recipe"].as_str().unwrap_or(""), &c.recipes).map_err(input)?;
        let t = l.template(&c.templates).map_err(input)?;
        let stopped = || flag.load(Ordering::Relaxed);
        let stop_err = || ("cancelled".to_string(), "Cancelled.".to_string());
        // 1. Read.
        self.update(id, |j| j.status = "reading".into());
        let mut log = |line: &str| self.log(id, line);
        let sources = read_sources(&l, request, &dir, &c.tools, &mut log, &|| flag.load(Ordering::Relaxed)).map_err(|e| if stopped() { stop_err() } else { input(e) })?;
        let several = sources.len() > 1;
        let mut usable = Vec::new();
        for s in sources {
            match recipe_read::unusable(&s, &t) {
                None => usable.push(s),
                Some(why) if !several => return Err(input(why)),
                Some(why) => self.update(id, |j| j.problems.push(format!("{}: left out: {why}", s.url.clone().unwrap_or_else(|| format!("row {}", s.line.unwrap_or(0)))))),
            }
        }
        let items: Option<Vec<usize>> = request["items"].as_array().map(|a| a.iter().filter_map(Value::as_u64).map(|n| n as usize).collect());
        let standard = request["language"].as_str().map(|c| recipe_run::language(c).ok_or(format!("language `{c}`: zh, ja or en"))).transpose().map_err(input)?;
        let others: Vec<Language> = request["also"].as_array().into_iter().flatten().filter_map(Value::as_str).filter_map(recipe_run::language).collect();
        let model = request["model"].as_str();
        let pictures = request["pictures"].as_bool();
        let work = dir.join("work");
        let mut plans = Vec::new();
        for (k, s) in usable.into_iter().enumerate() {
            if items.as_ref().is_some_and(|i| !i.contains(&k)) {
                continue;
            }
            plans.push((k, RecipePlan::new(&l, t.clone(), s, standard, model, pictures, &work.join(format!("{k}"))).map_err(input)?));
        }
        if plans.is_empty() {
            return Err(input("Nothing to make.".into()));
        }
        // 2. The cost, and whether it may be spent.
        let model_used = plans[0].1.model.clone();
        let (mut first, mut tr) = (Cost::default(), Cost::default());
        for (_, p) in &plans {
            first.add(&p.cost().map_err(input)?);
            for &lang in &others {
                tr.add(&recipe_run::translation_cost(&l, p, lang, &model_used).map_err(input)?);
            }
        }
        let total_usd = first.usd + tr.usd;
        let estimate = json!({"videos": plans.len() * (1 + others.len()), "usd": total_usd, "calls": first.calls + tr.calls, "standard_usd": first.usd, "translations_usd": tr.usd, "model": model_used,
            "items": plans.iter().map(|(k, p)| json!({"item": k, "name": p.name, "language": recipe_run_code(p.language)})).collect::<Vec<_>>()});
        self.update(id, |j| j.estimate = Some(estimate));
        if request["estimate_only"].as_bool() == Some(true) {
            return Ok(());
        }
        let needs_claude = first.calls + tr.calls > 0;
        if needs_claude {
            match request["max_usd"].as_f64() {
                None => return Err(("budget".into(), format!("This job needs Claude (about ${total_usd:.3}); send max_usd to allow it."))),
                Some(max) if total_usd > max => return Err(("budget".into(), format!("This job would cost about ${total_usd:.3}, over max_usd ${max:.3}. Nothing was sent."))),
                _ => {}
            }
        }
        let helper = if needs_claude { Some(LlmHelper::locate(c.llm_python.as_deref()).map_err(|e| ("helper_missing".to_string(), e.to_string()))?) } else { None };
        let key = api_key_present();
        let limits = Limits { timeout: None, cancelled: Arc::new({
            let f = flag.clone();
            move || f.load(Ordering::Relaxed)
        }) };
        let render = request["render"].as_bool() != Some(false);
        // 3. Each item: its video, then its translations.
        for (k, plan) in plans.iter_mut() {
            if stopped() {
                return Err(stop_err());
            }
            let k = *k;
            self.update(id, |j| j.status = "writing".into());
            let made = match plan.run(helper.as_ref(), Path::new("ffmpeg"), &work.join(format!("{k}")), &limits, key, &mut |line| self.log(id, line)) {
                Ok((made, usage)) => {
                    self.update(id, |j| j.cost_usd += usage.cost_usd);
                    made
                }
                Err(e) => {
                    self.update(id, |j| j.cost_usd += e.usage.cost_usd);
                    if e.kind == FailureKind::Cancelled {
                        return Err(stop_err());
                    }
                    if !several {
                        return Err((vimmer_storyboard::edit_claude::failure_kind_name(&e.kind), e.message));
                    }
                    self.update(id, |j| j.problems.push(format!("{}: not made: {}", plan.name, e.message)));
                    continue;
                }
            };
            let files = plan.source.dir.clone();
            self.update(id, |j| j.problems.extend(made.problems.iter().map(|p| format!("{}: {p}", plan.name))));
            self.video(id, &t, &made.values, &files, &plan.name, recipe_run_code(plan.language), k, render, flag)?;
            for &lang in others.iter().filter(|&&x| x != plan.language) {
                if stopped() {
                    return Err(stop_err());
                }
                let Some(h) = helper.as_ref() else { continue };
                self.update(id, |j| j.status = "writing".into());
                let mut tp = recipe_run::translate(&l, &t, &made.values, lang, &model_used).map_err(input)?;
                match tp.run(h, &work.join(format!("{k}-{}", recipe_run_code(lang))), &limits, key, &mut |line| self.log(id, line)) {
                    Ok((r, usage)) => {
                        self.update(id, |j| {
                            j.cost_usd += usage.cost_usd;
                            j.problems.extend(r.problems.iter().map(|p| format!("{}: {p}", tp.name)));
                        });
                        self.video(id, &t, &r.values, &files, &tp.name, recipe_run_code(lang), k, render, flag)?;
                    }
                    Err(e) if e.kind == FailureKind::Cancelled => return Err(stop_err()),
                    Err(e) => self.update(id, |j| {
                        j.cost_usd += e.usage.cost_usd;
                        j.problems.push(format!("{}: not translated: {}", tp.name, e.message));
                    }),
                }
            }
        }
        let _ = std::fs::remove_dir_all(&work);
        if self.lock().jobs.get(id).is_some_and(|j| j.videos.is_empty()) {
            let problems = self.lock().jobs.get(id).map(|j| j.problems.join("; ")).unwrap_or_default();
            return Err(("failed".into(), format!("No video was made: {problems}")));
        }
        Ok(())
    }

    /// One video: the row into `videos/<name>/timeline.json`, then (with `render`) the MP4.
    #[allow(clippy::too_many_arguments)]
    fn video(&self, id: &str, t: &vimmer_storyboard::template::Template, values: &Map<String, Value>, files: &Path, name: &str, language: &str, item: usize, render: bool, flag: &Arc<AtomicBool>) -> Result<(), (String, String)> {
        let videos = self.job_dir(id).join("videos");
        let row = template_batch::Row { line: item + 1, cells: values.clone() };
        let mut p = template_batch::prepare(t, &row, files).map_err(|e| ("failed".to_string(), format!("{name}: {e}")))?;
        p.name = template_batch::file_name(name);
        let (timeline, _) = template_batch::make(t, &p, &videos).map_err(|e| ("failed".to_string(), format!("{name}: {e}")))?;
        let rel = |path: &Path| path.strip_prefix(self.job_dir(id)).map(|r| r.display().to_string()).unwrap_or_default();
        let mut v = Video { name: name.into(), language: language.into(), item, timeline: rel(&timeline), video: None };
        if render {
            self.update(id, |j| {
                j.status = "rendering".into();
                j.log.push(format!("Rendering {name}"));
            });
            let mp4 = videos.join(format!("{}.mp4", p.name));
            let mut child = Command::new(&self.config.renderer)
                .arg(&timeline)
                .arg("-o")
                .arg(&mp4)
                .args(&self.config.render_args)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map_err(|e| ("failed".to_string(), format!("cannot start the render: {e}")))?;
            let status = loop {
                if flag.load(Ordering::Relaxed) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(("cancelled".into(), "Cancelled.".into()));
                }
                match child.try_wait() {
                    Ok(Some(s)) => break s,
                    Ok(None) => std::thread::sleep(std::time::Duration::from_millis(300)),
                    Err(e) => return Err(("failed".into(), e.to_string())),
                }
            };
            if status.success() && mp4.is_file() {
                v.video = Some(rel(&mp4));
            } else {
                self.update(id, |j| j.problems.push(format!("{name}: the render failed")));
            }
        }
        self.update(id, |j| j.videos.push(v));
        Ok(())
    }
}

fn recipe_run_code(l: Language) -> &'static str {
    vimmer_storyboard::template_translate::language_code(l)
}

fn find_recipe(name: &str, recipes: &Path) -> Result<Loaded, String> {
    if name.is_empty() || name.contains(['/', '\\']) || name.starts_with('.') {
        return Err(format!("`{name}` is not a recipe id"));
    }
    let dir = recipes.join(name);
    if !dir.join(recipe::RECIPE_FILE).is_file() {
        return Err(format!("no recipe `{name}`"));
    }
    recipe::load(&dir)
}

/// What is wrong with a job request, before it is queued.
pub fn check_request(r: &Value, c: &Config) -> Result<(), String> {
    let o = r.as_object().ok_or("send a JSON object")?;
    let known = ["recipe", "url", "file", "rows", "items", "language", "also", "model", "pictures", "max_usd", "render", "estimate_only", "callback_url"];
    if let Some(k) = o.keys().find(|k| !known.contains(&k.as_str())) {
        return Err(format!("unknown field `{k}` (known: {})", known.join(", ")));
    }
    let l = find_recipe(r["recipe"].as_str().ok_or("give `recipe` (an id from GET /v1/recipes)")?, &c.recipes)?;
    let bad = recipe::check(&l, &c.templates);
    if !bad.is_empty() {
        return Err(format!("recipe `{}` has problems: {}", l.recipe.id, bad.join("; ")));
    }
    let given: Vec<&str> = ["url", "file", "rows"].into_iter().filter(|k| o.contains_key(*k)).collect();
    if given.len() != 1 {
        return Err("give exactly one of `url`, `file`, `rows`".into());
    }
    match (l.recipe.input.kind, given[0]) {
        (InputKind::Url, "url") => {
            recipe_read::url_use(&l.recipe, r["url"].as_str().ok_or("`url` must be text")?)?;
        }
        (InputKind::Url, _) => return Err(format!("recipe `{}` takes a `url`", l.recipe.id)),
        (_, "url") => return Err(format!("recipe `{}` takes a `file` or `rows`", l.recipe.id)),
        (_, "file") => {
            let f = r["file"].as_str().ok_or("`file` must be a path")?;
            if !Path::new(f).is_absolute() || !Path::new(f).is_file() {
                return Err(format!("`file`: {f} is not a file on this machine (give its full path)"));
            }
        }
        (_, _) => {
            if !r["rows"].as_array().is_some_and(|a| !a.is_empty()) {
                return Err("`rows` must be a list of rows".into());
            }
        }
    }
    for code in r["also"].as_array().into_iter().flatten().chain(r.get("language")) {
        if code.as_str().and_then(recipe_run::language).is_none() {
            return Err(format!("language {code}: zh, ja or en"));
        }
    }
    if let Some(m) = r["model"].as_str() {
        if !vimmer_storyboard::template_ai::MODELS.contains(&m) {
            return Err(format!("model {m}: one of {}", vimmer_storyboard::template_ai::MODELS.join(", ")));
        }
    }
    if let Some(u) = r["callback_url"].as_str() {
        if !u.starts_with("http://") && !u.starts_with("https://") {
            return Err("`callback_url` must be an http(s) address".into());
        }
    }
    if r.get("max_usd").is_some_and(|v| v.as_f64().is_none_or(|x| x < 0.0)) {
        return Err("`max_usd` must be a number of dollars".into());
    }
    Ok(())
}

/// The job's sources: a page (a list page: each item), a file, or rows (photo columns given as
/// web addresses are fetched into the job's folder first).
fn read_sources(l: &Loaded, r: &Value, dir: &Path, tools: &Tools, log: &mut dyn FnMut(&str), cancelled: &dyn Fn() -> bool) -> Result<Vec<Source>, String> {
    if let Some(url) = r["url"].as_str() {
        let urls = match recipe_read::url_use(&l.recipe, url)? {
            UrlUse::Item => vec![url.trim().to_string()],
            UrlUse::List => {
                let via = recipe_read::import_options(&l.recipe).via;
                let html = product_fetch::fetch_page(url.trim(), via, l.recipe.read.fetch.wait_css.as_deref(), tools, log, cancelled)?;
                let links = recipe_read::list_links(&l.recipe, url.trim(), &html);
                if links.is_empty() {
                    return Err("The list page has no items this recipe knows.".into());
                }
                links
            }
        };
        let mut out = Vec::new();
        let n = urls.len();
        for u in urls {
            if cancelled() {
                return Err(product_fetch::CANCELLED.into());
            }
            match recipe_read::read_page(l, &u, &dir.join("sources").join(product_fetch::folder_name(&u)), tools, log, cancelled) {
                Ok(s) => out.push(s),
                Err(e) if n == 1 || e == product_fetch::CANCELLED => return Err(e),
                Err(e) => log(&format!("warning: {u}: {e}")),
            }
        }
        return Ok(out);
    }
    if let Some(f) = r["file"].as_str() {
        return recipe_read::read_data(l, Path::new(f));
    }
    let mut rows: Vec<Value> = r["rows"].as_array().cloned().unwrap_or_default();
    // Photo columns given as addresses: fetched first.
    let files = dir.join("files");
    let file_columns: Vec<String> = l
        .recipe
        .read
        .fields
        .iter()
        .filter(|f| f.kind == recipe::FieldType::File)
        .flat_map(|f| f.from.items().into_iter().filter_map(|rule| rule.column.as_ref()).flat_map(|c| c.items().into_iter().cloned()).chain(f.from.items().into_iter().filter_map(|rule| rule.json.clone())))
        .collect();
    let mut n = 0;
    for row in rows.iter_mut() {
        let Some(o) = row.as_object_mut() else { continue };
        for (k, v) in o.iter_mut() {
            let Some(u) = v.as_str().filter(|u| u.starts_with("http://") || u.starts_with("https://")) else { continue };
            if !file_columns.iter().any(|c| c.trim().eq_ignore_ascii_case(k.trim())) {
                continue;
            }
            std::fs::create_dir_all(&files).map_err(|e| e.to_string())?;
            n += 1;
            let ext = u.split(['?', '#']).next().and_then(|p| p.rsplit('.').next()).filter(|e| e.len() <= 4 && e.chars().all(|c| c.is_ascii_alphanumeric())).unwrap_or("jpg");
            let to = files.join(format!("{n}.{ext}"));
            log(&format!("Fetching {u}"));
            let ok = Command::new(&tools.curl).args(["-sSfL", "--max-time", "120", "--max-filesize", "100000000", "-o"]).arg(&to).arg(u).status().is_ok_and(|s| s.success());
            if !ok {
                return Err(format!("could not fetch {u} (column {k})"));
            }
            *v = Value::String(to.display().to_string());
        }
    }
    recipe_read::read_rows(l, &rows, dir)
}

/// Tells `url` the job is finished (POST, the job as JSON); a failure is noted in the job's folder.
fn callback(url: &str, job: &Job, dir: &Path) {
    let file = dir.join("callback.json");
    if std::fs::write(&file, serde_json::to_string(job).unwrap_or_default()).is_err() {
        return;
    }
    let ok = Command::new("curl")
        .args(["-sS", "--max-time", "30", "-X", "POST", "-H", "Content-Type: application/json", "--data-binary"])
        .arg(format!("@{}", file.display()))
        .arg(url)
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok {
        let _ = std::fs::write(dir.join("callback-failed.txt"), format!("POST {url} failed at {}\n", now_ms()));
    }
}

// ---- HTTP ----

pub struct Reply {
    pub status: u16,
    pub body: Value,
    /// A file to send instead of the body.
    pub file: Option<PathBuf>,
}

fn reply(status: u16, body: Value) -> Reply {
    Reply { status, body, file: None }
}

fn error(status: u16, message: impl Into<String>) -> Reply {
    reply(status, json!({"error": message.into()}))
}

/// Answers one request (`token`: what it carried, if anything).
pub fn route(svc: &Arc<Service>, method: &str, path: &str, token: Option<&str>, body: &[u8]) -> Reply {
    let path = path.split('?').next().unwrap_or(path).trim_end_matches('/');
    if method == "GET" && path == "/v1/health" {
        return reply(200, json!({"ok": true, "service": "vimmer", "version": env!("CARGO_PKG_VERSION")}));
    }
    if token != Some(svc.config.token.as_str()) {
        return error(401, "send the token: Authorization: Bearer <token>");
    }
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    match (method, parts.as_slice()) {
        ("GET", ["v1", "recipes"]) => {
            let mut out = Vec::new();
            if let Ok(entries) = std::fs::read_dir(&svc.config.recipes) {
                let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.join(recipe::RECIPE_FILE).is_file()).collect();
                dirs.sort();
                for d in dirs {
                    if let Ok(l) = recipe::load(&d) {
                        let r = &l.recipe;
                        let problems = recipe::check(&l, &svc.config.templates);
                        let mut fields = Vec::new();
                        for f in &r.read.fields {
                            let columns: Vec<String> = f.from.items().into_iter().filter_map(|x| x.column.as_ref()).flat_map(|c| c.items().into_iter().cloned()).collect();
                            fields.push(json!({"id": f.id, "label": f.label(), "type": f.kind, "required": f.required, "columns": columns}));
                        }
                        out.push(json!({"id": r.id, "name": r.name, "description": r.description, "input": r.input.kind, "url_patterns": r.input.url_patterns,
                            "claude": r.fill.claude.is_some(), "languages": {"standard": r.languages.standard, "offer": r.languages.offer}, "fields": fields, "problems": problems}));
                    }
                }
            }
            reply(200, json!({"recipes": out}))
        }
        ("POST", ["v1", "jobs"]) => {
            let Ok(request) = serde_json::from_slice::<Value>(body) else { return error(400, "the body must be JSON") };
            match svc.submit(request) {
                Ok(job) => reply(202, serde_json::to_value(job).unwrap_or_default()),
                Err(e) => error(400, e),
            }
        }
        ("GET", ["v1", "jobs"]) => {
            let s = svc.lock();
            let list: Vec<Value> = s.jobs.values().rev().take(100).map(|j| json!({"id": j.id, "status": j.status, "recipe": j.request["recipe"], "created_ms": j.created_ms, "videos": j.videos.len()})).collect();
            reply(200, json!({"jobs": list}))
        }
        ("GET", ["v1", "jobs", id]) => match svc.lock().jobs.get(*id) {
            Some(j) => reply(200, serde_json::to_value(j).unwrap_or_default()),
            None => error(404, "no such job"),
        },
        ("DELETE", ["v1", "jobs", id]) => match svc.cancel(id) {
            Ok(j) => reply(200, serde_json::to_value(j).unwrap_or_default()),
            Err(e) => error(404, e),
        },
        ("GET", ["v1", "jobs", id, "files", rest @ ..]) => {
            if !svc.lock().jobs.contains_key(*id) {
                return error(404, "no such job");
            }
            if rest.is_empty() || rest.iter().any(|p| *p == ".." || p.starts_with('.')) {
                return error(400, "bad file path");
            }
            let dir = svc.job_dir(id);
            let file = rest.iter().fold(dir.clone(), |p, part| p.join(percent_decode(part)));
            let inside = file.canonicalize().ok().zip(dir.canonicalize().ok()).is_some_and(|(f, d)| f.starts_with(d.join("videos")));
            if !inside || !file.is_file() {
                return error(404, "no such file (only the job's videos/ are served)");
            }
            Reply { status: 200, body: Value::Null, file: Some(file) }
        }
        _ => error(404, format!("no {method} {path}")),
    }
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 3 <= bytes.len() {
            if let Some(b) = std::str::from_utf8(&bytes[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase().as_str() {
        "mp4" => "video/mp4",
        "json" => "application/json",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "wav" => "audio/wav",
        "mp3" => "audio/mpeg",
        _ => "application/octet-stream",
    }
}

/// Serves `svc` on `server` until the process ends.
pub fn run_http(svc: Arc<Service>, server: tiny_http::Server) {
    for mut req in server.incoming_requests() {
        let method = req.method().to_string().to_uppercase();
        let url = req.url().to_string();
        let token = req
            .headers()
            .iter()
            .find(|h| h.field.equiv("Authorization"))
            .and_then(|h| h.value.as_str().strip_prefix("Bearer ").map(|t| t.trim().to_string()))
            .or_else(|| req.headers().iter().find(|h| h.field.equiv("X-Vimmer-Token")).map(|h| h.value.as_str().trim().to_string()));
        let mut body = Vec::new();
        let too_big = req.body_length().is_some_and(|n| n > MAX_BODY);
        if !too_big {
            let _ = req.as_reader().take(MAX_BODY as u64 + 1).read_to_end(&mut body);
        }
        let r = if too_big || body.len() > MAX_BODY { error(413, "the body is over 20 MB") } else { route(&svc, &method, &url, token.as_deref(), &body) };
        let json_header = tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json; charset=utf-8"[..]).expect("header");
        let result = match r.file {
            Some(path) => match std::fs::File::open(&path) {
                Ok(f) => {
                    let ct = tiny_http::Header::from_bytes(&b"Content-Type"[..], content_type(&path).as_bytes()).expect("header");
                    req.respond(tiny_http::Response::from_file(f).with_header(ct))
                }
                Err(e) => req.respond(tiny_http::Response::from_string(json!({"error": e.to_string()}).to_string()).with_status_code(500).with_header(json_header)),
            },
            None => req.respond(tiny_http::Response::from_string(r.body.to_string()).with_status_code(r.status).with_header(json_header)),
        };
        let _ = result;
    }
}

fn serve(cli: ServeCli) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(cli.dir.join("jobs"))?;
    let dir = cli.dir.canonicalize()?;
    let token = match cli.token.or_else(|| std::env::var("VIMMER_SERVE_TOKEN").ok().filter(|t| !t.trim().is_empty())) {
        Some(t) => t,
        None => {
            let file = dir.join("token");
            match std::fs::read_to_string(&file).ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty()) {
                Some(t) => t,
                None => {
                    let t = new_token();
                    std::fs::write(&file, format!("{t}\n"))?;
                    t
                }
            }
        }
    };
    if token.len() < 16 {
        return Err("the token must be at least 16 characters".into());
    }
    let config = Config {
        dir: dir.clone(),
        token: token.clone(),
        templates: crate::template_cmd::templates_dir(cli.templates.as_deref()).canonicalize().unwrap_or_else(|_| crate::template_cmd::templates_dir(cli.templates.as_deref())),
        recipes: crate::recipe_cmd::recipes_dir(cli.recipes.as_deref()).canonicalize().unwrap_or_else(|_| crate::recipe_cmd::recipes_dir(cli.recipes.as_deref())),
        llm_python: cli.llm_python,
        render_args: cli.render_args,
        renderer: std::env::current_exe()?,
        tools: Tools::default(),
    };
    let addr = format!("{}:{}", cli.host, cli.port);
    let server = tiny_http::Server::http(&addr).map_err(|e| format!("cannot listen on {addr}: {e}"))?;
    let svc = Service::new(config);
    let worker = svc.clone();
    std::thread::spawn(move || worker.work());
    eprintln!("Vimmer service on http://{addr}");
    eprintln!("  token: {token}");
    eprintln!("  jobs:  {}", dir.join("jobs").display());
    eprintln!("  recipes: {}", svc.config.recipes.display());
    if cli.host != "127.0.0.1" && cli.host != "localhost" {
        eprintln!("  (listening beyond this machine: callers need the token)");
    }
    run_http(svc, server);
    Ok(())
}

#[cfg(test)]
#[path = "serve_tests.rs"]
mod tests;
