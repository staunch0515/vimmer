//! What the editing assistant and "按素材出片" are told about each project file (P3-2, P3-3):
//! the stored description (`understanding`: summary, tags, shots, quality) and the local
//! transcript's segments, as short text lines under the file's line of the asset list.
//!
//! **Budget.** All description lines of one request together stay under a character budget
//! ([`EDIT_BUDGET_CHARS`] for the editing assistant, [`CUT_BUDGET_CHARS`] for 按素材出片). Every
//! file starts at [`Detail::Full`]; while the total is over the budget, the file whose lines are
//! longest is described one step more tersely ([`Detail::Brief`], then [`Detail::Bare`]). A file
//! is never dropped: at `Bare` it keeps a clipped summary and counts of its shots and speech
//! segments. When every file is `Bare` and the list is still over the budget, it is sent anyway
//! (about 200 files, the asset list's cap, fit in roughly 16 000 characters at `Bare`).
//!
//! **Transcripts** are cut at a segment once the level's character cap is reached
//! ([`Caps::transcript_full`], 300 at `Brief`, none at `Bare`) with a note saying how many
//! segments, up to which time, were not shown.
//!
//! **Unknown content.** A file with no description, or one written for other content (stale:
//! the file was replaced), is marked `NOT ANALYZED` so the model knows it has not seen it; its
//! transcript (local, always current) is still shown.
//!
//! Nothing here reads files: the facts come from `media.json` entries.

use vimmer_media::{Freshness, ManifestEntry, Span, Transcript, Understanding};

/// Description characters of one editing-assistant request, at most (about 4–12 k tokens).
pub const EDIT_BUDGET_CHARS: usize = 12_000;
/// Description characters of one 按素材出片 request (the catalog is the main content there).
pub const CUT_BUDGET_CHARS: usize = 30_000;
/// Transcript characters of one file at [`Detail::Full`] for the editing assistant.
pub const EDIT_TRANSCRIPT_CHARS: usize = 1_200;
/// Transcript characters of one file at [`Detail::Full`] for 按素材出片.
pub const CUT_TRANSCRIPT_CHARS: usize = 3_000;
/// Transcript characters of one file at [`Detail::Brief`].
pub const BRIEF_TRANSCRIPT_CHARS: usize = 300;
/// Shots listed with their text at `Full` (more are counted).
const FULL_SHOTS: usize = 40;
const BRIEF_SHOTS: usize = 12;

/// Whether the file's description describes what is in it now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Analysis {
    #[default]
    Missing,
    Fresh,
    /// Written for earlier content (the file was replaced).
    Stale,
}

/// What is known about a file's content, from its `media.json` entry.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MediaInsight {
    /// The description, only when it is fresh.
    pub understanding: Option<Understanding>,
    pub analysis: Analysis,
    /// The transcript, only when it is fresh.
    pub transcript: Option<Transcript>,
    /// A video: whether it has a sound track (`None`: not known).
    pub has_audio: Option<bool>,
}

impl MediaInsight {
    pub fn of(entry: &ManifestEntry) -> Self {
        let analysis = match entry.understanding_freshness() {
            Freshness::Fresh => Analysis::Fresh,
            Freshness::Stale => Analysis::Stale,
            Freshness::Absent => Analysis::Missing,
        };
        Self {
            understanding: entry.understanding.clone().filter(|_| analysis == Analysis::Fresh),
            analysis,
            transcript: entry.fresh_transcript().cloned(),
            has_audio: if entry.kind == "audio" { Some(true) } else { entry.has_audio },
        }
    }

    /// True when the model has a description of what the file shows.
    pub fn analyzed(&self) -> bool {
        self.analysis == Analysis::Fresh && self.understanding.is_some()
    }

    /// The transcript segments overlapping `start..end` (ms of the file) by at least `min_ms`
    /// (or by all of a segment shorter than that).
    pub fn speech_in(&self, start: u64, end: u64, min_ms: u64) -> Vec<&Span> {
        let Some(t) = &self.transcript else { return Vec::new() };
        t.segments
            .iter()
            .filter(|s| {
                let overlap = s.end_ms.min(end).saturating_sub(s.start_ms.max(start));
                let length = s.end_ms.saturating_sub(s.start_ms);
                overlap > 0 && overlap >= min_ms.min(length)
            })
            .collect()
    }
}

/// How much is said about one file. Ordered from tersest to fullest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Detail {
    Bare,
    Brief,
    Full,
}

impl Detail {
    fn terser(self) -> Option<Detail> {
        match self {
            Detail::Full => Some(Detail::Brief),
            Detail::Brief => Some(Detail::Bare),
            Detail::Bare => None,
        }
    }
}

/// Per-request limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caps {
    pub budget: usize,
    pub transcript_full: usize,
}

impl Caps {
    pub const EDIT: Caps = Caps { budget: EDIT_BUDGET_CHARS, transcript_full: EDIT_TRANSCRIPT_CHARS };
    pub const CUT: Caps = Caps { budget: CUT_BUDGET_CHARS, transcript_full: CUT_TRANSCRIPT_CHARS };
}

/// `4.2` (seconds, one decimal).
pub fn secs(ms: u64) -> String {
    format!("{:.1}", ms as f64 / 1000.0)
}

fn range(s: &Span) -> String {
    format!("[{}–{} s]", secs(s.start_ms), secs(s.end_ms))
}

/// One line of text: whitespace folded, at most `n` characters (`…` when cut).
pub fn clip(text: &str, n: usize) -> String {
    let t: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() <= n {
        return t;
    }
    let mut out: String = t.chars().take(n.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// The speech line of a transcript at `max_chars` of segment text (0: counts only).
fn speech_line(t: &Transcript, max_chars: usize) -> String {
    if t.segments.is_empty() {
        if t.text.trim().is_empty() {
            return "speech: none (transcribed, nobody speaks)".into();
        }
        return if max_chars == 0 {
            "speech: yes (text omitted to fit)".into()
        } else {
            format!("speech: {}", clip(&t.text, max_chars))
        };
    }
    let total = t.segments.len();
    let last_end = t.segments.last().map_or(0, |s| s.end_ms);
    if max_chars == 0 {
        return format!(
            "speech: {total} segment{} from {} to {} s (text omitted to fit)",
            if total == 1 { "" } else { "s" },
            secs(t.segments[0].start_ms),
            secs(last_end)
        );
    }
    let mut used = 0;
    let mut parts = Vec::new();
    for s in &t.segments {
        let text = clip(&s.text, 200);
        let n = text.chars().count();
        if !parts.is_empty() && used + n > max_chars {
            break;
        }
        used += n;
        parts.push(format!("{} {text}", range(s)));
    }
    let mut line = format!("speech: {}", parts.join(" | "));
    let left = total - parts.len();
    if left > 0 {
        line.push_str(&format!(
            " … (transcript truncated: {left} more segment{} up to {} s not shown)",
            if left == 1 { "" } else { "s" },
            secs(last_end)
        ));
    }
    line
}

fn shots_line(shots: &[Span], detail: Detail) -> Option<String> {
    if shots.is_empty() {
        return None;
    }
    let (max, text_chars) = match detail {
        Detail::Full => (FULL_SHOTS, 100),
        Detail::Brief => (BRIEF_SHOTS, 30),
        Detail::Bare => {
            return Some(format!(
                "shots: {} (times and text omitted to fit)",
                shots.len()
            ))
        }
    };
    let mut parts: Vec<String> = shots
        .iter()
        .take(max)
        .map(|s| format!("{} {}", range(s), clip(&s.text, text_chars)))
        .collect();
    if shots.len() > max {
        parts.push(format!("(+{} more)", shots.len() - max));
    }
    Some(format!("shots: {}", parts.join(" | ")))
}

/// The description lines of one file (without indentation). `kind` is the file's kind.
pub fn about_lines(kind: &str, insight: &MediaInsight, detail: Detail, caps: Caps) -> Vec<String> {
    let mut out = Vec::new();
    match (&insight.understanding, insight.analysis) {
        (Some(u), Analysis::Fresh) => {
            let summary_chars = match detail {
                Detail::Full => 400,
                Detail::Brief => 120,
                Detail::Bare => 60,
            };
            out.push(format!("content: {}", clip(&u.summary, summary_chars)));
            let tags: Vec<&str> = match detail {
                Detail::Full => u.tags.iter().map(String::as_str).collect(),
                Detail::Brief => u.tags.iter().take(4).map(String::as_str).collect(),
                Detail::Bare => Vec::new(),
            };
            if !tags.is_empty() {
                out.push(format!("tags: {}", tags.join(", ")));
            }
            if kind == "video" {
                out.extend(shots_line(&u.shots, detail));
            }
            if let Some(q) = &u.quality {
                let notes = clip(&q.notes, if detail == Detail::Full { 200 } else { 60 });
                if !q.usable {
                    out.push(format!("quality: NOT USABLE{}", if notes.is_empty() { String::new() } else { format!(": {notes}") }));
                } else if !notes.is_empty() && detail != Detail::Bare {
                    out.push(format!("quality: usable; {notes}"));
                }
            }
        }
        (_, Analysis::Stale) => out.push(
            "NOT ANALYZED (its analysis is out of date: the file was replaced): what it shows is unknown".into(),
        ),
        _ => out.push(
            "NOT ANALYZED: what it shows is unknown (analysing it in the asset panel would tell you)".into(),
        ),
    }
    if matches!(kind, "video" | "audio") {
        match &insight.transcript {
            Some(t) => out.push(speech_line(
                t,
                match detail {
                    Detail::Full => caps.transcript_full,
                    Detail::Brief => BRIEF_TRANSCRIPT_CHARS,
                    Detail::Bare => 0,
                },
            )),
            None if insight.has_audio == Some(false) => out.push("sound: none".into()),
            None => out.push("speech: not transcribed yet".into()),
        }
    }
    out
}

/// What fitting a list did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Fitted {
    /// Description lines per file (in the order given; empty for a file with no insight).
    pub lines: Vec<Vec<String>>,
    pub details: Vec<Option<Detail>>,
    /// Characters of all lines (each line counted with a 5-character indent and line break).
    pub chars: usize,
    pub budget: usize,
    /// Files described below `Full`.
    pub shortened: usize,
    /// Files with no usable description (missing or stale).
    pub unanalyzed: usize,
    pub stale: usize,
}

impl Fitted {
    /// The note sent with the list (`None`: nothing to say).
    pub fn note(&self) -> Option<String> {
        let mut parts = Vec::new();
        if self.shortened > 0 {
            parts.push(format!(
                "To keep this list short, {} file{} {} described briefly (fewer shots, shorter transcript); the times shown are still exact.",
                self.shortened,
                if self.shortened == 1 { "" } else { "s" },
                if self.shortened == 1 { "is" } else { "are" }
            ));
        }
        if self.unanalyzed > 0 {
            parts.push(format!(
                "{} file{} marked NOT ANALYZED: you know only {} name, length and transcript, not what {} show{}. When the request depends on what they show, say so and that analysing them (in the asset panel) would help.",
                self.unanalyzed,
                if self.unanalyzed == 1 { " is" } else { "s are" },
                if self.unanalyzed == 1 { "its" } else { "their" },
                if self.unanalyzed == 1 { "it" } else { "they" },
                if self.unanalyzed == 1 { "s" } else { "" },
            ));
        }
        (!parts.is_empty()).then(|| parts.join(" "))
    }
}

fn cost(lines: &[String]) -> usize {
    lines.iter().map(|l| l.chars().count() + 5).sum()
}

/// Describes `items` (`(kind, insight)`; `None`: nothing to say about that file) under `caps`:
/// every file at `Full`, then the longest descriptions made terser until the total fits (see the
/// module docs). Deterministic.
pub fn fit(items: &[(&str, Option<&MediaInsight>)], caps: Caps) -> Fitted {
    let mut details: Vec<Option<Detail>> = items.iter().map(|(_, i)| i.map(|_| Detail::Full)).collect();
    let render = |i: usize, d: Detail| about_lines(items[i].0, items[i].1.expect("has insight"), d, caps);
    let mut lines: Vec<Vec<String>> = details
        .iter()
        .enumerate()
        .map(|(i, d)| d.map(|d| render(i, d)).unwrap_or_default())
        .collect();
    let mut costs: Vec<usize> = lines.iter().map(|l| cost(l)).collect();
    let mut total: usize = costs.iter().sum();
    while total > caps.budget {
        // The longest description that can still be made terser (the later one on a tie).
        let pick = (0..items.len())
            .filter(|&i| details[i].and_then(Detail::terser).is_some())
            .max_by_key(|&i| (costs[i], i));
        let Some(i) = pick else { break };
        let d = details[i].and_then(Detail::terser).expect("filtered");
        details[i] = Some(d);
        lines[i] = render(i, d);
        total = total - costs[i] + cost(&lines[i]);
        costs[i] = cost(&lines[i]);
    }
    let shortened = details.iter().filter(|d| matches!(d, Some(d) if *d < Detail::Full)).count();
    let unanalyzed = items.iter().filter(|(_, i)| i.is_some_and(|i| !i.analyzed())).count();
    let stale = items.iter().filter(|(_, i)| i.is_some_and(|i| i.analysis == Analysis::Stale)).count();
    Fitted { lines, details, chars: total, budget: caps.budget, shortened, unanalyzed, stale }
}

#[cfg(test)]
#[path = "media_catalog_tests.rs"]
pub(crate) mod tests;
