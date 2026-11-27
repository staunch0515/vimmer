// Step 7 of docs/P1-时间解析设计.md: the editor previews and measures time from the resolved
// timeline. Covers the request sequencing (editor/src/resolve.ts: debounce, superseded and stale
// answers dropped, the last good resolution kept), the one mapping between resolved time and saved
// scenes (editor/src/timeMap.ts) and the problems strip's dedup (editor/src/problems.ts).
import assert from "node:assert/strict";
import { test } from "node:test";
import "./support/tsx.mjs";
import type { Scene, SubtitleCue, VideoTimeline } from "../src/types/timeline.ts";
import type { Answer, ResolveOk, ResolveProblem, ResolvedScene, ResolveRequest } from "../editor/src/resolve.ts";
import type { LocalProblem } from "../editor/src/model.ts";

const { createResolver, resolveKey, speechCounts } = await import("../editor/src/resolve.ts");
const tm = await import("../editor/src/timeMap.ts");
const { mergeProblems, blocksRender, topicOf } = await import("../editor/src/problems.ts");
const { checkTimelineTagged } = await import("../editor/src/model.ts");

// ---- fixtures ----------------------------------------------------------------------------------

const scene = (p: Partial<Scene>): Scene =>
  ({ id: "a", duration_ms: 3000, text: "On screen", highlights: [], image: null, motion: "static", audio: null, narration: null, ...p }) as Scene;

const timeline = (scenes: Scene[], subtitles: SubtitleCue[] = []): VideoTimeline =>
  ({ fps: 30, resolution: { width: 1920, height: 1080 }, scenes, subtitles }) as VideoTimeline;

const rscene = (p: Partial<ResolvedScene> & { id: string; frames: number; start_frame: number; stored_ms: number }): ResolvedScene => ({
  base_ms: p.stored_ms,
  policy_ms: p.stored_ms,
  ms: Math.round((p.frames * 1000) / 30),
  mode: "fixed",
  estimated: false,
  pages_estimated: false,
  ...p,
});

const answer = (t: VideoTimeline, scenes: ResolvedScene[], extra: Partial<ResolveOk["resolved"]> = {}, problems: ResolveProblem[] = []): ResolveOk => {
  const total = scenes.reduce((n, s) => n + s.frames, 0);
  return {
    schema: "vimmer-resolve/1",
    ok: true,
    mode: "fast",
    has_errors: false,
    resolved: {
      timeline: { ...t, scenes: t.scenes.map((s, i) => ({ ...s, duration_ms: scenes[i].ms })) },
      scenes,
      total_frames: total,
      estimated: scenes.some((s) => s.estimated),
      fingerprint: "f",
      beats_pending: false,
      ...extra,
    },
    problems,
    beats: { state: "off" },
    measurements: { speech: {} },
  };
};

// The contract's example (docs/P1-解析接口.md section 3, fixtures/beats-sfx-demo.json): beat sync
// moves the cut into `count` from frame 71 to 75 and the one into `narrated` from 154 to 150.
const beatsSaved = timeline([
  scene({ id: "intro", duration_ms: 2380 }),
  scene({ id: "count", duration_ms: 2780 }),
  scene({ id: "narrated", duration_ms: 3000, narration: { voice: null } }),
]);
const beatsAnswer = answer(beatsSaved, [
  rscene({ id: "intro", stored_ms: 2380, frames: 75, start_frame: 0, ms: 2500 }),
  rscene({ id: "count", stored_ms: 2780, frames: 75, start_frame: 75, ms: 2500, snapped: { from_frame: 71, to_frame: 75, beat_ms: 2500.2 } }),
  rscene({
    id: "narrated", stored_ms: 3000, frames: 90, start_frame: 150, ms: 3000, mode: "speech",
    driver: { kind: "speech", ms: 1770, estimated: false, key: "k" },
    snapped: { from_frame: 154, to_frame: 150, beat_ms: 4999.6 },
  }),
]);

// fixtures/spoken-lines-demo.json as `vimmer resolve` answers it with the say cache warm: the
// first scene is stretched by its narration from 3000 to 3430 ms (103 frames).
const spokenSaved = timeline([
  scene({ id: "headline", narration: { voice: "Samantha" } }),
  scene({ id: "voice-only", narration: { voice: "Samantha", text: "Spoken" } }),
  scene({ id: "unchanged", narration: { voice: "Samantha" } }),
]);
const spokenAnswer = answer(spokenSaved, [
  rscene({ id: "headline", stored_ms: 3000, policy_ms: 3430, ms: 3430, frames: 103, start_frame: 0, mode: "speech", driver: { kind: "speech", ms: 3430, estimated: false, key: "a" } }),
  rscene({ id: "voice-only", stored_ms: 3000, policy_ms: 3010, ms: 3010, frames: 90, start_frame: 103, mode: "speech", driver: { kind: "speech", ms: 3010, estimated: false, key: "b" } }),
  rscene({ id: "unchanged", stored_ms: 3000, frames: 90, start_frame: 193, mode: "speech", driver: { kind: "speech", ms: 1900, estimated: false, key: "c" } }),
]);

// ---- sequencing --------------------------------------------------------------------------------

/** A clock the test advances by hand, and a transport whose answers the test releases. */
const harness = () => {
  let now = 0;
  const timers: { at: number; fn: () => void; id: number }[] = [];
  let ids = 0;
  const clock = {
    set: (fn: () => void, ms: number) => {
      const id = ++ids;
      timers.push({ at: now + ms, fn, id });
      return id;
    },
    clear: (h: unknown) => {
      const i = timers.findIndex((t) => t.id === h);
      if (i >= 0) timers.splice(i, 1);
    },
  };
  const advance = (ms: number) => {
    now += ms;
    for (const t of [...timers].filter((t) => t.at <= now)) {
      timers.splice(timers.indexOf(t), 1);
      t.fn();
    }
  };
  const sent: { req: ResolveRequest; reply: (a: Answer) => Promise<void> }[] = [];
  const send = (req: ResolveRequest) =>
    new Promise<Answer>((ok) => {
      sent.push({
        req,
        reply: async (a) => {
          ok(a);
          await new Promise((r) => setTimeout(r, 0));
        },
      });
    });
  return { clock, advance, sent, resolver: createResolver(send, clock, 150) };
};

const req = (timelineJson: string): ResolveRequest => ({ timelineJson, projectDir: null, tts: "say" });

test("requests are debounced: a burst of edits sends one request, for the last edit", () => {
  const h = harness();
  h.resolver.request("k1", beatsSaved, req("1"));
  h.advance(100);
  h.resolver.request("k2", beatsSaved, req("2"));
  h.advance(100);
  assert.equal(h.sent.length, 0);
  assert.equal(h.resolver.get().pending, "k2");
  h.advance(60);
  assert.equal(h.sent.length, 1);
  assert.equal(h.sent[0].req.timelineJson, "2");
  // Asking again for what is pending does nothing.
  h.resolver.request("k2", beatsSaved, req("2"));
  h.advance(200);
  assert.equal(h.sent.length, 1);
});

test("superseded and stale answers are dropped; the last good resolution stays meanwhile", async () => {
  const h = harness();
  h.resolver.request("k1", beatsSaved, req("1"));
  h.advance(150);
  await h.sent[0].reply(beatsAnswer);
  assert.equal(h.resolver.get().good?.key, "k1");
  assert.equal(h.resolver.get().pending, null);

  // Two edits, both sent (the user paused longer than the debounce between them).
  h.resolver.request("k2", spokenSaved, req("2"));
  h.advance(150);
  h.resolver.request("k3", spokenSaved, req("3"));
  h.advance(150);
  assert.equal(h.sent.length, 3);
  // The older one is answered superseded (the shell cancelled it): not an error, nothing changes.
  await h.sent[1].reply({ schema: "vimmer-resolve/1", ok: false, cancelled: true, superseded: true, errors: ["superseded"] });
  assert.equal(h.resolver.get().error, null);
  assert.equal(h.resolver.get().good?.key, "k1", "the last good one is kept while k3 is pending");
  assert.equal(h.resolver.get().pending, "k3");
  // Even a successful answer to an older request is stale once a newer one was made.
  await h.sent[1].reply(spokenAnswer);
  assert.equal(h.resolver.get().good?.key, "k1");
  await h.sent[2].reply(spokenAnswer);
  assert.equal(h.resolver.get().good?.key, "k3");
  assert.equal(h.resolver.get().pending, null);
});

test("a failed resolution is surfaced without dropping the last good one; a static build stops asking", async () => {
  const h = harness();
  h.resolver.request("k1", beatsSaved, req("1"));
  h.advance(150);
  await h.sent[0].reply(beatsAnswer);
  h.resolver.request("k2", beatsSaved, req("2"));
  h.advance(150);
  await h.sent[1].reply({ schema: "vimmer-resolve/1", ok: false, errors: ["Kokoro is missing"] });
  const s = h.resolver.get();
  assert.equal(s.error, "Kokoro is missing");
  assert.equal(s.good?.key, "k1");
  assert.equal(s.pending, null);
  // The same request again is not re-sent; a new edit is, and its success clears the error.
  h.resolver.request("k2", beatsSaved, req("2"));
  h.advance(200);
  assert.equal(h.sent.length, 2);
  h.resolver.request("k3", beatsSaved, req("3"));
  h.advance(150);
  await h.sent[2].reply(beatsAnswer);
  assert.equal(h.resolver.get().error, null);

  const st = harness();
  st.resolver.request("k1", beatsSaved, req("1"));
  st.advance(150);
  await st.sent[0].reply({ unavailable: "no resolver" });
  assert.equal(st.resolver.get().unavailable, "no resolver");
  st.resolver.request("k2", beatsSaved, req("2"));
  st.advance(500);
  assert.equal(st.sent.length, 1, "no more requests");
  assert.equal(st.resolver.get().pending, null);
});

test("the request key covers the timeline, project, engine and refresh; speech counts read measurements", () => {
  const a = resolveKey(req("x"), [0, 0]);
  assert.notEqual(a, resolveKey({ ...req("x"), tts: "kokoro" }, [0, 0]));
  assert.notEqual(a, resolveKey(req("x"), [1, 0]));
  assert.equal(a, resolveKey({ ...req("x"), options: { chunkMs: 5 } }, [0, 0]));
  const r = { ...beatsAnswer, measurements: { speech: { a: { ms: 1, estimated: false, key: "" }, b: { ms: 1, estimated: true, key: "" }, c: { ms: 1, estimated: true, key: "" } } } };
  assert.deepEqual(speechCounts(r), { measured: 1, estimated: 2 });
});

// ---- the time map ------------------------------------------------------------------------------

test("without a resolution, display time is the saved time", () => {
  const m = tm.buildTimeMap(beatsSaved, null, false);
  assert.equal(m.source, "saved");
  assert.deepEqual(m.spans.map((s) => [s.startFrame, s.frames]), [[0, 71], [71, 83], [154, 90]]);
  assert.equal(m.totalFrames, 244);
  assert.equal(tm.cueToDisplay(m, 2400), 2400);
  assert.equal(tm.displayToCue(m, 2400), 2400);
  assert.equal(tm.previewTimeline(beatsSaved, beatsSaved, null, m), beatsSaved);
});

test("scene spans, the playhead's scene and the totals come from the resolved frames", () => {
  const m = tm.buildTimeMap(beatsSaved, { input: beatsSaved, json: beatsAnswer }, true);
  assert.equal(m.source, "resolved");
  assert.deepEqual(m.spans.map((s) => [s.startFrame, s.frames]), [[0, 75], [75, 75], [150, 90]]);
  assert.equal(m.totalFrames, 240);
  assert.equal(m.totalMs, 8000);
  assert.equal(m.savedTotalMs, 8160);
  assert.deepEqual([0, 74, 75, 149, 150, 239, 999].map((f) => tm.sceneIndexAt(m, f)), [0, 0, 1, 1, 2, 2, 2]);
  // The cut into `count` moved 4 frames later (+133 ms), the one into `narrated` 4 earlier.
  assert.deepEqual(m.spans.map((s) => s.snap?.deltaMs ?? 0), [0, 133, -133]);
  // The preview plays the resolved timeline itself.
  assert.equal(tm.previewTimeline(beatsSaved, beatsSaved, { input: beatsSaved, json: beatsAnswer }, m), beatsAnswer.resolved.timeline);
  const label = tm.spanLabel(m.spans[1]);
  assert.ok(label.differs);
  assert.match(label.title, /Saved 2\.8 s · Final 2\.5 s \(beat snap\)/);
  assert.match(label.title, /2\.37 s to 2\.50 s to land on the beat \(\+133 ms\)/);
  // `intro` is longer only because the cut OUT of it moved: still "踩点" (contract 2.3, the reading of section 3).
  assert.match(tm.spanLabel(m.spans[0]).title, /Saved 2\.4 s · Final 2\.5 s \(beat snap\)/);
  assert.ok(!tm.spanLabel(m.spans[2]).title.includes("(beat snap)"), "narrated keeps its length");
});

test("subtitles move with the scene they start in, as beat sync moves them; the inverse lands where the playhead is", () => {
  const m = tm.buildTimeMap(beatsSaved, { input: beatsSaved, json: beatsAnswer }, true);
  // Saved starts before snapping: 0, frame 71 (2367 ms), frame 154 (5133 ms).
  assert.equal(tm.cueToDisplay(m, 1000), 1000);
  assert.equal(tm.cueToDisplay(m, 2400), 2533);
  assert.equal(tm.cueToDisplay(m, 5000), 5133);
  assert.equal(tm.cueToDisplay(m, 6000), 6000 - 133);
  assert.deepEqual(tm.cueSpan(m, { start_ms: 2400, end_ms: 3000 }), { start: 2533, end: 3133 });
  for (const d of [0, 1000, 2366, 2500, 2533, 4000, 5000, 5100, 7000, 7999]) {
    assert.equal(tm.cueToDisplay(m, tm.displayToCue(m, d)), d, `display ${d}`);
  }
  // Just after a cut that moved later no saved time shows: the nearest one does.
  assert.equal(tm.displayToCue(m, 2400), 2366);
  // Snapping in display time: scene ends, cue ends, beats.
  const pts = tm.snapPoints(m, [{ start_ms: 2400, end_ms: 3000, text: "x" } as SubtitleCue], [500]);
  for (const p of [0, 2500, 5000, 8000, 2533, 3133, 500]) assert.ok(pts.includes(p), `snap point ${p}`);
});

test("a narrated scene shows how much longer than saved it renders, and its saved length is a minimum", () => {
  const m = tm.buildTimeMap(spokenSaved, { input: spokenSaved, json: spokenAnswer }, true);
  const [head, voice, plain] = m.spans;
  assert.deepEqual([head.startFrame, head.frames, voice.startFrame, plain.startFrame], [0, 103, 103, 193]);
  assert.ok(head.speech && head.stretched && !head.estimated);
  assert.equal(head.floorMs, 3430);
  assert.match(tm.spanLabel(head).title, /Saved 3\.0 s · Final 3\.4 s \(narration\)/);
  assert.ok(!plain.stretched);
  assert.ok(!tm.spanLabel(plain).differs);
  // Dragging the right edge (step 9, design B.6 item 5): the block ends where it is dropped; at or
  // above the speech the saved length is the minimum and the scene keeps following its speech,
  // below it the drop makes the scene fixed (and says so); later scenes move by the difference.
  assert.ok(head.flexible && head.driverKind === "speech" && head.requested === null);
  const below = tm.withDraggedLength(m, 0, 2000);
  assert.equal(below.spans[0].frames, 60);
  assert.equal(below.spans[0].savedMs, 2000);
  assert.equal(below.spans[1].startFrame, 60);
  assert.deepEqual(tm.dragOutcome(head, 2000), { ms: 2000, fixed: true });
  assert.deepEqual(tm.dragPatch(head, 2000), { duration_ms: 2000, duration_mode: "fixed" });
  assert.deepEqual(tm.dragPatch(head, 4000), { duration_ms: 4000 });
  // `unchanged` speaks 1.9 s: above that it keeps following, below it becomes fixed.
  assert.deepEqual(tm.dragPatch(plain, 2000), { duration_ms: 2000 });
  assert.deepEqual(tm.dragPatch(plain, 1000), { duration_ms: 1000, duration_mode: "fixed" });
  assert.deepEqual(tm.dragPatch({ ...plain, flexible: false, driverKind: null, floorMs: 0 }, 1000), { duration_ms: 1000 }, "a fixed scene stays as it is");
  assert.match(tm.spanLabel(head).title, /dragging below 3\.4 s switches to a fixed length/);
  const above = tm.withDraggedLength(m, 0, 4000);
  assert.equal(above.spans[0].frames, 120);
  assert.equal(above.spans[1].startFrame, 120);
  assert.equal(above.totalFrames, m.totalFrames + 17);
  assert.equal(tm.draggedSavedMs(m.spans[1], m.spans[1].startMs + 1234), 1230);
  assert.equal(tm.draggedSavedMs(m.spans[1], m.spans[1].startMs + 3), 100);
});

test("while a newer resolution is pending, edited scenes show their saved length (at least their speech) and the Player matches", () => {
  const edited = timeline([spokenSaved.scenes[0], { ...spokenSaved.scenes[1], duration_ms: 5000 }, spokenSaved.scenes[2]]);
  const good = { input: spokenSaved, json: spokenAnswer };
  const m = tm.buildTimeMap(edited, good, false);
  assert.equal(m.source, "stale");
  assert.ok(m.estimated);
  assert.deepEqual(m.spans.map((s) => [s.startFrame, s.frames, s.stale]), [[0, 103, false], [103, 150, true], [253, 90, false]]);
  const shortened = tm.buildTimeMap(timeline([spokenSaved.scenes[0], { ...spokenSaved.scenes[1], duration_ms: 1000 }, spokenSaved.scenes[2]]), good, false);
  assert.equal(shortened.spans[1].frames, 90, "not shorter than its last measured speech (3010 ms)");
  // The Player gets the resolved scenes it still describes and the edited one at the map's length.
  const p = tm.previewTimeline(edited, edited, good, m);
  assert.equal(p.scenes[0], spokenAnswer.resolved.timeline.scenes[0]);
  assert.equal(p.scenes[1].duration_ms, 5000);
  assert.equal(p.scenes[2], spokenAnswer.resolved.timeline.scenes[2]);
  const frames = p.scenes.reduce((n, s) => n + Math.round((s.duration_ms * 30) / 1000), 0);
  assert.equal(frames, m.totalFrames);
  // Editing what a scene shows, not its length: it keeps its resolved length (no jump while typing).
  const typedDoc = timeline([spokenSaved.scenes[0], { ...spokenSaved.scenes[1], text: "typed" }, spokenSaved.scenes[2]]);
  const typed = tm.buildTimeMap(typedDoc, good, false);
  const whole = tm.buildTimeMap(spokenSaved, good, true);
  assert.deepEqual(typed.spans.map((s) => [s.startFrame, s.frames]), whole.spans.map((s) => [s.startFrame, s.frames]));
  assert.deepEqual([typed.spans[1].stale, typed.spans[1].held, typed.spans[1].estimated, typed.estimated], [true, true, whole.spans[1].estimated, whole.estimated]);
  assert.equal(typed.source, "stale");
  assert.equal(tm.previewTimeline(typedDoc, typedDoc, good, typed).scenes[1].text, "typed");
  // A new scene (no resolved counterpart) is at its saved length.
  const added = timeline([...spokenSaved.scenes, scene({ id: "new", duration_ms: 2000 })]);
  const ma = tm.buildTimeMap(added, good, false);
  assert.deepEqual([ma.spans[3].startFrame, ma.spans[3].frames, ma.spans[3].stale], [283, 60, true]);
  // A cue shift needs every scene as the resolution saw it.
  assert.equal(tm.buildTimeMap(timeline([...beatsSaved.scenes.slice(0, 2), { ...beatsSaved.scenes[2], duration_ms: beatsSaved.scenes[2].duration_ms + 500 }]), { input: beatsSaved, json: beatsAnswer }, false).shift, null);
  // Typing in a scene changes no length: the cues stay where the resolution put them.
  assert.notEqual(tm.buildTimeMap(timeline([...beatsSaved.scenes.slice(0, 2), { ...beatsSaved.scenes[2], text: "x" }]), { input: beatsSaved, json: beatsAnswer }, false).shift, null);
});

// ---- problems ----------------------------------------------------------------------------------

const problem = (p: Partial<ResolveProblem> & { code: string }): ResolveProblem => ({ severity: "error", estimated: false, message: p.code, from: "resolve", ...p });

test("a resolve problem the editor already shows is not shown twice; others are added", () => {
  const local: LocalProblem[] = [
    { topic: "zero_duration:a", message: "Scene “a” has zero duration." },
    { topic: "motion:b", message: "Scene “b” transition (900 ms) is longer than the scene (500 ms)." },
  ];
  const resolved = [
    problem({ code: "validation.zero_duration", scene: "a", message: "scene `a` has zero duration" }),
    problem({ code: "validation.transition_too_long", scene: "b" }),
    problem({ code: "validation.transition_too_long", scene: "c", message: "c too long" }),
    problem({ code: "asset.missing", scene: "a", path: "x.wav", message: "missing x.wav" }),
    problem({ code: "asset.missing", scene: "a", path: "x.wav", message: "missing x.wav" }),
    problem({ code: "scene.extended", severity: "info", scene: "a", message: "extended" }),
  ];
  const shown = mergeProblems(local, resolved, true);
  assert.deepEqual(shown.map((p) => p.message), [local[0].message, local[1].message, "c too long", "missing x.wav", "extended"]);
  assert.equal(topicOf({ code: "validation.bad_keyframe_scale", scene: "s" }), "motion:s");
  assert.equal(topicOf({ code: "asset.missing", scene: "s" }), null);
});

test("length checks: the resolution of this timeline knows the rendered length; an older one does not", () => {
  // 610 s saved; the editor says too long. The resolution (estimated narration) says so too, as a warning.
  const long = timeline(Array.from({ length: 61 }, (_, i) => scene({ id: `s${i}`, duration_ms: 10_000 })));
  const local = checkTimelineTagged(long);
  assert.ok(local.some((p) => p.topic === "too_long"));
  const verdict = problem({ code: "validation.too_long", severity: "warning", estimated: true, message: "timeline is 610000 ms; maximum is 600000 ms (estimated)" });
  const current = mergeProblems(local, [verdict], true);
  assert.deepEqual(current.map((p) => p.message), [verdict.message]);
  assert.ok(current[0].estimated);
  assert.ok(!blocksRender(current[0]), "an estimated verdict does not block the render button");
  // Between an edit and its resolution the last verdict stands (no flicker on every keystroke).
  const stale = mergeProblems(local, [verdict], false);
  assert.deepEqual(stale.map((p) => p.message), [verdict.message]);
  // Without any resolution (static build) the editor's checks stand alone.
  assert.deepEqual(mergeProblems(local, null, false).map((p) => p.from), ["editor"]);
  // A cue past the saved end but inside the stretched end: the current resolution has no such problem.
  const cue = timeline([scene({ id: "a", duration_ms: 3000, narration: { voice: null } })], [{ start_ms: 2000, end_ms: 3300, text: "x" } as SubtitleCue]);
  assert.ok(checkTimelineTagged(cue).some((p) => p.topic === "subtitle_out_of_range"));
  assert.deepEqual(mergeProblems(checkTimelineTagged(cue), [], true), []);
  assert.deepEqual(mergeProblems(checkTimelineTagged(cue), [], false), [], "nor does an older one: the problem must not flash while typing");
  assert.equal(mergeProblems(checkTimelineTagged(cue), null, false).length, 1);
});

test("the editor's checks carry topics; their messages are unchanged", async () => {
  const { checkTimeline } = await import("../editor/src/model.ts");
  const t = timeline([scene({ id: "a", duration_ms: 0 }), scene({ id: "a", text: "" })]);
  assert.deepEqual(checkTimelineTagged(t).map((p) => p.message), checkTimeline(t));
  assert.deepEqual(checkTimelineTagged(t).map((p) => p.topic), ["zero_duration:a", "duplicate_scene_id:a", "empty_scene:a"]);
});

// ---- duration_mode (step 9) ---------------------------------------------------------------------

const { reducer } = await import("../editor/src/state.ts");
const { sceneFloorMs, checkedScene } = await import("../editor/src/model.ts");

const state = (t: VideoTimeline) => ({ timeline: t, selection: { kind: "none" as const }, history: [], future: [] });

test("a scene that follows its clip: the block says so, and a drag below the clip makes it fixed", () => {
  const saved = timeline([
    scene({ id: "a" }),
    scene({ id: "c", duration_ms: 1000, duration_mode: "clip", video: { src: "c.mp4" } }),
  ]);
  const json = answer(saved, [
    rscene({ id: "a", stored_ms: 3000, frames: 90, start_frame: 0 }),
    { ...rscene({ id: "c", stored_ms: 1000, policy_ms: 6000, ms: 6000, frames: 180, start_frame: 90, mode: "clip", driver: { kind: "clip", ms: 6000, estimated: false, key: "c.mp4" } }), requested: "clip", floor: { ms: 500, reason: "the minimum scene length" }, length_by: "driver" } as ResolvedScene,
  ]);
  const m = tm.buildTimeMap(saved, { input: saved, json }, true);
  const c = m.spans[1];
  assert.ok(c.flexible && !c.speech && c.stretched);
  assert.deepEqual([c.driverKind, c.floorMs, c.requested, c.innerFloorMs], ["clip", 6000, "clip", 500]);
  const title = tm.spanLabel(c).title;
  assert.match(title, /Final 6\.0 s \(media\)/);
  assert.match(title, /Length rule: Follows media/);
  assert.match(title, /Media plays 6\.0 s/);
  assert.deepEqual(tm.dragPatch(c, 4000), { duration_ms: 4000, duration_mode: "fixed" });
  assert.deepEqual(tm.dragPatch(c, 7000), { duration_ms: 7000 });
  assert.equal(tm.withDraggedLength(m, 1, 4000).spans[1].frames, 120);
});

test("choosing a length rule in the inspector (B.3)", () => {
  const s = scene({ id: "s", duration_ms: 3000, keyframes: [{ at_ms: 0 }, { at_ms: 1800 }], narration: { voice: null } } as Partial<Scene>);
  const span = { startMs: 1000, endMs: 5300 } as Parameters<typeof tm.modeChoicePatch>[1];
  // Follow speech / clip: the minimum drops to the floor, at least 1 s.
  assert.deepEqual(tm.modeChoicePatch(s, span, "speech"), { duration_mode: "speech", duration_ms: 1800 });
  assert.deepEqual(tm.modeChoicePatch(scene({ id: "t" }), span, "clip"), { duration_mode: "clip", duration_ms: 1000 });
  // Fixed: the length it has now (resolved), so nothing moves.
  assert.deepEqual(tm.modeChoicePatch(s, span, "fixed"), { duration_mode: "fixed", duration_ms: 4300 });
  assert.deepEqual(tm.modeChoicePatch(s, undefined, "fixed"), { duration_mode: "fixed", duration_ms: 3000 });
  // Auto removes the field, through the reducer: it is never written as a value.
  const t = timeline([{ ...s, duration_mode: "speech" }]);
  const next = reducer(state(t), { type: "patchScene", index: 0, patch: tm.modeChoicePatch(s, span, "auto") });
  assert.ok(!("duration_mode" in next.timeline.scenes[0]));
  assert.equal(next.timeline.scenes[0].duration_ms, 3000);
  assert.ok(!JSON.stringify(next.timeline).includes("duration_mode"));
});

test("the scene floor mirrors vimmer-dsl scene_floor", () => {
  assert.equal(sceneFloorMs(scene({})), 500);
  assert.equal(sceneFloorMs(scene({ transition_in: { kind: "fade", duration_ms: 800 } })), 800);
  assert.equal(sceneFloorMs(scene({ keyframes: [{ at_ms: 0 }, { at_ms: 2400 }] } as Partial<Scene>)), 2400);
  const layer = { id: "l", kind: "shape", x: 0, y: 0, width: 1, height: 1, fill: "#000", start_ms: 1200, keyframes: [{ at_ms: 2600 }] };
  assert.equal(sceneFloorMs(scene({ layers: [layer] } as unknown as Partial<Scene>)), 2600);
  assert.equal(sceneFloorMs(scene({ layers: [{ ...layer, keyframes: [], end_ms: 3100 }] } as unknown as Partial<Scene>)), 3100);
  assert.equal(sceneFloorMs(scene({ sfx: [{ src: "a.wav", at_ms: 2000 }] } as unknown as Partial<Scene>)), 2001);
});

test("the editor's checks follow validation rules 2 and 5", () => {
  const kf = { duration_ms: 1000, keyframes: [{ at_ms: 0 }, { at_ms: 2500 }] } as Partial<Scene>;
  const out = (s: Scene) => checkTimelineTagged(timeline([s])).filter((p) => p.topic.startsWith("motion"));
  assert.equal(out(scene(kf)).length, 1, "auto: checked against duration_ms");
  assert.equal(out(scene({ ...kf, duration_mode: "fixed" })).length, 1);
  assert.equal(out(scene({ ...kf, duration_mode: "speech" })).length, 0, "speech: duration_ms is a minimum");
  assert.equal(checkedScene(scene({ ...kf, duration_mode: "clip" })).duration_ms, 2500);
  const noVideo = checkTimelineTagged(timeline([scene({ duration_mode: "clip" })]));
  assert.ok(noVideo.some((p) => p.topic === "clip_mode_without_video:a"), JSON.stringify(noVideo));
  assert.equal(topicOf({ code: "validation.clip_mode_without_video", scene: "a" }), "clip_mode_without_video:a");
  // Normalization keeps a keyframe past the minimum of a speech scene (it is within its floor).
  const t = timeline([scene({ ...kf, duration_ms: 3000, duration_mode: "speech" })]);
  const next = reducer(state(t), { type: "patchScene", index: 0, patch: { duration_ms: 1000 } });
  assert.deepEqual(next.timeline.scenes[0].keyframes!.map((k) => k.at_ms), [0, 2500]);
  const fixed = reducer(state(timeline([scene({ ...kf, duration_ms: 3000 })])), { type: "patchScene", index: 0, patch: { duration_ms: 1000 } });
  assert.deepEqual(fixed.timeline.scenes[0].keyframes!.map((k) => k.at_ms), [0, 1000], "auto still clamps");
});

test("按旁白对齐 writes fixed + the new length on the scenes it changes (B.3)", () => {
  const t = timeline([
    scene({ id: "a", duration_ms: 3000, narration: { voice: null } }),
    scene({ id: "b", duration_ms: 2000, duration_mode: "speech" }),
    scene({ id: "c", duration_ms: 4000 }),
  ]);
  const next = reducer(state(t), { type: "setSceneDurations", durations: [3500, 2000, 4200], ids: ["a", "b", "c"] });
  assert.deepEqual(next.timeline.scenes.map((s) => [s.duration_ms, s.duration_mode ?? null]), [[3500, "fixed"], [2000, "speech"], [4200, "fixed"]]);
});

test("background recognition: the waiting speech is one key, null when nothing waits or auto subtitles are off", async () => {
  const { recognizeKey } = await import("../editor/src/resolve.ts");
  const speech = [
    { key: "a", scene: "s1", kind: "clip", recognized: false },
    { key: "b", scene: "s2", kind: "narration", recognized: true },
  ];
  const r = { speech } as never;
  assert.equal(recognizeKey(r, false), null);
  assert.equal(recognizeKey(null, true), null);
  assert.equal(recognizeKey({ speech: [speech[1]] } as never, true), null);
  const key = recognizeKey(r, true);
  assert.ok(key && key.includes('"a"') && !key.includes('"b"'));
  assert.equal(recognizeKey({ speech: [...speech].reverse() } as never, true), key, "the same waiting speech is the same key");
  assert.notEqual(recognizeKey({ speech: [{ ...speech[0], key: "a2" }] } as never, true), key);
});
