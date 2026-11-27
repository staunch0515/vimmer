//! "按素材出片": selection, checks with their repair messages, the storyboard→timeline rules
//! (table-driven), the repair loop with a stand-in helper, and what the request carries.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use serde_json::{json, Value};
use vimmer_media::{Limits, ManifestEntry, TtsEngine};

use super::*;
use crate::generate::{FailureKind, LlmHelper};

/// A media list entry: `talk` (12 s video, speech 1.0–4.0 s and 6.0–9.0 s), `sea` (20 s silent
/// video with shots), `pic` (a picture), `raw` (an un-analyzed 8 s video with sound), `song`
/// (audio), `gone` (missing).
fn entries() -> Vec<ManifestEntry> {
    let make = |v: Value| -> ManifestEntry { serde_json::from_value(v).unwrap() };
    vec![
        make(json!({"id": "m_talk", "path": "assets/clips/talk.mp4", "kind": "video", "key": "k1", "bytes": 1, "modifiedMs": 1,
            "durationMs": 12_000, "width": 1920, "height": 1080, "hasAudio": true,
            "understanding": {"key": "k1", "summary": "一个人对着镜头介绍海边小镇", "tags": ["人物", "讲话"],
                "shots": [{"startMs": 0, "endMs": 12_000, "text": "中景，人物讲话"}]},
            "transcript": {"key": "k1", "text": "欢迎来到海边小镇 这里的海很美",
                "segments": [{"startMs": 1000, "endMs": 4000, "text": "欢迎来到海边小镇"}, {"startMs": 6000, "endMs": 9000, "text": "这里的海很美"}]}})),
        make(json!({"id": "m_sea", "path": "assets/clips/sea.mp4", "kind": "video", "key": "k2", "bytes": 1, "modifiedMs": 1,
            "durationMs": 20_000, "width": 1920, "height": 1080, "hasAudio": false,
            "understanding": {"key": "k2", "summary": "海边日落", "tags": ["海", "日落"],
                "shots": [{"startMs": 0, "endMs": 6000, "text": "远景日落"}, {"startMs": 6000, "endMs": 20_000, "text": "海浪近景"}]}})),
        make(json!({"id": "m_pic", "path": "assets/pic.jpg", "kind": "image", "key": "k3", "bytes": 1, "modifiedMs": 1,
            "width": 1600, "height": 1200, "understanding": {"key": "k3", "summary": "小镇街道的照片", "tags": ["街道"]}})),
        make(json!({"id": "m_raw", "path": "assets/raw.mp4", "kind": "video", "key": "k4", "bytes": 1, "modifiedMs": 1,
            "durationMs": 8000, "width": 1920, "height": 1080, "hasAudio": true})),
        make(json!({"id": "m_song", "path": "assets/song.mp3", "kind": "audio", "key": "k5", "bytes": 1, "modifiedMs": 1, "durationMs": 60_000})),
        make(json!({"id": "m_gone", "path": "assets/gone.mp4", "kind": "video", "key": "k6", "bytes": 1, "modifiedMs": 1, "durationMs": 5000, "missing": true})),
    ]
}

fn reply(scenes: Value) -> String {
    json!({"status": "ok", "explanation": "按海边小镇的顺序剪。", "title": "海边小镇", "scenes": scenes}).to_string()
}

fn piece(asset: &str, start: i64, end: i64, narration: &str) -> Value {
    json!({"asset": asset, "start_ms": start, "end_ms": end, "text": "", "narration": narration, "reason": "因为合适"})
}

#[test]
fn all_analyzed_means_analyzed_videos_and_pictures_only() {
    let all = entries();
    let p = pick(&all, None);
    let ids: Vec<&str> = p.entries.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["m_talk", "m_sea", "m_pic"]);
    assert_eq!(p.unanalyzed(), 0);
    let ids: Vec<String> = ["m_raw", "m_song", "m_gone", "m_nope", "m_sea", "m_raw"].iter().map(|s| s.to_string()).collect();
    let p = pick(&all, Some(&ids));
    let got: Vec<&str> = p.entries.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(got, ["m_raw", "m_sea"], "in the order given, once each");
    assert_eq!(p.unanalyzed(), 1);
    let reasons: Vec<(&str, &str)> = p.skipped.iter().map(|s| (s.id.as_str(), s.reason.as_str())).collect();
    assert_eq!(
        reasons,
        [
            ("m_song", "Audio files are not used as pictures (cut from media uses only videos and images)"),
            ("m_gone", "The file is no longer in the project"),
            ("m_nope", "This file is not in the media list"),
        ]
    );
}

fn ctx(all: &[ManifestEntry], target: Option<u64>) -> CutContext<'_> {
    CutContext::new(all, Language::Zh, Orientation::Landscape, target, TtsEngine::Say)
}

/// The conversion table: each row is one piece and the scene it must become.
#[test]
fn pieces_become_scenes_by_fixed_rules() {
    let all = entries();
    let c = ctx(&all, None);
    let rows: Vec<(&str, Value, Value)> = vec![
        (
            "speech clip: own sound, follows the clip, no narration",
            piece("asset:m_talk", 900, 4200, ""),
            json!({"id": "scene-01", "duration_ms": 3300, "duration_mode": "clip", "narration": null, "image": null, "motion": "static",
                   "video": {"src": "asset:m_talk", "trim_start_ms": 900, "trim_end_ms": 4200, "volume": 1}}),
        ),
        (
            "silent b-roll with narration: muted, stretched, narration-driven (no duration_mode)",
            piece("asset:m_sea", 0, 6000, "傍晚的海边，太阳慢慢落下。"),
            json!({"id": "scene-01", "duration_ms": 6000, "duration_mode": null, "narration": {"voice": null, "text": "傍晚的海边，太阳慢慢落下。"},
                   "video": {"src": "asset:m_sea", "trim_end_ms": 6000, "fit_time": "stretch"}}),
        ),
        (
            "silent clip without narration: follows the clip, no sound to keep",
            piece("asset:m_sea", 6000, 20_000, ""),
            json!({"id": "scene-01", "duration_ms": 14_000, "duration_mode": "clip", "narration": null,
                   "video": {"src": "asset:m_sea", "trim_start_ms": 6000}}),
        ),
        (
            "a part of a speech clip without speech: ambient sound",
            piece("asset:m_talk", 4200, 5800, ""),
            json!({"id": "scene-01", "duration_ms": 1600, "duration_mode": "clip",
                   "video": {"src": "asset:m_talk", "trim_start_ms": 4200, "trim_end_ms": 5800, "volume": 0.6}}),
        ),
        (
            "picture: shown as long as asked, slow zoom",
            json!({"asset": "asset:m_pic", "start_ms": 0, "end_ms": 2500, "text": "小镇", "narration": "", "reason": "r"}),
            json!({"id": "scene-01", "duration_ms": 2500, "duration_mode": null, "video": null, "image": "asset:m_pic", "motion": "zoom_in", "text": "小镇", "narration": null}),
        ),
        (
            "trim at both file ends: no trim fields at all",
            piece("asset:m_sea", 0, 20_000, ""),
            json!({"id": "scene-01", "duration_ms": 20_000, "duration_mode": "clip", "video": {"src": "asset:m_sea"}}),
        ),
        (
            "an end a little past the file's end is clamped to it",
            piece("asset:m_talk", 10_000, 12_080, ""),
            json!({"id": "scene-01", "duration_ms": 2000, "duration_mode": "clip", "video": {"src": "asset:m_talk", "trim_start_ms": 10_000, "volume": 0.6}}),
        ),
    ];
    for (what, p, want) in rows {
        let checked = check(&reply(json!([p])), &c, true).unwrap_or_else(|e| panic!("{what}: {:?}", e.problems));
        let t = to_timeline(&checked.scenes, &c);
        let scene = &t["scenes"][0];
        for (k, v) in want.as_object().unwrap() {
            assert_eq!(scene.get(k).unwrap_or(&Value::Null), v, "{what}: field {k} of {scene}");
        }
        // Every row is a valid timeline.
        let typed: vimmer_dsl::VideoTimeline = serde_json::from_value(t.clone()).unwrap();
        vimmer_dsl::validate(&typed).unwrap_or_else(|e| panic!("{what}: {e:?}"));
    }
}

#[test]
fn a_whole_cut_gets_ids_orientation_and_alternating_zooms() {
    let all = entries();
    let c = CutContext::new(&all, Language::Zh, Orientation::Portrait, None, TtsEngine::Say);
    let checked = check(
        &reply(json!([
            {"asset": "asset:m_pic", "start_ms": 0, "end_ms": 2000, "text": "", "narration": "", "reason": ""},
            piece("asset:m_talk", 1000, 4200, ""),
            {"asset": "asset:m_pic", "start_ms": 0, "end_ms": 3000, "text": "", "narration": "小镇的街道", "reason": ""},
        ])),
        &c,
        true,
    )
    .unwrap();
    let t = to_timeline(&checked.scenes, &c);
    assert_eq!(t["resolution"], json!({"width": 1080, "height": 1920}));
    let ids: Vec<&str> = t["scenes"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["scene-01", "scene-02", "scene-03"]);
    assert_eq!(t["scenes"][0]["motion"], "zoom_in");
    assert_eq!(t["scenes"][2]["motion"], "zoom_out");
    assert_eq!(checked.scenes[1].sound, Sound::Speech);
    assert_eq!(checked.scenes[1].speech.as_deref(), Some("欢迎来到海边小镇"));
    // A narrated picture lasts at least as long as its narration.
    assert!(checked.scenes[2].length_ms >= 3000);
    assert_eq!(checked.total_ms, checked.scenes.iter().map(|s| s.length_ms).sum::<u64>());
}

#[test]
fn bad_pieces_get_messages_the_model_can_act_on() {
    let all = entries();
    let c = ctx(&all, None);
    let cases: Vec<(Value, &str)> = vec![
        (piece("asset:m_zzz", 0, 1000, ""), "scene 1: `asset:m_zzz` is not one of the selected files; use one of: asset:m_talk (talk.mp4), asset:m_sea (sea.mp4)"),
        (piece("asset:m_sea", 0, 25_000, ""), "scene 1: end_ms 25000 is past the end of sea.mp4 (20000 ms = 20.0 s long); use at most 20000"),
        (piece("asset:m_sea", 20_000, 21_000, ""), "scene 1: start_ms 20000 is at or past the end of sea.mp4"),
        (piece("asset:m_sea", -5, 1000, ""), "scene 1: start_ms and end_ms must be 0 or more"),
        (piece("asset:m_sea", 3000, 3200, ""), "scene 1: the piece of sea.mp4 is 200 ms long; make it at least 700 ms"),
        (piece("asset:m_sea", 4000, 2000, ""), "scene 1: end_ms 2000 must be after start_ms 4000"),
        (piece("asset:m_talk", 1000, 4000, "欢迎大家"), "scene 1: someone speaks in talk.mp4 1.0–4.0 s (“欢迎来到海边小镇”), so this piece keeps its own sound and gets no narration"),
        (piece("asset:m_sea", 0, 1000, "傍晚的海边，太阳慢慢落下，我们沿着沙滩一直走到灯塔下面看海。"), "scene 1: its narration takes about"),
        (json!({"asset": "asset:m_pic", "start_ms": 500, "end_ms": 3000, "text": "", "narration": "", "reason": ""}), "scene 1: pic.jpg is a picture: give start_ms 0 and end_ms = how long to show it, 1500–10000 ms (got 500–3000)"),
    ];
    let limited = &all[..3];
    let c2 = ctx(limited, None);
    for (i, (p, want)) in cases.into_iter().enumerate() {
        let used = if i == 0 { &c2 } else { &c };
        let e = check(&reply(json!([p])), used, true).unwrap_err();
        assert!(!e.length_only);
        assert!(e.message().starts_with(want), "case {i}:\n  got  {}\n  want {want}", e.message());
    }
    // Shape problems.
    let e = check(&json!({"status": "no_match", "explanation": "x", "title": "", "scenes": [piece("asset:m_sea", 0, 1000, "")]}).to_string(), &c, true).unwrap_err();
    assert!(e.message().contains("`no_match`, so `scenes` must be empty"));
    let e = check(&json!({"status": "ok", "explanation": "x", "title": "", "scenes": []}).to_string(), &c, true).unwrap_err();
    assert!(e.message().contains("no scenes"));
    let e = check("{\"status\": \"ok\"}", &c, true).unwrap_err();
    assert!(e.message().starts_with("the reply is not valid JSON"));
    // Several problems are reported together.
    let e = check(&reply(json!([piece("asset:m_sea", 0, 25_000, ""), piece("asset:m_sea", 3000, 3200, "")])), &c, true).unwrap_err();
    assert_eq!(e.problems.len(), 2);
}

#[test]
fn no_match_is_an_answer_without_a_timeline() {
    let all = entries();
    let c = ctx(&all, Some(30_000));
    let got = check(&json!({"status": "no_match", "explanation": "素材里没有雪景，只有海边和小镇。", "title": "", "scenes": []}).to_string(), &c, true).unwrap();
    assert_eq!(got.status, CutStatus::NoMatch);
    assert!(got.scenes.is_empty());
}

#[test]
fn the_total_is_checked_against_the_target_once() {
    let all = entries();
    let c = ctx(&all, Some(30_000));
    assert_eq!(tolerance_ms(30_000), 4500);
    assert_eq!(tolerance_ms(10_000), 3000);
    let short = reply(json!([piece("asset:m_sea", 0, 6000, ""), piece("asset:m_talk", 1000, 4200, "")]));
    let e = check(&short, &c, true).unwrap_err();
    assert!(e.length_only);
    assert_eq!(e.message(), "the scenes add up to 9.2 s but the target is 30.0 s (±4.5 s): add scenes from the shots listed or lengthen pieces");
    // After one repair the length is a warning.
    let ok = check(&short, &c, false).unwrap();
    assert_eq!(ok.warnings.len(), 1);
    assert!(ok.warnings[0].contains("differs from the 30.0 s target by more than 4.5 s"));
    // Within the tolerance: fine.
    let fits = reply(json!([piece("asset:m_sea", 0, 20_000, ""), piece("asset:m_talk", 1000, 9200, "")]));
    let ok = check(&fits, &c, true).unwrap();
    assert_eq!(ok.total_ms, 28_200);
    assert!(ok.warnings.is_empty());
    // Problems with pieces are not "length only".
    let both = reply(json!([piece("asset:m_sea", 0, 25_000, "")]));
    assert!(!check(&both, &c, true).unwrap_err().length_only);
}

#[test]
fn the_orientation_follows_the_files_unless_asked() {
    let mut all = entries();
    assert_eq!(orientation_for(&all, None), Orientation::Landscape);
    for e in &mut all {
        if let (Some(w), Some(h)) = (e.width, e.height) {
            e.width = Some(h);
            e.height = Some(w);
        }
    }
    assert_eq!(orientation_for(&all, None), Orientation::Portrait);
    assert_eq!(orientation_for(&all, Some(Orientation::Landscape)), Orientation::Landscape);
}

#[test]
fn the_estimate_counts_files_and_unanalyzed_ones_and_sends_nothing() {
    let all = entries();
    let ids: Vec<String> = ["m_talk", "m_raw", "m_sea"].iter().map(|s| s.to_string()).collect();
    let mut opts = CutOptions::new("30 秒的旅行回顾", Language::Zh);
    opts.target_seconds = Some(30);
    let est = estimate(&pick(&all, Some(&ids)), &opts).unwrap();
    assert_eq!((est.files, est.unanalyzed), (3, 1));
    assert!(est.input_tokens > PROMPT_TOKENS);
    assert_eq!(est.output_tokens, OUTPUT_TOKENS_BASE + 10 * OUTPUT_TOKENS_PER_SCENE);
    assert!(est.typical_usd > 0.0 && est.worst_usd > est.typical_usd);
    opts.model = "claude-haiku-5-5".into();
    let cheap = estimate(&pick(&all, Some(&ids)), &opts).unwrap();
    assert!(cheap.typical_usd < est.typical_usd / 10.0);
    opts.model = "gpt".into();
    assert!(estimate(&pick(&all, None), &opts).is_err());
}

// ---------------------------------------------------------------------------------------------
// The loop, with a stand-in helper

const FAKE_PYTHON: &str = r#"#!/bin/sh
dir=$(dirname "$0")
n=$(cat "$dir/count" 2>/dev/null || echo 0)
n=$((n + 1))
echo "$n" > "$dir/count"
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
        let dir = std::env::temp_dir().join(format!("vimmer-cut-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let python = dir.join("python");
        fs::write(&python, FAKE_PYTHON).unwrap();
        fs::set_permissions(&python, fs::Permissions::from_mode(0o755)).unwrap();
        let mut helper = LlmHelper::locate(Some(&python)).unwrap();
        helper.dir = dir.join("helper");
        Self { dir, helper }
    }

    fn reply(&self, n: Option<u32>, body: &str) {
        let name = n.map_or("reply-last.json".to_string(), |n| format!("reply-{n}.json"));
        let out = json!({"ok": true, "reply_json": body, "model": "claude-opus-5-5", "stop_reason": "end_turn", "warnings": [],
            "usage": {"input_tokens": 1000, "output_tokens": 400, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 2400, "cost_usd": 0.02}});
        fs::write(self.dir.join(name), out.to_string() + "\n").unwrap();
    }

    fn runs(&self) -> u32 {
        fs::read_to_string(self.dir.join("count")).map_or(0, |s| s.trim().parse().unwrap())
    }

    fn request(&self, n: u32) -> Value {
        serde_json::from_str(&fs::read_to_string(self.dir.join(format!("request-{n}.json"))).unwrap()).unwrap()
    }

    fn run(&self, opts: &CutOptions) -> Result<CutProposal, crate::generate::GenerateFailure> {
        let seen = std::cell::RefCell::new(Vec::new());
        let r = generate_from_media(&self.helper, &entries(), opts, &self.dir.join("work"), &Limits::none(), true, &|p| seen.borrow_mut().push(p.stage));
        assert_eq!(seen.borrow().first(), Some(&"asking"));
        r
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn opts(target: Option<u32>) -> CutOptions {
    let mut o = CutOptions::new("30 秒的旅行回顾，节奏快一点，配上旁白", Language::Zh);
    o.target_seconds = target;
    o.tts = TtsEngine::Say;
    o
}

#[test]
fn a_length_miss_is_repaired_once_then_accepted_with_a_warning() {
    let fx = Fixture::new("length");
    let short = reply(json!([piece("asset:m_sea", 0, 6000, ""), piece("asset:m_talk", 1000, 4200, "")]));
    fx.reply(None, &short);
    let p = fx.run(&opts(Some(30))).unwrap();
    assert_eq!(fx.runs(), 2, "one repair for the length, then accepted");
    let second = fx.request(2);
    assert!(second["history"][0]["feedback"].as_str().unwrap().contains("but the target is 30.0 s (±4.5 s)"));
    assert_eq!(p.warnings.len(), 1);
    assert_eq!(p.attempts.len(), 2);
    assert!((p.usage.cost_usd - 0.04).abs() < 1e-9);
    assert_eq!(proposal_json(&p)["retries"], 1);
}

#[test]
fn a_bad_piece_is_sent_back_and_the_fixed_reply_is_used() {
    let fx = Fixture::new("repair");
    fx.reply(Some(1), &reply(json!([piece("asset:m_sea", 0, 25_000, ""), piece("asset:m_talk", 1000, 9200, "")])));
    fx.reply(None, &reply(json!([piece("asset:m_sea", 0, 20_000, ""), piece("asset:m_talk", 1000, 9200, "")])));
    let p = fx.run(&opts(Some(30))).unwrap();
    assert_eq!(fx.runs(), 2);
    assert!(fx.request(2)["history"][0]["feedback"].as_str().unwrap().contains("end_ms 25000 is past the end of sea.mp4"));
    let json = proposal_json(&p);
    assert_eq!(json["ok"], true);
    assert_eq!(json["status"], "ok");
    assert_eq!(json["totalMs"], 28_200);
    assert_eq!(json["targetMs"], 30_000);
    assert_eq!(json["scenes"][1]["sound"], "speech");
    assert_eq!(json["timeline"]["scenes"][1]["video"]["volume"], 1);
    assert_eq!(json["files"], 3);
}

#[test]
fn every_reply_failing_ends_as_invalid_with_the_cost() {
    let fx = Fixture::new("invalid");
    fx.reply(None, &reply(json!([piece("asset:m_sea", 0, 25_000, "")])));
    let f = fx.run(&opts(None)).unwrap_err();
    assert_eq!(f.kind, FailureKind::Invalid);
    assert_eq!(fx.runs(), 3);
    assert!((f.usage.cost_usd - 0.06).abs() < 1e-9);
}

#[test]
fn nothing_is_sent_without_a_key_an_intent_or_usable_files() {
    let fx = Fixture::new("input");
    let none = |o: &CutOptions, key: bool| generate_from_media(&fx.helper, &entries(), o, &fx.dir.join("w"), &Limits::none(), key, &|_| {}).unwrap_err();
    assert_eq!(none(&opts(None), false).kind, FailureKind::NoApiKey);
    assert!(none(&CutOptions::new("  ", Language::Zh), true).message.contains("intent is empty"));
    let mut o = opts(None);
    o.ids = Some(vec!["m_song".into()]);
    assert!(none(&o, true).message.contains("none of the selected files can be used (m_song: Audio files"));
    assert_eq!(fx.runs(), 0);
}

/// The payload: only text — no image data, no absolute path, no project name, no other files.
#[test]
fn the_request_holds_only_the_selected_files_as_text() {
    let fx = Fixture::new("payload");
    fx.reply(None, &reply(json!([piece("asset:m_sea", 0, 20_000, ""), piece("asset:m_talk", 1000, 9200, "")])));
    let mut o = opts(Some(30));
    o.ids = Some(vec!["m_talk".into(), "m_sea".into(), "m_raw".into()]);
    fx.run(&o).unwrap();
    let req = fx.request(1);
    let text = req.to_string();
    let keys: Vec<&String> = req.as_object().unwrap().keys().collect();
    assert_eq!(
        keys,
        ["catalog", "effort", "history", "ids", "intent", "language", "max_tokens", "media_note", "model", "orientation", "target_seconds", "timeout_secs", "tolerance_seconds"]
    );
    for forbidden in ["base64", "image/jpeg", "data:", "\"data\"", "frames", "/Users", "/tmp", "/var", "assets/", "project.json", "海边小镇项目"] {
        assert!(!text.contains(forbidden), "the request contains {forbidden}");
    }
    assert!(!text.contains("m_pic") && !text.contains("小镇街道的照片"), "a file that was not selected is not sent");
    assert_eq!(req["ids"], json!(["asset:m_talk", "asset:m_sea", "asset:m_raw"]));
    let catalog: Vec<&str> = req["catalog"].as_array().unwrap().iter().map(|l| l.as_str().unwrap()).collect();
    assert_eq!(catalog[0], "- asset:m_talk — talk.mp4, video, 12.0 s, 1920×1080, sound");
    assert!(catalog.contains(&"    speech: [1.0–4.0 s] 欢迎来到海边小镇 | [6.0–9.0 s] 这里的海很美"));
    assert!(catalog.contains(&"- asset:m_raw — raw.mp4, video, 8.0 s, 1920×1080, sound"));
    assert!(catalog.contains(&"    NOT ANALYZED: what it shows is unknown (analysing it in the asset panel would tell you)"));
    assert!(req["media_note"].as_str().unwrap().contains("1 file is marked NOT ANALYZED"));
    assert_eq!(req["tolerance_seconds"], 4.5);
    assert_eq!(req["orientation"], "landscape");
}
