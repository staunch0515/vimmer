import assert from "node:assert/strict";
import { test } from "node:test";
import {
  DEFAULT_OPTIONS,
  FALLBACK_DEFAULTS,
  blocksRender,
  dropLegacySettings,
  engineInUse,
  findingSelection,
  hasOptions,
  legacySettings,
  loadLegacySettings,
  loadOptions,
  optionsKey,
  parseOptions,
  patchSettings,
  pointerTokens,
  saveOptions,
  settingsInUse,
  settingsView,
  TTS_ENGINES,
  sortFindings,
  summaryText,
  toPanelArgs,
  withSettingsInUse,
  type CheckFinding,
  type CheckReport,
} from "../editor/src/renderOptions.ts";
import "./support/tsx.mjs";

const { reducer } = await import("../editor/src/state.ts");
const initialState = (t: VideoTimeline) => reducer({} as Parameters<typeof reducer>[0], { type: "load", timeline: t });
import type { VideoTimeline } from "../src/types/timeline.ts";

const timeline = {
  fps: 30,
  resolution: { width: 1920, height: 1080 },
  scenes: [
    { id: "intro", duration_ms: 3000 },
    { id: "body", duration_ms: 4000, layers: [{ id: "t" }, { id: "u", keyframes: [{ at_ms: 0 }, { at_ms: 500 }] }], keyframes: [{ at_ms: 0 }] },
  ],
  subtitles: [{ start_ms: 0, end_ms: 1000, text: "hi" }],
  music: { source: "a.mp3" },
} as unknown as VideoTimeline;

const finding = (severity: CheckFinding["severity"], path?: string, extra: Partial<CheckFinding> = {}): CheckFinding => ({
  severity,
  code: "x.y",
  message: "m",
  suggestion: { text: "fix it", ...(path !== undefined ? { path } : {}) },
  ...extra,
});

const report = (findings: CheckFinding[]): CheckReport => ({
  schema: "vimmer-check/1",
  summary: {
    errors: findings.filter((f) => f.severity === "error").length,
    warnings: findings.filter((f) => f.severity === "warning").length,
    infos: findings.filter((f) => f.severity === "info").length,
  },
  findings,
});

test("a finding's pointer selects the layer, keyframe, scene, cue or music", () => {
  const sel = (path: string) => findingSelection(finding("error", path), timeline);
  assert.deepEqual(sel("/scenes/1/layers/1/x"), { kind: "layer", sceneIndex: 1, index: 1 });
  // A layer without that keyframe: the layer. A layer keyframe: that keyframe.
  assert.deepEqual(sel("/scenes/1/layers/0/keyframes/0/at_ms"), { kind: "layer", sceneIndex: 1, index: 0 });
  assert.deepEqual(sel("/scenes/1/layers/1/keyframes/1/at_ms"), { kind: "layer", sceneIndex: 1, index: 1, keyframe: 1 });
  assert.deepEqual(sel("/scenes/1/layers/1/keyframes/7"), { kind: "layer", sceneIndex: 1, index: 1 });
  assert.deepEqual(sel("/scenes/1/keyframes/0"), { kind: "keyframe", sceneIndex: 1, index: 0 });
  assert.deepEqual(sel("/scenes/0/duration_ms"), { kind: "scene", index: 0 });
  assert.deepEqual(sel("/scenes/1/template/params/title"), { kind: "scene", index: 1 });
  assert.deepEqual(sel("/scenes/1/layers/9/x"), { kind: "scene", index: 1 }, "a missing layer falls back to its scene");
  assert.deepEqual(sel("/subtitles/0/text"), { kind: "subtitle", index: 0 });
  assert.deepEqual(sel("/subtitles/0"), { kind: "subtitle", index: 0 });
  assert.deepEqual(sel("/music/volume"), { kind: "music" });
  assert.equal(sel("/brand/colors/accent"), null);
  assert.equal(sel("/scenes/7/duration_ms"), null);
});

test("without a pointer, the scene id or cue index decides", () => {
  assert.deepEqual(findingSelection(finding("warning", undefined, { scene_id: "body" }), timeline), { kind: "scene", index: 1 });
  assert.deepEqual(findingSelection(finding("warning", undefined, { cue_index: 0 }), timeline), { kind: "subtitle", index: 0 });
  assert.equal(findingSelection(finding("info", undefined, { scene_id: "gone" }), timeline), null);
  assert.equal(findingSelection(finding("info"), timeline), null);
});

test("pointer tokens are unescaped", () => {
  assert.deepEqual(pointerTokens("/a~1b/c~0d"), ["a/b", "c~d"]);
  assert.deepEqual(pointerTokens(""), []);
});

test("only errors block the render", () => {
  assert.equal(blocksRender(report([finding("warning"), finding("info")])), false);
  assert.equal(blocksRender(report([finding("info"), finding("error")])), true);
  assert.equal(blocksRender(report([])), false);
});

test("findings list errors first, keeping the report's order within a severity", () => {
  const a = finding("info", "/a");
  const b = finding("error", "/b");
  const c = finding("warning", "/c");
  const d = finding("error", "/d");
  assert.deepEqual(sortFindings([a, b, c, d]).map((f) => f.suggestion.path), ["/b", "/d", "/c", "/a"]);
  assert.equal(summaryText(report([a, b, c, d])), "2 errors · 1 warning · 1 info");
  assert.equal(summaryText(report([])), "No problems found");
});

test("machine options are remembered per project and bad stored values fall back", () => {
  const map = new Map<string, string>();
  const store = { getItem: (k: string) => map.get(k) ?? null, setItem: (k: string, v: string) => void map.set(k, v) };
  assert.deepEqual(loadOptions(store, "/p/a.json"), DEFAULT_OPTIONS);
  saveOptions(store, "/p/a.json", { ...DEFAULT_OPTIONS, renderJobs: 3, requireAvatar: true });
  assert.equal(loadOptions(store, "/p/a.json").renderJobs, 3);
  assert.equal(loadOptions(store, "/p/b.json").renderJobs, null, "another project keeps its own");
  assert.ok(map.has(optionsKey("/p/a.json")));
  assert.equal(hasOptions(store, "/p/a.json"), true);
  assert.equal(hasOptions(store, "/p/b.json"), false);
  assert.equal(hasOptions(null, null), false);
  assert.deepEqual(parseOptions('{"chunkMs":5,"renderJobs":0,"preprocessJobs":"2","requireAvatar":"yes"}'), DEFAULT_OPTIONS);
  assert.deepEqual(parseOptions("not json"), DEFAULT_OPTIONS);
  assert.deepEqual(parseOptions("[1]"), DEFAULT_OPTIONS);
  assert.deepEqual(loadOptions(null, null), DEFAULT_OPTIONS);
});

test("the panel sends only machine options: the engine and subtitles travel in the timeline", () => {
  assert.deepEqual(toPanelArgs(DEFAULT_OPTIONS), { chunkMs: null, preprocessJobs: null, renderJobs: null });
  const args = toPanelArgs({ ...DEFAULT_OPTIONS, chunkMs: 5000 }) as Record<string, unknown>;
  for (const k of ["tts", "autoSubtitles", "wordSubtitles", "whisperLanguage"]) assert.equal(k in args, false, k);
  assert.equal(args.chunkMs, 5000);
});

// ---- Design B.4: settings in the timeline, migration from local storage ----

const memStore = (init: Record<string, unknown> = {}) => {
  const map = new Map<string, string>(Object.entries(init).map(([k, v]) => [k, JSON.stringify(v)]));
  return { map, getItem: (k: string) => map.get(k) ?? null, setItem: (k: string, v: string) => void map.set(k, v) };
};

test("old stored choices become settings, non-default values only", () => {
  assert.equal(legacySettings(null), null);
  assert.equal(legacySettings("garbage"), null);
  // An old entry with only defaults (what a fresh panel saved): nothing to carry over.
  assert.equal(
    legacySettings(JSON.stringify({ tts: null, autoSubtitles: "off", wordSubtitles: true, chunkMs: null, whisperLanguage: "", requireAvatar: false })),
    null,
  );
  assert.deepEqual(
    legacySettings(JSON.stringify({ tts: "say", autoSubtitles: "all", wordSubtitles: false, whisperLanguage: " ja ", chunkMs: 9000 })),
    { tts: { engine: "say" }, subtitles: { auto: "all", word_timing: false, language: "ja" } },
  );
  assert.deepEqual(legacySettings(JSON.stringify({ tts: "kokoro" })), { tts: { engine: "kokoro" } }, "an explicit engine is a choice");
  assert.equal(legacySettings(JSON.stringify({ tts: "espeak", autoSubtitles: "some" })), null);
});

test("migration: offered while the timeline has none, written on the first change, then forgotten", () => {
  const key = optionsKey("/p/a.json");
  const store = memStore({ [key]: { tts: "say", autoSubtitles: "on", wordSubtitles: true, renderJobs: 3, requireAvatar: true } });
  const plain = { ...timeline } as VideoTimeline;
  const offered = loadLegacySettings(store, "/p/a.json");
  assert.deepEqual(offered, { tts: { engine: "say" }, subtitles: { auto: "on" } });

  // Opening: the document is untouched; the render, resolution and check get the offer.
  const inUse = settingsInUse(plain, offered);
  assert.equal(plain.settings, undefined);
  assert.deepEqual(withSettingsInUse(plain, offered).settings, offered);
  assert.equal(withSettingsInUse(plain, null), plain, "nothing offered: the very same timeline");
  assert.equal(engineInUse(inUse, { ...FALLBACK_DEFAULTS, tts: "kokoro" }), "say");
  assert.deepEqual(settingsView(inUse, FALLBACK_DEFAULTS), {
    engine: "say",
    engineSet: true,
    voices: {},
    rate: 0,
    autoSubtitles: "on",
    wordSubtitles: true,
    whisperLanguage: "",
  });

  // Saving machine options keeps the old keys until they are migrated.
  saveOptions(store, "/p/a.json", { ...DEFAULT_OPTIONS, renderJobs: 4 });
  assert.deepEqual(loadLegacySettings(store, "/p/a.json"), offered);

  // The first change: the offer plus the change is what the timeline gets; the old keys go.
  const written = patchSettings(inUse, { wordSubtitles: false });
  assert.deepEqual(written, { tts: { engine: "say" }, subtitles: { auto: "on", word_timing: false } });
  dropLegacySettings(store, "/p/a.json");
  assert.equal(loadLegacySettings(store, "/p/a.json"), null);
  assert.deepEqual(JSON.parse(store.map.get(key)!), { renderJobs: 4, requireAvatar: false, chunkMs: null, preprocessJobs: null });

  // A timeline with settings ignores anything stored.
  const own = { ...plain, settings: { subtitles: { auto: "all" as const } } };
  assert.deepEqual(settingsInUse(own, offered), { subtitles: { auto: "all" } });
  assert.equal(withSettingsInUse(own, offered), own);
});

test("panel changes write settings; clearing everything removes them", () => {
  assert.equal(patchSettings(undefined, {}), undefined);
  let s = patchSettings(undefined, { engine: "kokoro" });
  assert.deepEqual(s, { tts: { engine: "kokoro" } });
  s = patchSettings(s, { voice: { lang: "zh", voice: "zm_010" } });
  s = patchSettings(s, { voice: { lang: "en", voice: " " } });
  assert.deepEqual(s, { tts: { engine: "kokoro", voices: { zh: "zm_010" } } });
  s = patchSettings(s, { autoSubtitles: "off", whisperLanguage: " zh " });
  assert.deepEqual(s, { tts: { engine: "kokoro", voices: { zh: "zm_010" } }, subtitles: { auto: "off", language: "zh" } });
  s = patchSettings(s, { voice: { lang: "zh", voice: null }, engine: null, whisperLanguage: "" });
  assert.deepEqual(s, { subtitles: { auto: "off" } });
  // Defaults where the settings say nothing; the machine's engine when none is set.
  assert.deepEqual(settingsView(undefined, { ...FALLBACK_DEFAULTS, tts: "say", ttsFromEnv: true }), {
    engine: "say",
    engineSet: false,
    voices: {},
    rate: 0,
    autoSubtitles: "off",
    wordSubtitles: true,
    whisperLanguage: "",
  });
});

test("the settings are one undoable edit, and removing them leaves no key", () => {
  let st = reducer(initialState(timeline), { type: "setSettings", settings: { tts: { engine: "say" } } });
  assert.deepEqual(st.timeline.settings, { tts: { engine: "say" } });
  assert.equal(st.history.length, 1);
  st = reducer(st, { type: "undo" });
  assert.equal("settings" in st.timeline, false);
  st = reducer(st, { type: "redo" });
  st = reducer(st, { type: "setSettings", settings: undefined });
  assert.equal("settings" in st.timeline, false);
});

test("the Azure engine and pace are settings like the others", () => {
  let s = patchSettings(undefined, { engine: "azure", rate: 10, voice: { lang: "zh", voice: "zh-CN-YunxiNeural:narration-relaxed" } });
  assert.deepEqual(s, { tts: { engine: "azure", rate: 10, voices: { zh: "zh-CN-YunxiNeural:narration-relaxed" } } });
  assert.equal(settingsView(s, FALLBACK_DEFAULTS).rate, 10);
  s = patchSettings(s, { rate: 0 });
  assert.deepEqual(s, { tts: { engine: "azure", voices: { zh: "zh-CN-YunxiNeural:narration-relaxed" } } });
  assert.ok(TTS_ENGINES.some((e) => e.value === "azure"));
});
