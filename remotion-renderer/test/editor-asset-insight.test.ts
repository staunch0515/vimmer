import assert from "node:assert/strict";
import { test } from "node:test";
import "./support/tsx.mjs";
import type { AssetInfo, UnderstandingEstimate } from "../editor/src/studio/types.ts";
// After the resolver hooks: it imports extension-less modules.
const {
  confirmFacts, describable, formatUsd, matchesQuery, searchAssets, summaryLine, transcriptExcerpt, transcriptLabel,
  understandingLabel, understandingStateOf, unanalyzed,
} = await import("../editor/src/studio/assetInsight.ts");

const asset = (name: string, extra: Partial<AssetInfo> = {}): AssetInfo => ({
  path: `assets/${name}`,
  id: `m_${name.length}${name.charCodeAt(0)}`,
  name,
  kind: name.endsWith(".mp4") ? "video" : name.endsWith(".m4a") ? "audio" : name.endsWith(".ttf") ? "font" : "image",
  bytes: 1,
  modifiedMs: 1,
  width: null,
  height: null,
  durationMs: null,
  usedBy: [],
  file: `/p/assets/${name}`,
  ...extra,
});

const beach = asset("IMG_3103.mp4", {
  understanding: {
    version: 1, key: "k", model: "claude-haiku-5-5", atMs: 1,
    summary: "海边日落，一个人沿着沙滩走向镜头。光线很暖，海浪轻轻拍岸，画面安静",
    tags: ["海滩", "日落", "Wide Shot"],
    shots: [{ startMs: 0, endMs: 4200, text: "远景，海面和落日" }],
  },
  understandingState: "done",
  transcript: { version: 1, key: "k", language: "zh", text: "今天我们来看看这片海", segments: [] },
  transcriptState: "done",
});
const cafe = asset("cafe.jpg", { understandingState: "none" });
const talk = asset("talk.m4a", { transcript: { version: 1, key: "k", text: "Coffee in the old town", segments: [] }, transcriptState: "done" });

test("search looks in names, summaries, tags, shots and transcripts", () => {
  const all = [beach, cafe, talk];
  assert.deepEqual(searchAssets(all, "").map((a) => a.name), ["IMG_3103.mp4", "cafe.jpg", "talk.m4a"]);
  assert.deepEqual(searchAssets(all, "日落").map((a) => a.name), ["IMG_3103.mp4"], "summary / tag");
  assert.deepEqual(searchAssets(all, "wide shot").map((a) => a.name), ["IMG_3103.mp4"], "tags, any case");
  assert.deepEqual(searchAssets(all, "远景").map((a) => a.name), ["IMG_3103.mp4"], "shots");
  assert.deepEqual(searchAssets(all, "这片海").map((a) => a.name), ["IMG_3103.mp4"], "transcript");
  assert.deepEqual(searchAssets(all, "CAFE").map((a) => a.name), ["cafe.jpg"], "name");
  assert.deepEqual(searchAssets(all, "coffee town").map((a) => a.name), ["talk.m4a"], "every word, anywhere");
  assert.deepEqual(searchAssets(all, "coffee 海").map((a) => a.name), [], "all words must match");
  assert.ok(matchesQuery(beach, "  海滩  日落 "));
  assert.ok(matchesQuery(beach, "ＷＩＤＥ"), "full-width letters fold");
});

test("state labels", () => {
  assert.equal(understandingLabel(beach).text, "Analyzed");
  assert.equal(understandingLabel(cafe).text, "Not analyzed");
  assert.equal(understandingLabel(asset("a.mp4", { understandingState: "analyzing" })).text, "Analyzing…");
  assert.equal(understandingLabel(asset("a.mp4", { understandingState: "stale" })).text, "Needs re-analysis");
  assert.equal(understandingLabel(asset("a.mp4", { understandingState: "failed" })).tone, "bad");
  // An older shell: no state, worked out from the field.
  assert.equal(understandingStateOf(asset("a.mp4")), "none");
  assert.equal(transcriptLabel(asset("a.mp4", { transcriptState: "unavailable" }))?.text, "Cannot transcribe (whisper not found)");
  assert.equal(transcriptLabel(asset("a.mp4", { transcriptState: "pending" }))?.tone, "busy");
  assert.equal(transcriptLabel(asset("a.jpg")), null);
  assert.equal(transcriptLabel(asset("a.jpg", { transcriptState: "none" })), null, "a picture never has sound");
  assert.equal(transcriptLabel(asset("a.mp4", { transcriptState: "none" }))?.text, "No audio");
});

test("one-line summary and transcript excerpt", () => {
  assert.equal(summaryLine(beach, 12), "海边日落，一个人沿着沙…");
  assert.equal(summaryLine(cafe), null);
  assert.equal(transcriptExcerpt(beach), "今天我们来看看这片海");
  assert.equal(transcriptExcerpt(asset("x.mp4", { transcript: { version: 1, key: "k", text: "", segments: [] } })), null);
});

test("which files analyze-all covers", () => {
  const stale = asset("old.mp4", { understandingState: "stale" });
  const failed = asset("bad.png", { understandingState: "failed" });
  const running = asset("run.mp4", { understandingState: "analyzing" });
  const silent = asset("quiet.m4a", { transcript: { version: 1, key: "k", text: "", segments: [] } });
  const font = asset("f.ttf");
  const noId = asset("new.mp4", { id: null });
  assert.ok(describable(talk) && !describable(silent) && !describable(font) && !describable(noId));
  assert.deepEqual(
    unanalyzed([beach, cafe, talk, stale, failed, running, silent, font, noId]).map((a) => a.name),
    ["cafe.jpg", "talk.m4a", "old.mp4", "bad.png"],
  );
});

test("the confirmation says what is sent and what it costs", () => {
  const e: UnderstandingEstimate = {
    model: "claude-haiku-5-5",
    items: [
      { id: "m_1", images: 6, inputTokens: 3936, transcript: true },
      { id: "m_2", images: 1, inputTokens: 2300, transcript: false },
    ],
    totalUsd: 0.00174,
    skipped: [{ id: "m_3", reason: "Fonts are not analyzed" }],
    problem: null,
  };
  const f = confirmFacts(e, { m_1: "beach.mp4", m_2: "cafe.jpg", m_3: "f.ttf" });
  assert.equal(f.files, 2);
  assert.equal(f.images, 7);
  assert.equal(f.cost, "$0.0017");
  assert.equal(f.model, "Claude Haiku 5.5");
  assert.deepEqual(f.lines, ["beach.mp4: 6 images + transcript text", "cafe.jpg: 1 image"]);
  assert.deepEqual(f.skipped, ["f.ttf: Fonts are not analyzed"]);
  assert.match(f.statement, /7 frame screenshots/);
  assert.match(f.statement, /1 on-device transcript/);
  assert.match(f.statement, /to the Anthropic endpoint \(/);
  assert.match(f.statement, /\$0\.0017/);
  const custom = confirmFacts(
    { ...e, endpoint: { custom: true, endpoint: "localhost:11434", malformed: false, baseUrlOrigin: "environment", credentialVar: "ANTHROPIC_AUTH_TOKEN", credentialPresent: true, credentialOrigin: "environment", apiKeyPresent: true, shellOnly: [] } },
    { m_1: "beach.mp4", m_2: "cafe.jpg", m_3: "f.ttf" },
  );
  assert.match(custom.statement, /to the endpoint you configured, localhost:11434 \(from ANTHROPIC_BASE_URL; not official Anthropic\)/);
  assert.doesNotMatch(custom.statement, /the Anthropic endpoint/);
  assert.equal(formatUsd(0), "$0");
  assert.equal(formatUsd(0.25), "$0.25");
});
