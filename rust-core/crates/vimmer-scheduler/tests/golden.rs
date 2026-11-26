//! Golden baseline of what the renderer is given (P1 time resolution, step 0; see
//! `docs/P1-时间解析设计.md` C.1 and C.2).
//!
//! Every fixture of the C.1 table runs through the real render pipeline
//! ([`vimmer_scheduler::run::plan_render`]) up to, but not including, the Remotion render. Everything
//! outside the process is faked with fixed answers:
//!
//! - speech synthesis ([`FakeSpeech`]): writes `FAKE-TTS <ms>` and the text into the wav; `<ms>` is
//!   900 + 70 per character, or a per-scene value from [`FIXTURES`];
//! - audio lengths ([`FakeProbe`]): the `<ms>` written by the fakes, else a fixed table of the real
//!   lengths of the committed asset files;
//! - `ffprobe`, `ffmpeg` and `whisper-cli`: shell scripts ([`FAKE_FFPROBE`], [`FAKE_FFMPEG`],
//!   [`FAKE_WHISPER`]); whisper "hears" the words of each `FAKE-TTS` record spread evenly over its
//!   length;
//! - beat detection: the beat cache under `generated/beats/` is filled beforehand with a fixed grid.
//!
//! Each fixture renders into its own temporary public dir (with `assets` linked to the real
//! one), so nothing is read from or written to `remotion-renderer/public/generated`.
//!
//! Output, per fixture, under `tests/golden/<fixture>/`: `chunk-NNN.json`, byte for byte the props
//! file the render hands Remotion, and `plan.json` (chunks, the planned audio mix, warnings, notes,
//! and which time-changing stages fired). `tests/golden/frames.md` lists the total frame counts.
//!
//! `VIMMER_BLESS=1 cargo test -p vimmer-scheduler --test golden` rewrites the files.
//!
//! The render decides time with `measure(Strict)` + `resolve` (step 4b), and that is what the
//! goldens are made from; a second synthesis fails the test, blessing or not (each narrated scene
//! is synthesized exactly once). The old path (`VIMMER_RESOLVE=off`, kept until step 12) must give
//! the same files, with its shadow comparison (`vimmer_scheduler::shadow`, step 4a) finding no
//! `resolve mismatch`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use serde_json::{json, Value};
use vimmer_dsl::VideoTimeline;
use vimmer_media::{AudioProbe, MediaError, Speech, TtsEngine};
use vimmer_scheduler::plan::chunk_props;
use vimmer_scheduler::run::{
    plan_render, plan_render_via, RenderPlan, SchedulerConfig, TimePath, RESOLVE_ENV,
};
use vimmer_scheduler::{AutoSubtitles, RenderContext};

/// One fixture and how it is rendered.
struct Fixture {
    name: &'static str,
    /// Render chunk length; `None`: the default.
    chunk_ms: Option<u64>,
    auto_subtitles: AutoSubtitles,
    /// Synthesized speech length by scene id, where the default formula would not make the stage
    /// the fixture covers fire (or would make it fire where the scene is meant to stay).
    speech_ms: &'static [(&'static str, u64)],
    /// Also listed in `frames.md` as one of the four to render for real.
    real_render: bool,
}

const fn fx(name: &'static str) -> Fixture {
    Fixture {
        name,
        chunk_ms: None,
        auto_subtitles: AutoSubtitles::Off,
        speech_ms: &[],
        real_render: false,
    }
}

const FIXTURES: &[Fixture] = &[
    // Narration stretches scenes.
    Fixture {
        // `unchanged` is meant to fit: 2.2 s + tail < 3 s.
        speech_ms: &[("unchanged", 2_200)],
        ..fx("spoken-lines-demo")
    },
    Fixture {
        real_render: true,
        ..fx("music-ducking")
    },
    Fixture {
        // en and ja longer than their scenes, zh shorter.
        speech_ms: &[("en", 5_600), ("zh", 3_000), ("ja", 5_000)],
        ..fx("word-subtitles-demo")
    },
    Fixture {
        // The first scene stretches, the second fits.
        speech_ms: &[("first", 4_500)],
        ..fx("word-subtitles-cross-scene")
    },
    // Stretch + beat sync.
    Fixture {
        speech_ms: &[("narrated", 3_400)],
        real_render: true,
        ..fx("beats-sfx-demo")
    },
    fx("mood-music-demo"),
    // Templates.
    fx("brand-templates-demo"),
    fx("brand-templates-demo-9x16"),
    // Text pages.
    Fixture {
        real_render: true,
        ..fx("text-layout-demo")
    },
    // Clip fitting.
    Fixture {
        real_render: true,
        ..fx("video-clips-demo")
    },
    fx("video-clips-frames"),
    // Voice-over track.
    fx("voiceover-demo"),
    // Chunks and transitions, subtitles with words.
    Fixture {
        chunk_ms: Some(3_000),
        ..fx("chunk-transitions-demo")
    },
    Fixture {
        chunk_ms: Some(3_000),
        ..fx("word-subtitles-seam")
    },
    // No time changes.
    fx("sample-timeline"),
    fx("motion-demo"),
    fx("layers-demo"),
    // Added in step 0.
    fx("video-narration-demo"),
    Fixture {
        auto_subtitles: AutoSubtitles::On,
        ..fx("clip-speech-subtitles")
    },
];

/// Fixed length of a video clip's sound file written by the fake ffmpeg.
const CLIP_SOUND_MS: u64 = 2_500;

/// The fake beat grid: a beat every `BEAT_PERIOD_MS` from `BEAT_FIRST_MS`, so that cuts on whole
/// seconds or half seconds are off the beat and move.
const BEAT_PERIOD_MS: f64 = 470.0;
const BEAT_FIRST_MS: f64 = 120.0;

/// Real lengths of the committed asset files the pipeline probes (ffprobe, rounded to ms).
const ASSET_MS: &[(&str, u64)] = &[
    ("assets/pad-loop.m4a", 8_000),
    ("assets/voiceover-demo.wav", 10_480),
    ("assets/music/beat-120bpm.m4a", 20_000),
    ("assets/music/beat-96bpm-intro.m4a", 20_000),
    ("assets/music/library/ancient-legend.m4a", 183_170),
    ("assets/music/library/another-august.m4a", 206_565),
    ("assets/music/library/bright-eyes.m4a", 66_462),
    ("assets/music/library/calm-drift.m4a", 51_200),
    ("assets/music/library/epic-rise.m4a", 48_000),
    ("assets/music/library/happy-clappy-loop.m4a", 17_441),
    ("assets/music/library/overdrive.m4a", 81_231),
    ("assets/music/library/playful-hop.m4a", 45_000),
    ("assets/music/library/tense-pulse.m4a", 42_667),
    ("assets/music/library/tension-theme.m4a", 43_000),
    ("assets/music/library/upbeat-sunny.m4a", 48_000),
    ("assets/music/library/warm-hearth.m4a", 48_000),
    ("assets/sfx/click.wav", 40),
    ("assets/sfx/ding.wav", 1_200),
    ("assets/sfx/pop.wav", 150),
    ("assets/sfx/riser.wav", 2_000),
    ("assets/sfx/swoosh-down.wav", 700),
    ("assets/sfx/whoosh.wav", 600),
];

/// A stand-in ffprobe: fixed facts for the committed test clips (their real ones).
const FAKE_FFPROBE: &str = r#"#!/bin/sh
for f; do :; done
case "$f" in
  *counter-6s.mp4) d=6.000000; w=640; h=360; a=0;;
  *gradients-2s.mp4) d=2.000000; w=480; h=270; a=0;;
  *life-tone-4s.mp4) d=4.000000; w=320; h=180; a=1;;
  *pip-cellauto-2s.webm) d=2.000000; w=480; h=270; a=0;;
  *) echo "fake ffprobe: no facts for $f" >&2; exit 1;;
esac
audio=
[ "$a" = 1 ] && audio=',{"codec_type":"audio","codec_name":"aac"}'
printf '{"streams":[{"codec_type":"video","codec_name":"h264","width":%s,"height":%s,"avg_frame_rate":"30/1","pix_fmt":"yuv420p"}%s],"format":{"duration":"%s"}}\n' "$w" "$h" "$audio" "$d"
"#;

/// A stand-in ffmpeg. Joining clips (whisper batches) concatenates the inputs with a
/// `FAKE-GAP <ms>` line after each; resampling copies the input; a clip's picture is a placeholder
/// and its sound a `FAKE-CLIP` record: the fitted sound the render mixes (`.wav`) and the whole
/// file's sound in the media cache (`audio.m4a`, which speech recognition hears since step 11)
/// alike, so the clip's speech is in its first `CLIP_SOUND_MS` either way. Decoding to stdout (beat detection) is not faked: the beat
/// cache is filled beforehand.
const FAKE_FFMPEG: &str = r#"#!/bin/sh
[ "$1" = "-filters" ] && exit 0
for last; do :; done
if [ "$last" = "-" ]; then echo "fake ffmpeg: decoding is not faked" >&2; exit 1; fi
inputs=
graph=
resample=0
prev=
for a; do
  case "$prev" in
    -i) inputs="$inputs
$a";;
    -filter_complex) graph=$a;;
    -ar) [ "$a" = 16000 ] && resample=1;;
  esac
  prev=$a
done
case "$graph" in
  *concat=n=*)
    pd=$(printf '%s' "$graph" | sed -n 's/.*pad_dur=\([0-9.]*\).*/\1/p')
    gap=$(awk "BEGIN{print int($pd*1000+0.5)}")
    : > "$last"
    printf '%s\n' "$inputs" | while IFS= read -r i; do
      [ -n "$i" ] || continue
      cat "$i" >> "$last"
      printf 'FAKE-GAP %s\n' "$gap" >> "$last"
    done
    exit 0;;
esac
if [ "$resample" = 1 ]; then
  printf '%s\n' "$inputs" | sed -n '2p' | { IFS= read -r i; cp "$i" "$last"; }
  exit 0
fi
case "$last" in
  *.mp4) printf 'FAKE-VIDEO\n' > "$last";;
  *.wav|*.m4a) printf 'FAKE-CLIP @CLIP_MS@\nspeech heard in the clip\n' > "$last";;
  *) printf 'FAKE\n' > "$last";;
esac
"#;

/// A stand-in whisper-cli: reads the `FAKE-TTS` / `FAKE-CLIP` records of its input and "hears"
/// each record's words spread evenly over its length (`FAKE-GAP` lines add silence).
const FAKE_WHISPER: &str = r#"#!/bin/sh
of=
in=
while [ $# -gt 0 ]; do
  case "$1" in
    -of) of=$2; shift;;
    -f) in=$2; shift;;
    -m|-l|-t|--prompt|-dtw) shift;;
  esac
  shift
done
t=0
toks=
mode=
ms=0
set -f
while IFS= read -r line || [ -n "$line" ]; do
  case "$line" in
    "FAKE-TTS "*|"FAKE-CLIP "*) ms=${line#* }; mode=text;;
    "FAKE-GAP "*) t=$((t + ${line#* })); mode=;;
    *)
      if [ "$mode" = text ]; then
        set -- $line
        n=$#
        i=0
        for w; do
          from=$((t + i * ms / n)); to=$((t + (i + 1) * ms / n))
          e=$(printf '%s' "$w" | sed 's/\\/\\\\/g; s/"/\\"/g')
          toks="$toks${toks:+,}{\"text\":\" $e\",\"offsets\":{\"from\":$from,\"to\":$to}}"
          i=$((i + 1))
        done
        t=$((t + ms))
        mode=
      fi;;
  esac
done < "$in"
printf '{"transcription":[{"offsets":{"from":0,"to":%s},"tokens":[%s]}]}\n' "$t" "$toks" > "$of.json"
"#;

/// Writes `FAKE-TTS <ms>` and the text (one line) into the wav.
struct FakeSpeech {
    /// Length by spoken text.
    by_text: BTreeMap<String, u64>,
    /// Calls so far.
    calls: AtomicUsize,
}

impl Speech for FakeSpeech {
    fn synthesize(&self, text: &str, _voice: &str, out: &Path) -> Result<(), MediaError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let ms = self
            .by_text
            .get(text)
            .copied()
            .unwrap_or(900 + 70 * text.chars().count() as u64);
        std::fs::write(out, format!("FAKE-TTS {ms}\n{one_line}\n")).map_err(MediaError::from)
    }
}

/// Lengths: the `<ms>` of a fake's record, else [`ASSET_MS`] by path relative to the public dir.
struct FakeProbe {
    public: PathBuf,
}

impl AudioProbe for FakeProbe {
    fn duration_ms(&self, path: &Path) -> Result<u64, MediaError> {
        if let Ok(bytes) = std::fs::read(path) {
            let head = String::from_utf8_lossy(&bytes[..bytes.len().min(64)]).into_owned();
            for tag in ["FAKE-TTS ", "FAKE-CLIP "] {
                if let Some(rest) = head.strip_prefix(tag) {
                    let ms = rest.lines().next().unwrap_or("").trim();
                    return ms.parse().map_err(|_| MediaError::Probe {
                        path: path.display().to_string(),
                        reason: format!("bad fake record `{ms}`"),
                    });
                }
            }
        }
        let rel = path
            .strip_prefix(&self.public)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        ASSET_MS
            .iter()
            .find(|(p, _)| *p == rel)
            .map(|&(_, ms)| ms)
            .ok_or_else(|| MediaError::Probe {
                path: rel.clone(),
                reason: "the golden fake probe has no length for this file; add it to ASSET_MS"
                    .into(),
            })
    }
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn golden_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

fn executable(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, body).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// The fake beat grid in the cache format, for a file of `ms`.
fn beat_cache_text(ms: u64) -> String {
    beat_cache_text_at(ms, 0.9)
}

/// [`beat_cache_text`] with the given detection confidence.
fn beat_cache_text_at(ms: u64, confidence: f64) -> String {
    let mut beats = Vec::new();
    let mut t = BEAT_FIRST_MS;
    while t < ms as f64 {
        beats.push(t);
        t += BEAT_PERIOD_MS;
    }
    vimmer_media::BeatAnalysis {
        bpm: 60_000.0 / BEAT_PERIOD_MS,
        confidence,
        beats_ms: beats,
        downbeat: 0,
        duration_ms: ms as f64,
    }
    .to_cache_text()
}

/// Beat cache entries for every music file (fingerprinting is slow in a debug build: once).
fn beat_cache() -> &'static Vec<(String, String)> {
    static CACHE: OnceLock<Vec<(String, String)>> = OnceLock::new();
    CACHE.get_or_init(|| {
        let public = repo().join("remotion-renderer/public");
        ASSET_MS
            .iter()
            .filter(|(p, _)| p.starts_with("assets/music/"))
            .map(|&(p, ms)| {
                let key = vimmer_media::fingerprint(&public.join(p)).unwrap();
                let file = format!("{key}-v{}.txt", vimmer_media::beats::ALGORITHM_VERSION);
                (file, beat_cache_text(ms))
            })
            .collect()
    })
}

/// A fresh public dir for one fixture: `assets` linked to the real one, fake tools, beat cache.
struct Sandbox {
    root: PathBuf,
    public: PathBuf,
    bin: PathBuf,
}

impl Sandbox {
    fn new(name: &str, beats: bool) -> Self {
        let root =
            std::env::temp_dir().join(format!("vimmer-golden-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let public = root.join("public");
        let bin = root.join("bin");
        std::fs::create_dir_all(&public).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        let assets = repo().join("remotion-renderer/public/assets");
        std::os::unix::fs::symlink(assets.canonicalize().unwrap(), public.join("assets")).unwrap();
        executable(&bin.join("ffprobe"), FAKE_FFPROBE);
        executable(
            &bin.join("ffmpeg"),
            &FAKE_FFMPEG.replace("@CLIP_MS@", &CLIP_SOUND_MS.to_string()),
        );
        executable(&bin.join("whisper-cli"), FAKE_WHISPER);
        std::fs::write(bin.join("ggml-fake.bin"), b"model").unwrap();
        if beats {
            let dir = public.join("generated/beats");
            std::fs::create_dir_all(&dir).unwrap();
            for (file, text) in beat_cache() {
                std::fs::write(dir.join(file), text).unwrap();
            }
        }
        Self { root, public, bin }
    }

    fn config(&self, f: &Fixture) -> SchedulerConfig {
        let mut cfg = SchedulerConfig::new(
            self.root.join("work"),
            self.root.join("out.mp4"),
            self.root.clone(),
        );
        cfg.public_dir = self.public.clone();
        if let Some(ms) = f.chunk_ms {
            cfg.chunk_ms = ms;
        }
        cfg.ffmpeg = self.bin.join("ffmpeg");
        // The fakes are given by path; PATH stays for `sh`, `sed`, `awk`, `cat`, `cp`.
        cfg.tts.engine = Some(TtsEngine::Say);
        cfg.word_subtitles.whisper_cli = Some(self.bin.join("whisper-cli"));
        cfg.word_subtitles.model = Some(self.bin.join("ggml-fake.bin"));
        cfg.word_subtitles.auto_subtitles = f.auto_subtitles;
        cfg
    }

    /// Replaces the sandbox paths in a message, so goldens hold no machine paths.
    fn scrub(&self, s: &str) -> String {
        let mut out = s.to_string();
        for (path, label) in [(&self.public, "<public>"), (&self.root, "<sandbox>")] {
            out = out.replace(&path.display().to_string(), label);
            if let Ok(c) = path.canonicalize() {
                out = out.replace(&c.display().to_string(), label);
            }
        }
        out
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The golden files of one fixture: (file name, bytes).
type Files = Vec<(String, Vec<u8>)>;

fn load_fixture(name: &str) -> VideoTimeline {
    let path = repo().join(format!("fixtures/{name}.json"));
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap()
}

/// The golden files of a fixture on `path` and what was found wrong.
fn run_fixture(f: &Fixture, path: TimePath) -> (Files, Vec<String>) {
    let tag = match path {
        TimePath::Resolved => f.name.to_string(),
        TimePath::Old { .. } => format!("old-{}", f.name),
    };
    let run = run_timeline(f, &tag, &load_fixture(f.name), Some(path), &|_, _| {});
    (run.files, run.wrong)
}

/// The old path with its shadow comparison.
const OLD: TimePath = TimePath::Old { shadow: true };

/// One run of [`run_timeline`].
struct Run {
    files: Files,
    /// Shadow mismatches and synthesis counts that are off, as `<tag>: …` lines.
    wrong: Vec<String>,
    /// Synthesis calls.
    calls: usize,
    shadow: Option<vimmer_scheduler::shadow::ShadowReport>,
}

/// Plans `input` as fixture `f` in a sandbox of its own (`tag`), on `path` (`None`: the path the
/// environment chooses, [`plan_render`]); `tweak` may change the config or the sandbox before the
/// run.
fn run_timeline(
    f: &Fixture,
    tag: &str,
    input: &VideoTimeline,
    path: Option<TimePath>,
    tweak: &dyn Fn(&mut SchedulerConfig, &Sandbox),
) -> Run {
    let input = input.clone();
    let beats = input
        .music
        .as_ref()
        .is_some_and(|m| m.beat_sync_on().is_some());
    let sandbox = Sandbox::new(tag, beats);
    let mut cfg = sandbox.config(f).absolutized().unwrap();
    tweak(&mut cfg, &sandbox);

    let by_text = f
        .speech_ms
        .iter()
        .map(|&(id, ms)| {
            let scene = input
                .scenes
                .iter()
                .find(|s| s.id == id)
                .unwrap_or_else(|| panic!("{}: no scene `{id}`", f.name));
            let text = scene
                .spoken_text()
                .unwrap_or_else(|| panic!("{}: scene `{id}` is not narrated", f.name));
            (text.to_string(), ms)
        })
        .collect();
    let speech = Arc::new(FakeSpeech {
        by_text,
        calls: AtomicUsize::new(0),
    });
    let probe = Arc::new(FakeProbe {
        public: sandbox.public.clone(),
    });

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let ctx = RenderContext::silent();
    let result = runtime.block_on(async {
        match path {
            Some(path) => {
                plan_render_via(input.clone(), &cfg, probe, speech.clone(), &ctx, path).await
            }
            None => plan_render(input.clone(), &cfg, probe, speech.clone(), &ctx).await,
        }
    });
    let shadow = path.unwrap_or_else(TimePath::from_env) == OLD;
    let mut files = Vec::new();
    let calls = speech.calls.load(Ordering::SeqCst);
    let plan = match result {
        Ok(plan) => plan,
        Err(e) => {
            let doc = json!({ "fixture": f.name, "error": sandbox.scrub(&e.to_string()) });
            files.push(("plan.json".into(), pretty(&doc)));
            return Run {
                files,
                wrong: Vec::new(),
                calls,
                shadow: None,
            };
        }
    };
    let mut wrong: Vec<String> = Vec::new();
    match &plan.shadow {
        None if shadow => wrong.push("the shadow comparison did not run".into()),
        None => {}
        Some(_) if !shadow => wrong.push("the shadow comparison ran while off".into()),
        Some(shadow) => {
            wrong.extend(shadow.mismatches.iter().map(|m| sandbox.scrub(m)));
            if shadow.stats.synthesized != 0 {
                wrong.push(format!(
                    "the shadow measure synthesized {} clip(s) again",
                    shadow.stats.synthesized
                ));
            }
        }
    }
    let narrated = input
        .scenes
        .iter()
        .filter(|s| vimmer_dsl::resolve::will_be_narrated(s))
        .count();
    if calls != narrated {
        wrong.push(format!(
            "{calls} synthesis call(s) for {narrated} narrated scene(s): each must be synthesized once"
        ));
    }
    // The mismatch lines are notes; they must never reach the snapshot (assert, never bless).
    if let Some(n) = plan
        .notes
        .iter()
        .find(|n| n.starts_with(vimmer_scheduler::shadow::MISMATCH))
    {
        assert!(
            !wrong.is_empty(),
            "{tag}: mismatch note without a report: {n}"
        );
    }
    let wrong = wrong.into_iter().map(|w| format!("{tag}: {w}")).collect();
    for chunk in &plan.chunks {
        // Exactly what `render_chunks` writes for Remotion.
        let props = serde_json::to_vec_pretty(&chunk_props(&plan.timeline, chunk)).unwrap();
        let props = sandbox
            .scrub(&String::from_utf8(props).unwrap())
            .into_bytes();
        files.push((format!("chunk-{:03}.json", chunk.index), props));
    }
    let doc = plan_doc(f, &input, &plan, &sandbox);
    files.push(("plan.json".into(), pretty(&doc)));
    Run {
        files,
        wrong,
        calls,
        shadow: plan.shadow,
    }
}

fn pretty(v: &Value) -> Vec<u8> {
    let mut out = serde_json::to_vec_pretty(v).unwrap();
    out.push(b'\n');
    out
}

/// `scene `id` was extended from A ms to B ms ...` → (id, B).
fn stretched(warnings: &[String]) -> BTreeMap<String, u64> {
    warnings
        .iter()
        .filter_map(|w| {
            let rest = w.strip_prefix("scene `")?;
            let (id, rest) = rest.split_once('`')?;
            let rest = rest.strip_prefix(" was extended from ")?;
            let (_, rest) = rest.split_once(" ms to ")?;
            let (to, _) = rest.split_once(" ms")?;
            Some((id.to_string(), to.parse().ok()?))
        })
        .collect()
}

fn plan_doc(f: &Fixture, input: &VideoTimeline, plan: &RenderPlan, sandbox: &Sandbox) -> Value {
    let t = &plan.timeline;
    let warnings: Vec<String> = plan.warnings.iter().map(|w| sandbox.scrub(w)).collect();
    let notes: Vec<String> = plan.notes.iter().map(|n| sandbox.scrub(n)).collect();
    let total_frames: u32 = plan.chunks.iter().map(|c| c.frame_count).sum();
    let stretch = stretched(&warnings);
    let starts = t.scene_start_frames();

    let scenes: Vec<Value> = t
        .scenes
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let stored = input.scenes.get(i).map(|s| s.duration_ms);
            json!({
                "id": s.id,
                "stored_ms": stored,
                "final_ms": s.duration_ms,
                "start_frame": starts[i],
                "frames": s.duration_frames(t.fps),
                "audio": s.audio.as_ref().map(|a| a.source.clone()),
                "text_pages": s.text_pages.iter().map(|p| json!([p.start_ms, p.text])).collect::<Vec<_>>(),
            })
        })
        .collect();

    // Which time-changing stages fired.
    let beat_moves: Vec<&String> = notes
        .iter()
        .filter(|n| {
            // "  cut into `id`: A -> B ms (beat …)"
            let Some((_, rest)) = n.split_once("`: ") else {
                return false;
            };
            let Some((from, rest)) = rest.split_once(" -> ") else {
                return false;
            };
            rest.split_once(" ms").is_some_and(|(to, _)| to != from)
        })
        .collect();
    let input_cues = input.subtitles.len();
    let words_before = input
        .subtitles
        .iter()
        .filter(|c| !c.words.is_empty())
        .count();
    let words_after = t.subtitles.iter().filter(|c| !c.words.is_empty()).count();
    let paged: Vec<&str> = t
        .scenes
        .iter()
        .filter(|s| !s.text_pages.is_empty())
        .map(|s| s.id.as_str())
        .collect();
    let template_defaults: Vec<&str> = input
        .scenes
        .iter()
        .zip(&t.scenes)
        .filter(|(a, _)| a.duration_ms == 0)
        .map(|(a, _)| a.id.as_str())
        .collect();
    let stages = json!({
        "template_default_length": template_defaults,
        "narration_stretched": stretch.keys().collect::<Vec<_>>(),
        "beat_sync_moved_cuts": beat_moves.len(),
        "subtitle_cues": { "before": input_cues, "after": t.subtitles.len() },
        "cues_with_words": { "before": words_before, "after": words_after },
        "text_pages": paged,
        "clips_normalized": plan.encoded_videos,
    });

    let placements: Vec<Value> = plan
        .placements
        .iter()
        .zip(&plan.clip_ms)
        .map(|(p, ms)| {
            json!({
                "scene": p.scene,
                "source": sandbox.scrub(&p.source),
                "start": p.start,
                "end": p.end,
                "gain": p.gain,
                "skip": p.skip,
                "audible_ms": ms,
            })
        })
        .collect();

    json!({
        "fixture": f.name,
        "config": {
            "chunk_ms": f.chunk_ms,
            "auto_subtitles": format!("{:?}", f.auto_subtitles),
            "speech_ms": f.speech_ms.iter().map(|(id, ms)| json!([id, ms])).collect::<Vec<_>>(),
        },
        "total_frames": total_frames,
        "stages": stages,
        "scenes": scenes,
        "chunks": plan.chunks.iter().map(|c| json!({
            "index": c.index,
            "scenes": [c.scenes.start, c.scenes.end],
            "start_frame": c.start_frame,
            "frame_count": c.frame_count,
        })).collect::<Vec<_>>(),
        "audio": {
            "music": t.music.as_ref().map(|m| m.source_path().to_string()),
            "has_sfx": plan.has_sfx,
            "placements": placements,
        },
        "normalized_images": plan.normalized_images,
        "encoded_videos": plan.encoded_videos,
        "warnings": warnings,
        "notes": notes,
    })
}

/// A short, readable line diff: the first differing region with context.
fn diff(name: &str, want: &[u8], got: &[u8]) -> String {
    let want = String::from_utf8_lossy(want);
    let got = String::from_utf8_lossy(got);
    let w: Vec<&str> = want.lines().collect();
    let g: Vec<&str> = got.lines().collect();
    let first = w
        .iter()
        .zip(&g)
        .position(|(a, b)| a != b)
        .unwrap_or(w.len().min(g.len()));
    let (mut wend, mut gend) = (w.len(), g.len());
    while wend > first && gend > first && w[wend - 1] == g[gend - 1] {
        wend -= 1;
        gend -= 1;
    }
    let mut out = format!(
        "--- {name} (golden)\n+++ {name} (now)\n@@ line {} @@\n",
        first + 1
    );
    for line in &w[first.saturating_sub(3)..first] {
        let _ = writeln!(out, "  {line}");
    }
    for line in w[first..wend].iter().take(40) {
        let _ = writeln!(out, "- {line}");
    }
    for line in g[first..gend].iter().take(40) {
        let _ = writeln!(out, "+ {line}");
    }
    for line in g.iter().skip(gend).take(3) {
        let _ = writeln!(out, "  {line}");
    }
    out
}

fn frames_table(all: &[(&Fixture, Files)]) -> Vec<u8> {
    let mut out = String::from(
        "# Total frames per fixture (golden plan)\n\n\
         Generated by `tests/golden.rs` (`VIMMER_BLESS=1` rewrites it). \"Real render\" marks the four\n\
         fixtures to compare against a real Remotion render (stretch, beat sync, clips, paging).\n\n\
         | Fixture | Real render | Chunks | Total frames | Seconds (30 fps) |\n\
         | --- | --- | --- | --- | --- |\n",
    );
    for (f, files) in all {
        let plan: Value =
            serde_json::from_slice(&files.iter().find(|(n, _)| n == "plan.json").unwrap().1)
                .unwrap();
        let frames = plan["total_frames"].as_u64().unwrap_or(0);
        let chunks = plan["chunks"].as_array().map_or(0, Vec::len);
        let _ = writeln!(
            out,
            "| `{}` | {} | {chunks} | {frames} | {:.3} |",
            f.name,
            if f.real_render { "yes" } else { "" },
            frames as f64 / 30.0
        );
    }
    out.into_bytes()
}

/// Every fixture on `path`, on a few threads (fixtures are independent; image normalization is
/// slow in debug). Fails on anything found wrong (a shadow mismatch, a second synthesis), before
/// any file is compared or blessed: such a run is never blessed into the goldens.
fn run_all(path: TimePath) -> Vec<(&'static Fixture, Files)> {
    let runs: Vec<(&Fixture, (Files, Vec<String>))> = std::thread::scope(|s| {
        let handles: Vec<_> = FIXTURES
            .iter()
            .map(|f| (f, s.spawn(move || run_fixture(f, path))))
            .collect();
        handles
            .into_iter()
            .map(|(f, h)| {
                (
                    f,
                    h.join().unwrap_or_else(|_| panic!("{} panicked", f.name)),
                )
            })
            .collect()
    });
    let wrong: Vec<&String> = runs.iter().flat_map(|(_, (_, w))| w).collect();
    assert!(
        wrong.is_empty(),
        "{path:?}: {} line(s) wrong:\n{}",
        wrong.len(),
        wrong
            .iter()
            .map(|m| m.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    );
    runs.into_iter().map(|(f, (files, _))| (f, files)).collect()
}

/// Compares `results` with the golden files (or rewrites them, `bless`); returns the differences.
/// `frames.md` is compared only when `results` holds every fixture.
fn compare_with_goldens(results: &[(&Fixture, Files)], bless: bool) -> Vec<String> {
    let root = golden_dir();
    let mut failures = Vec::new();
    let check = |failures: &mut Vec<String>, rel: String, got: &[u8]| {
        let path = root.join(&rel);
        if bless {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, got).unwrap();
            return;
        }
        match std::fs::read(&path) {
            Ok(want) if want == got => {}
            Ok(want) => failures.push(diff(&rel, &want, got)),
            Err(_) => failures.push(format!(
                "{rel}: missing golden file (run with VIMMER_BLESS=1)\n"
            )),
        }
    };
    for (f, files) in results {
        let dir = root.join(f.name);
        let names: Vec<&String> = files.iter().map(|(n, _)| n).collect();
        // Chunk files that the plan no longer has.
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                // macOS writes `._name` metadata files on exFAT disks.
                if name.starts_with("._") {
                    continue;
                }
                if !names.iter().any(|n| **n == name) {
                    if bless {
                        let _ = std::fs::remove_file(e.path());
                    } else {
                        failures.push(format!(
                            "{}/{name}: golden file no longer produced\n",
                            f.name
                        ));
                    }
                }
            }
        }
        for (name, bytes) in files {
            check(&mut failures, format!("{}/{name}", f.name), bytes);
        }
    }
    if results.len() == FIXTURES.len() {
        check(&mut failures, "frames.md".into(), &frames_table(results));
    }
    failures
}

/// The render's own path (`measure` + `resolve`) against the goldens.
#[test]
fn golden_render_plans() {
    let bless = std::env::var("VIMMER_BLESS").is_ok_and(|v| v == "1");
    let results = run_all(TimePath::Resolved);
    let failures = compare_with_goldens(&results, bless);
    assert!(
        failures.is_empty(),
        "golden render plans changed ({} file(s)); if intended, rerun with VIMMER_BLESS=1\n\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// The old path (`VIMMER_RESOLVE=off`, kept until step 12) gives the very same files, byte for
/// byte, and its shadow comparison with `measure` + `resolve` finds no mismatch on any fixture.
/// Never blesses: the goldens are the resolved path's.
#[test]
fn old_path_agrees_with_the_goldens() {
    let results = run_all(OLD);
    let failures = compare_with_goldens(&results, false);
    assert!(
        failures.is_empty(),
        "the old path differs from the goldens ({} file(s)):\n\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// Shadow mode (step 4a), beyond the goldens: the fixtures' time-changing stages combined in ways
/// no single fixture has (text pages and clips after beat sync moved their scenes, pages without
/// recognized words, a hand-written beat grid, unclear beats, the `later` snap mode with
/// subtitles across the cuts). Each variant runs three times: on the render's resolved path, and
/// on the old path with the shadow comparison on and off. The old path with the comparison must
/// find no mismatch; all three must synthesize each narrated scene once and give the same plan,
/// byte for byte. Images are left out (they do not decide time, and are slow in debug).
#[test]
fn shadow_agrees_on_combined_stages() {
    type Edit = fn(&mut Value);
    type Tweak = fn(&mut SchedulerConfig, &Sandbox);
    type Expect = fn(&vimmer_scheduler::shadow::Compared) -> bool;
    fn beat_music(t: &mut Value) {
        t["music"] = json!({
            "source": "assets/music/beat-120bpm.m4a", "volume": 0.5,
            "beat_sync": {"enabled": true, "every": 1, "max_shift_ms": 250, "mode": "nearest"}
        });
    }
    fn no_tweak(_: &mut SchedulerConfig, _: &Sandbox) {}
    let variants: &[(&str, &str, Edit, Tweak, Expect)] = &[
        (
            "pages-on-beats",
            "text-layout-demo",
            |t| {
                beat_music(t);
                t["subtitles"] = json!([
                    {"start_ms": 100, "end_ms": 2000, "text": "first"},
                    {"start_ms": 7600, "end_ms": 9000, "text": "across a cut"}
                ]);
            },
            no_tweak,
            |c| c.cuts > 0 && c.worded_scenes == 1 && c.paged_scenes >= 2 && c.subtitles == 2,
        ),
        (
            "clips-on-beats",
            "video-narration-demo",
            beat_music,
            no_tweak,
            |c| c.cuts > 0 && c.clips == 3,
        ),
        (
            "pages-without-words",
            "text-layout-demo",
            |_| {},
            |cfg, sb| cfg.word_subtitles.whisper_cli = Some(sb.root.join("no-whisper-cli")),
            |c| c.worded_scenes == 0 && c.paged_scenes >= 2,
        ),
        (
            "beats-grid",
            "beats-sfx-demo",
            |t| t["music"]["beats"] = json!({"bpm": 128, "offset_ms": 60}),
            no_tweak,
            |c| c.cuts > 0,
        ),
        (
            "beats-unclear",
            "beats-sfx-demo",
            |_| {},
            |_, sb| {
                let dir = sb.public.join("generated/beats");
                for ((file, _), &(_, ms)) in beat_cache().iter().zip(
                    ASSET_MS
                        .iter()
                        .filter(|(p, _)| p.starts_with("assets/music/")),
                ) {
                    std::fs::write(dir.join(file), beat_cache_text_at(ms, 0.3)).unwrap();
                }
            },
            |c| c.cuts == 0 && c.beat_warnings == 1,
        ),
        (
            "later-with-subtitles",
            "beats-sfx-demo",
            |t| {
                t["music"]["beat_sync"]["mode"] = json!("later");
                t["subtitles"] = json!([
                    {"start_ms": 2000, "end_ms": 3000, "text": "over the first cut"},
                    {"start_ms": 5200, "end_ms": 7000, "text": "into the narration"}
                ]);
            },
            no_tweak,
            |c| c.cuts > 0 && c.subtitles == 2,
        ),
        (
            "word-subtitles-off",
            "word-subtitles-demo",
            |_| {},
            |cfg, _| cfg.word_subtitles.enabled = false,
            |c| c.scenes > 0,
        ),
    ];
    let failures: Vec<String> = std::thread::scope(|s| {
        let handles: Vec<_> = variants
            .iter()
            .map(|&(tag, name, edit, tweak, expect)| {
                s.spawn(move || {
                    let f = FIXTURES.iter().find(|f| f.name == name).unwrap();
                    let mut raw = serde_json::to_value(load_fixture(name)).unwrap();
                    edit(&mut raw);
                    without_images(&mut raw);
                    let input: VideoTimeline = serde_json::from_value(raw).unwrap();
                    let new = run_timeline(
                        f,
                        &format!("shadow-{tag}-new"),
                        &input,
                        Some(TimePath::Resolved),
                        &tweak,
                    );
                    let on = run_timeline(f, &format!("shadow-{tag}-on"), &input, Some(OLD), &tweak);
                    let off = run_timeline(
                        f,
                        &format!("shadow-{tag}-off"),
                        &input,
                        Some(TimePath::Old { shadow: false }),
                        &tweak,
                    );
                    let mut wrong = new.wrong;
                    wrong.extend(on.wrong);
                    wrong.extend(off.wrong);
                    if new.shadow.is_some() {
                        wrong.push(format!("{tag}: the resolved path ran a shadow comparison"));
                    }
                    match &on.shadow {
                        Some(shadow) if !expect(&shadow.compared) => wrong.push(format!(
                            "{tag}: compared less than the variant is for: {:?}",
                            shadow.compared
                        )),
                        Some(_) => {}
                        None => wrong.push(format!("{tag}: the render failed: {:?}", on.files)),
                    }
                    if (new.calls, off.calls) != (on.calls, on.calls) {
                        wrong.push(format!(
                            "{tag}: {} synthesis call(s) on the resolved path, {} on the old path with the shadow on, {} off",
                            new.calls, on.calls, off.calls
                        ));
                    }
                    // The sandbox paths are scrubbed, but they name the sandbox: compare without.
                    let strip = |files: &Files, label: &str| -> Files {
                        files
                            .iter()
                            .map(|(n, b)| {
                                let text = String::from_utf8_lossy(b).replace(label, "<tag>");
                                (n.clone(), text.into_bytes())
                            })
                            .collect()
                    };
                    let on_files = strip(&on.files, &format!("shadow-{tag}-on"));
                    if strip(&off.files, &format!("shadow-{tag}-off")) != on_files {
                        wrong.push(format!(
                            "{tag}: the old path's plan differs with the shadow comparison on and off"
                        ));
                    }
                    if strip(&new.files, &format!("shadow-{tag}-new")) != on_files {
                        wrong.push(format!(
                            "{tag}: the resolved path's plan differs from the old path's"
                        ));
                    }
                    wrong
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().expect("variant panicked"))
            .collect()
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Leaves out the images of every scene that shows something else (they do not decide time, and
/// are slow in debug).
fn without_images(raw: &mut Value) {
    for scene in raw["scenes"].as_array_mut().unwrap() {
        let shown = scene.get("text").is_some_and(|t| t.is_string())
            || scene.get("video").is_some_and(|v| !v.is_null())
            || scene
                .get("layers")
                .is_some_and(|l| l.as_array().is_some_and(|l| !l.is_empty()));
        if shown {
            scene.as_object_mut().unwrap().remove("image");
        }
    }
}

/// The emergency switch: with `VIMMER_RESOLVE=off`, [`plan_render`] takes the old path (with its
/// shadow comparison, which finds nothing) and gives the golden files byte for byte; without it,
/// the resolved path, the same files. (Only this test reads the variable: every other run here
/// names its path.)
#[test]
fn the_emergency_switch_takes_the_old_path() {
    for name in ["beats-sfx-demo", "video-narration-demo"] {
        let f = FIXTURES.iter().find(|f| f.name == name).unwrap();
        let input = load_fixture(name);
        std::env::set_var(RESOLVE_ENV, "off");
        assert_eq!(
            TimePath::from_env(),
            TimePath::Old {
                shadow: vimmer_scheduler::shadow::enabled()
            }
        );
        let off = run_timeline(f, &format!("switch-off-{name}"), &input, None, &|_, _| {});
        std::env::remove_var(RESOLVE_ENV);
        assert_eq!(TimePath::from_env(), TimePath::Resolved);
        let on = run_timeline(f, &format!("switch-on-{name}"), &input, None, &|_, _| {});
        assert!(off.wrong.is_empty(), "{:#?}", off.wrong);
        assert!(on.wrong.is_empty(), "{:#?}", on.wrong);
        if vimmer_scheduler::shadow::enabled() {
            assert!(
                off.shadow.is_some(),
                "{name}: the old path ran without its shadow"
            );
        }
        assert!(
            on.shadow.is_none(),
            "{name}: the resolved path ran a shadow"
        );
        for (what, run) in [("off", &off), ("on", &on)] {
            let failures = compare_with_goldens(&[(f, run.files.clone())], false);
            assert!(
                failures.is_empty(),
                "{name} with the switch {what}:\n{}",
                failures.join("\n")
            );
        }
    }
    assert_eq!(
        TimePath::from_env_values(Some(" OFF "), Some("no")),
        TimePath::Old { shadow: false }
    );
    assert_eq!(
        TimePath::from_env_values(Some("0"), None),
        TimePath::Old { shadow: true }
    );
    for on in [None, Some(""), Some("on"), Some("1")] {
        assert_eq!(
            TimePath::from_env_values(on, Some("off")),
            TimePath::Resolved
        );
    }
}

/// Renders that fail, fail alike on both paths, with the same message: a timeline invalid before
/// narration stretches it (and after: only the first failing stage speaks), one that only the
/// stretch makes invalid (over 200 s), a beat detection that fails, and a clip trim past its
/// file.
#[test]
fn both_paths_fail_alike() {
    type Edit = fn(&mut Value);
    type Tweak = fn(&mut SchedulerConfig, &Sandbox);
    fn no_tweak(_: &mut SchedulerConfig, _: &Sandbox) {}
    // A 199 s scene, then a narrated one the stretch takes past 200 s in all.
    fn too_long_once_narrated(t: &mut Value) {
        t["scenes"] = json!([
            {"id": "long", "duration_ms": 199_000, "text": "Long"},
            {"id": "said", "duration_ms": 1_000, "text": "Hello there, all of you", "narration": {}}
        ]);
    }
    let cases: &[(&str, &str, Edit, Tweak, &str)] = &[
        (
            "invalid-before-and-after",
            "sample-timeline",
            |t| {
                too_long_once_narrated(t);
                t["scenes"].as_array_mut().unwrap().push(json!(
                    {"id": "empty", "duration_ms": 0, "text": "Nothing"}
                ));
            },
            no_tweak,
            "timeline is invalid: scene `empty` has zero duration",
        ),
        (
            "invalid-after-stretch",
            "sample-timeline",
            too_long_once_narrated,
            no_tweak,
            "timeline is invalid: timeline is 201",
        ),
        (
            "beats-detection-fails",
            "beats-sfx-demo",
            |_| {},
            |_, sb| std::fs::remove_dir_all(sb.public.join("generated/beats")).unwrap(),
            "decoding is not faked",
        ),
        (
            "trim-past-the-file",
            "video-clips-demo",
            |t| t["scenes"][1]["video"]["trim_start_ms"] = json!(2_500),
            no_tweak,
            "scene `loop` video: trim_start_ms (2500) is at or after the end of the file (2000 ms)",
        ),
    ];
    let failures: Vec<String> = std::thread::scope(|s| {
        let handles: Vec<_> = cases
            .iter()
            .map(|&(tag, name, edit, tweak, want)| {
                s.spawn(move || {
                    let f = FIXTURES.iter().find(|f| f.name == name).unwrap();
                    let mut raw = serde_json::to_value(load_fixture(name)).unwrap();
                    edit(&mut raw);
                    without_images(&mut raw);
                    let input: VideoTimeline = serde_json::from_value(raw).unwrap();
                    let error = |path: TimePath, label: &str| -> String {
                        let run = run_timeline(
                            f,
                            &format!("fail-{tag}-{label}"),
                            &input,
                            Some(path),
                            &tweak,
                        );
                        let plan: Value = serde_json::from_slice(
                            &run.files.iter().find(|(n, _)| n == "plan.json").unwrap().1,
                        )
                        .unwrap();
                        plan["error"].as_str().unwrap_or("(no error)").to_string()
                    };
                    let new = error(TimePath::Resolved, "new");
                    let old = error(TimePath::Old { shadow: false }, "old");
                    let mut wrong = Vec::new();
                    if new != old {
                        wrong.push(format!("{tag}: old `{old}`, new `{new}`"));
                    }
                    if !new.contains(want) {
                        wrong.push(format!("{tag}: `{new}` does not say `{want}`"));
                    }
                    if tag == "invalid-before-and-after" && new.contains("maximum") {
                        wrong.push(format!("{tag}: `{new}` names a later stage too"));
                    }
                    wrong
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().expect("case panicked"))
            .collect()
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
