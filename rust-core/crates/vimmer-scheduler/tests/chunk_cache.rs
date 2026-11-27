//! The render cache (P4, `src/chunk_cache.rs`) through the real pipeline.
//!
//! * [`chunk_props_are_independent`] measures which chunk props an edit changes (the cache key
//!   starts from them): only the chunks whose frames the edit touches.
//! * The pipeline tests run `render_timeline_with` with a fake chunk renderer (an ffmpeg
//!   solid-colour clip of the planned frames, its colour taken from the props, so different props
//!   give different pictures) that counts its calls, and the real ffmpeg/ffprobe for checking,
//!   joining and mixing. Nothing here runs Remotion.
//!
//! Scratch files go under `CARGO_TARGET_TMPDIR` (the build disk), never the system temp dir.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use vimmer_dsl::VideoTimeline;
use vimmer_media::{FfmpegProbe, MediaError, Speech};
use vimmer_scheduler::chunk_cache::ChunkCacheConfig;
use vimmer_scheduler::plan::{chunk_props, plan_chunks};
use vimmer_scheduler::{
    render_timeline_with, ChunkRenderer, Progress, RenderContext, RenderJob, RunReport,
    SchedulerConfig, SchedulerError,
};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn fixture(name: &str) -> Value {
    let path = repo().join("fixtures").join(format!("{name}.json"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The fixture without scene images: normalizing them is slow in a debug build and the cache
/// does not care what a chunk draws (files the props name are covered by the logo test).
fn without_images(name: &str) -> Value {
    let mut t = fixture(name);
    for scene in t["scenes"].as_array_mut().unwrap() {
        scene.as_object_mut().unwrap().remove("image");
    }
    t
}

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("chunk-cache-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

// ---------------------------------------------------------------------------------------------
// Which chunk props an edit changes

/// The props of every chunk as Remotion would get them (time resolved; images not normalized,
/// which renames them the same way before and after an edit).
fn props_of(t: &Value, chunk_ms: u64) -> Vec<String> {
    let t: VideoTimeline = serde_json::from_value(t.clone()).unwrap();
    let r = vimmer_dsl::resolve::resolve(&t, &Default::default());
    plan_chunks(&r.timeline, chunk_ms)
        .iter()
        .map(|c| serde_json::to_string_pretty(&chunk_props(&r.timeline, c)).unwrap())
        .collect()
}

/// [`props_of`] as the key sees it (`chunk_cache::pixel_view`).
fn views_of(t: &Value, chunk_ms: u64) -> Vec<String> {
    props_of(t, chunk_ms)
        .iter()
        .map(|p| {
            let v: Value = serde_json::from_str(p).unwrap();
            serde_json::to_string(&vimmer_scheduler::chunk_cache::pixel_view(&v)).unwrap()
        })
        .collect()
}

fn changed(before: &[String], after: &[String]) -> Vec<usize> {
    assert_eq!(before.len(), after.len(), "the edit changed the chunk plan");
    (0..before.len()).filter(|&i| before[i] != after[i]).collect()
}

/// For each edit: the chunks whose props (and so whose cache keys) change. Props are already cut
/// to the chunk (`plan::chunk_props`: its scenes, the cues overlapping it, and the settings every
/// chunk draws with), so an edit changes only the chunks that show it. A length change moves every
/// later chunk in time (its `chunk.start_frame` and the cues' times), and those must render again:
/// the looks' overlays are drawn from the absolute frame (remotion-renderer/src/motion/look.ts).
#[test]
fn chunk_props_are_independent() {
    // (edit, chunks whose props change, chunks whose keys change)
    type Edit = (&'static str, fn(&mut Value), Vec<usize>, Vec<usize>);
    let cases: Vec<(&str, u64, Vec<Edit>)> = vec![
        (
            "chunk-transitions-demo",
            3_000,
            vec![
                ("text of scene `zoomer` (chunk 1)", |t| t["scenes"][2]["text"] = json!("Edited"), vec![1], vec![1]),
                ("text of scene `words` (chunk 3)", |t| t["scenes"][6]["text"] = json!("Edited"), vec![3], vec![3]),
                ("image of scene `drift` (chunk 2)", |t| t["scenes"][4]["image"] = json!("assets/sample.png"), vec![2], vec![2]),
                ("cue 1 (5.5-8 s, across seam 2/3)", |t| t["subtitles"][1]["text"] = json!("Edited"), vec![1, 2], vec![1, 2]),
                ("music added", |t| t["music"] = json!({"source": "assets/pad-loop.m4a", "volume": 0.3}), vec![], vec![]),
                ("sound effect on `drift` (chunk 2)", |t| t["scenes"][4]["sfx"] = json!([{"src": "assets/sfx/pop.wav", "at_ms": 100}]), vec![2], vec![]),
                ("recording on `drift`, same length", |t| t["scenes"][4]["audio"] = json!({"source": "assets/sfx/pop.wav"}), vec![2], vec![]),
                ("scene `zoomer` 300 ms longer", |t| t["scenes"][2]["duration_ms"] = json!(2_700), vec![1, 2, 3], vec![1, 2, 3]),
                ("look for the whole video", |t| t["look"] = json!({"grade": {"preset": "warm"}}), vec![0, 1, 2, 3], vec![0, 1, 2, 3]),
            ],
        ),
        (
            "text-style-demo",
            1,
            vec![
                ("text of scene `fill-border` (chunk 3)", |t| t["scenes"][3]["text"] = json!("Edited 改"), vec![3], vec![3]),
                ("style of scene `boxed` (chunk 1)", |t| t["scenes"][1]["text_style"] = json!({"box": {"color": "#000000"}}), vec![1], vec![1]),
                ("brand text style", |t| t["brand"]["text_style"]["shadow"] = json!("soft"), (0..7).collect(), (0..7).collect()),
            ],
        ),
    ];
    let mut table = String::from(
        "| fixture | chunks | edit | changed chunk props | changed keys |\n|---|---|---|---|---|\n",
    );
    for (name, chunk_ms, edits) in cases {
        let base = fixture(name);
        let before = props_of(&base, chunk_ms);
        let before_views = views_of(&base, chunk_ms);
        assert_eq!(before, props_of(&base, chunk_ms), "props are deterministic");
        for (what, edit, want_props, want_keys) in edits {
            let mut t = base.clone();
            edit(&mut t);
            let props = changed(&before, &props_of(&t, chunk_ms));
            let keys = changed(&before_views, &views_of(&t, chunk_ms));
            table.push_str(&format!("| {name} | {} | {what} | {props:?} | {keys:?} |\n", before.len()));
            assert_eq!((props, keys), (want_props, want_keys), "{name}: {what}");
        }
    }
    println!("{table}");
}

// ---------------------------------------------------------------------------------------------
// The pipeline with a fake renderer

struct NoSpeech;

impl Speech for NoSpeech {
    fn synthesize(&self, _text: &str, _voice: &str, _out: &Path) -> Result<(), MediaError> {
        panic!("these timelines are not narrated");
    }
}

/// A fake chunk renderer: a solid colour (from the props' fingerprint) for the planned frames,
/// written by ffmpeg. Counts its calls; fails on the chunks in `fail`.
#[derive(Clone, Default)]
struct Fake {
    calls: Arc<Mutex<Vec<usize>>>,
    fail: Arc<Mutex<BTreeSet<usize>>>,
}

impl Fake {
    fn renderer(&self) -> ChunkRenderer {
        let me = self.clone();
        ChunkRenderer {
            id: "fake-solid-colour/1".into(),
            render: Arc::new(move |job: &RenderJob| me.render(job)),
        }
    }

    fn render(&self, job: &RenderJob) -> Result<(), String> {
        self.calls.lock().unwrap().push(job.index);
        if self.fail.lock().unwrap().contains(&job.index) {
            return Err(format!("fake renderer: chunk {} fails", job.index));
        }
        let props = std::fs::read(&job.props).map_err(|e| e.to_string())?;
        let colour = &vimmer_media::fingerprint_bytes(&props)[..6];
        let out = std::process::Command::new("ffmpeg")
            .args(["-y", "-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i"])
            .arg(format!(
                "color=c=0x{colour}:s={}x{}:r={}",
                job.width, job.height, job.fps
            ))
            .args(["-frames:v", &job.frame_count.to_string()])
            .args(["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p"])
            .arg(&job.out)
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).into_owned())
        }
    }

    fn take(&self) -> Vec<usize> {
        let mut calls = std::mem::take(&mut *self.calls.lock().unwrap());
        calls.sort_unstable();
        calls
    }
}

/// One test's folders: a public dir (the committed assets are staged into it from the real one),
/// a work dir, outputs, and the cache.
struct Bench {
    root: PathBuf,
    fake: Fake,
    remotion_dir: PathBuf,
}

impl Bench {
    fn new(name: &str) -> Self {
        let root = scratch(name);
        std::fs::create_dir_all(root.join("public")).unwrap();
        Self {
            root,
            fake: Fake::default(),
            remotion_dir: repo().join("remotion-renderer"),
        }
    }

    fn config(&self, out: &str, chunk_ms: u64) -> SchedulerConfig {
        let mut cfg = SchedulerConfig::new(
            self.root.join("work").join(out),
            self.root.join(format!("{out}.mp4")),
            self.remotion_dir.clone(),
        );
        cfg.public_dir = self.root.join("public");
        // `assets/...` paths are found in the real public dir and staged into this one.
        cfg.asset_dirs = vec![repo().join("remotion-renderer/public")];
        cfg.chunk_ms = chunk_ms;
        cfg.render_concurrency = 2;
        cfg.word_subtitles.enabled = false;
        cfg.chunk_renderer = Some(self.fake.renderer());
        cfg.chunk_cache = ChunkCacheConfig {
            max_bytes: 1 << 30,
            dir: Some(self.root.join("cache")),
        };
        cfg
    }

    /// Renders and returns the report, the last chunk progress and the chunks rendered.
    async fn render(&self, t: &Value, cfg: SchedulerConfig) -> (Result<RunReport, SchedulerError>, Option<Progress>, Vec<usize>) {
        let timeline: VideoTimeline = serde_json::from_value(t.clone()).unwrap();
        let last = Arc::new(Mutex::new(None));
        let seen = last.clone();
        let ctx = RenderContext {
            progress: Arc::new(move |p: Progress| {
                if matches!(p, Progress::Chunks { .. }) {
                    *seen.lock().unwrap() = Some(p);
                }
            }),
            ..RenderContext::silent()
        };
        let result = render_timeline_with(
            timeline,
            cfg,
            Arc::new(FfmpegProbe::default()),
            Arc::new(NoSpeech),
            ctx,
        )
        .await;
        let progress = last.lock().unwrap().clone();
        (result, progress, self.fake.take())
    }
}

/// Every frame's MD5 (`ffmpeg -f framemd5`), without the header: equal means frame-for-frame
/// identical pictures.
fn frame_md5(path: &Path) -> Vec<String> {
    let out = std::process::Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(path)
        .args(["-map", "0:v", "-f", "framemd5", "-"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| !l.starts_with('#'))
        .map(|l| l.rsplit(',').next().unwrap().trim().to_string())
        .collect()
}

fn audio_md5(path: &Path) -> String {
    let out = std::process::Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(path)
        .args(["-map", "0:a", "-f", "md5", "-"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn chunks_progress(p: &Option<Progress>) -> (usize, usize, usize) {
    match p {
        Some(Progress::Chunks { done, total, reused }) => (*done, *total, *reused),
        other => panic!("no chunk progress: {other:?}"),
    }
}

/// A second render of the same timeline renders nothing and gives the same frames; an edit
/// confined to one scene renders only its chunk, and the result equals an uncached render of the
/// edited timeline; changing only the sound (music volume, a sound effect) reuses every chunk.
#[tokio::test]
async fn unchanged_chunks_are_never_rendered_again() {
    let b = Bench::new("reuse");
    let mut t = without_images("chunk-transitions-demo");
    t["music"] = json!({"source": "assets/pad-loop.m4a", "volume": 0.3, "fade_in_ms": 0, "fade_out_ms": 0});

    let (cold, p, calls) = b.render(&t, b.config("cold", 3_000)).await;
    let cold = cold.unwrap();
    assert_eq!(calls, vec![0, 1, 2, 3]);
    assert_eq!((cold.chunks, cold.reused_chunks), (4, 0));
    assert_eq!(chunks_progress(&p), (4, 4, 0));
    assert_eq!(cold.chunk_line(), "Reused 0 chunks, rendered 4");
    assert!(cold.warnings.is_empty(), "{:?}", cold.warnings);

    let (warm, p, calls) = b.render(&t, b.config("warm", 3_000)).await;
    let warm = warm.unwrap();
    assert_eq!(calls, Vec::<usize>::new(), "nothing is rendered twice");
    assert_eq!((warm.chunks, warm.reused_chunks), (4, 4));
    assert_eq!(chunks_progress(&p), (4, 4, 4));
    assert_eq!(warm.chunk_line(), "Reused 4 chunks, rendered 0");
    assert_eq!(frame_md5(&cold.output), frame_md5(&warm.output));
    assert_eq!(audio_md5(&cold.output), audio_md5(&warm.output));
    assert_eq!(frame_md5(&cold.output).len(), 381);

    // One scene's text: only its chunk.
    let mut edited = t.clone();
    edited["scenes"][2]["text"] = json!("Edited in the middle");
    let (one, _, calls) = b.render(&edited, b.config("edited", 3_000)).await;
    let one = one.unwrap();
    assert_eq!(calls, vec![1]);
    assert_eq!(one.chunk_line(), "Reused 3 chunks, rendered 1");
    let mut uncached = b.config("edited-uncached", 3_000);
    uncached.chunk_cache = ChunkCacheConfig::disabled();
    let (fresh, _, calls) = b.render(&edited, uncached).await;
    let fresh = fresh.unwrap();
    assert_eq!(calls, vec![0, 1, 2, 3], "without the cache every chunk renders");
    assert_eq!(fresh.reused_chunks, 0);
    assert_eq!(frame_md5(&one.output), frame_md5(&fresh.output), "cached + rendered = rendered");
    assert_ne!(frame_md5(&one.output), frame_md5(&cold.output));

    // Only the sound: music volume, then a sound effect. Every chunk is reused; the mix changes.
    let mut louder = t.clone();
    louder["music"]["volume"] = json!(0.8);
    let (loud, _, calls) = b.render(&louder, b.config("louder", 3_000)).await;
    let loud = loud.unwrap();
    assert_eq!(calls, Vec::<usize>::new());
    assert_eq!(loud.reused_chunks, 4);
    assert_eq!(frame_md5(&loud.output), frame_md5(&cold.output));
    assert_ne!(audio_md5(&loud.output), audio_md5(&cold.output), "the mix ran again");
    let mut sfx = t.clone();
    sfx["scenes"][4]["sfx"] = json!([{"src": "assets/sfx/pop.wav", "at_ms": 100}]);
    let (pop, _, calls) = b.render(&sfx, b.config("sfx", 3_000)).await;
    assert_eq!(calls, Vec::<usize>::new());
    assert_eq!(pop.unwrap().reused_chunks, 4);

    // A file the chunks read (the brand logo, drawn on every chunk), same path, other content:
    // every chunk again; the old content back: every chunk reused.
    let logo = b.root.join("public/mine/logo.png");
    std::fs::create_dir_all(logo.parent().unwrap()).unwrap();
    let public = repo().join("remotion-renderer/public/assets");
    std::fs::copy(public.join("sample.png"), &logo).unwrap();
    let mut branded = t.clone();
    branded["brand"] = json!({"logo": {"src": "mine/logo.png"}});
    let (r, _, calls) = b.render(&branded, b.config("logo-a", 3_000)).await;
    assert_eq!((calls.len(), r.unwrap().reused_chunks), (4, 0));
    std::fs::copy(public.join("design.png"), &logo).unwrap();
    let (r, _, calls) = b.render(&branded, b.config("logo-b", 3_000)).await;
    assert_eq!((calls.len(), r.unwrap().reused_chunks), (4, 0), "the content is in the key");
    std::fs::copy(public.join("sample.png"), &logo).unwrap();
    let (r, _, calls) = b.render(&branded, b.config("logo-a-again", 3_000)).await;
    assert_eq!((calls.len(), r.unwrap().reused_chunks), (0, 4));
}

/// A render that fails on chunk k (as a killed one would) keeps the chunks finished before it; the
/// next render renders only what is missing.
#[tokio::test]
async fn a_failed_render_leaves_its_finished_chunks() {
    let b = Bench::new("resume");
    let t = without_images("text-style-demo");
    b.fake.fail.lock().unwrap().insert(4);
    let mut cfg = b.config("failed", 1);
    cfg.render_concurrency = 1;
    let (failed, p, calls) = b.render(&t, cfg).await;
    let err = failed.unwrap_err();
    assert!(matches!(err, SchedulerError::RenderFailed { chunk: 4, .. }), "{err}");
    assert_eq!(calls, vec![0, 1, 2, 3, 4], "no chunk starts after the failure");
    assert_eq!(chunks_progress(&p), (4, 7, 0));

    b.fake.fail.lock().unwrap().clear();
    let (resumed, p, calls) = b.render(&t, b.config("resumed", 1)).await;
    let resumed = resumed.unwrap();
    assert_eq!(calls, vec![4, 5, 6], "only the missing chunks");
    assert_eq!(resumed.chunk_line(), "Reused 4 chunks, rendered 3");
    assert_eq!(chunks_progress(&p), (7, 7, 4));

    let mut uncached = b.config("uncached", 1);
    uncached.chunk_cache = ChunkCacheConfig::disabled();
    let (fresh, _, _) = b.render(&t, uncached).await;
    assert_eq!(frame_md5(&resumed.output), frame_md5(&fresh.unwrap().output));

    // A cancelled render keeps what it finished as well.
    let t2 = {
        let mut t2 = t.clone();
        t2["scenes"][6]["text"] = json!("Cancelled before this one");
        t2
    };
    let cancel = RenderContext::silent();
    let handle = cancel.cancel.clone();
    let fake = b.fake.clone();
    let mut cfg = b.config("cancelled", 1);
    cfg.render_concurrency = 1;
    cfg.chunk_renderer = Some(ChunkRenderer {
        id: "fake-solid-colour/1".into(),
        render: Arc::new(move |job: &RenderJob| {
            let r = fake.render(job);
            if job.index == 6 {
                handle.cancel();
            }
            r
        }),
    });
    let timeline: VideoTimeline = serde_json::from_value(t2.clone()).unwrap();
    let r = render_timeline_with(timeline, cfg, Arc::new(FfmpegProbe::default()), Arc::new(NoSpeech), cancel).await;
    assert!(matches!(r, Err(SchedulerError::Cancelled)), "{r:?}");
    assert_eq!(b.fake.take(), vec![6], "chunks 0-5 came from the cache");
    // Chunk 6 was being rendered when the render was cancelled: it is not kept.
    let (after, _, calls) = b.render(&t2, b.config("after-cancel", 1)).await;
    assert_eq!(calls, vec![6]);
    assert_eq!(after.unwrap().reused_chunks, 6);
}

/// A cached file that fails its check is discarded and rendered again; a different Remotion
/// project (a component edited, in a scratch copy) misses everything; `max_bytes: 0` stores
/// nothing; the bound evicts.
#[tokio::test]
async fn bad_entries_projects_and_the_bound() {
    let mut b = Bench::new("bound");
    let t = without_images("chunk-transitions-demo");
    let (cold, _, calls) = b.render(&t, b.config("cold", 3_000)).await;
    let cold = cold.unwrap();
    assert_eq!(calls.len(), 4);

    // Damage one cached file: it is rendered again, with a warning.
    let cache = b.root.join("cache");
    let mp4s: Vec<PathBuf> = std::fs::read_dir(&cache)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "mp4"))
        .collect();
    assert_eq!(mp4s.len(), 4);
    let bytes = std::fs::read(&mp4s[0]).unwrap();
    std::fs::write(&mp4s[0], &bytes[..bytes.len() / 2]).unwrap();
    let (again, _, calls) = b.render(&t, b.config("damaged", 3_000)).await;
    let again = again.unwrap();
    assert_eq!(calls.len(), 1, "the damaged chunk only");
    assert!(again.warnings.iter().any(|w| w.contains("the cached copy")), "{:?}", again.warnings);
    assert_eq!(frame_md5(&again.output), frame_md5(&cold.output));

    // A scratch copy of the Remotion project's sources: same digest, all reused; one component
    // edited, nothing reused.
    let copy = b.root.join("remotion-copy");
    copy_tree(&repo().join("remotion-renderer/src"), &copy.join("src"));
    for f in ["package.json", "package-lock.json", "tsconfig.json"] {
        std::fs::copy(repo().join("remotion-renderer").join(f), copy.join(f)).unwrap();
    }
    copy_tree(&repo().join("remotion-renderer/node_modules/remotion/package.json"), &copy.join("node_modules/remotion/package.json"));
    let real = vimmer_scheduler::chunk_cache::project_digest(&repo().join("remotion-renderer")).unwrap();
    b.remotion_dir = copy.clone();
    let (same, _, calls) = b.render(&t, b.config("copy", 3_000)).await;
    let same = same.unwrap();
    assert_eq!(calls.len(), 4, "the copy has no @remotion packages: another project");
    assert_eq!(same.reused_chunks, 0);
    let (same_again, _, calls) = b.render(&t, b.config("copy-again", 3_000)).await;
    assert_eq!((calls.len(), same_again.unwrap().reused_chunks), (0, 4));
    let component = copy.join("src/components/Brand.tsx");
    let mut text = std::fs::read_to_string(&component).unwrap();
    text.push_str("\n// edited\n");
    std::fs::write(&component, text).unwrap();
    assert_ne!(vimmer_scheduler::chunk_cache::project_digest(&copy).unwrap(), real);
    let (edited, _, calls) = b.render(&t, b.config("component", 3_000)).await;
    assert_eq!((calls.len(), edited.unwrap().reused_chunks), (4, 0), "a component edit renders everything");
    b.remotion_dir = repo().join("remotion-renderer");

    // `0`: nothing stored, nothing read.
    let mut off = b.config("off", 3_000);
    off.chunk_cache.max_bytes = 0;
    let before = dir_names(&cache);
    let (r, _, calls) = b.render(&t, off).await;
    assert_eq!((calls.len(), r.unwrap().reused_chunks), (4, 0));
    assert_eq!(dir_names(&cache), before, "a disabled cache is not touched");

    // A bound smaller than what is cached: a render keeps its own chunks and evicts the others,
    // least recently used first.
    let store = vimmer_scheduler::ChunkStore::new(cache.clone(), 1);
    let all = store.stats().unwrap();
    assert_eq!(all.entries, 12);
    let mut small = b.config("small", 3_000);
    small.chunk_cache.max_bytes = all.bytes / 4;
    let (r, _, calls) = b.render(&t, small.clone()).await;
    assert_eq!((calls.len(), r.unwrap().reused_chunks), (0, 4));
    let left = store.stats().unwrap();
    assert!(left.entries < 12 && left.entries >= 4, "{left:?}");
    let (r, _, calls) = b.render(&t, small).await;
    assert_eq!((calls.len(), r.unwrap().reused_chunks), (0, 4), "its own chunks stayed");
    assert!(store.clear().unwrap() > 0);
    assert_eq!(store.stats().unwrap().entries, 0);
}

fn copy_tree(from: &Path, to: &Path) {
    if from.is_file() {
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(from, to).unwrap();
        return;
    }
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let name = e.file_name();
        if name.to_string_lossy().starts_with("._") {
            continue;
        }
        copy_tree(&e.path(), &to.join(name));
    }
}

fn dir_names(dir: &Path) -> BTreeSet<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}

// ---------------------------------------------------------------------------------------------
// The sound fields draw nothing: real stills

/// Renders `frame` of `props` with `npx remotion still` (the copied Chrome) and returns the
/// picture's MD5 (decoded pixels, `ffmpeg -f framemd5`).
fn still(props: &Value, frame: u32, dir: &Path, name: &str) -> String {
    let remotion = repo().join("remotion-renderer");
    let props_file = dir.join(format!("{name}.json"));
    std::fs::write(&props_file, serde_json::to_vec_pretty(props).unwrap()).unwrap();
    let png = dir.join(format!("{name}-{frame}.png"));
    let chrome = vimmer_media::find_chrome(&remotion).expect("Remotion's Chrome (run a render once)");
    let out = std::process::Command::new("npx")
        .current_dir(&remotion)
        .args(["remotion", "still", "src/index.ts", "Timeline"])
        .arg(&png)
        .arg(format!("--props={}", props_file.display()))
        .arg(format!("--frame={frame}"))
        .arg(format!("--browser-executable={}", chrome.display()))
        .arg("--log=error")
        .output()
        .unwrap();
    assert!(out.status.success(), "remotion still: {}", String::from_utf8_lossy(&out.stderr));
    let md5 = frame_md5(&png);
    assert_eq!(md5.len(), 1);
    md5[0].clone()
}

/// The fields [`vimmer_scheduler::chunk_cache::pixel_view`] leaves out of the key (sound effects,
/// scene audio, narration, clip volumes) draw nothing: for two fixtures, stills of chunk props with
/// those fields changed are pixel-identical to the originals at a handful of frames, while a
/// visible edit (the control) changes them. Needs npx and Remotion's Chrome; run with
/// `cargo test -p vimmer-scheduler --test chunk_cache -- --ignored --nocapture`.
#[test]
#[ignore = "renders stills with Remotion (about a minute)"]
fn stills_show_the_sound_fields_draw_nothing() {
    use vimmer_scheduler::chunk_cache::pixel_view;
    let dir = scratch("stills");
    // (fixture, chunk length, chunk, frames inside it)
    let cases: [(&str, u64, usize, [u32; 3]); 2] = [
        ("beats-sfx-demo", 30_000, 0, [12, 140, 300]),
        ("clip-speech-subtitles", 30_000, 0, [8, 70, 140]),
    ];
    let mut report = String::new();
    for (name, chunk_ms, index, frames) in cases {
        let t: VideoTimeline = serde_json::from_value(fixture(name)).unwrap();
        let r = vimmer_dsl::resolve::resolve(&t, &Default::default());
        let chunk = &plan_chunks(&r.timeline, chunk_ms)[index];
        let props = serde_json::to_value(chunk_props(&r.timeline, chunk)).unwrap();

        // Every sound field changed: other effects, a recording on every scene, another voice,
        // clip volumes.
        let mut sound = props.clone();
        for scene in sound["scenes"].as_array_mut().unwrap() {
            let had_sfx = scene.get("sfx").is_some_and(|s| s.as_array().is_some_and(|a| !a.is_empty()));
            scene["sfx"] = if had_sfx {
                json!([])
            } else {
                json!([{"src": "assets/sfx/ding.wav", "at_ms": 200, "volume": 0.4}, {"src": "assets/sfx/whoosh.wav", "at_ms": 900}])
            };
            scene["audio"] = json!({"source": "assets/pad-loop.m4a", "offset_ms": 250});
            scene["narration"] = json!({"text": "Another line entirely", "voice": "Samantha"});
            if let Some(video) = scene.get_mut("video").and_then(Value::as_object_mut) {
                video.insert("volume".into(), json!(0.95));
            }
        }
        assert_ne!(props, sound);
        assert_eq!(pixel_view(&props), pixel_view(&sound), "the key does not see the change");
        // The control: one visible change.
        let mut visible = props.clone();
        visible["scenes"][0]["text"] = json!("A visible edit 看得见的改动");
        assert_ne!(pixel_view(&props), pixel_view(&visible));

        for frame in frames {
            let a = still(&props, frame, &dir, &format!("{name}-a"));
            let b = still(&sound, frame, &dir, &format!("{name}-sound"));
            assert_eq!(a, b, "{name} frame {frame}: sound fields changed the picture");
            report.push_str(&format!("{name} frame {frame}: identical ({a})\n"));
        }
        let a = still(&props, frames[0], &dir, &format!("{name}-a"));
        let c = still(&visible, frames[0], &dir, &format!("{name}-visible"));
        assert_ne!(a, c, "{name}: the control must change the picture");
        report.push_str(&format!("{name} frame {}: control differs\n", frames[0]));
    }
    println!("{report}");
}
