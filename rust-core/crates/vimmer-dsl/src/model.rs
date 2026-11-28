use serde::{Deserialize, Serialize};

use crate::brand::Brand;
use crate::layer::{Layer, VideoClip};
use crate::look::Look;
use crate::template::SceneTemplate;
use crate::text_layout::{TextLayout, TextPage};
use crate::text_style::TextStyle;

/// Target frame rate for every render.
pub const TARGET_FPS: u32 = 30;
/// Hard ceiling on total timeline length: 10 minutes. The one source of truth for the cap: the
/// editor mirrors it (`remotion-renderer/editor/src/model.ts`, kept equal by a test that reads
/// this file), the prompts are filled from it, and every message states it from here.
pub const MAX_DURATION_MS: u64 = 600_000;
/// `MAX_DURATION_MS` expressed in frames at `TARGET_FPS` (18,000).
pub const MAX_FRAMES: u32 = (MAX_DURATION_MS * TARGET_FPS as u64 / 1000) as u32;
/// `MAX_DURATION_MS` in whole seconds, for messages and prompts (600).
pub const MAX_DURATION_SECS: u64 = MAX_DURATION_MS / 1000;

/// Pixel dimensions of the output video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resolution {
    pub width: u32,
    pub height: u32,
}

/// Camera motion applied to a scene's image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionType {
    #[default]
    Static,
    ZoomIn,
    ZoomOut,
    PanLeft,
    PanRight,
}

/// Maps a voiceover / music asset onto a scene.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioMapping {
    /// Path or URL of the audio asset, relative to the renderer's public dir.
    pub source: String,
    /// Delay from the start of the scene, in milliseconds.
    #[serde(default)]
    pub offset_ms: u64,
}

/// Generate narration for a scene with a local speech engine: its spoken line (台词) when set,
/// else the scene's `text` (see [`Scene::spoken_text`]).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Narration {
    /// Voice name for the speech engine. Empty = pick by language (CJK text gets a Chinese voice).
    #[serde(default)]
    pub voice: Option<String>,
    /// What the narration says when it differs from what is shown. Absent or blank: the scene's
    /// `text` is spoken, as before this field existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

impl Narration {
    /// The spoken line, if set and not blank.
    pub fn spoken_line(&self) -> Option<&str> {
        self.text.as_deref().filter(|t| !t.trim().is_empty())
    }
}

fn default_scale() -> f32 {
    1.0
}

fn default_opacity() -> f32 {
    1.0
}

/// How a scene's keyframes ease between this keyframe and the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Easing {
    Linear,
    EaseIn,
    EaseOut,
    #[default]
    EaseInOut,
    /// Overshoots to about 1.1, then settles at 1.
    BackOut,
    /// Springs past 1 (to about 1.37) and rings out.
    ElasticOut,
    /// Bounces up to 1 like a dropped ball; never above 1.
    BounceOut,
}

impl Easing {
    /// Eased progress for `t` in [0, 1] (clamped). Starts at 0 and ends at 1; `BackOut` and
    /// `ElasticOut` go above 1 on the way. Same curves as `applyEasing` in
    /// `remotion-renderer/src/motion/keyframes.ts`.
    pub fn apply(self, t: f64) -> f64 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Easing::Linear => t,
            Easing::EaseIn => t * t,
            Easing::EaseOut => 1.0 - (1.0 - t) * (1.0 - t),
            Easing::EaseInOut => {
                if t < 0.5 {
                    2.0 * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(2) / 2.0
                }
            }
            Easing::BackOut => {
                const C1: f64 = 1.70158;
                const C3: f64 = C1 + 1.0;
                1.0 + C3 * (t - 1.0).powi(3) + C1 * (t - 1.0).powi(2)
            }
            Easing::ElasticOut => {
                if t == 0.0 || t == 1.0 {
                    t
                } else {
                    let c4 = 2.0 * std::f64::consts::PI / 3.0;
                    2f64.powf(-10.0 * t) * ((t * 10.0 - 0.75) * c4).sin() + 1.0
                }
            }
            Easing::BounceOut => {
                const N1: f64 = 7.5625;
                const D1: f64 = 2.75;
                if t < 1.0 / D1 {
                    N1 * t * t
                } else if t < 2.0 / D1 {
                    let u = t - 1.5 / D1;
                    N1 * u * u + 0.75
                } else if t < 2.5 / D1 {
                    let u = t - 2.25 / D1;
                    N1 * u * u + 0.9375
                } else {
                    let u = t - 2.625 / D1;
                    N1 * u * u + 0.984375
                }
            }
        }
    }
}

/// One animation pose of a scene's image layer. Values between keyframes are interpolated.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Keyframe {
    /// Time from the start of the scene, in milliseconds.
    pub at_ms: u64,
    /// Zoom factor; 1.0 is the unscaled image.
    #[serde(default = "default_scale")]
    pub scale: f32,
    /// Horizontal offset as a percentage of the frame width.
    #[serde(default)]
    pub x: f32,
    /// Vertical offset as a percentage of the frame height.
    #[serde(default)]
    pub y: f32,
    /// Opacity of the image layer, from 0.0 (invisible) to 1.0 (opaque).
    #[serde(default = "default_opacity")]
    pub opacity: f32,
    /// Clockwise rotation in degrees.
    #[serde(default)]
    pub rotation: f32,
    /// Easing of the segment that leaves this keyframe, toward the next one.
    #[serde(default)]
    pub ease: Easing,
}

/// How the incoming scene appears over the held last frame of the previous scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransitionKind {
    Fade,
    SlideLeft,
    SlideRight,
    SlideUp,
    SlideDown,
    ZoomIn,
    WipeLeft,
}

/// Transition into a scene from the previous one. It overlaps the start of this scene:
/// the scene's nominal start and the timeline's total duration do not change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transition {
    pub kind: TransitionKind,
    pub duration_ms: u64,
}

/// A scene length policy (`Scene::duration_mode`, design B.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DurationMode {
    /// The length is `duration_ms`; speech or scene audio longer than that is cut.
    Fixed,
    /// The scene lasts until its speech (synthesized narration, else its own audio) ends, plus
    /// a short pause: `max(duration_ms, speech end + 300 ms, scene floor)`.
    Speech,
    /// The scene lasts as long as its background clip plays (after trim and speed; `stretch`
    /// counts at speed 1): `max(duration_ms, clip length, scene floor)`.
    Clip,
}

impl DurationMode {
    /// `duration_ms` is a minimum, not the length.
    pub fn is_flexible(self) -> bool {
        !matches!(self, DurationMode::Fixed)
    }
}

/// One scene on the timeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scene {
    pub id: String,
    /// Required, except on a template scene, where 0 or absent takes the template's default.
    #[serde(default)]
    pub duration_ms: u64,
    /// How the scene's length is decided (design B.3). Absent: `auto` (a scene that will be
    /// narrated follows its narration, any other keeps `duration_ms`), and never written, so
    /// old files load and save unchanged. With `speech` or `clip`, `duration_ms` is the
    /// minimum length; with `fixed` it is the length.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_mode: Option<DurationMode>,
    #[serde(default)]
    pub text: Option<String>,
    /// Words in `text` to render with the animated accent treatment.
    #[serde(default)]
    pub highlights: Vec<String>,
    /// Outline, box and shadow of `text`. Absent: the brand's `text_style`, else the built-in look
    /// (see [`crate::text_style`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_style: Option<TextStyle>,
    /// Size, position and paging of `text`. Absent: the brand's `text_layout`, else the built-in
    /// layout (92 px, bottom, no paging; see [`crate::text_layout`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_layout: Option<TextLayout>,
    /// The pages `text` is shown in and when each starts. Written by the render into its render
    /// props for paged scenes (see [`crate::text_layout`]); never part of a saved timeline, and
    /// recomputed by every render. Empty: the renderer pages the text itself (editor preview).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub text_pages: Vec<TextPage>,
    /// Path or URL of the background image, relative to the public dir.
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default)]
    pub motion: MotionType,
    /// A video clip as the background, in the image's place (`motion` / `keyframes` move it the
    /// same way). A scene has an `image` or a `video`, not both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<VideoClip>,
    #[serde(default)]
    pub audio: Option<AudioMapping>,
    /// When set and `audio` is empty, the scene's spoken text ([`Scene::spoken_text`]) is
    /// synthesized as narration at render time.
    #[serde(default)]
    pub narration: Option<Narration>,
    /// Transition from the previous scene. Ignored on the first scene (validation rejects it).
    #[serde(default)]
    pub transition_in: Option<Transition>,
    /// Animation of the image layer. When non-empty it replaces `motion`.
    #[serde(default)]
    pub keyframes: Vec<Keyframe>,
    /// Extra graphics in this scene, in list order (see [`crate::layer`] for units and stacking).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<Layer>,
    /// A built-in template (see [`crate::template`]) that is expanded into layers under this
    /// scene's own layers before validation and rendering.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<SceneTemplate>,
    /// Short sounds mixed in at moments of this scene.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sfx: Vec<SoundEffect>,
    /// This scene's color grade and atmosphere overlays, over the timeline's `look` part by part
    /// (see [`crate::look`]). Absent: the timeline's look (none when it has none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<Look>,
    /// This scene's narrator avatar settings, over the timeline's (see [`crate::avatar`]).
    /// Absent: the timeline's (or brand's) avatar, and not written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<crate::avatar::SceneAvatar>,
    /// Render-only: the generated avatar clip this scene shows, set by the scheduler.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar_clip: Option<crate::avatar::AvatarClip>,
    /// `false`: no subtitle cues are derived from this scene's speech (its narration, its
    /// recording, the sound of its video clips), whatever `settings.subtitles.auto` says. Written
    /// by the editor when the user deletes a derived cue of the scene, so it does not come back
    /// (design B.5, C.4 decision 5). Absent (never written otherwise): derived as the setting says.
    /// Cues already in `subtitles` and word timing of hand-written cues are not affected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_subtitles: Option<bool>,
    /// This scene is an instance of the scene master with this id (`components.scenes`, see
    /// [`crate::components`]): its fields and layers are derived from the master, its `values`
    /// and its `overrides`. Absent on an ordinary scene.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub master: Option<String>,
    /// An instance's slot values, by slot id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<serde_json::Map<String, serde_json::Value>>,
    /// What an instance does differently from its master: scene fields, and `layers.<id>`
    /// (a patch, or `null` to leave the layer out).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overrides: Option<serde_json::Value>,
}

impl Scene {
    /// What this scene's narration says: the narration's own spoken line when set, else the
    /// scene's `text`. `None` when the scene has no narration or nothing to say. It ignores
    /// `audio` (a scene with its own audio is not narrated); callers check that themselves.
    pub fn spoken_text(&self) -> Option<&str> {
        let narration = self.narration.as_ref()?;
        narration
            .spoken_line()
            .or_else(|| self.text.as_deref().filter(|t| !t.trim().is_empty()))
    }

    /// Outline, box and shadow of the scene text as drawn: each part the scene's own, else the
    /// brand's (the renderer adds its built-in soft shadow when neither sets a shadow).
    pub fn effective_text_style(&self, brand: Option<&Brand>) -> TextStyle {
        self.text_style
            .clone()
            .unwrap_or_default()
            .or(brand.and_then(|b| b.text_style.as_ref()))
    }

    /// Size, position and paging of the scene text as drawn: each part the scene's own, else the
    /// brand's, else the built-in one.
    pub fn effective_text_layout(&self, brand: Option<&Brand>) -> crate::text_layout::ResolvedTextLayout {
        self.text_layout
            .unwrap_or_default()
            .or(brand.and_then(|b| b.text_layout.as_ref()))
            .resolved()
    }

    /// The pages the scene text is shown in on a `res` frame (one page, the text, without
    /// paging; none without text). Timing is decided at render ([`crate::text_layout::page_starts`]).
    pub fn text_page_texts(&self, brand: Option<&Brand>, res: Resolution) -> Vec<String> {
        let Some(text) = self.text.as_deref() else {
            return Vec::new();
        };
        let layout = self.effective_text_layout(brand);
        crate::text_layout::split_pages(text, layout.paging, layout.font_px(res), res)
    }

    /// Duration in frames at `fps`, rounded to the nearest frame.
    pub fn duration_frames(&self, fps: u32) -> u32 {
        crate::clip_plan::ms_to_frames(self.duration_ms, fps) as u32
    }
}

/// When one word (or CJK character) of a subtitle cue is spoken, in milliseconds from the
/// video start, like the cue itself. Produced by aligning speech recognition to the known text.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct WordTiming {
    /// The word as it appears in the cue, including attached punctuation and trailing space.
    pub text: String,
    pub start_ms: u64,
    pub end_ms: u64,
}

/// A subtitle line on the global timeline, in milliseconds from the video start.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SubtitleCue {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    /// Per-word timing for karaoke-style highlighting. Empty means the line is shown as a whole.
    /// When present, the concatenated word texts are what the renderer shows for this cue.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<WordTiming>,
    /// Present on a cue derived from speech (design B.5): what it was made from. `resolve` keeps
    /// it while [`AutoCue::key`] still matches its inputs and replaces it when they changed. A
    /// cue without it is the user's: never replaced or removed by regeneration. The editor drops
    /// the marker when the user edits the cue. The renderer never reads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto: Option<AutoCue>,
}

/// Where a derived subtitle cue comes from ([`SubtitleCue::auto`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AutoCue {
    pub from: AutoFrom,
    /// The scene whose speech it shows; for the voice-over track, the voice-over clip's id.
    pub scene: String,
    /// Digest of what made it: the speech source's content, its script, where it plays, how lines
    /// are cut (`crate::subtitles_auto::source_key`).
    pub key: String,
}

/// The kind of speech a derived cue shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoFrom {
    /// Synthesized narration, or a recording that is the scene's own audio.
    Narration,
    /// A clip of the voice-over track.
    Voiceover,
    /// The heard sound of a video clip (unscripted: what was recognized).
    Clip,
}

impl SubtitleCue {
    /// A cue without word timing.
    pub fn new(start_ms: u64, end_ms: u64, text: impl Into<String>) -> Self {
        Self {
            start_ms,
            end_ms,
            text: text.into(),
            words: Vec::new(),
            auto: None,
        }
    }
}

fn default_music_volume() -> f32 {
    0.3
}

fn default_true() -> bool {
    true
}

fn default_duck_depth_db() -> f32 {
    -12.0
}

fn default_duck_attack_ms() -> u64 {
    200
}

fn default_duck_release_ms() -> u64 {
    400
}

/// Lowers the background music while a scene's audio (narration or `scene.audio`) plays.
/// On by default: a timeline without a `duck` block gets these defaults.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Duck {
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Gain change while ducked, in dB relative to the music's own volume (0 = no change).
    #[serde(default = "default_duck_depth_db")]
    pub depth_db: f32,
    /// How long the music takes to go down. It is fully down when the speech starts.
    #[serde(default = "default_duck_attack_ms")]
    pub attack_ms: u64,
    /// How long the music takes to come back up after the speech ends.
    #[serde(default = "default_duck_release_ms")]
    pub release_ms: u64,
}

impl Default for Duck {
    fn default() -> Self {
        Self {
            enabled: true,
            depth_db: default_duck_depth_db(),
            attack_ms: default_duck_attack_ms(),
            release_ms: default_duck_release_ms(),
        }
    }
}

impl Duck {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Background music for the whole video. Loops until the timeline ends, with optional fades.
/// Exactly one of `source` (a file) and `pick` (a track chosen from the music library by mood,
/// see [`crate::library`]) is given; the render turns a `pick` into a `source` first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Music {
    /// Path relative to the renderer's public dir.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Choose a track from the music library instead of naming a file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pick: Option<MusicPick>,
    /// Linear gain from 0.0 (silent) to 1.0 (full level).
    #[serde(default = "default_music_volume")]
    pub volume: f32,
    #[serde(default)]
    pub fade_in_ms: u64,
    #[serde(default)]
    pub fade_out_ms: u64,
    /// Ducking under scene audio. Omitted = on with the defaults (and not written back out).
    #[serde(default, skip_serializing_if = "Duck::is_default")]
    pub duck: Duck,
    /// The music's beat grid, given by hand. Absent: detected from the file when beat sync needs it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beats: Option<BeatGrid>,
    /// Snap scene cuts to the music's beats. Absent: cuts stay where the durations put them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beat_sync: Option<BeatSync>,
}

/// A hand-written beat grid for music whose beats detection gets wrong: a beat every
/// `60000 / bpm` ms, the first at `offset_ms` from the start of the file. When the music loops,
/// the grid starts again with the file.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BeatGrid {
    pub bpm: f32,
    #[serde(default)]
    pub offset_ms: u64,
}

/// Which way a cut may move to reach a beat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapMode {
    /// The closest beat, earlier or later.
    #[default]
    Nearest,
    /// Only a beat at or after the cut: no scene ends sooner than written.
    Later,
}

fn default_every() -> u32 {
    1
}

fn default_max_shift_ms() -> u64 {
    250
}

/// Moves scene cuts onto beats of the music after narration has fixed the scene lengths.
/// A cut moves at most `max_shift_ms`, and never so far that a scene gets shorter than its
/// narration, clip, layers or sound effects need; a cut that cannot reach a beat stays put.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BeatSync {
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Beats per step: 1 = any beat, 2 = every other beat, 4 = bar starts (from the downbeat).
    #[serde(default = "default_every")]
    pub every: u32,
    #[serde(default = "default_max_shift_ms")]
    pub max_shift_ms: u64,
    #[serde(default)]
    pub mode: SnapMode,
}

impl Default for BeatSync {
    fn default() -> Self {
        Self {
            enabled: true,
            every: default_every(),
            max_shift_ms: default_max_shift_ms(),
            mode: SnapMode::Nearest,
        }
    }
}

/// Which library track to use: one whose `moods` include `mood`, the closest to `energy` (0 calm
/// .. 1 intense) when given, never one of `exclude` (track ids). Among equally good tracks the
/// choice depends on the timeline (see [`crate::library::pick_seed`]), so different videos with
/// the same mood get different tracks, and the same video always gets the same one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MusicPick {
    pub mood: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub energy: Option<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<String>,
}

impl Music {
    /// The music file (relative to the public dir); empty while the music is still a `pick`.
    pub fn source_path(&self) -> &str {
        self.source.as_deref().unwrap_or("")
    }

    /// The beat sync settings when beat sync is on.
    pub fn beat_sync_on(&self) -> Option<&BeatSync> {
        self.beat_sync.as_ref().filter(|b| b.enabled)
    }
}

/// When a layer's sound effect plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerEvent {
    /// When the layer appears (its `start_ms`).
    Enter,
    /// When it starts to leave: the start of its exit animation, or its `end_ms` without one.
    Exit,
}

/// Plays a sound effect when a layer enters or exits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SfxTrigger {
    pub layer: String,
    pub event: LayerEvent,
}

fn default_sfx_volume() -> f32 {
    0.8
}

/// A short sound mixed into the soundtrack at one moment of its scene: at `at_ms` from the scene
/// start, or when a layer enters or exits (`on`). Exactly one of the two is given. It plays to
/// its end, past the end of the scene if it is long.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SoundEffect {
    /// Audio file relative to the public dir (e.g. `assets/sfx/whoosh.wav`).
    pub src: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<SfxTrigger>,
    /// Linear gain 0..1.
    #[serde(default = "default_sfx_volume")]
    pub volume: f32,
    /// Lower the music under this effect the way narration does (off: the effect plays over it).
    #[serde(default)]
    pub duck_music: bool,
}

impl SoundEffect {
    /// The frame of `scene` (from its start) the effect plays on, computed the way the renderer
    /// times layers (`layerFrames` and the exit animation in `motion/layers.ts`): an enter on the
    /// layer's first frame, an exit on the first frame of its exit animation (or on its end frame).
    /// Never later than the scene's last frame: a time just before the scene end that rounds onto
    /// the cut still plays in its scene.
    pub fn frame_in(&self, scene: &Scene, fps: u32) -> Option<u64> {
        let frames = |ms: u64| crate::clip_plan::ms_to_frames(ms, fps);
        let scene_frames = u64::from(scene.duration_frames(fps));
        let frame = if let Some(at) = self.at_ms {
            frames(at)
        } else {
            let on = self.on.as_ref()?;
            let layer = scene.layers.iter().find(|l| l.id == on.layer)?;
            let start = frames(layer.start_ms);
            match on.event {
                LayerEvent::Enter => start,
                LayerEvent::Exit => {
                    let end = layer
                        .end_ms
                        .map_or(scene_frames, |e| frames(e).min(scene_frames));
                    match &layer.exit {
                        Some(exit) => end
                            .saturating_sub(frames(exit.duration_ms).max(1))
                            .max(start),
                        None => end,
                    }
                }
            }
        };
        Some(frame.min(scene_frames.saturating_sub(1)))
    }

    /// When the effect plays, in ms from the start of `scene`. `None` when its layer does not
    /// exist (validation reports that).
    pub fn time_in(&self, scene: &Scene) -> Option<u64> {
        if let Some(at) = self.at_ms {
            return Some(at);
        }
        let on = self.on.as_ref()?;
        let layer = scene.layers.iter().find(|l| l.id == on.layer)?;
        Some(match on.event {
            LayerEvent::Enter => layer.start_ms,
            LayerEvent::Exit => {
                let end = layer.end_ms_in(scene.duration_ms);
                match &layer.exit {
                    Some(exit) => end.saturating_sub(exit.duration_ms).max(layer.start_ms),
                    None => end,
                }
            }
        })
    }
}

/// Where the subtitle box sits, for every cue. Absent from the timeline: where the renderer has
/// always put it (centered, its bottom edge 4 % of the frame *width* above the frame bottom), so
/// timelines without it render exactly as before.
///
/// The box keeps its size rules (at most 86 % of the frame width, one font size for all cues);
/// only its anchor moves. Mirrored by `remotion-renderer/src/components/Subtitles.tsx` and the
/// subtitle band in `vimmer-check/src/layout.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SubtitleBox {
    /// Center of the box, as a fraction of the frame width (0..1).
    pub x: f64,
    /// Bottom edge of the box, as a fraction of the frame height (0..1). The box grows upward.
    pub y: f64,
}

impl SubtitleBox {
    /// Bottom padding of the default box, as a fraction of the frame width (CSS `paddingBottom: 4%`).
    pub const DEFAULT_BOTTOM_FRAC_OF_WIDTH: f64 = 0.04;

    /// The box the renderer uses when the timeline has none.
    pub fn default_for(res: Resolution) -> Self {
        Self {
            x: 0.5,
            y: 1.0
                - Self::DEFAULT_BOTTOM_FRAC_OF_WIDTH * f64::from(res.width) / f64::from(res.height),
        }
    }

    /// Validation problems, worded for `subtitle_box: ...`.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !(self.x.is_finite() && (0.0..=1.0).contains(&self.x)) {
            out.push(format!(
                "x {} must be between 0 and 1 (fraction of the frame width)",
                self.x
            ));
        }
        if !(self.y.is_finite() && self.y > 0.0 && self.y <= 1.0) {
            out.push(format!(
                "y {} must be above 0 and at most 1 (bottom edge, fraction of the frame height)",
                self.y
            ));
        }
        out
    }
}

/// Root document: the full timeline handed from the Rust core to Remotion.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoTimeline {
    pub fps: u32,
    pub resolution: Resolution,
    pub scenes: Vec<Scene>,
    /// Global subtitle track. Independent of scenes, so cues can span scene boundaries.
    #[serde(default)]
    pub subtitles: Vec<SubtitleCue>,
    /// Background music across the whole timeline.
    #[serde(default)]
    pub music: Option<Music>,
    /// Colors, fonts and logo shared by every scene (see [`crate::brand`]). Absent: the
    /// built-in look.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brand: Option<Brand>,
    /// Where the subtitles sit (see [`SubtitleBox`]). Absent: the built-in place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle_box: Option<SubtitleBox>,
    /// Default color grade and atmosphere overlays of every scene (see [`crate::look`]).
    /// Absent: no grade, no overlays, exactly as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<Look>,
    /// The voice-over track (旁白音轨, see [`crate::voiceover`]). Empty: none, and not written.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub voiceover: Vec<crate::voiceover::VoiceoverClip>,
    /// The narrator avatar of this video (see [`crate::avatar`]); replaces the brand's.
    /// Absent: the brand's, else none, and not written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<crate::avatar::Avatar>,
    /// Render settings that change the video: narration engine and default voices, generated
    /// subtitles (see [`crate::settings`], design B.4). Absent: the environment and the built-in
    /// defaults decide, exactly as before, and not written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<crate::settings::Settings>,
    /// Shared layers and scene masters (see [`crate::components`]). The scenes are saved with
    /// everything derived from them written out, and derived again before any use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub components: Option<serde_json::Value>,
}

impl VideoTimeline {
    /// The look scene `index` is drawn with (its own over the timeline default).
    pub fn scene_look(&self, index: usize) -> crate::look::EffectiveLook {
        Look::effective(
            self.look.as_ref(),
            self.scenes.get(index).and_then(|s| s.look.as_ref()),
        )
    }

    /// The default narrator avatar: the timeline's, else the brand's.
    pub fn default_avatar(&self) -> Option<&crate::avatar::Avatar> {
        self.avatar
            .as_ref()
            .or_else(|| self.brand.as_ref().and_then(|b| b.avatar.as_ref()))
    }

    /// The avatar scene `index` shows (settings only; whether it speaks is decided later).
    pub fn scene_avatar(&self, index: usize) -> Option<crate::avatar::ResolvedAvatar> {
        crate::avatar::resolve(
            self.default_avatar(),
            self.scenes.get(index).and_then(|s| s.avatar.as_ref()),
        )
    }

    /// The subtitle box in use: `subtitle_box`, or the built-in place.
    pub fn subtitle_box_or_default(&self) -> SubtitleBox {
        self.subtitle_box
            .unwrap_or_else(|| SubtitleBox::default_for(self.resolution))
    }

    /// Sum of all scene durations, in milliseconds.
    pub fn total_duration_ms(&self) -> u64 {
        self.scenes.iter().map(|s| s.duration_ms).sum()
    }

    /// Total frames across scenes at the timeline's fps.
    pub fn total_frames(&self) -> u32 {
        self.scenes
            .iter()
            .map(|s| s.duration_frames(self.fps))
            .sum()
    }

    /// Start frame of each scene, in order. Useful for `<Sequence from>`.
    pub fn scene_start_frames(&self) -> Vec<u32> {
        let mut acc = 0;
        self.scenes
            .iter()
            .map(|s| {
                let start = acc;
                acc += s.duration_frames(self.fps);
                start
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn narrated(text: Option<&str>, line: Option<&str>) -> Scene {
        let mut json = serde_json::json!({"id": "a", "duration_ms": 1000, "narration": {}});
        if let Some(t) = text {
            json["text"] = t.into();
        }
        if let Some(l) = line {
            json["narration"]["text"] = l.into();
        }
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn spoken_text_is_the_spoken_line_else_the_scene_text() {
        assert_eq!(narrated(Some("Shown"), None).spoken_text(), Some("Shown"));
        assert_eq!(narrated(Some("Shown"), Some("Said")).spoken_text(), Some("Said"));
        assert_eq!(narrated(None, Some("Said")).spoken_text(), Some("Said"));
        // A blank spoken line falls back to the scene text.
        assert_eq!(narrated(Some("Shown"), Some("  ")).spoken_text(), Some("Shown"));
        assert_eq!(narrated(None, Some("")).spoken_text(), None);
        assert_eq!(narrated(Some(" "), None).spoken_text(), None);
        let mut silent = narrated(Some("Shown"), Some("Said"));
        silent.narration = None;
        assert_eq!(silent.spoken_text(), None, "no narration, nothing spoken");
    }

    #[test]
    fn narration_without_a_spoken_line_round_trips_as_before() {
        for json in [r#"{"voice":null}"#, r#"{"voice":"Tingting"}"#] {
            let n: Narration = serde_json::from_str(json).unwrap();
            assert_eq!(n.text, None);
            assert_eq!(serde_json::to_string(&n).unwrap(), json);
        }
        let n: Narration = serde_json::from_str(r#"{"voice":null,"text":"Hi"}"#).unwrap();
        assert_eq!(n.text.as_deref(), Some("Hi"));
        assert_eq!(serde_json::to_string(&n).unwrap(), r#"{"voice":null,"text":"Hi"}"#);
    }

    #[test]
    fn scene_without_new_fields_gets_defaults() {
        let json = r#"{"id":"a","duration_ms":1000,"text":"hi"}"#;
        let scene: Scene = serde_json::from_str(json).unwrap();
        assert_eq!(scene.transition_in, None);
        assert!(scene.keyframes.is_empty());
        assert_eq!(scene.motion, MotionType::Static);
    }

    #[test]
    fn keyframe_fields_default_to_identity_pose() {
        let kf: Keyframe = serde_json::from_str(r#"{"at_ms":500}"#).unwrap();
        assert_eq!(
            kf,
            Keyframe {
                at_ms: 500,
                scale: 1.0,
                x: 0.0,
                y: 0.0,
                opacity: 1.0,
                rotation: 0.0,
                ease: Easing::EaseInOut,
            }
        );
    }

    #[test]
    fn easing_curves_start_at_0_end_at_1_and_overshoot_where_expected() {
        let all = [
            Easing::Linear,
            Easing::EaseIn,
            Easing::EaseOut,
            Easing::EaseInOut,
            Easing::BackOut,
            Easing::ElasticOut,
            Easing::BounceOut,
        ];
        for e in all {
            assert!(e.apply(0.0).abs() < 1e-9, "{e:?} at 0");
            assert!((e.apply(1.0) - 1.0).abs() < 1e-9, "{e:?} at 1");
            assert_eq!(e.apply(-1.0), e.apply(0.0), "{e:?} clamps");
            assert_eq!(e.apply(2.0), e.apply(1.0), "{e:?} clamps");
        }
        let peak = |e: Easing| {
            (0..=1000)
                .map(|i| e.apply(f64::from(i) / 1000.0))
                .fold(f64::MIN, f64::max)
        };
        let back = peak(Easing::BackOut);
        assert!(back > 1.09 && back < 1.11, "back_out peak {back}");
        let elastic = peak(Easing::ElasticOut);
        assert!(elastic > 1.3 && elastic < 1.4, "elastic_out peak {elastic}");
        assert!(peak(Easing::BounceOut) <= 1.0 + 1e-9);
        // bounce_out touches 1 at each bounce and dips between them.
        assert!((Easing::BounceOut.apply(1.0 / 2.75) - 1.0).abs() < 1e-9);
        assert!(Easing::BounceOut.apply(1.5 / 2.75) < 0.76);
        let kf: Keyframe = serde_json::from_str(r#"{"at_ms":0,"ease":"elastic_out"}"#).unwrap();
        assert_eq!(kf.ease, Easing::ElasticOut);
    }

    #[test]
    fn easing_and_transition_kinds_use_snake_case() {
        let kf: Keyframe = serde_json::from_str(r#"{"at_ms":0,"ease":"ease_in_out"}"#).unwrap();
        assert_eq!(kf.ease, Easing::EaseInOut);
        let t: Transition =
            serde_json::from_str(r#"{"kind":"wipe_left","duration_ms":400}"#).unwrap();
        assert_eq!(t.kind, TransitionKind::WipeLeft);
    }

    #[test]
    fn cue_words_default_to_empty_and_are_not_written_when_empty() {
        let cue: SubtitleCue =
            serde_json::from_str(r#"{"start_ms":0,"end_ms":1000,"text":"hi"}"#).unwrap();
        assert!(cue.words.is_empty());
        let json = serde_json::to_string(&cue).unwrap();
        assert_eq!(json, r#"{"start_ms":0,"end_ms":1000,"text":"hi"}"#);
    }

    #[test]
    fn cue_words_round_trip() {
        let json = r#"{"start_ms":0,"end_ms":1000,"text":"hi you","words":[{"text":"hi ","start_ms":0,"end_ms":400},{"text":"you","start_ms":400,"end_ms":900}]}"#;
        let cue: SubtitleCue = serde_json::from_str(json).unwrap();
        assert_eq!(cue.words.len(), 2);
        assert_eq!(cue.words[1].start_ms, 400);
        assert_eq!(serde_json::to_string(&cue).unwrap(), json);
    }

    #[test]
    fn music_without_duck_ducks_with_defaults_and_writes_no_duck_key() {
        let json = r#"{"source":"m.mp3","volume":0.3,"fade_in_ms":0,"fade_out_ms":0}"#;
        let music: Music = serde_json::from_str(json).unwrap();
        assert_eq!(
            music.duck,
            Duck {
                enabled: true,
                depth_db: -12.0,
                attack_ms: 200,
                release_ms: 400
            }
        );
        assert_eq!(serde_json::to_string(&music).unwrap(), json);
    }

    #[test]
    fn music_pick_round_trips_without_a_source_key() {
        let json =
            r#"{"pick":{"mood":"calm","energy":0.3},"volume":0.3,"fade_in_ms":0,"fade_out_ms":0}"#;
        let music: Music = serde_json::from_str(json).unwrap();
        assert_eq!(music.source, None);
        assert_eq!(music.pick.as_ref().unwrap().mood, "calm");
        assert!(music.pick.as_ref().unwrap().exclude.is_empty());
        assert_eq!(serde_json::to_string(&music).unwrap(), json);
    }

    #[test]
    fn timelines_with_music_files_serialize_as_before() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../fixtures");
        // Exactly what the DSL wrote before `source` became optional.
        for (name, expected) in [
            (
                "music-ducking.json",
                r#"{"source":"assets/pad-loop.m4a","volume":0.6,"fade_in_ms":500,"fade_out_ms":1000}"#,
            ),
            (
                "beats-sfx-demo.json",
                r#"{"source":"assets/music/beat-120bpm.m4a","volume":0.5,"fade_in_ms":0,"fade_out_ms":800,"beat_sync":{"enabled":true,"every":1,"max_shift_ms":250,"mode":"nearest"}}"#,
            ),
        ] {
            let raw = std::fs::read_to_string(format!("{dir}/{name}")).unwrap();
            let t: VideoTimeline = serde_json::from_str(&raw).unwrap();
            assert_eq!(serde_json::to_string(&t.music).unwrap(), expected, "{name}");
        }
    }

    #[test]
    fn partial_duck_block_fills_in_defaults_and_round_trips() {
        let music: Music =
            serde_json::from_str(r#"{"source":"m.mp3","duck":{"enabled":false}}"#).unwrap();
        assert!(!music.duck.enabled);
        assert_eq!(music.duck.depth_db, -12.0);
        let music: Music =
            serde_json::from_str(r#"{"source":"m.mp3","duck":{"depth_db":-6,"release_ms":800}}"#)
                .unwrap();
        assert!(music.duck.enabled);
        assert_eq!(music.duck.depth_db, -6.0);
        assert_eq!(music.duck.attack_ms, 200);
        assert_eq!(music.duck.release_ms, 800);
        let back: Music = serde_json::from_str(&serde_json::to_string(&music).unwrap()).unwrap();
        assert_eq!(back, music);
    }

    #[test]
    fn timelines_without_layers_write_no_layers_key() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../fixtures");
        for name in ["sample-timeline.json", "motion-demo.json"] {
            let raw = std::fs::read_to_string(format!("{dir}/{name}")).unwrap();
            let t: VideoTimeline = serde_json::from_str(&raw).unwrap();
            assert!(t.scenes.iter().all(|s| s.layers.is_empty()));
            assert!(!serde_json::to_string(&t).unwrap().contains("\"layers\""));
        }
    }

    #[test]
    fn timelines_without_video_write_no_video_key() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../fixtures");
        for name in [
            "sample-timeline.json",
            "layers-demo.json",
            "anim-layers-demo.json",
        ] {
            let raw = std::fs::read_to_string(format!("{dir}/{name}")).unwrap();
            let t: VideoTimeline = serde_json::from_str(&raw).unwrap();
            assert!(t.scenes.iter().all(|s| s.video.is_none()));
            assert!(!serde_json::to_string(&t).unwrap().contains("\"video\""));
        }
        let s: Scene = serde_json::from_str(
            r#"{"id":"a","duration_ms":1000,"video":{"src":"assets/clips/a.mp4","speed":2}}"#,
        )
        .unwrap();
        assert_eq!(s.video.as_ref().unwrap().speed, 2.0);
    }

    #[test]
    fn timelines_without_beats_or_sfx_write_no_new_keys() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../fixtures");
        for name in [
            "sample-timeline.json",
            "music-ducking.json",
            "video-clips-demo.json",
            "brand-templates-demo.json",
        ] {
            let raw = std::fs::read_to_string(format!("{dir}/{name}")).unwrap();
            let t: VideoTimeline = serde_json::from_str(&raw).unwrap();
            let out = serde_json::to_string(&t).unwrap();
            for key in ["\"sfx\"", "\"beats\"", "\"beat_sync\""] {
                assert!(!out.contains(key), "{name}: {key}");
            }
        }
        let raw = std::fs::read_to_string(format!("{dir}/beats-sfx-demo.json")).unwrap();
        let t: VideoTimeline = serde_json::from_str(&raw).unwrap();
        let back: VideoTimeline =
            serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
        assert_eq!(back, t);
        assert_eq!(t.scenes.iter().map(|s| s.sfx.len()).sum::<usize>(), 9);
    }

    #[test]
    fn every_fixture_round_trips_and_old_ones_write_no_look_key() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../fixtures");
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            if !name.ends_with(".json") || name.starts_with("brand.") {
                continue;
            }
            let raw = std::fs::read_to_string(&path).unwrap();
            let t: VideoTimeline = serde_json::from_str(&raw).unwrap();
            let out = serde_json::to_string(&t).unwrap();
            let back: VideoTimeline = serde_json::from_str(&out).unwrap();
            assert_eq!(back, t, "{name}");
            if !raw.contains("\"look\"") {
                assert!(!out.contains("\"look\""), "{name}");
                // Same JSON value as the pre-look serializer wrote: a parse of the old file
                // re-serialized equals a parse with `look` removed (there is nothing to remove).
                let v: serde_json::Value = serde_json::from_str(&out).unwrap();
                assert!(v.get("look").is_none());
            }
        }
    }

    #[test]
    fn old_fixtures_write_no_text_layout_or_pages_and_round_trip_byte_identical() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../fixtures");
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            if !name.ends_with(".json") || name.starts_with("brand.") {
                continue;
            }
            let raw = std::fs::read_to_string(&path).unwrap();
            let t: VideoTimeline = serde_json::from_str(&raw).unwrap();
            let out = serde_json::to_string(&t).unwrap();
            assert!(!out.contains("\"text_pages\""), "{name}");
            if !raw.contains("\"text_layout\"") {
                assert!(!out.contains("\"text_layout\""), "{name}");
                // Serializing again gives the same bytes: nothing new is written.
                let again: VideoTimeline = serde_json::from_str(&out).unwrap();
                assert_eq!(serde_json::to_string(&again).unwrap(), out, "{name}");
            }
        }
        // Absent layout: the old look, whatever the brand sets elsewhere.
        let s: Scene = serde_json::from_str(r#"{"id":"a","duration_ms":1000,"text":"One. Two."}"#).unwrap();
        let l = s.effective_text_layout(None);
        assert_eq!((l.size, l.paging), (92.0, crate::text_layout::Paging::Off));
        let res = Resolution { width: 1920, height: 1080 };
        assert_eq!(s.text_page_texts(None, res), vec!["One. Two.".to_string()]);
    }

    #[test]
    fn old_fixtures_write_no_avatar_and_avatar_round_trips() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../fixtures");
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            if !name.ends_with(".json") || name.starts_with("brand.") {
                continue;
            }
            let raw = std::fs::read_to_string(&path).unwrap();
            let t: VideoTimeline = serde_json::from_str(&raw).unwrap();
            let out = serde_json::to_string(&t).unwrap();
            assert!(!out.contains("\"avatar"), "{name}");
            assert_eq!(t.scene_avatar(0), None, "{name}");
        }
        let raw = r##"{"fps":30,"resolution":{"width":1920,"height":1080},"scenes":[{"id":"a","duration_ms":1000,"text":"Hi","avatar":{"enabled":false}},{"id":"b","duration_ms":1000,"text":"Yo","avatar":{"photo":"b.png","corner":"top_left"}}],"subtitles":[],"music":null,"brand":{"avatar":{"photo":"brand.png"}},"avatar":{"photo":"me.jpg","size":0.25,"shape":"rounded","border":{"color":"#FF0000"}}}"##;
        let t: VideoTimeline = serde_json::from_str(raw).unwrap();
        let out = serde_json::to_string(&t).unwrap();
        let again: VideoTimeline = serde_json::from_str(&out).unwrap();
        assert_eq!(again, t);
        assert!(out.contains(r##""avatar":{"photo":"me.jpg","size":0.25,"shape":"rounded","border":{"color":"#FF0000"}}"##), "{out}");
        assert_eq!(t.scene_avatar(0), None);
        let b = t.scene_avatar(1).unwrap();
        assert_eq!((b.photo.as_str(), b.corner, b.size), ("b.png", crate::brand::Corner::TopLeft, 0.25));
        assert_eq!(b.border_width, crate::avatar::DEFAULT_BORDER_WIDTH);
        // Without a timeline avatar the brand's is the default.
        let mut t2 = t.clone();
        t2.avatar = None;
        assert_eq!(t2.default_avatar().unwrap().photo, "brand.png");
    }

    #[test]
    fn unknown_transition_kind_is_a_parse_error() {
        let err = serde_json::from_str::<Transition>(r#"{"kind":"spin","duration_ms":400}"#);
        assert!(err.is_err());
    }
}
