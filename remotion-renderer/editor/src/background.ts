// A scene's background: an image OR a video clip, never both (the DSL rejects a scene with both;
// model.ts checkTimeline mirrors it), and what assigning a clip does to the scene's length.
//
// Pure, no runtime imports beyond the clip math, so it is unit-tested with Node
// (test/editor-background.test.ts).

import type { FitTime, Scene, VideoClip, VideoTimeline } from "../../src/types/timeline";
import { clipSourceMs } from "../../src/motion/video";
import { MIN_FLEXIBLE_MS, sceneFloorMs } from "./model";

/**
 * The scene after `patch`, with exactly one background: a patch that sets a clip clears the image,
 * a patch that sets an image removes the clip. A clip that now names another file loses the trims
 * carried over from the old file (they described that file, not this one); trims the patch sets
 * itself are kept. Keys set to undefined are left out (the JSON never has them).
 */
export const withBackground = (scene: Scene, patch: Partial<Scene>): Scene => {
  const next: Scene = { ...scene, ...patch };
  if ("video" in patch && patch.video) {
    next.image = null;
    next.video = withoutCarriedTrims(scene.video, patch.video);
  } else if ("image" in patch && patch.image) {
    delete next.video;
  }
  if ("video" in next && next.video === undefined) delete next.video;
  return next;
};

/** `clip` with the trims dropped that are only there because they were copied from `old` (another file). */
export const withoutCarriedTrims = <C extends VideoClip>(old: VideoClip | null | undefined, clip: C): C => {
  if (!old || old.src === clip.src) return clip;
  const out = { ...clip };
  if (out.trim_start_ms !== undefined && out.trim_start_ms === old.trim_start_ms) delete out.trim_start_ms;
  if (out.trim_end_ms !== undefined && out.trim_end_ms === old.trim_end_ms) delete out.trim_end_ms;
  return out;
};

/**
 * The clip a scene gets when its background becomes the file `src`: the old clip's settings (fit,
 * fit_time, speed, volume) are kept, its trims are not (they were for the old file).
 */
export const sceneClip = (old: VideoClip | null | undefined, src: string): VideoClip => {
  const { trim_start_ms: _s, trim_end_ms: _e, ...rest } = old ?? { src };
  return { ...rest, src };
};

/** How long `clip` plays, in ms, after trim and speed (stretch: at speed 1); null when unknown. */
export const clipPlayMs = (clip: VideoClip, fileMs: number | null | undefined): number | null => {
  const source = clipSourceMs(clip, fileMs ?? null);
  if (source == null || !(source > 0)) return null;
  const speed = clip.fit_time === "stretch" ? 1 : clip.speed ?? 1;
  return Math.round(source / (speed > 0 ? speed : 1));
};

/**
 * A scene whose length follows its speech (narration or its own audio, or 随旁白), or that the user
 * fixed: assigning a clip keeps its length.
 */
export const speechDriven = (scene: Scene): boolean =>
  Boolean(scene.narration) || Boolean(scene.audio) || scene.duration_mode === "speech";

/**
 * Whether a newly assigned clip is heard. A clip with a sound track in a scene without speech
 * plays its own sound at full volume (what a viewer of a plain video clip expects); under narration
 * or scene audio it stays muted, and the note says so. A volume the clip already carries (the old
 * clip's setting) is kept. `hasAudio` unknown: nothing changes.
 */
export const withClipSound = (scene: Scene, fit: ClipFit, hasAudio: boolean | null | undefined): ClipFit => {
  const clip = fit.patch.video;
  if (!clip || hasAudio !== true || clip.volume !== undefined) return fit;
  const join = (extra: string) => (fit.note ? `${fit.note}; ${extra}` : extra);
  if (speechDriven(scene)) return { ...fit, note: join("The scene has narration or audio, so the clip's own audio stays muted (adjust it in Volume)") };
  return { patch: { ...fit.patch, video: { ...clip, volume: 1 } }, note: join("Clip audio turned on") };
};

export type ClipFit = {
  /** The patch for `patchScene`: the clip, and the new length when it changes. One undo step. */
  patch: Partial<Scene>;
  /** A short note of what was done to the scene beyond setting the clip, or null. */
  note: string | null;
};

const seconds = (ms: number): string => `${(Math.round(ms / 100) / 10).toFixed(1)} s`;

/**
 * Makes `clip` the background of scene `index` and fits the scene to it:
 * - the scene's length is not driven by speech: it follows the clip (`duration_mode: "clip"`, step 9:
 *   the scene is as long as the clip plays after trim and speed, and stays so when the clip is
 *   trimmed later), with `duration_ms` (now its minimum) lowered to its floor, at least 1 s. When the
 *   clip would take the timeline past `maxTotalMs`, the scene is instead fixed at the room left
 *   (`duration_mode: "fixed"`), as P0 did;
 * - it is driven by speech (narration or audio, or 随旁白): the length stays; a clip shorter than the
 *   scene that would freeze on its last frame loops instead;
 * - it is 固定 (`duration_mode: "fixed"`) or already 随素材: only the clip is set.
 * The clip's length is `fileMs` (the file's length; trims cut it); unknown: the clip is set, and a
 * scene without speech follows it all the same (the resolver measures it).
 */
export const fitSceneClip = (
  timeline: VideoTimeline,
  index: number,
  clip: VideoClip,
  fileMs: number | null | undefined,
  maxTotalMs: number,
): ClipFit => {
  const scene = timeline.scenes[index];
  if (!scene || scene.duration_mode === "fixed" || scene.duration_mode === "clip") return { patch: { video: clip }, note: null };
  const play = clipPlayMs(clip, fileMs);
  const follow = (note: string | null): ClipFit => {
    const min = Math.max(MIN_FLEXIBLE_MS, sceneFloorMs(scene));
    return { patch: { video: clip, duration_mode: "clip", ...(min !== scene.duration_ms ? { duration_ms: min } : {}) }, note };
  };
  if (play == null) return speechDriven(scene) ? { patch: { video: clip }, note: null } : follow("Scene length follows the clip");
  if (speechDriven(scene)) {
    const fit: FitTime = clip.fit_time ?? "freeze";
    if (play < scene.duration_ms && fit === "freeze") {
      return { patch: { video: { ...clip, fit_time: "loop" } }, note: "The clip is shorter than the scene; set to loop" };
    }
    return { patch: { video: clip }, note: null };
  }
  // The other scenes as saved (the resolved total is the resolver's to check: validation.too_long).
  const others = timeline.scenes.reduce((sum, s, i) => (i === index ? sum : sum + s.duration_ms), 0);
  const room = Math.max(1, maxTotalMs - others);
  if (play > room) {
    return {
      patch: { video: clip, duration_mode: "fixed", duration_ms: room },
      note: `The clip is ${seconds(play)} long, the timeline allows at most ${seconds(maxTotalMs)}, so the scene is fixed at ${seconds(room)}`,
    };
  }
  return follow(`Scene length follows the clip (${seconds(play)}) and changes when you trim the clip`);
};
