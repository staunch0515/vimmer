// What the timeline draws from the import pipeline's derived files (P2 batch B): each clip's
// filmstrip sprite (`strip.jpg`, one image per file whatever the zoom) and each sound's peaks
// (`wave.json`), plus file lengths for trimming. Desktop app (and the mocked shell): through the
// one media store (clipMedia.ts). Without it (the plain browser editor) there are no strips or
// waves; lengths still come from the resolution or the browser.

import { useEffect, useMemo, useSyncExternalStore } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import type { VideoTimeline } from "../../src/types/timeline";
import { resolveAsset } from "../../src/assets";
import { useClipMedia } from "./clipMedia";
import { assetUrlFor, measureVideoMs } from "./media";
import { parseWave, type Wave } from "./waveform";
import { refPath } from "./studio/session";
import type { StripGeometry } from "./clipTrim";
import type { ResolveOk } from "./resolve";

export type StripView = { url: string; geom: StripGeometry };

export type TimelineMedia = {
  /** The file's length (ms) when known. */
  fileMs: (src: string) => number | null;
  /** Whether the file has a sound track (null: unknown). */
  hasAudio: (src: string) => boolean | null;
  /** The filmstrip once its sprite has loaded; "pending" while it is made or loading; null: none. */
  strip: (src: string) => StripView | "pending" | null;
  /** The peaks once loaded; "pending" while made or loading; null: none (no sound, failed, no shell). */
  wave: (src: string) => Wave | "pending" | null;
};

// ---- Loaded sprites and peaks, by URL (shared by every block) ---------------------------------

type Loaded<T> = { state: "loading" } | { state: "ok"; value: T } | { state: "failed" };
const sprites = new Map<string, Loaded<true>>();
const waves = new Map<string, Loaded<Wave>>();
const lengths = new Map<string, Loaded<number>>();
let version = 0;
const listeners = new Set<() => void>();
const bump = () => {
  version += 1;
  listeners.forEach((l) => l());
};
const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => void listeners.delete(l);
};
const getVersion = () => version;

const loadSprite = (url: string) => {
  if (sprites.has(url) || typeof Image === "undefined") return;
  sprites.set(url, { state: "loading" });
  const img = new Image();
  img.onload = () => {
    sprites.set(url, { state: "ok", value: true });
    bump();
  };
  img.onerror = () => {
    sprites.set(url, { state: "failed" });
    bump();
  };
  img.src = url;
};

const loadWave = (url: string) => {
  if (waves.has(url)) return;
  waves.set(url, { state: "loading" });
  fetch(url)
    .then((r) => (r.ok ? r.json() : null))
    .then((json) => {
      const w = parseWave(json);
      waves.set(url, w ? { state: "ok", value: w } : { state: "failed" });
      bump();
    })
    .catch(() => {
      waves.set(url, { state: "failed" });
      bump();
    });
};

const measure = (key: string, url: string) => {
  if (lengths.has(key)) return;
  lengths.set(key, { state: "loading" });
  void measureVideoMs(url).then((ms) => {
    lengths.set(key, ms != null ? { state: "ok", value: ms } : { state: "failed" });
    bump();
  });
};

const fileUrl = (path: string): string | null => {
  try {
    return convertFileSrc(path);
  } catch {
    return null;
  }
};

/** Every media file the timeline rows draw: background clips, scene audio, voice-over clips. */
export const timelineSources = (t: VideoTimeline): { clips: string[]; sounds: string[] } => {
  const clips = new Set<string>();
  const sounds = new Set<string>();
  for (const s of t.scenes) {
    if (s.video?.src) clips.add(s.video.src);
    if (s.audio?.source) sounds.add(s.audio.source);
  }
  for (const v of t.voiceover ?? []) if (v.source) sounds.add(v.source);
  return { clips: [...clips], sounds: [...sounds] };
};

/** File lengths the resolution knows: a clip without a trim end played to its file's end. */
export const lengthsFromResolution = (t: VideoTimeline, json: ResolveOk | null): Map<string, number> => {
  const out = new Map<string, number>();
  json?.resolved.scenes.forEach((r, i) => {
    const s = t.scenes[i];
    const clip = r.clip;
    if (!s?.video || !clip || s.id !== r.id) return;
    if (s.video.trim_end_ms == null) out.set(s.video.src, clip.trim_start_ms + clip.source_ms);
  });
  return out;
};

export const useTimelineMedia = (timeline: VideoTimeline, assetRoot: string | null | undefined, resolved: ResolveOk | null): TimelineMedia => {
  const { clips, sounds } = useMemo(() => timelineSources(timeline), [timeline]);
  const media = useClipMedia(useMemo(() => [...clips, ...sounds], [clips, sounds]), assetRoot, "timeline");
  const v = useSyncExternalStore(subscribe, getVersion, getVersion);
  const fromResolution = useMemo(() => lengthsFromResolution(timeline, resolved), [timeline, resolved]);
  // A length nothing else knows is read from the file (as the preview does), once per file.
  useEffect(() => {
    for (const src of clips) {
      if (media?.get(src)?.durationMs != null || fromResolution.has(src)) continue;
      if (media && (media.get(src)?.state ?? "unknown") === "unknown") continue;
      measure(src, resolveAsset(refPath(src), assetRoot != null ? assetUrlFor(assetRoot) : null));
    }
  }, [clips, media, fromResolution, assetRoot]);
  return useMemo((): TimelineMedia => {
    const known = (src: string) => media?.get(src) ?? null;
    return {
      fileMs: (src) => {
        const m = known(src)?.durationMs;
        if (m != null) return m;
        const r = fromResolution.get(src);
        if (r != null) return r;
        const l = lengths.get(src);
        return l?.state === "ok" ? l.value : null;
      },
      hasAudio: (src) => known(src)?.hasAudio ?? null,
      strip: (src) => {
        const m = known(src);
        if (!m) return null;
        if (!m.strip) return m.state === "pending" || m.state === "unknown" ? "pending" : null;
        const url = fileUrl(m.strip.file);
        if (!url) return null;
        const s = sprites.get(url);
        if (!s) {
          loadSprite(url);
          return "pending";
        }
        if (s.state === "loading") return "pending";
        if (s.state === "failed") return null;
        return { url, geom: { tiles: m.strip.tiles, tileWidth: m.strip.tileWidth, tileHeight: m.strip.tileHeight, intervalMs: m.strip.intervalMs } };
      },
      wave: (src) => {
        const m = known(src);
        if (!m) return null;
        if (!m.wave) return m.state === "pending" || m.state === "unknown" ? "pending" : null;
        const url = fileUrl(m.wave);
        if (!url) return null;
        const w = waves.get(url);
        if (!w) {
          loadWave(url);
          return "pending";
        }
        return w.state === "ok" ? w.value : w.state === "loading" ? "pending" : null;
      },
    };
    // `v` changes when a sprite, peaks or a length finished loading.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [media, fromResolution, v]);
};
