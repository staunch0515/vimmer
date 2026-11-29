//! The contact sheet: every shot's frame in one picture, with its number, start, length and
//! how it starts, so a person can check a breakdown at a glance. A shot with steps has each
//! step's region outlined on its frame, numbered in order. Labels are drawn with a tiny
//! built-in bitmap font (no font files needed).

use std::path::Path;

use image::{imageops, Rgb, RgbImage};

use super::shots::StartKind;
use super::Breakdown;
use crate::MediaError;

/// 3x5 glyphs, rows top to bottom, `#` lit.
fn glyph(c: char) -> [&'static str; 5] {
    match c.to_ascii_uppercase() {
        '0' => ["###", "#.#", "#.#", "#.#", "###"],
        '1' => [".#.", "##.", ".#.", ".#.", "###"],
        '2' => ["###", "..#", "###", "#..", "###"],
        '3' => ["###", "..#", ".##", "..#", "###"],
        '4' => ["#.#", "#.#", "###", "..#", "..#"],
        '5' => ["###", "#..", "###", "..#", "###"],
        '6' => ["###", "#..", "###", "#.#", "###"],
        '7' => ["###", "..#", ".#.", ".#.", ".#."],
        '8' => ["###", "#.#", "###", "#.#", "###"],
        '9' => ["###", "#.#", "###", "..#", "###"],
        '#' => ["#.#", "###", "#.#", "###", "#.#"],
        '.' => ["...", "...", "...", "...", ".#."],
        ':' => ["...", ".#.", "...", ".#.", "..."],
        '+' => ["...", ".#.", "###", ".#.", "..."],
        '-' => ["...", "...", "###", "...", "..."],
        'A' => [".#.", "#.#", "###", "#.#", "#.#"],
        'C' => ["###", "#..", "#..", "#..", "###"],
        'D' => ["##.", "#.#", "#.#", "#.#", "##."],
        'E' => ["###", "#..", "##.", "#..", "###"],
        'F' => ["###", "#..", "##.", "#..", "#.."],
        'I' => ["###", ".#.", ".#.", ".#.", "###"],
        'L' => ["#..", "#..", "#..", "#..", "###"],
        'N' => ["##.", "#.#", "#.#", "#.#", "#.#"],
        'O' => ["###", "#.#", "#.#", "#.#", "###"],
        'P' => ["###", "#.#", "###", "#..", "#.."],
        'R' => ["##.", "#.#", "##.", "#.#", "#.#"],
        'S' => ["###", "#..", "###", "..#", "###"],
        'T' => ["###", ".#.", ".#.", ".#.", ".#."],
        'U' => ["#.#", "#.#", "#.#", "#.#", "###"],
        'V' => ["#.#", "#.#", "#.#", "#.#", ".#."],
        'W' => ["#.#", "#.#", "###", "###", "#.#"],
        '?' => ["###", "..#", ".##", "...", ".#."],
        _ => ["...", "...", "...", "...", "..."],
    }
}

/// Draws `text` at (x, y) with pixels `scale` px square.
pub fn draw_text(img: &mut RgbImage, x: u32, y: u32, scale: u32, text: &str, color: Rgb<u8>) {
    let mut cx = x;
    for c in text.chars() {
        for (row, bits) in glyph(c).iter().enumerate() {
            for (col, b) in bits.chars().enumerate() {
                if b != '#' {
                    continue;
                }
                for dy in 0..scale {
                    for dx in 0..scale {
                        let (px, py) = (cx + col as u32 * scale + dx, y + row as u32 * scale + dy);
                        if px < img.width() && py < img.height() {
                            img.put_pixel(px, py, color);
                        }
                    }
                }
            }
        }
        cx += 4 * scale;
    }
}

fn kind_label(k: StartKind) -> (&'static str, Rgb<u8>) {
    match k {
        StartKind::Start => ("START", Rgb([200, 200, 200])),
        StartKind::Cut => ("CUT", Rgb([255, 255, 255])),
        StartKind::Dissolve => ("DISSOLVE", Rgb([120, 180, 255])),
        StartKind::Fade => ("FADE", Rgb([180, 180, 180])),
        StartKind::Wipe => ("WIPE", Rgb([255, 170, 80])),
        StartKind::Transition => ("TRANS", Rgb([120, 230, 140])),
    }
}

fn secs(ms: u64) -> String {
    let s = ms as f64 / 1000.0;
    if s >= 60.0 {
        format!("{}:{:04.1}", (s / 60.0) as u64, s % 60.0)
    } else {
        format!("{s:.1}")
    }
}

/// Colours of the steps' outlines, in turn.
const STEP_COLORS: [Rgb<u8>; 5] = [Rgb([255, 64, 64]), Rgb([40, 200, 255]), Rgb([60, 220, 90]), Rgb([255, 190, 0]), Rgb([230, 80, 255])];

/// A 2 px rectangle outline from (x0, y0) to (x1, y1), inclusive.
fn outline(img: &mut RgbImage, x0: u32, y0: u32, x1: u32, y1: u32, color: Rgb<u8>) {
    for t in 0..2 {
        for x in x0..=x1 {
            for y in [y0 + t, y1.saturating_sub(t)] {
                if x < img.width() && y < img.height() {
                    img.put_pixel(x, y, color);
                }
            }
        }
        for y in y0..=y1 {
            for x in [x0 + t, x1.saturating_sub(t)] {
                if x < img.width() && y < img.height() {
                    img.put_pixel(x, y, color);
                }
            }
        }
    }
}

/// Writes the contact sheet of `doc` (frames read from `dir`) to `out` as JPEG.
pub fn write_contact_sheet(doc: &Breakdown, dir: &Path, out: &Path) -> Result<(), MediaError> {
    let portrait = doc.video.height > doc.video.width;
    let (tile_w, cols) = if portrait { (180u32, 6u32) } else { (320u32, 4u32) };
    let aspect = doc.video.height.max(1) as f64 / doc.video.width.max(1) as f64;
    let tile_h = (tile_w as f64 * aspect).round() as u32;
    let label_h = 34u32;
    let gap = 6u32;
    let n = doc.shots.len().max(1) as u32;
    let rows = n.div_ceil(cols);
    let cols_used = n.min(cols);
    let width = cols_used * (tile_w + gap) + gap;
    let height = rows * (tile_h + label_h + gap) + gap;
    let mut sheet = RgbImage::from_pixel(width, height, Rgb([24, 24, 28]));
    for (i, shot) in doc.shots.iter().enumerate() {
        let (c, r) = (i as u32 % cols, i as u32 / cols);
        let (x, y) = (gap + c * (tile_w + gap), gap + r * (tile_h + label_h + gap));
        if let Ok(img) = image::open(dir.join(&shot.frame.file)) {
            let small = imageops::resize(&img.to_rgb8(), tile_w, tile_h, imageops::FilterType::Triangle);
            imageops::replace(&mut sheet, &small, x as i64, y as i64);
        }
        for st in &shot.steps {
            let color = STEP_COLORS[(st.index - 1) % STEP_COLORS.len()];
            let px = |f: f32, len: u32| ((f.clamp(0.0, 1.0) * len as f32).round() as u32).min(len - 1);
            let (x0, y0) = (x + px(st.region.x, tile_w), y + px(st.region.y, tile_h));
            let (x1, y1) = (x + px(st.region.x + st.region.w, tile_w), y + px(st.region.y + st.region.h, tile_h));
            outline(&mut sheet, x0, y0, x1, y1, color);
            draw_text(&mut sheet, x0 + 3, y0 + 3, 2, &st.index.to_string(), color);
        }
        let (kind, color) = kind_label(shot.starts.kind);
        let ly = y + tile_h + 4;
        draw_text(&mut sheet, x + 2, ly, 2, &format!("{}  AT {}S", shot.index, secs(shot.start_ms)), Rgb([255, 255, 255]));
        let mut second = format!("{}S {kind}", secs(shot.duration_ms));
        if shot.starts.transition_ms > 0 {
            second.push_str(&format!(" {}", secs(shot.starts.transition_ms)));
        }
        if shot.confidence < 0.5 {
            second.push_str(" ?");
        }
        if !shot.steps.is_empty() {
            second.push_str(&format!(" {} STEPS", shot.steps.len()));
        }
        draw_text(&mut sheet, x + 2, ly + 14, 2, &second, color);
    }
    let mut file = std::io::BufWriter::new(std::fs::File::create(out)?);
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut file, 85).encode_image(&sheet)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_drawn_inside_the_picture() {
        let mut img = RgbImage::new(40, 12);
        draw_text(&mut img, 1, 1, 2, "#1 CUT", Rgb([255, 255, 255]));
        let lit = img.pixels().filter(|p| p.0[0] == 255).count();
        assert!(lit > 20);
        assert_eq!(secs(61_500), "1:01.5");
        assert_eq!(secs(4_000), "4.0");
        let mut img = RgbImage::new(20, 20);
        outline(&mut img, 2, 2, 10, 8, Rgb([255, 0, 0]));
        assert_eq!(img.get_pixel(2, 5).0, [255, 0, 0]);
        assert_eq!(img.get_pixel(6, 5).0, [0, 0, 0]);
    }
}
