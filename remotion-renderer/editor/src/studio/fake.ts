// The Studio API served from memory, for the browser (no desktop shell): the dev harness in
// ./dev.tsx and screenshots. Nothing is read from or written to disk, and "generate" calls no
// API: it plays canned progress and makes a demo project. File "paths" are URLs the dev server
// serves from remotion-renderer/public.
import type { EndpointReport } from "../endpoint";
import type { StudioApi } from "./api";
import { kindOfFile } from "./format";
import { msToFrames } from "../../../src/layout";
import { TAIL_MS } from "../narration";
import { MAX_DURATION_MS } from "../limits";
import { assetIdOf, forEachMediaRef, toIds, toPaths } from "../mediaRefs";
import type {
  AssetInfo,
  Estimate,
  GenerateArgs,
  GenerateFinished,
  GenerateProgress,
  Lang,
  RecipeCost,
  RecipeEstimate,
  RecipeFinished,
  RecipeInfo,
  RecipeMakeArgs,
  RecipeProgress,
  RecipeRead,
  RecipeReadDone,
  MediaAsset,
  MediaDerived,
  MediaProgress,
  ProjectSummary,
  RenderRecord,
  UnderstandingEstimate,
  UnderstandingProgress, LibraryPhoto, StockItem, StockPage, StockQuery } from "./types";
import beforeAfterMeta from "../../../../templates/before-after/template.json";
import beforeAfterTimeline from "../../../../templates/before-after/timeline.json";
import byTheNumbersMeta from "../../../../templates/by-the-numbers/template.json";
import byTheNumbersTimeline from "../../../../templates/by-the-numbers/timeline.json";
import eventInviteMeta from "../../../../templates/event-invite/template.json";
import eventInviteTimeline from "../../../../templates/event-invite/timeline.json";
import fieldReportMeta from "../../../../templates/field-report/template.json";
import fieldReportTimeline from "../../../../templates/field-report/timeline.json";
import photoStoryMeta from "../../../../templates/photo-story/template.json";
import photoStoryTimeline from "../../../../templates/photo-story/timeline.json";
import productIntroMeta from "../../../../templates/product-intro/template.json";
import productIntroTimeline from "../../../../templates/product-intro/timeline.json";
import profileMeta from "../../../../templates/profile/template.json";
import profileTimeline from "../../../../templates/profile/timeline.json";
import testimonialsMeta from "../../../../templates/testimonials/template.json";
import testimonialsTimeline from "../../../../templates/testimonials/timeline.json";
import tipsListMeta from "../../../../templates/tips-list/template.json";
import tipsListTimeline from "../../../../templates/tips-list/timeline.json";
import talkingHeadMeta from "../../../../templates/talking-head/template.json";
import talkingHeadTimeline from "../../../../templates/talking-head/timeline.json";
import footageMontageMeta from "../../../../templates/footage-montage/template.json";
import footageMontageTimeline from "../../../../templates/footage-montage/timeline.json";
import propertyListingMeta from "../../../../templates/property-listing/template.json";
import propertyListingTimeline from "../../../../templates/property-listing/timeline.json";
import productShowcaseMeta from "../../../../templates/product-showcase/template.json";
import productShowcaseTimeline from "../../../../templates/product-showcase/timeline.json";
import type { SaveKind, TemplateGroup, TemplateInfo, TemplateSlot, TemplateValues, VersionInfo } from "./types";
import { fileName } from "./templateForm";
import { fakeFillScene, fakeMine, fakeSceneLibrary } from "./fakeScenes";
import { fakeProposeScene, fakeSaveScene } from "./fakeSaveScene";
import { createFakeVideoImport } from "./fakeImport";
import { fakeBuild, fakePropose } from "./fakeSaveTemplate";

type ShippedMeta = {
  id: string;
  name: string;
  description: string;
  orientation: string;
  duration_s: number;
  summary?: string;
  good_for?: string[];
  slots: unknown[];
  groups?: TemplateGroup[];
};

/** The mock's `template_groups::prune_timeline`: objects whose `$item` is beyond its group's
 *  count left out, every `$by_count` replaced by its entry. */
const pruneForCounts = (v: unknown, counts: Record<string, number>): unknown => {
  const kept = (x: unknown) => {
    const at = x && typeof x === "object" && !Array.isArray(x) ? (x as Record<string, unknown>)["$item"] : undefined;
    if (typeof at !== "string") return true;
    const [g, k] = at.split(".");
    return counts[g] === undefined || Number(k) <= counts[g];
  };
  if (Array.isArray(v)) return v.filter(kept).map((x) => pruneForCounts(x, counts));
  if (v && typeof v === "object") {
    const o = v as Record<string, unknown>;
    const by = o["$by_count"];
    if (typeof by === "string" && counts[by] !== undefined) return pruneForCounts(o[String(counts[by])], counts);
    return Object.fromEntries(Object.entries(o).filter(([k]) => k !== "$item").map(([k, x]) => [k, pruneForCounts(x, counts)]));
  }
  return v;
};

const leastCounts = (groups: TemplateGroup[] | undefined): Record<string, number> => Object.fromEntries((groups ?? []).map((g) => [g.id, g.min ?? 1]));

/** A shipped template as the shell lists it (`templates.rs` `view`). Its picture and preview are
 *  served by Vite from the templates folder (`fileUrl` is the identity here). */
const shipped = (meta: ShippedMeta, timeline: { scenes: unknown[] }, thumb: URL, preview: URL): { info: TemplateInfo; timeline: unknown } => ({
  info: {
    id: meta.id,
    name: meta.name,
    description: meta.description,
    orientation: meta.orientation as TemplateInfo["orientation"],
    durationS: meta.duration_s,
    summary: meta.summary,
    goodFor: meta.good_for,
    scenes: timeline.scenes.length,
    groups: meta.groups,
    minScenes: (pruneForCounts(timeline, leastCounts(meta.groups)) as { scenes: unknown[] }).scenes.length,
    slots: meta.slots as TemplateSlot[],
    thumb: thumb.href,
    preview: preview.href,
  },
  timeline,
});

/** Every template in `templates/`, by name (as the shell sorts them). A test checks none is missing. */
export const fakeTemplates = [
  shipped(beforeAfterMeta, beforeAfterTimeline, new URL("../../../../templates/before-after/thumb.jpg", import.meta.url), new URL("../../../../templates/before-after/preview.mp4", import.meta.url)),
  shipped(byTheNumbersMeta, byTheNumbersTimeline, new URL("../../../../templates/by-the-numbers/thumb.jpg", import.meta.url), new URL("../../../../templates/by-the-numbers/preview.mp4", import.meta.url)),
  shipped(eventInviteMeta, eventInviteTimeline, new URL("../../../../templates/event-invite/thumb.jpg", import.meta.url), new URL("../../../../templates/event-invite/preview.mp4", import.meta.url)),
  shipped(fieldReportMeta, fieldReportTimeline, new URL("../../../../templates/field-report/thumb.jpg", import.meta.url), new URL("../../../../templates/field-report/preview.mp4", import.meta.url)),
  shipped(photoStoryMeta, photoStoryTimeline, new URL("../../../../templates/photo-story/thumb.jpg", import.meta.url), new URL("../../../../templates/photo-story/preview.mp4", import.meta.url)),
  shipped(productIntroMeta, productIntroTimeline, new URL("../../../../templates/product-intro/thumb.jpg", import.meta.url), new URL("../../../../templates/product-intro/preview.mp4", import.meta.url)),
  shipped(profileMeta, profileTimeline, new URL("../../../../templates/profile/thumb.jpg", import.meta.url), new URL("../../../../templates/profile/preview.mp4", import.meta.url)),
  shipped(testimonialsMeta, testimonialsTimeline, new URL("../../../../templates/testimonials/thumb.jpg", import.meta.url), new URL("../../../../templates/testimonials/preview.mp4", import.meta.url)),
  shipped(tipsListMeta, tipsListTimeline, new URL("../../../../templates/tips-list/thumb.jpg", import.meta.url), new URL("../../../../templates/tips-list/preview.mp4", import.meta.url)),
  shipped(talkingHeadMeta, talkingHeadTimeline, new URL("../../../../templates/talking-head/thumb.jpg", import.meta.url), new URL("../../../../templates/talking-head/preview.mp4", import.meta.url)),
  shipped(footageMontageMeta, footageMontageTimeline, new URL("../../../../templates/footage-montage/thumb.jpg", import.meta.url), new URL("../../../../templates/footage-montage/preview.mp4", import.meta.url)),
  shipped(propertyListingMeta, propertyListingTimeline, new URL("../../../../templates/property-listing/thumb.jpg", import.meta.url), new URL("../../../../templates/property-listing/preview.mp4", import.meta.url)),
  shipped(productShowcaseMeta, productShowcaseTimeline, new URL("../../../../templates/product-showcase/thumb.jpg", import.meta.url), new URL("../../../../templates/product-showcase/preview.mp4", import.meta.url)),
].sort((a, b) => a.info.name.localeCompare(b.info.name));

/** What the shell's `Template::fill` does, enough for the mock: each placeholder gets its value,
 *  else its example; a group uses the count the form sent (else all its items). */
const fillTemplate = (timeline: unknown, slots: TemplateSlot[], values: TemplateValues, groups: TemplateGroup[] = []): string => {
  const counts = Object.fromEntries(groups.map((g) => [g.id, typeof values[g.id] === "number" ? (values[g.id] as number) : (g.sample ?? g.items.length)]));
  const valueOf = (id: string): string | number => {
    if (id.startsWith("count.")) return counts[id.slice(6)] ?? 0;
    const slot = slots.find((s) => s.id === id);
    const given = values[id];
    const blank = given === undefined || (typeof given === "string" && given.trim() === "");
    const example = slot ? String(slot.example).replace(/\{\{\s*count\.(\w+)\s*\}\}/g, (_m, g: string) => String(counts[g] ?? 0)) : "";
    return blank && slot ? (typeof slot.example === "number" ? slot.example : example) : given ?? "";
  };
  const walk = (v: unknown): unknown => {
    if (typeof v === "string") {
      const whole = /^\s*\{\{\s*([\w.]+)\s*\}\}\s*$/.exec(v);
      if (whole) return valueOf(whole[1]);
      return v.replace(/\{\{\s*([\w.]+)\s*\}\}/g, (_m, id: string) => String(valueOf(id)));
    }
    if (Array.isArray(v)) return v.map(walk);
    if (v && typeof v === "object") return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, walk(x)]));
    return v;
  };
  return JSON.stringify(walk(pruneForCounts(timeline, counts)), null, 2) + "\n";
};

type FakeProject = {
  summary: ProjectSummary;
  timelineJson: string;
  /** Saved versions, newest first (as history.rs keeps them). */
  versions?: (VersionInfo & { text: string })[];
  assets: AssetInfo[];
  renders: RenderRecord[];
};

let versionCount = 0;
/** What history.rs does on a save, enough for the mock: a version per save, unchanged text skipped, automatic ones merged within 2 minutes. */
const recordVersion = (p: FakeProject, text: string, kind: SaveKind): void => {
  const versions = (p.versions ??= []);
  if (versions[0]?.text === text) return;
  const now = Date.now();
  if (kind === "auto" && versions[0]?.kind === "auto" && now - versions[0].savedMs < 120_000) versions.shift();
  let scenes: number | null = null;
  try {
    scenes = (JSON.parse(text) as { scenes?: unknown[] }).scenes?.length ?? null;
  } catch {
    /* not JSON: no facts */
  }
  versions.unshift({ id: `${now}-${++versionCount}-${kind}`, savedMs: now, kind, bytes: text.length, scenes, durationMs: durationOf(text) || null, text });
};

const ROOT = "/Users/you/Documents/Vimmer";
/** A folder outside the projects root as `vimmer template batch` writes it (timeline.json and its
 *  pictures, no project.json): what the fake "Open folder…" picker answers. Its pictures are the
 *  dev server's own, so the preview shows them. */
export const FAKE_CLI_FOLDER = "/Users/you/vimmer-out/videos/silk-dryer";
const CLI_PICTURES = ["assets/sample.jpeg", "assets/design.png", "assets/sample.png"];
const HOUR = 3_600_000;

const timelineWith = (name: string, images: string[], portrait = false): string =>
  JSON.stringify(
    {
      fps: 30,
      resolution: portrait ? { width: 1080, height: 1920 } : { width: 1920, height: 1080 },
      scenes: (images.length ? images : [null]).map((image, i) => ({
        id: `scene-${i + 1}`,
        duration_ms: 4000,
        text: i === 0 ? name : `Scene ${i + 1}`,
        highlights: [],
        image,
        motion: i % 2 ? "zoom_in" : "static",
        audio: null,
      })),
      subtitles: [],
    },
    null,
    2,
  ) + "\n";

/** A stable fake id for a file first seen at `path` (it keeps it when renamed, as media.json does). */
const fakeId = (path: string): string =>
  `m_${(Math.abs([...path].reduce((h, c) => (h * 31 + c.charCodeAt(0)) | 0, 7)) >>> 0).toString(16).padStart(8, "0").slice(0, 8)}`;

/** The mock's stock library: the listing template's placeholder pictures, by sample authors. */
const STOCK_PICTURES = [1, 2, 3, 4, 5, 6].map((n) => new URL(`../../../../templates/property-listing/assets/photo-${n}.jpg`, import.meta.url).href);
/** The mock's built-in photos: the same placeholders, under made-up names. */
const LIBRARY_PHOTOS: LibraryPhoto[] = ([
  ["study", "Open books", "books reading study 书 学习 本 勉強"],
  ["study", "Writing by hand", "writing pen paper 写字 笔记 書く ノート"],
  ["tech", "Holding a phone", "smartphone hand app 手机 スマホ"],
  ["work", "Team around a table", "team meeting 团队 会议 チーム 会議"],
  ["japan", "Cherry trees in bloom", "cherry blossom spring 日本 樱花 桜 春"],
  ["background", "Wooden boards", "wood texture 木板 背景 木目"],
] as const).map(([category, title, words], i) => ({ id: `photo-00${i + 1}`, category, title, words: words.split(" "), width: 2560, height: 1707, thumb: STOCK_PICTURES[i] }));
const fakeStock = (q: StockQuery): StockPage => {
  const words = q.text.trim();
  if (!words) throw new Error("Type what to look for.");
  if (q.kind === "video") return { items: [], total: 0, more: false };
  const items: StockItem[] = STOCK_PICTURES.map((url, i) => ({
    provider: q.provider,
    kind: "image",
    id: `${q.page}${i + 1}${words.length}`,
    width: 1600,
    height: 1200,
    thumb: url,
    download: url,
    downloadWidth: 1600,
    downloadHeight: 1200,
    ext: "jpg",
    author: ["Aiko Sample", "Ben Sample", "Chen Sample"][i % 3],
    authorUrl: q.provider === "pexels" ? "https://www.pexels.com/@sample" : "https://pixabay.com/users/sample-1/",
    pageUrl: q.provider === "pexels" ? "https://www.pexels.com/photo/sample/" : "https://pixabay.com/photos/sample/",
    alt: `${words} ${i + 1}`,
  }));
  return { items, total: 18, more: q.page < 3 };
};

const asset = (path: string, bytes: number, extra: Partial<AssetInfo> = {}): AssetInfo => ({
  path,
  id: fakeId(path),
  name: path.split("/").pop()!,
  kind: kindOfFile(path) ?? "image",
  bytes,
  modifiedMs: Date.now() - 2 * HOUR,
  width: null,
  height: null,
  durationMs: null,
  usedBy: [],
  // The dev server serves the renderer's public folder at "/".
  file: `/${path}`,
  understandingState: "none",
  // Sound files and clips with sound have a local transcript (the fakes: no speech).
  transcriptState: /\.(m4a|mp3|wav)$/.test(path) ? "done" : "none",
  transcript: /\.(m4a|mp3|wav)$/.test(path) ? { version: 1, key: `fake-${path}`, language: null, text: "", segments: [] } : null,
  ...extra,
});

/** Who uses the file at `path` (named by path or by its id `id`), as the shell's `usage`. */
const usedBy = (timelineJson: string, path: string, id?: string | null): string[] => {
  try {
    const users: string[] = [];
    forEachMediaRef(JSON.parse(timelineJson), (ref, site) => {
      const hit = ref === path || (id != null && assetIdOf(ref) === id);
      if (hit && !users.includes(site.user)) users.push(site.user);
    });
    return users;
  } catch {
    return [];
  }
};

const durationOf = (timelineJson: string): number => {
  try {
    return (JSON.parse(timelineJson) as { scenes: { duration_ms: number }[] }).scenes.reduce((n, s) => n + s.duration_ms, 0);
  } catch {
    return 0;
  }
};

const seed = (now: number): FakeProject[] => {
  const make = (
    name: string,
    ageHours: number,
    opts: { images?: string[]; thumb?: string | null; origin?: ProjectSummary["origin"]; lang?: ProjectSummary["lang"]; portrait?: boolean; renders?: number },
  ): FakeProject => {
    const timelineJson = timelineWith(name, opts.images ?? [], opts.portrait);
    const renders: RenderRecord[] = Array.from({ length: opts.renders ?? 0 }, (_, i) => ({
      id: `r${i + 1}`,
      file: `renders/2026111${i + 2}-10300${i}.mp4`,
      finishedMs: now - (ageHours + (opts.renders! - i) * 5) * HOUR,
      bytes: 3_400_000 + i * 900_000,
      durationMs: durationOf(timelineJson),
      options: { tts: i ? "kokoro" : "say", autoSubtitles: "on", wordSubtitles: true },
      imported: false,
      path: "/assets/clips/counter-6s.mp4",
      missing: false,
    }));
    return {
      summary: {
        dir: `${ROOT}/${name}`,
        name,
        createdMs: now - (ageHours + 40) * HOUR,
        updatedMs: now - ageHours * HOUR,
        lang: opts.lang ?? null,
        orientation: opts.portrait ? "portrait" : "landscape",
        durationMs: durationOf(timelineJson),
        origin: opts.origin ?? "blank",
        renders: renders.length,
        thumb: opts.thumb ?? null,
        thumbVersion: 1,
      },
      timelineJson,
      assets: [],
      renders,
    };
  };
  const coffee = make("How coffee is made", 0.2, {
    images: ["assets/sample.jpeg", "assets/design.png", "assets/sample.png"],
    thumb: "/assets/sample.jpeg",
    origin: "generated",
    lang: "en",
    renders: 2,
  });
  coffee.assets = [
    asset("assets/sample.jpeg", 184_000, { width: 1600, height: 900 }),
    asset("assets/design.png", 412_000, { width: 1920, height: 1080 }),
    asset("assets/sample.png", 96_000, { width: 1280, height: 720 }),
    asset("assets/clips/counter-6s.mp4", 1_250_000, { width: 1280, height: 720, durationMs: 6000 }),
    asset("assets/pad-loop.m4a", 310_000, { durationMs: 16_000 }),
    asset("assets/icons/star.svg", 640),
    asset("assets/quizbuks-taker-cover-center.png", 228_000, { width: 1200, height: 630 }),
  ];
  return [
    coffee,
    make("西安钟楼", 5, { images: ["assets/design.png"], thumb: "/assets/design.png", origin: "generated", lang: "zh", renders: 1 }),
    make("桜の季節", 30, { origin: "generated", lang: "ja", portrait: true }),
    make("Product launch teaser", 75, { images: ["assets/sample.png"], thumb: "/assets/sample.png", origin: "imported" }),
    make("Untitled", 200, {}),
  ];
};

const SAMPLE_TEXT = `Why the sea is salty

Rain slowly dissolves minerals out of rock. Rivers carry them to the sea.
When seawater evaporates, the salt stays behind, so over millions of years the sea became salty.`;

export type FakeOptions = {
  /** Start with no projects (the empty Home screen). */
  empty?: boolean;
  /** What the "Open folder…" picker answers (default: [`FAKE_CLI_FOLDER`]). */
  projectFolder?: string;
  /** Make "generate" fail with this message instead of finishing. */
  generateError?: string;
  /** Make reading a recipe's source fail with this message. */
  recipeReadError?: string;
  /** Milliseconds between the fake generation's steps. */
  stepMs?: number;
  /**
   * Derived media: file names whose preview proxy is made on first ask (pending, progress events,
   * then ready after `mediaMs`), and file names whose processing fails. Every other video is ready
   * at once, its "proxy" being the file itself.
   */
  mediaPending?: string[];
  mediaFail?: string[];
  mediaMs?: number;
  /** P3: the model of 偏好设置 (read at each estimate); missing: Haiku. */
  understandingModel?: () => string | null | undefined;
  /** P3: no ANTHROPIC_API_KEY (the analyze dialog explains, nothing starts). */
  noApiKey?: boolean;
  /** P3: the endpoint report the analyze confirmation shows (default: Anthropic's own); a
   * function is asked at each estimate (it follows the 接口地址 preference). */
  endpoint?: EndpointReport | (() => EndpointReport);
  /** P3: milliseconds one fake description takes. */
  describeMs?: number;
  /** "My templates" has a folder that is not a usable template (the gallery names it). */
  brokenTemplate?: boolean;
  /** "My scenes" has a folder that is not a scene (the picker reports it). */
  brokenScene?: boolean;
  /** Import a video: milliseconds per stage of the pretend analysis. */
  importStageMs?: number;
};

// ---- P3: canned descriptions and transcripts (docs/P3-接口约定.md) ----

const CANNED: Record<string, { summary: string; tags: string[]; shots?: { startMs: number; endMs: number; text: string }[]; notes?: string }> = {
  "sample.jpeg": { summary: "A city street at dusk, tall buildings in the distance, street lamps just coming on.", tags: ["city", "dusk", "street", "wide shot"] },
  "design.png": { summary: "A product interface mockup on a dark background, with a data card in the middle.", tags: ["interface", "mockup", "product", "dark"] },
  "sample.png": { summary: "An illustration on a light background of a person sitting at a desk.", tags: ["illustration", "person", "desk", "indoor"] },
  "quizbuks-taker-cover-center.png": { summary: "The cover image of a quiz app, with a centered title surrounded by colorful geometric shapes.", tags: ["cover", "app", "title", "colorful"] },
  "counter-6s.mp4": {
    summary: "A counter that keeps increasing on a color test pattern; the picture never changes.",
    tags: ["test pattern", "counter", "color bars", "static camera"],
    shots: [{ startMs: 0, endMs: 6000, text: "Test pattern and counter, fixed frame" }],
  },
};

const fakeFrames = (durationMs: number) => Math.min(12, 6 + Math.floor(Math.max(0, durationMs - 30_000) / 30_000));
const fakePrices: Record<string, [number, number]> = {
  "claude-haiku-5-5": [0.1, 0.5],
  "claude-sonnet-5-5": [2, 10],
  "claude-opus-5-5": [4, 20],
};

// The dev server's test clips (public/assets/clips/README.md): length, size, sound.
const CLIP_FACTS: Record<string, { durationMs: number; width: number; height: number; hasAudio: boolean }> = {
  "counter-6s.mp4": { durationMs: 6000, width: 640, height: 360, hasAudio: false },
  "gradients-2s.mp4": { durationMs: 2000, width: 480, height: 270, hasAudio: false },
  "life-tone-4s.mp4": { durationMs: 4000, width: 320, height: 180, hasAudio: true },
  "pip-cellauto-2s.webm": { durationMs: 2000, width: 480, height: 270, hasAudio: false },
};

/** The filmstrip geometry of the import pipeline (media_cache.rs strip_geometry). */
export const fakeStripGeometry = (durationMs: number, width: number, height: number) => {
  const intervalMs = Math.max(1000, Math.ceil(durationMs / 120));
  const tiles = Math.min(120, Math.max(1, Math.ceil(durationMs / intervalMs)));
  const aspect = width > 0 && height > 0 ? width / height : 16 / 9;
  return { tiles, tileWidth: Math.min(Math.max(1, Math.round(90 * aspect)), Math.floor(65000 / tiles)), tileHeight: 90, intervalMs };
};

export const createFakeApi = (options: FakeOptions = {}): StudioApi => {
  let projects = options.empty ? [] : seed(Date.now());
  // "My templates": the user's own templates (Save as template), after the shipped ones.
  let mine: { info: TemplateInfo; timeline: unknown }[] = [];
  const allTemplates = () => [...fakeTemplates, ...mine];
  let root = ROOT;
  let recent: string[] = projects.slice(0, 3).map((p) => p.summary.dir);
  const mediaListeners = new Set<(p: MediaProgress) => void>();
  // Derived state by file, once asked (pending files turn ready on a timer).
  const mediaState = new Map<string, MediaDerived>();
  const mediaPending = new Set(options.mediaPending ?? ["life-tone-4s.mp4"]);
  const mediaFail = new Set(options.mediaFail ?? []);
  const mediaMs = options.mediaMs ?? 4000;
  const generateListeners = new Set<{ progress: (p: GenerateProgress) => void; finished: (f: GenerateFinished) => void }>();
  let running: { cancelled: boolean } | null = null;
  type RecipeHandlers = Parameters<StudioApi["onRecipe"]>[0];
  const recipeListeners = new Set<RecipeHandlers>();
  let recipeRun: { cancelled: boolean } | null = null;
  const recipeReads = new Map<string, { recipe: RecipeInfo; read: RecipeRead }>();
  const fakeRecipes: RecipeInfo[] = [
    {
      id: "product-page", name: "Product page video", description: "A landscape product video from a product page, using only what the page and the shop's data say.",
      button: "From a product page", kind: "url", prompt: "Paste the product page's address", placeholder: "https://shop.example.com/products/…", formats: [], pickRows: false,
      standard: "source", offer: ["zh", "ja", "en"], claude: true, seePictures: true, model: "claude-sonnet-5-5", imported: false, problems: [],
    },
    {
      id: "student-sample", name: "学生介绍视频（示例）", description: "A short portrait of one student from the class list: their photo, three moments of their school years, and their motto.",
      button: "从学生名单生成", kind: "table", prompt: "选择从学生管理系统导出的名单（CSV 或 Excel）", placeholder: "", formats: ["csv", "xlsx"], pickRows: true,
      standard: "zh", offer: ["en", "ja"], claude: false, seePictures: false, model: "claude-sonnet-5-5", imported: true, problems: [],
    },
  ];
  const recipeCost = (calls: number, usd: number): RecipeCost => ({ usd, calls, inputTokens: calls * 14_000, outputTokens: calls * 2_000 });
  const recipeEstimate = (args: RecipeMakeArgs): RecipeEstimate => {
    const r = recipeReads.get(args.read);
    if (!r) throw new Error("Read the source again: this read is no longer here.");
    const items = args.items ?? r.read.items.map((i) => i.index);
    if (items.length === 0) throw new Error("Choose at least one item.");
    const others = args.also.filter((l, i, all) => l !== args.language && all.indexOf(l) === i).length;
    const scale = args.model === "claude-opus-5-5" ? 1.7 : 1;
    const standard = r.recipe.claude ? recipeCost(5 * items.length, (args.pictures === false ? 0.19 : 0.254) * scale * items.length) : recipeCost(0, 0);
    const translations = recipeCost(3 * others * items.length, 0.117 * others * scale * items.length);
    return { videos: items.length, standard, translations, total: recipeCost(standard.calls + translations.calls, standard.usd + translations.usd), model: args.model ?? r.recipe.model };
  };
  const stepMs = options.stepMs ?? 900;
  const understandingListeners = new Set<(p: UnderstandingProgress) => void>();
  const transcriptListeners = new Set<(p: { dir: string; id: string }) => void>();
  const describeJobs = new Map<string, { cancelled: boolean }>();
  let describeSeq = 0;

  const find = (dir: string): FakeProject => {
    const p = projects.find((x) => x.summary.dir === dir);
    if (!p) throw new Error(`${dir} is not a project in ${root}`);
    return p;
  };
  const freeName = (name: string): string => {
    const taken = new Set(projects.map((p) => p.summary.name));
    if (!taken.has(name)) return name;
    for (let n = 2; ; n += 1) if (!taken.has(`${name} ${n}`)) return `${name} ${n}`;
  };
  const add = (name: string, timelineJson: string, extra: Partial<ProjectSummary> = {}): FakeProject => {
    const finalName = freeName(name.trim() || "Untitled");
    const now = Date.now();
    const p: FakeProject = {
      summary: {
        dir: `${root}/${finalName}`,
        name: finalName,
        createdMs: now,
        updatedMs: now,
        lang: null,
        orientation: "landscape",
        durationMs: durationOf(timelineJson),
        origin: "blank",
        renders: 0,
        thumb: null,
        thumbVersion: 0,
        ...extra,
      },
      timelineJson,
      assets: [],
      renders: [],
    };
    projects = [p, ...projects];
    return p;
  };
  const understandingModel = () => options.understandingModel?.() || "claude-haiku-5-5";
  /** The Rust estimate's rules (understand.rs), with the fake's facts. */
  const understandingEstimate = (dir: string, ids: string[]): UnderstandingEstimate => {
    const p = find(dir);
    const model = understandingModel();
    const [pIn, pOut] = fakePrices[model] ?? fakePrices["claude-haiku-5-5"];
    const items: UnderstandingEstimate["items"] = [];
    const skipped: UnderstandingEstimate["skipped"] = [];
    let total = 0;
    for (const id of ids) {
      const a = p.assets.find((x) => x.id === id);
      if (!a) {
        skipped.push({ id, reason: "This file is not in the media list" });
        continue;
      }
      const facts = CLIP_FACTS[baseName(a.path)];
      const durationMs = facts?.durationMs ?? a.durationMs ?? 0;
      let images = 0;
      let edge = 0;
      if (a.kind === "video") [images, edge] = [fakeFrames(durationMs), 768];
      else if (a.kind === "image") [images, edge] = [1, 1024];
      else if (a.kind === "audio") {
        if (!a.transcript?.text) {
          skipped.push({ id, reason: a.transcript ? "No speech; audio is analyzed from its transcript only" : "No on-device transcript yet (audio is analyzed from its transcript only)" });
          continue;
        }
      } else {
        skipped.push({ id, reason: a.kind === "icon" ? "SVG icons are not analyzed" : "Fonts are not analyzed" });
        continue;
      }
      const w = facts?.width ?? a.width ?? 1280;
      const h = facts?.height ?? a.height ?? 720;
      const scale = Math.min(1, edge / Math.max(w, h, 1));
      const perImage = Math.ceil((Math.round(w * scale) * Math.round(h * scale)) / 750);
      const inputTokens = 1100 + 80 + images * (perImage + 12) + (a.transcript?.text.length ?? 0);
      total += ((inputTokens + 275) * pIn + (a.kind === "video" ? 900 : 500) * pOut) / 1e6;
      items.push({ id, images, inputTokens, transcript: !!a.transcript?.text });
    }
    return {
      model, items, totalUsd: Math.round(total * 1e6) / 1e6, skipped,
      problem: options.noApiKey ? "ANTHROPIC_API_KEY was not found. Set ANTHROPIC_API_KEY in ~/.zshrc (export ANTHROPIC_API_KEY=...), then try again." : null,
      ...(options.endpoint ? { endpoint: typeof options.endpoint === "function" ? options.endpoint() : options.endpoint } : {}),
    };
  };
  const setAsset = (p: FakeProject, id: string, change: Partial<AssetInfo>) => {
    p.assets = p.assets.map((a) => (a.id === id ? { ...a, ...change } : a));
  };
  const withUsage = (p: FakeProject, timelineJson: string): AssetInfo[] =>
    p.assets.map((a) => ({ ...a, usedBy: usedBy(timelineJson, a.path, a.id) }));
  const sorted = (): ProjectSummary[] => [...projects].sort((a, b) => b.summary.updatedMs - a.summary.updatedMs).map((p) => p.summary);
  const wait = (ms: number) => new Promise<void>((resolve) => window.setTimeout(resolve, ms));

  const baseName = (file: string) => file.split("/").pop() ?? file;
  const keyOf = (file: string) => `fake-${baseName(file)}`;
  const derivedOf = (file: string): MediaDerived => {
    const known = mediaState.get(file);
    if (known) return known;
    const name = baseName(file);
    const kind = kindOfFile(name);
    const none: MediaDerived = { state: "none", error: null, proxy: null, audio: null, strip: null, wave: null };
    // The filmstrip and peaks of the test media, made by scripts/make-fake-derived-media.mjs into
    // public/generated/media/fake-<name>/ (served by the dev server; missing: the timeline shows
    // plain blocks, as with a strip that failed).
    const cache = `${file.replace(/\/assets\/.*$/, "")}/generated/media/${keyOf(file)}`;
    if (kind === "audio") {
      const sound: MediaDerived = { ...none, state: "ready", wave: `${cache}/wave.json` };
      mediaState.set(file, sound);
      return sound;
    }
    if (kind !== "video") {
      mediaState.set(file, none);
      return none;
    }
    const facts = CLIP_FACTS[name];
    const ready: MediaDerived = {
      ...none,
      state: "ready",
      proxy: file,
      audio: facts?.hasAudio ? file : null,
      strip: facts ? { file: `${cache}/strip.jpg`, ...fakeStripGeometry(facts.durationMs, facts.width, facts.height) } : null,
      wave: facts?.hasAudio ? `${cache}/wave.json` : null,
    };
    const say = (state: MediaProgress["state"], progress: number, error: string | null = null) =>
      mediaListeners.forEach((l) => l({ key: keyOf(file), file, state, progress, error }));
    if (mediaFail.has(name)) {
      const failed: MediaDerived = { ...none, state: "failed", error: "ffmpeg exited with status 1: Invalid data found when processing input" };
      mediaState.set(file, { ...none, state: "pending" });
      window.setTimeout(() => {
        mediaState.set(file, failed);
        say("failed", 0, failed.error);
      }, mediaMs / 2);
      return { ...none, state: "pending" };
    }
    if (mediaPending.has(name)) {
      const pending: MediaDerived = { ...none, state: "pending" };
      mediaState.set(file, pending);
      const steps = 4;
      for (let i = 1; i <= steps; i += 1) {
        window.setTimeout(() => {
          if (i < steps) return say("pending", i / steps);
          mediaState.set(file, ready);
          say("ready", 1);
        }, (mediaMs * i) / steps);
      }
      return pending;
    }
    mediaState.set(file, ready);
    return ready;
  };

  const estimate = (args: GenerateArgs): Estimate => {
    if (!args.text.trim()) throw new Error("The text is empty.");
    const [pIn, pOut] = args.model === "claude-opus-5-5" ? [4, 20] : [2, 10];
    const wide = Array.from(args.text).filter((c) => c.charCodeAt(0) > 127 && c.trim()).length;
    const words = args.text.split(/\s+/).filter((w) => w && /^[\x00-\x7f]+$/.test(w)).length;
    const scenes = Math.min(60, Math.max(3, Math.ceil(args.targetSeconds ? args.targetSeconds / 6 : wide / 45 + words / 30)));
    const input = 2600 + wide + (args.text.length - wide) / 4;
    const output = 250 + 170 * scenes;
    const call = (n: number) => ((input + n * (output + 300)) * pIn + output * pOut) / 1e6;
    const storyboard = { typical: call(0), worst: call(0) + call(1) + call(2) };
    const perScene = (1700 * pIn + 3500 * pOut) / 1e6;
    const style = (1200 * pIn + 1000 * pOut) / 1e6;
    const retry = (5900 * pIn + 3500 * pOut) / 1e6;
    const illustrate = args.illustrate ? { typical: style + scenes * perScene, worst: style + scenes * (perScene + retry) } : null;
    return {
      model: args.model,
      inputTokens: Math.round(input),
      outputTokens: Math.round(output),
      scenes,
      storyboard,
      illustrate,
      total: { typical: storyboard.typical + (illustrate?.typical ?? 0), worst: storyboard.worst + (illustrate?.worst ?? 0) },
      problem: null,
    };
  };

  const videoImport = createFakeVideoImport({
    stageMs: options.importStageMs,
    noApiKey: options.noApiKey,
    makeProject: (name, orientation, _durationMs, timeline) => add(name, JSON.stringify(timeline, null, 2), { orientation, origin: "generated" }).summary,
  });
  fakeMine.setProblems(options.brokenScene ? [{ folder: "from-a-friend", why: "It has no scene-template.json, so it is not a scene folder." }] : []);
  const api: StudioApi = {
    ...videoImport,
    settings: async () => ({
      root,
      defaultRoot: ROOT,
      isDefault: root === ROOT,
      recent: recent.flatMap((dir) => projects.filter((p) => p.summary.dir === dir).map((p) => p.summary)),
    }),
    setProjectsRoot: async (next) => {
      root = next;
      projects = [];
      recent = [];
      return { root, defaultRoot: ROOT, isDefault: root === ROOT, recent: [] };
    },
    listProjects: async () => sorted(),
    listTemplates: async () => allTemplates().map((t) => t.info),
    proposeTemplate: async (dir) => {
      const p = find(dir);
      await new Promise((r) => setTimeout(r, 150));
      return {
        proposal: fakePropose(p.timelineJson, p.summary.name),
        render: p.renders.length ? "/assets/clips/counter-6s.mp4" : null,
        thumb: p.summary.thumb,
        folder: `${root}/My templates`,
      };
    },
    saveAsTemplate: async (dir, choices) => {
      const p = find(dir);
      const proposal = fakePropose(p.timelineJson, p.summary.name);
      const name = choices.name?.trim() || proposal.name;
      const base = name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "") || "my-template";
      let id = base;
      for (let n = 2; mine.some((m) => m.info.id === `my:${id}`); n++) id = `${base}-${n}`;
      const made = fakeBuild(p.timelineJson, proposal, choices, id);
      made.info.thumb = p.summary.thumb;
      mine = [...mine, made].sort((a, b) => a.info.name.localeCompare(b.info.name));
      await new Promise((r) => setTimeout(r, 300));
      return {
        template: made.info,
        fields: made.info.slots.length,
        groups: made.info.groups?.length ?? 0,
        notes: p.renders.length ? [] : ["Render the project before saving it as a template to give the template a moving preview."],
      };
    },
    myTemplateProblems: async () =>
      options.brokenTemplate ? [{ folder: "from-a-friend", why: "template `from-a-friend`: slot `title` is not used by the timeline" }] : [],
    renameMyTemplate: async (id, name) => {
      const t = mine.find((m) => m.info.id === id);
      if (!t) throw new Error("Only your own templates can be renamed.");
      if (!name.trim()) throw new Error("A template needs a name.");
      t.info = { ...t.info, name: name.trim() };
      mine = [...mine].sort((a, b) => a.info.name.localeCompare(b.info.name));
      return t.info;
    },
    trashMyTemplate: async (id) => {
      if (!mine.some((m) => m.info.id === id)) throw new Error("Only your own templates can be deleted.");
      mine = mine.filter((m) => m.info.id !== id);
    },
    revealMyTemplates: async () => undefined,
    createFromTemplate: async (templateId, name, given, files) => {
      const found = allTemplates().find((t) => t.info.id === templateId);
      if (!found) throw new Error(`\`${templateId}\` is not a template`);
      const fakeTemplate = found.info;
      // A chosen file is "imported" next to the template's files.
      const values: TemplateValues = { ...given };
      for (const [id, path] of Object.entries(files ?? {})) values[id] = `assets/${fileName(path)}`;
      for (const slot of fakeTemplate.slots) {
        const v = values[slot.id];
        if (slot.kind === "text" && typeof v === "string" && slot.max && [...v].length > slot.max) {
          throw new Error(`${slot.label}: is ${[...v].length} characters; at most ${slot.max} fit`);
        }
      }
      return add(name.trim() || fakeTemplate.name, fillTemplate(found.timeline, fakeTemplate.slots, values, fakeTemplate.groups), { lang: null, orientation: fakeTemplate.orientation }).summary;
    },
    sceneLibrary: async (timelineJson, after) => fakeSceneLibrary(timelineJson, after),
    proposeSceneSave: async (dir, timelineJson, sceneId) => {
      const p = find(dir);
      await new Promise((r) => setTimeout(r, 150));
      return { proposal: fakeProposeScene(timelineJson, sceneId, p.summary.name), folder: `${root}/My scenes`, render: null };
    },
    saveSceneToLibrary: async ({ dir, timelineJson, sceneId, choices }) => {
      const p = find(dir);
      await new Promise((r) => setTimeout(r, 300));
      return fakeSaveScene(fakeProposeScene(timelineJson, sceneId, p.summary.name), choices);
    },
    renameMyScene: async (id, name) => fakeMine.rename(id, name),
    trashMyScene: async (id) => fakeMine.remove(id),
    revealMyScenes: async () => undefined,
    fillSceneTemplate: async ({ dir, templateId, values, timelineJson, after, asMaster }) => {
      const p = find(dir);
      const { files, ...made } = fakeFillScene(timelineJson, templateId, values, after, asMaster);
      // Its files are "copied" into the project: listed as its assets, served from the library.
      const copied = files.filter((path) => !p.assets.some((a) => a.path === path));
      p.assets = [...p.assets, ...copied.map((path) => asset(path, 120_000, { file: `/${path}`, modifiedMs: Date.now(), width: 3200, height: 1800 }))];
      return { ...made, copied };
    },
    templateFillEstimate: async (args) => ({ usd: 0.012, inputTokens: 2400 + Math.ceil(args.description.length / 3), outputTokens: 600, model: args.model }),
    templateFill: async (args) => {
      await new Promise((r) => setTimeout(r, 600));
      const about = args.description.trim().split(/[\s,.，。]+/).slice(0, 3).join(" ") || "Your topic";
      const t = allTemplates().find((x) => x.info.id === args.templateId)?.info;
      const texts = (t?.slots ?? []).filter((s) => s.kind === "text");
      // The first few texts get a line from the description, cut to fit; one is "too long", as a model's sometimes are.
      const values: TemplateValues = {};
      for (const slot of texts.slice(0, 5)) values[slot.id] = `${about}`.slice(0, slot.max ?? 60);
      // As the shell: a group gets the number of items written (here, its least).
      for (const g of t?.groups ?? []) values[g.id] = g.min ?? 1;
      const long = texts[5];
      return {
        values,
        rejected: long ? [`${long.label}: is ${(long.max ?? 60) + 9} characters; at most ${long.max ?? 60} fit`] : [],
        note: "The description gives no number, so numbers are left for you.",
        usd: 0.011,
        model: args.model,
      };
    },
    createProject: async (name, lang, orientation) =>
      add(name, timelineWith(name.trim() || "Untitled", [], orientation === "portrait"), { lang, orientation }).summary,
    openProject: async (dir) => {
      const p = find(dir);
      recent = [dir, ...recent.filter((d) => d !== dir)];
      return { project: p.summary, timelineJson: p.timelineJson };
    },
    openProjectFolder: async (path) => {
      const dir = path.replace(/\/+$/, "");
      // As the shell: a folder of the root, or one opened before, is that project.
      if (projects.some((x) => x.summary.dir === dir)) return api.openProject(dir);
      if (dir !== FAKE_CLI_FOLDER) {
        throw new Error(
          `“${dir}” is not a Vimmer project: it has no timeline.json. Pick the folder that holds the video's timeline.json (for a template batch, one of the folders in videos/).`,
        );
      }
      const name = dir.split("/").pop()!;
      const p = add(name, timelineWith(name, CLI_PICTURES, true), { orientation: "portrait", origin: "opened" });
      p.summary = { ...p.summary, dir, name };
      p.assets = CLI_PICTURES.map((path) => asset(path, 120_000, { width: 1600, height: 900 }));
      return api.openProject(dir);
    },
    saveProject: async (dir, timelineJson, kind = "manual") => {
      const p = find(dir);
      // As the shell: a project without history keeps what it held as its first version.
      if (!p.versions?.length && p.timelineJson.trim()) recordVersion(p, p.timelineJson, "manual");
      // As the shell: the project's files are named by id in what is written.
      const { timeline, changed } = toIds(JSON.parse(timelineJson) as unknown, (path) => p.assets.find((a) => a.path === path)?.id);
      const written = changed ? JSON.stringify(timeline, null, 2) + "\n" : timelineJson;
      p.timelineJson = written;
      p.summary = { ...p.summary, updatedMs: Date.now(), durationMs: durationOf(written) || p.summary.durationMs };
      recordVersion(p, written, kind);
      return { ...p.summary, timelineJson: written, converted: changed };
    },
    projectHistory: async (dir) => (find(dir).versions ?? []).map(({ text, ...v }) => v),
    readVersion: async (dir, id) => {
      const v = (find(dir).versions ?? []).find((x) => x.id === id);
      if (!v) throw new Error("That version is no longer in the project's history.");
      return v.text;
    },
    renameProject: async (dir, name) => {
      const p = find(dir);
      const next = name.trim();
      if (!next) throw new Error("The name is empty.");
      if (projects.some((x) => x !== p && x.summary.name === next)) throw new Error(`A project named "${next}" already exists.`);
      const newDir = `${root}/${next}`;
      recent = recent.map((d) => (d === dir ? newDir : d));
      p.summary = { ...p.summary, name: next, dir: newDir, updatedMs: Date.now() };
      return p.summary;
    },
    duplicateProject: async (dir) => {
      const p = find(dir);
      const copy = add(`${p.summary.name} copy`, p.timelineJson, {
        lang: p.summary.lang,
        orientation: p.summary.orientation,
        origin: p.summary.origin,
        thumb: p.summary.thumb,
        thumbVersion: p.summary.thumbVersion,
      });
      copy.assets = p.assets.map((a) => ({ ...a }));
      return copy.summary;
    },
    trashProject: async (dir) => {
      find(dir);
      projects = projects.filter((p) => p.summary.dir !== dir);
      recent = recent.filter((d) => d !== dir);
    },
    importTimeline: async (path) => {
      const stem = (path.split("/").pop() ?? "Imported").replace(/(\.timeline)?\.json$/, "");
      const p = add(stem, timelineWith(stem, ["assets/sample.jpeg"]), { origin: "imported", thumb: "/assets/sample.jpeg", thumbVersion: 1 });
      p.assets = [asset("assets/sample.jpeg", 184_000, { width: 1600, height: 900 })];
      return { project: p.summary, copied: ["assets/sample.jpeg"], missing: [], borrowed: [] };
    },
    exportTimeline: async (dir, path, contents) => {
      const p = find(dir);
      // Outside the project, files are named by path.
      void toPaths(JSON.parse(contents) as unknown, (id) => p.assets.find((a) => a.id === id)?.path);
      return { path, filesDir: path.replace(/\.json$/, "") + "-files", copied: ["assets/sample.jpeg"], missing: [] };
    },
    reveal: async () => undefined,
    revealSentTexts: async () => undefined,

    listAssets: async (dir, timelineJson) => withUsage(find(dir), timelineJson),
    // Stock: both libraries "have a key"; results are the template placeholders, credited to
    // sample authors; nothing leaves the machine.
    libraryPhotos: async () => LIBRARY_PHOTOS,
    addLibraryPhoto: async (dir, id) => {
      const p = find(dir);
      const photo = LIBRARY_PHOTOS.find((x) => x.id === id);
      if (!photo) throw new Error(`\`${id}\` is not in the photo library`);
      const path = `assets/${id}.jpg`;
      const existing = p.assets.find((a) => a.path === path);
      if (existing) return { source: photo.thumb, path, id: existing.id, reused: true };
      const added = asset(path, 420_000, { file: photo.thumb, modifiedMs: Date.now(), width: photo.width, height: photo.height });
      p.assets = [...p.assets, added];
      return { source: photo.thumb, path, id: added.id, reused: false };
    },
    addLibrarySong: async (dir, id) => {
      const p = find(dir);
      const path = `assets/music/library/${id}.m4a`;
      const existing = p.assets.find((a) => a.path === path);
      if (existing) return { source: path, path, id: existing.id, reused: true };
      const added = asset(path, 1_650_000, { file: `/${path}`, modifiedMs: Date.now() });
      p.assets = [...p.assets, added];
      return { source: path, path, id: added.id, reused: false };
    },
    stockStatus: async () => ({ pexels: true, pixabay: true }),
    stockSearch: async (q) => fakeStock(q),
    stockImport: async (dir, item) => {
      const p = find(dir);
      const path = `assets/${item.provider}-${item.id}.${item.ext}`;
      const existing = p.assets.find((a) => a.path === path);
      if (existing) return { source: item.download, path, id: existing.id, reused: true };
      const who = item.kind === "video" ? "Video" : "Photo";
      const provider = item.provider === "pexels" ? "Pexels" : "Pixabay";
      const added = asset(path, 420_000, { file: item.download, modifiedMs: Date.now(), width: item.downloadWidth, height: item.downloadHeight, credit: `${who} by ${item.author} on ${provider}` });
      p.assets = [...p.assets, added];
      return { source: item.download, path, id: added.id, reused: false };
    },
    stockOpen: async (url) => void window.open(url, "_blank"),
    importAssets: async (dir, sources) => {
      const p = find(dir);
      return sources.map((source) => {
        const name = source.split("/").pop()!;
        const existing = p.assets.find((a) => a.name === name);
        if (existing) return { source, path: existing.path, id: existing.id, reused: true };
        // A file from the dev server's own assets/ keeps its place, so the editor's preview finds it.
        const path = source.startsWith("/assets/") ? source.slice(1) : `assets/${name}`;
        const added = asset(path, 150_000, { file: source.startsWith("/") ? source : `/${path}`, modifiedMs: Date.now() });
        p.assets = [...p.assets, added];
        return { source, path, id: added.id, reused: false };
      });
    },
    trashAsset: async (dir, path, timelineJson) => {
      const p = find(dir);
      const users = usedBy(timelineJson, path, p.assets.find((a) => a.path === path)?.id);
      if (users.length) throw new Error(`${path} is used by ${users.join(", ")}.`);
      p.assets = p.assets.filter((a) => a.path !== path);
    },
    trashUnusedAssets: async (dir, timelineJson) => {
      const p = find(dir);
      const unused = p.assets.filter((a) => usedBy(timelineJson, a.path, a.id).length === 0).map((a) => a.path);
      p.assets = p.assets.filter((a) => !unused.includes(a.path));
      return unused;
    },
    renameAsset: async (dir, id, name) => {
      const p = find(dir);
      const a = p.assets.find((x) => x.id === id);
      if (!a) throw new Error(`No file with id ${id} in the project.`);
      if (!name.trim() || name.includes("/")) throw new Error(`“${name}” cannot be a file name.`);
      const folder = a.path.includes("/") ? a.path.slice(0, a.path.lastIndexOf("/") + 1) : "";
      const path = folder + name;
      if (p.assets.some((x) => x !== a && x.path === path)) throw new Error(`${path} already exists in the project.`);
      const oldPath = a.path;
      // The dev server still serves the file at its old URL (`file`): only the name changes here.
      p.assets = p.assets.map((x) => (x === a ? { ...x, path, name, modifiedMs: Date.now() } : x));
      return { id, path, oldPath, key: keyOf(a.file) };
    },
    replaceAsset: async (dir, id, source) => {
      const p = find(dir);
      const a = p.assets.find((x) => x.id === id);
      if (!a) throw new Error(`No file with id ${id} in the project.`);
      if (kindOfFile(source) !== a.kind) throw new Error(`A ${a.kind} can only be replaced by a ${a.kind}.`);
      const file = source.startsWith("/") ? source : `/${source}`;
      p.assets = p.assets.map((x) => (x === a ? { ...x, file, modifiedMs: Date.now() } : x));
      return { id, path: a.path, oldPath: a.path, key: keyOf(file) };
    },

    mediaManifest: async (dir) => {
      const p = find(dir);
      return p.assets.map((a): MediaAsset => {
        const file = `${dir}/${a.path}`;
        const facts = CLIP_FACTS[baseName(a.path)];
        return {
          id: a.id ?? fakeId(a.path),
          path: a.path,
          kind: a.kind,
          key: keyOf(file),
          bytes: a.bytes,
          modifiedMs: a.modifiedMs,
          durationMs: facts?.durationMs ?? a.durationMs,
          width: facts?.width ?? a.width,
          height: facts?.height ?? a.height,
          rotation: a.kind === "video" ? 0 : null,
          fps: a.kind === "video" ? 30 : null,
          hasAudio: facts?.hasAudio ?? a.hasAudio ?? null,
          hdr: a.kind === "video" ? false : null,
          missing: false,
          file,
          derived: derivedOf(file),
        };
      });
    },
    mediaDerived: async (file) => derivedOf(file),
    onMediaProgress: async (handler) => {
      mediaListeners.add(handler);
      return () => void mediaListeners.delete(handler);
    },

    understandingEstimate: async (dir, ids) => {
      await wait(150);
      return understandingEstimate(dir, ids);
    },
    understandingStart: async (dir, ids) => {
      const e = understandingEstimate(dir, ids);
      if (e.problem) throw new Error(e.problem);
      const p = find(dir);
      const job = `fake-job-${++describeSeq}`;
      const state = { cancelled: false };
      describeJobs.set(job, state);
      const emit = (v: UnderstandingProgress) => understandingListeners.forEach((l) => l(v));
      const waiting = e.items.map((i) => i.id);
      const model = e.model;
      for (const id of waiting) {
        setAsset(p, id, { understandingState: "analyzing", understandingError: null });
        emit({ job, id, state: "pending", error: null, usd: 0 });
      }
      const totals = { done: 0, failed: 0, cancelled: 0, usd: 0 };
      const perFile = (id: string) => {
        const item = e.items.find((i) => i.id === id)!;
        const [pIn, pOut] = fakePrices[model] ?? fakePrices["claude-haiku-5-5"];
        // The real input is a little below the estimate (no cache write on the 2nd+ file, fewer output tokens).
        return Math.round(((item.inputTokens * 0.95) * pIn + 600 * pOut)) / 1e6;
      };
      const worker = async () => {
        for (let id = waiting.shift(); id; id = waiting.shift()) {
          if (state.cancelled) {
            setAsset(p, id, { understandingState: p.assets.find((a) => a.id === id)?.understanding ? "done" : "none" });
            totals.cancelled += 1;
            emit({ job, id, state: "cancelled", error: null, usd: 0 });
            continue;
          }
          emit({ job, id, state: "running", error: null, usd: 0 });
          await wait(options.describeMs ?? 1500);
          const a = p.assets.find((x) => x.id === id)!;
          if (state.cancelled) {
            setAsset(p, id, { understandingState: a.understanding ? "done" : "none" });
            totals.cancelled += 1;
            emit({ job, id, state: "cancelled", error: null, usd: 0 });
            continue;
          }
          // `fail` in the name: a canned failure.
          if (a.name.includes("fail")) {
            setAsset(p, id, { understandingState: "failed", understandingError: "rate limited (429) after retries: mocked shell" });
            totals.failed += 1;
            emit({ job, id, state: "failed", error: "rate limited (429) after retries: mocked shell", usd: 0 });
            continue;
          }
          const canned = CANNED[a.name] ?? {
            summary: a.kind === "audio" ? `A ${a.transcript?.text ? "speech clip" : "sound"}: ${a.transcript?.text.slice(0, 30) ?? ""}` : `The picture of ${a.name} (mock description).`,
            tags: [a.kind === "video" ? "video" : a.kind === "audio" ? "audio" : "image", "mock"],
          };
          const facts = CLIP_FACTS[a.name];
          const durationMs = facts?.durationMs ?? a.durationMs ?? 0;
          const shots = a.kind === "video" ? canned.shots ?? [{ startMs: 0, endMs: durationMs, text: canned.summary }] : [];
          const usd = perFile(id);
          setAsset(p, id, {
            understandingState: "done",
            understandingError: null,
            understanding: {
              version: 1, key: `fake-${a.path}`, model, atMs: Date.now(), summary: canned.summary, tags: canned.tags, shots,
              quality: { usable: true, notes: canned.notes ?? "" },
            },
          });
          totals.done += 1;
          totals.usd += usd;
          emit({ job, id, state: "done", error: null, usd });
        }
      };
      void Promise.all([worker(), worker(), worker()]).then(() => {
        describeJobs.delete(job);
        emit({ job, state: "finished", done: totals.done, failed: totals.failed, cancelled: totals.cancelled, usd: Math.round(totals.usd * 1e6) / 1e6 });
      });
      return { job };
    },
    understandingCancel: async (job) => {
      const j = describeJobs.get(job);
      if (j) j.cancelled = true;
    },
    onUnderstandingProgress: async (handler) => {
      understandingListeners.add(handler);
      return () => void understandingListeners.delete(handler);
    },
    transcribeAssets: async (dir, ids) => {
      const p = find(dir);
      for (const id of ids) setAsset(p, id, { transcriptState: "pending", transcriptError: null });
      await wait(400);
      for (const id of ids) {
        const a = p.assets.find((x) => x.id === id);
        if (!a) continue;
        setAsset(p, id, { transcriptState: "done", transcript: a.transcript ?? { version: 1, key: `fake-${a.path}`, language: null, text: "", segments: [] } });
        transcriptListeners.forEach((l) => l({ dir, id }));
      }
    },
    onTranscriptProgress: async (handler) => {
      transcriptListeners.add(handler);
      return () => void transcriptListeners.delete(handler);
    },

    listRenders: async (dir) => [...find(dir).renders].reverse(),
    trashRender: async (dir, id) => {
      const p = find(dir);
      p.renders = p.renders.filter((r) => r.id !== id);
      p.summary = { ...p.summary, renders: p.renders.length };
      return { project: p.summary, renders: [...p.renders].reverse() };
    },
    addExistingRender: async (dir, source) => {
      const p = find(dir);
      const name = source.split("/").pop()!;
      p.renders = [
        ...p.renders,
        { id: `r${Date.now()}`, file: `renders/${name}`, finishedMs: Date.now(), bytes: 2_100_000, durationMs: 6000, options: null, imported: true, path: source, missing: false },
      ];
      p.summary = { ...p.summary, renders: p.renders.length };
      return { project: p.summary, renders: [...p.renders].reverse() };
    },

    estimate: async (args) => estimate(args),
    startGenerate: async (args) => {
      if (running) throw new Error("A generation is already running.");
      const run = { cancelled: false };
      running = run;
      const emit = (p: GenerateProgress) => generateListeners.forEach((l) => l.progress(p));
      const finish = (f: GenerateFinished) => {
        running = null;
        generateListeners.forEach((l) => l.finished(f));
      };
      const failed = (kind: string, error: string, costUsd: number): GenerateFinished => ({
        ok: false, cancelled: kind === "cancelled", project: null, costUsd, inputTokens: 0, outputTokens: 0, scenes: 0, illustrated: 0, warnings: [], errorKind: kind, error,
      });
      void (async () => {
        const e = estimate(args);
        emit({ stage: "storyboard", message: `Writing the storyboard with ${args.model}` });
        await wait(stepMs);
        if (run.cancelled) return finish(failed("cancelled", "cancelled during attempt 1; tokens of that call are not counted", 0));
        if (options.generateError) return finish(failed("api", options.generateError, 0));
        if (args.illustrate) {
          for (let i = 1; i <= Math.min(e.scenes, 4); i += 1) {
            emit({ stage: "illustrations", message: `scene ${i} of ${e.scenes}: drawn` });
            await wait(stepMs / 2);
            if (run.cancelled) break;
          }
        }
        emit({ stage: "project", message: "Creating the project" });
        await wait(stepMs / 2);
        const title = args.name?.trim() || args.text.trim().split("\n")[0].slice(0, 40) || "Generated";
        const p = add(title, timelineWith(title, ["assets/sample.jpeg", "assets/design.png"], args.orientation === "portrait"), {
          lang: args.lang, orientation: args.orientation, origin: "generated", thumb: "/assets/sample.jpeg", thumbVersion: 1,
        });
        p.assets = [asset("assets/sample.jpeg", 184_000, { width: 1600, height: 900 }), asset("assets/design.png", 412_000, { width: 1920, height: 1080 })];
        finish({
          ok: true, cancelled: false, project: p.summary, costUsd: e.total.typical * 0.93, inputTokens: e.inputTokens, outputTokens: e.outputTokens,
          scenes: 2, illustrated: args.illustrate ? 2 : 0, warnings: [], errorKind: null, error: null,
        });
      })();
    },
    cancelGenerate: async () => {
      if (!running) return false;
      running.cancelled = true;
      return true;
    },
    onGenerate: async (progress, finished) => {
      const l = { progress, finished };
      generateListeners.add(l);
      return () => void generateListeners.delete(l);
    },

    listRecipes: async () => fakeRecipes,
    importRecipe: async (path) => {
      if (!path.trim()) throw new Error("Not a recipe.");
      const name = path.split("/").pop() || "recipe";
      const made: RecipeInfo = { ...fakeRecipes[1], id: name, name, button: `From ${name}`, imported: true };
      fakeRecipes.push(made);
      return made;
    },
    recipeRead: async (id, input) => {
      const recipe = fakeRecipes.find((r) => r.id === id);
      if (!recipe) throw new Error(`There is no recipe \`${id}\`.`);
      if (recipe.kind === "url" && !/^https?:\/\//.test(input.trim())) throw new Error("Give the page's address (https://…).");
      if (recipeRun) throw new Error("A video is already being made; wait for it or cancel it.");
      const run = { cancelled: false };
      recipeRun = run;
      const job = `recipe-${Date.now()}`;
      void (async () => {
        const steps = recipe.kind === "url" ? [`Reading ${input.trim()}`, "Picture 12 of about 52", "Picture 40 of about 52"] : [`Reading ${input.split("/").pop()}`];
        for (const message of steps) {
          recipeListeners.forEach((l) => l.progress({ job, stage: "read", message }));
          await wait(stepMs / 3);
          if (run.cancelled) break;
        }
        recipeRun = null;
        let done: RecipeReadDone;
        if (run.cancelled) done = { job, ok: false, error: "The import was stopped.", cancelled: true };
        else if (options.recipeReadError) done = { job, ok: false, error: options.recipeReadError, cancelled: false };
        else {
          const read: RecipeRead =
            recipe.kind === "url"
              ? { id: job, recipe: id, language: "zh", items: [{ index: 0, name: "KINUJO Silk Premium Dryer", source: input.trim(), fields: 3, pictures: 52, missing: [] }] }
              : {
                  id: job, recipe: id, language: "zh",
                  items: [
                    { index: 0, name: "三年二班-王小明", source: "row 1", fields: 14, pictures: 4, missing: [] },
                    { index: 1, name: "三年二班-李华", source: "row 2", fields: 9, pictures: 1, missing: [] },
                    { index: 2, name: "三年二班-张伟", source: "row 3", fields: 12, pictures: 3, missing: [] },
                  ],
                };
          recipeReads.set(job, { recipe, read });
          done = { job, ok: true, read, cancelled: false };
        }
        recipeListeners.forEach((l) => l.read(done));
      })();
      return { job };
    },
    recipeEstimate: async (args) => recipeEstimate(args),
    recipeMake: async (args) => {
      if (recipeRun) throw new Error("A video is already being made; wait for it or cancel it.");
      const r = recipeReads.get(args.read);
      if (!r) throw new Error("Read the source again: this read is no longer here.");
      const run = { cancelled: false };
      recipeRun = run;
      const job = `recipe-${Date.now()}`;
      const e = recipeEstimate(args);
      const label = { zh: "Chinese", ja: "Japanese", en: "English" } as const;
      const others = args.also.filter((l, i, all) => l !== args.language && all.indexOf(l) === i);
      const items = r.read.items.filter((i) => !args.items || args.items.includes(i.index));
      void (async () => {
        const projects: RecipeFinished["projects"] = [];
        const say = (stage: RecipeProgress["stage"], item: number, language: Lang, message: string) => recipeListeners.forEach((l) => l.progress({ job, stage, item, language, message }));
        const finish = (f: Omit<RecipeFinished, "job">) => {
          recipeRun = null;
          recipeListeners.forEach((l) => l.finished({ job, ...f }));
        };
        for (const item of items) {
          for (const [k, lang] of [args.language, ...others].entries()) {
            say(k === 0 ? "write" : "translate", item.index, lang, k === 0 ? `${item.name}: ${r.recipe.claude ? "writing" : "filling"}` : `${item.name}: translating into ${label[lang]}`);
            await wait(stepMs / 3);
            if (run.cancelled) {
              return finish({ ok: false, projects, problems: [], costUsd: e.total.usd * 0.3, inputTokens: 30_000, outputTokens: 4_000, error: "Stopped.", errorKind: "cancelled", cancelled: true });
            }
            say("project", item.index, lang, "Creating the project");
            const name = `${item.name} (${label[lang]})`;
            const made = add(name, timelineWith(name, ["assets/sample.jpeg", "assets/design.png"]), { lang, origin: "opened", thumb: "/assets/sample.jpeg", thumbVersion: 1 });
            projects.push({ dir: made.summary.dir, name: made.summary.name, language: lang, item: item.index });
          }
        }
        finish({
          ok: true, projects, problems: r.recipe.claude ? [] : ["Chinese: Voice: moment 2: empty; the template's sample is used"],
          costUsd: e.total.usd * 0.9, inputTokens: e.total.inputTokens, outputTokens: e.total.outputTokens, error: null, errorKind: null, cancelled: false,
        });
      })();
      return { job };
    },
    recipeCancel: async () => {
      if (!recipeRun) return false;
      recipeRun.cancelled = true;
      return true;
    },
    onRecipe: async (handlers) => {
      recipeListeners.add(handlers);
      return () => void recipeListeners.delete(handlers);
    },
    pickDataFile: async () => "/Users/you/Documents/class-3-2.csv",

    fileUrl: (path) => path,
    pickTimelineFile: async () => "/Users/you/old/product-demo.timeline.json",
    pickMediaFiles: async () => ["/assets/brand/logo.png", "/assets/clips/gradients-2s.mp4"],
    pickMaterialFiles: async () => ["/assets/brand/logo.png", "/assets/clips/gradients-2s.mp4", "/Users/you/sale.xlsx"],
    pickVideoFile: async () => "/assets/clips/life-tone-4s.mp4",
    pickTextFile: async () => ({ name: "sea.txt", text: SAMPLE_TEXT }),
    pickFolder: async () => "/Users/you/Movies/Vimmer",
    pickProjectFolder: async () => options.projectFolder ?? FAKE_CLI_FOLDER,
    confirm: async (message) => window.confirm(message),
    onFilesDropped: async () => () => undefined,
  };
  return api;
};

// ---- The resolved timeline (`resolve_timeline`, docs/P1-解析接口.md) -----------------------------
// A stand-in for the shell's command, so the mocked app shows resolved time: every narrated scene
// gets a speech length estimated from its text (a rough formula, not the Rust one) and is
// stretched to it plus the 300 ms pause, marked `estimated`; nothing is synthesized, measured,
// expanded or beat-synced (beat sync reports `pending`). Template scenes keep their template.

type FakeScene = {
  id: string;
  duration_ms: number;
  text?: string | null;
  narration?: { text?: string; voice?: string | null } | null;
  audio?: unknown;
  template?: { name: string } | null;
};

const said = (t: string | null | undefined) => (t && t.trim() ? t : null);

/** Rough speech length: CJK characters ~230 ms, other words ~330 ms, plus a start. */
export const fakeSpeechMs = (text: string): number => {
  const han = (text.match(/[぀-ヿ㐀-鿿]/g) ?? []).length;
  const words = text.replace(/[぀-ヿ㐀-鿿]/g, " ").split(/\s+/).filter((w) => /\w/.test(w)).length;
  return Math.round(250 + han * 230 + words * 330);
};

/** A short digest of a string (the fake measurement keys and fingerprints). */
const digest = (text: string): string => {
  let h = 2166136261;
  for (let i = 0; i < text.length; i++) h = Math.imul(h ^ text.charCodeAt(i), 16777619) >>> 0;
  return h.toString(16).padStart(8, "0");
};

/** The fake measurement key of a narrated scene: voice and text (as the real one: engine, voice, text digest). */
export const fakeSpeechKey = (voice: string | null | undefined, line: string): string => `fake:${voice ?? ""}:${digest(line)}`;

/**
 * `measured`: speech lengths synthesized so far (by the fake background synthesis or a fake render),
 * by measurement key. Those scenes resolve as measured, the rest as estimates.
 */
export const fakeResolution = (timelineJson: string, measured: ReadonlyMap<string, number> = new Map()): unknown => {
  let t: { fps: number; scenes: FakeScene[]; music?: { beat_sync?: { enabled?: boolean } } | null } & Record<string, unknown>;
  try {
    t = JSON.parse(timelineJson);
  } catch (e) {
    return { schema: "vimmer-resolve/1", ok: false, errors: [`timeline is not JSON: ${String(e)}`] };
  }
  const fps = t.fps || 30;
  const frames = (ms: number) => msToFrames(ms, fps);
  const frameMs = (f: number) => Math.floor((f * 1000 + Math.floor(fps / 2)) / fps);
  const problems: unknown[] = [];
  const speech: Record<string, unknown> = {};
  let start = 0;
  const scenes = t.scenes.map((s) => {
    const base = s.duration_ms > 0 ? s.duration_ms : 4000;
    const line = s.narration && !s.audio ? said(s.narration.text) ?? said(s.text) : null;
    const key = line ? fakeSpeechKey(s.narration?.voice, line) : "";
    const known = line ? measured.get(key) : undefined;
    const estimated = !!line && known === undefined;
    const speechMs = line ? known ?? fakeSpeechMs(line) : 0;
    const policy = line ? Math.max(base, speechMs + TAIL_MS) : base;
    const f = frames(policy);
    const ms = frameMs(f);
    if (line) speech[s.id] = { ms: speechMs, estimated, key };
    if (policy > base) {
      problems.push({
        code: "scene.extended", severity: "info", scene: s.id, estimated, from: "resolve",
        message: `scene \`${s.id}\` was extended from ${base} ms to ${policy} ms to fit its narration`,
      });
    }
    const out = {
      id: s.id, stored_ms: s.duration_ms, base_ms: base, policy_ms: policy, ms, frames: f, start_frame: start,
      mode: line ? "speech" : "fixed",
      ...(line ? { driver: { kind: "speech", ms: speechMs + TAIL_MS, estimated, key } } : {}),
      estimated, pages_estimated: false,
    };
    start += f;
    return out;
  });
  const sync = !!t.music?.beat_sync?.enabled && t.scenes.length > 1;
  if (sync) problems.push({ code: "beat_sync.pending", severity: "warning", estimated: true, from: "measure", message: "beat sync: the beats are not known yet (mocked shell)" });
  const totalMs = frameMs(start);
  if (totalMs > MAX_DURATION_MS) {
    problems.push({ code: "validation.too_long", severity: "warning", estimated: true, from: "resolve", message: `timeline is ${totalMs} ms; maximum is ${MAX_DURATION_MS} ms (estimated: the narration is not synthesized yet)` });
  }
  const timeline = { ...t, scenes: t.scenes.map((s, i) => ({ ...s, duration_ms: scenes[i].ms })) };
  const estimatedCount = Object.values(speech).filter((m) => (m as { estimated: boolean }).estimated).length;
  return {
    schema: "vimmer-resolve/1", ok: true, mode: "fast", has_errors: false,
    resolved: {
      timeline, scenes, total_frames: start, estimated: estimatedCount > 0 || sync, issues: [],
      fingerprint: digest(JSON.stringify(scenes.map((x) => [x.id, x.frames, x.driver?.key ?? ""]))) + "00000000", beats_pending: sync,
    },
    problems,
    beats: { state: sync ? "pending" : "off" },
    measurements: { speech, audio_ms: {}, clips: {}, words: {} },
    stats: { synthesized: 0, estimated: estimatedCount, index_hits: 0, probes: 0, manifest_hits: 0, memo_hits: 0, beat_detections: 0 },
  };
};

// ---- What the editor showed vs what the render measures (step 8), for the mocked render ---------
// The rules of `vimmer_scheduler::resolution::compare_seen` (Rust is the real one): a scene shown as
// an estimate may move max(300 ms, 10 %) of its frames, the total 1 s; a scene shown measured may
// not move; otherwise the render stops before rendering with a review.

type Seen = { fps: number; total_frames: number; beats_pending?: boolean; scenes: { id: string; frames: number; estimated: boolean }[] };
type Now = { timeline: { fps: number }; total_frames: number; scenes: { id: string; frames: number }[] };

export const fakeCompareSeen = (seen: Seen, now: Now): { kind: "same" } | { kind: "adjusted"; changes: unknown } | { kind: "review"; review: unknown } => {
  const fps = now.timeline.fps;
  const ms = (f: number) => Math.floor((f * 1000) / fps);
  const changes = {
    fps, seen_total_frames: seen.total_frames, total_frames: now.total_frames,
    seen_total_ms: ms(seen.total_frames), total_ms: ms(now.total_frames),
    scenes: [] as unknown[],
  };
  if (seen.fps !== fps || seen.scenes.length !== now.scenes.length || seen.scenes.some((s, i) => s.id !== now.scenes[i].id)) {
    return { kind: "review", review: { changes, reasons: [{ kind: "scenes_differ", detail: "mocked shell: other scenes" }] } };
  }
  const reasons: unknown[] = [];
  seen.scenes.forEach((s, i) => {
    const n = now.scenes[i];
    if (s.frames === n.frames) return;
    const estimated = s.estimated || !!seen.beats_pending;
    changes.scenes.push({ id: n.id, seen_frames: s.frames, frames: n.frames, seen_ms: ms(s.frames), ms: ms(n.frames), seen_estimated: estimated });
    if (!estimated) return void reasons.push({ kind: "measured_changed", scene: n.id });
    const tolerance = Math.max(Math.ceil((300 * fps) / 1000), Math.ceil(s.frames / 10));
    if (Math.abs(s.frames - n.frames) > tolerance) reasons.push({ kind: "beyond_tolerance", scene: n.id, tolerance_frames: tolerance });
  });
  if (changes.scenes.length === 0 && seen.total_frames === now.total_frames) return { kind: "same" };
  const delta = now.total_frames - seen.total_frames;
  if (Math.abs(delta) > fps) reasons.push({ kind: "total_beyond_tolerance", delta_frames: delta, tolerance_frames: fps });
  return reasons.length ? { kind: "review", review: { changes, reasons } } : { kind: "adjusted", changes };
};

// ---- 偏好设置 (desktop/src-tauri/src/prefs.rs), in memory ------------------------------------------
// A pretend machine: Kokoro's Python comes from the login shell, whisper is not installed, no
// API key. Setting a path makes that tool "found" (any absolute path), as a real check would
// for a path that exists.

type FakePrefs = Record<string, unknown> & { backgroundNarration: boolean };
const FAKE_TOOLS: { key: string; env: string | null; builtin: string }[] = [
  { key: "ffmpeg", env: null, builtin: "/opt/homebrew/bin/ffmpeg" },
  { key: "whisperCli", env: "VIMMER_WHISPER_CLI", builtin: "whisper-cli" },
  { key: "whisperModel", env: "VIMMER_WHISPER_MODEL", builtin: "/Users/you/.local/share/vimmer/models/ggml-large-v3-turbo-q5_0.bin" },
  { key: "kokoroPython", env: "VIMMER_KOKORO_PYTHON", builtin: "/Users/you/.local/share/vimmer/kokoro-venv/bin/python" },
  { key: "kokoroModels", env: "VIMMER_KOKORO_MODELS", builtin: "/Users/you/.local/share/vimmer/models/kokoro" },
  { key: "llmPython", env: "VIMMER_LLM_PYTHON", builtin: "/Users/you/.local/share/vimmer/llm-venv/bin/python" },
];

export const createFakePreferences = (shell: Record<string, string> = { VIMMER_KOKORO_PYTHON: "/opt/kokoro/bin/python" }) => {
  let stored: FakePrefs = { backgroundNarration: true };
  const isSet = (v: unknown): v is string | number => v !== null && v !== undefined && String(v).trim() !== "";
  const effective = () =>
    FAKE_TOOLS.map((t) => {
      const pref = stored[t.key];
      if (isSet(pref)) return { key: t.key, env: t.env, value: String(pref).trim(), origin: "preference" };
      if (t.env && shell[t.env]) return { key: t.key, env: t.env, value: shell[t.env], origin: "loginShell" };
      return { key: t.key, env: t.env, value: t.builtin, origin: "default" };
    });
  const view = () => ({
    stored: { ...stored },
    effective: effective(),
    newProjectEngine: (stored.newProjectEngine as string) ?? (shell.VIMMER_TTS || "kokoro"),
    newProjectEngineOrigin: stored.newProjectEngine ? "preference" : shell.VIMMER_TTS ? "loginShell" : "default",
    render: {
      chunkMs: (stored.chunkMs as number) ?? 30000,
      imageJobs: (stored.imageJobs as number) ?? 4,
      renderJobs: (stored.renderJobs as number) ?? 2,
      builtinChunkMs: 30000,
      builtinImageJobs: 4,
      builtinRenderJobs: 2,
    },
    file: "/Users/you/Library/Application Support/com.vimmer.studio/preferences.json",
  });
  return {
    get: view,
    set(next: FakePrefs) {
      const clean: FakePrefs = { backgroundNarration: next.backgroundNarration !== false };
      for (const [k, v] of Object.entries(next)) {
        if (k === "backgroundNarration" || !isSet(v)) continue;
        clean[k] = typeof v === "string" ? v.trim() : v;
      }
      if (clean.newProjectEngine && !["kokoro", "say"].includes(String(clean.newProjectEngine))) {
        throw new Error(`Unknown voice engine \`${clean.newProjectEngine}\` (kokoro or say).`);
      }
      if (typeof clean.chunkMs === "number" && clean.chunkMs < 1000) throw new Error("The chunk length must be at least 1000 ms.");
      if (clean.apiEndpoint && !["anthropic", "environment", "other"].includes(String(clean.apiEndpoint))) {
        throw new Error(`Unknown API endpoint \`${clean.apiEndpoint}\` (anthropic, environment or other).`);
      }
      if (clean.apiEndpoint === "other") {
        if (!clean.aiBaseUrl) throw new Error("The AI service's address must look like https://api.example.com/v1.");
        if (!clean.aiModel) throw new Error("Enter the name of the AI model to use.");
      }
      if (clean.understandingModel && !["claude-haiku-5-5", "claude-sonnet-5-5", "claude-opus-5-5"].includes(String(clean.understandingModel))) {
        throw new Error(`Unknown model \`${clean.understandingModel}\` for describing media.`);
      }
      for (const k of ["imageJobs", "renderJobs"]) {
        const n = clean[k];
        if (typeof n === "number" && (n < 1 || n > 32)) throw new Error(`The number of ${k === "imageJobs" ? "image" : "render"} jobs must be 1 to 32.`);
      }
      stored = clean;
      return view();
    },
    backgroundNarration: () => stored.backgroundNarration,
    status: async () => {
      await new Promise((r) => window.setTimeout(r, 250));
      const eff = Object.fromEntries(effective().map((e) => [e.key, e]));
      const set = (k: string) => eff[k].origin !== "default";
      const whisper = set("whisperCli");
      return [
        { id: "ffmpeg", label: "ffmpeg", found: true, path: eff.ffmpeg.value, version: "ffmpeg version 7.1.1 Copyright (c) 2000-2025", origin: eff.ffmpeg.origin, hint: null },
        whisper
          ? { id: "whisper", label: "whisper-cli", found: true, path: eff.whisperCli.value, version: "model ggml-large-v3-turbo-q5_0.bin", origin: eff.whisperCli.origin, hint: null }
          : { id: "whisper", label: "whisper-cli", found: false, path: null, version: null, origin: "default", hint: "transcription error: `whisper-cli` was not found (install whisper.cpp so `whisper-cli` is on PATH, or pass --whisper-cli / set VIMMER_WHISPER_CLI)" },
        { id: "kokoro", label: "Kokoro", found: true, path: eff.kokoroPython.value, version: `Python 3.11.9 · models ${eff.kokoroModels.value}`, origin: eff.kokoroPython.origin, hint: "speech error: Kokoro model file `…/kokoro/ja/…` is missing (needed for ja; install it with `rust-core/crates/vimmer-media/scripts/install_kokoro.sh` …)" },
        set("llmPython")
          ? { id: "llm", label: "AI helper (Python)", found: true, path: eff.llmPython.value, version: "Python 3.12.4", origin: eff.llmPython.origin, hint: null }
          : { id: "llm", label: "AI helper (Python)", found: false, path: null, version: null, origin: "default", hint: "Python `/Users/you/.local/share/vimmer/llm-venv/bin/python` for Claude generation was not found (run rust-core/crates/vimmer-storyboard/scripts/install_llm.sh, or pass --llm-python / set VIMMER_LLM_PYTHON)" },
        { id: "apiKey", label: "ANTHROPIC_API_KEY", found: false, path: null, version: null, origin: "default", hint: "ANTHROPIC_API_KEY was not found. Set ANTHROPIC_API_KEY in ~/.zshrc (export ANTHROPIC_API_KEY=...), then try again." },
        { id: "say", label: "say (macOS)", found: true, path: "/usr/bin/say", version: null, origin: "default", hint: null },
      ];
    },
  };
};
