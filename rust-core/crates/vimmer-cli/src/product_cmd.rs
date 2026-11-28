//! `vimmer product import <url> -o <dir>`: a product from its web page, ready for a product
//! video (`vimmer_storyboard::product_import` reads; this fetches).
//!
//! Writes `<dir>/product.json` (the product: name, brand, kind, price, variants and options; the
//! page's title, description, text and footnotes; every picture and clip with its file, source,
//! size and alt text) and the media under `<dir>/assets/product/` (pictures as JPEG, or PNG when
//! they have transparency; clips as they are). Pictures smaller than `--min-side` px are left
//! out, as are repeats. Fetching uses the system's `curl`; nothing is sent anywhere else.
//!
//! Use it for your own shop or one that allowed you: the pictures and words are the shop's.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use clap::Parser;
use serde_json::{json, Value};
use vimmer_storyboard::product_import::{self, footnotes, main_product_link, page_facts, Product};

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
    },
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

/// Fetches `url` (to `to`, else to memory); the body when in memory.
fn fetch(url: &str, to: Option<&Path>) -> Result<Vec<u8>, String> {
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
    let Cmd::Import { url, out, min_side, max_pictures, max_clips } = cli.command;
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err("give the page's address (https://…)".into());
    }
    eprintln!("Reading {url}");
    let html = fetch_text(&url)?;
    let facts = page_facts(&url, &html);
    // The product: the shop's own data when it is a Shopify shop, else the page's schema.org mark.
    let mut platform = "page";
    let mut product: Option<Product> = None;
    if facts.shopify {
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
    let mut pictures: Vec<Value> = Vec::new();
    let mut page_count = 0;
    let mut sizes_seen: Vec<(u32, u32, u64)> = Vec::new();
    for (k, (src, alt, from)) in sources.iter().enumerate() {
        if *from != "product" && page_count >= max_pictures {
            break;
        }
        let raw = tmp.join(format!("{k}"));
        if let Err(e) = fetch_file(src, &raw) {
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
        pictures.push(json!({"file": format!("assets/product/{name}"), "url": src, "alt": alt, "width": w, "height": h, "from": from}));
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
    let doc = json!({
        "schema": "vimmer-product/1",
        "source": url,
        "platform": platform,
        "product": product,
        "page": {"title": facts.title, "description": facts.description, "text": facts.text, "footnotes": footnotes(&facts.text)},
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
