//! The media list of a project, `<project>/media.json`: every media file with a stable id (which
//! the timeline will refer to), its content key and what it is.
//!
//! The list can always be rebuilt from the files: [`reconcile`] registers files it does not know,
//! marks entries whose file is gone `missing` (they are kept), keeps an id when the content at a
//! path changes, and follows a rename when the new file's key matches exactly one missing entry.
//! Fields this version does not know (added by later versions) survive a read-modify-write.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::media_cache::write_atomic;
use crate::video_norm::fingerprint_str;

/// File name of the list, in the project folder.
pub const MANIFEST_FILE: &str = "media.json";
pub const MANIFEST_VERSION: u32 = 1;

/// One media file of a project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestEntry {
    /// `m_` and 8 hex digits, unique in the project, never changed.
    pub id: String,
    /// Relative to the project folder, as the timeline writes it (`assets/IMG_3103.mp4`).
    pub path: String,
    /// `image`, `icon`, `video`, `audio` or `font`.
    pub kind: String,
    /// [`crate::quick_fingerprint`] of the content; the cache key of its derived files.
    pub key: String,
    pub bytes: u64,
    pub modified_ms: u64,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    /// Display size (upright).
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
    #[serde(default)]
    pub rotation: Option<u32>,
    #[serde(default)]
    pub fps: Option<f64>,
    #[serde(default)]
    pub has_audio: Option<bool>,
    #[serde(default)]
    pub hdr: Option<bool>,
    #[serde(default)]
    pub added_ms: u64,
    /// The file is gone; the entry (and its id) is kept in case it comes back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub missing: bool,
    /// A model's description (P3, `docs/P3-接口约定.md` section 1); stale when its key differs.
    #[serde(default, deserialize_with = "crate::understanding::lenient", skip_serializing_if = "Option::is_none")]
    pub understanding: Option<crate::understanding::Understanding>,
    /// What local recognition heard (P3); stale when its key differs.
    #[serde(default, deserialize_with = "crate::understanding::lenient", skip_serializing_if = "Option::is_none")]
    pub transcript: Option<crate::understanding::Transcript>,
    /// Fields of later versions, kept as they are.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// `media.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: u32,
    #[serde(default)]
    pub assets: Vec<ManifestEntry>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for Manifest {
    fn default() -> Self {
        Self {
            version: MANIFEST_VERSION,
            assets: Vec::new(),
            extra: Map::new(),
        }
    }
}

/// A media file as found on disk.
#[derive(Debug, Clone, PartialEq)]
pub struct FileFacts {
    pub path: String,
    pub kind: String,
    pub bytes: u64,
    pub modified_ms: u64,
}

/// What a probe found in a file (all `None` for a font, or a file that cannot be read).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Probed {
    pub duration_ms: Option<u64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub rotation: Option<u32>,
    pub fps: Option<f64>,
    pub has_audio: Option<bool>,
    pub hdr: Option<bool>,
}

impl ManifestEntry {
    pub(crate) fn set_probe(&mut self, p: Probed) {
        self.duration_ms = p.duration_ms;
        self.width = p.width;
        self.height = p.height;
        self.rotation = p.rotation;
        self.fps = p.fps;
        self.has_audio = p.has_audio;
        self.hdr = p.hdr;
    }
}

/// How reading `media.json` went.
#[derive(Debug)]
pub enum ManifestRead {
    /// There is none yet.
    Absent,
    Read(Manifest),
    /// The file is there but is not a list this version can read; the text is returned so it can
    /// be kept aside.
    Unreadable(String),
}

/// Reads `<project>/media.json`.
pub fn read_manifest(project: &Path) -> ManifestRead {
    let file = project.join(MANIFEST_FILE);
    match std::fs::read_to_string(&file) {
        Err(_) if !file.exists() => ManifestRead::Absent,
        Err(e) => ManifestRead::Unreadable(e.to_string()),
        Ok(text) => match serde_json::from_str::<Manifest>(&text) {
            Ok(m) => ManifestRead::Read(m),
            Err(_) => ManifestRead::Unreadable(text),
        },
    }
}

/// Writes `<project>/media.json` atomically (part file next to it, then a rename).
pub fn write_manifest(project: &Path, manifest: &Manifest) -> std::io::Result<()> {
    let text = serde_json::to_string_pretty(manifest).map_err(std::io::Error::other)?;
    write_atomic(&project.join(MANIFEST_FILE), text.as_bytes())
}

/// Reads `<project>/media.json`, lets `change` edit the entry `id`, and writes the list back
/// (atomically) when `change` returns true. Every other entry and field is kept as read. The
/// caller serializes writers (the desktop app's manifest lock). Errors: no readable list, no
/// such entry, or the write failed.
pub fn update_entry(
    project: &Path,
    id: &str,
    change: impl FnOnce(&mut ManifestEntry) -> bool,
) -> Result<ManifestEntry, String> {
    let mut manifest = match read_manifest(project) {
        ManifestRead::Read(m) => m,
        _ => return Err(format!("The project has no readable media list ({MANIFEST_FILE}).")),
    };
    let entry = manifest
        .assets
        .iter_mut()
        .find(|e| e.id == id)
        .ok_or_else(|| format!("No file with id {id} in the project."))?;
    if change(entry) {
        let updated = entry.clone();
        write_manifest(project, &manifest).map_err(|e| format!("Could not write the media list: {e}"))?;
        return Ok(updated);
    }
    Ok(entry.clone())
}

/// A fresh id, `m_` and 8 hex digits, not in `taken`.
pub fn new_id(taken: &HashSet<String>, seed: &str) -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    loop {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let hash = fingerprint_str(&format!("{seed}|{nanos}|{n}|{}", std::process::id()));
        let id = format!("m_{}", &hash[..8]);
        if !taken.contains(&id) {
            return id;
        }
    }
}

/// Brings `manifest` in line with `files` (the project's media files now). `key_of` reads a
/// file's content key (`None`: unreadable, the file is skipped this time) and `probe` what it is;
/// both are called only for files that are new or changed (by size or change time). Returns
/// whether anything changed.
pub fn reconcile(
    manifest: &mut Manifest,
    files: &[FileFacts],
    key_of: &mut dyn FnMut(&FileFacts) -> Option<String>,
    probe: &mut dyn FnMut(&FileFacts) -> Probed,
    now_ms: u64,
) -> bool {
    let before = manifest.clone();
    // A broken list could name a path twice: the first entry wins.
    let mut seen = HashSet::new();
    manifest.assets.retain(|e| seen.insert(e.path.clone()));
    let present: HashSet<&str> = files.iter().map(|f| f.path.as_str()).collect();
    let by_path: HashMap<String, usize> = manifest
        .assets
        .iter()
        .enumerate()
        .map(|(i, e)| (e.path.clone(), i))
        .collect();
    let mut taken: HashSet<String> = manifest.assets.iter().map(|e| e.id.clone()).collect();
    // Entries whose file is gone, which a renamed file may claim.
    let mut gone: Vec<usize> = manifest
        .assets
        .iter()
        .enumerate()
        .filter(|(_, e)| !present.contains(e.path.as_str()))
        .map(|(i, _)| i)
        .collect();
    let mut added = Vec::new();

    for file in files {
        if let Some(&i) = by_path.get(&file.path) {
            let entry = &mut manifest.assets[i];
            entry.missing = false;
            let unchanged = entry.bytes == file.bytes
                && entry.modified_ms == file.modified_ms
                && entry.kind == file.kind
                && !entry.key.is_empty();
            if unchanged {
                continue;
            }
            let Some(key) = key_of(file) else { continue };
            if key != entry.key || entry.kind != file.kind {
                entry.set_probe(probe(file));
            }
            entry.key = key;
            entry.kind = file.kind.clone();
            entry.bytes = file.bytes;
            entry.modified_ms = file.modified_ms;
            continue;
        }
        let Some(key) = key_of(file) else { continue };
        let matches: Vec<usize> = gone
            .iter()
            .copied()
            .filter(|&i| manifest.assets[i].key == key)
            .collect();
        if let [i] = matches[..] {
            // Renamed (or moved): the id follows the content.
            gone.retain(|&g| g != i);
            let entry = &mut manifest.assets[i];
            entry.path = file.path.clone();
            entry.missing = false;
            if entry.kind != file.kind || entry.bytes != file.bytes {
                entry.set_probe(probe(file));
            }
            entry.kind = file.kind.clone();
            entry.bytes = file.bytes;
            entry.modified_ms = file.modified_ms;
            continue;
        }
        let id = new_id(&taken, &file.path);
        taken.insert(id.clone());
        let mut entry = ManifestEntry {
            id,
            path: file.path.clone(),
            kind: file.kind.clone(),
            key,
            bytes: file.bytes,
            modified_ms: file.modified_ms,
            duration_ms: None,
            width: None,
            height: None,
            rotation: None,
            fps: None,
            has_audio: None,
            hdr: None,
            added_ms: now_ms,
            missing: false,
            understanding: None,
            transcript: None,
            extra: Map::new(),
        };
        entry.set_probe(probe(file));
        added.push(entry);
    }
    for i in gone {
        manifest.assets[i].missing = true;
    }
    manifest.assets.extend(added);
    manifest.version = manifest.version.max(MANIFEST_VERSION);
    *manifest != before
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(path: &str, kind: &str, bytes: u64, modified_ms: u64) -> FileFacts {
        FileFacts {
            path: path.into(),
            kind: kind.into(),
            bytes,
            modified_ms,
        }
    }

    /// Reconciles with content keys from `keys` (path -> key), counting the calls.
    fn run(
        manifest: &mut Manifest,
        files: &[FileFacts],
        keys: &[(&str, &str)],
    ) -> (bool, usize, usize) {
        let keys: HashMap<String, String> = keys
            .iter()
            .map(|(p, k)| (p.to_string(), k.to_string()))
            .collect();
        let (mut hashed, mut probed) = (0, 0);
        let changed = reconcile(
            manifest,
            files,
            &mut |f| {
                hashed += 1;
                keys.get(&f.path).cloned()
            },
            &mut |f| {
                probed += 1;
                Probed {
                    duration_ms: (f.kind == "video").then_some(f.bytes),
                    width: Some(10),
                    ..Probed::default()
                }
            },
            42,
        );
        (changed, hashed, probed)
    }

    fn entry<'a>(m: &'a Manifest, path: &str) -> &'a ManifestEntry {
        m.assets.iter().find(|e| e.path == path).unwrap()
    }

    #[test]
    fn new_files_are_registered_with_fresh_ids_and_unchanged_ones_are_not_reread() {
        let mut m = Manifest::default();
        let files = [
            facts("assets/a.mp4", "video", 100, 1),
            facts("assets/b.png", "image", 5, 1),
        ];
        let (changed, hashed, probed) = run(
            &mut m,
            &files,
            &[("assets/a.mp4", "ka"), ("assets/b.png", "kb")],
        );
        assert!(changed);
        assert_eq!((hashed, probed), (2, 2));
        let a = entry(&m, "assets/a.mp4");
        assert!(a.id.starts_with("m_") && a.id.len() == 10, "{}", a.id);
        assert!(a.id[2..].chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a.id, entry(&m, "assets/b.png").id);
        assert_eq!(
            (a.key.as_str(), a.duration_ms, a.added_ms),
            ("ka", Some(100), 42)
        );

        let again = m.clone();
        let (changed, hashed, probed) = run(&mut m, &files, &[]);
        assert!(!changed);
        assert_eq!((hashed, probed), (0, 0), "nothing is read again");
        assert_eq!(m, again);
    }

    #[test]
    fn a_gone_file_is_kept_as_missing_and_comes_back_with_its_id() {
        let mut m = Manifest::default();
        run(
            &mut m,
            &[facts("assets/a.mp4", "video", 100, 1)],
            &[("assets/a.mp4", "ka")],
        );
        let id = m.assets[0].id.clone();
        let (changed, ..) = run(&mut m, &[], &[]);
        assert!(changed);
        assert!(m.assets[0].missing);
        let text = serde_json::to_string(&m).unwrap();
        assert!(text.contains("\"missing\":true"), "{text}");
        let (changed, ..) = run(&mut m, &[facts("assets/a.mp4", "video", 100, 1)], &[]);
        assert!(changed);
        assert_eq!((m.assets[0].id.clone(), m.assets[0].missing), (id, false));
        assert!(!serde_json::to_string(&m).unwrap().contains("missing"));
    }

    #[test]
    fn a_renamed_file_keeps_its_id_when_its_key_matches_one_missing_entry() {
        let mut m = Manifest::default();
        run(
            &mut m,
            &[facts("assets/a.mp4", "video", 100, 1)],
            &[("assets/a.mp4", "ka")],
        );
        let id = m.assets[0].id.clone();
        let (changed, _, probed) = run(
            &mut m,
            &[facts("assets/renamed.mp4", "video", 100, 2)],
            &[("assets/renamed.mp4", "ka")],
        );
        assert!(changed);
        assert_eq!(probed, 0, "same content: the probe is kept");
        assert_eq!(m.assets.len(), 1);
        assert_eq!(
            (m.assets[0].id.as_str(), m.assets[0].path.as_str()),
            (id.as_str(), "assets/renamed.mp4")
        );
        assert!(!m.assets[0].missing);
    }

    #[test]
    fn a_key_matching_two_missing_entries_is_a_new_file() {
        let mut m = Manifest::default();
        run(
            &mut m,
            &[
                facts("assets/a.mp4", "video", 100, 1),
                facts("assets/copy.mp4", "video", 100, 1),
            ],
            &[("assets/a.mp4", "same"), ("assets/copy.mp4", "same")],
        );
        let old: HashSet<String> = m.assets.iter().map(|e| e.id.clone()).collect();
        run(
            &mut m,
            &[facts("assets/third.mp4", "video", 100, 1)],
            &[("assets/third.mp4", "same")],
        );
        assert_eq!(m.assets.len(), 3);
        let third = entry(&m, "assets/third.mp4");
        assert!(!old.contains(&third.id), "ambiguous: not claimed");
        assert!(m.assets.iter().filter(|e| e.missing).count() == 2);
    }

    #[test]
    fn replaced_content_keeps_the_id_and_is_probed_again() {
        let mut m = Manifest::default();
        run(
            &mut m,
            &[facts("assets/a.mp4", "video", 100, 1)],
            &[("assets/a.mp4", "old")],
        );
        let id = m.assets[0].id.clone();
        let (changed, hashed, probed) = run(
            &mut m,
            &[facts("assets/a.mp4", "video", 250, 9)],
            &[("assets/a.mp4", "new")],
        );
        assert!(changed);
        assert_eq!((hashed, probed), (1, 1));
        let a = &m.assets[0];
        assert_eq!(
            (
                a.id.as_str(),
                a.key.as_str(),
                a.bytes,
                a.modified_ms,
                a.duration_ms
            ),
            (id.as_str(), "new", 250, 9, Some(250))
        );
        // Touched without a content change: the key is read, the probe is not.
        let (changed, hashed, probed) = run(
            &mut m,
            &[facts("assets/a.mp4", "video", 250, 10)],
            &[("assets/a.mp4", "new")],
        );
        assert!(changed);
        assert_eq!((hashed, probed), (1, 0));
    }

    #[test]
    fn an_unreadable_file_is_skipped_until_it_can_be_read() {
        let mut m = Manifest::default();
        let (changed, ..) = run(&mut m, &[facts("assets/locked.mp4", "video", 1, 1)], &[]);
        assert!(!changed);
        assert!(m.assets.is_empty());
    }

    #[test]
    fn unknown_fields_survive_a_read_modify_write() {
        let text = r#"{
          "version": 1,
          "note": "top level",
          "assets": [
            {"id": "m_00000001", "path": "assets/a.mp4", "kind": "video", "key": "ka",
             "bytes": 100, "modifiedMs": 1, "durationMs": 100, "width": 10, "height": null,
             "rotation": null, "fps": null, "hasAudio": null, "hdr": null, "addedMs": 7,
             "description": "a dog on a beach", "later": {"lang": "en", "words": []}}
          ]
        }"#;
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-scratch")
            .join(format!("manifest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(MANIFEST_FILE), text).unwrap();
        let ManifestRead::Read(mut m) = read_manifest(&dir) else {
            panic!("not read")
        };
        let (changed, ..) = run(
            &mut m,
            &[
                facts("assets/a.mp4", "video", 100, 1),
                facts("assets/b.png", "image", 3, 1),
            ],
            &[("assets/b.png", "kb")],
        );
        assert!(changed);
        write_manifest(&dir, &m).unwrap();
        let back: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join(MANIFEST_FILE)).unwrap())
                .unwrap();
        assert_eq!(back["note"], "top level");
        assert_eq!(back["assets"][0]["description"], "a dog on a beach");
        assert_eq!(back["assets"][0]["later"]["lang"], "en");
        assert_eq!(back["assets"][0]["id"], "m_00000001");
        assert_eq!(back["assets"][1]["path"], "assets/b.png");
        assert_eq!(back["assets"][1]["durationMs"], Value::Null);
        assert_eq!(
            crate::media_cache::tests::visible(&dir),
            [MANIFEST_FILE],
            "no part file left"
        );
        std::fs::write(dir.join(MANIFEST_FILE), "{ broken").unwrap();
        assert!(matches!(read_manifest(&dir), ManifestRead::Unreadable(_)));
        std::fs::remove_file(dir.join(MANIFEST_FILE)).unwrap();
        assert!(matches!(read_manifest(&dir), ManifestRead::Absent));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn ids_are_unique() {
        let mut taken = HashSet::new();
        for _ in 0..2000 {
            let id = new_id(&taken, "same seed");
            assert!(taken.insert(id));
        }
    }
}
