// P2 batch A: which command a key press is (editor/src/shortcuts.ts), given focus and selection.
import assert from "node:assert/strict";
import { test } from "node:test";
import { SHORTCUTS, keepsDefault, routeKey, type KeyContext } from "../editor/src/shortcuts.ts";

const free: KeyContext = { typing: false, selection: "none" };
const scenes: KeyContext = { typing: false, selection: "scene" };
const typing: KeyContext = { typing: true, selection: "scene" };

test("while typing only save / open / new work", () => {
  assert.deepEqual(routeKey({ key: "s", meta: true }, typing), { do: "save", as: false });
  assert.deepEqual(routeKey({ key: "S", meta: true, shift: true }, typing), { do: "save", as: true });
  assert.deepEqual(routeKey({ key: "o", ctrl: true }, typing), { do: "open" });
  for (const k of ["s", "j", "k", "l", "Delete", "Backspace", "ArrowLeft", "Home", "?", " "]) assert.equal(routeKey({ key: k }, typing), null, k);
  for (const k of ["z", "c", "v", "x", "d", "a", "b", "="]) assert.equal(routeKey({ key: k, meta: true }, typing), null, `⌘${k}`);
});

test("nothing fires while another screen or a dialog covers the editor, or another handler took the key", () => {
  assert.equal(routeKey({ key: "s", meta: true }, { ...free, covered: true }), null);
  assert.equal(routeKey({ key: "Delete" }, { ...scenes, handled: true }), null);
});

test("editing keys", () => {
  assert.deepEqual(routeKey({ key: "s" }, free), { do: "split" });
  assert.deepEqual(routeKey({ key: "b", meta: true }, free), { do: "split" });
  assert.deepEqual(routeKey({ key: "Delete" }, scenes), { do: "delete" });
  assert.deepEqual(routeKey({ key: "Backspace" }, scenes), { do: "delete" });
  // Delete with a keyframe, layer, cue or voice-over clip selected is not the scenes' (their own handlers).
  for (const sel of ["keyframe", "layer", "subtitle", "voiceover", "music", "none"] as const) assert.equal(routeKey({ key: "Delete" }, { typing: false, selection: sel }), null, sel);
  assert.deepEqual(routeKey({ key: "d", meta: true }, scenes), { do: "duplicate" });
  assert.equal(routeKey({ key: "d", meta: true }, free), null);
  assert.deepEqual(routeKey({ key: "c", meta: true }, scenes), { do: "copy" });
  assert.deepEqual(routeKey({ key: "x", meta: true }, scenes), { do: "cut" });
  assert.equal(routeKey({ key: "c", meta: true }, free), null, "nothing to copy");
  assert.deepEqual(routeKey({ key: "v", meta: true }, free), { do: "paste" });
  assert.deepEqual(routeKey({ key: "a", meta: true }, free), { do: "selectAll" });
  assert.deepEqual(routeKey({ key: "z", meta: true }, free), { do: "undo" });
  assert.deepEqual(routeKey({ key: "Z", meta: true, shift: true }, free), { do: "redo" });
  assert.ok(keepsDefault({ do: "copy" }) && keepsDefault({ do: "paste" }) && keepsDefault({ do: "cut" }));
  assert.ok(!keepsDefault({ do: "split" }) && !keepsDefault({ do: "jump", dir: 1 }));
});

test("arrows: subtitle nudge first, ⌥ moves scenes, otherwise frame steps and cut jumps", () => {
  const cue: KeyContext = { typing: false, selection: "subtitle" };
  assert.deepEqual(routeKey({ key: "ArrowLeft" }, cue), { do: "nudgeSubtitles", dx: -1, dy: 0 });
  assert.deepEqual(routeKey({ key: "ArrowDown", shift: true }, cue), { do: "nudgeSubtitles", dx: 0, dy: 10 });
  assert.deepEqual(routeKey({ key: "ArrowLeft", alt: true }, scenes), { do: "moveScenes", delta: -1 });
  assert.deepEqual(routeKey({ key: "ArrowRight", alt: true }, scenes), { do: "moveScenes", delta: 1 });
  assert.equal(routeKey({ key: "ArrowRight", alt: true }, free), null);
  assert.deepEqual(routeKey({ key: "ArrowRight" }, scenes), { do: "step", frames: 1 });
  assert.deepEqual(routeKey({ key: "ArrowLeft", shift: true }, free), { do: "step", frames: -10 });
  assert.deepEqual(routeKey({ key: "ArrowUp" }, scenes), { do: "jump", dir: -1 });
  assert.deepEqual(routeKey({ key: "ArrowDown" }, free), { do: "jump", dir: 1 });
  assert.deepEqual(routeKey({ key: "Home" }, free), { do: "home" });
  assert.deepEqual(routeKey({ key: "End" }, free), { do: "end" });
});

test("transport, zoom and help", () => {
  assert.deepEqual(routeKey({ key: " ", code: "Space" }, free), { do: "togglePlay" });
  assert.deepEqual(routeKey({ key: "j" }, free), { do: "transport", key: "j" });
  assert.deepEqual(routeKey({ key: "K" }, free), { do: "transport", key: "k" }, "caps lock");
  assert.deepEqual(routeKey({ key: "l" }, free), { do: "transport", key: "l" });
  assert.deepEqual(routeKey({ key: "=", meta: true }, free), { do: "zoom", dir: 1 });
  assert.deepEqual(routeKey({ key: "+", meta: true, shift: true }, free), { do: "zoom", dir: 1 });
  assert.deepEqual(routeKey({ key: "-", meta: true }, free), { do: "zoom", dir: -1 });
  assert.deepEqual(routeKey({ key: "Z", shift: true }, free), { do: "zoomFit" });
  assert.deepEqual(routeKey({ key: "?", shift: true }, free), { do: "help" });
  assert.deepEqual(routeKey({ key: "Escape" }, free), { do: "escape" });
  assert.equal(routeKey({ key: "S", shift: true }, free), null, "⇧S is not split");
  assert.ok(SHORTCUTS.every((g) => g.items.length > 0));
});
