//! Orchestration: validate → measure and resolve time once (narration stretch, cuts on the music's
//! beats, clip plans; `run.rs` `TimePath`) → time subtitles word by word → time text pages →
//! preprocess assets → plan chunks → render chunks (silent) → concatenate → mix the soundtrack once.

pub mod align_scenes;
pub mod audio;
pub mod avatar;
pub mod beatsync;
pub mod control;
pub mod duck;
pub mod localize;
pub mod measure;
pub mod narrate;
pub mod options;
pub mod pages;
pub mod plan;
pub mod recognize;
pub mod resolution;
pub mod run;
pub mod shadow;
pub mod video;
pub mod wordsubs;

pub use align_scenes::{align_to_voiceover, Alignment, SceneChange};
pub use avatar::{AvatarConfig, AvatarMode, RunStatus as AvatarRunStatus};
pub use control::{CancelHandle, Progress, ProgressFn, RenderContext};
pub use measure::{
    measure as measure_timeline, recognize_speech, speech_key, BeatsStatus, FileProblem, MeasureEnv, MeasureMode,
    MeasureStats, Measured, ProbeMemo, LENGTH_INDEX_FILE,
};
pub use narrate::{
    preview_error, preview_narration, NarrationPreview, PreviewClip, TtsConfig, PREVIEW_SLOTS,
};
pub use options::{process_env, EffectiveOptions, RenderOptions, Source};
pub use plan::{plan_chunks, Chunk, DEFAULT_CHUNK_MS};
pub use resolution::{
    failure_json as resolve_failure_json, measure_and_resolve, resolve_without_render, Problem,
    ProblemSource, Resolution, RESOLVE_SCHEMA,
};
pub use run::{
    render_timeline, render_timeline_with, resolve_music, RunReport, SchedulerConfig,
    SchedulerError, TimePath, RESOLVE_ENV,
};
pub use recognize::{RecognitionReport, SpeechStatus, RECOGNITION_DIR};
pub use wordsubs::{AutoSubtitles, WordSubtitleConfig};
