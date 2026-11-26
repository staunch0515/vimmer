// Resolved time ↔ saved scenes, in ONE place (design B.6 item 3). Pure (type imports only, plus
// the frame rounding the renderer uses); unit-tested in test/editor-resolve.test.ts.
//
// The editor has one clock for display: the resolved timeline's (what the render plays). The
// preview, the playhead, the ruler and every block on the timeline are in resolved time. Editing
// still addresses the SAVED timeline: scene indices are the same in both (one resolved scene per
// saved scene, same order), times inside a scene (keyframes, pages, layers) are scene-relative and
// need only the scene's resolved start, and the only absolute times that move are the subtitle
// cues, which follow the start of the scene they begin in when beat sync moves a cut
// (`move_subtitles` in vimmer-dsl/src/beatsync.rs). Narration stretching does not move cues.
//
// While a newer resolution is pending, the last good one is used for the scenes it still
// describes (same id, same content); a changed or new scene shows its saved length (at least its
// last measured speech), marked `stale`.
import type { Scene, SubtitleCue, VideoTimeline } from "../../src/types/timeline";
import { msToFrames } from "../../src/layout";
import type { ResolveOk, ResolvedScene } from "./resolve";

export type Span = {
  /** Index in the saved timeline (and in the resolved one). */
  index: number;
  id: string;
  startFrame: number;
  frames: number;
  startMs: number;
  endMs: number;
  /** The saved `duration_ms`. */
  savedMs: number;
  /** The length the policy starts from: saved, or the template's default for a 0 ms template scene. */
  baseMs: number;
  /** The scene is at least this long whatever its saved length: its speech plus the pause (0: none). */
  floorMs: number;
  floorEstimated: boolean;
  /** Speech-driven: the saved length is a minimum (the scene stretches to its narration). */
  speech: boolean;
  /** Its length may still change (estimated narration, or a newer resolution is pending for it). */
  estimated: boolean;
  /** The narration made it longer than its base length. */
  stretched: boolean;
  /** Beat sync changed its length (moved the cut into it or the one out of it). */
  beatChanged: boolean;
  /** Beat sync moved the cut INTO this scene by `deltaMs` (to the beat at `beatMs`). */
  snap: { deltaMs: number; fromMs: number; toMs: number; beatMs: number | null } | null;
  /** Why the cut into this scene stayed off the beat (beat sync on). */
  offBeat: string | null;
  /** Shown from the saved length: no resolution describes this scene as it is now. */
  stale: boolean;
};

export type TimeMap = {
  fps: number;
  spans: Span[];
  totalFrames: number;
  totalMs: number;
  savedTotalMs: number;
  /** Some length may still change (estimates, pending beats, a pending resolution). */
  estimated: boolean;
  beatsPending: boolean;
  /** "resolved": the resolution of this very timeline; "stale": an older one; "saved": none. */
  source: "resolved" | "stale" | "saved";
  /** Cue shift: scene start before and after beat sync (ms), when beat sync moved a cut. */
  shift: { before: number[]; after: number[] } | null;
};

/** A frame's time in ms, rounded as vimmer-dsl's `frame_ms` (half up). */
export const frameMs = (frame: number, fps: number): number => Math.floor((frame * 1000 + Math.floor(fps / 2)) / fps);

const same = (a: unknown, b: unknown): boolean => a === b || JSON.stringify(a) === JSON.stringify(b);

const sumMs = (scenes: Scene[]) => scenes.reduce((n, s) => n + s.duration_ms, 0);

type Good = { input: VideoTimeline; json: ResolveOk };

/**
 * The display time of `saved`: from `good` (the last good resolution; `current` when it is of
 * exactly this timeline), else the saved lengths. `defaultMs`: a template scene's default length
 * (for a 0 ms template scene no resolution describes yet).
 */
export const buildTimeMap = (
  saved: VideoTimeline,
  good: Good | null,
  current: boolean,
  defaultMs: (s: Scene) => number | undefined = () => undefined,
): TimeMap => {
  const fps = saved.fps;
  const res = good?.json.resolved ?? null;
  const spans: Span[] = [];
  let cursor = 0;
  let anyStale = false;
  saved.scenes.forEach((s, i) => {
    const r: ResolvedScene | undefined = res?.scenes[i];
    const known = r && r.id === s.id ? r : undefined;
    const unchanged = !!known && (current || same(good!.input.scenes[i], s));
    const baseMs = s.duration_ms > 0 ? s.duration_ms : known?.base_ms ?? defaultMs(s) ?? 0;
    const speech = known?.mode === "speech";
    const floorMs = speech && known?.driver?.kind === "speech" ? known.driver.ms : 0;
    let frames: number;
    if (unchanged) frames = known!.frames;
    else frames = msToFrames(Math.max(baseMs, floorMs), fps);
    const stale = !!res && !unchanged;
    anyStale ||= stale;
    const snapped = unchanged ? known!.snapped : undefined;
    const moved = snapped && snapped.to_frame !== snapped.from_frame ? snapped : undefined;
    spans.push({
      index: i,
      id: s.id,
      startFrame: cursor,
      frames,
      startMs: frameMs(cursor, fps),
      endMs: frameMs(cursor + frames, fps),
      savedMs: s.duration_ms,
      baseMs,
      floorMs,
      floorEstimated: !!known?.driver?.estimated,
      speech,
      estimated: (unchanged ? known!.estimated : speech) || stale,
      stretched: unchanged ? known!.policy_ms > known!.base_ms : floorMs > baseMs,
      beatChanged: unchanged && known!.frames !== msToFrames(known!.policy_ms, fps),
      snap: moved
        ? {
            deltaMs: frameMs(moved.to_frame, fps) - frameMs(moved.from_frame, fps),
            fromMs: frameMs(moved.from_frame, fps),
            toMs: frameMs(moved.to_frame, fps),
            beatMs: moved.beat_ms ?? null,
          }
        : null,
      offBeat: unchanged && snapped && !moved && snapped.reason ? snapped.reason : null,
      stale,
    });
    cursor += frames;
  });
  // The cue shift is beat sync's; it holds while every scene is as the resolution saw it.
  let shift: TimeMap["shift"] = null;
  if (res && !anyStale && res.scenes.length === saved.scenes.length && res.scenes.some((r) => r.snapped && r.snapped.from_frame !== r.snapped.to_frame)) {
    const before = res.scenes.map((r, k) => (k === 0 ? 0 : frameMs(r.snapped?.from_frame ?? r.start_frame, fps)));
    const after = res.scenes.map((r) => frameMs(r.start_frame, fps));
    shift = { before, after };
  }
  return {
    fps,
    spans,
    totalFrames: Math.max(1, cursor),
    totalMs: frameMs(cursor, fps),
    savedTotalMs: sumMs(saved.scenes),
    estimated: (res ? res.estimated : false) || anyStale,
    beatsPending: !!res?.beats_pending,
    source: !res ? "saved" : current && !anyStale ? "resolved" : "stale",
    shift,
  };
};

/** The scene under display frame `frame` (the last one at the end). */
export const sceneIndexAt = (map: TimeMap, frame: number): number => {
  let i = 0;
  while (i + 1 < map.spans.length && map.spans[i + 1].startFrame <= frame) i += 1;
  return i;
};

const lastAtOrBefore = (starts: number[], ms: number): number => {
  let k = 0;
  for (let i = 0; i < starts.length; i += 1) if (starts[i] <= ms) k = i;
  return k;
};

/** A saved subtitle time where the render shows it (beat sync moves cues with their scene). */
export const cueToDisplay = (map: TimeMap, ms: number): number => {
  const s = map.shift;
  if (!s) return ms;
  const k = lastAtOrBefore(s.before, ms);
  return Math.min(Math.max(0, ms + s.after[k] - s.before[k]), map.totalMs);
};

/**
 * The saved subtitle time that the render shows at display time `ms` (the inverse of
 * `cueToDisplay`). Where no saved time lands exactly there (just after a cut that moved later),
 * the nearest one that does.
 */
export const displayToCue = (map: TimeMap, ms: number): number => {
  const s = map.shift;
  if (!s) return ms;
  const candidates = new Set<number>();
  s.before.forEach((b, k) => {
    candidates.add(ms - (s.after[k] - s.before[k]));
    candidates.add(b);
    if (b > 0) candidates.add(b - 1);
  });
  let best = ms;
  let err = Infinity;
  for (const c of [...candidates].filter((c) => c >= 0).sort((a, b) => a - b)) {
    const e = Math.abs(cueToDisplay(map, c) - ms);
    if (e < err) {
      err = e;
      best = c;
    }
  }
  return best;
};

/** Where a saved cue shows. */
export const cueSpan = (map: TimeMap, c: Pick<SubtitleCue, "start_ms" | "end_ms">): { start: number; end: number } => {
  // Both ends move by the shift of the scene the cue starts in (as the render does).
  const start = cueToDisplay(map, c.start_ms);
  const end = Math.min(Math.max(0, c.end_ms + (start - c.start_ms)), map.totalMs);
  return { start, end: Math.max(end, start + 1) };
};

/** Magnetic points for the ruler and the drag handles, in display ms. */
export const snapPoints = (map: TimeMap, cues: SubtitleCue[], beatsMs: number[] = []): number[] => {
  const pts = new Set<number>([0, map.totalMs]);
  map.spans.forEach((sp) => pts.add(sp.endMs));
  cues.forEach((c) => {
    const d = cueSpan(map, c);
    pts.add(d.start);
    pts.add(d.end);
  });
  beatsMs.forEach((b) => pts.add(Math.round(b)));
  return [...pts];
};

/**
 * The map while scene `index`'s right edge is dragged to a saved length of `savedMs`. The drag
 * edits the SAVED length; a speech-driven scene cannot get shorter than its speech (the saved
 * length is its minimum), so the block stops there while the saved marker keeps following.
 * Later scenes move by the difference; beat sync is not re-run until the drop.
 */
export const withDraggedLength = (map: TimeMap, index: number, savedMs: number): TimeMap => {
  const sp = map.spans[index];
  if (!sp) return map;
  const frames = msToFrames(Math.max(savedMs, sp.floorMs), map.fps);
  const delta = frames - sp.frames;
  const spans = map.spans.map((s, i) => {
    if (i < index) return s;
    const startFrame = i === index ? s.startFrame : s.startFrame + delta;
    const f = i === index ? frames : s.frames;
    return { ...s, startFrame, frames: f, ...(i === index ? { beatChanged: false } : {}), startMs: frameMs(startFrame, map.fps), endMs: frameMs(startFrame + f, map.fps), ...(i === index ? { savedMs } : {}) };
  });
  const totalFrames = Math.max(1, map.totalFrames + delta);
  return { ...map, spans, totalFrames, totalMs: frameMs(totalFrames, map.fps), shift: null };
};

/** The saved length a right-edge drag that ends at display time `edgeMs` asks for (10 ms steps). */
export const draggedSavedMs = (sp: Span, edgeMs: number, minMs = 100): number => Math.max(minMs, Math.round((edgeMs - sp.startMs) / 10) * 10);

/** Lengths closer than this are equal on screen (less than a frame at 30 fps). */
export const ROUNDING_MS = 20;

const sec = (ms: number) => (ms / 1000).toFixed(1);
const secPair = (a: number, b: number): [string, string] =>
  sec(a) === sec(b) && a !== b ? [(a / 1000).toFixed(2), (b / 1000).toFixed(2)] : [sec(a), sec(b)];

/** The block's short length ("≈4.50 s") and its tooltip ("已保存 3.0 秒 · 成片 4.5 秒（旁白）"). */
export const spanLabel = (sp: Span): { short: string; title: string; differs: boolean } => {
  const shown = sp.endMs - sp.startMs;
  const est = sp.estimated ? "≈" : "";
  const short = `${est}${(shown / 1000).toFixed(2)} s`;
  const why: string[] = [];
  if (sp.baseMs !== sp.savedMs) why.push("模板默认");
  if (sp.stretched) why.push(sp.floorEstimated ? "旁白，估算" : "旁白");
  if (sp.beatChanged) why.push("踩点");
  if (sp.stale) why.push("待解析");
  else if (sp.estimated && !sp.stretched) why.push("估算");
  // Within a frame of the saved length (whole-frame rounding) is "the same".
  const differs = Math.abs(shown - sp.savedMs) > ROUNDING_MS;
  const [a, b] = secPair(sp.savedMs, shown);
  const parts = [differs ? `已保存 ${a} 秒 · 成片 ${est}${b} 秒${why.length ? `（${why.join("，")}）` : ""}` : `${est}${b} 秒${why.length ? `（${why.join("，")}）` : ""}`];
  if (sp.speech && sp.floorMs > 0) {
    parts.push(`旁白需 ${sp.floorEstimated ? "≈" : ""}${sec(sp.floorMs)} 秒：保存的长度是最短时长，拖动右边缘改的是它`);
  }
  if (sp.snap) {
    const d = sp.snap.deltaMs;
    parts.push(`进入本场景的切点从 ${(sp.snap.fromMs / 1000).toFixed(2)} 秒移到 ${(sp.snap.toMs / 1000).toFixed(2)} 秒踩拍（${d > 0 ? "+" : ""}${d} ms）`);
  }
  if (sp.offBeat) parts.push(`切点未踩拍：${sp.offBeat}`);
  return { short, title: `${sp.id} · ${parts.join(" · ")}`, differs };
};

/**
 * The timeline the Player plays. `base` is the saved timeline as the preview would show it without
 * a resolver (a music pick swapped for its file). With the resolution of this very timeline, its
 * `resolved.timeline` (templates expanded, scenes as long as they render, measured narration
 * attached, pages timed). With an older one: each scene it still describes from it, every other
 * scene as saved at the length `map` gives it, so the Player's frames always match `map`.
 */
export const previewTimeline = (saved: VideoTimeline, base: VideoTimeline, good: Good | null, map: TimeMap): VideoTimeline => {
  if (!good) return base;
  const rt = good.json.resolved.timeline;
  if (map.source === "resolved") return rt;
  const fps = saved.fps;
  const scenes = base.scenes.map((s, i) => {
    const sp = map.spans[i];
    const ms = frameMs(sp.startFrame + sp.frames, fps) - frameMs(sp.startFrame, fps);
    const r = rt.scenes[i];
    const old = good.input.scenes[i];
    if (!sp.stale && r) return r;
    // A template scene edited since: the older expansion while its length is unchanged (as before).
    if (r && old && r.id === s.id && s.template && old.template && s.duration_ms === old.duration_ms && msToFrames(r.duration_ms, fps) === sp.frames) return r;
    return msToFrames(s.duration_ms, fps) === sp.frames ? s : { ...s, duration_ms: ms };
  });
  const sameCues = same(saved.subtitles, good.input.subtitles);
  const subtitles = sameCues ? rt.subtitles : saved.subtitles.map((c) => {
    const d = cueSpan(map, c);
    return d.start === c.start_ms ? c : { ...c, start_ms: d.start, end_ms: d.end };
  });
  const music = same(saved.music, good.input.music) ? rt.music : base.music;
  return { ...base, scenes, subtitles, music };
};
