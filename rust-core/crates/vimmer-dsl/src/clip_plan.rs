//! Clip planning, the pure part: which frames every video clip of a timeline covers, and how its
//! source fills them (trim resolved against the file length, `stretch` fitted, a clip longer than
//! its time cut). `resolve` plans every clip with it; the scheduler adds the ffmpeg job (sizes,
//! tone mapping) and the encoding.

use crate::layer::{clip_frames, FitTime, LayerContent, VideoClip};
use crate::model::{Resolution, VideoTimeline};

/// `ms` in frames, rounded to the nearest (`(ms * fps + 500) / 1000`): the one frame rounding of
/// the Rust side (scene lengths, layer times, cues, audio offsets). The same rounding as
/// `msToFrames` in `remotion-renderer/src/layout.ts` and `layerFrames` in
/// `remotion-renderer/src/motion/layers.ts`.
pub fn ms_to_frames(ms: u64, fps: u32) -> u64 {
    (ms * u64::from(fps) + 500) / 1000
}

/// `frames` in ms, rounded to the nearest: the inverse of [`ms_to_frames`] wherever a frame is
/// written back as ms.
pub fn frames_to_ms(frames: u64, fps: u32) -> u64 {
    (frames * 1000 + u64::from(fps) / 2) / u64::from(fps)
}

/// One clip of the timeline: where it is and the frames it covers in its scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipOccurrence {
    pub scene: usize,
    /// `None` for the scene background.
    pub layer: Option<usize>,
    /// First and end (exclusive) frame of the clip's time in its scene.
    pub from: u64,
    pub to: u64,
    /// The box the clip is shown in, px.
    pub target: Resolution,
}

/// Every clip of the timeline, in order: per scene its background, then its video layers.
pub fn clip_occurrences(timeline: &VideoTimeline) -> Vec<ClipOccurrence> {
    let fps = timeline.fps;
    let frame = timeline.resolution;
    let px = |fraction: f32, of: u32| ((f64::from(fraction) * f64::from(of)).round() as u32).max(1);
    let mut out = Vec::new();
    for (si, scene) in timeline.scenes.iter().enumerate() {
        let scene_frames = u64::from(scene.duration_frames(fps));
        if scene.video.is_some() {
            out.push(ClipOccurrence {
                scene: si,
                layer: None,
                from: 0,
                to: scene_frames,
                target: frame,
            });
        }
        for (li, layer) in scene.layers.iter().enumerate() {
            if matches!(layer.content, LayerContent::Video(_)) {
                // Same rounding as `layerFrames` in remotion-renderer/src/motion/layers.ts.
                let from = ms_to_frames(layer.start_ms, fps);
                let to = layer
                    .end_ms
                    .map_or(scene_frames, |e| ms_to_frames(e, fps).min(scene_frames));
                // The layer's box; a video layer always has a height (validation), the frame's
                // height stands in otherwise.
                let target = Resolution {
                    width: px(layer.width, frame.width),
                    height: layer.height.map_or(frame.height, |h| px(h, frame.height)),
                };
                out.push(ClipOccurrence {
                    scene: si,
                    layer: Some(li),
                    from,
                    to,
                    target,
                });
            }
        }
    }
    out
}

/// The clip of an occurrence.
pub fn occurrence_clip<'a>(timeline: &'a VideoTimeline, o: &ClipOccurrence) -> &'a VideoClip {
    let scene = &timeline.scenes[o.scene];
    match o.layer {
        None => scene.video.as_ref().expect("scene video"),
        Some(li) => match &scene.layers[li].content {
            LayerContent::Video(v) => v,
            _ => unreachable!("occurrence of a non-video layer"),
        },
    }
}

/// How an occurrence is named in messages: "scene `a` video", "scene `a` layer `pip`".
pub fn describe_occurrence(timeline: &VideoTimeline, o: &ClipOccurrence) -> String {
    let scene = &timeline.scenes[o.scene];
    match o.layer {
        None => format!("scene `{}` video", scene.id),
        Some(li) => format!("scene `{}` layer `{}`", scene.id, scene.layers[li].id),
    }
}

/// How a clip's source fills its time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipTiming {
    /// Frames of the clip's scene or layer time (at least 1).
    pub span: u64,
    pub trim_start_ms: u64,
    /// Source ms played: from `trim_start_ms` to the trim end, cut at the end of the file.
    pub source_ms: u64,
    /// Playback speed: the clip's own, or for `stretch` whatever fits the source into the span.
    pub speed: f64,
    /// Frames of the clip itself (never more than `span`); the rest is held or looped.
    pub frames: u64,
    /// `trim_end_ms` was past the end of the file (that value); the clip ends with the file.
    pub trim_end_past_file: Option<u64>,
}

/// Plans one clip against its file length: resolves the trim, fits `stretch`, cuts a clip longer
/// than its time (it would never be shown). `span` is the frames of its scene or layer time.
/// `Err` is a message for the user (a trim start at or after the end of the file).
pub fn plan_clip_timing(
    clip: &VideoClip,
    file_ms: u64,
    span: u64,
    fps: u32,
) -> Result<ClipTiming, String> {
    let span = span.max(1);
    if clip.trim_start_ms >= file_ms {
        return Err(format!(
            "trim_start_ms ({}) is at or after the end of the file ({file_ms} ms)",
            clip.trim_start_ms
        ));
    }
    let (end, past) = match clip.trim_end_ms {
        Some(e) if e > file_ms => (file_ms, Some(e)),
        Some(e) => (e, None),
        None => (file_ms, None),
    };
    let source_ms = end - clip.trim_start_ms;
    let span_ms = span as f64 * 1000.0 / f64::from(fps);
    let (speed, frames) = match clip.fit_time {
        FitTime::Stretch => (source_ms as f64 / span_ms, span),
        _ => {
            let speed = f64::from(clip.speed);
            (speed, clip_frames(source_ms, speed, fps).min(span))
        }
    };
    Ok(ClipTiming {
        span,
        trim_start_ms: clip.trim_start_ms,
        source_ms,
        speed,
        frames,
        trim_end_past_file: past,
    })
}

/// The warning for [`ClipTiming::trim_end_past_file`] (the render log's words).
pub fn trim_past_file_warning(
    what: &str,
    clip: &VideoClip,
    trim_end_ms: u64,
    file_ms: u64,
) -> String {
    format!(
        "{what}: trim_end_ms ({trim_end_ms}) is past the end of `{}` ({file_ms} ms); the clip ends with the file",
        clip.src
    )
}

/// The trivial clip the renderer gets for a normalized file `frames` long (`src` left empty for
/// the caller): `trim 0..its length`, speed 1, `stretch` held as `freeze`.
pub fn normalized_clip(clip: &VideoClip, frames: u64, fps: u32) -> VideoClip {
    VideoClip {
        src: String::new(),
        trim_start_ms: 0,
        trim_end_ms: Some(frames_to_ms(frames, fps)),
        speed: 1.0,
        // A stretched clip is now exactly as long as its time, so holding is the same thing.
        fit_time: match clip.fit_time {
            FitTime::Stretch => FitTime::Freeze,
            f => f,
        },
        fit: clip.fit,
        volume: clip.volume,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trim_speed_stretch_and_cut() {
        let mut clip = VideoClip::new("c.mp4");
        clip.trim_start_ms = 500;
        clip.speed = 2.0;
        // 6 s file from 0.5 s at 2x: 5.5 s -> 82.5 frames -> 83 (inside a 90-frame scene).
        let t = plan_clip_timing(&clip, 6_000, 90, 30).unwrap();
        assert_eq!((t.source_ms, t.frames, t.span), (5_500, 83, 90));
        assert_eq!(
            normalized_clip(&clip, t.frames, 30).trim_end_ms,
            Some(2_767)
        );
        // Longer than the scene: cut to it.
        assert_eq!(plan_clip_timing(&clip, 20_000, 90, 30).unwrap().frames, 90);

        let mut s = VideoClip::new("c.mp4");
        s.fit_time = FitTime::Stretch;
        s.trim_end_ms = Some(9_000);
        let t = plan_clip_timing(&s, 4_000, 60, 30).unwrap();
        assert_eq!(t.frames, 60);
        assert!((t.speed - 2.0).abs() < 1e-9);
        assert_eq!(t.trim_end_past_file, Some(9_000));
        assert_eq!(normalized_clip(&s, 60, 30).fit_time, FitTime::Freeze);
        s.trim_start_ms = 4_000;
        assert!(plan_clip_timing(&s, 4_000, 60, 30)
            .unwrap_err()
            .contains("at or after the end"));
        // A zero span counts as one frame.
        assert_eq!(plan_clip_timing(&clip, 6_000, 0, 30).unwrap().span, 1);
    }
}
