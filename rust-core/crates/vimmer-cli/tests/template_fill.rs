//! `vimmer template fill --describe` with a stand-in helper (no network, no real key): the
//! model's values land in the timeline, the user's `--values` win, what does not fit is listed,
//! and `--estimate` sends nothing.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{json, Value};
use vimmer_storyboard::generate::ENV_API_KEY;

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Self {
        let d = std::env::temp_dir().join(format!("vimmer-cli-fill-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let python = d.join("python");
        // Counts its runs, saves the request it got, prints the prepared reply.
        fs::write(&python, "#!/bin/sh\nd=$(dirname \"$0\")\necho run >> \"$d/runs\"\nwhile [ $# -gt 0 ]; do [ \"$1\" = --request ] && cp \"$2\" \"$d/request.json\"; shift; done\ncat \"$d/reply.json\"\n").unwrap();
        fs::set_permissions(&python, fs::Permissions::from_mode(0o755)).unwrap();
        Dir(d)
    }
    fn reply(&self, values: Value, note: &str) {
        let body = json!({"ok": true, "reply_json": json!({"values": values, "note": note}).to_string(), "model": "claude-sonnet-5-5",
            "stop_reason": "end_turn", "warnings": [],
            "usage": {"input_tokens": 2800, "output_tokens": 900, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0, "cost_usd": 0.0146}});
        fs::write(self.0.join("reply.json"), body.to_string() + "\n").unwrap();
    }
    fn runs(&self) -> usize {
        fs::read_to_string(self.0.join("runs")).map_or(0, |s| s.lines().count())
    }
    fn run(&self, extra: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_vimmer"))
            .args(["template", "fill", "product-intro", "--templates"])
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../templates"))
            .args(["--describe", "Tidepool is a budgeting app that sorts every purchase by itself.", "--llm-python"])
            .arg(self.0.join("python"))
            .args(extra)
            .env(ENV_API_KEY, "sk-fake-test-value-000")
            .output()
            .unwrap()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_models_values_fill_the_timeline_and_the_users_values_win() {
    let d = Dir::new("fill");
    d.reply(
        json!({"product_name": "Tidepool", "tagline": "Budgeting that runs itself", "cta": "a call to action that is far too long for a button",
               "accent_color": "#00ff00"}),
        "No number was given.",
    );
    fs::write(d.0.join("values.json"), r#"{"tagline": "My own tagline"}"#).unwrap();
    let out_dir = d.0.join("out");
    let out = d.run(&["--language", "en", "--values", d.0.join("values.json").to_str().unwrap(), "-o", out_dir.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}\n{}", String::from_utf8_lossy(&out.stderr));
    // The long button label is sent back once; the stand-in repeats itself, so it stays rejected.
    assert_eq!(d.runs(), 2);
    assert!(stdout.contains("claude-sonnet-5-5 wrote 2 slot(s)"), "{stdout}");
    assert!(stdout.contains("$0.0292"), "both calls are in the cost: {stdout}");
    assert!(stdout.contains("not taken: Call to action: is 50 characters; at most 24 fit"), "{stdout}");
    assert!(stdout.contains("not taken: Accent color: only you can set this"), "{stdout}");
    assert!(stdout.contains("note: No number was given."), "{stdout}");
    // The model wrote no proof number: the proof scene is left out (product intro's optional part).
    assert!(stdout.contains("Proof: 0 (from 0 to 1)"), "{stdout}");
    let timeline = fs::read_to_string(out_dir.join("timeline.json")).unwrap();
    assert!(timeline.contains("Tidepool"));
    assert!(timeline.contains("My own tagline") && !timeline.contains("Budgeting that runs itself"), "--values wins");
    assert!(timeline.contains("Try it free"), "a rejected slot keeps its example");
    assert!(!timeline.contains("\"id\": \"proof\""), "no proof scene without a number");
    assert!(!timeline.contains("#00ff00") && !timeline.contains("{{"));
    assert!(out_dir.join("assets/hero.jpg").is_file());
    // Only text went out: the slots and the description.
    let req: Value = serde_json::from_str(&fs::read_to_string(d.0.join("request.json")).unwrap()).unwrap();
    assert_eq!(req["language"], "en");
    assert_eq!(req["model"], "claude-sonnet-5-5");
    let text = req.to_string();
    assert!(!text.contains("sk-fake") && !text.contains("hero.jpg") && !text.contains("My own tagline"));
}

#[test]
fn estimate_prints_the_cost_and_sends_nothing() {
    let d = Dir::new("estimate");
    let out = d.run(&["--estimate", "--model", "claude-haiku-5-5"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(stdout.starts_with("about $0.00") && stdout.contains("with claude-haiku-5-5") && stdout.contains("nothing was sent"), "{stdout}");
    assert_eq!(d.runs(), 0);
    // An unknown model and a missing output folder are refused before anything runs.
    assert!(!d.run(&["--model", "gpt-9", "-o", "/tmp/x"]).status.success());
    let no_out = d.run(&[]);
    assert!(!no_out.status.success());
    assert_eq!(d.runs(), 0);
}

#[test]
fn a_helper_failure_ends_the_command_with_its_message() {
    let d = Dir::new("fail");
    fs::write(d.0.join("reply.json"), json!({"ok": false, "error": {"kind": "auth", "message": "the API key in ANTHROPIC_API_KEY was rejected (401)"}}).to_string()).unwrap();
    let out_dir = d.0.join("out");
    let out = d.run(&["-o", out_dir.to_str().unwrap()]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("rejected (401)"));
    assert!(!out_dir.join("timeline.json").exists(), "nothing is written when the model call fails");
}
