//! `vimmer product import <url> -o <dir>`: a product from its web page, ready for a product
//! video (`vimmer_storyboard::product_import` reads; this fetches).
//!
//! Writes `<dir>/product.json` (the product: name, brand, kind, price, variants and options; the
//! page's title, description, text and footnotes; every picture and clip with its file, source,
//! size and alt text) and the media under `<dir>/assets/product/` (pictures as JPEG, or PNG when
//! they have transparency; clips as they are). Pictures smaller than `--min-side` px are left
//! out, as are repeats. Fetching uses the system's `curl`; nothing is sent anywhere else.
//!
//! Each picture has an id (`P01`…), and the page's text is also kept with a `[P01]` mark where
//! each picture stands (`page.text_marked`), so a model can tell what a picture shows. Run again
//! into the same folder, pictures already there are not fetched again.
//!
//! `vimmer product video <url | folder> [-o <dir>]`: the whole video. Imports the page (unless
//! given a folder with `product.json`), has Claude write the template's values from it, pictures
//! chosen by id (`vimmer_storyboard::product_video`; the cost is shown and asked for first),
//! writes them to `<dir>/rows.json` and renders `<dir>/videos/<name>.mp4` with
//! `vimmer template batch`. Edit `rows.json` and run that batch again to change the video.
//!
//! Use it for your own shop or one that allowed you: the pictures and words are the shop's.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use std::io::{IsTerminal, Write};

use clap::{Parser, ValueEnum};
use serde_json::{json, Map, Value};
use vimmer_media::Limits;
use vimmer_storyboard::generate::{api_key_present, LlmHelper};
use vimmer_storyboard::product_import::{self, footnotes, main_product_link, marked_text, page_facts, Product};
use vimmer_storyboard::product_video;
use vimmer_storyboard::template_ai::{self, FillOptions};
use vimmer_storyboard::{template, Language};

#[derive(Debug, Parser)]
#[command(name = "vimmer product")]
struct ProductCli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Debug, clap::Subcommand)]
enum Cmd {
    /// Read a product page (and its shop's data) into a folder.
    Import {
        /// The product page or the shop's product page.
        url: String,
        /// The folder to write product.json and the media into.
        #[arg(short, long)]
        out: PathBuf,
        /// Leave out pictures whose longest side is below this (px).
        #[arg(long, default_value_t = 500)]
        min_side: u32,
        /// At most this many pictures from the page (the shop's own come first, all of them).
        #[arg(long, default_value_t = 60)]
        max_pictures: usize,
        /// At most this many clips.
        #[arg(long, default_value_t = 3)]
        max_clips: usize,
        /// The shop's product data (Shopify's `/products/<handle>.js`) saved from a browser, for a
        /// shop that refuses it to curl.
        #[arg(long)]
        shop_data: Option<PathBuf>,
        /// How to fetch: curl, switching to a headless Chrome when the shop refuses curl (auto);
        /// Chrome from the start (browser); or curl only (curl).
        #[arg(long, value_enum, default_value = "auto")]
        via: Via,
    },
    /// A whole product video from its page: import, Claude writes the values, render.
    Video {
        /// The product page, or a folder `vimmer product import` wrote.
        source: String,
        /// The folder for the import, rows.json and the video (default: the folder given).
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// The template.
        #[arg(long, default_value = "product-showcase")]
        template: String,
        /// The folder holding one folder per template.
        #[arg(long)]
        templates: Option<PathBuf>,
        /// The language Claude writes in (default: the page's).
        #[arg(long, value_enum)]
        language: Option<Lang>,
        /// Claude model ID.
        #[arg(long, default_value = template_ai::DEFAULT_MODEL, value_parser = clap::builder::PossibleValuesParser::new(template_ai::MODELS))]
        model: String,
        /// Print what Claude would cost; send nothing.
        #[arg(long)]
        estimate: bool,
        /// Do not ask before paying for Claude.
        #[arg(long)]
        yes: bool,
        /// Do not show Claude the pictures (cheaper; it then chooses them by their place in the
        /// page's text alone).
        #[arg(long)]
        no_thumbnails: bool,
        /// Write rows.json only; do not render.
        #[arg(long)]
        no_render: bool,
        /// Python interpreter with the anthropic SDK.
        #[arg(long)]
        llm_python: Option<PathBuf>,
        /// The shop's product data saved from a browser (as for `import`).
        #[arg(long)]
        shop_data: Option<PathBuf>,
        /// How to fetch (as for `import`).
        #[arg(long, value_enum, default_value = "auto")]
        via: Via,
        /// Then the same video in these languages too (`--also ja,en`): its texts translated,
        /// pictures and parts the same (`vimmer template translate`).
        #[arg(long, value_enum, value_delimiter = ',')]
        also: Vec<Lang>,
        /// Arguments for the render, after `--` (for example `-- --tts say`).
        #[arg(last = true)]
        render_args: Vec<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Lang {
    Zh,
    En,
    Ja,
}

pub fn main(args: Vec<std::ffi::OsString>) -> ExitCode {
    let mut rest = args;
    rest.remove(1);
    rest[0] = "vimmer product".into();
    match run(ProductCli::parse_from(rest)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

const UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130 Safari/537.36";

/// Polite fetching: a pause between requests to the same shop, and when it says "too many
/// requests" (429), a longer wait before trying again (at most three times).
const PAUSE_MS: u64 = 400;
const RETRY_WAIT_S: [u64; 3] = [20, 60, 120];

/// How fetching goes: curl, switching to Chrome when the shop refuses curl (the default),
/// Chrome from the start, or curl only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Via {
    Auto,
    Browser,
    Curl,
}

/// A headless Chrome driven by `scripts/browser_fetch.mjs` (Node): it opens the shop as a
/// visitor would and fetches each file from inside the page, with the browser's own headers.
/// Some shops refuse curl (HTTP 403) but serve browsers.
struct Browser {
    child: std::process::Child,
    lines: std::io::Lines<std::io::BufReader<std::process::ChildStdout>>,
    _dir: PathBuf,
}

const BROWSER_SCRIPT: &str = include_str!("../scripts/browser_fetch.mjs");

/// Chrome (or another Chromium) on this computer: `VIMMER_CHROME`, then the usual places.
fn find_chrome() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("VIMMER_CHROME").map(PathBuf::from).filter(|p| p.is_file()) {
        return Some(p);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let apps = ["Google Chrome.app/Contents/MacOS/Google Chrome", "Chromium.app/Contents/MacOS/Chromium", "Microsoft Edge.app/Contents/MacOS/Microsoft Edge", "Brave Browser.app/Contents/MacOS/Brave Browser"];
    for dir in [PathBuf::from("/Applications"), home.join("Applications"), home.join("Desktop")] {
        for app in apps {
            let p = dir.join(app);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    // Elsewhere: ask Spotlight.
    let out = Command::new("mdfind").arg("kMDItemCFBundleIdentifier == 'com.google.Chrome'").output().ok()?;
    String::from_utf8_lossy(&out.stdout).lines().map(|l| Path::new(l.trim()).join("Contents/MacOS/Google Chrome")).find(|p| p.is_file())
}

impl Browser {
    fn start() -> Result<Self, String> {
        use std::io::BufRead;
        let chrome = find_chrome().ok_or("Chrome was not found (install it, or set VIMMER_CHROME to its program)")?;
        let dir = std::env::temp_dir().join(format!("vimmer-browser-{}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let script = dir.join("browser_fetch.mjs");
        std::fs::write(&script, BROWSER_SCRIPT).map_err(|e| e.to_string())?;
        let node = std::env::var_os("VIMMER_NODE").map(PathBuf::from).unwrap_or_else(|| "node".into());
        let mut child = Command::new(&node)
            .arg(&script)
            .arg("--chrome")
            .arg(&chrome)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| format!("cannot run Node ({}): {e}", node.display()))?;
        let mut lines = std::io::BufReader::new(child.stdout.take().ok_or("no output from Node")?).lines();
        let first: Value = lines.next().and_then(Result::ok).and_then(|l| serde_json::from_str(&l).ok()).unwrap_or(Value::Null);
        if first["ready"] != json!(true) {
            let _ = child.kill();
            return Err(format!("Chrome did not start: {}", first["error"].as_str().unwrap_or("no answer")));
        }
        eprintln!("  fetching through Chrome ({})", chrome.display());
        Ok(Self { child, lines, _dir: dir })
    }

    fn get(&mut self, url: &str, to: &Path) -> Result<(), String> {
        let stdin = self.child.stdin.as_mut().ok_or("Chrome's helper has stopped")?;
        writeln!(stdin, "{}", json!({"url": url, "to": to})).map_err(|e| e.to_string())?;
        let line = self.lines.next().and_then(Result::ok).ok_or("Chrome's helper has stopped")?;
        let reply: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        if reply["ok"] == json!(true) {
            return Ok(());
        }
        Err(match reply["status"].as_u64() {
            Some(code) => format!("could not fetch {url} through Chrome: HTTP {code}"),
            None => format!("could not fetch {url} through Chrome: {}", reply["error"].as_str().unwrap_or("failed")),
        })
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self._dir);
    }
}

thread_local! {
    static VIA: std::cell::Cell<Via> = const { std::cell::Cell::new(Via::Auto) };
    static BROWSER: std::cell::RefCell<Option<Browser>> = const { std::cell::RefCell::new(None) };
}

/// Fetches through Chrome, starting it the first time.
fn fetch_in_browser(url: &str, to: &Path) -> Result<(), String> {
    std::thread::sleep(std::time::Duration::from_millis(PAUSE_MS));
    BROWSER.with(|b| {
        let mut b = b.borrow_mut();
        if b.is_none() {
            *b = Some(Browser::start()?);
        }
        b.as_mut().expect("started").get(url, to)
    })
}

/// Fetches `url` (to `to`, else to memory); the body when in memory.
fn fetch(url: &str, to: Option<&Path>) -> Result<Vec<u8>, String> {
    let via = VIA.with(std::cell::Cell::get);
    if via == Via::Browser {
        let body_file = to.map(Path::to_path_buf).unwrap_or_else(|| std::env::temp_dir().join(format!("vimmer-product-{}.body", std::process::id())));
        fetch_in_browser(url, &body_file)?;
        if to.is_some() {
            return Ok(Vec::new());
        }
        let body = std::fs::read(&body_file).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&body_file);
        return Ok(body);
    }
    for (attempt, wait) in std::iter::once(0).chain(RETRY_WAIT_S).enumerate() {
        if wait > 0 {
            eprintln!("  the shop asks to slow down; waiting {wait} s (try {} of {})", attempt + 1, RETRY_WAIT_S.len() + 1);
            std::thread::sleep(std::time::Duration::from_secs(wait));
        }
        std::thread::sleep(std::time::Duration::from_millis(PAUSE_MS));
        let mut cmd = Command::new("curl");
        cmd.args(["-sS", "-L", "--max-time", "180", "--proto", "=https,http", "--max-filesize", "300000000", "-A", UA, "-w", "%{http_code}"]);
        let body_file = to.map(Path::to_path_buf).unwrap_or_else(|| std::env::temp_dir().join(format!("vimmer-product-{}.body", std::process::id())));
        cmd.arg("-o").arg(&body_file).arg(url);
        let out = cmd.output().map_err(|e| format!("cannot run curl: {e}"))?;
        let code = String::from_utf8_lossy(&out.stdout).trim().to_string();
        // Refused to curl: from here on, through Chrome (unless told to use curl only).
        if via == Via::Auto && (code == "403" || code == "429") && find_chrome().is_some() {
            let _ = std::fs::remove_file(&body_file);
            eprintln!("  the shop refuses curl (HTTP {code}); switching to Chrome");
            VIA.with(|v| v.set(Via::Browser));
            return fetch(url, to);
        }
        if code == "429" || code == "503" {
            continue;
        }
        if !out.status.success() || !code.starts_with('2') {
            let _ = std::fs::remove_file(&body_file);
            return Err(format!("could not fetch {url}: HTTP {code} {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        if to.is_some() {
            return Ok(Vec::new());
        }
        let body = std::fs::read(&body_file).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&body_file);
        return Ok(body);
    }
    Err(format!("could not fetch {url}: the shop kept asking to slow down (HTTP 429); try again later"))
}

fn fetch_text(url: &str) -> Result<String, String> {
    Ok(String::from_utf8_lossy(&fetch(url, None)?).into_owned())
}

fn fetch_file(url: &str, to: &Path) -> Result<(), String> {
    fetch(url, Some(to)).map(|_| ())
}

/// Width, height (and duration for a clip) of a media file, by ffprobe.
fn probe(file: &Path) -> Option<(u32, u32, Option<f64>, String)> {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height,pix_fmt:format=duration", "-of", "json"])
        .arg(file)
        .output()
        .ok()?;
    let v: Value = serde_json::from_slice(&out.stdout).ok()?;
    let s = &v["streams"][0];
    let w = s["width"].as_u64()? as u32;
    let h = s["height"].as_u64()? as u32;
    let d = v["format"]["duration"].as_str().and_then(|d| d.parse::<f64>().ok());
    Some((w, h, d, s["pix_fmt"].as_str().unwrap_or("").to_string()))
}

/// The shop's currency (Shopify's `Shopify.currency = {"active":"JPY"…}`).
fn shopify_currency(html: &str) -> Option<String> {
    let i = html.find("Shopify.currency")?;
    let rest = &html[i..(i + 200).min(html.len())];
    let j = rest.find("\"active\":\"")? + 10;
    Some(rest[j..].chars().take_while(|c| c.is_ascii_alphabetic()).collect()).filter(|c: &String| c.len() == 3)
}

fn run(cli: ProductCli) -> Result<(), Box<dyn std::error::Error>> {
    match cli.command {
        Cmd::Import { url, out, min_side, max_pictures, max_clips, shop_data, via } => {
            VIA.with(|v| v.set(via));
            import(&url, &out, min_side, max_pictures, max_clips, shop_data.as_deref())
        }
        Cmd::Video { source, out, template, templates, language, model, estimate, yes, no_thumbnails, no_render, llm_python, shop_data, via, also, render_args } => {
            VIA.with(|v| v.set(via));
            let dir = match (&out, Path::new(&source).join("product.json").is_file()) {
                (Some(o), _) => o.clone(),
                (None, true) => PathBuf::from(&source),
                (None, false) => return Err("give the folder to write into with -o <dir>".into()),
            };
            if !Path::new(&source).join("product.json").is_file() {
                import(&source, &dir, 500, 60, 3, shop_data.as_deref())?;
            } else if dir != Path::new(&source) {
                return Err("a folder is used in place: leave out -o".into());
            }
            let doc: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("product.json"))?)?;
            let root = crate::template_cmd::templates_dir(templates.as_deref());
            let tdir = if Path::new(&template).join("template.json").is_file() { PathBuf::from(&template) } else { root.join(&template) };
            let t = template::load(&tdir)?;
            let seen = product_video::with_picture_slots(&t);
            let page_text = doc["page"]["text"].as_str().unwrap_or("");
            let language = match language {
                Some(Lang::Zh) => Language::Zh,
                Some(Lang::En) => Language::En,
                Some(Lang::Ja) => Language::Ja,
                None => product_video::language_of(page_text),
            };
            let mut opts = FillOptions::new(product_video::description(&doc), language);
            opts.model = model;
            opts.material = Some(product_video::material(&doc));
            opts.timeout = std::time::Duration::from_secs(300);
            if let Some(why) = template_ai::problem(&seen, &opts) {
                return Err(why.into());
            }
            // In parts: one reply for every slot is too long to come back whole.
            let parts = product_video::parts(&seen, product_video::SLOTS_PER_CALL);
            // Small copies of the pictures, shown to the calls that choose pictures.
            let work_dir = std::env::temp_dir().join(format!("vimmer-product-{}", std::process::id()));
            let thumbs = if no_thumbnails { Vec::new() } else { product_video::thumbnail_plan(&doc, &work_dir.join("thumbnails")) };
            let picture_slots: std::collections::BTreeSet<String> = t.meta.slots.iter().filter(|s| s.kind == template::SlotKind::Image).map(|s| s.id.clone()).collect();
            let chooses = |part: &template::Template| part.meta.slots.iter().any(|s| picture_slots.contains(&s.id));
            let (mut usd, mut input, mut output) = (0.0, 0, 0);
            for part in &parts {
                opts.pictures = if chooses(part) { thumbs.clone() } else { Vec::new() };
                let e = template_ai::estimate(part, &opts)?;
                usd += e.usd;
                input += e.input_tokens;
                output += e.output_tokens;
            }
            let cost = format!("about ${usd:.3} with {} in {} calls (about {input} input + {output} output tokens)", opts.model, parts.len());
            if estimate {
                println!("{cost}; nothing was sent");
                return Ok(());
            }
            if !yes {
                if !std::io::stdin().is_terminal() {
                    return Err(format!("Claude writes the video's words: {cost}. Add --yes to go ahead").into());
                }
                print!("Claude writes the video's words: {cost}. Go ahead? [y/N] ");
                std::io::stdout().flush()?;
                let mut answer = String::new();
                std::io::stdin().read_line(&mut answer)?;
                if !matches!(answer.trim(), "y" | "Y" | "yes") {
                    return Err("nothing was sent".into());
                }
            }
            let helper = LlmHelper::locate(llm_python.as_deref())?;
            if !thumbs.is_empty() {
                std::fs::create_dir_all(work_dir.join("thumbnails"))?;
                for (th, pic) in thumbs.iter().zip(doc["pictures"].as_array().into_iter().flatten()) {
                    let src = dir.join(pic["file"].as_str().unwrap_or(""));
                    let status = Command::new("ffmpeg")
                        .args(["-y", "-v", "error", "-i"])
                        .arg(&src)
                        .args(["-frames:v", "1", "-vf", &format!("scale={}:{},format=yuvj420p", th.width, th.height), "-q:v", "5"])
                        .arg(&th.file)
                        .status()?;
                    if !status.success() {
                        return Err(format!("could not make a small copy of {}", src.display()).into());
                    }
                }
            }
            let pictures_for = |part: &template::Template| if chooses(part) { thumbs.clone() } else { Vec::new() };
            let written = fill_parts(&helper, &seen, &parts, &mut opts, &work_dir, &pictures_for, &picture_slots, true);
            let _ = std::fs::remove_dir_all(&work_dir);
            let written = written?;
            let name = product_video::video_name(&doc);
            let row = product_video::row(&t, &written, &doc, &name);
            for p in &row.problems {
                println!("{p}");
            }
            let rows = dir.join("rows.json");
            std::fs::write(&rows, serde_json::to_string_pretty(&json!([row.values]))? + "\n")?;
            println!("wrote {}", rows.display());
            let videos = dir.join("videos");
            let mut args = vec!["--templates".to_string(), root.display().to_string(), "batch".into(), tdir.display().to_string(), "--rows".into(), rows.display().to_string(), "-o".into(), videos.display().to_string()];
            if !no_render {
                args.push("--render".into());
            }
            if !render_args.is_empty() {
                args.push("--".into());
                args.extend(render_args);
            }
            crate::template_cmd::run_args(&args)?;
            if !no_render {
                println!("video: {}", videos.join(format!("{name}.mp4")).display());
            }
            if !also.is_empty() {
                let codes: Vec<&str> = also.iter().map(|l| match l {
                    Lang::Zh => "zh",
                    Lang::En => "en",
                    Lang::Ja => "ja",
                }).collect();
                let mut args = vec!["--templates".to_string(), root.display().to_string(), "translate".into(), tdir.display().to_string(), "--rows".into(), rows.display().to_string(), "--to".into(), codes.join(","), "-o".into(), videos.display().to_string(), "--model".into(), opts.model.clone()];
                if yes {
                    args.push("--yes".into());
                }
                if let Some(p) = &llm_python {
                    args.push("--llm-python".into());
                    args.push(p.display().to_string());
                }
                if !no_render {
                    args.push("--render".into());
                }
                crate::template_cmd::run_args(&args)?;
            }
            Ok(())
        }
    }
}

/// Fills `seen` in `parts`, one call each, then (with `ask_again`) once more for required
/// slots still empty. Each call is told what the earlier ones wrote, and which pictures they
/// used. `opts.description` is the base description; `pictures_for` gives a part's pictures.
pub(crate) fn fill_parts(
    helper: &LlmHelper,
    seen: &template::Template,
    parts: &[template::Template],
    opts: &mut FillOptions,
    work_dir: &Path,
    pictures_for: &dyn Fn(&template::Template) -> Vec<template_ai::PictureFile>,
    picture_slots: &std::collections::BTreeSet<String>,
    ask_again: bool,
) -> Result<Map<String, Value>, Box<dyn std::error::Error>> {
    let mut written: Map<String, Value> = Map::new();
    let mut total = vimmer_storyboard::generate::Usage::default();
    let base = opts.description.clone();
    let mut calls: Vec<template::Template> = parts.to_vec();
    let mut k = 0;
    while k < calls.len() {
        let part = calls[k].clone();
        opts.pictures = pictures_for(&part);
        let used: Vec<String> = part_pictures(picture_slots, &written);
        let last = k >= parts.len();
        opts.description = if calls.len() == 1 {
            base.clone()
        } else {
            format!(
                "{base} The video is written in several calls; this one is {}. Every slot listed below belongs to this call and to no other: write each of them, leaving one empty only when the material has nothing for it.{}",
                if last { "a last call for slots still empty".to_string() } else { format!("call {} of {}", k + 1, parts.len()) },
                if used.is_empty() { String::new() } else { format!(" Pictures already used (choose others where you can): {}.", used.join(", ")) }
            )
        };
        opts.written = Some(product_video::written_lines(seen, &written, 20_000)).filter(|w| !w.is_empty());
        if last {
            eprintln!("Asking {} again for {} slot(s) left empty", opts.model, template::ai_slots(&part.meta).len());
        } else {
            eprintln!("Asking {} to write part {} of {} ({} slots)", opts.model, k + 1, parts.len(), template::ai_slots(&part.meta).len());
        }
        let got = match template_ai::fill_with_model(helper, &part, opts, work_dir, &Limits::none(), api_key_present()) {
            Ok(g) => g,
            Err(e) => {
                if k > 0 {
                    eprintln!("{} of {} calls were made ({total}) before this failed", k, calls.len());
                }
                return Err(e.into());
            }
        };
        total.add(&got.usage);
        for line in &got.rejected {
            println!("not taken: {line}");
        }
        if let Some(note) = &got.note {
            println!("note: {note}");
        }
        written.extend(got.values.into_iter().filter(|(k, _)| seen.slot(k).is_some()));
        k += 1;
        if ask_again && k == parts.len() {
            if let Some(missing) = product_video::still_empty(seen, &written) {
                calls.push(missing);
            }
        }
    }
    opts.description = base;
    opts.written = None;
    println!("{} wrote {} value(s) · {}", opts.model, written.len(), total);
    Ok(written)
}

/// The picture ids among `written`'s picture slots, in order, without repeats.
fn part_pictures(picture_slots: &std::collections::BTreeSet<String>, written: &Map<String, Value>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in picture_slots {
        if let Some(id) = written.get(s).and_then(Value::as_str).map(str::trim).filter(|i| !i.is_empty()) {
            if !out.iter().any(|o| o == id) {
                out.push(id.to_string());
            }
        }
    }
    out
}

fn import(url: &str, out: &Path, min_side: u32, max_pictures: usize, max_clips: usize, shop_data: Option<&Path>) -> Result<(), Box<dyn std::error::Error>> {
    let url = url.to_string();
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err("give the page's address (https://…)".into());
    }
    eprintln!("Reading {url}");
    let html = fetch_text(&url)?;
    let facts = page_facts(&url, &html);
    // The product: the shop's own data when it is a Shopify shop, else the page's schema.org mark.
    let mut platform = "page";
    let mut product: Option<Product> = None;
    if let Some(file) = shop_data {
        let v: Value = serde_json::from_str(&std::fs::read_to_string(file)?).map_err(|e| format!("{} is not the shop's product JSON: {e}", file.display()))?;
        let handle = v["handle"].as_str().unwrap_or("");
        let link = if url.contains("/products/") || handle.is_empty() { url.split(['?', '#']).next().unwrap_or(&url).to_string() } else { main_product_link(&url, &facts.title, &facts.product_links).unwrap_or_else(|| url.clone()) };
        product = Some(product_import::shopify_product(&v, &link, shopify_currency(&html).as_deref()));
        platform = "shopify";
        eprintln!("Shopify product from {}", file.display());
    } else if facts.shopify {
        let link = if url.contains("/products/") { Some(url.split(['?', '#']).next().unwrap_or(&url).to_string()) } else { main_product_link(&url, &facts.title, &facts.product_links) };
        if let Some(link) = link {
            match fetch_text(&format!("{link}.js")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) {
                Some(v) => {
                    product = Some(product_import::shopify_product(&v, &link, shopify_currency(&html).as_deref()));
                    platform = "shopify";
                    eprintln!("Shopify product: {link}");
                }
                None => eprintln!("warning: {link}.js could not be read; using the page"),
            }
        }
    }
    if product.is_none() {
        if let Some(ld) = facts.ld_products.first() {
            product = Some(product_import::ld_product(ld, &url));
            platform = "schema.org";
        }
    }
    let product = product.unwrap_or_else(|| Product { name: facts.title.clone(), description: facts.description.clone(), url: url.clone(), ..Product::default() });

    // Media: the shop's pictures first, then the page's (og:image last).
    let media = out.join("assets").join("product");
    std::fs::create_dir_all(&media)?;
    let tmp = out.join(".download");
    std::fs::create_dir_all(&tmp)?;
    let mut sources: Vec<(String, String, &str)> = product.images.iter().map(|i| (i.url.clone(), i.alt.clone(), "product")).collect();
    sources.extend(facts.images.iter().map(|i| (i.url.clone(), i.alt.clone(), "page")));
    if let Some(og) = &facts.og_image {
        sources.push((og.clone(), String::new(), "og"));
    }
    // Pictures already fetched into this folder (an earlier import) are used again.
    let earlier: Vec<(String, PathBuf)> = std::fs::read_to_string(out.join("product.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|d| d["pictures"].as_array().cloned())
        .into_iter()
        .flatten()
        .filter_map(|p| Some((p["url"].as_str()?.to_string(), out.join(p["file"].as_str()?))))
        .filter(|(_, f)| f.is_file())
        .collect();
    let keep = std::env::temp_dir().join(format!("vimmer-product-earlier-{}", std::process::id()));
    if !earlier.is_empty() {
        std::fs::create_dir_all(&keep)?;
    }
    let earlier: Vec<(String, PathBuf)> = earlier
        .into_iter()
        .enumerate()
        .filter_map(|(k, (u, f))| {
            let copy = keep.join(format!("{k}"));
            std::fs::copy(&f, &copy).ok().map(|_| (u, copy))
        })
        .collect();
    let mut marks: Vec<(usize, String)> = Vec::new();
    let mut pictures: Vec<Value> = Vec::new();
    let mut page_count = 0;
    let mut sizes_seen: Vec<(u32, u32, u64)> = Vec::new();
    for (k, (src, alt, from)) in sources.iter().enumerate() {
        if *from != "product" && page_count >= max_pictures {
            break;
        }
        let raw = tmp.join(format!("{k}"));
        if let Some((_, f)) = earlier.iter().find(|(u, _)| u == src) {
            std::fs::copy(f, &raw)?;
        } else if let Err(e) = fetch_file(src, &raw) {
            eprintln!("warning: {e}");
            continue;
        }
        let Some((w, h, _, pix)) = probe(&raw) else { continue };
        if w.max(h) < min_side {
            continue;
        }
        // The same picture under another address: same size and bytes.
        let bytes = std::fs::metadata(&raw).map(|m| m.len()).unwrap_or(0);
        if sizes_seen.contains(&(w, h, bytes)) {
            continue;
        }
        sizes_seen.push((w, h, bytes));
        let alpha = pix.contains('a') && !pix.starts_with("yuv");
        let name = format!("{from}-{:02}.{}", pictures.len() + 1, if alpha { "png" } else { "jpg" });
        let file = media.join(&name);
        let status = Command::new("ffmpeg").args(["-y", "-v", "error", "-i"]).arg(&raw).args(if alpha { vec!["-frames:v", "1"] } else { vec!["-frames:v", "1", "-q:v", "2"] }).arg(&file).status()?;
        if !status.success() {
            continue;
        }
        if *from != "product" {
            page_count += 1;
        }
        let id = product_video::picture_id(pictures.len());
        if *from == "page" {
            if let Some(img) = facts.images.get(k - product.images.len()) {
                marks.push((img.at, id.clone()));
            }
        }
        pictures.push(json!({"id": id, "file": format!("assets/product/{name}"), "url": src, "alt": alt, "width": w, "height": h, "from": from}));
    }
    let mut clips: Vec<Value> = Vec::new();
    for (k, src) in facts.videos.iter().take(max_clips).enumerate() {
        let file = media.join(format!("clip-{:02}.mp4", k + 1));
        if let Err(e) = fetch_file(src, &file) {
            eprintln!("warning: {e}");
            continue;
        }
        let Some((w, h, d, _)) = probe(&file) else { continue };
        clips.push(json!({"file": format!("assets/product/clip-{:02}.mp4", k + 1), "url": src, "width": w, "height": h, "duration_s": d}));
    }
    let _ = std::fs::remove_dir_all(&tmp);
    let _ = std::fs::remove_dir_all(&keep);
    let doc = json!({
        "schema": "vimmer-product/1",
        "source": url,
        "platform": platform,
        "product": product,
        "page": {"title": facts.title, "description": facts.description, "text": facts.text, "text_marked": marked_text(&html, &marks), "footnotes": footnotes(&facts.text)},
        "pictures": pictures,
        "clips": clips,
    });
    std::fs::write(out.join("product.json"), serde_json::to_string_pretty(&doc)? + "\n")?;
    println!(
        "{}: {} ({}), {} picture(s), {} clip(s), {} footnote(s) -> {}",
        if product.name.is_empty() { "product" } else { &product.name },
        platform,
        product.price.map(|p| product_import::price_text(p, product.currency.as_deref())).unwrap_or_else(|| "no price".into()),
        pictures.len(),
        clips.len(),
        doc["page"]["footnotes"].as_array().map_or(0, Vec::len),
        out.join("product.json").display()
    );
    Ok(())
}
