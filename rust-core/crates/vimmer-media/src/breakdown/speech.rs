//! Speech of a finished video, split by shot.
//!
//! Recognition is the existing whisper path ([`crate::WhisperCli`]); its tokens become words
//! here, words become sentences with [`crate::segments_from_words`] (a new one after clause
//! punctuation or a pause of 0.7 s), and each sentence goes **whole** to the shot in which most
//! of its time is spoken (ties: the earlier shot). A sentence entirely in a gap between shots
//! cannot happen (shots cover the video).

use serde::{Deserialize, Serialize};

use crate::align::{is_cjk, RecognizedToken};
use crate::understanding::{segments_from_words, Span, TimedWord};

/// Words from whisper tokens: a token that starts with a space, or holds a CJK character,
/// starts a new word; any other token continues the previous one (whisper splits words into
/// pieces). Times in ms; texts keep their leading space so they concatenate to the text.
pub fn words_from_tokens(tokens: &[RecognizedToken]) -> Vec<TimedWord> {
    let mut out: Vec<TimedWord> = Vec::new();
    for t in tokens {
        if t.text.is_empty() {
            continue;
        }
        let starts_word = t.text.starts_with(char::is_whitespace) || t.text.chars().any(is_cjk) || out.is_empty();
        let continues_cjk = out.last().is_some_and(|w| w.text.chars().last().is_some_and(is_cjk));
        let punct_only = t.text.chars().all(|c| !c.is_alphanumeric());
        if punct_only && !out.is_empty() {
            let last = out.last_mut().expect("a word");
            last.text.push_str(&t.text);
            last.end_ms = last.end_ms.max(t.end_ms);
        } else if starts_word || continues_cjk {
            out.push(TimedWord { text: t.text.clone(), start_ms: t.start_ms, end_ms: t.end_ms.max(t.start_ms) });
        } else {
            let last = out.last_mut().expect("a word");
            last.text.push_str(&t.text);
            last.end_ms = last.end_ms.max(t.end_ms);
        }
    }
    out
}

/// What is said in one shot.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ShotSpeech {
    /// The sentences, joined.
    pub text: String,
    /// The sentences (each wholly in this shot), times in the video.
    pub sentences: Vec<Span>,
    /// Recognition repeated itself during this shot ([`repetition_loops`]): what it heard
    /// there was dropped, and what is left may be incomplete.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unreliable: bool,
}

/// A run of the same sentence this long is recognition looping, not someone repeating it (s).
pub const LOOP_MIN_S: u64 = 30;
/// ... as is a run of this many.
pub const LOOP_MIN_COUNT: usize = 6;

/// Stretches where recognition repeated itself: runs of the same sentence (letters and digits
/// compared, at least 8 of them), one after another, lasting [`LOOP_MIN_S`] or more or
/// [`LOOP_MIN_COUNT`] times or more. A teacher reading a sentence three times in ten seconds
/// is not one. Each stretch with the repeated sentence.
pub fn repetition_loops(words: &[TimedWord]) -> Vec<Span> {
    let key = |t: &str| t.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let sentences = segments_from_words(words);
    let mut out = Vec::new();
    let mut i = 0;
    while i < sentences.len() {
        let k = key(&sentences[i].text);
        let mut j = i + 1;
        while j < sentences.len() && key(&sentences[j].text) == k {
            j += 1;
        }
        let (from, to) = (sentences[i].start_ms, sentences[j - 1].end_ms);
        if k.chars().count() >= 8 && j - i >= 2 && (to.saturating_sub(from) >= LOOP_MIN_S * 1000 || j - i >= LOOP_MIN_COUNT) {
            out.push(Span { start_ms: from, end_ms: to, text: sentences[i].text.clone() });
        }
        i = j;
    }
    out
}

/// Splits the speech by shot: `shots` are `(from_ms, to_ms)` in order. A sentence belongs to
/// the shot that holds most of its time.
pub fn split_by_shot(words: &[TimedWord], shots: &[(u64, u64)]) -> Vec<ShotSpeech> {
    let mut out = vec![ShotSpeech::default(); shots.len()];
    if shots.is_empty() {
        return out;
    }
    for s in segments_from_words(words) {
        let overlap = |&(a, b): &(u64, u64)| s.end_ms.min(b).saturating_sub(s.start_ms.max(a));
        let mut best = 0;
        let mut best_ms = 0;
        for (i, shot) in shots.iter().enumerate() {
            let o = overlap(shot);
            if o > best_ms {
                best_ms = o;
                best = i;
            }
        }
        if best_ms == 0 {
            // A zero-length sentence: the shot holding its start.
            best = shots.iter().rposition(|&(a, _)| a <= s.start_ms).unwrap_or(0);
        }
        out[best].sentences.push(s);
    }
    for sp in &mut out {
        sp.text = join_sentences(&sp.sentences);
    }
    out
}

fn join_sentences(sentences: &[Span]) -> String {
    let mut text = String::new();
    for s in sentences {
        let cjk = s.text.chars().next().is_some_and(is_cjk) && text.chars().last().is_some_and(is_cjk);
        if !text.is_empty() && !cjk {
            text.push(' ');
        }
        text.push_str(&s.text);
    }
    text
}

/// Splits a shot's sentences by step (`steps` are `(from_ms, to_ms)`, in order, with gaps
/// between them): a sentence goes to the step that overlaps most of it; a sentence that
/// overlaps no step, or a step by less than a third of its time, goes to none.
pub fn split_by_steps(sentences: &[Span], steps: &[(u64, u64)]) -> Vec<ShotSpeech> {
    let mut out = vec![ShotSpeech::default(); steps.len()];
    // A fragment without closing punctuation (whisper broke a sentence at a pause) joins the
    // sentence after it when that follows within 1.5 s.
    let mut joined: Vec<Span> = Vec::new();
    let mut carry: Option<Span> = None;
    for s in sentences {
        let mut s = s.clone();
        if let Some(c) = carry.take() {
            if s.start_ms <= c.end_ms + 1500 {
                s = Span { start_ms: c.start_ms, end_ms: s.end_ms, text: format!("{} {}", c.text, s.text) };
            } else {
                joined.push(c);
            }
        }
        let open = !s.text.trim_end().ends_with(['.', '!', '?', '。', '！', '？', '…', '"', '”']);
        if open {
            carry = Some(s);
        } else {
            joined.push(s);
        }
    }
    joined.extend(carry);
    for s in &joined {
        let len = s.end_ms.saturating_sub(s.start_ms).max(1);
        let best = steps
            .iter()
            .enumerate()
            .map(|(i, &(a, b))| (s.end_ms.min(b).saturating_sub(s.start_ms.max(a)), i))
            .max_by_key(|&(o, i)| (o, std::cmp::Reverse(i)));
        if let Some((o, i)) = best {
            if o * 3 >= len {
                out[i].sentences.push(s.clone());
            }
        }
    }
    for sp in &mut out {
        sp.text = join_sentences(&sp.sentences);
    }
    out
}

/// How the cuts sit on the music's beats.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BeatFit {
    /// Cuts within [`ON_BEAT_MS`] of a beat.
    pub on_beat: usize,
    pub cuts: usize,
    /// What chance alone would give: `2 * ON_BEAT_MS / beat period`.
    pub by_chance: f64,
    /// Mean distance of a cut from its nearest beat, ms.
    pub mean_offset_ms: f64,
}

/// A cut this close to a beat is on it (two frames at 30 fps).
pub const ON_BEAT_MS: f64 = 70.0;

/// How `cuts_ms` sit on `beats_ms` (sorted).
pub fn beat_fit(cuts_ms: &[f64], beats_ms: &[f64], bpm: f64) -> BeatFit {
    let mut on = 0;
    let mut total = 0.0;
    for &c in cuts_ms {
        let d = beats_ms.iter().map(|b| (b - c).abs()).fold(f64::INFINITY, f64::min);
        if d.is_finite() {
            total += d;
            on += usize::from(d <= ON_BEAT_MS);
        }
    }
    let period = if bpm > 0.0 { 60_000.0 / bpm } else { f64::INFINITY };
    BeatFit {
        on_beat: on,
        cuts: cuts_ms.len(),
        by_chance: (2.0 * ON_BEAT_MS / period).min(1.0),
        mean_offset_ms: if cuts_ms.is_empty() { 0.0 } else { (total / cuts_ms.len() as f64).round() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(text: &str, s: u64, e: u64) -> TimedWord {
        TimedWord { text: text.into(), start_ms: s, end_ms: e }
    }

    #[test]
    fn tokens_become_words() {
        let t = |s: &str, a, b| RecognizedToken::new(s, a, b);
        let words = words_from_tokens(&[t(" Hel", 0, 100), t("lo", 100, 200), t(",", 200, 210), t(" world", 300, 500), t("你", 600, 700), t("好", 700, 800)]);
        let texts: Vec<&str> = words.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(texts, vec![" Hello,", " world", "你", "好"]);
        assert_eq!((words[0].start_ms, words[0].end_ms), (0, 210));
    }

    #[test]
    fn a_sentence_repeated_for_a_minute_is_a_loop_and_read_three_times_is_not() {
        let mut words = Vec::new();
        // Read three times in 12 s.
        for k in 0..3u64 {
            words.push(w(" How much do you earn?", k * 4000, k * 4000 + 1500));
        }
        words.push(w(" Fine, thanks.", 13_000, 14_000));
        // Then the same sentence every 4 s for 40 s.
        for k in 0..10u64 {
            words.push(w(" I would like to see my son.", 20_000 + k * 4000, 21_500 + k * 4000));
        }
        let loops = repetition_loops(&words);
        assert_eq!(loops.len(), 1, "{loops:?}");
        assert_eq!((loops[0].start_ms, loops[0].end_ms), (20_000, 57_500));
        assert!(loops[0].text.contains("see my son"));
    }

    #[test]
    fn sentences_go_to_the_step_that_holds_them() {
        let sp = |t: &str, a, b| Span { start_ms: a, end_ms: b, text: t.into() };
        let sentences = vec![sp("Before any.", 0, 400), sp("One", 600, 700), sp("more.", 1500, 2300), sp("Two.", 3000, 5800), sp("Between.", 6000, 6400)];
        let split = split_by_steps(&sentences, &[(800, 2400), (3000, 5900)]);
        assert_eq!(split[0].text, "One more.");
        assert_eq!(split[1].text, "Two.");
    }

    #[test]
    fn a_sentence_goes_to_the_shot_where_most_of_it_is_spoken() {
        let words = vec![
            w(" One", 0, 400),
            w(" two.", 400, 900),
            // Crosses the cut at 2000: 1500..2100 is mostly before it.
            w(" Three", 1500, 1900),
            w(" four.", 1900, 2100),
            // 2800..3600, mostly after.
            w(" Five", 2800, 2950),
            w(" six.", 2950, 3600),
        ];
        let split = split_by_shot(&words, &[(0, 2000), (2000, 3000), (3000, 5000)]);
        assert_eq!(split[0].text, "One two. Three four.");
        assert_eq!(split[1].text, "");
        assert_eq!(split[2].text, "Five six.");
        assert_eq!(split[0].sentences.len(), 2);
    }

    #[test]
    fn cuts_on_beats() {
        let beats: Vec<f64> = (0..20).map(|i| i as f64 * 500.0).collect();
        let fit = beat_fit(&[1000.0, 2030.0, 3250.0], &beats, 120.0);
        assert_eq!(fit.on_beat, 2);
        assert_eq!(fit.cuts, 3);
        assert!((fit.by_chance - 0.28).abs() < 1e-9);
    }
}
