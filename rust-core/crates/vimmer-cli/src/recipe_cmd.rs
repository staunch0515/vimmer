//! `vimmer recipe …`: recipes (`vimmer-recipe/1`, docs/recipe-格式说明.md), how one kind of
//! source becomes a video.
//!
//! - `check <dir>…`: the recipe's form, template and rules, and each sample against what it
//!   expects. Reads only the samples; sends nothing.
//! - `try <dir> [--sample N]`: one sample in full: its fields, pictures, who fills each slot,
//!   what Claude would cost.
//! - `run <recipe> <address | file> -o <dir>`: the videos. Reads the source (a list page: every
//!   item), shows Claude's cost and asks, writes `<dir>/rows.json` and renders `<dir>/videos/`;
//!   `--also en,zh` then the same videos in those languages (translated, pictures the same).
//! - `list`, `import <dir>`: the recipes folder (`VIMMER_RECIPES`, else `recipes/`).

use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser;
use serde_json::Value;
use vimmer_media::Limits;
use vimmer_storyboard::generate::{api_key_present, LlmHelper};
use vimmer_storyboard::Language;
use vimmer_storyboard::product_fetch::{self, Tools};
use vimmer_storyboard::product_pipeline::Cost;
use vimmer_storyboard::recipe::{self, InputKind, Loaded};
use vimmer_storyboard::recipe_read::{self, UrlUse};
use vimmer_storyboard::recipe_run::{self, RecipePlan};

#[derive(Debug, Parser)]
#[command(name = "vimmer recipe")]
struct RecipeCli {
    /// The folder holding one folder per template.
    #[arg(long, global = true)]
    templates: Option<PathBuf>,
    /// The folder holding the recipes (default: VIMMER_RECIPES, else recipes/).
    #[arg(long, global = true)]
    recipes: Option<PathBuf>,
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Debug, clap::Subcommand)]
enum Cmd {
    /// Check recipes: their form, template, rules and samples. Sends nothing.
    Check {
        /// Recipe folders or ids.
        #[arg(required = true)]
        names: Vec<String>,
    },
    /// One sample in full: fields, pictures, who fills each slot, Claude's cost.
    Try {
        recipe: String,
        /// Which sample (1 = the first).
        #[arg(long, default_value_t = 1)]
        sample: usize,
        /// Also print the row (every slot's value, Claude's slots empty).
        #[arg(long)]
        row: bool,
    },
    /// Make the videos from an address or a file.
    Run {
        recipe: String,
        /// The page's address (a list page: every item on it), or the table / JSON file.
        input: String,
        /// The folder for the sources, rows.json and the videos.
        #[arg(short, long)]
        out: PathBuf,
        /// The standard language (default: the recipe's).
        #[arg(long)]
        language: Option<String>,
        /// Then the same videos in these languages too (`--also en,zh`).
        #[arg(long, value_delimiter = ',')]
        also: Vec<String>,
        /// Claude model ID (default: the recipe's).
        #[arg(long)]
        model: Option<String>,
        /// Only these rows of a table (`--rows 1,3`; 1 = the first after the header).
        #[arg(long, value_delimiter = ',')]
        rows: Vec<usize>,
        /// Do not show Claude the pictures.
        #[arg(long)]
        no_thumbnails: bool,
        /// Print what Claude would cost; send nothing (the source is still read).
        #[arg(long)]
        estimate: bool,
        /// Do not ask before paying for Claude.
        #[arg(long)]
        yes: bool,
        /// Write the rows only; do not render.
        #[arg(long)]
        no_render: bool,
        /// Python interpreter with the anthropic SDK.
        #[arg(long)]
        llm_python: Option<PathBuf>,
        /// Arguments for the render, after `--`.
        #[arg(last = true)]
        render_args: Vec<String>,
    },
    /// The recipes in the recipes folder.
    List,
    /// Check a recipe folder and copy it into the recipes folder.
    Import { dir: PathBuf },
}

pub fn main(args: Vec<std::ffi::OsString>) -> ExitCode {
    let mut rest = args;
    rest.remove(1);
    rest[0] = "vimmer recipe".into();
    match run(RecipeCli::parse_from(rest)) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

pub(crate) fn recipes_dir(flag: Option<&Path>) -> PathBuf {
    if let Some(dir) = flag {
        return dir.to_path_buf();
    }
    if let Some(dir) = std::env::var_os("VIMMER_RECIPES").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    ["recipes", "../recipes"].iter().map(PathBuf::from).find(|p| p.is_dir()).unwrap_or_else(|| PathBuf::from("recipes"))
}

/// A recipe folder, or an id in the recipes folder.
fn find(name: &str, recipes: &Path) -> Result<Loaded, String> {
    let dir = if Path::new(name).join(recipe::RECIPE_FILE).is_file() { PathBuf::from(name) } else { recipes.join(name) };
    if !dir.join(recipe::RECIPE_FILE).is_file() {
        return Err(format!("no recipe `{name}` (a folder with recipe.json, or an id in {})", recipes.display()));
    }
    recipe::load(&dir)
}

fn language(code: &str) -> Result<Language, String> {
    recipe_run::language(code).ok_or_else(|| format!("`{code}`: zh, ja or en"))
}

fn label(l: Language) -> &'static str {
    vimmer_storyboard::template_translate::language_code(l)
}

fn ask(what: &str, cost: &Cost, model: &str, yes: bool) -> Result<(), Box<dyn std::error::Error>> {
    let line = format!("{what}: about ${:.3} with {model} in {} calls (about {} input + {} output tokens)", cost.usd, cost.calls, cost.input_tokens, cost.output_tokens);
    if yes {
        eprintln!("{line}");
        return Ok(());
    }
    if !std::io::stdin().is_terminal() {
        return Err(format!("{line}. Add --yes to go ahead").into());
    }
    print!("{line}. Go ahead? [y/N] ");
    std::io::stdout().flush()?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    if !matches!(answer.trim(), "y" | "Y" | "yes") {
        return Err("nothing was sent".into());
    }
    Ok(())
}

fn run(cli: RecipeCli) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let templates = crate::template_cmd::templates_dir(cli.templates.as_deref());
    let recipes = recipes_dir(cli.recipes.as_deref());
    match cli.command {
        Cmd::Check { names } => {
            let mut failed = 0;
            for name in names {
                let l = match find(&name, &recipes) {
                    Ok(l) => l,
                    Err(e) => {
                        println!("{name}: {e}");
                        failed += 1;
                        continue;
                    }
                };
                let mut bad = recipe::check(&l, &templates);
                if bad.is_empty() {
                    for k in 0..l.recipe.samples.len() {
                        match recipe_run::try_sample(&l, &templates, k) {
                            Ok(t) => bad.extend(t.differences.iter().map(|d| format!("sample {}: {d}", k + 1))),
                            Err(e) => bad.push(format!("sample {}: {e}", k + 1)),
                        }
                    }
                }
                if bad.is_empty() {
                    println!("{}: ok ({} sample(s))", l.recipe.id, l.recipe.samples.len());
                } else {
                    failed += 1;
                    println!("{}: {} problem(s)", l.recipe.id, bad.len());
                    for b in bad {
                        println!("  - {b}");
                    }
                }
            }
            Ok(if failed == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE })
        }
        Cmd::Try { recipe: name, sample, row } => {
            let l = find(&name, &recipes)?;
            let t = recipe_run::try_sample(&l, &templates, sample.max(1) - 1)?;
            println!("Fields:");
            for f in &l.recipe.read.fields {
                let v = t.source.fields.get(&f.id).map_or_else(
                    || if t.source.ask_claude.iter().any(|(id, _)| id == &f.id) { "(Claude finds it)".to_string() } else { "(not found)".to_string() },
                    |v| v.to_string(),
                );
                println!("  {} ({}): {v}", f.id, f.label());
            }
            println!("Pictures: {}", t.source.pictures.len());
            for p in &t.source.pictures {
                println!("  {} {} {}", p.id, if p.alt.is_empty() { "" } else { &p.alt }, if p.url.is_empty() { p.file.as_deref().unwrap_or("") } else { &p.url });
            }
            println!("Slots:");
            for line in &t.plan_lines {
                println!("  {line}");
            }
            if row {
                println!("Row:\n{}", serde_json::to_string_pretty(&t.made.values)?);
            }
            for p in &t.made.problems {
                println!("note: {p}");
            }
            if t.cost.calls == 0 {
                println!("Claude: not asked (free)");
            } else {
                println!("Claude: about ${:.3} in {} calls", t.cost.usd, t.cost.calls);
            }
            if t.differences.is_empty() {
                println!("The sample matches what it expects.");
                Ok(ExitCode::SUCCESS)
            } else {
                for d in &t.differences {
                    println!("differs: {d}");
                }
                Ok(ExitCode::FAILURE)
            }
        }
        Cmd::List => {
            let mut found = 0;
            if let Ok(entries) = std::fs::read_dir(&recipes) {
                let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.join(recipe::RECIPE_FILE).is_file()).collect();
                dirs.sort();
                for d in dirs {
                    match recipe::load(&d) {
                        Ok(l) => {
                            found += 1;
                            println!("{}\t{}\t{:?}\t{}", l.recipe.id, l.recipe.name, l.recipe.input.kind, l.recipe.button);
                        }
                        Err(e) => println!("{}: {e}", d.display()),
                    }
                }
            }
            if found == 0 {
                println!("no recipes in {}", recipes.display());
            }
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Import { dir } => {
            let l = recipe::load(&dir)?;
            let bad = recipe::check(&l, &templates);
            if !bad.is_empty() {
                return Err(format!("not imported:\n  - {}", bad.join("\n  - ")).into());
            }
            let to = recipes.join(&l.recipe.id);
            if to.exists() {
                std::fs::remove_dir_all(&to)?;
            }
            copy_dir(&dir, &to)?;
            println!("imported {} -> {}", l.recipe.id, to.display());
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Run { recipe: name, input, out, language: lang, also, model, rows, no_thumbnails, estimate, yes, no_render, llm_python, render_args } => {
            let l = find(&name, &recipes)?;
            let bad = recipe::check(&l, &templates);
            if !bad.is_empty() {
                return Err(format!("the recipe has problems (vimmer recipe check):\n  - {}", bad.join("\n  - ")).into());
            }
            let t = l.template(&templates)?;
            let standard = lang.as_deref().map(language).transpose()?;
            let others: Vec<Language> = also.iter().map(|c| language(c)).collect::<Result<_, _>>()?;
            std::fs::create_dir_all(&out)?;
            let tools = Tools::default();
            let mut log = |line: &str| eprintln!("  {line}");
            // The sources.
            let sources: Vec<recipe_read::Source> = match l.recipe.input.kind {
                InputKind::Url => {
                    let urls = match recipe_read::url_use(&l.recipe, &input)? {
                        UrlUse::Item => vec![input.trim().to_string()],
                        UrlUse::List => {
                            eprintln!("Reading the list {input}");
                            let via = recipe_read::import_options(&l.recipe).via;
                            let html = product_fetch::fetch_page(input.trim(), via, l.recipe.read.fetch.wait_css.as_deref(), &tools, &mut log, &|| false)?;
                            let links = recipe_read::list_links(&l.recipe, input.trim(), &html);
                            if links.is_empty() {
                                return Err("the list page has no item links the recipe knows".into());
                            }
                            eprintln!("{} item(s)", links.len());
                            links
                        }
                    };
                    let mut all = Vec::new();
                    for u in urls {
                        let dir = out.join("sources").join(product_fetch::folder_name(&u));
                        match recipe_read::read_page(&l, &u, &dir, &tools, &mut log, &|| false) {
                            Ok(s) => all.push(s),
                            Err(e) => eprintln!("{u}: {e}"),
                        }
                    }
                    all
                }
                InputKind::Table | InputKind::Json => {
                    let all = recipe_read::read_data(&l, Path::new(&input))?;
                    if rows.is_empty() {
                        all
                    } else {
                        all.into_iter().filter(|s| s.line.is_some_and(|n| rows.contains(&n))).collect()
                    }
                }
            };
            let several = sources.len() > 1;
            let mut usable = Vec::new();
            for s in sources {
                match recipe_read::unusable(&s, &t) {
                    None => usable.push(s),
                    Some(why) if !several => return Err(why.into()),
                    Some(why) => eprintln!("left out {}: {why}", s.url.clone().unwrap_or_else(|| format!("row {}", s.line.unwrap_or(0)))),
                }
            }
            let sources = usable;
            if sources.is_empty() {
                return Err("nothing to make".into());
            }
            let work = std::env::temp_dir().join(format!("vimmer-recipe-{}", std::process::id()));
            let mut plans = Vec::new();
            for (k, s) in sources.into_iter().enumerate() {
                for m in &s.missing {
                    eprintln!("note: {}: {m} was not found", s.url.clone().unwrap_or_else(|| format!("row {}", k + 1)));
                }
                plans.push(RecipePlan::new(&l, t.clone(), s, standard, model.as_deref(), if no_thumbnails { Some(false) } else { None }, &work.join(format!("{k}")))?);
            }
            let model_used = plans[0].model.clone();
            let mut cost = Cost::default();
            for p in &plans {
                cost.add(&p.cost()?);
            }
            // The translations, estimated from each row with its Claude slots at the template's
            // examples (written to the limits).
            let mut tcost = Cost::default();
            for p in &plans {
                for &lang in &others {
                    tcost.add(&recipe_run::translation_cost(&l, p, lang, &model_used)?);
                }
            }
            let mut total = cost;
            total.add(&tcost);
            if estimate {
                println!(
                    "{} video(s): about ${:.3} with {model_used} in {} calls{}; nothing was sent",
                    plans.len(),
                    total.usd,
                    total.calls,
                    if others.is_empty() { String::new() } else { format!(" (translations about ${:.3})", tcost.usd) }
                );
                return Ok(ExitCode::SUCCESS);
            }
            let needs_claude = plans.iter().any(RecipePlan::asks_claude) || !others.is_empty();
            let helper = if needs_claude {
                ask(&format!("Claude writes {} video(s)", plans.len()), &total, &model_used, yes)?;
                Some(LlmHelper::locate(llm_python.as_deref())?)
            } else {
                None
            };
            let key = api_key_present();
            let mut made_rows: Vec<Value> = Vec::new();
            let mut failed = Vec::new();
            for (k, p) in plans.iter_mut().enumerate() {
                eprintln!("{}: {}", p.name, if p.asks_claude() { "asking Claude" } else { "filling" });
                match p.run(helper.as_ref(), Path::new("ffmpeg"), &work.join(format!("{k}")), &Limits::none(), key, &mut log) {
                    Ok((made, usage)) => {
                        for pr in &made.problems {
                            println!("{}: {pr}", p.name);
                        }
                        if usage.cost_usd > 0.0 {
                            eprintln!("{}: {usage}", p.name);
                        }
                        made_rows.push(Value::Object(made.values));
                    }
                    Err(e) => {
                        eprintln!("{}: {e}", p.name);
                        failed.push(p.name.clone());
                    }
                }
            }
            let _ = std::fs::remove_dir_all(&work);
            if made_rows.is_empty() {
                return Err(format!("nothing was made ({})", failed.join(", ")).into());
            }
            let rows_file = out.join("rows.json");
            std::fs::write(&rows_file, serde_json::to_string_pretty(&made_rows)? + "\n")?;
            println!("wrote {}", rows_file.display());
            let mut files = vec![rows_file];
            // Translations.
            for &lang in &others {
                let mut translated: Vec<Value> = Vec::new();
                for (row, p) in made_rows.iter().zip(plans.iter()) {
                    if p.language == lang {
                        continue;
                    }
                    let Some(values) = row.as_object() else { continue };
                    let mut plan = recipe_run::translate(&l, &t, values, lang, &model_used)?;
                    eprintln!("{}: translating into {}", plan.name, label(lang));
                    match plan.run(helper.as_ref().expect("asked"), &work.join(format!("tr-{}", label(lang))), &Limits::none(), key, &mut log) {
                        Ok((r, _)) => {
                            for pr in &r.problems {
                                println!("{}: {pr}", plan.name);
                            }
                            translated.push(Value::Object(r.values));
                        }
                        Err(e) => {
                            eprintln!("{}: {e}", plan.name);
                            failed.push(plan.name.clone());
                        }
                    }
                }
                if !translated.is_empty() {
                    let file = out.join(format!("rows.{}.json", label(lang)));
                    std::fs::write(&file, serde_json::to_string_pretty(&translated)? + "\n")?;
                    println!("wrote {}", file.display());
                    files.push(file);
                }
            }
            // The videos.
            let tdir = t.dir.display().to_string();
            for file in &files {
                let mut args = vec!["--templates".to_string(), templates.display().to_string(), "batch".into(), tdir.clone(), "--rows".into(), file.display().to_string(), "-o".into(), out.join("videos").display().to_string()];
                if !no_render {
                    args.push("--render".into());
                }
                if !render_args.is_empty() {
                    args.push("--".into());
                    args.extend(render_args.iter().cloned());
                }
                if let Err(e) = crate::template_cmd::run_args(&args) {
                    eprintln!("{}: {e}", file.display());
                    failed.push(file.display().to_string());
                }
            }
            if failed.is_empty() {
                Ok(ExitCode::SUCCESS)
            } else {
                Err(format!("not made: {}", failed.join(", ")).into())
            }
        }
    }
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let name = e.file_name();
        if name.to_string_lossy().starts_with("._") || name == ".DS_Store" {
            continue;
        }
        let p = e.path();
        if p.is_dir() {
            copy_dir(&p, &to.join(&name))?;
        } else {
            std::fs::copy(&p, to.join(&name))?;
        }
    }
    Ok(())
}
