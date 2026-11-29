//! Prints the steps found in frames `from..to` of a video, with what the step finder saw (tuning).
//! cargo run --release -p vimmer-media --example breakdown_steps -- VIDEO [FROM TO]
use std::path::Path;
use vimmer_media::breakdown::frames::decode_frames;
use vimmer_media::breakdown::shots::Thumbs;
use vimmer_media::breakdown::steps::find_steps;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let info = vimmer_media::probe_video(Path::new("ffmpeg"), Path::new(&a[1])).unwrap();
    let fps = info.fps.unwrap_or(30.0);
    let f = decode_frames(Path::new("ffmpeg"), Path::new(&a[1]), info.width, info.height, fps).unwrap();
    let from = a.get(2).map_or(0, |v| v.parse().unwrap());
    let to = a.get(3).map_or(f.thumbs.len(), |v| v.parse().unwrap());
    let th = Thumbs { w: f.thumb_w as usize, h: f.thumb_h as usize, frames: &f.thumbs };
    std::env::set_var("VIMMER_STEPS_DEBUG", "1");
    for s in find_steps(&th, from, to, fps) {
        println!("{}-{} {:?} {:?}", s.start, s.end, s.kind, s.region);
    }
}
