//! A product video written by a model from an imported product (`vimmer product video`).
//!
//! `vimmer product import` leaves a folder with `product.json` (the shop's data, the page's text
//! with a `[P07]` mark where each picture stands, the pictures by id) and the pictures. Here:
//! - [`material`]: what the model reads: the shop's data, the list of pictures by id (size, shape,
//!   where they come from) and the page's text with the marks. Ids only: no file name or path is
//!   sent.
//! - [`with_picture_slots`]: the template as the model sees it, each picture slot turned into a
//!   short text slot that takes a picture id. The model fills it like any template
//!   ([`crate::template_ai::fill_with_model`]), with the same checks.
//! - [`row`]: the model's values back as one row of a table for `vimmer template batch`: each
//!   picture id becomes its file, every slot has a column (so a part the model left out is left
//!   out of the video, not filled with the template's sample), and an item whose picture is
//!   missing is left out whole. The row is written to `rows.json`, where it can be edited and
//!   rendered again.

use serde_json::{json, Map, Value};

use crate::model::Language;
use crate::template::{SlotKind, Template};
use crate::template_ai::{PictureFile, MAX_MATERIAL_CHARS, MAX_PICTURES};
use crate::template_batch::file_name;

/// The pictures of an import, by id (`P01`…), with their files, in the import's order.
pub fn pictures(doc: &Value) -> Vec<(String, String)> {
    doc["pictures"]
        .as_array()
        .map(|a| {
            a.iter()
                .enumerate()
                .filter_map(|(k, p)| {
                    let id = p["id"].as_str().map_or_else(|| picture_id(k), str::to_string);
                    Some((id, p["file"].as_str()?.to_string()))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The longest side of the copies shown to the model: enough to tell a product photo from a
/// texture or a text banner, about 140 tokens for a square one.
pub const THUMBNAIL_SIDE: u32 = 320;

/// The size of a picture's copy for the model: [`THUMBNAIL_SIDE`] on its longest side, never
/// larger than the picture.
pub fn thumbnail_size(width: u32, height: u32) -> (u32, u32) {
    let long = width.max(height).max(1);
    if long <= THUMBNAIL_SIDE {
        return (width, height);
    }
    let scale = |x: u32| ((u64::from(x) * u64::from(THUMBNAIL_SIDE) + u64::from(long) / 2) / u64::from(long)).max(1) as u32;
    (scale(width), scale(height))
}

/// The copies to show the model (the first [`MAX_PICTURES`] pictures), to be written into
/// `dir` as `<id>.jpg` at [`thumbnail_size`]; their sources are `pictures`.
pub fn thumbnail_plan(doc: &Value, dir: &std::path::Path) -> Vec<PictureFile> {
    doc["pictures"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .filter(|(_, p)| p["file"].is_string())
        .take(MAX_PICTURES)
        .map(|(k, p)| {
            let id = p["id"].as_str().map_or_else(|| picture_id(k), str::to_string);
            let (w, h) = thumbnail_size(p["width"].as_u64().unwrap_or(0) as u32, p["height"].as_u64().unwrap_or(0) as u32);
            PictureFile { file: dir.join(format!("{id}.jpg")), id, width: w, height: h }
        })
        .collect()
}

/// The id of the `k`-th picture (from 0): `P01`.
pub fn picture_id(k: usize) -> String {
    format!("P{:02}", k + 1)
}

/// The language a page is written in: Japanese when it has kana, Chinese when it has other
/// Chinese characters, else English.
pub fn language_of(text: &str) -> Language {
    let kana = text.chars().filter(|c| matches!(*c as u32, 0x3040..=0x30ff)).count();
    let han = text.chars().filter(|c| matches!(*c as u32, 0x4e00..=0x9fff)).count();
    if kana > 20 && kana * 10 > han {
        Language::Ja
    } else if han > 20 {
        Language::Zh
    } else {
        Language::En
    }
}

fn money(v: &Value, currency: Option<&str>) -> Option<String> {
    v.as_f64().map(|p| crate::product_import::price_text(p, currency))
}

/// What the model writes from (see the module docs), at most [`MAX_MATERIAL_CHARS`] characters:
/// the page's text is cut at the end when the whole is longer.
pub fn material(doc: &Value) -> String {
    let p = &doc["product"];
    let currency = p["currency"].as_str();
    let mut head = vec!["The shop's data:".to_string()];
    let mut line = |label: &str, v: &Value| {
        if let Some(s) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
            head.push(format!("- {label}: {s}"));
        }
    };
    line("name", &p["name"]);
    line("brand", &p["vendor"]);
    line("kind", &p["kind"]);
    line("product page", &p["url"]);
    if let Some(price) = money(&p["price"], currency) {
        let prices: Vec<f64> = p["variants"].as_array().into_iter().flatten().filter_map(|v| v["price"].as_f64()).collect();
        let most = prices.iter().cloned().fold(f64::MIN, f64::max);
        let range = if prices.len() > 1 && most > p["price"].as_f64().unwrap_or(most) {
            format!(" (from {price} to {})", crate::product_import::price_text(most, currency))
        } else {
            String::new()
        };
        head.push(format!("- price: {price}{range}"));
    }
    for o in p["options"].as_array().into_iter().flatten() {
        let name = o[0].as_str().unwrap_or("option");
        let values: Vec<&str> = o[1].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        if !values.is_empty() {
            head.push(format!("- {name}: {}", values.join(", ")));
        }
    }
    let variants: Vec<String> = p["variants"]
        .as_array()
        .into_iter()
        .flatten()
        .take(12)
        .map(|v| {
            let price = money(&v["price"], currency).unwrap_or_default();
            let sku = v["sku"].as_str().filter(|s| !s.is_empty()).map(|s| format!(", {s}")).unwrap_or_default();
            let sold = if v["available"] == json!(false) { ", sold out" } else { "" };
            format!("  - {} {price}{sku}{sold}", v["title"].as_str().unwrap_or(""))
        })
        .collect();
    if !variants.is_empty() {
        head.push("- variants:".into());
        head.extend(variants);
    }
    let description: String = p["description"].as_str().unwrap_or("").chars().take(2000).collect();
    if !description.trim().is_empty() {
        head.push(format!("- the shop's description:\n{}", description.trim()));
    }
    let page = &doc["page"];
    head.push(String::new());
    head.push(format!("The page: {}", page["title"].as_str().unwrap_or("")));
    if let Some(d) = page["description"].as_str().filter(|d| !d.trim().is_empty()) {
        head.push(format!("Its summary: {}", d.trim()));
    }
    head.push(String::new());
    head.push("The pictures (a picture slot takes one of these ids):".into());
    for (k, pic) in doc["pictures"].as_array().into_iter().flatten().enumerate() {
        let id = pic["id"].as_str().map_or_else(|| picture_id(k), str::to_string);
        let (w, h) = (pic["width"].as_u64().unwrap_or(0), pic["height"].as_u64().unwrap_or(0));
        let shape = if w * 100 > h * 115 {
            "wide"
        } else if h * 100 > w * 115 {
            "tall"
        } else {
            "square"
        };
        let from = match pic["from"].as_str() {
            Some("product") => "the shop's product photo",
            Some("og") => "the page's share picture",
            _ => "on the page",
        };
        let alt = pic["alt"].as_str().map(str::trim).filter(|a| a.len() > 3).map(|a| format!(", \"{a}\"")).unwrap_or_default();
        head.push(format!("{id} {w}x{h} {shape}, {from}{alt}"));
    }
    head.push(String::new());
    let marked = page["text_marked"].as_str().filter(|t| !t.trim().is_empty());
    head.push(if marked.is_some() { "The page's text, with [P07] where each picture stands:" } else { "The page's text:" }.into());
    let head = head.join("\n") + "\n";
    let text = marked.or(page["text"].as_str()).unwrap_or("");
    let room = MAX_MATERIAL_CHARS.saturating_sub(head.chars().count());
    head + &text.chars().take(room).collect::<String>()
}

/// What the video is, for the model (the material carries the facts).
pub fn description(doc: &Value) -> String {
    let name = doc["product"]["name"].as_str().filter(|n| !n.is_empty()).or(doc["page"]["title"].as_str()).unwrap_or("the product");
    format!(
        "A product video of {name}, made from its page and its shop's data (the material). Use the shop's data for the name, \
         price and options, and the page for everything else: its selling points with their footnotes, its reviews, its \
         specifications. Choose every picture from the material's list by its id."
    )
}

/// The template as the model fills it: each picture slot a text slot taking a picture id.
pub fn with_picture_slots(t: &Template) -> Template {
    let mut t = t.clone();
    for s in t.meta.slots.iter_mut().filter(|s| s.kind == SlotKind::Image) {
        let what = if s.hint.trim().is_empty() { s.label.clone() } else { s.hint.trim().trim_end_matches('.').to_string() };
        s.kind = SlotKind::Text;
        s.max = Some(4.0);
        s.min = None;
        s.spoken = false;
        s.hint = format!("A picture id from the material's list (P07): the picture for this place ({what}).");
        s.example = json!("P01");
    }
    t
}

/// Slots per call: one reply for the whole of Product showcase (185 slots, about 7,500 tokens)
/// lost its connection before it ended, while small fills went through. So the template is
/// written in parts of at most this many slots, each a call with the same material.
pub const SLOTS_PER_CALL: usize = 50;

/// `t` (as [`with_picture_slots`] made it) in parts of at most `max_slots` slots, in the
/// template's order, a group's slots always in one part (a group larger than `max_slots` is a
/// part of its own). Colours and clips, which a model does not fill, are left out.
pub fn parts(t: &Template, max_slots: usize) -> Vec<Template> {
    let fills = |id: &str| t.slot(id).is_some_and(|s| matches!(s.kind, SlotKind::Text | SlotKind::Number));
    // Units in order: a group (at its first slot) or a slot of no group.
    let mut units: Vec<Vec<String>> = Vec::new();
    let mut done = std::collections::BTreeSet::new();
    for s in t.meta.slots.iter().filter(|s| fills(&s.id)) {
        if done.contains(&s.id) {
            continue;
        }
        let unit: Vec<String> = match t.meta.groups.iter().find(|g| g.items.iter().flatten().any(|id| *id == s.id)) {
            Some(g) => g.items.iter().flatten().filter(|id| fills(id)).cloned().collect(),
            None => vec![s.id.clone()],
        };
        done.extend(unit.iter().cloned());
        units.push(unit);
    }
    let mut groups_of_ids: Vec<Vec<String>> = Vec::new();
    for unit in units {
        match groups_of_ids.last_mut() {
            Some(last) if last.len() + unit.len() <= max_slots => last.extend(unit),
            _ => groups_of_ids.push(unit),
        }
    }
    groups_of_ids
        .into_iter()
        .map(|ids| {
            let mut part = t.clone();
            part.meta.slots.retain(|s| ids.contains(&s.id));
            part.meta.groups.retain(|g| g.items.iter().flatten().any(|id| ids.contains(id)));
            part
        })
        .collect()
}

/// The required slots outside groups that `written` leaves empty, as a template of those slots
/// alone (for one more call); `None` when there are none.
pub fn still_empty(seen: &Template, written: &Map<String, Value>) -> Option<Template> {
    let in_group = |id: &str| seen.meta.groups.iter().any(|g| g.items.iter().flatten().any(|i| i == id));
    let missing: Vec<String> = crate::template::ai_slots(&seen.meta)
        .into_iter()
        .filter(|s| s.required && !in_group(&s.id) && blank(written.get(&s.id)))
        .map(|s| s.id)
        .collect();
    if missing.is_empty() {
        return None;
    }
    let mut part = seen.clone();
    part.meta.slots.retain(|s| missing.contains(&s.id));
    part.meta.groups.clear();
    Some(part)
}

/// What earlier calls wrote, for the next call: `id (label): value` lines in the template's
/// order (picture slots as their ids), empty values left out; at most `max_chars`.
pub fn written_lines(seen: &Template, written: &Map<String, Value>, max_chars: usize) -> String {
    let mut out = String::new();
    for s in &seen.meta.slots {
        let Some(v) = written.get(&s.id).filter(|v| !blank(Some(v))) else { continue };
        let v = v.as_str().map_or_else(|| v.to_string(), str::to_string);
        let line = format!("{} ({}): {}\n", s.id, s.label, v.replace('\n', " "));
        if out.chars().count() + line.chars().count() > max_chars {
            break;
        }
        out.push_str(&line);
    }
    out
}

/// One row for `vimmer template batch`, and what did not fit (one line each).
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub values: Map<String, Value>,
    pub problems: Vec<String>,
}

fn blank(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.trim().is_empty(),
        _ => false,
    }
}

/// The model's values (`written`, from the template [`with_picture_slots`] made) as a row of
/// `t` named `name` (see the module docs). Colours and clips are not in it: they keep the
/// template's.
pub fn row(t: &Template, written: &Map<String, Value>, doc: &Value, name: &str) -> Row {
    let pics = pictures(doc);
    let mut problems = Vec::new();
    let mut values = Map::new();
    values.insert("_name".into(), json!(name));
    for s in &t.meta.slots {
        let given = written.get(&s.id);
        let v = match s.kind {
            SlotKind::Text | SlotKind::Number => given.filter(|v| !blank(Some(v))).cloned().unwrap_or(json!("")),
            SlotKind::Image => {
                let id = given.and_then(Value::as_str).unwrap_or("").trim().to_uppercase();
                match pics.iter().find(|(p, _)| *p == id) {
                    Some((_, file)) => json!(file),
                    None => {
                        if !id.is_empty() {
                            problems.push(format!("{}: there is no picture {id}", s.label));
                        }
                        json!("")
                    }
                }
            }
            SlotKind::Color | SlotKind::Video => continue,
        };
        values.insert(s.id.clone(), v);
    }
    // Items: one is used when it has words (an item of a picture alone, when it has its
    // picture); one without its picture is left out whole.
    let mut in_items = std::collections::BTreeSet::new();
    for g in &t.meta.groups {
        for (k, item) in g.items.iter().enumerate() {
            in_items.extend(item.iter().cloned());
            let kind = |id: &String| t.slot(id).map(|s| s.kind);
            let wordy = |id: &&String| matches!(kind(id), Some(SlotKind::Text | SlotKind::Number));
            let words = if item.iter().any(|id| wordy(&id)) {
                item.iter().filter(wordy).any(|id| !blank(values.get(id)))
            } else {
                item.iter().any(|id| !blank(values.get(id)))
            };
            let no_picture = item.iter().any(|id| kind(id) == Some(SlotKind::Image) && t.slot(id).is_some_and(|s| s.required) && blank(values.get(id)));
            if words && no_picture {
                problems.push(format!("{} {} is left out: no picture for it", g.item_name(), k + 1));
            }
            if !words || no_picture {
                for id in item {
                    if let Some(v) = values.get_mut(id) {
                        *v = json!("");
                    }
                }
            }
        }
    }
    // A picture the video cannot do without: the first of the shop's, else the first one.
    let fallback = doc["pictures"]
        .as_array()
        .and_then(|a| a.iter().find(|p| p["from"] == "product").or(a.first()))
        .and_then(|p| p["file"].as_str())
        .map(str::to_string);
    for s in t.meta.slots.iter().filter(|s| s.required && !in_items.contains(&s.id)) {
        if !blank(values.get(&s.id)) {
            continue;
        }
        match (s.kind, &fallback) {
            (SlotKind::Image, Some(f)) => {
                problems.push(format!("{}: no picture chosen, {f} used", s.label));
                values.insert(s.id.clone(), json!(f));
            }
            (SlotKind::Text | SlotKind::Number | SlotKind::Image, _) => problems.push(format!("{}: empty; fill it in rows.json", s.label)),
            _ => {}
        }
    }
    Row { values, problems }
}

/// The video's name: the product's handle in its address, else its name.
pub fn video_name(doc: &Value) -> String {
    let url = doc["product"]["url"].as_str().or(doc["source"].as_str()).unwrap_or("");
    let handle = url.split(['?', '#']).next().unwrap_or("").trim_end_matches('/').rsplit('/').next().unwrap_or("");
    let name = if url.contains("/products/") && !handle.is_empty() { handle } else { doc["product"]["name"].as_str().unwrap_or(handle) };
    file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn showcase() -> Template {
        crate::template::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../templates/product-showcase")).unwrap()
    }

    fn doc() -> Value {
        json!({
            "schema": "vimmer-product/1", "source": "https://shop.example/pages/dryer",
            "product": {"name": "Silk Dryer", "vendor": "Brand", "kind": "吹风机", "price": 49500.0, "currency": "JPY",
                "url": "https://shop.example/products/silk-dryer",
                "options": [["颜色", ["银", "棕"]]],
                "variants": [{"title": "银", "price": 49500.0, "sku": "A1", "available": true}, {"title": "棕", "price": 55900.0, "sku": "A2", "available": false}],
                "images": [], "description": "丝滑柔风"},
            "page": {"title": "Silk Dryer｜丝柔吹风机", "description": "", "text": "大风量\n※本公司调查",
                "text_marked": "大风量\n[P02]\n※本公司调查"},
            "pictures": [
                {"id": "P01", "file": "assets/product/product-01.jpg", "url": "https://x/1.jpg", "alt": "Silk Dryer silver", "width": 1200, "height": 1200, "from": "product"},
                {"id": "P02", "file": "assets/product/page-02.png", "url": "https://x/2.png", "alt": "img", "width": 1600, "height": 900, "from": "page"},
            ],
        })
    }

    #[test]
    fn the_material_has_the_shops_data_the_pictures_by_id_and_the_marked_text() {
        let m = material(&doc());
        for part in ["- name: Silk Dryer", "- price: ¥49,500 (from ¥49,500 to ¥55,900)", "- 颜色: 银, 棕", "  - 棕 ¥55,900, A2, sold out",
            "P01 1200x1200 square, the shop's product photo, \"Silk Dryer silver\"", "P02 1600x900 wide, on the page\n", "大风量\n[P02]\n※本公司调查"] {
            assert!(m.contains(part), "{part:?} in:\n{m}");
        }
        assert!(!m.contains("assets/") && !m.contains("https://x/"), "no file or picture address is sent");
        assert!(m.chars().count() <= MAX_MATERIAL_CHARS);
        let mut long = doc();
        long["page"]["text_marked"] = json!("字".repeat(MAX_MATERIAL_CHARS * 2));
        assert_eq!(material(&long).chars().count(), MAX_MATERIAL_CHARS, "cut to fit");
        assert_eq!(language_of(&"大风量速干，打造柔顺丝滑光泽秀发。".repeat(3)), Language::Zh);
        assert_eq!(language_of(&"大風量で速く乾かし、髪にツヤを与えます。".repeat(3)), Language::Ja);
        assert_eq!(language_of("A fast dryer for shiny hair"), Language::En);
        assert_eq!(video_name(&doc()), "silk-dryer");
        assert_eq!((thumbnail_size(1600, 900), thumbnail_size(800, 1200), thumbnail_size(200, 100)), ((320, 180), (213, 320), (200, 100)));
        let plan = thumbnail_plan(&doc(), Path::new("/t"));
        assert_eq!(plan.iter().map(|p| (p.id.as_str(), p.file.to_str().unwrap(), p.width, p.height)).collect::<Vec<_>>(), [("P01", "/t/P01.jpg", 320, 320), ("P02", "/t/P02.jpg", 320, 180)]);
    }

    #[test]
    fn the_template_is_written_in_parts_that_keep_groups_whole() {
        let seen = with_picture_slots(&showcase());
        let all = crate::template::ai_slots(&seen.meta).len();
        let ps = parts(&seen, SLOTS_PER_CALL);
        assert!(ps.len() >= 3, "{} parts", ps.len());
        let mut ids: Vec<String> = Vec::new();
        for p in &ps {
            let here: Vec<String> = crate::template::ai_slots(&p.meta).into_iter().map(|s| s.id).collect();
            assert!(here.len() <= SLOTS_PER_CALL || p.meta.groups.len() == 1, "{} slots", here.len());
            for g in &p.meta.groups {
                assert!(g.items.iter().flatten().all(|id| here.contains(id)), "group {} whole", g.id);
            }
            ids.extend(here);
        }
        assert_eq!(ids.len(), all, "every slot once");
        assert_eq!(ids, crate::template::ai_slots(&seen.meta).into_iter().map(|s| s.id).collect::<Vec<_>>(), "in order");
        assert_eq!(parts(&seen, 10_000).len(), 1);
        let mut written: Map<String, Value> = crate::template::ai_slots(&seen.meta).into_iter().map(|s| (s.id, json!("x"))).collect();
        assert!(still_empty(&seen, &written).is_none());
        written.insert("specs_title".into(), json!(""));
        written.insert("review_1_quote".into(), json!(""));
        let lines = written_lines(&seen, &written, 10_000);
        assert!(lines.contains("cards_b_title (Cards B heading): x\n") && !lines.contains("specs_title"), "{lines}");
        assert!(written_lines(&seen, &written, 40).chars().count() <= 40);
        let again = still_empty(&seen, &written).unwrap();
        assert_eq!(crate::template::ai_slots(&again.meta).into_iter().map(|s| s.id).collect::<Vec<_>>(), ["specs_title"], "a group's slot is not asked again");
    }

    #[test]
    fn picture_slots_take_ids_and_come_back_as_files() {
        let t = showcase();
        let seen = with_picture_slots(&t);
        assert!(seen.meta.slots.iter().all(|s| s.kind != SlotKind::Image));
        assert!(crate::template::ai_slots(&seen.meta).iter().any(|s| s.id == "hero_image" && s.max == 4.0));
        let accepted = crate::template::accept_reply(&seen, &json!({"hero_image": "P01", "name": "Silk Dryer"}));
        assert_eq!(accepted.values["hero_image"], "P01", "an id fits a picture slot");

        let written: Map<String, Value> = serde_json::from_value(json!({
            "name": "Silk Dryer", "hero_image": "P01", "concept_image": "p02", "price_image": "P09", "price": 49500,
            "feature_1_image": "P02", "feature_1_title": "大风量", "feature_1_body": "快速吹干。",
            "feature_2_image": "", "feature_2_title": "Silk Ion", "feature_2_body": "抑制毛躁。",
            "feature_3_image": "P01",
        }))
        .unwrap();
        let r = row(&t, &written, &doc(), "silk-dryer");
        let v = &r.values;
        assert_eq!((v["_name"].as_str(), v["hero_image"].as_str(), v["concept_image"].as_str()), (Some("silk-dryer"), Some("assets/product/product-01.jpg"), Some("assets/product/page-02.png")));
        assert_eq!(v["price"], 49500);
        assert_eq!(v["price_image"], "assets/product/product-01.jpg", "an unknown id: the shop's first picture");
        assert_eq!(v["feature_1_image"], "assets/product/page-02.png");
        assert_eq!((v["feature_2_title"].as_str(), v["feature_2_image"].as_str()), (Some(""), Some("")), "no picture: the item is left out whole");
        assert_eq!(v["feature_3_image"], "", "a picture without words is not an item");
        assert_eq!(v["review_1_quote"], "", "a part the model left out is empty, not the sample");
        assert!(!v.contains_key("accent_color"), "colours keep the template's");
        for line in ["Price picture: there is no picture P09", "feature 2 is left out: no picture for it", "Price picture: no picture chosen, assets/product/product-01.jpg used"] {
            assert!(r.problems.iter().any(|p| p == line), "{line}: {:?}", r.problems);
        }
        let photos: Map<String, Value> = serde_json::from_value(json!({"photo_1": "P02", "photo_2": ""})).unwrap();
        let r = row(&t, &photos, &doc(), "x");
        assert_eq!((r.values["photo_1"].as_str(), r.values["photo_2"].as_str()), (Some("assets/product/page-02.png"), Some("")), "a photo alone is an item");
    }
}
