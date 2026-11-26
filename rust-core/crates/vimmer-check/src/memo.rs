//! What one check run learns about a file, kept for the rest of that run: a long timeline names
//! the same few clips and recordings in many scenes, and each probe or loudness pass is a child
//! process (about 0.1 s). Active only inside a [`scope`] (one `check_timeline` call), so a
//! long-lived process (the desktop app) never sees a file as it was in an earlier check.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use vimmer_media::VideoInfo;

use crate::audio::AudioStats;

#[derive(Default)]
struct Memo {
    probes: HashMap<PathBuf, Result<VideoInfo, String>>,
    audio: HashMap<PathBuf, Result<AudioStats, String>>,
}

thread_local! {
    static MEMO: RefCell<Option<Memo>> = const { RefCell::new(None) };
}

/// Keeps results until dropped; nested scopes share the outermost one.
pub(crate) struct Scope {
    owner: bool,
}

pub(crate) fn scope() -> Scope {
    MEMO.with(|m| {
        let mut m = m.borrow_mut();
        let owner = m.is_none();
        if owner {
            *m = Some(Memo::default());
        }
        Scope { owner }
    })
}

impl Drop for Scope {
    fn drop(&mut self) {
        if self.owner {
            MEMO.with(|m| *m.borrow_mut() = None);
        }
    }
}

/// `vimmer_media::probe_video`, once per file in a scope.
pub(crate) fn probe_video(ffmpeg: &Path, path: &Path) -> Result<VideoInfo, String> {
    let known = MEMO.with(|m| m.borrow().as_ref().and_then(|m| m.probes.get(path).cloned()));
    if let Some(r) = known {
        return r;
    }
    let r = vimmer_media::probe_video(ffmpeg, path).map_err(|e| e.to_string());
    MEMO.with(|m| {
        if let Some(m) = m.borrow_mut().as_mut() {
            m.probes.insert(path.to_path_buf(), r.clone());
        }
    });
    r
}

/// `measure(path)`, once per file in a scope.
pub(crate) fn audio(path: &Path, measure: impl FnOnce() -> Result<AudioStats, String>) -> Result<AudioStats, String> {
    let known = MEMO.with(|m| m.borrow().as_ref().and_then(|m| m.audio.get(path).cloned()));
    if let Some(r) = known {
        return r;
    }
    let r = measure();
    MEMO.with(|m| {
        if let Some(m) = m.borrow_mut().as_mut() {
            m.audio.insert(path.to_path_buf(), r.clone());
        }
    });
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn stats() -> AudioStats {
        AudioStats { duration_ms: Some(1), channels: 1, peak_dbfs: -1.0, clip_events: 0, clipped_samples: 0, samples: 1, integrated_lufs: None }
    }

    #[test]
    fn a_file_is_measured_once_per_scope_and_again_in_the_next() {
        let calls = Cell::new(0);
        let measure = || {
            calls.set(calls.get() + 1);
            Ok(stats())
        };
        let p = Path::new("/x/a.wav");
        {
            let _s = scope();
            audio(p, measure).unwrap();
            {
                let _inner = scope();
                audio(p, measure).unwrap();
            }
            audio(p, measure).unwrap();
            assert_eq!(calls.get(), 1, "one measurement inside the scope, nested scopes included");
        }
        audio(p, measure).unwrap();
        audio(p, measure).unwrap();
        assert_eq!(calls.get(), 3, "outside a scope nothing is kept");
        let _s = scope();
        audio(p, measure).unwrap();
        assert_eq!(calls.get(), 4, "a new scope measures again");
    }
}
