// The timeline renders only the blocks near the view, and the ruler thins its ticks as the zoom
// goes down (editor/src/timelineWindow.ts, P4: timelines up to 10 minutes).
import { test } from "node:test";
import assert from "node:assert/strict";
import { ALL, inRange, rulerTicks, tickSteps, visibleRange } from "../editor/src/timelineWindow.ts";

test("the rendered range is the view plus a screen on each side", () => {
  assert.deepEqual(visibleRange(1000, 800, 100), { lo: 100, hi: 2500 });
  assert.equal(visibleRange(0, 0, 100), ALL, "not measured yet: everything");
  const r = visibleRange(0, 800, 100);
  assert.ok(inRange(r, 0, 10) && inRange(r, 1400, 1500) && !inRange(r, 1501, 1600));
  assert.ok(inRange(ALL, 1e9, 1e9 + 1));
  // A block that spans the whole view counts even with both ends outside it.
  assert.ok(inRange(visibleRange(50_000, 800, 100), 0, 1e6));
});

test("ticks: every second with a label every 5 s at normal zoom, sparser when zoomed out", () => {
  assert.deepEqual(tickSteps(60), { minor: 1, label: 5 });
  assert.deepEqual(tickSteps(160), { minor: 1, label: 5 });
  assert.deepEqual(tickSteps(4), { minor: 2, label: 30 });
  assert.deepEqual(tickSteps(1), { minor: 10, label: 60 });
  for (const pps of [1, 1.5, 2, 3, 4, 8, 12, 20, 60, 160]) {
    const { minor, label } = tickSteps(pps);
    assert.ok(minor * pps >= 8 && label * pps >= 60 && label % minor === 0, `${pps}: ${minor}/${label}`);
  }
});

test("a 10-minute ruler renders only the ticks in range, and a bounded number when fitted", () => {
  const width = 600 * 60 + 240; // 10 min at 60 px/s
  const all = rulerTicks(width, 60, ALL);
  assert.equal(all.length, Math.ceil(width / 60) + 1);
  const some = rulerTicks(width, 60, visibleRange(18_000, 1200, 116));
  assert.ok(some.length < 70, `${some.length}`);
  assert.equal(some[0].s % 1, 0);
  assert.ok(some.every(({ s, labelled }) => labelled === (s % 5 === 0)));
  // Fitted into ~1200 px (2 px/s): ticks every 5 s, labels every 30 s.
  const fitted = rulerTicks(600 * 2 + 240, 2, ALL);
  assert.ok(fitted.length <= 150, `${fitted.length}`);
  assert.equal(fitted.filter((t) => t.labelled).length, 25);
});
