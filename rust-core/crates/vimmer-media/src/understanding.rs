//! What P3 knows about the content of a project's media (`docs/P3-接口约定.md` sections 1 and 2):
//! the two optional fields of a `media.json` entry, and the pure rules around them.
//!
//! - [`Understanding`]: a summary, tags, shots and a quality note written by a model, only when
//!   the user asks (the API call itself is `vimmer-storyboard`'s `understand`).
//! - [`Transcript`]: what local whisper heard, as sentence-level segments. Never sent anywhere by
//!   this module; the word-level times stay in the recognition cache.
//!
//! Both carry the content `key` of the file they describe. When the entry's key changes (the
//! content was replaced) they are kept but are stale ([`Freshness::Stale`]); nothing is redone
//! automatically. A field that cannot be read is treated as absent (so a damaged field never
//! makes the whole list unreadable, which would rebuild it with new ids).
//!
//! Frames sent for understanding: [`frame_count`], [`frame_times`], [`fit_long_edge`] and the
//! ffmpeg arguments [`frame_args`].

use std::path::Path;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::align::is_cjk;

/// Version of both fields' shape.
pub const UNDERSTANDING_VERSION: u32 = 1;
pub const TRANSCRIPT_VERSION: u32 = 1;
/// Most tags kept.
pub const MAX_TAGS: usize = 8;

/// Frames of a video: the default count, one more per further 30 s, at most this many.
pub const BASE_FRAMES: u32 = 6;
pub const MAX_FRAMES: u32 = 12;
pub const FRAME_STEP_MS: u64 = 30_000;
/// Long edge of a video frame and of a picture, in pixels (never enlarged).
pub const FRAME_LONG_EDGE: u32 = 768;
pub const IMAGE_LONG_EDGE: u32 = 1024;

/// A model's description of one file (`understanding` in `media.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Understanding {
    #[serde(default = "understanding_version")]
    pub version: u32,
    /// The file's content key when it was described.
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub model: String,
    /// When it was written (ms since the epoch).
    #[serde(default)]
    pub at_ms: u64,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// In the file's own time, in order, not overlapping. Empty for a picture.
    #[serde(default)]
    pub shots: Vec<Span>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality: Option<Quality>,
    /// Fields of later versions.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// A stretch of a file: a shot, or a transcript segment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Span {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Quality {
    #[serde(default = "yes")]
    pub usable: bool,
    #[serde(default)]
    pub notes: String,
}

/// What local recognition heard in one file (`transcript` in `media.json`). `text` empty and no
/// segments: recognized, no speech.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transcript {
    #[serde(default = "transcript_version")]
    pub version: u32,
    #[serde(default)]
    pub key: String,
    /// Whisper language code (`zh`, `en` …) when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub segments: Vec<Span>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn understanding_version() -> u32 {
    UNDERSTANDING_VERSION
}
fn transcript_version() -> u32 {
    TRANSCRIPT_VERSION
}
fn yes() -> bool {
    true
}

/// Reads an optional field, treating a value of the wrong shape as absent.
pub(crate) fn lenient<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let v = Option::<Value>::deserialize(d)?;
    Ok(v.and_then(|v| serde_json::from_value(v).ok()))
}

/// Whether a field describes the file as it is now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Freshness {
    Absent,
    Fresh,
    /// Written for other content (the file was replaced): shown as "needs re-analysis".
    Stale,
}

impl Freshness {
    pub fn of(field_key: Option<&str>, entry_key: &str) -> Self {
        match field_key {
            None => Freshness::Absent,
            Some(k) if !k.is_empty() && k == entry_key => Freshness::Fresh,
            Some(_) => Freshness::Stale,
        }
    }
}

impl crate::ManifestEntry {
    pub fn understanding_freshness(&self) -> Freshness {
        Freshness::of(self.understanding.as_ref().map(|u| u.key.as_str()), &self.key)
    }
    pub fn transcript_freshness(&self) -> Freshness {
        Freshness::of(self.transcript.as_ref().map(|t| t.key.as_str()), &self.key)
    }
    /// The transcript when it describes the current content.
    pub fn fresh_transcript(&self) -> Option<&Transcript> {
        self.transcript.as_ref().filter(|t| t.key == self.key && !t.key.is_empty())
    }
    /// The file may have speech to transcribe: audio, or a video with a sound track (a video
    /// whose probe did not say is tried).
    pub fn may_have_speech(&self) -> bool {
        !self.missing && (self.kind == "audio" || (self.kind == "video" && self.has_audio != Some(false)))
    }
}

// ---------------------------------------------------------------------------------------------
// Frames

/// How many frames of a video of `duration_ms` are sent: 6, one more for each further full 30 s
/// (60 s → 7, 90 s → 8 …), at most 12.
pub fn frame_count(duration_ms: u64) -> u32 {
    let extra = duration_ms.saturating_sub(FRAME_STEP_MS) / FRAME_STEP_MS;
    (BASE_FRAMES as u64 + extra).min(MAX_FRAMES as u64) as u32
}

/// Evenly spaced frame times: the middle of each of `n` equal parts, so neither the (often black)
/// first frame nor the last is taken.
pub fn frame_times(duration_ms: u64, n: u32) -> Vec<u64> {
    let n = u64::from(n.max(1));
    (0..n).map(|i| (duration_ms * (2 * i + 1)) / (2 * n)).collect()
}

/// `(width, height)` scaled so the long edge is at most `long_edge` (never enlarged), each side
/// at least 1.
pub fn fit_long_edge(width: u32, height: u32, long_edge: u32) -> (u32, u32) {
    let (w, h) = (width.max(1), height.max(1));
    let long = w.max(h);
    if long <= long_edge {
        return (w, h);
    }
    let scale = f64::from(long_edge) / f64::from(long);
    let fit = |x: u32| ((f64::from(x) * scale).round() as u32).max(1);
    (fit(w), fit(h))
}

/// ffmpeg arguments writing one JPEG of `src` at `at_ms` (`None`: a still picture) to `dst`, the
/// long edge at most `long_edge`. Seeking before `-i` is fast and frame-accurate enough here.
pub fn frame_args(src: &Path, at_ms: Option<u64>, dst: &Path, long_edge: u32) -> Vec<String> {
    let mut args: Vec<String> = ["-y", "-hide_banner", "-loglevel", "error"].map(String::from).to_vec();
    if let Some(ms) = at_ms {
        args.extend(["-ss".into(), format!("{:.3}", ms as f64 / 1000.0)]);
    }
    args.extend(["-i".into(), src.display().to_string()]);
    let e = long_edge;
    args.extend([
        "-frames:v".into(),
        "1".into(),
        "-vf".into(),
        format!("scale='min({e},iw)':'min({e},ih)':force_original_aspect_ratio=decrease,format=yuvj420p"),
        "-q:v".into(),
        "4".into(),
        dst.display().to_string(),
    ]);
    args
}

// ---------------------------------------------------------------------------------------------
// Transcript

/// A pause this long between two words starts a new segment.
pub const SEGMENT_PAUSE_MS: u64 = 700;
/// A segment longer than this many units (CJK characters / words) is cut at the next word.
pub const SEGMENT_MAX_UNITS: usize = 40;

/// One recognized word, in the file's time; `text` keeps its spacing and punctuation, so the
/// texts concatenate to the recognized text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimedWord {
    pub text: String,
    pub start_ms: u64,
    pub end_ms: u64,
}

fn ends_clause(text: &str) -> bool {
    text.trim_end()
        .chars()
        .last()
        .is_some_and(|c| "。！？!?；;，,、…".contains(c) || (c == '.' && !text.trim_end().ends_with("..")))
}

/// Segments of recognized words: a new one after clause punctuation, at a pause of
/// [`SEGMENT_PAUSE_MS`], or past [`SEGMENT_MAX_UNITS`] units. Texts are trimmed; empty ones
/// dropped.
pub fn segments_from_words(words: &[TimedWord]) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    let mut cur: Option<Span> = None;
    let mut units = 0usize;
    for (i, w) in words.iter().enumerate() {
        let gap = i > 0 && w.start_ms.saturating_sub(words[i - 1].end_ms) >= SEGMENT_PAUSE_MS;
        if gap || units >= SEGMENT_MAX_UNITS {
            out.extend(cur.take());
            units = 0;
        }
        let span = cur.get_or_insert_with(|| Span { start_ms: w.start_ms, end_ms: w.end_ms, text: String::new() });
        span.text.push_str(&w.text);
        span.end_ms = span.end_ms.max(w.end_ms);
        units += 1;
        if ends_clause(&w.text) {
            out.extend(cur.take());
            units = 0;
        }
    }
    out.extend(cur);
    out.into_iter()
        .filter_map(|mut s| {
            s.text = s.text.trim().to_string();
            (!s.text.is_empty()).then_some(s)
        })
        .collect()
}

/// The transcript of a file with content `key` from its recognized words.
pub fn transcript_from_words(key: &str, language: Option<String>, words: &[TimedWord]) -> Transcript {
    let text: String = words.iter().map(|w| w.text.as_str()).collect::<String>().trim().to_string();
    let language = language.or_else(|| crate::guess_language(&text).map(String::from));
    Transcript {
        version: TRANSCRIPT_VERSION,
        key: key.to_string(),
        language,
        segments: segments_from_words(words),
        text,
        extra: Map::new(),
    }
}

/// Rough token count of text for an estimate: one per CJK character, one per four other
/// characters (rounded up).
pub fn rough_tokens(text: &str) -> u64 {
    let (mut cjk, mut other) = (0u64, 0u64);
    for c in text.chars() {
        if is_cjk(c) {
            cjk += 1;
        } else {
            other += 1;
        }
    }
    cjk + other.div_ceil(4)
}

// ---------------------------------------------------------------------------------------------
// Transcription through the render's recognition

/// Id of the one scene of [`transcription_timeline`].
pub const TRANSCRIPTION_SCENE: &str = "transcript";

/// A one-scene timeline whose only speech is the sound of `entry` (a video's sound track, or an
/// audio file as an unscripted recording, scene index 0), with automatic subtitles on and the
/// project's recognition `language` (`None`: as the render's default, guessed). Recognizing it
/// with the render's own recognition (`vimmer_scheduler::recognize_speech`) gives the cache key
/// and cache file a render of that file would use, so later subtitles cost nothing more.
/// `None` for a file without sound or length.
pub fn transcription_timeline(entry: &crate::ManifestEntry, language: Option<&str>) -> Option<vimmer_dsl::VideoTimeline> {
    if !entry.may_have_speech() {
        return None;
    }
    let duration = entry.duration_ms.filter(|&d| d > 0)?;
    let mut scene = serde_json::json!({
        "id": TRANSCRIPTION_SCENE,
        "duration_ms": duration,
        "text": null,
        "highlights": [],
        "image": null,
        "motion": "static",
        "audio": null,
    });
    if entry.kind == "video" {
        scene["video"] = serde_json::json!({ "src": entry.path, "volume": 1.0 });
    } else {
        scene["audio"] = serde_json::json!({ "source": entry.path });
    }
    let mut subtitles = serde_json::json!({ "auto": "on", "word_timing": true });
    if let Some(l) = language.filter(|l| !l.trim().is_empty()) {
        subtitles["language"] = Value::String(l.to_string());
    }
    let timeline = serde_json::json!({
        "fps": 30,
        "resolution": { "width": 1280, "height": 720 },
        "scenes": [scene],
        "subtitles": [],
        "settings": { "subtitles": subtitles },
    });
    serde_json::from_value(timeline).ok()
}

/// The recognition language a project's renders use: `settings.subtitles.language` of its
/// `timeline.json` (`None` when unset or `auto`: the render guesses / whisper detects).
pub fn project_recognition_language(project: &Path) -> Option<String> {
    let text = std::fs::read_to_string(project.join("timeline.json")).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    v.pointer("/settings/subtitles/language")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|l| !l.is_empty() && *l != "auto")
        .map(String::from)
}

/// The project's language (`lang` of its `project.json`: `zh`, `en`, `ja`), the language
/// descriptions are written in.
pub fn project_language(project: &Path) -> Option<String> {
    let text = std::fs::read_to_string(project.join("project.json")).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    v.get("lang").and_then(Value::as_str).filter(|l| !l.trim().is_empty()).map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Manifest, ManifestEntry};

    fn entry(key: &str) -> ManifestEntry {
        serde_json::from_value(serde_json::json!({
            "id": "m_00000001", "path": "assets/a.mp4", "kind": "video", "key": key,
            "bytes": 1, "modifiedMs": 1, "durationMs": 9000, "hasAudio": true,
        }))
        .unwrap()
    }

    fn understanding(key: &str) -> Understanding {
        Understanding {
            version: 1,
            key: key.into(),
            model: "claude-haiku-5-5".into(),
            at_ms: 5,
            summary: "海边日落".into(),
            tags: vec!["海滩".into()],
            shots: vec![Span { start_ms: 0, end_ms: 4200, text: "远景".into() }],
            quality: Some(Quality { usable: true, notes: "前 1 秒手抖".into() }),
            extra: Map::new(),
        }
    }

    #[test]
    fn both_fields_round_trip_in_the_contracts_shape() {
        let mut e = entry("k1");
        e.understanding = Some(understanding("k1"));
        e.transcript = Some(Transcript {
            version: 1,
            key: "k1".into(),
            language: Some("zh".into()),
            text: "今天我们来看".into(),
            segments: vec![Span { start_ms: 0, end_ms: 2790, text: "今天我们来看".into() }],
            extra: Map::new(),
        });
        let v = serde_json::to_value(&e).unwrap();
        assert_eq!(v["understanding"]["atMs"], 5);
        assert_eq!(v["understanding"]["shots"][0]["startMs"], 0);
        assert_eq!(v["understanding"]["shots"][0]["endMs"], 4200);
        assert_eq!(v["understanding"]["quality"]["usable"], true);
        assert_eq!(v["transcript"]["segments"][0]["endMs"], 2790);
        let back: ManifestEntry = serde_json::from_value(v).unwrap();
        assert_eq!(back, e);
        // Absent fields are not written.
        let plain = serde_json::to_value(entry("k1")).unwrap();
        assert!(plain.get("understanding").is_none() && plain.get("transcript").is_none());
    }

    #[test]
    fn a_damaged_field_reads_as_absent_and_unknown_inner_fields_survive() {
        let mut v = serde_json::to_value(entry("k1")).unwrap();
        v["understanding"] = serde_json::json!({"summary": 5});
        v["transcript"] = serde_json::json!({"key": "k1", "text": "hi", "segments": [], "words": ["kept"]});
        let e: ManifestEntry = serde_json::from_value(v).unwrap();
        assert!(e.understanding.is_none());
        let t = e.transcript.as_ref().unwrap();
        assert_eq!(t.extra["words"][0], "kept");
        assert_eq!(serde_json::to_value(&e).unwrap()["transcript"]["words"][0], "kept");
    }

    #[test]
    fn freshness_follows_the_content_key() {
        let mut e = entry("k1");
        assert_eq!(e.understanding_freshness(), Freshness::Absent);
        e.understanding = Some(understanding("k1"));
        assert_eq!(e.understanding_freshness(), Freshness::Fresh);
        e.key = "k2".into();
        assert_eq!(e.understanding_freshness(), Freshness::Stale);
        e.understanding.as_mut().unwrap().key.clear();
        assert_eq!(e.understanding_freshness(), Freshness::Stale, "no key: never fresh");
    }

    #[test]
    fn reconciling_keeps_the_fields_on_rename_and_marks_them_stale_on_new_content() {
        use crate::{reconcile, FileFacts, Probed};
        let facts = |path: &str, bytes: u64| FileFacts { path: path.into(), kind: "video".into(), bytes, modified_ms: bytes };
        let mut m = Manifest::default();
        let keys = std::cell::RefCell::new(vec![("assets/a.mp4", "k1")]);
        let run = |m: &mut Manifest, files: &[FileFacts]| {
            reconcile(
                m,
                files,
                &mut |f| keys.borrow().iter().find(|(p, _)| *p == f.path).map(|(_, k)| k.to_string()),
                &mut |_| Probed { duration_ms: Some(9000), ..Probed::default() },
                1,
            )
        };
        run(&mut m, &[facts("assets/a.mp4", 10)]);
        m.assets[0].understanding = Some(understanding("k1"));
        m.assets[0].transcript = Some(transcript_from_words("k1", None, &[]));
        // Renamed: same content, same id, fields kept and fresh.
        keys.borrow_mut().push(("assets/b.mp4", "k1"));
        run(&mut m, &[facts("assets/b.mp4", 10)]);
        assert_eq!(m.assets.len(), 1);
        assert_eq!(m.assets[0].path, "assets/b.mp4");
        assert_eq!(m.assets[0].understanding_freshness(), Freshness::Fresh);
        assert_eq!(m.assets[0].transcript_freshness(), Freshness::Fresh);
        // New content at the same path: kept, stale.
        keys.borrow_mut().push(("assets/b.mp4", "k9"));
        keys.borrow_mut().retain(|(p, k)| *p != "assets/b.mp4" || *k == "k9");
        run(&mut m, &[facts("assets/b.mp4", 20)]);
        assert_eq!(m.assets[0].key, "k9");
        assert_eq!(m.assets[0].understanding.as_ref().unwrap().summary, "海边日落");
        assert_eq!(m.assets[0].understanding_freshness(), Freshness::Stale);
        assert_eq!(m.assets[0].transcript_freshness(), Freshness::Stale);
        assert!(m.assets[0].fresh_transcript().is_none());
    }

    #[test]
    fn frame_count_is_six_plus_one_per_further_thirty_seconds_at_most_twelve() {
        for (ms, n) in [
            (0, 6),
            (5_000, 6),
            (30_000, 6),
            (59_999, 6),
            (60_000, 7),
            (89_999, 7),
            (90_000, 8),
            (180_000, 11),
            (210_000, 12),
            (3_600_000, 12),
        ] {
            assert_eq!(frame_count(ms), n, "{ms} ms");
        }
    }

    #[test]
    fn frames_are_the_middles_of_equal_parts() {
        assert_eq!(frame_times(12_000, 6), [1000, 3000, 5000, 7000, 9000, 11000]);
        assert_eq!(frame_times(1000, 1), [500]);
        assert!(frame_times(9_000, 6).iter().all(|&t| t < 9_000));
    }

    #[test]
    fn sizes_fit_the_long_edge_without_enlarging() {
        assert_eq!(fit_long_edge(1280, 720, 768), (768, 432));
        assert_eq!(fit_long_edge(720, 1280, 768), (432, 768));
        assert_eq!(fit_long_edge(640, 360, 768), (640, 360));
        assert_eq!(fit_long_edge(4000, 3000, 1024), (1024, 768));
        let args = frame_args(Path::new("/p/proxy.mp4"), Some(1500), Path::new("/w/f0.jpg"), 768);
        assert_eq!(&args[4..6], ["-ss", "1.500"]);
        assert!(args.iter().any(|a| a.contains("min(768,iw)")));
        assert!(!frame_args(Path::new("a.png"), None, Path::new("o.jpg"), 1024).contains(&"-ss".to_string()));
    }

    fn w(text: &str, s: u64, e: u64) -> TimedWord {
        TimedWord { text: text.into(), start_ms: s, end_ms: e }
    }

    #[test]
    fn segments_break_at_clause_punctuation_and_pauses() {
        let words = [
            w("我", 10, 200),
            w("们", 200, 400),
            w("去,", 400, 600),
            w("然", 650, 800),
            w("后", 800, 900),
            w("走", 2000, 2200),
            w("。", 2200, 2210),
        ];
        let segs = segments_from_words(&words);
        let texts: Vec<&str> = segs.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(texts, ["我们去,", "然后", "走。"]);
        assert_eq!((segs[0].start_ms, segs[0].end_ms), (10, 600));
        assert_eq!((segs[2].start_ms, segs[2].end_ms), (2000, 2210));
        let t = transcript_from_words("k", None, &words);
        assert_eq!(t.text, "我们去,然后走。");
        assert_eq!(t.language.as_deref(), Some("zh"));
        let english = [w(" Hello", 0, 300), w(" there.", 300, 600), w(" Bye", 700, 900)];
        let t = transcript_from_words("k", None, &english);
        assert_eq!(t.text, "Hello there. Bye");
        assert_eq!(t.segments.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(), ["Hello there.", "Bye"]);
        let empty = transcript_from_words("k", Some("zh".into()), &[]);
        assert_eq!((empty.text.as_str(), empty.segments.len()), ("", 0));
    }

    #[test]
    fn a_long_run_without_pauses_is_cut() {
        let words: Vec<TimedWord> = (0..100).map(|i| w("字", i * 100, i * 100 + 100)).collect();
        let segs = segments_from_words(&words);
        assert_eq!(segs.len(), 3);
        assert_eq!(segs[0].text.chars().count(), SEGMENT_MAX_UNITS);
    }

    #[test]
    fn rough_tokens_count_cjk_by_character() {
        assert_eq!(rough_tokens("今天我们"), 4);
        assert_eq!(rough_tokens("hello world"), 3);
        assert_eq!(rough_tokens(""), 0);
    }

    #[test]
    fn the_transcription_timeline_holds_only_the_files_sound() {
        let e = entry("k1");
        let t = transcription_timeline(&e, Some("zh")).unwrap();
        let v = serde_json::to_value(&t).unwrap();
        assert_eq!(v["scenes"][0]["video"]["src"], "assets/a.mp4");
        assert_eq!(v["settings"]["subtitles"]["language"], "zh");
        let mut a = entry("k1");
        a.kind = "audio".into();
        a.path = "assets/talk.m4a".into();
        let v = serde_json::to_value(transcription_timeline(&a, None).unwrap()).unwrap();
        assert_eq!(v["scenes"][0]["audio"]["source"], "assets/talk.m4a");
        assert!(v["settings"]["subtitles"].get("language").is_none());
        let mut silent = entry("k1");
        silent.has_audio = Some(false);
        assert!(transcription_timeline(&silent, None).is_none());
        let mut picture = entry("k1");
        picture.kind = "image".into();
        assert!(transcription_timeline(&picture, None).is_none());
    }
}
