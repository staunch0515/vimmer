//! Text that would overflow its place gets a smaller font (a remake brings text of any length
//! into scenes designed for a typical one).
//!
//! The room of a text layer is its `height` when it has one, else the space down to the next
//! text below it (overlapping it sideways) or to the bottom margin. How many lines a text takes
//! is estimated from character widths (CJK one em, Latin letters about half an em) with greedy
//! wrapping at spaces; the estimate errs on the wide side. A text that does not fit is made
//! smaller in steps of 5%, down to [`MIN_SCALE`] of its size; what still does not fit is reported.

use serde_json::Value;

pub const MIN_SCALE: f32 = 0.65;
const BOTTOM: f32 = 0.96;

fn em(c: char) -> f32 {
    match c as u32 {
        0x3000..=0x9fff | 0xf900..=0xfaff | 0xff00..=0xffef | 0xac00..=0xd7af => 1.0,
        _ if c == ' ' => 0.28,
        _ if c.is_ascii_uppercase() => 0.66,
        _ if c.is_ascii_digit() => 0.57,
        _ if c.is_ascii_punctuation() => 0.32,
        _ if c.is_alphabetic() => 0.55,
        _ => 0.6,
    }
}

/// Lines `text` takes at `font_px` in a box `width_px` wide (greedy wrap; CJK breaks anywhere).
pub fn lines(text: &str, font_px: f32, width_px: f32) -> usize {
    let mut total = 0;
    for para in text.split('\n') {
        let mut n = 1;
        let mut x = 0.0f32;
        // Words (with their trailing space) and single CJK characters.
        let mut pieces: Vec<String> = Vec::new();
        let mut word = String::new();
        for c in para.chars() {
            if em(c) >= 1.0 {
                if !word.is_empty() {
                    pieces.push(std::mem::take(&mut word));
                }
                pieces.push(c.to_string());
            } else {
                word.push(c);
                if c == ' ' {
                    pieces.push(std::mem::take(&mut word));
                }
            }
        }
        if !word.is_empty() {
            pieces.push(word);
        }
        for p in pieces {
            let w: f32 = p.chars().map(em).sum::<f32>() * font_px;
            if x > 0.0 && x + w.min(width_px) > width_px * 1.001 {
                n += 1;
                x = 0.0;
            }
            // A piece longer than the line wraps by itself.
            if w > width_px {
                n += (w / width_px).floor() as usize;
                x = w % width_px;
            } else {
                x += w;
            }
        }
        total += n;
    }
    total
}

fn f(l: &Value, k: &str, d: f32) -> f32 {
    l[k].as_f64().map_or(d, |v| v as f32)
}

/// The room (fraction of the frame height) of text layer `i` of `layers`.
fn room(layers: &[Value], i: usize) -> Option<f32> {
    let l = &layers[i];
    if let Some(h) = l["height"].as_f64() {
        return Some(h as f32);
    }
    if l["anchor"].as_str().unwrap_or("top_left") != "top_left" {
        return None;
    }
    let (x, y, w) = (f(l, "x", 0.0), f(l, "y", 0.0), f(l, "width", 1.0));
    let below = layers
        .iter()
        .enumerate()
        .filter(|(j, o)| *j != i && o["kind"] == "text")
        .filter(|(_, o)| {
            let (ox, ow) = (f(o, "x", 0.0), f(o, "width", 1.0));
            let anchored = o["anchor"].as_str().unwrap_or("top_left") == "center";
            let (ox, ow) = if anchored { (ox - ow / 2.0, ow) } else { (ox, ow) };
            ox < x + w && ox + ow > x
        })
        .map(|(_, o)| f(o, "y", 1.0))
        .filter(|oy| *oy > y + 0.005)
        .fold(BOTTOM, f32::min);
    Some(below - y - 0.01)
}

/// For each text layer of `scene` that would overflow at its size: (layer id, a smaller size
/// that fits, or the smallest tried when none does, and whether it fits).
pub fn shrink(scene: &Value, frame: (u32, u32)) -> Vec<(String, f32, bool)> {
    let (fw, fh) = (frame.0 as f32, frame.1 as f32);
    let Some(layers) = scene["layers"].as_array() else { return Vec::new() };
    let mut out = Vec::new();
    for (i, l) in layers.iter().enumerate() {
        if l["kind"] != "text" {
            continue;
        }
        let Some(text) = l["text"].as_str() else { continue };
        // A mark or a number (a quotation mark, a row's number) is the design's, not content.
        if text.chars().count() <= 2 {
            continue;
        }
        let Some(room) = room(layers, i) else { continue };
        let size = f(l, "font_size", 0.06);
        let lh = f(l, "line_height", 1.2);
        let width = f(l, "width", 1.0) * fw;
        let need = |s: f32| lines(text, s * fh, width) as f32 * s * fh * lh;
        if need(size) <= room * fh {
            continue;
        }
        let mut scale = 1.0;
        while scale > MIN_SCALE + 1e-3 && need(size * scale) > room * fh {
            scale -= 0.05;
        }
        let s = size * scale;
        out.push((l["id"].as_str().unwrap_or("").to_string(), (s * 10_000.0).round() / 10_000.0, need(s) <= room * fh));
    }
    out
}

/// Applies [`shrink`] to a plain scene; returns the layers that still do not fit.
pub fn fit_scene(scene: &mut Value, frame: (u32, u32)) -> Vec<String> {
    let changes = shrink(scene, frame);
    let mut still = Vec::new();
    if let Some(layers) = scene["layers"].as_array_mut() {
        for (id, size, fits) in changes {
            if let Some(l) = layers.iter_mut().find(|l| l["id"] == id.as_str()) {
                l["font_size"] = serde_json::json!(size);
            }
            if !fits {
                still.push(id);
            }
        }
    }
    still
}
