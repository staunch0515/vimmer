//! "Save to my library…" and the user's own scenes in the desktop app.
//!
//! One scene of the open video becomes a library scene of the user's own
//! (`vimmer_storyboard::scene_save`): the editor asks for Vimmer's proposal (`propose_scene_save`)
//! with the timeline as it is now, shows it for review (fields, colour roles, a before/after
//! preview), and saves it with the user's corrections (`save_scene_to_library`). User scenes live
//! in `My scenes/` inside the projects folder, next to `My templates/`, one folder per scene in
//! the built-in library's own format (shared by copying a folder). "+ Scene" lists them under
//! "My scenes" (`scene_templates::scene_library`, ids `my:<folder>`), and they are inserted, filled
//! and fitted exactly like built-in scenes (`scene_templates::find` resolves both). A folder there
//! that is not a usable scene is listed with the reason and never breaks the picker.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tauri::{AppHandle, Manager};
use vimmer_storyboard::scene_save::{self, SceneChoices, SceneProposal, CATEGORY, USER_SCENES_DIR};
use vimmer_storyboard::scene_template::{self, Fit, SceneTemplate};
use vimmer_storyboard::template_previews::{scene_preview_args, scene_thumb_args};
use vimmer_storyboard::template_save::{Broken, ProjectInfo};

use crate::scene_templates::SceneTemplateView;
use crate::studio::{blocking, studio, Studio};

/// The id prefix of a user scene in the picker.
pub const MINE: &str = "my:";

/// The user scenes folder of a studio: `My scenes/` in its projects folder.
pub fn root_of(studio: &Studio) -> PathBuf {
    studio.root().join(USER_SCENES_DIR)
}

/// The folder name of a user scene id (`my:<folder>`), checked: a name, never a path.
pub fn folder_of(id: &str) -> Option<&str> {
    let f = id.strip_prefix(MINE)?;
    (!f.is_empty() && !f.starts_with('-') && f.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')).then_some(f)
}

/// A user scene as the picker shows it: under "My scenes", its picture drawn from the scene
/// itself when it has no picture file.
pub fn view(t: &SceneTemplate) -> SceneTemplateView {
    let mut v = crate::scene_templates::view(t);
    let folder = t.dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    v.id = format!("{MINE}{folder}");
    v.mine = true;
    v.category = CATEGORY.into();
    for (f, variant) in v.formats.iter_mut() {
        if variant.thumb.is_none() {
            variant.still = t.fill(*f, &Map::new(), &Fit::none()).ok().map(|filled| filled.scene);
        }
    }
    v
}

/// The user scenes of `root`, and the folders there that are not usable.
pub fn list(root: &Path) -> (Vec<SceneTemplateView>, Vec<Broken>) {
    let (found, broken) = scene_save::list_user(root);
    (found.iter().map(view).collect(), broken)
}

fn parse(timeline_json: &str) -> Result<Value, String> {
    let v: Value = serde_json::from_str(timeline_json).map_err(|e| format!("The timeline is not valid JSON: {e}"))?;
    if !v["scenes"].is_array() {
        return Err("The timeline has no scenes".into());
    }
    Ok(v)
}

fn project_name(dir: &Path) -> String {
    crate::studio::read_meta(dir).map(|m| m.name).unwrap_or_default()
}

/// What the review gets.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposalView {
    pub proposal: SceneProposal,
    /// Where the scene will be saved.
    pub folder: String,
    /// The project's render, when nothing changed since it was made: the scene's picture and
    /// moving preview are cut from it.
    pub render: Option<String>,
}

pub fn propose(studio: &Studio, dir: &str, timeline_json: &str, scene_id: &str) -> Result<ProposalView, String> {
    let project = studio.project(dir)?;
    let timeline = scene_save::with_paths(parse(timeline_json)?, &project);
    let proposal = scene_save::propose(&timeline, scene_id, &ProjectInfo { name: project_name(&project) })?;
    Ok(ProposalView {
        proposal,
        folder: root_of(studio).display().to_string(),
        render: crate::my_templates::fresh_render(&project).map(|p| p.display().to_string()),
    })
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveArgs {
    pub dir: String,
    pub timeline_json: String,
    pub scene_id: String,
    #[serde(default)]
    pub choices: SceneChoices,
    /// Where the scene starts in the video (ms), for its picture from the render.
    #[serde(default)]
    pub start_ms: Option<u64>,
    /// The video in the editor is the one saved (so the render shows it).
    #[serde(default)]
    pub saved: bool,
}

/// What saving gives the editor.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedView {
    pub scene: SceneTemplateView,
    pub fields: usize,
    pub adapt: bool,
    pub notes: Vec<String>,
}

/// The scene's picture and moving preview, cut from the project's render where the scene is.
fn make_pictures(ffmpeg: &Path, video: &Path, start_ms: u64, t: &SceneTemplate) -> Vec<String> {
    let mut notes = Vec::new();
    let run = |args: Vec<String>| Command::new(ffmpeg).args(args).output().is_ok_and(|o| o.status.success());
    for f in &t.meta.formats {
        let portrait = *f == scene_template::Format::Portrait;
        if !run(scene_thumb_args(video, start_ms + t.poster_ms(*f), portrait, &t.dir.join(f.thumb_file()))) {
            let _ = std::fs::remove_file(t.dir.join(f.thumb_file()));
            notes.push("The picture could not be cut from the render; the picker draws the scene instead.".into());
        }
        if !run(scene_preview_args(video, start_ms, t.duration_ms(*f).saturating_sub(40), portrait, &t.dir.join(f.preview_file()))) {
            let _ = std::fs::remove_file(t.dir.join(f.preview_file()));
            notes.push("The moving preview could not be cut from the render.".into());
        }
    }
    notes
}

pub fn save(studio: &Studio, args: &SaveArgs) -> Result<SavedView, String> {
    let project = studio.project(&args.dir)?;
    let timeline = scene_save::with_paths(parse(&args.timeline_json)?, &project);
    let p = scene_save::apply(scene_save::propose(&timeline, &args.scene_id, &ProjectInfo { name: project_name(&project) })?, &args.choices);
    let root = root_of(studio);
    let (t, saved) = scene_save::save(&p, &timeline, &project, &root)?;
    let mut notes = Vec::new();
    match (crate::my_templates::fresh_render(&project), args.start_ms) {
        (Some(video), Some(start)) if args.saved => notes.extend(make_pictures(&studio.ffmpeg, &video, start, &t)),
        _ => notes.push("The picker draws this scene's picture from the scene itself. Render the video before saving a scene to give it a moving preview too.".into()),
    }
    let t = scene_template::load(&t.dir).map_err(|e| e.to_string())?;
    Ok(SavedView { scene: view(&t), fields: saved.fields, adapt: saved.adapt, notes })
}

pub fn rename(root: &Path, id: &str, name: &str) -> Result<SceneTemplateView, String> {
    let folder = folder_of(id).ok_or("Only your own scenes can be renamed.")?;
    scene_save::rename_user(&root.join(folder), name).map(|t| view(&t))
}

pub fn trash(studio: &Studio, root: &Path, id: &str) -> Result<(), String> {
    let folder = folder_of(id).ok_or("Only your own scenes can be deleted.")?;
    let dir = root.join(folder);
    if !dir.is_dir() {
        return Err(format!("{folder} is not in {}", root.display()));
    }
    (studio.trash)(&dir)
}

#[tauri::command]
pub async fn propose_scene_save(app: AppHandle, dir: String, timeline_json: String, scene_id: String) -> Result<ProposalView, String> {
    let studio = studio(&app)?;
    blocking(move || propose(&studio, &dir, &timeline_json, &scene_id)).await
}

#[tauri::command]
pub async fn save_scene_to_library(app: AppHandle, args: SaveArgs) -> Result<SavedView, String> {
    let studio = studio(&app)?;
    let _ = app.asset_protocol_scope().allow_directory(root_of(&studio), true);
    blocking(move || save(&studio, &args)).await
}

#[tauri::command]
pub async fn rename_my_scene(app: AppHandle, id: String, name: String) -> Result<SceneTemplateView, String> {
    let studio = studio(&app)?;
    blocking(move || rename(&root_of(&studio), &id, &name)).await
}

#[tauri::command]
pub async fn trash_my_scene(app: AppHandle, id: String) -> Result<(), String> {
    let studio = studio(&app)?;
    blocking(move || trash(&studio, &root_of(&studio), &id)).await
}

/// Shows the user scenes folder (or one scene's folder) in Finder; makes the folder first.
#[tauri::command]
pub async fn reveal_my_scenes(app: AppHandle, id: Option<String>) -> Result<(), String> {
    let studio = studio(&app)?;
    blocking(move || {
        let root = root_of(&studio);
        std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let target = match id.as_deref().and_then(folder_of) {
            Some(f) => root.join(f),
            None => root,
        };
        Command::new("open").arg("-R").arg(&target).status().map_err(|e| e.to_string())?;
        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::tests::Fixture;
    use crate::templates::{create, templates_dir};
    use serde_json::json;

    #[test]
    fn a_scene_saved_to_my_library_is_listed_inserted_renamed_and_deleted() {
        let fx = Fixture::new("my-scenes");
        let studio = &fx.studio;
        let made = create(studio, &templates_dir(), "product-intro", "Launch", &Map::new(), None).unwrap();
        let text = std::fs::read_to_string(Path::new(&made.dir).join("timeline.json")).unwrap();
        let timeline: Value = serde_json::from_str(&text).unwrap();
        let scene = timeline["scenes"][2]["id"].as_str().unwrap().to_string();

        let view = propose(studio, &made.dir, &text, &scene).unwrap();
        assert!(view.folder.ends_with("My scenes"));
        let p = serde_json::to_value(&view.proposal).unwrap();
        assert!(p["colors"].as_array().unwrap().iter().all(|c| c["sites"][0]["contrast"]["keep"].is_string()), "camelCase, every role's colour");
        assert!(p["fields"].as_array().unwrap().len() >= 2);

        let args = SaveArgs { dir: made.dir.clone(), timeline_json: text.clone(), scene_id: scene.clone(), choices: SceneChoices { name: Some("Feature card".into()), adapt: Some(true), ..Default::default() }, start_ms: Some(0), saved: true };
        let saved = save(studio, &args).unwrap();
        assert_eq!((saved.scene.id.as_str(), saved.scene.name.as_str(), saved.scene.category.as_str()), ("my:my-feature-card", "Feature card", "My scenes"));
        assert!(saved.scene.mine && !saved.scene.fixed_colors && saved.adapt);
        assert!(saved.notes[0].contains("Render the video"), "no render yet: {:?}", saved.notes);
        let root = root_of(studio);
        assert!(root.join("my-feature-card/scene-template.json").is_file());
        assert!(!crate::scene_templates::library_dir().join("my-feature-card").exists(), "never into the app's own library");
        // No picture: the picker draws it.
        let variant = &saved.scene.formats[&scene_template::Format::Landscape];
        assert!(variant.thumb.is_none() && variant.still.as_ref().is_some_and(|s| s["layers"].is_array()));

        // In "+ Scene", with the built-in ones; a broken folder is reported, not fatal.
        std::fs::create_dir_all(root.join("my-broken")).unwrap();
        let lib = crate::scene_templates::library(&crate::scene_templates::library_dir(), Some(&root), &text, Some(2)).unwrap();
        assert!(lib.templates.iter().any(|t| t.id == "my:my-feature-card" && t.mine));
        assert!(lib.templates.iter().filter(|t| !t.mine).count() >= 18);
        assert_eq!(lib.problems.iter().map(|b| b.folder.as_str()).collect::<Vec<_>>(), ["my-broken"]);

        // Inserted like any library scene, plain and as a master.
        let filled = crate::scene_templates::fill(studio, &crate::scene_templates::library_dir(), &made.dir, "my:my-feature-card", &Map::new(), &text, Some(2), false).unwrap();
        assert_eq!(filled.scene["id"], "my-feature-card");
        let first = saved.scene.slots.iter().find(|s| s.kind == vimmer_storyboard::template::SlotKind::Text && !s.spoken).unwrap().id.clone();
        let m = crate::scene_templates::fill(studio, &crate::scene_templates::library_dir(), &made.dir, "my:my-feature-card", json!({first.clone(): "Fast"}).as_object().unwrap(), &text, Some(2), true).unwrap();
        assert_eq!(m.scene["values"][&first], "Fast");
        assert_eq!(m.master.unwrap()["id"], "my-feature-card");
        assert!(crate::scene_templates::fill(studio, &crate::scene_templates::library_dir(), &made.dir, "my:../x", &Map::new(), &text, None, false).is_err());

        // Rename and delete only one's own.
        assert_eq!(rename(&root, "my:my-feature-card", "Card").unwrap().name, "Card");
        assert!(rename(&root, "quote", "Mine").unwrap_err().contains("Only your own"));
        assert!(trash(studio, &root, "quote").unwrap_err().contains("Only your own"));
        trash(studio, &root, "my:my-feature-card").unwrap();
        assert!(!root.join("my-feature-card").exists());
        assert!(list(&root).0.is_empty());
    }
}
