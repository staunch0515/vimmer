//! The scene library in the desktop app: "+ Scene" lists ready-made scenes and inserts one.
//!
//! A scene template (`vimmer_storyboard::scene_template`) is a folder under
//! `<repository>/scene-templates`. The editor asks for the library with the open timeline and
//! where the new scene goes (`scene_library`): the templates, and what a scene inserted there takes
//! from the video (background, accent). Then it asks for the filled scene (`fill_scene_template`):
//! the shell fills it, fits it to the video, gives it a free id and copies the template's own files
//! into the project (never over a file that is there). The editor inserts the scene itself, as one
//! undo step.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Map, Value};
use tauri::{AppHandle, Manager};
use vimmer_storyboard::scene_template::{self, Fit, Format, LookName, SceneTemplate};
use vimmer_storyboard::template::Slot;

use crate::studio::{blocking, studio, Studio};

/// Where the library is: `$VIMMER_SCENE_TEMPLATES`, else the repository's `scene-templates/`.
pub fn library_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("VIMMER_SCENE_TEMPLATES").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    if let Some(dir) = crate::runtime::bundled("scene-templates") {
        return dir;
    }
    let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scene-templates");
    here.canonicalize().unwrap_or(here)
}

/// One format's version of a scene template, as the picker shows it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneVariant {
    pub duration_ms: u64,
    /// `thumb-<format>.jpg` / `preview-<format>.mp4` (absolute paths; served by the asset protocol).
    pub thumb: Option<String>,
    pub preview: Option<String>,
    /// A scene of the user's without a picture: the scene filled with its examples in its own
    /// look, which the picker draws as its picture (files relative to `dir`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub still: Option<Value>,
}

/// A scene template as the picker shows it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneTemplateView {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub description: String,
    pub category: String,
    /// The template's own look (`dark` / `light`), used when the video says nothing.
    pub look: LookName,
    pub slots: Vec<Slot>,
    /// Its versions by format (`landscape`, `portrait`); only these formats are offered.
    pub formats: std::collections::BTreeMap<Format, SceneVariant>,
    /// One of the user's own scenes (`My scenes`): it can be renamed and deleted.
    pub mine: bool,
    /// It keeps its own colours (does not follow the video).
    pub fixed_colors: bool,
    /// Its folder (absolute), where its files are.
    pub dir: String,
}

pub fn view(t: &SceneTemplate) -> SceneTemplateView {
    SceneTemplateView {
        id: t.meta.id.clone(),
        name: t.meta.name.clone(),
        summary: t.meta.summary.clone(),
        description: t.meta.description.clone(),
        category: t.meta.category.clone(),
        look: t.meta.look,
        slots: t.meta.slots.clone(),
        formats: t
            .meta
            .formats
            .iter()
            .map(|f| {
                let p = |o: Option<PathBuf>| o.map(|p| p.display().to_string());
                (*f, SceneVariant { duration_ms: t.duration_ms(*f), thumb: p(t.thumb(*f)), preview: p(t.preview(*f)), still: None })
            })
            .collect(),
        mine: false,
        fixed_colors: t.meta.fixed_colors,
        dir: t.dir.display().to_string(),
    }
}

/// The library for a timeline: every template (the editor shows those of the timeline's format)
/// and what a scene inserted after scene `after` takes from the video.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneLibrary {
    pub templates: Vec<SceneTemplateView>,
    pub format: Format,
    pub fit: Fit,
    /// Folders of `My scenes` that are not usable scenes, with the reason.
    pub problems: Vec<vimmer_storyboard::template_save::Broken>,
    /// Where the user's scenes are.
    pub mine: Option<String>,
}

/// A filled scene, ready for the editor to insert.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilledScene {
    /// The scene; inserted as a master, its first instance (`{id, master, values}`).
    pub scene: Value,
    /// Inserted as a master: the master (`{id, name, slots, scene}`) for `components.scenes`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub master: Option<Value>,
    pub look: LookName,
    pub accent: Option<String>,
    /// The template's files copied into the project now (relative paths).
    pub copied: Vec<String>,
}

fn parse(timeline_json: &str) -> Result<Value, String> {
    let v: Value = serde_json::from_str(timeline_json).map_err(|e| format!("The timeline is not valid JSON: {e}"))?;
    if !v["scenes"].is_array() {
        return Err("The timeline has no scenes".into());
    }
    Ok(v)
}

pub fn library(root: &Path, user: Option<&Path>, timeline_json: &str, after: Option<usize>) -> Result<SceneLibrary, String> {
    let timeline = parse(timeline_json)?;
    let mut templates: Vec<SceneTemplateView> = scene_template::list(root).0.iter().map(view).collect();
    let mut problems = Vec::new();
    if let Some(user) = user {
        let (mine, broken) = crate::my_scenes::list(user);
        templates.extend(mine);
        problems = broken;
    }
    Ok(SceneLibrary {
        templates,
        format: Format::of(&timeline),
        fit: scene_template::fit(&timeline, after),
        problems,
        mine: user.map(|u| u.display().to_string()),
    })
}

/// The scene template `id`: a folder of `root`, or `my:<folder>` of the user's scenes `user`.
/// The id is a folder name, never a path.
pub fn find(root: &Path, user: Option<&Path>, id: &str) -> Result<SceneTemplate, String> {
    if let Some(folder) = id.strip_prefix(crate::my_scenes::MINE) {
        let user = user.ok_or("Your scenes are not available here.")?;
        let folder = crate::my_scenes::folder_of(id).ok_or_else(|| format!("`{folder}` is not one of your scenes"))?;
        return scene_template::load(&user.join(folder)).map_err(|e| e.to_string());
    }
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
        return Err(format!("`{id}` is not a scene template"));
    }
    scene_template::load(&root.join(id)).map_err(|e| e.to_string())
}

/// Template `id` filled with `values` for the timeline of project `dir`, after scene `after`; its
/// files copied into the project. Nothing is copied when a value does not fit. `as_master`: the
/// scene becomes a scene master of the video (its slots left to fill) and its first instance.
#[allow(clippy::too_many_arguments)]
pub fn fill(studio: &Studio, root: &Path, dir: &str, id: &str, values: &Map<String, Value>, timeline_json: &str, after: Option<usize>, as_master: bool) -> Result<FilledScene, String> {
    let project = studio.project(dir)?;
    let t = find(root, Some(&crate::my_scenes::root_of(studio)), id)?;
    let timeline = parse(timeline_json)?;
    let made = if as_master {
        let m = t.fill_master(&timeline, after, values).map_err(|e| e.to_string())?;
        FilledScene { scene: m.scene, master: Some(m.master), look: m.look, accent: m.accent, copied: Vec::new() }
    } else {
        let f = t.fill_into(&timeline, after, values).map_err(|e| e.to_string())?;
        FilledScene { scene: f.scene, master: None, look: f.look, accent: f.accent, copied: Vec::new() }
    };
    let copied = t.copy_assets(&project).map_err(|e| format!("Could not copy the scene's files: {e}"))?;
    Ok(FilledScene { copied, ..made })
}

#[tauri::command]
pub async fn scene_library(app: AppHandle, timeline_json: String, after: Option<usize>) -> Result<SceneLibrary, String> {
    // The picker shows each template's picture and preview through the asset protocol.
    let _ = app.asset_protocol_scope().allow_directory(library_dir(), true);
    let user = studio(&app).ok().map(|s| crate::my_scenes::root_of(&s));
    if let Some(u) = &user {
        let _ = app.asset_protocol_scope().allow_directory(u, true);
    }
    blocking(move || library(&library_dir(), user.as_deref(), &timeline_json, after)).await
}

#[tauri::command]
pub async fn fill_scene_template(
    app: AppHandle,
    dir: String,
    template_id: String,
    values: Map<String, Value>,
    timeline_json: String,
    after: Option<usize>,
    as_master: Option<bool>,
) -> Result<FilledScene, String> {
    let studio = studio(&app)?;
    let project = dir.clone();
    let as_master = as_master.unwrap_or(false);
    let made = blocking(move || fill(&studio, &library_dir(), &dir, &template_id, &values, &timeline_json, after, as_master)).await?;
    if !made.copied.is_empty() {
        crate::media::refresh_in_background(&app, project);
    }
    Ok(made)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn timeline(w: u32, h: u32) -> String {
        json!({"fps": 30, "resolution": {"width": w, "height": h}, "subtitles": [], "scenes": [
            {"id": "intro", "duration_ms": 3000, "text": null, "highlights": [], "image": null, "motion": "static", "audio": null,
             "layers": [{"id": "bg", "kind": "shape", "x": 0, "y": 0, "width": 1, "height": 1, "fill": "#f4efe6", "z": -10},
                        {"id": "n", "kind": "text", "x": 0.1, "y": 0.1, "width": 0.3, "text": "01", "font_size": 0.1, "color": "#d9381e"}]},
            {"id": "quote", "duration_ms": 3000, "text": "Hi", "highlights": [], "image": null, "motion": "static", "audio": null}]})
        .to_string()
    }

    #[test]
    fn the_library_lists_the_shipped_scenes_and_what_a_new_scene_takes_from_the_video() {
        let lib = library(&library_dir(), None, &timeline(1080, 1920), Some(0)).unwrap();
        assert!(lib.templates.len() >= 18, "{}", lib.templates.len());
        assert_eq!(lib.format, Format::Portrait);
        assert_eq!((lib.fit.bg.as_deref(), lib.fit.accent.as_deref()), (Some("#f4efe6"), Some("#d9381e")));
        let text = serde_json::to_value(&lib).unwrap();
        let first = &text["templates"][0];
        assert!(first["formats"].is_object() && first["category"].is_string(), "{first}");
        assert_eq!(text["fit"]["accentFrom"], "video", "camelCase for the editor: {}", text["fit"]);
        // Each shipped version brings its picture and preview.
        for t in &lib.templates {
            for (f, v) in &t.formats {
                assert!(v.thumb.as_deref().is_some_and(|p| Path::new(p).is_file()), "{} {f:?}: no thumb", t.id);
                assert!(v.preview.as_deref().is_some_and(|p| p.ends_with(&format!("preview-{}.mp4", f.name()))), "{} {f:?}", t.id);
                assert!(v.duration_ms >= 2000);
            }
        }
        // Some are for one format only.
        assert!(lib.templates.iter().any(|t| !t.formats.contains_key(&Format::Portrait)));
        assert!(library(&library_dir(), None, "{}", None).unwrap_err().contains("no scenes"));
    }

    #[test]
    fn a_filled_scene_fits_the_video_gets_a_free_id_and_brings_its_files() {
        let fixture = crate::studio::tests::Fixture::new("scene-library");
        let made = crate::templates::create(&fixture.studio, &crate::templates::templates_dir(), "tips-list", "", &Map::new(), None).unwrap();
        let tl = timeline(1080, 1920);
        let quote = fill(&fixture.studio, &library_dir(), &made.dir, "quote", &Map::new(), &tl, Some(0), false).unwrap();
        assert_eq!(quote.scene["id"], "quote-2", "`quote` is taken");
        assert_eq!(quote.look, LookName::Light, "after a light scene");
        assert_eq!(quote.accent.as_deref(), Some("#d9381e"), "the video's accent");
        assert!(quote.scene.get("narration").is_none());
        assert!(quote.copied.is_empty());
        // A picture scene copies its placeholder once, into its own place.
        let values = json!({"caption": "The harbour at dawn", "narration": "We got there just in time."});
        let photo = fill(&fixture.studio, &library_dir(), &made.dir, "full-photo", values.as_object().unwrap(), &tl, None, false).unwrap();
        assert_eq!(photo.copied, ["assets/scene-library/full-photo/photo.jpg"]);
        assert!(PathBuf::from(&made.dir).join("assets/scene-library/full-photo/photo.jpg").is_file());
        assert_eq!(photo.scene["narration"]["text"], "We got there just in time.");
        let again = fill(&fixture.studio, &library_dir(), &made.dir, "full-photo", &Map::new(), &tl, None, false).unwrap();
        assert!(again.copied.is_empty(), "never over a file");
        // A 16:9-only scene is refused in 9:16; a value that does not fit names its field; bad ids.
        assert!(fill(&fixture.studio, &library_dir(), &made.dir, "feature-left", &Map::new(), &tl, None, false).unwrap_err().contains("no portrait version"));
        let long = json!({"quote": "x".repeat(300)});
        assert!(fill(&fixture.studio, &library_dir(), &made.dir, "quote", long.as_object().unwrap(), &tl, None, false).unwrap_err().starts_with("Quote: is 300 characters"));
        assert!(fill(&fixture.studio, &library_dir(), &made.dir, "../quote", &Map::new(), &tl, None, false).unwrap_err().contains("is not a scene template"));
        assert!(fill(&fixture.studio, &library_dir(), "/tmp/not-a-project", "quote", &Map::new(), &tl, None, false).is_err());
        // As a master: the master with the template's slots (less the accent), the instance with the values.
        let m = fill(&fixture.studio, &library_dir(), &made.dir, "full-photo", values.as_object().unwrap(), &tl, None, true).unwrap();
        let master = m.master.unwrap();
        assert_eq!((master["id"].as_str(), m.scene["master"].as_str(), m.scene["id"].as_str()), (Some("full-photo"), Some("full-photo"), Some("full-photo")));
        assert_eq!(m.scene["values"]["caption"], "The harbour at dawn");
        assert!(master["slots"].as_array().unwrap().iter().all(|s| s["id"] != "accent_color"));
        assert!(serde_json::to_string(&master["scene"]).unwrap().contains("[[caption]]"));
        assert!(fill(&fixture.studio, &library_dir(), &made.dir, "quote", long.as_object().unwrap(), &tl, None, true).unwrap_err().starts_with("Quote: is 300 characters"));
    }
}
