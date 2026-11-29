//! Layers that start on words of the narration (`Layer::cue`), the pure part: a row's highlight
//! that should light up when its sentence is said. A remade video sets it (`vimmer remake`, the
//! app's "Import a video…"): the reference lit each row on its own clock, and a new voice speaks
//! at another pace, so the row's highlight is moved onto the first word of its sentence once the
//! synthesized narration's words are known (the same aligned words text pages follow,
//! [`crate::page_timing`]).
//!
//! * Each cue is found in the narration text in turn (letters and digits only, case ignored; the
//!   first [`CUE_KEY_CHARS`] of them), after the one before it; its time is the start of the
//!   aligned word holding that place, [`CUE_LEAD_MS`] early.
//! * A cued layer starts there. One with an end ends where the next cued layer starts (the
//!   highlight moves on), the last one keeps its length; never past the scene, never shorter than
//!   [`MIN_CUE_MS`].
//! * When any cue of a scene is not found, or the words are not known, nothing of that scene
//!   moves: its layers keep their own times (in a remade video, the reference's clock).

use crate::model::Scene;
use crate::text_layout::key_len;

/// A cued layer starts this long before its first word is said.
pub const CUE_LEAD_MS: u64 = 150;
/// The cue is found by at most this many letters and digits of its start.
pub const CUE_KEY_CHARS: usize = 40;
/// A cued layer with an end lasts at least this long.
pub const MIN_CUE_MS: u64 = 300;

fn key(s: &str) -> Vec<char> {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Where each cue starts in `narration`, in letters and digits from its start, each after the
/// one before. `None` when one is not there.
pub fn cue_offsets(narration: &str, cues: &[&str]) -> Option<Vec<usize>> {
    let text = key(narration);
    let mut from = 0usize;
    let mut out = Vec::with_capacity(cues.len());
    for cue in cues {
        let k: Vec<char> = key(cue).into_iter().take(CUE_KEY_CHARS).collect();
        if k.is_empty() || from > text.len() {
            return None;
        }
        let at = (from..=text.len().saturating_sub(k.len())).find(|&i| text[i..].starts_with(&k))?;
        out.push(at);
        from = at + 1;
    }
    Some(out)
}

/// When the letter at each offset is said: the start of the word that holds it (`words`: text,
/// start, end, from the scene start, spelling the narration in order). `None` when an offset is
/// past the words.
pub fn offset_times(offsets: &[usize], words: &[(String, u64, u64)]) -> Option<Vec<u64>> {
    let mut out = Vec::with_capacity(offsets.len());
    for &o in offsets {
        let mut seen = 0usize;
        let mut found = None;
        for (w, at, _) in words {
            let len = key_len(w) as usize;
            if len > 0 && seen + len > o {
                found = Some(*at);
                break;
            }
            seen += len;
        }
        out.push(found?);
    }
    Some(out)
}

/// Moves the cued layers of `scene` onto the words of its narration (`words` from the scene's
/// start). Returns how many moved, or why none did.
pub fn time_cued_layers(scene: &mut Scene, words: &[(String, u64, u64)]) -> Result<usize, String> {
    let Some(narration) = scene.spoken_text().map(str::to_string) else {
        return Err("it has no narration".into());
    };
    let mut cued: Vec<usize> = scene.layers.iter().enumerate().filter(|(_, l)| l.cue.as_deref().is_some_and(|c| !c.trim().is_empty())).map(|(i, _)| i).collect();
    if cued.is_empty() {
        return Ok(0);
    }
    cued.sort_by_key(|&i| (scene.layers[i].start_ms, i));
    let cues: Vec<&str> = cued.iter().map(|&i| scene.layers[i].cue.as_deref().unwrap_or("")).collect();
    let offsets = cue_offsets(&narration, &cues).ok_or_else(|| "a row's words are not in its narration".to_string())?;
    let times = offset_times(&offsets, words).ok_or_else(|| "a row's words were not heard in the narration".to_string())?;
    let duration = scene.duration_ms;
    let starts: Vec<u64> = times.iter().map(|t| t.saturating_sub(CUE_LEAD_MS).min(duration.saturating_sub(MIN_CUE_MS))).collect();
    for (k, &i) in cued.iter().enumerate() {
        let l = &mut scene.layers[i];
        let start = starts[k];
        if let Some(end) = l.end_ms {
            let next = starts.get(k + 1).copied().filter(|n| *n > start);
            let own = end.saturating_sub(l.start_ms);
            let end = next.unwrap_or(start + own).clamp(start + MIN_CUE_MS, duration.max(start + MIN_CUE_MS)).min(duration);
            l.end_ms = Some(end.max(start + 1));
        }
        l.start_ms = start;
    }
    Ok(cued.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(json: serde_json::Value) -> Scene {
        serde_json::from_value(json).unwrap()
    }

    fn rows(narration: &str) -> Scene {
        let hl = |n: u64, cue: &str, start: u64| serde_json::json!({"id": format!("step-{n}-hl"), "kind": "shape", "x": 0.1, "y": 0.1, "width": 0.8, "height": 0.1,
            "fill": "#ffffff", "start_ms": start, "end_ms": start + 2000, "cue": cue});
        scene(serde_json::json!({"id": "rows", "duration_ms": 12_000, "narration": {"text": narration},
            "layers": [hl(1, "Water the roots.", 800), hl(2, "Water the roots at dawn.", 3300), hl(3, "Water the roots at dawn, not at noon.", 5800),
                       {"id": "title", "kind": "text", "x": 0.1, "y": 0.05, "width": 0.8, "text": "Growing a sentence", "start_ms": 200}]}))
    }

    /// Words of `text`, one every `step` ms from `from`.
    fn words(text: &str, from: u64, step: u64) -> Vec<(String, u64, u64)> {
        text.split_whitespace().enumerate().map(|(k, w)| (w.to_string(), from + k as u64 * step, from + k as u64 * step + step - 50)).collect()
    }

    const SAID: &str = "Water the roots. Water the roots at dawn. Water the roots at dawn, not at noon.";

    #[test]
    fn each_highlight_starts_on_its_sentence_and_ends_when_the_next_starts() {
        let mut s = rows(SAID);
        // A slower voice than the reference: 500 ms a word, from 1 s.
        let w = words(SAID, 1000, 500);
        assert_eq!(time_cued_layers(&mut s, &w), Ok(3));
        let at = |id: &str| s.layers.iter().find(|l| l.id == id).map(|l| (l.start_ms, l.end_ms)).unwrap();
        // Words 0, 3 and 8 start the sentences.
        assert_eq!(at("step-1-hl"), (850, Some(2350)));
        assert_eq!(at("step-2-hl"), (2350, Some(4850)));
        assert_eq!(at("step-3-hl"), (4850, Some(6850)), "the last keeps its length");
        assert_eq!(at("title"), (200, None), "a layer without a cue is not moved");
        // Serialized as it came, plus the times.
        let back = serde_json::to_value(&s).unwrap();
        assert_eq!(back["layers"][0]["cue"], "Water the roots.");
    }

    #[test]
    fn nothing_moves_when_a_cue_is_missing_or_the_words_run_short() {
        let mut s = rows("Water the roots. Something else entirely.");
        let before = s.clone();
        assert!(time_cued_layers(&mut s, &words(SAID, 1000, 500)).is_err());
        assert_eq!(s, before);
        let mut s = rows(SAID);
        assert!(time_cued_layers(&mut s, &words("Water the roots. Water", 0, 400)).is_err());
        assert_eq!(s, before_of(SAID));
        let mut silent = rows(SAID);
        silent.narration = None;
        assert!(time_cued_layers(&mut silent, &[]).is_err());
    }

    fn before_of(said: &str) -> Scene {
        rows(said)
    }

    #[test]
    fn repeated_sentences_are_found_in_order_and_times_stay_inside_the_scene() {
        assert_eq!(cue_offsets("one two. one two three. one two three four.", &["one two", "one two three", "one two three four"]), Some(vec![0, 6, 17]));
        assert_eq!(cue_offsets("Àb, CD!", &["cd"]), Some(vec![2]));
        assert_eq!(cue_offsets("abc", &["", "a"]), None);
        assert_eq!(offset_times(&[0, 6], &[("one".into(), 10, 90), ("two.".into(), 100, 190), ("one".into(), 200, 290), ("two".into(), 300, 390)]), Some(vec![10, 200]));
        // A narration longer than the scene: the highlights still end inside it.
        let mut s = rows(SAID);
        s.duration_ms = 4000;
        time_cued_layers(&mut s, &words(SAID, 1000, 500)).unwrap();
        assert!(s.layers.iter().all(|l| l.start_ms + MIN_CUE_MS <= 4000 && l.end_ms.is_none_or(|e| e <= 4000 && e > l.start_ms)), "{:?}", s.layers.iter().map(|l| (l.start_ms, l.end_ms)).collect::<Vec<_>>());
    }
}
