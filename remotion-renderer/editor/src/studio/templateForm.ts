// The template dialog's pure parts (TemplateDialog.tsx): how the gallery describes a template, the
// drafts kept per template, what the form sends, and what does not fit.
import type { TemplateInfo, TemplateSlot, TemplateValues } from "./types.ts";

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


// ---------------------------------------------------------------------------------------------
// The gallery (the dialog's first step): how a template is described, and moving between cards.

/** The aspect ratio a template's video has. */
export const formatLabel = (t: Pick<TemplateInfo, "orientation">): "16:9" | "9:16" => (t.orientation === "portrait" ? "9:16" : "16:9");

/** "35 s", or "1 min 05 s" from a minute on. */
export const lengthLabel = (seconds: number): string => {
  const s = Math.max(0, Math.round(seconds));
  return s < 60 ? `${s} s` : `${Math.floor(s / 60)} min ${String(s % 60).padStart(2, "0")} s`;
};

/** The card's one line: the template's summary, else the first sentence of its description. */
export const summaryOf = (t: Pick<TemplateInfo, "summary" | "description">): string => {
  if (t.summary?.trim()) return t.summary.trim();
  const d = t.description.trim();
  const end = d.search(/[.!?。！？](\s|$)/);
  return end >= 0 ? d.slice(0, end + 1) : d;
};

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** What the user fills in, in a few words: "12 texts, 1 picture, 1 color · narrated". */
export const fillSummary = (slots: TemplateInfo["slots"]): string => {
  const shown = slots.filter((s) => (s.kind === "text" || s.kind === "number") && !s.spoken).length;
  const images = slots.filter((s) => s.kind === "image").length;
  const colors = slots.filter((s) => s.kind === "color").length;
  const parts = [plural(shown, "text", "texts")];
  if (images) parts.push(plural(images, "picture", "pictures"));
  if (colors) parts.push(plural(colors, "color", "colors"));
  const spoken = slots.some((s) => s.spoken);
  return parts.join(", ") + (spoken ? " · narrated" : "");
};

/** The facts under a template's name: format, length, scenes. */
export const factsOf = (t: Pick<TemplateInfo, "orientation" | "durationS" | "scenes">): string[] => {
  const facts: string[] = [formatLabel(t), `about ${lengthLabel(t.durationS)}`];
  if (t.scenes) facts.push(plural(t.scenes, "scene", "scenes"));
  return facts;
};

export type FormatFilter = "all" | "16:9" | "9:16";

/** The format filter is worth showing only when there are many templates in both formats. */
export const showFormatFilter = (list: Pick<TemplateInfo, "orientation">[]): boolean =>
  list.length >= 4 && new Set(list.map((t) => t.orientation)).size > 1;

export const filterByFormat = <T extends Pick<TemplateInfo, "orientation">>(list: T[], filter: FormatFilter): T[] =>
  filter === "all" ? list : list.filter((t) => formatLabel(t) === filter);

/** The card an arrow key moves to in a grid `columns` wide holding `count` cards (stays put at an edge). */
export const moveInGrid = (index: number, key: string, columns: number, count: number): number => {
  if (count <= 0) return -1;
  const cols = Math.max(1, columns);
  const i = Math.min(Math.max(index, 0), count - 1);
  switch (key) {
    case "ArrowRight":
      return Math.min(i + 1, count - 1);
    case "ArrowLeft":
      return Math.max(i - 1, 0);
    case "ArrowDown":
      return i + cols < count ? i + cols : i;
    case "ArrowUp":
      return i - cols >= 0 ? i - cols : i;
    case "Home":
      return 0;
    case "End":
      return count - 1;
    default:
      return i;
  }
};

/** What was typed for one template; kept while the dialog is open, so going back to the gallery loses nothing. */
export type Draft = { name: string; typed: Record<string, string>; description: string };
export const EMPTY_DRAFT: Draft = { name: "", typed: {}, description: "" };

export const draftOf = (drafts: Record<string, Draft>, id: string): Draft => drafts[id] ?? EMPTY_DRAFT;

/** `drafts` with template `id`'s draft changed by `patch` (the others untouched). */
export const withDraft = (drafts: Record<string, Draft>, id: string, patch: Partial<Draft>): Record<string, Draft> => ({
  ...drafts,
  [id]: { ...draftOf(drafts, id), ...patch, typed: patch.typed ? { ...draftOf(drafts, id).typed, ...patch.typed } : draftOf(drafts, id).typed },
});

/** Whether anything was typed for a template (its card says so in the gallery). */
export const hasDraft = (d: Draft | undefined): boolean =>
  !!d && (d.name.trim() !== "" || d.description.trim() !== "" || Object.values(d.typed).some((v) => v.trim() !== ""));
