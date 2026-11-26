use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::studio::tests::Fixture;

fn job(key: &str) -> Job {
    Job { key: key.into(), file: PathBuf::from(format!("/p/{key}.mp4")), kind: "video".into() }
}

#[test]
fn the_queue_runs_each_key_once_and_at_most_the_limit_at_a_time() {
    let mut q: QueueState<u32> = QueueState::new(2);
    assert!(q.request("a", 1, false));
    assert!(!q.request("a", 2, false), "already waiting");
    assert!(q.request("b", 3, false));
    assert!(q.request("c", 4, false));
    assert_eq!(q.next(), Some(("a".into(), 1)));
    assert!(!q.request("a", 5, true), "already running");
    assert_eq!(q.next(), Some(("b".into(), 3)));
    assert_eq!(q.next(), None, "two run already");
    assert_eq!((q.status("a"), q.status("c"), q.status("z")), (Status::Running, Status::Waiting, Status::Idle));
    q.finish("a", Ok(()));
    assert_eq!(q.status("a"), Status::Idle);
    assert_eq!(q.next(), Some(("c".into(), 4)));
    assert_eq!(q.busy_keys(), HashSet::from(["b".to_string(), "c".to_string()]));
}

#[test]
fn a_failure_is_not_retried_in_a_loop_but_an_explicit_request_retries_once() {
    let mut q: QueueState<()> = QueueState::new(2);
    q.request("a", (), false);
    q.next();
    q.finish("a", Err("a.mp4 could not be read".into()));
    assert_eq!(q.status("a"), Status::Failed("a.mp4 could not be read".into()));
    assert!(!q.request("a", (), false), "the manifest does not ask again");
    assert!(q.request("a", (), true), "an explicit request retries");
    q.next();
    q.finish("a", Err("again".into()));
    assert!(!q.request("a", (), true), "only once");
    assert!(!q.request("a", (), false));
    assert_eq!(q.status("a"), Status::Failed("again".into()));
    // Closed: nothing starts, nothing is queued.
    q.request("b", (), false);
    q.close();
    assert_eq!(q.next(), None);
    assert!(!q.request("c", (), false));
}

/// A queue whose work is `work`, recording the events.
fn test_queue(work: WorkFn) -> (Arc<MediaQueue>, Arc<Mutex<Vec<MediaProgress>>>) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let queue = MediaQueue::new(Arc::new(move |p| sink.lock().unwrap().push(p)), work);
    (queue, events)
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn the_worker_threads_respect_the_limit_and_report_each_job() {
    let (now, most, calls) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (n, m, c) = (now.clone(), most.clone(), calls.clone());
    let (queue, events) = test_queue(Arc::new(move |_job: &Job, _: &Limits, progress: &dyn Fn(f64)| {
        c.fetch_add(1, Ordering::SeqCst);
        let running = n.fetch_add(1, Ordering::SeqCst) + 1;
        m.fetch_max(running, Ordering::SeqCst);
        progress(0.5);
        std::thread::sleep(Duration::from_millis(80));
        n.fetch_sub(1, Ordering::SeqCst);
        Ok(())
    }));
    for key in ["a", "b", "c", "d", "e", "a", "b"] {
        let status = queue.request(job(key), false);
        assert!(matches!(status, Status::Waiting | Status::Running), "{key}: {status:?}");
    }
    wait_until("five jobs", || events.lock().unwrap().iter().filter(|e| e.state == "ready").count() == 5);
    assert_eq!(calls.load(Ordering::SeqCst), 5, "deduplicated by key");
    assert_eq!(most.load(Ordering::SeqCst), MAX_JOBS);
    let events = events.lock().unwrap();
    let a: Vec<(&str, f64)> = events.iter().filter(|e| e.key == "a").map(|e| (e.state, e.progress)).collect();
    assert_eq!(a, [("pending", 0.0), ("pending", 0.5), ("ready", 1.0)]);
    assert!(events.iter().all(|e| e.file.ends_with(".mp4") && e.error.is_none()));
    assert_eq!(queue.status("a"), Status::Idle);
}

#[test]
fn a_failed_job_reports_its_error_and_shutdown_cancels_running_work() {
    let (queue, events) = test_queue(Arc::new(|job: &Job, limits: &Limits, _: &dyn Fn(f64)| {
        if job.key == "bad" {
            return Err(job_error(&job.file, &MediaError::Video { path: job.file.display().to_string(), reason: "not a video".into() }));
        }
        // Runs until cancelled, like an ffmpeg under `run_limited`.
        while !(limits.cancelled)() {
            std::thread::sleep(Duration::from_millis(5));
        }
        Err(job_error(&job.file, &MediaError::Cancelled))
    }));
    queue.request(job("bad"), false);
    wait_until("the failure", || matches!(queue.status("bad"), Status::Failed(_)));
    let failed = events.lock().unwrap().iter().find(|e| e.state == "failed").cloned().unwrap();
    assert_eq!(failed.error.as_deref(), Some("bad.mp4 could not be prepared for the preview: not a video"));
    assert!(matches!(queue.request(job("bad"), false), Status::Failed(_)), "not queued again");

    queue.request(job("slow1"), false);
    queue.request(job("slow2"), false);
    queue.request(job("slow3"), false);
    wait_until("two running, one waiting", || queue.busy_keys().len() == 3);
    let started = Instant::now();
    queue.shutdown(Duration::from_secs(5));
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(queue.busy_keys().is_empty());
    assert_eq!(queue.request(job("later"), true), Status::Idle, "nothing starts after shutdown");
    let events = events.lock().unwrap();
    assert!(!events.iter().any(|e| e.key == "slow3" && e.state != "pending"), "the waiting job never ran");
}

/// A 3x2 PNG.
fn tiny_png() -> Vec<u8> {
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(3, 2, image::Rgb([1, 2, 3])))
        .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
        .unwrap();
    bytes
}

#[test]
fn the_manifest_registers_files_keeps_ids_and_queues_what_has_no_preview_files() {
    let fx = Fixture::new("media-manifest");
    let made = fx.studio.create("P", None, "landscape").unwrap();
    let dir = PathBuf::from(&made.dir);
    fs::write(dir.join("assets/pic.png"), tiny_png()).unwrap();
    fs::write(dir.join("assets/clip.mp4"), b"pretend video").unwrap();
    fs::write(dir.join("assets/font.ttf"), b"font").unwrap();
    let jobs = Arc::new(Mutex::new(Vec::new()));
    let seen = jobs.clone();
    // Work that never finishes on its own, so the state stays pending.
    let (queue, _) = test_queue(Arc::new(move |job: &Job, limits: &Limits, _: &dyn Fn(f64)| {
        seen.lock().unwrap().push(job.clone());
        while !(limits.cancelled)() {
            std::thread::sleep(Duration::from_millis(5));
        }
        Err("cancelled".into())
    }));

    let list = fx.studio.media_manifest(&made.dir, &queue).unwrap();
    let paths: Vec<&str> = list.iter().map(|a| a.path.as_str()).collect();
    assert_eq!(paths, ["assets/clip.mp4", "assets/font.ttf", "assets/pic.png"]);
    let (clip, font, pic) = (&list[0], &list[1], &list[2]);
    assert_eq!((pic.kind.as_str(), pic.width, pic.height, pic.derived.state), ("image", Some(3), Some(2), "none"));
    assert_eq!(font.derived, MediaDerived::none());
    assert_eq!((clip.kind.as_str(), clip.derived.state, clip.derived.proxy.as_deref()), ("video", "pending", None));
    assert_eq!(clip.file, dir.join("assets/clip.mp4").display().to_string());
    assert_eq!(clip.key, quick_fingerprint(&dir.join("assets/clip.mp4")).unwrap());
    assert!(!clip.missing);
    wait_until("the clip's job", || !jobs.lock().unwrap().is_empty());
    assert_eq!(jobs.lock().unwrap()[0].key, clip.key);

    // Saved, camelCase, readable again with the same ids; a second call queues nothing new.
    let saved: serde_json::Value = serde_json::from_str(&fs::read_to_string(dir.join("media.json")).unwrap()).unwrap();
    assert_eq!(saved["version"], 1);
    assert_eq!(saved["assets"][0]["modifiedMs"], clip.modified_ms);
    let again = fx.studio.media_manifest(&made.dir, &queue).unwrap();
    assert_eq!(again.iter().map(|a| &a.id).collect::<Vec<_>>(), list.iter().map(|a| &a.id).collect::<Vec<_>>());
    assert_eq!(jobs.lock().unwrap().len(), 1);

    // Renamed: same id. Removed: kept as missing, not queued.
    fs::rename(dir.join("assets/pic.png"), dir.join("assets/picture.png")).unwrap();
    fs::remove_file(dir.join("assets/clip.mp4")).unwrap();
    let after = fx.studio.media_manifest(&made.dir, &queue).unwrap();
    let picture = after.iter().find(|a| a.path == "assets/picture.png").unwrap();
    assert_eq!(picture.id, pic.id);
    let gone = after.iter().find(|a| a.path == "assets/clip.mp4").unwrap();
    assert!(gone.missing);
    assert_eq!((gone.id.as_str(), gone.derived.state), (clip.id.as_str(), "failed"));
    assert_eq!(gone.derived.error.as_deref(), Some("assets/clip.mp4 is missing from the project."));
    // The JSON shape of the contract.
    let json = serde_json::to_value(gone).unwrap();
    for field in ["id", "path", "kind", "key", "bytes", "modifiedMs", "durationMs", "width", "height", "rotation", "fps", "hasAudio", "hdr", "missing", "file", "derived"] {
        assert!(json.get(field).is_some(), "{field}: {json}");
    }
    for field in ["state", "error", "proxy", "audio", "strip", "wave"] {
        assert!(json["derived"].get(field).is_some(), "{field}");
    }
    queue.shutdown(Duration::from_secs(5));

    // A file that is not in a project folder is refused.
    assert!(fx.studio.media_manifest(&fx.root.display().to_string(), &queue).is_err());
}

#[test]
fn a_broken_media_list_is_kept_aside_and_rebuilt() {
    let fx = Fixture::new("media-broken");
    let made = fx.studio.create("P", None, "landscape").unwrap();
    let dir = PathBuf::from(&made.dir);
    fs::write(dir.join("media.json"), "{ not json").unwrap();
    fs::write(dir.join("assets/pic.png"), tiny_png()).unwrap();
    let (queue, _) = test_queue(Arc::new(|_: &Job, _: &Limits, _: &dyn Fn(f64)| Ok(())));
    let list = fx.studio.media_manifest(&made.dir, &queue).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(fs::read_to_string(dir.join(UNREADABLE_MANIFEST)).unwrap(), "{ not json");
    assert!(matches!(vimmer_media::read_manifest(&dir), ManifestRead::Read(_)));
}

#[test]
fn cache_size_and_prune_keep_what_projects_use() {
    let fx = Fixture::new("media-prune");
    let made = fx.studio.create("P", None, "landscape").unwrap();
    let dir = PathBuf::from(&made.dir);
    fs::write(dir.join("assets/pic.png"), tiny_png()).unwrap();
    let (queue, _) = test_queue(Arc::new(|_: &Job, _: &Limits, _: &dyn Fn(f64)| Ok(())));
    let used = fx.studio.media_manifest(&made.dir, &queue).unwrap()[0].key.clone();
    let root = cache_root(&fx.studio.public_dir);
    for key in [used.as_str(), "orphan", "busy"] {
        fs::create_dir_all(root.join(key)).unwrap();
        fs::write(root.join(key).join(PROXY_FILE), [0u8; 10]).unwrap();
    }
    let legacy = fx.studio.public_dir.join(LEGACY_PREVIEW_AUDIO_DIR);
    fs::create_dir_all(&legacy).unwrap();
    fs::write(legacy.join("x.m4a"), [0u8; 5]).unwrap();
    assert_eq!(cache_bytes(&fx.studio.public_dir), 35);
    let report = prune(&fx.studio, &HashSet::from(["busy".to_string()])).unwrap();
    assert_eq!((report.removed_entries, report.freed_bytes), (2, 15));
    assert!(root.join(&used).is_dir() && root.join("busy").is_dir() && !root.join("orphan").exists());
    assert!(!legacy.exists());
}

fn ffmpeg_runs(fx: &Fixture) -> bool {
    let ok = std::process::Command::new(&fx.studio.ffmpeg).arg("-version").output().is_ok_and(|o| o.status.success());
    if !ok {
        eprintln!("ffmpeg not found: skipping");
    }
    ok
}

#[test]
fn an_imported_clip_gets_its_preview_files_in_the_background() {
    let fx = Fixture::new("media-real");
    if !ffmpeg_runs(&fx) {
        return;
    }
    let made = fx.studio.create("P", None, "landscape").unwrap();
    let dir = PathBuf::from(&made.dir);
    let clip = dir.join("assets/clip.mp4");
    let out = std::process::Command::new(&fx.studio.ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=s=320x240:r=30:d=1", "-f", "lavfi", "-i", "sine=f=440:d=1"])
        .args(["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"])
        .arg(&clip)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let root = cache_root(&fx.studio.public_dir);
    let events = Arc::new(Mutex::new(Vec::new()));
    let recorded = events.clone();
    let queue = MediaQueue::new(
        Arc::new(move |p: MediaProgress| recorded.lock().unwrap().push(p)),
        derive_work(root.clone(), fx.studio.ffmpeg.clone()),
    );
    let first = fx.studio.media_manifest(&made.dir, &queue).unwrap();
    assert_eq!(first[0].derived.state, "pending");
    assert_eq!((first[0].duration_ms.is_some(), first[0].width, first[0].has_audio), (true, Some(320), Some(true)));
    wait_until("ready", || events.lock().unwrap().iter().any(|e| e.state == "ready"));

    let ready = fx.studio.media_manifest(&made.dir, &queue).unwrap().remove(0);
    let d = &ready.derived;
    assert_eq!((d.state, d.error.as_deref()), ("ready", None));
    let key_dir = root.join(&ready.key);
    assert_eq!(d.proxy.as_deref(), Some(key_dir.join(PROXY_FILE).display().to_string().as_str()));
    assert_eq!(d.wave.as_deref(), Some(key_dir.join(WAVE_FILE).display().to_string().as_str()));
    let strip = d.strip.as_ref().unwrap();
    assert_eq!((strip.tiles, strip.tile_width, strip.tile_height, strip.interval_ms), (1, 120, 90, 1000));
    // clip_audio returns the pipeline's file, without extracting again.
    let audio = d.audio.clone().unwrap();
    let stamp = fs::metadata(&audio).unwrap().modified().unwrap();
    let via_clip_audio = crate::assets::extract_clip_audio(&root, &clip, &fx.studio.ffmpeg).unwrap().unwrap();
    assert_eq!(via_clip_audio.display().to_string(), audio);
    assert_eq!(fs::metadata(&audio).unwrap().modified().unwrap(), stamp);
    // media_derived for the same file (as a timeline without a project would ask).
    assert_eq!(derived_for_file(&root, &queue, &clip).unwrap(), *d);
    assert_eq!(derived_for_file(&root, &queue, &dir.join("assets/none.png")).unwrap(), MediaDerived::none());
    assert!(derived_for_file(&root, &queue, &dir.join("assets/none.mp4")).is_err());
    let names: Vec<String> = fs::read_dir(&key_dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert!(!names.iter().any(|n| n.contains(".part")), "{names:?}");
}
