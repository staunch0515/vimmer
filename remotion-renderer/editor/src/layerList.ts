// The scene inspector's Layers tab (components/inspector/SceneEditor.tsx, components/LayerPanel.tsx):
// what a row of the layer list shows, searching and filtering a long list, and which of the two
// sub-tabs (Scene / Layers) a selection opens. Pure, so it is unit-tested with Node
// (test/editor-layer-list.test.ts).
import type { Layer, LayerKind } from "../../src/types/timeline";
import { splitLayers } from "../../src/motion/layers";
import type { Selection } from "./model";

export const KIND_LABEL: Record<LayerKind, string> = {
  text: "Text",
  shape: "Shape",
  image: "Image",
  icon: "Icon",
  video: "Video",
  lower_third: "Name bar",
  counter: "Counter",
  bar_chart: "Chart",
  progress_ring: "Ring",
  animation: "Animation",
};

export const kindLabel = (kind: string): string => KIND_LABEL[kind as LayerKind] ?? kind.replace(/_/g, " ");

const fileName = (path: unknown): string => (typeof path === "string" ? path.split("/").pop() ?? path : "");

/** A few words of what the layer shows: its text, file, title or values. Empty for a plain shape. */
export const layerPreview = (l: Layer): string => {
  const x = l as unknown as Record<string, unknown>;
  switch (l.kind) {
    case "text":
      return String(x.text ?? "").replace(/\s+/g, " ").trim();
    case "image":
    case "icon":
      return fileName(x.src);
    case "video":
      return fileName((x.clip as { src?: string } | undefined)?.src ?? x.src);
    case "lower_third":
      return [x.title, x.subtitle].filter((v) => typeof v === "string" && v.trim()).join(" · ");
    case "counter":
      return `${x.prefix ?? ""}${x.to ?? ""}${x.suffix ?? ""}`;
    case "bar_chart":
      return Array.isArray(x.bars) ? (x.bars as { label?: string }[]).map((b) => b.label ?? "").filter(Boolean).join(", ") : "";
    case "animation":
      return String(x.name ?? "").replace(/-/g, " ");
    case "progress_ring":
      return typeof x.value === "number" ? `${Math.round(x.value * 100)} %` : "";
    default:
      return "";
  }
};

/** When the layer is shown in its scene: "whole scene", or "1.2–4.0 s". */
export const layerTime = (l: Layer, sceneMs: number): string => {
  const start = Math.max(0, Math.min(l.start_ms ?? 0, sceneMs));
  const end = Math.max(start, Math.min(l.end_ms ?? sceneMs, sceneMs));
  if (start === 0 && end === sceneMs) return "whole scene";
  return `${(start / 1000).toFixed(1)}–${(end / 1000).toFixed(1)} s`;
};

/** Search and kind filter are offered once the list is longer than this. */
export const LIST_TOOLS_FROM = 7;

/** A row of the list: a layer, or where the scene's own text (its 文字 section) is drawn in the stack. */
export type LayerRow = { kind: "layer"; index: number } | { kind: "sceneText"; text: string };

/**
 * The rows of the layer list, top of the stack first: the layers above the scene text, the scene
 * text's own row (only when the scene has text: it is not a layer, it marks where that text is
 * drawn), then the layers below it. With a search text or a kind, only the layers that match (in
 * the same order), without the scene-text row. Matching is case-insensitive on the id, the kind
 * (and its label) and what the layer shows.
 */
export const layerRows = (layers: Layer[], query = "", kind: LayerKind | "" = "", sceneText: string | null = null): LayerRow[] => {
  const { below, above } = splitLayers(layers);
  const order = (ls: Layer[]) => [...ls].reverse().map((l) => layers.indexOf(l));
  const q = query.trim().toLowerCase();
  if (!q && !kind) {
    const text = (sceneText ?? "").replace(/\s+/g, " ").trim();
    const mark: LayerRow[] = text ? [{ kind: "sceneText", text }] : [];
    return [...order(above).map((index) => ({ kind: "layer" as const, index })), ...mark, ...order(below).map((index) => ({ kind: "layer" as const, index }))];
  }
  const hit = (l: Layer) =>
    (!kind || l.kind === kind) &&
    (!q || [l.id, l.kind, kindLabel(l.kind), layerPreview(l)].some((s) => s.toLowerCase().includes(q)));
  return [...order(above), ...order(below)].filter((i) => hit(layers[i])).map((index) => ({ kind: "layer", index }));
};

/** The kinds a scene's layers have, in the order of the add menu (for the kind filter). */
export const kindsIn = (layers: Layer[], all: LayerKind[]): LayerKind[] => all.filter((k) => layers.some((l) => l.kind === k));

export type SceneSubTab = "scene" | "layers";

/**
 * The sub-tab a new selection opens: a layer (picked on the canvas, the timeline or the list)
 * opens Layers; a keyframe of the scene's picture opens Scene (the picture section has it);
 * anything else keeps the one the user is on.
 */
export const subTabFor = (selection: Selection, current: SceneSubTab): SceneSubTab =>
  selection.kind === "layer" ? "layers" : selection.kind === "keyframe" ? "scene" : current;
