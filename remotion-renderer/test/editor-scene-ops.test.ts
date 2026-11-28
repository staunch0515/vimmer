// P2 batch A (docs/P2-A-剪辑操作-报告.md): the timeline's scene operations in
// editor/src/sceneOps.ts — split at the playhead (table-driven over the length rules, clip fit
// modes, and keyframes / layers / sound effects across the cut), reorder, the multi-scene
// selection, delete / duplicate / insert, and copy / paste (ids, media references).
import assert from "node:assert/strict";
import { test } from "node:test";
import "./support/tsx.mjs";
import type { Scene, VideoClip, VideoTimeline } from "../src/types/timeline.ts";
import type { SplitFacts } from "../editor/src/sceneOps.ts";

const ops = await import("../editor/src/sceneOps.ts");
const { checkTimeline } = await import("../editor/src/model.ts");
const { msToFrames } = await import("../src/layout.ts");
const { reducer } = await import("../editor/src/state.ts");

const scene = (p: Partial<Scene>): Scene =>
  ({ id: "a", duration_ms: 3000, text: "On screen", highlights: [], image: null, motion: "static", audio: null, narration: null, ...p }) as Scene;
const tl = (scenes: Scene[], extra: Partial<VideoTimeline> = {}): VideoTimeline => ({
  fps: 30, resolution: { width: 1920, height: 1080 }, scenes, subtitles: [], ...extra,
});
const frames = (t: VideoTimeline) => t.scenes.reduce((n, s) => n + msToFrames(s.duration_ms, 30), 0);
const ok = <T extends { ok: boolean }>(r: T | null): Extract<T, { ok: true }> => {
  assert.ok(r, "expected a result");
  if (!r.ok) assert.fail(`refused: ${(r as unknown as { reason: string }).reason}`);
  return r as Extract<T, { ok: true }>;
};
const refused = (r: { ok: boolean } | null, re: RegExp) => {
  assert.ok(r && !r.ok, "expected a refusal");
  assert.match((r as { reason: string }).reason, re);
};
const clip = (p: Partial<VideoClip> = {}): VideoClip => ({ src: "assets/clips/c.mp4", ...p });

// ---- split: lengths and length rules ------------------------------------------------------------

type Row = {
  name: string;
  s: Partial<Scene>;
  /** Resolved frames of the scene and the cut (frames into it). */
  f: number;
  at: number;
  facts?: Partial<SplitFacts>;
  /** Expected: duration_ms and duration_mode of the halves (undefined = field absent). */
  a?: [number, Scene["duration_mode"]];
  b?: [number, Scene["duration_mode"]];
  /** The resolved total is kept (the halves resolve to exactly the frames before / after the cut). */
  keepsTotal?: boolean;
  refuse?: RegExp;
};

const rows: Row[] = [
  { name: "固定", s: { duration_mode: "fixed" }, f: 90, at: 30, a: [1000, "fixed"], b: [2000, "fixed"], keepsTotal: true },
  { name: "自动, no speech", s: {}, f: 90, at: 45, a: [1500, undefined], b: [1500, undefined], keepsTotal: true },
  {
    name: "自动 + narration, cut after the speech and its pause: the first half still follows it",
    s: { narration: { voice: null } }, f: 90, at: 60, facts: { speech: { driverMs: 1500, estimated: false } },
    a: [2000, undefined], b: [1000, undefined], keepsTotal: true,
  },
  {
    name: "随旁白, cut after the speech: the second half has nothing to follow → 固定",
    s: { duration_mode: "speech", duration_ms: 1000, narration: { voice: null } }, f: 120, at: 60, facts: { speech: { driverMs: 1800, estimated: false } },
    a: [2000, "speech"], b: [2000, "fixed"], keepsTotal: true,
  },
  {
    name: "cut inside the 300 ms pause after the speech: first half becomes 固定 at the cut",
    s: { narration: { voice: null } }, f: 90, at: 39, facts: { speech: { driverMs: 1500, estimated: false } },
    a: [1300, "fixed"], b: [1700, undefined], keepsTotal: true,
  },
  { name: "cut inside the speech is refused", s: { narration: { voice: null } }, f: 90, at: 30, facts: { speech: { driverMs: 1500, estimated: false } }, refuse: /narration cannot be split/ },
  { name: "固定 with a cut-off narration still cannot be cut inside it", s: { duration_mode: "fixed", narration: { voice: null } }, f: 60, at: 30, facts: { speech: { driverMs: 4000, estimated: false } }, refuse: /narration/ },
  { name: "cut inside the scene's own audio is refused", s: { audio: { source: "assets/a.wav", offset_ms: 0 } }, f: 90, at: 30, facts: { audioEndMs: 1500 }, refuse: /scene audio/ },
  {
    name: "随素材: both halves follow their part of the clip (minimum = floor, at least 1 s)",
    s: { duration_mode: "clip", duration_ms: 1000, video: clip({ trim_start_ms: 1000, trim_end_ms: 7000 }) }, f: 180, at: 60,
    a: [1000, "clip"], b: [1000, "clip"],
  },
  { name: "too close to the start", s: {}, f: 90, at: 10, refuse: /at least/ },
  { name: "too close to the end", s: {}, f: 90, at: 85, refuse: /at least/ },
  { name: "on the cut itself", s: {}, f: 90, at: 0, refuse: /scene cut/ },
  { name: "inside the transition", s: { transition_in: { kind: "fade", duration_ms: 1000 } }, f: 90, at: 20, refuse: /transition/ },
  { name: "a template scene", s: { template: { name: "intro" } }, f: 90, at: 45, refuse: /template/ },
];

for (const row of rows) {
  test(`split: ${row.name}`, () => {
    // The scene under test is the second one, so a transition on it is allowed.
    const t = tl([scene({ id: "lead", duration_ms: 1000 }), scene(row.s)]);
    const r = ops.splitScene(t, 1, { frames: row.f, atFrame: row.at, ...row.facts });
    if (row.refuse) return refused(r, row.refuse);
    const out = ok(r).timeline;
    const [x, y] = [out.scenes[1], out.scenes[2]];
    assert.equal(x.id, "a", "the first half keeps the id");
    assert.equal(y.id, "a-2");
    assert.deepEqual([x.duration_ms, x.duration_mode], row.a);
    assert.deepEqual([y.duration_ms, y.duration_mode], row.b);
    assert.deepEqual(ok(r).selection, { kind: "scene", index: 2 });
    if (row.keepsTotal) assert.equal(msToFrames(x.duration_ms, 30) + msToFrames(y.duration_ms, 30), row.f);
    assert.deepEqual(checkTimeline(out), checkTimeline(t).filter(() => false), "no problems");
    // Narration and the scene's audio stay on the first half; text on both.
    assert.equal(y.narration, null);
    assert.equal(y.audio, null);
    assert.equal(y.text, x.text);
    assert.equal(y.transition_in, undefined);
  });
}

test("split: ids stay unique (a-2 taken → a-3), the logo hidden on the scene is hidden on both halves", () => {
  const t = tl([scene({}), scene({ id: "a-2" })], { brand: { logo: { src: "logo.png", hide_on: ["a"] } } });
  const out = ok(ops.splitScene(t, 0, { frames: 90, atFrame: 45 })).timeline;
  assert.deepEqual(out.scenes.map((s) => s.id), ["a", "a-3", "a-2"]);
  assert.deepEqual(out.brand?.logo?.hide_on, ["a", "a-3"]);
});

test("split: estimated or unknown speech is noted, not refused", () => {
  const t = tl([scene({ narration: { voice: null } })]);
  assert.match(ok(ops.splitScene(t, 0, { frames: 90, atFrame: 60, speech: { driverMs: 1500, estimated: true } })).notes.join(), /estimated/);
  assert.match(ok(ops.splitScene(t, 0, { frames: 90, atFrame: 60 })).notes.join(), /narration length of .* is unknown/);
});

// ---- split: the background clip continues -------------------------------------------------------

type ClipRow = { name: string; c: Partial<VideoClip>; fileMs: number | null; f: number; at: number; a?: Partial<VideoClip>; b?: Partial<VideoClip>; note?: RegExp; refuse?: RegExp };
const clipRows: ClipRow[] = [
  { name: "freeze, cut before the end", c: { trim_start_ms: 500 }, fileMs: 10000, f: 120, at: 30, a: { trim_start_ms: 500, trim_end_ms: 1500 }, b: { trim_start_ms: 1500 } },
  { name: "speed 2: the cut is twice as far into the file", c: { speed: 2 }, fileMs: 8000, f: 60, at: 30, a: { trim_end_ms: 2000 }, b: { trim_start_ms: 2000 } },
  { name: "speed 0.5 with an out point", c: { speed: 0.5, trim_end_ms: 3000 }, fileMs: null, f: 180, at: 60, a: { trim_end_ms: 1000 }, b: { trim_start_ms: 1000, trim_end_ms: 3000 } },
  { name: "freeze, cut after the clip ended: the second half holds the last frame", c: { trim_end_ms: 2000 }, fileMs: 9000, f: 120, at: 90, a: { trim_end_ms: 2000 }, b: { trim_start_ms: 1967, trim_end_ms: 2000 } },
  { name: "loop, cut in the second round: continues from the same point", c: { trim_end_ms: 2000, fit_time: "loop" }, fileMs: 9000, f: 150, at: 75, a: { trim_end_ms: 2000 }, b: { trim_start_ms: 500, trim_end_ms: 2000 }, note: /Looping clip/ },
  { name: "loop, cut exactly on a loop boundary", c: { trim_end_ms: 2000, fit_time: "loop" }, fileMs: 9000, f: 150, at: 60, a: { trim_end_ms: 2000 }, b: { trim_end_ms: 2000 } },
  { name: "stretch: same fraction of the clip", c: { trim_end_ms: 2000, fit_time: "stretch" }, fileMs: null, f: 120, at: 30, a: { trim_end_ms: 500 }, b: { trim_start_ms: 500, trim_end_ms: 2000 } },
  { name: "stretch without a known length is refused", c: { fit_time: "stretch" }, fileMs: null, f: 120, at: 30, refuse: /stretch/ },
  { name: "unknown length: assumed still playing, noted", c: {}, fileMs: null, f: 120, at: 30, a: { trim_end_ms: 1000 }, b: { trim_start_ms: 1000 }, note: /unknown/ },
];
for (const row of clipRows) {
  test(`split: background clip, ${row.name}`, () => {
    const t = tl([scene({ duration_mode: "fixed", duration_ms: Math.round((row.f * 1000) / 30), video: clip(row.c) })]);
    const r = ops.splitScene(t, 0, { frames: row.f, atFrame: row.at, fileMs: () => row.fileMs });
    if (row.refuse) return refused(r, row.refuse);
    const out = ok(r);
    const pick = (v: VideoClip | null | undefined) => ({ trim_start_ms: v?.trim_start_ms, trim_end_ms: v?.trim_end_ms });
    assert.deepEqual(pick(out.timeline.scenes[0].video), { trim_start_ms: undefined, trim_end_ms: undefined, ...row.a });
    assert.deepEqual(pick(out.timeline.scenes[1].video), { trim_start_ms: undefined, trim_end_ms: undefined, ...row.b });
    assert.equal(out.timeline.scenes[1].video?.fit_time, row.c.fit_time, "fit and speed carry over");
    assert.equal(out.timeline.scenes[1].video?.speed, row.c.speed);
    if (row.note) assert.match(out.notes.join(), row.note);
    assert.deepEqual(checkTimeline(out.timeline), []);
  });
}

test("split: 随素材 halves play exactly their part (each clip plays as long as its half shows)", () => {
  const t = tl([scene({ duration_mode: "clip", duration_ms: 1000, video: clip({ trim_start_ms: 1000, trim_end_ms: 7000, speed: 2 }) })]);
  // The clip plays 3000 ms (6000 ms of file at 2×) = 90 frames; cut at 1 s.
  const out = ok(ops.splitScene(t, 0, { frames: 90, atFrame: 30, fileMs: () => 20000 })).timeline;
  const play = (s: Scene) => ((s.video!.trim_end_ms ?? 0) - (s.video!.trim_start_ms ?? 0)) / (s.video!.speed ?? 1);
  assert.deepEqual(out.scenes.map(play), [1000, 2000]);
  assert.deepEqual(out.scenes.map((s) => s.duration_mode), ["clip", "clip"]);
  // A minimum no longer than the part, so each half follows its part (resolves to it).
  assert.ok(out.scenes.every((s) => s.duration_ms <= play(s)));
});

test("split: a 随素材 scene held past its clip keeps the held length on the second half", () => {
  // Clip plays 2 s, the scene's minimum is 4 s (held); cut at 3 s.
  const t = tl([scene({ duration_mode: "clip", duration_ms: 4000, video: clip({ trim_end_ms: 2000 }) })]);
  const out = ok(ops.splitScene(t, 0, { frames: 120, atFrame: 90, fileMs: () => 9000 })).timeline;
  assert.deepEqual(out.scenes.map((s) => s.duration_ms), [3000, 1000]);
});

// ---- split: keyframes, motion, layers, sound effects -----------------------------------------------

test("split: keyframes across the cut end and start on the pose at the cut", () => {
  const t = tl([scene({ image: "p.png", keyframes: [{ at_ms: 0, scale: 1 }, { at_ms: 2000, scale: 2, x: 10 }, { at_ms: 2900, scale: 2.5 }] })]);
  const out = ok(ops.splitScene(t, 0, { frames: 90, atFrame: 30 })).timeline;
  const [a, b] = out.scenes;
  assert.deepEqual(a.keyframes, [{ at_ms: 0, scale: 1 }, { at_ms: 1000, scale: 1.5, x: 5, y: 0, opacity: 1, rotation: 0 }]);
  assert.deepEqual(b.keyframes, [{ at_ms: 0, scale: 1.5, x: 5, y: 0, opacity: 1, rotation: 0 }, { at_ms: 1000, scale: 2, x: 10 }, { at_ms: 1900, scale: 2.5 }]);
});

test("split: keyframes all before the cut: the second half holds the last pose", () => {
  const t = tl([scene({ image: "p.png", keyframes: [{ at_ms: 0, opacity: 0 }, { at_ms: 500, opacity: 1 }] })]);
  const [a, b] = ok(ops.splitScene(t, 0, { frames: 90, atFrame: 45 })).timeline.scenes;
  assert.deepEqual(a.keyframes, [{ at_ms: 0, opacity: 0 }, { at_ms: 500, opacity: 1 }]);
  assert.equal(b.keyframes?.length, 1);
  assert.equal(b.keyframes![0].opacity, 1);
});

test("split: a motion preset becomes keyframes, so the move continues instead of starting again", () => {
  const t = tl([scene({ image: "p.png", motion: "zoom_in" })]);
  const [a, b] = ok(ops.splitScene(t, 0, { frames: 90, atFrame: 45 })).timeline.scenes;
  assert.deepEqual(a.keyframes, [{ at_ms: 0, scale: 1 }, { at_ms: 1500, scale: 1.06 }]);
  assert.deepEqual(b.keyframes, [{ at_ms: 0, scale: 1.06 }, { at_ms: 1500, scale: 1.12 }]);
  // No background: nothing to move, no keyframes.
  const plain = ok(ops.splitScene(tl([scene({ motion: "zoom_in" })]), 0, { frames: 90, atFrame: 45 })).timeline;
  assert.equal(plain.scenes[0].keyframes, undefined);
});

test("split: layers and sound effects go to their half, moved; a layer across the cut is in both", () => {
  const t = tl([
    scene({
      duration_ms: 4000,
      layers: [
        { kind: "shape", id: "early", x: 0, y: 0, width: 0.1, height: 0.1, fill: "#fff", end_ms: 800 },
        { kind: "shape", id: "across", x: 0, y: 0, width: 0.1, height: 0.1, fill: "#fff", start_ms: 500, end_ms: 3000, enter: { kind: "fade" }, exit: { kind: "fade" }, keyframes: [{ at_ms: 500, opacity: 0 }, { at_ms: 2500, opacity: 1 }] },
        { kind: "shape", id: "late", x: 0, y: 0, width: 0.1, height: 0.1, fill: "#fff", start_ms: 2500 },
        { kind: "video", id: "pip", x: 0, y: 0, width: 0.3, height: 0.3, src: "assets/clips/p.mp4", start_ms: 1000, trim_start_ms: 200 },
        { kind: "counter", id: "count", x: 0, y: 0, width: 0.3, to: 100 },
      ],
      sfx: [
        { src: "a.wav", at_ms: 100 },
        { src: "b.wav", at_ms: 2000 },
        { src: "c.wav", on: { layer: "late", event: "enter" } },
        { src: "d.wav", on: { layer: "across", event: "exit" } },
        { src: "e.wav", on: { layer: "across", event: "enter" } },
      ],
    }),
  ]);
  const r = ok(ops.splitScene(t, 0, { frames: 120, atFrame: 45, fileMs: () => 60000 }));
  const [a, b] = r.timeline.scenes;
  assert.deepEqual(a.layers!.map((l) => l.id), ["early", "across", "pip", "count"]);
  assert.deepEqual(b.layers!.map((l) => l.id), ["across", "late", "pip", "count"]);
  const across = [a.layers![1], b.layers![0]];
  assert.deepEqual([across[0].start_ms, across[0].end_ms, !!across[0].enter, !!across[0].exit], [500, 1500, true, false]);
  assert.deepEqual([across[1].start_ms, across[1].end_ms, !!across[1].enter, !!across[1].exit], [undefined, 1500, false, true]);
  assert.deepEqual(across[0].keyframes!.map((k) => [k.at_ms, k.opacity]), [[500, 0], [1500, 0.5]]);
  assert.deepEqual(across[1].keyframes!.map((k) => [k.at_ms, k.opacity]), [[0, 0.5], [1000, 1]]);
  assert.equal(b.layers![1].start_ms, 1000, "late moved to the second half's time");
  // The video layer continues: 500 ms into it (it starts at 1000, the cut is at 1500).
  assert.deepEqual([(a.layers![2] as VideoClip).trim_start_ms, (a.layers![2] as VideoClip).trim_end_ms], [200, 700]);
  assert.deepEqual([(b.layers![2] as VideoClip).trim_start_ms, (b.layers![2] as VideoClip).trim_end_ms], [700, undefined]);
  assert.deepEqual(a.sfx!.map((x) => x.src), ["a.wav", "e.wav"]);
  assert.deepEqual(b.sfx!.map((x) => [x.src, x.at_ms]), [["b.wav", 500], ["c.wav", undefined], ["d.wav", undefined]]);
  assert.match(r.notes.join(), /"count"/, "a counter across the cut counts again: noted");
  assert.deepEqual(checkTimeline(r.timeline), []);
});

test("split: the subtitle cues (global time) are not touched", () => {
  const t = tl([scene({})], { subtitles: [{ start_ms: 500, end_ms: 2500, text: "x" }] });
  assert.deepEqual(ok(ops.splitScene(t, 0, { frames: 90, atFrame: 45 })).timeline.subtitles, t.subtitles);
});

// ---- selection -------------------------------------------------------------------------------------

test("selection: click, ⇧-click range from the shown scene, ⌘-click toggle, select all", () => {
  let sel = ops.clickScene({ kind: "none" }, 2, {});
  assert.deepEqual(sel, { kind: "scene", index: 2 });
  sel = ops.clickScene(sel, 5, { shift: true });
  assert.deepEqual(sel, { kind: "scene", index: 2, scenes: [2, 3, 4, 5] });
  sel = ops.clickScene(sel, 0, { shift: true });
  assert.deepEqual(sel, { kind: "scene", index: 2, scenes: [0, 1, 2] }, "the anchor stays");
  sel = ops.clickScene(sel, 7, { toggle: true });
  assert.deepEqual(sel, { kind: "scene", index: 7, scenes: [0, 1, 2, 7] });
  sel = ops.clickScene(sel, 7, { toggle: true });
  assert.deepEqual(sel, { kind: "scene", index: 2, scenes: [0, 1, 2] }, "removing the shown one shows the nearest left");
  sel = ops.clickScene({ kind: "scene", index: 1 }, 1, { toggle: true });
  assert.deepEqual(sel, { kind: "scene", index: 1 }, "never empty");
  assert.deepEqual(ops.clickScene({ kind: "subtitle", index: 0 }, 3, { shift: true }), { kind: "scene", index: 3 });
  assert.deepEqual(ops.selectAllScenes({ kind: "scene", index: 2 }, 4), { kind: "scene", index: 2, scenes: [0, 1, 2, 3] });
  assert.deepEqual(ops.selectedScenes({ kind: "layer", sceneIndex: 1, index: 0 }), []);
  assert.deepEqual(ops.keptSceneSelection({ kind: "scene", index: 3, scenes: [1, 3, 4] }, 3), { kind: "scene", index: 1 });
});

test("insertion point: after the last selected scene, else the playhead's, else the end", () => {
  assert.equal(ops.insertAfter({ kind: "scene", index: 1, scenes: [1, 4] }, 6, 0), 4);
  assert.equal(ops.insertAfter({ kind: "layer", sceneIndex: 2, index: 0 }, 6, 0), 2);
  assert.equal(ops.insertAfter({ kind: "none" }, 6, 3), 3);
  assert.equal(ops.insertAfter({ kind: "subtitle", index: 0 }, 6, null), 5);
});

// ---- insert, delete, duplicate -----------------------------------------------------------------------

const abc = () => tl([scene({ id: "a" }), scene({ id: "b", transition_in: { kind: "fade", duration_ms: 400 } }), scene({ id: "c" })]);
const ids = (t: VideoTimeline) => t.scenes.map((s) => s.id);

test("insert: after a scene, with an id that is free", () => {
  const t = tl([scene({ id: "scene-03" }), scene({ id: "b" })]);
  const r = ok(ops.insertScene(t, 0));
  assert.deepEqual(ids(r.timeline), ["scene-03", "scene-03-2", "b"]);
  assert.deepEqual(r.selection, { kind: "scene", index: 1 });
});

test("delete: a set; never the last scene; a scene that becomes first loses its transition", () => {
  const r = ok(ops.deleteScenes(abc(), [0]));
  assert.deepEqual(ids(r.timeline), ["b", "c"]);
  assert.equal(r.timeline.scenes[0].transition_in, undefined);
  assert.match(r.notes.join(), /transition/);
  refused(ops.deleteScenes(abc(), [0, 1, 2]), /Cannot delete all/);
  refused(ops.deleteScenes(tl([scene({})]), [0]), /last scene/);
});

test("duplicate: copies after the last selected, ids unique even when repeated", () => {
  let t = abc();
  let r = ok(ops.duplicateScenes(t, [0, 2]));
  assert.deepEqual(ids(r.timeline), ["a", "b", "c", "a-2", "c-2"]);
  assert.deepEqual(r.selection, { kind: "scene", index: 3, scenes: [3, 4] });
  t = r.timeline;
  r = ok(ops.duplicateScenes(t, [3]));
  assert.deepEqual(ids(r.timeline), ["a", "b", "c", "a-2", "a-3", "c-2"]);
  assert.deepEqual(checkTimeline(r.timeline), []);
});

test("reducer: duplicate twice never makes equal ids; Delete never removes the last scene; + scene after", () => {
  const start = { timeline: tl([scene({ id: "a" })]), selection: { kind: "none" } as const, history: [], future: [] };
  let s = reducer(start, { type: "duplicateScene", index: 0 });
  s = reducer(s, { type: "duplicateScene", index: 0 });
  assert.deepEqual(ids(s.timeline), ["a", "a-3", "a-2"]);
  const one = reducer(start, { type: "deleteScene", index: 0 });
  assert.equal(one.timeline, start.timeline, "nothing happens");
  assert.equal(one.history.length, 0, "no undo step");
  const added = reducer(s, { type: "addScene", after: 0 });
  assert.equal(added.timeline.scenes.length, 4);
  assert.deepEqual(added.selection, { kind: "scene", index: 1 });
  const atEnd = reducer(s, { type: "addScene" });
  assert.deepEqual(atEnd.selection, { kind: "scene", index: 3 });
  // Undo keeps the multi selection while its scenes exist.
  const multi = reducer(added, { type: "select", selection: { kind: "scene", index: 3, scenes: [1, 3] } });
  const undone = reducer(multi, { type: "undo" });
  assert.deepEqual(undone.selection, { kind: "scene", index: 1 });
});

// ---- reorder -----------------------------------------------------------------------------------------

test("reorder: move a set into a gap; the moved scenes stay selected; the first scene loses its transition", () => {
  const t = tl(["a", "b", "c", "d", "e"].map((id) => scene({ id, transition_in: id === "a" ? undefined : { kind: "fade", duration_ms: 300 } })));
  let r = ok(ops.moveScenesTo(t, [1, 3], 5));
  assert.deepEqual(ids(r.timeline), ["a", "c", "e", "b", "d"]);
  assert.deepEqual(r.selection, { kind: "scene", index: 3, scenes: [3, 4] });
  r = ok(ops.moveScenesTo(t, [2], 0, "c"));
  assert.deepEqual(ids(r.timeline), ["c", "a", "b", "d", "e"]);
  assert.equal(r.timeline.scenes[0].transition_in, undefined);
  assert.match(r.notes.join(), /"c".*transition/);
  assert.deepEqual(checkTimeline(r.timeline), []);
  assert.equal(ops.moveScenesTo(t, [1, 2], 1), null, "dropped where it is");
  assert.equal(ops.moveScenesTo(t, [1, 2], 3), null);
});

test("reorder: ⌥←/→ moves the set one place, blocks stay blocks, stops at the ends", () => {
  const t = tl(["a", "b", "c", "d"].map((id) => scene({ id })));
  assert.deepEqual(ids(ok(ops.nudgeScenes(t, [1, 2], 1)).timeline), ["a", "d", "b", "c"]);
  assert.deepEqual(ids(ok(ops.nudgeScenes(t, [1, 3], -1)).timeline), ["b", "a", "d", "c"]);
  assert.equal(ops.nudgeScenes(t, [0, 2], -1), null);
  assert.equal(ops.nudgeScenes(t, [3], 1), null);
});

test("reorder: the drop gap from display time (spans of the time map)", () => {
  const spans = [{ startMs: 0, endMs: 1000 }, { startMs: 1000, endMs: 4000 }, { startMs: 4000, endMs: 5000 }];
  assert.deepEqual([100, 600, 2400, 2600, 4600, 9000].map((ms) => ops.gapAt(spans, ms)), [0, 1, 1, 2, 3, 3]);
  assert.equal(ops.gapIsNoop([1, 2], 3), true);
  assert.equal(ops.gapIsNoop([1, 3], 2), false, "a set with a hole always moves");
});

// ---- copy and paste ------------------------------------------------------------------------------------

const projectA = {
  projectDir: "/p/A",
  pathOfId: (id: string) => ({ m_1: "media/clip.mp4", m_2: "media/pic.png" })[id] ?? null,
  idOfPath: (p: string) => ({ "media/clip.mp4": "m_1", "media/pic.png": "m_2" })[p] ?? null,
  isProjectFile: (p: string) => p.startsWith("media/"),
};
const projectB = {
  projectDir: "/p/B",
  pathOfId: (id: string) => ({ m_9: "media/other.mp4" })[id] ?? null,
  idOfPath: (p: string) => ({ "media/other.mp4": "m_9" })[p] ?? null,
  isProjectFile: (p: string) => p.startsWith("media/"),
};
const withMedia = () =>
  tl([
    scene({ id: "x", video: clip({ src: "asset:m_1" }), sfx: [{ src: "assets/sfx/whoosh.wav", at_ms: 0 }] }),
    scene({ id: "y", image: "asset:m_2", transition_in: { kind: "fade", duration_ms: 400 }, layers: [{ kind: "image", id: "logo", x: 0, y: 0, width: 0.1, src: "asset:m_gone" }] }),
  ]);

test("copy: ids become paths, the project's own files are listed, missing ids kept and reported", () => {
  const c = ops.copyScenes(withMedia(), [0, 1], projectA);
  const clip = ops.parseScenesClip(c.text)!;
  assert.equal(clip.type, "vimmer/scenes");
  assert.equal(clip.project, "/p/A");
  assert.deepEqual(clip.projectFiles, ["media/clip.mp4", "media/pic.png"]);
  assert.equal(clip.scenes[0].video?.src, "media/clip.mp4");
  assert.equal(clip.scenes[1].image, "media/pic.png");
  assert.deepEqual(c.missing, ["asset:m_gone"]);
  assert.equal(ops.parseScenesClip("hello"), null);
  assert.equal(ops.parseScenesClip(JSON.stringify({ type: "other", scenes: [] })), null);
});

test("paste into the same project: after the selection, ids fixed, paths back to ids, leading transition dropped", () => {
  const t = withMedia();
  const text = ops.copyScenes(t, [1, 0], projectA).text;
  const first = ok(ops.pasteScenes(t, ops.parseScenesClip(text)!, -1, projectA));
  // In timeline order: y (dropped its transition: it is first now), then x.
  assert.deepEqual(ids(first.timeline), ["x-2", "y-2", "x", "y"]);
  assert.deepEqual(first.selection, { kind: "scene", index: 0, scenes: [0, 1] });
  assert.equal(first.timeline.scenes[0].video?.src, "asset:m_1");
  assert.equal(first.timeline.scenes[1].image, "asset:m_2");
  assert.equal(first.timeline.scenes[1].transition_in?.kind, "fade", "not first: the transition stays");
  assert.deepEqual(first.foreign, []);
  const yFirst = ok(ops.pasteScenes(t, ops.parseScenesClip(ops.copyScenes(t, [1], projectA).text)!, -1, projectA));
  assert.equal(yFirst.timeline.scenes[0].transition_in, undefined);
  const after = ok(ops.pasteScenes(t, ops.parseScenesClip(text)!, 0, projectA));
  assert.deepEqual(ids(after.timeline), ["x", "x-2", "y-2", "y"]);
});

test("paste into another project: its files are listed to copy in, no foreign id is carried", () => {
  const t = withMedia();
  const clip = ops.parseScenesClip(ops.copyScenes(t, [0, 1], projectA).text)!;
  const target = tl([scene({ id: "z" })]);
  const r = ok(ops.pasteScenes(target, clip, 0, projectB));
  assert.deepEqual(r.foreign, [
    { path: "media/clip.mp4", absolute: "/p/A/media/clip.mp4" },
    { path: "media/pic.png", absolute: "/p/A/media/pic.png" },
  ]);
  assert.equal(r.timeline.scenes[1].video?.src, "media/clip.mp4", "a path until copied in");
  assert.equal(r.timeline.scenes[1].sfx?.[0].src, "assets/sfx/whoosh.wav", "shared assets stay paths");
  assert.match(r.notes.join(), /another project/);
  const refs = JSON.stringify(r.timeline);
  assert.ok(!refs.includes("asset:m_1") && !refs.includes("asset:m_2"));
  // After App copied the files in (desktop import gives ids of THIS project):
  const done = ok(ops.pasteScenes(target, clip, 0, projectB, { "media/clip.mp4": "asset:m_77", "media/pic.png": "asset:m_78" }));
  assert.equal(done.timeline.scenes[1].video?.src, "asset:m_77");
  assert.equal(done.timeline.scenes[2].image, "asset:m_78");
  assert.ok(!done.notes.join().includes("another project"));
  // Into a plain file: stays paths, noted.
  const plain = ok(ops.pasteScenes(target, clip, 0, { projectDir: null, pathOfId: () => null, idOfPath: () => null, isProjectFile: () => false }));
  assert.equal(plain.timeline.scenes[1].video?.src, "media/clip.mp4");
  assert.equal(plain.foreign.length, 2);
});

test("newProblems: a copy carrying its source's problem is not a new problem", () => {
  const t = tl([scene({ id: "a", text: "" })]);
  const copy = ok(ops.duplicateScenes(t, [0]));
  assert.deepEqual(copy.notes, []);
  const pasted = ok(ops.pasteScenes(tl([scene({ id: "b" })]), ops.parseScenesClip(ops.copyScenes(t, [0], projectA).text)!, 0, projectA));
  assert.match(pasted.notes.join(), /needs text/);
});

test("split then total: a multi-scene timeline keeps its frames", () => {
  const t = tl([scene({ id: "a", duration_ms: 2000 }), scene({ id: "b", duration_ms: 3000, video: clip({ trim_end_ms: 5000 }) }), scene({ id: "c", duration_ms: 1000 })]);
  const r = ok(ops.splitScene(t, 1, { frames: 90, atFrame: 37, fileMs: () => 9000 }));
  assert.equal(frames(r.timeline), frames(t));
  assert.equal(r.timeline.scenes.length, 4);
});

test("split: a layer part shorter than its enter / exit gets a shorter animation; counts are cut to their part", () => {
  const t = tl([
    scene({
      layers: [
        { kind: "text", id: "title", x: 0, y: 0, width: 0.5, text: "T", start_ms: 500, end_ms: 2900, enter: { kind: "fade" }, exit: { kind: "fade", duration_ms: 600 } },
        { kind: "counter", id: "n", x: 0, y: 0, width: 0.3, to: 100, duration_ms: 2000 },
        { kind: "counter", id: "done", x: 0, y: 0, width: 0.3, from: 5, to: 50, duration_ms: 600 },
      ],
    }),
  ]);
  // Cut at 800 ms: "title" has 300 ms in the first half (its 400 ms enter is cut to 300).
  const r = ok(ops.splitScene(t, 0, { frames: 90, atFrame: 24 }));
  const [a, b] = r.timeline.scenes;
  assert.equal(a.layers![0].enter?.duration_ms, 300);
  assert.equal(b.layers![0].exit?.duration_ms, 600);
  assert.deepEqual([(a.layers![1] as { duration_ms?: number }).duration_ms, (b.layers![1] as { duration_ms?: number }).duration_ms], [800, 2000]);
  // Finished before the cut: the second half shows its final value.
  const fin = b.layers![2] as { from?: number; to: number; duration_ms?: number };
  assert.deepEqual([fin.from, fin.to, fin.duration_ms], [50, 50, undefined]);
  assert.match(r.notes.join(), /shortened/);
  assert.match(r.notes.join(), /"n"/);
  assert.ok(!r.notes.join().includes("\"done\""));
  assert.deepEqual(checkTimeline(r.timeline), []);
});

test("split: a scene shown shorter than saved (beat sync) keeps its inner times in the second half", () => {
  const t = tl([scene({ image: "p.png", keyframes: [{ at_ms: 0, scale: 1 }, { at_ms: 3000, scale: 2 }] })]);
  // Shown 2800 ms (beat sync took 200 ms), cut at 1000 ms: the last keyframe is at 2000 in the second half.
  const r = ok(ops.splitScene(t, 0, { frames: 84, atFrame: 30 }));
  assert.equal(r.timeline.scenes[1].duration_ms, 2000);
  assert.match(r.notes.join(), /total length changes/);
  assert.deepEqual(checkTimeline(r.timeline), []);
});

test("a scene is renamed, and what names it follows", () => {
  const t = tl([scene({ id: "intro" }), scene({ id: "body" })], {
    brand: { logo: { src: "assets/logo.png", hide_on: ["intro", "other"] } } as VideoTimeline["brand"],
    subtitles: [
      { start_ms: 0, end_ms: 900, text: "Hi", auto: { from: "narration", scene: "intro", key: "k" } },
      { start_ms: 1000, end_ms: 1900, text: "Mine" },
      { start_ms: 2000, end_ms: 2900, text: "Body", auto: { from: "narration", scene: "body", key: "k2" } },
    ] as VideoTimeline["subtitles"],
  });
  const r = ops.renameScene(t, 0, "  opening  ");
  assert.ok(r && r.ok);
  if (!r || !r.ok) return;
  assert.deepEqual(r.timeline.scenes.map((s) => s.id), ["opening", "body"], "trimmed");
  assert.deepEqual(r.timeline.brand?.logo?.hide_on, ["opening", "other"]);
  assert.deepEqual(r.timeline.subtitles.map((c) => c.auto?.scene ?? null), ["opening", null, "body"]);
  assert.deepEqual(r.selection, { kind: "scene", index: 0 });
  assert.equal(checkTimeline(r.timeline).length, checkTimeline(t).length, "no new problem");
  // The rest of the document is untouched.
  assert.equal(r.timeline.scenes[1], t.scenes[1]);
  assert.equal(t.scenes[0].id, "intro", "the old document is not changed");
});

test("a scene name must be non-empty and its own", () => {
  const t = tl([scene({ id: "intro" }), scene({ id: "body" })]);
  assert.equal(ops.renameScene(t, 0, "intro"), null, "unchanged: nothing to do");
  assert.equal(ops.renameScene(t, 0, " intro "), null);
  assert.deepEqual(ops.renameScene(t, 0, "   "), { ok: false, reason: "A scene needs a name." });
  assert.deepEqual(ops.renameScene(t, 0, "body"), { ok: false, reason: "Another scene is already called “body”." });
  assert.deepEqual(ops.renameScene(t, 5, "x"), { ok: false, reason: "That scene no longer exists" });
  assert.equal(ops.sceneNameProblem(t, 1, "body"), null, "its own name is fine");
  assert.equal(ops.sceneNameProblem(t, 1, "场景二"), null, "any language");
  // Without a brand or derived cues the rename touches only the scene.
  const r = ops.renameScene(t, 1, "middle");
  assert.ok(r && r.ok && r.timeline.brand === t.brand && r.timeline.subtitles === t.subtitles);
});

test("a click on a scene block moves the playhead there only when it is elsewhere", () => {
  const span = { startFrame: 120, frames: 90 }; // frames 120..209
  assert.equal(ops.clickSeekFrame(span, 10, 150), 150, "from another scene: to the frame clicked");
  assert.equal(ops.clickSeekFrame(span, 300, 125.4), 125, "rounded");
  assert.equal(ops.clickSeekFrame(span, 130, 200), null, "already in the scene: stays where the user set it");
  assert.equal(ops.clickSeekFrame(span, 120, 200), null, "its first frame counts as in it");
  assert.equal(ops.clickSeekFrame(span, 209, 130), null, "and its last");
  assert.equal(ops.clickSeekFrame(span, 210, 130), 130, "the next scene's first frame does not");
  assert.equal(ops.clickSeekFrame(span, 0, 90), 120, "a click before the start (an edge pixel) lands on the scene");
  assert.equal(ops.clickSeekFrame(span, 0, 400), 209, "and after its end on its last frame");
  assert.equal(ops.clickSeekFrame({ startFrame: 0, frames: 0 }, 50, 3), 0, "a zero-length span still has its first frame");
});
