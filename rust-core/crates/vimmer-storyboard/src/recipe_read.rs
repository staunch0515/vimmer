//! A recipe's source, read: the fields its rules take out, the pictures (by id), the page's text.
//!
//! - A web page: fetched by [`crate::product_fetch::import`] (pictures, the page's text with
//!   `[P07]` marks, a shop's product data) into a folder, then the fields from the saved page.
//!   A page saved by hand (a sample) is read the same way without fetching anything: its
//!   pictures are then only addresses (no file, no size).
//! - A table (CSV, Excel) or JSON: one [`Source`] per row or item; a photo column becomes a
//!   picture.

use std::path::{Path, PathBuf};

use regex::Regex;
use scraper::{ElementRef, Html, Selector};
use serde_json::{json, Map, Value};

use crate::model::Language;
use crate::product_fetch::{self, ImportOptions, Tools};
use crate::product_import::{self, page_facts};
use crate::product_video::{self, picture_id};
use crate::recipe::{Field, FieldType, InputKind, Loaded, Recipe, Rule};

/// One picture of a source.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub id: String,
    /// The file (relative to [`Source::dir`], or absolute). `None`: not fetched (a sample).
    pub file: Option<String>,
    pub url: String,
    pub alt: String,
    pub width: u32,
    pub height: u32,
    /// `product`, `page`, `og`, `field`.
    pub from: String,
}

/// A source, read.
#[derive(Debug, Clone, Default)]
pub struct Source {
    /// The folder the pictures' files are relative to.
    pub dir: PathBuf,
    /// The page's address (a web page).
    pub url: Option<String>,
    /// Field id → value (text, number, or a list of texts). A field not found is not here.
    pub fields: Map<String, Value>,
    /// Fields Claude is to find: id → what to find.
    pub ask_claude: Vec<(String, String)>,
    /// Required fields not found (their labels).
    pub missing: Vec<String>,
    pub text: String,
    /// The text with `[P07]` where each picture stands.
    pub text_marked: String,
    pub pictures: Vec<Picture>,
    /// The import's `product.json` (a web page), for the shop's product data.
    pub doc: Value,
    /// A table row's line (for names and messages).
    pub line: Option<usize>,
}

impl Source {
    /// The language of the source's words.
    pub fn language(&self) -> Language {
        if !self.text.trim().is_empty() {
            return product_video::language_of(&self.text);
        }
        let all: Vec<String> = self.fields.values().map(|v| match v {
            Value::String(s) => s.clone(),
            Value::Array(a) => a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "),
            _ => String::new(),
        }).collect();
        let joined = all.join(" ");
        // Short data: a few kana or Han characters decide it.
        let kana = joined.chars().filter(|c| matches!(*c as u32, 0x3040..=0x30ff)).count();
        let han = joined.chars().filter(|c| matches!(*c as u32, 0x4e00..=0x9fff)).count();
        if kana > 0 && kana * 10 >= han {
            Language::Ja
        } else if han > 0 {
            Language::Zh
        } else {
            Language::En
        }
    }
}

/// Why a source cannot make a video of template `t` (checked before anything is paid for):
/// a required field not found, or no pictures when the template needs them.
pub fn unusable(s: &Source, t: &crate::template::Template) -> Option<String> {
    if !s.missing.is_empty() {
        return Some(format!("Not found in the source: {}.", s.missing.join(", ")));
    }
    let needs_pictures = t.meta.slots.iter().any(|x| x.kind == crate::template::SlotKind::Image && x.required);
    if needs_pictures && s.pictures.is_empty() {
        return Some("The source gave no pictures, and the video needs them.".into());
    }
    None
}

/// A `*` pattern as a regular expression (anchored).
pub fn wildcard(pattern: &str) -> String {
    format!("^{}$", pattern.split('*').map(regex::escape).collect::<Vec<_>>().join(".*"))
}

fn matches_any(patterns: &[String], url: &str) -> bool {
    patterns.iter().any(|p| Regex::new(&wildcard(p)).is_ok_and(|re| re.is_match(url)))
}

/// What a recipe does with an address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UrlUse {
    /// One video.
    Item,
    /// A list page: one video per link.
    List,
}

/// Whether the recipe takes `url`, and as what; the reason when not.
pub fn url_use(r: &Recipe, url: &str) -> Result<UrlUse, String> {
    let url = url.trim();
    if r.input.kind != InputKind::Url {
        return Err(format!("{} takes a file, not an address.", r.name));
    }
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err("Give the page's address (https://…).".into());
    }
    if let Some(list) = &r.input.list {
        if matches_any(&list.list_patterns, url) {
            return Ok(UrlUse::List);
        }
    }
    if r.input.url_patterns.is_empty() || matches_any(&r.input.url_patterns, url) {
        return Ok(UrlUse::Item);
    }
    Err(format!("{} takes addresses like {}.", r.name, r.input.url_patterns.join(" or ")))
}

/// The item links of a list page (absolute, without repeats, at most `max`).
pub fn list_links(r: &Recipe, page_url: &str, html: &str) -> Vec<String> {
    let Some(list) = &r.input.list else { return Vec::new() };
    let mut out: Vec<String> = Vec::new();
    let doc = Html::parse_document(html);
    let mut push = |u: String| {
        let u = u.split('#').next().unwrap_or(&u).to_string();
        if !out.contains(&u) {
            out.push(u);
        }
    };
    if let Some(css) = &list.item_links.css {
        if let Ok(sel) = Selector::parse(css) {
            for el in doc.select(&sel) {
                // The element itself or the first link inside it.
                let href = el.value().attr("href").map(str::to_string).or_else(|| {
                    let a = Selector::parse("a[href]").ok()?;
                    el.select(&a).next().and_then(|x| x.value().attr("href")).map(str::to_string)
                });
                if let Some(u) = href.and_then(|h| product_import::absolute(page_url, &h)) {
                    push(u);
                }
            }
        }
    }
    if let Some(p) = &list.item_links.pattern {
        if let (Ok(re), Ok(a)) = (Regex::new(&wildcard(p)), Selector::parse("a[href]")) {
            for el in doc.select(&a) {
                if let Some(u) = el.value().attr("href").and_then(|h| product_import::absolute(page_url, h)) {
                    if re.is_match(&u) {
                        push(u);
                    }
                }
            }
        }
    }
    out.truncate(list.max.unwrap_or(50));
    out
}

/// The import options a recipe's `read.fetch` gives.
pub fn import_options(r: &Recipe) -> ImportOptions {
    let f = &r.read.fetch;
    ImportOptions {
        min_side: f.pictures.min_side,
        max_pictures: f.pictures.max,
        max_clips: f.clips,
        shop_data: None,
        via: match f.via.as_str() {
            "browser" => product_fetch::Via::Browser,
            "curl" => product_fetch::Via::Curl,
            _ => product_fetch::Via::Auto,
        },
        skip_alt: f.pictures.skip_alt.clone(),
        skip_url: f.pictures.skip_url.clone(),
        only_in_css: f.pictures.only_in_css.clone(),
        wait_css: f.wait_css.clone(),
    }
}

/// Fetches the page `url` into `out` and reads it.
pub fn read_page(l: &Loaded, url: &str, out: &Path, tools: &Tools, log: &mut dyn FnMut(&str), cancelled: &dyn Fn() -> bool) -> Result<Source, String> {
    product_fetch::import(url, out, &import_options(&l.recipe), tools, log, cancelled)?;
    let out = &out.canonicalize().unwrap_or_else(|_| out.to_path_buf());
    let doc: Value = serde_json::from_str(&std::fs::read_to_string(out.join("product.json")).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let html = std::fs::read_to_string(out.join(product_fetch::PAGE_FILE)).map_err(|e| e.to_string())?;
    let pictures = doc["pictures"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(k, p)| Picture {
            id: p["id"].as_str().map_or_else(|| picture_id(k), str::to_string),
            file: p["file"].as_str().map(str::to_string),
            url: p["url"].as_str().unwrap_or("").into(),
            alt: p["alt"].as_str().unwrap_or("").into(),
            width: p["width"].as_u64().unwrap_or(0) as u32,
            height: p["height"].as_u64().unwrap_or(0) as u32,
            from: p["from"].as_str().unwrap_or("page").into(),
        })
        .collect();
    let mut s = Source {
        dir: out.to_path_buf(),
        url: Some(url.to_string()),
        text: doc["page"]["text"].as_str().unwrap_or("").into(),
        text_marked: doc["page"]["text_marked"].as_str().unwrap_or("").into(),
        pictures,
        doc,
        ..Source::default()
    };
    take_fields(&l.recipe, &mut s, Some(&html), None);
    Ok(s)
}

/// Reads a page saved by hand (`html`, whose address was `url`) without fetching anything: the
/// pictures are the page's, in order, as addresses only.
pub fn read_saved_page(l: &Loaded, html: &str, url: &str) -> Source {
    let opts = import_options(&l.recipe);
    let mut facts = page_facts(url, html);
    product_fetch::largest(html, &mut facts.images);
    facts.images.retain(|i| product_fetch::keep_picture(&opts, &i.url, &i.alt));
    if let Some(css) = &opts.only_in_css {
        let inside = product_fetch::pictures_inside(url, html, css);
        facts.images.retain(|i| inside.iter().any(|u| u.split('?').next() == i.url.split('?').next()));
    }
    let mut marks = Vec::new();
    let pictures: Vec<Picture> = facts
        .images
        .iter()
        .take(opts.max_pictures)
        .enumerate()
        .map(|(k, i)| {
            if i.at > 0 {
                marks.push((i.at, picture_id(k)));
            }
            Picture { id: picture_id(k), file: None, url: i.url.clone(), alt: i.alt.clone(), width: 0, height: 0, from: "page".into() }
        })
        .collect();
    let product = facts.ld_products.first().map(|ld| product_import::ld_product(ld, url));
    let mut s = Source {
        dir: l.dir.clone(),
        url: Some(url.to_string()),
        text: facts.text.clone(),
        text_marked: product_import::marked_text(html, &marks),
        pictures,
        doc: json!({"product": product}),
        ..Source::default()
    };
    take_fields(&l.recipe, &mut s, Some(html), None);
    s
}

/// An Excel day number as a date (`2026-12-25`, with ` 14:30` when it has a time).
fn excel_date(serial: f64) -> String {
    let minutes = (serial * 1440.0).round() as i64;
    let (days, m) = (minutes.div_euclid(1440), minutes.rem_euclid(1440));
    // Civil date from the days since 1970-01-01 (serial 25569), in 400-year eras from March 1st.
    let z = days - 25569 + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, mo) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let date = format!("{:04}-{mo:02}-{d:02}", yoe + era * 400 + i64::from(mo <= 2));
    match m {
        0 => date,
        // Before 1900: a time of day alone.
        _ if days == 0 => format!("{:02}:{:02}", m / 60, m % 60),
        _ => format!("{date} {:02}:{:02}", m / 60, m % 60),
    }
}

/// The cells of a table file as text, row by row: CSV or TSV; Excel and OpenDocument (`sheet`, or
/// the first one).
pub fn table_grid(sheet: Option<&str>, file: &Path) -> Result<Vec<Vec<String>>, String> {
    let ext = file.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    Ok(match ext.as_str() {
        "csv" | "txt" | "tsv" => {
            let text = std::fs::read_to_string(file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
            if ext == "tsv" {
                text.lines().map(|l| l.split('\t').map(str::to_string).collect()).collect()
            } else {
                crate::template_batch::parse_csv(&text)?
            }
        }
        "xlsx" | "xlsm" | "xls" | "ods" => {
            use calamine::{open_workbook_auto, Reader};
            let mut book = open_workbook_auto(file).map_err(|e| format!("cannot open {}: {e}", file.display()))?;
            let names = book.sheet_names().to_vec();
            let sheet = match sheet {
                Some(s) => names.iter().find(|n| n.trim() == s.trim()).cloned().ok_or_else(|| format!("{} has no sheet `{s}` (it has {})", file.display(), names.join(", ")))?,
                None => names.first().cloned().ok_or_else(|| format!("{} has no sheets", file.display()))?,
            };
            let range = book.worksheet_range(&sheet).map_err(|e| format!("{}: {e}", file.display()))?;
            range
                .rows()
                .map(|row| {
                    row.iter()
                        .map(|c| match c {
                            calamine::Data::DateTime(t) if t.is_datetime() => excel_date(t.as_f64()),
                            calamine::Data::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", *f as i64),
                            other => other.to_string(),
                        })
                        .collect()
                })
                .collect()
        }
        other => return Err(format!("{}: a .{other} file is not a table (csv, xlsx, xls, ods)", file.display())),
    })
}

/// The rows of a table file ([`table_grid`]): column name → text.
pub fn table_rows(r: &Recipe, file: &Path) -> Result<Vec<Map<String, Value>>, String> {
    let grid = table_grid(r.input.sheet.as_deref(), file)?;
    let header_at = r.input.header_row.unwrap_or(1).max(1) - 1;
    let header: Vec<String> = grid.get(header_at).cloned().unwrap_or_default().iter().map(|h| h.trim().to_string()).collect();
    if header.iter().all(String::is_empty) {
        return Err(format!("{}: row {} has no column names", file.display(), header_at + 1));
    }
    Ok(grid
        .iter()
        .skip(header_at + 1)
        .filter(|row| row.iter().any(|c| !c.trim().is_empty()))
        .map(|row| header.iter().zip(row.iter().chain(std::iter::repeat(&String::new()))).filter(|(h, _)| !h.is_empty()).map(|(h, c)| (h.clone(), Value::String(c.trim().to_string()))).collect())
        .collect())
}

/// The items of a JSON file (`input.items`, a `$.a.b[*]` path; absent: a top-level array's
/// elements, or the whole file).
pub fn json_items(r: &Recipe, file: &Path) -> Result<Vec<Value>, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(match &r.input.items {
        Some(path) => json_path_all(&v, path),
        None => match v {
            Value::Array(a) => a,
            other => vec![other],
        },
    })
}

/// Sources from a table or JSON file: one per row / item (or one for the file with
/// `one_video_per: file`, its fields from the first row).
pub fn read_data(l: &Loaded, file: &Path) -> Result<Vec<Source>, String> {
    let r = &l.recipe;
    let file = &file.canonicalize().map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    let dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
    type Item = (Option<Map<String, Value>>, Option<Value>);
    let items: Vec<Item> = match r.input.kind {
        InputKind::Table => table_rows(r, file)?.into_iter().map(|row| (Some(row), None)).collect(),
        InputKind::Json => json_items(r, file)?.into_iter().map(|item| (None, Some(item))).collect(),
        InputKind::Url => return Err(format!("{} takes a page's address, not a file.", r.name)),
    };
    let items = if r.input.one_video_per == crate::recipe::Per::File { items.into_iter().take(1).collect() } else { items };
    Ok(items
        .into_iter()
        .enumerate()
        .map(|(k, (row, item))| {
            let mut s = Source { dir: dir.clone(), line: Some(k + 1), ..Source::default() };
            let data = DataItem { row: row.as_ref(), item: item.as_ref() };
            take_fields(r, &mut s, None, Some(&data));
            add_file_pictures(r, &mut s);
            s
        })
        .collect())
}

/// Sources from rows given directly (column name → value, as a table's rows; or JSON items for
/// a `json` recipe). Relative file paths are relative to `dir`.
pub fn read_rows(l: &Loaded, rows: &[Value], dir: &Path) -> Result<Vec<Source>, String> {
    let r = &l.recipe;
    if r.input.kind == InputKind::Url {
        return Err(format!("{} takes a page's address, not rows.", r.name));
    }
    let mut out = Vec::new();
    for (k, v) in rows.iter().enumerate() {
        let mut s = Source { dir: dir.to_path_buf(), line: Some(k + 1), ..Source::default() };
        let row: Option<Map<String, Value>> = match (r.input.kind, v) {
            (InputKind::Table, Value::Object(o)) => Some(o.iter().map(|(k, v)| (k.clone(), match v {
                Value::String(_) => v.clone(),
                Value::Null => Value::String(String::new()),
                other => Value::String(other.to_string().trim_matches('"').to_string()),
            })).collect()),
            (InputKind::Table, _) => return Err(format!("row {}: give an object of column name → value", k + 1)),
            _ => None,
        };
        let data = DataItem { row: row.as_ref(), item: if r.input.kind == InputKind::Json { Some(v) } else { None } };
        take_fields(r, &mut s, None, Some(&data));
        add_file_pictures(r, &mut s);
        out.push(s);
    }
    Ok(out)
}

/// Photo fields (type file) as pictures.
fn add_file_pictures(r: &Recipe, s: &mut Source) {
    for f in r.read.fields.iter().filter(|f| f.kind == FieldType::File) {
        if let Some(path) = s.fields.get(&f.id).and_then(Value::as_str) {
            let id = picture_id(s.pictures.len());
            s.pictures.push(Picture { id, file: Some(path.to_string()), url: String::new(), alt: f.label().to_string(), width: 0, height: 0, from: "field".into() });
        }
    }
}

/// A table row or a JSON item.
pub struct DataItem<'a> {
    pub row: Option<&'a Map<String, Value>>,
    pub item: Option<&'a Value>,
}

/// Fills `s.fields` (and `ask_claude`, `missing`) from the recipe's rules.
pub fn take_fields(r: &Recipe, s: &mut Source, html: Option<&str>, data: Option<&DataItem>) {
    let page = html.map(Html::parse_document);
    let ld = page.as_ref().map(json_ld).unwrap_or_default();
    for f in &r.read.fields {
        let mut got: Option<Value> = None;
        let mut claude: Option<String> = None;
        for rule in f.from.items() {
            if let Some(q) = &rule.claude {
                claude.get_or_insert_with(|| q.clone());
                continue;
            }
            let raw = take(rule, s, page.as_ref(), &ld, data);
            if let Some(v) = raw.and_then(|v| typed(f, v, &s.dir, s.url.as_deref())) {
                got = Some(v);
                break;
            }
        }
        match (got, claude) {
            (Some(v), _) => {
                s.fields.insert(f.id.clone(), v);
            }
            (None, Some(q)) => s.ask_claude.push((f.id.clone(), if q.trim().is_empty() { f.label().to_string() } else { q })),
            (None, None) if f.required => s.missing.push(f.label().to_string()),
            _ => {}
        }
    }
}

/// The raw value a rule finds: text, a number, or a list.
fn take(rule: &Rule, s: &Source, page: Option<&Html>, ld: &[Value], data: Option<&DataItem>) -> Option<Value> {
    if let Some(v) = &rule.value {
        return Some(v.clone());
    }
    if let (Some(words), Some(page)) = (&rule.table, page) {
        let wanted: Vec<String> = words.items().into_iter().map(|w| norm(w).to_lowercase()).collect();
        return label_values(page).into_iter().find(|(label, _)| wanted.iter().any(|w| norm(label).to_lowercase().contains(w))).map(|(_, v)| Value::String(v));
    }
    if let (Some(css), Some(page)) = (&rule.css, page) {
        let sel = Selector::parse(css).ok()?;
        let el = page.select(&sel).next()?;
        return match &rule.attr {
            Some(a) => el.value().attr(a).map(|v| Value::String(v.trim().to_string())),
            None => Some(Value::String(text_of(&el))).filter(|v| v.as_str().is_some_and(|t| !t.is_empty())),
        };
    }
    if let (Some(css), Some(page)) = (&rule.css_all, page) {
        let sel = Selector::parse(css).ok()?;
        let all: Vec<Value> = page.select(&sel).map(|e| text_of(&e)).filter(|t| !t.is_empty()).map(Value::String).collect();
        return Some(Value::Array(all)).filter(|v| v.as_array().is_some_and(|a| !a.is_empty()));
    }
    if let Some(path) = &rule.jsonld {
        return ld.iter().find_map(|o| json_path(o, path)).filter(|v| !v.is_null());
    }
    if let (Some(name), Some(page)) = (&rule.meta, page) {
        let sel = Selector::parse("meta").ok()?;
        return page
            .select(&sel)
            .find(|m| m.value().attr("property").or_else(|| m.value().attr("name")).or_else(|| m.value().attr("itemprop")).is_some_and(|p| p.eq_ignore_ascii_case(name)))
            .and_then(|m| m.value().attr("content"))
            .map(|c| Value::String(c.trim().to_string()));
    }
    if let Some(p) = &rule.pattern {
        let re = Regex::new(p).ok()?;
        let group = rule.group.unwrap_or(if re.captures_len() > 1 { 1 } else { 0 });
        let text = &s.text;
        if rule.all {
            let all: Vec<Value> = re.captures_iter(text).filter_map(|c| c.get(group)).map(|m| Value::String(m.as_str().trim().to_string())).collect();
            return Some(Value::Array(all)).filter(|v| v.as_array().is_some_and(|a| !a.is_empty()));
        }
        return re.captures(text).and_then(|c| c.get(group)).map(|m| Value::String(m.as_str().trim().to_string()));
    }
    if let Some(key) = &rule.product {
        return json_path(&s.doc["product"], key).filter(|v| !v.is_null() && v.as_str() != Some(""));
    }
    if let (Some(cols), Some(row)) = (&rule.column, data.and_then(|d| d.row)) {
        let wanted: Vec<String> = cols.items().into_iter().map(|c| norm(c).to_lowercase()).collect();
        return row.iter().find(|(k, _)| wanted.contains(&norm(k).to_lowercase())).map(|(_, v)| v.clone()).filter(|v| v.as_str() != Some(""));
    }
    if let (Some(path), Some(item)) = (&rule.json, data.and_then(|d| d.item)) {
        return json_path(item, path).filter(|v| !v.is_null());
    }
    None
}

/// Whitespace collapsed.
fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn text_of(el: &ElementRef) -> String {
    norm(&el.text().collect::<Vec<_>>().join(" "))
}

/// Every "label → value" pair of the page: table rows with a header cell and a data cell (or two
/// data cells), and definition lists.
pub fn label_values(page: &Html) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let (Ok(tr), Ok(cell), Ok(dl)) = (Selector::parse("tr"), Selector::parse("th, td"), Selector::parse("dl")) else { return out };
    for row in page.select(&tr) {
        let cells: Vec<ElementRef> = row.select(&cell).collect();
        // th td [th td …]: pairs; td td: one pair.
        let mut k = 0;
        while k + 1 < cells.len() {
            let (a, b) = (&cells[k], &cells[k + 1]);
            if a.value().name() == "th" && b.value().name() == "td" || cells.len() == 2 {
                out.push((text_of(a), text_of(b)));
                k += 2;
            } else {
                k += 1;
            }
        }
    }
    for list in page.select(&dl) {
        let mut label: Option<String> = None;
        for child in list.descendants().filter_map(ElementRef::wrap) {
            match child.value().name() {
                "dt" => label = Some(text_of(&child)),
                "dd" => {
                    if let Some(l) = label.take() {
                        out.push((l, text_of(&child)));
                    }
                }
                _ => {}
            }
        }
    }
    out.retain(|(l, v)| !l.is_empty() && !v.is_empty());
    out
}

/// The page's JSON-LD objects (`@graph` and arrays spread out).
fn json_ld(page: &Html) -> Vec<Value> {
    let Ok(sel) = Selector::parse(r#"script[type="application/ld+json"]"#) else { return Vec::new() };
    let mut out = Vec::new();
    fn spread(v: Value, out: &mut Vec<Value>) {
        match v {
            Value::Array(a) => a.into_iter().for_each(|x| spread(x, out)),
            Value::Object(mut o) => {
                if let Some(g) = o.remove("@graph") {
                    spread(g, out);
                }
                out.push(Value::Object(o));
            }
            _ => {}
        }
    }
    for s in page.select(&sel) {
        if let Ok(v) = serde_json::from_str::<Value>(&s.text().collect::<String>()) {
            spread(v, &mut out);
        }
    }
    out
}

/// `a.b[0].c` (a leading `$.` is allowed) in `v`.
pub fn json_path(v: &Value, path: &str) -> Option<Value> {
    let mut cur = v;
    for step in steps(path) {
        cur = match step {
            Step::Key(k) => cur.get(&k)?,
            Step::Index(i) => cur.get(i)?,
            Step::All => return None,
        };
    }
    Some(cur.clone())
}

/// Every value a path with `[*]` reaches.
pub fn json_path_all(v: &Value, path: &str) -> Vec<Value> {
    let mut cur = vec![v.clone()];
    for step in steps(path) {
        cur = cur
            .into_iter()
            .flat_map(|c| match &step {
                Step::Key(k) => c.get(k).cloned().into_iter().collect::<Vec<_>>(),
                Step::Index(i) => c.get(*i).cloned().into_iter().collect(),
                Step::All => c.as_array().cloned().unwrap_or_default(),
            })
            .collect();
    }
    cur
}

enum Step {
    Key(String),
    Index(usize),
    All,
}

fn steps(path: &str) -> Vec<Step> {
    let p = path.trim().trim_start_matches('$').trim_start_matches('.');
    let mut out = Vec::new();
    for part in p.split('.').filter(|s| !s.is_empty()) {
        let (name, rest) = part.split_once('[').map_or((part, ""), |(n, r)| (n, r));
        if !name.is_empty() {
            out.push(Step::Key(name.to_string()));
        }
        for idx in rest.split('[').map(|s| s.trim_end_matches(']')).filter(|s| !s.is_empty()) {
            out.push(if idx == "*" { Step::All } else { idx.parse().map_or(Step::All, Step::Index) });
        }
    }
    out
}

/// Full-width letters, digits and signs as half-width.
pub fn halfwidth(s: &str) -> String {
    s.chars()
        .map(|c| match c as u32 {
            0xFF01..=0xFF5E => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            0x3000 => ' ',
            _ => c,
        })
        .collect()
}

fn clean(f: &Field, s: &str) -> String {
    let mut t = s.trim().to_string();
    for c in &f.clean {
        t = match c.as_str() {
            "no_spaces" => t.chars().filter(|c| !c.is_whitespace()).collect(),
            "first_line" => t.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string(),
            "digits" => t.chars().filter(char::is_ascii_digit).collect(),
            "halfwidth" => halfwidth(&t),
            _ => t.trim().to_string(),
        };
    }
    t
}

/// The first number in `s` ("85,000円" → 85000, "8.5万円" → 85000, "４５．２㎡" → 45.2).
pub fn first_number(s: &str, money: bool) -> Option<f64> {
    let s = halfwidth(s);
    let re = Regex::new(r"-?\d[\d,]*(?:\.\d+)?").ok()?;
    let m = re.find(&s)?;
    let mut n: f64 = m.as_str().replace(',', "").parse().ok()?;
    if money {
        let after = s[m.end()..].trim_start();
        if after.starts_with('万') {
            n *= 10_000.0;
        } else if after.starts_with('億') || after.starts_with('亿') {
            n *= 100_000_000.0;
        }
    }
    Some(n)
}

/// A date as `YYYY-MM-DD` (or `YYYY-MM`): 2026年3月1日, 2026/3/1, 2026.03, 2026-03-01.
pub fn date(s: &str) -> Option<String> {
    let s = halfwidth(s);
    let re = Regex::new(r"(\d{4})\s*[年/\.\-]\s*(\d{1,2})(?:\s*[月/\.\-]\s*(\d{1,2}))?").ok()?;
    let c = re.captures(&s)?;
    let y = &c[1];
    let m: u32 = c[2].parse().ok()?;
    Some(match c.get(3).and_then(|d| d.as_str().parse::<u32>().ok()) {
        Some(d) => format!("{y}-{m:02}-{d:02}"),
        None => format!("{y}-{m:02}"),
    })
}

fn as_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Array(a) => Some(a.iter().filter_map(as_text).collect::<Vec<_>>().join(" ")),
        _ => None,
    }
}

/// A raw value as the field's type; `None` when it has none.
fn typed(f: &Field, v: Value, dir: &Path, page_url: Option<&str>) -> Option<Value> {
    let num = |x: f64| if x.fract() == 0.0 && x.abs() < 1e15 { Some(json!(x as i64)) } else { serde_json::Number::from_f64(x).map(Value::Number) };
    match f.kind {
        FieldType::List => {
            let items: Vec<String> = match &v {
                Value::Array(a) => a.iter().filter_map(as_text).collect(),
                other => {
                    let t = as_text(other)?;
                    match &f.split {
                        Some(sep) if !sep.is_empty() => t.split(sep.as_str()).map(str::to_string).collect(),
                        _ => t.lines().map(str::to_string).collect(),
                    }
                }
            };
            let items: Vec<Value> = items.iter().map(|i| clean(f, i)).filter(|i| !i.is_empty()).map(Value::String).collect();
            Some(Value::Array(items)).filter(|a| a.as_array().is_some_and(|a| !a.is_empty()))
        }
        FieldType::Number | FieldType::Money | FieldType::Area => {
            if let Value::Number(n) = &v {
                return Some(Value::Number(n.clone()));
            }
            first_number(&clean(f, &as_text(&v)?), f.kind == FieldType::Money).and_then(num)
        }
        FieldType::Date => date(&clean(f, &as_text(&v)?)).map(Value::String),
        FieldType::File => {
            let t = clean(f, &as_text(&v)?);
            if t.is_empty() {
                return None;
            }
            let p = if Path::new(&t).is_absolute() { PathBuf::from(&t) } else { dir.join(&t) };
            p.is_file().then(|| Value::String(p.display().to_string()))
        }
        FieldType::Url => {
            let t = clean(f, &as_text(&v)?);
            match page_url {
                Some(base) => product_import::absolute(base, &t),
                None => Some(t).filter(|t| t.starts_with("http")),
            }
            .map(Value::String)
        }
        FieldType::Text => {
            let t = clean(f, &as_text(&v)?);
            Some(Value::String(t)).filter(|v| v.as_str().is_some_and(|t| !t.is_empty()))
        }
    }
}

#[cfg(test)]
#[path = "recipe_read_tests.rs"]
mod tests;

#[cfg(test)]
mod table_tests {
    #[test]
    fn excel_days_are_dates() {
        assert_eq!(super::excel_date(46381.0), "2026-12-25");
        assert_eq!(super::excel_date(45351.0), "2024-02-29");
        assert_eq!(super::excel_date(46381.604166666664), "2026-12-25 14:30");
        assert_eq!(super::excel_date(0.75), "18:00");
    }
}
