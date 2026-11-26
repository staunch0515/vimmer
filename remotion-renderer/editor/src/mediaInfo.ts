// What the editor knows about each video clip source from the import pipeline's derived files
// (docs/P1-接口约定.md sections 3-5): derived state, preview proxy, preview audio, length, display
// size. Pure: no Tauri, no DOM, so the state transitions are tested in node
// (test/editor-media-info.test.ts). mediaStore.ts asks the shell and keeps the live map.

import type { MediaAsset, MediaDerived, MediaDerivedState, MediaProgress, MediaStrip } from "./studio/types";

/**
 * - `unknown`: not answered yet (asked, or about to be).
 * - `unsupported`: the shell has no derived media (an older desktop app) or the ask failed: the
 *   preview does what it did before derived files existed.
 */
export type SourceState = MediaDerivedState | "unknown" | "unsupported";

export type SourceMedia = {
  /** Absolute path of the source file. */
  file: string;
  /** Content key (manifest), when known: progress events name files by it too. */
  key: string | null;
  state: SourceState;
  /** 0..1 while pending. */
  progress: number;
  error: string | null;
  /** Absolute paths. */
  proxy: string | null;
  audio: string | null;
  durationMs: number | null;
  width: number | null;
  height: number | null;
  hasAudio: boolean | null;
  /** The filmstrip (absolute path and tile geometry) and the waveform peaks file, when made (P2 batch B). */
  strip?: MediaStrip | null;
  wave?: string | null;
  /** The old `clip_audio` answer, used when there are no derived files: undefined while asked. */
  legacyAudio?: string | null;
};

export type MediaMap = ReadonlyMap<string, SourceMedia>;

export const unknownSource = (file: string): SourceMedia => ({
  file,
  key: null,
  state: "unknown",
  progress: 0,
  error: null,
  proxy: null,
  audio: null,
  durationMs: null,
  width: null,
  height: null,
  hasAudio: null,
});

const withDerived = (base: SourceMedia, d: MediaDerived): SourceMedia => ({
  ...base,
  state: d.state,
  error: d.error ?? null,
  proxy: d.state === "ready" ? d.proxy ?? null : null,
  audio: d.state === "ready" ? d.audio ?? null : null,
  strip: d.strip ?? base.strip ?? null,
  wave: d.wave ?? base.wave ?? null,
  progress: d.state === "ready" ? 1 : d.state === "pending" ? base.progress : 0,
});

/** A manifest entry, for the file it stands for (`file`: the editor's absolute path of it). */
export const fromAsset = (asset: MediaAsset, file: string, prev?: SourceMedia): SourceMedia =>
  withDerived(
    {
      ...(prev ?? unknownSource(file)),
      file,
      key: asset.key || prev?.key || null,
      durationMs: asset.durationMs ?? prev?.durationMs ?? null,
      width: asset.width ?? prev?.width ?? null,
      height: asset.height ?? prev?.height ?? null,
      hasAudio: asset.hasAudio ?? prev?.hasAudio ?? null,
    },
    asset.derived,
  );

/** A `media_derived` answer for `file` (keeps what the manifest or meta told before). */
export const fromDerived = (file: string, derived: MediaDerived, prev?: SourceMedia): SourceMedia =>
  withDerived(prev ?? unknownSource(file), derived);

/** The files a `media-progress` event is about: by content key, else by path. */
export const matchesProgress = (m: SourceMedia, p: Pick<MediaProgress, "key" | "file">): boolean =>
  (m.key != null && m.key === p.key) || m.file === p.file;

/**
 * A `media-progress` event. Returns the new map and the files to ask again: an event carries no
 * paths, so a file that became ready is asked (`media_derived`) for its proxy and audio. Until
 * that answer it stays pending (progress 1), so the preview never switches to a proxy it has no
 * path for.
 */
export const applyProgress = (map: MediaMap, p: MediaProgress): { map: Map<string, SourceMedia>; refresh: string[] } => {
  const next = new Map(map);
  const refresh: string[] = [];
  for (const [file, m] of map) {
    if (!matchesProgress(m, p)) continue;
    if (m.state === "unsupported") continue;
    if (p.state === "failed") next.set(file, { ...m, state: "failed", error: p.error ?? "failed", proxy: null, audio: null, progress: 0 });
    else if (p.state === "pending") next.set(file, { ...m, state: "pending", error: null, progress: clamp01(p.progress) });
    else {
      next.set(file, m.state === "ready" ? m : { ...m, state: "pending", progress: 1 });
      refresh.push(file);
    }
  }
  return { map: next, refresh };
};

const clamp01 = (v: number) => (Number.isFinite(v) ? Math.min(1, Math.max(0, v)) : 0);

/**
 * The clip sound to play for a source, as the mixer wants it (audioPlan's `clipAudio`): a path,
 * null when the clip has no sound (or none could be made), undefined while it is not known yet.
 */
export const clipAudioOf = (m: SourceMedia | undefined): string | null | undefined => {
  if (!m) return undefined;
  switch (m.state) {
    case "ready":
      return m.audio;
    case "none":
      return null;
    case "unsupported":
    case "failed":
      // No derived files: the old extraction (clip_audio), as before them.
      return m.legacyAudio;
    default:
      return undefined;
  }
};

/** Whether this source still waits on the shell (asked, or its derived files are being made). */
export const isWaiting = (m: SourceMedia | undefined): boolean => !m || m.state === "unknown" || m.state === "pending";

/**
 * Length and display size from a cache directory's meta.json. Its layout is the pipeline's (the
 * contract only says it holds the probe), so this reads the likely spellings and ignores the rest.
 */
export const readMeta = (json: unknown): { durationMs: number | null; width: number | null; height: number | null } => {
  const out = { durationMs: null as number | null, width: null as number | null, height: null as number | null };
  if (!json || typeof json !== "object") return out;
  const objects: Record<string, unknown>[] = [json as Record<string, unknown>];
  for (const k of ["probe", "source", "video", "info"]) {
    const v = (json as Record<string, unknown>)[k];
    if (v && typeof v === "object") objects.push(v as Record<string, unknown>);
  }
  const num = (v: unknown) => (typeof v === "number" && Number.isFinite(v) && v > 0 ? v : null);
  for (const o of objects) {
    out.durationMs ??= num(o.durationMs) ?? num(o.duration_ms) ?? (num(o.duration) != null ? Math.round(num(o.duration)! * 1000) : null);
    out.width ??= num(o.width) ?? num(o.displayWidth) ?? num(o.display_width);
    out.height ??= num(o.height) ?? num(o.displayHeight) ?? num(o.display_height);
  }
  return out;
};

/** The directory of a path (the cache directory of a proxy). */
export const dirOf = (path: string): string => path.replace(/[\\/][^\\/]*$/, "");

/** A short file name for notes. */
export const fileName = (path: string): string => path.split(/[\\/]/).pop() ?? path;

/** Whether an error from `invoke` says the command does not exist (an older shell). */
export const isMissingCommand = (e: unknown): boolean =>
  /not found|unknown command|no command|not allowed|did not find|has no command/i.test(e instanceof Error ? e.message : String(e));
