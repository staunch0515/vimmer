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

const { categoriesOf, searchPhotos, PHOTO_CATEGORIES } = await import("../editor/src/studio/photoSearch.ts");

test("the built-in photos are found by words of three languages, the closest first", () => {
  const photo = (id: string, category: string, title: string, words: string) => ({ id, category, title, words: words.split(" "), width: 3, height: 2, thumb: "" });
  const photos = [
    photo("shop", "city", "Bookshop window", "street 街道"),
    photo("book", "study", "Reading", "book pen 学习 看书 勉強 スマホ"),
    photo("odd", "new-kind", "Something", "thing"),
  ];
  const ids = (text: string, category: string | null = null) => searchPhotos(photos, text, category).map((p) => p.id);
  assert.deepEqual(ids(""), ["shop", "book", "odd"]);
  assert.deepEqual(ids("Books"), ["book", "shop"]);
  assert.deepEqual(ids("看书"), ["book"]);
  assert.deepEqual(ids("ｽﾏﾎ"), ["book"]);
  assert.deepEqual(ids("学习　pen"), ["book"]);
  assert.deepEqual(ids("book", "city"), ["shop"]);
  assert.deepEqual(ids("submarine"), []);
  assert.deepEqual(categoriesOf(photos).map((c) => [c.name, c.count]), [["Study", 1], ["City", 1], ["new-kind", 1]]);
});

test("every category of the photo catalog has a name", async () => {
  const { readFileSync } = await import("node:fs");
  const rows = readFileSync(new URL("../../scripts/photos/catalog.tsv", import.meta.url), "utf8").trim().split("\n").slice(1);
  assert.equal(rows.length, 196);
  for (const r of rows) assert.ok(PHOTO_CATEGORIES[r.split("\t")[1]], r);
});
