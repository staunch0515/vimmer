use super::*;
use crate::drama::tests::{helper_here, studio_in, SCRIPT};
use crate::drama::{create_in, new_project};

/// A storyboard whose people are drawn, in a studio of its own.
fn board(h: &LlmHelper, tmp: &Path) -> (Studio, PathBuf) {
    let studio = studio_in(tmp);
    let dir = PathBuf::from(new_project(&studio, None, "portrait").unwrap().dir);
    create_in(h, &dir, &tmp.join("work"), SCRIPT, "zh", "kling", &json!({"material": "老板娘：没有客人。", "follow": true}), None).unwrap();
    let key = view(h, &dir).unwrap()["items"][0]["id"].clone();
    assert_eq!(key, json!("character-owner"));
    (studio, dir)
}

fn view(h: &LlmHelper, dir: &Path) -> Result<Value, String> {
    crate::drama::view(h, dir)
}

fn tmp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("vimmer-series-{}-{name}", std::process::id()))
}

#[test]
fn a_series_gives_its_people_to_the_next_video() {
    let Some(h) = helper_here() else { return };
    let tmp = tmp("a");
    let (studio, dir) = board(&h, &tmp);
    let root = tmp.join("series");
    assert!(list_series(&studio, &root).is_empty());
    assert!(keep(&h, Path::new("ffmpeg"), &root, &dir, None, "  ").is_err());
    let id = keep(&h, Path::new("ffmpeg"), &root, &dir, None, " 面馆的故事 ").unwrap();
    assert_eq!(view(&h, &dir).unwrap()["series"], json!(id));
    let s = list_series(&studio, &root);
    assert_eq!((s.len(), s[0].name.as_str(), s[0].episodes, s[0].people[0].name.as_str(), s[0].language.as_str()), (1, "面馆的故事", 1, "老板娘", "zh"));
    let told = told(&studio, &root, &id).unwrap();
    assert_eq!((&told["episodes"][0]["title"], &told["characters"][0]["id"]), (&json!("小面馆"), &json!("owner")));
    assert!(told["episodes"][0]["text"].as_str().unwrap().contains("没有客人"));

    let two = PathBuf::from(new_project(&studio, None, "portrait").unwrap().dir);
    let script = SCRIPT.replace("woman, 38", "").replace("小面馆", "第二集");
    let folder = series_dir(&root, &id).unwrap();
    let v = create_in(&h, &two, &tmp.join("work"), &script, "zh", "kling", &json!({"series": id}), Some(&folder)).unwrap();
    assert_eq!(v["drama"]["characters"], view(&h, &dir).unwrap()["drama"]["characters"]);
    assert_eq!(list_series(&studio, &root)[0].episodes, 2);
    // A version of it is not another episode.
    version(&h, Path::new("ffmpeg"), &studio, &two, "Wide", &json!({"format": "landscape"}), &|_| Ok(())).unwrap();
    assert_eq!(list_series(&studio, &root)[0].episodes, 2);
    for bad in ["", "..", "s1/../../x", "nothing"] {
        assert!(series_dir(&root, bad).is_err(), "{bad}");
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn versions_are_projects_that_know_the_first_one() {
    let Some(h) = helper_here() else { return };
    let tmp = tmp("v");
    let (studio, dir) = board(&h, &tmp);
    let ffmpeg = Path::new("ffmpeg");
    assert_eq!(versions(&studio, &dir).unwrap().len(), 1);
    let wide = version(&h, ffmpeg, &studio, &dir, "Wide", &json!({"format": "landscape"}), &|_| Ok(())).unwrap();
    assert_eq!((wide.name.as_str(), wide.orientation.as_str()), ("小面馆 – Wide", "landscape"));
    // The user's script is still followed in another shape, and there is no video before there was one.
    assert_eq!((source_of(Path::new(&wide.dir))["follow"].clone(), Path::new(&wide.dir).join("drama/built.json").exists()), (json!(true), false));
    build(&h, ffmpeg, &dir).unwrap();
    let file = dir.join("timeline.json");
    std::fs::write(&file, std::fs::read_to_string(&file).unwrap().replace("\"volume\": 0.25", "\"volume\": 0.1")).unwrap();
    // From a version: a sister of it, with the user's own edits and its own words.
    let other = version(&h, ffmpeg, &studio, &dir, "Row", &json!({"replace": [["第二天", "第三天"]]}), &|_| Ok(())).unwrap();
    let t = std::fs::read_to_string(Path::new(&other.dir).join("timeline.json")).unwrap();
    assert!(t.contains("第三天") && !t.contains("第二天") && t.contains("\"volume\": 0.1"), "{t}");
    assert_eq!(source_of(Path::new(&other.dir))["follow"], json!(false));
    let third = version(&h, ffmpeg, &studio, Path::new(&other.dir), "Wide", &json!({"format": "landscape"}), &|_| Ok(())).unwrap();
    assert!(third.name.starts_with("小面馆 – Wide"), "{}", third.name);
    let all = versions(&studio, Path::new(&third.dir)).unwrap();
    assert_eq!(all.len(), 4);
    assert_eq!((all[0].dir.as_str(), all[0].what.as_str(), all[1].what.as_str()), (dir.canonicalize().unwrap().to_str().unwrap(), "", "Wide"));
    // One that did not work leaves nothing behind, and the first one is as it was.
    let before = studio.list().len();
    assert!(version(&h, ffmpeg, &studio, &dir, "Bad", &json!({"language": "ja"}), &|_| Err("The AI broke off.".into())).is_err());
    assert_eq!(studio.list().len(), before);
    assert_eq!(view(&h, &dir).unwrap()["drama"]["format"], json!("portrait"));
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn a_table_makes_a_video_of_each_row() {
    let Some(h) = helper_here() else { return };
    let tmp = tmp("t");
    let (studio, dir) = board(&h, &tmp);
    let file = tmp.join("days.csv");
    std::fs::write(&file, "哪天,谁\n第二天,老板娘\n第三天,老板娘\n,\n第五天,\n").unwrap();
    let r = rows(&h, &dir, &file, None).unwrap();
    let find: Vec<String> = r["columns"].as_array().unwrap().iter().map(|c| text(&c["find"])).collect();
    assert_eq!((find[0].as_str(), &r["rows"][0]["same"], r["rows"].as_array().unwrap().len()), ("第二天", &json!(true), 3));
    let made = make_rows(&h, Path::new("ffmpeg"), &studio, &dir, &file, &["第二天".into(), String::new()], &[1, 2, 9]).unwrap();
    assert_eq!(made.len(), 2);
    assert_eq!(view(&h, Path::new(made[0]["dir"].as_str().unwrap())).unwrap()["drama"]["shots"][1]["caption"], json!("第三天"));
    assert_eq!(made[1]["name"], json!("小面馆 – 第五天"));
    std::fs::write(&file, "哪天,谁\n").unwrap();
    assert!(rows(&h, &dir, &file, None).unwrap_err().contains("a line for each video"));
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn only_the_voices_a_run_needs_are_spoken() {
    let item = |id: &str, kind: &str, of: &str, state: &str, voices: Value| json!({"id": id, "kind": kind, "of": of, "state": state, "voices": voices});
    let v = json!({"drama": {"characters": [{"id": "a", "voice": "zf_001"}, {"id": "b", "voice": "zm_009"}, {"id": "c", "voice": "zm_010"}]}, "items": [
        item("voice-a", "voice", "a", "none", json!([])), item("voice-b", "voice", "b", "old", json!([])), item("voice-c", "voice", "c", "done", json!([])),
        item("shot-1", "shot", "shot-1", "none", json!(["voice-a"])), item("shot-2", "shot", "shot-2", "none", json!([]))]});
    assert_eq!(missing_voices(&v, &[]), ["zf_001", "zm_009"]);
    assert_eq!(missing_voices(&v, &["shot-1".into()]), ["zf_001"]);
    assert!(missing_voices(&v, &["shot-2".into()]).is_empty());
    assert_eq!(missing_voices(&v, &["voice-b".into()]), ["zm_009"]);
}

#[test]
fn only_what_presenters_still_have_to_say_is_spoken() {
    let item = |id: &str, state: &str, there: bool| json!({"id": id, "kind": "shot", "state": state, "speech": {"name": format!("zf_001-{id}.wav"), "voice": "zf_001", "line": "你好。", "there": there}});
    let v = json!({"items": [item("shot-1", "none", false), item("shot-2", "done", false), item("shot-3", "old", true), item("shot-4", "failed", false), {"id": "shot-5", "kind": "shot", "state": "none", "speech": null}]});
    let names = |only: &[String]| missing_speech(&v, only).into_iter().map(|x| x.0).collect::<Vec<_>>();
    assert_eq!(names(&[]), ["zf_001-shot-1.wav", "zf_001-shot-4.wav"]);
    assert_eq!(names(&["shot-4".into()]), ["zf_001-shot-4.wav"]);
    assert!(names(&["shot-5".into()]).is_empty());
}

/// With the voices of this computer: `cargo test real_voice -- --ignored --nocapture`.
#[test]
#[ignore]
fn real_voice_samples_are_long_enough() {
    let tmp = tmp("w");
    for (voice, language) in [("zf_001", "zh"), ("zm_009", "zh"), ("am_michael", "en")] {
        speak(&tmp.join("work"), &tmp, &[voice.into()], language).unwrap();
        let ms = vimmer_media::AudioProbe::duration_ms(&vimmer_media::FfmpegProbe { binary: crate::prefs::ffmpeg() }, &tmp.join(format!("drama/voices/{voice}.wav"))).unwrap();
        println!("{voice}: {ms} ms, {} bytes", tmp.join(format!("drama/voices/{voice}.wav")).metadata().unwrap().len());
        assert!((5_500..25_000).contains(&ms), "{voice}: {ms}");
    }
    // What a presenter says: the helper reads how long it is.
    speak_lines(&tmp.join("work"), &tmp, &[("zf_001-x.wav".into(), "zf_001".into(), "大家好，今天我来告诉你一件事。".into())]).unwrap();
    println!("kept: {}", std::env::var("KEEP").ok().map(|to| std::fs::copy(tmp.join("drama/speech/zf_001-x.wav"), to).is_ok()).unwrap_or(false));
    let _ = std::fs::remove_dir_all(&tmp);
}
