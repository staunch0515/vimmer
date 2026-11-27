// P3-3 按素材出片 (docs/P3-2-3-助手选材与按素材出片-报告.md): which files are ticked, what is sent
// as ids, the confirmation's wording (only text, the count of un-analyzed files), the proposal
// list, applying as one document change, and the mocked shell's pretend cut.
import assert from "node:assert/strict";
import { test } from "node:test";
import "./support/tsx.mjs";
import type { AssetInfo } from "../editor/src/studio/types.ts";
import type { VideoTimeline } from "../src/types/timeline.ts";

const cf = await import("../editor/src/cutFromMedia.ts");
const { fakeCutEstimate, fakeCutProposal } = await import("../editor/src/studio/fakeCut.ts");

const file = (name: string, extra: Partial<AssetInfo> = {}): AssetInfo => ({
  path: `assets/${name}`,
  id: `m_${name.replace(/\W/g, "")}`,
  name,
  kind: name.endsWith(".mp4") ? "video" : name.endsWith(".m4a") ? "audio" : name.endsWith(".svg") ? "icon" : "image",
  bytes: 1,
  modifiedMs: 1,
  width: 1920,
  height: 1080,
  durationMs: name.endsWith(".mp4") ? 8000 : null,
  usedBy: [],
  file: `/p/assets/${name}`,
  understandingState: "none",
  ...extra,
});
const done = (summary: string, shots = [{ startMs: 1000, endMs: 5000, text: "海浪" }]) => ({
  understandingState: "done" as const,
  understanding: { version: 1, key: "k", model: "m", atMs: 1, summary, tags: [], shots },
});
const sea = file("sea.mp4", done("海边日落"));
const town = file("town.jpg", done("小镇街道", []));
const raw = file("raw.mp4");
const stale = file("old.mp4", { understandingState: "stale" });
const song = file("song.m4a");
const star = file("star.svg");
const all = [sea, town, raw, stale, song, star];

test("the dialog starts with the asked files, or every analyzed video and picture", () => {
  assert.deepEqual(cf.initialPicks(all, null), ["m_seamp4", "m_townjpg"]);
  assert.deepEqual(cf.initialPicks(all, ["m_rawmp4", "m_songm4a"]), ["m_rawmp4"], "audio is not a picture");
  assert.equal(cf.usableForCut(star), false);
  assert.equal(cf.usableForCut(file("x.mp4", { id: null })), false, "a file without an id cannot be named");
});

test("exactly the analyzed files are sent as “all analyzed”, anything else as a list", () => {
  assert.equal(cf.idsToSend(all, ["m_townjpg", "m_seamp4"]), null);
  assert.deepEqual(cf.idsToSend(all, ["m_seamp4"]), ["m_seamp4"]);
  assert.deepEqual(cf.idsToSend(all, ["m_seamp4", "m_townjpg", "m_rawmp4"]), ["m_seamp4", "m_townjpg", "m_rawmp4"]);
  assert.deepEqual(cf.idsToSend([raw], ["m_rawmp4"]), ["m_rawmp4"], "no analyzed files: the list");
  assert.equal(cf.unanalyzedPicked(all, ["m_seamp4", "m_rawmp4", "m_oldmp4"]), 2);
});

test("the target length box", () => {
  assert.equal(cf.parseSeconds(""), null);
  assert.equal(cf.parseSeconds(" 30 "), 30);
  assert.ok(Number.isNaN(cf.parseSeconds("2")));
  assert.ok(Number.isNaN(cf.parseSeconds("1000")));
});

test("the confirmation says only text is sent, where, the cost and the un-analyzed count", () => {
  const args = { intent: "30 秒的旅行回顾，配上旁白", ids: ["m_seamp4", "m_rawmp4", "m_songm4a"], targetSeconds: 30, orientation: null, model: "claude-sonnet-5-5" as const };
  const e = fakeCutEstimate(all, args);
  assert.equal(e.files, 2);
  assert.equal(e.unanalyzed, 1);
  assert.equal(e.skipped.length, 1);
  assert.equal(e.sendsImages, false);
  const text = cf.confirmStatement(e);
  assert.match(text, /^This will send the file names, durations, sizes, saved text descriptions and on-device transcripts of 2 files to the Anthropic endpoint \(Claude Sonnet 5\.5\)\. Estimated cost \$/);
  assert.match(text, /Only text is sent: no frames or images, and no file paths or project name\.$/);
  const custom = cf.confirmStatement({ ...e, endpoint: { custom: true, endpoint: "localhost:11434", malformed: false, baseUrlOrigin: "loginShell", credentialVar: "ANTHROPIC_API_KEY", credentialPresent: true, credentialOrigin: "loginShell", apiKeyPresent: true, shellOnly: [] } });
  assert.match(custom, /the endpoint you configured, localhost:11434/);
  assert.equal(cf.unanalyzedNote(0), null);
  assert.match(cf.unanalyzedNote(1)!, /^1 of the files have not been analyzed/);
  assert.match(fakeCutEstimate([raw], { ...args, ids: null }).problem!, /no analyzed videos or images/);
});

const proposal = () => fakeCutProposal(all, { intent: "旅行回顾，配上旁白", ids: ["m_seamp4", "m_townjpg"], targetSeconds: 30, orientation: null, model: "claude-opus-5-5" });

test("the proposal list shows each piece, its length, its sound and the reason", () => {
  const p = proposal();
  assert.equal(p.status, "ok");
  const rows = cf.sceneRows(p);
  assert.deepEqual(rows.map((r) => [r.index, r.name, r.piece, r.length]), [
    [1, "sea.mp4", "1.0–4.0 s", "3.0 s"],
    [2, "town.jpg", "Show 2.5 s", "3.0 s"],
  ]);
  assert.equal(rows[0].sound, "Muted, with narration");
  assert.equal(rows[0].thumbAtMs, 1100);
  assert.match(rows[0].reason, /海浪/);
  assert.equal(cf.totalLine(p), "2 scenes, 6.0 s (target 30 s ±4.5 s)");
  assert.equal(p.warnings.length, 1, "far from the target: the warning after one repair");
});

const current: VideoTimeline = {
  fps: 30,
  resolution: { width: 1080, height: 1920 },
  scenes: [{ id: "scene-01", duration_ms: 3000, text: "原来的", highlights: [], image: null, motion: "static", audio: null, narration: null, transition_in: null }],
  subtitles: [{ start_ms: 0, end_ms: 1000, text: "原来的" }],
  voiceover: [{ id: "v1", source: "asset:m_songm4a", start_ms: 0 }],
  music: { pick: { mood: "calm" }, volume: 0.3 },
} as unknown as VideoTimeline;

test("replace: the cut's scenes and frame, old subtitles and voice-over gone, music kept", () => {
  const p = proposal();
  const r = cf.applyCut(current, p, "replace");
  assert.deepEqual(r.timeline.scenes.map((s) => s.id), ["scene-01", "scene-02"]);
  assert.deepEqual(r.timeline.resolution, { width: 1920, height: 1080 });
  assert.deepEqual(r.timeline.subtitles, []);
  assert.equal(r.timeline.voiceover, undefined);
  assert.deepEqual(r.timeline.music, current.music);
  assert.equal(r.count, 2);
  assert.equal(r.first, 0);
  assert.equal(r.notes.length, 2);
  assert.notEqual(r.timeline, current, "a new document (one commit)");
  assert.equal(current.scenes.length, 1, "the current document is not changed");
});

test("append: after the current scenes with fresh ids, the frame stays", () => {
  const r = cf.applyCut(current, proposal(), "append");
  assert.deepEqual(r.timeline.scenes.map((s) => s.id), ["scene-01", "cut-01", "scene-02"]);
  assert.deepEqual(r.timeline.resolution, current.resolution);
  assert.equal(r.timeline.subtitles.length, 1);
  assert.deepEqual([r.first, r.count], [1, 2]);
  assert.match(r.notes[0], /keep the current aspect ratio/);
});

test("no match applies nothing; failures get a next step", () => {
  const none = fakeCutProposal([raw], { intent: "x", ids: [], targetSeconds: null, orientation: null, model: "claude-opus-5-5" });
  assert.equal(none.status, "no_match");
  assert.equal(cf.applyCut(current, none, "replace").timeline, current);
  assert.match(cf.cutFailureHint({ ok: false, error: { kind: "no_api_key", message: "" } })!, /ANTHROPIC_API_KEY/);
  assert.equal(cf.cutFailureHint({ ok: false, error: { kind: "cancelled", message: "" } }), null);
});

test("the pretend cut follows the conversion rules", () => {
  const p = proposal();
  const [video, image] = p.timeline!.scenes as unknown as Record<string, any>[];
  assert.deepEqual(video.video, { src: "asset:m_seamp4", trim_start_ms: 1000, trim_end_ms: 4000, fit_time: "stretch" });
  assert.equal(video.duration_mode, undefined, "narrated: follows its narration");
  assert.equal(image.image, "asset:m_townjpg");
  assert.equal(image.motion, "zoom_in");
});
