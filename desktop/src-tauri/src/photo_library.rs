//! The built-in photo library in the Assets panel ("Stock…", Built in): photos that come with the
//! app, so they need no key, no account and no network.
//!
//! `<repository>/photo-library` (an installed app: its runtime's `photo-library/`) holds
//! `library.json` and the pictures, made by `scripts/photos/build_photo_library.py`. All are CC0:
//! a photo that is added is an ordinary file of the project, without a credit to keep. A library
//! without photos is an empty list, and the editor then does not offer it.

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::project_assets::ImportedAsset;
use crate::studio::{blocking, studio};

pub const SCHEMA: &str = "vimmer-photo-library/1";

/// Where the library is: `$VIMMER_PHOTO_LIBRARY`, else the installed app's, else the repository's.
pub fn library_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("VIMMER_PHOTO_LIBRARY").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    if let Some(dir) = crate::runtime::bundled("photo-library") {
        return dir;
    }
    let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../photo-library");
    here.canonicalize().unwrap_or(here)
}

/// A photo of `library.json` (its author, source and page are there too, for the record).
#[derive(Debug, Clone, Deserialize)]
struct Entry {
    id: String,
    file: String,
    thumb: String,
    width: u32,
    height: u32,
    category: String,
    title: String,
    #[serde(default)]
    words: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct Listing {
    schema: String,
    photos: Vec<Entry>,
}

/// A photo as the editor shows it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryPhoto {
    pub id: String,
    pub category: String,
    pub title: String,
    /// What it is found by, in English, Chinese and Japanese.
    pub words: Vec<String>,
    pub width: u32,
    pub height: u32,
    /// Its small picture (an absolute path; served by the asset protocol).
    pub thumb: String,
}

/// `rel` inside `root`, when it stays there and is a file (joined part by part: a `/` in the
/// list is not a separator in Windows' long paths).
fn inside(root: &Path, rel: &str) -> Option<PathBuf> {
    let plain = !rel.is_empty() && Path::new(rel).components().all(|c| matches!(c, Component::Normal(_)));
    let path = Path::new(rel).components().fold(root.to_path_buf(), |p, c| p.join(c));
    Some(path).filter(|p| plain && p.is_file())
}

/// The photos of `root` whose files are there: none without a `library.json`.
fn entries(root: &Path) -> Result<Vec<Entry>, String> {
    let file = root.join("library.json");
    if !file.is_file() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(&file).map_err(|e| format!("Could not read the photo library: {e}"))?;
    let listing: Listing = serde_json::from_str(&text).map_err(|e| format!("The photo library's list is damaged: {e}"))?;
    if listing.schema != SCHEMA {
        return Err(format!("The photo library is of another version ({}).", listing.schema));
    }
    Ok(listing.photos.into_iter().filter(|p| inside(root, &p.file).is_some() && inside(root, &p.thumb).is_some()).collect())
}

pub fn photos(root: &Path) -> Result<Vec<LibraryPhoto>, String> {
    Ok(entries(root)?
        .into_iter()
        .filter_map(|p| Some(LibraryPhoto { thumb: inside(root, &p.thumb)?.display().to_string(), id: p.id, category: p.category, title: p.title, words: p.words, width: p.width, height: p.height }))
        .collect())
}

/// The file of photo `id`.
pub fn file_of(root: &Path, id: &str) -> Result<PathBuf, String> {
    entries(root)?.iter().find(|p| p.id == id).and_then(|p| inside(root, &p.file)).ok_or_else(|| format!("`{id}` is not in the photo library"))
}

#[tauri::command]
pub async fn photo_library(app: AppHandle) -> Result<Vec<LibraryPhoto>, String> {
    let root = library_dir();
    let _ = app.asset_protocol_scope().allow_directory(&root, true);
    blocking(move || photos(&root)).await
}

/// Copies photo `id` into project `dir`, like a file the user chose.
#[tauri::command]
pub async fn photo_library_add(app: AppHandle, dir: String, id: String) -> Result<ImportedAsset, String> {
    let studio = studio(&app)?;
    let project = dir.clone();
    let added = blocking(move || {
        let file = file_of(&library_dir(), &id)?;
        studio.import_assets(&dir, &[file.display().to_string()])?.into_iter().next().ok_or_else(|| "Nothing was imported.".to_string())
    })
    .await?;
    crate::media::refresh_in_background(&app, project);
    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_the_photos_that_are_there_and_never_leaves_the_folder() {
        let base = std::env::temp_dir().join(format!("vimmer-photos-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("lib");
        std::fs::create_dir_all(root.join("photos")).unwrap();
        assert!(photos(&root).unwrap().is_empty(), "no list: an empty library");
        std::fs::write(root.join("photos/a.jpg"), "a").unwrap();
        std::fs::write(base.join("secret.jpg"), "s").unwrap();
        let entry = |id: &str, file: &str| format!(r#"{{"id":"{id}","file":"{file}","thumb":"photos/a.jpg","width":3,"height":2,"category":"study","title":"T","words":["学习"],"license":"CC0-1.0"}}"#);
        let write = |schema: &str| std::fs::write(root.join("library.json"), format!(r#"{{"schema":"{schema}","photos":[{},{},{}]}}"#, entry("a", "photos/a.jpg"), entry("gone", "photos/b.jpg"), entry("out", "../secret.jpg"))).unwrap();
        write(SCHEMA);
        let got = photos(&root).unwrap();
        assert_eq!(got.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["a"]);
        assert_eq!((got[0].words[0].as_str(), Path::new(&got[0].thumb).is_file()), ("学习", true));
        assert_eq!(file_of(&root, "a").unwrap(), root.join("photos/a.jpg"));
        assert!(file_of(&root, "out").is_err() && file_of(&root, "../secret.jpg").is_err());
        write("vimmer-photo-library/9");
        assert!(photos(&root).unwrap_err().contains("another version"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn the_repositorys_library_is_readable() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../photo-library");
        let listed = serde_json::from_str::<Listing>(&std::fs::read_to_string(root.join("library.json")).unwrap()).unwrap().photos.len();
        assert_eq!(photos(&root).unwrap().len(), listed, "every listed photo has its files");
    }
}
