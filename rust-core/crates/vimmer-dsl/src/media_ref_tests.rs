use super::*;
use crate::avatar::{Avatar, SceneAvatar};
use crate::brand::{Brand, BrandFont, BrandFonts, Logo};
use crate::layer::{IconLayer, ImageLayer, Layer, VideoClip};
use crate::model::{AudioMapping, Music, Scene, SoundEffect};
use crate::voiceover::VoiceoverClip;
use std::path::{Path, PathBuf};

/// Names every field of every struct on the way to a file, without `..`: adding a field to any
/// of them stops this from compiling, so whoever adds it must decide here whether it holds a
/// file (and then visit it in `for_each_media_ref` and `for_each_media_ref_json`, and add it
/// to `MAXIMAL` below).
#[allow(dead_code, unused_variables)]
fn every_file_field_of_the_model_is_visited(t: &VideoTimeline) {
    let VideoTimeline {
        components: _,
        fps: _,
        resolution: _,
        scenes,
        subtitles: _,
        music,
        brand,
        subtitle_box: _,
        look: _,
        voiceover,
        avatar,
        settings: _,
    } = t;
    for scene in scenes {
        let Scene {
            master: _,
            values: _,
            overrides: _,
            id: _,
            duration_ms: _,
            duration_mode: _,
            text: _,
            highlights: _,
            text_style: _,
            text_layout: _,
            text_pages: _,
            image, // FILE
            motion: _,
            video,
            audio,
            narration: _,
            transition_in: _,
            keyframes: _,
            layers,
            template: _, // text params only (template.rs ParamKind)
            sfx,
            look: _,
            avatar,
            avatar_clip: _, // written by the render under the public dir, never by a user
            auto_subtitles: _,
        } = scene;
        if let Some(AudioMapping { source, offset_ms: _ }) = audio {} // FILE source
        if let Some(clip) = video {
            video_clip(clip);
        }
        for layer in layers {
            let Layer {
                id: _,
                x: _,
                y: _,
                width: _,
                height: _,
                anchor: _,
                z: _,
                start_ms: _,
                end_ms: _,
                opacity: _,
                rotation: _,
                keyframes: _,
                enter: _,
                exit: _,
                cue: _,
                content,
            } = layer;
            match content {
                LayerContent::Image(ImageLayer { src, fit: _, pan: _, corner_radius: _ }) => {} // FILE
                LayerContent::Icon(IconLayer { src, color: _ }) => {}                    // FILE
                LayerContent::Video(clip) => video_clip(clip),
                // No files in these (text, colors, numbers).
                LayerContent::Text(_)
                | LayerContent::Shape(_)
                | LayerContent::LowerThird(_)
                | LayerContent::Counter(_)
                | LayerContent::BarChart(_)
                | LayerContent::ProgressRing(_) => {}
            }
        }
        for SoundEffect { src, at_ms: _, on: _, volume: _, duck_music: _ } in sfx {} // FILE
        if let Some(SceneAvatar { enabled: _, photo, corner: _ }) = avatar {} // FILE photo
    }
    if let Some(Music {
        source, // FILE
        pick: _, // a mood: the render turns it into a library path
        volume: _,
        fade_in_ms: _,
        fade_out_ms: _,
        duck: _,
        beats: _,
        beat_sync: _,
    }) = music
    {}
    for VoiceoverClip {
        id: _,
        source, // FILE
        start_ms: _,
        trim_start_ms: _,
        trim_end_ms: _,
        gain: _,
        auto_subtitles: _,
    } in voiceover
    {}
    if let Some(a) = avatar {
        avatar_photo(a);
    }
    if let Some(Brand { colors: _, fonts, logo, text_style: _, text_layout: _, avatar }) = brand {
        let BrandFonts { heading, body } = fonts;
        for BrandFont { family: _, src } in [heading, body].into_iter().flatten() {} // FILE src
        if let Some(Logo { src, corner: _, size: _, margin: _, opacity: _, hide_on: _ }) = logo {} // FILE
        if let Some(a) = avatar {
            avatar_photo(a);
        }
    }
    fn video_clip(c: &VideoClip) {
        let VideoClip { src, trim_start_ms: _, trim_end_ms: _, speed: _, fit_time: _, fit: _, volume: _ } = c; // FILE src
    }
    fn avatar_photo(a: &Avatar) {
        let Avatar { photo, corner: _, size: _, margin: _, shape: _, border: _, enabled: _ } = a; // FILE photo
    }
}

/// One of every media field, each naming a different file.
const MAXIMAL: &str = r##"{"fps":30,"resolution":{"width":1920,"height":1080},
  "scenes":[
    {"id":"a","duration_ms":2000,"image":"f/01-image.png","audio":{"source":"f/02-audio.wav"},
     "video":{"src":"f/03-video.mp4"},
     "layers":[
       {"id":"img","kind":"image","src":"f/04-layer.png","x":0,"y":0,"width":0.2,"height":0.2},
       {"id":"t","kind":"text","text":"logo.png is just words","x":0,"y":0,"width":0.2},
       {"id":"ico","kind":"icon","src":"f/05-icon.svg","x":0,"y":0,"width":0.2,"height":0.2},
       {"id":"clip","kind":"video","src":"f/06-clip.mp4","x":0,"y":0,"width":0.2,"height":0.2}],
     "sfx":[{"src":"f/07-pop.wav","at_ms":0},{"src":"f/08-whoosh.wav","at_ms":10}],
     "avatar":{"photo":"f/09-scene-face.png"}}],
  "music":{"source":"f/10-music.mp3"},
  "voiceover":[{"id":"v1","source":"f/11-vo.wav","start_ms":0}],
  "avatar":{"photo":"f/12-face.png"},
  "brand":{"fonts":{"heading":{"family":"H","src":"f/13-h.woff2"},"body":{"family":"B","src":"f/14-b.ttf"}},
           "logo":{"src":"f/15-logo.png"},"avatar":{"photo":"f/16-brand-face.jpg"}}}"##;

fn maximal() -> VideoTimeline {
    serde_json::from_str(MAXIMAL).unwrap()
}

fn sites(t: &VideoTimeline) -> Vec<String> {
    media_refs(t).iter().map(|(s, r)| format!("{s} = {r}")).collect()
}

#[test]
fn the_maximal_timeline_has_every_field_visited_in_order_with_its_site() {
    assert_eq!(
        sites(&maximal()),
        [
            "scene `a` image = f/01-image.png",
            "scene `a` audio source = f/02-audio.wav",
            "scene `a` video src = f/03-video.mp4",
            "scene `a` layer `img` src = f/04-layer.png",
            "scene `a` layer `ico` src = f/05-icon.svg",
            "scene `a` layer `clip` src = f/06-clip.mp4",
            "scene `a` sound effect 1 src = f/07-pop.wav",
            "scene `a` sound effect 2 src = f/08-whoosh.wav",
            "scene `a` avatar photo = f/09-scene-face.png",
            "music source = f/10-music.mp3",
            "voice-over clip `v1` source = f/11-vo.wav",
            "avatar photo = f/12-face.png",
            "brand heading font src = f/13-h.woff2",
            "brand body font src = f/14-b.ttf",
            "brand logo src = f/15-logo.png",
            "brand avatar photo = f/16-brand-face.jpg",
        ]
    );
    let users: Vec<String> = media_refs(&maximal()).iter().map(|(s, _)| s.user().to_string()).collect();
    assert_eq!(&users[..9], ["a"; 9]);
    assert_eq!(&users[9..], ["Music", "Voice-over", "Avatar", "Brand", "Brand", "Brand", "Brand"]);
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// Every fixture that is a timeline (brand files are not), with its text.
fn fixtures() -> Vec<(PathBuf, String)> {
    let mut out: Vec<(PathBuf, String)> = std::fs::read_dir(repo().join("fixtures"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .filter(|p| !p.file_name().unwrap().to_string_lossy().starts_with("._"))
        .map(|p| {
            let text = std::fs::read_to_string(&p).unwrap();
            (p, text)
        })
        .filter(|(_, text)| serde_json::from_str::<VideoTimeline>(text).is_ok())
        .collect();
    out.sort();
    assert!(out.len() >= 20, "{} fixtures", out.len());
    out
}

fn json_sites(v: &Value) -> Vec<String> {
    let mut copy = v.clone();
    let mut out = Vec::new();
    for_each_media_ref_json(&mut copy, &mut |s, r| out.push(format!("{s} = {r}")));
    out
}

#[test]
fn the_json_visitor_visits_what_the_typed_one_does() {
    let max: Value = serde_json::from_str(MAXIMAL).unwrap();
    assert_eq!(json_sites(&max), sites(&maximal()));
    let mut total = 0;
    for (path, text) in fixtures() {
        let typed: VideoTimeline = serde_json::from_str(&text).unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(json_sites(&value), sites(&typed), "{}", path.display());
        total += sites(&typed).len();
    }
    assert!(total >= 30, "{total} references in the fixtures");
}

/// Every string value of `v` (with its key) that looks like a media file name.
fn file_like_strings(v: &Value, key: &str, out: &mut Vec<(String, String)>) {
    const EXTS: [&str; 22] = [
        "png", "jpg", "jpeg", "webp", "gif", "svg", "mp4", "mov", "m4v", "webm", "wav", "mp3", "m4a",
        "aac", "ogg", "flac", "opus", "aif", "aiff", "ttf", "otf", "woff2",
    ];
    match v {
        Value::String(s) => {
            let ext = s.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
            let spaced = s.contains(' ');
            if !spaced && ext.is_some_and(|e| EXTS.contains(&e.as_str()) || e == "woff") {
                out.push((key.to_string(), s.clone()));
            }
        }
        Value::Array(items) => items.iter().for_each(|i| file_like_strings(i, key, out)),
        Value::Object(map) => map.iter().for_each(|(k, i)| file_like_strings(i, k, out)),
        _ => {}
    }
}

/// The run-time half of the completeness check: in the maximal timeline and in every fixture,
/// every string that looks like a media file is visited. A new file field used by a fixture
/// (or added to `MAXIMAL`) without being visited fails here.
#[test]
fn every_file_looking_string_of_every_fixture_is_visited() {
    let mut docs = vec![("MAXIMAL".to_string(), MAXIMAL.to_string())];
    docs.extend(fixtures().into_iter().map(|(p, t)| (p.display().to_string(), t)));
    let mut seen = 0;
    for (name, text) in docs {
        let value: Value = serde_json::from_str(&text).unwrap();
        let mut found = Vec::new();
        file_like_strings(&value, "", &mut found);
        let typed: VideoTimeline = serde_json::from_str(&text).unwrap();
        let visited: Vec<String> = media_refs(&typed).into_iter().map(|(_, r)| r).collect();
        for (key, s) in found {
            assert!(visited.contains(&s), "{name}: `{key}`: `{s}` names a file but is not visited");
            seen += 1;
        }
    }
    assert!(seen >= 40, "{seen}");
}

/// An index with an id for every local path the timeline names.
fn index_for(t: &VideoTimeline) -> MediaIndex {
    let mut paths: Vec<String> = media_refs(t)
        .into_iter()
        .map(|(_, r)| r)
        .filter(|r| !r.contains("://") && !r.trim().is_empty())
        .collect();
    paths.sort();
    paths.dedup();
    let ids: Vec<(String, String)> = paths
        .iter()
        .enumerate()
        .map(|(i, p)| (format!("m_{i:08x}"), p.clone()))
        .collect();
    MediaIndex::new(ids.iter().map(|(i, p)| (i.as_str(), p.as_str(), false)))
}

#[test]
fn paths_to_ids_to_paths_is_the_identity_on_every_fixture() {
    let mut converted = 0;
    for (path, text) in fixtures() {
        let typed: VideoTimeline = serde_json::from_str(&text).unwrap();
        let index = index_for(&typed);
        let original: Value = serde_json::from_str(&text).unwrap();
        let mut doc = original.clone();
        let n = json_paths_to_ids(&mut doc, &index);
        converted += n;
        let mut refs = Vec::new();
        for_each_media_ref_json(&mut doc, &mut |_, r| refs.push(r.clone()));
        for r in &refs {
            assert!(r.contains("://") || is_asset_ref(r), "{}: {r}", path.display());
        }
        // The id version parses, validates the same way (the scheme is accepted) and resolves
        // back to the path version.
        let mut by_id: VideoTimeline = serde_json::from_value(doc.clone()).unwrap();
        assert_eq!(
            crate::validate(&by_id).map_err(|e| e.len()),
            crate::validate(&typed).map_err(|e| e.len()),
            "{}",
            path.display()
        );
        resolve_ids(&mut by_id, Some(&index)).unwrap();
        assert_eq!(by_id, typed, "{}", path.display());
        // Converting again changes nothing; back to paths gives the document byte for byte.
        assert_eq!(json_paths_to_ids(&mut doc, &index), 0);
        let (back, unknown) = json_ids_to_paths(&mut doc, Some(&index));
        assert_eq!((back, unknown.len()), (n, 0));
        assert_eq!(
            serde_json::to_string(&doc).unwrap(),
            serde_json::to_string(&original).unwrap(),
            "{}",
            path.display()
        );
    }
    assert!(converted >= 30, "{converted}");
}

#[test]
fn only_files_of_the_list_that_are_there_become_ids() {
    let index = MediaIndex::new([
        ("m_00000001", "assets/a.png", false),
        ("m_00000002", "assets/gone.mp4", true),
    ]);
    let mut doc = serde_json::json!({"scenes":[
        {"id":"s","image":"assets/a.png","video":{"src":"assets/gone.mp4"},
         "sfx":[{"src":"sfx/pop.wav","at_ms":0},{"src":"asset:m_00000009","at_ms":0}]}],
        "music":{"source":"https://example.com/m.mp3"}});
    assert_eq!(json_paths_to_ids(&mut doc, &index), 1);
    assert_eq!(doc["scenes"][0]["image"], "asset:m_00000001");
    assert_eq!(doc["scenes"][0]["video"]["src"], "assets/gone.mp4");
    assert_eq!(doc["scenes"][0]["sfx"][0]["src"], "sfx/pop.wav");
    assert_eq!(doc["music"]["source"], "https://example.com/m.mp3");
    // Back: a missing file's last path is still its name; an unknown id stays and is reported.
    doc["scenes"][0]["video"]["src"] = "asset:m_00000002".into();
    let (n, unknown) = json_ids_to_paths(&mut doc, Some(&index));
    assert_eq!(n, 2);
    assert_eq!(doc["scenes"][0]["video"]["src"], "assets/gone.mp4");
    assert_eq!(doc["scenes"][0]["sfx"][1]["src"], "asset:m_00000009");
    assert_eq!(
        unknown.iter().map(ToString::to_string).collect::<Vec<_>>(),
        ["scene `s` sound effect 2 src: `asset:m_00000009` is not in the project's media list (media.json)"]
    );
}

#[test]
fn resolving_ids_names_the_field_the_id_and_the_last_path() {
    let mut t = maximal();
    t.scenes[0].image = Some("asset:m_0000000a".into());
    if let LayerContent::Video(clip) = &mut t.scenes[0].layers[3].content {
        clip.src = "asset:m_0000000b".into();
    }
    t.music.as_mut().unwrap().source = Some("asset:m_0000000c".into());
    t.brand.as_mut().unwrap().logo.as_mut().unwrap().src = "asset:m_0000000a".into();

    // No media list at all.
    let errors = resolve_ids(&mut t.clone(), None).unwrap_err();
    assert_eq!(
        errors[0].to_string(),
        "scene `a` image: `asset:m_0000000a` names a file of a project, but this timeline has no project media list (media.json); open it in its project or name the file by its path"
    );
    assert_eq!(errors.len(), 4);

    let index = MediaIndex::new([
        ("m_0000000a", "assets/pic.png", false),
        ("m_0000000b", "assets/clip.mp4", true),
    ]);
    let errors: Vec<String> = resolve_ids(&mut t.clone(), Some(&index))
        .unwrap_err()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(
        errors,
        [
            "scene `a` layer `clip` src: `asset:m_0000000b` is missing from the project (last known as `assets/clip.mp4`)",
            "music source: `asset:m_0000000c` is not in the project's media list (media.json)",
        ]
    );

    let index = MediaIndex::new([
        ("m_0000000a", "assets/pic.png", false),
        ("m_0000000b", "assets/clip.mp4", false),
        ("m_0000000c", "assets/m.mp3", false),
    ]);
    let done = resolve_ids(&mut t, Some(&index)).unwrap();
    assert_eq!(
        done,
        [
            ("asset:m_0000000a".to_string(), "assets/pic.png".to_string()),
            ("asset:m_0000000b".to_string(), "assets/clip.mp4".to_string()),
            ("asset:m_0000000c".to_string(), "assets/m.mp3".to_string()),
        ]
    );
    assert_eq!(t.scenes[0].image.as_deref(), Some("assets/pic.png"));
    assert_eq!(t.brand.as_ref().unwrap().logo.as_ref().unwrap().src, "assets/pic.png");
    assert!(!has_asset_refs(&t));
}

#[test]
fn a_timeline_without_ids_needs_no_list_and_is_not_changed() {
    let mut t = maximal();
    let before = t.clone();
    assert!(!has_asset_refs(&t));
    assert_eq!(resolve_ids(&mut t, None).unwrap(), []);
    assert_eq!(t, before);
}

#[test]
fn the_scheme_is_valid_syntax_and_a_bad_id_is_not() {
    assert!(is_asset_ref("asset:m_3f9a1c2e"));
    assert!(!is_asset_ref("asset:"));
    assert!(!is_asset_ref("asset:m 1"));
    assert!(!is_asset_ref("assets/m.png"));
    assert_eq!(crate::validation::asset_path_problem("asset:m_3f9a1c2e"), None);
    assert_eq!(
        crate::validation::asset_path_problem("asset:"),
        Some("`asset:` must be followed by a media id like `m_3f9a1c2e`")
    );
    assert!(crate::validation::asset_path_problem("http://x/y.png").is_some());

    // Every field takes an id where a path of the right type is required.
    let mut doc: Value = serde_json::from_str(MAXIMAL).unwrap();
    let mut n = 0;
    for_each_media_ref_json(&mut doc, &mut |_, r| {
        n += 1;
        *r = format!("asset:m_{n:08x}");
    });
    let t: VideoTimeline = serde_json::from_value(doc).unwrap();
    let plain = crate::validate(&maximal()).err().unwrap_or_default();
    let by_id = crate::validate(&t).err().unwrap_or_default();
    assert_eq!(by_id, plain, "the same problems (none about the files)");
}

#[test]
fn a_text_rewrite_keeps_the_formatting_unless_a_value_is_also_written_elsewhere() {
    let index = MediaIndex::new([("m_00000001", "assets/a.png", false)]);
    let text = "{\n  \"scenes\": [\n    {\"id\": \"s\", \"image\": \"assets/a.png\", \"duration_ms\": 1}\n  ],\n  \"fps\": 30\n}\n";
    let (out, n) = rewrite_json_text(text, &|v| json_paths_to_ids(v, &index)).unwrap();
    assert_eq!(n, 1);
    assert_eq!(out, text.replace("assets/a.png", "asset:m_00000001"), "order and spacing kept");
    let (same, n) = rewrite_json_text(&out, &|v| json_paths_to_ids(v, &index)).unwrap();
    assert_eq!((same.as_str(), n), (out.as_str(), 0));
    // The same string in a text field: the document is written again, the text untouched.
    let tricky = r#"{"scenes":[{"id":"s","text":"assets/a.png","image":"assets/a.png"}]}"#;
    let (out, n) = rewrite_json_text(tricky, &|v| json_paths_to_ids(v, &index)).unwrap();
    assert_eq!(n, 1);
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!((v["scenes"][0]["text"].as_str(), v["scenes"][0]["image"].as_str()), (Some("assets/a.png"), Some("asset:m_00000001")));
}

/// A master based on another: its instances' pictures for an inherited slot, and the pictures it
/// gives its base's slots, are references too.
#[test]
fn inherited_picture_slots_are_visited() {
    let mut v: Value = serde_json::from_str(include_str!("../../../../fixtures/components/nested.json")).unwrap();
    let mut t = v["input"].take();
    t["scenes"][4]["values"]["photo"] = serde_json::json!("assets/c4.jpg");
    t["components"]["scenes"][3]["scene"]["values"] = serde_json::json!({"photo": "assets/dark.jpg"});
    let mut sites = Vec::new();
    for_each_media_ref_json(&mut t, &mut |s, r| sites.push(format!("{s} = {r}")));
    assert!(sites.iter().any(|s| s.ends_with("= assets/c4.jpg")), "{sites:?}");
    assert!(sites.iter().any(|s| s.contains("Scene master “card-photo-dark”") && s.ends_with("= assets/dark.jpg")), "{sites:?}");
}
