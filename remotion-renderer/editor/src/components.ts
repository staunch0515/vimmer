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

/** `v` with every `[[id]]` replaced (a string that is only one placeholder takes the value itself). */
export const fill = (v: unknown, values: Obj): unknown => {
  if (typeof v === "string") {
    const t = v.trim();
    if (t.startsWith(SLOT_OPEN) && t.endsWith(SLOT_CLOSE)) {
      const id = t.slice(2, -2);
      if (!id.includes(SLOT_OPEN) && !id.includes(SLOT_CLOSE) && id.trim() in values && values[id.trim()] !== null) return values[id.trim()];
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
      const value = values[after.slice(0, end).trim()];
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

/** Whether shared layer `shared` shows in scene `sceneId`. */
export const showsIn = (shared: Pick<SharedLayer, "show_in">, sceneId: string): boolean => {
  const s = shared.show_in;
  if (isObj(s) && "only" in s) return (s.only as string[]).includes(sceneId);
  if (isObj(s) && "except" in s) return !(s.except as string[]).includes(sceneId);
  return true;
};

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

export const sharedIds = (t: Pick<VideoTimeline, "components">): Set<string> => new Set((t.components?.layers ?? []).map((l) => l.id));
export const masterOf = (t: Pick<VideoTimeline, "components">, id: string | undefined): SceneMaster | undefined =>
  id === undefined ? undefined : (t.components?.scenes ?? []).find((m) => m.id === id);
const masterLayerIds = (m: SceneMaster): Set<string> => new Set(((m.scene.layers as Obj[] | undefined) ?? []).map((l) => String(l.id)));

/** One instance scene derived from its master, values and overrides; its extra layers kept after the master's. */
const deriveInstance = (scene: Scene, master: SceneMaster, shared: Set<string>): Scene => {
  const values = slotValues(master, scene.values as Obj | undefined);
  const overrides = (scene.overrides ?? {}) as SceneOverrides;
  const { layers: layerPatches, ...fields } = overrides;
  const own = merged(master.scene, fields);
  const masterLayers = ((own.layers as Obj[] | undefined) ?? []).flatMap((l) => {
    const patch = layerPatches?.[String(l.id)];
    if (patch === null) return [];
    return [patch ? merged(l, patch) : l];
  });
  own.layers = masterLayers;
  const filled = fill(own, values) as Obj;
  const ids = masterLayerIds(master);
  const extras = (scene.layers ?? []).filter((l) => !ids.has(l.id) && !shared.has(l.id));
  // A text left empty (an optional slot) takes its text layer with it, as in a filled video template.
  const kept = ((filled.layers as Obj[]) ?? []).filter((l) => !(l.kind === "text" && typeof l.text === "string" && l.text.trim() === ""));
  const out: Obj = { ...filled, layers: [...kept, ...extras] };
  // A spoken line left empty (an optional slot): the scene says nothing.
  if (isObj(out.narration) && typeof out.narration.text === "string" && out.narration.text.trim() === "") delete out.narration;
  for (const k of INSTANCE_KEYS) {
    if ((scene as unknown as Obj)[k] !== undefined) out[k] = (scene as unknown as Obj)[k];
    else delete out[k];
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
  if (!shared.length && !masters.length && !t.scenes.some((s) => s.master)) return t;
  const ids = sharedIds(t);
  const scenes = t.scenes.map((scene) => {
    let s = scene;
    const master = masterOf(t, s.master);
    if (master) s = deriveInstance(s, master, ids);
    const layers = (s.layers ?? []).filter((l) => !ids.has(l.id)) as unknown as Obj[];
    for (const def of shared) {
      if (!showsIn(def, s.id)) continue;
      const layer = merged(layerOf(def), def.per_scene?.[s.id]);
      layers.push(fitted(layer, s.duration_ms));
    }
    return { ...s, layers: layers as unknown as Layer[] };
  });
  return { ...t, scenes };
};

// ---- where a layer comes from ------------------------------------------------------------------

export type Provenance =
  | { kind: "shared"; id: string; overridden: string[] }
  | { kind: "master"; master: string; layer: string; overridden: string[]; bound: Record<string, string> }
  | { kind: "own" };

/** Where layer `index` of scene `sceneIndex` comes from: a shared layer, its scene's master, or the scene itself. */
export const provenance = (t: VideoTimeline, sceneIndex: number, index: number): Provenance => {
  const scene = t.scenes[sceneIndex];
  const layer = scene?.layers?.[index];
  if (!scene || !layer) return { kind: "own" };
  const def = (t.components?.layers ?? []).find((l) => l.id === layer.id);
  if (def) return { kind: "shared", id: def.id, overridden: Object.keys(def.per_scene?.[scene.id] ?? {}) };
  const master = masterOf(t, scene.master);
  const ml = ((master?.scene.layers as Obj[] | undefined) ?? []).find((l) => l.id === layer.id);
  if (master && ml) {
    const bound: Record<string, string> = {};
    for (const [k, v] of Object.entries(ml)) {
      const refs = typeof v === "string" ? slotRefs(v) : [];
      if (refs.length === 1) bound[k] = refs[0];
    }
    const patch = scene.overrides?.layers?.[layer.id];
    return { kind: "master", master: master.id, layer: layer.id, overridden: patch ? Object.keys(patch) : [], bound };
  }
  return { kind: "own" };
};

// ---- the scope of an edit ---------------------------------------------------------------------

/** Whether an edit of derived content changes its definition (every scene / the master) or this scene only. */
export type EditScope = "definition" | "scene";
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

const SCENE_SKIP = new Set(["id", "master", "values", "overrides", "layers", "text_pages"]);

/**
 * `next` (the document after an edit of materialized content) with what the edit changed in
 * derived content written back to its source, in `scope`. `prev` is the document before the
 * edit (materialized). Content that is not derived is left as it is.
 */
export const absorb = (prev: VideoTimeline, next: VideoTimeline, at: EditScope = scope): VideoTimeline => {
  let components = next.components;
  const hasAny = (prev.components?.layers?.length ?? 0) + (prev.components?.scenes?.length ?? 0) > 0;
  if (!hasAny || prev.components !== next.components) return next; // no components, or an operation that set them itself
  const prevById = new Map(prev.scenes.map((s) => [s.id, s]));
  const scenes = next.scenes.map((scene) => {
    const before = prevById.get(scene.id);
    if (!before) return scene;
    let out: Scene = scene;
    // Shared layers of this scene.
    for (const def of prev.components?.layers ?? []) {
      const a = before.layers?.find((l) => l.id === def.id) as unknown as Obj | undefined;
      const b = scene.layers?.find((l) => l.id === def.id) as unknown as Obj | undefined;
      if (a && !b && showsIn(def, scene.id)) {
        // Removed from this scene: it no longer shows here.
        components = withShared(components, def.id, (d) => ({ ...d, show_in: hidden(d.show_in, scene.id) }));
        continue;
      }
      if (!a || !b || same(a, b)) continue;
      const keys = changedKeys(a, b).filter((k) => k !== "id");
      if (!keys.length) continue;
      if (at === "definition") {
        components = withShared(components, def.id, (d) => {
          const nd = { ...d } as SharedLayer & Obj;
          for (const k of keys) {
            if (b[k] === undefined) delete nd[k];
            else nd[k] = b[k];
          }
          // This scene follows the definition again for what was changed.
          const own = { ...(d.per_scene?.[scene.id] ?? {}) };
          for (const k of keys) delete own[k];
          const per = { ...(d.per_scene ?? {}) };
          if (Object.keys(own).length) per[scene.id] = own;
          else delete per[scene.id];
          if (Object.keys(per).length) nd.per_scene = per;
          else delete nd.per_scene;
          return nd;
        });
      } else {
        components = withShared(components, def.id, (d) => {
          const base = layerOf(d);
          const own: Obj = { ...(d.per_scene?.[scene.id] ?? {}) };
          for (const k of keys) {
            if (same(base[k], b[k])) delete own[k];
            else own[k] = b[k] === undefined ? null : b[k];
          }
          const per = { ...(d.per_scene ?? {}) };
          if (Object.keys(own).length) per[scene.id] = own;
          else delete per[scene.id];
          const nd = { ...d } as SharedLayer;
          if (Object.keys(per).length) nd.per_scene = per;
          else delete nd.per_scene;
          return nd;
        });
      }
    }
    // An instance: its scene fields and its master's layers.
    const master = masterOf(prev, before.master);
    if (master && scene.master === before.master) {
      const values: Obj = { ...((scene.values as Obj | undefined) ?? {}) };
      let overrides: SceneOverrides = clone(scene.overrides ?? {});
      let masterScene: Obj = master.scene;
      const route = (template: unknown, key: string, bValue: unknown, setMaster: (v: unknown) => void, setOverride: (v: unknown) => void) => {
        if (typeof template === "string") {
          const inside = valueInside(template, bValue);
          if (inside) {
            values[inside.slot] = inside.value;
            return;
          }
        }
        if (at === "definition") setMaster(bValue);
        else setOverride(bValue === undefined ? null : bValue);
        void key;
      };
      // Scene fields.
      const sa = before as unknown as Obj;
      const sb = scene as unknown as Obj;
      for (const k of changedKeys(sa, sb).filter((k) => !SCENE_SKIP.has(k))) {
        const t = masterScene[k];
        if (isObj(t) && isObj(sb[k]) && (isObj(sa[k]) || sa[k] === undefined)) {
          // A nested field (the narration): its bound parts go to the values, the rest by scope.
          // Not shown before (a spoken line left empty): compared with the master's.
          const was = isObj(sa[k]) ? (sa[k] as Obj) : (t as Obj);
          const inner = { ...(t as Obj) };
          let changedOther = false;
          for (const ik of changedKeys(was, sb[k] as Obj)) {
            const it = (t as Obj)[ik];
            const inside = typeof it === "string" ? valueInside(it, (sb[k] as Obj)[ik]) : undefined;
            if (inside) values[inside.slot] = inside.value;
            else {
              inner[ik] = (sb[k] as Obj)[ik];
              changedOther = true;
            }
          }
          if (changedOther) {
            if (at === "definition") masterScene = { ...masterScene, [k]: inner };
            else overrides = { ...overrides, [k]: inner };
          }
          continue;
        }
        route(t, k, sb[k], (v) => (masterScene = v === undefined ? omit(masterScene, k) : { ...masterScene, [k]: v }), (v) => (overrides = { ...overrides, [k]: v }));
      }
      // The master's layers.
      const ids = masterLayerIds(master);
      const mLayers = (masterScene.layers as Obj[]) ?? [];
      let newMasterLayers = mLayers;
      for (const id of ids) {
        const a = before.layers?.find((l) => l.id === id) as unknown as Obj | undefined;
        const b = scene.layers?.find((l) => l.id === id) as unknown as Obj | undefined;
        const template = mLayers.find((l) => l.id === id) ?? {};
        if (a && !b) {
          if (at === "definition") newMasterLayers = newMasterLayers.filter((l) => l.id !== id);
          else overrides = { ...overrides, layers: { ...(overrides.layers ?? {}), [id]: null } };
          continue;
        }
        if (!a || !b || same(a, b)) continue;
        for (const k of changedKeys(a, b).filter((k) => k !== "id")) {
          route(
            template[k],
            k,
            b[k],
            (v) => (newMasterLayers = newMasterLayers.map((l) => (l.id === id ? (v === undefined ? omit(l, k) : { ...l, [k]: v }) : l))),
            (v) => (overrides = { ...overrides, layers: { ...(overrides.layers ?? {}), [id]: { ...(overrides.layers?.[id] ?? {}), [k]: v } } }),
          );
        }
      }
      if (newMasterLayers !== mLayers) masterScene = { ...masterScene, layers: newMasterLayers };
      if (masterScene !== master.scene) components = withMaster(components, master.id, (m) => ({ ...m, scene: masterScene }));
      out = { ...out, values } as Scene;
      if (Object.keys(overrides).length) out = { ...out, overrides };
      else {
        const { overrides: _o, ...rest } = out;
        out = rest as Scene;
      }
    }
    return out;
  });
  return { ...next, scenes, components };
};

const omit = (o: Obj, k: string): Obj => {
  const { [k]: _x, ...rest } = o;
  return rest;
};

/** `show_in` with `sceneId` taken out. */
const hidden = (s: ShowIn | undefined, sceneId: string): ShowIn => {
  if (isObj(s) && "only" in s) return { only: (s.only as string[]).filter((x) => x !== sceneId) };
  if (isObj(s) && "except" in s) return { except: [...new Set([...(s.except as string[]), sceneId])] };
  return { except: [sceneId] };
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
  const components = withShared(t.components, id, (d) => ({ ...d, show_in: hidden(d.show_in, scene.id) }));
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

/** Master `id` removed; its instances keep what they show as their own content. */
export const deleteMaster = (t: VideoTimeline, id: string): VideoTimeline => {
  const m = materialize(t);
  return {
    ...m,
    scenes: m.scenes.map((s) => {
      if (s.master !== id) return s;
      const { master: _m, values: _v, overrides: _o, ...rest } = s;
      return rest as Scene;
    }),
    components: { ...t.components, scenes: (t.components?.scenes ?? []).filter((x) => x.id !== id) },
  };
};

/** Values of instance `index` set (each checked against its slot); the scene derived again. */
export const setInstanceValues = (t: VideoTimeline, index: number, values: Obj): VideoTimeline =>
  materialize({ ...t, scenes: t.scenes.map((s, i) => (i === index ? { ...s, values: { ...((s.values as Obj) ?? {}), ...values } } : s)) });

/** The scene ids components name, renamed (`show_in`, `per_scene`). */
export const renameInComponents = (c: Components | undefined, from: string, to: string): Components | undefined => {
  if (!c?.layers?.length) return c;
  return {
    ...c,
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
  return def ? t.scenes.map((s, i) => (showsIn(def, s.id) ? i : -1)).filter((i) => i >= 0) : [];
};

/** Shared layer `id` shown in exactly the scenes `sceneIds` (the first scene order kept). */
export const setSharedScenes = (t: VideoTimeline, id: string, sceneIds: string[]): VideoTimeline => {
  const want = new Set(sceneIds);
  const all = t.scenes.map((s) => s.id);
  const left = all.filter((s) => !want.has(s));
  return materialize({
    ...t,
    components: withShared(t.components, id, (d) => {
      const nd = { ...d };
      if (left.length === 0) delete nd.show_in;
      else nd.show_in = left.length <= want.size ? { except: left } : { only: all.filter((s) => want.has(s)) };
      return nd;
    }),
  });
};
