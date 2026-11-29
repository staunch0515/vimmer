//! How a recipe fills its template from a [`Source`]: each slot by a field's expression
//! (`fill.direct`), a picture rule (`fill.pictures`), or Claude (`fill.claude`), in that order.
//! No Claude here: [`assign`] tells who fills what and gives Claude's part as a template and its
//! material; [`assemble`] makes the row once Claude has written.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Map, Value};

use crate::product_video;
use crate::recipe::{expand_slots, words, GroupRule, Recipe};
use crate::recipe_read::Source;
use crate::template::{Slot, SlotKind, Template as Tpl};
use crate::template_ai::MAX_MATERIAL_CHARS;

// ---- Expressions: "{{rent|money}}円", "{{equipment[*]}}" ----

#[derive(Debug, Clone, PartialEq)]
enum Index {
    None,
    At(usize),
    Star,
}

#[derive(Debug, Clone, PartialEq)]
enum Part {
    Text(String),
    Ref { field: String, index: Index, filters: Vec<(String, Option<String>)> },
}

/// A text with `{{field}}` references.
#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    parts: Vec<Part>,
}

const FILTERS: [&str; 9] = ["money", "number", "date", "upper", "lower", "default", "max", "count", "join"];

impl Expr {
    pub fn parse(s: &str) -> Result<Self, String> {
        let mut parts = Vec::new();
        let mut rest = s;
        while let Some(i) = rest.find("{{") {
            if i > 0 {
                parts.push(Part::Text(rest[..i].to_string()));
            }
            let after = &rest[i + 2..];
            let j = after.find("}}").ok_or_else(|| format!("`{s}`: a `{{{{` without `}}}}`"))?;
            let inner = after[..j].trim();
            let mut pieces = inner.split('|');
            let head = pieces.next().unwrap_or("").trim();
            let (field, index) = match head.split_once('[') {
                Some((f, idx)) => {
                    let idx = idx.trim_end_matches(']').trim();
                    let index = if idx == "*" { Index::Star } else { Index::At(idx.parse().map_err(|_| format!("`{head}`: the index must be a number or *"))?) };
                    (f.trim().to_string(), index)
                }
                None => (head.to_string(), Index::None),
            };
            if field.is_empty() || !field.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                return Err(format!("`{{{{{inner}}}}}`: `{field}` is not a field name"));
            }
            let mut filters = Vec::new();
            for f in pieces {
                let (name, arg) = match f.split_once(':') {
                    Some((n, a)) => (n.trim().to_string(), Some(a.to_string())),
                    None => (f.trim().to_string(), None),
                };
                if !FILTERS.contains(&name.as_str()) {
                    return Err(format!("`|{name}`: one of {}", FILTERS.join(", ")));
                }
                filters.push((name, arg));
            }
            parts.push(Part::Ref { field, index, filters });
            rest = &after[j + 2..];
        }
        if !rest.is_empty() {
            parts.push(Part::Text(rest.to_string()));
        }
        Ok(Self { parts })
    }

    pub fn fields(&self) -> Vec<String> {
        self.parts.iter().filter_map(|p| if let Part::Ref { field, .. } = p { Some(field.clone()) } else { None }).collect()
    }

    pub fn has_star(&self) -> bool {
        self.parts.iter().any(|p| matches!(p, Part::Ref { index: Index::Star, .. }))
    }

    /// The value; `None` when a field it needs has none (and no `|default`). `star`: the item
    /// for `[*]`. A lone reference to a number stays a number.
    pub fn eval(&self, fields: &Map<String, Value>, star: Option<usize>) -> Option<Value> {
        let mut out = String::new();
        let lone = self.parts.len() == 1;
        for p in &self.parts {
            match p {
                Part::Text(t) => out.push_str(t),
                Part::Ref { field, index, filters } => {
                    let mut v = fields.get(field).cloned();
                    v = match (index, v) {
                        (Index::None, v) => v,
                        (Index::At(i), Some(Value::Array(a))) => a.get(*i).cloned(),
                        (Index::Star, Some(Value::Array(a))) => star.and_then(|k| a.get(k).cloned()),
                        (Index::At(0), Some(v)) => Some(v),
                        (Index::Star, Some(v)) if star == Some(0) => Some(v),
                        _ => None,
                    };
                    let v = apply(v, filters)?;
                    if lone && v.is_number() {
                        return Some(v);
                    }
                    out.push_str(&text(&v));
                }
            }
        }
        Some(Value::String(out))
    }
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => {
            let f = n.as_f64().unwrap_or(0.0);
            if f.fract() == 0.0 && f.abs() < 1e15 {
                format!("{}", f as i64)
            } else {
                n.to_string()
            }
        }
        Value::Array(a) => {
            let items: Vec<String> = a.iter().map(text).collect();
            let sep = if items.iter().all(|i| i.is_ascii()) { ", " } else { "、" };
            items.join(sep)
        }
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

fn number_of(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => crate::recipe_read::first_number(s, false),
        _ => None,
    }
}

/// "1234567.5" → "1,234,567.5".
pub fn thousands(n: f64, decimals: Option<usize>) -> String {
    let s = match decimals {
        Some(d) => format!("{n:.d$}"),
        None if n.fract() == 0.0 => format!("{}", n as i64),
        None => format!("{n}"),
    };
    let (int, frac) = s.split_once('.').map_or((s.as_str(), None), |(i, f)| (i, Some(f)));
    let (sign, digits) = int.strip_prefix('-').map_or(("", int), |d| ("-", d));
    let mut grouped = String::new();
    for (k, c) in digits.chars().enumerate() {
        if k > 0 && (digits.len() - k) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    format!("{sign}{grouped}{}", frac.map(|f| format!(".{f}")).unwrap_or_default())
}

/// Cut to at most `max` characters, at a space or a punctuation mark when there is one.
pub fn cut(s: &str, max: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max {
        return s.to_string();
    }
    let head: String = chars[..max].iter().collect();
    let at = head.char_indices().filter(|(_, c)| c.is_whitespace() || "、，,。.・/／".contains(*c)).map(|(i, _)| i).next_back();
    match at {
        Some(i) if i > head.len() / 2 => head[..i].trim_end_matches(|c: char| c.is_whitespace() || "、，,".contains(c)).to_string(),
        _ => head,
    }
}

fn apply(v: Option<Value>, filters: &[(String, Option<String>)]) -> Option<Value> {
    let mut v = v.filter(|v| !matches!(v, Value::Null) && v.as_str() != Some(""));
    for (name, arg) in filters {
        v = match (name.as_str(), v) {
            ("default", None) => Some(Value::String(arg.clone().unwrap_or_default())),
            ("count", None) => Some(json!(0)),
            ("count", Some(Value::Array(a))) => Some(json!(a.len())),
            ("count", Some(_)) => Some(json!(1)),
            (_, None) => None,
            ("money", Some(x)) => Some(Value::String(number_of(&x).map(|n| thousands(n, None)).unwrap_or_else(|| text(&x)))),
            ("number", Some(x)) => {
                let d = arg.as_deref().and_then(|a| a.trim().parse::<usize>().ok());
                Some(match number_of(&x) {
                    Some(n) => Value::String(match d {
                        Some(d) => format!("{n:.d$}"),
                        None => text(&json!(n)),
                    }),
                    None => x,
                })
            }
            ("date", Some(x)) => {
                let t = text(&x);
                let fmt = arg.clone().unwrap_or_else(|| "YYYY-MM-DD".into());
                Some(Value::String(match crate::recipe_read::date(&t) {
                    Some(d) => {
                        let mut it = d.split('-');
                        let (y, m, day) = (it.next().unwrap_or(""), it.next().unwrap_or(""), it.next().unwrap_or(""));
                        let mi: u32 = m.parse().unwrap_or(0);
                        let di: u32 = day.parse().unwrap_or(0);
                        fmt.replace("YYYY", y).replace("MM", m).replace("DD", day).replace('M', &mi.to_string()).replace('D', &di.to_string())
                    }
                    None => t,
                }))
            }
            ("upper", Some(x)) => Some(Value::String(text(&x).to_uppercase())),
            ("lower", Some(x)) => Some(Value::String(text(&x).to_lowercase())),
            ("max", Some(x)) => Some(Value::String(cut(&text(&x), arg.as_deref().and_then(|a| a.trim().parse().ok()).unwrap_or(usize::MAX)))),
            ("join", Some(Value::Array(a))) => Some(Value::String(a.iter().map(text).collect::<Vec<_>>().join(arg.as_deref().unwrap_or("、")))),
            (_, x) => x,
        };
    }
    v
}

// ---- Who fills what ----

/// Who fills a slot.
#[derive(Debug, Clone, PartialEq)]
pub enum By {
    Direct(Value),
    /// A picture of the source (its id).
    Picture(String),
    Claude,
    /// Nothing: an optional slot left empty, or a group item left out.
    Nothing,
    /// The template's sample (a required slot nothing fills).
    Sample,
}

/// The plan for one source: each slot's filler, and Claude's part.
#[derive(Debug, Clone)]
pub struct Assignment {
    pub by: BTreeMap<String, By>,
    /// Groups whose items beyond this count are left out.
    pub group_counts: BTreeMap<String, usize>,
    /// What Claude fills: the template as it sees it (picture slots take ids; the fields it is to
    /// find as `field_<id>` slots). `None`: no Claude.
    pub claude: Option<Tpl>,
    /// Claude's description and material.
    pub description: String,
    pub material: String,
    /// The direct values, as lines for Claude ("Already in the video").
    pub written: String,
    /// Slots of Claude's part that take a picture id.
    pub picture_slots: BTreeSet<String>,
}

/// The fields Claude is to find appear in its template as these slots.
pub const FIELD_SLOT: &str = "field_";

/// The picture of each picture rule (slot → picture id), in the recipe's order: the rules for
/// one slot first, then `*` rules, then `rest`.
fn pictures(r: &Recipe, t: &Tpl, s: &Source) -> BTreeMap<String, Option<String>> {
    let mut out: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut used: BTreeSet<String> = BTreeSet::new();
    let low = |x: &str| x.to_lowercase();
    let mut rules: Vec<(&String, &crate::recipe::PictureRule)> = r.fill.pictures.iter().collect();
    rules.sort_by_key(|(k, rule)| (rule.rest, k.contains('*')));
    for (key, rule) in rules {
        let slots = expand_slots(t, key);
        let limit = rule.max.unwrap_or(usize::MAX);
        let mut n = 0;
        for slot in slots {
            if out.contains_key(&slot) {
                continue;
            }
            if n >= limit {
                out.insert(slot, None);
                continue;
            }
            let found = if let Some(field) = &rule.field {
                s.fields.get(field).and_then(Value::as_str).and_then(|path| s.pictures.iter().find(|p| p.file.as_deref() == Some(path))).map(|p| p.id.clone())
            } else if rule.rest {
                s.pictures.iter().find(|p| !used.contains(&p.id)).map(|p| p.id.clone())
            } else {
                let alts = words(&rule.alt);
                let urls = words(&rule.url);
                s.pictures
                    .iter()
                    .filter(|p| !used.contains(&p.id))
                    .find(|p| alts.iter().any(|w| low(&p.alt).contains(&low(w))) || urls.iter().any(|w| low(&p.url).contains(&low(w))) || (alts.iter().any(|w| low(p.file.as_deref().unwrap_or("")).contains(&low(w)))))
                    .map(|p| p.id.clone())
                    .or_else(|| match rule.otherwise.as_deref() {
                        Some("first") => s.pictures.iter().find(|p| !used.contains(&p.id)).map(|p| p.id.clone()),
                        _ => None,
                    })
            };
            match found {
                Some(id) => {
                    used.insert(id.clone());
                    out.insert(slot, Some(id));
                    n += 1;
                }
                // Not found: left to Claude when it is asked (else: claude, or no else and Claude
                // fills the rest), else empty.
                None if rule.otherwise.as_deref() == Some("none") || rule.rest || rule.field.is_some() => {
                    out.insert(slot, None);
                }
                None => {}
            }
        }
    }
    out
}

fn claude_wanted(r: &Recipe, t: &Tpl) -> (bool, BTreeSet<String>) {
    match r.fill.claude.as_ref().map(|c| &c.slots) {
        None => (false, BTreeSet::new()),
        Some(Value::String(_)) => (true, BTreeSet::new()),
        Some(Value::Array(list)) => (false, list.iter().filter_map(Value::as_str).flat_map(|k| expand_slots(t, k)).collect()),
        Some(_) => (false, BTreeSet::new()),
    }
}

/// Who fills each slot of `t` for source `s`, and Claude's part.
pub fn assign(r: &Recipe, t: &Tpl, s: &Source) -> Assignment {
    let mut by: BTreeMap<String, By> = BTreeMap::new();
    let (rest, listed) = claude_wanted(r, t);
    // 1. Direct.
    for (key, expr) in &r.fill.direct {
        let slots = expand_slots(t, key);
        for (k, slot) in slots.iter().enumerate() {
            let v = match expr {
                Value::String(text) => Expr::parse(text).ok().and_then(|e| e.eval(&s.fields, if key.contains('*') { Some(k) } else { None })),
                other => Some(other.clone()),
            };
            match v {
                Some(v) if v.as_str() != Some("") => {
                    by.insert(slot.clone(), By::Direct(v));
                }
                // A field with no value: Claude finds it when it writes that slot (or the rest),
                // else the slot is empty.
                _ if rest || listed.contains(slot) => {}
                _ => {
                    by.insert(slot.clone(), By::Nothing);
                }
            }
        }
    }
    // 2. Pictures by rule.
    for (slot, pic) in pictures(r, t, s) {
        if by.contains_key(&slot) {
            continue;
        }
        by.insert(slot, pic.map_or(By::Nothing, By::Picture));
    }
    // Groups: counts and conditions.
    let mut group_counts = BTreeMap::new();
    for g in &t.meta.groups {
        let n = match r.fill.groups.get(&g.id) {
            Some(GroupRule::Count { count, when }) => {
                let present = when.as_ref().is_none_or(|w| s.fields.contains_key(w) || matches!(by.get(w), Some(By::Direct(_) | By::Picture(_))));
                let n = match count {
                    Some(Value::Number(n)) => n.as_u64().map(|n| n as usize),
                    Some(Value::String(e)) => Expr::parse(e).ok().and_then(|e| e.eval(&s.fields, None)).and_then(|v| number_of(&v)).map(|n| n.max(0.0) as usize),
                    _ => None,
                };
                match (present, n) {
                    (false, _) => Some(0),
                    (true, n) => n,
                }
            }
            _ => None,
        };
        if let Some(n) = n {
            group_counts.insert(g.id.clone(), n);
            for item in g.items.iter().skip(n) {
                for slot in item {
                    by.insert(slot.clone(), By::Nothing);
                }
            }
        }
    }
    // A group item whose picture a rule left empty is left out whole (its words are not asked).
    for g in &t.meta.groups {
        for item in &g.items {
            let pic_empty = item.iter().any(|id| t.slot(id).is_some_and(|s| matches!(s.kind, SlotKind::Image | SlotKind::Video)) && by.get(id) == Some(&By::Nothing));
            if pic_empty {
                for id in item {
                    by.insert(id.clone(), By::Nothing);
                }
            }
        }
    }
    // 3. Claude.
    let asked = |slot: &Slot| -> bool {
        if by.contains_key(&slot.id) || !matches!(slot.kind, SlotKind::Text | SlotKind::Number | SlotKind::Image) {
            return false;
        }
        rest || listed.contains(&slot.id)
    };
    let claude_ids: BTreeSet<String> = t.meta.slots.iter().filter(|s| asked(s)).map(|s| s.id.clone()).collect();
    for id in &claude_ids {
        by.insert(id.clone(), By::Claude);
    }
    for slot in &t.meta.slots {
        if !by.contains_key(&slot.id) {
            let in_group = t.meta.groups.iter().any(|g| g.items.iter().flatten().any(|i| i == &slot.id));
            by.insert(slot.id.clone(), if slot.required && !in_group && slot.kind != SlotKind::Color { By::Sample } else { By::Nothing });
        }
    }
    let written = written_lines(t, &by);
    let (claude, picture_slots) = if claude_ids.is_empty() && s.ask_claude.is_empty() {
        (None, BTreeSet::new())
    } else {
        let mut seen = product_video::with_picture_slots(t);
        seen.meta.slots.retain(|x| claude_ids.contains(&x.id));
        seen.meta.groups.retain(|g| g.items.iter().flatten().all(|i| claude_ids.contains(i)));
        for (id, question) in &s.ask_claude {
            let label = r.read.fields.iter().find(|f| &f.id == id).map_or(id.as_str(), |f| f.label()).to_string();
            seen.meta.slots.push(Slot {
                id: format!("{FIELD_SLOT}{id}"),
                label,
                kind: SlotKind::Text,
                example: json!(""),
                hint: format!("A fact to find in the material: {question}. Write it exactly as the material says, or leave it empty."),
                max: Some(200.0),
                min: None,
                required: false,
                spoken: false,
                full_width: false,
            });
        }
        let pics: BTreeSet<String> = t.meta.slots.iter().filter(|x| x.kind == SlotKind::Image && claude_ids.contains(&x.id)).map(|x| x.id.clone()).collect();
        (Some(seen), pics)
    };
    let (description, material) = claude_words(r, s);
    Assignment { by, group_counts, claude, description, material, written, picture_slots }
}

fn written_lines(t: &Tpl, by: &BTreeMap<String, By>) -> String {
    let mut out = String::new();
    for slot in &t.meta.slots {
        if let Some(By::Direct(v)) = by.get(&slot.id) {
            out.push_str(&format!("{} ({}): {}\n", slot.id, slot.label, text(v).replace('\n', " ")));
        }
    }
    out
}

/// What Claude is told (the recipe's description and guidance) and given (the material).
fn claude_words(r: &Recipe, s: &Source) -> (String, String) {
    let Some(c) = &r.fill.claude else { return (String::new(), String::new()) };
    let mut description = r.description.trim().to_string();
    for extra in [&c.guidance, &c.picture_rules] {
        if !extra.trim().is_empty() {
            description.push('\n');
            description.push_str(extra.trim());
        }
    }
    if !s.ask_claude.is_empty() {
        description.push_str("\nSlots named field_… are facts to find in the material: write exactly what it says, or leave them empty.");
    }
    let mut material = String::new();
    if c.material.iter().any(|m| m == "fields") && !s.fields.is_empty() {
        material.push_str("Facts taken from the source (use them as they are):\n");
        for f in &r.read.fields {
            if let Some(v) = s.fields.get(&f.id) {
                if f.kind == crate::recipe::FieldType::File {
                    continue;
                }
                material.push_str(&format!("- {}: {}\n", f.label(), text(v).replace('\n', " ")));
            }
        }
        material.push('\n');
    }
    if c.material.iter().any(|m| m == "pictures") && !s.pictures.is_empty() {
        material.push_str("The pictures, by id (choose a picture slot's picture by its id):\n");
        for p in &s.pictures {
            let shape = match (p.width, p.height) {
                (0, _) | (_, 0) => String::new(),
                (w, h) if w * 10 > h * 13 => format!(", {w}x{h} landscape"),
                (w, h) if h * 10 > w * 13 => format!(", {w}x{h} portrait"),
                (w, h) => format!(", {w}x{h} square"),
            };
            let alt = if p.alt.trim().is_empty() { String::new() } else { format!(", \"{}\"", p.alt.trim()) };
            material.push_str(&format!("- {}{}{} ({})\n", p.id, shape, alt, p.from));
        }
        material.push('\n');
    }
    if c.material.iter().any(|m| m == "page_text") {
        let page = if s.text_marked.trim().is_empty() { &s.text } else { &s.text_marked };
        if !page.trim().is_empty() {
            let head = "The page's text ([P07] marks where picture P07 stands):\n";
            let room = MAX_MATERIAL_CHARS.saturating_sub(material.chars().count() + head.chars().count() + 1);
            material.push_str(head);
            material.extend(page.chars().take(room));
            material.push('\n');
        }
    }
    let material: String = material.chars().take(MAX_MATERIAL_CHARS).collect();
    (description, material)
}

// ---- The row ----

/// What the source and Claude made: one row for the template (every slot a column), and what
/// to check.
#[derive(Debug, Clone, PartialEq)]
pub struct Made {
    pub values: Map<String, Value>,
    pub problems: Vec<String>,
    /// Fields Claude found (`field_<id>`), as fields.
    pub found: Map<String, Value>,
}

/// The row: direct values, pictures (ids become files), Claude's values (`written`, from the
/// template it was given). An item of a group whose picture is missing is left out whole.
pub fn assemble(r: &Recipe, t: &Tpl, s: &Source, a: &Assignment, written: &Map<String, Value>, name: &str) -> Made {
    let mut problems = Vec::new();
    // Fields Claude found, then the direct values that use them.
    let mut found = Map::new();
    for (id, _) in &s.ask_claude {
        if let Some(v) = written.get(&format!("{FIELD_SLOT}{id}")).filter(|v| !v.as_str().is_some_and(|t| t.trim().is_empty())) {
            found.insert(id.clone(), v.clone());
        }
    }
    let mut by = a.by.clone();
    if !found.is_empty() {
        let mut fields = s.fields.clone();
        fields.extend(found.clone());
        for (key, expr) in &r.fill.direct {
            let Value::String(text) = expr else { continue };
            let Ok(e) = Expr::parse(text) else { continue };
            if !e.fields().iter().any(|f| found.contains_key(f)) {
                continue;
            }
            for (k, slot) in expand_slots(t, key).iter().enumerate() {
                if let Some(v) = e.eval(&fields, if key.contains('*') { Some(k) } else { None }).filter(|v| v.as_str() != Some("")) {
                    by.insert(slot.clone(), By::Direct(v));
                }
            }
        }
    }
    let file_of = |id: &str| -> Option<String> {
        let p = s.pictures.iter().find(|p| p.id == id.trim())?;
        Some(match &p.file {
            Some(f) if std::path::Path::new(f).is_absolute() => f.clone(),
            Some(f) => s.dir.join(f).display().to_string(),
            // A sample without files: the id stands for the picture.
            None => p.id.clone(),
        })
    };
    let mut values = Map::new();
    values.insert("_name".into(), json!(name));
    for slot in &t.meta.slots {
        let v = match by.get(&slot.id) {
            Some(By::Direct(v)) => Some(v.clone()),
            Some(By::Picture(id)) => file_of(id).map(Value::String),
            Some(By::Claude) => match written.get(&slot.id) {
                Some(Value::String(id)) if slot.kind == SlotKind::Image => {
                    let f = file_of(id);
                    if f.is_none() && !id.trim().is_empty() {
                        problems.push(format!("{}: `{}` is not one of the pictures", slot.label, id.trim()));
                    }
                    f.map(Value::String)
                }
                Some(v) => Some(v.clone()),
                None => None,
            },
            Some(By::Sample) => {
                problems.push(format!("{}: nothing fills it; the template's sample is used", slot.label));
                continue;
            }
            _ => None,
        };
        let v = v.filter(|v| !v.as_str().is_some_and(|t| t.trim().is_empty()));
        match v {
            Some(v) => {
                values.insert(slot.id.clone(), v);
            }
            None if slot.kind == SlotKind::Color => {}
            None => {
                values.insert(slot.id.clone(), json!(""));
            }
        }
    }
    // A group item whose picture is missing is left out whole.
    for g in &t.meta.groups {
        for item in &g.items {
            let pic_missing = item.iter().any(|id| t.slot(id).is_some_and(|s| matches!(s.kind, SlotKind::Image | SlotKind::Video)) && values.get(id).and_then(Value::as_str).is_none_or(|v| v.is_empty()));
            let has_words = item.iter().any(|id| t.slot(id).is_some_and(|s| !matches!(s.kind, SlotKind::Image | SlotKind::Video)) && values.get(id).and_then(Value::as_str).is_some_and(|v| !v.is_empty()));
            if pic_missing && item.iter().any(|id| t.slot(id).is_some_and(|s| matches!(s.kind, SlotKind::Image | SlotKind::Video))) {
                if has_words {
                    problems.push(format!("{}: an item with words but no picture was left out", g.label));
                }
                for id in item {
                    values.insert(id.clone(), json!(""));
                }
            }
        }
    }
    // A required picture outside a group that nothing chose: the first picture.
    let in_group: BTreeSet<&str> = t.meta.groups.iter().flat_map(|g| g.items.iter().flatten().map(String::as_str)).collect();
    for slot in t.meta.slots.iter().filter(|s| s.kind == SlotKind::Image && s.required && !in_group.contains(s.id.as_str())) {
        if written.is_empty() && by.get(&slot.id) == Some(&By::Claude) {
            continue;
        }
        if values.get(&slot.id).and_then(Value::as_str).is_none_or(str::is_empty) {
            if let Some(first) = s.pictures.first().and_then(|p| file_of(&p.id)) {
                problems.push(format!("{}: no picture was chosen; the first one is used", slot.label));
                values.insert(slot.id.clone(), json!(first));
            } else {
                values.remove(&slot.id);
                problems.push(format!("{}: there is no picture; the template's sample is used", slot.label));
            }
        }
    }
    // A required slot outside a group left empty: the template's sample (a batch refuses an
    // empty required slot).
    for slot in t.meta.slots.iter().filter(|s| s.required && s.kind != SlotKind::Color && !in_group.contains(s.id.as_str())) {
        // (Not in a preview without Claude: its slots are empty there because it was not asked.)
        let preview = written.is_empty() && by.get(&slot.id) == Some(&By::Claude);
        if !preview && values.get(&slot.id).is_some_and(|v| v.as_str().is_some_and(|t| t.trim().is_empty())) && by.get(&slot.id) != Some(&By::Sample) {
            values.remove(&slot.id);
            problems.push(format!("{}: empty; the template's sample is used", slot.label));
        }
    }
    // Sample-filled slots: leave them out of the row so the template's example shows.
    for (id, b) in &by {
        if *b == By::Sample {
            values.remove(id);
        }
    }
    // Checks.
    let mut fields = s.fields.clone();
    fields.extend(found.clone());
    for c in &r.fill.checks {
        let slots: Vec<String> = if c.slot == "*" { t.meta.slots.iter().filter(|s| s.kind == SlotKind::Text).map(|s| s.id.clone()).collect() } else { vec![c.slot.clone()] };
        for slot in slots {
            let got = values.get(&slot).map(text).unwrap_or_default();
            let label = t.slot(&slot).map_or(slot.as_str(), |s| s.label.as_str()).to_string();
            if let Some(e) = c.equals.as_ref().and_then(|e| Expr::parse(e).ok()).and_then(|e| e.eval(&fields, None)) {
                let want = text(&e);
                let same = got == want || matches!((crate::recipe_read::first_number(&got, false), number_of(&e)), (Some(x), Some(y)) if (x - y).abs() < 1e-9);
                if !same {
                    problems.push(format!("check: {label} is `{got}`, expected `{want}`"));
                }
            }
            for m in &c.mentions {
                if let Some(want) = Expr::parse(m).ok().and_then(|e| e.eval(&fields, None)).map(|v| text(&v)) {
                    if !got.contains(&want) {
                        problems.push(format!("check: {label} does not mention `{want}`"));
                    }
                }
            }
            for bad in &c.not_contains {
                if got.contains(bad.as_str()) {
                    problems.push(format!("check: {label} contains `{bad}`"));
                }
            }
        }
    }
    for m in &s.missing {
        problems.push(format!("{m}: not found in the source"));
    }
    Made { values, problems, found }
}

/// The video's name: `video.name` with the fields, else the template's id and the row.
pub fn video_name(r: &Recipe, s: &Source) -> String {
    let named = r.video.name.as_ref().and_then(|n| Expr::parse(n).ok()).and_then(|e| e.eval(&s.fields, None)).map(|v| text(&v)).filter(|n| !n.trim().is_empty());
    let base = named.unwrap_or_else(|| match s.line {
        Some(line) => format!("{}-{line}", r.id),
        None => r.id.clone(),
    });
    crate::template_batch::file_name(base.trim())
}

#[cfg(test)]
#[path = "recipe_fill_tests.rs"]
mod tests;
