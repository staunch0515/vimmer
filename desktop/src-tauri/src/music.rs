//! The music panel's "By mood" mode: the library's moods and tracks, and which track a pick gets
//! for the open timeline. Same code and JSON as `vimmer music list|pick --json`.

use std::path::Path;

use serde_json::{json, Value};
use vimmer_dsl::{list_json, pick_json, wanted_pick, MusicLibrary, VideoTimeline};

use crate::assets::public_dir;
use crate::project_assets::ImportedAsset;
use crate::studio::Studio;

/// `{"ok": true, "moods", "main_moods", "tracks", "missing"}` or `{"ok": false, "error"}`.
#[tauri::command]
pub fn music_library() -> Value {
    library_in(&public_dir())
}

/// The track `music.pick` (or `mood`/`energy`, when given) gets for `timeline_json`:
/// `{"ok": true, "track", "reason", "candidates", ...}` or `{"ok": false, "error"}`.
#[tauri::command]
pub fn music_pick(timeline_json: String, mood: Option<String>, energy: Option<f32>) -> Value {
    pick_in(&public_dir(), &timeline_json, mood.as_deref(), energy)
}

pub fn library_in(public: &Path) -> Value {
    MusicLibrary::load(public)
        .and_then(|(lib, missing)| list_json(&lib, &missing, None))
        .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }))
}

pub fn pick_in(
    public: &Path,
    timeline_json: &str,
    mood: Option<&str>,
    energy: Option<f32>,
) -> Value {
    let timeline: VideoTimeline = match serde_json::from_str(timeline_json) {
        Ok(t) => t,
        Err(e) => {
            return json!({ "ok": false, "error": format!("the timeline does not parse: {e}") })
        }
    };
    let Some(pick) = wanted_pick(&timeline, mood, energy) else {
        return json!({ "ok": false, "error": "the music has no mood to pick by" });
    };
    MusicLibrary::load(public)
        .and_then(|(lib, missing)| pick_json(&timeline, &lib, &missing, &pick))
        .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }))
}

/// A song of the library in the project's files, under its title: from there on it is like a song
/// of the user's own.
#[tauri::command]
pub async fn music_library_add(app: tauri::AppHandle, dir: String, id: String) -> Result<ImportedAsset, String> {
    let studio = crate::studio::studio(&app)?;
    let project = dir.clone();
    let got = crate::studio::blocking(move || add_song(&studio, &public_dir(), &dir, &id)).await?;
    crate::media::refresh_in_background(&app, project);
    Ok(got)
}

pub fn add_song(studio: &Studio, public: &Path, dir: &str, id: &str) -> Result<ImportedAsset, String> {
    let (lib, _) = MusicLibrary::load(public).map_err(|e| e.to_string())?;
    let track = lib.tracks.iter().find(|t| t.id == id).ok_or_else(|| format!("There is no song {id} in Vimmer's music."))?;
    let from = public.join(track.source());
    let ending = from.extension().and_then(|e| e.to_str()).unwrap_or("m4a").to_string();
    let title: String = track.title.chars().filter(|c| c.is_alphanumeric() || " -_".contains(*c)).collect();
    // Under its title for as long as it takes to bring it in.
    let work = std::env::temp_dir().join(format!("vimmer-song-{}-{}", std::process::id(), crate::render::unix_millis()));
    let named = work.join(format!("{}.{ending}", title.trim()));
    let got = std::fs::create_dir_all(&work)
        .and_then(|_| std::fs::copy(&from, &named))
        .map_err(|e| format!("The song could not be read: {e}"))
        .and_then(|_| studio.import_assets(dir, &[named.display().to_string()]));
    let _ = std::fs::remove_dir_all(&work);
    got?.into_iter().next().ok_or_else(|| "The song could not be brought in.".into())
}

/// The songs an AI can choose from, one a line; the synthesized stand-ins are left out.
pub fn songs_told(public: &Path) -> String {
    let Ok((lib, missing)) = MusicLibrary::load(public) else { return String::new() };
    lib.tracks
        .iter()
        .filter(|t| !t.placeholder && !missing.contains(&t.id))
        .map(|t| format!("- `{}`: {}; energy {:.1}\n", t.id, t.moods.join(", "), t.energy))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_the_bundled_library_and_picks_deterministically() {
        let public = public_dir();
        let lib = library_in(&public);
        assert_eq!(lib["ok"], true, "{lib}");
        assert!(lib["main_moods"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m == "upbeat"));
        let t =
            std::fs::read_to_string(public.join("../../fixtures/mood-music-demo.json")).unwrap();
        let a = pick_in(&public, &t, None, None);
        assert_eq!(a["ok"], true, "{a}");
        assert_eq!(a, pick_in(&public, &t, None, None));
        let calm = pick_in(&public, &t, Some("calm"), Some(0.1));
        assert!(calm["track"]["energy"].as_f64().unwrap() < 0.3, "{calm}");
        assert_eq!(calm["track"]["placeholder"], false, "{calm}");
        assert_eq!(calm["track"]["credit"]["license"], "CC0-1.0", "{calm}");
        let told = songs_told(&public);
        assert!(told.contains("- `advertime`: happy") && !told.contains("calm-drift"), "{told}");
        let bad = pick_in(&public, &t, Some("sad"), None);
        assert!(
            bad["error"].as_str().unwrap().contains("available moods"),
            "{bad}"
        );
    }

    #[test]
    fn a_song_of_the_library_comes_into_the_project_once_under_its_title() {
        let f = crate::studio::tests::Fixture::new("library-song");
        let dir = f.studio.create("One", None, "landscape").unwrap().dir;
        let a = add_song(&f.studio, &public_dir(), &dir, "ukulele-song").unwrap();
        assert_eq!((a.path.as_str(), a.reused), ("assets/Ukulele Song.m4a", false));
        assert!(Path::new(&dir).join(&a.path).is_file());
        assert!(add_song(&f.studio, &public_dir(), &dir, "ukulele-song").unwrap().reused);
        assert!(add_song(&f.studio, &public_dir(), &dir, "../x").unwrap_err().contains("no song"));
    }
}
