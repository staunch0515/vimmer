//! Many videos from one template and a table: one row, one video (`vimmer template batch`).
//!
//! The table is a CSV file (a header row of slot ids, then one row per video; UTF-8, with or
//! without a BOM, quoted cells may hold commas, quotes and line breaks) or a JSON array of
//! objects. Each row is filled like `vimmer template fill`, into a folder of its own:
//!
//! - `_name` names the video (its folder and file); without it, `<template>-<row number>`.
//! - Columns that are not slots (an export's other columns) are left out, and listed once.
//! - An empty cell: an optional slot is left empty (its text or spoken line goes); any other
//!   slot is an error naming the row, as is a value that does not fit its slot.
//! - A group (pictures, features…) whose columns the table has: the row's items with a value are
//!   its items, moved up in order, and their count is the group's (none: the part is left out,
//!   when the template allows). An optional slot of such an item left empty stays empty (never
//!   the template's sample). A group the table has no column of keeps the template's sample.
//! - A number may be written as in a listing (`76,100`, `¥76,100`, `76,100円`).
//! - A picture or clip is a file: its path is relative to the table's folder (or absolute). It is
//!   copied into the video's folder under `assets/rows/`. A web address is an error: the files
//!   are fetched by whoever makes the table, never here.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::template::{SlotKind, Template};

/// One row of the table, as read: its line (1-based, the header being line 1 in a CSV; the
/// item's position in a JSON array) and its cells by column.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub line: usize,
    pub cells: Map<String, Value>,
}

/// A row ready to fill: the video's name, the slot values, and the files to copy (source,
/// where it goes in the video's folder).
#[derive(Debug, Clone, PartialEq)]
pub struct Prepared {
    pub name: String,
    pub values: Map<String, Value>,
    pub files: Vec<(PathBuf, String)>,
}

/// Where the row's files go in the video's folder.
pub const ROW_FILES: &str = "assets/rows";

/// The cells of a CSV text, row by row (RFC 4180: `"` quotes a cell, `""` is a quote; a quoted
/// cell may hold commas and line breaks). A BOM and blank lines are skipped.
pub fn parse_csv(text: &str) -> Result<Vec<Vec<String>>, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut at_start = true;
    let mut chars = text.chars().peekable();
    let mut line = 1;
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    cell.push('"');
                }
                '"' => quoted = false,
                '\n' => {
                    line += 1;
                    cell.push('\n');
                }
                _ => cell.push(c),
            }
            continue;
        }
        match c {
            '"' if at_start => {
                quoted = true;
                at_start = false;
            }
            ',' => {
                row.push(std::mem::take(&mut cell));
                at_start = true;
            }
            '\r' => {}
            '\n' => {
                line += 1;
                row.push(std::mem::take(&mut cell));
                if !(row.len() == 1 && row[0].is_empty()) {
                    rows.push(std::mem::take(&mut row));
                } else {
                    row.clear();
                }
                at_start = true;
            }
            _ => {
                cell.push(c);
                at_start = false;
            }
        }
    }
    if quoted {
        return Err(format!("a quoted cell is not closed (line {line})"));
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    Ok(rows)
}

/// The rows of a table file: `.json` (an array of objects), else CSV with a header row.
pub fn read_rows(path: &Path) -> Result<Vec<Row>, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")) {
        let v: Value = serde_json::from_str(&text).map_err(|e| format!("{} is not JSON: {e}", path.display()))?;
        let items = v.as_array().ok_or_else(|| format!("{} must be a JSON array of objects, one per video", path.display()))?;
        return items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                item.as_object().map(|o| Row { line: i + 1, cells: o.clone() }).ok_or_else(|| format!("item {} of {} is not an object", i + 1, path.display()))
            })
            .collect();
    }
    let mut rows = parse_csv(&text)?.into_iter();
    let header: Vec<String> = rows.next().ok_or_else(|| format!("{} is empty", path.display()))?.into_iter().map(|h| h.trim().to_string()).collect();
    Ok(rows
        .enumerate()
        .map(|(i, cells)| Row {
            line: i + 2,
            cells: header.iter().cloned().zip(cells.into_iter().map(Value::String)).filter(|(k, _)| !k.is_empty()).collect(),
        })
        .collect())
}

/// The columns of `rows` that are not slots of `t` (nor `_name`), in the order first seen.
pub fn other_columns(t: &Template, rows: &[Row]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for r in rows {
        for k in r.cells.keys() {
            if k != "_name" && t.slot(k).is_none() && !t.meta.groups.iter().any(|g| &g.id == k) && !out.contains(k) {
                out.push(k.clone());
            }
        }
    }
    out
}

/// A name for a folder and a file: letters (any script), digits, `-` and `_`; other runs become `-`.
pub fn file_name(s: &str) -> String {
    let mut out = String::new();
    for c in s.trim().chars() {
        if c.is_alphanumeric() || c == '_' || c == '-' {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches('-').chars().take(60).collect::<String>();
    if out.is_empty() {
        "video".into()
    } else {
        out
    }
}

fn number(s: &str) -> Option<f64> {
    let kept: String = s.chars().filter(|c| !matches!(c, ',' | ' ' | '\u{3000}' | '¥' | '￥' | '$' | '€' | '£' | '円')).collect();
    kept.parse::<f64>().ok().filter(|n| n.is_finite())
}

/// Row `row` of a table read from `table_dir`, made ready to fill `t` (see the module docs).
pub fn prepare(t: &Template, row: &Row, table_dir: &Path) -> Result<Prepared, String> {
    let at = |m: String| format!("row {}: {m}", row.line);
    let name = match row.cells.get("_name").map(cell_text).filter(|n| !n.trim().is_empty()) {
        Some(n) => file_name(&n),
        None => format!("{}-{}", t.meta.id, row.line),
    };
    let in_group: BTreeSet<&str> = t.meta.groups.iter().flat_map(|g| g.items.iter().flatten().map(String::as_str)).collect();
    let mut values = Map::new();
    let mut files: Vec<(PathBuf, String)> = Vec::new();
    for (k, v) in &row.cells {
        if let Some(g) = t.meta.groups.iter().find(|g| &g.id == k) {
            let s = cell_text(v);
            if !s.trim().is_empty() {
                let n = number(&s).filter(|n| n.fract() == 0.0 && *n >= 0.0).ok_or_else(|| at(format!("{}: `{s}` is not a count", g.label)))?;
                values.insert(k.clone(), Value::from(n as u64));
            }
            continue;
        }
        let Some(slot) = t.slot(k) else { continue };
        let text = cell_text(v);
        if v.is_null() || text.trim().is_empty() {
            if in_group.contains(k.as_str()) {
                continue;
            }
            if !slot.required {
                values.insert(k.clone(), Value::String(String::new()));
                continue;
            }
            return Err(at(format!("{} is empty", slot.label)));
        }
        let value = match slot.kind {
            SlotKind::Number => match v {
                Value::Number(_) => v.clone(),
                _ => number(&text).and_then(serde_json::Number::from_f64).map(Value::Number).ok_or_else(|| at(format!("{}: `{text}` is not a number", slot.label)))?,
            },
            SlotKind::Image | SlotKind::Video => {
                let given = text.trim();
                if given.contains("://") {
                    return Err(at(format!("{}: `{given}` is a web address; give a file of your own (download the pictures first)", slot.label)));
                }
                let source = if Path::new(given).is_absolute() { PathBuf::from(given) } else { table_dir.join(given) };
                if !source.is_file() {
                    return Err(at(format!("{}: no file {}", slot.label, source.display())));
                }
                let base = file_name(&source.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
                let ext = source.extension().map(|e| format!(".{}", e.to_string_lossy().to_lowercase())).unwrap_or_default();
                let dest = match files.iter().find(|(s, _)| *s == source) {
                    Some((_, d)) => d.clone(),
                    None => {
                        let mut d = format!("{ROW_FILES}/{base}{ext}");
                        let mut n = 2;
                        while files.iter().any(|(_, x)| *x == d) {
                            d = format!("{ROW_FILES}/{base}-{n}{ext}");
                            n += 1;
                        }
                        files.push((source, d.clone()));
                        d
                    }
                };
                Value::String(dest)
            }
            _ => Value::String(text.trim().to_string()),
        };
        values.insert(k.clone(), value);
    }
    // Groups the table speaks about: the items given, moved up, and their count.
    for g in &t.meta.groups {
        let named = g.items.iter().flatten().any(|id| row.cells.contains_key(id));
        if !named || values.contains_key(&g.id) {
            continue;
        }
        let given: Vec<usize> = (0..g.items.len()).filter(|&i| g.items[i].iter().any(|id| values.contains_key(id))).collect();
        if given.len() < g.min {
            return Err(at(format!("{}: {} given, at least {} needed", g.label, given.len(), g.min)));
        }
        let mut moved = Map::new();
        for (to, &from) in given.iter().enumerate() {
            for (j, id) in g.items[to].iter().enumerate() {
                let src = &g.items[from][j];
                match values.get(src) {
                    Some(v) => {
                        moved.insert(id.clone(), v.clone());
                    }
                    None => {
                        let slot = t.slot(id).ok_or_else(|| at(format!("`{id}` is not a slot")))?;
                        if slot.required {
                            return Err(at(format!("{} {}: {} is empty", g.item_name(), to + 1, t.slot(src).map_or(src.as_str(), |s| s.label.as_str()))));
                        }
                        moved.insert(id.clone(), Value::String(String::new()));
                    }
                }
            }
        }
        for id in g.items.iter().flatten() {
            values.remove(id);
        }
        values.extend(moved);
        values.insert(g.id.clone(), Value::from(given.len()));
    }
    Ok(Prepared { name, values, files })
}

fn cell_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// What making one video's folder did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Made {
    /// Written (new, or its timeline changed).
    Written,
    /// The folder already held this very timeline: nothing to do.
    Unchanged,
}

/// Fills `t` with `p` into `<out>/<p.name>/`: `timeline.json`, the template's files and the
/// row's. A folder that already holds the same timeline is left as it is.
pub fn make(t: &Template, p: &Prepared, out: &Path) -> Result<(PathBuf, Made), String> {
    let filled = t.fill(&p.values).map_err(|e| e.to_string())?;
    let dir = out.join(&p.name);
    let target = dir.join("timeline.json");
    let text = serde_json::to_string_pretty(&filled).map_err(|e| e.to_string())? + "\n";
    let same = fs::read_to_string(&target).is_ok_and(|old| old == text) && p.files.iter().all(|(src, d)| same_file(src, &dir.join(d)));
    if same {
        return Ok((target, Made::Unchanged));
    }
    fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    t.copy_assets(&dir).map_err(|e| format!("cannot copy the template's files: {e}"))?;
    for (src, d) in &p.files {
        let dest = dir.join(d);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::copy(src, &dest).map_err(|e| format!("cannot copy {}: {e}", src.display()))?;
    }
    fs::write(&target, text).map_err(|e| format!("cannot write {}: {e}", target.display()))?;
    Ok((target, Made::Written))
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (fs::read(a), fs::read(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn csv_cells_follow_rfc_4180() {
        let rows = parse_csv("\u{feff}a,b,c\r\n1,\"x, y\",\"say \"\"hi\"\"\"\n\n2,\"two\nlines\",\n").unwrap();
        assert_eq!(rows, vec![vec!["a", "b", "c"], vec!["1", "x, y", "say \"hi\""], vec!["2", "two\nlines", ""]]);
        assert!(parse_csv("a\n\"open").unwrap_err().contains("not closed"));
        assert_eq!(parse_csv("a,b\n1,2").unwrap().len(), 2, "no line break at the end");
    }

    #[test]
    fn names_numbers_and_files() {
        assert_eq!(file_name(" 希望ヶ丘 / 2号棟 "), "希望ヶ丘-2号棟");
        assert_eq!(file_name("///"), "video");
        assert_eq!(number("¥76,100"), Some(76100.0));
        assert_eq!(number("76,100円"), Some(76100.0));
        assert_eq!(number("about 5"), None);
    }

    fn listing() -> Template {
        crate::template::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../templates/property-listing")).unwrap()
    }

    #[test]
    fn a_row_becomes_slot_values_and_files() {
        let t = listing();
        let dir = std::env::temp_dir().join(format!("vimmer-batch-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("pics")).unwrap();
        for f in ["a.jpg", "b.jpg", "c.jpg"] {
            fs::write(dir.join("pics").join(f), f).unwrap();
        }
        let csv = "_name,name,area,rent,fee,photo_1,photo_2,caption_2,photo_3,caption_3,photo_4,floor_plan,feature_1,feature_2,agent_memo\n\
                   希望ヶ丘,希望ヶ丘,東京都世田谷区,\"76,100\",,pics/a.jpg,,,pics/b.jpg,,pics/c.jpg,,,南向き,internal\n\
                   ,高島平,東京都板橋区,abc,,pics/a.jpg,pics/b.jpg,,pics/c.jpg,,,,,,\n";
        fs::write(dir.join("rows.csv"), csv).unwrap();
        let rows = read_rows(&dir.join("rows.csv")).unwrap();
        assert_eq!(other_columns(&t, &rows), ["agent_memo"]);
        let p = prepare(&t, &rows[0], &dir).unwrap();
        assert_eq!(p.name, "希望ヶ丘");
        assert_eq!(p.values["rent"], json!(76100.0));
        assert_eq!(p.values["fee"], json!(""), "an optional slot left empty");
        // Pictures 3 and 4 given, 2 not: they move up, and their count is the group's.
        assert_eq!((p.values["photo_2"].clone(), p.values["photo_3"].clone(), p.values["photo"].clone()), (json!("assets/rows/b.jpg"), json!("assets/rows/c.jpg"), json!(2)));
        assert_eq!(p.values["caption_2"], json!(""), "an empty caption stays empty, not the sample");
        assert!(!p.values.contains_key("photo_4"));
        // No floor plan: none; one feature given (in the second column): one.
        assert_eq!((p.values["plan"].clone(), p.values["feature"].clone(), p.values["feature_1"].clone()), (json!(0), json!(1), json!("南向き")));
        assert_eq!(p.files.len(), 3);
        assert!(prepare(&t, &rows[1], &dir).unwrap_err().starts_with("row 3: Rent (number): `abc` is not a number"));
        // Made into a folder: the row's pictures are there, two pictures after the cover; again: unchanged.
        let out = dir.join("out");
        let (timeline, made) = make(&t, &p, &out).unwrap();
        assert_eq!(made, Made::Written);
        assert!(out.join("希望ヶ丘/assets/rows/a.jpg").is_file());
        let v: Value = serde_json::from_str(&fs::read_to_string(&timeline).unwrap()).unwrap();
        let ids: Vec<&str> = v["scenes"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["cover", "rent", "photo-2", "photo-3", "features", "access", "points", "contact"]);
        assert!(!v.to_string().contains("共益費"), "the emptied fee line is gone");
        assert_eq!(make(&t, &p, &out).unwrap().1, Made::Unchanged);
        // A web address is not fetched.
        let web = Row { line: 2, cells: json!({"photo_1": "https://example.com/a.jpg"}).as_object().unwrap().clone() };
        assert!(prepare(&t, &web, &dir).unwrap_err().contains("is a web address"));
        let _ = fs::remove_dir_all(&dir);
    }
}
