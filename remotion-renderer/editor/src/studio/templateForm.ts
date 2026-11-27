// The template form's pure parts (TemplateDialog.tsx): what is sent, and what does not fit.
import type { TemplateSlot, TemplateValues } from "./types.ts";

/** The values to send: what was typed, trimmed; untouched and blank fields are left out (they take the example). */
export const typedValues = (slots: TemplateSlot[], typed: Record<string, string>): TemplateValues => {
  const out: TemplateValues = {};
  for (const slot of slots) {
    const raw = typed[slot.id];
    if (raw === undefined) continue;
    const text = raw.trim();
    // An optional text may be emptied on purpose; a required one left blank takes its example.
    if (text === "" && slot.required !== false) continue;
    out[slot.id] = slot.kind === "number" && text !== "" && Number.isFinite(Number(text.replace(/,/g, ""))) ? Number(text.replace(/,/g, "")) : text;
  }
  return out;
};

/** Why a field's text does not fit its slot, or null. The shell checks again when the project is made. */
export const slotProblem = (slot: TemplateSlot, raw: string | undefined): string | null => {
  const text = (raw ?? "").trim();
  if (text === "") return null;
  if (slot.kind === "text" && slot.max && [...text].length > slot.max) return `${[...text].length} / ${slot.max} characters`;
  if (slot.kind === "number") {
    const n = Number(text.replace(/,/g, ""));
    if (!Number.isFinite(n)) return "Not a number";
    if (slot.min !== undefined && n < slot.min) return `At least ${slot.min}`;
    if (slot.max !== undefined && n > slot.max) return `At most ${slot.max}`;
  }
  if (slot.kind === "color" && !/^#([0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$/i.test(text)) return "A color like #6366f1";
  return null;
};

