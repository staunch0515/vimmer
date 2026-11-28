//! Step 1 of a remake: a breakdown reduced to an outline, cleaned by local rules.
//!
//! An outline is the ordered list of scenes a remake builds: one per shot, with its text by role
//! (and by slot when the shot shares a layout with others), its steps, what is said, its length
//! and how it starts. Nothing here guesses what a scene is *for*; that is the mapping's job
//! ([`super::map`]).
//!
//! The cleaning rules, each named in [`RULES`] and counted in [`Outline::cleaning`]:
//!
//! - **R1 watermark**: text the breakdown calls a watermark (the same small text in a corner of
//!   most shots while the rest changes: a channel name, a logo) is dropped. It is the reference's
//!   brand, not content.
//! - **R2 caption**: burned-in captions are dropped; their words are the speech, which becomes
//!   the narration.
//! - **R3 unreadable**: an item with no letter, digit or CJK character, or read once with a
//!   confidence under 0.4, is dropped.
//! - **R4 split line**: a line in slashes (a phonetic line such as `/haʊ mʌtʃ/`) that starts with
//!   ordinary words had those words wrapped from the line above: they go back to the end of the
//!   title, and the phonetic part stays on its own.
//! - **R5 phonetic**: a line in slashes or square brackets (one slash is enough: recognition
//!   loses some) is kept but marked uncertain: text recognition reads phonetic symbols badly. In
//!   a layout, a slot that is phonetic in most rows is phonetic in all.
//! - **S1 unreliable**: speech the breakdown marks unreliable (recognition looped) is unknown,
//!   not empty: the scene keeps no narration and says why.
//! - **S2 screen wording**: where the speech and a text on screen say the same thing (aligned
//!   word by word or character by character, at least 70% the same, 3 tokens or more), the
//!   speech takes the screen's wording, except where the two differ only by characters text
//!   recognition confuses (日/曰, l/I, |, 0/O ...), where the speech is kept (60% is enough for a
//!   run of 12 tokens or more). A two-token
//!   correction learned this way (李名 → 李明) is then applied to the speech of every scene.
//! - **S3 read-out card**: when what is said is the scene's main line read out (the line found in
//!   the speech at least 90% the same, or the speech a piece of the line, 75%), a piece of the line at the start or end of
//!   the speech counts as one more reading, a piece of the previous or next scene's line is
//!   dropped (it drifted from the neighbour), and the narration becomes the line, once per
//!   reading. Anything else left over keeps the speech as it is, marked uncertain.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use vimmer_media::breakdown::text::TextKind;
use vimmer_media::breakdown::{Breakdown, Shot};

/// Every rule, as the summary and the report name them.
pub const RULES: [(&str, &str); 8] = [
    ("R1", "watermarks dropped (the reference's brand, not content)"),
    ("R2", "burned-in captions dropped (their words are the narration)"),
    ("R3", "unreadable text dropped (no letter or digit, or read once with confidence < 0.4)"),
    ("R4", "words wrapped onto a phonetic line moved back to the end of the line above"),
    ("R5", "phonetic lines kept but marked uncertain"),
    ("S1", "speech marked unreliable by the breakdown becomes unknown (no narration)"),
    ("S2", "speech takes the screen's wording where they say the same thing (except OCR look-alikes)"),
    ("S3", "a read-out line: pieces from neighbouring scenes dropped, the line said once per reading"),
];

/// A text's role in the outline (watermarks and captions are gone by now).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Title,
    Body,
    Label,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OText {
    pub role: Role,
    pub text: String,
    /// What the breakdown read, before R4 (to find the item again from a layout slot).
    #[serde(skip_serializing_if = "String::is_empty", default)]
    pub read: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub size: f32,
    /// A line in slashes or brackets (R5).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub phonetic: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OStep {
    /// From the scene's start, ms.
    pub start_ms: u64,
    pub end_ms: u64,
    /// The texts inside the step's region, in reading order.
    pub text: Vec<String>,
    /// What is said during the step (cleaned); empty when nothing.
    pub speech: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OScene {
    /// 1-based, in the reference's order.
    pub n: usize,
    /// The breakdown's shot.
    pub shot: usize,
    pub start_ms: u64,
    pub duration_ms: u64,
    /// `start`, `cut`, `dissolve`, `fade`, `wipe` or `transition`.
    pub starts: String,
    pub transition_ms: u64,
    /// The layout it shares with other scenes, and its text by the layout's slot names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub slots: BTreeMap<String, String>,
    pub texts: Vec<OText>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<OStep>,
    /// What is said (cleaned). `None`: unknown (S1); `Some("")`: nothing is said.
    pub speech: Option<String>,
    /// What changed in the speech, in words.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub speech_notes: Vec<String>,
    /// What the person should look at in this scene.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uncertain: Vec<String>,
}

impl OScene {
    pub fn first(&self, role: Role) -> Option<&OText> {
        self.texts.iter().find(|t| t.role == role)
    }
    pub fn of(&self, role: Role) -> impl Iterator<Item = &OText> {
        self.texts.iter().filter(move |t| t.role == role)
    }
    /// The scene's main line: its title, else its largest text.
    pub fn main_line(&self) -> Option<&OText> {
        self.first(Role::Title).or_else(|| {
            self.texts
                .iter()
                .filter(|t| !t.phonetic)
                .max_by(|a, b| a.size.total_cmp(&b.size))
        })
    }
}

/// A layout shared by several scenes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OLayout {
    pub id: String,
    /// Slot names in the breakdown's order (`title`, `body 1`, `label`, ...; watermarks left out).
    pub slots: Vec<String>,
    /// Scene numbers using it.
    pub scenes: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Outline {
    pub schema: String,
    pub source: String,
    pub width: u32,
    pub height: u32,
    /// `landscape` or `portrait` (a square reference is made landscape).
    pub orientation: String,
    pub duration_ms: u64,
    pub background: String,
    pub accent: Option<String>,
    pub language: Option<String>,
    pub scenes: Vec<OScene>,
    pub layouts: Vec<OLayout>,
    /// What each rule did, by rule id: how many times, and examples.
    pub cleaning: BTreeMap<String, RuleUse>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RuleUse {
    pub count: usize,
    /// A few examples, in words.
    pub examples: Vec<String>,
}

pub const OUTLINE_SCHEMA: &str = "vimmer-remake-outline/1";
const MAX_EXAMPLES: usize = 4;

impl Outline {
    fn note(&mut self, rule: &str, example: impl Into<String>) {
        let u = self.cleaning.entry(rule.to_string()).or_default();
        u.count += 1;
        if u.examples.len() < MAX_EXAMPLES {
            let e = example.into();
            if !u.examples.contains(&e) {
                u.examples.push(e);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Text pieces

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff | 0xac00..=0xd7af)
}

fn has_content(s: &str) -> bool {
    s.chars().any(|c| c.is_alphanumeric())
}

/// A token of a text: a CJK character, or a run of letters, digits and apostrophes; with its byte
/// span in the text and its comparison form (lower case).
#[derive(Debug, Clone, PartialEq)]
pub struct Tok {
    pub start: usize,
    pub end: usize,
    pub key: String,
}

pub fn tokens(s: &str) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut word: Option<usize> = None;
    let flush = |out: &mut Vec<Tok>, from: Option<usize>, to: usize| {
        if let Some(f) = from {
            let key: String = s[f..to].chars().filter(|c| *c != '\'' && *c != '’').flat_map(char::to_lowercase).collect();
            if !key.is_empty() {
                out.push(Tok { start: f, end: to, key });
            }
        }
    };
    for (i, c) in s.char_indices() {
        if is_cjk(c) {
            flush(&mut out, word.take(), i);
            out.push(Tok { start: i, end: i + c.len_utf8(), key: c.to_string() });
        } else if c.is_alphanumeric() || ((c == '\'' || c == '’') && word.is_some()) || c == '|' {
            word.get_or_insert(i);
        } else {
            flush(&mut out, word.take(), i);
        }
    }
    flush(&mut out, word, s.len());
    out
}

/// Characters text recognition takes for one another: where the screen and the speech differ by
/// these only, the speech is kept.
const LOOKALIKES: [(&str, &str); 14] = [
    ("日", "曰"),
    ("己", "已"),
    ("已", "巳"),
    ("未", "末"),
    ("士", "土"),
    ("人", "入"),
    ("l", "i"),
    ("|", "i"),
    ("1", "i"),
    ("1", "l"),
    ("0", "o"),
    ("rn", "m"),
    ("5", "s"),
    ("8", "b"),
];

fn lookalike(screen: &str, speech: &str) -> bool {
    if screen.contains('|') {
        return true;
    }
    let (a, b) = (screen, speech);
    if a.chars().count() == b.chars().count() {
        let diffs: Vec<(char, char)> = a.chars().zip(b.chars()).filter(|(x, y)| x != y).collect();
        return !diffs.is_empty()
            && diffs.iter().all(|(x, y)| {
                let (x, y) = (x.to_string(), y.to_string());
                LOOKALIKES.iter().any(|(p, q)| (*p == x && *q == y) || (*p == y && *q == x))
            });
    }
    LOOKALIKES.iter().any(|(p, q)| a.replace(p, q) == b || a.replace(q, p) == b)
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Op {
    Same(usize, usize),
    Sub(usize, usize),
    /// A token only the screen has.
    Screen(usize),
    /// A token only the speech has.
    Speech(usize),
}

/// Token alignment (edit distance with back-tracking).
fn align(a: &[Tok], b: &[Tok]) -> (usize, Vec<Op>) {
    let (n, m) = (a.len(), b.len());
    let mut d = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in d[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            let cost = usize::from(a[i - 1].key != b[j - 1].key);
            d[i][j] = (d[i - 1][j - 1] + cost).min(d[i - 1][j] + 1).min(d[i][j - 1] + 1);
        }
    }
    let mut ops = Vec::new();
    let (mut i, mut j) = (n, m);
    while i > 0 || j > 0 {
        if i > 0 && j > 0 && d[i][j] == d[i - 1][j - 1] + usize::from(a[i - 1].key != b[j - 1].key) {
            ops.push(if a[i - 1].key == b[j - 1].key { Op::Same(i - 1, j - 1) } else { Op::Sub(i - 1, j - 1) });
            i -= 1;
            j -= 1;
        } else if i > 0 && d[i][j] == d[i - 1][j] + 1 {
            ops.push(Op::Screen(i - 1));
            i -= 1;
        } else {
            ops.push(Op::Speech(j - 1));
            j -= 1;
        }
    }
    ops.reverse();
    (d[n][m], ops)
}

/// How alike two token runs are (1 = the same).
pub fn likeness(a: &[Tok], b: &[Tok]) -> f32 {
    let n = a.len().max(b.len());
    if n == 0 {
        return 1.0;
    }
    1.0 - align(a, b).0 as f32 / n as f32
}

/// The best window of `hay` (token indices `from..to`) that looks like `needle`, and its likeness.
fn best_window(needle: &[Tok], hay: &[Tok]) -> Option<(usize, usize, f32)> {
    let m = needle.len();
    if m == 0 || hay.is_empty() {
        return None;
    }
    let mut best: Option<(usize, usize, f32)> = None;
    let slack = (m / 5).max(1);
    for len in m.saturating_sub(slack).max(1)..=(m + slack).min(hay.len()) {
        for from in 0..=hay.len() - len {
            let l = likeness(needle, &hay[from..from + len]);
            // Ties go to the window closest in length to the needle.
            let closer = |b: &(usize, usize, f32)| len.abs_diff(m) < (b.1 - b.0).abs_diff(m);
            if best.is_none_or(|b| l > b.2 + 1e-6 || ((l - b.2).abs() <= 1e-6 && closer(&b))) {
                best = Some((from, from + len, l));
            }
        }
    }
    best
}

/// Punctuation that closes a sentence or clause, taken along after a matched run.
fn trailing_punct(s: &str, at: usize) -> usize {
    let mut end = at;
    for (i, c) in s[at..].char_indices() {
        if matches!(c, '.' | '?' | '!' | '。' | '？' | '！' | '”' | '"' | '」' | '…' | '，' | ',' | '：' | ':' | '；' | ';') {
            end = at + i + c.len_utf8();
        } else {
            break;
        }
    }
    end
}

/// The minimum tokens a run must have for S2.
const S2_MIN_TOKENS: usize = 3;
const S2_LIKENESS: f32 = 0.7;
/// A long run (12 tokens or more) may differ more: whole words or characters misheard.
const S2_LONG_LIKENESS: f32 = 0.6;

fn s2_threshold(tokens: usize) -> f32 {
    if tokens >= 12 {
        S2_LONG_LIKENESS
    } else {
        S2_LIKENESS
    }
}

/// What S2 did to one piece of speech.
#[derive(Debug, Default)]
struct Merged {
    text: String,
    /// (speech run, screen run) of two tokens around a substitution, to learn from.
    learned: Vec<(String, String)>,
    changed: bool,
}

/// `speech` with each run that matches a screen text (S2) written the screen's way.
fn screen_wording(speech: &str, screen: &[&str]) -> Merged {
    let mut text = speech.to_string();
    let mut learned = Vec::new();
    let mut changed = false;
    for item in screen {
        let st = tokens(item);
        let sp = tokens(&text);
        if st.len() < S2_MIN_TOKENS || sp.len() < S2_MIN_TOKENS {
            continue;
        }
        // The screen text inside the speech, or the speech inside the screen text.
        let (screen_from, screen_to, speech_from, speech_to) = if st.len() <= sp.len() {
            match best_window(&st, &sp) {
                Some((f, t, l)) if l >= s2_threshold(st.len()) => (0, st.len(), f, t),
                _ => continue,
            }
        } else {
            match best_window(&sp, &st) {
                Some((f, t, l)) if l >= s2_threshold(sp.len()) => (f, t, 0, sp.len()),
                _ => continue,
            }
        };
        let a = &st[screen_from..screen_to];
        let b = &sp[speech_from..speech_to];
        let (dist, ops) = align(a, b);
        if dist == 0 {
            continue;
        }
        // The screen's run, except where a token differs only by look-alike characters.
        let mut out = String::new();
        let mut cursor = a[0].start;
        let mut took_screen = false;
        for (k, op) in ops.iter().enumerate() {
            match *op {
                Op::Same(i, _) => {
                    out.push_str(&item[cursor..a[i].end]);
                    cursor = a[i].end;
                }
                Op::Sub(i, j) => {
                    out.push_str(&item[cursor..a[i].start]);
                    if lookalike(&a[i].key, &b[j].key) {
                        out.push_str(&text[b[j].start..b[j].end]);
                    } else {
                        out.push_str(&item[a[i].start..a[i].end]);
                        took_screen = true;
                        // Learn the pair with a neighbour that is the same on both sides.
                        let prev = k.checked_sub(1).and_then(|p| match ops[p] {
                            Op::Same(pi, pj) => Some((pi, pj)),
                            _ => None,
                        });
                        let next = match ops.get(k + 1) {
                            Some(Op::Same(ni, nj)) => Some((*ni, *nj)),
                            _ => None,
                        };
                        let cjk = a[i].key.chars().all(is_cjk) && b[j].key.chars().all(is_cjk);
                        let sep = if cjk { "" } else { " " };
                        if let Some((pi, pj)) = prev {
                            learned.push((format!("{}{sep}{}", b[pj].key, b[j].key), format!("{}{sep}{}", a[pi].key, a[i].key)));
                        }
                        if let Some((ni, nj)) = next {
                            learned.push((format!("{}{sep}{}", b[j].key, b[nj].key), format!("{}{sep}{}", a[i].key, a[ni].key)));
                        }
                    }
                    cursor = a[i].end;
                }
                Op::Screen(i) => {
                    out.push_str(&item[cursor..a[i].end]);
                    cursor = a[i].end;
                    took_screen = true;
                }
                Op::Speech(j) => {
                    // A word the screen lost into a look-alike neighbour (`|couldn't`): kept.
                    let near_lookalike = [k.checked_sub(1), Some(k + 1)].into_iter().flatten().any(|q| match ops.get(q) {
                        Some(Op::Sub(i, jj)) => lookalike(&a[*i].key, &b[*jj].key),
                        _ => false,
                    });
                    if near_lookalike {
                        out.push_str(&text[b[j].start..b[j].end]);
                        if !b[j].key.chars().all(is_cjk) {
                            out.push(' ');
                        }
                    } else {
                        took_screen = true;
                    }
                }
            }
        }
        if !took_screen {
            continue;
        }
        let end = trailing_punct(item, cursor);
        out.push_str(&item[cursor..end]);
        let s_from = b[0].start;
        let s_to = trailing_punct(&text, b[b.len() - 1].end);
        let mut next = String::with_capacity(text.len() + out.len());
        next.push_str(&text[..s_from]);
        next.push_str(&out);
        next.push_str(&text[s_to..]);
        if next != text {
            text = next;
            changed = true;
        }
    }
    Merged { text, learned, changed }
}

/// `text` with every learned two-token correction applied (whole tokens only).
fn apply_learned(text: &str, learned: &[(String, String)]) -> (String, usize) {
    let mut out = text.to_string();
    let mut n = 0;
    for (from, to) in learned {
        let toks = tokens(&out);
        let want: Vec<String> = tokens(from).into_iter().map(|t| t.key).collect();
        let k = want.len();
        if k == 0 || toks.len() < k {
            continue;
        }
        let mut spans = Vec::new();
        let mut i = 0;
        while i + k <= toks.len() {
            if toks[i..i + k].iter().map(|t| t.key.as_str()).eq(want.iter().map(String::as_str)) {
                spans.push((toks[i].start, toks[i + k - 1].end));
                i += k;
            } else {
                i += 1;
            }
        }
        for (a, b) in spans.into_iter().rev() {
            out.replace_range(a..b, to);
            n += 1;
        }
    }
    (out, n)
}

/// How S3 reads a scene's speech against its main line.
#[derive(Debug, PartialEq)]
pub enum ReadOut {
    /// The speech is the line, said `n` times (pieces at the ends counted as readings).
    Line { times: usize, dropped: Vec<String> },
    /// Not a read-out line.
    No,
}

const S3_LIKENESS: f32 = 0.9;
/// A piece of a line left at either end of the speech.
const PIECE_LIKENESS: f32 = 0.85;

/// S3: whether `speech` is `line` read out, given the neighbours' lines.
pub fn read_out(speech: &str, line: &str, prev: Option<&str>, next: Option<&str>) -> ReadOut {
    let lt = tokens(line);
    let mut sp = tokens(speech);
    if lt.len() < 2 || sp.is_empty() {
        return ReadOut::No;
    }
    // The speech is a piece of the line (the rest drifted to a neighbour).
    if sp.len() < lt.len() {
        if let Some((_, _, l)) = best_window(&sp, &lt) {
            if l >= 0.75 && sp.len() * 3 >= lt.len() {
                return ReadOut::Line { times: 1, dropped: Vec::new() };
            }
        }
    }
    // Whole readings, left to right.
    let mut times = 0;
    let mut dropped = Vec::new();
    let mut leftovers: Vec<Vec<Tok>> = Vec::new();
    let mut lead: Vec<Tok> = Vec::new();
    loop {
        match best_window(&lt, &sp) {
            Some((f, t, l)) if l >= S3_LIKENESS && t - f >= 2 => {
                let before: Vec<Tok> = sp[..f].to_vec();
                if times == 0 {
                    lead = before;
                } else if !before.is_empty() {
                    leftovers.push(before);
                }
                times += 1;
                sp = sp[t..].to_vec();
            }
            _ => break,
        }
    }
    if times == 0 {
        return ReadOut::No;
    }
    let tail = sp;
    // How well a short piece matches somewhere in a line (pieces must match nearly exactly).
    let score = |piece: &[Tok], whole: &str| -> f32 {
        let w = tokens(whole);
        if piece.is_empty() || piece.len() >= w.len().max(2) {
            return 0.0;
        }
        best_window(piece, &w).map_or(0.0, |(_, _, l)| l)
    };
    let text_of = |piece: &[Tok]| piece.iter().map(|t| t.key.as_str()).collect::<Vec<_>>().join(" ");
    for (piece, neighbour) in [(&lead, prev), (&tail, next)] {
        if piece.is_empty() {
            continue;
        }
        let own = score(piece, line);
        let theirs = neighbour.map_or(0.0, |n| score(piece, n));
        if own.max(theirs) < PIECE_LIKENESS {
            return ReadOut::No;
        }
        // A piece that fits both is the neighbour's: its line starts (or ends) at the cut.
        if theirs >= own {
            dropped.push(text_of(piece));
        } else {
            times += 1;
        }
    }
    if !leftovers.is_empty() {
        return ReadOut::No;
    }
    ReadOut::Line { times, dropped }
}

// ---------------------------------------------------------------------------------------------
// Building the outline

/// A phonetic line: in slashes or square brackets (text recognition sometimes loses one of the
/// two slashes, so one is enough).
fn phonetic(s: &str) -> bool {
    let t = s.trim().trim_end_matches(['.', '。']);
    t.chars().count() > 3 && (t.starts_with('/') || t.ends_with('/') || (t.starts_with('[') && t.ends_with(']')))
}

/// R4: `words /phonetic/` → (`words`, `/phonetic/`).
fn split_wrapped(s: &str) -> Option<(String, String)> {
    let t = s.trim();
    let slash = t.find('/')?;
    if slash == 0 || !t.ends_with('/') || t[slash + 1..].find('/').is_none() {
        return None;
    }
    let words = t[..slash].trim();
    if words.is_empty() || !words.chars().any(char::is_alphabetic) {
        return None;
    }
    Some((words.to_string(), t[slash..].to_string()))
}

fn short(s: &str) -> String {
    let s: String = s.chars().take(40).collect();
    if s.chars().count() == 40 {
        format!("{s}…")
    } else {
        s
    }
}

fn starts_name(kind: &vimmer_media::breakdown::shots::StartKind) -> String {
    serde_json::to_value(kind).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_else(|| "cut".into())
}

/// The outline of `doc` (see the module docs for the rules).
pub fn outline(doc: &Breakdown) -> Outline {
    let v = &doc.video;
    let orientation = if v.orientation == "portrait" { "portrait" } else { "landscape" };
    let mut o = Outline {
        schema: OUTLINE_SCHEMA.into(),
        source: doc.source.clone(),
        width: v.width,
        height: v.height,
        orientation: orientation.into(),
        duration_ms: v.duration_ms,
        background: v.background.clone(),
        accent: v.accent.clone(),
        language: doc.speech.language.clone(),
        scenes: Vec::new(),
        layouts: Vec::new(),
        cleaning: BTreeMap::new(),
    };
    for shot in &doc.shots {
        let scene = scene_of(&mut o, shot);
        o.scenes.push(scene);
    }
    // Layouts: their slots, less the watermark ones.
    for l in &doc.layouts {
        let slots: Vec<String> = l.slots.iter().filter(|s| s.kind != TextKind::Watermark).map(|s| s.name.clone()).collect();
        let scenes: Vec<usize> = l.shots.clone();
        o.layouts.push(OLayout { id: l.id.clone(), slots, scenes });
    }
    for (i, shot) in doc.shots.iter().enumerate() {
        let Some(sl) = &shot.layout else { continue };
        let Some(layout) = doc.layouts.iter().find(|l| l.id == sl.id) else { continue };
        let mut slots = BTreeMap::new();
        for (slot, value) in layout.slots.iter().zip(&sl.slots) {
            if slot.kind == TextKind::Watermark {
                continue;
            }
            let Some(read) = value else { continue };
            // The cleaned text the slot's item became (R1-R4).
            let scene = &o.scenes[i];
            let found = scene.texts.iter().find(|t| t.read == *read || t.text == *read);
            let cleaned = match found {
                Some(t) => t.text.clone(),
                // R4 moved this item's words: the phonetic part is what is left here.
                None => match split_wrapped(read) {
                    Some((_, ph)) => ph,
                    None => continue,
                },
            };
            slots.insert(slot.name.clone(), cleaned);
        }
        o.scenes[i].layout = Some(sl.id.clone());
        o.scenes[i].slots = slots;
    }
    // A layout slot whose text is phonetic in most rows is phonetic in all (R5).
    for l in o.layouts.clone() {
        for name in &l.slots {
            let rows: Vec<usize> = (0..o.scenes.len()).filter(|&i| o.scenes[i].layout.as_deref() == Some(l.id.as_str())).collect();
            let items: Vec<(usize, usize)> = rows
                .iter()
                .filter_map(|&i| {
                    let v = o.scenes[i].slots.get(name)?;
                    o.scenes[i].texts.iter().position(|t| t.text == *v).map(|k| (i, k))
                })
                .collect();
            let ph = items.iter().filter(|(i, k)| o.scenes[*i].texts[*k].phonetic).count();
            if !items.is_empty() && ph * 10 >= items.len() * 6 {
                for (i, k) in items {
                    if !o.scenes[i].texts[k].phonetic {
                        o.scenes[i].texts[k].phonetic = true;
                        let what = short(&o.scenes[i].texts[k].text);
                        o.note("R5", what);
                    }
                }
            }
        }
    }
    clean_speech(&mut o, doc);
    o
}

fn scene_of(o: &mut Outline, shot: &Shot) -> OScene {
    let mut texts: Vec<OText> = Vec::new();
    for t in &shot.text {
        let what = short(&t.text);
        match t.kind {
            TextKind::Watermark => {
                o.note("R1", what);
                continue;
            }
            TextKind::Caption => {
                o.note("R2", what);
                continue;
            }
            _ => {}
        }
        if !has_content(&t.text) || (t.seen <= 1 && t.confidence < 0.4) {
            o.note("R3", what);
            continue;
        }
        let role = match t.kind {
            TextKind::Title => Role::Title,
            TextKind::Label => Role::Label,
            _ => Role::Body,
        };
        texts.push(OText {
            role,
            text: t.text.trim().to_string(),
            read: t.text.clone(),
            x: t.x,
            y: t.y,
            w: t.w,
            h: t.h,
            size: t.size,
            phonetic: false,
        });
    }
    // R4: words wrapped onto a phonetic line go back to the line above it.
    let mut k = 0;
    while k < texts.len() {
        if let Some((words, ph)) = split_wrapped(&texts[k].text) {
            let above = (0..k).rev().find(|&j| texts[j].role != Role::Label && !texts[j].phonetic);
            if let Some(j) = above {
                let line = texts[j].text.clone();
                let upper = |s: &str| s.chars().any(char::is_alphabetic) && !s.chars().any(char::is_lowercase);
                let words = if upper(&words) && !upper(&line) && words != "I" { words.to_lowercase() } else { words };
                let line = line.trim_end_matches(['.', '…']).trim_end().to_string();
                let joined = format!("{line} {words}").trim().to_string();
                o.note("R4", format!("\"{}\" + \"{}\"", short(&texts[j].text), words));
                texts[j].text = joined;
                texts[k].text = ph;
            }
        }
        if phonetic(&texts[k].text) {
            texts[k].phonetic = true;
            o.note("R5", short(&texts[k].text));
        }
        k += 1;
    }
    let steps = shot
        .steps
        .iter()
        .map(|s| OStep {
            start_ms: s.start_ms.saturating_sub(shot.start_ms),
            end_ms: s.end_ms.saturating_sub(shot.start_ms),
            text: s.text.clone(),
            speech: s.speech.text.trim().to_string(),
        })
        .collect();
    OScene {
        n: shot.index,
        shot: shot.index,
        start_ms: shot.start_ms,
        duration_ms: shot.duration_ms,
        starts: starts_name(&shot.starts.kind),
        transition_ms: shot.starts.transition_ms,
        layout: None,
        slots: BTreeMap::new(),
        texts,
        steps,
        speech: if shot.speech.unreliable { None } else { Some(shot.speech.text.trim().to_string()) },
        speech_notes: Vec::new(),
        uncertain: Vec::new(),
    }
}

/// S1-S3 over every scene.
fn clean_speech(o: &mut Outline, doc: &Breakdown) {
    let available = doc.speech.available;
    let mut learned: Vec<(String, String)> = Vec::new();
    for i in 0..o.scenes.len() {
        let s = &mut o.scenes[i];
        if !available {
            s.speech = None;
            s.speech_notes.push("no speech recognition".into());
            continue;
        }
        if s.speech.is_none() {
            s.speech_notes.push("speech unknown: recognition repeated itself here (S1)".into());
            let n = s.n;
            o.note("S1", format!("scene {n}"));
            continue;
        }
        // S2 on each step's speech, then on the scene's: against the screen, or for a scene with
        // steps against its steps' corrected speech (a row's text carries its translation too).
        let mut notes = Vec::new();
        for step in &mut s.steps {
            let own: Vec<&str> = step.text.iter().map(String::as_str).filter(|t| !phonetic(t)).collect();
            let m = screen_wording(&step.speech, &own);
            if m.changed {
                notes.push(format!("S2 (step): \"{}\" → \"{}\"", short(&step.speech), short(&m.text)));
                step.speech = m.text;
            }
            learned.extend(m.learned);
        }
        let screen: Vec<String> = if s.steps.len() >= 2 {
            s.steps.iter().map(|st| st.speech.clone()).filter(|t| !t.is_empty()).collect()
        } else {
            s.texts.iter().filter(|t| !t.phonetic).map(|t| t.text.clone()).collect()
        };
        let refs: Vec<&str> = screen.iter().map(String::as_str).collect();
        let merged = screen_wording(s.speech.as_deref().unwrap_or(""), &refs);
        if merged.changed {
            notes.push(format!("S2: \"{}\" → \"{}\"", short(s.speech.as_deref().unwrap_or("")), short(&merged.text)));
            s.speech = Some(merged.text);
        }
        learned.extend(merged.learned);
        for n in notes {
            let sn = o.scenes[i].n;
            o.note("S2", format!("scene {sn}: {n}"));
            o.scenes[i].speech_notes.push(n);
        }
    }
    // Learned corrections everywhere (most specific first, each once).
    learned.sort();
    learned.dedup();
    learned.retain(|(a, b)| a != b);
    if !learned.is_empty() {
        for i in 0..o.scenes.len() {
            if let Some(sp) = o.scenes[i].speech.clone() {
                let (fixed, n) = apply_learned(&sp, &learned);
                if n > 0 {
                    let sn = o.scenes[i].n;
                    o.note("S2", format!("scene {sn}: {n} learned correction(s)"));
                    o.scenes[i].speech_notes.push(format!("S2: {n} correction(s) learned from other scenes"));
                    o.scenes[i].speech = Some(fixed);
                }
            }
        }
    }
    // S3: read-out lines.
    let lines: Vec<Option<String>> = o.scenes.iter().map(|s| s.main_line().map(|t| t.text.clone())).collect();
    for i in 0..o.scenes.len() {
        let (Some(sp), Some(line)) = (o.scenes[i].speech.clone(), lines[i].clone()) else { continue };
        if sp.is_empty() || !o.scenes[i].steps.is_empty() {
            continue;
        }
        let prev = i.checked_sub(1).and_then(|p| lines[p].as_deref());
        let next = lines.get(i + 1).and_then(|n| n.as_deref());
        if let ReadOut::Line { times, dropped } = read_out(&sp, &line, prev, next) {
            let said = vec![line.trim().to_string(); times].join(" ");
            if said != sp {
                let sn = o.scenes[i].n;
                let mut what = format!("\"{}\" → the line ×{times}", short(&sp));
                if !dropped.is_empty() {
                    what.push_str(&format!(", dropped from a neighbour: {}", dropped.join(" / ")));
                }
                o.note("S3", format!("scene {sn}: {what}"));
                o.scenes[i].speech_notes.push(format!("S3: {what}"));
                o.scenes[i].speech = Some(said);
            }
        }
    }
}

#[cfg(test)]
pub(crate) fn screen_wording_for_test(speech: &str, screen: &[&str]) -> (String, Vec<(String, String)>) {
    let m = screen_wording(speech, screen);
    (m.text, m.learned)
}

#[cfg(test)]
pub(crate) fn apply_learned_for_test(text: &str, learned: &[(String, String)]) -> String {
    apply_learned(text, learned).0
}
