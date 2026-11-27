// The assistant choosing media by content (P3-2), as the panel shows it: the files a proposal
// puts in scenes (name, thumbnail, the reason the assistant gave) and the hint when files of
// the project are not analyzed. Pure functions, tested in test/editor-media-choice.test.ts.
import type { VideoTimeline } from "../../src/types/timeline";
import { assetIdOf } from "./mediaRefs";
import { unanalyzed } from "./studio/assetInsight";
import type { AssetInfo } from "./studio/types";

/** One entry of a proposal's `media` (`edit_claude::MediaChoice`). */
export type MediaChoice = {
  scene_id: string;
  asset: string;
  field: string;
  name?: string;
  path?: string;
  kind?: string;
  trim_start_ms?: number;
  trim_end_ms?: number;
  reason: string | null;
};

export type ChoiceRow = {
  sceneId: string;
  /** "第 2 幕" (by the proposed timeline's order). */
  scene: string;
  /** Where in the scene: "背景视频", "背景图片", "图层 logo". */
  place: string;
  /** The file's name (a file the panel does not know: the reference). */
  name: string;
  kind: string | null;
  /** The panel's file (for the thumbnail), when known. */
  asset: AssetInfo | null;
  /** "0.0–6.0 秒" for a clip with a trim; null otherwise. */
  trim: string | null;
  /** The reason given, else null (the panel then shows the explanation). */
  reason: string | null;
  /** Where the thumbnail shows the file (ms). */
  thumbAtMs: number;
};

const s1 = (ms: number) => (ms / 1000).toFixed(1);

const place = (field: string): string =>
  field === "video" ? "Background video" : field === "image" ? "Background image" : field.startsWith("layer ") ? `Layer ${field.slice(6)}` : field;

/** The file of `ref` among the panel's assets (by id, else by path). */
export const assetOfRef = (assets: AssetInfo[], ref: string): AssetInfo | null => {
  const id = assetIdOf(ref);
  return (id !== null ? assets.find((a) => a.id === id) : assets.find((a) => a.path === ref)) ?? null;
};

/** The rows for a proposal's media changes, in scene order. */
export const choiceRows = (media: MediaChoice[] | undefined, timeline: VideoTimeline, assets: AssetInfo[]): ChoiceRow[] => {
  const index = (id: string) => timeline.scenes.findIndex((s) => s.id === id);
  return [...(media ?? [])]
    .sort((a, b) => index(a.scene_id) - index(b.scene_id))
    .map((m) => {
      const asset = assetOfRef(assets, m.asset);
      const start = m.trim_start_ms ?? 0;
      const trimmed = m.trim_start_ms !== undefined && (m.trim_start_ms > 0 || m.trim_end_ms !== undefined);
      const end = m.trim_end_ms ?? asset?.durationMs ?? null;
      const i = index(m.scene_id);
      return {
        sceneId: m.scene_id,
        scene: i >= 0 ? `Scene ${i + 1}` : m.scene_id,
        place: place(m.field),
        name: m.name ?? asset?.name ?? m.asset,
        kind: m.kind ?? asset?.kind ?? null,
        asset,
        trim: trimmed && end !== null ? `${s1(start)}–${s1(end)} s` : null,
        reason: m.reason?.trim() ? m.reason.trim() : null,
        thumbAtMs: start + 100,
      };
    });
};

/** The one-line hint under the chat when project files are not analyzed; null when all are. */
export const analysisHint = (assets: AssetInfo[]): { count: number; text: string } | null => {
  const n = unanalyzed(assets).filter((a) => a.kind === "video" || a.kind === "image").length;
  if (n === 0) return null;
  return { count: n, text: `${n} media files have not been analyzed, so the assistant can only choose by file name, duration and transcript. After analysis it can choose by picture content.` };
};
