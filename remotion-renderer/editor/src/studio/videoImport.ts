// "Import a video…": the review screen's logic, without React. The shell (video_import.rs) gives
// the scenes the analysis found and the rules' mapping; the person changes library scenes (a
// layout's scenes together), text and narration, drops scenes and picks a part; this holds those
// edits and turns them into what `video_import_create` takes. Asking Claude goes through
// `askModel`, which sends nothing unless the person's answer to the confirmation is yes.
import type { StudioApi } from "./api";
import type { ImportLibraryScene, ImportMapping, ImportModelPreview, ImportModelResult, ImportPart, ImportReview, ImportScene, ImportSceneEdit } from "./types";

/** One scene as it stands in the review. */
export type DraftScene = {
  n: number;
  template: string;
  values: Record<string, unknown>;
  /** null: not known (no narration unless the person writes one). */
  speech: string | null;
  dropped: boolean;
  /** The mapping the template and values came from (its flags: gap, left out, shortened). */
  mapping: ImportMapping;
};

export type Draft = { scenes: Record<number, DraftScene> };

export const initialDraft = (r: ImportReview): Draft => ({
  scenes: Object.fromEntries(
    r.scenes.map((s) => [
      s.n,
      {
        n: s.n,
        template: s.mapping.template,
        values: { ...s.mapping.values },
        speech: s.speech,
        dropped: false,
        mapping: s.mapping,
      },
    ]),
  ),
});

/** The scenes of part `part` (1-based; a short video has one part). */
export const scenesInPart = (r: ImportReview, part: number): ImportScene[] => {
  const p = r.parts.find((x) => x.part === part) ?? r.parts[0];
  if (!p) return r.scenes;
  return r.scenes.filter((s) => s.n >= p.first && s.n <= p.last);
};

/** A row of the list: a scene alone, or the scenes of one layout (changed together). */
export type Item = { kind: "scene"; n: number } | { kind: "group"; layout: string; scenes: number[] };

/** Scenes that share a layout in this part become one group (as the build makes them one scene
 *  master); a scene with highlighted rows stays alone, as it does in the build. Order: where the
 *  first scene of each is. */
export const itemsOf = (r: ImportReview, part: number): Item[] => {
  const scenes = scenesInPart(r, part);
  const shared = (s: ImportScene) => s.layout !== null && s.steps.length < 2;
  const count = new Map<string, number>();
  for (const s of scenes) if (shared(s)) count.set(s.layout!, (count.get(s.layout!) ?? 0) + 1);
  const out: Item[] = [];
  const groups = new Map<string, Item & { kind: "group" }>();
  for (const s of scenes) {
    if (shared(s) && (count.get(s.layout!) ?? 0) >= 2) {
      const g = groups.get(s.layout!);
      if (g) g.scenes.push(s.n);
      else {
        const made = {
          kind: "group" as const,
          layout: s.layout!,
          scenes: [s.n],
        };
        groups.set(s.layout!, made);
        out.push(made);
      }
    } else out.push({ kind: "scene", n: s.n });
  }
  return out;
};

/** A row of the scrolling list. */
export type Row = { kind: "scene"; n: number; member: boolean } | { kind: "group"; layout: string; scenes: number[]; open: boolean };

/** The list's rows: a group is one row, followed by its scenes when it is open. */
export const rowsOf = (items: Item[], open: ReadonlySet<string>): Row[] => {
  const out: Row[] = [];
  for (const it of items) {
    if (it.kind === "scene") out.push({ kind: "scene", n: it.n, member: false });
    else {
      const isOpen = open.has(it.layout);
      out.push({
        kind: "group",
        layout: it.layout,
        scenes: it.scenes,
        open: isOpen,
      });
      if (isOpen) for (const n of it.scenes) out.push({ kind: "scene", n, member: true });
    }
  }
  return out;
};

/** Which rows of a list of fixed-height rows to draw (with a few beyond the edges). */
export const windowOf = (scrollTop: number, height: number, rowHeight: number, count: number, overscan = 6): { start: number; end: number } => {
  const start = Math.max(0, Math.floor(scrollTop / rowHeight) - overscan);
  const end = Math.min(count, Math.ceil((scrollTop + height) / rowHeight) + overscan);
  return { start, end: Math.max(start, end) };
};

const update = (d: Draft, ns: number[], f: (s: DraftScene) => DraftScene): Draft => {
  const scenes = { ...d.scenes };
  for (const n of ns) if (scenes[n]) scenes[n] = f(scenes[n]);
  return { scenes };
};

/** New mappings from the shell (another library scene, or Claude's): template, values and flags. */
export const applyMappings = (d: Draft, maps: ImportMapping[]): Draft => {
  let out = d;
  for (const m of maps)
    out = update(out, [m.scene], (s) => ({
      ...s,
      template: m.template,
      values: { ...m.values },
      mapping: m,
    }));
  return out;
};

export const setValue = (d: Draft, n: number, slot: string, text: string): Draft => update(d, [n], (s) => ({ ...s, values: { ...s.values, [slot]: text } }));

/** The narration; null: unknown again. */
export const setSpeech = (d: Draft, n: number, text: string | null): Draft => update(d, [n], (s) => ({ ...s, speech: text }));

/** Drops scenes `ns`, or keeps them again when they are all dropped. */
export const toggleDropped = (d: Draft, ns: number[]): Draft => {
  const all = ns.every((n) => d.scenes[n]?.dropped);
  return update(d, ns, (s) => ({ ...s, dropped: !all }));
};

/** The scenes of an item. */
export const scenesOf = (it: Item | Row): number[] => (it.kind === "scene" ? [it.n] : it.scenes);

/** Every scene, as `video_import_create` and the model calls take them. */
export const editsOf = (d: Draft): ImportSceneEdit[] =>
  Object.values(d.scenes)
    .sort((a, b) => a.n - b.n)
    .map((s) => ({
      n: s.n,
      template: s.template,
      values: s.values,
      speech: s.speech,
      dropped: s.dropped,
    }));

/** What the person should look at in a scene. */
export type Flag = {
  kind: "left-out" | "shortened" | "uncertain" | "gap" | "speech-unknown" | "example" | "too-long";
  text: string;
};

export const flagsOf = (scene: ImportScene, s: DraftScene, lib: ImportLibraryScene | undefined): Flag[] => {
  const out: Flag[] = [];
  const m = s.mapping;
  if (m.gap) out.push({ kind: "gap", text: m.gap });
  if (m.leftOut.length)
    out.push({
      kind: "left-out",
      text: `Text left out: ${m.leftOut.join(" · ")}`,
    });
  for (const x of m.shortened) out.push({ kind: "shortened", text: `Shortened: ${x}` });
  for (const x of scene.uncertain) out.push({ kind: "uncertain", text: x });
  // A phonetic line (R5) is read badly by text recognition: check it where it is kept.
  const kept = new Set(Object.values(s.values).filter((v): v is string => typeof v === "string"));
  for (const t of scene.texts) if (t.phonetic && kept.has(t.text)) out.push({ kind: "uncertain", text: `Phonetic line read from the screen, often wrong: “${t.text}”` });
  if (s.speech === null)
    out.push({
      kind: "speech-unknown",
      text: "What is said is not known: no narration unless you write one",
    });
  for (const slot of lib?.slots ?? []) {
    const v = typeof s.values[slot.id] === "string" ? (s.values[slot.id] as string) : "";
    if (slot.required && !v.trim()) out.push({ kind: "example", text: `${slot.label} is empty` });
    if (slot.max !== null && [...v].length > slot.max)
      out.push({
        kind: "too-long",
        text: `${slot.label}: ${[...v].length} characters, at most ${slot.max} fit`,
      });
  }
  return out;
};

/** Short labels for the list's chips. */
export const FLAG_LABEL: Record<Flag["kind"], string> = {
  "left-out": "text left out",
  shortened: "shortened",
  uncertain: "check",
  gap: "library gap",
  "speech-unknown": "speech unknown",
  example: "empty field",
  "too-long": "too long",
};

/** The group's flags: every kind any of its scenes has, with how many have it. */
export const groupFlags = (r: ImportReview, d: Draft, ns: number[], lib: (id: string) => ImportLibraryScene | undefined): { kind: Flag["kind"]; count: number }[] => {
  const counts = new Map<Flag["kind"], number>();
  for (const n of ns) {
    const scene = r.scenes.find((s) => s.n === n);
    const s = d.scenes[n];
    if (!scene || !s) continue;
    const kinds = new Set(flagsOf(scene, s, lib(s.template)).map((f) => f.kind));
    for (const k of kinds) counts.set(k, (counts.get(k) ?? 0) + 1);
  }
  return [...counts].map(([kind, count]) => ({ kind, count }));
};

/** The main line of a scene, for its row. */
export const headline = (s: DraftScene, scene: ImportScene): string => {
  // The reference's title when it is still in a field, else the first field with text.
  const title = scene.texts.find((t) => t.role === "title")?.text;
  if (title && Object.values(s.values).includes(title)) return title;
  const labels = new Set(scene.texts.filter((t) => t.role === "label").map((t) => t.text));
  const texts = Object.values(s.values).filter((v): v is string => typeof v === "string" && !!v.trim() && !/^#[0-9a-f]{3,8}$/i.test(v));
  const first = texts.find((v) => !labels.has(v)) ?? texts[0];
  if (typeof first === "string") return first;
  return scene.texts[0]?.text ?? scene.speech ?? "(no text)";
};

export const clock = (ms: number): string => {
  const s = Math.round(ms / 1000);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
};

export const seconds = (ms: number): string => `${(ms / 1000).toFixed(ms < 10_000 ? 1 : 0)} s`;

export const partLabel = (p: ImportPart, of: number): string => `Part ${p.part} of ${of} · scenes ${p.first}–${p.last} · ${clock(p.durationMs)}`;

/** The project's name: the review's, with the part when there are several. */
export const projectName = (r: ImportReview, part: number): string => (r.parts.length > 1 ? `${r.name} (part ${part} of ${r.parts.length})` : r.name);

/** Kept scenes of a part and their length. */
export const partSummary = (r: ImportReview, d: Draft, part: number): { kept: number; dropped: number; durationMs: number } => {
  const scenes = scenesInPart(r, part);
  const kept = scenes.filter((s) => !d.scenes[s.n]?.dropped);
  return {
    kept: kept.length,
    dropped: scenes.length - kept.length,
    durationMs: kept.reduce((t, s) => t + Math.max(1000, s.durationMs), 0),
  };
};

/** How far the analysis is, 0..1, from the stage and its count (null: no way to tell). */
export const STAGES = ["frames", "shots", "text", "speech", "music", "outline"] as const;
export const STAGE_LABEL: Record<string, string> = {
  frames: "Reading the frames",
  shots: "Finding the shots",
  text: "Reading the text on screen",
  speech: "Recognizing speech",
  music: "Listening for a beat",
  outline: "Making the list of scenes",
};
export const stageIndex = (stage: string): number => Math.max(0, STAGES.indexOf(stage as (typeof STAGES)[number]));

/**
 * Asks Claude to map the scenes, the only way the dialog does it: the preview (free) is shown to
 * the person through `confirm`, and only a `true` from it sends the very text shown. Resolves to
 * null when the person said no (nothing was sent).
 */
export const askModel = async (
  api: Pick<StudioApi, "videoImportModelPreview" | "videoImportModelMap">,
  review: string,
  d: Draft,
  confirm: (preview: ImportModelPreview) => Promise<boolean>,
): Promise<{
  preview: ImportModelPreview;
  result: ImportModelResult;
} | null> => {
  const edits = editsOf(d);
  const preview = await api.videoImportModelPreview(review, edits);
  const yes = await confirm(preview);
  if (yes !== true || !preview.keyPresent) return null;
  const result = await api.videoImportModelMap(review, edits, preview.message);
  return { preview, result };
};

/** Claude's answer in the draft: its mappings where it worked; the draft unchanged when it failed. */
export const withModelResult = (d: Draft, res: ImportModelResult): Draft => (res.ok ? applyMappings(d, res.mappings) : d);
