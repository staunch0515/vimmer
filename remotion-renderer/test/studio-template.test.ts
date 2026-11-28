import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { test } from "node:test";
import "./support/tsx.mjs";
import {
  EMPTY_DRAFT,
  addItem,
  canChooseFile,
  countOf,
  draftOf,
  exampleOf,
  formFiles,
  formValues,
  groupOf,
  groupSummary,
  removeItem,
  slotInUse,
  withModelValues,
  factsOf,
  fillSummary,
  filterByFormat,
  formatLabel,
  hasDraft,
  lengthLabel,
  moveInGrid,
  showFormatFilter,
  slotProblem,
  summaryOf,
  typedValues,
  withDraft,
} from "../editor/src/studio/templateForm.ts";
import type { TemplateGroup, TemplateInfo, TemplateSlot } from "../editor/src/studio/types.ts";

const templatesDir = new URL("../../templates/", import.meta.url);
const shippedIds = readdirSync(templatesDir).filter((d) => !d.startsWith(".") && existsSync(new URL(`${d}/template.json`, templatesDir)));

const slots: TemplateSlot[] = [
  { id: "title", label: "Title", kind: "text", max: 10, example: "Hello" },
  { id: "unit", label: "Unit", kind: "text", max: 4, example: "%", required: false },
  { id: "count", label: "Count", kind: "number", min: 0, max: 100, example: 42 },
  { id: "tint", label: "Tint", kind: "color", example: "#ff0000" },
];

test("the template form sends what was typed and leaves blank fields to the example", () => {
  assert.deepEqual(typedValues(slots, {}), {});
  assert.deepEqual(typedValues(slots, { title: "  Hi  ", count: "1,250", tint: "" }), { title: "Hi", count: 1250 });
  // A required field emptied again takes the example; an optional one may be sent empty.
  assert.deepEqual(typedValues(slots, { title: "   ", unit: "" }), { unit: "" });
  // What is not a number is sent as typed, so the shell names the field.
  assert.deepEqual(typedValues(slots, { count: "many" }), { count: "many" });
});

test("a field says why its text does not fit", () => {
  assert.equal(slotProblem(slots[0], "short"), null);
  assert.equal(slotProblem(slots[0], ""), null);
  assert.equal(slotProblem(slots[0], "far too long a title"), "20 / 10 characters");
  assert.equal(slotProblem(slots[0], "一二三四五六七八九十"), null, "characters, not bytes");
  assert.equal(slotProblem(slots[2], "many"), "Not a number");
  assert.equal(slotProblem(slots[2], "101"), "At most 100");
  assert.equal(slotProblem(slots[2], "-1"), "At least 0");
  assert.equal(slotProblem(slots[3], "red"), "A color like #6366f1");
  assert.equal(slotProblem(slots[3], "#0af"), null);
});

test("every shipped template's examples fit their own fields, and it has a picture and a preview", () => {
  assert.deepEqual([...shippedIds].sort(), ["before-after", "by-the-numbers", "event-invite", "field-report", "footage-montage", "photo-story", "product-intro", "product-showcase", "profile", "property-listing", "talking-head", "testimonials", "tips-list"]);
  for (const id of shippedIds) {
    const meta = JSON.parse(readFileSync(new URL(`${id}/template.json`, templatesDir), "utf8")) as { slots: TemplateSlot[]; summary?: string; groups?: TemplateGroup[] };
    // (An example may name a group's count; the form shows it with the count.)
    for (const slot of meta.slots) assert.equal(slotProblem(slot, exampleOf(slot, meta.groups, {})), null, `${id}: ${slot.id}`);
    assert.ok(meta.summary && meta.summary.length <= 90, `${id}: a one-line summary`);
    // Small enough for the repository (README "Templates": a few tens of KB, well under 1 MB).
    assert.ok(statSync(new URL(`${id}/thumb.jpg`, templatesDir)).size < 80_000, `${id}: thumb.jpg`);
    assert.ok(statSync(new URL(`${id}/preview.mp4`, templatesDir)).size < 900_000, `${id}: preview.mp4`);
  }
});

test("the mocked shell lists every shipped template", async () => {
  const { fakeTemplates } = await import("../editor/src/studio/fake.ts");
  assert.deepEqual(fakeTemplates.map((t) => t.info.id).sort(), [...shippedIds].sort());
  for (const { info } of fakeTemplates) {
    assert.ok(info.thumb?.endsWith(`${info.id}/thumb.jpg`) && info.preview?.endsWith(`${info.id}/preview.mp4`), info.id);
    assert.ok((info.scenes ?? 0) > 2 && (info.goodFor?.length ?? 0) > 0, info.id);
  }
  const formats = new Set(fakeTemplates.map((t) => formatLabel(t.info)));
  assert.deepEqual([...formats].sort(), ["16:9", "9:16"], "the gallery has both formats");
});

const info = (p: Partial<TemplateInfo>): TemplateInfo => ({
  id: "t",
  name: "T",
  description: "A short video. It has scenes.",
  orientation: "landscape",
  durationS: 35,
  slots,
  thumb: null,
  ...p,
});

test("a gallery card describes its template in a glance", () => {
  assert.equal(formatLabel(info({})), "16:9");
  assert.equal(formatLabel(info({ orientation: "portrait" })), "9:16");
  assert.equal(lengthLabel(35), "35 s");
  assert.equal(lengthLabel(65), "1 min 05 s");
  assert.equal(summaryOf(info({ summary: "  One line.  " })), "One line.");
  assert.equal(summaryOf(info({})), "A short video.", "the first sentence without a summary");
  assert.equal(summaryOf(info({ description: "No full stop" })), "No full stop");
  assert.deepEqual(factsOf(info({ scenes: 7 })), ["16:9", "about 35 s", "7 scenes"]);
  assert.deepEqual(factsOf(info({ scenes: 1, orientation: "portrait" })), ["9:16", "about 35 s", "1 scene"]);
  assert.deepEqual(factsOf(info({})), ["16:9", "about 35 s"]);
  const all: TemplateSlot[] = [
    ...slots,
    { id: "pic", label: "Picture", kind: "image", example: "assets/a.jpg" },
    { id: "pic2", label: "Picture 2", kind: "image", example: "assets/b.jpg" },
    { id: "voice", label: "Voice", kind: "text", example: "Hi.", spoken: true },
  ];
  assert.equal(fillSummary(all), "3 texts, 2 pictures, 1 color · narrated");
  assert.equal(fillSummary(slots.slice(0, 1)), "1 text");
});

test("the format filter shows only with many templates in both formats", () => {
  const few = [info({}), info({ orientation: "portrait" })];
  assert.equal(showFormatFilter(few), false);
  const many = [...few, info({}), info({})];
  assert.equal(showFormatFilter(many), true);
  assert.equal(showFormatFilter(many.map((t) => ({ ...t, orientation: "landscape" as const }))), false);
  assert.equal(filterByFormat(many, "9:16").length, 1);
  assert.equal(filterByFormat(many, "16:9").length, 3);
  assert.equal(filterByFormat(many, "all").length, 4);
});

test("arrow keys move between cards and stop at the edges", () => {
  // 7 cards, 3 a row: 0 1 2 / 3 4 5 / 6
  assert.equal(moveInGrid(0, "ArrowRight", 3, 7), 1);
  assert.equal(moveInGrid(0, "ArrowLeft", 3, 7), 0);
  assert.equal(moveInGrid(1, "ArrowDown", 3, 7), 4);
  assert.equal(moveInGrid(4, "ArrowDown", 3, 7), 4, "no card below");
  assert.equal(moveInGrid(3, "ArrowDown", 3, 7), 6);
  assert.equal(moveInGrid(6, "ArrowUp", 3, 7), 3);
  assert.equal(moveInGrid(1, "ArrowUp", 3, 7), 1);
  assert.equal(moveInGrid(6, "ArrowRight", 3, 7), 6);
  assert.equal(moveInGrid(4, "Home", 3, 7), 0);
  assert.equal(moveInGrid(0, "End", 3, 7), 6);
  assert.equal(moveInGrid(0, "a", 3, 7), 0);
  assert.equal(moveInGrid(0, "ArrowRight", 3, 0), -1, "no cards");
  assert.equal(moveInGrid(0, "ArrowDown", 0, 1), 0, "a bad column count is one column");
});

test("what was typed is kept per template while the dialog is open", () => {
  let drafts = withDraft({}, "a", { name: "Mine" });
  drafts = withDraft(drafts, "a", { typed: { title: "Hi" } });
  drafts = withDraft(drafts, "a", { typed: { unit: "" } });
  drafts = withDraft(drafts, "b", { description: "About b" });
  assert.deepEqual(draftOf(drafts, "a"), { name: "Mine", typed: { title: "Hi", unit: "" }, description: "" });
  assert.deepEqual(draftOf(drafts, "b"), { name: "", typed: {}, description: "About b" });
  assert.equal(draftOf(drafts, "c"), EMPTY_DRAFT);
  assert.equal(hasDraft(drafts.a), true);
  assert.equal(hasDraft(drafts.b), true);
  assert.equal(hasDraft(withDraft({}, "x", { typed: { title: "  " } }).x), false, "blanks are not a start");
  assert.equal(hasDraft(undefined), false);
});

// ---- Optional, repeated parts (groups)

const pointSlots: TemplateSlot[] = [
  { id: "kicker", label: "Kicker", kind: "text", max: 30, example: "{{count.point}} things" },
  ...[1, 2, 3, 4].flatMap((k): TemplateSlot[] => [
    { id: `t${k}`, label: `Point ${k}`, kind: "text", max: 20, example: `Example ${k}` },
    { id: `pic${k}`, label: `Picture ${k}`, kind: "image", example: `assets/p${k}.jpg` },
  ]),
];
const points: TemplateGroup = { id: "point", label: "Points", item: "point", min: 2, items: [1, 2, 3, 4].map((k) => [`t${k}`, `pic${k}`]) };
const listed = info({ slots: pointSlots, groups: [points], scenes: 6, minScenes: 4 });

test("a group starts with all its items and says how many the video will have", () => {
  assert.equal(countOf(points, EMPTY_DRAFT), 4, "untouched: the full sample");
  assert.equal(groupSummary(points, 3), "3 points (2 to 4)");
  assert.equal(groupSummary({ id: "proof", label: "Proof", item: "proof number", min: 0, items: [["n"]] }, 0), "No proof number (0 to 1)");
  assert.equal(exampleOf(pointSlots[0], [points], { counts: { point: 3 } }), "3 things", "an example that names the count follows it");
  assert.deepEqual(groupOf([points], "pic3"), { group: points, item: 3 });
  assert.equal(groupOf([points], "kicker"), null);
  assert.deepEqual(factsOf(listed), ["16:9", "up to 35 s", "4–6 scenes"]);
  assert.equal(fillSummary(pointSlots, [points]), "5 texts, 4 pictures · 2 to 4 points");
  assert.equal(fillSummary([{ id: "c", label: "Clip", kind: "video", example: "assets/c.mp4" }]), "0 texts, 1 clip");
});

test("removing an item moves the later ones up, within the template's range", () => {
  let d = { ...EMPTY_DRAFT, typed: { t1: "One", t2: "Two", t3: "Three", t4: "Four" }, files: { pic4: "/me/four.jpg" } };
  d = { ...d, ...removeItem(points, d, 2) };
  assert.equal(countOf(points, d), 3);
  assert.deepEqual(d.typed, { t1: "One", t2: "Three", t3: "Four" });
  assert.deepEqual(d.files, { pic3: "/me/four.jpg" }, "a chosen file moves with its item");
  d = { ...d, ...removeItem(points, d, 3) };
  assert.equal(countOf(points, d), 2);
  assert.deepEqual(removeItem(points, d, 1), {}, "not below the least");
  d = { ...d, ...addItem(points, d) };
  assert.equal(countOf(points, d), 3);
  assert.equal(d.typed.t3, undefined, "an added item is empty: its fields show their examples");
  d = { ...d, ...addItem(points, d), ...addItem(points, { ...d, ...addItem(points, d) }) };
  assert.equal(countOf(points, d), 4, "not above the most");
});

test("the form sends the count and only the items in use", () => {
  const d = { ...EMPTY_DRAFT, typed: { kicker: "", t1: "One", t3: "Three", t4: "Four" }, counts: { point: 3 }, files: { pic1: "/me/a.jpg", pic4: "/me/d.jpg", pic2: "" } };
  assert.deepEqual(formValues(listed, d), { t1: "One", t3: "Three", point: 3 }, "point 4 is not used; a blank kicker keeps its example");
  assert.deepEqual(formFiles(listed, d), { pic1: "/me/a.jpg" }, "a file for an unused item or a cleared one is not sent");
  assert.equal(slotInUse([points], d, "t4"), false);
  assert.equal(slotInUse([points], d, "kicker"), true);
  // A template without groups sends what it always did.
  assert.deepEqual(formValues(info({}), { ...EMPTY_DRAFT, typed: { title: "Hi" } }), { title: "Hi" });
});

test("a model's values set the count of the items it wrote", () => {
  const d = { ...EMPTY_DRAFT, typed: { t1: "Mine" } };
  assert.deepEqual(withModelValues(listed, d, { t1: "One", t2: "Two", point: 2 }), { typed: { t1: "One", t2: "Two" }, counts: { point: 2 } });
});

test("a file can be chosen only for a picture or clip whose placeholder is its own", () => {
  const shared: TemplateSlot[] = [
    { id: "a", label: "A", kind: "image", example: "assets/same.jpg" },
    { id: "b", label: "B", kind: "image", example: "assets/same.jpg" },
    { id: "c", label: "C", kind: "video", example: "assets/c.mp4" },
  ];
  assert.equal(canChooseFile(shared, shared[0]), false, "changing it would change the other slot too");
  assert.equal(canChooseFile(shared, shared[2]), true);
  assert.equal(canChooseFile(slots, slots[0]), false, "not for a text");
});

test("the shipped templates with groups: counts, and clips with their placeholders", async () => {
  const { fakeTemplates } = await import("../editor/src/studio/fake.ts");
  const byId = Object.fromEntries(fakeTemplates.map((t) => [t.info.id, t.info]));
  const range = (id: string) => byId[id].groups!.map((g) => [g.id, g.min ?? 1, g.items.length]);
  assert.deepEqual(range("tips-list"), [["point", 3, 5]]);
  assert.deepEqual(range("photo-story"), [["photo", 3, 5]]);
  assert.deepEqual(range("product-intro"), [["proof", 0, 1]]);
  assert.deepEqual(range("talking-head"), [["point", 0, 3]]);
  assert.deepEqual(range("footage-montage"), [["clip", 3, 6]]);
  assert.deepEqual([byId["tips-list"].minScenes, byId["tips-list"].scenes], [5, 7]);
  assert.deepEqual([byId["talking-head"].minScenes, byId["talking-head"].scenes], [3, 9]);
  for (const id of ["talking-head", "footage-montage"]) {
    const clips = byId[id].slots.filter((s) => s.kind === "video");
    assert.ok(clips.length >= 4, id);
    for (const c of clips) {
      const file = new URL(`${id}/${c.example}`, templatesDir);
      assert.ok(existsSync(file) && statSync(file).size < 200_000, `${id}: ${c.example} is a small placeholder`);
      assert.ok(canChooseFile(byId[id].slots, c), `${id}: ${c.id} has its own placeholder`);
    }
  }
});
