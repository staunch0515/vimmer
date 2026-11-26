// Waveforms on the timeline (P2 batch B): the `wave.json` peaks the import pipeline makes for every
// file with sound (contract section 2: `{"per_second": 50, "peaks": [0..255, ...]}`, absolute peaks
// mixed to mono), down-sampled to the pixel columns of a block. Pure; tested in
// test/editor-clip-trim.test.ts.

import type { VideoClip } from "../../src/types/timeline";
import { clipView, shownAt } from "./clipTrim";

export type Wave = { perSecond: number; peaks: number[] };

/** A `wave.json`, or null when it is not one. */
export const parseWave = (json: unknown): Wave | null => {
  if (!json || typeof json !== "object") return null;
  const o = json as { per_second?: unknown; peaks?: unknown };
  const perSecond = typeof o.per_second === "number" && o.per_second > 0 ? o.per_second : null;
  if (perSecond == null || !Array.isArray(o.peaks)) return null;
  return { perSecond, peaks: o.peaks.map((p) => (typeof p === "number" && Number.isFinite(p) ? Math.max(0, Math.min(255, p)) : 0)) };
};

/** The loudest peak of `wave` in [fromMs, toMs) of the file, 0..1 (0 outside the file). */
export const peakIn = (wave: Wave, fromMs: number, toMs: number): number => {
  const i0 = Math.max(0, Math.floor((fromMs * wave.perSecond) / 1000));
  const i1 = Math.min(wave.peaks.length, Math.max(i0 + 1, Math.ceil((toMs * wave.perSecond) / 1000)));
  let m = 0;
  for (let i = i0; i < i1; i += 1) if (wave.peaks[i] > m) m = wave.peaks[i];
  return m / 255;
};

/**
 * `columns` values (0..1), one per pixel column of a block that plays the file from `fromMs` to
 * `toMs` (file time, evenly): each is the loudest peak in its column's part of the file, so a
 * short loud sound never disappears when zoomed out. `gain` scales them (capped at 1).
 */
export const peakColumns = (wave: Wave, fromMs: number, toMs: number, columns: number, gain = 1): number[] => {
  const n = Math.max(0, Math.floor(columns));
  const step = (toMs - fromMs) / Math.max(1, n);
  return Array.from({ length: n }, (_, c) => Math.min(1, peakIn(wave, fromMs + c * step, fromMs + (c + 1) * step) * gain));
};

/**
 * The sound of a scene's clip (heard when `volume` > 0), over the scene's `sceneFrames` frames
 * in `columns` columns: the file plays from the trim start at the clip's speed, loops with its
 * picture, and is silent while the picture is frozen (src/audioPlan.ts `clipSound`). Scaled by
 * the clip's volume.
 */
export const clipSoundColumns = (wave: Wave, clip: VideoClip, fileMs: number | null, sceneFrames: number, fps: number, columns: number): number[] => {
  const n = Math.max(0, Math.floor(columns));
  const view = clipView(clip, fileMs, sceneFrames, fps);
  const sceneMs = (view.sceneFrames * 1000) / fps;
  const step = sceneMs / Math.max(1, n);
  const SUB = 4;
  const gain = clip.volume ?? 0;
  const loopEnd = view.playFrames != null ? view.ts + (view.playFrames * 1000 * view.speed) / fps : Infinity;
  return Array.from({ length: n }, (_, c) => {
    let m = 0;
    for (let k = 0; k < SUB; k += 1) {
      const from = c * step + (k * step) / SUB;
      const s = shownAt(clip, view, Math.floor((from * fps) / 1000 + 1e-6), fps, fileMs);
      if (s.kind === "freeze") continue;
      // This sub-step's stretch of the file, not past where the clip ends (or loops back).
      const to = Math.min(s.ms + (step / SUB) * view.speed, view.fit === "stretch" ? Infinity : loopEnd);
      m = Math.max(m, peakIn(wave, s.ms, Math.max(to, s.ms + 1)));
    }
    return Math.min(1, m * gain);
  });
};

/** An SVG path of vertical bars, one per column, centred on a box `height` high (viewBox units: 1 per column). */
export const wavePath = (cols: number[], height: number): string => {
  const mid = height / 2;
  const parts: string[] = [];
  cols.forEach((v, x) => {
    if (v <= 0.004) return;
    const h = Math.max(0.5, v * mid);
    parts.push(`M${x + 0.5} ${(mid - h).toFixed(1)}V${(mid + h).toFixed(1)}`);
  });
  return parts.join("");
};
