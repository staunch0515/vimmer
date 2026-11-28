//! Orchestration: validate → measure and resolve time once (`measure` + `vimmer_dsl::resolve`:
//! narration stretch, cuts on the music's beats, clip plans, text pages, word timing, derived
//! subtitles) → preprocess assets as planned → plan chunks → render chunks (silent) → concatenate
//! → mix the soundtrack once.

pub mod align_scenes;
pub mod audio;
pub mod avatar;
pub mod chunk_cache;
pub mod control;
pub mod duck;
pub mod localize;
pub mod measure;
pub mod narrate;
pub mod options;
pub mod plan;
pub mod recognize;
pub mod resolution;
pub mod run;
#[cfg(test)]
mod test_fakes;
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
    azure_file_name, paid_narration, preview_error, preview_narration, AzureKey, NarrationPreview,
    PaidNarration, PreviewClip, TtsConfig, PREVIEW_SLOTS,
};
pub use options::{process_env, EffectiveOptions, RenderOptions, Source};
pub use plan::{plan_chunks, Chunk, DEFAULT_CHUNK_MS};
pub use resolution::{
    failure_json as resolve_failure_json, measure_and_resolve, resolve_without_render, Problem,
    ProblemSource, Resolution, RESOLVE_SCHEMA,
};
pub use chunk_cache::{ChunkCacheConfig, ChunkStore};
pub use run::{
    render_timeline, render_timeline_with, resolve_music, ChunkRenderer, RenderJob, RunReport,
    SchedulerConfig, SchedulerError,
};
pub use recognize::{RecognitionReport, SpeechStatus, RECOGNITION_DIR};
pub use wordsubs::{AutoSubtitles, WordSubtitleConfig};
