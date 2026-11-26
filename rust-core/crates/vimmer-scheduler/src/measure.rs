//! Gathering what `resolve` needs to know about a timeline's media: the side-effecting half of
//! "time is resolved once" (`docs/P1-时间解析设计.md`, B.1 `measure`, B.2).
//!
//! [`measure`] reads the timeline and returns [`Measurements`] for
//! [`vimmer_dsl::resolve::resolve`]:
//!
//! | item | how | cache |
//! |------|-----|-------|
//! | `speech` | the scenes [`vimmer_dsl::resolve::will_be_narrated`] picks; same engine choice, voices and cache file names as the render (`narrate.rs`) | `generated/tts/` and its length index `generated/tts/lengths.json` |
//! | `audio_ms` | scene audio, voice-over clips, the music, and every narration file measured above | the project's `media.json`, else a probe |
//! | `clips` | scene background clips and video layers: length and whether they have sound | `media.json`, else `probe_video` |
//! | `beats` | when `music.beat_sync` is on: the hand-written grid, else the beat cache, else detection | `generated/beats/` |
//! | `words`, `speech_sources` | the speech `resolve` derives subtitles from, recognized by whisper (`crate::recognize`): narration and recordings as they are, a voice-over clip's heard part, a video clip's own sound from the media cache's `audio.m4a` | `generated/whisper/<key>.json`, by the audio's content |
//!
//! Two modes ([`MeasureMode`]):
//!
//! - `Fast` (after every edit) never synthesizes, recognizes or decodes: narration in the cache
//!   is measured (through the length index, so a hit costs no process), the rest is estimated with
//!   [`estimate_speech_ms`] and marked `estimated`; beats are only taken from a hand-written grid
//!   or the beat cache; words only from the recognition cache.
//! - `Strict` (render, `vimmer check --synth`) synthesizes the missing narration exactly as the
//!   render's narration step does (it calls the same `narrate::synthesize`), detects beats
//!   that are not cached and recognizes speech that is not cached.
//!
//! [`recognize_speech`] is `Fast` for everything but the words, which it recognizes (the editor's
//! "识别视频原声" and its background work).
//!
//! Files are looked up the way the render finds them: an asset dir first (a Studio project, see
//! `localize.rs`), else the public dir. A missing or unreadable file is never an error here: it is
//! left out of the maps and listed in [`Measured::problems`] (`asset.missing`,
//! `asset.unreadable`), for `resolve` / the caller to report.
//!
//! Lengths of asset files are remembered in a [`ProbeMemo`] (by path, size and change time) that
//! a long-lived caller (the desktop app) keeps between calls, so re-measuring after an edit does
//! not probe unchanged files again even without a media list.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use vimmer_dsl::resolve::{Beats, ClipFacts, Measure, Measurements};
use vimmer_dsl::{manual_beats, LayerContent, VideoTimeline};
use vimmer_media::{
    detect_beats_cached, estimate_speech_ms, probe_video, read_manifest, resolve_kokoro_voice,
    write_atomic, AudioProbe, BeatAnalysis, KokoroLang, Manifest, ManifestRead, Speech, SpeechLang,
    TtsEngine,
};

use crate::control::RenderContext;
use crate::localize::find_in_asset_dirs;
use crate::narrate::{
    collect_jobs, fnv1a, job_engine, kokoro_files, say_file_name, say_voice, synthesize, tts_dir,
    Job, Narrated,
};
use crate::run::{SchedulerConfig, SchedulerError};

/// File name of the narration length index, in `generated/tts/`.
pub const LENGTH_INDEX_FILE: &str = "lengths.json";
const LENGTH_INDEX_VERSION: u32 = 1;

/// How much work [`measure`] may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeasureMode {
    /// Read caches, estimate the rest. Starts no synthesis, recognition or beat detection.
    Fast,
    /// Synthesize missing narration and detect uncached beats, as a render does.
    Strict,
}

/// Where and with what to measure.
#[derive(Clone)]
pub struct MeasureEnv {
    /// Public dir, asset dirs, ffmpeg, TTS engine: the render's settings.
    pub cfg: SchedulerConfig,
    /// Audio lengths (the render's probe).
    pub probe: Arc<dyn AudioProbe>,
    /// `say` synthesis (`Strict` only).
    pub speech: Arc<dyn Speech>,
    /// Progress and cancellation (`Strict` synthesis).
    pub ctx: RenderContext,
    /// The project the timeline belongs to: its `media.json` supplies file lengths.
    pub project_dir: Option<PathBuf>,
    /// Asset lengths already probed; keep it between calls.
    pub memo: Arc<ProbeMemo>,
    /// Recognize speech that is not cached even in `Fast` (the editor's "识别视频原声" and its
    /// background work): everything else stays `Fast`.
    pub recognize_speech: bool,
}

impl MeasureEnv {
    pub fn new(cfg: SchedulerConfig, probe: Arc<dyn AudioProbe>, speech: Arc<dyn Speech>) -> Self {
        Self {
            cfg,
            probe,
            speech,
            ctx: RenderContext::silent(),
            project_dir: None,
            memo: Arc::default(),
            recognize_speech: false,
        }
    }
}

/// What [`measure`] found.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Measured {
    pub measurements: Measurements,
    /// Files the timeline names that are missing or cannot be read (left out of the maps).
    pub problems: Vec<FileProblem>,
    /// Where `measurements.beats` came from, or why there are none.
    pub beats: BeatsStatus,
    /// The render's warnings for these measurements (a voice replaced, `$VIMMER_TTS` unknown).
    pub warnings: Vec<String>,
    /// Worth a line: Kokoro could not be located in `Fast`, a cached clip could not be probed.
    pub notes: Vec<String>,
    pub stats: MeasureStats,
    /// What speech recognition said (the render's warnings and notes, in their places).
    pub recognition: crate::recognize::RecognitionReport,
    /// The speech a render recognizes, and whether its words are known.
    pub speech: Vec<crate::recognize::SpeechStatus>,
}

/// A file of the timeline that could not be measured.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileProblem {
    /// `asset.missing` (no such file) or `asset.unreadable` (the probe failed).
    pub code: &'static str,
    /// The path as the timeline writes it.
    pub path: String,
    /// Who uses it: `scene `s1` audio`, `voice-over clip `v1``, `music`, `scene `s2` video` …
    pub used_by: Vec<String>,
    pub reason: String,
}

/// Where the beats came from.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "state", content = "detail")]
pub enum BeatsStatus {
    /// No music, beat sync off, or fewer than two scenes (the render does not snap then).
    #[default]
    Off,
    /// `music.beats`, laid over the probed length of the file.
    Grid,
    /// The beat cache had them.
    Cached,
    /// Detected now (`Strict`).
    Detected,
    /// `Fast` and not cached: no beats; the cuts are not snapped until a `Strict` run.
    Pending,
    /// The music file is missing or unreadable, or detection failed (the message).
    Failed(String),
}

/// What it cost.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct MeasureStats {
    /// Narration clips synthesized now (`Strict`).
    pub synthesized: usize,
    /// Narration lengths estimated (`Fast`).
    pub estimated: usize,
    /// Narration lengths taken from `lengths.json`.
    pub index_hits: usize,
    /// Calls to the audio probe and to `probe_video` (each one an ffmpeg/ffprobe process with
    /// the real tools).
    pub probes: usize,
    /// Asset lengths taken from the project's `media.json`.
    pub manifest_hits: usize,
    /// Asset lengths taken from the [`ProbeMemo`].
    pub memo_hits: usize,
    /// Beat detections run (`Strict`, not cached).
    pub beat_detections: usize,
    /// Speech sources recognized now (whisper ran for them, `Strict`).
    pub recognized: usize,
    /// Speech sources whose words came from the recognition cache.
    pub recognition_hits: usize,
}

/// Size and change time of a file: unchanged stamp, unchanged content (as far as caches go).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Stamp {
    bytes: u64,
    modified_ms: u64,
}

pub(crate) fn stamp(path: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    let modified_ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    Some(Stamp {
        bytes: meta.len(),
        modified_ms,
    })
}

/// Asset facts already probed, by file, valid while the file's size and change time stay the
/// same. One memo belongs to one set of probes (a fake probe's answers are not a real one's).
#[derive(Debug, Default)]
pub struct ProbeMemo {
    audio: Mutex<HashMap<PathBuf, (Stamp, u64)>>,
    clips: Mutex<HashMap<PathBuf, (Stamp, ClipFacts)>>,
    /// Content fingerprints (the beat cache key), which read the whole file.
    fingerprints: Mutex<HashMap<PathBuf, (Stamp, String)>>,
    /// Quick content fingerprints (`vimmer_media::quick_fingerprint`: the media cache key, the
    /// speech sources' content).
    contents: Mutex<HashMap<PathBuf, (Stamp, String)>>,
}

fn memo_get<T: Clone>(
    map: &Mutex<HashMap<PathBuf, (Stamp, T)>>,
    path: &Path,
    s: Stamp,
) -> Option<T> {
    let map = map.lock().unwrap_or_else(|e| e.into_inner());
    map.get(path)
        .filter(|(k, _)| *k == s)
        .map(|(_, v)| v.clone())
}

fn memo_put<T>(map: &Mutex<HashMap<PathBuf, (Stamp, T)>>, path: &Path, s: Stamp, value: T) {
    let mut map = map.lock().unwrap_or_else(|e| e.into_inner());
    map.insert(path.to_path_buf(), (s, value));
}

// ---------------------------------------------------------------------------------------------
// Narration length index
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct IndexEntry {
    bytes: u64,
    modified_ms: u64,
    ms: u64,
}

#[derive(Debug, Serialize, Deserialize)]
struct IndexFile {
    version: u32,
    #[serde(default)]
    files: BTreeMap<String, IndexEntry>,
}

/// `generated/tts/lengths.json`: file name → (size, change time, length), so measuring a cached
/// narration clip needs no probe. A missing, unreadable or stale index only costs probes; it is
/// rewritten atomically when anything was probed or it could not be read.
struct LengthIndex {
    dir: PathBuf,
    files: BTreeMap<String, IndexEntry>,
    /// Entries probed in this run.
    fresh: BTreeMap<String, IndexEntry>,
    /// The file on disk could not be read as an index: rewrite it even without fresh entries.
    broken: bool,
}

/// Serializes rewrites of the index within this process (re-read, merge, write).
static INDEX_LOCK: Mutex<()> = Mutex::new(());

fn read_index(dir: &Path) -> (BTreeMap<String, IndexEntry>, bool) {
    match std::fs::read_to_string(dir.join(LENGTH_INDEX_FILE)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (BTreeMap::new(), false),
        Err(_) => (BTreeMap::new(), true),
        Ok(text) => match serde_json::from_str::<IndexFile>(&text) {
            Ok(index) if index.version == LENGTH_INDEX_VERSION => (index.files, false),
            _ => (BTreeMap::new(), true),
        },
    }
}

impl LengthIndex {
    fn load(dir: &Path) -> Self {
        let (files, broken) = read_index(dir);
        Self {
            dir: dir.to_path_buf(),
            files,
            fresh: BTreeMap::new(),
            broken,
        }
    }

    fn get(&self, name: &str, s: Stamp) -> Option<u64> {
        self.fresh
            .get(name)
            .or_else(|| self.files.get(name))
            .filter(|e| e.bytes == s.bytes && e.modified_ms == s.modified_ms)
            .map(|e| e.ms)
    }

    fn put(&mut self, name: &str, s: Stamp, ms: u64) {
        self.fresh.insert(
            name.to_string(),
            IndexEntry {
                bytes: s.bytes,
                modified_ms: s.modified_ms,
                ms,
            },
        );
    }

    /// Writes the index when something changed: what is on disk now (another writer may have
    /// added entries), plus this run's entries, minus entries whose file is gone. Failing to
    /// write only means probing again next time.
    fn save(&self) -> std::io::Result<bool> {
        if self.fresh.is_empty() && !self.broken {
            return Ok(false);
        }
        if !self.dir.is_dir() {
            return Ok(false);
        }
        let _guard = INDEX_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (mut files, _) = read_index(&self.dir);
        files.extend(self.fresh.iter().map(|(k, v)| (k.clone(), *v)));
        files.retain(|name, _| self.dir.join(name).is_file());
        let text = serde_json::to_string_pretty(&IndexFile {
            version: LENGTH_INDEX_VERSION,
            files,
        })
        .map_err(std::io::Error::other)?;
        write_atomic(&self.dir.join(LENGTH_INDEX_FILE), text.as_bytes())?;
        Ok(true)
    }
}

// ---------------------------------------------------------------------------------------------
// measure
// ---------------------------------------------------------------------------------------------

/// The measurement key of a narration: engine, voice and a digest of the spoken text (the
/// things that decide its length; the cache file name adds the scene id and, for Kokoro, the
/// model files). Equal in `Fast` and `Strict` for the same input.
pub fn speech_key(engine: TtsEngine, voice: &str, text: &str) -> String {
    format!("{}:{voice}:{:016x}", engine.as_str(), fnv1a(text))
}

/// The voice that speaks `job` with `engine` (the job's own engine, see `job_engine`), as the
/// render picks it. Pure: also when Kokoro cannot be located.
fn job_voice(engine: TtsEngine, scene_id: &str, job: &Job) -> String {
    match engine {
        TtsEngine::Say => say_voice(scene_id, job).0,
        TtsEngine::Kokoro => {
            resolve_kokoro_voice(job.voice.as_deref(), KokoroLang::from_text(&job.text)).0
        }
    }
}

/// Measures `timeline` (after `prepare`: a music pick already a file; staged or not) for
/// `resolve`. See the module docs for what each mode does.
///
/// Errors only where the render's narration step fails: in `Strict`, Kokoro needed but missing
/// or failing, a synthesis or a probe of a narration clip failing, cancellation. `Fast` does not
/// fail on media.
pub async fn measure(
    timeline: &VideoTimeline,
    env: &MeasureEnv,
    mode: MeasureMode,
) -> Result<Measured, SchedulerError> {
    let recognize = if env.recognize_speech {
        MeasureMode::Strict
    } else {
        mode
    };
    measure_with(timeline, env, mode, recognize).await
}

/// [`measure`] in `Fast` for everything but speech recognition, which runs for what is not
/// cached (no narration is synthesized: unsynthesized narration has nothing to recognize yet).
pub async fn recognize_speech(
    timeline: &VideoTimeline,
    env: &MeasureEnv,
) -> Result<Measured, SchedulerError> {
    measure_with(timeline, env, MeasureMode::Fast, MeasureMode::Strict).await
}

async fn measure_with(
    timeline: &VideoTimeline,
    env: &MeasureEnv,
    mode: MeasureMode,
    recognize: MeasureMode,
) -> Result<Measured, SchedulerError> {
    let mut out = Measured::default();
    let mut assets = Assets::new(env);

    measure_speech(timeline, env, mode, &mut out).await?;
    if mode == MeasureMode::Strict {
        env.ctx.check()?;
    }

    // Audio files: scene audio, voice-over, music.
    let mut audio: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for scene in &timeline.scenes {
        if let Some(a) = &scene.audio {
            audio
                .entry(a.source.clone())
                .or_default()
                .push(format!("scene `{}` audio", scene.id));
        }
    }
    for clip in &timeline.voiceover {
        audio
            .entry(clip.source.clone())
            .or_default()
            .push(format!("voice-over clip `{}`", clip.id));
    }
    if let Some(music) = &timeline.music {
        if !music.source_path().is_empty() {
            audio
                .entry(music.source_path().to_string())
                .or_default()
                .push("music".into());
        }
    }
    for (rel, used_by) in audio {
        match assets.audio_ms(&rel).await {
            Ok(ms) => {
                out.measurements.audio_ms.insert(rel, ms);
            }
            Err(p) => out.problems.push(p.with(rel, used_by)),
        }
    }

    // Video clips: scene backgrounds and video layers.
    let mut clips: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for scene in &timeline.scenes {
        if let Some(v) = &scene.video {
            clips
                .entry(v.src.clone())
                .or_default()
                .push(format!("scene `{}` video", scene.id));
        }
        for layer in &scene.layers {
            if let LayerContent::Video(v) = &layer.content {
                clips
                    .entry(v.src.clone())
                    .or_default()
                    .push(format!("scene `{}` layer `{}`", scene.id, layer.id));
            }
        }
    }
    for (rel, used_by) in clips {
        match assets.clip(&rel).await {
            Ok(facts) => {
                out.measurements.clips.insert(rel, facts);
            }
            Err(p) => out.problems.push(p.with(rel, used_by)),
        }
    }
    if mode == MeasureMode::Strict {
        env.ctx.check()?;
    }

    let (beats, status) = measure_beats(timeline, env, mode, &mut assets, &out.measurements).await;
    out.measurements.beats = beats;
    out.beats = status;
    if matches!(out.beats, BeatsStatus::Detected) {
        out.stats.beat_detections += 1;
    }

    let st = assets.stats;
    out.stats.probes += st.probes;
    out.stats.manifest_hits += st.manifest_hits;
    out.stats.memo_hits += st.memo_hits;

    // Words: what the speech says and when (after everything time depends on).
    crate::recognize::measure_words(timeline, env, recognize, &mut out).await?;
    if recognize == MeasureMode::Strict {
        env.ctx.check()?;
    }
    Ok(out)
}

/// Narration: one [`Measure`] per narrated scene, and its file in `audio_ms` when measured.
async fn measure_speech(
    timeline: &VideoTimeline,
    env: &MeasureEnv,
    mode: MeasureMode,
    out: &mut Measured,
) -> Result<(), SchedulerError> {
    let jobs = collect_jobs(timeline, None, &env.cfg.tts);
    debug_assert!(
        timeline
            .scenes
            .iter()
            .enumerate()
            .all(|(i, s)| vimmer_dsl::resolve::will_be_narrated(s)
                == jobs.iter().any(|j| j.index == i)),
        "narrate::collect_jobs and resolve::will_be_narrated disagree"
    );
    if jobs.is_empty() {
        return Ok(());
    }
    let cfg = &env.cfg;
    let dir = tts_dir(cfg);
    let mut index = LengthIndex::load(&dir);
    let mut warnings = Vec::new();
    // `Strict` calls `synthesize`, which gives the "$VIMMER_TTS is not an engine" warning itself
    // (as `narrate_scenes` did); asking here too would say it twice.
    let engine = match mode {
        MeasureMode::Strict => cfg.tts.resolve_engine(&mut Vec::new()),
        MeasureMode::Fast => cfg.tts.resolve_engine(&mut warnings),
    };

    // Each job's file, in job order (`None`: not in the cache and not made: estimate).
    let files: Vec<Option<Narrated>> = match mode {
        MeasureMode::Strict => {
            tokio::fs::create_dir_all(&dir).await?;
            let (made, _) = synthesize(
                timeline,
                &jobs,
                cfg,
                env.speech.clone(),
                &dir,
                &env.ctx,
                &mut warnings,
            )
            .await?;
            let mut by_index: HashMap<usize, Narrated> =
                made.into_iter().map(|f| (f.index, f)).collect();
            jobs.iter().map(|j| by_index.remove(&j.index)).collect()
        }
        MeasureMode::Fast => fast_files(timeline, &jobs, env, engine, &dir, &mut warnings, out),
    };
    out.warnings.extend(warnings);

    for (job, file) in jobs.iter().zip(files) {
        let scene = &timeline.scenes[job.index];
        let spoken_by = job_engine(engine, job);
        let voice = job_voice(spoken_by, &scene.id, job);
        let key = speech_key(spoken_by, &voice, &job.text);
        let measured = match file.filter(|f| mode == MeasureMode::Strict || f.cached) {
            Some(f) => {
                if !f.cached {
                    out.stats.synthesized += 1;
                }
                match file_length(&f, &mut index, env, &mut out.stats).await {
                    Ok(ms) => Some((ms, f.public_rel)),
                    // As the render: a clip that cannot be measured fails the narration step.
                    Err(e) if mode == MeasureMode::Strict => return Err(e),
                    Err(e) => {
                        out.notes.push(format!(
                            "scene `{}`: the cached narration `{}` could not be measured ({e}); its length is estimated",
                            scene.id, f.public_rel
                        ));
                        None
                    }
                }
            }
            None => None,
        };
        let measure = match measured {
            Some((ms, source)) => {
                out.measurements.audio_ms.insert(source.clone(), ms);
                Measure {
                    ms,
                    estimated: false,
                    key,
                    source: Some(source),
                }
            }
            None => {
                out.stats.estimated += 1;
                Measure {
                    ms: estimate_speech_ms(&job.text, SpeechLang::of(&job.text), spoken_by),
                    estimated: true,
                    key,
                    source: None,
                }
            }
        };
        out.measurements.speech.insert(scene.id.clone(), measure);
    }
    if let Err(e) = index.save() {
        out.notes.push(format!(
            "narration length index `{}` could not be written: {e}",
            dir.join(LENGTH_INDEX_FILE).display()
        ));
    }
    Ok(())
}

/// One narrated scene's cache file, as the render names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NarrationFile {
    pub scene: String,
    /// The measurement key ([`speech_key`]), as in `measurements.speech`.
    pub key: String,
    /// The cache file, relative to the public dir. `None`: its engine cannot be located here
    /// (Kokoro not installed), so it cannot be synthesized here either.
    pub public_rel: Option<String>,
    /// The file is there (its length is measured, not estimated).
    pub cached: bool,
}

/// Every narrated scene's cache file and whether it exists, without synthesizing or probing
/// anything (the names `Fast` measures by). For background synthesis (the desktop app): which
/// scenes are still estimated, which of them can be synthesized here, and which files to watch
/// for progress. `Some(reason)` in the second place when some scenes' engine cannot be located.
pub fn narration_files(
    timeline: &VideoTimeline,
    env: &MeasureEnv,
) -> (Vec<NarrationFile>, Option<String>) {
    let jobs = collect_jobs(timeline, None, &env.cfg.tts);
    if jobs.is_empty() {
        return (Vec::new(), None);
    }
    let dir = tts_dir(&env.cfg);
    let engine = env.cfg.tts.resolve_engine(&mut Vec::new());
    let mut scratch = Measured::default();
    let files = fast_files(timeline, &jobs, env, engine, &dir, &mut Vec::new(), &mut scratch);
    let out = jobs
        .iter()
        .zip(files)
        .map(|(job, file)| {
            let scene = &timeline.scenes[job.index];
            let spoken_by = job_engine(engine, job);
            let voice = job_voice(spoken_by, &scene.id, job);
            NarrationFile {
                scene: scene.id.clone(),
                key: speech_key(spoken_by, &voice, &job.text),
                cached: file.as_ref().is_some_and(|f| f.cached),
                public_rel: file.map(|f| f.public_rel),
            }
        })
        .collect();
    (out, scratch.notes.into_iter().next())
}

/// `Fast`: each job's cache file as the render would name it, without synthesizing. Kokoro
/// files need Kokoro located (its model files are part of the name); when it cannot be, those
/// scenes are estimated and a note says why.
fn fast_files(
    timeline: &VideoTimeline,
    jobs: &[Job],
    env: &MeasureEnv,
    engine: TtsEngine,
    dir: &Path,
    warnings: &mut Vec<String>,
    out: &mut Measured,
) -> Vec<Option<Narrated>> {
    let mut by_index: HashMap<usize, Narrated> = HashMap::new();
    let kokoro: Vec<Job> = jobs
        .iter()
        .filter(|j| job_engine(engine, j) == TtsEngine::Kokoro)
        .cloned()
        .collect();
    if !kokoro.is_empty() {
        match kokoro_files(timeline, &kokoro, &env.cfg, dir) {
            Ok(k) => {
                warnings.extend(k.notes);
                by_index.extend(k.files.into_iter().map(|f| (f.index, f)));
            }
            // When the timeline asked for Kokoro, the render will fail here: a warning that says
            // how to override it once, not just a note.
            Err(e) if env.cfg.tts.source == crate::options::Source::Timeline => warnings.push(format!(
                "Kokoro could not be located, so {} narrated scene(s) are estimated and the render will fail: {e}{}",
                kokoro.len(),
                crate::narrate::override_hint(&env.cfg.tts, TtsEngine::Kokoro)
            )),
            Err(e) => out.notes.push(format!(
                "Kokoro could not be located, so {} narrated scene(s) are estimated: {e}",
                kokoro.len()
            )),
        }
    }
    for job in jobs
        .iter()
        .filter(|j| job_engine(engine, j) == TtsEngine::Say)
    {
        let scene = &timeline.scenes[job.index];
        let (voice, warning) = say_voice(&scene.id, job);
        warnings.extend(warning);
        let file = say_file_name(&scene.id, &voice, &job.text);
        let path = dir.join(&file);
        by_index.insert(
            job.index,
            Narrated {
                index: job.index,
                public_rel: format!("generated/tts/{file}"),
                cached: path.exists(),
                path,
            },
        );
    }
    jobs.iter().map(|j| by_index.remove(&j.index)).collect()
}

/// A narration clip's length: from the index when its size and change time match, else probed
/// (and remembered).
async fn file_length(
    f: &Narrated,
    index: &mut LengthIndex,
    env: &MeasureEnv,
    stats: &mut MeasureStats,
) -> Result<u64, SchedulerError> {
    let name = f
        .path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let s = stamp(&f.path);
    if let Some(ms) = s.and_then(|s| index.get(&name, s)) {
        stats.index_hits += 1;
        return Ok(ms);
    }
    stats.probes += 1;
    let (probe, path) = (env.probe.clone(), f.path.clone());
    let ms = tokio::task::spawn_blocking(move || probe.duration_ms(&path))
        .await
        .map_err(|e| SchedulerError::Join(e.to_string()))??;
    if let Some(s) = s {
        index.put(&name, s, ms);
    }
    Ok(ms)
}

/// A file that could not be measured, before it is attached to its path.
struct Problem {
    code: &'static str,
    reason: String,
}

impl Problem {
    fn missing(file: &Path) -> Self {
        Self {
            code: "asset.missing",
            reason: format!("file not found: {}", file.display()),
        }
    }
    fn unreadable(reason: String) -> Self {
        Self {
            code: "asset.unreadable",
            reason,
        }
    }
    fn with(self, path: String, used_by: Vec<String>) -> FileProblem {
        FileProblem {
            code: self.code,
            path,
            used_by,
            reason: self.reason,
        }
    }
}

/// Asset lookups of one [`measure`] call: file location, the project's media list, the memo.
pub(crate) struct Assets<'a> {
    env: &'a MeasureEnv,
    /// Read on first use.
    manifest: Option<Option<Manifest>>,
    pub(crate) stats: MeasureStats,
}

impl<'a> Assets<'a> {
    pub(crate) fn new(env: &'a MeasureEnv) -> Self {
        Self {
            env,
            manifest: None,
            stats: MeasureStats::default(),
        }
    }

    /// The file `rel` names, found as the render finds it (`localize::find_in_asset_dirs`, else
    /// the public dir).
    pub(crate) fn locate(&self, rel: &str) -> PathBuf {
        find_in_asset_dirs(rel, &self.env.cfg).unwrap_or_else(|| self.env.cfg.public_dir.join(rel))
    }

    /// The media-list entry for `rel` when the file found is the project's own and the entry is
    /// current (same size and change time, not missing).
    fn manifest_entry(
        &mut self,
        rel: &str,
        file: &Path,
        s: Stamp,
    ) -> Option<vimmer_media::ManifestEntry> {
        let project = self.env.project_dir.as_deref()?;
        if project.join(rel) != file {
            return None;
        }
        let manifest = self
            .manifest
            .get_or_insert_with(|| match read_manifest(project) {
                ManifestRead::Read(m) => Some(m),
                ManifestRead::Absent | ManifestRead::Unreadable(_) => None,
            });
        manifest
            .as_ref()?
            .assets
            .iter()
            .find(|e| {
                e.path == rel && !e.missing && e.bytes == s.bytes && e.modified_ms == s.modified_ms
            })
            .cloned()
    }

    async fn audio_ms(&mut self, rel: &str) -> Result<u64, Problem> {
        let file = self.locate(rel);
        let Some(s) = stamp(&file) else {
            return Err(Problem::missing(&file));
        };
        if let Some(ms) = self
            .manifest_entry(rel, &file, s)
            .and_then(|e| e.duration_ms)
        {
            self.stats.manifest_hits += 1;
            return Ok(ms);
        }
        if let Some(ms) = memo_get(&self.env.memo.audio, &file, s) {
            self.stats.memo_hits += 1;
            return Ok(ms);
        }
        self.stats.probes += 1;
        let (probe, path) = (self.env.probe.clone(), file.clone());
        let ms = tokio::task::spawn_blocking(move || probe.duration_ms(&path))
            .await
            .map_err(|e| Problem::unreadable(e.to_string()))?
            .map_err(|e| Problem::unreadable(e.to_string()))?;
        memo_put(&self.env.memo.audio, &file, s, ms);
        Ok(ms)
    }

    async fn clip(&mut self, rel: &str) -> Result<ClipFacts, Problem> {
        let file = self.locate(rel);
        let Some(s) = stamp(&file) else {
            return Err(Problem::missing(&file));
        };
        if let Some(facts) = self.manifest_entry(rel, &file, s).and_then(|e| {
            Some(ClipFacts {
                duration_ms: e.duration_ms?,
                has_audio: e.has_audio?,
            })
        }) {
            self.stats.manifest_hits += 1;
            return Ok(facts);
        }
        if let Some(facts) = memo_get(&self.env.memo.clips, &file, s) {
            self.stats.memo_hits += 1;
            return Ok(facts);
        }
        self.stats.probes += 1;
        let (ffmpeg, path) = (self.env.cfg.ffmpeg.clone(), file.clone());
        let info = tokio::task::spawn_blocking(move || probe_video(&ffmpeg, &path))
            .await
            .map_err(|e| Problem::unreadable(e.to_string()))?
            .map_err(|e| Problem::unreadable(e.to_string()))?;
        let facts = ClipFacts {
            duration_ms: info.duration_ms,
            has_audio: info.has_audio,
        };
        memo_put(&self.env.memo.clips, &file, s, facts);
        Ok(facts)
    }

    /// A quick fingerprint of the content of the file `rel` names (its length and first and
    /// last MiB: the media cache's key), remembered by stamp. `None` when it cannot be read.
    pub(crate) async fn content(&mut self, rel: &str) -> Option<String> {
        let file = self.locate(rel);
        let s = stamp(&file)?;
        if let Some(key) = memo_get(&self.env.memo.contents, &file, s) {
            return Some(key);
        }
        let path = file.clone();
        let key = tokio::task::spawn_blocking(move || vimmer_media::quick_fingerprint(&path))
            .await
            .ok()?
            .ok()?;
        memo_put(&self.env.memo.contents, &file, s, key.clone());
        Some(key)
    }

    /// The beat cache key of a file (a fingerprint of all its bytes), remembered by stamp.
    async fn fingerprint(&mut self, file: &Path, s: Stamp) -> std::io::Result<String> {
        if let Some(key) = memo_get(&self.env.memo.fingerprints, file, s) {
            return Ok(key);
        }
        let path = file.to_path_buf();
        let key = tokio::task::spawn_blocking(move || vimmer_media::fingerprint(&path))
            .await
            .map_err(std::io::Error::other)??;
        memo_put(&self.env.memo.fingerprints, file, s, key.clone());
        Ok(key)
    }
}

/// The beats the render would snap to (`beatsync.rs::apply_beat_sync`, up to `beat_grid`, which
/// needs the resolved total length and is `resolve`'s). Low-confidence detections are returned
/// as they are, with their confidence: the render skips beat sync below
/// [`vimmer_media::LOW_CONFIDENCE`], and so must `resolve`.
async fn measure_beats(
    timeline: &VideoTimeline,
    env: &MeasureEnv,
    mode: MeasureMode,
    assets: &mut Assets<'_>,
    m: &Measurements,
) -> (Option<Beats>, BeatsStatus) {
    let Some(music) = &timeline.music else {
        return (None, BeatsStatus::Off);
    };
    if music.beat_sync_on().is_none() || timeline.scenes.len() < 2 {
        return (None, BeatsStatus::Off);
    }
    let rel = music.source_path();
    if let Some(grid) = &music.beats {
        // The render probes the file's length with the audio probe: the same number as `audio_ms`.
        let Some(&file_ms) = m.audio_ms.get(rel) else {
            return (
                None,
                BeatsStatus::Failed(format!("the music file `{rel}` could not be measured")),
            );
        };
        let file_ms = file_ms as f64;
        let beats = Beats {
            beats_ms: manual_beats(grid, file_ms),
            downbeat: 0,
            file_ms,
            confidence: 1.0,
        };
        return (Some(beats), BeatsStatus::Grid);
    }
    let file = assets.locate(rel);
    let Some(s) = stamp(&file) else {
        return (
            None,
            BeatsStatus::Failed(format!("music file not found: {}", file.display())),
        );
    };
    let cache_dir = env.cfg.public_dir.join("generated").join("beats");
    let cached = match assets.fingerprint(&file, s).await {
        Ok(key) => {
            let name = format!("{key}-v{}.txt", vimmer_media::beats::ALGORITHM_VERSION);
            std::fs::read_to_string(cache_dir.join(name))
                .ok()
                .and_then(|t| BeatAnalysis::from_cache_text(&t))
        }
        Err(e) => return (None, BeatsStatus::Failed(e.to_string())),
    };
    let (analysis, status) = match (cached, mode) {
        (Some(a), _) => (a, BeatsStatus::Cached),
        (None, MeasureMode::Fast) => return (None, BeatsStatus::Pending),
        (None, MeasureMode::Strict) => {
            let ffmpeg = env.cfg.ffmpeg.clone();
            let path = file.clone();
            let detected = tokio::task::spawn_blocking(move || {
                detect_beats_cached(&ffmpeg, &path, &cache_dir)
            })
            .await;
            match detected {
                Ok(Ok(a)) => (a, BeatsStatus::Detected),
                Ok(Err(e)) => return (None, BeatsStatus::Failed(e.to_string())),
                Err(e) => return (None, BeatsStatus::Failed(e.to_string())),
            }
        }
    };
    let beats = Beats {
        beats_ms: analysis.beats_ms,
        downbeat: analysis.downbeat,
        file_ms: analysis.duration_ms,
        confidence: analysis.confidence,
    };
    (Some(beats), status)
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use serde_json::json;
    use vimmer_dsl::resolve::{resolve, will_be_narrated};
    use vimmer_media::{MediaError, TtsEngine};

    use super::*;
    use crate::narrate::{narrate_scenes, TtsConfig};

    /// Writes `FAKE-TTS <ms>` (900 + 70 per character) and counts its calls.
    #[derive(Default)]
    struct CountingSpeech(AtomicUsize);
    impl Speech for CountingSpeech {
        fn synthesize(&self, text: &str, _voice: &str, out: &Path) -> Result<(), MediaError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            let ms = 900 + 70 * text.chars().count() as u64;
            std::fs::write(out, format!("FAKE-TTS {ms}\n{text}\n")).map_err(MediaError::from)
        }
    }

    /// Lengths: the `FAKE-TTS <ms>` record, `FAKE-AUDIO <ms>`, else 2000 for any other existing
    /// file (Kokoro's fake output). Counts its calls.
    #[derive(Default)]
    struct CountingProbe(AtomicUsize);
    impl AudioProbe for CountingProbe {
        fn duration_ms(&self, path: &Path) -> Result<u64, MediaError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            let bytes = std::fs::read(path)?;
            let head = String::from_utf8_lossy(&bytes[..bytes.len().min(64)]).into_owned();
            for tag in ["FAKE-TTS ", "FAKE-AUDIO "] {
                if let Some(rest) = head.strip_prefix(tag) {
                    let ms = rest.lines().next().unwrap_or("").trim();
                    return ms.parse().map_err(|_| MediaError::Probe {
                        path: path.display().to_string(),
                        reason: "bad fake record".into(),
                    });
                }
            }
            Ok(2_000)
        }
    }

    impl CountingSpeech {
        fn calls(&self) -> usize {
            self.0.load(Ordering::SeqCst)
        }
    }
    impl CountingProbe {
        fn calls(&self) -> usize {
            self.0.load(Ordering::SeqCst)
        }
    }

    /// A stand-in ffprobe that logs its runs: 2 s clips, `*-sound.mp4` with an audio track.
    const FAKE_FFPROBE: &str = r#"#!/bin/sh
echo run >> "$(dirname "$0")/ffprobe-runs.log"
for f; do :; done
[ -f "$f" ] || exit 1
audio=
case "$f" in *-sound.mp4) audio=',{"codec_type":"audio","codec_name":"aac"}';; esac
printf '{"streams":[{"codec_type":"video","codec_name":"h264","width":640,"height":360,"avg_frame_rate":"30/1","pix_fmt":"yuv420p"}%s],"format":{"duration":"2.000000"}}\n' "$audio"
"#;

    /// A stand-in ffmpeg that logs its runs and fails (decoding is never expected).
    const FAKE_FFMPEG: &str = r#"#!/bin/sh
echo run >> "$(dirname "$0")/ffmpeg-runs.log"
exit 1
"#;

    /// A stand-in Kokoro interpreter (as in `narrate.rs`): logs its runs, writes each `out`.
    const FAKE_PYTHON: &str = r#"#!/bin/sh
dir=$(dirname "$0")
echo run >> "$dir/python-runs.log"
for batch; do :; done
sed -n 's/.*"out": "\([^"]*\)".*/\1/p' "$batch" | while read -r out; do printf 'RIFF' > "$out"; done
"#;

    /// A stand-in ffmpeg for Kokoro's conversion: copies `-i` to the last argument.
    const FAKE_KOKORO_FFMPEG: &str = r#"#!/bin/sh
echo run >> "$(dirname "$0")/ffmpeg-runs.log"
while [ "$1" != "-i" ]; do shift; done
in=$2
for out; do :; done
cp "$in" "$out"
"#;

    fn executable(path: &Path, body: &str) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(path, body).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// A fresh sandbox: `public/`, `project/` (an asset dir with `media.json` later), `bin/`.
    struct Sandbox {
        root: PathBuf,
    }

    impl Sandbox {
        fn new(name: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("vimmer-measure-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            for d in ["public", "project/assets", "bin", "work"] {
                std::fs::create_dir_all(root.join(d)).unwrap();
            }
            executable(&root.join("bin/ffprobe"), FAKE_FFPROBE);
            executable(&root.join("bin/ffmpeg"), FAKE_FFMPEG);
            Self { root }
        }
        fn public(&self) -> PathBuf {
            self.root.join("public")
        }
        fn project(&self) -> PathBuf {
            self.root.join("project")
        }
        fn runs(&self, tool: &str) -> usize {
            std::fs::read_to_string(self.root.join(format!("bin/{tool}-runs.log")))
                .map(|s| s.lines().count())
                .unwrap_or(0)
        }
        fn cfg(&self) -> SchedulerConfig {
            let mut cfg = SchedulerConfig::new(
                self.root.join("work"),
                self.root.join("out.mp4"),
                self.root.clone(),
            );
            cfg.public_dir = self.public();
            cfg.asset_dirs = vec![self.project()];
            cfg.asset_dirs_first = true;
            cfg.ffmpeg = self.root.join("bin/ffmpeg");
            cfg.tts.engine = Some(TtsEngine::Say);
            cfg
        }
        fn env(&self, probe: &Arc<CountingProbe>, speech: &Arc<CountingSpeech>) -> MeasureEnv {
            let mut env = MeasureEnv::new(self.cfg(), probe.clone(), speech.clone());
            env.project_dir = Some(self.project());
            env
        }
        fn tts(&self) -> PathBuf {
            self.public().join("generated/tts")
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn timeline(value: serde_json::Value) -> VideoTimeline {
        serde_json::from_value(value).unwrap()
    }

    /// `n` scenes: every third has no narration, scene 1 has its own audio, scene 2 a clip; a
    /// voice-over clip and music with beat sync.
    fn big_timeline(n: usize) -> VideoTimeline {
        let scenes: Vec<_> = (0..n)
            .map(|i| {
                let mut s = json!({
                    "id": format!("s{i}"),
                    "duration_ms": 1500,
                    "text": format!("Scene number {i} says a few words"),
                });
                if i % 3 != 0 {
                    s["narration"] = json!({});
                }
                if i == 1 {
                    s["audio"] = json!({ "source": "assets/voice.wav" });
                }
                if i == 2 {
                    s["video"] = json!({ "src": "assets/clip-sound.mp4" });
                }
                s
            })
            .collect();
        timeline(json!({
            "fps": 30,
            "resolution": { "width": 1920, "height": 1080 },
            "scenes": scenes,
            "voiceover": [{ "id": "vo", "source": "assets/vo.wav", "start_ms": 0 }],
            "music": {
                "source": "assets/music.m4a",
                "beat_sync": { "enabled": true }
            }
        }))
    }

    /// The project's files for [`big_timeline`], and a beat cache for its music.
    fn write_assets(sb: &Sandbox) {
        let assets = sb.project().join("assets");
        std::fs::write(assets.join("voice.wav"), "FAKE-AUDIO 1800\n").unwrap();
        std::fs::write(assets.join("vo.wav"), "FAKE-AUDIO 4200\n").unwrap();
        std::fs::write(assets.join("music.m4a"), "FAKE-AUDIO 30000\nmusic\n").unwrap();
        std::fs::write(assets.join("clip-sound.mp4"), "FAKE-VIDEO\n").unwrap();
        let key = vimmer_media::fingerprint(&assets.join("music.m4a")).unwrap();
        let beats = sb.public().join("generated/beats");
        std::fs::create_dir_all(&beats).unwrap();
        let analysis = BeatAnalysis {
            bpm: 120.0,
            confidence: 0.9,
            beats_ms: vec![0.0, 500.0, 1000.0],
            downbeat: 1,
            duration_ms: 30_000.0,
        };
        std::fs::write(
            beats.join(format!(
                "{key}-v{}.txt",
                vimmer_media::beats::ALGORITHM_VERSION
            )),
            analysis.to_cache_text(),
        )
        .unwrap();
    }

    /// `media.json` for the project's current files, as the import pipeline writes it.
    fn write_manifest(sb: &Sandbox) {
        let mut assets = Vec::new();
        for (path, kind, ms, sound) in [
            ("assets/voice.wav", "audio", 1_800, true),
            ("assets/vo.wav", "audio", 4_200, true),
            ("assets/music.m4a", "audio", 30_000, true),
            ("assets/clip-sound.mp4", "video", 2_000, true),
        ] {
            let s = stamp(&sb.project().join(path)).unwrap();
            assets.push(json!({
                "id": format!("m_{:08x}", assets.len()), "path": path, "kind": kind, "key": "k",
                "bytes": s.bytes, "modifiedMs": s.modified_ms, "durationMs": ms, "hasAudio": sound,
            }));
        }
        std::fs::write(
            sb.project().join("media.json"),
            serde_json::to_string(&json!({ "version": 1, "assets": assets })).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn the_jobs_are_the_scenes_resolve_calls_narrated() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../fixtures");
        let mut checked = 0;
        for entry in std::fs::read_dir(fixtures).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".json") || name.starts_with("._") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(entry.path()) else {
                continue;
            };
            let Ok(t) = serde_json::from_str::<VideoTimeline>(&text) else {
                continue;
            };
            let jobs = collect_jobs(&t, None, &Default::default());
            for (i, s) in t.scenes.iter().enumerate() {
                assert_eq!(
                    will_be_narrated(s),
                    jobs.iter().any(|j| j.index == i),
                    "{name}: scene `{}`",
                    s.id
                );
            }
            checked += 1;
        }
        assert!(checked > 10, "{checked} fixtures");
    }

    /// `Strict` measures exactly what the render's narration step observes, and `resolve` with
    /// those measurements gives the lengths `narrate_scenes` gives.
    #[tokio::test]
    async fn strict_measures_what_narrate_scenes_observes() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../fixtures");
        for name in [
            "spoken-lines-demo",
            "music-ducking",
            "word-subtitles-demo",
            "word-subtitles-cross-scene",
            "beats-sfx-demo",
            "text-layout-demo",
            "video-narration-demo",
        ] {
            let text = std::fs::read_to_string(fixtures.join(format!("{name}.json"))).unwrap();
            let input: VideoTimeline = serde_json::from_str(&text).unwrap();

            let rendered_box = Sandbox::new(&format!("parity-r-{name}"));
            let speech = Arc::new(CountingSpeech::default());
            let probe = Arc::new(CountingProbe::default());
            let mut rendered = input.clone();
            let mut render_warnings = Vec::new();
            let narrated = narrate_scenes(
                &mut rendered,
                &rendered_box.cfg(),
                speech.clone(),
                probe.clone(),
                &RenderContext::silent(),
                &mut render_warnings,
            )
            .await
            .unwrap();

            let measured_box = Sandbox::new(&format!("parity-m-{name}"));
            let m_speech = Arc::new(CountingSpeech::default());
            let m_probe = Arc::new(CountingProbe::default());
            let env = measured_box.env(&m_probe, &m_speech);
            let got = measure(&input, &env, MeasureMode::Strict).await.unwrap();
            assert_eq!(got.measurements.speech.len(), narrated, "{name}");
            assert_eq!(got.stats.synthesized, narrated, "{name}");
            assert_eq!(m_speech.calls(), speech.calls(), "{name}: same synthesis");

            for (before, after) in input.scenes.iter().zip(&rendered.scenes) {
                let Some(m) = got.measurements.speech.get(&before.id) else {
                    assert!(!will_be_narrated(before), "{name}: `{}`", before.id);
                    continue;
                };
                let source = after.audio.as_ref().unwrap().source.clone();
                let observed = probe
                    .duration_ms(&rendered_box.public().join(&source))
                    .unwrap();
                assert_eq!(m.ms, observed, "{name}: `{}`", before.id);
                assert!(!m.estimated);
                assert_eq!(m.source.as_deref(), Some(source.as_str()), "{name}");
                assert_eq!(got.measurements.audio_ms.get(&source), Some(&observed));
            }

            let resolved = resolve(&input, &got.measurements);
            for (scene, r) in rendered.scenes.iter().zip(&resolved.scenes) {
                assert_eq!(scene.id, r.id);
                assert_eq!(r.ms, scene.duration_ms, "{name}: `{}`", scene.id);
                assert!(!r.estimated, "{name}");
            }
            for (scene, r) in rendered.scenes.iter().zip(&resolved.timeline.scenes) {
                assert_eq!(scene.audio, r.audio, "{name}: `{}`", scene.id);
            }
            // The render's warnings about voices are the measure's warnings.
            let voice_warnings: Vec<_> = render_warnings
                .iter()
                .filter(|w| !w.contains("was extended"))
                .cloned()
                .collect();
            assert_eq!(got.warnings, voice_warnings, "{name}");
        }
    }

    #[tokio::test]
    async fn fast_on_a_cold_cache_estimates_and_writes_nothing() {
        let sb = Sandbox::new("cold");
        write_assets(&sb);
        let speech = Arc::new(CountingSpeech::default());
        let probe = Arc::new(CountingProbe::default());
        let mut t = big_timeline(6);
        t.scenes[4].narration = Some(vimmer_dsl::Narration {
            voice: Some("zf_001".into()),
            text: Some("西安钟楼".into()),
        });
        let got = measure(&t, &sb.env(&probe, &speech), MeasureMode::Fast)
            .await
            .unwrap();
        assert_eq!(speech.calls(), 0);
        assert!(!sb.tts().exists(), "Fast creates no cache directory");
        let narrated: Vec<_> = t.scenes.iter().filter(|s| will_be_narrated(s)).collect();
        assert_eq!(got.measurements.speech.len(), narrated.len());
        assert_eq!(got.stats.estimated, narrated.len());
        for scene in narrated {
            let m = &got.measurements.speech[&scene.id];
            let text = scene.spoken_text().unwrap();
            assert!(m.estimated && m.source.is_none(), "{m:?}");
            assert_eq!(
                m.ms,
                estimate_speech_ms(text, SpeechLang::of(text), TtsEngine::Say)
            );
        }
        // `say` cannot speak a Kokoro voice: the render's warning, without synthesizing.
        assert!(
            got.warnings
                .iter()
                .any(|w| w.contains("`zf_001` is a Kokoro voice")),
            "{:?}",
            got.warnings
        );
        assert_eq!(got.beats, BeatsStatus::Cached);
    }

    /// `Strict`, then `Fast` with a fresh memo and the project's media list: the same values, all
    /// measured, and not one process (or fake) started. Also times `Fast` on 20 scenes.
    #[tokio::test]
    async fn fast_after_strict_is_measured_and_starts_nothing() {
        let sb = Sandbox::new("warm");
        write_assets(&sb);
        let t = big_timeline(20);

        let speech = Arc::new(CountingSpeech::default());
        let probe = Arc::new(CountingProbe::default());
        let strict_env = sb.env(&probe, &speech);
        let strict = measure(&t, &strict_env, MeasureMode::Strict).await.unwrap();
        let narrated = t.scenes.iter().filter(|s| will_be_narrated(s)).count();
        assert_eq!(speech.calls(), narrated);
        assert_eq!(strict.stats.synthesized, narrated);
        assert!(strict.problems.is_empty(), "{:?}", strict.problems);
        assert_eq!(strict.beats, BeatsStatus::Cached);
        assert_eq!(sb.runs("ffprobe"), 1, "the clip was probed once");
        assert!(sb.tts().join(LENGTH_INDEX_FILE).is_file());

        write_manifest(&sb);
        let speech2 = Arc::new(CountingSpeech::default());
        let probe2 = Arc::new(CountingProbe::default());
        let fast_env = sb.env(&probe2, &speech2);
        let ffprobe_before = sb.runs("ffprobe");
        let started = Instant::now();
        let fast = measure(&t, &fast_env, MeasureMode::Fast).await.unwrap();
        let first = started.elapsed();
        let mut times = Vec::new();
        for _ in 0..10 {
            let started = Instant::now();
            let again = measure(&t, &fast_env, MeasureMode::Fast).await.unwrap();
            times.push(started.elapsed());
            assert_eq!(again.measurements, fast.measurements);
        }
        times.sort();
        eprintln!(
            "measure(Fast), {} scenes, warm cache: first {first:?}, median of 10 {:?}, max {:?}",
            t.scenes.len(),
            times[5],
            times[9]
        );

        assert_eq!(fast.measurements, strict.measurements);
        assert!(fast.measurements.speech.values().all(|m| !m.estimated));
        assert_eq!(speech2.calls(), 0, "no synthesis");
        assert_eq!(probe2.calls(), 0, "no audio probe");
        assert_eq!(sb.runs("ffprobe"), ffprobe_before, "no ffprobe");
        assert_eq!(sb.runs("ffmpeg"), 0, "no ffmpeg");
        assert_eq!(fast.stats.probes, 0);
        assert_eq!(fast.stats.index_hits, narrated);
        assert_eq!(fast.stats.manifest_hits, 4);
        assert_eq!(fast.beats, BeatsStatus::Cached);
        assert!(times[5] < Duration::from_millis(500), "{times:?}");

        // Without a media list, the memo of the earlier run answers: still nothing probed.
        std::fs::remove_file(sb.project().join("media.json")).unwrap();
        let memo_run = measure(&t, &strict_env, MeasureMode::Fast).await.unwrap();
        assert_eq!(memo_run.measurements, strict.measurements);
        assert_eq!(memo_run.stats.probes, 0);
        assert_eq!(memo_run.stats.memo_hits, 4);

        // A changed file is probed again, a stale media-list entry is not trusted.
        write_manifest(&sb);
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(sb.project().join("assets/vo.wav"), "FAKE-AUDIO 5100\n").unwrap();
        let changed = measure(&t, &fast_env, MeasureMode::Fast).await.unwrap();
        assert_eq!(changed.measurements.audio_ms["assets/vo.wav"], 5_100);
        assert_eq!(changed.stats.probes, 1);
    }

    #[tokio::test]
    async fn the_length_index_survives_corruption_staleness_and_loss() {
        let sb = Sandbox::new("index");
        let t = timeline(json!({
            "fps": 30,
            "resolution": { "width": 1920, "height": 1080 },
            "scenes": (0..5).map(|i| json!({
                "id": format!("s{i}"), "duration_ms": 1000,
                "text": format!("Line {i}"), "narration": {}
            })).collect::<Vec<_>>(),
        }));
        let speech = Arc::new(CountingSpeech::default());
        let probe = Arc::new(CountingProbe::default());
        let env = sb.env(&probe, &speech);
        let strict = measure(&t, &env, MeasureMode::Strict).await.unwrap();
        assert_eq!(probe.calls(), 5);
        let index = sb.tts().join(LENGTH_INDEX_FILE);
        let read = || serde_json::from_str::<IndexFile>(&std::fs::read_to_string(&index).unwrap());
        assert_eq!(read().unwrap().files.len(), 5);

        let fast = |label: &'static str| {
            let env = env.clone();
            let t = t.clone();
            async move {
                let got = measure(&t, &env, MeasureMode::Fast).await.unwrap();
                assert!(
                    got.measurements.speech.values().all(|m| !m.estimated),
                    "{label}"
                );
                got
            }
        };

        for (label, garbage) in [
            ("corrupt", "{ not json"),
            ("other version", r#"{"version": 99, "files": {}}"#),
            ("not an object", "[1, 2, 3]"),
        ] {
            std::fs::write(&index, garbage).unwrap();
            let before = probe.calls();
            let got = fast(label).await;
            assert_eq!(got.measurements, strict.measurements, "{label}");
            assert_eq!(probe.calls() - before, 5, "{label}: probed again");
            assert_eq!(read().unwrap().files.len(), 5, "{label}: rewritten");
            let before = probe.calls();
            fast(label).await;
            assert_eq!(probe.calls(), before, "{label}: then hits");
        }

        // Lost.
        std::fs::remove_file(&index).unwrap();
        let before = probe.calls();
        fast("lost").await;
        assert_eq!(probe.calls() - before, 5);
        assert!(index.is_file());

        // Stale: one clip replaced with a different length (and size).
        let source = strict.measurements.speech["s2"].source.clone().unwrap();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(sb.public().join(&source), "FAKE-TTS 4321\nlonger\n").unwrap();
        let before = probe.calls();
        let got = fast("stale").await;
        assert_eq!(probe.calls() - before, 1, "only the changed clip");
        assert_eq!(got.measurements.speech["s2"].ms, 4_321);
        assert_eq!(
            got.measurements.speech["s1"],
            strict.measurements.speech["s1"]
        );

        // An entry whose clip is gone is dropped on the next write; that scene is estimated.
        let gone = strict.measurements.speech["s0"].source.clone().unwrap();
        std::fs::remove_file(sb.public().join(&gone)).unwrap();
        std::fs::write(&index, "garbage").unwrap();
        let got = measure(&t, &env, MeasureMode::Fast).await.unwrap();
        assert!(got.measurements.speech["s0"].estimated);
        let files = read().unwrap().files;
        assert_eq!(files.len(), 4);
        assert!(!files.keys().any(|k| gone.ends_with(k.as_str())));
        let leftovers: Vec<_> = std::fs::read_dir(sb.tts())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains(".part"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }

    #[tokio::test]
    async fn missing_and_unreadable_files_are_reported_not_fatal() {
        let sb = Sandbox::new("missing");
        std::fs::write(sb.project().join("assets/clip-sound.mp4"), "x").unwrap();
        std::fs::write(sb.project().join("assets/vo.wav"), "not a fake record").unwrap();
        // A probe that fails on that one.
        struct Picky;
        impl AudioProbe for Picky {
            fn duration_ms(&self, path: &Path) -> Result<u64, MediaError> {
                Err(MediaError::Probe {
                    path: path.display().to_string(),
                    reason: "no Duration line".into(),
                })
            }
        }
        let mut t = big_timeline(4);
        for s in &mut t.scenes {
            s.narration = None;
        }
        // A video layer on a file that is not there.
        t.scenes[3].layers = serde_json::from_value(json!([{
            "id": "pip", "kind": "video", "x": 0.5, "y": 0.5, "width": 0.5, "height": 0.5,
            "start_ms": 0, "end_ms": 1000, "src": "assets/nowhere.mp4"
        }]))
        .unwrap();
        for mode in [MeasureMode::Fast, MeasureMode::Strict] {
            let mut env = MeasureEnv::new(
                sb.cfg(),
                Arc::new(Picky),
                Arc::new(CountingSpeech::default()),
            );
            env.project_dir = Some(sb.project());
            let got = measure(&t, &env, mode).await.unwrap();
            let codes: Vec<_> = got
                .problems
                .iter()
                .map(|p| (p.code, p.path.as_str(), p.used_by.join(", ")))
                .collect();
            assert_eq!(
                codes,
                [
                    ("asset.missing", "assets/music.m4a", "music".to_string()),
                    (
                        "asset.unreadable",
                        "assets/vo.wav",
                        "voice-over clip `vo`".into()
                    ),
                    (
                        "asset.missing",
                        "assets/voice.wav",
                        "scene `s1` audio".into()
                    ),
                    (
                        "asset.missing",
                        "assets/nowhere.mp4",
                        "scene `s3` layer `pip`".into()
                    ),
                ],
                "{mode:?}"
            );
            assert!(got.measurements.audio_ms.is_empty());
            // The fake ffprobe read the 1-byte file as a 2 s clip with sound.
            assert_eq!(
                got.measurements.clips["assets/clip-sound.mp4"],
                ClipFacts {
                    duration_ms: 2_000,
                    has_audio: true
                }
            );
            assert!(
                matches!(got.beats, BeatsStatus::Failed(_)),
                "{:?}",
                got.beats
            );
        }
    }

    #[tokio::test]
    async fn beats_come_from_the_grid_the_cache_or_detection() {
        let sb = Sandbox::new("beats");
        write_assets(&sb);
        let speech = Arc::new(CountingSpeech::default());
        let probe = Arc::new(CountingProbe::default());
        let env = sb.env(&probe, &speech);

        // Hand-written grid: over the probed length of the file, as the render lays it.
        let mut t = big_timeline(3);
        t.music.as_mut().unwrap().beats = Some(vimmer_dsl::BeatGrid {
            bpm: 120.0,
            offset_ms: 100,
        });
        for mode in [MeasureMode::Fast, MeasureMode::Strict] {
            let got = measure(&t, &env, mode).await.unwrap();
            assert_eq!(got.beats, BeatsStatus::Grid);
            let beats = got.measurements.beats.unwrap();
            assert_eq!(beats.file_ms, 30_000.0);
            assert_eq!(beats.beats_ms.len(), 60);
            assert_eq!(beats.beats_ms[..2], [100.0, 600.0]);
            assert_eq!((beats.downbeat, beats.confidence), (0, 1.0));
        }

        // Cached detection.
        let t = big_timeline(3);
        let got = measure(&t, &env, MeasureMode::Fast).await.unwrap();
        assert_eq!(got.beats, BeatsStatus::Cached);
        assert_eq!(got.measurements.beats.unwrap().downbeat, 1);

        // Not cached: Fast leaves them pending, Strict detects (the fake ffmpeg cannot decode,
        // so detection fails and says so).
        std::fs::remove_dir_all(sb.public().join("generated/beats")).unwrap();
        let got = measure(&t, &env, MeasureMode::Fast).await.unwrap();
        assert_eq!(got.beats, BeatsStatus::Pending);
        assert!(got.measurements.beats.is_none());
        assert_eq!(sb.runs("ffmpeg"), 0);
        let got = measure(&t, &env, MeasureMode::Strict).await.unwrap();
        assert!(
            matches!(got.beats, BeatsStatus::Failed(_)),
            "{:?}",
            got.beats
        );
        assert_eq!(sb.runs("ffmpeg"), 1, "Strict tried to decode");

        // Off: beat sync off, or one scene.
        let mut off = big_timeline(3);
        off.music.as_mut().unwrap().beat_sync = None;
        assert_eq!(
            measure(&off, &env, MeasureMode::Strict)
                .await
                .unwrap()
                .beats,
            BeatsStatus::Off
        );
        let one = big_timeline(1);
        assert_eq!(
            measure(&one, &env, MeasureMode::Strict)
                .await
                .unwrap()
                .beats,
            BeatsStatus::Off
        );
    }

    fn kokoro_sandbox(name: &str) -> (Sandbox, SchedulerConfig) {
        let sb = Sandbox::new(name);
        let models = sb.root.join("models");
        std::fs::create_dir_all(&models).unwrap();
        for lang in [KokoroLang::Zh, KokoroLang::Ja, KokoroLang::En] {
            for f in lang.model_files() {
                std::fs::write(models.join(f), b"model").unwrap();
            }
        }
        executable(&sb.root.join("bin/python"), FAKE_PYTHON);
        executable(&sb.root.join("bin/ffmpeg"), FAKE_KOKORO_FFMPEG);
        let mut cfg = sb.cfg();
        cfg.tts = TtsConfig {
            engine: Some(TtsEngine::Kokoro),
            kokoro_python: Some(sb.root.join("bin/python")),
            kokoro_models: Some(models),
            kokoro_timeout: None,
            ..TtsConfig::default()
        };
        (sb, cfg)
    }

    fn three_languages() -> VideoTimeline {
        timeline(json!({
            "fps": 30,
            "resolution": { "width": 1920, "height": 1080 },
            "scenes": [
                { "id": "zh", "duration_ms": 1000, "text": "西安钟楼", "narration": { "voice": "Tingting" } },
                { "id": "ja", "duration_ms": 1000, "text": "桜が咲きました", "narration": { "voice": "jm_kumo" } },
                { "id": "en", "duration_ms": 1000, "text": "Hello", "narration": {} }
            ]
        }))
    }

    #[tokio::test]
    async fn kokoro_strict_batches_once_and_fast_reads_its_cache() {
        let (sb, cfg) = kokoro_sandbox("kokoro");
        let speech = Arc::new(CountingSpeech::default());
        let probe = Arc::new(CountingProbe::default());
        let mut env = MeasureEnv::new(cfg.clone(), probe.clone(), speech.clone());
        env.project_dir = Some(sb.project());
        let t = three_languages();

        let cold = measure(&t, &env, MeasureMode::Fast).await.unwrap();
        assert_eq!(sb.runs("python"), 0);
        assert!(cold.measurements.speech.values().all(|m| m.estimated));
        let ja = "桜が咲きました";
        assert_eq!(
            cold.measurements.speech["ja"].ms,
            estimate_speech_ms(ja, SpeechLang::Ja, TtsEngine::Kokoro)
        );
        // `zh` names a `say` voice: spoken (and estimated) by `say`.
        assert_eq!(
            cold.measurements.speech["zh"].ms,
            estimate_speech_ms("西安钟楼", SpeechLang::Zh, TtsEngine::Say)
        );

        let strict = measure(&t, &env, MeasureMode::Strict).await.unwrap();
        assert_eq!(
            sb.runs("python"),
            1,
            "one helper run for the whole timeline"
        );
        assert_eq!(speech.calls(), 1, "say speaks only the say voice");
        let keys = |m: &Measured| {
            m.measurements
                .speech
                .iter()
                .map(|(k, v)| (k.clone(), v.key.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            keys(&cold),
            keys(&strict),
            "the same key estimated or measured"
        );
        assert_eq!(
            strict.measurements.speech["en"].key,
            speech_key(TtsEngine::Kokoro, "af_heart", "Hello")
        );
        assert_eq!(
            strict.measurements.speech["zh"].key,
            speech_key(TtsEngine::Say, "Tingting", "西安钟楼")
        );
        assert!(strict.measurements.speech["en"]
            .source
            .as_deref()
            .unwrap()
            .starts_with("generated/tts/en-kokoro-"));

        // The render finds every file this made.
        let mut rendered = t.clone();
        narrate_scenes(
            &mut rendered,
            &cfg,
            speech.clone(),
            probe.clone(),
            &RenderContext::silent(),
            &mut Vec::new(),
        )
        .await
        .unwrap();
        assert_eq!(sb.runs("python"), 1);
        for s in &rendered.scenes {
            assert_eq!(
                s.audio.as_ref().map(|a| a.source.as_str()),
                strict.measurements.speech[&s.id].source.as_deref()
            );
        }

        let (python, ffmpeg, probes) = (sb.runs("python"), sb.runs("ffmpeg"), probe.calls());
        let fast = measure(&t, &env, MeasureMode::Fast).await.unwrap();
        assert_eq!(fast.measurements, strict.measurements);
        assert_eq!(
            (
                sb.runs("python"),
                sb.runs("ffmpeg"),
                probe.calls(),
                speech.calls()
            ),
            (python, ffmpeg, probes, 1),
            "nothing started"
        );

        // Kokoro not installed: Fast estimates its scenes and says why; the `say` scene is
        // still measured. Strict fails as the render does.
        let mut gone = env.clone();
        gone.cfg.tts.kokoro_python = Some(PathBuf::from("/nonexistent/python"));
        let fast = measure(&t, &gone, MeasureMode::Fast).await.unwrap();
        assert!(!fast.measurements.speech["zh"].estimated);
        assert!(fast.measurements.speech["en"].estimated);
        assert!(
            fast.notes
                .iter()
                .any(|n| n.contains("Kokoro could not be located")),
            "{:?}",
            fast.notes
        );
        let err = measure(&t, &gone, MeasureMode::Strict).await.unwrap_err();
        assert!(matches!(err, SchedulerError::Narration(_)), "{err:?}");
        // The timeline asked for Kokoro: a warning (the render will fail) with the override.
        gone.cfg.tts.source = crate::options::Source::Timeline;
        let fast = measure(&t, &gone, MeasureMode::Fast).await.unwrap();
        assert!(fast.notes.iter().all(|n| !n.contains("Kokoro could not be located")));
        assert!(
            fast.warnings.iter().any(|w| w.contains("the render will fail") && w.contains("`--tts say`")),
            "{:?}",
            fast.warnings
        );
    }
}
