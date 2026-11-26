// The editor's length cap (editor/src/limits.ts) is the Rust one (vimmer-dsl model.rs), and
// everything in the editor that is "the longest video" follows it.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import "./support/tsx.mjs";
import { MAX_DURATION_LABEL, MAX_DURATION_MS, MAX_DURATION_S, MAX_FRAMES } from "../editor/src/limits.ts";
import { MAX_RECORD_MS } from "../editor/src/recording.ts";

const { parseSeconds } = await import("../editor/src/cutFromMedia.ts");
const { checkTimelineTagged } = await import("../editor/src/model.ts");

const rust = readFileSync(new URL("../../rust-core/crates/vimmer-dsl/src/model.rs", import.meta.url), "utf8");
const rustConst = (name: string): string | undefined =>
  new RegExp(`pub const ${name}: \\w+ = ([^;]+);`).exec(rust)?.[1]?.trim();

test("the cap equals vimmer-dsl's MAX_DURATION_MS and its frame form", () => {
  const ms = rustConst("MAX_DURATION_MS");
  assert.ok(ms, "MAX_DURATION_MS not found in model.rs");
  assert.equal(Number(ms.replace(/_/g, "")), MAX_DURATION_MS);
  const fps = Number(rustConst("TARGET_FPS"));
  assert.equal(fps, 30);
  // MAX_FRAMES is derived from MAX_DURATION_MS in Rust: check the derivation, not a number.
  assert.match(rustConst("MAX_FRAMES") ?? "", /MAX_DURATION_MS \* TARGET_FPS as u64 \/ 1000/);
  assert.equal(MAX_FRAMES, (MAX_DURATION_MS * fps) / 1000);
  assert.equal(MAX_DURATION_S, 600);
  assert.equal(MAX_DURATION_LABEL, "10 min");
});

test("the recording and cut limits follow the cap", () => {
  assert.equal(MAX_RECORD_MS, MAX_DURATION_MS);
  assert.equal(parseSeconds(String(MAX_DURATION_S)), MAX_DURATION_S);
  assert.ok(Number.isNaN(parseSeconds(String(MAX_DURATION_S + 1))));
});

test("the editor's own length check: 599 s passes, 601 s names the new limit", () => {
  const timeline = (ms: number[]) => ({
    fps: 30, resolution: { width: 1920, height: 1080 }, subtitles: [], music: null,
    scenes: ms.map((duration_ms, i) => ({ id: `s${i}`, duration_ms, text: "x", highlights: [], image: null, motion: "static", audio: null, narration: null })),
  }) as never;
  const tooLong = (ms: number[]) => checkTimelineTagged(timeline(ms)).filter((p: { topic: string }) => p.topic === "too_long");
  assert.deepEqual(tooLong([300_000, 299_000]), []);
  const over = tooLong([300_000, 301_000]);
  assert.equal(over.length, 1);
  assert.equal(over[0].message, "Timeline is 601.0 s; the limit is 600 s (10 min).");
});
