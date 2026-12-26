use super::*;

fn t(scenes: Value) -> Value {
    json!({"scenes": scenes, "subtitles": []})
}
fn film(ms: u64) -> Value {
    json!({"id": "shot-1", "duration_ms": ms, "image": null, "video": {"src": "assets/drama/shot-1-1.mp4", "volume": 1}, "narration": null, "audio": null, "transition_in": null})
}

/// A filmed shot can show less of its film, never more; its own voice is no narration.
#[test]
fn a_filmed_shot_is_only_cut_shorter() {
    let drama = json!({"shots": [{"id": "shot-1", "see": "film", "seconds": 5, "show": 0, "line": ""}]});
    let got = back(&drama, &t(json!([film(5000)])), &t(json!([film(3200)])));
    assert_eq!(got.reply["shots"], json!([{"id": "shot-1", "show": 3.2}]));
    assert!(got.stays.is_empty());
    let got = back(&drama, &t(json!([film(5000)])), &t(json!([film(7000)])));
    assert_eq!((got.reply["shots"].clone(), got.stays), (json!([]), vec!["Shot 1: its length".to_string()]));
    let spoken = json!({"shots": [{"id": "shot-1", "see": "film", "seconds": 5, "line": "Hello."}]});
    let mut mine = film(4000);
    mine["narration"] = json!({"voice": "af_heart", "text": "Over it"});
    let got = back(&spoken, &t(json!([film(5000)])), &t(json!([mine])));
    assert_eq!((got.reply["shots"].clone(), got.stays), (json!([]), vec!["Shot 1: its length, its sound".to_string()]));
}

#[test]
fn an_animations_words_and_the_order_come_back() {
    let anim = |id: &str, words: &str| json!({"id": id, "duration_ms": 3000, "layers": [{"id": "animation", "kind": "animation", "name": "x", "texts": [words, ""]}]});
    let drama = json!({"shots": [{"id": "shot-1", "see": "animate", "seconds": 3, "line": "a"}, {"id": "shot-2", "see": "animate", "seconds": 3, "line": "b"}]});
    let base = t(json!([anim("shot-1", "One"), anim("shot-2", "Two")]));
    let mine = t(json!([anim("shot-2", "Second"), anim("shot-1", "One")]));
    let got = back(&drama, &base, &mine);
    assert_eq!(got.reply["shots"], json!([{"id": "shot-2", "texts": ["Second", ""]}]));
    assert_eq!(got.reply["move"], json!([{"id": "shot-2", "after": "start"}, {"id": "shot-1", "after": "shot-2"}]));
    assert_eq!(got.base["scenes"], mine["scenes"]);
    assert!(got.stays.is_empty());
}

/// A card has no line breaks: the user's stays on the timeline and is not asked about again.
#[test]
fn a_line_break_is_no_change_of_the_words() {
    let scene = |text: &str| json!({"id": "shot-1", "duration_ms": 3000, "layers": [{"id": "caption", "kind": "text", "text": text}]});
    let drama = json!({"shots": [{"id": "shot-1", "see": "draw", "seconds": 3, "caption": "one two"}]});
    let got = back(&drama, &t(json!([scene("one two")])), &t(json!([scene("one\ntwo")])));
    assert_eq!((got.says.len(), got.stays.len()), (0, 1));
    let got = back(&drama, &t(json!([scene("one two")])), &t(json!([scene("one\nthree")])));
    assert_eq!((&got.reply["shots"][0]["caption"], &got.base["scenes"][0]["layers"][0]["text"]), (&json!("one three"), &json!("one three")));
}
