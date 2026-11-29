use super::*;
use crate::recipe::load;

fn testdata(name: &str) -> Loaded {
    load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/recipes").join(name)).unwrap()
}

fn rental_page() -> (Loaded, Source) {
    let l = testdata("rental-sample");
    let html = std::fs::read_to_string(l.dir.join("samples/room-305.html")).unwrap();
    let s = read_saved_page(&l, &html, "https://chintai.example.jp/room/305.html");
    (l, s)
}

#[test]
fn numbers_dates_and_widths_are_read_as_people_write_them() {
    assert_eq!(first_number("85,000円", true), Some(85000.0));
    assert_eq!(first_number("8.5万円", true), Some(85000.0));
    assert_eq!(first_number("8.5万円", false), Some(8.5));
    assert_eq!(first_number("４５．２㎡", false), Some(45.2));
    assert_eq!(first_number("なし", false), None);
    assert_eq!(date("2026年12月1日").as_deref(), Some("2026-12-01"));
    assert_eq!(date("入居 2027/3").as_deref(), Some("2027-03"));
    assert_eq!(halfwidth("ＡＢＣ１２３　x"), "ABC123 x");
}

#[test]
fn json_paths_reach_keys_indexes_and_every_item() {
    let v = json!({"a": {"b": [{"c": 1}, {"c": 2}]}});
    assert_eq!(json_path(&v, "a.b[1].c"), Some(json!(2)));
    assert_eq!(json_path(&v, "$.a.b[0].c"), Some(json!(1)));
    assert_eq!(json_path(&v, "a.x"), None);
    assert_eq!(json_path_all(&v, "$.a.b[*].c"), vec![json!(1), json!(2)]);
}

#[test]
fn addresses_are_taken_as_items_or_lists_by_the_recipes_patterns() {
    let l = testdata("rental-sample");
    assert_eq!(url_use(&l.recipe, "https://chintai.example.jp/room/305.html"), Ok(UrlUse::Item));
    assert_eq!(url_use(&l.recipe, "https://chintai.example.jp/list/nerima"), Ok(UrlUse::List));
    assert!(url_use(&l.recipe, "https://elsewhere.example/room/1").unwrap_err().contains("chintai.example.jp/room/*"));
    assert!(url_use(&l.recipe, "chintai.example.jp/room/1").unwrap_err().contains("https://"));
    let list = r#"<a href="/room/1.html">1</a><a href="/room/2.html#map">2</a><a href="/room/1.html">again</a><a href="/about">about</a>"#;
    assert_eq!(list_links(&l.recipe, "https://chintai.example.jp/list/nerima", list), ["https://chintai.example.jp/room/1.html", "https://chintai.example.jp/room/2.html"]);
}

#[test]
fn a_saved_page_gives_its_fields_by_every_kind_of_rule() {
    let (_, s) = rental_page();
    let f = &s.fields;
    assert_eq!(f["name"], json!("サンプル団地 1号棟 305号室"), "css");
    assert_eq!((f["rent"].as_f64(), f["fee"].as_f64()), (Some(85000.0), Some(3500.0)), "table, money");
    assert_eq!(f["layout"], json!("2DK"));
    assert_eq!(f["size"].as_f64(), Some(45.2), "full-width digits");
    assert_eq!(f["floor"], json!("3階 / 5階建"));
    assert_eq!(f["available"], json!("2026-12-01"), "a definition list, a date");
    assert_eq!(f["address"], json!("東京都練馬区光が丘1-1"), "JSON-LD");
    assert_eq!(f["equipment"], json!(["エアコン", "浴室乾燥機", "宅配ボックス"]), "css_all");
    assert_eq!(f["access"], json!(["都営大江戸線「光が丘」駅 徒歩8分"]), "pattern");
    assert_eq!(f["walk"].as_f64(), Some(8.0));
    assert_eq!(s.ask_claude, [("nearby".to_string(), "the parks, shops and schools near the building, if the page says".to_string())]);
    assert!(s.missing.is_empty());
    // Pictures: only those in #main, without the logo and the campaign banner, by id in order.
    let pics: Vec<(&str, &str)> = s.pictures.iter().map(|p| (p.id.as_str(), p.alt.as_str())).collect();
    assert_eq!(pics, [("P01", "外観"), ("P02", "間取り図"), ("P03", "キッチン"), ("P04", "浴室")]);
    assert!(s.text_marked.contains("[P02]"), "{}", s.text_marked);
}

#[test]
fn label_value_pairs_come_from_tables_and_definition_lists() {
    let page = Html::parse_document("<table><tr><th>家賃</th><td>8万円</td><th>敷金</th><td>1か月</td></tr><tr><td>礼金</td><td>なし</td></tr></table><dl><dt>築年</dt><dd>1999年</dd></dl>");
    let pairs = label_values(&page);
    assert_eq!(pairs, [("家賃".into(), "8万円".into()), ("敷金".into(), "1か月".into()), ("礼金".into(), "なし".into()), ("築年".into(), "1999年".into())]);
}

#[test]
fn a_required_field_not_found_is_named() {
    let l = testdata("rental-sample");
    let s = read_saved_page(&l, "<html><body><h1 class='room_name'>X</h1></body></html>", "https://chintai.example.jp/room/1.html");
    assert_eq!(s.missing, ["家賃"]);
    assert_eq!(s.fields.get("name"), Some(&json!("X")));
}

#[test]
fn a_table_gives_one_source_per_row_with_its_photos_as_pictures() {
    let l = testdata("student-sample");
    let all = read_data(&l, &l.dir.join("samples/class-3-2.csv")).unwrap();
    assert_eq!(all.len(), 2);
    let wang = &all[0];
    assert_eq!((wang.fields["name"].as_str(), wang.fields["year2"].as_str(), wang.line), (Some("王小明"), Some("2025"), Some(1)));
    assert_eq!(wang.pictures.len(), 4, "the photo and three activity photos");
    assert!(wang.pictures[0].file.as_deref().unwrap().ends_with("samples/photos/wang.jpg"));
    let li = &all[1];
    assert_eq!(li.pictures.len(), 1, "empty photo columns give no pictures");
    assert!(!li.fields.contains_key("event2"), "an empty cell is no value");
    assert_eq!(wang.language(), Language::Zh);
}

#[test]
fn json_items_come_from_their_path() {
    let dir = std::env::temp_dir().join(format!("vimmer-recipe-json-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("students.json");
    std::fs::write(&file, r#"{"students": [{"name": "A", "tags": ["x", "y"]}, {"name": "B"}]}"#).unwrap();
    let mut l = testdata("student-sample");
    l.recipe.input.kind = InputKind::Json;
    l.recipe.input.items = Some("$.students[*]".into());
    l.recipe.read.fields = serde_json::from_value(json!([{"id": "name", "from": {"json": "name"}}, {"id": "tags", "from": {"json": "tags"}, "type": "list"}])).unwrap();
    let all = read_data(&l, &file).unwrap();
    assert_eq!(all.iter().map(|s| s.fields["name"].as_str().unwrap()).collect::<Vec<_>>(), ["A", "B"]);
    assert_eq!(all[0].fields["tags"], json!(["x", "y"]));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_source_without_its_required_facts_or_pictures_is_not_used() {
    let l = testdata("rental-sample");
    let t = l.template(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../templates")).unwrap();
    let (_, s) = rental_page();
    assert_eq!(unusable(&s, &t), None);
    let mut bare = s.clone();
    bare.pictures.clear();
    assert_eq!(unusable(&bare, &t).as_deref(), Some("The source gave no pictures, and the video needs them."));
    let empty = read_saved_page(&l, "<html><body><p>下のボタンをクリックしてショッピングを続けてください</p></body></html>", "https://chintai.example.jp/room/1.html");
    assert_eq!(unusable(&empty, &t).as_deref(), Some("Not found in the source: 物件名, 家賃."));
}
