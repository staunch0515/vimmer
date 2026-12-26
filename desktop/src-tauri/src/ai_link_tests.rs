use super::*;
use crate::drama::tests::{helper_here, studio_in};

const FILES: &str = r#"[{"id":"file-1","file":"assets/tea.png","kind":"image"},{"id":"file-2","file":"assets/pour.mp4","kind":"video"}]"#;
fn files() -> Vec<Value> {
    serde_json::from_str(FILES).unwrap()
}

fn ad() -> Value {
    json!({"title": "春茶", "narrator": "sf_ji_xin_zh", "mood": "warm", "shots": [
        {"animation": "product", "line": "这是云岭古树茶。一片叶子，喝得到一座山。", "texts": ["云岭 *古树茶*", "喝得到一座山"], "pics": ["file-1"]},
        {"animation": "offer", "line": "春茶试饮装，只要三十九块。十二月三十一号截止。", "texts": ["春茶试饮装", "原价 128 元", "¥39", "12 月 31 日截止"]},
        {"animation": "name-card", "texts": ["云岭茶舍", "来坐坐", "", "人民路 88 号"], "seconds": 7.5}]})
}

#[test]
fn the_bridge_speaks_mcp() {
    let call = |name: &str, args: &Value| json!({"content": [text(format!("{name} {}", args["video"]))]});
    let hello = answer(&json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}}), &call).unwrap();
    assert_eq!(hello["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(answer(&json!({"id": 1, "method": "initialize", "params": {"protocolVersion": "1999-01-01"}}), &call).unwrap()["result"]["protocolVersion"], PROTOCOLS[0]);
    assert!(answer(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}), &call).is_none());
    let list = answer(&json!({"id": "a", "method": "tools/list"}), &call).unwrap();
    assert_eq!(list["id"], "a");
    assert!(list["result"]["tools"].as_array().unwrap().iter().all(|t| t["inputSchema"]["type"] == "object" && t["description"].is_string()));
    assert_eq!(answer(&json!({"id": 2, "method": "tools/call", "params": {"name": "read_video", "arguments": {"video": "x"}}}), &call).unwrap()["result"]["content"][0]["text"], "read_video \"x\"");
    assert_eq!(answer(&json!({"id": 3, "method": "resources/list"}), &call).unwrap()["error"]["code"], -32601);
    let g = guide();
    assert!(animations().iter().all(|a| g.contains(&format!("- `{}`:", a["id"].as_str().unwrap()))));
}

#[test]
fn no_tool_can_pay() {
    // Whoever adds a tool that spends has to come by here: the user agrees in Vimmer, nobody else.
    let names: Vec<String> = tools().as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(names, ["guide", "list_videos", "start_video", "add_files", "write_storyboard", "read_video", "change_storyboard", "undo_change", "set_music", "ask_for_voices", "check_voices", "make_video", "look", "show_in_vimmer", "wait"]);
    let source = include_str!("ai_link.rs");
    assert!(!source.contains("drama_run") && !source.contains("RunArgs") && !source.contains("allow_paid_voices"));
}

#[test]
fn only_who_knows_the_secret_is_answered() {
    let l = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let to = l.local_addr().unwrap();
    std::thread::spawn(move || l.incoming().flatten().take(3).for_each(|s| drop(serve(s, "right", &|t, a| json!({"tool": t, "a": a["a"]})))));
    let ask = |secret: &str| ask_over(TcpStream::connect(to).unwrap(), secret, "look", &json!({"a": 1}));
    assert_eq!(ask("right").unwrap(), json!({"tool": "look", "a": 1}));
    assert!(ask("wrong").is_err());
    // A web page's request.
    let mut s = TcpStream::connect(to).unwrap();
    s.write_all(b"POST / HTTP/1.1\r\n\r\n").unwrap();
    let mut got = String::new();
    let _ = s.read_to_string(&mut got);
    assert_eq!(got, "");
    assert_ne!(secret(), secret());
    assert_eq!(secret().len(), 64);
}

#[test]
fn long_work_goes_on_and_is_picked_up() {
    let s = LinkState::default();
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let first = s.run(Duration::from_millis(30), move || {
        let _ = rx.recv();
        Ok(vec![text("done")])
    });
    assert!(first["content"][0]["text"].as_str().unwrap().contains("job 1"), "{first}");
    tx.send(()).unwrap();
    assert_eq!(s.wait(1, Duration::from_secs(5))["content"][0]["text"], "done");
    assert_eq!(s.wait(9, Duration::ZERO)["isError"], true);
    assert_eq!(s.run(Duration::from_secs(5), || panic!("x"))["isError"], true);
}

#[test]
fn a_storyboard_takes_only_what_is_there() {
    let d = storyboard(&ad(), &files()).unwrap();
    assert_eq!((d["shots"][0]["see"].as_str(), d["shots"][0]["speaker"].as_str(), d["shots"][2]["seconds"].as_i64()), (Some("animate"), Some("narrator"), Some(8)));
    let with = |k: &str, v: Value| {
        let mut a = ad();
        a["shots"][0][k] = v;
        storyboard(&a, &files()).unwrap_err()
    };
    assert!(with("animation", json!("film")).contains("no animation"));
    assert!(with("pics", json!(["file-9"])).contains("no file"));
    assert!(with("pics", json!(["file-2"])).contains("clip"));
    assert!(with("texts", json!(["a", "b", "c"])).contains("2 texts"));
}

#[test]
fn a_change_touches_only_what_it_names() {
    let mut d = storyboard(&ad(), &files()).unwrap();
    for n in 0..3 {
        d["shots"][n]["id"] = json!(format!("shot-{}", n + 1));
    }
    let n = changed(&d, &json!({"shots": [{"id": "shot-2", "line": "只要三十九块。"}], "mood": "happy"}), &files()).unwrap();
    assert_eq!((n["mood"].as_str(), n["shots"][1]["line"].as_str()), (Some("happy"), Some("只要三十九块。")));
    assert_eq!((&n["shots"][0], &n["shots"][1]["texts"]), (&d["shots"][0], &d["shots"][1]["texts"]));
    let n = changed(&d, &json!({"shots": [{"id": "shot-1", "animation": "count", "texts": ["1,280 位"]}]}), &files()).unwrap();
    assert_eq!(n["shots"][0]["pics"], json!([]), "another animation has other places");
    let n = changed(&d, &json!({"add": [{"after": "shot-1", "shot": {"animation": "count", "line": "一千位，都回来买。"}}], "remove": ["shot-2"]}), &files()).unwrap();
    let ids: Vec<&Value> = n["shots"].as_array().unwrap().iter().map(|s| &s["animation"]).collect();
    assert_eq!(ids, ["product", "count", "name-card"]);
    let n = changed(&d, &json!({"order": ["shot-3", "shot-1", "shot-2"]}), &files()).unwrap();
    assert_eq!(n["shots"][0]["id"], "shot-3");
    assert!(changed(&d, &json!({"order": ["shot-3"]}), &files()).is_err());
    assert!(changed(&d, &json!({"remove": ["shot-7"]}), &files()).is_err());
}

#[test]
fn remarks_name_long_texts_and_lines_of_another_shape() {
    let mut a = ad();
    a["shots"][0]["texts"][0] = json!("云岭山上三百年的古树春茶礼盒装");
    a["shots"][1]["line"] = json!("只要三十九块");
    let r = remarks(&storyboard(&a, &files()).unwrap());
    assert_eq!(r.len(), 2, "{r:?}");
    assert!(remarks(&storyboard(&ad(), &files()).unwrap()).is_empty());
}

#[test]
fn an_ais_storyboard_becomes_a_project() {
    let Some(h) = helper_here() else { return };
    let tmp = std::env::temp_dir().join(format!("vimmer-ai-link-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let studio = studio_in(&tmp);
    let made = studio.create("AI video", Some("zh"), "portrait").unwrap();
    let dir = PathBuf::from(&made.dir);
    std::fs::create_dir_all(dir.join("drama")).unwrap();
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    std::fs::write(dir.join("assets/tea.png"), b"x").unwrap();
    std::fs::write(dir.join("drama/files.json"), FILES.replace("\"kind\"", "\"name\":\"x\",\"kind\"")).unwrap();
    let source = json!({"language": "zh", "format": "portrait"});
    crate::drama::create_in(&h, &dir, &tmp.join("work"), &storyboard(&ad(), &files()).unwrap().to_string(), "zh", "kling", &source, None).unwrap();
    let v = crate::drama::view(&h, &dir).unwrap();
    let t = told(&v, &dir, false);
    assert_eq!(t["shots"][0]["pics"], json!(["file-1"]), "{t}");
    assert!(t["voices"].as_str().unwrap().contains("still to be made, $0.0"), "{}", t["voices"]);
    assert_eq!((t["remarks"].as_array().unwrap().len(), &t["film"]), (0, &Value::Null));
    // A change goes the same way and comes back by undo.
    let next = changed(&v["drama"], &json!({"shots": [{"id": "shot-1", "texts": ["云岭茶", ""]}]}), &files_of(&dir)).unwrap();
    let v = crate::drama::take(&h, &dir, &next.to_string(), "zh", "kling").unwrap();
    assert_eq!((&v["drama"]["shots"][0]["texts"][0], &v["drama"]["shots"][0]["pics"][0]), (&json!("云岭茶"), &json!("assets/tea.png")));
    assert_eq!(find(&studio, "春茶").unwrap(), dir.canonicalize().unwrap());
    assert!(find(&studio, "没有").is_err());
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn an_ai_apps_other_settings_stay() {
    let raw = r#"{"preferences":{"a":1},"mcpServers":{"other":{"command":"x"}}}"#;
    let with: Value = serde_json::from_str(&claude_with(raw, Some("/A b/v")).unwrap()).unwrap();
    assert_eq!(with, json!({"preferences": {"a": 1}, "mcpServers": {"other": {"command": "x"}, "vimmer": {"command": "/A b/v", "args": ["mcp"]}}}));
    assert_eq!(serde_json::from_str::<Value>(&claude_with(&with.to_string(), None).unwrap()).unwrap(), serde_json::from_str::<Value>(raw).unwrap());
    assert!(claude_with("{broken", Some("v")).is_err());
    let raw = "model = \"x\"\n\n[mcp_servers.other]\ncommand = \"y\"\n";
    let with = chatgpt_with(raw, Some(r"C:\V\v.exe")).unwrap();
    assert!(with.starts_with(raw) && with.contains("command = \"C:\\\\V\\\\v.exe\""), "{with}");
    assert!(connected("chatgpt", &with, r"C:\V\v.exe"));
    // Again: once. Out: as before, also from the middle.
    assert_eq!(chatgpt_with(&with, Some(r"C:\V\v.exe")).unwrap(), with);
    assert_eq!(chatgpt_with(&with, None).unwrap(), raw);
    let middle = "[mcp_servers.vimmer]\ncommand = \"v\"\n[mcp_servers.vimmer.env]\nA = \"1\"\n[tools]\nb = 1\n";
    assert_eq!(chatgpt_with(middle, None).unwrap(), "[tools]\nb = 1\n");
    assert!(chatgpt_with("mcp_servers = { a = 1 }", Some("v")).is_err());
}

#[test]
fn the_beat_and_the_moments() {
    let beats: Vec<f64> = (0..200).map(|k| 100.0 + f64::from(k) * 444.2 + if k % 2 == 0 { 4.0 } else { -4.0 }).collect();
    let (bpm, first) = even_beat(135.3, &beats);
    assert!((bpm - 60_000.0 / 444.2).abs() < 0.01 && (first - 100.0).abs() < 2.0, "{bpm} {first}");
    let t = json!({"scenes": [{"id": "a", "duration_ms": 2000}, {"id": "b", "duration_ms": 1000}]});
    assert_eq!(moments(&t, &["b".into()]), [("b".to_string(), 2.4), ("b".to_string(), 2.85)]);
}

#[test]
fn all_new_pictures_come_on_one_sheet() {
    let dir = std::env::temp_dir().join(format!("vimmer-ai-contact-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut files: Vec<PathBuf> = [[255u8, 0, 0], [0, 255, 0], [0, 0, 255]]
        .iter()
        .enumerate()
        .map(|(n, c)| {
            let p = dir.join(format!("{n}.png"));
            image::RgbImage::from_pixel(60, 30, image::Rgb(*c)).save(&p).unwrap();
            p
        })
        .collect();
    // One that is missing keeps its place.
    files.insert(1, dir.join("missing.png"));
    let sheet = image::load_from_memory(&contact(&files, columns_for(4)).unwrap()).unwrap().to_rgb8();
    assert_eq!(sheet.dimensions(), (830, 830));
    let near = |x, y, c: [u8; 3]| assert!(sheet.get_pixel(x, y).0.iter().zip(c).all(|(a, b)| a.abs_diff(b) < 12), "{x},{y}: {:?}", sheet.get_pixel(x, y));
    near(210, 210, [255, 0, 0]);
    near(620, 210, [205, 205, 205]);
    near(210, 620, [0, 255, 0]);
    near(620, 620, [0, 0, 255]);
    // A wide picture is whole, with grey above it.
    near(210, 40, [205, 205, 205]);
    std::fs::remove_dir_all(&dir).unwrap();
}
