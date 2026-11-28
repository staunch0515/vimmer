// Components in the editor (editor/src/components.ts): the same derivation as vimmer-dsl (one
// fixture for both), and edits written back to their source in the chosen scope.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import "./support/tsx.mjs";
import type { VideoTimeline } from "../src/types/timeline.ts";

const c = await import("../editor/src/components.ts");
const fixture = JSON.parse(readFileSync(new URL("../../fixtures/components/basic.json", import.meta.url), "utf8")) as { input: VideoTimeline; expected: VideoTimeline };

const norm = (v: unknown) => JSON.parse(JSON.stringify(v));
/** Each scene's layers by id (making something shared moves it after the scene's own layers). */
const byId = (t: VideoTimeline) => norm(t.scenes.map((s) => [...(s.layers ?? [])].sort((a, b) => a.id.localeCompare(b.id))));
const layer = (t: VideoTimeline, scene: string, id: string) => t.scenes.find((s) => s.id === scene)!.layers!.find((l) => l.id === id) as unknown as Record<string, unknown>;
const patchLayer = (t: VideoTimeline, scene: string, id: string, patch: Record<string, unknown>): VideoTimeline => ({
  ...t,
  scenes: t.scenes.map((s) => (s.id === scene ? { ...s, layers: s.layers!.map((l) => (l.id === id ? ({ ...l, ...patch } as typeof l) : l)) } : s)),
});

const positions = JSON.parse(readFileSync(new URL("../../fixtures/components/positions.json", import.meta.url), "utf8")) as { input: VideoTimeline; expected: VideoTimeline };

test("numbering, a repeated row and bound counts derive as in the renderer, and edits keep them", () => {
  const t = c.materialize(positions.input);
  assert.deepEqual(norm(t), positions.expected);
  assert.deepEqual(norm(c.materialize(positions.expected)), positions.expected);
  // A fourth point: every row gets a fourth segment, the numbers and the count follow.
  const four = c.newInstance(t, "point", 3)!.timeline;
  assert.equal(four.scenes[4].id, "point-4");
  assert.equal(layer(four, "p1", "num").text, "01 / 04");
  assert.equal(layer(four, "p2", "seg-4").fill, "#cccccc");
  assert.equal(layer(four, "point-4", "seg-4").fill, "#ff0000");
  assert.equal(layer(four, "intro", "count").to, 4);
  assert.equal(layer(four, "intro", "kicker").text, "4 things to know");
  // An edit of a segment goes to the repeated layer (all of them); its place in the row stays derived.
  const taller = c.settle(t, patchLayer(t, "p1", "seg-2", { height: 0.01, x: 0.5 }), "definition");
  assert.deepEqual([layer(taller, "p3", "seg-1").height, layer(taller, "p1", "seg-2").x], [0.01, 0.38]);
  // Typing over a number from its place is not kept; typing over a bound count unbinds it.
  const typed = c.settle(t, patchLayer(t, "p1", "num", { text: "07 / 03" }), "definition");
  assert.equal(layer(typed, "p1", "num").text, "01 / 03");
  assert.deepEqual(typed.scenes[1].values, { title: "First" });
  const own = c.settle(t, patchLayer(t, "intro", "kicker", { text: "Some things" }), "definition");
  assert.equal(layer(own, "intro", "kicker").text, "Some things");
  assert.equal(own.components!.bound!.length, 1);
  // Binding from the editor, and where a layer comes from.
  const rebound = c.bindCount(own, 0, 1, "point")!;
  assert.equal(layer(rebound, "intro", "kicker").text, "3 Some things", "no number in it: the count goes before");
  assert.deepEqual(c.provenance(t, 0, 0), { kind: "own", counted: ["to"] });
  const seg = c.provenance(t, 2, 1) as { kind: string; layer: string; repeated: boolean };
  assert.deepEqual([seg.kind, seg.layer, seg.repeated], ["master", "seg", true]);
  assert.deepEqual((c.provenance(t, 2, 3) as { numbered: string[] }).numbered, ["text"]);
  // The bar across the whole video: with a fifth scene every share is a fifth.
  const xs = (tl: VideoTimeline, scene: string) => (layer(tl, scene, "bar").keyframes as { x: number }[]).map((k) => k.x);
  assert.deepEqual([xs(t, "intro"), xs(t, "p3")], [[-100, -75], [-25, 0]]);
  assert.deepEqual([xs(four, "intro"), xs(four, "p3"), xs(four, "point-4")], [[-100, -80], [-40, -20], [-20, 0]]);
  // Its place is derived (an edit of the keyframes is not kept); anything else is.
  const kf = (layer(t, "p1", "bar").keyframes as object[]).map((k) => ({ ...k, x: 3 }));
  const moved = c.settle(t, patchLayer(t, "p1", "bar", { keyframes: kf, height: 0.02 }), "definition");
  assert.deepEqual([xs(moved, "p1"), layer(moved, "p2", "bar").height], [[-75, -50], 0.02]);
  const bar = c.provenance(t, 1, t.scenes[1].layers!.findIndex((l) => l.id === "bar")) as { kind: string; along: string[] };
  assert.deepEqual([bar.kind, bar.along], ["shared", ["keyframes"]]);
});

test("the editor derives exactly what the renderer derives", () => {
  assert.deepEqual(norm(c.materialize(fixture.input)), fixture.expected);
  assert.deepEqual(norm(c.materialize(fixture.expected)), fixture.expected, "deriving again changes nothing");
  const plain = { fps: 30, resolution: { width: 1920, height: 1080 }, scenes: [], subtitles: [] } as unknown as VideoTimeline;
  assert.equal(c.materialize(plain), plain, "a timeline without components is the same object");
});

test("a shared layer edit goes to the definition, or to this scene only", () => {
  const t = c.materialize(fixture.input);
  // Every scene.
  const all = c.settle(t, patchLayer(t, "c1", "brand", { text: "Corner Cup Coffee", color: "#111111" }), "definition");
  assert.deepEqual(["intro", "c1", "c2"].map((s) => layer(all, s, "brand").text), ["Corner Cup Coffee", "Corner Cup Coffee", "Corner Cup Coffee"]);
  assert.equal(layer(all, "intro", "brand").color, "#ffffff", "the intro keeps its own color");
  assert.equal(all.components!.layers![0].color, "#111111");
  // This scene only.
  const one = c.settle(t, patchLayer(t, "c2", "brand", { y: 0.5 }), "scene");
  assert.deepEqual([layer(one, "c1", "brand").y, layer(one, "c2", "brand").y], [0.91, 0.5]);
  assert.deepEqual(one.components!.layers![0].per_scene!.c2, { y: 0.5 });
  // Setting it back to the definition's value removes the difference.
  const back = c.settle(one, patchLayer(one, "c2", "brand", { y: 0.91 }), "scene");
  assert.equal(back.components!.layers![0].per_scene!.c2, undefined);
  // Removing it from a scene hides it there.
  const gone = c.settle(t, { ...t, scenes: t.scenes.map((s) => (s.id === "c1" ? { ...s, layers: s.layers!.filter((l) => l.id !== "brand") } : s)) });
  assert.deepEqual(gone.components!.layers![0].show_in, { except: ["outro", "c1"] });
  assert.equal(layer(gone, "c1", "brand"), undefined);
});

test("an instance edit sets a value when the field holds a slot, else the master or the overrides", () => {
  const t = c.materialize(fixture.input);
  // The quote is "“[[quote]]”": typing inside the quotation marks sets the value.
  const typed = c.settle(t, patchLayer(t, "c1", "quote", { text: "“Best flat white in town.”" }), "definition");
  assert.equal(typed.scenes[1].values!.quote, "Best flat white in town.");
  assert.equal(layer(typed, "c1", "quote").text, "“Best flat white in town.”");
  assert.equal(layer(typed, "c2", "quote").text, "“They remember my order.”", "another instance keeps its own");
  // Layout, in the master: every instance follows.
  const big = c.settle(t, patchLayer(t, "c1", "name", { font_size: 0.05 }), "definition");
  assert.deepEqual([layer(big, "c1", "name").font_size, layer(big, "c2", "name").font_size], [0.05, 0.05]);
  // Layout, this scene only: an override.
  const own = c.settle(t, patchLayer(t, "c1", "name", { font_size: 0.05 }), "scene");
  assert.deepEqual([layer(own, "c1", "name").font_size, layer(own, "c2", "name").font_size], [0.05, 0.036]);
  assert.deepEqual(own.scenes[1].overrides, { layers: { name: { font_size: 0.05 } } });
  // A scene field: the length, here only; the narration text is the spoken-line slot.
  const longer = c.settle(t, { ...t, scenes: t.scenes.map((s) => (s.id === "c1" ? { ...s, duration_ms: 8000, narration: { voice: null, text: "New line." } } : s)) }, "scene");
  assert.equal(longer.scenes[1].duration_ms, 8000);
  assert.equal(longer.scenes[1].values!.narration, "New line.");
  assert.deepEqual(longer.scenes[1].overrides, { duration_ms: 8000 });
  // An extra layer stays the scene's own.
  const extra = { id: "note", kind: "text", x: 0, y: 0, width: 0.5, text: "Extra", font_size: 0.03 };
  const added = c.settle(t, { ...t, scenes: t.scenes.map((s) => (s.id === "c1" ? { ...s, layers: [...s.layers!, extra as never] } : s)) });
  assert.ok(layer(added, "c1", "note"));
});

test("making, using and undoing components keeps the picture", () => {
  const plainScenes = c.materialize(fixture.input).scenes.map((s) => {
    const { master: _m, values: _v, overrides: _o, ...rest } = s;
    return rest;
  });
  const plain = { ...fixture.input, components: undefined, scenes: plainScenes } as unknown as VideoTimeline;
  // A shared layer from the brand line of c1, with the intro's different one joining it.
  const shared = c.makeShared({ ...plain, scenes: plain.scenes }, 1, plain.scenes[1].layers!.findIndex((l) => l.id === "brand"), ["intro", "c2"])!;
  assert.ok(shared);
  const def = shared.components!.layers!.find((l) => l.id === "brand")!;
  assert.deepEqual(def.show_in, { only: ["intro", "c1", "c2"] });
  assert.ok(def.per_scene?.intro, "the intro's differences are kept");
  assert.deepEqual(byId(shared), byId(plain), "nothing on screen changes");
  // A master from c1, with c2 (same shape) as its second instance.
  const cand = c.slotCandidates(shared.scenes[1]);
  assert.deepEqual(c.sameShape(shared, 1), [], "c2 has no rating and an extra sticker");
  const chosen = cand.filter((x) => ["quote", "name", "photo"].includes(x.id));
  const mastered = c.makeMaster(shared, 1, "Customer review", chosen, [2])!;
  assert.deepEqual([mastered.scenes[1].master, mastered.scenes[2].master], ["customer-review", "customer-review"]);
  assert.deepEqual(byId(mastered), byId(shared), "nothing on screen changes");
  assert.equal(mastered.scenes[2].values!.name, "Tom K.");
  // A new instance takes the examples.
  const made = c.newInstance(mastered, "customer-review", 2)!;
  assert.equal(made.timeline.scenes[3].id, "customer-review-3", "numbered after the two there are");
  assert.equal(layer(made.timeline, "customer-review-3", "name").text, "Ana R.");
  // Detaching keeps what it shows.
  const loose = c.detachInstance(mastered, 1);
  assert.equal(loose.scenes[1].master, undefined);
  assert.deepEqual(norm(loose.scenes[1].layers), norm(mastered.scenes[1].layers));
  // Renaming a scene follows into show_in and per_scene.
  const renamed = c.renameInComponents(shared.components, "intro", "opening")!;
  assert.deepEqual(renamed.layers!.find((l) => l.id === "brand")!.show_in, { only: ["opening", "c1", "c2"] });
  assert.ok(renamed.layers!.find((l) => l.id === "brand")!.per_scene!.opening);
});

test("slot values are checked like the renderer checks them", () => {
  const slot = { id: "n", label: "N", kind: "number" as const, example: 1, min: 0, max: 10 };
  assert.equal(c.slotValueProblem(slot, "7"), null);
  assert.equal(c.slotValueProblem(slot, "x"), "N: must be a number");
  assert.equal(c.slotValueProblem({ ...slot, kind: "text", max: 3 }, "abcd"), "N: is 4 characters; at most 3 fit");
  assert.deepEqual(c.fill({ a: "[[n]] of [[m]]", b: "[[n]]" }, { n: 3 }), { a: "3 of [[m]]", b: 3 });
});

test("the editor state derives after every edit and keeps the selection on the layer", async () => {
  const { reducer } = await import("../editor/src/state.ts");
  const { renameScene } = await import("../editor/src/sceneOps.ts");
  const { forEachMediaRef } = await import("../editor/src/mediaRefs.ts");
  let s = reducer({ timeline: fixture.input, selection: { kind: "none" }, history: [], future: [], merge: null } as never, { type: "load", timeline: fixture.input });
  assert.deepEqual(norm(s.timeline), fixture.expected, "opening derives");
  // A new layer goes before the shared ones (they are put back last): the selection follows it,
  // and its id is not a shared layer's, even one this scene leaves out.
  const outro = s.timeline.scenes.findIndex((x) => x.id === "outro");
  s = reducer(s, { type: "addLayer", sceneIndex: 1, kind: "text" });
  const sel = s.selection as { kind: string; index: number };
  assert.equal(sel.kind, "layer");
  assert.equal(s.timeline.scenes[1].layers![sel.index].kind, "text");
  assert.ok(!c.sharedIds(s.timeline).has(s.timeline.scenes[1].layers![sel.index].id));
  const shared = { ...fixture.input, components: { ...fixture.input.components, layers: [...fixture.input.components!.layers!, { id: "text", kind: "text", x: 0, y: 0, width: 1, text: "Tag", font_size: 0.03, show_in: { only: ["intro"] } }] } } as VideoTimeline;
  let t2 = reducer(s, { type: "load", timeline: shared });
  t2 = reducer(t2, { type: "addLayer", sceneIndex: outro, kind: "text" });
  assert.equal(t2.timeline.scenes[outro].layers![0].id, "text-2", "the shared id is taken");
  // An operation's result is taken as it is (one undo step).
  const op = c.resetInstance(s.timeline, 2);
  s = reducer(s, { type: "componentOp", timeline: op });
  assert.equal(s.timeline.scenes[2].overrides, undefined);
  s = reducer(s, { type: "undo" });
  assert.ok(s.timeline.scenes[2].overrides);
  // Renaming a scene renames it where shared layers name it.
  const r = renameScene(s.timeline, 0, "opening");
  assert.ok(r && r.ok);
  if (r && r.ok) assert.ok(r.timeline.components!.layers![0].per_scene!.opening && !r.timeline.components!.layers![0].per_scene!.intro);
  // Media references: an instance's picture values and the masters' examples count.
  const refs: string[] = [];
  forEachMediaRef(fixture.input, (ref, site) => refs.push(`${site.user}:${ref}`));
  assert.ok(refs.includes("c1:assets/customer-1.jpg"), refs.join(", "));
  assert.ok(refs.some((x) => x.startsWith("Scene master “customer”")), refs.join(", "));
});

const nested = JSON.parse(readFileSync(new URL("../../fixtures/components/nested.json", import.meta.url), "utf8")) as { input: VideoTimeline; expected: VideoTimeline };

test("masters based on masters derive as in the renderer; an edit goes to the master the scene is made from", () => {
  const t = c.materialize(nested.input);
  assert.deepEqual(norm(t), nested.expected);
  assert.deepEqual(norm(c.materialize(nested.expected)), nested.expected);
  const raw = (tl: VideoTimeline, id: string) => tl.components!.scenes!.find((m) => m.id === id)!.scene as Record<string, any>;
  // Its slots: the base's it leaves open, then its own (one may relabel a base slot).
  assert.deepEqual(c.masterOf(t, "card-photo")!.slots.map((s) => s.id), ["body", "narration", "headline", "photo"]);
  assert.equal(c.masterOf(t, "card-photo-dark")!.slots.find((s) => s.id === "headline")!.label, "Big headline");
  assert.deepEqual(c.masterLine(t, "card-photo-dark"), ["card", "card-photo", "card-photo-dark"]);
  // A layout edit in a variant's scene: the variant's overrides; its own variants follow, the base does not.
  const moved = c.settle(t, patchLayer(t, "c2", "title", { x: 0.2 }), "definition");
  assert.deepEqual(raw(moved, "card-photo").overrides.layers.title, { y: 0.6, x: 0.2 });
  assert.deepEqual([layer(moved, "c1", "title").x, layer(moved, "c4", "title").x], [0.1, 0.2]);
  // In the base's scene: the base; every variant follows unless it says otherwise.
  const fill = c.settle(t, patchLayer(t, "c1", "bg", { fill: "#333333" }), "definition");
  assert.equal((raw(fill, "card").layers as { id: string; fill: string }[])[0].fill, "#333333");
  assert.deepEqual(["c2", "c3", "c4"].map((s) => layer(fill, s, "bg").fill), ["#333333", "#eeeeee", "#000000"]);
  // Text inside a passed-on slot sets the instance's value; a variant's own layer is edited where it is.
  const typed = c.settle(t, patchLayer(t, "c2", "title", { text: "« Deux »" }), "definition");
  assert.equal(typed.scenes[2].values!.headline, "Deux");
  const photo = c.settle(t, patchLayer(t, "c2", "photo", { height: 0.3 }), "definition");
  assert.equal((raw(photo, "card-photo").layers as { height: number }[])[0].height, 0.3);
  assert.equal(layer(photo, "c4", "photo").height, 0.3);
  // Removing a base layer in a variant's scene, master scope: the variant leaves it out.
  const noBody = c.settle(t, { ...t, scenes: t.scenes.map((s) => (s.id === "c2" ? { ...s, layers: s.layers!.filter((l) => l.id !== "body") } : s)) }, "definition");
  assert.equal(raw(noBody, "card-photo").overrides.layers.body, null);
  assert.deepEqual([layer(noBody, "c1", "body") !== undefined, layer(noBody, "c4", "body")], [true, undefined]);
  // Numbered as one family: a new card-photo scene is the fifth of five.
  const five = c.newInstance(t, "card-photo", 2)!.timeline;
  assert.deepEqual(["c1", "card-photo-2"].map((s) => layer(five, s, "num").text), ["1 / 5", "3 / 5"]);
  assert.equal(layer(five, "intro", "kicker").text, "3 with photos");
  const p = c.provenance(t, 4, t.scenes[4].layers!.findIndex((l) => l.id === "title")) as { kind: string; line: string[] };
  assert.deepEqual([p.kind, p.line], ["master", ["card", "card-photo"]]);
});

test("a shared layer by master: shown in and changed for every scene of a master and its variants", () => {
  const t = c.materialize(nested.input);
  // "card-photo" scenes: the master's difference; its variant's scene follows, others do not.
  const up = c.settle(t, patchLayer(t, "c2", "brand", { y: 0.07 }), "master");
  assert.deepEqual(up.components!.layers![0].per_scene!["@card-photo"], { y: 0.07 });
  assert.deepEqual(["c1", "c2", "c4"].map((s) => layer(up, s, "brand").y), [0.9, 0.07, 0.07]);
  // Back to what every scene shows: the difference goes.
  const back = c.settle(up, patchLayer(up, "c2", "brand", { y: 0.9 }), "master");
  assert.equal(back.components!.layers![0].per_scene!["@card-photo"], undefined);
  const p = c.provenance(t, 2, t.scenes[2].layers!.findIndex((l) => l.id === "brand")) as { forMaster: { master: string; fields: string[] } };
  assert.deepEqual(p.forMaster, { master: "card-photo", fields: ["y"] });
  // Shown in every scene of a master (new ones too) and one more scene.
  const shown = c.setSharedScenes(t, "brand", ["intro"], ["card-photo"]);
  assert.deepEqual(shown.components!.layers![0].show_in, { only: ["@card-photo", "intro"] });
  assert.deepEqual(c.sharedScenes(shown, "brand").map((i) => shown.scenes[i].id), ["intro", "c2", "c4"]);
  const more = c.newInstance(shown, "card-photo-dark", 4)!.timeline;
  assert.ok(layer(more, "card-photo-dark-2", "brand"));
  // Taken out of one scene named through its master: the scenes it shows in are listed.
  const gone = c.settle(shown, { ...shown, scenes: shown.scenes.map((s) => (s.id === "c2" ? { ...s, layers: s.layers!.filter((l) => l.id !== "brand") } : s)) });
  assert.deepEqual(gone.components!.layers![0].show_in, { only: ["intro", "c4"] });
});

test("a variant from a scene, and a base master removed, change nothing on screen", () => {
  const t = c.materialize(nested.input);
  const tweaked = c.settle(t, patchLayer(t, "c1", "title", { font_size: 0.07 }), "scene");
  const v = c.makeVariant(tweaked, 1, "Big card")!;
  const def = v.components!.scenes!.find((m) => m.id === "big-card")!;
  assert.deepEqual(def.scene, { master: "card", overrides: { layers: { title: { font_size: 0.07 } } } });
  assert.deepEqual([v.scenes[1].master, v.scenes[1].overrides], ["big-card", undefined]);
  assert.deepEqual(byId(v), byId(tweaked));
  assert.equal(c.makeVariant(t, 0, "x"), null, "not an instance");
  // The base removed: its variants keep their layout and all their slots (each is numbered on
  // its own now); a count of it stays the number it showed.
  const solo = c.materialize(c.deleteMaster(t, "card"));
  assert.deepEqual(c.masterOf(solo, "card-photo")!.slots.map((s) => s.id), ["body", "narration", "headline", "photo"]);
  assert.equal((solo.components!.scenes!.find((m) => m.id === "card-photo")!.scene as Record<string, unknown>).master, undefined);
  const look = (tl: VideoTimeline) => norm(tl.scenes.map((s) => (s.layers ?? []).filter((l) => !/^(seg-\d+|num)$/.test(l.id))));
  assert.deepEqual(look(solo), look(t));
  assert.equal(layer(solo, "intro", "count").to, 4);
  assert.deepEqual(solo.components!.bound!.map((b) => b.layer), ["kicker"]);
});
