//! Scene layers: graphics placed on top of (or under) a scene's text, each with its own box,
//! timing and animation.
//!
//! A [`Layer`] is the common part (id, box, timing, opacity, keyframes, enter/exit) plus a
//! [`LayerContent`] tagged by `kind`. New kinds are new [`LayerContent`] variants; the common
//! part, validation of the box and timing, stacking and animation stay as they are.
//!
//! Units, shared with the renderer (`remotion-renderer/src/motion/layers.ts`):
//!
//! * `x`, `y`, `width`, `height` are fractions of the frame width (x, width) and height
//!   (y, height), origin at the top-left corner of the frame.
//! * `anchor` says which point of the box `x`/`y` place: its top-left corner (the default) or its
//!   center. Rotation and keyframe scale always turn and grow the box about its center.
//! * Lengths that are not positions (font size, stroke width, corner radius) are fractions of
//!   the frame height, so a layout keeps its proportions at either resolution of one aspect.
//! * `start_ms`, `end_ms` and keyframe `at_ms` are milliseconds from the scene start.
//! * Keyframe `x`/`y` are offsets in percent of the frame width/height (as for the scene image);
//!   keyframe `scale` multiplies the box size, `opacity` multiplies the layer's `opacity`,
//!   `rotation` adds to the layer's `rotation`.
//!
//! Stacking inside a scene (bottom to top): the scene image, layers with `z < 0`, the scene
//! text, layers with `z >= 0`. Equal `z` keeps list order. Subtitles are always on top.

use serde::{Deserialize, Serialize};

use crate::brand::{Brand, FontRole};
use crate::text_style::{TextOutline, TextShadow, TextStyle};
use crate::model::{Easing, Keyframe};

/// Most layers one scene may have.
pub const MAX_LAYERS: usize = 32;
/// Longest text of one text layer, in characters.
pub const MAX_LAYER_TEXT_CHARS: usize = 400;
/// Most keyframes one layer may have.
pub const MAX_LAYER_KEYFRAMES: usize = 24;

/// Which point of the layer's box `x` and `y` place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    #[default]
    TopLeft,
    Center,
}

/// An entrance or exit animation of a layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerAnimationKind {
    /// Opacity 0 -> 1 (enter) or 1 -> 0 (exit).
    Fade,
    /// Fades while moving up: in from below (enter), out upward (exit).
    SlideUp,
    /// Fades while moving down: in from above, out downward.
    SlideDown,
    /// Fades while moving left: in from the right, out to the left.
    SlideLeft,
    /// Fades while moving right: in from the left, out to the right.
    SlideRight,
    /// Grows from half size with a small overshoot (enter), shrinks away (exit).
    Pop,
}

fn default_animation_ms() -> u64 {
    400
}

/// `enter` runs from the layer's start, `exit` ends at the layer's end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayerAnimation {
    pub kind: LayerAnimationKind,
    #[serde(default = "default_animation_ms")]
    pub duration_ms: u64,
    /// Progress curve of the animation. Absent: the kind's own curve (ease-out cubic for an
    /// enter, ease-in cubic for an exit, back-out for `pop` entering).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ease: Option<Easing>,
}

/// How an image fills its box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageFit {
    /// Fills the whole box; the image's edges are cropped when the aspect ratios differ.
    #[default]
    Cover,
    /// The whole image is visible; the rest of the box stays transparent.
    Contain,
}

/// Which way a panned picture moves (see [`ImageLayer::pan`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImagePan {
    /// From its left (or top) edge to its right (or bottom) edge.
    Forward,
    /// From its right (or bottom) edge to its left (or top) edge.
    Back,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAlign {
    Left,
    #[default]
    Center,
    Right,
}

/// How a text layer's words appear.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextReveal {
    /// All at once (the layer's own enter animation still applies).
    #[default]
    None,
    /// Word by word, like the scene text.
    Words,
    /// Character by character at `typing_cps`, from the layer's start. Characters are counted
    /// as [`typing_units`] (an emoji or an accented letter is one character).
    Typewriter,
}

/// Default typing speed of the typewriter reveal, in characters per second.
pub const DEFAULT_TYPING_CPS: f32 = 20.0;
/// Highest typing speed.
pub const MAX_TYPING_CPS: f32 = 200.0;

/// Code points that attach to the code point before them instead of being typed on their own:
/// combining marks, variation selectors, zero-width joiner, emoji skin tones, tag characters.
/// Mirrors `joinsPrevious` in `remotion-renderer/src/motion/typewriter.ts`.
fn joins_previous(c: char) -> bool {
    matches!(u32::from(c),
        0x0300..=0x036F
        | 0x1AB0..=0x1AFF
        | 0x1DC0..=0x1DFF
        | 0x20D0..=0x20FF
        | 0xFE20..=0xFE2F
        | 0xFE00..=0xFE0F
        | 0x200D
        | 0x1F3FB..=0x1F3FF
        | 0xE0020..=0xE007F
        | 0xE0100..=0xE01EF)
}

fn is_regional_indicator(c: char) -> bool {
    (0x1F1E6..=0x1F1FF).contains(&u32::from(c))
}

/// The text split into the units a typewriter types one at a time: a code point plus everything
/// that attaches to it (combining marks, variation selectors, skin tones, ZWJ sequences, flag
/// pairs). An approximation of grapheme clusters that is good for CJK, emoji and accents and
/// needs no Unicode tables; the renderer uses the same rule.
pub fn typing_units(text: &str) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    let mut start = 0;
    let mut prev: Option<char> = None;
    // Regional indicators already in the current unit (a flag is two).
    let mut ri = 0;
    for (i, c) in text.char_indices() {
        let attach = match prev {
            None => false,
            Some(p) => {
                joins_previous(c) || p == '\u{200D}' || (is_regional_indicator(c) && ri == 1)
            }
        };
        if !attach && i > 0 {
            out.push(&text[start..i]);
            start = i;
            ri = 0;
        }
        if is_regional_indicator(c) {
            ri += 1;
        }
        prev = Some(c);
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

fn default_box_padding() -> f32 {
    0.4
}

fn default_box_radius() -> f32 {
    0.3
}

fn transparent() -> String {
    "#00000000".into()
}

/// A box behind a text (a text layer's `background`, a text style's box). `padding` and
/// `radius` are fractions of the font size. Without `color` the box has no fill (transparent),
/// which with a `border` frames the text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextBackground {
    #[serde(default = "transparent")]
    pub color: String,
    #[serde(default = "default_box_padding")]
    pub padding: f32,
    #[serde(default = "default_box_radius")]
    pub radius: f32,
    /// A line around the box, following its corner radius.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border: Option<TextBorder>,
}

impl TextBackground {
    /// Border width in px at 1080p (0 without a border).
    pub fn border_px(&self) -> f32 {
        self.border.as_ref().map_or(0.0, |b| b.width.max(0.0))
    }
}

fn default_border_width() -> f32 {
    2.0
}

/// The line around a text box: `color` (alpha allowed) and `width` in px at 1080p.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextBorder {
    pub color: String,
    /// px at 1080p, 0..=16 (0 draws none).
    #[serde(default = "default_border_width")]
    pub width: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeKind {
    #[default]
    Rect,
    Ellipse,
    /// From the box's top-left corner to its bottom-right corner (rotate it for other angles).
    /// `height` 0 is a horizontal line.
    Line,
}

fn default_font_size() -> f32 {
    0.06
}

fn default_weight() -> u16 {
    600
}

fn default_line_height() -> f32 {
    1.2
}

fn default_icon_color() -> String {
    "#fafafa".into()
}

/// An image file from the public dir.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImageLayer {
    /// Path relative to the renderer's public dir.
    pub src: String,
    #[serde(default)]
    pub fit: ImageFit,
    /// The picture fills the box (as `cover`) and moves across what is cropped off, over the
    /// layer's time: a wide picture in a tall box from its left edge to its right (`forward`) or
    /// back, a tall one from top to bottom or back. Any picture, any box, nothing to measure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pan: Option<ImagePan>,
    /// Rounded corners, as a fraction of the frame height.
    #[serde(default)]
    pub corner_radius: f32,
}

/// A block of text. Lines wrap at the box width; without `height` the box is as tall as the
/// text, with `height` the text is centered vertically in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextLayer {
    pub text: String,
    /// Fraction of the frame height.
    #[serde(default = "default_font_size")]
    pub font_size: f32,
    /// Absent: the brand's `text` color, else `#fafafa`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Which brand font: `body` (the default) or `heading`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<FontRole>,
    /// CSS font weight, 100..900 in steps of 100.
    #[serde(default = "default_weight")]
    pub weight: u16,
    #[serde(default)]
    pub align: TextAlign,
    /// Line height as a multiple of the font size.
    #[serde(default = "default_line_height")]
    pub line_height: f32,
    #[serde(default)]
    pub background: Option<TextBackground>,
    /// A ring around the glyphs. Absent: the brand's `text_style.outline`, else none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<TextOutline>,
    /// Absent: the brand's `text_style.shadow`, else none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<TextShadow>,
    /// Words drawn in the accent color, as in the scene text.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub highlights: Vec<String>,
    #[serde(default)]
    pub reveal: TextReveal,
    /// Typing speed of the typewriter reveal, characters per second. Absent:
    /// [`DEFAULT_TYPING_CPS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub typing_cps: Option<f32>,
    /// A blinking cursor after the typed text (typewriter reveal only).
    #[serde(default, skip_serializing_if = "is_false")]
    pub cursor: bool,
}

impl TextLayer {
    /// Outline, box and shadow as drawn: each the layer's own, else the brand's.
    pub fn effective_style(&self, brand: Option<&Brand>) -> TextStyle {
        TextStyle {
            outline: self.outline.clone(),
            background: self.background.clone(),
            shadow: self.shadow.clone(),
        }
        .or(brand.and_then(|b| b.text_style.as_ref()))
    }

    /// How long the typewriter takes to type the whole text, in ms (0 for other reveals).
    pub fn typing_ms(&self) -> u64 {
        if self.reveal != TextReveal::Typewriter {
            return 0;
        }
        let cps = f64::from(self.typing_cps.unwrap_or(DEFAULT_TYPING_CPS));
        (typing_units(&self.text).len() as f64 * 1000.0 / cps).ceil() as u64
    }
}

/// A rectangle, ellipse or line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShapeLayer {
    #[serde(default)]
    pub shape: ShapeKind,
    #[serde(default)]
    pub fill: Option<String>,
    #[serde(default)]
    pub stroke: Option<String>,
    /// Fraction of the frame height. 0 with a `stroke` color draws a 0.004 (about 4 px) stroke.
    #[serde(default)]
    pub stroke_width: f32,
    /// Rounded corners of a rect, as a fraction of the frame height.
    #[serde(default)]
    pub corner_radius: f32,
}

/// An SVG file from the public dir, drawn as a silhouette in one color.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IconLayer {
    /// Path of an `.svg` file relative to the renderer's public dir.
    pub src: String,
    #[serde(default = "default_icon_color")]
    pub color: String,
}

/// Longest lower-third title, in characters.
pub const MAX_LOWER_THIRD_TITLE_CHARS: usize = 120;
/// Longest lower-third subtitle, in characters.
pub const MAX_LOWER_THIRD_SUBTITLE_CHARS: usize = 160;
/// Built-in entrance and exit of a lower third, used when the layer has no `enter` / `exit`.
/// Each is shortened to 40 % / 30 % of the layer's time when the layer is short.
pub const LOWER_THIRD_IN_MS: u64 = 700;
pub const LOWER_THIRD_OUT_MS: u64 = 450;

fn default_lower_third_size() -> f32 {
    0.045
}

fn default_lower_third_background() -> Option<String> {
    Some("#09090bd9".into())
}

/// A name/title strip: an accent bar beside a title and an optional subtitle on a box. Without
/// `height` the box is as tall as its text. Unless the layer has its own `enter` / `exit`, the
/// accent bar grows, the box wipes in from the left and the text slides in; on the way out the
/// box wipes back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LowerThirdLayer {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    /// Title size as a fraction of the frame height; the subtitle is 0.62 of it.
    #[serde(default = "default_lower_third_size")]
    pub font_size: f32,
    /// Title color. Absent: the brand's `text`, else `#fafafa`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Absent: the brand's `muted_text`, else `#d4d4d8`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle_color: Option<String>,
    /// Absent: the brand's `primary`, else `#6366f1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent_color: Option<String>,
    /// Box color; `null` draws no box.
    #[serde(default = "default_lower_third_background")]
    pub background_color: Option<String>,
}

impl LowerThirdLayer {
    /// Built-in (entrance, exit) lengths in ms for a layer shown `span_ms`.
    pub fn builtin_ms(span_ms: u64) -> (u64, u64) {
        (
            LOWER_THIRD_IN_MS.min(span_ms * 2 / 5),
            LOWER_THIRD_OUT_MS.min(span_ms * 3 / 10),
        )
    }
}

/// Largest magnitude of a number a counter, chart or ring shows.
pub const MAX_ABS_NUMBER: f64 = 1e15;
/// Most decimals of a formatted number.
pub const MAX_DECIMALS: u8 = 6;
/// Longest number prefix or suffix, in characters.
pub const MAX_AFFIX_CHARS: usize = 16;

fn ease_out() -> Easing {
    Easing::EaseOut
}

fn default_separator() -> String {
    ",".into()
}

fn default_decimal_mark() -> String {
    ".".into()
}

fn default_counter_size() -> f32 {
    0.12
}

fn default_counter_weight() -> u16 {
    700
}

/// `value` with `decimals` decimals, `separator` between groups of three integer digits and
/// `decimal_mark` before the decimals; `-` before the prefix for negatives (never `-0`). Does not
/// depend on the machine's locale. The renderer's `formatNumber` (`motion/data.ts`) gives the same
/// text except, rarely, for a value exactly halfway between two roundings.
pub fn format_number(
    value: f64,
    decimals: u8,
    separator: &str,
    decimal_mark: &str,
    prefix: &str,
    suffix: &str,
) -> String {
    let fixed = format!("{:.*}", usize::from(decimals), value.abs());
    let (int, frac) = fixed.split_once('.').unwrap_or((&fixed, ""));
    let negative = value < 0.0 && fixed.chars().any(|c| c.is_ascii_digit() && c != '0');
    let mut grouped = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            grouped.push_str(separator);
        }
        grouped.push(c);
    }
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    out.push_str(prefix);
    out.push_str(&grouped);
    if !frac.is_empty() {
        out.push_str(decimal_mark);
        out.push_str(frac);
    }
    out.push_str(suffix);
    out
}

/// A number that counts from `from` to `to` while the layer is shown. One line, no wrapping;
/// without `height` the box is one line tall.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CounterLayer {
    #[serde(default)]
    pub from: f64,
    pub to: f64,
    /// How long the count takes, from the layer's start. Absent: until the layer's exit begins
    /// (its whole time without an exit).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default = "ease_out")]
    pub ease: Easing,
    #[serde(default)]
    pub decimals: u8,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub suffix: String,
    /// Between groups of three digits; empty for none.
    #[serde(default = "default_separator")]
    pub separator: String,
    #[serde(default = "default_decimal_mark")]
    pub decimal_mark: String,
    /// Fraction of the frame height.
    #[serde(default = "default_counter_size")]
    pub font_size: f32,
    /// Absent: the brand's `text`, else `#fafafa`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default = "default_counter_weight")]
    pub weight: u16,
    #[serde(default)]
    pub align: TextAlign,
}

impl CounterLayer {
    /// The text shown for `value`.
    pub fn format(&self, value: f64) -> String {
        format_number(
            value,
            self.decimals,
            &self.separator,
            &self.decimal_mark,
            &self.prefix,
            &self.suffix,
        )
    }
}

/// Frames a count (or a chart/ring animation) of `duration_ms` takes at `fps`, or, without a
/// duration, the layer's frames before its exit. At least 1. Mirrors `countFrames` in
/// `remotion-renderer/src/motion/data.ts`.
pub fn count_frames(layer: &Layer, duration_ms: Option<u64>, scene_ms: u64, fps: u32) -> u64 {
    let frames = |ms: u64| (ms * u64::from(fps) + 500) / 1000;
    let n = match duration_ms {
        Some(ms) => frames(ms),
        None => {
            let span = frames(layer.end_ms_in(scene_ms)).saturating_sub(frames(layer.start_ms));
            span.saturating_sub(layer.exit.map_or(0, |e| frames(e.duration_ms)))
        }
    };
    n.max(1)
}

/// Progress 0..=1 of an animation `n` frames long on layer frame `frame`: 0 on the first frame, 1
/// from frame `n - 1` on.
pub fn frame_progress(frame: u64, n: u64) -> f64 {
    if n <= 1 {
        1.0
    } else {
        (frame as f64 / (n - 1) as f64).min(1.0)
    }
}

/// Most bars of one chart.
pub const MAX_BARS: usize = 12;
/// Longest bar label, in characters.
pub const MAX_BAR_LABEL_CHARS: usize = 40;

fn default_chart_font_size() -> f32 {
    0.032
}

fn default_true() -> bool {
    true
}

fn default_grow_ms() -> u64 {
    800
}

fn default_stagger_ms() -> u64 {
    120
}

fn is_true(v: &bool) -> bool {
    *v
}

/// One bar of a [`BarChartLayer`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChartBar {
    pub label: String,
    /// 0 or more.
    pub value: f64,
    /// Absent: the chart's `color`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChartOrientation {
    /// Bars grow up from a baseline; labels under them.
    #[default]
    Vertical,
    /// Bars grow right; labels in a column on the left.
    Horizontal,
}

/// Bars that grow in one after another. Bar `i` starts `stagger_ms * i` after the layer and grows
/// for `grow_ms` with `ease`; its value label counts up with it. Layout (fractions shared with
/// `remotion-renderer/src/motion/data.ts`): vertical charts keep 1.5 font sizes on top for the
/// values and 1.6 below for the labels; horizontal charts give labels 28 % of the width and values
/// 16 %. Each bar fills 62 % of its slot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BarChartLayer {
    pub bars: Vec<ChartBar>,
    #[serde(default)]
    pub orientation: ChartOrientation,
    /// The value of a full-length bar. Absent: the largest value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// Bar color. Absent: the brand's `primary`, else `#6366f1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Labels and values. Absent: the brand's `muted_text`, else `#e4e4e7`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_color: Option<String>,
    /// Labels and values, fraction of the frame height.
    #[serde(default = "default_chart_font_size")]
    pub font_size: f32,
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub show_values: bool,
    #[serde(default)]
    pub decimals: u8,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub suffix: String,
    #[serde(default = "default_grow_ms")]
    pub grow_ms: u64,
    #[serde(default = "default_stagger_ms")]
    pub stagger_ms: u64,
    #[serde(default = "ease_out")]
    pub ease: Easing,
}

impl BarChartLayer {
    /// The value label of `value` (`,` thousands, `.` decimals).
    pub fn format(&self, value: f64) -> String {
        format_number(value, self.decimals, ",", ".", &self.prefix, &self.suffix)
    }
}

/// Longest custom ring label, in characters.
pub const MAX_RING_LABEL_CHARS: usize = 24;

fn default_track_color() -> String {
    "#ffffff26".into()
}

fn default_ring_thickness() -> f32 {
    0.12
}

/// A ring that fills clockwise from the top, from `from` to `value` (fractions of a full ring)
/// over `duration_ms` (default: the layer's time before its exit). The ring is the largest circle
/// that fits the box, centered; `thickness` is a fraction of its diameter. The center shows the
/// animated percentage, or `label`, or nothing (`show_label: false`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProgressRingLayer {
    /// 0..=1.
    pub value: f64,
    /// 0..=1, where the fill starts.
    #[serde(default)]
    pub from: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default = "ease_out")]
    pub ease: Easing,
    /// Absent: the brand's `primary`, else `#6366f1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default = "default_track_color")]
    pub track_color: String,
    #[serde(default = "default_ring_thickness")]
    pub thickness: f32,
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub show_label: bool,
    /// Custom center text instead of the percentage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Decimals of the percentage.
    #[serde(default)]
    pub decimals: u8,
    /// Absent: the brand's `text`, else `#fafafa`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_color: Option<String>,
}

impl ProgressRingLayer {
    /// The center text for a filled fraction `fraction` (custom label or percentage).
    pub fn label_text(&self, fraction: f64) -> String {
        match &self.label {
            Some(l) => l.clone(),
            None => format_number(fraction * 100.0, self.decimals, ",", ".", "", "%"),
        }
    }
}

/// Most video layers one scene may have (each one is decoded for every frame it is shown).
pub const MAX_VIDEO_LAYERS: usize = 4;
/// Slowest and fastest clip speed.
pub const MIN_CLIP_SPEED: f32 = 0.25;
pub const MAX_CLIP_SPEED: f32 = 4.0;
/// File extensions a clip may have (lower case).
pub const CLIP_EXTENSIONS: [&str; 4] = ["mp4", "mov", "m4v", "webm"];

/// What a clip does when, trimmed and at its speed, it is shorter than its scene or layer. When it
/// is longer it is always cut at the end of the scene or layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FitTime {
    /// Holds the clip's last frame.
    #[default]
    Freeze,
    /// Starts the clip again from its first (trimmed) frame.
    Loop,
    /// Changes the speed so the clip ends exactly with the scene or layer (`speed` is ignored).
    Stretch,
}

fn default_speed() -> f32 {
    1.0
}

fn is_default_fit_time(v: &FitTime) -> bool {
    *v == FitTime::Freeze
}

fn is_default_fit(v: &ImageFit) -> bool {
    *v == ImageFit::Cover
}

/// A video file (mp4, mov, m4v or webm) from the public dir, trimmed, at a speed, fitted to the
/// time of its scene (as `scene.video`) or layer (as a `video` layer). The clip's own frame `n`
/// (after trim and speed) is shown on scene or layer frame `n`; see [`FitTime`] for the rest.
///
/// The renderer always draws it muted. With `volume` above 0 its sound (trimmed, at the speed,
/// looped with the picture) is mixed into the soundtrack and ducks the music like narration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoClip {
    /// Path relative to the renderer's public dir.
    pub src: String,
    /// Where the clip starts in the file, in ms.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub trim_start_ms: u64,
    /// Where the clip ends in the file, in ms. Absent: the end of the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim_end_ms: Option<u64>,
    /// Playback speed, 0.25..=4 (2 = twice as fast). Ignored with `fit_time: stretch`.
    #[serde(default = "default_speed", skip_serializing_if = "is_one")]
    pub speed: f32,
    #[serde(default, skip_serializing_if = "is_default_fit_time")]
    pub fit_time: FitTime,
    /// How the picture fills its box (the frame, for a scene background).
    #[serde(default, skip_serializing_if = "is_default_fit")]
    pub fit: ImageFit,
    /// Loudness of the clip's own sound, 0..=1. 0 (the default) is muted.
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub volume: f32,
}

impl VideoClip {
    /// A clip of `src` with every other field at its default.
    pub fn new(src: impl Into<String>) -> Self {
        Self {
            src: src.into(),
            trim_start_ms: 0,
            trim_end_ms: None,
            speed: 1.0,
            fit_time: FitTime::Freeze,
            fit: ImageFit::Cover,
            volume: 0.0,
        }
    }

    /// The speed the clip plays at when it fills `span_ms` and its trimmed part of the file is
    /// `source_ms` long: `source_ms / span_ms` for `stretch`, else `speed`.
    pub fn effective_speed(&self, source_ms: u64, span_ms: u64) -> f64 {
        match self.fit_time {
            FitTime::Stretch if span_ms > 0 && source_ms > 0 => source_ms as f64 / span_ms as f64,
            _ => f64::from(self.speed),
        }
    }
}

/// Frames the clip has on the output timeline: its trimmed part of `source_ms`, at `speed`, at
/// `fps`, rounded to the nearest frame and at least 1. Mirrors `clipFrames` in
/// `remotion-renderer/src/motion/video.ts`.
pub fn clip_frames(source_ms: u64, speed: f64, fps: u32) -> u64 {
    ((source_ms as f64 / speed * f64::from(fps) / 1000.0).round() as u64).max(1)
}

/// The clip's own frame shown on frame `frame` of its scene or layer, for a clip `clip_frames`
/// long (see [`clip_frames`]): held on the last frame (`freeze`, `stretch`) or wrapped around
/// (`loop`). Mirrors `clipFrameAt` in `remotion-renderer/src/motion/video.ts`.
pub fn clip_frame_at(frame: u64, clip_frames: u64, fit_time: FitTime) -> u64 {
    let n = clip_frames.max(1);
    match fit_time {
        FitTime::Loop => frame % n,
        FitTime::Freeze | FitTime::Stretch => frame.min(n - 1),
    }
}

/// Why a clip's fields are not valid, as messages (path, extension, trim, speed, volume).
pub fn clip_problems(clip: &VideoClip) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(p) = crate::validation::asset_path_problem(&clip.src) {
        out.push(format!("src: {p}"));
    } else if !crate::media_ref::is_asset_ref(&clip.src) {
        let ext = clip
            .src
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default();
        if !CLIP_EXTENSIONS.contains(&ext.as_str()) {
            out.push(format!(
                "a video's src must be a .{} file",
                CLIP_EXTENSIONS.join(", .")
            ));
        }
    }
    if let Some(end) = clip.trim_end_ms {
        if end <= clip.trim_start_ms {
            out.push(format!(
                "trim_end_ms ({end}) must be after trim_start_ms ({})",
                clip.trim_start_ms
            ));
        }
    }
    if clip.trim_start_ms > MAX_CLIP_TRIM_MS
        || clip.trim_end_ms.is_some_and(|e| e > MAX_CLIP_TRIM_MS)
    {
        out.push(format!(
            "trim times must be at most {MAX_CLIP_TRIM_MS} ms (6 hours)"
        ));
    }
    if !(clip.speed.is_finite() && (MIN_CLIP_SPEED..=MAX_CLIP_SPEED).contains(&clip.speed)) {
        out.push(format!(
            "speed must be between {MIN_CLIP_SPEED} and {MAX_CLIP_SPEED}, got {}",
            clip.speed
        ));
    }
    if !(clip.volume.is_finite() && (0.0..=1.0).contains(&clip.volume)) {
        out.push(format!(
            "volume must be between 0 and 1, got {}",
            clip.volume
        ));
    }
    out
}

/// Latest trim time accepted, in ms (6 hours).
pub const MAX_CLIP_TRIM_MS: u64 = 6 * 3_600_000;

/// One of the animations of `remotion-renderer/src/animations/catalog.json`, with the user's words
/// and pictures in its slots, in the order the catalogue lists them ("": the slot is left empty, a
/// picture then shows the one that comes with it). It fills the frame.
///
/// An animation is drawn for the times of one recording. `cues` say when what is said at a time of
/// the catalogue (seconds) is said in this scene, so that every movement falls on its word: in ms
/// from the layer's start, or with `cue_parts` in parts of its length (0..1), while the voice's
/// length is not known yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnimationLayer {
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub texts: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<String>,
    /// The audience wears graduation caps.
    #[serde(default, skip_serializing_if = "is_false")]
    pub caps: bool,
    /// The language of `texts` (`zh`, `ja`, `en`): it chooses the font.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cues: Vec<[f64; 2]>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub cue_parts: bool,
}

pub const MAX_ANIMATION_TEXTS: usize = 12;
pub const MAX_ANIMATION_TEXT_CHARS: usize = 120;
pub const MAX_ANIMATION_PICTURES: usize = 4;
pub const MAX_ANIMATION_CUES: usize = 40;

/// What a layer draws, tagged by `kind` in the JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LayerContent {
    Image(ImageLayer),
    Text(TextLayer),
    Shape(ShapeLayer),
    Icon(IconLayer),
    LowerThird(LowerThirdLayer),
    Counter(CounterLayer),
    BarChart(BarChartLayer),
    ProgressRing(ProgressRingLayer),
    Video(VideoClip),
    Animation(AnimationLayer),
}

impl LayerContent {
    /// The `kind` tag.
    pub fn kind(&self) -> &'static str {
        match self {
            LayerContent::Image(_) => "image",
            LayerContent::Text(_) => "text",
            LayerContent::Shape(_) => "shape",
            LayerContent::Icon(_) => "icon",
            LayerContent::LowerThird(_) => "lower_third",
            LayerContent::Counter(_) => "counter",
            LayerContent::BarChart(_) => "bar_chart",
            LayerContent::ProgressRing(_) => "progress_ring",
            LayerContent::Video(_) => "video",
            LayerContent::Animation(_) => "animation",
        }
    }

    /// Kinds whose box may leave out `height` (it is then as tall as the content).
    pub fn auto_height(&self) -> bool {
        matches!(
            self,
            LayerContent::Text(_) | LayerContent::LowerThird(_) | LayerContent::Counter(_)
        )
    }

    /// The asset files the layer draws.
    pub fn assets(&self) -> Vec<&str> {
        match self {
            LayerContent::Image(l) => vec![&l.src],
            LayerContent::Icon(l) => vec![&l.src],
            LayerContent::Video(l) => vec![&l.src],
            LayerContent::Animation(l) => l.pictures.iter().map(String::as_str).filter(|p| !p.is_empty()).collect(),
            _ => Vec::new(),
        }
    }
}

fn default_opacity() -> f32 {
    1.0
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

fn is_zero_i32(v: &i32) -> bool {
    *v == 0
}

fn is_zero_f32(v: &f32) -> bool {
    *v == 0.0
}

fn is_one(v: &f32) -> bool {
    *v == 1.0
}

fn is_default_anchor(v: &Anchor) -> bool {
    *v == Anchor::TopLeft
}

/// One layer of a scene (see the module docs for units and stacking).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    /// Unique within the scene.
    pub id: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    /// Required except for text, whose box is then as tall as its text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    #[serde(default, skip_serializing_if = "is_default_anchor")]
    pub anchor: Anchor,
    /// Stacking order: below the scene text when negative, above it otherwise.
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub z: i32,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub start_ms: u64,
    /// Absent: until the scene ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_ms: Option<u64>,
    #[serde(default = "default_opacity", skip_serializing_if = "is_one")]
    pub opacity: f32,
    /// Clockwise, in degrees, about the box center.
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub rotation: f32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keyframes: Vec<Keyframe>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enter: Option<LayerAnimation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<LayerAnimation>,
    /// The words of the scene's narration this layer starts on (a row's highlight on the row's
    /// sentence). Where the narration is synthesized and its words are known, `resolve` moves the
    /// layer onto them ([`crate::cue_timing`]); otherwise the layer keeps its own times.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cue: Option<String>,
    #[serde(flatten)]
    pub content: LayerContent,
}

impl Layer {
    /// End of the layer in ms from the scene start, for a scene of `scene_ms`.
    pub fn end_ms_in(&self, scene_ms: u64) -> u64 {
        self.end_ms.unwrap_or(scene_ms)
    }
}

/// `#rgb`, `#rrggbb` or `#rrggbbaa`.
pub fn is_hex_color(s: &str) -> bool {
    let Some(hex) = s.strip_prefix('#') else {
        return false;
    };
    matches!(hex.len(), 3 | 6 | 8) && hex.chars().all(|c| c.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimal_layers_get_defaults() {
        let l: Layer = serde_json::from_str(
            r#"{"id":"t","kind":"text","x":0.1,"y":0.2,"width":0.5,"text":"hi"}"#,
        )
        .unwrap();
        assert_eq!(l.anchor, Anchor::TopLeft);
        assert_eq!(l.opacity, 1.0);
        assert_eq!(l.height, None);
        let LayerContent::Text(t) = &l.content else {
            panic!("text")
        };
        assert_eq!(t.font_size, 0.06);
        assert_eq!(t.color, None);
        assert_eq!(t.font, None);
        assert_eq!(t.weight, 600);
        assert_eq!(t.align, TextAlign::Center);
        let l: Layer = serde_json::from_str(
            r##"{"id":"s","kind":"shape","x":0,"y":0,"width":1,"height":0.1,"fill":"#000"}"##,
        )
        .unwrap();
        assert!(matches!(&l.content, LayerContent::Shape(s) if s.shape == ShapeKind::Rect));
    }

    #[test]
    fn layers_round_trip_without_default_keys() {
        let json = r##"{"id":"logo","x":0.5,"y":0.5,"width":0.1,"height":0.1,"anchor":"center","z":-1,"start_ms":200,"end_ms":900,"enter":{"kind":"pop","duration_ms":300},"kind":"icon","src":"assets/icons/star.svg","color":"#ffcc00"}"##;
        let l: Layer = serde_json::from_str(json).unwrap();
        assert_eq!(l.content.kind(), "icon");
        assert_eq!(l.content.assets(), ["assets/icons/star.svg"]);
        let back = serde_json::to_string(&l).unwrap();
        let again: Layer = serde_json::from_str(&back).unwrap();
        assert_eq!(again, l);
        assert!(!back.contains("rotation"));
        assert!(!back.contains("opacity"));
    }

    #[test]
    fn unknown_kind_is_a_parse_error() {
        assert!(serde_json::from_str::<Layer>(
            r#"{"id":"x","kind":"film","x":0,"y":0,"width":1,"height":1,"src":"a.mp4"}"#
        )
        .is_err());
    }

    #[test]
    fn video_layers_get_defaults_and_round_trip_without_default_keys() {
        let json = r#"{"id":"v","x":0.1,"y":0.1,"width":0.3,"height":0.3,"kind":"video","src":"assets/clips/a.mp4"}"#;
        let l: Layer = serde_json::from_str(json).unwrap();
        let LayerContent::Video(v) = &l.content else {
            panic!("video")
        };
        assert_eq!(*v, VideoClip::new("assets/clips/a.mp4"));
        assert_eq!(l.content.assets(), ["assets/clips/a.mp4"]);
        assert_eq!(serde_json::to_string(&l).unwrap(), json);
        let full = r#"{"src":"c.mov","trim_start_ms":500,"trim_end_ms":2500,"speed":2.0,"fit_time":"loop","fit":"contain","volume":0.5}"#;
        let clip: VideoClip = serde_json::from_str(full).unwrap();
        assert_eq!(clip.fit_time, FitTime::Loop);
        assert_eq!(clip.fit, ImageFit::Contain);
        assert_eq!(serde_json::to_string(&clip).unwrap(), full);
    }

    #[test]
    fn clip_frame_math() {
        // 2 s of source at 2x = 1 s = 30 frames; at 0.5x = 120 frames.
        assert_eq!(clip_frames(2_000, 2.0, 30), 30);
        assert_eq!(clip_frames(2_000, 0.5, 30), 120);
        assert_eq!(clip_frames(10, 4.0, 30), 1, "never 0 frames");
        assert_eq!(clip_frame_at(0, 30, FitTime::Freeze), 0);
        assert_eq!(clip_frame_at(29, 30, FitTime::Freeze), 29);
        assert_eq!(clip_frame_at(75, 30, FitTime::Freeze), 29);
        assert_eq!(clip_frame_at(75, 30, FitTime::Loop), 15);
        assert_eq!(clip_frame_at(30, 30, FitTime::Loop), 0);
        let mut c = VideoClip::new("a.mp4");
        c.speed = 2.0;
        assert_eq!(c.effective_speed(3_000, 6_000), 2.0);
        c.fit_time = FitTime::Stretch;
        assert_eq!(c.effective_speed(3_000, 6_000), 0.5);
    }

    #[test]
    fn clip_rules() {
        assert!(clip_problems(&VideoClip::new("assets/clips/a.MP4")).is_empty());
        assert!(clip_problems(&VideoClip::new("a.webm")).is_empty());
        let msgs = clip_problems(&VideoClip::new("a.gif"));
        assert_eq!(
            msgs,
            ["a video's src must be a .mp4, .mov, .m4v, .webm file"]
        );
        assert_eq!(clip_problems(&VideoClip::new("../a.mp4")).len(), 1);
        let bad = VideoClip {
            trim_start_ms: 1_000,
            trim_end_ms: Some(1_000),
            speed: 5.0,
            volume: 1.5,
            ..VideoClip::new("a.mp4")
        };
        let msgs = clip_problems(&bad);
        assert_eq!(msgs.len(), 3, "{msgs:?}");
        let nan = VideoClip {
            speed: f32::NAN,
            ..VideoClip::new("a.mp4")
        };
        assert_eq!(clip_problems(&nan).len(), 1);
    }

    #[test]
    fn typing_units_keep_emoji_accents_and_flags_whole() {
        assert_eq!(typing_units("abc"), ["a", "b", "c"]);
        assert_eq!(typing_units("你好，世界"), ["你", "好", "，", "世", "界"]);
        // e + combining acute, thumbs up + skin tone, family ZWJ sequence, flag, keycap.
        let s = "e\u{301}👍🏽👨\u{200D}👩\u{200D}👧🇯🇵1\u{FE0F}\u{20E3}!";
        let u = typing_units(s);
        assert_eq!(u.len(), 6, "{u:?}");
        assert_eq!(u.concat(), s);
        assert_eq!(u[3], "🇯🇵");
        // Two flags in a row are two units.
        assert_eq!(typing_units("🇯🇵🇫🇷").len(), 2);
        assert!(typing_units("").is_empty());
    }

    #[test]
    fn typewriter_fields_default_and_time() {
        let mut t: Layer = serde_json::from_str(
            r#"{"id":"t","kind":"text","x":0,"y":0,"width":1,"text":"你好世界!","reveal":"typewriter"}"#,
        )
        .unwrap();
        let LayerContent::Text(text) = &mut t.content else {
            panic!()
        };
        assert_eq!(text.typing_cps, None);
        assert!(!text.cursor);
        assert_eq!(text.typing_ms(), 250); // 5 units at 20 cps
        text.typing_cps = Some(3.0);
        assert_eq!(text.typing_ms(), 1667);
        let json = serde_json::to_string(&t).unwrap();
        assert!(!json.contains("cursor"));
    }

    #[test]
    fn numbers_are_formatted_without_a_locale() {
        assert_eq!(
            format_number(1234567.891, 2, ",", ".", "$", ""),
            "$1,234,567.89"
        );
        assert_eq!(
            format_number(1234567.0, 0, " ", ",", "", " €"),
            "1 234 567 €"
        );
        assert_eq!(format_number(999.0, 0, ",", ".", "", ""), "999");
        assert_eq!(format_number(1000.0, 0, ",", ".", "", ""), "1,000");
        assert_eq!(format_number(-1500.26, 1, ".", ",", "", "%"), "-1.500,3%");
        assert_eq!(format_number(-0.004, 2, ",", ".", "", ""), "0.00");
        assert_eq!(format_number(0.0, 0, ",", ".", "", ""), "0");
        assert_eq!(format_number(12345.0, 0, "", ".", "", ""), "12345");
        assert_eq!(
            format_number(1e15, 0, ",", ".", "", ""),
            "1,000,000,000,000,000"
        );
    }

    #[test]
    fn count_frames_default_to_the_time_before_the_exit() {
        let l: Layer = serde_json::from_str(
            r#"{"id":"c","kind":"counter","x":0,"y":0,"width":0.3,"to":100,"start_ms":1000,"end_ms":4000,"exit":{"kind":"fade","duration_ms":500}}"#,
        )
        .unwrap();
        assert_eq!(count_frames(&l, None, 5000, 30), 75);
        assert_eq!(count_frames(&l, Some(1000), 5000, 30), 30);
        assert_eq!(frame_progress(0, 30), 0.0);
        assert_eq!(frame_progress(29, 30), 1.0);
        assert_eq!(frame_progress(100, 30), 1.0);
        assert_eq!(frame_progress(0, 1), 1.0);
        let LayerContent::Counter(c) = &l.content else {
            panic!()
        };
        assert_eq!(c.ease, Easing::EaseOut);
        assert_eq!(c.format(1234.0), "1,234");
    }

    #[test]
    fn hex_colors() {
        for ok in ["#fff", "#FFFFFF", "#11223344"] {
            assert!(is_hex_color(ok), "{ok}");
        }
        for bad in ["fff", "#ffff", "#ggg", "red", "#1234567", ""] {
            assert!(!is_hex_color(bad), "{bad}");
        }
    }
}
