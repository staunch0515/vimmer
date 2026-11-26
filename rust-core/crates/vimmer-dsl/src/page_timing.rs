//! Text page timing (文字分页时间), the pure part: which clock each paged scene text follows and
//! when its pages start, from the final scene lengths, the narration clip lengths and the
//! narration's aligned words. Moved here from `vimmer-scheduler/src/pages.rs`
//! (`resolve_text_pages`) so that `resolve` and the render share one rule; the scheduler still
//! probes the clip lengths and recognizes the words.
//!
//! * A scene whose synthesized narration speaks its own text: each page from just before its
//!   first word is spoken (the aligned words), else by characters over the narration clip.
//! * Any other scene (no narration, its own audio, or a spoken line that differs from the text):
//!   by characters over the scene, at least `MIN_PAGE_MS` per page when the scene is long enough.
//!
//! Scenes without paging (or whose text fits one page) get no pages and render exactly as before.

use std::collections::HashMap;

use crate::beatsync::TTS_DIR_PREFIX;
use crate::model::{Scene, VideoTimeline};
use crate::text_layout::{timed_pages, PageClock};

/// Aligned words of the narration of paged scenes, by scene index: (word text, start and end in
/// ms from the video start). The scheduler's `wordsubs::PageWords` is this type.
pub type PageWords = HashMap<usize, Vec<(String, u64, u64)>>;

/// How a scene's pages are timed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageTiming {
    Words,
    Clip,
    Scene,
}

impl PageTiming {
    /// How the render log names it.
    pub fn label(self) -> &'static str {
        match self {
            PageTiming::Words => "on the narration's words",
            PageTiming::Clip => "by length over the narration",
            PageTiming::Scene => "by length over the scene",
        }
    }
}

/// The synthesized narration of a scene that speaks its own text: (clip path, offset ms).
pub fn own_narration(scene: &Scene) -> Option<(&str, u64)> {
    let audio = scene.audio.as_ref()?;
    if scene.narration.is_none() || !audio.source.starts_with(TTS_DIR_PREFIX) {
        return None;
    }
    (scene.spoken_text() == scene.text.as_deref())
        .then_some((audio.source.as_str(), audio.offset_ms))
}

/// One paged scene, as timed by [`time_text_pages`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PagedScene {
    pub scene: usize,
    pub timing: PageTiming,
    /// The render log's note ("scene `a`: text in 3 pages, changing … (at 0, … ms)").
    pub note: String,
}

/// Sets `text_pages` on every scene (cleared where there is no paging). `narration` holds, by
/// scene index, the narration clip that speaks the scene's own text: (offset ms, clip ms).
/// `page_words` the aligned words of those clips, in video time. Returns the paged scenes.
pub fn time_text_pages(
    timeline: &mut VideoTimeline,
    page_words: &PageWords,
    narration: &HashMap<usize, (u64, u64)>,
) -> Vec<PagedScene> {
    let fps = u64::from(timeline.fps);
    let starts = timeline.scene_start_frames();
    let (brand, res) = (timeline.brand.clone(), timeline.resolution);
    let mut out = Vec::new();
    for (i, scene) in timeline.scenes.iter_mut().enumerate() {
        scene.text_pages.clear();
        let pages = scene.text_page_texts(brand.as_ref(), res);
        if pages.len() <= 1 {
            continue;
        }
        // Where narration_clips puts the scene: its first frame, in ms.
        let scene_start = (u64::from(starts[i]) * 1000 + fps / 2) / fps;
        let narration = narration.get(&i).copied();
        let words: Option<Vec<(String, u64, u64)>> = page_words.get(&i).map(|ws| {
            ws.iter()
                .map(|(t, at, end)| {
                    (
                        t.clone(),
                        at.saturating_sub(scene_start),
                        end.saturating_sub(scene_start),
                    )
                })
                .collect()
        });
        let (clock, timing) = match (narration, &words) {
            (Some((offset_ms, clip_ms)), Some(words)) => (
                PageClock::Words {
                    words,
                    offset_ms,
                    clip_ms,
                },
                PageTiming::Words,
            ),
            (Some((offset_ms, clip_ms)), None) => {
                (PageClock::Clip { offset_ms, clip_ms }, PageTiming::Clip)
            }
            _ => (
                PageClock::Scene {
                    duration_ms: scene.duration_ms,
                },
                PageTiming::Scene,
            ),
        };
        let timed = timed_pages(pages, &clock);
        let note = format!(
            "scene `{}`: text in {} pages, changing {} (at {} ms)",
            scene.id,
            timed.len(),
            timing.label(),
            timed
                .iter()
                .map(|p| p.start_ms.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        );
        scene.text_pages = timed;
        out.push(PagedScene {
            scene: i,
            timing,
            note,
        });
    }
    out
}

/// [`time_text_pages`] with the narration taken from each scene's own audio ([`own_narration`])
/// and `clip_ms`, the narration clip lengths of the scenes that speak their own text, by scene
/// index. Returns one note per paged scene. This is what the render calls.
pub fn resolve_text_pages(
    timeline: &mut VideoTimeline,
    page_words: &PageWords,
    clip_ms: &HashMap<usize, u64>,
) -> Vec<String> {
    let narration: HashMap<usize, (u64, u64)> = timeline
        .scenes
        .iter()
        .enumerate()
        .filter_map(|(i, scene)| {
            let (_, offset) = own_narration(scene)?;
            Some((i, (offset, *clip_ms.get(&i)?)))
        })
        .collect();
    time_text_pages(timeline, page_words, &narration)
        .into_iter()
        .map(|p| p.note)
        .collect()
}
