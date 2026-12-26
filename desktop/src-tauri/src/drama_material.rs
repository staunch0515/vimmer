//! What goes into the box a video starts from, beside its text: the user's own pictures and clips,
//! web pages, tables, and a finished video to learn from.
//!
//! Two steps. [`drama_material_look`] says at once what a file or an address is (a small picture,
//! its size, what was found in it) and reads a web page into the app's cache; nothing is sent
//! anywhere. [`prepare`], when the video is planned, copies the pictures and clips into the
//! project, recognises what is said in the clips (on this computer), makes the small frames the
//! AI looks at (`drama/files/`) and lists it all in `drama/files.json`; the texts of pages and
//! tables go to the AI beside the user's own.

use std::path::{Path, PathBuf};

use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
use vimmer_media::{Limits, MediaError};
use vimmer_storyboard::product_fetch;

use crate::studio::{blocking, Studio};

/// One thing in the box.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Material {
    /// `image`, `video`, `table` or `page`.
    pub kind: String,
    /// The file, or the page's address.
    pub source: String,
    pub name: String,
    /// A finished video: how it is built is learned, its pictures are not used.
    #[serde(default)]
    pub learn: bool,
}

/// What was found in it.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Looked {
    /// As of [`Material`], or `text`: its text goes into the box.
    pub kind: &'static str,
    pub source: String,
    pub name: String,
    pub seconds: Option<f64>,
    /// A small picture of it, as a data address.
    pub thumb: Option<String>,
    /// What to say of it ("12 rows").
    pub note: String,
    pub text: Option<String>,
    /// About how many tokens it is for the AI.
    pub tokens: u32,
}

pub const MAX_FILES: usize = 24;
/// Pictures the AI looks at, of all files together (a clip has several), and their long side.
const MAX_FRAMES: usize = 40;
const FRAME_EDGE: u32 = 512;
const FRAME_TOKENS: u32 = 350;
const MAX_PAGE_PICTURES: usize = 10;
const MAX_PAGE_CHARS: usize = 12_000;
const MAX_TABLE_CHARS: usize = 8_000;
/// Of all pages and tables together (`MAX_TEXTS_CHARS` in write_drama.py).
const MAX_TEXTS_CHARS: usize = 39_000;
const TABLES: [&str; 6] = ["csv", "tsv", "xlsx", "xlsm", "xls", "ods"];

fn ext(p: &Path) -> String {
    p.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase()
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn cut(s: &str, most: usize) -> String {
    match s.char_indices().nth(most) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

/// At most a token per character of Chinese or Japanese, about a quarter for others.
fn text_tokens(s: &str) -> u32 {
    let wide = s.chars().filter(|c| *c as u32 > 0x2e80).count();
    (wide + (s.chars().count() - wide) / 3) as u32
}

pub fn is_address(s: &str) -> bool {
    s.starts_with("https://") || s.starts_with("http://")
}

/// A frame of a clip (or the picture itself) as a small JPEG.
pub(crate) fn frame(ffmpeg: &Path, src: &Path, at_ms: Option<u64>, dst: &Path, edge: u32, limits: &Limits) -> Result<(), String> {
    let mut cmd = std::process::Command::new(ffmpeg);
    cmd.args(vimmer_media::frame_args(src, at_ms, dst, edge));
    let out = vimmer_media::process::run_limited(cmd, limits).map_err(|e| match e {
        MediaError::Cancelled => STOPPED.to_string(),
        e => e.to_string(),
    })?;
    if dst.metadata().is_ok_and(|m| m.len() > 0) {
        return Ok(());
    }
    Err(format!("{} could not be read: {}", file_name(src), String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("no picture")))
}

pub const STOPPED: &str = "Stopped.";

/// A phone's HEIC picture as a JPEG in `folder`; other files as they are.
fn readable(src: &Path, folder: &Path) -> Result<PathBuf, String> {
    if !["heic", "heif"].contains(&ext(src).as_str()) {
        return Ok(src.to_path_buf());
    }
    let why = || format!("{} is a HEIC picture. Save it as JPEG first.", file_name(src));
    if !cfg!(target_os = "macos") {
        return Err(why());
    }
    std::fs::create_dir_all(folder).map_err(|e| format!("Could not make the folder {}: {e}", folder.display()))?;
    let dst = folder.join(src.file_stem().unwrap_or_default()).with_extension("jpg");
    let done = std::process::Command::new("/usr/bin/sips").args(["-s", "format", "jpeg", "-s", "formatOptions", "88"]).arg(src).arg("--out").arg(&dst).output();
    match done {
        Ok(o) if o.status.success() && dst.is_file() => Ok(dst),
        _ => Err(why()),
    }
}

/// `image`, `video`, … of a file the box takes.
pub(crate) fn kind(p: &Path) -> Option<&'static str> {
    let e = ext(p);
    match e.as_str() {
        "heic" | "heif" => Some("image"),
        "txt" | "md" => Some("text"),
        e if TABLES.contains(&e) => Some("table"),
        _ if vimmer_media::needs_mp4_conversion(p) => Some("video"),
        _ => vimmer_media::kind_of(p).filter(|k| ["image", "video"].contains(k)),
    }
}

/// The lines of a table that are not empty, each cell on one line.
pub fn grid(file: &Path) -> Result<Vec<Vec<String>>, String> {
    let grid = vimmer_storyboard::recipe_read::table_grid(None, file).map_err(|e| {
        if e.contains("UTF-8") {
            format!("{} is not saved as UTF-8. Save it as .xlsx in your spreadsheet app and add that.", file_name(file))
        } else {
            e
        }
    })?;
    Ok(grid.iter().filter(|r| r.iter().any(|c| !c.trim().is_empty())).map(|r| r.iter().map(|c| c.trim().replace(['\n', '\r'], " ")).collect()).collect())
}

/// A table as text: the names of its columns, then a line for each row.
pub fn table_text(file: &Path) -> Result<(String, usize), String> {
    let rows: Vec<String> = grid(file)?.iter().map(|r| r.join(" | ").trim_end_matches([' ', '|']).to_string()).collect();
    if rows.is_empty() {
        return Err(format!("{} is empty.", file_name(file)));
    }
    Ok((cut(&rows.join("\n"), MAX_TABLE_CHARS), rows.len().saturating_sub(1)))
}

/// What a page read into `folder` says, and its pictures and clips there.
fn page_read(folder: &Path) -> Option<(String, String, Vec<(PathBuf, String)>)> {
    let doc: Value = serde_json::from_str(&std::fs::read_to_string(folder.join("product.json")).ok()?).ok()?;
    let title = doc["page"]["title"].as_str().unwrap_or("").trim().to_string();
    let text = if doc["product"]["price"].is_number() {
        vimmer_storyboard::product_video::material(&doc)
    } else {
        format!("{title}\n{}", doc["page"]["text"].as_str().unwrap_or("").trim())
    };
    let list = |k: &str| doc[k].as_array().cloned().unwrap_or_default();
    // The page's illustrations beside its photos, not after them: many photos leave them out.
    let (drawings, photos): (Vec<Value>, Vec<Value>) = list("pictures").into_iter().partition(|p| p["from"] == "drawing");
    let files = photos
        .iter()
        .take(MAX_PAGE_PICTURES)
        .chain(drawings.iter())
        .chain(list("clips").iter())
        .filter_map(|p| {
            let f = folder.join(p["file"].as_str()?);
            f.is_file().then(|| (f, p["alt"].as_str().unwrap_or("").trim().to_string()))
        })
        .collect();
    Some((title, cut(text.trim(), MAX_PAGE_CHARS), files))
}

fn pages(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_cache_dir().map_err(|e| format!("No folder for web pages: {e}"))?.join("pages"))
}

/// Reads the page into the cache, or takes what is there (`again`: never).
fn page(store: &Path, url: &str, again: bool, cancelled: &dyn Fn() -> bool) -> Result<(String, String, Vec<(PathBuf, String)>), String> {
    let folder = store.join(product_fetch::folder_name(url));
    if !again {
        if let Some(p) = page_read(&folder) {
            return Ok(p);
        }
    }
    let opts = product_fetch::ImportOptions { min_side: 400, max_pictures: MAX_PAGE_PICTURES, max_clips: 2, ..Default::default() };
    product_fetch::import(url, &folder, &opts, &crate::recipes::tools(), &mut |_| (), cancelled)?;
    page_read(&folder).ok_or_else(|| "The page has nothing to read.".into())
}

pub(crate) fn data_url(jpeg: &Path) -> Option<String> {
    let bytes = std::fs::read(jpeg).ok()?;
    Some(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

fn minutes(s: f64) -> String {
    let s = s.round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// Looks at a file. `scratch`: an own folder, removed by the caller.
pub fn look_at_file(ffmpeg: &Path, file: &Path, scratch: &Path) -> Result<Looked, String> {
    let name = file_name(file);
    if !file.is_file() {
        return Err(format!("{name} is not there any more."));
    }
    let kind = kind(file).ok_or_else(|| match vimmer_media::kind_of(file) {
        Some("audio") => format!("{name}: music and sound are added on the Timeline, once the video is planned."),
        _ => format!("{name}: Vimmer cannot use this kind of file here."),
    })?;
    let mut out = Looked { kind, source: file.display().to_string(), name: name.clone(), ..Default::default() };
    match kind {
        "text" => {
            let text = std::fs::read_to_string(file).map_err(|_| format!("{name} is not a plain text file in UTF-8."))?;
            out.tokens = text_tokens(&text);
            out.text = Some(text);
        }
        "table" => {
            let (text, rows) = table_text(file)?;
            out.note = format!("{rows} {}", if rows == 1 { "row" } else { "rows" });
            out.tokens = text_tokens(&text);
        }
        _ => {
            std::fs::create_dir_all(scratch).map_err(|e| format!("Could not make the folder {}: {e}", scratch.display()))?;
            let src = readable(file, scratch)?;
            let mut at = None;
            out.tokens = FRAME_TOKENS;
            if kind == "video" {
                let info = vimmer_media::probe_video(ffmpeg, &src).map_err(|_| format!("{name} is not a video that can be read."))?;
                out.seconds = Some(info.duration_ms as f64 / 1000.0);
                out.note = minutes(info.duration_ms as f64 / 1000.0);
                out.tokens = FRAME_TOKENS * clip_frames(info.duration_ms) + if info.has_audio { (info.duration_ms / 250).min(6000) as u32 } else { 0 };
                at = Some(info.duration_ms / 3);
            }
            let thumb = scratch.join("thumb.jpg");
            frame(ffmpeg, &src, at, &thumb, 160, &Limits::none())?;
            out.thumb = data_url(&thumb);
        }
    }
    Ok(out)
}

fn clip_frames(duration_ms: u64) -> u32 {
    (2 + duration_ms / 6000).min(8) as u32
}

/// What a file or a web address in the box is. A page is read into the cache; nothing goes to the AI.
#[tauri::command]
pub async fn drama_material_look(app: AppHandle, source: String) -> Result<Looked, String> {
    let store = pages(&app)?;
    blocking(move || {
        let source = source.trim();
        let ffmpeg = crate::prefs::ffmpeg();
        let scratch = std::env::temp_dir().join(format!("vimmer-look-{}-{}", std::process::id(), crate::render::unix_millis()));
        // Several files are looked at at once.
        let scratch = scratch.join(product_fetch::folder_name(source));
        let result = if is_address(source) {
            page(&store, source, true, &|| false).map(|(title, text, files)| {
                let thumb = scratch.join("thumb.jpg");
                let made = std::fs::create_dir_all(&scratch).is_ok() && files.first().is_some_and(|(f, _)| frame(&ffmpeg, f, None, &thumb, 160, &Limits::none()).is_ok());
                let host = source.split("://").nth(1).unwrap_or(source).split('/').next().unwrap_or(source);
                Looked {
                    kind: "page",
                    source: source.into(),
                    name: if title.is_empty() { host.into() } else { cut(&title, 60) },
                    seconds: None,
                    thumb: made.then(|| data_url(&thumb)).flatten(),
                    note: match files.len() {
                        0 => "its text".into(),
                        1 => "its text, 1 picture".into(),
                        n => format!("its text, {n} pictures"),
                    },
                    text: None,
                    tokens: text_tokens(&text) + files.len() as u32 * FRAME_TOKENS,
                }
            })
        } else {
            look_at_file(&ffmpeg, Path::new(source), &scratch)
        };
        let _ = std::fs::remove_dir_all(&scratch);
        result
    })
    .await
}

/// What the AI gets beside the user's text.
#[derive(Debug, Default, PartialEq)]
pub struct Prepared {
    /// As in `drama/files.json`.
    pub files: Vec<Value>,
    /// `{name, text}` of pages and tables.
    pub texts: Vec<Value>,
    /// `{name, text, image}` of finished videos to learn from.
    pub learn: Vec<Value>,
}

/// How a finished video is built, for the AI: what is seen and heard shot by shot.
pub fn build_of(b: &vimmer_media::breakdown::Breakdown) -> String {
    let s = |ms: u64| format!("{:.1}", ms as f64 / 1000.0);
    let mut out = vec![format!("{} seconds, {} shots, {}.{}{}", s(b.video.duration_ms), b.shots.len(), b.video.orientation, if b.music.detected { " Music with a beat." } else { "" }, if b.speech.available && b.speech.text.trim().is_empty() { " Nobody speaks." } else { "" })];
    for x in b.shots.iter().take(80) {
        let text: Vec<String> = x.text.iter().filter(|t| !matches!(t.kind, vimmer_media::breakdown::text::TextKind::Watermark | vimmer_media::breakdown::text::TextKind::Caption)).take(4).map(|t| format!("\u{201c}{}\u{201d}", cut(t.text.trim(), 40))).collect();
        let mut line = format!("{}. {} s", x.index, s(x.duration_ms));
        if !text.is_empty() {
            line += &format!("; on screen: {}", text.join(", "));
        }
        if !x.speech.text.trim().is_empty() {
            line += &format!("; said: {}", cut(x.speech.text.trim(), 80));
        }
        out.push(line);
    }
    out.join("\n")
}

/// Everything [`prepare`] needs from the app.
pub struct Kitchen<'a> {
    pub studio: &'a Studio,
    pub ffmpeg: PathBuf,
    /// Where pages are kept ([`drama_material_look`]).
    pub pages: PathBuf,
    pub work: PathBuf,
    pub limits: Limits,
    /// The breakdown of a finished video and its folder.
    pub learn: &'a dyn Fn(&Path) -> Result<(vimmer_media::breakdown::Breakdown, PathBuf), String>,
    /// What is said in a file of the project (its id): sentences with their times, ms.
    pub said: &'a dyn Fn(&str) -> Vec<(u64, u64, String)>,
    pub say: &'a dyn Fn(String),
}

/// Makes the materials ready for the AI, in the project `dir`. `more`: the files given before stay
/// (`files` has them all then).
pub fn prepare(k: &Kitchen, dir: &Path, materials: &[Material], more: bool) -> Result<Prepared, String> {
    let stop = || k.limits.cancelled.as_ref()();
    let list = dir.join("drama/files.json");
    let mut out = Prepared::default();
    if more {
        out.files = std::fs::read_to_string(&list).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    }
    // (file, its name for the user, what the page says it is; None: the user's own)
    let mut sources: Vec<(PathBuf, String, Option<String>)> = Vec::new();
    for m in materials {
        if stop() {
            return Err(STOPPED.into());
        }
        let file = Path::new(&m.source);
        match m.kind.as_str() {
            "page" => {
                (k.say)(format!("Reading {}…", m.name));
                let (_, text, files) = page(&k.pages, &m.source, false, &stop).map_err(|e| format!("{}: {e}", m.name))?;
                out.texts.push(json!({"name": m.source, "text": text}));
                sources.extend(files.into_iter().map(|(f, alt)| {
                    let name = if alt.is_empty() { file_name(&f) } else { cut(&alt, 60) };
                    (f, name, Some(alt))
                }));
            }
            _ if !file.is_file() => return Err(format!("{} is not there any more. Take it out, or add it again.", m.name)),
            "table" => out.texts.push(json!({"name": m.name, "text": table_text(file)?.0})),
            "video" if m.learn => {
                (k.say)(format!("Seeing how {} is built…", m.name));
                let (b, folder) = (k.learn)(file)?;
                let sheet = folder.join("sheet.jpg");
                let small = k.work.join(format!("learn-{}.jpg", out.learn.len() + 1));
                std::fs::create_dir_all(&k.work).map_err(|e| format!("Could not make the folder {}: {e}", k.work.display()))?;
                let image = frame(&k.ffmpeg, &sheet, None, &small, 1400, &k.limits).is_ok().then(|| small.display().to_string());
                out.learn.push(json!({"name": m.name, "text": build_of(&b), "image": image}));
            }
            _ => sources.push((file.to_path_buf(), m.name.clone(), None)),
        }
    }
    let length = |t: &Value| t["text"].as_str().unwrap_or("").chars().count();
    if out.texts.iter().map(length).sum::<usize>() > MAX_TEXTS_CHARS {
        let each = MAX_TEXTS_CHARS / out.texts.len();
        for t in &mut out.texts {
            t["text"] = json!(cut(t["text"].as_str().unwrap_or(""), each - 1));
        }
    }
    let frames = dir.join("drama/files");
    if !more {
        let _ = std::fs::remove_file(&list);
    }
    if sources.is_empty() {
        return Ok(out);
    }
    std::fs::create_dir_all(&frames).map_err(|e| format!("Could not make the folder {}: {e}", frames.display()))?;
    let clips = sources.iter().filter(|s| kind(&s.0) == Some("video")).count();
    let each = if clips == 0 { 0 } else { ((MAX_FRAMES.saturating_sub(sources.len() - clips)) / clips).clamp(2, 8) as u32 };
    let total = sources.len();
    for (n, (src, name, about)) in sources.into_iter().take(MAX_FILES + MAX_PAGE_PICTURES).enumerate() {
        if stop() {
            return Err(STOPPED.into());
        }
        (k.say)(if total == 1 { "Looking at your file…".into() } else { format!("Looking at your files: {} of {total}…", n + 1) });
        let src = readable(&src, &k.work)?;
        let got = k.studio.import_assets(&dir.display().to_string(), &[src.display().to_string()])?;
        let Some(asset) = got.into_iter().next() else { continue };
        // The same picture twice.
        if out.files.iter().any(|f| f["file"] == json!(asset.path)) {
            continue;
        }
        let (id, file) = (format!("file-{}", out.files.len() + 1), dir.join(&asset.path));
        let mut f = json!({"id": id, "file": asset.path, "name": name, "kind": kind(&file).unwrap_or("image"), "about": ""});
        if let Some(alt) = about {
            // From a page: nobody misses it when no shot shows it.
            f["page"] = json!(true);
            if !alt.is_empty() {
                f["name"] = json!(alt);
            }
        }
        let mut times = vec![None];
        if f["kind"] == "video" {
            let info = vimmer_media::probe_video(&k.ffmpeg, &file).map_err(|e| e.to_string())?;
            f["seconds"] = json!((info.duration_ms as f64 / 100.0).floor() / 10.0);
            f["width"] = json!(info.width);
            f["height"] = json!(info.height);
            times = vimmer_media::frame_times(info.duration_ms, clip_frames(info.duration_ms).min(each)).into_iter().map(Some).collect();
            if let (true, Some(asset)) = (info.has_audio, &asset.id) {
                let said: Vec<Value> = (k.said)(asset).into_iter().map(|(a, b, t)| json!({"from": a as f64 / 1000.0, "to": b as f64 / 1000.0, "text": t.trim()})).collect();
                f["said"] = json!(said);
            }
        }
        let mut seen = Vec::new();
        for (i, at) in times.into_iter().enumerate() {
            let rel = format!("drama/files/{id}-{}.jpg", i + 1);
            frame(&k.ffmpeg, &file, at, &dir.join(&rel), FRAME_EDGE, &k.limits)?;
            if at.is_none() {
                if let Ok((w, h)) = image::image_dimensions(dir.join(&rel)) {
                    f["width"] = json!(w);
                    f["height"] = json!(h);
                }
            }
            seen.push(json!({"at": at.unwrap_or(0) as f64 / 1000.0, "file": rel}));
        }
        f["frames"] = json!(seen);
        out.files.push(f);
    }
    crate::studio::write_atomic(&list, (serde_json::to_string_pretty(&out.files).expect("serializes") + "\n").as_bytes())?;
    Ok(out)
}

/// [`prepare`] with the app's own programs.
pub fn prepare_in(app: &AppHandle, dir: &Path, materials: &[Material], work: &Path, more: bool, limits: Limits, say: &(dyn Fn(String) + Sync)) -> Result<Prepared, String> {
    if materials.is_empty() && !more {
        let _ = std::fs::remove_file(dir.join("drama/files.json"));
        return Ok(Prepared::default());
    }
    let studio = crate::studio::studio(app)?;
    let env = crate::video_import::analyse_env(app);
    let shown = dir.display().to_string();
    let flag = limits.cancelled.clone();
    // Without speech recognition the clips are used by what is seen in them.
    let hears = crate::prefs::whisper().is_ok();
    let k = Kitchen {
        studio: &studio,
        ffmpeg: crate::prefs::ffmpeg(),
        pages: pages(app)?,
        work: work.join("materials"),
        limits: limits.clone(),
        learn: &|v| crate::video_import::analyse(v, &env, &limits, &|p| say(p.message)),
        said: &|id| {
            if !hears || flag() {
                return Vec::new();
            }
            crate::understanding::sentences(&studio, &shown, id).unwrap_or_default()
        },
        say,
    };
    prepare(&k, dir, materials, more)
}

/// The project's own pictures and clips the AI has not seen yet: everything under Assets that Vimmer
/// did not make itself.
pub fn unseen(dir: &Path) -> Vec<Material> {
    let known: Vec<Value> = std::fs::read_to_string(dir.join("drama/files.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    crate::project_assets::media_files(dir)
        .into_iter()
        .filter(|rel| !rel.starts_with("assets/drama/") && !known.iter().any(|f| f["file"] == json!(rel)))
        .filter_map(|rel| {
            let file = dir.join(&rel);
            let kind = kind(&file).filter(|k| matches!(*k, "image" | "video"))?;
            Some(Material { kind: kind.into(), name: file_name(&file), source: file.display().to_string(), learn: false })
        })
        .take(MAX_FILES.saturating_sub(known.len()))
        .collect()
}

/// Makes what is new under Assets ready for the AI, before it is asked. A file that does not open is
/// left out: it does not keep the user from asking.
pub fn catch_up(app: &AppHandle, dir: &Path) {
    let new = unseen(dir);
    if new.is_empty() {
        return;
    }
    let work = std::env::temp_dir().join(format!("vimmer-files-{}-{}", std::process::id(), crate::render::unix_millis()));
    for m in new {
        let _ = prepare_in(app, dir, &[m], &work, true, Limits::none(), &|_| ());
    }
    let _ = std::fs::remove_dir_all(&work);
}

// ---- Styles of the user's own ----------------------------------------------------------------------

/// How one of the user's storyboards was mixed, to start others from: never what it said.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Style {
    pub id: String,
    pub name: String,
    /// What is seen in each shot and for how long, for its little picture.
    pub shots: Vec<(String, f64)>,
    pub seconds: f64,
    pub format: String,
    /// The same in words, for the AI.
    pub text: String,
}

/// The style of a storyboard, as `drama_view` gives it.
pub fn style_of(v: &Value, id: String, name: &str) -> Result<Style, String> {
    let d = &v["drama"];
    let shots = d["shots"].as_array().filter(|s| !s.is_empty()).ok_or("There is no storyboard to save yet.")?;
    let long = |s: &Value| v["lengths"][s["id"].as_str().unwrap_or("")].as_f64().unwrap_or(4.0);
    let format = d["format"].as_str().unwrap_or("portrait").to_string();
    let seconds = v["length"].as_f64().unwrap_or(0.0);
    let mut text = vec![format!("{} shots in {seconds:.0} seconds, {}, music: {}.", shots.len(), if format == "landscape" { "wide" } else { "upright" }, d["mood"].as_str().unwrap_or("calm"))];
    for (n, s) in shots.iter().enumerate() {
        let who = match s["speaker"].as_str().unwrap_or("") {
            _ if s["line"].as_str().unwrap_or("").is_empty() => "nobody speaks",
            "narrator" => "the narrator speaks",
            _ => "a person speaks",
        };
        let points = s["points"].as_array().map_or(0, Vec::len);
        let words = if s["see"] == "text" { format!(", large words{}", if points > 0 { format!(" and {points} lines") } else { String::new() }) } else { String::new() };
        let fade = if s["cut"] == "fade" { ", fades in" } else { "" };
        text.push(format!("{}. {}, {:.1} s, {who}{words}{fade}", n + 1, s["see"].as_str().unwrap_or("draw"), long(s)));
    }
    Ok(Style { id, name: name.trim().chars().take(40).collect(), shots: shots.iter().map(|s| (s["see"].as_str().unwrap_or("draw").to_string(), long(s))).collect(), seconds, format, text: text.join("\n") })
}

fn styles_file(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_data_dir().map_err(|e| format!("No data folder: {e}"))?.join("styles.json"))
}

/// The styles in `file`; none when there is no file.
pub fn read_styles(file: &Path) -> Result<Vec<Style>, String> {
    match std::fs::read_to_string(file) {
        Ok(s) => serde_json::from_str(&s).map_err(|e| format!("Your styles in {} cannot be read: {e}", file.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("Your styles in {} cannot be read: {e}", file.display())),
    }
}

fn write_styles(file: &Path, styles: &[Style]) -> Result<(), String> {
    if let Some(p) = file.parent() {
        std::fs::create_dir_all(p).map_err(|e| format!("Could not make the folder {}: {e}", p.display()))?;
    }
    crate::studio::write_atomic(file, (serde_json::to_string_pretty(styles).expect("serializes") + "\n").as_bytes())
}

/// The text of the user's own style for the AI.
pub fn style_text(app: &AppHandle, id: &str) -> Result<String, String> {
    read_styles(&styles_file(app)?)?.into_iter().find(|s| s.id == id).map(|s| s.text).ok_or_else(|| "This style is not there any more. Choose another one.".into())
}

#[tauri::command]
pub async fn drama_styles(app: AppHandle) -> Result<Vec<Style>, String> {
    let file = styles_file(&app)?;
    blocking(move || read_styles(&file)).await
}

/// Saves how the storyboard of `dir` is mixed under `name`; one of that name is replaced.
#[tauri::command]
pub async fn drama_style_save(app: AppHandle, dir: String, name: String) -> Result<Vec<Style>, String> {
    if name.trim().is_empty() {
        return Err("Give the style a name.".into());
    }
    let (file, dir) = (styles_file(&app)?, crate::studio::studio(&app)?.project(&dir)?);
    blocking(move || {
        let style = style_of(&crate::drama::view(&crate::drama::helper()?, &dir)?, format!("mine:{}", crate::render::unix_millis()), &name)?;
        let mut all = read_styles(&file)?;
        all.retain(|s| s.name != style.name);
        all.insert(0, style);
        write_styles(&file, &all)?;
        Ok(all)
    })
    .await
}

#[tauri::command]
pub async fn drama_style_remove(app: AppHandle, id: String) -> Result<Vec<Style>, String> {
    let file = styles_file(&app)?;
    blocking(move || {
        let mut all = read_styles(&file)?;
        all.retain(|s| s.id != id);
        write_styles(&file, &all)?;
        Ok(all)
    })
    .await
}

#[cfg(test)]
#[path = "drama_material_tests.rs"]
mod tests;
