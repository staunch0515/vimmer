import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { test } from "node:test";
import "./support/tsx.mjs";
import {
  EMPTY_DRAFT,
  draftOf,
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
import type { TemplateInfo, TemplateSlot } from "../editor/src/studio/types.ts";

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
  assert.deepEqual([...shippedIds].sort(), ["before-after", "by-the-numbers", "event-invite", "field-report", "photo-story", "product-intro", "profile", "testimonials", "tips-list"]);
  for (const id of shippedIds) {
    const meta = JSON.parse(readFileSync(new URL(`${id}/template.json`, templatesDir), "utf8")) as { slots: TemplateSlot[]; summary?: string };
    for (const slot of meta.slots) assert.equal(slotProblem(slot, String(slot.example)), null, `${id}: ${slot.id}`);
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
