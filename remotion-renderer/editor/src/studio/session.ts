// What the editor needs to know about the open project outside React: which asset paths are
// the project's own files (so previews load them from the project folder, not the public one),
// the ids of its media list (a timeline names a project file `asset:<id>`; mediaRefs.ts), and
// where an import should go. App.tsx sets this when a project opens or closes; media.ts
// reads it. With no project open, everything behaves as it did before projects existed.
import { useSyncExternalStore } from "react";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { assetIdOf, assetRef, fileName } from "../mediaRefs";
import type { ImportedAsset } from "./types";

/** A file of the project as the asset list gives it: its path and, when registered, its id. */
export type ProjectFile = { path: string; id?: string | null };

type OpenProject = {
  dir: string;
  files: Set<string>;
  /** id → current path (the project's media list). */
  ids: Map<string, string>;
  /** path → id. */
  byPath: Map<string, string>;
  onImport?: () => void;
};

let open: OpenProject | null = null;
let version = 0;
const listeners = new Set<() => void>();
const changed = () => {
  version += 1;
  listeners.forEach((l) => l());
};

/** Re-render on a change of the open project's files or ids (useSyncExternalStore). */
export const subscribeProject = (l: () => void): (() => void) => {
  listeners.add(l);
  return () => void listeners.delete(l);
};
export const projectVersion = (): number => version;

/** Re-renders the calling component when the open project's files or ids change; returns the version. */
export const useProjectFiles = (): number => useSyncExternalStore(subscribeProject, projectVersion, projectVersion);

const fill = (p: OpenProject, files: Iterable<ProjectFile | string>) => {
  p.files = new Set();
  p.ids = new Map();
  p.byPath = new Map();
  for (const f of files) {
    const { path, id } = typeof f === "string" ? { path: f, id: null } : f;
    p.files.add(path);
    if (id) {
      p.ids.set(id, path);
      p.byPath.set(path, id);
    }
  }
};

/** Marks a project as open, with its media files (project-relative paths and ids). */
export const setOpenProject = (dir: string, files: Iterable<ProjectFile | string>, onImport?: () => void): void => {
  open = { dir, files: new Set(), ids: new Map(), byPath: new Map(), onImport };
  fill(open, files);
  changed();
};

export const clearOpenProject = (): void => {
  open = null;
  changed();
};

/** Replaces the known files of the open project (after its asset list was read again). */
export const setProjectFiles = (dir: string, files: Iterable<ProjectFile | string>): void => {
  if (open?.dir !== dir) return;
  fill(open, files);
  changed();
};

export const openProjectDir = (): string | null => open?.dir ?? null;

/** The current path of a project file named by id (null: no project, or an id it does not know). */
export const pathOfId = (id: string): string | null => open?.ids.get(id) ?? null;

/** The id of a project file by its path (null: not a registered file of the open project). */
export const idOfPath = (path: string): string | null => open?.byPath.get(path) ?? null;

/** The path a reference stands for: a path is itself; `asset:<id>` its file's current path. */
export const refPath = (ref: string): string => {
  const id = assetIdOf(ref);
  return id === null ? ref : (pathOfId(id) ?? ref);
};

/** How new references to a project file are written: by id when it has one, else by path. */
export const refFor = (path: string): string => {
  const id = idOfPath(path);
  return id ? assetRef(id) : path;
};

/** What the UI shows for a reference: a path as written, a file named by id by its name. */
export const refName = (ref: string): string => {
  const id = assetIdOf(ref);
  if (id === null) return ref;
  const path = pathOfId(id);
  return path ? fileName(path) : "Missing file";
};

/** A short label: a file named by id by its name, a path by its last part. */
export const refShortName = (ref: string): string => (assetIdOf(ref) !== null ? refName(ref) : fileName(ref));

/** A tooltip for a reference: the file's path (a file named by id: its current path). */
export const refTitle = (ref: string): string => {
  const id = assetIdOf(ref);
  if (id === null) return ref;
  return pathOfId(id) ?? "This file is not in the project any more.";
};

/** True when the reference is a file of the open project (which then wins over the public folder). */
export const isProjectFile = (ref: string): boolean => {
  if (!open) return false;
  const id = assetIdOf(ref);
  return id !== null ? open.ids.has(id) : open.files.has(ref);
};

/** The absolute path a timeline reference stands for: the project's file, else under `publicRoot`. */
export const resolveAssetPath = (ref: string, publicRoot: string): string => {
  const path = refPath(ref);
  return open && open.files.has(path) ? `${open.dir}/${path}` : `${publicRoot}/${path}`;
};

/** The URL the webview loads a timeline asset from (desktop app). */
export const assetFileUrl = (path: string, publicRoot: string): string => convertFileSrc(resolveAssetPath(path, publicRoot));

const remember = (project: OpenProject, path: string, id: string | null | undefined) => {
  project.files.add(path);
  if (id) {
    project.ids.set(id, path);
    project.byPath.set(path, id);
  }
  changed();
};

/**
 * Copies a picked file into the open project and returns how the timeline names it (`asset:<id>`,
 * or its path when it could not be registered), or null when no project is open (the caller then
 * imports into the public folder, as before).
 */
export const importIntoOpenProject = async (source: string): Promise<string | null> => {
  const project = open;
  if (!project) return null;
  const [got] = await invoke<ImportedAsset[]>("import_assets", { dir: project.dir, sources: [source] });
  // Known at once, so the preview finds the file before the asset list is read again.
  remember(project, got.path, got.id);
  project.onImport?.();
  return got.id ? assetRef(got.id) : got.path;
};

/**
 * A file the editor itself wrote into the open project (a recording): known at once, and its id
 * asked from the media list. Resolves to how the timeline names it.
 */
export const addProjectFile = async (path: string): Promise<string> => {
  const project = open;
  if (!project) return path;
  remember(project, path, null);
  project.onImport?.();
  try {
    const [id] = await invoke<(string | null)[]>("asset_ids", { dir: project.dir, paths: [path] });
    if (id) remember(project, path, id);
    return id ? assetRef(id) : path;
  } catch {
    return path;
  }
};

// An unsaved project document is mirrored to localStorage like a plain one (App.tsx's draft);
// this remembers which project it belongs to, so the next launch reopens that project.
const DRAFT_PROJECT_KEY = "vimmer-studio-draft:project";

export const rememberDraftProject = (dir: string | null): void => {
  try {
    if (dir) window.localStorage.setItem(DRAFT_PROJECT_KEY, dir);
    else window.localStorage.removeItem(DRAFT_PROJECT_KEY);
  } catch {
    /* storage unavailable */
  }
};

export const draftProject = (): string | null => {
  try {
    return window.localStorage.getItem(DRAFT_PROJECT_KEY);
  } catch {
    return null;
  }
};
