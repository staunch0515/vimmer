//! A recipe (`vimmer-recipe/1`): how one kind of source becomes a video. Where to read (a web
//! page, a table, JSON), which facts to take out by rule, which template to fill, which slots
//! the facts fill directly, which Claude writes or chooses, which languages. Written by an AI
//! from samples (docs/recipe-生成提示词.md), checked here, run by [`crate::recipe_run`].
//! The format: docs/recipe-格式说明.md.
//!
//! A recipe is data: nothing in it runs as a program.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::template::{self, SlotKind, Template};

pub const SCHEMA: &str = "vimmer-recipe/1";
pub const RECIPE_FILE: &str = "recipe.json";

/// One value or several (`"from": {…}` or `"from": [{…}, {…}]`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum OneOrMany<T> {
    One(T),
    Many(Vec<T>),
}

impl<T> OneOrMany<T> {
    pub fn items(&self) -> Vec<&T> {
        match self {
            Self::One(t) => vec![t],
            Self::Many(v) => v.iter().collect(),
        }
    }
}

impl<T> Default for OneOrMany<T> {
    fn default() -> Self {
        Self::Many(Vec::new())
    }
}

/// A word or several.
pub type Words = OneOrMany<String>;

pub fn words(w: &Option<Words>) -> Vec<String> {
    w.as_ref().map(|w| w.items().into_iter().cloned().collect()).unwrap_or_default()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    pub schema: String,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// The words on the app's entry.
    #[serde(default)]
    pub button: String,
    pub input: Input,
    #[serde(default)]
    pub read: Read,
    pub template: TemplateRef,
    #[serde(default)]
    pub fill: Fill,
    #[serde(default)]
    pub languages: Languages,
    #[serde(default)]
    pub video: VideoNaming,
    #[serde(default)]
    pub samples: Vec<Sample>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InputKind {
    Url,
    Table,
    Json,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Per {
    #[default]
    Row,
    File,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub kind: InputKind,
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub placeholder: String,
    /// Url: only these addresses (`*`: anything). Empty: any http(s) address.
    #[serde(default)]
    pub url_patterns: Vec<String>,
    /// Url: a list page gives many videos.
    #[serde(default)]
    pub list: Option<ListInput>,
    /// Table: `csv`, `xlsx`.
    #[serde(default)]
    pub formats: Vec<String>,
    #[serde(default)]
    pub sheet: Option<String>,
    /// Table: the row with the column names (1 = the first).
    #[serde(default)]
    pub header_row: Option<usize>,
    #[serde(default)]
    pub one_video_per: Per,
    /// Table: the app lists the rows to choose from first.
    #[serde(default)]
    pub pick_rows: bool,
    /// Table: `table` (paths relative to the table's folder, the default).
    #[serde(default)]
    pub files_relative_to: Option<String>,
    /// Json: where the items are (`$.students[*]`); absent: the whole file is one item, or each
    /// element of a top-level array.
    #[serde(default)]
    pub items: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListInput {
    pub list_patterns: Vec<String>,
    pub item_links: LinkRule,
    #[serde(default)]
    pub max: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct LinkRule {
    #[serde(default)]
    pub css: Option<String>,
    #[serde(default)]
    pub pattern: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Read {
    #[serde(default)]
    pub fetch: Fetch,
    #[serde(default)]
    pub fields: Vec<Field>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fetch {
    /// `auto`, `browser`, `curl`.
    #[serde(default = "auto")]
    pub via: String,
    /// Read the page as Chrome shows it (after its scripts ran), waiting for this element.
    #[serde(default)]
    pub wait_css: Option<String>,
    #[serde(default)]
    pub pictures: PictureFilter,
    #[serde(default)]
    pub clips: usize,
}

fn auto() -> String {
    "auto".into()
}

impl Default for Fetch {
    fn default() -> Self {
        Self { via: auto(), wait_css: None, pictures: PictureFilter::default(), clips: 0 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PictureFilter {
    #[serde(default = "min_side")]
    pub min_side: u32,
    #[serde(default = "max_pictures")]
    pub max: usize,
    #[serde(default)]
    pub skip_alt: Vec<String>,
    #[serde(default)]
    pub skip_url: Vec<String>,
    #[serde(default)]
    pub only_in_css: Option<String>,
}

fn min_side() -> u32 {
    500
}
fn max_pictures() -> usize {
    60
}

impl Default for PictureFilter {
    fn default() -> Self {
        Self { min_side: min_side(), max: max_pictures(), skip_alt: Vec::new(), skip_url: Vec::new(), only_in_css: None }
    }
}

/// A fact taken out of the source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub from: OneOrMany<Rule>,
    #[serde(default, rename = "type")]
    pub kind: FieldType,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub clean: Vec<String>,
    #[serde(default)]
    pub split: Option<String>,
}

impl Field {
    pub fn label(&self) -> &str {
        if self.label.is_empty() {
            &self.id
        } else {
            &self.label
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum FieldType {
    #[default]
    Text,
    Number,
    Money,
    Area,
    Date,
    List,
    File,
    Url,
}

/// Where a field's value comes from: exactly one of the source keys.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// A label → value table on the page: the value whose label contains one of these.
    #[serde(default)]
    pub table: Option<Words>,
    #[serde(default)]
    pub css: Option<String>,
    /// With `css`: the attribute instead of the text.
    #[serde(default)]
    pub attr: Option<String>,
    #[serde(default)]
    pub css_all: Option<String>,
    #[serde(default)]
    pub jsonld: Option<String>,
    #[serde(default)]
    pub meta: Option<String>,
    #[serde(default)]
    pub pattern: Option<String>,
    #[serde(default)]
    pub group: Option<usize>,
    #[serde(default)]
    pub all: bool,
    /// The shop's product data (Shopify, schema.org Product): `name`, `vendor`, `price`, …
    #[serde(default)]
    pub product: Option<String>,
    #[serde(default)]
    pub column: Option<Words>,
    #[serde(default)]
    pub json: Option<String>,
    #[serde(default)]
    pub value: Option<Value>,
    /// Claude finds it in the material (in the same call as the writing).
    #[serde(default)]
    pub claude: Option<String>,
}

impl Rule {
    /// The source keys this rule sets.
    pub fn sources(&self) -> Vec<&'static str> {
        let mut s = Vec::new();
        if self.table.is_some() {
            s.push("table");
        }
        if self.css.is_some() {
            s.push("css");
        }
        if self.css_all.is_some() {
            s.push("css_all");
        }
        if self.jsonld.is_some() {
            s.push("jsonld");
        }
        if self.meta.is_some() {
            s.push("meta");
        }
        if self.pattern.is_some() {
            s.push("pattern");
        }
        if self.product.is_some() {
            s.push("product");
        }
        if self.column.is_some() {
            s.push("column");
        }
        if self.json.is_some() {
            s.push("json");
        }
        if self.value.is_some() {
            s.push("value");
        }
        if self.claude.is_some() {
            s.push("claude");
        }
        s
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct TemplateRef {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Fill {
    /// Slot (or `feature_*`) → expression.
    #[serde(default)]
    pub direct: BTreeMap<String, Value>,
    #[serde(default)]
    pub pictures: BTreeMap<String, PictureRule>,
    #[serde(default)]
    pub claude: Option<ClaudePart>,
    #[serde(default)]
    pub groups: BTreeMap<String, GroupRule>,
    #[serde(default)]
    pub checks: Vec<Check>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct PictureRule {
    #[serde(default)]
    pub alt: Option<Words>,
    #[serde(default)]
    pub url: Option<Words>,
    /// When nothing matches: `first` (the first picture not used yet), `claude`, or nothing.
    #[serde(default, rename = "else")]
    pub otherwise: Option<String>,
    /// The pictures not used by the other rules, in order.
    #[serde(default)]
    pub rest: bool,
    #[serde(default)]
    pub max: Option<usize>,
    /// A field of type file (a photo column).
    #[serde(default)]
    pub field: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct ClaudePart {
    /// `"rest"` or a list of slot ids.
    #[serde(default = "rest")]
    pub slots: Value,
    #[serde(default)]
    pub see_pictures: bool,
    /// `fields`, `page_text`, `pictures`.
    #[serde(default = "all_material")]
    pub material: Vec<String>,
    #[serde(default)]
    pub guidance: String,
    #[serde(default)]
    pub picture_rules: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub parts: Option<usize>,
}

fn rest() -> Value {
    Value::String("rest".into())
}
fn all_material() -> Vec<String> {
    vec!["fields".into(), "page_text".into(), "pictures".into()]
}

/// How many items a group gets: `"claude"`, or a count and a condition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum GroupRule {
    Word(String),
    Count {
        #[serde(default)]
        count: Option<Value>,
        #[serde(default, rename = "if")]
        when: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    pub slot: String,
    #[serde(default)]
    pub equals: Option<String>,
    #[serde(default)]
    pub mentions: Vec<String>,
    #[serde(default)]
    pub not_contains: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Languages {
    /// `zh`, `ja`, `en`, or `source` (the source's language).
    #[serde(default = "source")]
    pub standard: String,
    #[serde(default)]
    pub offer: Vec<String>,
    /// Slots a translation keeps as they are.
    #[serde(default)]
    pub keep: Vec<String>,
}

fn source() -> String {
    "source".into()
}

impl Default for Languages {
    fn default() -> Self {
        Self { standard: source(), offer: Vec::new(), keep: Vec::new() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct VideoNaming {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub orientation: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    /// A saved page (`.html`) or a data file, relative to the recipe's folder.
    pub input: String,
    /// A page's own address (links and pictures are relative to it).
    #[serde(default)]
    pub url: Option<String>,
    /// A table: which row (1 = the first after the header).
    #[serde(default)]
    pub row: Option<usize>,
    #[serde(default)]
    pub expect: Expect,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Expect {
    #[serde(default)]
    pub fields: Map<String, Value>,
    #[serde(default)]
    pub slots: Map<String, Value>,
    /// Picture slot → a part of the chosen picture's address.
    #[serde(default)]
    pub pictures: Map<String, Value>,
}

/// A recipe read from its folder.
#[derive(Debug, Clone)]
pub struct Loaded {
    pub dir: PathBuf,
    pub recipe: Recipe,
}

/// Reads `<dir>/recipe.json` (only its form; [`check`] checks the rest).
pub fn load(dir: &Path) -> Result<Loaded, String> {
    let file = dir.join(RECIPE_FILE);
    let text = std::fs::read_to_string(&file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    let recipe: Recipe = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(Loaded { dir: dir.to_path_buf(), recipe })
}

impl Loaded {
    /// The template: the recipe's own (`template.path`) or one of `templates`.
    pub fn template(&self, templates: &Path) -> Result<Template, String> {
        let t = &self.recipe.template;
        let dir = match (&t.path, &t.id) {
            (Some(p), _) => {
                if Path::new(p).is_absolute() || p.split(['/', '\\']).any(|c| c == "..") {
                    return Err(format!("template.path `{p}` must be a folder inside the recipe"));
                }
                self.dir.join(p)
            }
            (None, Some(id)) => templates.join(id),
            (None, None) => return Err("template: give `id` (a Vimmer template) or `path` (the recipe's own)".into()),
        };
        template::load(&dir).map_err(|e| format!("template: {e}"))
    }
}

/// `*` in a slot key: the template's slots `prefix1`, `prefix2`, … (in number order).
pub fn expand_slots(t: &Template, key: &str) -> Vec<String> {
    let Some((before, after)) = key.split_once('*') else {
        return if t.slot(key).is_some() { vec![key.to_string()] } else { Vec::new() };
    };
    let mut out = Vec::new();
    for n in 1..=99 {
        let id = format!("{before}{n}{after}");
        if t.slot(&id).is_some() {
            out.push(id);
        } else if n > 1 {
            break;
        }
    }
    out
}

fn id_ok(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Everything wrong with the recipe that can be told without reading a source: its form, its
/// template, the fields and slots its rules name. Empty: none.
pub fn check(l: &Loaded, templates: &Path) -> Vec<String> {
    let r = &l.recipe;
    let mut bad = Vec::new();
    if r.schema != SCHEMA {
        bad.push(format!("schema is `{}`; expected `{SCHEMA}`", r.schema));
    }
    if !id_ok(&r.id) {
        bad.push(format!("id `{}`: letters, digits, - and _ only", r.id));
    }
    if r.name.trim().is_empty() {
        bad.push("name is empty".into());
    }
    // Input.
    match r.input.kind {
        InputKind::Url => {
            for p in r.input.url_patterns.iter().chain(r.input.list.iter().flat_map(|l| l.list_patterns.iter())) {
                if !p.starts_with("http://") && !p.starts_with("https://") {
                    bad.push(format!("input: pattern `{p}` is not a web address"));
                }
            }
            if let Some(list) = &r.input.list {
                if list.item_links.css.is_none() && list.item_links.pattern.is_none() {
                    bad.push("input.list.item_links: give `css` or `pattern`".into());
                }
                if let Some(css) = &list.item_links.css {
                    if scraper::Selector::parse(css).is_err() {
                        bad.push(format!("input.list.item_links.css `{css}` is not a CSS selector"));
                    }
                }
                if let Some(p) = &list.item_links.pattern {
                    if regex::Regex::new(&crate::recipe_read::wildcard(p)).is_err() {
                        bad.push(format!("input.list.item_links.pattern `{p}` is not a pattern"));
                    }
                }
            }
        }
        InputKind::Table => {
            for f in &r.input.formats {
                if !matches!(f.as_str(), "csv" | "xlsx" | "xls" | "ods") {
                    bad.push(format!("input.formats: `{f}` is not csv, xlsx, xls or ods"));
                }
            }
        }
        InputKind::Json => {}
    }
    if !matches!(r.read.fetch.via.as_str(), "auto" | "browser" | "curl") {
        bad.push(format!("read.fetch.via `{}`: auto, browser or curl", r.read.fetch.via));
    }
    for css in r.read.fetch.wait_css.iter().chain(r.read.fetch.pictures.only_in_css.iter()) {
        if scraper::Selector::parse(css).is_err() {
            bad.push(format!("read.fetch: `{css}` is not a CSS selector"));
        }
    }
    // Fields.
    let mut ids = std::collections::BTreeSet::new();
    for f in &r.read.fields {
        if !id_ok(&f.id) {
            bad.push(format!("field `{}`: letters, digits, - and _ only", f.id));
        }
        if !ids.insert(f.id.clone()) {
            bad.push(format!("field `{}` is given twice", f.id));
        }
        let rules = f.from.items();
        if rules.is_empty() {
            bad.push(format!("field `{}`: no `from`", f.id));
        }
        for rule in rules {
            let s = rule.sources();
            if s.len() != 1 {
                bad.push(format!("field `{}`: each rule takes exactly one of table, css, css_all, jsonld, meta, pattern, product, column, json, value, claude (this one has {})", f.id, if s.is_empty() { "none".to_string() } else { s.join(", ") }));
                continue;
            }
            let web = matches!(s[0], "table" | "css" | "css_all" | "jsonld" | "meta" | "pattern" | "product");
            if web && r.input.kind != InputKind::Url {
                bad.push(format!("field `{}`: `{}` reads a web page, but the input is {:?}", f.id, s[0], r.input.kind).to_lowercase());
            }
            if s[0] == "column" && r.input.kind != InputKind::Table {
                bad.push(format!("field `{}`: `column` reads a table, but the input is not one", f.id));
            }
            for css in rule.css.iter().chain(rule.css_all.iter()) {
                if scraper::Selector::parse(css).is_err() {
                    bad.push(format!("field `{}`: `{css}` is not a CSS selector", f.id));
                }
            }
            if let Some(p) = &rule.pattern {
                match regex::Regex::new(p) {
                    Err(e) => bad.push(format!("field `{}`: pattern `{p}`: {e}", f.id)),
                    Ok(re) if rule.group.is_some_and(|g| g >= re.captures_len()) => bad.push(format!("field `{}`: pattern `{p}` has no group {}", f.id, rule.group.unwrap_or(0))),
                    Ok(_) => {}
                }
            }
        }
        for c in &f.clean {
            if !matches!(c.as_str(), "trim" | "no_spaces" | "first_line" | "digits" | "halfwidth") {
                bad.push(format!("field `{}`: clean `{c}`: trim, no_spaces, first_line, digits or halfwidth", f.id));
            }
        }
    }
    // Template and fill.
    let t = match l.template(templates) {
        Ok(t) => t,
        Err(e) => {
            bad.push(e);
            return bad;
        }
    };
    let field_ids: Vec<&str> = r.read.fields.iter().map(|f| f.id.as_str()).collect();
    for (key, expr) in &r.fill.direct {
        let slots = expand_slots(&t, key);
        if slots.is_empty() {
            bad.push(format!("fill.direct: `{key}` is no slot of template `{}`", t.meta.id));
        }
        let text = match expr {
            Value::String(s) => s.clone(),
            Value::Number(_) | Value::Bool(_) => continue,
            _ => {
                bad.push(format!("fill.direct.{key}: give text (with {{{{field}}}}) or a number"));
                continue;
            }
        };
        match crate::recipe_fill::Expr::parse(&text) {
            Err(e) => bad.push(format!("fill.direct.{key}: {e}")),
            Ok(parsed) => {
                for name in parsed.fields() {
                    if !field_ids.contains(&name.as_str()) {
                        bad.push(format!("fill.direct.{key}: `{name}` is no field"));
                    }
                }
            }
        }
    }
    for (key, rule) in &r.fill.pictures {
        let slots = expand_slots(&t, key);
        if slots.is_empty() {
            bad.push(format!("fill.pictures: `{key}` is no slot of template `{}`", t.meta.id));
        }
        for s in &slots {
            if !matches!(t.slot(s).map(|s| s.kind), Some(SlotKind::Image | SlotKind::Video)) {
                bad.push(format!("fill.pictures: `{s}` is not a picture or clip slot"));
            }
        }
        if let Some(f) = &rule.field {
            match r.read.fields.iter().find(|x| &x.id == f) {
                None => bad.push(format!("fill.pictures.{key}: `{f}` is no field")),
                Some(x) if x.kind != FieldType::File && x.kind != FieldType::Url => bad.push(format!("fill.pictures.{key}: field `{f}` is not of type file")),
                _ => {}
            }
        }
        if let Some(o) = &rule.otherwise {
            if !matches!(o.as_str(), "first" | "claude" | "none") {
                bad.push(format!("fill.pictures.{key}: else `{o}`: first, claude or none"));
            }
        }
    }
    if let Some(c) = &r.fill.claude {
        match &c.slots {
            Value::String(s) if s == "rest" => {}
            Value::Array(list) => {
                for v in list {
                    match v.as_str() {
                        Some(id) if expand_slots(&t, id).is_empty() => bad.push(format!("fill.claude.slots: `{id}` is no slot")),
                        Some(_) => {}
                        None => bad.push("fill.claude.slots: give slot ids".into()),
                    }
                }
            }
            _ => bad.push("fill.claude.slots: \"rest\" or a list of slot ids".into()),
        }
        for m in &c.material {
            if !matches!(m.as_str(), "fields" | "page_text" | "pictures") {
                bad.push(format!("fill.claude.material: `{m}`: fields, page_text or pictures"));
            }
        }
        if let Some(m) = &c.model {
            if !crate::template_ai::MODELS.contains(&m.as_str()) {
                bad.push(format!("fill.claude.model `{m}`: one of {}", crate::template_ai::MODELS.join(", ")));
            }
        }
    }
    for (g, rule) in &r.fill.groups {
        if !t.meta.groups.iter().any(|x| &x.id == g) {
            bad.push(format!("fill.groups: `{g}` is no group of template `{}`", t.meta.id));
        }
        match rule {
            GroupRule::Word(w) if w != "claude" => bad.push(format!("fill.groups.{g}: \"claude\" or {{\"count\": …, \"if\": …}}")),
            GroupRule::Count { when: Some(w), .. } if !field_ids.contains(&w.as_str()) && t.slot(w).is_none() => bad.push(format!("fill.groups.{g}: if `{w}` is no field or slot")),
            _ => {}
        }
    }
    for c in &r.fill.checks {
        if c.slot != "*" && t.slot(&c.slot).is_none() {
            bad.push(format!("fill.checks: `{}` is no slot", c.slot));
        }
    }
    // Every required slot has a way to be filled.
    let claude_rest = matches!(r.fill.claude.as_ref().map(|c| &c.slots), Some(Value::String(s)) if s == "rest");
    if !claude_rest {
        let mut covered: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for k in r.fill.direct.keys().chain(r.fill.pictures.keys()) {
            covered.extend(expand_slots(&t, k));
        }
        if let Some(Value::Array(list)) = r.fill.claude.as_ref().map(|c| &c.slots) {
            for v in list.iter().filter_map(Value::as_str) {
                covered.extend(expand_slots(&t, v));
            }
        }
        let in_group: std::collections::BTreeSet<&str> = t.meta.groups.iter().flat_map(|g| g.items.iter().flatten().map(String::as_str)).collect();
        let open: Vec<&str> = t
            .meta
            .slots
            .iter()
            .filter(|s| s.required && !in_group.contains(s.id.as_str()) && !covered.contains(&s.id) && s.kind != SlotKind::Color)
            .map(|s| s.id.as_str())
            .collect();
        if !open.is_empty() {
            bad.push(format!("these required slots are filled by nothing (the template's sample would show): {}", open.join(", ")));
        }
    }
    // Languages.
    if !matches!(r.languages.standard.as_str(), "zh" | "ja" | "en" | "source") {
        bad.push(format!("languages.standard `{}`: zh, ja, en or source", r.languages.standard));
    }
    for code in &r.languages.offer {
        if !matches!(code.as_str(), "zh" | "ja" | "en") {
            bad.push(format!("languages.offer: `{code}`: zh, ja or en"));
        }
    }
    for k in &r.languages.keep {
        if expand_slots(&t, k).is_empty() {
            bad.push(format!("languages.keep: `{k}` is no slot"));
        }
    }
    if let Some(name) = &r.video.name {
        match crate::recipe_fill::Expr::parse(name) {
            Err(e) => bad.push(format!("video.name: {e}")),
            Ok(p) => {
                for f in p.fields() {
                    if !field_ids.contains(&f.as_str()) {
                        bad.push(format!("video.name: `{f}` is no field"));
                    }
                }
            }
        }
    }
    // Samples.
    if r.samples.is_empty() {
        bad.push("samples: give at least one".into());
    }
    for (k, s) in r.samples.iter().enumerate() {
        if Path::new(&s.input).is_absolute() || s.input.split(['/', '\\']).any(|c| c == "..") {
            bad.push(format!("samples[{}]: `{}` must be a file inside the recipe", k + 1, s.input));
        } else if !l.dir.join(&s.input).is_file() {
            bad.push(format!("samples[{}]: {} is missing", k + 1, s.input));
        }
        for f in s.expect.fields.keys() {
            if !field_ids.contains(&f.as_str()) {
                bad.push(format!("samples[{}].expect.fields: `{f}` is no field", k + 1));
            }
        }
        for slot in s.expect.slots.keys().chain(s.expect.pictures.keys()) {
            if t.slot(slot).is_none() {
                bad.push(format!("samples[{}].expect: `{slot}` is no slot", k + 1));
            }
        }
    }
    bad
}
