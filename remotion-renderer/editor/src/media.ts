import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { inTauri } from "./project";
import { assetFileUrl, importIntoOpenProject } from "./studio/session";
import type { AssetUrl } from "../../src/assets";

export type MediaKind = "image" | "audio" | "icon" | "video" | "avatar";

const FILTERS: Record<MediaKind, { name: string; extensions: string[] }> = {
  image: { name: "Images", extensions: ["png", "jpg", "jpeg", "webp"] },
  audio: { name: "Audio", extensions: ["wav", "mp3", "m4a", "aac", "aif", "aiff"] },
  icon: { name: "SVG icons", extensions: ["svg"] },
  // The narrator: a face photo, or a ~30 s clip of the person talking calmly (lip-synced).
  avatar: { name: "Photos and talking videos", extensions: ["png", "jpg", "jpeg", "webp", "mp4", "mov", "m4v", "webm"] },
  // The desktop import converts mkv, avi, mts and the rest to .mp4, so the timeline only ever
  // names .mp4/.mov/.m4v/.webm (layers.ts checkClip).
  video: {
    name: "Video clips",
    extensions: ["mp4", "mov", "m4v", "webm", "mkv", "avi", "mts", "m2ts", "flv", "wmv", "mpg", "mpeg", "3gp"],
  },
};

export const canChooseMedia = (): boolean => inTauri();

/**
 * Asks for a file, copies it into the open project (or, with no project open, into the public
 * folder) and returns the path the timeline names it by. Resolves to null when the dialog is
 * cancelled.
 */
export const chooseAndImport = async (kind: MediaKind): Promise<string | null> => {
  const picked = await open({ multiple: false, directory: false, filters: [FILTERS[kind]] });
  if (!picked) return null;
  const source: string = picked;
  return (await importIntoOpenProject(source)) ?? invoke<string>("import_asset", { source });
};

/**
 * Builds asset URLs from the files on disk, so preview shows files added after the build: a file
 * of the open project from its folder, anything else from the public folder (`root`).
 */
export const assetUrlFor = (root: string): AssetUrl => (path) => assetFileUrl(path, root);

export const loadAssetRoot = (): Promise<string> => invoke<string>("asset_root");

/**
 * A video file's length in ms from its metadata, or null (no file, no length, or no answer within
 * `timeoutMs`). The element only loads metadata: it is muted, never played and dropped at once
 * (the preview's clip lengths are read the same way, Preview.tsx useClipLengths).
 */
export const measureVideoMs = (url: string, timeoutMs = 8000): Promise<number | null> =>
  new Promise((resolve) => {
    const v = document.createElement("video");
    let done = false;
    const finish = (ms: number | null) => {
      if (done) return;
      done = true;
      window.clearTimeout(timer);
      v.removeAttribute("src");
      resolve(ms);
    };
    const timer = window.setTimeout(() => finish(null), timeoutMs);
    v.preload = "metadata";
    v.muted = true;
    v.onloadedmetadata = () => finish(Number.isFinite(v.duration) && v.duration > 0 ? Math.round(v.duration * 1000) : null);
    v.onerror = () => finish(null);
    v.src = url;
  });
