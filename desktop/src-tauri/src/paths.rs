//! The asset paths of a timeline, walked on the JSON as the editor holds it (so nothing else in
//! the document is touched when a path is rewritten): `vimmer_dsl::media_ref`'s JSON visitor,
//! which visits the same fields as the typed one the scheduler uses (`localize::for_each_asset_path`);
//! tests there and here keep the two in step. A field may name a file by path or, for a file of
//! a project, by id (`asset:<id>`); the helpers below turn ids into paths with the project's
//! media list.

use std::path::{Path, PathBuf};

use serde_json::Value;
use vimmer_dsl::media_ref::{for_each_media_ref_json, MediaIndex};
use vimmer_dsl::VideoTimeline;

/// Calls `f(reference, user)` on every media field: scene images, audio, video clips, layer
/// images, icons and clips, sound effects, avatar photos, the music file, voice-over clips, the
/// avatar, brand fonts, the logo and the brand's avatar.
pub fn for_each_asset(timeline: &mut Value, f: &mut dyn FnMut(&mut String, &str)) {
    for_each_media_ref_json(timeline, &mut |site, r| f(r, site.user()));
}

/// The project's media list as it is on disk (not refreshed), with entries whose file is gone
/// counted as missing. `None` without a readable `media.json`.
pub fn project_index(dir: &Path) -> Option<MediaIndex> {
    match vimmer_media::read_manifest(dir) {
        vimmer_media::ManifestRead::Read(m) => Some(m.index(Some(dir))),
        _ => None,
    }
}

/// Files the timeline names by id become their current paths, read from the project's media
/// list (the prepare stage's first step, for commands that read files outside a render or a
/// resolve, which do it themselves). An id that names no file is an error naming the field.
pub fn resolve_ids(timeline: &mut VideoTimeline, project: Option<&Path>) -> Result<(), String> {
    let dirs: Vec<PathBuf> = project.map(Path::to_path_buf).into_iter().collect();
    vimmer_scheduler::localize::resolve_asset_ids(timeline, &dirs, &mut Vec::new())
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// [`resolve_ids`] for commands that do not need the files (narration): what can be resolved
/// is, the rest is left as it is.
pub fn resolve_ids_lenient(timeline: &mut VideoTimeline, project: Option<&Path>) {
    let dirs: Vec<PathBuf> = project.map(Path::to_path_buf).into_iter().collect();
    let _ = vimmer_scheduler::localize::resolve_asset_refs(timeline, &dirs, &mut Vec::new());
}

/// The timeline JSON with ids turned into paths (`dir`'s media list); unknown ids stay.
pub fn ids_to_paths(dir: Option<&Path>, value: &mut Value) -> usize {
    let index = dir.and_then(|d| match vimmer_media::read_manifest(d) {
        vimmer_media::ManifestRead::Read(m) => Some(m.index(None)),
        _ => None,
    });
    vimmer_dsl::media_ref::json_ids_to_paths(value, index.as_ref()).0
}

/// True for a path that names a local file relative to a project or the public dir.
pub fn is_local_relative(path: &str) -> bool {
    vimmer_scheduler::localize::is_local_relative(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn visits_what_the_scheduler_visits_on_every_fixture() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
        let mut checked = 0;
        let mut paths = 0;
        for entry in std::fs::read_dir(fixtures).unwrap() {
            let path = entry.unwrap().path();
            // Folders (fixtures/components) and macOS `._*` files are not timelines.
            if path.extension().is_none_or(|e| e != "json") || path.file_name().is_some_and(|n| n.to_string_lossy().starts_with("._")) {
                continue;
            }
            let raw = std::fs::read_to_string(&path).unwrap();
            // Brand files are not timelines.
            let Ok(mut typed) = serde_json::from_str::<vimmer_dsl::VideoTimeline>(&raw) else { continue };
            let mut expected = Vec::new();
            vimmer_scheduler::localize::for_each_asset_path(&mut typed, &mut |p| expected.push(p.clone()));
            let mut value: Value = serde_json::from_str(&raw).unwrap();
            let mut got = Vec::new();
            for_each_asset(&mut value, &mut |p, _| got.push(p.clone()));
            assert_eq!(got, expected, "{}", path.display());
            checked += 1;
            paths += got.len();
        }
        assert!(checked >= 15 && paths >= 20, "{checked} fixtures, {paths} paths");
    }

    #[test]
    fn names_the_user_and_rewrites_in_place() {
        let mut t: Value = serde_json::from_str(
            r#"{"scenes":[{"id":"intro","image":"assets/a.png","image_fit":"cover",
                 "layers":[{"kind":"text","src":"not-an-asset"},{"kind":"icon","src":"assets/i.svg"}]},
                {"image":null,"sfx":[{"src":"assets/pop.wav"}]}],
                "music":{"source":"assets/m.mp3","volume":0.5},
                "voiceover":[{"id":"v","source":"assets/recordings/vo.wav","start_ms":0}],
                "brand":{"fonts":{"body":{"family":"B","src":"assets/f.woff2"}},"logo":{"src":"assets/logo.png"}}}"#,
        )
        .unwrap();
        let mut seen = Vec::new();
        for_each_asset(&mut t, &mut |p, user| {
            seen.push(format!("{user}:{p}"));
            *p = format!("x/{p}");
        });
        assert_eq!(
            seen,
            [
                "intro:assets/a.png",
                "intro:assets/i.svg",
                "scene 2:assets/pop.wav",
                "Music:assets/m.mp3",
                "Voice-over:assets/recordings/vo.wav",
                "Brand:assets/f.woff2",
                "Brand:assets/logo.png"
            ]
        );
        assert_eq!(t["scenes"][0]["image"], "x/assets/a.png");
        assert_eq!(t["scenes"][0]["layers"][0]["src"], "not-an-asset");
        assert_eq!(t["scenes"][0]["image_fit"], "cover");
        assert_eq!(t["music"]["volume"], 0.5);
    }
}
