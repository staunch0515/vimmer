use std::sync::atomic::AtomicUsize;
use std::time::Instant;

use super::*;

fn ids(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("m_{i}")).collect()
}

#[test]
fn at_most_three_run_at_once_over_all_jobs_oldest_job_first() {
    let mut b = Batches::new(3);
    assert_eq!(b.add("a", "/p", &ids(4)), ids(4));
    b.add("b", "/q", &ids(2));
    let started: Vec<_> = std::iter::from_fn(|| b.next()).collect();
    assert_eq!(started.len(), 3);
    assert!(started.iter().all(|(job, _, _)| job == "a"));
    assert_eq!(b.running(), 3);
    assert!(b.next().is_none(), "the limit holds");
    assert_eq!(b.finish("a", "m_0", true, false, 0.001), Some(ItemState::Done));
    assert_eq!(b.next(), Some(("a".into(), "/p".into(), "m_3".into())));
    b.finish("a", "m_1", false, false, 0.0005);
    assert_eq!(b.next().map(|n| n.0), Some("b".into()), "then the next job");
    assert!(b.take_finished("a").is_none(), "still running");
    b.finish("a", "m_2", true, false, 0.0);
    b.finish("a", "m_3", true, false, 0.001);
    let s = b.take_finished("a").unwrap();
    assert_eq!((s.done, s.failed, s.cancelled), (3, 1, 0));
    assert!((s.usd - 0.0025).abs() < 1e-9);
    assert!(b.take_finished("a").is_none(), "reported once");
}

#[test]
fn a_file_already_queued_is_not_queued_twice() {
    let mut b = Batches::new(3);
    b.add("a", "/p", &ids(2));
    let held = b.add("b", "/p", &["m_1".into(), "m_5".into(), "m_5".into()]);
    assert_eq!(held, ["m_5"]);
    // Another project's file of the same id is another file.
    assert_eq!(b.add("c", "/other", &["m_1".into()]), ["m_1"]);
}

#[test]
fn cancelling_drops_the_waiting_keeps_the_finished_and_ends_the_running_as_cancelled() {
    let mut b = Batches::new(3);
    b.add("a", "/p", &ids(5));
    for _ in 0..3 {
        b.next();
    }
    b.finish("a", "m_0", true, false, 0.001);
    let dropped = b.cancel("a");
    assert_eq!(dropped, ["m_3", "m_4"]);
    assert!(b.next().is_none(), "nothing more starts");
    assert!(b.is_cancelled("a"));
    // A running request killed by the cancel, and one that finished anyway.
    assert_eq!(b.finish("a", "m_1", false, true, 0.0), Some(ItemState::Cancelled));
    assert_eq!(b.finish("a", "m_2", true, false, 0.002), Some(ItemState::Done));
    let s = b.take_finished("a").unwrap();
    assert_eq!((s.done, s.failed, s.cancelled), (2, 0, 3));
}

#[test]
fn a_fatal_failure_fails_the_jobs_waiting_files() {
    let mut b = Batches::new(1);
    b.add("a", "/p", &ids(3));
    b.next();
    b.finish("a", "m_0", false, false, 0.0);
    assert_eq!(b.fail_waiting("a"), ["m_1", "m_2"]);
    let s = b.take_finished("a").unwrap();
    assert_eq!((s.done, s.failed), (0, 3));
}

#[test]
fn an_empty_job_finishes_at_once() {
    let mut b = Batches::new(3);
    b.add("a", "/p", &[]);
    assert_eq!(b.take_finished("a").unwrap().done, 0);
}

/// The runner with fake work: counts how many run at once, can block until released.
struct Fake {
    describer: Arc<Describer>,
    events: Arc<Mutex<Vec<Value>>>,
    max_running: Arc<AtomicUsize>,
}

fn fake(delay_ms: u64, fail: &'static [&'static str]) -> Fake {
    let events: Arc<Mutex<Vec<Value>>> = Arc::default();
    let sink = events.clone();
    let running = Arc::new(AtomicUsize::new(0));
    let max_running = Arc::new(AtomicUsize::new(0));
    let (r, m) = (running.clone(), max_running.clone());
    let work: DescribeFn = Arc::new(move |_dir: &str, id: &str, limits: &Limits| {
        if id == "m_fatal" {
            // Fails at once (no key): the others still hold their slots.
            return Err(("no key".to_string(), 0.0, true));
        }
        let now = r.fetch_add(1, Ordering::SeqCst) + 1;
        m.fetch_max(now, Ordering::SeqCst);
        let start = Instant::now();
        let mut result = Ok(0.001);
        while start.elapsed() < Duration::from_millis(delay_ms) {
            if (limits.cancelled)() {
                result = Err((understand::CANCELLED.to_string(), 0.0, false));
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        if result.is_ok() && fail.contains(&id) {
            result = Err(("rate limited".to_string(), 0.0002, id == "m_fatal"));
        }
        r.fetch_sub(1, Ordering::SeqCst);
        result
    });
    let emit: EmitFn = Arc::new(move |v| sink.lock().unwrap().push(v));
    Fake { describer: Describer::new(emit, work), events, max_running }
}

fn wait_finished(events: &Arc<Mutex<Vec<Value>>>, job: &str) -> Value {
    let start = Instant::now();
    loop {
        if let Some(v) = events.lock().unwrap().iter().find(|v| v["job"] == job && v["state"] == "finished") {
            return v.clone();
        }
        assert!(start.elapsed() < Duration::from_secs(10), "the job did not finish");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn the_runner_keeps_to_three_requests_and_reports_each_file_and_the_total() {
    let f = fake(60, &["m_4"]);
    let job = f.describer.start("/p", &ids(7));
    let end = wait_finished(&f.events, &job);
    assert_eq!(f.max_running.load(Ordering::SeqCst), 3);
    assert_eq!((end["done"].as_u64(), end["failed"].as_u64()), (Some(6), Some(1)));
    assert!((end["usd"].as_f64().unwrap() - (6.0 * 0.001 + 0.0002)).abs() < 1e-9);
    let events = f.events.lock().unwrap();
    let of = |id: &str| events.iter().filter(|v| v["id"] == id).map(|v| v["state"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(of("m_0"), ["pending", "running", "done"]);
    assert_eq!(of("m_4"), ["pending", "running", "failed"]);
    let failed = events.iter().find(|v| v["id"] == "m_4" && v["state"] == "failed").unwrap();
    assert_eq!(failed["error"], "rate limited");
    drop(events);
    assert_eq!(f.describer.status("/p", "m_4"), (false, Some("rate limited".into())));
    assert_eq!(f.describer.status("/p", "m_0"), (false, None));
}

#[test]
fn cancel_stops_the_running_and_drops_the_waiting() {
    let f = fake(5_000, &[]);
    let job = f.describer.start("/p", &ids(5));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(f.describer.status("/p", "m_4"), (true, None), "waiting counts as analyzing");
    let t = Instant::now();
    f.describer.cancel(&job);
    let end = wait_finished(&f.events, &job);
    assert!(t.elapsed() < Duration::from_secs(2), "cancel does not wait for the requests");
    assert_eq!((end["done"].as_u64(), end["cancelled"].as_u64()), (Some(0), Some(5)));
    assert_eq!(f.max_running.load(Ordering::SeqCst), 3);
}

#[test]
fn a_fatal_failure_ends_the_job() {
    let f = fake(300, &[]);
    let ids: Vec<String> = ["m_fatal", "m_a", "m_b", "m_c", "m_d"].map(String::from).to_vec();
    let job = f.describer.start("/p", &ids);
    let end = wait_finished(&f.events, &job);
    // At most the two started beside it finish (fewer if it failed before they started); every
    // file still waiting fails with it, so nothing is sent after a fatal failure.
    let (done, failed) = (end["done"].as_u64().unwrap(), end["failed"].as_u64().unwrap());
    assert_eq!(done + failed, 5, "{end}");
    assert!(failed >= 3 && done <= 2, "{end}");
    let events = f.events.lock().unwrap();
    for late in ["m_c", "m_d"] {
        assert!(!events.iter().any(|v| v["id"] == late && v["state"] == "running"), "{late} was started");
    }
}

#[test]
fn transcription_waits_one_at_a_time_and_goes_quiet_without_whisper() {
    let mut t = TranscribeState::default();
    assert!(t.request("/p", "m_1", false));
    assert!(!t.request("/p", "m_1", false), "once");
    t.request("/p", "m_2", false);
    assert_eq!(t.next(), Some(("/p".into(), "m_1".into())));
    assert_eq!(t.next(), None, "one at a time");
    assert_eq!(t.status("/p", "m_2"), Some(("pending", None)));
    t.finish(Err(TranscribeError::Unavailable("whisper-cli not found".into())));
    assert_eq!(t.next(), None, "nothing runs without whisper");
    assert!(!t.request("/p", "m_3", false), "automatic requests are ignored");
    assert_eq!(t.status("/p", "m_3"), Some(("unavailable", Some("whisper-cli not found".into()))));
    // An explicit request tries again.
    assert!(t.request("/p", "m_3", true));
    assert_eq!(t.next(), Some(("/p".into(), "m_3".into())));
    t.finish(Err(TranscribeError::Failed("bad audio".into())));
    assert!(!t.request("/p", "m_3", false), "a failed file is not retried on its own");
    assert_eq!(t.status("/p", "m_3"), Some(("failed", Some("bad audio".into()))));
    assert!(t.request("/p", "m_3", true));
    assert_eq!(t.next(), Some(("/p".into(), "m_3".into())));
    t.finish(Ok(()));
    assert_eq!(t.status("/p", "m_3"), None);
}

#[test]
fn the_transcriber_thread_drains_the_queue() {
    let done: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = done.clone();
    let t = Transcriber::new(Arc::new(|_d: &str, _i: &str| Ok(())), Arc::new(move |_d: &str, id: &str| seen.lock().unwrap().push(id.into())));
    t.request("/p", &ids(3), false);
    let start = Instant::now();
    while done.lock().unwrap().len() < 3 {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(*done.lock().unwrap(), ids(3));
}

fn entry(kind: &str, has_audio: Option<bool>) -> ManifestEntry {
    serde_json::from_value(json!({
        "id": "m_1", "path": "assets/a.mp4", "kind": kind, "key": "k1", "bytes": 1, "modifiedMs": 1,
        "durationMs": 1000, "hasAudio": has_audio,
    }))
    .unwrap()
}

#[test]
fn the_states_the_panel_shows() {
    let e = entry("video", Some(true));
    let i = insight(&e, false, None, None);
    assert_eq!((i.understanding_state, i.transcript_state), ("none", "pending"));
    assert_eq!(insight(&e, true, None, None).understanding_state, "analyzing");
    let failed = insight(&e, false, Some("rate limited".into()), None);
    assert_eq!((failed.understanding_state, failed.understanding_error.as_deref()), ("failed", Some("rate limited")));
    assert_eq!(insight(&e, false, None, Some(("unavailable", Some("no whisper".into())))).transcript_state, "unavailable");
    assert_eq!(insight(&entry("video", Some(false)), false, None, None).transcript_state, "none");
    assert_eq!(insight(&entry("image", None), false, None, None).transcript_state, "none");

    let mut done = e.clone();
    done.understanding = Some(serde_json::from_value(json!({"key": "k1", "summary": "海"})).unwrap());
    done.transcript = Some(transcript_from_words("k1", None, &[]));
    let i = insight(&done, false, None, None);
    assert_eq!((i.understanding_state, i.transcript_state), ("done", "done"));
    let v = serde_json::to_value(&i).unwrap();
    assert_eq!(v["understanding"]["summary"], "海");
    assert_eq!(v["understandingState"], "done");
    done.key = "k2".into();
    let i = insight(&done, false, None, None);
    assert_eq!((i.understanding_state, i.transcript_state), ("stale", "stale"));
}
