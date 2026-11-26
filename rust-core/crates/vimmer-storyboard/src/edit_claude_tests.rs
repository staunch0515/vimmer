//! Tests for [`crate::edit_claude`] with a stand-in Python that replays prepared helper
//! replies, one per run. No network, no API key.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use serde_json::{json, Value};
use vimmer_media::Limits;

use crate::edit::EditCheck;
use crate::edit_claude::*;
use crate::generate::{FailureKind, GenerateFailure, LlmHelper};

const FAKE_PYTHON: &str = r#"#!/bin/sh
dir=$(dirname "$0")
n=$(cat "$dir/count" 2>/dev/null || echo 0)
n=$((n + 1))
echo "$n" > "$dir/count"
printf '%s\n' "$@" > "$dir/args-$n.txt"
while [ $# -gt 0 ]; do
  if [ "$1" = "--request" ]; then cp "$2" "$dir/request-$n.json"; fi
  shift
done
if [ -f "$dir/reply-$n.json" ]; then cat "$dir/reply-$n.json"; else cat "$dir/reply-last.json"; fi
"#;

struct Fixture {
    dir: PathBuf,
    helper: LlmHelper,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("vimmer-edit-llm-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let python = dir.join("python");
        fs::write(&python, FAKE_PYTHON).unwrap();
        fs::set_permissions(&python, fs::Permissions::from_mode(0o755)).unwrap();
        let mut helper = LlmHelper::locate(Some(&python)).unwrap();
        helper.dir = dir.join("helper");
        Self { dir, helper }
    }

    fn reply(&self, n: Option<u32>, edit: &Value) {
        let name = n.map_or("reply-last.json".to_string(), |n| format!("reply-{n}.json"));
        let body = json!({"ok": true, "reply_json": edit.to_string(), "model": "claude-sonnet-5-5",
            "stop_reason": "end_turn", "warnings": [],
            "usage": {"input_tokens": 100, "output_tokens": 50, "cache_creation_input_tokens": 0,
                      "cache_read_input_tokens": 2000, "cost_usd": 0.01}});
        fs::write(self.dir.join(name), body.to_string() + "\n").unwrap();
    }

    fn raw_reply(&self, body: &Value) {
        fs::write(self.dir.join("reply-last.json"), body.to_string() + "\n").unwrap();
    }

    fn runs(&self) -> u32 {
        fs::read_to_string(self.dir.join("count")).map_or(0, |s| s.trim().parse().unwrap())
    }

    fn request(&self, n: u32) -> Value {
        serde_json::from_str(
            &fs::read_to_string(self.dir.join(format!("request-{n}.json"))).unwrap(),
        )
        .unwrap()
    }

    fn run(&self, opts: &EditOptions) -> Result<Proposal, GenerateFailure> {
        propose_edit_with_key_check(
            &self.helper,
            &zh(),
            opts,
            &self.dir.join("work"),
            &Limits::none(),
            true,
        )
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn zh() -> Value {
    serde_json::from_str(include_str!("../examples/zh-xian.timeline.json")).unwrap()
}

fn op(op: &str, path: &str, value_json: &str) -> Value {
    json!({"op": op, "path": path, "from": "", "value_json": value_json})
}

fn faster() -> Value {
    json!({"status": "edited", "explanation": "第二段缩短到 3 秒。",
           "patch": [op("replace", "/scenes/1/duration_ms", "3000")]})
}

#[test]
fn a_valid_first_reply_is_accepted() {
    let fx = Fixture::new("ok");
    fx.reply(None, &faster());
    let mut opts = EditOptions::new("第二段节奏快一点");
    opts.scene = Some("scene-02".into());
    let p = fx.run(&opts).unwrap();
    assert_eq!(p.status, EditStatus::Edited);
    assert_eq!(p.retries(), 0);
    assert_eq!(
        p.patch,
        json!([{"op": "replace", "path": "/scenes/1/duration_ms", "value": 3000}])
    );
    assert_eq!(p.outcome.timeline["scenes"][1]["duration_ms"], json!(3000));
    assert!(
        p.outcome.summary[0].starts_with("scene-02: duration"),
        "{:?}",
        p.outcome.summary
    );
    assert!((p.usage.cost_usd - 0.01).abs() < 1e-9);
    let req = fx.request(1);
    assert_eq!(req["instruction"], json!("第二段节奏快一点"));
    assert_eq!(req["scene_id"], json!("scene-02"));
    assert_eq!(req["effort"], json!(DEFAULT_EFFORT));
    assert_eq!(req["timeline"], zh());
    let args = fs::read_to_string(fx.dir.join("args-1.txt")).unwrap();
    assert!(
        args.contains("edit_timeline.py") && args.contains("edit.md"),
        "{args}"
    );
    assert!(fs::read_to_string(fx.helper.edit_prompt_path())
        .unwrap()
        .contains("JSON Patch"));
}

#[test]
fn a_rejected_patch_goes_back_with_the_failing_op_and_the_fix_is_accepted() {
    let fx = Fixture::new("retry");
    fx.reply(
        Some(1),
        &json!({"status": "edited", "explanation": "x",
                "patch": [op("replace", "/scenes/0/image", "\"/etc/passwd\"")]}),
    );
    fx.reply(Some(2), &json!({"status": "edited", "explanation": "x", "patch": [op("add", "/scenes/0/sparkle", "true")]}));
    fx.reply(None, &faster());
    let p = fx.run(&EditOptions::new("x")).unwrap();
    assert_eq!(p.retries(), 2);
    assert_eq!(fx.runs(), 3);
    let req = fx.request(3);
    let history = req["history"].as_array().unwrap();
    assert_eq!(history.len(), 2);
    let first = history[0]["feedback"].as_str().unwrap();
    assert!(
        first.contains("image") && first.contains("relative"),
        "{first}"
    );
    let second = history[1]["feedback"].as_str().unwrap();
    assert!(second.contains("op 0 (add /scenes/0/sparkle)"), "{second}");
    assert!((p.usage.cost_usd - 0.03).abs() < 1e-9);
}

#[test]
fn retries_run_out() {
    let fx = Fixture::new("out");
    fx.reply(
        None,
        &json!({"status": "edited", "explanation": "x", "patch": [op("remove", "/scenes", "")]}),
    );
    let e = fx.run(&EditOptions::new("delete everything")).unwrap_err();
    assert_eq!(e.kind, FailureKind::Invalid);
    assert_eq!(e.attempts.len(), 3);
    assert!(e.message.contains("required"), "{}", e.message);
}

#[test]
fn clarify_and_refused_carry_no_patch() {
    let fx = Fixture::new("refuse");
    fx.reply(
        None,
        &json!({"status": "refused", "explanation": "3D models are not supported.", "patch": []}),
    );
    let p = fx.run(&EditOptions::new("add a 3D model")).unwrap();
    assert_eq!(p.status, EditStatus::Refused);
    assert_eq!(p.patch, json!([]));
    assert!(!p.outcome.changed);
    assert_eq!(p.outcome.timeline, zh());
}

#[test]
fn reply_consistency_checks() {
    let check = EditCheck::default();
    let t = zh();
    for (reply, needle) in [
        (
            json!({"status": "refused", "explanation": "no", "patch": [op("remove", "/music", "")]}),
            "must be empty",
        ),
        (
            json!({"status": "edited", "explanation": "ok", "patch": []}),
            "patch is empty",
        ),
        (
            json!({"status": "edited", "explanation": " ", "patch": [op("replace", "/fps", "30")]}),
            "explanation",
        ),
        (
            json!({"status": "edited", "explanation": "ok", "patch": [op("replace", "/fps", "30")]}),
            "changes nothing",
        ),
        (
            json!({"status": "maybe", "explanation": "ok", "patch": []}),
            "required shape",
        ),
        (
            json!({"status": "edited", "explanation": "ok", "patch": [], "extra": 1}),
            "required shape",
        ),
    ] {
        let e = check_reply(&reply.to_string(), &t, &check).unwrap_err();
        assert!(e.contains(needle), "{needle}: {e}");
    }
}

#[test]
fn input_problems_stop_before_any_call() {
    let fx = Fixture::new("input");
    fx.reply(None, &faster());
    assert!(fx
        .run(&EditOptions::new("  "))
        .unwrap_err()
        .message
        .contains("empty"));
    let mut opts = EditOptions::new("x");
    opts.scene = Some("scene-99".into());
    assert!(fx.run(&opts).unwrap_err().message.contains("scene-99"));
    assert!(fx
        .run(&EditOptions::new("y".repeat(MAX_INSTRUCTION_CHARS + 1)))
        .is_err());
    let e = propose_edit_with_key_check(
        &fx.helper,
        &json!({"nope": 1}),
        &EditOptions::new("x"),
        &fx.dir,
        &Limits::none(),
        true,
    )
    .unwrap_err();
    assert!(e.message.contains("not a valid timeline"), "{}", e.message);
    let e = propose_edit_with_key_check(
        &fx.helper,
        &zh(),
        &EditOptions::new("x"),
        &fx.dir,
        &Limits::none(),
        false,
    )
    .unwrap_err();
    assert_eq!(e.kind, FailureKind::NoApiKey);
    assert_eq!(fx.runs(), 0);
}

#[test]
fn api_failures_keep_their_kind_and_usage() {
    let fx = Fixture::new("api");
    fx.raw_reply(
        &json!({"ok": false, "error": {"kind": "rate_limit", "message": "slow down"},
        "usage": {"input_tokens": 5, "output_tokens": 0, "cost_usd": 0.001}}),
    );
    let e = fx.run(&EditOptions::new("x")).unwrap_err();
    assert_eq!(e.kind, FailureKind::Api("rate_limit".into()));
    assert!((e.usage.cost_usd - 0.001).abs() < 1e-9);
    assert_eq!(fx.runs(), 1);
}

#[test]
fn assets_are_listed_relative_and_sorted() {
    let dir = std::env::temp_dir().join(format!("vimmer-edit-assets-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("assets/sub")).unwrap();
    fs::create_dir_all(dir.join(".hidden")).unwrap();
    for f in [
        "assets/b.png",
        "assets/a.JPG",
        "assets/sub/m.mp3",
        "assets/notes.txt",
        ".hidden/x.png",
    ] {
        fs::write(dir.join(f), b"x").unwrap();
    }
    assert_eq!(
        list_assets(&dir),
        vec!["assets/a.JPG", "assets/b.png", "assets/sub/m.mp3"]
    );
    let _ = fs::remove_dir_all(&dir);
}

fn entry(path: &str, kind: &str, origin: AssetOrigin) -> AssetEntry {
    AssetEntry::new(path, kind, origin)
}

#[test]
fn project_files_come_first_win_duplicates_and_the_cap() {
    let mut clip = entry("assets/clip1.mp4", "video", AssetOrigin::Project);
    clip.duration_ms = Some(12_400);
    clip.width = Some(1080);
    clip.height = Some(1920);
    let project = vec![clip, entry("assets/pic.png", "image", AssetOrigin::Project)];
    let library = vec![
        entry("assets/pic.png", "image", AssetOrigin::Library),
        entry("assets/sfx/pop.wav", "audio", AssetOrigin::Library),
    ];
    let got = combine_assets(&project, library);
    let paths: Vec<&str> = got.iter().map(|a| a.path.as_str()).collect();
    assert_eq!(paths, ["assets/clip1.mp4", "assets/pic.png", "assets/sfx/pop.wav"]);
    assert_eq!(got[1].origin, AssetOrigin::Project, "a project file shadows the library's");

    // The cap keeps project files and drops library files first.
    let many_library: Vec<AssetEntry> = (0..MAX_LISTED_ASSETS)
        .map(|i| entry(&format!("lib/{i:03}.png"), "image", AssetOrigin::Library))
        .collect();
    let got = combine_assets(&project, many_library.clone());
    assert_eq!(got.len(), MAX_LISTED_ASSETS);
    assert!(got[..2].iter().all(|a| a.origin == AssetOrigin::Project));
    assert_eq!(got[2].path, "lib/000.png");
    let many_project: Vec<AssetEntry> = (0..MAX_LISTED_ASSETS + 5)
        .map(|i| entry(&format!("assets/{i:03}.png"), "image", AssetOrigin::Project))
        .collect();
    let got = combine_assets(&many_project, many_library);
    assert_eq!(got.len(), MAX_LISTED_ASSETS);
    assert!(got.iter().all(|a| a.origin == AssetOrigin::Project));
}

#[test]
fn a_project_folder_is_listed_with_kinds_and_sizes() {
    let dir = std::env::temp_dir().join(format!("vimmer-edit-proj-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("assets")).unwrap();
    fs::create_dir_all(dir.join("renders")).unwrap();
    let mut png = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::new(5, 3))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    fs::write(dir.join("assets/pic.png"), &png).unwrap();
    fs::write(dir.join("assets/clip.mp4"), b"not a video").unwrap();
    fs::write(dir.join("assets/star.svg"), b"<svg/>").unwrap();
    fs::write(dir.join("assets/notes.txt"), b"x").unwrap();
    fs::write(dir.join("renders/out.mp4"), b"a render").unwrap();
    fs::write(dir.join("project.json"), b"{}").unwrap();
    let got = list_project_assets(&dir, std::path::Path::new("/nonexistent/ffmpeg"));
    let summary: Vec<(&str, &str)> = got.iter().map(|a| (a.path.as_str(), a.kind.as_str())).collect();
    assert_eq!(
        summary,
        [("assets/clip.mp4", "video"), ("assets/pic.png", "image"), ("assets/star.svg", "icon")]
    );
    assert!(got.iter().all(|a| a.origin == AssetOrigin::Project));
    assert_eq!((got[1].width, got[1].height, got[1].duration_ms), (Some(5), Some(3), None));
    assert_eq!(got[0].duration_ms, None, "an unreadable video is listed without numbers");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_request_lists_project_files_before_the_library_with_their_numbers() {
    let fx = Fixture::new("assets-req");
    fx.reply(None, &faster());
    let public = fx.dir.join("public");
    fs::create_dir_all(public.join("assets")).unwrap();
    fs::write(public.join("assets/sample.png"), b"x").unwrap();
    let mut clip = entry("assets/clip1.mp4", "video", AssetOrigin::Project);
    clip.duration_ms = Some(12_400);
    clip.width = Some(1080);
    clip.height = Some(1920);
    let mut opts = EditOptions::new("背景换成我导入的视频");
    opts.public_dir = Some(public);
    opts.project_assets = vec![clip];
    fx.run(&opts).unwrap();
    let assets = fx.request(1)["assets"].clone();
    assert_eq!(
        assets,
        json!([
            {"path": "assets/clip1.mp4", "kind": "video", "origin": "project",
             "duration_ms": 12400, "width": 1080, "height": 1920},
            {"path": "assets/sample.png", "kind": "image", "origin": "library"}
        ])
    );
}

#[test]
fn a_new_path_found_in_the_project_is_not_reported_missing() {
    let dir = std::env::temp_dir().join(format!("vimmer-edit-inproj-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let (public, project) = (dir.join("public"), dir.join("project"));
    fs::create_dir_all(&public).unwrap();
    fs::create_dir_all(project.join("assets")).unwrap();
    fs::write(project.join("assets/mine.png"), b"x").unwrap();
    let patch = json!([{"op": "replace", "path": "/scenes/0/image", "value": "assets/mine.png"}]);
    let run = |project_dir: Option<PathBuf>| {
        let check = EditCheck { public_dir: Some(public.clone()), project_dir };
        crate::edit::apply_edit(&zh(), &patch, &check).unwrap().warnings
    };
    assert!(run(Some(project.clone())).is_empty());
    let without = run(None);
    assert!(without.iter().any(|w| w.contains("assets/mine.png")), "{without:?}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn project_files_are_listed_with_their_ids_and_an_edit_may_name_them_by_id() {
    let dir = std::env::temp_dir().join(format!("vimmer-edit-ids-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let (public, project) = (dir.join("public"), dir.join("project"));
    fs::create_dir_all(&public).unwrap();
    fs::create_dir_all(project.join("assets")).unwrap();
    fs::write(project.join("assets/mine.png"), b"a picture").unwrap();
    // The media list, as the app or `vimmer assets scan` writes it.
    let (manifest, _) = vimmer_media::refresh_manifest(
        &project,
        &mut |p| vimmer_media::quick_fingerprint(p).ok(),
        &mut |_, _| vimmer_media::Probed::default(),
        1,
        true,
    )
    .unwrap();
    let id = manifest.assets[0].id.clone();
    let listed = list_project_assets(&project, std::path::Path::new("/nonexistent/ffmpeg"));
    assert_eq!(
        (listed[0].path.as_str(), listed[0].id.as_deref(), listed[0].bytes),
        ("assets/mine.png", Some(id.as_str()), Some(9))
    );
    let edit = |value: String, project_dir: Option<PathBuf>| {
        let patch = json!([{"op": "replace", "path": "/scenes/0/image", "value": value}]);
        let check = EditCheck { public_dir: Some(public.clone()), project_dir };
        crate::edit::apply_edit(&zh(), &patch, &check)
    };
    let ok = edit(format!("asset:{id}"), Some(project.clone())).unwrap();
    assert!(ok.warnings.is_empty(), "{:?}", ok.warnings);
    assert_eq!(ok.timeline["scenes"][0]["image"], format!("asset:{id}"));
    let unknown = edit("asset:m_deadbeef".into(), Some(project.clone())).unwrap_err();
    assert!(
        unknown.problems[0].message.contains("`asset:m_deadbeef` is not a file of this project"),
        "{:?}",
        unknown.problems
    );
    let no_project = edit(format!("asset:{id}"), None).unwrap_err();
    assert!(no_project.problems[0].message.contains("no project is open"), "{:?}", no_project.problems);
    let _ = fs::remove_dir_all(&dir);
}

fn chat() -> Conversation {
    serde_json::from_value(json!({
        "dropped": 1,
        "turns": [
            {"user": "加个转场", "status": "clarify", "reply": "要哪种？", "changes": []},
            {"user": "淡入", "status": "edited", "reply": "第二段加了淡入。",
             "changes": ["scene-02: transition none -> fade 500 ms"], "decision": "accepted"},
            {"user": "慢一点", "status": "edited", "reply": "延长。", "changes": [], "decision": "ignored"}
        ]
    }))
    .unwrap()
}

#[test]
fn without_a_conversation_the_request_has_exactly_the_old_fields() {
    let fx = Fixture::new("noconv");
    fx.reply(None, &faster());
    fx.run(&EditOptions::new("第二段节奏快一点")).unwrap();
    let mut empty = EditOptions::new("第二段节奏快一点");
    empty.conversation = Some(Conversation::default());
    fx.run(&empty).unwrap();
    for n in [1, 2] {
        let req = fx.request(n);
        let mut keys: Vec<&str> = req.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            ["assets", "effort", "history", "instruction", "model", "scene_id", "timeline", "timeout_secs"],
            "request {n}"
        );
    }
}

#[test]
fn a_conversation_is_passed_to_the_helper_beside_the_retry_history() {
    let fx = Fixture::new("conv");
    fx.reply(Some(1), &json!({"status": "edited", "explanation": "x", "patch": [op("add", "/nope", "1")]}));
    fx.reply(None, &faster());
    let mut opts = EditOptions::new("再快一点");
    opts.conversation = Some(chat());
    let p = fx.run(&opts).unwrap();
    assert_eq!(p.retries(), 1);
    for n in [1, 2] {
        assert_eq!(fx.request(n)["conversation"], serde_json::to_value(chat()).unwrap());
    }
    // The retry loop is unchanged: the rejected attempt goes back through `history`.
    assert_eq!(fx.request(1)["history"], json!([]));
    assert_eq!(fx.request(2)["history"].as_array().unwrap().len(), 1);
    assert_eq!(fx.request(2)["conversation"]["turns"][1]["decision"], json!("accepted"));
    assert!(fx.request(2)["conversation"]["turns"][0].get("decision").is_none());
}

#[test]
fn a_conversation_over_the_limits_is_an_input_problem_before_any_call() {
    let fx = Fixture::new("convbig");
    fx.reply(None, &faster());
    let turn = chat().turns[0].clone();
    let mut opts = EditOptions::new("再快一点");
    opts.conversation = Some(Conversation { turns: vec![turn.clone(); MAX_CONVERSATION_TURNS + 1], dropped: 0 });
    let f = fx.run(&opts).unwrap_err();
    assert_eq!(f.kind, FailureKind::Helper);
    assert!(f.message.contains("earlier turns"), "{}", f.message);
    let mut long = turn;
    long.reply = "x".repeat(MAX_CONVERSATION_CHARS + 1);
    opts.conversation = Some(Conversation { turns: vec![long], dropped: 0 });
    let f = fx.run(&opts).unwrap_err();
    assert!(f.message.contains("characters"), "{}", f.message);
    assert_eq!(fx.runs(), 0);
    assert!(chat().check().is_ok());
}

#[test]
fn a_conversation_rejects_unknown_fields_and_decisions() {
    let bad = json!({"turns": [{"user": "a", "status": "edited", "reply": "b", "decision": "maybe"}]});
    assert!(serde_json::from_value::<Conversation>(bad).is_err());
    let extra = json!({"turns": [], "timeline": {}});
    assert!(serde_json::from_value::<Conversation>(extra).is_err());
    let minimal: Conversation =
        serde_json::from_value(json!({"turns": [{"user": "a", "status": "refused", "reply": "b"}]})).unwrap();
    assert_eq!(minimal.dropped, 0);
    assert_eq!(minimal.turns[0].decision, None);
}
