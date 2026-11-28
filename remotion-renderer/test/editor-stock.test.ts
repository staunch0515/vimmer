// The Stock dialog's pure parts (studio/stockFormat.ts) and the mocked shell's library: the shape
// that matches the video, the credit line, and an added file keeping its credit.
import assert from "node:assert/strict";
import { test } from "node:test";
import "./support/tsx.mjs";

const { orientationOf, creditLine } = await import("../editor/src/studio/stockFormat.ts");

test("a search matches the video's shape, and each result carries its author's credit", () => {
  assert.equal(orientationOf(JSON.stringify({ resolution: { width: 1080, height: 1920 } })), "portrait");
  assert.equal(orientationOf(JSON.stringify({ resolution: { width: 1920, height: 1080 } })), "landscape");
  assert.equal(orientationOf(JSON.stringify({ resolution: { width: 1080, height: 1080 } })), "square");
  assert.equal(orientationOf("not json"), null);
  assert.equal(creditLine({ kind: "image", author: "Joey Farina", provider: "pexels" }), "Photo by Joey Farina on Pexels");
  assert.equal(creditLine({ kind: "video", author: " ", provider: "pixabay" }), "Video from Pixabay");
});
