//! Many videos from one storyboard's work.
//!
//! - **Series**: the people, props and places of a storyboard, with their pictures and voices, kept
//!   in the app's data folder (`series/ID/`) for the next videos. A new video of the series gets
//!   them (`drama_shots.py take --series`): the same faces and voices, not paid for again.
//! - **Versions**: a storyboard in another shape or language, with a change in words, or one for
//!   each row of a table. Each is a project of its own, a copy whose `drama/source.json` names the
//!   first one (`versionOf`); what looks the same in it is made already.
//! - **Voices**: what a person's free voice sounds like, spoken on this computer into
//!   `drama/voices/`, from which the video AI makes the voice of the filmed shots.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager, State};
use vimmer_storyboard::generate::LlmHelper;

use crate::api_key::{helper_key, scrub};
use crate::drama::{ask, build, change_with, helper, no_ai, source_of, still, take, DramaState};
use crate::studio::{blocking, read_meta, write_atomic, write_meta, ProjectSummary, Studio};

// ---- Series -----------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Person {
    pub id: String,
    pub name: String,
    /// A small picture, as a data address; none while there is no picture of them.
    pub face: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Series {
    pub id: String,
    pub name: String,
    pub people: Vec<Person>,
    /// How many of the user's projects belong to it.
    pub episodes: usize,
    pub language: String,
    pub format: String,
    pub model: String,
}

fn series_root(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_data_dir().map_err(|e| format!("No data folder: {e}"))?.join("series"))
}

/// The folder of a series that is there. Ids are made here: nothing else is a folder's name.
pub fn series_dir(root: &Path, id: &str) -> Result<PathBuf, String> {
    let dir = root.join(id);
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') || !dir.join("series.json").is_file() {
        return Err("This series is not there any more. Choose another one, or none.".into());
    }
    Ok(dir)
}

fn read_json(file: &Path) -> Result<Value, String> {
    let s = std::fs::read_to_string(file).map_err(|e| format!("Could not read {}: {e}", file.display()))?;
    serde_json::from_str(&s).map_err(|e| format!("{} cannot be read: {e}", file.display()))
}

fn write_json(file: &Path, v: &Value) -> Result<(), String> {
    write_atomic(file, (serde_json::to_string_pretty(v).expect("serializes") + "\n").as_bytes())
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

/// The projects made as videos of a series, the oldest first; versions of one are not counted.
fn episodes(studio: &Studio, id: &str) -> Vec<ProjectSummary> {
    let mut out: Vec<ProjectSummary> = studio
        .list()
        .into_iter()
        .filter(|p| p.drama)
        .filter(|p| {
            let s = source_of(Path::new(&p.dir));
            s["series"] == json!(id) && s["versionOf"].is_null()
        })
        .collect();
    out.sort_by_key(|p| p.created_ms);
    out
}

/// All series, the one changed last first. One that cannot be read is left out.
pub fn list_series(studio: &Studio, root: &Path) -> Vec<Series> {
    let mut found: Vec<(std::time::SystemTime, Series)> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let id = e.file_name().to_string_lossy().into_owned();
            let dir = series_dir(root, &id).ok()?;
            let v = read_json(&dir.join("series.json")).ok()?;
            let people = v["characters"].as_array().into_iter().flatten().map(|c| Person { id: text(&c["id"]), name: text(&c["name"]), face: crate::drama_material::data_url(&dir.join("faces").join(format!("{}.jpg", text(&c["id"])))) }).collect();
            let at = dir.join("series.json").metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
            Some((at, Series { episodes: episodes(studio, &id).len(), id, name: text(&v["name"]), people, language: text(&v["language"]), format: text(&v["format"]), model: text(&v["model"]) }))
        })
        .collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    found.into_iter().map(|f| f.1).collect()
}

/// Keeps the people, props and places of the storyboard `dir` in a series: `id`, or a new one
/// called `name`. The project belongs to it from then on.
pub fn keep(h: &LlmHelper, ffmpeg: &Path, root: &Path, dir: &Path, id: Option<&str>, name: &str) -> Result<String, String> {
    let (id, folder, new) = match id {
        Some(id) => (id.to_string(), series_dir(root, id)?, false),
        None => {
            let name: String = name.trim().chars().take(40).collect();
            if name.is_empty() {
                return Err("Give the series a name.".into());
            }
            let id = format!("s{}", crate::render::unix_millis());
            let folder = root.join(&id);
            std::fs::create_dir_all(&folder).map_err(|e| format!("Could not make the folder {}: {e}", folder.display()))?;
            write_json(&folder.join("series.json"), &json!({"name": name, "jobs": {}}))?;
            (id, folder, true)
        }
    };
    let shown = folder.to_string_lossy().into_owned();
    let kept = match ask(h, "keep", dir, &["--series", &shown], None) {
        Ok(mut v) => v["series"].take(),
        Err(e) => {
            if new {
                // Made a moment ago, with nothing in it.
                let _ = std::fs::remove_dir_all(&folder);
            }
            return Err(e);
        }
    };
    let faces = folder.join("faces");
    let _ = std::fs::create_dir_all(&faces);
    for c in kept["characters"].as_array().into_iter().flatten() {
        let id = text(&c["id"]);
        let small = faces.join(format!("{id}.jpg"));
        // Without its small picture the person is shown by name.
        match kept["jobs"][format!("character-{id}")]["file"].as_str() {
            Some(f) => _ = crate::drama_material::frame(ffmpeg, &folder.join("files").join(f), None, &small, 160, &vimmer_media::Limits::none()),
            None => _ = std::fs::remove_file(&small),
        }
    }
    let mut source = source_of(dir);
    if !source.is_object() {
        source = json!({});
    }
    source["series"] = json!(id);
    write_json(&dir.join("drama/source.json"), &source)?;
    Ok(id)
}

/// What the AI is told of a series: who and what is in it, and its last videos in short.
pub fn told(studio: &Studio, root: &Path, id: &str) -> Result<Value, String> {
    let v = read_json(&series_dir(root, id)?.join("series.json"))?;
    let all = episodes(studio, id);
    let last: Vec<Value> = all[all.len().saturating_sub(5)..]
        .iter()
        .filter_map(|p| {
            let d = read_json(&Path::new(&p.dir).join("drama/drama.json")).ok()?;
            let said: Vec<String> = d["shots"].as_array()?.iter().map(|s| text(if text(&s["line"]).is_empty() { &s["about"] } else { &s["line"] })).filter(|s| !s.is_empty()).collect();
            Some(json!({"title": d["title"], "text": said.join(" ").chars().take(600).collect::<String>()}))
        })
        .collect();
    Ok(json!({"name": v["name"], "characters": v["characters"], "props": v["props"], "places": v["places"], "episodes": last}))
}

/// The folder of the series and what the AI is told of it; nothing for no series.
pub fn for_writing(app: &AppHandle, id: &str) -> Result<Option<(PathBuf, Value)>, String> {
    if id.is_empty() {
        return Ok(None);
    }
    let root = series_root(app)?;
    Ok(Some((series_dir(&root, id)?, told(&crate::studio::studio(app)?, &root, id)?)))
}

#[tauri::command]
pub async fn drama_series(app: AppHandle) -> Result<Vec<Series>, String> {
    let (studio, root) = (crate::studio::studio(&app)?, series_root(&app)?);
    blocking(move || Ok(list_series(&studio, &root))).await
}

/// `id`: the series the storyboard's people go into; none: a new one called `name`.
#[tauri::command]
pub async fn drama_series_keep(app: AppHandle, state: State<'_, DramaState>, dir: String, id: Option<String>, name: String) -> Result<Vec<Series>, String> {
    let (studio, root, dir) = (crate::studio::studio(&app)?, series_root(&app)?, still(&app, &state, &dir)?);
    blocking(move || {
        keep(&helper()?, &crate::prefs::ffmpeg(), &root, &dir, id.as_deref(), &name)?;
        Ok(list_series(&studio, &root))
    })
    .await
}

/// Moves a series to the Trash. Its videos stay.
#[tauri::command]
pub async fn drama_series_remove(app: AppHandle, id: String) -> Result<Vec<Series>, String> {
    let (studio, root) = (crate::studio::studio(&app)?, series_root(&app)?);
    blocking(move || {
        (studio.trash)(&series_dir(&root, &id)?)?;
        Ok(list_series(&studio, &root))
    })
    .await
}

// ---- Versions ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    pub dir: String,
    pub name: String,
    /// What is different in it ("Wide", "Japanese", a row's name); empty for the first one.
    pub what: String,
    pub orientation: String,
    pub duration_ms: u64,
}

/// All versions of the storyboard `dir`, itself among them, the first one first.
pub fn versions(studio: &Studio, dir: &Path) -> Result<Vec<Version>, String> {
    let first = source_of(dir)["versionOf"].as_str().map(String::from).map_or_else(|| read_meta(dir).map(|m| m.id), Ok)?;
    let mut found: Vec<(bool, u64, Version)> = studio
        .list()
        .into_iter()
        .filter(|p| p.drama)
        .filter_map(|p| {
            let at = Path::new(&p.dir);
            let s = source_of(at);
            let mine = s["versionOf"] == json!(first);
            let is_first = !mine && read_meta(at).is_ok_and(|m| m.id == first);
            (mine || is_first).then(|| (mine, p.created_ms, Version { what: text(&s["version"]), dir: p.dir, name: p.name, orientation: p.orientation, duration_ms: p.duration_ms }))
        })
        .collect();
    found.sort_by_key(|f| (f.0, f.1));
    Ok(found.into_iter().map(|f| f.2).collect())
}

/// A copy of the storyboard `dir` made another version as `want` says ("version" of
/// `drama_shots.py`). `then`: what else is done with the copy before its video is put together. A
/// copy that did not become a version is not left behind.
pub fn version(h: &LlmHelper, ffmpeg: &Path, studio: &Studio, dir: &Path, what: &str, want: &Value, then: &dyn Fn(&Path) -> Result<(), String>) -> Result<ProjectSummary, String> {
    let meta = read_meta(dir)?;
    let mut source = source_of(dir);
    if !source.is_object() {
        source = json!({});
    }
    let what: String = what.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(40).collect();
    // "Shop – Wide", also when it is made from "Shop – Japanese".
    let base = source["version"].as_str().and_then(|v| meta.name.strip_suffix(&format!(" – {v}"))).unwrap_or(&meta.name);
    let copy = studio.duplicate_as(&dir.display().to_string(), &format!("{base} – {what}"))?;
    let at = PathBuf::from(&copy.dir);
    let work = || -> Result<ProjectSummary, String> {
        if source["versionOf"].is_null() {
            source["versionOf"] = json!(meta.id);
        }
        source["version"] = json!(what);
        if want["format"].is_null() || want.as_object().is_some_and(|w| w.len() > 1) {
            // Its words are not the user's script any more.
            source["follow"] = json!(false);
        }
        write_json(&at.join("drama/source.json"), &source)?;
        ask(h, "version", &at, &[], Some(&want.to_string()))?;
        then(&at)?;
        let drama = read_json(&at.join("drama/drama.json"))?;
        let mut m = read_meta(&at)?;
        m.lang = drama["language"].as_str().map(String::from);
        if let Some(f) = drama["format"].as_str() {
            m.orientation = f.into();
        }
        write_meta(&at, &m)?;
        // The video is made when the first one has one: the user's own edits are in the copy.
        if at.join("drama/built.json").is_file() {
            build(h, ffmpeg, &at)?;
        }
        studio.touch_thumbnail(&at)
    };
    let mut work = work;
    work().inspect_err(|_| {
        let _ = std::fs::remove_dir_all(&at);
    })
}

#[tauri::command]
pub async fn drama_versions(app: AppHandle, dir: String) -> Result<Vec<Version>, String> {
    let studio = crate::studio::studio(&app)?;
    blocking(move || versions(&studio, &studio.project(&dir)?)).await
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionArgs {
    pub dir: String,
    /// What is different, for its name.
    pub what: String,
    /// Another shape: `portrait` or `landscape`.
    #[serde(default)]
    pub format: Option<String>,
    /// Another language; the AI translates.
    #[serde(default)]
    pub language: Option<String>,
    /// What the AI changes in it, in words.
    #[serde(default)]
    pub change: Option<String>,
}

fn translate(language: &str) -> String {
    let l = match language {
        "ja" => "Japanese",
        "en" => "English",
        _ => "Chinese",
    };
    format!("Make this the {l} version: say the title, every line, every title on a picture, the large words, the points and the `texts` of animated shots in natural spoken {l}, as somebody from there would, not word for word. The line of an animated shot keeps its number of sentences and, where it can, of commas; its `texts` stay as short as they are, with their *stars* around the same thought. A line must fit the seconds of its shot. Names stay recognisable; prices, dates, numbers and brand names stay as they are. Words in quotation marks in a `picture` that are to be read on it are translated too; nothing else in the pictures changes. Keep every shot, its kind, its order and who speaks. Write each person's `name`, and every `about`, in {l}.")
}

/// Makes a version. With a language or a change the AI is asked: called after the user saw the
/// price of a change.
#[tauri::command]
pub async fn drama_version(app: AppHandle, state: State<'_, DramaState>, args: VersionArgs) -> Result<ProjectSummary, String> {
    let studio = crate::studio::studio(&app)?;
    let dir = still(&app, &state, &args.dir)?;
    let mut wish = Vec::new();
    wish.extend(args.language.as_deref().map(translate));
    wish.extend(args.change.clone().filter(|c| !c.trim().is_empty()));
    if wish.is_empty() && args.format.is_none() {
        return Err("Say what is different in it.".into());
    }
    let flag = Arc::new(AtomicBool::new(false));
    if !wish.is_empty() {
        state.write_begins(&dir, &flag)?;
    }
    let asks = !wish.is_empty();
    let result = blocking(move || {
        let mut h = helper()?;
        let work = std::env::temp_dir().join(format!("vimmer-version-{}-{}", std::process::id(), crate::render::unix_millis()));
        let key = if asks { Some(helper_key().ok_or_else(no_ai)?) } else { None };
        if let Some(key) = &key {
            crate::api_key::prepare_helper(key, &mut h);
            std::fs::create_dir_all(&work).map_err(|e| format!("Could not make the folder {}: {e}", work.display()))?;
        }
        let mut want = serde_json::Map::new();
        want.extend(args.format.clone().map(|f| ("format".to_string(), json!(f))));
        want.extend(args.language.clone().map(|l| ("language".to_string(), json!(l))));
        if asks {
            want.insert("ai".into(), json!(true));
        }
        let then = |at: &Path| -> Result<(), String> {
            if !asks {
                return Ok(());
            }
            let v = change_with(&h, at, &wish.join("\n"), &work.join("request.json"), flag.clone())?;
            let word = |k: &str| text(&v["drama"][k]);
            take(&h, at, &v["drama"].to_string(), &word("language"), &word("model"))?;
            // A new version starts here: there is nothing before it to go back to.
            let _ = std::fs::remove_dir_all(at.join("drama/earlier"));
            Ok(())
        };
        let r = version(&h, &crate::prefs::ffmpeg(), &studio, &dir, &args.what, &Value::Object(want), &then);
        let _ = std::fs::remove_dir_all(&work);
        r.map_err(|e| match &key {
            Some(k) => scrub(&e, k.secret()),
            None => e,
        })
    })
    .await;
    if asks {
        state.write_ends();
    }
    result
}

/// The columns' names and the rows of a table file.
fn table(file: &Path) -> Result<(Vec<String>, Vec<Vec<String>>), String> {
    let grid = crate::drama_material::grid(file)?;
    let mut rows = grid.into_iter();
    let names = rows.next().unwrap_or_default();
    let wide = names.len();
    let rows: Vec<Vec<String>> = rows.map(|mut r| (r.resize(wide, String::new()), r).1).collect();
    if rows.is_empty() {
        return Err("The table needs a first line with the names of its columns, and a line for each video.".into());
    }
    if rows.len() > MAX_ROWS {
        return Err(format!("The table has {} rows. At most {MAX_ROWS} at once: split it.", rows.len()));
    }
    Ok((names, rows))
}

const MAX_ROWS: usize = 100;

/// What a video for each row of `file` would be: which words each column replaces, and each row's
/// name and price. Nothing is saved or sent.
pub fn rows(h: &LlmHelper, dir: &Path, file: &Path, find: Option<&[String]>) -> Result<Value, String> {
    let (names, rows) = table(file)?;
    ask(h, "rows", dir, &[], Some(&json!({"names": names, "rows": rows, "find": find}).to_string()))
}

/// Makes the videos of the rows `which`. Each that cannot be made says why; the others go on.
pub fn make_rows(h: &LlmHelper, ffmpeg: &Path, studio: &Studio, dir: &Path, file: &Path, find: &[String], which: &[usize]) -> Result<Vec<Value>, String> {
    let (_, table) = table(file)?;
    let plan = rows(h, dir, file, Some(find))?;
    Ok(which
        .iter()
        .filter_map(|&n| Some((n, table.get(n)?)))
        .map(|(n, row)| {
            let pairs: Vec<(&String, &String)> = find.iter().zip(row).filter(|(f, _)| !f.trim().is_empty()).collect();
            let what = plan["rows"][n]["title"].as_str().filter(|t| !t.is_empty()).unwrap_or("Row");
            match version(h, ffmpeg, studio, dir, what, &json!({"replace": pairs}), &|_| Ok(())) {
                Ok(p) => json!({"row": n, "dir": p.dir, "name": p.name}),
                Err(e) => json!({"row": n, "error": e}),
            }
        })
        .collect())
}

#[tauri::command]
pub async fn drama_rows(app: AppHandle, dir: String, file: String, find: Option<Vec<String>>) -> Result<Value, String> {
    let dir = crate::studio::studio(&app)?.project(&dir)?;
    blocking(move || rows(&helper()?, &dir, Path::new(&file), find.as_deref())).await
}

#[tauri::command]
pub async fn drama_rows_make(app: AppHandle, state: State<'_, DramaState>, dir: String, file: String, find: Vec<String>, rows: Vec<usize>) -> Result<Vec<Value>, String> {
    let studio = crate::studio::studio(&app)?;
    let dir = still(&app, &state, &dir)?;
    blocking(move || make_rows(&helper()?, &crate::prefs::ffmpeg(), &studio, &dir, Path::new(&file), &find, &rows)).await
}

// ---- Voices -----------------------------------------------------------------------------------------

/// What a voice says for its sample: about eight seconds (at least five are needed).
fn passage(language: &str) -> &'static str {
    match language {
        "en" => "Hello, it is so good to see you again. The weather is lovely today, so let us go for a walk together and talk about everything that has happened lately.",
        "ja" => "こんにちは、またお会いできてうれしいです。今日はとてもいい天気ですから、一緒に散歩をしながら、最近の出来事についてゆっくり話しましょう。",
        _ => "你好，很高兴又见到你。今天天气真不错，我们一起出去走一走，慢慢聊一聊最近发生的那些事情吧。",
    }
}

/// The voices a run of the shots still has to have made: of `only` these shots, or of all.
pub fn missing_voices(v: &Value, only: &[String]) -> Vec<String> {
    let items = || v["items"].as_array().into_iter().flatten();
    let needed: Vec<&str> = items().filter(|i| only.iter().any(|o| i["id"] == json!(o))).flat_map(|i| i["voices"].as_array().into_iter().flatten().filter_map(Value::as_str)).collect();
    let mut out: Vec<String> = items()
        .filter(|i| i["kind"] == "voice" && i["state"] != "done" && (only.is_empty() || only.iter().any(|o| i["id"] == json!(o)) || needed.contains(&i["id"].as_str().unwrap_or(""))))
        .filter_map(|i| i["sample"].as_str().or(v["drama"]["characters"].as_array()?.iter().find(|c| c["id"] == i["of"])?["voice"].as_str()).map(String::from))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// What presenters say in the shots `only` names (none: in all) and is not recorded yet: the
/// recording's name, the voice and the words.
pub fn missing_speech(v: &Value, only: &[String]) -> Vec<(String, String, String)> {
    let mut out: Vec<(String, String, String)> = v["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|i| i["state"] != "done" && i["speech"]["there"] == json!(false) && (only.is_empty() || only.iter().any(|o| i["id"] == json!(o))))
        .filter_map(|i| Some((i["speech"]["name"].as_str()?.into(), i["speech"]["voice"].as_str()?.into(), i["speech"]["line"].as_str()?.into())))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Speaks what presenters say. Free, on this computer; as `speak`.
pub fn speak_lines(work: &Path, dir: &Path, lines: &[(String, String, String)]) -> Result<(), String> {
    lines.iter().try_for_each(|(name, voice, line)| record(work, &dir.join("drama/speech").join(name), voice, line))
}

/// Speaks the samples of `voices` that are not there yet. Free, on this computer. `work`: a scratch
/// folder, which is removed.
pub fn speak(work: &Path, dir: &Path, voices: &[String], language: &str) -> Result<(), String> {
    voices.iter().try_for_each(|voice| record(work, &dir.join(format!("drama/voices/{voice}.wav")), voice, passage(language)))
}

/// Has `voice` say `words` into the file `to`, when that is not there yet.
fn record(work: &Path, to: &Path, voice: &str, words: &str) -> Result<(), String> {
    if to.is_file() {
        return Ok(());
    }
    let timeline = json!({"fps": 30, "resolution": {"width": 1080, "height": 1920}, "subtitles": [], "scenes": [{"id": "voice", "duration_ms": 9000, "text": words, "narration": {"voice": voice}}]});
    let r = tauri::async_runtime::block_on(crate::narration::listen_with(crate::narration::ListenArgs { timeline_json: timeline.to_string(), scene_ids: None, tts: Some("kokoro".into()), allow_paid_voices: None, project_dir: None }, work.to_path_buf()));
    let made = r["clips"][0]["source"].as_str().ok_or_else(|| format!("The voice {voice} could not be spoken: {}", r["error"].as_str().unwrap_or("no sound")))?;
    if let Some(folder) = to.parent() {
        std::fs::create_dir_all(folder).map_err(|e| format!("Could not make the folder {}: {e}", folder.display()))?;
    }
    let from = crate::render::default_remotion_dir().join("public").join(made);
    // Under its name only when it is whole.
    let part = to.with_extension("part");
    std::fs::copy(&from, &part).and_then(|_| std::fs::rename(&part, to)).map_err(|e| format!("Could not keep the voice {voice}: {e}"))
}

#[cfg(test)]
#[path = "drama_series_tests.rs"]
mod tests;
