//! `vimmer assets`: a project's media list and how a timeline names its files.
//!
//! - `scan [DIR]`: brings `<DIR>/media.json` in line with the folder (registers new files with
//!   fresh ids, follows renames, marks missing files) and prints the list — the same code the
//!   desktop app runs when it reads a project's files.
//! - `to-ids <timeline>`: paths that name a file of the project's media list become
//!   `asset:<id>` (what saving a project does).
//! - `to-paths <timeline>`: `asset:<id>` references become the files' current paths (what
//!   `Save as` and an export do).
//! - `transcribe <project>` / `understand <project>`: local transcripts and model descriptions
//!   of the project's media (P3, see `assets_ai.rs`).
//!
//! The project is `--project DIR`, else the timeline's folder. The converted timeline is printed
//! (or written over the file with `--write`); nothing else in the document changes.

use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use serde_json::{json, Value};
use vimmer_dsl::media_ref::{json_ids_to_paths, json_paths_to_ids, rewrite_json_text};
use vimmer_media::{read_manifest, Manifest, ManifestRead, MANIFEST_FILE};

/// A project's media list, and timelines that name its files by id or by path.
#[derive(Debug, Parser)]
#[command(name = "vimmer assets", version)]
struct AssetsCli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Bring the project's media list (media.json) in line with its files and print it.
    Scan {
        /// The project folder (default: the current directory).
        dir: Option<PathBuf>,
        /// ffmpeg binary, for the lengths and sizes of new files.
        #[arg(long, default_value = "ffmpeg")]
        ffmpeg: PathBuf,
    },
    /// Name the project's files by id (`asset:<id>`).
    ToIds(Convert),
    /// Name files by their current paths.
    ToPaths(Convert),
    /// Transcribe the speech of the project's files locally (whisper; nothing is sent) into media.json.
    Transcribe(crate::assets_ai::TranscribeArgs),
    /// Describe the project's files with Claude (frames + transcript are SENT to the Anthropic API)
    /// into media.json; `--estimate` only prints what would be sent and the cost.
    Understand(crate::assets_ai::UnderstandArgs),
}

#[derive(Debug, clap::Args)]
struct Convert {
    /// Timeline JSON (`-` for stdin).
    timeline: PathBuf,
    /// The project folder whose media list to use (default: the timeline's folder).
    #[arg(long)]
    project: Option<PathBuf>,
    /// Write the result over the timeline file instead of printing it.
    #[arg(long)]
    write: bool,
}

pub async fn main(mut args: Vec<OsString>) -> ExitCode {
    args.remove(1);
    args[0] = "vimmer assets".into();
    let cli = AssetsCli::parse_from(args);
    let result = match cli.command {
        Command::Scan { dir, ffmpeg } => scan(&dir.unwrap_or_else(|| PathBuf::from(".")), &ffmpeg),
        Command::ToIds(c) => convert(&c, true),
        Command::ToPaths(c) => convert(&c, false),
        Command::Transcribe(a) => crate::assets_ai::transcribe(&a).await,
        Command::Understand(a) => crate::assets_ai::understand(&a).await,
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn scan(dir: &Path, ffmpeg: &Path) -> Result<(), String> {
    if !dir.is_dir() {
        return Err(format!("{} is not a folder", dir.display()));
    }
    let (manifest, changed) = vimmer_media::refresh_manifest(
        dir,
        &mut |p| vimmer_media::quick_fingerprint(p).ok(),
        &mut |p, kind| vimmer_media::probe_facts(ffmpeg, p, kind),
        now_ms(),
        true,
    )?;
    let out = json!({
        "ok": true,
        "manifest": dir.join(MANIFEST_FILE).display().to_string(),
        "changed": changed,
        "assets": manifest.assets.iter().map(|e| json!({
            "id": e.id, "path": e.path, "kind": e.kind, "bytes": e.bytes,
            "durationMs": e.duration_ms, "missing": e.missing,
        })).collect::<Vec<_>>(),
    });
    println!("{}", serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?);
    Ok(())
}

fn project_of(c: &Convert) -> Result<PathBuf, String> {
    if let Some(dir) = &c.project {
        return Ok(dir.clone());
    }
    if c.timeline.as_os_str() == "-" {
        return Err("give --project DIR for a timeline read from stdin".into());
    }
    let abs = std::path::absolute(&c.timeline).map_err(|e| e.to_string())?;
    Ok(abs.parent().map(Path::to_path_buf).unwrap_or_default())
}

fn manifest_of(dir: &Path) -> Result<Manifest, String> {
    match read_manifest(dir) {
        ManifestRead::Read(m) => Ok(m),
        ManifestRead::Absent => Err(format!(
            "{} has no media list ({MANIFEST_FILE}); run `vimmer assets scan {}` first",
            dir.display(),
            dir.display()
        )),
        ManifestRead::Unreadable(_) => Err(format!("{} cannot be read", dir.join(MANIFEST_FILE).display())),
    }
}

fn convert(c: &Convert, to_ids: bool) -> Result<(), String> {
    if c.write && c.timeline.as_os_str() == "-" {
        return Err("--write needs a timeline file".into());
    }
    let raw = if c.timeline.as_os_str() == "-" {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s).map(|_| s)
    } else {
        std::fs::read_to_string(&c.timeline)
    }
    .map_err(|e| format!("cannot read the timeline: {e}"))?;
    serde_json::from_str::<Value>(&raw).map_err(|e| format!("the timeline is not JSON: {e}"))?;
    let dir = project_of(c)?;
    let manifest = manifest_of(&dir)?;
    let (text, changed) = if to_ids {
        let index = manifest.index(Some(&dir));
        rewrite_json_text(&raw, &|v| json_paths_to_ids(v, &index))
    } else {
        let index = manifest.index(None);
        let mut probe: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        let (_, unknown) = json_ids_to_paths(&mut probe, Some(&index));
        if !unknown.is_empty() {
            let list: Vec<String> = unknown.iter().map(ToString::to_string).collect();
            return Err(list.join("\n"));
        }
        rewrite_json_text(&raw, &|v| json_ids_to_paths(v, Some(&index)).0)
    }
    .map_err(|e| e.to_string())?;
    if c.write {
        std::fs::write(&c.timeline, text).map_err(|e| format!("cannot write the timeline: {e}"))?;
    } else {
        print!("{text}");
    }
    eprintln!("{changed} reference(s) converted");
    Ok(())
}
