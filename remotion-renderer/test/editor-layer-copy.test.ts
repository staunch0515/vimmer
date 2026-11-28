// A layer copied into other scenes (editor/src/layerCopy.ts, the `copyLayerTo` action in state.ts).
import assert from "node:assert/strict";
import { test } from "node:test";
import "./support/tsx.mjs";
import type { Scene, VideoTimeline } from "../src/types/timeline.ts";

const { copyLayerTo, copyProblem } = await import("../editor/src/layerCopy.ts");
const { reducer } = await import("../editor/src/state.ts");

const brand = (extra: Record<string, unknown> = {}) => ({ id: "brand", kind: "text", x: 0.5, y: 0.05, width: 0.8, text: "Corner Cup Coffee", font_size: 0.03, ...extra });
const scene = (id: string, layers: unknown[]): Scene =>
  ({ id, duration_ms: 4000, text: null, highlights: [], image: null, motion: "static", audio: null, layers }) as unknown as Scene;
const tl = (): VideoTimeline =>
  ({
    fps: 30, resolution: { width: 1080, height: 1920 }, subtitles: [],
    scenes: [
      scene("intro", [brand(), { id: "bg", kind: "shape", x: 0, y: 0, width: 1, height: 1, fill: "#111" }]),
      scene("c1", [{ id: "bg", kind: "shape", x: 0, y: 0, width: 1, height: 1, fill: "#222" }, brand({ keyframes: [{ at_ms: 0, scale: 1 }] })]),
      scene("c2", [brand({ keyframes: [{ at_ms: 0, scale: 2 }] })]),
      scene("outro", [{ id: "brand", kind: "shape", x: 0, y: 0, width: 1, height: 0.1 }]), // same id, another kind: not a twin
      scene("big", [brand({ y: 0.3, font_size: 0.06 })]), // same name, set up differently
    ],
  }) as unknown as VideoTimeline;

test("a layer is copied into chosen scenes under its name, fitted to each", () => {
  const t = tl();
  // The brand line of the intro into the outro (a shape is named brand there) and a new scene.
  const withNew = { ...t, scenes: [...t.scenes, scene("customer-4", []), { ...scene("short", []), duration_ms: 1000 }] } as VideoTimeline;
  assert.equal(copyProblem(withNew, 1, 1, 0), "already has it");
  assert.equal(copyProblem(withNew, 1, 1, 3), "has another layer named “brand”");
  assert.equal(copyProblem(withNew, 1, 1, 1), "not a scene to copy into");
  assert.equal(copyProblem(withNew, 1, 1, 5), null);
  const full = { ...withNew, scenes: withNew.scenes.map((s, i) => (i === 5 ? { ...s, layers: Array.from({ length: 32 }, (_, k) => ({ id: `l${k}`, kind: "shape" })) } : s)) } as VideoTimeline;
  assert.match(copyProblem(full, 1, 1, 5) ?? "", /has 32 layers/);

  const r = copyLayerTo(withNew, 1, 1, [0, 3, 5, 6]);
  assert.deepEqual(r.copied, [5, 6]);
  assert.deepEqual(r.skipped, [{ scene: 0, why: "already has it" }, { scene: 3, why: "has another layer named “brand”" }]);
  const copy = r.timeline.scenes[5].layers![0] as unknown as Record<string, unknown>;
  assert.equal(copy.id, "brand");
  assert.equal(copy.text, "Corner Cup Coffee");
  assert.deepEqual(copy.keyframes, [{ at_ms: 0, scale: 1 }], "its animation comes along");
  // Fitted to a 1 s scene: keyframes after its end are dropped, a start past it moves in.
  const long = { ...withNew, scenes: withNew.scenes.map((s, i) => (i === 1 ? { ...s, layers: [{ ...(s.layers![1] as object), start_ms: 2000, end_ms: 3500, keyframes: [{ at_ms: 0 }, { at_ms: 3000 }] }] } : s)) } as VideoTimeline;
  const short = copyLayerTo(long, 1, 0, [6]).timeline.scenes[6].layers![0] as unknown as Record<string, unknown>;
  assert.equal(short.start_ms, 500);
  assert.equal(short.end_ms, undefined);
  assert.deepEqual(short.keyframes, [{ at_ms: 0 }]);
  assert.equal(copyLayerTo(withNew, 1, 1, [0]).timeline, withNew, "nothing copied: the same document");

  // Through the reducer: one undo step.
  let s = { timeline: withNew, selection: { kind: "layer", sceneIndex: 1, index: 1 }, history: [], future: [], merge: null } as never;
  s = reducer(s, { type: "copyLayerTo", sceneIndex: 1, index: 1, targets: [5, 6] });
  assert.equal((s as { timeline: VideoTimeline }).timeline.scenes[5].layers!.length, 1);
  s = reducer(s, { type: "undo" });
  assert.deepEqual((s as { timeline: VideoTimeline }).timeline, withNew);
});
