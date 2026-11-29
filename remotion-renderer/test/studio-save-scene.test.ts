// Save to my library: the review's logic (editor/src/studio/saveScene.ts) on proposals the shell
// really makes (`vimmer scene-template save <project> --scene <id> --propose`, in fixtures/: a
// hand-built scene whose colours are genuinely uncertain, and a scene with a photo), and the mocked
// shell's stand-in (fakeSaveScene.ts, fakeScenes.ts) that drives the dialog and "+ Scene" in app-dev.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import "./support/tsx.mjs";
import {
  colorsShown,
  contrastRatio,
  contrastScene,
  contrastTimeline,
  rgba,
  roleOf,
  sceneChoicesOf,
  sceneProblemsOf,
  sceneReviewOf,
  setAdapt,
  setFieldKept,
  setFieldLabel,
  setRole,
  unreadableOnContrast,
} from "../editor/src/studio/saveScene.ts";
import { categoriesOf, MY_SCENES, sceneFitNote } from "../editor/src/studio/sceneLibrary.ts";
import type { SceneSaveProposal } from "../editor/src/studio/types.ts";

const fixture = (name: string): SceneSaveProposal => JSON.parse(readFileSync(new URL(`./fixtures/${name}`, import.meta.url), "utf8"));
const stats = () => fixture("save-scene-stats-proposal.json");
const garden = () => fixture("save-scene-garden-proposal.json");
const layer = (scene: any, id: string) => scene.layers.find((l: any) => l.id === id);

test("an uncertain scene keeps its colours by default, and says why", () => {
  const p = stats();
  assert.equal(p.adapt, false);
  assert.ok(p.reasons.some((r) => r.includes("#1b3a57")), p.reasons.join("\n"));
  assert.ok(p.reasons.some((r) => r.includes("“48200”")), "the orange number would not read on a light look");
  const r = sceneReviewOf(p);
  assert.deepEqual(sceneChoicesOf(p, r), {}, "nothing changed: nothing to send");
  // Kept: the "after" picture is the scene unchanged.
  assert.deepEqual(contrastScene(p, r), p.scene);
  assert.deepEqual(unreadableOnContrast(p, r), []);
});

test("one click on a role redraws the other look and the check follows it", () => {
  const p = stats();
  let r = setAdapt(sceneReviewOf(p), true);
  const after = contrastScene(p, r);
  assert.equal(layer(after, "bg").fill, "#f4efe6", "the light look's background");
  assert.equal(layer(after, "title").color, "#161412", "the main text turns dark");
  assert.equal(layer(after, "big").color, "#f4a259", "kept as it is");
  assert.deepEqual(
    unreadableOnContrast(p, r).map((u) => u.layer),
    ["big"],
    "the kept orange number is the one text that would not read",
  );
  r = setRole(r, "#f4a259", "accent");
  const fixed = contrastScene(p, r);
  assert.notEqual(layer(fixed, "big").color, "#f4a259", "the accent of the other look, made to read");
  assert.deepEqual(unreadableOnContrast(p, r), []);
  const bg = rgba(layer(fixed, "bg").fill)!;
  assert.ok(contrastRatio(rgba(layer(fixed, "big").color)!, bg) >= 3);
  // What is sent: only the changes.
  assert.deepEqual(sceneChoicesOf(p, r), { colors: { "#f4a259": "accent" }, adapt: true });
  // Its timeline: one scene, the other accent as the brand's, another font, nothing of the video.
  const t = contrastTimeline(p, r, { width: 1920, height: 1080 });
  assert.equal(t.scenes.length, 1);
  assert.equal(t.brand.colors.primary, p.contrast.accent);
  assert.equal(t.brand.fonts.heading.family, "Georgia");
  assert.equal(t.scenes[0].transition_in, undefined);
});

test("a scene with a photo follows the video but never touches the photo or what is on it", () => {
  const p = garden();
  assert.equal(p.adapt, true);
  const caption = p.colors.find((c) => c.color === "#ffffff")!;
  assert.equal(caption.role, "keep");
  assert.ok(caption.sites.every((s) => s.overPicture));
  const r = sceneReviewOf(p);
  const after = contrastScene(p, r);
  assert.equal(layer(after, "caption").color, "#ffffff");
  assert.equal(layer(after, "photo").src, "media/garden.jpg");
  assert.equal(layer(after, "bg").fill, "#0b0b12", "a light scene is shown on the dark look");
  assert.deepEqual(unreadableOnContrast(p, r), []);
  assert.ok(p.fields.some((f) => f.kind === "image" && f.example === "media/garden.jpg"));
  // The visible colours first.
  assert.equal(colorsShown(p)[0].color, "#f4efe6");
});

test("two colours sharing a role stay apart, and the preview is what the saved scene really gives", () => {
  // tips-list's point: the lower card #ebe4d6 and the unlit dashes #d8d0c3 are both "card or line".
  const p = fixture("save-scene-tips-point-proposal.json");
  assert.equal(p.adapt, true);
  assert.deepEqual(p.roundTrip, [], "inserted back into its video it is the same scene");
  const shell = JSON.parse(readFileSync(new URL("./fixtures/save-scene-tips-point-adapted.json", import.meta.url), "utf8"));
  const after = contrastScene(p, sceneReviewOf(p));
  for (const c of p.colors)
    for (const s of c.sites) {
      const at = (scene: any) => s.place.split("/").slice(1).reduce((v: any, k: string) => v?.[k], scene);
      assert.equal(at(after), at(shell), `${c.color} at ${s.place}`);
    }
  const card = layer(after, p.colors.find((c) => c.color === "#ebe4d6")!.sites[0].layer);
  const dash = layer(after, p.colors.find((c) => c.color === "#d8d0c3")!.sites[0].layer);
  assert.notEqual(card.fill, dash.fill, "not collapsed into one colour");
});

test("fields: untick, rename; a name is needed", () => {
  const p = garden();
  const [f, g] = p.fields.filter((x) => x.kind === "text" && x.keep);
  let r = setFieldKept(sceneReviewOf(p), f.id, false);
  r = setFieldLabel(r, g.id, "Heading");
  r = { ...r, name: "  " };
  assert.deepEqual(sceneProblemsOf(r), ["The scene needs a name."]);
  r = { ...r, name: "Garden card" };
  const c = sceneChoicesOf(p, r);
  assert.equal(c.name, "Garden card");
  assert.equal(c.fields![f.id].keep, false);
  assert.equal(c.fields![g.id].label, "Heading");
  assert.equal(roleOf(r, p.colors[0]), p.colors[0].role);
});

test("the mocked shell: propose, save, list under My scenes, fill into a video of the other look, rename, delete", async () => {
  const { fakeProposeScene, fakeSaveScene } = await import("../editor/src/studio/fakeSaveScene.ts");
  const { fakeFillScene, fakeMine, fakeSceneLibrary } = await import("../editor/src/studio/fakeScenes.ts");
  const timeline = readFileSync(new URL("./fixtures/save-scene-stats-timeline.json", import.meta.url), "utf8");
  const p = fakeProposeScene(timeline, "stats", "Our year");
  const role = (c: string) => p.colors.find((x) => x.color === c)?.role;
  assert.equal(role("#13293d"), "background");
  assert.equal(role("#1b3a57"), "panel");
  assert.equal(role("#e8f1f2"), "text");
  assert.equal(role("#ffffff"), "on_accent");
  assert.equal(p.adapt, false, "as the shell: not sure, so its own colours");
  const saved = fakeSaveScene(p, { name: "Year card", adapt: true, colors: { "#f4a259": "accent" } });
  assert.equal(saved.scene.id, "my:my-year-card");
  const host = JSON.stringify({ fps: 30, resolution: { width: 1920, height: 1080 }, subtitles: [], scenes: [{ id: "a", duration_ms: 3000, layers: [{ id: "bg", kind: "shape", x: 0, y: 0, width: 1, height: 1, fill: "#f4efe6", z: -10 }] }] });
  const lib = fakeSceneLibrary(host, 0);
  const mine = lib.templates.find((t) => t.id === "my:my-year-card")!;
  assert.equal(mine.category, MY_SCENES);
  assert.ok(mine.mine && mine.formats.landscape?.still, "drawn from the scene itself");
  assert.equal(categoriesOf(lib.templates)[0], MY_SCENES, "My scenes first");
  const filled = fakeFillScene(host, "my:my-year-card", {}, 0);
  assert.equal(filled.scene.id, "my-year-card");
  assert.equal(layer(filled.scene, "bg").fill, "#f4efe6");
  assert.ok(contrastRatio(rgba(layer(filled.scene, "title").color)!, rgba("#f4efe6")!) >= 4.5, "dark text on the light video");
  // In a video of its own look, its own colours.
  const dark = JSON.stringify({ ...JSON.parse(host), scenes: [{ id: "a", duration_ms: 3000, layers: [{ id: "bg", kind: "shape", x: 0, y: 0, width: 1, height: 1, fill: "#13293d", z: -10 }] }] });
  assert.equal(layer(fakeFillScene(dark, "my:my-year-card", {}, 0).scene, "note").color, "#8aa1b1");
  assert.equal(fakeMine.rename("my:my-year-card", "Year").name, "Year");
  fakeMine.remove("my:my-year-card");
  assert.equal(fakeSceneLibrary(host, 0).templates.some((t) => t.mine), false);
  assert.throws(() => fakeMine.remove("quote"), /Only your own/);
});

test("a scene that keeps its colours says so in the picker", () => {
  const fit = { bg: "#f4efe6", bgFrom: "a", ink: null, soft: null, accent: "#d9381e", accentFrom: "video" as const };
  assert.match(sceneFitNote({ look: "dark", fixedColors: true }, fit), /Keeps its own colours/);
  assert.match(sceneFitNote({ look: "dark" }, fit), /Matches your video: a light background/);
});
