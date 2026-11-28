// The scene inspector's Layers tab (editor/src/layerList.ts): what a row shows, searching and
// filtering a long list, and which sub-tab a selection opens.
import assert from "node:assert/strict";
import { test } from "node:test";
import "./support/tsx.mjs";
import type { Layer } from "../src/types/timeline.ts";

const { kindLabel, layerPreview, layerTime, layerRows, kindsIn, subTabFor, LIST_TOOLS_FROM } = await import("../editor/src/layerList.ts");

const L = (p: Record<string, unknown>): Layer => ({ x: 0, y: 0, width: 0.5, ...p }) as unknown as Layer;
const layers: Layer[] = [
  L({ id: "bg", kind: "shape", z: -10, height: 1 }),
  L({ id: "photo", kind: "image", src: "assets/scene-library/x/photo.jpg", z: -1, height: 0.5 }),
  L({ id: "title", kind: "text", text: "  Made by\nhand  " }),
  L({ id: "name", kind: "lower_third", title: "Maya", subtitle: "Host", start_ms: 1200, end_ms: 4000 }),
  L({ id: "stat", kind: "counter", to: 86, suffix: "%", start_ms: 500 }),
  L({ id: "chart", kind: "bar_chart", bars: [{ label: "Spring", value: 1 }, { label: "Summer", value: 2 }] }),
  L({ id: "ring", kind: "progress_ring", value: 0.86 }),
  L({ id: "clip", kind: "video", src: "assets/clips/a.mp4", z: 2 }),
];

test("a row says what the layer is, shows and when", () => {
  assert.equal(kindLabel("lower_third"), "Name bar");
  assert.equal(kindLabel("something_new"), "something new", "an unknown kind is still readable");
  assert.deepEqual(layers.map(layerPreview), ["", "photo.jpg", "Made by hand", "Maya · Host", "86%", "Spring, Summer", "86 %", "a.mp4"]);
  assert.equal(layerTime(layers[2], 5000), "whole scene");
  assert.equal(layerTime(layers[3], 5000), "1.2–4.0 s");
  assert.equal(layerTime(layers[4], 5000), "0.5–5.0 s");
  assert.equal(layerTime(L({ id: "late", kind: "text", start_ms: 9000 }), 5000), "5.0–5.0 s", "clamped to the scene");
});

const shown = (rows: ReturnType<typeof layerRows>) => rows.map((r) => (r.kind === "sceneText" ? `|${r.text}|` : layers[r.index].id));

test("the list is in stacking order, top first, with the scene's own text where it is drawn", () => {
  // Above the scene text (z >= 0), top first: the highest z, then later in the list first.
  assert.deepEqual(shown(layerRows(layers, "", "", "  Grind just\n before  you brew ")), ["clip", "ring", "chart", "stat", "name", "title", "|Grind just before you brew|", "photo", "bg"]);
  // A scene without text of its own (every word is a text layer) has no such row: nothing is drawn there.
  assert.deepEqual(shown(layerRows(layers)), ["clip", "ring", "chart", "stat", "name", "title", "photo", "bg"]);
  assert.deepEqual(shown(layerRows(layers, "", "", "   ")), shown(layerRows(layers)), "blank text is no text");
  // A search or a filter lists layers only.
  assert.deepEqual(shown(layerRows(layers, "photo", "", "Some text")), ["photo"]);
});

test("search and the kind filter narrow a long list", () => {
  const ids = (q: string, k: Parameters<typeof layerRows>[2] = "") => shown(layerRows(layers, q, k));
  assert.deepEqual(ids("maya"), ["name"], "by what it shows");
  assert.deepEqual(ids("PHOTO"), ["photo"], "case does not matter");
  assert.deepEqual(ids("name bar"), ["name"], "by the kind's label");
  assert.deepEqual(ids("", "text"), ["title"]);
  assert.deepEqual(ids("s", "counter"), ["stat"], "both at once");
  assert.deepEqual(ids("nothing like it"), []);
  assert.deepEqual(ids("   "), ids(""), "blank search is no search");
  assert.deepEqual(kindsIn(layers, ["text", "shape", "image", "icon", "video"]), ["text", "shape", "image", "video"]);
  assert.ok(LIST_TOOLS_FROM > 3 && LIST_TOOLS_FROM <= 10);
});

test("selecting a layer opens the Layers tab; a picture keyframe opens Scene", () => {
  assert.equal(subTabFor({ kind: "layer", sceneIndex: 0, index: 2 }, "scene"), "layers");
  assert.equal(subTabFor({ kind: "keyframe", sceneIndex: 0, index: 1 } as never, "layers"), "scene");
  assert.equal(subTabFor({ kind: "scene", index: 0 }, "layers"), "layers", "a scene click keeps the tab");
  assert.equal(subTabFor({ kind: "scene", index: 0 }, "scene"), "scene");
});
