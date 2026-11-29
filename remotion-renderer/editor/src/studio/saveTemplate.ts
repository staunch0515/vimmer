// Save as template: the review screen's logic (SaveTemplateDialog.tsx), kept free of React so it
// is tested on its own (test/studio-save-template.test.ts).
//
// The shell proposes (vimmer-storyboard `template_save`): which things become fields, which stay
// fixed, the repeated parts and their range. The review shows that by scene, the user corrects it,
// and `choicesOf` says what changed. A place of a repeated part ("the headline of each tip") is one
// row: its checkbox and its name apply to every item, and the row lists each item's content.
import type { ProposedField, ProposedGroup, ProposedScene, TemplateChoices, TemplateProposal } from "./types";

export const MAX_NAME = 60;
export const MAX_SUMMARY = 90;

/** One row of the review: a field (or a place of a repeated part), with every field it stands for. */
export type Row = {
  /** The first field's id: the row's key. */
  key: string;
  /** The field(s): one, or one per item of a repeated part. */
  fields: ProposedField[];
  group?: string;
};

/** What the review shows under one heading: a scene, a repeated part, or the whole video. */
export type Section =
  | { kind: "scene"; scene: ProposedScene; rows: Row[] }
  | { kind: "group"; group: ProposedGroup; scenes: ProposedScene[]; rows: Row[] }
  | { kind: "video"; rows: Row[] };

/** The user's edits, by field id / group id / scene id. */
export type Review = {
  name: string;
  summary: string;
  description: string;
  /** The scene the gallery picture is taken from. */
  cover: number;
  keep: Record<string, boolean>;
  /** A row's name: a field's label, or for a repeated part the name of the place ("Headline"). */
  labels: Record<string, string>;
  max: Record<string, number>;
  groups: Record<string, { keep: boolean; min: number; max: number }>;
  optional: Record<string, boolean>;
};

export const reviewOf = (p: TemplateProposal): Review => ({
  name: p.name,
  summary: p.summary,
  description: p.description,
  cover: defaultCover(p),
  keep: {},
  labels: {},
  max: {},
  groups: Object.fromEntries(p.groups.map((g) => [g.id, { keep: g.keep, min: g.min, max: g.max }])),
  optional: Object.fromEntries(p.scenes.map((s) => [s.id, s.optional])),
});

/** The first scene with a picture or a clip field, else the first scene. */
export const defaultCover = (p: TemplateProposal): number => {
  const media = p.fields.find((f) => f.keep && (f.kind === "image" || f.kind === "video") && f.scene !== undefined);
  return media?.scene ?? 0;
};

/** The rows of the proposal, by section, in the video's order: each scene, a repeated part as one
 *  section where its first item is, and the things of the whole video last. */
export const sectionsOf = (p: TemplateProposal): Section[] => {
  const out: Section[] = [];
  const video: Row[] = [];
  const rowsByGroup = new Map<string, Row[]>();
  for (const g of p.groups) rowsByGroup.set(g.id, []);
  const sceneRows = new Map<number, Row[]>();
  for (const f of p.fields) {
    if (f.group && f.position) {
      const rows = rowsByGroup.get(f.group);
      if (!rows) continue;
      const row = rows.find((r) => r.fields[0].position === f.position);
      if (row) row.fields.push(f);
      else rows.push({ key: f.id, fields: [f], group: f.group });
      continue;
    }
    if (f.scene === undefined) {
      video.push({ key: f.id, fields: [f] });
      continue;
    }
    const list = sceneRows.get(f.scene) ?? [];
    list.push({ key: f.id, fields: [f] });
    sceneRows.set(f.scene, list);
  }
  const shown = new Set<string>();
  for (const s of p.scenes) {
    if (s.group) {
      if (shown.has(s.group)) continue;
      shown.add(s.group);
      const group = p.groups.find((g) => g.id === s.group);
      if (!group) continue;
      const scenes = p.scenes.filter((x) => x.group === group.id);
      // A field shown in an item's scene that is not one of the item's places (the same in all).
      const loose = scenes.flatMap((x) => sceneRows.get(x.index) ?? []);
      out.push({ kind: "group", group, scenes, rows: [...(rowsByGroup.get(group.id) ?? []), ...loose] });
      continue;
    }
    out.push({ kind: "scene", scene: s, rows: sceneRows.get(s.index) ?? [] });
  }
  if (video.length) out.push({ kind: "video", rows: video });
  return out;
};

export const keptOf = (r: Review, f: ProposedField): boolean => r.keep[f.id] ?? f.keep;

/** Whether a row is a field (for a repeated part: its first item decides for all). */
export const rowKept = (r: Review, row: Row): boolean => keptOf(r, row.fields[0]);

/** Turns a row into a field or back to fixed (all items of a repeated part together). */
export const setRowKept = (r: Review, row: Row, keep: boolean): Review => ({
  ...r,
  keep: { ...r.keep, ...Object.fromEntries(row.fields.map((f) => [f.id, keep])) },
});

/** The place's name in a repeated part ("Headline" from "Tip 1: Headline"); a spoken place is "Voice". */
export const roleOf = (f: ProposedField): string => {
  if (f.spoken) return "Voice";
  const at = f.label.indexOf(": ");
  return at >= 0 ? f.label.slice(at + 2) : f.label;
};

/** What a row is called on the review screen. */
export const rowLabel = (r: Review, row: Row): string => {
  const own = r.labels[row.key];
  if (own !== undefined) return own;
  return row.group && row.fields[0].position ? roleOf(row.fields[0]) : row.fields[0].label;
};

export const setRowLabel = (r: Review, row: Row, label: string): Review => ({ ...r, labels: { ...r.labels, [row.key]: label } });

/** A row's limit (characters, or the largest number). */
export const rowMax = (r: Review, row: Row): number | undefined => r.max[row.key] ?? row.fields[0].max;

export const setRowMax = (r: Review, row: Row, max: number): Review => ({ ...r, max: { ...r.max, [row.key]: max } });

/** A text's length as the limit counts it (`full-width`: a narrow character is half). */
export const lengthOf = (s: string, fullWidth: boolean): number => {
  if (!fullWidth) return [...s].length;
  let n = 0;
  for (const c of s) n += /[ᄀ-ᅟ⺀-〾ぁ-㏿㐀-䶿一-鿿ꀀ-꓏가-힣豈-﫿︰-﹏＀-｠￠-￦]/u.test(c) ? 1 : 0.5;
  return n;
};

/** The example as the user reads it: a count placeholder says the project's number. */
export const exampleText = (p: TemplateProposal, f: ProposedField): string =>
  String(f.counted ?? f.example)
    .replace(/\{\{\s*count\.(\w+)\s*\}\}/g, (m, id: string) => String(p.groups.find((g) => g.id === id)?.count ?? m))
    .replace(/\[\[\s*@count\.([\w-]+)\s*\]\]/g, (m, id: string) => {
      const g = p.groups.find((x) => x.id === id.replace(/-/g, "_") || x.id === id);
      return String(g?.count ?? m);
    });

/** "Repeats 3 times: can be 2 to 6", or that it is not repeated. */
export const groupLine = (r: Review, g: ProposedGroup): string => {
  const at = r.groups[g.id] ?? { keep: g.keep, min: g.min, max: g.max };
  if (!at.keep) return `${g.count} ${g.count === 1 ? g.item : `${g.item}s`}, always ${g.count}`;
  return `Repeats ${g.count} times: can be ${at.min} to ${at.max}`;
};

export const setGroup = (r: Review, g: ProposedGroup, patch: Partial<{ keep: boolean; min: number; max: number }>): Review => {
  const now = r.groups[g.id] ?? { keep: g.keep, min: g.min, max: g.max };
  const next = { ...now, ...patch };
  next.min = Math.max(1, Math.min(next.min, g.count));
  next.max = Math.max(g.count, Math.min(next.max, Math.max(12, g.count)));
  // The drafted texts that say the range ("with 2 to 8 points") follow it.
  const range = (t: string) => t.split(`${now.min} to ${now.max}`).join(`${next.min} to ${next.max}`);
  return { ...r, summary: range(r.summary), description: range(r.description), groups: { ...r.groups, [g.id]: next } };
};

/** A group whose places are all fixed repeats nothing the user fills: it is not offered. */
export const groupHasFields = (r: Review, p: TemplateProposal, g: ProposedGroup): boolean =>
  p.fields.some((f) => f.group === g.id && keptOf(r, f));

/** Whether a scene may be left out, and the user's choice. */
export const optionalOf = (r: Review, s: ProposedScene): boolean => s.canBeOptional && (r.optional[s.id] ?? s.optional);

export const setOptional = (r: Review, s: ProposedScene, on: boolean): Review => ({ ...r, optional: { ...r.optional, [s.id]: on } });

/** When the cover is taken: 60 % into the chosen scene (by the scenes' lengths, `starts` when the
 *  editor knows them after narration). */
export const posterMsOf = (p: TemplateProposal, cover: number, durations?: number[]): number => {
  const len = (i: number) => durations?.[i] ?? p.scenes[i]?.durationMs ?? 0;
  let start = 0;
  for (let i = 0; i < cover; i++) start += len(i);
  return Math.round(start + Math.max(500, len(cover) * 0.6));
};

/** What stops Save: a name, limits that hold the examples, sensible ranges. */
export const problemsOf = (p: TemplateProposal, r: Review): string[] => {
  const out: string[] = [];
  if (!r.name.trim()) out.push("Give the template a name.");
  if ([...r.summary].length > MAX_SUMMARY) out.push(`The one-line description is longer than ${MAX_SUMMARY} characters.`);
  const fw = p.limits === "full-width";
  for (const s of sectionsOf(p)) {
    for (const row of s.rows) {
      const f = row.fields[0];
      const max = rowMax(r, row);
      if (!rowKept(r, row) || max === undefined) continue;
      if (f.kind === "text") {
        const longest = Math.max(...row.fields.map((x) => lengthOf(exampleText(p, x), fw)));
        if (!(max >= longest)) out.push(`${rowLabel(r, row) || f.label}: the limit must hold its example (${Math.ceil(longest)}).`);
      }
      if (f.kind === "number" && !(max >= Math.max(...row.fields.map((x) => Number(x.example))))) out.push(`${rowLabel(r, row)}: the largest number must be at least ${f.example}.`);
      if (!rowLabel(r, row).trim()) out.push(`A field has no name (${f.label}).`);
    }
  }
  return out;
};

/** How many fields the template will have, and how many parts repeat or can be left out. */
export const countsOf = (p: TemplateProposal, r: Review): { fields: number; fixed: number; repeated: number; optional: number } => {
  const kept = p.fields.filter((f) => keptOf(r, f));
  return {
    fields: kept.length,
    fixed: p.fields.length - kept.length,
    repeated: p.groups.filter((g) => (r.groups[g.id]?.keep ?? g.keep) && groupHasFields(r, p, g)).length,
    optional: p.scenes.filter((s) => optionalOf(r, s)).length,
  };
};

/** The choices `save_as_template` takes: only what differs from the proposal, plus the texts. */
export const choicesOf = (p: TemplateProposal, r: Review, durations?: number[]): TemplateChoices => {
  const fields: NonNullable<TemplateChoices["fields"]> = {};
  const note = (id: string, patch: { keep?: boolean; label?: string; max?: number }) => (fields[id] = { ...fields[id], ...patch });
  for (const s of sectionsOf(p)) {
    for (const row of s.rows) {
      const kept = rowKept(r, row);
      const label = r.labels[row.key];
      const max = r.max[row.key];
      row.fields.forEach((f, k) => {
        if (kept !== f.keep) note(f.id, { keep: kept });
        if (label !== undefined && label.trim()) {
          // A repeated part's place keeps each item's scene in its label: "Tip 2: Headline".
          const full = row.group && f.position ? (f.spoken ? f.label : `${f.label.slice(0, Math.max(0, f.label.indexOf(": ")))}: ${label.trim()}`) : label.trim();
          if (full !== f.label) note(f.id, { label: full });
        }
        if (max !== undefined && max !== f.max) note(f.id, { max });
        void k;
      });
    }
  }
  const groups: NonNullable<TemplateChoices["groups"]> = {};
  for (const g of p.groups) {
    const at = r.groups[g.id];
    if (at && (at.keep !== g.keep || at.min !== g.min || at.max !== g.max)) groups[g.id] = { ...at };
  }
  return {
    name: r.name.trim(),
    summary: r.summary.trim(),
    description: r.description.trim(),
    posterMs: posterMsOf(p, r.cover, durations),
    ...(durations && durations.length === p.scenes.length ? { durationS: Math.max(1, Math.round(durations.reduce((a, b) => a + b, 0) / 1000)) } : {}),
    fields,
    groups,
    optional: p.scenes.filter((s) => optionalOf(r, s)).map((s) => s.id),
  };
};

/** The words for a field's kind on the review screen. */
export const kindLabel = (f: ProposedField): string =>
  f.spoken ? "Narration" : f.kind === "text" ? (f.alsoSpoken ? "Text, also spoken" : "Text") : f.kind === "number" ? "Number" : f.kind === "color" ? "Colour" : f.kind === "image" ? "Picture" : "Clip";

/** "Max 40 characters", "Up to 99", "" for files and colours. */
export const limitWord = (f: ProposedField): string => (f.kind === "text" ? "characters" : f.kind === "number" ? "at most" : "");
