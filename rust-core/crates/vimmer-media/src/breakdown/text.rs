//! Text on screen: recognition of sampled frames with the macOS Vision framework, and the
//! merging of what was read in several frames into text **items**.
//!
//! Vision is reached through a small Swift program, `ocr_helper.swift`, embedded in this crate
//! and compiled with the system's `swiftc` on first use into the user's cache folder (keyed by
//! a hash of its source, so a changed helper is compiled again). It is run as a child process
//! like every other tool here (`run_limited`, with a timeout), takes many images per call and
//! prints one JSON line per image. `$VIMMER_OCR_HELPER` names a prebuilt helper instead (the
//! desktop app can ship one). Without macOS, without a Swift compiler or when the helper fails,
//! [`OcrEngine::locate`] says why, and the breakdown runs without text.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::process::{run_limited, Limits};
use crate::MediaError;

/// Environment variable naming a prebuilt OCR helper.
pub const ENV_OCR_HELPER: &str = "VIMMER_OCR_HELPER";
/// The helper's source.
pub const HELPER_SOURCE: &str = include_str!("ocr_helper.swift");
/// Languages asked of Vision, in order of preference.
pub const OCR_LANGUAGES: &str = "zh-Hans,zh-Hant,ja-JP,en-US";

/// One line Vision read in one image. Box in fractions of the image, origin top left.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OcrLine {
    pub text: String,
    pub conf: f32,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Height of one line when this is a block of several (see [`join_lines`]); 0: `h`.
    #[serde(default, skip_serializing)]
    pub line_h: f32,
}

/// The located helper.
#[derive(Debug, Clone)]
pub struct OcrEngine {
    pub binary: PathBuf,
}

fn source_hash() -> String {
    crate::video_norm::fingerprint_str(HELPER_SOURCE)
}

impl OcrEngine {
    /// The helper: `$VIMMER_OCR_HELPER`, else the one compiled for this source in `cache`
    /// (compiled now when missing; about 20 s once). `Err` says why text recognition is not
    /// available.
    pub fn locate(cache: &Path) -> Result<Self, String> {
        Self::locate_with(None, cache)
    }

    /// [`OcrEngine::locate`], preferring `prebuilt` (a helper built with the app and shipped in
    /// it, see `desktop/src-tauri/build.rs`) to compiling one: `$VIMMER_OCR_HELPER`, else
    /// `prebuilt` when it is a file, else the one compiled in `cache`.
    pub fn locate_with(prebuilt: Option<&Path>, cache: &Path) -> Result<Self, String> {
        if let Some(p) = std::env::var_os(ENV_OCR_HELPER).filter(|p| !p.is_empty()) {
            let p = PathBuf::from(p);
            return if p.is_file() {
                Ok(Self { binary: p })
            } else {
                Err(format!("{ENV_OCR_HELPER} names {}, which does not exist", p.display()))
            };
        }
        if let Some(p) = prebuilt.filter(|p| is_program(p)) {
            return Ok(Self { binary: p.to_path_buf() });
        }
        if !cfg!(target_os = "macos") {
            return Err("text recognition uses the macOS Vision framework, which this system does not have".into());
        }
        let binary = cache.join(format!("vimmer-ocr-{}", source_hash()));
        if binary.is_file() {
            return Ok(Self { binary });
        }
        std::fs::create_dir_all(cache).map_err(|e| format!("cannot create {}: {e}", cache.display()))?;
        let src = cache.join(format!("vimmer-ocr-{}.swift", source_hash()));
        std::fs::write(&src, HELPER_SOURCE).map_err(|e| format!("cannot write {}: {e}", src.display()))?;
        let part = binary.with_extension("part");
        let mut cmd = Command::new("xcrun");
        cmd.args(["swiftc", "-O", "-o"]).arg(&part).arg(&src);
        let out = run_limited(cmd, &Limits::none().with_timeout(Duration::from_secs(300)))
            .map_err(|e| format!("cannot compile the text recognition helper (is a Swift compiler installed? `xcode-select --install`): {e}"))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            let tail: Vec<&str> = err.lines().rev().take(4).collect();
            return Err(format!(
                "the text recognition helper did not compile (install the Command Line Tools: `xcode-select --install`): {}",
                tail.into_iter().rev().collect::<Vec<_>>().join(" | ")
            ));
        }
        std::fs::rename(&part, &binary).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&src);
        Ok(Self { binary })
    }

    /// Reads every image; one result per image, in order.
    pub fn read(&self, images: &[PathBuf], limits: &Limits) -> Result<Vec<Vec<OcrLine>>, MediaError> {
        self.read_counted(images, limits, &|_| {})
    }

    /// [`OcrEngine::read`], telling `done` how many images are read after each batch.
    pub fn read_counted(&self, images: &[PathBuf], limits: &Limits, done: &dyn Fn(usize)) -> Result<Vec<Vec<OcrLine>>, MediaError> {
        let mut out = Vec::with_capacity(images.len());
        // Batches keep the command line short and the timeout meaningful.
        for chunk in images.chunks(64) {
            let mut cmd = Command::new(&self.binary);
            cmd.args(["--langs", OCR_LANGUAGES]).args(chunk);
            let secs = 30 + 2 * chunk.len() as u64;
            let res = run_limited(cmd, &limits.with_timeout(Duration::from_secs(secs)))?;
            if !res.status.success() {
                return Err(MediaError::Video {
                    path: chunk[0].display().to_string(),
                    reason: format!("text recognition failed: {}", String::from_utf8_lossy(&res.stderr).trim()),
                });
            }
            let text = String::from_utf8_lossy(&res.stdout);
            let mut lines = text.lines().filter(|l| l.contains("\"image\""));
            for _ in chunk {
                let parsed = lines
                    .next()
                    .and_then(|l| serde_json::from_str::<HelperLine>(l).ok())
                    .map(|h| h.lines)
                    .unwrap_or_default();
                out.push(parsed);
            }
            done(out.len());
        }
        Ok(out)
    }
}

/// A non-empty file that may be run (a prebuilt helper that is a placeholder, or lost its
/// execute bit in a copy, is not used).
fn is_program(p: &Path) -> bool {
    let Ok(m) = std::fs::metadata(p) else { return false };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        m.is_file() && m.len() > 0 && m.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        m.is_file() && m.len() > 0
    }
}

#[derive(Deserialize)]
struct HelperLine {
    #[serde(default)]
    lines: Vec<OcrLine>,
}

// ---------------------------------------------------------------------------------------------
// Merging lines into items

/// What a text item probably is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextKind {
    Title,
    Body,
    /// A burned-in caption or subtitle: changes every few seconds, low and centred, or the
    /// same words as the speech.
    Caption,
    /// Small text (a credit, a date, a source).
    Label,
    /// The same small text near an edge in most of the video (a channel name, a logo).
    Watermark,
}

/// Text read at one sample time.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    /// Time in the video, ms.
    pub at_ms: u64,
    pub lines: Vec<OcrLine>,
}

/// One text item of a shot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextItem {
    pub text: String,
    /// Box of the text, fractions of the frame (origin top left).
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Height of a line relative to the frame height (a rough font size).
    pub size: f32,
    /// When it is visible, ms in the video.
    pub from_ms: u64,
    pub to_ms: u64,
    pub kind: TextKind,
    /// Vision's confidence, the best seen (0..1).
    pub confidence: f32,
    /// How many samples it was read in.
    pub seen: u32,
    /// The item repeats what is said while it is visible (see [`SPEECH_MATCH`]): true for a
    /// subtitle, and for a title the narrator reads out as it appears.
    #[serde(default)]
    pub matches_speech: bool,
}

/// Text reduced for comparison: lower case, no spaces or punctuation.
pub fn normalize(text: &str) -> Vec<char> {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + usize::from(ca != cb));
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// 1 - edit distance / longer length, on [`normalize`]d text.
pub fn similarity(a: &str, b: &str) -> f32 {
    let (a, b) = (normalize(a), normalize(b));
    let long = a.len().max(b.len());
    if long == 0 {
        return if a.is_empty() && b.is_empty() { 1.0 } else { 0.0 };
    }
    1.0 - levenshtein(&a, &b) as f32 / long as f32
}

/// Character error rate of `found` against `truth` (edit distance / truth length).
pub fn char_error_rate(truth: &str, found: &str) -> f32 {
    let (t, f) = (normalize(truth), normalize(found));
    if t.is_empty() {
        return if f.is_empty() { 0.0 } else { 1.0 };
    }
    levenshtein(&t, &f) as f32 / t.len() as f32
}

/// Longest common subsequence length.
fn lcs(a: &[char], b: &[char]) -> usize {
    let mut prev = vec![0usize; b.len() + 1];
    for ca in a {
        let mut cur = vec![0usize; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            cur[j + 1] = if ca == cb { prev[j] + 1 } else { prev[j + 1].max(cur[j]) };
        }
        prev = cur;
    }
    prev[b.len()]
}

/// The fraction of `text`'s characters found, in order, in `speech` (both [`normalize`]d).
pub fn covered_by(text: &str, speech: &str) -> f32 {
    let (t, s) = (normalize(text), normalize(speech));
    if t.is_empty() {
        return 0.0;
    }
    lcs(&t, &s) as f32 / t.len() as f32
}

/// The same text: similar, or one the start of the other (a title typed in letter by letter
/// or revealed word by word).
fn same_text(a: &str, b: &str) -> bool {
    // 0.8: OCR slips stay together, two captions that share words ("first caption line",
    // "second caption line") do not.
    if similarity(a, b) >= 0.8 {
        return true;
    }
    let (na, nb) = (normalize(a), normalize(b));
    let (short, long) = if na.len() <= nb.len() { (na, nb) } else { (nb, na) };
    short.len() >= 3 && long.starts_with(&short)
}

fn iou(a: &OcrLine, b: &OcrLine) -> f32 {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = (a.x + a.w).min(b.x + b.w);
    let y1 = (a.y + a.h).min(b.y + b.h);
    let inter = (x1 - x0).max(0.0) * (y1 - y0).max(0.0);
    let union = a.w * a.h + b.w * b.h - inter;
    if union <= 0.0 {
        0.0
    } else {
        inter / union
    }
}

/// Same place: overlapping boxes, or the same left edge or centre on about the same line (text
/// that grows keeps its anchor).
fn same_place(a: &OcrLine, b: &OcrLine) -> bool {
    if iou(a, b) >= 0.3 {
        return true;
    }
    let same_row = ((a.y + a.h / 2.0) - (b.y + b.h / 2.0)).abs() < 0.6 * a.h.max(b.h);
    let same_left = (a.x - b.x).abs() < 0.03;
    let same_centre = ((a.x + a.w / 2.0) - (b.x + b.w / 2.0)).abs() < 0.03;
    same_row && (same_left || same_centre)
}

struct Track {
    obs: Vec<(usize, OcrLine)>,
}

/// Lines Vision reads in a frame that are not worth an item.
fn keep_line(l: &OcrLine) -> bool {
    let n = normalize(&l.text);
    match n.len() {
        0 => false,
        1 => l.conf >= 0.8 && (crate::align::is_cjk(n[0]) || n[0].is_ascii_digit()),
        _ => l.conf >= 0.3,
    }
}

/// Length of a line in ems: a CJK character 1 em, any other 0.58 em, spaces not counted.
pub fn ems(text: &str) -> f32 {
    text.chars().filter(|c| !c.is_whitespace()).map(|c| if crate::align::is_cjk(c) { 1.0 } else { 0.58 }).sum()
}

/// Font size of a line estimated from its width: width per em. `None` for lines too short to
/// say (under 2.5 ems).
pub fn em_size(l: &OcrLine) -> Option<f32> {
    let n = ems(&l.text);
    (n >= 2.5).then(|| l.w / n)
}

/// Joins the lines of one block of text read in one frame: a line directly below another (gap
/// under 0.7 line heights), with the same left edge or the same centre, in the same font size,
/// continues it. Vision reads a wrapped title as separate lines.
///
/// Same font size: line heights within 25 % (box heights vary with ascenders and descenders;
/// 15 % split wrapped titles; 50 % when the widths per character agree within 10 %, as a mouse
/// pointer or an apostrophe makes a box taller) and widths per character ([`em_size`]) within
/// 20 % of the block's so far (30 % when the line is under 6 ems, as "come." ending a sentence): a paragraph in smaller type directly under a larger one, or a
/// phonetic line under its sentence, is a block of its own. A line that nearly repeats the one
/// above (the same sentence in traditional and simplified characters) is one too.
pub fn join_lines(lines: &[OcrLine]) -> Vec<OcrLine> {
    const EM_SPREAD: f32 = 0.2;
    const EM_SPREAD_SHORT: f32 = 0.3;
    let mut sorted: Vec<OcrLine> = lines.iter().filter(|l| keep_line(l)).cloned().collect();
    sorted.sort_by(|a, b| a.y.total_cmp(&b.y));
    // (block, its last line, width and ems of its lines long enough to measure)
    let mut blocks: Vec<(OcrLine, OcrLine, f32, f32)> = Vec::new();
    for l in sorted {
        let found = blocks.iter_mut().find(|(_, last, bw, bems)| {
            let gap = l.y - (last.y + last.h);
            let block_em = (*bems >= 2.5).then(|| *bw / *bems);
            let em = match (em_size(&l), block_em) {
                (Some(a), Some(b)) => Some((a - b).abs() / a.max(b)),
                _ => None,
            };
            let spread = if ems(&l.text) < 6.0 || *bems < 6.0 { EM_SPREAD_SHORT } else { EM_SPREAD };
            let em_ok = em.is_none_or(|d| d <= spread);
            // A box made taller by something in the line (a mouse pointer, an accent) is
            // forgiven when the widths per character agree closely.
            let height_limit = if em.is_some_and(|d| d <= 0.1) { 0.5 } else { 0.25 };
            let similar = (l.h - last.h).abs() <= height_limit * l.h.max(last.h) && em_ok && similarity(&l.text, &last.text) < 0.5;
            let aligned = (l.x - last.x).abs() < 0.02 || ((l.x + l.w / 2.0) - (last.x + last.w / 2.0)).abs() < 0.02;
            gap > -0.3 * l.h && gap < 0.7 * l.h.max(last.h) && similar && aligned
        });
        match found {
            Some((block, last, bw, bems)) => {
                if ems(&l.text) >= 2.5 {
                    *bw += l.w;
                    *bems += ems(&l.text);
                }
                let cjk_join = block.text.chars().last().is_some_and(crate::align::is_cjk) && l.text.chars().next().is_some_and(crate::align::is_cjk);
                if !cjk_join {
                    block.text.push(' ');
                }
                block.text.push_str(l.text.trim());
                let x1 = (block.x + block.w).max(l.x + l.w);
                block.x = block.x.min(l.x);
                block.w = x1 - block.x;
                block.h = l.y + l.h - block.y;
                block.conf = block.conf.min(l.conf);
                block.line_h = if block.line_h > 0.0 { block.line_h } else { last.h };
                *last = l;
            }
            None => {
                let n = ems(&l.text);
                let (w, n) = if n >= 2.5 { (l.w, n) } else { (0.0, 0.0) };
                blocks.push((l.clone(), l, w, n))
            }
        }
    }
    blocks.into_iter().map(|(b, ..)| b).collect()
}

/// Text items of one shot `[shot_from_ms, shot_to_ms)` from its samples (in time order). Kinds
/// are a first guess; [`classify`] decides them with the whole video in view.
pub fn merge_samples(samples: &[Sample], shot_from_ms: u64, shot_to_ms: u64) -> Vec<TextItem> {
    let mut tracks: Vec<Track> = Vec::new();
    for (si, s) in samples.iter().enumerate() {
        let mut claimed = vec![false; tracks.len()];
        for line in join_lines(&s.lines).iter() {
            let found = tracks.iter().enumerate().position(|(ti, t)| {
                let last = &t.obs.last().expect("an observation").1;
                !claimed[ti] && t.obs.last().map(|o| o.0) != Some(si) && same_text(&last.text, &line.text) && (same_place(last, line) || similarity(&last.text, &line.text) >= 0.9)
            });
            match found {
                Some(ti) => {
                    claimed[ti] = true;
                    tracks[ti].obs.push((si, line.clone()));
                }
                None => {
                    tracks.push(Track { obs: vec![(si, line.clone())] });
                    claimed.push(true);
                }
            }
        }
    }
    let time = |i: usize| samples[i].at_ms;
    let items: Vec<TextItem> = tracks
        .into_iter()
        .map(|t| {
            // The text: the most frequent of the full-length readings.
            let max_len = t.obs.iter().map(|(_, l)| normalize(&l.text).len()).max().unwrap_or(0);
            let full: Vec<&OcrLine> = t.obs.iter().map(|(_, l)| l).filter(|l| normalize(&l.text).len() * 10 >= max_len * 9).collect();
            let best = full
                .iter()
                .max_by(|a, b| {
                    let ca = full.iter().filter(|o| o.text == a.text).count();
                    let cb = full.iter().filter(|o| o.text == b.text).count();
                    ca.cmp(&cb).then(a.conf.total_cmp(&b.conf))
                })
                .copied()
                .expect("a reading");
            let mid = |v: &mut Vec<f32>| {
                v.sort_by(|a, b| a.total_cmp(b));
                v[v.len() / 2]
            };
            let (mut xs, mut ys, mut ws, mut hs, mut ls) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
            for l in &full {
                xs.push(l.x);
                ys.push(l.y);
                ws.push(l.w);
                hs.push(l.h);
                ls.push(if l.line_h > 0.0 { l.line_h } else { l.h });
            }
            let (first, last) = (t.obs[0].0, t.obs[t.obs.len() - 1].0);
            // Visible from half-way to the previous sample to half-way to the next one.
            let from = if first == 0 { shot_from_ms } else { (time(first - 1) + time(first)) / 2 };
            let to = if last + 1 >= samples.len() { shot_to_ms } else { (time(last) + time(last + 1)) / 2 };
            let h = mid(&mut hs);
            TextItem {
                text: best.text.trim().to_string(),
                x: mid(&mut xs),
                y: mid(&mut ys),
                w: mid(&mut ws),
                h,
                size: mid(&mut ls),
                from_ms: from.max(shot_from_ms),
                to_ms: to.min(shot_to_ms).max(from),
                kind: TextKind::Body,
                confidence: t.obs.iter().map(|(_, l)| l.conf).fold(0.0, f32::max),
                seen: t.obs.len() as u32,
                matches_speech: false,
            }
        })
        .collect();
    // A reading caught half-way through a reveal ("where you" of "... where you need them"),
    // seen less often than the full text containing it, is not an item of its own.
    let norms: Vec<String> = items.iter().map(|i| normalize(&i.text).into_iter().collect()).collect();
    let keep: Vec<bool> = (0..items.len())
        .map(|i| {
            !(0..items.len()).any(|j| {
                let (a, b) = (&items[i], &items[j]);
                let overlaps = a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
                j != i && overlaps && norms[j].len() > norms[i].len() && norms[j].contains(&norms[i]) && b.seen > a.seen
            })
        })
        .collect();
    let mut items: Vec<TextItem> = items.into_iter().zip(keep).filter(|(_, k)| *k).map(|(i, _)| i).collect();
    sort_reading_order(&mut items);
    items
}

/// Top to bottom, then left to right within a line; items in the same place one after the
/// other (captions) by time.
pub fn sort_reading_order(items: &mut [TextItem]) {
    items.sort_by(|a, b| {
        let (ca, cb) = (a.y + a.h / 2.0, b.y + b.h / 2.0);
        if (ca - cb).abs() < 0.5 * a.h.min(b.h) {
            let overlap = (a.x + a.w).min(b.x + b.w) > a.x.max(b.x);
            if overlap {
                a.from_ms.cmp(&b.from_ms).then(a.x.total_cmp(&b.x))
            } else {
                a.x.total_cmp(&b.x)
            }
        } else {
            ca.total_cmp(&cb)
        }
    });
}

/// A timed word of the speech, for telling subtitles from scene text.
#[derive(Debug, Clone, PartialEq)]
pub struct SpokenWord {
    pub text: String,
    pub start_ms: u64,
    pub end_ms: u64,
}

/// Size thresholds (line height / frame height).
pub const TITLE_SIZE: f32 = 0.06;
pub const LABEL_SIZE: f32 = 0.028;
/// A few words (a tag, a chip, a number, a kicker) smaller than this are a label.
pub const SHORT_LABEL_SIZE: f32 = 0.032;
/// The smallest heading (see [`classify`]).
pub const HEADING_SIZE: f32 = 0.02;
/// Text larger than this is never a watermark.
pub const WATERMARK_MAX_SIZE: f32 = 0.06;
/// Text longer than this (letters and digits, a CJK character counting 2) is a paragraph: never
/// a title.
pub const PARAGRAPH_CHARS: usize = 90;
/// A second large text clearly smaller than the largest (below this fraction of it) is body.
pub const SECOND_TITLE: f32 = 0.85;
/// Lines of a list start at the same left edge, within this (centred lines do not).
pub const LIST_LEFT_EDGE: f32 = 0.015;
/// Lines of a list differ in size by at most this fraction (a line with descenders reads taller).
pub const LIST_SIZE_SPREAD: f32 = 0.35;
/// An item is a subtitle of the speech when at least [`SPEECH_MATCH`] of its letters are found,
/// in order, in what is said while it is visible (±1 s), and at least [`SPEECH_BACK`] of what is
/// said while it is visible is found in it (a title read out once while it stays on screen for
/// a long sentence fails the second test).
pub const SPEECH_MATCH: f32 = 0.7;
pub const SPEECH_BACK: f32 = 0.35;

/// Decides every item's kind with the whole video in view: `shots[i]` are the items of shot `i`
/// and `(from, to)` its time; `words` the speech.
pub fn classify(shots: &mut [(u64, u64, Vec<TextItem>)], words: &[SpokenWord]) {
    let n_shots = shots.len();
    // Watermarks: the same small text in a corner or at the very edge in at least half of the
    // shots (3 or more), while the rest of the text of those shots changes: being there all
    // the time is not enough (a card shown for the whole video keeps all its text).
    let mut marks: Vec<(String, f32, f32)> = Vec::new();
    {
        // (text, centre x, centre y, shots, which shots, largest size)
        let mut seen: Vec<(String, f32, f32, usize, Vec<usize>, f32)> = Vec::new();
        for (k, (_, _, items)) in shots.iter().enumerate() {
            let mut here: Vec<usize> = Vec::new();
            for it in items.iter().filter(|it| it.size < WATERMARK_MAX_SIZE) {
                let (cx, cy) = (it.x + it.w / 2.0, it.y + it.h / 2.0);
                let corner = (cx < 0.25 || cx > 0.75) && (cy < 0.15 || cy > 0.85);
                let edge = cy < 0.07 || cy > 0.93 || cx < 0.06 || cx > 0.94;
                if !(corner || edge) {
                    continue;
                }
                match seen.iter().position(|(t, x, y, _, _, _)| similarity(t, &it.text) >= 0.8 && (x - cx).abs() < 0.05 && (y - cy).abs() < 0.05) {
                    Some(i) => {
                        if !here.contains(&i) {
                            seen[i].3 += 1;
                            seen[i].4.push(k);
                            seen[i].5 = seen[i].5.max(it.size);
                            here.push(i);
                        }
                    }
                    None => {
                        seen.push((it.text.clone(), cx, cy, 1, vec![k], it.size));
                        here.push(seen.len() - 1);
                    }
                }
            }
        }
        for (t, x, y, count, in_shots, size) in seen {
            // The other text of the shots it is in, as one string per shot.
            let mut others: Vec<String> = in_shots
                .iter()
                .map(|&k| shots[k].2.iter().filter(|o| similarity(&o.text, &t) < 0.8).map(|o| normalize(&o.text).into_iter().collect::<String>()).collect::<Vec<_>>().join("|"))
                .collect();
            others.sort();
            others.dedup();
            // Small: in half of the shots. Larger (a brand name in a corner): in nearly all of
            // many shots.
            let often = if size < 0.035 { count >= 3 && count * 2 >= n_shots } else { count >= 5 && count * 5 >= n_shots * 4 };
            if n_shots >= 3 && often && others.len() >= 2 {
                marks.push((t, x, y));
            }
        }
    }
    for (from, to, items) in shots.iter_mut() {
        let shot_len = to.saturating_sub(*from).max(1);
        // The rows of a card: one of a stacked list of similar lines (the same left edge, sizes
        // within a third of each other, 3 or more): body, however small or large.
        let in_list: Vec<bool> = items
            .iter()
            .enumerate()
            .map(|(k, it)| {
                normalize(&it.text).len() >= 6
                    && items
                        .iter()
                        .enumerate()
                        .filter(|(j, o)| *j != k && (o.x - it.x).abs() < LIST_LEFT_EDGE && (o.size - it.size).abs() <= LIST_SIZE_SPREAD * it.size.max(o.size) && normalize(&o.text).len() >= 6)
                        .count()
                        >= 2
            })
            .collect();
        let biggest = items.iter().zip(&in_list).filter(|(_, l)| !**l).map(|(i, _)| i.size).fold(0f32, f32::max);
        // The largest text of 3 characters or more, not a list row nor a paragraph.
        let largest_wordy = items
            .iter()
            .zip(&in_list)
            .filter(|(i, l)| !**l && normalize(&i.text).len() >= 3 && normalize(&i.text).iter().map(|c| if crate::align::is_cjk(*c) { 2 } else { 1 }).sum::<usize>() <= PARAGRAPH_CHARS)
            .map(|(i, _)| i.size)
            .fold(0f32, f32::max);
        let wordy_ok = |i: &TextItem| normalize(&i.text).len() >= 3 && normalize(&i.text).iter().map(|c| if crate::align::is_cjk(*c) { 2 } else { 1 }).sum::<usize>() <= PARAGRAPH_CHARS;
        let n_items = items.len();
        // A title by its size: large, or the largest of the shot.
        let title_sized = move |i: &TextItem, list: bool| {
            !list
                && i.size >= largest_wordy * SECOND_TITLE
                && (i.size >= TITLE_SIZE || (normalize(&i.text).len() >= 3 && i.size >= 0.04 && i.size >= biggest * 0.999 && n_items > 1))
        };
        // When several texts are title-sized, the top one is the title and those under it are
        // body (a sentence and its translations).
        let top_large = items
            .iter()
            .zip(&in_list)
            .filter(|(i, l)| wordy_ok(i) && title_sized(i, **l))
            .map(|(i, _)| i.y)
            .fold(f32::INFINITY, f32::min);
        // The heading of a layout: the largest text of at least 3 characters in the upper part
        // that is not a row of a list, clearly larger than the shot's typical text.
        // Candidates: words (3 characters or more, not a number in a badge) outside the list.
        let wordy = |k: usize| normalize(&items[k].text).len() >= 3 && !in_list[k];
        let heading = (0..items.len())
            .filter(|&k| wordy(k) && items[k].y + items[k].h / 2.0 < 0.35)
            .max_by(|&a, &b| items[a].size.total_cmp(&items[b].size))
            .filter(|&k| {
                let mut others: Vec<f32> = (0..items.len()).filter(|&j| j != k && normalize(&items[j].text).len() >= 3).map(|j| items[j].size).collect();
                others.sort_by(|a, b| a.total_cmp(b));
                let median = others.get(others.len() / 2).copied().unwrap_or(f32::MAX);
                let size = items[k].size;
                items.len() >= 4 && size >= HEADING_SIZE && size >= median * 0.8 && (0..items.len()).filter(|&j| wordy(j) && j != k).all(|j| size >= items[j].size * 1.15)
            });
        let snapshot = items.clone();
        for (k, it) in items.iter_mut().enumerate() {
            let (cx, cy) = (it.x + it.w / 2.0, it.y + it.h / 2.0);
            let said = |from: u64, to: u64, mid_only: bool| -> String {
                words
                    .iter()
                    .filter(|w| {
                        if mid_only {
                            let m = (w.start_ms + w.end_ms) / 2;
                            m + 300 >= from && m <= to + 300
                        } else {
                            w.end_ms + 1000 > from && w.start_ms < to + 1000
                        }
                    })
                    .map(|w| w.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            // A subtitle of the speech: its words are said around it, and much of what is
            // said while it shows is in it.
            let forward = covered_by(&it.text, &said(it.from_ms, it.to_ms, false));
            let back = covered_by(&said(it.from_ms, it.to_ms, true), &it.text);
            // A subtitle goes when its words have been said (or when the shot ends).
            let words_end = words
                .iter()
                .filter(|w| {
                    let m = (w.start_ms + w.end_ms) / 2;
                    m + 300 >= it.from_ms && m <= it.to_ms + 300
                })
                .map(|w| w.end_ms)
                .max()
                .unwrap_or(0);
            let goes_with_words = it.to_ms <= words_end + 1200 || words_end + 300 >= *to;
            it.matches_speech = normalize(&it.text).len() >= 2 && forward >= SPEECH_MATCH && back >= SPEECH_BACK;
            let visible = it.to_ms.saturating_sub(it.from_ms);
            // On screen for all of a long shot: part of the layout, not a subtitle.
            let whole_long_shot = shot_len >= 6000 && visible * 10 >= shot_len * 9;
            let chars = normalize(&it.text).len();
            let words = it.text.split_whitespace().count();
            let cjk = it.text.chars().filter(|c| crate::align::is_cjk(*c)).count();
            // A tag, a chip, a number: a few words.
            let short = if cjk * 2 >= chars { chars <= 6 } else { words <= 4 };
            let in_list = in_list[k];
            let weight = normalize(&it.text).iter().map(|c| if crate::align::is_cjk(*c) { 2 } else { 1 }).sum::<usize>();
            let paragraph = weight > PARAGRAPH_CHARS;
            // A lesson or page number in a corner.
            let corner_number = chars <= 3 && it.text.trim().chars().all(|c| c.is_ascii_digit() || c == '.' || c == '/' || c == ' ')
                && (cx < 0.2 || cx > 0.8) && (cy < 0.15 || cy > 0.85);
            let low_centred = cy > 0.62 && (cx - 0.5).abs() < 0.15;
            // A line in the same place replaced by another within the shot.
            let succeeded = snapshot.iter().any(|o| {
                o.text != it.text
                    && ((o.y + o.h / 2.0) - cy).abs() < 0.04
                    && ((o.x + o.w / 2.0) - cx).abs() < 0.2
                    && (o.from_ms >= it.to_ms.saturating_sub(300) || o.to_ms <= it.from_ms + 300)
            });
            it.kind = if marks.iter().any(|(t, x, y)| similarity(t, &it.text) >= 0.8 && (x - cx).abs() < 0.05 && (y - cy).abs() < 0.05) {
                TextKind::Watermark
            } else if (it.matches_speech && (succeeded || (goes_with_words && ((low_centred && !whole_long_shot) || visible * 10 < shot_len * 7))))
                || (low_centred && succeeded && visible < 6000)
            {
                TextKind::Caption
            } else if corner_number {
                TextKind::Label
            } else if !paragraph
                && (heading == Some(k)
                    || (title_sized(it, in_list) && it.y <= top_large + 0.01))
            {
                TextKind::Title
            } else if in_list {
                TextKind::Body
            } else if it.size < LABEL_SIZE || (short && it.size < SHORT_LABEL_SIZE) {
                TextKind::Label
            } else {
                TextKind::Body
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_helper_built_with_the_app_is_used_instead_of_compiling_one() {
        if std::env::var_os(ENV_OCR_HELPER).is_some() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("vimmer-ocr-locate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let shipped = dir.join("vimmer-ocr");
        std::fs::write(&shipped, b"#!/bin/sh\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&shipped, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(OcrEngine::locate_with(Some(&shipped), &dir.join("cache")).unwrap().binary, shipped);
        // An empty placeholder (the app was built without the Xcode tools), or a file that lost its
        // execute bit, is not used: the one compiled for this source in the cache is.
        let cache = dir.join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        let compiled = cache.join(format!("vimmer-ocr-{}", source_hash()));
        std::fs::write(&compiled, b"x").unwrap();
        let empty = dir.join("empty");
        std::fs::write(&empty, b"").unwrap();
        std::fs::set_permissions(&empty, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(OcrEngine::locate_with(Some(&empty), &cache).unwrap().binary, compiled);
        std::fs::set_permissions(&shipped, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(OcrEngine::locate_with(Some(&shipped), &cache).unwrap().binary, compiled);
        assert_eq!(OcrEngine::locate(&cache).unwrap().binary, compiled, "the command line's way is unchanged");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn line(text: &str, x: f32, y: f32, h: f32) -> OcrLine {
        OcrLine { text: text.into(), conf: 0.9, x, y, w: 0.4, h, line_h: 0.0 }
    }

    fn samples(lines: Vec<Vec<OcrLine>>) -> Vec<Sample> {
        lines.into_iter().enumerate().map(|(i, lines)| Sample { at_ms: i as u64 * 500, lines }).collect()
    }

    fn item(text: &str, x: f32, y: f32, size: f32) -> TextItem {
        TextItem { text: text.into(), x, y, w: 0.3, h: size, size, from_ms: 0, to_ms: 20_000, kind: TextKind::Body, confidence: 0.9, seen: 9, matches_speech: false }
    }

    #[test]
    fn a_card_shown_for_the_whole_video_has_a_heading_rows_and_labels_and_no_watermark() {
        let mut items = vec![item("Core Sentence Expansion", 0.18, 0.09, 0.032), item("Adding Details", 0.67, 0.12, 0.015), item("1", 0.2, 0.18, 0.026), item("2", 0.2, 0.28, 0.028)];
        let rows = ["I called my friend.", "I called my friend last night.", "I called my friend last night after dinner.", "I called my friend last night after dinner to ask for advice."];
        for (k, r) in rows.iter().enumerate() {
            items.push(item(r, 0.33, 0.17 + 0.1 * k as f32, 0.024 + 0.001 * k as f32));
            items.push(item("增加时间", 0.16, 0.21 + 0.1 * k as f32, 0.018));
        }
        items.extend([item("last night", 0.31, 0.83, 0.012), item("after dinner", 0.44, 0.83, 0.010)]);
        let words: Vec<SpokenWord> = "I called my friend last night after dinner"
            .split(' ')
            .enumerate()
            .map(|(k, w)| SpokenWord { text: format!(" {w}"), start_ms: 1000 + 300 * k as u64, end_ms: 1250 + 300 * k as u64 })
            .collect();
        let mut shots = vec![(0u64, 20_000u64, items)];
        classify(&mut shots, &words);
        let kind = |t: &str| shots[0].2.iter().find(|i| i.text == t).unwrap().kind;
        assert_eq!(kind("Core Sentence Expansion"), TextKind::Title);
        for r in rows {
            assert_eq!(kind(r), TextKind::Body, "{r}");
        }
        for l in ["Adding Details", "1", "2", "增加时间", "last night", "after dinner"] {
            assert_eq!(kind(l), TextKind::Label, "{l}");
        }
        assert!(shots[0].2.iter().all(|i| i.kind != TextKind::Watermark && i.kind != TextKind::Caption));
    }

    #[test]
    fn drill_cards_have_one_title_a_corner_number_and_a_brand_watermark() {
        let sentences = ["I'm sure I'll be fine.", "How much do you earn?", "It's very nice of you to come.", "When shall we meet again?", "I don't like this kind of music."];
        let mut shots: Vec<(u64, u64, Vec<TextItem>)> = sentences
            .iter()
            .enumerate()
            .map(|(k, sentence)| {
                let k = k as u64;
                let items = vec![
                    TextItem { w: 0.02, ..item(&(k + 8).to_string(), 0.03, 0.04, 0.045) },
                    TextItem { w: 0.13, ..item("知心英文", 0.85, 0.04, 0.045) },
                    TextItem { w: 0.6, ..item(sentence, 0.2, 0.34, 0.09) },
                    TextItem { w: 0.34, ..item("/aɪm ʃʊr aɪl bi faɪn./", 0.33, 0.48, 0.05) },
                    TextItem { w: 0.36, ..item(&format!("我確信會沒事的{k}。"), 0.32, 0.65, 0.07) },
                    TextItem { w: 0.36, ..item(&format!("我确信会没事的{k}。"), 0.32, 0.76, 0.07) },
                ];
                (k * 12_000, k * 12_000 + 12_000, items)
            })
            .collect();
        classify(&mut shots, &[]);
        for (_, _, items) in &shots {
            let kinds: Vec<TextKind> = items.iter().map(|i| i.kind).collect();
            assert_eq!(kinds, vec![TextKind::Label, TextKind::Watermark, TextKind::Title, TextKind::Body, TextKind::Body, TextKind::Body], "{items:?}");
        }
    }

    #[test]
    fn a_long_paragraph_is_body_whatever_its_size() {
        let para = "The difficulty of this sentence is to understand that this is what the master said to Tzu-Kung, and why.";
        let mut shots = vec![(0u64, 10_000u64, vec![item("Analects No.02-13", 0.05, 0.04, 0.11), item(para, 0.22, 0.3, 0.07)])];
        classify(&mut shots, &[]);
        assert_eq!(shots[0].2[0].kind, TextKind::Title);
        assert_eq!(shots[0].2[1].kind, TextKind::Body);
    }

    #[test]
    fn text_in_every_shot_is_no_watermark_when_nothing_else_changes() {
        let mut shots: Vec<(u64, u64, Vec<TextItem>)> = (0..4u64).map(|i| (i * 1000, i * 1000 + 1000, vec![item("@channel", 0.85, 0.92, 0.02), item("Same card", 0.2, 0.4, 0.08)])).collect();
        classify(&mut shots, &[]);
        assert!(shots.iter().all(|(_, _, items)| items[0].kind != TextKind::Watermark));
    }

    #[test]
    fn the_same_text_in_several_frames_is_one_item() {
        let s = samples(vec![
            vec![line("Getting", 0.1, 0.4, 0.08)],
            vec![line("Getting started", 0.1, 0.4, 0.08), line("Part 2", 0.1, 0.3, 0.03)],
            vec![line("Getting started", 0.1, 0.4, 0.08), line("Part 2", 0.1, 0.3, 0.03)],
            vec![line("Gettinq started", 0.1, 0.401, 0.08), line("Part 2", 0.1, 0.3, 0.03)],
        ]);
        let items = merge_samples(&s, 0, 2000);
        assert_eq!(items.len(), 2, "{items:?}");
        // Reading order: the label above comes first.
        assert_eq!(items[0].text, "Part 2");
        assert_eq!(items[1].text, "Getting started");
        assert_eq!(items[1].seen, 4);
        assert_eq!((items[1].from_ms, items[1].to_ms), (0, 2000));
        assert_eq!((items[0].from_ms, items[0].to_ms), (250, 2000));
    }

    #[test]
    fn changing_captions_are_separate_items_and_classified_as_captions() {
        let s = samples(vec![
            vec![line("Big title", 0.2, 0.2, 0.09), line("first caption line", 0.3, 0.85, 0.04)],
            vec![line("Big title", 0.2, 0.2, 0.09), line("first caption line", 0.3, 0.85, 0.04)],
            vec![line("Big title", 0.2, 0.2, 0.09), line("second caption here", 0.3, 0.85, 0.04)],
            vec![line("Big title", 0.2, 0.2, 0.09), line("second caption here", 0.3, 0.85, 0.04)],
        ]);
        let items = merge_samples(&s, 0, 2000);
        assert_eq!(items.len(), 3, "{items:?}");
        let mut shots = vec![(0, 2000, items)];
        classify(&mut shots, &[]);
        let kinds: Vec<(String, TextKind)> = shots[0].2.iter().map(|i| (i.text.clone(), i.kind)).collect();
        assert!(kinds.contains(&("Big title".into(), TextKind::Title)), "{kinds:?}");
        assert!(kinds.contains(&("first caption line".into(), TextKind::Caption)), "{kinds:?}");
        assert!(kinds.contains(&("second caption here".into(), TextKind::Caption)), "{kinds:?}");
    }

    #[test]
    fn text_that_repeats_the_speech_is_a_caption() {
        let items = merge_samples(&samples(vec![vec![line("你好世界", 0.3, 0.85, 0.05)]]), 0, 3000);
        let mut shots = vec![(0, 3000, items)];
        let words = vec![
            SpokenWord { text: "你好".into(), start_ms: 100, end_ms: 600 },
            SpokenWord { text: "世界".into(), start_ms: 600, end_ms: 2000 },
        ];
        classify(&mut shots, &words);
        assert!(shots[0].2[0].matches_speech);
        assert_eq!(shots[0].2[0].kind, TextKind::Caption);
    }

    #[test]
    fn a_small_corner_text_in_most_shots_is_a_watermark() {
        let mut shots: Vec<(u64, u64, Vec<TextItem>)> = (0..4)
            .map(|i| {
                let s = samples(vec![vec![line("@channel", 0.85, 0.92, 0.025), line(&format!("Shot {i} title"), 0.2, 0.4, 0.08)]]);
                (i * 1000, i * 1000 + 1000, merge_samples(&s, i * 1000, i * 1000 + 1000))
            })
            .collect();
        classify(&mut shots, &[]);
        for (_, _, items) in &shots {
            let mark = items.iter().find(|i| i.text == "@channel").unwrap();
            assert_eq!(mark.kind, TextKind::Watermark);
            assert_eq!(items.iter().find(|i| i.text != "@channel").unwrap().kind, TextKind::Title);
        }
    }

    #[test]
    fn the_lines_of_a_wrapped_title_are_one_block() {
        // Widths as rendered: 0.58 em per Latin character, an em of 0.045 of the frame width.
        let wide = |l: OcrLine, em: f32| OcrLine { w: em * 0.58 * l.text.chars().filter(|c| !c.is_whitespace()).count() as f32, ..l };
        let lines = vec![
            wide(line("Your notes are everywhere,", 0.14, 0.39, 0.08), 0.045),
            wide(line("where you need them", 0.14, 0.475, 0.08), 0.045),
            wide(line("small credit", 0.14, 0.58, 0.03), 0.017),
        ];
        let blocks = join_lines(&lines);
        assert_eq!(blocks.len(), 2);
        // A paragraph in clearly smaller type right under it, same left edge: its own block.
        let para = vec![
            wide(line("Tzu-Kung asked the master for the way.", 0.2, 0.22, 0.07), 0.04),
            wide(line("Confucius said: first, practice it.", 0.2, 0.3, 0.07), 0.04),
            // As measured on the slide: 27 % lower, 22 % narrower per character.
            wide(line("The difficulty of this sentence is to", 0.2, 0.38, 0.051), 0.031),
            wide(line("understand who the master said it to.", 0.2, 0.44, 0.051), 0.031),
        ];
        assert_eq!(join_lines(&para).len(), 2);
        // The same sentence in traditional and simplified characters: two items.
        let cjk = |t: &str, y: f32| OcrLine { w: 0.06 * t.chars().count() as f32, ..line(t, 0.3, y, 0.07) };
        assert_eq!(join_lines(&[cjk("我確信會沒事的。", 0.62), cjk("我确信会没事的。", 0.71)]).len(), 2);
        // A centred sentence wrapped before its last word, then its phonetics in smaller type:
        // the tall box of the first line (an apostrophe) does not keep "come." away from it.
        let card = vec![
            OcrLine { w: 0.718, ..line("It's very nice of you to", 0.137, 0.256, 0.145) },
            OcrLine { w: 0.201, ..line("come.", 0.401, 0.436, 0.086) },
            OcrLine { w: 0.475, ..line("/rts veri nars Av ju tu kam./", 0.263, 0.548, 0.074) },
        ];
        let joined = join_lines(&card);
        assert_eq!(joined.iter().map(|b| b.text.as_str()).collect::<Vec<_>>(), vec!["It's very nice of you to come.", "/rts veri nars Av ju tu kam./"]);
        assert_eq!(blocks[0].text, "Your notes are everywhere, where you need them");
        assert!((blocks[0].line_h - 0.08).abs() < 1e-6);
        assert!((blocks[0].h - 0.165).abs() < 1e-4);
    }

    #[test]
    fn text_measures() {
        assert!((similarity("Hello, World", "hello world") - 1.0).abs() < 1e-6);
        assert!(similarity("abc", "xyz") < 0.01);
        assert!((char_error_rate("abcd", "abed") - 0.25).abs() < 1e-6);
        assert!((covered_by("你好", "我说你好呀") - 1.0).abs() < 1e-6);
        assert!(same_text("Getting", "Getting started"));
        assert!(!same_text("Go", "Going home"));
    }
}
