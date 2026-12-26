//! A video from a storyboard: a text → shots (the AI in the preferences), each filmed, drawn, text
//! or the user's own, spoken by its people or a narrator → pictures → filmed shots (Kling or
//! Seedance, through one fal.ai account) → a project to edit and export like any other. The
//! timeline can be made at any time (`build`): with stills for what is not filmed it is the sample.
//! "Drama" in the names is from its first version, which knew filmed stories only.
//!
//! A drama is a project from the start: `drama/` in its folder has the script and every job sent,
//! `assets/drama/` the files, so what was paid for is never lost and can be gone on with. The
//! work is `drama_shots.py`'s (its header has the money rules); this file starts it, passes its
//! events on (`drama-progress`, `drama-finished`) and writes the timeline.
//!
//! The AI also changes a drama in the user's words (`drama_change`, shown before it is saved) and
//! looks at each finished picture and shot (`RunArgs::check`, `drama_check`).
//!
//! Money: nothing goes to the AI before `drama_write`, nothing to fal.ai before `drama_run`; both
//! are called after the user confirmed the price shown, and `drama_run` carries that price as
//! its limit. The fal.ai key is kept in the system keychain; it goes to the helper's environment
//! only.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};
use vimmer_media::{process, Limits};
use vimmer_storyboard::generate::LlmHelper;

use crate::api_key::{helper_key, no_key_message, scrub};
use crate::studio::{blocking, Studio};

pub const PROGRESS_EVENT: &str = "drama-progress";
/// What planning is doing before the AI writes: `{dir, message}`.
pub const PLANNING_EVENT: &str = "drama-planning";
pub const FINISHED_EVENT: &str = "drama-finished";
/// The writing is worth the better model: one call per drama.
const WRITER: &str = "claude-opus-5-5";

/// The running job's project (one at a time), and the writer's cancel flag.
#[derive(Default)]
pub struct DramaState {
    running: Mutex<Option<PathBuf>>,
    writing: Mutex<Option<(PathBuf, Arc<AtomicBool>)>>,
    /// The storyboards being looked over (`drama_advise`).
    advising: Mutex<Vec<PathBuf>>,
}

impl DramaState {
    /// Notes that the AI writes in `dir`; `flag` stops it. One at a time.
    pub(crate) fn write_begins(&self, dir: &Path, flag: &Arc<AtomicBool>) -> Result<(), String> {
        let mut w = lock(&self.writing);
        if w.is_some() {
            return Err("The AI is already writing or changing a script. Wait for it to finish.".into());
        }
        *w = Some((dir.to_path_buf(), flag.clone()));
        Ok(())
    }

    /// Whether something is being made in `dir` now.
    pub(crate) fn busy_with(&self, dir: &Path) -> bool {
        lock(&self.running).as_deref() == Some(dir)
    }

    pub(crate) fn write_ends(&self) {
        *lock(&self.writing) = None;
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The helper with its files in place. Its Python needs no package for the fal.ai part.
pub(crate) fn helper() -> Result<LlmHelper, String> {
    let h = crate::prefs::llm_helper()?;
    h.install_files().map_err(|e| format!("Could not write the AI helper's files: {e}"))?;
    Ok(h)
}

/// The helper's one JSON reply, or its error in words.
fn reply(out: &[u8], err: &[u8]) -> Result<Value, String> {
    let text = String::from_utf8_lossy(out);
    let line = text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("");
    let v: Value = serde_json::from_str(line).map_err(|_| {
        let e = String::from_utf8_lossy(err);
        format!("The storyboard helper failed: {}", e.lines().last().unwrap_or("no output"))
    })?;
    if v["ok"] == json!(true) {
        return Ok(v);
    }
    let why = v["error"].as_str().or(v["error"]["message"].as_str()).unwrap_or("The storyboard helper failed.");
    Err(why.to_string())
}

/// `drama_shots.py view` / `take` / `build`: local, no key, no request.
pub(crate) fn ask(h: &LlmHelper, what: &str, dir: &Path, args: &[&str], stdin: Option<&str>) -> Result<Value, String> {
    let mut cmd = h.drama_command(what, dir);
    cmd.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    process::own_group(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| format!("{} does not run: {e}", h.python.display()))?;
    // Dropped at the end of the statement: the helper sees the end of its input.
    child.stdin.take().expect("piped").write_all(stdin.unwrap_or("").as_bytes()).map_err(|e| format!("The storyboard helper broke off: {e}"))?;
    let out = child.wait_with_output().map_err(|e| format!("The storyboard helper broke off: {e}"))?;
    reply(&out.stdout, &out.stderr)
}

/// What `view` says, with the project's folder and the text the drama was made from.
/// `timeline`: the project's timeline has been made from it at some time.
fn with_dir(mut v: Value, dir: &Path) -> Value {
    v["dir"] = json!(dir.display().to_string());
    // The video is there and not older than the script it was made from.
    let time = |name: &str| dir.join(name).metadata().and_then(|m| m.modified()).ok();
    v["built"] = json!(time("drama/built.json").is_some_and(|b| time("drama/drama.json").is_none_or(|d| b >= d)));
    v["timeline"] = json!(time("drama/built.json").is_some());
    let source = source_of(dir);
    v["material"] = source["material"].clone();
    v["series"] = source["series"].clone();
    v["version"] = source["version"].clone();
    v["from"] = source["materials"].as_array().into_iter().flatten().map(|m| m["name"].clone()).collect();
    v
}

/// What the storyboard was made from (`drama/source.json`), Null when that is not known.
pub(crate) fn source_of(dir: &Path) -> Value {
    std::fs::read_to_string(dir.join("drama/source.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null)
}

pub fn view(h: &LlmHelper, dir: &Path) -> Result<Value, String> {
    Ok(with_dir(ask(h, "view", dir, &[], None)?, dir))
}

/// Checks `script` and saves it as the drama of `dir`.
pub fn take(h: &LlmHelper, dir: &Path, script: &str, language: &str, model: &str) -> Result<Value, String> {
    Ok(with_dir(ask(h, "take", dir, &["--language", language, "--model", model], Some(script))?, dir))
}

/// Makes `script` the drama of the project `dir`, which has none yet; one that is not usable
/// changes nothing. The project takes the script's title as its name (its folder keeps its own).
/// `source` (the text it was made from and how) is kept beside the script.
#[cfg(test)]
pub fn create(h: &LlmHelper, dir: &Path, work: &Path, script: &str, language: &str, model: &str, source: &Value) -> Result<Value, String> {
    create_in(h, dir, work, script, language, model, source, None)
}

/// [`create`], as a video of the series in the folder `series`.
#[allow(clippy::too_many_arguments)]
pub fn create_in(h: &LlmHelper, dir: &Path, work: &Path, script: &str, language: &str, model: &str, source: &Value, series: Option<&Path>) -> Result<Value, String> {
    let series = series.map(|s| s.to_string_lossy().into_owned());
    let of_series: Vec<&str> = series.iter().flat_map(|s| ["--series", s.as_str()]).collect();
    std::fs::create_dir_all(work).map_err(|e| format!("Could not make the folder {}: {e}", work.display()))?;
    // Checked where nothing is yet, but with the list of the user's files: the script names them.
    let files = dir.join("drama/files.json");
    if files.is_file() {
        std::fs::create_dir_all(work.join("drama")).and_then(|()| std::fs::copy(&files, work.join("drama/files.json"))).map_err(|e| format!("Could not read the list of your files: {e}"))?;
    }
    let checked = ask(h, "take", work, &[&["--language", language, "--model", model], of_series.as_slice()].concat(), Some(script));
    let _ = std::fs::remove_dir_all(work);
    let title = checked?["drama"]["title"].as_str().unwrap_or(NEW_NAME).to_string();
    std::fs::create_dir_all(dir.join("drama")).map_err(|e| format!("Could not make the folder {}: {e}", dir.join("drama").display()))?;
    crate::studio::write_atomic(&dir.join("drama/source.json"), (serde_json::to_string_pretty(source).expect("serializes") + "\n").as_bytes())?;
    let form = source["format"].as_str().unwrap_or("portrait");
    let v = with_dir(ask(h, "take", dir, &[&["--language", language, "--model", model, "--format", form], of_series.as_slice()].concat(), Some(script))?, dir);
    let mut meta = crate::studio::read_meta(dir)?;
    let file = dir.join(crate::studio::TIMELINE_FILE);
    // The empty project's one scene shows its name.
    if let Some(mut t) = std::fs::read_to_string(&file).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()) {
        if t["scenes"].as_array().is_some_and(|s| s.len() == 1) && t["scenes"][0]["text"] == json!(meta.name) {
            t["scenes"][0]["text"] = json!(title);
            crate::studio::write_atomic(&file, (serde_json::to_string_pretty(&t).expect("serializes") + "\n").as_bytes())?;
        }
    }
    meta.name = title;
    meta.lang = Some(language.into());
    crate::studio::write_meta(dir, &meta)?;
    Ok(v)
}

/// What the project is called until its storyboard has a title; earlier versions said "Short drama".
const NEW_NAME: &str = "New video";
const NEW_NAMES: [&str; 2] = [NEW_NAME, "Short drama"];
const SCRIPT_FILE: &str = "drama/drama.json";

/// An empty project for a storyboard: one that is still empty (and not in `busy`), or a new one.
pub fn new_project(studio: &Studio, busy: Option<&Path>, format: &str) -> Result<crate::studio::ProjectSummary, String> {
    let empty = |p: &crate::studio::ProjectSummary| p.drama && p.orientation == format && NEW_NAMES.iter().any(|n| p.name.starts_with(n)) && !Path::new(&p.dir).join(SCRIPT_FILE).exists() && busy != Some(Path::new(&p.dir));
    if let Some(p) = studio.list().into_iter().find(empty) {
        return Ok(p);
    }
    let made = studio.create(NEW_NAME, None, format)?;
    let dir = Path::new(&made.dir);
    std::fs::create_dir_all(dir.join("drama")).map_err(|e| format!("Could not make the folder {}: {e}", dir.join("drama").display()))?;
    Ok(crate::studio::summary(dir, &crate::studio::read_meta(dir)?))
}

/// The project's timeline with its files named by path, as `build` names them (the editor saves
/// them by id).
fn with_paths(raw: &str, dir: &Path) -> Result<Value, String> {
    let mut t: Value = serde_json::from_str(raw).map_err(|e| format!("Could not read the project's timeline: {e}"))?;
    if vimmer_dsl::media_ref::json_has_asset_refs(&t) {
        if let vimmer_media::ManifestRead::Read(m) = vimmer_media::read_manifest(dir) {
            vimmer_dsl::media_ref::json_ids_to_paths(&mut t, Some(&m.index(Some(dir))));
        }
    }
    Ok(t)
}

/// A timeline as it is compared, whatever its formatting. The subtitles made from speech do not
/// count: the editor writes them by itself.
fn print_of(raw: &str) -> Option<String> {
    let mut t: vimmer_dsl::VideoTimeline = serde_json::from_str(raw).ok()?;
    t.subtitles.retain(|c| c.auto.is_none());
    serde_json::to_string(&t).ok()
}

/// Writes the storyboard's timeline from what is made by now. When the user has edited the
/// project since the last time, their edits stay ([`crate::drama_merge`]); true then.
pub fn build(h: &LlmHelper, ffmpeg: &Path, dir: &Path) -> Result<bool, String> {
    let mut reply = ask(h, "build", dir, &["--ffmpeg", &ffmpeg.to_string_lossy()], None)?;
    // An animation moves with its words: they are spoken first. Without the free voices the
    // timeline speaks them itself, and the movements only come near them.
    let lines: Vec<(String, String, String)> = reply["toSpeak"].as_array().into_iter().flatten().filter_map(|x| Some((x["name"].as_str()?.into(), x["voice"].as_str()?.into(), x["line"].as_str()?.into()))).collect();
    if !lines.is_empty() {
        let work = std::env::temp_dir().join(format!("vimmer-lines-{}-{}", std::process::id(), crate::render::unix_millis()));
        if crate::drama_series::speak_lines(&work, dir, &lines).is_ok() {
            reply = ask(h, "build", dir, &["--ffmpeg", &ffmpeg.to_string_lossy()], None)?;
        }
        let _ = std::fs::remove_dir_all(&work);
    }
    let made = reply["timeline"].take();
    let checked = |v: &Value| -> Result<(), String> {
        let t: vimmer_dsl::VideoTimeline = serde_json::from_value(v.clone()).map_err(|e| format!("Could not put the video together: {e}"))?;
        vimmer_dsl::validate(&t).map_err(|e| format!("Could not put the video together: {}", e.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ")))
    };
    checked(&made)?;
    let file = dir.join(crate::studio::TIMELINE_FILE);
    let mark = dir.join("drama/built.json");
    let old = std::fs::read_to_string(&file).map_err(|e| format!("Could not read {}: {e}", file.display()))?;
    let old = with_paths(&old, dir)?;
    let last = std::fs::read_to_string(&mark).ok();
    let now = print_of(&made.to_string()).unwrap_or_default();
    let mine = print_of(&old.to_string());
    let edited = last.is_some() && mine != last;
    let value = if let (true, Some(mine)) = (edited, mine) {
        let read = |s: &str| serde_json::from_str::<Value>(s).ok();
        let fresh = read(&now).expect("just written");
        let base = last.as_deref().and_then(read).unwrap_or_else(|| fresh.clone());
        let v = crate::drama_merge::merge(&base, &read(&mine).expect("just written"), &fresh);
        checked(&v)?;
        v
    } else {
        made
    };
    let text = serde_json::to_string_pretty(&value).expect("serializes") + "\n";
    crate::studio::write_atomic(&file, text.as_bytes())?;
    // The length on the project's card; without it the video is still made.
    if let (Ok(mut meta), Some((ms, _))) = (crate::studio::read_meta(dir), crate::studio::timeline_facts(&text)) {
        meta.duration_ms = ms;
        let _ = crate::studio::write_meta(dir, &meta);
    }
    // What the storyboard made, not what was merged: the next merge tells edits by it.
    crate::studio::write_atomic(&mark, now.as_bytes())?;
    Ok(edited)
}

// ---- Commands -------------------------------------------------------------------------------------

/// Whether a fal.ai key is saved (never the key).
#[tauri::command]
pub async fn drama_key_state() -> Result<bool, String> {
    blocking(|| Ok(crate::ai_service::fal_key()?.is_some())).await
}

/// Saves the fal.ai key in the system keychain; a blank one removes it.
#[tauri::command]
pub async fn drama_set_key(key: String) -> Result<bool, String> {
    blocking(move || {
        crate::ai_service::set_fal_key(&key)?;
        Ok(crate::ai_service::fal_key()?.is_some())
    })
    .await
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteArgs {
    /// The project it becomes the drama of (`drama_new`).
    pub dir: String,
    pub material: String,
    /// The material is the user's own script: filmed as written, as long as it is.
    #[serde(default)]
    pub follow: bool,
    pub language: String,
    pub seconds: u32,
    /// `portrait` or `landscape`.
    #[serde(default = "portrait")]
    pub format: String,
    #[serde(default)]
    pub wish: String,
    /// The video model (`kling`, `seedance`).
    pub model: String,
    /// What is in the box beside the text.
    #[serde(default)]
    pub materials: Vec<crate::drama_material::Material>,
    /// One of `STYLES` in write_drama.py, or the user's own (`mine:…`); empty: the AI chooses.
    #[serde(default)]
    pub style: String,
    /// The series it is the next video of; empty: none.
    #[serde(default)]
    pub series: String,
}

fn portrait() -> String {
    "portrait".into()
}

/// What planning costs, about (USD): the storyboard and one look over it. `tokens`: what is in the
/// box beside the text (`Looked::tokens`). Counted here; nothing is sent.
#[tauri::command]
pub fn drama_write_estimate(material: String, follow: bool, tokens: Option<u32>) -> f64 {
    let (p_in, p_out) = vimmer_storyboard::understand::prices(WRITER).unwrap_or((5.0, 25.0));
    // At most a token per character (Chinese, Japanese); the rules are about 3,500 tokens; the
    // reply with its thinking is up to about 6,000; for a whole script it grows with it (a shot,
    // about 300 tokens, for every 25 characters or so).
    let chars = material.chars().count() as f64;
    let reply = if follow { (4000.0 + chars * 14.0).min(48_000.0) } else { 6000.0 };
    let more = f64::from(tokens.unwrap_or(0));
    ((chars + more + 4500.0) * p_in + reply * p_out) / 1e6 + advice_usd(chars + if follow { chars * 8.0 } else { 6000.0 })
}

/// A look over a storyboard: the rules (about 5,500 tokens) and the storyboard in, up to about
/// 3,500 tokens out.
fn advice_usd(tokens: f64) -> f64 {
    let (p_in, p_out) = vimmer_storyboard::understand::prices(WRITER).unwrap_or((5.0, 25.0));
    ((tokens + 5500.0) * p_in + 3500.0 * p_out) / 1e6
}

/// The empty project a new short drama is written in.
#[tauri::command]
pub async fn drama_new(app: AppHandle, state: State<'_, DramaState>, format: String) -> Result<crate::studio::ProjectSummary, String> {
    let studio = crate::studio::studio(&app)?;
    let busy = lock(&state.writing).as_ref().map(|w| w.0.clone());
    let made = blocking(move || new_project(&studio, busy.as_deref(), &format)).await;
    crate::studio::allow_root(&app);
    made
}

/// Asks the AI for the script and makes it the project's: the drama as `drama_view` gives it.
#[tauri::command]
pub async fn drama_write(app: AppHandle, state: State<'_, DramaState>, args: WriteArgs) -> Result<Value, String> {
    if args.material.trim().is_empty() && args.materials.iter().all(|m| m.learn) {
        return Err("Write or paste what the video is about first.".into());
    }
    if args.follow && args.material.trim().is_empty() {
        return Err("Paste your script, or let Vimmer write it.".into());
    }
    if args.materials.len() > crate::drama_material::MAX_FILES {
        return Err(format!("At most {} files and pages at once.", crate::drama_material::MAX_FILES));
    }
    let seconds = args.seconds.clamp(10, 180);
    let dir = crate::studio::studio(&app)?.project(&args.dir)?;
    if dir.join(SCRIPT_FILE).exists() {
        return Err("This project has a script already. Say what should change in it.".into());
    }
    let work = app.path().app_cache_dir().map_err(|e| format!("No temporary folder: {e}"))?.join(format!("drama-{}", crate::render::unix_millis()));
    let flag = Arc::new(AtomicBool::new(false));
    state.write_begins(&dir, &flag)?;
    let result = blocking(move || {
        let key = helper_key().ok_or_else(no_ai)?;
        let mut h = helper()?;
        crate::api_key::prepare_helper(&key, &mut h);
        std::fs::create_dir_all(&work).map_err(|e| format!("Could not make the folder {}: {e}", work.display()))?;
        let request = work.join("request.json");
        let run = || {
            let limits = |s| Limits { timeout: Some(std::time::Duration::from_secs(s)), cancelled: Arc::new({ let flag = flag.clone(); move || flag.load(Ordering::Relaxed) }) };
            let say = |message: String| {
                let _ = app.emit(PLANNING_EVENT, json!({"dir": dir.display().to_string(), "message": message}));
            };
            let own_style = if args.style.starts_with("mine:") { crate::drama_material::style_text(&app, &args.style)? } else { String::new() };
            let series = crate::drama_series::for_writing(&app, &args.series)?;
            let got = crate::drama_material::prepare_in(&app, &dir, &args.materials, &work, false, limits(1800), &say)?;
            say(String::new());
            let mut body = json!({"material": args.material.trim(), "follow": args.follow, "language": args.language, "format": args.format, "seconds": seconds, "wish": args.wish.trim(), "texts": got.texts, "style": if own_style.is_empty() { args.style.as_str() } else { "" }, "style_shots": own_style, "model": WRITER, "effort": "medium", "timeout_secs": 840});
            // What is kept beside the script: what was asked for, not where it was read from.
            let mut kept = body.clone();
            kept["materials"] = json!(args.materials);
            if let Some((_, told)) = &series {
                kept["series"] = json!(args.series);
                body["series"] = told.clone();
            }
            body["files"] = json!(got.files);
            body["learn"] = json!(got.learn);
            body["dir"] = json!(dir.display().to_string());
            std::fs::write(&request, body.to_string()).map_err(|e| format!("Could not write a temporary file: {e}"))?;
            let out = process::run_limited(h.drama_write_command(&request), &limits(900)).map_err(|e| match e {
                vimmer_media::MediaError::Cancelled => "Stopped.".to_string(),
                e => format!("The AI broke off: {e}"),
            })?;
            let r = reply(&out.stdout, &out.stderr)?;
            let script = r["reply_json"].as_str().unwrap_or("");
            create_in(&h, &dir, &work.join("check"), script, &args.language, &args.model, &kept, series.as_ref().map(|s| s.0.as_path())).map_err(|e| format!("The script the AI wrote cannot be used: {e} Try again."))
        };
        let r = run().map_err(|e| scrub(&e, key.secret()));
        let _ = std::fs::remove_dir_all(&work);
        r
    })
    .await;
    state.write_ends();
    result
}

/// The project's drama; before its script is written only whether that is going on.
#[tauri::command]
pub async fn drama_view(app: AppHandle, state: State<'_, DramaState>, dir: String) -> Result<Value, String> {
    let dir = crate::studio::studio(&app)?.project(&dir)?;
    if !dir.join(SCRIPT_FILE).is_file() {
        let writing = lock(&state.writing).as_ref().is_some_and(|w| w.0 == dir);
        return Ok(json!({"dir": dir.display().to_string(), "drama": null, "writing": writing}));
    }
    let running = lock(&state.running).as_deref() == Some(dir.as_path());
    let advising = lock(&state.advising).contains(&dir);
    let mut v = blocking(move || view(&helper()?, &dir)).await?;
    v["advising"] = json!(advising);
    v["running"] = json!(running);
    Ok(v)
}

/// Saves the edited script (or another video model).
#[tauri::command]
pub async fn drama_save(app: AppHandle, state: State<'_, DramaState>, dir: String, drama: Value) -> Result<Value, String> {
    let studio = crate::studio::studio(&app)?;
    let dir = studio.project(&dir)?;
    if lock(&state.running).as_deref() == Some(dir.as_path()) {
        return Err(BUSY.into());
    }
    blocking(move || {
        let word = |k: &str| drama[k].as_str().unwrap_or("").to_string();
        take(&helper()?, &dir, &drama.to_string(), &word("language"), &word("model"))
    })
    .await
}

const BUSY: &str = "Pictures or shots are being made. Wait for them, or stop first.";

/// The project of `dir`, when nothing is being made in it.
pub(crate) fn still(app: &AppHandle, state: &State<'_, DramaState>, dir: &str) -> Result<PathBuf, String> {
    let dir = crate::studio::studio(app)?.project(dir)?;
    if lock(&state.running).as_deref() == Some(dir.as_path()) {
        return Err(BUSY.into());
    }
    Ok(dir)
}

/// What one change in the user's words costs for a script of so many characters of JSON, and one
/// look at a picture or shot, about (USD). Nothing is sent.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiEstimate {
    pub change_usd: f64,
    pub check_usd: f64,
    /// A look over the whole storyboard.
    pub advice_usd: f64,
}

#[tauri::command]
pub fn drama_ai_estimate(chars: usize) -> AiEstimate {
    let (p_in, p_out) = vimmer_storyboard::understand::prices(WRITER).unwrap_or((5.0, 25.0));
    // Measured (2026-12, a drama of 31 shots): 15,400 tokens in and 1,400 to 2,000 out; a look
    // $0.016 on average. A little more is said here, as a wish can change many shots.
    AiEstimate { change_usd: ((chars as f64 * 0.5 + 4000.0) * p_in + 3000.0 * p_out) / 1e6, check_usd: (3000.0 * p_in + 400.0 * p_out) / 1e6, advice_usd: advice_usd(chars as f64 * 0.5) }
}

/// What the AI makes of `change`, in the user's words: the drama as `drama_view` would give it,
/// with `answer`, `changes` and `usd`. Nothing is saved: `drama_save` with its `drama` does that.
#[tauri::command]
pub async fn drama_change(app: AppHandle, state: State<'_, DramaState>, dir: String, change: String) -> Result<Value, String> {
    if change.trim().is_empty() {
        return Err("Say what should change.".into());
    }
    let dir = still(&app, &state, &dir)?;
    let work = app.path().app_cache_dir().map_err(|e| format!("No temporary folder: {e}"))?.join(format!("drama-change-{}", crate::render::unix_millis()));
    let flag = Arc::new(AtomicBool::new(false));
    state.write_begins(&dir, &flag)?;
    let result = blocking(move || {
        let key = helper_key().ok_or_else(no_ai)?;
        let mut h = helper()?;
        crate::api_key::prepare_helper(&key, &mut h);
        std::fs::create_dir_all(&work).map_err(|e| format!("Could not make the folder {}: {e}", work.display()))?;
        crate::drama_material::catch_up(&app, &dir);
        let r = change_with(&h, &dir, change.trim(), &work.join("request.json"), flag).map_err(|e| scrub(&e, key.secret()));
        let _ = std::fs::remove_dir_all(&work);
        r
    })
    .await;
    state.write_ends();
    result
}

/// The user's own files the AI has seen, without those that were thrown away since.
fn files_of(dir: &Path) -> Value {
    let all: Vec<Value> = std::fs::read_to_string(dir.join("drama/files.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    Value::Array(all.into_iter().filter(|f| f["file"].as_str().is_some_and(|p| dir.join(p).is_file())).collect())
}

/// Has the AI look the storyboard over; what it would change is kept with the project and comes
/// back as `advice` of the drama. Called after the user saw the price (planning includes the
/// first one). It goes on while the user works on the storyboard.
#[tauri::command]
pub async fn drama_advise(app: AppHandle, state: State<'_, DramaState>, dir: String) -> Result<Value, String> {
    let dir = crate::studio::studio(&app)?.project(&dir)?;
    {
        let mut a = lock(&state.advising);
        if a.contains(&dir) {
            return Err("Vimmer is looking at this storyboard already.".into());
        }
        a.push(dir.clone());
    }
    let work = app.path().app_cache_dir().map_err(|e| format!("No temporary folder: {e}")).map(|d| d.join(format!("drama-advice-{}", crate::render::unix_millis())));
    let at = dir.clone();
    let result = blocking(move || {
        let work = work?;
        let key = helper_key().ok_or_else(no_ai)?;
        let mut h = helper()?;
        crate::api_key::prepare_helper(&key, &mut h);
        std::fs::create_dir_all(&work).map_err(|e| format!("Could not make the folder {}: {e}", work.display()))?;
        crate::drama_material::catch_up(&app, &dir);
        let r = advise_with(&h, &dir, &work.join("request.json")).map_err(|e| scrub(&e, key.secret()));
        let _ = std::fs::remove_dir_all(&work);
        r
    })
    .await;
    lock(&state.advising).retain(|d| *d != at);
    result
}

fn advise_with(h: &LlmHelper, dir: &Path, request: &Path) -> Result<Value, String> {
    let now = view(h, dir)?;
    let usd: serde_json::Map<String, Value> = now["items"].as_array().into_iter().flatten().filter(|i| i["kind"] == "shot").filter_map(|i| Some((i["of"].as_str()?.to_string(), i["usd"].clone()))).collect();
    let source = source_of(dir);
    let mut said = source["material"].as_str().unwrap_or("").to_string();
    for x in source["texts"].as_array().into_iter().flatten() {
        said += &format!("\n\n{}:\n{}", x["name"].as_str().unwrap_or(""), x["text"].as_str().unwrap_or(""));
    }
    let body = json!({"drama": now["drama"], "lengths": now["lengths"], "usd": usd, "material": said.trim(), "wish": source["wish"], "follow": source["follow"], "files": files_of(dir), "dir": dir.display().to_string(), "model": WRITER, "effort": "medium", "timeout_secs": 300});
    std::fs::write(request, body.to_string()).map_err(|e| format!("Could not write a temporary file: {e}"))?;
    let limits = Limits { timeout: Some(std::time::Duration::from_secs(400)), ..Limits::none() };
    let out = process::run_limited(h.drama_advice_command(request), &limits).map_err(|e| format!("The AI broke off: {e}"))?;
    let r = reply(&out.stdout, &out.stderr)?;
    let said: Value = serde_json::from_str(r["reply_json"].as_str().unwrap_or("")).map_err(|_| "The AI's advice cannot be read. Try again.".to_string())?;
    if !dir.join(SCRIPT_FILE).is_file() {
        return Err("The project was renamed or moved meanwhile. Look it over again.".into());
    }
    let mut v = with_dir(ask(h, "advise", dir, &[], Some(&json!({"reply": said, "drama": now["drama"]}).to_string()))?, dir);
    v["usd"] = r["usage"]["cost_usd"].clone();
    Ok(v)
}

/// Makes the change of a tip (`drop`: puts the tip away). `drama_undo` takes a change back.
#[tauri::command]
pub async fn drama_tip(app: AppHandle, state: State<'_, DramaState>, dir: String, tip: String, drop: bool) -> Result<Value, String> {
    let dir = still(&app, &state, &dir)?;
    let mut args = vec![format!("--tip={tip}")];
    if drop {
        args.push("--drop".into());
    }
    blocking(move || {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        Ok(with_dir(ask(&helper()?, "tip", &dir, &args, None)?, &dir))
    })
    .await
}

pub(crate) fn change_with(h: &LlmHelper, dir: &Path, change: &str, request: &Path, flag: Arc<AtomicBool>) -> Result<Value, String> {
    let now = view(h, dir)?;
    let used: Vec<String> = std::fs::read_to_string(dir.join("drama/state.json")).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()).and_then(|v| v["jobs"].as_object().map(|j| j.keys().cloned().collect())).unwrap_or_default();
    let body = json!({"drama": now["drama"], "change": change, "used": used, "files": files_of(dir), "dir": dir.display().to_string(), "model": WRITER, "effort": "medium", "timeout_secs": 570});
    std::fs::write(request, body.to_string()).map_err(|e| format!("Could not write a temporary file: {e}"))?;
    let limits = Limits { timeout: Some(std::time::Duration::from_secs(1200)), cancelled: Arc::new(move || flag.load(Ordering::Relaxed)) };
    let out = process::run_limited(h.drama_change_command(request), &limits).map_err(|e| match e {
        vimmer_media::MediaError::Cancelled => "Stopped.".to_string(),
        e => format!("The AI broke off: {e}"),
    })?;
    let r = reply(&out.stdout, &out.stderr)?;
    let mut v = with_dir(ask(h, "change", dir, &[], Some(r["reply_json"].as_str().unwrap_or("")))?, dir);
    v["usd"] = r["usage"]["cost_usd"].clone();
    Ok(v)
}

/// The storyboard with what the user changed on the timeline, as a change to agree to: `says` what
/// changes on the cards, `stays` what has no place on one. Nothing is saved.
fn back_of(h: &LlmHelper, dir: &Path) -> Result<(Value, crate::drama_back::Back), String> {
    let now = view(h, dir)?;
    let mark = std::fs::read_to_string(dir.join("drama/built.json")).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok());
    let (Some(base), Some(true)) = (mark, now["built"].as_bool()) else { return Err("The storyboard has changed since the video was put together. Open the video first.".into()) };
    let file = dir.join(crate::studio::TIMELINE_FILE);
    let raw = std::fs::read_to_string(&file).map_err(|e| format!("Could not read {}: {e}", file.display()))?;
    let mine = print_of(&with_paths(&raw, dir)?.to_string()).and_then(|s| serde_json::from_str::<Value>(&s).ok()).ok_or("Could not read the project's timeline.")?;
    let back = crate::drama_back::back(&now["drama"], &base, &mine);
    let mut v = with_dir(ask(h, "change", dir, &[], Some(&back.reply.to_string()))?, dir);
    v["says"] = json!(back.says);
    v["stays"] = json!(back.stays);
    v["usd"] = Value::Null;
    Ok((v, back))
}

/// Saves it, when it is still what the user agreed to (`drama`). The scenes the user added get
/// their cards' ids, and what the cards hold now counts as the storyboard's own.
fn take_back(h: &LlmHelper, dir: &Path, drama: &Value) -> Result<Value, String> {
    let (v, back) = back_of(h, dir)?;
    if v["drama"] != *drama {
        return Err("The timeline has changed since. Update the storyboard again.".into());
    }
    let new: Vec<&str> = v["drama"]["shots"].as_array().into_iter().flatten().filter_map(|s| s["id"].as_str()).filter(|i| v["changes"]["added"].as_array().is_some_and(|a| a.iter().any(|x| x == i))).collect();
    if new.len() != back.added.len() {
        return Err("The new shots could not be matched with the timeline.".into());
    }
    let named = |t: &mut Value| {
        for s in t["scenes"].as_array_mut().into_iter().flatten() {
            if let Some(n) = back.added.iter().position(|a| s["id"] == json!(a)) {
                s["id"] = json!(new[n]);
            }
        }
    };
    let (file, mark) = (dir.join(crate::studio::TIMELINE_FILE), dir.join("drama/built.json"));
    let read = |p: &Path| std::fs::read_to_string(p).map_err(|e| format!("Could not read {}: {e}", p.display()));
    let (old, old_mark) = (read(&file)?, read(&mark)?);
    let mut t: Value = serde_json::from_str(&old).map_err(|e| format!("Could not read the project's timeline: {e}"))?;
    named(&mut t);
    let mut base = back.base;
    named(&mut base);
    // The script last: by its time the timeline is known to be older.
    let word = |k: &str| drama[k].as_str().unwrap_or("").to_string();
    let saved = (|| {
        if !new.is_empty() {
            crate::studio::write_atomic(&file, (serde_json::to_string_pretty(&t).expect("serializes") + "\n").as_bytes())?;
        }
        crate::studio::write_atomic(&mark, print_of(&base.to_string()).ok_or("The storyboard could not take the timeline's changes.")?.as_bytes())?;
        take(h, dir, &drama.to_string(), &word("language"), &word("model"))
    })();
    if saved.is_err() {
        let _ = crate::studio::write_atomic(&file, old.as_bytes());
        let _ = crate::studio::write_atomic(&mark, old_mark.as_bytes());
    }
    saved
}

#[tauri::command]
pub async fn drama_back(app: AppHandle, state: State<'_, DramaState>, dir: String) -> Result<Value, String> {
    let dir = still(&app, &state, &dir)?;
    blocking(move || Ok(back_of(&helper()?, &dir)?.0)).await
}

#[tauri::command]
pub async fn drama_back_take(app: AppHandle, state: State<'_, DramaState>, dir: String, drama: Value) -> Result<Value, String> {
    let dir = still(&app, &state, &dir)?;
    blocking(move || take_back(&helper()?, &dir, &drama)).await
}

/// Back to the script before the last save. What was made for it is there still.
#[tauri::command]
pub async fn drama_undo(app: AppHandle, state: State<'_, DramaState>, dir: String) -> Result<Value, String> {
    let dir = still(&app, &state, &dir)?;
    blocking(move || Ok(with_dir(ask(&helper()?, "undo", &dir, &[], None)?, &dir))).await
}

pub(crate) fn no_ai() -> String {
    let why = no_key_message();
    if why == crate::api_key::NO_KEY_MESSAGE {
        "No AI key is saved. Add one in Preferences and try again.".into()
    } else {
        why
    }
}

/// What a run needs to look at what it makes: the AI's key when there is one (without it only
/// the sound is checked, and each item says so), ffmpeg, and speech recognition when installed.
fn checking(h: &mut LlmHelper) -> (Vec<String>, Option<String>) {
    let mut args = vec!["--ffmpeg".to_string(), crate::prefs::ffmpeg().to_string_lossy().into_owned()];
    if let Ok(w) = crate::prefs::whisper() {
        args.extend(["--whisper".into(), w.binary.to_string_lossy().into_owned(), "--whisper-model".into(), w.model.to_string_lossy().into_owned()]);
        if !w.gpu {
            args.push("--whisper-cpu".into());
        }
    }
    let secret = helper_key().and_then(|key| {
        crate::api_key::prepare_helper(&key, h);
        key.secret().map(String::from)
    });
    (args, secret)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunArgs {
    pub dir: String,
    /// `cast` (characters and props), `pictures` (the scenes' stills), `voices` (what studio
    /// voices say) or `shots`: one at a time,
    /// so each is looked at before the next is paid for.
    pub stage: String,
    /// The price the user confirmed (USD): nothing is sent beyond it.
    pub limit_usd: f64,
    /// Make only this one, anew.
    #[serde(default)]
    pub again: Option<String>,
    /// Make only these of the stage.
    #[serde(default)]
    pub only: Vec<String>,
    /// Have each finished one looked at; wrong pictures are drawn again within the limit.
    #[serde(default)]
    pub check: bool,
}

/// Has the pictures or the shots made. Events: `drama-progress` for each item; at the end one
/// `drama-finished` with the drama as it is then (`built`: the timeline was made anew too).
#[tauri::command]
pub fn drama_run(app: AppHandle, state: State<'_, DramaState>, args: RunArgs) -> Result<(), String> {
    if !["cast", "pictures", "voices", "shots"].contains(&args.stage.as_str()) || !args.limit_usd.is_finite() || args.limit_usd < 0.0 {
        return Err("Confirm the price first.".into());
    }
    let dir = crate::studio::studio(&app)?.project(&args.dir)?;
    let key = crate::ai_service::fal_key()?.ok_or("Add your fal.ai key first.")?;
    begin(&state, &dir)?;
    std::thread::spawn(move || {
        let shown = dir.display().to_string();
        let result = helper().and_then(|mut h| {
            let (more, secret) = if args.check { checking(&mut h) } else { (vec!["--ffmpeg".to_string(), crate::prefs::ffmpeg().to_string_lossy().into_owned()], None) };
            if args.stage == "shots" {
                // What the video AI makes the people's voices from.
                let v = view(&h, &dir)?;
                let only: Vec<String> = args.again.iter().chain(&args.only).cloned().collect();
                let work = app.path().app_cache_dir().map_err(|e| format!("No temporary folder: {e}"))?.join(format!("voices-{}", crate::render::unix_millis()));
                crate::drama_series::speak(&work, &dir, &crate::drama_series::missing_voices(&v, &only), v["drama"]["language"].as_str().unwrap_or("zh"))?;
                crate::drama_series::speak_lines(&work, &dir, &crate::drama_series::missing_speech(&v, &only))?;
            }
            let end = run(&h, &dir, &args, &more, &key, secret.as_deref(), &mut |v| {
                let mut v = v;
                v["dir"] = json!(shown);
                let _ = app.emit(PROGRESS_EVENT, v);
            })?;
            let v = view(&h, &dir)?;
            // A timeline that is there takes the new pictures and shots at once; the first one is
            // made when everything is there or the user asks for the sample.
            let whole = args.stage == "shots" && v["items"].as_array().into_iter().flatten().all(|i| i["state"] == "done");
            let (mut kept, built) = (false, args.stage != "cast" && (whole || v["timeline"] == json!(true)));
            if built {
                kept = build(&h, &crate::prefs::ffmpeg(), &dir)?;
                if let Ok(s) = crate::studio::studio(&app) {
                    let _ = s.touch_thumbnail(&dir);
                }
            }
            Ok((end, view(&h, &dir)?, kept, built))
        });
        *lock(&app.state::<DramaState>().running) = None;
        let payload = match result {
            Ok((end, v, kept, built)) => json!({"dir": shown, "ok": end["ok"], "cancelled": end["cancelled"], "problems": end["problems"], "error": end["halted"], "view": v, "keptEdits": kept, "built": built}),
            Err(e) => json!({"dir": shown, "ok": false, "cancelled": false, "problems": {}, "error": scrub(&e, Some(&key)), "view": null, "keptEdits": false}),
        };
        let _ = app.emit(FINISHED_EVENT, payload);
    });
    Ok(())
}

/// Notes that `dir` is being worked on; one drama at a time.
fn begin(state: &State<'_, DramaState>, dir: &Path) -> Result<(), String> {
    let mut running = lock(&state.running);
    if running.is_some() {
        return Err(BUSY.into());
    }
    *running = Some(dir.to_path_buf());
    Ok(())
}

/// Has the AI look at everything made that was not looked at yet. Events as of `drama_run`;
/// nothing goes to fal.ai. Called after the user saw the price.
#[tauri::command]
pub fn drama_check(app: AppHandle, state: State<'_, DramaState>, dir: String) -> Result<(), String> {
    if helper_key().is_none() {
        return Err(no_ai());
    }
    let dir = crate::studio::studio(&app)?.project(&dir)?;
    begin(&state, &dir)?;
    std::thread::spawn(move || {
        let shown = dir.display().to_string();
        let result = helper().and_then(|mut h| {
            let (more, secret) = checking(&mut h);
            let mut cmd = h.drama_checked_command("check", &dir);
            cmd.args(more);
            let end = follow(cmd, &h, &|s| scrub(s, secret.as_deref()), &mut |mut v| {
                v["dir"] = json!(shown);
                let _ = app.emit(PROGRESS_EVENT, v);
            })?;
            Ok((end, view(&h, &dir)?))
        });
        *lock(&app.state::<DramaState>().running) = None;
        let payload = match result {
            Ok((end, v)) => json!({"dir": shown, "ok": true, "cancelled": end["cancelled"], "problems": {}, "error": null, "view": v, "keptEdits": false, "checked": end["checked"], "wrong": end["wrong"]}),
            Err(e) => json!({"dir": shown, "ok": false, "cancelled": false, "problems": {}, "error": e, "view": null, "keptEdits": false}),
        };
        let _ = app.emit(FINISHED_EVENT, payload);
    });
    Ok(())
}

/// Runs `drama_shots.py run` and hands on its events; the last one is returned. `more`: the
/// arguments for looking at what is made (with `args.check`).
pub fn run(h: &LlmHelper, dir: &Path, args: &RunArgs, more: &[String], key: &str, ai_key: Option<&str>, on: &mut dyn FnMut(Value)) -> Result<Value, String> {
    let mut cmd = if args.check { h.drama_checked_command("run", dir) } else { h.drama_command("run", dir) };
    if args.check {
        cmd.arg("--check");
    }
    cmd.args(more);
    if !args.only.is_empty() {
        cmd.arg(format!("--only={}", args.only.join(",")));
    }
    cmd.args(["--stage", &args.stage, "--limit", &format!("{:.4}", args.limit_usd)]);
    if let Some(i) = &args.again {
        cmd.arg(format!("--again={i}"));
    }
    cmd.env("VIMMER_FAL_KEY", key);
    follow(cmd, h, &|s| scrub(&scrub(s, Some(key)), ai_key), on)
}

/// Runs `cmd` and hands on each event it prints; the last one is returned.
fn follow(mut cmd: std::process::Command, h: &LlmHelper, clean: &dyn Fn(&str) -> String, on: &mut dyn FnMut(Value)) -> Result<Value, String> {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    process::own_group(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| format!("{} does not run: {e}", h.python.display()))?;
    let mut err = child.stderr.take().expect("piped");
    let errors = std::thread::spawn(move || {
        let mut s = Vec::new();
        let _ = err.read_to_end(&mut s);
        s
    });
    let mut end = None;
    for line in BufReader::new(child.stdout.take().expect("piped")).lines() {
        let Ok(line) = line else { break };
        let Ok(v) = serde_json::from_str::<Value>(&clean(&line)) else { continue };
        if v["event"] == "end" {
            end = Some(v);
        } else {
            on(v);
        }
    }
    let _ = child.wait();
    let errors = errors.join().unwrap_or_default();
    let end = end.ok_or_else(|| clean(&format!("The storyboard helper broke off: {}", String::from_utf8_lossy(&errors).lines().last().unwrap_or("no output"))))?;
    match end["error"].as_str() {
        Some(e) => Err(e.to_string()),
        None => Ok(end),
    }
}

/// Stops writing, or asks the running job to stop: what was sent goes on at fal.ai and is picked
/// up the next time at no extra cost.
#[tauri::command]
pub fn drama_cancel(state: State<'_, DramaState>) -> bool {
    if let Some((_, flag)) = lock(&state.writing).as_ref() {
        flag.store(true, Ordering::Relaxed);
        return true;
    }
    match lock(&state.running).as_ref() {
        Some(dir) => std::fs::write(dir.join("drama/stop"), "").is_ok(),
        None => false,
    }
}

/// Writes the timeline from what is made by now.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Built {
    pub kept_edits: bool,
}

#[tauri::command]
pub async fn drama_build(app: AppHandle, dir: String) -> Result<Built, String> {
    let studio = crate::studio::studio(&app)?;
    blocking(move || {
        let dir = studio.project(&dir)?;
        let kept_edits = build(&helper()?, &crate::prefs::ffmpeg(), &dir)?;
        let _ = studio.touch_thumbnail(&dir);
        Ok(Built { kept_edits })
    })
    .await
}

#[cfg(test)]
#[path = "drama_tests.rs"]
pub(crate) mod tests;
