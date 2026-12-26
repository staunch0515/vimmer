use super::*;
use std::sync::Arc;

fn studio_in(dir: &Path) -> Studio {
    Studio { settings_file: dir.join("studio.json"), public_dir: dir.join("public"), ffmpeg: "ffmpeg".into(), home: dir.to_path_buf(), trash: Arc::new(|_: &Path| Ok(())) }
}

fn ffmpeg() -> Option<PathBuf> {
    ["/opt/homebrew/bin/ffmpeg", "/usr/local/bin/ffmpeg", "/usr/bin/ffmpeg"].iter().map(PathBuf::from).find(|p| p.is_file())
}

fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("vimmer-material-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn make(ffmpeg: &Path, args: &[&str], out: &Path) {
    let ok = std::process::Command::new(ffmpeg).args(["-y", "-loglevel", "error", "-f", "lavfi", "-i"]).args(args).arg(out).status().unwrap();
    assert!(ok.success());
}

#[test]
fn a_table_is_told_in_its_own_order() {
    let d = folder("table");
    let f = d.join("sale.csv");
    std::fs::write(&f, "店名,活动,日期\n红商场,\"满300,送100\",1月1日\n,,\n绿商场,八折,1月2日\n").unwrap();
    let (text, rows) = table_text(&f).unwrap();
    assert_eq!((text.as_str(), rows), ("店名 | 活动 | 日期\n红商场 | 满300,送100 | 1月1日\n绿商场 | 八折 | 1月2日", 2));
    let l = look_at_file(Path::new("ffmpeg"), &f, &d.join("s")).unwrap();
    assert_eq!((l.kind, l.note.as_str(), l.name.as_str()), ("table", "2 rows", "sale.csv"));
    // A Chinese Excel's CSV.
    std::fs::write(&f, [0xb5u8, 0xea, 0xc3, 0xfb, b'\n']).unwrap();
    assert!(table_text(&f).unwrap_err().contains("Save it as .xlsx"));
    std::fs::write(d.join("a.mp3"), "x").unwrap();
    assert!(look_at_file(Path::new("ffmpeg"), &d.join("a.mp3"), &d).unwrap_err().contains("Timeline"));
    std::fs::write(d.join("a.txt"), "你好").unwrap();
    assert_eq!(look_at_file(Path::new("ffmpeg"), &d.join("a.txt"), &d).unwrap().text.as_deref(), Some("你好"));
}

#[test]
fn own_files_become_the_projects_with_small_frames() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let d = folder("own");
    let studio = studio_in(&d);
    let made = crate::drama::new_project(&studio, None, "portrait").unwrap();
    let dir = PathBuf::from(&made.dir);
    let (pic, clip) = (d.join("店面.jpg"), d.join("talk.mp4"));
    make(&ffmpeg, &["color=red:s=900x1200", "-frames:v", "1"], &pic);
    make(&ffmpeg, &["testsrc=s=640x360:d=9:r=10", "-f", "lavfi", "-i", "sine=d=9", "-pix_fmt", "yuv420p", "-shortest"], &clip);
    let l = look_at_file(&ffmpeg, &clip, &d.join("s")).unwrap();
    assert_eq!((l.kind, l.note.as_str()), ("video", "0:09"));
    assert!(l.thumb.unwrap().starts_with("data:image/jpeg;base64,/9j/"));
    // A page that was read before.
    let page = d.join("pages").join(product_fetch::folder_name("https://example.com/a"));
    std::fs::create_dir_all(page.join("assets/product")).unwrap();
    std::fs::copy(&pic, page.join("assets/product/p1.jpg")).unwrap();
    make(&ffmpeg, &["color=blue:s=800x600", "-frames:v", "1"], &page.join("assets/product/p2.jpg"));
    std::fs::write(page.join("product.json"), json!({"page": {"title": "开业", "text": "周三八折"}, "product": {"price": null}, "pictures": [{"file": "assets/product/p1.jpg", "alt": ""}, {"file": "assets/product/p2.jpg", "alt": "新店大厅"}], "clips": []}).to_string()).unwrap();
    let said = std::cell::RefCell::new(Vec::new());
    let k = Kitchen {
        studio: &studio,
        ffmpeg: ffmpeg.clone(),
        pages: d.join("pages"),
        work: d.join("work"),
        limits: Limits::none(),
        learn: &|_| Err("none".into()),
        said: &|_| vec![(500, 2500, " 大家好。".into())],
        say: &|s| said.borrow_mut().push(s),
    };
    let m = |kind: &str, source: String, learn: bool| Material { kind: kind.into(), name: file_name(Path::new(&source)), source, learn };
    let all = [m("image", pic.display().to_string(), false), m("video", clip.display().to_string(), false), m("page", "https://example.com/a".into(), false)];
    let got = prepare(&k, &dir, &all, false).unwrap();
    assert_eq!(got.texts, vec![json!({"name": "https://example.com/a", "text": "开业\n周三八折"})]);
    // The page's first picture is the user's own one: not twice.
    let names: Vec<&str> = got.files.iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["店面.jpg", "talk.mp4", "新店大厅"]);
    let clip_file = &got.files[1];
    assert_eq!((clip_file["id"].as_str(), clip_file["seconds"].as_f64(), clip_file["frames"].as_array().unwrap().len()), (Some("file-2"), Some(9.0), 3));
    assert_eq!(clip_file["said"], json!([{"from": 0.5, "to": 2.5, "text": "大家好。"}]));
    assert_eq!((got.files[0]["width"].as_u64(), got.files[0]["height"].as_u64()), (Some(384), Some(512)));
    for f in &got.files {
        assert!(dir.join(f["file"].as_str().unwrap()).is_file() && dir.join(f["frames"][0]["file"].as_str().unwrap()).is_file());
    }
    assert_eq!(serde_json::from_str::<Value>(&std::fs::read_to_string(dir.join("drama/files.json")).unwrap()).unwrap(), json!(got.files));
    assert!(said.borrow().iter().any(|s| s == "Looking at your files: 2 of 4…"));
    // One more, later: the others stay.
    let late = d.join("late.png");
    make(&ffmpeg, &["color=green:s=300x300", "-frames:v", "1"], &late);
    let more = prepare(&k, &dir, &[m("image", late.display().to_string(), false), all[0].clone()], true).unwrap();
    assert_eq!(more.files.iter().map(|f| f["id"].as_str().unwrap()).collect::<Vec<_>>(), ["file-1", "file-2", "file-3", "file-4"]);
    // Put under Assets by the user: new for the AI. What Vimmer drew, a song and what it knows are not.
    std::fs::create_dir_all(dir.join("assets/drama")).unwrap();
    std::fs::copy(&late, dir.join("assets/drama/prop-a-1.png")).unwrap();
    std::fs::write(dir.join("assets/song.mp3"), b"x").unwrap();
    make(&ffmpeg, &["color=blue:s=300x200", "-frames:v", "1"], &dir.join("assets/menu.png"));
    let new = unseen(&dir);
    assert_eq!(new.iter().map(|m| (m.kind.as_str(), m.name.as_str())).collect::<Vec<_>>(), [("image", "menu.png")]);
    assert_eq!(prepare(&k, &dir, &new, true).unwrap().files[4]["file"], json!("assets/menu.png"));
    assert!(unseen(&dir).is_empty());
    // Gone since, and nothing given at all.
    assert!(prepare(&k, &dir, &[m("image", "/gone.jpg".into(), false)], false).unwrap_err().contains("not there any more"));
    assert_eq!(prepare(&k, &dir, &[], false).unwrap(), Prepared::default());
    assert!(!dir.join("drama/files.json").exists());
    let k = Kitchen { limits: Limits { cancelled: Arc::new(|| true), ..Limits::none() }, ..k };
    assert_eq!(prepare(&k, &dir, &all, false).unwrap_err(), STOPPED);
}

#[test]
fn a_style_has_the_mix_and_none_of_the_words() {
    let v = json!({"length": 11.4, "lengths": {"shot-1": 2.4, "shot-2": 9.0}, "drama": {"format": "landscape", "mood": "epic", "shots": [
        {"id": "shot-1", "see": "film", "speaker": "wang", "line": "三百块", "cut": "cut", "points": []},
        {"id": "shot-2", "see": "text", "speaker": "narrator", "line": "", "cut": "fade", "points": ["一", "二"], "big": "满300"}]}});
    let s = style_of(&v, "mine:1".into(), "  Fast sale ").unwrap();
    assert_eq!(s.name, "Fast sale");
    assert_eq!(s.text, "2 shots in 11 seconds, wide, music: epic.\n1. film, 2.4 s, a person speaks\n2. text, 9.0 s, nobody speaks, large words and 2 lines, fades in");
    let file = folder("styles").join("x/styles.json");
    assert_eq!(read_styles(&file).unwrap(), vec![]);
    write_styles(&file, &[s.clone()]).unwrap();
    assert_eq!(read_styles(&file).unwrap(), vec![s]);
}

#[test]
fn many_long_texts_are_cut_to_what_the_ai_takes() {
    let d = folder("long");
    let studio = studio_in(&d);
    let k = Kitchen { studio: &studio, ffmpeg: "ffmpeg".into(), pages: d.clone(), work: d.join("w"), limits: Limits::none(), learn: &|_| Err("".into()), said: &|_| vec![], say: &|_| () };
    let tables: Vec<Material> = (0..6)
        .map(|n| {
            let f = d.join(format!("{n}.csv"));
            std::fs::write(&f, format!("名\n{}", "字".repeat(9000))).unwrap();
            Material { kind: "table".into(), name: file_name(&f), source: f.display().to_string(), learn: false }
        })
        .collect();
    let got = prepare(&k, &d, &tables, false).unwrap();
    let sum: usize = got.texts.iter().map(|t| t["text"].as_str().unwrap().chars().count()).sum();
    assert!((38_000..=40_000).contains(&sum), "{sum}");
}

/// Real files, a real page and the speech recognition of this computer; nothing goes to an AI:
/// `VIMMER_MATERIAL="kind=source;…" VIMMER_MATERIAL_OUT=/new/folder cargo test real_material -- --ignored --nocapture`
/// (`learn=` for a finished video).
#[test]
#[ignore]
fn real_material() {
    let Ok(out) = std::env::var("VIMMER_MATERIAL_OUT").map(PathBuf::from) else { return };
    let studio = studio_in(&out);
    let dir = PathBuf::from(crate::drama::new_project(&studio, None, "portrait").unwrap().dir);
    let ffmpeg = crate::prefs::ffmpeg();
    let list = std::env::var("VIMMER_MATERIAL").unwrap();
    let all: Vec<Material> = list
        .split(';')
        .map(|x| x.split_once('=').unwrap())
        .map(|(kind, s)| Material { kind: if kind == "learn" { "video".into() } else { kind.into() }, source: s.into(), name: s.rsplit('/').next().unwrap().into(), learn: kind == "learn" })
        .collect();
    for m in all.iter().filter(|m| m.kind != "page") {
        let l = look_at_file(&ffmpeg, Path::new(&m.source), &out.join("look")).unwrap();
        println!("{} {} {} tokens, thumb {}", l.kind, l.note, l.tokens, l.thumb.map_or(0, |t| t.len()));
    }
    let whisper = crate::prefs::whisper();
    let env = crate::video_import::AnalyseEnv { ffmpeg: ffmpeg.clone(), cache_root: out.join("cache"), helper_cache: out.join("ocr"), ocr_helper: None, whisper: whisper.ok(), whisper_missing: None };
    let shown = dir.display().to_string();
    let k = Kitchen {
        studio: &studio,
        ffmpeg,
        pages: out.join("pages"),
        work: out.join("work"),
        limits: Limits::none(),
        learn: &|v| crate::video_import::analyse(v, &env, &Limits::none(), &|_| ()),
        said: &|id| crate::understanding::sentences(&studio, &shown, id).unwrap_or_else(|e| panic!("{e:?}")),
        say: &|s| println!("- {s}"),
    };
    let got = prepare(&k, &dir, &all, false).unwrap();
    let req = json!({"material": "", "follow": false, "language": "zh", "format": "portrait", "seconds": 45, "wish": "", "texts": got.texts, "files": got.files, "learn": got.learn, "dir": dir, "model": "claude-opus-5-5"});
    std::fs::write(out.join("request.json"), serde_json::to_string_pretty(&req).unwrap()).unwrap();
}
