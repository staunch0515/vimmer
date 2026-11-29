// The scene library in the mocked desktop shell (app-dev.tsx): the real shipped scene templates
// (sceneCatalog.generated.ts) and what `scene_templates.rs` does with them, enough for the mock:
// the fitting rule (vimmer-storyboard `scene_template::fit`), filling, dropping what was left
// empty, a free id. The shell is the authority; this follows it for clicking through the editor.
import { shippedScenes } from "./sceneCatalog.generated";
import type { FilledScene, SceneFit, SceneFormat, SceneLibrary, SceneTemplateInfo, TemplateSlot, TemplateValues } from "./types";

type Json = any;

type Meta = { id: string; name: string; summary: string; description: string; category: string; formats: string[]; look: string; slots: unknown[]; own_colors?: Record<string, string>; fixed_colors?: boolean };
type Variant = { scene: Json; thumb: string | null; preview: string | null; still?: Json };
export type FakeSceneEntry = { meta: Meta; landscape?: Variant; portrait?: Variant; mine?: boolean };
type Entry = FakeSceneEntry;

const entries = shippedScenes as unknown as Entry[];

// "My scenes" in the mock: what "Save to my library" saved (fakeSaveScene.ts), and whether a broken
// folder is shown there.
let mineEntries: Entry[] = [];
let mineProblems: { folder: string; why: string }[] = [];
export const fakeMine = {
  add: (e: Entry) => {
    mineEntries = [...mineEntries, { ...e, mine: true }].sort((a, b) => a.meta.name.localeCompare(b.meta.name));
  },
  ids: () => mineEntries.map((e) => e.meta.id),
  find: (id: string) => mineEntries.find((e) => `my:${e.meta.id}` === id),
  rename: (id: string, name: string) => {
    const e = mineEntries.find((x) => `my:${x.meta.id}` === id);
    if (!e) throw new Error("Only your own scenes can be renamed.");
    if (!name.trim()) throw new Error("A scene needs a name.");
    e.meta = { ...e.meta, name: name.trim() };
    return info(e);
  },
  remove: (id: string) => {
    if (!mineEntries.some((x) => `my:${x.meta.id}` === id)) throw new Error("Only your own scenes can be deleted.");
    mineEntries = mineEntries.filter((x) => `my:${x.meta.id}` !== id);
  },
  setProblems: (p: { folder: string; why: string }[]) => {
    mineProblems = p;
  },
};

const info = (e: Entry): SceneTemplateInfo => ({
  id: e.meta.id,
  name: e.meta.name,
  summary: e.meta.summary,
  description: e.meta.description,
  category: e.meta.category,
  look: e.meta.look as "dark" | "light",
  slots: e.meta.slots as TemplateSlot[],
  formats: Object.fromEntries(
    (["landscape", "portrait"] as const)
      .filter((f) => e[f])
      .map((f) => [f, { durationMs: e[f]!.scene.duration_ms as number, thumb: e[f]!.thumb, preview: e[f]!.preview, ...(e[f]!.still ? { still: e[f]!.still } : {}) }]),
  ),
  ...(e.mine ? { id: `my:${e.meta.id}`, mine: true, category: "My scenes", dir: "/" } : {}),
  ...(e.meta.fixed_colors ? { fixedColors: true } : {}),
});

/** Every shipped scene template, as `scene_library` lists them. A test checks none is missing. */
export const fakeSceneTemplates: SceneTemplateInfo[] = entries.map(info);

// ---- colors ------------------------------------------------------------------------------------

const rgba = (hex: string): [number, number, number, number] | null => {
  const m = /^#([0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$/i.exec(hex ?? "");
  if (!m) return null;
  const h = m[1].length === 3 ? [...m[1]].map((c) => c + c).join("") : m[1];
  return [0, 2, 4, 6].map((i) => (i < h.length ? parseInt(h.slice(i, i + 2), 16) : 255)) as [number, number, number, number];
};
const lum = (c: number[]) => {
  const f = (v: number) => ((v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
  return 0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2]);
};
const contrast = (a: number[], b: number[]) => {
  const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
};
const hex = (c: number[]) => "#" + c.slice(0, 3).map((v) => Math.round(v).toString(16).padStart(2, "0")).join("");
const over = (top: number[], under: number[]) => under.map((u, i) => top[i] * (top[3] / 255) + u * (1 - top[3] / 255));
export const readable = (color: number[], on: number[][], toward: number[], min: number): string => {
  for (let step = 0; step <= 20; step++) {
    const c = color.slice(0, 3).map((v, i) => Math.round(v * (1 - step / 20) + toward[i] * (step / 20)));
    if (on.every((b) => contrast(c, b) >= min)) return hex(c);
  }
  return hex(toward);
};

export const PALETTES = {
  dark: { bg: "#0b0b12", ink: "#fafafa", soft: "#d4d4d8", faint: "#a1a1aa", surface: "#ffffff0f", edge: "#ffffff26" },
  light: { bg: "#f4efe6", ink: "#161412", soft: "#4f4943", faint: "#6b635b", surface: "#ffffffb8", edge: "#1614121f" },
};

// ---- fitting -----------------------------------------------------------------------------------

const drawnBackground = (scene: Json): string | null => {
  const full = (l: Json) => (l.x ?? 0) <= 0.01 && (l.y ?? 0) <= 0.01 && (l.width ?? 0) >= 0.99 && (l.height ?? 0) >= 0.99 && l.anchor !== "center";
  const found = (scene.layers ?? [])
    .filter((l: Json) => l.kind === "shape" && (!l.shape || l.shape === "rect") && full(l) && (l.opacity ?? 1) >= 0.95 && !l.start_ms && !l.enter)
    .filter((l: Json) => (rgba(l.fill)?.[3] ?? 0) >= 242)
    .sort((a: Json, b: Json) => (a.z ?? 0) - (b.z ?? 0));
  return found[0]?.fill ?? null;
};

const sceneBackground = (scene: Json, brandBg: string | null): [string, boolean] | null => {
  const drawn = drawnBackground(scene);
  if (drawn) return [drawn, true];
  const picture = (scene.layers ?? []).some((l: Json) => (l.kind === "image" || l.kind === "video") && l.width >= 0.99 && l.height >= 0.99);
  if (scene.image || scene.video || picture) return null;
  return [brandBg ?? "#09090b", false];
};

const videoAccent = (t: Json): string | null => {
  const counts = new Map<string, number>();
  for (const s of t.scenes ?? [])
    for (const l of s.layers ?? []) {
      // A card covering a quarter of the frame or more is a surface, not an accent.
      if ((l.opacity ?? 1) < 0.5 || drawnBackground({ layers: [l] }) || (l.kind === "shape" && (l.width ?? 0) * (l.height ?? 0) >= 0.25)) continue;
      for (const key of ["fill", "stroke", "color"]) {
        const c = rgba(l[key]);
        if (!c || c[3] < 128) continue;
        const [r, g, b] = c.map((v) => v / 255);
        const max = Math.max(r, g, b), min = Math.min(r, g, b), light = (max + min) / 2;
        const sat = max === min ? 0 : (max - min) / (1 - Math.abs(2 * light - 1));
        if (sat < 0.35 || light < 0.2 || light > 0.85) continue;
        const k = (l[key] as string).toLowerCase().slice(0, 7);
        counts.set(k, (counts.get(k) ?? 0) + 1);
      }
    }
  let best: string | null = null;
  let n = 0;
  for (const [k, v] of counts) if (v > n) [best, n] = [k, v];
  return best;
};

export const fakeFit = (t: Json, after: number | null): SceneFit => {
  const colors = t.brand?.colors ?? {};
  const brand = (k: string): string | null => (rgba(colors[k]) ? colors[k] : null);
  const scenes: Json[] = t.scenes ?? [];
  const fit: SceneFit = { bg: null, bgFrom: null, ink: brand("text"), soft: brand("muted_text"), accent: null, accentFrom: null };
  const at = Math.min(after ?? scenes.length - 1, scenes.length - 1);
  const order: number[] = [];
  for (let d = 0; d < scenes.length * 2; d++) {
    const i = d % 2 === 0 ? at - d / 2 : at + 1 + (d - 1) / 2;
    if (i >= 0 && i < scenes.length && !order.includes(i)) order.push(i);
  }
  for (const i of order) {
    const found = sceneBackground(scenes[i], brand("background"));
    if (found) {
      fit.bg = found[0];
      fit.bgFrom = found[1] ? scenes[i].id : brand("background") ? "brand" : "frame";
      break;
    }
  }
  if (!fit.bg && brand("background")) [fit.bg, fit.bgFrom] = [brand("background"), "brand"];
  const primary = brand("primary");
  const used = videoAccent(t);
  if (primary) [fit.accent, fit.accentFrom] = [primary, "brand"];
  else if (used) [fit.accent, fit.accentFrom] = [used, "video"];
  return fit;
};

// ---- filling -----------------------------------------------------------------------------------

const formatOf = (t: Json): SceneFormat => ((t.resolution?.height ?? 0) > (t.resolution?.width ?? 1) ? "portrait" : "landscape");

export const fakeSceneLibrary = (timelineJson: string, after: number | null): SceneLibrary => {
  const t = JSON.parse(timelineJson);
  return { templates: [...fakeSceneTemplates, ...mineEntries.map(info)], format: formatOf(t), fit: fakeFit(t, after), problems: mineProblems, mine: "/Users/you/Documents/Vimmer/My scenes" };
};

export const fakeFillScene = (timelineJson: string, templateId: string, values: TemplateValues, after: number | null, asMaster = false): Omit<FilledScene, "copied"> & { files: string[] } => {
  const t = JSON.parse(timelineJson);
  const format = formatOf(t);
  const e = entries.find((x) => x.meta.id === templateId) ?? fakeMine.find(templateId);
  if (!e) throw new Error(`\`${templateId}\` is not a scene template`);
  const variant = e[format];
  if (!variant) throw new Error(`template \`${templateId}\`: it has no ${format} version`);
  const slots = e.meta.slots as TemplateSlot[];
  const fit = fakeFit(t, after);
  const resolved: Record<string, string | number> = {};
  for (const s of slots) {
    const given = values[s.id];
    const blank = given === undefined || (typeof given === "string" && given.trim() === "");
    let v: string | number = blank ? (s.id === "accent_color" && fit.accent ? fit.accent : s.example) : given;
    if (blank && s.required === false && typeof given === "string") v = "";
    if (s.kind === "text" && s.max && [...String(v)].length > s.max) throw new Error(`${s.label}: is ${[...String(v)].length} characters; at most ${s.max} fit`);
    resolved[s.id] = typeof v === "string" ? v.trim() : v;
  }
  const bgRgb = fit.bg ? rgba(fit.bg) : null;
  const look = bgRgb ? (contrast([255, 255, 255], bgRgb) >= contrast([0, 0, 0], bgRgb) ? "dark" : "light") : (e.meta.look as "dark" | "light");
  const p: Record<string, string> = { ...PALETTES[look] };
  if (fit.bg && bgRgb) {
    p.bg = fit.bg;
    if (fit.ink && contrast(rgba(fit.ink)!, bgRgb) >= 4.5) p.ink = fit.ink;
    if (fit.soft && contrast(rgba(fit.soft)!, bgRgb) >= 4.5) p.soft = fit.soft;
  }
  const accent = String(resolved.accent_color ?? "#6366f1");
  const a = rgba(accent) ?? [99, 102, 241, 255];
  const under = rgba(p.bg)!;
  const card = over(rgba(p.surface)!, under);
  const toward = look === "dark" ? [255, 255, 255] : [0, 0, 0];
  p.on_accent = contrast([255, 255, 255], a) >= 3 ? "#ffffff" : "#161412";
  p.accent_text = readable(a, [under, card], toward, 4.5);
  p.accent_big = readable(a, [under, card], toward, 3);
  // A scene the user saved: its own colours in a video of its own look, where they read.
  const own = e.meta.own_colors;
  if (own) {
    const bgNow = rgba(p.bg)!;
    if (look === e.meta.look) {
      for (const k of ["ink", "soft", "faint"]) if (own[k] && contrast(rgba(own[k])!, bgNow) >= 3) p[k] = own[k];
      for (const k of ["surface", "edge"]) if (own[k]) p[k] = own[k];
      if (own.accent && own.accent.toLowerCase() === accent.toLowerCase().slice(0, 7)) for (const k of ["accent_text", "accent_big"]) if (own[k]) p[k] = own[k];
    }
    if (own.on_accent && contrast(rgba(own.on_accent)!, a) >= 3) p.on_accent = own.on_accent;
  }
  for (const [k, v] of Object.entries(p)) resolved[`look.${k}`] = v;
  // Its other colours of a role (`ink.2`): its own in a video of its own look; here, simply the
  // role's colour on the other look (the shell keeps them apart; see scene_template::variant_colors).
  if (own)
    for (const [k, v] of Object.entries(own))
      if (k.includes(".")) {
        const name = k.split(".")[0];
        resolved[`look.${k}`] = look === e.meta.look ? v : name === "accent" ? accent : (p[name] ?? v);
      }
  const walkWith = (map: Record<string, string | number>) => {
    const walk = (v: Json): Json => {
      if (typeof v === "string") {
        const whole = /^\s*\{\{\s*([\w.]+)\s*\}\}\s*$/.exec(v);
        if (whole && whole[1] in map) return map[whole[1]];
        return v.replace(/\{\{\s*([\w.]+)\s*\}\}/g, (_m, id: string) => String(map[id] ?? ""));
      }
      if (Array.isArray(v)) return v.map(walk);
      if (v && typeof v === "object") return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, walk(x)]));
      return v;
    };
    return walk;
  };
  const files = slots.filter((s) => s.kind === "image" && String(resolved[s.id]) === String(s.example)).map((s) => String(s.example));
  if (asMaster) {
    // As the shell does: the look and the accent put in, every other slot left as `[[slot]]`.
    const content = slots.filter((s) => s.id !== "accent_color");
    const keep = { ...resolved };
    for (const s of content) keep[s.id] = `[[${s.id}]]`;
    const { id: _id, ...def } = walkWith(keep)(variant.scene);
    const masters = new Set<string>((t.components?.scenes ?? []).map((m: Json) => m.id));
    let mid = e.meta.id;
    for (let n = 2; masters.has(mid); n++) mid = `${e.meta.id}-${n}`;
    const taken = new Set((t.scenes ?? []).map((s: Json) => s.id));
    let sid = mid;
    for (let n = 2; taken.has(sid); n++) sid = `${mid}-${n}`;
    const master = { id: mid, name: e.meta.name, slots: content, scene: def };
    return { scene: { id: sid, master: mid, values: Object.fromEntries(content.map((s) => [s.id, resolved[s.id]])) }, master, look, accent, files };
  }
  const scene = walkWith(resolved)(variant.scene);
  scene.layers = (scene.layers ?? []).filter((l: Json) => !(l.kind === "text" && typeof l.text === "string" && l.text.trim() === ""));
  if (typeof scene.narration?.text === "string" && scene.narration.text.trim() === "") delete scene.narration;
  const taken = new Set((t.scenes ?? []).map((s: Json) => s.id));
  let id = e.meta.id;
  for (let n = 2; taken.has(id); n++) id = `${e.meta.id}-${n}`;
  scene.id = id;
  return { scene, look, accent, files };
};

