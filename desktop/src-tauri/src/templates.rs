//! Video templates in the desktop app: the list, and a new project made from one.
//!
//! A template (`vimmer_storyboard::template`) is a folder under `<repository>/templates`: its
//! slots, a timeline with a placeholder per slot, and its own files. A project made from it is an
//! ordinary project: the timeline with every slot filled (the example where the user gave
//! nothing) and the template's files copied into it.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Map, Value};
use tauri::{AppHandle, Manager};
use vimmer_storyboard::template::{self, Group, Slot, SlotKind, Template};

use crate::studio::{blocking, studio, ProjectSummary, Studio};

/// Where the templates are: `$VIMMER_TEMPLATES`, else the repository's `templates/`.
pub fn templates_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("VIMMER_TEMPLATES").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    if let Some(dir) = crate::runtime::bundled("templates") {
        return dir;
    }
    let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../templates");
    here.canonicalize().unwrap_or(here)
}

/// A template as the New-from-template dialog shows it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateView {
    pub id: String,
    pub name: String,
    pub description: String,
    pub orientation: String,
    pub duration_s: u32,
    pub slots: Vec<Slot>,
    /// One line for the gallery card (empty: the dialog takes the start of the description).
    pub summary: String,
    /// What the template is good for, as short tags.
    pub good_for: Vec<String>,
    /// How many scenes the video has.
    pub scenes: usize,
    /// Its optional and repeated parts (empty: every scene is always there).
    pub groups: Vec<Group>,
    /// How many scenes it has with every group at its least (`scenes` when it has no groups).
    pub min_scenes: usize,
    /// `thumb.jpg` of the template, when it has one (absolute path; served by the asset protocol).
    pub thumb: Option<String>,
    /// `preview.mp4` of the template, when it has one (absolute path).
    pub preview: Option<String>,
    /// One of the user's own templates (`My templates`, made with "Save as template"): it can be
    /// renamed and deleted.
    pub mine: bool,
}

pub fn view(t: &Template) -> TemplateView {
    TemplateView {
        id: t.meta.id.clone(),
        name: t.meta.name.clone(),
        description: t.meta.description.clone(),
        orientation: t.meta.orientation.clone(),
        duration_s: t.meta.duration_s,
        slots: t.meta.slots.clone(),
        summary: t.meta.summary.clone(),
        good_for: t.meta.good_for.clone(),
        scenes: t.scene_count(),
        groups: t.meta.groups.clone(),
        min_scenes: t.min_scene_count(),
        thumb: t.thumb().map(|p| p.display().to_string()),
        preview: t.preview().map(|p| p.display().to_string()),
        mine: false,
    }
}

/// The template `id` of `root`. The id is a folder name, never a path. A user template's id is
/// `my:<folder>`, in the user templates folder (`my_templates`), and works the same everywhere.
pub fn find(root: &Path, id: &str) -> Result<Template, String> {
    if id.starts_with(crate::my_templates::MINE) {
        let mine = crate::my_templates::user_root().ok_or("Your templates folder is not known yet.")?;
        return crate::my_templates::find_in(&mine, id);
    }
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(format!("`{id}` is not a template"));
    }
    template::load(&root.join(id)).map_err(|e| e.to_string())
}

/// A new project named `name` from template `id`: its timeline filled with `values` (slot id to
/// value; a slot left out or blank takes its example; a group's id gives how many of its items
/// are used) and its files copied in.
#[cfg(test)]
pub fn create(studio: &Studio, root: &Path, id: &str, name: &str, values: &Map<String, Value>, engine: Option<&str>) -> Result<ProjectSummary, String> {
    create_with_files(studio, root, id, name, values, &Map::new(), engine)
}

/// [`create`], and `files` (slot id to an absolute path on this computer) puts the user's own picture or clip in
/// an image or video slot: the file is imported into the project like any import (a phone video
/// that needs it is converted), and the slot names it. The placeholder it replaces is not kept.
pub fn create_with_files(
    studio: &Studio,
    root: &Path,
    id: &str,
    name: &str,
    values: &Map<String, Value>,
    files: &Map<String, Value>,
    engine: Option<&str>,
) -> Result<ProjectSummary, String> {
    let t = find(root, id)?;
    let mut picked: Vec<(String, String)> = Vec::new();
    for (slot_id, source) in files {
        let slot = t.slot(slot_id).ok_or_else(|| format!("`{slot_id}` is not one of the template's fields"))?;
        if !matches!(slot.kind, SlotKind::Image | SlotKind::Video) {
            return Err(format!("{}: only a picture or a clip can be chosen as a file", slot.label));
        }
        let source = source.as_str().filter(|s| !s.trim().is_empty()).ok_or_else(|| format!("{}: no file chosen", slot.label))?;
        if !Path::new(source).is_file() {
            return Err(format!("{}: {source} was not found", slot.label));
        }
        picked.push((slot_id.clone(), source.to_string()));
    }
    // Checked before anything is made (the chosen files are checked once they are in).
    let mut filled = t.fill(values).map_err(|e| e.to_string())?;
    crate::prefs::stamp_engine(&mut filled, engine);
    let display = if name.trim().is_empty() { t.meta.name.as_str() } else { name.trim() };
    let json = serde_json::to_string_pretty(&filled).expect("serializes") + "\n";
    let dir = studio.create_with(display, &json, None, "template", None)?;
    t.copy_assets(&dir).map_err(|e| format!("Could not copy the template's files: {e}"))?;
    if !picked.is_empty() {
        let sources: Vec<String> = picked.iter().map(|(_, s)| s.clone()).collect();
        let imported = studio.import_assets(&dir.to_string_lossy(), &sources)?;
        let mut with_files = values.clone();
        for ((slot_id, _), asset) in picked.iter().zip(&imported) {
            with_files.insert(slot_id.clone(), Value::String(asset.path.clone()));
        }
        let mut filled = t.fill(&with_files).map_err(|e| e.to_string())?;
        crate::prefs::stamp_engine(&mut filled, engine);
        let json = serde_json::to_string_pretty(&filled).expect("serializes") + "\n";
        crate::studio::write_atomic(&dir.join(crate::studio::TIMELINE_FILE), json.as_bytes())?;
        // A placeholder nothing uses any more is not left in the project.
        for (slot_id, _) in &picked {
            if let Some(example) = t.slot(slot_id).and_then(|s| s.example.as_str()) {
                if !json.contains(&format!("\"{example}\"")) {
                    let _ = std::fs::remove_file(dir.join(example));
                }
            }
        }
    }
    studio.touch_thumbnail(&dir)
}

#[tauri::command]
pub async fn list_templates(app: AppHandle) -> Result<Vec<TemplateView>, String> {
    // The gallery shows each template's picture and preview through the asset protocol, like
    // project thumbnails; only the templates folder is added to its scope.
    let _ = app.asset_protocol_scope().allow_directory(templates_dir(), true);
    // The user's own templates follow ("My templates" in the gallery).
    let mine = crate::studio::studio(&app).map(|s| crate::my_templates::root_of(&s)).ok();
    if let Some(dir) = &mine {
        let _ = app.asset_protocol_scope().allow_directory(dir, true);
    }
    blocking(move || {
        let mut views: Vec<TemplateView> = template::list(&templates_dir()).0.iter().map(view).collect();
        if let Some(dir) = mine {
            views.extend(crate::my_templates::list(&dir).0);
        }
        Ok(views)
    })
    .await
}

#[tauri::command]
pub async fn create_from_template(
    app: AppHandle,
    template_id: String,
    name: String,
    values: Map<String, Value>,
    files: Option<Map<String, Value>>,
) -> Result<ProjectSummary, String> {
    let studio = studio(&app)?;
    let engine = crate::prefs::new_project_engine();
    let files = files.unwrap_or_default();
    let made = blocking(move || create_with_files(&studio, &templates_dir(), &template_id, &name, &values, &files, engine.as_deref())).await?;
    crate::studio::allow_root(&app);
    Ok(made)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_shipped_templates_are_listed() {
        let (found, skipped) = template::list(&templates_dir());
        assert_eq!(skipped, Vec::<String>::new());
        let views: Vec<TemplateView> = found.iter().map(view).collect();
        let intro = views.iter().find(|v| v.id == "product-intro").expect("product-intro ships");
        assert!(intro.slots.iter().any(|s| s.id == "product_name"));
        let text = serde_json::to_value(intro).unwrap();
        assert!(text["durationS"].is_number(), "camelCase for the editor: {text}");
        assert!(text["goodFor"].is_array(), "camelCase for the editor: {text}");
        // Every shipped template brings its gallery picture and preview, and both formats ship.
        for v in &views {
            let thumb = v.thumb.as_deref().unwrap_or_else(|| panic!("{}: no thumb.jpg", v.id));
            let preview = v.preview.as_deref().unwrap_or_else(|| panic!("{}: no preview.mp4", v.id));
            assert!(thumb.ends_with(&format!("{}/thumb.jpg", v.id)) && Path::new(thumb).is_absolute(), "{thumb}");
            assert!(preview.ends_with(&format!("{}/preview.mp4", v.id)) && Path::new(preview).is_file(), "{preview}");
            assert!(v.scenes > 2 && !v.summary.is_empty() && !v.good_for.is_empty(), "{}", v.id);
        }
        let ids: Vec<&str> = views.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(ids, ["before-after", "by-the-numbers", "event-invite", "field-report", "footage-montage", "photo-story", "product-intro", "product-showcase", "profile", "property-listing", "talking-head", "testimonials", "tips-list"], "by name");
        // Optional parts reach the form: their range, and the shortest video's scenes.
        let tips = views.iter().find(|v| v.id == "tips-list").unwrap();
        let groups = serde_json::to_value(&tips.groups).unwrap();
        assert_eq!((groups[0]["id"].as_str(), groups[0]["min"].as_u64(), groups[0]["items"].as_array().map(Vec::len)), (Some("point"), Some(3), Some(5)));
        assert_eq!((tips.scenes, tips.min_scenes), (7, 5));
        let text = serde_json::to_value(tips).unwrap();
        assert!(text["minScenes"].is_number(), "camelCase for the editor: {text}");
        assert!(views.iter().any(|v| v.orientation == "portrait") && views.iter().any(|v| v.orientation == "landscape"));
    }

    #[test]
    fn a_project_from_each_template_has_its_files_but_not_the_gallery_files() {
        let fixture = crate::studio::tests::Fixture::new("from-each-template");
        for id in ["photo-story", "tips-list", "by-the-numbers", "event-invite", "before-after", "profile", "field-report", "testimonials", "talking-head", "footage-montage", "property-listing", "product-showcase"] {
            let made = create(&fixture.studio, &templates_dir(), id, "", &Map::new(), None).unwrap();
            let dir = PathBuf::from(&made.dir);
            let timeline = std::fs::read_to_string(dir.join("timeline.json")).unwrap();
            assert!(!timeline.contains("{{"), "{id}: a placeholder is left");
            // (`thumb.jpg` there is the project's own thumbnail, made by Studio.)
            assert!(!dir.join("preview.mp4").exists(), "{id}: the gallery preview stays in the template");
            if id == "photo-story" {
                for i in 1..=5 {
                    assert!(dir.join(format!("assets/photo-{i}.jpg")).is_file(), "the placeholder pictures are copied");
                }
            }
            let pictures: &[&str] = match id {
                "event-invite" => &["assets/cover.jpg", "assets/speaker.jpg"],
                "before-after" => &["assets/before.jpg", "assets/after.jpg"],
                "profile" => &["assets/portrait.jpg", "assets/milestone-1.jpg", "assets/milestone-2.jpg", "assets/milestone-3.jpg", "assets/closing.jpg"],
                "field-report" => &["assets/cover.jpg", "assets/photo-1.jpg", "assets/photo-2.jpg", "assets/photo-3.jpg", "assets/photo-4.jpg"],
                "testimonials" => &["assets/background.jpg", "assets/customer-1.jpg", "assets/customer-2.jpg", "assets/customer-3.jpg"],
                "property-listing" | "product-showcase" => &["assets/photo-1.jpg", "assets/photo-6.jpg"],
                _ => &[],
            };
            for p in pictures {
                assert!(dir.join(p).is_file(), "{id}: {p} is copied");
            }
            assert!(!dir.join("CREDITS.md").exists(), "{id}: the credits stay in the template folder");
            // The placeholder clips are copied like any template file, and the sample uses them.
            let clips: &[&str] = match id {
                "talking-head" => &["assets/clips/talk-intro.mp4", "assets/clips/talk-1.mp4", "assets/clips/talk-3.mp4"],
                "footage-montage" => &["assets/clips/clip-1.mp4", "assets/clips/clip-6.mp4"],
                _ => &[],
            };
            for c in clips {
                assert!(dir.join(c).is_file() && timeline.contains(c), "{id}: {c}");
            }
        }
    }

    #[test]
    fn a_project_from_a_template_has_its_values_and_its_files() {
        let fixture = crate::studio::tests::Fixture::new("from-template");
        let studio = &fixture.studio;
        let values = json!({"product_name": "Tide Clock", "cta": "Order now"});
        let made = create(studio, &templates_dir(), "product-intro", "", values.as_object().unwrap(), None).unwrap();
        assert_eq!(made.name, "Product intro", "an empty name takes the template's");
        let dir = PathBuf::from(&made.dir);
        let timeline = std::fs::read_to_string(dir.join("timeline.json")).unwrap();
        assert!(timeline.contains("Tide Clock") && timeline.contains("Order now"));
        assert!(!timeline.contains("Try it free") && !timeline.contains("{{"), "no placeholder and no replaced example is left");
        assert!(dir.join("assets/hero.jpg").is_file(), "the template's files are copied");
        // A value that does not fit names the field; no project is made.
        let long = json!({"cta": "x".repeat(200)});
        let err = create(studio, &templates_dir(), "product-intro", "Bad", long.as_object().unwrap(), None).unwrap_err();
        assert!(err.starts_with("Call to action: is 200 characters"), "{err}");
        assert!(create(studio, &templates_dir(), "../etc", "x", &Map::new(), None).unwrap_err().contains("is not a template"));
    }

    #[test]
    fn fewer_items_make_a_shorter_video_and_a_chosen_clip_replaces_its_placeholder() {
        let fixture = crate::studio::tests::Fixture::new("template-groups");
        let studio = &fixture.studio;
        let scenes = |made: &ProjectSummary| -> Vec<String> {
            let t: Value = serde_json::from_str(&std::fs::read_to_string(PathBuf::from(&made.dir).join("timeline.json")).unwrap()).unwrap();
            t["scenes"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap().to_string()).collect()
        };
        // The form sends the count: three points, the third typed, the others the examples.
        let values = json!({"point": 3, "point_3_title": "Mine"});
        let made = create(studio, &templates_dir(), "tips-list", "", values.as_object().unwrap(), None).unwrap();
        assert_eq!(scenes(&made), ["intro", "point-1", "point-2", "point-3", "wrap"]);
        // No key points: the talking head is its title, the opening take and the end.
        let made = create(studio, &templates_dir(), "talking-head", "", json!({"point": 0}).as_object().unwrap(), None).unwrap();
        assert_eq!(scenes(&made), ["title", "talk", "ending"]);
        // A clip chosen on this computer is imported and used; its placeholder is not kept.
        let mine = fixture.root.join("my-take.mp4");
        // (Not byte for byte a placeholder: an import reuses a file the project already has.)
        let mut bytes = std::fs::read(templates_dir().join("talking-head/assets/clips/talk-2.mp4")).unwrap();
        bytes.extend_from_slice(b"mine");
        std::fs::write(&mine, bytes).unwrap();
        let files = json!({"clip_intro": mine.to_string_lossy()});
        let made = create_with_files(studio, &templates_dir(), "talking-head", "Mine", json!({"point": 1}).as_object().unwrap(), files.as_object().unwrap(), None).unwrap();
        let dir = PathBuf::from(&made.dir);
        let timeline = std::fs::read_to_string(dir.join("timeline.json")).unwrap();
        assert!(timeline.contains("\"assets/my-take.mp4\"") && dir.join("assets/my-take.mp4").is_file(), "{timeline}");
        assert!(!timeline.contains("talk-intro.mp4") && !dir.join("assets/clips/talk-intro.mp4").exists());
        assert!(dir.join("assets/clips/talk-1.mp4").is_file(), "the other placeholders stay");
        // Only picture and clip fields take a file, and the file must exist.
        let bad = json!({"title": mine.to_string_lossy()});
        assert!(create_with_files(studio, &templates_dir(), "talking-head", "", &Map::new(), bad.as_object().unwrap(), None).unwrap_err().starts_with("Title: only a picture or a clip"));
        let gone = json!({"clip_1": "/nowhere/take.mp4"});
        assert!(create_with_files(studio, &templates_dir(), "talking-head", "", &Map::new(), gone.as_object().unwrap(), None).unwrap_err().contains("was not found"));
    }
}
