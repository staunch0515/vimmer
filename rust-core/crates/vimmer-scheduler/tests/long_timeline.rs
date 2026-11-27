//! P4 "10 分钟": the pure time decision and the chunk planning of a synthetic 10-minute timeline
//! (`vimmer_dsl::synthetic`), timed, and the per-chunk render props checked to stay the size of
//! the chunk, not of the whole timeline. `cargo test -p vimmer-scheduler --release --test
//! long_timeline -- --nocapture` prints the numbers quoted in docs/P4-时长上限-报告.md.

use std::time::Instant;

use vimmer_dsl::synthetic::{long_timeline, LongSpec};
use vimmer_dsl::{resolve_timeline, validate, Measurements, MAX_FRAMES};
use vimmer_scheduler::plan::chunk_props;
use vimmer_scheduler::{plan_chunks, DEFAULT_CHUNK_MS};

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

#[test]
fn ten_minutes_resolves_and_plans_in_chunks_of_their_own_size() {
    let spec = LongSpec::ten_minutes();
    let t0 = Instant::now();
    let tl = long_timeline(&spec);
    let generated = ms(t0);

    let t0 = Instant::now();
    validate(&tl).unwrap();
    let validated = ms(t0);

    // The pure resolve, as the editor's fast path calls it (nothing measured yet: estimates).
    let t0 = Instant::now();
    let runs = 20;
    let mut resolved = None;
    for _ in 0..runs {
        resolved = Some(resolve_timeline(&tl, &Measurements::default()));
    }
    let resolve_each = ms(t0) / runs as f64;
    let r = resolved.unwrap();
    assert!(!r.has_errors());
    assert!(r.total_frames <= MAX_FRAMES, "{}", r.total_frames);

    // Chunk planning over the resolved timeline, and every chunk's render props.
    let t0 = Instant::now();
    let chunks = plan_chunks(&r.timeline, DEFAULT_CHUNK_MS);
    let props: Vec<String> =
        chunks.iter().map(|c| serde_json::to_string(&chunk_props(&r.timeline, c)).unwrap()).collect();
    let planned = ms(t0);
    let whole = serde_json::to_string(&r.timeline).unwrap().len();
    let sizes: Vec<usize> = props.iter().map(String::len).collect();
    let largest = *sizes.iter().max().unwrap();
    let total: usize = sizes.iter().sum();

    eprintln!(
        "10-minute synthetic timeline: {} scenes, {} cues, {} frames resolved\n\
         generate {generated:.2} ms, validate {validated:.2} ms, resolve (pure, estimates) {resolve_each:.2} ms\n\
         plan_chunks + chunk_props for {} chunks: {planned:.2} ms\n\
         props per chunk: largest {largest} B, mean {} B, all chunks {total} B; whole timeline {whole} B",
        tl.scenes.len(),
        tl.subtitles.len(),
        r.total_frames,
        chunks.len(),
        total / chunks.len(),
    );

    // Chunks cover the timeline exactly, in order.
    assert_eq!(chunks.iter().map(|c| c.frame_count).sum::<u32>(), r.total_frames);
    assert!(chunks.len() >= 15, "about one chunk per 30 s: {}", chunks.len());
    // A chunk carries its own scenes and only the cues that overlap it: every chunk's props are a
    // small part of the whole, and all of them together about the whole once (not chunks × whole).
    for (c, p) in chunks.iter().zip(&props) {
        let v: serde_json::Value = serde_json::from_str(p).unwrap();
        assert_eq!(v["scenes"].as_array().unwrap().len(), c.scenes.len());
        let cues = v["chunk"]["subtitles"].as_array().unwrap().len();
        let span_ms = u64::from(c.frame_count) * 1000 / 30;
        let expected = span_ms * spec.cues as u64 / spec.total_ms;
        assert!(cues as u64 <= expected + 2, "chunk {}: {cues} cues for {span_ms} ms", c.index);
    }
    assert!(largest * 5 < whole, "largest chunk props {largest} B against the whole {whole} B");
    assert!(total < whole * 3, "all props {total} B against the whole {whole} B");
}
