//! Dumps the per-frame signals of shot detection as CSV (for tuning; see the breakdown report).
//! cargo run --release -p vimmer-media --example breakdown_dump -- VIDEO > out.csv
use std::path::Path;
use vimmer_media::breakdown::frames::{decode_frames, thumb_diff};
fn main() {
    let path = std::env::args().nth(1).expect("video");
    let info = vimmer_media::probe_video(Path::new("ffmpeg"), Path::new(&path)).unwrap();
    let t0 = std::time::Instant::now();
    let f = decode_frames(Path::new("ffmpeg"), Path::new(&path), info.width, info.height, info.fps.unwrap_or(30.0)).unwrap();
    eprintln!("{} frames in {:?}", f.stats.len(), t0.elapsed());
    println!("frame,diff,cells,spread,luma,sd,d2,d5,d10");
    let n = f.thumbs.len();
    for (i, s) in f.stats.iter().enumerate() {
        let lw = |k: usize| if i >= k && i + k < n { thumb_diff(&f.thumbs[i - k], &f.thumbs[i + k]) } else { 0.0 };
        println!("{i},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4}", s.diff, s.cells, s.spread, s.luma, s.luma_sd, lw(2), lw(5), lw(10));
    }
}
