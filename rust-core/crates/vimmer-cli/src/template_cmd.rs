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
//!
//! The templates folder is `--templates DIR`, else `$VIMMER_TEMPLATES`, else `templates/` here
//! or one folder up (the repository's).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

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
    }
}
