use super::*;
use serde_json::json;

fn shipped() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../templates")
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("vimmer-save-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

/// A project folder with `timeline` and the files of `from` (a template folder).
fn project(dir: &Path, timeline: &Value, from: Option<&Template>) {
    fs::create_dir_all(dir).unwrap();
    if let Some(t) = from {
        t.copy_assets(dir).unwrap();
    }
    fs::write(dir.join("timeline.json"), serde_json::to_string_pretty(timeline).unwrap()).unwrap();
    fs::write(dir.join("project.json"), json!({"name": "Coffee launch"}).to_string()).unwrap();
}

fn save_and_compare(dir: &Path, root: &Path, choices: &Choices) -> (Template, Vec<String>) {
    let (t, _) = save_project(dir, choices, root).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    let work = dir.with_extension("again");
    let _ = fs::remove_dir_all(&work);
    let diff = same_video(dir, &t.dir, &work).unwrap();
    (t, diff)
}

fn materialized(v: &Value) -> Value {
    let mut m = v.clone();
    let _ = vimmer_dsl::components::materialize(&mut m);
    m
}

#[test]
fn every_shipped_template_comes_back_the_same_video() {
    let base = tmp("shipped");
    let (found, _) = template::list(&shipped());
    assert!(found.len() >= 13);
    for t in &found {
        let sample = t.fill(&Map::new()).unwrap();
        // As a template makes it (instances written short), and as the editor saves it (derived).
        for (form, timeline) in [("raw", sample.clone()), ("saved", materialized(&sample))] {
            let dir = base.join(format!("{}-{form}", t.meta.id));
            project(&dir, &timeline, Some(t));
            let (mine, diff) = save_and_compare(&dir, &base.join("templates"), &Choices::default());
            assert!(diff.is_empty(), "{} ({form}): {diff:#?}", t.meta.id);
            assert!(!mine.meta.slots.is_empty(), "{}", t.meta.id);
            // Every file it names is in its folder or the app's library.
            for slot in mine.meta.slots.iter().filter(|s| matches!(s.kind, SlotKind::Image | SlotKind::Video)) {
                assert!(mine.dir.join(slot.example.as_str().unwrap()).is_file(), "{}: {}", t.meta.id, slot.example);
            }
        }
    }
    let _ = fs::remove_dir_all(&base);
}

fn tl(scenes: Value) -> Value {
    json!({"fps": 30, "resolution": {"width": 1920, "height": 1080}, "subtitles": [], "scenes": scenes})
}

fn text(id: &str, t: &str, y: f64, size: f64) -> Value {
    json!({"id": id, "kind": "text", "text": t, "x": 0.1, "y": y, "width": 0.8, "font_size": size})
}

fn scene(id: &str, layers: Value) -> Value {
    json!({"id": id, "duration_ms": 4000, "text": null, "highlights": [], "image": null, "motion": "static", "audio": null, "layers": layers})
}

fn proposal(timeline: &Value) -> Proposal {
    propose(&source_form(timeline), &ProjectInfo { name: "Launch".into() })
}

fn field<'a>(p: &'a Proposal, id: &str) -> &'a Field {
    p.fields.iter().find(|f| f.id == id).unwrap_or_else(|| panic!("no field {id}: {:?}", p.fields.iter().map(|f| &f.id).collect::<Vec<_>>()))
}

fn build_default(timeline: &Value, choices: &Choices) -> Template {
    let src = source_form(timeline);
    let p = apply(propose(&src, &ProjectInfo { name: "Launch".into() }), choices);
    build(&src, &p, "launch", Path::new("/nowhere/launch")).unwrap()
}

#[test]
fn the_same_text_in_several_places_is_one_field_and_a_narration_that_says_it_too() {
    let mut intro = scene("intro", json!([text("title", "Acme Notes", 0.4, 0.08)]));
    intro["narration"] = json!({"voice": null, "text": "Acme Notes"});
    let middle = scene("why", json!([text("line", "Notes that organize themselves", 0.4, 0.05)]));
    let mut outro = scene("outro", json!([text("name", "Acme Notes", 0.3, 0.08), text("cta", "Try it free", 0.6, 0.04)]));
    outro["narration"] = json!({"voice": null, "text": "Try Acme Notes free today."});
    let p = proposal(&tl(json!([intro, middle, outro])));
    let title = field(&p, "intro_title");
    assert_eq!((title.label.as_str(), title.places.len(), title.also_spoken, title.spoken), ("Intro: Title", 3, true, false));
    assert_eq!(title.scenes, [0, 2]);
    assert_eq!(title.why, "Shown in 2 scenes");
    // A narration that only mentions it is its own field (rewriting it is the point of the field).
    let voice = field(&p, "voice_outro");
    assert!(voice.spoken && voice.label == "Voice: outro", "{voice:?}");
    assert_eq!(field(&p, "outro_cta").label, "Outro: Button");
}

#[test]
fn one_value_fills_every_place_of_a_field() {
    let mut intro = scene("intro", json!([text("title", "Acme Notes", 0.4, 0.08)]));
    intro["narration"] = json!({"voice": null, "text": "Acme Notes"});
    let outro = scene("outro", json!([text("name", "Acme Notes", 0.3, 0.08)]));
    let t = build_default(&tl(json!([intro, outro])), &Choices::default());
    let filled = t.fill(json!({"intro_title": "Tide Clock"}).as_object().unwrap()).unwrap();
    assert_eq!(filled["scenes"][0]["layers"][0]["text"], "Tide Clock");
    assert_eq!(filled["scenes"][0]["narration"]["text"], "Tide Clock");
    assert_eq!(filled["scenes"][1]["layers"][0]["text"], "Tide Clock");
    assert!(!filled.to_string().contains("Acme"), "no old text is left");
}

#[test]
fn labels_come_from_the_scene_and_the_layers_role_or_its_size() {
    let s1 = scene("s1", json!([text("t-1", "Big words", 0.3, 0.09), text("t-2", "smaller words below", 0.6, 0.04)]));
    let s2 = scene("cta", json!([text("cta", "Order now", 0.5, 0.05), text("kicker", "Last chance", 0.3, 0.03)]));
    let p = proposal(&tl(json!([s1, s2])));
    let labels: Vec<&str> = p.fields.iter().map(|f| f.label.as_str()).collect();
    assert!(labels.contains(&"Scene 1: Text"), "{labels:?}");
    assert!(labels.contains(&"Call to action: Button") && labels.contains(&"Call to action: Line above the title"), "{labels:?}");
    assert_eq!(p.scenes.iter().map(|s| s.label.as_str()).collect::<Vec<_>>(), ["Scene 1", "Call to action"]);
}

#[test]
fn a_limit_grows_with_headroom_but_never_past_what_the_box_holds() {
    let wide = scene("a", json!([text("title", "Short title", 0.3, 0.05)]));
    let narrow = scene("b", json!([{"id": "tag", "kind": "text", "text": "Short title too", "x": 0.1, "y": 0.3, "width": 0.12, "font_size": 0.08}]));
    let p = proposal(&tl(json!([wide, narrow])));
    let a = field(&p, "a_title");
    assert_eq!(a.max, Some(25.0), "11 characters: about half again and at least ten more, rounded to 5");
    let b = field(&p, "b_tag");
    assert!(b.max.unwrap() >= 15.0 && b.max.unwrap() < 25.0, "a narrow box with big type holds little more than what is there: {:?}", b.max);
    // Chinese: the limits count full-width characters.
    let zh = scene("c", json!([text("title", "春季新品发布会", 0.3, 0.06)]));
    let p = proposal(&tl(json!([zh])));
    assert_eq!(p.limits, "full-width");
    assert!(field(&p, "c_title").max.unwrap() >= 7.0);
    // A master's own limit is kept as it is.
    let t = template::load(&shipped().join("tips-list")).unwrap();
    let p = proposal(&t.fill(&Map::new()).unwrap());
    assert_eq!(field(&p, "point_1_headline").max, Some(36.0));
}

#[test]
fn a_masters_instances_are_a_group_that_can_have_fewer_or_more() {
    let t = template::load(&shipped().join("tips-list")).unwrap();
    let sample = t.fill(&Map::new()).unwrap();
    let p = proposal(&sample);
    assert_eq!(p.groups.len(), 1);
    let g = &p.groups[0];
    assert_eq!((g.id.as_str(), g.label.as_str(), g.item.as_str(), g.count, g.min, g.max, g.source.as_str()), ("point", "Points", "point", 5, 2, 8, "master"));
    let item2: Vec<&str> = p.fields.iter().filter(|f| f.item == Some(2)).map(|f| f.label.as_str()).collect();
    assert_eq!(item2, ["Voice: point 2", "Point 2: Headline", "Point 2: Body"]);
    // Saved: the sample is the project's five, and up to eight can be filled.
    let dir = tmp("group-more");
    project(&dir.join("p"), &sample, Some(&t));
    let (mine, _) = save_project(&dir.join("p"), &Choices::default(), &dir.join("mine")).unwrap();
    let group = &mine.meta.groups[0];
    assert_eq!((group.items.len(), group.sample, group.min), (8, Some(5), 2));
    assert_eq!(mine.fill(&Map::new()).unwrap()["scenes"].as_array().unwrap().len(), 7, "the sample is the project");
    let more = mine.fill(json!({"point": 7, "point_7_headline": "Seven"}).as_object().unwrap()).unwrap();
    let ids: Vec<&str> = more["scenes"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["intro", "point-1", "point-2", "point-3", "point-4", "point-5", "point-6", "point-7", "wrap"]);
    // An added item is another instance of the master: numbered by position, its own values.
    let mut v = more.clone();
    vimmer_dsl::components::materialize(&mut v).unwrap();
    assert!(v["scenes"][7].to_string().contains("Seven"));
    let fewer = mine.fill(json!({"point": 2}).as_object().unwrap()).unwrap();
    assert_eq!(fewer["scenes"].as_array().unwrap().len(), 4);
    // The intro's "5 things" is bound to the count and follows it.
    let mut v = fewer;
    vimmer_dsl::components::materialize(&mut v).unwrap();
    assert!(v.to_string().contains("2 things to know about"), "{}", v["scenes"][0]);
    let _ = fs::remove_dir_all(&dir);
}

fn step(k: usize, title: &str) -> Value {
    let mut s = scene(&format!("step-{k}"), json!([
        {"id": "bg", "kind": "shape", "x": 0, "y": 0, "width": 1, "height": 1, "fill": "#101828"},
        text("label", "PRO TIP", 0.1, 0.03),
        text("num", &format!("Step {k}"), 0.2, 0.04),
        text("title", title, 0.4, 0.07),
    ]));
    s["narration"] = json!({"voice": null, "text": format!("Here is step {k}: {title}.")});
    s
}

#[test]
fn scenes_laid_out_alike_are_a_group_and_their_numbers_and_labels_stay_fixed() {
    let mut intro = scene("intro", json!([text("title", "3 steps to better sleep", 0.4, 0.08)]));
    intro["narration"] = json!({"voice": null, "text": "Three steps to better sleep."});
    let outro = scene("outro", json!([text("bye", "Sleep well", 0.4, 0.08)]));
    let timeline = tl(json!([intro, step(1, "Dim the lights"), step(2, "Put the phone away"), step(3, "Keep it cool"), outro]));
    let p = proposal(&timeline);
    let g = &p.groups[0];
    assert_eq!((g.id.as_str(), g.count, g.source.as_str(), g.label.as_str()), ("step", 3, "layout", "Steps"));
    let label = p.fields.iter().find(|f| f.item == Some(1) && f.example == "PRO TIP").unwrap();
    assert!(!label.keep && label.why == "Same in every step", "{label:?}");
    let num = p.fields.iter().find(|f| f.item == Some(2) && f.example == "Step 2").unwrap();
    assert!(!num.keep && num.why == "Numbers the steps", "{num:?}");
    let titles: Vec<&Value> = p.fields.iter().filter(|f| f.keep && f.group.is_some() && !f.spoken).map(|f| &f.example).collect();
    assert_eq!(titles, ["Dim the lights", "Put the phone away", "Keep it cool"]);
    // The intro's "3 steps" follows the count.
    assert_eq!(field(&p, "intro_title").counted.as_deref(), Some("{{count.step}} steps to better sleep"));
    let t = build_default(&timeline, &Choices::default());
    let five = t.fill(json!({"step": 5}).as_object().unwrap()).unwrap();
    let scenes = five["scenes"].as_array().unwrap();
    assert_eq!(scenes.len(), 7);
    assert_eq!(scenes[0]["layers"][0]["text"], "5 steps to better sleep");
    assert_eq!(scenes[4]["layers"][2]["text"], "Step 4", "a copy is renumbered");
    assert_eq!(scenes[5]["layers"][2]["text"], "Step 5");
    assert_eq!(scenes[4]["id"], "step-4");
    assert_eq!(scenes[4]["layers"][3]["text"], "Dim the lights", "its example is the first step's, in turn");
    assert_eq!(scenes[4]["layers"][1]["text"], "PRO TIP");
    let two = t.fill(json!({"step": 2}).as_object().unwrap()).unwrap();
    assert_eq!(two["scenes"][0]["layers"][0]["text"], "2 steps to better sleep");
    // Not repeated, if the user says so: every step is its own fields, no copies.
    let mut c = Choices::default();
    c.groups.insert("step".into(), GroupChoice { keep: Some(false), ..Default::default() });
    let t = build_default(&timeline, &c);
    assert!(t.meta.groups.is_empty());
    assert_eq!(t.fill(&Map::new()).unwrap()["scenes"].as_array().unwrap().len(), 5);
}

#[test]
fn a_middle_scene_with_its_own_fields_may_be_left_out() {
    let timeline = tl(json!([
        scene("intro", json!([text("t", "Hello", 0.4, 0.08)])),
        scene("proof", json!([text("t", "Loved by 10,000 teams", 0.4, 0.06)])),
        scene("end", json!([text("t", "Bye", 0.4, 0.08)])),
    ]));
    let p = proposal(&timeline);
    assert_eq!(p.scenes.iter().map(|s| s.can_be_optional).collect::<Vec<_>>(), [false, true, false]);
    assert!(p.scenes.iter().all(|s| !s.optional), "nothing is left out unless the user says so");
    let c = Choices { optional: Some(vec!["proof".into()]), ..Default::default() };
    let t = build_default(&timeline, &c);
    assert_eq!(t.meta.groups[0].min, 0);
    assert_eq!(t.fill(&Map::new()).unwrap()["scenes"].as_array().unwrap().len(), 3, "the sample keeps it");
    assert_eq!(t.fill(json!({"opt_proof": 0}).as_object().unwrap()).unwrap()["scenes"].as_array().unwrap().len(), 2);
}

#[test]
fn pictures_clips_numbers_the_logo_and_the_accent_colour_are_fields() {
    let mut a = scene("a", json!([
        {"id": "logo", "kind": "image", "src": "assets/brand-logo.png", "x": 0.8, "y": 0.05, "width": 0.1, "height": 0.1},
        {"id": "stat", "kind": "counter", "from": 0, "to": 42, "x": 0.1, "y": 0.3, "width": 0.4, "color": "#e11d48"},
        {"id": "bar", "kind": "shape", "x": 0, "y": 0.9, "width": 1, "height": 0.02, "fill": "#e11d48"},
    ]));
    a["image"] = json!("assets/hero.jpg");
    let mut b = scene("b", json!([{"id": "logo", "kind": "image", "src": "assets/brand-logo.png", "x": 0.8, "y": 0.05, "width": 0.1, "height": 0.1}, text("t", "Thanks", 0.4, 0.06)]));
    b["video"] = json!({"src": "assets/clip.mp4", "volume": 1, "fit": "cover"});
    b["layers"].as_array_mut().unwrap().push(json!({"id": "deco", "kind": "shape", "x": 0, "y": 0, "width": 0.1, "height": 0.1, "fill": "#e11d48"}));
    let p = proposal(&tl(json!([a, b])));
    let logo = field(&p, "a_logo");
    assert_eq!((logo.kind, logo.label.as_str(), logo.places.len()), (SlotKind::Image, "A: Logo", 2));
    assert_eq!(field(&p, "a_picture").kind, SlotKind::Image);
    assert_eq!(field(&p, "b_clip").kind, SlotKind::Video);
    let stat = field(&p, "a_number");
    assert_eq!((stat.kind, stat.min, stat.max), (SlotKind::Number, Some(0.0), Some(99.0)));
    let accent = field(&p, "accent_color");
    assert_eq!((accent.example.as_str(), accent.places.len()), (Some("#e11d48"), 3));
    // Shapes and the dark background stay design.
    assert!(!p.fields.iter().any(|f| f.example == "#101828"));
}

#[test]
fn narration_is_one_spoken_field_per_scene_and_a_recording_is_kept() {
    let mut a = scene("a", json!([text("t", "Hello", 0.4, 0.08)]));
    a["narration"] = json!({"voice": "af_heart", "text": "Hello and welcome to the show."});
    let mut b = scene("b", json!([text("t", "Bye", 0.4, 0.08)]));
    b["narration"] = json!({"voice": null, "text": "See you next time."});
    b["audio"] = json!({"src": "assets/take.wav"});
    let p = proposal(&tl(json!([a, b])));
    let voice = field(&p, "voice_a");
    assert!(voice.spoken && voice.max.unwrap() >= 50.0);
    assert!(!p.fields.iter().any(|f| f.example == "See you next time."), "a recorded scene says what it recorded");
    assert!(p.notes.iter().any(|n| n.contains("own recording")));
}

#[test]
fn a_users_choices_correct_the_proposal() {
    let timeline = tl(json!([scene("a", json!([text("t", "Hello there", 0.4, 0.08), text("u", "More words here", 0.6, 0.04)]))]));
    let mut c = Choices { name: Some("  My launch  ".into()), summary: Some("For launches.".into()), ..Default::default() };
    c.fields.insert("a_u".into(), FieldChoice { keep: Some(false), ..Default::default() });
    c.fields.insert("a_t".into(), FieldChoice { label: Some("Headline".into()), max: Some(40.0), ..Default::default() });
    let t = build_default(&timeline, &c);
    assert_eq!((t.meta.name.as_str(), t.meta.summary.as_str()), ("My launch", "For launches."));
    assert_eq!(t.meta.slots.len(), 1);
    assert_eq!((t.meta.slots[0].label.as_str(), t.meta.slots[0].max), ("Headline", Some(40.0)));
    assert_eq!(t.timeline["scenes"][0]["layers"][1]["text"], "More words here", "a fixed text stays as it is");
    // A limit below the example is raised to it.
    c.fields.insert("a_t".into(), FieldChoice { max: Some(3.0), ..Default::default() });
    assert_eq!(build_default(&timeline, &c).meta.slots[0].max, Some(11.0));
}

#[test]
fn a_saved_template_is_a_normal_folder_with_the_files_it_needs() {
    let dir = tmp("folder");
    let p = dir.join("Project");
    fs::create_dir_all(p.join("assets")).unwrap();
    fs::write(p.join("assets/hero.jpg"), b"hero").unwrap();
    fs::write(p.join("assets/unused.jpg"), b"unused").unwrap();
    let outside = dir.join("elsewhere.png");
    fs::write(&outside, b"elsewhere").unwrap();
    // A file named by id (media.json), one by an absolute path, one of the app's library.
    fs::write(p.join("media.json"), json!({"version": 1, "assets": [{"id": "m-hero", "path": "assets/hero.jpg", "kind": "image", "key": "k", "bytes": 4, "modifiedMs": 1}]}).to_string()).unwrap();
    let mut a = scene("a", json!([text("t", "Hello", 0.4, 0.08), {"id": "pic", "kind": "image", "src": outside.display().to_string(), "x": 0.1, "y": 0.1, "width": 0.2, "height": 0.2}]));
    a["image"] = json!("asset:m-hero");
    a["sfx"] = json!([{"src": "assets/sfx/click.wav", "at_ms": 100}]);
    project(&p, &tl(json!([a])), None);
    let root = dir.join("My templates");
    let (t, saved) = save_project(&p, &Choices::default(), &root).unwrap();
    assert_eq!(saved.id, "coffee-launch");
    let loaded = template::load(&root.join("coffee-launch")).unwrap();
    assert_eq!(loaded.meta.schema, SCHEMA);
    assert_eq!(loaded.asset_files(), ["assets/hero.jpg", "assets/project/elsewhere.png"], "only what it uses");
    assert_eq!(field_example(&loaded, "a_picture"), "assets/hero.jpg");
    assert_eq!(field_example(&loaded, "a_picture_2"), "assets/project/elsewhere.png", "two pictures of a scene: two fields");
    assert!(t.timeline.to_string().contains("assets/sfx/click.wav"), "the app's own sounds stay by path");
    // Another save of the same project gets its own folder.
    let (_, again) = save_project(&p, &Choices::default(), &root).unwrap();
    assert_eq!(again.id, "coffee-launch-2");
    assert!(!root.read_dir().unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with(".saving")));
    // A project from it: the template's files are copied in and the video is the project's.
    let diff = same_video(&p, &t.dir, &dir.join("again")).unwrap();
    assert!(diff.is_empty(), "{diff:#?}");
    let _ = fs::remove_dir_all(&dir);
}

fn field_example(t: &Template, id: &str) -> String {
    t.slot(id).unwrap_or_else(|| panic!("no slot {id}")).example.as_str().unwrap().to_string()
}

#[test]
fn user_templates_are_listed_renamed_and_a_broken_folder_is_named() {
    let dir = tmp("user");
    let root = dir.join("My templates");
    let p = dir.join("P");
    project(&p, &tl(json!([scene("a", json!([text("t", "Hello", 0.4, 0.08)]))])), None);
    save_project(&p, &Choices { name: Some("Zebra".into()), ..Default::default() }, &root).unwrap();
    save_project(&p, &Choices { name: Some("apple".into()), ..Default::default() }, &root).unwrap();
    fs::create_dir_all(root.join("notes")).unwrap();
    fs::create_dir_all(root.join("bad-json")).unwrap();
    fs::write(root.join("bad-json/template.json"), "{").unwrap();
    // A folder received from someone else whose picture did not come with it.
    let copy = root.join("from-a-friend");
    let mut opts = fs_extra_copy(&root.join("zebra"), &copy);
    fs::remove_file(copy.join("assets/missing.jpg")).ok();
    opts.push(());
    fs::create_dir_all(root.join(".saving-1-x")).unwrap();
    let (found, broken) = list_user(&root);
    assert_eq!(found.iter().map(|t| t.meta.name.as_str()).collect::<Vec<_>>(), ["apple", "Zebra", "Zebra"]);
    let why: BTreeMap<String, String> = broken.into_iter().map(|b| (b.folder, b.why)).collect();
    assert_eq!(why.keys().collect::<Vec<_>>(), ["bad-json", "notes"]);
    assert!(why["notes"].contains("no template.json"));
    assert!(why["bad-json"].contains("is not valid"));
    // Missing example files are named.
    let mut meta: Value = serde_json::from_str(&fs::read_to_string(copy.join("template.json")).unwrap()).unwrap();
    meta["slots"].as_array_mut().unwrap().push(json!({"id": "pic", "label": "Picture", "kind": "image", "example": "assets/missing.jpg"}));
    fs::write(copy.join("template.json"), meta.to_string()).unwrap();
    let mut timeline: Value = serde_json::from_str(&fs::read_to_string(copy.join("timeline.json")).unwrap()).unwrap();
    timeline["scenes"][0]["image"] = json!("{{pic}}");
    fs::write(copy.join("timeline.json"), timeline.to_string()).unwrap();
    let (_, broken) = list_user(&root);
    assert!(broken.iter().any(|b| b.folder == "from-a-friend" && b.why.contains("assets/missing.jpg")), "{broken:?}");
    // Rename: the name changes, the folder stays.
    let renamed = rename_user(&root.join("apple"), "  Apple pie  ").unwrap();
    assert_eq!((renamed.meta.name.as_str(), renamed.dir.file_name().unwrap().to_str()), ("Apple pie", Some("apple")));
    assert!(rename_user(&root.join("apple"), " ").is_err());
    let _ = fs::remove_dir_all(&dir);
}

fn fs_extra_copy(from: &Path, to: &Path) -> Vec<()> {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap().flatten() {
        if e.path().is_dir() {
            fs_extra_copy(&e.path(), &to.join(e.file_name()));
        } else {
            fs::copy(e.path(), to.join(e.file_name())).unwrap();
        }
    }
    Vec::new()
}
