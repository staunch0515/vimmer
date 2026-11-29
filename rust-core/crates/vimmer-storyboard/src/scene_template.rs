//! Scene templates: one ready-made scene with named places to fill, inserted into a video that is
//! being edited (the editor's scene library behind "+ Scene").
//!
//! A scene template is a folder, like a video template ([`crate::template`]), and uses the same
//! slots, limits and filling:
//!
//! ```text
//! <id>/scene-template.json   name, summary, description, category, formats, look, slots
//!      landscape.json        the scene for 16:9 videos, with `{{slot_id}}` and `{{look.*}}` placeholders
//!      portrait.json         the scene for 9:16 videos
//!      assets/scene-library/<id>/...   its own files (copied into the project on insert)
//!      thumb-<format>.jpg, preview-<format>.mp4   the picker's picture and preview, per format
//! ```
//!
//! What a scene template does that a video template never had to:
//!
//! - **Formats.** One scene file per format it supports (`formats`), not one definition for both:
//!   16:9 and 9:16 want different layouts (side by side vs stacked, a square is a different
//!   fraction of each frame), and the generator keeps both consistent. A template is offered only
//!   for the formats it has a file for.
//! - **Fitting the video it joins** ([`fit`]). Colors are not written into the scene: it names
//!   `{{look.bg}}`, `{{look.ink}}`, `{{look.soft}}`, … and they are chosen when it is inserted.
//!   The background is the one of the scene it follows (else the next one, then outwards); a scene
//!   that draws no background shows the brand background or the default frame color; photo and
//!   video scenes say nothing. Its lightness picks the dark or the light palette for the rest, with
//!   the brand's text colors where they read on it. When nothing in the video says, the template's
//!   own `look`. The accent (`accent_color` slot, when the user leaves it blank) is the brand's
//!   primary color, else the accent the video already uses most, else the template's example.
//!   Fonts are never named: headings use the brand's heading font (`"font": "heading"`).
//! - **Ids.** The scene gets the template's id, made free in the timeline (`quote`, `quote-2`, …).
//!   Layer ids are scoped to their scene, so a new scene's layers cannot collide with any other's.
//! - **Length and narration.** `duration_ms` in the scene file is its default length. A spoken
//!   slot is optional and empty by default: left empty, the scene has no narration; given, the
//!   scene is stretched to the speech like any narrated scene. A text layer whose optional text is
//!   left empty is left out.
//! - **Assets.** A template's files live under `assets/scene-library/<id>/`, a place no project
//!   template and no import uses, and are copied into the project on insert, never over a file
//!   that is already there (the same placeholder from an earlier insert).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use vimmer_dsl::brand::{contrast_ratio, parse_hex};
use vimmer_dsl::VideoTimeline;

use crate::template::{self, Slot, SlotKind, TemplateError, Unknown, MAX_SUMMARY};

pub const SCHEMA: &str = "vimmer-scene-template/1";
pub const META_FILE: &str = "scene-template.json";
/// The slot whose blank value is the video's accent.
pub const ACCENT_SLOT: &str = "accent_color";
/// The scene lengths a template may default to.
pub const MIN_DURATION_MS: u64 = 2000;
pub const MAX_DURATION_MS: u64 = 15000;
/// What the frame shows behind a scene that draws nothing (vimmer-dsl `brand.rs`).
pub const DEFAULT_FRAME_BG: &str = "#09090b";
/// The categories in the order the picker shows them; a template may name another (shown last).
pub const CATEGORIES: [&str; 7] = [
    "Titles",
    "Text",
    "Lists and steps",
    "Numbers and charts",
    "Pictures",
    "People",
    "Endings",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    Landscape,
    Portrait,
}

impl Format {
    pub const ALL: [Format; 2] = [Format::Landscape, Format::Portrait];
    pub fn name(self) -> &'static str {
        match self {
            Format::Landscape => "landscape",
            Format::Portrait => "portrait",
        }
    }
    pub fn resolution(self) -> (u32, u32) {
        match self {
            Format::Landscape => (1920, 1080),
            Format::Portrait => (1080, 1920),
        }
    }
    /// The format of a timeline (portrait when it is taller than wide).
    pub fn of(timeline: &Value) -> Format {
        let r = &timeline["resolution"];
        if r["height"].as_u64().unwrap_or(0) > r["width"].as_u64().unwrap_or(1) {
            Format::Portrait
        } else {
            Format::Landscape
        }
    }
    pub fn scene_file(self) -> String {
        format!("{}.json", self.name())
    }
    pub fn thumb_file(self) -> String {
        format!("thumb-{}.jpg", self.name())
    }
    pub fn preview_file(self) -> String {
        format!("preview-{}.mp4", self.name())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LookName {
    Dark,
    Light,
}

/// The colors a scene template names as `{{look.<name>}}`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Palette {
    /// The background.
    pub bg: String,
    /// Main text.
    pub ink: String,
    /// Secondary text.
    pub soft: String,
    /// Small print, rules and quiet marks.
    pub faint: String,
    /// A card or panel on the background (translucent).
    pub surface: String,
    /// The edge of a card, dividers.
    pub edge: String,
    /// Text drawn on the accent color (a button's label): white or near-black, whichever reads.
    pub on_accent: String,
    /// The accent for small text: the accent itself when it reads on the background and on a
    /// card (4.5:1), else the accent lightened (dark look) or darkened (light look) until it does.
    pub accent_text: String,
    /// The same for large text (3:1).
    pub accent_big: String,
}

/// The placeholder names a scene may use besides its slots.
pub const LOOK_TOKENS: [&str; 9] = [
    "look.bg",
    "look.ink",
    "look.soft",
    "look.faint",
    "look.surface",
    "look.edge",
    "look.on_accent",
    "look.accent_text",
    "look.accent_big",
];

impl LookName {
    /// The built-in palette of a look (the background may be replaced by the video's own).
    pub fn palette(self) -> Palette {
        match self {
            LookName::Dark => Palette {
                bg: "#0b0b12".into(),
                ink: "#fafafa".into(),
                soft: "#d4d4d8".into(),
                faint: "#a1a1aa".into(),
                surface: "#ffffff0f".into(),
                edge: "#ffffff26".into(),
                on_accent: "#ffffff".into(),
                accent_text: "#a5b4fc".into(),
                accent_big: "#a5b4fc".into(),
            },
            LookName::Light => Palette {
                bg: "#f4efe6".into(),
                ink: "#161412".into(),
                soft: "#4f4943".into(),
                faint: "#6b635b".into(),
                surface: "#ffffffb8".into(),
                edge: "#1614121f".into(),
                on_accent: "#ffffff".into(),
                accent_text: "#4338ca".into(),
                accent_big: "#4338ca".into(),
            },
        }
    }
    /// The look a background asks for: dark when white text reads better on it than black.
    pub fn for_background(bg: [u8; 3]) -> LookName {
        if contrast_ratio([255, 255, 255], bg) >= contrast_ratio([0, 0, 0], bg) {
            LookName::Dark
        } else {
            LookName::Light
        }
    }
}

fn rgb(hex: &str) -> Option<[u8; 3]> {
    parse_hex(hex).map(|c| [c[0], c[1], c[2]])
}

/// `scene-template.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneTemplateMeta {
    pub schema: String,
    pub id: String,
    pub name: String,
    /// One line for the card (at most [`MAX_SUMMARY`] characters).
    pub summary: String,
    pub description: String,
    /// The picker's group ([`CATEGORIES`], or a new one).
    pub category: String,
    /// The formats it has a scene file for, in the order it prefers.
    pub formats: Vec<Format>,
    /// Its own look, used when nothing in the video says (and for its previews).
    pub look: LookName,
    /// The moment of the scene the picture shows. Absent: two thirds of the scene.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster_ms: Option<u64>,
    pub slots: Vec<Slot>,
    /// A scene the user saved ([`crate::scene_save`]): its own colours by palette name (`bg`,
    /// `ink`, `soft`, `faint`, `surface`, `edge`, `on_accent`, `accent_text`, `accent_big`).
    /// In a video of the same look (dark or light) they are used where they still read, so the
    /// scene looks as it was made; in a video of the other look the palette's own apply. Built-in
    /// scenes have none, and fill as they always did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_colors: Option<BTreeMap<String, String>>,
    /// The scene keeps its colours as made: it names no look colour and does not adapt (the
    /// picker says so).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fixed_colors: bool,
}

/// A scene template read from its folder.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneTemplate {
    pub dir: PathBuf,
    pub meta: SceneTemplateMeta,
    /// Each format's scene as written, placeholders and all.
    pub scenes: BTreeMap<Format, Value>,
}

/// What the inserted scene takes from the video ([`fit`]).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fit {
    /// The background the new scene uses, when the video says (else the template's own).
    pub bg: Option<String>,
    /// Where the background came from: the scene id it was taken from, `brand`, or `frame`
    /// (the default color behind a scene that draws nothing).
    pub bg_from: Option<String>,
    /// The brand's text colors, when it has them.
    pub ink: Option<String>,
    pub soft: Option<String>,
    /// The accent: the brand's primary color, else the accent the video uses most.
    pub accent: Option<String>,
    /// `brand` or `video` (absent: the template's own example).
    pub accent_from: Option<String>,
    /// Every colour the video's layers already use (`#rrggbb`): a saved scene whose own accent is
    /// one of them keeps it when its accent is left blank ([`SceneTemplateMeta::own_colors`]).
    #[serde(skip)]
    pub used: Vec<String>,
}

impl Fit {
    /// Nothing to fit (a timeline-less preview): every template shows its own look.
    pub fn none() -> Fit {
        Fit {
            bg: None,
            bg_from: None,
            ink: None,
            soft: None,
            accent: None,
            accent_from: None,
            used: Vec::new(),
        }
    }

    /// The look and palette a template gets in this video.
    pub fn palette(&self, own: LookName, accent: &str) -> (LookName, Palette) {
        let bg = self.bg.as_deref().and_then(rgb);
        let look = bg.map_or(own, LookName::for_background);
        let mut p = look.palette();
        if let (Some(hex), Some(bg_rgb)) = (&self.bg, bg) {
            p.bg = hex.clone();
            // The brand's own text colors, where they read on this background.
            let reads = |c: &Option<String>, min: f64| {
                c.as_deref()
                    .and_then(rgb)
                    .is_some_and(|c| contrast_ratio(c, bg_rgb) >= min)
            };
            if reads(&self.ink, 4.5) {
                p.ink = self.ink.clone().expect("checked");
            }
            if reads(&self.soft, 4.5) {
                p.soft = self.soft.clone().expect("checked");
            }
        }
        if let Some(a) = rgb(accent) {
            // White unless it fails even for large bold text (3:1).
            p.on_accent = if contrast_ratio([255, 255, 255], a) >= 3.0 {
                "#ffffff".into()
            } else {
                "#161412".into()
            };
            // Accent text reads on the background and on a card over it.
            let under = rgb(&p.bg).unwrap_or([0, 0, 0]);
            let card = parse_hex(&p.surface).map_or(under, |c| vimmer_dsl::brand::over(c, under));
            let toward = if look == LookName::Dark {
                [255, 255, 255]
            } else {
                [0, 0, 0]
            };
            p.accent_text = readable(a, &[under, card], toward, 4.5);
            p.accent_big = readable(a, &[under, card], toward, 3.0);
        }
        (look, p)
    }
}

/// `color` itself when it has at least `min` contrast on every one of `on`, else `color` mixed
/// toward `toward` in small steps until it has.
pub fn readable(color: [u8; 3], on: &[[u8; 3]], toward: [u8; 3], min: f64) -> String {
    let hex = |c: [u8; 3]| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
    for step in 0..=20 {
        let t = f64::from(step) / 20.0;
        let c = [0, 1, 2]
            .map(|i| (f64::from(color[i]) * (1.0 - t) + f64::from(toward[i]) * t).round() as u8);
        if on.iter().all(|b| contrast_ratio(c, *b) >= min) {
            return hex(c);
        }
    }
    hex(toward)
}

/// `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa` as lowercase `#rrggbb` / `#rrggbbaa` (an opaque
/// alpha dropped); anything else as it is.
pub fn normalize_hex(hex: &str) -> String {
    match parse_hex(hex) {
        Some([r, g, b, 255]) => format!("#{r:02x}{g:02x}{b:02x}"),
        Some([r, g, b, a]) => format!("#{r:02x}{g:02x}{b:02x}{a:02x}"),
        None => hex.to_string(),
    }
}

/// The opaque part of a colour (`#rrggbb`).
pub fn opaque_hex(hex: &str) -> String {
    match parse_hex(hex) {
        Some([r, g, b, _]) => format!("#{r:02x}{g:02x}{b:02x}"),
        None => hex.to_string(),
    }
}

/// The palette a scene of look `own` gets with `fit` and `accent`: [`Fit::palette`], and for a
/// scene the user saved (`own_colors`), its own colours where the video's look is its own and
/// they still read (text 3:1 on the background, the label on the accent 3:1, the accent's text
/// colours only while the accent is its own). Every colour comes out as `#rrggbb` (`surface` and
/// `edge` keep their alpha), so a saved scene may add an alpha to any of them.
pub fn fitted_palette(own: LookName, own_colors: Option<&BTreeMap<String, String>>, fit: &Fit, accent: &str) -> (LookName, Palette) {
    let Some(mine) = own_colors else {
        return fit.palette(own, accent);
    };
    // A video with nothing to match (only pictures): the scene's own background.
    let fit = match (&fit.bg, mine.get("bg")) {
        (None, Some(bg)) => Fit { bg: Some(bg.clone()), ink: None, soft: None, ..fit.clone() },
        _ => fit.clone(),
    };
    let (look, mut p) = fit.palette(own, accent);
    let bg = rgb(&p.bg).unwrap_or([0, 0, 0]);
    // On the very background the scene was made on, its own colours stand as they were made.
    let same_bg = mine.get("bg").is_some_and(|b| opaque_hex(b) == opaque_hex(&p.bg));
    let reads = |c: &str, on: [u8; 3]| same_bg || rgb(c).is_some_and(|c| contrast_ratio(c, on) >= 3.0);
    if look == own {
        for (key, slot) in [("ink", &mut p.ink), ("soft", &mut p.soft)] {
            if let Some(c) = mine.get(key).filter(|c| reads(c, bg)) {
                *slot = c.clone();
            }
        }
        // A saved scene's `faint` is a quiet shape colour, not text.
        if let Some(c) = mine.get("faint").filter(|c| parse_hex(c).is_some()) {
            p.faint = c.clone();
        }
        for (key, slot) in [("surface", &mut p.surface), ("edge", &mut p.edge)] {
            if let Some(c) = mine.get(key).filter(|c| parse_hex(c).is_some()) {
                *slot = c.clone();
            }
        }
        if mine.get("accent").is_some_and(|a| opaque_hex(a) == opaque_hex(accent)) {
            for (key, slot) in [("accent_text", &mut p.accent_text), ("accent_big", &mut p.accent_big)] {
                if let Some(c) = mine.get(key).filter(|c| reads(c, bg)) {
                    *slot = c.clone();
                }
            }
        }
    }
    if let (Some(c), Some(a)) = (mine.get("on_accent"), rgb(accent)) {
        if reads(c, a) {
            p.on_accent = c.clone();
        }
    }
    for c in [&mut p.bg, &mut p.ink, &mut p.soft, &mut p.faint, &mut p.on_accent, &mut p.accent_text, &mut p.accent_big] {
        *c = opaque_hex(c);
    }
    for c in [&mut p.surface, &mut p.edge] {
        *c = normalize_hex(c);
    }
    (look, p)
}

fn hsl_of(c: [u8; 3]) -> (f64, f64, f64) {
    let [r, g, b] = c.map(|v| f64::from(v) / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    if max == min {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r { ((g - b) / d).rem_euclid(6.0) } else if max == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 } * 60.0;
    (h, s, l)
}

fn rgb_of(h: f64, s: f64, l: f64) -> [u8; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0).floor() as i64 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r, g, b].map(|v| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8)
}

/// Another colour of a role: `base` (the role's colour in this video, seen over `bg`) moved in
/// lightness as much as the scene's own colour `own` differs from the role's main own colour
/// `main` (the other way round when `flip`: a lighter card on a dark scene is a darker one on a
/// light video), so two colours that shared a role stay apart.
pub fn variant_of(base: &str, bg: [u8; 3], own: &str, main: &str, flip: bool) -> String {
    let b = parse_hex(base).map_or(bg, |c| vimmer_dsl::brand::over(c, bg));
    let l = |c: &str| rgb(c).map_or(0.0, |c| hsl_of(c).2);
    let d = (l(own) - l(main)) * if flip { -1.0 } else { 1.0 };
    let (h, s, lb) = hsl_of(b);
    let c = rgb_of(h, s, (lb + d).clamp(0.0, 1.0));
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// The other colours of a role a saved scene has (`own_colors` keys like `ink.2`, `surface.3`,
/// `accent.2`): its own colour where the video's look is its own (for text, where it reads 3:1),
/// else a variant of the role's colour here ([`variant_of`]); a text variant that would not read
/// is the role's colour itself. `#rrggbb`.
pub fn variant_colors(own: &BTreeMap<String, String>, own_look: LookName, look: LookName, p: &Palette, accent: &str) -> Vec<(String, String)> {
    let bg = rgb(&p.bg).unwrap_or([0, 0, 0]);
    let a = rgb(accent);
    let mut out = Vec::new();
    for (key, mine) in own.iter().filter(|(k, _)| k.contains('.')) {
        let name = key.split('.').next().unwrap_or("");
        let base = match name {
            "accent" => opaque_hex(accent),
            "ink" => p.ink.clone(),
            "soft" => p.soft.clone(),
            "faint" => p.faint.clone(),
            "surface" => p.surface.clone(),
            "edge" => p.edge.clone(),
            "on_accent" => p.on_accent.clone(),
            "accent_text" => p.accent_text.clone(),
            "accent_big" => p.accent_big.clone(),
            "bg" => p.bg.clone(),
            _ => continue,
        };
        let Some(main) = own.get(name) else { continue };
        let text = matches!(name, "ink" | "soft" | "on_accent" | "accent_text" | "accent_big");
        let against = if name == "on_accent" { a.unwrap_or(bg) } else { bg };
        let same_bg = own.get("bg").is_some_and(|b| opaque_hex(b) == opaque_hex(&p.bg));
        let reads = |c: &str| !text || rgb(c).is_some_and(|c| contrast_ratio(c, against) >= 3.0);
        let own_stands = |c: &str| same_bg || reads(c);
        let same = if name == "accent" { own.get("accent").is_some_and(|x| opaque_hex(x) == opaque_hex(accent)) } else { look == own_look && (!name.starts_with("accent_") || own.get("accent").is_some_and(|x| opaque_hex(x) == opaque_hex(accent))) };
        let value = if same && own_stands(mine) {
            if matches!(name, "surface" | "edge") { normalize_hex(mine) } else { opaque_hex(mine) }
        } else {
            let v = variant_of(&base, bg, mine, main, name != "accent" && look != own_look);
            if reads(&v) { v } else { opaque_hex(&base) }
        };
        out.push((key.clone(), value));
    }
    out
}

/// A full-frame, opaque background shape of a scene, if it draws one.
pub fn drawn_background(scene: &Value) -> Option<String> {
    let layers = scene["layers"].as_array()?;
    let full = |l: &Value| {
        let f = |k: &str, d: f64| l[k].as_f64().unwrap_or(d);
        f("x", 0.0) <= 0.01
            && f("y", 0.0) <= 0.01
            && f("width", 0.0) >= 0.99
            && f("height", 0.0) >= 0.99
            && l["anchor"].as_str().unwrap_or("top_left") != "center"
    };
    layers
        .iter()
        .filter(|l| {
            l["kind"] == "shape" && matches!(l["shape"].as_str(), None | Some("rect")) && full(l)
        })
        .filter(|l| {
            l["opacity"].as_f64().unwrap_or(1.0) >= 0.95
                && l["start_ms"].as_u64().unwrap_or(0) == 0
                && l["enter"].is_null()
        })
        .filter_map(|l| {
            l["fill"]
                .as_str()
                .filter(|c| parse_hex(c).is_some_and(|c| c[3] >= 242))
                .map(|c| (l["z"].as_f64().unwrap_or(0.0), c.to_string()))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, c)| c)
}

/// The background a viewer sees behind `scene`: a drawn one, else nothing known for a picture or
/// a clip (`None`), else what the frame shows (`brand_bg`, or the default).
fn scene_background(scene: &Value, brand_bg: Option<&str>) -> Option<(String, bool)> {
    if let Some(c) = drawn_background(scene) {
        return Some((c, true));
    }
    let has = |k: &str| !scene[k].is_null() && scene[k] != "";
    let full_picture = scene["layers"].as_array().is_some_and(|ls| {
        ls.iter().any(|l| {
            matches!(l["kind"].as_str(), Some("image" | "video"))
                && l["width"].as_f64().unwrap_or(0.0) >= 0.99
                && l["height"].as_f64().unwrap_or(0.0) >= 0.99
        })
    });
    if has("image") || has("video") || full_picture {
        return None;
    }
    Some((brand_bg.unwrap_or(DEFAULT_FRAME_BG).to_string(), false))
}

/// HSL saturation and lightness (0..=1).
fn sat_light(c: [u8; 3]) -> (f64, f64) {
    let [r, g, b] = c.map(|v| f64::from(v) / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    let s = if max == min {
        0.0
    } else {
        (max - min) / (1.0 - (2.0 * l - 1.0).abs())
    };
    (s, l)
}

/// The accent a video already uses: its most frequent clearly colored fill, stroke or text color
/// (layers at least half opaque, full-frame backgrounds and shapes covering a quarter of the frame
/// or more left out); ties go to the first seen.
pub fn video_accent(timeline: &Value) -> Option<String> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for scene in timeline["scenes"].as_array().into_iter().flatten() {
        for l in scene["layers"].as_array().into_iter().flatten() {
            // A card covering a quarter of the frame or more is a surface, not an accent.
            let big = l["kind"] == "shape" && l["width"].as_f64().unwrap_or(0.0) * l["height"].as_f64().unwrap_or(0.0) >= 0.25;
            if l["opacity"].as_f64().unwrap_or(1.0) < 0.5
                || drawn_background(&json!({"layers": [l]})).is_some()
                || big
            {
                continue;
            }
            for key in ["fill", "stroke", "color"] {
                let Some(hex) = l[key].as_str() else { continue };
                let Some(c) = parse_hex(hex) else { continue };
                let (s, light) = sat_light([c[0], c[1], c[2]]);
                if c[3] < 128 || s < 0.35 || !(0.2..=0.85).contains(&light) {
                    continue;
                }
                let key = hex.to_ascii_lowercase();
                let key = if key.len() == 9 {
                    key[..7].to_string()
                } else {
                    key
                };
                match counts.iter_mut().find(|(k, _)| *k == key) {
                    Some((_, n)) => *n += 1,
                    None => counts.push((key, 1)),
                }
            }
        }
    }
    // The first of the most frequent (max_by_key would keep the last).
    let best = counts.iter().map(|(_, n)| *n).max()?;
    counts.into_iter().find(|(_, n)| *n == best).map(|(k, _)| k)
}

/// What a scene inserted after scene `after` of `timeline` takes from the video (see the module
/// docs): the background of its neighbours, the brand's text colors, the accent.
pub fn fit(timeline: &Value, after: Option<usize>) -> Fit {
    let colors = &timeline["brand"]["colors"];
    let brand = |k: &str| {
        colors[k]
            .as_str()
            .filter(|c| parse_hex(c).is_some())
            .map(str::to_string)
    };
    let brand_bg = brand("background");
    let scenes = timeline["scenes"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    // The scene it follows, the one after it, then outwards.
    let mut order: Vec<usize> = Vec::new();
    if !scenes.is_empty() {
        let at = after.map_or(scenes.len() - 1, |a| a.min(scenes.len() - 1)) as i64;
        for d in 0..scenes.len() as i64 * 2 {
            let i = if d % 2 == 0 {
                at - d / 2
            } else {
                at + 1 + d / 2
            };
            if (0..scenes.len() as i64).contains(&i) && !order.contains(&(i as usize)) {
                order.push(i as usize);
            }
        }
    }
    let mut fit = Fit::none();
    for i in order {
        if let Some((bg, drawn)) = scene_background(&scenes[i], brand_bg.as_deref()) {
            fit.bg_from = Some(if drawn {
                scenes[i]["id"].as_str().unwrap_or("").to_string()
            } else if brand_bg.is_some() {
                "brand".into()
            } else {
                "frame".into()
            });
            fit.bg = Some(bg);
            break;
        }
    }
    if fit.bg.is_none() && brand_bg.is_some() {
        fit.bg = brand_bg;
        fit.bg_from = Some("brand".into());
    }
    for scene in scenes {
        for l in scene["layers"].as_array().into_iter().flatten() {
            for key in ["fill", "stroke", "color"] {
                if let Some(c) = l[key].as_str().filter(|c| parse_hex(c).is_some()).map(opaque_hex) {
                    if !fit.used.contains(&c) {
                        fit.used.push(c);
                    }
                }
            }
        }
    }
    fit.ink = brand("text");
    fit.soft = brand("muted_text");
    if let Some(p) = brand("primary") {
        fit.accent = Some(p);
        fit.accent_from = Some("brand".into());
    } else if let Some(a) = video_accent(timeline) {
        fit.accent = Some(a);
        fit.accent_from = Some("video".into());
    }
    fit
}

fn read_json(path: &Path) -> Result<Value, TemplateError> {
    let text = fs::read_to_string(path).map_err(|e| TemplateError::Read {
        path: path.display().to_string(),
        why: e.to_string(),
    })?;
    serde_json::from_str(&text).map_err(|e| TemplateError::Parse {
        path: path.display().to_string(),
        why: e.to_string(),
    })
}

/// Reads the scene template in `dir` and checks it ([`SceneTemplate::check`]).
pub fn load(dir: &Path) -> Result<SceneTemplate, TemplateError> {
    let meta_path = dir.join(META_FILE);
    let meta: SceneTemplateMeta =
        serde_json::from_value(read_json(&meta_path)?).map_err(|e| TemplateError::Parse {
            path: meta_path.display().to_string(),
            why: e.to_string(),
        })?;
    let mut scenes = BTreeMap::new();
    for f in &meta.formats {
        scenes.insert(*f, read_json(&dir.join(f.scene_file()))?);
    }
    let t = SceneTemplate {
        dir: dir.to_path_buf(),
        meta,
        scenes,
    };
    t.check()?;
    Ok(t)
}

/// The scene templates under `root` (one folder each), by category then name. A folder that is
/// not a valid scene template is left out and named in the second list with the reason.
pub fn list(root: &Path) -> (Vec<SceneTemplate>, Vec<String>) {
    let (mut found, mut skipped) = (Vec::new(), Vec::new());
    let Ok(entries) = fs::read_dir(root) else {
        return (found, skipped);
    };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join(META_FILE).is_file())
        .collect();
    dirs.sort();
    for dir in dirs {
        match load(&dir) {
            Ok(t) => found.push(t),
            Err(e) => skipped.push(e.to_string()),
        }
    }
    found.sort_by(|a, b| {
        (
            category_rank(&a.meta.category),
            &a.meta.category,
            &a.meta.name,
        )
            .cmp(&(
                category_rank(&b.meta.category),
                &b.meta.category,
                &b.meta.name,
            ))
    });
    (found, skipped)
}

/// Where a category goes in the picker: the known ones in order, others after them.
pub fn category_rank(category: &str) -> usize {
    CATEGORIES
        .iter()
        .position(|c| *c == category)
        .unwrap_or(CATEGORIES.len())
}

/// The scene ids of `timeline`.
fn scene_ids(timeline: &Value) -> Vec<String> {
    timeline["scenes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s["id"].as_str().map(str::to_string))
        .collect()
}

/// `base` itself when no scene has it, else `base-2`, `base-3`… (the editor's `uniqueId`).
pub fn free_id(timeline: &Value, base: &str) -> String {
    free_among(&scene_ids(timeline), base)
}

/// `base` when `taken` does not have it, else `base-2`, `base-3`…
fn free_among<S: AsRef<str>>(taken: &[S], base: &str) -> String {
    let taken: Vec<&str> = taken.iter().map(AsRef::as_ref).collect();
    if !taken.contains(&base) {
        return base.to_string();
    }
    let (stem, mut n) = match base.rsplit_once('-') {
        Some((stem, num)) if !num.starts_with('0') && num.parse::<u32>().is_ok() => {
            (stem.to_string(), num.parse::<u32>().unwrap() + 1)
        }
        _ => (base.to_string(), 2),
    };
    while taken.iter().any(|t| *t == format!("{stem}-{n}")) {
        n += 1;
    }
    format!("{stem}-{n}")
}

/// A scene master made from a scene template, and its first instance (see
/// [`SceneTemplate::fill_master`]).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FilledMaster {
    /// `{id, name, slots, scene}` for `components.scenes`.
    pub master: Value,
    /// `{id, master, values}`: the scene to insert (the editor derives the rest).
    pub scene: Value,
    pub look: LookName,
    pub accent: Option<String>,
}

/// A scene ready to insert, with what it took from the video.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Filled {
    pub scene: Value,
    pub format: Format,
    pub look: LookName,
    pub palette: Palette,
    /// The accent the scene got.
    pub accent: Option<String>,
}

impl SceneTemplate {
    fn invalid(&self, why: impl Into<String>) -> TemplateError {
        TemplateError::Invalid {
            id: self.meta.id.clone(),
            why: why.into(),
        }
    }

    pub fn supports(&self, format: Format) -> bool {
        self.scenes.contains_key(&format)
    }

    pub fn slot(&self, id: &str) -> Option<&Slot> {
        self.meta.slots.iter().find(|s| s.id == id)
    }

    /// The scene's default length in a format.
    pub fn duration_ms(&self, format: Format) -> u64 {
        self.scenes
            .get(&format)
            .and_then(|s| s["duration_ms"].as_u64())
            .unwrap_or(0)
    }

    pub fn poster_ms(&self, format: Format) -> u64 {
        self.meta
            .poster_ms
            .unwrap_or(self.duration_ms(format) * 2 / 3)
    }

    pub fn thumb(&self, format: Format) -> Option<PathBuf> {
        Some(self.dir.join(format.thumb_file())).filter(|p| p.is_file())
    }

    pub fn preview(&self, format: Format) -> Option<PathBuf> {
        Some(self.dir.join(format.preview_file())).filter(|p| p.is_file())
    }

    /// Its own files, relative to its folder (all under `assets/scene-library/<id>/`).
    pub fn asset_files(&self) -> Vec<String> {
        template::asset_files(&self.dir)
    }

    /// Copies its own files into `project_dir`, never over a file that is already there.
    pub fn copy_assets(&self, project_dir: &Path) -> std::io::Result<Vec<String>> {
        template::copy_assets(&self.dir, project_dir)
    }

    /// The scene template is usable: known schema and fields, a scene file per format, slots and
    /// placeholders agree in every format, spoken slots are optional, its files are in its own
    /// place, and its examples alone make a valid scene in every format and both looks (with and
    /// without the optional texts).
    pub fn check(&self) -> Result<(), TemplateError> {
        let m = &self.meta;
        if m.schema != SCHEMA {
            return Err(self.invalid(format!("schema is `{}`, expected `{SCHEMA}`", m.schema)));
        }
        if m.id.is_empty()
            || !m
                .id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            return Err(self.invalid("its id must be lowercase letters, digits and `-`"));
        }
        if m.name.trim().is_empty()
            || m.category.trim().is_empty()
            || m.description.trim().is_empty()
        {
            return Err(self.invalid("it needs a name, a category and a description"));
        }
        if m.summary.trim().is_empty() || m.summary.chars().count() > MAX_SUMMARY {
            return Err(self.invalid(format!("its summary must be 1 to {MAX_SUMMARY} characters")));
        }
        if m.formats.is_empty() || (m.formats.len() == 2 && m.formats[0] == m.formats[1]) {
            return Err(self.invalid("`formats` must name landscape, portrait or both, once each"));
        }
        if let Some(s) = m
            .slots
            .iter()
            .find(|s| s.spoken && (s.required || s.kind != SlotKind::Text))
        {
            return Err(self.invalid(format!(
                "the spoken slot `{}` must be an optional text (a scene works without narration)",
                s.id
            )));
        }
        if let Some(s) = m
            .slots
            .iter()
            .find(|s| s.id == ACCENT_SLOT && s.kind != SlotKind::Color)
        {
            return Err(self.invalid(format!("`{}` must be a color slot", s.id)));
        }
        let own = format!("assets/scene-library/{}/", m.id);
        if let Some(f) = self.asset_files().iter().find(|f| !f.starts_with(&own)) {
            return Err(self.invalid(format!("its file {f} must be under {own}")));
        }
        for slot in m
            .slots
            .iter()
            .filter(|s| matches!(s.kind, SlotKind::Image | SlotKind::Video))
        {
            let path = slot.example.as_str().unwrap_or("");
            if !path.starts_with(&own) || !self.dir.join(path).is_file() {
                return Err(self.invalid(format!(
                    "the example of `{}` must be one of its own files under {own}",
                    slot.id
                )));
            }
        }
        for (format, scene) in &self.scenes {
            let what = format!("{} scene", format.name());
            if !scene.is_object() || scene.get("id").is_none() {
                return Err(self.invalid(format!("the {what} must be one scene object")));
            }
            let ms = scene["duration_ms"].as_u64().unwrap_or(0);
            if !(MIN_DURATION_MS..=MAX_DURATION_MS).contains(&ms) {
                return Err(self.invalid(format!("the {what} lasts {ms} ms; a scene template lasts {MIN_DURATION_MS} to {MAX_DURATION_MS} ms")));
            }
            let mut strings = Vec::new();
            template::walk_strings(scene, &mut strings);
            // A saved scene may name more colours of a role (`look.ink.2`) that it has its own colour for.
            let variants: Vec<String> = m.own_colors.iter().flatten().filter(|(k, _)| k.contains('.')).map(|(k, _)| format!("look.{k}")).collect();
            let known: Vec<&str> = LOOK_TOKENS.iter().copied().chain(variants.iter().map(String::as_str)).collect();
            if let Some(s) = strings.iter().find(|s| {
                s.contains("{{look.")
                    && template::placeholders(s)
                        .iter()
                        .any(|p| p.starts_with("look.") && !known.contains(p))
            }) {
                return Err(self.invalid(format!(
                    "the {what} names an unknown look color in `{s}` (known: {})",
                    known.join(", ")
                )));
            }
            template::check_slots(&m.slots, scene, &what, &known)
                .map_err(|why| self.invalid(why))?;
            if serde_json::to_string(scene)
                .unwrap_or_default()
                .contains("\"family\"")
            {
                return Err(self.invalid(format!("the {what} names a font family; use \"font\": \"heading\" or \"body\" so the brand's fonts apply")));
            }
            // The examples fill it in both looks, and with every optional text left empty.
            let empty: Map<String, Value> = m
                .slots
                .iter()
                .filter(|s| !s.required && s.kind == SlotKind::Text)
                .map(|s| (s.id.clone(), Value::String(String::new())))
                .collect();
            for bg in ["#0b0b12", "#f4efe6"] {
                let fit = Fit {
                    bg: Some(bg.into()),
                    ..Fit::none()
                };
                for values in [Map::new(), empty.clone()] {
                    self.fill(*format, &values, &fit).map_err(|e| {
                        self.invalid(format!("its examples do not fill the {what}: {e}"))
                    })?;
                }
            }
        }
        Ok(())
    }

    /// The scene of `format` with every slot filled (`values` by slot id; the example where a value
    /// is missing or blank, except the accent, which takes the video's) and the look's colors put
    /// in. Empty optional texts drop their text layer, an empty spoken line drops the narration.
    /// The scene's id is the template's; [`SceneTemplate::fill_into`] makes it free.
    pub fn fill(
        &self,
        format: Format,
        values: &Map<String, Value>,
        fit: &Fit,
    ) -> Result<Filled, TemplateError> {
        let (scene, resolved, look, palette, accent) = self.prepare(format, values, fit)?;
        let mut filled = template::substitute(scene, &resolved);
        // What was left empty on purpose is left out; a step row (`step-<n>-*` layers) whose
        // main text (`step-<n>-text`) is empty is left out whole.
        if let Some(layers) = filled["layers"].as_array_mut() {
            layers.retain(|l| {
                !(l["kind"] == "text" && l["text"].as_str().is_some_and(|t| t.trim().is_empty()))
            });
            // Rows the template defines (a `step-<n>-text` layer) whose text layer was left out.
            let defined: Vec<String> = scene["layers"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|l| l["id"].as_str()?.strip_prefix("step-")?.strip_suffix("-text").map(str::to_string))
                .collect();
            let gone: Vec<String> = defined
                .into_iter()
                .filter(|n| !layers.iter().any(|l| l["id"].as_str() == Some(format!("step-{n}-text").as_str())))
                .collect();
            layers.retain(|l| !gone.iter().any(|n| l["id"].as_str().is_some_and(|id| id.starts_with(&format!("step-{n}-")))));
        }
        if filled["narration"]["text"]
            .as_str()
            .is_some_and(|t| t.trim().is_empty())
        {
            filled.as_object_mut().expect("a scene").remove("narration");
        }
        filled["id"] = Value::String(self.meta.id.clone());
        check_after_another(format, &json!({"scenes": [filled.clone()]}), 0)?;
        Ok(Filled {
            scene: filled,
            format,
            look,
            palette,
            accent,
        })
    }

    /// The scene of `format`, its look fitted, the values checked; the values with the look's
    /// colors (`look.*`), the look and the accent.
    #[allow(clippy::type_complexity)]
    fn prepare(
        &self,
        format: Format,
        values: &Map<String, Value>,
        fit: &Fit,
    ) -> Result<(&Value, Map<String, Value>, LookName, Palette, Option<String>), TemplateError> {
        let scene = self
            .scenes
            .get(&format)
            .ok_or_else(|| self.invalid(format!("it has no {} version", format.name())))?;
        let mut values = values.clone();
        let blank = |v: Option<&Value>| match v {
            None | Some(Value::Null) => true,
            Some(Value::String(s)) => s.trim().is_empty(),
            _ => false,
        };
        if self.slot(ACCENT_SLOT).is_some() && blank(values.get(ACCENT_SLOT)) {
            // A saved scene keeps its own accent in a video that already uses that colour (the
            // video it came from, or one like it); a colour the video has is never wrong for it.
            let own = self.meta.own_colors.as_ref().and_then(|o| o.get("accent")).map(|a| opaque_hex(a)).filter(|a| fit.used.contains(a));
            if let Some(a) = own.or_else(|| fit.accent.clone()) {
                values.insert(ACCENT_SLOT.into(), Value::String(a));
            }
        }
        let mut resolved =
            template::resolve_values(&self.meta.slots, &values).map_err(|e| match e {
                Unknown::Key(k) => self.invalid(format!("`{k}` is not one of its slots")),
                Unknown::Value(e) => e,
            })?;
        // A saved scene may add an alpha to the accent (`{{accent_color}}33`): `#rrggbb`.
        if self.meta.own_colors.is_some() {
            if let Some(Value::String(a)) = resolved.get_mut(ACCENT_SLOT) {
                *a = opaque_hex(a);
            }
        }
        let accent = resolved
            .get(ACCENT_SLOT)
            .and_then(Value::as_str)
            .map(str::to_string);
        let (look, palette) = fitted_palette(self.meta.look, self.meta.own_colors.as_ref(), fit, accent.as_deref().unwrap_or(""));
        let p = serde_json::to_value(&palette).expect("serializes");
        for (k, v) in p.as_object().expect("an object") {
            resolved.insert(format!("look.{k}"), v.clone());
        }
        // A saved scene's other colours of a role (`ink.2`): see [`variant_colors`].
        if let Some(own) = &self.meta.own_colors {
            for (k, v) in variant_colors(own, self.meta.look, look, &palette, accent.as_deref().unwrap_or("")) {
                resolved.insert(format!("look.{k}"), Value::String(v));
            }
        }
        Ok((scene, resolved, look, palette, accent))
    }

    /// The scene of `format` as a **scene master** of `timeline` (inserted after scene `after`):
    /// its look fitted and its accent put in as when it is filled, every other slot left as a
    /// master's `[[slot]]` (the template's slots, less the accent, are the master's), and its
    /// first instance with `values` (checked as when it is filled). The master's id is free among
    /// the video's masters, the instance's among its scenes.
    pub fn fill_master(
        &self,
        timeline: &Value,
        after: Option<usize>,
        values: &Map<String, Value>,
    ) -> Result<FilledMaster, TemplateError> {
        let format = Format::of(timeline);
        let (scene, resolved, look, _palette, accent) = self.prepare(format, values, &fit(timeline, after))?;
        let content: Vec<&Slot> = self.meta.slots.iter().filter(|s| s.id != ACCENT_SLOT).collect();
        let mut keep = resolved.clone();
        for s in &content {
            keep.insert(s.id.clone(), Value::String(format!("{}{}{}", vimmer_dsl::components::SLOT_OPEN, s.id, vimmer_dsl::components::SLOT_CLOSE)));
        }
        let mut def = template::substitute(scene, &keep);
        def.as_object_mut().expect("a scene").remove("id");
        let masters: Vec<String> = timeline["components"]["scenes"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str().map(str::to_string)).collect();
        let id = free_among(&masters, &self.meta.id);
        let master = json!({
            "id": id,
            "name": self.meta.name,
            "slots": content,
            "scene": def,
        });
        let given: Map<String, Value> = content.iter().filter_map(|s| resolved.get(&s.id).map(|v| (s.id.clone(), v.clone()))).collect();
        let instance = json!({"id": free_id(timeline, &id), "master": id, "values": given});
        // It must derive into a valid scene of this format, after another one.
        let mut probe = json!({"components": {"scenes": [master.clone()]}, "scenes": [instance.clone()]});
        vimmer_dsl::components::materialize(&mut probe).map_err(|errors| {
            TemplateError::Timeline(errors.iter().map(|e| e.message.clone()).collect::<Vec<_>>().join("; "))
        })?;
        check_after_another(format, &probe, 0)?;
        Ok(FilledMaster { master, scene: instance, look, accent })
    }

    /// The scene to insert after scene `after` of `timeline` (its format, its look, a free id).
    pub fn fill_into(
        &self,
        timeline: &Value,
        after: Option<usize>,
        values: &Map<String, Value>,
    ) -> Result<Filled, TemplateError> {
        let format = Format::of(timeline);
        if !self.supports(format) {
            return Err(self.invalid(format!("it has no {} version", format.name())));
        }
        let mut filled = self.fill(format, values, &fit(timeline, after))?;
        filled.scene["id"] = Value::String(free_id(timeline, &self.meta.id));
        Ok(filled)
    }
}

/// Whether scene `index` of `scenes` (`{"scenes": [...]}`) is a valid scene of `format` after
/// another scene (so a transition is allowed).
fn check_after_another(format: Format, scenes: &Value, index: usize) -> Result<(), TemplateError> {
    let (w, h) = format.resolution();
    // Derived already: checked as the plain scene it is.
    let mut scene = scenes["scenes"][index].clone();
    if let Some(o) = scene.as_object_mut() {
        for k in ["master", "values", "overrides"] {
            o.remove(k);
        }
    }
    let probe = json!({"fps": 30, "resolution": {"width": w, "height": h}, "subtitles": [],
        "scenes": [{"id": "__before", "duration_ms": 1000, "text": "x", "highlights": [], "image": null, "motion": "static", "audio": null}, scene]});
    let parsed: VideoTimeline =
        serde_json::from_value(probe).map_err(|e| TemplateError::Timeline(e.to_string()))?;
    vimmer_dsl::validate(&parsed).map_err(|errors| {
        TemplateError::Timeline(errors.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("; "))
    })
}

/// `timeline` with `scene` inserted after scene `after` (`None`: at the end); returns where it went.
/// The first scene cannot have a transition, so a scene inserted first loses its own.
pub fn insert(timeline: &mut Value, after: Option<usize>, mut scene: Value) -> usize {
    let scenes = timeline["scenes"]
        .as_array_mut()
        .expect("a timeline has scenes");
    let at = after.map_or(scenes.len(), |a| (a + 1).min(scenes.len()));
    if at == 0 {
        scene.as_object_mut().map(|o| o.remove("transition_in"));
    }
    scenes.insert(at, scene);
    at
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shipped() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scene-templates")
    }

    fn slots() -> Value {
        json!([
            {"id": "title", "label": "Title", "kind": "text", "max": 20, "example": "Hello"},
            {"id": "note", "label": "Note", "kind": "text", "max": 20, "example": "small print", "required": false},
            {"id": "accent_color", "label": "Accent", "kind": "color", "example": "#ff0000"},
            {"id": "narration", "label": "Voice", "kind": "text", "max": 100, "example": "", "required": false, "spoken": true},
        ])
    }

    fn scene(w: f64) -> Value {
        json!({"id": "card", "duration_ms": 4000, "text": null, "highlights": [], "image": null, "motion": "static", "audio": null,
        "narration": {"voice": null, "text": "{{narration}}"}, "transition_in": {"kind": "fade", "duration_ms": 400},
        "layers": [
            {"id": "bg", "kind": "shape", "x": 0, "y": 0, "width": 1, "height": 1, "fill": "{{look.bg}}", "z": -10},
            {"id": "title", "kind": "text", "x": 0.1, "y": 0.3, "width": w, "text": "{{title}}", "font_size": 0.06, "color": "{{look.ink}}", "font": "heading"},
            {"id": "note", "kind": "text", "x": 0.1, "y": 0.5, "width": w, "text": "{{note}}", "font_size": 0.03, "color": "{{look.soft}}"},
            {"id": "chip", "kind": "shape", "x": 0.1, "y": 0.7, "width": 0.2, "height": 0.05, "fill": "{{accent_color}}"},
            {"id": "chip-label", "kind": "text", "x": 0.1, "y": 0.7, "width": 0.2, "text": "Go", "font_size": 0.03, "color": "{{look.on_accent}}"}
        ]})
    }

    fn tiny(formats: &[Format]) -> SceneTemplate {
        SceneTemplate {
            dir: PathBuf::from("/nowhere"),
            meta: serde_json::from_value(json!({"schema": SCHEMA, "id": "card", "name": "Card", "summary": "A card.", "description": "A card.",
                "category": "Text", "formats": formats, "look": "dark", "slots": slots()})).unwrap(),
            scenes: formats.iter().map(|f| (*f, scene(if *f == Format::Portrait { 0.8 } else { 0.5 }))).collect(),
        }
    }

    fn timeline(format: Format, scenes: Value) -> Value {
        let (w, h) = format.resolution();
        json!({"fps": 30, "resolution": {"width": w, "height": h}, "subtitles": [], "scenes": scenes})
    }

    fn plain(id: &str) -> Value {
        json!({"id": id, "duration_ms": 3000, "text": "Hi", "highlights": [], "image": null, "motion": "static", "audio": null})
    }

    fn with_bg(id: &str, bg: &str, accent: &str) -> Value {
        json!({"id": id, "duration_ms": 3000, "text": null, "highlights": [], "image": null, "motion": "static", "audio": null,
            "layers": [{"id": "bg", "kind": "shape", "x": 0, "y": 0, "width": 1, "height": 1, "fill": bg, "z": -10},
                       {"id": "rule", "kind": "shape", "shape": "line", "x": 0.1, "y": 0.5, "width": 0.2, "height": 0, "stroke": accent},
                       {"id": "num", "kind": "text", "x": 0.1, "y": 0.2, "width": 0.2, "text": "01", "font_size": 0.05, "color": accent}]})
    }

    #[test]
    fn every_shipped_scene_template_is_valid_in_every_format_it_has() {
        let (found, skipped) = list(&shipped());
        assert_eq!(skipped, Vec::<String>::new());
        assert!(found.len() >= 18, "about twenty ship, got {}", found.len());
        let mut ids: Vec<&str> = found.iter().map(|t| t.meta.id.as_str()).collect();
        ids.dedup();
        assert_eq!(ids.len(), found.len(), "ids are unique");
        let categories: std::collections::BTreeSet<&str> =
            found.iter().map(|t| t.meta.category.as_str()).collect();
        assert!(
            categories.iter().all(|c| CATEGORIES.contains(c)),
            "{categories:?}"
        );
        assert!(categories.len() >= 5, "{categories:?}");
        for t in &found {
            assert_eq!(
                t.dir.file_name().unwrap().to_str().unwrap(),
                t.meta.id,
                "the folder is the id"
            );
            for f in &t.meta.formats {
                // Its examples alone make a scene with no placeholder left, in both looks.
                for bg in ["#0b0b12", "#f4efe6", "#100e0c"] {
                    let filled = t
                        .fill(
                            *f,
                            &Map::new(),
                            &Fit {
                                bg: Some(bg.into()),
                                ..Fit::none()
                            },
                        )
                        .unwrap_or_else(|e| panic!("{}: {e}", t.meta.id));
                    assert!(
                        !filled.scene.to_string().contains("{{"),
                        "{} {}: a placeholder is left",
                        t.meta.id,
                        f.name()
                    );
                    assert!(
                        filled.scene.get("narration").is_none(),
                        "{}: no narration unless one is written",
                        t.meta.id
                    );
                }
                assert!(
                    t.thumb(*f).is_some() && t.preview(*f).is_some(),
                    "{} {}: run `vimmer scene-template previews {}`",
                    t.meta.id,
                    f.name(),
                    t.meta.id
                );
                assert!(t.poster_ms(*f) < t.duration_ms(*f));
            }
            // Narration is possible, and the accent follows the video.
            assert!(
                t.meta.slots.iter().any(|s| s.spoken),
                "{}: a spoken line",
                t.meta.id
            );
            assert!(t.slot(ACCENT_SLOT).is_some(), "{}: an accent", t.meta.id);
            assert!(
                // A numbered series (row_1 ... row_5) is one kind of thing to fill.
                t.meta
                    .slots
                    .iter()
                    .filter(|s| !s.spoken && s.kind != SlotKind::Color)
                    .map(|s| s.id.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches('_'))
                    .collect::<std::collections::BTreeSet<_>>()
                    .len()
                    <= 8,
                "{}: a few things to fill",
                t.meta.id
            );
        }
        let both = found.iter().filter(|t| t.meta.formats.len() == 2).count();
        assert!(
            both * 2 >= found.len(),
            "most scenes come in both formats ({both} of {})",
            found.len()
        );
    }

    #[test]
    fn a_scene_comes_per_format_and_is_not_offered_where_it_has_none() {
        let wide = tiny(&[Format::Landscape]);
        wide.check().unwrap();
        assert!(wide.supports(Format::Landscape) && !wide.supports(Format::Portrait));
        let tall = timeline(Format::Portrait, json!([plain("a")]));
        assert_eq!(
            wide.fill_into(&tall, Some(0), &Map::new())
                .unwrap_err()
                .to_string(),
            "template `card`: it has no portrait version"
        );
        let both = tiny(&[Format::Landscape, Format::Portrait]);
        both.check().unwrap();
        let filled = both.fill_into(&tall, Some(0), &Map::new()).unwrap();
        assert_eq!(filled.format, Format::Portrait);
        assert_eq!(
            filled.scene["layers"][1]["width"],
            json!(0.8),
            "the portrait layout"
        );
        assert_eq!(Format::of(&tall), Format::Portrait);
    }

    #[test]
    fn filling_takes_values_drops_what_is_left_empty_and_narrates_only_when_asked() {
        let t = tiny(&[Format::Landscape]);
        let v = |j: Value| j.as_object().unwrap().clone();
        let f = t
            .fill(
                Format::Landscape,
                &v(json!({"title": "Our plan", "note": ""})),
                &Fit::none(),
            )
            .unwrap();
        let ids: Vec<&str> = f.scene["layers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["id"].as_str().unwrap())
            .collect();
        assert_eq!(
            ids,
            ["bg", "title", "chip", "chip-label"],
            "an emptied optional text drops its layer"
        );
        assert_eq!(f.scene["layers"][1]["text"], "Our plan");
        assert!(
            f.scene.get("narration").is_none(),
            "an empty spoken line: no narration"
        );
        let spoken = t
            .fill(
                Format::Landscape,
                &v(json!({"narration": "Here is the plan."})),
                &Fit::none(),
            )
            .unwrap();
        assert_eq!(spoken.scene["narration"]["text"], "Here is the plan.");
        assert_eq!(
            spoken.scene["layers"][2]["text"], "small print",
            "a missing optional text keeps its example"
        );
        assert_eq!(
            spoken.scene["duration_ms"], 4000,
            "the default length; speech stretches it at render"
        );
        // Limits are the video templates' own.
        assert_eq!(
            t.fill(
                Format::Landscape,
                &v(json!({"title": "x".repeat(21)})),
                &Fit::none()
            )
            .unwrap_err()
            .to_string(),
            "Title: is 21 characters; at most 20 fit"
        );
        assert!(t
            .fill(Format::Landscape, &v(json!({"nope": 1})), &Fit::none())
            .unwrap_err()
            .to_string()
            .contains("`nope` is not one of its slots"));
    }

    #[test]
    fn the_scene_takes_the_background_of_its_neighbour_and_the_videos_accent() {
        let t = tiny(&[Format::Landscape]);
        let video = timeline(
            Format::Landscape,
            json!([
                with_bg("a", "#f4efe6", "#d9381e"),
                with_bg("b", "#100e0c", "#f4a261"),
                with_bg("c", "#100e0c", "#f4a261")
            ]),
        );
        // After the light scene: light, on that very background, dark text, the accent used most.
        let after_a = fit(&video, Some(0));
        assert_eq!(
            (after_a.bg.as_deref(), after_a.bg_from.as_deref()),
            (Some("#f4efe6"), Some("a"))
        );
        assert_eq!(
            (after_a.accent.as_deref(), after_a.accent_from.as_deref()),
            (Some("#f4a261"), Some("video"))
        );
        let f = t.fill(Format::Landscape, &Map::new(), &after_a).unwrap();
        assert_eq!(
            (f.look, f.scene["layers"][0]["fill"].as_str()),
            (LookName::Light, Some("#f4efe6"))
        );
        assert_eq!(f.scene["layers"][1]["color"], "#161412");
        assert_eq!(
            f.scene["layers"][3]["fill"], "#f4a261",
            "a blank accent takes the video's"
        );
        // After a dark one: dark.
        let f = t
            .fill(Format::Landscape, &Map::new(), &fit(&video, Some(1)))
            .unwrap();
        assert_eq!(
            (
                f.look,
                f.scene["layers"][0]["fill"].as_str(),
                f.scene["layers"][1]["color"].as_str()
            ),
            (LookName::Dark, Some("#100e0c"), Some("#fafafa"))
        );
        // What the user typed wins.
        let mine = json!({"accent_color": "#00aa55"});
        assert_eq!(
            t.fill(Format::Landscape, mine.as_object().unwrap(), &after_a)
                .unwrap()
                .scene["layers"][3]["fill"],
            "#00aa55"
        );
    }

    #[test]
    fn the_brand_comes_first_then_the_frame_then_the_templates_own_look() {
        let t = tiny(&[Format::Landscape]);
        let mut video = timeline(Format::Landscape, json!([plain("a")]));
        // A scene that draws nothing shows the default frame color: dark.
        let f = fit(&video, Some(0));
        assert_eq!(
            (f.bg.as_deref(), f.bg_from.as_deref(), f.accent.as_deref()),
            (Some(DEFAULT_FRAME_BG), Some("frame"), None)
        );
        assert_eq!(
            t.fill(Format::Landscape, &Map::new(), &f).unwrap().scene["layers"][3]["fill"],
            "#ff0000",
            "no accent anywhere: the example"
        );
        video["brand"] = json!({"colors": {"background": "#fff8f0", "primary": "#ff6b35", "text": "#2a1a10", "muted_text": "#fafafa"}});
        let f = fit(&video, Some(0));
        assert_eq!(
            (
                f.bg.as_deref(),
                f.bg_from.as_deref(),
                f.accent.as_deref(),
                f.accent_from.as_deref()
            ),
            (
                Some("#fff8f0"),
                Some("brand"),
                Some("#ff6b35"),
                Some("brand")
            )
        );
        let filled = t.fill(Format::Landscape, &Map::new(), &f).unwrap();
        assert_eq!(filled.look, LookName::Light);
        assert_eq!(
            filled.scene["layers"][1]["color"], "#2a1a10",
            "the brand's text color, which reads on it"
        );
        assert_eq!(
            filled.scene["layers"][2]["color"], "#4f4943",
            "a muted color that does not read is replaced"
        );
        // Only pictures: nothing to go by, so the template's own look.
        let photos = timeline(
            Format::Landscape,
            json!([{"id": "p", "duration_ms": 3000, "text": null, "highlights": [], "image": "a.jpg", "motion": "static", "audio": null}]),
        );
        let f = fit(&photos, Some(0));
        assert_eq!(f.bg, None);
        assert_eq!(
            t.fill(Format::Landscape, &Map::new(), &f).unwrap().look,
            LookName::Dark
        );
        let mut light = tiny(&[Format::Landscape]);
        light.meta.look = LookName::Light;
        assert_eq!(
            light
                .fill(Format::Landscape, &Map::new(), &f)
                .unwrap()
                .scene["layers"][0]["fill"],
            "#f4efe6"
        );
    }

    #[test]
    fn the_label_on_the_accent_reads() {
        let (_, p) = Fit::none().palette(LookName::Dark, "#6366f1");
        assert_eq!(p.on_accent, "#ffffff");
        let (_, p) = Fit::none().palette(LookName::Dark, "#ffd166");
        assert_eq!(p.on_accent, "#161412", "dark text on a yellow button");
        // Small accent text keeps the accent where it reads, and is darkened where it does not.
        assert_eq!(
            (p.accent_text.as_str(), p.accent_big.as_str()),
            ("#ffd166", "#ffd166")
        );
        let (look, p) = Fit {
            bg: Some("#f4efe6".into()),
            ..Fit::none()
        }
        .palette(LookName::Dark, "#f4a261");
        assert_eq!(look, LookName::Light);
        let on =
            |c: &str, min: f64| contrast_ratio(rgb(c).unwrap(), rgb("#f4efe6").unwrap()) >= min;
        assert!(
            on(&p.accent_text, 4.5) && on(&p.accent_big, 3.0) && !on("#f4a261", 3.0),
            "{p:?}"
        );
        assert_ne!(p.accent_text, p.accent_big, "large text needs less");
    }

    #[test]
    fn the_new_scene_gets_a_free_id_and_goes_after_the_chosen_scene() {
        let t = tiny(&[Format::Landscape]);
        let mut video = timeline(
            Format::Landscape,
            json!([plain("card"), plain("card-2"), plain("b")]),
        );
        let filled = t.fill_into(&video, Some(0), &Map::new()).unwrap();
        assert_eq!(filled.scene["id"], "card-3");
        assert_eq!(insert(&mut video, Some(0), filled.scene), 1);
        let ids = scene_ids(&video);
        assert_eq!(ids, ["card", "card-3", "card-2", "b"]);
        assert_eq!(free_id(&video, "b"), "b-2");
        assert_eq!(free_id(&video, "scene-01"), "scene-01");
        // First: its transition goes. At the end by default.
        let first = t.fill_into(&video, Some(0), &Map::new()).unwrap().scene;
        assert!(first.get("transition_in").is_some());
        assert_eq!(insert(&mut video, None, first.clone()), 4);
        let mut front = timeline(Format::Landscape, json!([plain("a")]));
        front["scenes"] = json!([]);
        assert_eq!(insert(&mut front, None, first), 0);
        assert!(front["scenes"][0].get("transition_in").is_none());
        // The result is a valid timeline; layer ids are per scene, so the new scene's cannot collide.
        let parsed: VideoTimeline = serde_json::from_value(video).unwrap();
        vimmer_dsl::validate(&parsed).unwrap();
    }

    #[test]
    fn a_broken_scene_template_says_what_is_wrong() {
        let why = |t: SceneTemplate| t.check().unwrap_err().to_string();
        let mut t = tiny(&[Format::Landscape]);
        t.scenes.get_mut(&Format::Landscape).unwrap()["layers"][1]["text"] = json!("{{titel}}");
        assert!(why(t).contains("the landscape scene uses `{{titel}}`, which is not a slot"));
        let mut t = tiny(&[Format::Landscape, Format::Portrait]);
        t.scenes.get_mut(&Format::Portrait).unwrap()["layers"][2]["text"] = json!("fixed");
        assert!(
            why(t).contains("slot `note` is not used by the portrait scene"),
            "every format uses every slot"
        );
        let mut t = tiny(&[Format::Landscape]);
        t.scenes.get_mut(&Format::Landscape).unwrap()["layers"][0]["fill"] =
            json!("{{look.paper}}");
        assert!(why(t).contains("unknown look color"));
        let mut t = tiny(&[Format::Landscape]);
        t.meta.slots[3].required = true;
        assert!(why(t).contains("must be an optional text"));
        let mut t = tiny(&[Format::Landscape]);
        t.scenes.get_mut(&Format::Landscape).unwrap()["duration_ms"] = json!(60000);
        assert!(why(t).contains("a scene template lasts 2000 to 15000 ms"));
        let mut t = tiny(&[Format::Landscape]);
        t.meta.slots[0].example = json!("an example far too long");
        assert!(why(t).contains("its examples do not fill the landscape scene"));
        let mut t = tiny(&[Format::Landscape]);
        t.meta.schema = "vimmer-template/1".into();
        assert!(why(t).contains("expected `vimmer-scene-template/1`"));
        let mut t = tiny(&[Format::Landscape]);
        t.scenes.get_mut(&Format::Landscape).unwrap()["layers"][1]["family"] = json!("Comic Sans");
        assert!(why(t).contains("names a font family"));
    }

    #[test]
    fn its_files_are_copied_into_their_own_place_and_never_over_a_file() {
        let root = std::env::temp_dir().join(format!("vimmer-scene-assets-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let dir = root.join("card");
        let own = dir.join("assets/scene-library/card");
        fs::create_dir_all(&own).unwrap();
        fs::write(own.join("photo.jpg"), b"template").unwrap();
        fs::write(own.join("._photo.jpg"), b"mac").unwrap();
        let mut t = tiny(&[Format::Landscape]);
        t.dir = dir.clone();
        t.check().unwrap();
        let project = root.join("project");
        fs::create_dir_all(project.join("assets/scene-library/card")).unwrap();
        assert_eq!(
            t.copy_assets(&project).unwrap(),
            ["assets/scene-library/card/photo.jpg"]
        );
        fs::write(project.join("assets/scene-library/card/photo.jpg"), b"mine").unwrap();
        assert!(
            t.copy_assets(&project).unwrap().is_empty(),
            "never over a file"
        );
        assert_eq!(
            fs::read(project.join("assets/scene-library/card/photo.jpg")).unwrap(),
            b"mine"
        );
        // A file outside its own place is refused.
        fs::create_dir_all(dir.join("assets/other")).unwrap();
        fs::write(dir.join("assets/other/x.jpg"), b"x").unwrap();
        assert!(t
            .check()
            .unwrap_err()
            .to_string()
            .contains("must be under assets/scene-library/card/"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_accent_a_video_uses_most_is_its_accent() {
        let video = timeline(
            Format::Landscape,
            json!([
                with_bg("a", "#0b0b12", "#6366f1"),
                with_bg("b", "#0b0b12", "#0ea5e9"),
                with_bg("c", "#0b0b12", "#6366f1")
            ]),
        );
        assert_eq!(video_accent(&video).as_deref(), Some("#6366f1"));
        // Grays, faint layers and backgrounds are not accents.
        let gray = timeline(
            Format::Landscape,
            json!([with_bg("a", "#ff0000", "#d4d4d8")]),
        );
        assert_eq!(video_accent(&gray), None);
    }

    /// Inserted as a master, every shipped scene derives exactly the scene inserting it gives,
    /// with the examples and with values typed in; a second one gets a free master id.
    #[test]
    fn a_shipped_scene_as_a_master_derives_the_same_scene() {
        let (all, problems) = list(&shipped());
        assert!(problems.is_empty(), "{problems:?}");
        for t in &all {
            for format in &t.meta.formats {
                let (w, h) = format.resolution();
                let timeline = json!({"fps": 30, "resolution": {"width": w, "height": h}, "subtitles": [],
                    "scenes": [{"id": "a", "duration_ms": 3000, "text": "x", "highlights": [], "image": null, "motion": "static", "audio": null}]});
                let mut typed = Map::new();
                for s in &t.meta.slots {
                    if s.kind == SlotKind::Text && !s.spoken {
                        typed.insert(s.id.clone(), json!("Hi"));
                    }
                }
                for values in [Map::new(), typed] {
                    let plain = t.fill_into(&timeline, Some(0), &values).unwrap();
                    let m = t.fill_master(&timeline, Some(0), &values).unwrap();
                    assert!(m.master["slots"].as_array().unwrap().iter().all(|s| s["id"] != ACCENT_SLOT));
                    let mut v = timeline.clone();
                    v["components"] = json!({"scenes": [m.master.clone()]});
                    v["scenes"].as_array_mut().unwrap().push(m.scene.clone());
                    vimmer_dsl::components::materialize(&mut v).unwrap();
                    let mut got = v["scenes"][1].clone();
                    for k in ["master", "values"] {
                        got.as_object_mut().unwrap().remove(k);
                    }
                    assert_eq!(got, plain.scene, "{} {}", t.meta.id, format.name());
                    assert_eq!(m.accent, plain.accent);
                    let again = t.fill_master(&v, Some(1), &values).unwrap();
                    assert_eq!(again.master["id"], format!("{}-2", t.meta.id));
                }
            }
        }
    }
}
