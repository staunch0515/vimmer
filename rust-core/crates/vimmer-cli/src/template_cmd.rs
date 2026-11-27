//! `vimmer template`: video templates (`vimmer_storyboard::template`).
//!
//! - `list`: the templates in the templates folder, with their slots.
//! - `fill <id> -o <dir>`: writes `<dir>/timeline.json` with every slot filled (`--values`
//!   file.json holds `{"slot_id": value}`; a slot left out takes its example) and copies the
//!   template's own files to `<dir>`. The result renders with `vimmer <dir>/timeline.json`.
//!   With `--describe "<text>"` Claude writes the text and number slots from that description
//!   (`vimmer_storyboard::template_ai`): only the template's slots and the description are sent,
//!   what does not fit a slot is dropped and listed, and `--values` wins over what the model
//!   wrote. `--estimate` prints what that would cost and sends nothing. Needs ANTHROPIC_API_KEY
//!   and the helper venv.
//! - `previews [<id>...]`: renders each template filled with its examples and writes the
//!   gallery's picture (`thumb.jpg`, the frame at the template's `poster_ms`) and moving preview
//!   (`preview.mp4`: twice as fast, silent, small) into its folder. Arguments after `--` go to
//!   the render (`-- --tts say`); `--from <video>` takes an existing render of one template
//!   instead. Needs ffmpeg and ffprobe.
//!
//! The templates folder is `--templates DIR`, else `$VIMMER_TEMPLATES`, else `templates/` here
//! or one folder up (the repository's).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, ExitCode};

use clap::{Parser, Subcommand, ValueEnum};
use serde_json::{json, Map, Value};
use vimmer_media::Limits;
use vimmer_storyboard::generate::{api_key_present, LlmHelper};
use vimmer_storyboard::template_ai::{self, FillOptions};
use vimmer_storyboard::{template, Language};

/// Video templates: whole timelines with named places to fill.
#[derive(Debug, Parser)]
#[command(name = "vimmer template", version)]
struct TemplateCli {
    /// The folder holding one folder per template.
    #[arg(long, global = true)]
    templates: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// List the templates and their slots.
    List {
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Fill a template and write a timeline (with the template's files) into a folder.
    Fill {
        /// The template's id (its folder name), or a path to its folder.
        template: String,
        /// JSON file of `{"slot_id": value}`; slots left out take their example.
        #[arg(long)]
        values: Option<PathBuf>,
        /// What the video is about: Claude writes the text and number slots from it.
        #[arg(long)]
        describe: Option<String>,
        /// The language Claude writes in.
        #[arg(long, value_enum, default_value = "en", requires = "describe")]
        language: Lang,
        /// Claude model ID.
        #[arg(long, default_value = template_ai::DEFAULT_MODEL, value_parser = clap::builder::PossibleValuesParser::new(template_ai::MODELS), requires = "describe")]
        model: String,
        /// Print what `--describe` would cost; send nothing, write nothing.
        #[arg(long, requires = "describe")]
        estimate: bool,
        /// Python interpreter with the anthropic SDK.
        #[arg(long, requires = "describe")]
        llm_python: Option<PathBuf>,
        /// The folder to write `timeline.json` and the template's files into.
        #[arg(short, long, required_unless_present = "estimate")]
        out: Option<PathBuf>,
    },
    /// Render each template's sample and write its gallery picture and preview into its folder.
    Previews {
        /// Template ids; none: every template.
        ids: Vec<String>,
        /// Use this render of the (single) template instead of rendering it.
        #[arg(long)]
        from: Option<PathBuf>,
        /// Keep the sample render here (`<dir>/<id>.mp4`) instead of a temporary folder.
        #[arg(long)]
        keep: Option<PathBuf>,
        /// Arguments for the render, after `--` (for example `-- --tts say`).
        #[arg(last = true)]
        render_args: Vec<String>,
    },
}

/// The gallery picture's width (landscape) or height (portrait), in px.
pub const THUMB_LONG_SIDE: u32 = 640;
/// The moving preview's long side in px, frame rate, speed-up and longest length.
pub const PREVIEW_LONG_SIDE: u32 = 480;
pub const PREVIEW_FPS: u32 = 15;
pub const PREVIEW_SPEED: f64 = 2.0;
pub const PREVIEW_MAX_S: f64 = 18.0;
/// What the files may weigh: a few tens of KB, and well under 1 MB.
pub const THUMB_MAX_BYTES: u64 = 80_000;
pub const PREVIEW_MAX_BYTES: u64 = 900_000;

/// `-vf` scale for a long side of `long` px, keeping the aspect (even sizes for H.264).
fn scale(portrait: bool, long: u32) -> String {
    if portrait {
        format!("scale=-2:{long}:flags=lanczos")
    } else {
        format!("scale={long}:-2:flags=lanczos")
    }
}

/// ffmpeg arguments that write the poster frame of `video` at `at_ms` to `out` (JPEG).
pub fn thumb_args(video: &Path, at_ms: u64, portrait: bool, out: &Path) -> Vec<String> {
    vec![
        "-y".into(),
        "-v".into(),
        "error".into(),
        "-ss".into(),
        format!("{:.3}", at_ms as f64 / 1000.0),
        "-i".into(),
        video.display().to_string(),
        "-frames:v".into(),
        "1".into(),
        "-vf".into(),
        scale(portrait, THUMB_LONG_SIDE),
        "-q:v".into(),
        "3".into(),
        out.display().to_string(),
    ]
}

/// ffmpeg arguments that write the preview of `video` (`duration_s` long) to `out`: sped up,
/// at most [`PREVIEW_MAX_S`], no sound, H.264 for every webview.
pub fn preview_args(video: &Path, duration_s: f64, portrait: bool, out: &Path) -> Vec<String> {
    let length = (duration_s / PREVIEW_SPEED).min(PREVIEW_MAX_S);
    vec![
        "-y".into(),
        "-v".into(),
        "error".into(),
        "-i".into(),
        video.display().to_string(),
        "-an".into(),
        "-vf".into(),
        format!("setpts=PTS/{PREVIEW_SPEED},fps={PREVIEW_FPS},{}", scale(portrait, PREVIEW_LONG_SIDE)),
        "-t".into(),
        format!("{length:.2}"),
        "-c:v".into(),
        "libx264".into(),
        "-preset".into(),
        "slow".into(),
        "-crf".into(),
        "26".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-movflags".into(),
        "+faststart".into(),
        out.display().to_string(),
    ]
}

pub(crate) fn ffmpeg(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let status = Process::new("ffmpeg").args(args).status().map_err(|e| format!("cannot run ffmpeg: {e}"))?;
    if !status.success() {
        return Err(format!("ffmpeg failed: ffmpeg {}", args.join(" ")).into());
    }
    Ok(())
}

pub(crate) fn video_seconds(video: &Path) -> Result<f64, Box<dyn std::error::Error>> {
    let out = Process::new("ffprobe")
        .args(["-v", "error", "-show_entries", "format=duration", "-of", "default=nw=1:nk=1"])
        .arg(video)
        .output()
        .map_err(|e| format!("cannot run ffprobe: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.trim().parse::<f64>().map_err(|_| format!("ffprobe gave no duration for {}", video.display()).into())
}

/// Renders (or takes) the sample of `t` and writes its thumb and preview.
fn make_previews(t: &template::Template, from: Option<&Path>, keep: Option<&Path>, render_args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let work = std::env::temp_dir().join(format!("vimmer-previews-{}-{}", std::process::id(), t.meta.id));
    let video = match from {
        Some(v) => v.to_path_buf(),
        None => {
            let project = work.join("sample");
            std::fs::create_dir_all(&project)?;
            t.copy_assets(&project)?;
            let timeline = project.join("timeline.json");
            std::fs::write(&timeline, serde_json::to_string_pretty(&t.fill(&Map::new())?)? + "\n")?;
            let out = match keep {
                Some(dir) => {
                    std::fs::create_dir_all(dir)?;
                    dir.join(format!("{}.mp4", t.meta.id))
                }
                None => work.join("sample.mp4"),
            };
            eprintln!("Rendering the sample of `{}`", t.meta.id);
            let status = Process::new(std::env::current_exe()?).arg(&timeline).arg("-o").arg(&out).args(render_args).status()?;
            if !status.success() {
                return Err(format!("the render of `{}` failed", t.meta.id).into());
            }
            out
        }
    };
    let portrait = t.meta.orientation == "portrait";
    let thumb = t.dir.join(template::THUMB_FILE);
    let preview = t.dir.join(template::PREVIEW_FILE);
    ffmpeg(&thumb_args(&video, t.poster_ms(), portrait, &thumb))?;
    ffmpeg(&preview_args(&video, video_seconds(&video)?, portrait, &preview))?;
    let _ = std::fs::remove_dir_all(&work);
    let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    let (tb, pb) = (size(&thumb), size(&preview));
    println!("{}: {} ({} KB), {} ({} KB)", t.meta.id, thumb.display(), tb / 1000, preview.display(), pb / 1000);
    if tb > THUMB_MAX_BYTES || pb > PREVIEW_MAX_BYTES {
        return Err(format!("`{}`: the picture or the preview is larger than {} / {} KB", t.meta.id, THUMB_MAX_BYTES / 1000, PREVIEW_MAX_BYTES / 1000).into());
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Lang {
    Zh,
    En,
    Ja,
}

/// Where the templates are: the flag, the environment, `templates/` here or one folder up.
pub fn templates_dir(flag: Option<&Path>) -> PathBuf {
    if let Some(dir) = flag {
        return dir.to_path_buf();
    }
    if let Some(dir) = std::env::var_os("VIMMER_TEMPLATES").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    ["templates", "../templates"]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.is_dir())
        .unwrap_or_else(|| PathBuf::from("templates"))
}

pub fn main(args: Vec<OsString>) -> ExitCode {
    let mut rest = args;
    rest.remove(1);
    rest[0] = "vimmer template".into();
    match run(TemplateCli::parse_from(rest)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: TemplateCli) -> Result<(), Box<dyn std::error::Error>> {
    let root = templates_dir(cli.templates.as_deref());
    match cli.command {
        Command::List { json: as_json } => {
            let (found, skipped) = template::list(&root);
            if as_json {
                let list: Vec<Value> = found.iter().map(|t| json!({"dir": t.dir, "template": t.meta})).collect();
                println!("{}", serde_json::to_string_pretty(&json!({"templates": list, "skipped": skipped}))?);
            } else {
                for t in &found {
                    println!("{}  {} (about {} s, {})", t.meta.id, t.meta.name, t.meta.duration_s, t.meta.orientation);
                    println!("    {}", t.meta.description);
                    for s in &t.meta.slots {
                        println!("    {:<22} {}", s.id, s.label);
                    }
                }
                if found.is_empty() {
                    println!("no templates in {}", root.display());
                }
            }
            for s in skipped {
                eprintln!("warning: {s}");
            }
            Ok(())
        }
        Command::Fill { template: name, values, describe, language, model, estimate, llm_python, out } => {
            let dir = if Path::new(&name).join("template.json").is_file() { PathBuf::from(&name) } else { root.join(&name) };
            let t = template::load(&dir)?;
            let given: Map<String, Value> = match values {
                Some(path) => serde_json::from_str(&std::fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?)
                    .map_err(|e| format!("{} must be a JSON object of slot values: {e}", path.display()))?,
                None => Map::new(),
            };
            let mut all = Map::new();
            if let Some(description) = describe {
                let mut opts = FillOptions::new(description, match language {
                    Lang::Zh => Language::Zh,
                    Lang::En => Language::En,
                    Lang::Ja => Language::Ja,
                });
                opts.model = model;
                if let Some(why) = template_ai::problem(&t, &opts) {
                    return Err(why.into());
                }
                if estimate {
                    let e = template_ai::estimate(&t, &opts)?;
                    println!(
                        "about ${:.4} with {} (about {} input + {} output tokens); nothing was sent",
                        e.usd, e.model, e.input_tokens, e.output_tokens
                    );
                    return Ok(());
                }
                let helper = LlmHelper::locate(llm_python.as_deref())?;
                let work_dir = std::env::temp_dir().join(format!("vimmer-fill-{}", std::process::id()));
                eprintln!("Asking {} to fill `{}`", opts.model, t.meta.id);
                let result = template_ai::fill_with_model(&helper, &t, &opts, &work_dir, &Limits::none(), api_key_present());
                let _ = std::fs::remove_dir_all(&work_dir);
                let got = result?;
                println!("{} wrote {} slot(s) · {}", got.model, got.values.len(), got.usage);
                for line in &got.rejected {
                    println!("not taken: {line}");
                }
                if let Some(note) = &got.note {
                    println!("note: {note}");
                }
                all = got.values;
            }
            // The user's own values win over the model's.
            all.extend(given.clone());
            let out = out.ok_or("give the folder to write into with -o <dir>")?;
            let filled = t.fill(&all)?;
            std::fs::create_dir_all(&out)?;
            let copied = t.copy_assets(&out)?;
            let target = out.join("timeline.json");
            std::fs::write(&target, serde_json::to_string_pretty(&filled)? + "\n")?;
            println!("wrote {} ({} of {} slots given, {} file(s) copied)", target.display(), all.len(), t.meta.slots.len(), copied.len());
            Ok(())
        }
        Command::Previews { ids, from, keep, render_args } => {
            let (found, skipped) = template::list(&root);
            for s in &skipped {
                eprintln!("warning: {s}");
            }
            let chosen: Vec<&template::Template> = if ids.is_empty() {
                found.iter().collect()
            } else {
                ids.iter()
                    .map(|id| found.iter().find(|t| &t.meta.id == id).ok_or_else(|| format!("no template `{id}` in {}", root.display())))
                    .collect::<Result<_, _>>()?
            };
            if from.is_some() && chosen.len() != 1 {
                return Err("--from takes the render of one template: name it".into());
            }
            for t in chosen {
                make_previews(t, from.as_deref(), keep.as_deref(), &render_args)?;
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_is_a_middle_frame_and_the_preview_is_small_and_silent() {
        let thumb = thumb_args(Path::new("in.mp4"), 2500, false, Path::new("t/thumb.jpg"));
        let at = thumb.iter().position(|a| a == "-ss").unwrap();
        assert_eq!(thumb[at + 1], "2.500", "not frame 0");
        assert!(thumb.contains(&"scale=640:-2:flags=lanczos".to_string()));
        assert_eq!(thumb.last().unwrap(), "t/thumb.jpg");
        let tall = thumb_args(Path::new("in.mp4"), 0, true, Path::new("x.jpg"));
        assert!(tall.contains(&"scale=-2:640:flags=lanczos".to_string()), "portrait: 640 high");

        let p = preview_args(Path::new("in.mp4"), 40.0, false, Path::new("p.mp4"));
        assert!(p.contains(&"-an".to_string()), "no sound");
        let t = p.iter().position(|a| a == "-t").unwrap();
        assert_eq!(p[t + 1], "18.00", "40 s at twice the speed is capped");
        assert_eq!(preview_args(Path::new("in.mp4"), 20.0, true, Path::new("p.mp4"))[t + 1], "10.00");
        assert!(p.iter().any(|a| a == "setpts=PTS/2,fps=15,scale=480:-2:flags=lanczos"));
    }
}
