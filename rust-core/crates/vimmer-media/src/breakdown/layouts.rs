//! Layouts: shots whose text sits in the same places, at the same sizes, are one layout filled
//! with different content (a drill video's cards, a deck's slides). A layout has **slots**
//! (`title`, `body 1`, `body 2`, `label`, `watermark` ...) and each of its shots gives the text
//! of each slot: one scene and a table of rows.
//!
//! Two shots' text items are compared top to bottom (longest common subsequence): two items
//! match when they are aligned the same way (left edges or centres within
//! [`ALIGN_TOLERANCE`]), about as large (sizes within [`SIZE_RATIO`]) and at about the same
//! height (within [`HEIGHT_TOLERANCE`]: a sentence of two lines moves what is under it). Their
//! similarity is `2 x matched / (items of one + items of the other)`. A shot joins the first
//! layout whose first shot it matches at [`SAME_LAYOUT`] or more; the slots then come from the
//! shot that matches the others best. Captions are left out (they follow the speech, not the
//! layout). A layout needs [`MIN_SHOTS`] shots.

use serde::{Deserialize, Serialize};

use super::text::{TextItem, TextKind};

pub const ALIGN_TOLERANCE: f32 = 0.05;
pub const SIZE_RATIO: f32 = 1.45;
pub const HEIGHT_TOLERANCE: f32 = 0.12;
pub const SAME_LAYOUT: f32 = 0.75;
pub const MIN_SHOTS: usize = 2;

/// One slot of a layout: where its text sits (the average over the layout's shots).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Slot {
    pub name: String,
    pub kind: TextKind,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub size: f32,
    /// Shots of the layout that have text in this slot.
    pub filled: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    /// `A`, `B`, ... in order of first use.
    pub id: String,
    /// The shots using it (1-based indices).
    pub shots: Vec<usize>,
    pub slots: Vec<Slot>,
}

/// A shot's place in a layout: the text of each slot (`None`: empty in this shot), and how
/// many of its text items fit no slot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShotLayout {
    pub id: String,
    pub slots: Vec<Option<String>>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub other_items: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

fn matches(a: &TextItem, b: &TextItem) -> bool {
    let left = (a.x - b.x).abs() < ALIGN_TOLERANCE;
    let centre = ((a.x + a.w / 2.0) - (b.x + b.w / 2.0)).abs() < ALIGN_TOLERANCE;
    let right = ((a.x + a.w) - (b.x + b.w)).abs() < ALIGN_TOLERANCE;
    let (s, t) = (a.size.max(1e-4), b.size.max(1e-4));
    let height = ((a.y + a.h / 2.0) - (b.y + b.h / 2.0)).abs() < HEIGHT_TOLERANCE;
    (left || centre || right) && s.max(t) / s.min(t) <= SIZE_RATIO && height
}

/// Pairs (index in `a`, index in `b`) of the longest common subsequence of two shots' items
/// (each sorted top to bottom).
fn align(a: &[&TextItem], b: &[&TextItem]) -> Vec<(usize, usize)> {
    let (n, m) = (a.len(), b.len());
    let mut t = vec![vec![0usize; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            t[i][j] = if matches(a[i], b[j]) { t[i + 1][j + 1] + 1 } else { t[i + 1][j].max(t[i][j + 1]) };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < n && j < m {
        if matches(a[i], b[j]) && t[i][j] == t[i + 1][j + 1] + 1 {
            out.push((i, j));
            i += 1;
            j += 1;
        } else if t[i + 1][j] >= t[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

fn similarity(a: &[&TextItem], b: &[&TextItem]) -> f32 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    2.0 * align(a, b).len() as f32 / (a.len() + b.len()) as f32
}

/// A shot's items that take part: no captions, top to bottom (left to right on a line).
fn layout_items(items: &[TextItem]) -> Vec<&TextItem> {
    let mut v: Vec<&TextItem> = items.iter().filter(|i| i.kind != TextKind::Caption).collect();
    v.sort_by(|a, b| (a.y + a.h / 2.0).total_cmp(&(b.y + b.h / 2.0)).then(a.x.total_cmp(&b.x)));
    v
}

fn kind_name(k: TextKind) -> &'static str {
    match k {
        TextKind::Title => "title",
        TextKind::Body => "body",
        TextKind::Caption => "caption",
        TextKind::Label => "label",
        TextKind::Watermark => "watermark",
    }
}

/// The layouts of a video's shots (each shot's text items) and each shot's place in one.
pub fn find_layouts(shots: &[&[TextItem]]) -> (Vec<Layout>, Vec<Option<ShotLayout>>) {
    let items: Vec<Vec<&TextItem>> = shots.iter().map(|s| layout_items(s)).collect();
    // Clusters by their first shot.
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (k, it) in items.iter().enumerate() {
        if it.len() < 2 {
            continue;
        }
        match groups.iter_mut().find(|g| similarity(&items[g[0]], it) >= SAME_LAYOUT) {
            Some(g) => g.push(k),
            None => groups.push(vec![k]),
        }
    }
    groups.retain(|g| g.len() >= MIN_SHOTS);
    let mut layouts = Vec::new();
    let mut per_shot: Vec<Option<ShotLayout>> = vec![None; shots.len()];
    for (n, g) in groups.iter().enumerate() {
        let id = if n < 26 { ((b'A' + n as u8) as char).to_string() } else { format!("L{}", n + 1) };
        // The shot matching the others best gives the slots.
        let proto = *g
            .iter()
            .max_by(|&&a, &&b| {
                let score = |s: usize| g.iter().filter(|&&o| o != s).map(|&o| similarity(&items[s], &items[o])).sum::<f32>();
                score(a).total_cmp(&score(b)).then(b.cmp(&a))
            })
            .expect("a group has shots");
        let p = &items[proto];
        let mut sums: Vec<([f32; 5], usize, Vec<TextKind>)> = vec![([0.0; 5], 0, Vec::new()); p.len()];
        for &k in g {
            let pairs = align(p, &items[k]);
            let mut values: Vec<Option<String>> = vec![None; p.len()];
            for &(i, j) in &pairs {
                let it = items[k][j];
                let s = &mut sums[i];
                for (acc, v) in s.0.iter_mut().zip([it.x, it.y, it.w, it.h, it.size]) {
                    *acc += v;
                }
                s.1 += 1;
                s.2.push(it.kind);
                values[i] = Some(it.text.clone());
            }
            per_shot[k] = Some(ShotLayout { id: id.clone(), slots: values, other_items: items[k].len() - pairs.len() });
        }
        // Names: the kind most of the shots give the slot, numbered when a kind repeats.
        let kinds: Vec<TextKind> = sums
            .iter()
            .zip(p)
            .map(|(s, it)| {
                let mut best = (0, it.kind);
                for k in [TextKind::Title, TextKind::Body, TextKind::Label, TextKind::Watermark] {
                    let c = s.2.iter().filter(|x| **x == k).count();
                    if c > best.0 {
                        best = (c, k);
                    }
                }
                best.1
            })
            .collect();
        let slots = sums
            .iter()
            .zip(&kinds)
            .enumerate()
            .map(|(i, (s, &kind))| {
                let n = s.1.max(1) as f32;
                let same: Vec<usize> = (0..kinds.len()).filter(|&j| kinds[j] == kind).collect();
                let name = if same.len() > 1 {
                    format!("{} {}", kind_name(kind), same.iter().position(|&j| j == i).unwrap_or(0) + 1)
                } else {
                    kind_name(kind).to_string()
                };
                let r = |v: f32| (v / n * 1000.0).round() / 1000.0;
                Slot { name, kind, x: r(s.0[0]), y: r(s.0[1]), w: r(s.0[2]), h: r(s.0[3]), size: r(s.0[4]), filled: s.1 }
            })
            .collect();
        layouts.push(Layout { id, shots: g.iter().map(|k| k + 1).collect(), slots });
    }
    (layouts, per_shot)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(text: &str, x: f32, y: f32, w: f32, size: f32, kind: TextKind) -> TextItem {
        TextItem { text: text.into(), x, y, w, h: size, size, from_ms: 0, to_ms: 1000, kind, confidence: 0.9, seen: 3, matches_speech: false }
    }

    /// A drill card: number top left, brand top right, sentence (1 or 2 lines), IPA, two
    /// translations, all centred.
    fn card(n: usize, sentence: &str, two_lines: bool) -> Vec<TextItem> {
        let w = 0.02 * sentence.len() as f32;
        let sh = if two_lines { 0.16 } else { 0.08 };
        let ipa_y = 0.35 + sh + 0.02;
        vec![
            item(&n.to_string(), 0.03, 0.04, 0.02, 0.04, TextKind::Label),
            item("知心英文", 0.85, 0.04, 0.12, 0.045, TextKind::Watermark),
            TextItem { h: sh, ..item(sentence, 0.5 - w / 2.0, 0.35, w, 0.08, TextKind::Title) },
            item("/aɪ.../", 0.35, ipa_y, 0.3, 0.045, TextKind::Body),
            item("我確信會沒事的。", 0.33, ipa_y + 0.12, 0.34, 0.065, TextKind::Body),
            item("我确信会没事的。", 0.33, ipa_y + 0.21, 0.34, 0.065, TextKind::Body),
        ]
    }

    #[test]
    fn cards_of_one_layout_are_one_layout_with_slots() {
        let mut shots: Vec<Vec<TextItem>> = vec![vec![item("Welcome", 0.3, 0.5, 0.4, 0.1, TextKind::Title)]];
        for n in 1..=6 {
            shots.push(card(n, if n % 2 == 0 { "I'm sure I'll be fine." } else { "It's very nice of you to come, and thank you." }, n % 2 == 1));
        }
        // A different slide: a title and a paragraph on the left.
        shots.push(vec![item("Summary", 0.05, 0.05, 0.3, 0.09, TextKind::Title), item("A long paragraph of text", 0.05, 0.3, 0.8, 0.04, TextKind::Body)]);
        let refs: Vec<&[TextItem]> = shots.iter().map(|s| s.as_slice()).collect();
        let (layouts, per_shot) = find_layouts(&refs);
        assert_eq!(layouts.len(), 1, "{layouts:?}");
        assert_eq!(layouts[0].shots, vec![2, 3, 4, 5, 6, 7]);
        let names: Vec<&str> = layouts[0].slots.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["label", "watermark", "title", "body 1", "body 2", "body 3"]);
        let row = per_shot[2].as_ref().unwrap();
        assert_eq!(row.id, "A");
        assert_eq!(row.slots[2].as_deref(), Some("I'm sure I'll be fine."));
        assert_eq!(row.slots[0].as_deref(), Some("2"));
        assert!(per_shot[0].is_none() && per_shot[7].is_none());
    }
}
