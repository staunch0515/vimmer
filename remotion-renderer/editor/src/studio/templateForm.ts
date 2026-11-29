// The template dialog's pure parts (TemplateDialog.tsx): how the gallery describes a template, the
// drafts kept per template, what the form sends, and what does not fit.
import type { TemplateGroup, TemplateInfo, TemplateSlot, TemplateValues } from "./types.ts";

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
export const fillSummary = (slots: TemplateInfo["slots"], groups: TemplateGroup[] = []): string => {
  const shown = slots.filter((s) => (s.kind === "text" || s.kind === "number") && !s.spoken).length;
  const images = slots.filter((s) => s.kind === "image").length;
  const clips = slots.filter((s) => s.kind === "video").length;
  const colors = slots.filter((s) => s.kind === "color").length;
  const parts = [plural(shown, "text", "texts")];
  if (images) parts.push(plural(images, "picture", "pictures"));
  if (clips) parts.push(plural(clips, "clip", "clips"));
  if (colors) parts.push(plural(colors, "color", "colors"));
  const spoken = slots.some((s) => s.spoken);
  const ranges = groups.map((g) => `${groupMin(g)} to ${g.items.length} ${pluralName(g)}`);
  return parts.join(", ") + (spoken ? " · narrated" : "") + (ranges.length ? ` · ${ranges.join(", ")}` : "");
};

/** The facts under a template's name: format, length, scenes ("5–7 scenes" when parts are optional). */
export const factsOf = (t: Pick<TemplateInfo, "orientation" | "durationS" | "scenes" | "minScenes">): string[] => {
  const facts: string[] = [formatLabel(t), `${t.minScenes !== undefined && t.scenes !== undefined && t.minScenes < t.scenes ? "up to" : "about"} ${lengthLabel(t.durationS)}`];
  if (t.scenes) facts.push(t.minScenes !== undefined && t.minScenes < t.scenes ? `${t.minScenes}–${t.scenes} scenes` : plural(t.scenes, "scene", "scenes"));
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

/** What was typed for one template; kept while the dialog is open, so going back to the gallery loses nothing.
 *  `counts`: how many items of each group are used (absent: all of them). `files`: a picture or a
 *  clip chosen on this computer for an image or video slot (absolute path). */
export type Draft = { name: string; typed: Record<string, string>; description: string; counts?: Record<string, number>; files?: Record<string, string> };
export const EMPTY_DRAFT: Draft = { name: "", typed: {}, description: "" };

export const draftOf = (drafts: Record<string, Draft>, id: string): Draft => drafts[id] ?? EMPTY_DRAFT;

/** `drafts` with template `id`'s draft changed by `patch` (the others untouched). */
export const withDraft = (drafts: Record<string, Draft>, id: string, patch: Partial<Draft>): Record<string, Draft> => ({
  ...drafts,
  [id]: { ...draftOf(drafts, id), ...patch, typed: patch.typed ? { ...draftOf(drafts, id).typed, ...patch.typed } : draftOf(drafts, id).typed },
});

/** Whether anything was typed for a template (its card says so in the gallery). */
export const hasDraft = (d: Draft | undefined): boolean =>
  !!d &&
  (d.name.trim() !== "" ||
    d.description.trim() !== "" ||
    Object.values(d.typed).some((v) => v.trim() !== "") ||
    Object.keys(d.counts ?? {}).length > 0 ||
    Object.keys(d.files ?? {}).length > 0);

// ---------------------------------------------------------------------------------------------
// Optional, repeated parts (groups): "3 to 5 points". The form always sends each group's count
// under its id, so a blank field of a used item keeps its example and an item that is not used is
// left out (README "Optional and repeated parts").

export const groupMin = (g: TemplateGroup): number => Math.min(g.min ?? 1, g.items.length);
const itemName = (g: TemplateGroup): string => (g.item ?? g.label).toLowerCase();
const pluralName = (g: TemplateGroup): string => (g.item ? `${g.item.toLowerCase()}s` : g.label.toLowerCase());

/** How many items of `g` the draft uses: what the user chose, else all of them (the sample). */
export const countOf = (g: TemplateGroup, d: Pick<Draft, "counts">): number => {
  const n = d.counts?.[g.id];
  // Untouched: the template's sample (a saved template may have room for more than its sample).
  const start = Math.max(groupMin(g), Math.min(g.items.length, g.sample ?? g.items.length));
  return n === undefined ? start : Math.max(groupMin(g), Math.min(g.items.length, n));
};

/** The group a slot belongs to and its 1-based item, or null. */
export const groupOf = (groups: TemplateGroup[] | undefined, slotId: string): { group: TemplateGroup; item: number } | null => {
  for (const group of groups ?? []) {
    const k = group.items.findIndex((item) => item.includes(slotId));
    if (k >= 0) return { group, item: k + 1 };
  }
  return null;
};

/** "3 points (3 to 5)", "No proof number (0 to 1)": the count the user will get, and the range. */
export const groupSummary = (g: TemplateGroup, n: number): string => {
  const range = `${groupMin(g)} to ${g.items.length}`;
  if (n === 0) return `No ${itemName(g)} (${range})`;
  return `${n} ${n === 1 ? itemName(g) : pluralName(g)} (${range})`;
};

/** The draft with one more item of `g` (an empty one: its fields show their examples). */
export const addItem = (g: TemplateGroup, d: Draft): Partial<Draft> => ({ counts: { ...d.counts, [g.id]: Math.min(g.items.length, countOf(g, d) + 1) } });

/** The draft without item `k` (1-based) of `g`: what was typed for the later items moves up one
 *  place, so removing point 2 of 4 keeps points 1, 3 and 4 as 1, 2 and 3. */
export const removeItem = (g: TemplateGroup, d: Draft, k: number): Partial<Draft> => {
  const n = countOf(g, d);
  if (n <= groupMin(g) || k < 1 || k > n) return {};
  const typed = { ...d.typed };
  const files = { ...d.files };
  for (let i = k; i <= g.items.length; i++) {
    const to = g.items[i - 1];
    const from = g.items[i];
    to.forEach((id, j) => {
      const src = from?.[j];
      if (src !== undefined && d.typed[src] !== undefined) typed[id] = d.typed[src];
      else delete typed[id];
      if (src !== undefined && d.files?.[src] !== undefined) files[id] = d.files[src];
      else delete files[id];
    });
  }
  return { typed, files, counts: { ...d.counts, [g.id]: n - 1 } };
};

/** Whether a slot is shown and sent: not part of an item beyond its group's count. */
export const slotInUse = (groups: TemplateGroup[] | undefined, d: Pick<Draft, "counts">, slotId: string): boolean => {
  const at = groupOf(groups, slotId);
  return !at || at.item <= countOf(at.group, d);
};

/** A slot's example as the form shows it: `{{count.point}}` says the count the draft uses. */
export const exampleOf = (slot: TemplateSlot, groups: TemplateGroup[] | undefined, d: Pick<Draft, "counts">): string =>
  String(slot.example).replace(/\{\{\s*count\.(\w+)\s*\}\}/g, (m, id: string) => {
    const g = groups?.find((x) => x.id === id);
    return g ? String(countOf(g, d)) : m;
  });

/** What the form sends: the typed values of the slots in use, and every group's count. */
export const formValues = (t: Pick<TemplateInfo, "slots" | "groups">, d: Draft): TemplateValues => {
  const used = t.slots.filter((s) => slotInUse(t.groups, d, s.id));
  const out = typedValues(used, d.typed);
  for (const g of t.groups ?? []) out[g.id] = countOf(g, d);
  return out;
};

/** The chosen files to send: only for slots in use. */
export const formFiles = (t: Pick<TemplateInfo, "groups">, d: Draft): Record<string, string> =>
  Object.fromEntries(Object.entries(d.files ?? {}).filter(([id, path]) => path && slotInUse(t.groups, d, id)));

/** A slot whose placeholder file no other slot shares, so a file chosen for it changes only it. */
export const canChooseFile = (slots: TemplateSlot[], slot: TemplateSlot): boolean =>
  (slot.kind === "image" || slot.kind === "video") && slots.filter((s) => s.example === slot.example).length === 1;

/** A model's values into the draft: its texts over what was there, and the counts it gives
 *  (the items it wrote; the shell has moved them up to the first places). */
export const withModelValues = (t: Pick<TemplateInfo, "groups">, d: Draft, values: TemplateValues): Partial<Draft> => {
  const typed: Record<string, string> = {};
  const counts = { ...d.counts };
  for (const [k, v] of Object.entries(values)) {
    const g = t.groups?.find((x) => x.id === k);
    if (g) counts[g.id] = Number(v);
    else typed[k] = String(v);
  }
  return { typed, counts };
};

/** The last part of a path, for showing a chosen file. */
export const fileName = (path: string): string => path.split(/[\\/]/).pop() ?? path;
