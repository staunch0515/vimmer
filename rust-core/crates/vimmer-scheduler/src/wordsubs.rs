//! Word-by-word subtitles: their settings ([`WordSubtitleConfig`]) and the recognizer helpers
//! `crate::recognize` drives when `measure` recognizes speech (the render's batches of
//! same-language clips joined with silence, one whisper call each, the voice-over's trimmed copy,
//! the time budget). The rules themselves (which speech gets cues, on-screen detection, line
//! building, holds and joins, matching cues to speech) are pure code in
//! [`vimmer_dsl::subtitles_auto`], run by `resolve`.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use vimmer_dsl::subtitles_auto::{self as auto, SpeechSource};
use vimmer_dsl::VideoTimeline;
use vimmer_media::{
    AudioProbe, Limits, MediaError, RecognizedToken, TranscribeRequest, Transcriber, WhisperCli,
};

use crate::control::RenderContext;
use crate::narrate::fnv1a;
use crate::run::{SchedulerConfig, SchedulerError};

pub use vimmer_dsl::subtitles_auto::{
    join_scripts, recorded_scenes, script_of, AutoSubtitles, SourceKind as ClipKind,
};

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

/// A speech clip on the global timeline, with the file it is recognized from (a
/// [`SpeechSource`] with its audio found).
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
        no_context: false,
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

/// The text whisper heard, for speech without a script: its tokens joined, trimmed.
pub fn recognized_text(tokens: &[RecognizedToken]) -> String {
    let joined: String = tokens.iter().map(|t| t.text.as_str()).collect();
    joined.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn timeout_grows_with_the_audio() {
        assert_eq!(recognition_timeout(0), Duration::from_secs(180));
        assert_eq!(recognition_timeout(28_000), Duration::from_secs(180 + 840));
    }
}
