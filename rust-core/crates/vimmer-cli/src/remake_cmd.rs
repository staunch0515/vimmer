//! `vimmer remake <video | breakdown.json> --out <project>`: a new, editable project with the
//! structure of a finished video (its shots, layouts, text, pacing and narration), made from the
//! scene library (`vimmer_storyboard::remake`). Nothing of the video's pictures or sound is
//! copied. By default nothing leaves this machine; `--model-map` asks Claude to do the mapping,
//! only after showing what would be sent and its cost and getting a yes.

use std::ffi::OsString;
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser;
use serde_json::json;
use vimmer_media::breakdown::Breakdown;
use vimmer_media::Limits;
use vimmer_storyboard::generate::{api_key_present, LlmHelper};
use vimmer_storyboard::remake::{self, build, map, Report};
use vimmer_storyboard::remake_ai::{self, MapOptions};
use vimmer_storyboard::scene_template::{self, Format};

/// Remake a finished video as a new Vimmer project: the same shots, layout, text, pacing and
/// narration, made from the scene library. The video's own pictures and sound are not used.
#[derive(Debug, Parser)]
#[command(name = "vimmer remake", version)]
struct RemakeCli {
    /// The video, or its breakdown (`vimmer breakdown --json`, schema vimmer-breakdown/1).
    input: PathBuf,
    /// The project folder to write (must not exist or be empty).
    #[arg(long, short)]
    out: PathBuf,
    /// The project's name (default: the video's file name).
    #[arg(long)]
    name: Option<String>,
    /// A reference longer than a Vimmer video is built in parts; which one to build (1-based).
    #[arg(long, default_value_t = 1)]
    part: usize,
    /// The longest part, in minutes (at most 10; default 9.5, room for longer narration).
    #[arg(long)]
    max_minutes: Option<f64>,
    /// Write over a remake already in --out.
    #[arg(long)]
    replace: bool,
    /// Let Claude map the scenes to the library. Shows what would be sent (text only) and an
    /// estimate, then asks; nothing is sent without a yes.
    #[arg(long)]
    model_map: bool,
    /// With --model-map: the yes, given beforehand (for a run with no one to ask).
    #[arg(long, requires = "model_map")]
    yes: bool,
    #[arg(long, default_value = remake_ai::DEFAULT_MODEL)]
    model: String,
    /// Python with the anthropic SDK (default: $VIMMER_LLM_PYTHON, else the usual venv).
    #[arg(long)]
    llm_python: Option<PathBuf>,
    /// The scene library (default: $VIMMER_SCENE_TEMPLATES, else scene-templates/ here).
    #[arg(long)]
    library: Option<PathBuf>,
    /// For a video: the speech's language (whisper code), else detected.
    #[arg(long)]
    language: Option<String>,
    /// For a video: analyse again even when a cached breakdown exists.
    #[arg(long)]
    force: bool,
    /// For a video: the renderer's public folder holding the breakdown cache.
    #[arg(long)]
    public_dir: Option<PathBuf>,
    /// Print the outline (JSON) and stop: nothing is written.
    #[arg(long)]
    outline: bool,
}

pub fn main(mut args: Vec<OsString>) -> ExitCode {
    args.remove(1);
    args[0] = "vimmer remake".into();
    let cli = RemakeCli::parse_from(args);
    match run(&cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn read_breakdown(cli: &RemakeCli) -> Result<Breakdown, String> {
    let is_json = cli.input.extension().is_some_and(|e| e.eq_ignore_ascii_case("json"));
    if is_json {
        let raw = std::fs::read_to_string(&cli.input).map_err(|e| format!("cannot read {}: {e}", cli.input.display()))?;
        let doc: Breakdown = serde_json::from_str(&raw).map_err(|e| format!("{} is not a breakdown: {e}", cli.input.display()))?;
        if doc.schema != vimmer_media::breakdown::SCHEMA {
            return Err(format!("{} has schema `{}`, not {}", cli.input.display(), doc.schema, vimmer_media::breakdown::SCHEMA));
        }
        return Ok(doc);
    }
    eprintln!("Analysing {} (local; cached after the first time)", cli.input.display());
    crate::breakdown_cmd::analyse(&cli.input, cli.public_dir.as_deref(), cli.language.clone(), cli.force)
}

/// Asks on the terminal; anything but y / yes is no. No terminal: no.
fn confirm(question: &str) -> bool {
    if !std::io::stdin().is_terminal() {
        eprintln!("{question} [y/N] (no terminal to answer on: taken as no; --yes answers beforehand)");
        return false;
    }
    eprint!("{question} [y/N] ");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    if std::io::stdin().lock().read_line(&mut line).is_err() {
        return false;
    }
    matches!(line.trim().to_lowercase().as_str(), "y" | "yes")
}

fn run(cli: &RemakeCli) -> Result<(), String> {
    let library_dir = crate::scene_template_cmd::library_dir(cli.library.as_deref());
    let (library, skipped) = scene_template::list(&library_dir);
    for s in skipped {
        eprintln!("warning: {s}");
    }
    if library.is_empty() {
        return Err(format!("no scene library in {} (--library DIR)", library_dir.display()));
    }
    let doc = read_breakdown(cli)?;
    let o = remake::outline(&doc);
    if cli.outline {
        println!("{}", serde_json::to_string_pretty(&o).map_err(|e| e.to_string())?);
        return Ok(());
    }
    if o.scenes.is_empty() {
        return Err("the breakdown has no shots".into());
    }
    let format = if o.orientation == "portrait" { Format::Portrait } else { Format::Landscape };
    let rules = map::map_by_rules(&o, &library, format);
    let mut maps = rules.clone();
    let mut mapped_by = "rules".to_string();
    let mut extra: Vec<(String, String)> = Vec::new();
    if cli.model_map {
        let units = remake_ai::units(&o);
        let message = remake_ai::message(&o, &rules, &library, &units);
        let opts = MapOptions { model: cli.model.clone(), ..MapOptions::default() };
        let est = remake_ai::estimate(&message, units.len(), &opts)?;
        eprintln!("----- what would be sent to {} (text only, no pictures; plus a fixed instruction text) -----", opts.model);
        eprintln!("{message}");
        eprintln!("----- end -----");
        eprintln!(
            "{} unit(s) ({} scene(s)); about {} input + {} output tokens, about ${:.4} for one call (a retry, if needed, about as much again).",
            units.len(),
            o.scenes.len(),
            est.input_tokens,
            est.output_tokens,
            est.usd
        );
        let yes = cli.yes || confirm(&format!("Send this to {}?", opts.model));
        extra.push(("model-request.txt".into(), message.clone()));
        if !yes {
            eprintln!("Not sent. The rules map the scenes.");
            mapped_by = "rules (the model was not asked: no yes)".into();
        } else {
            let helper = LlmHelper::locate(cli.llm_python.as_deref())?;
            let work = std::env::temp_dir().join(format!("vimmer-remake-{}", std::process::id()));
            let result = remake_ai::map_with_model(&helper, &o, &rules, &library, &opts, &work, &Limits::none(), api_key_present());
            let _ = std::fs::remove_dir_all(&work);
            match result {
                Ok(m) => {
                    eprintln!(
                        "{} mapped {} unit(s) in {:.1} s · {} input + {} output tokens (cache read {}) · ${:.4}",
                        m.model,
                        m.accepted.taken,
                        m.seconds,
                        m.usage.input_tokens,
                        m.usage.output_tokens,
                        m.usage.cache_read_input_tokens,
                        m.usage.cost_usd
                    );
                    for r in &m.accepted.rejected {
                        eprintln!("  not taken: {r}");
                    }
                    for u in &m.accepted.missing {
                        eprintln!("  {u}: kept the rules' mapping");
                    }
                    mapped_by = format!(
                        "{} ({} of {} units; {} attempt(s); {} in + {} out tokens; ${:.4}; {:.1} s)",
                        m.model,
                        m.accepted.taken,
                        units.len(),
                        m.attempts.len(),
                        m.usage.input_tokens,
                        m.usage.output_tokens,
                        m.usage.cost_usd,
                        m.seconds
                    );
                    maps = m.accepted.maps;
                }
                Err(e) => {
                    eprintln!("The model mapping failed ({e}); the rules map the scenes.");
                    mapped_by = format!("rules (the model failed: {e})");
                }
            }
        }
    }
    let minutes = cli.max_minutes.unwrap_or(build::DEFAULT_PART_MS as f64 / 60_000.0);
    if !(0.5..=10.0).contains(&minutes) {
        return Err("--max-minutes is from 0.5 to 10".into());
    }
    let all = build::parts(&o, (minutes * 60_000.0) as u64);
    if cli.part == 0 || cli.part > all.len() {
        return Err(format!("there are {} part(s); --part is from 1 to {}", all.len(), all.len()));
    }
    let range = all[cli.part - 1].clone();
    let made = build::timeline(&o, &maps, &library, range.clone());
    if let Err(problems) = build::check(&made.timeline) {
        return Err(format!("the remade timeline is not valid (a bug): {}", problems.join("; ")));
    }
    let stem = Path::new(&o.source).file_stem().and_then(|s| s.to_str()).unwrap_or("Remake").to_string();
    let mut name = cli.name.clone().unwrap_or_else(|| format!("{stem} remake"));
    if all.len() > 1 {
        name = format!("{name} (part {} of {})", cli.part, all.len());
    }
    let report = Report {
        source: o.source.clone(),
        part: cli.part,
        parts: all.len(),
        scenes: o.scenes[range.clone()].iter().map(|s| s.n).collect(),
        built: made.built.clone(),
        mappings: maps[range.clone()].to_vec(),
        failed: made.failed.clone(),
        mapped_by: mapped_by.clone(),
        cleaning: json!(o.cleaning),
    };
    let csv = build::rows_csv(&o, &maps, &all);
    let dir = remake::write_project(&cli.out, &name, &made, &library, &o, &report, &csv, &extra, cli.replace)?;
    print!("{}", remake::summary(&o, &maps, &made, &library, cli.part, &all));
    println!("mapped by: {mapped_by}");
    println!("wrote {} (timeline.json, project.json; source/: outline.json, remake.json, rows.csv)", dir.display());
    if all.len() > 1 && cli.part < all.len() {
        println!("next: vimmer remake {} --out <folder> --part {}", cli.input.display(), cli.part + 1);
    }
    if !made.failed.is_empty() {
        return Err(format!("{} scene(s) could not be made (listed above)", made.failed.len()));
    }
    Ok(())
}
