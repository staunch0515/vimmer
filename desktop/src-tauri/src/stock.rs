//! Free stock pictures and clips in the Assets panel ("Stock…"): search Pexels and Pixabay, and
//! bring a result into the project with its credit. The requests, answers and credits are
//! `vimmer_media::stock`; this module sends them.
//!
//! - **Keys**: `PEXELS_API_KEY` / `PIXABAY_API_KEY`, from this process's environment or the
//!   login shell (`~/.zshrc`), like the Anthropic key ([`crate::api_key`]). Kept in memory only,
//!   never written, logged or put in an error ([`crate::api_key::scrub`]).
//! - **Requests** go through the system's `curl`, its URL and headers given on stdin (`-K -`),
//!   so a key never appears in a process list.
//! - **Cache**: an answer is kept for 24 hours (Pixabay asks for that; it also spares Pexels'
//!   hourly limit) under the app's cache folder, by a hash of the request.
//! - **Bringing in**: the file is downloaded to a temporary folder, imported like a file the user
//!   chose (`assets/`, a media id, preview files), and its credit is written to the project's
//!   `credits.json` by media id, so a rename keeps it.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};
use vimmer_media::stock::{self, Credit, Provider, StockItem, StockPage, StockQuery};

use crate::api_key::{scrub, shell_var};
use crate::project_assets::ImportedAsset;
use crate::studio::{blocking, studio};

/// Keys read from the login shell, by variable (memory only; only found keys are kept, so adding
/// one to `~/.zshrc` works without restarting).
static SHELL_KEYS: Mutex<BTreeMap<&'static str, String>> = Mutex::new(BTreeMap::new());

/// The key of `p`, or `None`.
pub fn key(p: Provider) -> Option<String> {
    if let Some(k) = std::env::var(p.key_var()).ok().filter(|k| !k.trim().is_empty()) {
        return Some(k.trim().to_string());
    }
    if let Some(k) = SHELL_KEYS.lock().ok().and_then(|m| m.get(p.key_var()).cloned()) {
        return Some(k);
    }
    let found = shell_var(p.key_var())?;
    if let Ok(mut m) = SHELL_KEYS.lock() {
        m.insert(p.key_var(), found.clone());
    }
    Some(found)
}

/// How long an answer is kept.
pub const CACHE_FOR: Duration = Duration::from_secs(24 * 3600);
/// The most a downloaded file may weigh.
pub const MAX_DOWNLOAD_BYTES: u64 = 400 * 1024 * 1024;

/// The curl config that fetches `req` (one `url` and its headers; values quoted for curl).
pub fn curl_config(req: &stock::Request) -> String {
    let quote = |v: &str| format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\""));
    let mut out = format!("url = {}\n", quote(&req.url));
    for (k, v) in &req.headers {
        out.push_str(&format!("header = {}\n", quote(&format!("{k}: {v}"))));
    }
    out
}

/// Runs curl with `config` on stdin and `args`; its stdout, or an error without the key.
fn curl(config: &str, args: &[&str], secret: &str) -> Result<Vec<u8>, String> {
    let mut child = Command::new("curl")
        .args(["-sS", "-f", "-L", "--max-time", "120", "--proto", "=https", "-K", "-"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not run curl: {e}"))?;
    child.stdin.take().ok_or("curl has no input")?.write_all(config.as_bytes()).map_err(|e| e.to_string())?;
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(scrub(&why, Some(secret)));
    }
    Ok(out.stdout)
}

/// What curl's failure means to a user.
fn explain(p: Provider, why: &str) -> String {
    if why.contains("401") || why.contains("403") {
        format!("{} did not accept the key in {}. Check it in {}.", p.name(), p.key_var(), vimmer_media::platform::var_home())
    } else if why.contains("429") {
        format!("{} says too many searches for now; try again in a few minutes.", p.name())
    } else {
        format!("Could not reach {}: {why}", p.name())
    }
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// A short, stable name for a request (the key is part of what is hashed, never of the name).
fn cache_name(req: &stock::Request) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    req.url.hash(&mut h);
    req.headers.hash(&mut h);
    format!("{:016x}.json", h.finish())
}

/// Searches with the cache in `cache` (`None`: no cache).
pub fn search_with(q: &StockQuery, key: &str, cache: Option<&Path>) -> Result<StockPage, String> {
    if q.text.trim().is_empty() {
        return Err("Type what to look for.".into());
    }
    let req = stock::request(q, key);
    let cached = cache.map(|c| c.join(cache_name(&req)));
    let fresh = |f: &Path| fs::metadata(f).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|age| age < CACHE_FOR));
    let body = match cached.as_deref().filter(|f| fresh(f)) {
        Some(f) => fs::read_to_string(f).map_err(|e| e.to_string())?,
        None => {
            let bytes = curl(&curl_config(&req), &[], key).map_err(|why| explain(q.provider, &why))?;
            let text = String::from_utf8_lossy(&bytes).into_owned();
            if let Some(f) = cached.as_deref() {
                if let Some(parent) = f.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                let _ = fs::write(f, &text);
            }
            text
        }
    };
    stock::parse(q, &body)
}

/// Which libraries have a key.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StockStatus {
    pub pexels: bool,
    pub pixabay: bool,
}

#[tauri::command]
pub async fn stock_status() -> Result<StockStatus, String> {
    blocking(|| Ok(StockStatus { pexels: key(Provider::Pexels).is_some(), pixabay: key(Provider::Pixabay).is_some() })).await
}

#[tauri::command]
pub async fn stock_search(app: AppHandle, query: StockQuery) -> Result<StockPage, String> {
    let cache = app.path().app_cache_dir().ok().map(|d| d.join("stock"));
    blocking(move || {
        let k = key(query.provider).ok_or_else(|| format!("No {} key: {} (a free key from {}).", query.provider.name(), vimmer_media::platform::set_var_hint(query.provider.key_var()), query.provider.home()))?;
        search_with(&query, &k, cache.as_deref())
    })
    .await
}

/// `<project>/credits.json`: stock files' credits by media id.
pub const CREDITS_FILE: &str = "credits.json";

#[derive(Debug, Default, Serialize, Deserialize)]
struct CreditsFile {
    #[serde(default)]
    assets: BTreeMap<String, Credit>,
}

/// The credits of project `dir`, by media id (none when the file is absent or unreadable).
pub fn credits(dir: &Path) -> BTreeMap<String, Credit> {
    fs::read_to_string(dir.join(CREDITS_FILE)).ok().and_then(|t| serde_json::from_str::<CreditsFile>(&t).ok()).map(|f| f.assets).unwrap_or_default()
}

/// `credit` recorded for media `id` of project `dir`.
pub fn add_credit(dir: &Path, id: &str, credit: Credit) -> Result<(), String> {
    let mut file = CreditsFile { assets: credits(dir) };
    file.assets.insert(id.to_string(), credit);
    let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())? + "\n";
    vimmer_media::write_atomic(&dir.join(CREDITS_FILE), text.as_bytes()).map_err(|e| format!("Could not write the credits: {e}"))
}

/// Downloads `item` into `work` (its file name from the item); the downloaded file.
pub fn download(item: &StockItem, work: &Path) -> Result<PathBuf, String> {
    if !item.download.starts_with("https://") {
        return Err("Not a download address.".into());
    }
    fs::create_dir_all(work).map_err(|e| e.to_string())?;
    let file = work.join(stock::file_name(item));
    let req = stock::Request { url: item.download.clone(), headers: Vec::new() };
    let max = MAX_DOWNLOAD_BYTES.to_string();
    let out = file.display().to_string();
    curl(&curl_config(&req), &["--max-filesize", &max, "-o", &out], "").map_err(|why| explain(item.provider, &why))?;
    if fs::metadata(&file).map(|m| m.len()).unwrap_or(0) == 0 {
        return Err(format!("{} sent an empty file.", item.provider.name()));
    }
    Ok(file)
}

/// Brings `item` into project `dir`: downloaded, imported, its credit kept.
#[tauri::command]
pub async fn stock_import(app: AppHandle, dir: String, item: StockItem) -> Result<ImportedAsset, String> {
    let studio = studio(&app)?;
    let project = dir.clone();
    let work = app.path().app_cache_dir().map_err(|e| format!("No cache folder: {e}"))?.join("stock-downloads").join(format!("{}", now_ms()));
    let imported = blocking(move || {
        let file = download(&item, &work)?;
        let result = studio.import_assets(&dir, &[file.display().to_string()]);
        let _ = fs::remove_dir_all(&work);
        let mut imported = result?.into_iter().next().ok_or("Nothing was imported.")?;
        let p = studio.project(&dir)?;
        if imported.id.is_none() {
            imported.id = studio.project_manifest(&p).ok().and_then(|m| m.index(Some(&p)).id_of(&imported.path).map(String::from));
        }
        if let Some(id) = &imported.id {
            add_credit(&p, id, Credit::of(&item, now_ms()))?;
        }
        Ok(imported)
    })
    .await?;
    crate::media::refresh_in_background(&app, project);
    Ok(imported)
}

/// Whether `url` may be opened from the Stock dialog: an https page of Pexels or Pixabay (the
/// credit and "provided by" links).
pub fn openable(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    ["pexels.com", "pixabay.com"].iter().any(|d| host == *d || host.ends_with(&format!(".{d}"))) && !url.contains(['"', '\\', ' '])
}

/// Opens a Pexels or Pixabay page in the user's browser.
#[tauri::command]
pub fn stock_open(url: String) -> Result<(), String> {
    if !openable(&url) {
        return Err("Only Pexels and Pixabay pages open from here.".into());
    }
    crate::platform::open_url(&url).map_err(|e| format!("Could not open the page: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use vimmer_media::stock::{Orientation, StockKind};

    #[test]
    fn only_the_libraries_pages_open() {
        assert!(openable("https://www.pexels.com/@joey") && openable("https://pixabay.com/users/Ann-9/"));
        assert!(!openable("http://www.pexels.com/") && !openable("https://pexels.com.evil.test/") && !openable("https://evil.test/?pexels.com"));
    }

    #[test]
    fn the_key_goes_to_curl_on_stdin_quoted() {
        let req = stock::Request { url: "https://api.pexels.com/v1/search?query=a+b".into(), headers: vec![("Authorization".into(), "k\"ey".into())] };
        assert_eq!(curl_config(&req), "url = \"https://api.pexels.com/v1/search?query=a+b\"\nheader = \"Authorization: k\\\"ey\"\n");
    }

    #[test]
    fn an_answer_is_cached_for_a_day_and_credits_are_kept_by_id() {
        let dir = std::env::temp_dir().join(format!("vimmer-stock-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let q = StockQuery { provider: Provider::Pixabay, kind: StockKind::Image, text: "harbour".into(), orientation: Some(Orientation::Landscape), page: 1 };
        // A cached answer is used without asking (the key here would fail anywhere).
        let req = stock::request(&q, "nokey");
        let cache = dir.join("cache");
        fs::create_dir_all(&cache).unwrap();
        fs::write(cache.join(cache_name(&req)), r#"{"totalHits":1,"hits":[{"id":7,"pageURL":"https://pixabay.com/p-7/","tags":"sea","largeImageURL":"https://pixabay.com/get/x_1280.jpg","webformatURL":"https://pixabay.com/get/x_640.jpg","imageWidth":2560,"imageHeight":1440,"user_id":9,"user":"Ann"}]}"#).unwrap();
        let page = search_with(&q, "nokey", Some(&cache)).unwrap();
        assert_eq!(page.items[0].alt, "sea");
        assert!(search_with(&StockQuery { text: " ".into(), ..q.clone() }, "k", None).unwrap_err().contains("Type what"));
        // Credits by media id, kept across writes.
        add_credit(&dir, "m_00000001", Credit::of(&page.items[0], 1)).unwrap();
        add_credit(&dir, "m_00000002", Credit::of(&page.items[0], 2)).unwrap();
        let c = credits(&dir);
        assert_eq!((c.len(), c["m_00000001"].credit.as_str()), (2, "Photo by Ann on Pixabay"));
        assert!(download(&StockItem { download: "http://x".into(), ..page.items[0].clone() }, &dir).unwrap_err().contains("Not a download"));
        let _ = fs::remove_dir_all(&dir);
    }
}
