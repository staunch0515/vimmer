//! `vimmer product import <url> -o <dir>`: a product from its web page, ready for a product
//! video (`vimmer_storyboard::product_import` reads; this fetches).
//!
//! Writes `<dir>/product.json` (the product: name, brand, kind, price, variants and options; the
//! page's title, description, text and footnotes; every picture and clip with its file, source,
//! size and alt text) and the media under `<dir>/assets/product/` (pictures as JPEG, or PNG when
//! they have transparency; clips as they are). Pictures smaller than `--min-side` px are left
//! out, as are repeats. Fetching uses the system's `curl`; nothing is sent anywhere else.
//!
//! Each picture has an id (`P01`…), and the page's text is also kept with a `[P01]` mark where
//! each picture stands (`page.text_marked`), so a model can tell what a picture shows. Run again
//! into the same folder, pictures already there are not fetched again.
//!
//! `vimmer product video <url | folder> [-o <dir>]`: the whole video. Imports the page (unless
//! given a folder with `product.json`), has Claude write the template's values from it, pictures
//! chosen by id (`vimmer_storyboard::product_video`; the cost is shown and asked for first),
//! writes them to `<dir>/rows.json` and renders `<dir>/videos/<name>.mp4` with
//! `vimmer template batch`. Edit `rows.json` and run that batch again to change the video.
//!
//! Use it for your own shop or one that allowed you: the pictures and words are the shop's.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use std::io::{IsTerminal, Write};

use clap::{Parser, ValueEnum};
use serde_json::json;
use vimmer_media::Limits;
use vimmer_storyboard::generate::{api_key_present, LlmHelper};
use vimmer_storyboard::product_fetch::{self, ImportOptions, Tools};
use vimmer_storyboard::product_pipeline::VideoPlan;
use vimmer_storyboard::template_ai;
use vimmer_storyboard::{template, Language};

#[derive(Debug, Parser)]
#[command(name = "vimmer product")]
struct ProductCli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Debug, clap::Subcommand)]
enum Cmd {
    /// Read a product page (and its shop's data) into a folder.
    Import {
        /// The product page or the shop's product page.
        url: String,
        /// The folder to write product.json and the media into.
        #[arg(short, long)]
        out: PathBuf,
        /// Leave out pictures whose longest side is below this (px).
        #[arg(long, default_value_t = 500)]
        min_side: u32,
        /// At most this many pictures from the page (the shop's own come first, all of them).
        #[arg(long, default_value_t = 60)]
        max_pictures: usize,
        /// At most this many clips.
        #[arg(long, default_value_t = 3)]
        max_clips: usize,
        /// The shop's product data (Shopify's `/products/<handle>.js`) saved from a browser, for a
        /// shop that refuses it to curl.
        #[arg(long)]
        shop_data: Option<PathBuf>,
        /// How to fetch: curl, switching to a headless Chrome when the shop refuses curl (auto);
        /// Chrome from the start (browser); or curl only (curl).
        #[arg(long, value_enum, default_value = "auto")]
        via: Via,
    },
    /// A whole product video from its page: import, Claude writes the values, render.
    Video {
        /// The product page, or a folder `vimmer product import` wrote.
        source: String,
        /// The folder for the import, rows.json and the video (default: the folder given).
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// The template.
        #[arg(long, default_value = "product-showcase")]
        template: String,
        /// The folder holding one folder per template.
        #[arg(long)]
        templates: Option<PathBuf>,
        /// The language Claude writes in (default: the page's).
        #[arg(long, value_enum)]
        language: Option<Lang>,
        /// Claude model ID.
        #[arg(long, default_value = template_ai::DEFAULT_MODEL, value_parser = clap::builder::PossibleValuesParser::new(template_ai::MODELS))]
        model: String,
        /// Print what Claude would cost; send nothing.
        #[arg(long)]
        estimate: bool,
        /// Do not ask before paying for Claude.
        #[arg(long)]
        yes: bool,
        /// Do not show Claude the pictures (cheaper; it then chooses them by their place in the
        /// page's text alone).
        #[arg(long)]
        no_thumbnails: bool,
        /// Write rows.json only; do not render.
        #[arg(long)]
        no_render: bool,
        /// Python interpreter with the anthropic SDK.
        #[arg(long)]
        llm_python: Option<PathBuf>,
        /// The shop's product data saved from a browser (as for `import`).
        #[arg(long)]
        shop_data: Option<PathBuf>,
        /// How to fetch (as for `import`).
        #[arg(long, value_enum, default_value = "auto")]
        via: Via,
        /// Then the same video in these languages too (`--also ja,en`): its texts translated,
        /// pictures and parts the same (`vimmer template translate`).
        #[arg(long, value_enum, value_delimiter = ',')]
        also: Vec<Lang>,
        /// Arguments for the render, after `--` (for example `-- --tts say`).
        #[arg(last = true)]
        render_args: Vec<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Lang {
    Zh,
    En,
    Ja,
}

pub fn main(args: Vec<std::ffi::OsString>) -> ExitCode {
    let mut rest = args;
    rest.remove(1);
    rest[0] = "vimmer product".into();
    match run(ProductCli::parse_from(rest)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

impl From<Via> for product_fetch::Via {
    fn from(v: Via) -> Self {
        match v {
            Via::Auto => Self::Auto,
            Via::Browser => Self::Browser,
            Via::Curl => Self::Curl,
        }
    }
}

/// How fetching goes: curl, switching to Chrome when the shop refuses curl (the default),
/// Chrome from the start, or curl only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Via {
    Auto,
    Browser,
    Curl,
}

fn import(url: &str, out: &Path, shop_data: Option<&Path>, via: Via, min_side: u32, max_pictures: usize, max_clips: usize) -> Result<(), Box<dyn std::error::Error>> {
    let opts = ImportOptions { min_side, max_pictures, max_clips, shop_data: shop_data.map(Path::to_path_buf), via: via.into(), ..ImportOptions::default() };
    let got = product_fetch::import(url, out, &opts, &Tools::default(), &mut |line| eprintln!("  {line}"), &|| false)?;
    println!("{got} -> {}", out.join("product.json").display());
    Ok(())
}

fn run(cli: ProductCli) -> Result<(), Box<dyn std::error::Error>> {
    match cli.command {
        Cmd::Import { url, out, min_side, max_pictures, max_clips, shop_data, via } => import(&url, &out, shop_data.as_deref(), via, min_side, max_pictures, max_clips),
        Cmd::Video { source, out, template, templates, language, model, estimate, yes, no_thumbnails, no_render, llm_python, shop_data, via, also, render_args } => {
            let dir = match (&out, Path::new(&source).join("product.json").is_file()) {
                (Some(o), _) => o.clone(),
                (None, true) => PathBuf::from(&source),
                (None, false) => return Err("give the folder to write into with -o <dir>".into()),
            };
            if !Path::new(&source).join("product.json").is_file() {
                import(&source, &dir, shop_data.as_deref(), via, 500, 60, 3)?;
            } else if dir != Path::new(&source) {
                return Err("a folder is used in place: leave out -o".into());
            }
            let root = crate::template_cmd::templates_dir(templates.as_deref());
            let tdir = if Path::new(&template).join("template.json").is_file() { PathBuf::from(&template) } else { root.join(&template) };
            let t = template::load(&tdir)?;
            let language = language.map(|l| match l {
                Lang::Zh => Language::Zh,
                Lang::En => Language::En,
                Lang::Ja => Language::Ja,
            });
            let work_dir = std::env::temp_dir().join(format!("vimmer-product-{}", std::process::id()));
            let mut plan = VideoPlan::new(&dir, t, language, &model, !no_thumbnails, &work_dir)?;
            let c = plan.cost()?;
            let cost = format!("about ${:.3} with {} in {} calls (about {} input + {} output tokens)", c.usd, model, c.calls, c.input_tokens, c.output_tokens);
            if estimate {
                println!("{cost}; nothing was sent");
                return Ok(());
            }
            if !yes {
                if !std::io::stdin().is_terminal() {
                    return Err(format!("Claude writes the video's words: {cost}. Add --yes to go ahead").into());
                }
                print!("Claude writes the video's words: {cost}. Go ahead? [y/N] ");
                std::io::stdout().flush()?;
                let mut answer = String::new();
                std::io::stdin().read_line(&mut answer)?;
                if !matches!(answer.trim(), "y" | "Y" | "yes") {
                    return Err("nothing was sent".into());
                }
            }
            let helper = LlmHelper::locate(llm_python.as_deref())?;
            let (row, _) = plan.run(&helper, Path::new("ffmpeg"), &work_dir, &Limits::none(), api_key_present(), &mut |line| eprintln!("{line}"))?;
            for p in &row.problems {
                println!("{p}");
            }
            let name = plan.name();
            let rows = dir.join("rows.json");
            std::fs::write(&rows, serde_json::to_string_pretty(&json!([row.values]))? + "\n")?;
            println!("wrote {}", rows.display());
            let videos = dir.join("videos");
            let mut args = vec!["--templates".to_string(), root.display().to_string(), "batch".into(), tdir.display().to_string(), "--rows".into(), rows.display().to_string(), "-o".into(), videos.display().to_string()];
            if !no_render {
                args.push("--render".into());
            }
            if !render_args.is_empty() {
                args.push("--".into());
                args.extend(render_args);
            }
            crate::template_cmd::run_args(&args)?;
            if !no_render {
                println!("video: {}", videos.join(format!("{name}.mp4")).display());
            }
            if !also.is_empty() {
                let codes: Vec<&str> = also
                    .iter()
                    .map(|l| match l {
                        Lang::Zh => "zh",
                        Lang::En => "en",
                        Lang::Ja => "ja",
                    })
                    .collect();
                let mut args = vec!["--templates".to_string(), root.display().to_string(), "translate".into(), tdir.display().to_string(), "--rows".into(), rows.display().to_string(), "--to".into(), codes.join(","), "-o".into(), videos.display().to_string(), "--model".into(), model.clone()];
                if yes {
                    args.push("--yes".into());
                }
                if let Some(p) = &llm_python {
                    args.push("--llm-python".into());
                    args.push(p.display().to_string());
                }
                if !no_render {
                    args.push("--render".into());
                }
                crate::template_cmd::run_args(&args)?;
            }
            Ok(())
        }
    }
}
