// Shapes shared by the Studio screens. They mirror the Rust structs in
// desktop/src-tauri/src/{studio,project_assets,renders,generate}.rs (serde camelCase).

import type { EndpointReport } from "../endpoint";

export type Lang = "zh" | "ja" | "en";
export type Orientation = "landscape" | "portrait";
/** `opened`: a folder outside the projects root opened with "Open folder…" (for example one `vimmer template batch` wrote). */
export type Origin = "blank" | "generated" | "imported" | "opened";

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
  /** Made from a storyboard, written or still to be: the editor has its page. */
  drama?: boolean;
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
  // P3 (docs/P3-接口约定.md): absent from an older shell.
  understanding?: Understanding | null;
  transcript?: Transcript | null;
  understandingState?: UnderstandingState;
  understandingError?: string | null;
  transcriptState?: TranscriptState;
  transcriptError?: string | null;
  /** A stock file: its credit ("Photo by … on Pexels"), from the project's credits.json. */
  credit?: string | null;
};

// ---- Free stock pictures and clips (desktop stock.rs, vimmer_media::stock) ----

export type StockProvider = "pexels" | "pixabay";
export type StockKind = "image" | "video";
export type StockOrientation = "landscape" | "portrait" | "square";
export type StockQuery = { provider: StockProvider; kind: StockKind; text: string; orientation?: StockOrientation | null; page: number };
/** A picture or clip found: `thumb` is shown in the results only; `download` is fetched when it is used. */
export type StockItem = {
  provider: StockProvider;
  kind: StockKind;
  id: string;
  width: number;
  height: number;
  durationS?: number | null;
  thumb: string;
  download: string;
  downloadWidth: number;
  downloadHeight: number;
  ext: string;
  author: string;
  authorUrl: string;
  pageUrl: string;
  alt: string;
};
export type StockPage = { items: StockItem[]; total: number; more: boolean };
/** Which libraries have a key (PEXELS_API_KEY, PIXABAY_API_KEY). */
export type StockStatus = { pexels: boolean; pixabay: boolean };

/** A photo that comes with the app (desktop photo_library.rs); `thumb` is a path for `fileUrl`. */
export type LibraryPhoto = { id: string; category: string; title: string; words: string[]; width: number; height: number; thumb: string };

// ---- P3: what the AI knows about a file (docs/P3-接口约定.md) ----

/** A shot of a video, or a transcript segment; times in the file's own milliseconds. */
export type TimeSpan = { startMs: number; endMs: number; text: string };

/** A model's description (`media.json` `understanding`); stale when `key` is not the file's key. */
export type Understanding = {
  version: number;
  key: string;
  model: string;
  atMs: number;
  summary: string;
  tags: string[];
  shots: TimeSpan[];
  quality?: { usable: boolean; notes: string } | null;
};

/** Local recognition (`media.json` `transcript`); empty text: recognized, no speech. */
export type Transcript = { version: number; key: string; language?: string | null; text: string; segments: TimeSpan[] };

export type UnderstandingState = "none" | "analyzing" | "done" | "stale" | "failed";
/** `none`: no sound; `unavailable`: whisper was not found. */
export type TranscriptState = "none" | "pending" | "done" | "stale" | "unavailable" | "failed";

export type UnderstandingModel = "claude-haiku-5-5" | "claude-sonnet-5-5" | "claude-opus-5-5";

/** `understanding_estimate`: what would be sent, at what cost. Nothing is sent to compute it. */
export type UnderstandingEstimate = {
  model: string;
  items: { id: string; images: number; inputTokens: number; transcript: boolean }[];
  totalUsd: number;
  skipped: { id: string; reason: string }[];
  /** What stops a start (no API key, no Python helper); null when it can start. */
  problem: string | null;
  /** Where the requests go (no secret); missing from an older shell: Anthropic's own. */
  endpoint?: EndpointReport;
};

/** `understanding-progress`: one file's state, or (`finished`) the job's totals. */
export type UnderstandingProgress =
  | { job: string; id: string; state: "pending" | "running" | "done" | "failed" | "cancelled"; error: string | null; usd: number }
  | { job: string; state: "finished"; done: number; failed: number; cancelled?: number; usd: number };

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

// Make from… (desktop/src-tauri/src/recipes.rs): a recipe (docs/recipe-格式说明.md) reads an
// address or a file (free), shows the cost, then makes each item's video (Claude writes its
// part) and its translations; each becomes a project.
export type RecipeInfo = {
  id: string;
  name: string;
  description: string;
  button: string;
  kind: "url" | "table" | "json";
  prompt: string;
  placeholder: string;
  formats: string[];
  pickRows: boolean;
  /** `zh`, `ja`, `en`, or `source` (the source's language). */
  standard: string;
  offer: Lang[];
  /** Claude writes part of the video (it then costs money). */
  claude: boolean;
  seePictures: boolean;
  model: string;
  imported: boolean;
  /** What the recipe check finds; a recipe with problems cannot be used. */
  problems: string[];
};

export type RecipeItem = { index: number; name: string; source: string; fields: number; pictures: number; missing: string[] };

export type RecipeRead = { id: string; recipe: string; items: RecipeItem[]; language: Lang };

export type RecipeReadDone = { job: string; ok: boolean; read?: RecipeRead; error?: string; cancelled: boolean };

export type RecipeMakeArgs = {
  read: string;
  /** Which items (null: all). */
  items: number[] | null;
  language: Lang;
  also: Lang[];
  model: GenerateModel | null;
  /** Show Claude the pictures (null: the recipe's choice). */
  pictures: boolean | null;
};

export type RecipeCost = { usd: number; calls: number; inputTokens: number; outputTokens: number };

export type RecipeEstimate = { videos: number; standard: RecipeCost; translations: RecipeCost; total: RecipeCost; model: string };

export type RecipeProgress = { job: string; stage: "read" | "write" | "translate" | "project"; item?: number; language?: Lang | null; message: string };

export type RecipeFinished = {
  job: string;
  ok: boolean;
  projects: { dir: string; name: string; language: Lang; item: number }[];
  problems: string[];
  costUsd: number;
  inputTokens: number;
  outputTokens: number;
  error: string | null;
  errorKind: string | null;
  cancelled: boolean;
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
  understanding?: Understanding;
  transcript?: Transcript;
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

/** One place of a video template to fill (`vimmer_storyboard::template::Slot`). */
export type TemplateSlot = {
  id: string;
  label: string;
  kind: "text" | "number" | "color" | "image" | "video";
  example: string | number;
  hint?: string;
  /** Text: most characters. Number: largest value. */
  max?: number;
  min?: number;
  /** Absent: required. */
  required?: boolean;
  /** The text is spoken (narration). */
  spoken?: boolean;
};

/** An optional, repeated part of a video template (`vimmer_storyboard::template_groups::Group`):
 *  "3 to 5 points". Its count goes to the shell under its id. */
export type TemplateGroup = {
  id: string;
  /** The form's heading ("Points"). */
  label: string;
  /** What one item is called ("point"); absent: the label. */
  item?: string;
  /** The least number of items (absent: 1). The most is `items.length`. */
  min?: number;
  /** Each item's slot ids, in order. */
  items: string[][];
  /** How many items the sample (and the form, at first) uses; absent: all of them. */
  sample?: number;
};

/** A video template: a whole timeline with named places to fill. */
export type TemplateInfo = {
  id: string;
  name: string;
  description: string;
  orientation: Orientation;
  durationS: number;
  slots: TemplateSlot[];
  /** One line for the gallery card; empty: the start of `description`. */
  summary?: string;
  /** What it is good for, as a few short tags. */
  goodFor?: string[];
  /** How many scenes the video has. */
  scenes?: number;
  /** Its optional, repeated parts (absent or empty: none). */
  groups?: TemplateGroup[];
  /** Scenes with every group at its least (absent: `scenes`). */
  minScenes?: number;
  /** `thumb.jpg` of the template (a path for `fileUrl`), or null. */
  thumb: string | null;
  /** `preview.mp4`: a short, silent, sped-up look at the sample video, or null. */
  preview?: string | null;
  /** One of the user's own templates ("My templates"; id `my:<folder>`): can be renamed and deleted. */
  mine?: boolean;
};

// ---- Save as template (desktop `my_templates.rs`, vimmer-storyboard `template_save`) ----------

/** One proposed field of a template made from a project, or a thing that stays fixed (`keep: false`). */
export type ProposedField = {
  id: string;
  label: string;
  kind: TemplateSlot["kind"];
  example: string | number;
  max?: number;
  min?: number;
  spoken: boolean;
  /** The text is also what the narration says. */
  alsoSpoken: boolean;
  required: boolean;
  keep: boolean;
  /** The scene it is first shown in (index); absent: the whole video (colours, shared layers). */
  scene?: number;
  scenes: number[];
  group?: string;
  item?: number;
  /** Fields of a group's items at the same place are one choice. */
  position?: string;
  /** Why Vimmer proposes it so ("Same in every tip", "Shown in 2 scenes"). */
  why?: string;
  hint?: string;
  /** The example with the group's count in place of its number. */
  counted?: string;
  places?: string[];
};

export type ProposedGroup = {
  id: string;
  label: string;
  item: string;
  /** The scenes (indexes) of each item. */
  scenes: number[][];
  /** The project's number of items. */
  count: number;
  min: number;
  max: number;
  /** `master`: instances of one scene master; `layout`: scenes laid out the same. */
  source: "master" | "layout";
  keep: boolean;
};

export type ProposedScene = {
  index: number;
  id: string;
  label: string;
  durationMs: number;
  group?: string;
  item?: number;
  canBeOptional: boolean;
  optional: boolean;
};

export type TemplateProposal = {
  name: string;
  description: string;
  summary: string;
  goodFor: string[];
  guidance: string;
  orientation: Orientation;
  durationS: number;
  limits: string;
  posterMs: number;
  scenes: ProposedScene[];
  fields: ProposedField[];
  groups: ProposedGroup[];
  notes: string[];
};

/** What the review screen gets (`propose_template`). */
export type ProposalView = {
  proposal: TemplateProposal;
  /** The project's latest render when nothing changed since: the template's picture and preview come from it. */
  render: string | null;
  thumb: string | null;
  /** Where the template is saved ("…/My templates"). */
  folder: string;
};

/** The user's corrections to a proposal (anything left out keeps it). */
export type TemplateChoices = {
  name?: string;
  description?: string;
  summary?: string;
  goodFor?: string[];
  guidance?: string;
  posterMs?: number;
  durationS?: number;
  fields?: Record<string, { keep?: boolean; label?: string; max?: number }>;
  groups?: Record<string, { keep?: boolean; min?: number; max?: number }>;
  optional?: string[];
};

export type SavedTemplate = { template: TemplateInfo; fields: number; groups: number; notes: string[] };

/** A folder of "My templates" that is not a usable template, and why. */
export type BrokenTemplate = { folder: string; why: string };

export type TemplateValues = Record<string, string | number>;

/** What asking a model to fill a template would cost (computed locally; nothing is sent). */
export type TemplateFillEstimate = { usd: number; inputTokens: number; outputTokens: number; model: string };

/** A model's values for a template: what fits (`values`) and what was turned down, by label. */
export type TemplateFilled = { values: TemplateValues; rejected: string[]; note: string | null; usd: number; model: string };

export type TemplateFillArgs = { templateId: string; description: string; language: Lang; model: string };

// ---- The scene library ("+ Scene"; desktop `scene_templates.rs`) ----------------------------

export type SceneFormat = "landscape" | "portrait";

/** One format's version of a scene template. */
export type SceneVariant = {
  durationMs: number;
  thumb: string | null;
  preview: string | null;
  /** One of the user's scenes without a picture: the scene filled with its examples, which the picker draws (files relative to the scene's `dir`). */
  still?: Record<string, unknown> | null;
};

/** A ready-made scene with places to fill (`vimmer_storyboard::scene_template`). */
export type SceneTemplateInfo = {
  id: string;
  name: string;
  summary: string;
  description: string;
  category: string;
  /** Its own look, used when the video says nothing. */
  look: "dark" | "light";
  slots: TemplateSlot[];
  /** Its versions; it is offered only for these formats. */
  formats: Partial<Record<SceneFormat, SceneVariant>>;
  /** One of the user's own scenes ("My scenes"; id `my:<folder>`): can be renamed and deleted. */
  mine?: boolean;
  /** It keeps its own colours: it does not follow the video it joins. */
  fixedColors?: boolean;
  /** Its folder (where its files are). */
  dir?: string;
};

/** What a scene inserted at a place takes from the video (`scene_template::Fit`). */
export type SceneFit = {
  /** The background it will use; null: the template's own. */
  bg: string | null;
  /** A scene id, `brand` or `frame` (the default color behind a scene that draws nothing). */
  bgFrom: string | null;
  ink: string | null;
  soft: string | null;
  /** The accent a blank accent field takes; null: the template's own. */
  accent: string | null;
  accentFrom: "brand" | "video" | null;
};

export type SceneLibrary = {
  templates: SceneTemplateInfo[];
  format: SceneFormat;
  fit: SceneFit;
  /** Folders of "My scenes" that are not usable scenes, and why. */
  problems?: BrokenTemplate[];
  /** Where the user's scenes are. */
  mine?: string | null;
};

// ---- Save to my library (desktop `my_scenes.rs`, vimmer-storyboard `scene_save`) -------------

/** What a colour of a scene is for. */
export type ColorRole = "background" | "text" | "secondary" | "accent" | "on_accent" | "panel" | "keep";

/** One place a colour is used. */
export type ColorSite = {
  /** JSON pointer from the scene (`/layers/3/color`). */
  place: string;
  kind: "fill" | "stroke" | "text" | "box" | "decor";
  layer: string;
  big: boolean;
  /** For a text: the place of the fill behind it; absent: the background. */
  behind?: string;
  overPicture: boolean;
  /** What it becomes on the contrasting look, per role. */
  contrast: Record<ColorRole, string>;
};

export type ColorProposal = {
  color: string;
  role: ColorRole;
  sure: boolean;
  why: string;
  area: number;
  text: boolean;
  roles: ColorRole[];
  sites: ColorSite[];
};

export type LookPreview = { look: "dark" | "light"; bg: string; accent?: string; font?: string };

/** What Vimmer proposes for saving one scene to the user's library. */
export type SceneSaveProposal = {
  name: string;
  summary: string;
  sceneId: string;
  format: SceneFormat;
  durationMs: number;
  /** The scene as it will be saved, with this scene's content and colours. */
  scene: Record<string, unknown>;
  fields: ProposedField[];
  colors: ColorProposal[];
  /** Proposed: the colours follow the video it joins. */
  adapt: boolean;
  /** Why the colours are kept by default. */
  reasons: string[];
  own: LookPreview;
  contrast: LookPreview;
  master?: string;
  narration?: string;
  addedBackground?: string;
  picture: boolean;
  /** Where the scene, saved to follow the video and inserted back into it, would differ (empty: it comes back exactly; saving refuses otherwise). */
  roundTrip?: string[];
  notes: string[];
};

export type SceneSaveChoices = {
  name?: string;
  summary?: string;
  fields?: Record<string, { keep?: boolean; label?: string; max?: number }>;
  colors?: Record<string, ColorRole>;
  adapt?: boolean;
};

export type SceneSaveView = { proposal: SceneSaveProposal; folder: string; render: string | null };

export type SaveSceneArgs = { dir: string; timelineJson: string; sceneId: string; choices: SceneSaveChoices; startMs: number | null; saved: boolean };

export type SavedScene = { scene: SceneTemplateInfo; fields: number; adapt: boolean; notes: string[] };

/**
 * A filled scene, for the editor to insert. Asked for as a master (`asMaster`): `master` is the
 * scene master (`{id, name, slots, scene}`) and `scene` its first instance (`{id, master, values}`).
 */
export type FilledScene = { scene: Record<string, unknown>; master?: Record<string, unknown>; look: "dark" | "light"; accent: string | null; copied: string[] };

export type SceneFillArgs = { dir: string; templateId: string; values: TemplateValues; timelineJson: string; after: number | null; asMaster?: boolean };

// ---- Versions of a project's timeline (desktop `history.rs`) ----------------------------------

/** Why a version was saved: "Save", the editor by itself, or an older version brought back. */
export type SaveKind = "manual" | "auto" | "restore";

export type VersionInfo = { id: string; savedMs: number; kind: SaveKind; bytes: number; scenes: number | null; durationMs: number | null };

// ---- Import a video (desktop `video_import.rs`) -------------------------------------------------

/** The analysis started: the review follows through `onVideoImport`. */
export type ImportStarted = { job: string; source: string; cached: boolean; durationMs: number; estimateMs: number };

/** A stage of the local analysis (`frames`, `shots`, `text`, `speech`, `music`, `outline`). */
export type ImportProgress = { job: string; stage: string; message: string; done: number | null; total: number | null };

export type ImportAnalysed = { job: string; ok: boolean; review?: ImportReview; error?: string; cancelled: boolean };

/** One scene's library scene and the text in its fields (`remake::map::Mapping`). */
export type ImportMapping = {
  scene: number;
  template: string;
  shape: string;
  values: Record<string, unknown>;
  gap: string | null;
  leftOut: string[];
  shortened: string[];
  examples: string[];
  by: string;
};

export type ImportStep = { startMs: number; endMs: number; text: string[]; speech: string };
export type ImportText = { role: string; text: string; phonetic: boolean };

/** One scene of the reference as the analysis read it, with the rules' mapping. */
export type ImportScene = {
  n: number;
  startMs: number;
  durationMs: number;
  starts: string;
  layout: string | null;
  /** The reference's frame (absolute path), when it is there. */
  frame: string | null;
  texts: ImportText[];
  steps: ImportStep[];
  /** null: what is said is not known. */
  speech: string | null;
  speechNotes: string[];
  uncertain: string[];
  mapping: ImportMapping;
};

export type ImportSlot = { id: string; label: string; max: number | null; required: boolean };
export type ImportLibraryScene = { id: string; name: string; summary: string; category: string; thumb: string | null; slots: ImportSlot[]; spoken: boolean };
export type ImportPart = { part: number; first: number; last: number; scenes: number; durationMs: number };
export type ImportLayout = { id: string; slots: string[]; scenes: number[] };
export type ImportCleaning = { rule: string; what: string; count: number; examples: string[] };

export type ImportReview = {
  id: string;
  source: string;
  video: string;
  durationMs: number;
  orientation: Orientation;
  cached: boolean;
  analysedMs: number;
  textReason: string | null;
  speechReason: string | null;
  language: string | null;
  scenes: ImportScene[];
  layouts: ImportLayout[];
  parts: ImportPart[];
  library: ImportLibraryScene[];
  cleaning: ImportCleaning[];
  name: string;
};

/** One scene as the person leaves it in the review. */
export type ImportSceneEdit = { n: number; template: string; values: Record<string, unknown>; speech: string | null; dropped: boolean };

export type ImportModelPreview = {
  message: string;
  units: number;
  scenes: number;
  inputTokens: number;
  outputTokens: number;
  usd: number;
  model: string;
  keyPresent: boolean;
  noKeyMessage: string | null;
};

export type ImportModelResult = {
  ok: boolean;
  mappings: ImportMapping[];
  changed: { scene: number; from: string; to: string }[];
  refilled: number[];
  rejected: string[];
  missing: string[];
  usd: number;
  inputTokens: number;
  outputTokens: number;
  model: string;
  error: string | null;
  errorKind: string | null;
};

export type ImportCreateArgs = { review: string; edits: ImportSceneEdit[]; part: number; name: string; mappedBy: string | null; modelRequest: string | null };
export type ImportCreated = { project: ProjectSummary; scenes: number; failed: [number, string][] };
