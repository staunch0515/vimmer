// P3-2 (docs/P3-2-3-助手选材与按素材出片-报告.md): what the assistant panel shows when a proposal
// changes a scene's media (file name, thumbnail, the reason given) and the hint when project
// files are not analyzed. Also the mocked shell's pretend answer, which the dev app clicks through.
import assert from "node:assert/strict";
import { test } from "node:test";
import "./support/tsx.mjs";
import type { AssetInfo } from "../editor/src/studio/types.ts";
import type { VideoTimeline } from "../src/types/timeline.ts";

const { analysisHint, assetOfRef, choiceRows } = await import("../editor/src/mediaChoice.ts");
const { fakeProposeEdit } = await import("../editor/src/studio/fakeCut.ts");

const file = (name: string, extra: Partial<AssetInfo> = {}): AssetInfo => ({
  path: `assets/${name}`,
  id: `m_${name.replace(/\W/g, "")}`,
  name,
  kind: name.endsWith(".mp4") ? "video" : name.endsWith(".m4a") ? "audio" : "image",
  bytes: 1,
  modifiedMs: 1,
  width: 1920,
  height: 1080,
  durationMs: name.endsWith(".mp4") ? 20_000 : null,
  usedBy: [],
  file: `/p/assets/${name}`,
  understandingState: "none",
  ...extra,
});

const sea = file("sea.mp4", {
  understandingState: "done",
  understanding: { version: 1, key: "k", model: "m", atMs: 1, summary: "海边日落的远景", tags: ["海", "日落"], shots: [{ startMs: 0, endMs: 6000, text: "远景日落" }] },
});
const town = file("town.jpg", { understandingState: "done", understanding: { version: 1, key: "k", model: "m", atMs: 1, summary: "小镇街道", tags: [], shots: [] } });
const raw = file("raw.mp4");
const song = file("song.m4a", { transcript: { version: 1, key: "k", text: "", segments: [] } });

const timeline: VideoTimeline = {
  fps: 30,
  resolution: { width: 1920, height: 1080 },
  scenes: [
    { id: "s1", duration_ms: 4000, text: "海边", highlights: [], image: null, motion: "static", audio: null, narration: null, transition_in: null },
    { id: "s2", duration_ms: 3000, text: "小镇", highlights: [], image: null, motion: "static", audio: null, narration: null, transition_in: null },
  ],
  subtitles: [],
} as unknown as VideoTimeline;

test("a proposal's media changes are listed in scene order with name, place, trim and reason", () => {
  const rows = choiceRows(
    [
      { scene_id: "s2", asset: "asset:m_townjpg", field: "image", reason: "  " },
      { scene_id: "s1", asset: "asset:m_seamp4", field: "video", name: "sea.mp4", kind: "video", trim_start_ms: 0, trim_end_ms: 6000, reason: "日落远景（0–6 秒）" },
    ],
    timeline,
    [sea, town, raw],
  );
  assert.deepEqual(
    rows.map((r) => [r.scene, r.place, r.name, r.trim, r.reason]),
    [
      ["Scene 1", "Background video", "sea.mp4", "0.0–6.0 s", "日落远景（0–6 秒）"],
      ["Scene 2", "Background image", "town.jpg", null, null],
    ],
  );
  assert.equal(rows[0].asset, sea, "the panel's file, for the thumbnail");
  assert.equal(rows[0].thumbAtMs, 100);
  assert.equal(rows[1].kind, "image");
});

test("a file the panel does not know is still shown by its reference; layers are named", () => {
  const rows = choiceRows([{ scene_id: "s1", asset: "asset:m_gone", field: "layer pip", trim_start_ms: 2000, reason: "x" }], timeline, [sea]);
  assert.equal(rows[0].name, "asset:m_gone");
  assert.equal(rows[0].asset, null);
  assert.equal(rows[0].place, "Layer pip");
  assert.equal(rows[0].trim, null, "no length known, no range");
  assert.deepEqual(choiceRows(undefined, timeline, [sea]), []);
  assert.equal(assetOfRef([sea], "assets/sea.mp4"), sea, "a path works too");
});

test("the hint counts un-analyzed videos and pictures only, and is gone when all are analyzed", () => {
  const hint = analysisHint([sea, town, raw, song, file("old.mp4", { understandingState: "stale" })]);
  assert.equal(hint?.count, 2);
  assert.match(hint!.text, /^2 media files have not been analyzed, so the assistant can only choose by file name, duration and transcript/);
  assert.equal(analysisHint([sea, town]), null);
  assert.equal(analysisHint([]), null);
});

test("the mocked shell picks a file by its description and says why", () => {
  const p = fakeProposeEdit({ timelineJson: JSON.stringify(timeline), instruction: "第一幕换成 日落 的画面", sceneId: "s1" }, [raw, sea, town]);
  assert.equal(p.status, "edited");
  assert.equal(p.media[0].asset, "asset:m_seamp4");
  assert.match(p.media[0].reason, /远景日落/);
  assert.deepEqual(p.outcome.timeline.scenes[0].video, { src: "asset:m_seamp4", trim_start_ms: 0, trim_end_ms: 6000 });
  const unanalyzedOnly = fakeProposeEdit({ timelineJson: JSON.stringify(timeline), instruction: "换个画面", sceneId: null }, [raw]);
  assert.equal(unanalyzedOnly.media[0].reason, null);
  assert.match(unanalyzedOnly.explanation, /not been analyzed/);
  const none = fakeProposeEdit({ timelineJson: JSON.stringify(timeline), instruction: "换个画面", sceneId: null }, [town]);
  assert.equal(none.status, "clarify");
});
