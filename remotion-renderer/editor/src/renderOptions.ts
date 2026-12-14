// Render panel options and the pre-render check, as plain data and pure functions (no Tauri,
// no React), so they can be tested with node. Only type imports here.
import type { TimelineSettings, VideoTimeline } from "../../src/types/timeline";
import type { Selection } from "./model";

export type TtsName = "say" | "kokoro" | "azure";
export type AutoSubtitlesMode = "off" | "on" | "all";

/**
 * What the panel remembers per project in local storage: choices about this machine and this
 * render only. The choices that change the video (engine, default voices, auto-subtitles, word
 * timing, recognition language) live in the timeline's `settings` (design B.4), see below.
 */
export type RenderOptions = {
  chunkMs: number | null;
  preprocessJobs: number | null;
  renderJobs: number | null;
  /** 「必须带数字人」: stop when an avatar clip is missing (`--avatar require`). */
  requireAvatar: boolean;
};

// Mirrors `RenderDefaults` in desktop/src-tauri/src/render.rs.
export type RenderDefaults = {
  tts: TtsName;
  ttsFromEnv: boolean;
  chunkMs: number;
  preprocessJobs: number;
  renderJobs: number;
};

/** Used until the desktop shell answers (and in the browser). Same values as the CLI. */
export const FALLBACK_DEFAULTS: RenderDefaults = { tts: "kokoro", ttsFromEnv: false, chunkMs: 30_000, preprocessJobs: 4, renderJobs: 2 };

/** The CLI without flags. */
export const DEFAULT_OPTIONS: RenderOptions = {
  chunkMs: null,
  preprocessJobs: null,
  renderJobs: null,
  requireAvatar: false,
};

export const AUTO_SUBTITLE_MODES: { value: AutoSubtitlesMode; label: string; help: string }[] = [
  { value: "off", label: "Off", help: "Only the subtitles already in the timeline (they still get word timing)." },
  { value: "on", label: "On", help: "Adds subtitles for narration that is not already shown on screen as text." },
  { value: "all", label: "All", help: "Subtitles every narrated scene, even when its text is on screen (captions)." },
];

/** The engines to offer: `say` is macOS's own narrator, so Windows does not list it (the same
 * check as platform.ts's isWindows, inline: this file has no runtime imports). */
const isWindows = typeof navigator !== "undefined" && /Windows/i.test(navigator.userAgent);
export const TTS_ENGINES: { value: TtsName; label: string }[] = [
  { value: "kokoro", label: "Kokoro (on-device neural network, default)" },
  { value: "say", label: "say (older macOS voices, used for all scenes)" },
  { value: "azure", label: "Azure (paid neural voices with speaking styles; asks before it spends)" },
].filter((e) => !(isWindows && e.value === "say")) as { value: TtsName; label: string }[];

/**
 * What `start_render` receives as `options`; mirrors `PanelOptions` in render.rs. Only machine
 * choices: the engine and subtitle choices travel in the timeline's `settings`, so the render
 * reads them from there (a panel value would override the timeline). `avatarOff`: this one render
 * without the avatar (「不带数字人渲染」). The avatar mode is sent only when it is not the default
 * `show`.
 */
export const toPanelArgs = (o: RenderOptions, avatarOff = false, allowPaidVoices = false) => ({
  chunkMs: o.chunkMs,
  preprocessJobs: o.preprocessJobs,
  renderJobs: o.renderJobs,
  ...(avatarOff ? { avatar: "off" } : o.requireAvatar ? { avatar: "require" } : {}),
  // The user agreed to the cost of the paid (Azure) clips this render makes (paidGate.ts).
  ...(allowPaidVoices ? { allowPaidVoices: true } : {}),
});

// Remembered per project in local storage, keyed by the project's path ("untitled" before it
// is saved). Not in the timeline file: these are choices about this machine's render (how many
// cores, whether to insist on the avatar).
const KEY_PREFIX = "vimmer-render-options:";
export const optionsKey = (path: string | null): string => KEY_PREFIX + (path ?? "untitled");

type Store = Pick<Storage, "getItem" | "setItem">;

const count = (v: unknown, min: number): number | null =>
  typeof v === "number" && Number.isFinite(v) && v >= min ? Math.round(v) : null;

const parseEntry = (raw: string | null): Record<string, unknown> => {
  try {
    const parsed: unknown = raw ? JSON.parse(raw) : {};
    if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) return parsed as Record<string, unknown>;
  } catch {
    /* corrupt entry: defaults */
  }
  return {};
};

/** Reads stored options, keeping only valid values (anything else falls back to the default). */
export const parseOptions = (raw: string | null): RenderOptions => {
  const v = parseEntry(raw);
  return {
    chunkMs: count(v.chunkMs, 1000),
    preprocessJobs: count(v.preprocessJobs, 1),
    renderJobs: count(v.renderJobs, 1),
    requireAvatar: v.requireAvatar === true,
  };
};

export const loadOptions = (store: Store | null, path: string | null): RenderOptions => {
  try {
    return parseOptions(store?.getItem(optionsKey(path)) ?? null);
  } catch {
    return { ...DEFAULT_OPTIONS };
  }
};

/** Whether `path` has remembered options (a project opened for the first time has none). */
export const hasOptions = (store: Store | null, path: string | null): boolean => {
  try {
    return store?.getItem(optionsKey(path)) != null;
  } catch {
    return false;
  }
};

/**
 * Remembers the machine options. Other keys of the entry (the old per-project engine and subtitle
 * choices, until they are migrated into the timeline) are kept.
 */
export const saveOptions = (store: Store | null, path: string | null, o: RenderOptions): void => {
  try {
    const entry = parseEntry(store?.getItem(optionsKey(path)) ?? null);
    store?.setItem(optionsKey(path), JSON.stringify({ ...entry, ...o }));
  } catch {
    /* storage unavailable: the choice lasts for this session only */
  }
};

// ---- Settings that change the video: in the timeline (design B.4) ----

/** The four choices older versions kept in local storage (`vimmer-render-options:<path>`). */
const LEGACY_KEYS = ["tts", "autoSubtitles", "wordSubtitles", "whisperLanguage"] as const;

/**
 * The engine and subtitle choices an older version remembered for this file, as timeline
 * `settings`, keeping only values that differ from the default (unset engine, auto-subtitles
 * off, word timing on, guessed language). `null`: nothing to carry over.
 */
export const legacySettings = (raw: string | null): TimelineSettings | null => {
  const v = parseEntry(raw);
  const out: TimelineSettings = {};
  if (v.tts === "say" || v.tts === "kokoro") out.tts = { engine: v.tts };
  const subs: NonNullable<TimelineSettings["subtitles"]> = {};
  if (v.autoSubtitles === "on" || v.autoSubtitles === "all") subs.auto = v.autoSubtitles;
  if (v.wordSubtitles === false) subs.word_timing = false;
  if (typeof v.whisperLanguage === "string" && v.whisperLanguage.trim()) subs.language = v.whisperLanguage.trim();
  if (Object.keys(subs).length) out.subtitles = subs;
  return Object.keys(out).length ? out : null;
};

export const loadLegacySettings = (store: Store | null, path: string | null): TimelineSettings | null => {
  try {
    return legacySettings(store?.getItem(optionsKey(path)) ?? null);
  } catch {
    return null;
  }
};

/** Forgets the old engine and subtitle choices of `path` (they are in the timeline now). */
export const dropLegacySettings = (store: Store | null, path: string | null): void => {
  try {
    const raw = store?.getItem(optionsKey(path)) ?? null;
    if (raw == null) return;
    const entry = parseEntry(raw);
    for (const k of LEGACY_KEYS) delete entry[k];
    store?.setItem(optionsKey(path), JSON.stringify(entry));
  } catch {
    /* storage unavailable */
  }
};

/**
 * The settings a document is rendered, resolved and checked with: its own; or, while it has
 * none, the ones an older version remembered for this file (`offered`), so what the panel shows
 * is what the render does. They are written into the timeline only on the first change in the
 * panel (opening a file never changes it).
 */
export const settingsInUse = (t: VideoTimeline, offered: TimelineSettings | null): TimelineSettings | undefined =>
  t.settings ?? offered ?? undefined;

/** The timeline as sent to the desktop shell or dev server: with the settings in use. */
export const withSettingsInUse = (t: VideoTimeline, offered: TimelineSettings | null): VideoTimeline =>
  !t.settings && offered ? { ...t, settings: offered } : t;

/** The engine the render will use: the settings', else the machine's default ($VIMMER_TTS, else Kokoro). */
export const engineInUse = (s: TimelineSettings | undefined, d: RenderDefaults): TtsName => s?.tts?.engine ?? d.tts;

/** What the panel shows for each setting (the default where the settings say nothing). */
export type SettingsView = {
  engine: TtsName;
  /** Whether the engine is set in the timeline (else: the machine's default). */
  engineSet: boolean;
  voices: { zh?: string; en?: string; ja?: string };
  /** Azure voices' pace, percent (0: their own). */
  rate: number;
  autoSubtitles: AutoSubtitlesMode;
  wordSubtitles: boolean;
  whisperLanguage: string;
};

export const settingsView = (s: TimelineSettings | undefined, d: RenderDefaults): SettingsView => ({
  engine: engineInUse(s, d),
  engineSet: !!s?.tts?.engine,
  voices: { ...(s?.tts?.voices ?? {}) },
  rate: s?.tts?.rate ?? 0,
  autoSubtitles: s?.subtitles?.auto ?? "off",
  wordSubtitles: s?.subtitles?.word_timing ?? true,
  whisperLanguage: s?.subtitles?.language ?? "",
});

/** A change made in the panel. `null` / empty string clears the field (back to the default). */
export type SettingsPatch = {
  engine?: TtsName | null;
  voice?: { lang: "zh" | "en" | "ja"; voice: string | null };
  /** Azure voices' pace, percent; 0 or null: their own. */
  rate?: number | null;
  autoSubtitles?: AutoSubtitlesMode;
  wordSubtitles?: boolean;
  whisperLanguage?: string;
};

/**
 * `base` with `patch` applied; parts left empty are removed, and `undefined` when nothing is left
 * (a timeline without settings, as before). Values chosen in the panel are written as chosen, so
 * the project renders the same on any machine.
 */
export const patchSettings = (base: TimelineSettings | undefined, patch: SettingsPatch): TimelineSettings | undefined => {
  const tts = { ...(base?.tts ?? {}) };
  const voices = { ...(base?.tts?.voices ?? {}) };
  const subs = { ...(base?.subtitles ?? {}) };
  if (patch.engine !== undefined) {
    if (patch.engine) tts.engine = patch.engine;
    else delete tts.engine;
  }
  if (patch.rate !== undefined) {
    if (patch.rate) tts.rate = patch.rate;
    else delete tts.rate;
  }
  if (patch.voice) {
    const v = patch.voice.voice?.trim();
    if (v) voices[patch.voice.lang] = v;
    else delete voices[patch.voice.lang];
  }
  if (patch.autoSubtitles !== undefined) subs.auto = patch.autoSubtitles;
  if (patch.wordSubtitles !== undefined) subs.word_timing = patch.wordSubtitles;
  if (patch.whisperLanguage !== undefined) {
    const l = patch.whisperLanguage.trim();
    if (l) subs.language = l;
    else delete subs.language;
  }
  if (Object.keys(voices).length) tts.voices = voices;
  else delete tts.voices;
  const out: TimelineSettings = {};
  if (Object.keys(tts).length) out.tts = tts;
  if (Object.keys(subs).length) out.subtitles = subs;
  return Object.keys(out).length ? out : undefined;
};

// ---- Pre-render check: mirrors the `vimmer-check/1` JSON report ----

export type Severity = "error" | "warning" | "info";

export type CheckFinding = {
  severity: Severity;
  code: string;
  scene_id?: string;
  cue_index?: number;
  time_ms?: number;
  message: string;
  suggestion: { text: string; path?: string; value?: unknown };
};

export type CheckReport = {
  schema: string;
  summary: { errors: number; warnings: number; infos: number };
  findings: CheckFinding[];
};

/** The check as the panel shows it. `key` says which timeline (with its settings) it was run for. */
export type CheckView =
  | { status: "idle" }
  | { status: "running"; key: string }
  | { status: "done"; key: string; report: CheckReport }
  | { status: "failed"; key: string; error: string };

export const checkKey = (timelineJson: string): string => timelineJson;

/** Whether a Render click must be confirmed with "Render anyway". Only errors block. */
export const blocksRender = (report: CheckReport): boolean => report.findings.some((f) => f.severity === "error");

const RANK: Record<Severity, number> = { error: 0, warning: 1, info: 2 };

/** Errors first, then warnings, then info; the report's own order (timeline order) within each. */
export const sortFindings = (findings: CheckFinding[]): CheckFinding[] =>
  findings.map((f, i) => ({ f, i })).sort((a, b) => RANK[a.f.severity] - RANK[b.f.severity] || a.i - b.i).map(({ f }) => f);

/** "2 errors · 1 warning · 3 info", or "No problems found". */
export const summaryText = (r: CheckReport): string => {
  const parts: string[] = [];
  const { errors, warnings, infos } = r.summary;
  if (errors) parts.push(`${errors} error${errors > 1 ? "s" : ""}`);
  if (warnings) parts.push(`${warnings} warning${warnings > 1 ? "s" : ""}`);
  if (infos) parts.push(`${infos} info`);
  return parts.length ? parts.join(" · ") : "No problems found";
};

/** Splits an RFC 6901 JSON pointer into its tokens. */
export const pointerTokens = (pointer: string): string[] =>
  pointer === "" ? [] : pointer.replace(/^\//, "").split("/").map((t) => t.replace(/~1/g, "/").replace(/~0/g, "~"));

const index = (token: string | undefined): number | null => (token !== undefined && /^\d+$/.test(token) ? Number(token) : null);

/**
 * The editor selection a finding is about, using the editor's existing `Selection`: the fix's
 * JSON pointer first (a layer, keyframe, scene, cue or the music), then the finding's scene id
 * or cue index. `null` when it names nothing the editor can select (the brand, say).
 */
export const findingSelection = (f: CheckFinding, t: VideoTimeline): Selection | null => {
  const tokens = f.suggestion.path ? pointerTokens(f.suggestion.path) : [];
  const [root, a, kind, b, sub, c] = tokens;
  if (root === "scenes") {
    const sceneIndex = index(a);
    const scene = sceneIndex === null ? undefined : t.scenes[sceneIndex];
    if (scene && sceneIndex !== null) {
      const i = index(b);
      if (kind === "layers" && i !== null && scene.layers?.[i]) {
        // A layer keyframe (`/scenes/s/layers/l/keyframes/k`) selects that keyframe in its layer.
        const k = sub === "keyframes" ? index(c) : null;
        return k !== null && scene.layers[i].keyframes?.[k]
          ? { kind: "layer", sceneIndex, index: i, keyframe: k }
          : { kind: "layer", sceneIndex, index: i };
      }
      if (kind === "keyframes" && i !== null && scene.keyframes?.[i]) return { kind: "keyframe", sceneIndex, index: i };
      return { kind: "scene", index: sceneIndex };
    }
  }
  if (root === "subtitles") {
    const i = index(a);
    if (i !== null && t.subtitles[i]) return { kind: "subtitle", index: i };
  }
  if (root === "music" && t.music) return { kind: "music" };
  if (f.cue_index !== undefined && t.subtitles[f.cue_index]) return { kind: "subtitle", index: f.cue_index };
  if (f.scene_id !== undefined) {
    const i = t.scenes.findIndex((s) => s.id === f.scene_id);
    if (i >= 0) return { kind: "scene", index: i };
  }
  return null;
};
