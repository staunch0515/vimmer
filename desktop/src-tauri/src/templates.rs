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
use vimmer_storyboard::template::{self, Slot, Template};

use crate::studio::{blocking, studio, ProjectSummary, Studio};

/// Where the templates are: `$VIMMER_TEMPLATES`, else the repository's `templates/`.
pub fn templates_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("VIMMER_TEMPLATES").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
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
    /// `thumb.jpg` of the template, when it has one (absolute path; served by the asset protocol).
    pub thumb: Option<String>,
    /// `preview.mp4` of the template, when it has one (absolute path).
    pub preview: Option<String>,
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
        thumb: t.thumb().map(|p| p.display().to_string()),
        preview: t.preview().map(|p| p.display().to_string()),
    }
}

/// The template `id` of `root`. The id is a folder name, never a path.
pub fn find(root: &Path, id: &str) -> Result<Template, String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(format!("`{id}` is not a template"));
    }
    template::load(&root.join(id)).map_err(|e| e.to_string())
}

/// A new project named `name` from template `id`: its timeline filled with `values` (slot id to
/// value; a slot left out or blank takes its example) and its files copied in.
pub fn create(studio: &Studio, root: &Path, id: &str, name: &str, values: &Map<String, Value>, engine: Option<&str>) -> Result<ProjectSummary, String> {
    let t = find(root, id)?;
    let mut filled = t.fill(values).map_err(|e| e.to_string())?;
    crate::prefs::stamp_engine(&mut filled, engine);
    let display = if name.trim().is_empty() { t.meta.name.as_str() } else { name.trim() };
    let json = serde_json::to_string_pretty(&filled).expect("serializes") + "\n";
    let dir = studio.create_with(display, &json, None, "template", None)?;
    t.copy_assets(&dir).map_err(|e| format!("Could not copy the template's files: {e}"))?;
    studio.touch_thumbnail(&dir)
}

#[tauri::command]
pub async fn list_templates(app: AppHandle) -> Result<Vec<TemplateView>, String> {
    // The gallery shows each template's picture and preview through the asset protocol, like
    // project thumbnails; only the templates folder is added to its scope.
    let _ = app.asset_protocol_scope().allow_directory(templates_dir(), true);
    blocking(|| Ok(template::list(&templates_dir()).0.iter().map(view).collect())).await
}

#[tauri::command]
pub async fn create_from_template(app: AppHandle, template_id: String, name: String, values: Map<String, Value>) -> Result<ProjectSummary, String> {
    let studio = studio(&app)?;
    let engine = crate::prefs::new_project_engine();
    let made = blocking(move || create(&studio, &templates_dir(), &template_id, &name, &values, engine.as_deref())).await?;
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
        assert_eq!(ids, ["before-after", "by-the-numbers", "event-invite", "field-report", "photo-story", "product-intro", "profile", "testimonials", "tips-list"], "by name");
        assert!(views.iter().any(|v| v.orientation == "portrait") && views.iter().any(|v| v.orientation == "landscape"));
    }

    #[test]
    fn a_project_from_each_template_has_its_files_but_not_the_gallery_files() {
        let fixture = crate::studio::tests::Fixture::new("from-each-template");
        for id in ["photo-story", "tips-list", "by-the-numbers", "event-invite", "before-after", "profile", "field-report", "testimonials"] {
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
                _ => &[],
            };
            for p in pictures {
                assert!(dir.join(p).is_file(), "{id}: {p} is copied");
            }
            assert!(!dir.join("CREDITS.md").exists(), "{id}: the credits stay in the template folder");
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
}
