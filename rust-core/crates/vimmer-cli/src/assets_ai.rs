//! `vimmer assets transcribe` and `vimmer assets understand` (`docs/P3-接口约定.md` section 3).
//!
//! - `transcribe <project> [--ids …]`: local recognition of every file with sound that has no
//!   current transcript, through the render's own recognition (`recognize_speech` on a one-scene
//!   timeline holding the file, `vimmer_media::transcription_timeline`), so the recognition
//!   cache gets the entry a render of that file would read. Nothing leaves the machine. The
//!   sentence-level transcript is written into `media.json`.
//! - `understand <project> [--ids …] [--model M] [--estimate]`: sends each file's frames, basic
//!   facts and transcript to the Claude API (one request per file, at most 3 at a time) and
//!   writes the description into `media.json` as each one finishes. `--estimate` prints what
//!   would be sent and the estimated cost without sending anything. Without `--ids`: every file
//!   that has no current description.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde_json::{json, Value};
use vimmer_media::{
    project_language, project_recognition_language, transcript_from_words, transcription_timeline, update_entry,
    Freshness, Limits, Manifest, ManifestEntry, TimedWord, Transcript, WhisperCli,
};
use vimmer_scheduler::{process_env, recognize_speech, MeasureEnv, RenderOptions};
use vimmer_storyboard::generate::LlmHelper;
use vimmer_storyboard::understand::{self, Job, MAX_PARALLEL};

/// Shared options.
#[derive(Debug, clap::Args)]
pub struct Common {
    /// The project folder.
    pub project: PathBuf,
    /// Only these ids (comma-separated, or the flag repeated).
    #[arg(long, value_delimiter = ',')]
    pub ids: Vec<String>,
    /// ffmpeg binary.
    #[arg(long, default_value = "ffmpeg")]
    pub ffmpeg: PathBuf,
    /// The public folder whose media cache holds the preview proxies and whose recognition cache
    /// is used (default: the nearest remotion-renderer/public above the project or here).
    #[arg(long)]
    pub public_dir: Option<PathBuf>,
}

#[derive(Debug, clap::Args)]
pub struct TranscribeArgs {
    #[command(flatten)]
    pub common: Common,
    /// Transcribe again even when the transcript is current.
    #[arg(long)]
    pub force: bool,
}

#[derive(Debug, clap::Args)]
pub struct UnderstandArgs {
    #[command(flatten)]
    pub common: Common,
    /// claude-haiku-5-5 (default), claude-sonnet-5-5 or claude-opus-5-5.
    #[arg(long, default_value = understand::DEFAULT_MODEL)]
    pub model: String,
    /// Print what would be sent and the estimated cost; send nothing.
    #[arg(long)]
    pub estimate: bool,
    /// Python with the `anthropic` SDK (default: $VIMMER_LLM_PYTHON, else the installed venv).
    #[arg(long)]
    pub llm_python: Option<PathBuf>,
    /// Save each raw API reply in this folder.
    #[arg(long)]
    pub record: Option<PathBuf>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn public_dir(common: &Common) -> Result<PathBuf, String> {
    if let Some(dir) = &common.public_dir {
        return Ok(dir.clone());
    }
    let starts = [std::path::absolute(&common.project).ok(), std::env::current_dir().ok()];
    starts
        .into_iter()
        .flatten()
        .find_map(|s| s.ancestors().map(|a| a.join("remotion-renderer").join("public")).find(|p| p.is_dir()))
        .ok_or_else(|| "no remotion-renderer/public found; pass --public-dir".to_string())
}

/// The list, brought in line with the folder first (as `scan`).
fn manifest(common: &Common) -> Result<Manifest, String> {
    if !common.project.is_dir() {
        return Err(format!("{} is not a folder", common.project.display()));
    }
    let ffmpeg = common.ffmpeg.clone();
    vimmer_media::refresh_manifest(
        &common.project,
        &mut |p| vimmer_media::quick_fingerprint(p).ok(),
        &mut |p, kind| vimmer_media::probe_facts(&ffmpeg, p, kind),
        now_ms(),
        true,
    )
    .map(|(m, _)| m)
}

fn chosen<'a>(m: &'a Manifest, ids: &[String], default: impl Fn(&ManifestEntry) -> bool) -> Result<Vec<&'a ManifestEntry>, String> {
    if ids.is_empty() {
        return Ok(m.assets.iter().filter(|e| default(e)).collect());
    }
    ids.iter()
        .map(|id| m.entry(id).ok_or_else(|| format!("no file with id {id} in the project")))
        .collect()
}

fn ctrl_c() -> Limits {
    let cancelled = Arc::new(AtomicBool::new(false));
    let flag = cancelled.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            eprintln!("cancelling ...");
            flag.store(true, Ordering::SeqCst);
        }
    });
    Limits { timeout: None, cancelled: Arc::new(move || cancelled.load(Ordering::SeqCst)) }
}

// ---------------------------------------------------------------------------------------------
// transcribe

/// The transcript of one file through the render's recognition (see the module docs).
pub async fn transcribe_entry(
    entry: &ManifestEntry,
    project: &Path,
    public: &Path,
    ffmpeg: &Path,
    language: Option<&str>,
    limits: &Limits,
) -> Result<Transcript, String> {
    let timeline = transcription_timeline(entry, language).ok_or("the file has no sound")?;
    let work = std::env::temp_dir().join("vimmer-transcribe-unused");
    let mut cfg = RenderOptions::default().config(
        timeline.settings.as_ref(),
        &process_env,
        work.clone(),
        work.join("unused.mp4"),
        PathBuf::from("remotion-renderer"),
    );
    cfg.public_dir = public.to_path_buf();
    cfg.ffmpeg = ffmpeg.to_path_buf();
    cfg.project_files_first(project.to_path_buf());
    if entry.kind == "audio" {
        cfg.word_subtitles.recorded_scenes = vec![0];
    }
    let cfg = cfg.absolutized().map_err(|e| e.to_string())?;
    // A missing recognizer is reported as such (the caller shows it once, quietly).
    let ws = &cfg.word_subtitles;
    WhisperCli::locate(ws.whisper_cli.as_deref(), ws.model.as_deref(), cfg.child_path.as_deref())
        .map_err(|e| format!("whisper unavailable: {e}"))?;
    let language = cfg.word_subtitles.language.clone().filter(|l| l != "auto");
    let env = MeasureEnv::with_system_tools(cfg, Some(project.to_path_buf()), None);
    let flag = limits.cancelled.clone();
    let cancel = env.ctx.cancel.clone();
    let watch = tokio::spawn(async move {
        loop {
            if flag() {
                cancel.cancel();
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
    });
    let measured = recognize_speech(&timeline, &env).await;
    watch.abort();
    let measured = measured.map_err(|e| e.to_string())?;
    let status = measured.speech.first().ok_or_else(|| "the file's sound was not found".to_string())?;
    if !status.recognized {
        let why: Vec<String> = measured
            .recognition
            .clip_warnings
            .iter()
            .chain(&measured.recognition.speech_warnings)
            .chain(&measured.notes)
            .cloned()
            .collect();
        return Err(if why.is_empty() { "recognition gave no result".into() } else { why.join("; ") });
    }
    let words: Vec<TimedWord> = measured
        .measurements
        .words
        .get(&status.key)
        .map(|ws| ws.iter().map(|w| TimedWord { text: w.text.clone(), start_ms: w.start_ms, end_ms: w.end_ms }).collect())
        .unwrap_or_default();
    Ok(transcript_from_words(&entry.key, language, &words))
}

pub async fn transcribe(args: &TranscribeArgs) -> Result<(), String> {
    let c = &args.common;
    let m = manifest(c)?;
    let public = public_dir(c)?;
    let language = project_recognition_language(&c.project);
    let limits = ctrl_c();
    let list = chosen(&m, &c.ids, |e| e.may_have_speech() && (args.force || e.transcript_freshness() != Freshness::Fresh))?;
    let mut out = Vec::new();
    for e in list {
        if !args.force && e.transcript_freshness() == Freshness::Fresh {
            out.push(json!({"id": e.id, "path": e.path, "state": "current"}));
            continue;
        }
        if !e.may_have_speech() {
            out.push(json!({"id": e.id, "path": e.path, "state": "skipped", "reason": "no sound"}));
            continue;
        }
        let started = Instant::now();
        eprintln!("transcribing {} ...", e.path);
        match transcribe_entry(e, &c.project, &public, &c.ffmpeg, language.as_deref(), &limits).await {
            Ok(t) => {
                let key = e.key.clone();
                let t2 = t.clone();
                update_entry(&c.project, &e.id, |entry| {
                    (entry.key == key).then(|| entry.transcript = Some(t2)).is_some()
                })?;
                out.push(json!({
                    "id": e.id, "path": e.path, "state": "done", "language": t.language, "text": t.text,
                    "segments": t.segments, "seconds": started.elapsed().as_secs_f64(),
                }));
            }
            Err(err) => {
                let unavailable = err.starts_with("whisper unavailable");
                out.push(json!({"id": e.id, "path": e.path, "state": if unavailable { "unavailable" } else { "failed" }, "error": err}));
                if unavailable {
                    break;
                }
            }
        }
        if (limits.cancelled)() {
            break;
        }
    }
    println!("{}", serde_json::to_string_pretty(&json!({"ok": true, "assets": out})).map_err(|e| e.to_string())?);
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// understand

pub async fn understand(args: &UnderstandArgs) -> Result<(), String> {
    let c = &args.common;
    let m = manifest(c)?;
    let ids: Vec<String> = chosen(&m, &c.ids, |e| e.understanding_freshness() != Freshness::Fresh && understand::plan(e).is_ok())?
        .into_iter()
        .map(|e| e.id.clone())
        .collect();
    let (estimate, plans) = understand::estimate(&m.assets, &ids, &args.model)?;
    if args.estimate {
        let out = json!({ "estimate": estimate, "sent": "nothing (estimate only)" });
        println!("{}", serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?);
        return Ok(());
    }
    if plans.is_empty() {
        println!("{}", serde_json::to_string_pretty(&json!({"ok": true, "estimate": estimate, "assets": []})).unwrap());
        return Ok(());
    }
    let helper = LlmHelper::locate(args.llm_python.as_deref())?;
    helper.install_files().map_err(|e| format!("cannot write the helper files: {e}"))?;
    if !vimmer_storyboard::generate::api_key_present() {
        return Err("ANTHROPIC_API_KEY is not set (export it in ~/.zshrc, then open a new shell)".into());
    }
    let public = public_dir(c)?;
    let language = project_language(&c.project).unwrap_or_else(|| "zh".into());
    let work = std::env::temp_dir().join(format!("vimmer-understand-{}", std::process::id()));
    let limits = ctrl_c();
    eprintln!(
        "sending {} file(s), {} image(s) to {} (estimated ${:.4}) ...",
        estimate.items.len(),
        estimate.items.iter().map(|i| i.images).sum::<u32>(),
        args.model,
        estimate.total_usd
    );
    let started = Instant::now();
    let queue = Arc::new(Mutex::new(plans.into_iter().collect::<std::collections::VecDeque<_>>()));
    let results = Arc::new(Mutex::new(Vec::<Value>::new()));
    let project = c.project.clone();
    let entries = m.assets.clone();
    let workers: Vec<_> = (0..MAX_PARALLEL)
        .map(|_| {
            let (queue, results, helper, ffmpeg, project, public, work, model, language, limits, entries, record) = (
                queue.clone(),
                results.clone(),
                helper.clone(),
                c.ffmpeg.clone(),
                project.clone(),
                public.clone(),
                work.clone(),
                args.model.clone(),
                language.clone(),
                limits.clone(),
                entries.clone(),
                args.record.clone(),
            );
            tokio::task::spawn_blocking(move || loop {
                let Some(plan) = queue.lock().unwrap().pop_front() else { break };
                let entry = entries.iter().find(|e| e.id == plan.id).expect("planned from the list");
                if (limits.cancelled)() {
                    results.lock().unwrap().push(json!({"id": plan.id, "state": "cancelled"}));
                    continue;
                }
                let t0 = Instant::now();
                let job = Job {
                    helper: &helper,
                    ffmpeg: &ffmpeg,
                    project: &project,
                    public_dir: &public,
                    work_dir: &work,
                    model: &model,
                    language: &language,
                    limits: &limits,
                    record_dir: record.as_deref(),
                };
                let value = match understand::run_one(&job, entry, &plan, now_ms()) {
                    Ok((u, d)) => {
                        let key = entry.key.clone();
                        let stored = u.clone();
                        let write = update_entry(&project, &entry.id, |e| (e.key == key).then(|| e.understanding = Some(stored)).is_some());
                        json!({
                            "id": entry.id, "path": entry.path, "state": "done", "seconds": t0.elapsed().as_secs_f64(),
                            "understanding": u, "usage": d.usage, "warnings": d.warnings,
                            "written": write.is_ok(), "writeError": write.err(),
                        })
                    }
                    Err(f) => json!({
                        "id": entry.id, "path": entry.path, "state": if f.kind == "cancelled" { "cancelled" } else { "failed" },
                        "error": f.message, "kind": f.kind, "usage": f.usage, "seconds": t0.elapsed().as_secs_f64(),
                    }),
                };
                eprintln!("{} {}", value["state"].as_str().unwrap_or(""), entry.path);
                results.lock().unwrap().push(value);
            })
        })
        .collect();
    for w in workers {
        w.await.map_err(|e| e.to_string())?;
    }
    let _ = std::fs::remove_dir_all(&work);
    let results = std::mem::take(&mut *results.lock().unwrap());
    let usd: f64 = results.iter().filter_map(|r| r["usage"]["cost_usd"].as_f64()).sum();
    let out = json!({
        "ok": true,
        "model": args.model,
        "estimatedUsd": estimate.total_usd,
        "actualUsd": (usd * 1e6).round() / 1e6,
        "seconds": started.elapsed().as_secs_f64(),
        "done": results.iter().filter(|r| r["state"] == "done").count(),
        "failed": results.iter().filter(|r| r["state"] == "failed").count(),
        "assets": results,
        "skipped": estimate.skipped,
    });
    println!("{}", serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?);
    Ok(())
}
