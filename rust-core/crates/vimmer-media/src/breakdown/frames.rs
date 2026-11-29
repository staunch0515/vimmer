//! The pixels shot detection looks at: every frame of the video, decoded once by ffmpeg at a
//! small size, reduced on the fly to a few numbers per frame and a tiny thumbnail.
//!
//! ffmpeg converts the video to constant frame rate at its own rate (`-fps_mode cfr`), so frame
//! `n` is the picture at `n / fps` s, upright (ffmpeg's autorotate) and scaled with area
//! averaging to [`ANALYSIS_LONG_EDGE`] on the long side. Nothing but the numbers and the
//! thumbnails is kept, so memory stays small for long videos (about 7 KB per frame).

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::process::Limits;
use crate::MediaError;

/// Long side of the decoded analysis picture, px.
pub const ANALYSIS_LONG_EDGE: u32 = 128;
/// Long side of the kept thumbnail, px (half the analysis picture, 2x2 averaged).
pub const THUMB_LONG_EDGE: u32 = 64;
/// Cells across the long side of the change grid (cells are 8x8 analysis px).
const CELL: usize = 8;
/// A cell counts as changed when its mean absolute difference exceeds this (0..1).
pub const CELL_CHANGED: f32 = 0.06;
/// A cell counts as touched when its mean absolute difference exceeds this (0..1).
pub const CELL_TOUCHED: f32 = 0.012;

/// One decoded frame reduced to what detection needs.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameStats {
    /// Mean absolute difference from the previous frame, RGB, 0..1 (0 for the first frame).
    pub diff: f32,
    /// Fraction of grid cells whose mean absolute difference exceeds [`CELL_CHANGED`].
    pub cells: f32,
    /// Fraction of grid cells whose mean absolute difference exceeds [`CELL_TOUCHED`]: how much
    /// of the picture changed at all (a cut between two similar pictures touches most of it a
    /// little; a word appearing touches a few cells a lot).
    pub spread: f32,
    /// Mean luma, 0..1.
    pub luma: f32,
    /// Standard deviation of luma, 0..1 (low: a flat picture, e.g. black between a fade).
    pub luma_sd: f32,
}

/// All frames of a video.
#[derive(Debug, Clone, Default)]
pub struct Frames {
    pub fps: f64,
    /// Thumbnail size.
    pub thumb_w: u32,
    pub thumb_h: u32,
    pub stats: Vec<FrameStats>,
    /// RGB thumbnails, `thumb_w * thumb_h * 3` bytes each.
    pub thumbs: Vec<Vec<u8>>,
}

/// Analysis size of a `width` x `height` picture: long edge [`ANALYSIS_LONG_EDGE`], both sides
/// even and multiples of 2 so the thumbnail halves them exactly.
pub fn analysis_size(width: u32, height: u32) -> (u32, u32) {
    let (w, h) = (width.max(1) as f64, height.max(1) as f64);
    let long = ANALYSIS_LONG_EDGE as f64;
    let (aw, ah) = if w >= h { (long, long * h / w) } else { (long * w / h, long) };
    let even = |v: f64| ((v / 2.0).round() as u32).max(4) * 2;
    (even(aw), even(ah))
}

/// Decodes `video` at `fps` and reduces every frame. `width`/`height` are its display size.
pub fn decode_frames(
    ffmpeg: &Path,
    video: &Path,
    width: u32,
    height: u32,
    fps: f64,
) -> Result<Frames, MediaError> {
    decode_frames_with(ffmpeg, video, width, height, fps, &Limits::none(), &|_| {})
}

/// How many frames go by between two calls of the frame counter of [`decode_frames_with`].
pub const COUNT_EVERY: usize = 250;

/// [`decode_frames`] that can be stopped (`limits.cancelled`, polled between frames; ffmpeg is
/// killed) and that reports the frames decoded so far every [`COUNT_EVERY`] frames.
pub fn decode_frames_with(
    ffmpeg: &Path,
    video: &Path,
    width: u32,
    height: u32,
    fps: f64,
    limits: &Limits,
    decoded: &dyn Fn(usize),
) -> Result<Frames, MediaError> {
    let (aw, ah) = analysis_size(width, height);
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
    // Software decoding: measured 8x faster than VideoToolbox here, whose frames must be
    // copied back from the GPU before scaling.
    cmd.arg("-i")
        .arg(video)
        .args(["-map", "0:v:0", "-an", "-sn", "-fps_mode", "cfr", "-r"])
        .arg(format!("{fps}"))
        .arg("-vf")
        .arg(format!("scale={aw}:{ah}:flags=area,format=rgb24"))
        .args(["-f", "rawvideo", "-"]);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).stdin(Stdio::null());
    let mut child = cmd.spawn()?;
    let mut stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take();
    let err_thread = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(mut e) = stderr {
            let _ = e.read_to_string(&mut s);
        }
        s
    });
    let size = (aw * ah * 3) as usize;
    let mut reducer = Reducer::new(aw as usize, ah as usize);
    let mut buf = vec![0u8; size];
    while read_exact_or_eof(&mut stdout, &mut buf)? {
        reducer.push(&buf);
        let n = reducer.stats.len();
        if n % COUNT_EVERY == 0 {
            if (limits.cancelled)() {
                let _ = child.kill();
                let _ = child.wait();
                let _ = err_thread.join();
                return Err(MediaError::Cancelled);
            }
            decoded(n);
        }
    }
    let status = child.wait()?;
    let stderr = err_thread.join().unwrap_or_default();
    if !status.success() && reducer.stats.is_empty() {
        return Err(MediaError::Video {
            path: video.display().to_string(),
            reason: format!("ffmpeg could not decode it: {}", stderr.trim()),
        });
    }
    let (thumb_w, thumb_h) = (aw / 2, ah / 2);
    Ok(Frames {
        fps,
        thumb_w,
        thumb_h,
        stats: reducer.stats,
        thumbs: reducer.thumbs,
    })
}

fn read_exact_or_eof(r: &mut impl Read, buf: &mut [u8]) -> std::io::Result<bool> {
    let mut filled = 0;
    while filled < buf.len() {
        match r.read(&mut buf[filled..])? {
            0 => return Ok(false),
            n => filled += n,
        }
    }
    Ok(true)
}

/// Reduces frames one by one (keeps only the previous frame).
pub struct Reducer {
    w: usize,
    h: usize,
    prev: Option<Vec<u8>>,
    pub stats: Vec<FrameStats>,
    pub thumbs: Vec<Vec<u8>>,
}

impl Reducer {
    pub fn new(w: usize, h: usize) -> Self {
        Self { w, h, prev: None, stats: Vec::new(), thumbs: Vec::new() }
    }

    /// Adds one RGB frame of `w * h * 3` bytes.
    pub fn push(&mut self, rgb: &[u8]) {
        let (w, h) = (self.w, self.h);
        let n = (w * h) as f32;
        let mut luma_sum = 0f64;
        let mut luma_sq = 0f64;
        for p in rgb.as_chunks::<3>().0 {
            let y = (0.2126 * p[0] as f64 + 0.7152 * p[1] as f64 + 0.0722 * p[2] as f64) / 255.0;
            luma_sum += y;
            luma_sq += y * y;
        }
        let mean = luma_sum / n as f64;
        let sd = (luma_sq / n as f64 - mean * mean).max(0.0).sqrt();
        let (diff, (cells, spread)) = match &self.prev {
            None => (0.0, (0.0, 0.0)),
            Some(prev) => {
                let total: u64 = rgb.iter().zip(prev).map(|(a, b)| a.abs_diff(*b) as u64).sum();
                let diff = total as f32 / (n * 3.0 * 255.0);
                (diff, changed_cells(prev, rgb, w, h))
            }
        };
        self.stats.push(FrameStats { diff, cells, spread, luma: mean as f32, luma_sd: sd as f32 });
        self.thumbs.push(halve(rgb, w, h));
        self.prev = Some(rgb.to_vec());
    }
}

/// (changed, touched) fractions of cells.
fn changed_cells(a: &[u8], b: &[u8], w: usize, h: usize) -> (f32, f32) {
    let (cw, ch) = (w / CELL, h / CELL);
    if cw == 0 || ch == 0 {
        return (0.0, 0.0);
    }
    let (mut changed, mut touched) = (0usize, 0usize);
    for cy in 0..ch {
        for cx in 0..cw {
            let mut sum = 0u64;
            for y in cy * CELL..(cy + 1) * CELL {
                let row = (y * w + cx * CELL) * 3;
                for i in row..row + CELL * 3 {
                    sum += a[i].abs_diff(b[i]) as u64;
                }
            }
            let d = sum as f32 / ((CELL * CELL * 3) as f32 * 255.0);
            changed += usize::from(d > CELL_CHANGED);
            touched += usize::from(d > CELL_TOUCHED);
        }
    }
    let n = (cw * ch) as f32;
    (changed as f32 / n, touched as f32 / n)
}

/// 2x2 average.
fn halve(rgb: &[u8], w: usize, h: usize) -> Vec<u8> {
    let (tw, th) = (w / 2, h / 2);
    let mut out = Vec::with_capacity(tw * th * 3);
    for y in 0..th {
        for x in 0..tw {
            for c in 0..3 {
                let at = |xx: usize, yy: usize| rgb[(yy * w + xx) * 3 + c] as u32;
                let s = at(2 * x, 2 * y) + at(2 * x + 1, 2 * y) + at(2 * x, 2 * y + 1) + at(2 * x + 1, 2 * y + 1);
                out.push(((s + 2) / 4) as u8);
            }
        }
    }
    out
}

/// Mean absolute difference of two thumbnails, 0..1.
pub fn thumb_diff(a: &[u8], b: &[u8]) -> f32 {
    let total: u64 = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y) as u64).sum();
    total as f32 / (a.len().max(1) as f32 * 255.0)
}

/// How well `mid` is a mix of `a` and `b`: the best blend `t*a + (1-t)*b` (t in 0..1) and the
/// mean absolute residual of that blend (0..1). A dissolve's middle frames fit with a small
/// residual; a wipe, a slide or motion do not.
pub fn blend_fit(a: &[u8], b: &[u8], mid: &[u8]) -> (f32, f32) {
    // Least squares for t on (mid - b) = t (a - b).
    let (mut num, mut den) = (0f64, 0f64);
    for i in 0..mid.len() {
        let d = a[i] as f64 - b[i] as f64;
        num += (mid[i] as f64 - b[i] as f64) * d;
        den += d * d;
    }
    let t = if den > 0.0 { (num / den).clamp(0.0, 1.0) } else { 0.5 };
    let mut res = 0f64;
    for i in 0..mid.len() {
        let pred = t * a[i] as f64 + (1.0 - t) * b[i] as f64;
        res += (mid[i] as f64 - pred).abs();
    }
    (t as f32, (res / (mid.len().max(1) as f64 * 255.0)) as f32)
}

/// For each thumbnail pixel of `mid`, whether it is closer to `a` or `b`; returns the fraction
/// within `tol` (0..1 of 255) of `a` or of `b`. A wipe's middle frames are made only of the two
/// pictures (high), a dissolve's of neither (low).
pub fn either_fit(a: &[u8], b: &[u8], mid: &[u8], tol: f32) -> f32 {
    let tol = (tol * 255.0) as i32;
    let px = mid.len() / 3;
    let mut ok = 0usize;
    for p in 0..px {
        let close = |o: &[u8]| (0..3).all(|c| (mid[p * 3 + c] as i32 - o[p * 3 + c] as i32).abs() <= tol);
        if close(a) || close(b) {
            ok += 1;
        }
    }
    ok as f32 / px.max(1) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analysis_size_keeps_aspect_and_even_sides() {
        assert_eq!(analysis_size(1920, 1080), (128, 72));
        assert_eq!(analysis_size(1080, 1920), (72, 128));
        assert_eq!(analysis_size(640, 480), (128, 96));
    }

    #[test]
    fn reducer_measures_change_and_luma() {
        let mut r = Reducer::new(16, 16);
        r.push(&vec![0u8; 16 * 16 * 3]);
        r.push(&vec![255u8; 16 * 16 * 3]);
        r.push(&vec![255u8; 16 * 16 * 3]);
        assert_eq!(r.stats[0].diff, 0.0);
        assert!((r.stats[1].diff - 1.0).abs() < 1e-6);
        assert_eq!(r.stats[1].cells, 1.0);
        assert_eq!(r.stats[1].spread, 1.0);
        assert_eq!(r.stats[2].diff, 0.0);
        assert!((r.stats[2].luma - 1.0).abs() < 1e-3);
        assert_eq!(r.thumbs[0].len(), 8 * 8 * 3);
    }

    #[test]
    fn a_dissolve_fits_a_blend_and_a_wipe_fits_either_picture() {
        let a = vec![200u8; 300];
        let b = vec![20u8; 300];
        let mix: Vec<u8> = a.iter().zip(&b).map(|(x, y)| ((*x as u32 * 3 + *y as u32) / 4) as u8).collect();
        let (t, res) = blend_fit(&a, &b, &mix);
        assert!((t - 0.75).abs() < 0.01 && res < 0.01, "{t} {res}");
        assert!(either_fit(&a, &b, &mix, 0.05) < 0.01);
        let wipe: Vec<u8> = (0..300).map(|i| if i < 150 { 200 } else { 20 }).collect();
        assert!(either_fit(&a, &b, &wipe, 0.05) > 0.99);
        let (_, res) = blend_fit(&a, &b, &wipe);
        assert!(res > 0.2);
    }
}
