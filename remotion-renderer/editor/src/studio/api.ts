// The one module the Studio screens call. `tauriApi` talks to the desktop shell
// (desktop/src-tauri/src/{studio,project_assets,renders,generate}.rs); `createFakeApi` in
// ./fake.ts serves the same interface from memory for the browser.
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { ask, open } from "@tauri-apps/plugin-dialog";
import { createContext, useContext } from "react";
import { MATERIAL_EXTENSIONS, MEDIA_EXTENSIONS } from "./format";
import type {
  AssetInfo,
  ChangedAsset,
  Estimate,
  GenerateArgs,
  GenerateFinished,
  GenerateProgress,
  RecipeEstimate,
  RecipeFinished,
  RecipeInfo,
  RecipeMakeArgs,
  RecipeProgress,
  RecipeReadDone,
  ImportAnalysed,
  ImportCreateArgs,
  ImportCreated,
  ImportMapping,
  ImportModelPreview,
  ImportModelResult,
  ImportProgress,
  ImportSceneEdit,
  ImportStarted,
  ImportedAsset,
  LibraryPhoto,
  ImportedProject,
  ExportedTimeline,
  FilledScene,
  SceneFillArgs,
  SceneLibrary,
  SceneSaveView,
  SceneTemplateInfo,
  SaveSceneArgs,
  SavedScene,
  SaveKind,
  VersionInfo,
  MediaAsset,
  MediaDerived,
  MediaProgress,
  Lang,
  OpenedProject,
  Orientation,
  ProjectSummary,
  RenderRecord,
  RendersChanged,
  SavedProject,
  StudioSettings,
  TemplateFillArgs,
  TemplateFillEstimate,
  TemplateFilled,
  TemplateInfo,
  TemplateValues,
  BrokenTemplate,
  ProposalView,
  SavedTemplate,
  TemplateChoices,
  UnderstandingEstimate,
  UnderstandingProgress,
  StockItem,
  StockPage,
  StockQuery,
  StockStatus,
} from "./types";

export interface StudioApi {
  // Settings and projects
  settings(): Promise<StudioSettings>;
  setProjectsRoot(root: string): Promise<StudioSettings>;
  listProjects(): Promise<ProjectSummary[]>;
  createProject(name: string, lang: Lang | null, orientation: Orientation): Promise<ProjectSummary>;
  /** The video templates that ship with the app, then the user's own ("My templates"). */
  listTemplates(): Promise<TemplateInfo[]>;
  /** Save as template: what Vimmer proposes for the project in `dir` (local rules; nothing is sent). */
  proposeTemplate(dir: string): Promise<ProposalView>;
  /** Writes the project in `dir` as a template of the user's own, with `choices` over the proposal. */
  saveAsTemplate(dir: string, choices: TemplateChoices): Promise<SavedTemplate>;
  /** Folders of "My templates" that are not usable templates. */
  myTemplateProblems(): Promise<BrokenTemplate[]>;
  renameMyTemplate(id: string, name: string): Promise<TemplateInfo>;
  /** Moves one of the user's templates to the Trash. */
  trashMyTemplate(id: string): Promise<void>;
  /** Shows "My templates" (or one template's folder) in Finder. */
  revealMyTemplates(id?: string): Promise<void>;
  /** A new project from a template: slots left out or blank take the template's example; a
   *  group's id gives how many of its items are used. `files`: slot id to a picture or clip on
   *  this computer, imported into the project for that slot. */
  createFromTemplate(templateId: string, name: string, values: TemplateValues, files?: Record<string, string>): Promise<ProjectSummary>;
  /** The cost of asking a model to fill the template. Free: no API call is made. */
  templateFillEstimate(args: TemplateFillArgs): Promise<TemplateFillEstimate>;
  /** Asks a model for the template's texts (paid). Call only after the user confirmed the estimate. */
  templateFill(args: TemplateFillArgs): Promise<TemplateFilled>;
  /** Save to my library: what Vimmer proposes for one scene of the open video (local rules; nothing is sent). */
  proposeSceneSave(dir: string, timelineJson: string, sceneId: string): Promise<SceneSaveView>;
  /** Saves that scene, with the user's choices, into "My scenes". */
  saveSceneToLibrary(args: SaveSceneArgs): Promise<SavedScene>;
  renameMyScene(id: string, name: string): Promise<SceneTemplateInfo>;
  /** Moves one of the user's scenes to the Trash. */
  trashMyScene(id: string): Promise<void>;
  /** Shows "My scenes" (or one scene's folder) in Finder. */
  revealMyScenes(id?: string): Promise<void>;
  /** The scene library for a timeline: the scene templates, and what a scene inserted after scene `after` takes from the video. */
  sceneLibrary(timelineJson: string, after: number | null): Promise<SceneLibrary>;
  /** A scene template filled and fitted for the timeline of project `dir`, with a free id; its files are copied into the project. */
  fillSceneTemplate(args: SceneFillArgs): Promise<FilledScene>;
  openProject(dir: string): Promise<OpenedProject>;
  /** Opens a project folder anywhere, where it is: one of the projects root, or any folder with a
   *  `timeline.json` (as `vimmer template fill` / `batch` write them), which then stays in the list.
   *  Throws with a message saying why when the folder is not a Vimmer project. */
  openProjectFolder(path: string): Promise<OpenedProject>;
  /** Saves the timeline atomically and updates the project's facts and thumbnail. */
  saveProject(dir: string, timelineJson: string, kind?: SaveKind): Promise<SavedProject>;
  /** The project's saved versions, newest first (every save leaves one; see history.rs). */
  projectHistory(dir: string): Promise<VersionInfo[]>;
  /** The timeline text of a saved version. */
  readVersion(dir: string, id: string): Promise<string>;
  renameProject(dir: string, name: string): Promise<ProjectSummary>;
  duplicateProject(dir: string): Promise<ProjectSummary>;
  /** Moves the project folder to the Trash. */
  trashProject(dir: string): Promise<void>;
  /** Makes a project from a timeline file, copying the files it names. */
  importTimeline(path: string): Promise<ImportedProject>;
  /** Writes the project's timeline to `path` and copies the files it names into `<name>-files/` next to it. */
  exportTimeline(dir: string, path: string, contents: string): Promise<ExportedTimeline>;
  /** Shows a project folder or one of its files in Finder. */
  reveal(path: string): Promise<void>;
  /** Shows the folder where every text sent to an AI is kept. */
  revealSentTexts(): Promise<void>;

  // Assets
  /** The project's media, with who uses each file in `timelineJson` (the editor's document). */
  listAssets(dir: string, timelineJson: string): Promise<AssetInfo[]>;
  importAssets(dir: string, sources: string[]): Promise<ImportedAsset[]>;
  /** The photos that come with the app (none: the library is not offered). */
  libraryPhotos(): Promise<LibraryPhoto[]>;
  /** Copies one of them into the project (as an import). */
  addLibraryPhoto(dir: string, id: string): Promise<ImportedAsset>;
  /** Brings a song of Vimmer's music into the project. */
  addLibrarySong(dir: string, id: string): Promise<ImportedAsset>;
  /** Which stock libraries have a key. */
  stockStatus(): Promise<StockStatus>;
  /** A page of stock results (cached for a day by the shell). */
  stockSearch(query: StockQuery): Promise<StockPage>;
  /** Downloads a stock item into the project (as an import) and keeps its credit. */
  stockImport(dir: string, item: StockItem): Promise<ImportedAsset>;
  /** Opens a Pexels or Pixabay page (a credit) in the user's browser. */
  stockOpen(url: string): Promise<void>;
  /** Moves one unused file to the Trash. */
  trashAsset(dir: string, path: string, timelineJson: string): Promise<void>;
  /** Moves every unused file to the Trash; resolves to their paths. */
  trashUnusedAssets(dir: string, timelineJson: string): Promise<string[]>;
  /** Renames the file of `id` (same folder) keeping its id: references by id keep working. */
  renameAsset(dir: string, id: string, name: string): Promise<ChangedAsset>;
  /** Puts the content of `source` under the id `id` (a new file of the same kind). */
  replaceAsset(dir: string, id: string, source: string): Promise<ChangedAsset>;

  // Derived media (preview proxy, preview audio, strip, waveform; docs/P1-接口约定.md section 4)
  /** The project's media.json with each file's derived state; queues what is missing. */
  mediaManifest(dir: string): Promise<MediaAsset[]>;
  /** One file's (absolute path) derived files; queues them when not ready and resolves at once. */
  mediaDerived(file: string): Promise<MediaDerived>;
  /** `media-progress` events. Resolves to a function that stops listening. */
  onMediaProgress(handler: (p: MediaProgress) => void): Promise<() => void>;

  // What the AI knows about the files (docs/P3-接口约定.md)
  /** What "分析素材" would send for `ids` and its cost with the preferred model. Sends nothing. */
  understandingEstimate(dir: string, ids: string[]): Promise<UnderstandingEstimate>;
  /** Sends the files to the model, in the background. Call only after the user confirmed. */
  understandingStart(dir: string, ids: string[]): Promise<{ job: string }>;
  understandingCancel(job: string): Promise<void>;
  onUnderstandingProgress(handler: (p: UnderstandingProgress) => void): Promise<() => void>;
  /** Local transcription (nothing leaves the machine); retries failed files. */
  transcribeAssets(dir: string, ids: string[]): Promise<void>;
  /** A file's transcript was written (or failed). */
  onTranscriptProgress(handler: (p: { dir: string; id: string }) => void): Promise<() => void>;

  // Renders
  listRenders(dir: string): Promise<RenderRecord[]>;
  /** Removes the entry; a file inside the project goes to the Trash. */
  trashRender(dir: string, id: string): Promise<RendersChanged>;
  addExistingRender(dir: string, source: string): Promise<RendersChanged>;

  // Generate from text
  /** The cost estimate. Free: no API call is made. */
  estimate(args: GenerateArgs): Promise<Estimate>;
  /** Starts the paid generation. Call only after the user confirmed the estimate. */
  startGenerate(args: GenerateArgs): Promise<void>;
  cancelGenerate(): Promise<boolean>;
  onGenerate(onProgress: (p: GenerateProgress) => void, onFinished: (f: GenerateFinished) => void): Promise<() => void>;

  // Make from… (recipes)
  listRecipes(): Promise<RecipeInfo[]>;
  /** Checks a recipe folder and adds it to the app's recipes. */
  importRecipe(path: string): Promise<RecipeInfo>;
  /** Reads the address or file (free). The result arrives through `onRecipe`. */
  recipeRead(recipe: string, input: string): Promise<{ job: string }>;
  /** What Claude costs for the chosen items and languages. Free. */
  recipeEstimate(args: RecipeMakeArgs): Promise<RecipeEstimate>;
  /** Makes the videos. Call only after the user confirmed the estimate. */
  recipeMake(args: RecipeMakeArgs): Promise<{ job: string }>;
  recipeCancel(): Promise<boolean>;
  onRecipe(handlers: { progress: (p: RecipeProgress) => void; read: (r: RecipeReadDone) => void; finished: (f: RecipeFinished) => void }): Promise<() => void>;
  /** A data file for a recipe (null: cancelled). */
  pickDataFile(extensions: string[]): Promise<string | null>;

  // Import a video (video_import.rs): a finished video becomes a project from the scene library
  /** Asks for the finished video to import (null: cancelled). */
  pickReferenceVideo(): Promise<string | null>;
  /** Starts the local analysis (free; nothing is sent). The review arrives through `onVideoImport`. */
  videoImportStart(path: string): Promise<ImportStarted>;
  /** Stops the analysis or the model call. */
  videoImportCancel(): Promise<boolean>;
  onVideoImport(handlers: { progress: (p: ImportProgress) => void; analysed: (a: ImportAnalysed) => void }): Promise<() => void>;
  /** Scenes `scenes` mapped to library scene `template` (a layout's scenes with one plan). */
  videoImportRemap(review: string, scenes: number[], template: string): Promise<ImportMapping[]>;
  /** The exact text a model mapping would send and its cost. Sends nothing. */
  videoImportModelPreview(review: string, edits: ImportSceneEdit[]): Promise<ImportModelPreview>;
  /** Sends `message` (the text the person saw) to Claude. Call only after the person said yes. */
  videoImportModelMap(review: string, edits: ImportSceneEdit[], message: string): Promise<ImportModelResult>;
  /** Makes one part of the edited scenes a project in the projects folder. */
  videoImportCreate(args: ImportCreateArgs): Promise<ImportCreated>;
  /** Forgets a review (the dialog closed). */
  videoImportClose(review: string): Promise<void>;

  // The shell: files, dialogs, drops
  /** A URL the webview can load for a file on disk (thumbnail, asset, render). */
  fileUrl(path: string, version?: number): string;
  pickTimelineFile(): Promise<string | null>;
  pickMediaFiles(): Promise<string[]>;
  /** Anything a video can be made from: pictures, clips, texts and tables. */
  pickMaterialFiles(): Promise<string[]>;
  pickVideoFile(): Promise<string | null>;
  pickTextFile(): Promise<{ name: string; text: string } | null>;
  pickFolder(): Promise<string | null>;
  /** Asks for a project folder to open (null: cancelled). */
  pickProjectFolder(): Promise<string | null>;
  confirm(message: string, okLabel: string): Promise<boolean>;
  /** Files dragged from Finder onto the window. Resolves to a function that stops listening. */
  onFilesDropped(handler: (paths: string[]) => void): Promise<() => void>;
}

/** The title of the "Open folder…" picker (the browser harness answers it with a project folder). */
export const PROJECT_FOLDER_TITLE = "Open a project folder";
/** The title of the "Import a video…" picker (the browser harness answers it with a fake video). */
export const REFERENCE_VIDEO_TITLE = "Choose a finished video to import";

const pickOne = async (name: string, extensions: string[]): Promise<string | null> => {
  const picked = await open({ multiple: false, directory: false, filters: [{ name, extensions }] });
  return typeof picked === "string" ? picked : null;
};

export const tauriApi: StudioApi = {
  settings: () => invoke("studio_settings"),
  setProjectsRoot: (root) => invoke("set_projects_root", { root }),
  listProjects: () => invoke("list_projects"),
  createProject: (name, lang, orientation) => invoke("create_project", { name, lang, orientation }),
  listTemplates: () => invoke("list_templates"),
  proposeTemplate: (dir) => invoke("propose_template", { dir }),
  saveAsTemplate: (dir, choices) => invoke("save_as_template", { args: { dir, choices } }),
  myTemplateProblems: () => invoke("my_template_problems"),
  renameMyTemplate: (id, name) => invoke("rename_my_template", { id, name }),
  trashMyTemplate: (id) => invoke("trash_my_template", { id }),
  revealMyTemplates: (id) => invoke("reveal_my_templates", { id: id ?? null }),
  createFromTemplate: (templateId, name, values, files) => invoke("create_from_template", { templateId, name, values, files: files ?? {} }),
  templateFillEstimate: (args) => invoke("template_fill_estimate", { ...args }),
  templateFill: (args) => invoke("template_fill", { ...args }),
  sceneLibrary: (timelineJson, after) => invoke("scene_library", { timelineJson, after }),
  proposeSceneSave: (dir, timelineJson, sceneId) => invoke("propose_scene_save", { dir, timelineJson, sceneId }),
  saveSceneToLibrary: (args) => invoke("save_scene_to_library", { args }),
  renameMyScene: (id, name) => invoke("rename_my_scene", { id, name }),
  trashMyScene: (id) => invoke("trash_my_scene", { id }),
  revealMyScenes: (id) => invoke("reveal_my_scenes", { id: id ?? null }),
  fillSceneTemplate: (args) => invoke("fill_scene_template", { ...args }),
  openProject: (dir) => invoke("open_project", { dir }),
  openProjectFolder: (path) => invoke("open_project_folder", { path }),
  saveProject: (dir, timelineJson, kind) => invoke("save_project", { dir, timelineJson, kind: kind ?? "manual" }),
  projectHistory: (dir) => invoke("project_history", { dir }),
  readVersion: (dir, id) => invoke("read_version", { dir, id }),
  renameProject: (dir, name) => invoke("rename_project", { dir, name }),
  duplicateProject: (dir) => invoke("duplicate_project", { dir }),
  trashProject: (dir) => invoke("trash_project", { dir }),
  importTimeline: (path) => invoke("import_timeline", { path }),
  exportTimeline: (dir, path, contents) => invoke("export_timeline", { dir, path, contents }),
  reveal: (path) => invoke("reveal_path", { path }),
  revealSentTexts: () => invoke("reveal_sent_texts"),

  listAssets: (dir, timelineJson) => invoke("list_assets", { dir, timelineJson }),
  importAssets: (dir, sources) => invoke("import_assets", { dir, sources }),
  libraryPhotos: () => invoke("photo_library"),
  addLibraryPhoto: (dir, id) => invoke("photo_library_add", { dir, id }),
  addLibrarySong: (dir, id) => invoke("music_library_add", { dir, id }),
  stockStatus: () => invoke("stock_status"),
  stockSearch: (query) => invoke("stock_search", { query }),
  stockImport: (dir, item) => invoke("stock_import", { dir, item }),
  stockOpen: (url) => invoke("stock_open", { url }),
  trashAsset: (dir, path, timelineJson) => invoke("trash_asset", { dir, path, timelineJson }),
  trashUnusedAssets: (dir, timelineJson) => invoke("trash_unused_assets", { dir, timelineJson }),
  renameAsset: (dir, id, name) => invoke("rename_asset", { dir, id, name }),
  replaceAsset: (dir, id, source) => invoke("replace_asset", { dir, id, source }),

  mediaManifest: (dir) => invoke("media_manifest", { dir }),
  mediaDerived: (file) => invoke("media_derived", { file }),
  onMediaProgress: (handler) => listen<MediaProgress>("media-progress", (e) => handler(e.payload)),

  understandingEstimate: (dir, ids) => invoke("understanding_estimate", { dir, ids }),
  understandingStart: (dir, ids) => invoke("understanding_start", { dir, ids }),
  understandingCancel: (job) => invoke("understanding_cancel", { job }),
  onUnderstandingProgress: (handler) => listen<UnderstandingProgress>("understanding-progress", (e) => handler(e.payload)),
  transcribeAssets: (dir, ids) => invoke("transcribe_assets", { dir, ids }),
  onTranscriptProgress: (handler) => listen<{ dir: string; id: string }>("transcript-progress", (e) => handler(e.payload)),

  listRenders: (dir) => invoke("list_renders", { dir }),
  trashRender: (dir, id) => invoke("trash_render", { dir, id }),
  addExistingRender: (dir, source) => invoke("add_existing_render", { dir, source }),

  estimate: (args) => invoke("generate_estimate", { args: { ...args, confirmed: false } }),
  // `confirmed` is set here and nowhere else: this is the call behind the confirm button.
  startGenerate: (args) => invoke("start_generate", { args: { ...args, confirmed: true } }),
  cancelGenerate: () => invoke("cancel_generate"),
  onGenerate: async (onProgress, onFinished) => {
    const off: UnlistenFn[] = await Promise.all([
      listen<GenerateProgress>("generate-progress", (e) => onProgress(e.payload)),
      listen<GenerateFinished>("generate-finished", (e) => onFinished(e.payload)),
    ]);
    return () => off.forEach((u) => u());
  },

  listRecipes: () => invoke("list_recipes"),
  importRecipe: (path) => invoke("import_recipe", { path }),
  recipeRead: (recipe, input) => invoke("recipe_read_start", { recipe, input }),
  recipeEstimate: (args) => invoke("recipe_estimate", { args: { ...args, confirmed: false } }),
  // `confirmed` is set here and nowhere else: this is the call behind the confirm button.
  recipeMake: (args) => invoke("recipe_make_start", { args: { ...args, confirmed: true } }),
  recipeCancel: () => invoke("recipe_cancel"),
  onRecipe: async ({ progress, read, finished }) => {
    const off: UnlistenFn[] = await Promise.all([
      listen<RecipeProgress>("recipe-progress", (e) => progress(e.payload)),
      listen<RecipeReadDone>("recipe-read", (e) => read(e.payload)),
      listen<RecipeFinished>("recipe-finished", (e) => finished(e.payload)),
    ]);
    return () => off.forEach((u) => u());
  },
  pickDataFile: (extensions) => pickOne("Data", extensions.length ? extensions : ["csv", "xlsx", "json"]),

  pickReferenceVideo: async () => {
    const picked = await open({ multiple: false, directory: false, title: REFERENCE_VIDEO_TITLE, filters: [{ name: "Video", extensions: ["mp4", "mov", "m4v", "webm", "mkv"] }] });
    return typeof picked === "string" ? picked : null;
  },
  videoImportStart: (path) => invoke("video_import_start", { path }),
  videoImportCancel: () => invoke("video_import_cancel"),
  onVideoImport: async ({ progress, analysed }) => {
    const off: UnlistenFn[] = await Promise.all([
      listen<ImportProgress>("video-import-progress", (e) => progress(e.payload)),
      listen<ImportAnalysed>("video-import-analysed", (e) => analysed(e.payload)),
    ]);
    return () => off.forEach((u) => u());
  },
  videoImportRemap: (review, scenes, template) => invoke("video_import_remap", { review, scenes, template }),
  videoImportModelPreview: (review, edits) => invoke("video_import_model_preview", { review, edits }),
  // `confirmed` is set here and nowhere else: this is the call behind the confirm button.
  videoImportModelMap: (review, edits, message) => invoke("video_import_model_map", { args: { review, edits, message, confirmed: true } }),
  videoImportCreate: (args) => invoke("video_import_create", { args }),
  videoImportClose: (review) => invoke("video_import_close", { review }),

  fileUrl: (path, version) => convertFileSrc(path) + (version ? `?v=${version}` : ""),
  pickTimelineFile: () => pickOne("Timeline JSON", ["json"]),
  pickMediaFiles: async () => {
    const picked = await open({ multiple: true, directory: false, filters: [{ name: "Media", extensions: MEDIA_EXTENSIONS }] });
    return Array.isArray(picked) ? picked : picked ? [picked] : [];
  },
  pickMaterialFiles: async () => {
    const picked = await open({ multiple: true, directory: false, filters: [{ name: "Pictures, clips, texts, tables", extensions: MATERIAL_EXTENSIONS }] });
    return Array.isArray(picked) ? picked : picked ? [picked] : [];
  },
  pickVideoFile: () => pickOne("Video", ["mp4", "mov", "m4v", "webm"]),
  pickTextFile: async () => {
    const path = await pickOne("Text", ["txt", "md"]);
    if (!path) return null;
    const text = await invoke<string>("read_project_file", { path });
    return { name: path.split(/[\\/]/).pop() ?? path, text };
  },
  pickFolder: async () => {
    const picked = await open({ multiple: false, directory: true });
    return typeof picked === "string" ? picked : null;
  },
  pickProjectFolder: async () => {
    const picked = await open({ multiple: false, directory: true, title: PROJECT_FOLDER_TITLE });
    return typeof picked === "string" ? picked : null;
  },
  confirm: (message, okLabel) => ask(message, { title: "Vimmer Studio", kind: "warning", okLabel, cancelLabel: "Cancel" }),
  onFilesDropped: (handler) =>
    getCurrentWebview().onDragDropEvent((event) => {
      if (event.payload.type === "drop" && event.payload.paths.length > 0) handler(event.payload.paths);
    }),
};

/** The API the screens use. The desktop shell by default; a test or the browser harness swaps it. */
export const StudioApiContext = createContext<StudioApi>(tauriApi);
export const useStudioApi = (): StudioApi => useContext(StudioApiContext);

/** An error from a command, as text for the screen. */
export const errorText = (e: unknown): string => (e instanceof Error ? e.message : String(e));
