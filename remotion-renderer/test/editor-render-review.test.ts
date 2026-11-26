// Step 8 of docs/P1-时间解析设计.md: what the editor showed vs what the render measures. Covers the
// `vimmer-seen/1` digest the editor sends with a render (editor/src/resolve.ts, contract section 7),
// when it is sent, the render panel's decision on `render-finished` (review dialog / post-render
// note, editor/src/render.ts), the background-synthesis status line and when it triggers a new
// resolution, and that the mocked shell's comparison follows the Rust rules.
import assert from "node:assert/strict";
import { test } from "node:test";
import "./support/tsx.mjs";
import type { ResolveOk, ResolvedScene } from "../editor/src/resolve.ts";
import type { RenderFinished, TimeReview } from "../editor/src/render.ts";

const { seenDigest, seenFor, backgroundText, landed } = await import("../editor/src/resolve.ts");
const { outcomeOf, changesNote, reasonText, reviewRows, seenForStart } = await import("../editor/src/render.ts");
const { fakeCompareSeen, fakeResolution } = await import("../editor/src/studio/fake.ts");

const scene = (p: Partial<ResolvedScene> & { id: string; frames: number }): ResolvedScene => ({
  stored_ms: 1000,
  base_ms: 1000,
  policy_ms: 1000,
  ms: Math.round((p.frames * 1000) / 30),
  start_frame: 0,
  mode: "fixed",
  estimated: false,
  pages_estimated: false,
  ...p,
});

const resolution = (scenes: ResolvedScene[], extra: Partial<ResolveOk["resolved"]> = {}): ResolveOk => ({
  schema: "vimmer-resolve/1",
  ok: true,
  mode: "fast",
  has_errors: false,
  resolved: {
    timeline: { fps: 30 } as ResolveOk["resolved"]["timeline"],
    scenes,
    total_frames: scenes.reduce((n, s) => n + s.frames, 0),
    estimated: scenes.some((s) => s.estimated),
    fingerprint: "abcd",
    beats_pending: false,
    ...extra,
  },
  problems: [],
  beats: { state: "off" },
  measurements: { speech: {} },
});

const shown = resolution([
  scene({ id: "a", frames: 69, mode: "speech", estimated: true, driver: { kind: "speech", ms: 2300, estimated: true, key: "say:Samantha:1" } }),
  scene({ id: "b", frames: 30 }),
]);

test("the digest is each scene's frames, ≈ and measurement key", () => {
  assert.deepEqual(seenDigest(shown), {
    schema: "vimmer-seen/1",
    fingerprint: "abcd",
    fps: 30,
    total_frames: 99,
    beats_pending: false,
    scenes: [
      { id: "a", frames: 69, estimated: true, key: "say:Samantha:1" },
      { id: "b", frames: 30, estimated: false },
    ],
  });
});

test("the digest goes with a render only when it is of that very timeline and project", () => {
  const on = { timelineJson: "{\"v\":1}", projectDir: "/p/Film", json: shown };
  assert.equal(seenFor("{\"v\":1}", "/p/Film", on)?.total_frames, 99);
  assert.equal(seenFor("{\"v\":2}", "/p/Film", on), undefined, "an edit not resolved yet");
  assert.equal(seenFor("{\"v\":1}", null, on), undefined, "another project");
  assert.equal(seenFor("{\"v\":1}", "/p/Film", null), undefined, "nothing resolved (static build)");
  // "按新的时长渲染": the accepted re-render sends none (renders what it measures).
  const find = () => seenDigest(shown);
  assert.equal(seenForStart("{}", null, true, find), undefined);
  assert.equal(seenForStart("{}", null, false, find)?.fingerprint, "abcd");
});

const review: TimeReview = {
  changes: {
    fps: 30, seen_total_frames: 99, total_frames: 129, seen_total_ms: 3300, total_ms: 4300,
    scenes: [{ id: "a", seen_frames: 69, frames: 99, seen_ms: 2300, ms: 3300, seen_estimated: true }],
  },
  reasons: [{ kind: "beyond_tolerance", scene: "a", tolerance_frames: 9 }],
};

test("render-finished decides: review dialog, post-render note, or nothing", () => {
  const base: RenderFinished = { ok: false, cancelled: false, output: null, error: "x" };
  assert.deepEqual(outcomeOf({ ...base, needsReview: review }), { kind: "review", review });
  assert.deepEqual(outcomeOf({ ...base, cancelled: true, needsReview: review }), { kind: "none" }, "a cancel is a cancel");
  assert.deepEqual(outcomeOf(base), { kind: "none" }, "an ordinary failure");
  const adjusted = outcomeOf({ ok: true, cancelled: false, output: "/o.mp4", error: null, timeChanges: { ...review.changes, total_frames: 105, total_ms: 3500, scenes: [{ ...review.changes.scenes[0], frames: 75, ms: 2500 }] } });
  assert.deepEqual(adjusted, { kind: "adjusted", note: "1 个场景的时长与预览不同（按实测旁白）：a 2.3 秒 → 2.5 秒；总长 +0.2 秒" });
  assert.deepEqual(outcomeOf({ ok: true, cancelled: false, output: "/o.mp4", error: null }), { kind: "none" });
  assert.equal(changesNote({ ...review.changes, scenes: [] }), null);
});

test("the review dialog says why and lists shown vs measured", () => {
  assert.deepEqual(reviewRows(review), [{ id: "a", shown: "≈2.3 秒", measured: "3.3 秒", delta: "+1 秒" }]);
  assert.equal(reasonText(review.reasons[0], 30), "场景 a 与预览的估算相差超过容差（0.3 秒）");
  assert.match(reasonText({ kind: "measured_changed", scene: "b" }, 30), /场景 b 预览时已是实测长度/);
  assert.equal(reasonText({ kind: "total_beyond_tolerance", delta_frames: -45, tolerance_frames: 30 }, 30), "总长与预览相差 −1.5 秒，超过 1 秒");
  assert.match(reasonText({ kind: "errors", messages: ["timeline is 201000 ms; maximum is 200000 ms"] }, 30), /时间线有错误：timeline is 201000 ms/);
});

test("background synthesis: the narration bar's line, and when to resolve again", () => {
  const s = (state: string, done = 0, total = 0, extra = {}) => ({ state, done, total, unavailable: 0, ...extra }) as Parameters<typeof backgroundText>[0] & object;
  assert.deepEqual(backgroundText(s("running", 3, 7)), { text: "旁白合成中 3/7", tone: "busy" });
  assert.equal(backgroundText(s("waiting", 0, 2))?.text, "2 个场景待合成（停止编辑 2 秒后自动合成）");
  assert.match(backgroundText(s("unavailable", 0, 0, { unavailable: 2, message: "Kokoro could not be located" }))!.text, /^Kokoro 未安装：2 个场景保持估算/);
  assert.equal(backgroundText(s("failed", 0, 0, { message: "say failed" }))?.tone, "error");
  assert.equal(backgroundText(s("idle")), null);
  assert.equal(backgroundText(null), null);
  // A new file of a run, or a run's end: resolve again (the cache has new narration).
  assert.equal(landed(s("waiting", 0, 2), s("running", 0, 2)), false);
  assert.equal(landed(s("running", 0, 2), s("running", 1, 2)), true);
  assert.equal(landed(s("running", 1, 2), s("running", 1, 2)), false);
  assert.equal(landed(s("running", 2, 2), s("done", 2, 2)), true);
  assert.equal(landed(s("done", 2, 2), s("done", 2, 2)), false);
});

test("the mocked shell compares like the render: within tolerance goes on, beyond or measured stops", () => {
  const tl = JSON.stringify({
    fps: 30, resolution: { width: 1920, height: 1080 },
    scenes: [{ id: "a", duration_ms: 500, text: "Hello there friend", narration: { voice: null } }, { id: "b", duration_ms: 1000, text: "Quiet" }],
  });
  const fast = fakeResolution(tl) as ResolveOk;
  const seen = seenDigest(fast);
  assert.equal(seen.scenes[0].estimated, true);
  const key = fast.measurements.speech.a.key;
  const est = fast.measurements.speech.a.ms;
  const now = (ms: number) => (fakeResolution(tl, new Map([[key, ms]])) as ResolveOk).resolved;
  assert.equal(fakeCompareSeen(seen, now(est)).kind, "same");
  assert.equal(fakeCompareSeen(seen, now(est + 100)).kind, "adjusted");
  const beyond = fakeCompareSeen(seen, now(est + 2000));
  assert.equal(beyond.kind, "review");
  const measured = seenDigest(fakeResolution(tl, new Map([[key, est]])) as ResolveOk);
  assert.equal(measured.scenes[0].estimated, false);
  const r = fakeCompareSeen(measured, now(est + 60));
  assert.equal(r.kind, "review");
  assert.deepEqual((r as { review: { reasons: unknown[] } }).review.reasons, [{ kind: "measured_changed", scene: "a" }]);
});
