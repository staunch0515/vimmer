//! `vimmer check`: rule-based quality check of a timeline (no AI, no network).
//!
//! The timeline's time is resolved first, as the render will resolve it
//! (`vimmer_scheduler::resolve_without_render`: `Fast`, or `Strict` with `--synth`), and the
//! result is handed to the check (`CheckOptions::resolved`), which reads narration stretches,
//! text pages, clip fits, cuts and the expected rendered length from it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, ValueEnum};
use vimmer_check::{check_timeline, report::render_human, CheckOptions, Finding, Report, Severity, Suggestion, SCHEMA};
use vimmer_dsl::resolve::ResolvedTimeline;
use vimmer_dsl::VideoTimeline;
use vimmer_media::TtsEngine;
use vimmer_scheduler::{
    process_env, resolve_without_render, MeasureEnv, MeasureMode, RenderOptions,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Tts {
    Say,
    Kokoro,
    /// Azure neural voices (paid; the render asks first, or --allow-paid-voices).
    Azure,
}

/// Find quality problems in a timeline before (or after) rendering: text that overflows,
/// subtitles that are too long or too fast, safe-area and motion problems, missing or clipped
/// audio, cut-off clips and narration, missing or low-resolution images.
///
/// Exit code: 0 without errors, 1 with errors (with --strict also with warnings), 2 when the
/// timeline cannot be read or parsed.
#[derive(Debug, Parser)]
#[command(name = "vimmer check", version)]
struct CheckCli {
    /// Timeline JSON.
    timeline: PathBuf,
    /// Print the report as JSON (schema `vimmer-check/1`, see README).
    #[arg(long)]
    json: bool,
    /// Brand JSON that replaces the timeline's `brand` (as `vimmer --brand`).
    #[arg(long)]
    brand: Option<PathBuf>,
    /// Treat warnings as errors for the exit code.
    #[arg(long)]
    strict: bool,
    /// Also check this rendered MP4: streams, frame size, duration, peak, clipping, loudness.
    #[arg(long)]
    rendered: Option<PathBuf>,
    /// Synthesize the narration with the render's engine (through the render's cache) and detect
    /// the music's beats, and measure them instead of estimating. Slow the first time; later
    /// renders reuse the files.
    #[arg(long)]
    synth: bool,
    /// Narration engine the render will use, for the narration-length estimate: `say` or
    /// `kokoro`, overriding the timeline's `settings.tts.engine` (default, as in the render: the
    /// timeline's setting, else $VIMMER_TTS, else Kokoro; scenes that name a `say` voice are
    /// estimated as `say`).
    #[arg(long, value_enum)]
    tts: Option<Tts>,
    /// Directory that image and audio paths are relative to (default: <remotion-dir>/public,
    /// else the nearest remotion-renderer/public above the timeline or the current directory).
    #[arg(long)]
    public_dir: Option<PathBuf>,
    /// Studio project folder whose own files the timeline names (`assets/…`, `recordings/…`).
    /// They are found the way the desktop app's render finds them: staged into
    /// <public-dir>/generated/project/, a project file winning over a public one. Default: the
    /// timeline's folder when it holds a `project.json`.
    #[arg(long)]
    project: Option<PathBuf>,
    /// Remotion project directory.
    #[arg(long, default_value = "remotion-renderer")]
    remotion_dir: PathBuf,
    /// ffmpeg binary.
    #[arg(long, default_value = "ffmpeg")]
    ffmpeg: PathBuf,
}

pub async fn main(mut args: Vec<OsString>) -> ExitCode {
    args.remove(1);
    args[0] = "vimmer check".into();
    let cli = CheckCli::parse_from(args);

    let loaded = load(&cli.timeline).and_then(|mut t| {
        if let Some(path) = &cli.brand {
            t.brand = Some(crate::expand_cmd::load_brand(path)?);
        }
        Ok(t)
    });
    let mut timeline = match loaded {
        Ok(t) => t,
        Err(e) => {
            if cli.json {
                println!(
                    "{}",
                    serde_json::json!({ "schema": SCHEMA, "timeline": cli.timeline.display().to_string(), "error": e })
                );
            } else {
                eprintln!("error: {e}");
            }
            return ExitCode::from(2);
        }
    };
    // The engine as the render chooses it: --tts, else the timeline's settings, else the
    // environment, else Kokoro (`RenderOptions`, the render's own rule).
    let flags = RenderOptions {
        tts: cli.tts.map(|t| match t {
            Tts::Say => TtsEngine::Say,
            Tts::Kokoro => TtsEngine::Kokoro,
            Tts::Azure => TtsEngine::Azure,
        }),
        ..RenderOptions::default()
    };
    let mut opts = CheckOptions {
        public_dir: find_public_dir(&cli),
        rendered: cli.rendered.clone(),
        ffmpeg: cli.ffmpeg.clone(),
        tts: flags
            .effective(timeline.settings.as_ref(), &process_env)
            .tts,
        resolved: None,
    };
    let project = find_project(&cli);
    // Files named by id become their current paths first, as in a render; an id that names no
    // file is an error finding (the field then names no file the checks can read).
    let mut id_findings = Vec::new();
    {
        let dirs: Vec<PathBuf> = project.iter().cloned().collect();
        let mut id_notes = Vec::new();
        let (_, errors) =
            vimmer_scheduler::localize::resolve_asset_refs(&mut timeline, &dirs, &mut id_notes);
        id_findings.extend(vimmer_check::asset_id_findings(&errors));
        for n in id_notes {
            id_findings.push(Finding::new(Severity::Info, "asset.renamed", n, Suggestion::text("")));
        }
    }
    // The time the render will use, from the timeline before staging (staging renames files,
    // not time). Without a public dir nothing can be measured: the check estimates as before.
    let mut notes = Vec::new();
    if let Some(public) = &opts.public_dir {
        let (resolved, n) = resolve_for_check(
            &timeline,
            &cli,
            public,
            project.as_deref(),
            &flags,
            opts.tts,
        )
        .await;
        opts.resolved = resolved;
        notes = n;
    }
    let mut checked = timeline.clone();
    let renamed = match (&project, &opts.public_dir) {
        (Some(project), Some(public)) => {
            vimmer_scheduler::localize::stage_project_for_check(&mut checked, project, public)
        }
        _ => Vec::new(),
    };
    let mut findings = id_findings;
    findings.extend(check_timeline(&checked, &opts));
    findings.extend(notes);
    vimmer_check::restore_paths(&mut findings, &renamed);
    let report = Report::new(findings, Some(&cli.timeline), cli.rendered.as_deref());
    if cli.json {
        match serde_json::to_string_pretty(&report) {
            Ok(s) => println!("{s}"),
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::from(2);
            }
        }
    } else {
        print!(
            "{}",
            render_human(&report, &vimmer_check::expanded(&timeline))
        );
    }
    ExitCode::from(report.exit_code(cli.strict))
}

/// Resolves `timeline` for the check: `Fast`, or `Strict` with `--synth` (narration synthesized
/// with `engine`, beats detected). A `Strict` failure (no Kokoro, `say` failing) is a
/// `narration.synth_failed` warning and the check goes on with `Fast`. When the `Fast` result
/// waits for beats, they are detected into the beat cache (as the check always did) and the
/// timeline resolved again. `None` when it cannot be resolved at all: the check then estimates.
async fn resolve_for_check(
    timeline: &VideoTimeline,
    cli: &CheckCli,
    public: &Path,
    project: Option<&Path>,
    flags: &RenderOptions,
    engine: TtsEngine,
) -> (Option<ResolvedTimeline>, Vec<Finding>) {
    let mut notes = Vec::new();
    let work = std::env::temp_dir().join("vimmer-check-unused");
    let mut cfg = flags.clone().config(
        timeline.settings.as_ref(),
        &process_env,
        work.clone(),
        work.join("unused.mp4"),
        cli.remotion_dir.clone(),
    );
    cfg.public_dir = public.to_path_buf();
    cfg.ffmpeg = cli.ffmpeg.clone();
    // A project's own files win over the public dir's, as in a project render (and as the
    // check's staging finds them).
    let project = project.and_then(|p| std::path::absolute(p).ok());
    if let Some(dir) = &project {
        cfg.project_files_first(dir.clone());
    }
    let Ok(cfg) = cfg.absolutized() else {
        return (None, notes);
    };
    let beats_dir = cfg.public_dir.join("generated").join("beats");
    let (ffmpeg, public_abs) = (cfg.ffmpeg.clone(), cfg.public_dir.clone());
    let env = MeasureEnv::with_system_tools(cfg, project.clone(), None);

    let mut resolution = None;
    if cli.synth {
        match resolve_without_render(timeline, &env, MeasureMode::Strict).await {
            Ok(r) => resolution = Some(r),
            Err(e) => notes.push(Finding::new(
                Severity::Warning,
                "narration.synth_failed",
                format!("could not synthesize the narration ({e}); using the estimate"),
                Suggestion::text(format!(
                    "install the {} voice engine, pass --tts say, or drop --synth",
                    engine.as_str()
                )),
            )),
        }
    }
    if resolution.is_none() {
        resolution = resolve_without_render(timeline, &env, MeasureMode::Fast).await.ok();
    }
    let Some(mut resolved) = resolution.map(|r| r.resolved) else {
        return (None, notes);
    };
    if let Some(rel) = vimmer_check::sfx::beats_to_detect(&resolved) {
        let file = project
            .as_ref()
            .map(|p| p.join(&rel))
            .filter(|f| f.is_file())
            .unwrap_or_else(|| public_abs.join(&rel));
        // A failure is reported by the beat check itself (`beats.undetected`).
        if vimmer_media::detect_beats_cached(&ffmpeg, &file, &beats_dir).is_ok() {
            if let Ok(r) = resolve_without_render(timeline, &env, MeasureMode::Fast).await {
                resolved = r.resolved;
            }
        }
    }
    (Some(resolved), notes)
}

fn load(path: &Path) -> Result<VideoTimeline, String> {
    let raw = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    serde_json::from_str(&raw).map_err(|e| format!("cannot parse {}: {e}", path.display()))
}

/// `--project`, else the timeline's folder when it is a Studio project.
fn find_project(cli: &CheckCli) -> Option<PathBuf> {
    if let Some(dir) = &cli.project {
        return Some(dir.clone());
    }
    let dir = cli.timeline.parent()?;
    let dir = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
    crate::is_project_folder(dir).then(|| dir.to_path_buf())
}

fn find_public_dir(cli: &CheckCli) -> Option<PathBuf> {
    if let Some(dir) = &cli.public_dir {
        return Some(dir.clone());
    }
    let direct = cli.remotion_dir.join("public");
    if direct.is_dir() {
        return Some(direct);
    }
    let starts = [
        std::path::absolute(&cli.timeline).ok(),
        std::env::current_dir().ok(),
    ];
    starts.into_iter().flatten().find_map(|start| {
        start
            .ancestors()
            .map(|a| a.join("remotion-renderer").join("public"))
            .find(|p| p.is_dir())
    })
}
