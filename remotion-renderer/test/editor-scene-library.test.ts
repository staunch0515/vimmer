// The scene library behind "+ Scene": the picker's pure parts (studio/sceneLibrary.ts), inserting a
// filled scene (sceneOps.ts insertLibraryScene: id, position, one undo step), and the mocked shell's
// list of the shipped scene templates.
import assert from "node:assert/strict";
import { existsSync, readdirSync } from "node:fs";
import { test } from "node:test";
import "./support/tsx.mjs";
import type { Scene, VideoTimeline } from "../src/types/timeline.ts";
import type { SceneFit, SceneTemplateInfo, TemplateSlot } from "../editor/src/studio/types.ts";

const lib = await import("../editor/src/studio/sceneLibrary.ts");
const { insertLibraryScene, insertScene } = await import("../editor/src/sceneOps.ts");
const { reducer } = await import("../editor/src/state.ts");
const { typedValues } = await import("../editor/src/studio/templateForm.ts");

const variant = { durationMs: 5000, thumb: null, preview: null };
const tpl = (id: string, category: string, formats: ("landscape" | "portrait")[], name = id): SceneTemplateInfo => ({
  id,
  name,
  summary: "s",
  description: "d",
  category,
  look: "dark",
  slots: [],
  formats: Object.fromEntries(formats.map((f) => [f, variant])),
});

const scene = (id: string, extra: Partial<Scene> = {}): Scene => ({ id, duration_ms: 3000, text: id, highlights: [], image: null, motion: "static", audio: null, ...extra }) as Scene;
const timeline = (ids: string[], height = 1080, width = 1920): VideoTimeline =>
  ({ fps: 30, resolution: { width, height }, subtitles: [], scenes: ids.map((i) => scene(i)) }) as unknown as VideoTimeline;

test("only scenes with a version for the video's format are offered, by category then name", () => {
  const list = [tpl("zeta", "Endings", ["landscape", "portrait"]), tpl("wide", "Text", ["landscape"]), tpl("tall", "Text", ["portrait"]), tpl("odd", "Mine", ["portrait"]), tpl("alpha", "Titles", ["portrait"])];
  assert.deepEqual(lib.scenesFor(list, "landscape").map((t) => t.id), ["wide", "zeta"]);
  assert.deepEqual(lib.scenesFor(list, "portrait").map((t) => t.id), ["alpha", "tall", "zeta", "odd"], "a new category goes last");
  assert.deepEqual(lib.categoriesOf(lib.scenesFor(list, "portrait")), ["Titles", "Text", "Endings", "Mine"]);
  assert.deepEqual(lib.inCategory(list, "Text").map((t) => t.id), ["wide", "tall"]);
  assert.equal(lib.inCategory(list, "All").length, 5);
  assert.equal(lib.formatOf({ resolution: { width: 1080, height: 1920 } }), "portrait");
  assert.equal(lib.formatOf({ resolution: { width: 1920, height: 1080 } }), "landscape");
});

test("a card says how long the scene is and what there is to fill", () => {
  assert.equal(lib.secondsLabel(5000), "5 s");
  assert.equal(lib.secondsLabel(5500), "5.5 s");
  assert.equal(lib.secondsLabel(12400), "12 s");
  const slots: TemplateSlot[] = [
    { id: "title", label: "Title", kind: "text", example: "Hi" },
    { id: "n", label: "N", kind: "number", example: 3 },
    { id: "photo", label: "Photo", kind: "image", example: "assets/scene-library/x/p.jpg" },
    { id: "accent_color", label: "Accent", kind: "color", example: "#ff0000" },
    { id: "narration", label: "Spoken line", kind: "text", example: "", required: false, spoken: true },
  ];
  assert.equal(lib.sceneFillSummary(slots), "2 texts, 1 picture · optional narration");
});

test("the form shows the accent the scene will take and that narration is optional; blank fields keep the example", () => {
  const fit: SceneFit = { bg: "#f4efe6", bgFrom: "intro", ink: null, soft: null, accent: "#d9381e", accentFrom: "video" };
  const accent: TemplateSlot = { id: "accent_color", label: "Accent", kind: "color", example: "#6366f1" };
  const voice: TemplateSlot = { id: "narration", label: "Spoken line", kind: "text", example: "", required: false, spoken: true };
  const title: TemplateSlot = { id: "title", label: "Title", kind: "text", example: "Hello", max: 10 };
  assert.equal(lib.scenePlaceholder(accent, fit), "#d9381e");
  assert.equal(lib.scenePlaceholder(accent, { ...fit, accent: null, accentFrom: null }), "#6366f1");
  assert.equal(lib.scenePlaceholder(voice, fit), "No narration (optional)");
  assert.equal(lib.scenePlaceholder(title, fit), "Hello");
  // The same form rules as the template dialog: blank fields are not sent, so they keep the example
  // (and a blank accent takes the video's, in the shell).
  assert.deepEqual(typedValues([title, accent, voice], { title: " ", accent_color: "", narration: "" }), { narration: "" });
  assert.equal(lib.fitNote(fit, "dark"), "Matches your video: a light background like the background of “intro” and the accent #d9381e your video already uses.");
  assert.equal(lib.fitNote({ ...fit, bg: null, bgFrom: null, accent: null, accentFrom: null }, "light"), "Matches your video: a light background like its own look (nothing in the video to match).");
  assert.equal(lib.fitNote({ ...fit, bg: "#09090b", bgFrom: "frame", accentFrom: "brand", accent: "#ff6b35" }, "light"), "Matches your video: a dark background like the video's background and the accent #ff6b35 from your brand.");
  assert.equal(lib.isDark("#100e0c"), true);
  assert.equal(lib.isDark("#f4efe6"), false);
});

test("a picture field offers the scene's sample, then the project's pictures by id", () => {
  const choices = lib.imageChoices([
    { path: "assets/a.jpg", id: "a1", kind: "image", name: "a.jpg" },
    { path: "assets/b.mp4", id: "b1", kind: "video", name: "b.mp4" },
    { path: "assets/c.png", id: null, kind: "image", name: "c.png" },
  ]);
  assert.deepEqual(choices, [
    { value: "", label: "The scene's sample picture" },
    { value: "asset:a1", label: "a.jpg" },
    { value: "assets/c.png", label: "c.png" },
  ]);
});

test("a library scene goes after the chosen scene with a free id, selected, as one undo step", () => {
  const t = timeline(["intro", "quote", "end"]);
  const made = scene("quote", { transition_in: { kind: "fade", duration_ms: 500 } } as Partial<Scene>);
  const r = insertLibraryScene(t, made, 0);
  assert.ok(r.ok);
  assert.deepEqual(r.timeline.scenes.map((s) => s.id), ["intro", "quote-2", "quote", "end"], "the id is made free again");
  assert.deepEqual(r.selection, { kind: "scene", index: 1 });
  assert.ok(r.timeline.scenes[1].transition_in, "keeps its transition after another scene");
  // First in the video: the transition goes. At the end: after the last.
  const first = insertLibraryScene(t, made, -1);
  assert.ok(first.ok && first.timeline.scenes[0].id === "quote-2" && !first.timeline.scenes[0].transition_in);
  const last = insertLibraryScene(t, scene("wrap-up"), 2);
  assert.ok(last.ok && last.timeline.scenes[3].id === "wrap-up" && last.selection.kind === "scene" && last.selection.index === 3);
  assert.equal(insertLibraryScene(t, null as unknown as Scene, 0).ok, false);
  // One undo step: committed, then undone back to the three scenes.
  const start = { timeline: t, selection: { kind: "none" } as const, history: [], future: [] };
  let state = reducer(start, { type: "commitTimeline", timeline: r.timeline, selection: r.selection });
  assert.equal(state.timeline.scenes.length, 4);
  state = reducer(state, { type: "undo" });
  assert.deepEqual(state.timeline.scenes.map((s) => s.id), ["intro", "quote", "end"]);
  // "Blank scene" is the old "+ Scene".
  const blank = insertScene(t, 0);
  assert.ok(blank.ok && blank.timeline.scenes[1].text === "New scene");
});

test("the mocked shell lists every shipped scene template, and its fill follows the shell's rules", async () => {
  const dir = new URL("../../scene-templates/", import.meta.url);
  const shipped = readdirSync(dir).filter((d) => !d.startsWith(".") && existsSync(new URL(`${d}/scene-template.json`, dir)));
  const { fakeSceneTemplates, fakeFillScene, fakeFit } = await import("../editor/src/studio/fakeScenes.ts");
  assert.deepEqual(fakeSceneTemplates.map((t) => t.id).sort(), shipped.sort(), "run scripts/templates/write_scene_templates.py");
  assert.ok(shipped.length >= 18);
  for (const t of fakeSceneTemplates) {
    assert.ok(Object.keys(t.formats).length >= 1, t.id);
    assert.ok(t.slots.some((s) => s.spoken && s.required === false), `${t.id}: optional narration`);
  }
  const video = timeline(["intro", "chapter"]);
  (video.scenes[0] as unknown as { layers: unknown[] }).layers = [
    { id: "bg", kind: "shape", x: 0, y: 0, width: 1, height: 1, fill: "#f4efe6", z: -10 },
    { id: "rule", kind: "shape", shape: "line", x: 0.1, y: 0.5, width: 0.2, height: 0, stroke: "#d9381e" },
  ];
  assert.deepEqual(fakeFit(video, 0), { bg: "#f4efe6", bgFrom: "intro", ink: null, soft: null, accent: "#d9381e", accentFrom: "video" });
  const filled = fakeFillScene(JSON.stringify(video), "chapter", { title: "Part two" }, 0);
  assert.equal(filled.scene.id, "chapter-2");
  assert.equal(filled.look, "light");
  assert.ok(!JSON.stringify(filled.scene).includes("{{"));
  assert.ok(!("narration" in filled.scene), "no spoken line: no narration");
  assert.throws(() => fakeFillScene(JSON.stringify(timeline(["a"], 1920, 1080)), "feature-left", {}, 0), /no portrait version/);
});

test("a library scene inserted as a master: the same scene, and more like it from This project", async () => {
  const { fakeSceneTemplates, fakeFillScene } = await import("../editor/src/studio/fakeScenes.ts");
  const c = await import("../editor/src/components.ts");
  const strip = (s: Record<string, unknown>) => {
    const { master: _m, values: _v, overrides: _o, ...rest } = s;
    return JSON.parse(JSON.stringify(rest));
  };
  for (const t of fakeSceneTemplates) {
    for (const format of ["landscape", "portrait"] as const) {
      if (!t.formats[format]) continue;
      const video = format === "landscape" ? timeline(["a"], 1080, 1920) : timeline(["a"], 1920, 1080);
      const typed = Object.fromEntries(t.slots.filter((s) => s.kind === "text" && !s.spoken).map((s) => [s.id, "Hi"]));
      for (const values of [{}, typed]) {
        const plain = fakeFillScene(JSON.stringify(video), t.id, values, 0);
        const made = fakeFillScene(JSON.stringify(video), t.id, values, 0, true);
        const r = c.insertMaster(video, made.master as never, made.scene as unknown as Scene, 0)!;
        assert.deepEqual(strip(r.timeline.scenes[1] as unknown as Record<string, unknown>), JSON.parse(JSON.stringify(plain.scene)), `${t.id} ${format}`);
        assert.ok(!r.timeline.components!.scenes![0].slots.some((s) => s.id === "accent_color"));
      }
    }
  }
  // A second one of the same scene: its own master; a new instance of the first from This project.
  const video = timeline(["a"]);
  const made = fakeFillScene(JSON.stringify(video), "chapter", { title: "Part one" }, 0, true);
  const one = c.insertMaster(video, made.master as never, made.scene as unknown as Scene, 0)!;
  const again = fakeFillScene(JSON.stringify(one.timeline), "chapter", {}, 1, true);
  const two = c.insertMaster(one.timeline, again.master as never, again.scene as unknown as Scene, 1)!;
  assert.deepEqual(two.timeline.components!.scenes!.map((m) => m.id), ["chapter", "chapter-2"]);
  assert.deepEqual(two.timeline.scenes.map((s) => [s.id, s.master]), [["a", undefined], ["chapter", "chapter"], ["chapter-2", "chapter-2"]]);
  const more = c.newInstance(one.timeline, "chapter", 1)!;
  assert.equal(more.timeline.scenes[2].master, "chapter");
  // First in the video: no transition.
  const first = c.insertMaster(video, made.master as never, made.scene as unknown as Scene, -1)!;
  assert.equal(first.index, 0);
  assert.equal(first.timeline.scenes[0].transition_in ?? null, null);
});
