// Visual trimming of a scene's background clip on the timeline (P2 batch B): what the scene block
// shows of its clip (filmstrip tiles, frozen tail, looped passes), the trim / slip gestures, and
// spreading one file over several scenes. Pure (type imports and the clip frame math only);
// tested in test/editor-clip-trim.test.ts.
//
// Time: the scene's length here is its DISPLAY length (timeMap.ts spans: whole frames of the
// resolved timeline); the clip's frames on it follow src/motion/video.ts (`clipTimeAt`), the one
// mapping the preview and the render use, so a tile drawn under frame f is the frame shown there.
//
// Source times are snapped to the 30 fps frame grid (`gridMs`): the first whole millisecond inside
// frame k, so the proxy (frame n = source n/30 s), the Remotion fallback and the scheduler's trim
// all land on the same source frame.

import type { FitTime, Scene, VideoClip, VideoTimeline } from "../../src/types/timeline";
import { clipFrames, clipSourceMs, clipTimeAt } from "../../src/motion/video";
import { msToFrames } from "../../src/layout";
import { MIN_SCENE_MS, sceneFloorMs } from "./model";
import { sceneClip, withClipSound } from "./background";

/** The filmstrip of a file (contract section 2): tile i shows the source at i × intervalMs. */
export type StripGeometry = { tiles: number; tileWidth: number; tileHeight: number; intervalMs: number };

const frameDur = (fps: number) => 1000 / fps;

/** Source time `ms` on the frame grid: frame k = round(ms·fps/1000), as the first whole ms in it. */
export const gridMs = (ms: number, fps: number): number => {
  const k = Math.round((ms * fps) / 1000);
  return Math.ceil((k * 1000) / fps - 1e-9);
};

/** The tile of `strip` nearest source time `ms`. */
export const tileAt = (strip: StripGeometry, ms: number): number =>
  Math.max(0, Math.min(strip.tiles - 1, Math.round(ms / Math.max(1, strip.intervalMs))));

// ---- What a scene shows of its clip ----------------------------------------------------------

/** A clip as it plays over a scene of `sceneFrames` frames. */
export type ClipView = {
  /** Trim start (ms in the file). */
  ts: number;
  /** Effective end in the file (trim end, cut to the file), null when unknown. */
  te: number | null;
  /** te − ts; null when unknown. */
  sourceMs: number | null;
  /** The speed it plays at (stretch: fitted to the scene). */
  speed: number;
  /** Frames it plays before freezing or looping (unclamped by the scene); null when unknown. */
  playFrames: number | null;
  sceneFrames: number;
  fit: FitTime;
};

export const clipView = (clip: VideoClip, fileMs: number | null, sceneFrames: number, fps: number): ClipView => {
  const ts = clip.trim_start_ms ?? 0;
  const sourceMs = clipSourceMs(clip, fileMs);
  const fit = clip.fit_time ?? "freeze";
  const span = Math.max(1, sceneFrames);
  if (sourceMs == null) return { ts, te: null, sourceMs: null, speed: clip.speed ?? 1, playFrames: null, sceneFrames: span, fit };
  const speed = fit === "stretch" ? sourceMs / ((span * 1000) / fps) : clip.speed ?? 1;
  const playFrames = fit === "stretch" ? span : clipFrames(sourceMs, speed, fps);
  return { ts, te: ts + sourceMs, sourceMs, speed, playFrames, sceneFrames: span, fit };
};

export type ShownKind = "play" | "freeze" | "loop";

/** What frame `frame` of the scene shows: the source ms (clipTimeAt) and whether it is frozen or a repeat. */
export const shownAt = (clip: VideoClip, view: ClipView, frame: number, fps: number, fileMs: number | null): { ms: number; kind: ShownKind; pass: number } => {
  const t = clipTimeAt(clip, frame, view.sceneFrames, fps, fileMs);
  const f = Math.max(0, frame);
  if (view.playFrames == null || view.fit === "stretch") return { ms: t.fileMs, kind: "play", pass: 0 };
  const n = Math.max(1, view.playFrames);
  if (view.fit === "loop") {
    const pass = Math.floor(f / n);
    return { ms: t.fileMs, kind: pass > 0 ? "loop" : "play", pass };
  }
  return { ms: t.fileMs, kind: f >= n ? "freeze" : "play", pass: 0 };
};

/** The parts of the scene: playing, frozen on the last frame, each repeat of a loop (scene ms). */
export type ClipSegment = { fromMs: number; toMs: number; kind: ShownKind; pass: number };

export const clipSegments = (view: ClipView, fps: number): ClipSegment[] => {
  const end = (view.sceneFrames * 1000) / fps;
  const at = (f: number) => Math.min(end, (f * 1000) / fps);
  if (view.playFrames == null || view.fit === "stretch" || view.playFrames >= view.sceneFrames) return [{ fromMs: 0, toMs: end, kind: "play", pass: 0 }];
  const n = Math.max(1, view.playFrames);
  if (view.fit === "freeze") return [{ fromMs: 0, toMs: at(n), kind: "play", pass: 0 }, { fromMs: at(n), toMs: end, kind: "freeze", pass: 0 }];
  const out: ClipSegment[] = [];
  for (let pass = 0; pass * n < view.sceneFrames; pass += 1) {
    out.push({ fromMs: at(pass * n), toMs: at((pass + 1) * n), kind: pass === 0 ? "play" : "loop", pass });
  }
  return out;
};

/** One thumbnail on a scene block: scene ms it covers, the tile, and what that part of the scene is. */
export type StripSlot = { fromMs: number; toMs: number; tile: number; kind: ShownKind; pass: number };

/**
 * The thumbnails along a scene of `sceneFrames` frames, each `slotMs` of scene time wide (the
 * tile's width on screen), at most `maxSlots` (wider slots then). Each shows the tile of the
 * source frame on screen at the slot's start.
 */
export const stripSlots = (
  clip: VideoClip,
  fileMs: number | null,
  sceneFrames: number,
  fps: number,
  strip: StripGeometry,
  slotMs: number,
  maxSlots = 400,
): StripSlot[] => {
  const view = clipView(clip, fileMs, sceneFrames, fps);
  const end = (view.sceneFrames * 1000) / fps;
  let step = Math.max(1, slotMs);
  if (end / step > maxSlots) step = end / maxSlots;
  const out: StripSlot[] = [];
  for (let from = 0; from < end - 1e-6; from += step) {
    const frame = Math.floor((from * fps) / 1000 + 1e-6);
    const s = shownAt(clip, view, frame, fps, fileMs);
    out.push({ fromMs: from, toMs: Math.min(end, from + step), tile: tileAt(strip, s.ms), kind: s.kind, pass: s.pass });
  }
  return out;
};

// ---- Trim and slip ---------------------------------------------------------------------------

export type TrimEdge = "in" | "out" | "slip";

/** The scene and clip a trim gesture starts from. */
export type TrimStart = {
  clip: VideoClip;
  /** The file's length (null: unknown; then only a clip with a trim end can be trimmed). */
  fileMs: number | null;
  /** The scene's display length in frames. */
  sceneFrames: number;
  fps: number;
  /** The scene follows its clip (`duration_mode: "clip"`): trimming changes its length. */
  follow: boolean;
  /** The scene's saved `duration_ms` (its minimum when it follows the clip). */
  durationMs: number;
  /** The shortest the scene may be for what is timed inside it (model.ts sceneFloorMs). */
  floorMs: number;
};

export const trimStartOf = (scene: Scene, fileMs: number | null, sceneFrames: number, fps: number): TrimStart | null =>
  scene.video
    ? { clip: scene.video, fileMs, sceneFrames, fps, follow: scene.duration_mode === "clip", durationMs: scene.duration_ms, floorMs: sceneFloorMs(scene) }
    : null;

export type TrimOutcome = {
  clip: VideoClip;
  trimStart: number;
  trimEnd: number;
  /** How long the clip plays after the gesture (ms, speed applied; stretch: speed 1). */
  playMs: number;
  /** The scene's display length after it (frames): changes only when the scene follows the clip. */
  sceneFrames: number;
  /** The new `duration_ms` (a scene that follows its clip, trimmed below its minimum), else undefined. */
  durationMs?: number;
  /** A bound stopped the gesture (an end of the file, the shortest clip). */
  limited: boolean;
  /** The one `patchScene` the gesture commits. */
  patch: Partial<Scene>;
};

/** Options of a gesture: snap the handle onto these scene-relative display times when within `tolMs`. */
export type TrimSnap = { points?: number[]; tolMs?: number };

const playSpeed = (clip: VideoClip) => (clip.fit_time === "stretch" ? 1 : clip.speed ?? 1);

/**
 * Where trim `edge` ends after the pointer moved `deltaMs` of display time. The handles move on
 * the source as it lies under the scene at the start of the gesture (x = scene start + (source −
 * trim start) / speed), so the handle stays under the pointer:
 * - "in" moves the trim start, "out" the trim end, "slip" both by the same amount (dragging the
 *   picture right shows earlier source: both points go back);
 * - points land on the frame grid, never past the file's ends, and the clip keeps at least one
 *   frame (a scene that follows its clip: at least the scene's floor, so the scene can follow);
 * - a scene that follows its clip (`follow`) takes the clip's new play length; a minimum
 *   (`duration_ms`) above it is lowered with it, never below the floor. Any other scene keeps its
 *   length: what is left over freezes or loops, what is beyond is not played.
 * Null when the clip's end in the file is unknown.
 */
export const trimGesture = (start: TrimStart, edge: TrimEdge, deltaMs: number, snap: TrimSnap = {}): TrimOutcome | null => {
  const { clip, fileMs, fps } = start;
  const fileEnd = fileMs ?? (clip.trim_end_ms != null ? clip.trim_end_ms : null);
  if (fileEnd == null) return null;
  const view = clipView(clip, fileMs ?? fileEnd, start.sceneFrames, fps);
  const ts0 = view.ts;
  const te0 = view.te ?? fileEnd;
  // The speed that maps display time to source time under the scene now (stretch: as fitted).
  const s0 = view.speed > 0 ? view.speed : 1;
  const sp = playSpeed(clip);
  const minPlay = start.follow ? Math.max(MIN_SCENE_MS, start.floorMs) : frameDur(fps);
  const minSource = Math.min(minPlay * sp, Math.max(1, fileEnd));
  const snapped = (x: number, extra: number[] = []): number => {
    const tol = snap.tolMs ?? 0;
    let best = x;
    let err = Infinity;
    for (const p of [...(snap.points ?? []), ...extra]) {
      const e = Math.abs(p - x);
      if (e <= tol && e < err) {
        best = p;
        err = e;
      }
    }
    return best;
  };
  let ts = ts0;
  let te = te0;
  let limited = false;
  const clampTo = (v: number, lo: number, hi: number) => {
    const c = Math.max(lo, Math.min(hi, v));
    if (c !== v) limited = true;
    return c;
  };
  const sceneMs = (start.sceneFrames * 1000) / fps;
  // A point that has not moved stays exactly where it was (even off the frame grid).
  const grid = (v: number, was: number) => (Math.abs(v - was) < 1e-6 ? was : gridMs(v, fps));
  if (edge === "in") {
    const x = snapped(deltaMs);
    ts = clampTo(grid(ts0 + x * s0, ts0), 0, Math.max(0, Math.floor(te0 - minSource)));
  } else if (edge === "out") {
    const p0 = (te0 - ts0) / s0;
    const x = snapped(p0 + deltaMs, start.follow ? [] : [sceneMs]);
    te = clampTo(grid(ts0 + x * s0, te0), Math.min(fileEnd, Math.ceil(ts0 + minSource)), fileEnd);
  } else if (deltaMs !== 0) {
    // Dragging the picture right shows earlier source.
    const d = clampTo(gridMs(ts0 - deltaMs * s0, fps) - ts0, -ts0, fileEnd - te0);
    ts = ts0 + d;
    te = te0 + d;
  }
  const next: VideoClip = { ...clip };
  if (ts > 0) next.trim_start_ms = ts;
  else delete next.trim_start_ms;
  // An untrimmed end stays untrimmed while it is still the file's end.
  if (clip.trim_end_ms == null && fileMs != null && te >= fileMs) delete next.trim_end_ms;
  else next.trim_end_ms = te;
  const playMs = Math.round((te - ts) / sp);
  let sceneFrames = start.sceneFrames;
  let durationMs: number | undefined;
  const patch: Partial<Scene> = { video: next };
  if (start.follow) {
    if (playMs < start.durationMs) {
      durationMs = Math.max(start.floorMs, playMs);
      if (durationMs !== start.durationMs) patch.duration_ms = durationMs;
      else durationMs = undefined;
    }
    sceneFrames = msToFrames(Math.max(durationMs ?? start.durationMs, playMs, start.floorMs), fps);
  }
  return { clip: next, trimStart: ts, trimEnd: te, playMs, sceneFrames, durationMs, limited, patch };
};

/**
 * The still the preview shows while a handle is dragged: the source frame at the handle (in /
 * slip: the first frame played, out: the last one), as a one-frame clip of the same file and fit.
 */
export const peekClip = (o: TrimOutcome, edge: TrimEdge, fps: number): VideoClip => {
  const sp = playSpeed(o.clip);
  let at = o.trimStart;
  if (edge === "out") {
    const frames = clipFrames(o.trimEnd - o.trimStart, sp, fps);
    at = Math.ceil(o.trimStart + ((frames - 1) * 1000 * sp) / fps - 1e-6);
  }
  return { src: o.clip.src, trim_start_ms: at, trim_end_ms: at + Math.ceil(frameDur(fps)), fit_time: "freeze", ...(o.clip.fit ? { fit: o.clip.fit } : {}) };
};

const sec = (ms: number, digits = 2) => `${(ms / 1000).toFixed(digits)} s`;

/** The numbers shown beside the handle while dragging. */
export const trimReadout = (o: TrimOutcome, start: TrimStart): string => {
  const parts = [`In ${sec(o.trimStart)}`, `Out ${sec(o.trimEnd)}`, `Clip ${sec(o.playMs)}`];
  const sceneMs = (o.sceneFrames * 1000) / start.fps;
  if (start.follow) parts.push(`Scene ${sec(sceneMs)} (follows media)`);
  else {
    const view = clipView(o.clip, start.fileMs ?? o.trimEnd, o.sceneFrames, start.fps);
    const played = view.playFrames == null ? sceneMs : (view.playFrames * 1000) / start.fps;
    if (view.fit === "stretch") parts.push(`Stretched to scene ${sec(sceneMs)}`);
    else if (played < sceneMs - 1) parts.push(view.fit === "loop" ? `Scene ${sec(sceneMs)}, looping` : `Scene ${sec(sceneMs)}, last ${sec(sceneMs - played)} frozen`);
    else if (played > sceneMs + 1) parts.push(`Scene ${sec(sceneMs)}, last ${sec(played - sceneMs)} not played`);
    else parts.push(`Scene ${sec(sceneMs)}`);
  }
  if (o.limited) parts.push("At the end");
  return parts.join(" · ");
};

// ---- One file over several scenes ------------------------------------------------------------

export type SpreadInput = {
  timeline: VideoTimeline;
  /** Consecutive scene indices, in order. */
  indices: number[];
  src: string;
  /** Each scene's display length in frames (timeMap spans), by scene index. */
  frames: (index: number) => number;
  fileMs: number | null;
  hasAudio?: boolean | null;
  /**
   * The clip being spread when it is a scene's (the header's button, 重新铺开): its settings (speed,
   * fit, fit time, volume) for the scenes that have no clip of their own.
   */
  template?: VideoClip | null;
};

export type SpreadResult =
  | {
      timeline: VideoTimeline;
      /** Scenes that got the file. */
      assigned: number[];
      /** The last of them runs out of file before its end (it freezes on the last frame). */
      partial: number | null;
      /** Selected scenes left as they were (the file ran out). */
      untouched: number[];
      /** How much more file the selection would need (ms of source), 0 when it fits. */
      shortMs: number;
      note: string;
    }
  | { error: string };

/** Whether `indices` is a run of at least two neighbouring scenes. */
export const consecutive = (indices: number[]): boolean => indices.length >= 2 && indices.every((x, k) => k === 0 || x === indices[k - 1] + 1);

/**
 * The file `src` under scenes `indices`, one long take: each scene gets the part of the file that
 * continues where the one before stopped, as long as the scene is (its display length) at its own
 * speed (a scene's clip settings are kept: speed, fit, fit time, volume; a scene without a clip
 * takes those of `template`; stretch counts as speed 1).
 * The take starts at 0, or where the first scene already starts this file (so "重新铺开" keeps
 * the start). When the file is too short, the scenes it covers get it, the scene where it runs
 * out gets the rest of the file (and freezes on its last frame), and the rest are left as they
 * were; the note says so. Lengths and duration rules are not changed (a scene that follows its
 * clip and gets only the rest of the file becomes shorter: the note says that too).
 */
export const spreadClip = (input: SpreadInput): SpreadResult => {
  const { timeline, indices, src, fileMs } = input;
  const fps = timeline.fps;
  if (!consecutive(indices)) return { error: "Spreading a clip needs at least two adjacent scenes selected" };
  if (indices.some((i) => !timeline.scenes[i])) return { error: "The selected scenes no longer exist" };
  const first = timeline.scenes[indices[0]];
  const start = first.video?.src === src ? first.video.trim_start_ms ?? 0 : 0;
  const scenes = [...timeline.scenes];
  const assigned: number[] = [];
  let partial: number | null = null;
  let exact = start;
  let need = 0;
  let out = false;
  for (const i of indices) {
    const scene = scenes[i];
    // A scene's own clip settings stay; a scene without a clip takes the spread clip's.
    const base = sceneClip(scene.video ?? input.template, src);
    const sp = playSpeed(base);
    const want = ((input.frames(i) * 1000) / fps) * sp;
    // Boundaries are rounded up from the exact running sum, so one scene's end is the next one's start.
    const ts = Math.ceil(exact - 1e-6);
    exact += want;
    let te = Math.ceil(exact - 1e-6);
    if (out) {
      need += want;
      continue;
    }
    if (fileMs != null && te > fileMs) {
      need += te - fileMs;
      out = true;
      if (fileMs - ts < frameDur(fps) * sp) continue;
      te = fileMs;
      partial = i;
    }
    const clip: VideoClip = { ...base, ...(ts > 0 ? { trim_start_ms: ts } : {}), trim_end_ms: te };
    if (!(ts > 0)) delete clip.trim_start_ms;
    const video = withClipSound(scene, { patch: { video: clip }, note: null }, input.hasAudio).patch.video ?? clip;
    scenes[i] = { ...scene, image: null, video };
    assigned.push(i);
  }
  if (assigned.length === 0) return { error: "The media is too short: from the in point it does not cover the first scene" };
  const untouched = indices.filter((i) => !assigned.includes(i));
  const shortMs = Math.round(need);
  const name = src.split("/").pop() ?? src;
  const lastClip = scenes[assigned[assigned.length - 1]].video!;
  let note = `Spread ${name} across ${assigned.length} scenes (media ${sec(start, 1)}–${sec(lastClip.trim_end_ms ?? 0, 1)})`;
  if (partial !== null || untouched.length) {
    note += `; the media is ${sec(shortMs, 1)} short: `;
    if (partial !== null) {
      const follows = scenes[partial].duration_mode === "clip";
      note += `"${scenes[partial].id}" is placed at the end of the media${follows ? ", and since it follows the media it gets shorter" : " and then freezes"}`;
    }
    if (untouched.length) note += `${partial !== null ? ", " : ""}${untouched.length} later scenes left unchanged`;
  }
  return { timeline: { ...timeline, scenes }, assigned, partial, untouched, shortMs, note };
};

/** Scenes that continue one file from scene to scene (a spread, or the manual seam trick). */
export type SpreadRun = {
  indices: number[];
  src: string;
  /** Scenes of the run (not the last) whose length no longer matches their part of the file. */
  broken: number[];
};

/**
 * Runs of neighbouring scenes with the same file where each one's trim end is the next one's trim
 * start (no model link: it is read from the trims). A scene of a run whose display length differs
 * from its clip's play length breaks the take at its cut (the picture jumps or freezes there):
 * `broken` lists them, for "重新铺开".
 */
export const spreadRuns = (timeline: VideoTimeline, frames: (index: number) => number, fileMsOf: (src: string) => number | null): SpreadRun[] => {
  const fps = timeline.fps;
  const linked = (a: Scene, b: Scene): boolean =>
    !!a.video && !!b.video && a.video.src === b.video.src && a.video.trim_end_ms != null && Math.abs(a.video.trim_end_ms - (b.video.trim_start_ms ?? 0)) <= 1;
  const runs: SpreadRun[] = [];
  let k = 0;
  while (k < timeline.scenes.length) {
    let j = k;
    while (j + 1 < timeline.scenes.length && linked(timeline.scenes[j], timeline.scenes[j + 1])) j += 1;
    if (j > k) {
      const indices = Array.from({ length: j - k + 1 }, (_, n) => k + n);
      const src = timeline.scenes[k].video!.src;
      const broken = indices.slice(0, -1).filter((i) => {
        const clip = timeline.scenes[i].video!;
        if (clip.fit_time === "stretch") return false;
        const v = clipView(clip, fileMsOf(src), frames(i), fps);
        return v.playFrames != null && v.playFrames !== frames(i);
      });
      runs.push({ indices, src, broken });
    }
    k = j + 1;
  }
  return runs;
};
