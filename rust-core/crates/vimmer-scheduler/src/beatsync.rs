//! Beat sync in the render: finds the music's beats (from `music.beats`, or detected and cached
//! under `public/generated/beats/`) and snaps the scene cuts to them with
//! [`vimmer_dsl::snap_to_beats`]. Only the probing is here; the rules (the grid, each scene's
//! hold, the snapping) are in `vimmer_dsl::beatsync`, shared with `vimmer_dsl::resolve`.
//!
//! It runs right after narration, when every scene has its final length, and before anything
//! that reads scene start times: word-by-word subtitles (timed from the scene start), clip
//! fitting, audio placement and chunk planning. User subtitle cues move with the start of the
//! scene they begin in.

use std::sync::Arc;

use vimmer_dsl::beatsync::unclear_beats_warning;
use vimmer_dsl::{manual_beats, snap_to_beats, sound_need, FitTime, SnapReport, VideoTimeline};
use vimmer_media::{detect_beats_cached, probe_video, AudioProbe, LOW_CONFIDENCE};

use crate::control::RenderContext;
use crate::run::{SchedulerConfig, SchedulerError};

/// Snaps the cuts when `music.beat_sync` is on. Returns the report (`None` when beat sync is off
/// or there are no usable beats) and adds a warning for each cut that stayed off the beat.
pub async fn apply_beat_sync(
    timeline: &mut VideoTimeline,
    cfg: &SchedulerConfig,
    probe: Arc<dyn AudioProbe>,
    ctx: &RenderContext,
    warnings: &mut Vec<String>,
) -> Result<Option<SnapReport>, SchedulerError> {
    let Some(music) = timeline.music.clone() else {
        return Ok(None);
    };
    let Some(sync) = music.beat_sync_on().copied() else {
        return Ok(None);
    };
    if timeline.scenes.len() < 2 {
        return Ok(None);
    }
    let path = cfg.public_dir.join(music.source_path());
    let (beats, downbeat, file_ms) = match &music.beats {
        Some(grid) => {
            let probe = probe.clone();
            let p = path.clone();
            let file_ms = tokio::task::spawn_blocking(move || probe.duration_ms(&p))
                .await
                .map_err(|e| SchedulerError::Join(e.to_string()))??
                as f64;
            (manual_beats(grid, file_ms), 0, file_ms)
        }
        None => {
            let ffmpeg = cfg.ffmpeg.clone();
            let cache = cfg.public_dir.join("generated").join("beats");
            let p = path.clone();
            let analysis =
                tokio::task::spawn_blocking(move || detect_beats_cached(&ffmpeg, &p, &cache))
                    .await
                    .map_err(|e| SchedulerError::Join(e.to_string()))??;
            if analysis.confidence < LOW_CONFIDENCE {
                warnings.push(unclear_beats_warning(
                    music.source_path(),
                    analysis.confidence,
                ));
                return Ok(None);
            }
            (analysis.beats_ms, analysis.downbeat, analysis.duration_ms)
        }
    };
    ctx.check()?;
    let needs = scene_needs(timeline, cfg, probe).await?;
    let report = snap_to_beats(timeline, &beats, downbeat, file_ms, &sync, &needs);
    warnings.extend(report.warnings(timeline.fps));
    Ok(Some(report))
}

/// What each scene's sound and clip need, beyond what the timeline itself says
/// ([`vimmer_dsl::sound_need`]), from the probed lengths of the scene audio and of a background
/// clip that holds its last frame (`freeze`).
async fn scene_needs(
    timeline: &VideoTimeline,
    cfg: &SchedulerConfig,
    probe: Arc<dyn AudioProbe>,
) -> Result<Vec<(u64, String)>, SchedulerError> {
    let mut needs = Vec::with_capacity(timeline.scenes.len());
    for scene in &timeline.scenes {
        let mut audio_ms = None;
        if let Some(audio) = &scene.audio {
            let path = cfg.public_dir.join(&audio.source);
            let probe = probe.clone();
            let len = tokio::task::spawn_blocking(move || probe.duration_ms(&path))
                .await
                .map_err(|e| SchedulerError::Join(e.to_string()))??;
            audio_ms = Some(len);
        }
        let mut clip_file_ms = None;
        if let Some(clip) = scene
            .video
            .as_ref()
            .filter(|c| c.fit_time == FitTime::Freeze)
        {
            let ffmpeg = cfg.ffmpeg.clone();
            let path = cfg.public_dir.join(&clip.src);
            let info = tokio::task::spawn_blocking(move || probe_video(&ffmpeg, &path))
                .await
                .map_err(|e| SchedulerError::Join(e.to_string()))??;
            clip_file_ms = Some(info.duration_ms);
        }
        needs.push(sound_need(scene, audio_ms, clip_file_ms));
    }
    Ok(needs)
}

/// Fixed fakes for running the render's stages against `vimmer_dsl::resolve` in unit tests: the
/// values of `tests/golden.rs` (speech 900 ms + 70 per character, real asset lengths), a public
/// dir of its own with `assets` linked to the real one.
#[cfg(test)]
pub(crate) mod parity {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use vimmer_dsl::{Measure, Measurements, VideoTimeline};
    use vimmer_media::{AudioProbe, MediaError, Speech, TtsEngine};

    use crate::control::RenderContext;
    use crate::run::SchedulerConfig;

    /// Real lengths of the committed files the fixtures use (`tests/golden.rs` `ASSET_MS`).
    pub const ASSET_MS: &[(&str, u64)] = &[
        ("assets/pad-loop.m4a", 8_000),
        ("assets/music/beat-120bpm.m4a", 20_000),
        ("assets/music/library/happy-clappy-loop.m4a", 17_441),
    ];

    /// Facts of the committed clips (`tests/golden.rs` `FAKE_FFPROBE`): ms, has sound.
    pub const CLIPS: &[(&str, u64, bool)] = &[
        ("assets/clips/counter-6s.mp4", 6_000, false),
        ("assets/clips/gradients-2s.mp4", 2_000, false),
        ("assets/clips/life-tone-4s.mp4", 4_000, true),
        ("assets/clips/pip-cellauto-2s.webm", 2_000, false),
    ];

    pub fn repo() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
    }

    pub fn load(name: &str) -> VideoTimeline {
        let raw =
            std::fs::read_to_string(repo().join("fixtures").join(format!("{name}.json"))).unwrap();
        serde_json::from_str(&raw).unwrap()
    }

    /// `FakeSpeech` of the golden test: `FAKE-TTS <ms>` in the wav.
    pub struct FakeSpeech(pub BTreeMap<String, u64>);

    pub fn speech_ms(by_text: &BTreeMap<String, u64>, text: &str) -> u64 {
        by_text
            .get(text)
            .copied()
            .unwrap_or(900 + 70 * text.chars().count() as u64)
    }

    impl Speech for FakeSpeech {
        fn synthesize(&self, text: &str, _voice: &str, out: &Path) -> Result<(), MediaError> {
            std::fs::write(out, format!("FAKE-TTS {}\n", speech_ms(&self.0, text)))
                .map_err(MediaError::from)
        }
    }

    /// `FakeProbe` of the golden test: the `<ms>` of a `FAKE-TTS` file, else [`ASSET_MS`].
    pub struct FakeProbe(pub PathBuf);

    impl AudioProbe for FakeProbe {
        fn duration_ms(&self, path: &Path) -> Result<u64, MediaError> {
            if let Ok(text) = std::fs::read_to_string(path) {
                if let Some(rest) = text.strip_prefix("FAKE-TTS ") {
                    return Ok(rest.lines().next().unwrap().trim().parse().unwrap());
                }
            }
            let rel = path.strip_prefix(&self.0).unwrap_or(path).to_string_lossy();
            ASSET_MS
                .iter()
                .find(|(p, _)| *p == rel)
                .map(|&(_, ms)| ms)
                .ok_or_else(|| MediaError::Probe {
                    path: rel.to_string(),
                    reason: "no fake length".into(),
                })
        }
    }

    /// A fresh public dir with `assets` linked to the real one; removed on drop.
    pub struct Sandbox {
        pub root: PathBuf,
        pub cfg: SchedulerConfig,
        pub probe: Arc<dyn AudioProbe>,
    }

    impl Sandbox {
        pub fn new(tag: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "vimmer-resolve-parity-{tag}-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&root);
            let public = root.join("public");
            std::fs::create_dir_all(&public).unwrap();
            std::os::unix::fs::symlink(
                repo().join("remotion-renderer/public/assets"),
                public.join("assets"),
            )
            .unwrap();
            let mut cfg =
                SchedulerConfig::new(root.join("work"), root.join("out.mp4"), root.clone());
            cfg.public_dir = public.clone();
            cfg.tts.engine = Some(TtsEngine::Say);
            // Beats come from the cache written beforehand, clips are probed by the tests.
            cfg.ffmpeg = root.join("no-ffmpeg");
            Sandbox {
                root,
                probe: Arc::new(FakeProbe(public)),
                cfg,
            }
        }

        /// Narrates `tl` with the fakes (`narrate.rs` `narrate_scenes`), as the render does
        /// after expanding templates. Returns the speech measurements it amounts to.
        pub async fn narrate(
            &self,
            tl: &mut VideoTimeline,
            by_text: &BTreeMap<String, u64>,
        ) -> Measurements {
            vimmer_dsl::expand_templates(tl).unwrap();
            let mut warnings = Vec::new();
            crate::narrate::narrate_scenes(
                tl,
                &self.cfg,
                Arc::new(FakeSpeech(by_text.clone())),
                self.probe.clone(),
                &RenderContext::silent(),
                &mut warnings,
            )
            .await
            .unwrap();
            let mut m = Measurements::default();
            for scene in &tl.scenes {
                let Some(audio) = scene
                    .audio
                    .as_ref()
                    .filter(|a| a.source.starts_with("generated/tts/"))
                else {
                    continue;
                };
                let ms = self
                    .probe
                    .duration_ms(&self.cfg.public_dir.join(&audio.source))
                    .unwrap();
                m.speech.insert(
                    scene.id.clone(),
                    Measure {
                        ms,
                        estimated: false,
                        key: audio.source.clone(),
                        source: Some(audio.source.clone()),
                    },
                );
            }
            for &(p, ms) in ASSET_MS {
                m.audio_ms.insert(p.into(), ms);
            }
            for &(p, ms, has_audio) in CLIPS {
                m.clips.insert(
                    p.into(),
                    vimmer_dsl::ClipFacts {
                        duration_ms: ms,
                        has_audio,
                    },
                );
            }
            m
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use vimmer_dsl::{resolve_timeline, Beats, CutSnap, SnapReport};
    use vimmer_media::BeatAnalysis;

    use super::parity::{load, Sandbox};
    use super::*;

    #[test]
    fn the_low_confidence_limit_is_the_same_in_both_crates() {
        assert_eq!(vimmer_dsl::LOW_BEAT_CONFIDENCE, LOW_CONFIDENCE);
    }

    /// `apply_beat_sync` (with narration, the music pick, the beat cache, all faked as in the
    /// golden test) and `resolve` with the same values give the same cuts, lengths, subtitles,
    /// snap record and warnings.
    #[tokio::test]
    async fn apply_beat_sync_and_resolve_agree_on_the_beat_fixtures() {
        let cases: &[(&str, &[(&str, u64)])] = &[
            ("beats-sfx-demo", &[("narrated", 3_400)]),
            ("mood-music-demo", &[]),
        ];
        for &(name, overrides) in cases {
            let sb = Sandbox::new(name);
            let ctx = RenderContext::silent();
            let mut input = load(name);
            let (mut notes, mut warnings) = (Vec::new(), Vec::new());
            crate::run::resolve_music(&mut input, &sb.cfg.public_dir, &mut notes, &mut warnings)
                .unwrap();
            let by_text: BTreeMap<String, u64> = overrides
                .iter()
                .map(|&(id, ms)| {
                    let s = input.scenes.iter().find(|s| s.id == id).unwrap();
                    (s.spoken_text().unwrap().to_string(), ms)
                })
                .collect();

            // The beats the render finds in its cache: 470 ms apart from 120 ms.
            let music = input.music.clone().unwrap();
            let music_path = sb.cfg.public_dir.join(music.source_path());
            let file_ms = sb.probe.duration_ms(&music_path).unwrap();
            let analysis = BeatAnalysis {
                bpm: 60_000.0 / 470.0,
                confidence: 0.9,
                beats_ms: (0..)
                    .map(|i| 120.0 + 470.0 * f64::from(i))
                    .take_while(|&t| t < file_ms as f64)
                    .collect(),
                downbeat: 0,
                duration_ms: file_ms as f64,
            };
            let cache = sb.cfg.public_dir.join("generated/beats");
            std::fs::create_dir_all(&cache).unwrap();
            let key = vimmer_media::fingerprint(&music_path).unwrap();
            std::fs::write(
                cache.join(format!(
                    "{key}-v{}.txt",
                    vimmer_media::beats::ALGORITHM_VERSION
                )),
                analysis.to_cache_text(),
            )
            .unwrap();

            // Today's render: narrate, then snap.
            let mut today = input.clone();
            let mut m = sb.narrate(&mut today, &by_text).await;
            let mut warnings = Vec::new();
            let report =
                apply_beat_sync(&mut today, &sb.cfg, sb.probe.clone(), &ctx, &mut warnings)
                    .await
                    .unwrap()
                    .unwrap();
            assert!(
                report.cuts.iter().any(|c| c.from_frame != c.to_frame),
                "{name}: cuts move"
            );

            if music.beats.is_none() {
                m.beats = Some(Beats {
                    beats_ms: analysis.beats_ms.clone(),
                    downbeat: analysis.downbeat,
                    file_ms: analysis.duration_ms,
                    confidence: analysis.confidence,
                });
            }
            let r = resolve_timeline(&input, &m);
            assert!(!r.has_errors(), "{name}: {:?}", r.issues);
            let lengths = |t: &VideoTimeline| -> Vec<u64> {
                t.scenes.iter().map(|s| s.duration_ms).collect()
            };
            assert_eq!(lengths(&r.timeline), lengths(&today), "{name}");
            assert_eq!(r.timeline.subtitles, today.subtitles, "{name}");
            assert_eq!(r.total_frames, today.total_frames(), "{name}");
            let got = SnapReport {
                cuts: r
                    .scenes
                    .iter()
                    .enumerate()
                    .filter_map(|(i, s)| {
                        let x = s.snapped.clone()?;
                        Some(CutSnap {
                            scene: i,
                            scene_id: s.id.clone(),
                            from_frame: x.from_frame,
                            to_frame: x.to_frame,
                            beat_ms: x.beat_ms,
                            reason: x.reason,
                        })
                    })
                    .collect(),
            };
            assert_eq!(got, report, "{name}");
            let off_beat: Vec<&str> = r
                .issues
                .iter()
                .filter(|i| i.code == "beat_sync.off_beat")
                .map(|i| i.message.as_str())
                .collect();
            assert_eq!(
                off_beat,
                warnings.iter().map(String::as_str).collect::<Vec<_>>(),
                "{name}"
            );
        }
    }
}
