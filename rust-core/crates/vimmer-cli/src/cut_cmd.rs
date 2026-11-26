//! `vimmer generate-from-media`: "按素材出片" (P3-3) from the command line. Claude picks pieces
//! of the project's own files for one sentence of intent; `vimmer_storyboard::cut` checks the
//! reply and turns it into a timeline. Only the stored text (descriptions, transcripts) is sent.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use clap::{Parser, ValueEnum};
use serde_json::Value;
use vimmer_media::{Limits, ManifestRead, TtsEngine};
use vimmer_storyboard::cut::{
    estimate, generate_from_media, pick, project_language, proposal_json, CutOptions, DEFAULT_EFFORT,
    DEFAULT_MAX_RETRIES, DEFAULT_MODEL,
};
use vimmer_storyboard::edit_claude::{failure_json, helper_missing_json};
use vimmer_storyboard::generate::{api_key_present, LlmHelper, EFFORTS};
use vimmer_storyboard::Orientation;

/// Cut a video from a project's own files with one sentence of intent, e.g.
/// `vimmer generate-from-media ~/Movies/Vimmer/旅行 --intent "30 秒的旅行回顾，节奏快一点，配上旁白" --seconds 30`.
///
/// Uses the files' stored descriptions and transcripts (`media.json`; analyse files first with
/// `vimmer assets understand`). Sends only that text — no picture, no path, no project name —
/// to Claude, checks the answer, and prints the proposed timeline (`--out` writes it). Needs
/// ANTHROPIC_API_KEY and the helper venv; `--estimate` prints the expected cost and sends
/// nothing.
#[derive(Debug, Parser)]
#[command(name = "vimmer generate-from-media", version)]
pub struct CutCli {
    /// The project folder (with its `media.json`).
    project: PathBuf,
    /// What the video should be, in one sentence.
    #[arg(long)]
    intent: String,
    /// The files to use, by id (comma-separated). Default: every analyzed video and picture.
    #[arg(long, value_delimiter = ',')]
    ids: Option<Vec<String>>,
    /// Target length in seconds (checked with a tolerance of 15 %, at least 3 s).
    #[arg(long)]
    seconds: Option<u32>,
    /// Frame; default: portrait when most files are, else landscape.
    #[arg(long, value_enum)]
    orientation: Option<Orient>,
    /// Claude model ID.
    #[arg(long, default_value = DEFAULT_MODEL)]
    model: String,
    #[arg(long, default_value = DEFAULT_EFFORT, value_parser = clap::builder::PossibleValuesParser::new(EFFORTS))]
    effort: String,
    /// Print what would be sent and its cost; send nothing.
    #[arg(long)]
    estimate: bool,
    /// Print the result as one JSON object (failures too, with a non-zero exit).
    #[arg(long)]
    json: bool,
    /// Write the proposed timeline here (e.g. `<project>/timeline.json`).
    #[arg(short, long)]
    out: Option<PathBuf>,
    /// The voice engine narration will use (sizes narrated pieces).
    #[arg(long, value_enum, default_value = "kokoro")]
    tts: Tts,
    #[arg(long, default_value_t = DEFAULT_MAX_RETRIES)]
    max_retries: u32,
    /// Seconds one API call may take.
    #[arg(long, default_value_t = 300)]
    llm_timeout: u64,
    /// Python interpreter with the anthropic SDK.
    #[arg(long)]
    llm_python: Option<PathBuf>,
    /// Save the raw API replies here.
    #[arg(long)]
    save_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Orient {
    Landscape,
    Portrait,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Tts {
    Kokoro,
    Say,
}

fn fail(json: bool, value: Value, message: &str) -> ExitCode {
    if json {
        println!("{value}");
    } else {
        eprintln!("error: {message}");
    }
    ExitCode::from(1)
}

pub fn main(mut args: Vec<OsString>) -> ExitCode {
    args.remove(1);
    args[0] = "vimmer generate-from-media".into();
    let cli = CutCli::parse_from(args);
    let input = |m: String| fail(cli.json, serde_json::json!({"ok": false, "error": {"kind": "input", "message": m}}), &m);
    let manifest = match vimmer_media::read_manifest(&cli.project) {
        ManifestRead::Read(m) => m,
        ManifestRead::Absent => {
            return input(format!(
                "{} has no media list (media.json); run `vimmer assets scan {}` first",
                cli.project.display(),
                cli.project.display()
            ))
        }
        ManifestRead::Unreadable(_) => return input(format!("the media list of {} cannot be read", cli.project.display())),
    };
    let mut opts = CutOptions::new(cli.intent.clone(), project_language(&cli.project));
    opts.ids = cli.ids.clone();
    opts.target_seconds = cli.seconds;
    opts.orientation = cli.orientation.map(|o| match o {
        Orient::Landscape => Orientation::Landscape,
        Orient::Portrait => Orientation::Portrait,
    });
    opts.model = cli.model.clone();
    opts.effort = cli.effort.clone();
    opts.max_retries = cli.max_retries;
    opts.timeout = Duration::from_secs(cli.llm_timeout.max(1));
    opts.record_dir = cli.save_dir.clone();
    opts.tts = match cli.tts {
        Tts::Kokoro => TtsEngine::Kokoro,
        Tts::Say => TtsEngine::Say,
    };

    if cli.estimate {
        let picked = pick(&manifest.assets, opts.ids.as_deref());
        return match estimate(&picked, &opts) {
            Ok(e) => {
                println!("{}", serde_json::to_string_pretty(&e).expect("serializes"));
                ExitCode::SUCCESS
            }
            Err(m) => input(m),
        };
    }

    let helper = match LlmHelper::locate(cli.llm_python.as_deref()) {
        Ok(h) => h,
        Err(m) => return fail(cli.json, helper_missing_json(&m), &m),
    };
    let work_dir = std::env::temp_dir().join(format!("vimmer-cut-{}", std::process::id()));
    let quiet = cli.json;
    let result = generate_from_media(&helper, &manifest.assets, &opts, &work_dir, &Limits::none(), api_key_present(), &|p| {
        if !quiet {
            eprintln!("{}", p.message);
        }
    });
    let _ = std::fs::remove_dir_all(&work_dir);
    match result {
        Ok(p) => {
            let mut v = proposal_json(&p);
            if let (Some(out), Some(t)) = (&cli.out, &p.timeline) {
                let text = serde_json::to_string_pretty(t).expect("serializes") + "\n";
                if let Err(e) = std::fs::write(out, text) {
                    return input(format!("cannot write {}: {e}", out.display()));
                }
                v["written"] = out.display().to_string().into();
            }
            if cli.json {
                println!("{v}");
            } else {
                println!("{}\n{}", p.title, p.explanation);
                for s in &p.scenes {
                    println!(
                        "  {}  {}  {:.1}–{:.1} s  → {:.1} s  {}",
                        s.scene_id,
                        s.name,
                        s.start_ms as f64 / 1000.0,
                        s.end_ms as f64 / 1000.0,
                        s.length_ms as f64 / 1000.0,
                        s.reason
                    );
                }
                println!("total {:.1} s · {}", p.total_ms as f64 / 1000.0, p.usage);
                for w in &p.warnings {
                    println!("warning: {w}");
                }
                if let Some(out) = &cli.out {
                    println!("wrote {}", out.display());
                }
            }
            ExitCode::SUCCESS
        }
        Err(f) => fail(cli.json, failure_json(&f), &f.message),
    }
}
