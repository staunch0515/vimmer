// Shapes shared by the Studio screens. They mirror the Rust structs in
// desktop/src-tauri/src/{studio,project_assets,renders,generate}.rs (serde camelCase).

export type Lang = "zh" | "ja" | "en";
export type Orientation = "landscape" | "portrait";
export type Origin = "blank" | "generated" | "imported";

export type ProjectSummary = {
  /** Absolute path of the project folder; the project's identity in every call. */
  dir: string;
  name: string;
  createdMs: number;
  updatedMs: number;
  lang: Lang | null;
  orientation: Orientation;
  durationMs: number;
  origin: Origin;
  renders: number;
  /** Absolute path of thumb.jpg, when there is one. */
  thumb: string | null;
  thumbVersion: number;
};

export type RenderRecord = {
  id: string;
  /** Project-relative (`renders/x.mp4`), or absolute when saved elsewhere. */
  file: string;
  finishedMs: number;
  bytes: number;
  durationMs: number;
  options: Record<string, unknown> | null;
  imported: boolean;
  /** Absolute path. */
  path: string;
  missing: boolean;
};

/** What saving a project wrote: the summary, the text as written (files of the project named by
 * id) and how many path references became ids. An older shell answers the summary alone. */
export type SavedProject = ProjectSummary & { timelineJson?: string; converted?: number };

export type OpenedProject = {
  project: ProjectSummary;
  timelineJson: string;
};

export type ImportedProject = {
  project: ProjectSummary;
  copied: string[];
  /** Files the timeline names that were found nowhere. */
  missing: string[];
  /** Files not next to the timeline but found in another project (also in `copied`). */
  borrowed: { path: string; project: string }[];
};

/** "Save as" from a project: the timeline, and the project files it names in `filesDir`. */
export type ExportedTimeline = {
  path: string;
  filesDir: string | null;
  copied: string[];
  missing: string[];
};

export type StudioSettings = {
  root: string;
  defaultRoot: string;
  isDefault: boolean;
  recent: ProjectSummary[];
};

export type AssetKind = "image" | "icon" | "video" | "audio" | "font";

export type AssetInfo = {
  /** Project-relative path: the file's current place (`assets/pic.png`). */
  path: string;
  /** Its id in the project's media list: the timeline names it `asset:<id>` (never shown). Null or
   * absent when the list could not be read (an older shell: the timeline names files by path). */
  id?: string | null;
  name: string;
  kind: AssetKind;
  bytes: number;
  modifiedMs: number;
  width: number | null;
  height: number | null;
  durationMs: number | null;
  /** A video: whether it has a sound track; null or absent when not known. */
  hasAudio?: boolean | null;
  /** Scene ids (and "Music", "Brand") that use the file. */
  usedBy: string[];
  /** Absolute path, for the preview. */
  file: string;
};

/** `id`: the file's id in the project's media list (the timeline names it `asset:<id>`); null when it could not be registered. */
export type ImportedAsset = { source: string; path: string; id?: string | null; reused: boolean };

/** A file renamed or replaced under the same id (`rename_asset`, `replace_asset`). */
export type ChangedAsset = { id: string; path: string; oldPath: string; key: string };

export type RendersChanged = { project: ProjectSummary; renders: RenderRecord[] };

export type GenerateModel = "claude-opus-5-5" | "claude-sonnet-5-5";

export type GenerateArgs = {
  text: string;
  lang: Lang;
  orientation: Orientation;
  targetSeconds: number | null;
  model: GenerateModel;
  illustrate: boolean;
  /** Illustration detail; missing means `rich`. */
  detail?: IllustrationDetail;
  name: string | null;
};

/** `rich`: layered, lit, textured pictures; `simple`: the original flat ones (cheaper). */
export type IllustrationDetail = "rich" | "simple";

export type Cost = { typical: number; worst: number };

export type Estimate = {
  model: string;
  inputTokens: number;
  outputTokens: number;
  scenes: number;
  storyboard: Cost;
  illustrate: Cost | null;
  total: Cost;
  /** Something that stops a generation before any call (the Python helper is missing). */
  problem: string | null;
};

export type GenerateProgress = { stage: "storyboard" | "illustrations" | "project"; message: string };

export type GenerateFinished = {
  ok: boolean;
  cancelled: boolean;
  project: ProjectSummary | null;
  costUsd: number;
  inputTokens: number;
  outputTokens: number;
  scenes: number;
  illustrated: number;
  warnings: string[];
  errorKind: string | null;
  error: string | null;
};

// Derived media (docs/P1-接口约定.md section 4): the import pipeline's preview proxy, preview
// audio, thumbnail strip and waveform of each file, from `media_manifest` / `media_derived`.

/** `none`: this kind of file has no derived files. */
export type MediaDerivedState = "ready" | "pending" | "failed" | "none";

export type MediaStrip = { file: string; tiles: number; tileWidth: number; tileHeight: number; intervalMs: number };

export type MediaDerived = {
  state: MediaDerivedState;
  error: string | null;
  /** Absolute paths; null when not made (yet) or not applicable. */
  proxy: string | null;
  audio: string | null;
  strip: MediaStrip | null;
  wave: string | null;
};

/** One entry of the project's media.json, with its derived files' current state. */
export type MediaAsset = {
  id: string;
  /** Project-relative, as the timeline names the file. */
  path: string;
  kind: AssetKind;
  key: string;
  bytes: number;
  modifiedMs: number;
  durationMs: number | null;
  /** Display size (upright). */
  width: number | null;
  height: number | null;
  rotation: number | null;
  fps: number | null;
  hasAudio: boolean | null;
  hdr: boolean | null;
  missing: boolean;
  /** Absolute path. */
  file: string;
  derived: MediaDerived;
};

/** The `media-progress` event: a file's derived files changed state. */
export type MediaProgress = {
  key: string;
  /** Absolute path of the source file. */
  file: string;
  state: "pending" | "ready" | "failed";
  /** 0..1 */
  progress: number;
  error: string | null;
};
