use super::*;

pub(crate) fn helper_here() -> Option<LlmHelper> {
    let python = ["/usr/bin/python3", "/opt/homebrew/bin/python3", "/usr/local/bin/python3"].iter().map(PathBuf::from).find(|p| p.is_file())?;
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("vimmer-drama-helper-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let h = LlmHelper { python, dir, env: Default::default() };
    h.install_files().unwrap();
    Some(h)
}

pub(crate) fn studio_in(dir: &Path) -> Studio {
    Studio { settings_file: dir.join("studio.json"), public_dir: dir.join("public"), ffmpeg: "ffmpeg".into(), home: dir.to_path_buf(), trash: Arc::new(|_: &Path| Ok(())) }
}

pub(crate) const SCRIPT: &str = r#"{"title":"小面馆","mood":"warm","characters":[{"id":"owner","name":"老板娘","look":"woman, 38"}],"places":[{"id":"shop","look":"noodle shop"}],
"shots":[{"seconds":5,"place":"shop","characters":["owner"],"picture":"at a table","action":"She sighs.","speaker":"owner","line":"没有客人。","sound":"","caption":"","cut":"cut"},
{"seconds":4,"place":"shop","characters":["owner"],"picture":"at the door","action":"She smiles.","speaker":"","line":"","sound":"","caption":"第二天","cut":"fade"}]}"#;

#[test]
fn a_script_fills_the_empty_project_and_a_bad_one_changes_nothing() {
    let Some(h) = helper_here() else { return };
    let tmp = std::env::temp_dir().join(format!("vimmer-drama-{}-a", std::process::id()));
    let studio = studio_in(&tmp);
    let made = new_project(&studio, None, "portrait").unwrap();
    let dir = PathBuf::from(&made.dir);
    assert!(made.drama);
    // One that is still empty is used again, but not while its script is being written.
    assert_eq!(new_project(&studio, None, "portrait").unwrap().dir, made.dir);
    assert_ne!(new_project(&studio, Some(&dir), "portrait").unwrap().dir, made.dir);
    let before = std::fs::read_to_string(dir.join("timeline.json")).unwrap();
    assert!(create(&h, &dir, &tmp.join("work"), r#"{"title":"x"}"#, "zh", "kling", &json!({})).unwrap_err().contains("no shots"));
    assert!(create(&h, &dir, &tmp.join("work"), "no json", "zh", "kling", &json!({})).is_err());
    assert!(!dir.join("drama/drama.json").exists() && !dir.join("drama/source.json").exists());
    assert_eq!(std::fs::read_to_string(dir.join("timeline.json")).unwrap(), before);
    let v = create(&h, &dir, &tmp.join("work"), SCRIPT, "zh", "kling", &json!({"material": "老板娘：没有客人。关门吧。", "follow": true})).unwrap();
    assert_eq!(v["drama"]["shots"].as_array().unwrap().len(), 2);
    assert_eq!((v["built"].clone(), v["price"]["shots"].as_f64()), (json!(false), Some(1.52)));
    // The user's text is kept, and what no shot says is told.
    assert_eq!((&v["follow"], &v["leftOut"]), (&json!(true), &json!(["关门吧"])));
    assert_eq!((&v["timeline"], v["material"].as_str()), (&json!(false), Some("老板娘：没有客人。关门吧。")));
    let opened = studio.open(&made.dir).unwrap();
    assert_eq!((opened.project.name.as_str(), opened.project.lang.as_deref()), ("小面馆", Some("zh")));
    assert!(opened.timeline_json.contains("小面馆"));
    assert_ne!(new_project(&studio, None, "portrait").unwrap().dir, made.dir);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// The AI names the user's files by id; the first check, in a folder of its own, knows them too.
#[test]
fn a_first_script_with_the_users_pictures_is_taken() {
    let Some(h) = helper_here() else { return };
    let tmp = std::env::temp_dir().join(format!("vimmer-drama-{}-own", std::process::id()));
    let dir = PathBuf::from(new_project(&studio_in(&tmp), None, "portrait").unwrap().dir);
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    std::fs::write(dir.join("assets/shop.jpg"), b"x").unwrap();
    std::fs::write(dir.join("drama/files.json"), r#"[{"id":"file-1","file":"assets/shop.jpg","kind":"image","name":"shop.jpg","about":"","width":512,"height":512,"frames":[]}]"#).unwrap();
    let mut script: Value = serde_json::from_str(SCRIPT).unwrap();
    script["files"] = json!([{"id": "file-1", "about": "The shop."}]);
    script["shots"].as_array_mut().unwrap().push(json!({"see": "own", "own": "file-1", "seconds": 3, "about": "The shop"}));
    let v = create(&h, &dir, &tmp.join("work"), &script.to_string(), "zh", "kling", &json!({})).unwrap();
    assert_eq!(v["drama"]["shots"][2]["own"], "assets/shop.jpg");
    assert!(std::fs::read_to_string(dir.join("drama/files.json")).unwrap().contains("The shop."));
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn a_timeline_saved_by_the_editor_is_read_by_paths() {
    let tmp = std::env::temp_dir().join(format!("vimmer-drama-{}-i", std::process::id()));
    let studio = studio_in(&tmp);
    let dir = PathBuf::from(new_project(&studio, None, "portrait").unwrap().dir);
    std::fs::create_dir_all(dir.join("assets/drama")).unwrap();
    std::fs::write(dir.join("assets/drama/shot-1-1.mp4"), b"x").unwrap();
    let t = json!({"fps": 30, "resolution": {"width": 1080, "height": 1920}, "subtitles": [], "scenes": [{"id": "shot-1", "duration_ms": 3000, "text": "", "highlights": [], "image": null, "motion": "static", "audio": null, "video": {"src": "assets/drama/shot-1-1.mp4"}}]});
    let saved = studio.save_with_ids(&dir.display().to_string(), &t.to_string()).unwrap().timeline_json;
    assert!(saved.contains("asset:"), "{saved}");
    assert_eq!(with_paths(&saved, &dir).unwrap(), t);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// One script of everything is a valid timeline before anything is made, is made anew when it is
/// untouched, and keeps the user's edits when it is not.
#[test]
fn the_sample_is_a_timeline_and_keeps_edits() {
    let Some(h) = helper_here() else { return };
    let tmp = std::env::temp_dir().join(format!("vimmer-drama-{}-s", std::process::id()));
    for format in ["portrait", "landscape"] {
        let studio = studio_in(&tmp);
        let dir = PathBuf::from(new_project(&studio, None, format).unwrap().dir);
        let mut script: Value = serde_json::from_str(SCRIPT).unwrap();
        let shots = script["shots"].as_array_mut().unwrap();
        shots.push(json!({"see": "text", "seconds": 5, "big": "满300 送100", "points": ["一", "二", "三", "四", "五"], "caption": "活动", "speaker": "narrator", "line": "满三百送一百。"}));
        shots.push(json!({"see": "own", "own": "assets/phone.png", "phone": true, "seconds": 3, "about": "手机截图"}));
        shots.push(json!({"see": "own", "own": "assets/a.mp4", "seconds": 3, "speaker": "narrator", "line": "自己拍的。", "caption": "店里"}));
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        for f in ["phone.png", "a.mp4"] {
            std::fs::write(dir.join("assets").join(f), b"x").unwrap();
        }
        let v = create(&h, &dir, &tmp.join("work"), &script.to_string(), "zh", "kling", &json!({"material": "", "follow": false, "format": format})).unwrap();
        assert_eq!(v["drama"]["format"], json!(format));
        assert!(!build(&h, Path::new("ffmpeg"), &dir).unwrap());
        assert!(!build(&h, Path::new("ffmpeg"), &dir).unwrap());
        let file = dir.join("timeline.json");
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(crate::studio::read_meta(&dir).unwrap().duration_ms, crate::studio::timeline_facts(&text).unwrap().0);
        std::fs::write(&file, text.replace("\"volume\": 0.25", "\"volume\": 0.1")).unwrap();
        let mut d = v["drama"].clone();
        d["shots"][2]["big"] = json!("买一送一");
        d["shots"].as_array_mut().unwrap().remove(1);
        take(&h, &dir, &d.to_string(), "zh", "kling").unwrap();
        for _ in 0..2 {
            assert!(build(&h, Path::new("ffmpeg"), &dir).unwrap());
            let t: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
            assert_eq!((t["music"]["volume"].as_f64().map(|v| (v * 10.0).round()), t["scenes"].as_array().unwrap().len()), (Some(1.0), 4));
            assert!(t.to_string().contains("买一送一") && !t.to_string().contains("满300"));
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn a_saved_change_makes_the_video_stale_and_can_be_undone() {
    let Some(h) = helper_here() else { return };
    let tmp = std::env::temp_dir().join(format!("vimmer-drama-{}-u", std::process::id()));
    let dir = PathBuf::from(new_project(&studio_in(&tmp), None, "portrait").unwrap().dir);
    let v = create(&h, &dir, &tmp.join("work"), SCRIPT, "zh", "kling", &json!({"material": "", "follow": false})).unwrap();
    std::fs::write(dir.join("drama/built.json"), "").unwrap();
    assert_eq!((view(&h, &dir).unwrap()["built"].clone(), &v["canUndo"]), (json!(true), &json!(false)));
    std::thread::sleep(std::time::Duration::from_millis(30));
    let changed = ask(&h, "change", &dir, &[], Some(r#"{"answer":"好了","shots":[{"id":"shot-1","line":"今天没有客人。"}]}"#)).unwrap();
    assert_eq!((&changed["answer"], &changed["changes"]["changed"]), (&json!("好了"), &json!(["shot-1"])));
    assert_eq!(view(&h, &dir).unwrap()["drama"], v["drama"]);
    let saved = take(&h, &dir, &changed["drama"].to_string(), "zh", "kling").unwrap();
    assert_eq!((&saved["built"], &saved["canUndo"]), (&json!(false), &json!(true)));
    let back = with_dir(ask(&h, "undo", &dir, &[], None).unwrap(), &dir);
    assert_eq!((&back["drama"], &back["canUndo"], &back["built"]), (&v["drama"], &json!(false), &json!(false)));
    let _ = std::fs::remove_dir_all(&tmp);
}

/// What is changed on the timeline comes onto the cards when asked for, once, and the video made
/// from them is the user's still.
#[test]
fn the_timelines_changes_come_back_to_the_cards() {
    let Some(h) = helper_here() else { return };
    let tmp = std::env::temp_dir().join(format!("vimmer-drama-{}-b", std::process::id()));
    let dir = PathBuf::from(new_project(&studio_in(&tmp), None, "portrait").unwrap().dir);
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    for f in ["a.png", "b.png", "new.png"] {
        std::fs::write(dir.join("assets").join(f), b"x").unwrap();
    }
    let mut script: Value = serde_json::from_str(SCRIPT).unwrap();
    let shots = script["shots"].as_array_mut().unwrap();
    shots.push(json!({"see": "text", "seconds": 5, "big": "满300 送100", "points": ["一", "二", "三"]}));
    shots.push(json!({"see": "own", "own": "assets/a.png", "seconds": 3, "speaker": "narrator", "line": "自己拍的。", "caption": "店里"}));
    shots.push(json!({"see": "own", "own": "assets/a.png", "seconds": 3}));
    create(&h, &dir, &tmp.join("work"), &script.to_string(), "zh", "kling", &json!({})).unwrap();
    assert!(back_of(&h, &dir).is_err());
    build(&h, Path::new("ffmpeg"), &dir).unwrap();
    let nothing = back_of(&h, &dir).unwrap().0;
    assert_eq!((&nothing["says"], &nothing["stays"], &nothing["changes"]["changed"]), (&json!([]), &json!([]), &json!([])));

    let file = dir.join("timeline.json");
    let read = || -> Value { serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap() };
    let mut t = read();
    let s = t["scenes"].as_array_mut().unwrap();
    // The first of the three lines goes, the big words are others, and one is moved.
    let text = s[2]["layers"].as_array_mut().unwrap();
    text.retain(|l| !l["id"].as_str().unwrap().starts_with("text-point-1"));
    let big = text.iter_mut().find(|l| l["id"] == "text-big-1").unwrap();
    big["text"] = json!("买一送一");
    big["color"] = json!("#ff0000");
    s[2]["duration_ms"] = json!(4500);
    s[3]["narration"]["text"] = json!("我们自己拍的。");
    s[3]["layers"][0]["text"] = json!("我们店");
    s[4]["image"] = json!("assets/b.png");
    s[4]["transition_in"] = json!({"kind": "fade", "duration_ms": 500});
    s.insert(3, json!({"id": "scene-x", "duration_ms": 2000, "text": null, "highlights": [], "image": "assets/new.png", "motion": "static", "audio": null}));
    let gone = s.remove(1);
    assert_eq!(gone["id"], "shot-2");
    std::fs::write(&file, t.to_string()).unwrap();

    let v = back_of(&h, &dir).unwrap().0;
    let shots = v["drama"]["shots"].as_array().unwrap();
    let field = |k: &str| shots.iter().map(|s| s[k].clone()).collect::<Vec<_>>();
    assert_eq!(field("id"), ["shot-1", "shot-3", "shot-6", "shot-4", "shot-5"]);
    assert_eq!((&shots[1]["big"], &shots[1]["points"], &shots[1]["seconds"], &shots[1]["show"]), (&json!("买一送一"), &json!(["二", "三"]), &json!(5), &json!(4.5)));
    assert_eq!((&shots[2]["see"], &shots[2]["own"], &shots[2]["seconds"]), (&json!("own"), &json!("assets/new.png"), &json!(2)));
    assert_eq!((&shots[3]["line"], &shots[3]["caption"], &shots[3]["own"]), (&json!("我们自己拍的。"), &json!("我们店"), &json!("assets/a.png")));
    assert_eq!((&shots[4]["own"], &shots[4]["cut"]), (&json!("assets/b.png"), &json!("fade")));
    assert_eq!(v["stays"], json!(["Shot 3: the look and place of texts and pictures"]));

    assert!(take_back(&h, &dir, &json!({})).is_err());
    let saved = take_back(&h, &dir, &v["drama"]).unwrap();
    assert_eq!((&saved["drama"], &saved["built"], &saved["canUndo"]), (&v["drama"], &json!(false), &json!(true)));
    build(&h, Path::new("ffmpeg"), &dir).unwrap();
    let t = read();
    let s = t["scenes"].as_array().unwrap();
    assert_eq!(s.iter().map(|s| s["id"].as_str().unwrap()).collect::<Vec<_>>(), ["shot-1", "shot-3", "shot-6", "shot-4", "shot-5"]);
    let words: Vec<&str> = s[1]["layers"].as_array().unwrap().iter().filter_map(|l| l["text"].as_str()).collect();
    assert_eq!((words, s[1]["duration_ms"].as_u64()), (vec!["买一送一", "二", "三"], Some(4500)));
    assert!(s[1].to_string().contains("#ff0000"));
    assert_eq!((&s[2]["image"], &s[4]["image"]), (&json!("assets/new.png"), &json!("assets/b.png")));
    // Now the cards have it: nothing is left to take, and a card changed later counts again.
    let again = back_of(&h, &dir).unwrap().0;
    assert_eq!((&again["says"], &again["changes"]["moved"]), (&json!([]), &json!(false)));
    let mut d = again["drama"].clone();
    d["shots"][3]["line"] = json!("再改一次。");
    take(&h, &dir, &d.to_string(), "zh", "kling").unwrap();
    build(&h, Path::new("ffmpeg"), &dir).unwrap();
    assert_eq!(read()["scenes"][3]["narration"]["text"], "再改一次。");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// What it would say of a real project (only read): `VIMMER_PROJECT=/a/project cargo test real_back -- --ignored --nocapture`.
#[test]
#[ignore]
fn real_back() {
    let (Some(h), Ok(dir)) = (helper_here(), std::env::var("VIMMER_PROJECT")) else { return };
    match back_of(&h, Path::new(&dir)) {
        Ok((v, _)) => println!("{dir}\nsays {:#}\nstays {:#}\nchanges {}", v["says"], v["stays"], v["changes"]),
        Err(e) => println!("{dir}\n{e}"),
    }
}

#[test]
fn replies_are_read_in_words() {
    assert_eq!(reply(br#"{"ok": true, "x": 1}"#, b"").unwrap()["x"], 1);
    assert_eq!(reply(br#"{"ok": false, "error": "Why."}"#, b"").unwrap_err(), "Why.");
    assert_eq!(reply(br#"{"ok": false, "error": {"kind": "auth", "message": "Bad key."}}"#, b"").unwrap_err(), "Bad key.");
    assert!(reply(b"", b"Traceback\nBoom").unwrap_err().contains("Boom"));
}

#[test]
fn the_fal_key_is_its_own() {
    crate::ai_service::set_fal_key("fal-key-123456").unwrap();
    assert_eq!(crate::ai_service::fal_key().unwrap().as_deref(), Some("fal-key-123456"));
    crate::ai_service::set_fal_key("").unwrap();
    assert_eq!(crate::ai_service::fal_key().unwrap(), None);
}

/// The whole way against a stand-in for fal.ai (`VIMMER_FAL_BASE`, never the real one), into a
/// project in `VIMMER_DRAMA_OUT`. Run by hand: `cargo test drama_whole_way -- --ignored`.
#[test]
#[ignore]
fn drama_whole_way() {
    let base = std::env::var("VIMMER_FAL_BASE").unwrap();
    assert!(base.starts_with("http://127.0.0.1:"), "only a local stand-in");
    let out = PathBuf::from(std::env::var("VIMMER_DRAMA_OUT").unwrap());
    let script = std::fs::read_to_string(std::env::var("VIMMER_DRAMA_SCRIPT").unwrap()).unwrap();
    let h = helper_here().unwrap();
    let dir = PathBuf::from(new_project(&studio_in(&out), None, "portrait").unwrap().dir);
    create(&h, &dir, &out.join("work"), &script, "zh", "kling", &json!({"material": "老板娘：没有客人。关门吧。", "follow": true})).unwrap();
    let args = |stage: &str, limit_usd: f64, again: Option<&str>| RunArgs { dir: String::new(), stage: stage.into(), limit_usd, again: again.map(String::from), only: vec![], check: false };
    let mut events = 0;
    for stage in ["cast", "pictures", "shots"] {
        if stage == "shots" {
            // The person keeps their voice on film.
            let mut d = view(&h, &dir).unwrap()["drama"].clone();
            d["same_voice"] = json!(true);
            let v = take(&h, &dir, &d.to_string(), "zh", "kling").unwrap();
            let voices = crate::drama_series::missing_voices(&v, &[]);
            assert_eq!(voices.len(), 1);
            std::fs::create_dir_all(dir.join("drama/voices")).unwrap();
            std::fs::write(dir.join(format!("drama/voices/{}.wav", voices[0])), b"RIFF").unwrap();
        }
        let price = view(&h, &dir).unwrap()["price"][stage].as_f64().unwrap();
        let end = run(&h, &dir, &args(stage, price, None), &[], "test", None, &mut |_| events += 1).unwrap();
        assert_eq!(end["ok"], json!(true), "{end}");
        if stage == "pictures" {
            // The sample: stills and the free voices.
            assert!(!build(&h, &crate::prefs::ffmpeg(), &dir).unwrap());
            let sample = std::fs::read_to_string(dir.join("timeline.json")).unwrap();
            assert!(sample.contains("picture-shot-2-1.png") && sample.contains("zf_002") && !sample.contains(".mp4"));
            std::fs::write(dir.join("timeline.json"), sample.replace("\"volume\": 0.25", "\"volume\": 0.1")).unwrap();
        }
    }
    // Filmed shots take the stills' places in a sample the user changed.
    assert!(build(&h, &crate::prefs::ffmpeg(), &dir).unwrap());
    let text = std::fs::read_to_string(dir.join("timeline.json")).unwrap();
    assert!(text.contains("shot-2-1.mp4") && !text.contains("picture-shot") && !text.contains("zf_") && text.contains("\"volume\": 0.1"), "{text}");
    std::fs::write(dir.join("timeline.json"), text.replace("\"volume\": 0.1", "\"volume\": 0.25")).unwrap();
    let v = view(&h, &dir).unwrap();
    assert_eq!((v["price"]["shots"].as_f64(), v["built"].clone()), (Some(0.0), json!(true)));
    // One shot again: the untouched project is made anew with the new take.
    run(&h, &dir, &args("shots", 2.0, Some("shot-2")), &[], "test", None, &mut |_| ()).unwrap();
    assert!(!build(&h, &crate::prefs::ffmpeg(), &dir).unwrap());
    let file = dir.join("timeline.json");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("shot-2-2.mp4"));
    // The user's own edit survives the next take.
    std::fs::write(&file, text.replace("\"volume\": 0.25", "\"volume\": 0.1")).unwrap();
    run(&h, &dir, &args("shots", 2.0, Some("shot-2")), &[], "test", None, &mut |_| ()).unwrap();
    assert!(build(&h, &crate::prefs::ffmpeg(), &dir).unwrap());
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("shot-2-3.mp4") && text.contains("\"volume\": 0.1"));
    println!("project: {} events: {events}", dir.display());
}

/// Puts a storyboard on this disk together, its free voices spoken first:
/// `VIMMER_PROJECT=/a/project cargo test real_build -- --ignored`.
#[test]
#[ignore]
fn real_build() {
    let (Some(h), Ok(dir)) = (helper_here(), std::env::var("VIMMER_PROJECT")) else { return };
    println!("edits kept: {}", build(&h, Path::new("ffmpeg"), Path::new(&dir)).unwrap());
}
