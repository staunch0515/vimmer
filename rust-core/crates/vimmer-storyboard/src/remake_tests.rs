//! A remake from made-up breakdowns: the outline's cleaning rules, the rule mapping, steps and
//! layouts in the built timeline, parts for a long reference, the project folder, and a model's
//! reply checked (with a stand-in helper; no network, no key).

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use vimmer_media::breakdown::Breakdown;
use vimmer_media::Limits;

use crate::generate::{FailureKind, LlmHelper};
use crate::remake::build::{self, parts};
use crate::remake::fit;
use crate::remake::map::{self, fit_text, shape_of, split_translation, Shape};
use crate::remake::outline::{self, outline, read_out, ReadOut, Role};
use crate::remake::{self as rm, Report};
use crate::remake_ai::{self, MapOptions, Reply};
use crate::scene_template::{self, Format, SceneTemplate};

fn library() -> Vec<SceneTemplate> {
    let (found, skipped) = scene_template::list(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scene-templates"));
    assert!(skipped.is_empty(), "{skipped:?}");
    found
}

fn item(text: &str, kind: &str, x: f32, y: f32, size: f32) -> Value {
    json!({"text": text, "x": x, "y": y, "w": 0.6, "h": size * 1.2, "size": size, "from_ms": 0, "to_ms": 1000,
           "kind": kind, "confidence": 0.95, "seen": 4, "matches_speech": false})
}

fn shot(index: usize, start: u64, end: u64, starts: &str, text: Vec<Value>, said: &str) -> Value {
    json!({"index": index, "start_ms": start, "end_ms": end, "duration_ms": end - start, "start_frame": start / 40, "end_frame": end / 40,
           "starts": {"kind": starts, "transition_ms": if starts == "dissolve" { 500 } else { 0 }}, "confidence": 0.9,
           "frame": {"frame": 0, "at_ms": start, "file": "frames/x.jpg"}, "text": text,
           "speech": {"text": said, "sentences": []}})
}

fn doc(orientation: &str, shots: Vec<Value>, layouts: Value) -> Breakdown {
    let (w, h) = if orientation == "portrait" { (1080, 1920) } else { (1920, 1080) };
    let end = shots.last().map_or(0, |s| s["end_ms"].as_u64().unwrap());
    serde_json::from_value(json!({
        "schema": "vimmer-breakdown/1", "version": 3, "key": "k", "source": "made-up.mp4",
        "video": {"width": w, "height": h, "fps": 25.0, "duration_ms": end, "frames": end / 40, "orientation": orientation,
                  "has_audio": true, "background": "#e9e4f5", "accent": "#d63384"},
        "text_recognition": {"available": true, "frames_read": 10},
        "speech": {"available": true, "language": "en", "text": "", "words": []},
        "music": {"analysed": false, "detected": false, "confidence": 0.0, "beats": 0},
        "layouts": layouts, "shots": shots, "timings": {"decode_ms": 0, "detect_ms": 0, "text_ms": 0, "speech_ms": 0, "music_ms": 0, "total_ms": 0}
    }))
    .unwrap()
}

/// One portrait card with three rows highlighted in turn.
fn rows_doc() -> Breakdown {
    let rows = [("Plant the seed.", "种下种子。"), ("Plant the seed in spring.", "春天种下种子。"), ("Plant the seed in spring after rain.", "雨后春天种下种子。")];
    let mut text = vec![item("Growing a sentence", "title", 0.2, 0.08, 0.03)];
    let mut steps = Vec::new();
    for (n, (en, de)) in rows.iter().enumerate() {
        let y = 0.2 + n as f32 * 0.15;
        text.push(item(&(n + 1).to_string(), "label", 0.15, y, 0.026));
        text.push(item(&format!("{en} {de}"), "body", 0.33, y, 0.026));
        let start = 1000 + n as u64 * 4000;
        // The speech of the last row misheard: the screen has it right.
        let said = if n == 2 { "Plant the seat in spring after rain." } else { en };
        steps.push(json!({"index": n + 1, "start_ms": start, "end_ms": start + 3000, "start_frame": start / 40, "end_frame": (start + 3000) / 40,
            "region": {"x": 0.1, "y": y, "w": 0.8, "h": 0.12}, "kind": "highlight",
            "text": [(n + 1).to_string(), format!("{en} {de}")], "speech": {"text": said, "sentences": []}}));
    }
    let mut s = shot(1, 0, 14000, "start", text, "Plant the seed. Plant the seed in spring. Plant the seat in spring after rain.");
    s["steps"] = json!(steps);
    doc("portrait", vec![s], json!([]))
}

/// Twelve sentence cards in one layout (word, phonetic line, meaning), a corner brand, a title.
fn cards_doc(n: usize, card_ms: u64) -> Breakdown {
    let mut shots = vec![shot(1, 0, 3000, "start", vec![item("Word Club", "title", 0.4, 0.4, 0.15)], "")];
    let mut rows = Vec::new();
    for k in 0..n {
        let start = 3000 + k as u64 * card_ms;
        let lesson = (k / 5 + 1).to_string();
        let line = format!("Sentence number {k} is here.");
        let said = if k == 3 { format!("number 3 is here. {line} {line} Sentence number") } else { format!("{line} {line}") };
        shots.push(shot(k + 2, start, start + card_ms, "cut", vec![
            item(&lesson, "label", 0.03, 0.04, 0.04),
            item("Word Club", "watermark", 0.85, 0.04, 0.05),
            item(&line, "title", 0.15, 0.3, 0.12),
            item(&format!("/ˈsentəns {k}/"), "body", 0.3, 0.5, 0.07),
            item(&format!("第{k}句。"), "body", 0.3, 0.68, 0.1),
        ], &said));
        let mut sl = json!({"id": "A", "slots": [lesson, "Word Club", line, format!("/ˈsentəns {k}/"), format!("第{k}句。")]});
        sl["slots"] = sl["slots"].clone();
        shots.last_mut().unwrap()["layout"] = sl;
        rows.push(k + 2);
    }
    let slot = |name: &str, kind: &str| json!({"name": name, "kind": kind, "x": 0.1, "y": 0.1, "w": 0.5, "h": 0.1, "size": 0.1, "filled": n});
    let layouts = json!([{"id": "A", "shots": rows, "slots": [slot("label", "label"), slot("watermark", "watermark"), slot("title", "title"), slot("body 1", "body"), slot("body 2", "body")]}]);
    doc("landscape", shots, layouts)
}

// ---------------------------------------------------------------------------------------------
// The outline

#[test]
fn watermarks_captions_and_unreadable_text_are_dropped_and_counted() {
    let mut caption = item("and that is all", "caption", 0.2, 0.85, 0.04);
    caption["matches_speech"] = json!(true);
    let mut faint = item("x7", "body", 0.5, 0.6, 0.03);
    faint["seen"] = json!(1);
    faint["confidence"] = json!(0.3);
    let d = doc("landscape", vec![shot(1, 0, 4000, "start", vec![
        item("Big title", "title", 0.2, 0.3, 0.1), item("MyChannel", "watermark", 0.9, 0.03, 0.03), caption, faint, item("…", "label", 0.1, 0.9, 0.02),
    ], "and that is all")], json!([]));
    let o = outline(&d);
    let texts: Vec<&str> = o.scenes[0].texts.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(texts, ["Big title"]);
    assert_eq!((o.cleaning["R1"].count, o.cleaning["R2"].count, o.cleaning["R3"].count), (1, 1, 2));
    assert_eq!(o.cleaning["R1"].examples, ["MyChannel"]);
}

#[test]
fn words_wrapped_onto_a_phonetic_line_go_back_to_the_title() {
    let d = doc("landscape", vec![shot(1, 0, 9000, "cut", vec![
        item("Could you carry this for", "title", 0.15, 0.26, 0.13),
        item("ME. /kʊd ju ˈkæri ðɪs fɔr mi./", "body", 0.27, 0.44, 0.08),
        item("kvd ju kæri./", "body", 0.27, 0.55, 0.06),
    ], "this for me")], json!([]));
    let o = outline(&d);
    let s = &o.scenes[0];
    assert_eq!(s.texts[0].text, "Could you carry this for me.", "an all-capitals word after a sentence-case line is lowered");
    assert_eq!(s.texts[1].text, "/kʊd ju ˈkæri ðɪs fɔr mi./");
    assert!(s.texts[1].phonetic && s.texts[2].phonetic, "one slash is enough");
    assert_eq!(o.cleaning["R4"].count, 1);
    // The speech was half the line: the narration is the line (S3).
    assert_eq!(s.speech.as_deref(), Some("Could you carry this for me."));
}

#[test]
fn unreliable_speech_is_unknown_not_empty() {
    let mut s = shot(1, 0, 5000, "start", vec![item("Title", "title", 0.2, 0.3, 0.1)], "");
    s["speech"]["unreliable"] = json!(true);
    let o = outline(&doc("landscape", vec![s], json!([])));
    assert_eq!(o.scenes[0].speech, None);
    assert_eq!(o.cleaning["S1"].count, 1);
}

#[test]
fn the_screen_wording_corrects_names_but_not_ocr_lookalikes() {
    // Names: the speech has 李明 heard as 李名 and 回家 as 会家; 日 on screen is recognition's
    // misreading of 曰, which the speech has right.
    let (fixed, learned) = outline::screen_wording_for_test("李名问老师 师曰 今天早一点会家", &["李明问老师。师日：今天早一点回家。"]);
    assert_eq!(fixed, "李明问老师。师曰：今天早一点回家。");
    assert!(learned.contains(&("李名".to_string(), "李明".to_string())), "{learned:?}");
    // A correction learned in one scene is applied where the screen does not show the name.
    assert_eq!(outline::apply_learned_for_test("后来李名又问", &learned), "后来李明又问");
    // Latin: `|` and l for I are recognition's, the speech keeps its words.
    let (fixed, _) = outline::screen_wording_for_test("so I didn't open the window today", &["so |didn't open the window today 所以今天没开窗。"]);
    assert_eq!(fixed, "so I didn't open the window today");
    let (fixed, _) = outline::screen_wording_for_test("Mei Ling asked the teacher for the key", &["Mei-Lin asked the teacher for the key."]);
    assert_eq!(fixed, "Mei-Lin asked the teacher for the key.");
    // Too different: left alone.
    let (fixed, _) = outline::screen_wording_for_test("today we talk about cooking rice", &["A history of bread"]);
    assert_eq!(fixed, "today we talk about cooking rice");
}

#[test]
fn a_read_out_line_counts_its_readings_and_drops_the_neighbours_half() {
    let line = "Where does the green bus stop?";
    let next = "Where did the red train go?";
    // A piece of this line at the start (the rest fell before the cut) is one more reading; the
    // start of the next card's line at the end is dropped.
    let r = read_out("stop? Where does the green bus stop? Where does the green bus stop? Where did the red", line, Some("Who owns this bike?"), Some(next));
    assert_eq!(r, ReadOut::Line { times: 3, dropped: vec!["where did the red".into()] });
    // Only a piece heard: the line once.
    assert_eq!(read_out("bring an umbrella.", "Please remember to bring an umbrella.", None, None), ReadOut::Line { times: 1, dropped: vec![] });
    // Free speech about the line is not a read-out.
    assert_eq!(read_out("Today I want to tell you why this matters so much to me", line, None, None), ReadOut::No);
}

#[test]
fn cards_in_a_layout_get_their_slots_cleaned_and_their_speech_rebuilt() {
    let o = outline(&cards_doc(6, 10_000));
    let card = &o.scenes[4]; // k = 3, whose speech has drifted pieces at both ends
    assert_eq!(card.layout.as_deref(), Some("A"));
    assert!(!card.slots.contains_key("watermark"), "{:?}", card.slots);
    assert_eq!(card.slots["title"], "Sentence number 3 is here.");
    assert_eq!(card.speech.as_deref(), Some("Sentence number 3 is here. Sentence number 3 is here. Sentence number 3 is here."));
    assert!(o.cleaning.contains_key("S3"));
    assert_eq!(o.cleaning["R1"].count, 6);
}

#[test]
fn steps_keep_their_times_and_their_speech_takes_the_screen_wording() {
    let o = outline(&rows_doc());
    let s = &o.scenes[0];
    assert_eq!(s.steps.len(), 3);
    assert_eq!((s.steps[1].start_ms, s.steps[1].end_ms), (5000, 8000));
    assert_eq!(s.steps[2].speech, "Plant the seed in spring after rain.");
}

// ---------------------------------------------------------------------------------------------
// The mapping

#[test]
fn shapes_pick_library_scenes_by_the_content() {
    let lib = library();
    let one = |texts: Vec<Value>, last: bool| {
        let o = outline(&doc("landscape", vec![shot(1, 0, 5000, "start", texts, "")], json!([])));
        shape_of(&o.scenes[0], last)
    };
    assert_eq!(one(vec![item("Chapter one", "title", 0.3, 0.4, 0.1)], false), Shape::Title);
    assert_eq!(one(vec![item("Chapter one", "title", 0.3, 0.4, 0.1), item("Where it begins", "body", 0.3, 0.6, 0.05)], false), Shape::TitleBody);
    assert_eq!(one(vec![item("“Make it simple, but not simpler.”", "title", 0.2, 0.3, 0.07), item("— A. Einstein", "body", 0.2, 0.6, 0.04)], false), Shape::Quote);
    assert_eq!(one(vec![item("72%", "title", 0.3, 0.3, 0.2), item("of people agree", "body", 0.3, 0.6, 0.05)], false), Shape::Number);
    let long = "A paragraph that goes on for quite a while, longer than any card or headline would be, so it is read as a page of text rather than a title.";
    assert_eq!(one(vec![item("Heading", "title", 0.06, 0.04, 0.1), item(long, "body", 0.2, 0.2, 0.06)], false), Shape::Slide);
    assert_eq!(one(vec![item("Thanks for watching", "title", 0.3, 0.3, 0.1), item("Subscribe", "body", 0.4, 0.6, 0.05)], true), Shape::Ending);
    // "follow" inside a slide's sentence is not an ending, nor is a word that only contains "like".
    assert_eq!(one(vec![item("They should always follow their words", "title", 0.3, 0.3, 0.1), item("Unlikely", "body", 0.4, 0.6, 0.05)], true), Shape::TitleBody);
    assert_eq!(one(vec![], false), Shape::NoText);
    assert_eq!(one(vec![item("THE PROBLEM", "label", 0.4, 0.18, 0.03), item("Most tea is brewed too hot and too long", "title", 0.15, 0.4, 0.08)], false), Shape::Statement);
    assert_eq!(Shape::TitleBody.template(Format::Portrait), "feature-stack");
    for shape in [Shape::StepRows, Shape::Statement, Shape::Card, Shape::Slide, Shape::Quote, Shape::Number, Shape::Ending, Shape::TitleBody, Shape::Title] {
        for f in Format::ALL {
            assert!(lib.iter().any(|t| t.meta.id == shape.template(f) && t.supports(f)), "{shape:?} {f:?}");
        }
    }
}

#[test]
fn text_is_shortened_at_a_boundary_and_translations_split() {
    assert_eq!(fit_text("Short.", 10), ("Short.".into(), false));
    let (t, cut) = fit_text("First sentence here. Second sentence is much longer than that.", 40);
    assert_eq!((t.as_str(), cut), ("First sentence here.…", true));
    let (t, _) = fit_text("one two three four five six seven", 20);
    assert!(t.chars().count() <= 20 && t.ends_with('…') && !t.contains("thr…"), "{t}");
    assert_eq!(split_translation("I watered the plants. 我给花浇了水。"), ("I watered the plants.".into(), Some("我给花浇了水。".into())));
    assert_eq!(split_translation("李明问老师"), ("李明问老师".into(), None));
}

#[test]
fn rows_highlighted_in_turn_become_one_rows_scene() {
    let lib = library();
    let o = outline(&rows_doc());
    let maps = map::map_by_rules(&o, &lib, Format::Portrait);
    assert_eq!(maps.len(), 1);
    let m = &maps[0];
    assert_eq!((m.shape, m.template.as_str()), (Shape::StepRows, "highlight-rows"));
    assert_eq!(m.values["title"], "Growing a sentence");
    assert_eq!(m.values["row_2"], "Plant the seed in spring.");
    assert_eq!(m.values["note_2"], "春天种下种子。");
    assert_eq!(m.values["row_4"], "", "an empty row: left out whole when filled");
    assert!(m.left_out.is_empty(), "{:?}", m.left_out);
}

// ---------------------------------------------------------------------------------------------
// Building

#[test]
fn a_shot_with_steps_is_one_scene_whose_rows_light_up_at_the_steps_times() {
    let lib = library();
    let o = outline(&rows_doc());
    let maps = map::map_by_rules(&o, &lib, Format::Portrait);
    let made = build::timeline(&o, &maps, &lib, 0..1);
    build::check(&made.timeline).unwrap();
    let scenes = made.timeline["scenes"].as_array().unwrap();
    assert_eq!(scenes.len(), 1);
    let s = &scenes[0];
    assert_eq!(s["duration_ms"], 14000);
    assert!(s.get("transition_in").is_none(), "the first scene");
    assert_eq!(s["narration"]["text"], "Plant the seed. Plant the seed in spring. Plant the seed in spring after rain.");
    let layer = |id: &str| s["layers"].as_array().unwrap().iter().find(|l| l["id"] == id).cloned();
    let hl = layer("step-2-hl").expect("row 2's highlight");
    assert_eq!((hl["start_ms"].as_u64(), hl["end_ms"].as_u64()), (Some(5000), Some(8000)));
    assert!(layer("step-3-text").is_some() && layer("step-4-text").is_none() && layer("step-4-num").is_none(), "rows without a step are gone");
    // Colors fitted to the reference: its background, its accent.
    assert_eq!(layer("bg").unwrap()["fill"], "#e9e4f5");
    assert_eq!(layer("bar").unwrap()["fill"], "#d63384");
}

#[test]
fn each_rows_highlight_follows_its_sentence_in_the_new_narration() {
    let lib = library();
    let o = outline(&rows_doc());
    let maps = map::map_by_rules(&o, &lib, Format::Portrait);
    let made = build::timeline(&o, &maps, &lib, 0..1);
    let s = &made.timeline["scenes"][0];
    let hl = |s: &Value, n: usize| s["layers"].as_array().unwrap().iter().find(|l| l["id"] == format!("step-{n}-hl")).cloned().unwrap();
    assert_eq!(hl(s, 1)["cue"], "Plant the seed.");
    assert_eq!(hl(s, 2)["cue"], "Plant the seed in spring.");
    assert!(s["layers"].as_array().unwrap().iter().filter(|l| l.get("cue").is_some()).all(|l| l["id"].as_str().unwrap().ends_with("-hl")), "only the highlights follow the words");
    // A new voice, slower than the reference: 600 ms a word from 0.5 s.
    let said = s["narration"]["text"].as_str().unwrap();
    let words: Vec<(String, u64, u64)> = said.split_whitespace().enumerate().map(|(k, w)| (w.to_string(), 500 + k as u64 * 600, 1000 + k as u64 * 600)).collect();
    let mut scene: vimmer_dsl::Scene = serde_json::from_value(s.clone()).unwrap();
    assert_eq!(vimmer_dsl::cue_timing::time_cued_layers(&mut scene, &words), Ok(3));
    let moved = serde_json::to_value(&scene).unwrap();
    // Sentences start at words 0, 3 and 8 (the third misheard in the reference, said right now).
    assert_eq!([1, 2, 3].map(|n| hl(&moved, n)["start_ms"].as_u64().unwrap()), [350, 2150, 5150]);
    assert_eq!(hl(&moved, 1)["end_ms"].as_u64(), Some(2150), "a row's highlight ends as the next one starts");
}

#[test]
fn time_steps_clamps_to_the_scene() {
    let mut s = json!({"layers": [{"id": "step-1-hl", "start_ms": 0, "end_ms": 10}, {"id": "step-1-text"}, {"id": "step-2-hl", "end_ms": 5}, {"id": "bg"}]});
    build::time_steps(&mut s, &[(5000, 99_000)], 6000);
    let ids: Vec<&str> = s["layers"].as_array().unwrap().iter().map(|l| l["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["step-1-hl", "step-1-text", "bg"]);
    assert_eq!((s["layers"][0]["start_ms"].as_u64(), s["layers"][0]["end_ms"].as_u64()), (Some(5000), Some(6000)));
}

#[test]
fn cards_sharing_a_layout_are_instances_of_one_master() {
    let lib = library();
    let o = outline(&cards_doc(6, 10_000));
    let maps = map::map_by_rules(&o, &lib, Format::Landscape);
    assert!(maps[1..].iter().all(|m| m.template == "phrase-card"), "{:?}", maps.iter().map(|m| &m.template).collect::<Vec<_>>());
    assert_eq!(maps[2].values["phrase"], "Sentence number 1 is here.");
    assert_eq!(maps[2].values["sound"], "/ˈsentəns 1/");
    assert_eq!(maps[2].values["meaning"], "第1句。");
    assert_eq!(maps[2].values["tag"], "1");
    let made = build::timeline(&o, &maps, &lib, 0..o.scenes.len());
    build::check(&made.timeline).unwrap();
    let masters = made.timeline["components"]["scenes"].as_array().unwrap();
    assert_eq!(masters.len(), 1, "one design for every card");
    let scenes = made.timeline["scenes"].as_array().unwrap();
    assert_eq!(scenes.len(), 7);
    assert!(scenes[1..].iter().all(|s| s["master"] == masters[0]["id"]));
    assert_eq!(scenes[2]["values"]["phrase"], "Sentence number 1 is here.");
    assert_eq!(scenes[2]["overrides"]["duration_ms"], 10_000);
    assert!(scenes[2]["overrides"]["transition_in"].is_null(), "a cut");
    // Derived, every card shows its own sentence in the master's design.
    let mut derived = made.timeline.clone();
    vimmer_dsl::components::materialize(&mut derived).unwrap();
    let phrase = |k: usize| derived["scenes"][k]["layers"].as_array().unwrap().iter().find(|l| l["id"] == "phrase").unwrap()["text"].clone();
    assert_eq!(phrase(5), "Sentence number 4 is here.");
}

#[test]
fn a_reference_over_ten_minutes_is_built_in_parts_ending_at_a_new_lesson() {
    // 3 s title + 80 cards of 12 s = 963 s.
    let o = outline(&cards_doc(80, 12_000));
    let all = parts(&o, build::DEFAULT_PART_MS);
    assert!(all.len() >= 2, "{all:?}");
    assert_eq!(all[0].start, 0);
    assert_eq!(all.last().unwrap().end, o.scenes.len(), "every scene is in a part");
    for w in all.windows(2) {
        assert_eq!(w[0].end, w[1].start, "no gap, no overlap");
    }
    for r in &all {
        let total: u64 = o.scenes[r.clone()].iter().map(|s| s.duration_ms).sum();
        assert!(total <= build::DEFAULT_PART_MS, "{total}");
    }
    // The first part ends where the lesson label changes (cards 5, 10, ... start a lesson).
    let first_next = &o.scenes[all[0].end];
    let before = &o.scenes[all[0].end - 1];
    assert_ne!(first_next.slots.get("label"), before.slots.get("label"));
    // Each part builds and checks; the table has every row.
    let lib = library();
    let maps = map::map_by_rules(&o, &lib, Format::Landscape);
    let made = build::timeline(&o, &maps, &lib, all[1].clone());
    build::check(&made.timeline).unwrap();
    assert!(made.failed.is_empty(), "{:?}", made.failed);
    let csv = build::rows_csv(&o, &maps, &all);
    assert_eq!(csv.lines().count(), o.scenes.len() + 1);
    assert!(csv.lines().nth(1).unwrap().starts_with("1,1,"));
}

#[test]
fn long_text_is_made_smaller_to_fit_its_place() {
    let scene = json!({"layers": [
        {"id": "a", "kind": "text", "x": 0.1, "y": 0.1, "width": 0.3, "height": 0.1, "font_size": 0.05, "text": "a fairly long line of words that will not fit in two lines here"},
        {"id": "b", "kind": "text", "x": 0.1, "y": 0.5, "width": 0.8, "height": 0.1, "font_size": 0.05, "text": "short"},
    ]});
    let changes = fit::shrink(&scene, (1920, 1080));
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].0, "a");
    assert!(changes[0].1 < 0.05);
    assert_eq!(fit::lines("你好世界", 100.0, 250.0), 2);
    assert_eq!(fit::lines("one two", 100.0, 1000.0), 1);
}

#[test]
fn the_project_folder_opens_as_a_project() {
    let lib = library();
    let o = outline(&rows_doc());
    let maps = map::map_by_rules(&o, &lib, Format::Portrait);
    let all = parts(&o, build::DEFAULT_PART_MS);
    let made = build::timeline(&o, &maps, &lib, all[0].clone());
    let dir = std::env::temp_dir().join(format!("vimmer-remake-project-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let report = Report { source: o.source.clone(), part: 1, parts: 1, scenes: vec![1], built: made.built.clone(), mappings: maps.clone(), failed: vec![], mapped_by: "rules".into(), cleaning: json!({}) };
    rm::write_project(&dir, "Made up", &made, &lib, &o, &report, "x\n", &[], false).unwrap();
    let meta: Value = serde_json::from_str(&fs::read_to_string(dir.join("project.json")).unwrap()).unwrap();
    assert_eq!((meta["schema"].as_str(), meta["orientation"].as_str(), meta["origin"].as_str()), (Some("vimmer-project/1"), Some("portrait"), Some("generated")));
    assert_eq!(meta["durationMs"], 14000);
    let tl: vimmer_dsl::VideoTimeline = serde_json::from_str(&fs::read_to_string(dir.join("timeline.json")).unwrap()).unwrap();
    assert_eq!(tl.scenes.len(), 1);
    assert!(dir.join("source/outline.json").is_file() && dir.join("assets").is_dir() && dir.join("renders").is_dir());
    // Not over a folder with something else in it; over its own remake only with `replace`.
    assert!(rm::write_project(&dir, "Again", &made, &lib, &o, &report, "x\n", &[], false).unwrap_err().contains("--replace"));
    rm::write_project(&dir, "Again", &made, &lib, &o, &report, "x\n", &[], true).unwrap();
    let summary = rm::summary(&o, &maps, &made, &lib, 1, &all);
    assert!(summary.contains("Rows in turn (highlight-rows), 3 steps timed"), "{summary}");
    fs::remove_dir_all(&dir).unwrap();
}

// ---------------------------------------------------------------------------------------------
// The model's mapping

#[test]
fn the_message_is_text_only_and_sends_each_layout_once_with_sample_rows() {
    let lib = library();
    let o = outline(&cards_doc(40, 10_000));
    let rules = map::map_by_rules(&o, &lib, Format::Landscape);
    let units = remake_ai::units(&o);
    assert_eq!(units.iter().map(|u| u.id.as_str()).collect::<Vec<_>>(), ["scene 1", "layout A"]);
    assert_eq!(units[1].scenes.len(), 40);
    let msg = remake_ai::message(&o, &rules, &lib, &units);
    assert_eq!(msg.matches("- row (scene").count(), remake_ai::SAMPLE_ROWS, "{msg}");
    assert!(msg.contains("40 scenes share layout A"));
    assert!(!msg.contains("Sentence number 30"), "only sample rows");
    assert!(!msg.contains("frames/") && !msg.contains(".jpg") && !msg.contains("made-up.mp4"), "no file names or pictures");
    assert!(!msg.contains("- opening-title:") && msg.contains("- phrase-card:"), "scenes that need a picture are not offered");
    let est = remake_ai::estimate(&msg, units.len(), &MapOptions::default()).unwrap();
    assert!(est.usd > 0.0 && est.usd < 0.1, "{est:?}");
}

fn reply(v: Value) -> Reply {
    serde_json::from_value(v).unwrap()
}

#[test]
fn a_reply_is_checked_choice_by_choice_and_falls_back_to_the_rules() {
    let lib = library();
    let o = outline(&cards_doc(4, 10_000));
    let rules = map::map_by_rules(&o, &lib, Format::Landscape);
    let units = remake_ai::units(&o);
    let r = reply(json!({
        "units": [
            {"unit": "scene 1", "role": "intro", "scene": "opening-title", "note": "needs a picture"},
            {"unit": "layout A", "role": "example", "scene": "statement", "note": ""},
            {"unit": "scene 99", "role": "hook", "scene": "chapter", "note": ""},
        ],
        "fills": [
            {"unit": "layout A", "slot": "statement", "from": "title", "text": ""},
            {"unit": "layout A", "slot": "label", "from": "label", "text": ""},
            {"unit": "layout A", "slot": "colour", "from": "title", "text": ""},
            {"unit": "layout A", "slot": "label", "from": "body 9", "text": ""},
        ]
    }));
    let a = remake_ai::accept(&o, &rules, &lib, &units, &r, "claude-test");
    assert_eq!(a.taken, 1);
    assert_eq!(a.missing, ["scene 1"]);
    assert_eq!(a.maps[0], rules[0], "a scene with no usable choice keeps the rules' mapping");
    assert!(a.rejected.iter().any(|x| x.contains("`opening-title` is not one of the library scenes offered")), "{:?}", a.rejected);
    assert!(a.rejected.iter().any(|x| x.contains("`scene 99` is not a unit")));
    assert!(a.rejected.iter().any(|x| x.contains("`colour` is not a text slot of statement")));
    assert!(a.rejected.iter().any(|x| x.contains("`body 9` is not one of its fields")));
    // The layout's mapping fills every row the same way.
    for k in 1..5 {
        let m = &a.maps[k];
        assert_eq!((m.template.as_str(), m.role.as_deref(), m.by.as_str()), ("statement", Some("example"), "claude-test"));
        assert_eq!(m.values["statement"], o.scenes[k].slots["title"].as_str());
    }
    // A role outside the list is turned down, the choice is still taken; a long text is refused.
    let r = reply(json!({"units": [{"unit": "scene 1", "role": "teaser", "scene": "chapter", "note": ""}],
                         "fills": [{"unit": "scene 1", "slot": "title", "from": "", "text": "x".repeat(80)}]}));
    let a = remake_ai::accept(&o, &rules, &lib, &units, &r, "m");
    assert_eq!((a.maps[0].role.clone(), a.maps[0].template.as_str()), (None, "chapter"));
    assert!(a.rejected.iter().any(|x| x.contains("role `teaser`")) && a.rejected.iter().any(|x| x.contains("at most 36 fit")), "{:?}", a.rejected);
}

const FAKE_PYTHON: &str = r#"#!/bin/sh
dir=$(dirname "$0")
n=$(cat "$dir/count" 2>/dev/null || echo 0)
n=$((n + 1))
echo "$n" > "$dir/count"
while [ $# -gt 0 ]; do
  if [ "$1" = "--request" ]; then cp "$2" "$dir/request-$n.json"; fi
  shift
done
if [ -f "$dir/reply-$n.json" ]; then cat "$dir/reply-$n.json"; else exit 3; fi
"#;

fn fake_helper(name: &str) -> (PathBuf, LlmHelper) {
    let dir = std::env::temp_dir().join(format!("vimmer-remake-ai-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let python = dir.join("python");
    fs::write(&python, FAKE_PYTHON).unwrap();
    fs::set_permissions(&python, fs::Permissions::from_mode(0o755)).unwrap();
    let mut helper = LlmHelper::locate(Some(&python)).unwrap();
    helper.dir = dir.join("helper");
    (dir, helper)
}

fn answer(dir: &Path, n: u32, body: Value) {
    let out = json!({"ok": true, "reply_json": body.to_string(), "model": "claude-sonnet-5-5", "stop_reason": "end_turn", "warnings": [],
        "usage": {"input_tokens": 3000, "output_tokens": 800, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0, "cost_usd": 0.02}});
    fs::write(dir.join(format!("reply-{n}.json")), out.to_string()).unwrap();
}

#[test]
fn what_is_turned_down_is_sent_back_once_then_kept_or_left_to_the_rules() {
    let lib = library();
    let o = outline(&cards_doc(3, 10_000));
    let rules = map::map_by_rules(&o, &lib, Format::Landscape);
    let (dir, helper) = fake_helper("retry");
    answer(&dir, 1, json!({"units": [{"unit": "scene 1", "role": "intro", "scene": "nope", "note": ""},
                                      {"unit": "layout A", "role": "example", "scene": "phrase-card", "note": ""}],
                           "fills": [{"unit": "layout A", "slot": "phrase", "from": "title", "text": ""}]}));
    answer(&dir, 2, json!({"units": [{"unit": "scene 1", "role": "intro", "scene": "chapter", "note": ""}],
                           "fills": [{"unit": "scene 1", "slot": "title", "from": "title 1", "text": ""}]}));
    let got = remake_ai::map_with_model(&helper, &o, &rules, &lib, &MapOptions::default(), &dir.join("work"), &Limits::none(), true).unwrap();
    assert_eq!(got.attempts.len(), 2);
    assert!(got.accepted.rejected.is_empty() && got.accepted.missing.is_empty(), "{:?}", got.accepted);
    assert_eq!(got.accepted.maps[0].template, "chapter");
    assert_eq!(got.accepted.maps[0].role.as_deref(), Some("intro"));
    assert_eq!(got.accepted.maps[1].template, "phrase-card");
    assert!((got.usage.cost_usd - 0.04).abs() < 1e-9);
    // The retry carried the reason and the first reply.
    let second: Value = serde_json::from_str(&fs::read_to_string(dir.join("request-2.json")).unwrap()).unwrap();
    assert!(second["history"][0]["feedback"].as_str().unwrap().contains("`nope` is not one of the library scenes offered"));
    assert_eq!(second["message"], remake_ai::message(&o, &rules, &lib, &remake_ai::units(&o)), "the same message, shown before");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn failures_say_why_and_send_nothing_without_a_key() {
    let lib = library();
    let o = outline(&cards_doc(2, 10_000));
    let rules = map::map_by_rules(&o, &lib, Format::Landscape);
    let (dir, helper) = fake_helper("fail");
    let err = remake_ai::map_with_model(&helper, &o, &rules, &lib, &MapOptions::default(), &dir.join("work"), &Limits::none(), false).unwrap_err();
    assert_eq!(err.kind, FailureKind::NoApiKey);
    assert!(!dir.join("count").exists(), "the helper never ran");
    fs::write(dir.join("reply-1.json"), json!({"ok": false, "error": {"kind": "overloaded", "message": "try later"}}).to_string()).unwrap();
    let err = remake_ai::map_with_model(&helper, &o, &rules, &lib, &MapOptions::default(), &dir.join("work"), &Limits::none(), true).unwrap_err();
    assert_eq!(err.kind, FailureKind::Api("overloaded".into()));
    // A reply with nothing usable in it, twice: invalid.
    fs::remove_file(dir.join("count")).unwrap();
    answer(&dir, 1, json!({"units": [], "fills": []}));
    answer(&dir, 2, json!({"units": [], "fills": []}));
    let err = remake_ai::map_with_model(&helper, &o, &rules, &lib, &MapOptions::default(), &dir.join("work"), &Limits::none(), true).unwrap_err();
    assert_eq!(err.kind, FailureKind::Invalid);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn roles_are_named_by_the_layout_slots_not_by_guess() {
    // `Role` is only title, body, label: watermarks and captions never reach the outline.
    let o = outline(&cards_doc(2, 10_000));
    assert!(o.scenes.iter().flat_map(|s| &s.texts).all(|t| matches!(t.role, Role::Title | Role::Body | Role::Label)));
}

#[test]
fn a_shot_shorter_than_the_library_scene_squeezes_its_animation() {
    let lib = library();
    let d = doc("landscape", vec![
        shot(1, 0, 2500, "start", vec![item("Short", "title", 0.3, 0.3, 0.1), item("and quick", "body", 0.3, 0.6, 0.05)], ""),
        shot(2, 2500, 4000, "cut", vec![item("“Brief words, said fast.”", "title", 0.2, 0.3, 0.07), item("— Someone", "body", 0.2, 0.6, 0.04)], ""),
    ], json!([]));
    let o = outline(&d);
    let maps = map::map_by_rules(&o, &lib, Format::Landscape);
    let made = build::timeline(&o, &maps, &lib, 0..2);
    build::check(&made.timeline).unwrap();
    assert_eq!(made.timeline["scenes"][0]["duration_ms"], 2500);
    let mut s = json!({"duration_ms": 6000, "layers": [{"id": "a", "start_ms": 3000, "keyframes": [{"at_ms": 6000}]}]});
    build::squeeze(&mut s, 6000, 3000);
    assert_eq!((s["layers"][0]["start_ms"].as_u64(), s["layers"][0]["keyframes"][0]["at_ms"].as_u64()), (Some(1500), Some(3000)));
}

#[test]
fn a_remade_scene_never_shows_the_librarys_example_text() {
    let lib = library();
    // Card 2 has no lesson label and no second meaning.
    let mut d = cards_doc(3, 10_000);
    d.shots[2].text.retain(|t| t.text != "1" && !t.text.starts_with('第'));
    if let Some(l) = d.shots[2].layout.as_mut() {
        l.slots[0] = None;
        l.slots[4] = None;
    }
    let o = outline(&d);
    let maps = map::map_by_rules(&o, &lib, Format::Landscape);
    let m = &maps[2];
    assert_eq!(m.values["tag"], "", "optional: empty, not the example `12`");
    assert!(m.examples.contains(&"Meaning".to_string()), "{m:?}");
    assert!(!m.values.contains_key("meaning"));
}
