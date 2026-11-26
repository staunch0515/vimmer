// Dragging on the timeline what was only selectable before (P2 batch B): subtitle cues (move, trim
// either edge) and scene audio (its offset), with magnetic snapping. Pure; tested in
// test/editor-clip-trim.test.ts. All times on screen are display times (timeMap.ts); a cue is
// written back in saved cue time through `displayToCue`, the one conversion.

import type { SubtitleCue } from "../../src/types/timeline";
import { cueSpan, displayToCue, type TimeMap } from "./timeMap";

/**
 * Snaps a drag: `edges` are the dragged thing's edges (display ms) before the drag, `deltaMs` how
 * far the pointer moved. When an edge moved by `deltaMs` lands within `tolMs` of one of `points`,
 * the delta is changed so it lands exactly there (the closest pair wins). `guide`: where it snapped.
 */
export const snapDelta = (edges: number[], deltaMs: number, points: number[], tolMs: number): { delta: number; guide: number | null } => {
  let best: { delta: number; guide: number; err: number } | null = null;
  for (const e of edges) {
    for (const p of points) {
      const err = Math.abs(e + deltaMs - p);
      if (err <= tolMs && (!best || err < best.err)) best = { delta: p - e, guide: p, err };
    }
  }
  return best ? { delta: best.delta, guide: best.guide } : { delta: deltaMs, guide: null };
};

/** A cue is at least this long when trimmed on the timeline. */
export const MIN_CUE_MS = 200;

export type CueOp = "move" | "start" | "end";

/** The display edges a cue drag snaps (a move snaps either edge). */
export const cueEdges = (map: TimeMap, cue: SubtitleCue, op: CueOp): number[] => {
  const d = cueSpan(map, cue);
  return op === "move" ? [d.start, d.end] : op === "start" ? [d.start] : [d.end];
};

/**
 * Cue `cue` after a drag of `deltaMs` display time:
 * - move: both ends, inside the video; start / end: that edge, keeping the cue at least MIN_CUE_MS;
 * - written in saved cue time (`displayToCue`; both ends move with the shift of the scene the cue
 *   starts in, as the render does), so it shows exactly where it was dropped;
 * - a derived cue (`auto`) becomes the user's (P1 step 11: moved = edited), its times turned into
 *   saved time;
 * - word timings move with a moved cue; a trimmed cue drops them (the resolver times its words
 *   again, as after a text edit: src/subtitles/words.ts patchCue).
 */
export const dragCue = (map: TimeMap, cue: SubtitleCue, op: CueOp, deltaMs: number): SubtitleCue => {
  const d = cueSpan(map, cue);
  const total = Math.max(map.totalMs, d.end);
  let ds = d.start;
  let de = d.end;
  if (op === "move") {
    const len = d.end - d.start;
    ds = Math.max(0, Math.min(Math.round(d.start + deltaMs), Math.max(0, total - len)));
    de = ds + len;
  } else if (op === "start") {
    ds = Math.max(0, Math.min(Math.round(d.start + deltaMs), d.end - MIN_CUE_MS));
  } else {
    de = Math.min(total, Math.max(Math.round(d.end + deltaMs), d.start + MIN_CUE_MS));
  }
  const start = displayToCue(map, ds);
  const end = start + (de - ds);
  const { auto: _derived, words, ...rest } = cue;
  const out: SubtitleCue = { ...rest, start_ms: start, end_ms: end };
  if (words && op === "move") {
    const shift = start - cue.start_ms;
    out.words = words.map((w) => ({ ...w, start_ms: Math.max(0, w.start_ms + shift), end_ms: Math.max(0, w.end_ms + shift) }));
  }
  return out;
};

/** Whether a dragged cue differs from the original (a press without a move commits nothing). */
export const cueChanged = (a: SubtitleCue, b: SubtitleCue): boolean => a.start_ms !== b.start_ms || a.end_ms !== b.end_ms || !!a.auto !== !!b.auto;

/**
 * A scene audio's offset after its block was dragged `deltaMs`: never before the scene's start,
 * and starting at least 100 ms before the scene ends; a scene whose length follows its speech
 * (随旁白: offset + the file + 300 ms) grows with it instead, so only `maxMs` caps it.
 */
export const audioOffsetAfter = (offsetMs: number, deltaMs: number, sceneMs: number, grows: boolean, maxMs = 60_000): number => {
  const hi = grows ? maxMs : Math.max(0, sceneMs - 100);
  return Math.max(0, Math.min(hi, Math.round(offsetMs + deltaMs)));
};
