//! A recipe run on one source: [`RecipePlan`] says who fills each slot and what Claude costs,
//! then (once the cost is accepted) asks Claude for its part and makes the row. The other
//! languages: [`translate`], from the standard row (pictures, numbers and parts the same; the
//! recipe's `languages.keep` slots as they are).
//!
//! [`try_sample`] reads a recipe's sample without fetching or asking anything (for
//! `vimmer recipe check` / `try`).

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};
use vimmer_media::Limits;

use crate::generate::{FailureKind, GenerateFailure, LlmHelper, Usage};
use crate::model::Language;
use crate::product_pipeline::{fill_parts, Cost, TranslatePlan};
use crate::product_video::{self, Row};
use crate::recipe::{expand_slots, InputKind, Loaded};
use crate::recipe_fill::{assemble, assign, video_name, Assignment, By, Made};
use crate::recipe_read::{self, Source};
use crate::template::Template;
use crate::template_ai::{self, FillOptions, PictureFile};

pub fn language(code: &str) -> Option<Language> {
    match code {
        "zh" => Some(Language::Zh),
        "ja" => Some(Language::Ja),
        "en" => Some(Language::En),
        _ => None,
    }
}

/// One source's video.
pub struct RecipePlan {
    pub template: Template,
    pub source: Source,
    pub assignment: Assignment,
    /// The video's name (from `video.name`).
    pub name: String,
    pub language: Language,
    pub model: String,
    opts: Option<FillOptions>,
    parts: Vec<Template>,
    thumbs: Vec<PictureFile>,
    loaded: Loaded,
}

impl RecipePlan {
    /// The plan for `source`. `language`: the standard language (default: the recipe's, or the
    /// source's); `model`, `see_pictures`: the recipe's unless given. Small copies of the
    /// pictures are made in `work_dir/thumbnails` when it runs.
    pub fn new(l: &Loaded, t: Template, source: Source, language: Option<Language>, model: Option<&str>, see_pictures: Option<bool>, work_dir: &Path) -> Result<Self, String> {
        let r = &l.recipe;
        let language = language.or_else(|| self::language(&r.languages.standard)).unwrap_or_else(|| source.language());
        let model = model.map(str::to_string).or_else(|| r.fill.claude.as_ref().and_then(|c| c.model.clone())).unwrap_or_else(|| template_ai::DEFAULT_MODEL.to_string());
        let assignment = assign(r, &t, &source);
        let name = video_name(r, &source);
        let (opts, parts, thumbs) = match &assignment.claude {
            None => (None, Vec::new(), Vec::new()),
            Some(seen) => {
                let mut o = FillOptions::new(assignment.description.clone(), language);
                o.model = model.clone();
                o.material = Some(assignment.material.clone()).filter(|m| !m.trim().is_empty());
                o.written = Some(assignment.written.clone()).filter(|w| !w.trim().is_empty());
                o.timeout = std::time::Duration::from_secs(300);
                if let Some(why) = template_ai::problem(seen, &o) {
                    return Err(why);
                }
                let per = r.fill.claude.as_ref().and_then(|c| c.parts).unwrap_or(product_video::SLOTS_PER_CALL).max(5);
                let parts = product_video::parts(seen, per);
                let see = see_pictures.unwrap_or_else(|| r.fill.claude.as_ref().is_some_and(|c| c.see_pictures));
                let thumbs = if see && !assignment.picture_slots.is_empty() { thumbnail_plan(&source, &work_dir.join("thumbnails")) } else { Vec::new() };
                (Some(o), parts, thumbs)
            }
        };
        Ok(Self { template: t, source, assignment, name, language, model, opts, parts, thumbs, loaded: l.clone() })
    }

    /// Whether Claude is asked at all.
    pub fn asks_claude(&self) -> bool {
        self.opts.is_some()
    }

    fn pictures_for(&self, part: &Template) -> Vec<PictureFile> {
        if part.meta.slots.iter().any(|s| self.assignment.picture_slots.contains(&s.id)) {
            self.thumbs.clone()
        } else {
            Vec::new()
        }
    }

    /// What Claude costs (nothing when it is not asked).
    pub fn cost(&self) -> Result<Cost, String> {
        let Some(o) = &self.opts else { return Ok(Cost::default()) };
        let mut o = o.clone();
        let mut cost = Cost::default();
        for part in &self.parts {
            o.pictures = self.pictures_for(part);
            let e = template_ai::estimate(part, &o)?;
            cost.add(&Cost { usd: e.usd, calls: 1, input_tokens: e.input_tokens, output_tokens: e.output_tokens });
        }
        Ok(cost)
    }

    /// The row without asking Claude (its slots empty): for samples and a look before paying.
    pub fn preview(&self) -> Made {
        assemble(&self.loaded.recipe, &self.template, &self.source, &self.assignment, &Map::new(), &self.name)
    }

    /// Asks Claude for its part (when there is one) and makes the row. `work_dir` holds the
    /// helper's files and the small copies; it is removed at the end.
    pub fn run(&mut self, helper: Option<&LlmHelper>, ffmpeg: &Path, work_dir: &Path, limits: &Limits, key_present: bool, log: &mut dyn FnMut(&str)) -> Result<(Made, Usage), GenerateFailure> {
        let fail = |message: String| GenerateFailure { kind: FailureKind::Helper, message, attempts: Vec::new(), usage: Usage::default() };
        let Some(mut opts) = self.opts.clone() else {
            return Ok((self.preview(), Usage::default()));
        };
        let helper = helper.ok_or_else(|| fail("the Claude helper is not set up (install_llm.sh)".into()))?;
        let result = (|| {
            make_thumbnails(&self.source, &self.thumbs, ffmpeg).map_err(fail)?;
            let seen = self.assignment.claude.clone().expect("asked");
            let thumbs = self.thumbs.clone();
            let picture_slots = self.assignment.picture_slots.clone();
            let pictures_for = |part: &Template| if part.meta.slots.iter().any(|s| picture_slots.contains(&s.id)) { thumbs.clone() } else { Vec::new() };
            let (written, usage) = fill_parts(helper, &seen, &self.parts, &mut opts, work_dir, &pictures_for, &picture_slots, true, limits, key_present, log)?;
            Ok((assemble(&self.loaded.recipe, &self.template, &self.source, &self.assignment, &written, &self.name), usage))
        })();
        let _ = std::fs::remove_dir_all(work_dir);
        result
    }

    /// Who fills each slot, a line each (`slot (label): direct "…" | picture P03 | Claude | …`).
    pub fn who(&self) -> Vec<String> {
        self.template
            .meta
            .slots
            .iter()
            .map(|s| {
                let how = match self.assignment.by.get(&s.id) {
                    Some(By::Direct(v)) => format!("direct: {}", v.as_str().map_or_else(|| v.to_string(), str::to_string)),
                    Some(By::Picture(id)) => format!("picture {id}"),
                    Some(By::Claude) => "Claude".into(),
                    Some(By::Sample) => "the template's sample".into(),
                    _ => "empty".into(),
                };
                format!("{} ({}): {how}", s.id, s.label)
            })
            .collect()
    }
}

/// Small copies of the pictures with files (320 px on the longest side).
fn thumbnail_plan(s: &Source, dir: &Path) -> Vec<PictureFile> {
    s.pictures
        .iter()
        .filter(|p| p.file.is_some())
        .take(template_ai::MAX_PICTURES)
        .map(|p| {
            let (width, height) = if p.width > 0 && p.height > 0 { product_video::thumbnail_size(p.width, p.height) } else { (product_video::THUMBNAIL_SIDE, product_video::THUMBNAIL_SIDE) };
            PictureFile { id: p.id.clone(), file: dir.join(format!("{}.jpg", p.id)), width, height }
        })
        .collect()
}

fn make_thumbnails(s: &Source, thumbs: &[PictureFile], ffmpeg: &Path) -> Result<(), String> {
    let Some(first) = thumbs.first() else { return Ok(()) };
    if let Some(parent) = first.file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    for th in thumbs {
        let Some(p) = s.pictures.iter().find(|p| p.id == th.id) else { continue };
        let Some(file) = &p.file else { continue };
        let src = if Path::new(file).is_absolute() { PathBuf::from(file) } else { s.dir.join(file) };
        let side = product_video::THUMBNAIL_SIDE;
        let status = std::process::Command::new(ffmpeg)
            .args(["-y", "-v", "error", "-i"])
            .arg(&src)
            .args(["-frames:v", "1", "-vf", &format!("scale={side}:{side}:force_original_aspect_ratio=decrease,format=yuvj420p"), "-q:v", "5"])
            .arg(&th.file)
            .status()
            .map_err(|e| format!("cannot run ffmpeg ({}): {e}", ffmpeg.display()))?;
        if !status.success() {
            return Err(format!("could not make a small copy of {}", src.display()));
        }
    }
    Ok(())
}

/// The translation of a made row into `to`, keeping the recipe's `languages.keep` slots.
pub fn translate(l: &Loaded, t: &Template, row: &Map<String, Value>, to: Language, model: &str) -> Result<TranslatePlan, String> {
    let keep: Vec<String> = l.recipe.languages.keep.iter().flat_map(|k| expand_slots(t, k)).collect();
    Ok(TranslatePlan::new(t.clone(), row, to, model)?.keeping(&keep))
}

/// What translating `plan`'s video into `to` would cost, before it is written: its row with
/// Claude's slots at the template's examples (written to the limits).
pub fn translation_cost(l: &Loaded, plan: &RecipePlan, to: Language, model: &str) -> Result<Cost, String> {
    if plan.language == to {
        return Ok(Cost::default());
    }
    let mut row = plan.preview().values;
    for s in plan.template.meta.slots.iter().filter(|s| s.kind == crate::template::SlotKind::Text) {
        if row.get(&s.id).and_then(Value::as_str).is_some_and(str::is_empty) && matches!(plan.assignment.by.get(&s.id), Some(By::Claude)) {
            row.insert(s.id.clone(), s.example.clone());
        }
    }
    translate(l, &plan.template, &row, to, model)?.cost()
}

/// A made row as a [`Row`] (for `vimmer template batch` and the app's projects).
pub fn row(made: &Made) -> Row {
    Row { values: made.values.clone(), problems: made.problems.clone() }
}

/// What a sample gives, read without fetching or asking anything.
#[derive(Debug, Clone)]
pub struct Tried {
    pub source: Source,
    pub plan_lines: Vec<String>,
    pub made: Made,
    pub cost: Cost,
    /// Where the sample differs from its `expect`.
    pub differences: Vec<String>,
}

/// Reads sample `k` (0-based) of the recipe: fields, who fills what, the row without Claude,
/// Claude's cost, and the differences from the sample's `expect`.
pub fn try_sample(l: &Loaded, templates: &Path, k: usize) -> Result<Tried, String> {
    let r = &l.recipe;
    let sample = r.samples.get(k).ok_or_else(|| format!("the recipe has {} sample(s)", r.samples.len()))?;
    let file = l.dir.join(&sample.input);
    let t = l.template(templates)?;
    let source = match r.input.kind {
        InputKind::Url => {
            let html = std::fs::read_to_string(&file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
            let url = sample.url.clone().unwrap_or_else(|| "https://example.com/".into());
            recipe_read::read_saved_page(l, &html, &url)
        }
        InputKind::Table | InputKind::Json => {
            let all = recipe_read::read_data(l, &file)?;
            let n = sample.row.unwrap_or(1).max(1);
            let count = all.len();
            all.into_iter().nth(n - 1).ok_or_else(|| format!("{} has {count} row(s); the sample asks for row {n}", sample.input))?
        }
    };
    let work = std::env::temp_dir().join(format!("vimmer-recipe-try-{}", std::process::id()));
    let plan = RecipePlan::new(l, t, source, None, None, None, &work)?;
    let made = plan.preview();
    let cost = plan.cost()?;
    let mut differences = Vec::new();
    let same = |got: Option<&Value>, want: &Value| -> bool {
        match (got, want) {
            (Some(g), w) if g == w => true,
            (Some(Value::Number(g)), Value::Number(w)) => (g.as_f64().unwrap_or(f64::NAN) - w.as_f64().unwrap_or(f64::NAN)).abs() < 1e-9,
            (Some(Value::String(g)), Value::Number(w)) | (Some(Value::Number(w)), Value::String(g)) => g.trim() == w.to_string() || recipe_read::first_number(g, false) == w.as_f64(),
            _ => false,
        }
    };
    for (id, want) in &sample.expect.fields {
        let got = plan.source.fields.get(id);
        if !same(got, want) {
            differences.push(format!("field {id}: expected {want}, got {}", got.map_or("nothing".to_string(), Value::to_string)));
        }
    }
    for (id, want) in &sample.expect.slots {
        let got = made.values.get(id);
        if !same(got, want) {
            differences.push(format!("slot {id}: expected {want}, got {}", got.map_or("nothing".to_string(), Value::to_string)));
        }
    }
    for (slot, want) in &sample.expect.pictures {
        let want = want.as_str().unwrap_or("");
        let got = match plan.assignment.by.get(slot) {
            Some(By::Picture(id)) => plan.source.pictures.iter().find(|p| &p.id == id).map(|p| if p.url.is_empty() { p.file.clone().unwrap_or_default() } else { p.url.clone() }),
            Some(By::Claude) => Some("(Claude chooses)".to_string()),
            _ => None,
        };
        if !got.as_deref().is_some_and(|g| g.contains(want) || g == "(Claude chooses)") {
            differences.push(format!("picture {slot}: expected one with `{want}`, got {}", got.unwrap_or_else(|| "none".into())));
        }
    }
    for m in &plan.source.missing {
        differences.push(format!("required field {m}: not found"));
    }
    let plan_lines = plan.who();
    let _ = std::fs::remove_dir_all(&work);
    Ok(Tried { source: plan.source, plan_lines, made, cost, differences })
}

#[cfg(test)]
#[path = "recipe_run_tests.rs"]
mod tests;
