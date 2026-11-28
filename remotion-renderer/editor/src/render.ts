import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { save } from "@tauri-apps/plugin-dialog";
import { useSyncExternalStore } from "react";
import { inTauri } from "./project";
import { openProjectDir } from "./studio/session";
import { FALLBACK_DEFAULTS, toPanelArgs, type CheckReport, type RenderDefaults, type RenderOptions } from "./renderOptions";
import { seenFor, type SeenDigest } from "./resolve";

// Mirrors `vimmer_scheduler::Progress` (serde tag "kind", snake_case).
export type RenderProgress =
  | { kind: "stage"; name: string }
  | { kind: "images"; done: number; total: number }
  // `reused`: chunks taken from the render cache (an older shell sends none).
  | { kind: "chunks"; done: number; total: number; reused?: number }
  | { kind: "done"; output: string };

// Mirrors `vimmer_scheduler::resolution::{TimeChanges, TimeReview}` (snake_case inside).
export type SceneChange = { id: string; seen_frames: number; frames: number; seen_ms: number; ms: number; seen_estimated: boolean };
export type TimeChanges = { fps: number; seen_total_frames: number; total_frames: number; seen_total_ms: number; total_ms: number; scenes: SceneChange[] };
export type ReviewReason =
  | { kind: "measured_changed"; scene: string }
  | { kind: "beyond_tolerance"; scene: string; tolerance_frames: number }
  | { kind: "total_beyond_tolerance"; delta_frames: number; tolerance_frames: number }
  | { kind: "errors"; messages: string[] }
  | { kind: "scenes_differ"; detail: string };
export type TimeReview = { changes: TimeChanges; reasons: ReviewReason[] };

// Mirrors the `Finished` payload in desktop/src-tauri/src/render.rs.
export type RenderFinished = {
  ok: boolean;
  cancelled: boolean;
  output: string | null;
  error: string | null;
  /** Went on with scenes (shown as estimates) a little longer or shorter than shown. */
  timeChanges?: TimeChanges;
  /** Stopped before rendering: the measured time needs a look ("按新的时长渲染" / "取消"). */
  needsReview?: TimeReview;
  /** A finished render: chunks taken from the render cache, and rendered. */
  chunks?: ChunkCounts;
};

// ---- The render cache (P4): reused chunks, resuming, the cache itself ---------------------------

export type ChunkCounts = { reused: number; rendered: number };

/** 「复用 9 块，渲染 3 块」. */
export const chunkLine = (c: ChunkCounts): string => `${c.reused} chunks reused, ${c.rendered} rendered`;

/** What the last render did with its chunks: progress while it runs, the counts once finished. */
export type LastChunks = { done: number; total: number; reused: number; finished: ChunkCounts | null };

/** Applies a progress event or a finished payload to the last render's chunk counts. */
export const nextChunks = (last: LastChunks | null, e: RenderProgress | RenderFinished): LastChunks | null => {
  if ("kind" in e) {
    if (e.kind !== "chunks") return last;
    return { done: e.done, total: e.total, reused: e.reused ?? 0, finished: null };
  }
  if (!e.chunks) return last;
  const total = e.chunks.reused + e.chunks.rendered;
  return { done: total, total, reused: e.chunks.reused, finished: e.chunks };
};

/** After a failed or cancelled render: what stays in the cache for the next one (null: nothing). */
export const resumeNote = (last: LastChunks | null): string | null => {
  if (!last || last.finished || last.done === 0) return null;
  const rendered = last.done - last.reused;
  return rendered > 0
    ? `The ${last.done} finished chunks (${rendered} newly rendered) are saved in the render cache; rendering again will resume and render only the remaining ${last.total - last.done} chunks.`
    : `The ${last.done} finished chunks came from the render cache and will be reused when you render again.`;
};

let lastChunks: LastChunks | null = null;
const chunkListeners = new Set<() => void>();
const setLastChunks = (c: LastChunks | null) => {
  if (c === lastChunks) return;
  lastChunks = c;
  chunkListeners.forEach((l) => l());
};
/** The last render's chunk counts, for the render panel. */
export const useLastChunks = (): LastChunks | null =>
  useSyncExternalStore(
    (l) => {
      chunkListeners.add(l);
      return () => void chunkListeners.delete(l);
    },
    () => lastChunks,
    () => lastChunks,
  );
/** A new render starts: forget the last one's counts. */
export const resetChunks = () => setLastChunks(null);

// Mirrors `RenderCacheInfo` in desktop/src-tauri/src/render.rs.
export type RenderCacheInfo = { dir: string; entries: number; bytes: number; maxBytes: number; freedBytes?: number };

const GB = 1024 ** 3;
/** The bounds the panel offers (bytes; 0: off). The default is 4 GB. */
export const CACHE_BOUNDS: { value: number; label: string }[] = [
  { value: 0, label: "Off" },
  { value: 1 * GB, label: "1 GB" },
  { value: 2 * GB, label: "2 GB" },
  { value: 4 * GB, label: "4 GB (default)" },
  { value: 8 * GB, label: "8 GB" },
  { value: 16 * GB, label: "16 GB" },
  { value: 32 * GB, label: "32 GB" },
];

export const sizeText = (bytes: number): string => {
  const mb = bytes / 1024 ** 2;
  if (mb >= 1024) return `${(mb / 1024).toFixed(1)} GB`;
  return mb >= 10 ? `${Math.round(mb)} MB` : `${mb.toFixed(1)} MB`;
};

/** 「渲染缓存：12 块，350 MB / 4.0 GB」. */
export const cacheText = (i: RenderCacheInfo): string =>
  i.maxBytes === 0
    ? `Render cache is off (every chunk is rendered each time)${i.entries > 0 ? `; ${i.entries} chunks still stored, ${sizeText(i.bytes)}` : ""}`
    : `Render cache: ${i.entries} chunks, ${sizeText(i.bytes)} / ${sizeText(i.maxBytes)}`;

export const loadRenderCacheInfo = (): Promise<RenderCacheInfo> => invoke<RenderCacheInfo>("render_cache_info");
/** 「清除渲染缓存」 (refused while a render runs). */
export const clearRenderCache = (): Promise<RenderCacheInfo> => invoke<RenderCacheInfo>("clear_render_cache");
/** Sets the bound (`null`: the default) and trims the cache to it. */
export const setRenderCacheMax = (maxBytes: number | null): Promise<RenderCacheInfo> =>
  invoke<RenderCacheInfo>("set_render_cache_max", { maxBytes });

// ---- What the editor showed vs what the render measured (step 8) ---------------------------------

const num = (ms: number) => String(Number((ms / 1000).toFixed(2)));
const seconds = (ms: number) => `${num(ms)} s`;
const signed = (ms: number) => `${ms >= 0 ? "+" : "−"}${num(Math.abs(ms))} s`;

/** After a render that went on: "3 个场景的时长与预览不同：…" (null when nothing differed). */
export const changesNote = (c: TimeChanges | undefined): string | null => {
  if (!c || c.scenes.length === 0) return null;
  const list = c.scenes.map((s) => `${s.id} ${seconds(s.seen_ms)} → ${seconds(s.ms)}`).join(", ");
  return `${c.scenes.length} scenes differ in length from the preview (measured narration): ${list}; total ${signed(c.total_ms - c.seen_total_ms)}`;
};

/** Why the render stopped, one line each. */
export const reasonText = (r: ReviewReason, fps: number): string => {
  switch (r.kind) {
    case "measured_changed":
      return `Scene ${r.scene} already had its measured length in the preview, but the length measured at render time changed (narration cache, voice or file changed)`;
    case "beyond_tolerance":
      return `Scene ${r.scene} differs from the preview estimate by more than the tolerance (${seconds((r.tolerance_frames * 1000) / fps)})`;
    case "total_beyond_tolerance":
      return `The total length differs from the preview by ${signed((r.delta_frames * 1000) / fps)}, more than 1 s`;
    case "errors":
      return `With the measured lengths, the timeline has errors: ${r.messages.join("; ")}`;
    case "scenes_differ":
      return `The preview does not match the timeline being rendered: ${r.detail}`;
  }
};

/** The review dialog's rows: each changed scene, shown vs measured. */
export const reviewRows = (review: TimeReview) =>
  review.changes.scenes.map((s) => ({
    id: s.id,
    shown: `${s.seen_estimated ? "≈" : ""}${seconds(s.seen_ms)}`,
    measured: seconds(s.ms),
    delta: signed(s.ms - s.seen_ms),
  }));

/** What the render panel shows after `render-finished`. */
export type RenderOutcome =
  | { kind: "none" }
  | { kind: "review"; review: TimeReview }
  | { kind: "adjusted"; note: string };

export const outcomeOf = (f: RenderFinished): RenderOutcome => {
  if (!f.ok && !f.cancelled && f.needsReview) return { kind: "review", review: f.needsReview };
  const note = f.ok ? changesNote(f.timeChanges) : null;
  return note ? { kind: "adjusted", note } : { kind: "none" };
};

let outcome: RenderOutcome = { kind: "none" };
const outcomeListeners = new Set<() => void>();
const setOutcome = (o: RenderOutcome) => {
  outcome = o;
  outcomeListeners.forEach((l) => l());
};
/** The last render's outcome, for the render panel. */
export const useRenderOutcome = (): RenderOutcome =>
  useSyncExternalStore(
    (l) => {
      outcomeListeners.add(l);
      return () => void outcomeListeners.delete(l);
    },
    () => outcome,
    () => outcome,
  );
export const clearRenderOutcome = () => setOutcome({ kind: "none" });

// "按新的时长渲染": the next start renders what it measures, without comparing (the user has seen
// the new lengths), into the same file as the render that stopped.
let accepted = false;
let lastOutput: string | null = null;
export const acceptNewTime = () => {
  accepted = true;
  setOutcome({ kind: "none" });
};

/** `seen` for the next start, and whether it is the accepted re-render (exported for tests). */
export const seenForStart = (timelineJson: string, projectDir: string | null, accept: boolean, find = seenFor): SeenDigest | undefined =>
  accept ? undefined : find(timelineJson, projectDir);

const takeSeen = (timelineJson: string, projectDir: string | null): SeenDigest | undefined => {
  const seen = seenForStart(timelineJson, projectDir, accepted);
  accepted = false;
  setOutcome({ kind: "none" });
  return seen;
};

export const renderSupported = (): boolean => inTauri();

export const pickRenderOutput = async (defaultName: string): Promise<string | null> => {
  // Rendering again with the new lengths: the file chosen a moment ago.
  if (accepted && lastOutput) return lastOutput;
  return save({ defaultPath: defaultName, filters: [{ name: "MP4 video", extensions: ["mp4"] }] });
};

/** Starts a render of a timeline file. `seen` (the time on screen) is added when it is of this timeline. */
export const startRender = (timelineJson: string, output: string, options: RenderOptions, avatarOff = false, allowPaidVoices = false): Promise<void> => {
  lastOutput = output;
  resetChunks();
  const seen = takeSeen(timelineJson, null);
  return invoke("start_render", { args: { timelineJson, output, options: toPanelArgs(options, avatarOff, allowPaidVoices), ...(seen ? { seen } : {}) } });
};

/** `seen` for a project render (studio/projectRender.ts). */
export const seenForProjectStart = (projectDir: string, timelineJson: string): SeenDigest | undefined => {
  resetChunks();
  return takeSeen(timelineJson, projectDir);
};

/** The engine and job counts a render uses without a choice (from the desktop shell). */
export const loadRenderDefaults = async (): Promise<RenderDefaults> => {
  if (!inTauri()) return FALLBACK_DEFAULTS;
  try {
    return await invoke<RenderDefaults>("render_defaults");
  } catch {
    return FALLBACK_DEFAULTS;
  }
};

/** Runs the `vimmer check` rules on the timeline, sizing narration for the engine its settings ask for. */
export const checkBeforeRender = (timelineJson: string): Promise<CheckReport> =>
  // The open project: its files (named by path or by id) are checked as the render reads them.
  invoke<CheckReport>("check_before_render", { args: { timelineJson, projectDir: openProjectDir() } });

export const cancelRender = (): Promise<boolean> => invoke<boolean>("cancel_render");

export const revealInFinder = (path: string): Promise<void> => invoke("reveal_in_finder", { path });

/** Subscribes to render progress and completion. Returns a function that unsubscribes both. */
export const listenRender = async (
  onProgress: (p: RenderProgress) => void,
  onFinished: (f: RenderFinished) => void,
): Promise<() => void> => {
  const unlisteners: UnlistenFn[] = await Promise.all([
    listen<RenderProgress>("render-progress", (e) => {
      setLastChunks(nextChunks(lastChunks, e.payload));
      onProgress(e.payload);
    }),
    listen<RenderFinished>("render-finished", (e) => {
      setOutcome(outcomeOf(e.payload));
      setLastChunks(nextChunks(lastChunks, e.payload));
      onFinished(e.payload);
    }),
  ]);
  return () => unlisteners.forEach((u) => u());
};

/** What the progress card shows. */
export type RenderView =
  | { status: "idle" }
  | { status: "setup" }
  | { status: "running"; stage: string; images?: { done: number; total: number }; chunks?: { done: number; total: number; reused?: number } }
  | { status: "done"; output: string }
  | { status: "cancelled" }
  | { status: "failed"; error: string };

/** Overall progress in [0, 1]: images 0–20 %, chunks 20–90 %, joining 90–100 %. */
export const fraction = (v: RenderView): number => {
  if (v.status === "done") return 1;
  if (v.status !== "running") return 0;
  if (v.chunks && v.chunks.total > 0) return 0.2 + 0.7 * (v.chunks.done / v.chunks.total);
  if (v.images && v.images.total > 0) return 0.2 * (v.images.done / v.images.total);
  return v.stage === "Joining segments" ? 0.92 : 0.02;
};

/** Applies one progress event to the current view. */
export const applyProgress = (view: RenderView, p: RenderProgress): RenderView => {
  const running: RenderView = view.status === "running" ? view : { status: "running", stage: "Starting" };
  switch (p.kind) {
    case "stage":
      return { ...running, stage: p.name };
    case "images":
      return { ...running, images: { done: p.done, total: p.total } };
    case "chunks":
      return { ...running, chunks: { done: p.done, total: p.total, ...(p.reused ? { reused: p.reused } : {}) } };
    case "done":
      return running;
  }
};
