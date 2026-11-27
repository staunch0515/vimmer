// Derived subtitles in the editor (design B.5, P1 step 11): write-back, edits make a cue the
// user's, a deletion is remembered, regeneration, the seen digest. editor/src/derivedSubtitles.ts.
import assert from "node:assert/strict";
import { test } from "node:test";
import "./support/tsx.mjs";
import type { Scene, SubtitleCue, VideoTimeline } from "../src/types/timeline.ts";
import type { ResolveOk } from "../editor/src/resolve.ts";

const ds = await import("../editor/src/derivedSubtitles.ts");
const { reducer } = await import("../editor/src/state.ts");
const { seenDigest, speechWaiting } = await import("../editor/src/resolve.ts");
const tm = await import("../editor/src/timeMap.ts");

const scene = (p: Partial<Scene>): Scene =>
  ({ id: "a", duration_ms: 3000, text: "Hello", highlights: [], image: null, motion: "static", audio: null, narration: null, ...p }) as Scene;

const timeline = (subtitles: SubtitleCue[], scenes: Scene[] = [scene({}), scene({ id: "b" })]): VideoTimeline =>
  ({ fps: 30, resolution: { width: 1920, height: 1080 }, scenes, subtitles, settings: { subtitles: { auto: "on" } } }) as VideoTimeline;

const derived = (start: number, end: number, text: string, scene = "a", from: "narration" | "voiceover" | "clip" = "narration"): SubtitleCue => ({
  start_ms: start,
  end_ms: end,
  text,
  words: [{ text, start_ms: start, end_ms: end }],
  auto: { from, scene, key: `k-${scene}` },
});

const mine: SubtitleCue = { start_ms: 3200, end_ms: 4000, text: "Mine" };

const state = (t: VideoTimeline) => ({ timeline: t, selection: { kind: "none" } as const, history: [], future: [], merge: null });

test("the derived cues of a resolution are written into the document, the user's untouched", () => {
  const doc = timeline([mine]);
  const resolved = timeline([derived(100, 1800, "你好世界。"), { ...mine, words: [{ text: "Mine", start_ms: 3200, end_ms: 3900 }] }]);
  const next = ds.syncDerived(doc, resolved)!;
  assert.deepEqual(
    next.subtitles.map((c) => [c.text, c.auto?.scene ?? null]),
    [["你好世界。", "a"], ["Mine", null]],
  );
  // The user's cue is as saved (the resolution's word timing is not written back).
  assert.deepEqual(next.subtitles[1], mine);
  // Nothing to do when they agree; stale derived cues the resolver dropped go too.
  assert.equal(ds.syncDerived(next, resolved), null);
  const dropped = ds.syncDerived(next, timeline([mine]))!;
  assert.deepEqual(dropped.subtitles, [mine]);

  // Through the reducer: no undo step, so undo still undoes the user's last edit.
  let s = reducer(state(doc), { type: "patchSubtitle", index: 0, patch: { text: "Mine!" } });
  assert.equal(s.history.length, 1);
  s = reducer(s, { type: "syncDerivedSubtitles", resolved });
  assert.equal(s.history.length, 1);
  assert.equal(s.timeline.subtitles.length, 2);
  const undone = reducer(s, { type: "undo" });
  assert.equal(undone.timeline.subtitles[0].text, "Mine");
});

test("editing a derived cue makes it the user's, where it was shown", () => {
  const t = timeline([derived(100, 1800, "你好世界。"), derived(1800, 2600, "再见。")]);
  const s = reducer(state(t), { type: "patchSubtitle", index: 0, patch: { text: "你好，世界！" } });
  const cue = s.timeline.subtitles[0];
  assert.equal(cue.auto, undefined, "no marker: regeneration never replaces it");
  assert.equal(cue.text, "你好，世界！");
  assert.equal(cue.words, undefined, "its old words no longer spell it");
  assert.ok(s.timeline.subtitles[1].auto, "its sibling stays derived");
  // With beat sync moving the scene's cut by +200 ms, a cue shown at 2100 is saved at 1900.
  const toCue = (ms: number) => ms - 200;
  const own = ds.ownCue(derived(2100, 2900, "x"), toCue);
  assert.deepEqual([own.start_ms, own.end_ms, own.words![0].start_ms, own.auto], [1900, 2700, 1900, undefined]);
  // A derived cue is shown at its own time (video time): beat sync does not move it again.
  const map = { shift: { before: [0, 3000], after: [0, 3200] }, totalMs: 6000 } as unknown as Parameters<typeof tm.cueSpan>[0];
  assert.deepEqual(tm.cueSpan(map, derived(3300, 3900, "x")), { start: 3300, end: 3900 });
  assert.deepEqual(tm.cueSpan(map, { start_ms: 3300, end_ms: 3900, text: "x" }), { start: 3500, end: 4100 });
});

test("deleting a derived cue turns derived subtitles off for its scene and keeps the rest as the user's", () => {
  const t = timeline([derived(100, 1800, "一。"), derived(1800, 2600, "二。"), derived(3100, 4000, "三。", "b"), mine]);
  const s = reducer(state(t), { type: "deleteSubtitle", index: 0 });
  const next = s.timeline;
  assert.equal(next.scenes[0].auto_subtitles, false);
  assert.equal(next.scenes[1].auto_subtitles, undefined);
  assert.deepEqual(
    next.subtitles.map((c) => [c.text, Boolean(c.auto)]),
    [["二。", false], ["三。", true], ["Mine", false]],
  );
  assert.deepEqual(ds.optedOut(next), ["a"]);
  // A voice-over clip's cue: the clip is opted out.
  const vo = { ...timeline([derived(500, 3000, "Hi.", "vo", "voiceover")]), voiceover: [{ id: "vo", source: "x.wav", start_ms: 500 }] } as VideoTimeline;
  assert.equal(ds.deleteCue(vo, 0).voiceover![0].auto_subtitles, false);
  // A user's cue is just deleted.
  assert.deepEqual(ds.deleteCue(t, 3).scenes, t.scenes);
});

test("regenerating drops derived cues (and, when asked, the opt-outs) in one undo step", () => {
  const t = { ...timeline([derived(100, 1800, "一。"), mine]), scenes: [scene({ auto_subtitles: false }), scene({ id: "b" })] } as VideoTimeline;
  const kept = reducer(state(t), { type: "regenerateSubtitles" });
  assert.deepEqual(kept.timeline.subtitles, [mine]);
  assert.equal(kept.timeline.scenes[0].auto_subtitles, false);
  assert.equal(kept.history.length, 1);
  const all = reducer(state(t), { type: "regenerateSubtitles", allow: true });
  assert.equal("auto_subtitles" in all.timeline.scenes[0], false);
});

test("the Subtitles tab names where a derived cue comes from, and what waits", () => {
  assert.equal(ds.derivedLabel(derived(0, 1, "x")), "Auto · narration");
  assert.equal(ds.derivedLabel(derived(0, 1, "x", "a", "clip")), "Auto · video audio");
  assert.equal(ds.derivedLabel(mine), null);
  const clip = scene({ video: { src: "c.mp4", volume: 1 } as Scene["video"] });
  assert.equal(ds.hasHeardClips(timeline([], [clip])), true);
  assert.equal(ds.hasHeardClips(timeline([], [scene({ video: { src: "c.mp4" } as Scene["video"] })])), false);

  const ok = {
    schema: "vimmer-resolve/1",
    ok: true,
    mode: "fast",
    has_errors: false,
    resolved: { timeline: timeline([]), scenes: [], total_frames: 0, estimated: false, fingerprint: "f", beats_pending: false, subtitles_digest: "d1", subtitles_pending: true },
    problems: [],
    beats: { state: "off" },
    measurements: { speech: {} },
    speech: [
      { key: "clip:c.mp4", scene: "a", kind: "clip", recognized: false },
      { key: "generated/tts/b.wav", scene: "b", kind: "narration", recognized: true },
    ],
  } as unknown as ResolveOk;
  assert.deepEqual(speechWaiting(ok), { waiting: 1, clips: 1 });
  // The render compares the subtitles shown (step 8's review rule covers them).
  assert.deepEqual(seenDigest(ok).subtitles, { digest: "d1", pending: true });
});
