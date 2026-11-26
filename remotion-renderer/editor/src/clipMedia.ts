// The editor's one media store (mediaStore.ts) and the hook the preview reads it through.

import { useEffect, useMemo, useSyncExternalStore } from "react";
import { tauriApi } from "./studio/api";
import { openProjectDir, isProjectFile, resolveAssetPath } from "./studio/session";
import { inTauri } from "./project";
import { MediaStore } from "./mediaStore";
import type { SourceMedia } from "./mediaInfo";

let store: MediaStore | null = null;

/** The one store of the editor (desktop app), created on first use. */
export const mediaStore = (): MediaStore => (store ??= new MediaStore(tauriApi));

export type ClipMedia = {
  /** What is known about the clip source the timeline names `src` (null: nothing yet). */
  get: (src: string) => SourceMedia | null;
  /** Absolute path of `src`. */
  fileOf: (src: string) => string;
  store: MediaStore;
};

/**
 * The derived media of `sources` (timeline paths), re-rendering when any of it changes. Null
 * outside the desktop app or without an asset root (everything then falls back).
 */
export const useClipMedia = (sources: string[], assetRoot: string | null | undefined, owner = "preview"): ClipMedia | null => {
  const enabled = inTauri() && assetRoot != null;
  const s = enabled ? mediaStore() : null;
  const version = useSyncExternalStore(s?.subscribe ?? noSubscribe, s?.getVersion ?? zero, zero);
  // The files they stand for: a project opening (or a file imported into it) changes them while
  // the timeline paths stay the same.
  const entries = s && assetRoot != null ? sources.map((path) => ({ path, file: resolveAssetPath(path, assetRoot), inProject: isProjectFile(path) })) : [];
  const key = entries.map((e) => `${e.path}\t${e.file}\t${e.inProject ? 1 : 0}`).join("\n");
  const dir = openProjectDir();
  useEffect(() => {
    if (!s) return;
    s.want(
      (key ? key.split("\n") : []).map((line) => {
        const [path, file, inProject] = line.split("\t");
        return { path, file, inProject: inProject === "1" };
      }),
      dir,
      owner,
    );
  }, [s, key, dir, owner]);
  return useMemo(() => {
    if (!s || assetRoot == null) return null;
    const fileOf = (src: string) => resolveAssetPath(src, assetRoot);
    return { get: (src) => s.get(fileOf(src)) ?? null, fileOf, store: s };
    // `version` re-makes the lookup, so its users see the change.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [s, assetRoot, version]);
};

const noSubscribe = () => () => undefined;
const zero = () => 0;
