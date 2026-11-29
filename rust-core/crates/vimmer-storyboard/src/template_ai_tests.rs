//! A model fills a template: what the request carries, what is kept of a reply, the one retry,
//! and failures, with a stand-in helper. No network, no key.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Value};
use vimmer_media::Limits;

use super::*;
use crate::generate::{FailureKind, GenerateFailure, LlmHelper};

/// A template with a short title, a number, an optional unit and a color.
fn tiny() -> Template {
    let t = Template {
        dir: PathBuf::from("/nowhere"),
        meta: serde_json::from_value(json!({
            "schema": template::SCHEMA, "id": "tiny", "name": "Tiny", "description": "A three-second card.",
            "orientation": "landscape", "duration_s": 3, "guidance": "Keep it plain.",
            "slots": [
                {"id": "title", "label": "Title", "kind": "text", "max": 10, "example": "Hello", "hint": "The headline."},
                {"id": "count", "label": "Count", "kind": "number", "min": 0, "max": 100, "example": 42},
                {"id": "unit", "label": "Unit", "kind": "text", "max": 4, "example": "%", "required": false},
                {"id": "tint", "label": "Tint", "kind": "color", "example": "#ff0000"},
            ],
        }))
        .unwrap(),
        timeline: json!({"fps": 30, "resolution": {"width": 1920, "height": 1080}, "subtitles": [],
            "scenes": [{"id": "a", "duration_ms": 3000, "text": "{{title}}", "highlights": [], "image": null, "motion": "static", "audio": null,
                "layers": [{"id": "n", "kind": "counter", "x": 0.1, "y": 0.1, "width": 0.5, "to": "{{count}}", "suffix": "{{unit}}", "color": "{{tint}}"}]}]}),
    };
    t.check().unwrap();
    t
}

fn shipped() -> Template {
    template::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../templates/product-intro")).unwrap()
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
if [ -f "$dir/reply-$n.json" ]; then cat "$dir/reply-$n.json"; elif [ -f "$dir/reply-last.json" ]; then cat "$dir/reply-last.json"; else exit 3; fi
"#;

struct Fixture {
    dir: PathBuf,
    helper: LlmHelper,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("vimmer-fill-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let python = dir.join("python");
        fs::write(&python, FAKE_PYTHON).unwrap();
        fs::set_permissions(&python, fs::Permissions::from_mode(0o755)).unwrap();
        let mut helper = LlmHelper::locate(Some(&python)).unwrap();
        helper.dir = dir.join("helper");
        Self { dir, helper }
    }

    /// The helper's `n`th answer (`None`: every later one): a model reply of `values` and `note`.
    fn reply(&self, n: Option<u32>, values: Value, note: &str) {
        let body = json!({"values": values, "note": note}).to_string();
        self.raw(n, json!({"ok": true, "reply_json": body, "model": "claude-sonnet-5-5", "stop_reason": "end_turn", "warnings": [],
            "usage": {"input_tokens": 1500, "output_tokens": 600, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0, "cost_usd": 0.009}}));
    }

    fn raw(&self, n: Option<u32>, out: Value) {
        let name = n.map_or("reply-last.json".to_string(), |n| format!("reply-{n}.json"));
        fs::write(self.dir.join(name), out.to_string() + "\n").unwrap();
    }

    fn runs(&self) -> u32 {
        fs::read_to_string(self.dir.join("count")).map_or(0, |s| s.trim().parse().unwrap())
    }

    fn request(&self, n: u32) -> Value {
        serde_json::from_str(&fs::read_to_string(self.dir.join(format!("request-{n}.json"))).unwrap()).unwrap()
    }

    fn run(&self, t: &Template, opts: &FillOptions) -> Result<Filled, GenerateFailure> {
        fill_with_model(&self.helper, t, opts, &self.dir.join("work"), &Limits::none(), true)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn opts() -> FillOptions {
    FillOptions::new("A counter card for our launch: 73 percent of testers kept using it.", Language::En)
}

#[test]
fn values_that_fit_are_accepted_in_one_call() {
    let fx = Fixture::new("ok");
    fx.reply(None, json!({"title": "Launch", "count": 73, "unit": "%"}), "");
    let got = fx.run(&tiny(), &opts()).unwrap();
    assert_eq!(Value::Object(got.values.clone()), json!({"title": "Launch", "count": 73.0, "unit": "%"}));
    assert_eq!(got.rejected, Vec::<String>::new());
    assert_eq!(got.note, None, "an empty note is no note");
    assert_eq!(got.model, "claude-sonnet-5-5");
    assert!((got.usd - 0.009).abs() < 1e-9);
    assert_eq!(got.usage.output_tokens, 600);
    assert_eq!(fx.runs(), 1);
    // What was accepted fills the template.
    tiny().fill(&got.values).unwrap();
    // As the desktop app and `--json` see it.
    let v = serde_json::to_value(&got).unwrap();
    assert_eq!(v["values"]["title"], "Launch");
    assert!(v["note"].is_null());
    assert_eq!(v["usd"], 0.009);
}

#[test]
fn a_value_that_is_too_long_is_sent_back_once_and_the_rest_is_kept() {
    let fx = Fixture::new("retry");
    fx.reply(Some(1), json!({"title": "far too long a title", "count": 73}), "No unit was given.");
    fx.reply(None, json!({"title": "Launch"}), "");
    let got = fx.run(&tiny(), &opts()).unwrap();
    assert_eq!(fx.runs(), 2);
    let second = fx.request(2);
    assert_eq!(second["history"][0]["feedback"], "`title`: Title: is 20 characters; at most 10 fit");
    assert!(second["history"][0]["assistant"].as_str().unwrap().contains("far too long a title"));
    assert_eq!(Value::Object(got.values.clone()), json!({"title": "Launch", "count": 73.0}), "the fixed title, and the count from the first reply");
    assert_eq!(got.rejected, Vec::<String>::new(), "a fixed slot is no longer reported");
    assert_eq!(got.note.as_deref(), Some("No unit was given."), "the first note stands when the correction has none");
    assert_eq!(got.attempts.len(), 2);
    assert!((got.usd - 0.018).abs() < 1e-9, "both calls are counted");
}

#[test]
fn a_value_still_wrong_after_the_retry_is_reported_and_nothing_more_is_sent() {
    let fx = Fixture::new("still");
    fx.reply(Some(1), json!({"title": "far too long a title", "count": 101, "unit": "%"}), "");
    fx.reply(None, json!({"title": "still much too long"}), "");
    let got = fx.run(&tiny(), &opts()).unwrap();
    assert_eq!(fx.runs(), 2, "one retry, never a third call");
    assert_eq!(
        fx.request(2)["history"][0]["feedback"],
        "`title`: Title: is 20 characters; at most 10 fit\n`count`: Count: is 101; the largest allowed is 100"
    );
    assert_eq!(Value::Object(got.values.clone()), json!({"unit": "%"}));
    assert_eq!(
        got.rejected,
        ["Count: is 101; the largest allowed is 100", "Title: is 19 characters; at most 10 fit"],
        "the count's first reason (the correction left it out) and the title's newer one"
    );
}

#[test]
fn a_color_or_an_unknown_key_is_ignored_and_reported_without_a_retry() {
    let fx = Fixture::new("extra");
    fx.reply(None, json!({"title": "Launch", "tint": "#00ff00", "scenes": [], "extra": "x"}), "");
    let got = fx.run(&tiny(), &opts()).unwrap();
    assert_eq!(Value::Object(got.values.clone()), json!({"title": "Launch"}));
    assert_eq!(
        got.rejected,
        ["Tint: only you can set this", "`extra` is not a slot of this template", "`scenes` is not a slot of this template"]
    );
    assert_eq!(fx.runs(), 1, "nothing the model may fill was turned down");
}

#[test]
fn a_blank_value_is_a_slot_left_out_not_the_example() {
    let fx = Fixture::new("blank");
    fx.reply(None, json!({"title": "  ", "count": null, "unit": ""}), "The description gives no number.");
    let got = fx.run(&tiny(), &opts()).unwrap();
    assert_eq!(Value::Object(got.values.clone()), json!({"unit": ""}), "only the optional text may be emptied");
    assert_eq!(got.rejected, Vec::<String>::new());
    assert_eq!(got.note.as_deref(), Some("The description gives no number."));
    assert_eq!(fx.runs(), 1);
}

#[test]
fn a_reply_in_another_shape_gives_no_values() {
    let fx = Fixture::new("shape");
    fx.raw(None, json!({"ok": true, "reply_json": "not json", "model": "claude-sonnet-5-5", "usage": {"cost_usd": 0.001}}));
    let got = fx.run(&tiny(), &opts()).unwrap();
    assert!(got.values.is_empty());
    assert_eq!(got.rejected, ["the reply is not an object of slot values"]);
    assert_eq!(fx.runs(), 1);
}

#[test]
fn nothing_is_sent_for_a_bad_description_an_unknown_model_or_without_a_key() {
    let fx = Fixture::new("input");
    let t = tiny();
    let long = FillOptions::new("x".repeat(MAX_DESCRIPTION_CHARS + 1), Language::En);
    let f = fx.run(&t, &long).unwrap_err();
    assert_eq!(f.kind, FailureKind::Helper);
    assert_eq!(f.message, "the description is longer than 4000 characters");
    assert!(fx.run(&t, &FillOptions::new("  ", Language::En)).unwrap_err().message.contains("description is empty"));
    // Exactly the limit is fine (characters, not bytes).
    assert_eq!(problem(&t, &FillOptions::new("字".repeat(MAX_DESCRIPTION_CHARS), Language::Zh)), None);
    let mut other = opts();
    other.model = "gpt-9".into();
    assert!(fx.run(&t, &other).unwrap_err().message.contains("unknown model gpt-9"));
    let no_key = fill_with_model(&fx.helper, &t, &opts(), &fx.dir.join("w"), &Limits::none(), false).unwrap_err();
    assert_eq!(no_key.kind, FailureKind::NoApiKey);
    assert_eq!(fx.runs(), 0);
}

#[test]
fn helper_error_kinds_pass_through() {
    let fx = Fixture::new("errors");
    let t = tiny();
    for (kind, want) in [
        ("auth", FailureKind::Api("auth".into())),
        ("rate_limit", FailureKind::Api("rate_limit".into())),
        ("refusal", FailureKind::Api("refusal".into())),
        ("connection", FailureKind::Api("connection".into())),
        ("no_api_key", FailureKind::NoApiKey),
        ("sdk_missing", FailureKind::Helper),
        ("usage", FailureKind::Helper),
    ] {
        fx.raw(None, json!({"ok": false, "error": {"kind": kind, "message": format!("it was {kind}")},
            "usage": {"input_tokens": 10, "output_tokens": 0, "cost_usd": 0.0001}}));
        let f = fx.run(&t, &opts()).unwrap_err();
        assert_eq!(f.kind, want);
        assert_eq!(f.message, format!("it was {kind}"));
        assert_eq!(f.attempts.len(), 1);
        assert!((f.usage.cost_usd - 0.0001).abs() < 1e-12, "the failed call's cost is kept");
    }
    // A helper that prints nothing.
    fs::remove_file(fx.dir.join("reply-last.json")).unwrap();
    let f = fx.run(&t, &opts()).unwrap_err();
    assert_eq!(f.kind, FailureKind::Helper);
    assert!(f.message.contains("printed no result"), "{}", f.message);
    // A failure on the retry keeps the first call's cost.
    fx.reply(Some(fx.runs() + 1), json!({"title": "far too long a title"}), "");
    fx.raw(None, json!({"ok": false, "error": {"kind": "rate_limit", "message": "slow down"}}));
    let f = fx.run(&t, &opts()).unwrap_err();
    assert_eq!(f.kind, FailureKind::Api("rate_limit".into()));
    assert_eq!(f.attempts.len(), 2);
    assert!((f.usage.cost_usd - 0.009).abs() < 1e-9);
}

#[test]
fn a_cancelled_run_stops() {
    let fx = Fixture::new("cancel");
    fx.reply(None, json!({"title": "Launch"}), "");
    let limits = Limits { timeout: None, cancelled: Arc::new(|| true) };
    let f = fill_with_model(&fx.helper, &tiny(), &opts(), &fx.dir.join("work"), &limits, true).unwrap_err();
    assert_eq!(f.kind, FailureKind::Cancelled);
}

/// The payload: the template's words, its text and number slots, the description. Nothing else.
#[test]
fn the_request_holds_only_the_templates_slots_and_the_description() {
    let fx = Fixture::new("payload");
    fx.reply(None, json!({"title": "Launch"}), "");
    let mut o = opts();
    o.language = Language::Ja;
    o.description = format!("  {}  ", o.description);
    fx.run(&tiny(), &o).unwrap();
    let req = fx.request(1);
    let keys: Vec<&String> = req.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["description", "effort", "history", "language", "max_tokens", "model", "slots", "template", "timeout_secs"]);
    assert_eq!(req["template"], json!({"id": "tiny", "name": "Tiny", "description": "A three-second card.", "guidance": "Keep it plain."}));
    assert_eq!(req["description"], "A counter card for our launch: 73 percent of testers kept using it.");
    assert_eq!(req["language"], "ja");
    assert_eq!(req["model"], DEFAULT_MODEL);
    assert_eq!(req["effort"], "low");
    assert_eq!(req["history"], json!([]));
    assert_eq!(
        req["slots"],
        json!([
            {"id": "title", "label": "Title", "kind": "text", "hint": "The headline.", "max": 10.0, "min": null, "required": true, "spoken": false, "example": "Hello"},
            {"id": "count", "label": "Count", "kind": "number", "hint": "", "max": 100.0, "min": 0.0, "required": true, "spoken": false, "example": 42},
            {"id": "unit", "label": "Unit", "kind": "text", "hint": "", "max": 4.0, "min": null, "required": false, "spoken": false, "example": "%"},
        ]),
        "the color slot is not shown to the model"
    );
    let text = req.to_string();
    for forbidden in ["tint", "#ff0000", "scenes", "duration_ms", "/nowhere", "/Users", "/tmp", "/var", "base64", "assets/"] {
        assert!(!text.contains(forbidden), "the request contains {forbidden}");
    }
    // The shipped template: the image and the color stay the user's.
    let shipped_req = request(&shipped(), &opts(), &[]).to_string();
    assert!(!shipped_req.contains("hero_image") && !shipped_req.contains("accent_color") && !shipped_req.contains("hero.jpg"));
    assert!(shipped_req.contains("\"spoken\":true"));
}

#[test]
fn a_number_slot_without_an_upper_limit_says_so() {
    let mut t = tiny();
    t.meta.slots[1].max = None;
    assert_eq!(request(&t, &opts(), &[])["slots"][1]["max"], Value::Null);
}

#[test]
fn the_estimate_is_local_and_follows_the_model_and_the_description() {
    let t = shipped();
    let est = estimate(&t, &opts()).unwrap();
    assert_eq!(est.model, "claude-sonnet-5-5");
    assert!(est.input_tokens > PROMPT_TOKENS && est.output_tokens > OUTPUT_TOKENS_BASE);
    assert!(est.usd > 0.005 && est.usd < 0.05, "a fill of product-intro costs a few cents at most: {}", est.usd);
    let mut long = opts();
    long.description = "word ".repeat(700);
    assert!(estimate(&t, &long).unwrap().input_tokens > est.input_tokens + 700);
    let mut o = opts();
    o.model = "claude-haiku-5-5".into();
    assert!(estimate(&t, &o).unwrap().usd < est.usd / 10.0);
    o.model = "claude-opus-5-5".into();
    assert!((estimate(&t, &o).unwrap().usd - est.usd * 2.0).abs() < 1e-5);
    o.model = "gpt".into();
    assert!(estimate(&t, &o).is_err());
    let v = serde_json::to_value(&est).unwrap();
    let keys: Vec<&String> = v.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["inputTokens", "model", "outputTokens", "usd"]);
    eprintln!("product-intro, {}: {} in + {} out, ${}", est.model, est.input_tokens, est.output_tokens, est.usd);
}

#[test]
fn the_prompt_is_embedded_with_its_rules() {
    assert!(crate::generate::FILL_PROMPT.contains("You write the content of a fixed video template."));
    assert!(crate::generate::FILL_SCRIPT.contains("DEFAULT_MODEL = \"claude-sonnet-5-5\""));
    assert!(MODELS.contains(&DEFAULT_MODEL));
    // The estimate's fixed part is about the prompt's real size.
    let tokens = vimmer_media::rough_tokens(crate::generate::FILL_PROMPT);
    assert!(tokens.abs_diff(PROMPT_TOKENS) < 300, "PROMPT_TOKENS is {PROMPT_TOKENS}, the prompt is about {tokens}");
}

/// Two optional points (title + voice line each) after a title: a model fills groups whole.
fn grouped() -> Template {
    let point = |k: u32| json!({"$item": format!("point.{k}"), "id": format!("p{k}"), "duration_ms": 2000, "text": format!("{{{{t{k}}}}}"), "highlights": [], "image": null,
        "motion": "static", "audio": null, "narration": {"voice": null, "text": format!("{{{{say{k}}}}}")}});
    let t = Template {
        dir: PathBuf::from("/nowhere"),
        meta: serde_json::from_value(json!({
            "schema": template::SCHEMA, "id": "grouped", "name": "Grouped", "description": "A title and up to two points.",
            "orientation": "landscape", "duration_s": 6,
            "slots": [
                {"id": "title", "label": "Title", "kind": "text", "max": 10, "example": "Hello"},
                {"id": "t1", "label": "Point 1", "kind": "text", "max": 10, "example": "One"},
                {"id": "say1", "label": "Voice 1", "kind": "text", "max": 30, "example": "Say one", "spoken": true},
                {"id": "t2", "label": "Point 2", "kind": "text", "max": 10, "example": "Two"},
                {"id": "say2", "label": "Voice 2", "kind": "text", "max": 30, "example": "Say two", "spoken": true},
            ],
            "groups": [{"id": "point", "label": "Points", "item": "point", "min": 0, "items": [["t1", "say1"], ["t2", "say2"]]}],
        }))
        .unwrap(),
        timeline: json!({"fps": 30, "resolution": {"width": 1920, "height": 1080}, "subtitles": [],
            "scenes": [{"id": "a", "duration_ms": 2000, "text": "{{title}}", "highlights": [], "image": null, "motion": "static", "audio": null}, point(1), point(2)]}),
    };
    t.check().unwrap();
    t
}

#[test]
fn the_request_carries_the_groups_and_a_reply_may_fill_fewer() {
    let fx = Fixture::new("groups");
    fx.reply(None, json!({"title": "Launch", "t1": "Fast", "say1": "It is fast.", "t2": "", "say2": ""}), "Only one point is given.");
    let got = fx.run(&grouped(), &opts()).unwrap();
    assert_eq!(fx.request(1)["groups"], json!([{"id": "point", "label": "Points", "min": 0, "max": 2, "items": [["t1", "say1"], ["t2", "say2"]]}]));
    assert_eq!(Value::Object(got.values.clone()), json!({"title": "Launch", "t1": "Fast", "say1": "It is fast.", "point": 1}), "one point, counted");
    assert_eq!(fx.runs(), 1);
    let filled = grouped().fill(&got.values).unwrap();
    assert_eq!(filled["scenes"].as_array().unwrap().len(), 2, "the second point is left out, not filled with its example");
    // A request for a template without groups has no such key (unchanged).
    assert!(request(&tiny(), &opts(), &[]).get("groups").is_none());
}

#[test]
fn a_half_written_item_is_sent_back_whole_and_kept_when_corrected() {
    let fx = Fixture::new("half");
    // Point 2's voice line is too long: both of its slots are turned down and asked for again.
    fx.reply(Some(1), json!({"title": "Launch", "t1": "Fast", "say1": "It is fast.", "t2": "Cheap", "say2": "x".repeat(40)}), "");
    fx.reply(None, json!({"say2": "It costs little."}), "");
    let got = fx.run(&grouped(), &opts()).unwrap();
    assert_eq!(fx.runs(), 2);
    let feedback = fx.request(2)["history"][0]["feedback"].as_str().unwrap().to_string();
    assert_eq!(feedback, "`t2`: Point 2: left out, because point 2 is taken whole\n`say2`: Voice 2: is 40 characters; at most 30 fit");
    // The correction gave only the voice line; the title from the first reply stands with it.
    assert_eq!(Value::Object(got.values.clone()), json!({"title": "Launch", "t1": "Fast", "say1": "It is fast.", "t2": "Cheap", "say2": "It costs little.", "point": 2}));
    assert_eq!(got.rejected, Vec::<String>::new());
    // Still wrong after the retry: the whole item is left out and the video has one point.
    let fx = Fixture::new("half-still");
    fx.reply(None, json!({"title": "Launch", "t1": "Fast", "say1": "It is fast.", "t2": "Cheap", "say2": "x".repeat(40)}), "");
    let got = fx.run(&grouped(), &opts()).unwrap();
    assert_eq!(got.values["point"], json!(1));
    assert!(!got.values.contains_key("t2") && !got.values.contains_key("say2"), "{:?}", got.values);
    assert!(got.rejected.iter().any(|r| r.starts_with("Voice 2: is 40")), "{:?}", got.rejected);
}

#[test]
fn a_template_saved_from_a_project_is_filled_like_any_other() {
    use crate::template_save::{apply, build, propose, source_form, Choices, ProjectInfo};
    // The tips list's sample, saved as a template of one's own: up to 8 points, the sample is 5.
    let sample = crate::template::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../templates/tips-list")).unwrap().fill(&Map::new()).unwrap();
    let src = source_form(&sample);
    let p = apply(propose(&src, &ProjectInfo { name: "Coffee".into() }), &Choices::default());
    let mine = build(&src, &p, "coffee", Path::new("/nowhere/coffee")).unwrap();
    let fx = Fixture::new("saved");
    fx.reply(
        None,
        json!({"intro_title": "Better tea at home", "voice_intro": "Three things for better tea.",
            "point_1_headline": "Fresh leaves", "point_1_body": "Old leaves taste flat.", "point_1_narration": "First, buy fresh leaves.",
            "point_2_headline": "Mind the heat", "point_2_body": "Green tea likes 80 °C.", "point_2_narration": "Second, mind the heat.",
            "point_3_headline": "Time it", "point_3_body": "Three minutes, then out.", "point_3_narration": "And third, time it.",
            "point_4_headline": "", "point_4_body": "", "point_4_narration": "", "point_5_headline": "", "point_5_body": "", "point_5_narration": "",
            "point_6_headline": "", "point_6_body": "", "point_6_narration": "", "point_7_headline": "", "point_7_body": "", "point_7_narration": "",
            "point_8_headline": "", "point_8_body": "", "point_8_narration": ""}),
        "",
    );
    let got = fx.run(&mine, &opts()).unwrap();
    // The request lists its slots and its group (2 to 8 points), as for a built-in template.
    let req = fx.request(1);
    assert_eq!(req["groups"][0]["min"], 2);
    assert_eq!(req["groups"][0]["max"], 8);
    assert_eq!(got.values["point"], json!(3));
    let mut filled = mine.fill(&got.values).unwrap();
    vimmer_dsl::components::materialize(&mut filled).unwrap();
    let text = filled.to_string();
    assert_eq!(filled["scenes"].as_array().unwrap().len(), 5);
    assert!(text.contains("Better tea at home") && text.contains("Mind the heat") && text.contains("3 things to know about"));
    // Nothing of the old video's words is left.
    for old in ["Making better coffee", "Buy whole beans", "Weigh, don't scoop", "Five simple things"] {
        assert!(!text.contains(old), "{old} is left");
    }
}
