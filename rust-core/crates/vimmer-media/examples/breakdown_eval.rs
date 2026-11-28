//! Measures shot detection against known answers (the breakdown report's test set).
//!
//! cargo run --release -p vimmer-media --example breakdown_eval -- [--params "k=v,k=v;k=v"] NAME=VIDEO,TRUTH ...
//!
//! TRUTH is the `*.truth.json` of scripts/breakdown/. A found cut must be within 2 frames of the
//! truth; a found transition boundary within the transition (3 frames early to 2 late).
use std::path::Path;

use serde_json::Value;
use vimmer_media::breakdown::frames::{decode_frames, Frames};
use vimmer_media::breakdown::shots::{detect, shots_from_boundaries, Params, StartKind, Thumbs};

fn set(p: &mut Params, k: &str, v: f64) {
    match k {
        "cut_min_diff" => p.cut_min_diff = v as f32,
        "cut_ratio" => p.cut_ratio = v as f32,
        "cut_ratio_after" => p.cut_ratio_after = v as f32,
        "run_min_area" => p.run_min_area = v as f32,
        "cut_window" => p.cut_window = v as usize,
        "flash_back" => p.flash_back = v as f32,
        "large_cells" => p.large_cells = v as f32,
        "global_spread" => p.global_spread = v as f32,
        "run_factor" => p.run_factor = v as f32,
        "run_margin" => p.run_margin = v as f32,
        "run_median_window" => p.run_median_window = v as usize,
        "run_min" => p.run_min = v as usize,
        "run_contrast" => p.run_contrast = v as f32,
        "run_min_across" => p.run_min_across = v as f32,
        _ => panic!("unknown param {k}"),
    }
}

fn kind_name(k: StartKind) -> &'static str {
    match k {
        StartKind::Start => "start",
        StartKind::Cut => "cut",
        StartKind::Dissolve => "dissolve",
        StartKind::Fade => "fade",
        StartKind::Wipe => "wipe",
        StartKind::Transition => "transition",
    }
}

fn truth_kind(k: &str) -> &'static str {
    match k {
        "cut" => "cut",
        "dissolve" => "dissolve",
        "fade" => "fade",
        "wipe" => "wipe",
        _ => "transition",
    }
}

#[derive(Default, Clone, Copy)]
struct Tally {
    truth: usize,
    found: usize,
    missed: usize,
    false_: usize,
    abs_err: usize,
    exact: usize,
    kind_ok: usize,
    grad_truth: usize,
    grad_found: usize,
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut sets = vec![String::new()];
    if args.first().map(String::as_str) == Some("--params") {
        sets = args[1].split(';').map(String::from).collect();
        args.drain(0..2);
    }
    let verbose = std::env::var("VERBOSE").is_ok();
    let mut loaded: Vec<(String, Frames, Value)> = Vec::new();
    for a in &args {
        let (name, rest) = a.split_once('=').unwrap();
        let (video, truth) = rest.split_once(',').unwrap();
        let info = vimmer_media::probe_video(Path::new("ffmpeg"), Path::new(video)).unwrap();
        let f = decode_frames(Path::new("ffmpeg"), Path::new(video), info.width, info.height, info.fps.unwrap_or(30.0)).unwrap();
        let t: Value = serde_json::from_str(&std::fs::read_to_string(truth).unwrap()).unwrap();
        loaded.push((name.to_string(), f, t));
    }
    for ps in &sets {
        let mut p = Params { debug: std::env::var("DEBUG").is_ok(), ..Params::default() };
        for kv in ps.split(',').filter(|s| !s.is_empty()) {
            let (k, v) = kv.split_once('=').unwrap();
            set(&mut p, k, v.parse().unwrap());
        }
        println!("== params: {}", if ps.is_empty() { "default" } else { ps });
        println!("{:<16} {:>5} {:>5} {:>6} {:>5} {:>8} {:>6} {:>9}", "video", "truth", "found", "missed", "false", "exact", "meanerr", "kind ok");
        let mut total = Tally::default();
        for (name, f, t) in &loaded {
            let th = Thumbs { w: f.thumb_w as usize, h: f.thumb_h as usize, frames: &f.thumbs };
            let b = detect(&f.stats, &th, f.fps, &p);
            let shots = shots_from_boundaries(&b, f.stats.len(), f.fps, &p);
            let det: Vec<(usize, usize, StartKind)> = shots.iter().skip(1).map(|s| (s.start, s.transition_frames, s.starts)).collect();
            let truth: Vec<(usize, usize, &str)> = t["boundaries"]
                .as_array()
                .unwrap()
                .iter()
                .map(|b| (b["start_frame"].as_u64().unwrap() as usize, b["end_frame"].as_u64().unwrap() as usize, b["kind"].as_str().unwrap()))
                .collect();
            let mut used = vec![false; det.len()];
            let mut tl = Tally { truth: truth.len(), ..Default::default() };
            for &(s, e, k) in &truth {
                let gradual = k != "cut";
                tl.grad_truth += usize::from(gradual);
                // A cut: within 2 frames. A transition: the found window overlaps it.
                let hit = |d: &(usize, usize, StartKind)| {
                    if gradual {
                        d.0 <= e + 2 && d.0 + d.1 + 2 >= s
                    } else {
                        d.0.abs_diff(s) <= 2
                    }
                };
                let best = det
                    .iter()
                    .enumerate()
                    .filter(|(i, d)| !used[*i] && hit(d))
                    .min_by_key(|(_, d)| d.0.abs_diff(s));
                match best {
                    Some((i, d)) => {
                        used[i] = true;
                        tl.found += 1;
                        tl.grad_found += usize::from(gradual);
                        let err = d.0.abs_diff(s);
                        tl.abs_err += err;
                        tl.exact += usize::from(err == 0);
                        let ok = kind_name(d.2) == truth_kind(k);
                        tl.kind_ok += usize::from(ok);
                        if verbose {
                            println!("    ok   truth {s}-{e} {k:<9} found {} +{} {:?} err {}", d.0, d.1, d.2, d.0 as i64 - s as i64);
                        }
                    }
                    None => {
                        tl.missed += 1;
                        if verbose {
                            println!("    MISS truth {s}-{e} {k}");
                        }
                    }
                }
            }
            for (i, d) in det.iter().enumerate() {
                if !used[i] {
                    tl.false_ += 1;
                    if verbose {
                        println!("    FALSE found {} +{} {:?}", d.0, d.1, d.2);
                    }
                }
            }
            println!(
                "{:<16} {:>5} {:>5} {:>6} {:>5} {:>8} {:>6.2} {:>9}",
                name,
                tl.truth,
                tl.found,
                tl.missed,
                tl.false_,
                format!("{}/{}", tl.exact, tl.found),
                tl.abs_err as f64 / tl.found.max(1) as f64,
                format!("{}/{}", tl.kind_ok, tl.found)
            );
            total.truth += tl.truth;
            total.found += tl.found;
            total.missed += tl.missed;
            total.false_ += tl.false_;
            total.abs_err += tl.abs_err;
            total.exact += tl.exact;
            total.kind_ok += tl.kind_ok;
            total.grad_truth += tl.grad_truth;
            total.grad_found += tl.grad_found;
        }
        println!(
            "{:<16} {:>5} {:>5} {:>6} {:>5} {:>8} {:>6.2} {:>9}   gradual found {}/{}",
            "TOTAL",
            total.truth,
            total.found,
            total.missed,
            total.false_,
            format!("{}/{}", total.exact, total.found),
            total.abs_err as f64 / total.found.max(1) as f64,
            format!("{}/{}", total.kind_ok, total.found),
            total.grad_found,
            total.grad_truth
        );
    }
}
