//! Save a scene to my library: one scene of a project becomes a scene template of the user's own
//! ([`crate::scene_template`]), listed under "My scenes" in the editor's "+ Scene" and inserted,
//! filled and fitted like a built-in library scene.
//!
//! [`propose`] reads the scene (an instance of a scene master is taken as its master's design with
//! this instance's content) and decides by local rules (nothing is sent):
//!
//! - **Fields**: the rules of "Save as template" ([`crate::template_save::propose`]) on a video of
//!   this one scene: texts, numbers, pictures and clips become fields with this scene's content as
//!   their examples; labels, numbering and symbols stay. Narration is an optional spoken field
//!   that starts **empty**, as in every built-in library scene: the scene is reused in other
//!   videos, where the old sentence would be wrong, and a scene works without narration.
//! - **Colours** ([`ColorProposal`]): a role for every colour the scene draws: the background,
//!   main text, secondary text, the accent, text on the accent, a card or line, or "keep this
//!   colour". A role becomes a `{{look.*}}` placeholder (or `{{accent_color}}`), the same ones the
//!   built-in scenes use, with the colour's own alpha kept (`{{accent_color}}33` is a tint of the
//!   accent). Pictures and clips, and anything drawn over them, are never changed.
//! - **Confidence**: the scene adapts by default only when its background is known (not a picture),
//!   every colour that covers a visible part of the frame or is used for text has a sure role,
//!   and on the contrasting look (light for a dark scene, dark for a light one, another accent)
//!   every text still reads (4.5:1, 3:1 for large text) where it read before. Otherwise the
//!   proposal is "keep this scene's own colours" (a fixed-colour scene, marked in the picker).
//! - **Its own colours**: the saved scene remembers the colour each role had
//!   ([`crate::scene_template::SceneTemplateMeta::own_colors`]); in a video of the same look they
//!   are used where they still read, so inserting the scene into the video it came from gives it
//!   back as it was.
//! - **Fonts**: a layer names a font role (`heading` / `body`), never a family, so a saved scene
//!   takes the brand fonts of the video it joins, like every built-in scene.
//! - **Format**: the scene is saved in the format it was made in and offered only there: there is
//!   no sound automatic re-layout from 16:9 to 9:16 (the built-in scenes are laid out by hand for
//!   each format).
//!
//! User scenes live in `My scenes/` next to `My templates/` in the projects folder, one folder per
//! scene in the library's own format, so a scene is shared by copying its folder.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use vimmer_dsl::brand::{contrast_ratio, over, parse_hex};

use crate::scene_template::{self, drawn_background, fitted_palette, normalize_hex, opaque_hex, Fit, Format, LookName, Palette, SceneTemplate, SceneTemplateMeta, ACCENT_SLOT, DEFAULT_FRAME_BG, MAX_DURATION_MS, META_FILE, MIN_DURATION_MS};
use crate::template::{self, Slot, SlotKind, MAX_SUMMARY};
use crate::template_save::{self, Broken, Field, FieldChoice, ProjectInfo};

/// Where user scenes live: a folder of this name in the projects folder.
pub const USER_SCENES_DIR: &str = "My scenes";
/// Their category in the picker.
pub const CATEGORY: &str = "My scenes";
/// Ids of user scenes start with it, so their files never meet a built-in scene's in a project.
pub const ID_PREFIX: &str = "my-";
/// Longest name.
pub const MAX_NAME: usize = 40;
/// The heading font of the contrasting look (to show that fonts follow the video).
pub const CONTRAST_FONT: &str = "Georgia";
/// What covers this much of the frame is visible enough that its role matters.
const VISIBLE_AREA: f64 = 0.02;

// ---------------------------------------------------------------------------------------------
// Roles

/// What a colour is for in the scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Background,
    Text,
    Secondary,
    Accent,
    OnAccent,
    Panel,
    Keep,
}

impl Role {
    pub const ALL: [Role; 7] = [Role::Background, Role::Text, Role::Secondary, Role::Accent, Role::OnAccent, Role::Panel, Role::Keep];
    /// As the review says it.
    pub fn label(self) -> &'static str {
        match self {
            Role::Background => "Background",
            Role::Text => "Main text",
            Role::Secondary => "Secondary text",
            Role::Accent => "Accent",
            Role::OnAccent => "Text on the accent",
            Role::Panel => "Card or line",
            Role::Keep => "Keep this colour",
        }
    }
}

/// How a colour is used at one place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SiteKind {
    /// A shape's fill, an icon, a chart's bars, a lower third's accent bar.
    Fill,
    /// An outline, a line, a ring's track.
    Stroke,
    /// The letters of a text (a text, a counter, a label).
    Text,
    /// The box behind a text.
    Box,
    /// A text's outline or shadow.
    Decor,
}

/// The placeholder a role becomes at a place of a kind (None: the colour stays as it is).
pub fn token(role: Role, kind: SiteKind, big: bool) -> Option<&'static str> {
    Some(match (role, kind) {
        (Role::Keep, _) | (_, SiteKind::Decor) => return None,
        (Role::Background, _) => "look.bg",
        (Role::Text, _) => "look.ink",
        (Role::Secondary, SiteKind::Text) => "look.soft",
        (Role::Secondary, _) => "look.faint",
        (Role::Accent, SiteKind::Text) if big => "look.accent_big",
        (Role::Accent, SiteKind::Text) => "look.accent_text",
        (Role::Accent, _) => ACCENT_SLOT,
        (Role::OnAccent, _) => "look.on_accent",
        (Role::Panel, SiteKind::Stroke) => "look.edge",
        (Role::Panel, _) => "look.surface",
    })
}

/// Tokens whose colour is translucent itself: the place's own alpha is not added to them.
fn translucent(token: &str) -> bool {
    matches!(token, "look.surface" | "look.edge")
}

/// The value of a token in a palette (with `accent` for the accent itself).
fn value_of(token: &str, p: &Palette, accent: &str) -> String {
    match token {
        "look.bg" => p.bg.clone(),
        "look.ink" => p.ink.clone(),
        "look.soft" => p.soft.clone(),
        "look.faint" => p.faint.clone(),
        "look.surface" => p.surface.clone(),
        "look.edge" => p.edge.clone(),
        "look.on_accent" => p.on_accent.clone(),
        "look.accent_text" => p.accent_text.clone(),
        "look.accent_big" => p.accent_big.clone(),
        _ => opaque_hex(accent),
    }
}

/// The alpha of `hex` as two hex digits, when it is not opaque.
fn alpha_suffix(hex: &str) -> String {
    match parse_hex(hex) {
        Some([_, _, _, a]) if a < 255 => format!("{a:02x}"),
        _ => String::new(),
    }
}

fn rgb(hex: &str) -> Option<[u8; 3]> {
    parse_hex(hex).map(|c| [c[0], c[1], c[2]])
}

/// A colour seen over `under` (its alpha mixed in).
fn seen(hex: &str, under: [u8; 3]) -> [u8; 3] {
    parse_hex(hex).map_or(under, |c| over(c, under))
}

/// HSL hue (degrees), saturation and lightness.
fn hsl(c: [u8; 3]) -> (f64, f64, f64) {
    let [r, g, b] = c.map(|v| f64::from(v) / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    if max == min {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    } * 60.0;
    (h, s, l)
}

fn saturated(c: [u8; 3]) -> bool {
    let (_, s, l) = hsl(c);
    s >= 0.35 && (0.15..=0.88).contains(&l)
}

/// Grey, or nearly: little chroma (a near-white with a hint of blue is still white), or very
/// light or very dark.
fn neutral(c: [u8; 3]) -> bool {
    let (_, _, l) = hsl(c);
    let chroma = f64::from(*c.iter().max().unwrap() - *c.iter().min().unwrap()) / 255.0;
    chroma < 0.18 || !(0.07..=0.93).contains(&l)
}

/// Covers this much of the frame: a card or a background, never the accent.
const CARD_AREA: f64 = 0.25;

fn hue_gap(a: [u8; 3], b: [u8; 3]) -> f64 {
    let d = (hsl(a).0 - hsl(b).0).abs() % 360.0;
    d.min(360.0 - d)
}

// ---------------------------------------------------------------------------------------------
// Preparing the scene

/// One scene ready to save: plain (its master, shared layers and built-in template expanded),
/// every colour written out (a text without a colour shows the brand's or the default one: that
/// one), a background of its own when it relied on the frame's, no recording.
#[derive(Debug, Clone)]
pub struct Prepared {
    pub scene: Value,
    pub index: usize,
    pub format: Format,
    /// The scene master it is an instance of: (id, name).
    pub master: Option<(String, String)>,
    /// The master's slots (their labels name the fields).
    pub master_slots: Vec<Value>,
    pub values: Map<String, Value>,
    /// What its narration says.
    pub narration: Option<String>,
    /// The id of the background layer added (it showed the frame's colour).
    pub added_background: Option<String>,
    /// Layers left out because they follow the whole video.
    pub dropped: Vec<String>,
    pub notes: Vec<String>,
}

fn brand_color(timeline: &Value, key: &str) -> Option<String> {
    timeline["brand"]["colors"][key].as_str().filter(|c| parse_hex(c).is_some()).map(normalize_hex)
}

/// The colours a layer shows without saying, written out (see `vimmer-dsl` `layer.rs`).
fn explicit_colors(layer: &mut Value, timeline: &Value) {
    let text = brand_color(timeline, "text").unwrap_or_else(|| "#fafafa".into());
    let muted = brand_color(timeline, "muted_text");
    let primary = brand_color(timeline, "primary").unwrap_or_else(|| "#6366f1".into());
    let kind = layer_kind(layer).to_string();
    let Some(o) = layer.as_object_mut() else { return };
    let has_bg = o.contains_key("background_color");
    // A ring that shows no number has no label colour to speak of.
    let ring_label = o.get("show_label").and_then(Value::as_bool) != Some(false) || o.get("label").and_then(Value::as_str).is_some_and(|l| !l.trim().is_empty());
    let mut put = |k: &str, v: String| {
        if o.get(k).is_none_or(Value::is_null) {
            o.insert(k.into(), Value::String(v));
        }
    };
    match kind.as_str() {
        "text" | "counter" => put("color", text),
        "icon" => put("color", "#fafafa".into()),
        "lower_third" => {
            put("color", text);
            put("subtitle_color", muted.unwrap_or_else(|| "#d4d4d8".into()));
            put("accent_color", primary);
            if !has_bg {
                put("background_color", "#09090bd9".into());
            }
        }
        "bar_chart" => {
            put("color", primary);
            put("label_color", muted.unwrap_or_else(|| "#e4e4e7".into()));
        }
        "progress_ring" => {
            put("color", primary);
            put("track_color", "#ffffff26".into());
            if ring_label {
                put("label_color", text);
            }
        }
        _ => {}
    }
}

fn layer_kind(l: &Value) -> &str {
    l["kind"].as_str().unwrap_or("")
}

/// Keys that hold a colour.
const COLOR_KEYS: [&str; 8] = ["fill", "stroke", "color", "subtitle_color", "accent_color", "background_color", "label_color", "track_color"];

/// Every colour string of a layer (not of pictures), with its place (from the layer) and key.
fn color_places(l: &Value, at: &str, out: &mut Vec<(String, String)>) {
    match l {
        Value::Object(o) => {
            for (k, v) in o {
                let p = format!("{at}/{}", k.replace('~', "~0").replace('/', "~1"));
                match v {
                    Value::String(s) if COLOR_KEYS.contains(&k.as_str()) && template::is_color(s) => out.push((p, s.clone())),
                    Value::Object(_) | Value::Array(_) => color_places(v, &p, out),
                    _ => {}
                }
            }
        }
        Value::Array(a) => {
            for (k, v) in a.iter().enumerate() {
                color_places(v, &format!("{at}/{k}"), out);
            }
        }
        _ => {}
    }
}

/// Reads scene `scene_id` of `timeline` (files by path) for saving.
pub fn prepare(timeline: &Value, scene_id: &str) -> Result<Prepared, String> {
    let index = timeline["scenes"].as_array().and_then(|s| s.iter().position(|s| s["id"] == scene_id)).ok_or_else(|| format!("There is no scene `{scene_id}` in this video."))?;
    let original = &timeline["scenes"][index];
    let mut notes = Vec::new();
    let master = original["master"].as_str().map(|m| {
        let def = timeline["components"]["scenes"].as_array().into_iter().flatten().find(|d| d["id"] == m);
        (m.to_string(), def.and_then(|d| d["name"].as_str()).unwrap_or(m).to_string(), def.and_then(|d| d["slots"].as_array()).cloned().unwrap_or_default())
    });
    let values = original["values"].as_object().cloned().unwrap_or_default();
    // Layers that follow the whole video (a progress bar along it) do not belong to one scene.
    let mut along: BTreeSet<String> = BTreeSet::new();
    let defs = timeline["components"]["layers"].as_array().into_iter().flatten().chain(timeline["components"]["scenes"].as_array().into_iter().flatten().flat_map(|m| m["scene"]["layers"].as_array().into_iter().flatten()));
    for l in defs.chain(original["layers"].as_array().into_iter().flatten()) {
        if l.to_string().contains("\"$along\"") {
            if let Some(id) = l["id"].as_str() {
                along.insert(id.to_string());
            }
        }
    }
    let mut tl = timeline.clone();
    if tl.get("components").is_some_and(|c| !c.is_null()) || master.is_some() {
        vimmer_dsl::components::materialize(&mut tl).map_err(|e| e.iter().map(|x| x.message.clone()).collect::<Vec<_>>().join("; "))?;
    }
    let mut scene = tl["scenes"][index].clone();
    if scene.get("template").is_some_and(|t| !t.is_null()) {
        let mut typed: vimmer_dsl::VideoTimeline = serde_json::from_value(tl.clone()).map_err(|e| format!("The video is not valid: {e}"))?;
        vimmer_dsl::expand(&mut typed).map_err(|e| e.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("; "))?;
        scene = serde_json::to_value(&typed).map_err(|e| e.to_string())?["scenes"][index].clone();
        scene.as_object_mut().expect("a scene").remove("template");
    }
    let mut dropped = Vec::new();
    if !along.is_empty() {
        if let Some(layers) = scene["layers"].as_array_mut() {
            let before = layers.len();
            dropped = layers.iter().filter_map(|l| l["id"].as_str()).filter(|id| along.contains(*id)).map(str::to_string).collect();
            layers.retain(|l| !l["id"].as_str().is_some_and(|id| along.contains(id)));
            if layers.len() < before {
                notes.push("A layer that runs along the whole video (a progress bar) is left out: it belongs to the video, not to one scene.".into());
            }
        }
    }
    let o = scene.as_object_mut().ok_or("The scene is not an object.")?;
    for k in ["master", "values", "overrides", "text_pages", "avatar_clip", "auto_subtitles"] {
        o.remove(k);
    }
    if o.remove("avatar").is_some_and(|a| !a.is_null()) {
        notes.push("The scene's presenter settings are not saved: the video it joins decides.".into());
    }
    if o.remove("audio").is_some_and(|a| !a.is_null()) {
        notes.push("The scene's own recording is not saved: a library scene is narrated, or not, where it is used.".into());
    }
    let narration = o
        .get("narration")
        .filter(|n| n.is_object())
        .and_then(|n| n["text"].as_str().map(str::to_string).or_else(|| o.get("text").and_then(Value::as_str).map(str::to_string)))
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty());
    o.insert("narration".into(), json!({"voice": null, "text": ""}));
    let ms = o.get("duration_ms").and_then(Value::as_u64).unwrap_or(0);
    let ms = if ms == 0 { 4000 } else { ms };
    if ms > MAX_DURATION_MS {
        return Err(format!("This scene lasts {:.1} s; a library scene lasts at most {} s. Shorten it, then save it.", ms as f64 / 1000.0, MAX_DURATION_MS / 1000));
    }
    o.insert("duration_ms".into(), json!(ms.max(MIN_DURATION_MS)));
    for l in o.get_mut("layers").and_then(Value::as_array_mut).into_iter().flatten() {
        explicit_colors(l, timeline);
        let mut places = Vec::new();
        color_places(l, "", &mut places);
        for (p, c) in places {
            if let Some(v) = l.pointer_mut(&p) {
                *v = Value::String(normalize_hex(&c));
            }
        }
    }
    // A scene that showed the frame's colour gets that colour as a background of its own, so it
    // follows the scenes around it wherever it goes.
    let mut added = None;
    let picture = scene_has_picture(&scene);
    if drawn_background(&scene).is_none() && !picture {
        let frame = brand_color(timeline, "background").unwrap_or_else(|| DEFAULT_FRAME_BG.into());
        let layers = scene["layers"].as_array().cloned().unwrap_or_default();
        let ids: Vec<String> = layers.iter().filter_map(|l| l["id"].as_str().map(str::to_string)).collect();
        let mut id = "background".to_string();
        let mut k = 2;
        while ids.contains(&id) {
            id = format!("background-{k}");
            k += 1;
        }
        let z = layers.iter().filter_map(|l| l["z"].as_i64()).min().unwrap_or(0).min(0) - 1;
        let mut all = vec![json!({"id": id, "kind": "shape", "x": 0, "y": 0, "width": 1, "height": 1, "fill": frame, "z": z})];
        all.extend(layers);
        scene["layers"] = Value::Array(all);
        added = Some(id);
    }
    if scene["text"].as_str().is_some_and(|t| !t.trim().is_empty()) {
        notes.push("The scene's own text (not a text layer) takes the text style of the video it joins.".into());
    }
    Ok(Prepared {
        scene,
        index,
        format: Format::of(timeline),
        master: master.as_ref().map(|(a, b, _)| (a.clone(), b.clone())),
        master_slots: master.map(|m| m.2).unwrap_or_default(),
        values,
        narration,
        added_background: added,
        dropped,
        notes,
    })
}

fn scene_has_picture(scene: &Value) -> bool {
    let has = |k: &str| !scene[k].is_null() && scene[k] != "";
    has("image") || has("video") || full_picture(scene).is_some()
}

/// The lowest full-frame picture or clip layer, if any.
fn full_picture(scene: &Value) -> Option<usize> {
    scene["layers"].as_array()?.iter().position(|l| {
        matches!(layer_kind(l), "image" | "video") && l["width"].as_f64().unwrap_or(0.0) >= 0.99 && l["height"].as_f64().unwrap_or(0.0) >= 0.99
    })
}

// ---------------------------------------------------------------------------------------------
// Where things are

#[derive(Debug, Clone, Copy)]
struct Rect {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
}

impl Rect {
    fn area(&self) -> f64 {
        ((self.x1 - self.x0).clamp(0.0, 1.0) * (self.y1 - self.y0).clamp(0.0, 1.0)).max(0.0)
    }
    fn holds(&self, x: f64, y: f64) -> bool {
        (self.x0..=self.x1).contains(&x) && (self.y0..=self.y1).contains(&y)
    }
}

fn chars_of(l: &Value) -> usize {
    ["text", "title", "label"].iter().filter_map(|k| l[*k].as_str()).map(|s| s.chars().count()).sum::<usize>().max(2)
}

/// A layer's box in frame fractions (`aspect`: width / height of the frame).
fn rect_of(l: &Value, aspect: f64) -> Rect {
    let f = |k: &str, d: f64| l[k].as_f64().unwrap_or(d);
    let (x, y, w) = (f("x", 0.0), f("y", 0.0), f("width", 0.0));
    let h = l["height"].as_f64().unwrap_or_else(|| {
        let fs = f("font_size", 0.05);
        let per_line = (w * aspect / (fs * 0.55)).max(1.0);
        let lines = (chars_of(l) as f64 / per_line).ceil().max(1.0);
        fs * f("line_height", 1.2) * lines
    });
    if l["anchor"] == "center" {
        Rect { x0: x - w / 2.0, y0: y - h / 2.0, x1: x + w / 2.0, y1: y + h / 2.0 }
    } else {
        Rect { x0: x, y0: y, x1: x + w, y1: y + h }
    }
}

fn kind_at(layer: &Value, place: &str) -> SiteKind {
    let key = place.rsplit('/').next().unwrap_or("");
    let in_box = place.starts_with("/background/");
    match (layer_kind(layer), key) {
        (_, _) if place.starts_with("/outline/") || place.starts_with("/shadow/") => SiteKind::Decor,
        ("text", "color") if in_box && place.contains("/border/") => SiteKind::Stroke,
        ("text", "color") if in_box => SiteKind::Box,
        ("text" | "counter", "color") => SiteKind::Text,
        ("shape", "stroke") => SiteKind::Stroke,
        ("shape", "fill") | ("icon", "color") => SiteKind::Fill,
        ("lower_third", "color" | "subtitle_color") => SiteKind::Text,
        ("lower_third", "accent_color") => SiteKind::Fill,
        ("lower_third", "background_color") => SiteKind::Box,
        ("bar_chart", "color") | ("progress_ring", "color") => SiteKind::Fill,
        ("bar_chart" | "progress_ring", "label_color") => SiteKind::Text,
        ("progress_ring", "track_color") => SiteKind::Stroke,
        (_, "fill") => SiteKind::Fill,
        (_, "stroke") => SiteKind::Stroke,
        _ => SiteKind::Decor,
    }
}

/// What is behind a text.
#[derive(Debug, Clone, PartialEq)]
enum Behind {
    /// The scene's background.
    Bg,
    /// A picture or a clip.
    Picture,
    /// A filled layer: its index and the place of its fill.
    Layer(usize, String),
}

/// One place of one colour, found in a plain scene.
#[derive(Debug, Clone)]
struct Found {
    layer: usize,
    /// From the scene (`/layers/3/color`).
    place: String,
    color: String,
    kind: SiteKind,
    big: bool,
    area: f64,
    behind: Behind,
}

/// A text is large (3:1 is enough) from this font size (fraction of the frame height).
pub const LARGE_TEXT: f64 = 0.045;

/// Every colour place of `scene` (its layers), with what is behind each text.
fn find_places(scene: &Value, aspect: f64) -> Vec<Found> {
    let layers = scene["layers"].as_array().cloned().unwrap_or_default();
    let scene_picture = !scene["image"].is_null() && scene["image"] != "" || !scene["video"].is_null();
    let order = |i: usize| (layers[i]["z"].as_i64().unwrap_or(0), i);
    let mut out = Vec::new();
    for (i, l) in layers.iter().enumerate() {
        if matches!(layer_kind(l), "image" | "video") {
            continue;
        }
        let mut places = Vec::new();
        color_places(l, "", &mut places);
        let r = rect_of(l, aspect);
        let opacity = l["opacity"].as_f64().unwrap_or(1.0);
        for (p, c) in places {
            let kind = kind_at(l, &p);
            let fs = l["font_size"].as_f64().unwrap_or(0.05);
            let area = match kind {
                SiteKind::Fill | SiteKind::Box => r.area() * opacity,
                SiteKind::Text => chars_of(l) as f64 * 0.55 * fs * fs / aspect * opacity,
                SiteKind::Stroke => 0.002,
                SiteKind::Decor => 0.0,
            };
            let behind = if kind == SiteKind::Text {
                behind_of(&layers, i, &p, aspect, scene_picture, &order)
            } else {
                Behind::Bg
            };
            out.push(Found { layer: i, place: format!("/layers/{i}{p}"), color: normalize_hex(&c), kind, big: fs >= LARGE_TEXT || layer_kind(l) == "counter", area, behind });
        }
    }
    out
}

fn behind_of(layers: &[Value], i: usize, place: &str, aspect: f64, scene_picture: bool, order: &dyn Fn(usize) -> (i64, usize)) -> Behind {
    let l = &layers[i];
    // Its own box first.
    let own_box = match layer_kind(l) {
        "text" => Some("/background/color"),
        "lower_third" if place == "/color" || place == "/subtitle_color" => Some("/background_color"),
        _ => None,
    };
    if let Some(b) = own_box {
        if l.pointer(b).and_then(Value::as_str).and_then(parse_hex).is_some_and(|c| c[3] >= 153) {
            return Behind::Layer(i, b.to_string());
        }
    }
    let r = rect_of(l, aspect);
    let (cx, cy) = ((r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0);
    let mut best: Option<(usize, Behind)> = None;
    for (j, m) in layers.iter().enumerate() {
        if j == i || order(j) > order(i) || m["opacity"].as_f64().unwrap_or(1.0) < 0.6 || !rect_of(m, aspect).holds(cx, cy) {
            continue;
        }
        let b = match layer_kind(m) {
            "image" | "video" => Some(Behind::Picture),
            "shape" if m["shape"] != "line" => m["fill"].as_str().filter(|c| parse_hex(c).is_some_and(|c| c[3] >= 153)).map(|_| Behind::Layer(j, "/fill".into())),
            "text" => m["background"]["color"].as_str().filter(|c| parse_hex(c).is_some_and(|c| c[3] >= 153)).map(|_| Behind::Layer(j, "/background/color".into())),
            _ => None,
        };
        if let Some(b) = b {
            if best.as_ref().is_none_or(|(k, _)| order(j) > order(*k)) {
                best = Some((j, b));
            }
        }
    }
    match best {
        Some((_, b)) => b,
        None if scene_picture => Behind::Picture,
        None => Behind::Bg,
    }
}

// ---------------------------------------------------------------------------------------------
// Reading a scene

/// A text that does not read on what is behind it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Unreadable {
    pub layer: String,
    pub text: String,
    pub place: String,
    pub contrast: f64,
    pub needs: f64,
}

/// The texts of a plain scene (colours written out) that do not read on what is behind them:
/// below 4.5:1, or 3:1 for large text. Text over a picture is not judged. `frame`: the colour
/// shown behind a scene that draws no background.
pub fn unreadable(scene: &Value, aspect: f64, frame: &str) -> Vec<Unreadable> {
    let bg = drawn_background(scene).unwrap_or_else(|| frame.to_string());
    let bg_rgb = rgb(&bg).unwrap_or([0, 0, 0]);
    let mut out = Vec::new();
    for f in find_places(scene, aspect).into_iter().filter(|f| f.kind == SiteKind::Text) {
        let under = match &f.behind {
            Behind::Picture => continue,
            Behind::Bg => bg_rgb,
            Behind::Layer(_, _) => {
                let p = f.behind_place().unwrap_or_default();
                seen(scene.pointer(&p).and_then(Value::as_str).unwrap_or(&bg), bg_rgb)
            }
        };
        let c = contrast_ratio(seen(&f.color, under), under);
        let needs = if f.big { 3.0 } else { 4.5 };
        if c + 1e-9 < needs {
            let l = &scene["layers"][f.layer];
            let text = ["text", "title", "label"].iter().find_map(|k| l[*k].as_str()).map(str::to_string).or_else(|| l["to"].as_f64().map(|n| format!("{}{n}{}", l["prefix"].as_str().unwrap_or(""), l["suffix"].as_str().unwrap_or("")))).unwrap_or_default();
            out.push(Unreadable { layer: l["id"].as_str().unwrap_or("").into(), text, place: f.place.clone(), contrast: (c * 100.0).round() / 100.0, needs });
        }
    }
    out
}

impl Found {
    /// The place of what is behind it, from the scene.
    fn behind_place(&self) -> Option<String> {
        match &self.behind {
            Behind::Layer(j, p) => Some(format!("/layers/{j}{p}")),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The proposal

/// One place where a colour is used.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColorSite {
    /// From the scene (`/layers/3/color`).
    pub place: String,
    pub kind: SiteKind,
    pub layer: String,
    pub big: bool,
    /// For a text: the place of the fill behind it (from the scene); none: the background.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behind: Option<String>,
    /// Over a picture or clip (never changed with it).
    #[serde(default)]
    pub over_picture: bool,
    /// What it becomes on the contrasting look, for each role.
    pub contrast: BTreeMap<Role, String>,
}

/// One colour of the scene and the role Vimmer proposes for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColorProposal {
    /// `#rrggbb` or `#rrggbbaa`, as the scene has it.
    pub color: String,
    pub role: Role,
    /// The rules are sure of the role.
    pub sure: bool,
    /// Why, in a few words.
    pub why: String,
    /// How much of the frame it covers (0..1, roughly).
    pub area: f64,
    /// Used for text.
    pub text: bool,
    /// The roles the review offers for it.
    pub roles: Vec<Role>,
    pub sites: Vec<ColorSite>,
}

/// A look as the review shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LookPreview {
    pub look: LookName,
    pub bg: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    /// The heading and body font family (none: the default font).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
}

/// What Vimmer proposes for one scene.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneProposal {
    pub name: String,
    pub summary: String,
    /// The scene's id in the project.
    pub scene_id: String,
    pub format: Format,
    pub duration_ms: u64,
    /// The scene as it will be saved, with this scene's content and colours (files by the
    /// project's paths): the review's "before" picture.
    pub scene: Value,
    pub fields: Vec<Field>,
    pub colors: Vec<ColorProposal>,
    /// Proposed: the colours follow the video it joins (else it keeps its own).
    pub adapt: bool,
    /// Why the colours are kept by default, in plain words (empty when they adapt).
    pub reasons: Vec<String>,
    /// Where the scene, saved to follow the video and inserted back into this video, would differ
    /// from itself (empty: it comes back exactly). Saving refuses such a scene.
    #[serde(default)]
    pub round_trip: Vec<String>,
    pub own: LookPreview,
    /// The look the review shows it on, to see whether the colours follow.
    pub contrast: LookPreview,
    /// The scene master's name, when the scene is one of its instances.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub master: Option<String>,
    /// What its narration says (not saved: a library scene starts without narration).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub narration: Option<String>,
    /// The background layer added (it showed the frame's colour).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_background: Option<String>,
    /// Drawn over a picture or a clip.
    #[serde(default)]
    pub picture: bool,
    pub notes: Vec<String>,
}

/// The user's corrections; anything left out keeps the proposal.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SceneChoices {
    pub name: Option<String>,
    pub summary: Option<String>,
    pub fields: BTreeMap<String, FieldChoice>,
    /// A role per colour (`#rrggbb[aa]` as the proposal names it).
    pub colors: BTreeMap<String, Role>,
    /// `false`: keep this scene's own colours.
    pub adapt: Option<bool>,
}

/// The contrasting look of a scene of look `own` and accent `accent`: the other look's
/// background and an accent of another hue.
pub fn contrast_look(own: LookName, accent: Option<&str>) -> LookPreview {
    let (look, bg) = match own {
        LookName::Dark => (LookName::Light, "#f4efe6"),
        LookName::Light => (LookName::Dark, "#0b0b12"),
    };
    let choices = ["#e8590c", "#2563eb", "#16a34a"];
    let a = accent.and_then(rgb);
    let accent = choices.iter().max_by(|x, y| {
        let gap = |c: &&str| a.map_or(0.0, |a| hue_gap(rgb(c).unwrap(), a));
        gap(x).total_cmp(&gap(y)).then(std::cmp::Ordering::Greater)
    });
    LookPreview { look, bg: bg.into(), accent: accent.map(|s| s.to_string()), font: Some(CONTRAST_FONT.into()) }
}

/// A video of the contrasting look for a scene of `format`: one scene on its background, its
/// accent as the brand's, another font.
pub fn contrast_video(format: Format, look: &LookPreview) -> Value {
    let (w, h) = format.resolution();
    let font = look.font.as_ref().map(|f| json!({"heading": {"family": f}, "body": {"family": f}}));
    json!({"fps": 30, "resolution": {"width": w, "height": h}, "subtitles": [],
        "brand": {"colors": {"primary": look.accent, "background": look.bg}, "fonts": font},
        "scenes": [{"id": "host", "duration_ms": 3000, "text": null, "highlights": [], "image": null, "motion": "static", "audio": null,
            "layers": [{"id": "bg", "kind": "shape", "x": 0, "y": 0, "width": 1, "height": 1, "fill": look.bg, "z": -10}]}]})
}

struct Analysis {
    colors: Vec<ColorProposal>,
    own: LookPreview,
    picture: bool,
}

fn analyze(timeline: &Value, scene: &Value, format: Format) -> Analysis {
    let (w, h) = format.resolution();
    let aspect = f64::from(w) / f64::from(h);
    let found = find_places(scene, aspect);
    let picture = full_picture(scene).is_some() || !scene["image"].is_null() && scene["image"] != "" || !scene["video"].is_null();
    let bg = drawn_background(scene).map(|c| normalize_hex(&c));
    let bg_rgb = bg.as_deref().and_then(rgb).unwrap_or([9, 9, 11]);
    // Colours in order of first use.
    let mut order: Vec<String> = Vec::new();
    for f in &found {
        if !order.contains(&f.color) {
            order.push(f.color.clone());
        }
    }
    let by_color = |c: &str| found.iter().filter(|f| f.color == c).collect::<Vec<_>>();
    // The accent: the brand's, the only strong colour, the video's, or the most used strong one.
    let brand_accents: Vec<String> = ["primary", "accent"].iter().filter_map(|k| brand_color(timeline, k)).map(|c| opaque_hex(&c)).collect();
    let strong: Vec<String> = {
        let mut s: Vec<String> = Vec::new();
        for c in &order {
            let o = opaque_hex(c);
            let big = found.iter().filter(|f| opaque_hex(&f.color) == o).map(|f| f.area).sum::<f64>() >= CARD_AREA;
            if rgb(&o).is_some_and(saturated) && !big && Some(&o) != bg.as_ref().map(|b| opaque_hex(b)).as_ref() && !s.contains(&o) && by_color(c).iter().any(|f| f.kind != SiteKind::Decor) {
                s.push(o);
            }
        }
        s
    };
    let weight = |o: &str| found.iter().filter(|f| opaque_hex(&f.color) == o).map(|f| f.area + 0.01).sum::<f64>();
    // The accent the rest of the video uses (this scene is not the video).
    let others = {
        let mut t = timeline.clone();
        if let Some(list) = t["scenes"].as_array_mut() {
            list.retain(|x| x["id"] != scene["id"]);
        }
        t
    };
    let video_accent = scene_template::video_accent(&others);
    let (accent, accent_sure, accent_why) = if let Some(a) = strong.iter().find(|s| brand_accents.contains(s)) {
        (Some(a.clone()), true, "Your brand's accent colour")
    } else if strong.len() == 1 {
        (Some(strong[0].clone()), true, "The only strong colour in the scene")
    } else if let Some(a) = strong.iter().find(|s| Some(s.as_str()) == video_accent.as_deref()) {
        (Some(a.clone()), true, "The accent your video uses most")
    } else if let Some(a) = strong.iter().max_by(|a, b| weight(a).total_cmp(&weight(b))) {
        (Some(a.clone()), false, "The scene's main strong colour (it has others)")
    } else {
        (None, false, "")
    };
    let accent_rgb = accent.as_deref().and_then(rgb);
    let brand_text = brand_color(timeline, "text").map(|c| opaque_hex(&c));
    let brand_muted = brand_color(timeline, "muted_text").map(|c| opaque_hex(&c));
    let own_look = LookName::for_background(bg_rgb);

    // Roles of the colours that are not text, then of text (which depends on what is behind it).
    let mut roles: BTreeMap<String, (Role, bool, String)> = BTreeMap::new();
    let is_text = |c: &str| by_color(c).iter().any(|f| f.kind == SiteKind::Text);
    let accentish = |c: [u8; 3]| accent_rgb.is_some_and(|a| hsl(c).1 >= 0.25 && hue_gap(c, a) <= 25.0);
    for c in order.iter().filter(|c| !is_text(c)) {
        let sites = by_color(c);
        let o = rgb(c).unwrap_or([0, 0, 0]);
        let alpha = parse_hex(c).map_or(255, |x| x[3]);
        let area: f64 = sites.iter().map(|f| f.area).sum();
        let r = if picture {
            (Role::Keep, true, "Drawn over a picture, whose colours never change".to_string())
        } else if sites.iter().all(|f| f.kind == SiteKind::Decor) {
            (Role::Keep, true, "An outline or shadow".to_string())
        } else if bg.as_deref() == Some(c.as_str()) || bg.as_deref().is_some_and(|b| opaque_hex(b) == opaque_hex(c)) && alpha >= 242 {
            (Role::Background, true, if Some(c.as_str()) == bg.as_deref() { "The full-frame background".into() } else { "The background colour".into() })
        } else if accent.as_deref() == Some(opaque_hex(c).as_str()) {
            (Role::Accent, accent_sure, accent_why.to_string())
        } else if alpha >= 153 && area >= VISIBLE_AREA && contrast_ratio(o, bg_rgb) < 1.6 {
            // A card a shade off the background: grey is surely one; a tinted one may be meant.
            (Role::Panel, neutral(o), if neutral(o) { "A card close to the background".into() } else { "A tinted card close to the background".into() })
        } else if saturated(o) && accentish(o) {
            (Role::Accent, false, "Close to the accent".into())
        } else if saturated(o) {
            (Role::Keep, false, "A second strong colour".into())
        } else if neutral(o) {
            let k = contrast_ratio(seen(c, bg_rgb), bg_rgb);
            if alpha < 153 {
                (Role::Panel, true, "A see-through card or line".into())
            } else if k < 1.6 {
                (Role::Panel, true, "A card close to the background".into())
            } else if k >= 4.5 {
                (Role::Text, area < VISIBLE_AREA * 5.0, "In the tone of the text".into())
            } else {
                (Role::Secondary, area < VISIBLE_AREA, "A quiet mark".into())
            }
        } else {
            (Role::Keep, area < VISIBLE_AREA, "A tinted colour".into())
        };
        roles.insert(c.clone(), r);
    }
    // The main text colour: the neutral text colour on the background that reads best, by use.
    let behind_role = |f: &Found, roles: &BTreeMap<String, (Role, bool, String)>| -> Option<Role> {
        match &f.behind {
            Behind::Bg => Some(Role::Background),
            Behind::Picture => None,
            Behind::Layer(_, _) => {
                let p = f.behind_place().unwrap_or_default();
                scene.pointer(&p).and_then(Value::as_str).map(normalize_hex).and_then(|c| roles.get(&c).map(|r| r.0))
            }
        }
    };
    let under_of = |f: &Found| -> [u8; 3] {
        match f.behind_place() {
            Some(p) => seen(scene.pointer(&p).and_then(Value::as_str).unwrap_or(""), bg_rgb),
            None => bg_rgb,
        }
    };
    let mut main: Option<(String, f64)> = None;
    for c in order.iter().filter(|c| is_text(c)) {
        let o = rgb(c).unwrap_or([0, 0, 0]);
        if !neutral(o) {
            continue;
        }
        for f in by_color(c).iter().filter(|f| f.kind == SiteKind::Text && matches!(behind_role(f, &roles), Some(Role::Background | Role::Panel))) {
            let k = contrast_ratio(seen(c, under_of(f)), under_of(f));
            if k >= 4.5 {
                let score = k * (f.area + 0.001);
                if main.as_ref().is_none_or(|(_, s)| score > *s) {
                    main = Some((c.clone(), score));
                }
            }
        }
    }
    let main_k = main.as_ref().map(|(c, _)| contrast_ratio(seen(c, bg_rgb), bg_rgb));
    for c in order.iter().filter(|c| is_text(c)) {
        let o = rgb(c).unwrap_or([0, 0, 0]);
        let mut votes: Vec<(Role, bool, String, f64)> = Vec::new();
        for f in by_color(c).iter().filter(|f| f.kind == SiteKind::Text) {
            let v = match behind_role(f, &roles) {
                None => (Role::Keep, true, "On a picture, whose colours never change".to_string()),
                Some(Role::Accent) => (Role::OnAccent, true, "Text on the accent".into()),
                Some(Role::Text) => (Role::Background, true, "Text on a card in the text colour".into()),
                Some(Role::Keep | Role::Secondary | Role::OnAccent) => (Role::Keep, true, "Text on a colour that is kept, so it stays with it".into()),
                Some(Role::Background | Role::Panel) => {
                    let under = under_of(f);
                    let k = contrast_ratio(seen(c, under), under);
                    if Some(opaque_hex(c)) == accent || saturated(o) && accentish(o) {
                        (Role::Accent, accent_sure || Some(opaque_hex(c)) != accent, "Text in the accent colour".into())
                    } else if Some(opaque_hex(c)) == brand_text {
                        (Role::Text, true, "Your brand's text colour".into())
                    } else if Some(opaque_hex(c)) == brand_muted {
                        (Role::Secondary, true, "Your brand's secondary text colour".into())
                    } else if !neutral(o) {
                        (Role::Keep, false, "Text in a colour of its own".into())
                    } else if main.as_ref().is_some_and(|(m, _)| m == c) {
                        (Role::Text, true, "The scene's main text colour".into())
                    } else if k < 3.0 {
                        (Role::Secondary, false, "Faint text".into())
                    } else if main_k.is_some_and(|m| k < m - 1.0) || parse_hex(c).is_some_and(|x| x[3] < 230) {
                        (Role::Secondary, true, "Quieter than the main text".into())
                    } else {
                        (Role::Text, true, "Reads like the main text".into())
                    }
                }
            };
            votes.push((v.0, v.1, v.2, f.area));
        }
        // The use with the most text wins.
        let mut count: BTreeMap<Role, f64> = BTreeMap::new();
        for v in &votes {
            *count.entry(v.0).or_insert(0.0) += v.3 + 1e-6;
        }
        let top = count.iter().max_by(|a, b| a.1.total_cmp(b.1)).map(|(r, _)| *r).unwrap_or(Role::Keep);
        let mut pick = votes.iter().find(|v| v.0 == top).map(|v| (v.0, v.1, v.2.clone())).unwrap_or((Role::Keep, false, String::new()));
        if count.len() > 1 {
            pick.1 = false;
            pick.2 = "Used in different ways".into();
        }
        // Also used on shapes in another way.
        if let Some(other) = roles.get(c) {
            if other.0 != pick.0 {
                pick.1 = false;
                pick.2 = "Used for text and shapes".into();
            }
        }
        if picture {
            pick = (Role::Keep, true, "Drawn over a picture, whose colours never change".into());
        }
        roles.insert(c.clone(), pick);
    }

    // The contrasting look and what each place becomes there, for each role.
    let own = LookPreview { look: own_look, bg: bg.clone().map(|b| opaque_hex(&b)).unwrap_or_else(|| DEFAULT_FRAME_BG.into()), accent: accent.clone(), font: None };
    let contrast = contrast_look(own_look, accent.as_deref());
    let caccent = contrast.accent.clone().unwrap_or_else(|| "#e8590c".into());
    let cfit = Fit { bg: Some(contrast.bg.clone()), bg_from: Some("brand".into()), ink: None, soft: None, accent: Some(caccent.clone()), accent_from: Some("brand".into()), used: Vec::new() };
    let (_, palette) = fitted_palette(own_look, None, &cfit, &caccent);
    let colors = order
        .iter()
        .map(|c| {
            let (role, sure, why) = roles.get(c).cloned().unwrap_or((Role::Keep, false, String::new()));
            let sites: Vec<ColorSite> = by_color(c)
                .iter()
                .map(|f| ColorSite {
                    place: f.place.clone(),
                    kind: f.kind,
                    layer: scene["layers"][f.layer]["id"].as_str().unwrap_or("").into(),
                    big: f.big,
                    behind: f.behind_place(),
                    over_picture: picture || f.behind == Behind::Picture,
                    contrast: Role::ALL
                        .iter()
                        .map(|r| {
                            let v = match token(*r, f.kind, f.big) {
                                None => c.clone(),
                                // Its own label colour, while it reads on the other accent.
                                Some(_) if *r == Role::OnAccent && rgb(&caccent).is_some_and(|a| contrast_ratio(rgb(c).unwrap_or([0, 0, 0]), a) >= 3.0) => c.clone(),
                                Some(t) if translucent(t) => value_of(t, &palette, &caccent),
                                Some(t) => format!("{}{}", value_of(t, &palette, &caccent), alpha_suffix(c)),
                            };
                            (*r, v)
                        })
                        .collect(),
                })
                .collect();
            let text = sites.iter().any(|s| s.kind == SiteKind::Text);
            let mut offered = vec![Role::Background, Role::Text, Role::Secondary, Role::Accent];
            if text && (role == Role::OnAccent || sites.iter().any(|s| s.behind.is_some())) {
                offered.push(Role::OnAccent);
            }
            if !text || role == Role::Panel {
                offered.push(Role::Panel);
            }
            offered.push(Role::Keep);
            ColorProposal { color: c.clone(), role, sure, why, area: (sites_area(&found, c) * 1000.0).round() / 1000.0, text, roles: offered, sites }
        })
        .collect();
    Analysis { colors, own, picture }
}

fn sites_area(found: &[Found], c: &str) -> f64 {
    found.iter().filter(|f| f.color == c).map(|f| f.area).sum::<f64>().min(1.0)
}

/// The scene the proposal saves, in memory (its files still by the project's paths).
fn in_memory(p: &SceneProposal) -> SceneTemplate {
    let (meta, scene) = build(p, "my-check");
    SceneTemplate { dir: PathBuf::from("/nowhere"), meta, scenes: [(p.format, scene)].into() }
}

/// The scene as the saved scene gives it in a video of the contrasting look (with the proposal's
/// roles; unchanged when it keeps its own colours): what the review's "after" picture shows.
pub fn on_contrast(p: &SceneProposal) -> Value {
    if !p.adapt {
        return p.scene.clone();
    }
    in_memory(p).fill_into(&contrast_video(p.format, &p.contrast), Some(0), &Map::new()).map(|f| f.scene).unwrap_or_else(|_| p.scene.clone())
}

/// A scene as it compares: colours written out the same way, its id and an empty narration gone.
fn comparable_scene(scene: &Value, timeline: &Value) -> Value {
    fn numbers(v: &mut Value) {
        match v {
            Value::Number(n) => {
                if let Some(f) = n.as_f64() {
                    *v = json!((f * 1e6).round() / 1e6);
                }
            }
            Value::Array(a) => a.iter_mut().for_each(numbers),
            Value::Object(o) => o.values_mut().for_each(numbers),
            _ => {}
        }
    }
    let mut s = normalized(scene, timeline);
    numbers(&mut s);
    if let Some(o) = s.as_object_mut() {
        o.remove("id");
        if o.get("narration").is_some_and(|n| n["text"].as_str().is_none_or(|t| t.trim().is_empty())) {
            o.remove("narration");
        }
    }
    s
}

/// Where the saved scene, inserted back into `timeline` right after the scene it was made from
/// (with its examples), differs from that scene as the proposal saves it (empty: the same).
pub fn round_trip(timeline: &Value, p: &SceneProposal) -> Vec<String> {
    let mut derived = timeline.clone();
    if derived.get("components").is_some_and(|c| !c.is_null()) && vimmer_dsl::components::materialize(&mut derived).is_err() {
        return vec!["the video's scene masters could not be derived".into()];
    }
    let after = derived["scenes"].as_array().and_then(|s| s.iter().position(|x| x["id"] == p.scene_id.as_str()));
    match in_memory(p).fill_into(&derived, after, &Map::new()) {
        Ok(f) => template_save::differences(&comparable_scene(&p.scene, timeline), &comparable_scene(&f.scene, timeline)),
        Err(e) => vec![format!("it could not be filled: {e}")],
    }
}

/// Why the colours had better be kept (empty: they can follow the video).
fn reasons_of(p: &SceneProposal) -> Vec<String> {
    let mut why = Vec::new();
    if p.picture {
        why.push("The scene is drawn over a picture or a clip, whose colours never change.".into());
        return why;
    }
    for c in p.colors.iter().filter(|c| !c.sure && (c.text || c.area >= VISIBLE_AREA)) {
        why.push(format!("Vimmer is not sure what {} is for ({}).", c.color, c.why.to_lowercase()));
    }
    let (w, h) = p.format.resolution();
    let aspect = f64::from(w) / f64::from(h);
    let before: BTreeSet<String> = unreadable(&p.scene, aspect, &p.own.bg).into_iter().map(|u| u.place).collect();
    let look = if p.contrast.look == LookName::Light { "light" } else { "dark" };
    let after = on_contrast(&SceneProposal { adapt: true, ..p.clone() });
    for u in unreadable(&after, aspect, &p.contrast.bg) {
        if !before.contains(&u.place) {
            let text: String = u.text.chars().take(30).collect();
            why.push(format!("On a {look} look, “{text}” would be hard to read."));
        }
    }
    why
}

/// Says where a scene would not come back the same, in plain words.
fn round_trip_reason(diff: &[String]) -> String {
    format!("Inserted back into this video it would not be exactly the same ({}).", diff.first().map(String::as_str).unwrap_or(""))
}

/// Vimmer's proposal for scene `scene_id` of `timeline` (files by path).
pub fn propose(timeline: &Value, scene_id: &str, info: &ProjectInfo) -> Result<SceneProposal, String> {
    let prepared = prepare(timeline, scene_id)?;
    Ok(propose_prepared(timeline, &prepared, info))
}

pub fn propose_prepared(timeline: &Value, prepared: &Prepared, info: &ProjectInfo) -> SceneProposal {
    let scene = &prepared.scene;
    let format = prepared.format;
    // Fields: the rules of "Save as template" on a video of this scene alone.
    let one = json!({"fps": 30, "resolution": timeline["resolution"], "subtitles": [], "scenes": [scene]});
    let p = template_save::propose(&one, &ProjectInfo { name: String::new() });
    let scene_label = p.scenes.first().map(|s| s.label.clone()).unwrap_or_default();
    let mut fields: Vec<Field> = p
        .fields
        .into_iter()
        .filter(|f| f.kind != SlotKind::Color && !f.spoken)
        .map(|mut f| {
            f.places = f.places.iter().filter_map(|x| x.strip_prefix("/scenes/0").map(str::to_string)).collect();
            if let Some(rest) = f.label.strip_prefix(&format!("{scene_label}: ")) {
                f.label = rest.to_string();
            }
            f.also_spoken = false;
            f.hint = String::new();
            f.scene = None;
            f.scenes = Vec::new();
            f
        })
        .collect();
    // An instance: its master's slot labels name the fields that hold their values.
    for slot in &prepared.master_slots {
        let (Some(label), Some(id)) = (slot["label"].as_str(), slot["id"].as_str()) else { continue };
        let value = prepared.values.get(id).cloned().unwrap_or_else(|| slot["example"].clone());
        if let Some(f) = fields.iter_mut().find(|f| f.example == value && f.kind != SlotKind::Color) {
            f.label = label.to_string();
            if let Some(m) = slot["max"].as_f64() {
                f.max = Some(m.max(f.max.unwrap_or(0.0)));
            }
        }
    }
    let a = analyze(timeline, scene, format);
    let contrast = contrast_look(a.own.look, a.own.accent.as_deref());

    // The line that says most: a text of a few words, else the first one.
    let texts: Vec<&str> = fields.iter().filter(|f| f.kind == SlotKind::Text && f.keep).filter_map(|f| f.example.as_str()).collect();
    let first_text = texts.iter().find(|t| t.split_whitespace().count() >= 2).or(texts.first()).map(|t| t.to_string());
    let name = prepared
        .master
        .as_ref()
        .map(|(_, n)| n.clone())
        .or_else(|| {
            let stem = scene_id_stem(scene["id"].as_str().unwrap_or(""));
            (!stem.is_empty() && !stem.starts_with("scene")).then(|| {
                let mut c = stem.chars();
                c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
            })
        })
        .or_else(|| first_text.clone())
        .unwrap_or_else(|| "My scene".into());
    let name: String = name.chars().take(MAX_NAME).collect::<String>().trim().to_string();
    let summary = {
        let from = if info.name.trim().is_empty() { "a project".to_string() } else { format!("“{}”", info.name.trim()) };
        let s = match &first_text {
            Some(t) => format!("From {from}: {t}"),
            None => format!("A scene from {from}."),
        };
        if s.chars().count() > MAX_SUMMARY {
            format!("{}…", s.chars().take(MAX_SUMMARY - 1).collect::<String>().trim_end())
        } else {
            s
        }
    };
    let mut notes = prepared.notes.clone();
    if prepared.master.is_some() {
        notes.push("This scene is one of a scene master's scenes: the master's design is saved, with this scene's content as the example.".into());
    }
    let mut p = SceneProposal {
        name,
        summary,
        scene_id: scene["id"].as_str().unwrap_or("").into(),
        format,
        duration_ms: scene["duration_ms"].as_u64().unwrap_or(4000),
        scene: scene.clone(),
        fields,
        adapt: true,
        reasons: Vec::new(),
        round_trip: Vec::new(),
        colors: a.colors,
        own: a.own,
        contrast,
        master: prepared.master.as_ref().map(|(_, n)| n.clone()),
        narration: prepared.narration.clone(),
        added_background: prepared.added_background.clone(),
        picture: a.picture,
        notes,
    };
    // Its colours follow the video only when that is safe: sure roles, readable on the other look,
    // and the scene comes back exactly when inserted into this video again.
    p.reasons = reasons_of(&p);
    p.round_trip = round_trip(timeline, &p);
    if !p.round_trip.is_empty() {
        p.reasons.push(round_trip_reason(&p.round_trip));
    }
    p.adapt = p.reasons.is_empty();
    p
}

fn scene_id_stem(id: &str) -> String {
    id.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches(['-', '_']).replace(['-', '_'], " ")
}

/// The proposal with the user's corrections.
pub fn apply(mut p: SceneProposal, c: &SceneChoices) -> SceneProposal {
    if let Some(n) = c.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
        p.name = n.chars().take(MAX_NAME).collect();
    }
    if let Some(s) = c.summary.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        p.summary = s.chars().take(MAX_SUMMARY).collect();
    }
    for f in p.fields.iter_mut() {
        if let Some(fc) = c.fields.get(&f.id) {
            if let Some(k) = fc.keep {
                f.keep = k;
            }
            if let Some(l) = fc.label.as_deref().map(str::trim).filter(|l| !l.is_empty()) {
                f.label = l.to_string();
            }
            if let Some(m) = fc.max {
                let len = f.example.as_str().map_or(0.0, |s| s.chars().count() as f64);
                f.max = Some(m.max(len).max(1.0));
            }
        }
    }
    let mut changed = false;
    for col in p.colors.iter_mut() {
        if let Some(r) = c.colors.get(&col.color) {
            if *r != col.role || !col.sure {
                col.role = *r;
                col.sure = true;
                col.why = "Your choice".into();
                changed = true;
            }
        }
    }
    if changed {
        p.reasons = reasons_of(&p);
    }
    if let Some(a) = c.adapt {
        p.adapt = a;
    }
    p
}

// ---------------------------------------------------------------------------------------------
// Building and saving

/// The scene template a proposal makes: its meta and its scene file (files still by the
/// project's paths; [`save`] copies them).
pub fn build(p: &SceneProposal, id: &str) -> (SceneTemplateMeta, Value) {
    let mut scene = p.scene.clone();
    let mut slots: Vec<Slot> = Vec::new();
    for f in p.fields.iter().filter(|f| f.keep) {
        for place in &f.places {
            if let Some(v) = scene.pointer_mut(place) {
                *v = Value::String(format!("{{{{{}}}}}", f.id));
            }
        }
        slots.push(Slot {
            id: f.id.clone(),
            label: f.label.clone(),
            kind: f.kind,
            example: f.example.clone(),
            hint: f.hint.clone(),
            max: if matches!(f.kind, SlotKind::Text | SlotKind::Number) { f.max } else { None },
            min: if f.kind == SlotKind::Number { f.min } else { None },
            required: f.required,
            spoken: false,
            full_width: false,
        });
    }
    // Colours: a role is a placeholder (its alpha kept), and the scene remembers its own colour:
    // the role's most visible colour as the role itself (`ink`), each other colour that shares the
    // role as one of its own (`ink.2`, placeholder `{{look.ink.2}}`), so all of them come back in a
    // video like this one and stay apart in another ([`scene_template::variant_colors`]).
    let mut own: BTreeMap<String, (String, f64)> = BTreeMap::new();
    let mut accent: Option<(String, f64)> = None;
    if p.adapt {
        own.insert("bg".into(), (opaque_hex(&p.own.bg), f64::MAX));
        let name_of = |t: &str| if t == ACCENT_SLOT { "accent".to_string() } else { t.trim_start_matches("look.").to_string() };
        let mut uses: BTreeMap<String, Vec<(String, f64)>> = BTreeMap::new();
        for c in &p.colors {
            for s in &c.sites {
                let Some(t) = token(c.role, s.kind, s.big) else { continue };
                let mine = if translucent(t) { c.color.clone() } else { opaque_hex(&c.color) };
                let list = uses.entry(name_of(t)).or_default();
                match list.iter_mut().find(|(m, _)| *m == mine) {
                    Some((_, w)) => *w += c.area + 0.0001,
                    None => list.push((mine, c.area + 0.0001)),
                }
            }
        }
        let mut placeholder: BTreeMap<(String, String), String> = BTreeMap::new();
        for (name, mut list) in uses {
            list.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
            for (k, (mine, w)) in list.into_iter().enumerate() {
                let key = if k == 0 { name.clone() } else { format!("{name}.{}", k + 1) };
                let ph = if k == 0 && name == "accent" { ACCENT_SLOT.to_string() } else { format!("look.{key}") };
                if k == 0 && name == "accent" {
                    accent = Some((mine.clone(), w));
                } else {
                    own.insert(key, (mine.clone(), w));
                }
                placeholder.insert((name.clone(), mine), ph);
            }
        }
        for c in &p.colors {
            for s in &c.sites {
                let Some(t) = token(c.role, s.kind, s.big) else { continue };
                let mine = if translucent(t) { c.color.clone() } else { opaque_hex(&c.color) };
                let ph = &placeholder[&(name_of(t), mine)];
                let value = if translucent(t) { format!("{{{{{ph}}}}}") } else { format!("{{{{{ph}}}}}{}", alpha_suffix(&c.color)) };
                if let Some(v) = scene.pointer_mut(&s.place) {
                    *v = Value::String(value);
                }
            }
        }
        // An accent only shown as text still is the accent.
        if accent.is_none() {
            accent = p.colors.iter().find(|c| c.role == Role::Accent).map(|c| (opaque_hex(&c.color), 0.0));
        }
        if let Some((a, _)) = &accent {
            own.insert("accent".into(), (a.clone(), 0.0));
            slots.push(Slot {
                id: ACCENT_SLOT.into(),
                label: "Accent color".into(),
                kind: SlotKind::Color,
                example: Value::String(a.clone()),
                hint: "Left empty: the video's own accent.".into(),
                max: None,
                min: None,
                required: true,
                spoken: false,
                full_width: false,
            });
        }
    }
    slots.push(Slot {
        id: "narration".into(),
        label: "Spoken line".into(),
        kind: SlotKind::Text,
        example: Value::String(String::new()),
        hint: "Optional. Left empty, the scene has no narration.".into(),
        max: Some(spoken_max(p.duration_ms)),
        min: None,
        required: false,
        spoken: true,
        full_width: false,
    });
    scene["narration"] = json!({"voice": null, "text": "{{narration}}"});
    scene["id"] = Value::String(id.to_string());
    let description = format!(
        "{} {}",
        if p.master.is_some() { "Saved from a scene master's scene." } else { "Saved from one of your videos." },
        if p.adapt { "Its colours follow the video it joins." } else { "It keeps its own colours wherever it goes." }
    );
    let meta = SceneTemplateMeta {
        schema: scene_template::SCHEMA.into(),
        id: id.to_string(),
        name: p.name.clone(),
        summary: p.summary.clone(),
        description,
        category: CATEGORY.into(),
        formats: vec![p.format],
        look: p.own.look,
        poster_ms: None,
        slots,
        own_colors: p.adapt.then(|| own.into_iter().map(|(k, (v, _))| (k, v)).collect()),
        fixed_colors: !p.adapt,
    };
    (meta, scene)
}

fn spoken_max(ms: u64) -> f64 {
    ((ms as f64 / 1000.0 * 15.0 / 10.0).ceil() * 10.0).clamp(60.0, 400.0)
}

/// A free folder (and id) for a scene called `name` in `root`: `my-<name>`.
pub fn free_id(root: &Path, name: &str) -> String {
    let mut s = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c.to_ascii_lowercase());
        } else if !s.ends_with('-') && !s.is_empty() {
            s.push('-');
        }
    }
    let s: String = s.trim_end_matches('-').chars().take(32).collect();
    let base = format!("{ID_PREFIX}{}", if s.trim_end_matches('-').is_empty() { "scene" } else { s.trim_end_matches('-') });
    let mut id = base.clone();
    let mut k = 2;
    while root.join(&id).exists() {
        id = format!("{base}-{k}");
        k += 1;
    }
    id
}

fn fnv(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// What saving made.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedScene {
    pub id: String,
    pub dir: String,
    pub name: String,
    pub fields: usize,
    pub files: usize,
    pub adapt: bool,
}

/// Saves the proposal (with `choices`) as a scene of `root` (a new folder there): the scene's
/// files from `project` copied under `assets/scene-library/<id>/` (named by their content, so two
/// scenes never share a name for different pictures). The picture and preview are the caller's.
pub fn save(p: &SceneProposal, timeline: &Value, project: &Path, root: &Path) -> Result<(SceneTemplate, SavedScene), String> {
    // Never saved with a difference: inserted back into its video, it must be the same scene.
    let diff = round_trip(timeline, p);
    if !diff.is_empty() {
        return Err(format!(
            "{} Change the role of that colour, or keep the scene's own colours.",
            round_trip_reason(&diff)
        ));
    }
    let id = free_id(root, &p.name);
    let (mut meta, mut scene) = build(p, &id);
    // Files: by the project's paths (read before they became fields), copied into the scene's
    // own place.
    let mut copies: Vec<(PathBuf, String)> = Vec::new();
    let mut moved: BTreeMap<String, String> = BTreeMap::new();
    let mut source = json!({"scenes": [p.scene.clone()]});
    vimmer_dsl::media_ref::for_each_media_ref_json(&mut source, &mut |_, r| {
        if r.is_empty() || r.contains("://") || r.starts_with("data:") || r.starts_with("asset:") || r.contains("{{") || moved.contains_key(r.as_str()) {
            return;
        }
        let on_disk = if Path::new(r.as_str()).is_absolute() { PathBuf::from(r.as_str()) } else { project.join(r.as_str()) };
        let Ok(bytes) = fs::read(&on_disk) else { return };
        let name = on_disk.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
        let clean: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c.to_ascii_lowercase() } else { '-' }).take(40).collect();
        let ext = on_disk.extension().map(|e| format!(".{}", e.to_string_lossy().to_lowercase())).unwrap_or_default();
        let to = format!("assets/scene-library/{id}/{clean}-{:08x}{ext}", fnv(&bytes) as u32);
        moved.insert(r.clone(), to.clone());
        if !copies.iter().any(|(_, t)| *t == to) {
            copies.push((on_disk, to));
        }
    });
    let mut wrapper = json!({"scenes": [scene]});
    vimmer_dsl::media_ref::for_each_media_ref_json(&mut wrapper, &mut |_, r| {
        if let Some(to) = moved.get(r.as_str()) {
            *r = to.clone();
        }
    });
    scene = wrapper["scenes"][0].take();
    for s in meta.slots.iter_mut().filter(|s| matches!(s.kind, SlotKind::Image | SlotKind::Video)) {
        if let Some(to) = s.example.as_str().and_then(|e| moved.get(e)) {
            s.example = Value::String(to.clone());
        }
    }
    // A picture field whose file is not here cannot be a field (its example must be its own file).
    let missing: Vec<String> = meta.slots.iter().filter(|s| matches!(s.kind, SlotKind::Image | SlotKind::Video) && !s.example.as_str().is_some_and(|e| e.starts_with("assets/scene-library/"))).map(|s| s.id.clone()).collect();
    if !missing.is_empty() {
        return Err(format!("A picture or clip of the scene is missing from the project ({}); put it back or replace it, then save.", missing.join(", ")));
    }
    if !root.exists() {
        fs::create_dir_all(root).map_err(|e| format!("cannot make {}: {e}", root.display()))?;
    }
    meta.formats = vec![p.format];
    let dir = root.join(&id);
    let tmp = root.join(format!(".saving-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let written = (|| -> Result<(), String> {
        fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
        for (from, to) in &copies {
            let target = tmp.join(to);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            fs::copy(from, &target).map_err(|e| format!("cannot copy {}: {e}", from.display()))?;
        }
        fs::write(tmp.join(META_FILE), serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())? + "\n").map_err(|e| e.to_string())?;
        fs::write(tmp.join(p.format.scene_file()), serde_json::to_string_pretty(&scene).map_err(|e| e.to_string())? + "\n").map_err(|e| e.to_string())?;
        // It must be a valid library scene before it shows in the picker.
        scene_template::load(&tmp).map_err(|e| format!("The scene could not be made into a library scene: {e}"))?;
        fs::rename(&tmp, &dir).map_err(|e| format!("cannot write {}: {e}", dir.display()))
    })();
    if let Err(e) = written {
        let _ = fs::remove_dir_all(&tmp);
        return Err(e);
    }
    let t = scene_template::load(&dir).map_err(|e| e.to_string())?;
    let saved = SavedScene {
        id: id.clone(),
        dir: dir.display().to_string(),
        name: t.meta.name.clone(),
        fields: t.meta.slots.iter().filter(|s| !s.spoken && s.kind != SlotKind::Color).count(),
        files: copies.len(),
        adapt: p.adapt,
    };
    Ok((t, saved))
}

/// Reads a project folder (or a lone timeline file): its timeline with files by path, its folder
/// and its name.
pub fn read_project(path: &Path) -> Result<(Value, PathBuf, ProjectInfo), String> {
    let (dir, file) = if path.is_dir() { (path.to_path_buf(), path.join("timeline.json")) } else { (path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).to_path_buf(), path.to_path_buf()) };
    let raw = fs::read_to_string(&file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    let tl: Value = serde_json::from_str(&raw).map_err(|e| format!("{} is not a timeline: {e}", file.display()))?;
    let name = fs::read_to_string(dir.join("project.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| v["name"].as_str().map(str::to_string)).unwrap_or_default();
    Ok((with_paths(tl, &dir), dir, ProjectInfo { name }))
}

/// A timeline of the project in `dir` with its files by path (media ids resolved).
pub fn with_paths(mut tl: Value, dir: &Path) -> Value {
    let index = match vimmer_media::read_manifest(dir) {
        vimmer_media::ManifestRead::Read(m) => Some(m.index(None)),
        _ => None,
    };
    vimmer_dsl::media_ref::json_ids_to_paths(&mut tl, index.as_ref());
    tl
}

// ---------------------------------------------------------------------------------------------
// Checking a saved scene

/// What [`verify`] found.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Verification {
    /// Where the scene inserted back into its video (with its examples) differs from the
    /// original (empty: the same, apart from its id).
    pub round_trip: Vec<String>,
    /// What goes wrong in a video of the opposite look (empty: nothing).
    pub adaptation: Vec<String>,
    /// The scene's colours there, for a look at them.
    pub adapted: Value,
}

/// Colour strings as lowercase `#rrggbb[aa]`, layer colours the brand would give written out.
fn normalized(scene: &Value, timeline: &Value) -> Value {
    let mut s = scene.clone();
    for l in s["layers"].as_array_mut().into_iter().flatten() {
        explicit_colors(l, timeline);
        let mut places = Vec::new();
        color_places(l, "", &mut places);
        for (p, c) in places {
            if let Some(v) = l.pointer_mut(&p) {
                *v = Value::String(normalize_hex(&c));
            }
        }
    }
    s
}

/// Checks the saved scene `t` against scene `scene_id` of `timeline` (files by path, from
/// `project`): inserted back after it with its examples (and the scene's own narration), it must
/// give the same scene; inserted into a video of the opposite look, every text must read, the old
/// background must be gone (unless it keeps its colours) and the colours it keeps must be kept.
/// `work` is a scratch folder.
pub fn verify(timeline: &Value, project: &Path, scene_id: &str, t: &SceneTemplate, work: &Path) -> Result<Verification, String> {
    let prepared = prepare(timeline, scene_id)?;
    // As the editor keeps it: every scene derived (a scene inserted takes its neighbour's colours).
    let mut derived = timeline.clone();
    if derived.get("components").is_some_and(|c| !c.is_null()) {
        vimmer_dsl::components::materialize(&mut derived).map_err(|e| e.iter().map(|x| x.message.clone()).collect::<Vec<_>>().join("; "))?;
    }
    let timeline = &derived;
    let format = Format::of(timeline);
    let (w, h) = format.resolution();
    let aspect = f64::from(w) / f64::from(h);
    let mut v = Verification::default();
    fs::create_dir_all(work).map_err(|e| e.to_string())?;
    t.copy_assets(work).map_err(|e| e.to_string())?;
    // The round trip.
    let mut values = Map::new();
    if let Some(n) = &prepared.narration {
        values.insert("narration".into(), Value::String(n.clone()));
    }
    let filled = t.fill_into(timeline, Some(prepared.index), &values).map_err(|e| e.to_string())?;
    let mut back = timeline.clone();
    scene_template::insert(&mut back, Some(prepared.index), filled.scene.clone());
    let a = template_save::comparable(timeline, project)?;
    let b = template_save::comparable(&back, work)?;
    let mut x = normalized(&a["scenes"][prepared.index], timeline);
    let mut y = normalized(&b["scenes"][prepared.index + 1], timeline);
    for s in [&mut x, &mut y] {
        if let Some(o) = s.as_object_mut() {
            for k in ["id", "master", "audio", "avatar", "avatar_clip", "auto_subtitles"] {
                o.remove(k);
            }
            if let Some(n) = o.get_mut("narration").and_then(Value::as_object_mut) {
                n.remove("voice");
            }
            if o.get("narration").is_some_and(|n| n["text"].as_str().is_none_or(|t| t.trim().is_empty())) {
                o.remove("narration");
            }
        }
    }
    // What was left out on purpose: a layer along the whole video, which in this video the
    // inserted scene gets again from the video itself, where it now is.
    for s in [&mut x, &mut y] {
        if let Some(layers) = s["layers"].as_array_mut() {
            layers.retain(|l| !l["id"].as_str().is_some_and(|id| prepared.dropped.iter().any(|d| d == id)));
        }
    }
    // A scene's text that the narration only repeats: the narration says it in the original.
    if x.get("narration").is_some() && x["narration"]["text"].is_null() {
        x["narration"]["text"] = Value::String(prepared.narration.clone().unwrap_or_default());
    }
    if let Some(id) = &prepared.added_background {
        // The background it was given shows the frame's colour, which the original showed.
        let frame = brand_color(timeline, "background").unwrap_or_else(|| DEFAULT_FRAME_BG.into());
        let layers = y["layers"].as_array_mut().ok_or("no layers")?;
        match layers.iter().position(|l| l["id"] == id.as_str()) {
            Some(k) if normalize_hex(layers[k]["fill"].as_str().unwrap_or("")) == normalize_hex(&frame) => {
                layers.remove(k);
            }
            Some(k) => v.round_trip.push(format!("its background is {} where the original showed {frame}", layers[k]["fill"])),
            None => v.round_trip.push("its background layer is missing".into()),
        }
    }
    v.round_trip.extend(template_save::differences(&x, &y));
    // The opposite look.
    let own = t.meta.look;
    let accent = t.slot(ACCENT_SLOT).and_then(|s| s.example.as_str().map(str::to_string));
    let look = contrast_look(own, accent.as_deref());
    let host = contrast_video(format, &look);
    let there = t.fill_into(&host, Some(0), &Map::new()).map_err(|e| e.to_string())?.scene;
    v.adapted = there.clone();
    let before: BTreeSet<String> = unreadable(&prepared.scene, aspect, &opaque_hex(&prepared.scene_bg())).into_iter().map(|u| u.place).collect();
    for u in unreadable(&there, aspect, &look.bg) {
        if !before.contains(&u.place) {
            v.adaptation.push(format!("“{}” ({}) reads at {:.2}:1 on the {} look; it needs {}:1", u.text, u.layer, u.contrast, if look.look == LookName::Light { "light" } else { "dark" }, u.needs));
        }
    }
    let template_scene = &t.scenes[&format];
    if !t.meta.fixed_colors {
        let old = opaque_hex(&prepared.scene_bg());
        if drawn_background(&there).is_some_and(|b| opaque_hex(&b) == old) && old != opaque_hex(&look.bg) {
            v.adaptation.push(format!("it keeps its old background {old}"));
        }
    }
    // Colours kept as they are stay so.
    let mut places = Vec::new();
    for (k, l) in template_scene["layers"].as_array().into_iter().flatten().enumerate() {
        let mut p = Vec::new();
        color_places(l, "", &mut p);
        places.extend(p.into_iter().map(|(p, c)| (format!("/layers/{k}{p}"), c)));
    }
    for (p, c) in places {
        // The text-less layers dropped when empty shift nothing here: examples fill every text.
        let got = there.pointer(&p).and_then(Value::as_str).map(normalize_hex);
        if got.as_deref() != Some(normalize_hex(&c).as_str()) {
            v.adaptation.push(format!("the colour {c} kept at {p} became {}", got.unwrap_or_else(|| "nothing".into())));
        }
    }
    Ok(v)
}

impl Prepared {
    /// The background the scene shows (drawn, or the one added).
    pub fn scene_bg(&self) -> String {
        drawn_background(&self.scene).unwrap_or_else(|| DEFAULT_FRAME_BG.into())
    }
}

// ---------------------------------------------------------------------------------------------
// The user's scenes

/// The scenes in a user scenes folder, by name, and the folders there that are not usable (with
/// the reason). Hidden folders (a save in progress) are skipped.
pub fn list_user(root: &Path) -> (Vec<SceneTemplate>, Vec<Broken>) {
    let mut found = Vec::new();
    let mut broken = Vec::new();
    let Ok(entries) = fs::read_dir(root) else { return (found, broken) };
    let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    dirs.sort();
    for dir in dirs {
        let folder = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if folder.starts_with('.') {
            continue;
        }
        if !folder.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
            broken.push(Broken { folder, why: "Its folder name must be lowercase letters, digits and “-” only.".into() });
            continue;
        }
        if !dir.join(META_FILE).is_file() {
            broken.push(Broken { folder, why: format!("It has no {META_FILE}, so it is not a scene folder.") });
            continue;
        }
        match scene_template::load(&dir) {
            Ok(t) if t.meta.id != folder => broken.push(Broken { folder, why: format!("Its id is “{}”; it must be the folder's name.", t.meta.id) }),
            Ok(t) => found.push(t),
            Err(e) => broken.push(Broken { folder, why: e.to_string() }),
        }
    }
    found.sort_by(|a, b| a.meta.name.to_lowercase().cmp(&b.meta.name.to_lowercase()));
    (found, broken)
}

/// Renames the user scene in `dir` (its name; the folder stays).
pub fn rename_user(dir: &Path, name: &str) -> Result<SceneTemplate, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("A scene needs a name.".into());
    }
    let mut t = scene_template::load(dir).map_err(|e| e.to_string())?;
    t.meta.name = name.chars().take(MAX_NAME).collect();
    let text = serde_json::to_string_pretty(&t.meta).map_err(|e| e.to_string())? + "\n";
    let tmp = dir.join(".scene-template.json.tmp");
    fs::write(&tmp, text).map_err(|e| e.to_string())?;
    fs::rename(&tmp, dir.join(META_FILE)).map_err(|e| e.to_string())?;
    Ok(t)
}

#[cfg(test)]
#[path = "scene_save_tests.rs"]
mod tests;
