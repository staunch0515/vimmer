//! The steps of a product video after the import, shared by `vimmer product video` /
//! `vimmer template translate` and "From a product page" in the app.
//!
//! - [`VideoPlan`]: the standard language. Claude writes the template's values from the import
//!   (`product.json`) in parts ([`crate::product_video::parts`]), seeing small copies of the
//!   pictures in the calls that choose pictures; the result is one row ([`Row`]).
//! - [`TranslatePlan`]: another language. Claude translates that row's texts; the pictures,
//!   numbers, colours and parts stay the same.
//!
//! Each plan says what it costs first ([`Cost`]) and sends nothing until it is run. A run reports
//! a line per call to `log` and stops between calls (and during one) when `limits` says so.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};
use vimmer_media::Limits;

use crate::generate::{FailureKind, GenerateFailure, LlmHelper, Usage};
use crate::model::Language;
use crate::product_video::{self, Row};
use crate::template::{self, SlotKind, Template};
use crate::template_ai::{self, FillOptions, PictureFile};
use crate::template_translate;

/// What a plan would cost, before anything is sent.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Cost {
    pub usd: f64,
    pub calls: usize,
    pub input_tokens: u64,
    pub output_tokens: u64,
}

impl Cost {
    pub fn add(&mut self, other: &Cost) {
        self.usd += other.usd;
        self.calls += other.calls;
        self.input_tokens += other.input_tokens;
        self.output_tokens += other.output_tokens;
    }
}

fn failure(kind: FailureKind, message: impl Into<String>, usage: Usage) -> GenerateFailure {
    GenerateFailure { kind, message: message.into(), attempts: Vec::new(), usage }
}

/// Fills `seen` in `parts`, one call each, then (with `ask_again`) once more for required slots
/// still empty. Each call is told what the earlier ones wrote, and which pictures they used.
/// `opts.description` is the base description; `pictures_for` gives a part's pictures. Returns
/// the values and what every call used.
#[allow(clippy::too_many_arguments)]
pub fn fill_parts(
    helper: &LlmHelper,
    seen: &Template,
    parts: &[Template],
    opts: &mut FillOptions,
    work_dir: &Path,
    pictures_for: &dyn Fn(&Template) -> Vec<PictureFile>,
    picture_slots: &BTreeSet<String>,
    ask_again: bool,
    limits: &Limits,
    key_present: bool,
    log: &mut dyn FnMut(&str),
) -> Result<(Map<String, Value>, Usage), GenerateFailure> {
    let mut written: Map<String, Value> = Map::new();
    let mut total = Usage::default();
    let base = opts.description.clone();
    // What the caller already wrote (a recipe's direct values) stays in front of the calls' own.
    let base_written = opts.written.clone().unwrap_or_default();
    let mut calls: Vec<Template> = parts.to_vec();
    let mut k = 0;
    let result = loop {
        if k >= calls.len() {
            break Ok(());
        }
        if (limits.cancelled)() {
            break Err(failure(FailureKind::Cancelled, "Stopped.", total));
        }
        let part = calls[k].clone();
        opts.pictures = pictures_for(&part);
        let used = part_pictures(picture_slots, &written);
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
        opts.written = Some(format!("{base_written}{}", product_video::written_lines(seen, &written, 20_000))).filter(|w| !w.trim().is_empty());
        let n = template::ai_slots(&part.meta).len();
        if last {
            log(&format!("Asking {} again for {n} slot(s) left empty", opts.model));
        } else {
            log(&format!("Asking {} to write part {} of {} ({n} slots)", opts.model, k + 1, parts.len()));
        }
        let got = match template_ai::fill_with_model(helper, &part, opts, work_dir, limits, key_present) {
            Ok(g) => g,
            Err(mut e) => {
                e.usage.add(&total);
                if k > 0 {
                    log(&format!("{k} of {} calls were made ({}) before this failed", calls.len(), e.usage));
                }
                break Err(e);
            }
        };
        total.add(&got.usage);
        for line in &got.rejected {
            log(&format!("not taken: {line}"));
        }
        if let Some(note) = &got.note {
            log(&format!("note: {note}"));
        }
        written.extend(got.values.into_iter().filter(|(k, _)| seen.slot(k).is_some()));
        k += 1;
        if ask_again && k == parts.len() {
            if let Some(missing) = product_video::still_empty(seen, &written) {
                calls.push(missing);
            }
        }
    };
    opts.description = base;
    opts.written = Some(base_written).filter(|w| !w.trim().is_empty());
    result?;
    log(&format!("{} wrote {} value(s) · {total}", opts.model, written.len()));
    Ok((written, total))
}

/// The picture ids among `written`'s picture slots, in order, without repeats.
fn part_pictures(picture_slots: &BTreeSet<String>, written: &Map<String, Value>) -> Vec<String> {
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

fn estimate_parts(parts: &[Template], opts: &FillOptions, pictures_for: &dyn Fn(&Template) -> Vec<PictureFile>) -> Result<Cost, String> {
    let mut o = opts.clone();
    let mut cost = Cost::default();
    for part in parts {
        o.pictures = pictures_for(part);
        let e = template_ai::estimate(part, &o)?;
        cost.add(&Cost { usd: e.usd, calls: 1, input_tokens: e.input_tokens, output_tokens: e.output_tokens });
    }
    Ok(cost)
}

/// The standard language's video from an import: what Claude is asked, in parts.
pub struct VideoPlan {
    pub template: Template,
    /// The template as Claude fills it (picture slots take ids).
    seen: Template,
    parts: Vec<Template>,
    pub opts: FillOptions,
    /// The import's folder and its `product.json`.
    dir: PathBuf,
    doc: Value,
    /// Small copies of the pictures, made in `work_dir` when the plan runs; empty: none shown.
    thumbs: Vec<PictureFile>,
    picture_slots: BTreeSet<String>,
}

impl VideoPlan {
    /// The plan for the import in `dir` with template `t`, written in `language` (default: the
    /// page's) by `model`. `thumbnails`: show Claude the pictures (small copies, made in
    /// `work_dir/thumbnails` when it runs).
    pub fn new(dir: &Path, t: Template, language: Option<Language>, model: &str, thumbnails: bool, work_dir: &Path) -> Result<Self, String> {
        let file = dir.join("product.json");
        let text = std::fs::read_to_string(&file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        let doc: Value = serde_json::from_str(&text).map_err(|e| format!("{} is not a product import: {e}", file.display()))?;
        let seen = product_video::with_picture_slots(&t);
        let language = language.unwrap_or_else(|| product_video::language_of(doc["page"]["text"].as_str().unwrap_or("")));
        let mut opts = FillOptions::new(product_video::description(&doc), language);
        opts.model = model.to_string();
        opts.material = Some(product_video::material(&doc));
        opts.timeout = std::time::Duration::from_secs(300);
        if let Some(why) = template_ai::problem(&seen, &opts) {
            return Err(why);
        }
        // In parts: one reply for every slot is too long to come back whole.
        let parts = product_video::parts(&seen, product_video::SLOTS_PER_CALL);
        let thumbs = if thumbnails { product_video::thumbnail_plan(&doc, &work_dir.join("thumbnails")) } else { Vec::new() };
        let picture_slots = t.meta.slots.iter().filter(|s| s.kind == SlotKind::Image).map(|s| s.id.clone()).collect();
        Ok(Self { template: t, seen, parts, opts, dir: dir.to_path_buf(), doc, thumbs, picture_slots })
    }

    pub fn language(&self) -> Language {
        self.opts.language
    }

    /// The video's name (from the product).
    pub fn name(&self) -> String {
        product_video::video_name(&self.doc)
    }

    fn pictures_for(&self, part: &Template) -> Vec<PictureFile> {
        if part.meta.slots.iter().any(|s| self.picture_slots.contains(&s.id)) {
            self.thumbs.clone()
        } else {
            Vec::new()
        }
    }

    pub fn cost(&self) -> Result<Cost, String> {
        estimate_parts(&self.parts, &self.opts, &|p| self.pictures_for(p))
    }

    /// Makes the small copies of the pictures with `ffmpeg`.
    fn make_thumbnails(&self, ffmpeg: &Path) -> Result<(), String> {
        let Some(first) = self.thumbs.first() else { return Ok(()) };
        if let Some(parent) = first.file.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        for (th, pic) in self.thumbs.iter().zip(self.doc["pictures"].as_array().into_iter().flatten()) {
            let src = self.dir.join(pic["file"].as_str().unwrap_or(""));
            let status = std::process::Command::new(ffmpeg)
                .args(["-y", "-v", "error", "-i"])
                .arg(&src)
                .args(["-frames:v", "1", "-vf", &format!("scale={}:{},format=yuvj420p", th.width, th.height), "-q:v", "5"])
                .arg(&th.file)
                .status()
                .map_err(|e| format!("cannot run ffmpeg ({}): {e}", ffmpeg.display()))?;
            if !status.success() {
                return Err(format!("could not make a small copy of {}", src.display()));
            }
        }
        Ok(())
    }

    /// Asks Claude (see [`fill_parts`]) and returns the row. `work_dir` holds the helper's files
    /// and the small copies; it is removed at the end.
    pub fn run(&mut self, helper: &LlmHelper, ffmpeg: &Path, work_dir: &Path, limits: &Limits, key_present: bool, log: &mut dyn FnMut(&str)) -> Result<(Row, Usage), GenerateFailure> {
        let result = (|| {
            self.make_thumbnails(ffmpeg).map_err(|e| failure(FailureKind::Helper, e, Usage::default()))?;
            let thumbs = self.thumbs.clone();
            let picture_slots = self.picture_slots.clone();
            let pictures_for = |part: &Template| if part.meta.slots.iter().any(|s| picture_slots.contains(&s.id)) { thumbs.clone() } else { Vec::new() };
            let (written, usage) = fill_parts(helper, &self.seen, &self.parts, &mut self.opts, work_dir, &pictures_for, &self.picture_slots, true, limits, key_present, log)?;
            Ok((product_video::row(&self.template, &written, &self.doc, &self.name()), usage))
        })();
        let _ = std::fs::remove_dir_all(work_dir);
        result
    }
}

/// One row in another language: Claude translates its texts.
pub struct TranslatePlan {
    pub template: Template,
    source: Map<String, Value>,
    /// The texts to translate, as a template.
    part: Template,
    parts: Vec<Template>,
    pub opts: FillOptions,
    /// The translated row's name: the source's with the language's code (`dryer-en`).
    pub name: String,
    /// Slots kept as they are ([`Self::keeping`]).
    kept: Vec<String>,
}

impl TranslatePlan {
    pub fn new(t: Template, source: &Map<String, Value>, to: Language, model: &str) -> Result<Self, String> {
        let part = template_translate::to_translate(&t, source);
        let parts = product_video::parts(&part, product_video::SLOTS_PER_CALL);
        let mut opts = FillOptions::new(template_translate::description(to), to);
        opts.model = model.to_string();
        opts.material = Some(template_translate::material(&t, source));
        opts.timeout = std::time::Duration::from_secs(300);
        if let Some(why) = template_ai::problem(&part, &opts) {
            return Err(why);
        }
        let source_name = source.get("_name").and_then(Value::as_str).map(String::from).unwrap_or_else(|| t.meta.id.clone());
        let name = format!("{source_name}-{}", template_translate::language_code(to));
        Ok(Self { template: t, source: source.clone(), part, parts, opts, name, kept: Vec::new() })
    }

    /// The same, keeping `slots` as they are (names, addresses, phone numbers).
    pub fn keeping(mut self, slots: &[String]) -> Self {
        self.part.meta.slots.retain(|s| !slots.contains(&s.id));
        self.kept = slots.to_vec();
        self.part.meta.groups.clear();
        self.parts = product_video::parts(&self.part, product_video::SLOTS_PER_CALL);
        self
    }

    pub fn texts(&self) -> usize {
        self.part.meta.slots.len()
    }

    pub fn cost(&self) -> Result<Cost, String> {
        estimate_parts(&self.parts, &self.opts, &|_| Vec::new())
    }

    /// Asks Claude, then once more for texts that came back untranslated; a text still missing is
    /// named in the row's problems.
    pub fn run(&mut self, helper: &LlmHelper, work_dir: &Path, limits: &Limits, key_present: bool, log: &mut dyn FnMut(&str)) -> Result<(Row, Usage), GenerateFailure> {
        let none = BTreeSet::new();
        let result = (|| {
            let (mut written, mut usage) = fill_parts(helper, &self.part, &self.parts, &mut self.opts, work_dir, &|_| Vec::new(), &none, false, limits, key_present, log)?;
            let mut missing = self.part.clone();
            missing.meta.slots.retain(|s| written.get(&s.id).and_then(Value::as_str).is_none_or(|v| v.trim().is_empty()));
            if !missing.meta.slots.is_empty() {
                log(&format!("Asking again for {} text(s)", missing.meta.slots.len()));
                match fill_parts(helper, &missing, std::slice::from_ref(&missing), &mut self.opts, work_dir, &|_| Vec::new(), &none, false, limits, key_present, log) {
                    Ok((w, u)) => {
                        written.extend(w);
                        usage.add(&u);
                    }
                    Err(e) if e.kind == FailureKind::Cancelled => return Err(e),
                    Err(e) => log(&e.message),
                }
            }
            for id in &self.kept {
                if let Some(v) = self.source.get(id) {
                    written.insert(id.clone(), v.clone());
                }
            }
            Ok((template_translate::row(&self.template, &written, &self.source, &self.name), usage))
        })();
        let _ = std::fs::remove_dir_all(work_dir);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn showcase() -> Template {
        template::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../templates/product-showcase")).unwrap()
    }

    #[test]
    fn a_translation_plan_costs_its_parts_and_names_the_row_by_language() {
        let source: Map<String, Value> = serde_json::from_value(json!({"_name": "dryer", "name": "丝柔吹风机", "narration_opening": "KINUJO丝柔吹风机。", "price": 49500})).unwrap();
        let plan = TranslatePlan::new(showcase(), &source, Language::En, template_ai::DEFAULT_MODEL).unwrap();
        assert_eq!((plan.name.as_str(), plan.texts()), ("dryer-en", 2));
        let cost = plan.cost().unwrap();
        assert_eq!(cost.calls, 1);
        assert!(cost.usd > 0.0 && cost.input_tokens > 0);
    }

    #[test]
    fn a_video_plan_reads_the_import_and_shows_pictures_only_to_the_parts_that_choose_them() {
        let dir = std::env::temp_dir().join(format!("vimmer-plan-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let doc = json!({"schema": "vimmer-product/1", "source": "https://shop.example/p", "product": {"name": "Silk Dryer", "brand": "KINUJO"},
            "page": {"title": "Silk Dryer", "text": "大风量速干，打造柔顺丝滑光泽秀发。将吹干时光变为幸福享受。", "text_marked": "大风量速干，打造柔顺丝滑光泽秀发。[P01] 将吹干时光变为幸福享受。"},
            "pictures": [{"id": "P01", "file": "assets/product/page-01.jpg", "width": 1200, "height": 800, "from": "page"}]});
        std::fs::write(dir.join("product.json"), doc.to_string()).unwrap();
        let plan = VideoPlan::new(&dir, showcase(), None, template_ai::DEFAULT_MODEL, true, &dir.join("work")).unwrap();
        assert_eq!(plan.language(), Language::Zh);
        assert_eq!(plan.thumbs.len(), 1);
        let with = plan.cost().unwrap();
        let mut none = VideoPlan::new(&dir, showcase(), Some(Language::En), template_ai::DEFAULT_MODEL, false, &dir.join("work")).unwrap();
        assert_eq!(none.language(), Language::En);
        let without = none.cost().unwrap();
        assert_eq!(with.calls, without.calls);
        assert!(with.calls > 1 && with.usd > without.usd, "{with:?} {without:?}");
        // Stopped before the first call: nothing is sent.
        let helper = LlmHelper { python: "/nonexistent/python".into(), dir: dir.join("helper"), env: Default::default() };
        let stop = Limits { timeout: None, cancelled: std::sync::Arc::new(|| true) };
        let mut lines = Vec::new();
        let err = none.run(&helper, Path::new("ffmpeg"), &dir.join("work"), &stop, true, &mut |l| lines.push(l.to_string())).unwrap_err();
        assert_eq!(err.kind, FailureKind::Cancelled);
        assert!(lines.is_empty(), "{lines:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
