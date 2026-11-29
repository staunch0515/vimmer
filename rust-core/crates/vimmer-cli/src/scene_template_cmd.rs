//! `vimmer scene-template`: the scene library (`vimmer_storyboard::scene_template`).
//!
//! - `list [--format landscape|portrait] [--json]`: the scene templates, by category.
//! - `fill <id> --into <timeline.json> [--after N] [--values file.json] -o <out.json>`: the scene
//!   filled (slots left out take their example, the accent and colors follow the video), inserted
//!   after scene N (default: the last) with a free id, written to `out.json`; the template's own
//!   files are copied next to it, never over a file that is there.
//! - `sample --format F [--look dark|light] -o <dir>`: one timeline with every scene template of
//!   that format, filled with its examples, one after the other without transitions, and their
//!   files: for `vimmer check` and for looking at every scene in one render. Without `--look`
//!   each scene has its own look; with it, every scene is fitted to that background.
//! - `previews [<id>...]`: renders that sample once per format and cuts out each scene's picture
//!   (`thumb-<format>.jpg`, at its poster moment) and moving preview (`preview-<format>.mp4`:
//!   real speed, silent, small) into its folder. Arguments after `--` go to the render
//!   (`-- --tts say`); `--keep DIR` keeps the sample renders. Needs ffmpeg.
//!
//! - `save <project-or-timeline> --scene <id> --out <folder>`: saves that scene of a project into
//!   a scene library of one's own (`folder`, e.g. `<projects>/My scenes`), as the editor's "Save to
//!   my library…" does (`vimmer_storyboard::scene_save`). `--propose` prints Vimmer's proposal
//!   (fields, colour roles, whether the colours follow the video) as JSON and saves nothing;
//!   `--choices file.json` applies corrections (`{"name", "colors": {"#hex": "keep"}, "adapt"}`);
//!   `--verify` checks the saved scene: inserted back into its video it is the same scene, and in a
//!   video of the opposite look its texts read, its old background is gone and the colours it
//!   keeps are kept. `--adapted FILE` writes that opposite-look video, for a look at it.
//!
//! The library is `--library DIR`, else `$VIMMER_SCENE_TEMPLATES`, else `scene-templates/` here or
//! one folder up (the repository's).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, ExitCode};

use clap::{Parser, Subcommand, ValueEnum};
use serde_json::{json, Map, Value};
use vimmer_storyboard::scene_template::{self, Fit, Format, SceneTemplate};

use crate::template_cmd::{ffmpeg, video_seconds};

#[derive(Debug, Parser)]
#[command(name = "vimmer scene-template", version)]
struct SceneCli {
    /// The folder holding one folder per scene template.
    #[arg(long, global = true)]
    library: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum FormatArg {
    Landscape,
    Portrait,
}

impl From<FormatArg> for Format {
    fn from(f: FormatArg) -> Format {
        match f {
            FormatArg::Landscape => Format::Landscape,
            FormatArg::Portrait => Format::Portrait,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum LookArg {
    Dark,
    Light,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// List the scene templates (by category).
    List {
        /// Only those with a version for this format.
        #[arg(long, value_enum)]
        format: Option<FormatArg>,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Fill a scene template and insert it into a timeline.
    Fill {
        /// The scene template's id (its folder name).
        template: String,
        /// The timeline it joins.
        #[arg(long)]
        into: PathBuf,
        /// Insert after this scene (0-based); default: at the end.
        #[arg(long)]
        after: Option<usize>,
        /// JSON file of `{"slot_id": value}`; slots left out take their example.
        #[arg(long)]
        values: Option<PathBuf>,
        /// Where to write the timeline with the new scene (its folder gets the template's files).
        #[arg(short, long)]
        out: PathBuf,
    },
    /// Write one timeline holding every scene template of a format (for checking them).
    Sample {
        #[arg(long, value_enum)]
        format: FormatArg,
        /// Fit every scene to this look's background instead of its own.
        #[arg(long, value_enum)]
        look: Option<LookArg>,
        /// Only these ids.
        #[arg(long = "id")]
        ids: Vec<String>,
        /// The folder to write `timeline.json` and the files into.
        #[arg(short, long)]
        out: PathBuf,
    },
    /// Save one scene of a project into a scene library of your own.
    Save {
        /// The project folder (or its timeline.json).
        project: PathBuf,
        /// The scene's id.
        #[arg(long)]
        scene: String,
        /// The library folder to save into (a new folder in it).
        #[arg(long)]
        out: Option<PathBuf>,
        /// Print the proposal as JSON and save nothing.
        #[arg(long)]
        propose: bool,
        /// A JSON file of corrections (`SceneChoices`).
        #[arg(long)]
        choices: Option<PathBuf>,
        /// Check the saved scene (round trip and the opposite look).
        #[arg(long)]
        verify: bool,
        /// With --verify: write a timeline of the opposite-look video with the scene here.
        #[arg(long)]
        adapted: Option<PathBuf>,
    },
    /// Render the samples and write each scene template's pictures and previews into its folder.
    Previews {
        /// Scene template ids; none: every one.
        ids: Vec<String>,
        /// Keep the sample renders here (`<dir>/<format>.mp4`).
        #[arg(long)]
        keep: Option<PathBuf>,
        /// Arguments for the render, after `--` (for example `-- --tts say`).
        #[arg(last = true)]
        render_args: Vec<String>,
    },
}

use vimmer_storyboard::template_previews::{SCENE_PREVIEW_MAX_BYTES as PREVIEW_MAX_BYTES, SCENE_THUMB_MAX_BYTES as THUMB_MAX_BYTES};

/// ffmpeg arguments for the picture: the frame of `video` at `at_ms`.
pub fn thumb_args(video: &Path, at_ms: u64, format: Format, out: &Path) -> Vec<String> {
    vimmer_storyboard::template_previews::scene_thumb_args(video, at_ms, format == Format::Portrait, out)
}

/// ffmpeg arguments for the preview: `video` from `start_ms` for `length_ms`, silent, H.264.
pub fn preview_args(video: &Path, start_ms: u64, length_ms: u64, format: Format, out: &Path) -> Vec<String> {
    vimmer_storyboard::template_previews::scene_preview_args(video, start_ms, length_ms, format == Format::Portrait, out)
}

fn save(project: &Path, scene: &str, out: Option<&Path>, propose: bool, choices: Option<&Path>, verify: bool, adapted: Option<&Path>) -> Result<(), Box<dyn std::error::Error>> {
    use vimmer_storyboard::scene_save;
    let (timeline, dir, info) = scene_save::read_project(project)?;
    let choices: scene_save::SceneChoices = match choices {
        Some(p) => serde_json::from_str(&std::fs::read_to_string(p)?).map_err(|e| format!("{} is not a choices file: {e}", p.display()))?,
        None => Default::default(),
    };
    let p = scene_save::apply(scene_save::propose(&timeline, scene, &info)?, &choices);
    if propose {
        println!("{}", serde_json::to_string_pretty(&p)?);
        return Ok(());
    }
    let out = out.ok_or("--out <folder> names the library to save into")?;
    let (t, saved) = scene_save::save(&p, &timeline, &dir, out)?;
    println!(
        "saved “{}” as {} ({} field(s), {} file(s), {})",
        saved.name,
        saved.dir,
        saved.fields,
        saved.files,
        if saved.adapt { "its colours follow the video" } else { "it keeps its own colours" }
    );
    for c in &p.colors {
        println!("  {:<10} {:<20} {}{}", c.color, c.role.label(), c.why, if c.sure { "" } else { " (not sure)" });
    }
    for r in &p.reasons {
        println!("  kept because: {r}");
    }
    for n in &p.notes {
        println!("  note: {n}");
    }
    if verify {
        let work = std::env::temp_dir().join(format!("vimmer-scene-verify-{}", std::process::id()));
        let v = scene_save::verify(&timeline, &dir, scene, &t, &work)?;
        let _ = std::fs::remove_dir_all(&work);
        if let Some(path) = adapted {
            let mut host = scene_save::contrast_video(p.format, &scene_save::contrast_look(t.meta.look, t.slot(scene_template::ACCENT_SLOT).and_then(|s| s.example.as_str())));
            scene_template::insert(&mut host, Some(0), v.adapted.clone());
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent)?;
            }
            t.copy_assets(path.parent().unwrap_or(Path::new(".")))?;
            std::fs::write(path, serde_json::to_string_pretty(&host)? + "\n")?;
            println!("wrote the opposite-look video to {}", path.display());
        }
        if v.round_trip.is_empty() {
            println!("round trip: inserted back into its video, it is the same scene");
        } else {
            println!("round trip: it differs:");
            for d in &v.round_trip {
                println!("  {d}");
            }
        }
        if v.adaptation.is_empty() {
            println!("opposite look: every text reads, the old background is gone, kept colours are kept");
        } else {
            println!("opposite look: problems:");
            for d in &v.adaptation {
                println!("  {d}");
            }
        }
        if !v.round_trip.is_empty() || !v.adaptation.is_empty() {
            return Err("the saved scene did not pass the check".into());
        }
    }
    Ok(())
}

/// A scene of a sample: its template id, where it starts and how long it lasts (ms).
type Span = (String, u64, u64);

/// Where the library is: the flag, the environment, `scene-templates/` here or one folder up.
pub fn library_dir(flag: Option<&Path>) -> PathBuf {
    if let Some(dir) = flag {
        return dir.to_path_buf();
    }
    if let Some(dir) = std::env::var_os("VIMMER_SCENE_TEMPLATES").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    ["scene-templates", "../scene-templates"]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.is_dir())
        .unwrap_or_else(|| PathBuf::from("scene-templates"))
}

/// Every chosen template of `format` filled with its examples, back to back, no transitions; and
/// where each one starts. `look`: the background every scene is fitted to (else its own look).
pub fn sample(
    chosen: &[&SceneTemplate],
    format: Format,
    look: Option<&str>,
) -> Result<(Value, Vec<Span>), Box<dyn std::error::Error>> {
    let mut scenes = Vec::new();
    let mut spans = Vec::new();
    let mut at = 0;
    let fit = Fit {
        bg: look.map(str::to_string),
        ..Fit::none()
    };
    for t in chosen.iter().filter(|t| t.supports(format)) {
        let mut s = t.fill(format, &Map::new(), &fit)?.scene;
        s.as_object_mut().expect("a scene").remove("transition_in");
        let ms = s["duration_ms"].as_u64().unwrap_or(0);
        spans.push((t.meta.id.clone(), at, ms));
        at += ms;
        scenes.push(s);
    }
    let (w, h) = format.resolution();
    Ok((
        json!({"fps": 30, "resolution": {"width": w, "height": h}, "subtitles": [], "scenes": scenes}),
        spans,
    ))
}

fn write_sample(
    chosen: &[&SceneTemplate],
    format: Format,
    look: Option<&str>,
    out: &Path,
) -> Result<(PathBuf, Vec<Span>), Box<dyn std::error::Error>> {
    let (timeline, spans) = sample(chosen, format, look)?;
    if spans.is_empty() {
        return Err(format!("no scene template has a {} version", format.name()).into());
    }
    std::fs::create_dir_all(out)?;
    for t in chosen {
        t.copy_assets(out)?;
    }
    let path = out.join("timeline.json");
    std::fs::write(&path, serde_json::to_string_pretty(&timeline)? + "\n")?;
    Ok((path, spans))
}

pub fn main(args: Vec<OsString>) -> ExitCode {
    let mut rest = args;
    rest.remove(1);
    rest[0] = "vimmer scene-template".into();
    match run(SceneCli::parse_from(rest)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn pick<'a>(
    found: &'a [SceneTemplate],
    ids: &[String],
    root: &Path,
) -> Result<Vec<&'a SceneTemplate>, Box<dyn std::error::Error>> {
    if ids.is_empty() {
        return Ok(found.iter().collect());
    }
    Ok(ids
        .iter()
        .map(|id| {
            found
                .iter()
                .find(|t| &t.meta.id == id)
                .ok_or_else(|| format!("no scene template `{id}` in {}", root.display()))
        })
        .collect::<Result<_, _>>()?)
}

fn run(cli: SceneCli) -> Result<(), Box<dyn std::error::Error>> {
    let root = library_dir(cli.library.as_deref());
    let (found, skipped) = scene_template::list(&root);
    for s in &skipped {
        eprintln!("warning: {s}");
    }
    match cli.command {
        Command::List {
            format,
            json: as_json,
        } => {
            let shown: Vec<&SceneTemplate> = found
                .iter()
                .filter(|t| format.is_none_or(|f| t.supports(f.into())))
                .collect();
            if as_json {
                let list: Vec<Value> = shown
                    .iter()
                    .map(|t| json!({"dir": t.dir, "template": t.meta}))
                    .collect();
                println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &json!({"scene_templates": list, "skipped": skipped})
                    )?
                );
                return Ok(());
            }
            let mut category = "";
            for t in &shown {
                if t.meta.category != category {
                    category = &t.meta.category;
                    println!("{category}");
                }
                let formats: Vec<&str> = t.meta.formats.iter().map(|f| f.name()).collect();
                println!(
                    "  {:<16} {} ({}; {})",
                    t.meta.id,
                    t.meta.name,
                    formats.join(", "),
                    t.meta.summary
                );
            }
            if shown.is_empty() {
                println!("no scene templates in {}", root.display());
            }
            Ok(())
        }
        Command::Fill {
            template,
            into,
            after,
            values,
            out,
        } => {
            let t = found
                .iter()
                .find(|t| t.meta.id == template)
                .ok_or_else(|| format!("no scene template `{template}` in {}", root.display()))?;
            let mut timeline: Value = serde_json::from_str(
                &std::fs::read_to_string(&into)
                    .map_err(|e| format!("cannot read {}: {e}", into.display()))?,
            )?;
            let given: Map<String, Value> = match values {
                Some(p) => serde_json::from_str(&std::fs::read_to_string(&p)?).map_err(|e| {
                    format!("{} must be a JSON object of slot values: {e}", p.display())
                })?,
                None => Map::new(),
            };
            let filled = t.fill_into(&timeline, after, &given)?;
            let id = filled.scene["id"].as_str().unwrap_or("").to_string();
            let at = scene_template::insert(&mut timeline, after, filled.scene);
            let dir = out
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            std::fs::create_dir_all(dir)?;
            let copied = t.copy_assets(dir)?;
            std::fs::write(&out, serde_json::to_string_pretty(&timeline)? + "\n")?;
            println!(
                "inserted `{id}` as scene {} ({} look, accent {}); wrote {} ({} file(s) copied)",
                at + 1,
                serde_json::to_value(filled.look)?.as_str().unwrap_or(""),
                filled.accent.as_deref().unwrap_or("none"),
                out.display(),
                copied.len()
            );
            Ok(())
        }
        Command::Sample {
            format,
            look,
            ids,
            out,
        } => {
            let chosen = pick(&found, &ids, &root)?;
            let bg = look.map(|l| match l {
                LookArg::Dark => "#0b0b12",
                LookArg::Light => "#f4efe6",
            });
            let (path, spans) = write_sample(&chosen, format.into(), bg, &out)?;
            println!("wrote {} ({} scenes)", path.display(), spans.len());
            for (id, start, ms) in spans {
                println!("  {:>6} ms  {:<16} {} ms", start, id, ms);
            }
            Ok(())
        }
        Command::Save { project, scene, out, propose, choices, verify, adapted } => save(&project, &scene, out.as_deref(), propose, choices.as_deref(), verify, adapted.as_deref()),
        Command::Previews {
            ids,
            keep,
            render_args,
        } => {
            let chosen = pick(&found, &ids, &root)?;
            let work =
                std::env::temp_dir().join(format!("vimmer-scene-previews-{}", std::process::id()));
            for format in Format::ALL {
                if !chosen.iter().any(|t| t.supports(format)) {
                    continue;
                }
                let project = work.join(format.name());
                let (timeline, spans) = write_sample(&chosen, format, None, &project)?;
                let video = match &keep {
                    Some(dir) => {
                        std::fs::create_dir_all(dir)?;
                        dir.join(format!("{}.mp4", format.name()))
                    }
                    None => work.join(format!("{}.mp4", format.name())),
                };
                eprintln!("Rendering {} {} scene(s)", spans.len(), format.name());
                let status = Process::new(std::env::current_exe()?)
                    .arg(&timeline)
                    .arg("-o")
                    .arg(&video)
                    .args(&render_args)
                    .status()?;
                if !status.success() {
                    return Err(format!("the {} sample render failed", format.name()).into());
                }
                let total: u64 = spans.iter().map(|(_, _, ms)| ms).sum();
                let got = (video_seconds(&video)? * 1000.0).round() as u64;
                if got.abs_diff(total) > 100 {
                    return Err(format!("the {} sample is {got} ms, expected {total} ms: the scenes would be cut in the wrong places", format.name()).into());
                }
                for (id, start, ms) in spans {
                    let t = chosen.iter().find(|t| t.meta.id == id).expect("chosen");
                    let thumb = t.dir.join(format.thumb_file());
                    let preview = t.dir.join(format.preview_file());
                    ffmpeg(&thumb_args(
                        &video,
                        start + t.poster_ms(format),
                        format,
                        &thumb,
                    ))?;
                    // Leave the last frame out: it belongs to the cut.
                    ffmpeg(&preview_args(
                        &video,
                        start,
                        ms.saturating_sub(40),
                        format,
                        &preview,
                    ))?;
                    let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
                    let (tb, pb) = (size(&thumb), size(&preview));
                    println!(
                        "{id} {}: thumb {} KB, preview {} KB",
                        format.name(),
                        tb / 1000,
                        pb / 1000
                    );
                    if tb > THUMB_MAX_BYTES || pb > PREVIEW_MAX_BYTES {
                        return Err(format!(
                            "`{id}`: the picture or the preview is larger than {} / {} KB",
                            THUMB_MAX_BYTES / 1000,
                            PREVIEW_MAX_BYTES / 1000
                        )
                        .into());
                    }
                }
            }
            let _ = std::fs::remove_dir_all(&work);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scene_preview_is_cut_from_the_sample_at_real_speed() {
        let p = preview_args(
            Path::new("s.mp4"),
            12000,
            4960,
            Format::Portrait,
            Path::new("p.mp4"),
        );
        let ss = p.iter().position(|a| a == "-ss").unwrap();
        assert_eq!(
            (p[ss + 1].as_str(), p[ss + 3].as_str()),
            ("12.000", "4.960")
        );
        assert!(
            p.contains(&"-an".to_string())
                && p.contains(&"fps=15,scale=-2:400:flags=lanczos".to_string())
        );
        let t = thumb_args(
            Path::new("s.mp4"),
            3500,
            Format::Landscape,
            Path::new("t.jpg"),
        );
        assert!(
            t.contains(&"3.500".to_string())
                && t.contains(&"scale=480:-2:flags=lanczos".to_string())
        );
    }

    #[test]
    fn the_sample_holds_every_scene_of_a_format_back_to_back_without_transitions() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scene-templates");
        let (found, skipped) = scene_template::list(&root);
        assert!(skipped.is_empty(), "{skipped:?}");
        let all: Vec<&SceneTemplate> = found.iter().collect();
        for format in Format::ALL {
            let (timeline, spans) = sample(&all, format, Some("#f4efe6")).unwrap();
            assert_eq!(
                spans.len(),
                found.iter().filter(|t| t.supports(format)).count()
            );
            let scenes = timeline["scenes"].as_array().unwrap();
            assert!(scenes
                .iter()
                .all(|s| s.get("transition_in").is_none() && s.get("narration").is_none()));
            assert_eq!(
                spans[1].1, spans[0].2,
                "the second starts where the first ends"
            );
            let parsed: vimmer_dsl::VideoTimeline = serde_json::from_value(timeline).unwrap();
            vimmer_dsl::validate(&parsed).unwrap();
        }
    }
}
