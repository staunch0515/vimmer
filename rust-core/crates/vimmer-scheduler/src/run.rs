use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
};

use tokio::{sync::Semaphore, task::JoinSet};
use vimmer_dsl::{validate, ValidationError, VideoTimeline};
use vimmer_media::{normalize_image, AudioProbe, MediaError, Speech};

use crate::control::{Progress, RenderContext};
use crate::narrate::TtsConfig;
use crate::plan::{chunk_props, plan_chunks, Chunk, DEFAULT_CHUNK_MS};
use crate::wordsubs::WordSubtitleConfig;

#[derive(Debug, thiserror::Error)]
pub enum SchedulerError {
    #[error("timeline is invalid: {}", join(.0))]
    Invalid(Vec<ValidationError>),
    #[error(transparent)]
    Media(#[from] MediaError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("render of chunk {chunk} failed: {stderr}")]
    RenderFailed { chunk: usize, stderr: String },
    #[error("ffmpeg concat failed: {0}")]
    Concat(String),
    #[error("background task panicked: {0}")]
    Join(String),
    #[error("render cancelled")]
    Cancelled,
    /// `asset:` references that name no file: no project media list, an unknown id, or a file
    /// missing from the project (`vimmer_dsl::media_ref::RefError` texts).
    #[error("{}", .0.join("; "))]
    AssetRefs(Vec<String>),
    #[error("music file not found: {0}")]
    MusicMissing(String),
    #[error("{0}")]
    MusicPick(String),
    #[error("mixing audio failed: {0}")]
    Mix(String),
    #[error("{what}: {message}")]
    Video { what: String, message: String },
    /// Narration cannot be made (Kokoro is needed but missing or failing).
    #[error("{0}")]
    Narration(String),
    #[error("voice-over clip `{clip}`: file not found: {path}")]
    VoiceoverMissing { clip: String, path: String },
    #[error("brand {what}: file not found: {path}")]
    BrandAssetMissing { what: String, path: String },
    #[error("scene `{scene}` sound effect {index}: file not found: {path}")]
    SfxMissing {
        scene: String,
        index: usize,
        path: String,
    },
    #[error("scene `{scene}` layer `{layer}`: file not found: {path}")]
    LayerAssetMissing {
        scene: String,
        layer: String,
        path: String,
    },
    /// What `measure(Strict)` could not have, where the render needs it: the beats (detection
    /// failed) or a file's length (the probe failed). The message is the detection's or probe's
    /// own (`MediaError`'s text).
    #[error("{0}")]
    Measure(String),
    /// Time changed after `resolve` decided it (`docs/P1-时间解析设计.md` B.1 "渲染不得再改时间"):
    /// a bug in a later stage. Never retried, never smoothed over.
    #[error("time changed after it was resolved: scene `{scene}` {detail}")]
    TimeDrift { scene: String, detail: String },
    /// The time measured for the render differs from what the editor showed (`cfg.seen`) more
    /// than the render may accept on its own (design B.1, C.4 decision 2). Raised before anything
    /// is rendered; the measurements are in the caches, so resolving again shows the new time.
    #[error("{0}")]
    NeedsReview(Box<crate::resolution::TimeReview>),
    /// Before mixing, an audio file's length differs from what `measure` found by more than a
    /// frame (design B.1, the third check): the file changed during the render.
    #[error("audio file `{path}` is {probed_ms} ms long now, but it measured {measured_ms} ms when the render resolved its time; it changed during the render (render again)")]
    AudioDrift {
        path: String,
        measured_ms: u64,
        probed_ms: u64,
    },
}

/// Replaces `music.pick` by the chosen library track, noting which one and why.
pub fn resolve_music(
    timeline: &mut VideoTimeline,
    public_dir: &Path,
    notes: &mut Vec<String>,
    warnings: &mut Vec<String>,
) -> Result<(), SchedulerError> {
    if timeline.music.as_ref().is_none_or(|m| m.pick.is_none()) {
        return Ok(());
    }
    let pick_error = |e: vimmer_dsl::LibraryError| SchedulerError::MusicPick(e.to_string());
    let (library, missing) = vimmer_dsl::MusicLibrary::load(public_dir).map_err(pick_error)?;
    if !missing.is_empty() {
        warnings.push(format!(
            "music library: file missing for {}; picking among the others",
            missing.join(", ")
        ));
    }
    if let Some(choice) = vimmer_dsl::resolve_music_pick(timeline, &library).map_err(pick_error)? {
        notes.push(format!(
            "music: {} ({}) - {}",
            choice.track.source(),
            choice.track.title,
            choice.reason
        ));
    }
    Ok(())
}

fn join(errors: &[ValidationError]) -> String {
    errors
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

#[derive(Debug, Clone)]
pub struct SchedulerConfig {
    /// Scratch space for chunk props, chunk renders and the concat list.
    pub work_dir: PathBuf,
    /// Final MP4 path.
    pub output: PathBuf,
    /// Remotion project root (contains `package.json` and `src/index.ts`).
    pub remotion_dir: PathBuf,
    /// The Node that runs Remotion's command line (`node_modules/@remotion/cli/remotion-cli.js`).
    /// `None`: `npx remotion` from the PATH (the source tree).
    pub node: Option<PathBuf>,
    /// Remotion public dir. Image and audio sources are relative to it; normalized
    /// images are written to `<public_dir>/generated/`.
    pub public_dir: PathBuf,
    /// Extra folders an asset path may be found in (a Studio project, the timeline's own
    /// folder). Files found there are staged into the public dir (see `localize.rs`). Empty:
    /// every path is relative to `public_dir`, as it always was.
    pub asset_dirs: Vec<PathBuf>,
    /// `true`: a file in `asset_dirs` wins over the same path in `public_dir` (a Studio
    /// project). `false`: `asset_dirs` only supply paths that `public_dir` does not have.
    pub asset_dirs_first: bool,
    pub chunk_ms: u64,
    pub preprocess_concurrency: usize,
    pub render_concurrency: usize,
    pub ffmpeg: PathBuf,
    /// PATH for child processes. Set this when the parent's PATH is minimal (e.g. a GUI app).
    pub child_path: Option<String>,
    /// Word-by-word subtitle timing for synthesized narration (on by default).
    pub word_subtitles: WordSubtitleConfig,
    /// Narration engine: Kokoro unless chosen here (`RenderOptions::config`: a flag, else the
    /// timeline's `settings.tts.engine`) or by `$VIMMER_TTS`.
    pub tts: TtsConfig,
    /// The narrator avatar: show ready clips (default), require them, off, or generate/status
    /// only (see `avatar.rs`).
    pub avatar: crate::avatar::AvatarConfig,
    /// The time the editor showed (`--expect` in the CLI). When set, the measured time is
    /// compared with it before rendering ([`crate::resolution::compare_seen`]): small changes of
    /// estimated scenes go on and are reported ([`RunReport::time_changes`]), anything else stops
    /// with [`SchedulerError::NeedsReview`]. `None`: render the measured time (as always).
    pub seen: Option<crate::resolution::SeenDigest>,
    /// Rendered chunks are kept and reused (`chunk_cache.rs`); [`ChunkCacheConfig::disabled`]
    /// renders every chunk and keeps none.
    pub chunk_cache: crate::chunk_cache::ChunkCacheConfig,
    /// Renders chunks instead of the Remotion CLI (tests). `None`: `npx remotion render`.
    pub chunk_renderer: Option<ChunkRenderer>,
}

/// One chunk to render: Remotion's props file, the MP4 to write, and its frames.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderJob {
    pub index: usize,
    pub props: PathBuf,
    pub out: PathBuf,
    pub frame_count: u32,
    pub fps: u32,
    pub width: u32,
    pub height: u32,
}

/// A chunk renderer other than the Remotion CLI. `id` stands for the browser in the cache key
/// (see `chunk_cache::RenderEnv::renderer`): two renderers with the same id must draw the same
/// pixels for the same job.
#[derive(Clone)]
pub struct ChunkRenderer {
    pub id: String,
    pub render: RenderFn,
}

/// Renders one job: `Err(message)` when it fails.
pub type RenderFn = Arc<dyn Fn(&RenderJob) -> Result<(), String> + Send + Sync>;

impl std::fmt::Debug for ChunkRenderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChunkRenderer").field("id", &self.id).finish()
    }
}

impl SchedulerConfig {
    pub fn new(work_dir: PathBuf, output: PathBuf, remotion_dir: PathBuf) -> Self {
        let public_dir = remotion_dir.join("public");
        Self {
            work_dir,
            output,
            remotion_dir,
            node: None,
            public_dir,
            asset_dirs: Vec::new(),
            asset_dirs_first: false,
            chunk_ms: DEFAULT_CHUNK_MS,
            preprocess_concurrency: 4,
            render_concurrency: 2,
            ffmpeg: PathBuf::from("ffmpeg"),
            child_path: None,
            word_subtitles: WordSubtitleConfig::default(),
            tts: TtsConfig::default(),
            avatar: crate::avatar::AvatarConfig::default(),
            seen: None,
            chunk_cache: crate::chunk_cache::ChunkCacheConfig::default(),
            chunk_renderer: None,
        }
    }
}

impl SchedulerConfig {
    /// A Studio project's own files are found first, before the public dir's (a project render,
    /// and everything that resolves or checks a project as it renders).
    pub fn project_files_first(&mut self, project: PathBuf) {
        self.asset_dirs = vec![project];
        self.asset_dirs_first = true;
    }

    /// The same config with `work_dir`, `output`, `remotion_dir` and `public_dir` made absolute
    /// against the current directory (without touching the filesystem).
    pub fn absolutized(mut self) -> Result<Self, SchedulerError> {
        for path in [
            &mut self.work_dir,
            &mut self.output,
            &mut self.remotion_dir,
            &mut self.public_dir,
        ] {
            *path = std::path::absolute(&*path)?;
        }
        for dir in &mut self.asset_dirs {
            *dir = std::path::absolute(&*dir)?;
        }
        Ok(self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunReport {
    pub output: PathBuf,
    pub chunks: usize,
    pub normalized_images: usize,
    /// Video clip files (pictures and sounds) encoded by this render; cached ones are not counted.
    pub encoded_videos: usize,
    pub warnings: Vec<String>,
    /// What the render did that is worth a line in the log (beat sync results).
    pub notes: Vec<String>,
    /// The narrator avatar's clips (empty without an avatar).
    pub avatar: Vec<crate::avatar::RunStatus>,
    /// With `cfg.seen`: the scenes whose measured length differs from the one shown, within the
    /// tolerance (the render went on). `None` without `cfg.seen` or when nothing differed.
    pub time_changes: Option<crate::resolution::TimeChanges>,
    /// Chunks taken from the render cache; `chunks - reused_chunks` were rendered.
    pub reused_chunks: usize,
}

impl RunReport {
    /// Chunks rendered by this render (not reused).
    pub fn rendered_chunks(&self) -> usize {
        self.chunks - self.reused_chunks
    }

    /// 「复用 9 块，渲染 3 块」.
    pub fn chunk_line(&self) -> String {
        format!("Reused {} chunks, rendered {}", self.reused_chunks, self.rendered_chunks())
    }
}

/// Renders a whole timeline to one MP4, without progress reporting or cancellation.
pub async fn render_timeline(
    timeline: VideoTimeline,
    cfg: SchedulerConfig,
    probe: Arc<dyn AudioProbe>,
    speech: Arc<dyn Speech>,
) -> Result<RunReport, SchedulerError> {
    render_timeline_with(timeline, cfg, probe, speech, RenderContext::silent()).await
}

/// Renders a whole timeline, reporting progress and honouring cancellation through `ctx`.
pub async fn render_timeline_with(
    timeline: VideoTimeline,
    cfg: SchedulerConfig,
    probe: Arc<dyn AudioProbe>,
    speech: Arc<dyn Speech>,
    ctx: RenderContext,
) -> Result<RunReport, SchedulerError> {
    // Remotion runs inside `remotion_dir`, so a relative props or output path handed to it
    // would resolve against the wrong directory. Anchor every path at our own cwd first.
    let cfg = cfg.absolutized()?;
    let RenderPlan {
        timeline,
        chunks,
        placements,
        clip_ms,
        has_sfx,
        normalized_images,
        encoded_videos,
        warnings,
        notes,
        avatar,
        stopped_early,
        resolved: _,
        time_changes,
    } = plan_render(timeline, &cfg, probe, speech, &ctx).await?;
    if stopped_early {
        return Ok(RunReport {
            output: cfg.output.clone(),
            chunks: 0,
            normalized_images,
            encoded_videos,
            warnings,
            notes,
            avatar,
            time_changes,
            reused_chunks: 0,
        });
    }
    let mut warnings = warnings;

    ctx.emit(Progress::Stage {
        name: "Rendering video".into(),
    });
    let (rendered, reused_chunks) =
        render_chunks(&timeline, &chunks, &cfg, &ctx, &mut warnings).await?;

    ctx.emit(Progress::Stage {
        name: "Joining segments".into(),
    });
    // Chunks are rendered without audio; the whole soundtrack is mixed once, from the timeline,
    // so the audio never drifts at a seam (see audio.rs).
    let joined = cfg.work_dir.join("joined.mp4");
    concat(&rendered, &joined, &cfg, &ctx).await?;
    if let Some(parent) = cfg.output.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    ctx.emit(Progress::Stage {
        name: "Mixing audio".into(),
    });
    let mixed = crate::audio::mux_soundtrack(
        &timeline,
        &placements,
        &clip_ms,
        has_sfx,
        &joined,
        &cfg.output,
        &cfg,
        &ctx,
    )
    .await?;
    if !mixed {
        tokio::fs::copy(&joined, &cfg.output).await?;
    }
    let _ = tokio::fs::remove_file(&joined).await;

    ctx.emit(Progress::Done {
        output: cfg.output.display().to_string(),
    });
    Ok(RunReport {
        output: cfg.output.clone(),
        chunks: chunks.len(),
        normalized_images,
        encoded_videos,
        warnings,
        notes,
        avatar,
        time_changes,
        reused_chunks,
    })
}

/// Everything a render decides before Remotion runs: the final timeline (narrated, beat-synced,
/// subtitled, paged, images and clips prepared, avatar attached), its chunks and the planned
/// soundtrack. [`render_timeline_with`] renders exactly this; the golden tests snapshot it.
#[derive(Debug, Clone)]
pub struct RenderPlan {
    pub timeline: VideoTimeline,
    pub chunks: Vec<Chunk>,
    /// Every sound to mix, in mix order, and the audible length of each (0: does not duck).
    pub placements: Vec<crate::audio::Placement>,
    pub clip_ms: Vec<u64>,
    pub has_sfx: bool,
    pub normalized_images: usize,
    pub encoded_videos: usize,
    pub warnings: Vec<String>,
    pub notes: Vec<String>,
    pub avatar: Vec<crate::avatar::RunStatus>,
    /// The avatar mode stops before rendering (see `AvatarMode::stops_early`): `chunks` is empty
    /// and the voice-over and sound effects are not planned.
    pub stopped_early: bool,
    /// What `measure(Strict)` + `resolve` decided. The same value
    /// [`crate::resolution::resolve_without_render`] gives outside a render.
    pub resolved: vimmer_dsl::resolve::ResolvedTimeline,
    /// With `cfg.seen`: what differs from the time shown, within the tolerance.
    pub time_changes: Option<crate::resolution::TimeChanges>,
}

/// What `measure(Strict)` + `resolve` decided for a render.
struct Resolution {
    measured: crate::measure::Measured,
    resolved: vimmer_dsl::resolve::ResolvedTimeline,
    /// `cfg.seen` compared: the accepted differences.
    time_changes: Option<crate::resolution::TimeChanges>,
}

/// The part of [`render_timeline_with`] before the chunks are rendered. `cfg` must be
/// absolutized ([`SchedulerConfig::absolutized`]). Time is decided once, by `measure(Strict)` +
/// `resolve` ([`resolve_time`]); the stages after it only materialize it.
pub async fn plan_render(
    mut timeline: VideoTimeline,
    cfg: &SchedulerConfig,
    probe: Arc<dyn AudioProbe>,
    speech: Arc<dyn Speech>,
    ctx: &RenderContext,
) -> Result<RenderPlan, SchedulerError> {
    let (mut cfg, ctx) = (cfg.clone(), ctx.clone());
    // Files named by id become their current paths before anything reads a path.
    let mut id_notes = Vec::new();
    crate::localize::resolve_asset_ids(&mut timeline, &cfg.asset_dirs, &mut id_notes)?;
    // Which scene audio files are recordings is read from their paths, before staging renames
    // them (word subtitles time recordings like narration).
    cfg.word_subtitles.recorded_scenes = crate::wordsubs::recorded_scenes(&timeline);
    ctx.emit(Progress::Stage {
        name: "Checking timeline".into(),
    });
    // Template scenes become ordinary layers first; everything below sees the expanded timeline.
    if let Err(errors) = vimmer_dsl::expand(&mut timeline) {
        return Err(SchedulerError::Invalid(
            errors
                .into_iter()
                .map(|e| ValidationError::BadTemplate {
                    scene: e.scene,
                    message: e.message,
                })
                .collect(),
        ));
    }
    validate(&timeline).map_err(SchedulerError::Invalid)?;
    // Before staging rewrites paths: the same signature `vimmer check` computes.
    let avatar_signature = vimmer_dsl::avatar_plan_signature(&timeline);
    tokio::fs::create_dir_all(&cfg.work_dir).await?;
    let mut warnings = Vec::new();
    let mut notes = id_notes;
    ctx.check()?;

    // Files of a project (or next to the timeline) are staged into the public dir and their
    // paths rewritten; from here on every asset path is relative to `public_dir`. Without
    // `asset_dirs`, or without a file found there, this changes nothing.
    crate::localize::stage_assets(&mut timeline, &cfg, &mut notes)?;

    // A music pick becomes a file (and, with beat sync, the track's beat grid) before anything
    // reads the music.
    resolve_music(&mut timeline, &cfg.public_dir, &mut notes, &mut warnings)?;

    if let Some(music) = &timeline.music {
        let path = cfg.public_dir.join(music.source_path());
        if !path.is_file() {
            return Err(SchedulerError::MusicMissing(path.display().to_string()));
        }
    }

    check_brand_assets(&timeline, &cfg.public_dir)?;

    // Layer images and icons are drawn as they are (not normalized), so only their presence is
    // checked here; a missing file would otherwise fail inside the renderer.
    for scene in &timeline.scenes {
        for layer in &scene.layers {
            if let Some(src) = layer.content.asset() {
                let path = cfg.public_dir.join(src);
                if !path.is_file() {
                    return Err(SchedulerError::LayerAssetMissing {
                        scene: scene.id.clone(),
                        layer: layer.id.clone(),
                        path: path.display().to_string(),
                    });
                }
            }
        }
    }

    crate::video::check_scene_videos(&timeline, &cfg)?;
    check_sfx_files(&timeline, &cfg.public_dir)?;
    check_voiceover_files(&timeline, &cfg.public_dir)?;

    // Time is decided here, once: scene lengths (narration), beat sync, clip plans, text pages,
    // word timing and derived subtitles. The stages below only materialize it, and the guard
    // after them checks that they did not change a scene's frames.
    let r = resolve_time(
        &mut timeline,
        &cfg,
        probe.clone(),
        speech,
        &ctx,
        &mut warnings,
        &mut notes,
    )
    .await?;

    // Word timing, derived subtitles and text pages are `resolve`'s: the timeline already has
    // them, from the words `measure` recognized (or found cached). The render says what they
    // said, in the order the render always said it.
    warnings.extend(issue_messages(&r.resolved, "subtitles.stale_words"));
    warnings.extend(r.measured.recognition.speech_warnings.iter().cloned());
    notes.extend(issue_messages(&r.resolved, "subtitles.on_screen"));
    notes.extend(r.measured.recognition.speech_notes.iter().cloned());
    warnings.extend(issues_of(&r.resolved, &["subtitles.heard_nothing", "subtitles.no_match"]));
    warnings.extend(issue_messages(&r.resolved, "subtitles.dropped"));
    notes.extend(r.resolved.scenes.iter().filter_map(|s| s.pages_note.clone()));

    ctx.emit(Progress::Stage {
        name: "Preparing images".into(),
    });
    let normalized_images = preprocess_images(&mut timeline, &cfg, &ctx).await?;
    // Clips are encoded exactly as `resolve` planned them, for their final length.
    let (encoded_videos, clip_sounds) =
        crate::video::preprocess_videos(&mut timeline, &cfg, &ctx, &mut warnings, &r.resolved)
            .await?;

    // Speech in the clips themselves (outside footage with someone talking): `resolve` subtitled
    // it (from the clips' own sound, mapped through their plans); the render reports it here.
    warnings.extend(r.measured.recognition.clip_warnings.iter().cloned());
    warnings.extend(issues_of(
        &r.resolved,
        &["clip_speech.heard_nothing", "clip_speech.no_match", "clip_speech.dropped"],
    ));

    ctx.emit(Progress::Stage {
        name: "Checking audio".into(),
    });
    let mut placements = crate::audio::place_scene_audio(&timeline);
    let (mut clip_ms, mut probed) = check_audio(
        &timeline,
        &placements,
        &cfg,
        probe.clone(),
        &mut warnings,
        &ctx,
    )
    .await?;
    // Video clip sounds go after the scene audio, so a timeline without them mixes as before.
    let (sound_placements, sound_ms) = crate::audio::place_clip_sounds(&timeline, &clip_sounds);
    placements.extend(sound_placements);
    clip_ms.extend(sound_ms);
    // The voice-over track next: it ducks the music like narration. Without one, nothing changes.
    let voiceover_ms = probe_voiceover(&timeline, &cfg, probe.clone(), &mut warnings, &ctx).await?;
    // The mix uses these lengths: they must be the ones the time was resolved with (B.1, third
    // check), so a file replaced during the render fails here, naming it.
    probed.extend(
        timeline
            .voiceover
            .iter()
            .map(|c| c.source.clone())
            .zip(voiceover_ms.iter().copied()),
    );
    check_mix_lengths(&probed, &r.measured.measurements.audio_ms, timeline.fps, &cfg.public_dir)?;
    let (voiceover, voiceover_audible) = crate::audio::place_voiceover(&timeline, &voiceover_ms);
    // The narrator avatar follows the speech: narration and scene audio, and the voice-over.
    // Without an avatar this does nothing.
    let speech: Vec<_> = crate::audio::place_scene_audio(&timeline)
        .into_iter()
        .chain(voiceover.iter().cloned())
        .collect();
    let avatar = crate::avatar::apply(
        &mut timeline,
        &speech,
        avatar_signature.as_deref(),
        &cfg,
        &ctx,
        &mut warnings,
    )
    .await?;
    // The last stage that writes the timeline is done: no scene may have other frames than
    // `resolve` gave it (B.1 "渲染不得再改时间").
    check_no_time_drift(&timeline, &r.resolved)?;
    if cfg.avatar.mode.stops_early() {
        return Ok(RenderPlan {
            timeline,
            chunks: Vec::new(),
            placements,
            clip_ms,
            has_sfx: false,
            normalized_images,
            encoded_videos,
            warnings,
            notes,
            avatar,
            stopped_early: true,
            resolved: r.resolved,
            time_changes: r.time_changes,
        });
    }
    placements.extend(voiceover);
    clip_ms.extend(voiceover_audible);
    // Sound effects last; only those with `duck_music` count toward ducking.
    let sfx = crate::audio::place_sfx(&timeline);
    let has_sfx = !sfx.is_empty();
    for (p, ducks) in sfx {
        let ms = if ducks {
            let path = cfg.public_dir.join(&p.source);
            let probe = probe.clone();
            tokio::task::spawn_blocking(move || probe.duration_ms(&path))
                .await
                .map_err(|e| SchedulerError::Join(e.to_string()))??
        } else {
            0
        };
        placements.push(p);
        clip_ms.push(ms);
    }

    let chunks = plan_chunks(&timeline, cfg.chunk_ms);
    Ok(RenderPlan {
        timeline,
        chunks,
        placements,
        clip_ms,
        has_sfx,
        normalized_images,
        encoded_videos,
        warnings,
        notes,
        avatar,
        stopped_early: false,
        resolved: r.resolved,
        time_changes: r.time_changes,
    })
}

/// The render's time stage: `measure(Strict)` (synthesis, probes and beat detection, with the
/// render's progress and cancel) and `resolve` of the prepared timeline, which then becomes
/// `resolve`'s timeline: narration attached, scenes stretched, cuts on the beat, user subtitles
/// moved with them, pages and word timing set, derived subtitles made.
///
/// It says what happened in the order and words renders always used: the narration warnings
/// and `scene … was extended`, the validation of the stretched timeline (only when something is
/// narrated, stopping there), a failed beat detection or probe, then the beat sync warnings, its
/// summary note and one note per cut (rebuilt from `resolve`'s snap records).
async fn resolve_time(
    timeline: &mut VideoTimeline,
    cfg: &SchedulerConfig,
    probe: Arc<dyn AudioProbe>,
    speech: Arc<dyn Speech>,
    ctx: &RenderContext,
    warnings: &mut Vec<String>,
    notes: &mut Vec<String>,
) -> Result<Resolution, SchedulerError> {
    use vimmer_dsl::resolve::will_be_narrated;

    // The narration cache exists even with nothing to narrate (as it always did).
    tokio::fs::create_dir_all(crate::narrate::tts_dir(cfg)).await?;
    // Staged paths are under the public dir: the project's media list never matches them, so
    // there is no `project_dir`.
    let env = crate::measure::MeasureEnv {
        ctx: ctx.clone(),
        ..crate::measure::MeasureEnv::new(cfg.clone(), probe, speech)
    };
    // The same function every caller outside the render resolves with (`crate::resolution`).
    let (measured, resolved) =
        crate::resolution::measure_and_resolve(timeline, &env, crate::measure::MeasureMode::Strict)
            .await?;

    // What the editor showed (design B.1, C.4 decision 2): before anything else can fail on the
    // measured time, so a changed length is shown to the user rather than reported as an error.
    let time_changes = match &cfg.seen {
        None => None,
        Some(seen) => match crate::resolution::compare_seen(seen, &resolved) {
            crate::resolution::SeenVerdict::Same => None,
            crate::resolution::SeenVerdict::Adjusted(changes) => Some(changes),
            crate::resolution::SeenVerdict::NeedsReview(review) => {
                return Err(SchedulerError::NeedsReview(Box::new(review)))
            }
        },
    };

    // Narration: its warnings, then the stretches.
    warnings.extend(measured.warnings.iter().cloned());
    warnings.extend(issue_messages(&resolved, "scene.extended"));

    // The stretched timeline is validated as before: the prepared one with the narration
    // attached and the policy lengths (before beat sync), only when something was narrated. The
    // saved lengths were validated before staging; `resolve`'s own validation issues (of both)
    // say nothing more, so they are not read.
    if timeline.scenes.iter().any(will_be_narrated) {
        let mut stretched = timeline.clone();
        for ((scene, r), rs) in stretched
            .scenes
            .iter_mut()
            .zip(&resolved.timeline.scenes)
            .zip(&resolved.scenes)
        {
            scene.duration_ms = rs.policy_ms;
            scene.audio = r.audio.clone();
        }
        validate(&stretched).map_err(SchedulerError::Invalid)?;
    }

    // Beat sync could not be done: the detection failed, or a probe it needs (the music's length
    // for a hand-written grid, then each scene's audio and `freeze` background clip, in scene
    // order), with the probe's own message.
    let problem = |path: &str| {
        measured
            .problems
            .iter()
            .find(|p| p.path == path)
            .map(|p| SchedulerError::Measure(p.reason.clone()))
    };
    let music = timeline.music.as_ref();
    if let crate::measure::BeatsStatus::Failed(reason) = &measured.beats {
        let grid = music.filter(|m| m.beats.is_some());
        return Err(grid
            .and_then(|m| problem(m.source_path()))
            .unwrap_or_else(|| SchedulerError::Measure(reason.clone())));
    }
    let snapping = resolved
        .issues
        .iter()
        .any(|i| i.code == "beat_sync.summary" || i.code == "beat_sync.pending");
    if snapping {
        if let Some(e) = music
            .filter(|m| m.beats.is_some())
            .and_then(|m| problem(m.source_path()))
        {
            return Err(e);
        }
        for scene in &timeline.scenes {
            let audio = scene.audio.as_ref().and_then(|a| problem(&a.source));
            let clip = scene
                .video
                .as_ref()
                .filter(|v| v.fit_time == vimmer_dsl::FitTime::Freeze)
                .and_then(|v| problem(&v.src));
            if let Some(e) = audio.or(clip) {
                return Err(e);
            }
        }
    }

    // Beat sync: its warnings, the summary and one line per cut.
    warnings.extend(issue_messages(&resolved, "beat_sync.unclear"));
    warnings.extend(issue_messages(&resolved, "beat_sync.off_beat"));
    if let Some(summary) = issue_messages(&resolved, "beat_sync.summary").next() {
        let report = vimmer_dsl::SnapReport {
            cuts: resolved
                .scenes
                .iter()
                .enumerate()
                .filter_map(|(i, s)| {
                    let snap = s.snapped.as_ref()?;
                    Some(vimmer_dsl::CutSnap {
                        scene: i,
                        scene_id: s.id.clone(),
                        from_frame: snap.from_frame,
                        to_frame: snap.to_frame,
                        beat_ms: snap.beat_ms,
                        reason: snap.reason.clone(),
                    })
                })
                .collect(),
        };
        notes.push(summary);
        notes.extend(report.lines(resolved.timeline.fps));
    }

    // From here on the render works on the resolved timeline: lengths, cuts, clip plans, text
    // pages, word timing and derived subtitles, all as `resolve` decided them.
    *timeline = resolved.timeline.clone();
    Ok(Resolution {
        measured,
        resolved,
        time_changes,
    })
}

/// The messages of `resolved`'s issues with any of these codes, in order.
fn issues_of<'a>(
    resolved: &'a vimmer_dsl::resolve::ResolvedTimeline,
    codes: &'a [&'a str],
) -> impl Iterator<Item = String> + 'a {
    resolved
        .issues
        .iter()
        .filter(move |i| codes.contains(&i.code.as_str()))
        .map(|i| i.message.clone())
}

/// The messages of `resolved`'s issues with this code, in order.
fn issue_messages<'a>(
    resolved: &'a vimmer_dsl::resolve::ResolvedTimeline,
    code: &'a str,
) -> impl Iterator<Item = String> + 'a {
    resolved
        .issues
        .iter()
        .filter(move |i| i.code == code)
        .map(|i| i.message.clone())
}

/// The render's time guard (design B.1): after the stages that materialize the timeline,
/// every scene has exactly the frames `resolve` gave it. Anything else is
/// [`SchedulerError::TimeDrift`] naming the scene.
pub(crate) fn check_no_time_drift(
    timeline: &VideoTimeline,
    resolved: &vimmer_dsl::resolve::ResolvedTimeline,
) -> Result<(), SchedulerError> {
    let fps = timeline.fps;
    if timeline.scenes.len() != resolved.scenes.len() {
        let scene = timeline
            .scenes
            .iter()
            .map(|s| s.id.as_str())
            .find(|id| resolved.scenes.iter().all(|r| r.id != *id))
            .or_else(|| {
                resolved
                    .scenes
                    .iter()
                    .map(|r| r.id.as_str())
                    .find(|id| timeline.scenes.iter().all(|s| s.id != *id))
            })
            .unwrap_or_default();
        return Err(SchedulerError::TimeDrift {
            scene: scene.to_string(),
            detail: format!(
                "appeared or went missing ({} scenes, resolved {})",
                timeline.scenes.len(),
                resolved.scenes.len()
            ),
        });
    }
    for (scene, r) in timeline.scenes.iter().zip(&resolved.scenes) {
        if scene.id != r.id {
            return Err(SchedulerError::TimeDrift {
                scene: scene.id.clone(),
                detail: format!("is where `resolve` put scene `{}`", r.id),
            });
        }
        let frames = scene.duration_frames(fps);
        if frames != r.frames {
            return Err(SchedulerError::TimeDrift {
                scene: scene.id.clone(),
                detail: format!(
                    "has {frames} frames ({} ms), resolved {} frames ({} ms)",
                    scene.duration_ms, r.frames, r.ms
                ),
            });
        }
    }
    Ok(())
}

/// Brand fonts and the logo are loaded by the renderer, so a missing file would only fail there
/// (a font silently falls back): check them up front, like layer images.
pub(crate) fn check_brand_assets(
    timeline: &VideoTimeline,
    public_dir: &Path,
) -> Result<(), SchedulerError> {
    let Some(brand) = &timeline.brand else {
        return Ok(());
    };
    for (what, src) in brand.assets() {
        let path = public_dir.join(src);
        if !path.is_file() {
            return Err(SchedulerError::BrandAssetMissing {
                what: what.to_string(),
                path: path.display().to_string(),
            });
        }
    }
    Ok(())
}

/// Sound effect files are mixed after the render, so a missing one is reported before it.
pub(crate) fn check_sfx_files(
    timeline: &VideoTimeline,
    public_dir: &Path,
) -> Result<(), SchedulerError> {
    for scene in &timeline.scenes {
        for (index, fx) in scene.sfx.iter().enumerate() {
            let path = public_dir.join(&fx.src);
            if !path.is_file() {
                return Err(SchedulerError::SfxMissing {
                    scene: scene.id.clone(),
                    index,
                    path: path.display().to_string(),
                });
            }
        }
    }
    Ok(())
}

/// Runs an external command in its own process group, so cancelling can kill the whole tree.
pub(crate) async fn run_process(
    mut cmd: tokio::process::Command,
    cfg: &SchedulerConfig,
    ctx: &RenderContext,
) -> Result<std::process::Output, SchedulerError> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    cmd.process_group(0);
    #[cfg(windows)]
    cmd.creation_flags(vimmer_media::process::CREATE_NEW_PROCESS_GROUP | vimmer_media::process::CREATE_NO_WINDOW);
    if let Some(path) = &cfg.child_path {
        cmd.env("PATH", path);
    }
    let child = cmd.spawn()?;
    let pid = child.id().unwrap_or(0);
    ctx.cancel.track(pid);
    let output = child.wait_with_output().await;
    ctx.cancel.untrack(pid);
    let output = output?;
    ctx.check()?;
    Ok(output)
}

/// Normalizes every local image to the output frame in parallel. Rewrites each
/// scene's `image` to the public-relative path of the normalized copy.
async fn preprocess_images(
    timeline: &mut VideoTimeline,
    cfg: &SchedulerConfig,
    ctx: &RenderContext,
) -> Result<usize, SchedulerError> {
    let gen_dir = cfg.public_dir.join("generated");
    tokio::fs::create_dir_all(&gen_dir).await?;

    let mut unique: Vec<String> = Vec::new();
    for scene in &timeline.scenes {
        if let Some(img) = &scene.image {
            if !is_url(img) && !unique.contains(img) {
                unique.push(img.clone());
            }
        }
    }

    let total = unique.len();
    let semaphore = Arc::new(Semaphore::new(cfg.preprocess_concurrency.max(1)));
    let mut tasks = JoinSet::new();
    let mut outputs: Vec<(String, String)> = Vec::new();
    for (i, rel) in unique.iter().enumerate() {
        let file = format!("{i:03}-{}.png", sanitize(rel));
        let public_rel = format!("generated/{file}");
        let src = cfg.public_dir.join(rel);
        let dst = gen_dir.join(&file);
        let target = timeline.resolution;
        let permit = semaphore.clone();
        outputs.push((rel.clone(), public_rel));
        tasks.spawn(async move {
            let _permit = permit.acquire_owned().await.expect("semaphore open");
            tokio::task::spawn_blocking(move || normalize_image(&src, &dst, target))
                .await
                .map_err(|e| SchedulerError::Join(e.to_string()))?
                .map_err(SchedulerError::from)
        });
    }
    let mut done = 0;
    ctx.emit(Progress::Images { done, total });
    while let Some(res) = tasks.join_next().await {
        res.map_err(|e| SchedulerError::Join(e.to_string()))??;
        done += 1;
        ctx.emit(Progress::Images { done, total });
        ctx.check()?;
    }

    for scene in &mut timeline.scenes {
        if let Some(img) = &scene.image {
            if let Some((_, public_rel)) = outputs.iter().find(|(orig, _)| orig == img) {
                scene.image = Some(public_rel.clone());
            }
        }
    }
    Ok(outputs.len())
}

/// Every voice-over clip's file must exist (the mix would otherwise fail inside ffmpeg).
pub(crate) fn check_voiceover_files(
    timeline: &VideoTimeline,
    public_dir: &std::path::Path,
) -> Result<(), SchedulerError> {
    for clip in &timeline.voiceover {
        let path = public_dir.join(&clip.source);
        if !path.is_file() {
            return Err(SchedulerError::VoiceoverMissing {
                clip: clip.id.clone(),
                path: path.display().to_string(),
            });
        }
    }
    Ok(())
}

/// Probes every voice-over file (lengths in clip order) and warns about clips that overlap or
/// run past the end of the video (they are cut there).
pub(crate) async fn probe_voiceover(
    timeline: &VideoTimeline,
    cfg: &SchedulerConfig,
    probe: Arc<dyn AudioProbe>,
    warnings: &mut Vec<String>,
    ctx: &RenderContext,
) -> Result<Vec<u64>, SchedulerError> {
    let mut lengths = Vec::with_capacity(timeline.voiceover.len());
    for clip in &timeline.voiceover {
        let path = cfg.public_dir.join(&clip.source);
        let probe = probe.clone();
        let ms = tokio::task::spawn_blocking(move || probe.duration_ms(&path))
            .await
            .map_err(|e| SchedulerError::Join(e.to_string()))??;
        lengths.push(ms);
        ctx.check()?;
    }
    warnings.extend(voiceover_warnings(timeline, &lengths));
    Ok(lengths)
}

/// Render warnings for the voice-over track, given each clip's file length.
pub(crate) fn voiceover_warnings(timeline: &VideoTimeline, lengths: &[u64]) -> Vec<String> {
    let clips = &timeline.voiceover;
    let total = timeline.total_duration_ms();
    let mut out = Vec::new();
    for (a, b) in vimmer_dsl::overlapping_clips(clips, lengths) {
        out.push(format!(
            "voice-over clips `{}` and `{}` overlap; both play at once",
            clips[a].id, clips[b].id
        ));
    }
    for (clip, &ms) in clips.iter().zip(lengths) {
        let end = clip.end_ms(ms);
        if clip.start_ms < total && end > total {
            out.push(format!(
                "voice-over clip `{}` runs to {end} ms, past the end of the video ({total} ms); the last {} ms are cut",
                clip.id,
                end - total
            ));
        }
    }
    out
}

/// Probes the length of every placed clip and warns when one runs past the end of its scene.
/// Returns the lengths in the order of `placements`.
async fn check_audio(
    timeline: &VideoTimeline,
    placements: &[crate::audio::Placement],
    cfg: &SchedulerConfig,
    probe: Arc<dyn AudioProbe>,
    warnings: &mut Vec<String>,
    ctx: &RenderContext,
) -> Result<(Vec<u64>, Vec<(String, u64)>), SchedulerError> {
    let mut durations = Vec::with_capacity(placements.len());
    let mut probed = Vec::new();
    for (index, scene) in timeline.scenes.iter().enumerate() {
        let Some(audio) = &scene.audio else { continue };
        let path = cfg.public_dir.join(&audio.source);
        let probe = probe.clone();
        let duration = tokio::task::spawn_blocking(move || probe.duration_ms(&path))
            .await
            .map_err(|e| SchedulerError::Join(e.to_string()))??;
        let available = scene.duration_ms.saturating_sub(audio.offset_ms);
        if duration > available {
            warnings.push(format!(
                "scene `{}`: audio `{}` is {duration} ms but only {available} ms fit before the scene ends; it will be cut",
                scene.id, audio.source
            ));
        }
        if placements.iter().any(|p| p.scene == index) {
            durations.push(duration);
        }
        probed.push((audio.source.clone(), duration));
        ctx.check()?;
    }
    Ok((durations, probed))
}

/// The third check of design B.1: every audio file the mix probed (scene audio, attached
/// narration, voice-over clips) has, within one frame, the length `measure` gave it when the
/// render resolved its time. A file `measure` did not measure is not compared (its problem was
/// reported then). Anything else is [`SchedulerError::AudioDrift`], naming the file.
pub(crate) fn check_mix_lengths(
    probed: &[(String, u64)],
    measured: &std::collections::BTreeMap<String, u64>,
    fps: u32,
    public_dir: &Path,
) -> Result<(), SchedulerError> {
    for (path, ms) in probed {
        let Some(&expected) = measured.get(path) else {
            continue;
        };
        // Within one frame: |diff| <= 1000 / fps ms.
        if ms.abs_diff(expected) * u64::from(fps.max(1)) > 1000 {
            return Err(SchedulerError::AudioDrift {
                path: public_dir.join(path).display().to_string(),
                measured_ms: expected,
                probed_ms: *ms,
            });
        }
    }
    Ok(())
}

/// Renders each chunk through the Remotion CLI, at most `render_concurrency` at a time. A chunk
/// the render cache has (`chunk_cache.rs`: same props, same files, same Remotion, browser and
/// system) is copied from it instead, after its copy passes ffprobe's check. Every rendered chunk
/// goes into the cache as soon as it is done, so a render that fails, is cancelled or killed
/// leaves its finished chunks for the next render of the same timeline. When a chunk fails, the
/// chunks already rendering finish (and are kept); no new one starts.
///
/// Returns the chunk files in order and how many were reused.
async fn render_chunks(
    timeline: &VideoTimeline,
    chunks: &[Chunk],
    cfg: &SchedulerConfig,
    ctx: &RenderContext,
    warnings: &mut Vec<String>,
) -> Result<(Vec<PathBuf>, usize), SchedulerError> {
    use crate::chunk_cache::Frames;

    let chunk_dir = cfg.work_dir.join("chunks");
    tokio::fs::create_dir_all(&chunk_dir).await?;
    let cache = RunCache::open(cfg, warnings).await;

    struct Job {
        render: RenderJob,
        frames: Frames,
        /// Key and manifest; `None` when the chunk is not cached.
        keyed: Option<(String, String)>,
    }
    let mut jobs = Vec::with_capacity(chunks.len());
    for chunk in chunks {
        let sub = chunk_props(timeline, chunk);
        let props = chunk_dir.join(format!("chunk-{:03}.json", chunk.index));
        let mp4 = chunk_dir.join(format!("chunk-{:03}.mp4", chunk.index));
        let bytes = serde_json::to_vec_pretty(&sub).expect("serializable");
        tokio::fs::write(&props, &bytes).await?;
        let frames = Frames {
            start: chunk.start_frame,
            count: chunk.frame_count,
            fps: timeline.fps,
            width: timeline.resolution.width,
            height: timeline.resolution.height,
        };
        let keyed = match &cache {
            Some(cache) => cache.key(bytes, frames, chunk.index, warnings).await?,
            None => None,
        };
        jobs.push(Job {
            render: RenderJob {
                index: chunk.index,
                props,
                out: mp4,
                frame_count: chunk.frame_count,
                fps: timeline.fps,
                width: timeline.resolution.width,
                height: timeline.resolution.height,
            },
            frames,
            keyed,
        });
    }
    let outputs: Vec<PathBuf> = jobs.iter().map(|j| j.render.out.clone()).collect();
    if let Some(cache) = &cache {
        let mut protect = cache.protect.lock().unwrap_or_else(|e| e.into_inner());
        protect.extend(jobs.iter().filter_map(|j| j.keyed.as_ref().map(|(k, _)| k.clone())));
    }

    let total = chunks.len();
    let (mut done, mut reused) = (0, 0);
    ctx.emit(Progress::Chunks {
        done,
        total,
        reused,
    });
    let mut to_render = Vec::new();
    for job in jobs {
        if let (Some(cache), Some((key, manifest))) = (&cache, &job.keyed) {
            match cache
                .fetch(key, manifest, &job.render.out, &job.frames, cfg, ctx)
                .await?
            {
                Fetched::Hit => {
                    done += 1;
                    reused += 1;
                    ctx.emit(Progress::Chunks {
                        done,
                        total,
                        reused,
                    });
                    continue;
                }
                Fetched::Miss => {}
                Fetched::Bad(why) => warnings.push(format!(
                    "chunk {}: the cached copy {why}; rendering it again",
                    job.render.index
                )),
            }
        }
        to_render.push(job);
    }
    ctx.check()?;
    if let Some(cache) = &cache {
        // The bound holds after every render, even one that stores nothing (a smaller bound,
        // another render's entries); this render's own chunks stay.
        let this = cache.clone();
        let trimmed = tokio::task::spawn_blocking(move || {
            let protect = this.protect.lock().unwrap_or_else(|e| e.into_inner()).clone();
            this.store.trim(&protect)
        })
        .await
        .map_err(|e| SchedulerError::Join(e.to_string()))?;
        if let Err(e) = trimmed {
            warnings.push(format!("render cache: {e}"));
        }
    }

    let semaphore = Arc::new(Semaphore::new(cfg.render_concurrency.max(1)));
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut tasks = JoinSet::new();
    for job in to_render {
        let permit = semaphore.clone();
        let cfg = cfg.clone();
        let ctx = ctx.clone();
        let cache = cache.clone();
        let stop = stop.clone();
        tasks.spawn(async move {
            let _permit = permit.acquire_owned().await.expect("semaphore open");
            if stop.load(std::sync::atomic::Ordering::SeqCst) {
                return Ok(None);
            }
            ctx.check()?;
            let index = job.render.index;
            let rendered = match &cfg.chunk_renderer {
                Some(renderer) => {
                    let (renderer, render) = (renderer.clone(), job.render.clone());
                    let r = tokio::task::spawn_blocking(move || (renderer.render)(&render))
                        .await
                        .map_err(|e| SchedulerError::Join(e.to_string()))?;
                    ctx.check()?;
                    r
                }
                None => run_remotion(&cfg, &job.render.props, &job.render.out, &ctx).await,
            };
            if let Err(stderr) = rendered {
                stop.store(true, std::sync::atomic::Ordering::SeqCst);
                ctx.check()?;
                return Err(SchedulerError::RenderFailed {
                    chunk: index,
                    stderr,
                });
            }
            let mut warning = None;
            if let (Some(cache), Some((key, manifest))) = (&cache, &job.keyed) {
                warning = cache
                    .store(key, manifest, &job.render.out, &job.frames, &cfg, &ctx)
                    .await?
                    .map(|w| format!("chunk {index}: {w}"));
            }
            Ok(Some(warning))
        });
    }
    let mut first_error = None;
    while let Some(res) = tasks.join_next().await {
        match res.map_err(|e| SchedulerError::Join(e.to_string())) {
            Ok(Ok(Some(warning))) => {
                warnings.extend(warning);
                done += 1;
                ctx.emit(Progress::Chunks {
                    done,
                    total,
                    reused,
                });
            }
            Ok(Ok(None)) => {}
            Ok(Err(e)) | Err(e) => {
                stop.store(true, std::sync::atomic::Ordering::SeqCst);
                // A cancel wins over the failures it causes.
                if first_error.is_none() || matches!(e, SchedulerError::Cancelled) {
                    first_error = Some(e);
                }
            }
        }
    }
    if let Some(e) = first_error {
        return Err(e);
    }
    Ok((outputs, reused))
}

enum Fetched {
    Hit,
    Miss,
    /// The cached file failed its check (removed from the cache).
    Bad(String),
}

/// The render cache as one render uses it: the store, what is the same for every chunk, and the
/// chunks of this render (never evicted by it).
struct RunCache {
    store: crate::chunk_cache::ChunkStore,
    env: crate::chunk_cache::RenderEnv,
    public_dir: PathBuf,
    memo: crate::chunk_cache::FingerprintMemo,
    protect: std::sync::Mutex<std::collections::BTreeSet<String>>,
}

impl RunCache {
    /// `None` when the cache is off, or when what a key needs cannot be known (no Remotion
    /// sources, no known browser): then every chunk is rendered, with a warning.
    async fn open(cfg: &SchedulerConfig, warnings: &mut Vec<String>) -> Option<Arc<Self>> {
        if !cfg.chunk_cache.enabled() {
            return None;
        }
        let cfg = cfg.clone();
        let opened = tokio::task::spawn_blocking(move || -> Result<RunCache, String> {
            let project = crate::chunk_cache::project_digest(&cfg.remotion_dir)
                .map_err(|e| format!("the Remotion project cannot be read ({e})"))?;
            let renderer = match &cfg.chunk_renderer {
                Some(r) => format!("renderer:{}", r.id),
                None => {
                    let chrome = vimmer_media::find_chrome(&cfg.remotion_dir);
                    crate::chunk_cache::browser_identity(chrome.as_deref()).ok_or_else(|| {
                        "the browser Remotion renders with is not known".to_string()
                    })?
                }
            };
            Ok(RunCache {
                store: crate::chunk_cache::ChunkStore::new(
                    cfg.chunk_cache.dir_for(&cfg.public_dir),
                    cfg.chunk_cache.max_bytes,
                ),
                env: crate::chunk_cache::RenderEnv {
                    project,
                    renderer,
                    system: crate::chunk_cache::system_identity(),
                },
                public_dir: cfg.public_dir.clone(),
                memo: Default::default(),
                protect: Default::default(),
            })
        })
        .await;
        match opened {
            Ok(Ok(cache)) => Some(Arc::new(cache)),
            Ok(Err(why)) => {
                warnings.push(format!("render cache off for this render: {why}"));
                None
            }
            Err(e) => {
                warnings.push(format!("render cache off for this render: {e}"));
                None
            }
        }
    }

    /// The key and manifest of a chunk; `None` (with a warning when it is a problem) when the
    /// chunk cannot be cached.
    async fn key(
        self: &Arc<Self>,
        props: Vec<u8>,
        frames: crate::chunk_cache::Frames,
        index: usize,
        warnings: &mut Vec<String>,
    ) -> Result<Option<(String, String)>, SchedulerError> {
        let this = self.clone();
        let keyed = tokio::task::spawn_blocking(move || -> std::io::Result<_> {
            let value: serde_json::Value = serde_json::from_slice(&props)?;
            // What the pictures read: without sound effects, scene audio and clip volumes.
            let view = crate::chunk_cache::pixel_view(&value);
            let Some(files) =
                crate::chunk_cache::file_fingerprints(&view, &this.public_dir, &this.memo)?
            else {
                return Ok(None);
            };
            let text = serde_json::to_string(&view)?;
            let manifest = crate::chunk_cache::Manifest {
                schema: crate::chunk_cache::CACHE_SCHEMA,
                args: crate::chunk_cache::REMOTION_ARGS,
                flags: crate::chunk_cache::REMOTION_FLAGS,
                env: &this.env,
                frames,
                files: &files,
                props: &text,
            }
            .text();
            Ok(Some((crate::chunk_cache::key_of(&manifest), manifest)))
        })
        .await
        .map_err(|e| SchedulerError::Join(e.to_string()))?;
        Ok(match keyed {
            Ok(k) => k,
            Err(e) => {
                warnings.push(format!("chunk {index}: not cached ({e})"));
                None
            }
        })
    }

    /// Copies the cached chunk to `out` and checks the copy.
    async fn fetch(
        self: &Arc<Self>,
        key: &str,
        manifest: &str,
        out: &Path,
        frames: &crate::chunk_cache::Frames,
        cfg: &SchedulerConfig,
        ctx: &RenderContext,
    ) -> Result<Fetched, SchedulerError> {
        let Some(cached) = self.store.lookup(key, manifest) else {
            return Ok(Fetched::Miss);
        };
        // A render evicting it at this very moment only makes this a miss.
        if tokio::fs::copy(&cached, out).await.is_err() {
            let _ = tokio::fs::remove_file(out).await;
            return Ok(Fetched::Miss);
        }
        if let Err(why) = check_chunk_file(out, frames, cfg, ctx).await? {
            let _ = tokio::fs::remove_file(out).await;
            let (this, key) = (self.clone(), key.to_string());
            let _ = tokio::task::spawn_blocking(move || this.store.discard(&key)).await;
            return Ok(Fetched::Bad(why));
        }
        let (this, key) = (self.clone(), key.to_string());
        let _ = tokio::task::spawn_blocking(move || this.store.touch(&key)).await;
        Ok(Fetched::Hit)
    }

    /// Checks a rendered chunk and stores it; a warning when it was not stored.
    async fn store(
        self: &Arc<Self>,
        key: &str,
        manifest: &str,
        rendered: &Path,
        frames: &crate::chunk_cache::Frames,
        cfg: &SchedulerConfig,
        ctx: &RenderContext,
    ) -> Result<Option<String>, SchedulerError> {
        if let Err(why) = check_chunk_file(rendered, frames, cfg, ctx).await? {
            return Ok(Some(format!("the rendered file {why}; not cached")));
        }
        let this = self.clone();
        let (key, manifest, rendered, count) = (
            key.to_string(),
            manifest.to_string(),
            rendered.to_path_buf(),
            frames.count,
        );
        // On a blocking thread, so a render stopped meanwhile does not cut the store short.
        let stored = tokio::task::spawn_blocking(move || {
            let protect = this.protect.lock().unwrap_or_else(|e| e.into_inner()).clone();
            this.store.insert(&key, &manifest, &rendered, count, &protect)
        })
        .await
        .map_err(|e| SchedulerError::Join(e.to_string()))?;
        Ok(stored
            .err()
            .map(|e| format!("could not be stored in the render cache ({e})")))
    }
}

/// ffprobe's check of a chunk file: `Ok(Err(why))` when it is not the planned chunk.
async fn check_chunk_file(
    path: &Path,
    frames: &crate::chunk_cache::Frames,
    cfg: &SchedulerConfig,
    ctx: &RenderContext,
) -> Result<Result<(), String>, SchedulerError> {
    let mut cmd = tokio::process::Command::new(vimmer_media::ffprobe_path(&cfg.ffmpeg));
    cmd.args(crate::chunk_cache::probe_args(path));
    let output = match run_process(cmd, cfg, ctx).await {
        Ok(o) => o,
        Err(SchedulerError::Cancelled) => return Err(SchedulerError::Cancelled),
        Err(e) => return Ok(Err(format!("could not be checked ({e})"))),
    };
    if !output.status.success() {
        return Ok(Err(format!(
            "is unreadable ({})",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(
        match crate::chunk_cache::parse_probe(&String::from_utf8_lossy(&output.stdout)) {
            Some(p) => crate::chunk_cache::check_probe(&p, frames).map_err(|why| format!("has {why}")),
            None => Err("has no readable video stream".into()),
        },
    )
}

/// Returns `Err(stderr)` when Remotion fails; cancellation surfaces as `SchedulerError::Cancelled`
/// through the caller's `ctx.check()`.
async fn run_remotion(
    cfg: &SchedulerConfig,
    props: &Path,
    out: &Path,
    ctx: &RenderContext,
) -> Result<(), String> {
    // `npx remotion …`, or the given Node running Remotion's command line directly (an installed
    // app carries its own Node and no `npx`). The arguments after `remotion` are the same.
    let cli = cfg.remotion_dir.join("node_modules").join("@remotion").join("cli").join("remotion-cli.js");
    let mut cmd = match cfg.node.as_ref().filter(|_| cli.is_file()) {
        Some(node) => {
            let mut c = tokio::process::Command::new(node);
            c.arg(&cli).args(&crate::chunk_cache::REMOTION_ARGS[1..]);
            c
        }
        None => {
            let mut c = tokio::process::Command::new("npx");
            c.args(crate::chunk_cache::REMOTION_ARGS);
            c
        }
    };
    // The arguments are part of every chunk's cache key (chunk_cache.rs).
    cmd.current_dir(&cfg.remotion_dir)
        .arg(out)
        .arg(format!("--props={}", props.display()))
        // The soundtrack is mixed once for the whole timeline (audio.rs), never per chunk:
        // `--muted`, with `--log=error`.
        .args(crate::chunk_cache::REMOTION_FLAGS);
    // Remotion's own Chrome cannot start from an exFAT volume ("Target closed"); it is then run
    // from a copy on the startup disk (vimmer-media chrome_local.rs). Otherwise Remotion picks its
    // browser itself, as before.
    let remotion_dir = cfg.remotion_dir.clone();
    let chrome = tokio::task::spawn_blocking(move || vimmer_media::find_chrome(&remotion_dir))
        .await
        .ok()
        .flatten();
    if let Some(chrome) = chrome.filter(|c| !c.starts_with(&cfg.remotion_dir)) {
        cmd.arg(format!("--browser-executable={}", chrome.display()));
    }
    let output = run_process(cmd, cfg, ctx)
        .await
        .map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).into_owned())
    }
}

/// Joins rendered (silent) chunks into `out` with ffmpeg's concat demuxer without re-encoding.
async fn concat(
    parts: &[PathBuf],
    out: &Path,
    cfg: &SchedulerConfig,
    ctx: &RenderContext,
) -> Result<(), SchedulerError> {
    let list = cfg.work_dir.join("concat.txt");
    let body: String = parts
        .iter()
        .map(|p| {
            format!(
                "file '{}'\n",
                p.canonicalize().unwrap_or_else(|_| p.clone()).display()
            )
        })
        .collect();
    tokio::fs::write(&list, body).await?;

    let mut cmd = tokio::process::Command::new(&cfg.ffmpeg);
    cmd.args([
        "-y",
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "concat",
        "-safe",
        "0",
        "-i",
    ])
    .arg(&list)
    .args(["-c", "copy", "-an"])
    .arg(out);
    let output = run_process(cmd, cfg, ctx).await?;
    if output.status.success() {
        Ok(())
    } else {
        Err(SchedulerError::Concat(
            String::from_utf8_lossy(&output.stderr).into_owned(),
        ))
    }
}

fn is_url(s: &str) -> bool {
    s.starts_with("http://") || s.starts_with("https://")
}

fn sanitize(rel: &str) -> String {
    rel.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voiceover_files_and_warnings() {
        let dir = std::env::temp_dir().join(format!("vimmer-vo-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("rec")).unwrap();
        std::fs::write(dir.join("rec/a.wav"), b"wav").unwrap();
        let t: VideoTimeline = serde_json::from_str(
            r#"{"fps":30,"resolution":{"width":1920,"height":1080},"scenes":[{"id":"a","duration_ms":3000,"text":"a"}],
            "voiceover":[{"id":"one","source":"rec/a.wav","start_ms":0},{"id":"two","source":"rec/b.wav","start_ms":1500}]}"#,
        )
        .unwrap();
        let err = check_voiceover_files(&t, &dir).unwrap_err().to_string();
        assert!(
            err.starts_with("voice-over clip `two`: file not found:"),
            "{err}"
        );
        assert_eq!(
            voiceover_warnings(&t, &[2000, 2000]),
            vec![
                "voice-over clips `one` and `two` overlap; both play at once".to_string(),
                "voice-over clip `two` runs to 3500 ms, past the end of the video (3000 ms); the last 500 ms are cut".to_string(),
            ]
        );
        assert!(voiceover_warnings(&t, &[1500, 1500]).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The time guard: a later stage that changes a scene's frames (or the scenes)
    /// fails the render, naming the scene; one that changes nothing passes.
    #[test]
    fn time_drift_after_resolve_names_the_scene() {
        let t: VideoTimeline = serde_json::from_str(
            r#"{"fps":30,"resolution":{"width":1920,"height":1080},"scenes":[
              {"id":"a","duration_ms":1000,"text":"a"},{"id":"b","duration_ms":2000,"text":"b"}]}"#,
        )
        .unwrap();
        let r = vimmer_dsl::resolve::resolve(&t, &Default::default());
        check_no_time_drift(&r.timeline, &r).unwrap();
        // A millisecond that does not change the frame count is not drift.
        let mut same = r.timeline.clone();
        same.scenes[1].duration_ms = 2_010;
        check_no_time_drift(&same, &r).unwrap();

        let mut longer = r.timeline.clone();
        longer.scenes[1].duration_ms = 2_500;
        let err = check_no_time_drift(&longer, &r).unwrap_err();
        assert!(matches!(err, SchedulerError::TimeDrift { ref scene, .. } if scene == "b"));
        assert_eq!(
            err.to_string(),
            "time changed after it was resolved: scene `b` has 75 frames (2500 ms), resolved 60 frames (2000 ms)"
        );

        let mut fewer = r.timeline.clone();
        fewer.scenes.pop();
        let err = check_no_time_drift(&fewer, &r).unwrap_err().to_string();
        assert!(err.contains("scene `b` appeared or went missing"), "{err}");

        let mut swapped = r.timeline.clone();
        swapped.scenes.swap(0, 1);
        let err = check_no_time_drift(&swapped, &r).unwrap_err().to_string();
        assert!(
            err.contains("scene `b` is where `resolve` put scene `a`"),
            "{err}"
        );
    }

    #[test]
    fn missing_brand_files_are_named() {
        let dir = std::env::temp_dir().join(format!("vimmer-brand-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(dir.join("assets/logo.png"), b"png").unwrap();
        let mut t: VideoTimeline = serde_json::from_str(
            r#"{"fps":30,"resolution":{"width":1920,"height":1080},"scenes":[{"id":"a","duration_ms":1000,"text":"a"}],
            "brand":{"fonts":{"heading":{"family":"Demo","src":"assets/demo.woff2"}},"logo":{"src":"assets/logo.png"}}}"#,
        )
        .unwrap();
        let err = check_brand_assets(&t, &dir).unwrap_err().to_string();
        assert!(
            err.starts_with("brand heading font: file not found:"),
            "{err}"
        );
        assert!(err.ends_with("assets/demo.woff2"), "{err}");
        t.brand.as_mut().unwrap().fonts.heading = None;
        check_brand_assets(&t, &dir).unwrap();
        t.brand = None;
        check_brand_assets(&t, &dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn relative_paths_are_anchored_at_the_current_dir() {
        let cfg = SchedulerConfig::new(
            PathBuf::from("target/vimmer-work"),
            PathBuf::from("out.mp4"),
            PathBuf::from("../remotion-renderer"),
        )
        .absolutized()
        .unwrap();
        let cwd = std::env::current_dir().unwrap();
        assert_eq!(cfg.work_dir, cwd.join("target/vimmer-work"));
        assert_eq!(cfg.output, cwd.join("out.mp4"));
        assert!(cfg.remotion_dir.is_absolute());
        assert!(cfg.public_dir.is_absolute());
        assert!(cfg.public_dir.ends_with("remotion-renderer/public"));
        let abs = SchedulerConfig::new(
            PathBuf::from("/w"),
            PathBuf::from("/o.mp4"),
            PathBuf::from("/r"),
        )
        .absolutized()
        .unwrap();
        assert_eq!(abs.work_dir, PathBuf::from("/w"));
    }
}
