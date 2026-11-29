//! One video in more languages: a filled row of a template, translated (`vimmer template
//! translate`, `vimmer product video --also ja,en`).
//!
//! One language is the standard. Its row (`rows.json`) is made once, from one set of material;
//! every other language is that row with its words translated: the same pictures, numbers,
//! colours and parts (an item left out stays out), so the videos look the same and only the
//! words and the voice change (the narration's voice follows its language).
//!
//! Claude gets the source row's texts as the material and fills a template made of exactly
//! those text slots ([`to_translate`]), with the same checks as any fill (limits, one retry).

use serde_json::{json, Map, Value};

use crate::model::Language;
use crate::product_video::Row;
use crate::template::{SlotKind, Template};

fn blank(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.trim().is_empty(),
        _ => false,
    }
}

pub fn language_name(l: Language) -> &'static str {
    match l {
        Language::Zh => "Simplified Chinese",
        Language::En => "English",
        Language::Ja => "Japanese",
    }
}

/// The code used in file and video names: `zh`, `en`, `ja`.
pub fn language_code(l: Language) -> &'static str {
    match l {
        Language::Zh => "zh",
        Language::En => "en",
        Language::Ja => "ja",
    }
}

/// The source row's texts, `id (label): text` a line each, in the template's order.
pub fn material(t: &Template, source: &Map<String, Value>) -> String {
    let mut out = String::from("The video to translate, slot by slot (id (label): its text):\n");
    for s in t.meta.slots.iter().filter(|s| s.kind == SlotKind::Text) {
        if let Some(v) = source.get(&s.id).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty()) {
            out.push_str(&format!("{} ({}): {}\n", s.id, s.label, v.replace('\n', " ")));
        }
    }
    out
}

/// The template as the model fills it: only the text slots the source fills, no groups (the
/// items are the source's).
pub fn to_translate(t: &Template, source: &Map<String, Value>) -> Template {
    let mut part = t.clone();
    part.meta.slots.retain(|s| s.kind == SlotKind::Text && !blank(source.get(&s.id)));
    part.meta.groups.clear();
    part
}

/// What the model is asked.
pub fn description(to: Language) -> String {
    let lang = language_name(to);
    format!(
        "Translate this video's text into {lang}. Each slot listed gets the translation of the same slot in the material, \
         nothing added and nothing left out: the same facts, numbers, units, product and brand names, and footnote marks (※1, *1). \
         Write it as a {lang} shop would write it, natural and concise; when a translation is over a slot's limit, word it more \
         briefly rather than drop a fact. A spoken slot must read naturally aloud in {lang}. People's names stay as written."
    )
}

/// The translated row: the source row with each text it fills replaced by `written`'s (one not
/// written is reported and left empty), named `name`.
pub fn row(t: &Template, written: &Map<String, Value>, source: &Map<String, Value>, name: &str) -> Row {
    let mut values = source.clone();
    let mut problems = Vec::new();
    values.insert("_name".into(), json!(name));
    for s in t.meta.slots.iter().filter(|s| s.kind == SlotKind::Text && !blank(source.get(&s.id))) {
        match written.get(&s.id).filter(|v| !blank(Some(v))) {
            Some(v) => {
                values.insert(s.id.clone(), v.clone());
            }
            None => {
                problems.push(format!("{}: not translated; fill it in", s.label));
                values.insert(s.id.clone(), json!(""));
            }
        }
    }
    Row { values, problems }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_translation_keeps_pictures_numbers_and_left_out_parts() {
        let t = crate::template::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../templates/product-showcase")).unwrap();
        let source: Map<String, Value> = serde_json::from_value(json!({"_name": "dryer", "name": "丝柔吹风机", "price": 49500, "accent_color": "#87583a",
            "hero_image": "assets/product/page-09.png", "review_1_quote": "很好用。", "review_2_quote": "", "narration_opening": "KINUJO丝柔吹风机。"}))
        .unwrap();
        let m = material(&t, &source);
        assert!(m.contains("name (Product name): 丝柔吹风机\n") && m.contains("narration_opening ("));
        assert!(!m.contains("hero_image") && !m.contains("review_2_quote") && !m.contains("49500"), "{m}");
        let part = to_translate(&t, &source);
        let ids: Vec<&str> = part.meta.slots.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["name", "narration_opening", "review_1_quote"]);
        assert!(part.meta.groups.is_empty());
        let written: Map<String, Value> = serde_json::from_value(json!({"name": "Silk Dryer", "narration_opening": "The KINUJO silk dryer."})).unwrap();
        let r = row(&t, &written, &source, "dryer-en");
        let v = &r.values;
        assert_eq!((v["_name"].as_str(), v["name"].as_str(), v["price"].as_i64()), (Some("dryer-en"), Some("Silk Dryer"), Some(49500)));
        assert_eq!((v["hero_image"].as_str(), v["accent_color"].as_str(), v["review_2_quote"].as_str()), (Some("assets/product/page-09.png"), Some("#87583a"), Some("")));
        assert_eq!(r.problems, ["Review 1: not translated; fill it in"]);
        assert_eq!(v["review_1_quote"], "");
    }
}
