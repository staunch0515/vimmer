//! Fixed fakes for the unit tests that run the render's time stage (`measure` + `resolve`): the
//! values of `tests/golden.rs` (speech 900 ms + 70 per character, real asset lengths), a public
//! dir of its own with `assets` linked to the real one.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use vimmer_dsl::VideoTimeline;
use vimmer_media::{AudioProbe, MediaError, Speech, TtsEngine};

use crate::run::SchedulerConfig;

/// Real lengths of the committed files the fixtures use (`tests/golden.rs` `ASSET_MS`).
pub const ASSET_MS: &[(&str, u64)] = &[
    ("assets/pad-loop.m4a", 8_000),
    ("assets/music/beat-120bpm.m4a", 20_000),
    ("assets/music/library/happy-clappy-loop.m4a", 17_441),
    ("assets/music/library/inspiration.m4a", 100_000),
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
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}
