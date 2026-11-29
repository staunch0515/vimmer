use super::*;
use serde_json::{json, Map, Value};

use crate::studio::tests::Fixture;
use crate::templates::{create, templates_dir};

/// The user templates folder is remembered for the whole app: tests that set it take turns.
static ROOT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn scenes(dir: &Path) -> Vec<String> {
    let t: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("timeline.json")).unwrap()).unwrap();
    t["scenes"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap().to_string()).collect()
}

#[test]
fn a_project_saved_as_a_template_is_listed_used_renamed_and_deleted() {
    let _turn = ROOT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let fx = Fixture::new("my-templates");
    let studio = &fx.studio;
    // A project from the built-in tips list (5 points), as the user made it.
    let made = create(studio, &templates_dir(), "tips-list", "Coffee tips", &Map::new(), None).unwrap();
    let project = PathBuf::from(&made.dir);

    // The proposal: local, by rules.
    let view = propose(studio, &made.dir).unwrap();
    assert!(view.folder.ends_with("My templates"));
    assert!(view.render.is_none(), "no render yet: the picture is the project's thumbnail");
    let p = &view.proposal;
    assert_eq!((p.name.as_str(), p.groups.len(), p.groups[0].count), ("Coffee tips", 1, 5));
    let text = serde_json::to_value(p).unwrap();
    assert!(text["fields"][0]["alsoSpoken"].is_boolean() && text["posterMs"].is_number(), "camelCase for the editor");

    // Saved with a correction: the review's choices.
    let choices: Choices = serde_json::from_value(json!({"name": "My coffee tips", "groups": {"point": {"max": 6}}})).unwrap();
    let saved = save(studio, &made.dir, &choices).unwrap();
    assert_eq!((saved.template.id.as_str(), saved.template.name.as_str(), saved.template.mine), ("my:my-coffee-tips", "My coffee tips", true));
    assert_eq!(saved.groups, 1);
    let root = root_of(studio);
    assert!(root.join("my-coffee-tips/template.json").is_file());
    assert!(!templates_dir().join("my-coffee-tips").exists(), "never into the app's own templates");
    assert_eq!(saved.template.groups[0].items.len(), 6);

    // Listed after the built-in ones, and found by its id like any template.
    set_user_root(root.clone());
    let (mine, broken) = list(&root);
    assert_eq!(mine.iter().map(|v| v.id.as_str()).collect::<Vec<_>>(), ["my:my-coffee-tips"]);
    assert!(broken.is_empty());
    let again = create(studio, &templates_dir(), "my:my-coffee-tips", "", &Map::new(), None).unwrap();
    let again_dir = PathBuf::from(&again.dir);
    assert_eq!(scenes(&again_dir), scenes(&project), "with its examples it is the project again");
    let work = fx.root.join("compare");
    let diff = vimmer_storyboard::template_save::same_video(&project, &root.join("my-coffee-tips"), &work).unwrap();
    assert!(diff.is_empty(), "{diff:#?}");
    // Six points: one more than the project had.
    let six = create(studio, &templates_dir(), "my:my-coffee-tips", "Six", json!({"point": 6, "point_6_headline": "Share it"}).as_object().unwrap(), None).unwrap();
    assert_eq!(scenes(Path::new(&six.dir)).len(), 8);

    // Rename and delete only one's own; a built-in id is refused.
    let renamed = rename(&root, "my:my-coffee-tips", "Coffee, my way").unwrap();
    assert_eq!(renamed.name, "Coffee, my way");
    assert!(rename(&root, "tips-list", "x").is_err());
    assert!(trash(studio, &root, "tips-list").is_err());
    assert!(trash(studio, &root, "my:../etc").is_err());
    trash(studio, &root, "my:my-coffee-tips").unwrap();
    assert!(!root.join("my-coffee-tips").exists());
    assert!(fx.trashed().iter().any(|n| n.starts_with("my-coffee-tips")));
    assert!(templates_dir().join("tips-list/template.json").is_file());
}

#[test]
fn a_broken_or_foreign_folder_is_named_and_does_not_hide_the_others() {
    let _turn = ROOT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let fx = Fixture::new("my-templates-broken");
    let studio = &fx.studio;
    let made = create(studio, &templates_dir(), "product-intro", "Launch", &Map::new(), None).unwrap();
    save(studio, &made.dir, &Choices::default()).unwrap();
    let root = root_of(studio);
    // Copied in by hand: a built-in template's folder (it works) and a broken one.
    let copy = root.join("photo-story-copy");
    std::fs::create_dir_all(copy.join("assets")).unwrap();
    for f in ["template.json", "timeline.json"] {
        std::fs::copy(templates_dir().join("photo-story").join(f), copy.join(f)).unwrap();
    }
    for f in std::fs::read_dir(templates_dir().join("photo-story/assets")).unwrap().flatten() {
        if f.path().is_file() {
            std::fs::copy(f.path(), copy.join("assets").join(f.file_name())).unwrap();
        }
    }
    std::fs::create_dir_all(root.join("half")).unwrap();
    std::fs::write(root.join("half/template.json"), "{\"schema\": \"vimmer-template/1\"").unwrap();
    let (mine, broken) = list(&root);
    let ids: Vec<&str> = mine.iter().map(|v| v.id.as_str()).collect();
    assert_eq!(ids, ["my:launch", "my:photo-story-copy"], "by name");
    assert_eq!(broken.len(), 1);
    assert_eq!(broken[0].folder, "half");
    set_user_root(root.clone());
    assert!(crate::templates::find(&templates_dir(), "my:photo-story-copy").is_ok());
    assert!(crate::templates::find(&templates_dir(), "my:half").is_err());
    assert!(folder_of("my:..").is_none() && folder_of("my:a/b").is_none() && folder_of("tips-list").is_none());
}
