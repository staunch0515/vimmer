//! "Import a video…" from made-up breakdowns: the review the dialog shows, edits (drop, text,
//! narration, another library scene for a layout's scenes), parts of a long video, the model gate
//! (nothing runs without a yes and without the very text shown; a stand-in helper, no network, no
//! key), the project written, and a cached analysis opening without ffmpeg.

use std::fs;
use std::os::unix::fs::PermissionsExt;

use serde_json::json;

use super::*;
use crate::studio::tests::Fixture;

fn library() -> Vec<SceneTemplate> {
    let (found, skipped) = scene_template::list(&crate::scene_templates::library_dir());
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
           "frame": {"frame": 0, "at_ms": start, "file": format!("frames/shot-{index:02}.jpg")}, "text": text,
           "speech": {"text": said, "sentences": []}})
}

fn doc(orientation: &str, shots: Vec<Value>, layouts: Value) -> Breakdown {
    let (w, h) = if orientation == "portrait" { (1080, 1920) } else { (1920, 1080) };
    let end = shots.last().map_or(0, |s| s["end_ms"].as_u64().unwrap());
    serde_json::from_value(json!({
        "schema": "vimmer-breakdown/1", "version": vimmer_media::breakdown::ANALYSIS_VERSION, "key": "k", "source": "garden-lesson.mp4",
        "video": {"width": w, "height": h, "fps": 25.0, "duration_ms": end, "frames": end / 40, "orientation": orientation,
                  "has_audio": true, "background": "#f2efe6", "accent": "#2f7d4f"},
        "text_recognition": {"available": true, "frames_read": 10},
        "speech": {"available": true, "language": "en", "text": "", "words": []},
        "music": {"analysed": false, "detected": false, "confidence": 0.0, "beats": 0},
        "layouts": layouts, "shots": shots, "timings": {"decode_ms": 0, "detect_ms": 0, "text_ms": 0, "speech_ms": 0, "music_ms": 21000, "total_ms": 21000}
    }))
    .unwrap()
}

/// A title, a card whose three rows light up in turn, three cards of one layout, an ending.
fn lesson(cards: usize, card_ms: u64) -> Breakdown {
    let mut shots = vec![shot(1, 0, 3000, "start", vec![item("Garden Words", "title", 0.3, 0.4, 0.12)], "Welcome to Garden Words.")];
    let rows = ["Water the roots.", "Water the roots at dawn.", "Water the roots at dawn, not at noon."];
    let mut text = vec![item("Growing a sentence", "title", 0.2, 0.08, 0.04)];
    let mut steps = Vec::new();
    for (n, row) in rows.iter().enumerate() {
        let y = 0.25 + n as f32 * 0.18;
        text.push(item(row, "body", 0.2, y, 0.05));
        let start = 500 + n as u64 * 2500;
        steps.push(json!({"index": n + 1, "start_ms": 3000 + start, "end_ms": 3000 + start + 2000, "start_frame": 0, "end_frame": 0,
            "region": {"x": 0.1, "y": y, "w": 0.8, "h": 0.12}, "kind": "highlight", "text": [row], "speech": {"text": row, "sentences": []}}));
    }
    let mut s = shot(2, 3000, 11_000, "cut", text, &rows.join(" "));
    s["steps"] = json!(steps);
    shots.push(s);
    let mut members = Vec::new();
    for k in 0..cards {
        let start = 11_000 + k as u64 * card_ms;
        let index = k + 3;
        let word = format!("Seedling {k}");
        let mut c = shot(index, start, start + card_ms, "cut", vec![
            item(&format!("Lesson {}", k / 40 + 1), "label", 0.03, 0.04, 0.04),
            item(&word, "title", 0.15, 0.3, 0.12),
            item(&format!("/ˈsiːdlɪŋ {k}/"), "body", 0.3, 0.5, 0.07),
            item("A young plant.", "body", 0.3, 0.68, 0.08),
        ], &format!("{word}. {word}."));
        c["layout"] = json!({"id": "A", "slots": [format!("Lesson {}", k / 40 + 1), word, format!("/ˈsiːdlɪŋ {k}/"), "A young plant."]});
        shots.push(c);
        members.push(index);
    }
    let end = 11_000 + cards as u64 * card_ms;
    shots.push(shot(cards + 3, end, end + 4000, "dissolve", vec![item("Subscribe for more", "title", 0.3, 0.45, 0.08)], "See you next time."));
    let slot = |name: &str, kind: &str| json!({"name": name, "kind": kind, "x": 0.1, "y": 0.1, "w": 0.5, "h": 0.1, "size": 0.1, "filled": cards});
    let layouts = json!([{"id": "A", "shots": members, "slots": [slot("label", "label"), slot("title", "title"), slot("body 1", "body"), slot("body 2", "body")]}]);
    doc("landscape", shots, layouts)
}

fn review_of(d: Breakdown) -> Review {
    review("r1", Path::new("/videos/garden-lesson.mp4"), Path::new("/nowhere"), d, library(), false).unwrap()
}

fn edit_of(r: &Review, n: usize) -> SceneEdit {
    let i = r.outline.scenes.iter().position(|s| s.n == n).unwrap();
    SceneEdit { n, template: r.rules[i].template.clone(), values: r.rules[i].values.clone(), speech: r.outline.scenes[i].speech.clone(), dropped: false }
}

#[test]
fn the_review_lists_every_scene_with_its_library_scene_and_the_layout_once() {
    let r = review_of(lesson(3, 4000));
    let v = review_view(&r);
    assert_eq!(v.scenes.len(), 6);
    assert_eq!(v.orientation, "landscape");
    assert_eq!(v.name, "garden-lesson remake");
    assert_eq!(v.layouts.len(), 1);
    assert_eq!(v.layouts[0].scenes, [3, 4, 5]);
    // Rows lit in turn become the rows scene, with its steps; the layout's cards share one scene.
    assert_eq!(v.scenes[1].mapping.template, "highlight-rows");
    assert_eq!(v.scenes[1].steps.len(), 3);
    let cards: Vec<&str> = v.scenes[2..5].iter().map(|s| s.mapping.template.as_str()).collect();
    assert!(cards.iter().all(|t| *t == cards[0]), "{cards:?}");
    // The phonetic line is kept and marked as one.
    assert!(v.scenes[2..5].iter().all(|s| s.texts.iter().any(|t| t.phonetic)), "{:?}", v.scenes[2].texts);
    // A short video is one part; only scenes of this format are offered, each with its text fields.
    assert_eq!(v.parts.len(), 1);
    assert_eq!((v.parts[0].first, v.parts[0].last, v.parts[0].scenes), (1, 6, 6));
    assert!(v.library.iter().all(|l| r.library.iter().any(|t| t.meta.id == l.id && t.supports(Format::Landscape))));
    let rows = v.library.iter().find(|l| l.id == "highlight-rows").unwrap();
    assert!(rows.slots.iter().all(|s| !s.id.is_empty()) && !rows.slots.is_empty());
    // The frame is shown only when the file is there (here it is not).
    assert!(v.scenes.iter().all(|s| s.frame.is_none()));
    assert_eq!(v.analysed_ms, 21000);
}

#[test]
fn edits_drop_scenes_set_the_narration_and_fit_the_text() {
    let r = review_of(lesson(3, 4000));
    let mut first = edit_of(&r, 1);
    let slot = r.library.iter().find(|t| t.meta.id == first.template).unwrap().meta.slots.iter().find(|s| s.kind == SlotKind::Text && !s.spoken).unwrap().clone();
    let max = slot.max.unwrap_or(40.0) as usize;
    first.values.insert(slot.id.clone(), json!("Welcome to the garden. ".repeat(max / 10 + 3)));
    first.speech = Some("  A new welcome.  ".into());
    let mut dropped = edit_of(&r, 4);
    dropped.dropped = true;
    let (o, maps) = edited(&r, &[first, dropped]).unwrap();
    assert_eq!(o.scenes.iter().map(|s| s.n).collect::<Vec<_>>(), [1, 2, 3, 5, 6]);
    assert_eq!(o.layouts[0].scenes, [3, 5], "the dropped card leaves its layout");
    assert_eq!(o.scenes[0].speech.as_deref(), Some("A new welcome."));
    let v = maps[0].values[&slot.id].as_str().unwrap();
    assert!(v.chars().count() <= max, "{v}");
    assert!(!maps[0].shortened.is_empty());
    assert_eq!(maps[0].by, "edited");
    assert_eq!(maps[1].by, "rules", "an untouched scene keeps the rules' mapping");
    // A scene the library does not have for this format is refused; dropping everything too.
    let mut bad = edit_of(&r, 2);
    bad.template = "no-such-scene".into();
    assert!(edited(&r, &[bad]).unwrap_err().contains("no-such-scene"));
    let all: Vec<SceneEdit> = r.outline.scenes.iter().map(|s| SceneEdit { dropped: true, ..edit_of(&r, s.n) }).collect();
    assert!(edited(&r, &all).is_err());
}

#[test]
fn a_layouts_scenes_change_library_scene_together_with_one_plan() {
    let r = review_of(lesson(3, 4000));
    let got = remap(&r, &[3, 4, 5], "statement").unwrap();
    assert_eq!(got.len(), 3);
    assert!(got.iter().all(|m| m.template == "statement"));
    // Each card keeps its own text, put in the same field.
    let keys: Vec<Vec<&String>> = got.iter().map(|m| m.values.iter().filter(|(_, v)| v.as_str().is_some_and(|t| !t.is_empty())).map(|(k, _)| k).collect()).collect();
    assert!(keys.iter().all(|k| *k == keys[0]), "{keys:?}");
    assert_ne!(got[0].values, got[1].values);
    assert!(remap(&r, &[3], "nope").is_err());
}

#[test]
fn the_model_preview_is_text_only_and_follows_the_edits() {
    let r = review_of(lesson(3, 4000));
    let mut drop = edit_of(&r, 6);
    drop.dropped = true;
    let p = model_preview(&r, &[drop], remake_ai::DEFAULT_MODEL, false).unwrap();
    assert!(!p.message.contains("Subscribe for more"), "a dropped scene is not sent");
    assert!(p.message.contains("Garden Words"));
    assert!(!p.message.contains("frames/") && !p.message.contains(".jpg") && !p.message.contains("/videos/"), "no picture, no path");
    assert_eq!(p.scenes, 5);
    assert!(p.usd > 0.0 && p.input_tokens > 0);
    assert!(!p.key_present && p.no_key_message.is_some());
}

const FAKE_PYTHON: &str = r#"#!/bin/sh
dir=$(dirname "$0")
echo run >> "$dir/runs"
while [ $# -gt 0 ]; do
  if [ "$1" = "--request" ]; then cp "$2" "$dir/request.json"; fi
  shift
done
cat "$dir/reply.json"
"#;

struct Helper {
    dir: PathBuf,
    helper: LlmHelper,
}

impl Helper {
    fn new(name: &str, reply: Value) -> Self {
        let dir = std::env::temp_dir().join(format!("vimmer-desktop-import-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let python = dir.join("python");
        fs::write(&python, FAKE_PYTHON).unwrap();
        fs::set_permissions(&python, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(dir.join("reply.json"), reply.to_string() + "\n").unwrap();
        let mut helper = LlmHelper::locate(Some(&python)).unwrap();
        helper.dir = dir.join("files");
        Self { dir, helper }
    }

    fn answer(name: &str, body: Value) -> Self {
        Self::new(name, json!({"ok": true, "reply_json": body.to_string(), "model": "claude-sonnet-5-5", "stop_reason": "end_turn", "warnings": [],
            "usage": {"input_tokens": 3000, "output_tokens": 800, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0, "cost_usd": 0.02}}))
    }

    fn runs(&self) -> usize {
        fs::read_to_string(self.dir.join("runs")).map_or(0, |s| s.lines().count())
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn model_args(r: &Review, edits: Vec<SceneEdit>, confirmed: bool) -> ModelArgs {
    let message = model_preview(r, &edits, remake_ai::DEFAULT_MODEL, true).unwrap().message;
    ModelArgs { review: r.id.clone(), edits, model: None, message, confirmed }
}

#[test]
fn nothing_is_sent_without_a_yes_without_a_key_or_when_the_text_changed() {
    let r = review_of(lesson(3, 4000));
    let h = Helper::answer("gate", json!({"units": [], "fills": []}));
    let work = h.dir.join("work");
    let no = run_model(&r, &model_args(&r, vec![], false), Some(&h.helper), &work, &Limits::none(), true, None);
    assert_eq!((no.ok, no.error_kind.as_deref()), (false, Some("not_confirmed")));
    let no_key = run_model(&r, &model_args(&r, vec![], true), Some(&h.helper), &work, &Limits::none(), false, None);
    assert_eq!(no_key.error_kind.as_deref(), Some("no_api_key"));
    // The person looked, then dropped a scene: what would go now is not what they saw.
    let mut seen = model_args(&r, vec![], true);
    let mut drop = edit_of(&r, 2);
    drop.dropped = true;
    seen.edits = vec![drop];
    let changed = run_model(&r, &seen, Some(&h.helper), &work, &Limits::none(), true, None);
    assert_eq!(changed.error_kind.as_deref(), Some("changed"));
    assert_eq!(h.runs(), 0, "the helper never ran");
}

#[test]
fn the_models_reply_says_what_changed_and_what_was_turned_down() {
    let r = review_of(lesson(3, 4000));
    let h = Helper::answer(
        "reply",
        json!({"units": [{"unit": "scene 1", "role": "intro", "scene": "statement", "note": ""},
                         {"unit": "scene 2", "role": "point", "scene": "not-in-the-library", "note": ""}],
               "fills": [{"unit": "scene 1", "slot": "statement", "from": "", "text": "Garden Words, sk-secret-test-000"}]}),
    );
    let a = model_args(&r, vec![], true);
    let got = run_model(&r, &a, Some(&h.helper), &h.dir.join("work"), &Limits::none(), true, Some("sk-secret-test-000"));
    assert!(got.ok, "{got:?}");
    assert_eq!(h.runs(), 2, "the turned-down choice is sent back once");
    assert_eq!(got.mappings.len(), 6);
    assert!(got.changed.iter().any(|c| c.scene == 1 && c.to == "statement"), "{:?}", got.changed);
    assert!(got.rejected.iter().any(|x| x.contains("not-in-the-library")), "{:?}", got.rejected);
    assert!(!serde_json::to_string(&got).unwrap().contains("sk-secret-test-000"), "the key never comes back");
    // What went is the text that was shown.
    let sent = fs::read_to_string(h.dir.join("request.json")).unwrap();
    assert!(sent.contains("Garden Words") && !sent.contains(".jpg"));
}

#[test]
fn a_failed_model_call_leaves_the_mapping_and_says_why() {
    let r = review_of(lesson(3, 4000));
    let h = Helper::new("fail", json!({"ok": false, "error": {"kind": "overloaded", "message": "try later"}}));
    let got = run_model(&r, &model_args(&r, vec![], true), Some(&h.helper), &h.dir.join("work"), &Limits::none(), true, None);
    assert!(!got.ok);
    assert!(got.mappings.is_empty(), "the dialog keeps the mapping it has");
    assert!(got.error.as_deref().is_some_and(|e| !e.is_empty()));
}

#[test]
fn a_project_is_written_with_its_sources_and_opens() {
    let fx = Fixture::new("import-create");
    let r = review_of(lesson(3, 4000));
    let mut drop = edit_of(&r, 4);
    drop.dropped = true;
    let mut narr = edit_of(&r, 2);
    narr.speech = Some("Water the roots, then wait.".into());
    let a = CreateArgs { review: r.id.clone(), edits: vec![drop, narr], part: None, name: "Garden / lesson".into(), mapped_by: None, model_request: None };
    let made = create(&fx.studio, &r, &a, Some("kokoro")).unwrap();
    assert_eq!(made.scenes, 5);
    assert!(made.failed.is_empty(), "{:?}", made.failed);
    let dir = PathBuf::from(&made.project.dir);
    assert_eq!(dir.parent().unwrap(), fx.studio.root().canonicalize().unwrap());
    assert_eq!(dir.file_name().unwrap(), "Garden lesson", "the folder name follows the project rules");
    for f in ["project.json", "timeline.json", "source/outline.json", "source/remake.json", "source/rows.csv"] {
        assert!(dir.join(f).is_file(), "{f}");
    }
    let opened = fx.studio.open(&made.project.dir).unwrap();
    let tl: Value = serde_json::from_str(&opened.timeline_json).unwrap();
    assert_eq!(tl["scenes"].as_array().unwrap().len(), 5);
    assert_eq!(tl["settings"]["tts"]["engine"], "kokoro");
    assert_eq!(tl["components"]["scenes"].as_array().unwrap().len(), 1, "the two cards left share a master");
    let report: Value = serde_json::from_str(&fs::read_to_string(dir.join("source/remake.json")).unwrap()).unwrap();
    assert_eq!(report["scenes"], json!([1, 2, 3, 5, 6]));
    assert!(report["mapped_by"].as_str().unwrap().contains("by hand"));
    let said = tl.to_string();
    assert!(said.contains("Water the roots, then wait."));
    // A second project of the same name goes beside it.
    let again = create(&fx.studio, &r, &a, None).unwrap();
    assert!(again.project.dir.ends_with("Garden lesson 2"), "{}", again.project.dir);
}

#[test]
fn a_long_video_is_made_one_part_at_a_time() {
    let fx = Fixture::new("import-parts");
    // About 21 minutes of cards: three parts.
    let r = review_of(lesson(160, 8000));
    let v = review_view(&r);
    assert!(v.parts.len() >= 3, "{:?}", v.parts);
    assert!(v.parts.iter().all(|p| p.duration_ms <= build::DEFAULT_PART_MS));
    assert_eq!(v.parts.iter().map(|p| p.scenes).sum::<usize>(), v.scenes.len());
    let a = CreateArgs { review: r.id.clone(), edits: vec![], part: Some(2), name: String::new(), mapped_by: None, model_request: Some("the text".into()) };
    let made = create(&fx.studio, &r, &a, None).unwrap();
    assert_eq!(made.scenes, v.parts[1].scenes);
    let dir = PathBuf::from(&made.project.dir);
    assert!(made.project.duration_ms <= 600_000);
    assert_eq!(fs::read_to_string(dir.join("source/model-request.txt")).unwrap(), "the text");
    let rows = fs::read_to_string(dir.join("source/rows.csv")).unwrap();
    assert_eq!(rows.lines().count(), v.scenes.len() + 1, "the table has every scene of the video");
    assert!(create(&fx.studio, &r, &CreateArgs { part: Some(9), ..a.clone() }, None).is_err());
}

#[test]
fn a_video_analysed_before_opens_without_running_anything() {
    let fx = Fixture::new("import-cached");
    let video = fx.root.join("garden.mp4");
    fs::write(&video, b"not really a video, but a file with a content key").unwrap();
    let cache_root = fx.root.join("media");
    let key = vimmer_media::quick_fingerprint(&video).unwrap();
    let dir = breakdown_dir(&cache_root, &key);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(vimmer_media::breakdown::BREAKDOWN_FILE), serde_json::to_string(&lesson(3, 4000)).unwrap()).unwrap();
    // No ffmpeg: a cached document needs none.
    let missing = fx.root.join("no-ffmpeg");
    assert_eq!(look(&video, &cache_root, &missing).unwrap(), (true, 27_000));
    let env = AnalyseEnv { ffmpeg: missing, cache_root, helper_cache: fx.root.join("ocr"), ocr_helper: None, whisper: None, whisper_missing: Some("none".into()) };
    let seen = Mutex::new(Vec::new());
    let (doc, at) = analyse(&video, &env, &Limits::none(), &|p| seen.lock().unwrap().push(p)).unwrap();
    assert_eq!(at, dir);
    assert_eq!(doc.shots.len(), 6);
    assert!(seen.lock().unwrap().is_empty(), "nothing ran");
    assert!(analyse(&fx.root.join("gone.mp4"), &env, &Limits::none(), &|_| {}).is_err());
}

#[test]
fn progress_lines_become_stages_and_long_videos_get_an_estimate() {
    assert_eq!(stage_of("reading the frames"), "frames");
    assert_eq!(stage_of("42 shots"), "shots");
    assert_eq!(stage_of("reading text in 120 frames"), "text");
    assert_eq!(stage_of("recognizing speech"), "speech");
    // About half a minute for a 100 s video, about 8 minutes for 35 minutes.
    assert!((30_000..45_000).contains(&estimate_ms(100_000)));
    assert!((420_000..540_000).contains(&estimate_ms(35 * 60_000)));
}

/// The whole path of the dialog on a real video, as the commands run it: the analysis (ffmpeg,
/// whisper, the helper built with the app), the review, and one part made a project. Opt-in and
/// local: `VIMMER_IMPORT_VIDEO=/path/video.mp4 VIMMER_IMPORT_ROOT=/some/folder cargo test
/// real_video -- --ignored --nocapture` (`VIMMER_IMPORT_CACHE`: the breakdown cache, default a
/// fresh one in the root; `VIMMER_IMPORT_PART`: the part; `VIMMER_IMPORT_CANCEL_AFTER`: seconds
/// after which the analysis is cancelled, to time the stop). Nothing is sent anywhere.
#[test]
#[ignore]
fn real_video() {
    let Some(video) = std::env::var_os("VIMMER_IMPORT_VIDEO").map(PathBuf::from) else { return };
    let root = PathBuf::from(std::env::var_os("VIMMER_IMPORT_ROOT").expect("VIMMER_IMPORT_ROOT"));
    fs::create_dir_all(&root).unwrap();
    let cache_root = std::env::var_os("VIMMER_IMPORT_CACHE").map(PathBuf::from).unwrap_or_else(|| root.join("media-cache"));
    let ffmpeg = crate::render::find_in_path("ffmpeg", &crate::render::user_path());
    let (whisper, whisper_missing) = match vimmer_media::transcribe::WhisperCli::locate(None, None, Some(&crate::render::user_path())) {
        Ok(mut w) => {
            w.ffmpeg = ffmpeg.clone();
            (Some(w), None)
        }
        Err(e) => (None, Some(e.to_string())),
    };
    let bundled = Path::new(env!("CARGO_MANIFEST_DIR")).join(BUNDLED_OCR_HELPER);
    let env = AnalyseEnv { ffmpeg: ffmpeg.clone(), cache_root: cache_root.clone(), helper_cache: root.join("no-ocr-cache"), ocr_helper: Some(bundled), whisper, whisper_missing };
    let (cached, duration) = look(&video, &cache_root, &ffmpeg).unwrap();
    println!("look: cached {cached}, {:.1} s, estimate {:.0} s", duration as f64 / 1000.0, estimate_ms(duration) as f64 / 1000.0);
    let stop = Arc::new(AtomicBool::new(false));
    if let Some(secs) = std::env::var("VIMMER_IMPORT_CANCEL_AFTER").ok().and_then(|s| s.parse::<u64>().ok()) {
        let flag = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(secs));
            flag.store(true, Ordering::Relaxed);
        });
    }
    let flag = stop.clone();
    let limits = Limits { timeout: None, cancelled: Arc::new(move || flag.load(Ordering::Relaxed)) };
    let started = std::time::Instant::now();
    let last = Mutex::new(String::new());
    let r = analyse(&video, &env, &limits, &|p| {
        let line = format!("{:>6.1} s  {:<7} {}", started.elapsed().as_secs_f64(), p.stage, p.message);
        let mut l = last.lock().unwrap();
        // Counted stages print every tenth of the way.
        let step = p.total.map(|t| (p.done.unwrap_or(0) * 10 / t.max(1)).to_string()).unwrap_or_default();
        if *l != format!("{}{}", p.stage, step) {
            println!("{line}");
            *l = format!("{}{}", p.stage, step);
        }
    });
    let (doc, dir) = match r {
        Ok(x) => x,
        Err(e) => {
            println!("analysis ended after {:.1} s: {e}", started.elapsed().as_secs_f64());
            return;
        }
    };
    println!("analysed in {:.1} s (text: {}, speech: {})", started.elapsed().as_secs_f64(), doc.text_recognition.available, doc.speech.available);
    let r = review("real", &video, &dir, doc, library(), cached).unwrap();
    let v = review_view(&r);
    println!("{} scenes, {} layouts, {} parts, frames shown: {}", v.scenes.len(), v.layouts.len(), v.parts.len(), v.scenes.iter().filter(|s| s.frame.is_some()).count());
    for p in &v.parts {
        println!("  part {}: scenes {}-{} ({}), {:.0} s", p.part, p.first, p.last, p.scenes, p.duration_ms as f64 / 1000.0);
    }
    let mut by: BTreeMap<String, usize> = BTreeMap::new();
    for s in &v.scenes {
        *by.entry(s.mapping.template.clone()).or_default() += 1;
    }
    println!("library scenes: {by:?}");
    let flags = |f: &dyn Fn(&SceneView) -> bool| v.scenes.iter().filter(|s| f(s)).count();
    println!(
        "flags: left out {}, shortened {}, uncertain {}, gap {}, speech unknown {}, steps {}",
        flags(&|s| !s.mapping.left_out.is_empty()),
        flags(&|s| !s.mapping.shortened.is_empty()),
        flags(&|s| !s.uncertain.is_empty()),
        flags(&|s| s.mapping.gap.is_some()),
        flags(&|s| s.speech.is_none()),
        flags(&|s| s.steps.len() >= 2)
    );
    let preview = model_preview(&r, &[], remake_ai::DEFAULT_MODEL, false).unwrap();
    println!("a model mapping would send {} characters, about {} + {} tokens, ${:.4} (not sent)", preview.message.chars().count(), preview.input_tokens, preview.output_tokens, preview.usd);
    let part = std::env::var("VIMMER_IMPORT_PART").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    let studio = Studio {
        settings_file: root.join("studio.json"),
        public_dir: crate::assets::public_dir(),
        ffmpeg,
        home: root.clone(),
        trash: Arc::new(|_| Err("no trash here".into())),
    };
    studio.set_root(&root.join("projects").display().to_string()).unwrap();
    let a = CreateArgs { review: "real".into(), edits: vec![], part: Some(part), name: projectish(&v, part), mapped_by: None, model_request: None };
    let made = create(&studio, &r, &a, None).unwrap();
    println!("made {} ({} scenes, {} failed, {:.1} s)", made.project.dir, made.scenes, made.failed.len(), made.project.duration_ms as f64 / 1000.0);
}

fn projectish(v: &ReviewView, part: usize) -> String {
    if v.parts.len() > 1 {
        format!("{} (part {part} of {})", v.name, v.parts.len())
    } else {
        v.name.clone()
    }
}
