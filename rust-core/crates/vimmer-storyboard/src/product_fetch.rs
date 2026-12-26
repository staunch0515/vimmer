//! A product page read into a folder (`vimmer product import`, and "From a product page" in the
//! app): `product.json` and the pictures and clips under `assets/product/`.
//!
//! Writes `<dir>/product.json` (the product: name, brand, kind, price, variants and options; the
//! page's title, description, text and footnotes; every picture and clip with its file, source,
//! size and alt text) and the media under `<dir>/assets/product/` (pictures as JPEG, or PNG when
//! they have transparency; clips as they are). Pictures smaller than `min_side` px are left out,
//! as are repeats. Each picture has an id (`P01`…), and the page's text is also kept with a
//! `[P01]` mark where each picture stands (`page.text_marked`), so a model can tell what a picture
//! shows. Imported again into the same folder, pictures already there are not fetched again.
//!
//! Fetching uses `curl`, politely (a pause between requests, longer waits when the shop asks to
//! slow down). A shop that refuses curl (HTTP 403/429) is read through a headless Chrome instead
//! (`scripts/browser_fetch.mjs`, run with Node), which opens the shop as a visitor would. Nothing
//! is sent anywhere but the shop.
//!
//! Use it for your own shop or one that allowed you: the pictures and words are the shop's.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{json, Value};

use crate::product_import::{self, footnotes, main_product_link, marked_text, page_facts, Product};
use crate::product_video::picture_id;

const UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130 Safari/537.36";

/// Polite fetching: a pause between requests to the same shop, and when it says "too many
/// requests" (429), a longer wait before trying again (at most three times).
const PAUSE_MS: u64 = 400;
const RETRY_WAIT_S: [u64; 3] = [20, 60, 120];

const BROWSER_SCRIPT: &str = include_str!("../scripts/browser_fetch.mjs");

/// How fetching goes: curl, switching to Chrome when the shop refuses curl (the default),
/// Chrome from the start, or curl only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Via {
    #[default]
    Auto,
    Browser,
    Curl,
}

/// The programs an import runs.
#[derive(Debug, Clone)]
pub struct Tools {
    pub curl: PathBuf,
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
    /// Node 22 or later (for the Chrome fallback).
    pub node: PathBuf,
    /// Chrome or another Chromium; `None`: [`find_chrome`].
    pub chrome: Option<PathBuf>,
}

impl Default for Tools {
    /// The programs on the PATH (`VIMMER_NODE` / `VIMMER_CHROME` when set).
    fn default() -> Self {
        Self {
            curl: "curl".into(),
            ffmpeg: "ffmpeg".into(),
            ffprobe: "ffprobe".into(),
            node: std::env::var_os("VIMMER_NODE").map(PathBuf::from).unwrap_or_else(|| "node".into()),
            chrome: None,
        }
    }
}

/// At most this many illustrations drawn in a page's HTML ([`crate::drawings`]).
pub const MAX_DRAWINGS: usize = 8;

/// What to import.
#[derive(Debug, Clone)]
pub struct ImportOptions {
    /// Leave out pictures whose longest side is below this (px).
    pub min_side: u32,
    /// At most this many pictures from the page (the shop's own come first, all of them).
    pub max_pictures: usize,
    pub max_clips: usize,
    /// The shop's product data (Shopify's `/products/<handle>.js`) saved from a browser.
    pub shop_data: Option<PathBuf>,
    pub via: Via,
    /// Leave out the page's pictures whose alt text or address contains one of these.
    pub skip_alt: Vec<String>,
    pub skip_url: Vec<String>,
    /// Only the page's pictures inside the first element this CSS selector finds.
    pub only_in_css: Option<String>,
    /// Read the page as Chrome shows it (after its scripts ran), once this element is there.
    pub wait_css: Option<String>,
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self { min_side: 500, max_pictures: 60, max_clips: 3, shop_data: None, via: Via::Auto, skip_alt: Vec::new(), skip_url: Vec::new(), only_in_css: None, wait_css: None }
    }
}

/// What an import found.
#[derive(Debug, Clone, PartialEq)]
pub struct Imported {
    pub name: String,
    /// `shopify`, `schema.org` or `page`.
    pub platform: String,
    pub price: Option<String>,
    pub pictures: usize,
    pub clips: usize,
    pub footnotes: usize,
}

impl std::fmt::Display for Imported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}: {} ({}), {} picture(s), {} clip(s), {} footnote(s)",
            if self.name.is_empty() { "product" } else { &self.name },
            self.platform,
            self.price.as_deref().unwrap_or("no price"),
            self.pictures,
            self.clips,
            self.footnotes
        )
    }
}

/// Chrome (or another Chromium) on this computer: `VIMMER_CHROME`, then the usual places.
pub fn find_chrome() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("VIMMER_CHROME").map(PathBuf::from).filter(|p| p.is_file()) {
        return Some(p);
    }
    if cfg!(windows) {
        return windows_chrome();
    }
    let home = vimmer_media::platform::home_dir().unwrap_or_default();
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

/// Chrome, Edge, Brave or Chromium where their Windows installers put them (for everyone in
/// Program Files, or for this user in AppData\Local). Edge comes with Windows.
fn windows_chrome() -> Option<PathBuf> {
    let roots: Vec<PathBuf> = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
        .iter()
        .filter_map(|v| std::env::var_os(v).map(PathBuf::from))
        .collect();
    let apps = [
        "Google/Chrome/Application/chrome.exe",
        "Chromium/Application/chrome.exe",
        "BraveSoftware/Brave-Browser/Application/brave.exe",
        "Microsoft/Edge/Application/msedge.exe",
    ];
    apps.iter().flat_map(|app| roots.iter().map(move |r| r.join(app))).find(|p| p.is_file())
}

/// A headless Chrome driven by `scripts/browser_fetch.mjs`: it opens the shop as a visitor would
/// and fetches each file from inside the page, with the browser's own headers.
struct Browser {
    child: std::process::Child,
    lines: std::io::Lines<std::io::BufReader<std::process::ChildStdout>>,
    dir: PathBuf,
}

impl Browser {
    fn start(tools: &Tools, chrome: &Path) -> Result<Self, String> {
        let dir = std::env::temp_dir().join(format!("vimmer-browser-{}-{}", std::process::id(), unique()));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let script = dir.join("browser_fetch.mjs");
        std::fs::write(&script, BROWSER_SCRIPT).map_err(|e| e.to_string())?;
        let mut child = Command::new(&tools.node)
            .arg(&script)
            .arg("--chrome")
            .arg(chrome)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| format!("cannot run Node ({}): {e}", tools.node.display()))?;
        let mut lines = std::io::BufReader::new(child.stdout.take().ok_or("no output from Node")?).lines();
        let first: Value = lines.next().and_then(Result::ok).and_then(|l| serde_json::from_str(&l).ok()).unwrap_or(Value::Null);
        if first["ready"] != json!(true) {
            let _ = child.kill();
            let _ = std::fs::remove_dir_all(&dir);
            return Err(format!("Chrome did not start: {}", first["error"].as_str().unwrap_or("no answer (Node 22 or later is needed)")));
        }
        Ok(Self { child, lines, dir })
    }

    fn get(&mut self, url: &str, to: &Path) -> Result<(), String> {
        self.ask(json!({"url": url, "to": to}), url)
    }

    /// The page as Chrome shows it after its scripts ran (waiting for `wait_css`), to `to`.
    fn render(&mut self, url: &str, wait_css: &str, to: &Path) -> Result<(), String> {
        self.ask(json!({"url": url, "to": to, "render": true, "wait_css": wait_css}), url)
    }

    fn ask(&mut self, request: Value, url: &str) -> Result<(), String> {
        let stdin = self.child.stdin.as_mut().ok_or("Chrome's helper has stopped")?;
        writeln!(stdin, "{request}").map_err(|e| e.to_string())?;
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
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn unique() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
}

/// Fetches from one shop: curl, switching to Chrome when the shop refuses curl.
struct Fetcher<'a> {
    via: Via,
    tools: &'a Tools,
    browser: Option<Browser>,
    log: &'a mut dyn FnMut(&str),
    cancelled: &'a dyn Fn() -> bool,
    scratch: PathBuf,
}

impl Fetcher<'_> {
    fn chrome(&self) -> Option<PathBuf> {
        self.tools.chrome.clone().or_else(find_chrome)
    }

    fn check(&self) -> Result<(), String> {
        if (self.cancelled)() {
            Err(CANCELLED.into())
        } else {
            Ok(())
        }
    }

    /// Waits `ms`, a little at a time so a cancel is seen.
    fn wait(&self, ms: u64) -> Result<(), String> {
        let mut left = ms;
        while left > 0 {
            self.check()?;
            let step = left.min(200);
            std::thread::sleep(std::time::Duration::from_millis(step));
            left -= step;
        }
        self.check()
    }

    fn browser(&mut self) -> Result<&mut Browser, String> {
        if self.browser.is_none() {
            let chrome = self.chrome().ok_or("Chrome was not found (install it, or set VIMMER_CHROME to its program)")?;
            (self.log)(&format!("Fetching through Chrome ({})", chrome.display()));
            self.browser = Some(Browser::start(self.tools, &chrome)?);
        }
        Ok(self.browser.as_mut().expect("started"))
    }

    fn in_browser(&mut self, url: &str, to: &Path) -> Result<(), String> {
        self.wait(PAUSE_MS)?;
        self.browser()?.get(url, to)
    }

    /// The page as Chrome shows it, once `wait_css` is there.
    fn rendered(&mut self, url: &str, wait_css: &str) -> Result<String, String> {
        self.wait(PAUSE_MS)?;
        let file = self.scratch.join("rendered.html");
        self.browser()?.render(url, wait_css, &file)?;
        let html = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&file);
        Ok(html)
    }

    /// Fetches `url` to `to`, else to memory; the body when in memory.
    fn fetch(&mut self, url: &str, to: Option<&Path>) -> Result<Vec<u8>, String> {
        let body_file = to.map(Path::to_path_buf).unwrap_or_else(|| self.scratch.join("body"));
        let read_body = |file: &Path| -> Result<Vec<u8>, String> {
            if to.is_some() {
                return Ok(Vec::new());
            }
            let body = std::fs::read(file).map_err(|e| e.to_string())?;
            let _ = std::fs::remove_file(file);
            Ok(body)
        };
        if self.via == Via::Browser {
            self.in_browser(url, &body_file)?;
            return read_body(&body_file);
        }
        for (attempt, wait) in std::iter::once(0).chain(RETRY_WAIT_S).enumerate() {
            if wait > 0 {
                (self.log)(&format!("The shop asks to slow down; waiting {wait} s (try {} of {})", attempt + 1, RETRY_WAIT_S.len() + 1));
                self.wait(wait * 1000)?;
            }
            self.wait(PAUSE_MS)?;
            let mut cmd = Command::new(&self.tools.curl);
            cmd.args(["-sS", "-L", "--max-time", "180", "--proto", "=https,http", "--max-filesize", "300000000", "-A", UA, "-w", "%{http_code}"]);
            cmd.arg("-o").arg(&body_file).arg(url);
            let out = cmd.output().map_err(|e| format!("cannot run curl: {e}"))?;
            let code = String::from_utf8_lossy(&out.stdout).trim().to_string();
            // Refused to curl: from here on, through Chrome (unless told to use curl only).
            if self.via == Via::Auto && (code == "403" || code == "429") && self.chrome().is_some() {
                let _ = std::fs::remove_file(&body_file);
                (self.log)(&format!("The shop refuses curl (HTTP {code}); switching to Chrome"));
                self.via = Via::Browser;
                return self.fetch(url, to);
            }
            if code == "429" || code == "503" {
                continue;
            }
            if !out.status.success() || !code.starts_with('2') {
                let _ = std::fs::remove_file(&body_file);
                return Err(format!("could not fetch {url}: HTTP {code} {}", String::from_utf8_lossy(&out.stderr).trim()));
            }
            let body = read_body(&body_file)?;
            // A robot check served as an ordinary page: from here on, through Chrome.
            if to.is_none() && self.via == Via::Auto && self.chrome().is_some() {
                if let Some(why) = looks_blocked(&String::from_utf8_lossy(&body)) {
                    (self.log)(&format!("The shop showed a robot check ({why}); switching to Chrome"));
                    self.via = Via::Browser;
                    return self.fetch(url, to);
                }
            }
            return Ok(body);
        }
        Err(format!("could not fetch {url}: the shop kept asking to slow down (HTTP 429); try again later"))
    }

    fn text(&mut self, url: &str) -> Result<String, String> {
        Ok(String::from_utf8_lossy(&self.fetch(url, None)?).into_owned())
    }

    fn file(&mut self, url: &str, to: &Path) -> Result<(), String> {
        self.fetch(url, Some(to)).map(|_| ())
    }
}

/// Why a page looks like a robot check or an access wall rather than the page asked for (a
/// small page saying so); `None`: it looks like a page.
pub fn looks_blocked(html: &str) -> Option<&'static str> {
    let low = html.to_lowercase();
    if low.contains("/errors/validatecaptcha") || low.contains("type the characters you see") || low.contains("api-services-support@amazon") {
        return Some("a captcha");
    }
    // Only a small page: a real page may mention these words.
    if html.len() > 60_000 {
        return None;
    }
    const SIGNS: [(&str, &str); 12] = [
        ("ショッピングを続ける", "Amazon's \"continue shopping\" page"),
        ("continue shopping", "a \"continue shopping\" page"),
        ("captcha", "a captcha"),
        ("are you a human", "a human check"),
        ("verify you are human", "a human check"),
        ("are you a robot", "a robot check"),
        ("ロボットではありません", "a robot check"),
        ("人机验证", "a robot check"),
        ("access denied", "access denied"),
        ("just a moment...", "a browser check"),
        ("checking your browser", "a browser check"),
        ("enable javascript and cookies", "a browser check"),
    ];
    let text = crate::product_import::visible_text(html).to_lowercase();
    SIGNS.iter().find(|(w, _)| text.contains(w) || low.contains(&format!("<title>{w}"))).map(|(_, why)| *why)
}

/// A picture's address at full size where the shop puts the size in it (Amazon's
/// `…/images/I/41Whp._AC_US40_.jpg` is a 40 px copy; `._AC_SL1500_` asks for up to 1500 px).
pub fn full_size(url: &str) -> String {
    if url.contains("media-amazon.com/images/I/") || url.contains("images-amazon.com/images/I/") {
        if let Ok(re) = regex::Regex::new(r"\._[^/]*?_\.(jpg|jpeg|png|webp|gif)$") {
            return re.replace(url, "._AC_SL1500_.$1").into_owned();
        }
    }
    url.to_string()
}

/// Pictures a page says have a larger version elsewhere (Amazon's gallery: each entry's
/// `"thumb"` and `"large"` are small copies of its `"hiRes"`, a picture with another name), as
/// full-size address → full-size address of the larger one.
pub fn larger_versions(html: &str) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    let Ok(entry) = regex::Regex::new(r#"\{"hiRes":"(https?://[^"]+)"([^{}]*)"#) else { return out };
    let Ok(small) = regex::Regex::new(r#""(?:thumb|large)":"(https?://[^"]+)""#) else { return out };
    for c in entry.captures_iter(html) {
        let big = full_size(&c[1]);
        for s in small.captures_iter(&c[2]) {
            out.insert(full_size(&s[1]), big.clone());
        }
    }
    out
}

/// A page's pictures at their largest: full-size addresses, small copies replaced by their
/// larger versions ([`larger_versions`]), then the large ones named outside `<img src>`, no
/// repeats.
pub fn largest(html: &str, images: &mut Vec<product_import::PageImage>) {
    let larger = larger_versions(html);
    for i in images.iter_mut() {
        let u = full_size(&i.url);
        i.url = larger.get(&u).cloned().unwrap_or(u);
    }
    for u in extra_pictures(html) {
        if !images.iter().any(|i| i.url == u) {
            images.push(product_import::PageImage { url: u, alt: String::new(), at: 0 });
        }
    }
    let mut seen = std::collections::HashSet::new();
    images.retain(|i| seen.insert(i.url.clone()));
}

/// Large pictures a page names outside `<img src>`: `data-old-hires`, the keys of
/// `data-a-dynamic-image`, and `"hiRes":"…"` in its scripts (Amazon), at full size.
pub fn extra_pictures(html: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |u: &str| {
        let u = full_size(&u.replace("\\/", "/"));
        if u.starts_with("http") && !out.contains(&u) {
            out.push(u);
        }
    };
    if let Ok(re) = regex::Regex::new(r#"data-old-hires="(https?://[^"]+)""#) {
        for c in re.captures_iter(html) {
            push(&c[1]);
        }
    }
    if let Ok(re) = regex::Regex::new(r#""hiRes":"(https?://[^"]+)""#) {
        for c in re.captures_iter(html) {
            push(&c[1]);
        }
    }
    out
}

/// The page as it was read, beside `product.json` (recipes take their fields from it).
pub const PAGE_FILE: &str = "page.html";

/// Whether a page picture passes `skip_alt` / `skip_url`.
pub fn keep_picture(opts: &ImportOptions, url: &str, alt: &str) -> bool {
    let low = |s: &str| s.to_lowercase();
    !opts.skip_alt.iter().any(|w| low(alt).contains(&low(w)) || low(url).contains(&low(w))) && !opts.skip_url.iter().any(|w| low(url).contains(&low(w)))
}

/// The addresses of the pictures inside the first element `css` finds (`src`, `data-src`,
/// the largest of `srcset`).
pub fn pictures_inside(page_url: &str, html: &str, css: &str) -> Vec<String> {
    let Ok(sel) = scraper::Selector::parse(css) else { return Vec::new() };
    let Ok(img) = scraper::Selector::parse("img, source") else { return Vec::new() };
    let doc = scraper::Html::parse_document(html);
    let Some(el) = doc.select(&sel).next() else { return Vec::new() };
    let mut out = Vec::new();
    let larger = larger_versions(html);
    let mut add = |u: String| {
        let u = full_size(&u);
        out.push(larger.get(&u).cloned().unwrap_or(u));
    };
    for i in el.select(&img) {
        for attr in ["src", "data-src", "data-original", "data-lazy-src"] {
            if let Some(u) = i.value().attr(attr).and_then(|v| product_import::absolute(page_url, v)) {
                add(u);
            }
        }
        for attr in ["srcset", "data-srcset"] {
            if let Some(set) = i.value().attr(attr) {
                for u in set.split(',').filter_map(|p| p.split_whitespace().next()).filter_map(|v| product_import::absolute(page_url, v)) {
                    add(u);
                }
            }
        }
    }
    out
}

/// Two addresses of one picture (the query and the size suffix aside).
fn same_picture(a: &str, b: &str) -> bool {
    let base = |s: &str| s.split(['?', '#']).next().unwrap_or(s).to_string();
    let (a, b) = (base(a), base(b));
    a == b || a.ends_with(&b) || b.ends_with(&a)
}

/// The message of an import stopped by its `cancelled`.
pub const CANCELLED: &str = "The import was stopped.";

/// Width, height (and duration for a clip) of a media file, by ffprobe.
fn probe(ffprobe: &Path, file: &Path) -> Option<(u32, u32, Option<f64>, String)> {
    let out = Command::new(ffprobe)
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
pub fn shopify_currency(html: &str) -> Option<String> {
    let i = html.find("Shopify.currency")?;
    let rest = &html[i..(i + 200).min(html.len())];
    let j = rest.find("\"active\":\"")? + 10;
    Some(rest[j..].chars().take_while(|c| c.is_ascii_alphabetic()).collect()).filter(|c: &String| c.len() == 3)
}

/// Reads the product page `url` into `out` (see the module docs). `log` gets a line per step;
/// `cancelled` is asked between files (the import then fails with [`CANCELLED`]).
pub fn import(url: &str, out: &Path, opts: &ImportOptions, tools: &Tools, log: &mut dyn FnMut(&str), cancelled: &dyn Fn() -> bool) -> Result<Imported, String> {
    let url = url.trim().to_string();
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err("Give the page's address (https://…).".into());
    }
    std::fs::create_dir_all(out).map_err(|e| format!("cannot make {}: {e}", out.display()))?;
    let scratch = std::env::temp_dir().join(format!("vimmer-product-{}-{}", std::process::id(), unique()));
    std::fs::create_dir_all(&scratch).map_err(|e| e.to_string())?;
    let mut f = Fetcher { via: opts.via, tools, browser: None, log, cancelled, scratch: scratch.clone() };
    let result = import_with(&url, out, opts, &mut f);
    drop(f);
    let _ = std::fs::remove_dir_all(&scratch);
    let _ = std::fs::remove_dir_all(out.join(".download"));
    result
}

/// The HTML of one page (a list page), fetched as an import fetches (`wait_css`: as Chrome
/// shows it).
pub fn fetch_page(url: &str, via: Via, wait_css: Option<&str>, tools: &Tools, log: &mut dyn FnMut(&str), cancelled: &dyn Fn() -> bool) -> Result<String, String> {
    let scratch = std::env::temp_dir().join(format!("vimmer-page-{}-{}", std::process::id(), unique()));
    std::fs::create_dir_all(&scratch).map_err(|e| e.to_string())?;
    let mut f = Fetcher { via, tools, browser: None, log, cancelled, scratch: scratch.clone() };
    let html = match wait_css {
        Some(css) => f.rendered(url, css),
        None => f.text(url),
    };
    drop(f);
    let _ = std::fs::remove_dir_all(&scratch);
    html
}

/// A folder name for a page's import: its host and path (`kinujo.jp_zh_pages_products_mini`),
/// so reading the same page again reuses its pictures.
pub fn folder_name(url: &str) -> String {
    let rest = url.trim().split("://").nth(1).unwrap_or(url).split(['?', '#']).next().unwrap_or("");
    let mut out = String::new();
    for c in rest.chars() {
        if c.is_ascii_alphanumeric() || c == '-' || c == '.' {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let out: String = out.trim_matches(['_', '.']).chars().take(80).collect();
    if out.is_empty() {
        "page".into()
    } else {
        out
    }
}

fn import_with(url: &str, out: &Path, opts: &ImportOptions, f: &mut Fetcher) -> Result<Imported, String> {
    let url = url.to_string();
    (f.log)(&format!("Reading {url}"));
    let html = match &opts.wait_css {
        Some(css) => f.rendered(&url, css)?,
        None => f.text(&url)?,
    };
    std::fs::write(out.join(PAGE_FILE), &html).map_err(|e| e.to_string())?;
    if let Some(why) = looks_blocked(&html) {
        return Err(format!(
            "The shop showed a robot check instead of the page ({why}). Nothing was used. Try again later, or read it through Chrome (it is used when installed)."
        ));
    }
    let mut facts = page_facts(&url, &html);
    largest(&html, &mut facts.images);
    facts.images.retain(|i| keep_picture(opts, &i.url, &i.alt));
    if let Some(css) = &opts.only_in_css {
        let inside = pictures_inside(&url, &html, css);
        facts.images.retain(|i| inside.iter().any(|u| same_picture(u, &i.url)));
    }
    // The product: the shop's own data when it is a Shopify shop, else the page's schema.org mark.
    let mut platform = "page";
    let mut product: Option<Product> = None;
    if let Some(file) = &opts.shop_data {
        let text = std::fs::read_to_string(file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        let v: Value = serde_json::from_str(&text).map_err(|e| format!("{} is not the shop's product JSON: {e}", file.display()))?;
        let handle = v["handle"].as_str().unwrap_or("");
        let link = if url.contains("/products/") || handle.is_empty() { url.split(['?', '#']).next().unwrap_or(&url).to_string() } else { main_product_link(&url, &facts.title, &facts.product_links).unwrap_or_else(|| url.clone()) };
        product = Some(product_import::shopify_product(&v, &link, shopify_currency(&html).as_deref()));
        platform = "shopify";
        (f.log)(&format!("Shopify product from {}", file.display()));
    } else if facts.shopify {
        let link = if url.contains("/products/") { Some(url.split(['?', '#']).next().unwrap_or(&url).to_string()) } else { main_product_link(&url, &facts.title, &facts.product_links) };
        if let Some(link) = link {
            match f.text(&format!("{link}.js")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) {
                Some(v) => {
                    product = Some(product_import::shopify_product(&v, &link, shopify_currency(&html).as_deref()));
                    platform = "shopify";
                    (f.log)(&format!("Shopify product: {link}"));
                }
                None => (f.log)(&format!("warning: {link}.js could not be read; using the page")),
            }
        }
    }
    f.check()?;
    if product.is_none() {
        if let Some(ld) = facts.ld_products.first() {
            product = Some(product_import::ld_product(ld, &url));
            platform = "schema.org";
        }
    }
    let product = product.unwrap_or_else(|| Product { name: facts.title.clone(), description: facts.description.clone(), url: url.clone(), ..Product::default() });

    // Media: the shop's pictures first, then the page's (og:image last).
    let media = out.join("assets").join("product");
    std::fs::create_dir_all(&media).map_err(|e| e.to_string())?;
    let tmp = out.join(".download");
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let mut sources: Vec<(String, String, &str)> = product.images.iter().map(|i| (i.url.clone(), i.alt.clone(), "product")).collect();
    sources.extend(facts.images.iter().map(|i| (i.url.clone(), i.alt.clone(), "page")));
    if let Some(og) = &facts.og_image {
        sources.push((og.clone(), String::new(), "og"));
    }
    // Pictures already fetched into this folder (an earlier import) are used again.
    let keep = f.scratch.join("earlier");
    let earlier: Vec<(String, PathBuf)> = std::fs::read_to_string(out.join("product.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|d| d["pictures"].as_array().cloned())
        .into_iter()
        .flatten()
        .filter_map(|p| Some((p["url"].as_str()?.to_string(), out.join(p["file"].as_str()?))))
        .filter(|(_, f)| f.is_file())
        .enumerate()
        .filter_map(|(k, (u, file))| {
            std::fs::create_dir_all(&keep).ok()?;
            let copy = keep.join(format!("{k}"));
            std::fs::copy(&file, &copy).ok().map(|_| (u, copy))
        })
        .collect();
    let mut marks: Vec<(usize, String)> = Vec::new();
    let mut pictures: Vec<Value> = Vec::new();
    let mut page_count = 0;
    let mut sizes_seen: Vec<(u32, u32, u64)> = Vec::new();
    let total = sources.iter().filter(|s| s.2 == "product").count() + facts.images.len().min(opts.max_pictures) + usize::from(facts.og_image.is_some());
    for (k, (src, alt, from)) in sources.iter().enumerate() {
        if *from != "product" && page_count >= opts.max_pictures {
            break;
        }
        f.check()?;
        (f.log)(&format!("Picture {} of about {total}", k + 1));
        let raw = tmp.join(format!("{k}"));
        if let Some((_, file)) = earlier.iter().find(|(u, _)| u == src) {
            std::fs::copy(file, &raw).map_err(|e| e.to_string())?;
        } else if let Err(e) = f.file(src, &raw) {
            if e == CANCELLED {
                return Err(e);
            }
            (f.log)(&format!("warning: {e}"));
            continue;
        }
        // ffmpeg does not read SVG: such a file is drawn here.
        if let Some(svg) = std::fs::read(&raw).ok().and_then(|b| crate::drawings::of_file(&b)) {
            let Some(pic) = crate::drawings::draw(&svg) else { continue };
            pic.save_with_format(&raw, image::ImageFormat::Png).map_err(|e| e.to_string())?;
        }
        let Some((w, h, _, pix)) = probe(&f.tools.ffprobe, &raw) else { continue };
        if w.max(h) < opts.min_side {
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
        let status = Command::new(&f.tools.ffmpeg)
            .args(["-y", "-v", "error", "-i"])
            .arg(&raw)
            .args(if alpha { vec!["-frames:v", "1"] } else { vec!["-frames:v", "1", "-q:v", "2"] })
            .arg(&file)
            .status()
            .map_err(|e| format!("cannot run ffmpeg ({}): {e}", f.tools.ffmpeg.display()))?;
        if !status.success() {
            continue;
        }
        if *from != "product" {
            page_count += 1;
        }
        let id = picture_id(pictures.len());
        if *from == "page" {
            if let Some(img) = facts.images.get(k - product.images.len()).filter(|i| i.at > 0) {
                marks.push((img.at, id.clone()));
            }
        }
        pictures.push(json!({"id": id, "file": format!("assets/product/{name}"), "url": src, "alt": alt, "width": w, "height": h, "from": from}));
    }
    // The illustrations in the page's HTML itself: they have no address.
    let mut drawn = 0;
    for d in if opts.only_in_css.is_none() { crate::drawings::in_page(&html) } else { Vec::new() } {
        if drawn >= MAX_DRAWINGS {
            break;
        }
        f.check()?;
        if !keep_picture(opts, "", &d.alt) {
            continue;
        }
        let Some(pic) = crate::drawings::draw(&d.svg) else { continue };
        drawn += 1;
        let name = format!("drawing-{drawn:02}.png");
        pic.save(media.join(&name)).map_err(|e| format!("cannot write {name}: {e}"))?;
        let id = picture_id(pictures.len());
        marks.push((d.at, id.clone()));
        pictures.push(json!({"id": id, "file": format!("assets/product/{name}"), "url": url, "alt": d.alt, "width": pic.width(), "height": pic.height(), "from": "drawing"}));
    }
    let mut clips: Vec<Value> = Vec::new();
    for (k, src) in facts.videos.iter().take(opts.max_clips).enumerate() {
        f.check()?;
        (f.log)(&format!("Clip {} of {}", k + 1, facts.videos.len().min(opts.max_clips)));
        let file = media.join(format!("clip-{:02}.mp4", k + 1));
        if let Err(e) = f.file(src, &file) {
            if e == CANCELLED {
                return Err(e);
            }
            (f.log)(&format!("warning: {e}"));
            continue;
        }
        let Some((w, h, d, _)) = probe(&f.tools.ffprobe, &file) else { continue };
        clips.push(json!({"file": format!("assets/product/clip-{:02}.mp4", k + 1), "url": src, "width": w, "height": h, "duration_s": d}));
    }
    let doc = json!({
        "schema": "vimmer-product/1",
        "source": url,
        "platform": platform,
        "product": product,
        "page": {"title": facts.title, "description": facts.description, "text": facts.text, "text_marked": marked_text(&html, &marks), "footnotes": footnotes(&facts.text)},
        "pictures": pictures,
        "clips": clips,
    });
    let text = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())? + "\n";
    std::fs::write(out.join("product.json"), text).map_err(|e| e.to_string())?;
    Ok(Imported {
        name: product.name.clone(),
        platform: platform.into(),
        price: product.price.map(|p| product_import::price_text(p, product.currency.as_deref())),
        pictures: pictures.len(),
        clips: clips.len(),
        footnotes: doc["page"]["footnotes"].as_array().map_or(0, Vec::len),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_robot_check_is_told_from_a_page() {
        let amazon = "<html><body><p>下のボタンをクリックしてショッピングを続けてください</p><form action=\"/errors/validateCaptcha\"><button>ショッピングを続ける</button></form></body></html>";
        assert_eq!(looks_blocked(amazon), Some("a captcha"));
        assert_eq!(looks_blocked("<html><body><h1>Just a moment...</h1></body></html>"), Some("a browser check"));
        assert_eq!(looks_blocked("<html><title>Silk Dryer</title><body><h1>Silk Dryer</h1><p>Fast drying.</p></body></html>"), None);
        // A real page may mention these words: only a small page counts.
        let big = format!("<html><body><p>continue shopping</p>{}</body></html>", "<p>words</p>".repeat(10_000));
        assert_eq!(looks_blocked(&big), None);
    }

    #[test]
    fn amazon_pictures_are_asked_for_at_full_size() {
        assert_eq!(full_size("https://m.media-amazon.com/images/I/41WhpwVi59L._AC_US40_.jpg"), "https://m.media-amazon.com/images/I/41WhpwVi59L._AC_SL1500_.jpg");
        assert_eq!(full_size("https://m.media-amazon.com/images/I/51+ubqaSNcL._AC_SL1000_.jpg"), "https://m.media-amazon.com/images/I/51+ubqaSNcL._AC_SL1500_.jpg");
        assert_eq!(full_size("https://shop.example/a._AC_US40_.jpg"), "https://shop.example/a._AC_US40_.jpg", "only Amazon's");
        let html = r#"<img data-old-hires="https://m.media-amazon.com/images/I/A1._AC_SL1000_.jpg"><script>{"hiRes":"https://m.media-amazon.com/images/I/A1._AC_SL1000_.jpg"},{"hiRes":"https://m.media-amazon.com/images/I/B2._AC_SL1000_.jpg"}</script>"#;
        assert_eq!(extra_pictures(html), ["https://m.media-amazon.com/images/I/A1._AC_SL1500_.jpg", "https://m.media-amazon.com/images/I/B2._AC_SL1500_.jpg"]);
        let gallery = r#"<script>[{"hiRes":"https://m.media-amazon.com/images/I/51big._AC_SL1000_.jpg","thumb":"https://m.media-amazon.com/images/I/41sm._AC_US40_.jpg","large":"https://m.media-amazon.com/images/I/41sm._AC_.jpg","main":{}}]</script>"#;
        let mut images = vec![product_import::PageImage { url: "https://m.media-amazon.com/images/I/41sm._AC_US40_.jpg".into(), alt: String::new(), at: 9 }];
        largest(gallery, &mut images);
        assert_eq!(images.iter().map(|i| i.url.as_str()).collect::<Vec<_>>(), ["https://m.media-amazon.com/images/I/51big._AC_SL1500_.jpg"], "the thumbnail becomes its large version, once");
    }

    #[test]
    fn the_currency_is_read_from_the_shops_script() {
        assert_eq!(shopify_currency(r#"<script>Shopify.currency = {"active":"JPY","rate":"1.0"};</script>"#).as_deref(), Some("JPY"));
        assert_eq!(shopify_currency("<p>no shop</p>"), None);
    }

    #[test]
    fn a_page_that_is_not_a_web_address_is_refused_before_anything_runs() {
        let dir = std::env::temp_dir().join(format!("vimmer-fetch-test-{}", unique()));
        let mut lines = Vec::new();
        let err = import("kinujo.jp/products/x", &dir, &ImportOptions::default(), &Tools::default(), &mut |l| lines.push(l.to_string()), &|| false).unwrap_err();
        assert!(err.contains("https://"), "{err}");
        assert!(lines.is_empty() && !dir.exists());
    }

    #[test]
    fn a_cancelled_import_stops_before_fetching() {
        let dir = std::env::temp_dir().join(format!("vimmer-fetch-test-{}", unique()));
        let tools = Tools { curl: "/nonexistent/curl".into(), ..Tools::default() };
        let err = import("https://example.com/p", &dir, &ImportOptions::default(), &tools, &mut |_| {}, &|| true).unwrap_err();
        assert_eq!(err, CANCELLED);
        assert!(!dir.join(".download").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
