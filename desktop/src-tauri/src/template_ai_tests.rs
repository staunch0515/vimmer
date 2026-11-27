//! "Fill with AI" in the app, with a stand-in Python (it prints `reply.json` with `@ENV@`
//! replaced by the key it was given). No network, no real key.

use std::fs;
use std::os::unix::fs::PermissionsExt;

use serde_json::json;

use super::*;
use crate::templates::templates_dir;
use vimmer_storyboard::generate::ENV_API_KEY;

const FAKE_PYTHON: &str = r#"#!/bin/sh
dir=$(dirname "$0")
echo run >> "$dir/runs"
while [ $# -gt 0 ]; do
  if [ "$1" = "--request" ]; then cp "$2" "$dir/request.json"; fi
  shift
done
sed "s/@ENV@/$ANTHROPIC_API_KEY/g" "$dir/reply.json"
"#;
const FAKE_KEY: &str = "sk-fake-test-value-000";
const DESCRIPTION: &str = "Tidepool is a budgeting app that sorts every purchase by itself.";

struct Fixture {
    dir: PathBuf,
}

impl Fixture {
    fn new(name: &str, reply: Value) -> Self {
        let dir = std::env::temp_dir().join(format!("vimmer-desktop-fill-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let python = dir.join("python");
        fs::write(&python, FAKE_PYTHON).unwrap();
        fs::set_permissions(&python, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(dir.join("reply.json"), reply.to_string() + "\n").unwrap();
        Self { dir }
    }

    /// A helper answer carrying a model reply of `values` and `note`.
    fn ok(name: &str, values: Value, note: &str) -> Self {
        Self::new(
            name,
            json!({"ok": true, "reply_json": json!({"values": values, "note": note}).to_string(), "model": "claude-sonnet-5-5",
                "stop_reason": "end_turn", "warnings": [],
                "usage": {"input_tokens": 2800, "output_tokens": 900, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0, "cost_usd": 0.0146}}),
        )
    }

    fn env(&self) -> FillEnv {
        let mut helper = LlmHelper::locate(Some(&self.dir.join("python"))).unwrap();
        helper.dir = self.dir.join("files");
        helper.env.set(ENV_API_KEY, FAKE_KEY);
        FillEnv { helper, work_dir: self.dir.join("work") }
    }

    fn runs(&self) -> usize {
        fs::read_to_string(self.dir.join("runs")).map_or(0, |s| s.lines().count())
    }

    fn fill(&self, limits: &Limits) -> Result<FillView, FillError> {
        run_fill(&self.env(), &templates_dir(), "product-intro", DESCRIPTION, "en", None, limits, Some(FAKE_KEY))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn template_values_come_back_for_the_form_with_the_key_scrubbed() {
    let fx = Fixture::ok(
        "ok",
        json!({"product_name": "Tidepool", "tagline": "Budgeting that runs itself", "narration_hook": "Meet Tidepool @ENV@.",
               "accent_color": "#00ff00", "hero_image": "assets/other.jpg", "scenes": []}),
        "No number was given, so the key number is left to you. @ENV@",
    );
    let got = fx.fill(&Limits::none()).unwrap();
    assert_eq!(got.values["product_name"], "Tidepool");
    assert_eq!(got.values["tagline"], "Budgeting that runs itself");
    assert!(!got.values.contains_key("accent_color") && !got.values.contains_key("hero_image"), "colors and files stay the user's");
    assert!(!got.values.contains_key("stat_value"), "a slot the model left out is left for the user");
    assert_eq!(got.rejected, ["Hero image: only you can set this", "Accent color: only you can set this", "`scenes` is not a slot of this template"]);
    assert_eq!(got.model, "claude-sonnet-5-5");
    assert!((got.usd - 0.0146).abs() < 1e-9);
    assert_eq!(fx.runs(), 1);
    // As the editor receives it.
    let v = serde_json::to_value(&got).unwrap();
    let keys: Vec<&String> = v.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["model", "note", "rejected", "usd", "values"]);
    assert!(v["note"].as_str().unwrap().starts_with("No number was given"));
    assert!(!v.to_string().contains(FAKE_KEY), "the key is scrubbed");
    // The accepted values make a project.
    crate::templates::find(&templates_dir(), "product-intro").unwrap().fill(&got.values).unwrap();
    // The request: text only, no key, no path of this machine, no file of the template.
    let req = fs::read_to_string(fx.dir.join("request.json")).unwrap();
    assert!(req.contains(DESCRIPTION) && req.contains("\"language\":\"en\"") && req.contains("claude-sonnet-5-5"));
    assert!(!req.contains(FAKE_KEY) && !req.contains(fx.dir.to_str().unwrap()) && !req.contains(templates_dir().to_str().unwrap()));
    assert!(!req.contains("hero_image") && !req.contains("hero.jpg") && !req.contains("accent_color") && !req.contains("base64"));
}

#[test]
fn template_fill_with_nothing_filled_has_a_null_note_and_empty_values() {
    let fx = Fixture::ok("empty", json!({}), "");
    let got = fx.fill(&Limits::none()).unwrap();
    let v = serde_json::to_value(&got).unwrap();
    assert_eq!(v["values"], json!({}));
    assert_eq!(v["rejected"], json!([]));
    assert!(v["note"].is_null());
}

#[test]
fn template_fill_failures_keep_the_helpers_kind() {
    for kind in ["auth", "rate_limit", "refusal", "connection", "no_api_key"] {
        let fx = Fixture::new(kind, json!({"ok": false, "error": {"kind": kind, "message": format!("it was {kind} for @ENV@")}}));
        let e = fx.fill(&Limits::none()).unwrap_err();
        assert_eq!(e.kind, kind);
        assert!(e.message.starts_with(&format!("it was {kind}")) && !e.message.contains(FAKE_KEY), "{}", e.message);
        assert_eq!(serde_json::to_value(&e).unwrap()["kind"], kind, "errors reach the editor as {{kind, message}}");
    }
    let fx = Fixture::new("sdk", json!({"ok": false, "error": {"kind": "sdk_missing", "message": "the SDK is not installed; run rust-core/crates/vimmer-storyboard/scripts/install_llm.sh"}}));
    assert_eq!(fx.fill(&Limits::none()).unwrap_err().kind, "helper_missing");
}

#[test]
fn a_cancelled_template_fill_ends_as_cancelled() {
    let fx = Fixture::ok("cancel", json!({"product_name": "Tidepool"}), "");
    let limits = Limits { timeout: None, cancelled: Arc::new(|| true) };
    assert_eq!(fx.fill(&limits).unwrap_err().kind, "cancelled");
}

#[test]
fn bad_template_fill_values_never_reach_the_helper() {
    let fx = Fixture::ok("bad", json!({"product_name": "Tidepool"}), "");
    let root = templates_dir();
    let long = "x".repeat(MAX_DESCRIPTION_CHARS + 1);
    for (id, description, language, model, want) in [
        ("product-intro", " ", "en", None, "Describe what the video is about."),
        ("product-intro", long.as_str(), "en", None, "The description is longer than 4000 characters."),
        ("product-intro", DESCRIPTION, "fr", None, "Unknown language `fr`."),
        ("product-intro", DESCRIPTION, "en", Some("gpt-9"), "Unknown model gpt-9."),
        ("../etc", DESCRIPTION, "en", None, "is not a template"),
        ("no-such-template", DESCRIPTION, "en", None, "cannot read"),
    ] {
        let e = run_fill(&fx.env(), &root, id, description, language, model, &Limits::none(), None).unwrap_err();
        assert_eq!(e.kind, "input", "{e:?}");
        assert!(e.message.contains(want), "{e:?}");
        let e = estimate_view(&root, id, description, language, model).unwrap_err();
        assert_eq!(e.kind, "input");
        assert!(e.message.contains(want), "{e:?}");
    }
    assert_eq!(fx.runs(), 0);
}

#[test]
fn the_template_fill_estimate_is_local_and_camel_case() {
    let root = templates_dir();
    let e = estimate_view(&root, "product-intro", DESCRIPTION, "en", None).unwrap();
    assert_eq!(e.model, DEFAULT_MODEL, "no model given: the default");
    assert!(e.usd > 0.005 && e.usd < 0.05, "{}", e.usd);
    let v = serde_json::to_value(&e).unwrap();
    let keys: Vec<&String> = v.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["inputTokens", "model", "outputTokens", "usd"]);
    let cheap = estimate_view(&root, "product-intro", DESCRIPTION, "zh", Some("claude-haiku-5-5")).unwrap();
    assert_eq!(cheap.model, "claude-haiku-5-5");
    assert!(cheap.usd < e.usd / 5.0);
    // An empty model string is the default too (a select with nothing chosen).
    assert_eq!(estimate_view(&root, "product-intro", DESCRIPTION, "en", Some("")).unwrap().model, DEFAULT_MODEL);
}
