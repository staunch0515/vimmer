use super::*;
use crate::recipe::load;
use crate::recipe_read::read_saved_page;
use std::path::Path;

fn fields() -> Map<String, Value> {
    serde_json::from_value(json!({"rent": 85000, "fee": 3500.0, "size": 45.2, "layout": "2DK", "date": "2026-12-01",
        "equipment": ["エアコン", "浴室乾燥機"], "name": "サンプル団地 1号棟 305号室"}))
    .unwrap()
}

fn eval(e: &str) -> Option<Value> {
    Expr::parse(e).unwrap().eval(&fields(), None)
}

#[test]
fn expressions_format_numbers_dates_lists_and_defaults() {
    assert_eq!(eval("{{rent}}"), Some(json!(85000)), "a lone number stays a number");
    assert_eq!(eval("{{rent|money}}円"), Some(json!("85,000円")));
    assert_eq!(eval("共益費 {{fee|money}}円"), Some(json!("共益費 3,500円")));
    assert_eq!(eval("{{size|number:1}}㎡"), Some(json!("45.2㎡")));
    assert_eq!(eval("{{date|date:M月D日から}}"), Some(json!("12月1日から")));
    assert_eq!(eval("{{equipment}}"), Some(json!("エアコン、浴室乾燥機")));
    assert_eq!(eval("{{equipment[1]}}"), Some(json!("浴室乾燥機")));
    assert_eq!(eval("{{equipment|count}}"), Some(json!(2)));
    assert_eq!(eval("{{missing|count}}"), Some(json!(0)));
    assert_eq!(eval("{{missing}} 円"), None, "a missing field: no value at all");
    assert_eq!(eval("{{missing|default:要相談}}"), Some(json!("要相談")));
    assert_eq!(eval("{{name|max:8}}"), Some(json!("サンプル団地")), "cut at the space");
    assert_eq!(Expr::parse("{{equipment[*]}}").unwrap().eval(&fields(), Some(1)), Some(json!("浴室乾燥機")));
    assert_eq!(Expr::parse("{{equipment[*]}}").unwrap().eval(&fields(), Some(2)), None);
    assert!(Expr::parse("{{rent|yen}}").unwrap_err().contains("one of"));
    assert!(Expr::parse("{{rent").unwrap_err().contains("without"));
    assert_eq!(Expr::parse("a {{x}} b {{y[0]|upper}}").unwrap().fields(), ["x", "y"]);
    assert_eq!(thousands(-1234567.5, None), "-1,234,567.5");
}

#[test]
fn the_rental_recipe_fills_facts_directly_pictures_by_rule_and_leaves_the_writing_to_claude() {
    let l = load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/recipes/rental-sample")).unwrap();
    let t = l.template(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../templates")).unwrap();
    let html = std::fs::read_to_string(l.dir.join("samples/room-305.html")).unwrap();
    let s = read_saved_page(&l, &html, "https://chintai.example.jp/room/305.html");
    let a = assign(&l.recipe, &t, &s);
    assert_eq!(a.by["rent"], By::Direct(json!(85000)));
    assert_eq!(a.by["fact_2"], By::Direct(json!("45.2㎡")));
    assert_eq!(a.by["feature_3"], By::Direct(json!("宅配ボックス")));
    assert_eq!(a.by["feature_4"], By::Nothing, "the list has three items");
    assert_eq!(a.by["photo_1"], By::Picture("P01".into()), "alt 外観");
    assert_eq!(a.by["floor_plan"], By::Picture("P02".into()), "alt 間取");
    assert_eq!((a.by["photo_2"].clone(), a.by["photo_3"].clone(), a.by["photo_4"].clone()), (By::Picture("P03".into()), By::Picture("P04".into()), By::Nothing), "the rest, in order");
    assert_eq!(a.by["access_2"], By::Nothing, "one way there");
    assert_eq!(a.group_counts.get("feature"), Some(&3));
    // Claude writes the line that sells it, the highlights and the narration; finds `nearby`.
    for id in ["catch", "point_1", "narration_intro", "caption_2"] {
        assert_eq!(a.by[id], By::Claude, "{id}");
    }
    let seen = a.claude.as_ref().unwrap();
    assert!(seen.slot("field_nearby").is_some() && seen.slot("rent").is_none() && seen.slot("photo_1").is_none());
    assert!(a.material.contains("- 家賃: 85000") && a.material.contains("[P02]") && a.material.contains("P02, \"間取り図\""), "{}", a.material);
    assert!(a.written.contains("fact_1 (") && a.written.contains("2DK"));
    // Claude's reply: its texts, and a field it found.
    let written: Map<String, Value> = serde_json::from_value(json!({"catch": "駅徒歩8分の南向き2DK", "point_1": "南向き", "caption_2": "キッチン", "field_nearby": "光が丘公園"})).unwrap();
    let made = assemble(&l.recipe, &t, &s, &a, &written, "room-305");
    let v = &made.values;
    assert_eq!((v["_name"].as_str(), v["rent"].as_i64(), v["catch"].as_str()), (Some("room-305"), Some(85000), Some("駅徒歩8分の南向き2DK")));
    assert!(v["photo_1"].as_str().unwrap() == "P01", "a sample's pictures have no files: their ids stand in");
    assert_eq!(v["feature_4"], json!(""));
    assert_eq!(made.found.get("nearby"), Some(&json!("光が丘公園")));
    assert!(made.problems.iter().all(|p| !p.starts_with("check:")), "{:?}", made.problems);
}

#[test]
fn a_check_reports_a_changed_number() {
    let l = load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/recipes/rental-sample")).unwrap();
    let mut r = l.recipe.clone();
    r.fill.direct.remove("rent");
    let t = l.template(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../templates")).unwrap();
    let html = std::fs::read_to_string(l.dir.join("samples/room-305.html")).unwrap();
    let s = read_saved_page(&l, &html, "https://chintai.example.jp/room/305.html");
    let a = assign(&r, &t, &s);
    assert_eq!(a.by["rent"], By::Claude);
    let written: Map<String, Value> = serde_json::from_value(json!({"rent": "80000"})).unwrap();
    let made = assemble(&r, &t, &s, &a, &written, "x");
    assert!(made.problems.iter().any(|p| p == "check: Rent (number) is `80000`, expected `85000`" || p.starts_with("check:") && p.contains("85000")), "{:?}", made.problems);
}

#[test]
fn names_come_from_the_fields() {
    let l = load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/recipes/student-sample")).unwrap();
    let all = crate::recipe_read::read_data(&l, &l.dir.join("samples/class-3-2.csv")).unwrap();
    assert_eq!(video_name(&l.recipe, &all[0]), "三年二班-王小明");
    let mut r = l.recipe.clone();
    r.video.name = None;
    assert_eq!(video_name(&r, &all[1]), "student-sample-2");
}

#[test]
fn a_fact_the_rules_miss_is_left_to_claude_when_it_writes_that_slot() {
    let l = load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/recipes/rental-sample")).unwrap();
    let t = l.template(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../templates")).unwrap();
    let html = std::fs::read_to_string(l.dir.join("samples/room-305.html")).unwrap().replace("<tr><th>共益費</th><td>3,500円</td></tr>", "");
    let s = read_saved_page(&l, &html, "https://chintai.example.jp/room/305.html");
    assert!(!s.fields.contains_key("fee"));
    assert_eq!(assign(&l.recipe, &t, &s).by["fee"], By::Claude, "Claude writes the rest, so it finds the fee");
    let mut only = l.recipe.clone();
    only.fill.claude.as_mut().unwrap().slots = json!(["catch"]);
    assert_eq!(assign(&only, &t, &s).by["fee"], By::Nothing, "Claude writes only the catch line: the fee is left empty");
}
