//! The editing assistant choosing media by content (P3-2): the asset list carries what each
//! file shows and says, replies are checked against the files' lengths and ids, and the files a
//! proposal puts in scenes come back with the reason. A stand-in Python replays prepared
//! replies; no network, no key.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use vimmer_media::Limits;

use crate::edit::EditCheck;
use crate::edit_claude::*;
use crate::generate::{FailureKind, LlmHelper};
use crate::media_catalog::{MediaInsight, Caps};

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

const TIMELINE: &str = r#"{"fps": 30, "resolution": {"width": 1920, "height": 1080},
  "scenes": [{"id": "s1", "duration_ms": 4000, "text": "海边的傍晚"}, {"id": "s2", "duration_ms": 3000, "text": "回到小镇"}]}"#;

/// A project with two clips and a picture in its media list: `m_sea` (analyzed, 20 s, shots),
/// `m_talk` (analyzed, 12 s, speech), `m_raw` (not analyzed).
struct Project {
    dir: PathBuf,
    helper: LlmHelper,
}

impl Project {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("vimmer-edit-media-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("proj/assets")).unwrap();
        for f in ["sea.mp4", "talk.mp4", "raw.mp4"] {
            fs::write(dir.join("proj/assets").join(f), b"not really a video").unwrap();
        }
        fs::write(dir.join("proj/project.json"), r#"{"name": "海边小镇项目", "lang": "zh"}"#).unwrap();
        let entry = |id: &str, file: &str, ms: u64, extra: Value| {
            let mut v = json!({"id": id, "path": format!("assets/{file}"), "kind": "video", "key": format!("k-{id}"), "bytes": 17,
                "modifiedMs": 1, "durationMs": ms, "width": 1920, "height": 1080, "hasAudio": true, "addedMs": 1});
            v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            v
        };
        let manifest = json!({"version": 1, "assets": [
            entry("m_sea", "sea.mp4", 20_000, json!({"understanding": {"key": "k-m_sea", "summary": "海边日落的远景，海浪拍岸", "tags": ["海", "日落"],
                "shots": [{"startMs": 0, "endMs": 6000, "text": "远景日落"}, {"startMs": 6000, "endMs": 20_000, "text": "海浪近景"}]}})),
            entry("m_talk", "talk.mp4", 12_000, json!({"understanding": {"key": "k-m_talk", "summary": "一个人介绍小镇", "tags": ["人物"], "shots": []},
                "transcript": {"key": "k-m_talk", "text": "欢迎来到小镇", "segments": [{"startMs": 1000, "endMs": 4000, "text": "欢迎来到小镇"}]}})),
            entry("m_raw", "raw.mp4", 8000, json!({})),
        ]});
        fs::write(dir.join("proj/media.json"), manifest.to_string()).unwrap();
        let python = dir.join("python");
        fs::write(&python, FAKE_PYTHON).unwrap();
        fs::set_permissions(&python, fs::Permissions::from_mode(0o755)).unwrap();
        let mut helper = LlmHelper::locate(Some(&python)).unwrap();
        helper.dir = dir.join("helper");
        Self { dir, helper }
    }

    fn proj(&self) -> PathBuf {
        self.dir.join("proj")
    }

    fn assets(&self) -> Vec<AssetEntry> {
        list_project_assets(&self.proj(), Path::new("/nonexistent/ffmpeg"))
            .into_iter()
            .map(|mut a| {
                // ffmpeg is not run here: the lengths come from the media list as the app's do.
                a.duration_ms = Some(match a.id.as_deref() {
                    Some("m_sea") => 20_000,
                    Some("m_talk") => 12_000,
                    _ => 8000,
                });
                a
            })
            .collect()
    }

    fn reply(&self, n: Option<u32>, edit: &Value) {
        let name = n.map_or("reply-last.json".to_string(), |n| format!("reply-{n}.json"));
        let body = json!({"ok": true, "reply_json": edit.to_string(), "model": "claude-sonnet-5-5", "stop_reason": "end_turn",
            "warnings": [], "usage": {"input_tokens": 100, "output_tokens": 50, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0, "cost_usd": 0.01}});
        fs::write(self.dir.join(name), body.to_string() + "\n").unwrap();
    }

    fn runs(&self) -> u32 {
        fs::read_to_string(self.dir.join("count")).map_or(0, |s| s.trim().parse().unwrap())
    }

    fn request(&self, n: u32) -> Value {
        serde_json::from_str(&fs::read_to_string(self.dir.join(format!("request-{n}.json"))).unwrap()).unwrap()
    }

    fn propose(&self, instruction: &str) -> Result<Proposal, crate::generate::GenerateFailure> {
        let mut opts = EditOptions::new(instruction);
        opts.project_dir = Some(self.proj());
        opts.project_assets = self.assets();
        let timeline: Value = serde_json::from_str(TIMELINE).unwrap();
        propose_edit_with_key_check(&self.helper, &timeline, &opts, &self.dir.join("work"), &Limits::none(), true)
    }

    fn check(&self, edit: &Value) -> Result<Checked, String> {
        let timeline: Value = serde_json::from_str(TIMELINE).unwrap();
        let check = EditCheck { public_dir: None, project_dir: Some(self.proj()) };
        check_reply_with(&edit.to_string(), &timeline, &check, &MediaFacts::from_assets(&self.assets()))
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn set_video(scene: usize, video: Value) -> Value {
    json!({"op": "add", "path": format!("/scenes/{scene}/video"), "from": "", "value_json": video.to_string()})
}

fn edit(patch: Vec<Value>, media: Value) -> Value {
    json!({"status": "edited", "explanation": "第一幕换成海边日落。", "patch": patch, "media": media})
}

#[test]
fn the_media_list_is_read_into_the_asset_entries() {
    let p = Project::new("list");
    let assets = p.assets();
    let sea = assets.iter().find(|a| a.id.as_deref() == Some("m_sea")).unwrap();
    let insight: &MediaInsight = sea.insight.as_ref().unwrap();
    assert!(insight.analyzed());
    assert_eq!(insight.understanding.as_ref().unwrap().shots.len(), 2);
    let raw = assets.iter().find(|a| a.id.as_deref() == Some("m_raw")).unwrap();
    assert!(!raw.insight.as_ref().unwrap().analyzed());
}

#[test]
fn the_request_lists_what_each_file_shows_and_says() {
    let p = Project::new("request");
    p.reply(None, &json!({"status": "clarify", "explanation": "哪一段？", "patch": [], "media": []}));
    p.propose("第一幕换成海边的画面").unwrap();
    let req = p.request(1);
    let assets = req["assets"].as_array().unwrap();
    let sea = assets.iter().find(|a| a["id"] == "m_sea").unwrap();
    assert_eq!(
        sea["about"],
        json!(["content: 海边日落的远景，海浪拍岸", "tags: 海, 日落", "shots: [0.0–6.0 s] 远景日落 | [6.0–20.0 s] 海浪近景", "speech: not transcribed yet"])
    );
    let talk = assets.iter().find(|a| a["id"] == "m_talk").unwrap();
    assert!(talk["about"].as_array().unwrap().contains(&json!("speech: [1.0–4.0 s] 欢迎来到小镇")));
    let raw = assets.iter().find(|a| a["id"] == "m_raw").unwrap();
    assert!(raw["about"][0].as_str().unwrap().starts_with("NOT ANALYZED"));
    assert!(req["media_note"].as_str().unwrap().contains("1 file is marked NOT ANALYZED"));
    // The insight itself (keys, model, times of analysis) is not sent, only the lines.
    let text = req.to_string();
    for absent in ["k-m_sea", "atMs", "insight", "claude-haiku"] {
        assert!(!text.contains(absent), "{absent}");
    }
}

#[test]
fn a_trim_past_the_end_of_the_file_is_rejected_with_its_length() {
    let p = Project::new("trim");
    let e = p
        .check(&edit(vec![set_video(0, json!({"src": "asset:m_sea", "trim_start_ms": 0, "trim_end_ms": 25_000}))], json!([])))
        .unwrap_err();
    assert_eq!(
        e,
        "scene `s1` video: trim_end_ms 25000 is past the end of `asset:m_sea` (sea.mp4, 20000 ms = 20.0 s long); use at most 20000, or leave trim_end_ms out to play to the end"
    );
    let e = p.check(&edit(vec![set_video(0, json!({"src": "asset:m_talk", "trim_start_ms": 12_000}))], json!([]))).unwrap_err();
    assert!(e.starts_with("scene `s1` video: trim_start_ms 12000 is at or past the end of `asset:m_talk` (talk.mp4, 12000 ms = 12.0 s long)"), "{e}");
    // 100 ms of slack (lengths are shown to 0.1 s), and an unchanged clip is not checked again.
    assert!(p.check(&edit(vec![set_video(0, json!({"src": "asset:m_sea", "trim_end_ms": 20_080}))], json!([]))).is_ok());
}

#[test]
fn an_invented_id_is_answered_with_the_ids_there_are() {
    let p = Project::new("ids");
    let e = p.check(&edit(vec![set_video(0, json!({"src": "asset:m_beach"}))], json!([]))).unwrap_err();
    assert!(e.contains("`asset:m_beach` is not a file of this project"), "{e}");
    assert!(e.contains("Never invent an id. The project's files are: asset:m_raw (raw.mp4), asset:m_sea (sea.mp4), asset:m_talk (talk.mp4)"), "{e}");
}

#[test]
fn the_media_entries_must_match_the_patch() {
    let p = Project::new("media");
    let patch = vec![set_video(0, json!({"src": "asset:m_sea", "trim_end_ms": 6000}))];
    let e = p.check(&edit(patch.clone(), json!([{"scene_id": "s2", "asset": "asset:m_sea", "reason": "x"}]))).unwrap_err();
    assert!(e.starts_with("`media[0]` says scene `s2` gets `asset:m_sea`, but the patch does not put that file in that scene"), "{e}");
    let e = p.check(&edit(patch.clone(), json!([{"scene_id": "s1", "asset": "asset:m_zz", "reason": "x"}]))).unwrap_err();
    assert!(e.starts_with("`media[0].asset` `asset:m_zz` is not a file in the asset list; write it exactly as listed (asset:m_raw (raw.mp4)"), "{e}");
    let e = p
        .check(&json!({"status": "clarify", "explanation": "哪个？", "patch": [], "media": [{"scene_id": "s1", "asset": "asset:m_sea", "reason": "x"}]}))
        .unwrap_err();
    assert!(e.contains("`media` must be empty unless status is `edited`"));

    let ok = p.check(&edit(patch, json!([{"scene_id": "s1", "asset": "asset:m_sea", "reason": "远景日落（0–6 秒）配“海边的傍晚”"}]))).unwrap();
    assert_eq!(ok.media.len(), 1);
    let m = &ok.media[0];
    assert_eq!((m.scene_id.as_str(), m.asset.as_str(), m.field.as_str()), ("s1", "asset:m_sea", "video"));
    assert_eq!(m.name.as_deref(), Some("sea.mp4"));
    assert_eq!((m.trim_start_ms, m.trim_end_ms), (Some(0), Some(6000)));
    assert_eq!(m.reason.as_deref(), Some("远景日落（0–6 秒）配“海边的傍晚”"));
}

#[test]
fn a_media_change_without_a_reason_is_still_listed() {
    let p = Project::new("noreason");
    let ok = p
        .check(&json!({"status": "edited", "explanation": "换了。", "patch": [set_video(1, json!({"src": "asset:m_talk", "trim_start_ms": 1000, "trim_end_ms": 4200, "volume": 1}))]}))
        .unwrap();
    assert_eq!(ok.media.len(), 1);
    assert_eq!(ok.media[0].reason, None);
    assert_eq!(ok.media[0].scene_id, "s2");
}

#[test]
fn a_rejected_trim_goes_back_through_the_repair_loop() {
    let p = Project::new("loop");
    p.reply(Some(1), &edit(vec![set_video(0, json!({"src": "asset:m_sea", "trim_end_ms": 30_000}))], json!([{"scene_id": "s1", "asset": "asset:m_sea", "reason": "日落"}])));
    p.reply(None, &edit(vec![set_video(0, json!({"src": "asset:m_sea", "trim_end_ms": 6000}))], json!([{"scene_id": "s1", "asset": "asset:m_sea", "reason": "日落远景"}])));
    let got = p.propose("第一幕用海边日落").unwrap();
    assert_eq!(p.runs(), 2);
    let feedback = p.request(2)["history"][0]["feedback"].as_str().unwrap().to_string();
    assert!(feedback.contains("trim_end_ms 30000 is past the end of `asset:m_sea` (sea.mp4, 20000 ms = 20.0 s long)"), "{feedback}");
    let json = proposal_json(&got, None);
    assert_eq!(json["media"][0]["reason"], "日落远景");
    assert_eq!(json["media"][0]["name"], "sea.mp4");
    assert_eq!(json["retries"], 1);

    // Replies that keep inventing ids end as `invalid`.
    let q = Project::new("loop2");
    q.reply(None, &edit(vec![set_video(0, json!({"src": "asset:m_nope"}))], json!([])));
    let f = q.propose("第一幕用海边").unwrap_err();
    assert_eq!(f.kind, FailureKind::Invalid);
    assert_eq!(q.runs(), 3);
}

#[test]
fn a_large_project_list_stays_under_the_budget() {
    let mut assets: Vec<AssetEntry> = (0..60)
        .map(|i| {
            let e = crate::media_catalog::tests::entry(&format!("m_{i:02}"), "video", Some("fresh"), 50);
            let mut a = AssetEntry::new(e.path.clone(), "video", AssetOrigin::Project);
            a.id = Some(e.id.clone());
            a.insight = Some(MediaInsight::of(&e));
            a
        })
        .collect();
    assets.push(AssetEntry::new("assets/sfx/pop.wav", "audio", AssetOrigin::Library));
    let fitted = describe_assets(&mut assets, Caps::EDIT);
    assert!(fitted.chars <= Caps::EDIT.budget, "{}", fitted.chars);
    assert!(assets[..60].iter().all(|a| !a.about.is_empty()));
    assert!(assets[60].about.is_empty(), "library files get no description");
    assert!(fitted.note().unwrap().contains("described briefly"));
}
