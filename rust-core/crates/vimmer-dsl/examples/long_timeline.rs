//! Writes a long synthetic timeline (`vimmer_dsl::synthetic`) as JSON, for measuring the
//! pipeline at the length cap. Defaults: the 10-minute case (150 scenes, 300 cues).
//!
//! cargo run -p vimmer-dsl --example long_timeline -- [--scenes N] [--seconds S] [--cues N]
//!     [--narrate-every N] [--voiceover N] [--transition-every N] [--no-music] [-o FILE]

use vimmer_dsl::synthetic::{long_timeline_json, LongSpec};

fn main() {
    let mut spec = LongSpec::ten_minutes();
    let mut out: Option<String> = None;
    let mut args = std::env::args().skip(1);
    let number = |v: Option<String>, name: &str| -> u64 {
        v.and_then(|v| v.parse().ok()).unwrap_or_else(|| panic!("{name} needs a number"))
    };
    while let Some(a) = args.next() {
        match a.as_str() {
            "--scenes" => spec.scenes = number(args.next(), &a) as usize,
            "--seconds" => spec.total_ms = number(args.next(), &a) * 1000,
            "--cues" => spec.cues = number(args.next(), &a) as usize,
            "--narrate-every" => spec.narrate_every = number(args.next(), &a) as usize,
            "--voiceover" => spec.voiceover_clips = number(args.next(), &a) as usize,
            "--transition-every" => spec.transition_every = number(args.next(), &a) as usize,
            "--no-music" => spec.music = false,
            "-o" | "--out" => out = args.next(),
            "-h" | "--help" => {
                eprintln!("{}", include_str!("long_timeline.rs").lines().take(5).collect::<Vec<_>>().join("\n"));
                return;
            }
            other => panic!("unknown argument {other}"),
        }
    }
    let text = serde_json::to_string_pretty(&long_timeline_json(&spec)).unwrap() + "\n";
    match out {
        Some(path) => std::fs::write(&path, text).unwrap(),
        None => print!("{text}"),
    }
}
