import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { slotProblem, typedValues } from "../editor/src/studio/templateForm.ts";
import type { TemplateSlot } from "../editor/src/studio/types.ts";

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

test("the shipped product-intro template's examples fit their own fields", () => {
  const meta = JSON.parse(readFileSync(new URL("../../templates/product-intro/template.json", import.meta.url), "utf8")) as { slots: TemplateSlot[] };
  for (const slot of meta.slots) assert.equal(slotProblem(slot, String(slot.example)), null, slot.id);
});
