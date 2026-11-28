//! Shot boundaries from the per-frame signals of [`super::frames`], and shots from boundaries.
//!
//! Two detectors, each with its own guards (the report, `docs/导入成片-第1步-本地分析-报告.md`,
//! has the measurements behind every number in [`Params::default`]):
//!
//! * **Hard cuts**: a frame whose difference from the previous one is a spike, several times
//!   anything within [`Params::cut_window`] frames on either side. Not a cut when the picture
//!   comes back within three frames (a flash), when the change is confined to the bottom band
//!   (a burned-in caption changing), or when it only adds something to a flat background (a
//!   title popping in). A small, local change that replaces content (one title for another on
//!   the same background) is a cut with low confidence.
//! * **Gradual transitions**: a run of frames that each change more than the video's usual
//!   motion around them, whose last frame differs from the frame before it more than the shot's
//!   own motion changes it over the same time before and after, and which does not merely add
//!   to a flat background. The run is named by what its middle frames look like: a blend of
//!   the two ends (dissolve), a dip through a flat black or white picture (fade), a mix of
//!   pixels from either end (wipe), otherwise a slide, push or other transition.

use super::frames::{blend_fit, either_fit, thumb_diff, FrameStats};

/// Tuning of the detectors. The defaults are the tuned values.
#[derive(Debug, Clone, PartialEq)]
pub struct Params {
    /// Smallest frame difference (0..1) that can be a cut.
    pub cut_min_diff: f32,
    /// A cut's difference must be at least this many times the largest within the window
    /// before it, and `cut_ratio_after` times the largest in the 3 frames after it (a new shot
    /// often starts moving at once: titles flying in).
    pub cut_ratio: f32,
    pub cut_ratio_after: f32,
    /// Frames on either side compared with a cut candidate.
    pub cut_window: usize,
    /// A flash: the picture within 3 frames is this close (as a fraction of the jump) to the one
    /// before.
    pub flash_back: f32,
    /// Cells changed (fraction) for a change to count as large.
    pub large_cells: f32,
    /// Cells touched (fraction) for a change to count as global (two similar pictures).
    pub global_spread: f32,
    /// A gradual run: frames whose difference exceeds `run_factor` x the local baseline and
    /// `run_margin` above it. The baseline is the lower quartile of the differences within
    /// `run_median_window` frames either side (a quartile, not the median, so that a long
    /// transition does not raise its own baseline).
    pub run_factor: f32,
    pub run_margin: f32,
    pub run_median_window: usize,
    /// Shortest and longest transition, frames.
    pub run_min: usize,
    pub run_max_s: f64,
    /// The change across the run must exceed this many times the shot's own change over the
    /// same time before and after it.
    pub run_contrast: f32,
    /// ... and be at least this large (0..1).
    pub run_min_across: f32,
    /// ... and touch at least this fraction of the picture (a counter ticking is not a
    /// transition), unless it dips through black or white.
    pub run_min_area: f32,
    /// A gradual transition needs this much of a shot before it (s): an opening animation in
    /// the first second is not a transition.
    pub min_before_gradual_s: f64,
    /// Shots shorter than this are merged into a neighbour (s).
    pub merge_below_s: f64,
    /// Shots shorter than this are flagged short (s).
    pub short_below_s: f64,
    /// Print every gradual candidate and why it was kept or dropped (tuning only).
    pub debug: bool,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            cut_min_diff: 0.006,
            cut_ratio: 3.0,
            cut_ratio_after: 1.5,
            cut_window: 6,
            flash_back: 0.35,
            large_cells: 0.25,
            global_spread: 0.5,
            run_factor: 2.0,
            run_margin: 0.003,
            run_median_window: 75,
            run_min: 4,
            run_max_s: 3.0,
            run_contrast: 2.0,
            run_min_across: 0.02,
            run_min_area: 0.08,
            min_before_gradual_s: 1.0,
            merge_below_s: 0.2,
            short_below_s: 0.5,
            debug: false,
        }
    }
}

/// How a shot begins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartKind {
    /// The first shot of the video.
    Start,
    Cut,
    /// A cross-dissolve: the two pictures blend.
    Dissolve,
    /// Through black or white.
    Fade,
    /// One picture replaces the other across the frame.
    Wipe,
    /// Any other gradual change: a slide, a push, a zoom, a graphic transition.
    Transition,
}

/// One detected boundary. `frame` is the first frame of the new shot for a cut, and the last
/// frame showing only the old shot (the transition's progress 0) for a gradual transition;
/// `frames` is the transition's length (0 for a cut).
#[derive(Debug, Clone, PartialEq)]
pub struct Boundary {
    pub frame: usize,
    pub frames: usize,
    pub kind: StartKind,
    pub confidence: f32,
    /// Why the confidence is low, when it is.
    pub note: Option<&'static str>,
}

/// A shot: frames `start..end`.
#[derive(Debug, Clone, PartialEq)]
pub struct ShotSpan {
    pub start: usize,
    pub end: usize,
    pub starts: StartKind,
    /// Transition length into this shot, frames (0 for a cut).
    pub transition_frames: usize,
    /// Of the boundary that starts it (1 for the first shot).
    pub confidence: f32,
    pub note: Option<&'static str>,
    /// Shorter than [`Params::short_below_s`].
    pub short: bool,
    /// Starts of shorter shots merged into this one, frames.
    pub merged: Vec<usize>,
}

/// The thumbnails the detectors compare.
pub struct Thumbs<'a> {
    pub w: usize,
    pub h: usize,
    pub frames: &'a [Vec<u8>],
}

impl Thumbs<'_> {
    fn d(&self, i: usize, j: usize) -> f32 {
        thumb_diff(&self.frames[i], &self.frames[j])
    }
}

/// What a change between two pictures does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Something appears on a flat background; nothing that was there goes away.
    Adds,
    /// Confined to the bottom band (a caption line changing).
    Caption,
    /// Content replaced or removed.
    Replaces,
}

/// Most frequent colour of a thumbnail (5 bits per channel).
fn background(px: &[u8]) -> [u8; 3] {
    let mut counts = std::collections::HashMap::<u32, (u32, [u32; 3])>::new();
    for p in px.as_chunks::<3>().0 {
        let key = ((p[0] as u32 >> 3) << 10) | ((p[1] as u32 >> 3) << 5) | (p[2] as u32 >> 3);
        let e = counts.entry(key).or_insert((0, [0; 3]));
        e.0 += 1;
        for c in 0..3 {
            e.1[c] += p[c] as u32;
        }
    }
    let (n, sum) = counts.values().max_by_key(|(n, _)| *n).copied().unwrap_or((1, [0; 3]));
    [(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8]
}

fn near(p: &[u8], c: [u8; 3], tol: i32) -> bool {
    (0..3).all(|i| (p[i] as i32 - c[i] as i32).abs() <= tol)
}

/// How picture `b` differs from picture `a` (thumbnails `w` x `h`).
pub fn classify_change(a: &[u8], b: &[u8], w: usize, h: usize) -> Change {
    change_and_area(a, b, w, h).0
}

/// [`classify_change`] and the fraction of the picture that changed.
pub fn change_and_area(a: &[u8], b: &[u8], w: usize, h: usize) -> (Change, f32) {
    let (bg_a, bg_b) = (background(a), background(b));
    let tol = 16;
    let (mut changed, mut from_bg, mut to_bg, mut bottom) = (0usize, 0usize, 0usize, 0usize);
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 3;
            let (pa, pb) = (&a[i..i + 3], &b[i..i + 3]);
            let d: i32 = (0..3).map(|c| (pa[c] as i32 - pb[c] as i32).abs()).sum();
            if d < 60 {
                continue;
            }
            changed += 1;
            from_bg += usize::from(near(pa, bg_a, tol));
            to_bg += usize::from(near(pb, bg_b, tol));
            bottom += usize::from(y * 100 >= h * 72);
        }
    }
    if changed == 0 {
        return (Change::Adds, 0.0);
    }
    let area = changed as f32 / (w * h) as f32;
    let f = |n: usize| n as f32 / changed as f32;
    let same_bg = near(&bg_a, bg_b, tol);
    let change = if area < 0.15 && f(bottom) >= 0.9 {
        Change::Caption
    } else if same_bg && area < 0.5 && f(from_bg) >= 0.8 && f(to_bg) < 0.3 {
        Change::Adds
    } else {
        Change::Replaces
    };
    (change, area)
}

/// Hard cuts.
pub fn hard_cuts(stats: &[FrameStats], th: &Thumbs, p: &Params) -> Vec<Boundary> {
    let n = stats.len();
    let mut out = Vec::new();
    for t in 1..n {
        let a = stats[t].diff;
        if a < p.cut_min_diff {
            continue;
        }
        let lo = t.saturating_sub(p.cut_window).max(1);
        let before = (lo..t).map(|i| stats[i].diff).fold(0f32, f32::max);
        let after = (t + 1..=(t + 3).min(n - 1)).map(|i| stats[i].diff).fold(0f32, f32::max);
        if a < p.cut_ratio * before || a < p.cut_ratio_after * after {
            continue;
        }
        let b = before.max(after / p.cut_ratio_after * p.cut_ratio);
        let jump = th.d(t - 1, t);
        let back = (t + 1..=(t + 3).min(n - 1)).map(|k| th.d(t - 1, k)).fold(f32::INFINITY, f32::min);
        if back.is_finite() && back < p.flash_back * jump {
            continue; // a flash: the picture comes back
        }
        let s = &stats[t];
        let ratio = if b > 0.0 { a / b } else { 10.0 };
        let (confidence, note) = if s.cells >= p.large_cells {
            (0.75 + 0.25 * ((ratio - p.cut_ratio) / 10.0).clamp(0.0, 1.0), None)
        } else if s.spread >= p.global_spread {
            (0.6, Some("a small change all over the picture: two similar pictures, or a jump in a zoom"))
        } else {
            match classify_change(&th.frames[t - 1], &th.frames[t], th.w, th.h) {
                Change::Replaces => (0.45, Some("only part of the picture changed")),
                Change::Adds | Change::Caption => continue,
            }
        };
        out.push(Boundary { frame: t, frames: 0, kind: StartKind::Cut, confidence, note });
    }
    out
}

/// Half-lengths of the windows a gradual transition is looked for in, frames at 30 fps (scaled
/// to the video's rate): transitions of about 0.15 s to 2.7 s.
const HALF_WINDOWS: [usize; 8] = [2, 3, 5, 8, 12, 18, 27, 40];

/// Gradual transitions (multi-scale twin windows): for each frame `t` and half-length `k`, the
/// change across the window, `D(t-k, t+k)`, against the shot's own change over the same time
/// just before and just after it, `D(t-3k, t-k)` and `D(t+k, t+3k)`. A transition is where that
/// ratio peaks above [`Params::run_contrast`] with the change at least
/// [`Params::run_min_across`]; windows holding one of `cuts` are skipped (the cut explains them).
pub fn gradual(stats: &[FrameStats], th: &Thumbs, fps: f64, cuts: &[Boundary], p: &Params) -> Vec<Boundary> {
    let n = stats.len();
    if n < 8 {
        return Vec::new();
    }
    let scale = (fps / 30.0).max(0.5);
    let max_len = (p.run_max_s * fps).round() as usize;
    // Best (score, k) per centre frame.
    let mut best: Vec<(f32, usize, f32)> = vec![(0.0, 0, 0.0); n];
    for &k0 in &HALF_WINDOWS {
        let k = ((k0 as f64 * scale).round() as usize).max(2);
        if 2 * k > max_len || 2 * k + 1 >= n {
            continue;
        }
        for (t, slot) in best.iter_mut().enumerate().take(n - k).skip(k) {
            let (a, b) = (t - k, t + k);
            if cuts.iter().any(|c| c.frame > a.saturating_sub(1) && c.frame <= b + 1) {
                continue;
            }
            let across = th.d(a, b);
            if across < p.run_min_across {
                continue;
            }
            let before = if a >= 1 { th.d(a.saturating_sub(2 * k), a) } else { 0.0 };
            let after = if b + 1 < n { th.d(b, (b + 2 * k).min(n - 1)) } else { 0.0 };
            let score = across / before.max(after).max(0.004);
            if score > slot.0 {
                *slot = (score, k, across);
            }
        }
    }
    // Peaks, strongest first, each claiming its window.
    let mut order: Vec<usize> = (0..n).filter(|&t| best[t].0 >= p.run_contrast).collect();
    order.sort_by(|&x, &y| best[y].0.total_cmp(&best[x].0).then(best[y].2.total_cmp(&best[x].2)));
    let mut taken = vec![false; n];
    let mut out = Vec::new();
    for t in order {
        let (score, k, across) = best[t];
        if taken[t] {
            continue;
        }
        let (lo, hi) = (t - k, t + k);
        if (lo..=hi).any(|i| taken[i]) {
            continue;
        }
        // The transition's own frames: those around the centre that change at least a third as
        // much as the window does on average.
        // ... and more than the shots' own motion just outside the window.
        let mean = (lo + 1..=hi).map(|i| stats[i].diff).sum::<f32>() / (2 * k) as f32;
        let mut outside: Vec<f32> = (lo.saturating_sub(2 * k).max(1)..lo).chain(hi + 1..(hi + 2 * k + 1).min(n)).map(|i| stats[i].diff).collect();
        outside.sort_by(|a, b| a.total_cmp(b));
        let motion = outside.get(outside.len() / 2).copied().unwrap_or(0.0);
        let busy = |i: usize| stats[i].diff >= (mean / 3.0).max(motion * 1.5) && stats[i].diff > 0.0015;
        let (mut s, mut e) = (t.max(1), t);
        while s > lo.saturating_sub(k / 2).max(1) && busy(s - 1) {
            s -= 1;
        }
        while e + 1 < (hi + k / 2 + 1).min(n) && busy(e + 1) {
            e += 1;
        }
        if !busy(s) {
            s += 1;
        }
        let (a, b) = (s - 1, e.max(s));
        let why = |r: &str| {
            if p.debug {
                eprintln!("peak {t} k {k} -> {a}-{b}: score {score:.2} across {across:.3}: {r}");
            }
        };
        if b - a < p.run_min || b - a > max_len {
            why("length");
            continue;
        }
        let flat = |i: usize| stats[i].luma_sd < 0.03;
        let dip = (s..=e).any(|i| flat(i) && (stats[i].luma < 0.08 || stats[i].luma > 0.92)) && !flat(a) && !flat(b);
        let (change, area) = change_and_area(&th.frames[a], &th.frames[b], th.w, th.h);
        if !dip && (change != Change::Replaces || area < p.run_min_area) {
            why(&format!("change {change:?} area {area:.2}"));
            continue;
        }
        let len = b - a;
        let mids: Vec<usize> = (a + len / 4..=b - len / 4).filter(|&i| i > a && i < b).collect();
        let (mut resid, mut either) = (0f32, 0f32);
        for &i in &mids {
            resid += blend_fit(&th.frames[a], &th.frames[b], &th.frames[i]).1;
            either += either_fit(&th.frames[a], &th.frames[b], &th.frames[i], 0.06);
        }
        let m = mids.len().max(1) as f32;
        let (resid, either) = (resid / m, either / m);
        let span = th.d(a, b).max(1e-3);
        let kind = if dip {
            StartKind::Fade
        } else if resid <= 0.25 * span {
            StartKind::Dissolve
        } else if either >= 0.8 {
            StartKind::Wipe
        } else {
            StartKind::Transition
        };
        why(&format!("KEPT {kind:?} resid {resid:.3} either {either:.2} area {area:.2}"));
        for flag in &mut taken[a.saturating_sub(k)..(b + k + 1).min(n)] {
            *flag = true;
        }
        let confidence = (0.45 + 0.45 * ((score - p.run_contrast) / 8.0).clamp(0.0, 1.0)).min(0.9);
        out.push(Boundary { frame: a, frames: len, kind, confidence, note: None });
    }
    out.sort_by_key(|b| b.frame);
    // Two halves of one transition (a dip through black is found as the way down and the way
    // up): join detections that touch.
    let mut joined: Vec<Boundary> = Vec::new();
    for b in out {
        if let Some(last) = joined.last_mut() {
            let gap_flat = (last.frame + last.frames..b.frame).all(|i| stats[i].luma_sd < 0.05);
            if b.frame <= last.frame + last.frames + 3 || (gap_flat && b.frame <= last.frame + last.frames + fps.round() as usize) {
                let end = (b.frame + b.frames).max(last.frame + last.frames);
                last.frames = end - last.frame;
                let (a, z) = (last.frame, end);
                let dip = (a + 1..z).any(|i| stats[i].luma_sd < 0.03 && (stats[i].luma < 0.08 || stats[i].luma > 0.92));
                if dip {
                    last.kind = StartKind::Fade;
                }
                last.confidence = last.confidence.max(b.confidence);
                continue;
            }
        }
        joined.push(b);
    }
    joined
}

/// All boundaries, in order.
pub fn detect(stats: &[FrameStats], th: &Thumbs, fps: f64, p: &Params) -> Vec<Boundary> {
    let cuts = hard_cuts(stats, th, p);
    // A transition starting just after a cut is the new shot's own motion (titles flying in).
    let near = (p.short_below_s * fps).round() as usize;
    let room = (p.min_before_gradual_s * fps).round() as usize;
    let mut all: Vec<Boundary> = Vec::new();
    let mut last_gradual_end = 0usize;
    for g in gradual(stats, th, fps, &cuts, p) {
        let after_cut = cuts.iter().any(|c| c.frame <= g.frame && g.frame < c.frame + near);
        let prev = cuts.iter().map(|c| c.frame).filter(|&f| f <= g.frame).max().unwrap_or(0).max(last_gradual_end);
        if after_cut || g.frame < prev + room {
            continue;
        }
        last_gradual_end = g.frame + g.frames;
        all.push(g);
    }
    all.extend(cuts);
    all.sort_by_key(|b| b.frame);
    all
}

/// Shots of a video of `n` frames from its boundaries. A shot is cut at a cut's frame, or at the
/// start of a transition (the transition belongs to the shot it leads into). A shot shorter
/// than [`Params::merge_below_s`] is merged with the next one (with the previous for the
/// last shot); one shorter than [`Params::short_below_s`] is kept and flagged.
pub fn shots_from_boundaries(boundaries: &[Boundary], n: usize, fps: f64, p: &Params) -> Vec<ShotSpan> {
    let mut shots: Vec<ShotSpan> = Vec::new();
    let first = ShotSpan {
        start: 0,
        end: n,
        starts: StartKind::Start,
        transition_frames: 0,
        confidence: 1.0,
        note: None,
        short: false,
        merged: Vec::new(),
    };
    shots.push(first);
    for b in boundaries {
        let at = b.frame.min(n);
        let last = shots.last_mut().expect("one shot");
        if at <= last.start || at >= n {
            continue;
        }
        last.end = at;
        shots.push(ShotSpan {
            start: at,
            end: n,
            starts: b.kind,
            transition_frames: b.frames,
            confidence: b.confidence,
            note: b.note,
            short: false,
            merged: Vec::new(),
        });
    }
    // A shot too short to be one is a boundary found twice (or a flicker): the later boundary
    // goes, so the shot runs on into the next one (the last shot joins the one before).
    let min = ((p.merge_below_s * fps).round() as usize).max(1);
    let mut i = 0;
    while shots.len() > 1 && i < shots.len() {
        if shots[i].end - shots[i].start >= min {
            i += 1;
            continue;
        }
        let (keep, gone) = if i + 1 < shots.len() { (i, i + 1) } else { (i - 1, i) };
        let gone = shots.remove(gone);
        let kept = &mut shots[keep];
        kept.end = gone.end;
        kept.merged.push(gone.start);
        kept.merged.extend(gone.merged);
        kept.merged.sort_unstable();
    }
    let short = (p.short_below_s * fps).round() as usize;
    for s in &mut shots {
        s.short = s.end - s.start < short;
    }
    shots
}

/// The frame that stands for a shot: the stillest frame between 40 % and 85 % of it (titles
/// have finished coming in, nothing has started leaving), preferring later frames on a tie.
pub fn representative_frame(stats: &[FrameStats], start: usize, end: usize) -> usize {
    let len = end.saturating_sub(start);
    if len <= 2 {
        return start;
    }
    let lo = start + len * 2 / 5;
    let hi = (start + len * 85 / 100).max(lo + 1).min(end);
    let motion = |i: usize| {
        let a = stats[i].diff;
        let b = stats.get(i + 1).map_or(a, |s| s.diff);
        a + b
    };
    let mut best = lo;
    for i in lo..hi {
        if motion(i) <= motion(best) + 1e-4 {
            best = i;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stat(diff: f32, cells: f32) -> FrameStats {
        FrameStats { diff, cells, spread: cells, luma: 0.5, luma_sd: 0.2 }
    }

    fn b(frame: usize, frames: usize, kind: StartKind) -> Boundary {
        Boundary { frame, frames, kind, confidence: 0.9, note: None }
    }

    #[test]
    fn boundaries_make_shots_and_tiny_shots_are_merged() {
        let p = Params::default();
        // 30 fps: merge below 6 frames, flag below 15.
        let shots = shots_from_boundaries(
            &[b(30, 0, StartKind::Cut), b(33, 0, StartKind::Cut), b(40, 0, StartKind::Cut), b(90, 15, StartKind::Dissolve)],
            150,
            30.0,
            &p,
        );
        let spans: Vec<(usize, usize)> = shots.iter().map(|s| (s.start, s.end)).collect();
        assert_eq!(spans, vec![(0, 30), (30, 40), (40, 90), (90, 150)]);
        assert_eq!(shots[1].merged, vec![33]);
        assert!(shots[1].short);
        assert_eq!(shots[3].starts, StartKind::Dissolve);
        assert_eq!(shots[3].transition_frames, 15);
        assert_eq!(shots[0].starts, StartKind::Start);
    }

    #[test]
    fn a_tiny_first_shot_joins_the_next() {
        let shots = shots_from_boundaries(&[b(2, 0, StartKind::Cut)], 100, 30.0, &Params::default());
        assert_eq!(shots.len(), 1);
        assert_eq!((shots[0].start, shots[0].end, shots[0].starts), (0, 100, StartKind::Start));
        assert_eq!(shots[0].merged, vec![2]);
    }

    fn thumbs(frames: &[Vec<u8>]) -> Thumbs<'_> {
        Thumbs { w: 4, h: 4, frames }
    }

    #[test]
    fn a_spike_is_a_cut_and_a_flash_is_not() {
        let a = vec![20u8; 48];
        let bb = vec![220u8; 48];
        // Cut at 5.
        let frames: Vec<Vec<u8>> = (0..10).map(|i| if i < 5 { a.clone() } else { bb.clone() }).collect();
        let mut stats: Vec<FrameStats> = (0..10).map(|_| stat(0.001, 0.0)).collect();
        stats[5] = stat(0.78, 1.0);
        let cuts = hard_cuts(&stats, &thumbs(&frames), &Params::default());
        assert_eq!(cuts.len(), 1);
        assert_eq!(cuts[0].frame, 5);
        // Flash at 5 only.
        let frames: Vec<Vec<u8>> = (0..10).map(|i| if i == 5 { bb.clone() } else { a.clone() }).collect();
        stats[6] = stat(0.78, 1.0);
        assert!(hard_cuts(&stats, &thumbs(&frames), &Params::default()).is_empty());
    }

    #[test]
    fn change_kinds() {
        // 4x4: background 10, a title appears in the top rows.
        let bg = vec![10u8; 48];
        let mut title = bg.clone();
        title[..12].iter_mut().for_each(|v| *v = 250);
        assert_eq!(classify_change(&bg, &title, 4, 4), Change::Adds);
        let mut other = bg.clone();
        other[3..15].iter_mut().for_each(|v| *v = 250);
        assert_eq!(classify_change(&title, &other, 4, 4), Change::Replaces);
        let w = 10;
        let h = 10;
        let base = vec![10u8; w * h * 3];
        let mut cap1 = base.clone();
        let mut cap2 = base.clone();
        for x in 0..5 {
            let i = (9 * w + x) * 3;
            cap1[i..i + 3].copy_from_slice(&[250, 250, 250]);
            let j = (9 * w + x + 4) * 3;
            cap2[j..j + 3].copy_from_slice(&[250, 250, 250]);
        }
        assert_eq!(classify_change(&cap1, &cap2, w, h), Change::Caption);
    }

    #[test]
    fn the_representative_frame_is_still_and_not_the_first() {
        let mut stats: Vec<FrameStats> = (0..100).map(|_| stat(0.05, 0.1)).collect();
        for s in &mut stats[60..70] {
            s.diff = 0.0;
        }
        let r = representative_frame(&stats, 0, 100);
        assert!((60..70).contains(&r), "{r}");
        assert_eq!(representative_frame(&stats, 10, 11), 10);
    }
}
