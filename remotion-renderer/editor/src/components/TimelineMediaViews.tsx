// What the timeline draws from derived media (P2 batch B): a scene's filmstrip (with its frozen
// tail and looped passes marked) and waveforms. The math is in clipTrim.ts / waveform.ts.

import { memo } from "react";
import type { VideoClip } from "../../../src/types/timeline";
import { clipSegments, clipView, stripSlots } from "../clipTrim";
import type { StripView } from "../timelineMedia";
import { clipSoundColumns, peakColumns, wavePath, type Wave } from "../waveform";

/** At most this many waveform columns per block (wider blocks stretch them). */
const MAX_COLUMNS = 1500;
const WAVE_H = 20;

export const columnsFor = (widthPx: number): number => Math.max(1, Math.min(MAX_COLUMNS, Math.round(widthPx)));

/** Vertical bars, one per column, stretched to the box (`cols` 0..1). */
export const WaveSvg = memo(({ cols, className, data }: { cols: number[]; className: string; data?: string }) => (
  <svg className={className} viewBox={`0 0 ${Math.max(1, cols.length)} ${WAVE_H}`} preserveAspectRatio="none" aria-hidden data-wave={data} data-wave-cols={cols.length}>
    <path d={wavePath(cols, WAVE_H)} vectorEffect="non-scaling-stroke" />
  </svg>
));

/** A sound file playing from `fromMs` to `toMs` of the file over a block `widthPx` wide. */
export const FileWave = ({ wave, fromMs, toMs, widthPx, gain = 1, data }: { wave: Wave; fromMs: number; toMs: number; widthPx: number; gain?: number; data?: string }) => (
  <WaveSvg className="block-wave" cols={peakColumns(wave, fromMs, toMs, columnsFor(widthPx), gain)} data={data} />
);

/**
 * The thumbnails along a scene block: what the scene shows of its clip (after trim, speed, loop,
 * freeze, stretch), one tile of the file's single sprite per tile-wide slot, at any zoom. The
 * frozen tail is dimmed and hatched, each repeat of a loop starts with a dashed line and ↻.
 * `strip` "pending": a quiet placeholder while the sprite is made or loads; null: nothing.
 */
export const SceneStrip = ({
  clip, fileMs, frames, fps, pps, strip, height, wave,
}: {
  clip: VideoClip; fileMs: number | null; frames: number; fps: number; pps: number;
  strip: StripView | "pending" | null; height: number;
  /** The clip's own sound when heard (volume > 0). */
  wave?: Wave | null;
}) => {
  const view = clipView(clip, fileMs, frames, fps);
  const segs = clipSegments(view, fps);
  const pxPerMs = pps / 1000;
  const widthPx = ((frames * 1000) / fps) * pxPerMs;
  let tiles: React.ReactNode = null;
  let tileList = "";
  if (strip && strip !== "pending") {
    const { geom, url } = strip;
    const tileW = (geom.tileWidth * height) / Math.max(1, geom.tileHeight);
    const slots = stripSlots(clip, fileMs, frames, fps, geom, tileW / pxPerMs);
    tileList = slots.map((s) => s.tile).join(",");
    tiles = slots.map((s, k) => (
      <div
        key={k}
        className={`strip-tile ${s.kind}`}
        style={{
          left: s.fromMs * pxPerMs,
          width: Math.max(1, (s.toMs - s.fromMs) * pxPerMs),
          backgroundImage: `url("${url}")`,
          backgroundSize: `${geom.tiles * tileW}px ${height}px`,
          backgroundPosition: `${-s.tile * tileW}px 0`,
        }}
      />
    ));
  }
  return (
    <div
      className={`scene-strip${strip === "pending" ? " pending" : ""}`}
      aria-hidden
      data-strip={strip === "pending" ? "pending" : strip ? "ready" : "none"}
      data-strip-tiles={tileList || undefined}
      data-clip-segments={segs.map((s) => `${s.kind}:${Math.round(s.fromMs)}-${Math.round(s.toMs)}`).join(",")}
    >
      {tiles}
      {segs.map((s, k) =>
        s.kind === "play" ? null : (
          <div
            key={`seg-${k}`}
            className={`clip-seg ${s.kind}`}
            style={{ left: s.fromMs * pxPerMs, width: Math.max(1, (s.toMs - s.fromMs) * pxPerMs) }}
            title={s.kind === "freeze" ? "The clip has finished: frozen on its last frame here" : `The clip restarts from its in point (pass ${s.pass + 1})`}
          >
            {(s.toMs - s.fromMs) * pxPerMs > 34 && <span className="clip-seg-label">{s.kind === "freeze" ? "Freeze" : "↻"}</span>}
          </div>
        ),
      )}
      {wave && (clip.volume ?? 0) > 0 && (
        <WaveSvg className="block-wave clip-sound" cols={clipSoundColumns(wave, clip, fileMs, frames, fps, columnsFor(widthPx))} data="clip" />
      )}
    </div>
  );
};

/**
 * The clip row's picture of a whole file: its tiles laid out on the timeline at `x(source ms)`,
 * from the file's start to its end (the unused parts are dimmed by the row).
 */
export const FileTiles = ({ strip, fileMs, x, height }: { strip: StripView; fileMs: number; x: (sourceMs: number) => number; height: number }) => {
  const { geom, url } = strip;
  const tileW = (geom.tileWidth * height) / Math.max(1, geom.tileHeight);
  const out: React.ReactNode[] = [];
  for (let i = 0; i < geom.tiles; i += 1) {
    const from = i * geom.intervalMs;
    if (from >= fileMs) break;
    const left = x(from);
    const width = Math.max(1, x(Math.min(fileMs, from + geom.intervalMs)) - left);
    out.push(
      <div
        key={i}
        className="strip-tile"
        style={{ left, width, top: 0, height, backgroundImage: `url("${url}")`, backgroundSize: `${geom.tiles * tileW}px ${height}px`, backgroundPosition: `${-i * tileW}px 0` }}
      />,
    );
  }
  return <>{out}</>;
};
