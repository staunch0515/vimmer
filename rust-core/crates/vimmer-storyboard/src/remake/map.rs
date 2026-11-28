//! Step 2 of a remake: each outline scene (or each layout, once) becomes a scene of the scene
//! library with its slots filled.
//!
//! **Rules** (the default; nothing leaves the machine). A scene's *shape* is read from its text
//! and steps ([`shape_of`]); each shape names a library scene ([`Shape::template`]) and a placer
//! puts the scene's texts into that scene's slots ([`place`]). Text longer than a slot allows is
//! shortened at a sentence or word boundary and the scene says so. Where no library scene fits,
//! the closest is used and the scene is listed as a gap ([`Mapping::gap`]).
//!
//! Scenes that share a layout are mapped once, by the layout's majority shape, so every one of
//! them becomes the same scene with different content.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::outline::{OScene, OText, Outline, Role};
use crate::scene_template::{Format, SceneTemplate};
use crate::template::SlotKind;

/// The kinds of scene the rules tell apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    /// Rows highlighted one after another (a shot with steps).
    StepRows,
    /// Three to five similar lines (a list on screen without steps).
    List,
    /// A big line with one to three smaller lines (a phonetic line, translations).
    Card,
    /// A heading and long paragraphs.
    Slide,
    /// Words in quotation marks, maybe with who said them.
    Quote,
    /// A number as the main line.
    Number,
    /// The last scene asks to subscribe, follow or visit.
    Ending,
    /// A title and one short line.
    TitleBody,
    /// A sentence with a short heading above it (THE PROBLEM, Step 2).
    Statement,
    /// A title alone (maybe with a small label).
    Title,
    /// Nothing on screen to keep (footage, pictures).
    NoText,
}

impl Shape {
    /// The library scene the rules use for this shape (`landscape` / `portrait` differ only for
    /// the title-and-line card, whose library scene has a version per format).
    pub fn template(self, format: Format) -> &'static str {
        match self {
            Shape::StepRows | Shape::List => "highlight-rows",
            Shape::Card => "phrase-card",
            Shape::Slide => "text-slide",
            Shape::Quote => "quote",
            Shape::Number => "key-number",
            Shape::Ending => "wrap-up",
            Shape::TitleBody => match format {
                Format::Landscape => "feature-left",
                Format::Portrait => "feature-stack",
            },
            Shape::Statement => "statement",
            Shape::Title | Shape::NoText => "chapter",
        }
    }

    pub fn describe(self) -> &'static str {
        match self {
            Shape::StepRows => "rows highlighted in turn",
            Shape::List => "a list",
            Shape::Card => "a card: a big line and smaller lines",
            Shape::Slide => "a heading and paragraphs",
            Shape::Quote => "a quote",
            Shape::Number => "a number",
            Shape::Ending => "an ending that asks for something",
            Shape::TitleBody => "a title and a line",
            Shape::Statement => "a sentence under a heading",
            Shape::Title => "a title",
            Shape::NoText => "no text on screen",
        }
    }
}

const QUOTES: [(char, char); 5] = [('“', '”'), ('"', '"'), ('「', '」'), ('『', '』'), ('«', '»')];
const ASKS: [&str; 16] = [
    "subscribe", "follow", "like", "comment", "share", "link", "website", "www.", "http", "訂閱", "订阅", "关注", "關注", "点赞", "點贊", "點讚",
];

/// The text asks to subscribe, follow, like ... (whole words; CJK as written).
fn asks(text: &str) -> bool {
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric() && c != '.').collect();
    ASKS.iter().any(|a| if a.is_ascii() && !a.contains('.') { words.contains(a) } else { lower.contains(a) })
}

fn chars(s: &str) -> usize {
    s.chars().count()
}

fn is_quote(t: &str) -> bool {
    let t = t.trim();
    QUOTES.iter().any(|(a, b)| t.starts_with(*a) && t.trim_end_matches(['.', '。']).ends_with(*b) && chars(t) > 8)
}

fn is_number(t: &str) -> bool {
    let t = t.trim();
    let digits = t.chars().filter(char::is_ascii_digit).count();
    digits >= 1 && chars(t) <= 8 && digits * 2 >= t.chars().filter(|c| !c.is_whitespace()).count()
}

/// The texts that are content (not phonetic helpers, not corner labels).
fn lines(s: &OScene) -> Vec<&OText> {
    s.texts.iter().filter(|t| t.role != Role::Label).collect()
}

/// The shape of one scene (`last`: it is the reference's last scene).
pub fn shape_of(s: &OScene, last: bool) -> Shape {
    let content = lines(s);
    if s.steps.len() >= 2 {
        return Shape::StepRows;
    }
    if content.is_empty() {
        return if s.texts.is_empty() { Shape::NoText } else { Shape::Title };
    }
    let total: usize = content.iter().map(|t| chars(&t.text)).sum();
    if content.iter().any(|t| chars(&t.text) > 100) || total > 220 {
        return Shape::Slide;
    }
    // An ending asks in a short, button-like text (Subscribe, 訂閱) or gives a link.
    let link = s.texts.iter().any(|t| t.text.contains("http") || t.text.contains("www."));
    if last && total <= 120 && (link || s.texts.iter().any(|t| chars(&t.text) <= 24 && asks(&t.text))) {
        return Shape::Ending;
    }
    if content.iter().any(|t| is_quote(&t.text)) {
        return Shape::Quote;
    }
    let bodies: Vec<&&OText> = content.iter().filter(|t| t.role == Role::Body).collect();
    // A list: three or more lines of about the same size, left edges lined up.
    if bodies.len() >= 3 {
        let x0 = bodies[0].x;
        let size0 = bodies[0].size;
        let aligned = bodies.iter().all(|b| (b.x - x0).abs() < 0.04 && (b.size / size0.max(1e-4) - 1.0).abs() < 0.25);
        let has_phonetic = bodies.iter().any(|b| b.phonetic);
        if aligned && !has_phonetic && bodies.len() >= 3 && s.first(Role::Title).is_some_and(|t| t.size > size0 * 1.1) {
            return Shape::List;
        }
    }
    let title = s.main_line();
    if title.is_some_and(|t| is_number(&t.text)) && content.len() <= 2 {
        return Shape::Number;
    }
    // One sentence (five words, or twelve CJK characters) under a short heading.
    if content.len() == 1 {
        let line = content[0];
        let sentence = line.text.split_whitespace().count() >= 5 || line.text.chars().filter(|c| (*c as u32) >= 0x3400).count() >= 12;
        let heading = s.of(Role::Label).any(|l| chars(&l.text) <= 20 && !is_number(&l.text) && l.y < line.y);
        if sentence && heading && chars(&line.text) <= 80 {
            return Shape::Statement;
        }
    }
    match content.len() {
        1 => Shape::Title,
        2 if !bodies.iter().any(|b| b.phonetic) => Shape::TitleBody,
        _ => Shape::Card,
    }
}

/// What one scene of the outline became.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mapping {
    pub scene: usize,
    pub shape: Shape,
    pub template: String,
    /// What the scene is for (only when a model named it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    pub values: Map<String, Value>,
    /// The library had nothing that fits: why the closest was used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap: Option<String>,
    /// Texts of the scene that went nowhere.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<String>,
    /// Values shortened to fit their slot.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shortened: Vec<String>,
    /// Required slots nothing filled: they show the library's example (to rewrite).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub examples: Vec<String>,
    /// `rules` or the model's name.
    pub by: String,
}

/// Every text slot the content does not fill: empty when optional (a remake never shows the
/// library's example text), listed when required.
pub fn no_examples(template: &SceneTemplate, m: &mut Mapping) {
    m.examples.clear();
    for slot in template.meta.slots.iter().filter(|s| s.kind == SlotKind::Text && !s.spoken) {
        let empty = m.values.get(&slot.id).is_none_or(|v| v.as_str().is_some_and(|t| t.trim().is_empty()));
        if !empty {
            continue;
        }
        if slot.required {
            m.values.remove(&slot.id);
            m.examples.push(slot.label.clone());
        } else {
            m.values.insert(slot.id.clone(), Value::String(String::new()));
        }
    }
}

/// `text` cut to at most `max` characters: at the last sentence end, else clause, else word
/// before the limit, with an ellipsis.
pub fn fit_text(text: &str, max: usize) -> (String, bool) {
    let t = text.trim();
    if chars(t) <= max {
        return (t.to_string(), false);
    }
    let cut: String = t.chars().take(max.saturating_sub(1)).collect();
    let at = |set: &[char]| cut.char_indices().filter(|(_, c)| set.contains(c)).map(|(i, c)| i + c.len_utf8()).next_back();
    let end = at(&['.', '!', '?', '。', '！', '？'])
        .filter(|&i| i * 2 > cut.len())
        .or_else(|| at(&[',', ';', ':', '，', '；', '：', '、']).filter(|&i| i * 2 > cut.len()))
        .or_else(|| at(&[' ']).filter(|&i| i * 2 > cut.len()).map(|i| i - 1))
        .unwrap_or(cut.len());
    let mut out = cut[..end].trim_end().trim_end_matches([',', '，', '、', ';', '；', ':', '：']).to_string();
    out.push('…');
    (out, true)
}

/// A first guess at what each scene is for, from its place and shape (the model does better).
fn number_of(label: Option<&OText>) -> String {
    label.map(|l| l.text.trim().to_string()).filter(|t| chars(t) <= 3).unwrap_or_default()
}

/// Puts `s`'s texts into the slots of `template` (the rule placer of each library scene the
/// rules use; any other scene gets its text slots in order). Returns the values and the texts
/// that went nowhere.
pub fn place(template: &SceneTemplate, s: &OScene) -> (Map<String, Value>, Vec<String>) {
    let mut v = Map::new();
    let mut used: Vec<String> = Vec::new();
    let put = |v: &mut Map<String, Value>, used: &mut Vec<String>, slot: &str, t: Option<&OText>| {
        if let Some(t) = t {
            if template.slot(slot).is_some() && !v.contains_key(slot) {
                v.insert(slot.into(), Value::String(t.text.clone()));
                used.push(t.read.clone());
            }
        }
    };
    let titles: Vec<&OText> = s.of(Role::Title).collect();
    let bodies: Vec<&OText> = s.of(Role::Body).filter(|t| !t.phonetic).collect();
    let phon: Vec<&OText> = s.of(Role::Body).filter(|t| t.phonetic).collect();
    let labels: Vec<&OText> = s.of(Role::Label).collect();
    let main = s.main_line();
    let others: Vec<&OText> = s.texts.iter().filter(|t| Some(*t) != main && t.role != Role::Label && !t.phonetic).collect();
    match template.meta.id.as_str() {
        "highlight-rows" => {
            put(&mut v, &mut used, "title", titles.first().copied());
            // The subtitle: a label right under the title.
            if let Some(t) = titles.first() {
                let sub = labels.iter().find(|l| l.y > t.y && l.y < t.y + t.h + 0.06 && l.x < t.x + t.w).copied();
                put(&mut v, &mut used, "subtitle", sub);
            }
            if s.steps.len() >= 2 {
                for (n, step) in s.steps.iter().take(5).enumerate() {
                    let n = n + 1;
                    // A step's own texts: the longest is the row, a short one its tag, the rest its note.
                    let texts: Vec<&OText> = step.text.iter().filter_map(|x| s.texts.iter().find(|t| t.read == *x || t.text == *x)).collect();
                    let row = texts.iter().filter(|t| t.role != Role::Label && !t.phonetic).max_by_key(|t| chars(&t.text)).copied();
                    let tag = texts.iter().filter(|t| t.role == Role::Label && !is_number(&t.text)).min_by_key(|t| chars(&t.text)).copied();
                    if let Some(r) = row {
                        let (main, note) = split_translation(&r.text);
                        v.insert(format!("row_{n}"), Value::String(main));
                        if let Some(note) = note {
                            v.insert(format!("note_{n}"), Value::String(note));
                        }
                        used.push(r.read.clone());
                    } else if !step.speech.is_empty() {
                        v.insert(format!("row_{n}"), Value::String(step.speech.clone()));
                    }
                    if let Some(t) = tag {
                        v.insert(format!("tag_{n}"), Value::String(t.text.clone()));
                        used.push(t.read.clone());
                    }
                    for t in &texts {
                        if t.role == Role::Label && is_number(&t.text) {
                            used.push(t.read.clone());
                        }
                    }
                }
            } else {
                for (n, b) in bodies.iter().take(5).enumerate() {
                    let (main, note) = split_translation(&b.text);
                    v.insert(format!("row_{}", n + 1), Value::String(main));
                    if let Some(note) = note {
                        v.insert(format!("note_{}", n + 1), Value::String(note));
                    }
                    used.push(b.read.clone());
                }
            }
        }
        "phrase-card" => {
            put(&mut v, &mut used, "phrase", main);
            put(&mut v, &mut used, "sound", phon.first().copied());
            let rest: Vec<&OText> = others.iter().copied().filter(|t| !t.phonetic).collect();
            put(&mut v, &mut used, "meaning", rest.first().copied());
            put(&mut v, &mut used, "meaning_2", rest.get(1).copied());
            put(&mut v, &mut used, "tag", labels.first().copied());
        }
        "text-slide" => {
            let heading = titles.first().copied().filter(|t| chars(&t.text) <= 60);
            put(&mut v, &mut used, "heading", heading);
            let mut paras: Vec<&OText> = s.texts.iter().filter(|t| t.role != Role::Label && Some(*t) != heading).collect();
            paras.sort_by(|a, b| a.y.total_cmp(&b.y));
            put(&mut v, &mut used, "text", paras.first().copied());
            put(&mut v, &mut used, "text_2", paras.get(1).copied());
            let page = labels.iter().find(|l| is_number(&l.text)).copied();
            put(&mut v, &mut used, "page", page);
        }
        "quote" => {
            let q = s.texts.iter().find(|t| is_quote(&t.text)).or(main);
            if let Some(q) = q {
                let inner = q.text.trim().trim_matches(|c: char| QUOTES.iter().any(|(a, b)| c == *a || c == *b)).trim().to_string();
                v.insert("quote".into(), Value::String(inner));
                used.push(q.read.clone());
            }
            let who = s.texts.iter().find(|t| Some(*t) != q && !t.phonetic).filter(|t| chars(&t.text) <= 40);
            if let Some(w) = who {
                v.insert("author".into(), Value::String(w.text.trim_start_matches(['—', '-', '–', ' ']).to_string()));
                used.push(w.read.clone());
            }
        }
        "key-number" => {
            if let Some(m) = main {
                let digits: String = m.text.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect();
                let suffix: String = m.text.trim().chars().rev().take_while(|c| !c.is_ascii_digit()).collect::<Vec<_>>().into_iter().rev().collect();
                if let Ok(n) = digits.parse::<f64>() {
                    v.insert("value".into(), serde_json::json!(n));
                    if !suffix.trim().is_empty() {
                        v.insert("suffix".into(), Value::String(suffix.trim().to_string()));
                    }
                    used.push(m.read.clone());
                }
            }
            put(&mut v, &mut used, "label", others.first().copied());
        }
        "wrap-up" => {
            put(&mut v, &mut used, "title", main);
            let mut rest: Vec<&OText> = s.texts.iter().filter(|t| Some(*t) != main).collect();
            rest.sort_by_key(|t| chars(&t.text));
            // The shortest line is the button, a longer one the line under the title.
            put(&mut v, &mut used, "cta", rest.first().copied().filter(|t| chars(&t.text) <= 22));
            put(&mut v, &mut used, "body", rest.get(1).copied());
        }
        "feature-left" | "feature-right" | "feature-stack" => {
            v.insert("number".into(), Value::String(number_of(labels.first().copied())));
            if let Some(l) = labels.first().filter(|l| chars(&l.text) <= 3) {
                used.push(l.read.clone());
            }
            put(&mut v, &mut used, "title", main);
            put(&mut v, &mut used, "body", others.first().copied());
        }
        "statement" => {
            put(&mut v, &mut used, "statement", main);
            put(&mut v, &mut used, "label", labels.iter().find(|l| main.is_none_or(|m| l.y < m.y)).copied());
        }
        "chapter" => {
            put(&mut v, &mut used, "title", main.or(labels.first().copied()));
            let label = labels.iter().find(|l| Some(**l) != main).copied();
            match label {
                Some(l) => put(&mut v, &mut used, "label", Some(l)),
                None => {
                    v.insert("label".into(), Value::String(String::new()));
                }
            }
            if main.is_none() && labels.is_empty() {
                // Nothing on screen: the first words said, so the scene is not the example.
                if let Some(sp) = s.speech.as_deref().filter(|t| !t.is_empty()) {
                    v.insert("title".into(), Value::String(sp.to_string()));
                }
            }
        }
        _ => {
            // Any other scene: its required text slots take the texts in reading order.
            let mut texts = s.texts.iter().filter(|t| !t.phonetic);
            for slot in template.meta.slots.iter().filter(|s| s.kind == SlotKind::Text && !s.spoken) {
                if let Some(t) = texts.next() {
                    v.insert(slot.id.clone(), Value::String(t.text.clone()));
                    used.push(t.read.clone());
                }
            }
        }
    }
    let left_out = s.texts.iter().filter(|t| !used.contains(&t.read)).map(|t| t.text.clone()).collect();
    (v, left_out)
}

/// `"I watered the plants. 我给花浇了水。"` → (`I watered the plants.`, `我给花浇了水。`): a line
/// in one script followed by its translation in another. Otherwise the line alone.
pub fn split_translation(s: &str) -> (String, Option<String>) {
    let t = s.trim();
    let first_cjk = t.char_indices().find(|(_, c)| matches!(*c as u32, 0x3040..=0x30ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xac00..=0xd7af));
    if let Some((i, _)) = first_cjk {
        let (a, b) = (t[..i].trim(), t[i..].trim());
        let latin = a.chars().filter(|c| c.is_ascii_alphabetic()).count();
        let b_latin = b.chars().filter(|c| c.is_ascii_alphabetic()).count();
        if latin >= 3 && b_latin * 4 < chars(b) {
            return (a.to_string(), Some(b.to_string()));
        }
    }
    (t.to_string(), None)
}

/// The values made to fit their slots (shortened where too long, dropped where unknown) and
/// what was shortened.
pub fn fit_values(template: &SceneTemplate, values: &Map<String, Value>) -> (Map<String, Value>, Vec<String>) {
    let mut out = Map::new();
    let mut shortened = Vec::new();
    for (k, v) in values {
        let Some(slot) = template.slot(k) else { continue };
        match (slot.kind, v) {
            (SlotKind::Text, Value::String(s)) => {
                let max = slot.max.map_or(crate::template::DEFAULT_TEXT_MAX, |m| m as usize);
                let (t, cut) = fit_text(s, max);
                if cut {
                    shortened.push(format!("{}: {} → {} characters", slot.label, chars(s), chars(&t)));
                }
                out.insert(k.clone(), Value::String(t));
            }
            _ => {
                if slot.value(Some(v)).is_ok() {
                    out.insert(k.clone(), v.clone());
                }
            }
        }
    }
    (out, shortened)
}

/// Why a shape's library scene is only the closest, when it is.
fn gap_of(shape: Shape, s: &OScene) -> Option<String> {
    match shape {
        Shape::NoText => Some("nothing on screen to keep (the reference shows pictures or footage); a title with the first words said stands in".into()),
        Shape::StepRows if s.steps.len() > 5 => Some(format!("{} rows highlighted; the library scene has 5, the rest are left out", s.steps.len())),
        Shape::List if s.of(Role::Body).count() > 5 => Some("more than 5 lines in the list; the library scene has 5".into()),
        _ => None,
    }
}

/// The rule mapping of one scene to `template` (its shape's, or one given).
pub fn map_scene(library: &[SceneTemplate], format: Format, s: &OScene, shape: Shape, template_id: &str) -> Mapping {
    let t = library.iter().find(|t| t.meta.id == template_id && t.supports(format));
    let Some(t) = t else {
        return Mapping {
            scene: s.n,
            shape,
            template: template_id.into(),
            role: None,
            values: Map::new(),
            gap: Some(format!("the library has no `{template_id}` for {}", format.name())),
            left_out: s.texts.iter().map(|t| t.text.clone()).collect(),
            shortened: Vec::new(),
            examples: Vec::new(),
            by: "rules".into(),
        };
    };
    let (raw, left_out) = place(t, s);
    let (values, shortened) = fit_values(t, &raw);
    let mut m = Mapping {
        scene: s.n,
        shape,
        template: t.meta.id.clone(),
        role: None,
        values,
        gap: gap_of(shape, s),
        left_out,
        shortened,
        examples: Vec::new(),
        by: "rules".into(),
    };
    no_examples(t, &mut m);
    m
}

/// The shape every scene of a layout gets: the most common among them (ties: the first seen).
pub fn layout_shape(o: &Outline, layout: &str) -> Shape {
    let last = o.scenes.last().map(|s| s.n);
    let mut counts: Vec<(Shape, usize)> = Vec::new();
    for s in o.scenes.iter().filter(|s| s.layout.as_deref() == Some(layout)) {
        let sh = shape_of(s, Some(s.n) == last);
        match counts.iter_mut().find(|(k, _)| *k == sh) {
            Some((_, n)) => *n += 1,
            None => counts.push((sh, 1)),
        }
    }
    let best = counts.iter().map(|(_, n)| *n).max().unwrap_or(0);
    counts.into_iter().find(|(_, n)| *n == best).map_or(Shape::Card, |(s, _)| s)
}

/// How a layout's slots go into a library scene's slots: (scene slot, layout slot), read from the
/// rule placement of its fullest row, so every row is filled the same way.
pub fn layout_plan(o: &Outline, layout: &str, template: &SceneTemplate) -> Vec<(String, String)> {
    let rows: Vec<&OScene> = o.scenes.iter().filter(|s| s.layout.as_deref() == Some(layout)).collect();
    let Some(full) = rows.iter().max_by_key(|s| (s.slots.len(), std::cmp::Reverse(s.n))) else { return Vec::new() };
    let (values, _) = place(template, full);
    let mut plan = Vec::new();
    for (slot, v) in &values {
        let Some(text) = v.as_str() else { continue };
        if let Some((name, _)) = full.slots.iter().find(|(_, t)| *t == text || split_translation(t).0 == text) {
            plan.push((slot.clone(), name.clone()));
        }
    }
    plan
}

/// A layout row mapped by `plan`: each scene slot takes the row's text of its layout slot.
pub fn map_row(library: &[SceneTemplate], format: Format, s: &OScene, shape: Shape, template_id: &str, plan: &[(String, String)]) -> Mapping {
    let mut m = map_scene(library, format, s, shape, template_id);
    let Some(t) = library.iter().find(|t| t.meta.id == template_id && t.supports(format)) else { return m };
    if plan.is_empty() {
        return m;
    }
    let mut raw = Map::new();
    for (slot, name) in plan {
        if let Some(text) = s.slots.get(name) {
            raw.insert(slot.clone(), Value::String(text.clone()));
        }
    }
    // Slots the plan does not cover keep what the placement gave this row.
    for (k, v) in &m.values {
        if !plan.iter().any(|(slot, _)| slot == k) {
            raw.insert(k.clone(), v.clone());
        }
    }
    let used: Vec<&String> = plan.iter().filter_map(|(_, name)| s.slots.get(name)).collect();
    // A slot of the plan this row has no text for stays empty (not the placement's guess).
    for (slot, name) in plan {
        if !s.slots.contains_key(name) {
            raw.remove(slot);
        }
    }
    let (values, shortened) = fit_values(t, &raw);
    m.values = values;
    m.shortened = shortened;
    no_examples(t, &mut m);
    m.left_out = s.slots.values().filter(|v| !used.contains(v) && !m.values.values().any(|x| x.as_str() == Some(v.as_str()))).cloned().collect();
    m
}

/// The rule mapping of the whole outline: layouts first (one shape and one slot plan each), then
/// every scene.
pub fn map_by_rules(o: &Outline, library: &[SceneTemplate], format: Format) -> Vec<Mapping> {
    let last = o.scenes.last().map(|s| s.n);
    let mut plans: std::collections::BTreeMap<String, (Shape, Vec<(String, String)>)> = std::collections::BTreeMap::new();
    for l in &o.layouts {
        let shape = layout_shape(o, &l.id);
        let plan = library
            .iter()
            .find(|t| t.meta.id == shape.template(format) && t.supports(format))
            .map(|t| layout_plan(o, &l.id, t))
            .unwrap_or_default();
        plans.insert(l.id.clone(), (shape, plan));
    }
    o.scenes
        .iter()
        .map(|s| match s.layout.as_ref().and_then(|l| plans.get(l)).filter(|_| s.steps.len() < 2) {
            Some((shape, plan)) => map_row(library, format, s, *shape, shape.template(format), plan),
            None => {
                let shape = shape_of(s, Some(s.n) == last);
                map_scene(library, format, s, shape, shape.template(format))
            }
        })
        .collect()
}
