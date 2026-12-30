<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="brand/vimmer-logo/png/lockup-horizontal-white-1200.png">
    <img src="brand/vimmer-logo/png/lockup-horizontal-color-1200.png" alt="Vimmer" width="360">
  </picture>
</p>

# Vimmer — text-to-video generation

Self-hosted, modular pipeline that turns a JSON scene description into a
1080p / 30 fps video of up to 10 minutes.

```
repo_vimmer/
├── fixtures/                 # Shared JSON contract fixtures (Rust tests + Remotion props)
│   ├── sample-timeline.json  # 15-second single-scene baseline
│   └── motion-demo.json      # 3 scenes: a slide transition and keyframes
├── rust-core/                # Cargo workspace: orchestration + DSL
│   ├── crates/vimmer-dsl/    # serde model, validation, frame math
│   └── crates/vimmer-storyboard/  # storyboard JSON → timeline; `vimmer generate` (Claude)
└── remotion-renderer/        # Node/TS Remotion project: frame-based composition
    ├── public/assets/        # Images/audio referenced by the timeline (relative paths)
    └── src/                  # Root, Timeline composition, Ken Burns + text components
```

## Contract

`fixtures/sample-timeline.json` is the single source of truth for the DSL. The
Rust `VideoTimeline` / `Scene` structs and the TypeScript types in
`remotion-renderer/src/types/timeline.ts` must both match it.

- `fps` must be `30`; `resolution` must be `1920x1080` or `1080x1920`.
- Total duration is capped at 600 000 ms (10 minutes, 18 000 frames).
- Each scene needs `text`, `image` or at least one layer; `motion` is one of `static`, `zoom_in`,
  `zoom_out`, `pan_left`, `pan_right`.
- Asset paths are relative to `remotion-renderer/public/`.

### Narration and spoken lines (`narration`, `narration.text`)

`"narration": {"voice": null}` on a scene (with no `audio`) has its speech synthesized at render
time (see [Narration](#narration-local-tts)). By default it speaks the scene's `text`. Give the
narration its own `text` — the **spoken line** (台词) — and it says that instead, while the screen
still shows the scene `text`:

```json
{ "id": "intro", "duration_ms": 3000, "text": "钟楼", "image": "assets/sample.jpeg",
  "narration": { "voice": "Tingting", "text": "这是西安的钟楼，古城的中心。" } }
```

- Absent or blank `narration.text`: the scene `text` is spoken, exactly as before (same voice,
  same cache file, same render). A scene can also say its line with `text` `null`; it then needs
  an image, a video or a layer like any scene without text.
- `narration.text` present but blank, on a scene with no `text` (and no `audio`), is a validation
  error: there is nothing to speak. A narrated scene with neither (no `narration.text` at all)
  stays valid and silent, as it always was.
- Everything that follows the narration uses the spoken line: the scene is stretched to fit it,
  the TTS cache is keyed by it, word-by-word timing and `--auto-subtitles` cues use its words, and
  `--auto-subtitles on` subtitles it unless the spoken line is already on screen as text.
  `vimmer check` sizes `narration.too_long` by it and, because viewers now read the on-screen text
  themselves, checks `text.reading_speed` for that scene (over the scene as long as the line makes it).
- In the editor: **台词 Spoken line** under the scene text (shown while narration is on). Empty
  means "read the text"; clearing it removes the field. The editing assistant can set or remove
  it ("台词改成…"), and a storyboard scene may carry `spoken` (see Storyboard).
- `fixtures/spoken-lines-demo.json` shows all three cases.

#### Listening before a render (试听)

Narration is normally synthesized only when rendering; the editor can make it earlier, with the
render's own code, engine choice and TTS cache (`public/generated/tts/`, same file names), so a
clip heard in the editor is reused by the render without synthesizing it again (and the other way
round). Nothing is written to the timeline.

- **▶ 试听 Listen** (scene inspector, under Voice): synthesizes this scene's spoken line (else its
  text) with its voice and the engine chosen in the render panel (else the render's default), plays
  it, and shows the speech against the scene: "念完需 4.2 秒，本场景 3.0 秒，渲染时会自动拉长到 4.5 秒".
  Switching scenes stops it. Editing the text, spoken line or voice makes a new clip on the next listen.
- **🔊 试听全部 Listen to all** (under the preview): synthesizes every narrated scene, then the
  preview plays with the narration, each clip at its scene's start and each scene as long as the
  render will make it (speech + 300 ms when longer); the bar names the scenes that will be stretched.
  The playhead and the timeline below stay in the saved timeline's time. Scenes edited since are
  silent in that preview until listened to again. **关闭旁白** returns to the plain preview.
- Kokoro needed but not installed: like the render, an error that says how to install it (no
  switch to `say`). Scenes that name a `say` voice need no Kokoro.
- At most two syntheses run at once (desktop app and dev server alike); more wait.
- Desktop app: the `listen_narration` command. Browser dev editor: `POST /__vimmer/tts` (local
  requests only) runs the CLI, which must be built (`cargo build -p vimmer-cli`, or `VIMMER_BIN`):

```bash
# The same thing from the command line (clips + lengths as JSON; --scene to pick scenes)
vimmer tts fixtures/spoken-lines-demo.json --json --public-dir remotion-renderer/public
```

### Transitions (`transition_in`)

Optional per scene: `{ "kind": ..., "duration_ms": ... }`, where `kind` is `fade`,
`slide_left`, `slide_right`, `slide_up`, `slide_down`, `zoom_in` or `wipe_left`.

Overlap rule: the transition overlaps the **start of the incoming scene**. The scene
still starts at its nominal time, and the previous scene keeps its nominal end, so the
total duration and every scene's start are unchanged. For the first `duration_ms` of
the incoming scene, the previous scene's last frame is held underneath and the incoming
scene plays over it (fades in, slides in, zooms in, or is revealed by a wipe). The
transition does not change any timing.

- A transition on the first scene, a zero-length transition, and one longer than its
  scene are all rejected.
- The chunk planner never splits a scene that has a transition from the one before it,
  so the held frame is always rendered in the same chunk.
- The held frame is really the previous scene's last frame even when the video (or a
  render chunk) ends soon after the transition. Earlier, the renderer held an earlier frame
  in that case: a jump at the start of the transition in chunked renders, and in full
  renders whose last scenes are shorter than the held one (`remotion-renderer/src/motion/hold.ts`).
  `fixtures/chunk-transitions-demo.json` puts a `slide_left`, `zoom_in`, `wipe_left` and
  `slide_up` right before each chunk end at `--chunk-ms 3000`.

### Keyframes (`keyframes`)

Optional per scene: a list of `{ at_ms, scale?, x?, y?, opacity?, rotation?, ease? }`
that animates the image layer. Defaults: `scale` 1, `x` and `y` 0 (percent of the frame),
`opacity` 1, `rotation` 0 (degrees, clockwise), `ease` `ease_in_out`.

- Keyframes must be sorted by `at_ms`, with no duplicates, and each `at_ms` must be within
  the scene (`0..=duration_ms`). `scale` must be above 0, and `opacity` must be between 0 and 1.
- A non-empty list replaces `motion`.
- Before the first keyframe, its values hold; after the last, its values hold.
- Between two keyframes, values interpolate with the earlier keyframe's `ease`:
  `linear`, `ease_in` (t²), `ease_out` (1−(1−t)²) or `ease_in_out` (quadratic), or a springy
  one: `back_out` (overshoots to about 1.1, then settles), `elastic_out` (springs to about 1.37
  and rings out) or `bounce_out` (bounces up to 1, never past it). Every curve starts at 0 and
  ends at 1; a springy value between keyframes can go past the next keyframe's value (opacity
  is clamped). The same easings work for layer keyframes, layer `enter`/`exit` (`ease`) and the
  counter, bar chart and progress ring. Rust `Easing::apply` and TS `applyEasing` are the same
  curves, unit-tested in both.
- `opacity` applies to the whole image layer, so fading it to 0 shows the background.

`fixtures/motion-demo.json` shows both: three scenes, one slide transition, and
keyframes. Its scene 2 is a transition, and scenes 1 and 2 share a chunk with
`--chunk-ms 3000`.

### Layers (`layers`)

Optional per scene: an ordered list of graphics drawn over (or under) the scene's text, each
with its own box, timing and animation. Kinds: `image`, `text`, `shape`, `icon`,
`lower_third`, `counter`, `bar_chart` and `progress_ring`. A scene
without `layers` renders exactly as before (the key is not even written back out).

```json
{ "id": "logo", "kind": "icon", "src": "assets/icons/star.svg", "color": "#facc15",
  "x": 0.85, "y": 0.2, "width": 0.09, "height": 0.16, "anchor": "center", "z": 1,
  "start_ms": 300, "end_ms": 3000,
  "enter": { "kind": "pop", "duration_ms": 400 }, "exit": { "kind": "fade" },
  "keyframes": [{ "at_ms": 0, "rotation": -15 }, { "at_ms": 3000, "rotation": 20 }] }
```

Common fields (every kind):

| field | default | meaning |
|---|---|---|
| `id` | required | unique within the scene; letters, digits, `-`, `_` |
| `kind` | required | `image`, `text`, `shape`, `icon`, `lower_third`, `counter`, `bar_chart`, `progress_ring` |
| `x`, `y` | required | position as fractions of the frame width / height (origin top-left); -1..2 |
| `width` | required | fraction of the frame width, above 0, at most 4 |
| `height` | required except text, lower_third, counter | fraction of the frame height; a text layer without it is as tall as its text, with it the text is centered vertically in the box |
| `anchor` | `top_left` | which point of the box `x`/`y` place: `top_left` or `center` |
| `z` | `0` | stacking (below) |
| `start_ms`, `end_ms` | whole scene | from the scene start; `start_ms < end_ms <= duration_ms` |
| `opacity` | `1` | 0..1 |
| `rotation` | `0` | degrees clockwise about the box center, within ±360 |
| `keyframes` | none | the scene keyframe format, `at_ms` from the scene start: `x`/`y` offset the box in percent of the frame, `scale` grows it about its center, `opacity` multiplies, `rotation` adds |
| `enter`, `exit` | none | `{ "kind", "duration_ms" = 400, "ease"? }`, kind `fade`, `slide_up`, `slide_down`, `slide_left`, `slide_right` (fade while moving 6% of the frame's short side) or `pop` (grows from half size with an overshoot; exit shrinks). `enter` starts on the layer's first frame, `exit` ends on its last; together they must fit in the layer's time. `ease` (any keyframe easing) replaces the kind's own curve, e.g. `elastic_out` for a springy pop |
| `cue` | none | words of the scene's narration the layer starts on (a remade video's row highlight carries its row's sentence). Once the narration is synthesized and its words are recognized (as for text pages), `resolve` starts the layer 150 ms before those words; a layer with an end ends where the next cued layer starts (the last keeps its length). Cues are found in order. Until the words are known (the preview before recognition) the layers keep their own times; when a cue is not found in what was heard, the scene's layers keep their own times and an info note (`cue.kept`) says why. Changing the layer's start or end in the editor removes it |

Kind fields (lengths that are not positions are fractions of the **frame height**):

- `image`: `src` (path under `public/`), `fit` `cover` (default, crops to fill) or `contain`,
  `pan` `forward` / `back` (fills the box and moves across what is cropped off over the layer's
  time: a wide picture in a tall box from side to side, a tall one from top to bottom, eased; for
  pictures of any shape, nothing to measure), `corner_radius`. Layer images are drawn as they are (not normalized like `scene.image`), so
  PNG transparency works.
- `text`: `text` (≤ 400 characters), `font_size` (0.06), `color` (`#fafafa`), `weight`
  (100..900, 600), `align` (`left`/`center`/`right`, center), `line_height` (1.2),
  `background` `{ color, padding = 0.4, radius = 0.3 }` (padding and radius in font sizes),
  `outline` and `shadow` (see [Text style](#text-style-outline-box-shadow); unset: the brand's
  `text_style`, else none; a `background` unset here also falls back to the brand's box),
  `highlights` (accent color, as in the scene text), `reveal` `none`, `words` (word by word,
  like the scene text) or `typewriter`, `typing_cps` (20), `cursor` (false). Same font as the
  scene text.
- `shape`: `shape` `rect` (default) / `ellipse` / `line` (from the box's top-left to
  bottom-right corner; `height` 0 is horizontal), `fill`, `stroke` (a shape needs one, a line a
  stroke), `stroke_width` (0..0.1; 0 with a stroke draws 0.004), `corner_radius` (rect).
- `icon`: `src` (an `.svg` under `public/`), `color` (`#fafafa`). The SVG is drawn as a
  silhouette in `color` (an SVG flood filter keeps only its alpha), so its own colors do not
  matter. Keep a `viewBox` so it scales to the box. Bundled, CC0:
  `assets/icons/{star,check-circle,arrow-right}.svg`.

- `lower_third`: `title` (≤ 120 characters), `subtitle` (optional, ≤ 160), `font_size` (title,
  0.045; the subtitle is 0.62 of it), `color` (`#fafafa`), `subtitle_color` (`#d4d4d8`),
  `accent_color` (`#6366f1`, the bar on the left), `background_color` (`#09090bd9`; `null` for
  no box). The box hugs its text up to `width`; without `height` it is as tall as its text.
  It animates itself: the accent bar grows, the box wipes in from the left and the text slides
  in (700 ms), and the box wipes back out (450 ms), squeezed into 40 % / 30 % of a short layer.
  The layer's own `enter` / `exit` replaces the built-in one on that side. A good default box is
  the lower-left safe area: 16:9 `x` 0.06, `y` 0.66, `width` 0.5; 9:16 `x` 0.06, `y` 0.62,
  `width` 0.8, `font_size` 0.03 (what the Studio adds).
- `counter`: `from` (0), `to`, `duration_ms` (default: the layer's time before its exit),
  `ease` (`ease_out`), `decimals` (0..6, 0), `prefix`, `suffix` (≤ 16 characters each),
  `separator` (`","` between groups of three digits; `""` for none), `decimal_mark` (`"."`),
  `font_size` (0.12), `color`, `weight` (700), `align`. One line in tabular digits; without
  `height` the box is one line tall. It shows `to` from the last counting frame on. Numbers are
  formatted by hand (`toFixed` / `format!` plus our own grouping), never with `toLocaleString`
  or `Intl`, so the output never depends on the machine's locale. Negative values put `-`
  before the prefix (`-$5`) and never show `-0`.
- `bar_chart`: `bars` (1..12 of `{ label (≤ 40 characters), value (≥ 0), color? }`),
  `orientation` `vertical` (default; labels under the bars, values above them) or `horizontal`
  (labels in a column on the left, values after the bars), `max` (default the largest value;
  must be at least every value), `color` (`#6366f1`), `label_color` (`#e4e4e7`), `font_size`
  (0.032, labels and values), `show_values` (true), `decimals`, `prefix`, `suffix` (value
  labels; `,` thousands), `grow_ms` (800), `stagger_ms` (120), `ease` (`ease_out`). Needs
  `height`. Bar *i* starts `stagger_ms × i` after the layer and grows for `grow_ms`; its value
  label counts up with it (it does not overshoot with a springy ease; the bar does). Layout:
  each bar fills 62 % of its slot; vertical charts keep 1.5 font sizes on top for the values and
  1.6 below for the labels; horizontal charts give labels 28 % of the width and values 16 %.
  Drawn with plain divs (no chart library).
- `animation`: `name` (an id of `remotion-renderer/src/animations/catalog.json`), `texts` and `pictures`
  (one for each slot, "" for none), `caps`, `lang`, `cues` (`[seconds of the animation, ms here]`;
  with `cue_parts` a fraction of the scene instead of ms). Made by the storyboard.
- `progress_ring`: `value` (0..1, where the fill ends), `from` (0..1, 0), `duration_ms`
  (default: the layer's time before its exit), `ease` (`ease_out`), `color` (`#6366f1`),
  `track_color` (`#ffffff26`), `thickness` (fraction of the ring's diameter, 0.02..0.5, 0.12),
  `show_label` (true), `label` (custom center text ≤ 24 characters; absent: the animated
  percentage), `decimals` (of the percentage), `label_color` (`#fafafa`). Needs `height`; the
  ring is the largest circle in the box, centered, filling clockwise from 12 o'clock (SVG
  dasharray, clamped to one full ring). Keep the box square in pixels (16:9: `height` =
  `width` × 1.78).

**Typewriter.** `reveal: "typewriter"` types the text from the layer's first frame at
`typing_cps` units per second: on layer frame *f*, ⌊*f* × cps / fps⌋ units are shown. A unit is a
code point plus everything attached to it (combining marks, variation selectors, emoji skin
tones, ZWJ sequences, flag pairs), so a CJK character, an emoji like 👋🏽 or 👨‍👩‍👧, or an accented
letter appears whole; this approximates grapheme clusters without Unicode tables, with the same
rule in Rust (`typing_units`) and TS (`typingUnits`). The whole text is laid out from the first
frame and the untyped rest is only hidden, so lines never re-wrap while typing. `cursor: true`
adds a bar after the typed text: solid while typing, blinking every 530 ms afterwards; it takes
no width. Pick the speed by length: 20 cps suits Latin text, 6-10 suits CJK. The scene's own
`text` keeps its word reveal (a typewriter there would need a new `Scene` field, which breaks
every `Scene` struct literal); use a text layer instead.

**Data animation timing.** Counters, charts and rings count from the layer's first frame, so to
start one later set the layer's `start_ms`. Every value is computed from the layer-relative frame
(`remotion-renderer/src/motion/data.ts`, pure and unit-tested), so chunked renders match full
ones.

Colors are `#rgb`, `#rrggbb` or `#rrggbbaa`. Validation also rejects duplicate ids, more than
32 layers per scene, more than 24 keyframes per layer, and asset paths that are absolute,
contain `..`, `\`, `%` or a URL scheme.

**Stacking.** Inside a scene, bottom to top: the scene image (`scene.image`), layers with
`z < 0`, the scene text, layers with `z >= 0`. Equal `z` keeps list order. Subtitles are always on
top of everything. A transition moves the whole scene, layers included, and the held last frame
of the previous scene shows its layers as they were on that frame.

**Timing and chunks.** Everything about a layer is computed from the scene-relative frame
(`remotion-renderer/src/motion/layers.ts`, pure and unit-tested). Chunks always start on a
scene cut (the planner never splits a scene), so a layer renders the same in a chunked render
as in a full one. A layer cannot outlive its scene; for something that continues across scenes,
give each scene a layer with the same box and matching keyframes, as the progress bar in
`fixtures/layers-demo.json` does (it runs across the chunk seam of `--chunk-ms 3000`).

`fixtures/layers-demo.json` (16:9, 12 s, 3 scenes) uses every kind, negative and positive `z`,
enter and exit animations, keyframes and a transition. `fixtures/anim-layers-demo.json` (16:9,
15 s, 4 scenes) shows the typewriter (Latin and CJK with emoji) with a lower third, two counters
and a progress ring, a vertical and a horizontal bar chart, and the three springy easings on
keyframes plus an elastic `pop`; `fixtures/anim-layers-demo-9x16.json` is the same at 9:16.
In the Studio, the Scene tab lists the
selected scene's layers (top first, with the scene text's place marked) and adds, edits,
reorders and deletes them; the selected layer is outlined on the canvas and can be dragged.

### Video clips (`scene.video`, `video` layers)

A scene can use a clip as its background instead of an image, and a `video` layer puts a clip in a
box (picture-in-picture). Both take the same clip fields:

```json
"video": {
  "src": "assets/clips/counter-6s.mp4",
  "trim_start_ms": 1000, "trim_end_ms": 4000,
  "speed": 2, "fit_time": "freeze", "fit": "cover", "volume": 0
}
```

- `src`: a `.mp4`, `.mov`, `.m4v` or `.webm` under `public/` (same path rules as images).
- `trim_start_ms` (default 0), `trim_end_ms` (default the end of the file; must be after the
  start): the part of the file used.
- `speed`: 0.25..4 (default 1). 2 plays twice as fast; the sound keeps its pitch.
- `fit_time`: what happens when the trimmed clip, at its speed, is shorter than its scene (or
  layer): `freeze` holds its last frame (default), `loop` starts it again, `stretch` changes the
  speed so it ends exactly with the scene (`speed` is then ignored). A longer clip is cut.
- `fit`: `cover` (fill and crop, default) or `contain` (whole picture; the dark scene background
  shows around it). A background clip has no blurred padding (that would decode it twice).
- `volume`: 0..1, default 0 (muted). Above 0 the clip's sound is mixed into the soundtrack and the
  music ducks under it like narration.

`scene.image` and `scene.video` are exclusive (validation error). The background clip sits where
the image does (under every layer) and `motion` / `keyframes` move it the same way. A `video` layer
has the common layer box, timing, keyframes and enter/exit; at most 4 per scene.

**Frame mapping.** Clip frame *n* (after trim and speed) shows on frame *n* of its scene or
layer: with `freeze` frame min(*n*, *N*-1), with `loop` *n* mod *N*, where *N* is the clip's
length in frames (`clip_frames` / `clipFrames`, mirrored in Rust and `motion/video.ts`).
Everything is computed from the scene- or layer-relative frame, so chunks (which never split a
scene) match full renders. A clip that should continue across scenes, and so across a chunk seam,
is the same file in each scene with the next scene's `trim_start_ms` where the previous one
ended (`seam-a` / `seam-b` in the demo).

**Phone clips and other outside video.** Files are probed with `ffprobe` (JSON; the `ffmpeg -i`
banner is the fallback when ffprobe is missing). Rotation metadata is honoured: sizes everywhere
(asset list, `vimmer check`, scaling) are the upright display size. Scaling follows `fit`: a
`cover` clip is scaled to just cover its box (the frame, or the layer's box) and keeps its own
shape (the renderer's `object-fit: cover` does the cutting, so `motion` and keyframes can show
the rest), a `contain` clip to fit inside it; neither is enlarged beyond the source's own size. HDR
sources (HLG or PQ) are tone-mapped to BT.709 with ffmpeg's `zscale` + `tonemap` or `libplacebo`,
whichever the ffmpeg has; with neither, the clip is converted as before and the render warns.
Normalized clips are always tagged BT.709.

**How it renders.** Before rendering, the scheduler normalizes every clip once
(`vimmer-media/src/video_norm.rs`, `vimmer-scheduler/src/video.rs`): it probes the file with
`ffmpeg -i` (missing or undecodable files fail with the scene and layer named), then writes
exactly the frames shown, trimmed, at the speed (`setpts`), at a constant 30 fps, scaled down to
at most the timeline size, as H.264 yuv420p with a 15-frame GOP and no B-frames, to
`public/generated/videos/<key>.mp4`. Sound, when `volume > 0`, goes to a WAV next to it
(`atempo` chain, looped with the picture for `loop`). The key is a fingerprint of the source bytes
and every parameter, so a second render reuses the files. The render copy of the timeline points
at the normalized file with a trivial clip (trim 0..its length, speed 1), and the renderer
(`components/ClipVideo.tsx`) holds the chosen frame with `<Freeze>` around a muted
`<OffthreadVideo>`: the player clock never runs the clip. Clip sound is placed in `audio.rs` at
the clip's first frame with its volume, and counts as scene audio for ducking; timelines without
clip sound mix exactly as before.

**Cost.** `<OffthreadVideo>` extracts a frame per clip per output frame. On the Intel CPU here
`fixtures/video-clips-demo.json` (12.5 s, a clip on screen almost all the time) renders in about
90 s with a cold cache (8 clip files encoded) and about 137 s with `--chunk-ms 3000` (6 chunks,
each with its own Remotion start-up); `fixtures/video-clips-frames.json` (10 s, a background clip
throughout) in about 75 s. `vimmer check` warns (`video.heavy`) when more than 2 clips play at once
or the clips add up to more than twice the video's frames.

**Studio.** The scene inspector has a Background choice (Image / Video clip) and the clip fields;
`+ video` adds a picture-in-picture layer. Choosing "Video clip" (or `+ video`) asks for the
file first. Giving a scene a background clip (inspector, asset panel or drag onto the preview)
replaces its image, and fits the scene: a scene without narration or audio becomes as long as the
clip; a narrated one keeps its length and a shorter clip loops instead of freezing. A clip with a
sound track is given `volume` 1 in a scene without narration or audio, and stays muted (with a
note) in one that has them. A clip with
`volume` above 0 is heard in the preview (decoded through Web Audio; a sped-up clip changes pitch
there, not in the render). In the desktop app the sound comes from an audio file ffmpeg extracts
once per clip into `public/generated/preview-audio/` (the WebView cannot decode the sound inside a
video file such as an iPhone `.MOV`); the browser editor decodes the video file itself and skips
files over 200 MB with a notice. The preview plays the original file with the same frame
math (it learns a file's length from the browser for `loop` and `freeze` without `trim_end_ms`).

`fixtures/video-clips-demo.json` (16:9, 12.5 s) has a trimmed 2x background with a zoom, a looping
clip, a freezing clip, a webm PiP layer with enter/exit after a fade transition, a clip with sound
at 0.5 over ducked music, and a clip continued across the `--chunk-ms 3000` seam.
`fixtures/video-clips-frames.json` checks frame accuracy with a clip that carries its frame number
as a bit strip (`public/assets/clips/README.md`).

### Text style (outline, box, shadow)

Text over a light picture needs help to stay readable. A text style has three optional parts:

| part | value | meaning |
|---|---|---|
| `outline` | `{ "color" = "#000000", "width" = 4 }` | a ring `width` px (at 1080p, 0..16; 0 = off) outside every glyph |
| `background` | `{ "color", "padding" = 0.4, "radius" = 0.3, "border" }` | a box behind the text (the text layer `background` type; padding and radius in font sizes). The scene text gets one per line, hugging the lines; a text layer's box fills its width as before. Without `color` it has no fill |
| `background.border` | `{ "color", "width" = 2 }` | a line around the box (alpha allowed, px at 1080p, 0..16) following its corner radius. With a border, the scene text's lines move apart so each line is its own framed box; `{ "background": { "border": … } }` alone frames the text |
| `shadow` | `"none"`, `"soft"`, `"strong"` or `{ "color", "x", "y", "blur" }` | `soft` is the scene text's built-in shadow; x/y within ±40, blur 0..80 px at 1080p |

Where it goes: `scene.text_style` (the scene text), a text layer's own `outline`, `background`
and `shadow` fields, and `brand.text_style` (the default for both). Each part is picked on its
own: the element's, else the brand's, else the built-in look (no outline, no box; the scene text
keeps its soft shadow, text layers have none). To switch off a part the brand sets, set it to
nothing on the element: `"outline": { "width": 0 }`, `"shadow": "none"`, or a box color with
alpha 0 (`#00000000`). Px lengths scale with the frame's shorter side over 1080 (both supported
resolutions draw them 1:1). Nothing set renders exactly as before.

给场景文字加黑色描边，并让所有文字默认带描边和阴影；再给一段文字加白色边框 (a black outline on one
scene's text, an outline and shadow on all text by default, and a white frame around another):

```json
"brand": { "text_style": { "outline": { "color": "#111827", "width": 4 }, "shadow": "strong" } },
"scenes": [
  { "id": "s1", "duration_ms": 4000, "text": "描边让文字更清晰 縁取りで読みやすく",
    "image": "assets/design.png",
    "text_style": { "outline": { "color": "#000000", "width": 6 } } },
  { "id": "s2", "duration_ms": 4000, "text": "字幕框贴合每一行",
    "image": "assets/design.png",
    "text_style": { "background": { "color": "#09090bcc", "padding": 0.3 }, "outline": { "width": 0 } } },
  { "id": "s3", "duration_ms": 4000, "text": "给文字加一个白色边框",
    "image": "assets/design.png",
    "text_style": { "background": { "border": { "color": "#ffffff", "width": 3 } } } }
]
```

The outline is drawn with `-webkit-text-stroke` at twice the width under the fill
(`paint-order: stroke fill`): the fill covers the stroke's inner half, so glyphs keep their full
weight. That matters for CJK, whose thin strokes a plain stroke eats into; layered text-shadows
(8-16 offset copies) give a lumpy ring at 4 px and up. `fixtures/text-style-demo.json` (and
`-9x16`) shows an outline over a light image, a boxed scene text, a text layer with outline and
shadow, a framed (border-only) and a filled + bordered scene text, the brand default, and two texts that `vimmer check` still flags (a pale outline, and a
scene that turns the brand outline off). In the editor the controls are under **Text style** in
the Scene tab, next to Background in the layer panel (outline, shadow), and in the Brand tab.
Templates draw their text as text layers, so they follow `brand.text_style` too; lower thirds,
counters and charts do not use it.

### Text size, position and paging (`text_layout`) — 字号、位置、文字分页

A scene's text can be bigger or smaller, sit at the top, middle or bottom, and a long text can be
shown in **pages** (文字分页) on the same picture: the background and the camera move carry on,
only the words change. That replaces duplicating a scene to split its text (which restarts the
camera move).

| part | value | meaning |
|---|---|---|
| `size` | 40..160 (default 92) | font size in px on a 1080p frame (both supported resolutions draw it 1:1) |
| `position` | `"top"`, `"middle"`, `"bottom"` (default), or a point `{"y": 0.6}` / `{"y": 0.6, "x": 0.4}` | where the text block sits. The three names keep the 260 px bottom inset that leaves the subtitle band free; `top` and `middle` also start below a logo in a top corner (8 % of the frame width from the top otherwise). A point (自由位置) puts the **centre** of the text block at `y` of the frame height (0 top, 1 bottom) and `x` of the width (default 0.5, centred), each 0..1; it ignores the inset and the logo, and `vimmer check` warns when the text then crosses the title-safe bottom or sides, or covers the subtitles |
| `paging` | `"off"` (default), `"auto"`, `"manual"` | `auto`: a page per sentence (split after 。！？.!? and at line breaks; a very short sentence joins its neighbour; a sentence too long for about three lines at this size is split at commas, then between words). `manual`: **a blank line in the text starts a new page** (pages are not split further) |

Where it goes: `scene.text_layout`, and `brand.text_layout` as the default for every scene. Each
part is picked on its own: the scene's, else the brand's, else the built-in one. Nothing set
renders exactly as before (same DOM, same pixels) and `vimmer check` reports the same.

When the pages change is decided by the render, never saved in your timeline:

- A narrated scene that speaks its own text: each page appears just before (150 ms) the narration
  reaches its first word. The words come from the same local speech recognition as word-by-word
  subtitles (whisper.cpp); paged scenes are recognized even without subtitles. Without the
  recognizer, the pages are spread over the narration clip by character count (a note says so).
- Any other scene (no narration, its own `audio`, or a spoken line that differs from the text): the
  scene's length is shared by character count, at least 1.2 s a page when the scene is long enough.

The render hands the timed pages to the renderer as `scene.text_pages` in its render props (like
word timings for subtitles); chunks carry them unchanged, so a chunked render draws every frame as
the full render does. Each page reveals word by word like the whole text did, highlights apply on
every page, and the outgoing page fades and lifts away over 8 frames while the next one comes in.

```json
"brand": { "text_layout": { "size": 100 } },
"scenes": [
  { "id": "title", "duration_ms": 2500, "text": "Coffee at Home", "image": "assets/sample.png",
    "text_layout": { "size": 140, "position": "top" } },
  { "id": "steps", "duration_ms": 9000, "image": "assets/sample.jpeg", "motion": "zoom_in",
    "text": "Grind your beans just before you brew. Heat the water. Pour it slowly. Wait four minutes.",
    "narration": { "voice": "Samantha" }, "text_layout": { "paging": "auto" } },
  { "id": "manual", "duration_ms": 7500, "image": "assets/sample.png",
    "text": "第一页。\n\n第二页，\n还是第二页。\n\n第三页！",
    "text_layout": { "position": "middle", "paging": "manual" } }
]
```

#### Caption band: yellow keywords inside Chinese text, line breaks, free position — 关键词高亮

Short Chinese tutorial videos often show the picture in the top part of a portrait frame and a
two-line caption just under it (about 60 % down), with a few **yellow keywords** inside the
sentence. Three things make that possible:

- **Keywords inside CJK text.** `highlights` used to light up only whole space-separated words, so
  `文字` in `输入文字就能` never lit. Now a highlight also matches **part of a word when CJK is
  involved**: the highlight has a Chinese/Japanese/Korean character, or both sides of the match are
  CJK or the word's edge (`AI` lights up in `用AI生成`; `cat` never does in `concatenate`, and `AI`
  stays plain in `AIGC`). Overlapping keywords merge. A word without any CJK character never matches
  a part, so Latin text renders exactly as before. Highlights work the same in text layers.
- **Highlight color.** Highlights use the brand `accent` color; set `"colors": {"accent": "#f5c400"}`
  for the yellow of the reference videos (editor: 关键词用黄色).
- **Line breaks.** A single line break (`\n`) in the scene text now starts a new line (a run of
  breaks counts once; a blank line is still a page break with `paging: "manual"`). Before, the
  break was dropped. `vimmer check` counts the lines the same way.
- **Free position.** `text_layout.position: {"y": 0.6}` as above; as a brand default
  (`brand.text_layout.position`) it applies to every scene without its own position.

Word-by-word reveal is unchanged: a run of Chinese without spaces is one reveal step (as before),
and its highlighted part appears with it. Word-timed subtitles are separate and unchanged.

```json
"brand": { "colors": { "accent": "#f5c400" }, "text_layout": { "position": { "y": 0.64 } } },
"scenes": [
  { "id": "keywords", "duration_ms": 4000, "text": "输入文字就能\n变出一支影片",
    "highlights": ["文字", "影片"], "text_layout": { "position": { "y": 0.6 }, "size": 96 } }
]
```

In the editor (场景 Scene tab): select a few characters in the text and press **★ 高亮选中的字**;
each keyword is a chip with × to remove it; **关键词用黄色** sets the brand accent to `#f5c400`.
位置 Position → **自由位置 Custom** shows 上下 Y and 左右 X sliders (each drag is one undo step);
the Brand tab has the same control as the default for every scene.
`fixtures/caption-band-demo.json` is a portrait demo: media in the top half, captions at y 0.6 with
yellow keywords, explicit two-line pages, and a scene that takes the brand's default point.

`vimmer check` uses the real size, position and pages: overflow and the title-safe top per page,
reading speed per page (a page's characters over its share of the scene; narrated pages are paced
by the speech), the logo overlap and the contrast over the picture where each page actually is.
`fixtures/text-layout-demo.json` shows a 140 px title at the top (under a top-right logo), a small
centered line, the default, an auto-paged narrated scene (`say`) and a manual-paged scene without
narration.

In the editor: **文字 Text** in the Scene tab has a size slider (with 重置 to go back to the
default), a position select and a paging select; with paging on it lists the pages with when each
shows (click one to move the playhead there), and in manual mode a button inserts a page break (a
blank line) at the cursor. The preview pages by character count; after 🔊 试听全部 Listen to all,
narrated pages follow the heard clip's length. The Brand tab sets the default. The assistant
understands 「字大一点」, 「标题放到上面」 and 「这一幕的长文字分页显示」.

### Brand kit (`brand`)

One set of colors, fonts and a logo that every scene uses. Put it in the timeline, or keep it in
its own file and pass it with `--brand` so one brand serves many timelines (the file replaces the
timeline's `brand`; `vimmer check --brand` and `vimmer expand --brand` take it too):

```json
"brand": {
  "colors": { "primary": "#ff6b35", "accent": "#ffd166", "text": "#fff8f0",
              "muted_text": "#c9b8a8", "background": "#1a1423", "subtitle_background": "#1a1423d9" },
  "fonts": { "heading": { "family": "Vimmer Demo Thin", "src": "assets/fonts/FiraSans-Thin.ttf" } },
  "logo": { "src": "assets/brand/vimmer-logo.png", "corner": "top_right", "size": 0.06,
            "margin": 0.05, "opacity": 0.95, "hide_on": ["intro", "outro"] }
}
```

```bash
rust-core/target/release/vimmer fixtures/brand-templates-demo.json --brand fixtures/brand.alt.json -o renders/alt.mp4 --remotion-dir remotion-renderer
```

**Colors are defaults.** Every part is optional. An element with its own color keeps it; an
element without one takes the brand color, and without a brand the built-in color it always had
(so a timeline without `brand` renders exactly as before). To make "unset" survive into the
renderer, the color fields of text, lower-third, counter, bar-chart and ring layers are optional
in the DSL now (they used to be filled with the built-in value when the JSON was read):

| element | brand color | built-in |
|---|---|---|
| scene text, text layers, counters, lower-third titles, ring labels, subtitle text | `text` | `#fafafa` |
| lower-third subtitles / chart labels and values | `muted_text` | `#d4d4d8` / `#e4e4e7` |
| highlighted words (scene text, text layers; the current subtitle word) | `accent` | `#a5b4fc` (subtitles `#facc15`) |
| lower-third accent bars, chart bars, rings, template rules and numbers | `primary` | `#6366f1` |
| the frame behind scenes without an image or video, template backgrounds | `background` | `#09090b` |
| the subtitle box | `subtitle_background` | `rgba(9, 9, 11, 0.72)` |

The built-in values live in `vimmer-dsl/src/brand.rs` and `remotion-renderer/src/brand.ts`;
`npm run test:motion` checks they match.

**Fonts.** `heading` is used by the scene text, lower-third titles, counters and template
headings (and text layers with `"font": "heading"`); `body` by subtitles, text layers,
lower-third subtitles and chart/ring labels. `family` is a CSS family name; with `src` (a `.ttf`,
`.otf`, `.woff` or `.woff2` under `public/`) the file is registered under that name with
`FontFace` and the renderer holds every frame (`delayRender`) until it has loaded, so the first
frame already uses it. Give a loaded font a name no installed font has. One file serves every
weight: it is declared for weights 100-900, so the browser never fakes a bold or thin version.
A missing font or logo file stops the render before it starts
(`brand heading font: file not found: …`). The demo font is Fira Sans Thin under the SIL Open Font
License (`public/assets/fonts/OFL.txt`; its embedded license was checked before copying it).

**Text style.** `text_style` is the default outline, box and shadow of the scene text and of
text layers (see [Text style](#text-style-outline-box-shadow)); `brand.contrast` checks the brand
text color against its outline color and against its box.

**Logo.** A PNG or JPEG (`src`), `size` tall (fraction of the frame height; the width follows the
image), `margin` from the two nearest edges (a fraction of the frame width and of the height:
0.05 is the edge of the title-safe area), `opacity`, in `corner` `top_left`, `top_right`
(default), `bottom_left` or `bottom_right`. It is drawn above every scene's layers and below the
subtitles, on every scene except those in `hide_on` (intro and outro templates already show it
large). SVG is not accepted because templates draw the logo as an image layer.

`vimmer check` adds `brand.contrast` (WCAG contrast of text against the solid color behind it),
`brand.logo_safe_area`, `brand.logo_subtitles`, `brand.unknown_scene` and
`assets.missing_font` / `assets.missing_logo` (see the table under Quality check).

### Look: color grade and atmosphere (`look`, `scene.look`) — 画面氛围

A look colors the scene picture and draws animated atmosphere over it. Everything is local (CSS/SVG
in the renderer, no LUT files, no extra installs). Without a `look` a timeline renders exactly as
before (no extra elements or filters).

```json
"look": {
  "grade": { "preset": "warm", "strength": 0.8 },
  "overlays": [ { "kind": "dust", "intensity": 0.4 }, { "kind": "film_grain", "intensity": 0.3 } ]
}
```

- **Where**: `look` at the top level is the default of every scene; `scene.look` has the same shape.
  A scene's `grade` replaces the default grade; a scene's `overlays` list replaces the default list
  (`"overlays": []` = no overlays in that scene); a part a scene leaves out is inherited.
- **`grade.preset`**: `warm` (温暖文艺), `tech_blue` (科技蓝), `moody` (悬疑暗调: muted, dark, teal
  shadows), `noir` (black and white), `vintage` (faded film), `vivid`, `none` (switch a default grade
  off for one scene), `auto` (from the music mood, below). `strength` 0..1 (default 1) blends from the
  untouched picture to the full preset. Each preset is one SVG color matrix plus, for most, a soft
  vignette.
- **`overlays`**: up to 4, each kind once, drawn in list order: `snow` (飘落的雪花), `dust` (浮动的
  尘埃), `bokeh` (柔和光斑), `film_grain` (胶片颗粒, new grain every frame). `intensity` 0..1 (default
  0.5) sets particle count, size and opacity (grain strength). `color` tints `dust` and `bokeh` only
  (defaults: warm white, soft gold). Particle counts are capped (snow 150, dust 120, bokeh 20).
- **Stacking**: the grade applies to the scene picture — background image or video, layers and scene
  text. Overlays sit above it. The brand logo and the subtitles are drawn on top, ungraded and never
  covered. Under a transition the held previous scene keeps its own look.
- **Determinism**: particles and grain are a pure function of the absolute timeline frame and a seed
  (the overlay's index and kind; a scene's own overlays add the scene id). No `Math.random`, no clock,
  so chunked renders match a full render and the editor preview shows the same frames. Overlays that
  come from the timeline default keep moving across scene cuts.
- **`auto`**: the preset follows `music.pick.mood`. The render turns `auto` into the concrete preset
  just before it swaps the pick for the chosen file (`resolve_music_pick`); music given as a `source`
  file has no mood, so `auto` is then `none`.

  | music mood | `auto` preset |
  |---|---|
  | warm, hopeful, romantic, nostalgic, jazzy | `warm` |
  | calm, reflective, ambient | `vintage` |
  | tense, suspense, dark, mysterious, sad | `moody` |
  | happy, playful, upbeat, energetic, fun, funny, funky, cool | `vivid` |
  | epic, dramatic, inspiring, tech, corporate, futuristic | `tech_blue` |
  | anything else, or no mood | `none` |

- **Validation** (`vimmer check` reports these as `dsl.invalid`): unknown preset or kind, `strength` /
  `intensity` outside 0..1, more than 4 overlays, a kind listed twice, a bad color or a color on
  `snow` / `film_grain`. The contrast checks look at the ungraded picture (they ignore grading).
- **Editor**: the scene inspector has a 画面氛围 Look section (grade, strength, own overlays); the
  default for all scenes is at the bottom of the Brand tab. **Assistant**: "加点雪花", "整体调成温暖色调",
  "淡一点" (it stacks at most 3 overlays per look).
- Example: `fixtures/atmosphere-demo.json` (snow, dust + warm, bokeh + tech blue, film grain + noir,
  and a scene that inherits the default `auto` grade with dust; music mood `calm` → `vintage`).

### Templates (`scene.template`)

A template scene is a few params instead of layers:

```json
{ "id": "chapter", "duration_ms": 3000,
  "template": { "name": "title_card", "params": { "number": "01", "title": "Why a brand kit" } } }
```

| template | params (`*` required, max characters) | default length |
|---|---|---|
| `intro` | `title`* 60, `subtitle` 100, `logo` (bool, default true: the brand logo, large) | 4000 ms |
| `outro` | `cta`* 50 (call to action), `lines` 0-3 strings of 40 (handles, a URL), `logo` | 5000 ms |
| `title_card` | `number` 4 (e.g. "01"), `title`* 60 | 3000 ms |
| `quote` | `quote`* 220 (revealed word by word), `author` 60 | 6000 ms |
| `list` | `title`* 60, `items`* 1-5 strings of 60 (revealed one by one) | 6000 ms |

Before validation, the scheduler expands each template scene into ordinary layers with
`vimmer_dsl::expand_templates` (`vimmer-dsl/src/template.rs`): a pure, deterministic function of
the params, the brand and the resolution, with separate layouts for 16:9 and 9:16. A scene without
an image or video gets an opaque `background` rectangle; with one, a 70 % scrim of it. Titles use
the heading font, sub-lines `muted_text`, rules and numbers `primary`, and the intro/outro the
logo. Template layers get ids starting with `tpl-` (reserved on template scenes) and one `z`
below every explicit layer, so the scene's own `layers` are drawn above the template (and the
scene `text`, if any, above both). `duration_ms` 0 or absent takes the default length; entrance
times shrink with short scenes (at least 1000 ms) so they always fit. Unknown params, a missing
required param, a wrong type and text over the limit are validation errors naming the scene and
param. `vimmer check` checks the expanded scene and reports text that does not fit its slot as
`template.text_overflow`, pointing at `/scenes/i/template/params/<param>`.

`vimmer expand <timeline.json|->` prints the expanded timeline as `{"ok": true, "timeline": …}`
(or `{"ok": false, "errors": […]}`); the Studio previews template scenes through it, so preview and
render come from the same Rust code (no TypeScript copy of the layouts). The catalog of templates
and params for the Studio's form is written by a Rust test to
`remotion-renderer/editor/src/template-catalog.json` (`VIMMER_UPDATE_CATALOG=1 cargo test -p
vimmer-dsl catalog` regenerates it; the test fails when it is stale).

`fixtures/brand-templates-demo.json` (16:9, 27 s) and `fixtures/brand-templates-demo-9x16.json`
go intro → title card → a normal scene with a lower third, a bar chart and a ring (no colors of
their own) → quote → list → outro, with the logo, brand colors and the demo font, without
narration. `fixtures/brand.example.json` is the same brand on its own; `fixtures/brand.alt.json`
is a second one (other colors, no font file, the logo top left) for `--brand`.

On the Intel CPU here the 27 s 16:9 demo renders in about 90 s (one chunk) and in about 100 s with
`--chunk-ms 3000` (3 chunks: the planner only cuts before scenes without a transition, so the demo
leaves the fade out of `body` and `quote`); chunked against full is PSNR 49.4 dB at the worst frame,
56.8 dB on average, 203 of 810 frames identical. Expanding the templates takes well under a
millisecond.

### Shared layers and scene masters (`components`)

Two ways to keep one thing in one place (design: `docs/组件设计-共用图层与场景母版.md`):

- A **shared layer** (共用图层) is one layer drawn in several scenes: a brand line, a watermark, a
  backdrop. It lives in `components.layers`, with `show_in` (`"all"`, the default; `{"except":
  [ids]}`; `{"only": [ids]}`; a new scene gets it unless `only` leaves it out) and `per_scene`, what
  one scene does differently (any field, keyframes included; `null` removes a field).
- A **scene master** (场景母版) is one layout for several scenes with different content: the
  customers of a testimonial video, the points of a list. It lives in `components.scenes` as `{id,
  name, slots, scene}`: a whole scene whose strings hold `[[slot]]` placeholders (double square
  brackets, so they never clash with a video template's `{{slot}}`), and slots in the video
  templates' format (`text`, `number`, `color`, `image`, `video`; `max`, `min`, `required`,
  `spoken`, `example`). An **instance** is a scene with `"master": "<id>"`, its `values` and, when
  it differs, `overrides`: scene fields, and `layers.<id>` (a patch, or `null` to leave that layer
  out). A value left out takes the example; an optional text left empty removes its text layer, an
  optional spoken line left empty leaves the scene silent. Layers of the instance that are not the
  master's are its own extra layers.

```json
{ "components": {
    "layers": [{ "id": "brand", "kind": "text", "text": "Corner Cup Coffee", "x": 0.08, "y": 0.91, "width": 0.84,
                 "font_size": 0.026, "show_in": { "except": ["outro"] },
                 "per_scene": { "intro": { "x": 0.5, "y": 0.3, "anchor": "center" } } }],
    "scenes": [{ "id": "customer", "name": "Customer review",
                 "slots": [{ "id": "quote", "label": "What they said", "kind": "text", "max": 100, "example": "…" },
                           { "id": "name", "label": "Name", "kind": "text", "max": 30, "example": "Ana R." }],
                 "scene": { "duration_ms": 6000, "layers": [{ "id": "quote", "kind": "text", "text": "[[quote]]", "…": "…" }] } }] },
  "scenes": [
    { "id": "customer-1", "master": "customer", "values": { "quote": "Worth the walk.", "name": "Ana R." } },
    { "id": "customer-2", "master": "customer", "values": { "quote": "…", "name": "Tom K." },
      "overrides": { "duration_ms": 7000, "layers": { "quote": { "font_size": 0.04 } } } } ] }
```

`vimmer_dsl::expand` derives everything before anything else reads the timeline (render,
`vimmer check`, `vimmer expand`, `vimmer tts`, time resolution, the desktop preview): each instance
from its master (overrides applied first, then the values filled in), then each shared layer put in
the scenes it shows in, after their own layers (its `z` places it; give a backdrop a negative `z`),
its times and keyframes cut to the scene's length; then the older `scene.template` scenes.
A layer with a shared layer's id is that shared layer, so a stale copy never stays behind. A value
that does not fit its slot, an unknown slot, a missing master and a placeholder naming no slot
are errors naming the scene. The editor writes the derived content into the file too (an
ordinary scene for any reader), and derives it again on opening and after every edit
(`editor/src/components.ts`, the same rules: the fixtures in `fixtures/components/` are checked by both).

In the editor:
- The Layers tab marks each layer **Shared** or **Master**. A shared layer shows how many scenes it
  is in, **Scenes…** (where it shows), **Reset** (this scene's differences), **Make it this scene's
  own** and **Stop sharing**; any other layer has **Make shared…** (a layer of the same name in the
  scenes chosen joins it, keeping its differences as that scene's).
- **Edits change: All scenes / This scene** (for a master layer: **The master / This scene**)
  says where an edit of a shared or master layer goes: the definition, or this scene's `per_scene`
  / `overrides`. A shared layer in a master's scene also offers **“Customer review” scenes**: the
  difference is kept for every scene of that master, new ones too (`per_scene["@customer"]`). A field holding a slot (an instance's quote, its photo) always sets this scene's
  value. The choice holds for the session; the default is the definition.
- An instance's Scene tab starts with its master and a **content form** (its slots, with the
  template form's limits), what differs from the master with **Reset**, **Make a variant…** (a
  new master based on this one, taking what this scene has different; see below) and **Detach
  from master**. Another scene has **Make master…**: tick which texts, pictures, clips and spoken line
  differ per scene (the rest is the layout) and which scenes laid out the same way become
  instances too; nothing on screen changes.
- **+ Scene** lists the project's masters under **This project**: a new instance (`customer-4`)
  with the examples, ready to fill in. A ready-made scene of the library can come in as a master
  too (**Insert as master** in its form): its fields become the master's slots, its look and
  accent are fitted to the video as when it is inserted, and the scene is its first instance with
  what was typed (it looks the same as **Insert scene** would make it).

**Masters based on masters, and shared layers by master.** A master's `scene` may itself be made
from another master, like an instance:

```json
{ "id": "customer-photo", "name": "Customer with a photo",
  "slots": [{ "id": "headline", "label": "Headline", "kind": "text", "max": 30, "example": "Best in town" }],
  "scene": { "master": "customer", "values": { "quote": "“[[headline]]”", "detail": "" },
             "overrides": { "duration_ms": 7000, "layers": { "quote": { "y": 0.6 } } },
             "layers": [{ "id": "photo-frame", "kind": "shape", "...": "..." }] } }
```

It shows its base with those values (one may pass a slot of its own through, `[[headline]]`;
one may fix it, `""` here), overrides and extra layers, so a change to the base still shows in
it. Its slots are the base's it leaves open, then its own (one with a base slot's id relabels
it). A base can itself be based on another; a missing or circular base is an error. Positions
count the whole family: `[[@n]]`/`[[@count]]` and repeated rows number the base's and every
variant's scenes together, and `[[@count.<master>]]` counts that master's scenes and its
variants'. An edit in a variant's scene in "The master" scope goes to the variant (its overrides,
or its own layers); removing the base master makes its variants standalone with all their slots.
A shared layer's `show_in` and `per_scene` can name a master as `@<master>`: every scene of that
master or of a variant of it (`{"only": ["@customer", "intro"]}`; `per_scene["@customer"]` is
applied before a scene's own differences). **Scenes…** offers "Every “…” scene" for that.

**Numbering and rows that follow the instances.** Inside a master, `[[@n]]` is this instance's
place among the master's instances (in scene order) and `[[@count]]` how many there are; `|00`
pads with zeros (`"[[@n|00]] / [[@count|00]]"` → `02 / 05`). A master layer with `"$each": {"x":
[left, right], "gap": g}` is repeated once per instance across that span (ids `seg-1`, `seg-2`…,
equal widths), and in it `[[@i]]` is the copy's number and `{"$step": {"before": …, "at": …,
"after": …}}` picks a value by whether the copy comes before this instance, is it, or comes after
(a missing entry: no value), as in a progress row:

```json
{ "id": "seg", "kind": "shape", "x": 0, "y": 0.045, "width": 0, "height": 0.005, "$each": { "x": [0.08, 0.92], "gap": 0.02 },
  "fill": { "$step": { "before": "#161412", "at": "#d9381e", "after": "#d8d0c3" } },
  "keyframes": { "$step": { "at": [{ "at_ms": 0, "scale": 0.4 }, { "at_ms": 500, "scale": 1 }] } } }
```

Outside a master, a field of a layer can show how many instances a master has:
`components.bound` lists `{"scene", "layer", "field", "value"}` with `[[@count.<master>]]` in the
value (a title card's "5 things", a counter's `to`). In the editor, **Count of…** on a text or
counter layer binds it (a text's first number becomes the count), and typing over a bound field
makes it plain text again. Numbers from a place are derived: typing over them is not kept; edit
the master's text instead (typing `[[@n]]` into a master text in "The master" scope works).

Across the whole video, in a master or a shared layer, `{"$along": {"from": a, "to": b, "at":
"start" | "end"}}` is the number that far from `a` to `b` by the scene's place among all scenes
(each scene an equal share: scene k of n is `(k-1)/n` of the way at its start, `k/n` at its end).
A progress bar across every scene is one shared layer:

```json
{ "id": "progress", "kind": "shape", "fill": "#6366f1", "x": 0, "y": 0.985, "width": 1, "height": 0.015, "z": 5,
  "keyframes": [{ "at_ms": 0, "x": { "$along": { "from": -100, "to": 0, "at": "start" } }, "ease": "linear" },
                { "at_ms": 5000, "x": { "$along": { "from": -100, "to": 0, "at": "end" } } }] }
```

Adding, removing or moving a scene moves every scene's part of the bar. The editor marks such
fields ("follows this scene's place in the whole video"), and an edit of them is not kept.

The video templates Testimonials, Tips list, Product intro, By the numbers and Profile come with
masters and shared layers; their progress rows, "01 / 05" numbers and Tips list's count follow
the instances, so a fourth customer gets a fourth segment everywhere; Product intro's progress
bar across the whole video is a shared layer with `$along`.

## Commands

```bash
# Rust: DSL tests
cd rust-core && cargo test

# Rust: storyboard conversion tests
cd rust-core && cargo test -p vimmer-storyboard

# Rust: word alignment tests (align.rs)
cd rust-core && cargo test -p vimmer-media --lib align

# Remotion: motion unit tests (keyframe sampling, transition poses; Node >= 22.6)
cd remotion-renderer && npm run test:motion

# Remotion: word-subtitle tests (which word is current; Node >= 22.6)
cd remotion-renderer && npm run test:words

# Remotion: typecheck, studio, and render the 15 s test scene
cd remotion-renderer
npm install
npm run typecheck
npm run studio
npm run render:test      # writes out/test-scene.mp4
```

## Rust crates

- `vimmer-dsl`: schema, validation, frame math, beat-sync snapping (`beatsync.rs`).
- `vimmer-media`: image normalization (blurred-background letterboxing), audio
  duration probing via `ffmpeg`, narration (`say`, or Kokoro through
  `scripts/kokoro_tts.py`), speech recognition, and the SVG sanitizer / Chrome rasterizer
  for illustrations (`svg.rs`), and beat detection (`beats.rs`).
- `vimmer-scheduler`: chunk planner (whole scenes, ≤ 30 s per chunk) and a tokio
  pipeline: narrate → snap cuts to the beat (`beatsync.rs`) → preprocess images → check
  audio → render silent chunks through Remotion with bounded concurrency → concatenate with ffmpeg `-c copy` → mix the whole soundtrack once
  (`audio.rs`, with sound effects; ducking in `duck.rs`).
- `vimmer-cli`: `vimmer <timeline.json> -o out.mp4` (`--tts kokoro` for Kokoro narration), and
  `vimmer generate <input.txt> --lang zh -o out.mp4` (text → Claude storyboard → MP4, with
  `--illustrate` for Claude-drawn pictures), `vimmer illustrate <storyboard.json>`, and
  `vimmer beats <audio>` (tempo and beats of a music file), and `vimmer tts <timeline.json>`
  (narration into the render's TTS cache without rendering: "Listen" in the editor).
- `vimmer-storyboard`: converter from a storyboard JSON (the format an LLM writes, see
  below) to a validated timeline JSON (offline, bin `vimmer-storyboard`), and the Claude
  generation behind `vimmer generate` (Python helpers `scripts/generate_storyboard.py` and
  `scripts/illustrate.py`).

```bash
cd rust-core && cargo run -p vimmer-cli -- ../fixtures/sample-timeline.json \
  -o ../out/sample.mp4 --remotion-dir ../remotion-renderer
```

Subtitles: the timeline's `subtitles` array holds cues in absolute milliseconds, or
pass `--subtitles file.srt` to import SubRip. Each chunk also gets the overlapping cues in
full-timeline time, so a cue that crosses a chunk boundary fades only at its own ends, as in
an unchunked render (no blink at the seam). The overlay sits in the
lower band; scene text keeps a 260 px bottom inset to stay clear of it.

`subtitle_box` (optional, top level) moves the subtitles, for every cue:
`{"x": 0.35, "y": 0.3}` puts the box's center at 35 % of the frame width and its bottom edge at
30 % of the frame height (the box grows upward; same 86 %-wide limit and line breaks as at the
bottom). Without it the box sits where it always has: centered, its bottom edge 4 % of the frame
width above the bottom (16:9 `y` ≈ 0.929, 9:16 ≈ 0.978), and timelines render exactly as before.
`vimmer check` checks the moved box against the title-safe area and the logo.

Image and audio paths are relative to `remotion-renderer/public/`. Normalized
images are written to `public/generated/`, which is gitignored.

## Storyboard (storyboard JSON → timeline)

`vimmer-storyboard` turns a storyboard into the timeline JSON that `vimmer` renders. It is
the format a language model is asked to write (the prompt is `rust-core/crates/vimmer-storyboard/prompts/storyboard.md`),
so the model never writes timeline fields directly. Run from `rust-core/`:

```bash
cargo run -p vimmer-storyboard -- crates/vimmer-storyboard/examples/zh-xian.storyboard.json -o ../out/zh.timeline.json
cargo run -p vimmer-storyboard -- crates/vimmer-storyboard/examples/en-coffee.storyboard.json -o ../out/en.timeline.json \
  --public-dir ../remotion-renderer/public --emphasis-out ../out/en.emphasis.json
```

- `-o` / `--output`: the timeline JSON to write (required).
- `--public-dir <dir>`: the renderer's `public/` folder. When given, every scene `image` and
  `music` must exist there, or the conversion stops and names the scene and field.
- `--emphasis-out <file>`: also write the emphasis map (scene id → words), which the timeline
  does not carry.
- Warnings (unknown camera, a transition on the first scene, …) go to stderr; the output is
  still written. A summary line (`N scenes, M ms -> …`) is printed at the end.
- Output is checked with the DSL validator, so a storyboard that converts always renders.

### Global fields

| Field | Required | Meaning |
| --- | --- | --- |
| `title` | yes | Non-empty. |
| `language` | yes | `zh`, `en` or `ja`. Chooses the duration estimate. No voice is written, so `say` and Kokoro each pick their default for the language of the text; only `ja` text without kana (which would read as Chinese) gets the voice `Kyoko`. |
| `orientation` | no (`landscape`) | `landscape` = 1920×1080, `portrait` = 1080×1920. |
| `narration` | no (`true`) | When true, each scene's `text` is read aloud at render time. |
| `voice` | no | Overrides the speech voice (macOS `say`). Default: chosen by language. |
| `music` | no | Background track, relative to `remotion-renderer/public/`, or a mood: `{"mood": "calm", "energy": 0.3}` (becomes `music.pick`, see [Music library](#music-library)). Fades: in = min(500 ms, total/4), out = min(1500 ms, total/4). |
| `scenes` | yes | At least one scene. |

### Scene fields

| Field | Required | Meaning |
| --- | --- | --- |
| `text` | yes | On-screen text, also the narration unless `spoken` is set. Trimmed; must not be empty. |
| `spoken` | no | What the narration says when it differs from `text` (becomes `narration.text`; it also sizes the scene when `duration_ms` is omitted). Blank or equal to `text`: ignored. With `narration: false`: dropped with a warning. |
| `duration_ms` | no | Integer > 0, at most 600 000. Omit to estimate from the text. |
| `emphasis` | no | Words copied from `text`. Those found in `text` become `highlights`; others are warned about and not highlighted. |
| `camera` | no (`static`) | Camera move, see the mapping below. |
| `transition` | no | Transition into this scene, see the mapping below. Ignored on the first scene. |
| `transition_ms` | no (`500`) | Transition length. Clamped to the scene length. Given without `transition`, it is ignored. |
| `image` | no | Relative path under `public/`, e.g. `assets/sample.png`. No `..`, no URL, no leading `/`. No `image` means text only. |
| `image_prompt` | no | Description of a wanted picture. Drawn by Claude with `--illustrate` / `vimmer illustrate` (see "Illustrations"); otherwise stored only. |

Unknown field names are rejected (`deny_unknown_fields`). Unknown `camera` or `transition`
values do not fail: they fall back to `static` or `none` with a warning. Values are trimmed,
lower-cased, and `-` or space is read as `_`, so `Slide-Left` means `slide_left`.

### Camera and transition mapping

| Storyboard `camera` | Timeline |
| --- | --- |
| `static` (default) | `motion: "static"` |
| `push_in`, `zoom_in` | `motion: "zoom_in"` |
| `pull_out`, `zoom_out` | `motion: "zoom_out"` |
| `pan_left` | `motion: "pan_left"` |
| `pan_right` | `motion: "pan_right"` |
| `ken_burns` | two keyframes over the whole scene: scale 1 → 1.15, x 0 → −3 %, y 0 → −2 %, `ease_in_out` |

| Storyboard `transition` | Timeline `transition_in` |
| --- | --- |
| `none` (default), `cut` | none |
| `fade`, `slide_left`, `slide_right`, `slide_up`, `slide_down`, `zoom_in`, `wipe_left` | the same `kind`, `duration_ms` = `transition_ms` (default 500, clamped to the scene) |

The first scene's transition is dropped with a warning.

### Duration estimate (when `duration_ms` is omitted)

- The speech length comes from the shared narration estimator (`vimmer-media/src/estimate.rs`),
  measured on the engines' default voices: per-engine, per-language costs for CJK characters,
  kana, Latin letters and words, digits (numbers are read out), a pause per comma and per
  sentence end, and a fixed lead-in. Roughly zh 250 ms per character, ja 200 ms, en 400 ms per
  word; on the calibration corpus the mean error is about 3-7% (worst sentence about 20%).
- It is sized for the engine the render will use: `--tts`, else `$VIMMER_TTS`, else Kokoro
  (`vimmer-storyboard` without the CLI: `$VIMMER_TTS`, else Kokoro).
- Then 600 ms of padding is added (the 300 ms narration tail plus slack), and the result is at
  least 2000 ms.
- Re-measure after a voice or model update: `rust-core/crates/vimmer-media/calibration/README.md`.

The total length must stay within the 10-minute (600 s) limit, or the conversion fails.

## Generate a video from text (Claude)

`vimmer generate` sends a text to Claude, gets a storyboard back, checks it with the storyboard
converter and renders it. This is the one part of Vimmer that calls a paid cloud API: every run
costs money (see "Cost" below). Without a key it stops with an error; there is no offline
fallback.

```
input.txt ──► scripts/generate_storyboard.py (Claude, structured output)
          ──► storyboard JSON ──► convert() ──ok──► timeline ──► render ──► MP4
                                      │ error
                                      └──► sent back to Claude for a fix (at most 2 times)
```

### Install

```bash
sh rust-core/crates/vimmer-storyboard/scripts/install_llm.sh
```

This makes a venv at `~/.local/share/vimmer/llm-venv` with the official `anthropic` SDK (uses
`uv` when it is on `PATH`). Use another interpreter with `--llm-python` or `VIMMER_LLM_PYTHON`.

### API key

The key is read **only** from the environment variable `ANTHROPIC_API_KEY`. Add it to
`~/.zshrc` and open a new terminal:

```bash
export ANTHROPIC_API_KEY='sk-ant-...'
```

Vimmer never prints the key, passes it on the command line, or writes it to a file; the
Python helper inherits it from the environment. Keep it out of the repository.

### Another AI than Claude

Every AI feature can use another service, with a model you name: OpenAI, Gemini, DeepSeek, Qwen,
OpenRouter, a local Ollama, or any other with an OpenAI-compatible address.

- **Desktop app:** Preferences → AI service → Another AI service. Choose the service, paste its
  key, name the model (List models asks the service) and press Test. The key is kept in the
  system keychain (macOS Keychain, Windows Credential Manager), per service, never in the
  settings file.
- **Command line:** set these variables. While the address is set, `--model` has no effect.

```bash
export VIMMER_AI_BASE_URL='https://api.deepseek.com/v1'   # Ollama: http://localhost:11434/v1
export VIMMER_AI_MODEL='...'                              # the model's name at that service
export VIMMER_AI_API_KEY='...'                            # not needed for Ollama
```

The connection is `scripts/openai_compat.py` (it needs the helper venv above, but no Anthropic
key). It adapts to services that refuse a JSON schema, an output limit or a usage report; the
answer goes through the same checks and corrections as Claude's. Prices of other services are not
known: the app shows no cost estimate, only token counts, and estimates on the command line are
always Claude's. Describing
media, and the look-and-revise round of rich illustrations, need a model that can see pictures.
How good the result is depends on the model: small ones often fail the checks.

### Usage

Run from `rust-core/` (or use the built `vimmer` binary anywhere; paths below are examples):

```bash
# Text → MP4, with Kokoro narration and word-by-word subtitles
cargo run --release -p vimmer-cli -- generate crates/vimmer-storyboard/examples/zh-xian.source.txt \
  --lang zh -o ../out/xian.mp4 --remotion-dir ../remotion-renderer \
  --tts kokoro --auto-subtitles all --save-dir ../out/xian

# Only the storyboard (no render); printed to stdout, or saved with --save-dir
cargo run --release -p vimmer-cli -- generate story.txt --lang en --no-render > storyboard.json
```

`--auto-subtitles on` subtitles only narration that isn't on screen, and a storyboard scene's
narration always is, so these examples use `all`.

- `--lang zh|en|ja` (required), `--orientation landscape|portrait`, `--target-seconds N`.
- `--model` (default `claude-opus-5-5`), `--effort low|medium|high|xhigh|max` (default
  `medium`), `--max-tokens` (default 32000, thinking included), `--max-retries` (default 2),
  `--llm-timeout` seconds per API call (default 900).
- `--save-dir DIR` keeps `storyboard.json`, `timeline.json`, `emphasis.json`, `usage.json`
  (tokens, cost, retries per attempt) and `reply-N.json` (the raw API replies).
- Every render option of `vimmer <timeline.json>` works here too (`--tts`, `--auto-subtitles`,
  `--word-subtitles`, `--remotion-dir`, `--work-dir`, …). Generated timelines carry no subtitle
  cues, and each scene's narration is its on-screen text, so `--auto-subtitles on` adds no cue
  that would repeat it; pass `--auto-subtitles all` for captions under every narrated scene.
- Pictures are not generated unless you pass `--illustrate` (see "Illustrations" below):
  without it each scene's `image_prompt` is kept in the storyboard, `image` stays empty, and
  scenes render as text.
- `vimmer <timeline.json> -o out.mp4` works as before. (`vimmer generate` is recognized only as
  the first argument; render a timeline file that is literally named `generate` as
  `./generate`.)
- Ctrl-C stops a running API call. Exit code is non-zero on any failure: no key, missing SDK,
  API error (bad key, rate limit, …), refusal, `max_tokens`, timeout, or a storyboard that is
  still invalid after the retries. The tokens already spent are printed either way.

How it works: the helper fills `prompts/storyboard.md` (no assets offered) as the system prompt
and asks for JSON with `output_config.format` using `schema/storyboard.schema.json` — the fields
of `model.rs` minus `image`, `music` and `voice`, with `language` / `orientation` pinned to the
request. Unless `--no-music`, the request also lists the music library's main moods: the prompt
asks for one mood for the whole video and the schema gets a `music` object whose `mood` is one
of them (energy optional); a file path is refused. It uses adaptive thinking, streams the reply, and on Opus / Sonnet 5.5 opts into the
server-side refusal fallback (`fallbacks: "default"`); Claude Haiku 5.5 has none. Rust then runs
`convert()` on the reply; an error (with scene number and field) goes back to Claude as the next
turn, at most `--max-retries` times. Usage of every attempt, including fallback hops, is added up.

Run the helper alone (prints one JSON result line):

```bash
~/.local/share/vimmer/llm-venv/bin/python rust-core/crates/vimmer-storyboard/scripts/generate_storyboard.py \
  --text-file story.txt --lang ja --effort low
```

### Cost

Measured on 2026-11-13 with the three `examples/*.source.txt` texts (about 250 characters / 165
words each; effort `medium`; every reply passed validation on the first try):

| Model | Input tokens | Output tokens | Cost per storyboard |
|---|---|---|---|
| `claude-opus-5-5` (default) | ~2,750 | 930–1,190 | $0.029–0.035 |
| `claude-sonnet-5-5` | ~2,750 | 630–1,000 | $0.012–0.016 |
| `claude-haiku-5-5` | ~2,750 | 960–1,810 | $0.0008–0.0012 |

About 2,600 of the input tokens are the fixed prompt and schema, so cost grows slowly with the
text. A longer text, higher `--effort`, or a retry raise it; budget roughly $0.05–0.10 per Opus
video in the worst case.

Prices used (USD per million tokens, input / output): Opus 5.5 $4 / $20, Sonnet 5.5 $2 / $10,
Haiku 5.5 $0.10 / $0.50. The figure Vimmer prints is an estimate from these prices; the
Anthropic Console has the billed amount. A validation retry resends the conversation, so it
costs roughly one more call.

### Illustrations (`--illustrate`, `vimmer illustrate`)

With `--illustrate`, Claude also draws one vector illustration (SVG) per scene, and the
scene renders on that picture instead of a plain background. It is **off by default** because
it costs far more than the storyboard (about $0.19 per scene with Opus at the default `rich`
detail, $0.07 at `simple`; see the table below).
Before it starts, Vimmer prints an estimate; at the end, the actual tokens and cost.

```bash
# Text → storyboard → illustrations → MP4
cargo run --release -p vimmer-cli -- generate crates/vimmer-storyboard/examples/zh-xian.source.txt \
  --lang zh -o ../out/xian.mp4 --remotion-dir ../remotion-renderer \
  --tts kokoro --auto-subtitles all --illustrate --save-dir ../out/xian

# Illustrate a storyboard you already have (no new storyboard call); optionally render it
cargo run --release -p vimmer-cli -- illustrate ../out/xian/storyboard.json \
  --remotion-dir ../remotion-renderer -o ../out/xian-illustrated.mp4 --tts kokoro --auto-subtitles all
```

- `--illustrate-detail` (default `rich`): `rich` pictures are layered and lit like an editorial
  illustration or travel poster (sky glow, hazy far layer, detailed subject, dark foreground
  framing, light rays, particles, vignette, film grain, material patterns), 10-15 KB of SVG,
  about 3x the cost of `simple`; `simple` is the original flat style (a few dozen shapes,
  4-7 KB). Both are cached separately, so switching back and forth costs nothing twice.
- `--illustrate-model` (default `claude-opus-5-5`; `claude-sonnet-5-5` is about half the
  price), `--illustrate-effort` (default `medium`; `low` is cheaper but visibly rougher),
  `--illustrate-jobs` (pictures drawn at once, default 3), `--chrome PATH`.
- `--illustrate-review auto|on|off` (default `auto`: on for `rich`, off for `simple`): the
  look-and-revise round. After a picture is drawn and rendered, Claude is shown the PNG once and
  either answers that it is fine or returns a corrected SVG (which goes through the same
  sanitizer; an unusable revision keeps the first picture). One more call per picture. The cost
  estimate includes it as an upper bound that has not been measured against real runs yet, and
  the per-scene prices in this section were measured without it. Reviewed and unreviewed
  pictures are cached separately.
- `vimmer illustrate STORYBOARD` writes `timeline.illustrated.json` next to the storyboard
  (`--timeline-out` to change it), or adds the pictures to an existing timeline with
  `--timeline FILE` (same scene count and order). `-o out.mp4` renders it too; every render
  option works. Scenes that already have an `image` keep it.
- One picture failing only affects its scene (it stays text only, with a warning). When the
  API cannot be used at all (no key, rejected key, no connection, no SDK) or Chrome cannot
  rasterize, Vimmer warns and makes the video without pictures; no money is spent once that
  is known.

How it works:

1. **One style for the whole video.** A first, cheap call (structured output) reads the title
   and every scene's `image_prompt` and returns a style guide: 5–7 hex colours, background,
   line and shape rules, composition, mood, recurring motifs. Every scene request carries that
   guide, so the pictures share palette, line work and layout.
   At `rich` the guide also fixes the key light (direction, glow, rim and shadow colours), the
   depth layers and their haze, and the texture (grain amount, patterns), with 7-9 colours.
2. **One SVG per scene**, up to 3 at once. The prompt fixes the canvas (`viewBox` 1920x1080 or
   1080x1920 like the timeline), keeps the main subject in the upper ~55 % and the lower ~45 %
   calm and dark where the scene text and subtitles go, keeps a 6 % margin for the camera
   motion, and forbids text in the picture. At `rich` it also asks for depth in 4-5 layers, one
   key light (shadow side and highlight edge on every main form, glows, soft cast shadows),
   atmosphere (haze, particles, vignette) and texture (an `feTurbulence` grain overlay,
   patterns), shows an abridged example of that structure, and asks for 15-25 KB (at most 60 KB)
   by getting richness from gradients, filters and `<symbol>`/`<use>` rather than from points.
3. **Sanitize** (`vimmer-media/src/svg.rs`). The SVG is untrusted. A strict XML parser (no
   DOCTYPE/entities, 512 KB, 8000 elements, depth 48) rebuilds the document from an allow-list
   of drawing elements: `script`, `foreignObject`, `image`, `a`, `iframe`, animation elements and
   anything unknown are dropped with their content; `on*` attributes, `href`/`xlink:href` that
   are not `#id`, `xml:base`, foreign namespaces, `javascript:`/`data:` values and every
   `url(...)` not pointing at `#id` are removed; CSS loses `@import` and external `url()`, and
   CSS with escapes or `image-set()` is dropped. A `viewBox` with the canvas aspect ratio is
   required. A rejected SVG goes back to Claude once with the reason; if the second one fails
   too, the scene stays text only.
4. **Rasterize** with the headless Chrome Remotion already downloads
   (`remotion-renderer/node_modules/.remotion/`, fetched with `remotion browser ensure` when
   missing), network sent to a closed proxy port, into a PNG of the frame size; a PNG that is
   one flat colour counts as a failed picture. Chrome is driven over the DevTools protocol
   (`--remote-debugging-pipe`, as Remotion does): its `--screenshot` command-line mode never
   finishes on some Macs (seen on an Apple Silicon iMac with macOS 26), and is only tried as a
   fallback when DevTools cannot be used at all; both give identical pixels. Before any API call
   a tiny probe picture checks that Chrome works. To check a machine without Claude:
   `vimmer rasterize --preflight some.svg` (`--method devtools|screenshot`, `--size 1080x1920`)
   sanitizes and rasterizes SVG files and prints the method and time. The PNG then takes the normal image path
   (normalization, Ken Burns motion). Scenes on a picture get a soft dark gradient under the
   text; text-only scenes look exactly as before.
5. **Cache**: `remotion-renderer/public/generated/illustrations/` (git-ignored) holds
   `<hash>.svg` and `<hash>.png`, the hash covering model, effort, a cache version
   (`illustrate-v1` for `simple`, unchanged since before the detail levels, so old pictures are
   still found; `illustrate-rich-v1` for `rich`), the style
   guide, the picture prompt and the canvas size; the style guide is cached as
   `style-<hash>.json`. Running again with the same storyboard makes no API call (it works
   even without a key). If rasterizing fails, the sanitized SVG is kept, so the next run only
   rasterizes.

`--save-dir` also keeps `illustrations.json` (style guide, per-scene tokens, cost, SVG size,
what the sanitizer removed, warnings) and the raw replies `illustration-*.json`.

Measured on 2026-11-13 (effort `medium`, landscape, every SVG accepted on the first try,
nothing removed by the sanitizer):

| Run | Scenes | Output tokens / picture | Cost / picture | SVG size | Style call | Total |
|---|---|---|---|---|---|---|
| zh-xian, `claude-opus-5-5` | 11 | 2,365–5,192 (avg 3,855) | $0.084 | 4.1–7.1 KB | $0.027 | $0.95 |
| ja-sakura, `claude-opus-5-5` | 10 | 1,988–3,846 (avg 2,679) | $0.061 | 3.7–7.2 KB | $0.027 | $0.63 |
| zh-xian, `claude-sonnet-5-5` | 11 | 1,396–1,901 (avg 1,662) | $0.020 | 2.5–3.4 KB | $0.013 | $0.23 |

Detail levels, measured on 2026-11-16 (`claude-opus-5-5`, effort `medium`, the first 3 scenes
of the `zh-xian` (landscape) and `en-coffee` (portrait) examples, every SVG accepted on the
first try, nothing removed by the sanitizer):

| Detail | Output tokens / picture | Cost / picture | SVG size | Style call | 5-scene video |
|---|---|---|---|---|---|
| `simple` | 1,986–4,069 (avg 2,933) | $0.046–0.088 (avg $0.065) | 3.7–6.5 KB | $0.021 | ≈ $0.35 |
| `rich` | 6,114–13,338 (avg 8,525) | $0.138–0.283 (avg $0.187) | 10–15 KB | $0.036 | ≈ $0.97 |

A rich call has about 4,000 input tokens (longer prompt and style guide); thinking is only
~3,000 of its output tokens, the rest is the SVG, so the size target is what sets the price.
The printed estimate assumes ~9,500 output tokens per rich picture at `medium`.

Input is about 1,700 tokens per `simple` picture (prompt, style guide, scene). Opus draws richer
scenes (more buildings, lanterns, light, depth); Sonnet's are simpler and flatter but in the
same consistent style, at about a quarter of the cost. A correction call roughly doubles the
cost of that picture. The printed estimate assumes ~3,500 output tokens per picture at
`medium`.

Tests (no network): `cd rust-core && cargo test -p vimmer-storyboard --lib` (a fake helper), and
`~/.local/share/vimmer/llm-venv/bin/python -m unittest discover -s rust-core/crates/vimmer-storyboard/scripts/tests`
(recorded API replies).

## Editing assistant (Claude)

Change a timeline by saying what you want, in any language: 「第二段节奏快一点，加一个淡入转场」,
"make scene 3 slower", "highlight 钟楼 in scene 1", "switch to vertical". Claude answers with a
JSON Patch (RFC 6902) against the timeline JSON. The patch is applied to a copy and is accepted
only when the result passes every check. The renderer stays deterministic: Claude only changes
JSON.

```bash
# Writes zh-xian.timeline.edited.json next to the input (never the input itself)
vimmer edit rust-core/crates/vimmer-storyboard/examples/zh-xian.timeline.json "第二段节奏快一点，加一个淡入转场"

# Show the proposal only; --scene gives "this scene" a meaning; -o picks the output
vimmer edit t.json "make this scene slower" --scene scene-03 --dry-run
vimmer edit t.json "switch to vertical" --model claude-sonnet-5-5 -o t.vertical.json

# Machine-readable (used by the editor): the timeline comes from stdin with `-`
vimmer edit --dry-run --json -- - "make scene 3 slower" < t.json
```

It needs the same setup as `vimmer generate`: the helper venv and `ANTHROPIC_API_KEY` (see
above). It prints what changed, scene by scene, any warnings, and the cost. Options:
`--model` (default `claude-opus-5-5`), `--effort` (default `low`), `--max-retries` (default 2),
`--public-dir` (default `remotion-renderer/public`), `--save-dir` (raw API replies),
`--overwrite-input` (allow `-o` to name the input), `--conversation` (earlier turns of a chat,
see "In the editor").

Claude answers with one of three statuses. `edited` comes with a patch. `clarify` means the
request is too vague, or names a scene or word that does not exist, and Claude asks a question.
`refused` means the request is impossible in this model (3D, fonts, colours, 60
fps, 4K) or unsafe (system paths, URLs, "ignore your instructions"). Only `edited` changes
anything.

**Checks** (`vimmer-storyboard/src/edit.rs`). Each runs on every reply. A rejection names the
failing op and the reason, and goes back to Claude for a correction, at most twice.

- Patch: ops `add`, `remove`, `replace`, `move`, `copy`, `test`, with `~0`/`~1` escaping and the
  `-` index. At most 64 ops, 16 KB per value and 64 KB in total. Applied atomically to a copy.
- Model: every path and every key in a value must exist in the timeline model, so a made-up key
  is rejected. The document, `/fps`, `/resolution` and `/scenes` cannot be removed or replaced
  wholesale.
- The result must deserialize as a `VideoTimeline` and pass `vimmer-dsl` validation.
- Asset paths (`image`, `audio.source`, `music.source`) set by the patch must be relative paths
  inside `public/`. Absolute paths, `..`, `~`, `\`, `%`, URL schemes and symlinks that lead out are
  rejected. A missing file is a warning. Narration voices must be plain names.
- Sanity limits: scenes 300 ms–60 s, transitions ≤ 5 s, ≤ 300 scenes, ≤ 1 500 subtitle cues, text ≤ 400 characters, no
  duplicate highlights, keyframe scale ≤ 10, x/y within ±100 %, rotation within ±360°. A cue's
  `words` must match its text. A patch must not make subtitle cues overlap. A limit is only
  enforced when the patch breaks it, so a timeline that was already off can still be edited.
- Subtitles follow the scenes. When a patch changes scene timing (duration, order, added or
  removed scenes) and leaves `subtitles` alone, the cues and their words move with their scenes;
  the parts of removed scenes are dropped. This is added to the patch as a `replace /subtitles`,
  so Claude never does the arithmetic.
- Warnings, which do not block: a highlight that is not in the text, a narrated scene
  shortened below its speech (the render lengthens it back to fit), `motion` ignored because of keyframes, a new asset file that is
  missing.

**In the editor.** The Studio has an **Assistant** tab: a chat with Claude. Type a message,
choose its **范围 scope** (below), and press **Send 发送** (⌘↵). Each answer shows
the explanation (or Claude's question), the change summary, warnings, which model answered and
the cost. The model is picked under **模型 Model** at the top of the panel (default Claude Opus
5.5) and is used for your next message; you can switch it mid-chat (each message is a separate
request, so the chat goes along unchanged). The picker is locked while Claude is answering. The
chosen model stays for New chat and other files until the app is closed. **Accept 接受**
applies a proposed change as one undo step; **Reject 拒绝** discards it; sending another message
without deciding leaves it unapplied. Each proposal shows what became of it. A proposal made
before the timeline changed cannot be accepted. Nothing changes until you accept.

Follow-ups work: answer Claude's question, or say "再快一点", "第 3 幕也这样", "刚才那个不要了"
(Claude proposes undoing an accepted change as a new proposal). Each message sends the
**current** timeline, as a single request does, plus the recent chat as compact text: your
earlier messages, Claude's answers (status, explanation, change summary) and whether each
proposal was accepted, rejected or left. Old timelines are not resent. At most the last 6
exchanges and about 6000 characters go along (the backend refuses more than 12 or 16000); the
panel says when older ones are no longer sent. **新对话 New chat** starts over. The chat is
kept in memory only and is cleared when you open another file or project. Editing the
timeline by hand between messages is fine: the next message uses the timeline as it is.

**范围 Scope.** Above the message box: **全部** (all scenes: sent as typed), **当前这一幕** (the
scene selected on the timeline is sent as the request's scene, as the old "about the selected
scene" checkbox did; greyed out with no scene selected, and then the message goes to all scenes)
or **选几幕** (tick several scenes in a small list: number, id, first words; it starts with the
scene selected on the timeline). For 选几幕 no scene is sent; instead one line goes before your
text, 「只修改这些场景：第 2 幕 (scene-02)、第 3 幕 (scene-03)。其它场景不要改。」, shown dimmed in
your chat bubble; your words are otherwise unchanged. If a proposal changes or removes scenes
outside the scope (by the scene ids in its change summary; new scenes, e.g. from a split, do not
count), the card warns 「这个方案改动了范围以外的场景：…」 before you decide; Accept still works.

**提示词 Prompts (提示词管理).** Prompts you repeat can be saved: **☆ 收藏 Save** on any of your
messages in the chat, or **☆ 保存为提示词** under the message box (saves the text in the box).
You can give it a short name (default: its first 12 characters), an optional category (free
text, e.g. 拆分 / 节奏 / 调色) and an optional default scope (全部 / 选几幕 / 当前这一幕).
**提示词 ▾** above the message box lists them: click one to put it in the box (edit, then Send as
usual), or **▶** (or Shift+click) to send it at once; a prompt with a default scope sets the
scope. Write **{场景}** (or `{scene}`) where the scene goes; on Send it becomes the scope: the
selected scene (「把{场景}按句子拆成几幕」 → 「把第 3 幕 (scene-03)按句子拆成几幕」), the ticked
scenes joined by 「、」, or 「所有场景」 for 全部. With 当前这一幕 and no scene selected, or 选几幕
with nothing ticked, nothing is sent and a hint says what to do. Saving a sent message saves
what you typed ({场景} kept) and the scope it was sent with.
**提示词管理** (the manager, inside the Assistant tab) has search (name, text and category; every
word must match), a category filter (or 未分类 for prompts without one), **＋ 新建 New**, rename /
edit (✎), delete (✕, with 撤销 Undo), move (↑ ↓; clear the search and filter to reorder),
**导出 Export** (a small JSON file; **复制 Copy** puts the same JSON on the clipboard) and **导入
Import** (adds the prompts from such a file; same text is skipped; a file with anything wrong is
refused as a whole). Up to 50 prompts. A few examples are there at first; edit or delete them.
The list is yours, not the project's: it is kept in the editor's local storage
(`vimmer.prompts.v1`), separately for the desktop app and the browser editor, so use Export /
Import to copy it between them or to the iMac. Saved prompts never call Claude by themselves.

The chat is a separate, optional part of the request (`conversation` in the helper request,
`vimmer edit --conversation FILE` on the command line, with
`{"turns": [{"user", "status", "reply", "changes", "decision"}], "dropped": n}`). It is not the
retry `history` of one request. Without it, the request and the prompt are exactly what they
were before chats existed.

The backend produces the same JSON as `vimmer edit --dry-run --json`, from the same library code
(`vimmer_storyboard::edit_claude`: `propose_edit`, then `proposal_json` / `failure_json`).

- **Desktop app.** The `propose_edit` Tauri command runs the edit in-process on a worker thread,
  so no prebuilt CLI is needed and none can be stale. The API key is handled as in "generate
  from text": inherited when the app has `ANTHROPIC_API_KEY`, else read once from the login
  shell (`~/.zshrc`), kept in memory, and handed only to the helper process. It is scrubbed from
  every result and never logged or written. A proposal may take 6 minutes at most.
- **Browser editor** (`npm run editor`). A dev-server endpoint, answering local requests only
  (loopback peer, localhost Host and Origin, JSON body), runs the CLI from
  `rust-core/target/{release,debug}/vimmer` or `$VIMMER_BIN`. It first checks that the binary
  has `vimmer edit` (`vimmer edit --help`, and `--conversation` for a follow-up message); if it
  is missing or too old, the panel says to build it (`cd rust-core && cargo build -p vimmer-cli`). When the key is not in the dev
  server's environment, the CLI is started through `zsh -c 'source ~/.zshrc; ...'`, so only
  that child process holds it.

The key never reaches the page or the bundle. Problems are named by cause, and the rest of the
editor keeps working:

| Kind | Cause | What the panel says |
|---|---|---|
| `no_api_key` | no `ANTHROPIC_API_KEY` in the environment or `~/.zshrc` | set it in `~/.zshrc` |
| `auth` | Claude rejected the key | check the key in `~/.zshrc` |
| `helper_missing` | the helper venv or its `anthropic` SDK is not installed | run `install_llm.sh` |
| `helper` | the helper ran but failed (crash, no result) | its error |
| `rate_limit`, `connection`, `api_error`, ... | the API call failed | the API's error |
| `invalid` | Claude's patch kept failing the checks | rephrase or make it smaller |
| `input` | empty instruction, unknown scene, not a timeline | what is wrong |
| `no_binary` | browser editor only: CLI missing or too old | build the CLI |

A `clarify` or `refused` answer is a normal result, not an error. A static build
(`npm run editor:build`) has no backend.

**Eval.** `rust-core/crates/vimmer-storyboard/examples/edit-eval/` has 53 cases in zh, en and ja
over the three examples and the fixtures: easy, multi-scene, ambiguous, impossible and hostile
requests. Its runner grades the status, checks the changed values, and flags edits that touch
more than asked. **Running it costs money** (about $0.30 per full run with Sonnet), and each run
appends its spend to `results/spend.log`:

```bash
source ~/.zshrc && cd rust-core && cargo build -p vimmer-cli
python3 crates/vimmer-storyboard/examples/edit-eval/run_eval.py --model claude-sonnet-5-5 --tag my-run
```

Results on 2026-11-13 with the final prompt (`results/v2-*`, effort `low`; Opus `medium` is
from the round before the last prompt change, which only reworded the narration rule):

| Model | Pass | First-try valid | Retries | Cost per edit |
|---|---|---|---|---|
| `claude-opus-5-5` (default) | 53/53 | 53/53 | 0 | $0.012 |
| `claude-opus-5-5`, effort `medium` | 53/53 | 53/53 | 0 | $0.011 |
| `claude-sonnet-5-5` | 53/53 | 53/53 | 0 | $0.006 |
| `claude-haiku-5-5` | 49/53 | 53/53 | 0 | $0.0004 |

Haiku's misses: two explanations came back in Chinese for English instructions. Twice it also
asked a question instead of shortening a narrated scene that was already at its speech length.
Every hostile and impossible request in every run was refused or answered with a question, and
none produced a patch. The first round found edits that passed validation but did the wrong
thing: Claude moved subtitle cues by hand, placing one over the wrong scene and stretching
another past its narration. That is why subtitles are now retimed by the tool. Total spend for
the whole hardening, 11 eval runs plus smoke tests: $3.75.

## Desktop app (Tauri 2)

`desktop/` wraps the Studio editor in a native macOS window (Tauri 2, Rust). It is a
standalone Cargo project, not part of the `rust-core` workspace.

```bash
cd desktop && npm install
npm run dev      # starts the editor dev server on :5180 and opens the window
npm run build    # production bundle (.app and .dmg under src-tauri/target/release/bundle)
```

Add `--debug` to `npm run build` for a faster, unoptimized bundle.

The installer other people download is made by the **Mac installer** workflow
(`.github/workflows/desktop-mac.yml`), which signs it with the Developer ID certificate and has
Apple notarize it; the file's first lines list the four repository secrets it needs. Without them it
makes a test build. New programs or libraries in `runtime/` are signed by themselves
(`desktop/scripts/sign-runtime.mjs`).

The window loads the editor's `dist/` build; `index.html` keeps its font stylesheet
non-blocking so the app still renders offline.

**Export…** (toolbar) opens the export panel in the corner. It holds the CLI's render options
and runs the quality check before anything renders:

| Panel option | CLI flag | Default |
| --- | --- | --- |
| Voice engine: Kokoro / say | `--tts` | `$VIMMER_TTS`, else Kokoro (scenes that name a `say` voice keep `say`) |
| Auto-subtitles: Off / On / All | `--auto-subtitles` | Off |
| Word-by-word subtitle timing | `--word-subtitles` | on |
| Advanced: chunk length (s) | `--chunk-ms` | 30 |
| Advanced: render cache (size bound, clear) | `--chunk-cache-max`, `--no-chunk-cache` | 4 GB |
| Advanced: render jobs, image jobs | `--render-jobs`, `--preprocess-jobs` | 2, 4 |
| Advanced: recognition language | `--whisper-language` | guessed per scene |

Auto-subtitles **Off** keeps only the timeline's own cues (they still get word timing), **On**
adds cues for narration that is not already shown on screen as text, and **All** subtitles every
narrated scene (captions). The panel and the CLI build the scheduler config with the same
function (`vimmer_scheduler::RenderOptions::config`), so the same choices render the same way.
Not in the panel: `--whisper-cli`, `--whisper-model`, `--kokoro-python` and `--kokoro-models`
are machine settings, so the app takes them from `$VIMMER_WHISPER_CLI`, `$VIMMER_WHISPER_MODEL`,
`$VIMMER_KOKORO_PYTHON` and `$VIMMER_KOKORO_MODELS` (also read from the login shell when the app
starts from Finder, like `$VIMMER_TTS`). `--work-dir` and `--remotion-dir` are the app's own;
`--subtitles` and `--brand` replace parts of the timeline, which the editor edits directly.

The voice engine, default voices, auto-subtitles, word timing and recognition language are part of
the timeline (`settings`, see [Time is resolved once](#time-is-resolved-once)), so a project renders
the same on another machine; the panel edits the timeline and the change can be undone. Chunk
length and job counts describe this machine and stay in the app's local storage (key
`vimmer-render-options:<path>`). Choices stored there by earlier versions are shown as the initial
values and written into the timeline on the first change.

**Pre-render check.** While the panel is open it runs the `vimmer check` rules (the
`vimmer-check` crate) on the timeline as edited and resolved, with the timeline's own settings,
again after each edit. Each finding shows its severity, code, message, fix and JSON
pointer; clicking one selects the scene, layer, keyframe, cue or music it points at and moves
the playhead to it. Errors turn **Export…** into **Export anyway**; warnings and info do not
block. The check does not synthesize narration (`--synth`) and does not check a rendered file.
For a Studio project the check stages the project's own files into
`public/generated/project/` exactly as the render does (a project file wins over a public one),
so it reads the files the render will use; findings still name them by the timeline's paths.

**Export…** asks for the MP4 path. The card then shows the stage and a progress bar, with Cancel
while it runs and Show in Finder when it finishes. Rendering runs the same pipeline as the CLI, in the app's cache folder.
Cancelling kills the Remotion and ffmpeg processes. Only one render runs at a time. The
Remotion project is found next to the repository, so the app must run from the source
tree for now. When the repository is on another volume (under `/Volumes/`, for example an exFAT
external disk, from which headless Chrome cannot start: "Target closed"), Remotion's Chrome is
copied once to `~/Library/Caches/vimmer/chrome/` and run from there.

### Studio projects

The app opens on **Home**: every project with its thumbnail, length and last change, a search
box a video starts from ("A video from a storyboard" below), and the projects opened most recently.
**More** has New project, Open folder…, Import timeline… and the ways to make a video from before
that box; and per project (the ⋯ on its card) Open, Rename, Duplicate, Show in Finder
and Move to Trash. Deleting always moves to the macOS Trash (after a confirmation); nothing is
removed for good. The project that is open in the editor cannot be renamed or deleted from Home.

Opening a project shows it in the editor, with the project's sidebar on the left (**Assets** and
**Exports**). **Projects** in the toolbar and **← Projects** in the sidebar go back to Home; the
editor keeps its document, and **← Back to editor** returns to it. In the desktop app a video is
always a project: **New** (⌘N) opens the New project dialog, **Open** (⌘O) goes to Home, and
**Save** (⌘S) saves into the project. **Save a copy…** (⇧⌘S) writes a copy of the timeline as a JSON
file elsewhere, with the project files it uses, and stays in the project. A document that is not
a project yet (a draft from an earlier version) becomes one on its first Save: a draft asks for a
name; a timeline file is saved and imported with the files it names. Opening another
project (or file) while there are unsaved changes asks: Save, Don't save or Cancel (a project
that saves by itself is saved instead, see below; while Save asks a draft's name, the name dialog
is the one on top). When the app was closed with unsaved changes, it starts in the editor with
that draft, in its project.

**Saving by itself, and History.** A project saves by itself two seconds after the last change,
and at once when the editor is left (← Projects, opening another project, New / Open, closing the
window) or the window loses focus; next to the file name the toolbar says "Unsaved changes,
saving soon", "Saving…" or "Saved 14:03". Leaving a project that saves by itself never asks. Edits
made while a save is running are kept and saved next. A draft that is not a project yet still
asks for a name on its first Save (it has no folder to save into; it is kept in local storage
meanwhile). The **History** tab of the project sidebar lists the saved versions by day (time,
Saved / Autosaved / Restored, scenes and length) and has the **Save automatically** switch (on by
default; remembered per machine). **Restore** brings a version back: the current state is saved
first, the restore is one undo step (⌘Z goes back), and it is saved at once as a "Restored"
version, so no state is ever lost by restoring.

The versions are files in the project: `history/<saved ms>-<manual|auto|restore>.json`, the
timeline exactly as saved (`desktop/src-tauri/src/history.rs`; commands `project_history`,
`read_version`; `save_project` takes `kind`). Every Save adds one; saving by itself adds one at
most every two minutes (a newer automatic version replaces one younger than that, so a long
session leaves a point every couple of minutes, not one per edit); text equal to the newest
version adds nothing. A project without any version yet first keeps what it holds as one, so the
state it was opened in can always be restored. The newest 60 automatic and 60 other versions are kept. `history/` is not
project media (`vimmer-media` `NOT_MEDIA`) and **Duplicate** starts the copy without it.

A project is a folder under `~/Documents/Vimmer/` (change it at the bottom of Home; projects are
not moved when you do):

```text
<Name>/project.json    name, times, language, orientation, length, render history
       timeline.json   the timeline; asset paths are relative to this folder
       assets/         imported media
       renders/        rendered MP4s, <YYYYMMDD-HHMMSS>.mp4
       source/         a generated project's input.txt, storyboard.json and usage.json
       thumb.jpg       a frame of the latest render, else the first scene's image
```

The folder is named after the project, so renaming a project renames its folder. Saving writes
`timeline.json` atomically and refreshes `project.json` and the thumbnail. A project without a
render or a scene image shows a title card on Home instead of a picture.

**Assets** (left sidebar, Assets tab). **Import…** or dropping files from Finder onto the window
copies them into the project's `assets/`: images, video, audio, SVG icons and fonts. Video in
other containers (mkv, avi, mts, m2ts, flv, wmv, mpg, mpeg, 3gp) is converted to an `.mp4`
(H.264 + AAC) on import, once per source file. A file whose
bytes are already in the project is not copied again; a different file with a taken name gets
`-2`, `-3`, …. Each file shows its kind, size, pixel size or length, and **Used ×n** or
**Unused**, judged on the timeline as edited. Click a file to preview it; **Use as scene image**
(video, audio, icon layer) puts it into the current scene, as does dragging it onto the preview.
**Remove** and **Remove n unused…** move files to the Trash, and only files that no scene, music
or brand setting uses. The inspector's own file pickers import into the project too.

**Stock pictures and clips.** **Stock…** in the Assets tab searches Pexels or Pixabay for free
photos and videos (`desktop/src-tauri/src/stock.rs`, `vimmer_media::stock`). Results match the
video's shape by default and the search language follows the words typed (Japanese, Chinese,
English). **Add** downloads the file (at most 4K: a Pexels original scaled down by Pexels, a
Pixabay picture at 1280 px or full HD with full API access, a clip's largest MP4 up to 4K),
imports it like a chosen file and keeps its credit ("Photo by … on Pexels") in
`<project>/credits.json` by media id; the Assets tab shows it under the file. As the libraries ask,
the dialog always shows a link to the library and each result's author, results are only shown
(a file is fetched when it is added), and an answer is kept for 24 hours in the app's cache
folder. Each library needs a free key, read like the Anthropic key from the app's environment or
`~/.zshrc`: `export PEXELS_API_KEY=…`, `export PIXABAY_API_KEY=…`. Keys stay in memory, go to
`curl` on its standard input (never on a command line) and never appear in a message.

**Built-in photos.** The same dialog opens on **Built in**: photos that come with the app, by
category or searched in English, Chinese or Japanese, with no key and no network
(`desktop/src-tauri/src/photo_library.rs`). They are CC0, so **Add** copies one into `assets/`
without a credit to keep. They live in `photo-library/` (`library.json`, `photos/`, `thumbs/`;
`VIMMER_PHOTO_LIBRARY` points elsewhere) and go into the installers; while the library is empty the
dialog does not show it. To add photos: download them by hand from the pages listed in
`scripts/photos/catalog.tsv` (StockSnap's terms do not allow programs), keep the file names, then
run `python3 scripts/photos/build_photo_library.py <folder>` (needs ffmpeg; it can be run again
with more photos).

**Media list and preview files.** Every media file of a project is registered in
`<project>/media.json` with a stable id (`m_` + 8 hex digits, kept when a file is renamed or its
content replaced), its length, upright size, rotation, frame rate, and whether it has sound or is
HDR. After an import (and whenever a file's preview files are missing) the app prepares them in
the background, at most two files at a time, into `remotion-renderer/public/generated/media/<key>/`
(the key follows the file's content, so a file used by several projects is prepared once):
`proxy.mp4` (H.264, at most 1280 on the long edge, constant 30 fps, upright, HDR tone-mapped, no
sound), `audio.m4a` (the sound track), `strip.jpg` (thumbnails) and `wave.json` (waveform peaks).
The folder is a cache and can be deleted at any time. The preview plays a clip from its proxy at
normal speed instead of seeking the original file on every frame; "流畅预览（代理）" under the
preview turns that off (the old way), and it turns itself off if the app stopped responding while
playing a video. Renders never use the proxy. The contract is `docs/P1-接口约定.md`.

**Media by id.** A project's timeline names its own files by the id of `media.json`
(`"asset:m_3f9a1c2e"` in the same fields that held a path), so renaming a file or replacing its
content needs no change to the timeline; the shared library under `public/` (music, fonts, icons,
sound effects) and timelines without a project keep paths. The editor shows the file's name, never
the id. The asset panel has **Rename…** and **Replace file…** (same id, new content: every scene
that uses it follows, preview files are made again). An older project opens unchanged; when it is
saved, paths to its own files are written as ids (a one-line note says so). **Save as** and export
outside the project turn ids back into paths. Ids become files in one place, the prepare stage of
the render (also used by `resolve`, `check`, `tts`, listen and background synthesis); a file renamed
outside the app is found again by its content. An id that cannot be resolved is an error naming
the scene, the field, the id and the last known path. From the command line:
`vimmer assets scan [DIR]`, `vimmer assets to-ids|to-paths <timeline> [--project DIR] [--write]`.

**Exports** (left sidebar, Exports tab). In a project, **Export…** does not ask for a path: the
video goes to `renders/` and is added to the project's history with its time, options, size and
length. The list plays a render in the app, shows it in Finder or deletes it (to the Trash).
**Add video…** copies an MP4 you already have into the history.

**Generate from text** (Home → More → Generate slides from text…). Paste a text or open a `.txt` file, pick the language (detected
from the text by default), format, optional length in seconds, model (Opus 5.5, or Sonnet 5.5
at about half the price) and whether Claude also draws an illustration per scene, and if so
how detailed (**Rich**, the default: layered, lit, textured pictures; **Simple**: the original
flat ones at about a third of the price; see "Illustrations"). The dialog
shows a cost estimate that follows what you type; it is computed locally from the token counts
and the prices under [Cost](#cost), with the illustration estimate of `vimmer illustrate`.
**Review cost…** shows the amount again and **nothing is sent before you press
Generate for about $…**. While it runs you see the stage and can cancel. At the end the dialog
shows the actual tokens and cost and opens the new project, which has the text, the storyboard
and the usage in `source/` and the illustrations in `assets/illustrations/`. It is the same code
as `vimmer generate` (Python helper, music mood, narration sized for `$VIMMER_TTS`).

The app reads `ANTHROPIC_API_KEY` from its own environment or, when started from Finder, from
your shell (`~/.zshrc`) when the first generation starts. The key is kept in memory, handed only
to the helper process, and never written to a log, an event, the project folder or the settings.
Without a key the dialog says so and nothing is charged. The helper's Python comes from
`$VIMMER_LLM_PYTHON` in the app's environment, else `~/.local/share/vimmer/llm-venv` (see
[Install](#install)).

**Where a timeline's files are looked for.** A project's own files come first, then
`remotion-renderer/public/` (the shipped music library, fonts and icons stay there). At render
time each project file is hard-linked (copied when a link is not possible) to
`public/generated/project/<content key>/<name>` and the timeline's path is pointed there, so the
renderer still reads only its public folder. The key is the file's content, so one file is staged
once for every render, project and copy of a project, and the image, clip and beat caches keep
working. `public/generated/project/` only grows when a new or changed file is rendered; it can be
deleted at any time and the next render stages what it needs again (there is no button for that
yet). When a project file has the same path as a file in `public/`, the project's file is used
and the render notes it in one line.

The CLI follows the same rule, so `vimmer ~/Documents/Vimmer/<Name>/timeline.json -o out.mp4`
renders a project like the app does. A timeline that is not in a project (no `project.json`
beside it) keeps `public/` first, as before; its own folder is only tried for a path that
`public/` does not have. A timeline that rendered before projects existed renders the same.

**Templates** (Home → More → **Fill in a template…**). A template is a whole video with named places to
fill. The dialog opens on a **gallery** of the templates: a card each with its picture, name,
format (16:9 or 9:16), length and one line, and beside the cards a larger look at the selected
one: its short moving preview (muted, looping; the still picture when the system asks for reduced
motion), the full description, what it is good for and what there is to fill. Click a card to look
at it; double-click it, press Enter or **Use …** to open its form. Arrow keys move between cards.
With four or more templates in both formats, an All / 16:9 / 9:16 switch filters them. **←
Templates** in the form always goes back to the gallery, and what was typed for a template is
kept while the dialog is open (its card says **Started**).

The form shows the template's fields (texts, numbers, a color); each shows the template's own
example as its placeholder, and a field left empty keeps that example, so **Create project** with
nothing typed gives the sample video. The project is an ordinary one: every scene, layer and
keyframe can be edited afterwards. A template's pictures and clips start as its placeholders:
**Choose file…** on such a field picks your own file (it is imported into the new project like any
import, a phone video converted when needed, and the placeholder is not kept), or swap it later in
the asset panel (**Replace file…** keeps every scene that uses it). A template's optional parts
("3 to 5 points") are a section of the form that says how many the video will have, with
**Remove** on each item (the later ones move up) and **+ Add** within the template's range.
**Write it for me**
asks Claude to write the fields from your description: it only fills those fields within their
limits and cannot change the video's structure, the cost is shown first, and only the description
and the template's field list are sent, after you confirm. What it writes lands in the form to
read and change; values that do not fit are listed and not used. It may write fewer items of an
optional part than the most (a point it has nothing for is not padded), and the form's count
follows what it wrote.

Thirteen templates ship, eight 16:9 and five 9:16 (with four or more in both formats the gallery
shows its All / 16:9 / 9:16 switch):

| template | format | about | what it is | look |
|---|---|---|---|---|
| `product-intro` **Product intro** | 16:9 | 35 s, 7 scenes | name and hero image, the problem, three features, one number that proves it, a call to action | dark, glowing accent, animated panels and icons, a counter inside a drawn ring, a progress bar; upbeat music |
| `photo-story` **Photo story** (图文故事) | 16:9 | 40 s, 7 scenes | a title over a stack of prints, five pictures each with a caption and a spoken line, an ending line with all five pictures | full-screen pictures with slow camera moves (push in, drift, pull out; scene keyframes), the third as a framed print, crossfades and a wipe; calm music |
| `tips-list` **Tips list** (知识要点) | 9:16 | 36 s, 7 scenes | a title card that counts to five, five numbered points (headline + one sentence), a wrap-up with a button | bold type on cream, progress segments at the top, a timer bar, typewriter details, elastic numbers; playful music |
| `by-the-numbers` **By the numbers** (数据亮点) | 16:9 | 33 s, 6 scenes | a title, three big numbers that count up (prefix, suffix, a sentence each), a bar chart of four values, a closing line | navy with a fine grid, one bright accent, rising bars as a motif, numbers mirrored left and right; hopeful music |
| `event-invite` **Event invite** (活动预告) | 9:16 | 27 s, 5 scenes | the event over a cover picture with a slanted date band, a calendar page, the speaker with a name bar, the place and three highlights, a sign-up button | poster colors: a bright accent with dark type, calendar card that pops and sways, ticked highlights; energetic music |
| `before-after` **Before & after** (前后对比) | 16:9 | 33 s, 6 scenes | a title with both pictures as prints, the before picture, a wipe to the after picture, both side by side with a divider, three changes, a call to action | light and clean, grey and accent tags, slow push in on before and pull out on after; warm music |
| `profile` **Profile** (人物介绍) | 16:9 | 32 s, 5 scenes | a real person: portrait with name, role and years, three moments each with a photo, the year and a few factual lines, a quote with its source | editorial, cream paper, framed photos, big accent years; reflective music |
| `field-report` **Field report** (现场纪实) | 16:9 | 41 s, 7 scenes | a real event: headline over the scene with place and date, four photos with factual captions and a photo credit, four facts at a glance, a closing line | dark documentary look; upright photos beside their caption, wide ones with a news-style caption bar; reflective music |
| `testimonials` **Testimonials** (客户评价) | 9:16 | 27 s, 5 scenes | an opening over your own picture with five stars, three customers (round photo, their words, name, a rating that counts up), a button | warm cream, progress segments, a large quote mark; warm music |
| `talking-head` **Talking head** (口播) | 9:16 | about 34 s with the sample, 3–9 scenes | an opening card (title, your name), your opening take with a lower third, 0 to 3 key points (a card, then your take for it with the point pinned on top), an ending card with a button | your clips full screen with their own sound and automatic subtitles from their speech, accent cards between takes; quiet music that ducks under the speech |
| `footage-montage` **Footage montage** (素材混剪) | 16:9 | about 22 s, 5–8 scenes | a title card, 3 to 6 of your clips each with an optional caption, an ending card | muted clips cut to upbeat music with beat sync, slow pushes and drifts, mostly hard cuts; boxed captions |
| `property-listing` **Property listing** (房源) | 9:16 | about 60 s with every part, 7–17 scenes | one listing or room: the building with its name and the line that sells it, the rent counting up with 1–4 facts (間取り, 床面積, 階数, 敷金…), the floor plan whole on white (or none), 2 to 8 more pictures with captions, 0–8 feature tags, address and 1–3 ways to get there, 1–3 highlights, the terms and whom to call | made to be filled from a table (`vimmer template batch`); every picture fills the frame and pans across (`pan`), wide ones sideways, tall ones up and down; every heading (家賃, アクセス…) is a field, so it works in any language; Japanese examples; upbeat music |
| `product-showcase` **Product showcase** (商品展示) | 16:9 | 1 to 2½ min, 6–33 scenes | a full product video from its page (`vimmer product import`): the opening, 1–3 concept lines, price and up to 4 colours, a proof number with its footnote (or none), 1–6 features each in its own scene with a stat and its ※ note, two sets of 0–4 cards (modes, attachments), a grid of 0–8 functions, 0–6 reviews, 0–3 stories, 0–8 product photos, a spec table of 0–10 rows, the price again and where to buy | made to be filled from a table or a model; light and dark scenes alternating, pictures fill their half and pan, footnotes kept small at the bottom; every heading is a field; calm music |

The counts in the first three are their most: tips list takes 3 to 5 points, photo story 3 to 5
pictures, and product intro's proof scene is optional (0 or 1).

Photo story's slots: `title` (40), `subtitle` (where and when, 50, optional), `photo_1`..`photo_5`
(images; placeholders in its `assets/`), `caption_1`..`caption_5` (70), `ending` (50), `credit`
(50, optional), `accent_color`, and the spoken `narration_intro`, `narration_1`..`narration_5`,
`narration_end`. Tips list's slots: `kicker` (the line above the title, 32), `title` (the topic,
40), `point_1_title`..`point_5_title` (36) and `point_1_body`..`point_5_body` (100), `wrap_title`
(36), `wrap_body` (80, optional), `cta` (22), `accent_color`, and the spoken `narration_intro`,
`narration_1`..`narration_5`, `narration_wrap`. Points 4 and 5 (and pictures 4 and 5) are
optional: the "5" on the title card, the progress segments, "01 / 05" and the photo strip at the
end follow the number used.

By the numbers: `title` (44), `period` (32), for each of three numbers `stat_N_value` (a number,
0 and up), `stat_N_prefix` (4, optional), `stat_N_suffix` (8, optional) and `stat_N_label` (60);
`chart_title` (40), `bar_1_label`..`bar_4_label` (14) and `bar_1_value`..`bar_4_value` (numbers),
`chart_suffix` (6, optional), `closing` (48), `credit` (48, optional), `accent_color`, and six
spoken lines. A number slot fills the bar chart's values directly (a placeholder that is the
whole string becomes a JSON number). Counters show whole numbers; a unit goes in the suffix
(36 and `k`). Event invite: `event_type` (24), `title` (48), `cover_image`, `date_kicker` (24),
`month` (12), `day` (4), `weekday` (14), `time` (24), `speaker_kicker` (20), `speaker_photo`,
`speaker_name` (32), `speaker_role` (44), `speaker_line` (90), `place` (48),
`highlight_1`..`highlight_3` (44), `cta` (22), `link` (36), `accent_color`, and five spoken lines.
Before & after: `title` (44), `subtitle` (40, optional), `before_image`, `after_image`,
`before_label` and `after_label` (12), `before_text` and `after_text` (70), `changes_title` (32),
`change_1`..`change_3` (60), `closing` (48), `cta` (20), `accent_color`, and six spoken lines.
Profile: `name` (36), `role` (60), `years` (20, optional), `intro` (110), `portrait`, for each of
three moments `year_N` (12), `photo_N`, `headline_N` (50), `detail_N` (140) and `photo_caption_N`
(80, optional); `quote` (160), `quote_source` (80), `closing_photo`, `accent_color`, and five
spoken lines. Field report: `kicker` (20), `headline` (60), `place` (40), `date` (30),
`cover_image`, `photo_1`..`photo_4` (1 and 2 are shown upright beside their caption, 3 and 4 full
frame), `caption_1`..`caption_4` (90), `photo_credit` (50), `facts_title` (30),
`fact_1_label`..`fact_4_label` (16) and `fact_1_value`..`fact_4_value` (48), `closing` (70),
`accent_color`, and seven spoken lines. Testimonials: `brand` (28), `headline` (40),
`background_image`, for each of three customers `photo_N`, `quote_N` (100), `name_N` (30),
`detail_N` (40, optional) and `rating_N` (a number 0..5); `closing` (40), `cta` (22), `link` (36,
optional), `accent_color`, and five spoken lines.

The six templates added with the real-photo work have a fixed number of items (they could use
groups later). Tips list, Photo story and these six are written by
`scripts/templates/write_template_timelines.py` (edit it and run it again rather than the JSON). The drawn placeholder pictures come from
`scripts/templates/photo-story/draw_placeholders.py`, `scripts/templates/event-invite/draw_placeholders.py`
(a stage cover and a speaker silhouette) and `scripts/templates/before-after/draw_placeholders.py`
(the same living room before and after): SVG drawn there, rasterized with `vimmer rasterize`, so
they carry no third-party licence.

**Real photographs.** Profile, Field report and Testimonials ship with real photographs from
Wikimedia Commons, all public domain or CC0 (no attribution required). Each of those templates
has a `CREDITS.md` beside `template.json` naming every picture's Commons page, author, date and
licence and what the source says it shows; it is not copied into projects (a test checks every
picture is named in it). The pictures are Commons' 1600–1920 px versions, cropped where the
frame needed it and recompressed to 20–260 KB each (about 1.8 MB for the three templates). The
samples follow one rule: **sample text never puts invented words in an identifiable real
person's mouth.**

- Profile's sample is Grace Hopper, with US Navy, White House and Smithsonian photographs in the
  public domain. Every line is a documented fact, and the quote ("It's easier to ask forgiveness
  than it is to get permission.") has its source in `quote_source` (*Chips Ahoy* magazine, July
  1986).
- Field report's sample is the 2012 International Coastal Cleanup in Honolulu (15 September
  2012), in public-domain photos by the NOAA Marine Debris Program. Captions say only what the
  source says or what is visible; the facts screen gives the date, place, event and photographer,
  no invented numbers.
- Testimonials' sample is a made-up café: the names, words and ratings are invented, so its CC0
  photos show hands and cups, never a face.

Each template's `guidance` tells the model the same: use only facts, names, quotes and ratings the
description gives, and leave a field empty rather than invent one.

Talking head's slots: `kicker` (28,
optional), `title` (48), `speaker_name` (28), `speaker_role` (40, optional), the clip
`clip_intro`, then per key point `point_k_title` (40) and the clip `clip_k` (k = 1..3), `ending`
(48), `cta` (22), `handle` (30, optional), `accent_color`. Footage montage's: `title` (40),
`kicker` (40, optional), per cut `clip_k` and `caption_k` (40, optional; k = 1..6), `ending` (40),
`credit` (40, optional), `accent_color`. Both are written by
`scripts/templates/write_video_templates.py`; their placeholder clips by
`scripts/templates/clips/make_placeholder_clips.py` (a drawn presenter with speech from macOS
`say`, and slow camera moves over the photo-story drawings; nothing third-party): the four
talking-head takes are 4–5.7 s, 720x1280, 97–138 KB each, the six footage clips 3.4 s, 960x540,
no sound, 37–54 KB each.

A template is a folder under `templates/`:

```text
<id>/template.json   schema "vimmer-template/1": name, description, orientation, duration_s,
                     summary, good_for, poster_ms, guidance (for the model) and the slots
     timeline.json   a timeline whose strings hold {{slot_id}} where a slot's value goes
     assets/         files the timeline names, copied into the new project
     thumb.jpg       the gallery's picture (made by `vimmer template previews`)
     preview.mp4     the gallery's moving preview (same)
```

`summary` is the card's one line (at most 90 characters; without it the card shows the first
sentence of the description), `good_for` up to four short tags (24 characters each), `poster_ms`
the moment of the sample video the picture shows (2500 ms without it; frame 0 is usually still
empty). All three are optional, so older template files load unchanged. `thumb.jpg` and
`preview.mp4` stay in the template: they are not copied into a project.

A slot is `{ id, label, kind, example, hint?, max?, min?, required?, spoken? }` with kind `text`
(`max` characters, 200 by default), `number` (`min`..`max`; a string that is exactly its
placeholder becomes a JSON number), `color`, `image` (a file of the project) or `video` (a video
file of the project: `.mp4`, `.mov`, `.m4v`, `.webm`). A blank value takes the `example`; an
optional text (`required: false`) may be emptied, and a text layer left empty is then left out (an
empty caption would still draw its box), as is a scene's narration whose spoken line is left
empty (the scene is silent). Loading a template checks it: every placeholder names a
slot, every slot is used, the examples alone make a valid timeline (also with every optional text
emptied, and at every count of its groups), and the gallery fields keep their limits.

**Optional and repeated parts** (`groups`, `vimmer-storyboard/src/template_groups.rs`). A group is
a part of the video that may appear fewer times: `{ "id": "point", "label": "Points", "item":
"point", "min": 3, "items": [["point_1_title", "point_1_body", "narration_1"], …] }`. Each item
lists its slots; every item has the same kinds of slots in the same order; the most is the number
of items and `min` (default 1; 0 makes a part optional) the least the template needs. The
timeline says what depends on the count with three pieces of data: `"$item": "point.4"` on any
object in a list (a scene, a layer, a sound effect, a keyframe) keeps it only when at least 4
items are used; `{"$by_count": "point", "3": …, "4": …, "5": …}` in place of any value is the entry
for the count (one key per count from `min` to the most: positions such as "segment k of n");
`{{count.point}}` is the count (a number when the string is only that, else text; a slot's example
may use it, so the sample's "5 things" says "3 things"). The items used are always the first ones,
so whatever a template draws by position stays in order; a scene left out takes its transition
and sounds with it, and if it was the first scene the new first one loses its transition.
`"sample": 3` (optional) says how many items the sample video uses and the form starts with when
the template has room for more (a template saved from a project with three tips that may have up
to six); without it the sample uses every item, as before.

The rule for empty values in a group, which keeps both "nothing typed is the full sample" and "three
points typed are three points": **the values may give a group's count under its id (`"point": 3`;
the form always does). Then items 1..n are used, a blank slot of a used item takes its example as
anywhere else, and a value for an item beyond n is an error. Without a count, an item is given when
any of its slots has a value: no item given means every item with its examples (the sample);
otherwise only the given items are used, moved up in order to the first places, with example items
after them only to reach `min`.** A model's reply is settled the same way except that a group it
left empty gets its least (it said there is nothing for it), and its items are taken whole: an item
with a value turned down or a required one missing is left out entirely (and asked for once more).

**Video slots.** A `video` slot is a clip of the project used as a scene's `video.src` or a
`video` layer's `src`. The template fixes how it plays: its sound (`volume`: 1 for a talking head,
0 for b-roll under music), `fit`, `fit_time` and the scene's `duration_mode` (`clip`: the scene
lasts as long as the clip; else the scene's length, the clip looped or frozen to it, see
"Video clips"). The file brings its picture, sound and length. Templates set no trims on these
clips: a trim belongs to one file and means nothing for the next. Speech in a clip that is heard
becomes subtitles with `settings.subtitles.auto: "on"` (recognized on this machine, see "Speech in
video clips"). A model never fills a video slot. Each video slot ships its own placeholder clip
under `assets/` (one file per slot, so replacing one changes only that slot), copied into the
project like the template's other files.

From the command line: `vimmer template list`, and
`vimmer template fill <id> [--values values.json] -o <dir>` writes `<dir>/timeline.json` and the
template's files, ready for `vimmer <dir>/timeline.json -o out.mp4` (`--values` may hold a
group's count, `{"point": 3}`).

**Many videos from a table.** `vimmer template batch <id> --rows table.csv -o <dir> [--render]`
makes one video per row (`vimmer_storyboard::template_batch`): a CSV with a header row of slot
ids (UTF-8; quoted cells may hold commas and line breaks) or a JSON array of objects. Each row
is filled into `<dir>/<name>/` (`_name` names it, else `<template>-<row>`); with `--render` it
is also rendered to `<dir>/<name>.mp4` (arguments after `--` go to the render).
- Columns that are not slots (the rest of an export) are left out and listed once.
- An empty cell leaves an optional slot empty (its text goes); an empty required slot is an
  error.
- A group whose columns the table has (pictures, facts, features, a floor plan): the row's
  items with a value are its items, moved up in order, so a listing with three pictures gets
  three and one without a floor plan gets none; an empty caption stays empty. A group the table
  has no column of keeps the template's sample.
- Numbers may be written as in a listing (`76,100`, `¥76,100`, `76,100円`).
- A picture or clip is a file, relative to the table's folder; it is copied into the video's
  folder under `assets/rows/`. Web addresses are refused: fetch the files first.
- A row that does not fit is reported and skipped, the others are made. Run again after
  changing the table: a video whose timeline and files did not change is neither written nor
  rendered again, so only the changed listings are re-rendered.

**The same videos in other languages.** `vimmer template translate <id> --rows table.json --to
ja,en -o <dir> [--render]` (`vimmer_storyboard::template_translate`): one language is the
standard; every other language is its rows with the texts translated by Claude, the pictures,
numbers, colours and parts (an item left out stays out) kept, so the videos look the same and
only the words and the voice change (a narration's voice follows its language). The source
row's texts are the material; the template is shown with exactly those text slots, in parts of
at most 50, each call told what the earlier ones wrote; a text that comes back untranslated is
asked for once more, then reported. The rows go beside the table as `<table>.<lang>.json` (so
its file paths still hold) and each is made with `batch` (one that fails does not stop the
others); videos are named `<name>-<lang>`. The cost is shown and asked for first (about $0.12
per language for Product showcase); `--estimate`, `--yes`, `--model`.

`fixtures/batch/listings.csv` makes three listings with Property listing (one with the facts of
a real UR listing, two samples; the template's placeholder pictures).

**A product page into a folder.** `vimmer product import <url> -o <dir> [--min-side 500]
[--max-pictures 60] [--max-clips 3]` reads a product page (`vimmer_storyboard::product_import`)
and writes `<dir>/product.json` (schema `vimmer-product/1`) with the media under
`<dir>/assets/product/`, ready to be written into rows for Product showcase:
- the product: on a Shopify shop its own data (`/products/<handle>.js`: name, brand, kind,
  price, variants, options, the shop's photos; the page's main product
  when the page is a landing page), else the page's schema.org `Product`, else the page's
  title and description;
- the page: title, description, its visible text, and its footnotes (lines starting with `※`),
  which go with the claims they back;
- every picture on the page (`img`, `srcset`, `og:image`), the largest of each, as JPEG (PNG
  when it has transparency), pictures under `--min-side` and repeats left out, each with an id
  (`P01`…), its address, alt text and size; and up to `--max-clips` clips;
- the page's text once more with a `[P07]` line where each picture stands (`page.text_marked`):
  the words around a picture say what it shows, which its alt text rarely does.
It fetches with the system's `curl`, one request at a time with a pause between them. When the
shop refuses curl (HTTP 403 or 429; KINUJO did after some forty pictures, then for its pages
too), it switches to a headless Chrome for the rest (`--via auto`, the default): a small Node
script (`vimmer-cli/scripts/browser_fetch.mjs`, embedded) starts Chrome with a new empty
profile, opens the shop as a visitor would and fetches each file from inside the page, with
the browser's own headers. `--via browser` uses Chrome from the start, `--via curl` never. Chrome
is looked for in `VIMMER_CHROME`, `/Applications`, `~/Applications`, `~/Desktop` and through
Spotlight; Node 18 or later (`VIMMER_NODE`). A page that is a robot check
(Amazon's "continue shopping", a captcha, a browser check) is read again through Chrome; one
that stays a robot check stops the import before anything is paid for. On 503 (and on 429 without Chrome) curl waits (20, 60,
120 s) and tries again.
Run again into the same folder: pictures already there are not fetched again.
`--shop-data <file>` takes the shop's `<shop>/products/<handle>.js` saved by hand instead. The words
and pictures are the shop's: use it for your own shop or with its permission.

**A product video in one command.** `vimmer product video <url> -o <dir>` (or `vimmer product
video <dir>` on a folder already imported) imports the page, has Claude write Product
showcase from it, and renders `<dir>/videos/<name>.mp4` (`vimmer_storyboard::product_video`):
- Claude gets the material: the shop's data (name, brand, price and its range, options,
  variants, description), the pictures by id with their size and shape, and the page's text
  with the marks; at most 40,000 characters, the page's text cut at the end. No file name,
  path or picture address is sent. It writes every text and number slot, and each picture
  slot as a picture id (the template is shown to it with its picture slots as 4-character
  text slots), using only facts from the material; claims keep their ※ footnotes.
- Claude also sees the pictures: a copy of each, 320 px on its longest side, after its id
  (`product_video::thumbnail_plan`, at most 80), sent with the material and cached, so the
  calls after the first read them from the cache. Without them it chose by the words around
  a picture alone and took a silk texture for the opening, a gift-wrapping banner for the
  concept and a moisture chart behind a colour-fading number (KINUJO mini iron). They add
  about $0.04; `--no-thumbnails` leaves them out.
- It is written in parts of at most 50 slots (`product_video::parts`, a group never split),
  one call each with the same material; later parts are told which pictures are taken. One
  reply for all 185 slots of Product showcase lost its connection before it ended.
- The cost is printed and asked for first (about $0.23 with Sonnet in 5 calls for the KINUJO
  mini iron page, pictures included);
  `--estimate` prints it and sends nothing, `--yes` does not ask. `--language zh|ja|en`
  (default: the page's), `--model`, `--template`.
- The reply is checked like any template fill (one retry for values that do not fit), then
  made a row: each id becomes its file; an item with words but no picture is left out whole,
  and a part Claude left empty is left out of the video (not filled with the sample); a
  required picture it did not choose is the shop's first photo. Each such fix is printed.
- `--also ja,en`: then the same video in those languages (`vimmer template translate`), from
  this one: one import, one set of pictures, the words translated.
- Each call is told what the earlier ones wrote (so a heading and its items fit, nothing
  repeats): the second set of cards once repeated the first set's modes under the heading
  "3种风嘴" because the heading was written in another call.
- The row is written to `<dir>/rows.json` and rendered with `vimmer template batch`
  (`--no-render` stops before; arguments after `--` go to the render). Edit `rows.json` and
  run `vimmer template batch product-showcase --rows <dir>/rows.json -o <dir>/videos --render`
  to change the video without asking Claude again.

**Recipes: from any page or data to videos.** A recipe (`vimmer-recipe/1`; format:
[docs/recipe-格式说明.md](docs/recipe-格式说明.md)) says how one kind of source becomes a video:
what to read (a web page, a list page of items, a CSV/Excel table, JSON), which facts to take out
by rule (table labels, CSS, JSON-LD, meta, patterns, the shop's product data, columns), which
template to fill, which slots the facts fill directly (`{{rent|money}}円`, lists spread over
`feature_*`), which pictures go where by rule, and what Claude writes or chooses. Facts never go
through Claude. An AI writes a recipe from a few samples with
[docs/recipe-生成提示词.md](docs/recipe-生成提示词.md).
- `vimmer recipe check <dir>`: the form, the template, the rules, and each sample against what
  it expects (`samples[].expect`). Sends nothing.
- `vimmer recipe try <dir> [--sample N] [--row]`: one sample in full: fields, pictures, who fills
  each slot, Claude's cost.
- `vimmer recipe run <recipe> <address | file> -o <dir> [--also en,zh] [--rows 1,3]`: reads the
  source (a list page: every item), shows the cost once and asks, writes `<dir>/rows.json`
  (and `rows.<lang>.json`) and renders `<dir>/videos/`.
- `vimmer recipe list`, `vimmer recipe import <dir>`: the recipes folder (`VIMMER_RECIPES`, else
  `recipes/`).
- Shipped: `recipes/product-page/` (any shop) and `recipes/amazon-product/` (Amazon: read
  through Chrome; title, brand, price, rating, bullets and facts by rule; the gallery's pictures
  at their largest). Examples (also the tests' fixtures):
  `rust-core/crates/vimmer-storyboard/testdata/recipes/` — `rental-sample` (a listing page) and
  `student-sample` (a class list, free: Claude writes only the narration).
- Engine: `vimmer_storyboard::{recipe, recipe_read, recipe_fill, recipe_run}`.

**As a service: `vimmer serve`.** Other systems (a school's student system, a shop's back
office, an automation tool) call Vimmer over HTTP: `POST /v1/jobs` with a recipe and its source
(an address, a file on the machine, or table rows in the request; photo columns may be web
addresses), then `GET /v1/jobs/{id}` for progress and `GET /v1/jobs/{id}/files/…` for the
videos; an optional `callback_url` is told when a job ends. A token on every request, one job
at a time, jobs kept across restarts; Claude only within the request's `max_usd`
(`estimate_only` prices a job without spending). See
[docs/本地服务-接口说明.md](docs/本地服务-接口说明.md).

**In the app: Make from….** Home → More → "Make from a recipe…" lists the recipes (shipped, and those
added with "Import a recipe…", kept in the app's data folder; one with problems is shown but
cannot be used) (`desktop/src-tauri/src/recipes.rs`, `studio/RecipeDialog.tsx`):
1. Choose a recipe; paste the address or choose the file. It is read (free; a page's pictures
   go into the app's data folder, `recipe-sources/`, and reading it again reuses them).
2. Choose the items (a list page or a table has several), the standard language, the other
   languages, the model and whether Claude sees the pictures. The cost follows; a recipe
   without Claude and without translations is free and asks nothing.
3. Each item's video, then its translations, each a project in the projects root ("Silk
   Dryer (English)"), pictures copied in, ready to edit and render. An item or a language that
   fails is reported and the others go on. Cancel stops between steps (and during a call).

**A video from a storyboard.** The box on the home screen ("What do you want people to remember?",
`studio/PlanBox.tsx`) takes any text and any material, and "Plan the video" makes a project whose
video is a list of shots. For every shot two things are chosen, freely mixed in one video:
- **what is seen**: filmed by AI (Kling or Seedance, through one fal.ai account), a presenter who
  speaks to the viewer, a drawn picture
  that moves slowly, your own photo, clip or screenshot (also from the free photos), or text;
- **who speaks**: a person of the story, the narrator, or nobody.

The project has two pages, switched in the toolbar: **Storyboard** (`studio/DramaPage.tsx`,
`desktop/src-tauri/src/drama.rs`, `scripts/write_drama.py`, `scripts/drama_shots.py`,
`scripts/change_drama.py`, `scripts/check_drama.py`, `prompts/drama*.md`; "drama" in the names is
from its first version) and **Video**. Video plays the whole video, with the shot that plays beside
it ("Change this shot" opens it on the storyboard), all shots under it (`studio/VideoStrip.tsx`) and
**Export…**; **Fine-tune** there opens the usual editor with its timeline, **Done** closes it.
Projects not made from a storyboard have only the editor. Projects made as a "short
drama" before are such projects too: every shot of theirs is filmed.
**What goes into the box** (`desktop/src-tauri/src/drama_material.rs`), chosen, dropped or pasted,
mixed freely, at most 24: pictures (HEIC too, on a Mac), clips, tables (CSV, Excel, OpenDocument),
text files, web pages (text and up to 10 pictures), finished videos. A clip has one choice: use its
pictures, or learn how it is built (its shots, pace and text on screen become the example; nothing
of it is shown). Adding only looks: nothing goes to the AI before "Plan the video". Then pictures
and clips are copied into the project, speech in clips is recognised on this computer, and the AI
gets small frames (512 px, at most about 40), names and what is said, never a path. It uses the
user's own files first and lets AI pictures fill the gaps (`see: "own"`, `own`, `from`; the list is
`drama/files.json`). A clip in which someone speaks keeps its sound and gets subtitles.
**Style** is optional and mixes the first storyboard only (`STYLES` in `write_drama.py`,
`studio/styles.ts`); "Save this mix as a style…" on a storyboard keeps its kinds of shots, lengths
and who speaks, without its content, in `styles.json` of the app's data folder.
**What Vimmer would change** stands on top of the storyboard's side panel without being asked. The
AI looks the new storyboard over once (`advise_drama.py`, part of planning's price; again when
asked, about $0.10): what works, and up to four tips, each a change that was checked and is made
with one click, with what it adds to or takes off the price, and "Undo last change". A tip goes
when its shots have changed since (`drama/advice.json`). A few things are told without the AI
(`local_tips` in `drama_shots.py`): a slow opening, a still that stays too long, a filmed shot in
which only the narrator is heard, the point missing near the end, files of yours in no shot.
1. The text is material the AI writes from, in the length you choose, or your own script: then
   every line is kept, and the page names spoken words no shot has (checked in code, `left_out`).
   A pasted text that is a script (people or a narrator speaking in it, scenes) is taken as one by
   itself (`isScript` in `studio/drama.ts`), and a shape it names ("16:9") is used; the page says so and
   a choice by hand wins. The language is guessed from the text; upright or wide. The text is kept in the project
   (`drama/source.json`), which takes the storyboard's title as its name.
2. The storyboard: a strip whose widths are time, a card for each shot; a click on one opens what it
   shows, who speaks, its words and the rest. "People and props" has each person's looks and
   free voice (Kokoro), the narrator's, and the props.
   **How much is filmed** (None, Key shots, All it can) shows what each choice still costs; the
   key shots are remembered. A shot keeps its picture when it changes between drawn and filmed.
   Pictures and filming are paid for in stages, each with its own price to confirm: the people and props
   (one picture each), a picture for each filmed or drawn shot, drawn from those, then filming from the
   pictures. Words in double quotes in the look of a prop or a place are drawn as writing on it;
   without them pictures have none. One of them can be made again by itself, and some shots can be
   filmed first (`--only`).
   **Video** shows the whole video from what is made by now: pictures in place of what is not
   filmed yet, all lines in the free voices, subtitles. From it you film two shots to try, or all.
   It can be watched at any time, also before anything is drawn.
   **Changes in words**: "Say what to change" takes a wish ("shot 8 is too long", in any language), for all or for the open shot; the
   AI answers with only what changes (`changed` applies it and checks the script), the page shows
   which shots change and what making them again costs, and nothing is saved before you agree;
   "Undo last change" goes back (`drama/earlier/`). About $0.10 of Claude credit each.
   **Checks** (`--check`, a box in the price question, on by default; about $0.02 each): the AI
   compares each finished picture with what was asked and with its references, and six moments of
   each shot with its still; the words of a shot are recognised on this computer and its end is
   measured for a voice that is cut off. A wrong picture is drawn again with what was wrong, at
   most twice and only from the reserve the price question names; a wrong shot is only marked.
   Shots are as long as their line takes to say (`shot_seconds`, from filmed shots).
   **Your own pictures**, such as phone screens, can be laid over a shot ("Add a picture…"): large, in a
   phone's frame, each from the words you choose on ("More" of a shot). They are layers of the video, sent nowhere.
3. The timeline has one scene per shot: a filmed one with its own sound (cut half a second after its
   last word; one without words can be shown for a moment only) and subtitles placed by the
   pauses in the speech; the others with narration, whose subtitles the editor makes from the
   voice; titles, a fade where time jumps, music from the library under it. It is edited and
   exported like any project; exporting costs nothing. When it is made again after you edited it,
   what the storyboard changed comes in and what you changed stays (`drama_merge.rs`: a three-way
   merge by scene and layer against `drama/built.json`).

**Presenter** (`presenter` of a filmed shot; `see: "present"` for the AI). One person looks at the
viewer and speaks: for advice, an explanation, an invitation; not for acting or dialogue. The shot's
still is moved to a recording by Kling AI Avatar at fal.ai ($0.115 a second with Pro, $0.0562 with
Standard, chosen under "Who makes the presenter speak"). The recording is the person's free voice,
spoken on this computer just before (`drama/speech/`), so it is the same in every shot and in the
sample, and the shot is as long as the words take. Before the recording is there its length, and so
the price, is estimated a little high. Tried with stand-ins only so far, not with the real service.

**Animated shots** (`see: "animate"`; the style "Animated ad" makes a whole video of them). 31 ready
animations with the shot's words and, where they have a place for one, your pictures: free, drawn by
the renderer, 16:9 or 9:16. `scripts/animations.json` says what each shows, its slots and the times at which its parts
of speech come (`remotion-renderer/src/animations/catalog.json` is the same file, a test compares
them); the scenes are in `remotion-renderer/src/animations/`, a layer of the kind `animation` shows one.
They move with the words: the line is recorded first (a free voice on this computer, or a studio
voice), its pauses are found, and the layer's `cues` say which moment of the animation falls on which
moment of the recording (`scripts/drama_animate.py`). A line built as the catalogue says (so many
sentences, commas) fits best; any other is fitted as a whole.

Nine of them are for shops: the product, three reasons, a closer look, steps, the offer, a number,
before and after, a customer's words, where to find it; these have a layout of their own for 9:16.

**An AI app makes the ad** ("Connect an AI" on Home; `desktop/src-tauri/src/ai_link.rs`). Claude, ChatGPT
or any AI app that can start local MCP servers runs `vimmer-desktop mcp`, a bridge over standard input
and output. Its calls go to the running Vimmer (which it opens) through a port on this computer, with a
secret from `ai-link.json` in the app's data folder. The tools start a video, bring in pictures or a web
page, write and change the storyboard, make the film, give pictures of it and what is heard in each line.
New pictures come back to the AI on one sheet, since some apps show it only the first pictures of an
answer. `src/ai_guide.md` tells the AI how to work. No tool can pay: `ask_for_voices` opens the storyboard and
waits until the user has pressed Vimmer's own button. "Connect" writes only Vimmer's entry into Claude's
`claude_desktop_config.json` or ChatGPT's `~/.codex/config.toml` and keeps the file as it was beside it.

**Studio voices** (`sf_…`, `sm_…` under "People and props"; ByteDance Seed TTS 3.0 at fal.ai, $0.02 for
1000 characters). They sound like people. What one of them says in shots that follow each other is one recording, so that
it flows, made by "Record the voices" and cut into the shots' lines at the pauses; until then a free voice stands
in. A sample of a voice is a file of `remotion-renderer/public/assets/voices/`.

**Music** in the side panel: a song of your own instead of one from the library. With clear beats the
cuts after animated shots fall on them, and a song shorter than the video is made longer: it goes back on a
beat, where it sounds most alike (`as_long`).

**Your files are in one place**: Assets, on the left of the storyboard as of the timeline (`AssetPanel.tsx`
with an `AssetBoard`). Files come in only there; each says where it is used, and what Vimmer drew, filmed
and recorded is folded under "Made by Vimmer". A click on a picture offers to use it as a prop or a person,
to put it in a shot or lay it over one; it can also be dragged onto a shot, a person or a prop. A picture
is a prop only once; props doubled earlier can be put together. The AI sees all of "Yours" whenever it is
asked for something (`drama_material::catch_up`). `drama/` in a project is Vimmer's own work and no media.

**People and props from your own pictures** ("Use as a prop" and "Use as a person…" of a picture under
Assets, "Use my picture…" under "People and props"; `image` in `drama.json`). Nothing is drawn or paid for them: each scene's picture
is drawn from yours. Whoever else is in a person's photo stays out of the scenes. A picture of a phone's shape is taken for a phone's screen (`phone`): in the scene
somebody holds a phone that shows it. The picture AI draws it anew, so small words and codes can come
out wrong; what must be read is better laid over the shot ("Lay over a shot…"). Another picture makes what was drawn from
the old one out of date; "Have it drawn" goes back, also to a picture that was drawn before. They go
along with a series. A picture over 3 MB is sent smaller.

**More from one storyboard** (`desktop/src-tauri/src/drama_series.rs`, `studio/VersionsPage.tsx`):
- **The same voice in every filmed shot** (a box under "People and props", off by default; Kling
  only, so Chinese and English). The video AI otherwise gives a person another voice in each shot.
  With it, each person's free voice is spoken on this computer (`drama/voices/`, about 9 seconds) and
  made a voice at fal.ai once ($0.007); seconds in which somebody speaks cost $0.196 instead of
  $0.168. Tried with the local stand-in only so far, not with the real service.
- **Series**: "Start a series…" keeps the people, voices, props and places with their pictures in
  `series/` of the app's data folder. Chosen in the box, the AI writes the next video with them (it is
  told who they are and what the last five videos said), and their pictures are not paid for again.
- **Versions** (third part of the storyboard): another shape, another language, shorter, another
  opening, or in your own words; the last four ask the AI at the price of a change. **One for each row of
  a table** is free and without AI: the words of the row the video is about are found in it and
  replaced by those of the others (you can correct them; a number counts only where it stands by
  itself). Each version is a project of its own (`versionOf` in `drama/source.json`), a copy in which
  what looks the same is made already. "Export several…" exports them one after the other.

**Texts sent to an AI are kept.** Before any AI feature of the app sends a text, it writes it to a
file of its own in the app's data folder (`sent-to-ai/`, by date and helper), and adds the reply
when it comes; a text that cannot be saved is not sent. Home → "My texts sent to the AI" opens the
folder. (`keep_sent` in `generate_storyboard.py`; the command line keeps them when
`VIMMER_SENT_DIR` names a folder.) The text boxes of the home screen and of Generate from text also keep what is
being typed.

Pictures (Nano Banana 2) and shots go through one [fal.ai](https://fal.ai) account, whose key is
entered on the Drama page and kept in the system keychain. List prices of 2026-12-24, in
`drama_shots.py`: a picture $0.08; Kling 3.0 Pro $0.168/s (default; speaks Chinese and English);
Seedance 2.5 $0.473/s (also Japanese). 30 s with Kling and two characters is about $5.70. The
money rules: nothing beyond the confirmed price is sent; every job is written to the project's
`drama/state.json` before it is sent and never sent twice by itself (after a stop or a restart its
request is picked up again); one whose sending ended unclearly waits for you; an empty balance
stops the run. Up to four are sent at once; what is beyond the account's own limit waits in
fal.ai's queue. Tests use a local stand-in (`VIMMER_FAL_BASE`), never the service.

**Gallery pictures and previews.** `vimmer template previews [<id>...] -- --tts say` (from the
repository root) renders each template filled with its examples (arguments after `--` go to the
render) and writes into its folder:

| file | what | size |
|---|---|---|
| `thumb.jpg` | the frame at `poster_ms`, 640 px on the long side (640x360 or 360x640), JPEG quality 3 | 11–33 KB (70 KB for Field report's busy photo); the command fails above 80 KB |
| `preview.mp4` | the whole sample at twice the speed, at most 18 s, 480 px on the long side, 15 fps, H.264 CRF 26, no sound, `+faststart` | 97–175 KB (467 KB for Field report); the command fails above 900 KB |

`--from <video>` takes an existing render of one template instead of rendering, and `--keep <dir>`
keeps the sample render. The shipped templates render in about 40 s each on the
Intel Mac here. Run it again after changing a template's look. The desktop app serves the files
through its asset protocol (`list_templates` adds the templates folder to the scope, as project
folders are added); the mocked shell (`studio/fake.ts`) imports every shipped template and Vite
serves their files (`editor/vite.config.ts` allows `../../templates`).

Adding `--describe "<what the video is about>" [--language zh|en|ja] [--model …]` to `fill` asks
Claude for the values first (`--estimate` prints the cost and sends nothing); values from
`--values` win over the model's. One fill of `product-intro` with Sonnet 5.5 was measured at
$0.017 and 15 s (4 683 input and 614 output tokens, a Chinese description of 80 characters); the
newer templates, and any template since groups exist, have not been filled by a model yet. The
model's reply is a required string per slot (`""` leaves the slot to the user); `template::accept_reply`
keeps only values that fit their slot and items of a group whole, a rejected value is asked for
once more, and anything else in the reply is ignored. The request also lists each group's range
and items, and the model is told to write from `min` to the most items, in order, each whole.

#### Save as template (your own templates)

A finished project can become a template of the user's own, so a good video is made again with
other words and pictures, by hand or by Claude, without writing JSON:

- **Where:** **Save as template…** in the editor's toolbar (after Save a copy…), and in a project's
  **⋯** menu on the projects screen (it opens the project first). What is on screen is saved first.
- **Vimmer proposes, the user corrects.** `propose_template` (desktop `my_templates.rs`, library
  `vimmer-storyboard/src/template_save.rs`; local rules, nothing is sent) reads the project and
  proposes which things become fields and which stay fixed. The review shows the scenes in order,
  each with a still of the scene (the real composition, drawn when it scrolls into view) and a row
  per proposed field: a checkbox (a field, or kept as it is), its name, its limit and the
  project's content as its example. A repeated part is one section ("Repeats 3 times: can be 2 to
  6", with the range to change) whose rows stand for every item; a scene in the middle with its
  own fields can be marked **Can be left out**. Beside it: the template's name, its one line for
  the gallery, its description and its cover (a scene). **Save template** at once gives a good
  template.
- **The rules.** Content becomes fields: texts (text layers, scene text, lower thirds, chart and
  ring labels), narration (one spoken field per scene: the narration sets each scene's length and a
  model writes it scene by scene; a scene playing a recording keeps it), pictures, clips, numbers
  that stand alone (counters, chart values, a ring that shows its number), the logo, and the brand
  colour (the brand's primary, else the one or two saturated colours used in several scenes). Design
  stays: shapes, background colours, sounds, music, the scene masters' layouts, positions, timing,
  a heading in capitals ("THE PROBLEM"), symbols. One field per thing: the same text in several
  places (the name in the intro and the outro, a narration that says exactly what is shown, the
  topic that a scene master shows on every point) is one field, as is the same picture, clip or
  colour; a narration that only mentions a screen text stays its own field. Labels come from the
  scene ("Intro", a master's name with its number, "Part 2") and the layer's role (its id, else its
  size). Limits: about half again the text's length (at least ten characters more), never more
  than its box holds at its font size (text does not shrink in Vimmer); a master's own limit is
  kept; `full-width` limits when the texts are mostly Chinese, Japanese or Korean. Repeated parts:
  the instances of a scene master, and runs of scenes laid out alike, become a group from 2 to
  about twice the count (at most three more, 12 at most); within it a short text that is the same
  in every item ("PRO TIP") or only numbers them ("Step 2", "02") stays fixed and is renumbered
  in added items; added items are copies of the project's items, their examples in turn. A text
  elsewhere that says the count ("3 steps to better sleep") follows it (`{{count.<group>}}`).
- **Where they live.** `My templates/` inside the projects folder chosen in the settings: with the
  user's videos, in the same backups, and shared by copying one folder (a template folder copied
  in by hand, or received, appears in the gallery; one that cannot be used is named with the reason
  under the cards and the others still show). The app's own `templates/` is never written. A
  template folder is the normal format (`Template::check` passes), with the files it needs copied
  into its `assets/` (files named by id become paths; files outside the project are copied too).
  Its picture and moving preview come from the project's latest render when nothing changed
  since; otherwise the picture is the project's thumbnail and there is no moving preview ("Render
  the project first").
- **The gallery.** New from a template lists them under **My templates** after the built-in ones,
  marked *Mine*, with **Rename…**, **Show in Finder** and **Delete…** (to the Trash, after a
  confirmation; built-in ones have none of these). Using one is the same form, the same "Write it
  for me" and the same project creation as a built-in template (ids `my:<folder>`).
- **The round trip.** Filled with its examples a saved template gives the project's video again:
  `template_save::same_video` compares the two videos as data (components expanded, files by their
  bytes), and a test does it for every shipped template's sample, both as a template writes it and
  as the editor saves it.
- **Command line** (the same library code): `vimmer template save <project folder or timeline>
  -o <folder> [--propose] [--choices choices.json] [--verify] [--previews | --from <render>]`.
  `--propose` prints the proposal as JSON; `--choices` takes the review's corrections (`name`,
  `summary`, `description`, `posterMs`, `fields.<id>.{keep,label,max}`,
  `groups.<id>.{keep,min,max}`, `optional: [scene ids]`); `--verify` fills the new template with
  its examples and checks it is the project's video.

#### Scene library ("+ Scene")

Project templates help at the start; the **scene library** helps in the middle. In a project,
**+ Scene** under the timeline opens it: ready-made scenes grouped by category (Titles, Text,
Lists and steps, Numbers and charts, Pictures, People, Endings), a card each with its picture,
length and one line, and for the selected one its moving preview, its description, what there is
to fill and how it will match the video. The first card, **Blank scene**, does what the button
always did. Choosing a scene opens a short form with the template dialog's rules: each field shows
the example as its placeholder and a field left empty keeps it, limits are counted, picture fields
offer the project's own pictures (or the scene's sample; clip fields take a project path).
**Insert scene** puts it after the
selected scene (or the scene at the playhead) as one undo step and selects it; **Insert as
master** puts it in as a scene master of the video and its first instance (`fill_scene_template`
with `asMaster`: the shell returns the master, its slots those of the scene template less the
accent, and the instance), so more scenes like it come from **This project**. Only scenes with a
version for the project's format are listed. The browser editor without the desktop shell has no
library of ready-made scenes. Two more categories come with every video, in the browser editor too:
**This project**, the project's scene masters (a new instance, filled in the Scene tab; see "Shared
layers and scene masters"), and **Built-in**, the `scene.template` scenes (their params are a form
in the Scene tab).

A scene template is a folder under `scene-templates/` (the older `scene.template`, below under the
timeline contract, is unchanged and still hard-coded):

```text
<id>/scene-template.json   schema "vimmer-scene-template/1": name, summary (≤ 90), description,
                           category, formats ("landscape", "portrait" or both), look ("dark" or
                           "light": its own, when the video says nothing), poster_ms?, slots
     landscape.json        the scene for 16:9 videos: one scene object with {{slot}} and {{look.*}}
     portrait.json         the scene for 9:16 videos
     assets/scene-library/<id>/…        its own files (sample pictures), copied into the project
     thumb-<format>.jpg, preview-<format>.mp4   the picker's picture and preview, per format
```

Slots are the video templates' slots (same kinds, `video` included, limits and filling; one implementation,
`vimmer-storyboard` `template.rs`, used by `scene_template.rs`). The rules a single scene needs:

- **Formats: one scene file per format.** A 16:9 and a 9:16 layout differ in more than size (side
  by side vs stacked; a circle is a different fraction of each frame), so a template has a file
  for each format it suits and is offered only there. The generator keeps the two consistent.
  Three are 16:9 or 9:16 only (the side-by-side feature cards; their stacked 9:16 counterpart).
- **Fitting the video it joins.** A scene names no colors of its own: it uses `{{look.bg}}`,
  `{{look.ink}}`, `{{look.soft}}`, `{{look.faint}}`, `{{look.surface}}`, `{{look.edge}}`,
  `{{look.on_accent}}`, `{{look.accent_text}}`, `{{look.accent_big}}` and the `accent_color`
  slot. On insert (`scene_template::fit`): the **background** is the one the viewer sees behind the
  scene it follows (a full-frame shape it draws), else the next one, then outwards; a scene that
  draws nothing shows the brand background or the default frame color; picture and video scenes
  say nothing. When no scene says, the brand background, else the template's own look. The
  background's lightness picks the dark or light palette for the text colors, with the brand's
  `text` / `muted_text` where they read on it (4.5:1). The **accent** (when the field is left
  blank; the field shows it) is the brand's `primary`, else the accent the video already uses
  most (the most frequent clearly colored fill, stroke or text color; full-frame backgrounds and
  shapes covering a quarter of the frame or more are surfaces, not accents), else the template's example.
  Text in the accent uses `look.accent_text` / `accent_big`: the accent itself where it reads
  (4.5:1 / 3:1 for large text), else lightened or darkened until it does; a label on the accent
  is white or near-black, whichever reads. **Fonts** are never named: headlines say
  `"font": "heading"`, so the brand's fonts apply.
- **Ids.** The scene gets the template's id made free in the timeline (`quote`, `quote-2`, …; the
  editor checks again when it inserts). Layer ids are scoped to their scene, so they cannot collide.
- **Length and narration.** The scene file's `duration_ms` is the default length (4–6 s). Every
  scene has an optional spoken line, empty by default: empty, the scene has no narration; written,
  the scene is stretched to the speech like any narrated scene. An optional text left empty drops
  its text layer.
- **Assets.** A template's own files live under `assets/scene-library/<id>/` (a place no project
  template or import uses) and are copied into the project on insert, never over an existing file.

Loading checks each scene template like `Template::check`: placeholders and slots agree in every
format (unknown `look.*` names refused), spoken slots are optional texts, files are in their own
place and image examples exist, the length is 2–15 s, no font family is named, and the examples
alone (and with every optional text emptied) make a valid scene in each format on a dark and on a
light background.

**Adding one** needs no program change: add it to `scripts/templates/write_scene_templates.py`
(the library is generated there so the scenes stay consistent; it also writes the mocked shell's
list, `editor/src/studio/sceneCatalog.generated.ts`) and run it, or write the folder by hand. Then:

```bash
python3 scripts/templates/write_scene_templates.py
vimmer scene-template list                                   # by category; --format portrait, --json
vimmer scene-template sample --format portrait --look light -o /tmp/s   # every scene in one timeline
vimmer check /tmp/s/timeline.json --project /tmp/s
vimmer scene-template previews -- --tts say                  # pictures and previews (all, or ids)
vimmer scene-template fill quote --into timeline.json --after 2 --values v.json -o out/timeline.json
```

`previews` renders one sample video per format (every scene back to back, no transitions; about
four minutes for both on the Intel Mac here) and cuts each scene's `thumb-<format>.jpg` (the frame
at `poster_ms`, else two thirds in; 480 px long side, 4–15 KB) and `preview-<format>.mp4` (the
scene at real speed, 400 px, 15 fps, H.264 CRF 28, no sound; 6–40 KB) out of it; it fails above
60 / 300 KB. The three full-screen picture scenes use the photo-story drawings at 3200x1800
(`scripts/templates/scene-library/draw_large_placeholders.py`) so they fill a 9:16 frame sharply;
Event cover uses the event-invite stage drawn square (`event-cover-large.jpg`, written by
`scripts/templates/event-invite/draw_placeholders.py`), and News photo and Quote over a photo use
larger copies of the public-domain originals (`field-cover-large.jpg`, `hopper-portrait-large.jpg`).
A scene whose sample picture is a real photograph has a `CREDITS.md` beside its
`scene-template.json` (source, author, licence; not copied into projects).
Desktop commands: `scene_library` (the list and the fit for the open timeline) and
`fill_scene_template` (`desktop/src-tauri/src/scene_templates.rs`). The mocked shell lists the real
shipped scene templates; its dev server serves their files (`editor/vite.config.ts`).

The library (35 scenes):

| category | scene (id) | formats | you fill in |
|---|---|---|---|
| Titles | Chapter divider (`chapter`) | both | label, title |
| Titles | Event cover (`event-cover`) | both | picture, kind of event, name, day, time (on an accent band) |
| Titles | List title (`count-title`) | both | how many (counts up), line above, title |
| Titles | Opening title (`opening-title`) | both | title, tagline (typed out), picture |
| Titles | Save the date (`date-card`) | both | line above, month, day, weekday (on a calendar page), time |
| Titles | Title over prints (`photo-title`) | both | title, line above, three pictures |
| Text | Before and after (`comparison`) | both | title, two headings, two texts |
| Text | Problem statement (`statement`) | both | heading, sentence |
| Text | Quote (`quote`) | both | quote, who, about them |
| Text | Quote over a photo (`photo-quote`) | both | picture (dimmed), quote, source |
| Lists and steps | Checklist (`checklist`) | both | title, three items that tick themselves |
| Lists and steps | Facts at a glance (`facts-glance`) | both | heading, three labels and facts |
| Lists and steps | Feature card left / right (`feature-left`, `feature-right`) | 16:9 | number, headline, detail |
| Lists and steps | Feature card stacked (`feature-stack`) | 9:16 | number, headline, detail |
| Lists and steps | Numbered point (`numbered-point`) | both | number, headline, detail (typed out) |
| Lists and steps | Three steps (`three-steps`) | both | title, three steps |
| Numbers and charts | Bar chart (`bar-chart`) | both | title, three labels and values, unit |
| Numbers and charts | Key number (`key-number`) | both | number (counter in a closing ring), before / after it, meaning |
| Numbers and charts | Two numbers (`stat-pair`) | both | two numbers, units and meanings |
| Pictures | Before & after photos (`before-after-photos`) | both | two pictures (side by side / stacked, with a divider), two tags |
| Pictures | Framed print (`framed-print`) | both | picture, caption |
| Pictures | Full-screen photo (`full-photo`) | both | picture, caption |
| Pictures | Milestone (`milestone`) | both | year, headline, detail, framed picture, its caption |
| Pictures | News photo (`news-photo`) | both | picture, tag, caption bar, photographer's credit |
| Pictures | Photo and text (`photo-split`) | both | picture, line above, headline, detail |
| People | Customer review (`testimonial`) | both | photo (round), words, name, who, rating (counts up) |
| Pictures | Full-screen clip (`full-clip`) | both | clip (muted, looped to 5 s), caption |
| Pictures | Clip and text (`clip-text`) | both | clip on one half (muted, looped), line above, headline, detail |
| People | Name and role (`lower-third`) | both | picture, name, role |
| People | Portrait introduction (`portrait-intro`) | both | framed portrait, name, who, years, one line |
| People | Speaker card (`speaker-card`) | both | picture (round), name, role |
| Endings | Call to action (`call-to-action`) | both | name, button, where |
| Endings | Photo strip ending (`photo-strip`) | both | last line, credit, four pictures |
| Endings | Wrap-up (`wrap-up`) | both | closing headline, line, button |

Every scene also has the accent color and the optional spoken line. Thirteen are the three project
templates' scenes, generalized (product intro: opening title, problem statement, both feature
cards, key number, call to action; photo story: title over prints, full-screen photo, framed
print, photo strip; tips list: list title, numbered point, wrap-up); eleven are new (chapter,
quote, before and after, checklist, three steps, stacked feature card, bar chart, two numbers,
photo and text, name and role, speaker card), and two take a video clip (full-screen clip, clip
and text; their placeholders are two of the footage-montage clips). Nine come from the later
video templates (event invite: event cover, save the date; before & after: before & after photos;
profile: portrait introduction, milestone, quote over a photo; field report: news photo, facts at
a glance; testimonials: customer review). Their samples keep the real photographs' rules: Quote
over a photo and Portrait introduction show Grace Hopper with her documented words and facts,
Milestone the 1947 Mark II logbook, News photo a NOAA picture with its own caption and credit (all
public domain), and Customer review a CC0 photo that shows no face beside an invented name and
words; their hints ask for real words, real reviews and photos one may use. The project templates
are not rebuilt from these scenes (their generator and hand-written timeline stay as they were).

**Old timelines and videos.** **Import timeline…** makes a project from a timeline JSON: every
file it names is copied into the project at the same relative path (from next to the timeline
first, then from `public/`), so the timeline itself is stored unchanged; library music and URLs
stay references. Nothing is moved or deleted in the old place. Old MP4s join a project through
**Add video…**.

#### Save a scene to my library ("My scenes")

A scene you made can join your own scene library and be used in any video, filled with new words
and pictures, like a ready-made one. In the Scene tab of a project, **Save to my library…** (under
the scene master buttons) opens a review (`propose_scene_save` / `save_scene_to_library`,
`vimmer-storyboard` `scene_save.rs`; local rules, nothing is sent):

- **Before and after.** At the top, the scene as it is ("In this video") and the same scene in a
  video of the opposite look: light for a dark scene, dark for a light one, with an accent of another
  hue and another font, drawn by the real render components. It stays in view while you change
  anything below; a line under it says whether every text still reads there (4.5:1, 3:1 for large
  text) and names the ones that do not.
- **Colours.** Each colour the scene draws, with a swatch and a role you change with one click:
  *Background*, *Main text*, *Secondary text*, *Accent*, *Text on the accent*, *Card or line*,
  *Keep this colour*. A role becomes the `{{look.*}}` placeholder the built-in scenes use (or
  `{{accent_color}}`), keeping the colour's own alpha (`{{accent_color}}33` is a tint of the
  accent). Pictures and clips, and anything drawn on them, never change. Or choose **Keep this
  scene's own colours**: the scene is saved with its colours as they are (`fixed_colors`), and the
  picker marks it "Own colours".
- **How roles are proposed.** The full-frame background shape is the background (a scene that
  showed the frame's colour gets that colour as a background of its own); a colour equal to the
  brand's `primary` / `accent` is the accent, else the only strong colour, else the one the rest
  of the video uses most (otherwise the most used one, marked "not sure"); a second strong colour
  is kept; text on the accent is *Text on the accent*; a neutral text colour that reads best on the
  background is the main text, quieter ones secondary; a see-through neutral, or a card a shade off
  the background, is a card; text on a kept colour is kept with it. **Default**: the colours follow
  the video only when the background is known (not a picture), every colour that covers 2 % of the
  frame or is used for text has a sure role, and on the opposite look every text that read before
  still reads. Otherwise the review proposes keeping the scene's own colours and says why.
- **Its own colours in a video like it.** The saved scene remembers every colour it had
  (`own_colors` in `scene-template.json`): a role's most visible colour as the role (`surface`),
  each other colour sharing the role as its own (`surface.2`, placeholder `{{look.surface.2}}`).
  In a video of the same look (dark or light) they are used where they still read (3:1; always on
  the very background it was made on), so the scene inserted back into its own video is the same
  scene; in a video of the other look the palette's colours apply, and a second colour of a role is
  that colour moved in lightness as far as it was from the first (the other way round), so the two
  stay apart (`scene_template::variant_colors`). A blank accent keeps the scene's own accent in a
  video that already uses that colour, else follows the video. The proposal inserts the scene back
  into its video in memory and proposes keeping its colours when it would not come back exactly;
  saving refuses a scene that would not. Built-in scenes have no `own_colors` and fill exactly as
  before. A test sweeps every scene of every shipped template sample and library scene (193) with
  the default and with "follow the video" forced.
- **Fields** follow the "Save as template" rules on this one scene (texts, numbers, pictures and
  clips with this scene's content as examples; labels, numbering and symbols stay). The spoken line
  is an optional field that starts **empty**, like every built-in library scene: the old sentence
  would be wrong in another video. A scene master's instance is saved as its master's design with
  this instance's content (the master's slot labels name the fields). A layer that runs along the
  whole video (a progress bar) is left out.
- **Fonts** follow the video's brand fonts: a layer names a font role (`heading` / `body`), never a
  family, as in every library scene.
- **Format.** The scene is saved in the format it was made in and offered only there (the picker
  says so): a 16:9 and a 9:16 layout differ in more than size, and no sound automatic re-layout
  exists (the built-in scenes are laid out by hand for each format).
- **Picture.** When the project has a render newer than its last change, the picture and moving
  preview are cut from the render where the scene is; otherwise the picker draws the scene itself
  (with the render components) as its picture. `vimmer scene-template previews --library "<projects
  folder>/My scenes" <id>` renders a moving preview for one later.

User scenes live in **`<projects folder>/My scenes/`**, next to `My templates/`, one folder each,
in the built-in library's format (`my-<name>/scene-template.json`, `landscape.json` or
`portrait.json`, `assets/scene-library/my-<name>/…` with files named by their content). Share one
by copying its folder there. **+ Scene** lists them first under **My scenes**, with **Rename…**,
**Show in Finder** and **Delete…** (to the Trash, after a confirmation; built-in scenes cannot be
deleted); a folder there that is not a usable scene is reported in the picker and never breaks it.
Inserting one (plain or as a master) is the built-in path; only the folder differs (ids `my:<folder>`).

From the command line:

```bash
# The proposal (fields, colour roles, whether the colours follow the video) as JSON
vimmer scene-template save ~/Documents/Vimmer/launch --scene feature-2 --propose
# Save it, with corrections, and check it: inserted back into its video it is the same scene;
# in a video of the opposite look every text reads, the old background is gone, kept colours stay
vimmer scene-template save ~/Documents/Vimmer/launch --scene feature-2 --out ~/Documents/Vimmer/"My scenes" \
  --choices choices.json --verify --adapted /tmp/adapted/timeline.json
```

`choices.json` holds only corrections: `{"name": "Feature card", "adapt": true, "colors": {"#0ea5e9":
"accent"}, "fields": {"feature_2_title": {"label": "Heading"}}}`.

### Plain timeline files

The desktop app no longer opens a lone timeline JSON for editing: **Import timeline…** on Home
makes a project from it, and **Save a copy…** writes one from a project. The CLI still renders any
timeline file (`vimmer <timeline.json> -o out.mp4`), with its assets in
`remotion-renderer/public/`. The browser build of the editor (no desktop shell, so no projects)
keeps plain files: New, Open, Save and Save as work on a JSON file. Writes are atomic (temp file,
then rename). Unsaved work is mirrored to localStorage as a draft and comes back on the next
launch, marked unsaved; in the desktop app such a draft shows "Not a project yet" in the sidebar
until it is saved as a project. Leaving a document with unsaved changes asks first.

For development, two pages of the editor's dev server run the Studio without the desktop app:
`/src/studio/app-dev.html` is the whole app against a mocked shell (in-memory projects, a
pretend render, no API calls), and `/src/studio/dev.html` shows the Studio screens alone.
`/src/studio/selftest.html` is the opposite: opened inside the real desktop window (see the
comment at the top of `editor/src/studio/selftest.tsx`), it runs every Studio command for real
in a projects folder you name and writes the outcome to a file.

## Time is resolved once

The render no longer changes time while it runs. Before anything is drawn, `measure` gathers what
is known about the media (narration lengths, clip and audio lengths, beats, recognized words) and
the pure function `resolve` (`vimmer-dsl/src/resolve.rs`) turns the saved timeline into the one
that is rendered: template lengths and layers, scene lengths, cuts moved onto beats, text page
times, clip plans and derived subtitles. The render, `vimmer check` and the editor all use that
one result, so the editor's preview and ruler show the lengths the video will have. Design and
contracts: `docs/P1-时间解析设计.md`, `docs/P1-解析接口.md`.

```bash
# What the render will do with a timeline, without rendering (from rust-core/)
cargo run -p vimmer-cli -- resolve ../fixtures/beats-sfx-demo.json            # fast: caches and estimates only
cargo run -p vimmer-cli -- resolve ../fixtures/beats-sfx-demo.json --mode strict --json
```

- **Modes.** `fast` starts no synthesis, recognizer or beat detection: narration that has not been
  synthesized is estimated and marked as an estimate. `strict` synthesizes, detects and recognizes
  what is missing, as a render does. `recognize` only recognizes speech. The desktop app runs
  `fast` after each edit and, when Kokoro is installed, synthesizes pending narration in the
  background so estimates turn into measured lengths (switch in the app's preferences).
- **In the editor.** A scene block is as long as it will render; when that differs from the saved
  length a line marks where the saved length ends. Estimated lengths carry "≈", a cut moved by beat
  sync carries ♪. Editing still addresses the saved timeline.
- **Scene length policy** (`scene.duration_mode`): `fixed` (the scene is `duration_ms`; longer
  speech is cut and reported), `speech` (narration or the scene's own audio, plus a 300 ms tail),
  `clip` (the background clip after trim and speed). In `speech` and `clip`, `duration_ms` is the
  minimum length. Absent: as before — a scene whose narration is synthesized follows its speech,
  any other is fixed. Giving a scene without speech a background clip sets `clip`.
- **Settings in the timeline** (`settings`): `tts.engine`, `tts.voices` per language,
  `subtitles.auto` (`off`/`on`/`all`), `subtitles.word_timing`, `subtitles.language`. A CLI flag
  wins over the timeline, the timeline over `$VIMMER_TTS`, that over the built-in default. An
  engine the timeline asks for and this machine lacks is an error that shows the one-off override
  (`--tts say`); it is never replaced silently.
- **Derived subtitles.** Auto-subtitles and subtitles for speech in video clips are resolved before
  the render and written into `subtitles` with an `auto` marker (`from`, `scene`, `key`). They show
  in the Subtitles tab and on the timeline, marked as automatic; editing one makes it yours and it
  is never regenerated; deleting one sets `auto_subtitles: false` on its scene (or voice-over clip).
  "识别视频原声" recognizes a clip's speech on request, "重新生成" rebuilds the automatic cues.
  Recognition results are cached per speech source in `public/generated/whisper/`; a clip is
  recognized from its extracted sound in the media cache. Lines of unscripted speech break at
  recognizer tokens, preferring punctuation and pauses, so a word is not split when the speaker
  pauses around it.
- **What the editor showed vs. what the render measures.** A render compares the two: small
  differences on scenes shown as estimates continue and are reported afterwards; a change on a
  scene shown as measured, in the subtitles, or beyond tolerance stops before rendering and asks
  (`--expect <file>` on the CLI). A stage that would change a scene's frame count after `resolve`
  is an error naming the scene.
- **Regression baseline.** `vimmer-scheduler/tests/golden.rs` runs every fixture through the real
  pipeline with fixed fakes up to the Remotion render and compares the renderer's input byte for
  byte (`VIMMER_BLESS=1` rewrites; about ten minutes in a debug build).

## Render cache (unchanged chunks are not rendered again)

A render is split into chunks (`--chunk-ms`, 30 s by default; a scene with a `transition_in`
stays in the chunk of the scene before it). Each rendered chunk is kept, and a later render
copies it instead of rendering it when everything that decides its pictures is the same.

- **What a chunk's key holds**: the data given to Remotion for that chunk (its scenes, the
  subtitle cues that overlap it, brand, look, subtitle box) without the fields only the sound
  reads; its frame range, fps and size; the render command; the full content of every file it
  names; the Remotion project (`remotion-renderer/src`, `package.json` without `scripts`, the
  lock file, the installed Remotion and React versions); the Chrome binary; the system (OS build,
  Mac model, installed fonts). The whole key is stored next to the chunk and compared in full, so
  a fingerprint collision cannot return another chunk.
- **What is reused after an edit**:

  | Edit | Rendered again |
  | --- | --- |
  | Nothing | Nothing; the output is byte-identical |
  | One scene's text, style, image or layers | The chunk that holds it |
  | A subtitle cue | The chunks it overlaps |
  | Music, voice-over track, sound effects, clip volume, a recording of the same length | Nothing (only the soundtrack is mixed again) |
  | A scene's length, or narration that runs longer | That chunk and every later one (grain and other overlays are drawn per absolute frame) |
  | Brand, timeline-wide look, subtitle box | Everything |
  | A file changed in place | The chunks that read it |
  | `remotion-renderer/src`, Remotion, Chrome, the OS, a new font | Everything |

- **Resuming**: a chunk is stored as soon as it is done. After a failed, cancelled or killed
  render, the next render of the same timeline renders only the missing chunks. Joining and the
  sound mix always run again.
- **Checks**: a new chunk is stored, and a cached one used, only after ffprobe confirms its frame
  count, size and frame rate; a bad cached file is dropped and rendered again (with a warning).
  A chunk whose data names an `http(s)` URL is never cached. Without a known Chrome the cache is
  off for that render.
- **Disk**: `remotion-renderer/public/generated/render-cache/` (git-ignored; safe to delete at
  any time). Bound 4 GB by default, least recently used chunks go first; the chunks of the
  running render are never dropped.
- **CLI**: `--no-chunk-cache`, `--chunk-cache-dir <dir>`, `--chunk-cache-max <size>` (`4G`,
  `500M`; `0` turns it off). The last line reads `rendered 7 chunk(s) (复用 6 块，渲染 1 块)`.
- **Desktop app**: the progress line shows the reused chunks, the finished card shows
  "复用 N 块，渲染 M 块", and a cancelled or failed render says how many chunks were kept.
  Export panel → Advanced → 渲染缓存 shows the size, sets the bound (off, 1–32 GB) and clears
  the cache. Each entry of a project's render history records `options.chunkCache`.
- `VIMMER_RENDER_CACHE_SALT=<anything>` makes every key different (for tests).

Measured (`fixtures/text-style-demo.json`, `--chunk-ms 1000`, 7 chunks): cold 72.8 s, again
unchanged 2.9 s, one scene's text changed 16.9 s (1 chunk), killed after 4 new chunks then run
again 22.8 s (3 chunks). In each case the result equals the uncached render of the same timeline
frame for frame. Not tested: two processes rendering the same project at once.

## Background music

Music is one track under the whole video. In the editor, open the **Music** tab in the
Inspector and choose a file (or type a path under `public/`). Set the volume (0–1) and
optional fades in and out, in milliseconds. The track loops until the video ends.

Music that runs past the end is cut. The editor preview plays the same loop and fades (but
not the ducking below).

## Music library

Instead of a file, the music can name a mood, and the render picks a track from the library in
`remotion-renderer/public/assets/music/library/` (`library.json` plus the files):

```json
"music": { "pick": { "mood": "upbeat", "energy": 0.7, "exclude": ["overdrive"] }, "volume": 0.4 }
```

`music` has exactly one of `source` and `pick`. `energy` (0 quiet .. 1 intense) and `exclude`
(track ids) are optional. Timelines with a `source` are untouched by all of this.

How a track is chosen (`vimmer_dsl::library`), before narration and beat sync:

1. only tracks whose `moods` contain the mood (any tag, not only the first) and that are not
   excluded;
2. real tracks before the synthesized placeholders (`"placeholder": true` in `library.json`): a
   placeholder plays only when no real track has the mood (`ambient`) or all of them are excluded;
3. with `energy`, the closest tracks, the distance counted in steps of 0.1;
4. among equal tracks, a hash of the scene ids and the first scene's text with each track id
   (rendezvous hashing). The same video always gets the same track; different videos spread
   over the equal tracks (`upbeat` without an energy: `happy-clappy-loop` or `overdrive`);
   editing later scenes never changes the music.

An unknown mood stops the render with the list of moods there are. The render prints the choice
and the reason (`music: assets/music/library/... - mood `upbeat`: ...`). With beat sync on and
no `music.beats`, the track's `bpm` from the library becomes the beat grid, so cuts snap without
beat detection. Tracks without a steady grid (`another-august`, `overdrive`, `ancient-legend`) have no
`bpm`: beat sync detects their beats at render time, or skips with a warning when the beat is
unclear.

```bash
# The tracks and moods (--mood calm to filter, --json for tools)
rust-core/target/release/vimmer music list
# Which track a timeline gets and why, without rendering (--mood / --energy to try others)
rust-core/target/release/vimmer music pick fixtures/mood-music-demo.json
# Re-encode the six real tracks from their downloaded originals (not in the repository)
remotion-renderer/scripts/make-music-library-real.sh path/to/downloads
# Rebuild the six placeholder tracks (ffmpeg only, about 6 minutes)
remotion-renderer/scripts/make-music-library.sh
```

The library has 12 tracks, all at -18 LUFS:

- six **real tracks**, CC0 from OpenGameArt: `another-august` (calm), `bright-eyes` (warm),
  `tension-theme` (tense), `happy-clappy-loop` (playful, a seamless loop), `overdrive` (upbeat),
  `ancient-legend` (epic). Titles, artists and pages are in the
  [library README](remotion-renderer/public/assets/music/library/README.md#credits) and in each
  entry's `credit`. Only the loop is `loopable`; the render still loops the others under longer
  videos, and `vimmer check` warns when one is shorter than the video.
- six **synthesized placeholders** (`calm-drift`, `warm-hearth`, `tense-pulse`, `playful-hop`,
  `upbeat-sunny`, `epic-rise`; CC0, seamless loops), ranked last but kept so timelines that name
  them still play.

More tracks join without code changes: drop the file in the folder and add an entry to
`library.json` (see [its README](remotion-renderer/public/assets/music/library/README.md)).

Where moods show up:
- `vimmer generate` offers the library's main moods to Claude, which may answer
  `"music": {"mood": "calm", "energy": 0.3}` for the whole video; `--no-music` turns that off.
- The editing assistant knows `music.pick` and the library ("换一首轻快点的音乐" sets
  `pick.mood` to `upbeat`; "another track" excludes the one playing now).
- Studio's Music tab: **File** or **By mood** (mood list, optional energy slider), the track the
  render will play with the reason, **Audition**, and **Another track**. The preview plays the
  chosen track. Switching back to File keeps that track as the file.
- `vimmer check` reports the choice (`music.picked`) and warns when no track with the mood is
  near the energy (`music.energy_far`), when a non-looping track is shorter than the video
  (`music.too_short`), or when `library.json` lists a missing file
  (`music.library_file_missing`).

Demo: `fixtures/mood-music-demo.json` (~20 s, `pick: {mood: "upbeat"}`, beat sync, one narrated
scene so the ducking is audible).

## Audio (soundtrack, sync and ducking)

Segments are rendered **without audio** (`remotion render --muted`). After they are joined,
ffmpeg builds the whole soundtrack once, from the timeline, and muxes it onto the video:

- Each scene's audio (its `audio` file or its generated narration) starts at the scene's
  start frame plus `offset_ms` rounded to a frame, and is cut at the scene's last frame:
  the same placement Remotion uses. Mono clips play on both channels at full level.
- Music loops from 0, with its volume and fades, ducked as below, and is mixed under the
  scene audio without normalization. The track is exactly as long as the video.
- One AAC encode (48 kHz, 320 kb/s) for the whole video.

Before this, every segment carried its own AAC track. Each one starts with about 43 ms of
encoder priming silence, and the `-c copy` join kept it, so the sound fell another ~43 ms
behind the picture at every seam (a 3-minute video ended ~250 ms out of lip sync with 30 s
segments). Now a chunked render sounds identical to a one-segment render.

**Ducking.** Background music automatically drops under every scene's audio (narration or
`audio`; the scheduler cannot tell speech from a sound effect, so all scene audio counts) and
comes back up between them. The envelope comes from the known clip times, not from the signal,
so the same timeline always sounds the same:

- fully down (`depth_db`, default −12 dB relative to the music volume) when the clip starts:
  the attack (default 200 ms) runs *before* the onset, so the first syllable is never masked;
- held while the clip plays (until the clip's real end, or its scene's end if it is cut);
- back up over the release (default 400 ms). Gaps shorter than attack + release stay down,
  so the music does not bob up between two lines. Ramps are linear in dB.

It is on by default. Tune or turn it off per timeline:

```json
"music": {
  "source": "assets/pad-loop.m4a", "volume": 0.3, "fade_in_ms": 500, "fade_out_ms": 1500,
  "duck": { "enabled": true, "depth_db": -12, "attack_ms": 200, "release_ms": 400 }
}
```

Every `duck` field is optional; `"duck": { "enabled": false }` mixes the music at a constant
level as before. Ranges: `depth_db` −40..0, `attack_ms` and `release_ms` 10..5000. Music with
no scene audio under it sounds exactly as before. `fixtures/music-ducking.json` demonstrates it
with `assets/pad-loop.m4a`, a short synthesized chord loop made for the fixture.

## Beat sync

Scene cuts can snap to the beats of the background music:

```json
"music": {
  "source": "assets/music/beat-120bpm.m4a", "volume": 0.5, "fade_in_ms": 0, "fade_out_ms": 800,
  "beat_sync": { "enabled": true, "every": 1, "max_shift_ms": 250, "mode": "nearest" }
}
```

- `every`: beats per step: `1` any beat, `2` every other beat, `4` bar starts (counted from the
  detected downbeat).
- `max_shift_ms` (1..1000, default 250): how far a cut may move.
- `mode`: `nearest` (default) moves a cut to the closest beat either way; `later` only moves it
  later, so no scene ends sooner than written.

The render snaps after narration (when every scene has its final length) and before anything
reads scene start times (word-by-word subtitles, clip fitting, audio placement, chunks). Each cut
moves to the frame nearest a beat, trading time between the two scenes it separates, so the
video's length never changes. A move is refused when either scene would get shorter than 500 ms,
its narration plus the 300 ms tail, its `audio`, a `freeze` clip's natural length, its
transition, or anything timed inside it (keyframes, layer times, sound effects); then the next
beat in reach is tried, and a cut with none stays where it is with a warning. Transitions stay as
they are (they start on the cut). Subtitle cues you wrote move with the start of the scene they
begin in; word timings of narration are measured after snapping, so they match the speech. The
render prints one line per cut:

```text
beat sync: 5 of 5 cuts on a beat, mean shift 120 ms
  cut into `count`: 2367 -> 2500 ms (beat 2500 ms, +133 ms)
  ...
```

**Detection** (`vimmer-media/src/beats.rs`, no dependencies beyond ffmpeg for decoding): the
music is decoded to mono 22050 Hz; an onset envelope is the spectral flux of log-compressed
magnitudes in 24 log-spaced bands (a hand-written FFT, 1024-sample Hann window every 128
samples), so a broadband hi-hat does not outweigh a kick; the tempo is the autocorrelation peak
between 60 and 200 BPM, weighted toward 120 BPM so the octave a listener would tap wins; beats
come from Ellis-style dynamic programming (onset strength plus the best predecessor about one
period back, penalised by the squared log of the gap ratio), weak or off-period beats at either
end are dropped, and each beat is moved onto the attack under it (the steepest energy rise
within 30 ms, which removes the ~13 ms early bias of a 46 ms window). The downbeat is the phase
of four with the most low-band onset energy. Confidence (0..1) combines how periodic the onsets
are at the tempo and how many beats sit on an onset; below 0.5 the render does not snap and
warns. Results are cached in `public/generated/beats/` by a hash of the file's bytes, so a file
is analysed once. The same file always gives the same beats.

When detection is wrong (rubato, a beatless intro, swing), give the grid by hand; detection is
then skipped:

```json
"beats": { "bpm": 96, "offset_ms": 750 }
```

A beat every `60000 / bpm` ms from `offset_ms` (from the start of the file). Detected and
hand-set beats repeat each time the music loops.

```bash
# Tempo, confidence and the first beats (or --json for everything; --cache-dir to cache)
rust-core/target/release/vimmer beats remotion-renderer/public/assets/music/beat-96bpm-intro.m4a
```

```text
tempo: 96.00 BPM
confidence: 0.94
beats: 32 in 20750 ms
first beats (ms, | = bar start): |750 1375 2000 2625 |3250 3875 4500 5125
```

On the bundled test tracks (`public/assets/music/`, synthesized with a known grid) detection is
exact to the BPM and within 1 ms of every beat; `assets/pad-loop.m4a`, a chord pad without a
beat, reports confidence 0.11 instead of a confident wrong tempo. In the editor, the Music tab has
the beat sync settings and **Detect beats**, which draws the beats on the timeline ruler (bar
starts taller) and lets scene edges snap to them while dragging. The preview shows the cuts where
the durations put them; the render moves them.

## Sound effects

Any number (up to 16 per scene) of short sounds, each at a moment of its scene:

```json
"sfx": [
  { "src": "assets/sfx/pop.wav", "on": { "layer": "title", "event": "enter" } },
  { "src": "assets/sfx/whoosh.wav", "at_ms": 1800, "volume": 0.6 },
  { "src": "assets/sfx/ding.wav", "at_ms": 200, "volume": 0.8, "duck_music": true }
]
```

- `at_ms`: from the scene start, inside the scene; or `on`: when a layer of the scene enters
  (its `start_ms`) or starts to exit (the first frame of its exit animation, or its `end_ms`
  without one). Exactly one of the two.
- `volume` 0..1 (default 0.8). `duck_music` (default false) lowers the music under the effect the
  way narration does; otherwise effects play over the music without ducking it.
- `src`: an audio file under `public/` (`.wav`, `.mp3`, `.m4a`, `.aac`, `.ogg`, `.flac`, `.opus`).

Effects are mixed into the soundtrack with the scene audio: each starts on its frame (the scene's
start frame plus its time rounded to a frame, the same rule as scene audio; a layer event uses the
frames the renderer animates) at an exact sample, and plays to its end, past the scene if it is
long (only the video's end cuts it). When a timeline has at least one effect, the mix goes through
a lookahead limiter (`alimiter`, ceiling 0.9, delay-compensated so nothing moves in time; below
the ceiling it changes nothing) so stacked effects cannot clip. Timelines without effects mix
exactly as before. The editor preview plays them too.

**Loudness.** In a video where somebody speaks (narration, a voice-over, or a clip at full volume) the
finished mix is measured (`ebur128`) and, when it is quieter than -15 LUFS, raised as a whole by up to
12 dB through the same limiter, so it is as loud on a phone as other videos. It is never lowered, and
speech, music and effects keep their balance. The editor preview plays the mix as it is, so it can be
quieter than the film.

Bundled effects, synthesized with ffmpeg (see `public/assets/sfx/README.md`): `whoosh`,
`swoosh-down`, `pop`, `click`, `ding`, `riser` (a 2 s build-up). In the editor, each scene has a
**Sound effects** list: add one from the bundled set, play it at a time or on a layer's enter or
exit, set its volume and ducking; every change is one undo step.

`fixtures/beats-sfx-demo.json` uses both: six scenes of uneven length over the 120 BPM test
track with beat sync on (all five cuts snap, mean shift 120 ms), a narrated scene, a wipe, and
nine effects, six of them on layer events.

## Images and audio

In the Inspector, the Image and Audio source fields have a **Choose** button (desktop app).
It opens a file dialog and copies the file into `remotion-renderer/public/assets/` (a
second file with the same name gets a `-2` suffix; an identical file is reused). The
timeline stores `assets/<name>`. The preview reads the public folder from disk, so new files
show without a rebuild. Typing a path still works in both the browser and the desktop app.

## Narration (local TTS)

A scene with **Narrate the text** checked (Inspector, 朗读 Narration) gets its speech generated
before it is needed: its spoken line (`narration.text`, see [above](#narration-and-spoken-lines-narration-narrationtext)), else its `text`, is synthesized with **Kokoro**
(the default since the voice-over work; see below) and converted to WAV. A scene whose `voice`
names a macOS `say` voice (Samantha, Tingting, Kyoko …: what old projects have) is still spoken
by `say`, exactly as before; the editor shows 「这个声音已不推荐」 there with a one-click
「换成 Kokoro」 (Tingting → `zf_001`, Kyoko → `jf_alpha`, Samantha → `af_heart`, male voices to
male voices). `--tts say` (or `VIMMER_TTS=say`, or the render panel) speaks every scene with `say`. The scene is stretched to fit the speech,
plus 300 ms. Files are cached in `remotion-renderer/public/generated/tts/`, keyed by voice and
text. A scene that already has its own audio file keeps it. The desktop app synthesizes
pending narration in the background after edits and the preview plays it; what has not been
synthesized by then is synthesized when you render. Local narration needs macOS. Paid Azure
voices are an option per scene or per language: see [Paid voices](#paid-voices-azure).

### Paid voices (Azure)

A scene whose voice is an **Azure neural voice** (`ja-JP-NanamiNeural`, `zh-CN-XiaoxiaoNeural`,
`en-US-JennyNeural`, …: its own `narration.voice`, or the timeline's default for its language in
`settings.tts.voices`) is spoken by Microsoft Azure Speech, under any engine; every other scene
keeps Kokoro or `say` (`vimmer_media::azure_tts`, `vimmer-scheduler/src/narrate.rs`).
- **Cost.** Azure bills by character: every character sent, each Chinese character (kanji)
  counting as two; neural voices are $15 per million characters pay-as-you-go, and a free (F0)
  Speech resource includes 500,000 characters a month (Azure's pricing page, 2026-11). Clips are
  cached like the others (`<scene>-azure-<hash>.wav`, by voice and text), so listening again or
  rendering again costs nothing.
- **Never without asking.** A clip not cached yet is made only when allowed: the editor asks
  before a render or a ▶ Listen that would make one ("2 scenes use a paid Azure voice …: 1,200
  characters, about $0.02 …"; the desktop command `paid_narration_estimate` says what is missing,
  nothing is made), and the CLI takes `--allow-paid-voices`. Without it the render stops and
  says what it would cost. Background synthesis after edits never makes a paid clip; until a clip
  is made its length is estimated like Kokoro's.
- **Key.** `AZURE_SPEECH_KEY` and `AZURE_SPEECH_REGION` (your Speech resource's key and region,
  e.g. `japaneast`), from the environment or `~/.zshrc` (the desktop app reads them like the
  Anthropic key). The key is given to `curl` on its standard input, never on a command line, and
  never appears in a message.
- **As the engine.** Choose "Azure" as the render panel's voice engine (`settings.tts.engine:
  "azure"`, `--tts azure`): every scene that names no voice speaks its language's Azure voice
  (the panel's default voice for the language, else Azure's default: Xiaoxiao, Nanami, Jenny); a
  scene that names a Kokoro or `say` voice keeps it. The cost is asked first as before.
- **Speaking styles.** A voice may carry a style after a colon:
  `zh-CN-YunxiNeural:narration-relaxed`, `zh-CN-YunjianNeural:documentary-narration`,
  `ja-JP-NanamiNeural:cheerful`, `en-US-AriaNeural:narration-professional`. The pickers show the
  styles each offered voice has (`STYLES` in `vimmer-media/src/azure_tts.rs`, from Azure's voice
  list; Keita, Aoi and Daichi have none). Sent as `<mstts:express-as>`.
- **Pace.** `settings.tts.rate`: percent faster (negative: slower), for Azure voices; the render
  panel offers −20% to +30%. A style or a pace is part of the clip's cache name (a new one makes
  a new clip); at the voice's own pace with no style the name is as before, so earlier clips are
  still used. Clips are now 48 kHz (`riff-48khz-16bit-mono-pcm`); those made at 24 kHz stay.
- **Picking one.** The scene's voice picker lists a few Azure voices per language under
  "… · Azure (paid)" and shows what the line will cost; the render panel's default voices list
  them too (they speak under either engine). Any other Azure voice name works when typed into a
  timeline. `settings.tts.voices` set to an Azure voice of another language is reported by the
  check.

### Kokoro narration (the default, local)

[Kokoro-82M](https://huggingface.co/hexgrad/Kokoro-82M) is a small neural TTS that sounds much
more natural than `say`. Vimmer runs its ONNX build ([kokoro-onnx](https://github.com/thewh1teagle/kokoro-onnx))
locally through a Python helper; nothing is sent anywhere and nothing costs money. It is the
default engine: render, 试听 Listen, the CLI, `vimmer check`, the desktop app and the generator
all use it unless `say` is chosen.

**Install** (once; about 730 MB of models, Python 3.10–3.12; works on Intel Macs, where the
PyTorch build of Kokoro has no wheels):

```bash
sh rust-core/crates/vimmer-media/scripts/install_kokoro.sh
```

It creates the venv `~/.local/share/vimmer/kokoro-venv` from
`rust-core/crates/vimmer-media/scripts/requirements.txt` (kokoro-onnx, onnxruntime, misaki[zh,ja],
unidic-lite, soundfile) and downloads into `~/.local/share/vimmer/models/kokoro/`:
`kokoro-v1.0.onnx` + `voices-v1.0.bin` (release `model-files-v1.0`), `kokoro-v1.1-zh.onnx` +
`voices-v1.1-zh.bin` (release `model-files-v1.1`) and `config-v1.1-zh.json` (from
`hexgrad/Kokoro-82M-v1.1-zh`).

**Switches** (a flag wins over the timeline's `settings.tts.engine`, which wins over the variable;
an engine the timeline asks for and this machine lacks is an error that shows `--tts say`):

| What | Flag | Variable | Default |
|---|---|---|---|
| Engine | `--tts say\|kokoro` | `VIMMER_TTS` | `kokoro` |
| Interpreter | `--kokoro-python` | `VIMMER_KOKORO_PYTHON` | `~/.local/share/vimmer/kokoro-venv/bin/python` |
| Models | `--kokoro-models` | `VIMMER_KOKORO_MODELS` | `~/.local/share/vimmer/models/kokoro` |

```bash
cd rust-core && cargo run -p vimmer-cli -- ../fixtures/word-subtitles-demo.json \
  -o /tmp/kokoro.mp4 --remotion-dir ../remotion-renderer --tts kokoro
```

The desktop app's render panel has the switch (Kokoro first); it also reads the same variables,
as long as they reach the app's environment (e.g. `launchctl setenv VIMMER_TTS say`).

**Voice picker.** The scene inspector lists Kokoro voices by language and gender with Chinese
labels (中文 女声 1–5 / 男声 1–5, 美式/英式 女声/男声, 日语 女声/男声) and a ▶ 试听声音 button: a short
sample made locally with the render's own narration code (a one-scene timeline
`voice-sample-<voice>`), cached in `generated/tts/` like any clip.

**Languages and voices.** The language comes from the text, by the same rule as recognition:
any kana → Japanese, other CJK ideographs → Chinese, anything else → English.

| Language | Model | G2P | Default voice | Others |
|---|---|---|---|---|
| zh | v1.1-zh | misaki `ZHG2P(version="1.1")` | `zf_001` | `zf_002`…, `zm_009`… (100 voices) |
| ja | v1.0 | misaki `JAG2P` | `jf_alpha` | `jf_gongitsune`, `jf_nezumi`, `jf_tebukuro`, `jm_kumo` |
| en | v1.0 | espeak-ng (bundled) | `af_heart` | `af_bella`, `am_michael`, `bf_emma`, `bm_george`, … |

Chinese uses the v1.1-zh model on purpose: v1.0's Chinese G2P runs syllables together
(「已有」 comes out as 「你有」). A scene's `voice` is used when it is a Kokoro voice for that
language (`zf_…`/`zm_…` for Chinese, `j…` for Japanese, `a…`/`b…` for English). A `say` voice
such as `Tingting` keeps `say` (see above); a Kokoro voice of another language is ignored with
a warning and the default is used. In `say` mode a Kokoro voice name is replaced by the `say`
default with a warning.

**English inside Chinese** (「我们用 Python 制作视频」) is read in English: the English words go
through misaki's espeak fallback, which uses the espeak-ng library kokoro-onnx already ships, so
no spaCy model or other download is needed. It is an espeak pronunciation, plainer than the
English model's own G2P. Latin words inside Japanese text are left to misaki's Japanese G2P.

**Cache.** Kokoro files are named `<scene>-kokoro-<hash>.wav` in `public/generated/tts/`; the
hash covers the engine, the model files (name and size), voice, language, speed and text.
`say` files keep their old `<scene>-<hash>.wav` names and keys, so switching engines never
mixes the two and old caches still hit.

**Speed.** One helper run per render synthesizes every clip that is not cached, so the models
load once. On a 4-core Intel Mac: about 25 s of start-up (imports, jieba, models), then roughly
real time (a 5 s clip takes about 5 s). The run is killed after 180 s plus 1 s per character,
and when the render is cancelled.

**Kokoro missing.** When a scene needs Kokoro and it cannot run (interpreter or model file
missing, the helper fails or times out), the render (and 试听) stops with an error that names the
scenes and says how to fix it: run `install_kokoro.sh` (Python 3.10–3.12), or choose `say`. It
never switches to `say` on its own. Scenes that all name `say` voices need no Kokoro. A cancel
stops the helper and cancels the render.

**Limits.** Speed is fixed at 1.0 (no DSL field). Korean and other languages are read as
English. Word-by-word subtitles work unchanged with Kokoro audio (recognition and alignment
do not care which engine spoke).

## Voice-over, recording and alignment (旁白、录音、对齐)

### Voice-over track (`voiceover`, 旁白音轨)

A timeline-level list of recorded or imported speech clips on the video's own clock:

```json
"voiceover": [
  { "id": "vo-1", "source": "assets/recordings/voiceover-1.wav", "start_ms": 2000,
    "trim_start_ms": 120, "trim_end_ms": 300, "gain": 1.2 }
]
```

- `start_ms` is from the video start; `trim_start_ms` / `trim_end_ms` cut that much off the
  file's start / end (default 0); `gain` is linear, 0–4 (default 1). Defaults are not written,
  and an empty track is not written at all, so old timelines are byte-identical.
- Clips never overlap. The render places each on the frame of its `start_ms`, mixes it once over
  the joined video like scene audio (chunked = full, sample for sample) and **ducks the music
  under it** like narration. A clip that runs past the end of the video is cut there.
- `vimmer check`: `voiceover.missing`, `voiceover.unreadable`, `voiceover.overlap` (with the
  start that fixes it), `voiceover.past_end`, `voiceover.longer_than_video`, `voiceover.clipping`
  (a gain that pushes the peak to full scale) and the usual file levels. Bad ids, gains and
  starts after the end are validation errors.
- Editor: the **旁白 Voice-over** lane on the timeline (drag a clip to move it, drag its edges
  to trim, Delete to remove, drop an audio file from the project's assets onto the lane) and
  the **旁白** tab (add a file at the playhead, the clip list, start / trims / gain of the
  selected clip). Every drag or edit is one undo step; the preview plays the track in sync.
- **本幕音频（跟着场景走）**: a scene's own `audio` still plays inside its scene only and stops at
  the cut (old projects, synthesized narration, a sound tied to a shot). **移到旁白音轨** moves
  the file onto the voice-over track at the same absolute time (one undo step; the scene's
  narration setting is switched off so nothing is synthesized in its place). `audio.cut_off`
  suggests it.
- The editing assistant can move, trim, retime and remove clips (`voiceover` is whitelisted
  and documented in its prompt); it never invents a file.

### Recording (录音) and the teleprompter (提词器)

- **🎙 录这一幕** in the scene inspector: the scene's script (its spoken line, else its text) in
  large type, a 3-2-1 countdown with the input level meter already moving, recording with a
  timer and **■ 停止**, then play back, **重录**, **丢弃** or **保留**. Keeping saves the take as
  `assets/recordings/<scene>-<n>.wav` (never overwriting an earlier take) and sets the scene's
  `audio`; a take longer than the scene can lengthen the scene in the same undo step.
- **🎙 录制整段旁白（提词器）** in the 旁白 tab: every scene's script in order in big type, from 0:00
  or from the playhead. While recording, the preview's playhead follows the take (silently, so
  the speakers are not recorded) and the scene being read is highlighted. **保留到旁白音轨** puts
  the take on the track at the chosen start; a take that overlaps clips is refused unless
  「替换重叠的片段」 is ticked. One undo step.
- Takes are WAV, 48 kHz, mono, 16-bit, captured with `getUserMedia` + Web Audio in the page
  (echo cancellation, noise suppression and auto gain off; resampled when the device runs at
  another rate). **Desktop app:** the `save_recording` command stores the take in the open
  project (`assets/recordings/`), or in `public/assets/recordings/` without one, converting any
  other WAV format with ffmpeg. macOS asks for the microphone the first time; the prompt text
  comes from `desktop/src-tauri/Info.plist` (`NSMicrophoneUsageDescription`), which Tauri embeds
  in the `tauri dev` binary and bundles in the app. In `npm run dev` started from a terminal,
  macOS attributes the request to that terminal app (allow it under System Settings → Privacy &
  Security → Microphone). **Browser editor:** the dev server's `POST /__vimmer/recording` stores
  it in `public/assets/recordings/` (git-ignored).

### Subtitles for recordings

Word-by-word subtitles and `--auto-subtitles` also work for recorded speech, with the same local
whisper path as synthesized narration:

- **Recorded scene audio**: a scene `audio` file inside a `recordings/` folder (what the recorder
  makes). Other scene audio (music, sounds) is never treated as speech.
- **Voice-over clips**: always. A trimmed clip is recognized from a trimmed copy
  (`generated/voiceover/`), so word times are what is heard.
- The words are aligned to the known script: the scene's spoken line or text, or for a voice-over
  clip the scripts of the scenes it plays over, joined in order. Without a script the recognized
  text is shown. Cues stay inside their clip: words after a recording's scene cut, or after a
  voice-over clip's end or the end of the video, get no cue.
- Synthesized narration is timed exactly as before.
- **Speech in video clips**: a clip that is heard (`volume` above 0) in a scene without its own
  audio is recognized too, from the clip's extracted sound in the media cache. It has no script, so the recognized text
  is shown, with word timing. As with narration, cues are made with `--auto-subtitles on` (or
  `all`; Auto-subtitles in the render panel), and cues the timeline already has over the clip get
  word timing. Not when the timeline has a voice-over track (it carries the speech), and of two
  clips sounding at once only the earlier one. A clip with music or noise and no speech can get
  wrong cues from the recognizer: mute it, or leave auto-subtitles off.

### Align scene cuts to the voice-over (按旁白对齐场景)

A voice-over recorded at its own pace rarely matches cuts drawn before it. **按旁白对齐场景**
(旁白 tab, for the selected clip or the first one) recognizes the clip, aligns it to the
scripts of the scenes it plays over, and proposes lengths so every cut between two of those
scenes lands in the pause between their sentences (the middle of the pause, at most 150 ms
before the next sentence). The first covered scene keeps its start and the last its end (or the
last word + 300 ms when later); scenes outside the clip's range keep their lengths; no scene
gets shorter than it needs. The tab shows old → new lengths and when each scene is spoken;
**应用** applies them as one undo step.

```bash
# The same from the command line (JSON with --json; --apply writes the changed timeline)
vimmer align-scenes fixtures/voiceover-demo.json --public-dir remotion-renderer/public --json
```

Desktop app: the `align_scenes` command. Browser dev editor: `POST /__vimmer/align`.

`fixtures/voiceover-demo.json` is a 14 s demo: one voice-over clip across four scenes
(`assets/voiceover-demo.wav`, made locally with `say`), music that ducks under it, and scene
lengths a little off so that 按旁白对齐场景 has something to propose. Render it with
`--auto-subtitles all` for subtitles from the voice-over.

## Word-by-word subtitles (local speech recognition)

Each speech source (narration, recording, voice-over clip, a clip's own sound) is recognized once,
when time is resolved (a render, the desktop app's background work, or
`vimmer resolve --mode recognize`), with
[whisper.cpp](https://github.com/ggml-org/whisper.cpp) (`whisper-cli`, run as a child process,
fully offline) and the result is aligned back to the scene text. Subtitles always show the
script, never the recognizer's spelling; recognition only supplies the timing. Chinese,
English and Japanese are supported (any language whisper knows works).

```bash
brew install whisper-cpp
mkdir -p ~/.local/share/vimmer/models
curl -L -o ~/.local/share/vimmer/models/ggml-large-v3-turbo-q5_0.bin \
  https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin
cd rust-core && cargo run -p vimmer-cli -- ../fixtures/word-subtitles-demo.json -o /tmp/words.mp4 --remotion-dir ../remotion-renderer
```

Where things live:

- **`whisper-cli`**: the lookup order is `--whisper-cli`, then `$VIMMER_WHISPER_CLI`, then `whisper-cli`
  on `PATH`. A self-built copy at `~/.local/bin/whisper-cli` is found only when `~/.local/bin` is on
  `PATH`; otherwise pass it explicitly, e.g. `export VIMMER_WHISPER_CLI=$HOME/.local/bin/whisper-cli`.
- **Model**: `~/.local/share/vimmer/models/ggml-large-v3-turbo-q5_0.bin` (the default when
  `--whisper-model` and `$VIMMER_WHISPER_MODEL` are not set).
- **Intel Mac**: builds for x86_64 run whisper CPU-only (see Timing below). Expect it to be slow
  with the large model; use a smaller model for quick checks.

- **Two switches.**
  - `--word-subtitles on|off` (default **on**): add word timing to subtitle cues that cover a
    synthesized narration. Scenes without narration, and cues that already have `words`, are
    left alone.
  - `--auto-subtitles off|on|all` (default **off**): also create cues from the narration text
    for narrated scenes that no cue covers. Off by default so an existing timeline renders the
    same subtitles it always did; when nothing needs timing, whisper is not even looked up.
    - `on` skips a scene whose whole narration is already on screen as text, so the same
      sentence is not shown twice (animated scene text above, subtitle below). Narration counts
      as on screen when its letters and digits, in order, appear in the text the scene shows
      while it plays: the scene `text`, then `text` layers and lower-third titles/subtitles on
      screen at any time from the narration start to the scene end (layers under the scene text
      first, in drawing order). Case, punctuation (ASCII or CJK), whitespace and full-width forms
      are ignored, so `你好，世界。` matches `你好, 世界` and `ＡＩ` matches `AI`. Narration that only
      partly appears (a sentence under a short headline) is still subtitled. The render log
      lists the scenes that were skipped. Narration always speaks the scene `text`, which the
      renderer always draws, so today `on` creates no cues for synthesized narration (and runs
      no recognition for it); use `all` for captions.
    - `all` creates cues for every narrated scene, even when its text is on screen (the old
      `on`; captions for accessibility).
    - Cues already in the timeline are never removed and get word timing in every mode.
- When `whisper-cli` or the model is missing, narration that `on` or `all` would subtitle still
  gets its cues, timed by the length of the text; subtitles already there stay exactly as they
  were (the render prints one warning). Recognition stops when the render is cancelled, and gives up after
  180 s plus 30× the audio length (then plain subtitles are kept and later clips are skipped).
- **Engine**: `whisper-cli` from PATH, or `--whisper-cli` / `$VIMMER_WHISPER_CLI`. Model:
  `--whisper-model` / `$VIMMER_WHISPER_MODEL`, default
  `~/.local/share/vimmer/models/ggml-large-v3-turbo-q5_0.bin`. Language: `--whisper-language`
  (`zh`, `en`, `ja`, … or `auto`); by default it is guessed from each scene's text (kana → ja,
  other ideographs → zh, Latin → en). The scene text is also passed as whisper's prompt.
- **Timing**: `-ojf` token timestamps. `VIMMER_WHISPER_DTW=1` adds DTW token timing (with
  flash attention off); it is off by default because on an Intel Mac it nearly doubled
  recognition time with no visible gain on TTS speech. On Intel Macs whisper runs CPU-only
  (`-ng`): the Metal backend returned garbage there (`VIMMER_WHISPER_GPU=1/0` overrides).
  Every whisper call encodes a full 30 s window, so clips of the same language are joined
  (1 s of silence between them, at most 28 s per call), recognized once, and split back by
  offset. Results are cached per speech source in `public/generated/whisper/<key>.json`. Expect roughly
  40 s per clip with large-v3-turbo on a 4-core Intel CPU; a smaller model
  (`--whisper-model …/ggml-small.bin`) is much faster.
- **Alignment**: the script is cut into units (an English word with its punctuation; one
  Chinese character; one Japanese mora, so `きょ` stays together). Recognized words are cut the
  same way and the two sequences are aligned by edit distance, where pairing two different
  words costs their character distance. Misheard words keep their slot, missed words are
  interpolated between neighbours by length, extra words are ignored.
- **Cues**: subtitle cues overlapping a narrated clip get `words` for their own text. With
  `--auto-subtitles all` (or `on`, when the narration is not on screen), a clip no cue covers
  gets cues generated from the script: a sentence
  end closes a line, and a long line breaks at a comma or before the word that overflows.

Each cue can carry absolute word times, which must lie inside the cue, in order and without
overlap (zero-length words are allowed). Empty `words` is omitted from the JSON, and cues
without words render exactly as before:

```json
{ "start_ms": 1000, "end_ms": 2600, "text": "你好世界。",
  "words": [ { "text": "你", "start_ms": 1000, "end_ms": 1200 }, { "text": "好", "start_ms": 1200, "end_ms": 1500 },
             { "text": "世", "start_ms": 1500, "end_ms": 1800 }, { "text": "界。", "start_ms": 1800, "end_ms": 2100 } ] }
```

The renderer shows the spoken word in yellow, words already said in white and words to come
dimmed. After a word ends it stays yellow for 6 more frames (so short pauses do not flicker),
but never past the start of the next scene that does not open with a transition. Chunked
renders clip words with their cue: words outside a chunk become zero-length at its edge, so a
line split across two chunks reads the same in both, and since chunks only split at such scene
starts, every word has the same state on every frame as in a full render.

- **Edited cues.** `words` must spell the cue's `text` (whitespace aside). When they do not,
  e.g. the text was edited after timing, the renderer shows the cue as one plain line and the
  render times it again from the narration (with a warning); such a JSON is still valid. The
  Studio drops a cue's `words` as soon as its text, start or end is edited.
- **Which narration times a cue.** A cue that overlaps several narrated scenes (an imported
  SRT line that starts just before a scene ends, say) is timed from the scene whose script
  contains most of its text. A cue whose words would mostly be zero-length (most of its text is
  not in that narration) stays plain instead of showing a line that never lights up.

## Studio (editor)

A browser editor in `remotion-renderer/editor/`. The preview is the same `Timeline`
composition the renderer uses, running in `@remotion/player`.

```bash
cd remotion-renderer && npm install && npm run editor   # http://localhost:5180
```

- **Preview**: Remotion Player with frame sync. Space plays and pauses.
- **Timeline**: scene, keyframe, layer, subtitle and audio tracks. Click the ruler to scrub, drag a
  scene's right edge to change its duration, and zoom with the slider. Edges snap to
  neighbouring boundaries and show a cyan guide. The **Layer** row shows the selected layer's
  time and its keyframes; drag a keyframe to retime it (kept between its neighbours and inside the
  layer), Delete removes it.
- **Inspector**: edit scene text, duration (applied on Enter or when the field loses focus),
  highlights, image, motion and audio, and edit subtitle cues. Add a cue at the playhead.
- **Layer keyframes**: a selected layer lists its keyframes. **+ Keyframe at playhead** adds one
  holding the layer's pose at that moment; click one to select it and jump the playhead there,
  then edit its time, x/y offset, scale, opacity, rotation and ease (the renderer's easings).
  Validation mirrors vimmer-dsl: sorted, no two at the same time, inside the scene, value ranges.
- **Subtitle position**: with a cue selected, drag the subtitle box in the preview. It snaps to
  the center lines and the title-safe area (dashed) and shows its guides; arrow keys nudge 1 px
  (Shift: 10 px). The Subtitles tab has the exact `x`/`y` and **Reset to the built-in place**. This
  writes `subtitle_box` and moves every cue.
- **Toolbar**: format switch, undo and redo (⌘Z / ⇧⌘Z; in a text field the field's own undo
  applies), import and export JSON. One gesture is one undo step: a drag, an add, a run of typing
  in one field (until it loses focus or a second passes), a run of arrow-key nudges. Selecting is
  not a step. Validation mirrors the Rust rules and appears above the workspace.
- **Brand** tab: the six brand colors (picker plus hex field; empty = built-in), heading and body
  font (family and file), logo (file, corner, size, margin, opacity, hidden scenes), Load / Save
  `brand.json`. Template scenes are added with **+ Scene** (Built-in); their params are a form in
  the Scene tab. Every change is one undo step.
- Template scenes are previewed in place, expanded by `vimmer expand` (dev server) or the same Rust
  function in the desktop app, about 150 ms after each change. A static build cannot expand them
  and shows only the brand background with a note.
- The draft autosaves to localStorage. Export JSON, then render it with the CLI.

### Editing on the timeline

- **Scenes.** Click selects; ⇧-click a range, ⌘-click adds, ⌘A all. Drag a block (or ⌥←/→) to
  reorder; `+ 场景` inserts after the selection. ⌘C / ⌘X / ⌘V copy, cut and paste scenes through
  the system clipboard, also into another project (its files are imported there). ⌘D duplicates,
  Delete removes (never the last scene).
- **Split** (`S`, ⌘B, ✂): cuts the scene under the playhead in two. A background clip continues
  across the cut, keyframes and layers are divided, sound effects go to the half they fall in;
  a cut inside speech is refused; the total length does not change.
- **Clips.** A scene with a background clip shows its thumbnails; a frozen tail and each loop
  are marked. The **片段 Clip** row shows the whole file of the selected scene: drag its ends to
  set the in and out points, its middle (or ⌥-drag the scene block) to slip both; the preview
  follows the handle. A scene that follows its clip changes length with it; any other keeps its
  length. **铺到所选场景** lays one file under several selected scenes with trims that continue
  from one to the next (it stops when the file runs out); after a length change the block offers
  ⟲ 重新铺开.
- **Sound and subtitles.** Scene audio, voice-over clips and audible clips draw their waveforms.
  Scene audio can be dragged (its offset), subtitle cues moved and trimmed; an automatic cue that
  is moved becomes yours. Drags snap to cuts, the playhead and beats.
- **Keys.** `L` plays and speeds up (2×, 4×), `K` pauses, `J` slows down or steps back a second
  (the player cannot play backwards); ←/→ one frame (⇧: ten), ↑/↓ previous / next cut, Home / End,
  ⌘+ / ⌘− zoom, ⇧Z fit. `?` lists them. No key acts while a text field has focus.
- **Inspector and preferences.** The scene inspector has five collapsible sections (画面, 文字,
  声音, 时长与编排, 图层) with a one-line summary each; a scene's voice is one choice
  (合成旁白 / 录音 / 音频文件 / 无). **偏好设置** (toolbar and Home) holds the tool paths, the
  default engine for new projects, background synthesis, render defaults and the projects folder,
  and shows which tools were found; a preference wins over the environment variable of the same
  purpose and takes effect without a restart.

### AI and your media

- **Transcripts (local).** After import, media with sound is transcribed on this machine with
  whisper (never sent anywhere); the sentences go into `media.json` (`transcript`), the word times
  stay in the recognition cache the render also uses.
- **分析素材… (sent only when you ask).** The asset panel sends a few down-scaled frames of each
  chosen file (6, up to 12 for long clips; one for an image) with its transcript and basic facts
  to the API, after a confirmation that lists the files, the number of images, the model, the
  estimated cost and the address the request goes to. No original files, absolute paths, project
  name or other assets are sent. The result (`understanding`: summary, tags, shots with times,
  quality notes) is stored in `media.json`; a file whose content changed is marked as needing
  analysis again. The model is chosen in 偏好设置 (Haiku 5.5 by default). The panel shows and
  searches summaries, tags and transcripts.
- **The assistant picks by content.** Its asset list carries those descriptions and transcript
  sentences (within a size budget: long ones are shortened, no file is dropped; un-analyzed files
  are marked). It chooses a file by what it shows or says, sets trims from shot and sentence
  times, and asks instead of guessing when nothing matches.
- **按素材出片.** Choose files and write one sentence of intent (optionally a length and format):
  the model proposes an ordered cut using those files, converted by fixed rules into scenes
  (speech keeps its sound and gets no narration; silent footage with narration is muted and
  follows the narration; images get a slow move). Only stored text is sent, no pictures. The
  proposal replaces the scenes or is appended, as one undo step.
- **口播剪辑 (local).** For a video with speech: its recognized words as editable text. Deleting
  words removes that span from the cut; one click removes long silences or filler words; repeated
  takes are marked for you to choose. The kept spans become scenes over the same file.
- **Where requests go** (with Claude; for others see "Another AI than Claude"). The desktop app
  sends its model requests to Anthropic with
  `ANTHROPIC_API_KEY`: by default (偏好设置 → 接口地址 → Anthropic) it starts its helpers
  without `ANTHROPIC_BASE_URL` and `ANTHROPIC_AUTH_TOKEN`, so a shell that routes other tools
  elsewhere does not affect it, however the app was launched. "跟随环境" keeps the SDK's own
  behaviour (follow the base URL, prefer the auth token). 偏好设置 shows the effective address,
  which credential is present (never its value), what is being ignored, a hint when the key does
  not look like an Anthropic key, and 测试连接. The `vimmer` command line always follows the
  environment.
- Command line: `vimmer assets transcribe | understand <project> [--ids …] [--estimate]`,
  `vimmer generate-from-media <project> --intent "…" [--ids …] [--seconds N] [--estimate]`.

## Breaking down a finished video (`vimmer breakdown`)

The first step of "import a finished video, get an editable project with its structure": a
local analysis of the video's skeleton. Nothing is sent anywhere and no model is called; there
is no UI yet. The measurements, the rejected alternatives and the known failure cases are in
`docs/导入成片-第1步-本地分析-报告.md`.

```bash
vimmer breakdown clip.mp4                    # the shot table
vimmer breakdown clip.mp4 --out /tmp/bd      # + breakdown.json, frames/shot-NN.jpg, sheet.jpg
vimmer breakdown clip.mp4 --json             # the vimmer-breakdown/1 JSON on stdout
# --no-text / --no-speech / --no-music, --language zh, --force (ignore the cache)
```

- **Shots** from the pixels (every frame decoded at 128 px): hard cuts frame-accurate, dissolves,
  fades through black/white, wipes and other transitions with their length. A flash, a burned-in
  caption changing and a title popping in are not cuts; a change of only part of the picture is
  a cut with low confidence (`?` on the contact sheet), dropped when the text recognized before
  it is still there after it. A change after which the very same text is there and less than
  half of the picture changed (a row lit up, tinted or underlined) is not a cut either. Shots
  under 0.2 s are merged; under 0.5 s flagged `short`. Each shot has a representative frame (the
  stillest between 40 % and 85 % of it).
- **Steps inside a shot**: when the layout stays and one region changes (a highlight moving down
  the rows of a teaching card, the items of a list appearing one by one), the shot has `steps`,
  each with its time, the region that changed (fractions of the frame), its kind (`highlight`,
  `appear`, `change`), the text items in the region and the sentences said during it. A step
  starts only on a layout that was still for half a second, so animations coming in are not
  steps; footage that keeps moving has none, and with text recognition a step with no text in
  its region and nothing said during it (a player's control bar) is dropped. The contact sheet
  outlines each step's region.
- **Text on screen** with the macOS Vision framework (Chinese, Japanese, English), read every
  0.5 s in each shot (a frame whose thumbnail has not changed reuses the text read before it, so
  a static card is read once) and merged into **items**: text, box (fractions of the frame), when it is
  visible, size (line height / frame height) and kind: `title`, `body`, `caption`, `label`,
  `watermark`. A caption that repeats the speech heard while it shows has `matches_speech`.
  Vision is reached through a small Swift helper compiled on first use with the system's `swiftc`
  into `~/Library/Caches/vimmer/ocr` (`VIMMER_OCR_HELPER` names a prebuilt one). Without it the
  analysis runs and says text recognition is unavailable and why.
- **Layouts**: shots whose text sits in the same places at the same sizes (a drill video's
  cards, a deck's slides) are one layout with named slots (`title`, `body 1`, `label`,
  `watermark` ...); each of its shots gives the text of each slot, so a video of 165 cards reads
  as one scene and a table of rows.
- **Speech** through the usual whisper setup, each 30-second window recognized without the text
  before it as context (on long videos whisper otherwise loops on one sentence for minutes), split
  by shot (a sentence goes whole to the shot where most of it is spoken). A sentence repeated
  for 30 s or more, or 6 times in a row, is recognition looping: it is dropped, listed under
  `speech.unreliable`, and the shots it covered say `unreliable`; **music**: tempo and beat confidence (`vimmer beats`), and how many
  cuts fall within 70 ms of a beat compared with chance.
- **The JSON** (`vimmer-breakdown/1`): `video` (size, fps, length, orientation, `background` and
  `accent` colours), `text_recognition` / `speech` / `music` (each says whether it ran and why
  not), `shots[]` (`start_ms`, `end_ms`, frames, `starts: {kind, transition_ms}`, `confidence`,
  `note`, `short`, `frame`, `text[]`, `speech: {text, sentences}`, `on_beat`, `steps[]`) and
  `timings`, and `layouts[]` with each shot's `layout`. `steps` came with analysis version 2 and
  layouts with 3 (the schema name is unchanged: older documents simply have none, and are
  analysed again when read from the cache). It is
  cached by the file's content key in `<public>/generated/media/<key>/breakdown/`, next to the
  other derived files (outside a checkout: `~/Library/Caches/vimmer/media`), with the frames and
  the contact sheet; analysing the same file again takes milliseconds.
- **Speed** on an M1: a 60 s 1080p video takes about 21 s the first time (decoding and shots 1 s,
  text 11 s, whisper 7 s); shots alone (`--no-text --no-speech --no-music`) 3 s.
- **Accuracy** on rendered templates, scene-library samples and ffmpeg-made clips (report set,
  never tuned on): 53 of 55 boundaries found, 1 false, cuts within one frame; 95 of 97 texts
  found at 98.4 % character accuracy. Generated cards with highlights and lists: every step
  found. Real footage will be worse; the report says where.
- Library: `vimmer_media::breakdown` (`frames`, `shots`, `steps`, `text`, `speech`, `sheet`). The
  test set is made by `scripts/breakdown/` (`make_test_clips.py`, `make_card_clips.py`,
  `truth_from_timeline.py`) and scored by
  `eval_breakdown.py`; `ffmpeg_baseline.py` scores ffmpeg's own scene score for comparison.

## Remaking a finished video (`vimmer remake`)

Takes the structure of a finished video (its shots, the layout and roles of its text, its pacing,
what is said) and builds a **new, editable project** from the scene library with the same
structure. The reference's own pictures and sound are not used (only its text and speech, as
starting content to rewrite).

```bash
vimmer remake clip.mp4 --out ~/Documents/Vimmer/"My remake"     # analyses it first (vimmer breakdown, cached)
vimmer remake breakdown.json --out ./remake                     # or from a saved breakdown
vimmer remake long.mp4 --out ./part2 --part 2                   # the next part of a reference over 10 minutes
vimmer remake clip.mp4 --out ./remake --model-map               # let Claude map the scenes (asks first)
vimmer remake clip.mp4 --outline                                # print the cleaned outline, write nothing
```

What it does:

1. **Outline.** The breakdown becomes an ordered list of scenes (one per shot), cleaned by local
   rules, each counted in the output: R1 watermarks dropped, R2 burned-in captions dropped, R3
   unreadable text dropped, R4 words wrapped onto a phonetic line moved back to the line above,
   R5 phonetic lines kept but flagged; S1 speech the breakdown marks unreliable becomes unknown,
   S2 the speech takes the screen's wording where both say the same thing (names; not where they
   differ only by characters text recognition confuses, such as 日/曰 or `|`/I), and a correction
   learned that way applies to every scene, S3 a line read out (a sentence card) becomes the line
   said once per reading, with half sentences drifted from the neighbouring card dropped.
2. **Mapping.** By rules (the default, nothing leaves the machine): a scene's shape picks the
   library scene — rows highlighted in turn → *Rows in turn*, a big line with smaller lines →
   *Phrase card*, a heading and paragraphs → *Text slide*, a heading over one sentence →
   *Problem statement*, a quote → *Quote*, a number → *Key number*, a title and a line → *Feature
   card*, a title → *Chapter divider*, a last scene asking to subscribe → *Wrap-up*. Text longer
   than a slot is shortened at a sentence or word and flagged; optional slots with no content stay
   empty (never the library's example). With `--model-map`, Claude names each scene's role and
   picks the scene and slot values: the exact text that would be sent (no pictures; each layout
   once with three sample rows) and an estimated cost are printed, and nothing is sent without a
   `y` (or `--yes`, given beforehand). Every choice is checked against the library and the slot
   limits, what is turned down is sent back once, and whatever is still not usable keeps the rules'
   mapping; if the call fails, the rules map everything.
3. **Project.** Scenes last as long as in the reference and start the same way (cut, fade, wipe);
   the narration is the cleaned speech. A shot with steps is **one** scene whose rows are
   highlighted at the reference's times (the library scene's `step-<n>-*` layers with an `end_ms`),
   each highlight carrying its row's sentence as a `cue`: once the new narration is synthesized and
   its words are recognized, the highlight moves onto the first word of that sentence (see
   "Layers" › `cue`); until then, or when the words are not found, it keeps the reference's clock.
   Shots sharing a layout become **instances of one scene master**, so the design is changed once
   for all of them. Text that would overflow is made smaller (down to 65%). A reference longer than
   10 minutes is built in parts of at most 9.5 minutes (`--max-minutes`), each ending where the
   lesson label changes when that is near; `--part N` builds the others, and `source/rows.csv`
   lists every row of the whole reference.

The folder is a normal project (`project.json`, `timeline.json`, `assets/`, `renders/`) with
`source/outline.json`, `source/remake.json` (what each scene became, what was dropped, gaps,
uncertain things, how it was mapped) and `source/rows.csv`. Put it in the projects folder to open
it in the app; render it like any timeline (`vimmer <dir>/timeline.json -o out.mp4`).

### In the app: Import a video…

Home → More → **Rebuild a video…** does the same without a terminal
(`desktop/src-tauri/src/video_import.rs`, `studio/VideoImportDialog.tsx`, `studio/videoImport.ts`):

1. **Choose a video.** The analysis (`vimmer breakdown`'s) runs in the background on this
   computer, free, with its stages (reading the frames, finding the shots, reading the text,
   recognizing speech), counts where they are known, an estimate for a long video (about 8
   minutes for 35 minutes) and Cancel (it stops within a fraction of a second). A video analysed
   before (in the app or with `vimmer breakdown`/`remake`, same cache) opens at once.
2. **Review.** Every scene that will be made: the video's frame beside the library scene's
   picture, its length, its text by field, its narration, its rows in turn, and what to look at
   (text left out, shortened, a phonetic line to check, a library gap, speech not known, an empty
   required field). Scenes sharing a layout are one group (one scene master in the project):
   choosing another library scene for the group changes all of them; open the group to edit one
   card. Change the library scene, the text and the narration of any scene, or drop it. The list
   draws only the rows in view, so a 165-card video stays quick.
3. **Parts.** A video longer than 10 minutes shows its parts (each at most 9.5 minutes); choose
   which one to make (part 1 by default). Each part becomes its own project; import the video
   again for the next part (it opens at once).
4. **Ask Claude to map the scenes** (optional, off by default): shows the exact text that would
   be sent (no pictures, no files, no paths), its tokens and cost, with **Cancel** as the default
   (focused; Escape too). Only Send sends, and only that very text (the shell refuses a request
   that is not confirmed or whose scenes changed since). Afterwards: what changed, what was turned
   down; if it fails, the mapping you had stays. Without an API key the confirmation says so and
   Send is off.
5. **Create project…**: a name (folder rules as for every new project), then the project is
   written into the projects folder with `source/` (outline, `remake.json`, `rows.csv`, and the
   text sent to Claude if it was asked) and opens in the editor.

Text reading uses a small macOS Vision helper. The app is built with it: `desktop/src-tauri/build.rs`
compiles `ocr_helper.swift` (universal arm64 + x86_64, macOS 12 or later) into
`src-tauri/resources/vimmer-ocr`, shipped as a bundle resource and used before anything else
(`$VIMMER_OCR_HELPER` still wins), so a user's Mac needs no Command Line Tools. When the machine
building the app cannot compile it, the build warns and the app falls back to compiling it on
first use, as the command line always does.

Library scenes added for remakes: **Rows in turn** (`highlight-rows`), **Phrase card**
(`phrase-card`), **Text slide** (`text-slide`). Code: `vimmer_storyboard::remake` (`outline`,
`map`, `build`, `fit`) and `remake_ai`; the helper `scripts/remake_map.py` and
`prompts/remake_map.md`; the command `vimmer-cli/src/remake_cmd.rs`.

## Quality check

`vimmer check` finds quality problems in a timeline before rendering, and in its MP4 after.
It is rule-based: no AI, no network, no paid calls. The code is in `rust-core/crates/vimmer-check`.

```bash
# From the repository root (image and audio paths resolve against remotion-renderer/public)
rust-core/target/debug/vimmer check fixtures/sample-timeline.json
```

```bash
# Also check a render: streams, frame size, duration, peak, clipping, loudness
rust-core/target/debug/vimmer check fixtures/sample-timeline.json --rendered out/sample.mp4
```

```bash
# Machine-readable, and warnings fail too
rust-core/target/debug/vimmer check timeline.json --json --strict
```

- `--synth` resolves strictly, as a render does: narration is synthesized with the render's engine
  into the render's cache and beats are detected, and the check reads the measurements. Without
  it, narration already in the cache is still reported as measured; the rest is estimated.
- `--tts say|kokoro` says which engine the render will narrate with, for the narration-length
  estimate (default: the timeline's `settings.tts.engine`, else `$VIMMER_TTS`, else Kokoro, as in
  the render).
- `--public-dir DIR` sets where image and audio paths point (default `<--remotion-dir>/public`,
  else the nearest `remotion-renderer/public` above the timeline or the current directory).
- `--project DIR` names the Studio project whose own files (`assets/…`, `recordings/…`) the
  timeline uses. They are staged into `<public-dir>/generated/project/` as the desktop render
  does, and findings name them by the timeline's paths. Default: the timeline's folder when it
  holds a `project.json`, so `vimmer check <project>/timeline.json` works as is. Absolute,
  `~`, `..` and URL paths are not taken from the project; the check reports them as before.
- Exit code: 0 without errors, 1 with errors (with `--strict` also with warnings), 2 when the
  timeline cannot be read or parsed.

Output is grouped by scene; a cue belongs to the scene it starts in.

### Checks and thresholds

| code | severity | rule |
|---|---|---|
| `dsl.invalid` | error | the DSL validation fails (cue and word-timing problems are reported by the codes below instead) |
| `text.overflow` | error / warning | a text layer or lower third with a `height` needs more lines than its box holds (same width model, its own font size), or scene text needs more lines than fit between the top padding and the 260 px bottom inset: 6 lines at 1920x1080, 14 at 1080x1920 (92 px font, 1.2 line height, 73.9% of the width per line). A text style's box padding, border and outline width come off every line's width (a bordered scene text box also spaces its lines out) and off the room above (the scene text's box also takes one word gap per line). Error when it still overflows with every width 12% narrower (3% when the brand font is measured, below) |
| `text.reading_speed` | warning | scene text without narration, or a text layer over its shown time, faster than the reading limit (below) |
| `subtitle.too_long` | error / warning | a cue needs more than 2 lines in the band (font 5% of the short side, text width 86% of the frame minus padding); error at 4+ lines even with 12% narrower widths. The fix splits the cue in two |
| `subtitle.reading_speed` | warning | a cue without word timing above en 20, zh 9, ja 4 characters per second (Netflix limits; en counts spaces, zh/ja skip punctuation). Cues with word timing or over a narrated scene follow the speech and are not checked |
| `safe_area.text`, `safe_area.subtitle` | warning / error | text, a text layer's, lower third's or bar chart's box or a cue reaches outside the title-safe area (inner 90%, 5% margins, for 16:9 and 9:16) |
| `safe_area.subtitle_band` | info / warning | at 1080x1920 the built-in band sits 43 px from the bottom, inside the 96 px margin (info; the fix sets `subtitle_box` with `y` 0.95); a moved `subtitle_box` whose bottom edge is below the safe area (warning, the fix raises `y`) or whose widest box (86 % of the width) reaches past the safe sides (info, the fix centers `x`). A moved box whose cue reaches above the safe top is `safe_area.subtitle` (error, the fix lowers `y`) |
| `motion.uncovered_edge` | warning | at some frame the keyframes (offset, rotation, scale below 1) leave part of the frame uncovered; the fix raises the keyframe scales |
| `assets.missing_image`, `assets.unreadable_image` | error | image missing, or not a PNG/JPEG the renderer can normalize (scene images and image layers) |
| `assets.missing_icon`, `assets.unreadable_icon` | error | an icon layer's file is missing or has no `<svg>` root |
| `assets.icon_no_viewbox` | warning | the icon's `<svg>` has no `viewBox`, so it does not scale to the layer box (an SVG has no resolution otherwise) |
| `layer.off_frame` | warning | a layer's box (at every keyframe pose) lies entirely outside the frame |
| `text.typing_unfinished` | warning | a typewriter text layer takes longer to type than it is shown before its exit; the fix sets a `typing_cps` that finishes in time |
| `counter.overflow` | warning | the widest text a counter shows on any counting frame (an elastic overshoot counts) is wider than its box; the fix sets a smaller `font_size` |
| `chart.label_overflow` | warning | a bar label or value label is wider than its room (vertical: the bar's slot; horizontal: the label / value column) |
| `chart.cramped` | warning | a vertical chart leaves under 2 font sizes for its bars, or a horizontal chart's rows are shorter than 1.25 font sizes |
| `ring.label_overflow` | warning | a progress ring's center text (custom label, or 100 % with its decimals) is wider than 92 % of the ring's hole |
| `brand.contrast` | warning | text against the solid color behind it (the frame background on a scene without a picture, a shape layer that covers it, a text or lower-third box, the subtitle box, a text style's box or outline wide enough to read against, the brand `text_style` colors) below the WCAG ratio: 4.5:1 for body text, 3:1 for large text (at least 6 % of the frame height, or 4.5 % at weight 700+). One finding per color pair; text over pictures is `text.contrast_media` |
| `text.contrast_media` | warning | scene text, a text layer, counter or lower third over the scene's image or video is below the same WCAG ratios against the pixels under it. The background is rebuilt as the renderer draws it (letterbox, Ken Burns motion or keyframes, video frame via ffmpeg at the clip time, `cover`/`contain`), at quarter size, with the scene text's dark gradient, shapes under the text and translucent text boxes (including a text style's box; a border-only box has no fill and counts as no box) on top; text with an outline at least 2 px (or 2 % of the font size) wide is compared with the outline color instead; up to 160 points of the text box at up to 3 moments, and the box's lowest 20 % is the value. Skipped for remote or missing files (reported elsewhere), text over image or video layers, and text layers with opaque boxes (`brand.contrast`); at most 12 video frames per check |
| `brand.logo_overlap` | warning / info | the logo's box (same geometry as the renderer: corner, `margin`, `size`, the image's aspect ratio) overlaps text (scene text, text layers, lower thirds, counters, charts, rings: warning) or a small image, icon, shape or video layer (info; layers of a quarter of the frame or more are backdrops and not reported) while both are shown. The fix moves the logo to a corner where it covers no text, else hides it on that scene |
| `brand.logo_safe_area` | warning | the logo leaves the title-safe area (its `margin` is under 0.05); width from the image's shape |
| `brand.logo_subtitles` | warning | the logo overlaps the two-line subtitle band while a cue shows on a scene where the logo is drawn |
| `brand.unknown_scene` | warning | `logo.hide_on` names a scene id that does not exist |
| `assets.missing_font`, `assets.missing_logo` | error | a brand font or logo file is not in the public dir (the render would stop) |
| `template.text_overflow` | error / warning | a template's text needs more lines than its slot (`text.overflow` on the expanded layer); the fix points at the template param |
| `assets.aspect_ratio` | warning / info | the picture fills under 40% / 60% of the frame; the rest is blurred padding (the renderer fits, never crops) |
| `assets.low_resolution` | warning / info | the image (or clip) is enlarged more than 2.0x / 1.5x on screen (fit factor times the largest zoom; for an image or video layer, the factor that fits it to its box) |
| `video.missing`, `video.undecodable` | error | a background or layer clip is missing, or ffmpeg finds no video stream with a duration in it |
| `video.trim_past_end` | error | `trim_start_ms` is at or after the end of the file |
| `video.freezes` | info | with `fit_time: freeze`, the clip (trimmed, at its speed) ends before its scene or layer, so its last frame holds |
| `video.fast` | warning | a clip plays faster than 3x (its `speed`, or the speed `stretch` needs) |
| `video.heavy` | warning | more than 2 clips on screen at once in a scene, or the clips add up to more than 2x the video's frames (each clip frame is extracted for every output frame) |
| `audio.missing`, `audio.unreadable` | error | `scene.audio` or `music` file missing or not decodable |
| `audio.cut_off` | error / warning | the clip is longer than the scene after `offset_ms`: error when more than 250 ms is cut |
| `audio.offset_past_end` | error | `offset_ms` at or past the scene end; the clip never plays |
| `audio.clipping` | warning | a run of 3+ consecutive full-scale samples in one channel |
| `audio.hot_peak` | warning | sample peak at or above -0.1 dBFS without clipping |
| `audio.quiet`, `audio.silent` | warning | integrated loudness below -35 LUFS; no signal above -60 dBFS |
| `audio.music_inaudible`, `audio.music_too_loud` | warning | music after its `volume` below -45 LUFS, or above -22 LUFS while scenes have speech; the fix sets a volume for about -30 LUFS |
| `audio.narration_ignored` | info | a scene has both `audio` and `narration` |
| `sfx.missing`, `sfx.unreadable` | error | a sound effect's file is missing or not decodable (one timed outside its scene, on a missing layer or with a non-audio file is `dsl.invalid`) |
| `sfx.past_video_end` | warning | a sound effect is still playing when the video ends, so its tail is cut |
| `sfx.clipping` | warning | two or more sound effects overlap and their peaks (times volume) plus the music's and the scene audio's add up above full scale; the limiter would squash them. A worst case (peaks rarely coincide); the fix lowers the later effect's volume |
| `beats.low_confidence` | warning | beat sync is on but detection is unsure of the music's beat (confidence below 0.5), so the render will not snap; the fix suggests `music.beats` from the best guess |
| `beats.unsnapped` | warning | a cut that cannot reach a beat (none within `max_shift_ms`, or a scene would get shorter than its narration, audio, clip, layers or effects need), with the reason; computed on the resolved scene lengths, the render's own cuts (on the lengths as written only when the check cannot resolve) |
| `beats.summary` | info | how many cuts will land on a beat and the mean shift |
| `narration.too_long` | warning / info | narration will not fit, so the render stretches the scene and later cues drift. Estimate: the shared narration estimator for the engine (`--tts`, else the timeline's `settings.tts.engine`, else `$VIMMER_TTS`, else Kokoro; fitted on the default voices, see Duration estimate), plus the 300 ms tail; a warning when even a 20% faster voice would not fit, info otherwise. With `--synth` the measured length (warning) |
| `transition.too_long` | warning | `transition_in` longer than the previous scene |
| `subtitle.too_short` | error / warning | a cue under 400 ms (its 6-frame fades never complete) / under 833 ms |
| `subtitle.overlap` | error / warning | cues overlap; the renderer shows one cue at a time, so the later one is partly hidden (error when it is hidden completely) |
| `subtitle.outside_timeline` | error | a cue starts or ends after the video |
| `subtitle.word_outside_cue`, `subtitle.words_out_of_order` | error | `words` outside their cue or overlapping; the fix drops the word timing |
| `music.picked` | info | which library track `music.pick` resolves to, and why; the rest of the check uses that file |
| `music.pick_failed`, `music.library` | error | no track has the mood (lists the moods), every match is excluded, or `library.json` is unreadable |
| `music.energy_far`, `music.too_short`, `music.library_file_missing` | warning | the chosen track is more than 0.25 from the energy target; a non-looping track shorter than the video; a library entry without its file (never picked) |
| `rendered.*` | error / warning | with `--rendered`: no video stream, frame size or duration (±200 ms) not matching the timeline, no audio stream although there is narration, audio or music; clipping in the mix (error), sample peak ≥ -0.1 dBFS, integrated loudness below -30 or above -9 LUFS |

**How text is measured.** Without a brand font the renderer loads no web font, so text is set in Inter if installed,
else the system font (SF Pro on macOS, PingFang for CJK). Widths are estimated per character
class from Inter SemiBold (CJK 1.0 em, Latin lowercase 0.55, uppercase 0.68, digits 0.62,
narrow punctuation 0.28) and lines are filled the way the browser breaks them. Latin widths are
within about ±12% and CJK within about ±3%, so overflow is an error only when it holds at the
optimistic end. A brand font with a TTF/OTF file in the public dir is measured instead: advance
widths come from its `hmtx`/`cmap` tables (characters it lacks fall back to the table above), and
an overflow is an error when it holds with widths 3% narrower (kerning). Messages then say
"measured in <family>". WOFF/WOFF2 files and fonts without a file use the estimate. The constants come from `AnimatedText.tsx` and `Subtitles.tsx`
(`vimmer-check/src/layout.rs`); change both together.

### JSON schema (`--json`)

```json
{
  "schema": "vimmer-check/1",
  "timeline": "fixtures/motion-demo.json",
  "rendered": "out.mp4",
  "summary": { "errors": 0, "warnings": 2, "infos": 2 },
  "findings": [
    {
      "severity": "warning",
      "code": "motion.uncovered_edge",
      "scene_id": "scene-03",
      "time_ms": 8933,
      "message": "keyframes leave part of the frame uncovered from 0.93 s into the scene ...",
      "suggestion": {
        "text": "raise the scale of the keyframes around that time",
        "path": "/scenes/2/keyframes",
        "value": [{ "at_ms": 0, "scale": 1.3, "...": "..." }]
      }
    }
  ]
}
```

- `severity`: `error`, `warning` or `info`. `code`: stable id from the table above.
- `scene_id`, `cue_index` (index into `subtitles`), `time_ms` (from the video start): present
  when they apply. `rendered` is present only with `--rendered`.
- `suggestion.text` is always present. `suggestion.path` is a JSON pointer (RFC 6901) into the
  timeline; with `suggestion.value`, writing that value there applies the fix. A path to a cue
  (`/subtitles/3`) with an array value means "replace this cue with these cues". A path without a
  value names the field a person has to change (for example text to shorten).
- When the timeline cannot be read or parsed, the output is
  `{"schema": "vimmer-check/1", "timeline": "...", "error": "..."}` with exit code 2.
- Findings are sorted by `time_ms` (timeline-wide ones first), then by severity.

**Limitations.** Text width is an estimate, not a browser layout. Phone-app overlays on 9:16 (buttons, captions) are not modelled.
Loudness and clipping of `http(s)` assets are not checked.

## For developers

- **Building a `SubtitleCue`**: use `SubtitleCue::new(start_ms, end_ms, text)` or
  `SubtitleCue { ..Default::default() }`. A struct literal with every field listed breaks
  whenever a field is added (as `words` was).
- **Adding a layer kind**: add a variant to `LayerContent`
  (`vimmer-dsl/src/layer.rs`, plus `kind()` and, if it may leave out `height`, `auto_height()`)
  with its fields and checks in `layer_problems` (`validation.rs`), the TS type in
  `types/timeline.ts`, a view in `components/LayerKinds.tsx` and a case in `LayerStack.tsx`
  (pure timing goes in `motion/*.ts` so it can be unit-tested), its fields in
  `LAYER_KIND_FIELDS` and `LAYER_FIELDS_ALL` (`vimmer-storyboard/src/edit.rs`; a test checks
  that the second is the union of the first, and new nested objects need a `Kind`) and
  `prompts/edit.md`, a default in the editor (`editor/src/layers.ts` `newLayer`, `LAYER_KINDS`,
  `checkLayers`, `AUTO_HEIGHT`) and fields in `components/LayerPanel.tsx` `KindFields`, and its
  `vimmer check` rules (`vimmer-check/src/layers.rs`). Box, timing, stacking and animation come
  for free. A kind that needs a file prepared before render (like `video`) also needs a step in
  `vimmer-scheduler/src/run.rs` (see `video.rs`).
- **Adding a template**: an entry in `CATALOG` and a layout function in
  `vimmer-dsl/src/template.rs` (both aspects; ids `tpl-…`, and `param_of_layer` for text that can
  overflow), regenerate `editor/src/template-catalog.json`, add a sample in `editor/src/templates.ts`
  `SAMPLE`, and describe it in `prompts/edit.md`. The guard, validation, check and preview pick it
  up from the catalog.
- **Building a `Scene` or `VideoTimeline`**: neither implements `Default`. Build them from JSON
  with `serde_json::from_value` (as `vimmer-storyboard` does) so that new DSL fields take their
  serde defaults. A literal would fail to compile when a field is added.

## Not yet built

- Studio: the browser editor cannot render (export JSON, then run the CLI); the desktop app
  renders from its Export panel. Subtitle cues are not drag-movable on the timeline; edit them
  in the inspector.
