//! The description lines under the budget: small, large, stale and un-analyzed lists.

use serde_json::json;
use vimmer_media::{ManifestEntry, Span, Transcript, Understanding};

use super::*;

pub(crate) fn entry(id: &str, kind: &str, analysed: Option<&str>, transcript_segments: usize) -> ManifestEntry {
    let key = format!("key-{id}");
    let mut v = json!({
        "id": id, "path": format!("assets/{id}.mp4"), "kind": kind, "key": key, "bytes": 1000,
        "modifiedMs": 1, "durationMs": 60_000, "width": 1920, "height": 1080, "hasAudio": true, "addedMs": 1,
    });
    if let Some(k) = analysed {
        v["understanding"] = json!({
            "version": 1, "key": if k == "stale" { "old".to_string() } else { key.clone() }, "model": "claude-haiku-5-5", "atMs": 1,
            "summary": format!("{id}: 海边日落，一个人沿着沙滩走向镜头，远处有渔船。"),
            "tags": ["海滩", "日落", "人物", "远景", "渔船", "黄昏"],
            "shots": (0..6).map(|i| json!({"startMs": i * 10_000, "endMs": (i + 1) * 10_000, "text": format!("镜头 {i}：远景，海面和落日，人物慢慢走近")})).collect::<Vec<_>>(),
            "quality": {"usable": true, "notes": "前 1 秒手抖"},
        });
    }
    if transcript_segments > 0 {
        v["transcript"] = json!({
            "version": 1, "key": key, "language": "zh", "text": "x",
            "segments": (0..transcript_segments).map(|i| json!({"startMs": i * 2000, "endMs": i * 2000 + 1800, "text": format!("第 {i} 句：我们今天来看看这片海")})).collect::<Vec<_>>(),
        });
    }
    serde_json::from_value(v).unwrap()
}

fn fit_entries(entries: &[ManifestEntry], caps: Caps) -> Fitted {
    let insights: Vec<MediaInsight> = entries.iter().map(MediaInsight::of).collect();
    let items: Vec<(&str, Option<&MediaInsight>)> = entries.iter().zip(&insights).map(|(e, i)| (e.kind.as_str(), Some(i))).collect();
    fit(&items, caps)
}

#[test]
fn a_small_project_is_described_in_full() {
    let entries = [entry("m_a", "video", Some("fresh"), 3), entry("m_b", "image", Some("fresh"), 0)];
    let f = fit_entries(&entries, Caps::EDIT);
    assert_eq!(f.details, [Some(Detail::Full), Some(Detail::Full)]);
    assert_eq!(f.shortened, 0);
    assert_eq!(f.unanalyzed, 0);
    assert_eq!(f.note(), None);
    let video = &f.lines[0];
    assert!(video[0].starts_with("content: m_a: 海边日落"), "{video:?}");
    assert_eq!(video[1], "tags: 海滩, 日落, 人物, 远景, 渔船, 黄昏");
    assert!(video[2].starts_with("shots: [0.0–10.0 s] 镜头 0：远景"), "{}", video[2]);
    assert!(video[2].contains("[50.0–60.0 s] 镜头 5"));
    assert_eq!(video[3], "quality: usable; 前 1 秒手抖");
    assert_eq!(video[4], "speech: [0.0–1.8 s] 第 0 句：我们今天来看看这片海 | [2.0–3.8 s] 第 1 句：我们今天来看看这片海 | [4.0–5.8 s] 第 2 句：我们今天来看看这片海");
    // A picture: no shots, no speech line.
    assert_eq!(f.lines[1].len(), 3);
    assert!(f.chars <= EDIT_BUDGET_CHARS);
}

#[test]
fn a_long_transcript_is_cut_at_a_segment_with_a_note() {
    let entries = [entry("m_a", "video", Some("fresh"), 200)];
    let f = fit_entries(&entries, Caps::EDIT);
    let speech = f.lines[0].iter().find(|l| l.starts_with("speech:")).unwrap();
    assert!(speech.contains("transcript truncated:"), "{speech}");
    assert!(speech.ends_with("up to 399.8 s not shown)"), "{speech}");
    let shown = speech.matches("第 ").count();
    assert!(shown > 10 && shown < 200, "{shown}");
    // The cut is at a whole segment.
    assert!(!speech.contains("看看这片…"));
}

#[test]
fn a_large_project_is_described_more_tersely_but_nothing_is_dropped() {
    let entries: Vec<ManifestEntry> = (0..40).map(|i| entry(&format!("m_{i:02}"), "video", Some("fresh"), 40)).collect();
    let f = fit_entries(&entries, Caps::EDIT);
    assert_eq!(f.lines.len(), 40);
    assert!(f.lines.iter().all(|l| !l.is_empty() && l[0].starts_with("content: ")), "every file keeps its summary");
    assert!(f.chars <= EDIT_BUDGET_CHARS, "{} chars", f.chars);
    assert!(f.shortened > 0);
    assert!(f.details.contains(&Some(Detail::Bare)) || f.details.contains(&Some(Detail::Brief)));
    assert!(f.note().unwrap().contains("described briefly"));
    // The terse levels still carry counts.
    let bare = f.details.iter().position(|d| *d == Some(Detail::Bare));
    if let Some(i) = bare {
        assert!(f.lines[i].iter().any(|l| l == "shots: 6 (times and text omitted to fit)"), "{:?}", f.lines[i]);
        assert!(f.lines[i].iter().any(|l| l.starts_with("speech: 40 segments from 0.0 to 79.8 s")), "{:?}", f.lines[i]);
    }
    // The same input gives the same list.
    assert_eq!(fit_entries(&entries, Caps::EDIT), f);
}

#[test]
fn a_huge_project_goes_down_to_bare_and_is_still_sent_whole() {
    let entries: Vec<ManifestEntry> = (0..400).map(|i| entry(&format!("m_{i:03}"), "video", Some("fresh"), 10)).collect();
    let f = fit_entries(&entries, Caps::EDIT);
    assert!(f.details.iter().all(|d| *d == Some(Detail::Bare)));
    assert_eq!(f.lines.len(), 400);
    assert!(f.chars > EDIT_BUDGET_CHARS, "over the budget, but not dropped");
}

#[test]
fn stale_and_unanalyzed_files_are_marked_and_keep_their_transcript() {
    let entries = [
        entry("m_new", "video", None, 2),
        entry("m_old", "video", Some("stale"), 0),
        entry("m_pic", "image", None, 0),
    ];
    let f = fit_entries(&entries, Caps::EDIT);
    assert_eq!(f.unanalyzed, 3);
    assert_eq!(f.stale, 1);
    assert!(f.lines[0][0].starts_with("NOT ANALYZED: what it shows is unknown"));
    assert!(f.lines[0][1].starts_with("speech: [0.0–1.8 s]"), "the local transcript is still there");
    assert!(f.lines[1][0].starts_with("NOT ANALYZED (its analysis is out of date"));
    assert!(!f.lines[1].join("\n").contains("海边日落"), "a stale description is not shown");
    assert_eq!(f.lines[1][1], "speech: not transcribed yet");
    assert_eq!(f.lines[2], ["NOT ANALYZED: what it shows is unknown (analysing it in the asset panel would tell you)"]);
    let note = f.note().unwrap();
    assert!(note.contains("3 files are marked NOT ANALYZED"), "{note}");
    assert!(note.contains("in the asset panel"));
}

#[test]
fn silence_and_no_speech_are_told_apart() {
    let mut silent = entry("m_s", "video", Some("fresh"), 0);
    silent.has_audio = Some(false);
    let mut quiet = entry("m_q", "video", Some("fresh"), 0);
    quiet.transcript = Some(Transcript { version: 1, key: quiet.key.clone(), language: None, text: String::new(), segments: vec![], extra: Default::default() });
    let f = fit_entries(&[silent, quiet], Caps::EDIT);
    assert_eq!(f.lines[0].last().unwrap(), "sound: none");
    assert_eq!(f.lines[1].last().unwrap(), "speech: none (transcribed, nobody speaks)");
}

#[test]
fn an_unusable_file_says_so_at_every_level() {
    let mut e = entry("m_x", "video", Some("fresh"), 0);
    let u: &mut Understanding = e.understanding.as_mut().unwrap();
    u.quality = Some(vimmer_media::Quality { usable: false, notes: "全黑".into() });
    let i = MediaInsight::of(&e);
    for d in [Detail::Full, Detail::Brief, Detail::Bare] {
        assert!(about_lines("video", &i, d, Caps::EDIT).contains(&"quality: NOT USABLE: 全黑".to_string()), "{d:?}");
    }
}

#[test]
fn speech_in_a_range_needs_a_real_overlap() {
    let e = entry("m_a", "video", Some("fresh"), 3); // 0–1800, 2000–3800, 4000–5800
    let i = MediaInsight::of(&e);
    assert_eq!(i.speech_in(0, 1000, 300).len(), 1);
    assert_eq!(i.speech_in(1700, 2100, 300).len(), 0, "100 ms each side is not speech in the range");
    assert_eq!(i.speech_in(1000, 4500, 300).len(), 3);
    assert_eq!(i.speech_in(6000, 9000, 300).len(), 0);
    let s: &Span = i.speech_in(2500, 3000, 300)[0];
    assert_eq!(s.start_ms, 2000);
}
