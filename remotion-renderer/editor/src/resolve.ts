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
};

export type ResolvedTimeline = {
  timeline: VideoTimeline;
  scenes: ResolvedScene[];
  total_frames: number;
  estimated: boolean;
  fingerprint: string;
  beats_pending: boolean;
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

// ---- Transport ----------------------------------------------------------------------------------

const ROUTE = "/__vimmer/resolve";
export const STATIC_NOTE = "这个版本没有时间解析服务（需要桌面应用或 npm run editor）：预览和时间线按保存的时长显示，不含旁白拉长、踩点和模板展开。";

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
  const key = resolveKey(req, refresh);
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
  return { ...state, current: state.good?.key === key, key };
};
