//! Derived subtitles (`docs/P1-时间解析设计.md` B.5; P1 step 11): subtitle cues made from the
//! speech of a timeline, and word timing for the cues the user wrote. Pure: the recognized words
//! arrive in [`Measurements::words`], gathered by `vimmer-scheduler`'s `measure`; this module is
//! stage 6 of [`crate::resolve::resolve`] ([`derive`]), so the editor's preview and the render
//! get the same cues from the same code.
//!
//! What moved here from `vimmer-scheduler/src/wordsubs.rs` (unchanged rules, same tests):
//!
//! - which speech is subtitled: synthesized narration, recordings that are a scene's own audio,
//!   the voice-over track's clips, the heard sound of video clips ([`SpeechSource`]); under
//!   `settings.subtitles.auto` `off | on | all` ([`AutoSubtitles`]), `on` leaving out narration
//!   already on screen as text ([`narration_on_screen`]);
//! - matching hand-written cues to the speech they show ([`assign_cues`]) and giving them word
//!   timing ([`merge_clip_words`]);
//! - cutting generated lines ([`line_breaks`]), how long they stay up and when two lines join
//!   ([`cues_from_words`]).
//!
//! New in step 11:
//!
//! - every generated cue carries a marker ([`AutoCue`]: from what, which scene, a digest of its
//!   inputs, [`source_key`]). A cue with a marker whose key is still current is kept as saved;
//!   with a stale key it is replaced; a cue without a marker is the user's and is never replaced;
//!   a scene (or voice-over clip) with `auto_subtitles: false` gets no derived cues;
//! - speech without a script (a clip's sound, a recording without text) is cut into lines at the
//!   recognizer's token boundaries and pauses ([`line_breaks_unscripted`]), so a word is never
//!   split across two lines;
//! - a source that would get cues but is not recognized yet is reported (`subtitles.pending`)
//!   instead of showing placeholder cues.

use std::collections::BTreeSet;

use crate::layer::{FitTime, LayerContent};
use crate::model::{AutoCue, AutoFrom, Scene, SubtitleCue, VideoTimeline, WordTiming};
use crate::resolve::{will_be_narrated, ClipFit, Issue, Measurements, Severity, Word};
use crate::settings::{AutoSubtitlesSetting, Settings};
use crate::units::{is_cjk, split_units};
use crate::validation::{validate, ValidationError};

/// How long a generated line stays up after its last word, unless the next line comes sooner.
pub const LINE_HOLD_MS: u64 = 600;
/// Gaps shorter than this between two generated lines are closed, so the band does not blink.
pub const LINE_JOIN_MS: u64 = 1_000;

/// A gap between two recognized tokens at least this long is a pause between phrases, where a
/// line of unscripted speech may break ([`line_breaks_unscripted`]).
pub const PHRASE_PAUSE_MS: u64 = 100;

/// Version of [`source_key`]: bumped when what goes into a derived cue changes, so saved cues
/// are made again.
const KEY_VERSION: u32 = 1;

// ---------------------------------------------------------------------------------------------
// Policy
// ---------------------------------------------------------------------------------------------

/// Which speech gets generated subtitle cues (only where no cue covers the speech; cues already
/// in the timeline are never removed and always get word timing).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AutoSubtitles {
    /// None.
    #[default]
    Off,
    /// Only narration that is not already on screen as text: a scene whose scene text or text
    /// layers show the whole narration gets no cue, so the sentence is not shown twice.
    On,
    /// Every narrated scene, even when the narration is on screen (captions for accessibility).
    All,
}

impl AutoSubtitles {
    /// Whether cues may be generated for `source` (before a scene's `auto_subtitles: false`).
    pub fn generates(self, source: &SpeechSource) -> bool {
        match self {
            AutoSubtitles::Off => false,
            AutoSubtitles::On => !source.on_screen,
            AutoSubtitles::All => true,
        }
    }

    pub fn from_setting(setting: AutoSubtitlesSetting) -> Self {
        match setting {
            AutoSubtitlesSetting::Off => AutoSubtitles::Off,
            AutoSubtitlesSetting::On => AutoSubtitles::On,
            AutoSubtitlesSetting::All => AutoSubtitles::All,
        }
    }
}

/// The subtitle settings `resolve` follows: `settings.subtitles` with its defaults. A render
/// writes its effective choices (CLI flags over the timeline) into the timeline it resolves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtitlePolicy {
    /// `word_timing` (default on): recognize speech at all. Off: no word timing, no derived cues.
    pub word_timing: bool,
    pub auto: AutoSubtitles,
    /// Recognition language (`None`: guessed from each script; `auto`: detected by whisper).
    pub language: Option<String>,
}

impl SubtitlePolicy {
    pub fn of(settings: Option<&Settings>) -> Self {
        let subs = settings.and_then(|s| s.subtitles.as_ref());
        Self {
            word_timing: subs.and_then(|s| s.word_timing).unwrap_or(true),
            auto: subs
                .and_then(|s| s.auto)
                .map(AutoSubtitles::from_setting)
                .unwrap_or_default(),
            language: subs
                .and_then(|s| s.language.clone())
                .filter(|l| !l.trim().is_empty()),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Speech sources
// ---------------------------------------------------------------------------------------------

/// Where a source's speech comes from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum SourceKind {
    /// Synthesized narration (`generated/tts/`).
    #[default]
    Narration,
    /// A recording that is a scene's own audio (`scene.audio` under a `recordings/` folder).
    Recording,
    /// A clip of the voice-over track, by id.
    Voiceover(String),
    /// The own sound of a video clip that is heard (`volume` above 0): speech in outside
    /// footage. It has no script, so the recognized text is shown.
    ClipSound,
}

/// How a video clip's own sound plays in its scene: source ms `[trim_start_ms, trim_start_ms +
/// source_ms)` at `speed`, one pass `pass_ms` long, repeated over `span_ms` when looped.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipMap {
    pub trim_start_ms: u64,
    pub source_ms: u64,
    pub speed: f64,
    pub pass_ms: u64,
    pub span_ms: u64,
    pub looped: bool,
}

impl ClipMap {
    /// The map of a planned clip ([`ClipFit`]) at `fps`.
    pub fn of(fit: &ClipFit, fps: u32) -> Self {
        let ms = |frames: u64| (frames * 1000 + u64::from(fps) / 2) / u64::from(fps.max(1));
        Self {
            trim_start_ms: fit.trim_start_ms,
            source_ms: fit.source_ms,
            speed: fit.speed,
            pass_ms: ms(fit.play_frames),
            span_ms: ms(fit.span_frames),
            looped: fit.fit_time == FitTime::Loop,
        }
    }

    /// Words of the whole source file (ms from its start) as heard in the clip (ms from the
    /// clip's first frame): those spoken in the used part, at the clip's speed, once per pass.
    pub fn place(&self, words: &[Word]) -> Vec<Word> {
        let speed = if self.speed > 0.0 { self.speed } else { 1.0 };
        let end = self.trim_start_ms.saturating_add(self.source_ms);
        let at = |ms: u64| ((ms.saturating_sub(self.trim_start_ms)) as f64 / speed).round() as u64;
        let mut out = Vec::new();
        let mut offset = 0u64;
        loop {
            for w in words {
                if w.start_ms < self.trim_start_ms || w.start_ms >= end {
                    continue;
                }
                out.push(Word {
                    text: w.text.clone(),
                    start_ms: offset + at(w.start_ms),
                    end_ms: offset + at(w.end_ms.min(end)).max(at(w.start_ms)),
                    joined: w.joined,
                });
            }
            if !self.looped || self.pass_ms == 0 {
                break;
            }
            offset += self.pass_ms;
            if offset >= self.span_ms {
                break;
            }
        }
        out
    }
}

/// A piece of speech on the global timeline that subtitles may show.
#[derive(Debug, Clone, PartialEq)]
pub struct SpeechSource {
    pub scene_index: usize,
    /// The script the speech says. Empty for speech without a script (a clip's sound, a
    /// recording of a scene without text): what was recognized is shown.
    pub text: String,
    /// Where the speech starts, in ms from the video start.
    pub start_ms: u64,
    /// The latest a cue for this speech may end: the end of its scene (a voice-over clip: its own
    /// end, or the end of the video; a clip's sound: the end of the clip in its scene).
    pub scene_end_ms: u64,
    /// The whole narration is shown as text while it plays (see [`narration_on_screen`]).
    pub on_screen: bool,
    pub kind: SourceKind,
    /// Its key in [`Measurements::words`] / [`Measurements::speech_sources`].
    pub key: String,
    /// The audio it is recognized from, as the timeline names it: the narration or recording
    /// file, the voice-over clip's file, the video clip's `src`.
    pub audio: String,
    /// Voice-over: the part of the file that is heard, `(trim_start_ms, played_ms)`.
    pub cut: Option<(u64, u64)>,
    /// A clip's sound: how the file's time maps onto the clip's.
    pub clip: Option<ClipMap>,
}

impl SpeechSource {
    /// A source at `start_ms..scene_end_ms` of scene `scene_index` (tests, the old render path).
    pub fn at(scene_index: usize, start_ms: u64, scene_end_ms: u64) -> Self {
        Self {
            scene_index,
            text: String::new(),
            start_ms,
            scene_end_ms,
            on_screen: false,
            kind: SourceKind::Narration,
            key: String::new(),
            audio: String::new(),
            cut: None,
            clip: None,
        }
    }

    /// How messages name the source: its scene, or the voice-over clip.
    pub fn who(&self, timeline: &VideoTimeline) -> String {
        match &self.kind {
            SourceKind::Voiceover(id) => format!("voice-over clip `{id}`"),
            _ => format!("scene `{}`", timeline.scenes[self.scene_index].id),
        }
    }

    /// No script: the recognized text is shown, cut at token boundaries and pauses.
    pub fn unscripted(&self) -> bool {
        self.text.trim().is_empty()
    }

    /// The marker's `from`.
    pub fn from(&self) -> AutoFrom {
        match self.kind {
            SourceKind::Narration | SourceKind::Recording => AutoFrom::Narration,
            SourceKind::Voiceover(_) => AutoFrom::Voiceover,
            SourceKind::ClipSound => AutoFrom::Clip,
        }
    }

    /// The marker's `scene`: the scene id, or the voice-over clip's id.
    pub fn owner(&self, timeline: &VideoTimeline) -> String {
        match &self.kind {
            SourceKind::Voiceover(id) => id.clone(),
            _ => timeline.scenes[self.scene_index].id.clone(),
        }
    }
}

/// Key of a recording's speech in [`Measurements`].
pub fn recording_key(scene_id: &str) -> String {
    format!("recording:{scene_id}")
}

/// Key of a voice-over clip's speech in [`Measurements`].
pub fn voiceover_key(clip_id: &str) -> String {
    format!("voiceover:{clip_id}")
}

/// Key of a video file's own sound in [`Measurements`] (shared by every use of the file).
pub fn clip_key(src: &str) -> String {
    format!("clip:{src}")
}

/// True for a recording made in the editor (or put next to them): a file in a `recordings`
/// folder. Only these count as speech among scene audio files, so a scene whose audio is music or
/// a sound gets no subtitles from it.
pub fn is_recording_path(path: &str) -> bool {
    path.split(['/', '\\']).rev().skip(1).any(|part| part == "recordings")
}

/// Scenes whose own audio is a recording, by index. The render reads them before assets are
/// staged (staging renames the files).
pub fn recorded_scenes(timeline: &VideoTimeline) -> Vec<usize> {
    timeline
        .scenes
        .iter()
        .enumerate()
        .filter(|(_, s)| s.audio.as_ref().is_some_and(|a| is_recording_path(&a.source)))
        .map(|(i, _)| i)
        .collect()
}

/// What a speaker reads in a scene: its spoken line (台词) when set, else its text (whether or
/// not narration is on). Empty when the scene has neither.
pub fn script_of(scene: &Scene) -> &str {
    scene
        .narration
        .as_ref()
        .and_then(|n| n.spoken_line())
        .or(scene.text.as_deref().filter(|t| !t.trim().is_empty()))
        .unwrap_or("")
        .trim()
}

/// Joins scripts in order: a space between them, nothing between two CJK characters.
pub fn join_scripts<'a>(scripts: impl IntoIterator<Item = &'a str>) -> String {
    let mut out = String::new();
    for s in scripts.into_iter().map(str::trim).filter(|s| !s.is_empty()) {
        let cjk = |c: Option<char>| c.is_some_and(is_cjk);
        if !out.is_empty() && !(cjk(out.chars().last()) && cjk(s.chars().next())) {
            out.push(' ');
        }
        out.push_str(s);
    }
    out
}

/// Frame-rounded ms of a scene boundary or a clip start, as the renderer places them.
pub fn frame_ms(timeline: &VideoTimeline, frame: u64) -> u64 {
    crate::clip_plan::frames_to_ms(frame, timeline.fps)
}

/// The end of scene `i` as cues must respect it: the frame-rounded end, and never past the sum of
/// `duration_ms` (what validation measures).
pub fn scene_end(timeline: &VideoTimeline, starts: &[u32], i: usize) -> u64 {
    let ms_end: u64 = timeline.scenes[..=i].iter().map(|s| s.duration_ms).sum();
    frame_ms(
        timeline,
        u64::from(starts[i] + timeline.scenes[i].duration_frames(timeline.fps)),
    )
    .min(ms_end)
}

/// Synthesized narration: scenes with `narration` whose audio is the generated file.
pub fn narration_sources(timeline: &VideoTimeline) -> Vec<SpeechSource> {
    let starts = timeline.scene_start_frames();
    timeline
        .scenes
        .iter()
        .enumerate()
        .filter_map(|(i, scene)| {
            let audio = scene.audio.as_ref()?;
            if !audio.source.starts_with("generated/tts/") {
                return None;
            }
            // What the clip says: the spoken line when set, else the scene text.
            let text = scene.spoken_text()?.to_string();
            Some(SpeechSource {
                scene_index: i,
                on_screen: narration_on_screen(scene, &text, audio.offset_ms),
                text,
                start_ms: frame_ms(timeline, u64::from(starts[i])) + audio.offset_ms,
                // Validation measures the timeline as the sum of `duration_ms`, which can be a
                // few ms shorter than the frame-rounded end, so cues must stay inside both.
                scene_end_ms: scene_end(timeline, &starts, i),
                kind: SourceKind::Narration,
                key: audio.source.clone(),
                audio: audio.source.clone(),
                cut: None,
                clip: None,
            })
        })
        .collect()
}

/// Recordings that are scene audio (`recorded`: their scene indices): the scene's script, or
/// none (the recognized text is then used). Cues stay inside the scene, where the recording is
/// cut.
pub fn recording_sources(timeline: &VideoTimeline, recorded: &[usize]) -> Vec<SpeechSource> {
    let starts = timeline.scene_start_frames();
    recorded
        .iter()
        .filter_map(|&i| {
            let scene = timeline.scenes.get(i)?;
            let audio = scene.audio.as_ref()?;
            let text = script_of(scene).to_string();
            Some(SpeechSource {
                scene_index: i,
                on_screen: !text.is_empty() && narration_on_screen(scene, &text, audio.offset_ms),
                text,
                start_ms: frame_ms(timeline, u64::from(starts[i])) + audio.offset_ms,
                scene_end_ms: scene_end(timeline, &starts, i),
                kind: SourceKind::Recording,
                key: recording_key(&scene.id),
                audio: audio.source.clone(),
                cut: None,
                clip: None,
            })
        })
        .collect()
}

/// The voice-over track's clips whose file length is known (`file_ms` by the clip's file). Each
/// speaks the scripts of the scenes it plays over, joined in order; cues stay inside the clip and
/// the video.
pub fn voiceover_sources(
    timeline: &VideoTimeline,
    file_ms: &dyn Fn(&str) -> Option<u64>,
) -> Vec<SpeechSource> {
    let mut out = Vec::new();
    if timeline.voiceover.is_empty() {
        return out;
    }
    let starts = timeline.scene_start_frames();
    let total = timeline.total_duration_ms();
    for clip in &timeline.voiceover {
        let Some(ms) = file_ms(&clip.source) else {
            continue;
        };
        let played = clip.played_ms(ms);
        let fps = u64::from(timeline.fps);
        let start = frame_ms(timeline, (clip.start_ms * fps + 500) / 1000);
        if played == 0 || start >= total {
            continue;
        }
        let end = (start + played).min(total);
        let covered = scenes_between(timeline, &starts, start, end);
        let text = join_scripts(covered.iter().map(|&i| script_of(&timeline.scenes[i])));
        let on_screen = !text.is_empty()
            && covered.iter().all(|&i| {
                let scene = &timeline.scenes[i];
                let s = script_of(scene);
                s.is_empty() || narration_on_screen(scene, s, 0)
            });
        out.push(SpeechSource {
            scene_index: covered
                .first()
                .copied()
                .unwrap_or(timeline.scenes.len() - 1),
            text,
            start_ms: start,
            scene_end_ms: end,
            on_screen,
            kind: SourceKind::Voiceover(clip.id.clone()),
            key: voiceover_key(&clip.id),
            audio: clip.source.clone(),
            cut: Some((clip.trim_start_ms, played)),
            clip: None,
        });
    }
    out
}

/// Scenes whose time overlaps [start, end), in order.
pub fn scenes_between(timeline: &VideoTimeline, starts: &[u32], start: u64, end: u64) -> Vec<usize> {
    (0..timeline.scenes.len())
        .filter(|&i| {
            let from = frame_ms(timeline, u64::from(starts[i]));
            from < end && scene_end(timeline, starts, i) > start
        })
        .collect()
}

/// A video clip whose own sound is heard, in its scene's frames `[from_frame, to_frame)`.
#[derive(Debug, Clone, PartialEq)]
pub struct HeardClip {
    pub scene: usize,
    pub from_frame: u64,
    pub to_frame: u64,
    /// The video file (`src`), or for the old render path the clip's prepared sound file.
    pub audio: String,
    pub clip: Option<ClipMap>,
}

/// The heard clips of a resolved timeline, from its clip plans: per scene, the background then
/// the video layers (the render's order, `crate::clip_occurrences`).
pub fn heard_clips(
    timeline: &VideoTimeline,
    backgrounds: &[Option<ClipFit>],
    layers: &[Vec<ClipFit>],
) -> Vec<HeardClip> {
    let mut out = Vec::new();
    for (i, (bg, ls)) in backgrounds.iter().zip(layers).enumerate() {
        for fit in bg.iter().chain(ls) {
            if fit.heard {
                out.push(HeardClip {
                    scene: i,
                    from_frame: fit.from_frame,
                    to_frame: fit.to_frame,
                    audio: fit.src.clone(),
                    clip: Some(ClipMap::of(fit, timeline.fps)),
                });
            }
        }
    }
    out
}

/// The sounds of video clips as speech to subtitle: one source per sound, without a script (the
/// recognized text is shown), from the sound's first frame to the end of its clip or scene.
/// Left out, because their speech is already subtitled from another source or would overlap it:
/// scenes with their own audio (narration or a file, or narration still to be synthesized), and
/// every clip when the timeline has a voice-over track.
pub fn clip_sound_sources(timeline: &VideoTimeline, sounds: &[HeardClip]) -> Vec<SpeechSource> {
    if !timeline.voiceover.is_empty() {
        return Vec::new();
    }
    let starts = timeline.scene_start_frames();
    let mut out: Vec<SpeechSource> = sounds
        .iter()
        .filter(|s| {
            timeline
                .scenes
                .get(s.scene)
                .is_some_and(|scene| scene.audio.is_none() && !will_be_narrated(scene))
        })
        .filter_map(|s| {
            let first = u64::from(starts[s.scene]);
            let start_ms = frame_ms(timeline, first + s.from_frame);
            let end_ms = frame_ms(timeline, first + s.to_frame)
                .min(scene_end(timeline, &starts, s.scene));
            (end_ms > start_ms).then(|| SpeechSource {
                scene_index: s.scene,
                text: String::new(),
                start_ms,
                scene_end_ms: end_ms,
                on_screen: false,
                kind: SourceKind::ClipSound,
                key: clip_key(&s.audio),
                audio: s.audio.clone(),
                cut: None,
                clip: s.clip.clone(),
            })
        })
        .collect();
    // Two sounds at once (a background clip and a picture-in-picture) would give overlapping
    // cues: the earlier one keeps the time, a sound that starts before it ends is left out.
    out.sort_by_key(|c| c.start_ms);
    let mut end = 0;
    out.retain(|c| {
        let keep = c.start_ms >= end;
        if keep {
            end = c.scene_end_ms;
        }
        keep
    });
    out
}

/// Text for comparing what is said with what is shown: letters and digits only, lowercased,
/// full-width forms folded to ASCII (`ＡＢＣ１` → `abc1`). Case, punctuation (ASCII or CJK),
/// whitespace and character width therefore never decide whether two texts match.
pub fn visible_key(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            _ => c,
        })
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The text a scene shows while its narration plays, in drawing order: text layers under the
/// scene text, the scene text, text layers over it. A layer counts when it is on screen at any
/// time from `from_ms` (scene-relative, where the narration starts) to the scene end.
fn visible_texts(scene: &Scene, from_ms: u64) -> Vec<&str> {
    let layer_texts = |above: bool| {
        scene
            .layers
            .iter()
            .filter(move |l| {
                (l.z >= 0) == above
                    && l.opacity > 0.0
                    && l.start_ms < scene.duration_ms
                    && l.end_ms_in(scene.duration_ms) > from_ms
            })
            .flat_map(|l| match &l.content {
                LayerContent::Text(t) => vec![t.text.as_str()],
                LayerContent::LowerThird(lt) => std::iter::once(lt.title.as_str())
                    .chain(lt.subtitle.as_deref())
                    .collect(),
                _ => vec![],
            })
    };
    let mut texts: Vec<&str> = layer_texts(false).collect();
    texts.extend(scene.text.as_deref());
    texts.extend(layer_texts(true));
    texts
}

/// Whether the whole narration `spoken` (starting `offset_ms` into the scene) is already on
/// screen as text: its [`visible_key`] is part of the scene's visible text, read in drawing
/// order. Narration that only partly appears (a longer sentence under a short headline) is not.
pub fn narration_on_screen(scene: &Scene, spoken: &str, offset_ms: u64) -> bool {
    let shown: String = visible_texts(scene, offset_ms)
        .into_iter()
        .map(visible_key)
        .collect();
    shown.contains(&visible_key(spoken))
}

/// Whether a narration source is worth recognizing for text paging: its scene shows its text in
/// pages and the narration speaks that same text.
/// Whether `source` is the narration of a scene with layers that start on its words
/// ([`crate::cue_timing`]): those words are recognized like a paged scene's.
pub fn cues_follow(timeline: &VideoTimeline, source: &SpeechSource) -> bool {
    source.kind == SourceKind::Narration && timeline.scenes[source.scene_index].layers.iter().any(|l| l.cue.is_some())
}

pub fn pages_follow(timeline: &VideoTimeline, source: &SpeechSource) -> bool {
    let scene = &timeline.scenes[source.scene_index];
    source.kind == SourceKind::Narration
        && scene.text.as_deref() == Some(source.text.as_str())
        && scene
            .text_page_texts(timeline.brand.as_ref(), timeline.resolution)
            .len()
            > 1
}

// ---------------------------------------------------------------------------------------------
// Word timing of existing cues
// ---------------------------------------------------------------------------------------------

/// Whether a cue's words still spell its text, ignoring whitespace. Same rule as `wordsMatchText`
/// in remotion-renderer/src/subtitles/words.ts, which draws a failing cue as one plain line.
pub fn words_match_text(text: &str, words: &[WordTiming]) -> bool {
    let squash = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    squash(&words.iter().map(|w| w.text.as_str()).collect::<String>()) == squash(text)
}

/// Clears the words of cues whose text was changed after the words were timed (an edited JSON),
/// so they are timed again like a cue that never had words.
pub fn drop_stale_words(subtitles: &mut [SubtitleCue], warnings: &mut Vec<String>) {
    for (i, cue) in subtitles.iter_mut().enumerate() {
        if !cue.words.is_empty() && !words_match_text(&cue.text, &cue.words) {
            cue.words.clear();
            warnings.push(stale_words_warning(i));
        }
    }
}

fn stale_words_warning(index: usize) -> String {
    format!(
        "subtitle {}: its words no longer match its text; timing it again",
        index + 1
    )
}

/// Whether a source's scene has a subtitle cue without words that overlaps it.
pub fn has_cue_to_fill(subtitles: &[SubtitleCue], source: &SpeechSource) -> bool {
    subtitles.iter().any(|c| {
        c.words.is_empty() && c.start_ms < source.scene_end_ms && c.end_ms > source.start_ms
    })
}

/// The sources worth recognizing: those cues may be generated for, and those with a cue to
/// fill. Skipping the others saves a whisper call each.
pub fn clips_to_time(
    subtitles: &[SubtitleCue],
    sources: Vec<SpeechSource>,
    auto_subtitles: AutoSubtitles,
) -> Vec<SpeechSource> {
    sources_to_time(subtitles, sources, &|s| auto_subtitles.generates(s))
}

/// [`clips_to_time`] with the generation rule given (the policy and the opt-outs).
pub fn sources_to_time(
    subtitles: &[SubtitleCue],
    sources: Vec<SpeechSource>,
    generates: &dyn Fn(&SpeechSource) -> bool,
) -> Vec<SpeechSource> {
    sources
        .into_iter()
        .filter(|s| generates(s) || has_cue_to_fill(subtitles, s))
        .collect()
}

/// The span of the timeline a source's words may be shown in: from the source start to the end
/// of its scene, or of its last word when that is later. `None` without words.
fn clip_window(source: &SpeechSource, words: &[Word]) -> Option<(u64, u64)> {
    let clip_end = words.last()?.end_ms.max(source.start_ms);
    Some((source.start_ms, source.scene_end_ms.max(clip_end)))
}

/// Picks, for every cue without words, the source to time it from: among the sources whose window
/// it overlaps, the one whose speech contains the largest share of the cue's text (in order),
/// then the one it overlaps longest, then the earliest. A cue imported from an SRT that starts a
/// little before a scene ends but carries the next scene's text therefore goes to the next
/// scene's source instead of being squeezed into the first one. `None` for cues with words or
/// outside every source.
pub fn assign_cues(
    subtitles: &[SubtitleCue],
    sources: &[SpeechSource],
    source_words: &[Option<Vec<Word>>],
) -> Vec<Option<usize>> {
    let script_keys: Vec<Option<Vec<String>>> = source_words
        .iter()
        .map(|w| {
            w.as_ref()
                .map(|w| w.iter().map(|x| unit_key(&x.text)).collect())
        })
        .collect();
    subtitles
        .iter()
        .map(|cue| {
            if !cue.words.is_empty() {
                return None;
            }
            let candidates: Vec<(usize, u64)> = sources
                .iter()
                .enumerate()
                .filter_map(|(k, source)| {
                    let (start, end) = clip_window(source, source_words[k].as_deref()?)?;
                    let overlap = cue.end_ms.min(end).saturating_sub(cue.start_ms.max(start));
                    (overlap > 0).then_some((k, overlap))
                })
                .collect();
            if candidates.len() < 2 {
                return candidates.first().map(|&(k, _)| k);
            }
            let cue_keys: Vec<String> = split_units(&cue.text)
                .iter()
                .map(|u| unit_key(u))
                .filter(|k| !k.is_empty())
                .collect();
            candidates
                .into_iter()
                .max_by_key(|&(k, overlap)| {
                    let script = script_keys[k].as_deref().unwrap_or_default();
                    (
                        common_units(&cue_keys, script),
                        overlap,
                        std::cmp::Reverse(k),
                    )
                })
                .map(|(k, _)| k)
        })
        .collect()
}

/// How many of `a` appear in `b` in the same order (longest common subsequence).
fn common_units(a: &[String], b: &[String]) -> usize {
    let mut row = vec![0usize; b.len() + 1];
    for x in a {
        let mut diag = 0;
        for (j, y) in b.iter().enumerate() {
            let up = row[j + 1];
            row[j + 1] = if x == y { diag + 1 } else { up.max(row[j]) };
            diag = up;
        }
    }
    row[b.len()]
}

/// Puts a source's aligned words (absolute times) into the subtitle track. Cues overlapping the
/// source that have no words and that `claims` (see [`assign_cues`]) get the words of their own
/// text; with no overlapping cues at all, new cues are made from the words (cut by
/// [`line_breaks_unscripted`] for speech without a script, else [`line_breaks`]). Cues that
/// already carry words are left alone, and so is a cue whose words would mostly be zero-length
/// (most of its text is not in this speech): it stays plain rather than showing a line that
/// never lights up. Returns false when existing cues could not be matched to the speech.
pub fn merge_clip_words(
    subtitles: &mut Vec<SubtitleCue>,
    source: &SpeechSource,
    words: &[Word],
    max_cols: usize,
    generate: bool,
    claims: &dyn Fn(usize) -> bool,
) -> bool {
    let Some((window_start, window_end)) = clip_window(source, words) else {
        return true;
    };
    let overlapping: Vec<usize> = subtitles
        .iter()
        .enumerate()
        .filter(|(_, c)| c.start_ms < window_end && c.end_ms > window_start)
        .map(|(i, _)| i)
        .collect();

    if overlapping.is_empty() {
        if !generate {
            return true;
        }
        // The next cue after this source bounds how long generated lines may stay up.
        let limit = subtitles
            .iter()
            .map(|c| c.start_ms)
            .filter(|&s| s >= source.start_ms)
            .min()
            .unwrap_or(u64::MAX)
            .min(window_end);
        subtitles.extend(cues_from_words_with(
            words,
            max_cols,
            limit,
            source.unscripted(),
        ));
        return true;
    }

    let targets: Vec<usize> = overlapping
        .into_iter()
        .filter(|&i| subtitles[i].words.is_empty() && claims(i))
        .collect();
    if targets.is_empty() {
        return true;
    }
    // The cues split the speech into lines: match their units, in order, to the source's.
    let script_keys: Vec<String> = words.iter().map(|w| unit_key(&w.text)).collect();
    let mut cue_units: Vec<Vec<String>> = Vec::new();
    for &i in &targets {
        cue_units.push(split_units(&subtitles[i].text));
    }
    let cue_keys: Vec<String> = cue_units.iter().flatten().map(|u| unit_key(u)).collect();
    let Some(mapping) = map_units(&cue_keys, &script_keys) else {
        return false;
    };

    let mut next = 0;
    for (k, &i) in targets.iter().enumerate() {
        let cue = &mut subtitles[i];
        let mut floor = cue.start_ms;
        let mut timed = Vec::with_capacity(cue_units[k].len());
        for unit in &cue_units[k] {
            let (s, e) = match mapping[next] {
                Some(j) => (words[j].start_ms, words[j].end_ms),
                None => (floor, floor),
            };
            next += 1;
            let start = s.clamp(floor, cue.end_ms);
            let end = e.clamp(start, cue.end_ms);
            floor = end;
            timed.push(WordTiming {
                text: unit.clone(),
                start_ms: start,
                end_ms: end,
            });
        }
        let zero = timed.iter().filter(|w| w.start_ms == w.end_ms).count();
        if zero * 2 > timed.len() {
            continue;
        }
        cue.words = timed;
    }
    true
}

fn unit_key(unit: &str) -> String {
    unit.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Maps cue units onto speech units by exact key, in order (a monotone greedy walk with a
/// small lookahead). `None` when fewer than half of the cue units are found.
fn map_units(cue_keys: &[String], script_keys: &[String]) -> Option<Vec<Option<usize>>> {
    const LOOKAHEAD: usize = 8;
    let mut out = Vec::with_capacity(cue_keys.len());
    let mut j = 0;
    let mut found = 0;
    for key in cue_keys {
        let hit = (j..script_keys.len().min(j + LOOKAHEAD)).find(|&k| &script_keys[k] == key);
        match hit {
            Some(k) => {
                out.push(Some(k));
                found += 1;
                j = k + 1;
            }
            None => out.push(None),
        }
    }
    (found * 2 >= cue_keys.len()).then_some(out)
}

// ---------------------------------------------------------------------------------------------
// Lines
// ---------------------------------------------------------------------------------------------

/// Display width: CJK characters count double.
pub fn width(text: &str) -> usize {
    text.trim()
        .chars()
        .map(|c| {
            if is_cjk(c)
                || ('\u{3000}'..='\u{303F}').contains(&c)
                || ('\u{FF00}'..='\u{FFEF}').contains(&c)
            {
                2
            } else {
                1
            }
        })
        .sum()
}

fn ends_sentence(text: &str) -> bool {
    text.trim_end()
        .ends_with(['。', '！', '？', '.', '!', '?', '；', ';', '…'])
}

fn ends_clause(text: &str) -> bool {
    text.trim_end().ends_with([',', '，', '、', ':', '：'])
}

/// Columns of a generated line: 42 on a landscape frame, 28 on a portrait one.
pub fn max_cols(timeline: &VideoTimeline) -> usize {
    if timeline.resolution.width >= timeline.resolution.height {
        42
    } else {
        28
    }
}

/// Groups words into subtitle lines: a sentence end always closes a line, and a line longer than
/// `max_cols` is broken at its last comma when that is past a third of the line, else before the
/// word that overflows. For scripted speech, whose units are the script's words and characters.
pub fn line_breaks(words: &[Word], max_cols: usize) -> Vec<std::ops::Range<usize>> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut cols = 0;
    let mut last_comma: Option<usize> = None;
    let mut i = 0;
    while i < words.len() {
        let w = width(&words[i].text);
        if i > start && cols + w > max_cols {
            let cut = match last_comma {
                Some(c) if width_of(&words[start..=c]) * 3 >= max_cols => c + 1,
                _ => i,
            };
            lines.push(start..cut);
            start = cut;
            cols = width_of(&words[start..i]);
            last_comma = None;
            continue;
        }
        cols += w;
        if ends_sentence(&words[i].text) {
            lines.push(start..i + 1);
            start = i + 1;
            cols = 0;
            last_comma = None;
        } else if ends_clause(&words[i].text) {
            last_comma = Some(i);
        }
        i += 1;
    }
    if start < words.len() {
        lines.push(start..words.len());
    }
    lines
}

/// [`line_breaks`] for speech without a script (what the recognizer heard), where nothing but
/// the recognizer says where a word ends: a Chinese name like 富士山 is three units that must stay
/// on one line. A sentence end still closes a line. A line longer than `max_cols` is broken only
/// before a unit that starts a recognized token (never inside one, [`Word::joined`]), at the best
/// such place past a third of the line: after a clause mark (`，` `、` `,` `:`), else at the
/// longest pause between two units of at least [`PHRASE_PAUSE_MS`] (the speaker's phrasing),
/// else the latest (the fullest line). Only when no
/// token boundary is past that third, the last one before the overflow; with none at all (one
/// token wider than a line), before the unit that overflows, as [`line_breaks`] does.
pub fn line_breaks_unscripted(words: &[Word], max_cols: usize) -> Vec<std::ops::Range<usize>> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut cols = 0;
    let mut i = 0;
    while i < words.len() {
        let w = width(&words[i].text);
        if i > start && cols + w > max_cols {
            // Break before `c`, for c in (start, i]: allowed when `c` starts a token.
            let allowed: Vec<usize> = (start + 1..=i).filter(|&c| !words[c].joined).collect();
            let past_third: Vec<usize> = allowed
                .iter()
                .copied()
                .filter(|&c| width_of(&words[start..c]) * 3 >= max_cols)
                .collect();
            let score = |c: usize| {
                let clause = ends_clause(&words[c - 1].text);
                let pause = words[c].start_ms.saturating_sub(words[c - 1].end_ms);
                // Shorter gaps are the recognizer's jitter inside a phrase, not phrasing.
                let pause = if pause >= PHRASE_PAUSE_MS { pause } else { 0 };
                (clause, pause, c)
            };
            let cut = past_third
                .iter()
                .copied()
                .max_by_key(|&c| score(c))
                .or_else(|| allowed.last().copied())
                .unwrap_or(i);
            lines.push(start..cut);
            start = cut;
            cols = width_of(&words[start..i]);
            continue;
        }
        cols += w;
        if ends_sentence(&words[i].text) {
            lines.push(start..i + 1);
            start = i + 1;
            cols = 0;
        }
        i += 1;
    }
    if start < words.len() {
        lines.push(start..words.len());
    }
    lines
}

fn width_of(words: &[Word]) -> usize {
    words.iter().map(|w| width(&w.text)).sum()
}

/// Builds cues from aligned words (absolute times). A line shows from its first word until the
/// next line starts (when that is soon) or briefly after its last word, never past `limit`.
pub fn cues_from_words(words: &[Word], max_cols: usize, limit: u64) -> Vec<SubtitleCue> {
    cues_from_words_with(words, max_cols, limit, false)
}

/// [`cues_from_words`], cutting lines with [`line_breaks_unscripted`] when `unscripted`.
pub fn cues_from_words_with(
    words: &[Word],
    max_cols: usize,
    limit: u64,
    unscripted: bool,
) -> Vec<SubtitleCue> {
    let lines = if unscripted {
        line_breaks_unscripted(words, max_cols)
    } else {
        line_breaks(words, max_cols)
    };
    let mut cues = Vec::new();
    for (n, range) in lines.iter().enumerate() {
        let line = &words[range.clone()];
        let start = line[0].start_ms;
        let last_end = line.last().expect("lines are non-empty").end_ms;
        let next_start = lines.get(n + 1).map(|r| words[r.start].start_ms);
        let end = match next_start {
            Some(next) if next <= last_end + LINE_JOIN_MS => next,
            _ => last_end + LINE_HOLD_MS,
        }
        .min(limit)
        .max(last_end.min(limit));
        if end <= start {
            continue;
        }
        let count = line.len();
        let words: Vec<WordTiming> = line
            .iter()
            .enumerate()
            .map(|(k, w)| {
                let mut text = w.text.clone();
                if k == 0 {
                    text = text.trim_start().to_string();
                }
                if k + 1 == count {
                    text = text.trim_end().to_string();
                }
                WordTiming {
                    text,
                    start_ms: w.start_ms.clamp(start, end),
                    end_ms: w.end_ms.clamp(start, end),
                }
            })
            .collect();
        cues.push(SubtitleCue {
            start_ms: start,
            end_ms: end,
            text: words.iter().map(|w| w.text.as_str()).collect(),
            words,
            auto: None,
        });
    }
    cues
}

// ---------------------------------------------------------------------------------------------
// Markers
// ---------------------------------------------------------------------------------------------

fn fnv1a(s: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in s.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// The key of the cues derived from `source` ([`AutoCue::key`]): a digest of everything that
/// decides them — what kind of speech, whose, the audio's `content` fingerprint, the script,
/// where it plays (start and end in the video, the clip's cut, speed and looping, the voice-over
/// clip's cut), the line width and the recognition language. Equal inputs, equal key: the saved
/// cues are still what would be generated, so they are kept as they are.
pub fn source_key(
    timeline: &VideoTimeline,
    source: &SpeechSource,
    content: &str,
    policy: &SubtitlePolicy,
) -> String {
    let kind = match &source.kind {
        SourceKind::Narration => "narration",
        SourceKind::Recording => "recording",
        SourceKind::Voiceover(_) => "voiceover",
        SourceKind::ClipSound => "clip",
    };
    let clip = source
        .clip
        .as_ref()
        .map(|c| {
            format!(
                "{}+{}@{:016x}/{}/{}/{}",
                c.trim_start_ms,
                c.source_ms,
                c.speed.to_bits(),
                c.pass_ms,
                c.span_ms,
                c.looped
            )
        })
        .unwrap_or_default();
    let cut = source
        .cut
        .map(|(s, p)| format!("{s}+{p}"))
        .unwrap_or_default();
    let text = format!(
        "v{KEY_VERSION}\n{kind}\n{}\n{content}\n{}\n{}\n{}\n{}\n{:?}\n{clip}\n{cut}",
        source.owner(timeline),
        source.text,
        source.start_ms,
        source.scene_end_ms,
        max_cols(timeline),
        policy.language,
    );
    format!("{:016x}", fnv1a(&text))
}

/// A digest of a subtitle track as it is drawn (times, text, words; not the markers), for
/// comparing what the editor showed with what a render resolves.
pub fn subtitles_digest(subtitles: &[SubtitleCue]) -> String {
    let mut text = String::new();
    for c in subtitles {
        text.push_str(&format!("{}|{}|{}", c.start_ms, c.end_ms, c.text));
        for w in &c.words {
            text.push_str(&format!("|{}:{}:{}", w.start_ms, w.end_ms, w.text));
        }
        text.push('\n');
    }
    format!("{:016x}", fnv1a(&text))
}

// ---------------------------------------------------------------------------------------------
// The resolve stage
// ---------------------------------------------------------------------------------------------

/// What [`derive`] did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Derived {
    /// In the order the render reports them (codes `subtitles.*`, then `clip_speech.*`).
    pub issues: Vec<Issue>,
    /// Scenes (by index) with speech that would get derived cues once it is recognized.
    pub pending: BTreeSet<usize>,
    /// Derived cues in the result (kept or made now).
    pub derived: usize,
}

/// Whether a scene's (or a voice-over clip's) `auto_subtitles: false` turns derived cues off.
fn opted_out(timeline: &VideoTimeline, source: &SpeechSource) -> bool {
    match &source.kind {
        SourceKind::Voiceover(id) => timeline
            .voiceover
            .iter()
            .any(|c| &c.id == id && c.auto_subtitles == Some(false)),
        _ => timeline.scenes[source.scene_index].auto_subtitles == Some(false),
    }
}

/// The speech sources of a resolved timeline, in the render's two groups: narration, recordings
/// and the voice-over track first, then the heard sounds of video clips (subtitled after the
/// first group, so their cues give way to it). `recorded`: scene indices whose audio is a
/// recording. A voice-over clip whose file length is not in `m.audio_ms` is left out.
pub fn speech_sources(
    timeline: &VideoTimeline,
    recorded: &[usize],
    m: &Measurements,
    heard: &[HeardClip],
) -> (Vec<SpeechSource>, Vec<SpeechSource>) {
    let mut first = narration_sources(timeline);
    first.extend(recording_sources(timeline, recorded));
    first.extend(voiceover_sources(timeline, &|src| m.audio_ms.get(src).copied()));
    (first, clip_sound_sources(timeline, heard))
}

/// Scene indices whose audio is a recording, as `measure` reported them (a `recording:<id>` entry
/// in [`Measurements::speech_sources`]).
pub fn recorded_in(timeline: &VideoTimeline, m: &Measurements) -> Vec<usize> {
    timeline
        .scenes
        .iter()
        .enumerate()
        .filter(|(_, s)| s.audio.is_some() && m.speech_sources.contains_key(&recording_key(&s.id)))
        .map(|(i, _)| i)
        .collect()
}

/// Whether cues may be derived for `source`: the policy, and no opt-out on its scene or clip.
pub fn may_generate(timeline: &VideoTimeline, policy: &SubtitlePolicy, source: &SpeechSource) -> bool {
    policy.auto.generates(source) && !opted_out(timeline, source)
}

/// The sources a render recognizes, in the render's order and groups: per group, those cues may
/// be generated for or with a hand-written cue to fill (the first `n` of the first group, `n`
/// returned), then (first group only) the narration of paged scenes, for their page timing.
/// Cues generated for the first group count when choosing the second: call it with the first
/// group's result applied (`resolve` does), or with the subtitles as they are (`measure`, which
/// recognizes a little more than needed rather than less).
pub fn sources_to_recognize(
    timeline: &VideoTimeline,
    policy: &SubtitlePolicy,
    group: Vec<SpeechSource>,
    with_pages: bool,
) -> (Vec<SpeechSource>, usize) {
    let paged: Vec<SpeechSource> = if with_pages {
        group
            .iter()
            .filter(|s| pages_follow(timeline, s) || cues_follow(timeline, s))
            .cloned()
            .collect()
    } else {
        Vec::new()
    };
    let mut out = sources_to_time(&timeline.subtitles, group, &|s| {
        may_generate(timeline, policy, s)
    });
    let for_subtitles = out.len();
    for source in paged {
        if !out.iter().any(|c| c.scene_index == source.scene_index) {
            out.push(source);
        }
    }
    (out, for_subtitles)
}

/// The words of `source` in video time, from its measured words (relative to its audio): moved
/// to where it plays, and, for anything but synthesized narration, cut at the end of the source
/// (a recording at its scene's end, a voice-over clip at its own end and the video's, a clip's
/// sound at the end of the clip), since words after that are never heard.
pub fn placed_words(source: &SpeechSource, words: &[Word]) -> Vec<Word> {
    let mapped;
    let words = match &source.clip {
        Some(map) => {
            mapped = map.place(words);
            &mapped[..]
        }
        None => words,
    };
    let moved = words.iter().map(|w| Word {
        text: w.text.clone(),
        start_ms: w.start_ms + source.start_ms,
        end_ms: w.end_ms + source.start_ms,
        joined: w.joined,
    });
    match source.kind {
        SourceKind::Narration => moved.collect(),
        _ => moved
            .filter(|w| w.start_ms < source.scene_end_ms)
            .map(|w| Word {
                end_ms: w.end_ms.min(source.scene_end_ms),
                ..w
            })
            .collect(),
    }
}

fn issue(code: &str, severity: Severity, scene: Option<String>, estimated: bool, message: String) -> Issue {
    Issue {
        code: code.into(),
        severity,
        scene,
        estimated,
        message,
    }
}

fn join_errors(errors: &[ValidationError]) -> String {
    errors
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

/// Stage 6 of `resolve`: subtitles from speech, on the final scene times.
///
/// `timeline.subtitles` holds the user's cues (moved by beat sync), `saved` the derived cues the
/// file had (taken out before beat sync: they are in video time already), `user_index` the index
/// each user cue had in the file (for messages). `backgrounds` / `layers` are the clip plans
/// (stage 8), for the sounds of clips.
///
/// The rules, in the render's order (`vimmer-scheduler/src/wordsubs.rs` before step 11):
///
/// 1. word timing off (`settings.subtitles.word_timing: false`): nothing, and derived cues are
///    dropped (they need recognition);
/// 2. user cues whose words no longer spell their text lose them (`subtitles.stale_words`);
/// 3. saved derived cues are kept when their source still exists, may still get cues and their
///    [`AutoCue::key`] is the source's [`source_key`]; every other saved derived cue is dropped
///    (stale: made again below when the words are known);
/// 4. first group (narration, recordings, voice-over), then clip sounds: user cues without words
///    get the words of the speech they show; where no cue covers a source that may get cues, cues
///    are made from its words and marked; a source with no words yet is `subtitles.pending`;
/// 5. a result that does not validate falls back to the cues before the group (as the render did).
pub fn derive(
    timeline: &mut VideoTimeline,
    saved: Vec<SubtitleCue>,
    user_index: &[usize],
    backgrounds: &[Option<ClipFit>],
    layers: &[Vec<ClipFit>],
    m: &Measurements,
) -> Derived {
    let mut out = Derived::default();
    let policy = SubtitlePolicy::of(timeline.settings.as_ref());
    if !policy.word_timing {
        return out;
    }
    // 2. Stale words of user cues.
    for (k, cue) in timeline.subtitles.iter_mut().enumerate() {
        if !cue.words.is_empty() && !words_match_text(&cue.text, &cue.words) {
            cue.words.clear();
            let index = user_index.get(k).copied().unwrap_or(k);
            out.issues.push(issue(
                "subtitles.stale_words",
                Severity::Warning,
                None,
                false,
                stale_words_warning(index),
            ));
        }
    }

    let recorded = recorded_in(timeline, m);
    let heard = heard_clips(timeline, backgrounds, layers);
    let (first, clips) = speech_sources(timeline, &recorded, m, &heard);
    let max_cols = max_cols(timeline);
    let key_of = |tl: &VideoTimeline, s: &SpeechSource| {
        let content = m
            .speech_sources
            .get(&s.key)
            .map(|f| f.content.as_str())
            .unwrap_or("");
        source_key(tl, s, content, &policy)
    };

    // 3. Saved derived cues that are still current.
    let mut fresh_sources: BTreeSet<String> = BTreeSet::new();
    for cue in saved {
        let Some(marker) = &cue.auto else { continue };
        let current = first.iter().chain(&clips).find(|s| {
            s.from() == marker.from
                && s.owner(timeline) == marker.scene
                && may_generate(timeline, &policy, s)
                && key_of(timeline, s) == marker.key
        });
        if let Some(s) = current {
            fresh_sources.insert(s.key.clone());
            timeline.subtitles.push(cue);
        }
    }

    // Narration already on screen gets no cue under `on`: say so once.
    if policy.auto == AutoSubtitles::On {
        let shown: Vec<&str> = first
            .iter()
            .filter(|c| c.on_screen && !has_cue_to_fill(&timeline.subtitles, c))
            .map(|c| timeline.scenes[c.scene_index].id.as_str())
            .collect();
        if !shown.is_empty() {
            out.issues.push(issue(
                "subtitles.on_screen",
                Severity::Info,
                None,
                false,
                format!(
                    "auto-subtitles: no cues for {} narrated scene(s) whose narration is already on screen as text ({}); `--auto-subtitles all` subtitles them too",
                    shown.len(),
                    shown.join(", ")
                ),
            ));
        }
    }

    // Narration still to be synthesized (an estimate): its cues come once it is, and recognized.
    let starts = timeline.scene_start_frames();
    for (i, scene) in timeline.scenes.iter().enumerate() {
        if scene.audio.is_some() || !will_be_narrated(scene) || scene.auto_subtitles == Some(false) {
            continue;
        }
        let Some(text) = scene.spoken_text() else { continue };
        let probe = SpeechSource {
            on_screen: narration_on_screen(scene, text, 0),
            text: text.to_string(),
            ..SpeechSource::at(i, 0, 0)
        };
        let (from, to) = (frame_ms(timeline, u64::from(starts[i])), scene_end(timeline, &starts, i));
        let covered = timeline
            .subtitles
            .iter()
            .any(|c| c.start_ms < to && c.end_ms > from);
        if policy.auto.generates(&probe) && !covered {
            out.pending.insert(i);
        }
    }

    // 4. The two groups.
    let (to_time, for_subtitles) = sources_to_recognize(timeline, &policy, first, false);
    derive_group(
        timeline,
        &to_time[..for_subtitles],
        m,
        &policy,
        max_cols,
        &fresh_sources,
        &key_of,
        "subtitles",
        "word-by-word subtitles dropped, they did not validate",
        &mut out,
    );
    let (to_time, _) = sources_to_recognize(timeline, &policy, clips, false);
    derive_group(
        timeline,
        &to_time,
        m,
        &policy,
        max_cols,
        &fresh_sources,
        &key_of,
        "clip_speech",
        "subtitles for the speech in video clips dropped, they did not validate",
        &mut out,
    );
    if !fresh_sources.is_empty() {
        // Saved cues joined the track at its end.
        timeline.subtitles.sort_by_key(|c| c.start_ms);
    }
    out.derived = timeline.subtitles.iter().filter(|c| c.auto.is_some()).count();
    for &i in &out.pending {
        let id = timeline.scenes[i].id.clone();
        out.issues.push(issue(
            "subtitles.pending",
            Severity::Info,
            Some(id.clone()),
            true,
            format!("scene `{id}`: its subtitles are made once its speech is recognized"),
        ));
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn derive_group(
    timeline: &mut VideoTimeline,
    sources: &[SpeechSource],
    m: &Measurements,
    policy: &SubtitlePolicy,
    max_cols: usize,
    fresh: &BTreeSet<String>,
    key_of: &dyn Fn(&VideoTimeline, &SpeechSource) -> String,
    code: &str,
    dropped: &str,
    out: &mut Derived,
) {
    if sources.is_empty() {
        return;
    }
    let words: Vec<Option<Vec<Word>>> = sources
        .iter()
        .map(|s| m.words.get(&s.key).map(|w| placed_words(s, w)))
        .collect();
    let before = timeline.subtitles.clone();
    let valid_before = words.iter().any(Option::is_some) && validate(timeline).is_ok();
    // Each cue is timed from the one source whose speech its text matches best.
    let owners = assign_cues(&timeline.subtitles, sources, &words);
    for (k, source) in sources.iter().enumerate() {
        let generate = may_generate(timeline, policy, source);
        let Some(placed) = &words[k] else {
            let covered = timeline
                .subtitles
                .iter()
                .any(|c| c.start_ms < source.scene_end_ms && c.end_ms > source.start_ms);
            if generate && !covered && !fresh.contains(&source.key) {
                out.pending.insert(source.scene_index);
            }
            continue;
        };
        let who = source.who(timeline);
        if m.speech_sources.get(&source.key).is_some_and(|f| f.heard_nothing) {
            out.issues.push(issue(
                &format!("{code}.heard_nothing"),
                Severity::Warning,
                Some(timeline.scenes[source.scene_index].id.clone()),
                false,
                format!("{who}: speech recognition heard nothing; word timing is estimated from text length"),
            ));
        }
        let made_from = timeline.subtitles.len();
        let ok = merge_clip_words(
            &mut timeline.subtitles,
            source,
            placed,
            max_cols,
            generate,
            &|i| owners.get(i).copied().flatten() == Some(k),
        );
        if timeline.subtitles.len() > made_from {
            let marker = AutoCue {
                from: source.from(),
                scene: source.owner(timeline),
                key: key_of(timeline, source),
            };
            for cue in &mut timeline.subtitles[made_from..] {
                cue.auto = Some(marker.clone());
            }
        }
        if !ok {
            out.issues.push(issue(
                &format!("{code}.no_match"),
                Severity::Warning,
                Some(timeline.scenes[source.scene_index].id.clone()),
                false,
                format!("{who}: existing subtitle cues do not match the narration text; they keep plain timing"),
            ));
        }
    }
    if words.iter().any(Option::is_some) {
        timeline.subtitles.sort_by_key(|c| c.start_ms);
        // A word-timing bug must never fail the render: fall back to the cues before.
        if valid_before {
            if let Err(errors) = validate(timeline) {
                out.issues.push(issue(
                    &format!("{code}.dropped"),
                    Severity::Warning,
                    None,
                    false,
                    format!("{dropped}: {}", join_errors(&errors)),
                ));
                timeline.subtitles = before;
            }
        }
    }
}

#[cfg(test)]
#[path = "subtitles_auto_tests.rs"]
mod tests;
