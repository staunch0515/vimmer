// Same-named layers edited together. A layer often appears in several scenes as copies: the brand
// line of a template on every screen, the backdrop shapes, a corner tag. They are separate layers
// (each scene owns its layers), so without help a change has to be made in each. Here a layer's
// "twins" are the layers of the other scenes with the same id and kind (ids are unique within a
// scene, so there is at most one per scene), and an edit of one can be applied to all of them in
// one undo step.
//
// What is shared: the fields an edit changes (text, position, size, color, style, timing, even the
// id), nothing else, so twins keep their own other differences. Never their keyframes: animation
// is per scene (a progress bar's keyframes differ in every scene on purpose).
//
// Twins are split in two: copies (equal to the layer apart from their keyframes, like a template's
// brand line on every customer screen) and the others (same name, set up differently, like the same
// brand line drawn large on the opening). By default an edit goes to the copies and not to the
// others; the user can switch either, per layer id, for this editing session. Pure except the small
// choice store; unit-tested in test/editor-layer-links.test.ts.
import type { Layer, VideoTimeline } from "../../src/types/timeline";
import type { Action } from "./state";

export type LayerAt = { sceneIndex: number; index: number };

/** The layers of the other scenes with the same id and kind as layer `index` of scene `sceneIndex`, in scene order. */
export const twinsOf = (t: VideoTimeline, sceneIndex: number, index: number): LayerAt[] => {
  const layer = t.scenes[sceneIndex]?.layers?.[index];
  if (!layer) return [];
  const out: LayerAt[] = [];
  t.scenes.forEach((s, si) => {
    if (si === sceneIndex) return;
    const i = (s.layers ?? []).findIndex((l) => l.id === layer.id && l.kind === layer.kind);
    if (i >= 0) out.push({ sceneIndex: si, index: i });
  });
  return out;
};

const withoutKeyframes = (l: Layer): string => {
  const { keyframes: _k, ...rest } = l as Layer & { keyframes?: unknown };
  return JSON.stringify(rest, Object.keys(rest).sort());
};

/** The twins that are copies of the layer (equal to it in everything but their keyframes), and the others. */
export const splitTwins = (t: VideoTimeline, sceneIndex: number, index: number): { copies: LayerAt[]; others: LayerAt[] } => {
  const layer = t.scenes[sceneIndex]?.layers?.[index];
  const copies: LayerAt[] = [];
  const others: LayerAt[] = [];
  if (!layer) return { copies, others };
  const own = withoutKeyframes(layer);
  for (const w of twinsOf(t, sceneIndex, index)) {
    (withoutKeyframes(t.scenes[w.sceneIndex].layers![w.index]) === own ? copies : others).push(w);
  }
  return { copies, others };
};

// ---- the user's choice, per layer id (this editing session; not saved in the project) -----------

export type LinkPart = "copies" | "others";
const choices = new Map<string, Partial<Record<LinkPart, boolean>>>();
const listeners = new Set<() => void>();

export const linkKey = (l: Pick<Layer, "id" | "kind">): string => `${l.kind}:${l.id}`;

/** Whether an edit also goes to the copies (default on) and to the same-named layers that differ (default off). */
export const linkChoice = (layer: Pick<Layer, "id" | "kind">): Record<LinkPart, boolean> => {
  const c = choices.get(linkKey(layer)) ?? {};
  return { copies: c.copies ?? true, others: c.others ?? false };
};

export const setLinked = (layer: Pick<Layer, "id" | "kind">, part: LinkPart, on: boolean): void => {
  choices.set(linkKey(layer), { ...choices.get(linkKey(layer)), [part]: on });
  listeners.forEach((f) => f());
};

/** The layers an edit of layer `index` of scene `sceneIndex` also changes, as chosen. */
export const linkTargets = (t: VideoTimeline, sceneIndex: number, index: number): LayerAt[] => {
  const layer = t.scenes[sceneIndex]?.layers?.[index];
  if (!layer) return [];
  const { copies, others } = splitTwins(t, sceneIndex, index);
  const c = linkChoice(layer);
  return [...(c.copies ? copies : []), ...(c.others ? others : [])].sort((a, b) => a.sceneIndex - b.sceneIndex);
};

/** For React (useSyncExternalStore): re-render when a choice changes. */
export const subscribeLinks = (f: () => void): (() => void) => {
  listeners.add(f);
  return () => listeners.delete(f);
};
let version = 0;
subscribeLinks(() => (version += 1));
export const linksVersion = (): number => version;

/** Forget every choice (tests; a new document). */
export const resetLinks = (): void => {
  choices.clear();
  listeners.forEach((f) => f());
};

// ---- an edit of one, applied to all ---------------------------------------------------------

/**
 * `action` with its layer edit applied to the chosen same-named layers too (`linkTargets`): a `patchLayer`
 * becomes one `patchLayers` (one undo step) with the same patch for the layer and the patch less
 * `keyframes` for each twin. A typed edit (`coalesce`) keeps its coalescing. Anything else is
 * returned as it is.
 */
export const linkAction = (t: VideoTimeline, action: Action, targets = linkTargets): Action => {
  if (action.type === "coalesce") {
    const inner = linkAction(t, action.action, targets);
    return inner === action.action ? action : { ...action, action: inner };
  }
  if (action.type !== "patchLayer") return action;
  const twins = targets(t, action.sceneIndex, action.index);
  if (twins.length === 0) return action;
  const { keyframes: _k, ...shared } = action.patch as Record<string, unknown>;
  if (Object.keys(shared).length === 0) return action;
  return {
    type: "patchLayers",
    edits: [
      { sceneIndex: action.sceneIndex, index: action.index, patch: action.patch },
      ...twins.map((w) => ({ ...w, patch: shared })),
    ],
  };
};
