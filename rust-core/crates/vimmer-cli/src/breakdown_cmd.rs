//! `vimmer breakdown <video>`: the local analysis of a finished video (shots, text on screen,
//! speech, music) as a shot table, or the `vimmer-breakdown/1` JSON (`vimmer_media::breakdown`).
//! Nothing is sent anywhere.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use clap::Parser;
use vimmer_media::breakdown::shots::StartKind;
use vimmer_media::breakdown::steps::StepKind;
use vimmer_media::breakdown::text::TextKind;
use vimmer_media::breakdown::{breakdown, Breakdown, BreakdownOptions, BREAKDOWN_FILE, FRAMES_DIR, SHEET_FILE};
use vimmer_media::{Limits, Transcriber, WhisperCli, MEDIA_CACHE_DIR};

/// Break a finished video down into its shots: where each starts and how, the text on screen
/// in it (macOS Vision), what is said in it (whisper) and whether the cuts follow the music.
/// Everything runs on this machine. The result is cached by the file's content.
#[derive(Debug, Parser)]
#[command(name = "vimmer breakdown", version)]
struct BreakdownCli {
    /// The video.
    video: PathBuf,
    /// Print the vimmer-breakdown/1 JSON instead of the table.
    #[arg(long)]
    json: bool,
    /// Also write the JSON, the shots' frames and a contact sheet (sheet.jpg) into this folder.
    #[arg(long)]
    out: Option<PathBuf>,
    /// Do not read text on screen.
    #[arg(long)]
    no_text: bool,
    /// Do not recognize speech.
    #[arg(long)]
    no_speech: bool,
    /// Do not look for a beat.
    #[arg(long)]
    no_music: bool,
    /// Language of the speech (whisper code: zh, en, ja ...); default: detected.
    #[arg(long)]
    language: Option<String>,
    /// Analyse again even when a cached result exists.
    #[arg(long)]
    force: bool,
    /// The renderer's public folder, whose generated/media holds the cache (default: found
    /// from the current directory, else a cache folder in your home).
    #[arg(long)]
    public_dir: Option<PathBuf>,
    /// whisper-cli binary (default: $VIMMER_WHISPER_CLI, else on PATH).
    #[arg(long)]
    whisper_cli: Option<PathBuf>,
    /// whisper model (default: $VIMMER_WHISPER_MODEL, else the usual one in your home).
    #[arg(long)]
    whisper_model: Option<PathBuf>,
    #[arg(long, default_value = "ffmpeg")]
    ffmpeg: PathBuf,
}

fn home_cache() -> PathBuf {
    if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|_| cfg!(windows)) {
        return PathBuf::from(local).join("vimmer").join("cache");
    }
    let home = vimmer_media::platform::home_dir().unwrap_or_else(std::env::temp_dir);
    if cfg!(target_os = "macos") {
        home.join("Library/Caches/vimmer")
    } else {
        home.join(".cache/vimmer")
    }
}

fn cache_root(public_dir: Option<&Path>) -> PathBuf {
    let public = public_dir.map(Path::to_path_buf).or_else(|| {
        std::env::current_dir()
            .ok()?
            .ancestors()
            .map(|a| a.join("remotion-renderer").join("public"))
            .find(|p| p.is_dir())
    });
    match public {
        Some(p) => p.join(MEDIA_CACHE_DIR),
        None => home_cache().join("media"),
    }
}

pub fn main(mut args: Vec<OsString>) -> ExitCode {
    args.remove(1);
    args[0] = "vimmer breakdown".into();
    let cli = BreakdownCli::parse_from(args);
    match run(&cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: &BreakdownCli) -> Result<(), String> {
    if !cli.video.is_file() {
        return Err(format!("{} is not a file", cli.video.display()));
    }
    let (whisper, missing) = if cli.no_speech {
        (None, Some("not asked for (--no-speech)".to_string()))
    } else {
        match WhisperCli::locate(cli.whisper_cli.as_deref(), cli.whisper_model.as_deref(), None) {
            Ok(mut w) => {
                w.ffmpeg = cli.ffmpeg.clone();
                (Some(w), None)
            }
            Err(e) => (None, Some(format!("speech recognition unavailable: {e}"))),
        }
    };
    let cancelled = Arc::new(AtomicBool::new(false));
    let quiet = cli.json;
    let progress = move |s: &str| {
        if !quiet {
            eprintln!("  {s} ...");
        }
    };
    let opts = BreakdownOptions {
        ffmpeg: cli.ffmpeg.clone(),
        cache_root: cache_root(cli.public_dir.as_deref()),
        helper_cache: home_cache().join("ocr"),
        ocr_helper: None,
        text: !cli.no_text,
        transcriber: whisper.as_ref().map(|w| w as &dyn Transcriber),
        transcriber_missing: missing,
        language: cli.language.clone(),
        music: !cli.no_music,
        force: cli.force,
        limits: Limits { timeout: None, cancelled: Arc::new(move || cancelled.load(Ordering::SeqCst)) },
        progress: &progress,
        counted: None,
    };
    let started = std::time::Instant::now();
    let (doc, dir) = breakdown(&cli.video, &opts).map_err(|e| e.to_string())?;
    if let Some(out) = &cli.out {
        write_out(&doc, &dir, out)?;
    }
    if cli.json {
        println!("{}", serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?);
    } else {
        print!("{}", table(&doc));
        let took = started.elapsed().as_secs_f64();
        if took < 0.5 * doc.timings.total_ms as f64 / 1000.0 {
            println!("(cached result; analysed in {:.1} s)", doc.timings.total_ms as f64 / 1000.0);
        } else {
            println!("(analysed in {took:.1} s)");
        }
        match &cli.out {
            Some(out) => println!("wrote {}", out.display()),
            None => println!("cache: {}", dir.display()),
        }
    }
    Ok(())
}

fn write_out(doc: &Breakdown, dir: &Path, out: &Path) -> Result<(), String> {
    let err = |e: std::io::Error| format!("cannot write {}: {e}", out.display());
    std::fs::create_dir_all(out.join(FRAMES_DIR)).map_err(err)?;
    std::fs::copy(dir.join(BREAKDOWN_FILE), out.join(BREAKDOWN_FILE)).map_err(err)?;
    std::fs::copy(dir.join(SHEET_FILE), out.join(SHEET_FILE)).map_err(err)?;
    for s in &doc.shots {
        std::fs::copy(dir.join(&s.frame.file), out.join(&s.frame.file)).map_err(err)?;
    }
    Ok(())
}

fn clock(ms: u64) -> String {
    format!("{}:{:04.1}", ms / 60_000, (ms % 60_000) as f64 / 1000.0)
}

fn kind(k: StartKind) -> &'static str {
    match k {
        StartKind::Start => "start",
        StartKind::Cut => "cut",
        StartKind::Dissolve => "dissolve",
        StartKind::Fade => "fade",
        StartKind::Wipe => "wipe",
        StartKind::Transition => "transition",
    }
}

fn text_kind(k: TextKind) -> &'static str {
    match k {
        TextKind::Title => "title",
        TextKind::Body => "body",
        TextKind::Caption => "caption",
        TextKind::Label => "label",
        TextKind::Watermark => "watermark",
    }
}

fn clip(s: &str, n: usize) -> String {
    let s = s.replace('\n', " ");
    if s.chars().count() <= n {
        s
    } else {
        format!("{}…", s.chars().take(n - 1).collect::<String>())
    }
}

/// Shot numbers as ranges: `3-5, 8`.
fn ranges(v: &[usize]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < v.len() {
        let mut j = i;
        while j + 1 < v.len() && v[j + 1] == v[j] + 1 {
            j += 1;
        }
        out.push(if j > i { format!("#{}-#{}", v[i], v[j]) } else { format!("#{}", v[i]) });
        i = j + 1;
    }
    out.join(", ")
}

/// The readable table.
pub fn table(doc: &Breakdown) -> String {
    let v = &doc.video;
    let mut out = format!(
        "{}: {}x{} {} at {} fps, {:.1} s; background {}{}\n",
        doc.source,
        v.width,
        v.height,
        v.orientation,
        (v.fps * 100.0).round() / 100.0,
        v.duration_ms as f64 / 1000.0,
        v.background,
        v.accent.as_ref().map(|a| format!(", accent {a}")).unwrap_or_default()
    );
    let text = if doc.text_recognition.available {
        format!("text: read in {} frames", doc.text_recognition.frames_read)
    } else {
        format!("text: unavailable ({})", doc.text_recognition.reason.as_deref().unwrap_or("?"))
    };
    let speech = if doc.speech.available {
        format!("speech: {} words{}", doc.speech.words.len(), doc.speech.language.as_ref().map(|l| format!(" ({l})")).unwrap_or_default())
    } else {
        format!("speech: unavailable ({})", doc.speech.reason.as_deref().unwrap_or("?"))
    };
    let m = &doc.music;
    let music = if m.detected {
        let fit = m
            .cuts_on_beat
            .as_ref()
            .filter(|f| f.cuts > 0)
            .map(|f| format!(", {}/{} cuts on a beat (chance alone: {:.0} %)", f.on_beat, f.cuts, f.by_chance * 100.0))
            .unwrap_or_default();
        format!("music: {} BPM, beat confidence {:.2}{fit}", m.bpm.unwrap_or(0.0), m.confidence)
    } else if m.analysed {
        format!("music: no steady beat (confidence {:.2})", m.confidence)
    } else {
        format!("music: not analysed ({})", m.reason.as_deref().unwrap_or("?"))
    };
    out.push_str(&format!("{text}; {speech}; {music}\n"));
    out.push_str(&format!("{} shots\n", doc.shots.len()));
    for l in &doc.layouts {
        let slots: Vec<&str> = l.slots.iter().map(|s| s.name.as_str()).collect();
        out.push_str(&format!("layout {} used by {} shots ({}): slots {}\n", l.id, l.shots.len(), ranges(&l.shots), slots.join(" / ")));
    }
    for u in &doc.speech.unreliable {
        out.push_str(&format!(
            "speech: recognition repeated \"{}\" from {} to {}; dropped\n",
            clip(&u.text, 60),
            clock(u.start_ms),
            clock(u.end_ms)
        ));
    }
    out.push('\n');
    for s in &doc.shots {
        let start = match s.starts.kind {
            StartKind::Start | StartKind::Cut => kind(s.starts.kind).to_string(),
            k => format!("{} {:.1} s", kind(k), s.starts.transition_ms as f64 / 1000.0),
        };
        let mut flags = Vec::new();
        if s.confidence < 0.5 {
            flags.push(format!("unsure {:.2}", s.confidence));
        }
        if s.short {
            flags.push("short".into());
        }
        if !s.merged_ms.is_empty() {
            flags.push(format!("{} merged", s.merged_ms.len()));
        }
        if s.on_beat == Some(true) {
            flags.push("on beat".into());
        }
        out.push_str(&format!(
            "#{:<3} {} - {}  {:>5.1} s  {}{}\n",
            s.index,
            clock(s.start_ms),
            clock(s.end_ms),
            s.duration_ms as f64 / 1000.0,
            start,
            if flags.is_empty() { String::new() } else { format!("  [{}]", flags.join(", ")) }
        ));
        for t in &s.text {
            out.push_str(&format!(
                "      {:<9} \"{}\"  at {:.2},{:.2} size {:.3}, {:.1}-{:.1} s{}\n",
                text_kind(t.kind),
                clip(&t.text, 60),
                t.x,
                t.y,
                t.size,
                t.from_ms as f64 / 1000.0,
                t.to_ms as f64 / 1000.0,
                if t.matches_speech { ", = speech" } else { "" }
            ));
        }
        if !s.speech.text.is_empty() {
            out.push_str(&format!("      says      \"{}\"\n", clip(&s.speech.text, 100)));
        }
        if s.speech.unreliable {
            out.push_str("      says      (unreliable here: recognition repeated itself, and that was dropped)\n");
        }
        if let (Some(sl), Some(l)) = (&s.layout, s.layout.as_ref().and_then(|sl| doc.layouts.iter().find(|l| l.id == sl.id))) {
            let filled: Vec<String> = l.slots.iter().zip(&sl.slots).filter_map(|(slot, v)| v.as_ref().map(|v| format!("{}=\"{}\"", slot.name, clip(v, 40)))).collect();
            out.push_str(&format!("      layout {}: {}\n", sl.id, filled.join("  ")));
        }
        if !s.steps.is_empty() {
            out.push_str(&format!("      {} steps inside the shot:\n", s.steps.len()));
        }
        for st in &s.steps {
            let kind = match st.kind {
                StepKind::Appear => "appear",
                StepKind::Highlight => "highlight",
                StepKind::Change => "change",
            };
            out.push_str(&format!(
                "      step {:<2} {} - {}  {:<9} region {:.2},{:.2} {:.2}x{:.2}\n",
                st.index,
                clock(st.start_ms),
                clock(st.end_ms),
                kind,
                st.region.x,
                st.region.y,
                st.region.w,
                st.region.h
            ));
            if !st.text.is_empty() {
                out.push_str(&format!("               text  \"{}\"\n", clip(&st.text.join(" / "), 90)));
            }
            if !st.speech.text.is_empty() {
                out.push_str(&format!("               says  \"{}\"\n", clip(&st.speech.text, 90)));
            }
        }
    }
    out
}

/// The breakdown of `video` with every analysis on (cached by content), for `vimmer remake`.
/// Progress goes to stderr.
pub(crate) fn analyse(video: &Path, public_dir: Option<&Path>, language: Option<String>, force: bool) -> Result<Breakdown, String> {
    if !video.is_file() {
        return Err(format!("{} is not a file", video.display()));
    }
    let (whisper, missing) = match WhisperCli::locate(None, None, None) {
        Ok(w) => (Some(w), None),
        Err(e) => (None, Some(format!("speech recognition unavailable: {e}"))),
    };
    let cancelled = Arc::new(AtomicBool::new(false));
    let progress = |s: &str| eprintln!("  {s} ...");
    let opts = BreakdownOptions {
        ffmpeg: PathBuf::from("ffmpeg"),
        cache_root: cache_root(public_dir),
        helper_cache: home_cache().join("ocr"),
        ocr_helper: None,
        text: true,
        transcriber: whisper.as_ref().map(|w| w as &dyn Transcriber),
        transcriber_missing: missing,
        language,
        music: true,
        force,
        limits: Limits { timeout: None, cancelled: Arc::new(move || cancelled.load(Ordering::SeqCst)) },
        progress: &progress,
        counted: None,
    };
    breakdown(video, &opts).map(|(doc, _)| doc).map_err(|e| e.to_string())
}
