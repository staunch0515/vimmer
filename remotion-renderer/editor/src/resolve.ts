// The resolved timeline (`docs/P1-解析接口.md`, `vimmer-resolve/1`): the time a render will use,
// asked for after each edit so the preview and the ruler show what renders (design B.6).
//
// - Desktop: the shell's `resolve_timeline` command. Browser dev editor: `POST /__vimmer/resolve`
//   (editor/assistant-server.ts runs `vimmer resolve`). A static build has neither: the editor
//   keeps today's behaviour (saved lengths) and says so once (design C.4 decision 6).
// - `createResolver` is the request sequencing, pure apart from the injected clock and transport
//   (unit-tested in test/editor-resolve.test.ts): debounced, a newer request makes every older
//   answer stale, superseded/cancelled answers are dropped silently, the last good resolution is
//   kept while a new one is pending and when one fails.
import { useEffect, useMemo, useState, useSyncExternalStore } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { VideoTimeline } from "../../src/types/timeline";
import { inTauri } from "./project";

// ---- The JSON (contract section 2) ------------------------------------------------------------

export type Severity = "error" | "warning" | "info";

export type ResolveProblem = {
  code: string;
  severity: Severity;
  scene?: string;
  layer?: string;
  path?: string;
  estimated: boolean;
  message: string;
  from: "prepare" | "measure" | "resolve";
};

export type Snap = { from_frame: number; to_frame: number; beat_ms?: number; reason?: string };

export type ClipFit = {
  layer?: string;
  src: string;
  from_frame: number;
  to_frame: number;
  span_frames: number;
  trim_start_ms: number;
  source_ms: number;
  speed: number;
  play_frames: number;
  hold_frames: number;
  fit_time: string;
  trim_end_ms: number;
  heard: boolean;
};

export type ResolvedScene = {
  id: string;
  stored_ms: number;
  base_ms: number;
  policy_ms: number;
  ms: number;
  frames: number;
  start_frame: number;
  mode: string;
  driver?: { kind: string; ms: number; estimated: boolean; key: string };
  estimated: boolean;
  snapped?: Snap;
  clip?: ClipFit;
  layer_clips?: ClipFit[];
  pages_estimated: boolean;
  /** The render log's line for a paged scene. */
  pages_note?: string;
  /** Speech of this scene would get derived subtitles but is not recognized (or synthesized) yet. */
  subtitles_pending?: boolean;
};

export type ResolvedTimeline = {
  timeline: VideoTimeline;
  scenes: ResolvedScene[];
  total_frames: number;
  estimated: boolean;
  fingerprint: string;
  beats_pending: boolean;
  /** Digest of the subtitle track as drawn (step 11): part of `seen`. */
  subtitles_digest?: string;
  /** Some derived subtitles wait for recognition: "字幕待生成". */
  subtitles_pending?: boolean;
};

/** One speech source a render recognizes (`vimmer_scheduler::SpeechStatus`). */
export type SpeechStatus = {
  key: string;
  scene: string;
  kind: "narration" | "recording" | "voiceover" | "clip";
  recognized: boolean;
  cache_file?: string;
};

export type BeatsState = { state: "off" | "grid" | "cached" | "detected" | "pending" } | { state: "failed"; detail: string };

export type ResolveOk = {
  schema: "vimmer-resolve/1";
  ok: true;
  mode: "fast" | "strict";
  has_errors: boolean;
  resolved: ResolvedTimeline;
  problems: ResolveProblem[];
  beats: BeatsState;
  measurements: { speech: Record<string, { ms: number; estimated: boolean; key: string; source?: string }> } & Record<string, unknown>;
  stats?: Record<string, number>;
  /** The speech a render recognizes and whether its words are known (step 11). */
  speech?: SpeechStatus[];
};

export type ResolveFailed = { schema: "vimmer-resolve/1"; ok: false; errors: string[]; cancelled?: true; superseded?: true };

export type ResolveJson = ResolveOk | ResolveFailed;

/** What a transport answers: the JSON, or that there is no resolver here at all (a static build). */
export type Answer = ResolveJson | { unavailable: string };

export type ResolveRequest = {
  timelineJson: string;
  projectDir: string | null;
  tts: "say" | "kokoro" | null;
  /** The render panel's choices, passed to the desktop command (only `tts` changes the time today). */
  options?: Record<string, unknown>;
};

/** "已合成 N / 估算 M" (contract 2.7): from `measurements.speech`, not `stats`. */
export const speechCounts = (r: ResolveOk): { measured: number; estimated: number } => {
  let measured = 0;
  let estimated = 0;
  for (const m of Object.values(r.measurements?.speech ?? {})) {
    if (m.estimated) estimated += 1;
    else measured += 1;
  }
  return { measured, estimated };
};

// ---- What the editor shows, for the render (step 8, contract section 7) ------------------------------

/** `vimmer-seen/1`: the time shown when Render is pressed (mirrors `vimmer_scheduler::resolution::SeenDigest`). */
export type SeenDigest = {
  schema: "vimmer-seen/1";
  fingerprint: string;
  fps: number;
  total_frames: number;
  beats_pending: boolean;
  scenes: { id: string; frames: number; estimated: boolean; key?: string }[];
  /** The subtitles shown (step 11); absent from older resolutions. */
  subtitles?: { digest: string; pending: boolean };
};

/** The digest of a resolution: per scene its frames, whether shown with "≈", and its measurement key. */
export const seenDigest = (r: ResolveOk): SeenDigest => ({
  schema: "vimmer-seen/1",
  fingerprint: r.resolved.fingerprint,
  fps: r.resolved.timeline.fps,
  total_frames: r.resolved.total_frames,
  beats_pending: r.resolved.beats_pending,
  scenes: r.resolved.scenes.map((s) => ({ id: s.id, frames: s.frames, estimated: s.estimated, ...(s.driver ? { key: s.driver.key } : {}) })),
  ...(r.resolved.subtitles_digest !== undefined
    ? { subtitles: { digest: r.resolved.subtitles_digest, pending: r.resolved.subtitles_pending ?? false } }
    : {}),
});

/** Speech whose subtitles wait for recognition: (to recognize, of which clip sound). */
export const speechWaiting = (r: ResolveOk): { waiting: number; clips: number } => {
  const waiting = (r.speech ?? []).filter((s) => !s.recognized);
  return { waiting: waiting.length, clips: waiting.filter((s) => s.kind === "clip").length };
};

/**
 * What background recognition would work on: the speech still waiting, as one string (null when
 * automatic subtitles are off or nothing waits). The editor recognizes each such set once, so
 * speech that stays unrecognized (no recognizer installed, a failure) is not tried again and again.
 */
export const recognizeKey = (r: ResolveOk | null, autoOn: boolean): string | null => {
  if (!r || !autoOn) return null;
  const waiting = (r.speech ?? []).filter((s) => !s.recognized);
  return waiting.length ? JSON.stringify(waiting) : null;
};

/** The resolution on screen: recorded by `useResolved` whenever it is the current timeline's. */
export type Shown = { timelineJson: string; projectDir: string | null; json: ResolveOk };
let shown: Shown | null = null;

export const recordShown = (s: Shown | null) => {
  shown = s;
};

/**
 * The digest to send with a render of `timelineJson`: the one on screen when it is of exactly this
 * timeline and project. Otherwise (edits not resolved yet, no resolver) none, and the render
 * resolves without comparing, as the CLI does.
 */
export const seenFor = (timelineJson: string, projectDir: string | null, on: Shown | null = shown): SeenDigest | undefined =>
  on && on.timelineJson === timelineJson && on.projectDir === projectDir ? seenDigest(on.json) : undefined;

// ---- Background narration (`measure-progress`, desktop/src-tauri/src/synth.rs) --------------------

/** Mirrors `synth::Status`. */
export type BackgroundStatus = {
  state: "off" | "idle" | "waiting" | "running" | "done" | "failed" | "unavailable" | "paused";
  done: number;
  total: number;
  unavailable: number;
  message?: string;
};

type Background = {
  /** null until the shell answered (or without a shell). */
  status: BackgroundStatus | null;
  enabled: boolean | null;
  /** Grows whenever new narration landed in the cache (a file of a run, a run's end, a render's end):
   * part of the resolve key, so the editor resolves again and shows it measured. */
  measured: number;
};

let background: Background = { status: null, enabled: null, measured: 0 };
const backgroundListeners = new Set<() => void>();
const setBackground = (next: Partial<Background>) => {
  background = { ...background, ...next };
  backgroundListeners.forEach((l) => l());
};

/** Whether a new status means new narration is in the cache since `before`. */
export const landed = (before: BackgroundStatus | null, after: BackgroundStatus): boolean =>
  (after.state === "running" && after.done > (before?.state === "running" ? before.done : 0)) ||
  (after.state === "done" && before?.state !== "done");

/** Applies one `measure-progress` status (exported for tests). */
export const applyBackground = (status: BackgroundStatus) => {
  const bump = landed(background.status, status);
  setBackground({ status, measured: background.measured + (bump ? 1 : 0), ...(status.state === "off" ? { enabled: false } : {}) });
};

let listening = false;
const listenBackground = () => {
  if (listening || !inTauri()) return;
  listening = true;
  void listen<BackgroundStatus>("measure-progress", (e) => applyBackground(e.payload));
  // A render synthesizes everything it needs into the same cache: resolve again afterwards.
  void listen("render-finished", () => setBackground({ measured: background.measured + 1 }));
  void invoke<{ enabled: boolean; status: BackgroundStatus }>("background_narration").then(
    (v) => setBackground({ enabled: v.enabled, status: v.status }),
    () => setBackground({ enabled: null }),
  );
};

export const subscribeBackground = (l: () => void) => {
  backgroundListeners.add(l);
  return () => void backgroundListeners.delete(l);
};
export const getBackground = (): Background => background;

/** Turns background synthesis on or off (the app preference). */
export const setBackgroundNarration = async (enabled: boolean): Promise<void> => {
  const v = await invoke<{ enabled: boolean; status: BackgroundStatus }>("set_background_narration", { enabled });
  setBackground({ enabled: v.enabled, status: v.status });
};

/** The background synthesis state, kept current from the shell's events. */
export const useBackgroundNarration = (): Background => {
  useEffect(listenBackground, []);
  return useSyncExternalStore(subscribeBackground, getBackground, getBackground);
};

/** The narration bar's line for a status (null: nothing worth a line). */
export const backgroundText = (s: BackgroundStatus | null): { text: string; tone: "dim" | "warn" | "error" | "busy" } | null => {
  if (!s) return null;
  const missing = s.unavailable > 0 ? `; ${s.unavailable} scenes have no engine and stay estimated` : "";
  switch (s.state) {
    case "running":
      return { text: `Synthesizing narration ${s.done}/${s.total}`, tone: "busy" };
    case "waiting":
      return { text: `${s.total} scenes waiting to synthesize (starts automatically 2 s after you stop editing)${missing}`, tone: "dim" };
    case "paused":
      return { text: `Rendering; background synthesis paused (${s.total} waiting)`, tone: "dim" };
    case "failed":
      return { text: `Background synthesis failed: ${(s.message ?? "").slice(0, 160)}`, tone: "error" };
    case "unavailable":
      return {
        text: /kokoro/i.test(s.message ?? "")
          ? `Kokoro is not installed: ${s.unavailable} scenes stay estimated (install: rust-core/crates/vimmer-media/scripts/install_kokoro.sh, or choose say in the Render panel)`
          : `${s.unavailable} scenes cannot be synthesized on this machine and stay estimated`,
        tone: "warn",
      };
    case "off":
      return s.total > 0 ? { text: "Background synthesis is off", tone: "dim" } : null;
    default:
      return null;
  }
};

// ---- Transport ----------------------------------------------------------------------------------

const ROUTE = "/__vimmer/resolve";
export const STATIC_NOTE = "This build has no timing service (it needs the desktop app or npm run editor): the preview and timeline show the saved durations, without narration stretching, beat snapping or template expansion.";

/**
 * "识别视频原声" (step 11): a resolution that recognizes the speech derived subtitles and text pages
 * need (the clips' own sound, narration, recordings), without synthesizing. Desktop: the strict
 * lane; dev server: `vimmer resolve --mode recognize`.
 */
export const sendRecognize = async (req: ResolveRequest): Promise<Answer> => {
  if (inTauri()) {
    try {
      return await invoke<ResolveJson>("resolve_timeline", {
        args: { timelineJson: req.timelineJson, projectDir: req.projectDir ?? undefined, mode: "recognize", options: req.options ?? { tts: req.tts } },
      });
    } catch (e) {
      return { schema: "vimmer-resolve/1", ok: false, errors: [String(e)] };
    }
  }
  try {
    const res = await fetch(ROUTE, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ timelineJson: req.timelineJson, mode: "recognize", ...(req.tts ? { tts: req.tts } : {}) }),
    });
    if (res.status === 404 || !(res.headers.get("content-type") ?? "").includes("json")) return { unavailable: STATIC_NOTE };
    return (await res.json()) as ResolveJson;
  } catch (e) {
    return { schema: "vimmer-resolve/1", ok: false, errors: [String(e)] };
  }
};

/** Asks the desktop shell, else the dev server, for a `fast` resolution. */
export const sendResolve = async (req: ResolveRequest): Promise<Answer> => {
  if (inTauri()) {
    try {
      return await invoke<ResolveJson>("resolve_timeline", {
        args: { timelineJson: req.timelineJson, projectDir: req.projectDir ?? undefined, mode: "fast", options: req.options ?? { tts: req.tts } },
      });
    } catch (e) {
      const text = String(e);
      // An older shell without the command: the same as a static build.
      if (/resolve_timeline/.test(text) && /not found|unknown|no command/i.test(text)) return { unavailable: STATIC_NOTE };
      return { schema: "vimmer-resolve/1", ok: false, errors: [text] };
    }
  }
  let res: Response;
  try {
    res = await fetch(ROUTE, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ timelineJson: req.timelineJson, mode: "fast", ...(req.tts ? { tts: req.tts } : {}) }),
    });
  } catch {
    return { unavailable: STATIC_NOTE };
  }
  // A static host answers 404, or its index page for every path.
  if (res.status === 404 || !(res.headers.get("content-type") ?? "").includes("json")) return { unavailable: STATIC_NOTE };
  try {
    return (await res.json()) as ResolveJson;
  } catch (e) {
    return { schema: "vimmer-resolve/1", ok: false, errors: [`The resolve answer is not JSON: ${String(e)}`] };
  }
};

// ---- Sequencing ---------------------------------------------------------------------------------

export type Good = { key: string; input: VideoTimeline; json: ResolveOk };

export type ResolverState = {
  /** The last good resolution (of `good.key`), kept while newer ones are pending or failing. */
  good: Good | null;
  /** The key of the request being waited for (debounce or round trip), else null. */
  pending: string | null;
  /** Why the latest request did not resolve (`ok: false`, not superseded). Cleared by a good answer. */
  error: string | null;
  /** Set once there is no resolver at all (static build): requests stop. */
  unavailable: string | null;
};

export type Clock = { set: (fn: () => void, ms: number) => unknown; clear: (handle: unknown) => void };

export const DEBOUNCE_MS = 150;

export const createResolver = (
  send: (req: ResolveRequest) => Promise<Answer>,
  clock: Clock = { set: (fn, ms) => setTimeout(fn, ms), clear: (h) => clearTimeout(h as ReturnType<typeof setTimeout>) },
  debounceMs = DEBOUNCE_MS,
) => {
  let state: ResolverState = { good: null, pending: null, error: null, unavailable: null };
  // Every request (sent or still debouncing) gets a number; only the newest one's answer counts.
  let latest = 0;
  let timer: unknown = null;
  // The key whose answer `state` reflects (good or failed): asking for it again does nothing.
  let settled: string | null = null;
  const listeners = new Set<() => void>();
  const set = (next: Partial<ResolverState>) => {
    state = { ...state, ...next };
    listeners.forEach((l) => l());
  };
  return {
    get: (): ResolverState => state,
    subscribe: (l: () => void) => {
      listeners.add(l);
      return () => void listeners.delete(l);
    },
    /** Asks for the resolution of `input` (identified by `key`) after the debounce. */
    request: (key: string, input: VideoTimeline, req: ResolveRequest) => {
      if (state.unavailable) return;
      if (key === state.pending || (state.pending === null && key === settled)) return;
      const n = ++latest;
      if (timer !== null) clock.clear(timer);
      set({ pending: key });
      timer = clock.set(() => {
        timer = null;
        void send(req).then(
          (answer) => {
            if (n !== latest) return; // a newer request was made since: this answer is stale
            if ("unavailable" in answer) return set({ unavailable: answer.unavailable, pending: null });
            if (!answer.ok && (answer.superseded || answer.cancelled)) return; // dropped; the newer one answers
            settled = key;
            if (answer.ok) set({ good: { key, input, json: answer }, pending: null, error: null });
            else set({ pending: null, error: answer.errors.join("; ") || "The timeline could not be resolved." });
          },
          (e: unknown) => {
            if (n !== latest) return;
            settled = key;
            set({ pending: null, error: String(e) });
          },
        );
      }, debounceMs);
    },
    /** Forgets the last good resolution (another document was opened). */
    reset: () => {
      latest += 1;
      if (timer !== null) clock.clear(timer);
      timer = null;
      settled = null;
      set({ good: null, pending: null, error: null });
    },
  };
};

export type Resolver = ReturnType<typeof createResolver>;

/** The key of a request: what the answer depends on. `refresh` changes after new narration was made. */
export const resolveKey = (req: ResolveRequest, refresh: unknown): string =>
  JSON.stringify([req.timelineJson, req.projectDir, req.tts, refresh]);

/**
 * The resolution of `timeline` as edited, kept up to date (design B.6 item 1). `current` is true
 * when `good` is of exactly this request; otherwise `good` is the last good one (or null).
 */
export const useResolved = (
  timeline: VideoTimeline,
  req: ResolveRequest,
  refresh: unknown,
  docKey: number,
): ResolverState & { current: boolean; key: string } => {
  const resolver = useMemo(() => createResolver(sendResolve), []);
  const state = useSyncExternalStore(resolver.subscribe, resolver.get, resolver.get);
  // New narration in the cache (background synthesis, a render) is a reason to resolve again.
  const { measured } = useBackgroundNarration();
  const key = resolveKey(req, [refresh, measured]);
  const [doc, setDoc] = useState(docKey);
  useEffect(() => {
    if (doc !== docKey) {
      resolver.reset();
      setDoc(docKey);
    }
  }, [doc, docKey, resolver]);
  useEffect(() => {
    resolver.request(key, timeline, req);
    // `key` covers the request; `timeline` is the parsed form of `req.timelineJson`.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, resolver]);
  const current = state.good?.key === key;
  // What is on screen, for the render's `seen` (render.ts): only a resolution of this very timeline.
  useEffect(() => {
    recordShown(current && state.good ? { timelineJson: req.timelineJson, projectDir: req.projectDir, json: state.good.json } : null);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [current, state.good]);
  return { ...state, current, key };
};
