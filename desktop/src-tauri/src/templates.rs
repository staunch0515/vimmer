//! Video templates in the desktop app: the list, and a new project made from one.
//!
//! A template (`vimmer_storyboard::template`) is a folder under `<repository>/templates`: its
//! slots, a timeline with a placeholder per slot, and its own files. A project made from it is an
//! ordinary project: the timeline with every slot filled (the example where the user gave
//! nothing) and the template's files copied into it.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Map, Value};
use tauri::AppHandle;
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
    /// `thumb.jpg` of the template, when it has one (absolute path).
    pub thumb: Option<String>,
}

pub fn view(t: &Template) -> TemplateView {
    let thumb = t.dir.join("thumb.jpg");
    TemplateView {
        id: t.meta.id.clone(),
        name: t.meta.name.clone(),
        description: t.meta.description.clone(),
        orientation: t.meta.orientation.clone(),
        duration_s: t.meta.duration_s,
        slots: t.meta.slots.clone(),
        thumb: thumb.is_file().then(|| thumb.display().to_string()),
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
pub async fn list_templates() -> Result<Vec<TemplateView>, String> {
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
