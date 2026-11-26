//! Word-by-word subtitles on the render's OLD path (`VIMMER_RESOLVE=off`, kept until P1 step
//! 12): recognize each speech clip again with a local speech recognizer, align the result to the
//! scene text, and attach per-word timing to the subtitle cues that cover the clip (or create
//! cues when there are none).
//!
//! Since step 11 the rules themselves (which speech gets cues, on-screen detection, line
//! building, holds and joins, matching cues to speech) are pure code in
//! [`vimmer_dsl::subtitles_auto`], run by `resolve` on the default path; this module only drives
//! them for the old path, and keeps the recognition helpers (`plan_batches`, `split_tokens`,
//! `recognize_batch`, `recognition_timeout`) that `crate::measure` uses on the default path.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use vimmer_dsl::subtitles_auto::{self as auto, SpeechSource};
use vimmer_dsl::{VideoTimeline, Word};
use vimmer_media::{
    align_words, guess_language, AlignedWord, AudioProbe, Limits, MediaError, RecognizedToken,
    TranscribeRequest, Transcriber, WhisperCli,
};

use crate::control::{Progress, RenderContext};
use crate::run::{SchedulerConfig, SchedulerError};

pub use vimmer_dsl::subtitles_auto::{
    is_recording_path, join_scripts, recorded_scenes, script_of, words_match_text, AutoSubtitles,
    SourceKind as ClipKind,
};
#[cfg(test)]
pub(crate) use vimmer_dsl::subtitles_auto::drop_stale_words;

/// Settings for word-by-word subtitles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordSubtitleConfig {
    /// On by default. It only touches scenes whose narration is synthesized, and it falls back to
    /// plain subtitles with a warning when the recognizer is not installed.
    pub enabled: bool,
    /// `whisper-cli` binary. `None`: `$VIMMER_WHISPER_CLI`, then `whisper-cli` on PATH.
    pub whisper_cli: Option<PathBuf>,
    /// Model file. `None`: `$VIMMER_WHISPER_MODEL`, then the default model under the home dir.
    pub model: Option<PathBuf>,
    /// Recognition language: a whisper code (`zh`, `en`, `ja`, ...) or `auto` to let whisper
    /// detect it. `None` guesses it from each scene's text.
    pub language: Option<String>,
    /// Whether to create subtitle cues from the narration text where no cue covers a narrated
    /// scene. Off by default, so a timeline renders the same subtitles it always did: word
    /// timing is only added to cues the timeline already has.
    pub auto_subtitles: AutoSubtitles,
    /// Scenes whose own audio is a recording (see [`recorded_scenes`]). The render sets it from
    /// the timeline before assets are staged; empty: no scene audio is timed, as before.
    pub recorded_scenes: Vec<usize>,
}

impl Default for WordSubtitleConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            whisper_cli: None,
            model: None,
            language: None,
            auto_subtitles: AutoSubtitles::Off,
            recorded_scenes: Vec::new(),
        }
    }
}

impl WordSubtitleConfig {
    /// The recognizer these settings name (`cfg.child_path` is the PATH to search), with the
    /// render's ffmpeg.
    pub(crate) fn engine(&self, cfg: &SchedulerConfig) -> Result<WhisperCli, MediaError> {
        WhisperCli::locate(
            self.whisper_cli.as_deref(),
            self.model.as_deref(),
            cfg.child_path.as_deref(),
        )
        .map(|mut engine| {
            engine.ffmpeg = cfg.ffmpeg.clone();
            engine
        })
    }
}

/// A speech clip on the global timeline, with the file it is recognized from (the old path's
/// view of a [`SpeechSource`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NarrationClip {
    pub scene_index: usize,
    /// The script the clip speaks. Empty for a recording without a script: the recognized text
    /// is used (filled in after recognition).
    pub text: String,
    pub wav: PathBuf,
    /// Where the clip starts, in ms from the video start.
    pub start_ms: u64,
    /// The latest a cue for this clip may end: the end of its scene (a voice-over clip: its own
    /// end, or the end of the video).
    pub scene_end_ms: u64,
    /// The whole narration is shown as text while it plays.
    pub on_screen: bool,
    pub kind: ClipKind,
}

impl NarrationClip {
    /// How messages name the clip: its scene, or the voice-over clip.
    pub(crate) fn who(&self, timeline: &VideoTimeline) -> String {
        self.source().who(timeline)
    }

    /// The dsl's view of it, for the pure rules.
    pub(crate) fn source(&self) -> SpeechSource {
        SpeechSource {
            text: self.text.clone(),
            on_screen: self.on_screen,
            kind: self.kind.clone(),
            audio: self.wav.display().to_string(),
            ..SpeechSource::at(self.scene_index, self.start_ms, self.scene_end_ms)
        }
    }

    fn of(source: SpeechSource, wav: PathBuf) -> Self {
        Self {
            scene_index: source.scene_index,
            text: source.text,
            wav,
            start_ms: source.start_ms,
            scene_end_ms: source.scene_end_ms,
            on_screen: source.on_screen,
            kind: source.kind,
        }
    }
}

/// Recordings that are scene audio ([`WordSubtitleConfig::recorded_scenes`]).
pub(crate) fn recording_clips(
    timeline: &VideoTimeline,
    cfg: &SchedulerConfig,
) -> Vec<NarrationClip> {
    auto::recording_sources(timeline, &cfg.word_subtitles.recorded_scenes)
        .into_iter()
        .map(|s| {
            let wav = cfg.public_dir.join(&s.audio);
            NarrationClip::of(s, wav)
        })
        .collect()
}

/// The voice-over track's clips. Each speaks the scripts of the scenes it plays over, joined in
/// order; a trimmed clip is recognized from a trimmed copy (`generated/voiceover/`), so word
/// times are relative to what is heard. Cues stay inside the clip and the video.
pub(crate) async fn voiceover_clips(
    timeline: &VideoTimeline,
    cfg: &SchedulerConfig,
    probe: Arc<dyn AudioProbe>,
    ctx: &RenderContext,
) -> Result<Vec<NarrationClip>, SchedulerError> {
    let mut out = Vec::new();
    if timeline.voiceover.is_empty() {
        return Ok(out);
    }
    let mut lengths = std::collections::HashMap::new();
    for clip in &timeline.voiceover {
        let src = cfg.public_dir.join(&clip.source);
        let p = probe.clone();
        let file_ms = tokio::task::spawn_blocking(move || p.duration_ms(&src))
            .await
            .map_err(|e| SchedulerError::Join(e.to_string()))??;
        lengths.insert(clip.source.clone(), file_ms);
    }
    for source in auto::voiceover_sources(timeline, &|src| lengths.get(src).copied()) {
        let src = cfg.public_dir.join(&source.audio);
        let wav = match source.cut {
            Some((skip, played)) if skip > 0 || source_trimmed_end(timeline, &source) => {
                trimmed_copy(cfg, &src, skip, played, ctx).await?
            }
            _ => src,
        };
        out.push(NarrationClip::of(source, wav));
    }
    Ok(out)
}

/// Whether the voice-over clip of `source` has its end trimmed.
fn source_trimmed_end(timeline: &VideoTimeline, source: &SpeechSource) -> bool {
    matches!(&source.kind, ClipKind::Voiceover(id)
        if timeline.voiceover.iter().any(|c| &c.id == id && c.trim_end_ms > 0))
}

/// A copy of `src` from `skip_ms`, `len_ms` long, as 48 kHz mono WAV under
/// `generated/voiceover/` (named by the source, its size and the cut, so it is made once).
/// Where [`trimmed_copy`] puts the copy (it may not be there yet).
pub(crate) fn trimmed_copy_path(
    cfg: &SchedulerConfig,
    src: &std::path::Path,
    skip_ms: u64,
    len_ms: u64,
) -> PathBuf {
    let size = std::fs::metadata(src).map(|m| m.len()).unwrap_or(0);
    let key = fnv1a(&format!("{}\n{size}\n{skip_ms}\n{len_ms}", src.display()));
    cfg.public_dir
        .join("generated")
        .join("voiceover")
        .join(format!("trim-{key:016x}.wav"))
}

pub(crate) async fn trimmed_copy(
    cfg: &SchedulerConfig,
    src: &std::path::Path,
    skip_ms: u64,
    len_ms: u64,
    ctx: &RenderContext,
) -> Result<PathBuf, SchedulerError> {
    let out = trimmed_copy_path(cfg, src, skip_ms, len_ms);
    let dir = cfg.public_dir.join("generated").join("voiceover");
    tokio::fs::create_dir_all(&dir).await?;
    if out.is_file() {
        return Ok(out);
    }
    let key = out
        .file_stem()
        .map(|s| s.to_string_lossy().trim_start_matches("trim-").to_string())
        .unwrap_or_default();
    let part = dir.join(format!("trim-{key}.part{}.wav", std::process::id()));
    let mut cmd = tokio::process::Command::new(&cfg.ffmpeg);
    cmd.args(["-y", "-hide_banner", "-loglevel", "error"])
        .args(["-ss", &format!("{:.3}", skip_ms as f64 / 1000.0)])
        .args(["-t", &format!("{:.3}", len_ms as f64 / 1000.0)])
        .arg("-i")
        .arg(src)
        .args(["-ac", "1", "-ar", "48000", "-c:a", "pcm_s16le"])
        .arg(&part);
    let output = crate::run::run_process(cmd, cfg, ctx).await?;
    if !output.status.success() {
        let _ = tokio::fs::remove_file(&part).await;
        return Err(SchedulerError::Mix(format!(
            "could not trim the voice-over for subtitles: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    tokio::fs::rename(&part, &out).await?;
    Ok(out)
}

/// Synthesized narration clips: scenes with `narration` whose audio is the generated file.
pub(crate) fn narration_clips(
    timeline: &VideoTimeline,
    cfg: &SchedulerConfig,
) -> Vec<NarrationClip> {
    auto::narration_sources(timeline)
        .into_iter()
        .map(|s| {
            let wav = cfg.public_dir.join(&s.audio);
            NarrationClip::of(s, wav)
        })
        .collect()
}

/// Runs recognition and alignment for every synthesized narration clip. Returns the number of
/// clips that got word timing. A missing engine or a failing clip only adds a warning: the
/// affected cues keep their plain behaviour.
pub async fn add_word_subtitles(
    timeline: &mut VideoTimeline,
    cfg: &SchedulerConfig,
    probe: Arc<dyn AudioProbe>,
    ctx: &RenderContext,
    warnings: &mut Vec<String>,
    notes: &mut Vec<String>,
) -> Result<usize, SchedulerError> {
    let mut page_words = PageWords::new();
    add_word_subtitles_with(timeline, cfg, probe, ctx, warnings, notes, &mut page_words).await
}

/// Aligned words of the narration of paged scenes (see `crate::pages`), by scene index:
/// (word text, start and end in ms from the video start).
pub type PageWords = std::collections::HashMap<usize, Vec<(String, u64, u64)>>;

/// Whether a narration clip is worth recognizing for text paging: its scene shows its text in
/// pages and the narration speaks that same text.
pub(crate) fn pages_follow_clip(timeline: &VideoTimeline, clip: &NarrationClip) -> bool {
    auto::pages_follow(timeline, &clip.source())
}

/// [`add_word_subtitles`] that also recognizes the narration of paged scenes (even without
/// subtitles to time) and hands their aligned words to `page_words`. A timeline without paged
/// scenes recognizes and times exactly what [`add_word_subtitles`] does.
pub async fn add_word_subtitles_with(
    timeline: &mut VideoTimeline,
    cfg: &SchedulerConfig,
    probe: Arc<dyn AudioProbe>,
    ctx: &RenderContext,
    warnings: &mut Vec<String>,
    notes: &mut Vec<String>,
    page_words: &mut PageWords,
) -> Result<usize, SchedulerError> {
    if !cfg.word_subtitles.enabled {
        return Ok(0);
    }
    auto::drop_stale_words(&mut timeline.subtitles, warnings);
    let mut all = narration_clips(timeline, cfg);
    // Recorded speech: scene recordings, then the voice-over track. A timeline without either
    // times exactly what it did before.
    all.extend(recording_clips(timeline, cfg));
    match voiceover_clips(timeline, cfg, probe.clone(), ctx).await {
        Ok(clips) => all.extend(clips),
        Err(SchedulerError::Cancelled) => return Err(SchedulerError::Cancelled),
        Err(e) => warnings.push(format!(
            "word-by-word subtitles skipped for the voice-over: {e}"
        )),
    }
    if cfg.word_subtitles.auto_subtitles == AutoSubtitles::On {
        let shown: Vec<&str> = all
            .iter()
            .filter(|c| c.on_screen && !auto::has_cue_to_fill(&timeline.subtitles, &c.source()))
            .map(|c| timeline.scenes[c.scene_index].id.as_str())
            .collect();
        if !shown.is_empty() {
            notes.push(format!(
                "auto-subtitles: no cues for {} narrated scene(s) whose narration is already on screen as text ({}); `--auto-subtitles all` subtitles them too",
                shown.len(),
                shown.join(", ")
            ));
        }
    }
    let paged: Vec<NarrationClip> = all
        .iter()
        .filter(|c| pages_follow_clip(timeline, c))
        .cloned()
        .collect();
    let mut clips = clips_to_time(&timeline.subtitles, all, cfg.word_subtitles.auto_subtitles);
    let for_subtitles = clips.len();
    // Paged scenes whose narration no subtitle needs: recognized for the page timing only.
    for clip in paged {
        if !clips.iter().any(|c| c.scene_index == clip.scene_index) {
            clips.push(clip);
        }
    }
    if clips.is_empty() {
        return Ok(0);
    }
    let ws = &cfg.word_subtitles;
    let engine: Arc<dyn Transcriber> = match ws.engine(cfg) {
        Ok(engine) => Arc::new(engine),
        Err(e) => {
            if for_subtitles > 0 {
                warnings.push(format!(
                    "word-by-word subtitles skipped, subtitles stay as they are: {e}"
                ));
            }
            if clips.len() > for_subtitles {
                notes.push(format!(
                    "text pages follow the narration by length, not word by word: {e}"
                ));
            }
            return Ok(0);
        }
    };
    apply_word_subtitles_with(
        timeline,
        &clips,
        for_subtitles,
        engine,
        probe,
        ws,
        ctx,
        warnings,
        page_words,
    )
    .await
}

/// The sounds of video clips as speech to subtitle ([`auto::clip_sound_sources`]), recognized
/// from each clip's prepared sound file.
pub(crate) fn clip_sound_clips(
    timeline: &VideoTimeline,
    cfg: &SchedulerConfig,
    sounds: &[crate::audio::ClipSound],
) -> Vec<NarrationClip> {
    let heard: Vec<auto::HeardClip> = sounds
        .iter()
        .map(|s| auto::HeardClip {
            scene: s.scene,
            from_frame: s.from_frame,
            to_frame: s.to_frame,
            audio: s.source.clone(),
            clip: None,
        })
        .collect();
    auto::clip_sound_sources(timeline, &heard)
        .into_iter()
        .map(|s| {
            let wav = cfg.public_dir.join(&s.audio);
            NarrationClip::of(s, wav)
        })
        .collect()
}

/// The clips worth recognizing: those cues may be generated for, and those with a cue to fill.
pub(crate) fn clips_to_time(
    subtitles: &[vimmer_dsl::SubtitleCue],
    clips: Vec<NarrationClip>,
    auto_subtitles: AutoSubtitles,
) -> Vec<NarrationClip> {
    clips
        .into_iter()
        .filter(|clip| {
            let source = clip.source();
            auto_subtitles.generates(&source) || auto::has_cue_to_fill(subtitles, &source)
        })
        .collect()
}

/// Subtitles for speech in video clips that are heard ([`clip_sound_clips`]), after the clips
/// have been prepared (their sound files exist only then). Follows the same rule as narration:
/// cues are generated with auto-subtitles on (or all), and cues the timeline already has over a
/// clip get word timing. Returns the number of cues timed or made. Without a recognizer it warns
/// and changes nothing.
pub async fn add_clip_speech_subtitles(
    timeline: &mut VideoTimeline,
    cfg: &SchedulerConfig,
    sounds: &[crate::audio::ClipSound],
    probe: Arc<dyn AudioProbe>,
    ctx: &RenderContext,
    warnings: &mut Vec<String>,
) -> Result<usize, SchedulerError> {
    let ws = &cfg.word_subtitles;
    if !ws.enabled || sounds.is_empty() {
        return Ok(0);
    }
    let clips = clips_to_time(
        &timeline.subtitles,
        clip_sound_clips(timeline, cfg, sounds),
        ws.auto_subtitles,
    );
    if clips.is_empty() {
        return Ok(0);
    }
    let engine: Arc<dyn Transcriber> = match ws.engine(cfg) {
        Ok(engine) => Arc::new(engine),
        Err(e) => {
            warnings.push(format!("no subtitles for the speech in video clips: {e}"));
            return Ok(0);
        }
    };
    let mut page_words = PageWords::new();
    apply_word_subtitles_with(
        timeline,
        &clips,
        clips.len(),
        engine,
        probe,
        ws,
        ctx,
        warnings,
        &mut page_words,
    )
    .await
}

/// Time budget for one recognition call: a fixed allowance for loading the model plus a
/// multiple of the audio length. Measured on a loaded 4-core Intel CPU: about 40 s for 4.6 s.
const TIMEOUT_BASE: Duration = Duration::from_secs(180);
const TIMEOUT_PER_AUDIO: u32 = 30;

/// Time budget for recognizing `audio_ms` of audio.
pub fn recognition_timeout(audio_ms: u64) -> Duration {
    TIMEOUT_BASE + Duration::from_millis(audio_ms) * TIMEOUT_PER_AUDIO
}

/// Batches never exceed one whisper window (30 s), since every call encodes a full window
/// however short the audio is.
const BATCH_MAX_MS: u64 = 28_000;
/// Silence between clips joined into one batch, so words cannot run from one clip into the next.
pub(crate) const BATCH_GAP_MS: u64 = 1_000;

/// Clips recognized in one whisper call: same language, joined with silence in between.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Batch {
    pub language: Option<String>,
    /// `(clip index, offset of the clip in the joined audio, clip length)`, in ms.
    pub members: Vec<(usize, u64, u64)>,
}

/// Groups clips by language, in timeline order, into batches of at most `BATCH_MAX_MS` of audio
/// (gaps included). A clip longer than that gets a batch of its own.
pub fn plan_batches(languages: &[Option<String>], durations: &[u64]) -> Vec<Batch> {
    let mut batches: Vec<Batch> = Vec::new();
    let mut open: Vec<(Option<String>, usize, u64)> = Vec::new(); // (language, batch, end ms)
    for (clip, (language, &ms)) in languages.iter().zip(durations).enumerate() {
        let slot = open.iter_mut().find(|(l, _, _)| l == language);
        match slot {
            Some((_, batch, end)) if *end + BATCH_GAP_MS + ms <= BATCH_MAX_MS => {
                let offset = *end + BATCH_GAP_MS;
                batches[*batch].members.push((clip, offset, ms));
                *end = offset + ms;
            }
            _ => {
                open.retain(|(l, _, _)| l != language);
                open.push((language.clone(), batches.len(), ms));
                batches.push(Batch {
                    language: language.clone(),
                    members: vec![(clip, 0, ms)],
                });
            }
        }
    }
    batches
}

/// Hands each recognized token of a joined batch back to the clip whose span (plus half the
/// surrounding gaps) holds the token's midpoint, with times made relative to that clip.
pub fn split_tokens(
    tokens: &[RecognizedToken],
    members: &[(usize, u64, u64)],
) -> Vec<Vec<RecognizedToken>> {
    let mut out = vec![Vec::new(); members.len()];
    for token in tokens {
        let mid = (token.start_ms + token.end_ms.max(token.start_ms)) / 2;
        let k = members
            .iter()
            .rposition(|&(_, offset, _)| offset <= mid + BATCH_GAP_MS / 2)
            .unwrap_or(0);
        let (_, offset, ms) = members[k];
        let rebase = |t: u64| t.saturating_sub(offset).min(ms);
        out[k].push(RecognizedToken::new(
            token.text.clone(),
            rebase(token.start_ms),
            rebase(token.end_ms.max(token.start_ms)),
        ));
    }
    out
}

/// Recognizes one batch: a lone clip directly, several clips joined into one file first.
pub(crate) fn recognize_batch(
    engine: &dyn Transcriber,
    batch: &Batch,
    clips: &[NarrationClip],
    limits: &Limits,
) -> Result<Vec<Vec<RecognizedToken>>, vimmer_media::MediaError> {
    let texts: Vec<&str> = batch
        .members
        .iter()
        .map(|&(c, _, _)| clips[c].text.as_str())
        .collect();
    let separator = if batch
        .language
        .as_deref()
        .is_some_and(|l| matches!(l, "zh" | "ja"))
    {
        ""
    } else {
        " "
    };
    // A recording without a script gives no prompt: whisper writes what it hears.
    let prompt = texts.join(separator);
    let request = TranscribeRequest {
        language: batch.language.clone(),
        prompt: (!prompt.trim().is_empty()).then_some(prompt),
    };
    if let [(clip, _, _)] = batch.members[..] {
        return Ok(vec![engine.transcribe(
            &clips[clip].wav,
            &request,
            limits,
        )?]);
    }
    let wavs: Vec<PathBuf> = batch
        .members
        .iter()
        .map(|&(c, _, _)| clips[c].wav.clone())
        .collect();
    let names: Vec<String> = wavs
        .iter()
        .map(|w| {
            w.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
        .collect();
    let dir = wavs[0].parent().map(PathBuf::from).unwrap_or_default();
    let joined = dir.join(format!(
        "batch-{:016x}.wav",
        fnv1a(&format!("{BATCH_GAP_MS}\n{}", names.join("\n")))
    ));
    // The joined file is only an intermediate: the recognition result is cached under its
    // name, and joining again is quick, so it is removed whatever happens.
    let result = engine
        .join_clips(&wavs, BATCH_GAP_MS, &joined, limits)
        .and_then(|()| engine.transcribe(&joined, &request, limits));
    let _ = std::fs::remove_file(&joined);
    Ok(split_tokens(&result?, &batch.members))
}

pub(crate) fn fnv1a(s: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in s.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
pub(crate) async fn apply_word_subtitles(
    timeline: &mut VideoTimeline,
    clips: &[NarrationClip],
    engine: Arc<dyn Transcriber>,
    probe: Arc<dyn AudioProbe>,
    ws: &WordSubtitleConfig,
    ctx: &RenderContext,
    warnings: &mut Vec<String>,
) -> Result<usize, SchedulerError> {
    let mut page_words = PageWords::new();
    apply_word_subtitles_with(
        timeline,
        clips,
        clips.len(),
        engine,
        probe,
        ws,
        ctx,
        warnings,
        &mut page_words,
    )
    .await
}

/// Recognizes `clips`; the first `for_subtitles` time subtitles, the rest only text pages.
/// Every clip of a paged scene ([`pages_follow_clip`]) leaves its words in `page_words`.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn apply_word_subtitles_with(
    timeline: &mut VideoTimeline,
    clips: &[NarrationClip],
    for_subtitles: usize,
    engine: Arc<dyn Transcriber>,
    probe: Arc<dyn AudioProbe>,
    ws: &WordSubtitleConfig,
    ctx: &RenderContext,
    warnings: &mut Vec<String>,
    page_words: &mut PageWords,
) -> Result<usize, SchedulerError> {
    // "scene `id`" (as before), or "voice-over clip `id`".
    let scene_id = |timeline: &VideoTimeline, clip: &NarrationClip| clip.who(timeline);
    let languages: Vec<Option<String>> = clips
        .iter()
        .map(|clip| match ws.language.as_deref() {
            Some("auto") => None,
            Some(code) => Some(code.to_string()),
            None => guess_language(&clip.text).map(String::from),
        })
        .collect();
    let wavs: Vec<PathBuf> = clips.iter().map(|c| c.wav.clone()).collect();
    let probe2 = probe.clone();
    let durations = tokio::task::spawn_blocking(move || {
        wavs.iter()
            .map(|w| probe2.duration_ms(w))
            .collect::<Result<Vec<u64>, _>>()
    })
    .await
    .map_err(|e| SchedulerError::Join(e.to_string()))??;

    // One whisper call per batch of same-language clips; results land per clip.
    let batches = plan_batches(&languages, &durations);
    let mut recognized: Vec<Option<Vec<RecognizedToken>>> = vec![None; clips.len()];
    // Child processes poll the render's cancel flag, so a cancel stops whisper mid-run.
    let cancel = ctx.cancel.clone();
    let base_limits = Limits {
        timeout: None,
        cancelled: Arc::new(move || cancel.is_cancelled()),
    };
    let mut timed_out = false;
    for (n, batch) in batches.iter().enumerate() {
        if timed_out {
            // One call already ran out of time: the engine is too slow here, so do not spend the
            // same budget again on every remaining batch.
            for &(clip, _, _) in &batch.members {
                warnings.push(format!(
                    "{}: word-by-word subtitles skipped after an earlier recognition timed out",
                    scene_id(timeline, &clips[clip])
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
        let (engine, batch_owned, clips_owned) = (engine.clone(), batch.clone(), clips.to_vec());
        let result = tokio::task::spawn_blocking(move || {
            recognize_batch(engine.as_ref(), &batch_owned, &clips_owned, &limits)
        })
        .await
        .map_err(|e| SchedulerError::Join(e.to_string()))?;
        ctx.check()?;
        match result {
            Ok(per_clip) => {
                for (&(clip, _, _), tokens) in batch.members.iter().zip(per_clip) {
                    recognized[clip] = Some(tokens);
                }
            }
            Err(MediaError::Cancelled) => return Err(SchedulerError::Cancelled),
            Err(e) => {
                timed_out |= matches!(e, MediaError::TimedOut { .. });
                for &(clip, _, _) in &batch.members {
                    warnings.push(format!(
                        "{}: word-by-word subtitles skipped: {e}",
                        scene_id(timeline, &clips[clip])
                    ));
                }
            }
        }
    }

    let max_cols = auto::max_cols(timeline);
    // A recording without a script shows what was recognized.
    let mut owned = clips.to_vec();
    for (clip, tokens) in owned.iter_mut().zip(&recognized) {
        if clip.text.trim().is_empty() {
            if let Some(tokens) = tokens {
                clip.text = recognized_text(tokens);
            }
        }
    }
    let clips = &owned[..];
    let clip_words: Vec<Option<Vec<AlignedWord>>> = clips
        .iter()
        .zip(&recognized)
        .zip(&durations)
        .map(|((clip, tokens), &ms)| {
            let tokens = tokens.as_ref()?;
            let words = align_words(&clip.text, tokens, ms)
                .into_iter()
                .map(|w| AlignedWord {
                    start_ms: w.start_ms + clip.start_ms,
                    end_ms: w.end_ms + clip.start_ms,
                    text: w.text,
                });
            Some(match clip.kind {
                ClipKind::Narration => words.collect(),
                // A recording is cut at its scene's end, a voice-over clip at its own end and
                // the video's: words after that are never heard, so they get no cue.
                _ => words
                    .filter(|w| w.start_ms < clip.scene_end_ms)
                    .map(|w| AlignedWord {
                        end_ms: w.end_ms.min(clip.scene_end_ms),
                        ..w
                    })
                    .collect(),
            })
        })
        .collect();
    for (clip, words) in clips.iter().zip(&clip_words) {
        if let Some(words) = words.as_ref().filter(|_| pages_follow_clip(timeline, clip)) {
            page_words.insert(
                clip.scene_index,
                words
                    .iter()
                    .map(|w| (w.text.clone(), w.start_ms, w.end_ms))
                    .collect(),
            );
        }
    }
    let (clips, clip_words) = (&clips[..for_subtitles], &clip_words[..for_subtitles]);
    let sources: Vec<SpeechSource> = clips.iter().map(NarrationClip::source).collect();
    let clip_words: Vec<Option<Vec<Word>>> = clip_words
        .iter()
        .map(|w| w.as_ref().map(|w| dsl_words(w)))
        .collect();
    // Each cue is timed from the one clip whose narration its text matches best.
    let owners = auto::assign_cues(&timeline.subtitles, &sources, &clip_words);
    let mut timed = 0;
    for (k, clip) in clips.iter().enumerate() {
        let Some(words) = &clip_words[k] else {
            continue;
        };
        let id = scene_id(timeline, clip);
        if recognized[k].as_ref().is_some_and(Vec::is_empty) {
            warnings.push(format!(
                "{id}: speech recognition heard nothing; word timing is estimated from text length"
            ));
        }
        if auto::merge_clip_words(
            &mut timeline.subtitles,
            &sources[k],
            words,
            max_cols,
            ws.auto_subtitles.generates(&sources[k]),
            &|i| owners[i] == Some(k),
        ) {
            timed += 1;
        } else {
            warnings.push(format!(
                "{id}: existing subtitle cues do not match the narration text; they keep plain timing"
            ));
        }
    }
    timeline.subtitles.sort_by_key(|c| c.start_ms);
    Ok(timed)
}

/// The text whisper heard, for speech without a script: its tokens joined, trimmed.
pub fn recognized_text(tokens: &[RecognizedToken]) -> String {
    let joined: String = tokens.iter().map(|t| t.text.as_str()).collect();
    joined.split_whitespace().collect::<Vec<_>>().join(" ")
}


/// Aligned words as the dsl's [`Word`]s (scripted: never `joined`).
pub(crate) fn dsl_words(words: &[AlignedWord]) -> Vec<Word> {
    words
        .iter()
        .map(|w| Word::new(w.text.clone(), w.start_ms, w.end_ms))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Mutex;

    use vimmer_dsl::{validate, AudioMapping, MotionType, Narration, Resolution, Scene, SubtitleCue, WordTiming};
    use vimmer_media::MediaError;

    use super::*;

    /// The old `--auto-subtitles on`: cues for every narrated scene.
    fn spans(cue: &SubtitleCue) -> Vec<(u64, u64)> {
        cue.words.iter().map(|x| (x.start_ms, x.end_ms)).collect()
    }

    fn auto() -> WordSubtitleConfig {
        WordSubtitleConfig {
            auto_subtitles: AutoSubtitles::All,
            ..WordSubtitleConfig::default()
        }
    }

    #[test]
    fn batches_group_by_language_up_to_one_window() {
        let l = |s: &str| Some(s.to_string());
        let langs = vec![l("zh"), l("en"), l("zh"), l("zh"), None, l("zh")];
        let ms = vec![5_000, 4_000, 6_000, 20_000, 3_000, 30_000];
        let batches = plan_batches(&langs, &ms);
        assert_eq!(
            batches,
            vec![
                Batch {
                    language: l("zh"),
                    members: vec![(0, 0, 5_000), (2, 6_000, 6_000)]
                },
                Batch {
                    language: l("en"),
                    members: vec![(1, 0, 4_000)]
                },
                Batch {
                    language: l("zh"),
                    members: vec![(3, 0, 20_000)]
                },
                Batch {
                    language: None,
                    members: vec![(4, 0, 3_000)]
                },
                Batch {
                    language: l("zh"),
                    members: vec![(5, 0, 30_000)]
                },
            ]
        );
    }

    #[test]
    fn tokens_of_a_joined_batch_go_back_to_their_clips() {
        let members = vec![(0, 0, 2_000), (1, 3_000, 1_500), (2, 5_500, 1_000)];
        let tokens = vec![
            RecognizedToken::new("a", 100, 900),
            RecognizedToken::new("b", 1_800, 2_300), // runs a little into the gap
            RecognizedToken::new("c", 2_900, 3_400), // starts a little early
            RecognizedToken::new("d", 5_600, 6_400),
        ];
        let split = split_tokens(&tokens, &members);
        assert_eq!(
            split[0],
            vec![
                RecognizedToken::new("a", 100, 900),
                RecognizedToken::new("b", 1_800, 2_000)
            ]
        );
        assert_eq!(split[1], vec![RecognizedToken::new("c", 0, 400)]);
        assert_eq!(split[2], vec![RecognizedToken::new("d", 100, 900)]);
    }

    struct FixedTranscriber(Vec<RecognizedToken>, Mutex<Vec<TranscribeRequest>>);
    impl Transcriber for FixedTranscriber {
        fn transcribe(
            &self,
            _wav: &Path,
            request: &TranscribeRequest,
            _limits: &Limits,
        ) -> Result<Vec<RecognizedToken>, MediaError> {
            self.1.lock().unwrap().push(request.clone());
            Ok(self.0.clone())
        }
    }

    struct FixedProbe(u64);
    impl AudioProbe for FixedProbe {
        fn duration_ms(&self, _path: &Path) -> Result<u64, MediaError> {
            Ok(self.0)
        }
    }

    fn narrated(id: &str, ms: u64, text: &str) -> Scene {
        Scene {
            sfx: vec![],
            template: None,
            id: id.into(),
            duration_ms: ms,
            text: Some(text.into()),
            highlights: vec![],
            text_style: None,
            text_layout: None,
            text_pages: Vec::new(),
            image: None,
            motion: MotionType::Static,
            video: None,
            audio: Some(AudioMapping {
                source: format!("generated/tts/{id}.wav"),
                offset_ms: 0,
            }),
            narration: Some(Narration::default()),
            transition_in: None,
            keyframes: vec![],
            layers: vec![],
            look: None,
            avatar: None,
            avatar_clip: None,
            duration_mode: None,
            auto_subtitles: None,
        }
    }

    #[tokio::test]
    async fn end_to_end_with_a_fixed_recognizer() {
        let mut t = VideoTimeline {
            brand: None,
            fps: 30,
            resolution: Resolution {
                width: 1920,
                height: 1080,
            },
            scenes: vec![
                narrated("intro", 2000, "Hello world."),
                narrated("zh", 2000, "你好世界。"),
            ],
            subtitles: vec![],
            music: None,
            subtitle_box: None,
            look: None,
            voiceover: vec![],
            avatar: None,
            settings: None,
        };
        t.scenes[0].audio = None; // not narrated by us: ignored
        let cfg = SchedulerConfig::new(
            PathBuf::from("w"),
            PathBuf::from("o.mp4"),
            PathBuf::from("r"),
        );
        let clips = narration_clips(&t, &cfg);
        assert_eq!(clips.len(), 1);
        assert_eq!(clips[0].start_ms, 2000);

        let engine = Arc::new(FixedTranscriber(
            vec![
                RecognizedToken::new("你好", 100, 500),
                RecognizedToken::new("世界", 500, 1200),
            ],
            Mutex::new(vec![]),
        ));
        let mut warnings = vec![];
        let n = apply_word_subtitles(
            &mut t,
            &clips,
            engine.clone(),
            Arc::new(FixedProbe(1500)),
            &auto(),
            &RenderContext::silent(),
            &mut warnings,
        )
        .await
        .unwrap();
        assert_eq!(n, 1);
        assert!(warnings.is_empty());
        let requests = engine.1.lock().unwrap().clone();
        assert_eq!(requests[0].language.as_deref(), Some("zh"));
        assert_eq!(t.subtitles.len(), 1);
        let cue = &t.subtitles[0];
        assert_eq!(cue.text, "你好世界。");
        assert_eq!(cue.start_ms, 2100);
        let spans: Vec<(u64, u64)> = cue.words.iter().map(|x| (x.start_ms, x.end_ms)).collect();
        assert_eq!(
            spans,
            vec![(2100, 2300), (2300, 2500), (2500, 2850), (2850, 3200)]
        );
        assert_eq!(validate(&t), Ok(()));
    }

    #[tokio::test]
    async fn a_cue_edited_after_timing_is_timed_again() {
        let mut t = VideoTimeline {
            brand: None,
            fps: 30,
            resolution: Resolution {
                width: 1920,
                height: 1080,
            },
            scenes: vec![narrated("zh", 2000, "你好世界。")],
            subtitles: vec![SubtitleCue::new(0, 2000, "你好世界。")],
            music: None,
            subtitle_box: None,
            look: None,
            voiceover: vec![],
            avatar: None,
            settings: None,
        };
        // Words from an earlier text, and times that no longer fit the edited cue.
        t.subtitles[0].words = ["再", "见", "。"]
            .iter()
            .enumerate()
            .map(|(i, c)| WordTiming {
                text: (*c).into(),
                start_ms: i as u64 * 100,
                end_ms: i as u64 * 100 + 100,
            })
            .collect();
        let cfg = SchedulerConfig::new(
            PathBuf::from("w"),
            PathBuf::from("o.mp4"),
            PathBuf::from("r"),
        );
        let mut warnings = vec![];
        drop_stale_words(&mut t.subtitles, &mut warnings);
        let clips = clips_to_time(&t.subtitles, narration_clips(&t, &cfg), AutoSubtitles::Off);
        assert_eq!(clips.len(), 1, "the edited cue needs timing again");
        let engine = Arc::new(FixedTranscriber(
            vec![
                RecognizedToken::new("你好", 100, 500),
                RecognizedToken::new("世界", 500, 1200),
            ],
            Mutex::new(vec![]),
        ));
        let n = apply_word_subtitles(
            &mut t,
            &clips,
            engine,
            Arc::new(FixedProbe(1500)),
            &WordSubtitleConfig::default(),
            &RenderContext::silent(),
            &mut warnings,
        )
        .await
        .unwrap();
        assert_eq!(n, 1);
        let cue = &t.subtitles[0];
        assert!(words_match_text(&cue.text, &cue.words));
        assert_eq!(
            spans(cue),
            vec![(100, 300), (300, 500), (500, 850), (850, 1200)]
        );
        assert_eq!(validate(&t), Ok(()));
    }

    #[tokio::test]
    async fn missing_engine_warns_and_changes_nothing() {
        let mut t = VideoTimeline {
            brand: None,
            fps: 30,
            resolution: Resolution {
                width: 1920,
                height: 1080,
            },
            scenes: vec![narrated("a", 2000, "Hello")],
            subtitles: vec![SubtitleCue::new(0, 1000, "Hello")],
            music: None,
            subtitle_box: None,
            look: None,
            voiceover: vec![],
            avatar: None,
            settings: None,
        };
        let before = t.clone();
        let mut cfg = SchedulerConfig::new(
            PathBuf::from("w"),
            PathBuf::from("o.mp4"),
            PathBuf::from("r"),
        );
        cfg.child_path = Some("/nonexistent-dir".into());
        cfg.word_subtitles.whisper_cli = Some(PathBuf::from("whisper-cli-missing"));
        let mut warnings = vec![];
        let n = add_word_subtitles(
            &mut t,
            &cfg,
            Arc::new(FixedProbe(1000)),
            &RenderContext::silent(),
            &mut warnings,
            &mut vec![],
        )
        .await
        .unwrap();
        assert_eq!(n, 0);
        assert_eq!(t, before);
        assert_eq!(warnings.len(), 1);
        assert!(
            warnings[0].contains("word-by-word subtitles skipped"),
            "{warnings:?}"
        );

        cfg.word_subtitles.enabled = false;
        let mut warnings = vec![];
        add_word_subtitles(
            &mut t,
            &cfg,
            Arc::new(FixedProbe(1000)),
            &RenderContext::silent(),
            &mut warnings,
            &mut vec![],
        )
        .await
        .unwrap();
        assert!(warnings.is_empty(), "disabled: not even a warning");
    }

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
            // Joined audio: clip 1 (1000 ms) at 0, gap 1000 ms, clip 2 at 2000.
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

    #[tokio::test]
    async fn same_language_clips_are_recognized_in_one_call() {
        let dir = std::env::temp_dir().join(format!("vimmer-batch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut t = VideoTimeline {
            brand: None,
            fps: 30,
            resolution: Resolution {
                width: 1920,
                height: 1080,
            },
            scenes: vec![narrated("a", 2000, "你好"), narrated("b", 2000, "再见")],
            subtitles: vec![],
            music: None,
            subtitle_box: None,
            look: None,
            voiceover: vec![],
            avatar: None,
            settings: None,
        };
        let mut clips = narration_clips(
            &t,
            &SchedulerConfig::new(dir.clone(), dir.join("o.mp4"), dir.clone()),
        );
        for clip in &mut clips {
            clip.wav = dir.join(clip.wav.file_name().unwrap());
        }
        let engine = Arc::new(JoiningTranscriber {
            joined: Mutex::new(vec![]),
            calls: Mutex::new(vec![]),
        });
        let mut warnings = vec![];
        let n = apply_word_subtitles(
            &mut t,
            &clips,
            engine.clone(),
            Arc::new(FixedProbe(1000)),
            &auto(),
            &RenderContext::silent(),
            &mut warnings,
        )
        .await
        .unwrap();
        assert_eq!(n, 2, "{warnings:?}");
        assert_eq!(
            engine.calls.lock().unwrap().len(),
            1,
            "one whisper call for both clips"
        );
        assert_eq!(engine.joined.lock().unwrap()[0].1, BATCH_GAP_MS);
        let joined_wav = engine.calls.lock().unwrap()[0].clone();
        assert!(
            !joined_wav.exists(),
            "the joined batch file is removed after recognition"
        );
        let spans: Vec<Vec<(u64, u64)>> = t
            .subtitles
            .iter()
            .map(|c| c.words.iter().map(|w| (w.start_ms, w.end_ms)).collect())
            .collect();
        assert_eq!(
            spans,
            vec![
                vec![(0, 500), (500, 1000)],
                vec![(2000, 2400), (2400, 2800)]
            ]
        );
        assert_eq!(validate(&t), Ok(()));
        let _ = std::fs::remove_dir_all(dir);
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

    fn three_languages() -> (VideoTimeline, Vec<NarrationClip>) {
        let t = VideoTimeline {
            brand: None,
            fps: 30,
            resolution: Resolution {
                width: 1920,
                height: 1080,
            },
            scenes: vec![
                narrated("en", 2000, "Hello."),
                narrated("zh", 2000, "你好。"),
                narrated("ja", 2000, "こんにちは。"),
            ],
            subtitles: vec![SubtitleCue::new(0, 1000, "Hello.")],
            music: None,
            subtitle_box: None,
            look: None,
            voiceover: vec![],
            avatar: None,
            settings: None,
        };
        let cfg = SchedulerConfig::new(
            PathBuf::from("w"),
            PathBuf::from("o.mp4"),
            PathBuf::from("r"),
        );
        let clips = narration_clips(&t, &cfg);
        (t, clips)
    }

    #[tokio::test]
    async fn a_timeout_falls_back_and_skips_the_remaining_batches() {
        let (mut t, clips) = three_languages();
        let before = t.subtitles.clone();
        let engine = Arc::new(FailingTranscriber(
            || MediaError::TimedOut { secs: 1 },
            Mutex::new(0),
        ));
        let mut warnings = vec![];
        let n = apply_word_subtitles(
            &mut t,
            &clips,
            engine.clone(),
            Arc::new(FixedProbe(1000)),
            &auto(),
            &RenderContext::silent(),
            &mut warnings,
        )
        .await
        .unwrap();
        assert_eq!(n, 0);
        assert_eq!(
            *engine.1.lock().unwrap(),
            1,
            "no second call after a timeout"
        );
        assert_eq!(warnings.len(), 3, "{warnings:?}");
        assert!(warnings[0].contains("timed out"), "{warnings:?}");
        assert_eq!(t.subtitles, before, "plain subtitles kept");
    }

    #[tokio::test]
    async fn a_cancel_during_recognition_cancels_the_render() {
        let (mut t, clips) = three_languages();
        let engine = Arc::new(FailingTranscriber(|| MediaError::Cancelled, Mutex::new(0)));
        let ctx = RenderContext::silent();
        let result = apply_word_subtitles(
            &mut t,
            &clips,
            engine.clone(),
            Arc::new(FixedProbe(1000)),
            &auto(),
            &ctx,
            &mut vec![],
        )
        .await;
        assert!(matches!(result, Err(SchedulerError::Cancelled)));
        assert_eq!(*engine.1.lock().unwrap(), 1);
    }

    #[test]
    fn timeout_grows_with_the_audio() {
        assert_eq!(recognition_timeout(0), Duration::from_secs(180));
        assert_eq!(recognition_timeout(28_000), Duration::from_secs(180 + 840));
    }

    #[tokio::test]
    async fn default_config_leaves_a_timeline_without_cues_untouched() {
        let mut t = VideoTimeline {
            brand: None,
            fps: 30,
            resolution: Resolution {
                width: 1920,
                height: 1080,
            },
            scenes: vec![narrated("zh", 2000, "你好。")],
            subtitles: vec![],
            music: None,
            subtitle_box: None,
            look: None,
            voiceover: vec![],
            avatar: None,
            settings: None,
        };
        let before = t.clone();
        let mut cfg = SchedulerConfig::new(
            PathBuf::from("w"),
            PathBuf::from("o.mp4"),
            PathBuf::from("r"),
        );
        // Point at a missing engine: with nothing to time, it must not even be looked up.
        cfg.word_subtitles.whisper_cli = Some(PathBuf::from("/nonexistent/whisper-cli"));
        let mut warnings = vec![];
        let n = add_word_subtitles(
            &mut t,
            &cfg,
            Arc::new(FixedProbe(1000)),
            &RenderContext::silent(),
            &mut warnings,
            &mut vec![],
        )
        .await
        .unwrap();
        assert_eq!(n, 0);
        assert_eq!(t, before);
        assert!(warnings.is_empty(), "{warnings:?}");
        // Switched on, the same timeline would need the engine (and warns that it is missing).
        cfg.word_subtitles.auto_subtitles = AutoSubtitles::All;
        add_word_subtitles(
            &mut t,
            &cfg,
            Arc::new(FixedProbe(1000)),
            &RenderContext::silent(),
            &mut warnings,
            &mut vec![],
        )
        .await
        .unwrap();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
    }

    fn paged_timeline() -> VideoTimeline {
        let mut scene = narrated("p", 4000, "第一句话在这里。第二句话也在这里。");
        scene.text_layout = Some(serde_json::from_str(r#"{"paging":"auto","size":160}"#).unwrap());
        VideoTimeline {
            brand: None,
            fps: 30,
            resolution: Resolution {
                width: 1920,
                height: 1080,
            },
            scenes: vec![narrated("intro", 1000, "你好。"), scene],
            subtitles: vec![],
            music: None,
            subtitle_box: None,
            look: None,
            voiceover: vec![],
            avatar: None,
            settings: None,
        }
    }

    #[tokio::test]
    async fn paged_narration_is_recognized_for_its_pages_without_touching_subtitles() {
        let mut t = paged_timeline();
        let cfg = SchedulerConfig::new(
            PathBuf::from("w"),
            PathBuf::from("o.mp4"),
            PathBuf::from("r"),
        );
        let clips = narration_clips(&t, &cfg);
        assert!(!pages_follow_clip(&t, &clips[0]), "one page: not paged");
        assert!(pages_follow_clip(&t, &clips[1]));
        let engine = Arc::new(FixedTranscriber(
            vec![
                RecognizedToken::new("第一句话在这里", 100, 1500),
                RecognizedToken::new("第二句话也在这里", 1800, 3200),
            ],
            Mutex::new(vec![]),
        ));
        let mut page_words = PageWords::new();
        let mut warnings = vec![];
        let n = apply_word_subtitles_with(
            &mut t,
            &clips[1..],
            0,
            engine,
            Arc::new(FixedProbe(3400)),
            &auto(),
            &RenderContext::silent(),
            &mut warnings,
            &mut page_words,
        )
        .await
        .unwrap();
        assert_eq!(n, 0);
        assert!(t.subtitles.is_empty(), "no cue made for paging");
        assert!(warnings.is_empty(), "{warnings:?}");
        let words = &page_words[&1];
        // Video time: the scene starts at 1000 ms; the second sentence's 第 is the 8th unit
        // (。 rides on 里), spoken from 2800 ms.
        assert_eq!((words[0].0.as_str(), words[0].1), ("第", 1100));
        assert_eq!((words[7].0.as_str(), words[7].1), ("第", 2800));

        // Without an engine the render only notes it (no subtitle warning): pages go by length.
        let mut t = paged_timeline();
        let mut cfg = cfg;
        cfg.word_subtitles.whisper_cli = Some(PathBuf::from("/nonexistent/whisper-cli"));
        let (mut warnings, mut notes) = (vec![], vec![]);
        add_word_subtitles_with(
            &mut t,
            &cfg,
            Arc::new(FixedProbe(1000)),
            &RenderContext::silent(),
            &mut warnings,
            &mut notes,
            &mut PageWords::new(),
        )
        .await
        .unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(notes.iter().any(|n| n.starts_with("text pages follow the narration by length")), "{notes:?}");
    }

    async fn run_auto(
        mode: AutoSubtitles,
        t: &mut VideoTimeline,
        tokens: Vec<RecognizedToken>,
    ) -> Vec<String> {
        let cfg = SchedulerConfig::new(
            PathBuf::from("w"),
            PathBuf::from("o.mp4"),
            PathBuf::from("r"),
        );
        let clips = clips_to_time(&t.subtitles, narration_clips(t, &cfg), mode);
        let engine = Arc::new(FixedTranscriber(tokens, Mutex::new(vec![])));
        let ws = WordSubtitleConfig {
            auto_subtitles: mode,
            ..WordSubtitleConfig::default()
        };
        let mut warnings = vec![];
        apply_word_subtitles(
            t,
            &clips,
            engine,
            Arc::new(FixedProbe(1500)),
            &ws,
            &RenderContext::silent(),
            &mut warnings,
        )
        .await
        .unwrap();
        warnings
    }

    /// Two narrated scenes in different languages (one recognition call each).
    fn two_scenes() -> VideoTimeline {
        VideoTimeline {
            brand: None,
            fps: 30,
            resolution: Resolution {
                width: 1920,
                height: 1080,
            },
            scenes: vec![
                narrated("one", 2000, "Hello world."),
                narrated("two", 2000, "你好世界。"),
            ],
            subtitles: vec![],
            music: None,
            subtitle_box: None,
            look: None,
            voiceover: vec![],
            avatar: None,
            settings: None,
        }
    }

    #[tokio::test]
    async fn on_screen_narration_gets_no_cue_but_hand_written_cues_keep_their_words() {
        let tokens = vec![
            RecognizedToken::new("Hello", 100, 500),
            RecognizedToken::new("world.", 500, 1200),
        ];
        // `all` makes a cue for each narrated scene (the old `on`).
        let mut all = two_scenes();
        run_auto(AutoSubtitles::All, &mut all, tokens.clone()).await;
        assert_eq!(all.subtitles.len(), 2);

        // `on`: both narrations are on screen, so nothing is generated.
        let mut on = two_scenes();
        let warnings = run_auto(AutoSubtitles::On, &mut on, tokens.clone()).await;
        assert!(on.subtitles.is_empty(), "{:?}", on.subtitles);
        assert!(warnings.is_empty(), "{warnings:?}");

        // A hand-written cue over an on-screen narration stays and is word-timed exactly as with
        // `all` or `off`.
        let with_cue = |mut t: VideoTimeline| {
            t.subtitles = vec![SubtitleCue::new(2000, 3900, "你好世界。")];
            t
        };
        let mut timed = Vec::new();
        for mode in [AutoSubtitles::Off, AutoSubtitles::On, AutoSubtitles::All] {
            let mut t = with_cue(two_scenes());
            run_auto(mode, &mut t, tokens.clone()).await;
            timed.push(t.subtitles);
        }
        assert_eq!(timed[0].len(), 1);
        assert!(!timed[0][0].words.is_empty());
        assert_eq!(
            timed[0], timed[1],
            "`on` times hand-written cues like `off`"
        );
        // `all` also generates the first scene's cue; the hand-written one is identical.
        assert_eq!(timed[2].len(), 2);
        assert_eq!(timed[2][1], timed[0][0]);
    }

    #[tokio::test]
    async fn narration_not_on_screen_is_still_subtitled_with_on() {
        let tokens = vec![
            RecognizedToken::new("Hello", 100, 500),
            RecognizedToken::new("world.", 500, 1200),
        ];
        let mut t = two_scenes();
        let cfg = SchedulerConfig::new(
            PathBuf::from("w"),
            PathBuf::from("o.mp4"),
            PathBuf::from("r"),
        );
        let mut clips = narration_clips(&t, &cfg);
        // As if the second scene's narration were not shown as text.
        clips[1].on_screen = false;
        let engine = Arc::new(FixedTranscriber(tokens, Mutex::new(vec![])));
        let ws = WordSubtitleConfig {
            auto_subtitles: AutoSubtitles::On,
            ..WordSubtitleConfig::default()
        };
        let clips = clips_to_time(&t.subtitles, clips, AutoSubtitles::On);
        assert_eq!(clips.len(), 1);
        apply_word_subtitles(
            &mut t,
            &clips,
            engine,
            Arc::new(FixedProbe(1500)),
            &ws,
            &RenderContext::silent(),
            &mut vec![],
        )
        .await
        .unwrap();
        assert_eq!(t.subtitles.len(), 1);
        assert_eq!(t.subtitles[0].text, "你好世界。");
        assert!(t.subtitles[0].start_ms >= 2000);
        assert!(!t.subtitles[0].words.is_empty());
        assert_eq!(validate(&t), Ok(()));
    }

    #[tokio::test]
    async fn on_with_everything_on_screen_needs_no_engine_and_says_why() {
        let mut t = two_scenes();
        let before = t.clone();
        let mut cfg = SchedulerConfig::new(
            PathBuf::from("w"),
            PathBuf::from("o.mp4"),
            PathBuf::from("r"),
        );
        cfg.word_subtitles.whisper_cli = Some(PathBuf::from("/nonexistent/whisper-cli"));
        cfg.word_subtitles.auto_subtitles = AutoSubtitles::On;
        let (mut warnings, mut notes) = (vec![], vec![]);
        let n = add_word_subtitles(
            &mut t,
            &cfg,
            Arc::new(FixedProbe(1000)),
            &RenderContext::silent(),
            &mut warnings,
            &mut notes,
        )
        .await
        .unwrap();
        assert_eq!(n, 0);
        assert_eq!(t, before);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("(one, two)"), "{notes:?}");
    }

    #[tokio::test]
    async fn on_subtitles_a_spoken_line_that_differs_from_the_text_with_the_spoken_words() {
        let tokens = vec![
            RecognizedToken::new("Good", 100, 500),
            RecognizedToken::new("morning.", 500, 1200),
        ];
        let mut t = two_scenes();
        // Scene `one` shows "Hello world." but says "Good morning.".
        t.scenes[0].narration.as_mut().unwrap().text = Some("Good morning.".into());
        let cfg = SchedulerConfig::new(
            PathBuf::from("w"),
            PathBuf::from("o.mp4"),
            PathBuf::from("r"),
        );
        let clips = narration_clips(&t, &cfg);
        assert_eq!(clips[0].text, "Good morning.");
        assert!(!clips[0].on_screen, "the spoken line is not what is shown");
        assert!(clips[1].on_screen);

        // A spoken line that is shown (here as part of the scene text) counts as on screen.
        let mut shown = two_scenes();
        shown.scenes[0].narration.as_mut().unwrap().text = Some("hello WORLD".into());
        assert!(narration_clips(&shown, &cfg)[0].on_screen);

        let mut on = t.clone();
        run_auto(AutoSubtitles::On, &mut on, tokens.clone()).await;
        assert_eq!(on.subtitles.len(), 1, "{:?}", on.subtitles);
        assert_eq!(on.subtitles[0].text, "Good morning.", "cues use the spoken words");
        assert!(!on.subtitles[0].words.is_empty());
        assert!(on.subtitles[0].end_ms <= 2000);
        assert_eq!(validate(&on), Ok(()));
        // `all` subtitles both scenes, the first with its spoken line.
        let mut all = t.clone();
        run_auto(AutoSubtitles::All, &mut all, tokens).await;
        assert_eq!(all.subtitles.len(), 2);
        assert_eq!(all.subtitles[0].text, "Good morning.");
    }

    // --- recordings and the voice-over track ---------------------------------------------------

    fn plain(id: &str, ms: u64, text: Option<&str>, audio: Option<&str>) -> Scene {
        let mut s = narrated(id, ms, text.unwrap_or(""));
        s.text = text.map(String::from);
        s.narration = None;
        s.audio = audio.map(|a| AudioMapping {
            source: a.into(),
            offset_ms: 0,
        });
        s
    }

    fn timeline_of(scenes: Vec<Scene>) -> VideoTimeline {
        VideoTimeline {
            brand: None,
            fps: 30,
            resolution: Resolution {
                width: 1920,
                height: 1080,
            },
            scenes,
            subtitles: vec![],
            music: None,
            subtitle_box: None,
            look: None,
            voiceover: vec![],
            avatar: None,
            settings: None,
        }
    }

    fn cfg() -> SchedulerConfig {
        SchedulerConfig::new(PathBuf::from("w"), PathBuf::from("o.mp4"), PathBuf::from("r"))
    }

    #[tokio::test]
    async fn voiceover_words_become_cues_inside_the_clip() {
        let mut t = timeline_of(vec![
            plain("a", 2000, Some("Hello there."), None),
            plain("b", 2000, Some("Bye now."), None),
        ]);
        let clip = NarrationClip {
            scene_index: 0,
            text: "Hello there. Bye now.".into(),
            wav: PathBuf::from("vo.wav"),
            start_ms: 500,
            scene_end_ms: 3000,
            on_screen: true,
            kind: ClipKind::Voiceover("vo".into()),
        };
        let engine = Arc::new(FixedTranscriber(
            vec![
                RecognizedToken::new(" Hello", 0, 400),
                RecognizedToken::new(" there.", 400, 900),
                RecognizedToken::new(" Bye", 1500, 1900),
                RecognizedToken::new(" now.", 1900, 3200),
            ],
            Mutex::new(vec![]),
        ));
        let mut warnings = vec![];
        let n = apply_word_subtitles(
            &mut t,
            std::slice::from_ref(&clip),
            engine.clone(),
            Arc::new(FixedProbe(3300)),
            &auto(),
            &RenderContext::silent(),
            &mut warnings,
        )
        .await
        .unwrap();
        assert_eq!(n, 1, "{warnings:?}");
        assert!(validate(&t).is_ok());
        assert_eq!(engine.1.lock().unwrap()[0].prompt.as_deref(), Some("Hello there. Bye now."));
        let texts: Vec<&str> = t.subtitles.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, vec!["Hello there.", "Bye now."]);
        assert!(t.subtitles.iter().all(|c| c.start_ms >= 500 && c.end_ms <= 3000), "{:?}", t.subtitles);
        // "now." runs to 3700 in the file, but the clip ends at 3000.
        assert_eq!(t.subtitles[1].words.last().unwrap().end_ms, 3000);
    }

    #[tokio::test]
    async fn a_recording_without_a_script_shows_what_was_heard() {
        let mut t = timeline_of(vec![plain("a", 3000, None, Some("assets/recordings/a-1.wav"))]);
        t.scenes[0].image = Some("x.png".into());
        let mut c = cfg();
        c.word_subtitles.recorded_scenes = vec![0];
        let clips = recording_clips(&t, &c);
        assert_eq!(clips[0].text, "");
        assert!(!clips[0].on_screen);
        let engine = Arc::new(FixedTranscriber(
            vec![
                RecognizedToken::new(" Good", 100, 400),
                RecognizedToken::new(" morning!", 400, 900),
            ],
            Mutex::new(vec![]),
        ));
        let mut warnings = vec![];
        let ws = WordSubtitleConfig {
            auto_subtitles: AutoSubtitles::On,
            ..WordSubtitleConfig::default()
        };
        apply_word_subtitles(
            &mut t,
            &clips,
            engine.clone(),
            Arc::new(FixedProbe(1000)),
            &ws,
            &RenderContext::silent(),
            &mut warnings,
        )
        .await
        .unwrap();
        assert_eq!(engine.1.lock().unwrap()[0].prompt, None, "no script, no prompt");
        assert_eq!(t.subtitles.len(), 1, "{warnings:?}");
        assert_eq!(t.subtitles[0].text, "Good morning!");
        assert_eq!(t.subtitles[0].start_ms, 100);
    }
}

