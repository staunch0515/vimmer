//! Long synthetic timelines for measuring the pipeline at the length cap (P4, "10 分钟").
//!
//! [`long_timeline`] builds a deterministic timeline of many short scenes that mixes what a real
//! long project has: text scenes, pictures with camera motion, video backgrounds (trimmed and
//! looping clips from `remotion-renderer/public/assets/clips/`), scenes with layers (a panel, a
//! text and an icon), transitions, subtitles on the global clock, narrated scenes, a voice-over
//! track and background music. Every path is one of the repo's public assets, so the result
//! checks, resolves and renders against `remotion-renderer/public` as it is.
//!
//! Nothing large is checked in: tests and tools generate it (`cargo run -p vimmer-dsl --example
//! long_timeline -- --help`).

use serde_json::{json, Value};

use crate::model::VideoTimeline;

/// What to generate. [`LongSpec::ten_minutes`] is the P4 measurement case.
#[derive(Debug, Clone, PartialEq)]
pub struct LongSpec {
    /// Number of scenes (at least 1).
    pub scenes: usize,
    /// Saved length of the whole timeline, split evenly over the scenes (the remainder goes to
    /// the last one). Narration may stretch a narrated scene past its share when resolved.
    pub total_ms: u64,
    /// Subtitle cues, spread evenly over the timeline.
    pub cues: usize,
    /// Every `narrate_every`-th scene (counting from the second) has narration; 0: none.
    pub narrate_every: usize,
    /// Voice-over clips of `assets/voiceover-demo.wav` on the timeline's own track, spread
    /// evenly; 0: no voice-over track.
    pub voiceover_clips: usize,
    /// Background music (`assets/pad-loop.m4a`, looping).
    pub music: bool,
    /// Every `transition_every`-th scene gets a fade in; 0: none.
    pub transition_every: usize,
}

impl LongSpec {
    /// About 10 minutes (585 s saved, room for the narration to stretch), 150 scenes, 300 cues,
    /// a narrated scene in every 10, 10 voice-over clips, music.
    pub fn ten_minutes() -> Self {
        Self {
            scenes: 150,
            total_ms: 585_000,
            cues: 300,
            narrate_every: 10,
            voiceover_clips: 10,
            music: true,
            transition_every: 3,
        }
    }
}

const IMAGES: [&str; 3] = ["assets/sample.png", "assets/design.png", "assets/sample.jpeg"];
const MOTIONS: [&str; 4] = ["zoom_in", "pan_left", "zoom_out", "pan_right"];
/// The voice-over clip's length (assets/voiceover-demo.wav), for spacing the clips.
const VOICEOVER_MS: u64 = 4_000;

/// The kind of scene `i` is: the five kinds take turns.
fn kind(i: usize) -> usize {
    i % 5
}

fn scene(i: usize, ms: u64, spec: &LongSpec) -> Value {
    let id = format!("s{:03}", i + 1);
    let text = format!("Part {} of the long video: a sentence of on-screen text.", i + 1);
    let mut s = json!({
        "id": id, "duration_ms": ms, "text": text, "highlights": [],
        "image": null, "motion": "static", "audio": null,
    });
    match kind(i) {
        1 => {
            s["image"] = json!(IMAGES[i / 5 % IMAGES.len()]);
            s["motion"] = json!(MOTIONS[i / 5 % MOTIONS.len()]);
        }
        2 => {
            s["text"] = Value::Null;
            s["video"] = json!({"src": "assets/clips/counter-6s.mp4", "trim_start_ms": 500,
                                "fit_time": "loop"});
        }
        3 => {
            s["video"] = json!({"src": "assets/clips/gradients-2s.mp4", "fit_time": "loop"});
        }
        4 => {
            s["text"] = Value::Null;
            s["layers"] = json!([
                {"id": "panel", "kind": "shape", "shape": "rect", "x": 0.06, "y": 0.5,
                 "width": 0.56, "height": 0.34, "z": -1, "fill": "#09090bcc", "corner_radius": 0.025,
                 "enter": {"kind": "slide_up", "duration_ms": 400}},
                {"id": "title", "kind": "text", "x": 0.09, "y": 0.56, "width": 0.5,
                 "text": format!("Layer title {}", i + 1), "font_size": 0.06, "weight": 700,
                 "align": "left", "start_ms": 200},
                {"id": "star", "kind": "icon", "src": "assets/icons/star.svg", "color": "#facc15",
                 "x": 0.84, "y": 0.22, "width": 0.09, "height": 0.16, "anchor": "center",
                 "enter": {"kind": "pop", "duration_ms": 400}}
            ]);
        }
        _ => {}
    }
    if i > 0 && spec.narrate_every > 0 && i.is_multiple_of(spec.narrate_every) {
        s["narration"] = json!({"voice": null, "text": format!("Part {}.", i + 1)});
    }
    if i > 0 && spec.transition_every > 0 && i.is_multiple_of(spec.transition_every) {
        s["transition_in"] = json!({"kind": "fade", "duration_ms": 400});
    }
    s
}

/// The timeline `spec` describes, as JSON (the shape of a saved `timeline.json`).
pub fn long_timeline_json(spec: &LongSpec) -> Value {
    let n = spec.scenes.max(1);
    let share = spec.total_ms / n as u64;
    let scenes: Vec<Value> = (0..n)
        .map(|i| {
            let ms = if i + 1 == n { spec.total_ms - share * (n as u64 - 1) } else { share };
            scene(i, ms, spec)
        })
        .collect();
    let cues: Vec<Value> = if spec.cues == 0 {
        Vec::new()
    } else {
        let slot = spec.total_ms / spec.cues as u64;
        (0..spec.cues as u64)
            .map(|c| {
                let start = c * slot;
                json!({"start_ms": start, "end_ms": start + slot.saturating_sub(100).max(1),
                       "text": format!("Subtitle line number {}", c + 1)})
            })
            .collect()
    };
    let mut t = json!({
        "fps": 30, "resolution": {"width": 1920, "height": 1080},
        "scenes": scenes, "subtitles": cues,
        "music": if spec.music {
            json!({"source": "assets/pad-loop.m4a", "volume": 0.3, "fade_in_ms": 500, "fade_out_ms": 1500})
        } else { Value::Null },
    });
    if spec.voiceover_clips > 0 {
        let step = spec.total_ms / spec.voiceover_clips as u64;
        let clips: Vec<Value> = (0..spec.voiceover_clips as u64)
            .map(|k| json!({"id": format!("vo-{}", k + 1), "source": "assets/voiceover-demo.wav",
                            "start_ms": k * step + step.saturating_sub(VOICEOVER_MS) / 2}))
            .collect();
        t["voiceover"] = json!(clips);
    }
    t
}

/// The timeline `spec` describes.
pub fn long_timeline(spec: &LongSpec) -> VideoTimeline {
    serde_json::from_value(long_timeline_json(spec)).expect("the synthetic timeline parses")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{resolve_timeline, validate, Measurements, MAX_DURATION_MS};

    #[test]
    fn ten_minutes_is_valid_and_has_what_was_asked_for() {
        let spec = LongSpec::ten_minutes();
        let t = long_timeline(&spec);
        validate(&t).unwrap();
        assert_eq!(t.scenes.len(), 150);
        assert_eq!(t.subtitles.len(), 300);
        assert_eq!(t.total_duration_ms(), 585_000);
        assert!(t.total_duration_ms() <= MAX_DURATION_MS);
        assert_eq!(t.voiceover.len(), 10);
        assert!(t.music.is_some());
        let videos = t.scenes.iter().filter(|s| s.video.is_some()).count();
        let images = t.scenes.iter().filter(|s| s.image.is_some()).count();
        let layered = t.scenes.iter().filter(|s| !s.layers.is_empty()).count();
        let narrated = t.scenes.iter().filter(|s| s.narration.is_some()).count();
        assert_eq!((videos, images, layered, narrated), (60, 30, 30, 14));
        // Deterministic: the same spec gives the same JSON.
        assert_eq!(long_timeline_json(&spec), long_timeline_json(&spec));
        // Resolves without errors (narration and clips estimated).
        let r = resolve_timeline(&t, &Measurements::default());
        assert!(!r.has_errors(), "{:?}", r.issues.iter().filter(|i| i.severity == crate::Severity::Error).collect::<Vec<_>>());
        assert_eq!(r.scenes.len(), 150);
    }

    #[test]
    fn other_sizes_split_the_length_exactly() {
        let spec = LongSpec { scenes: 7, total_ms: 100_001, cues: 0, narrate_every: 0, voiceover_clips: 0, music: false, transition_every: 0 };
        let t = long_timeline(&spec);
        validate(&t).unwrap();
        assert_eq!(t.total_duration_ms(), 100_001);
        assert!(t.subtitles.is_empty() && t.voiceover.is_empty() && t.music.is_none());
        assert!(t.scenes.iter().all(|s| s.narration.is_none() && s.transition_in.is_none()));
    }
}
