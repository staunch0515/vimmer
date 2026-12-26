// Media references of a timeline (the editor's copy of rust-core `vimmer_dsl::media_ref`).
//
// A media field names a file either by path (relative to the project folder or to `public/`, as
// always) or, for a file of the open project, as `asset:<id>`: the stable id of the project's
// media list (`media.json`), which survives renaming the file and replacing its content. The
// editor writes new references to project files by id and shows the file's current name, never
// the id. The composition (src/compositions) is always handed paths (`toPaths`).
//
// `forEachMediaRef` visits the same fields in the same order as the Rust visitors; the fixture
// test in test/editor-media-refs.test.ts pins the list.

import type { VideoTimeline } from "../../src/types/timeline";

export const ASSET_SCHEME = "asset:";

/** The id of an `asset:` reference, or null for a path. */
export const assetIdOf = (ref: string | null | undefined): string | null =>
  ref && ref.startsWith(ASSET_SCHEME) ? ref.slice(ASSET_SCHEME.length) : null;

/** True for `asset:` followed by a well-formed id (1-64 letters, digits, `_`, `-`). */
export const isAssetRef = (ref: string | null | undefined): boolean => {
  const id = assetIdOf(ref);
  return id !== null && /^[A-Za-z0-9_-]{1,64}$/.test(id);
};

export const assetRef = (id: string): string => `${ASSET_SCHEME}${id}`;

/** Where a reference is, for messages: the scene id (or Music, Voice-over, Brand) and the field. */
export type MediaSite = { user: string; field: string };

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => typeof v === "object" && v !== null && !Array.isArray(v);

/**
 * Calls `f(ref, site, set)` on every media field, in the Rust visitors' order: per scene its
 * image, audio source, video src, the src of its image / icon / video layers and its sound
 * effects; then the music source, the voice-over clips, the brand's
 * heading and body font files and its logo. `set` writes a new value into the
 * (mutable) object given.
 */
export const forEachMediaRef = (t: unknown, f: (ref: string, site: MediaSite, set: (v: string) => void) => void): void => {
  if (!isObj(t)) return;
  const visit = (o: unknown, key: string, site: MediaSite) => {
    if (isObj(o) && typeof o[key] === "string") f(o[key] as string, site, (v) => (o[key] = v));
  };
  const visitScene = (scene: Record<string, unknown>, user: string) => {
    visit(scene, "image", { user, field: "image" });
    visit(scene.audio, "source", { user, field: "audio source" });
    visit(scene.video, "src", { user, field: "video src" });
    for (const layer of Array.isArray(scene.layers) ? scene.layers : []) {
      if (isObj(layer) && (layer.kind === "image" || layer.kind === "icon" || layer.kind === "video")) {
        visit(layer, "src", { user, field: `layer ${String(layer.id ?? "")} src` });
      }
      if (isObj(layer) && layer.kind === "animation" && Array.isArray(layer.pictures)) {
        const pics = layer.pictures as unknown[];
        pics.forEach((p, k) => typeof p === "string" && p && f(p, { user, field: `layer ${String(layer.id ?? "")} src` }, (v) => (pics[k] = v)));
      }
    }
    (Array.isArray(scene.sfx) ? scene.sfx : []).forEach((fx, k) => visit(fx, "src", { user, field: `sound effect ${k + 1} src` }));
  };
  // The picture and clip slots of each scene master (vimmer-dsl media_ref.rs `file_slots`).
  const components = isObj(t.components) ? t.components : null;
  const masters = components && Array.isArray(components.scenes) ? components.scenes.filter(isObj) : [];
  // A master based on another has the slots of the masters it is based on too.
  const lineOf = (m: Record<string, unknown>): Record<string, unknown>[] => {
    const out: Record<string, unknown>[] = [];
    for (let at: Record<string, unknown> | undefined = m; at && !out.includes(at); ) {
      out.push(at);
      const base: unknown = isObj(at.scene) ? at.scene.master : undefined;
      at = typeof base === "string" ? masters.find((x) => x.id === base) : undefined;
    }
    return out;
  };
  const fileSlots = masters.flatMap((m) =>
    [...new Set(lineOf(m).flatMap((d) => (Array.isArray(d.slots) ? d.slots.filter(isObj) : []).filter((x) => x.kind === "image" || x.kind === "video").map((x) => String(x.id))))].map((slot) => ({
      master: String(m.id),
      slot,
    })),
  );
  const scenes = Array.isArray(t.scenes) ? t.scenes : [];
  scenes.forEach((scene, i) => {
    if (!isObj(scene)) return;
    const user = typeof scene.id === "string" ? scene.id : `scene ${i + 1}`;
    visitScene(scene, user);
    // An instance's picture and clip values.
    if (typeof scene.master === "string" && isObj(scene.values)) {
      for (const fs of fileSlots) if (fs.master === scene.master) visit(scene.values, fs.slot, { user, field: `value ${fs.slot}` });
    }
  });
  visit(t.music, "source", { user: "Music", field: "music source" });
  for (const clip of Array.isArray(t.voiceover) ? t.voiceover : []) visit(clip, "source", { user: "Voice-over", field: `voice-over clip ${isObj(clip) ? String(clip.id ?? "") : ""} source` });
  if (isObj(t.brand)) {
    const fonts = t.brand.fonts;
    if (isObj(fonts)) for (const role of ["heading", "body"]) visit(fonts[role], "src", { user: "Brand", field: `brand ${role} font src` });
    visit(t.brand.logo, "src", { user: "Brand", field: "brand logo src" });
  }
  // The components: every shared layer, every master's scene and its picture and clip examples.
  if (components) {
    for (const layer of Array.isArray(components.layers) ? components.layers.filter(isObj) : []) {
      if (layer.kind === "image" || layer.kind === "icon" || layer.kind === "video") {
        visit(layer, "src", { user: `Shared layer “${String(layer.id ?? "")}”`, field: `layer ${String(layer.id ?? "")} src` });
      }
    }
    for (const m of masters) {
      const user = `Scene master “${String(m.id ?? "")}”`;
      if (isObj(m.scene)) {
        visitScene(m.scene, user);
        // Based on another master: the pictures and clips it gives that master's slots.
        const base = m.scene.master;
        if (typeof base === "string" && isObj(m.scene.values)) for (const fs of fileSlots) if (fs.master === base) visit(m.scene.values, fs.slot, { user, field: `value ${fs.slot}` });
      }
      for (const slot of Array.isArray(m.slots) ? m.slots.filter(isObj) : []) {
        if (slot.kind === "image" || slot.kind === "video") visit(slot, "example", { user, field: `slot ${String(slot.id ?? "")} example` });
      }
    }
  }
};

/** Every media reference of the timeline, in order. */
export const mediaRefs = (t: unknown): string[] => {
  const out: string[] = [];
  forEachMediaRef(t, (r) => out.push(r));
  return out;
};

export const hasAssetRefs = (t: unknown): boolean => mediaRefs(t).some((r) => assetIdOf(r) !== null);

/**
 * The timeline with `convert` applied to every media field (null: unchanged). The input is never
 * changed; when nothing changes, the very same object is returned (React memos stay valid).
 */
export const mapMediaRefs = <T>(t: T, convert: (ref: string) => string | null): { timeline: T; changed: number } => {
  let changed = 0;
  forEachMediaRef(t, (r) => {
    const next = convert(r);
    if (next !== null && next !== r) changed += 1;
  });
  if (changed === 0) return { timeline: t, changed: 0 };
  const copy = JSON.parse(JSON.stringify(t)) as T;
  forEachMediaRef(copy, (r, _site, set) => {
    const next = convert(r);
    if (next !== null && next !== r) set(next);
  });
  return { timeline: copy, changed };
};

/** Paths → ids: every path that names a file of the media list (`idOfPath`) becomes `asset:<id>`. */
export const toIds = <T>(t: T, idOfPath: (path: string) => string | null | undefined): { timeline: T; changed: number } =>
  mapMediaRefs(t, (r) => {
    if (assetIdOf(r) !== null) return null;
    const id = idOfPath(r);
    return id ? assetRef(id) : null;
  });

/** Ids → paths: every `asset:<id>` the list knows (`pathOfId`) becomes its current path; others stay. */
export const toPaths = <T>(t: T, pathOfId: (id: string) => string | null | undefined): { timeline: T; changed: number } =>
  mapMediaRefs(t, (r) => {
    const id = assetIdOf(r);
    if (id === null) return null;
    return pathOfId(id) ?? null;
  });

/** The last part of a path (`assets/clips/a.mp4` → `a.mp4`). */
export const fileName = (path: string): string => path.split("/").pop() || path;

/**
 * What the UI shows for a reference: a path as it is written; a file named by id by its current
 * name (`pathOfId`), or "Missing file" when the project does not know it. Never the raw id.
 */
export const refLabel = (ref: string, pathOfId: (id: string) => string | null | undefined, full = false): string => {
  const id = assetIdOf(ref);
  if (id === null) return ref;
  const path = pathOfId(id);
  if (!path) return "Missing file";
  return full ? path : fileName(path);
};

/** VideoTimeline-typed conveniences. */
export const timelineToPaths = (t: VideoTimeline, pathOfId: (id: string) => string | null | undefined): VideoTimeline =>
  toPaths(t, pathOfId).timeline;
