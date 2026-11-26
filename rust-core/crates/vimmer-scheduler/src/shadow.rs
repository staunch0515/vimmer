//! Shadow mode of "time is resolved once" (`docs/P1-时间解析设计.md` C.2 item 2).
//!
//! Since step 4b the render decides time with `measure(Strict)` + `resolve` (`run.rs`
//! `TimePath::Resolved`), and its own guard is `run.rs` `check_no_time_drift`. This module now
//! serves the old path only (`VIMMER_RESOLVE=off`, kept until step 12): the tests run every fixture
//! down the old path with this comparison on and require both agreement here and the same plan as
//! the resolved path. On the old path the render takes `narrate_scenes` → `apply_beat_sync` →
//! word subtitles → `add_text_pages` → `preprocess_videos`, and afterwards [`run`] measures the
//! same prepared timeline with
//! `measure(Strict)` and resolves it with `vimmer_dsl::resolve::resolve`, then compares, item by
//! item, what both decided:
//!
//! | item | old path, taken at | resolve |
//! |------|--------------------|---------|
//! | scene `duration_ms`, frames, start frame, total frames | after `apply_beat_sync` | `scenes[i].ms`, `frames`, `start_frame`, `total_frames` |
//! | scene `audio` (narration attached) | after `apply_beat_sync` | `timeline.scenes[i].audio` |
//! | user subtitles (moved by beat sync) | after `apply_beat_sync`, before word subtitles | `timeline.subtitles` |
//! | beat sync: each cut, the summary note, the off-beat / unclear warnings | `SnapReport` and the warnings of `apply_beat_sync` | `scenes[i].snapped`, issues `beat_sync.*` |
//! | narration warnings (voice replaced, scene extended) | the warnings of `narrate_scenes` | `Measured::warnings`, then issues `scene.extended` |
//! | `text_pages` | after `add_text_pages` | `timeline.scenes[i].text_pages` |
//! | clip plans | each `ClipPlan` of `preprocess_videos` (not the rewritten clips) | `scenes[i].clip`, `layer_clips` |
//! | trim-past-the-end warnings | the warnings of `plan_clip` | issues `clip.trim_past_end` |
//!
//! Since step 11 `measure` recognizes the speech itself (`crate::recognize`), but pages are compared
//! like for like: `resolve` is given, over `measure`'s words, exactly the words the old path
//! obtained in this run (the word-subtitle stage's `PageWords`, made relative to their narration
//! file again). Subtitles are compared as beat sync left the user's cues; derived cues and word
//! timing come later on the old path.
//!
//! Every difference becomes one line starting with [`MISMATCH`], naming the scene (or cut, cue,
//! clip) and the field with the old and the new value. The lines go to the render's notes, last;
//! they never fail a render. Tests treat any line as a failure.
//!
//! Order and cost: the comparison runs after the old path, so `measure(Strict)` finds every
//! narration file and the beat analysis in the caches the old path just filled: nothing is
//! synthesized or detected twice. It costs one probe per narration file (then remembered in
//! `generated/tts/lengths.json`), one per scene audio, voice-over and music file, one `ffprobe` per
//! distinct clip file, and reading the music file once for the beat cache key.
//!
//! `VIMMER_RESOLVE_SHADOW=off` (or `0`, `false`, `no`) switches it off on the old path.

use std::sync::Arc;

use vimmer_dsl::resolve::{resolve, ClipFit, ResolvedTimeline, Severity, Word};
use vimmer_dsl::{SnapReport, TextPage, VideoTimeline};
use vimmer_media::{AudioProbe, Speech};

use crate::control::RenderContext;
use crate::measure::{measure, BeatsStatus, MeasureEnv, MeasureMode, MeasureStats, Measured};
use crate::run::{SchedulerConfig, SchedulerError};
use crate::video::PlannedClip;
use crate::wordsubs::PageWords;

/// The environment variable that switches the shadow comparison off.
pub const SHADOW_ENV: &str = "VIMMER_RESOLVE_SHADOW";

/// Every mismatch line starts with this.
pub const MISMATCH: &str = "resolve mismatch:";

/// Whether the shadow comparison runs, given the value of [`SHADOW_ENV`]: on unless it says
/// `off`, `0`, `false` or `no`.
pub fn shadow_on(value: Option<&str>) -> bool {
    !matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("off" | "0" | "false" | "no")
    )
}

/// [`shadow_on`] for this process's environment.
pub fn enabled() -> bool {
    shadow_on(std::env::var(SHADOW_ENV).ok().as_deref())
}

/// The outcome of one shadow comparison.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShadowReport {
    /// One line per difference, each starting with [`MISMATCH`]. Empty: `resolve` agrees.
    pub mismatches: Vec<String>,
    /// What `measure(Strict)` did (synthesized must be 0: the old path filled the caches).
    pub stats: MeasureStats,
    pub compared: Compared,
}

/// How much was compared (so a test can tell "agrees" from "compared nothing").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Compared {
    pub scenes: usize,
    pub cuts: usize,
    pub subtitles: usize,
    pub paged_scenes: usize,
    pub clips: usize,
    /// Scenes whose text pages were given recognized words.
    pub worded_scenes: usize,
    /// Warnings of the beat sync stage (off-beat cuts, unclear beats).
    pub beat_warnings: usize,
}

/// What the old path decided, taken at the points the module docs name.
#[derive(Debug, Clone)]
pub(crate) struct OldPath {
    /// After `stage_assets` and `resolve_music`, before narration: what `measure` and `resolve`
    /// start from.
    pub prepared: VideoTimeline,
    pub narrate_warnings: Vec<String>,
    /// After `apply_beat_sync`.
    pub after_beats: VideoTimeline,
    pub beat_report: Option<SnapReport>,
    pub beat_warnings: Vec<String>,
    /// The words the word-subtitle stage handed to text paging.
    pub page_words: PageWords,
    /// Each scene's `text_pages` after `add_text_pages`.
    pub text_pages: Vec<Vec<TextPage>>,
    pub clips: Vec<PlannedClip>,
}

impl OldPath {
    pub fn new(prepared: VideoTimeline) -> Self {
        Self {
            after_beats: prepared.clone(),
            prepared,
            narrate_warnings: Vec::new(),
            beat_report: None,
            beat_warnings: Vec::new(),
            page_words: PageWords::new(),
            text_pages: Vec::new(),
            clips: Vec::new(),
        }
    }
}

/// The message a render fails with when the beats could not be had: today `apply_beat_sync`
/// returns the detection's `MediaError`, whose text `measure` keeps in `BeatsStatus::Failed`.
/// `None` for every other status. The resolved path (`run.rs` `resolve_time`) fails the render with
/// it (`SchedulerError::Measure`).
pub fn beats_failure(status: &BeatsStatus) -> Option<&str> {
    match status {
        BeatsStatus::Failed(reason) => Some(reason),
        _ => None,
    }
}

/// Measures and resolves `old.prepared` and compares the result with `old`. Only cancellation
/// is an error; anything else that goes wrong is a mismatch line.
pub(crate) async fn run(
    old: &OldPath,
    cfg: &SchedulerConfig,
    probe: Arc<dyn AudioProbe>,
    speech: Arc<dyn Speech>,
    ctx: &RenderContext,
) -> Result<ShadowReport, SchedulerError> {
    let env = MeasureEnv {
        cfg: cfg.clone(),
        probe,
        speech,
        // The render's cancel, but no progress: the old path already reported its stages.
        ctx: RenderContext {
            cancel: ctx.cancel.clone(),
            progress: Arc::new(|_| {}),
        },
        project_dir: None,
        memo: Arc::default(),
        recognize_speech: false,
    };
    let mut out = ShadowReport::default();
    let measured = match measure(&old.prepared, &env, MeasureMode::Strict).await {
        Ok(m) => m,
        Err(SchedulerError::Cancelled) => return Err(SchedulerError::Cancelled),
        Err(e) => {
            out.mismatches.push(format!(
                "{MISMATCH} measure: failed where the render did not: {e}"
            ));
            return Ok(out);
        }
    };
    ctx.check()?;
    out.stats = measured.stats;
    let mut m = measured.measurements.clone();
    // The page words of the old path stand in for the narration's (since step 11 `measure`
    // recognizes them too; they agree, but the comparison is of time, not of recognition).
    m.words.extend(words_of(old, &mut out.mismatches));
    out.compared.worded_scenes = old.page_words.len();
    // A bug in `resolve` or in the comparison must not fail the render either.
    let compared = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let resolved = resolve(
            &crate::recognize::with_subtitle_settings(&old.prepared, &env),
            &m,
        );
        let mut report = ShadowReport::default();
        compare(old, &measured, &resolved, &mut report);
        report
    }));
    match compared {
        Ok(report) => {
            out.mismatches.extend(report.mismatches);
            out.compared = Compared {
                worded_scenes: out.compared.worded_scenes,
                ..report.compared
            };
        }
        Err(panic) => {
            let what = panic
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_default();
            out.mismatches.push(format!(
                "{MISMATCH} resolve or the comparison panicked: {what}"
            ));
        }
    }
    Ok(out)
}

/// The old path's page words (video time, by scene) as `Measurements::words` (relative to the
/// narration file, by its path): minus the clip start, `wordsubs.rs` `narration_clips`.
fn words_of(
    old: &OldPath,
    mismatches: &mut Vec<String>,
) -> std::collections::BTreeMap<String, Vec<Word>> {
    let tl = &old.after_beats;
    let fps = u64::from(tl.fps);
    let starts = tl.scene_start_frames();
    let mut out = std::collections::BTreeMap::new();
    let mut scenes: Vec<&usize> = old.page_words.keys().collect();
    scenes.sort();
    for &i in scenes {
        let words = &old.page_words[&i];
        let Some(scene) = tl.scenes.get(i) else {
            mismatches.push(format!("{MISMATCH} page words: no scene {i}"));
            continue;
        };
        let Some(audio) = &scene.audio else {
            mismatches.push(format!(
                "{MISMATCH} scene `{}` page words: the scene has no audio",
                scene.id
            ));
            continue;
        };
        let at = (u64::from(starts[i]) * 1000 + fps / 2) / fps + audio.offset_ms;
        let mut list = Vec::with_capacity(words.len());
        for (text, start, end) in words {
            match (start.checked_sub(at), end.checked_sub(at)) {
                (Some(start_ms), Some(end_ms)) => list.push(Word {
                    text: text.clone(),
                    start_ms,
                    end_ms,
                    joined: false,
                }),
                _ => mismatches.push(format!(
                    "{MISMATCH} scene `{}` page words: `{text}` at {start} ms is before its clip starts ({at} ms)",
                    scene.id
                )),
            }
        }
        out.insert(audio.source.clone(), list);
    }
    out
}

/// Pushes a line when `old != new`.
fn check<T: std::fmt::Debug + PartialEq>(
    out: &mut Vec<String>,
    place: &str,
    field: &str,
    old: T,
    new: T,
) {
    if old != new {
        out.push(format!(
            "{MISMATCH} {place} {field}: old {old:?}, new {new:?}"
        ));
    }
}

/// Codes `resolve` may only give when something was not measured: `Strict` measures everything
/// the old path used, so each one is a mismatch.
const UNMEASURED: &[&str] = &["speech.missing", "measure.missing", "beat_sync.pending"];

fn compare(old: &OldPath, measured: &Measured, r: &ResolvedTimeline, report: &mut ShadowReport) {
    let out = &mut report.mismatches;
    let fps = old.after_beats.fps;

    // What `measure` could not do, where the old path did it.
    for p in &measured.problems {
        out.push(format!(
            "{MISMATCH} measure: {} `{}` ({}): {}",
            p.code,
            p.path,
            p.used_by.join(", "),
            p.reason
        ));
    }
    if let Some(reason) = beats_failure(&measured.beats) {
        out.push(format!(
            "{MISMATCH} beats: measure failed where the render did not: {reason}"
        ));
    }
    // Errors stop a render; the old one did not stop. Unmeasured inputs cannot happen in Strict.
    for issue in &r.issues {
        if issue.severity == Severity::Error || UNMEASURED.contains(&issue.code.as_str()) {
            out.push(format!(
                "{MISMATCH} issue {}{}: {}",
                issue.code,
                issue
                    .scene
                    .as_ref()
                    .map(|s| format!(" (scene `{s}`)"))
                    .unwrap_or_default(),
                issue.message
            ));
        }
    }
    let messages = |code: &str| -> Vec<String> {
        r.issues
            .iter()
            .filter(|i| i.code == code)
            .map(|i| i.message.clone())
            .collect()
    };

    // Narration: the warnings of `narrate_scenes`, in its order (synthesis, then the stretches).
    let mut narrate = measured.warnings.clone();
    narrate.extend(messages("scene.extended"));
    check(
        out,
        "narration",
        "warnings",
        &old.narrate_warnings,
        &narrate,
    );

    // Scenes after beat sync.
    let a = &old.after_beats;
    let old_ids: Vec<&str> = a.scenes.iter().map(|s| s.id.as_str()).collect();
    let new_ids: Vec<&str> = r.scenes.iter().map(|s| s.id.as_str()).collect();
    if old_ids != new_ids || r.timeline.scenes.len() != r.scenes.len() {
        out.push(format!(
            "{MISMATCH} timeline scenes: old {old_ids:?}, new {new_ids:?}"
        ));
        return;
    }
    let starts = a.scene_start_frames();
    for (i, (s, rs)) in a.scenes.iter().zip(&r.scenes).enumerate() {
        let place = format!("scene `{}`", s.id);
        check(out, &place, "duration_ms", s.duration_ms, rs.ms);
        check(out, &place, "frames", s.duration_frames(fps), rs.frames);
        check(out, &place, "start_frame", starts[i], rs.start_frame);
        check(out, &place, "audio", &s.audio, &r.timeline.scenes[i].audio);
    }
    check(
        out,
        "timeline",
        "total_frames",
        a.total_frames(),
        r.total_frames,
    );
    report.compared.scenes = a.scenes.len();

    // User subtitles, moved by beat sync. Since step 11 `resolve` also derives cues and times
    // words (the old path does that after this point): only the user's cues are compared, as
    // beat sync left them (without the words either side gave them since).
    let plain = |c: &vimmer_dsl::SubtitleCue| vimmer_dsl::SubtitleCue {
        words: Vec::new(),
        ..c.clone()
    };
    let os: Vec<_> = a.subtitles.iter().map(plain).collect();
    let ns: Vec<_> = r
        .timeline
        .subtitles
        .iter()
        .filter(|c| c.auto.is_none())
        .map(plain)
        .collect();
    check(out, "subtitles", "count", os.len(), ns.len());
    for (k, (o, n)) in os.iter().zip(&ns).enumerate() {
        let place = format!("subtitle {}", k + 1);
        check(out, &place, "start_ms", o.start_ms, n.start_ms);
        check(out, &place, "end_ms", o.end_ms, n.end_ms);
        check(out, &place, "text", &o.text, &n.text);
        if (o.start_ms, o.end_ms, &o.text) == (n.start_ms, n.end_ms, &n.text) {
            check(out, &place, "cue", o, n);
        }
    }
    report.compared.subtitles = os.len();

    // Beat sync: every cut, the summary note and the warnings.
    let cuts = old
        .beat_report
        .as_ref()
        .map(|rep| rep.cuts.as_slice())
        .unwrap_or(&[]);
    let mut seen = vec![false; r.scenes.len()];
    for cut in cuts {
        let place = format!("cut into scene `{}`", cut.scene_id);
        let Some(snap) = r.scenes.get(cut.scene).and_then(|s| s.snapped.as_ref()) else {
            out.push(format!(
                "{MISMATCH} {place}: old snapped it, new has no record"
            ));
            continue;
        };
        seen[cut.scene] = true;
        check(out, &place, "from_frame", cut.from_frame, snap.from_frame);
        check(out, &place, "to_frame", cut.to_frame, snap.to_frame);
        check(
            out,
            &place,
            "beat_ms",
            cut.beat_ms.map(f64::to_bits),
            snap.beat_ms.map(f64::to_bits),
        );
        check(out, &place, "reason", &cut.reason, &snap.reason);
    }
    for (i, rs) in r.scenes.iter().enumerate() {
        if rs.snapped.is_some() && !seen[i] {
            out.push(format!(
                "{MISMATCH} cut into scene `{}`: old did not snap, new has a record",
                rs.id
            ));
        }
    }
    report.compared.cuts = cuts.len();
    check(
        out,
        "beat sync",
        "summary",
        old.beat_report.as_ref().map(|rep| rep.summary(fps)),
        messages("beat_sync.summary").into_iter().next(),
    );
    let mut beat = messages("beat_sync.unclear");
    beat.extend(messages("beat_sync.off_beat"));
    check(out, "beat sync", "warnings", &old.beat_warnings, &beat);
    report.compared.beat_warnings = old.beat_warnings.len();

    // Text pages.
    for (i, s) in r.timeline.scenes.iter().enumerate() {
        let empty = Vec::new();
        let o = old.text_pages.get(i).unwrap_or(&empty);
        let n = &s.text_pages;
        if o.is_empty() && n.is_empty() {
            continue;
        }
        report.compared.paged_scenes += 1;
        let place = format!("scene `{}` text_pages", s.id);
        if o.len() != n.len() {
            out.push(format!(
                "{MISMATCH} {place}: old {} page(s) at {:?}, new {} page(s) at {:?}",
                o.len(),
                o.iter().map(|p| p.start_ms).collect::<Vec<_>>(),
                n.len(),
                n.iter().map(|p| p.start_ms).collect::<Vec<_>>()
            ));
            continue;
        }
        for (k, (op, np)) in o.iter().zip(n).enumerate() {
            let place = format!("{place} page {}", k + 1);
            check(out, &place, "start_ms", op.start_ms, np.start_ms);
            check(out, &place, "text", &op.text, &np.text);
        }
    }

    // Clip plans: each `ClipPlan` against its `ClipFit`.
    let fits: usize = r
        .scenes
        .iter()
        .map(|s| usize::from(s.clip.is_some()) + s.layer_clips.len())
        .sum();
    check(out, "clips", "count", old.clips.len(), fits);
    for c in &old.clips {
        let scene = &r.scenes[c.scene];
        let place = match &c.layer {
            None => format!("scene `{}` video", scene.id),
            Some(l) => format!("scene `{}` layer `{l}`", scene.id),
        };
        let fit: Option<&ClipFit> = match &c.layer {
            None => scene.clip.as_ref(),
            Some(l) => scene
                .layer_clips
                .iter()
                .find(|f| f.layer.as_deref() == Some(l.as_str())),
        };
        let Some(f) = fit else {
            out.push(format!(
                "{MISMATCH} {place}: old planned it, new has no plan"
            ));
            continue;
        };
        let p = &c.plan;
        check(out, &place, "src", c.src.as_str(), f.src.as_str());
        check(out, &place, "from_frame", c.from, f.from_frame);
        check(out, &place, "to_frame", c.to, f.to_frame);
        check(out, &place, "span_frames", p.span, f.span_frames);
        check(
            out,
            &place,
            "trim_start_ms",
            p.job.trim_start_ms,
            f.trim_start_ms,
        );
        check(out, &place, "source_ms", p.job.source_ms, f.source_ms);
        check(
            out,
            &place,
            "speed",
            p.job.speed.to_bits(),
            f.speed.to_bits(),
        );
        check(out, &place, "play_frames", p.job.frames, f.play_frames);
        check(
            out,
            &place,
            "hold_frames",
            p.span - p.job.frames,
            f.hold_frames,
        );
        check(out, &place, "fit_time", p.normalized.fit_time, f.fit_time);
        check(
            out,
            &place,
            "trim_end_ms",
            p.normalized.trim_end_ms.unwrap_or(0),
            f.trim_end_ms,
        );
        check(out, &place, "heard", c.heard, f.heard);
    }
    report.compared.clips = old.clips.len();
    let old_trim: Vec<String> = old
        .clips
        .iter()
        .flat_map(|c| c.warnings.iter())
        .filter(|w| w.contains(": trim_end_ms ("))
        .cloned()
        .collect();
    check(
        out,
        "clips",
        "trim warnings",
        &old_trim,
        &messages("clip.trim_past_end"),
    );
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use vimmer_dsl::resolve::{ClipFacts, Measure, Measurements};
    use vimmer_dsl::{clip_plan::normalized_clip, Resolution};
    use vimmer_media::ClipJob;

    use super::*;
    use crate::video::ClipPlan;

    #[test]
    fn the_switch_is_on_unless_it_says_off() {
        assert!(shadow_on(None));
        assert!(shadow_on(Some("1")));
        assert!(shadow_on(Some("on")));
        assert!(shadow_on(Some("")));
        for off in ["off", "0", "false", "no", " OFF ", "No"] {
            assert!(!shadow_on(Some(off)), "{off}");
        }
    }

    /// `b` (2 s, a background clip) then `a` (narrated, stretched from 1 s), one subtitle.
    fn timeline() -> VideoTimeline {
        serde_json::from_value(serde_json::json!({
            "fps": 30, "resolution": {"width": 1920, "height": 1080},
            "subtitles": [{"start_ms": 2100, "end_ms": 2900, "text": "Hello there"}],
            "scenes": [
                {"id": "b", "duration_ms": 2000, "text": "Clip", "video": {"src": "c.mp4", "speed": 1.5}},
                {"id": "a", "duration_ms": 1000, "text": "Hello there", "narration": {}}
            ]
        }))
        .unwrap()
    }

    fn measurements() -> Measurements {
        let mut m = Measurements::default();
        m.speech.insert(
            "a".into(),
            Measure {
                ms: 1_500,
                estimated: false,
                key: "say:Samantha:0".into(),
                source: Some("generated/tts/a.wav".into()),
            },
        );
        m.clips.insert(
            "c.mp4".into(),
            ClipFacts {
                duration_ms: 6_000,
                has_audio: false,
            },
        );
        m
    }

    /// What the old path would have recorded, read off `resolve`'s own result: compares clean.
    fn agreeing(tl: &VideoTimeline, r: &ResolvedTimeline) -> OldPath {
        let mut old = OldPath::new(tl.clone());
        old.narrate_warnings = r
            .issues
            .iter()
            .filter(|i| i.code == "scene.extended")
            .map(|i| i.message.clone())
            .collect();
        old.after_beats = r.timeline.clone();
        old.text_pages = r
            .timeline
            .scenes
            .iter()
            .map(|s| s.text_pages.clone())
            .collect();
        let fit = r.scenes[0].clip.clone().unwrap();
        let clip = tl.scenes[0].video.clone().unwrap();
        let mut normalized = normalized_clip(&clip, fit.play_frames, tl.fps);
        normalized.src = "generated/videos/x.mp4".into();
        old.clips.push(PlannedClip {
            scene: 0,
            layer: None,
            src: fit.src.clone(),
            from: fit.from_frame,
            to: fit.to_frame,
            plan: ClipPlan {
                job: ClipJob {
                    src: "c.mp4".into(),
                    trim_start_ms: fit.trim_start_ms,
                    source_ms: fit.source_ms,
                    speed: fit.speed,
                    fps: tl.fps,
                    frames: fit.play_frames,
                    source_size: Resolution {
                        width: 640,
                        height: 360,
                    },
                    target: tl.resolution,
                    fit: clip.fit,
                    tone_map: None,
                },
                normalized,
                span: fit.span_frames,
            },
            heard: false,
            warnings: Vec::new(),
        });
        old
    }

    fn mismatches(old: &OldPath, measured: &Measured, r: &ResolvedTimeline) -> Vec<String> {
        let mut report = ShadowReport::default();
        compare(old, measured, r, &mut report);
        assert!(report.mismatches.iter().all(|m| m.starts_with(MISMATCH)));
        report.mismatches
    }

    #[test]
    fn every_difference_is_a_line_naming_the_place_and_both_values() {
        let tl = timeline();
        let r = resolve(&tl, &measurements());
        assert_eq!(r.scenes[1].ms, 1_800);
        let base = agreeing(&tl, &r);
        let measured = Measured::default();
        assert_eq!(mismatches(&base, &measured, &r), Vec::<String>::new());

        let has = |lines: &[String], want: &str| {
            assert!(
                lines.iter().any(|l| l.starts_with(want)),
                "no line starting with `{want}` in {lines:#?}"
            );
        };

        let mut old = base.clone();
        old.after_beats.scenes[1].duration_ms = 1_000;
        let lines = mismatches(&old, &measured, &r);
        has(
            &lines,
            "resolve mismatch: scene `a` duration_ms: old 1000, new 1800",
        );
        has(&lines, "resolve mismatch: scene `a` frames: old 30, new 54");
        has(
            &lines,
            "resolve mismatch: timeline total_frames: old 90, new 114",
        );

        let mut old = base.clone();
        old.after_beats.scenes[0].duration_ms = 2_100;
        let lines = mismatches(&old, &measured, &r);
        has(
            &lines,
            "resolve mismatch: scene `a` start_frame: old 63, new 60",
        );

        let mut old = base.clone();
        old.after_beats.scenes[1].audio = None;
        has(
            &mismatches(&old, &measured, &r),
            "resolve mismatch: scene `a` audio: old None",
        );

        let mut old = base.clone();
        old.after_beats.subtitles[0].end_ms = 2_950;
        has(
            &mismatches(&old, &measured, &r),
            "resolve mismatch: subtitle 1 end_ms: old 2950, new 2900",
        );

        let mut old = base.clone();
        old.narrate_warnings.clear();
        has(
            &mismatches(&old, &measured, &r),
            "resolve mismatch: narration warnings: old []",
        );

        let mut old = base.clone();
        old.clips[0].plan.job.speed = 1.0;
        old.clips[0].plan.span += 1;
        let lines = mismatches(&old, &measured, &r);
        has(&lines, "resolve mismatch: scene `b` video speed:");
        has(
            &lines,
            "resolve mismatch: scene `b` video span_frames: old 61, new 60",
        );

        let mut old = base.clone();
        old.clips.clear();
        has(
            &mismatches(&old, &measured, &r),
            "resolve mismatch: clips count: old 0, new 1",
        );

        let mut old = base.clone();
        old.text_pages[1] = vec![TextPage {
            text: "Hello there".into(),
            start_ms: 0,
        }];
        has(
            &mismatches(&old, &measured, &r),
            "resolve mismatch: scene `a` text_pages: old 1 page(s) at [0], new 0 page(s)",
        );

        let mut old = base.clone();
        old.beat_warnings = vec!["the cut into scene `a` stayed".into()];
        has(
            &mismatches(&old, &measured, &r),
            "resolve mismatch: beat sync warnings:",
        );

        // Measured beats that failed, and files measure could not find, where the render could.
        let failed = Measured {
            beats: BeatsStatus::Failed("no beats here".into()),
            ..Measured::default()
        };
        assert_eq!(beats_failure(&failed.beats), Some("no beats here"));
        assert_eq!(beats_failure(&BeatsStatus::Cached), None);
        has(
            &mismatches(&base, &failed, &r),
            "resolve mismatch: beats: measure failed where the render did not: no beats here",
        );

        // An input `resolve` was not given: the narration is not measured.
        let r2 = resolve(&tl, &Measurements::default());
        let lines = mismatches(&base, &measured, &r2);
        has(&lines, "resolve mismatch: issue speech.missing (scene `a`)");
        has(
            &lines,
            "resolve mismatch: issue measure.missing (scene `b`)",
        );
    }

    #[test]
    fn page_words_go_back_to_their_narration_file() {
        let tl = timeline();
        let r = resolve(&tl, &measurements());
        let mut old = agreeing(&tl, &r);
        // `a` starts at frame 60 = 2000 ms: the old path's words are in video time.
        old.page_words.insert(
            1,
            vec![
                ("Hello".into(), 2_100, 2_400),
                ("there".into(), 2_400, 2_900),
            ],
        );
        let mut lines = Vec::new();
        let words = words_of(&old, &mut lines);
        assert!(lines.is_empty(), "{lines:?}");
        let want = BTreeMap::from([(
            "generated/tts/a.wav".to_string(),
            vec![
                Word {
                    text: "Hello".into(),
                    start_ms: 100,
                    end_ms: 400,
                    joined: false,
                },
                Word {
                    text: "there".into(),
                    start_ms: 400,
                    end_ms: 900,
                    joined: false,
                },
            ],
        )]);
        assert_eq!(words, want);

        old.page_words
            .insert(1, vec![("early".into(), 1_900, 2_100)]);
        old.page_words.insert(0, vec![("clip".into(), 0, 100)]);
        let words = words_of(&old, &mut lines);
        assert_eq!(words["generated/tts/a.wav"], vec![]);
        assert_eq!(
            lines,
            vec![
                "resolve mismatch: scene `b` page words: the scene has no audio".to_string(),
                "resolve mismatch: scene `a` page words: `early` at 1900 ms is before its clip starts (2000 ms)".to_string(),
            ]
        );
    }
}
