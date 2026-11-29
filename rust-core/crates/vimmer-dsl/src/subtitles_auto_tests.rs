//! Tests of [`super`]. The first part moved here with the functions from
//! `vimmer-scheduler/src/wordsubs.rs` (P1 step 11), assertions unchanged; the helpers build the
//! dsl types instead of the scheduler's. The second part tests what step 11 added.

use super::*;
use crate::model::{AudioMapping, MotionType, Narration, Resolution};
use crate::resolve::{resolve, ClipFacts, SpeechFacts};
use crate::validate;

fn w(text: &str, start_ms: u64, end_ms: u64) -> Word {
    Word::new(text, start_ms, end_ms)
}

fn clip(start_ms: u64, scene_end_ms: u64) -> SpeechSource {
    SpeechSource::at(0, start_ms, scene_end_ms)
}

fn narrated(id: &str, ms: u64, text: &str) -> Scene {
    let mut s: Scene = serde_json::from_value(serde_json::json!({
        "id": id, "duration_ms": ms, "text": text, "motion": "static",
        "narration": {}, "audio": {"source": format!("generated/tts/{id}.wav"), "offset_ms": 0}
    }))
    .unwrap();
    s.motion = MotionType::Static;
    s
}

fn timeline_of(scenes: Vec<Scene>) -> VideoTimeline {
    VideoTimeline {
        components: None,
        brand: None,
        fps: 30,
        resolution: Resolution {
            width: 1920,
            height: 1080,
        },
        scenes,
        subtitles: vec![],
        music: None,
        subtitle_box: None,
        look: None,
        voiceover: vec![],
        avatar: None,
        settings: None,
    }
}

#[test]
fn sentences_and_long_lines_are_broken() {
    let words = vec![
        w("Hello ", 0, 100),
        w("there. ", 100, 200),
        w("This ", 300, 400),
        w("line, ", 400, 500),
        w("is ", 500, 600),
        w("long", 600, 700),
    ];
    assert_eq!(line_breaks(&words, 80), vec![0..2, 2..6]);
    // 11 columns: "This line, is" fits, adding "long" overflows, so the line is cut at
    // the comma and "is long" moves on.
    assert_eq!(line_breaks(&words, 11), vec![0..2, 2..4, 4..6]);
}

#[test]
fn cjk_counts_double_and_breaks_at_commas() {
    let text = "我们在西安，看钟楼和鼓楼。";
    let units = split_units(text);
    let words: Vec<Word> = units
        .iter()
        .enumerate()
        .map(|(i, u)| w(u, i as u64 * 100, i as u64 * 100 + 100))
        .collect();
    // 11 characters = 22 columns. With 16 columns the line breaks after the comma.
    let lines = line_breaks(&words, 16);
    assert_eq!(lines, vec![0..5, 5..11]);
}

#[test]
fn generated_cues_hold_join_and_respect_the_limit() {
    let words = vec![
        w(" One. ", 0, 400),
        w("Two. ", 900, 1300),
        w("Three.", 4000, 4500),
    ];
    let cues = cues_from_words(&words, 42, 4800);
    assert_eq!(cues.len(), 3);
    assert_eq!(
        (cues[0].start_ms, cues[0].end_ms),
        (0, 900),
        "joined to the next line"
    );
    assert_eq!(
        (cues[1].start_ms, cues[1].end_ms),
        (900, 1900),
        "held 600 ms"
    );
    assert_eq!(
        (cues[2].start_ms, cues[2].end_ms),
        (4000, 4800),
        "cut at the limit"
    );
    assert_eq!(cues[0].text, "One.");
    assert_eq!(cues[0].words[0].text, "One.");
    assert_eq!(cues[2].words[0].end_ms, 4500);
}

#[test]
fn fills_words_into_existing_cues_and_clamps_to_them() {
    let mut subs = vec![
        SubtitleCue::new(0, 1000, "Hello world"),
        SubtitleCue::new(1000, 3000, "again"),
        SubtitleCue::new(5000, 6000, "elsewhere"),
    ];
    let words = vec![
        w("Hello ", 100, 400),
        w("world ", 400, 1100),
        w("again", 1200, 1500),
    ];
    assert!(merge_clip_words(
        &mut subs,
        &clip(100, 3000),
        &words,
        42,
        true,
        &|_| true
    ));
    assert_eq!(subs.len(), 3);
    let spans: Vec<(u64, u64)> = subs[0]
        .words
        .iter()
        .map(|x| (x.start_ms, x.end_ms))
        .collect();
    assert_eq!(
        spans,
        vec![(100, 400), (400, 1000)],
        "clamped to the cue end"
    );
    assert_eq!(subs[1].words[0].start_ms, 1200);
    assert!(subs[2].words.is_empty(), "cue outside the clip untouched");
}

/// Two narrated scenes, 0-3 s and 3-6 s, and an imported cue that starts 300 ms before the
/// first scene ends but carries the second scene's text.
fn cross_scene_setup() -> (Vec<SubtitleCue>, Vec<SpeechSource>, Vec<Vec<Word>>) {
    let subs = vec![
        SubtitleCue::new(0, 2600, "Hello big world."),
        SubtitleCue::new(2700, 5500, "Bye now friends."),
    ];
    let mut b = clip(3000, 6000);
    b.scene_index = 1;
    let clips = vec![clip(0, 3000), b];
    let words = vec![
        vec![
            w("Hello ", 100, 500),
            w("big ", 500, 900),
            w("world.", 900, 2000),
        ],
        vec![
            w("Bye ", 3100, 3500),
            w("now ", 3500, 4000),
            w("friends.", 4000, 5000),
        ],
    ];
    (subs, clips, words)
}

fn spans(cue: &SubtitleCue) -> Vec<(u64, u64)> {
    cue.words.iter().map(|x| (x.start_ms, x.end_ms)).collect()
}

#[test]
fn a_cue_crossing_into_the_next_scene_is_timed_from_the_narration_it_matches() {
    let (mut subs, clips, words) = cross_scene_setup();
    let clip_words: Vec<Option<Vec<Word>>> = words.iter().cloned().map(Some).collect();
    let owners = assign_cues(&subs, &clips, &clip_words);
    assert_eq!(
        owners,
        vec![Some(0), Some(1)],
        "assigned by text, not by first overlap"
    );
    for (k, clip) in clips.iter().enumerate() {
        assert!(merge_clip_words(
            &mut subs,
            clip,
            &words[k],
            42,
            false,
            &|i| owners[i] == Some(k)
        ));
    }
    assert_eq!(spans(&subs[0]), vec![(100, 500), (500, 900), (900, 2000)]);
    assert_eq!(
        spans(&subs[1]),
        vec![(3100, 3500), (3500, 4000), (4000, 5000)],
        "real timing from the second scene, not zero-length words at the cue start"
    );
}

#[test]
fn mostly_zero_length_words_are_not_written_and_a_later_clip_fills_them() {
    // Without the assignment (every overlapping cue claimed), the first clip still matches
    // more than half of all cue text, which used to stamp the second cue with zero-length
    // words at 2700 ms and stop the second clip from fixing it.
    let (mut subs, clips, words) = cross_scene_setup();
    assert!(merge_clip_words(
        &mut subs,
        &clips[0],
        &words[0],
        42,
        false,
        &|_| true
    ));
    assert_eq!(spans(&subs[0]), vec![(100, 500), (500, 900), (900, 2000)]);
    assert!(subs[1].words.is_empty(), "left for a later clip");
    assert!(merge_clip_words(
        &mut subs,
        &clips[1],
        &words[1],
        42,
        false,
        &|_| true
    ));
    assert_eq!(
        spans(&subs[1]),
        vec![(3100, 3500), (3500, 4000), (4000, 5000)]
    );
}

#[test]
fn a_cue_inside_one_clip_still_goes_to_that_clip() {
    let (subs, clips, words) = cross_scene_setup();
    // Only the first clip was recognized: the second cue has no other candidate.
    let clip_words = vec![Some(words[0].clone()), None];
    assert_eq!(
        assign_cues(&subs, &clips, &clip_words),
        vec![Some(0), Some(0)]
    );
    // A cue that already has words is never reassigned.
    let mut filled = subs.clone();
    filled[0].words = vec![WordTiming {
        text: "Hello big world.".into(),
        start_ms: 0,
        end_ms: 2000,
    }];
    let clip_words: Vec<Option<Vec<Word>>> = words.into_iter().map(Some).collect();
    assert_eq!(
        assign_cues(&filled, &clips, &clip_words),
        vec![None, Some(1)]
    );
}

#[test]
fn words_that_no_longer_spell_the_text_are_dropped() {
    let word = |text: &str, start_ms: u64, end_ms: u64| WordTiming {
        text: text.into(),
        start_ms,
        end_ms,
    };
    let mut a = SubtitleCue::new(0, 1000, "Hello there");
    a.words = vec![word("Hello ", 0, 400), word("world", 400, 900)];
    let mut b = SubtitleCue::new(1000, 2000, " Hello  world ");
    b.words = vec![word("Hello ", 1000, 1400), word("world", 1400, 1900)];
    let mut subs = vec![a, b.clone()];
    let mut warnings = vec![];
    drop_stale_words(&mut subs, &mut warnings);
    assert!(subs[0].words.is_empty(), "edited text: timed again");
    assert_eq!(subs[1], b, "whitespace-only difference keeps the words");
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].starts_with("subtitle 1:"), "{warnings:?}");
    assert!(words_match_text(
        "你好",
        &[word("你", 0, 1), word("好", 1, 2)]
    ));
    assert!(!words_match_text(
        "你好！",
        &[word("你", 0, 1), word("好", 1, 2)]
    ));
}

#[test]
fn unrelated_existing_cues_are_reported_and_left_alone() {
    let mut subs = vec![SubtitleCue::new(0, 1000, "完全不同")];
    let words = vec![w("Hello ", 100, 400), w("world", 400, 900)];
    assert!(!merge_clip_words(
        &mut subs,
        &clip(0, 1000),
        &words,
        42,
        true,
        &|_| true
    ));
    assert!(subs[0].words.is_empty());
}

#[test]
fn generates_cues_when_none_cover_the_clip() {
    let mut subs = vec![SubtitleCue::new(9000, 9500, "later")];
    let words = vec![w("你", 1000, 1200), w("好。", 1200, 1500)];
    assert!(merge_clip_words(
        &mut subs,
        &clip(1000, 3000),
        &words,
        42,
        true,
        &|_| true
    ));
    assert_eq!(subs.len(), 2);
    assert_eq!(subs[1].text, "你好。");
    assert_eq!((subs[1].start_ms, subs[1].end_ms), (1000, 2100));
}

#[test]
fn clip_end_never_passes_the_validated_timeline_length() {
    // 4920 ms and 4650 ms round up to 148 and 140 frames: frame time 9600 ms, sum 9570 ms.
    let t = timeline_of(vec![
        narrated("zh", 4920, "你好。"),
        narrated("ja", 4650, "こんにちは。"),
    ]);
    let clips = narration_sources(&t);
    assert_eq!(clips[1].scene_end_ms, 9_570);
    assert_eq!(t.total_duration_ms(), 9_570);
    let mut subs = vec![];
    let words = vec![w("こん", 4_950, 6_000), w("にちは。", 6_000, 9_500)];
    assert!(merge_clip_words(
        &mut subs,
        &clips[1],
        &words,
        42,
        true,
        &|_| true
    ));
    assert_eq!(
        subs[0].end_ms, 9_570,
        "held line is cut at the validated end"
    );
}

fn three_languages() -> (VideoTimeline, Vec<SpeechSource>) {
    let mut t = timeline_of(vec![
        narrated("en", 2000, "Hello."),
        narrated("zh", 2000, "你好。"),
        narrated("ja", 2000, "こんにちは。"),
    ]);
    t.subtitles = vec![SubtitleCue::new(0, 1000, "Hello.")];
    let clips = narration_sources(&t);
    (t, clips)
}

#[test]
fn by_default_only_clips_with_cues_are_timed() {
    let (t, clips) = three_languages();
    // Only the English scene has a cue.
    let kept = clips_to_time(&t.subtitles, clips.clone(), AutoSubtitles::Off);
    assert_eq!(kept.len(), 1);
    assert_eq!(t.scenes[kept[0].scene_index].id, "en");
    assert_eq!(
        clips_to_time(&t.subtitles, clips.clone(), AutoSubtitles::All).len(),
        3
    );
    // A cue that already has words needs nothing.
    let mut filled = t.subtitles.clone();
    filled[0].words = vec![WordTiming {
        text: "Hello.".into(),
        start_ms: 0,
        end_ms: 500,
    }];
    assert!(clips_to_time(&filled, clips, AutoSubtitles::Off).is_empty());
}

#[test]
fn by_default_no_cue_is_generated_for_narration_without_cues() {
    let mut subs = vec![SubtitleCue::new(9000, 9500, "later")];
    let words = vec![w("你", 1000, 1200), w("好。", 1200, 1500)];
    assert!(merge_clip_words(
        &mut subs,
        &clip(1000, 3000),
        &words,
        42,
        false,
        &|_| true
    ));
    assert_eq!(subs, vec![SubtitleCue::new(9000, 9500, "later")]);
    assert!(merge_clip_words(
        &mut subs,
        &clip(1000, 3000),
        &words,
        42,
        true,
        &|_| true
    ));
    assert_eq!(subs.len(), 2, "generated when switched on");
}

fn layer(json: &str) -> crate::Layer {
    serde_json::from_str(json).unwrap()
}

fn shown(text: &str) -> Scene {
    narrated("s", 4000, text)
}

#[test]
fn visible_key_ignores_case_punctuation_spacing_and_width() {
    assert_eq!(visible_key("Hello, World!"), "helloworld");
    assert_eq!(visible_key("Ｈｅｌｌｏ，　Ｗｏｒｌｄ！"), "helloworld");
    assert_eq!(visible_key("  hello\nworld... "), "helloworld");
    assert_eq!(visible_key("你好，世界。"), visible_key("你好 世界!"));
    assert_eq!(visible_key("「ＡＩ」で変わる、未来。"), "aiで変わる未来");
    assert_eq!(visible_key("Tip 1: don't"), "tip1dont");
}

#[test]
fn narration_matching_the_scene_text_is_on_screen() {
    // English: punctuation, case and spacing differ.
    let s = shown("Tip one: grind your beans right before brewing.");
    assert!(narration_on_screen(
        &s,
        "tip one — Grind your beans  right before brewing",
        0
    ));
    // Chinese: full-width punctuation on screen, half-width in the narration.
    let s = shown("在西安的钟楼下，每一个字都会亮起来。");
    assert!(narration_on_screen(
        &s,
        "在西安的钟楼下,每一个字都会亮起来.",
        0
    ));
    // Japanese with full-width Latin letters on screen.
    let s = shown("ＡＩで、未来が変わる！");
    assert!(narration_on_screen(&s, "AIで未来が変わる。", 0));
    // The narration is a part of a longer on-screen text: every spoken word is shown.
    let s = shown("Small changes, big flavor. Try it tomorrow.");
    assert!(narration_on_screen(&s, "Small changes, big flavor.", 0));
}

#[test]
fn narration_longer_than_the_on_screen_text_is_not() {
    let s = shown("Grind fresh");
    assert!(!narration_on_screen(
        &s,
        "Tip one: grind your beans right before brewing.",
        0
    ));
    let s = shown("西安钟楼");
    assert!(!narration_on_screen(&s, "西安钟楼，古城的中心。", 0));
    let s = shown("桜");
    assert!(!narration_on_screen(&s, "桜の季節がやってきました。", 0));
    // Same words in another order are not the same sentence.
    let s = shown("big flavor, small changes");
    assert!(!narration_on_screen(&s, "Small changes, big flavor.", 0));
    // A different word.
    let s = shown("Use water just off the boil.");
    assert!(!narration_on_screen(
        &s,
        "Use water just below the boil.",
        0
    ));
}

#[test]
fn text_layers_on_screen_during_the_narration_count() {
    let mut s = shown("Coffee");
    s.layers = vec![layer(
        r#"{"id":"t","kind":"text","x":0,"y":0,"width":1,"text":"Grind your beans right before brewing!"}"#,
    )];
    assert!(narration_on_screen(
        &s,
        "Grind your beans right before brewing.",
        0
    ));
    // Split between a layer under the scene text and the scene text itself, in drawing
    // order.
    let mut s = shown("right before brewing.");
    s.layers = vec![layer(
        r#"{"id":"t","kind":"text","x":0,"y":0,"width":1,"z":-1,"text":"Grind your beans"}"#,
    )];
    assert!(narration_on_screen(
        &s,
        "Grind your beans right before brewing.",
        0
    ));
    // A lower third's title and subtitle.
    let mut s = shown("Coffee");
    s.layers = vec![layer(
        r#"{"id":"l","kind":"lower_third","x":0,"y":0.7,"width":0.6,"height":0.15,"title":"Ada Lovelace","subtitle":"First programmer"}"#,
    )];
    assert!(narration_on_screen(
        &s,
        "Ada Lovelace, first programmer.",
        0
    ));
    // A layer that is gone before the narration starts, or invisible, does not count.
    let mut s = shown("Coffee");
    s.layers = vec![
        layer(
            r#"{"id":"a","kind":"text","x":0,"y":0,"width":1,"end_ms":500,"text":"Grind your beans."}"#,
        ),
        layer(
            r#"{"id":"b","kind":"text","x":0,"y":0,"width":1,"opacity":0,"text":"Grind your beans."}"#,
        ),
    ];
    assert!(!narration_on_screen(&s, "Grind your beans.", 800));
    assert!(narration_on_screen(&s, "Grind your beans.", 200));
}

#[test]
fn auto_subtitles_on_skips_only_narration_already_on_screen() {
    let (t, mut clips) = three_languages();
    // Every narration in these scenes is their scene text.
    assert!(clips.iter().all(|c| c.on_screen));
    // `on`: the English clip still has a cue to fill; the others are on screen.
    let kept = clips_to_time(&t.subtitles, clips.clone(), AutoSubtitles::On);
    assert_eq!(
        kept,
        clips_to_time(&t.subtitles, clips.clone(), AutoSubtitles::Off)
    );
    // Narration that is not on screen is still subtitled.
    clips[2].on_screen = false;
    let kept = clips_to_time(&t.subtitles, clips.clone(), AutoSubtitles::On);
    let ids: Vec<&str> = kept
        .iter()
        .map(|c| t.scenes[c.scene_index].id.as_str())
        .collect();
    assert_eq!(ids, ["en", "ja"]);
    assert!(!AutoSubtitles::On.generates(&clips[1]));
    assert!(AutoSubtitles::On.generates(&clips[2]));
    assert!(AutoSubtitles::All.generates(&clips[1]));
    assert!(!AutoSubtitles::Off.generates(&clips[2]));
}

// --- recordings and the voice-over track -------------------------------------------------------

fn plain(id: &str, ms: u64, text: Option<&str>, audio: Option<&str>) -> Scene {
    let mut s = narrated(id, ms, text.unwrap_or(""));
    s.text = text.map(String::from);
    s.narration = None;
    s.audio = audio.map(|a| AudioMapping {
        source: a.into(),
        offset_ms: 0,
    });
    s
}

#[test]
fn heard_video_clips_are_speech_without_a_script() {
    let sound = |scene: usize, from: u64, to: u64| HeardClip {
        scene,
        from_frame: from,
        to_frame: to,
        audio: format!("generated/videos/s{scene}-{from}.wav"),
        clip: None,
    };
    let t = timeline_of(vec![
        plain("a", 2000, None, None),
        plain("b", 3000, Some("Shown."), None),
        plain("c", 2000, Some("Read."), Some("assets/recordings/c-1.wav")),
    ]);
    // Scene b: a background clip and, starting inside it, a picture-in-picture; scene c has
    // its own audio.
    let sounds = [sound(0, 0, 45), sound(1, 0, 90), sound(1, 30, 60), sound(2, 0, 60)];
    let clips = clip_sound_sources(&t, &sounds);
    let spans: Vec<(usize, u64, u64)> = clips.iter().map(|c| (c.scene_index, c.start_ms, c.scene_end_ms)).collect();
    assert_eq!(spans, vec![(0, 0, 1500), (1, 2000, 5000)]);
    assert!(clips.iter().all(|c| c.kind == SourceKind::ClipSound && c.text.is_empty() && !c.on_screen));
    assert!(clips[0].audio.ends_with("generated/videos/s0-0.wav"));
    // Cues are made with auto-subtitles on, not when it is off and no cue waits for timing.
    assert_eq!(clips_to_time(&[], clips.clone(), AutoSubtitles::Off).len(), 0);
    assert_eq!(clips_to_time(&[], clips, AutoSubtitles::On).len(), 2);
    // A voice-over track carries the speech: clip sounds are left alone.
    let mut with_vo = t.clone();
    with_vo.voiceover = serde_json::from_value(serde_json::json!([{"id":"vo","source":"assets/recordings/vo.wav","start_ms":0}])).unwrap();
    assert!(clip_sound_sources(&with_vo, &sounds).is_empty());
}

#[test]
fn only_recordings_count_among_scene_audio() {
    assert!(is_recording_path("assets/recordings/intro-1.wav"));
    assert!(is_recording_path("recordings/a.wav"));
    assert!(!is_recording_path("assets/music/recordings.wav"));
    assert!(!is_recording_path("assets/voice.wav"));
    let t = timeline_of(vec![
        plain("a", 2000, Some("Hello there."), Some("assets/recordings/a-1.wav")),
        plain("b", 2000, Some("Music."), Some("assets/music/loop.m4a")),
        narrated("c", 2000, "Synth."),
    ]);
    assert_eq!(recorded_scenes(&t), vec![0]);
    // Without the render's list (old callers): no recording is timed.
    assert!(recording_sources(&t, &[]).is_empty());
    let clips = recording_sources(&t, &recorded_scenes(&t));
    assert_eq!(clips.len(), 1);
    assert_eq!(clips[0].kind, SourceKind::Recording);
    assert_eq!(clips[0].text, "Hello there.");
    assert_eq!((clips[0].start_ms, clips[0].scene_end_ms), (0, 2000));
    assert!(clips[0].on_screen);
    // Synthesized narration is found as before, and only it.
    let narr = narration_sources(&t);
    assert_eq!(narr.len(), 1);
    assert_eq!(narr[0].kind, SourceKind::Narration);
}

#[test]
fn scripts_join_with_a_space_except_between_cjk() {
    assert_eq!(join_scripts(["Hello.", " World. "]), "Hello. World.");
    assert_eq!(join_scripts(["你好。", "世界"]), "你好。 世界", "punctuation is not CJK");
    assert_eq!(join_scripts(["你好", "世界"]), "你好世界");
    assert_eq!(join_scripts(["", "a"]), "a");
    let mut s = plain("s", 1000, Some("Shown"), None);
    assert_eq!(script_of(&s), "Shown");
    s.narration = Some(Narration {
        voice: None,
        text: Some(" Said ".into()),
    });
    assert_eq!(script_of(&s), "Said");
    s.text = None;
    s.narration = None;
    assert_eq!(script_of(&s), "");
}

#[test]
fn voiceover_clips_speak_the_scenes_they_cover() {
    let mut t = timeline_of(vec![
        plain("intro", 2000, Some("Title"), None),
        plain("a", 3000, Some("Every morning."), None),
        plain("b", 3000, Some("Grind the beans."), None),
        plain("c", 2000, Some("Enjoy."), None),
    ]);
    t.voiceover = vec![crate::VoiceoverClip {
        id: "vo".into(),
        source: "rec/vo.wav".into(),
        start_ms: 2010,
        trim_start_ms: 0,
        trim_end_ms: 0,
        gain: 1.0,
        auto_subtitles: None,
    }];
    // 5 s of file: plays 2000..7000 (start on frame 60), over a and b.
    let clips = voiceover_sources(&t, &|_| Some(5000));
    assert_eq!(clips.len(), 1);
    let c = &clips[0];
    assert_eq!(c.kind, SourceKind::Voiceover("vo".into()));
    assert_eq!(c.text, "Every morning. Grind the beans.");
    assert_eq!((c.start_ms, c.scene_end_ms, c.scene_index), (2000, 7000, 1));
    assert!(c.on_screen);
    assert_eq!(c.who(&t), "voice-over clip `vo`");
    // A file longer than the video: cues stop at the end of the video.
    let long = voiceover_sources(&t, &|_| Some(60_000));
    assert_eq!(long[0].scene_end_ms, 10_000);
    assert_eq!(long[0].text, "Every morning. Grind the beans. Enjoy.");
}

// ---------------------------------------------------------------------------------------------
// Step 11: lines of unscripted speech
// ---------------------------------------------------------------------------------------------

/// Units of recognized text as `measure` hands them over: each whisper token's characters share
/// its time, and every unit after the first of a token is `joined`.
fn heard(tokens: &[(&str, u64, u64)]) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::new();
    for &(text, start, end) in tokens {
        let units = split_units(text);
        if units.is_empty() {
            // Punctuation of its own: it rides on the unit before, and extends it.
            if let Some(last) = out.last_mut() {
                last.text.push_str(text);
                last.end_ms = end;
            }
            continue;
        }
        let n = units.len() as u64;
        for (k, u) in units.into_iter().enumerate() {
            let k = k as u64;
            out.push(Word {
                text: u,
                start_ms: start + (end - start) * k / n,
                end_ms: start + (end - start) * (k + 1) / n,
                joined: k > 0,
            });
        }
    }
    out
}

fn line_texts(words: &[Word], lines: &[std::ops::Range<usize>]) -> Vec<String> {
    lines
        .iter()
        .map(|r| words[r.clone()].iter().map(|w| w.text.as_str()).collect())
        .collect()
}

/// The reported case: what whisper-cli (large-v3-turbo) heard from `say -v Tingting` saying
/// 我们今天去富士山看日出，然后回到东京吃拉面。 — 富, 士 and 山 come as three tokens.
fn fuji() -> Vec<Word> {
    heard(&[
        ("我们", 10, 440),
        ("今天", 440, 880),
        ("去", 880, 990),
        ("富", 1110, 1320),
        ("士", 1320, 1520),
        ("山", 1540, 1690),
        ("看", 1790, 1980),
        ("日", 1980, 2140),
        ("出", 2190, 2420),
        (",", 2420, 2460),
        ("然后", 2790, 3000),
        ("回", 3090, 3230),
        ("到", 3310, 3550),
        ("东", 3550, 3790),
        ("京", 3790, 4030),
        ("吃", 4030, 4270),
        ("拉", 4270, 4510),
        ("面", 4510, 4810),
        ("。", 4810, 4820),
    ])
}

#[test]
fn a_proper_noun_is_never_split_across_lines_of_heard_speech() {
    let words = fuji();
    // Six characters a line: the script's rule cuts wherever the line is full, here "富" | "士山".
    let old = line_texts(&words, &line_breaks(&words, 12));
    assert_eq!(old[0], "我们今天去富");
    assert!(old[1].starts_with("士山"), "{old:?}");
    // Heard speech is cut at the speaker's pauses, between tokens: 富士山 stays whole.
    let new = line_texts(&words, &line_breaks_unscripted(&words, 12));
    assert_eq!(new, vec!["我们今天去", "富士山", "看日出,", "然后回到东京", "吃拉面。"]);
    for line in &new {
        assert!(line.chars().count() * 2 <= 12 + 1, "within the width: {line}");
    }
    // The cues say the same.
    let cues = cues_from_words_with(&words, 12, 10_000, true);
    let texts: Vec<&str> = cues.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(texts, ["我们今天去", "富士山", "看日出,", "然后回到东京", "吃拉面。"]);
    // At the landscape width (43 columns of text) the sentence breaks after its comma, as the
    // script's rule would.
    let wide = line_texts(&words, &line_breaks_unscripted(&words, 42));
    assert_eq!(wide, vec!["我们今天去富士山看日出,", "然后回到东京吃拉面。"]);
    assert_eq!(wide, line_texts(&words, &line_breaks(&words, 42)));
}

#[test]
fn a_portrait_line_breaks_at_the_phrase_not_inside_the_name() {
    // 28 columns (a 9:16 frame) end right after 富: the script's rule gives "…去富" | "士山…".
    let words = heard(&[
        ("我们", 0, 400),
        ("旅行", 400, 800),
        ("先", 900, 1000),
        ("到", 1000, 1100),
        ("东京", 1100, 1600),
        ("然后", 1800, 2200),
        ("坐车", 2200, 2600),
        ("去", 2750, 2900),
        ("富", 2900, 3100),
        ("士", 3100, 3300),
        ("山", 3320, 3500),
        ("脚下", 3500, 3900),
        ("看", 3950, 4100),
        ("红叶", 4100, 4600),
    ]);
    let old = line_texts(&words, &line_breaks(&words, 28));
    assert!(old[0].ends_with("去富") && old[1].starts_with("士山"), "{old:?}");
    let new = line_texts(&words, &line_breaks_unscripted(&words, 28));
    assert_eq!(new, vec!["我们旅行先到东京", "然后坐车去富士山脚下看红叶"]);
}

#[test]
fn heard_english_breaks_between_words_and_a_long_token_still_breaks() {
    // Sub-word tokens (" spe" "ech") stay one unit; the break goes to the longest pause.
    let words = heard(&[
        (" Speech", 0, 300),
        (" heard", 300, 600),
        (" in", 600, 700),
        (" the", 700, 800),
        (" clip", 800, 1100),
        (" today", 1500, 1900),
        (" sounds", 1900, 2300),
        (" fine.", 2300, 2600),
    ]);
    let lines = line_texts(&words, &line_breaks_unscripted(&words, 24));
    assert_eq!(lines, vec![" Speech heard in the clip", " today sounds fine."]);
    // One token wider than a line: cut where it overflows, as for a script.
    let long = heard(&[("超级无敌长的一个词语", 0, 1000)]);
    let lines = line_breaks_unscripted(&long, 8);
    assert_eq!(lines.iter().map(|r| r.len()).sum::<usize>(), long.len());
    assert!(lines.len() > 1);
}

// ---------------------------------------------------------------------------------------------
// Step 11: clips, markers, write-back
// ---------------------------------------------------------------------------------------------

#[test]
fn a_clips_sound_is_mapped_through_trim_speed_and_loop() {
    let words = vec![w("a", 500, 900), w("b", 1_500, 1_900), w("c", 3_100, 3_500)];
    // From 1000 ms of the file, 2000 ms of it, at double speed: one pass is 1000 ms.
    let map = ClipMap {
        trim_start_ms: 1_000,
        source_ms: 2_000,
        speed: 2.0,
        pass_ms: 1_000,
        span_ms: 2_500,
        looped: false,
    };
    let placed = map.place(&words);
    assert_eq!(placed, vec![w("b", 250, 450)], "only what is played, at its speed");
    let looped = ClipMap { looped: true, ..map };
    let placed: Vec<(u64, u64)> = looped.place(&words).iter().map(|w| (w.start_ms, w.end_ms)).collect();
    assert_eq!(placed, vec![(250, 450), (1_250, 1_450), (2_250, 2_450)], "once per pass");
}

const SPOKEN: &str = "你好世界。";

/// A narrated scene (its synthesized file attached), with the given auto-subtitle setting.
fn spoken_timeline(auto: &str) -> VideoTimeline {
    serde_json::from_value(serde_json::json!({
        "fps": 30, "resolution": {"width": 1920, "height": 1080},
        "settings": {"subtitles": {"auto": auto}},
        "scenes": [
            {"id": "a", "duration_ms": 3000, "text": "Hello", "narration": {"text": SPOKEN},
             "audio": {"source": "generated/tts/a.wav", "offset_ms": 0}},
            {"id": "b", "duration_ms": 2000, "text": "Bye"}
        ],
        "subtitles": []
    }))
    .unwrap()
}

/// What `measure` reports for the narration: its content and, when recognized, its words.
fn measured(content: &str, recognized: bool) -> crate::Measurements {
    let mut m = crate::Measurements::default();
    m.speech_sources.insert(
        "generated/tts/a.wav".into(),
        SpeechFacts {
            content: content.into(),
            heard_nothing: false,
        },
    );
    if recognized {
        m.words.insert(
            "generated/tts/a.wav".into(),
            vec![w("你", 100, 300), w("好", 300, 500), w("世", 500, 850), w("界。", 850, 1200)],
        );
    }
    m
}

#[test]
fn derived_cues_are_marked_and_kept_while_their_inputs_stay() {
    let t = spoken_timeline("on");
    let r = resolve(&t, &measured("c1", true));
    assert_eq!(r.timeline.subtitles.len(), 1);
    let cue = &r.timeline.subtitles[0];
    assert_eq!(cue.text, SPOKEN);
    assert_eq!((cue.start_ms, cue.end_ms), (100, 1800));
    let marker = cue.auto.clone().expect("marked as derived");
    assert_eq!((marker.from, marker.scene.as_str()), (AutoFrom::Narration, "a"));
    assert!(!r.subtitles_pending && !r.has_errors(), "{:?}", r.issues);

    // Written back (as the editor does), it is kept as saved: even where the words are not
    // known (another machine, a `fast` resolution without the recognition cache).
    let mut saved = t.clone();
    saved.subtitles = r.timeline.subtitles.clone();
    for recognized in [true, false] {
        let again = resolve(&saved, &measured("c1", recognized));
        assert_eq!(again.timeline.subtitles, r.timeline.subtitles, "recognized: {recognized}");
        assert!(!again.subtitles_pending);
        assert_eq!(again.subtitles_digest, r.subtitles_digest);
    }
    // Saved cues are in video time: beat sync and narration do not move them again.
    assert_eq!(validate(&r.timeline), Ok(()));

    // Re-recorded / re-synthesized (other content): the saved cue is stale and made again…
    let changed = resolve(&saved, &measured("c2", true));
    assert_eq!(changed.timeline.subtitles.len(), 1);
    assert_ne!(changed.timeline.subtitles[0].auto.as_ref().unwrap().key, marker.key);
    // …and with no words yet, dropped and waiting, with no placeholder.
    let waiting = resolve(&saved, &measured("c2", false));
    assert!(waiting.timeline.subtitles.is_empty());
    assert!(waiting.subtitles_pending && waiting.scenes[0].subtitles_pending);
    assert!(waiting.issues.iter().any(|i| i.code == "subtitles.pending" && i.scene.as_deref() == Some("a")));
}

#[test]
fn an_edited_cue_is_the_users_and_regeneration_leaves_it() {
    let t = spoken_timeline("on");
    let r = resolve(&t, &measured("c1", true));
    // The editor: an edit of text, time or line break drops the marker.
    let mut edited = t.clone();
    edited.subtitles = r.timeline.subtitles.clone();
    edited.subtitles[0].auto = None;
    edited.subtitles[0].text = "你好，世界！".into();
    edited.subtitles[0].end_ms = 2500;
    for content in ["c1", "c2"] {
        let again = resolve(&edited, &measured(content, true));
        assert_eq!(again.timeline.subtitles.len(), 1, "nothing generated over it");
        let cue = &again.timeline.subtitles[0];
        assert_eq!((cue.text.as_str(), cue.end_ms, cue.auto.is_none()), ("你好，世界！", 2500, true));
        assert!(words_match_text(&cue.text, &cue.words), "timed again from the narration");
    }
}

#[test]
fn a_deleted_cue_does_not_come_back() {
    let mut t = spoken_timeline("all");
    // The editor deleted the scene's derived cue and wrote `auto_subtitles: false`.
    t.scenes[0].auto_subtitles = Some(false);
    let r = resolve(&t, &measured("c1", true));
    assert!(r.timeline.subtitles.is_empty());
    assert!(!r.subtitles_pending);
    // A derived cue still saved for it is dropped too.
    let mut saved = t.clone();
    saved.subtitles = resolve(&spoken_timeline("all"), &measured("c1", true)).timeline.subtitles;
    assert!(resolve(&saved, &measured("c1", true)).timeline.subtitles.is_empty());
    // Turning auto-subtitles off drops derived cues as well; the user's stay.
    let mut off = spoken_timeline("off");
    off.subtitles = saved.subtitles.clone();
    off.subtitles.push(SubtitleCue::new(3200, 4000, "Mine"));
    let r = resolve(&off, &measured("c1", true));
    let texts: Vec<&str> = r.timeline.subtitles.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(texts, ["Mine"]);
}

#[test]
fn speech_not_synthesized_yet_waits_for_its_subtitles() {
    let mut t = spoken_timeline("on");
    t.scenes[0].audio = None; // an estimate: nothing to recognize yet
    let r = resolve(&t, &crate::Measurements::default());
    assert!(r.timeline.subtitles.is_empty());
    assert!(r.scenes[0].subtitles_pending && r.subtitles_pending);
    assert!(!r.scenes[1].subtitles_pending);
    // `off`: nothing waits.
    let mut off = t.clone();
    off.settings = None;
    assert!(!resolve(&off, &crate::Measurements::default()).subtitles_pending);
}

#[test]
fn a_clips_heard_speech_becomes_marked_cues_without_split_words() {
    let t: VideoTimeline = serde_json::from_value(serde_json::json!({
        "fps": 30, "resolution": {"width": 1080, "height": 1920},
        "settings": {"subtitles": {"auto": "on"}},
        "scenes": [{"id": "talk", "duration_ms": 6000, "video": {"src": "assets/talk.mp4", "volume": 1.0}}],
        "subtitles": []
    }))
    .unwrap();
    let mut m = crate::Measurements::default();
    m.clips.insert(
        "assets/talk.mp4".into(),
        ClipFacts {
            duration_ms: 8000,
            has_audio: true,
        },
    );
    m.speech_sources.insert(
        "clip:assets/talk.mp4".into(),
        SpeechFacts {
            content: "v1".into(),
            heard_nothing: false,
        },
    );
    m.words.insert("clip:assets/talk.mp4".into(), fuji());
    let r = resolve(&t, &m);
    let texts: Vec<&str> = r.timeline.subtitles.iter().map(|c| c.text.as_str()).collect();
    assert!(texts.iter().any(|t| t.contains("富士山")), "{texts:?}");
    assert!(r
        .timeline
        .subtitles
        .iter()
        .all(|c| c.auto.as_ref().is_some_and(|a| a.from == AutoFrom::Clip && a.scene == "talk")));
    assert_eq!(validate(&r.timeline), Ok(()));
    // Without its words: waiting.
    m.words.clear();
    assert!(resolve(&t, &m).scenes[0].subtitles_pending);
}

#[test]
fn the_narration_of_a_scene_with_cued_layers_is_recognized_like_a_paged_scenes() {
    let plain = narrated("a", 4000, "Plant the seed.");
    let mut cued = narrated("b", 4000, "Plant the seed.");
    cued.layers = vec![serde_json::from_value(serde_json::json!({"id": "step-1-hl", "kind": "shape", "x": 0.1, "y": 0.1, "width": 0.5, "height": 0.1,
        "fill": "#ffffff", "start_ms": 500, "end_ms": 1500, "cue": "Plant the seed."}))
    .unwrap()];
    let t = timeline_of(vec![plain, cued]);
    let policy = SubtitlePolicy::of(None);
    let sources = vec![SpeechSource::at(0, 0, 4000), SpeechSource::at(1, 4000, 8000)];
    let (out, for_subtitles) = sources_to_recognize(&t, &policy, sources, true);
    assert_eq!(out.iter().map(|s| s.scene_index).collect::<Vec<_>>(), [1], "only the scene whose layers follow its words");
    assert_eq!(for_subtitles, 0);
    assert!(cues_follow(&t, &SpeechSource::at(1, 0, 1)) && !cues_follow(&t, &SpeechSource::at(0, 0, 1)));
}
