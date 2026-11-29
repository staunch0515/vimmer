//! The breakdown of a finished video: its shots (from the pixels), the text on screen in each
//! (macOS Vision), what is said in each (whisper) and the music's beats, as one versioned JSON
//! document, `vimmer-breakdown/1`. Everything runs locally; nothing is sent anywhere.
//!
//! The result is cached by the file's content key ([`crate::quick_fingerprint`]) next to the
//! other derived files: `<public>/generated/media/<key>/breakdown/` holds `breakdown.json`, the
//! shots' frames (`frames/shot-NN.jpg`), the contact sheet (`sheet.jpg`) and the sound whisper
//! read (`speech.wav` and its recognition). A second analysis of the same file reads the JSON.
//!
//! Measurements, rejected alternatives and known failures: `docs/导入成片-第1步-本地分析-报告.md`.

pub mod frames;
pub mod layouts;
pub mod sheet;
pub mod shots;
pub mod speech;
pub mod steps;
pub mod text;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::process::{run_limited, Limits};
use crate::transcribe::{TranscribeRequest, Transcriber};
use crate::understanding::{Span, TimedWord};
use crate::MediaError;

use frames::{decode_frames_with, thumb_diff, Frames};
use shots::{detect, representative_frame, shots_from_boundaries, Params, ShotSpan, StartKind, Thumbs};
use speech::{beat_fit, split_by_shot, split_by_steps, words_from_tokens, BeatFit, ShotSpeech};
use steps::{find_steps, StepKind, StepSpan};
use text::{classify, merge_samples, similarity, OcrEngine, OcrLine, Sample, SpokenWord, TextItem};

/// Schema name of the document.
pub const SCHEMA: &str = "vimmer-breakdown/1";
/// Bumped whenever the analysis changes its results: cached documents of older versions are
/// made again.
pub const ANALYSIS_VERSION: u32 = 3;
/// Folder of a file's breakdown inside its derived-files folder.
pub const BREAKDOWN_DIR: &str = "breakdown";
pub const BREAKDOWN_FILE: &str = "breakdown.json";
pub const SHEET_FILE: &str = "sheet.jpg";
pub const FRAMES_DIR: &str = "frames";
/// Text is read every this many ms within a shot (at least 3 times per shot).
pub const TEXT_STEP_MS: u64 = 500;
/// At most this many frames read per shot (a longer shot is sampled more sparsely).
pub const MAX_SAMPLES_PER_SHOT: usize = 40;
/// Frames are read at most this large (long edge, px).
pub const TEXT_LONG_EDGE: u32 = 1920;

/// The whole document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Breakdown {
    pub schema: String,
    pub version: u32,
    /// The file's content key.
    pub key: String,
    /// The file's name when it was analysed.
    pub source: String,
    pub video: VideoFacts,
    pub text_recognition: Availability,
    pub speech: SpeechFacts,
    pub music: MusicFacts,
    /// Layouts used by several shots ([`layouts`]): where their text slots are. Added in
    /// analysis version 3.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layouts: Vec<layouts::Layout>,
    pub shots: Vec<Shot>,
    /// How long each stage took, ms (of the run that made this document).
    pub timings: Timings,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoFacts {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub duration_ms: u64,
    pub frames: usize,
    /// `landscape`, `portrait` or `square`.
    pub orientation: String,
    pub has_audio: bool,
    /// The colour most of the picture is, over the shots' frames weighted by shot length.
    pub background: String,
    /// The most used clearly coloured colour that is not the background; `None` when the video
    /// has none (black and white, or one colour).
    pub accent: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Availability {
    pub available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
    /// Why it is not available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Frames read (text recognition).
    #[serde(default)]
    pub frames_read: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeechFacts {
    pub available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Everything said.
    #[serde(default)]
    pub text: String,
    /// Recognized words, times in the video.
    #[serde(default)]
    pub words: Vec<Span>,
    /// Stretches where recognition repeated one sentence over and over
    /// ([`speech::repetition_loops`]), with that sentence. Their words are not in any shot.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unreliable: Vec<Span>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MusicFacts {
    /// Beat detection ran.
    pub analysed: bool,
    /// A steady beat was found (beat confidence at least [`crate::LOW_CONFIDENCE`]). Speech
    /// alone can give a weak beat, so `detected` with low confidence means little.
    pub detected: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bpm: Option<f64>,
    #[serde(default)]
    pub confidence: f64,
    #[serde(default)]
    pub beats: usize,
    /// How the cuts (not the gradual transitions) sit on the beats.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cuts_on_beat: Option<BeatFit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Timings {
    pub decode_ms: u64,
    pub detect_ms: u64,
    pub text_ms: u64,
    pub speech_ms: u64,
    pub music_ms: u64,
    pub total_ms: u64,
}

/// How a shot starts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShotStart {
    pub kind: StartKind,
    /// Length of the transition into the shot, ms (0 for a cut).
    pub transition_ms: u64,
}

/// The frame that stands for a shot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShotFrame {
    pub frame: usize,
    pub at_ms: u64,
    /// Relative to the breakdown folder.
    pub file: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shot {
    /// 1-based.
    pub index: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    pub duration_ms: u64,
    pub start_frame: usize,
    /// Exclusive.
    pub end_frame: usize,
    pub starts: ShotStart,
    /// That this shot really starts here (0..1).
    pub confidence: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Shorter than half a second.
    #[serde(default)]
    pub short: bool,
    /// Where shorter shots merged into this one started, ms.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub merged_ms: Vec<u64>,
    pub frame: ShotFrame,
    pub text: Vec<TextItem>,
    pub speech: ShotSpeech,
    /// The shot starts on a beat (a cut within 70 ms of one); `None` without music.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_beat: Option<bool>,
    /// Steps inside the shot: the layout stays and one region changes (a row highlighted, an
    /// item appearing). Empty for footage and for shots that do not change. Added in analysis
    /// version 2; older documents have none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<Step>,
    /// The layout this shot uses and the text of each of its slots (see `layouts`). Added in
    /// analysis version 3.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<layouts::ShotLayout>,
}

/// A region of the frame, fractions (origin top left).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Region {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// One step inside a shot (see [`steps`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// 1-based within the shot.
    pub index: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    pub start_frame: usize,
    /// Exclusive.
    pub end_frame: usize,
    /// Where the picture changed.
    pub region: Region,
    pub kind: StepKind,
    /// Text items of the shot inside the region (their `text`), in reading order.
    pub text: Vec<String>,
    /// The sentences said during the step (each goes to the step that holds most of it; a
    /// sentence said between steps goes to none).
    pub speech: ShotSpeech,
}

/// What to analyse and with what.
pub struct BreakdownOptions<'a> {
    pub ffmpeg: PathBuf,
    /// The derived-files folder (`<public>/generated/media`).
    pub cache_root: PathBuf,
    /// Where the OCR helper is compiled (see [`OcrEngine::locate`]).
    pub helper_cache: PathBuf,
    /// A helper built with the app, used instead of compiling one ([`OcrEngine::locate_with`]).
    pub ocr_helper: Option<PathBuf>,
    /// Read text on screen.
    pub text: bool,
    /// Recognize speech with this (None: no speech).
    pub transcriber: Option<&'a dyn Transcriber>,
    /// Why there is no transcriber, reported in the document.
    pub transcriber_missing: Option<String>,
    pub language: Option<String>,
    pub music: bool,
    /// Analyse again even when a cached document exists.
    pub force: bool,
    pub limits: Limits,
    /// Progress lines.
    pub progress: &'a (dyn Fn(&str) + Sync),
    /// Counted progress inside a long stage: (`frames`, `detect`, `extract` or `text`, done,
    /// total). Totals of `frames` are estimated from the video's length; `detect` has none (0).
    pub counted: Option<&'a (dyn Fn(&str, usize, usize) + Sync)>,
}

/// Where the breakdown of the file with `key` lives.
pub fn breakdown_dir(cache_root: &Path, key: &str) -> PathBuf {
    crate::media_cache::cache_dir(cache_root, key).join(BREAKDOWN_DIR)
}

/// Reads a cached document, when it is of this schema and version.
pub fn read_cached(dir: &Path) -> Option<Breakdown> {
    let text = std::fs::read_to_string(dir.join(BREAKDOWN_FILE)).ok()?;
    let doc: Breakdown = serde_json::from_str(&text).ok()?;
    (doc.schema == SCHEMA && doc.version == ANALYSIS_VERSION).then_some(doc)
}

fn ms_of(frame: usize, fps: f64) -> u64 {
    (frame as f64 * 1000.0 / fps).round() as u64
}

fn orientation(w: u32, h: u32) -> &'static str {
    if w * 100 > h * 105 {
        "landscape"
    } else if h * 100 > w * 105 {
        "portrait"
    } else {
        "square"
    }
}

/// Analyses `video` (or returns the cached result). Returns the document and its folder.
pub fn breakdown(video: &Path, opts: &BreakdownOptions) -> Result<(Breakdown, PathBuf), MediaError> {
    let started = Instant::now();
    let key = crate::quick_fingerprint(video)?;
    let dir = breakdown_dir(&opts.cache_root, &key);
    let ocr = if opts.text { Some(OcrEngine::locate_with(opts.ocr_helper.as_deref(), &opts.helper_cache)) } else { None };
    if !opts.force {
        if let Some(doc) = read_cached(&dir) {
            // A document made without text or speech is made again once they are available.
            let text_ok = doc.text_recognition.available || !matches!(ocr, Some(Ok(_)));
            let speech_ok = doc.speech.available || opts.transcriber.is_none() || !doc.video.has_audio;
            if text_ok && speech_ok {
                return Ok((doc, dir));
            }
        }
    }
    let progress = opts.progress;
    let info = crate::probe_video(&opts.ffmpeg, video)?;
    let fps = info.fps.filter(|f| *f > 1.0 && *f <= 240.0).unwrap_or(30.0);
    std::fs::create_dir_all(&dir)?;
    let mut timings = Timings::default();

    progress("reading the frames");
    let t0 = Instant::now();
    let expected = ((info.duration_ms as f64 / 1000.0) * fps).round() as usize;
    let count = |stage: &str, done: usize, total: usize| {
        if let Some(c) = opts.counted {
            c(stage, done, total);
        }
    };
    let frames = decode_frames_with(&opts.ffmpeg, video, info.width, info.height, fps, &opts.limits, &|n| count("frames", n, expected.max(n)))?;
    timings.decode_ms = t0.elapsed().as_millis() as u64;
    if frames.stats.is_empty() {
        return Err(MediaError::Video { path: video.display().to_string(), reason: "no frames".into() });
    }
    let n = frames.stats.len();
    let t0 = Instant::now();
    let params = Params::default();
    let th = Thumbs { w: frames.thumb_w as usize, h: frames.thumb_h as usize, frames: &frames.thumbs };
    count("detect", 0, 0);
    let boundaries = detect(&frames.stats, &th, fps, &params);
    let mut spans = shots_from_boundaries(&boundaries, n, fps, &params);
    // Without text recognition, a highlight switched on and off is told from a cut by its
    // pixels going back; with it, by the text staying (below), which is safer: a new scene on
    // the same empty background also looks like pixels going back.
    if !matches!(ocr, Some(Ok(_))) {
        merge_changes_that_go_back(&mut spans, &th, fps);
    }
    timings.detect_ms = t0.elapsed().as_millis() as u64;
    progress(&format!("{} shots", spans.len()));

    // Frames to read: a plan per shot, the representative frame among them.
    let t0 = Instant::now();
    let samples_dir = dir.join("samples");
    let _ = std::fs::remove_dir_all(&samples_dir);
    std::fs::create_dir_all(&samples_dir)?;
    let mut plan: Vec<Vec<usize>> = spans.iter().map(|s| sample_frames(s, fps)).collect();
    let reps: Vec<usize> = spans.iter().map(|s| representative_frame(&frames.stats, s.start + s.transition_frames.min((s.end - s.start) / 2), s.end)).collect();
    for (p, &r) in plan.iter_mut().zip(&reps) {
        if !p.contains(&r) {
            p.push(r);
            p.sort_unstable();
        }
    }
    // Frames that look the same as the one read before them in the shot reuse its text: within
    // 2 s when they differ very little, at any distance when not one thumbnail pixel changed
    // (a static card is read once). Only the frames read, and the shots' frames, are extracted.
    let mut to_read: Vec<usize> = Vec::new();
    let mut same_as: Vec<(usize, usize)> = Vec::new();
    for p in &plan {
        let mut last: Option<usize> = None;
        for &f in p {
            let unchanged = |l: usize| {
                (thumb_diff(&frames.thumbs[l], &frames.thumbs[f]) < 0.002 && f - l < (2.0 * fps) as usize) || steps::changed_fraction(&th, l, f) <= 0.0005
            };
            match last {
                Some(l) if unchanged(l) => same_as.push((f, l)),
                _ => {
                    to_read.push(f);
                    last = Some(f);
                }
            }
        }
    }
    to_read.sort_unstable();
    to_read.dedup();
    let reading = matches!(ocr, Some(Ok(_)));
    let mut wanted: Vec<usize> = if reading { to_read.clone() } else { Vec::new() };
    wanted.extend(&reps);
    wanted.sort_unstable();
    wanted.dedup();
    extract_frames(&opts.ffmpeg, video, fps, &info, &wanted, &samples_dir, &opts.limits, &|done, total| count("extract", done, total))?;
    let file_of = |f: usize| samples_dir.join(format!("f{f:06}.jpg"));

    // Text.
    let mut availability = Availability { available: false, engine: None, reason: None, frames_read: 0 };
    let mut read: std::collections::HashMap<usize, Vec<OcrLine>> = std::collections::HashMap::new();
    match &ocr {
        None => availability.reason = Some("not asked for".into()),
        Some(Err(why)) => availability.reason = Some(why.clone()),
        Some(Ok(engine)) => {
            progress(&format!("reading text in {} frames", to_read.len()));
            let files: Vec<PathBuf> = to_read.iter().map(|&f| file_of(f)).collect();
            let total = files.len();
            match engine.read_counted(&files, &opts.limits, &|n| count("text", n, total)) {
                Ok(results) => {
                    for (f, lines) in to_read.iter().zip(results) {
                        read.insert(*f, lines);
                    }
                    for (f, l) in same_as {
                        let lines = read.get(&l).cloned().unwrap_or_default();
                        read.insert(f, lines);
                    }
                    availability = Availability {
                        available: true,
                        engine: Some("macOS Vision (VNRecognizeTextRequest, accurate)".into()),
                        reason: None,
                        frames_read: to_read.len(),
                    };
                }
                Err(MediaError::Cancelled) => return Err(MediaError::Cancelled),
                Err(e) => availability.reason = Some(e.to_string()),
            }
        }
    }

    // A cut that only changed part of the picture, after which the same text is still there
    // and more has appeared, is text coming in, not a cut; one after which the very same text
    // is there is a highlight switched on or off. A cut that changed more of the picture (a
    // row tinted, a second row lit) is a highlight too when the very same text (two lines or
    // more) is there before and after and less than half of the picture changed.
    if availability.available {
        let mut i = 1;
        while i < spans.len() {
            let cut = spans[i].starts == StartKind::Cut;
            let local = cut && spans[i].confidence < 0.5;
            let t = spans[i].start;
            let bounded = cut && t >= 2 && t + 2 < n && steps::changed_fraction(&th, t - 2, t + 2) < 0.5;
            let before = plan[i - 1].last().and_then(|f| read.get(f));
            let after = plan[i].first().and_then(|f| read.get(f));
            if let (true, Some(b), Some(a)) = (local || bounded, before, after) {
                let texts = |v: &Vec<OcrLine>| v.iter().filter(|l| l.conf >= 0.3).map(|l| l.text.clone()).collect::<Vec<_>>();
                let (tb, ta) = (texts(b), texts(a));
                let kept = tb.iter().all(|t| ta.iter().any(|u| similarity(t, u) >= 0.8));
                let none_new = ta.iter().all(|t| tb.iter().any(|u| similarity(t, u) >= 0.8));
                // Text added, or the very same text (a highlight on it, switched on or off).
                let same = kept && none_new && !tb.is_empty();
                // Text appearing on the unchanged background, all that was read before still there.
                let adds = bounded && shots::classify_change(&th.frames[t - 2], &th.frames[t + 2], th.w, th.h) == shots::Change::Adds;
                if (local && kept && (ta.len() > tb.len() || same)) || (bounded && same && tb.len() >= 2) || (adds && kept && !tb.is_empty() && ta.len() > tb.len()) {
                    let gone = spans.remove(i);
                    let prev = &mut spans[i - 1];
                    prev.end = gone.end;
                    prev.merged.push(gone.start);
                    let p = plan.remove(i);
                    plan[i - 1].extend(p);
                    continue;
                }
            }
            i += 1;
        }
    }
    let reps: Vec<usize> = spans.iter().map(|s| representative_frame(&frames.stats, s.start + s.transition_frames.min((s.end - s.start) / 2), s.end)).collect();
    timings.text_ms = t0.elapsed().as_millis() as u64;

    // Speech.
    let t0 = Instant::now();
    let mut speech = SpeechFacts { available: false, reason: None, language: opts.language.clone(), text: String::new(), words: Vec::new(), unreliable: Vec::new() };
    let mut words: Vec<TimedWord> = Vec::new();
    if !info.has_audio {
        speech.reason = Some("the video has no sound".into());
    } else if let Some(tr) = opts.transcriber {
        progress("recognizing speech");
        match transcribe(&opts.ffmpeg, video, &dir, tr, opts.language.clone(), &opts.limits) {
            Ok(w) => {
                speech.available = true;
                speech.text = w.iter().map(|w| w.text.as_str()).collect::<String>().trim().to_string();
                if speech.language.is_none() {
                    speech.language = crate::guess_language(&speech.text).map(String::from);
                }
                speech.words = w.iter().map(|w| Span { start_ms: w.start_ms, end_ms: w.end_ms, text: w.text.trim().to_string() }).collect();
                // What recognition repeated in a loop is not speech.
                speech.unreliable = speech::repetition_loops(&w);
                let looped = |x: &TimedWord| speech.unreliable.iter().any(|l| x.start_ms + 1 >= l.start_ms && x.end_ms <= l.end_ms + 1);
                words = w.into_iter().filter(|x| !looped(x)).collect();
            }
            Err(MediaError::Cancelled) => return Err(MediaError::Cancelled),
            Err(e) => speech.reason = Some(e.to_string()),
        }
    } else {
        speech.reason = Some(opts.transcriber_missing.clone().unwrap_or_else(|| "not asked for".into()));
    }
    timings.speech_ms = t0.elapsed().as_millis() as u64;

    // Music.
    let t0 = Instant::now();
    let mut music = MusicFacts { analysed: false, detected: false, bpm: None, confidence: 0.0, beats: 0, cuts_on_beat: None, reason: None };
    let mut beats_ms: Vec<f64> = Vec::new();
    if !opts.music {
        music.reason = Some("not asked for".into());
    } else if !info.has_audio {
        music.reason = Some("the video has no sound".into());
    } else {
        progress("listening for a beat");
        match crate::detect_beats(&opts.ffmpeg, video) {
            Ok(a) => {
                music.analysed = true;
                music.detected = a.confidence >= crate::LOW_CONFIDENCE;
                music.bpm = Some((a.bpm * 10.0).round() / 10.0);
                music.confidence = (a.confidence * 100.0).round() / 100.0;
                music.beats = a.beats_ms.len();
                beats_ms = a.beats_ms;
            }
            Err(e) => music.reason = Some(e.to_string()),
        }
    }
    timings.music_ms = t0.elapsed().as_millis() as u64;

    // The shots.
    let times: Vec<(u64, u64)> = spans.iter().map(|s| (ms_of(s.start, fps), ms_of(s.end, fps))).collect();
    let mut by_shot = split_by_shot(&words, &times);
    for (sp, &(a, b)) in by_shot.iter_mut().zip(&times) {
        sp.unreliable = speech.unreliable.iter().any(|l| l.end_ms.min(b).saturating_sub(l.start_ms.max(a)) >= 500.min(b.saturating_sub(a)));
    }
    let spoken: Vec<SpokenWord> = words.iter().map(|w| SpokenWord { text: w.text.clone(), start_ms: w.start_ms, end_ms: w.end_ms }).collect();
    let mut items: Vec<(u64, u64, Vec<TextItem>)> = spans
        .iter()
        .zip(&plan)
        .zip(&times)
        .map(|((_, p), &(a, b))| {
            let samples: Vec<Sample> = p
                .iter()
                .filter_map(|f| read.get(f).map(|lines| Sample { at_ms: ms_of(*f, fps), lines: lines.clone() }))
                .collect();
            (a, b, merge_samples(&samples, a, b))
        })
        .collect();
    classify(&mut items, &spoken);
    let (layouts, mut shot_layouts) = {
        let refs: Vec<&[TextItem]> = items.iter().map(|(_, _, t)| t.as_slice()).collect();
        layouts::find_layouts(&refs)
    };
    let cut_ms: Vec<f64> = spans.iter().skip(1).filter(|s| s.starts == StartKind::Cut).map(|s| ms_of(s.start, fps) as f64).collect();
    if music.detected {
        music.cuts_on_beat = Some(beat_fit(&cut_ms, &beats_ms, music.bpm.unwrap_or(0.0)));
    }
    let frames_dir = dir.join(FRAMES_DIR);
    let _ = std::fs::remove_dir_all(&frames_dir);
    std::fs::create_dir_all(&frames_dir)?;
    let mut shots_out = Vec::new();
    for (i, ((span, (_, _, text)), sp)) in spans.iter().zip(items).zip(by_shot).enumerate() {
        let rep = reps[i];
        let name = format!("{FRAMES_DIR}/shot-{:02}.jpg", i + 1);
        std::fs::copy(file_of(rep), dir.join(&name)).or_else(|_| {
            // The representative frame moved after merging: take the nearest sampled frame.
            let near = wanted.iter().min_by_key(|f| f.abs_diff(rep)).copied().unwrap_or(rep);
            std::fs::copy(file_of(near), dir.join(&name))
        })?;
        let (start_ms, end_ms) = times[i];
        let on_beat = (music.detected && i > 0 && span.starts == StartKind::Cut)
            .then(|| beats_ms.iter().any(|b| (b - start_ms as f64).abs() <= speech::ON_BEAT_MS));
        let from = span.start + span.transition_frames.min((span.end - span.start) / 2);
        let steps = steps_of_shot(&find_steps(&th, from, span.end, fps), &text, &sp, fps, availability.available);
        shots_out.push(Shot {
            index: i + 1,
            start_ms,
            end_ms,
            duration_ms: end_ms - start_ms,
            start_frame: span.start,
            end_frame: span.end,
            starts: ShotStart { kind: span.starts, transition_ms: ms_of(span.transition_frames, fps) },
            confidence: (span.confidence * 100.0).round() / 100.0,
            note: span.note.map(String::from),
            short: span.end - span.start < ((params.short_below_s * fps).round() as usize),
            merged_ms: span.merged.iter().map(|&f| ms_of(f, fps)).collect(),
            frame: ShotFrame { frame: rep, at_ms: ms_of(rep, fps), file: name },
            text,
            speech: sp,
            on_beat,
            steps,
            layout: shot_layouts[i].take(),
        });
    }
    let _ = std::fs::remove_dir_all(&samples_dir);
    let (background, accent) = dominant_colors(&frames, &spans, &reps);
    let doc = Breakdown {
        schema: SCHEMA.into(),
        version: ANALYSIS_VERSION,
        key: key.clone(),
        source: video.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        video: VideoFacts {
            width: info.width,
            height: info.height,
            fps,
            duration_ms: ms_of(n, fps),
            frames: n,
            orientation: orientation(info.width, info.height).into(),
            has_audio: info.has_audio,
            background,
            accent,
        },
        text_recognition: availability,
        speech,
        music,
        layouts,
        shots: shots_out,
        timings: Timings { total_ms: started.elapsed().as_millis() as u64, ..timings },
    };
    sheet::write_contact_sheet(&doc, &dir, &dir.join(SHEET_FILE))?;
    let json = serde_json::to_string_pretty(&doc).map_err(|e| MediaError::Io(std::io::Error::other(e)))?;
    crate::write_atomic(&dir.join(BREAKDOWN_FILE), json.as_bytes())?;
    Ok((doc, dir))
}

/// The steps of a shot as reported: times, the text items inside each region (most of their
/// box in it), the sentences said during each. With text recognition, a step whose region had text
/// before it that is gone after its start is a `change`, and one whose region had no text
/// before and has some after is an `appear`. With text recognition, a step with no text in its
/// region and nothing said during it is dropped: a player's control bar showing up, a
/// background drifting.
fn steps_of_shot(found: &[StepSpan], text: &[TextItem], speech: &ShotSpeech, fps: f64, text_read: bool) -> Vec<Step> {
    let times: Vec<(u64, u64)> = found.iter().map(|s| (ms_of(s.start, fps), ms_of(s.end, fps))).collect();
    let said = split_by_steps(&speech.sentences, &times);
    found
        .iter()
        .zip(times)
        .zip(said)
        .enumerate()
        .map(|(k, ((s, (start_ms, end_ms)), speech))| {
            let [x, y, w, h] = s.region;
            // Most of the item's box inside the region.
            let inside: Vec<&TextItem> = text
                .iter()
                .filter(|it| {
                    let ox = (it.x + it.w).min(x + w) - it.x.max(x);
                    let oy = (it.y + it.h).min(y + h) - it.y.max(y);
                    ox > 0.0 && oy > 0.0 && ox * oy >= 0.6 * it.w * it.h
                })
                .collect();
            let mut kind = s.kind;
            if text_read && !inside.is_empty() {
                let before: Vec<&&TextItem> = inside.iter().filter(|it| it.from_ms + 300 < start_ms).collect();
                // Text is read every half second: what was last read up to 0.7 s after the start
                // went at the start.
                let gone = before.iter().any(|it| it.to_ms <= start_ms + 700);
                let new = inside.iter().any(|it| it.from_ms + 300 >= start_ms && it.from_ms <= start_ms + 1000);
                if before.is_empty() && new {
                    kind = StepKind::Appear;
                } else if gone && new {
                    kind = StepKind::Change;
                }
            }
            Step {
                index: k + 1,
                start_ms,
                end_ms,
                start_frame: s.start,
                end_frame: s.end,
                region: Region { x: round3(x), y: round3(y), w: round3(w), h: round3(h) },
                kind,
                text: inside.iter().filter(|it| it.from_ms < end_ms && it.to_ms > start_ms).map(|it| it.text.clone()).collect(),
                speech,
            }
        })
        .filter(|s| !text_read || !s.text.is_empty() || !s.speech.sentences.is_empty())
        .enumerate()
        .map(|(k, s)| Step { index: k + 1, ..s })
        .collect()
}

fn round3(v: f32) -> f32 {
    (v * 1000.0).round() / 1000.0
}

/// A local cut (one that changed only part of the picture) whose change goes back within the
/// run of shots around it (see [`steps::goes_back`]) is a highlight switched on or off: the
/// shots on either side are one.
fn merge_changes_that_go_back(spans: &mut Vec<ShotSpan>, th: &Thumbs, fps: f64) {
    let local = |s: &ShotSpan| s.starts == StartKind::Cut && s.confidence < 0.5;
    let decide: Vec<bool> = (0..spans.len())
        .map(|i| {
            if i == 0 || !local(&spans[i]) {
                return false;
            }
            let lo = (0..i).rev().find(|&j| j == 0 || !local(&spans[j])).map_or(0, |j| spans[j].start + spans[j].transition_frames);
            let hi = (i + 1..spans.len()).find(|&j| !local(&spans[j])).map_or(spans[spans.len() - 1].end, |j| spans[j].start);
            steps::goes_back(th, spans[i].start, lo, hi, fps)
        })
        .collect();
    for i in (1..spans.len()).rev() {
        if decide[i] {
            let gone = spans.remove(i);
            let prev = &mut spans[i - 1];
            prev.end = gone.end;
            prev.merged.push(gone.start);
            prev.merged.extend(gone.merged);
            prev.merged.sort_unstable();
        }
    }
}

/// Frames of a shot to read text in: every [`TEXT_STEP_MS`] after its transition (at least 3,
/// at most [`MAX_SAMPLES_PER_SHOT`]), skipping the first and last two frames.
pub fn sample_frames(s: &ShotSpan, fps: f64) -> Vec<usize> {
    let from = (s.start + s.transition_frames).min(s.end.saturating_sub(1));
    let (lo, hi) = (from + 2, s.end.saturating_sub(2));
    if hi <= lo {
        return vec![(s.start + s.end) / 2];
    }
    let len = hi - lo;
    let mut step = ((TEXT_STEP_MS as f64 / 1000.0) * fps).round().max(1.0) as usize;
    if len / step + 1 > MAX_SAMPLES_PER_SHOT {
        step = len.div_ceil(MAX_SAMPLES_PER_SHOT - 1);
    }
    let mut out: Vec<usize> = (lo..=hi).step_by(step).collect();
    if out.len() < 3 {
        out = vec![lo + len / 5, lo + len / 2, lo + len * 4 / 5];
    }
    if *out.last().expect("samples") + step / 2 < hi {
        out.push(hi);
    }
    out.dedup();
    out
}

/// Writes frames `wanted` (indices at the constant rate `fps`) as `dir/fNNNNNN.jpg`, at most
/// [`TEXT_LONG_EDGE`] on the long side, in one ffmpeg pass.
#[allow(clippy::too_many_arguments)]
fn extract_frames(ffmpeg: &Path, video: &Path, fps: f64, info: &crate::VideoInfo, wanted: &[usize], dir: &Path, limits: &Limits, done: &dyn Fn(usize, usize)) -> Result<(), MediaError> {
    if wanted.is_empty() {
        return Ok(());
    }
    // select on the frame number, in batches so the expression stays short.
    for (k, chunk) in wanted.chunks(200).enumerate() {
        done(k * 200, wanted.len());
        let expr: Vec<String> = chunk.iter().map(|f| format!("eq(n\\,{f})")).collect();
        let scale = if info.width.max(info.height) > TEXT_LONG_EDGE {
            if info.width >= info.height {
                format!(",scale={TEXT_LONG_EDGE}:-2")
            } else {
                format!(",scale=-2:{TEXT_LONG_EDGE}")
            }
        } else {
            String::new()
        };
        let tmp = dir.join("batch");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp)?;
        let mut cmd = Command::new(ffmpeg);
        cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-i"])
            .arg(video)
            .args(["-map", "0:v:0", "-an", "-vf"])
            .arg(format!("fps={fps},select='{}'{scale}", expr.join("+")))
            // Full-range YUV: the JPEG encoder refuses the usual limited range.
            .args(["-fps_mode", "passthrough", "-pix_fmt", "yuvj420p", "-q:v", "2"])
            .arg(tmp.join("%06d.jpg"));
        let secs = 60 + info.duration_ms / 1000;
        let out = run_limited(cmd, &limits.with_timeout(Duration::from_secs(secs)))?;
        if !out.status.success() {
            return Err(MediaError::Video { path: video.display().to_string(), reason: format!("cannot extract frames: {}", String::from_utf8_lossy(&out.stderr).trim()) });
        }
        let mut written: Vec<PathBuf> = std::fs::read_dir(&tmp)?.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|e| e == "jpg") && !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("._"))).collect();
        written.sort();
        for (p, f) in written.iter().zip(chunk) {
            std::fs::rename(p, dir.join(format!("f{f:06}.jpg")))?;
        }
        // A frame past the end (a video shorter than its stated length): repeat the last one.
        if written.len() < chunk.len() {
            if let Some(last) = written.len().checked_sub(1).map(|i| chunk[i]) {
                for f in &chunk[written.len()..] {
                    std::fs::copy(dir.join(format!("f{last:06}.jpg")), dir.join(format!("f{f:06}.jpg")))?;
                }
            }
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }
    Ok(())
}

/// Recognizes the speech of `video`: its sound as 16 kHz mono `dir/speech.wav`, read by `tr`
/// (whose result is cached next to it).
fn transcribe(ffmpeg: &Path, video: &Path, dir: &Path, tr: &dyn Transcriber, language: Option<String>, limits: &Limits) -> Result<Vec<TimedWord>, MediaError> {
    let wav = dir.join("speech.wav");
    if !wav.is_file() {
        let part = dir.join("speech.part.wav");
        let mut cmd = Command::new(ffmpeg);
        cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-i"])
            .arg(video)
            .args(["-vn", "-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le"])
            .arg(&part);
        let out = run_limited(cmd, &limits.with_timeout(Duration::from_secs(300)))?;
        if !out.status.success() {
            return Err(MediaError::Transcribe(format!("cannot read the sound: {}", String::from_utf8_lossy(&out.stderr).trim())));
        }
        std::fs::rename(&part, &wav)?;
    }
    // No context between windows: on long recordings whisper otherwise loops on one sentence.
    let request = TranscribeRequest { language, prompt: None, no_context: true };
    let tokens = tr.transcribe(&wav, &request, limits)?;
    Ok(words_from_tokens(&tokens))
}

/// Background and accent colours from the shots' representative frames (thumbnails), weighted
/// by shot length: the background is the most common colour (5 bits per channel); the accent
/// the colour with the most `count * saturation` among clearly coloured ones (saturation and
/// value at least 0.35) covering at least 0.5 % of the frames and not of the background's hue.
pub fn dominant_colors(frames: &Frames, spans: &[ShotSpan], reps: &[usize]) -> (String, Option<String>) {
    let mut bins: std::collections::HashMap<u32, (f64, [f64; 3])> = std::collections::HashMap::new();
    let mut total = 0f64;
    for (s, &r) in spans.iter().zip(reps) {
        let weight = (s.end - s.start) as f64;
        let Some(px) = frames.thumbs.get(r) else { continue };
        let per = weight / (px.len() / 3).max(1) as f64;
        for p in px.as_chunks::<3>().0 {
            let key = ((p[0] as u32 >> 3) << 10) | ((p[1] as u32 >> 3) << 5) | (p[2] as u32 >> 3);
            let e = bins.entry(key).or_insert((0.0, [0.0; 3]));
            e.0 += per;
            for c in 0..3 {
                e.1[c] += p[c] as f64 * per;
            }
            total += per;
        }
    }
    let color = |(n, sum): &(f64, [f64; 3])| [(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8];
    let hex = |c: [u8; 3]| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
    let Some(bg) = bins.values().max_by(|a, b| a.0.total_cmp(&b.0)).map(color) else {
        return ("#000000".into(), None);
    };
    let (bh, bs, _) = hsv(bg);
    let accent = bins
        .values()
        .filter(|b| b.0 >= total * 0.005)
        .map(|b| (b.0, color(b)))
        .filter(|(_, c)| {
            let (h, s, v) = hsv(*c);
            let hue_gap = (h - bh).abs().min(360.0 - (h - bh).abs());
            s >= 0.35 && v >= 0.35 && (bs < 0.2 || hue_gap > 25.0)
        })
        .max_by(|a, b| (a.0 * hsv(a.1).1).total_cmp(&(b.0 * hsv(b.1).1)))
        .map(|(_, c)| hex(c));
    (hex(bg), accent)
}

/// Hue (degrees), saturation and value (0..1).
fn hsv(c: [u8; 3]) -> (f64, f64, f64) {
    let [r, g, b] = c.map(|v| v as f64 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h, if max == 0.0 { 0.0 } else { d / max }, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_cover_a_shot_after_its_transition() {
        let s = ShotSpan { start: 30, end: 150, starts: StartKind::Dissolve, transition_frames: 15, confidence: 0.9, note: None, short: false, merged: vec![] };
        let p = sample_frames(&s, 30.0);
        assert_eq!(p[0], 47);
        assert!(p.windows(2).all(|w| w[1] - w[0] == 15 || w[1] == 148));
        assert_eq!(*p.last().unwrap(), 147 + 1);
        let short = ShotSpan { start: 0, end: 12, starts: StartKind::Start, transition_frames: 0, confidence: 1.0, note: None, short: true, merged: vec![] };
        assert_eq!(sample_frames(&short, 30.0).len(), 3);
    }

    #[test]
    fn orientation_and_colors() {
        assert_eq!(orientation(1920, 1080), "landscape");
        assert_eq!(orientation(1080, 1920), "portrait");
        assert_eq!(orientation(1000, 1020), "square");
        // Mostly navy, some orange.
        let mut px = Vec::new();
        for i in 0..100 {
            px.extend_from_slice(if i < 90 { &[20, 24, 60] } else { &[240, 120, 20] });
        }
        let frames = Frames { fps: 30.0, thumb_w: 10, thumb_h: 10, stats: vec![], thumbs: vec![px] };
        let span = ShotSpan { start: 0, end: 10, starts: StartKind::Start, transition_frames: 0, confidence: 1.0, note: None, short: false, merged: vec![] };
        let (bg, accent) = dominant_colors(&frames, &[span], &[0]);
        assert_eq!(bg, "#14183c");
        assert_eq!(accent.as_deref(), Some("#f07814"));
    }
}
