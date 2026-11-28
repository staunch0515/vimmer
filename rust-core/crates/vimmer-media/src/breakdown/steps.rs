//! Steps inside a shot: the layout stays and one region changes (a row lights up, an item is
//! underlined, one more line of a list appears). A teaching card that highlights its rows one by
//! one is one shot with a step per row, not a shot per highlight.
//!
//! The shot is looked at every quarter second (thumbnails). Between two looks a pixel has
//! changed when its colour moved more than [`PIXEL_TOL`]. A run of looks with changed pixels is
//! one **event**, from the look before the run (A) to the look after it (B). At each event:
//!
//! * an open step **ends** when most of the pixels that started it are back to what they were
//!   before it started (a highlight switched off);
//! * the changed pixels that are new, outside every open step and showing a colour that pixel
//!   never had in the shot before, **start a step**; its region is their bounding box. A pixel
//!   going back to an earlier colour is the end of something, never a start.
//!
//! A step starts only after the layout was still for half a second ([`STILL_LOOKS`]): titles
//! and charts animating in one element after another are the shot's motion, not steps.
//!
//! A step ends at its own end, at the next step's start or at the end of the shot, whichever is
//! first. A shot that is mostly moving (a run of changes longer than [`MAX_EVENT_S`], or changes
//! in more than [`MAX_ACTIVE`] of its looks) has no steps: its pictures are footage, not a
//! layout. New pixels over more than [`MAX_STEP_AREA`] of the picture are not a step either.

use serde::{Deserialize, Serialize};

use super::shots::Thumbs;

/// A pixel changed when the sum of its R, G and B differences exceeds this.
pub const PIXEL_TOL: i32 = 30;
/// Looks per second.
pub const LOOKS_PER_S: f64 = 4.0;
/// A run of changes longer than this is motion, not a step (s).
pub const MAX_EVENT_S: f64 = 1.5;
/// A shot whose looks change in more than this fraction of the pairs is moving footage.
pub const MAX_ACTIVE: f32 = 0.5;
/// A step's new pixels are at most this fraction of the picture.
pub const MAX_STEP_AREA: f32 = 0.4;
/// ... and at least this many thumbnail pixels.
pub const MIN_STEP_PX: usize = 6;
/// A step starts only on a layout that was still (no change outside the open steps) for this
/// many looks before it: an element animating in after another is the shot's own motion.
pub const STILL_LOOKS: usize = 2;
/// An event is taken after at most this many looks of change.
pub const EVENT_LOOKS: usize = 2;
/// Steps shorter than this are dropped (s).
pub const MIN_STEP_S: f64 = 0.3;
/// An open step ends when this fraction of its pixels is back to before.
pub const BACK_FRACTION: f32 = 0.6;

/// What a step does to its region.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    /// Something appears where there was only background.
    Appear,
    /// What was there stays and is marked: a frame, a glow, an underline, a tint.
    Highlight,
    /// What was there is replaced (known only with text recognition).
    Change,
}

/// One step: frames `start..end` of the video, the region (fractions of the frame, origin top
/// left: x, y, w, h).
#[derive(Debug, Clone, PartialEq)]
pub struct StepSpan {
    pub start: usize,
    pub end: usize,
    pub region: [f32; 4],
    pub kind: StepKind,
}

fn px(t: &[u8], i: usize) -> [i32; 3] {
    [t[3 * i] as i32, t[3 * i + 1] as i32, t[3 * i + 2] as i32]
}

fn close(a: &[u8], b: &[u8], i: usize) -> bool {
    let (p, q) = (px(a, i), px(b, i));
    (0..3).map(|c| (p[c] - q[c]).abs()).sum::<i32>() <= PIXEL_TOL
}

fn changed(a: &[u8], b: &[u8]) -> Vec<bool> {
    (0..a.len() / 3).map(|i| !close(a, b, i)).collect()
}

/// Most frequent colour (5 bits per channel), as a pixel value.
fn background(t: &[u8]) -> [u8; 3] {
    let mut counts = std::collections::HashMap::<u32, (u32, [u32; 3])>::new();
    for p in t.as_chunks::<3>().0 {
        let key = ((p[0] as u32 >> 3) << 10) | ((p[1] as u32 >> 3) << 5) | (p[2] as u32 >> 3);
        let e = counts.entry(key).or_insert((0, [0; 3]));
        e.0 += 1;
        for c in 0..3 {
            e.1[c] += p[c] as u32;
        }
    }
    let (n, s) = counts.values().max_by_key(|(n, _)| *n).copied().unwrap_or((1, [0; 3]));
    [(s[0] / n) as u8, (s[1] / n) as u8, (s[2] / n) as u8]
}

/// 8-connected components of `mask` (w x h), each as its pixel indices.
fn components(mask: &[bool], w: usize, h: usize) -> Vec<Vec<usize>> {
    let mut seen = vec![false; mask.len()];
    let mut out = Vec::new();
    for s in 0..mask.len() {
        if !mask[s] || seen[s] {
            continue;
        }
        let mut comp = Vec::new();
        let mut stack = vec![s];
        seen[s] = true;
        while let Some(i) = stack.pop() {
            comp.push(i);
            let (x, y) = ((i % w) as i64, (i / w) as i64);
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (nx, ny) = (x + dx, y + dy);
                    if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                        continue;
                    }
                    let j = ny as usize * w + nx as usize;
                    if mask[j] && !seen[j] {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
        }
        out.push(comp);
    }
    out
}

/// Bounding box (x0, y0, x1, y1 inclusive) of pixel indices.
fn bbox(pixels: &[usize], w: usize) -> (usize, usize, usize, usize) {
    let mut b = (usize::MAX, usize::MAX, 0, 0);
    for &i in pixels {
        let (x, y) = (i % w, i / w);
        b = (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y));
    }
    b
}

fn debug() -> bool {
    std::env::var_os("VIMMER_STEPS_DEBUG").is_some()
}

struct Open {
    start: usize,
    /// Pixels that started it.
    pixels: Vec<usize>,
    /// The look before it started.
    before: usize,
    /// Bounding box, grown by one pixel.
    bx: (usize, usize, usize, usize),
    end: Option<usize>,
    region: [f32; 4],
    kind: StepKind,
}

/// The steps of the shot `from..to` (frames; `from` after its transition).
pub fn find_steps(th: &Thumbs, from: usize, to: usize, fps: f64) -> Vec<StepSpan> {
    let (w, h) = (th.w, th.h);
    let npx = w * h;
    let hop = ((fps / LOOKS_PER_S).round() as usize).max(1);
    if to <= from + 2 * hop || npx == 0 {
        return Vec::new();
    }
    let mut looks: Vec<usize> = (from..to).step_by(hop).chain(std::iter::once(to - 1)).collect();
    looks.dedup();
    let min_px = MIN_STEP_PX.max(npx / 500);
    let max_run = (MAX_EVENT_S * LOOKS_PER_S).ceil() as usize;
    let frame = |f: usize| th.frames[f].as_slice();
    let mut steps: Vec<Open> = Vec::new();
    let mut history: Vec<usize> = vec![looks[0]];
    let mut run: Option<usize> = None; // look index where the current event started
    let mut active_pairs = 0usize;
    let mut busy = 0usize; // consecutive active pairs
    let mut quiet = 0usize; // consecutive quiet pairs
    let mut quiet_before = 0usize; // quiet pairs before the current event
    for j in 0..looks.len() - 1 {
        let (fa, fb) = (looks[j], looks[j + 1]);
        // Steps going back to how they were, at the first frame that shows it.
        for s in steps.iter_mut().filter(|s| s.end.is_none()) {
            let back_in = |f: usize| s.pixels.iter().filter(|&&i| close(frame(f), frame(s.before), i)).count() as f32 >= BACK_FRACTION * s.pixels.len() as f32;
            if back_in(fb) {
                s.end = Some((fa + 1..=fb).find(|&f| back_in(f)).unwrap_or(fb));
            }
        }
        // Changes outside the open steps (a step's own region may pulse, glow, animate) and
        // outside the steps that just ended (switching off is part of the step).
        let ch = changed(frame(fa), frame(fb));
        let just_ended = |i: usize| {
            let (x, y) = (i % w, i / w);
            steps.iter().any(|s| s.end.is_some_and(|e| e + 2 * hop > fa) && x >= s.bx.0 && x <= s.bx.2 && y >= s.bx.1 && y <= s.bx.3)
        };
        let outside = (0..npx).filter(|&i| ch[i] && !inside_open(&steps, i, w) && !just_ended(i)).count();
        let active = outside >= min_px;
        if debug() {
            eprintln!("look {fa}->{fb}: changed {} outside open {outside}{}", ch.iter().filter(|c| **c).count(), if active { " ACTIVE" } else { "" });
        }
        if active {
            active_pairs += 1;
            busy += 1;
            if run.is_none() {
                quiet_before = quiet;
            }
            quiet = 0;
            run.get_or_insert(j);
            if busy > max_run {
                if debug() {
                    eprintln!("changes outside the steps for {busy} looks: motion");
                }
                return Vec::new(); // motion, not a layout
            }
            // An event is taken when the change stops, or after two looks of it: a highlight
            // that pulses never stops changing, and once its step is open its pulsing is
            // inside the step.
            if j + 2 < looks.len() && j + 1 - run.unwrap_or(j) < EVENT_LOOKS {
                continue;
            }
        } else {
            busy = 0;
            quiet += 1;
        }
        let Some(ia) = run.take() else {
            history.push(fb);
            continue;
        };
        let ib = if active { j + 1 } else { j };
        if quiet_before >= STILL_LOOKS {
            event(th, &looks, ia, ib, &mut steps, &mut history, min_px);
        } else {
            if debug() {
                eprintln!("event {}->{}: the layout was not still before it", looks[ia], looks[ib]);
            }
            history.push(looks[ib]);
        }
        if !active {
            history.push(fb);
        }
    }
    if active_pairs as f32 > MAX_ACTIVE * (looks.len() - 1) as f32 {
        if debug() {
            eprintln!("{active_pairs} of {} pairs active: motion", looks.len() - 1);
        }
        return Vec::new();
    }
    let min_len = (MIN_STEP_S * fps).round() as usize;
    let mut out: Vec<StepSpan> = Vec::new();
    for k in 0..steps.len() {
        let next = steps.get(k + 1).map_or(to, |s| s.start);
        let end = steps[k].end.unwrap_or(to).min(next).min(to);
        if end >= steps[k].start + min_len.max(1) {
            out.push(StepSpan { start: steps[k].start, end, region: steps[k].region, kind: steps[k].kind });
        }
    }
    out
}

fn inside_open(steps: &[Open], i: usize, w: usize) -> bool {
    let (x, y) = (i % w, i / w);
    steps.iter().filter(|s| s.end.is_none()).any(|s| x >= s.bx.0 && x <= s.bx.2 && y >= s.bx.1 && y <= s.bx.3)
}

/// One event, from look `ia` to look `ib`: may start a step.
fn event(th: &Thumbs, looks: &[usize], ia: usize, ib: usize, steps: &mut Vec<Open>, history: &mut Vec<usize>, min_px: usize) {
    let (w, h) = (th.w, th.h);
    let npx = w * h;
    let frame = |f: usize| th.frames[f].as_slice();
    let (fa, fb) = (looks[ia], looks[ib]);
    let (a, b) = (frame(fa), frame(fb));
    let ch = changed(a, b);
    let n_changed = ch.iter().filter(|c| **c).count();
    let new: Vec<bool> = (0..npx).map(|i| ch[i] && !inside_open(steps, i, w) && history.iter().all(|&f| !close(b, frame(f), i))).collect();
    let kept: Vec<usize> = components(&new, w, h).into_iter().filter(|c| c.len() >= 2).flatten().collect();
    if debug() {
        eprintln!("event {fa}->{fb}: changed {n_changed}, new {}, kept {}", new.iter().filter(|c| **c).count(), kept.len());
    }
    history.push(fb);
    // Too little to be a step, or too much (a new picture, not a region of this one).
    if kept.len() < min_px || kept.len() as f32 > MAX_STEP_AREA * npx as f32 {
        return;
    }
    // When it started: the first frame that shows a third of its pixels changed.
    let at = (fa + 1..=fb).find(|&f| kept.iter().filter(|&&i| !close(a, frame(f), i)).count() * 3 >= kept.len()).unwrap_or(fb);
    let (x0, y0, x1, y1) = bbox(&kept, w);
    // Appear: the region was background before.
    let bg = background(a);
    let mut inside = 0usize;
    let mut was_bg = 0usize;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let p = px(a, y * w + x);
            inside += 1;
            was_bg += usize::from((0..3).map(|c| (p[c] - bg[c] as i32).abs()).sum::<i32>() <= PIXEL_TOL);
        }
    }
    let kind = if was_bg * 10 >= inside * 9 { StepKind::Appear } else { StepKind::Highlight };
    let region = [x0 as f32 / w as f32, y0 as f32 / h as f32, (x1 + 1 - x0) as f32 / w as f32, (y1 + 1 - y0) as f32 / h as f32];
    let bx = (x0.saturating_sub(1), y0.saturating_sub(1), (x1 + 1).min(w - 1), (y1 + 1).min(h - 1));
    steps.push(Open { start: at, pixels: kept, before: fa, bx, end: None, region, kind });
}

/// Fraction of the picture whose pixels changed between frames `a` and `b`.
pub fn changed_fraction(th: &Thumbs, a: usize, b: usize) -> f32 {
    let ch = changed(&th.frames[a], &th.frames[b]);
    ch.iter().filter(|c| **c).count() as f32 / ch.len().max(1) as f32
}

/// Whether the change at frame `t` (a cut candidate that changed only part of the picture) is
/// one that goes back: the region it changed shows, at another moment within `lo..hi`, the
/// look it had before (a highlight that is switched off later) or the look it has after (one
/// that was switched on earlier), with the rest of the picture the same. A real cut does not
/// bring the old picture back in place.
pub fn goes_back(th: &Thumbs, t: usize, lo: usize, hi: usize, fps: f64) -> bool {
    let npx = th.w * th.h;
    if t < lo + 2 || t + 2 >= hi || npx == 0 {
        return false;
    }
    let frame = |f: usize| th.frames[f].as_slice();
    let (fa, fb) = (t - 2, t + 2);
    let ch: Vec<usize> = changed(frame(fa), frame(fb)).iter().enumerate().filter(|(_, c)| **c).map(|(i, _)| i).collect();
    if ch.len() < MIN_STEP_PX.max(npx / 500) || ch.len() as f32 > MAX_STEP_AREA * npx as f32 {
        return false;
    }
    let hop = ((fps / LOOKS_PER_S).round() as usize).max(1);
    // `f` shows `like` in the changed region, and the rest of `f` is as in `like`.
    let same = |f: usize, like: &[u8]| {
        let region = ch.iter().filter(|&&i| close(frame(f), like, i)).count();
        let all = (0..npx).filter(|&i| close(frame(f), like, i)).count();
        region as f32 >= BACK_FRACTION * ch.len() as f32 && all as f32 >= 0.97 * npx as f32
    };
    let earlier = (lo..fa.saturating_sub(hop / 2)).step_by(hop).any(|f| same(f, frame(fb)));
    let later = (fb + hop..hi).step_by(hop).any(|f| same(f, frame(fa)));
    earlier || later
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 20;
    const H: usize = 30;

    /// A card: grey page, white rows at y 4.., 10.., 16.., 22.. (4 px tall), dark text in each.
    fn card(lit: Option<usize>, shown: usize) -> Vec<u8> {
        let mut t = vec![0u8; W * H * 3];
        for y in 0..H {
            for x in 0..W {
                let i = (y * W + x) * 3;
                let mut c = [120u8, 110, 200];
                for r in 0..4 {
                    let y0 = 4 + 6 * r;
                    if r < shown && (y0..y0 + 4).contains(&y) && (2..18).contains(&x) {
                        c = if (y == y0 + 1 || y == y0 + 2) && (4..14).contains(&x) { [20, 20, 20] } else { [250, 250, 250] };
                    }
                    if lit == Some(r) && (y + 1 == y0 || y == y0 + 4) && (1..19).contains(&x) {
                        c = [250, 200, 0];
                    }
                }
                t[i..i + 3].copy_from_slice(&c);
            }
        }
        t
    }

    fn video(script: &[(usize, Option<usize>, usize)]) -> Vec<Vec<u8>> {
        // (frames, lit row, rows shown)
        script.iter().flat_map(|&(n, lit, shown)| std::iter::repeat_n(card(lit, shown), n)).collect()
    }

    #[test]
    fn a_highlight_moving_down_the_rows_is_a_step_per_row() {
        let frames = video(&[(20, None, 4), (30, Some(0), 4), (10, None, 4), (30, Some(1), 4), (30, Some(2), 4), (20, None, 4)]);
        let th = Thumbs { w: W, h: H, frames: &frames };
        let steps = find_steps(&th, 0, frames.len(), 24.0);
        let got: Vec<(usize, usize, StepKind)> = steps.iter().map(|s| (s.start, s.end, s.kind)).collect();
        assert_eq!(got.len(), 3, "{got:?}");
        assert!(got[0].0.abs_diff(20) <= 6 && got[0].1.abs_diff(50) <= 6, "{got:?}");
        assert!(got[1].0.abs_diff(60) <= 6 && got[1].1.abs_diff(90) <= 6, "{got:?}");
        assert!(got[2].0.abs_diff(90) <= 6 && got[2].1.abs_diff(120) <= 6, "{got:?}");
        assert!(steps.iter().all(|s| s.kind == StepKind::Highlight));
        // The second step is around the second row (y 10..14 of 30).
        let r = steps[1].region;
        assert!(r[1] < 10.0 / 30.0 && r[1] + r[3] > 14.0 / 30.0 && r[3] < 0.3, "{r:?}");
    }

    #[test]
    fn items_appearing_one_by_one_are_steps_that_run_to_the_next() {
        let frames = video(&[(20, None, 1), (24, None, 2), (24, None, 3), (24, None, 4)]);
        let th = Thumbs { w: W, h: H, frames: &frames };
        let steps = find_steps(&th, 0, frames.len(), 24.0);
        let got: Vec<(usize, usize, StepKind)> = steps.iter().map(|s| (s.start, s.end, s.kind)).collect();
        assert_eq!(got.len(), 3, "{got:?}");
        assert!(steps.iter().all(|s| s.kind == StepKind::Appear), "{got:?}");
        assert_eq!(got[0].1, got[1].0);
        assert_eq!(got[2].1, frames.len());
    }

    #[test]
    fn a_highlight_goes_back_and_a_new_card_does_not() {
        let frames = video(&[(20, None, 4), (30, Some(0), 4), (30, None, 4), (30, None, 2)]);
        let th = Thumbs { w: W, h: H, frames: &frames };
        assert!(goes_back(&th, 20, 0, frames.len(), 24.0), "switched on, later off");
        assert!(goes_back(&th, 50, 0, frames.len(), 24.0), "switched off");
        assert!(!goes_back(&th, 80, 0, frames.len(), 24.0), "two rows gone for good");
    }

    #[test]
    fn moving_footage_has_no_steps() {
        let frames: Vec<Vec<u8>> = (0..96).map(|f| (0..W * H * 3).map(|i| ((i * 7 + f * 13) % 251) as u8).collect()).collect();
        let th = Thumbs { w: W, h: H, frames: &frames };
        assert!(find_steps(&th, 0, frames.len(), 24.0).is_empty());
    }
}
