//! `vimmer resolve`: the time a render will use, without rendering (`docs/P1-时间解析设计.md`
//! C.1 step 5). Prints, per scene, the saved length, the resolved length and why; or, with
//! `--json`, the `vimmer-resolve/1` JSON of `docs/P1-解析接口.md` (the same object the desktop
//! command `resolve_timeline` and the dev server's `/__vimmer/resolve` return).

use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::Read;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, ValueEnum};
use vimmer_dsl::resolve::{DriverKind, DurationMode, ResolvedScene, Severity, SPEECH_TAIL_MS};
use vimmer_dsl::VideoTimeline;
use vimmer_media::{FfmpegProbe, SaySpeech, TtsEngine};
use vimmer_scheduler::{
    process_env, resolve_failure_json, resolve_without_render, BeatsStatus, MeasureEnv,
    MeasureMode, RenderOptions, Resolution, Source,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Mode {
    /// Read the caches, estimate what is not in them (no synthesis, no beat detection).
    Fast,
    /// Synthesize missing narration, detect beats and recognize speech, as a render does.
    Strict,
    /// As `fast`, but recognize the speech subtitles and text pages need (no synthesis).
    Recognize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Tts {
    Say,
    Kokoro,
}

/// Resolve a timeline's time as the render will: narration stretching scenes, cuts on the
/// music's beats, text pages, how each clip fills its scene, and the problems of the result.
///
/// Exit code: 0 when the result has no error, 1 when it has (the render would fail or refuse),
/// 2 when the timeline cannot be read or parsed, or narration cannot be made (`--mode strict`).
#[derive(Debug, Parser)]
#[command(name = "vimmer resolve", version)]
pub struct ResolveCli {
    /// Timeline JSON, or `-` for standard input.
    timeline: PathBuf,
    /// `fast` (default): what the caches know, the rest estimated. `strict`: measure everything.
    #[arg(long, value_enum, default_value = "fast")]
    mode: Mode,
    /// Print the `vimmer-resolve/1` JSON (docs/P1-解析接口.md).
    #[arg(long)]
    json: bool,
    /// Narration engine: `say` or `kokoro`. Overrides the timeline's `settings.tts.engine` for
    /// this run (default, as a render: the timeline's setting, else $VIMMER_TTS, else Kokoro).
    #[arg(long, value_enum)]
    tts: Option<Tts>,
    /// Python interpreter with Kokoro installed (default as for a render).
    #[arg(long)]
    kokoro_python: Option<PathBuf>,
    /// Kokoro model directory (default as for a render).
    #[arg(long)]
    kokoro_models: Option<PathBuf>,
    /// Brand JSON that replaces the timeline's `brand` (as `vimmer --brand`).
    #[arg(long)]
    brand: Option<PathBuf>,
    /// Directory that image and audio paths are relative to (default: <remotion-dir>/public,
    /// else the nearest remotion-renderer/public above the timeline or the current directory).
    #[arg(long)]
    public_dir: Option<PathBuf>,
    /// Studio project folder whose own files the timeline names; they win over the public dir's
    /// and their lengths come from its `media.json`. Default: the timeline's folder when it holds
    /// a `project.json`.
    #[arg(long)]
    project: Option<PathBuf>,
    /// Remotion project directory.
    #[arg(long, default_value = "remotion-renderer")]
    remotion_dir: PathBuf,
    /// ffmpeg binary (ffprobe is looked for next to it).
    #[arg(long, default_value = "ffmpeg")]
    ffmpeg: PathBuf,
}

pub async fn main(mut args: Vec<OsString>) -> ExitCode {
    args.remove(1);
    args[0] = "vimmer resolve".into();
    let cli = ResolveCli::parse_from(args);
    let json = cli.json;
    match run(&cli).await {
        Ok((resolution, engine)) => {
            if json {
                match serde_json::to_string_pretty(&resolution) {
                    Ok(s) => println!("{s}"),
                    Err(e) => {
                        println!("{}", resolve_failure_json(&[e.to_string()], false));
                        return ExitCode::from(2);
                    }
                }
            } else {
                print!("{}", human(&resolution, &engine));
            }
            if resolution.has_errors {
                ExitCode::from(1)
            } else {
                ExitCode::SUCCESS
            }
        }
        Err((error, cancelled)) => {
            if json {
                println!("{}", resolve_failure_json(&[error], cancelled));
            } else {
                eprintln!("error: {error}");
            }
            ExitCode::from(2)
        }
    }
}

/// The resolution, and which narration engine it used and who chose it (for the human output).
async fn run(cli: &ResolveCli) -> Result<(Resolution, String), (String, bool)> {
    let fail = |e: String| (e, false);
    let stdin = cli.timeline.as_os_str() == "-";
    let raw = if stdin {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s).map(|_| s)
    } else {
        std::fs::read_to_string(&cli.timeline)
    }
    .map_err(|e| fail(format!("cannot read the timeline: {e}")))?;
    let mut timeline: VideoTimeline =
        serde_json::from_str(&raw).map_err(|e| fail(format!("cannot parse the timeline: {e}")))?;
    if let Some(path) = &cli.brand {
        timeline.brand = Some(crate::expand_cmd::load_brand(path).map_err(fail)?);
    }

    let opts = RenderOptions {
        tts: cli.tts.map(|t| match t {
            Tts::Say => TtsEngine::Say,
            Tts::Kokoro => TtsEngine::Kokoro,
        }),
        kokoro_python: cli.kokoro_python.clone(),
        kokoro_models: cli.kokoro_models.clone(),
        ..RenderOptions::default()
    };
    let chosen = opts.effective(timeline.settings.as_ref(), &process_env);
    let engine = format!(
        "{} ({})",
        chosen.tts.as_str(),
        match chosen.tts_from {
            Source::Flag => "--tts",
            Source::Timeline => "the timeline's settings.tts.engine",
            Source::Env => "$VIMMER_TTS",
            Source::Default => "the default",
        }
    );
    let work = std::env::temp_dir().join("vimmer-resolve-unused");
    let mut cfg = opts.config(
        timeline.settings.as_ref(),
        &process_env,
        work.clone(),
        work.join("unused.mp4"),
        cli.remotion_dir.clone(),
    );
    if let Some(public) = public_dir(cli) {
        cfg.public_dir = public;
    }
    cfg.ffmpeg = cli.ffmpeg.clone();
    // A project's files win over the public dir's and its media list has their lengths; a plain
    // timeline's folder only supplies files the public dir lacks (as `vimmer <timeline>`).
    let project = project_dir(cli);
    let folder = (!stdin)
        .then(|| crate::timeline_assets(&cli.timeline))
        .flatten();
    match (&project, folder) {
        (Some(dir), _) => {
            cfg.asset_dirs = vec![dir.clone()];
            cfg.asset_dirs_first = true;
        }
        (None, Some((dir, first))) => {
            cfg.asset_dirs = vec![dir];
            cfg.asset_dirs_first = first;
        }
        (None, None) => {}
    }
    let cfg = cfg.absolutized().map_err(|e| fail(e.to_string()))?;
    let probe = Arc::new(FfmpegProbe {
        binary: cfg.ffmpeg.clone(),
    });
    let speech = Arc::new(SaySpeech {
        ffmpeg: cfg.ffmpeg.clone(),
        ..SaySpeech::default()
    });
    let mut env = MeasureEnv::new(cfg, probe, speech);
    env.project_dir = project;
    let mode = match cli.mode {
        Mode::Fast => MeasureMode::Fast,
        Mode::Strict => MeasureMode::Strict,
        Mode::Recognize => {
            env.recognize_speech = true;
            MeasureMode::Fast
        }
    };
    resolve_without_render(&timeline, &env, mode)
        .await
        .map(|r| (r, engine))
        .map_err(|e| {
            let cancelled = matches!(e, vimmer_scheduler::SchedulerError::Cancelled);
            (e.to_string(), cancelled)
        })
}

/// `--project`, else the timeline's folder when it is a Studio project.
fn project_dir(cli: &ResolveCli) -> Option<PathBuf> {
    if let Some(dir) = &cli.project {
        return std::path::absolute(dir).ok();
    }
    if cli.timeline.as_os_str() == "-" {
        return None;
    }
    let (folder, is_project) = crate::timeline_assets(&cli.timeline)?;
    is_project.then_some(folder)
}

/// As `vimmer check`: `--public-dir`, else `<remotion-dir>/public`, else the nearest
/// `remotion-renderer/public` above the timeline or the current directory.
fn public_dir(cli: &ResolveCli) -> Option<PathBuf> {
    if let Some(dir) = &cli.public_dir {
        return Some(dir.clone());
    }
    let direct = cli.remotion_dir.join("public");
    if direct.is_dir() {
        return Some(direct);
    }
    let starts = [
        (cli.timeline.as_os_str() != "-")
            .then(|| std::path::absolute(&cli.timeline).ok())
            .flatten(),
        std::env::current_dir().ok(),
    ];
    starts.into_iter().flatten().find_map(|start| {
        start
            .ancestors()
            .map(|a| a.join("remotion-renderer").join("public"))
            .find(|p| p.is_dir())
    })
}

fn secs(ms: u64) -> String {
    format!("{:.2} s", ms as f64 / 1000.0)
}

/// Why a scene has its length, in a few words.
fn why(s: &ResolvedScene, fps: u32) -> String {
    let mut parts = Vec::new();
    if s.base_ms != s.stored_ms {
        parts.push(format!("template default {}", secs(s.base_ms)));
    }
    match (&s.driver, s.mode) {
        (Some(d), _) => {
            let what = match d.kind {
                DriverKind::Speech => "narration",
                DriverKind::Clip => "clip",
            };
            let how = if d.estimated { "estimated" } else { "measured" };
            let effect = if s.policy_ms > s.base_ms {
                "stretched to fit"
            } else {
                "fits"
            };
            let amount = match d.kind {
                DriverKind::Speech => format!(
                    "{} + {} ms tail",
                    secs(d.ms.saturating_sub(SPEECH_TAIL_MS)),
                    SPEECH_TAIL_MS
                ),
                DriverKind::Clip => secs(d.ms),
            };
            parts.push(format!("{what} {amount} ({how}): {effect}"));
        }
        (None, DurationMode::Fixed) => parts.push("fixed".into()),
        (None, DurationMode::Speech) => parts.push("speech, nothing measured".into()),
        (None, DurationMode::Clip) => parts.push("clip, nothing measured".into()),
    }
    if let Some(snap) = &s.snapped {
        if snap.moved() {
            let shift = (i64::from(snap.to_frame) - i64::from(snap.from_frame)) * 1000
                / i64::from(fps.max(1));
            parts.push(format!("cut into it moved {shift:+} ms onto a beat"));
        } else if let Some(reason) = &snap.reason {
            parts.push(format!("cut stays: {reason}"));
        }
    }
    if let Some(c) = &s.clip {
        if c.hold_frames > 0 {
            parts.push(format!(
                "clip plays {} frames, then {:?} {} frames",
                c.play_frames, c.fit_time, c.hold_frames
            ));
        }
    }
    if s.pages_estimated {
        parts.push("pages estimated".into());
    }
    parts.join("; ")
}

/// The human-readable report.
fn human(r: &Resolution, engine: &str) -> String {
    let tl = &r.resolved;
    let fps = tl.timeline.fps;
    let mut out = String::new();
    let mode = match r.mode {
        MeasureMode::Fast => "fast",
        MeasureMode::Strict => "strict",
    };
    let _ = writeln!(
        out,
        "resolved ({mode}), {} scenes at {fps} fps, narration engine {engine}",
        tl.scenes.len()
    );
    let width = tl
        .scenes
        .iter()
        .map(|s| s.id.chars().count())
        .max()
        .unwrap_or(0);
    for s in &tl.scenes {
        let mark = if s.estimated { "≈" } else { " " };
        let _ = writeln!(
            out,
            "  {:<width$}  {:>8} → {mark}{:>8}  ({} frames from {})  {}",
            s.id,
            secs(s.stored_ms),
            secs(s.ms),
            s.frames,
            s.start_frame,
            why(s, fps),
        );
    }
    let total_ms = u64::from(tl.total_frames) * 1000 / u64::from(fps.max(1));
    let _ = writeln!(
        out,
        "total: {}{} ({} frames){}",
        if tl.estimated { "≈" } else { "" },
        secs(total_ms),
        tl.total_frames,
        if tl.estimated {
            ", rests on estimates"
        } else {
            ""
        },
    );
    let beats = match &r.beats {
        BeatsStatus::Off => None,
        BeatsStatus::Grid => Some("from the music's beat grid".to_string()),
        BeatsStatus::Cached => Some("from the beat cache".to_string()),
        BeatsStatus::Detected => Some("detected now".to_string()),
        BeatsStatus::Pending => {
            Some("not known yet (run --mode strict): cuts not snapped".to_string())
        }
        BeatsStatus::Failed(e) => Some(format!("failed: {e}")),
    };
    if let Some(b) = beats {
        let _ = writeln!(out, "beats: {b}");
    }
    let st = &r.stats;
    let _ = writeln!(
        out,
        "measured: {} narration(s) synthesized, {} estimated, {} from the length index; {} probe(s), {} from media.json",
        st.synthesized, st.estimated, st.index_hits, st.probes, st.manifest_hits
    );
    if st.recognized + st.recognition_hits > 0 || tl.subtitles_pending {
        let _ = writeln!(
            out,
            "speech: {} recognized now, {} from the recognition cache{}",
            st.recognized,
            st.recognition_hits,
            if tl.subtitles_pending {
                "; some subtitles wait for recognition (run --mode strict)"
            } else {
                ""
            }
        );
    }
    let derived: Vec<_> = tl
        .timeline
        .subtitles
        .iter()
        .filter(|c| c.auto.is_some())
        .collect();
    if !derived.is_empty() {
        let _ = writeln!(out, "derived subtitles: {}", derived.len());
        for c in derived {
            let a = c.auto.as_ref().expect("filtered");
            let from = match a.from {
                vimmer_dsl::AutoFrom::Narration => "narration",
                vimmer_dsl::AutoFrom::Voiceover => "voice-over",
                vimmer_dsl::AutoFrom::Clip => "clip",
            };
            let _ = writeln!(
                out,
                "  {}–{}  {}  ({from} of `{}`, key {})",
                secs(c.start_ms),
                secs(c.end_ms),
                c.text,
                a.scene,
                a.key
            );
        }
    }
    if r.problems.is_empty() {
        let _ = writeln!(out, "no problems");
    } else {
        let _ = writeln!(out, "problems:");
        for p in &r.problems {
            let sev = match p.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
                Severity::Info => "info",
            };
            let place = match (&p.scene, &p.layer) {
                (Some(s), Some(l)) => format!(" [{s}/{l}]"),
                (Some(s), None) => format!(" [{s}]"),
                _ => String::new(),
            };
            let est = if p.estimated { " (estimate)" } else { "" };
            let _ = writeln!(out, "  {sev}{place} {}{est}: {}", p.code, p.message);
        }
    }
    out
}
