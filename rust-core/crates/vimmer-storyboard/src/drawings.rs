//! The illustrations drawn in a web page: `<svg>` in its HTML, or an SVG file it shows. They have
//! no address of their own or none that ffmpeg reads, so they are drawn here, in the page's
//! colours, on a ground they can be seen on, and are pictures like any other from then on.
//!
//! Icons are left out: a small drawing area, little to draw, or a single colour.

use std::collections::{BTreeSet, HashMap};

use image::{Rgb, RgbImage};
use regex::Regex;
use resvg::{tiny_skia, usvg};
use scraper::{node::Node, ElementRef, Html, Selector};

/// The longest side of a picture made from a drawing.
const SIDE: u32 = 1600;
/// What is shorter than this is an icon.
const MIN_BYTES: usize = 2000;
/// So is what is drawn in a smaller area (in the drawing's own units).
const MIN_AREA_SIDE: f32 = 120.0;
/// And what has fewer shapes: a number in a circle.
const MIN_SHAPES: usize = 8;

/// One drawing of a page.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawing {
    /// Where its tag starts in the page's HTML.
    pub at: usize,
    /// What the page calls it; often empty.
    pub alt: String,
    /// The drawing as an SVG document, colours filled in.
    pub svg: String,
}

/// The CSS variables of the page's own styles; of several values the last one counts.
fn variables(html: &str) -> HashMap<String, String> {
    let (Ok(style), Ok(var)) = (Regex::new(r"(?is)<style\b[^>]*>(.*?)</style>"), Regex::new(r"--([\w-]+)\s*:\s*([^;{}]+)")) else { return HashMap::new() };
    let mut out = HashMap::new();
    for s in style.captures_iter(html) {
        for v in var.captures_iter(&s[1]) {
            out.insert(v[1].to_string(), v[2].replace("!important", "").trim().to_string());
        }
    }
    out
}

/// `var(--x, other)` replaced by its value, also where a value is a variable itself.
fn filled_in(svg: &str, vars: &HashMap<String, String>) -> String {
    let Ok(re) = Regex::new(r"var\(\s*--([\w-]+)\s*(?:,\s*((?:[^()]|\([^()]*\))*))?\)") else { return svg.to_string() };
    let mut out = svg.to_string();
    for _ in 0..5 {
        if !out.contains("var(") {
            break;
        }
        out = re
            .replace_all(&out, |c: &regex::Captures| {
                vars.get(&c[1]).cloned().or_else(|| c.get(2).map(|m| m.as_str().trim().to_string())).unwrap_or_else(|| "currentColor".into()).replace('"', "'")
            })
            .into_owned();
    }
    out
}

/// The end of the `<svg>` that starts at `at` (one may stand in another).
fn end_of(lower: &str, at: usize) -> Option<usize> {
    let (mut depth, mut i) = (0, at);
    loop {
        let close = lower[i..].find("</svg>").map(|c| i + c)?;
        match lower[i..close].find("<svg").map(|o| i + o) {
            Some(open) => {
                depth += 1;
                i = open + 4;
            }
            None => {
                depth -= 1;
                i = close + 6;
                if depth <= 0 {
                    return Some(i);
                }
            }
        }
    }
}

fn escaped(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '"' => out.push_str("&quot;"),
            c if (c as u32) < 32 && !c.is_whitespace() => {}
            c => out.push(c),
        }
    }
}

/// One element as XML: a page may write names in any case and leave out what XML needs.
fn write(e: ElementRef, root: bool, out: &mut String) {
    let name = e.value().name();
    if matches!(name, "script" | "foreignObject") {
        return;
    }
    out.push('<');
    out.push_str(name);
    let mut seen = BTreeSet::new();
    if root {
        out.push_str(" xmlns=\"http://www.w3.org/2000/svg\"");
        if e.value().attr("viewBox").is_none() {
            let side = |k: &str| e.value().attr(k).and_then(|v| v.trim_end_matches("px").parse::<f32>().ok());
            if let (Some(w), Some(h)) = (side("width"), side("height")) {
                out.push_str(&format!(" viewBox=\"0 0 {w} {h}\""));
            }
        }
    }
    for (k, v) in e.value().attrs() {
        // The size and place on the page are not the drawing's; handlers and the like are no XML.
        let skip = k.starts_with("xmlns") || k.starts_with("on") || root && matches!(k, "width" | "height" | "style" | "class" | "x" | "y");
        if skip || !k.starts_with(|c: char| c.is_ascii_alphabetic()) || !k.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) || !seen.insert(k.to_string()) {
            continue;
        }
        out.push_str(&format!(" {k}=\""));
        escaped(v, out);
        out.push('"');
    }
    out.push('>');
    for c in e.children() {
        match c.value() {
            Node::Text(t) => escaped(t, out),
            Node::Element(_) => {
                if let Some(c) = ElementRef::wrap(c) {
                    write(c, false, out);
                }
            }
            _ => {}
        }
    }
    out.push_str(&format!("</{name}>"));
}

/// The first `<svg>` of `raw` as an SVG document, and what it is called.
fn document(raw: &str, vars: &HashMap<String, String>) -> Option<(String, String)> {
    let doc = Html::parse_fragment(raw);
    let svg = doc.select(&Selector::parse("svg").ok()?).next()?;
    let title = svg.children().filter_map(ElementRef::wrap).find(|c| c.value().name() == "title").map(|t| t.text().collect::<String>());
    // A file's name is no description.
    let alt = svg.value().attr("aria-label").map(str::to_string).or(title).map(|t| t.trim().to_string()).filter(|t| t.contains(' ')).unwrap_or_default();
    let mut out = String::new();
    write(svg, true, &mut out);
    Some((filled_in(&out, vars), alt))
}

/// The page's illustrations in its HTML, in page order, without repeats.
pub fn in_page(html: &str) -> Vec<Drawing> {
    let lower = html.to_ascii_lowercase();
    let vars = variables(html);
    let shape = Regex::new(r#"\sd="([^"]*)""#).ok();
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(at) = lower[i..].find("<svg").map(|s| i + s) {
        let Some(end) = end_of(&lower, at) else { break };
        i = end;
        if end - at < MIN_BYTES {
            continue;
        }
        let Some((svg, alt)) = document(&html[at..end], &vars) else { continue };
        // The same drawing again has other ids.
        let key: String = shape.iter().flat_map(|r| r.captures_iter(&svg)).map(|c| c[1].to_string()).collect();
        if seen.insert(key) {
            out.push(Drawing { at, alt, svg });
        }
    }
    out
}

/// An SVG file a page shows; None when it is not one.
pub fn of_file(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    let at = text.to_ascii_lowercase().find("<svg")?;
    // A web page (an error page, say) that has a drawing somewhere is not a picture.
    if text[..at].to_ascii_lowercase().contains("<html") {
        return None;
    }
    if text.len() < MIN_BYTES {
        return None;
    }
    document(&text[at..], &HashMap::new()).map(|d| d.0)
}

fn luma(c: [u8; 3]) -> f32 {
    (0.299 * f32::from(c[0]) + 0.587 * f32::from(c[1]) + 0.114 * f32::from(c[2])) / 255.0
}

fn shapes(g: &usvg::Group) -> usize {
    g.children().iter().map(|n| if let usvg::Node::Group(g) = n { shapes(g) } else { 1 }).sum()
}

/// The drawing as a picture; None for an icon and for what cannot be drawn.
pub fn draw(svg: &str) -> Option<RgbImage> {
    let fonts = usvg::FontdbResolver::system();
    let mut from = usvg::Resolvers { font: &fonts, ..Default::default() };
    // Nothing is read from this computer or the net for a page's drawing.
    from.image_href.resolve_string = Box::new(|_, _, _| None);
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default(), &from).ok()?;
    let (w, h) = (tree.size().width(), tree.size().height());
    if w.max(h) < MIN_AREA_SIDE || w.max(h) / w.min(h) > 5.0 {
        return None;
    }
    if shapes(tree.root()) < MIN_SHAPES {
        return None;
    }
    let scale = SIDE as f32 * 0.9 / w.max(h);
    let margin = SIDE as f32 * 0.05;
    let (pw, ph) = ((w * scale + 2.0 * margin).round() as u32, (h * scale + 2.0 * margin).round() as u32);
    let mut map = tiny_skia::Pixmap::new(pw, ph)?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale).post_translate(margin, margin), &mut map.as_mut());

    // Its colours, and how light it is as a whole.
    // Near ones together: the count, and the sum to take the middle of.
    let mut colours: HashMap<[u8; 3], (u32, [u32; 3])> = HashMap::new();
    let (mut light, mut solid) = (0.0, 0u32);
    for p in map.pixels().iter().filter(|p| p.alpha() > 250) {
        let c = [p.red(), p.green(), p.blue()];
        let near = colours.entry(c.map(|x| x & 0xf0)).or_default();
        near.0 += 1;
        (0..3).for_each(|i| near.1[i] += u32::from(c[i]));
        light += luma(c);
        solid += 1;
    }
    if solid < pw * ph / 25 {
        return None;
    }
    let main: Vec<[u8; 3]> = colours.values().filter(|(n, _)| *n > solid / 200).map(|(n, sum)| sum.map(|x| (x / n) as u8)).collect();
    if main.len() < 2 {
        return None;
    }
    // A light drawing stands on its own darkest colour, a dark one on white.
    let ground = if light / solid as f32 > 0.6 {
        main.iter().copied().filter(|c| (0.06..0.35).contains(&luma(*c))).min_by(|a, b| luma(*a).total_cmp(&luma(*b))).unwrap_or([29, 41, 57])
    } else {
        [255; 3]
    };
    Some(RgbImage::from_fn(pw, ph, |x, y| {
        let p = map.pixel(x, y).expect("inside");
        let on = |c: u8, g: u8| (u16::from(c) + u16::from(g) * u16::from(255 - p.alpha()) / 255).min(255) as u8;
        Rgb([on(p.red(), ground[0]), on(p.green(), ground[1]), on(p.blue(), ground[2])])
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A white shirt with a gold band in the page's colours, written as pages write it.
    fn page(more: &str) -> String {
        let long = "<path d=\"M1 1L2 2\" stroke=\"#fff\"/>".repeat(80);
        format!(
            r##"<html><head><style>:root{{--c1: rgba(1,2,3,1);--c2:#b89758}}</style><style>#a{{--c1:#14293a !important}}</style></head><body>
            <svg viewbox="0 0 24 24"><path d="M0 0h24v24z"/></svg>
            <svg width="100%" height="100%" viewbox="0 0 400 300" onclick="x()"><title>A clean shirt</title><defs><clippath id="k"><rect width="400" height="300"/></clippath></defs>
            <g clip-path="url(#k)"><path d="M50 50H350V250H50Z" fill="#fff"/><path d="M50 100H350V150H50Z" fill="var(--c2)"/><path d="M50 200H350V230H50Z" fill="var(--c1)"/><path d="M60 60H70V70H60Z" fill="var(--none, red)"/></g>{long}</svg>{more}</body></html>"##
        )
    }

    #[test]
    fn a_pages_illustration_is_drawn_in_its_colours_and_its_icons_are_not() {
        let html = page("");
        let found = in_page(&html);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].alt, "A clean shirt");
        assert!(html[found[0].at..].starts_with("<svg width"));
        assert!(found[0].svg.contains("viewBox") && found[0].svg.contains("clipPath") && !found[0].svg.contains("var(") && !found[0].svg.contains("onclick"), "{}", &found[0].svg[..400]);
        let pic = draw(&found[0].svg).unwrap();
        assert_eq!(pic.width(), 1600);
        // The drawing's 400 units are 1440 px, after a margin of 80.
        let at = |x: f32, y: f32| pic.get_pixel((80.0 + x * 3.6) as u32, (80.0 + y * 3.6) as u32).0;
        assert_eq!(at(200.0, 75.0), [255; 3]);
        assert_eq!(at(200.0, 125.0), [0xb8, 0x97, 0x58]);
        assert_eq!(at(200.0, 215.0), [0x14, 0x29, 0x3a]);
        assert_eq!(at(65.0, 65.0), [255, 0, 0]);
        // White cannot be seen on white: the ground is dark.
        assert!(luma(pic.get_pixel(3, 3).0) < 0.35);
    }

    #[test]
    fn the_same_drawing_twice_is_one_and_one_colour_is_an_icon() {
        let twice = in_page(&page("")).remove(0).svg.replace("id=\"k\"", "id=\"z\"").replace("#k", "#z");
        assert_eq!(in_page(&page(&twice)).len(), 1);
        let one = format!("<svg viewBox=\"0 0 200 200\"><path d=\"M0 0H200V200H0Z\"/>{}</svg>", "<path d=\"M1 1L9 9\"/>".repeat(120));
        assert!(draw(&of_file(one.as_bytes()).unwrap()).is_none());
        assert!(of_file(b"\x89PNG").is_none());
        assert!(of_file(page("").as_bytes()).is_none());
    }
}
