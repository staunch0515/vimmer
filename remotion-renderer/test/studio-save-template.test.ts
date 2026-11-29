// Save as template: the review screen's logic (editor/src/studio/saveTemplate.ts) on a proposal the
// shell really makes (`vimmer template save <tips-list sample> --propose`, in fixtures/), and the
// mocked shell's stand-in (fakeSaveTemplate.ts) that drives the dialog in app-dev.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import "./support/tsx.mjs";
import {
  choicesOf,
  countsOf,
  exampleText,
  groupLine,
  lengthOf,
  posterMsOf,
  problemsOf,
  reviewOf,
  rowKept,
  rowLabel,
  sectionsOf,
  setGroup,
  setOptional,
  setRowKept,
  setRowLabel,
  setRowMax,
} from "../editor/src/studio/saveTemplate.ts";
import { fakeBuild, fakePropose } from "../editor/src/studio/fakeSaveTemplate.ts";
import { addItem, countOf, groupSummary } from "../editor/src/studio/templateForm.ts";
import type { TemplateProposal } from "../editor/src/studio/types.ts";

const tips = (): TemplateProposal => JSON.parse(readFileSync(new URL("./fixtures/save-template-tips-proposal.json", import.meta.url), "utf8"));

test("the review is by scene, a repeated part is one section with a row per place, the colours last", () => {
  const p = tips();
  const sections = sectionsOf(p);
  assert.deepEqual(
    sections.map((s) => (s.kind === "scene" ? s.scene.id : s.kind === "group" ? `group:${s.group.id}` : "video")),
    ["intro", "group:point", "wrap", "video"],
  );
  const group = sections[1];
  assert.equal(group.kind, "group");
  if (group.kind !== "group") return;
  assert.equal(group.scenes.length, 5);
  // One row per place, each standing for the five points.
  assert.deepEqual(group.rows.map((r) => r.fields.length), [5, 5, 5]);
  const r = reviewOf(p);
  assert.deepEqual(group.rows.map((row) => rowLabel(r, row)), ["Voice", "Headline", "Body"]);
  assert.equal(groupLine(r, group.group), "Repeats 5 times: can be 2 to 8");
  // The bound kicker reads with the project's count, not a placeholder.
  const kicker = p.fields.find((f) => f.id === "intro_kicker")!;
  assert.equal(exampleText(p, kicker), "5 things to know about");
  const video = sections[3];
  assert.equal(video.kind === "video" && video.rows[0].fields[0].kind, "color");
});

test("pressing Save at once sends only the texts: the proposal stands", () => {
  const p = tips();
  const r = reviewOf(p);
  assert.deepEqual(problemsOf(p, r), []);
  const c = choicesOf(p, r);
  assert.deepEqual(c.fields, {});
  assert.deepEqual(c.groups, {});
  assert.deepEqual(c.optional, []);
  assert.equal(c.name, p.name);
  assert.equal(c.posterMs, posterMsOf(p, 0));
  assert.deepEqual(countsOf(p, r), { fields: p.fields.length, fixed: 0, repeated: 1, optional: 0 });
});

test("a place of a repeated part is ticked, named and limited for every item at once", () => {
  const p = tips();
  const group = sectionsOf(p)[1];
  if (group.kind !== "group") throw new Error("no group");
  const body = group.rows[2];
  let r = reviewOf(p);
  r = setRowKept(r, body, false);
  assert.equal(rowKept(r, body), false);
  r = setRowKept(r, body, true);
  r = setRowLabel(r, body, "Detail");
  r = setRowMax(r, body, 120);
  const c = choicesOf(p, r);
  assert.deepEqual(Object.keys(c.fields!).sort(), ["point_1_body", "point_2_body", "point_3_body", "point_4_body", "point_5_body"]);
  assert.deepEqual(c.fields!.point_3_body, { label: "Point 3: Detail", max: 120 });
  // Unticked: fixed in all five.
  const off = choicesOf(p, setRowKept(reviewOf(p), body, false));
  assert.equal(Object.values(off.fields!).filter((f) => f.keep === false).length, 5);
  assert.equal(countsOf(p, setRowKept(reviewOf(p), body, false)).fixed, 5);
});

test("the range of a repeated part stays sensible, and the drafted line follows it", () => {
  const p = tips();
  const g = p.groups[0];
  let r = reviewOf(p);
  assert.match(r.summary, /2 to 8 points/);
  r = setGroup(r, g, { max: 6 });
  assert.equal(groupLine(r, g), "Repeats 5 times: can be 2 to 6");
  assert.match(r.summary, /2 to 6 points/);
  assert.deepEqual(choicesOf(p, r).groups, { point: { keep: true, min: 2, max: 6 } });
  // Never fewer than it has as the most, never more than it has as the least.
  r = setGroup(r, g, { max: 3, min: 9 });
  assert.deepEqual(r.groups.point, { keep: true, min: 5, max: 5 });
  r = setGroup(r, g, { keep: false });
  assert.equal(groupLine(r, g), "5 points, always 5");
});

test("what stops Save is said: no name, a limit below its example", () => {
  const p = tips();
  const intro = sectionsOf(p)[0];
  if (intro.kind !== "scene") throw new Error("no intro");
  let r = { ...reviewOf(p), name: "  " };
  assert.deepEqual(problemsOf(p, r), ["Give the template a name."]);
  r = setRowMax(reviewOf(p), intro.rows[2], 5);
  assert.match(problemsOf(p, r)[0], /the limit must hold its example \(28\)/);
  // A fixed row's limit does not matter.
  assert.deepEqual(problemsOf(p, setRowKept(r, intro.rows[2], false)), []);
  assert.equal(lengthOf("丝柔 Dryer", true), 2 + 0.5 * 6);
});

test("the cover's moment is 60 % into the chosen scene, by the lengths the editor knows", () => {
  const p = tips();
  assert.equal(posterMsOf(p, 0), 2700);
  assert.equal(posterMsOf(p, 2), 4500 + 6000 + 3600);
  assert.equal(posterMsOf(p, 1, [1000, 2000, 3000]), 1000 + 1200);
  const c = choicesOf(p, { ...reviewOf(p), cover: 1 }, p.scenes.map(() => 1000));
  assert.equal(c.durationS, 7);
});

test("the mock proposes from a made-up project and its template fills like the shell's", () => {
  const timeline = {
    fps: 30,
    resolution: { width: 1920, height: 1080 },
    subtitles: [],
    scenes: [
      { id: "intro", duration_ms: 4000, text: "Launch day", narration: { voice: null, text: "Launch day" }, image: "assets/a.jpg", layers: [] },
      { id: "middle", duration_ms: 4000, text: "Why it matters", layers: [] },
      { id: "end", duration_ms: 4000, text: "Launch day", layers: [] },
    ],
  };
  const p = fakePropose(JSON.stringify(timeline), "Launch");
  const title = p.fields.find((f) => f.example === "Launch day")!;
  assert.deepEqual([title.scenes, title.alsoSpoken, title.places?.length], [[0, 2], true, 3]);
  assert.deepEqual(p.scenes.map((s) => s.canBeOptional), [false, true, false]);
  const r = setOptional(reviewOf(p), p.scenes[1], true);
  const made = fakeBuild(JSON.stringify(timeline), p, choicesOf(p, r), "launch");
  assert.equal(made.info.id, "my:launch");
  assert.equal(made.info.mine, true);
  assert.deepEqual(made.info.groups?.map((g) => [g.id, g.min]), [["opt_middle", 0]]);
  const tl = made.timeline as { scenes: { text: string }[] };
  assert.equal(tl.scenes[0].text, `{{${title.id}}}`);
});

test("the form starts a saved template's repeated part at its sample and may add up to its most", () => {
  const g = { id: "point", label: "Points", item: "point", min: 2, items: Array.from({ length: 8 }, (_, k) => [`point_${k + 1}_headline`]), sample: 5 };
  assert.equal(countOf(g, {}), 5);
  assert.equal(groupSummary(g, 5), "5 points (2 to 8)");
  assert.equal(countOf(g, { counts: addItem(g, { name: "", typed: {}, description: "" }).counts }), 6);
  assert.equal(countOf({ ...g, sample: undefined }, {}), 8, "a built-in template without a sample: all its items");
});
