//! Versions of a project's timeline: every save leaves a copy in `<project>/history/`, so the
//! editor can go back to an earlier point in time.
//!
//! - A **manual** save ("Save", ⌘S) always adds a version.
//! - An **automatic** save adds one at most every [`AUTO_EVERY_MS`]: when the newest version is an
//!   automatic one younger than that, it is replaced, so a long session leaves a point every couple
//!   of minutes rather than one per edit.
//! - A **restore** (the editor brought back an older version and saved it) is marked as such.
//! - A save whose text equals the newest version adds nothing.
//!
//! Kept: the newest [`KEEP_AUTO`] automatic and [`KEEP_OTHER`] other versions; older ones are
//! deleted. A version is `history/<saved ms>-<kind>.json`, the timeline exactly as written.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::studio::{now_ms, timeline_facts};

pub const HISTORY_DIR: &str = "history";
/// Automatic versions closer together than this are merged (the newer replaces the older).
pub const AUTO_EVERY_MS: u64 = 2 * 60 * 1000;
pub const KEEP_AUTO: usize = 60;
pub const KEEP_OTHER: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SaveKind {
    /// "Save" (⌘S).
    Manual,
    /// The editor saved by itself.
    Auto,
    /// An older version brought back and saved.
    Restore,
}

impl SaveKind {
    fn name(self) -> &'static str {
        match self {
            SaveKind::Manual => "manual",
            SaveKind::Auto => "auto",
            SaveKind::Restore => "restore",
        }
    }
    fn parse(s: &str) -> Option<SaveKind> {
        match s {
            "manual" => Some(SaveKind::Manual),
            "auto" => Some(SaveKind::Auto),
            "restore" => Some(SaveKind::Restore),
            _ => None,
        }
    }
}

/// One version, as the History tab lists it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    /// Its file name without `.json` (what [`read`] takes).
    pub id: String,
    pub saved_ms: u64,
    pub kind: SaveKind,
    pub bytes: u64,
    /// How many scenes, and how long the video is (when the text parses).
    pub scenes: Option<usize>,
    pub duration_ms: Option<u64>,
}

fn dir_of(project: &Path) -> PathBuf {
    project.join(HISTORY_DIR)
}

/// (saved ms, kind, path) of every version file, newest first.
fn files(project: &Path) -> Vec<(u64, SaveKind, PathBuf)> {
    let Ok(entries) = fs::read_dir(dir_of(project)) else { return Vec::new() };
    let mut out: Vec<(u64, SaveKind, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let name = path.file_name()?.to_str()?;
            if name.starts_with('.') {
                return None;
            }
            let stem = name.strip_suffix(".json")?;
            let (ms, kind) = stem.split_once('-')?;
            Some((ms.parse().ok()?, SaveKind::parse(kind)?, path))
        })
        .collect();
    out.sort_by(|a, b| b.0.cmp(&a.0).then(b.2.cmp(&a.2)));
    out
}

/// Records `timeline_json` (just saved to the project) as a version. Returns whether one was added
/// or replaced. History is a convenience: a failure here never fails the save.
pub fn record(project: &Path, timeline_json: &str, kind: SaveKind) -> bool {
    record_at(project, timeline_json, kind, now_ms())
}

pub fn record_at(project: &Path, timeline_json: &str, kind: SaveKind, now: u64) -> bool {
    let existing = files(project);
    if let Some((_, _, newest)) = existing.first() {
        if fs::read_to_string(newest).is_ok_and(|t| t == timeline_json) {
            return false;
        }
    }
    let dir = dir_of(project);
    if fs::create_dir_all(&dir).is_err() {
        return false;
    }
    // A run of automatic saves keeps one point per AUTO_EVERY_MS: the newest replaces a young one.
    if kind == SaveKind::Auto {
        if let Some((ms, SaveKind::Auto, path)) = existing.first() {
            if now.saturating_sub(*ms) < AUTO_EVERY_MS {
                let _ = fs::remove_file(path);
            }
        }
    }
    let mut at = now;
    while dir.join(format!("{at}-{}.json", kind.name())).exists() {
        at += 1;
    }
    if crate::studio::write_atomic(&dir.join(format!("{at}-{}.json", kind.name())), timeline_json.as_bytes()).is_err() {
        return false;
    }
    prune(project);
    true
}

/// Before the first save that would be recorded: keeps what the project holds now as a version, so
/// a project that has no history yet (made before history existed, or just created) can go back to
/// the state it was opened in. Without it the first automatic save would replace the only copy.
pub fn keep_first(project: &Path, current_timeline_json: &str) -> bool {
    if current_timeline_json.trim().is_empty() || !files(project).is_empty() {
        return false;
    }
    record_at(project, current_timeline_json, SaveKind::Manual, now_ms().saturating_sub(1))
}

/// Deletes all but the newest KEEP_AUTO automatic and KEEP_OTHER other versions.
fn prune(project: &Path) {
    let (mut autos, mut others) = (0, 0);
    for (_, kind, path) in files(project) {
        let n = if kind == SaveKind::Auto { &mut autos } else { &mut others };
        *n += 1;
        if *n > if kind == SaveKind::Auto { KEEP_AUTO } else { KEEP_OTHER } {
            let _ = fs::remove_file(path);
        }
    }
}

/// The versions of a project, newest first.
pub fn list(project: &Path) -> Vec<Version> {
    files(project)
        .into_iter()
        .map(|(saved_ms, kind, path)| {
            let text = fs::read_to_string(&path).unwrap_or_default();
            let scenes = serde_json::from_str::<serde_json::Value>(&text).ok().and_then(|v| v["scenes"].as_array().map(Vec::len));
            Version {
                id: path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string(),
                saved_ms,
                kind,
                bytes: text.len() as u64,
                scenes,
                duration_ms: timeline_facts(&text).map(|(ms, _)| ms),
            }
        })
        .collect()
}

/// The timeline text of version `id`. The id is a file name of the history folder, never a path.
pub fn read(project: &Path, id: &str) -> Result<String, String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(format!("`{id}` is not a version"));
    }
    fs::read_to_string(dir_of(project).join(format!("{id}.json"))).map_err(|_| "That version is no longer in the project's history.".to_string())
}

#[tauri::command]
pub async fn project_history(app: tauri::AppHandle, dir: String) -> Result<Vec<Version>, String> {
    let studio = crate::studio::studio(&app)?;
    crate::studio::blocking(move || Ok(list(&studio.project(&dir)?))).await
}

#[tauri::command]
pub async fn read_version(app: tauri::AppHandle, dir: String, id: String) -> Result<String, String> {
    let studio = crate::studio::studio(&app)?;
    crate::studio::blocking(move || read(&studio.project(&dir)?, &id)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tl(n: usize) -> String {
        let scenes: Vec<String> = (0..n)
            .map(|i| format!(r#"{{"id":"s{i}","duration_ms":1000,"text":"x","highlights":[],"image":null,"motion":"static","audio":null}}"#))
            .collect();
        format!(r#"{{"fps":30,"resolution":{{"width":1920,"height":1080}},"subtitles":[],"scenes":[{}]}}"#, scenes.join(","))
    }

    fn project(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vimmer-history-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn every_manual_save_is_a_version_and_an_unchanged_one_is_not() {
        let p = project("manual");
        assert!(record_at(&p, &tl(1), SaveKind::Manual, 1_000));
        assert!(!record_at(&p, &tl(1), SaveKind::Manual, 2_000), "the same text again");
        assert!(record_at(&p, &tl(2), SaveKind::Manual, 3_000));
        let v = list(&p);
        assert_eq!(v.iter().map(|v| (v.saved_ms, v.kind, v.scenes)).collect::<Vec<_>>(), [(3_000, SaveKind::Manual, Some(2)), (1_000, SaveKind::Manual, Some(1))]);
        assert_eq!(v[0].duration_ms, Some(2000));
        assert_eq!(read(&p, &v[1].id).unwrap(), tl(1), "the text exactly as saved");
        assert!(read(&p, "../project").is_err() && read(&p, "123-auto").is_err());
        let _ = fs::remove_dir_all(&p);
    }

    #[test]
    fn automatic_saves_leave_one_point_every_couple_of_minutes() {
        let p = project("auto");
        record_at(&p, &tl(1), SaveKind::Auto, 0);
        record_at(&p, &tl(2), SaveKind::Auto, 30_000);
        record_at(&p, &tl(3), SaveKind::Auto, 60_000);
        assert_eq!(list(&p).iter().map(|v| (v.saved_ms, v.scenes)).collect::<Vec<_>>(), [(60_000, Some(3))], "merged while younger than 2 min");
        record_at(&p, &tl(4), SaveKind::Auto, 60_000 + AUTO_EVERY_MS);
        assert_eq!(list(&p).len(), 2, "a new point after 2 min");
        // A manual save is never merged away, and an automatic one after it starts a new point.
        record_at(&p, &tl(5), SaveKind::Manual, 60_000 + AUTO_EVERY_MS + 1_000);
        record_at(&p, &tl(6), SaveKind::Auto, 60_000 + AUTO_EVERY_MS + 2_000);
        let kinds: Vec<SaveKind> = list(&p).iter().map(|v| v.kind).collect();
        assert_eq!(kinds, [SaveKind::Auto, SaveKind::Manual, SaveKind::Auto, SaveKind::Auto]);
        let _ = fs::remove_dir_all(&p);
    }

    #[test]
    fn a_project_save_leaves_a_version_that_is_not_project_media_and_not_duplicated() {
        let fx = crate::studio::tests::Fixture::new("history-save");
        let made = fx.studio.create_with("History", &tl(1), None, "blank", None).unwrap();
        let name = made.display().to_string();
        let dir = fx.studio.project(&name).unwrap();
        let saved = fx.studio.save_with_ids(&name, &tl(2)).unwrap();
        record(&dir, &saved.timeline_json, SaveKind::Manual);
        assert_eq!(list(&dir).len(), 1);
        // The history folder is not media of the project, and a duplicate starts without it.
        fs::write(dir.join("assets/pic.png"), b"x").unwrap();
        let media = vimmer_media::project_media::media_files(&dir);
        assert_eq!(media, ["assets/pic.png"], "history/ is not listed");
        let copy = fx.studio.duplicate(&name).unwrap();
        assert!(!Path::new(&copy.dir).join(HISTORY_DIR).exists());
    }

    #[test]
    fn the_state_before_the_first_recorded_save_is_kept() {
        let p = project("first");
        assert!(keep_first(&p, &tl(2)), "no history yet: what the project holds is kept");
        assert!(record(&p, &tl(3), SaveKind::Auto));
        let versions = list(&p);
        assert_eq!(versions.iter().map(|v| (v.kind, v.scenes)).collect::<Vec<_>>(), [(SaveKind::Auto, Some(3)), (SaveKind::Manual, Some(2))]);
        assert_eq!(read(&p, &versions[1].id).unwrap(), tl(2));
        // Only once, and never for an empty file.
        assert!(!keep_first(&p, &tl(9)));
        assert!(!keep_first(&project("first-empty"), "  "));
    }

    #[test]
    fn old_versions_are_pruned_by_kind() {
        let p = project("prune");
        for i in 0..(KEEP_OTHER + 5) {
            record_at(&p, &tl(i + 1), SaveKind::Manual, i as u64 * 10);
        }
        for i in 0..(KEEP_AUTO + 3) {
            record_at(&p, &format!("{} ", tl(1)).repeat(i + 1), SaveKind::Auto, 1_000_000 + i as u64 * AUTO_EVERY_MS);
        }
        let v = list(&p);
        assert_eq!(v.iter().filter(|v| v.kind == SaveKind::Manual).count(), KEEP_OTHER);
        assert_eq!(v.iter().filter(|v| v.kind == SaveKind::Auto).count(), KEEP_AUTO);
        assert_eq!(v.last().unwrap().saved_ms, 50, "the oldest manual ones went");
        // Unknown files in the folder are left alone and not listed.
        fs::write(p.join("history/notes.txt"), "x").unwrap();
        assert_eq!(list(&p).len(), KEEP_AUTO + KEEP_OTHER);
        let _ = fs::remove_dir_all(&p);
    }
}
