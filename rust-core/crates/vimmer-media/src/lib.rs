//! Asset preprocessing: normalize images and video clips to the output frame and probe audio durations,
//! synthesize narration (macOS `say` or local Kokoro), and recognize it again to time subtitles word by word.

pub mod align;
pub mod audio;
pub mod avatar;
pub mod azure_tts;
pub mod beats;
pub mod breakdown;
mod cdp;
pub mod chrome_local;
pub mod estimate;
pub mod image_norm;
pub mod kokoro;
pub mod media_cache;
pub mod media_manifest;
pub mod platform;
pub mod process;
pub mod project_media;
pub mod speech;
pub mod stock;
pub mod svg;
pub mod transcribe;
pub mod understanding;
pub mod video_import;
pub mod video_norm;
pub mod video_probe;

pub use align::{align_words, is_cjk, split_units, AlignedWord, RecognizedToken};
pub use audio::{has_audio_stream, parse_ffmpeg_duration_ms, AudioProbe, FfmpegProbe};
pub use avatar::{
    avatar_home, capability as avatar_capability, describe_estimate,
    estimate_seconds as avatar_estimate_seconds, AvatarEngine, AvatarEvent, AvatarSettings,
    Capability as AvatarCapability, AVATAR_ENGINE_VERSION, AVATAR_FPS, AVATAR_INSTALL_HINT,
};
pub use beats::{
    analyze, decode_mono, detect_beats, detect_beats_cached, BeatAnalysis, LOW_CONFIDENCE,
};
pub use estimate::{
    estimate_speech_ms, speech_features, speech_rates, SpeechFeatures, SpeechLang, SpeechRates,
};
pub use image_norm::{letterbox, normalize_image};
pub use kokoro::{
    batch_timeout, engine_for_voice, is_say_voice, looks_like_kokoro_voice, resolve_kokoro_voice,
    KokoroItem, KokoroLang, KokoroSpeech, TtsEngine, ENV_KOKORO_MODELS, ENV_KOKORO_PYTHON, ENV_TTS,
    KOKORO_INSTALL_HINT,
};
pub use media_cache::{
    cache_dir, cache_size, derive_media, ensure_audio, has_derived_files, part_path,
    prune_cache, quick_fingerprint, read_meta, strip_geometry, write_atomic, DerivedMeta,
    PruneReport, StripGeometry, AUDIO_FILE, MEDIA_CACHE_DIR, META_FILE, PROXY_FILE, STRIP_FILE,
    WAVE_FILE,
};
pub use media_manifest::{
    read_manifest, reconcile, update_entry, write_manifest, FileFacts, Manifest, ManifestEntry, ManifestRead,
    Probed, MANIFEST_FILE,
};
pub use process::{run_limited, Limits};
pub use project_media::{
    file_facts, kind_of, media_files, probe_facts, refresh_manifest, rename_media, replace_media, Replaced,
    UNREADABLE_MANIFEST,
};
pub use speech::{default_voice_for, SaySpeech, Speech};
pub use svg::{
    check_png, find_chrome, preflight_chrome, rasterize_svg, rasterize_svg_with, sanitize_svg,
    RasterMethod, SanitizedSvg, SvgError, ENV_CHROME, MAX_SVG_BYTES,
};
pub use understanding::{
    fit_long_edge, frame_args, frame_count, frame_times, project_language, project_recognition_language,
    rough_tokens, segments_from_words, transcript_from_words, transcription_timeline, Freshness, Quality, Span,
    TimedWord, Transcript, Understanding, FRAME_LONG_EDGE, IMAGE_LONG_EDGE, MAX_TAGS,
};
pub use transcribe::{
    guess_language, TranscribeRequest, Transcriber, WhisperCli, DEFAULT_MODEL_IN_HOME,
    ENV_WHISPER_CLI, ENV_WHISPER_DTW, ENV_WHISPER_GPU, ENV_WHISPER_MODEL,
};
pub use video_import::{
    convert_to_mp4, mp4_import_args, needs_mp4_conversion, CONVERTED_VIDEO_EXTENSIONS,
};
pub use video_norm::{
    atempo_chain, fingerprint, fingerprint_bytes, fingerprint_str, fit_size, ClipJob, ToneMap,
    CLIP_GOP, CLIP_SAMPLE_RATE,
};
pub use video_probe::{
    ffprobe_path, is_hdr_transfer, parse_ffprobe_json, parse_video_info, probe_video, tone_mapper,
    tone_mapper_from_filters, ToneMapper, VideoInfo,
};

#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    #[error("image error: {0}")]
    Image(#[from] image::ImageError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("ffmpeg failed to probe {path}: {reason}")]
    Probe { path: String, reason: String },
    #[error("speech synthesis failed: {0}")]
    Speech(String),
    #[error("speech recognition failed: {0}")]
    Transcribe(String),
    #[error("video {path}: {reason}")]
    Video { path: String, reason: String },
    #[error("narrator avatar: {0}")]
    Avatar(String),
    #[error("cancelled")]
    Cancelled,
    #[error("timed out after {secs} s")]
    TimedOut { secs: u64 },
}
