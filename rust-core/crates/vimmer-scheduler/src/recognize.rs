//! Recognized words for `measure` (P1 step 11, `docs/P1-时间解析设计.md` B.1 `words`, B.5): the
//! speech of a timeline recognized once per speech source and cached by content, so `resolve`
//! gets [`Measurements::words`] without running whisper again and without the render's joined
//! batch files.
//!
//! - **Which speech**: the sources `resolve`'s derived-subtitle stage uses
//!   ([`vimmer_dsl::subtitles_auto::speech_sources`]) on the timeline resolved without words
//!   (words never change time), filtered as the render always did: those cues may be made for,
//!   those with a hand-written cue to time, and the narration of paged scenes
//!   ([`vimmer_dsl::subtitles_auto::sources_to_recognize`]).
//! - **From what audio**: a narration or recording file as it is; a voice-over clip from the heard
//!   part of its file (the trimmed copy the render always used); the sound of a video clip from the
//!   media cache's `audio.m4a` (`generated/media/<key>/`, the whole file, made by the import
//!   pipeline or here), whose words `resolve` maps through the clip's trim, speed and loop — not
//!   from the render's fitted sound, which depends on the final scene length.
//! - **Cache**: `generated/whisper/<key>.json`, `key` = the audio's content fingerprint (as the
//!   media cache keys files), model, language, prompt (the source's own script), DTW and GPU use.
//!   An empty result is cached too (speech that has no words stays without words).
//! - **Modes**: `Fast` reads the cache only (no whisper, no ffmpeg); `Strict` recognizes what is
//!   missing, in the render's batches (same-language sources joined with silence, one whisper call
//!   each, `wordsubs::plan_batches`, [`recognize_batches`]), and caches each source's share of a
//!   batch.
//!
//! Every source gets a [`SpeechFacts`] (its content fingerprint) whether recognized or not: the
//! derived cues' marker key is made from it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use vimmer_dsl::resolve::{resolve, ClipFit, SpeechFacts, Word};
use vimmer_dsl::subtitles_auto::{
    heard_clips, may_generate, recorded_scenes, sources_to_recognize, speech_sources, SourceKind, SpeechSource,
    SubtitlePolicy,
};
use vimmer_dsl::units::is_key_char;
use vimmer_dsl::VideoTimeline;
use vimmer_media::{
    align_words, guess_language, write_atomic, AlignedWord, Limits, MediaError, RecognizedToken,
    Transcriber, WhisperCli,
};

use crate::control::{Progress, RenderContext};
use crate::measure::{MeasureEnv, MeasureMode, Measured};
use crate::run::SchedulerError;
use crate::narrate::fnv1a;
use crate::wordsubs::{
    plan_batches, recognition_timeout, recognize_batch, recognized_text, trimmed_copy,
    trimmed_copy_path, Batch, NarrationClip,
};

/// The recognition cache, relative to the public dir.
pub const RECOGNITION_DIR: &str = "generated/whisper";
const CACHE_VERSION: u32 = 1;

/// One cached recognition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct CacheEntry {
    version: u32,
    /// Length of the recognized audio.
    audio_ms: u64,
    /// `(text, start ms, end ms)` relative to the audio.
    tokens: Vec<(String, u64, u64)>,
}

/// What recognition said, for the render's log (in the order the render says it).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct RecognitionReport {
    /// Narration, recordings, voice-over: a missing recognizer, failed or skipped batches.
    pub speech_warnings: Vec<String>,
    /// Text pages that follow their narration by length (no recognizer).
    pub speech_notes: Vec<String>,
    /// The sound of video clips: a missing recognizer, failed or skipped batches.
    pub clip_warnings: Vec<String>,
}

/// One speech source a render recognizes, as the editor's background work sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SpeechStatus {
    /// Its key in `Measurements::words`.
    pub key: String,
    /// The scene it belongs to (a voice-over clip: the first scene it covers).
    pub scene: String,
    /// `narration`, `recording`, `voiceover`, `clip`.
    pub kind: &'static str,
    /// Its words are known (cached).
    pub recognized: bool,
    /// The cache file its recognition goes to (`None`: no recognizer, or its audio is missing).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_file: Option<PathBuf>,
}

/// A source on its way to words.
struct Item {
    source: SpeechSource,
    /// Index in the render's list (first group, then the second).
    group: usize,
    /// The audio whisper hears (`None`: not there, and not made in `Fast`).
    file: Option<PathBuf>,
    language: Option<String>,
    prompt: Option<String>,
    cache: Option<PathBuf>,
    tokens: Option<Vec<RecognizedToken>>,
    audio_ms: Option<u64>,
    /// No recognizer here: its words are spread over the audio by the length of the script.
    estimated: bool,
}

/// The timeline `resolve` should see for the subtitle settings `env.cfg` holds (the render's
/// effective choice: CLI flags over the timeline's `settings.subtitles`): those written into a
/// copy's `settings.subtitles` (B.4 "CLI 覆盖项在 prepare 前写进时间线副本").
pub fn with_subtitle_settings(timeline: &VideoTimeline, env: &MeasureEnv) -> VideoTimeline {
    let ws = &env.cfg.word_subtitles;
    let mut t = timeline.clone();
    let settings = t.settings.get_or_insert_with(Default::default);
    let subs = settings.subtitles.get_or_insert_with(Default::default);
    subs.word_timing = Some(ws.enabled);
    subs.auto = Some(match ws.auto_subtitles {
        vimmer_dsl::subtitles_auto::AutoSubtitles::Off => vimmer_dsl::AutoSubtitlesSetting::Off,
        vimmer_dsl::subtitles_auto::AutoSubtitles::On => vimmer_dsl::AutoSubtitlesSetting::On,
        vimmer_dsl::subtitles_auto::AutoSubtitles::All => vimmer_dsl::AutoSubtitlesSetting::All,
    });
    subs.language = ws.language.clone().filter(|l| !l.trim().is_empty());
    t
}

/// The policy `env.cfg` holds.
fn policy(env: &MeasureEnv) -> SubtitlePolicy {
    let ws = &env.cfg.word_subtitles;
    SubtitlePolicy {
        word_timing: ws.enabled,
        auto: ws.auto_subtitles,
        language: ws.language.clone().filter(|l| !l.trim().is_empty()),
    }
}

/// The scenes whose audio is a recording: the render's list (taken before staging), else read
/// from the paths.
fn recorded(timeline: &VideoTimeline, env: &MeasureEnv) -> Vec<usize> {
    let listed = &env.cfg.word_subtitles.recorded_scenes;
    if listed.is_empty() {
        recorded_scenes(timeline)
    } else {
        listed.clone()
    }
}

fn kind_name(kind: &SourceKind) -> &'static str {
    match kind {
        SourceKind::Narration => "narration",
        SourceKind::Recording => "recording",
        SourceKind::Voiceover(_) => "voiceover",
        SourceKind::ClipSound => "clip",
    }
}

/// Fills `out.measurements.words` / `speech_sources` and `out.recognition`. `recognize`: run
/// whisper for what is not cached (`Strict`), else read the cache only.
pub(crate) async fn measure_words(
    timeline: &VideoTimeline,
    env: &MeasureEnv,
    recognize: MeasureMode,
    out: &mut Measured,
) -> Result<(), SchedulerError> {
    let ws = &env.cfg.word_subtitles;
    if !ws.enabled {
        return Ok(());
    }
    let policy = policy(env);
    // The time `resolve` gives this timeline (words never change it): where each speech plays.
    let tl = with_subtitle_settings(timeline, env);
    let prelim = resolve(&tl, &out.measurements);
    let backgrounds: Vec<Option<ClipFit>> = prelim.scenes.iter().map(|s| s.clip.clone()).collect();
    let layers: Vec<Vec<ClipFit>> = prelim.scenes.iter().map(|s| s.layer_clips.clone()).collect();
    let heard = heard_clips(&prelim.timeline, &backgrounds, &layers);
    let (first, clips) = speech_sources(&prelim.timeline, &recorded(timeline, env), &out.measurements, &heard);

    // A voice-over clip whose file could not be measured is not subtitled (the render said why).
    for clip in &timeline.voiceover {
        if !out.measurements.audio_ms.contains_key(&clip.source) {
            if let Some(p) = out.problems.iter().find(|p| p.path == clip.source) {
                out.recognition.speech_warnings.push(format!(
                    "word-by-word subtitles skipped for the voice-over: {}",
                    p.reason
                ));
            }
        }
    }

    // Every source's content, for the derived cues' keys.
    let mut assets = crate::measure::Assets::new(env);
    for s in first.iter().chain(&clips) {
        if out.measurements.speech_sources.contains_key(&s.key) {
            continue;
        }
        if let Some(content) = assets.content(&s.audio).await {
            out.measurements.speech_sources.insert(
                s.key.clone(),
                SpeechFacts {
                    content,
                    heard_nothing: false,
                },
            );
        }
    }

    let (to1, n1) = sources_to_recognize(&prelim.timeline, &policy, first, true);
    let (to2, n2) = sources_to_recognize(&prelim.timeline, &policy, clips, false);
    let groups = [(to1, n1), (to2, n2)];
    if groups.iter().all(|(g, _)| g.is_empty()) {
        return Ok(());
    }
    let engine = ws.engine(&env.cfg).map_err(|e| e.to_string());

    let mut items: Vec<Item> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for (g, (sources, _)) in groups.iter().enumerate() {
        for s in sources {
            if !seen.insert(s.key.clone()) {
                continue;
            }
            let language = match ws.language.as_deref() {
                Some("auto") => None,
                Some(code) if !code.trim().is_empty() => Some(code.to_string()),
                _ => guess_language(&s.text).map(String::from),
            };
            let prompt = (!s.text.trim().is_empty()).then(|| s.text.clone());
            items.push(Item {
                source: s.clone(),
                group: g,
                file: None,
                language,
                prompt,
                cache: None,
                tokens: None,
                audio_ms: None,
                estimated: false,
            });
        }
    }

    // The audio of each, and its cache entry.
    let cache_dir = env.cfg.public_dir.join(RECOGNITION_DIR);
    for item in &mut items {
        let content = out
            .measurements
            .speech_sources
            .get(&item.source.key)
            .map(|f| f.content.clone());
        let Some(content) = content else { continue };
        item.file = audio_file(timeline, &item.source, env, &mut assets, &content, recognize).await?;
        if let Ok(engine) = &engine {
            let key = cache_key(engine, &content, &item.source, item.language.as_deref(), item.prompt.as_deref());
            let path = cache_dir.join(format!("{key}.json"));
            if let Some(entry) = read_entry(&path) {
                out.stats.recognition_hits += 1;
                item.audio_ms = Some(entry.audio_ms);
                item.tokens = Some(
                    entry
                        .tokens
                        .into_iter()
                        .map(|(t, s, e)| RecognizedToken::new(t, s, e))
                        .collect(),
                );
            }
            item.cache = Some(path);
        }
    }

    // Without a recognizer, narration that should get cues and has none still gets them: what it
    // says is known. Nothing of it is cached, and cues already there are left alone.
    if engine.is_err() {
        for item in &mut items {
            let s = &item.source;
            let covered = prelim
                .timeline
                .subtitles
                .iter()
                .any(|c| c.start_ms < s.scene_end_ms && c.end_ms > s.start_ms);
            if s.kind != SourceKind::Narration
                || s.unscripted()
                || item.file.is_none()
                || covered
                || !may_generate(&prelim.timeline, &policy, s)
            {
                continue;
            }
            if let Some(ms) = assets.length_ms(&s.audio).await {
                item.audio_ms = Some(ms);
                item.tokens = Some(Vec::new());
                item.estimated = true;
            }
        }
    }

    if recognize == MeasureMode::Strict {
        for (g, (sources, for_subtitles)) in groups.iter().enumerate() {
            if sources.is_empty() {
                continue;
            }
            match &engine {
                Err(e) => {
                    let report = &mut out.recognition;
                    if g == 0 {
                        let estimated = items.iter().filter(|it| it.estimated).count();
                        if estimated > 0 {
                            report.speech_notes.push(format!(
                                "subtitles of {estimated} narration(s) are timed by text length, not word by word: {e}"
                            ));
                        }
                        if *for_subtitles > estimated {
                            report.speech_warnings.push(format!(
                                "word-by-word subtitles skipped, subtitles stay as they are: {e}"
                            ));
                        }
                        if sources.len() > *for_subtitles {
                            report.speech_notes.push(format!(
                                "text pages follow the narration by length, not word by word: {e}"
                            ));
                        }
                    } else {
                        report
                            .clip_warnings
                            .push(format!("no subtitles for the speech in video clips: {e}"));
                    }
                }
                Ok(engine) => {
                    let missing: Vec<usize> = items
                        .iter()
                        .enumerate()
                        .filter(|(_, it)| it.group == g && it.tokens.is_none() && it.file.is_some())
                        .map(|(i, _)| i)
                        .collect();
                    recognize_missing(timeline, env, engine, &mut items, &missing, g, out).await?;
                }
            }
        }
    } else if engine.is_err() && items.iter().any(|it| it.tokens.is_none()) {
        out.notes.push(format!(
            "speech is not recognized here, so subtitles wait: {}",
            engine.as_ref().err().map(String::as_str).unwrap_or_default()
        ));
    }

    // Words, aligned to the script (or to what was heard).
    for item in &items {
        let (Some(tokens), Some(ms)) = (&item.tokens, item.audio_ms) else {
            continue;
        };
        let unscripted = item.source.unscripted();
        let text = if unscripted {
            recognized_text(tokens)
        } else {
            item.source.text.clone()
        };
        let aligned = align_words(&text, tokens, ms);
        let joined = if unscripted {
            joined_flags(&aligned, tokens)
        } else {
            vec![false; aligned.len()]
        };
        let words: Vec<Word> = aligned
            .into_iter()
            .zip(joined)
            .map(|(w, joined)| Word {
                text: w.text,
                start_ms: w.start_ms,
                end_ms: w.end_ms,
                joined,
            })
            .collect();
        if let Some(f) = out.measurements.speech_sources.get_mut(&item.source.key) {
            f.heard_nothing = tokens.is_empty() && !item.estimated;
        }
        out.measurements.words.insert(item.source.key.clone(), words);
    }
    out.speech = items
        .iter()
        .map(|it| SpeechStatus {
            key: it.source.key.clone(),
            scene: prelim.timeline.scenes[it.source.scene_index].id.clone(),
            kind: kind_name(&it.source.kind),
            recognized: it.tokens.is_some(),
            cache_file: it.cache.clone().filter(|_| it.file.is_some() || it.tokens.is_some()),
        })
        .collect();
    Ok(())
}

/// The audio whisper hears for `source`; in `Strict` made when missing (a voice-over clip's
/// trimmed copy, a clip's `audio.m4a`). `None` when it is not there (`Fast`) or cannot be found.
async fn audio_file(
    timeline: &VideoTimeline,
    source: &SpeechSource,
    env: &MeasureEnv,
    assets: &mut crate::measure::Assets<'_>,
    content: &str,
    mode: MeasureMode,
) -> Result<Option<PathBuf>, SchedulerError> {
    let file = assets.locate(&source.audio);
    if !file.is_file() {
        return Ok(None);
    }
    let cfg = &env.cfg;
    match (&source.kind, source.cut) {
        (SourceKind::Voiceover(id), Some((skip, played))) => {
            let trim_end = timeline
                .voiceover
                .iter()
                .any(|c| &c.id == id && c.trim_end_ms > 0);
            if skip == 0 && !trim_end {
                return Ok(Some(file));
            }
            let copy = trimmed_copy_path(cfg, &file, skip, played);
            if copy.is_file() {
                return Ok(Some(copy));
            }
            if mode == MeasureMode::Strict {
                return Ok(Some(trimmed_copy(cfg, &file, skip, played, &env.ctx).await?));
            }
            Ok(None)
        }
        (SourceKind::ClipSound, _) => {
            let dir = vimmer_media::cache_dir(&cfg.public_dir.join(vimmer_media::MEDIA_CACHE_DIR), content);
            let audio = dir.join(vimmer_media::AUDIO_FILE);
            if audio.is_file() {
                return Ok(Some(audio));
            }
            if mode != MeasureMode::Strict {
                return Ok(None);
            }
            let cancel = env.ctx.cancel.clone();
            let limits = Limits {
                timeout: None,
                cancelled: Arc::new(move || cancel.is_cancelled()),
            };
            let ffmpeg = cfg.ffmpeg.clone();
            let made = tokio::task::spawn_blocking(move || {
                vimmer_media::ensure_audio(&ffmpeg, &file, &dir, &limits)
            })
            .await
            .map_err(|e| SchedulerError::Join(e.to_string()))?;
            match made {
                Ok(path) => Ok(Some(path)),
                Err(MediaError::Cancelled) => Err(SchedulerError::Cancelled),
                Err(_) => Ok(None),
            }
        }
        _ => Ok(Some(file)),
    }
}

/// The cache key of one recognition.
fn cache_key(
    engine: &WhisperCli,
    content: &str,
    source: &SpeechSource,
    language: Option<&str>,
    prompt: Option<&str>,
) -> String {
    let model = engine
        .model
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let cut = source
        .cut
        .map(|(s, p)| format!("{s}+{p}"))
        .unwrap_or_default();
    format!(
        "{:016x}",
        fnv1a(&format!(
            "v{CACHE_VERSION}\n{content}\n{cut}\n{model}\n{language:?}\n{prompt:?}\n{:?}\ngpu={}",
            engine.dtw, engine.gpu
        ))
    )
}

fn read_entry(path: &Path) -> Option<CacheEntry> {
    let text = std::fs::read_to_string(path).ok()?;
    let entry: CacheEntry = serde_json::from_str(&text).ok()?;
    (entry.version == CACHE_VERSION).then_some(entry)
}

fn write_entry(path: &Path, audio_ms: u64, tokens: &[RecognizedToken]) {
    let entry = CacheEntry {
        version: CACHE_VERSION,
        audio_ms,
        tokens: tokens
            .iter()
            .map(|t| (t.text.clone(), t.start_ms, t.end_ms))
            .collect(),
    };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string(&entry) {
        // Failing to cache only means recognizing again next time.
        let _ = write_atomic(path, text.as_bytes());
    }
}

/// Recognizes the `missing` items of group `g` in the render's batches and caches each one.
async fn recognize_missing(
    timeline: &VideoTimeline,
    env: &MeasureEnv,
    engine: &WhisperCli,
    items: &mut [Item],
    missing: &[usize],
    g: usize,
    out: &mut Measured,
) -> Result<(), SchedulerError> {
    if missing.is_empty() {
        return Ok(());
    }
    let ctx = &env.ctx;
    // Lengths of the audio heard.
    for &i in missing {
        if items[i].audio_ms.is_none() {
            let (probe, path) = (env.probe.clone(), items[i].file.clone().expect("filtered"));
            out.stats.probes += 1;
            let ms = tokio::task::spawn_blocking(move || probe.duration_ms(&path))
                .await
                .map_err(|e| SchedulerError::Join(e.to_string()))??;
            items[i].audio_ms = Some(ms);
        }
    }
    let clips: Vec<NarrationClip> = missing
        .iter()
        .map(|&i| {
            let s = &items[i].source;
            NarrationClip {
                scene_index: s.scene_index,
                text: s.text.clone(),
                wav: items[i].file.clone().expect("filtered"),
                start_ms: s.start_ms,
                scene_end_ms: s.scene_end_ms,
                on_screen: s.on_screen,
                kind: s.kind.clone(),
            }
        })
        .collect();
    let languages: Vec<Option<String>> = missing.iter().map(|&i| items[i].language.clone()).collect();
    let durations: Vec<u64> = missing.iter().map(|&i| items[i].audio_ms.unwrap_or(0)).collect();
    let batches = plan_batches(&languages, &durations);
    let engine: Arc<dyn Transcriber> = Arc::new(engine.clone());
    let list = recognize_batches(timeline, engine, &clips, &batches, ctx, |clip, tokens| {
        let item = &mut items[missing[clip]];
        out.stats.recognized += 1;
        if let Some(path) = &item.cache {
            write_entry(path, item.audio_ms.unwrap_or(0), &tokens);
        }
        item.tokens = Some(tokens);
    })
    .await?;
    if g == 0 {
        out.recognition.speech_warnings.extend(list);
    } else {
        out.recognition.clip_warnings.extend(list);
    }
    Ok(())
}

/// Recognizes `batches` of `clips` in order with `engine` (one call per batch, each within its
/// time budget and the render's cancel), handing each clip's tokens to `recognized` as soon as its
/// batch is done. A batch that fails gives one warning per clip and the others go on; after a
/// timeout the remaining batches are skipped (one warning per clip). Only a cancel is an error.
pub(crate) async fn recognize_batches(
    timeline: &VideoTimeline,
    engine: Arc<dyn Transcriber>,
    clips: &[NarrationClip],
    batches: &[Batch],
    ctx: &RenderContext,
    mut recognized: impl FnMut(usize, Vec<RecognizedToken>),
) -> Result<Vec<String>, SchedulerError> {
    let cancel = ctx.cancel.clone();
    let base_limits = Limits {
        timeout: None,
        cancelled: Arc::new(move || cancel.is_cancelled()),
    };
    let mut list: Vec<String> = Vec::new();
    let mut timed_out = false;
    for (n, batch) in batches.iter().enumerate() {
        if timed_out {
            for &(clip, _, _) in &batch.members {
                list.push(format!(
                    "{}: word-by-word subtitles skipped after an earlier recognition timed out",
                    clips[clip].who(timeline)
                ));
            }
            continue;
        }
        ctx.emit(Progress::Stage {
            name: format!("Timing subtitles ({}/{})", n + 1, batches.len()),
        });
        let audio_ms = batch
            .members
            .last()
            .map_or(0, |&(_, offset, ms)| offset + ms);
        let limits = base_limits.with_timeout(recognition_timeout(audio_ms));
        let engine = engine.clone();
        let (batch_owned, clips_owned) = (batch.clone(), clips.to_vec());
        let result = tokio::task::spawn_blocking(move || {
            recognize_batch(engine.as_ref(), &batch_owned, &clips_owned, &limits)
        })
        .await
        .map_err(|e| SchedulerError::Join(e.to_string()))?;
        ctx.check()?;
        match result {
            Ok(per_clip) => {
                for (&(clip, _, _), tokens) in batch.members.iter().zip(per_clip) {
                    recognized(clip, tokens);
                }
            }
            Err(MediaError::Cancelled) => return Err(SchedulerError::Cancelled),
            Err(e) => {
                timed_out |= matches!(e, MediaError::TimedOut { .. });
                for &(clip, _, _) in &batch.members {
                    list.push(format!(
                        "{}: word-by-word subtitles skipped: {e}",
                        clips[clip].who(timeline)
                    ));
                }
            }
        }
    }
    Ok(list)
}

/// For units of recognized text (aligned to that text), whether each continues the recognized
/// token of the unit before it: its first letter or digit is not the first of a token.
pub(crate) fn joined_flags(units: &[AlignedWord], tokens: &[RecognizedToken]) -> Vec<bool> {
    let mut starts: Vec<bool> = Vec::new();
    for t in tokens {
        let mut first = true;
        for c in t.text.chars() {
            if is_key_char(c) {
                starts.push(first);
                first = false;
            }
        }
    }
    let mut k = 0;
    units
        .iter()
        .enumerate()
        .map(|(i, u)| {
            let at = k;
            k += u.text.chars().filter(|&c| is_key_char(c)).count();
            i > 0 && !starts.get(at).copied().unwrap_or(true)
        })
        .collect()
}

/// What [`measure_words`] knows about the sources it would recognize, without recognizing.
pub fn speech_status(measured: &Measured) -> &[SpeechStatus] {
    &measured.speech
}

/// Recognition cache entries by key (for tests and tools).
pub fn cached_keys(public_dir: &Path) -> BTreeMap<String, u64> {
    let mut out = BTreeMap::new();
    if let Ok(entries) = std::fs::read_dir(public_dir.join(RECOGNITION_DIR)) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some(key) = name.strip_suffix(".json") {
                out.insert(key.to_string(), e.metadata().map(|m| m.len()).unwrap_or(0));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    use vimmer_media::TranscribeRequest;

    use super::*;
    use crate::measure::measure;
    use crate::test_fakes::{FakeSpeech, Sandbox};
    use crate::wordsubs::{ClipKind, BATCH_GAP_MS};

    /// Narrated scenes `(id, text)`, 2 s each, and a hand-written cue over the first.
    fn timeline(scenes: &[(&str, &str)]) -> VideoTimeline {
        let scenes: Vec<_> = scenes
            .iter()
            .map(|(id, text)| {
                serde_json::json!({"id": id, "duration_ms": 2000, "text": text, "narration": {}})
            })
            .collect();
        serde_json::from_value(serde_json::json!({
            "fps": 30, "resolution": {"width": 1920, "height": 1080}, "scenes": scenes,
            "subtitles": [{"start_ms": 0, "end_ms": 1000, "text": "Hello."}]
        }))
        .unwrap()
    }

    /// One clip per scene, 1000 ms each, in `dir`.
    fn clips(t: &VideoTimeline, dir: &Path) -> Vec<NarrationClip> {
        t.scenes
            .iter()
            .enumerate()
            .map(|(i, s)| NarrationClip {
                scene_index: i,
                text: s.text.clone().unwrap(),
                wav: dir.join(format!("{}.wav", s.id)),
                start_ms: 2000 * i as u64,
                scene_end_ms: 2000 * (i as u64 + 1),
                on_screen: true,
                kind: ClipKind::Narration,
            })
            .collect()
    }

    fn batches(clips: &[NarrationClip]) -> Vec<Batch> {
        let languages: Vec<_> = clips
            .iter()
            .map(|c| guess_language(&c.text).map(String::from))
            .collect();
        plan_batches(&languages, &vec![1000; clips.len()])
    }

    /// Answers a joined batch: clip 1 (1000 ms) at 0, gap 1000 ms, clip 2 at 2000.
    struct JoiningTranscriber {
        joined: Mutex<Vec<(Vec<PathBuf>, u64)>>,
        calls: Mutex<Vec<PathBuf>>,
    }
    impl Transcriber for JoiningTranscriber {
        fn transcribe(
            &self,
            wav: &Path,
            _request: &TranscribeRequest,
            _limits: &Limits,
        ) -> Result<Vec<RecognizedToken>, MediaError> {
            self.calls.lock().unwrap().push(wav.to_path_buf());
            Ok(vec![
                RecognizedToken::new("你好", 0, 1000),
                RecognizedToken::new("再见", 2000, 2800),
            ])
        }
        fn join_clips(
            &self,
            inputs: &[PathBuf],
            gap_ms: u64,
            out: &Path,
            _limits: &Limits,
        ) -> Result<(), MediaError> {
            self.joined.lock().unwrap().push((inputs.to_vec(), gap_ms));
            std::fs::write(out, b"joined").map_err(MediaError::from)
        }
    }

    /// Fails every call with the given error and counts the calls.
    struct FailingTranscriber(fn() -> MediaError, Mutex<usize>);
    impl Transcriber for FailingTranscriber {
        fn transcribe(
            &self,
            _wav: &Path,
            _request: &TranscribeRequest,
            limits: &Limits,
        ) -> Result<Vec<RecognizedToken>, MediaError> {
            *self.1.lock().unwrap() += 1;
            assert!(limits.timeout.is_some(), "every call has a time budget");
            Err((self.0)())
        }
    }

    async fn run(
        t: &VideoTimeline,
        clips: &[NarrationClip],
        engine: Arc<dyn Transcriber>,
    ) -> (Result<Vec<String>, SchedulerError>, BTreeMap<usize, Vec<RecognizedToken>>) {
        let mut got = BTreeMap::new();
        let ctx = RenderContext::silent();
        let r = recognize_batches(t, engine, clips, &batches(clips), &ctx, |c, tokens| {
            got.insert(c, tokens);
        })
        .await;
        (r, got)
    }

    #[tokio::test]
    async fn same_language_clips_are_recognized_in_one_call() {
        let dir = std::env::temp_dir().join(format!("vimmer-recognize-batch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let t = timeline(&[("a", "你好"), ("b", "再见")]);
        let clips = clips(&t, &dir);
        let engine = Arc::new(JoiningTranscriber {
            joined: Mutex::new(vec![]),
            calls: Mutex::new(vec![]),
        });
        let (r, got) = run(&t, &clips, engine.clone()).await;
        assert_eq!(r.unwrap(), Vec::<String>::new());
        assert_eq!(engine.calls.lock().unwrap().len(), 1, "one whisper call for both clips");
        assert_eq!(engine.joined.lock().unwrap()[0].1, BATCH_GAP_MS);
        let joined_wav = engine.calls.lock().unwrap()[0].clone();
        assert!(!joined_wav.exists(), "the joined batch file is removed after recognition");
        // Each clip's tokens, relative to the clip.
        assert_eq!(
            got,
            BTreeMap::from([
                (0, vec![RecognizedToken::new("你好", 0, 1000)]),
                (1, vec![RecognizedToken::new("再见", 0, 800)]),
            ])
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_timeout_skips_the_remaining_batches_with_a_warning_each() {
        let t = timeline(&[("en", "Hello."), ("zh", "你好。"), ("ja", "こんにちは。")]);
        let clips = clips(&t, Path::new("/nowhere"));
        let engine = Arc::new(FailingTranscriber(|| MediaError::TimedOut { secs: 1 }, Mutex::new(0)));
        let (r, got) = run(&t, &clips, engine.clone()).await;
        let warnings = r.unwrap();
        assert!(got.is_empty());
        assert_eq!(*engine.1.lock().unwrap(), 1, "no second call after a timeout");
        assert_eq!(warnings.len(), 3, "{warnings:?}");
        assert!(warnings[0].contains("timed out"), "{warnings:?}");
        assert!(warnings[1].contains("after an earlier recognition timed out"), "{warnings:?}");
    }

    #[tokio::test]
    async fn a_cancel_during_recognition_cancels_the_render() {
        let t = timeline(&[("en", "Hello."), ("zh", "你好。"), ("ja", "こんにちは。")]);
        let clips = clips(&t, Path::new("/nowhere"));
        let engine = Arc::new(FailingTranscriber(|| MediaError::Cancelled, Mutex::new(0)));
        let (r, _) = run(&t, &clips, engine.clone()).await;
        assert!(matches!(r, Err(SchedulerError::Cancelled)), "{r:?}");
        assert_eq!(*engine.1.lock().unwrap(), 1);
    }

    /// Without a recognizer, `Strict` warns once (the cues stay as they are) and finds no words;
    /// switched off, it does not even look.
    #[tokio::test]
    async fn missing_engine_warns_and_changes_nothing() {
        let sb = Sandbox::new("recognize-missing");
        let t = timeline(&[("en", "Hello.")]);
        let mut cfg = sb.cfg.clone();
        cfg.word_subtitles.whisper_cli = Some(sb.root.join("no-whisper-cli"));
        let env = MeasureEnv::new(cfg.clone(), sb.probe.clone(), Arc::new(FakeSpeech(BTreeMap::new())));
        let m = measure(&t, &env, MeasureMode::Strict).await.unwrap();
        assert!(m.measurements.words.is_empty());
        let w = &m.recognition.speech_warnings;
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(
            w[0].starts_with("word-by-word subtitles skipped, subtitles stay as they are: "),
            "{w:?}"
        );

        cfg.word_subtitles.enabled = false;
        let env = MeasureEnv::new(cfg, sb.probe.clone(), Arc::new(FakeSpeech(BTreeMap::new())));
        let m = measure(&t, &env, MeasureMode::Strict).await.unwrap();
        assert!(m.recognition.speech_warnings.is_empty(), "disabled: not even a warning");
    }

    /// Without a recognizer, narration that should get subtitles gets them, timed by the length
    /// of its text; a scene with a hand-written cue is left alone, and nothing is cached.
    #[tokio::test]
    async fn without_an_engine_narration_still_gets_subtitles() {
        let sb = Sandbox::new("recognize-estimate");
        let mut t = timeline(&[("a", "Hello."), ("b", "One two three.")]);
        let mut cfg = sb.cfg.clone();
        cfg.word_subtitles.auto_subtitles = vimmer_dsl::subtitles_auto::AutoSubtitles::All;
        cfg.word_subtitles.whisper_cli = Some(sb.root.join("no-whisper-cli"));
        let env = MeasureEnv::new(cfg.clone(), sb.probe.clone(), Arc::new(FakeSpeech(BTreeMap::new())));
        t = with_subtitle_settings(&t, &env);
        for mode in [MeasureMode::Strict, MeasureMode::Fast] {
            let m = measure(&t, &env, mode).await.unwrap();
            assert_eq!(m.measurements.words.len(), 1, "{mode:?}");
            let done = resolve(&t, &m.measurements);
            let cues: Vec<_> = done.timeline.subtitles.iter().map(|c| (c.text.as_str(), c.auto.is_some())).collect();
            assert_eq!(cues, [("Hello.", false), ("One two three.", true)], "{mode:?}");
            assert!(done.timeline.subtitles[1].start_ms >= 2000);
            assert!(m.measurements.speech_sources.values().all(|f| !f.heard_nothing));
        }
        assert!(!cfg.public_dir.join(RECOGNITION_DIR).exists());
    }
}
