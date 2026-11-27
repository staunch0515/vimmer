import type { DurationMode, Easing, Scene, SubtitleCue, TransitionKind, VideoTimeline } from "../../src/types/timeline";
import { totalFrames } from "../../src/layout";
import { checkClip, checkLayers } from "./layers";
import { templateProblems } from "./templates";
import { boxProblems } from "./subtitleBox";
import { nothingToSpeak } from "./narration";
import { lookProblems } from "../../src/motion/look";
import { layoutProblems } from "./textLayout";
import { voiceoverProblems } from "./voiceover";

import { MAX_DURATION_LABEL, MAX_DURATION_MS } from "./limits";

export { MAX_DURATION_MS };
export const ALLOWED_RESOLUTIONS = [
  { width: 1920, height: 1080, label: "Landscape 1080p" },
  { width: 1080, height: 1920, label: "Vertical 1080p" },
] as const;

export const emptyScene = (index: number): Scene => ({
  id: `scene-${String(index + 1).padStart(2, "0")}`,
  duration_ms: 5000,
  text: "New scene",
  highlights: [],
  image: null,
  motion: "static",
  audio: null,
  narration: null,
});

/** vimmer-dsl `MIN_SCENE_MS`: no scene is shorter. */
export const MIN_SCENE_MS = 500;
/** The least `duration_ms` the editor writes when a scene starts to follow its speech or clip (B.3). */
export const MIN_FLEXIBLE_MS = 1000;

/**
 * The shortest a scene may be for what is timed inside it: vimmer-dsl `scene_floor` (beatsync.rs):
 * MIN_SCENE_MS, its transition, its last keyframe, each layer's start + 1 / end / keyframes, each
 * sound effect's moment + 1.
 */
export const sceneFloorMs = (s: Scene): number => {
  let floor = MIN_SCENE_MS;
  const need = (ms: number | null | undefined) => {
    if (ms != null && Number.isFinite(ms) && ms > floor) floor = ms;
  };
  need(s.transition_in?.duration_ms);
  const kfs = s.keyframes ?? [];
  if (kfs.length) need(kfs[kfs.length - 1].at_ms);
  for (const l of s.layers ?? []) {
    need((l.start_ms ?? 0) + 1);
    need(l.end_ms);
    for (const k of l.keyframes ?? []) need(k.at_ms);
  }
  for (const fx of s.sfx ?? []) {
    let at: number | null = fx.at_ms ?? null;
    if (at == null && fx.on) {
      const l = (s.layers ?? []).find((x) => x.id === fx.on!.layer);
      if (l) {
        const start = l.start_ms ?? 0;
        const end = l.end_ms ?? s.duration_ms;
        at = fx.on.event === "enter" ? start : Math.max(start, end - (l.exit?.duration_ms ?? 0));
        if (fx.on.event === "exit" && !l.exit) at = end;
      }
    }
    if (at != null) need(at + 1);
  }
  return floor;
};

/** `duration_ms` is a minimum, not the length (B.3): the scene says "speech" or "clip". */
export const isFlexibleMode = (mode: DurationMode | null | undefined): boolean => mode === "speech" || mode === "clip";

/**
 * The scene as its inner times are checked (vimmer-dsl validation rule 5): under "speech" / "clip"
 * against the length it is sure to have, max(duration_ms, floor); otherwise as saved.
 */
export const checkedScene = (s: Scene): Scene => {
  if (!isFlexibleMode(s.duration_mode) || !(s.duration_ms > 0)) return s;
  const floor = sceneFloorMs(s);
  return floor > s.duration_ms ? { ...s, duration_ms: floor } : s;
};

export const totalMs = (t: VideoTimeline): number =>
  t.scenes.reduce((sum, s) => sum + s.duration_ms, 0);

/**
 * A problem of `checkTimelineTagged`, with the topic it is about: the family of the Rust
 * validation it mirrors and the scene, as in `problems.ts` (so a resolve problem about the same
 * thing is not shown twice).
 */
export type LocalProblem = { topic: string; message: string };

// Mirrors the Rust `validate` rules so problems show up before export.
export const checkTimeline = (t: VideoTimeline): string[] => checkTimelineTagged(t).map((p) => p.message);

export const checkTimelineTagged = (t: VideoTimeline): LocalProblem[] => {
  const out: LocalProblem[] = [];
  // `topic` is set before each group of pushes below.
  let topic = "";
  const problems = { push: (...m: string[]) => void out.push(...m.map((message) => ({ topic, message }))) };
  const on = (family: string, scene?: string) => (topic = scene === undefined ? family : `${family}:${scene}`);
  on("no_scenes");
  if (t.scenes.length === 0) problems.push("Timeline has no scenes.");
  on("unsupported_fps");
  if (t.fps !== 30) problems.push(`FPS is ${t.fps}; the renderer targets 30.`);
  on("unsupported_resolution");
  if (!ALLOWED_RESOLUTIONS.some((r) => r.width === t.resolution.width && r.height === t.resolution.height)) {
    problems.push(`Resolution ${t.resolution.width}x${t.resolution.height} is not supported.`);
  }
  const ids = new Set<string>();
  for (const saved of t.scenes) {
    const s = checkedScene(saved);
    on("duplicate_scene_id", s.id);
    if (ids.has(s.id)) problems.push(`Duplicate scene id “${s.id}”.`);
    ids.add(s.id);
    on("zero_duration", s.id);
    if (s.duration_ms <= 0) problems.push(`Scene “${s.id}” has zero duration.`);
    on("clip_mode_without_video", s.id);
    if (s.duration_mode === "clip" && !s.video) problems.push(`Scene “${s.id}” follows its clip (随素材) but has no background video; add one or choose another length rule.`);
    on("bad_template", s.id);
    if (s.template) problems.push(...templateProblems(s.template).map((p) => `Scene “${s.id}” template: ${p}`));
    on("empty_scene", s.id);
    if (!s.template && !s.text?.trim() && !s.image && !s.video && !s.layers?.length) problems.push(`Scene “${s.id}” needs text, an image, a video or a layer.`);
    on("nothing_to_speak", s.id);
    if (nothingToSpeak(s)) problems.push(`Scene “${s.id}” has an empty spoken line and no text to speak; write the line or turn narration off.`);
    on("image_and_video", s.id);
    if (s.image && s.video) problems.push(`Scene “${s.id}” has both an image and a video; choose one background.`);
    on("bad_scene_video", s.id);
    if (s.video) problems.push(...checkClip(`Scene “${s.id}” background`, s.video));
    on("motion", s.id);
    problems.push(...checkSceneMotion(s, t.scenes.indexOf(saved)));
    on("layers", s.id);
    problems.push(...checkLayers(s));
    on("sfx", s.id);
    problems.push(...checkSfx(s));
    on("bad_scene_look", s.id);
    if (s.look) problems.push(...lookProblems(s.look).map((p) => `Scene “${s.id}” look: ${p}`));
    on("layers", s.id);
    problems.push(...layoutProblems(s.text_layout).map((p) => `Scene “${s.id}”: ${p}`));
  }
  on("bad_brand");
  problems.push(...layoutProblems(t.brand?.text_layout).map((p) => `Brand: ${p}`));
  on("bad_look");
  if (t.look) problems.push(...lookProblems(t.look).map((p) => `Look: ${p}`));
  const total = totalMs(t);
  on("too_long");
  if (total > MAX_DURATION_MS) problems.push(`Timeline is ${(total / 1000).toFixed(1)} s; the limit is ${MAX_DURATION_MS / 1000} s (${MAX_DURATION_LABEL}).`);
  on("music");
  if (t.music) {
    const hasFile = !!t.music.source?.trim();
    const pick = t.music.pick;
    if (!hasFile && !pick) problems.push("Background music has no file or mood.");
    if (t.music.source !== undefined && pick) problems.push("Background music has both a file and a mood; keep one.");
    if (pick && !pick.mood.trim()) problems.push("Choose a mood for the music.");
    if (pick?.energy !== undefined && !(pick.energy >= 0 && pick.energy <= 1)) problems.push("Music energy must be between 0 and 1.");
    if (t.music.volume < 0 || t.music.volume > 1) problems.push("Music volume must be between 0 and 1.");
    on("music_fades_too_long");
    if (t.music.fade_in_ms + t.music.fade_out_ms > total) problems.push("Music fades are longer than the video.");
    on("music");
    const b = t.music.beats;
    if (b && !(b.bpm >= 30 && b.bpm <= 300)) problems.push("Music tempo must be between 30 and 300 BPM.");
    const sync = t.music.beat_sync;
    if (sync && sync.max_shift_ms != null && !(sync.max_shift_ms >= 1 && sync.max_shift_ms <= 1000)) {
      problems.push("Beat sync max shift must be between 1 and 1000 ms.");
    }
  }
  on("voiceover");
  problems.push(...voiceoverProblems(t));
  on("bad_subtitle_box");
  problems.push(...boxProblems(t.subtitle_box));
  t.subtitles?.forEach((c, i) => {
    on("bad_subtitle_range");
    if (c.start_ms >= c.end_ms) problems.push(`Subtitle ${i + 1} must start before it ends.`);
    else if (c.end_ms > total) {
      on("subtitle_out_of_range");
      problems.push(`Subtitle ${i + 1} runs past the end of the timeline.`);
    }
    on("empty_subtitle");
    if (!c.text.trim()) problems.push(`Subtitle ${i + 1} is empty.`);
  });
  return out;
};

export const frameCount = (t: VideoTimeline): number => Math.max(1, totalFrames(t));

export const timecode = (ms: number): string => {
  const safe = Math.max(0, ms);
  const m = Math.floor(safe / 60_000);
  const s = Math.floor((safe % 60_000) / 1000);
  const frac = Math.floor((safe % 1000) / 33.33);
  return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}:${String(frac).padStart(2, "0")}`;
};

export const frameToMs = (frame: number, fps: number): number => Math.round((frame * 1000) / fps);

export type Selection =
  // One or more scenes. `index` is the scene the inspector shows (and the anchor of a ⇧-click
  // range); `scenes`, present only when more than one scene is selected, lists them all, sorted,
  // `index` among them (sceneOps.ts selectedScenes / clickScene).
  | { kind: "scene"; index: number; scenes?: number[] }
  | { kind: "subtitle"; index: number }
  | { kind: "keyframe"; sceneIndex: number; index: number }
  // `keyframe`: one of the layer's keyframes is selected too (its index in layer.keyframes).
  | { kind: "layer"; sceneIndex: number; index: number; keyframe?: number }
  | { kind: "music" }
  // A clip of the voice-over track (旁白音轨), by its index in `voiceover`.
  | { kind: "voiceover"; index: number }
  | { kind: "none" };

export const sortCues = (cues: SubtitleCue[]): SubtitleCue[] =>
  [...cues].sort((a, b) => a.start_ms - b.start_ms);

export const TRANSITION_KINDS: TransitionKind[] = [
  "fade", "slide_left", "slide_right", "slide_up", "slide_down", "zoom_in", "wipe_left",
];
export const EASINGS: Easing[] = ["linear", "ease_in", "ease_out", "ease_in_out", "back_out", "elastic_out", "bounce_out"];
export const DEFAULT_TRANSITION_MS = 500;

/** Mirrors vimmer-dsl validate_transition / validate_keyframes. */
export const checkSceneMotion = (s: Scene, index: number): string[] => {
  const out: string[] = [];
  const tr = s.transition_in;
  if (tr) {
    if (index === 0) out.push(`Scene “${s.id}” is the first scene, so it cannot have a transition.`);
    if (!(tr.duration_ms > 0)) out.push(`Scene “${s.id}” has a zero-length transition.`);
    else if (tr.duration_ms > s.duration_ms) {
      out.push(`Scene “${s.id}” transition (${tr.duration_ms} ms) is longer than the scene (${s.duration_ms} ms).`);
    }
  }
  (s.keyframes ?? []).forEach((k, i, all) => {
    if (k.at_ms < 0 || k.at_ms > s.duration_ms) out.push(`Scene “${s.id}” keyframe ${i + 1} is outside the scene.`);
    if (k.scale !== undefined && !(Number.isFinite(k.scale) && k.scale > 0)) out.push(`Scene “${s.id}” keyframe ${i + 1}: scale must be above 0.`);
    if (k.opacity !== undefined && !(k.opacity >= 0 && k.opacity <= 1)) out.push(`Scene “${s.id}” keyframe ${i + 1}: opacity must be between 0 and 1.`);
    if (i > 0 && k.at_ms <= all[i - 1].at_ms) out.push(`Scene “${s.id}” keyframes must be in increasing time order without duplicates.`);
  });
  return out;
};

/** Returns an error message for a keyframe field value, or null when it is acceptable. */
export const keyframeFieldError = (field: "scale" | "x" | "y" | "opacity" | "rotation", v: number): string | null => {
  if (!Number.isFinite(v)) return "Enter a number.";
  if (field === "scale" && v <= 0) return "Scale must be above 0.";
  if (field === "opacity" && (v < 0 || v > 1)) return "Opacity must be between 0 and 1.";
  return null;
};


// Mirrors `sfx_problems` in rust-core/crates/vimmer-dsl/src/validation.rs.
const checkSfx = (s: Scene): string[] => {
  const out: string[] = [];
  const list = s.sfx ?? [];
  if (list.length > 16) out.push(`Scene “${s.id}” has ${list.length} sound effects; the limit is 16.`);
  list.forEach((fx, k) => {
    const name = `Scene “${s.id}” sound ${k + 1}`;
    if (!fx.src.trim()) out.push(`${name} has no file.`);
    else if (!/\.(wav|mp3|m4a|aac|ogg|flac|opus)$/i.test(fx.src)) out.push(`${name} must be an audio file.`);
    if ((fx.at_ms != null) === !!fx.on) out.push(`${name} needs either a time or a layer event.`);
    if (fx.at_ms != null && fx.at_ms >= s.duration_ms) out.push(`${name} is after the scene ends.`);
    if (fx.on && !(s.layers ?? []).some((l) => l.id === fx.on!.layer)) out.push(`${name} plays on layer “${fx.on.layer}”, which does not exist.`);
    if (fx.volume != null && !(fx.volume >= 0 && fx.volume <= 1)) out.push(`${name} volume must be between 0 and 1.`);
  });
  return out;
};
