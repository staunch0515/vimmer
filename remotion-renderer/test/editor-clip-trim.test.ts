// P2 batch B (docs/P2-B-可视化裁剪-报告.md): trimming and placing media on the timeline. Covers the
// pure parts: scene time ↔ filmstrip tile (trim, speed, loop, freeze, stretch), the trim / slip
// gestures per length rule with their bounds, spreading one file over several scenes and finding
// the runs that need "重新铺开", waveform down-sampling, and the cue / scene-audio drags.
import assert from "node:assert/strict";
import { test } from "node:test";
import "./support/tsx.mjs";
import type { Scene, SubtitleCue, VideoClip, VideoTimeline } from "../src/types/timeline.ts";
import type { TimeMap } from "../editor/src/timeMap.ts";

const ct = await import("../editor/src/clipTrim.ts");
const wf = await import("../editor/src/waveform.ts");
const td = await import("../editor/src/timelineDrag.ts");
const { cueSpan, withSpanFrames } = await import("../editor/src/timeMap.ts");
const { clipTimeAt } = await import("../src/motion/video.ts");

const SRC = "assets/clips/counter-6s.mp4";
// counter-6s.mp4 as the pipeline cuts it (media_cache.rs strip_geometry(6000, 640, 360)).
const STRIP = { tiles: 6, tileWidth: 160, tileHeight: 90, intervalMs: 1000 };
const clip = (p: Partial<VideoClip> = {}): VideoClip => ({ src: SRC, ...p });

const scene = (p: Partial<Scene>): Scene =>
  ({ id: "s", duration_ms: 3000, text: "", highlights: [], image: null, motion: "static", audio: null, narration: null, ...p }) as Scene;
const timeline = (scenes: Scene[]): VideoTimeline => ({ fps: 30, resolution: { width: 1920, height: 1080 }, scenes, subtitles: [] }) as VideoTimeline;

// ---- filmstrip -----------------------------------------------------------------------------------

test("strip tiles follow trim and speed", () => {
  const trimmed = ct.stripSlots(clip({ trim_start_ms: 1000, trim_end_ms: 4000 }), 6000, 90, 30, STRIP, 1000);
  assert.deepEqual(trimmed.map((s) => [s.fromMs, s.tile, s.kind]), [[0, 1, "play"], [1000, 2, "play"], [2000, 3, "play"]]);
  const fast = ct.stripSlots(clip({ speed: 2 }), 6000, 90, 30, STRIP, 1000);
  assert.deepEqual(fast.map((s) => s.tile), [0, 2, 4]);
  // Every slot shows the source frame the preview shows at the slot's first frame.
  for (const s of fast) {
    const f = Math.floor((s.fromMs * 30) / 1000);
    assert.equal(s.tile, ct.tileAt(STRIP, clipTimeAt(clip({ speed: 2 }), f, 90, 30, 6000).fileMs));
  }
});

test("strip tiles: a loop repeats, a frozen tail holds the last frame, stretch slows down", () => {
  const loop = ct.stripSlots(clip({ trim_end_ms: 2000, fit_time: "loop" }), 6000, 120, 30, STRIP, 1000);
  assert.deepEqual(loop.map((s) => [s.tile, s.kind, s.pass]), [[0, "play", 0], [1, "play", 0], [0, "loop", 1], [1, "loop", 1]]);
  const freeze = ct.stripSlots(clip({ trim_end_ms: 1500 }), 6000, 90, 30, STRIP, 1000);
  assert.deepEqual(freeze.map((s) => [s.tile, s.kind]), [[0, "play"], [1, "play"], [1, "freeze"]]);
  const stretch = ct.stripSlots(clip({ trim_end_ms: 2000, fit_time: "stretch" }), 6000, 120, 30, STRIP, 1000);
  assert.deepEqual(stretch.map((s) => [s.tile, s.kind]), [[0, "play"], [1, "play"], [1, "play"], [2, "play"]]);
  // Unknown length: plays straight on.
  assert.deepEqual(ct.stripSlots(clip(), null, 60, 30, STRIP, 1000).map((s) => s.tile), [0, 1]);
});

test("strip slots are capped (any zoom) and cover the scene", () => {
  const many = ct.stripSlots(clip(), 6000, 90, 30, STRIP, 10, 100);
  assert.equal(many.length, 100);
  assert.equal(many[0].fromMs, 0);
  assert.ok(Math.abs(many[99].toMs - 3000) < 1e-6);
  // A slot wider than the scene: one, cut at the scene's end.
  const one = ct.stripSlots(clip(), 6000, 15, 30, STRIP, 5000);
  assert.deepEqual(one.map((s) => [s.fromMs, s.toMs]), [[0, 500]]);
});

test("clip segments: play, freeze, loop passes, stretch", () => {
  const v = (c: VideoClip, frames: number) => ct.clipSegments(ct.clipView(c, 6000, frames, 30), 30);
  assert.deepEqual(v(clip({ trim_end_ms: 1500 }), 90).map((s) => [s.kind, Math.round(s.fromMs), Math.round(s.toMs)]), [["play", 0, 1500], ["freeze", 1500, 3000]]);
  assert.deepEqual(v(clip({ trim_end_ms: 2000, fit_time: "loop" }), 100).map((s) => [s.kind, s.pass, Math.round(s.toMs)]), [["play", 0, 2000], ["loop", 1, 3333]]);
  assert.deepEqual(v(clip({ trim_end_ms: 2000, fit_time: "stretch" }), 120).map((s) => s.kind), ["play"]);
  assert.deepEqual(v(clip(), 90).map((s) => s.kind), ["play"]);
});

// ---- trim / slip ---------------------------------------------------------------------------------

const keep = (c: VideoClip, frames = 90, fileMs: number | null = 6000) =>
  ({ clip: c, fileMs, sceneFrames: frames, fps: 30, follow: false, durationMs: (frames * 1000) / 30, floorMs: 500 });
const follow = (c: VideoClip, durationMs = 1000, fileMs: number | null = 6000) => {
  const view = ct.clipView(c, fileMs, 1, 30);
  const frames = Math.round((Math.max(durationMs, ((view.sourceMs ?? 0) / (c.speed ?? 1))) * 30) / 1000);
  return { clip: c, fileMs, sceneFrames: frames, fps: 30, follow: true, durationMs, floorMs: 500 };
};

test("in / out on a scene that keeps its length: frame grid, file ends, shortest clip", () => {
  const s = keep(clip({ trim_start_ms: 1000, trim_end_ms: 4000 }));
  const a = ct.trimGesture(s, "in", 500)!;
  assert.deepEqual([a.trimStart, a.trimEnd, a.playMs, a.sceneFrames, a.limited], [1500, 4000, 2500, 90, false]);
  assert.deepEqual(a.patch, { video: { src: SRC, trim_start_ms: 1500, trim_end_ms: 4000 } });
  assert.match(ct.trimReadout(a, s), /last 0\.50 s frozen/);
  // Whole frames: 1333 ms is frame 40, written as its first whole ms.
  assert.equal(ct.trimGesture(s, "in", 333)!.trimStart, 1334);
  // Never before the file's start; the key goes away at 0.
  const b = ct.trimGesture(s, "in", -2000)!;
  assert.deepEqual([b.trimStart, b.limited, "trim_start_ms" in b.clip], [0, true, false]);
  // Never a zero-length clip: one frame is left.
  const c = ct.trimGesture(s, "in", 5000)!;
  assert.equal(c.trimStart, 3966);
  assert.ok(c.limited && c.trimEnd - c.trimStart >= 33);
  const d = ct.trimGesture(s, "out", -1000)!;
  assert.deepEqual([d.trimStart, d.trimEnd, d.playMs], [1000, 3000, 2000]);
  const e = ct.trimGesture(s, "out", 3000)!;
  assert.deepEqual([e.trimEnd, e.limited], [6000, true]);
  assert.match(ct.trimReadout(e, s), /last 2\.00 s not played/);
  const f = ct.trimGesture(s, "out", -5000)!;
  assert.deepEqual([f.trimEnd, f.limited], [1034, true]);
});

test("a press without a move changes nothing, even off the frame grid", () => {
  const s = keep(clip({ trim_start_ms: 1250, trim_end_ms: 3990 }));
  for (const edge of ["in", "out", "slip"] as const) {
    const o = ct.trimGesture(s, edge, 0)!;
    assert.deepEqual([o.trimStart, o.trimEnd, o.limited], [1250, 3990, false], edge);
    assert.deepEqual(o.clip, s.clip);
  }
  // Once it moves, the moved point lands on the grid.
  assert.equal(ct.trimGesture(s, "in", 10)!.trimStart, 1267);
});

test("snapping: to the playhead, and the out point to the scene's end", () => {
  const s = keep(clip({ trim_start_ms: 1000, trim_end_ms: 4000 }));
  // The playhead 1267 ms into the scene (frame 38); the pointer at 1200.
  assert.equal(ct.trimGesture(s, "in", 1200, { points: [1267], tolMs: 100 })!.trimStart, 2267);
  assert.equal(ct.trimGesture(s, "in", 1000, { points: [1267], tolMs: 100 })!.trimStart, 2000);
  const short = keep(clip({ trim_end_ms: 2000 }));
  assert.equal(ct.trimGesture(short, "out", 900, { tolMs: 150 })!.trimEnd, 3000);
});

test("slip moves both points, inside the file", () => {
  const s = keep(clip({ trim_start_ms: 1000, trim_end_ms: 4000 }));
  const a = ct.trimGesture(s, "slip", 500)!;
  assert.deepEqual([a.trimStart, a.trimEnd, a.playMs, a.sceneFrames], [500, 3500, 3000, 90]);
  const b = ct.trimGesture(s, "slip", -3000)!;
  assert.deepEqual([b.trimStart, b.trimEnd, b.limited], [3000, 6000, true]);
  const c = ct.trimGesture(s, "slip", 2000)!;
  assert.deepEqual([c.trimStart, c.trimEnd, c.limited], [0, 3000, true]);
  // At speed 2 a display ms is two source ms.
  const fast = keep(clip({ trim_start_ms: 1000, trim_end_ms: 5000, speed: 2 }), 60);
  assert.deepEqual([ct.trimGesture(fast, "slip", -250)!.trimStart, ct.trimGesture(fast, "slip", -250)!.trimEnd], [1500, 5500]);
});

test("speed and stretch map display time to source time", () => {
  const fast = ct.trimGesture(keep(clip({ speed: 2 })), "in", 500)!;
  assert.deepEqual([fast.trimStart, fast.playMs, "trim_end_ms" in fast.clip], [1000, 2500, false]);
  // Stretch 2 s over 4 s: a display ms is half a source ms; the scene keeps its length.
  const st = ct.trimGesture(keep(clip({ trim_end_ms: 2000, fit_time: "stretch" }), 120), "in", 1000)!;
  assert.deepEqual([st.trimStart, st.sceneFrames], [500, 120]);
  assert.match(ct.trimReadout(st, keep(clip({ trim_end_ms: 2000, fit_time: "stretch" }), 120)), /Stretched to scene 4\.00 s/);
});

test("a scene that follows its clip takes the new length; its minimum follows down to the floor", () => {
  const s = follow(clip({ trim_start_ms: 1000, trim_end_ms: 4000 }));
  assert.equal(s.sceneFrames, 90);
  const a = ct.trimGesture(s, "in", 1000)!;
  assert.deepEqual([a.trimStart, a.playMs, a.sceneFrames, a.patch.duration_ms], [2000, 2000, 60, undefined]);
  // At most down to the scene's floor (500 ms): the minimum is lowered with it.
  const b = ct.trimGesture(s, "in", 2800)!;
  assert.deepEqual([b.trimStart, b.playMs, b.limited, b.patch.duration_ms, b.sceneFrames], [3500, 500, true, 500, 15]);
  const c = ct.trimGesture(s, "out", 2000)!;
  assert.deepEqual([c.trimEnd, c.sceneFrames], [6000, 150]);
  assert.match(ct.trimReadout(c, s), /Scene 5\.00 s \(follows media\)/);
  // Slip never changes the length.
  assert.equal(ct.trimGesture(s, "slip", -500)!.sceneFrames, 90);
  // A minimum the user set above the clip is not raised, only lowered when the clip gets shorter.
  const longMin = follow(clip({ trim_end_ms: 4000 }), 5000);
  assert.deepEqual([ct.trimGesture(longMin, "out", -1000)!.patch.duration_ms, ct.trimGesture(longMin, "out", -1000)!.sceneFrames], [3000, 90]);
});

test("an unknown file length: only a clip with a trim end can be trimmed, not past it", () => {
  assert.equal(ct.trimGesture(keep(clip(), 90, null), "in", 100), null);
  const s = keep(clip({ trim_end_ms: 4000 }), 90, null);
  assert.equal(ct.trimGesture(s, "out", 1000)!.trimEnd, 4000);
  assert.equal(ct.trimGesture(s, "out", -1000)!.trimEnd, 3000);
  // An untrimmed end stays untrimmed while it is the file's end.
  const u = ct.trimGesture(keep(clip()), "in", 1000)!;
  assert.equal("trim_end_ms" in u.clip, false);
  assert.equal(ct.trimGesture(keep(clip()), "out", -1000)!.clip.trim_end_ms, 5000);
});

test("the preview shows the frame at the handle", () => {
  const a = ct.trimGesture(keep(clip({ trim_start_ms: 1000, trim_end_ms: 4000 })), "in", 500)!;
  assert.deepEqual(ct.peekClip(a, "in", 30), { src: SRC, trim_start_ms: 1500, trim_end_ms: 1534, fit_time: "freeze" });
  const o = ct.trimGesture(keep(clip({ trim_start_ms: 1000, trim_end_ms: 4000, fit: "contain" })), "out", -1000)!;
  const peek = ct.peekClip(o, "out", 30);
  // The last frame the scene plays (clip frame 59 of 60 = source frame 89).
  const last = clipTimeAt(o.clip, 59, 90, 30, 6000).fileMs;
  assert.equal(Math.floor((peek.trim_start_ms! * 30) / 1000 + 1e-6), Math.round((last * 30) / 1000));
  assert.equal(peek.fit, "contain");
  assert.equal(clipTimeAt(peek, 0, 90, 30, 6000).fileMs, peek.trim_start_ms);
});

// ---- spreading one file over several scenes ---------------------------------------------------

const framesOf = (xs: number[]) => (i: number) => xs[i];

test("spread: one take continues from scene to scene", () => {
  const t = timeline([scene({ id: "a", duration_ms: 2000, image: "x.png" }), scene({ id: "b", duration_ms: 1000 }), scene({ id: "c", duration_ms: 1500 })]);
  const r = ct.spreadClip({ timeline: t, indices: [0, 1, 2], src: SRC, frames: framesOf([60, 30, 45]), fileMs: 6000 });
  assert.ok(!("error" in r));
  assert.deepEqual(r.timeline.scenes.map((s) => [s.video?.trim_start_ms ?? 0, s.video?.trim_end_ms, s.image]), [[0, 2000, null], [2000, 3000, null], [3000, 4500, null]]);
  assert.deepEqual([r.assigned, r.partial, r.untouched, r.shortMs], [[0, 1, 2], null, [], 0]);
  assert.match(r.note, /across 3 scenes/);
  // Lengths and rules are not changed.
  assert.deepEqual(r.timeline.scenes.map((s) => [s.duration_ms, s.duration_mode]), t.scenes.map((s) => [s.duration_ms, s.duration_mode]));
  // Scene i's first frame shows the frame after scene i-1's last.
  for (let i = 1; i < 3; i += 1) {
    const prev = r.timeline.scenes[i - 1].video!;
    const f = [60, 30, 45][i - 1];
    const lastPrev = clipTimeAt(prev, f - 1, f, 30, 6000).fileMs;
    const first = clipTimeAt(r.timeline.scenes[i].video!, 0, [60, 30, 45][i], 30, 6000).fileMs;
    assert.ok(Math.abs(first - lastPrev - 1000 / 30) < 1.01, `${lastPrev} → ${first}`);
  }
});

test("spread: each scene's speed, whole-frame lengths, the first scene's start kept", () => {
  const t = timeline([
    scene({ id: "a", video: { src: "other.mp4", speed: 2, fit_time: "loop", volume: 0.4 } }),
    scene({ id: "b" }),
    scene({ id: "c", video: { src: "x.mp4", speed: 0.5 } }),
  ]);
  const r = ct.spreadClip({ timeline: t, indices: [0, 1, 2], src: "long.mp4", frames: framesOf([30, 95, 60]), fileMs: null });
  assert.ok(!("error" in r));
  const v = r.timeline.scenes.map((s) => s.video!);
  assert.deepEqual(v.map((c) => [c.trim_start_ms ?? 0, c.trim_end_ms]), [[0, 2000], [2000, 5167], [5167, 6167]]);
  // The old clip's settings stay (speed, fit time, volume); its trims and file do not.
  assert.deepEqual([v[0].speed, v[0].fit_time, v[0].volume, v[2].speed], [2, "loop", 0.4, 0.5]);
  // Each plays exactly its scene.
  const lens = [30, 95, 60];
  v.forEach((c, i) => assert.equal(ct.clipView(c, null, lens[i], 30).playFrames, lens[i]));
  // Spread again (重新铺开): from where the first scene starts the file.
  const t2 = { ...r.timeline, scenes: r.timeline.scenes.map((s, i) => (i === 0 ? { ...s, video: { ...s.video!, trim_start_ms: 600, trim_end_ms: 2600 } } : s)) };
  const again = ct.spreadClip({ timeline: t2, indices: [0, 1, 2], src: "long.mp4", frames: framesOf([30, 95, 60]), fileMs: null });
  assert.ok(!("error" in again));
  assert.deepEqual(again.timeline.scenes.map((s) => s.video!.trim_start_ms), [600, 2600, 5767]);
});

test("spread: a file too short stops, says so, and leaves the rest", () => {
  const t = timeline([scene({ id: "a", video: { src: "y.mp4", speed: 2 } }), scene({ id: "b" }), scene({ id: "c" })]);
  const r = ct.spreadClip({ timeline: t, indices: [0, 1, 2], src: SRC, frames: framesOf([60, 90, 90]), fileMs: 6000 });
  assert.ok(!("error" in r));
  assert.deepEqual(r.timeline.scenes.map((s) => [s.video?.src, s.video?.trim_start_ms ?? 0, s.video?.trim_end_ms]), [[SRC, 0, 4000], [SRC, 4000, 6000], [undefined, 0, undefined]]);
  assert.deepEqual([r.assigned, r.partial, r.untouched, r.shortMs], [[0, 1], 1, [2], 4000]);
  assert.match(r.note, /4\.0 s short/);
  assert.match(r.note, /"b" is placed at the end of the media and then freezes/);
  assert.match(r.note, /1 later scenes left unchanged/);
  // The rest of the file is less than a frame (scene a at speed 2 takes all 6 s): the others are not touched.
  const exact = ct.spreadClip({ timeline: t, indices: [0, 1, 2], src: SRC, frames: framesOf([90, 90, 90]), fileMs: 6000 });
  assert.ok(!("error" in exact));
  assert.deepEqual([exact.assigned, exact.partial, exact.untouched, exact.shortMs], [[0], null, [1, 2], 6000]);
  // A scene that follows its clip and gets only the rest becomes shorter: the note says so.
  const f = timeline([scene({ id: "a" }), scene({ id: "b", duration_mode: "clip", duration_ms: 1000, video: { src: "z.mp4" } })]);
  const rf = ct.spreadClip({ timeline: f, indices: [0, 1], src: SRC, frames: framesOf([150, 90]), fileMs: 6000 });
  assert.ok(!("error" in rf));
  assert.match(rf.note, /since it follows the media it gets shorter/);
});

test("spread: refusals and the clip's sound", () => {
  const t = timeline([scene({ id: "a" }), scene({ id: "b", narration: { voice: null } }), scene({ id: "c" })]);
  assert.ok("error" in ct.spreadClip({ timeline: t, indices: [0, 2], src: SRC, frames: framesOf([30, 30, 30]), fileMs: 6000 }));
  assert.ok("error" in ct.spreadClip({ timeline: t, indices: [1], src: SRC, frames: framesOf([30, 30, 30]), fileMs: 6000 }));
  const r = ct.spreadClip({ timeline: t, indices: [0, 1, 2], src: SRC, frames: framesOf([30, 30, 30]), fileMs: 6000, hasAudio: true });
  assert.ok(!("error" in r));
  // Heard where nothing speaks; muted under narration (background.ts withClipSound).
  assert.deepEqual(r.timeline.scenes.map((s) => s.video!.volume), [1, undefined, 1]);
  assert.ok("error" in ct.spreadClip({ timeline: timeline([scene({ id: "a", video: { src: SRC, trim_start_ms: 6000 } }), scene({ id: "b" })]), indices: [0, 1], src: SRC, frames: framesOf([30, 30]), fileMs: 6000 }));
});

test("spread: a scene without a clip takes the spread clip's settings, one with a clip keeps its own", () => {
  const t = timeline([scene({ id: "a", video: { src: SRC, speed: 2, volume: 0.7, fit: "contain" } }), scene({ id: "b" }), scene({ id: "c", video: { src: "x.mp4", fit_time: "loop" } })]);
  const r = ct.spreadClip({ timeline: t, indices: [0, 1, 2], src: SRC, frames: framesOf([30, 30, 30]), fileMs: null, template: t.scenes[0].video });
  assert.ok(!("error" in r));
  assert.deepEqual(r.timeline.scenes.map((s) => [s.video!.speed, s.video!.volume, s.video!.fit, s.video!.fit_time]), [[2, 0.7, "contain", undefined], [2, 0.7, "contain", undefined], [undefined, undefined, undefined, "loop"]]);
  assert.deepEqual(r.timeline.scenes.map((s) => s.video!.trim_end_ms), [2000, 4000, 5000]);
});

test("spread runs: found from the trims, broken when a scene's length changes", () => {
  const t = timeline([scene({ id: "a" }), scene({ id: "b" }), scene({ id: "c" }), scene({ id: "d", video: { src: SRC } })]);
  const r = ct.spreadClip({ timeline: t, indices: [0, 1, 2], src: SRC, frames: framesOf([60, 30, 45]), fileMs: 6000 });
  assert.ok(!("error" in r));
  const fileMs = () => 6000;
  assert.deepEqual(ct.spreadRuns(r.timeline, framesOf([60, 30, 45, 30]), fileMs), [{ indices: [0, 1, 2], src: SRC, broken: [] }]);
  // Scene b became longer (its narration, a resize): the take jumps at its end.
  assert.deepEqual(ct.spreadRuns(r.timeline, framesOf([60, 40, 45, 30]), fileMs)[0].broken, [1]);
  // The last scene's length does not break the take (it only freezes or is cut at its end).
  assert.deepEqual(ct.spreadRuns(r.timeline, framesOf([60, 30, 99, 30]), fileMs)[0].broken, []);
  // A gap in the trims is not a run.
  const gap = { ...r.timeline, scenes: r.timeline.scenes.map((s, i) => (i === 1 ? { ...s, video: { ...s.video!, trim_start_ms: 2500 } } : s)) };
  assert.deepEqual(ct.spreadRuns(gap, framesOf([60, 30, 45, 30]), fileMs).map((x) => x.indices), [[1, 2]]);
});

// ---- waveforms -----------------------------------------------------------------------------------

test("wave.json is read defensively", () => {
  assert.deepEqual(wf.parseWave({ per_second: 50, peaks: [0, 255, 300, -1, "x"] }), { perSecond: 50, peaks: [0, 255, 255, 0, 0] });
  assert.equal(wf.parseWave(null), null);
  assert.equal(wf.parseWave({ peaks: [] }), null);
});

test("peaks down-sampled to pixel columns keep the loudest peak", () => {
  const peaks = Array.from({ length: 100 }, (_, i) => (i === 37 ? 255 : 10));
  const wave = { perSecond: 50, peaks };
  // Zoomed out: 4 columns over 2 s; the spike at 0.74 s is in column 1.
  assert.deepEqual(wf.peakColumns(wave, 0, 2000, 4).map((v) => Math.round(v * 255)), [10, 255, 10, 10]);
  // Zoomed in: one column per peak.
  assert.deepEqual(wf.peakColumns(wave, 700, 800, 5).map((v) => Math.round(v * 255)), [10, 10, 255, 10, 10]);
  // More columns than peaks: each column still shows its peak.
  assert.equal(wf.peakColumns(wave, 0, 100, 40).filter((v) => v > 0).length, 40);
  // Gain (voice-over), capped at 1; outside the file: silence.
  assert.deepEqual(wf.peakColumns(wave, 0, 40, 1, 2).map((v) => Math.round(v * 255)), [20]);
  assert.equal(wf.peakColumns(wave, 0, 2000, 4, 4)[1], 1);
  assert.deepEqual(wf.peakColumns(wave, 3000, 4000, 2), [0, 0]);
  assert.equal(wf.wavePath([0, 0.5, 0], 20), "M1.5 5.0V15.0");
});

test("a clip's own sound: from its trim start, silent while frozen, repeated when looping", () => {
  const peaks = Array.from({ length: 150 }, (_, i) => i);
  const wave = { perSecond: 50, peaks };
  const at = (c: VideoClip, frames: number, cols: number) => wf.clipSoundColumns(wave, c, 3000, frames, 30, cols).map((v) => Math.round(v * 255));
  const freeze = at({ src: "a.mp4", trim_start_ms: 1000, trim_end_ms: 2000, volume: 1 }, 60, 2);
  assert.deepEqual(freeze, [99, 0]);
  assert.deepEqual(at({ src: "a.mp4", trim_start_ms: 1000, trim_end_ms: 2000, volume: 1, fit_time: "loop" }, 60, 2), [99, 99]);
  assert.deepEqual(at({ src: "a.mp4", trim_start_ms: 1000, trim_end_ms: 2000, volume: 0.5 }, 60, 2), [50, 0]);
  assert.deepEqual(at({ src: "a.mp4", trim_start_ms: 1000, trim_end_ms: 2000 }, 60, 2), [0, 0]);
});

// ---- cue and scene-audio drags ------------------------------------------------------------------

const map = (shift: TimeMap["shift"] = null): TimeMap => ({
  fps: 30, spans: [], totalFrames: 300, totalMs: 10_000, savedTotalMs: 10_000, estimated: false, beatsPending: false, source: "resolved", shift,
});
const cue = (p: Partial<SubtitleCue> = {}): SubtitleCue => ({ start_ms: 1000, end_ms: 2000, text: "hi", words: [{ text: "hi", start_ms: 1000, end_ms: 1500 }], ...p }) as SubtitleCue;

test("a cue moves inside the video, with its words", () => {
  const a = td.dragCue(map(), cue(), "move", 500);
  assert.deepEqual([a.start_ms, a.end_ms, a.words?.[0].start_ms, a.words?.[0].end_ms], [1500, 2500, 1500, 2000]);
  assert.deepEqual([td.dragCue(map(), cue(), "move", -2000).start_ms, td.dragCue(map(), cue(), "move", 9500).end_ms], [0, 10_000]);
  assert.equal(td.cueChanged(cue(), td.dragCue(map(), cue(), "move", 0)), false);
});

test("a cue's edges trim it, at least MIN_CUE_MS long; trimming drops its word times", () => {
  const s = td.dragCue(map(), cue(), "start", 900);
  assert.deepEqual([s.start_ms, s.end_ms, s.words], [1800, 2000, undefined]);
  const e = td.dragCue(map(), cue(), "end", -900);
  assert.deepEqual([e.start_ms, e.end_ms], [1000, 1200]);
  assert.equal(td.dragCue(map(), cue(), "start", -5000).start_ms, 0);
  assert.equal(td.dragCue(map(), cue(), "end", 20_000).end_ms, 10_000);
});

test("a moved derived cue becomes the user's, in saved time where beat sync moved its scene", () => {
  // Beat sync moved the cut at 3000 to 3200: cues of the second scene show 200 ms later.
  const m = map({ before: [0, 3000], after: [0, 3200] });
  const derived = cue({ start_ms: 5000, end_ms: 6000, words: [{ text: "hi", start_ms: 5000, end_ms: 5500 }], auto: { from: "narration", scene: "b", key: "0123456789abcdef" } });
  const moved = td.dragCue(m, derived, "move", 100);
  assert.equal(moved.auto, undefined);
  assert.deepEqual([moved.start_ms, moved.end_ms, moved.words?.[0].start_ms], [4900, 5900, 4900]);
  // It shows exactly where it was dropped.
  assert.deepEqual(cueSpan(m, moved), { start: 5100, end: 6100 });
  const user = td.dragCue(m, cue({ start_ms: 4000, end_ms: 4500 }), "end", 300);
  assert.deepEqual(cueSpan(m, user), { start: 4200, end: 5000 });
});

test("snapping a drag: the closest edge to the closest point", () => {
  assert.deepEqual(td.snapDelta([1000, 2000], 480, [1500, 2510], 20), { delta: 500, guide: 1500 });
  assert.deepEqual(td.snapDelta([1000, 2000], 480, [1600], 20), { delta: 480, guide: null });
  assert.deepEqual(td.snapDelta([1000, 2000], 495, [1500, 2500], 20), { delta: 500, guide: 1500 });
  assert.deepEqual(td.cueEdges(map(), cue(), "move"), [1000, 2000]);
  assert.deepEqual(td.cueEdges(map(), cue(), "end"), [2000]);
});

test("scene audio offset: inside its scene, or growing a scene that follows its speech", () => {
  assert.equal(td.audioOffsetAfter(500, -800, 3000, false), 0);
  assert.equal(td.audioOffsetAfter(500, 4000, 3000, false), 2900);
  assert.equal(td.audioOffsetAfter(500, 4000, 3000, true), 4500);
  assert.equal(td.audioOffsetAfter(500, 250.4, 3000, false), 750);
});

test("while a clip the scene follows is trimmed, later scenes move with it", () => {
  const span = (index: number, startFrame: number, frames: number) => ({ index, id: `s${index}`, startFrame, frames, startMs: Math.round((startFrame * 1000) / 30), endMs: Math.round(((startFrame + frames) * 1000) / 30) }) as TimeMap["spans"][number];
  const m = { ...map(), spans: [span(0, 0, 90), span(1, 90, 60)], totalFrames: 150, totalMs: 5000 };
  const n = withSpanFrames(m, 0, 60);
  assert.deepEqual(n.spans.map((s) => [s.startFrame, s.frames, s.startMs, s.endMs]), [[0, 60, 0, 2000], [60, 60, 2000, 4000]]);
  assert.deepEqual([n.totalFrames, n.totalMs], [120, 4000]);
  assert.equal(withSpanFrames(m, 0, 90), m);
});
