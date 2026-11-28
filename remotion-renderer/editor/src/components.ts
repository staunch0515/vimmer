// Components in the editor: shared layers and scene masters (docs/组件设计-共用图层与场景母版.md).
//
// The document keeps every scene materialized: an instance's fields and layers, and each shared
// layer in the scenes it shows in, are written out as ordinary content, so every editor operation
// (inspector, canvas, keyframes, the timeline) works on them unchanged. After each edit:
//
// 1. `absorb` finds what the edit changed in derived content and writes it back to its source,
//    in the scope the user chose: the definition (every scene, the master) or this scene only
//    (`per_scene`, the instance's `overrides`). A field bound to a master slot (`"[[quote]]"`,
//    or a text around one, `"“[[quote]]”"`) changes the instance's value instead.
// 2. `materialize` derives everything again from the definitions: the same rules as
//    vimmer-dsl/src/components.rs (checked against fixtures/components/basic.json by both).
//
// Pure except the small scope store (a per-session choice, like other editor preferences);
// unit-tested in test/editor-components.test.ts.
import type { Components, Layer, MasterSlot, Scene, SceneMaster, SceneOverrides, SharedLayer, ShowIn, VideoTimeline } from "../../src/types/timeline";

export const SLOT_OPEN = "[[";
export const SLOT_CLOSE = "]]";
const DEFAULT_TEXT_MAX = 200;

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => !!v && typeof v === "object" && !Array.isArray(v);
const clone = <T>(v: T): T => (v === undefined ? v : (JSON.parse(JSON.stringify(v)) as T));
const same = (a: unknown, b: unknown): boolean => JSON.stringify(a) === JSON.stringify(b);

// ---- filling ---------------------------------------------------------------------------------

/** Every `[[id]]` in `text`, in order. */
export const slotRefs = (text: string): string[] => {
  const out: string[] = [];
  let rest = text;
  for (;;) {
    const start = rest.indexOf(SLOT_OPEN);
    if (start < 0) break;
    const after = rest.slice(start + 2);
    const end = after.indexOf(SLOT_CLOSE);
    if (end < 0) break;
    out.push(after.slice(0, end).trim());
    rest = after.slice(end + 2);
  }
  return out;
};

/**
 * The value of placeholder `key`: a slot or a position (`@n`, `@count`, `@i`, `@count.<master>`),
 * with an optional zero padding written `|00` (`[[@n|00]]` is "03" for the third).
 */
const lookup = (values: Obj, key: string): unknown => {
  const bar = key.indexOf("|");
  const name = (bar < 0 ? key : key.slice(0, bar)).trim();
  const pad = bar < 0 ? 0 : key.slice(bar + 1).trim().length;
  const v = values[name];
  if (!pad || typeof v !== "number") return v;
  return String(Math.round(v)).padStart(pad, "0");
};

/** Whether `r` (a placeholder, padding included) is a position: `@n`, `@count`, `@i` or `@count.<master>`. */
export const isPosition = (r: string, masters: Set<string>): boolean => {
  const name = r.split("|")[0].trim();
  return name === "@n" || name === "@count" || name === "@i" || (name.startsWith("@count.") && masters.has(name.slice(7)));
};

/** Whether `id` is a copy of repeated layer `base` (`seg-2` of `seg`). */
const copyOf = (id: string, base: string): boolean => id.startsWith(`${base}-`) && /^\d+$/.test(id.slice(base.length + 1));

/** `v` with each `{"$step": {before, at, after}}` replaced by the entry for copy `i` in instance `n` (missing: none). */
const stepped = (v: unknown, i: number, n: number): unknown => {
  if (isObj(v) && "$step" in v) {
    const pick = (v.$step as Obj)[i < n ? "before" : i === n ? "at" : "after"];
    return pick === undefined ? undefined : stepped(pick, i, n);
  }
  if (Array.isArray(v)) return v.map((x) => stepped(x, i, n)).filter((x) => x !== undefined);
  if (isObj(v)) return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, stepped(x, i, n)] as const).filter(([, x]) => x !== undefined));
  return v;
};

const round6 = (x: number): number => Math.round(x * 1e6) / 1e6;

/**
 * `v` with each `{"$along": {from, to, at: "start" | "end"}}` replaced by the number that far
 * along the video for scene `k` of `n` (each scene an equal share): `(k-1)/n` of the way at its
 * start, `k/n` at its end. A bar across the whole video.
 */
const along = (v: unknown, k: number, n: number): unknown => {
  if (isObj(v) && isObj(v.$along)) {
    const a = v.$along;
    const from = typeof a.from === "number" ? a.from : 0;
    const to = typeof a.to === "number" ? a.to : 1;
    const done = a.at === "end" ? k : Math.max(0, k - 1);
    return round6(from + (to - from) * (n ? done / n : 0));
  }
  if (Array.isArray(v)) return v.map((x) => along(x, k, n));
  if (isObj(v)) return Object.fromEntries(Object.entries(v).map(([key, x]) => [key, along(x, k, n)]));
  return v;
};

/** Whether `v` holds an `$along` (a number by the scene's place in the video). */
export const hasAlong = (v: unknown): boolean =>
  Array.isArray(v) ? v.some(hasAlong) : isObj(v) ? "$along" in v || Object.values(v).some(hasAlong) : false;

/** A master layer with `$each: {x: [left, right], gap}`: `count` copies side by side (ids `<id>-1`…), else itself. */
const repeated = (layer: Obj, count: number, n: number): Obj[] => {
  const each = layer.$each;
  if (!isObj(each)) return [layer];
  const x = each.x as number[] | undefined;
  if (!Array.isArray(x) || typeof x[0] !== "number" || typeof x[1] !== "number") return [layer];
  const gap = typeof each.gap === "number" ? each.gap : 0;
  const width = count ? (x[1] - x[0] - gap * (count - 1)) / count : 0;
  if (count && width <= 0) return [layer];
  const out: Obj[] = [];
  for (let i = 1; i <= count; i++) {
    const copy = stepped(layer, i, n) as Obj;
    delete copy.$each;
    copy.id = `${String(layer.id)}-${i}`;
    copy.x = round6(x[0] + (i - 1) * (width + gap));
    copy.width = round6(width);
    out.push(fill(copy, { "@i": i }) as Obj);
  }
  return out;
};

/** `v` with every `[[id]]` replaced (a string that is only one placeholder takes the value itself). */
export const fill = (v: unknown, values: Obj): unknown => {
  if (typeof v === "string") {
    const t = v.trim();
    if (t.startsWith(SLOT_OPEN) && t.endsWith(SLOT_CLOSE)) {
      const id = t.slice(2, -2);
      if (!id.includes(SLOT_OPEN) && !id.includes(SLOT_CLOSE)) {
        const value = lookup(values, id);
        if (value !== undefined && value !== null) return value;
      }
    }
    let out = "";
    let rest = v;
    for (;;) {
      const start = rest.indexOf(SLOT_OPEN);
      if (start < 0) break;
      const after = rest.slice(start + 2);
      const end = after.indexOf(SLOT_CLOSE);
      if (end < 0) break;
      out += rest.slice(0, start);
      const value = lookup(values, after.slice(0, end));
      out += value === undefined || value === null ? rest.slice(start, start + 2 + end + 2) : typeof value === "string" ? value : JSON.stringify(value);
      rest = after.slice(end + 2);
    }
    return out + rest;
  }
  if (Array.isArray(v)) return v.map((i) => fill(i, values));
  if (isObj(v)) return Object.fromEntries(Object.entries(v).map(([k, i]) => [k, fill(i, values)]));
  return v;
};

/** Each slot's value: the instance's, else the example; a blank text takes the example unless optional. */
export const slotValues = (master: SceneMaster, given: Obj | undefined): Obj => {
  const out: Obj = {};
  for (const slot of master.slots ?? []) {
    const g = given?.[slot.id];
    let v: unknown = g;
    if (g === undefined || g === null) v = slot.example;
    else if (typeof g === "string" && g.trim() === "") v = slot.required === false ? "" : slot.example;
    else if (typeof g === "string" && slot.kind === "number") {
      const n = Number(g.trim().replace(/,/g, ""));
      v = Number.isFinite(n) ? n : slot.example;
    }
    out[slot.id] = v;
  }
  return out;
};

const isColor = (s: string) => /^#([0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$/i.test(s);
const isSafePath = (s: string) => !!s && !s.startsWith("/") && !s.startsWith("~") && !s.includes("..") && !s.includes("\\") && !s.includes("://");

/** Why `value` does not fit `slot`, or null (same messages as the Rust check). */
export const slotValueProblem = (slot: MasterSlot, value: unknown): string | null => {
  const label = slot.label || slot.id;
  if (value === null || value === undefined) return null;
  switch (slot.kind) {
    case "text": {
      if (typeof value === "number") return null;
      if (typeof value !== "string") return `${label}: must be text`;
      const max = slot.max ?? DEFAULT_TEXT_MAX;
      const n = [...value.trim()].length;
      if (n > max) return `${label}: is ${n} characters; at most ${max} fit`;
      if (value.includes(SLOT_OPEN)) return `${label}: must not contain \`${SLOT_OPEN}\``;
      return null;
    }
    case "number": {
      const n = typeof value === "number" ? value : typeof value === "string" ? Number(value.trim().replace(/,/g, "")) : NaN;
      if (!Number.isFinite(n)) return `${label}: must be a number`;
      if (slot.min !== undefined && n < slot.min) return `${label}: is ${n}; the smallest allowed is ${slot.min}`;
      if (slot.max !== undefined && n > slot.max) return `${label}: is ${n}; the largest allowed is ${slot.max}`;
      return null;
    }
    case "color":
      return typeof value === "string" && isColor(value.trim()) ? null : `${label}: must be a color like #6366f1`;
    default:
      return typeof value === "string" && isSafePath(value.trim()) ? null : `${label}: must be a file of the project`;
  }
};

// ---- materializing ----------------------------------------------------------------------------

/** `base` with the keys of `patch` set (null removes the key). Shallow, as in Rust. */
const merged = (base: unknown, patch: unknown): Obj => {
  const out: Obj = { ...(isObj(base) ? base : {}) };
  if (isObj(patch)) {
    for (const [k, v] of Object.entries(patch)) {
      if (v === null) delete out[k];
      else out[k] = v;
    }
  }
  return out;
};

const layerOf = (shared: SharedLayer): Obj => {
  const { show_in: _s, per_scene: _p, ...rest } = shared as SharedLayer & Obj;
  return rest;
};

/**
 * Whether shared layer `shared` shows in scene `sceneId`, made from the masters of `line` (its
 * master's line, the first master first; empty for an ordinary scene): `show_in` names scenes,
 * and `@<master>` every scene of that master or of one based on it.
 */
export const showsIn = (shared: Pick<SharedLayer, "show_in">, sceneId: string, line: string[] = []): boolean => {
  const s = shared.show_in;
  const names = (n: string) => n === sceneId || (n.startsWith("@") && line.includes(n.slice(1)));
  if (isObj(s) && "only" in s) return (s.only as string[]).some(names);
  if (isObj(s) && "except" in s) return !(s.except as string[]).some(names);
  return true;
};

/** Shared layer `def` as it shows in scene `sceneId` of `line`: its differences for those masters (the first first), then for the scene. */
const sharedIn = (def: SharedLayer, sceneId: string, line: string[]): Obj =>
  [...line.map((m) => `@${m}`), sceneId].reduce((layer, key) => (def.per_scene?.[key] ? merged(layer, def.per_scene[key]) : layer), layerOf(def));

const fitted = (layer: Obj, sceneMs: number): Obj => {
  const out = clone(layer);
  if (typeof out.start_ms === "number" && out.start_ms >= sceneMs) out.start_ms = Math.max(0, sceneMs - 500);
  if (typeof out.end_ms === "number" && out.end_ms > sceneMs) delete out.end_ms;
  if (Array.isArray(out.keyframes)) {
    out.keyframes = (out.keyframes as Obj[]).filter((k) => typeof k.at_ms !== "number" || k.at_ms <= sceneMs);
    if ((out.keyframes as unknown[]).length === 0) delete out.keyframes;
  }
  return out;
};

const INSTANCE_KEYS = ["id", "master", "values", "overrides"] as const;

/**
 * What a scene made from a master (`def`, with its slots' `values`) shows: its `overrides` on the
 * master first, then everything filled; the master's layers patched or left out, then `extras`
 * (the scene's own layers: not the master's, nor copies of its repeated layers, nor `skip`).
 * `rows`: the repeated layers' [count, n], else kept as they are; `place`: [k, of] for `$along`,
 * else kept. A text left empty takes its layer with it, an empty spoken line the narration.
 */
const derive = (def: Obj, values: Obj, overrides: SceneOverrides | undefined, extras: Obj[], skip: Set<string>, rows: [number, number] | null, place: [number, number] | null): Obj => {
  const { layers: layerPatches, ...fields } = (overrides ?? {}) as SceneOverrides;
  const own = merged(def, fields);
  const masterLayers = (own.layers as Obj[] | undefined) ?? [];
  const ids = new Set(masterLayers.map((l) => String(l.id)));
  const eachIds = masterLayers.filter((l) => "$each" in l).map((l) => String(l.id));
  own.layers = masterLayers.flatMap((l) => {
    const patch = layerPatches?.[String(l.id)];
    if (patch === null) return [];
    const p = patch ? merged(l, patch) : l;
    return rows ? repeated(p, rows[0], rows[1]) : [p];
  });
  let filled = fill(own, values) as Obj;
  if (place) filled = along(filled, place[0], place[1]) as Obj;
  // A text left empty (an optional slot) takes its text layer with it, as in a filled video template.
  const kept = ((filled.layers as Obj[]) ?? []).filter((l) => !(l.kind === "text" && typeof l.text === "string" && l.text.trim() === ""));
  const more = extras.filter((l) => !ids.has(String(l.id)) && !skip.has(String(l.id)) && !eachIds.some((b) => copyOf(String(l.id), b)));
  const out: Obj = { ...filled, layers: [...kept, ...more] };
  // A spoken line left empty (an optional slot): the scene says nothing.
  if (isObj(out.narration) && typeof out.narration.text === "string" && out.narration.text.trim() === "") delete out.narration;
  return out;
};

/** A master as it is used, and its line: the masters it is based on, from the first, then itself. */
export type FlatMaster = { master: SceneMaster; line: string[] };
const flatCache = new WeakMap<object, Map<string, FlatMaster>>();

/**
 * Every master as it is used (vimmer-dsl `flattened`). A master may be based on another (its
 * `scene` is then like an instance: `{master, values, overrides, layers}`): it shows the base with
 * those values (one may be `[[a slot of its own]]`), overrides and extra layers; its slots are the
 * base's it leaves open, then its own (one with a base slot's id replaces it). A master whose base
 * is missing or circular is left out.
 */
export const flattened = (c: Components | undefined): Map<string, FlatMaster> => {
  const masters = c?.scenes ?? [];
  const hit = flatCache.get(masters);
  if (hit) return hit;
  const memo = new Map<string, FlatMaster | null>();
  const one = (id: string, visiting: string[]): FlatMaster | null => {
    if (memo.has(id)) return memo.get(id)!;
    const m = masters.find((x) => x.id === id);
    if (!m) return null;
    const baseId = (m.scene as Obj).master;
    if (typeof baseId !== "string") {
      const f = { master: m, line: [id] };
      memo.set(id, f);
      return f;
    }
    if (visiting.includes(id)) return null;
    const base = one(baseId, [...visiting, id]);
    if (!base) {
      memo.set(id, null);
      return null;
    }
    const given = isObj((m.scene as Obj).values) ? ((m.scene as Obj).values as Obj) : {};
    const values: Obj = {};
    const open: MasterSlot[] = [];
    for (const s of base.master.slots ?? []) {
      const v = given[s.id];
      if (v !== undefined && v !== null) values[s.id] = v;
      else {
        values[s.id] = `${SLOT_OPEN}${s.id}${SLOT_CLOSE}`;
        open.push(s);
      }
    }
    for (const s of m.slots ?? []) {
      const k = open.findIndex((o) => o.id === s.id);
      if (k >= 0) open[k] = s;
      else open.push(s);
    }
    const extras = Array.isArray((m.scene as Obj).layers) ? ((m.scene as Obj).layers as Obj[]) : [];
    const scene = derive(base.master.scene as Obj, values, (m.scene as Obj).overrides as SceneOverrides | undefined, extras, new Set(), null, null);
    const f = { master: { ...m, slots: open, scene }, line: [...base.line, id] };
    memo.set(id, f);
    return f;
  };
  const out = new Map<string, FlatMaster>();
  for (const m of masters) {
    const f = one(m.id, []);
    if (f) out.set(m.id, f);
  }
  flatCache.set(masters, out);
  return out;
};

export const sharedIds = (t: Pick<VideoTimeline, "components">): Set<string> => new Set((t.components?.layers ?? []).map((l) => l.id));
/** Master `id` as it is used (one based on another: flattened, with all its slots). */
export const masterOf = (t: Pick<VideoTimeline, "components">, id: string | undefined): SceneMaster | undefined =>
  id === undefined ? undefined : flattened(t.components).get(id)?.master;
/** Master `id` as it is written (one based on another: its `scene` names the base). */
export const rawMasterOf = (t: Pick<VideoTimeline, "components">, id: string | undefined): SceneMaster | undefined =>
  id === undefined ? undefined : (t.components?.scenes ?? []).find((m) => m.id === id);
/** The masters master `id` is based on, from the first, then itself (empty: no such master). */
export const masterLine = (t: Pick<VideoTimeline, "components">, id: string | undefined): string[] =>
  id === undefined ? [] : flattened(t.components).get(id)?.line ?? [];
const masterLayerIds = (m: SceneMaster): Set<string> => new Set(((m.scene.layers as Obj[] | undefined) ?? []).map((l) => String(l.id)));

/** One instance scene derived from its master (as it is used), values and overrides (`positions`: counts, `@n`, `@count`, and `@scene` of `@scenes` for `$along`); its extra layers kept after the master's. */
const deriveInstance = (scene: Scene, master: SceneMaster, shared: Set<string>, positions: Obj = {}): Scene => {
  const { "@scene": k, "@scenes": of, ...refs } = positions;
  const values = { ...slotValues(master, scene.values as Obj | undefined), ...refs };
  const n = typeof positions["@n"] === "number" ? positions["@n"] : 1;
  const count = typeof positions["@count"] === "number" ? positions["@count"] : 1;
  const out = derive(master.scene as Obj, values, scene.overrides, (scene.layers ?? []) as unknown as Obj[], shared, [count, n], [typeof k === "number" ? k : 1, typeof of === "number" ? of : 1]);
  for (const key of INSTANCE_KEYS) {
    if ((scene as unknown as Obj)[key] !== undefined) out[key] = (scene as unknown as Obj)[key];
    else delete out[key];
  }
  return out as unknown as Scene;
};

/**
 * Every instance derived from its master and every shared layer put in the scenes it shows in
 * (a stale copy elsewhere dropped). An instance whose master is missing is left as it is. The
 * same rules as vimmer-dsl `materialize`; a timeline without components is returned as it is.
 */
export const materialize = (t: VideoTimeline): VideoTimeline => {
  const shared = t.components?.layers ?? [];
  const masters = t.components?.scenes ?? [];
  const bound = t.components?.bound ?? [];
  if (!shared.length && !masters.length && !bound.length && !t.scenes.some((s) => s.master)) return t;
  const ids = sharedIds(t);
  const flat = flattened(t.components);
  // Positions: how many instances each master has (its own and those of the masters based on
  // it), and which one each instance is among its first master's.
  const counts: Obj = {};
  const place = t.scenes.map((s) => {
    const f = s.master === undefined ? undefined : flat.get(s.master);
    if (!f) return 0;
    for (const m of f.line) counts[`@count.${m}`] = ((counts[`@count.${m}`] as number) ?? 0) + 1;
    return counts[`@count.${f.line[0]}`] as number;
  });
  const scenes = t.scenes.map((scene, index) => {
    let s = scene;
    const f = s.master === undefined ? undefined : flat.get(s.master);
    const line = f?.line ?? [];
    if (f) s = deriveInstance(s, f.master, ids, { ...counts, "@n": place[index], "@count": counts[`@count.${line[0]}`], "@scene": index + 1, "@scenes": t.scenes.length });
    const layers = (s.layers ?? []).filter((l) => !ids.has(l.id)) as unknown as Obj[];
    for (const def of shared) {
      if (!showsIn(def, s.id, line)) continue;
      layers.push(fitted(along(sharedIn(def, s.id, line), index + 1, t.scenes.length) as Obj, s.duration_ms));
    }
    // Bound fields: how many instances a master has (one whose layer is gone does nothing).
    for (const b of bound) {
      if (b.scene !== s.id) continue;
      const k = layers.findIndex((l) => l.id === b.layer);
      if (k >= 0) layers[k] = { ...layers[k], [b.field]: fill(b.value, counts) };
    }
    return { ...s, layers: layers as unknown as Layer[] };
  });
  return { ...t, scenes };
};

// ---- where a layer comes from ------------------------------------------------------------------

export type Provenance =
  // `along`: fields set by the scene's place in the whole video (`$along`); `forMaster`: the
  // fields different in every scene of this scene's master (`per_scene["@<master>"]`), and which.
  | { kind: "shared"; id: string; overridden: string[]; along: string[]; forMaster?: { master: string; fields: string[] } }
  // `line`: the masters it is based on, from the first (empty: none).
  | { kind: "master"; master: string; layer: string; overridden: string[]; bound: Record<string, string>; numbered: string[]; repeated: boolean; line: string[] }
  // `counted`: fields that show how many instances a master has (components.bound).
  | { kind: "own"; counted?: string[] };

/** Where layer `index` of scene `sceneIndex` comes from: a shared layer, its scene's master, or the scene itself. */
export const provenance = (t: VideoTimeline, sceneIndex: number, index: number): Provenance => {
  const scene = t.scenes[sceneIndex];
  const layer = scene?.layers?.[index];
  if (!scene || !layer) return { kind: "own" };
  const line = masterLine(t, scene.master);
  const def = (t.components?.layers ?? []).find((l) => l.id === layer.id);
  if (def) {
    const src = sharedIn(def, scene.id, line);
    const own = line.length ? line[line.length - 1] : null;
    const fields = own ? Object.keys(def.per_scene?.[`@${own}`] ?? {}) : [];
    const out: Provenance = { kind: "shared", id: def.id, overridden: Object.keys(def.per_scene?.[scene.id] ?? {}), along: Object.keys(src).filter((k) => hasAlong(src[k])) };
    return own ? { ...out, forMaster: { master: own, fields } } : out;
  }
  const master = masterOf(t, scene.master);
  const ml = ((master?.scene.layers as Obj[] | undefined) ?? []).find((l) => l.id === layer.id || ("$each" in l && copyOf(layer.id, String(l.id))));
  if (master && ml) {
    const bound: Record<string, string> = {};
    const numbered: string[] = [];
    for (const [k, v] of Object.entries(ml)) {
      const refs = typeof v === "string" ? slotRefs(v) : [];
      if (refs.length === 1 && !refs[0].startsWith("@")) bound[k] = refs[0];
      if (refs.some((r) => r.startsWith("@")) || hasAlong(v)) numbered.push(k);
    }
    const patch = scene.overrides?.layers?.[String(ml.id)];
    return { kind: "master", master: master.id, layer: String(ml.id), overridden: patch ? Object.keys(patch) : [], bound, numbered, repeated: "$each" in ml, line: line.slice(0, -1) };
  }
  const counted = (t.components?.bound ?? []).filter((b) => b.scene === scene.id && b.layer === layer.id).map((b) => b.field);
  return counted.length ? { kind: "own", counted } : { kind: "own" };
};

// ---- the scope of an edit ---------------------------------------------------------------------

/**
 * Whether an edit of derived content changes its definition (every scene / the master), every
 * scene of this scene's master (a shared layer in an instance; elsewhere it is the definition for
 * a master's layer and this scene for a shared one), or this scene only.
 */
export type EditScope = "definition" | "master" | "scene";
let scope: EditScope = "definition";
const listeners = new Set<() => void>();
export const editScope = (): EditScope => scope;
export const setEditScope = (s: EditScope): void => {
  scope = s;
  listeners.forEach((f) => f());
};
export const subscribeScope = (f: () => void): (() => void) => {
  listeners.add(f);
  return () => listeners.delete(f);
};

// ---- absorbing an edit ------------------------------------------------------------------------

/** The keys whose value differs between `a` and `b` (a key only in `a` counts, with `undefined` in `b`). */
const changedKeys = (a: Obj, b: Obj): string[] => [...new Set([...Object.keys(a), ...Object.keys(b)])].filter((k) => !same(a[k], b[k]));

/** The value a slot takes so that `template` (one `[[slot]]` with text around it) reads `text`, or undefined. */
const valueInside = (template: string, text: unknown): { slot: string; value: unknown } | undefined => {
  const refs = slotRefs(template);
  if (refs.length !== 1) return undefined;
  const open = template.indexOf(SLOT_OPEN);
  const close = template.indexOf(SLOT_CLOSE, open);
  const before = template.slice(0, open);
  const after = template.slice(close + 2);
  if (before === "" && after === "") return { slot: refs[0], value: text };
  if (typeof text !== "string" || !text.startsWith(before) || !text.endsWith(after) || text.length < before.length + after.length) return undefined;
  return { slot: refs[0], value: text.slice(before.length, text.length - after.length) };
};

const withShared = (c: Components | undefined, id: string, f: (d: SharedLayer) => SharedLayer): Components => ({
  ...c,
  layers: (c?.layers ?? []).map((d) => (d.id === id ? f(d) : d)),
});
const withMaster = (c: Components | undefined, id: string, f: (m: SceneMaster) => SceneMaster): Components => ({
  ...c,
  scenes: (c?.scenes ?? []).map((m) => (m.id === id ? f(m) : m)),
});

/** `d` with `per_scene[key]` set to `own` (dropped when empty, and `per_scene` with it). */
const withPer = (d: SharedLayer, key: string, own: Obj): SharedLayer => {
  const per = { ...(d.per_scene ?? {}) };
  if (Object.keys(own).length) per[key] = own;
  else delete per[key];
  const nd = { ...d };
  if (Object.keys(per).length) nd.per_scene = per;
  else delete nd.per_scene;
  return nd;
};

const SCENE_SKIP = new Set(["id", "master", "values", "overrides", "layers", "text_pages"]);

/**
 * Where an edit of an instance goes when it is not a slot's value: its master's definition (for a
 * master based on another, as that master's overrides and extra layers) or the instance's overrides.
 */
type MasterWriter = {
  field: (k: string, v: unknown) => void;
  layerField: (id: string, k: string, v: unknown) => void;
  removeLayer: (id: string) => void;
  done: () => Obj | null;
};

const masterWriter = (raw: SceneMaster): MasterWriter => {
  const nested = typeof (raw.scene as Obj).master === "string";
  let def: Obj = raw.scene as Obj;
  let changed = false;
  if (!nested) {
    return {
      field: (k, v) => ((def = v === undefined ? omit(def, k) : { ...def, [k]: v }), (changed = true)),
      layerField: (id, k, v) => {
        def = { ...def, layers: ((def.layers as Obj[]) ?? []).map((l) => (l.id === id ? (v === undefined ? omit(l, k) : { ...l, [k]: v }) : l)) };
        changed = true;
      },
      removeLayer: (id) => ((def = { ...def, layers: ((def.layers as Obj[]) ?? []).filter((l) => l.id !== id) }), (changed = true)),
      done: () => (changed ? def : null),
    };
  }
  // Based on another master: what it shows of its base is changed by its overrides; its own
  // extra layers directly.
  const ov = (): SceneOverrides => ((def.overrides as SceneOverrides | undefined) ?? {}) as SceneOverrides;
  const isExtra = (id: string) => ((def.layers as Obj[] | undefined) ?? []).some((l) => l.id === id);
  return {
    field: (k, v) => ((def = { ...def, overrides: { ...ov(), [k]: v === undefined ? null : v } }), (changed = true)),
    layerField: (id, k, v) => {
      if (isExtra(id)) def = { ...def, layers: ((def.layers as Obj[]) ?? []).map((l) => (l.id === id ? (v === undefined ? omit(l, k) : { ...l, [k]: v }) : l)) };
      else def = { ...def, overrides: { ...ov(), layers: { ...(ov().layers ?? {}), [id]: { ...(ov().layers?.[id] ?? {}), [k]: v === undefined ? null : v } } } };
      changed = true;
    },
    removeLayer: (id) => {
      if (isExtra(id)) def = { ...def, layers: ((def.layers as Obj[]) ?? []).filter((l) => l.id !== id) };
      else def = { ...def, overrides: { ...ov(), layers: { ...(ov().layers ?? {}), [id]: null } } };
      changed = true;
    },
    done: () => (changed ? def : null),
  };
};

/**
 * `next` (the document after an edit of materialized content) with what the edit changed in
 * derived content written back to its source, in `scope`. `prev` is the document before the
 * edit (materialized). Content that is not derived is left as it is.
 */
export const absorb = (prev: VideoTimeline, next: VideoTimeline, at: EditScope = scope): VideoTimeline => {
  let components = next.components;
  const hasAny = (prev.components?.layers?.length ?? 0) + (prev.components?.scenes?.length ?? 0) + (prev.components?.bound?.length ?? 0) > 0;
  if (!hasAny || prev.components !== next.components) return next; // no components, or an operation that set them itself
  const prevById = new Map(prev.scenes.map((s) => [s.id, s]));
  // Layers taken out of a master's definition: [master, layer id] (its other scenes drop them too).
  const dropped: [string, string][] = [];
  const mapped = next.scenes.map((scene) => {
    const before = prevById.get(scene.id);
    if (!before) return scene;
    let out: Scene = scene;
    const line = masterLine(prev, before.master);
    const ownMaster = line.length ? `@${line[line.length - 1]}` : null;
    // Shared layers of this scene.
    for (const def of prev.components?.layers ?? []) {
      const a = before.layers?.find((l) => l.id === def.id) as unknown as Obj | undefined;
      const b = scene.layers?.find((l) => l.id === def.id) as unknown as Obj | undefined;
      if (a && !b && showsIn(def, scene.id, line)) {
        // Removed from this scene: it no longer shows here.
        components = withShared(components, def.id, (d) => ({ ...d, show_in: hidden(d, scene.id, prev) }));
        continue;
      }
      if (!a || !b || same(a, b)) continue;
      // A field set by the scene's place in the video is derived: an edit of it is not kept.
      const src = sharedIn(def, scene.id, line);
      const keys = changedKeys(a, b).filter((k) => k !== "id" && !hasAlong(src[k]));
      if (!keys.length) continue;
      if (at === "definition") {
        components = withShared(components, def.id, (d) => {
          let nd = { ...d } as SharedLayer & Obj;
          for (const k of keys) {
            if (b[k] === undefined) delete nd[k];
            else nd[k] = b[k];
          }
          // This scene follows the definition again for what was changed (and so do its masters' scenes).
          for (const key of [scene.id, ...line.map((m) => `@${m}`)]) {
            const own = { ...(nd.per_scene?.[key] ?? {}) };
            if (!keys.some((k) => k in own)) continue;
            for (const k of keys) delete own[k];
            nd = withPer(nd, key, own) as SharedLayer & Obj;
          }
          return nd;
        });
      } else {
        // Every scene of this scene's master, or this scene: compared with what it would show without.
        const key = at === "master" && ownMaster ? ownMaster : scene.id;
        const upTo = key === scene.id ? line : line.slice(0, -1);
        components = withShared(components, def.id, (d) => {
          const base = sharedIn({ ...d, per_scene: Object.fromEntries(Object.entries(d.per_scene ?? {}).filter(([k]) => upTo.some((m) => `@${m}` === k))) }, "", upTo);
          const own: Obj = { ...(d.per_scene?.[key] ?? {}) };
          for (const k of keys) {
            if (same(base[k], b[k])) delete own[k];
            else own[k] = b[k] === undefined ? null : b[k];
          }
          let nd = withPer(d, key, own);
          if (key !== scene.id) {
            const mine = { ...(nd.per_scene?.[scene.id] ?? {}) };
            if (keys.some((k) => k in mine)) {
              for (const k of keys) delete mine[k];
              nd = withPer(nd, scene.id, mine);
            }
          }
          return nd;
        });
      }
    }
    // An instance: its scene fields and its master's layers.
    const master = masterOf(prev, before.master);
    const raw = rawMasterOf(prev, before.master);
    if (master && raw && scene.master === before.master) {
      const toMaster = at !== "scene";
      const values: Obj = { ...((scene.values as Obj | undefined) ?? {}) };
      let overrides: SceneOverrides = clone(scene.overrides ?? {});
      const tmpl: Obj = master.scene as Obj;
      const w = masterWriter(raw);
      const route = (template: unknown, bValue: unknown, setMaster: (v: unknown) => void, setOverride: (v: unknown) => void) => {
        if (hasAlong(template)) return; // set by the scene's place in the video
        if (typeof template === "string") {
          const inside = valueInside(template, bValue);
          // A number from its place (`[[@n]]`…) is derived: an edit of it is not kept.
          if (inside) {
            if (!inside.slot.startsWith("@")) values[inside.slot] = inside.value;
            return;
          }
          // A text made from numbers of its place ("[[@n|00]] / [[@count|00]]") is derived throughout.
          if (slotRefs(template).some((r) => r.startsWith("@"))) return;
        }
        if (toMaster) setMaster(bValue);
        else setOverride(bValue === undefined ? null : bValue);
      };
      // Scene fields.
      const sa = before as unknown as Obj;
      const sb = scene as unknown as Obj;
      for (const k of changedKeys(sa, sb).filter((k) => !SCENE_SKIP.has(k))) {
        const t = tmpl[k];
        if (isObj(t) && isObj(sb[k]) && (isObj(sa[k]) || sa[k] === undefined)) {
          // A nested field (the narration): its bound parts go to the values, the rest by scope.
          // Not shown before (a spoken line left empty): compared with the master's.
          const was = isObj(sa[k]) ? (sa[k] as Obj) : (t as Obj);
          const inner = { ...(t as Obj) };
          let changedOther = false;
          for (const ik of changedKeys(was, sb[k] as Obj)) {
            const it = (t as Obj)[ik];
            const inside = typeof it === "string" ? valueInside(it, (sb[k] as Obj)[ik]) : undefined;
            if (inside?.slot.startsWith("@")) continue;
            if (inside) values[inside.slot] = inside.value;
            else {
              inner[ik] = (sb[k] as Obj)[ik];
              changedOther = true;
            }
          }
          if (changedOther) {
            if (toMaster) w.field(k, inner);
            else overrides = { ...overrides, [k]: inner };
          }
          continue;
        }
        route(t, sb[k], (v) => w.field(k, v), (v) => (overrides = { ...overrides, [k]: v }));
      }
      // The master's layers.
      const ids = masterLayerIds(master);
      const mLayers = (tmpl.layers as Obj[]) ?? [];
      for (const id of ids) {
        const a = before.layers?.find((l) => l.id === id) as unknown as Obj | undefined;
        const b = scene.layers?.find((l) => l.id === id) as unknown as Obj | undefined;
        const template = mLayers.find((l) => l.id === id) ?? {};
        if (a && !b) {
          if (toMaster) {
            w.removeLayer(id);
            dropped.push([raw.id, id]);
          } else overrides = { ...overrides, layers: { ...(overrides.layers ?? {}), [id]: null } };
          continue;
        }
        if (!a || !b || same(a, b)) continue;
        for (const k of changedKeys(a, b).filter((k) => k !== "id")) {
          route(
            template[k],
            b[k],
            (v) => w.layerField(id, k, v),
            (v) => (overrides = { ...overrides, layers: { ...(overrides.layers ?? {}), [id]: { ...(overrides.layers?.[id] ?? {}), [k]: v } } }),
          );
        }
      }
      // A copy of a repeated layer: what changed goes to the repeated layer (its place in the row
      // and what differs per step are derived, so they are not taken from an edit).
      for (const tl of mLayers.filter((l) => "$each" in l)) {
        const base = String(tl.id);
        for (const b of (scene.layers ?? []) as unknown as Obj[]) {
          if (!copyOf(String(b.id), base)) continue;
          const a = before.layers?.find((l) => l.id === b.id) as unknown as Obj | undefined;
          if (!a || same(a, b)) continue;
          for (const k of changedKeys(a, b).filter((k) => k !== "id" && k !== "x" && k !== "width")) {
            if (isObj(tl[k]) && "$step" in (tl[k] as Obj)) continue;
            route(
              tl[k],
              b[k],
              (v) => w.layerField(base, k, v),
              (v) => (overrides = { ...overrides, layers: { ...(overrides.layers ?? {}), [base]: { ...(overrides.layers?.[base] ?? {}), [k]: v } } }),
            );
          }
        }
      }
      const written = w.done();
      if (written) components = withMaster(components, raw.id, (m) => ({ ...m, scene: written }));
      out = { ...out, values } as Scene;
      if (Object.keys(overrides).length) out = { ...out, overrides };
      else {
        const { overrides: _o, ...rest } = out;
        out = rest as Scene;
      }
    }
    // A bound field typed over: it is the user's text now, no longer bound.
    for (const b of components?.bound ?? []) {
      if (b.scene !== scene.id) continue;
      const a = before.layers?.find((l) => l.id === b.layer) as unknown as Obj | undefined;
      const z = scene.layers?.find((l) => l.id === b.layer) as unknown as Obj | undefined;
      if (a && z && !same(a[b.field], z[b.field])) components = { ...components, bound: (components?.bound ?? []).filter((x) => x !== b) };
    }
    return out;
  });
  // A scene's copy of a layer its master no longer has would stay as its own layer: it goes.
  const scenes = dropped.length
    ? mapped.map((s) => {
        const line = masterLine(prev, s.master);
        const gone = dropped.filter(([m]) => line.includes(m)).map(([, id]) => id);
        return gone.length ? { ...s, layers: (s.layers ?? []).filter((l) => !gone.includes(l.id)) } : s;
      })
    : mapped;
  return { ...next, scenes, components };
};

const omit = (o: Obj, k: string): Obj => {
  const { [k]: _x, ...rest } = o;
  return rest;
};

/**
 * Shared layer `d`'s `show_in` with scene `sceneId` of `t` taken out. When the scene is named
 * through its master (`@<master>`), the scenes it shows in are listed instead.
 */
const hidden = (d: SharedLayer, sceneId: string, t: VideoTimeline): ShowIn => {
  const s = d.show_in;
  const naive: ShowIn =
    isObj(s) && "only" in s ? { only: (s.only as string[]).filter((x) => x !== sceneId) } : isObj(s) && "except" in s ? { except: [...new Set([...(s.except as string[]), sceneId])] } : { except: [sceneId] };
  const line = masterLine(t, t.scenes.find((x) => x.id === sceneId)?.master);
  if (!showsIn({ show_in: naive }, sceneId, line)) return naive;
  return { only: t.scenes.filter((x) => x.id !== sceneId && showsIn(d, x.id, masterLine(t, x.master))).map((x) => x.id) };
};

/** After an edit: write derived changes back, then derive everything again. */
export const settle = (prev: VideoTimeline, next: VideoTimeline, at: EditScope = scope): VideoTimeline => {
  if (prev === next) return next;
  if (!next.components && !next.scenes.some((s) => s.master)) return next;
  return materialize(absorb(prev, next, at));
};

// ---- operations --------------------------------------------------------------------------------

const freeId = (id: string, taken: Set<string>): string => {
  if (!taken.has(id)) return id;
  let n = 2;
  while (taken.has(`${id}-${n}`)) n += 1;
  return `${id}-${n}`;
};

/**
 * Layer `index` of scene `sceneIndex` made a shared layer shown in `sceneIds` (all scenes when it
 * is every scene). Layers with its id in those scenes join it: one equal to it simply goes, one
 * set up differently keeps its differences as that scene's `per_scene`. Nothing on screen changes.
 */
export const makeShared = (t: VideoTimeline, sceneIndex: number, index: number, sceneIds: string[]): VideoTimeline | null => {
  const layer = t.scenes[sceneIndex]?.layers?.[index];
  if (!layer || sharedIds(t).has(layer.id)) return null;
  const all = t.scenes.map((s) => s.id);
  const here = new Set([t.scenes[sceneIndex].id, ...sceneIds]);
  const def: SharedLayer = { ...(clone(layer) as SharedLayer) };
  if (here.size < all.length) def.show_in = { only: all.filter((id) => here.has(id)) };
  const per: Record<string, Obj> = {};
  for (const s of t.scenes) {
    if (!here.has(s.id) || s === t.scenes[sceneIndex]) continue;
    const twin = s.layers?.find((l) => l.id === layer.id && l.kind === layer.kind) as unknown as Obj | undefined;
    if (!twin) continue;
    const diff: Obj = {};
    for (const k of changedKeys(layer as unknown as Obj, twin)) diff[k] = twin[k] === undefined ? null : twin[k];
    if (Object.keys(diff).length) per[s.id] = diff;
  }
  if (Object.keys(per).length) def.per_scene = per;
  const components: Components = { ...t.components, layers: [...(t.components?.layers ?? []), def] };
  return materialize({ ...t, components });
};

/** Shared layer `id` no longer shared: each scene it showed in keeps it as its own layer. */
export const stopSharing = (t: VideoTimeline, id: string): VideoTimeline => {
  const m = materialize(t);
  const components: Components = { ...t.components, layers: (t.components?.layers ?? []).filter((l) => l.id !== id) };
  return { ...m, components };
};

/** Shared layer `id` in scene `sceneIndex` becomes that scene's own (renamed, as the id stays the shared one's). */
export const detachShared = (t: VideoTimeline, sceneIndex: number, id: string): VideoTimeline => {
  const scene = t.scenes[sceneIndex];
  const layer = scene?.layers?.find((l) => l.id === id);
  if (!scene || !layer) return t;
  const taken = new Set([...(scene.layers ?? []).map((l) => l.id), ...sharedIds(t)]);
  const own = { ...clone(layer), id: freeId(`${id}-own`, taken) };
  const components = withShared(t.components, id, (d) => ({ ...d, show_in: hidden(d, scene.id, t) }));
  const scenes = t.scenes.map((s, i) => (i === sceneIndex ? { ...s, layers: [...(s.layers ?? []).filter((l) => l.id !== id), own] } : s));
  return materialize({ ...t, scenes, components });
};

/** Shared layer `id` shown in scene `sceneId` again (or added to it). */
export const showShared = (t: VideoTimeline, id: string, sceneId: string): VideoTimeline =>
  materialize({
    ...t,
    components: withShared(t.components, id, (d) => {
      const s = d.show_in;
      const show_in: ShowIn | undefined =
        isObj(s) && "only" in s ? { only: [...new Set([...(s.only as string[]), sceneId])] } : isObj(s) && "except" in s ? { except: (s.except as string[]).filter((x) => x !== sceneId) } : s;
      const nd = { ...d, show_in } as SharedLayer;
      if (isObj(show_in) && "except" in show_in && (show_in.except as string[]).length === 0) delete nd.show_in;
      return nd;
    }),
  });

/** Scene `sceneId`'s own differences of shared layer `id` dropped: it follows the definition. */
export const resetShared = (t: VideoTimeline, id: string, sceneId: string): VideoTimeline =>
  materialize({
    ...t,
    components: withShared(t.components, id, (d) => {
      const per = { ...(d.per_scene ?? {}) };
      delete per[sceneId];
      const nd = { ...d };
      if (Object.keys(per).length) nd.per_scene = per;
      else delete nd.per_scene;
      return nd;
    }),
  });

/** What a scene can offer as slots when it becomes a master: its texts, pictures, clips and spoken line. */
export type SlotCandidate = { id: string; label: string; kind: MasterSlot["kind"]; where: { layer: string; field: string } | { scene: string } };

export const slotCandidates = (scene: Scene): SlotCandidate[] => {
  const out: SlotCandidate[] = [];
  for (const l of scene.layers ?? []) {
    const x = l as unknown as Obj;
    if (l.kind === "text" && typeof x.text === "string" && x.text.trim()) out.push({ id: l.id, label: `${l.id} (text)`, kind: "text", where: { layer: l.id, field: "text" } });
    if ((l.kind === "image" || l.kind === "video") && typeof x.src === "string") out.push({ id: l.id, label: `${l.id} (${l.kind === "image" ? "picture" : "clip"})`, kind: l.kind, where: { layer: l.id, field: "src" } });
    if (l.kind === "lower_third" && typeof x.title === "string") out.push({ id: `${l.id}_title`, label: `${l.id} (name)`, kind: "text", where: { layer: l.id, field: "title" } });
    if (l.kind === "counter" && typeof x.to === "number") out.push({ id: `${l.id}_value`, label: `${l.id} (number)`, kind: "number", where: { layer: l.id, field: "to" } });
  }
  if (typeof scene.image === "string" && scene.image) out.push({ id: "picture", label: "background picture", kind: "image", where: { scene: "image" } });
  if (scene.text) out.push({ id: "scene_text", label: "scene text", kind: "text", where: { scene: "text" } });
  if (scene.narration?.text) out.push({ id: "spoken_line", label: "spoken line", kind: "text", where: { scene: "narration" } });
  return out;
};

const readAt = (scene: Scene, c: SlotCandidate): unknown => {
  if ("scene" in c.where) return c.where.scene === "narration" ? scene.narration?.text : (scene as unknown as Obj)[c.where.scene];
  const w = c.where;
  return (scene.layers?.find((l) => l.id === w.layer) as unknown as Obj | undefined)?.[w.field];
};

/** Scenes that have the same layers (ids and kinds) as scene `index`: the natural instances of one master (others can join too; their differences become overrides). */
export const sameShape = (t: VideoTimeline, index: number): number[] => {
  const shape = (s: Scene) => JSON.stringify((s.layers ?? []).filter((l) => !sharedIds(t).has(l.id)).map((l) => [l.id, l.kind]));
  const own = shape(t.scenes[index]);
  return t.scenes.map((s, i) => (i !== index && !s.master && shape(s) === own ? i : -1)).filter((i) => i >= 0);
};

/**
 * Scene `index` made a scene master named `name`, with the chosen candidates as its slots (their
 * current content as the examples); the scene and the scenes `alsoIndices` (same shape) become
 * its instances, each with its own content as values and anything else that differs as overrides.
 * Nothing on screen changes.
 */
export const makeMaster = (t: VideoTimeline, index: number, name: string, chosen: SlotCandidate[], alsoIndices: number[] = []): VideoTimeline | null => {
  const scene = t.scenes[index];
  if (!scene || scene.master) return null;
  const shared = sharedIds(t);
  const taken = new Set((t.components?.scenes ?? []).map((m) => m.id));
  const base = (name.trim().toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || "master").slice(0, 40);
  const id = freeId(base, taken);
  // The master: the scene with each chosen place holding its slot.
  const def = clone(scene) as unknown as Obj;
  for (const k of ["id", "master", "values", "overrides", "text_pages"]) delete def[k];
  def.layers = ((def.layers as Obj[]) ?? []).filter((l) => !shared.has(String(l.id)));
  for (const c of chosen) {
    const ph = `${SLOT_OPEN}${c.id}${SLOT_CLOSE}`;
    if ("scene" in c.where) {
      if (c.where.scene === "narration") def.narration = { ...(def.narration as Obj), text: ph };
      else def[c.where.scene] = ph;
    } else {
      const w = c.where;
      def.layers = (def.layers as Obj[]).map((l) => (l.id === w.layer ? { ...l, [w.field]: ph } : l));
    }
  }
  const slots: MasterSlot[] = chosen.map((c) => {
    const example = readAt(scene, c);
    const slot: MasterSlot = { id: c.id, label: c.label, kind: c.kind, example: (typeof example === "number" ? example : String(example ?? "")) as string | number };
    if (c.kind === "text") slot.max = Math.max(DEFAULT_TEXT_MAX, [...String(example ?? "")].length);
    if (c.where && "scene" in c.where && c.where.scene === "narration") {
      slot.spoken = true;
      slot.required = false;
    }
    return slot;
  });
  const master: SceneMaster = { id, name: name.trim() || id, slots, scene: def };
  const components: Components = { ...t.components, scenes: [...(t.components?.scenes ?? []), master] };
  const withMasterDef = { ...t, components };
  // Instances: values from each scene's own content; the rest that differs becomes its overrides.
  const instances = new Set([index, ...alsoIndices]);
  const scenes = t.scenes.map((s, i) => {
    if (!instances.has(i)) return s;
    const values: Obj = {};
    for (const c of chosen) values[c.id] = readAt(s, c) ?? null;
    let inst: Scene = { ...s, master: id, values };
    const derived = materialize({ ...withMasterDef, scenes: [inst] }).scenes[0];
    // Differences between this scene and what the master gives it.
    const overrides: SceneOverrides = {};
    for (const k of changedKeys(derived as unknown as Obj, s as unknown as Obj).filter((k) => !SCENE_SKIP.has(k))) {
      overrides[k] = (s as unknown as Obj)[k] === undefined ? null : (s as unknown as Obj)[k];
    }
    for (const l of (derived.layers ?? []) as unknown as Obj[]) {
      if (shared.has(String(l.id))) continue;
      const mine = (s.layers ?? []).find((x) => x.id === l.id) as unknown as Obj | undefined;
      if (!mine) {
        // A layer of the master this scene does not have: left out here.
        overrides.layers = { ...(overrides.layers ?? {}), [String(l.id)]: null };
        continue;
      }
      const diff: Obj = {};
      for (const k of changedKeys(l, mine)) diff[k] = mine[k] === undefined ? null : mine[k];
      if (Object.keys(diff).length) overrides.layers = { ...(overrides.layers ?? {}), [String(l.id)]: diff };
    }
    if (Object.keys(overrides).length) inst = { ...inst, overrides };
    return inst;
  });
  return materialize({ ...withMasterDef, scenes });
};

/** Scene `index` no longer an instance: it keeps what it shows as its own content. */
export const detachInstance = (t: VideoTimeline, index: number): VideoTimeline => {
  const m = materialize(t);
  return {
    ...m,
    scenes: m.scenes.map((s, i) => {
      if (i !== index) return s;
      const { master: _m, values: _v, overrides: _o, ...rest } = s;
      return rest as Scene;
    }),
  };
};

/** Scene `index`'s own differences from its master dropped (its values stay). */
export const resetInstance = (t: VideoTimeline, index: number): VideoTimeline =>
  materialize({
    ...t,
    scenes: t.scenes.map((s, i) => {
      if (i !== index) return s;
      const { overrides: _o, ...rest } = s;
      return rest as Scene;
    }),
  });

/** A new instance of master `masterId` (its examples), named after the master and numbered, placed after scene `after`. */
export const newInstance = (t: VideoTimeline, masterId: string, after: number): { timeline: VideoTimeline; index: number } | null => {
  const master = masterOf(t, masterId);
  if (!master) return null;
  // Numbered after the instances there are (customer-1…3 → customer-4).
  const count = t.scenes.filter((s) => s.master === master.id).length;
  const id = freeId(`${master.id}-${count + 1}`, new Set(t.scenes.map((s) => s.id)));
  const at = Math.max(0, Math.min(after + 1, t.scenes.length));
  const scene = { id, master: master.id, values: {}, duration_ms: 0, text: null, highlights: [], image: null, motion: "static", audio: null, layers: [] } as unknown as Scene;
  const scenes = [...t.scenes.slice(0, at), scene, ...t.scenes.slice(at)];
  return { timeline: materialize({ ...t, scenes }), index: at };
};

/**
 * A scene master from the scene library (filled by the shell as a master) added to the video, and
 * its first instance `scene` placed after scene `after`. The ids are made free again here (the
 * timeline may have changed since); first in the video, the scene has no transition.
 */
export const insertMaster = (t: VideoTimeline, master: SceneMaster, scene: Scene, after: number): { timeline: VideoTimeline; index: number } | null => {
  if (!master || typeof master.id !== "string" || !master.scene || !scene || typeof scene.id !== "string") return null;
  const id = freeId(master.id, new Set((t.components?.scenes ?? []).map((m) => m.id)));
  const at = Math.max(0, Math.min(after + 1, t.scenes.length));
  let inst = { ...scene, id: freeId(scene.id, new Set(t.scenes.map((s) => s.id))), master: id } as Scene;
  if (at === 0 && master.scene.transition_in) inst = { ...inst, overrides: { ...(inst.overrides ?? {}), transition_in: null } };
  const components: Components = { ...t.components, scenes: [...(t.components?.scenes ?? []), { ...master, id }] };
  const scenes = [...t.scenes.slice(0, at), inst, ...t.scenes.slice(at)];
  return { timeline: materialize({ ...t, components, scenes }), index: at };
};

/**
 * Master `id` removed; its instances keep what they show as their own content, and the masters
 * based on it keep what they show as their own layout (with all their slots).
 */
export const deleteMaster = (t: VideoTimeline, id: string): VideoTimeline => {
  const m = materialize(t);
  const flat = flattened(t.components);
  return {
    ...m,
    scenes: m.scenes.map((s) => {
      if (s.master !== id) return s;
      const { master: _m, values: _v, overrides: _o, ...rest } = s;
      return rest as Scene;
    }),
    components: {
      ...t.components,
      scenes: (t.components?.scenes ?? []).filter((x) => x.id !== id).map((x) => ((x.scene as Obj).master === id ? (flat.get(x.id)?.master ?? x) : x)),
      // A count of it stays the number it shows.
      ...(t.components?.bound ? { bound: t.components.bound.filter((b) => !JSON.stringify(b.value).includes(`@count.${id}]]`)) } : {}),
    },
  };
};

/**
 * Instance `index` made the first scene of a new master named `name`, based on its master: what
 * the scene has different from its master (its overrides and extra layers) becomes the new
 * master's; its values stay its own. Nothing on screen changes. Null when it is not an instance.
 */
export const makeVariant = (t: VideoTimeline, index: number, name: string): VideoTimeline | null => {
  const scene = t.scenes[index];
  const base = masterOf(t, scene?.master);
  if (!scene || !base) return null;
  const slug = (name.trim().toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || `${base.id}-variant`).slice(0, 40);
  const id = freeId(slug, new Set((t.components?.scenes ?? []).map((m) => m.id)));
  const ids = masterLayerIds(base);
  const shared = sharedIds(t);
  const eachIds = ((base.scene.layers as Obj[] | undefined) ?? []).filter((l) => "$each" in l).map((l) => String(l.id));
  const extras = (scene.layers ?? []).filter((l) => !ids.has(l.id) && !shared.has(l.id) && !eachIds.some((b) => copyOf(l.id, b)));
  const def: Obj = { master: base.id };
  if (scene.overrides && Object.keys(scene.overrides).length) def.overrides = clone(scene.overrides);
  if (extras.length) def.layers = clone(extras);
  const variant: SceneMaster = { id, name: name.trim() || id, slots: [], scene: def };
  const { overrides: _o, ...rest } = scene;
  const inst = { ...rest, master: id, layers: (scene.layers ?? []).filter((l) => !extras.includes(l)) } as Scene;
  return materialize({
    ...t,
    components: { ...t.components, scenes: [...(t.components?.scenes ?? []), variant] },
    scenes: t.scenes.map((s, i) => (i === index ? inst : s)),
  });
};

/** Values of instance `index` set (each checked against its slot); the scene derived again. */
export const setInstanceValues = (t: VideoTimeline, index: number, values: Obj): VideoTimeline =>
  materialize({ ...t, scenes: t.scenes.map((s, i) => (i === index ? { ...s, values: { ...((s.values as Obj) ?? {}), ...values } } : s)) });

/** The scene ids components name, renamed (`show_in`, `per_scene`). */
export const renameInComponents = (c: Components | undefined, from: string, to: string): Components | undefined => {
  if (!c) return c;
  const bound = c.bound?.map((b) => (b.scene === from ? { ...b, scene: to } : b));
  if (!c.layers?.length) return bound ? { ...c, bound } : c;
  return {
    ...c,
    ...(bound ? { bound } : {}),
    layers: c.layers.map((d) => {
      const nd = { ...d };
      const s = d.show_in;
      if (isObj(s) && "only" in s) nd.show_in = { only: (s.only as string[]).map((x) => (x === from ? to : x)) };
      if (isObj(s) && "except" in s) nd.show_in = { except: (s.except as string[]).map((x) => (x === from ? to : x)) };
      if (d.per_scene && from in d.per_scene) {
        const { [from]: moved, ...rest } = d.per_scene;
        nd.per_scene = { ...rest, [to]: moved };
      }
      return nd;
    }),
  };
};

/** Instance `index`'s own differences in master layer `layerId` dropped (left out there: shown again). */
export const resetInstanceLayer = (t: VideoTimeline, index: number, layerId: string): VideoTimeline =>
  materialize({
    ...t,
    scenes: t.scenes.map((s, i) => {
      if (i !== index || !s.overrides?.layers || !(layerId in s.overrides.layers)) return s;
      const { [layerId]: _x, ...layers } = s.overrides.layers;
      const { layers: _l, ...rest } = s.overrides;
      const overrides: SceneOverrides = Object.keys(layers).length ? { ...rest, layers } : rest;
      if (Object.keys(overrides).length) return { ...s, overrides };
      const { overrides: _o, ...plain } = s;
      return plain as Scene;
    }),
  });

/** The scenes shared layer `id` shows in, by index. */
export const sharedScenes = (t: VideoTimeline, id: string): number[] => {
  const def = (t.components?.layers ?? []).find((l) => l.id === id);
  return def ? t.scenes.map((s, i) => (showsIn(def, s.id, masterLine(t, s.master)) ? i : -1)).filter((i) => i >= 0) : [];
};

/** The masters shared layer `id` names in its `show_in` (`@<master>`): every scene of theirs, new ones too. */
export const sharedMasters = (t: VideoTimeline, id: string): string[] => {
  const s = (t.components?.layers ?? []).find((l) => l.id === id)?.show_in;
  return isObj(s) && "only" in s ? (s.only as string[]).filter((x) => x.startsWith("@")).map((x) => x.slice(1)) : [];
};

/**
 * Shared layer `id` shown in exactly the scenes `sceneIds` (the first scene order kept), and in
 * every scene of the masters `masters` (new ones too: `@<master>`).
 */
export const setSharedScenes = (t: VideoTimeline, id: string, sceneIds: string[], masters: string[] = []): VideoTimeline => {
  const all = t.scenes.map((s) => s.id);
  const byMaster = (s: Scene) => masterLine(t, s.master).some((m) => masters.includes(m));
  const want = new Set([...sceneIds, ...t.scenes.filter(byMaster).map((s) => s.id)]);
  const left = all.filter((s) => !want.has(s));
  return materialize({
    ...t,
    components: withShared(t.components, id, (d) => {
      const nd = { ...d };
      if (masters.length) nd.show_in = { only: [...masters.map((m) => `@${m}`), ...t.scenes.filter((s) => want.has(s.id) && !byMaster(s)).map((s) => s.id)] };
      else if (left.length === 0) delete nd.show_in;
      else nd.show_in = left.length <= want.size ? { except: left } : { only: all.filter((s) => want.has(s)) };
      return nd;
    }),
  });
};

/**
 * Layer `index` of ordinary scene `sceneIndex` made to show how many instances master `masterId`
 * has: a counter's `to`, or a text's first number (or the number before it, when there is none).
 * Null when the layer cannot show a number.
 */
export const bindCount = (t: VideoTimeline, sceneIndex: number, index: number, masterId: string): VideoTimeline | null => {
  const scene = t.scenes[sceneIndex];
  const layer = scene?.layers?.[index] as unknown as Obj | undefined;
  if (!scene || !layer || !masterOf(t, masterId)) return null;
  const token = `${SLOT_OPEN}@count.${masterId}${SLOT_CLOSE}`;
  let field: string;
  let value: unknown;
  if (layer.kind === "counter") {
    field = "to";
    value = token;
  } else if (layer.kind === "text" && typeof layer.text === "string") {
    field = "text";
    value = /\d+/.test(layer.text) ? layer.text.replace(/\d+/, token) : `${token} ${layer.text}`;
  } else return null;
  const others = (t.components?.bound ?? []).filter((b) => !(b.scene === scene.id && b.layer === String(layer.id) && b.field === field));
  return materialize({ ...t, components: { ...t.components, bound: [...others, { scene: scene.id, layer: String(layer.id), field, value }] } });
};

/** The binding of `field` of layer `layerId` in scene `sceneId` removed: it keeps the number it shows. */
export const unbindCount = (t: VideoTimeline, sceneId: string, layerId: string): VideoTimeline => {
  const bound = (t.components?.bound ?? []).filter((b) => !(b.scene === sceneId && b.layer === layerId));
  const components: Components = { ...t.components, bound };
  if (!bound.length) delete components.bound;
  return { ...t, components };
};
