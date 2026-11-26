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
    // The subtitle settings in effect (CLI flags over the timeline's) are written into the
    // timeline `resolve` sees, and the resolved timeline keeps the settings it came with.
    let mut resolved = resolve(
        &crate::recognize::with_subtitle_settings(timeline, env),
        &measured.measurements,
    );
    resolved.timeline.settings = timeline.settings.clone();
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
    /// The speech a render recognizes for subtitles and text pages, and whether its words are
    /// known (`recognized`); the editor's background work recognizes the rest.
    pub speech: Vec<crate::recognize::SpeechStatus>,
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

    // Prepare: files named by id become their current paths (as a render does first). A reference
    // that names no file is an error here, at its scene and layer; its file is not measured.
    let mut id_notes = Vec::new();
    let (by_id, id_errors) =
        crate::localize::resolve_asset_refs(&mut prepared, &env.cfg.asset_dirs, &mut id_notes);
    for e in &id_errors {
        problems.push(Problem {
            code: "asset.id".into(),
            severity: Severity::Error,
            scene: e.site.scene.clone(),
            layer: e.site.layer().map(String::from),
            path: Some(vimmer_dsl::media_ref::asset_ref(&e.id)),
            estimated: false,
            message: e.to_string(),
            from: ProblemSource::Prepare,
        });
    }
    // Paths in problems are given as the timeline names the file.
    let as_named = |path: &str| -> String {
        by_id
            .iter()
            .find(|(_, p)| p == path)
            .map(|(r, _)| r.clone())
            .unwrap_or_else(|| path.to_string())
    };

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
    problems.extend(
        id_notes
            .into_iter()
            .map(|n| prepare("asset.renamed", Severity::Info, n)),
    );

    let (measured, resolved) = measure_and_resolve(&prepared, env, mode).await?;

    for p in &measured.problems {
        if vimmer_dsl::media_ref::asset_id(&p.path).is_some() {
            // Reported above, where the id could not be resolved.
            continue;
        }
        for user in &p.used_by {
            let (scene, layer) = location(user);
            problems.push(Problem {
                code: p.code.into(),
                // The render fails on a file it cannot find or read.
                severity: Severity::Error,
                scene,
                layer,
                path: Some(as_named(&p.path)),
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
            path: prepared.music.as_ref().map(|m| as_named(m.source_path())),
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
    // What speech recognition said (`Strict`): as the render says it, in its words.
    problems.extend(
        measured
            .recognition
            .speech_warnings
            .iter()
            .chain(&measured.recognition.clip_warnings)
            .map(|w| measure("recognize.warning", Severity::Warning, w)),
    );
    problems.extend(
        measured
            .recognition
            .speech_notes
            .iter()
            .map(|n| measure("recognize.note", Severity::Info, n)),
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
        speech: measured.speech,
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

// ---------------------------------------------------------------------------------------------
// What the editor showed vs what the render measures (design B.1 "编辑器看到的 vs 渲染实测的",
// C.4 decision 2; the digest is specified in `docs/P1-解析接口.md` section 7)
// ---------------------------------------------------------------------------------------------

/// `schema` of a [`SeenDigest`].
pub const SEEN_SCHEMA: &str = "vimmer-seen/1";
/// A scene shown as an estimate may change by up to this much without asking…
pub const SCENE_TOLERANCE_MS: u64 = 300;
/// …or by up to this share of its shown length, whichever is more.
pub const SCENE_TOLERANCE_PERCENT: u64 = 10;
/// The whole video may change by up to this much without asking.
pub const TOTAL_TOLERANCE_MS: u64 = 1000;

/// The time the editor showed when the user pressed Render: one entry per scene, compact. Built
/// from a `vimmer-resolve/1` result with [`SeenDigest::of`] (the editor builds the same JSON).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct SeenDigest {
    /// [`SEEN_SCHEMA`].
    pub schema: String,
    /// `resolved.fingerprint` of the resolution shown.
    pub fingerprint: String,
    pub fps: u32,
    pub total_frames: u32,
    /// The beats were not known yet: every cut may still move, so every scene counts as shown
    /// estimated.
    #[serde(default)]
    pub beats_pending: bool,
    pub scenes: Vec<SeenScene>,
    /// The subtitle track shown (step 11): `resolved.subtitles_digest` and
    /// `resolved.subtitles_pending`. Absent in digests of older editors: not compared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitles: Option<SeenSubtitles>,
}

/// The subtitles as shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct SeenSubtitles {
    pub digest: String,
    /// Some speech was still waiting for recognition: its cues were not shown yet.
    #[serde(default)]
    pub pending: bool,
}

/// One scene as shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct SeenScene {
    pub id: String,
    /// `resolved.scenes[i].frames`.
    pub frames: u32,
    /// `resolved.scenes[i].estimated`: shown with "≈".
    pub estimated: bool,
    /// The measurement key of its driver (`driver.key`), when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

impl SeenDigest {
    /// The digest of a resolution (what the editor sends for the resolution it shows).
    pub fn of(resolved: &ResolvedTimeline) -> Self {
        Self {
            schema: SEEN_SCHEMA.into(),
            fingerprint: resolved.fingerprint.clone(),
            fps: resolved.timeline.fps,
            total_frames: resolved.total_frames,
            beats_pending: resolved.beats_pending,
            scenes: resolved
                .scenes
                .iter()
                .map(|s| SeenScene {
                    id: s.id.clone(),
                    frames: s.frames,
                    estimated: s.estimated,
                    key: s.driver.as_ref().map(|d| d.key.clone()),
                })
                .collect(),
            subtitles: Some(SeenSubtitles {
                digest: resolved.subtitles_digest.clone(),
                pending: resolved.subtitles_pending,
            }),
        }
    }

    /// Reads a digest (`vimmer-seen/1`) or a whole `vimmer-resolve/1` result (`vimmer resolve
    /// --json`), whose `resolved` is digested.
    pub fn parse(text: &str) -> Result<Self, String> {
        let v: serde_json::Value =
            serde_json::from_str(text).map_err(|e| format!("not JSON: {e}"))?;
        match v.get("schema").and_then(|s| s.as_str()) {
            Some(SEEN_SCHEMA) => serde_json::from_value(v).map_err(|e| format!("not a {SEEN_SCHEMA} digest: {e}")),
            Some(RESOLVE_SCHEMA) => {
                if v.get("ok") != Some(&serde_json::Value::Bool(true)) {
                    return Err(format!("the {RESOLVE_SCHEMA} result is not `ok`"));
                }
                let resolved: ResolvedTimeline = serde_json::from_value(v["resolved"].clone())
                    .map_err(|e| format!("its `resolved` cannot be read: {e}"))?;
                Ok(Self::of(&resolved))
            }
            other => Err(format!(
                "`schema` is {}, expected {SEEN_SCHEMA} or {RESOLVE_SCHEMA}",
                other.map_or("missing".to_string(), |s| format!("`{s}`"))
            )),
        }
    }
}

/// How far a scene shown as an estimate may move without asking, in frames: 300 ms or 10 % of
/// its shown length, whichever is more (rounded up to whole frames).
pub fn scene_tolerance_frames(seen_frames: u32, fps: u32) -> u32 {
    let fps = u64::from(fps.max(1));
    let absolute = (SCENE_TOLERANCE_MS * fps).div_ceil(1000);
    let relative = (u64::from(seen_frames) * SCENE_TOLERANCE_PERCENT).div_ceil(100);
    absolute.max(relative) as u32
}

/// How far the total may move without asking, in frames (1 s).
pub fn total_tolerance_frames(fps: u32) -> u32 {
    (TOTAL_TOLERANCE_MS * u64::from(fps.max(1))).div_ceil(1000) as u32
}

fn frames_ms(frames: u32, fps: u32) -> u64 {
    u64::from(frames) * 1000 / u64::from(fps.max(1))
}

/// One scene whose length differs from what was shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SceneChange {
    pub id: String,
    pub seen_frames: u32,
    pub frames: u32,
    pub seen_ms: u64,
    pub ms: u64,
    /// It was shown as an estimate (or the beats were pending).
    pub seen_estimated: bool,
}

/// Every scene that differs, and the totals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TimeChanges {
    pub fps: u32,
    pub seen_total_frames: u32,
    pub total_frames: u32,
    pub seen_total_ms: u64,
    pub total_ms: u64,
    pub scenes: Vec<SceneChange>,
    /// The subtitles differ from the ones shown, which were still waiting for recognition: what
    /// the render shows instead (its derived cues).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitles: Option<String>,
}

impl TimeChanges {
    /// One line for the render's notes and the CLI.
    pub fn note(&self) -> String {
        let subtitles = self.subtitles.clone().unwrap_or_default();
        if self.scenes.is_empty() && self.total_frames == self.seen_total_frames {
            return subtitles;
        }
        let time = self.time_note();
        if subtitles.is_empty() {
            time
        } else {
            format!("{time}; {subtitles}")
        }
    }

    fn time_note(&self) -> String {
        let scenes = self
            .scenes
            .iter()
            .map(|c| format!("`{}` {} -> {} ms", c.id, c.seen_ms, c.ms))
            .collect::<Vec<_>>()
            .join(", ");
        let delta = self.total_ms as i64 - self.seen_total_ms as i64;
        format!(
            "{} scene(s) differ from the preview, measured now: {scenes}; total {} -> {} ms ({delta:+} ms)",
            self.scenes.len(),
            self.seen_total_ms,
            self.total_ms
        )
    }
}

/// Why the render did not continue on its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReviewReason {
    /// A scene shown as measured (no "≈") has another length now: its cache changed, the model
    /// changed, a file was replaced.
    MeasuredChanged { scene: String },
    /// A scene shown as an estimate moved more than [`scene_tolerance_frames`].
    BeyondTolerance { scene: String, tolerance_frames: u32 },
    /// The total moved more than [`total_tolerance_frames`].
    TotalBeyondTolerance { delta_frames: i64, tolerance_frames: u32 },
    /// The measured time makes the timeline invalid (over the 600 s cap …).
    Errors { messages: Vec<String> },
    /// The digest is not of this timeline (other scenes, another frame rate).
    ScenesDiffer { detail: String },
    /// The subtitles differ from the ones shown, which were not waiting for recognition (a
    /// recognition cache lost, another model, a file replaced).
    SubtitlesChanged,
}

/// The render stopped before rendering: the measured time needs the user's look.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TimeReview {
    pub changes: TimeChanges,
    pub reasons: Vec<ReviewReason>,
}

impl std::fmt::Display for TimeReview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let why = self
            .reasons
            .iter()
            .map(|r| match r {
                ReviewReason::MeasuredChanged { scene } => {
                    format!("scene `{scene}` was shown as measured and changed")
                }
                ReviewReason::BeyondTolerance { scene, tolerance_frames } => format!(
                    "scene `{scene}` moved more than the {tolerance_frames}-frame tolerance"
                ),
                ReviewReason::TotalBeyondTolerance { delta_frames, tolerance_frames } => format!(
                    "the total moved {delta_frames:+} frames (tolerance {tolerance_frames})"
                ),
                ReviewReason::Errors { messages } => {
                    format!("the measured time is invalid: {}", messages.join("; "))
                }
                ReviewReason::ScenesDiffer { detail } => {
                    format!("the expected time is of another timeline: {detail}")
                }
                ReviewReason::SubtitlesChanged => {
                    "the subtitles differ from the ones shown".to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("; ");
        write!(
            f,
            "the time measured for the render differs from the time shown ({why}); nothing was rendered. {}",
            self.changes.note()
        )
    }
}

/// What the render does with what was shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SeenVerdict {
    /// Every scene has the frames shown.
    Same,
    /// Only scenes shown as estimates changed, each within its tolerance and the total within
    /// 1 s, and the time is valid: render, then say what changed.
    Adjusted(TimeChanges),
    /// Stop before rendering and show the changes.
    NeedsReview(TimeReview),
}

/// Compares the time shown with the time measured now (design B.1's table).
pub fn compare_seen(seen: &SeenDigest, now: &ResolvedTimeline) -> SeenVerdict {
    let fps = now.timeline.fps;
    let mut changes = TimeChanges {
        fps,
        seen_total_frames: seen.total_frames,
        total_frames: now.total_frames,
        seen_total_ms: frames_ms(seen.total_frames, seen.fps),
        total_ms: frames_ms(now.total_frames, fps),
        scenes: Vec::new(),
        subtitles: None,
    };
    let ids = |v: Vec<&str>| v.join(", ");
    let differ = if seen.fps != fps {
        Some(format!("{} fps, the timeline has {fps}", seen.fps))
    } else if seen.scenes.len() != now.scenes.len()
        || seen.scenes.iter().zip(&now.scenes).any(|(a, b)| a.id != b.id)
    {
        Some(format!(
            "scenes {} were shown, the timeline has {}",
            ids(seen.scenes.iter().map(|s| s.id.as_str()).collect()),
            ids(now.scenes.iter().map(|s| s.id.as_str()).collect())
        ))
    } else {
        None
    };
    if let Some(detail) = differ {
        return SeenVerdict::NeedsReview(TimeReview {
            changes,
            reasons: vec![ReviewReason::ScenesDiffer { detail }],
        });
    }
    let mut reasons = Vec::new();
    for (s, n) in seen.scenes.iter().zip(&now.scenes) {
        if s.frames == n.frames {
            continue;
        }
        let estimated = s.estimated || seen.beats_pending;
        changes.scenes.push(SceneChange {
            id: n.id.clone(),
            seen_frames: s.frames,
            frames: n.frames,
            seen_ms: frames_ms(s.frames, fps),
            ms: frames_ms(n.frames, fps),
            seen_estimated: estimated,
        });
        if !estimated {
            reasons.push(ReviewReason::MeasuredChanged { scene: n.id.clone() });
            continue;
        }
        let tolerance = scene_tolerance_frames(s.frames, fps);
        if s.frames.abs_diff(n.frames) > tolerance {
            reasons.push(ReviewReason::BeyondTolerance {
                scene: n.id.clone(),
                tolerance_frames: tolerance,
            });
        }
    }
    // Subtitles (step 11): cues shown as waiting may appear (as estimated scenes may move); a
    // track shown complete must not change.
    if let Some(shown) = &seen.subtitles {
        if shown.digest != now.subtitles_digest {
            if shown.pending {
                let derived = now
                    .timeline
                    .subtitles
                    .iter()
                    .filter(|c| c.auto.is_some())
                    .count();
                changes.subtitles = Some(format!(
                    "subtitles were recognized for the render: {derived} derived cue(s), not shown before"
                ));
            } else {
                reasons.push(ReviewReason::SubtitlesChanged);
            }
        }
    }
    if changes.scenes.is_empty()
        && seen.total_frames == now.total_frames
        && changes.subtitles.is_none()
        && reasons.is_empty()
    {
        return SeenVerdict::Same;
    }
    let delta = i64::from(now.total_frames) - i64::from(seen.total_frames);
    let total_tolerance = total_tolerance_frames(fps);
    let time_same = changes.scenes.is_empty() && delta == 0;
    if delta.unsigned_abs() > u64::from(total_tolerance) {
        reasons.push(ReviewReason::TotalBeyondTolerance {
            delta_frames: delta,
            tolerance_frames: total_tolerance,
        });
    }
    // The time changed, so its validity may have: what is invalid now (measured, not estimated)
    // was not necessarily shown. Same time means the same problems, so only checked here.
    let errors: Vec<String> = now
        .issues
        .iter()
        .filter(|i| i.severity == Severity::Error && !i.estimated)
        .map(|i| i.message.clone())
        .collect();
    if !errors.is_empty() && !time_same {
        reasons.push(ReviewReason::Errors { messages: errors });
    }
    if reasons.is_empty() {
        SeenVerdict::Adjusted(changes)
    } else {
        SeenVerdict::NeedsReview(TimeReview { changes, reasons })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::Path;
    use std::sync::Arc;

    use vimmer_dsl::resolve::ResolvedTimeline;

    use super::*;
    use crate::test_fakes::{load, FakeProbe, FakeSpeech, Sandbox};
    use crate::control::RenderContext;
    use crate::run::plan_render;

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
            let plan = plan_render(
                timeline.clone(),
                &render_cfg,
                probe(&render_cfg.public_dir, &ffmpeg),
                speech(),
                &RenderContext::silent(),
            )
            .await
            .unwrap_or_else(|e| panic!("{name}: render plan failed: {e}"));
            let rendered = &plan.resolved;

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

/// What the editor showed vs what the render measures (step 8): the comparison alone, then
/// through the render's own plan with fake speech whose lengths differ from the estimate, and
/// the pre-mix length check.
#[cfg(test)]
mod seen_tests {
    use std::collections::BTreeMap;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    use vimmer_dsl::resolve::{resolve, Measure, Measurements};
    use vimmer_media::{AudioProbe, MediaError};

    use super::*;
    use crate::test_fakes::{FakeProbe, FakeSpeech, Sandbox};
    use crate::control::RenderContext;
    use crate::run::{plan_render, SchedulerError};

    fn timeline(c_ms: u64) -> VideoTimeline {
        serde_json::from_value(serde_json::json!({
            "fps": 30, "resolution": {"width": 1920, "height": 1080},
            "scenes": [
                {"id": "a", "duration_ms": 1000, "text": "First line", "narration": {"voice": "Samantha"}},
                {"id": "b", "duration_ms": 10000, "text": "Second line", "narration": {"voice": "Samantha"}},
                {"id": "c", "duration_ms": c_ms, "text": "Silent"}
            ]
        }))
        .unwrap()
    }

    /// Speech lengths for `a` and `b`, estimated or measured.
    fn speech(a: u64, b: u64, estimated: bool) -> Measurements {
        let mut m = Measurements::default();
        for (id, ms) in [("a", a), ("b", b)] {
            m.speech.insert(
                id.into(),
                Measure { ms, estimated, key: format!("say:Samantha:{id}"), source: None },
            );
        }
        m
    }

    fn reasons(v: &SeenVerdict) -> Vec<ReviewReason> {
        match v {
            SeenVerdict::NeedsReview(r) => r.reasons.clone(),
            other => panic!("expected a review, got {other:?}"),
        }
    }

    #[test]
    fn the_tolerance_is_300_ms_or_10_percent_and_1_s_in_total() {
        assert_eq!(scene_tolerance_frames(69, 30), 9, "300 ms = 9 frames beats 10 % of 69");
        assert_eq!(scene_tolerance_frames(300, 30), 30, "10 % of a 10 s scene");
        assert_eq!(scene_tolerance_frames(10, 25), 8, "300 ms at 25 fps, rounded up");
        assert_eq!(total_tolerance_frames(30), 30);
        assert_eq!(total_tolerance_frames(24), 24);
    }

    #[test]
    fn estimates_within_tolerance_go_on_and_say_what_changed() {
        let t = timeline(2000);
        // `a`: 2000 ms estimated -> 2300 ms scene (69 frames); measured 2200 -> 75 frames (+6).
        let seen = SeenDigest::of(&resolve(&t, &speech(2000, 1000, true)));
        assert_eq!(seen.scenes[0], SeenScene { id: "a".into(), frames: 69, estimated: true, key: Some("say:Samantha:a".into()) });
        assert_eq!(seen.scenes[2].key, None);
        let now = resolve(&t, &speech(2200, 1000, false));
        let SeenVerdict::Adjusted(changes) = compare_seen(&seen, &now) else { panic!("not adjusted") };
        assert_eq!(changes.scenes.len(), 1);
        let c = &changes.scenes[0];
        assert_eq!((c.id.as_str(), c.seen_frames, c.frames, c.seen_ms, c.ms), ("a", 69, 75, 2300, 2500));
        assert!(c.seen_estimated);
        assert_eq!((changes.seen_total_frames, changes.total_frames), (429, 435));
        assert_eq!(
            changes.note(),
            "1 scene(s) differ from the preview, measured now: `a` 2300 -> 2500 ms; total 14300 -> 14500 ms (+200 ms)"
        );
        // Same time (estimates that happened to be right): nothing to say.
        assert_eq!(compare_seen(&seen, &resolve(&t, &speech(2000, 1000, false))), SeenVerdict::Same);
        // The digest survives JSON, and a whole `vimmer-resolve/1` result digests the same.
        let text = serde_json::to_string(&seen).unwrap();
        assert_eq!(SeenDigest::parse(&text).unwrap(), seen);
        let whole = serde_json::json!({"schema": RESOLVE_SCHEMA, "ok": true, "resolved": resolve(&t, &speech(2000, 1000, true))});
        assert_eq!(SeenDigest::parse(&whole.to_string()).unwrap(), seen);
        assert!(SeenDigest::parse(r#"{"schema":"other"}"#).unwrap_err().contains("expected vimmer-seen/1"));
    }

    #[test]
    fn beyond_tolerance_a_measured_change_or_new_errors_need_review() {
        let t = timeline(2000);
        let seen = SeenDigest::of(&resolve(&t, &speech(2000, 1000, true)));
        // `a` +30 frames: more than its 9-frame tolerance (the total, +30, is still within 1 s).
        let v = compare_seen(&seen, &resolve(&t, &speech(3000, 1000, false)));
        assert_eq!(reasons(&v), vec![ReviewReason::BeyondTolerance { scene: "a".into(), tolerance_frames: 9 }]);
        let SeenVerdict::NeedsReview(review) = &v else { unreachable!() };
        assert!(review.to_string().contains("scene `a` moved more than the 9-frame tolerance"), "{review}");
        assert!(review.to_string().contains("nothing was rendered"), "{review}");

        // Shown as measured: any change stops, however small.
        let measured = SeenDigest::of(&resolve(&t, &speech(2000, 1000, false)));
        assert!(!measured.scenes[0].estimated);
        let v = compare_seen(&measured, &resolve(&t, &speech(2100, 1000, false)));
        assert_eq!(reasons(&v), vec![ReviewReason::MeasuredChanged { scene: "a".into() }]);
        // …unless the beats were pending: every cut could still move.
        let mut pending = measured.clone();
        pending.beats_pending = true;
        assert!(matches!(compare_seen(&pending, &resolve(&t, &speech(2100, 1000, false))), SeenVerdict::Adjusted(_)));

        // Each scene within its tolerance, the total beyond 1 s: `b` (10 s, 30 frames of
        // tolerance) +27 frames and `a` +6.
        let v = compare_seen(&seen, &resolve(&t, &speech(2200, 10_600, false)));
        assert_eq!(reasons(&v), vec![ReviewReason::TotalBeyondTolerance { delta_frames: 33, tolerance_frames: 30 }]);

        // Within tolerance, but the measured time is over the 600 s cap.
        let long = timeline(587_000);
        let seen = SeenDigest::of(&resolve(&long, &speech(2600, 1000, true)));
        let v = compare_seen(&seen, &resolve(&long, &speech(2900, 1000, false)));
        let r = reasons(&v);
        assert_eq!(r.len(), 1, "{r:?}");
        assert!(matches!(&r[0], ReviewReason::Errors { messages } if messages.iter().any(|m| m.contains("maximum is 600000 ms"))), "{r:?}");

        // A digest of another timeline.
        let mut other = SeenDigest::of(&resolve(&t, &speech(2000, 1000, true)));
        other.scenes.pop();
        assert!(matches!(reasons(&compare_seen(&other, &resolve(&t, &speech(2000, 1000, false))))[..], [ReviewReason::ScenesDiffer { .. }]));
    }

    // ---- Through the render's plan, with fake speech ----------------------------------------

    /// Two narrated `say` scenes, 1 s each, so each lasts its speech + 300 ms.
    fn narrated() -> VideoTimeline {
        serde_json::from_value(serde_json::json!({
            "fps": 30, "resolution": {"width": 1920, "height": 1080},
            "scenes": [
                {"id": "a", "duration_ms": 1000, "text": "The first narrated line of this test", "narration": {"voice": "Samantha"}},
                {"id": "b", "duration_ms": 1000, "text": "And the second one, a little longer than that", "narration": {"voice": "Samantha"}}
            ]
        }))
        .unwrap()
    }

    fn sandbox(tag: &str) -> Sandbox {
        let mut sb = Sandbox::new(&format!("seen-{tag}"));
        sb.cfg.word_subtitles.enabled = false;
        sb.cfg = sb.cfg.clone().absolutized().unwrap();
        sb
    }

    /// What the editor shows before anything is synthesized (`Fast`: estimates).
    async fn shown(sb: &Sandbox, tl: &VideoTimeline) -> (SeenDigest, BTreeMap<String, u64>) {
        let env = MeasureEnv::new(sb.cfg.clone(), sb.probe.clone(), Arc::new(FakeSpeech(BTreeMap::new())));
        let r = resolve_without_render(tl, &env, MeasureMode::Fast).await.unwrap();
        assert!(r.resolved.scenes.iter().all(|s| s.estimated));
        let estimates = r.measurements.speech.iter().map(|(id, m)| (id.clone(), m.ms)).collect();
        (SeenDigest::of(&r.resolved), estimates)
    }

    /// Fake speech: each scene's text spoken in its estimate + `delta` ms.
    fn speaking(tl: &VideoTimeline, estimates: &BTreeMap<String, u64>, delta: i64) -> Arc<FakeSpeech> {
        Arc::new(FakeSpeech(
            tl.scenes.iter().map(|s| (s.text.clone().unwrap(), (estimates[&s.id] as i64 + delta) as u64)).collect(),
        ))
    }

    async fn planned(sb: &Sandbox, tl: &VideoTimeline, seen: Option<SeenDigest>, speech: Arc<FakeSpeech>) -> Result<crate::run::RenderPlan, SchedulerError> {
        let mut cfg = sb.cfg.clone();
        cfg.seen = seen;
        plan_render(tl.clone(), &cfg, sb.probe.clone(), speech, &RenderContext::silent()).await
    }

    #[tokio::test]
    async fn the_render_goes_on_within_tolerance_and_reports() {
        let sb = sandbox("within");
        let tl = narrated();
        let (seen, estimates) = shown(&sb, &tl).await;
        // Each scene's speech 100 ms longer than estimated: +3 frames each, +6 in total.
        let plan = planned(&sb, &tl, Some(seen.clone()), speaking(&tl, &estimates, 100)).await.unwrap();
        let changes = plan.time_changes.expect("the changes are reported");
        assert_eq!(changes.scenes.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert!(changes.scenes.iter().all(|c| c.seen_estimated && c.frames == c.seen_frames + 3), "{changes:?}");
        assert_eq!(changes.total_frames, seen.total_frames + 6);
        assert!(!plan.chunks.is_empty(), "rendered as planned");
        // Without a digest (the CLI without --expect) nothing is compared.
        assert_eq!(planned(&sb, &tl, None, speaking(&tl, &estimates, 100)).await.unwrap().time_changes, None);
    }

    #[tokio::test]
    async fn the_render_stops_before_rendering_beyond_tolerance() {
        let sb = sandbox("beyond");
        let tl = narrated();
        let (seen, estimates) = shown(&sb, &tl).await;
        let err = planned(&sb, &tl, Some(seen), speaking(&tl, &estimates, 2000)).await.unwrap_err();
        let SchedulerError::NeedsReview(review) = err else { panic!("{err}") };
        assert!(review.reasons.iter().any(|r| matches!(r, ReviewReason::BeyondTolerance { scene, .. } if scene == "a")), "{review:?}");
        assert!(review.reasons.iter().any(|r| matches!(r, ReviewReason::TotalBeyondTolerance { .. })), "{review:?}");
        // Nothing past the time stage ran (no images, no chunks); the narration is in the cache,
        // so the editor's next `Fast` resolution shows the measured time.
        assert!(!sb.cfg.work_dir.join("chunks").exists());
        let env = MeasureEnv::new(sb.cfg.clone(), sb.probe.clone(), Arc::new(FakeSpeech(BTreeMap::new())));
        let fast = resolve_without_render(&tl, &env, MeasureMode::Fast).await.unwrap();
        assert_eq!(fast.stats.synthesized, 0);
        assert!(fast.resolved.scenes.iter().all(|s| !s.estimated));
        let accepted = SeenDigest::of(&fast.resolved);
        assert!(review.changes.scenes.iter().zip(&accepted.scenes).all(|(c, s)| c.frames == s.frames));
        // "按新的时长渲染": the render with the new digest goes through, nothing changed.
        let plan = planned(&sb, &tl, Some(accepted), speaking(&tl, &estimates, 2000)).await.unwrap();
        assert_eq!(plan.time_changes, None);
    }

    #[tokio::test]
    async fn a_scene_shown_as_measured_that_changes_stops() {
        let sb = sandbox("measured");
        let tl = narrated();
        let (_, estimates) = shown(&sb, &tl).await;
        // Synthesized (by the background, or 试听): the editor shows it measured.
        planned(&sb, &tl, None, speaking(&tl, &estimates, 0)).await.unwrap();
        let env = MeasureEnv::new(sb.cfg.clone(), sb.probe.clone(), Arc::new(FakeSpeech(BTreeMap::new())));
        let fast = resolve_without_render(&tl, &env, MeasureMode::Fast).await.unwrap();
        let seen = SeenDigest::of(&fast.resolved);
        assert!(seen.scenes.iter().all(|s| !s.estimated));
        // The cached clip of `b` goes away (cache cleared, model changed) and is made again 60 ms
        // longer: 2 frames, well within an estimate's tolerance, but `b` was shown as measured.
        let tts = sb.cfg.public_dir.join("generated/tts");
        for f in std::fs::read_dir(&tts).unwrap().flatten() {
            if f.file_name().to_string_lossy().starts_with("b-") {
                std::fs::remove_file(f.path()).unwrap();
            }
        }
        let mut longer = estimates.clone();
        *longer.get_mut("b").unwrap() += 60;
        let err = planned(&sb, &tl, Some(seen), speaking(&tl, &longer, 0)).await.unwrap_err();
        let SchedulerError::NeedsReview(review) = err else { panic!("{err}") };
        assert_eq!(review.reasons, vec![ReviewReason::MeasuredChanged { scene: "b".into() }]);
        assert_eq!(review.changes.scenes.len(), 1);
    }

    /// The files background synthesis watches are the ones `Fast` measures, with the same keys.
    #[tokio::test]
    async fn narration_files_name_what_fast_measures() {
        let sb = sandbox("files");
        let tl = narrated();
        let env = MeasureEnv::new(sb.cfg.clone(), sb.probe.clone(), Arc::new(FakeSpeech(BTreeMap::new())));
        let (files, why) = crate::measure::narration_files(&tl, &env);
        assert_eq!(why, None);
        assert_eq!(files.iter().map(|f| f.scene.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert!(files.iter().all(|f| !f.cached && f.public_rel.is_some()));
        let fast = resolve_without_render(&tl, &env, MeasureMode::Fast).await.unwrap();
        for f in &files {
            assert_eq!(fast.measurements.speech[&f.scene].key, f.key);
        }
        planned(&sb, &tl, None, Arc::new(FakeSpeech(BTreeMap::new()))).await.unwrap();
        let fast = resolve_without_render(&tl, &env, MeasureMode::Fast).await.unwrap();
        let (files, _) = crate::measure::narration_files(&tl, &env);
        for f in &files {
            assert!(f.cached);
            assert_eq!(fast.measurements.speech[&f.scene].source, f.public_rel);
        }
        // Kokoro needed and not installed: those scenes cannot be synthesized here.
        let mut cfg = sb.cfg.clone();
        cfg.tts.engine = Some(vimmer_media::TtsEngine::Kokoro);
        cfg.tts.kokoro_python = Some("/nonexistent/python".into());
        let mut tl = tl;
        tl.scenes[1].narration.as_mut().unwrap().voice = None;
        let env = MeasureEnv::new(cfg, sb.probe.clone(), Arc::new(FakeSpeech(BTreeMap::new())));
        let (files, why) = crate::measure::narration_files(&tl, &env);
        assert!(files[0].public_rel.is_some(), "a names a `say` voice");
        assert_eq!(files[1].public_rel, None);
        assert!(why.unwrap().contains("Kokoro could not be located"));
    }

    // ---- The pre-mix length check (design B.1, third check) ---------------------------------

    /// The golden probe, but once `drift` is set every narration clip is `extra` ms longer:
    /// a file that changed between the time stage and the mix.
    struct ShiftingProbe {
        inner: FakeProbe,
        drift: AtomicBool,
        extra: u64,
    }

    impl AudioProbe for ShiftingProbe {
        fn duration_ms(&self, path: &Path) -> Result<u64, MediaError> {
            let ms = self.inner.duration_ms(path)?;
            let narration = path.to_string_lossy().contains("generated/tts/");
            Ok(if narration && self.drift.load(Ordering::SeqCst) { ms + self.extra } else { ms })
        }
    }

    #[test]
    fn mixed_lengths_must_be_the_measured_ones_within_a_frame() {
        let measured: BTreeMap<String, u64> = [("generated/tts/a.wav".to_string(), 2000), ("assets/v.wav".to_string(), 1500)].into();
        let public = Path::new("/p");
        let ok = |probed: &[(&str, u64)]| {
            let probed: Vec<(String, u64)> = probed.iter().map(|(p, ms)| (p.to_string(), *ms)).collect();
            crate::run::check_mix_lengths(&probed, &measured, 30, public)
        };
        ok(&[("generated/tts/a.wav", 2033), ("assets/v.wav", 1467)]).unwrap();
        ok(&[("assets/not-measured.wav", 9)]).unwrap();
        let err = ok(&[("assets/v.wav", 1500), ("generated/tts/a.wav", 2034)]).unwrap_err();
        assert!(matches!(&err, SchedulerError::AudioDrift { path, measured_ms: 2000, probed_ms: 2034 } if path == "/p/generated/tts/a.wav"), "{err}");
        assert_eq!(
            err.to_string(),
            "audio file `/p/generated/tts/a.wav` is 2034 ms long now, but it measured 2000 ms when the render resolved its time; it changed during the render (render again)"
        );
    }

    #[tokio::test]
    async fn a_narration_file_that_changes_before_the_mix_fails_naming_it() {
        // Within a frame (20 ms at 30 fps) the render goes on; 100 ms longer fails, naming it.
        for (extra, fails) in [(20, false), (100, true)] {
            let sb = sandbox(&format!("drift-{extra}"));
            let tl = narrated();
            let shifting = Arc::new(ShiftingProbe { inner: FakeProbe(sb.cfg.public_dir.clone()), drift: AtomicBool::new(false), extra });
            // The render's `measure` probes each of the two new clips once (the sandbox's length
            // index is empty); from the third narration probe on (the mix's) they read longer.
            let probe = Arc::new(CountingProbe { inner: shifting, calls: Default::default(), flip_after: 2 });
            let planned = plan_render(tl.clone(), &sb.cfg, probe, Arc::new(FakeSpeech(BTreeMap::new())), &RenderContext::silent()).await;
            match (fails, planned) {
                (false, Ok(_)) => {}
                (true, Err(SchedulerError::AudioDrift { path, measured_ms, probed_ms })) => {
                    assert!(path.contains("generated/tts/a-"), "{path}");
                    assert_eq!(probed_ms, measured_ms + 100);
                }
                (_, other) => panic!("extra {extra}: {:?}", other.map(|_| ())),
            }
        }
    }

    /// Counts narration probes and sets the inner probe drifting once `flip_after` were made
    /// (the render's `measure` probes each of the two clips once; the mix probes them again).
    struct CountingProbe {
        inner: Arc<ShiftingProbe>,
        calls: std::sync::atomic::AtomicUsize,
        flip_after: usize,
    }

    impl AudioProbe for CountingProbe {
        fn duration_ms(&self, path: &Path) -> Result<u64, MediaError> {
            if path.to_string_lossy().contains("generated/tts/") {
                let n = self.calls.fetch_add(1, Ordering::SeqCst);
                if n == self.flip_after {
                    self.inner.drift.store(true, Ordering::SeqCst);
                }
            }
            self.inner.duration_ms(path)
        }
    }
}
