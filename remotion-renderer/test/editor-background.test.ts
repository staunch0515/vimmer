import assert from "node:assert/strict";
import { test } from "node:test";
import "./support/tsx.mjs";
import type { Scene, VideoTimeline } from "../src/types/timeline.ts";
const { clipPlayMs, fitSceneClip, sceneClip, withBackground, withClipSound, withoutCarriedTrims } = await import("../editor/src/background.ts");

const MAX = 200_000;
const scene = (id: string, ms: number, p: Partial<Scene> = {}): Scene =>
  ({ id, duration_ms: ms, text: id, highlights: [], image: null, motion: "static", audio: null, ...p }) as Scene;
const timeline = (...scenes: Scene[]): VideoTimeline =>
  ({ fps: 30, resolution: { width: 1920, height: 1080 }, scenes, subtitles: [] }) as unknown as VideoTimeline;

test("withBackground: a clip clears the image, an image removes the clip", () => {
  const pic = scene("a", 5000, { image: "assets/a.png" });
  const clipped = withBackground(pic, { video: { src: "assets/c.mp4" } });
  assert.equal(clipped.image, null);
  assert.deepEqual(clipped.video, { src: "assets/c.mp4" });
  const back = withBackground(clipped, { image: "assets/b.png" });
  assert.equal(back.image, "assets/b.png");
  assert.equal("video" in back, false);
  // "Image" in the Background select: the clip key goes, nothing else changes.
  const off = withBackground(clipped, { video: undefined });
  assert.equal("video" in off, false);
  // Unrelated patches leave the background alone.
  assert.equal(withBackground(pic, { text: "x" }).image, "assets/a.png");
  assert.equal(withBackground(pic, { image: null }).image, null);
});

test("another file does not inherit the old file's trims; same file and explicit trims keep them", () => {
  const old = { src: "assets/old.mp4", trim_start_ms: 1000, trim_end_ms: 4000, volume: 0.5 };
  const s = scene("a", 5000, { video: old });
  // ClipFields' Choose merges the old clip with the new src.
  assert.deepEqual(withBackground(s, { video: { ...old, src: "assets/new.mp4" } }).video, { src: "assets/new.mp4", volume: 0.5 });
  // Same file: an edit of the trim is kept.
  assert.deepEqual(withBackground(s, { video: { ...old, trim_start_ms: 2000 } }).video, { ...old, trim_start_ms: 2000 });
  // New file with trims the caller set itself (different values): kept.
  assert.deepEqual(withoutCarriedTrims(old, { src: "b.mp4", trim_start_ms: 10, trim_end_ms: 4000 }), { src: "b.mp4", trim_start_ms: 10 });
  assert.deepEqual(sceneClip(old, "assets/new.mp4"), { src: "assets/new.mp4", volume: 0.5 });
  assert.deepEqual(sceneClip(null, "x.mp4"), { src: "x.mp4" });
});

test("video layers: a new file drops the carried trims (state.ts patchLayer)", () => {
  const layer = { id: "v", kind: "video" as const, x: 0, y: 0, width: 0.3, src: "assets/a.mp4", trim_start_ms: 500, fit_time: "loop" as const };
  assert.deepEqual(withoutCarriedTrims(layer, { ...layer, src: "assets/b.mp4" }), { id: "v", kind: "video", x: 0, y: 0, width: 0.3, src: "assets/b.mp4", fit_time: "loop" });
  assert.deepEqual(withoutCarriedTrims(layer, { ...layer, trim_start_ms: 900 }), { ...layer, trim_start_ms: 900 });
});

test("clipPlayMs: trims and speed; stretch at speed 1; unknown without a length", () => {
  assert.equal(clipPlayMs({ src: "c" }, 20_000), 20_000);
  assert.equal(clipPlayMs({ src: "c", trim_start_ms: 2000, trim_end_ms: 8000, speed: 2 }, 20_000), 3000);
  assert.equal(clipPlayMs({ src: "c", trim_start_ms: 2000 }, 20_000), 18_000);
  assert.equal(clipPlayMs({ src: "c", speed: 2, fit_time: "stretch" }, 6000), 6000);
  assert.equal(clipPlayMs({ src: "c" }, null), null);
  assert.equal(clipPlayMs({ src: "c", trim_end_ms: 3000 }, null), 3000);
});

test("fitSceneClip: no speech → the scene follows the clip (duration_mode clip, minimum lowered to its floor)", () => {
  const t = timeline(scene("a", 5000), scene("b", 5000));
  const fit = fitSceneClip(t, 0, { src: "c.mp4" }, 12_400, MAX);
  assert.deepEqual(fit.patch, { video: { src: "c.mp4" }, duration_mode: "clip", duration_ms: 1000 });
  assert.equal(fit.note, "Scene length follows the clip (12.4 s) and changes when you trim the clip");
  // A 3 s clip: the same rule (the resolver makes the scene 3 s; no freeze).
  assert.equal(fitSceneClip(t, 0, { src: "c.mp4" }, 3000, MAX).patch.duration_mode, "clip");
  // The minimum is the scene's floor: a keyframe at 2.5 s keeps it.
  const kf = timeline(scene("a", 5000, { keyframes: [{ at_ms: 0 }, { at_ms: 2500 }] } as Partial<Scene>));
  assert.equal(fitSceneClip(kf, 0, { src: "c.mp4" }, 8000, MAX).patch.duration_ms, 2500);
  // Already at its floor: the minimum is not rewritten.
  const one = timeline(scene("a", 1000));
  assert.deepEqual(fitSceneClip(one, 0, { src: "c.mp4" }, 8000, MAX).patch, { video: { src: "c.mp4" }, duration_mode: "clip" });
  // Unknown length: it follows the clip all the same (the resolver measures it).
  assert.deepEqual(fitSceneClip(t, 0, { src: "c.mp4" }, null, MAX).patch, { video: { src: "c.mp4" }, duration_mode: "clip", duration_ms: 1000 });
  // A scene the user fixed, or one that follows its clip already: only the clip changes.
  const fixed = timeline(scene("a", 5000, { duration_mode: "fixed" }));
  assert.deepEqual(fitSceneClip(fixed, 0, { src: "c.mp4" }, 12_400, MAX), { patch: { video: { src: "c.mp4" } }, note: null });
  const following = timeline(scene("a", 1000, { duration_mode: "clip", video: { src: "old.mp4" } }));
  assert.deepEqual(fitSceneClip(following, 0, { src: "c.mp4" }, 12_400, MAX), { patch: { video: { src: "c.mp4" } }, note: null });
});

test("fitSceneClip: the timeline stays within its cap (the scene is fixed at the room left)", () => {
  const t = timeline(scene("a", 5000), scene("b", 190_000));
  const fit = fitSceneClip(t, 0, { src: "long.mp4" }, 60_000, MAX);
  assert.deepEqual(fit.patch, { video: { src: "long.mp4" }, duration_mode: "fixed", duration_ms: 10_000 });
  assert.match(fit.note!, /clip is 60\.0 s.*200\.0 s.*10\.0 s/);
});

test("fitSceneClip: speech keeps the length; a shorter clip loops instead of freezing", () => {
  const narrated = timeline(scene("a", 8000, { narration: { voice: "x" } } as Partial<Scene>));
  const short = fitSceneClip(narrated, 0, { src: "c.mp4" }, 3000, MAX);
  assert.deepEqual(short.patch, { video: { src: "c.mp4", fit_time: "loop" } });
  assert.equal(short.note, "The clip is shorter than the scene; set to loop");
  // Longer than the scene: cut, nothing to say.
  assert.deepEqual(fitSceneClip(narrated, 0, { src: "c.mp4" }, 20_000, MAX), { patch: { video: { src: "c.mp4" } }, note: null });
  // A fit the user chose (stretch) is kept.
  assert.deepEqual(fitSceneClip(narrated, 0, { src: "c.mp4", fit_time: "stretch" }, 3000, MAX).patch, { video: { src: "c.mp4", fit_time: "stretch" } });
  // 随旁白 without narration drives it as well.
  const speechMode = timeline(scene("a", 8000, { duration_mode: "speech" }));
  assert.deepEqual(fitSceneClip(speechMode, 0, { src: "c.mp4" }, 3000, MAX).patch, { video: { src: "c.mp4", fit_time: "loop" } });
  // Scene audio drives the length too.
  const withAudio = timeline(scene("a", 8000, { audio: { source: "a.wav", offset_ms: 0 } }));
  assert.equal(fitSceneClip(withAudio, 0, { src: "c.mp4" }, 3000, MAX).patch.duration_ms, undefined);
  // Unknown length: only the clip.
  assert.deepEqual(fitSceneClip(narrated, 0, { src: "c.mp4" }, null, MAX), { patch: { video: { src: "c.mp4" } }, note: null });
});

test("withClipSound: a clip with sound is heard unless the scene speaks", () => {
  const plain = scene("a", 5000);
  const fit = { patch: { video: { src: "c.mp4" } }, note: null };
  assert.deepEqual(withClipSound(plain, fit, true), { patch: { video: { src: "c.mp4", volume: 1 } }, note: "Clip audio turned on" });
  // No sound track, or not known: untouched.
  assert.equal(withClipSound(plain, fit, false), fit);
  assert.equal(withClipSound(plain, fit, null), fit);
  // A volume carried from the old clip is kept.
  const kept = { patch: { video: { src: "c.mp4", volume: 0.3 } }, note: null };
  assert.equal(withClipSound(plain, kept, true), kept);
  // Under narration it stays muted and says so, after the other note.
  const spoken = { ...plain, narration: { voice: null } };
  const out = withClipSound(spoken, { patch: { video: { src: "c.mp4" } }, note: "The clip is shorter than the scene; set to loop" }, true);
  assert.equal(out.patch.video.volume, undefined);
  assert.match(out.note, /^The clip is shorter than the scene; set to loop; The scene has narration or audio/);
});
