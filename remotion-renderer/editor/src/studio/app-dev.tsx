// The whole app as the desktop shell shows it, in a plain browser: /src/studio/app-dev.html.
// Development only. Tauri's IPC is mocked: Studio commands are answered by the in-memory fake
// (./fake.ts), the editor's own commands by small stand-ins, dialogs by canned answers. Nothing
// touches the disk and nothing calls an API. Use it to click through Home, a project, the
// sidebar, saving and a (pretend) render without building the desktop app.
import type { EndpointReport } from "../endpoint";
import { emit } from "@tauri-apps/api/event";
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import sample from "../../../../fixtures/sample-timeline.json";
import { FAKE_CLI_FOLDER, createFakeApi, createFakePreferences, fakeCompareSeen, fakeResolution } from "./fake";
import { PROJECT_FOLDER_TITLE, REFERENCE_VIDEO_TITLE } from "./api";
import { FAKE_LONG_VIDEO, FAKE_SHORT_VIDEO } from "./fakeImport";
import type { GenerateArgs, RecipeMakeArgs } from "./types";
import { createFakeDrama } from "./fakeDrama";
import { fakeCutEstimate, fakeCutRunner, fakeProposeEdit } from "./fakeCut";
import { AZURE_VOICES, billableChars, looksLikeAzureVoice, textLang } from "../voices";
import { AZURE_FREE_CHARS, AZURE_USD_PER_MILLION } from "../paidText";

/** What the shell's paid_narration_estimate says, for the mock: every narrated scene whose voice
 *  (its own, else the timeline's default for its language) is an Azure voice. */
const fakePaidEstimate = (timelineJson: string, only: string[] | null) => {
  const t = JSON.parse(timelineJson) as {
    settings?: { tts?: { voices?: Record<string, string> } };
    scenes: { id: string; text?: string | null; audio?: unknown; narration?: { voice?: string | null; text?: string | null } | null }[];
  };
  const out = { scenes: [] as string[], chars: 0, usd: 0, voices: [] as string[], missingKey: new URLSearchParams(location.search).has("noAzureKey") };
  for (const s of t.scenes) {
    if (only && only.length && !only.includes(s.id)) continue;
    if (!s.narration || s.audio) continue;
    const said = (s.narration.text ?? s.text ?? "").trim();
    if (!said) continue;
    const voice = s.narration.voice || t.settings?.tts?.voices?.[textLang(said)] || "";
    if (!looksLikeAzureVoice(voice)) continue;
    out.scenes.push(s.id);
    out.chars += billableChars(said);
    if (!out.voices.includes(voice)) out.voices.push(voice);
  }
  out.usd = (out.chars * AZURE_USD_PER_MILLION) / 1e6;
  if (!out.scenes.length) out.missingKey = false;
  return out;
};

type Args = Record<string, any>;

// ?mediaFail=pip-cellauto-2s.webm (comma-separated file names) makes those files' preview proxy
// fail; ?mediaPending=… picks the files whose proxy is "made" on first ask (default life-tone-4s.mp4).
const query = new URLSearchParams(window.location.search);
const names = (key: string) => (query.has(key) ? query.get(key)!.split(",").filter(Boolean) : undefined);
// ?noMedia: an older shell without media_manifest / media_derived (the preview falls back).
const noMedia = query.has("noMedia");
// ?mediaMs=20000: how long the pending proxies take.
// ?customEndpoint[=host:port]: the environment routes the SDK to a local server with an auth token
// (ANTHROPIC_BASE_URL + ANTHROPIC_AUTH_TOKEN); with 接口地址 = Anthropic (the default) they are
// ignored, with 跟随环境变量 they are used. ?keyNotAnthropic: the key lacks the sk-ant- prefix.
// ?endpointState=refused|timedOut: the 测试连接 result.
const customEndpoint = query.has("customEndpoint");
const customAddress = query.get("customEndpoint") || "localhost:11434";
const keyLooksWrong = query.has("keyNotAnthropic") && !query.has("noApiKey");
// Another AI service (Preferences → AI service): keys by host, in memory. A key "bad" is refused.
const aiKeys = new Map<string, string>();
const aiHost = (url: string) => {
  const u = new URL(url);
  return `${u.hostname}:${u.port || (u.protocol === "https:" ? 443 : 80)}`;
};
const aiKeyState = (url: string) => {
  const endpoint = aiHost(url);
  const present = aiKeys.has(endpoint);
  return { endpoint, present, origin: present ? "preference" : "default", needed: !endpoint.startsWith("localhost"), problem: null } as const;
};
const fakeAsk = async (url: string) => {
  await new Promise((r) => window.setTimeout(r, 300));
  const s = aiKeyState(url);
  if (s.needed && !s.present) throw new Error(`There is no API key for ${s.endpoint}. Enter it in Preferences, under AI service.`);
  if (aiKeys.get(s.endpoint) === "bad") throw new Error(`${s.endpoint}: the API key was rejected (401)`);
};
const fakeEndpoint = (): EndpointReport => {
  const stored = prefs.get().stored;
  if (stored.apiEndpoint === "other") {
    const s = aiKeyState(String(stored.aiBaseUrl));
    return {
      mode: "other", custom: true, endpoint: s.endpoint, malformed: false, baseUrlOrigin: "preference", credentialVar: "VIMMER_AI_API_KEY",
      credentialPresent: s.present || !s.needed, credentialOrigin: s.origin, apiKeyPresent: s.present, shellOnly: [], ignored: [], note: null,
      keyLooksWrong: false, model: String(stored.aiModel),
    };
  }
  const mode = prefs.get().stored.apiEndpoint === "environment" ? "environment" : "anthropic";
  const key = {
    credentialPresent: !query.has("noApiKey"),
    credentialOrigin: query.has("noApiKey") ? "default" : "environment",
    apiKeyPresent: !query.has("noApiKey"),
  } as const;
  if (mode === "environment" && customEndpoint) {
    return {
      mode, custom: true, endpoint: customAddress, malformed: false, baseUrlOrigin: "environment",
      credentialVar: "ANTHROPIC_AUTH_TOKEN", credentialPresent: true, credentialOrigin: "environment", apiKeyPresent: true,
      shellOnly: [], ignored: [], note: null, keyLooksWrong: false,
    };
  }
  const ignored = mode === "anthropic" && customEndpoint ? ["ANTHROPIC_BASE_URL", "ANTHROPIC_AUTH_TOKEN"] : [];
  return {
    mode, custom: false, endpoint: null, malformed: false, baseUrlOrigin: "default",
    credentialVar: "ANTHROPIC_API_KEY", ...key, shellOnly: [], ignored,
    note: ignored.length
      ? `ANTHROPIC_BASE_URL (${customAddress}) and ANTHROPIC_AUTH_TOKEN from the environment are ignored; requests go to the official Anthropic endpoint (api.anthropic.com) using ANTHROPIC_API_KEY.`
      : null,
    keyLooksWrong,
  };
};
/** The storyboard's commands (fakeDrama.ts); its projects are the fake's. */
const drama = createFakeDrama(async (format, name) => Object.assign(await fake.createProject(name ?? "New video", null, format), { drama: true }), (dir, timelineJson) => fake.saveProject(dir, timelineJson, "auto"));
const fake = createFakeApi({
  mediaFail: names("mediaFail"),
  mediaPending: names("mediaPending"),
  mediaMs: query.has("mediaMs") ? Number(query.get("mediaMs")) : undefined,
  // P3: the model chosen in 偏好设置; ?noApiKey: the analyze dialog explains the missing key;
  // ?describeMs=4000: how long one fake description takes.
  understandingModel: () => prefs.get().stored.understandingModel as string | undefined,
  noApiKey: query.has("noApiKey"),
  brokenTemplate: query.has("brokenTemplate"),
  brokenScene: query.has("brokenScene"),
  endpoint: fakeEndpoint,
  describeMs: query.has("describeMs") ? Number(query.get("describeMs")) : undefined,
  // ?importStageMs=2000: how long each stage of the pretend video analysis takes.
  importStageMs: query.has("importStageMs") ? Number(query.get("importStageMs")) : undefined,
});
// ?resolveMs=600: how long the fake `resolve_timeline` takes (a newer call supersedes an older
// one, as the shell's lane does); ?resolveFail: it answers ok: false; ?noResolve: an older shell
// without the command (the editor falls back to saved lengths).
const resolveMs = query.has("resolveMs") ? Number(query.get("resolveMs")) : 30;
let resolveGeneration = 0;
const resolveTimeline = async (a: Args) => {
  const mine = ++resolveGeneration;
  await new Promise((r) => window.setTimeout(r, resolveMs));
  if (mine !== resolveGeneration) return { schema: "vimmer-resolve/1", ok: false, cancelled: true, superseded: true, errors: ["superseded by a newer resolve request"] };
  if (query.has("resolveFail")) return { schema: "vimmer-resolve/1", ok: false, errors: ["mocked shell: ?resolveFail"] };
  // ?realResolve: the dev server's real `vimmer resolve` (VIMMER_BIN), for timelines that name
  // files by path (the fake resolver does not follow clips: 随素材 scenes keep their saved length).
  if (query.has("realResolve")) {
    const res = await fetch("/__vimmer/resolve", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ timelineJson: a.args.timelineJson, mode: "fast" }) });
    if (mine !== resolveGeneration) return { schema: "vimmer-resolve/1", ok: false, cancelled: true, superseded: true, errors: ["superseded by a newer resolve request"] };
    return res.json();
  }
  const json = fakeResolution(a.args.timelineJson, synthesized) as FakeJson;
  background.observe(json);
  return json;
};

// ---- Background narration (desktop/src-tauri/src/synth.rs), pretend ------------------------------
// What the fake "synthesizes" lasts `?speechFactor=` (default 1.06) times the estimate: within the
// render's tolerance; `?speechFactor=1.6` is beyond it (the render then asks for a review).
// `?noBackground`: an older shell without the commands. `?synthMs=400`: per scene.
type FakeJson = { ok: true; measurements: { speech: Record<string, { ms: number; estimated: boolean; key: string }> }; resolved: unknown };
const speechFactor = query.has("speechFactor") ? Number(query.get("speechFactor")) : 1.06;
const synthMs = query.has("synthMs") ? Number(query.get("synthMs")) : 400;
const synthesized = new Map<string, number>();
const background = (() => {
  let enabled = true;
  let rendering = false;
  let wanted: { key: string; ms: number }[] = [];
  let due: number | undefined;
  let run: { keys: string[]; cancelled: boolean } | null = null;
  let status = { state: "idle", done: 0, total: 0, unavailable: 0 } as { state: string; done: number; total: number; unavailable: number; message?: string };
  const send = (next: typeof status) => {
    status = next;
    void emit("measure-progress", status);
  };
  const waiting = () => send({ state: enabled ? (rendering ? "paused" : "waiting") : "off", done: 0, total: wanted.length, unavailable: 0 });
  const start = async () => {
    due = undefined;
    if (!enabled || rendering || run || wanted.length === 0) return;
    const mine = { keys: wanted.map((w) => w.key), cancelled: false };
    run = mine;
    const items = [...wanted];
    send({ state: "running", done: 0, total: items.length, unavailable: 0 });
    for (const [i, w] of items.entries()) {
      await new Promise((r) => window.setTimeout(r, synthMs));
      if (mine.cancelled) return;
      synthesized.set(w.key, Math.round(w.ms * speechFactor));
      send({ state: "running", done: i + 1, total: items.length, unavailable: 0 });
    }
    run = null;
    wanted = wanted.filter((w) => !mine.keys.includes(w.key));
    send({ state: "done", done: items.length, total: items.length, unavailable: 0 });
  };
  return {
    observe(json: FakeJson) {
      const all = Object.values(json.measurements.speech);
      if (run && !run.keys.every((k) => all.some((m) => m.key === k))) {
        run.cancelled = true;
        run = null;
      }
      const pending = all.filter((m) => m.estimated && !synthesized.has(m.key)).map((m) => ({ key: m.key, ms: m.ms }));
      const same = pending.map((p) => p.key).join() === wanted.map((w) => w.key).join();
      wanted = pending;
      if (run) return;
      if (pending.length === 0) {
        if (due !== undefined) window.clearTimeout(due);
        due = undefined;
        if (status.state !== "done" && status.state !== "idle") send({ state: enabled ? "idle" : "off", done: 0, total: 0, unavailable: 0 });
        return;
      }
      if (!same || due === undefined) {
        if (due !== undefined) window.clearTimeout(due);
        due = window.setTimeout(() => void start(), 2000);
        waiting();
      }
    },
    view: () => ({ enabled, status }),
    setEnabled(on: boolean) {
      enabled = on;
      if (!on && run) {
        run.cancelled = true;
        run = null;
      }
      if (on && wanted.length) due = window.setTimeout(() => void start(), 250);
      waiting();
      return { enabled, status };
    },
    rendering(on: boolean) {
      rendering = on;
      if (on && run) {
        run.cancelled = true;
        run = null;
      }
      if (!on && wanted.length) due = window.setTimeout(() => void start(), 2000);
      waiting();
    },
  };
})();

/**
 * The pretend render's time: everything synthesized (the render makes what is missing, into the
 * same cache), compared with the editor's `seen` by the Rust rules (`fakeCompareSeen`).
 */
const renderTime = (timelineJson: string, seen: unknown) => {
  const before = fakeResolution(timelineJson, synthesized) as FakeJson;
  for (const m of Object.values(before.measurements.speech)) {
    if (m.estimated) synthesized.set(m.key, Math.round(m.ms * speechFactor));
  }
  const now = (fakeResolution(timelineJson, synthesized) as FakeJson).resolved as Parameters<typeof fakeCompareSeen>[1];
  return seen ? fakeCompareSeen(seen as Parameters<typeof fakeCompareSeen>[0], now) : { kind: "same" as const };
};
// 偏好设置, in memory (fake.ts).
const prefs = createFakePreferences();
const log: string[] = [];
/** The pretend render cache (`render_cache_info` and friends). */
let devCache = { dir: "/repo/remotion-renderer/public/generated/render-cache", entries: 12, bytes: 350 * 1024 ** 2, maxBytes: 4 * 1024 ** 3 };
(window as unknown as { __shellLog: string[] }).__shellLog = log;

const dialogOpen = (options: Args) => {
  // "Open folder…": a folder `vimmer template batch` wrote; ?openFolder=/some/dir picks another
  // (one that is not a project shows the message).
  if (options?.directory && options?.title === PROJECT_FOLDER_TITLE) return query.get("openFolder") || FAKE_CLI_FOLDER;
  if (options?.directory) return "/Users/you/Movies/Vimmer";
  // "Import a video…": a made-up 52 s lesson; ?longVideo: a made-up 35-minute course (in parts).
  if (options?.title === REFERENCE_VIDEO_TITLE) return query.has("longVideo") ? FAKE_LONG_VIDEO : FAKE_SHORT_VIDEO;
  const filter: string = options?.filters?.[0]?.name ?? "";
  if (filter === "Timeline JSON") return "/Users/you/old/product-demo.timeline.json";
  if (filter === "Text") return "/Users/you/notes/sea.txt";
  if (filter === "Video") return "/assets/clips/life-tone-4s.mp4";
  // The editor's own video picker (Background → Video clip, + video layer, Choose).
  if (filter === "Video clips") return "/assets/clips/life-tone-4s.mp4";
  if (options?.filters?.[0]?.name.startsWith("Pictures")) return ["/Users/you/shop.jpg", "/Users/you/walk.mp4", "/Users/you/sale.xlsx"];
  if (options?.multiple) return ["/assets/brand/logo.png", "/assets/clips/gradients-2s.mp4"];
  return "/assets/design.png";
};

// P3-2 / P3-3: the assistant's pretend answers and 按素材出片, canned (./fakeCut.ts). `?cutMs=`:
// the time of each step of a pretend cut; `?noAssistant`: the old "needs the desktop app" answer.
const cutRunner = fakeCutRunner((event, payload) => void emit(event, payload), query.has("cutMs") ? Number(query.get("cutMs")) : 700);
const projectFiles = (a: Args) => fake.listAssets(a.dir ?? a.args?.projectDir, "{}");

const aiOpen: unknown[] = [];
let aiLink = { apps: [{ id: "claude", here: true, connected: false }, { id: "chatgpt", here: false, connected: false }], settings: JSON.stringify({ mcpServers: { vimmer: { command: "/Applications/Vimmer Studio.app/Contents/MacOS/vimmer-desktop", args: ["mcp"] } } }, null, 2), problem: null };
const handlers: Record<string, (a: Args) => unknown> = {
  // Studio
  studio_settings: () => fake.settings(),
  set_projects_root: (a) => fake.setProjectsRoot(a.root),
  list_projects: () => fake.listProjects(),
  create_project: (a) => fake.createProject(a.name, a.lang, a.orientation),
  list_templates: () => fake.listTemplates(),
  propose_template: (a) => fake.proposeTemplate(a.dir),
  save_as_template: (a) => fake.saveAsTemplate(a.args.dir, a.args.choices),
  my_template_problems: () => fake.myTemplateProblems(),
  rename_my_template: (a) => fake.renameMyTemplate(a.id, a.name),
  trash_my_template: (a) => fake.trashMyTemplate(a.id),
  reveal_my_templates: (a) => fake.revealMyTemplates(a.id ?? undefined),
  create_from_template: (a) => fake.createFromTemplate(a.templateId, a.name, a.values, a.files),
  template_fill_estimate: (a) => fake.templateFillEstimate(a as never),
  template_fill: (a) => fake.templateFill(a as never),
  scene_library: (a) => fake.sceneLibrary(a.timelineJson, a.after ?? null),
  fill_scene_template: (a) => fake.fillSceneTemplate(a as never),
  propose_scene_save: (a) => fake.proposeSceneSave(a.dir, a.timelineJson, a.sceneId),
  save_scene_to_library: (a) => fake.saveSceneToLibrary(a.args),
  rename_my_scene: (a) => fake.renameMyScene(a.id, a.name),
  trash_my_scene: (a) => fake.trashMyScene(a.id),
  reveal_my_scenes: (a) => fake.revealMyScenes(a.id ?? undefined),
  open_project: (a) => fake.openProject(a.dir),
  open_project_folder: (a) => fake.openProjectFolder(a.path),
  save_project: (a) => fake.saveProject(a.dir, a.timelineJson, a.kind),
  project_history: (a) => fake.projectHistory(a.dir),
  read_version: (a) => fake.readVersion(a.dir, a.id),
  rename_project: async (a) => {
    const p = await fake.renameProject(a.dir, a.name);
    drama.moved(a.dir, p.dir);
    return p;
  },
  duplicate_project: (a) => fake.duplicateProject(a.dir),
  trash_project: (a) => fake.trashProject(a.dir),
  import_timeline: (a) => fake.importTimeline(a.path),
  export_timeline: (a) => fake.exportTimeline(a.dir, a.path, a.contents),
  reveal_path: () => null,
  reveal_sent_texts: () => null,
  // ?slowOpen=3000: how long a project's files take to read.
  list_assets: async (a) => {
    if (query.has("slowOpen")) await new Promise((r) => setTimeout(r, Number(query.get("slowOpen")) || 3000));
    return fake.listAssets(a.dir, a.timelineJson);
  },
  import_assets: (a) => fake.importAssets(a.dir, a.sources),
  photo_library: () => fake.libraryPhotos(),
  photo_library_add: (a) => fake.addLibraryPhoto(a.dir, a.id),
  music_library_add: (a) => fake.addLibrarySong(a.dir, a.id),
  stock_status: () => fake.stockStatus(),
  stock_search: (a) => fake.stockSearch(a.query as never),
  stock_import: (a) => fake.stockImport(a.dir, a.item as never),
  stock_open: (a) => fake.stockOpen(a.url),
  trash_asset: (a) => fake.trashAsset(a.dir, a.path, a.timelineJson),
  trash_unused_assets: (a) => fake.trashUnusedAssets(a.dir, a.timelineJson),
  rename_asset: (a) => fake.renameAsset(a.dir, a.id, a.name),
  replace_asset: (a) => fake.replaceAsset(a.dir, a.id, a.source),
  asset_ids: async (a) => {
    const assets = await fake.listAssets(a.dir, "{}");
    return (a.paths as string[]).map((p) => assets.find((x) => x.path === p)?.id ?? null);
  },
  ...(noMedia
    ? {}
    : {
        media_manifest: (a: Args) => fake.mediaManifest(a.dir),
        // P3 (docs/P3-接口约定.md section 3), canned.
        understanding_estimate: (a: Args) => fake.understandingEstimate(a.dir, a.ids),
        understanding_start: (a: Args) => fake.understandingStart(a.dir, a.ids),
        understanding_cancel: (a: Args) => fake.understandingCancel(a.job),
        transcribe_assets: (a: Args) => fake.transcribeAssets(a.dir, a.ids),
        media_derived: (a: Args) => fake.mediaDerived(a.file),
      }),
  list_renders: (a) => fake.listRenders(a.dir),
  trash_render: (a) => fake.trashRender(a.dir, a.id),
  add_existing_render: (a) => fake.addExistingRender(a.dir, a.source),
  generate_estimate: (a) => fake.estimate(a.args as GenerateArgs),
  start_generate: (a) => {
    if (!a.args.confirmed) throw new Error("Generating costs money: confirm the estimate first.");
    return fake.startGenerate(a.args as GenerateArgs);
  },
  cancel_generate: () => fake.cancelGenerate(),
  ...drama.commands,
  list_recipes: () => fake.listRecipes(),
  import_recipe: (a) => fake.importRecipe(a.path),
  recipe_read_start: (a) => fake.recipeRead(a.recipe, a.input),
  recipe_estimate: (a) => fake.recipeEstimate(a.args as RecipeMakeArgs),
  recipe_make_start: (a) => {
    if (!a.args.confirmed) throw new Error("The cost must be confirmed first.");
    return fake.recipeMake(a.args as RecipeMakeArgs);
  },
  recipe_cancel: () => fake.recipeCancel(),
  // Import a video (video_import.rs)
  video_import_start: (a) => fake.videoImportStart(a.path),
  video_import_cancel: () => fake.videoImportCancel(),
  video_import_remap: (a) => fake.videoImportRemap(a.review, a.scenes, a.template),
  video_import_model_preview: (a) => fake.videoImportModelPreview(a.review, a.edits),
  video_import_model_map: (a) => {
    // As the shell: refused without the confirm button's `confirmed`.
    if (!a.args?.confirmed) throw new Error("Nothing was sent: the request must be confirmed first.");
    log.push("video_import_model_map SENT");
    return fake.videoImportModelMap(a.args.review, a.args.edits, a.args.message);
  },
  video_import_create: (a) => fake.videoImportCreate(a.args),
  video_import_close: (a) => fake.videoImportClose(a.review),

  // 偏好设置 (prefs.rs). `?noPrefs`: an older shell without the commands.
  ...(query.has("noPrefs")
    ? {}
    : {
        get_preferences: () => prefs.get(),
        set_preferences: (a: Args) => {
          const before = prefs.backgroundNarration();
          const view = prefs.set(a.preferences);
          if (view.stored.backgroundNarration !== before) background.setEnabled(view.stored.backgroundNarration);
          return view;
        },
        preferences_status: async () => {
          const rows = await prefs.status();
          const e = fakeEndpoint();
          return rows.map((r: { id: string; hint: string | null }) =>
            r.id === "apiKey"
              ? { ...r, label: e.credentialVar, found: e.credentialPresent, origin: e.credentialOrigin, hint: e.credentialPresent ? null : r.hint }
              : r,
          );
        },
        endpoint_report: () => fakeEndpoint(),
        ai_key_state: (a: Args) => aiKeyState(a.baseUrl),
        ai_set_key: (a: Args) => {
          if (a.key.trim()) aiKeys.set(aiHost(a.baseUrl), a.key.trim());
          else aiKeys.delete(aiHost(a.baseUrl));
          return aiKeyState(a.baseUrl);
        },
        ai_models: async (a: Args) => (await fakeAsk(a.baseUrl), ["fake-large", "fake-small"]),
        ai_test: async (a: Args) => (await fakeAsk(a.baseUrl), a.model),
        endpoint_check: async () => {
          await new Promise((r) => window.setTimeout(r, 400));
          const state = query.get("endpointState") ?? "reachable";
          const endpoint = fakeEndpoint().endpoint ?? "api.anthropic.com:443";
          return { state, endpoint, detail: "" };
        },
      }),

  // The editor's own commands
  asset_root: () => "",
  import_asset: () => "assets/sample.png",
  render_defaults: () => ({ tts: "say", ttsFromEnv: false, chunkMs: 30000, preprocessJobs: 4, renderJobs: 2 }),
  check_before_render: () => ({ schema: "vimmer-check/1", summary: { errors: 0, warnings: 0, infos: 0 }, findings: [] }),
  cancel_render: () => true,
  // The render cache (P4): a pretend cache of 12 chunks.
  render_cache_info: () => ({ ...devCache }),
  clear_render_cache: () => {
    const freedBytes = devCache.bytes;
    devCache = { ...devCache, entries: 0, bytes: 0 };
    return { ...devCache, freedBytes };
  },
  set_render_cache_max: (a) => {
    devCache = { ...devCache, maxBytes: a.maxBytes == null ? 4 * 1024 ** 3 : Number(a.maxBytes) };
    return { ...devCache };
  },
  reveal_in_finder: () => null,
  read_project_file: (a) => (String(a.path).endsWith(".txt") ? "Why the sea is salty\n\nRain dissolves minerals out of rock." : JSON.stringify(sample)),
  write_project_file: () => null,
  ...(query.has("noResolve") ? {} : { resolve_timeline: resolveTimeline }),
  detect_beats: () => ({ ok: false, error: "Beat detection needs the desktop app." }),
  ai_link_pending: () => aiOpen.splice(0)[0] ?? null,
  ai_link_state: () => aiLink,
  ai_link_connect: (a) => (aiLink = { ...aiLink, apps: aiLink.apps.map((x) => (x.id === a.id ? { ...x, connected: a.on } : x)) }),
  // The real songs, straight from the dev server.
  music_library: async () => {
    const { tracks } = (await (await fetch("/assets/music/library/library.json")).json()) as { tracks: { file: string; moods: string[] }[] };
    return { ok: true, moods: [...new Set(tracks.flatMap((t) => t.moods))], main_moods: [], missing: [], tracks: tracks.map((t) => ({ ...t, source: `assets/music/library/${t.file}` })) };
  },
  music_pick: () => ({ ok: false, error: "The music library needs the desktop app." }),
  propose_edit: async (a) => {
    if (query.has("noAssistant") || !a.args.projectDir) return { ok: false, error: { kind: "helper", message: "The assistant needs the desktop app." } };
    await new Promise((r) => window.setTimeout(r, 600));
    return fakeProposeEdit(a.args, await projectFiles(a));
  },
  cut_from_media_estimate: async (a) => fakeCutEstimate(await projectFiles(a), a.args, query.has("noApiKey"), fakeEndpoint()),
  cut_from_media_start: async (a) => {
    if (!a.args.confirmed) throw new Error("This sends the files' descriptions to Claude and costs money: confirm the estimate first.");
    return cutRunner.start(await projectFiles(a), a.args);
  },
  cut_from_media_cancel: (a) => cutRunner.cancel(a.job),
  ...(query.has("noBackground")
    ? {}
    : {
        background_narration: () => background.view(),
        set_background_narration: (a: Args) => {
          prefs.set({ ...prefs.get().stored, backgroundNarration: !!a.enabled });
          return background.setEnabled(!!a.enabled);
        },
      }),
  // A pretend render: progress, then a finished event like a real project render's. With `seen`
  // it measures first and may stop for a review (`?speechFactor=1.6`) or note small changes.
  // Paid voices: a key is "set"; nothing is cached, so every Azure scene counts (?noAzureKey: no key).
  paid_voices: () => ({ azure: !query.has("noAzureKey"), region: "japaneast", voices: AZURE_VOICES, usdPerMillionChars: AZURE_USD_PER_MILLION, freeCharsPerMonth: AZURE_FREE_CHARS }),
  paid_narration_estimate: (a) => fakePaidEstimate(String(a.timelineJson), (a.sceneIds as string[] | null) ?? null),
  start_render: (a) => {
    const { projectDir, output, timelineJson, seen } = a.args as { projectDir?: string; output?: string; timelineJson: string; seen?: unknown };
    log.push(`start_render seen=${seen ? "yes" : "no"}`);
    const step = (ms: number, run: () => void) => window.setTimeout(run, ms);
    background.rendering(true);
    const time = renderTime(timelineJson, seen);
    step(150, () => void emit("render-progress", { kind: "stage", name: "Narrating" }));
    if (time.kind === "review") {
      step(500, () => {
        background.rendering(false);
        void emit("render-needs-review", time.review);
        void emit("render-finished", {
          ok: false, cancelled: false, output: null, needsReview: time.review,
          error: "The measured length differs from the preview, so nothing was rendered: confirm the new length, then render again",
        });
      });
      return null;
    }
    const timeChanges = time.kind === "adjusted" ? { timeChanges: time.changes } : {};
    step(1800, () => background.rendering(false));
    step(200, () => void emit("render-progress", { kind: "stage", name: "Preparing images" }));
    step(600, () => void emit("render-progress", { kind: "chunks", done: 0, total: 1, reused: 0 }));
    step(1400, () => void emit("render-progress", { kind: "chunks", done: 1, total: 1, reused: 0 }));
    step(1800, async () => {
      if (!projectDir) return void emit("render-finished", { ok: true, cancelled: false, output: output ?? "/fake/out.mp4", error: null, chunks: { reused: 0, rendered: 1 }, ...timeChanges });
      const changed = await fake.addExistingRender(projectDir, "/assets/clips/counter-6s.mp4");
      const newest = changed.renders[0];
      void emit("render-finished", {
        ok: true, cancelled: false, output: newest.path, error: null,
        render: { ...newest, imported: false }, project: changed.project, notes: [], chunks: { reused: 0, rendered: 1 }, ...timeChanges,
      });
    });
    return null;
  },

  // Plugins
  "plugin:dialog|open": (a) => dialogOpen(a.options),
  "plugin:dialog|save": (a) => a.options?.defaultPath ? `/Users/you/Desktop/${String(a.options.defaultPath).split("/").pop()}` : "/Users/you/Desktop/out.mp4",
  "plugin:dialog|ask": (a) => window.confirm(a.message),
  "plugin:dialog|confirm": (a) => window.confirm(a.message),
  "plugin:dialog|message": () => true,
};

mockWindows("main");
mockIPC(
  (cmd, payload) => {
    const handler = handlers[cmd];
    log.push(cmd);
    if (handler) return handler((payload ?? {}) as Args);
    // Window titles, close guards and the like: nothing to do in a browser tab.
    if (cmd.startsWith("plugin:")) return null;
    throw new Error(`The mocked shell has no command ${cmd}`);
  },
  { shouldMockEvents: true },
);
// Files dropped from Finder: window.dispatchEvent(new CustomEvent("vimmer-drop", { detail: ["/a.png"] })).
// What an AI app asks for: `ai-open` {dir, page}, `ai-changed` {dir}.
window.addEventListener("vimmer-ai", (e) => {
  const { event, ...what } = (e as CustomEvent<{ event: string }>).detail;
  if (event === "ai-open") aiOpen.push(what);
  void emit(event, what);
});
window.addEventListener("vimmer-drop", (e) => void emit("tauri://drag-drop", { paths: (e as CustomEvent<string[]>).detail, position: { x: 0, y: 0 } }));
// Files are served by the dev server from the renderer's public folder.
const internals = (window as unknown as { __TAURI_INTERNALS__: { convertFileSrc: (path: string) => string } }).__TAURI_INTERNALS__;
// (A scene template's own files, `assets/scene-library/…`, are served there from the library: vite.config.ts.)
// A picture that is already a URL (the mock's stock and built-in photos) stays as it is.
internals.convertFileSrc = (path) => /^https?:/.test(path) ? path : path.replace(/^.*?\/(assets|generated)\//, "/$1/");

// The fake reports a generation through its own listeners; the app listens to Tauri events.
void fake.onGenerate(
  (p) => void emit("generate-progress", p),
  (f) => void emit("generate-finished", f),
);

// Making from a recipe, as the shell's events.
void fake.onRecipe({
  progress: (p) => void emit("recipe-progress", p),
  read: (r) => void emit("recipe-read", r),
  finished: (f) => void emit("recipe-finished", f),
});

// Importing a video, as the shell's events.
void fake.onVideoImport({
  progress: (p) => void emit("video-import-progress", p),
  analysed: (a) => void emit("video-import-analysed", a),
});

// The fake's derived-media progress, as the shell's `media-progress` event.
void fake.onMediaProgress((p) => void emit("media-progress", p));
// P3: description progress and finished transcripts, as the shell's events.
void fake.onUnderstandingProgress((p) => void emit("understanding-progress", p));
void fake.onTranscriptProgress((p) => void emit("transcript-progress", p));

// Only now load the app: it asks "am I in the desktop shell?" as it starts.
void Promise.all([import("react-dom/client"), import("../App"), import("../styles.css")]).then(([dom, app]) => {
  dom.createRoot(document.getElementById("root")!).render(<app.App />);
});
