// "Import a video…": the review screen's logic (studio/videoImport.ts) on the mocked shell's
// made-up videos (studio/fakeImport.ts): scenes of a layout as one group, editing, dropping,
// choosing a part, a short list window for 165 cards, and the confirmation gate (nothing is sent
// to Claude without a yes, and only the text that was shown).
import assert from "node:assert/strict";
import { test } from "node:test";
import "./support/tsx.mjs";
import type { ImportModelPreview, ImportReview, ProjectSummary } from "../editor/src/studio/types.ts";

const vi = await import("../editor/src/studio/videoImport.ts");
const { createFakeVideoImport, FAKE_LONG_VIDEO, FAKE_SHORT_VIDEO } = await import("../editor/src/studio/fakeImport.ts");

const made: { name: string; timeline: unknown }[] = [];
const fakeImport = (noApiKey = false) =>
  createFakeVideoImport({
    stageMs: 1,
    noApiKey,
    makeProject: (name, orientation, durationMs, timeline) => {
      made.push({ name, timeline });
      return {
        dir: `/fake/${name}`,
        name,
        createdMs: 0,
        updatedMs: 0,
        lang: null,
        orientation,
        durationMs,
        origin: "generated",
        renders: 0,
        thumb: null,
        thumbVersion: 0,
      } as ProjectSummary;
    },
  });

/** Analyses `path` with the fake and resolves to its review. */
const analyse = async (f: ReturnType<typeof fakeImport>, path: string): Promise<{ review: ImportReview; stages: string[]; cached: boolean }> => {
  const stages: string[] = [];
  let off: () => void = () => undefined;
  const done = new Promise<ImportReview>((resolve, reject) => {
    void f
      .onVideoImport({
        progress: (p) => stages.push(p.stage),
        analysed: (a) => (a.ok && a.review ? resolve(a.review) : reject(new Error(a.error))),
      })
      .then((u) => (off = u));
  });
  const started = await f.videoImportStart(path);
  const review = await done;
  off();
  return { review, stages, cached: started.cached };
};

test("scenes that share a layout are one group; a scene with rows in turn stays alone", async () => {
  const { review, stages } = await analyse(fakeImport(), FAKE_SHORT_VIDEO);
  assert.deepEqual([...new Set(stages)], ["frames", "shots", "text", "speech", "music", "outline"], "the analysis reports its stages in order");
  const items = vi.itemsOf(review, 1);
  assert.deepEqual(
    items.map((i) => (i.kind === "group" ? `group ${i.layout} ${i.scenes.join(",")}` : `scene ${i.n}`)),
    ["scene 1", "scene 2", "group A 3,4,5", "scene 6", "scene 7", "scene 8"],
  );
  // Closed, a group is one row; open, its scenes follow it.
  assert.equal(vi.rowsOf(items, new Set()).length, 6);
  const open = vi.rowsOf(items, new Set(["A"]));
  assert.equal(open.length, 9);
  assert.deepEqual(
    open.slice(2, 6).map((r) => (r.kind === "scene" ? `${r.n}${r.member ? "*" : ""}` : "g")),
    ["g", "3*", "4*", "5*"],
  );
});

test("a group changes library scene together; each card keeps its own text", async () => {
  const f = fakeImport();
  const { review } = await analyse(f, FAKE_SHORT_VIDEO);
  let d = vi.initialDraft(review);
  const group = vi.itemsOf(review, 1).find((i) => i.kind === "group")!;
  const maps = await f.videoImportRemap(review.id, vi.scenesOf(group), "statement");
  d = vi.applyMappings(d, maps);
  assert.deepEqual(
    [3, 4, 5].map((n) => d.scenes[n].template),
    ["statement", "statement", "statement"],
  );
  assert.notDeepEqual(d.scenes[3].values, d.scenes[4].values);
  assert.equal(d.scenes[2].template, "highlight-rows", "other scenes are untouched");
  await assert.rejects(f.videoImportRemap(review.id, [3], "no-such-scene"));
});

test("editing text and narration, and dropping scenes, end up in what is created", async () => {
  const f = fakeImport();
  const { review } = await analyse(f, FAKE_SHORT_VIDEO);
  let d = vi.initialDraft(review);
  d = vi.setValue(d, 1, "title", "Garden Words, again");
  d = vi.setSpeech(d, 7, "Little and often.");
  d = vi.toggleDropped(d, [4, 5]);
  assert.deepEqual(vi.partSummary(review, d, 1), {
    kept: 6,
    dropped: 2,
    durationMs: 4000 + 14_000 + 6000 + 12_000 + 5000 + 5000,
  });
  // Dropping a set that is all dropped keeps it again; a mixed set is dropped.
  assert.equal(vi.toggleDropped(d, [4, 5]).scenes[4].dropped, false);
  assert.equal(vi.toggleDropped(d, [3, 4]).scenes[3].dropped, true);
  const edits = vi.editsOf(d);
  assert.equal(edits.length, review.scenes.length, "every scene is sent, dropped ones marked");
  assert.equal(edits.find((e) => e.n === 1)!.values.title, "Garden Words, again");
  assert.equal(edits.find((e) => e.n === 7)!.speech, "Little and often.");
  assert.deepEqual(
    edits.filter((e) => e.dropped).map((e) => e.n),
    [4, 5],
  );
  assert.equal(vi.setSpeech(d, 7, null).scenes[7].speech, null, "back to unknown: no narration");
  const out = await f.videoImportCreate({
    review: review.id,
    edits,
    part: 1,
    name: "My garden",
    mappedBy: null,
    modelRequest: null,
  });
  assert.equal(out.scenes, 6);
  assert.equal(made.at(-1)!.name, "My garden");
  const tl = made.at(-1)!.timeline as {
    scenes: { id: string; narration?: { text: string } }[];
  };
  assert.equal(tl.scenes.length, 6);
  assert.ok(tl.scenes.some((s) => s.narration?.text === "Little and often."));
});

test("flags say what to look at: left out, shortened, uncertain, unknown speech, too long", async () => {
  const { review } = await analyse(fakeImport(), FAKE_SHORT_VIDEO);
  const d = vi.initialDraft(review);
  const lib = (id: string) => review.library.find((l) => l.id === id);
  const kinds = (n: number, draft = d) =>
    vi
      .flagsOf(
        review.scenes.find((s) => s.n === n)!,
        draft.scenes[n],
        lib(draft.scenes[n].template),
      )
      .map((f) => f.kind);
  assert.ok(kinds(8).includes("left-out"));
  assert.ok(kinds(6).includes("shortened"));
  assert.ok(kinds(3).includes("uncertain"), "a phonetic line read from the screen");
  assert.ok(kinds(7).includes("speech-unknown"));
  assert.deepEqual(kinds(1), []);
  const long = vi.setValue(d, 1, "title", "x".repeat(80));
  assert.ok(kinds(1, long).includes("too-long"));
  assert.ok(kinds(1, vi.setValue(d, 1, "title", " ")).includes("example"), "a required field left empty");
  const g = vi.groupFlags(review, d, [3, 4, 5], lib);
  assert.deepEqual(g, [{ kind: "uncertain", count: 3 }]);
});

test("a long video: parts, one chosen, 165 cards in one group, and a short list window", async () => {
  const f = fakeImport();
  const { review } = await analyse(f, FAKE_LONG_VIDEO);
  assert.equal(review.scenes.length, 167);
  assert.ok(review.parts.length >= 4, `${review.parts.length} parts`);
  assert.ok(review.parts.every((p) => p.durationMs <= 570_000));
  assert.equal(
    review.parts.reduce((t, p) => t + p.scenes, 0),
    167,
    "every scene is in one part",
  );
  const p2 = vi.scenesInPart(review, 2);
  assert.equal(p2[0].n, review.parts[1].first);
  assert.equal(p2.at(-1)!.n, review.parts[1].last);
  const items = vi.itemsOf(review, 2);
  assert.equal(items.length, 1, "part 2 is cards only: one group");
  assert.equal(vi.scenesOf(items[0]).length, review.parts[1].scenes);
  assert.equal(vi.projectName(review, 2), `long-course remake (part 2 of ${review.parts.length})`);
  // Open, the group has every card, but only those in view are drawn.
  const rows = vi.rowsOf(vi.itemsOf(review, 1), new Set(["A"]));
  const w = vi.windowOf(30 * 60, 480, 60, rows.length);
  assert.ok(w.end - w.start <= 20, `${w.end - w.start} rows drawn`);
  assert.deepEqual(vi.windowOf(0, 480, 60, 3), { start: 0, end: 3 });
  // Making part 2 makes only its scenes.
  const out = await f.videoImportCreate({
    review: review.id,
    edits: vi.editsOf(vi.initialDraft(review)),
    part: 2,
    name: "",
    mappedBy: null,
    modelRequest: null,
  });
  assert.equal(out.scenes, review.parts[1].scenes);
});

test("a video analysed before opens at once", async () => {
  const f = fakeImport();
  const first = await analyse(f, FAKE_SHORT_VIDEO);
  assert.equal(first.cached, false);
  const again = await analyse(f, FAKE_SHORT_VIDEO);
  assert.equal(again.cached, true);
  assert.deepEqual(again.stages, ["outline"]);
});

test("nothing is sent to Claude without a yes, and only the text that was shown", async () => {
  const f = fakeImport();
  const { review } = await analyse(f, FAKE_SHORT_VIDEO);
  const d = vi.initialDraft(review);
  const sent: string[] = [];
  const api = {
    videoImportModelPreview: f.videoImportModelPreview,
    videoImportModelMap: async (id: string, edits: Parameters<typeof f.videoImportModelMap>[1], message: string) => {
      sent.push(message);
      return f.videoImportModelMap(id, edits, message);
    },
  };
  let shown: ImportModelPreview | null = null;
  // Cancel (the default): nothing goes.
  assert.equal(await vi.askModel(api, review.id, d, async (p) => ((shown = p), false)), null);
  assert.equal(sent.length, 0);
  assert.ok(shown && (shown as ImportModelPreview).message.includes("Garden Words"));
  assert.ok(!(shown as ImportModelPreview).message.includes("data:image"), "no picture is in the text");
  // Anything but a plain yes is no.
  assert.equal(await vi.askModel(api, review.id, d, async () => "yes" as unknown as boolean), null);
  assert.equal(sent.length, 0);
  // Yes: the very text shown is sent, once; the reply changes the draft.
  const got = await vi.askModel(api, review.id, d, async (p) => ((shown = p), true));
  assert.deepEqual(sent, [(shown as unknown as ImportModelPreview).message]);
  assert.ok(got && got.result.ok);
  const after = vi.withModelResult(d, got.result);
  assert.equal(after.scenes[7].template, "quote");
  assert.ok(got.result.rejected.length > 0, "what was turned down is shown");
  // A failed reply leaves the draft as it was.
  assert.equal(vi.withModelResult(d, { ...got.result, ok: false }), d);
  // The text must be the one the scenes give now.
  await assert.rejects(f.videoImportModelMap(review.id, vi.editsOf(vi.toggleDropped(d, [2])), (shown as unknown as ImportModelPreview).message));
});

test("without an API key the confirmation says so and a yes sends nothing", async () => {
  const f = fakeImport(true);
  const { review } = await analyse(f, FAKE_SHORT_VIDEO);
  let calls = 0;
  const api = {
    videoImportModelPreview: f.videoImportModelPreview,
    videoImportModelMap: async () => (calls++, null as never),
  };
  let preview: ImportModelPreview | null = null;
  assert.equal(await vi.askModel(api, review.id, vi.initialDraft(review), async (p) => ((preview = p), true)), null);
  assert.equal(calls, 0);
  assert.equal((preview as unknown as ImportModelPreview).keyPresent, false);
  assert.ok((preview as unknown as ImportModelPreview).noKeyMessage);
});

test("the stages and the clock read as the dialog shows them", () => {
  assert.equal(vi.stageIndex("text"), 2);
  assert.equal(vi.stageIndex("unknown"), 0);
  assert.equal(vi.clock(35 * 60_000), "35:00");
  assert.equal(vi.seconds(4000), "4.0 s");
  assert.equal(vi.partLabel({ part: 1, first: 1, last: 46, scenes: 46, durationMs: 569_000 }, 4), "Part 1 of 4 · scenes 1–46 · 9:29");
});

test("a row's highlight timed by hand no longer follows the narration's words", async () => {
  const { reducer } = await import("../editor/src/state.ts");
  type T = Parameters<typeof reducer>[0]["timeline"];
  const timeline = {
    fps: 30,
    resolution: { width: 1920, height: 1080 },
    subtitles: [],
    scenes: [
      {
        id: "rows",
        duration_ms: 9000,
        text: "",
        highlights: [],
        image: null,
        motion: "static",
        audio: null,
        narration: { text: "Plant the seed." },
        layers: [{ id: "step-1-hl", kind: "shape", x: 0.1, y: 0.2, width: 0.8, height: 0.1, fill: "#fff", start_ms: 500, end_ms: 2000, cue: "Plant the seed." }],
      },
    ],
  } as unknown as T;
  const start = { timeline, selection: { kind: "none" } as const, history: [], future: [] };
  const layer = (s: ReturnType<typeof reducer>) => s.timeline.scenes[0].layers![0] as { cue?: string; start_ms?: number; opacity?: number };
  const faded = reducer(start, { type: "patchLayer", sceneIndex: 0, index: 0, patch: { opacity: 0.5 } });
  assert.equal(layer(faded).cue, "Plant the seed.", "other changes keep it");
  const moved = reducer(start, { type: "patchLayer", sceneIndex: 0, index: 0, patch: { start_ms: 1200 } });
  assert.equal(layer(moved).cue, undefined);
  assert.equal(layer(moved).start_ms, 1200);
  const ended = reducer(start, { type: "patchLayer", sceneIndex: 0, index: 0, patch: { end_ms: 3000 } });
  assert.ok(!("cue" in (layer(ended) as object)));
});
