// Save to my library: the review's logic (SaveSceneDialog.tsx), kept free of React so it is
// tested on its own (test/studio-save-scene.test.ts).
//
// The shell proposes (vimmer-storyboard `scene_save`): the fields, a role for every colour, and
// whether the colours follow the video the scene joins or stay as they are. For each place of a
// colour the proposal says what it becomes on a contrasting look under every role, so the review
// redraws its "In another video" picture at once when the user changes a role, with no call to
// the shell, and checks here that every text still reads there.
import type { ColorProposal, ColorRole, ProposedField, SceneSaveChoices, SceneSaveProposal } from "./types";

export const MAX_NAME = 40;
export const MAX_SUMMARY = 90;

/** The roles as the review names them, in the order it offers them. */
export const ROLE_LABELS: Record<ColorRole, string> = {
  background: "Background",
  text: "Main text",
  secondary: "Secondary text",
  accent: "Accent",
  on_accent: "Text on the accent",
  panel: "Card or line",
  keep: "Keep this colour",
};

/** What a role does, for its tooltip. */
export const ROLE_HINTS: Record<ColorRole, string> = {
  background: "Becomes the background of the video it joins.",
  text: "Becomes the video's main text colour: light on dark, dark on light.",
  secondary: "Becomes the video's quieter text colour.",
  accent: "Becomes the video's accent colour (or the one you type when you insert it).",
  on_accent: "Becomes white or near-black, whichever reads on the accent.",
  panel: "Becomes a see-through card or line that suits the background.",
  keep: "Stays exactly this colour in every video.",
};

/** The user's edits. */
export type SceneReview = {
  name: string;
  summary: string;
  /** Field id: a field (true) or fixed (false). */
  keep: Record<string, boolean>;
  labels: Record<string, string>;
  /** Colour: its role. */
  roles: Record<string, ColorRole>;
  /** The colours follow the video (else the scene keeps its own). */
  adapt: boolean;
};

export const sceneReviewOf = (p: SceneSaveProposal): SceneReview => ({
  name: p.name,
  summary: p.summary,
  keep: {},
  labels: {},
  roles: Object.fromEntries(p.colors.map((c) => [c.color, c.role])),
  adapt: p.adapt,
});

export const roleOf = (r: SceneReview, c: ColorProposal): ColorRole => r.roles[c.color] ?? c.role;
export const fieldKept = (r: SceneReview, f: ProposedField): boolean => r.keep[f.id] ?? f.keep;
export const fieldLabel = (r: SceneReview, f: ProposedField): string => r.labels[f.id] ?? f.label;

export const setRole = (r: SceneReview, color: string, role: ColorRole): SceneReview => ({ ...r, roles: { ...r.roles, [color]: role } });
export const setAdapt = (r: SceneReview, adapt: boolean): SceneReview => ({ ...r, adapt });
export const setFieldKept = (r: SceneReview, id: string, keep: boolean): SceneReview => ({ ...r, keep: { ...r.keep, [id]: keep } });
export const setFieldLabel = (r: SceneReview, id: string, label: string): SceneReview => ({ ...r, labels: { ...r.labels, [id]: label } });

/** What changed from the proposal, as the shell takes it (`SceneChoices`). */
export const sceneChoicesOf = (p: SceneSaveProposal, r: SceneReview): SceneSaveChoices => {
  const c: SceneSaveChoices = {};
  if (r.name.trim() && r.name.trim() !== p.name) c.name = r.name.trim();
  if (r.summary.trim() && r.summary.trim() !== p.summary) c.summary = r.summary.trim();
  const fields: NonNullable<SceneSaveChoices["fields"]> = {};
  for (const f of p.fields) {
    const keep = r.keep[f.id];
    const label = r.labels[f.id]?.trim();
    if ((keep !== undefined && keep !== f.keep) || (label && label !== f.label)) {
      fields[f.id] = { ...(keep !== undefined && keep !== f.keep ? { keep } : {}), ...(label && label !== f.label ? { label } : {}) };
    }
  }
  if (Object.keys(fields).length) c.fields = fields;
  const colors: Record<string, ColorRole> = {};
  for (const col of p.colors) {
    const role = r.roles[col.color];
    if (role && role !== col.role) colors[col.color] = role;
  }
  if (Object.keys(colors).length) c.colors = colors;
  if (r.adapt !== p.adapt) c.adapt = r.adapt;
  return c;
};

/** Why the review cannot save yet (empty: it can). */
export const sceneProblemsOf = (r: SceneReview): string[] => {
  const out: string[] = [];
  if (!r.name.trim()) out.push("The scene needs a name.");
  if ([...r.name.trim()].length > MAX_NAME) out.push(`The name is longer than ${MAX_NAME} characters.`);
  if ([...r.summary.trim()].length > MAX_SUMMARY) out.push(`The line on its card is longer than ${MAX_SUMMARY} characters.`);
  return out;
};

// ---- the contrasting look -------------------------------------------------------------------

type Json = any;

const setAt = (v: Json, pointer: string, value: unknown) => {
  const keys = pointer.split("/").slice(1).map((k) => k.replace(/~1/g, "/").replace(/~0/g, "~"));
  let at = v;
  for (const k of keys.slice(0, -1)) {
    if (at == null) return;
    at = at[k];
  }
  if (at != null) at[keys[keys.length - 1]] = value;
};

const getAt = (v: Json, pointer: string): unknown => {
  let at = v;
  for (const k of pointer.split("/").slice(1).map((x) => x.replace(/~1/g, "/").replace(/~0/g, "~"))) {
    if (at == null) return undefined;
    at = at[k];
  }
  return at;
};

/** The scene on the contrasting look with the review's roles (unchanged when it keeps its colours). */
export const contrastScene = (p: SceneSaveProposal, r: SceneReview): Json => {
  const scene = structuredClone(p.scene);
  if (!r.adapt) return scene;
  for (const c of p.colors) {
    const role = roleOf(r, c);
    for (const s of c.sites) setAt(scene, s.place, s.contrast[role]);
  }
  return scene;
};

/** A one-scene video of the contrasting look (its accent the brand's, another font), for the
 *  review's "In another video" picture. Its files are the project's. */
export const contrastTimeline = (p: SceneSaveProposal, r: SceneReview, resolution: { width: number; height: number }, fps = 30): Json => {
  const { transition_in: _t, ...scene } = contrastScene(p, r);
  void _t;
  const font = p.contrast.font ? { heading: { family: p.contrast.font }, body: { family: p.contrast.font } } : undefined;
  return {
    fps,
    resolution,
    subtitles: [],
    brand: { colors: { primary: p.contrast.accent, background: p.contrast.bg }, ...(font ? { fonts: font } : {}) },
    scenes: [{ ...scene, narration: undefined }],
  };
};

// ---- reading ----------------------------------------------------------------------------------

export const rgba = (hex: string): [number, number, number, number] | null => {
  const m = /^#([0-9a-f]{3,8})$/i.exec(hex.trim());
  if (!m) return null;
  let h = m[1];
  if (h.length === 3 || h.length === 4) h = [...h].map((c) => c + c).join("");
  if (h.length !== 6 && h.length !== 8) return null;
  const n = (i: number) => parseInt(h.slice(i, i + 2), 16);
  return [n(0), n(2), n(4), h.length === 8 ? n(6) : 255];
};

const lum = (c: number[]) => {
  const f = (v: number) => {
    const x = v / 255;
    return x <= 0.03928 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2]);
};

export const contrastRatio = (a: number[], b: number[]): number => {
  const [x, y] = [lum(a), lum(b)];
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
};

/** A colour seen over `under` (its alpha mixed in). */
export const seen = (hex: string, under: number[]): number[] => {
  const c = rgba(hex);
  if (!c) return under;
  const a = c[3] / 255;
  return [0, 1, 2].map((i) => Math.round(c[i] * a + under[i] * (1 - a)));
};

export type Unreadable = { layer: string; place: string; contrast: number; needs: number };

/** The texts that would not read on the contrasting look with the review's roles but read in the
 *  scene as it is (4.5:1, 3:1 for large text; text over a picture is not judged). */
export const unreadableOnContrast = (p: SceneSaveProposal, r: SceneReview): Unreadable[] => {
  const after = contrastScene(p, r);
  const valueIn = (scene: Json, place: string) => String(getAt(scene, place) ?? "");
  const check = (scene: Json, bg: string) => {
    const bgRgb = rgba(bg)?.slice(0, 3) ?? [0, 0, 0];
    const out: Unreadable[] = [];
    for (const c of p.colors) {
      for (const s of c.sites) {
        if (s.kind !== "text" || s.overPicture) continue;
        const under = s.behind ? seen(valueIn(scene, s.behind), bgRgb) : bgRgb;
        const k = contrastRatio(seen(valueIn(scene, s.place), under), under);
        const needs = s.big ? 3 : 4.5;
        if (k + 1e-9 < needs) out.push({ layer: s.layer, place: s.place, contrast: Math.round(k * 100) / 100, needs });
      }
    }
    return out;
  };
  const bgOf = (scene: Json, fallback: string) => {
    const bg = (scene.layers ?? []).find((l: Json) => l.kind === "shape" && (l.x ?? 0) <= 0.01 && (l.y ?? 0) <= 0.01 && (l.width ?? 0) >= 0.99 && (l.height ?? 0) >= 0.99);
    return typeof bg?.fill === "string" ? bg.fill : fallback;
  };
  const before = new Set(check(p.scene, bgOf(p.scene, p.own.bg)).map((u) => u.place));
  return check(after, bgOf(after, p.contrast.bg)).filter((u) => !before.has(u.place));
};

/** The text of a layer of the scene, for a warning. */
export const layerText = (p: SceneSaveProposal, layerId: string): string => {
  const l = ((p.scene as Json).layers ?? []).find((x: Json) => x.id === layerId);
  const t = l?.text ?? l?.title ?? l?.label ?? (typeof l?.to === "number" ? String(l.to) : layerId);
  return String(t).length > 30 ? `${String(t).slice(0, 29)}…` : String(t);
};

/** "light" / "dark": the contrasting look, as the review says it. */
export const contrastName = (p: SceneSaveProposal): string => (p.contrast.look === "light" ? "light" : "dark");

/** One line on what the colours will do. */
export const colorsLine = (p: SceneSaveProposal, r: SceneReview): string =>
  r.adapt
    ? `Inserted into another video, its background, text and accent take that video's colours. The picture on the right shows it in a ${contrastName(p)} video with another accent and font.`
    : "It keeps its own colours wherever it goes (fonts still follow the video). Use it in videos that look like this one.";

/** The colours as the review lists them: the visible ones first. */
export const colorsShown = (p: SceneSaveProposal): ColorProposal[] =>
  [...p.colors].sort((a, b) => Number(b.text || b.area >= 0.02) - Number(a.text || a.area >= 0.02) || b.area - a.area);
