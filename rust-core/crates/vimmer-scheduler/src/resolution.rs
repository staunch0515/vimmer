//! A resolved timeline without a render (`docs/P1-时间解析设计.md` C.1 step 5): what the render
//! does up to and including `resolve`, for everything outside the render that needs the time the
//! render will use (`vimmer resolve`, the desktop command `resolve_timeline`, the dev server's
//! `/__vimmer/resolve`; later the quality check and the editor's preview and ruler). The contract
//! of the JSON it serializes to is `docs/P1-解析接口.md`.
//!
//! [`resolve_without_render`] = prepare → [`measure_and_resolve`]:
//!
//! - prepare: the music pick becomes a library file ([`crate::run::resolve_music`], the render's
//!   function). Files are found the way the render finds them (`cfg.asset_dirs`, a project's file
//!   winning over the public dir's: `localize::find_in_asset_dirs`), but nothing is staged or
//!   rewritten, so the result names files by the paths the timeline uses. Template expansion and
//!   validation are `resolve`'s own stages (1, 3 and 9).
//! - [`measure_and_resolve`]: `measure(mode)` then `vimmer_dsl::resolve`. The render's time stage
//!   (`run.rs` `resolve_time`) calls the same function with `Strict`, so the two cannot drift; the
//!   test `strict_equals_what_the_render_resolves` holds them to the same result on fixtures.
//!
//! Nothing here fails on the timeline's content: problems are [`Problem`]s with a severity
//! (`error` means the render would fail or refuse). [`resolve_without_render`] errs only where a
//! `Strict` measurement does in the render (narration cannot be synthesized) and on cancellation.

use serde::Serialize;
use vimmer_dsl::resolve::{resolve, Measurements, ResolvedTimeline, Severity};
use vimmer_dsl::VideoTimeline;

use crate::measure::{measure, BeatsStatus, MeasureEnv, MeasureMode, MeasureStats, Measured};
use crate::run::SchedulerError;

/// `schema` of the JSON [`Resolution`] serializes to (and of [`failure_json`]).
pub const RESOLVE_SCHEMA: &str = "vimmer-resolve/1";

/// `measure(mode)` then `resolve`: the time of `timeline` as the render decides it. The render's
/// time stage calls this with [`MeasureMode::Strict`] on its prepared (staged) timeline.
pub async fn measure_and_resolve(
    timeline: &VideoTimeline,
    env: &MeasureEnv,
    mode: MeasureMode,
) -> Result<(Measured, ResolvedTimeline), SchedulerError> {
    let measured = measure(timeline, env, mode).await?;
    env.ctx.check()?;
    let resolved = resolve(timeline, &measured.measurements);
    Ok((measured, resolved))
}

/// Where a [`Problem`] comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProblemSource {
    /// Preparing the timeline (the music pick).
    Prepare,
    /// Measuring its media (missing files, beats, replaced voices).
    Measure,
    /// `resolve` (its `issues`, verbatim).
    Resolve,
}

/// One problem of the resolution, with where it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    /// Stable machine code (`docs/P1-解析接口.md` lists them).
    pub code: String,
    pub severity: Severity,
    /// The scene it is about, when it is about one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene: Option<String>,
    /// The layer of that scene, when it is about one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
    /// The file it is about, as the timeline names it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// It rests on an estimate: it may go away (or appear) once measured.
    pub estimated: bool,
    pub message: String,
    pub from: ProblemSource,
}

/// A timeline resolved without rendering, and everything a caller needs to show it. Serializes
/// to the `vimmer-resolve/1` JSON (`docs/P1-解析接口.md`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Resolution {
    pub schema: &'static str,
    /// Always `true` here ([`failure_json`] is the `false` case).
    pub ok: bool,
    pub mode: MeasureMode,
    /// Any problem of severity `error`: the render would fail or refuse.
    pub has_errors: bool,
    /// What `resolve` returned, untouched.
    pub resolved: ResolvedTimeline,
    /// Every problem, in order: prepare, measure, then `resolve`'s issues.
    pub problems: Vec<Problem>,
    /// Where the beats came from, or why there are none.
    pub beats: BeatsStatus,
    /// What `resolve` was given.
    pub measurements: Measurements,
    pub stats: MeasureStats,
}

/// The JSON of a resolution that could not be made: the timeline does not parse, narration
/// cannot be synthesized (`Strict`), or it was cancelled / superseded.
pub fn failure_json(errors: &[String], cancelled: bool) -> serde_json::Value {
    let mut v = serde_json::json!({ "schema": RESOLVE_SCHEMA, "ok": false, "errors": errors });
    if cancelled {
        v["cancelled"] = true.into();
    }
    v
}

/// Resolves `timeline` as a render with `env.cfg` would, without rendering: see the module docs.
/// `env.cfg.asset_dirs` (with `asset_dirs_first`) say where a project's own files are,
/// `env.project_dir` whose `media.json` supplies their lengths.
pub async fn resolve_without_render(
    timeline: &VideoTimeline,
    env: &MeasureEnv,
    mode: MeasureMode,
) -> Result<Resolution, SchedulerError> {
    let mut problems = Vec::new();
    let mut prepared = timeline.clone();

    // Prepare: the music pick, with the render's function and words.
    let (mut notes, mut warnings) = (Vec::new(), Vec::new());
    let picked = crate::run::resolve_music(
        &mut prepared,
        &env.cfg.public_dir,
        &mut notes,
        &mut warnings,
    );
    let prepare = |code: &str, severity, message: String| Problem {
        code: code.into(),
        severity,
        scene: None,
        layer: None,
        path: None,
        estimated: false,
        message,
        from: ProblemSource::Prepare,
    };
    if let Err(e) = picked {
        // The render stops here; the time is still resolved, without music.
        problems.push(prepare("music.pick", Severity::Error, e.to_string()));
    }
    problems.extend(
        warnings
            .into_iter()
            .map(|w| prepare("music.library", Severity::Warning, w)),
    );
    problems.extend(
        notes
            .into_iter()
            .map(|n| prepare("music.picked", Severity::Info, n)),
    );

    let (measured, resolved) = measure_and_resolve(&prepared, env, mode).await?;

    for p in &measured.problems {
        for user in &p.used_by {
            let (scene, layer) = location(user);
            problems.push(Problem {
                code: p.code.into(),
                // The render fails on a file it cannot find or read.
                severity: Severity::Error,
                scene,
                layer,
                path: Some(p.path.clone()),
                estimated: false,
                message: format!("{user}: {}", p.reason),
                from: ProblemSource::Measure,
            });
        }
    }
    if let BeatsStatus::Failed(reason) = &measured.beats {
        problems.push(Problem {
            code: "beats.failed".into(),
            severity: Severity::Error,
            scene: None,
            layer: None,
            path: prepared.music.as_ref().map(|m| m.source_path().to_string()),
            estimated: false,
            message: format!("the music's beats could not be found: {reason}"),
            from: ProblemSource::Measure,
        });
    }
    let measure = |code: &str, severity, message: &String| Problem {
        code: code.into(),
        severity,
        scene: None,
        layer: None,
        path: None,
        estimated: false,
        message: message.clone(),
        from: ProblemSource::Measure,
    };
    problems.extend(
        measured
            .warnings
            .iter()
            .map(|w| measure("measure.warning", Severity::Warning, w)),
    );
    problems.extend(
        measured
            .notes
            .iter()
            .map(|n| measure("measure.note", Severity::Info, n)),
    );
    problems.extend(resolved.issues.iter().map(|i| Problem {
        code: i.code.clone(),
        severity: i.severity,
        scene: i.scene.clone(),
        layer: None,
        path: None,
        estimated: i.estimated,
        message: i.message.clone(),
        from: ProblemSource::Resolve,
    }));

    Ok(Resolution {
        schema: RESOLVE_SCHEMA,
        ok: true,
        mode,
        has_errors: problems.iter().any(|p| p.severity == Severity::Error),
        resolved,
        problems,
        beats: measured.beats,
        measurements: measured.measurements,
        stats: measured.stats,
    })
}

/// Scene and layer of a `FileProblem::used_by` entry (`scene `s1` audio`,
/// `scene `s3` layer `pip``, `music`, `voice-over clip `v1``).
fn location(user: &str) -> (Option<String>, Option<String>) {
    let quoted = |s: &str, after: &str| -> Option<String> {
        let rest = s.split_once(after)?.1;
        let rest = rest.strip_prefix('`')?;
        Some(rest.split_once('`')?.0.to_string())
    };
    if !user.starts_with("scene `") {
        return (None, None);
    }
    (quoted(user, "scene "), quoted(user, " layer "))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::Path;
    use std::sync::Arc;

    use vimmer_dsl::resolve::ResolvedTimeline;

    use super::*;
    use crate::beatsync::parity::{load, FakeProbe, FakeSpeech, Sandbox};
    use crate::control::RenderContext;
    use crate::run::{plan_render_via, TimePath};

    #[test]
    fn used_by_names_its_scene_and_layer() {
        assert_eq!(location("scene `s1` audio"), (Some("s1".into()), None));
        assert_eq!(
            location("scene `s3` layer `pip`"),
            (Some("s3".into()), Some("pip".into()))
        );
        assert_eq!(location("music"), (None, None));
        assert_eq!(location("voice-over clip `vo`"), (None, None));
    }

    /// A real ffmpeg / ffprobe for the clip fixtures, or `None` (the test then skips them).
    fn real_ffmpeg() -> Option<std::path::PathBuf> {
        let path = std::env::var_os("PATH")?;
        std::env::split_paths(&path)
            .map(|d| d.join("ffmpeg"))
            .find(|p| p.is_file() && p.with_file_name("ffprobe").is_file())
    }

    /// The golden fake lengths, else the real probe (sound effects, which the render probes to
    /// duck the music).
    struct Probe(FakeProbe, Option<vimmer_media::FfmpegProbe>);

    impl vimmer_media::AudioProbe for Probe {
        fn duration_ms(&self, path: &Path) -> Result<u64, vimmer_media::MediaError> {
            self.0.duration_ms(path).or_else(|e| match &self.1 {
                Some(real) => real.duration_ms(path),
                None => Err(e),
            })
        }
    }

    fn probe(public: &Path, ffmpeg: &Option<std::path::PathBuf>) -> Arc<Probe> {
        Arc::new(Probe(
            FakeProbe(public.to_path_buf()),
            ffmpeg
                .as_ref()
                .map(|f| vimmer_media::FfmpegProbe { binary: f.clone() }),
        ))
    }

    /// Everything `resolve` decided except the timeline (whose paths the render has staged and
    /// whose template scenes it has expanded before resolving).
    fn time_of(r: &ResolvedTimeline) -> serde_json::Value {
        let mut v = serde_json::to_value(r).unwrap();
        v.as_object_mut().unwrap().remove("timeline");
        v
    }

    /// Item 1 of the step: `Strict` through [`resolve_without_render`] resolves what
    /// `plan_render` resolves (same scenes, frames, drivers, snaps, clip plans, issues,
    /// fingerprint), and the resolved timeline is the one the render continues with.
    #[tokio::test]
    async fn strict_equals_what_the_render_resolves() {
        let ffmpeg = real_ffmpeg();
        for name in [
            "spoken-lines-demo",
            "beats-sfx-demo",
            "brand-templates-demo",
            "video-clips-demo",
            "text-layout-demo",
        ] {
            let clips = name.starts_with("video-") || name.starts_with("beats-");
            if clips && ffmpeg.is_none() {
                eprintln!("{name}: skipped, no ffmpeg/ffprobe on PATH");
                continue;
            }
            let timeline = load(name);
            let render_side = Sandbox::new(&format!("entry-render-{name}"));
            let entry_side = Sandbox::new(&format!("entry-{name}"));
            let mut cfgs = [render_side.cfg.clone(), entry_side.cfg.clone()];
            for cfg in &mut cfgs {
                cfg.word_subtitles.enabled = false;
                if let Some(f) = &ffmpeg {
                    cfg.ffmpeg = f.clone();
                }
            }
            let [render_cfg, entry_cfg] = cfgs;
            let render_cfg = render_cfg.absolutized().unwrap();
            let speech = || Arc::new(FakeSpeech(BTreeMap::new()));
            let plan = plan_render_via(
                timeline.clone(),
                &render_cfg,
                probe(&render_cfg.public_dir, &ffmpeg),
                speech(),
                &RenderContext::silent(),
                TimePath::Resolved,
            )
            .await
            .unwrap_or_else(|e| panic!("{name}: render plan failed: {e}"));
            let rendered = plan.resolved.as_ref().expect("the resolved path");

            let env = MeasureEnv::new(
                entry_cfg.clone(),
                probe(&entry_cfg.public_dir, &ffmpeg),
                speech(),
            );
            let entry = resolve_without_render(&timeline, &env, MeasureMode::Strict)
                .await
                .unwrap();
            assert_eq!(
                time_of(&entry.resolved),
                time_of(rendered),
                "{name}: entry and render resolved differently"
            );
            // The resolved timelines agree but for what staging and the render's own template
            // expansion before `resolve` touch: no project here, so nothing was staged.
            let mut a = serde_json::to_value(&entry.resolved.timeline).unwrap();
            let b = serde_json::to_value(&rendered.timeline).unwrap();
            if name.starts_with("brand-") {
                // The render resolved an expanded timeline: same layers, same lengths.
                assert_eq!(a["scenes"], b["scenes"], "{name}");
                a = b.clone();
            }
            assert_eq!(a, b, "{name}: resolved timelines differ");
            assert!(!entry.has_errors, "{name}: {:?}", entry.problems);
            // Fast after Strict: everything measured, nothing estimated, same time.
            let fast = resolve_without_render(&timeline, &env, MeasureMode::Fast)
                .await
                .unwrap();
            assert_eq!(fast.stats.synthesized, 0, "{name}");
            assert_eq!(time_of(&fast.resolved), time_of(rendered), "{name}: fast");
        }
    }

    #[tokio::test]
    async fn fast_on_a_cold_cache_estimates_and_problems_have_a_place() {
        let sb = Sandbox::new("entry-cold");
        let mut tl = load("spoken-lines-demo");
        tl.scenes[0].audio = Some(vimmer_dsl::AudioMapping {
            source: "assets/nope.wav".into(),
            offset_ms: 0,
        });
        let env = MeasureEnv::new(
            sb.cfg.clone(),
            sb.probe.clone(),
            Arc::new(FakeSpeech(BTreeMap::new())),
        );
        let r = resolve_without_render(&tl, &env, MeasureMode::Fast)
            .await
            .unwrap();
        assert_eq!(r.stats.synthesized, 0);
        assert!(r.resolved.estimated);
        assert!(r.has_errors);
        let missing = r
            .problems
            .iter()
            .find(|p| p.code == "asset.missing")
            .unwrap();
        assert_eq!(missing.scene.as_deref(), Some(tl.scenes[0].id.as_str()));
        assert_eq!(missing.path.as_deref(), Some("assets/nope.wav"));
        assert_eq!(missing.severity, Severity::Error);
        assert!(!Path::new(&sb.cfg.public_dir).join("generated/tts").exists());
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["schema"], RESOLVE_SCHEMA);
        assert_eq!(v["mode"], "fast");
        assert_eq!(v["ok"], true);
    }
}
