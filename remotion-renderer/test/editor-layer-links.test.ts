// Same-named layers edited together (editor/src/layerLinks.ts, the `patchLayers` action in state.ts).
import assert from "node:assert/strict";
import { test } from "node:test";
import "./support/tsx.mjs";
import type { Scene, VideoTimeline } from "../src/types/timeline.ts";

const { twinsOf, splitTwins, linkTargets, linkChoice, setLinked, resetLinks, linkAction } = await import("../editor/src/layerLinks.ts");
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

test("twins are the layers of other scenes with the same id and kind, split into copies and the rest", () => {
  const t = tl();
  assert.deepEqual(twinsOf(t, 0, 0), [{ sceneIndex: 1, index: 1 }, { sceneIndex: 2, index: 0 }, { sceneIndex: 4, index: 0 }]);
  assert.deepEqual(twinsOf(t, 3, 0), [], "the shape named brand has no twin");
  assert.deepEqual(twinsOf(t, 9, 0), []);
  assert.deepEqual(splitTwins(t, 0, 0), { copies: [{ sceneIndex: 1, index: 1 }, { sceneIndex: 2, index: 0 }], others: [{ sceneIndex: 4, index: 0 }] }, "keyframes do not count");
  assert.deepEqual(splitTwins(t, 4, 0), { copies: [], others: [{ sceneIndex: 0, index: 0 }, { sceneIndex: 1, index: 1 }, { sceneIndex: 2, index: 0 }] });
  assert.deepEqual(splitTwins(t, 0, 1), { copies: [], others: [{ sceneIndex: 1, index: 0 }] }, "the backgrounds differ in color");
});

test("by default an edit goes to the copies, not to the layers that differ; the user's choice wins", () => {
  resetLinks();
  const t = tl();
  assert.deepEqual(linkChoice({ id: "brand", kind: "text" }), { copies: true, others: false });
  assert.deepEqual(linkTargets(t, 0, 0), [{ sceneIndex: 1, index: 1 }, { sceneIndex: 2, index: 0 }]);
  assert.deepEqual(linkTargets(t, 4, 0), [], "the big one has no copy");
  assert.deepEqual(linkTargets(t, 0, 1), [], "differing backgrounds are not linked by default");
  setLinked({ id: "brand", kind: "text" }, "others", true);
  assert.deepEqual(linkTargets(t, 0, 0), [{ sceneIndex: 1, index: 1 }, { sceneIndex: 2, index: 0 }, { sceneIndex: 4, index: 0 }], "in scene order");
  assert.deepEqual(linkTargets(t, 4, 0).length, 3, "the choice is per layer name, from any scene");
  setLinked({ id: "brand", kind: "text" }, "copies", false);
  assert.deepEqual(linkTargets(t, 0, 0), [{ sceneIndex: 4, index: 0 }]);
  resetLinks();
  assert.deepEqual(linkTargets(t, 0, 0).length, 2);
});

test("a linked edit changes every copy in one undo step, never their keyframes", () => {
  resetLinks();
  const t = tl();
  const action = linkAction(t, { type: "patchLayer", sceneIndex: 1, index: 1, patch: { text: "Corner Cup", keyframes: undefined } });
  assert.equal(action.type, "patchLayers");
  let s = { timeline: t, selection: { kind: "layer", sceneIndex: 1, index: 1 }, history: [], future: [], merge: null } as never;
  s = reducer(s, action);
  const after = (s as { timeline: VideoTimeline }).timeline;
  const brandOf = (si: number) => after.scenes[si].layers!.find((l) => l.id === "brand") as unknown as Record<string, unknown>;
  assert.deepEqual([0, 1, 2].map((i) => brandOf(i).text), ["Corner Cup", "Corner Cup", "Corner Cup"]);
  assert.equal(brandOf(1).keyframes, undefined, "the edited layer gets the whole patch");
  assert.deepEqual(brandOf(2).keyframes, [{ at_ms: 0, scale: 2 }], "a copy keeps its own animation");
  assert.equal((brandOf(3) as { kind: string }).kind, "shape", "another kind is untouched");
  assert.equal(brandOf(4).text, "Corner Cup Coffee", "a layer that differs is left alone by default");
  assert.deepEqual((s as { selection: unknown }).selection, { kind: "layer", sceneIndex: 1, index: 1 }, "the selection stays");
  s = reducer(s, { type: "undo" });
  assert.deepEqual((s as { timeline: VideoTimeline }).timeline, t, "one undo puts all of them back");
});

test("unlinked, keyframes-only and other edits pass through; typing keeps coalescing", () => {
  resetLinks();
  const t = tl();
  const one = { type: "patchLayer", sceneIndex: 0, index: 1, patch: { fill: "#333" } } as const;
  assert.equal(linkAction(t, one), one, "the backgrounds differ: not linked by default");
  const kfOnly = { type: "patchLayer", sceneIndex: 0, index: 0, patch: { keyframes: undefined } } as const;
  assert.equal(linkAction(t, kfOnly), kfOnly, "clearing an animation stays in its scene");
  const sel = { type: "select", selection: { kind: "none" } } as const;
  assert.equal(linkAction(t, sel), sel);
  const typed = linkAction(t, { type: "coalesce", key: "brand-text", at: 1, action: { type: "patchLayer", sceneIndex: 0, index: 0, patch: { text: "C" } } });
  assert.equal(typed.type, "coalesce");
  assert.equal((typed as { action: { type: string } }).action.type, "patchLayers");
  setLinked({ id: "brand", kind: "text" }, "copies", false);
  const off = { type: "patchLayer", sceneIndex: 0, index: 0, patch: { text: "C" } } as const;
  assert.equal(linkAction(t, off), off, "switched off");
  resetLinks();
});
