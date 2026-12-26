import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { chunks, em, fit, rowsOf } from "../src/animations/text.ts";
import { sceneTime } from "../src/animations/time.ts";

test("words are cut at spaces; Chinese and Japanese ones stand together, marks are kept", () => {
  assert.deepEqual(chunks("有多少人 真的"), [{ text: "有多少人", mark: false, gap: false }, { text: "真的", mark: false, gap: false }]);
  assert.deepEqual(chunks("really *got it?*"), [{ text: "really", mark: false, gap: false }, { text: "got it?", mark: true, gap: true }]);
  assert.deepEqual(chunks("是*真正 看懂*你"), [{ text: "是", mark: false, gap: false }, { text: "真正看懂", mark: true, gap: false }, { text: "你", mark: false, gap: false }]);
  assert.deepEqual(chunks("  * "), []);
});

test("a long text gets smaller, a short one keeps its size", () => {
  assert.equal(fit("短い", 170, 1700), 170);
  const line = "とても長い見出しがここに入ります";
  assert.ok(em(line) * fit(line, 170, 1700) <= 1700.001);
});

test("where two rows are allowed the words are cut where they come out largest", () => {
  const words = (r: { text: string }[][]) => r.map((x) => x.map((c) => c.text).join("|"));
  const two = rowsOf("笑的时候 总想 *遮住嘴*", 230, 1000, 2);
  assert.deepEqual(words(two.rows), ["笑的时候", "总想|遮住嘴"]);
  assert.equal(two.size, 200);
  // Without a second row it is as `fit` says; what fits at full size stays in one.
  assert.equal(rowsOf("笑的时候 总想 *遮住嘴*", 230, 1000, 1).size, fit("笑的时候 总想 *遮住嘴*", 230, 1000));
  assert.equal(rowsOf("你好 茶", 100, 1000, 2).rows.length, 1);
});

test("the clock of an animation runs evenly between the words", () => {
  assert.equal(sceneTime(0, 3000, 10, 13), 10);
  assert.equal(sceneTime(1500, 3000, 10, 13), 11.5);
  // Said later and slower than in the animation's own recording.
  const cues: [number, number][] = [[11, 2000], [12, 5000]];
  assert.equal(sceneTime(1000, 6000, 10, 13, cues), 10.5);
  assert.equal(sceneTime(3500, 6000, 10, 13, cues), 11.5);
  assert.equal(sceneTime(6000, 6000, 10, 13, cues), 13);
  assert.equal(sceneTime(9000, 6000, 10, 13, cues), 13);
  assert.equal(sceneTime(2500, 5000, 10, 13, [[11, 0.5]], true), 11);
  // Cues outside the shot or out of order are left out.
  assert.equal(sceneTime(3000, 6000, 10, 13, [[11, 9000], [12, -1]]), 11.5);
});

test("every animation of the catalogue has its pictures' names and a scene", () => {
  const { animations } = JSON.parse(readFileSync(new URL("../src/animations/catalog.json", import.meta.url), "utf8")) as { animations: { id: string; texts: unknown[]; pictures: unknown[] }[] };
  const index = readFileSync(new URL("../src/animations/index.tsx", import.meta.url), "utf8");
  for (const a of animations) assert.match(index, new RegExp(`(^|[\\s{,"])"?${a.id}"?: (Problem|Answer|Shop)\\.`), a.id);
  assert.ok(animations.every((a) => a.texts.length <= 12 && a.pictures.length <= 4));
});
