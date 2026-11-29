//! "Save as template" and the user's own templates in the desktop app.
//!
//! A project becomes a template of the user's own (`vimmer_storyboard::template_save`): the
//! editor asks for Vimmer's proposal (`propose_template`), shows it for review, and saves it with
//! the user's corrections (`save_as_template`). User templates live in `My templates/` inside the
//! projects folder the user chose: next to their videos, in the same backups, and shared by
//! copying one folder. The gallery lists them with the built-in ones (`templates::list_templates`,
//! ids `my:<folder>`), and they fill, are filled by a model and make projects exactly like
//! built-in ones (`templates::find` resolves both). A folder there that is not a usable template
//! is listed with the reason (`my_template_problems`) and never breaks the gallery.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::RwLock;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};
use vimmer_storyboard::template::{self, Template};
use vimmer_storyboard::template_previews::{preview_args, thumb_args};
use vimmer_storyboard::template_save::{self, Broken, Choices, Proposal, USER_TEMPLATES_DIR};

use crate::studio::{blocking, read_meta, studio, Studio, THUMB_FILE};
use crate::templates::TemplateView;

/// The id prefix of a user template in the gallery.
pub const MINE: &str = "my:";

static USER_ROOT: RwLock<Option<PathBuf>> = RwLock::new(None);

/// The user templates folder of a studio: `My templates/` in its projects folder.
pub fn root_of(studio: &Studio) -> PathBuf {
    studio.root().join(USER_TEMPLATES_DIR)
}

/// Remembers where the user templates are (the app's studio sets it whenever it is built), for
/// the commands that only get a template id.
pub fn set_user_root(dir: PathBuf) {
    if let Ok(mut r) = USER_ROOT.write() {
        *r = Some(dir);
    }
}

pub fn user_root() -> Option<PathBuf> {
    USER_ROOT.read().ok().and_then(|r| r.clone())
}

/// The folder name of a user template id (`my:<folder>`), checked: a name, never a path.
pub fn folder_of(id: &str) -> Option<&str> {
    let f = id.strip_prefix(MINE)?;
    (!f.is_empty() && !f.starts_with('.') && f.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).then_some(f)
}

/// The user template `id` (`my:<folder>`) in `root`.
pub fn find_in(root: &Path, id: &str) -> Result<Template, String> {
    let folder = folder_of(id).ok_or_else(|| format!("`{id}` is not a template"))?;
    template::load(&root.join(folder)).map_err(|e| e.to_string())
}

/// A user template as the gallery shows it.
pub fn view(t: &Template) -> TemplateView {
    let mut v = crate::templates::view(t);
    let folder = t.dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    v.id = format!("{MINE}{folder}");
    v.mine = true;
    v
}

/// The user templates of `root`, and the folders there that are not usable.
pub fn list(root: &Path) -> (Vec<TemplateView>, Vec<Broken>) {
    let (found, broken) = template_save::list_user(root);
    (found.iter().map(view).collect(), broken)
}

/// What the review screen gets: the proposal, and what the template's picture will be made from.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposalView {
    pub proposal: Proposal,
    /// The project's latest render, when it is newer than the last change: the picture and the
    /// moving preview are made from it. None: the picture is the project's thumbnail, no preview.
    pub render: Option<String>,
    /// The project's thumbnail (absolute path), when it has one.
    pub thumb: Option<String>,
    /// Where the template will be saved.
    pub folder: String,
}

/// The project's latest render when nothing changed since it was made.
pub(crate) fn fresh_render(dir: &Path) -> Option<PathBuf> {
    let meta = read_meta(dir).ok()?;
    let last = meta.renders.iter().rev().find(|r| crate::renders::render_path(dir, r).is_file())?;
    (last.finished_ms >= meta.updated_ms && !last.imported).then(|| crate::renders::render_path(dir, last))
}

pub fn propose(studio: &Studio, dir: &str) -> Result<ProposalView, String> {
    let dir = studio.project(dir)?;
    let prepared = template_save::prepare_project(&dir)?;
    let mut proposal = template_save::propose(&prepared.source, &prepared.info);
    if !prepared.missing.is_empty() {
        proposal.notes.push(format!("{} file(s) of the project are missing; the template keeps their names only.", prepared.missing.len()));
    }
    Ok(ProposalView {
        proposal,
        render: fresh_render(&dir).map(|p| p.display().to_string()),
        thumb: Some(dir.join(THUMB_FILE)).filter(|p| p.is_file()).map(|p| p.display().to_string()),
        folder: root_of(studio).display().to_string(),
    })
}

/// Writes the template's gallery picture and preview: from the project's fresh render (the
/// picture at the poster time), else the project's thumbnail as the picture alone.
fn make_pictures(ffmpeg: &Path, project: &Path, t: &Template) -> Vec<String> {
    let mut notes = Vec::new();
    let portrait = t.meta.orientation == "portrait";
    let run = |args: Vec<String>| Command::new(ffmpeg).args(args).output().is_ok_and(|o| o.status.success());
    match fresh_render(project) {
        Some(video) => {
            if !run(thumb_args(&video, t.poster_ms(), portrait, &t.dir.join(template::THUMB_FILE))) {
                notes.push("The picture could not be made from the render.".into());
            }
            let seconds = vimmer_media::probe_video(ffmpeg, &video).map(|i| i.duration_ms as f64 / 1000.0).unwrap_or(t.meta.duration_s as f64);
            if !run(preview_args(&video, seconds, portrait, &t.dir.join(template::PREVIEW_FILE))) {
                let _ = std::fs::remove_file(t.dir.join(template::PREVIEW_FILE));
                notes.push("The moving preview could not be made from the render.".into());
            }
        }
        None => {
            let thumb = project.join(THUMB_FILE);
            if thumb.is_file() {
                let _ = std::fs::copy(&thumb, t.dir.join(template::THUMB_FILE));
            }
            notes.push("Render the project before saving it as a template to give the template a moving preview.".into());
        }
    }
    notes
}

/// What saving gives the editor.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedView {
    pub template: TemplateView,
    pub fields: usize,
    pub groups: usize,
    pub notes: Vec<String>,
}

pub fn save(studio: &Studio, dir: &str, choices: &Choices) -> Result<SavedView, String> {
    let project = studio.project(dir)?;
    let root = root_of(studio);
    let (t, saved) = template_save::save_project(&project, choices, &root)?;
    let notes = make_pictures(&studio.ffmpeg, &project, &t);
    let t = template::load(&t.dir).map_err(|e| e.to_string())?;
    Ok(SavedView { template: view(&t), fields: saved.fields, groups: saved.groups, notes })
}

pub fn rename(root: &Path, id: &str, name: &str) -> Result<TemplateView, String> {
    let folder = folder_of(id).ok_or("Only your own templates can be renamed.")?;
    template_save::rename_user(&root.join(folder), name).map(|t| view(&t))
}

pub fn trash(studio: &Studio, root: &Path, id: &str) -> Result<(), String> {
    let folder = folder_of(id).ok_or("Only your own templates can be deleted.")?;
    let dir = root.join(folder);
    if !dir.join("template.json").is_file() && !dir.is_dir() {
        return Err(format!("{folder} is not in {}", root.display()));
    }
    (studio.trash)(&dir)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveArgs {
    pub dir: String,
    #[serde(default)]
    pub choices: Choices,
}

#[tauri::command]
pub async fn propose_template(app: AppHandle, dir: String) -> Result<ProposalView, String> {
    let studio = studio(&app)?;
    blocking(move || propose(&studio, &dir)).await
}

#[tauri::command]
pub async fn save_as_template(app: AppHandle, args: SaveArgs) -> Result<SavedView, String> {
    let studio = studio(&app)?;
    let _ = app.asset_protocol_scope().allow_directory(root_of(&studio), true);
    blocking(move || save(&studio, &args.dir, &args.choices)).await
}

#[tauri::command]
pub async fn my_template_problems(app: AppHandle) -> Result<Vec<Broken>, String> {
    let studio = studio(&app)?;
    blocking(move || Ok(list(&root_of(&studio)).1)).await
}

#[tauri::command]
pub async fn rename_my_template(app: AppHandle, id: String, name: String) -> Result<TemplateView, String> {
    let studio = studio(&app)?;
    blocking(move || rename(&root_of(&studio), &id, &name)).await
}

#[tauri::command]
pub async fn trash_my_template(app: AppHandle, id: String) -> Result<(), String> {
    let studio = studio(&app)?;
    blocking(move || trash(&studio, &root_of(&studio), &id)).await
}

/// Shows the user templates folder (or one template's folder) in Finder; makes the folder first.
#[tauri::command]
pub async fn reveal_my_templates(app: AppHandle, id: Option<String>) -> Result<(), String> {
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
#[path = "my_templates_tests.rs"]
mod tests;
