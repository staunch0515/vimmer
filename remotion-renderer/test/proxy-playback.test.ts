// The editor preview's proxy playback: clip + frame -> proxy time / rate / segment (src/motion/proxy.ts),
// what the element is told each frame, and when a play() is allowed (editor/src/proxyPreview.ts).
import assert from "node:assert/strict";
import { test } from "node:test";
import "./support/tsx.mjs";
import type { VideoClip } from "../src/types/timeline.ts";
const { proxyPlanAt, proxyAction, proxySeekTime, driftTolerance, PROXY_FPS } = await import("../src/motion/proxy.ts");
const { clipTimeAt } = await import("../src/motion/video.ts");
const { mayPlayProxy } = await import("../editor/src/proxyPreview.ts");

const clip = (p: Partial<VideoClip> = {}): VideoClip => ({ src: "assets/a.mp4", ...p }) as VideoClip;
const close = (a: number, b: number, eps = 1e-9) => assert.ok(Math.abs(a - b) < eps, `${a} != ${b}`);
const el = (p: Partial<{ currentTime: number; duration: number; paused: boolean; seeking: boolean }> = {}) => ({
  currentTime: 0,
  duration: 10,
  paused: true,
  seeking: false,
  ...p,
});

test("the proxy time is the source time of clipTimeAt, for every fit", () => {
  for (const fit_time of ["freeze", "loop", "stretch"] as const) {
    for (const c of [clip({ fit_time }), clip({ fit_time, trim_start_ms: 1500, trim_end_ms: 3500, speed: 2 })]) {
      for (let f = 0; f < 200; f += 7) {
        close(proxyPlanAt(c, f, 150, 30, 6000).time, clipTimeAt(c, f, 150, 30, 6000).fileMs / 1000);
      }
    }
  }
});

test("trim and speed: starts at trim_start, element rate is speed times the Player's", () => {
  const p = proxyPlanAt(clip({ trim_start_ms: 2000, speed: 1.5 }), 0, 90, 30, 6000, 2);
  close(p.time, 2);
  close(p.rate, 3);
  assert.equal(p.run, true);
});

test("freeze: runs until the last clip frame, then holds it", () => {
  // 1 s of file at speed 1 in a 3 s scene: 30 clip frames.
  const c = clip({ trim_start_ms: 0, trim_end_ms: 1000 });
  assert.equal(proxyPlanAt(c, 28, 90, 30, 6000).run, true);
  assert.equal(proxyPlanAt(c, 29, 90, 30, 6000).run, false);
  const held = proxyPlanAt(c, 80, 90, 30, 6000);
  assert.equal(held.run, false);
  close(held.time, 29 / 30);
});

test("loop: a new segment each pass, time restarts with the picture", () => {
  const c = clip({ trim_start_ms: 500, trim_end_ms: 1500, fit_time: "loop" });
  const a = proxyPlanAt(c, 29, 90, 30, 6000);
  const b = proxyPlanAt(c, 30, 90, 30, 6000);
  assert.equal(a.segment, 0);
  assert.equal(b.segment, 1);
  close(b.time, 0.5);
  assert.equal(b.run, true);
  assert.equal(proxyPlanAt(c, 65, 90, 30, 6000).segment, 2);
});

test("stretch: fitted speed, ends with its span", () => {
  // 2 s of file over 4 s: speed 0.5.
  const c = clip({ trim_start_ms: 0, trim_end_ms: 2000, fit_time: "stretch" });
  const p = proxyPlanAt(c, 10, 120, 30, 6000);
  close(p.rate, 0.5);
  assert.equal(proxyPlanAt(c, 118, 120, 30, 6000).run, true);
  assert.equal(proxyPlanAt(c, 119, 120, 30, 6000).run, false);
});

test("a clip longer than its scene is cut (keeps running to the scene's end)", () => {
  const c = clip();
  const p = proxyPlanAt(c, 59, 60, 30, 6000);
  assert.equal(p.run, false); // last frame of the span: held (the scene ends here)
  assert.equal(proxyPlanAt(c, 58, 60, 30, 6000).run, true);
  close(p.time, 59 / 30);
});

test("unknown length: plays straight on", () => {
  const p = proxyPlanAt(clip(), 300, 400, 30, null);
  assert.equal(p.run, true);
  close(p.time, 10);
});

test("rates the element cannot play fall back to frame-by-frame seeking", () => {
  assert.equal(proxyPlanAt(clip(), 10, 90, 30, 6000, -1).run, false);
  assert.equal(proxyPlanAt(clip({ speed: 4 }), 10, 90, 30, 6000, 5).run, false); // 20x
  assert.equal(proxyPlanAt(clip({ speed: 4 }), 10, 90, 30, 6000, 4).run, true); // 16x
});

test("timeline fps other than the proxy's 30", () => {
  const p = proxyPlanAt(clip({ trim_start_ms: 1000 }), 25, 100, 25, 6000);
  close(p.time, 2);
});

test("a paused seek lands mid-frame and inside the file", () => {
  close(proxySeekTime(1), 30.5 / PROXY_FPS);
  close(proxySeekTime(29 / 30), 29.5 / 30);
  close(proxySeekTime(100, 6), 6 - 0.5 / 30);
});

test("paused Player: pause the element, seek to the exact frame, never play", () => {
  const plan = proxyPlanAt(clip(), 45, 90, 30, 6000);
  const a = proxyAction(plan, false, el({ paused: false, currentTime: 1 }), 0, 1);
  assert.equal(a.pause, true);
  assert.equal(a.play, false);
  close(a.seek!, proxySeekTime(1.5));
  // Already there: nothing to do (a frame step to the same frame, a repeated render).
  const b = proxyAction(plan, false, el({ currentTime: proxySeekTime(1.5) }), 0, 1);
  assert.deepEqual(b, { pause: false, seek: null, play: false, seekIfStarted: null, rate: null });
});

test("playing: a paused element starts once the Player's frame moved, then seeks to exactly its place", () => {
  const plan = proxyPlanAt(clip(), 31, 90, 30, 6000);
  // The Player said "play" but its frame did not move yet: wait.
  const early = proxyAction(plan, true, el({ currentTime: proxySeekTime(30 / 30) }), 0, 1, false);
  assert.equal(early.play, false);
  assert.equal(early.seek, null);
  const go = proxyAction(plan, true, el({ currentTime: 30 / 30 }), 0, 1, true);
  assert.equal(go.play, true);
  assert.equal(go.seek, null); // never a seek before play()
  close(go.seekIfStarted!, plan.time);
  // Already in place: no seek at all.
  assert.equal(proxyAction(plan, true, el({ currentTime: plan.time + 0.005 }), 0, 1, true).seekIfStarted, null);
});

test("playing: first frame and each loop pass seek; drift beyond tolerance seeks; small drift does not", () => {
  const plan = proxyPlanAt(clip(), 31, 90, 30, 6000);
  assert.ok(proxyAction(plan, true, el({ currentTime: 5 }), null, 1).seek != null);
  assert.equal(proxyAction(plan, true, el({ currentTime: plan.time + 0.1, paused: false }), 0, 1).seek, null);
  assert.ok(proxyAction(plan, true, el({ currentTime: plan.time + driftTolerance(1) + 0.01, paused: false }), 0, 1).seek != null);
  // Not while a seek is under way.
  assert.equal(proxyAction(plan, true, el({ currentTime: 5, paused: false, seeking: true }), 0, 1).seek, null);
  const loop = clip({ trim_end_ms: 1000, fit_time: "loop" });
  const pass2 = proxyPlanAt(loop, 30, 90, 30, 6000);
  const act = proxyAction(pass2, true, el({ currentTime: 0.99, paused: false }), 0, 1);
  close(act.seek!, 0);
  assert.equal(act.play, false);
});

test("playing: rate follows speed and the Player rate", () => {
  const plan = proxyPlanAt(clip({ speed: 2 }), 10, 90, 30, 6000, 1.5);
  assert.equal(proxyAction(plan, true, el({ paused: false, currentTime: plan.time }), 0, 1).rate, 3);
  assert.equal(proxyAction(plan, true, el({ paused: false, currentTime: plan.time }), 0, 3).rate, null);
});

test("frozen tail and end of file: pause and hold the last frame", () => {
  const c = clip({ trim_end_ms: 1000 });
  const tail = proxyPlanAt(c, 60, 90, 30, 6000);
  const a = proxyAction(tail, true, el({ paused: false, currentTime: 0.98 }), 0, 1);
  assert.equal(a.pause, true);
  assert.equal(a.play, false);
  // Length unknown and the element's file ends before the frame: hold, do not restart.
  const p = proxyPlanAt(clip(), 200, 400, 30, null);
  const b = proxyAction(p, true, el({ duration: 4, currentTime: 4, paused: true }), 0, 1);
  assert.equal(b.play, false);
  close(b.seek!, 4 - 0.5 / 30);
});

test("held frame under a transition (inside <Freeze>: not playing) shows the still frame", () => {
  const plan = proxyPlanAt(clip({ fit_time: "loop", trim_end_ms: 2000 }), 89, 90, 30, 6000);
  const a = proxyAction(plan, false, el({ currentTime: 0 }), null, 1);
  assert.equal(a.play, false);
  close(a.seek!, proxySeekTime(29 / 30)); // frame 89 of a 60-frame loop: frame 29
});

test("a play is only asked of a paused element that can play, once, outside a hold, when on", () => {
  const ok = { paused: true, readyState: 4, inFlight: false, holding: false, enabled: true };
  assert.equal(mayPlayProxy(ok), true);
  assert.equal(mayPlayProxy({ ...ok, readyState: 3 }), true);
  assert.equal(mayPlayProxy({ ...ok, readyState: 2 }), false);
  assert.equal(mayPlayProxy({ ...ok, paused: false }), false);
  assert.equal(mayPlayProxy({ ...ok, inFlight: true }), false);
  assert.equal(mayPlayProxy({ ...ok, holding: true }), false);
  assert.equal(mayPlayProxy({ ...ok, enabled: false }), false);
});
