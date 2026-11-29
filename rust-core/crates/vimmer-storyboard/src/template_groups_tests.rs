//! Groups of a video template: items kept and dropped, the minimum, counts, what follows the
//! scene list, the shipped templates, and a model's reply with partial items.

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use super::*;
use crate::template::{self, accept_reply, ai_groups, Template, SCHEMA};

/// Title, then one scene per point (3 at most, 2 at least, points 2 and 3 optional), then an end.
/// Point 3's scene has a sound on its layer; the end scene shows "n points" and a bar per point.
fn listed() -> Template {
    let point = |k: usize| {
        let mut s = json!({"id": format!("p{k}"), "duration_ms": 2000, "text": format!("{{{{t{k}}}}}"), "highlights": [], "image": null,
            "motion": "static", "audio": null, "narration": {"voice": null, "text": format!("{{{{say{k}}}}}")},
            "transition_in": {"kind": "fade", "duration_ms": 300},
            "layers": [{"id": "num", "kind": "text", "x": 0.1, "y": 0.1, "width": 0.3, "text": format!("0{k} / 0{{{{count.point}}}}"), "font_size": 0.05}],
            "sfx": [{"src": "assets/sfx/pop.wav", "on": {"layer": "num", "event": "enter"}, "volume": 0.5}]});
        if k > 1 {
            s["$item"] = json!(format!("point.{k}"));
        }
        s
    };
    let bar = |k: usize| {
        let mut b = json!({"id": format!("bar-{k}"), "kind": "shape", "x": {"$by_count": "point", "1": 0.1, "2": 0.1 + (k - 1) as f64 * 0.4, "3": 0.1 + (k - 1) as f64 * 0.27},
            "y": 0.8, "width": {"$by_count": "point", "1": 0.8, "2": 0.38, "3": 0.25}, "height": 0.02, "fill": "#ffffff"});
        if k > 1 {
            b["$item"] = json!(format!("point.{k}"));
        }
        b
    };
    let timeline = json!({"fps": 30, "resolution": {"width": 1920, "height": 1080}, "subtitles": [], "scenes": [
        {"id": "title", "duration_ms": 2000, "text": "{{kicker}}", "highlights": [], "image": null, "motion": "static", "audio": null,
         "layers": [{"id": "n", "kind": "counter", "x": 0.1, "y": 0.1, "width": 0.5, "to": "{{count.point}}"}]},
        point(1), point(2), point(3),
        {"id": "end", "duration_ms": 2000, "text": "End", "highlights": [], "image": null, "motion": "static", "audio": null,
         "transition_in": {"kind": "wipe_left", "duration_ms": 400}, "layers": [bar(1), bar(2), bar(3)]},
    ]});
    let mut slots = vec![json!({"id": "kicker", "label": "Kicker", "kind": "text", "max": 30, "example": "{{count.point}} things"})];
    for k in 1..=3 {
        slots.push(json!({"id": format!("t{k}"), "label": format!("Point {k}"), "kind": "text", "max": 20, "example": format!("Example {k}")}));
        slots.push(json!({"id": format!("say{k}"), "label": format!("Voice {k}"), "kind": "text", "max": 60, "example": format!("Say {k}"), "spoken": true}));
    }
    let t = Template {
        dir: PathBuf::from("/nowhere"),
        meta: serde_json::from_value(json!({
            "schema": SCHEMA, "id": "listed", "name": "Listed", "description": "d", "orientation": "landscape", "duration_s": 10,
            "slots": slots,
            "groups": [{"id": "point", "label": "Points", "item": "point", "min": 1,
                        "items": [["t1", "say1"], ["t2", "say2"], ["t3", "say3"]]}],
        }))
        .unwrap(),
        timeline,
    };
    t.check().unwrap();
    t
}

fn vals(v: Value) -> Map<String, Value> {
    v.as_object().unwrap().clone()
}

fn ids(filled: &Value) -> Vec<&str> {
    filled["scenes"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap()).collect()
}

fn layer<'a>(scene: &'a Value, id: &str) -> &'a Value {
    scene["layers"].as_array().unwrap().iter().find(|l| l["id"] == id).unwrap_or(&Value::Null)
}

#[test]
fn nothing_typed_is_the_full_sample_and_no_marker_is_left() {
    let t = listed();
    let filled = t.fill(&Map::new()).unwrap();
    assert_eq!(ids(&filled), ["title", "p1", "p2", "p3", "end"]);
    assert_eq!(filled["scenes"][0]["text"], "3 things", "the example names the count");
    assert_eq!(layer(&filled["scenes"][0], "n")["to"], json!(3), "a lone count placeholder is a number");
    assert_eq!(layer(&filled["scenes"][2], "num")["text"], "02 / 03");
    let text = filled.to_string();
    assert!(!text.contains("$item") && !text.contains("$by_count") && !text.contains("{{"), "{text}");
    // Giving the full count explicitly is the same video.
    assert_eq!(t.fill(&vals(json!({"point": 3}))).unwrap(), filled);
    assert_eq!(t.scene_count(), 5);
    assert_eq!(t.min_scene_count(), 3);
}

#[test]
fn filled_items_are_kept_moved_up_and_the_rest_dropped() {
    let t = listed();
    // Points 1 and 3 written: two points, the third's text in the second place, no sample point.
    let filled = t.fill(&vals(json!({"t1": "Mine", "t3": "Also mine", "say3": "Spoken"}))).unwrap();
    assert_eq!(ids(&filled), ["title", "p1", "p2", "end"]);
    assert_eq!(filled["scenes"][2]["text"], "Also mine");
    assert_eq!(filled["scenes"][2]["narration"]["text"], "Spoken");
    assert_eq!(filled["scenes"][1]["narration"]["text"], "Say 1", "a blank slot of a used item takes its example");
    assert_eq!(filled["scenes"][0]["text"], "2 things");
    assert_eq!(layer(&filled["scenes"][2], "num")["text"], "02 / 02");
    // What depends on the count: two bars, placed for two.
    let end = &filled["scenes"][3];
    assert_eq!(end["layers"].as_array().unwrap().len(), 2);
    assert_eq!((layer(end, "bar-2")["x"].as_f64(), layer(end, "bar-2")["width"].as_f64()), (Some(0.5), Some(0.38)));
    // The end scene keeps its own transition after the dropped scene; the dropped scene took its
    // sound effect with it.
    assert_eq!(end["transition_in"]["kind"], "wipe_left");
    assert_eq!(filled.to_string().matches("pop.wav").count(), 2);
}

#[test]
fn an_explicit_count_uses_the_first_items_and_examples_fill_their_blanks() {
    let t = listed();
    let filled = t.fill(&vals(json!({"point": 2, "t1": "Mine"}))).unwrap();
    assert_eq!(ids(&filled), ["title", "p1", "p2", "end"]);
    assert_eq!(filled["scenes"][2]["text"], "Example 2");
    let err = |v: Value| t.fill(&vals(v)).unwrap_err().to_string();
    assert_eq!(err(json!({"point": 0})), "Points: 0 points; this template takes 1 to 3");
    assert_eq!(err(json!({"point": 4})), "Points: 4 points; this template takes 1 to 3");
    assert_eq!(err(json!({"point": "some"})), "Points: the number of points must be a whole number");
    assert_eq!(err(json!({"point": 1, "t2": "Lost"})), "Points: point 2 is filled in, but only 1 are used");
    // A count as text (from a form) is read; a blank one is no count.
    assert_eq!(ids(&t.fill(&vals(json!({"point": "1"}))).unwrap()), ["title", "p1", "end"]);
    assert_eq!(t.fill(&vals(json!({"point": ""}))).unwrap(), t.fill(&Map::new()).unwrap());
}

#[test]
fn the_minimum_is_kept_with_example_items() {
    let mut t = listed();
    t.meta.groups[0].min = 2;
    // The count-dependent values now start at two.
    for bar in t.timeline["scenes"][4]["layers"].as_array_mut().unwrap() {
        bar["x"].as_object_mut().unwrap().remove("1");
        bar["width"].as_object_mut().unwrap().remove("1");
    }
    t.check().unwrap();
    let filled = t.fill(&vals(json!({"t3": "Only one"}))).unwrap();
    assert_eq!(ids(&filled), ["title", "p1", "p2", "end"], "one given, the second an example to reach the minimum");
    assert_eq!((filled["scenes"][1]["text"].as_str(), filled["scenes"][2]["text"].as_str()), (Some("Only one"), Some("Example 2")));
}

#[test]
fn a_dropped_first_scene_leaves_the_next_without_a_transition() {
    let mut t = listed();
    // An optional scene first: the title, kept only with three points.
    t.timeline["scenes"][0]["$item"] = json!("point.3");
    t.check().unwrap();
    let filled = t.fill(&vals(json!({"point": 2}))).unwrap();
    assert_eq!(ids(&filled), ["p1", "p2", "end"]);
    assert!(filled["scenes"][0].get("transition_in").is_none(), "the first scene cannot have one");
    assert_eq!(filled["scenes"][1]["transition_in"]["kind"], "fade");
}

#[test]
fn a_broken_group_says_what_is_wrong() {
    let why = |t: Template| t.check().unwrap_err().to_string();
    let mut t = listed();
    t.meta.groups[0].items[2] = vec!["say3".into(), "t3".into()];
    assert!(why(t).contains("item 3 of group `point` must have the same kinds of slots"), "the spoken slot is second");
    let mut t = listed();
    t.meta.groups[0].items[2].push("t1".into());
    assert!(why(t).contains("slot `t1` is in more than one item"));
    let mut t = listed();
    t.meta.groups[0].id = "kicker".into();
    assert!(check_groups(&t.meta.groups, &t.meta.slots, &t.timeline).unwrap_err().contains("a group and a slot cannot share an id"));
    let mut t = listed();
    t.meta.groups[0].min = 4;
    assert!(why(t).contains("`min` at most its 3 items"));
    let mut t = listed();
    t.timeline["scenes"][3]["$item"] = json!("point.4");
    assert!(why(t).contains("group `point` has items 1 to 3"));
    let mut t = listed();
    t.timeline["scenes"][3]["$item"] = json!("pints.3");
    assert!(why(t).contains("with a group of the template"));
    let mut t = listed();
    t.timeline["scenes"][4]["layers"][1]["width"] = json!({"$by_count": "point", "2": 0.3, "3": 0.2});
    assert!(why(t).contains("must give exactly the counts 1 to 3"));
    let mut t = listed();
    t.timeline["scenes"][0]["text"] = json!("{{count.dots}}");
    assert!(why(t).contains("uses `{{count.dots}}`, which is not a slot"));
    // A sound tied to a layer that only some counts have is caught at load, for that count.
    let mut t = listed();
    t.timeline["scenes"][4]["sfx"] = json!([{"src": "assets/sfx/pop.wav", "on": {"layer": "bar-3", "event": "enter"}}]);
    let e = why(t);
    assert!(e.contains("with 1 point") && e.contains("no layer `bar-3`"), "named by the count that breaks it: {e}");
}

#[test]
fn groups_are_optional_in_the_file_and_written_back_without_them() {
    let t = listed();
    let text = serde_json::to_string(&t.meta).unwrap();
    assert!(text.contains("\"groups\""));
    let mut plain = t.meta.clone();
    plain.groups.clear();
    assert!(!serde_json::to_string(&plain).unwrap().contains("groups"), "older template files stay as they were");
}

#[test]
fn a_models_item_is_taken_whole_and_its_count_is_the_items_written() {
    let t = listed();
    assert_eq!(serde_json::to_value(ai_groups(&t.meta)).unwrap(),
        json!([{"id": "point", "label": "Points", "min": 1, "max": 3, "items": [["t1", "say1"], ["t2", "say2"], ["t3", "say3"]]}]));
    // Point 1 whole, point 2 with a voice line too long, point 3 without its required voice line.
    let got = accept_reply(&t, &json!({"kicker": "Two things", "t1": "One", "say1": "Say one", "t2": "Two", "say2": "x".repeat(70), "t3": "Three"}));
    assert_eq!(Value::Object(got.values.clone()), json!({"kicker": "Two things", "t1": "One", "say1": "Say one"}));
    assert_eq!(got.rejected, [
        "Voice 2: is 70 characters; at most 60 fit",
        "Point 2: left out, because point 2 is taken whole",
        "Voice 3: missing, and point 3 is taken whole",
        "Point 3: left out, because point 3 is taken whole",
    ]);
    // Settled for the form: one point written, so one point (not the full sample).
    let settled = settle_counts(&t.meta.groups, &got.values);
    assert_eq!(settled["point"], json!(1));
    assert_eq!(ids(&t.fill(&settled).unwrap()), ["title", "p1", "end"]);
    // Items written with a gap are moved up; nothing written is the least.
    let settled = settle_counts(&t.meta.groups, &vals(json!({"t2": "B", "say2": "b", "t3": "C", "say3": "c"})));
    assert_eq!(Value::Object(settled), json!({"point": 2, "t1": "B", "say1": "b", "t2": "C", "say2": "c"}));
    assert_eq!(settle_counts(&t.meta.groups, &Map::new())["point"], json!(1));
    // A count the values already give stays.
    assert_eq!(settle_counts(&t.meta.groups, &vals(json!({"point": 3})))["point"], json!(3));
}

/// A filled template as it is drawn: its scene masters and shared layers written out.
fn expanded(mut v: Value) -> Value {
    vimmer_dsl::components::materialize(&mut v).unwrap();
    v
}

fn shipped(id: &str) -> Template {
    template::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../templates").join(id)).unwrap()
}

#[test]
fn the_shipped_lists_take_three_to_five_and_count_themselves() {
    let t = shipped("tips-list");
    let full = t.fill(&Map::new()).unwrap();
    assert_eq!(full["scenes"].as_array().unwrap().len(), 7);
    let three = expanded(t.fill(&vals(json!({"point_1_title": "A", "point_2_title": "B", "point_3_title": "C"}))).unwrap());
    assert_eq!(ids(&three), ["intro", "point-1", "point-2", "point-3", "wrap"]);
    assert_eq!(layer(&three["scenes"][0], "count")["to"], json!(3));
    assert_eq!(layer(&three["scenes"][0], "kicker")["text"], "3 things to know about");
    let segs: Vec<&Value> = three["scenes"][3]["layers"].as_array().unwrap().iter().filter(|l| l["id"].as_str().unwrap().starts_with("seg-")).collect();
    assert_eq!(segs.len(), 3, "a segment per point");
    let right = segs[2]["x"].as_f64().unwrap() + segs[2]["width"].as_f64().unwrap();
    assert!((right - 0.92).abs() < 0.001, "the row still ends at 0.92: {right}");
    assert_eq!(three["scenes"][4]["transition_in"]["kind"], "slide_up", "the wrap-up keeps its transition");
    assert!(t.fill(&vals(json!({"point": 2}))).is_err(), "at least three");

    let p = shipped("photo-story");
    let three = p.fill(&vals(json!({"photo": 3}))).unwrap();
    assert_eq!(ids(&three), ["cover", "photo-1", "photo-2", "photo-3", "ending"]);
    assert_eq!(layer(&three["scenes"][1], "index")["text"], "01 / 03");
    assert_eq!(layer(&three["scenes"][0], "print-b")["src"], "assets/photo-3.jpg", "the cover shows only pictures that are used");
    let thumbs: Vec<f64> = three["scenes"][4]["layers"].as_array().unwrap().iter()
        .filter(|l| l["id"].as_str().unwrap().starts_with("thumb-")).map(|l| l["x"].as_f64().unwrap()).collect();
    assert_eq!(thumbs, [0.325, 0.5, 0.675], "the strip is centred");

    let i = shipped("product-intro");
    let without = expanded(i.fill(&vals(json!({"proof": 0}))).unwrap());
    assert_eq!(ids(&without), ["hook", "problem", "feature-1", "feature-2", "feature-3", "cta"]);
    let last = &layer(&without["scenes"][5], "progress")["keyframes"];
    assert_eq!((last[0]["x"].as_f64(), last[1]["x"].as_f64()), (Some(-16.666667), Some(0.0)), "the bar fills in six steps");
    assert_eq!(i.fill(&Map::new()).unwrap()["scenes"].as_array().unwrap().len(), 7, "nothing typed: the proof is there");
}

#[test]
fn a_sample_count_is_what_nothing_typed_gives_and_must_be_in_range() {
    let mut t = listed();
    t.meta.groups[0].sample = Some(2);
    t.check().unwrap();
    assert_eq!(ids(&t.fill(&Map::new()).unwrap()), ["title", "p1", "p2", "end"], "the sample, not every item");
    assert_eq!(ids(&t.fill(&vals(json!({"point": 3}))).unwrap()), ["title", "p1", "p2", "p3", "end"], "more items when asked");
    assert_eq!(t.meta.groups[0].sample_count(), 2);
    // Written only when set, so older templates stay as they were.
    assert!(!serde_json::to_string(&listed().meta.groups[0]).unwrap().contains("sample"));
    t.meta.groups[0].sample = Some(4);
    let err = t.check().unwrap_err().to_string();
    assert!(err.contains("`sample` is 4; it must be"), "{err}");
}
