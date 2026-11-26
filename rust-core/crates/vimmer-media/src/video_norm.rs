//! Video clips: the ffmpeg arguments that normalize a clip once before render (probing is in
//! `video_probe`).
//!
//! A clip is normalized to exactly the frames the renderer will show: trimmed, at its speed, at
//! the timeline fps (constant), upright (ffmpeg applies the stored rotation), sized for its `fit`
//! in its box (see [`fit_size`]), BT.709 SDR (HDR is tone-mapped when ffmpeg can), H.264 yuv420p
//! with a short GOP and no B-frames so any frame can be decoded quickly and exactly. Its sound,
//! when it is heard, goes to a separate WAV fitted to the time it plays (looped with the picture
//! when the clip loops). The scheduler runs the commands (cancellable) and caches the outputs by
//! [`fingerprint`] of the source bytes plus [`ClipJob::key`].

use std::io::Read;
use std::path::{Path, PathBuf};

use vimmer_dsl::{ImageFit, Resolution};

use crate::video_probe::ToneMapper;

/// Frames between keyframes of a normalized clip (half a second at 30 fps).
pub const CLIP_GOP: u32 = 15;
/// Sample rate of a clip's sound (the soundtrack's rate).
pub const CLIP_SAMPLE_RATE: u64 = 48_000;

/// A 128-bit FNV-1a fingerprint of the file's bytes, as 32 hex digits. Not cryptographic: it only
/// tells a changed source from an unchanged one for the cache.
pub fn fingerprint(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Fnv128::default();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.write(&buf[..n]);
    }
    Ok(hasher.hex())
}

/// The fingerprint of a string (for combining a source fingerprint with parameters).
pub fn fingerprint_str(s: &str) -> String {
    fingerprint_bytes(s.as_bytes())
}

/// The fingerprint of some bytes.
pub fn fingerprint_bytes(bytes: &[u8]) -> String {
    let mut hasher = Fnv128::default();
    hasher.write(bytes);
    hasher.hex()
}

struct Fnv128(u128);

impl Default for Fnv128 {
    fn default() -> Self {
        Self(0x6c62272e07bb014262b821756295c58d)
    }
}

impl Fnv128 {
    const PRIME: u128 = 0x0000000001000000000000000000013B;

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= u128::from(b);
            self.0 = self.0.wrapping_mul(Self::PRIME);
        }
    }

    fn hex(&self) -> String {
        format!("{:032x}", self.0)
    }
}

/// The picture size of a normalized clip: scale the source (display size) to `scale`, then cut
/// the centre `crop` when there is one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FitSize {
    pub scale: (u32, u32),
    pub crop: Option<(u32, u32)>,
}

impl FitSize {
    /// The size of the written picture.
    pub fn output(&self) -> (u32, u32) {
        self.crop.unwrap_or(self.scale)
    }
}

/// Largest even number at most `x` (at least 2).
fn floor_even(x: f64) -> u32 {
    (((x + 1e-6).floor() as u32) / 2 * 2).max(2)
}

/// How big a clip of display size `source` is written for a `fit` in a `target` box, in pixels:
///
/// * `cover`: scaled so it covers the box, never above its own size, then cut to the box's aspect
///   around the centre. The renderer shows it with `object-fit: cover` (centred) in an element the
///   size of the box, and scene motion / keyframes transform that element, so the cut-off part
///   could never show. A source smaller than the box keeps its pixels (the renderer enlarges it).
/// * `contain`: scaled to fit inside the box, never above its own size.
///
/// Sizes are even (yuv420p). A zero-sized box or source keeps the source size.
pub fn fit_size(source: Resolution, target: Resolution, fit: ImageFit) -> FitSize {
    let (sw, sh) = (f64::from(source.width), f64::from(source.height));
    let (bw, bh) = (f64::from(target.width), f64::from(target.height));
    if sw <= 0.0 || sh <= 0.0 || bw <= 0.0 || bh <= 0.0 {
        return FitSize {
            scale: (floor_even(sw.max(2.0)), floor_even(sh.max(2.0))),
            crop: None,
        };
    }
    let s = match fit {
        ImageFit::Cover => (bw / sw).max(bh / sh),
        ImageFit::Contain => (bw / sw).min(bh / sh),
    }
    .min(1.0);
    let scale = (floor_even(sw * s), floor_even(sh * s));
    let crop = match fit {
        ImageFit::Contain => None,
        ImageFit::Cover => {
            let (w, h) = (f64::from(scale.0), f64::from(scale.1));
            let cw = scale.0.min(floor_even(h * bw / bh));
            let ch = scale.1.min(floor_even(w * bh / bw));
            ((cw, ch) != scale).then_some((cw, ch))
        }
    };
    FitSize { scale, crop }
}

/// Turning an HDR source into BT.709 SDR: the mapper and what the source is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToneMap {
    pub mapper: ToneMapper,
    /// The source's transfer (`arib-std-b67`, `smpte2084`), primaries and matrix, as ffprobe
    /// names them.
    pub transfer: String,
    pub primaries: Option<String>,
    pub matrix: Option<String>,
}

impl ToneMap {
    /// The filters (after scaling) that map the picture to BT.709 SDR, ending in yuv420p.
    pub fn filter(&self) -> String {
        match self.mapper {
            ToneMapper::Zscale => {
                // zimg's names: primaries `2020`, matrix `2020_ncl` (BT.2020 is what HLG and PQ
                // use when untagged). `mobius` keeps the shadows and mid-tones as they are and
                // only rolls the highlights off: measured on HLG made from SDR bars it comes back
                // within 10% of the original brightness, where the common `hable` recipe loses
                // a third of it.
                let pin = match self.primaries.as_deref() {
                    Some("bt709") => "709",
                    _ => "2020",
                };
                let min = match self.matrix.as_deref() {
                    Some("bt2020c") => "2020_cl",
                    Some("bt709") => "709",
                    _ => "2020_ncl",
                };
                format!(
                    "zscale=tin={tin}:pin={pin}:min={min}:t=linear:npl=100,format=gbrpf32le,\
                     zscale=p=709,tonemap=tonemap=mobius:desat=0,\
                     zscale=t=709:m=709:r=tv,format=yuv420p",
                    tin = self.transfer,
                )
            }
            ToneMapper::Libplacebo => "libplacebo=colorspace=bt709:color_primaries=bt709:\
                 color_trc=bt709:range=tv:tonemapping=auto:format=yuv420p"
                .to_string(),
        }
    }
}

/// One normalization of a clip: which part of the file, how fast, how many output frames and how
/// big.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipJob {
    pub src: PathBuf,
    pub trim_start_ms: u64,
    /// Length of the trimmed part of the file, in ms.
    pub source_ms: u64,
    /// Effective speed (already fitted for `stretch`).
    pub speed: f64,
    pub fps: u32,
    /// Exactly this many frames are written (the last frame is repeated if the file runs short).
    pub frames: u64,
    /// Display size of the source (after its rotation), from the probe.
    pub source_size: Resolution,
    /// The box the clip is shown in, px: the frame for a scene background, the layer's box for a
    /// `video` layer.
    pub target: Resolution,
    /// How the clip fills `target` (the clip's `fit`), see [`fit_size`].
    pub fit: ImageFit,
    /// Set for an HDR source when ffmpeg can tone-map; an HDR source without one is converted
    /// as if it were SDR (washed out), and the scheduler warns.
    pub tone_map: Option<ToneMap>,
}

impl ClipJob {
    /// Everything but the source bytes that changes the output, for the cache key.
    pub fn key(&self) -> String {
        let size = self.size();
        let (w, h) = size.scale;
        let crop = size
            .crop
            .map_or(String::new(), |(cw, ch)| format!("c{cw}x{ch}"));
        let tone = self.tone_map.as_ref().map_or(String::from("sdr"), |t| {
            format!(
                "{}:{}:{}:{}",
                t.mapper.as_str(),
                t.transfer,
                t.primaries.as_deref().unwrap_or("-"),
                t.matrix.as_deref().unwrap_or("-")
            )
        });
        format!(
            "v2|{}|{}|{:.6}|{}|{}|{w}x{h}{crop}|{tone}|bt709",
            self.trim_start_ms, self.source_ms, self.speed, self.fps, self.frames,
        )
    }

    /// The written picture size (see [`fit_size`]).
    pub fn size(&self) -> FitSize {
        fit_size(self.source_size, self.target, self.fit)
    }

    /// Input options: accurate seek to the trim start and read only the trimmed part. A file that
    /// runs short is padded by the filter (`tpad`), so frames past the trim end never show. ffmpeg
    /// applies the stored rotation while decoding (`-autorotate` is on by default), so the
    /// filters see the upright picture at its display size.
    fn input_args(&self) -> Vec<String> {
        vec![
            "-ss".into(),
            secs(self.trim_start_ms),
            "-t".into(),
            secs(self.source_ms),
            "-i".into(),
            self.src.display().to_string(),
        ]
    }

    /// The video filter: restart time at 0, apply the speed, resample to a constant `fps`, scale
    /// (and cut) for the fit, tone-map HDR to BT.709, square pixels, yuv420p, and repeat the last
    /// frame if the file is short.
    pub fn video_filter(&self) -> String {
        let size = self.size();
        let mut f = format!(
            "setpts=(PTS-STARTPTS)/{speed:.6},fps={fps},scale={w}:{h}",
            speed = self.speed,
            fps = self.fps,
            w = size.scale.0,
            h = size.scale.1,
        );
        if let Some((cw, ch)) = size.crop {
            f.push_str(&format!(",crop={cw}:{ch}"));
        }
        if let Some(tone) = &self.tone_map {
            f.push(',');
            f.push_str(&tone.filter());
        }
        // ffmpeg 7+ takes the stream's colour tags from the frames, so they are set here (the
        // `-color_*` output options alone leave an untagged source untagged).
        f.push_str(&format!(
            ",setsar=1,format=yuv420p,\
             setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709:range=tv,\
             tpad=stop_mode=clone:stop={}",
            self.frames
        ));
        f
    }

    /// Full ffmpeg arguments that write the normalized clip to `dst` (an `.mp4`).
    pub fn video_args(&self, dst: &Path) -> Vec<String> {
        let mut args: Vec<String> = ["-y", "-hide_banner", "-nostdin", "-loglevel", "error"]
            .map(String::from)
            .to_vec();
        args.extend(self.input_args());
        args.extend([
            "-map".into(),
            "0:v:0".into(),
            "-vf".into(),
            self.video_filter(),
            "-frames:v".into(),
            self.frames.to_string(),
            "-r".into(),
            self.fps.to_string(),
            "-c:v".into(),
            "libx264".into(),
            "-preset".into(),
            "veryfast".into(),
            "-crf".into(),
            "18".into(),
            "-g".into(),
            CLIP_GOP.to_string(),
            "-keyint_min".into(),
            CLIP_GOP.to_string(),
            "-sc_threshold".into(),
            "0".into(),
            "-bf".into(),
            "0".into(),
            "-pix_fmt".into(),
            "yuv420p".into(),
            // Always tagged BT.709 SDR, which is what the frames are after tone mapping (and
            // what an SDR source almost always is).
            "-color_primaries".into(),
            "bt709".into(),
            "-color_trc".into(),
            "bt709".into(),
            "-colorspace".into(),
            "bt709".into(),
            "-color_range".into(),
            "tv".into(),
            "-an".into(),
            "-movflags".into(),
            "+faststart".into(),
        ]);
        args.push(dst.display().to_string());
        args
    }

    /// Samples of one pass of the clip's sound: exactly its frames at [`CLIP_SAMPLE_RATE`].
    pub fn clip_samples(&self) -> u64 {
        (self.frames * CLIP_SAMPLE_RATE + u64::from(self.fps) / 2) / u64::from(self.fps)
    }

    /// The audio filter: restart at 0, stereo 48 kHz, the speed as an `atempo` chain (pitch kept),
    /// cut or padded to exactly one pass of the picture, then looped up to `total` samples when
    /// `looped`. The output is `total` samples long when looped, one pass otherwise.
    pub fn audio_filter(&self, looped: bool, total: u64) -> String {
        let pass = self.clip_samples();
        let mut f = format!(
            "asetpts=PTS-STARTPTS,aresample={CLIP_SAMPLE_RATE},aformat=sample_fmts=fltp:channel_layouts=stereo"
        );
        for t in atempo_chain(self.speed) {
            f.push_str(&format!(",atempo={t:.6}"));
        }
        f.push_str(&format!(",atrim=end_sample={pass},apad=whole_len={pass}"));
        if looped && total > pass {
            f.push_str(&format!(
                ",aloop=loop=-1:size={pass},atrim=end_sample={total}"
            ));
        }
        f
    }

    /// Full ffmpeg arguments that write the clip's sound to `dst` (a 16-bit stereo `.wav`).
    pub fn audio_args(&self, looped: bool, total: u64, dst: &Path) -> Vec<String> {
        let mut args: Vec<String> = ["-y", "-hide_banner", "-nostdin", "-loglevel", "error"]
            .map(String::from)
            .to_vec();
        args.extend(self.input_args());
        args.extend([
            "-map".into(),
            "0:a:0".into(),
            "-af".into(),
            self.audio_filter(looped, total),
            "-ar".into(),
            CLIP_SAMPLE_RATE.to_string(),
            "-ac".into(),
            "2".into(),
            "-c:a".into(),
            "pcm_s16le".into(),
        ]);
        args.push(dst.display().to_string());
        args
    }
}

/// `atempo` factors whose product is `speed`, each within the filter's 0.5..=2 sweet spot.
pub fn atempo_chain(speed: f64) -> Vec<f64> {
    let mut out = Vec::new();
    if !(speed.is_finite() && speed > 0.0) || (speed - 1.0).abs() < 1e-9 {
        return out;
    }
    let mut s = speed;
    while s > 2.0 {
        out.push(2.0);
        s /= 2.0;
    }
    while s < 0.5 {
        out.push(0.5);
        s /= 0.5;
    }
    out.push(s);
    out
}

fn secs(ms: u64) -> String {
    format!("{}.{:03}", ms / 1000, ms % 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atempo_chain_multiplies_to_the_speed() {
        assert!(atempo_chain(1.0).is_empty());
        assert_eq!(atempo_chain(1.5), vec![1.5]);
        assert_eq!(atempo_chain(4.0), vec![2.0, 2.0]);
        assert_eq!(atempo_chain(0.25), vec![0.5, 0.5]);
        for s in [0.1, 0.3, 0.7, 3.3, 7.9] {
            let chain = atempo_chain(s);
            let p: f64 = chain.iter().product();
            assert!((p - s).abs() < 1e-9, "{s}: {chain:?}");
            assert!(chain.iter().all(|t| (0.5..=2.0).contains(t)));
        }
    }

    fn job() -> ClipJob {
        ClipJob {
            src: PathBuf::from("/p/a.mp4"),
            trim_start_ms: 1_500,
            source_ms: 3_000,
            speed: 2.0,
            fps: 30,
            frames: 45,
            source_size: res(1280, 720),
            target: res(1920, 1080),
            fit: ImageFit::Cover,
            tone_map: None,
        }
    }

    fn res(width: u32, height: u32) -> Resolution {
        Resolution { width, height }
    }

    fn fit(sw: u32, sh: u32, bw: u32, bh: u32, f: ImageFit) -> FitSize {
        fit_size(res(sw, sh), res(bw, bh), f)
    }

    #[test]
    fn cover_covers_the_box_and_cuts_to_its_aspect() {
        // A 4K portrait phone clip in a landscape frame: scaled to the frame's width (not down to
        // 608x1080), then the centre band.
        let p = fit(2160, 3840, 1920, 1080, ImageFit::Cover);
        assert_eq!(p.scale, (1920, 3412));
        assert_eq!(p.crop, Some((1920, 1080)));
        // A 4K landscape clip in a portrait frame: scaled to the frame's height.
        let l = fit(3840, 2160, 1080, 1920, ImageFit::Cover);
        assert_eq!(l.scale, (3412, 1920));
        assert_eq!(l.output(), (1080, 1920));
        // Same aspect: just scaled, nothing to cut.
        assert_eq!(fit(3840, 2160, 1920, 1080, ImageFit::Cover).crop, None);
        assert_eq!(
            fit(3840, 2160, 1920, 1080, ImageFit::Cover).scale,
            (1920, 1080)
        );
        // Smaller than the box: never enlarged, cut to the box's aspect at its own size.
        let small = fit(1080, 1920, 1920, 1080, ImageFit::Cover);
        assert_eq!(small.scale, (1080, 1920));
        assert_eq!(small.crop, Some((1080, 606)));
        // A PiP layer box (576x324 of a 1080p frame) from a portrait clip.
        let pip = fit(1080, 1920, 576, 324, ImageFit::Cover);
        assert_eq!((pip.scale, pip.crop), ((576, 1024), Some((576, 324))));
    }

    #[test]
    fn contain_fits_inside_and_never_enlarges() {
        assert_eq!(
            fit(2160, 3840, 1920, 1080, ImageFit::Contain),
            FitSize {
                scale: (606, 1080),
                crop: None
            }
        );
        assert_eq!(
            fit(3840, 2160, 1080, 1920, ImageFit::Contain).scale,
            (1080, 606)
        );
        assert_eq!(
            fit(640, 360, 1920, 1080, ImageFit::Contain).scale,
            (640, 360)
        );
        // Odd sizes become even, without exceeding the source.
        assert_eq!(
            fit(641, 361, 1920, 1080, ImageFit::Contain).scale,
            (640, 360)
        );
        // No box: the source size.
        assert_eq!(fit(1280, 720, 0, 0, ImageFit::Cover).scale, (1280, 720));
    }

    #[test]
    fn video_args_trim_speed_and_force_the_frame_count() {
        let args = job().video_args(Path::new("/g/x.mp4"));
        let s = args.join(" ");
        assert!(s.contains("-ss 1.500 -t 3.000 -i /p/a.mp4"), "{s}");
        assert!(s.contains("setpts=(PTS-STARTPTS)/2.000000,fps=30,"), "{s}");
        assert!(
            s.contains("tpad=stop_mode=clone:stop=45 -frames:v 45"),
            "{s}"
        );
        assert!(
            s.contains("-g 15 -keyint_min 15 -sc_threshold 0 -bf 0"),
            "{s}"
        );
        assert!(s.contains("scale=1280:720,setsar=1,format=yuv420p,setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709:range=tv,tpad"), "{s}");
        assert!(
            s.contains("-color_primaries bt709 -color_trc bt709 -colorspace bt709 -color_range tv"),
            "{s}"
        );
        assert!(s.ends_with("-an -movflags +faststart /g/x.mp4"));
    }

    #[test]
    fn video_filter_cuts_for_cover_and_tone_maps_hdr() {
        let mut j = job();
        j.source_size = res(2160, 3840);
        assert!(j
            .video_filter()
            .contains(",scale=1920:3412,crop=1920:1080,setsar=1,"));
        j.fit = ImageFit::Contain;
        assert!(j.video_filter().contains(",scale=606:1080,setsar=1,"));
        j.tone_map = Some(ToneMap {
            mapper: ToneMapper::Zscale,
            transfer: "arib-std-b67".into(),
            primaries: Some("bt2020".into()),
            matrix: Some("bt2020nc".into()),
        });
        let f = j.video_filter();
        assert!(
            f.contains(",scale=606:1080,zscale=tin=arib-std-b67:pin=2020:min=2020_ncl:t=linear:npl=100,format=gbrpf32le,zscale=p=709,tonemap=tonemap=mobius:desat=0,zscale=t=709:m=709:r=tv,format=yuv420p,setsar=1,"),
            "{f}"
        );
        let mut gpu = j.clone();
        gpu.tone_map.as_mut().unwrap().mapper = ToneMapper::Libplacebo;
        assert!(gpu.video_filter().contains(",libplacebo=colorspace=bt709:"));
        assert_ne!(gpu.key(), j.key(), "the mapper is part of the key");
    }

    #[test]
    fn audio_filter_is_one_pass_or_looped_to_the_span() {
        let j = job();
        assert_eq!(j.clip_samples(), 72_000);
        assert_eq!(
            j.audio_filter(false, 0),
            "asetpts=PTS-STARTPTS,aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo,\
             atempo=2.000000,atrim=end_sample=72000,apad=whole_len=72000"
        );
        assert!(j
            .audio_filter(true, 200_000)
            .ends_with(",aloop=loop=-1:size=72000,atrim=end_sample=200000"));
    }

    #[test]
    fn keys_and_fingerprints_change_with_their_inputs() {
        let a = job();
        let mut b = job();
        b.speed = 1.0;
        assert_ne!(a.key(), b.key());
        assert!(
            a.key().starts_with("v2|"),
            "normalized clips from v1 are not reused"
        );
        let mut c = job();
        c.source_size = res(2160, 3840);
        let mut cover = c.clone();
        cover.fit = ImageFit::Cover;
        c.fit = ImageFit::Contain;
        assert_ne!(cover.key(), c.key(), "a different fit is a different size");
        c.fit = ImageFit::Contain;
        let mut d = job();
        d.target = res(1080, 1920);
        assert_ne!(a.key(), d.key());
        assert_eq!(fingerprint_str("abc"), fingerprint_str("abc"));
        assert_ne!(fingerprint_str("abc"), fingerprint_str("abd"));
        assert_eq!(fingerprint_str("").len(), 32);
    }
}
