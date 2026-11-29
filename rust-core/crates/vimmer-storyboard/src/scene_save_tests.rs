use super::*;
use crate::scene_template::{Fit, LookName};

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("vimmer-scene-save-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn video(w: u32, h: u32, scenes: Value) -> Value {
    json!({"fps": 30, "resolution": {"width": w, "height": h}, "subtitles": [], "scenes": scenes})
}

fn plain(id: &str, bg: &str) -> Value {
    json!({"id": id, "duration_ms": 3000, "text": null, "highlights": [], "image": null, "motion": "static", "audio": null,
        "layers": [{"id": "bg", "kind": "shape", "x": 0, "y": 0, "width": 1, "height": 1, "fill": bg, "z": -10}]})
}

/// A dark card: background, title, a quieter line, an accent rule and a see-through panel.
fn card() -> Value {
    json!({"id": "card", "duration_ms": 4000, "text": null, "highlights": [], "image": null, "motion": "static", "audio": null,
        "narration": {"voice": "af_heart", "text": "Here is the plan."},
        "transition_in": {"kind": "fade", "duration_ms": 400},
        "layers": [
            {"id": "bg", "kind": "shape", "x": 0, "y": 0, "width": 1, "height": 1, "fill": "#0b0b12", "z": -10},
            {"id": "panel", "kind": "shape", "x": 0.08, "y": 0.2, "width": 0.5, "height": 0.6, "fill": "#ffffff0f", "stroke": "#ffffff26", "stroke_width": 0.002, "z": -2},
            {"id": "title", "kind": "text", "x": 0.1, "y": 0.3, "width": 0.45, "text": "Our plan for spring", "font_size": 0.07, "color": "#fafafa", "font": "heading"},
            {"id": "sub", "kind": "text", "x": 0.1, "y": 0.5, "width": 0.45, "text": "Three things we will do first", "font_size": 0.035, "color": "#a1a1aa"},
            {"id": "rule", "kind": "shape", "shape": "line", "x": 0.1, "y": 0.45, "width": 0.2, "height": 0, "stroke": "#6366f1", "stroke_width": 0.004},
            {"id": "glow", "kind": "shape", "shape": "ellipse", "x": 0.8, "y": 0.5, "width": 0.3, "height": 0.5, "anchor": "center", "fill": "#6366f133", "z": -5}
        ]})
}

fn role_of(p: &SceneProposal, c: &str) -> (Role, bool) {
    let c = p.colors.iter().find(|x| x.color == c).unwrap_or_else(|| panic!("no {c} in {:?}", p.colors.iter().map(|c| &c.color).collect::<Vec<_>>()));
    (c.role, c.sure)
}

fn project(name: &str, timeline: &Value) -> PathBuf {
    let dir = temp(name);
    fs::write(dir.join("timeline.json"), serde_json::to_string_pretty(timeline).unwrap()).unwrap();
    dir
}

fn info() -> ProjectInfo {
    ProjectInfo { name: "Spring launch".into() }
}

/// Saves scene `id`, checks it and returns it with the check.
fn save_and_verify(name: &str, timeline: &Value, id: &str, choices: &SceneChoices) -> (SceneProposal, SceneTemplate, Verification) {
    let dir = project(name, timeline);
    let p = apply(propose(timeline, id, &info()).unwrap(), choices);
    let root = dir.join("My scenes");
    let (t, saved) = save(&p, timeline, &dir, &root).unwrap();
    assert_eq!(saved.dir, root.join(&saved.id).display().to_string());
    let v = verify(timeline, &dir, id, &t, &dir.join("work")).unwrap();
    (p, t, v)
}

#[test]
fn every_colour_gets_a_role_from_what_can_be_known() {
    let tl = video(1920, 1080, json!([plain("a", "#0b0b12"), card()]));
    let p = propose(&tl, "card", &info()).unwrap();
    assert_eq!(role_of(&p, "#0b0b12"), (Role::Background, true));
    assert_eq!(role_of(&p, "#fafafa"), (Role::Text, true));
    assert_eq!(role_of(&p, "#a1a1aa"), (Role::Secondary, true));
    assert_eq!(role_of(&p, "#6366f1"), (Role::Accent, true), "the only strong colour");
    assert_eq!(role_of(&p, "#6366f133").0, Role::Accent, "a tint of the accent is the accent");
    assert_eq!(role_of(&p, "#ffffff0f"), (Role::Panel, true));
    assert_eq!(role_of(&p, "#ffffff26"), (Role::Panel, true));
    assert!(p.adapt, "{:?}", p.reasons);
    assert_eq!((p.own.look, p.contrast.look), (LookName::Dark, LookName::Light));
    assert_ne!(p.contrast.accent.as_deref(), Some("#6366f1"), "another accent");
    // The fields: this scene's texts, a spoken line that starts empty (the scene's narration is
    // only remembered).
    let labels: Vec<&str> = p.fields.iter().map(|f| f.label.as_str()).collect();
    assert_eq!(labels, ["Title", "Subtitle"], "{:?}", p.fields);
    assert_eq!(p.narration.as_deref(), Some("Here is the plan."));
    let (meta, scene) = build(&p, "my-card");
    let narration = meta.slots.iter().find(|s| s.spoken).unwrap();
    assert_eq!((narration.example.as_str(), narration.required), (Some(""), false));
    assert_eq!(scene["narration"], json!({"voice": null, "text": "{{narration}}"}));
    // Roles are placeholders with the colour's alpha.
    let at = |id: &str, k: &str| scene["layers"].as_array().unwrap().iter().find(|l| l["id"] == id).unwrap()[k].clone();
    assert_eq!(at("bg", "fill"), "{{look.bg}}");
    assert_eq!(at("title", "color"), "{{look.ink}}");
    assert_eq!(at("sub", "color"), "{{look.soft}}");
    assert_eq!(at("rule", "stroke"), "{{accent_color}}");
    assert_eq!(at("glow", "fill"), "{{accent_color}}33");
    assert_eq!(at("panel", "fill"), "{{look.surface}}");
    assert_eq!(at("panel", "stroke"), "{{look.edge}}");
    assert_eq!(meta.own_colors.as_ref().unwrap()["soft"], "#a1a1aa");
    assert_eq!(meta.slots.iter().find(|s| s.id == ACCENT_SLOT).unwrap().example, "#6366f1");
    assert!(!meta.fixed_colors);
}

#[test]
fn the_brand_says_which_colour_is_the_accent_and_which_text_is_quiet() {
    let mut s = card();
    // Two strong colours: without a brand, Vimmer cannot tell which one is the accent.
    s["layers"].as_array_mut().unwrap().push(json!({"id": "dot", "kind": "shape", "shape": "ellipse", "x": 0.7, "y": 0.2, "width": 0.05, "height": 0.09, "fill": "#14b8a6"}));
    let mut tl = video(1920, 1080, json!([s]));
    let p = propose(&tl, "card", &info()).unwrap();
    assert!(!role_of(&p, "#6366f1").1 || !role_of(&p, "#14b8a6").1, "one of them is a guess");
    assert_eq!(role_of(&p, "#14b8a6").0, Role::Keep, "the smaller one stays as it is");
    assert!(!p.adapt, "a guess keeps the colours by default");
    assert!(p.reasons.iter().any(|r| r.contains("#")), "{:?}", p.reasons);
    // The brand's primary colour is the accent, for sure.
    tl["brand"] = json!({"colors": {"primary": "#14B8A6", "muted_text": "#a1a1aa"}});
    let p = propose(&tl, "card", &info()).unwrap();
    assert_eq!(role_of(&p, "#14b8a6"), (Role::Accent, true));
    assert_eq!(role_of(&p, "#a1a1aa"), (Role::Secondary, true));
    assert_eq!(role_of(&p, "#6366f1").0, Role::Keep, "the other strong colour is kept");
}

#[test]
fn text_on_the_accent_and_on_a_kept_colour_stays_readable() {
    let tl = video(1920, 1080, json!([{"id": "cta", "duration_ms": 3000, "text": null, "highlights": [], "image": null, "motion": "static", "audio": null, "layers": [
        {"id": "bg", "kind": "shape", "x": 0, "y": 0, "width": 1, "height": 1, "fill": "#f4efe6", "z": -10},
        {"id": "button", "kind": "shape", "x": 0.3, "y": 0.6, "width": 0.4, "height": 0.12, "fill": "#d9381e", "corner_radius": 0.02},
        {"id": "label", "kind": "text", "x": 0.3, "y": 0.62, "width": 0.4, "text": "Book now", "font_size": 0.05, "color": "#ffffff", "align": "center"},
        {"id": "sticker", "kind": "shape", "x": 0.7, "y": 0.1, "width": 0.2, "height": 0.1, "fill": "#fde68a"},
        {"id": "sticker-text", "kind": "text", "x": 0.7, "y": 0.12, "width": 0.2, "text": "NEW", "font_size": 0.04, "color": "#161412"},
        {"id": "title", "kind": "text", "x": 0.1, "y": 0.2, "width": 0.5, "text": "Spring sale", "font_size": 0.08, "color": "#161412"}
    ]}]));
    let p = propose(&tl, "cta", &info()).unwrap();
    assert_eq!(role_of(&p, "#ffffff"), (Role::OnAccent, true));
    assert_eq!(role_of(&p, "#fde68a").0, Role::Keep, "a pale yellow is a colour of its own");
    // The same dark colour is the main text on the background and the text on the kept sticker.
    assert_eq!(role_of(&p, "#161412"), (Role::Text, false), "used in two ways: not sure");
    assert!(!p.adapt);
    // On the dark look, "NEW" would turn light on a yellow sticker kept as it is.
    assert!(p.reasons.iter().any(|r| r.contains("“NEW”")), "{:?}", p.reasons);
    // Keeping that colour fixes it... but the title then stays dark on a dark background: the
    // preview's check says so. The user keeps the scene's own colours instead.
    let kept = apply(p.clone(), &SceneChoices { colors: [("#161412".to_string(), Role::Keep)].into(), ..Default::default() });
    let (w, h) = (1920.0, 1080.0);
    let dark = on_contrast(&SceneProposal { adapt: true, ..kept.clone() });
    assert!(unreadable(&dark, w / h, &kept.contrast.bg).iter().any(|u| u.layer == "title"));
}

#[test]
fn a_scene_over_a_picture_keeps_its_colours() {
    let tl = video(1920, 1080, json!([{"id": "photo", "duration_ms": 4000, "text": null, "highlights": [], "image": "media/harbour.jpg", "motion": "static", "audio": null, "layers": [
        {"id": "shade", "kind": "shape", "x": 0, "y": 0.7, "width": 1, "height": 0.3, "fill": "#00000099"},
        {"id": "caption", "kind": "text", "x": 0.05, "y": 0.8, "width": 0.9, "text": "The harbour at dawn", "font_size": 0.05, "color": "#ffffff"}
    ]}]));
    let p = propose(&tl, "photo", &info()).unwrap();
    assert!(p.colors.iter().all(|c| c.role == Role::Keep && c.sure), "{:?}", p.colors);
    assert!(!p.adapt);
    assert!(p.reasons[0].contains("picture"));
    assert!(p.added_background.is_none(), "a picture is the background");
    assert!(p.fields.iter().any(|f| f.kind == SlotKind::Image && f.example == "media/harbour.jpg"));
}

#[test]
fn a_kept_scene_is_saved_with_its_colours_and_marked() {
    let dir = temp("fixed");
    fs::create_dir_all(dir.join("media")).unwrap();
    fs::write(dir.join("media/harbour.jpg"), b"jpeg bytes").unwrap();
    let tl = video(1920, 1080, json!([{"id": "photo", "duration_ms": 4000, "text": null, "highlights": [], "image": "media/harbour.jpg", "motion": "static", "audio": null, "layers": [
        {"id": "caption", "kind": "text", "x": 0.05, "y": 0.8, "width": 0.9, "text": "The harbour at dawn", "font_size": 0.05, "color": "#ffffff"}
    ]}]));
    fs::write(dir.join("timeline.json"), tl.to_string()).unwrap();
    let p = propose(&tl, "photo", &info()).unwrap();
    let root = dir.join(USER_SCENES_DIR);
    let (t, saved) = save(&p, &tl, &dir, &root).unwrap();
    assert!(t.meta.fixed_colors && t.meta.own_colors.is_none() && t.slot(ACCENT_SLOT).is_none());
    assert_eq!((t.meta.category.as_str(), saved.id.as_str()), (CATEGORY, "my-photo"));
    let text = fs::read_to_string(t.dir.join("landscape.json")).unwrap();
    assert!(!text.contains("{{look."), "no look colour");
    // Its picture is its own file, named by its content.
    let image = t.meta.slots.iter().find(|s| s.kind == SlotKind::Image).unwrap();
    let path = image.example.as_str().unwrap();
    assert!(path.starts_with("assets/scene-library/my-photo/harbour-") && t.dir.join(path).is_file(), "{path}");
    // Inserted into a light video, it is exactly as it was.
    let host = video(1920, 1080, json!([plain("a", "#f4efe6")]));
    let f = t.fill_into(&host, Some(0), &Map::new()).unwrap();
    assert_eq!(f.scene["layers"][0]["color"], "#ffffff");
    let v = verify(&tl, &dir, "photo", &t, &dir.join("work")).unwrap();
    assert!(v.round_trip.is_empty() && v.adaptation.is_empty(), "{v:?}");
}

#[test]
fn saved_and_inserted_back_it_is_the_same_scene_and_on_the_other_look_it_reads() {
    let tl = video(1920, 1080, json!([plain("a", "#0b0b12"), card(), plain("b", "#0b0b12")]));
    let (p, t, v) = save_and_verify("card", &tl, "card", &SceneChoices::default());
    assert!(p.adapt);
    assert!(v.round_trip.is_empty(), "{:?}", v.round_trip);
    assert!(v.adaptation.is_empty(), "{:?}", v.adaptation);
    // On the light look: the light background, dark text, the other accent with the tint's alpha.
    let at = |id: &str, k: &str| v.adapted["layers"].as_array().unwrap().iter().find(|l| l["id"] == id).unwrap()[k].clone();
    assert_eq!(at("bg", "fill"), "#f4efe6");
    assert_eq!(at("title", "color"), "#161412");
    let accent = p.contrast.accent.clone().unwrap();
    assert_eq!(at("rule", "stroke"), accent.as_str());
    assert_eq!(at("glow", "fill"), format!("{accent}33").as_str());
    // The review's preview is what the saved scene really gives there.
    let preview = on_contrast(&p);
    for id in ["bg", "title", "sub", "rule", "glow", "panel"] {
        let l = preview["layers"].as_array().unwrap().iter().find(|l| l["id"] == id).unwrap();
        for k in ["fill", "stroke", "color"] {
            if l.get(k).is_some() {
                assert_eq!(l[k], at(id, k), "{id}.{k}");
            }
        }
    }
    // The same look, another video: its own grays where they read, the video's background.
    let other = video(1920, 1080, json!([plain("x", "#1a1a2e")]));
    let f = t.fill_into(&other, Some(0), &Map::new()).unwrap();
    assert_eq!(f.scene["layers"][0]["fill"], "#1a1a2e");
    assert_eq!(f.scene["layers"][3]["color"], "#a1a1aa");
}

#[test]
fn an_instance_saves_its_masters_design_with_its_own_content() {
    let master = json!({"id": "point", "name": "Point", "slots": [
        {"id": "headline", "label": "Headline", "kind": "text", "example": "A point", "max": 40},
        {"id": "detail", "label": "Detail", "kind": "text", "example": "Why it matters", "max": 90}],
        "scene": {"duration_ms": 3500, "text": null, "highlights": [], "image": null, "motion": "static", "audio": null, "layers": [
            {"id": "bg", "kind": "shape", "x": 0, "y": 0, "width": 1, "height": 1, "fill": "#101820", "z": -10},
            {"id": "h", "kind": "text", "x": 0.1, "y": 0.3, "width": 0.8, "text": "[[headline]]", "font_size": 0.07, "color": "#ffffff", "font": "heading"},
            {"id": "d", "kind": "text", "x": 0.1, "y": 0.5, "width": 0.8, "text": "[[detail]]", "font_size": 0.035, "color": "#9ca3af"}]}});
    let mut tl = video(1920, 1080, json!([
        {"id": "p1", "master": "point", "values": {"headline": "Plant early", "detail": "Seeds need cold nights"}},
        {"id": "p2", "master": "point", "values": {"headline": "Water often", "detail": "Little and often"}}]));
    tl["components"] = json!({"scenes": [master]});
    let p = propose(&tl, "p2", &info()).unwrap();
    assert_eq!(p.master.as_deref(), Some("Point"));
    assert_eq!(p.name, "Point");
    let fields: Vec<(&str, &str)> = p.fields.iter().map(|f| (f.label.as_str(), f.example.as_str().unwrap())).collect();
    assert_eq!(fields, [("Headline", "Water often"), ("Detail", "Little and often")], "the master's labels, this scene's content");
    assert_eq!(p.fields[1].max, Some(90.0), "the master's own limit");
    let (_, _, v) = save_and_verify("instance", &tl, "p2", &SceneChoices::default());
    assert!(v.round_trip.is_empty() && v.adaptation.is_empty(), "{v:?}");
}

#[test]
fn a_scene_on_the_frames_colour_gets_that_background_and_its_brand_colours_written_out() {
    let mut tl = video(1920, 1080, json!([{"id": "hello", "duration_ms": 2500, "text": null, "highlights": [], "image": null, "motion": "static", "audio": null, "layers": [
        {"id": "t", "kind": "text", "x": 0.1, "y": 0.4, "width": 0.8, "text": "Hello there", "font_size": 0.08}]}]));
    tl["brand"] = json!({"colors": {"background": "#fff8f0", "text": "#2a1a10"}});
    let p = propose(&tl, "hello", &info()).unwrap();
    assert_eq!(p.added_background.as_deref(), Some("background"));
    assert_eq!(p.scene["layers"][0]["fill"], "#fff8f0");
    assert_eq!(p.scene["layers"][1]["color"], "#2a1a10", "the brand's text colour, written out");
    assert_eq!(role_of(&p, "#2a1a10"), (Role::Text, true));
    let (_, _, v) = save_and_verify("frame", &tl, "hello", &SceneChoices::default());
    assert!(v.round_trip.is_empty() && v.adaptation.is_empty(), "{v:?}");
}

#[test]
fn a_scene_is_saved_for_the_format_it_was_made_in_only() {
    let mut s = card();
    s["id"] = json!("tall");
    let tl = video(1080, 1920, json!([s]));
    let (p, t, v) = save_and_verify("portrait", &tl, "tall", &SceneChoices::default());
    assert_eq!(p.format, Format::Portrait);
    assert_eq!(t.meta.formats, [Format::Portrait]);
    assert!(t.dir.join("portrait.json").is_file() && !t.dir.join("landscape.json").exists());
    assert!(v.round_trip.is_empty(), "{:?}", v.round_trip);
    let wide = video(1920, 1080, json!([plain("a", "#000000")]));
    assert!(t.fill_into(&wide, Some(0), &Map::new()).unwrap_err().to_string().contains("no landscape version"));
}

#[test]
fn the_users_choices_win() {
    let tl = video(1920, 1080, json!([card()]));
    let p = propose(&tl, "card", &info()).unwrap();
    let c = SceneChoices {
        name: Some("  Plan card ".into()),
        summary: Some("A card for a plan".into()),
        fields: [("card_sub".to_string(), FieldChoice { keep: Some(false), label: None, max: None }), ("card_title".to_string(), FieldChoice { keep: None, label: Some("Heading".into()), max: Some(3.0) })].into(),
        colors: [("#a1a1aa".to_string(), Role::Keep)].into(),
        adapt: None,
    };
    let q = apply(p.clone(), &c);
    assert_eq!((q.name.as_str(), q.summary.as_str()), ("Plan card", "A card for a plan"));
    let title = q.fields.iter().find(|f| f.id == "card_title").unwrap_or_else(|| panic!("{:?}", q.fields.iter().map(|f| &f.id).collect::<Vec<_>>()));
    assert_eq!((title.label.as_str(), title.max), ("Heading", Some(19.0)), "never below the example's length");
    let (meta, scene) = build(&q, "my-plan-card");
    assert!(meta.slots.iter().all(|s| s.id != "card_sub"));
    assert_eq!(scene["layers"][3]["text"], "Three things we will do first", "fixed");
    assert_eq!(scene["layers"][3]["color"], "#a1a1aa", "kept");
    let fixed = apply(p, &SceneChoices { adapt: Some(false), ..Default::default() });
    let (meta, scene) = build(&fixed, "my-card");
    assert!(meta.fixed_colors && !scene.to_string().contains("{{look."));
}

#[test]
fn the_users_scenes_are_listed_renamed_and_a_broken_folder_is_reported() {
    let tl = video(1920, 1080, json!([card()]));
    let dir = project("library", &tl);
    let root = dir.join(USER_SCENES_DIR);
    let p = propose(&tl, "card", &info()).unwrap();
    let (a, _) = save(&p, &tl, &dir, &root).unwrap();
    let (b, _) = save(&p, &tl, &dir, &root).unwrap();
    assert_eq!((a.meta.id.as_str(), b.meta.id.as_str()), ("my-card", "my-card-2"));
    fs::create_dir_all(root.join("notes")).unwrap();
    fs::create_dir_all(root.join("Bad Name")).unwrap();
    fs::create_dir_all(root.join(".saving-1-x")).unwrap();
    fs::create_dir_all(root.join("my-broken")).unwrap();
    fs::write(root.join("my-broken").join(META_FILE), "{ not json").unwrap();
    let (found, broken) = list_user(&root);
    assert_eq!(found.len(), 2);
    let folders: Vec<&str> = broken.iter().map(|b| b.folder.as_str()).collect();
    assert_eq!(folders, ["Bad Name", "my-broken", "notes"]);
    assert!(broken[2].why.contains("not a scene folder"));
    let renamed = rename_user(&a.dir, "  Spring card  ").unwrap();
    assert_eq!(renamed.meta.name, "Spring card");
    assert_eq!(scene_template::load(&a.dir).unwrap().meta.name, "Spring card");
    assert!(rename_user(&a.dir, " ").is_err());
    // The built-in library reads it too: one folder, the same format.
    assert_eq!(scene_template::list(&root).0.len(), 2);
}

#[test]
fn built_in_scenes_get_exactly_the_palette_they_always_did() {
    for bg in [None, Some("#0b0b12"), Some("#f4efe6"), Some("#336699")] {
        for accent in ["#6366f1", "#ffd166", ""] {
            let fit = Fit { bg: bg.map(str::to_string), ink: Some("#eeeeee".into()), ..Fit::none() };
            for own in [LookName::Dark, LookName::Light] {
                assert_eq!(fitted_palette(own, None, &fit, accent), fit.palette(own, accent));
            }
        }
    }
}

/// A built-in library scene, inserted and then changed by hand (a colour, a shape, a text).
#[test]
fn a_built_in_scene_edited_by_hand_goes_back_and_adapts() {
    let lib = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scene-templates");
    let quote = scene_template::load(&lib.join("quote")).unwrap();
    let host = video(1920, 1080, json!([plain("a", "#0b0b12")]));
    let mut s = quote.fill_into(&host, Some(0), &Map::new()).unwrap().scene;
    let layers = s["layers"].as_array_mut().unwrap();
    for l in layers.iter_mut() {
        if l["kind"] == "text" && l["font"] == "heading" {
            l["text"] = json!("Simple beats clever, every time.");
        }
    }
    layers.push(json!({"id": "badge", "kind": "shape", "shape": "ellipse", "x": 0.9, "y": 0.12, "width": 0.05, "height": 0.09, "anchor": "center", "fill": "#6366f1"}));
    let tl = video(1920, 1080, json!([plain("a", "#0b0b12"), s]));
    let id = tl["scenes"][1]["id"].as_str().unwrap().to_string();
    let (p, _, v) = save_and_verify("builtin", &tl, &id, &SceneChoices::default());
    assert!(v.round_trip.is_empty(), "{:?}", v.round_trip);
    assert!(v.adaptation.is_empty(), "{:?} {:?}", v.adaptation, p.colors);
}

/// A scene of a project template (product-intro), with its shared layers and master.
#[test]
fn a_project_templates_scene_goes_back_and_adapts() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../templates/product-intro");
    let t = template::load(&dir).unwrap();
    let tl = t.fill(&Map::new()).unwrap();
    let ids: Vec<String> = tl["scenes"].as_array().unwrap().iter().filter_map(|s| s["id"].as_str().map(str::to_string)).collect();
    let feature = tl["scenes"].as_array().unwrap().iter().find(|s| s["master"] == "feature").and_then(|s| s["id"].as_str()).unwrap().to_string();
    assert!(ids.contains(&feature));
    let p = propose(&tl, &feature, &info()).unwrap();
    assert!(p.master.is_some());
    let (_, _, v) = save_and_verify("product", &tl, &feature, &SceneChoices::default());
    assert!(v.round_trip.is_empty(), "{:?}", v.round_trip);
    assert!(v.adaptation.is_empty(), "{:?}", v.adaptation);
}

#[test]
fn a_scene_longer_than_a_library_scene_says_so() {
    let mut s = card();
    s["duration_ms"] = json!(20000);
    let tl = video(1920, 1080, json!([s]));
    assert!(propose(&tl, "card", &info()).unwrap_err().contains("at most 15 s"));
    assert!(propose(&tl, "nope", &info()).unwrap_err().contains("no scene `nope`"));
}

/// Every scene of every shipped project template's sample and every built-in library scene's
/// sample (each format it has), saved with the default proposal and with "follow the video"
/// forced: inserted back into its video it is the same scene; on the opposite look its texts
/// read, or the default keeps its colours and says why. `cargo test sweep -- --nocapture` prints
/// the counts and every scene that does not adapt cleanly.
#[test]
fn sweep_every_shipped_scene_round_trips_and_reads() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let mut videos: Vec<(String, Value)> = Vec::new();
    let mut dirs: Vec<PathBuf> = fs::read_dir(repo.join("templates")).unwrap().flatten().map(|e| e.path()).filter(|p| p.join("template.json").is_file()).collect();
    dirs.sort();
    for d in &dirs {
        let t = template::load(d).unwrap_or_else(|e| panic!("{}: {e}", d.display()));
        videos.push((format!("template {}", t.meta.id), t.fill(&Map::new()).unwrap()));
    }
    let templates = dirs.len();
    let (library, _) = scene_template::list(&repo.join("scene-templates"));
    for t in &library {
        for f in &t.meta.formats {
            let (w, h) = f.resolution();
            let s = t.fill(*f, &Map::new(), &Fit::none()).unwrap().scene;
            videos.push((format!("library {} {}", t.meta.id, f.name()), video(w, h, json!([s]))));
        }
    }
    let (mut scenes, mut adapt_default, mut skipped) = (0, 0, Vec::new());
    let (mut failures, mut unreadable_forced) = (Vec::new(), Vec::new());
    for (name, tl) in &videos {
        for id in tl["scenes"].as_array().unwrap().iter().filter_map(|s| s["id"].as_str()) {
            let p = match propose(tl, id, &info()) {
                Ok(p) => p,
                Err(e) => {
                    skipped.push(format!("{name} / {id}: {e}"));
                    continue;
                }
            };
            scenes += 1;
            adapt_default += usize::from(p.adapt);
            let forced = apply(p.clone(), &SceneChoices { adapt: Some(true), ..Default::default() });
            for (how, q) in [("default", &p), ("forced", &forced)] {
                let diff = round_trip(tl, q);
                if !diff.is_empty() {
                    failures.push(format!("{name} / {id} ({how}): {}", diff.join("; ")));
                }
            }
            // The opposite look: what the default shows reads wherever the scene read before.
            let (w, h) = p.format.resolution();
            let aspect = f64::from(w) / f64::from(h);
            let before: BTreeSet<String> = unreadable(&p.scene, aspect, &p.own.bg).into_iter().map(|u| u.place).collect();
            let new = |q: &SceneProposal| unreadable(&on_contrast(q), aspect, if q.adapt { &q.contrast.bg } else { &q.own.bg }).into_iter().filter(|u| !before.contains(&u.place)).map(|u| format!("“{}” {:.2}:1", u.text, u.contrast)).collect::<Vec<_>>();
            let shown = new(&p);
            assert!(shown.is_empty(), "{name} / {id}: the default shows unreadable text on the other look: {shown:?}");
            let bad = new(&forced);
            if !bad.is_empty() {
                assert!(!p.adapt && !p.reasons.is_empty(), "{name} / {id}: unreadable when forced but the default adapts");
                unreadable_forced.push(format!("{name} / {id}: {}", bad.join(", ")));
            }
        }
    }
    eprintln!("sweep: {} videos ({templates} project templates, {} library scene samples), {scenes} scenes, {adapt_default} follow the video by default", videos.len(), videos.len() - templates);
    for s in &skipped {
        eprintln!("  skipped: {s}");
    }
    for s in &unreadable_forced {
        eprintln!("  forced to follow, hard to read on the other look (so the default keeps its colours): {s}");
    }
    assert!(failures.is_empty(), "round trip differs:\n{}", failures.join("\n"));
    assert!(templates >= 13 && scenes >= 100, "{templates} templates, {scenes} scenes");
}
