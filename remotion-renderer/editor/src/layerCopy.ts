// A layer copied into other scenes: the same layer, under the same id, fitted to each scene's
// length. The copies are then independent layers; to keep one layer the same in several scenes,
// make it a shared layer instead (components.ts). Unit-tested in test/editor-layer-copy.test.ts.
import type { Layer, VideoTimeline } from "../../src/types/timeline";
import { MAX_LAYERS, MAX_VIDEO_LAYERS } from "./layers";

/** Why layer `index` of scene `sceneIndex` cannot be copied into scene `target`, or null. */
export const copyProblem = (t: VideoTimeline, sceneIndex: number, index: number, target: number): string | null => {
  const layer = t.scenes[sceneIndex]?.layers?.[index];
  const into = t.scenes[target];
  if (!layer || !into || target === sceneIndex) return "not a scene to copy into";
  const there = into.layers ?? [];
  const same = there.find((l) => l.id === layer.id);
  if (same) return same.kind === layer.kind ? "already has it" : `has another layer named “${layer.id}”`;
  if (there.length >= MAX_LAYERS) return `has ${MAX_LAYERS} layers, the most a scene holds`;
  if (layer.kind === "video" && there.filter((l) => l.kind === "video").length >= MAX_VIDEO_LAYERS) return `has ${MAX_VIDEO_LAYERS} video layers already`;
  return null;
};

/**
 * The layer fitted to a scene `sceneMs` long: its start and end inside the scene, and only the
 * keyframes that fall inside it (a keyframe after the scene's end is not valid).
 */
const fittedTo = (layer: Layer, sceneMs: number): Layer => {
  const out = JSON.parse(JSON.stringify(layer)) as Layer & { start_ms?: number; end_ms?: number; keyframes?: { at_ms: number }[] };
  if (out.start_ms !== undefined && out.start_ms >= sceneMs) out.start_ms = Math.max(0, sceneMs - 500);
  if (out.end_ms !== undefined && out.end_ms > sceneMs) delete out.end_ms;
  if (out.keyframes) {
    out.keyframes = out.keyframes.filter((k) => k.at_ms <= sceneMs);
    if (out.keyframes.length === 0) delete out.keyframes;
  }
  return out;
};

/**
 * `t` with layer `index` of scene `sceneIndex` copied (same id, on top of the others) into each
 * scene of `targets` it can go to; `copied` lists those, `skipped` the others with the reason.
 */
export const copyLayerTo = (
  t: VideoTimeline,
  sceneIndex: number,
  index: number,
  targets: number[],
): { timeline: VideoTimeline; copied: number[]; skipped: { scene: number; why: string }[] } => {
  const layer = t.scenes[sceneIndex]?.layers?.[index];
  const copied: number[] = [];
  const skipped: { scene: number; why: string }[] = [];
  if (!layer) return { timeline: t, copied, skipped };
  const scenes = t.scenes.map((s, si) => {
    if (!targets.includes(si)) return s;
    const why = copyProblem(t, sceneIndex, index, si);
    if (why) {
      skipped.push({ scene: si, why });
      return s;
    }
    copied.push(si);
    return { ...s, layers: [...(s.layers ?? []), fittedTo(layer, s.duration_ms)] };
  });
  return { timeline: copied.length ? { ...t, scenes } : t, copied, skipped };
};
