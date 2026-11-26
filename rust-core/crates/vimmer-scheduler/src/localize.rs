//! Asset files that live outside the renderer's public dir (a Studio project's `assets/`, a file
//! next to the timeline).
//!
//! Everything after this pass reads assets as paths relative to `public_dir`: the scheduler joins
//! them for ffmpeg, and Remotion serves only that folder. So a file found in one of
//! [`SchedulerConfig::asset_dirs`] is *staged*: hard-linked (copied when a link is not possible)
//! to `public/generated/project/<content key>/<file name>`, and the timeline's path is rewritten
//! to that place. A path that is not found in an asset dir is left exactly as it is, so a
//! timeline whose files are all in `public/` goes through unchanged.
//!
//! The staged name depends on the file's content only, so the same file is staged once however
//! many renders, projects or copies of a project use it, and the caches keyed by path (images,
//! video clips, beats) keep hitting. `generated/project/` can be deleted at any time; the next
//! render stages what it needs again.

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use vimmer_dsl::VideoTimeline;

use crate::run::{SchedulerConfig, SchedulerError};

/// Where staged files go, under the public dir.
pub const STAGE_DIR: &str = "generated/project";

/// Calls `f` on every asset path of the timeline: every field
/// [`vimmer_dsl::media_ref::for_each_media_ref`] visits, in its order.
pub fn for_each_asset_path(timeline: &mut VideoTimeline, f: &mut dyn FnMut(&mut String)) {
    vimmer_dsl::media_ref::for_each_media_ref(timeline, &mut |_, path| f(path));
}

/// The project folder of a config: the first of `asset_dirs` that has a media list.
pub fn project_with_manifest(dirs: &[PathBuf]) -> Option<&Path> {
    dirs.iter()
        .map(PathBuf::as_path)
        .find(|d| d.join(vimmer_media::MANIFEST_FILE).is_file())
}

/// The prepare stage's first step: every `asset:<id>` reference becomes the current path of its
/// file (`docs/P1-接口约定.md` section 3), so everything after it — staging, measuring,
/// resolving, checking, rendering — sees paths exactly as before ids existed. The media list is
/// read from the first of `dirs` that has one (a project's folder: `cfg.asset_dirs`).
///
/// A timeline without ids is not touched and nothing is read. When a file is not where the list
/// says (renamed or moved outside the app), the list is brought in line with the folder in
/// memory first (a renamed file keeps its id when its content key matches); the list on disk is
/// left to the app. Returns `(reference, path)` for every id resolved, and adds a note for each
/// file found under a new name. Fails with [`SchedulerError::AssetRefs`] naming every reference
/// that cannot be resolved.
pub fn resolve_asset_ids(
    timeline: &mut VideoTimeline,
    dirs: &[PathBuf],
    notes: &mut Vec<String>,
) -> Result<Vec<(String, String)>, SchedulerError> {
    let (done, errors) = resolve_asset_refs(timeline, dirs, notes);
    if errors.is_empty() {
        return Ok(done);
    }
    let mut messages: Vec<String> = Vec::new();
    for e in errors {
        let m = e.to_string();
        if !messages.contains(&m) {
            messages.push(m);
        }
    }
    Err(SchedulerError::AssetRefs(messages))
}

/// [`resolve_asset_ids`] that resolves what it can and returns the references it could not
/// resolve (left as they are) instead of failing: for `resolve_without_render`, which reports
/// them as problems.
pub fn resolve_asset_refs(
    timeline: &mut VideoTimeline,
    dirs: &[PathBuf],
    notes: &mut Vec<String>,
) -> (Vec<(String, String)>, Vec<vimmer_dsl::media_ref::RefError>) {
    use vimmer_dsl::media_ref::{asset_id, media_refs, resolve_ids};
    let wanted: Vec<String> = media_refs(timeline)
        .into_iter()
        .filter_map(|(_, r)| asset_id(&r).map(String::from))
        .collect();
    if wanted.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let project = project_with_manifest(dirs);
    let manifest = project.and_then(|dir| match vimmer_media::read_manifest(dir) {
        vimmer_media::ManifestRead::Read(m) => Some(m),
        _ => None,
    });
    let mut index = manifest.as_ref().zip(project).map(|(m, dir)| m.index(Some(dir)));
    if let (Some(dir), Some(before)) = (project, &manifest) {
        let lost = wanted
            .iter()
            .any(|id| index.as_ref().and_then(|i| i.get(id)).is_none_or(|e| e.missing));
        if lost {
            // Follow renames and moves made outside the app, without writing the list.
            let now = before.assets.iter().map(|e| e.modified_ms).max().unwrap_or(0);
            if let Ok((fresh, _)) = vimmer_media::refresh_manifest(
                dir,
                &mut |p| vimmer_media::quick_fingerprint(p).ok(),
                &mut |_, _| vimmer_media::Probed::default(),
                now,
                false,
            ) {
                for id in &wanted {
                    let (Some(old), Some(new)) = (before.entry(id), fresh.entry(id)) else { continue };
                    if old.path != new.path && !new.missing {
                        notes.push(format!(
                            "assets: `asset:{id}` was `{}` and is now `{}` (the project's media list is updated when the project is opened in the app)",
                            old.path, new.path
                        ));
                    }
                }
                index = Some(fresh.index(Some(dir)));
            }
        }
    }
    match resolve_ids(timeline, index.as_ref()) {
        Ok(done) => (done, Vec::new()),
        Err(errors) => {
            // What could be resolved was; list those too.
            let done = wanted_pairs(&wanted, index.as_ref());
            (done, errors)
        }
    }
}

/// `(asset:id, path)` for the ids of `wanted` the index resolves.
fn wanted_pairs(wanted: &[String], index: Option<&vimmer_dsl::media_ref::MediaIndex>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for id in wanted {
        let r = vimmer_dsl::media_ref::asset_ref(id);
        if let Ok(path) = vimmer_dsl::media_ref::path_of(&r, index) {
            if !out.iter().any(|(from, _)| *from == r) {
                out.push((r, path));
            }
        }
    }
    out
}

/// True for a path this pass may resolve: relative, not empty, not a URL.
pub fn is_local_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with("http://")
        && !path.starts_with("https://")
        && !Path::new(path).is_absolute()
}

/// The file `rel` names in the asset dirs, or `None` when the public dir's file (or nothing)
/// should be used. With `asset_dirs_first` an asset dir wins over the public dir; without it the
/// asset dirs only supply what the public dir lacks.
pub fn find_in_asset_dirs(rel: &str, cfg: &SchedulerConfig) -> Option<PathBuf> {
    if !is_local_relative(rel) || cfg.asset_dirs.is_empty() {
        return None;
    }
    if !cfg.asset_dirs_first && cfg.public_dir.join(rel).is_file() {
        return None;
    }
    cfg.asset_dirs
        .iter()
        .map(|dir| dir.join(rel))
        .find(|p| p.is_file())
}

/// Stages every asset found in `cfg.asset_dirs` and rewrites its path. Returns how many
/// different files were staged or reused.
pub fn stage_assets(
    timeline: &mut VideoTimeline,
    cfg: &SchedulerConfig,
    notes: &mut Vec<String>,
) -> Result<usize, SchedulerError> {
    if cfg.asset_dirs.is_empty() {
        return Ok(0);
    }
    let mut staged: HashMap<String, String> = HashMap::new();
    let mut failure: Option<SchedulerError> = None;
    for_each_asset_path(timeline, &mut |path| {
        if failure.is_some() {
            return;
        }
        if let Some(done) = staged.get(path.as_str()) {
            *path = done.clone();
            return;
        }
        let Some(found) = find_in_asset_dirs(path, cfg) else {
            return;
        };
        if cfg.asset_dirs_first && cfg.public_dir.join(path.as_str()).is_file() {
            notes.push(format!(
                "assets: `{path}` is taken from {} (a file of the same path in the renderer's public folder is not used)",
                found.display()
            ));
        }
        match stage_file(&found, &cfg.public_dir) {
            Ok(public_rel) => {
                staged.insert(path.clone(), public_rel.clone());
                *path = public_rel;
            }
            Err(e) => failure = Some(SchedulerError::Io(e)),
        }
    });
    match failure {
        Some(e) => Err(e),
        None => Ok(staged.len()),
    }
}

/// Stages a project's files for `vimmer check` the way a project render does (a project file
/// wins over the public dir's), so the check reads the same files the render will. Returns each
/// staged path with the path the timeline named, so findings can name files as the user wrote
/// them. Only plain relative paths are staged (see `vimmer_dsl::validation::asset_path_problem`):
/// a path written with `/`, `~`, `..` or a scheme stays as it is and is still reported. A path
/// whose file is not in the project, or cannot be staged, also stays as it is.
pub fn stage_project_for_check(
    timeline: &mut VideoTimeline,
    project: &Path,
    public_dir: &Path,
) -> Vec<(String, String)> {
    let mut staged: Vec<(String, String)> = Vec::new();
    for_each_asset_path(timeline, &mut |path| {
        if let Some((to, _)) = staged.iter().find(|(_, from)| from == path) {
            *path = to.clone();
            return;
        }
        if vimmer_dsl::validation::asset_path_problem(path).is_some() || !is_local_relative(path) {
            return;
        }
        let file = project.join(path.as_str());
        if !file.is_file() {
            return;
        }
        if let Ok(public_rel) = stage_file(&file, public_dir) {
            staged.push((public_rel.clone(), path.clone()));
            *path = public_rel;
        }
    });
    staged
}

/// Links or copies `source` into the stage dir and returns its public-relative path.
pub fn stage_file(source: &Path, public_dir: &Path) -> std::io::Result<String> {
    let size = fs::metadata(source)?.len();
    let key = format!("{:016x}-{size:x}", content_hash(source)?);
    let name = source
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    let rel = format!("{STAGE_DIR}/{key}/{name}");
    let target = public_dir.join(&rel);
    if fs::metadata(&target).is_ok_and(|m| m.is_file() && m.len() == size) {
        return Ok(rel);
    }
    if let Some(dir) = target.parent() {
        fs::create_dir_all(dir)?;
    }
    let _ = fs::remove_file(&target);
    // Another render may stage the same file at the same moment: go through a private name.
    let tmp = target.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let _ = fs::remove_file(&tmp);
    if fs::hard_link(source, &tmp).is_err() {
        fs::copy(source, &tmp)?;
    }
    fs::rename(&tmp, &target).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })?;
    Ok(rel)
}

/// 64-bit FNV-1a of the file's bytes.
fn content_hash(path: &Path) -> std::io::Result<u64> {
    let mut file = fs::File::open(path)?;
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            return Ok(hash);
        }
        for b in &buf[..n] {
            hash ^= u64::from(*b);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vimmer_dsl::LayerContent;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vimmer-localize-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(path: &Path, body: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }

    const TIMELINE: &str = r##"{"fps":30,"resolution":{"width":1920,"height":1080},
        "scenes":[
          {"id":"a","duration_ms":1000,"image":"assets/pic.png","audio":{"source":"assets/voice.wav"},
           "layers":[{"id":"l","kind":"image","src":"assets/pic.png","x":0,"y":0,"width":0.5,"height":0.5}],
           "sfx":[{"src":"assets/sfx/pop.wav","at_ms":0}]},
          {"id":"b","duration_ms":1000,"image":"https://example.com/x.png","video":{"src":"assets/clips/c.mp4"}}],
        "music":{"source":"assets/music/m.mp3"},
        "voiceover":[{"id":"v1","source":"assets/recordings/vo-1.wav","start_ms":0}],
        "brand":{"fonts":{"heading":{"family":"D","src":"assets/fonts/d.woff2"}},"logo":{"src":"assets/logo.png"}}}"##;

    fn timeline() -> VideoTimeline {
        serde_json::from_str(TIMELINE).unwrap()
    }

    fn cfg(root: &Path) -> SchedulerConfig {
        SchedulerConfig::new(root.join("work"), root.join("out.mp4"), root.join("remotion"))
    }

    #[test]
    fn every_kind_of_asset_path_is_visited() {
        let mut t = timeline();
        let mut seen = Vec::new();
        for_each_asset_path(&mut t, &mut |p| seen.push(p.clone()));
        assert_eq!(
            seen,
            [
                "assets/pic.png",
                "assets/voice.wav",
                "assets/pic.png",
                "assets/sfx/pop.wav",
                "https://example.com/x.png",
                "assets/clips/c.mp4",
                "assets/music/m.mp3",
                "assets/recordings/vo-1.wav",
                "assets/fonts/d.woff2",
                "assets/logo.png"
            ]
        );
    }

    #[test]
    fn without_asset_dirs_or_without_a_hit_nothing_changes() {
        let root = scratch("nohit");
        let before = timeline();
        let mut t = before.clone();
        let mut notes = Vec::new();
        let mut c = cfg(&root);
        assert_eq!(stage_assets(&mut t, &c, &mut notes).unwrap(), 0);
        c.asset_dirs = vec![root.join("fixtures")];
        assert_eq!(stage_assets(&mut t, &c, &mut notes).unwrap(), 0);
        c.asset_dirs_first = true;
        assert_eq!(stage_assets(&mut t, &c, &mut notes).unwrap(), 0);
        assert_eq!(t, before);
        assert!(notes.is_empty());
        assert!(!c.public_dir.join(STAGE_DIR).exists(), "nothing is created without a hit");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_plain_timeline_keeps_public_files_and_only_fills_missing_ones() {
        let root = scratch("fill");
        let mut c = cfg(&root);
        let local = root.join("mine");
        c.asset_dirs = vec![local.clone()];
        // In both places: public wins. Only next to the timeline: staged.
        write(&c.public_dir.join("assets/pic.png"), b"public");
        write(&local.join("assets/pic.png"), b"local");
        write(&local.join("assets/voice.wav"), b"voice");
        let mut t = timeline();
        let mut notes = Vec::new();
        assert_eq!(stage_assets(&mut t, &c, &mut notes).unwrap(), 1);
        assert_eq!(t.scenes[0].image.as_deref(), Some("assets/pic.png"));
        let voice = t.scenes[0].audio.as_ref().unwrap().source.clone();
        assert!(voice.starts_with("generated/project/") && voice.ends_with("/voice.wav"), "{voice}");
        assert_eq!(fs::read(c.public_dir.join(&voice)).unwrap(), b"voice");
        assert!(notes.is_empty());
        assert_eq!(t.music.as_ref().unwrap().source.as_deref(), Some("assets/music/m.mp3"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_project_file_wins_over_public_with_a_note_and_is_staged_once() {
        let root = scratch("project");
        let mut c = cfg(&root);
        let project = root.join("Project");
        c.asset_dirs = vec![project.clone()];
        c.asset_dirs_first = true;
        write(&c.public_dir.join("assets/pic.png"), b"public");
        write(&project.join("assets/pic.png"), b"project");
        write(&project.join("assets/logo.png"), b"logo");
        let mut t = timeline();
        let mut notes = Vec::new();
        assert_eq!(stage_assets(&mut t, &c, &mut notes).unwrap(), 2);
        let image = t.scenes[0].image.clone().unwrap();
        assert_eq!(fs::read(c.public_dir.join(&image)).unwrap(), b"project");
        let LayerContent::Image(layer) = &t.scenes[0].layers[0].content else { panic!() };
        assert_eq!(layer.src, image, "the same file is staged once");
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("assets/pic.png"), "{notes:?}");
        // URLs and files that exist nowhere in the project are left alone.
        assert_eq!(t.scenes[1].image.as_deref(), Some("https://example.com/x.png"));
        assert_eq!(t.scenes[1].video.as_ref().unwrap().src, "assets/clips/c.mp4");

        // A second render reuses the staged file; a copy of the project maps to the same place.
        let copy = root.join("Project copy");
        write(&copy.join("assets/pic.png"), b"project");
        c.asset_dirs = vec![copy];
        let mut again = timeline();
        stage_assets(&mut again, &c, &mut Vec::new()).unwrap();
        assert_eq!(again.scenes[0].image.as_deref(), Some(image.as_str()));
        // Changed content gets a new place.
        write(&project.join("assets/pic.png"), b"edited!");
        c.asset_dirs = vec![project];
        let mut edited = timeline();
        stage_assets(&mut edited, &c, &mut Vec::new()).unwrap();
        assert_ne!(edited.scenes[0].image.as_deref(), Some(image.as_str()));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_check_stages_plain_project_paths_only_and_says_what_it_renamed() {
        let root = scratch("check");
        let c = cfg(&root);
        let project = root.join("Film");
        write(&project.join("assets/pic.png"), b"project");
        write(&project.join("assets/logo.png"), b"logo");
        write(&project.join("assets/recordings/vo-1.wav"), b"vo");
        write(&c.public_dir.join("assets/pic.png"), b"public");
        let mut t = timeline();
        // Typed by hand: a render may resolve these, but the check must still report them.
        t.scenes[1].video.as_mut().unwrap().src = "../Film/assets/logo.png".into();
        let abs = project.join("assets/logo.png").display().to_string();
        t.brand.as_mut().unwrap().logo.as_mut().unwrap().src = abs.clone();
        let renamed = stage_project_for_check(&mut t, &project, &c.public_dir);
        let image = t.scenes[0].image.clone().unwrap();
        assert!(image.starts_with("generated/project/"), "{image}");
        assert_eq!(fs::read(c.public_dir.join(&image)).unwrap(), b"project", "the project file wins");
        let LayerContent::Image(layer) = &t.scenes[0].layers[0].content else { panic!() };
        assert_eq!(layer.src, image);
        assert_eq!(t.scenes[1].video.as_ref().unwrap().src, "../Film/assets/logo.png");
        assert_eq!(t.brand.as_ref().unwrap().logo.as_ref().unwrap().src, abs);
        assert_eq!(t.scenes[1].image.as_deref(), Some("https://example.com/x.png"));
        assert_eq!(t.music.as_ref().unwrap().source.as_deref(), Some("assets/music/m.mp3"), "not in the project");
        let vo = &t.voiceover[0].source;
        assert!(vo.starts_with("generated/project/"), "{vo}");
        assert_eq!(
            renamed,
            [(image.clone(), "assets/pic.png".to_string()), (vo.clone(), "assets/recordings/vo-1.wav".to_string())]
        );
        let _ = fs::remove_dir_all(root);
    }
}
