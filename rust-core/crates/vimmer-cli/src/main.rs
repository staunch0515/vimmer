use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

mod align_cmd;
mod assets_ai;
mod assets_cmd;
mod avatar_cmd;
mod beats_cmd;
mod breakdown_cmd;
mod remake_cmd;
mod check_cmd;
mod cut_cmd;
mod edit_cmd;
mod expand_cmd;
mod music_cmd;
mod product_cmd;
mod recipe_cmd;
mod serve_cmd;
mod rasterize_cmd;
mod resolve_cmd;
mod scene_template_cmd;
mod template_cmd;
mod tts_cmd;

use clap::{Args, Parser, ValueEnum};
use serde_json::json;
use vimmer_dsl::VideoTimeline;
use vimmer_media::{find_chrome, run_limited, FfmpegProbe, Limits, SaySpeech, TtsEngine};
use vimmer_scheduler::{process_env, render_timeline, AutoSubtitles, RenderOptions, DEFAULT_CHUNK_MS};
use vimmer_storyboard::generate::{
    generate, GenerateFailure, GenerateOptions, Generated, LlmHelper, DEFAULT_EFFORT,
    DEFAULT_MAX_RETRIES, DEFAULT_MODEL, EFFORTS,
};
use vimmer_storyboard::illustrate::{
    estimate_cost, illustrate, review_enabled, Detail, IllustrateOptions, IllustrationReport,
    DEFAULT_CONCURRENCY as DEFAULT_ILLUSTRATE_JOBS, DEFAULT_EFFORT as DEFAULT_ILLUSTRATE_EFFORT,
    DEFAULT_MODEL as DEFAULT_ILLUSTRATE_MODEL,
};
use vimmer_storyboard::{convert_for, Language, Orientation, Storyboard};

/// Render a timeline JSON to MP4.
///
/// To make a video from plain text with Claude, run `vimmer generate --help`.
#[derive(Debug, Parser)]
#[command(
    name = "vimmer",
    version,
    after_help = "Generate from text: vimmer generate <input.txt> --lang zh -o out.mp4 (see `vimmer generate --help`)\nAdd illustrations to a saved storyboard: vimmer illustrate <storyboard.json> (see `vimmer illustrate --help`)\nCut a video from a project's own files: vimmer generate-from-media <project> --intent \"…\" (see `vimmer generate-from-media --help`)"
)]
struct Cli {
    /// Timeline JSON (see fixtures/sample-timeline.json).
    timeline: PathBuf,
    /// Output MP4 path.
    #[arg(short, long)]
    output: PathBuf,
    /// SubRip file whose cues replace the timeline's subtitle track.
    #[arg(long)]
    subtitles: Option<PathBuf>,
    /// Brand JSON (colors, fonts, logo; see fixtures/brand.example.json) that replaces the
    /// timeline's `brand`, so one brand file can serve many timelines.
    #[arg(long)]
    brand: Option<PathBuf>,
    /// The time you expect: a `vimmer-seen/1` digest (what the editor showed) or a whole
    /// `vimmer resolve --json` result. The measured time is compared with it before rendering:
    /// scenes that were estimates may move a little (300 ms or 10 %, 1 s in total; the changes
    /// are printed), anything else stops before rendering and exits non-zero.
    #[arg(long)]
    expect: Option<PathBuf>,
    #[command(flatten)]
    render: RenderArgs,
}

/// Write a storyboard from a text with Claude, check it, and render it to MP4.
///
/// Needs ANTHROPIC_API_KEY in the environment and the Python helper venv
/// (rust-core/crates/vimmer-storyboard/scripts/install_llm.sh). Every API call costs money:
/// the tokens and estimated cost are printed at the end.
#[derive(Debug, Parser)]
#[command(name = "vimmer generate", version)]
struct GenerateCli {
    /// Source text file (UTF-8).
    input: PathBuf,
    /// Language of narration and on-screen text.
    #[arg(long, value_enum)]
    lang: Lang,
    /// Output MP4 path. Required unless --no-render.
    #[arg(short, long, required_unless_present = "no_render")]
    output: Option<PathBuf>,
    /// Only generate and check the storyboard; do not render. Without --save-dir, the
    /// storyboard JSON goes to stdout.
    #[arg(long)]
    no_render: bool,
    /// Save storyboard.json, timeline.json, emphasis.json, usage.json and the raw API replies
    /// in this directory.
    #[arg(long)]
    save_dir: Option<PathBuf>,
    #[arg(long, value_enum, default_value_t = Orient::Landscape)]
    orientation: Orient,
    /// Wanted video length in seconds (default: Claude picks one that suits the text).
    #[arg(long)]
    target_seconds: Option<u32>,
    /// Claude model ID.
    #[arg(long, default_value = DEFAULT_MODEL)]
    model: String,
    /// Reasoning effort: low, medium, high, xhigh or max.
    #[arg(long, default_value = DEFAULT_EFFORT, value_parser = clap::builder::PossibleValuesParser::new(EFFORTS))]
    effort: String,
    /// Output token cap per API call (thinking included; default 32000).
    #[arg(long)]
    max_tokens: Option<u32>,
    /// How many times a storyboard that fails validation is sent back for a correction.
    #[arg(long, default_value_t = DEFAULT_MAX_RETRIES)]
    max_retries: u32,
    /// Seconds one API call may take before it is stopped.
    #[arg(long, default_value_t = 900)]
    llm_timeout: u64,
    /// Python interpreter with the anthropic SDK (default: $VIMMER_LLM_PYTHON, then
    /// ~/.local/share/vimmer/llm-venv/bin/python).
    #[arg(long)]
    llm_python: Option<PathBuf>,
    /// No background music. Without this flag Claude chooses a mood from the music library
    /// (remotion-renderer/public/assets/music/library) and the render picks a track for it.
    #[arg(long)]
    no_music: bool,
    #[command(flatten)]
    illustrate: IllustrateArgs,
    #[command(flatten)]
    render: RenderArgs,
}

/// Draw one SVG illustration per scene of a saved storyboard with Claude, and write (and
/// optionally render) a timeline that uses them.
///
/// Scenes that already have an `image` keep it. Pictures are cached in
/// remotion-renderer/public/generated/illustrations/, so running this again with the same
/// storyboard and model makes no API call. Costs money otherwise: the estimate is printed
/// before and the actual cost after.
#[derive(Debug, Parser)]
#[command(name = "vimmer illustrate", version)]
struct IllustrateCli {
    /// Storyboard JSON (e.g. storyboard.json from `vimmer generate --save-dir`).
    storyboard: PathBuf,
    /// Timeline to add the pictures to (same scenes as the storyboard, e.g. an edited
    /// timeline.json). Default: converted from the storyboard.
    #[arg(long)]
    timeline: Option<PathBuf>,
    /// Where to write the illustrated timeline. Default: timeline.illustrated.json next to the
    /// storyboard.
    #[arg(long)]
    timeline_out: Option<PathBuf>,
    /// Also render the illustrated timeline to this MP4.
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// Seconds one API call may take before it is stopped.
    #[arg(long, default_value_t = 600)]
    llm_timeout: u64,
    /// Python interpreter with the anthropic SDK (default: $VIMMER_LLM_PYTHON, then
    /// ~/.local/share/vimmer/llm-venv/bin/python).
    #[arg(long)]
    llm_python: Option<PathBuf>,
    /// Save the raw API replies and illustrations.json (per-scene usage) here.
    #[arg(long)]
    save_dir: Option<PathBuf>,
    #[command(flatten)]
    illustrate: IllustrateArgs,
    #[command(flatten)]
    render: RenderArgs,
}

/// Illustration options shared by `vimmer generate` and `vimmer illustrate`.
#[derive(Debug, Args)]
struct IllustrateArgs {
    /// Draw one SVG illustration per scene with Claude (costs money; the estimate is printed
    /// first). Always on for `vimmer illustrate`.
    #[arg(long)]
    illustrate: bool,
    /// Claude model for the illustrations.
    #[arg(long, default_value = DEFAULT_ILLUSTRATE_MODEL)]
    illustrate_model: String,
    /// Reasoning effort for the illustrations: low, medium, high, xhigh or max.
    #[arg(long, default_value = DEFAULT_ILLUSTRATE_EFFORT, value_parser = clap::builder::PossibleValuesParser::new(EFFORTS))]
    illustrate_effort: String,
    /// How elaborate the pictures are: `rich` (layered, lit, textured; about 3x the cost) or
    /// `simple` (the original flat pictures with a few dozen shapes).
    #[arg(long, default_value = "rich", value_parser = clap::builder::PossibleValuesParser::new(Detail::NAMES))]
    illustrate_detail: String,
    /// Look-and-revise round: after a picture is drawn and rendered, Claude looks at it once and
    /// either says it is fine or returns a corrected SVG (one more call per picture, and the
    /// estimate includes it). `auto`: on for `rich`, off for `simple`.
    #[arg(long, default_value = "auto", value_parser = ["auto", "on", "off"])]
    illustrate_review: String,
    /// Illustrations drawn at the same time.
    #[arg(long, default_value_t = DEFAULT_ILLUSTRATE_JOBS)]
    illustrate_jobs: usize,
    /// Headless Chrome used to turn the SVGs into PNGs (default: $VIMMER_CHROME, then the
    /// browser Remotion downloads into <remotion-dir>/node_modules/.remotion/).
    #[arg(long)]
    chrome: Option<PathBuf>,
}

/// Rendering options shared by `vimmer` and `vimmer generate`.
#[derive(Debug, Args)]
pub(crate) struct RenderArgs {
    /// Narrator avatar clips: `show` ready ones (a missing one is left out, with a warning),
    /// `require` them (stop when one is missing), or `off`. Clips are made by `vimmer avatar
    /// generate`, never by the render.
    #[arg(long, default_value = "show")]
    avatar: String,
    /// The avatar engine's install dir (default ~/.local/share/vimmer/avatar).
    #[arg(long)]
    avatar_home: Option<PathBuf>,
    /// Remotion project directory.
    #[arg(long, default_value = "remotion-renderer")]
    remotion_dir: PathBuf,
    /// Scratch directory for chunks.
    #[arg(long, default_value = "target/vimmer-work")]
    work_dir: PathBuf,
    /// Target length of each render chunk, in milliseconds.
    #[arg(long, default_value_t = DEFAULT_CHUNK_MS)]
    chunk_ms: u64,
    /// Parallel image normalization jobs.
    #[arg(long, default_value_t = 4)]
    preprocess_jobs: usize,
    /// Parallel Remotion render jobs.
    #[arg(long, default_value_t = 2)]
    render_jobs: usize,
    /// Render every chunk, neither reusing nor keeping rendered chunks (the render cache, on by
    /// default: chunks whose props, files, Remotion project, browser and system are unchanged are
    /// copied from it instead of being rendered, and a failed or stopped render resumes there).
    #[arg(long)]
    no_chunk_cache: bool,
    /// Where rendered chunks are kept (default: <remotion-dir>/public/generated/render-cache).
    #[arg(long)]
    chunk_cache_dir: Option<PathBuf>,
    /// Most the render cache keeps, e.g. 4G, 500M; least recently used chunks go first. `0` turns
    /// the cache off.
    #[arg(long, default_value = "4G", value_parser = vimmer_scheduler::chunk_cache::parse_size)]
    chunk_cache_max: u64,
    /// Time subtitles word by word from synthesized narration, using local speech recognition
    /// (whisper.cpp). Falls back to plain subtitles with a warning when whisper-cli or the model
    /// is missing. Without this flag: the timeline's `settings.subtitles.word_timing`, else on.
    #[arg(long, value_enum)]
    word_subtitles: Option<Toggle>,
    /// Create subtitle cues from what the narration says (its spoken line, else the scene text)
    /// for narrated scenes that no cue covers.
    /// `on`: only where the narration is not already on screen as text (scene text or text
    /// layers), so a sentence is not shown twice. `all`: every narrated scene, even when its
    /// text is on screen (captions for accessibility). Without this flag: the timeline's
    /// `settings.subtitles.auto`, else off (only cues already in the timeline get word timing,
    /// so a timeline keeps the subtitles it always had).
    #[arg(long, value_enum)]
    auto_subtitles: Option<AutoSubs>,
    /// whisper-cli binary (default: $VIMMER_WHISPER_CLI, then `whisper-cli` on PATH).
    #[arg(long)]
    whisper_cli: Option<PathBuf>,
    /// Whisper model file (default: $VIMMER_WHISPER_MODEL, then
    /// ~/.local/share/vimmer/models/ggml-large-v3-turbo-q5_0.bin).
    #[arg(long)]
    whisper_model: Option<PathBuf>,
    /// Recognition language: a whisper code such as zh, en or ja, or `auto` to let whisper detect
    /// it (default: the timeline's `settings.subtitles.language`, else guessed from each scene's
    /// text).
    #[arg(long)]
    whisper_language: Option<String>,
    /// Narration engine: `kokoro` (local neural TTS, the default; see README) or `say` (macOS).
    /// Without this flag, the timeline's `settings.tts.engine` decides, else $VIMMER_TTS, else
    /// Kokoro. With Kokoro, scenes that name a `say` voice (Samantha, Tingting …) still use
    /// `say`. When Kokoro is needed but cannot run, the render stops with an error that says how
    /// to install it (or pass --tts say, which overrides the timeline for this render only).
    #[arg(long, value_enum)]
    tts: Option<Tts>,
    /// Python interpreter with Kokoro installed (default: $VIMMER_KOKORO_PYTHON, then
    /// ~/.local/share/vimmer/kokoro-venv/bin/python).
    #[arg(long)]
    kokoro_python: Option<PathBuf>,
    /// Kokoro model directory (default: $VIMMER_KOKORO_MODELS, then
    /// ~/.local/share/vimmer/models/kokoro).
    #[arg(long)]
    kokoro_models: Option<PathBuf>,
    /// Make paid narration: scenes whose voice is an Azure voice (`ja-JP-NanamiNeural`) and whose
    /// clip is not cached yet are synthesized by Azure Speech, which bills by character (needs
    /// AZURE_SPEECH_KEY and AZURE_SPEECH_REGION). Without it such a render stops and says what it
    /// would cost; cached clips are used either way.
    #[arg(long)]
    allow_paid_voices: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Tts {
    Say,
    Kokoro,
    /// Azure neural voices (paid; the render asks first, or --allow-paid-voices).
    Azure,
}

fn engine_of(t: Tts) -> TtsEngine {
    match t {
        Tts::Say => TtsEngine::Say,
        Tts::Kokoro => TtsEngine::Kokoro,
        Tts::Azure => TtsEngine::Azure,
    }
}

/// The engine the render will narrate with when the timeline has no settings yet (a storyboard
/// being turned into one): `--tts`, else `$VIMMER_TTS`, else Kokoro. Scenes without a duration
/// are sized for it.
fn render_engine(args: &RenderArgs) -> TtsEngine {
    render_options(args).effective(None, &process_env).tts
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Toggle {
    On,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum AutoSubs {
    Off,
    On,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Lang {
    Zh,
    En,
    Ja,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Orient {
    Landscape,
    Portrait,
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().collect();
    let result = if args.get(1).is_some_and(|a| a == "generate") {
        let mut rest = args;
        rest.remove(1);
        rest[0] = "vimmer generate".into();
        run_generate(GenerateCli::parse_from(rest)).await
    } else if args.get(1).is_some_and(|a| a == "edit") {
        let mut rest = args;
        rest.remove(1);
        rest[0] = "vimmer edit".into();
        edit_cmd::run_edit(edit_cmd::EditCli::parse_from(rest)).await
    } else if args.get(1).is_some_and(|a| a == "illustrate") {
        let mut rest = args;
        rest.remove(1);
        rest[0] = "vimmer illustrate".into();
        run_illustrate(IllustrateCli::parse_from(rest)).await
    } else if args.get(1).is_some_and(|a| a == "check") {
        return check_cmd::main(args).await;
    } else if args.get(1).is_some_and(|a| a == "expand") {
        return expand_cmd::main(args);
    } else if args.get(1).is_some_and(|a| a == "beats") {
        return beats_cmd::main(args);
    } else if args.get(1).is_some_and(|a| a == "breakdown") {
        return breakdown_cmd::main(args);
    } else if args.get(1).is_some_and(|a| a == "remake") {
        return remake_cmd::main(args);
    } else if args.get(1).is_some_and(|a| a == "rasterize") {
        return rasterize_cmd::main(args);
    } else if args.get(1).is_some_and(|a| a == "music") {
        return music_cmd::main(args);
    } else if args.get(1).is_some_and(|a| a == "avatar") {
        return avatar_cmd::main(args).await;
    } else if args.get(1).is_some_and(|a| a == "resolve") {
        return resolve_cmd::main(args).await;
    } else if args.get(1).is_some_and(|a| a == "tts") {
        return tts_cmd::main(args).await;
    } else if args.get(1).is_some_and(|a| a == "assets") {
        return assets_cmd::main(args).await;
    } else if args.get(1).is_some_and(|a| a == "generate-from-media") {
        return cut_cmd::main(args);
    } else if args.get(1).is_some_and(|a| a == "scene-template") {
        return scene_template_cmd::main(args);
    } else if args.get(1).is_some_and(|a| a == "template") {
        return template_cmd::main(args);
    } else if args.get(1).is_some_and(|a| a == "product") {
        return product_cmd::main(args);
    } else if args.get(1).is_some_and(|a| a == "recipe") {
        return recipe_cmd::main(args);
    } else if args.get(1).is_some_and(|a| a == "serve") {
        return serve_cmd::main(args);
    } else if args.get(1).is_some_and(|a| a == "align-scenes") {
        return align_cmd::main(args).await;
    } else {
        run(Cli::parse_from(args)).await
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    let raw = tokio::fs::read_to_string(&cli.timeline).await?;
    let mut timeline: VideoTimeline = serde_json::from_str(&raw)?;
    if let Some(srt_path) = &cli.subtitles {
        let srt = tokio::fs::read_to_string(srt_path).await?;
        timeline.subtitles = vimmer_dsl::parse_srt(&srt)?;
    }
    if let Some(path) = &cli.brand {
        timeline.brand = Some(expand_cmd::load_brand(path)?);
    }
    let assets = timeline_assets(&cli.timeline);
    let seen = match &cli.expect {
        Some(path) => {
            let text = tokio::fs::read_to_string(path)
                .await
                .map_err(|e| format!("cannot read --expect {}: {e}", path.display()))?;
            Some(
                vimmer_scheduler::resolution::SeenDigest::parse(&text)
                    .map_err(|e| format!("--expect {}: {e}", path.display()))?,
            )
        }
        None => None,
    };
    let mut cfg = render_config(cli.render, cli.output, assets, timeline.settings.as_ref())?;
    cfg.seen = seen;
    render_with(timeline, cfg).await
}

/// Where a timeline file's own assets may be: its folder, and whether that folder wins over the
/// renderer's public dir. It wins only for a Studio project (a `project.json` next to the
/// timeline); for any other timeline the public dir comes first, as it always did, and the
/// folder only supplies files the public dir does not have.
pub(crate) fn timeline_assets(timeline: &Path) -> Option<(PathBuf, bool)> {
    let folder = std::path::absolute(timeline).ok()?.parent()?.to_path_buf();
    let is_project = is_project_folder(&folder);
    Some((folder, is_project))
}

/// A Studio project folder: it has a `project.json` or a media list (`media.json`).
pub(crate) fn is_project_folder(folder: &Path) -> bool {
    folder.join("project.json").is_file() || folder.join(vimmer_media::MANIFEST_FILE).is_file()
}

/// Files the timeline names by id (`asset:<id>`) become their current paths, read from the media
/// list of the first of `dirs` that has one: the prepare stage's first step, for the commands
/// that read files of a timeline outside a render (a render does it itself).
pub(crate) fn resolve_ids(timeline: &mut VideoTimeline, dirs: &[PathBuf]) -> Result<(), String> {
    let mut notes = Vec::new();
    vimmer_scheduler::localize::resolve_asset_ids(timeline, dirs, &mut notes).map_err(|e| e.to_string())?;
    for n in notes {
        eprintln!("note: {n}");
    }
    Ok(())
}

async fn render(
    timeline: VideoTimeline,
    args: RenderArgs,
    output: PathBuf,
    assets: Option<(PathBuf, bool)>,
) -> Result<(), Box<dyn std::error::Error>> {
    let cfg = render_config(args, output, assets, timeline.settings.as_ref())?;
    render_with(timeline, cfg).await
}

/// The flags as render options: a flag not given is `None`, so it does not override the
/// timeline's `settings`.
fn render_options(args: &RenderArgs) -> RenderOptions {
    RenderOptions {
        chunk_ms: args.chunk_ms,
        preprocess_jobs: args.preprocess_jobs,
        render_jobs: args.render_jobs,
        word_subtitles: args.word_subtitles.map(|t| t == Toggle::On),
        auto_subtitles: args.auto_subtitles.map(|a| match a {
            AutoSubs::Off => AutoSubtitles::Off,
            AutoSubs::On => AutoSubtitles::On,
            AutoSubs::All => AutoSubtitles::All,
        }),
        whisper_cli: args.whisper_cli.clone(),
        whisper_model: args.whisper_model.clone(),
        whisper_language: args.whisper_language.clone(),
        tts: args.tts.map(engine_of),
        kokoro_python: args.kokoro_python.clone(),
        kokoro_models: args.kokoro_models.clone(),
        allow_paid_voices: args.allow_paid_voices,
    }
}

/// The scheduler config for `args` and a timeline with `settings` (shared by the render and
/// `vimmer avatar`): flags over the timeline's settings over the environment
/// ([`RenderOptions::config`]).
pub(crate) fn render_config(
    args: RenderArgs,
    output: PathBuf,
    assets: Option<(PathBuf, bool)>,
    settings: Option<&vimmer_dsl::Settings>,
) -> Result<vimmer_scheduler::SchedulerConfig, String> {
    let avatar_mode = vimmer_scheduler::AvatarMode::parse(&args.avatar)
        .ok_or_else(|| format!("unknown --avatar `{}` (show, require or off)", args.avatar))?;
    let avatar_home = args.avatar_home.clone();
    let mut cfg = render_options(&args).config(
        settings,
        &process_env,
        args.work_dir,
        output,
        args.remotion_dir,
    );
    if let Some((folder, first)) = assets {
        cfg.asset_dirs = vec![folder];
        cfg.asset_dirs_first = first;
    }
    cfg.avatar.mode = avatar_mode;
    cfg.avatar.home = avatar_home;
    cfg.chunk_cache = vimmer_scheduler::ChunkCacheConfig {
        max_bytes: if args.no_chunk_cache { 0 } else { args.chunk_cache_max },
        dir: args.chunk_cache_dir.clone(),
    };
    Ok(cfg)
}

impl RenderArgs {
    pub(crate) fn work_dir_path(&self) -> PathBuf {
        self.work_dir.clone()
    }
}

async fn render_with(
    timeline: VideoTimeline,
    cfg: vimmer_scheduler::SchedulerConfig,
) -> Result<(), Box<dyn std::error::Error>> {
    let report = match render_timeline(
        timeline,
        cfg,
        Arc::new(FfmpegProbe::default()),
        Arc::new(SaySpeech::default()),
    )
    .await
    {
        Ok(report) => report,
        Err(vimmer_scheduler::SchedulerError::NeedsReview(review)) => {
            for line in review_lines(&review) {
                eprintln!("{line}");
            }
            return Err("the measured time differs from --expect; nothing was rendered".into());
        }
        Err(e) => return Err(e.into()),
    };
    for warning in &report.warnings {
        eprintln!("warning: {warning}");
    }
    for note in &report.notes {
        println!("{note}");
    }
    if let Some(changes) = &report.time_changes {
        println!("{}", changes.note());
    }
    println!(
        "rendered {} chunk(s) ({}), normalized {} image(s) -> {}",
        report.chunks,
        report.chunk_line(),
        report.normalized_images,
        report.output.display()
    );
    if report.encoded_videos > 0 {
        println!("encoded {} video clip file(s)", report.encoded_videos);
    }
    Ok(())
}

/// `--expect` stopped the render: why, and each scene's expected and measured length.
fn review_lines(review: &vimmer_scheduler::resolution::TimeReview) -> Vec<String> {
    let c = &review.changes;
    let mut lines = vec![format!("{review}")];
    for s in &c.scenes {
        lines.push(format!(
            "  scene `{}`: expected {} ms ({}), measured {} ms ({:+} ms)",
            s.id,
            s.seen_ms,
            if s.seen_estimated { "estimated" } else { "measured" },
            s.ms,
            s.ms as i64 - s.seen_ms as i64
        ));
    }
    lines.push(format!(
        "  total: expected {} ms, measured {} ms; the narration is in the cache now, so `vimmer resolve --json` gives the new time to --expect",
        c.seen_total_ms, c.total_ms
    ));
    lines
}

async fn run_generate(cli: GenerateCli) -> Result<(), Box<dyn std::error::Error>> {
    let text = tokio::fs::read_to_string(&cli.input)
        .await
        .map_err(|e| format!("cannot read {}: {e}", cli.input.display()))?;
    let helper = LlmHelper::locate(cli.llm_python.as_deref())?;
    let mut opts = GenerateOptions::new(
        text,
        match cli.lang {
            Lang::Zh => Language::Zh,
            Lang::En => Language::En,
            Lang::Ja => Language::Ja,
        },
    );
    opts.orientation = match cli.orientation {
        Orient::Landscape => Orientation::Landscape,
        Orient::Portrait => Orientation::Portrait,
    };
    opts.target_seconds = cli.target_seconds;
    opts.model = cli.model.clone();
    opts.effort = cli.effort.clone();
    opts.max_tokens = cli.max_tokens;
    opts.max_retries = cli.max_retries;
    opts.timeout = Duration::from_secs(cli.llm_timeout.max(1));
    opts.record_dir = cli.save_dir.clone();
    opts.tts = render_engine(&cli.render);
    if !cli.no_music {
        let public_dir = cli.render.remotion_dir.join("public");
        match vimmer_dsl::MusicLibrary::load(&public_dir) {
            Ok((library, _)) => opts.music_moods = library.main_moods(),
            Err(e) => eprintln!("warning: no background music: {e}"),
        }
    }

    let (limits, watcher) = ctrl_c_limits();
    let llm_work = cli.render.work_dir.join("llm");
    eprintln!(
        "generating a {} storyboard with {} (effort {}) ...",
        lang_name(cli.lang),
        helper.other_model().unwrap_or_else(|| opts.model.clone()),
        opts.effort
    );
    let helper_for_illustrations = helper.clone();
    let generate_limits = limits.clone();
    let outcome =
        tokio::task::spawn_blocking(move || generate(&helper, &opts, &llm_work, &generate_limits))
            .await?;

    let mut generated = match outcome {
        Ok(g) => g,
        Err(failure) => {
            watcher.abort();
            report_failure(&failure, &cli);
            return Err(Box::new(failure));
        }
    };
    for attempt in &generated.attempts {
        for w in &attempt.warnings {
            eprintln!("note: {w}");
        }
    }
    for w in &generated.conversion.warnings {
        eprintln!("warning: {w}");
    }
    let timeline = &generated.conversion.timeline;
    eprintln!(
        "storyboard ok: \"{}\", {} scenes, {:.1} s; {} attempt(s), {} retr{}",
        generated.storyboard.title,
        timeline.scenes.len(),
        timeline.total_duration_ms() as f64 / 1000.0,
        generated.attempts.len(),
        generated.retries(),
        if generated.retries() == 1 { "y" } else { "ies" }
    );
    eprintln!("usage: {}", generated.usage);
    if let Some(pick) = timeline.music.as_ref().and_then(|m| m.pick.as_ref()) {
        eprintln!(
            "music: mood `{}`{} (the track is picked at render time; see `vimmer music pick`)",
            pick.mood,
            pick.energy
                .map_or(String::new(), |e| format!(", energy {e:.2}"))
        );
    }

    let illustrations = if cli.illustrate.illustrate {
        let report = run_illustrations(
            helper_for_illustrations,
            generated.storyboard.clone(),
            &cli.illustrate,
            &cli.render,
            Duration::from_secs(cli.llm_timeout.max(1)),
            cli.save_dir.clone(),
            limits.clone(),
        )
        .await?;
        report.apply(&mut generated.conversion.timeline)?;
        eprintln!(
            "total usage (storyboard + illustrations): ${:.4}",
            generated.usage.cost_usd + report.usage.cost_usd
        );
        Some(report)
    } else {
        None
    };
    watcher.abort();
    if limits.cancelled.as_ref()() {
        return Err("cancelled".into());
    }

    if let Some(dir) = &cli.save_dir {
        save_artifacts(dir, &generated, &cli, illustrations.as_ref())?;
        eprintln!("saved storyboard, timeline and usage in {}", dir.display());
    } else if cli.no_render {
        println!("{}", serde_json::to_string_pretty(&generated.storyboard)?);
    }
    if cli.no_render {
        return Ok(());
    }
    let output = cli
        .output
        .clone()
        .expect("clap requires --output without --no-render");
    render(generated.conversion.timeline, cli.render, output, None).await
}

/// Ctrl-C stops the helpers (they run in their own process group, so they would not see the
/// terminal's SIGINT) instead of leaving a paid API call running.
fn ctrl_c_limits() -> (Limits, tokio::task::JoinHandle<()>) {
    let cancelled = Arc::new(AtomicBool::new(false));
    let flag = cancelled.clone();
    let watcher = tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            eprintln!("cancelling ...");
            flag.store(true, Ordering::SeqCst);
        }
    });
    let limits = Limits {
        timeout: None,
        cancelled: Arc::new(move || cancelled.load(Ordering::SeqCst)),
    };
    (limits, watcher)
}

/// The headless Chrome for rasterizing: --chrome, $VIMMER_CHROME, Remotion's download; when
/// Remotion has not downloaded one yet, `remotion browser ensure` fetches it.
fn locate_chrome(chrome: Option<PathBuf>, remotion_dir: &Path, limits: &Limits) -> Option<PathBuf> {
    if chrome.is_some() {
        return chrome;
    }
    if let Some(p) = find_chrome(remotion_dir) {
        return Some(p);
    }
    let remotion = remotion_dir.join("node_modules/.bin/remotion");
    if !remotion.is_file() {
        return None;
    }
    eprintln!("downloading Remotion's headless Chrome (remotion browser ensure) ...");
    let mut cmd = std::process::Command::new(remotion);
    cmd.arg("browser").arg("ensure").current_dir(remotion_dir);
    let _ = run_limited(cmd, &limits.with_timeout(Duration::from_secs(900)));
    find_chrome(remotion_dir)
}

/// Prints the estimate, draws the illustrations and prints what they cost. Problems become
/// warnings; only a crashed task is an error.
async fn run_illustrations(
    helper: LlmHelper,
    storyboard: Storyboard,
    args: &IllustrateArgs,
    render: &RenderArgs,
    timeout: Duration,
    record_dir: Option<PathBuf>,
    limits: Limits,
) -> Result<IllustrationReport, Box<dyn std::error::Error>> {
    let todo = storyboard
        .scenes
        .iter()
        .filter(|s| s.image.is_none())
        .count();
    let model = args.illustrate_model.clone();
    let detail = Detail::parse(&args.illustrate_detail).unwrap_or_default();
    let review = match args.illustrate_review.as_str() {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    };
    let reviewing = review_enabled(detail, review);
    match estimate_cost(&model, &args.illustrate_effort, detail, todo, reviewing) {
        Some((typical, worst)) => eprintln!(
            "illustrating {todo} scene(s) with {model} (effort {}, detail {detail}, review {}): estimated ${typical:.2} (at most about ${worst:.2} if every picture needs a correction; the review is counted at its upper bound; cached pictures are free)",
            args.illustrate_effort,
            if reviewing { "on" } else { "off" }
        ),
        None => eprintln!(
            "illustrating {todo} scene(s) with {model}: no price known for this model, cost not estimated"
        ),
    }
    let chrome_limits = limits.clone();
    let (chrome_arg, remotion_dir) = (args.chrome.clone(), render.remotion_dir.clone());
    let chrome = tokio::task::spawn_blocking(move || {
        locate_chrome(chrome_arg, &remotion_dir, &chrome_limits)
    })
    .await?;
    let Some(chrome) = chrome else {
        eprintln!(
            "warning: no headless Chrome to turn the SVGs into pictures (run `npm ci` in {}, or pass --chrome); rendering without illustrations",
            render.remotion_dir.display()
        );
        return Ok(IllustrationReport::default());
    };
    let mut opts = IllustrateOptions::new(render.remotion_dir.join("public"), chrome);
    opts.model = model;
    opts.effort = args.illustrate_effort.clone();
    opts.detail = detail;
    opts.review = review;
    opts.concurrency = args.illustrate_jobs.max(1);
    opts.timeout = timeout;
    opts.record_dir = record_dir;
    let work = render.work_dir.join("illustrate");
    let report = tokio::task::spawn_blocking(move || {
        illustrate(&helper, &storyboard, &opts, &work, &limits, &|e| {
            eprintln!("{e}")
        })
    })
    .await?;
    for w in report.all_warnings() {
        eprintln!("warning: illustration: {w}");
    }
    if let Some(reason) = &report.unavailable {
        eprintln!(
            "warning: illustrations unavailable: {reason}. The video is made without the missing pictures."
        );
    }
    let calls: u32 = report.scenes.iter().map(|s| s.calls).sum();
    eprintln!(
        "illustrations: {} of {todo} scene(s) drawn ({} cached), {} scene call(s); actual cost: {}",
        report.drawn(),
        report.scenes.iter().filter(|s| s.cached).count(),
        calls,
        report.usage
    );
    Ok(report)
}

async fn run_illustrate(cli: IllustrateCli) -> Result<(), Box<dyn std::error::Error>> {
    let raw = tokio::fs::read_to_string(&cli.storyboard)
        .await
        .map_err(|e| format!("cannot read {}: {e}", cli.storyboard.display()))?;
    let storyboard: Storyboard = serde_json::from_str(&raw)
        .map_err(|e| format!("{} is not a storyboard: {e}", cli.storyboard.display()))?;
    let mut timeline = match &cli.timeline {
        Some(path) => {
            let raw = tokio::fs::read_to_string(path)
                .await
                .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            serde_json::from_str::<VideoTimeline>(&raw)?
        }
        None => convert_for(&storyboard, render_engine(&cli.render))?.timeline,
    };
    if timeline.scenes.len() != storyboard.scenes.len() {
        return Err(format!(
            "the timeline has {} scenes but the storyboard has {}",
            timeline.scenes.len(),
            storyboard.scenes.len()
        )
        .into());
    }
    let helper = LlmHelper::locate(cli.llm_python.as_deref())?;
    let (limits, watcher) = ctrl_c_limits();
    let report = run_illustrations(
        helper,
        storyboard,
        &cli.illustrate,
        &cli.render,
        Duration::from_secs(cli.llm_timeout.max(1)),
        cli.save_dir.clone(),
        limits.clone(),
    )
    .await?;
    watcher.abort();
    if limits.cancelled.as_ref()() {
        return Err("cancelled".into());
    }
    report.apply(&mut timeline)?;
    let out = cli.timeline_out.clone().unwrap_or_else(|| {
        cli.storyboard
            .parent()
            .unwrap_or(Path::new("."))
            .join("timeline.illustrated.json")
    });
    std::fs::write(&out, serde_json::to_string_pretty(&timeline)? + "\n")
        .map_err(|e| format!("cannot write {}: {e}", out.display()))?;
    eprintln!("wrote {}", out.display());
    if let Some(dir) = &cli.save_dir {
        std::fs::create_dir_all(dir)?;
        std::fs::write(
            dir.join("illustrations.json"),
            serde_json::to_string_pretty(&report)? + "\n",
        )?;
    }
    match cli.output {
        Some(output) => render(timeline, cli.render, output, None).await,
        None => Ok(()),
    }
}

fn lang_name(l: Lang) -> &'static str {
    match l {
        Lang::Zh => "zh",
        Lang::En => "en",
        Lang::Ja => "ja",
    }
}

fn report_failure(failure: &GenerateFailure, cli: &GenerateCli) {
    for a in &failure.attempts {
        if let Some(e) = &a.error {
            eprintln!(
                "attempt {}: {}",
                a.attempt,
                e.lines().next().unwrap_or_default()
            );
        }
    }
    if !failure.attempts.is_empty() {
        eprintln!("usage so far: {}", failure.usage);
    }
    if let Some(dir) = &cli.save_dir {
        let summary = usage_json(
            cli,
            &failure.attempts,
            &failure.usage,
            Some(&failure.message),
        );
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(
            dir.join("usage.json"),
            serde_json::to_string_pretty(&summary).unwrap_or_default() + "\n",
        );
    }
}

fn usage_json(
    cli: &GenerateCli,
    attempts: &[vimmer_storyboard::generate::Attempt],
    total: &vimmer_storyboard::generate::Usage,
    error: Option<&str>,
) -> serde_json::Value {
    json!({
        "model": cli.model,
        "effort": cli.effort,
        "language": lang_name(cli.lang),
        "input": cli.input,
        "attempts": attempts,
        "retries": attempts.len().saturating_sub(1),
        "total": total,
        "error": error,
    })
}

fn save_artifacts(
    dir: &Path,
    generated: &Generated,
    cli: &GenerateCli,
    illustrations: Option<&IllustrationReport>,
) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;
    let write = |name: &str, value: String| -> Result<(), Box<dyn std::error::Error>> {
        std::fs::write(dir.join(name), value + "\n")
            .map_err(|e| format!("cannot write {}: {e}", dir.join(name).display()).into())
    };
    write(
        "storyboard.json",
        serde_json::to_string_pretty(&generated.storyboard)?,
    )?;
    write(
        "timeline.json",
        serde_json::to_string_pretty(&generated.conversion.timeline)?,
    )?;
    write(
        "emphasis.json",
        serde_json::to_string_pretty(&generated.conversion.emphasis)?,
    )?;
    write(
        "usage.json",
        serde_json::to_string_pretty(&usage_json(
            cli,
            &generated.attempts,
            &generated.usage,
            None,
        ))?,
    )?;
    if let Some(report) = illustrations {
        write("illustrations.json", serde_json::to_string_pretty(report)?)?;
    }
    Ok(())
}
