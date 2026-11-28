//! Remaking a finished video (route A): the structure of a reference video, taken from its
//! breakdown (`vimmer-breakdown/1`, `vimmer_media::breakdown`), becomes a new, editable Vimmer
//! project made from the scene library. Nothing of the reference's pictures or sound is copied;
//! its text and its cleaned speech are the starting content, for the person to rewrite.
//!
//! 1. [`outline`]: the breakdown reduced to scenes and cleaned by local rules ([`outline::RULES`]).
//! 2. [`map`]: each scene (each layout once) mapped to a library scene with its slots filled, by
//!    rules; [`crate::remake_ai`] does the same with a model, only when the person agrees.
//! 3. [`build`]: the timeline (scene masters for layouts, steps timed inside their scene, parts
//!    for a reference longer than a Vimmer video) and the project folder ([`write_project`]).

pub mod build;
pub mod fit;
pub mod map;
pub mod outline;

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{json, Value};

pub use build::{parts, Built, Made, DEFAULT_PART_MS};
pub use map::{map_by_rules, Mapping, Shape};
pub use outline::{outline, OScene, Outline, Role, RULES};

use crate::scene_template::SceneTemplate;

/// The project file the desktop app reads (`desktop/src-tauri/src/studio.rs`).
pub const PROJECT_SCHEMA: &str = "vimmer-project/1";

/// What a remake made, written beside the project as `source/remake.json`.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub source: String,
    pub part: usize,
    pub parts: usize,
    /// Outline scene numbers in this part.
    pub scenes: Vec<usize>,
    pub built: Vec<Built>,
    pub mappings: Vec<Mapping>,
    pub failed: Vec<(usize, String)>,
    /// How the mapping was made: `rules`, or the model and what happened.
    pub mapped_by: String,
    pub cleaning: Value,
}

fn clock(ms: u64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}.{}", s / 60, s % 60, (ms % 1000) / 100)
}

fn name_of(library: &[SceneTemplate], id: &str) -> String {
    library.iter().find(|t| t.meta.id == id).map_or_else(|| id.to_string(), |t| t.meta.name.clone())
}

/// The plain-text summary printed after a remake.
pub fn summary(o: &Outline, maps: &[Mapping], made: &Made, library: &[SceneTemplate], part: usize, all_parts: &[std::ops::Range<usize>]) -> String {
    let mut out = String::new();
    let range = all_parts[part - 1].clone();
    let total: u64 = made.built.iter().map(|b| b.duration_ms).sum();
    out.push_str(&format!(
        "{}: {} scene(s) made from {} shot(s), {}, {} (the reference: {})\n",
        o.source,
        made.built.len(),
        o.scenes.len(),
        o.orientation,
        clock(total),
        clock(o.duration_ms)
    ));
    if all_parts.len() > 1 {
        out.push_str(&format!(
            "the reference is longer than a Vimmer video (10 min): this is part {part} of {} (scenes {}-{}); \
             every row is in source/rows.csv, and --part N makes the others\n",
            all_parts.len(),
            o.scenes[range.start].n,
            o.scenes[range.end - 1].n
        ));
    }
    // Scenes, consecutive ones of the same master on one line.
    let mut k = 0;
    while k < made.built.len() {
        let b = &made.built[k];
        let mut j = k + 1;
        while j < made.built.len() && b.master.is_some() && made.built[j].master == b.master {
            j += 1;
        }
        let m = maps.iter().find(|m| m.scene == b.scene).expect("mapped");
        let s = o.scenes.iter().find(|s| s.n == b.scene).expect("in outline");
        let role = m.role.as_deref().map(|r| format!(" [{r}]")).unwrap_or_default();
        if j - k > 1 {
            let last = &made.built[j - 1];
            out.push_str(&format!(
                "  #{}-#{} ({} scenes) {}  {} ({}), instances of master `{}`{}\n",
                b.scene,
                last.scene,
                j - k,
                clock(s.start_ms),
                name_of(library, &b.template),
                b.template,
                b.master.as_deref().unwrap_or(""),
                role
            ));
        } else {
            let extra = if s.steps.len() >= 2 { format!(", {} steps timed", s.steps.len().min(5)) } else { String::new() };
            let master = b.master.as_deref().map(|m| format!(", master `{m}`")).unwrap_or_default();
            out.push_str(&format!(
                "  #{} {}  {:>5.1} s  {} ({}){extra}{master}{role}\n",
                b.scene,
                clock(s.start_ms),
                b.duration_ms as f64 / 1000.0,
                name_of(library, &b.template),
                b.template
            ));
        }
        k = j;
    }
    for (n, why) in &made.failed {
        out.push_str(&format!("  #{n} NOT MADE: {why}\n"));
    }
    // Cleaning.
    let mut cleaning = Vec::new();
    for (id, what) in RULES {
        if let Some(u) = o.cleaning.get(id) {
            cleaning.push(format!("{id} ×{} ({what})", u.count));
        }
    }
    if !cleaning.is_empty() {
        out.push_str(&format!("cleaned (whole reference): {}\n", cleaning.join("; ")));
    }
    for id in ["R1", "R2"] {
        if let Some(u) = o.cleaning.get(id) {
            out.push_str(&format!("dropped ({id}): {}\n", u.examples.iter().map(|e| format!("\"{e}\"")).collect::<Vec<_>>().join(", ")));
        }
    }
    // Gaps and uncertain things, in this part.
    let in_part: Vec<&Mapping> = maps[range.clone()].iter().collect();
    let gaps: Vec<String> = in_part.iter().filter_map(|m| m.gap.as_ref().map(|g| format!("#{}: {g}", m.scene))).collect();
    if gaps.is_empty() {
        out.push_str("not mapped (library gaps): none\n");
    } else {
        out.push_str("not mapped well (library gaps):\n");
        for g in gaps {
            out.push_str(&format!("  {g}\n"));
        }
    }
    let mut unsure: Vec<String> = Vec::new();
    for m in &in_part {
        let s = &o.scenes[o.scenes.iter().position(|s| s.n == m.scene).expect("scene")];
        if s.speech.is_none() {
            unsure.push(format!("#{}: speech unknown, no narration", s.n));
        }
        if !m.examples.is_empty() {
            unsure.push(format!("#{}: nothing for {}: the library's example is shown, rewrite it", s.n, m.examples.join(", ")));
        }
        for x in &m.shortened {
            unsure.push(format!("#{}: shortened {x}", s.n));
        }
        if !m.left_out.is_empty() {
            unsure.push(format!("#{}: text left out: {}", s.n, m.left_out.iter().map(|t| format!("\"{}\"", t.chars().take(30).collect::<String>())).collect::<Vec<_>>().join(", ")));
        }
        if let Some(b) = made.built.iter().find(|b| b.scene == s.n) {
            if !b.overflow.is_empty() {
                unsure.push(format!("#{}: text may not fit even made smaller: {}", s.n, b.overflow.join(", ")));
            }
        }
        if s.texts.iter().any(|t| t.phonetic) {
            unsure.push(format!("#{}: phonetic line read by text recognition, check it", s.n));
        }
        for n in s.speech_notes.iter().filter(|n| n.starts_with("S3") || n.starts_with("speech")) {
            unsure.push(format!("#{}: {n}", s.n));
        }
    }
    let shown = 24;
    if unsure.is_empty() {
        out.push_str("uncertain: nothing flagged\n");
    } else {
        out.push_str(&format!("uncertain ({}):\n", unsure.len()));
        for u in unsure.iter().take(shown) {
            out.push_str(&format!("  {u}\n"));
        }
        if unsure.len() > shown {
            out.push_str(&format!("  ... and {} more in source/remake.json\n", unsure.len() - shown));
        }
    }
    out
}

/// A project id like the app's (time-based hex).
fn new_id() -> String {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{:x}{:04x}", nanos, std::process::id() & 0xffff)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Writes the project folder `dir`: `project.json`, `timeline.json`, `assets/` (the library
/// scenes' own files), `renders/`, and `source/` (the outline, the report, the rows table and
/// whatever `extra` holds, by file name). `dir` must not exist or be empty, unless `replace`.
#[allow(clippy::too_many_arguments)]
pub fn write_project(
    dir: &Path,
    name: &str,
    made: &Made,
    library: &[SceneTemplate],
    o: &Outline,
    report: &Report,
    rows_csv: &str,
    extra: &[(String, String)],
    replace: bool,
) -> Result<PathBuf, String> {
    if dir.exists() {
        let busy = fs::read_dir(dir).map(|mut d| d.next().is_some()).unwrap_or(true);
        let ours = dir.join("project.json").is_file() && dir.join("source/remake.json").is_file();
        if busy && !(replace && ours) {
            return Err(format!(
                "{} is not empty{}",
                dir.display(),
                if ours { " (a remake is there: add --replace to write over it)" } else { "" }
            ));
        }
    }
    let io = |e: std::io::Error| format!("cannot write {}: {e}", dir.display());
    for sub in ["assets", "renders", "source"] {
        fs::create_dir_all(dir.join(sub)).map_err(io)?;
    }
    let lang = o.language.as_deref().filter(|l| matches!(*l, "zh" | "ja" | "en")).map(str::to_string);
    let total: u64 = made.built.iter().map(|b| b.duration_ms).sum();
    let now = now_ms();
    let meta = json!({
        "schema": PROJECT_SCHEMA,
        "id": new_id(),
        "name": name,
        "createdMs": now,
        "updatedMs": now,
        "lang": lang,
        "orientation": o.orientation,
        "durationMs": total,
        "origin": "generated",
        "renders": [],
    });
    let write = |rel: &str, body: String| fs::write(dir.join(rel), body).map_err(io);
    write("project.json", serde_json::to_string_pretty(&meta).expect("json") + "\n")?;
    write("timeline.json", serde_json::to_string_pretty(&made.timeline).expect("json") + "\n")?;
    write("source/outline.json", serde_json::to_string_pretty(o).expect("json") + "\n")?;
    write("source/remake.json", serde_json::to_string_pretty(report).expect("json") + "\n")?;
    write("source/rows.csv", rows_csv.to_string())?;
    for (file, body) in extra {
        write(&format!("source/{file}"), body.clone())?;
    }
    let mut used: Vec<&str> = made.built.iter().map(|b| b.template.as_str()).collect();
    used.sort_unstable();
    used.dedup();
    for id in used {
        if let Some(t) = library.iter().find(|t| t.meta.id == id) {
            t.copy_assets(dir).map_err(io)?;
        }
    }
    Ok(dir.to_path_buf())
}
