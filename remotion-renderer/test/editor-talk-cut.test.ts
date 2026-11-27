// P3-4 口播剪辑 (docs/P3-4-口播剪辑-报告.md): editing a talking take by editing its transcript.
// Covers editor/src/talkCut.ts: span algebra, pauses from the sound, aligning the recognizer's
// words to it (on a real `say` take recognized by whisper: test/fixtures/talk-take.json), fillers
// in zh/en/ja, retakes, scenes ⇄ transcript round trips, keeping the user's content across
// re-cuts, padding/snapping invariants, the cues, and a 10,000-word transcript.
import assert from "node:assert/strict";
import { test } from "node:test";
import { readFileSync } from "node:fs";
import "./support/tsx.mjs";
import type { Scene, VideoTimeline } from "../src/types/timeline.ts";

const tc = await import("../editor/src/talkCut.ts");
type Span = { start: number; end: number };

const fixture = JSON.parse(readFileSync(new URL("./fixtures/talk-take.json", import.meta.url), "utf8")) as {
  file_ms: number;
  silences_ffmpeg: [number, number][];
  words: { text: string; start_ms: number; end_ms: number; joined?: boolean }[];
  wave: { per_second: number; peaks: number[] };
};
const realWave = { perSecond: fixture.wave.per_second, peaks: fixture.wave.peaks };
const S = (start: number, end: number): Span => ({ start, end });
const W = (text: string, start: number, end: number) => ({ text, start_ms: start, end_ms: end });

// ---- spans -----------------------------------------------------------------------------------

test("span algebra (table)", () => {
  const rows: { name: string; got: Span[]; want: Span[] }[] = [
    { name: "normalize sorts and joins", got: tc.normalize([S(50, 60), S(0, 10), S(5, 20), S(20, 30)]), want: [S(0, 30), S(50, 60)] },
    { name: "normalize drops empty and clamps", got: tc.normalize([S(-5, 3), S(7, 7), S(90, 120)], 100), want: [S(0, 3), S(90, 100)] },
    { name: "union", got: tc.union([S(0, 10)], [S(10, 15), S(30, 40)]), want: [S(0, 15), S(30, 40)] },
    { name: "subtract middle", got: tc.subtract([S(0, 100)], [S(40, 60)]), want: [S(0, 40), S(60, 100)] },
    { name: "subtract edges and many", got: tc.subtract([S(0, 100), S(200, 300)], [S(-10, 10), S(90, 210), S(250, 260)]), want: [S(10, 90), S(210, 250), S(260, 300)] },
    { name: "subtract all", got: tc.subtract([S(10, 20)], [S(0, 30)]), want: [] },
    { name: "subtract nothing", got: tc.subtract([S(10, 20)], [S(30, 40)]), want: [S(10, 20)] },
    { name: "intersect", got: tc.intersect([S(0, 50), S(60, 100)], [S(40, 70)]), want: [S(40, 50), S(60, 70)] },
    { name: "closeGaps under a frame", got: tc.closeGaps([S(0, 100), S(120, 200), S(240, 300)], 33.4), want: [S(0, 200), S(240, 300)] },
  ];
  for (const r of rows) assert.deepEqual(r.got, r.want, r.name);
  assert.equal(tc.spanTotal([S(0, 10), S(20, 25)]), 15);
  assert.equal(tc.spanAt([S(0, 10), S(20, 30)], 25), 1);
  assert.equal(tc.spanAt([S(0, 10), S(20, 30)], 15), -1);
  assert.equal(tc.spanAt([S(0, 10), S(20, 30)], 10), -1, "end is exclusive");
});

test("cut time ⇄ file time and playback skipping", () => {
  const segs = [S(1000, 2000), S(5000, 5500)];
  assert.equal(tc.cutTimeOf(segs, 1500), 500);
  assert.equal(tc.cutTimeOf(segs, 5100), 1100);
  assert.equal(tc.cutTimeOf(segs, 3000), null);
  assert.equal(tc.fileTimeOf(segs, 1100), 5100);
  assert.equal(tc.fileTimeOf(segs, 1500), null);
  assert.equal(tc.playFrom(segs, 2500), 5000);
  assert.equal(tc.playFrom(segs, 1200), 1200);
  assert.equal(tc.playFrom(segs, 6000), null);
});

// ---- the sound -----------------------------------------------------------------------------------

/** A wave at 50/s: loud (100) inside `speech`, quiet (`floor`) elsewhere. */
const synthWave = (ms: number, speech: Span[], floor = 0) => ({
  perSecond: 50,
  peaks: Array.from({ length: Math.ceil(ms / 20) }, (_, i) => (speech.some((s) => i * 20 >= s.start && i * 20 < s.end) ? 100 : floor)),
});

test("silence detection: thresholds and the noise floor", () => {
  const speech = [S(0, 1000), S(1300, 2000), S(2700, 3000), S(4500, 5000)];
  const wave = synthWave(6000, speech);
  const rows: { min: number; want: Span[] }[] = [
    { min: 200, want: [S(1000, 1300), S(2000, 2700), S(3000, 4500), S(5000, 6000)] },
    { min: 600, want: [S(2000, 2700), S(3000, 4500), S(5000, 6000)] },
    { min: 1000, want: [S(3000, 4500), S(5000, 6000)] },
    { min: 2000, want: [] },
  ];
  for (const r of rows) assert.deepEqual(tc.silences(wave, 6000, r.min), r.want, `min ${r.min}`);
  // A noisy recording: the floor rises, the same pauses are found.
  const noisy = synthWave(6000, speech, 14);
  assert.deepEqual(tc.silences(noisy, 6000, 600), [S(2000, 2700), S(3000, 4500), S(5000, 6000)]);
  // The real take: every pause ffmpeg's silencedetect (-40 dB, 250 ms) finds, within 2 peaks.
  const found = tc.silences(realWave, fixture.file_ms, 200);
  for (const [a, b] of fixture.silences_ffmpeg) {
    assert.ok(found.some((s) => Math.abs(s.start - a) <= 60 && Math.abs(s.end - b) <= 60), `pause ${a}-${b} found`);
  }
});

test("pause removal keeps the breath gap and the pads, never touches speech", () => {
  const speech = [S(500, 1000), S(1300, 2000), S(3500, 4000)];
  const doc = tc.makeDoc("a.mp4", 5000, [W("一,", 500, 1000), W("二,", 1300, 2000), W("三。", 3500, 4000)], synthWave(5000, speech));
  const opts = { ...tc.DEFAULT_CUT, silenceMs: 600, keepPauseMs: 300 };
  const cuts = tc.pauseCuts(doc, opts);
  // The 1.5 s pause keeps 150 + 150 ms, the 1 s tail 150 ms; the 500 ms lead-in is under the threshold.
  assert.deepEqual(cuts, [S(2150, 3350), S(4150, 5000)]);
  for (const c of cuts) for (const s of speech) assert.equal(tc.overlap(c, s), 0);
  // The 300 ms pause between 一 and 二 stays (below the threshold).
  const kept = tc.subtract([S(0, 5000)], cuts);
  assert.equal(tc.spanTotal(kept), 5000 - 1200 - 850);
  // A lead-in over the threshold keeps only the pad before the first word.
  assert.deepEqual(tc.pauseCuts(doc, { ...opts, silenceMs: 400 })[0], S(0, 350));
  // A larger breath gap never cuts into the pads either.
  const wide = tc.pauseCuts(doc, { ...opts, keepPauseMs: 1000 });
  assert.deepEqual(wide[0], S(2500, 3000));
  // Without peaks, the gaps between words are the pauses.
  const plain = tc.makeDoc("a.mp4", 5000, [W("一,", 500, 1000), W("二,", 1300, 2000), W("三。", 3500, 4000)], null);
  assert.deepEqual(tc.pauseCuts(plain, opts), cuts);
});

// ---- alignment on a real take ---------------------------------------------------------------------

test("aligning whisper's words to the sound (real take)", () => {
  const raw = tc.fromRaw(fixture.words);
  // What the recognizer got: 嗯 inside the 1.7 s pause, 然后 inside the 2.2 s pause.
  const um = raw.find((w) => w.text.startsWith("嗯"))!;
  assert.ok(um.start < 3400 && um.end < 4000, "whisper puts 嗯 into the pause after 剪辑");
  const doc = tc.makeDoc("talk.mp4", fixture.file_ms, fixture.words, realWave);
  assert.equal(doc.alignment, "sound");
  assert.ok(doc.moved >= 20, `${doc.moved} words moved`);
  const quiet = fixture.silences_ffmpeg.map(([a, b]) => S(a + 40, b - 40));
  for (const w of doc.words) {
    for (const q of quiet) assert.ok(tc.overlap({ start: w.start, end: w.end }, q) === 0, `“${w.text}” ${w.start}-${w.end} is not in the pause ${q.start}-${q.end}`);
  }
  const at = (t: string) => doc.words.find((w) => w.text.startsWith(t))!;
  assert.ok(Math.abs(at("嗯").start - 5090) <= 60, `嗯 at ${at("嗯").start}`);
  assert.ok(Math.abs(at("然").start - 11835) <= 60, `然 at ${at("然").start}`);
  assert.ok(Math.abs(at("呃").start - 18000) <= 60, `呃 at ${at("呃").start}`);
  // Times only go forward, and the cut points lie in the pauses between words.
  for (let i = 1; i < doc.words.length; i += 1) assert.ok(doc.words[i].start >= doc.words[i - 1].end);
  for (let i = 0; i < doc.words.length; i += 1) {
    assert.ok(doc.cuts[i] <= doc.words[i].start && (i === 0 || doc.cuts[i] >= doc.words[i - 1].end), `cut before ${i}`);
  }
  // Without peaks the recognizer's times stay.
  const plain = tc.makeDoc("talk.mp4", fixture.file_ms, fixture.words, null);
  assert.equal(plain.alignment, "recognizer");
  assert.equal(plain.words[13].start, fixture.words[13].start_ms);
});

test("snap: a cut point moves to the quietest place near the pad, never into a word", () => {
  // Quiet dip at 1400–1420 inside a noisy pause 1200–1600.
  const peaks = Array.from({ length: 100 }, (_, i) => (i * 20 < 1200 || i * 20 >= 1600 ? 120 : i * 20 >= 1400 && i * 20 < 1420 ? 1 : 30));
  const wave = { perSecond: 50, peaks };
  const opts = { ...tc.DEFAULT_CUT, padBeforeMs: 150, snapMs: 100 };
  const t = tc.cutPoint(1200, 1600, "before", opts, wave);
  assert.ok(t >= 1400 && t < 1420, `snapped to ${t}`);
  // A short pause: in between, by the pads' ratio.
  const short = tc.cutPoint(1000, 1060, "before", tc.DEFAULT_CUT, wave);
  assert.ok(short > 1000 && short < 1060);
  // Overlapping words: the middle.
  assert.equal(tc.cutPoint(1000, 900, "before", tc.DEFAULT_CUT, wave), 950);
});

// ---- fillers and retakes ------------------------------------------------------------------------

test("fillers: zh / en / ja lists, 'alone' entries only as a phrase of their own", () => {
  const zh = tc.makeDoc("z.mp4", 9000, [
    W("嗯,", 0, 300), W("这", 400, 500), W("个", 500, 600), W("功", 600, 700), W("能", 700, 800), W("就", 800, 900), W("是", 900, 1000),
    W("好", 1000, 1100), W("用。", 1100, 1300), W("就", 1500, 1600), W("是,", 1600, 1700), W("呃", 2000, 2100), W("那", 2400, 2500), W("个,", 2500, 2600), W("然", 3000, 3100), W("后", 3100, 3200), W("呢", 3200, 3300),
  ], null);
  const hz = tc.fillerHits(zh, tc.DEFAULT_FILLERS.zh).map((h) => h.text);
  // 这个功能 / 就是好用 / 然后呢 are words here; 就是, 那个, are fillers.
  assert.deepEqual(hz, ["嗯,", "就是,", "呃", "那个,"]);
  const en = tc.makeDoc("e.mp4", 9000, [
    W(" Um,", 0, 200), W(" I", 300, 400), W(" like", 400, 500), W(" this.", 500, 700), W(" So,", 1000, 1100), W(" you", 1200, 1300), W(" know,", 1300, 1400), W(" uh", 1700, 1800), W(" it", 2100, 2200), W(" works.", 2200, 2400),
  ], null);
  assert.deepEqual(tc.fillerHits(en, tc.DEFAULT_FILLERS.en).map((h) => h.text), ["Um,", "So,", "you know,", "uh"]);
  const ja = tc.makeDoc("j.mp4", 9000, [W("えー", 0, 300), W("、", 300, 320), W("あの", 600, 800), W("、", 800, 820), W("その", 900, 1000), W("本", 1000, 1100), W("です。", 1100, 1300), W("えっと", 1600, 1900)], null);
  assert.deepEqual(tc.fillerHits(ja, tc.DEFAULT_FILLERS.ja).map((h) => h.text), ["えー", "あの", "えっと"]);
  // The user's own list (parsed from the text field) and a corrected word.
  const list = { always: tc.parseFillerText("嗯、 好， 呃\n"), alone: [] };
  assert.deepEqual(list.always, ["嗯", "好", "呃"]);
  assert.deepEqual(tc.fillerHits(zh, list).map((h) => h.a), [0, 7, 11]);
  const fixed = tc.fixWord(zh, tc.freshState(zh), 7, "很");
  assert.deepEqual(tc.fillerHits(zh, list, fixed).map((h) => h.a), [0, 11]);
  // Real take: 嗯, 就是, 然后, 呃, 那个, — and removing them removes their sound.
  const doc = tc.makeDoc("talk.mp4", fixture.file_ms, fixture.words, realWave);
  const hits = tc.fillerHits(doc, tc.DEFAULT_FILLERS.zh);
  assert.deepEqual(hits.map((h) => h.text), ["嗯,", "就是,", "然后,", "呃,", "那个,"]);
  const st = tc.removeHits(doc, tc.freshState(doc), hits);
  for (const h of hits) for (let i = h.a; i <= h.b; i += 1) assert.equal(tc.wordKept(st, doc.words[i]), false);
  assert.ok(doc.words.filter((w) => tc.wordKept(st, w)).length === doc.words.length - 8);
});

test("retakes: suggested, never applied by themselves; keeping one removes the other", () => {
  const doc = tc.makeDoc("talk.mp4", fixture.file_ms, fixture.words, realWave);
  const groups = tc.retakes(doc, tc.DEFAULT_FILLERS.zh);
  assert.equal(groups.length, 1);
  assert.deepEqual(groups[0].takes.map((t) => t.text), ["我们先录一段话。", "我们先录一段话。"]);
  assert.equal(groups[0].keep, 1);
  const st = tc.keepTake(doc, tc.freshState(doc), groups[0], 1);
  const g = groups[0];
  assert.equal(tc.wordKept(st, doc.words[g.takes[0].a]), false);
  assert.equal(tc.wordKept(st, doc.words[g.takes[1].a]), true);
  // Keeping a take never brings back a pause that was shortened.
  const short = { ...tc.freshState(doc), kept: tc.subtract([{ start: 0, end: doc.fileMs }], tc.pauseCuts(doc)) };
  const kept = tc.keepTake(doc, short, g, 1);
  assert.deepEqual(tc.intersect(kept.kept, tc.pauseCuts(doc)), []);
  // A cut take chosen again comes back.
  const both = tc.keepTake(doc, tc.keepTake(doc, short, g, 1), g, 0);
  assert.equal(tc.wordKept(both, doc.words[g.takes[0].a]), true);
  assert.equal(tc.wordKept(both, doc.words[g.takes[1].a]), false);
  // A restart counts; a filler clause in between does not break the group; different sentences do not match.
  const d2 = tc.makeDoc("x.mp4", 9000, [
    W("我", 0, 100), W("们", 100, 200), W("先", 200, 300), W("录,", 300, 400), W("嗯,", 600, 700), W("我", 900, 1000), W("们", 1000, 1100), W("先", 1100, 1200), W("录", 1200, 1300), W("一", 1300, 1400), W("段", 1400, 1500), W("话。", 1500, 1600),
    W("今", 2000, 2100), W("天", 2100, 2200), W("下", 2200, 2300), W("雨。", 2300, 2400),
  ], null);
  const g2 = tc.retakes(d2, tc.DEFAULT_FILLERS.zh);
  assert.equal(g2.length, 1);
  assert.deepEqual(g2[0].takes.map((t) => t.text), ["我们先录,", "我们先录一段话。"]);
  assert.ok(tc.similarity("今天天气很好", "今天天气真好") >= 0.75);
  assert.ok(tc.similarity("今天天气很好", "我们出去走走") < 0.5);
});

// ---- editing state ----------------------------------------------------------------------------------

const simpleDoc = () =>
  tc.makeDoc("asset:m_take", 10_000, [
    W("一", 1000, 1300), W("二,", 1300, 1700), W("三", 2500, 2800), W("四。", 2800, 3200), W("五", 4000, 4400), W("六。", 4400, 5000),
  ], synthWave(10_000, [S(1000, 1700), S(2500, 3200), S(4000, 5000)]));

test("delete and restore words; restoring gives back exactly what was there", () => {
  const doc = simpleDoc();
  const s0 = tc.freshState(doc);
  const s1 = tc.setWords(doc, s0, 2, 3, false);
  assert.deepEqual(doc.words.map((w) => tc.wordKept(s1, w)), [true, true, false, false, true, true]);
  // The cut runs from the pad before 三 to the pad before 五: the pause before 三 stays.
  assert.deepEqual(s1.kept, [S(0, doc.cuts[2]), S(doc.cuts[4], 10_000)]);
  assert.ok(doc.cuts[2] <= 2500 && doc.cuts[2] >= 2500 - 100);
  const s2 = tc.setWords(doc, s1, 2, 3, true);
  assert.deepEqual(s2.kept, s0.kept);
  // toggle: all kept → delete; some deleted → restore.
  const t1 = tc.toggleWords(doc, s0, 3, 2);
  assert.deepEqual(t1.kept, s1.kept);
  const t2 = tc.toggleWords(doc, t1, 1, 2);
  assert.deepEqual(doc.words.map((w) => tc.wordKept(t2, w)), [true, true, true, false, true, true]);
  // Corrections change text only.
  const f = tc.fixWord(doc, s0, 0, "壹");
  assert.equal(tc.wordText(doc, f, 0), "壹");
  assert.deepEqual(f.kept, s0.kept);
  assert.deepEqual(tc.fixWord(doc, f, 0, "一").fixes, {});
});

// ---- scenes ⇄ transcript ---------------------------------------------------------------------------

const baseTimeline = (scenes: Scene[]): VideoTimeline => ({ fps: 30, resolution: { width: 1920, height: 1080 }, scenes, subtitles: [] });
const plainScene = (id: string, extra: Partial<Scene> = {}): Scene => ({ id, duration_ms: 3000, text: null, highlights: [], image: null, motion: "static", audio: null, narration: null, ...extra });

const apply = (t: VideoTimeline, doc: ReturnType<typeof simpleDoc>, state: ReturnType<typeof tc.freshState>, run: ReturnType<typeof tc.pickRun>, opts = tc.DEFAULT_CUT) => {
  const plan = tc.planSegments(doc, state, opts, 30);
  return tc.applyCut({ timeline: t, src: doc.src, fileMs: doc.fileMs, run, insertAfter: 0, segments: plan.segments });
};

test("round trip: cut → scenes → transcript state → same scenes", () => {
  const doc = simpleDoc();
  const t0 = baseTimeline([plainScene("intro", { text: "Hi" }), plainScene("outro", { text: "Bye" })]);
  let st = tc.removeHits(doc, tc.freshState(doc), [{ a: 2, b: 3, text: "" }]);
  st = { ...st, kept: tc.subtract(st.kept, tc.pauseCuts(doc)) };
  const r1 = apply(t0, doc, st, null);
  assert.equal(r1.first, 1);
  const made = r1.timeline.scenes.slice(r1.first, r1.first + r1.count);
  assert.deepEqual(r1.timeline.scenes.map((s) => s.id).slice(-1), ["outro"]);
  for (const s of made) {
    assert.equal(s.duration_mode, "clip");
    assert.equal(s.video?.src, "asset:m_take");
    assert.equal(s.video?.volume, 1);
    assert.ok(s.duration_ms >= 500);
  }
  // Back: the run is found and stands for the same kept spans.
  const run = tc.pickRun(r1.timeline, doc.src, doc.fileMs, r1.first)!;
  assert.deepEqual(run, { from: 1, to: r1.first + r1.count - 1, src: doc.src });
  const back = tc.stateFromRun(r1.timeline, run, doc.fileMs);
  const plan = tc.planSegments(doc, st, tc.DEFAULT_CUT, 30);
  assert.deepEqual(back.kept, tc.normalize(plan.segments));
  // Applying it again changes nothing.
  const r2 = apply(r1.timeline, doc, back, run);
  assert.deepEqual(r2.timeline, r1.timeline);
  // 按句分幕: one scene per sentence, continuing each other; read back as splits; re-applied the same.
  const bs = { ...tc.DEFAULT_CUT, bySentence: true };
  const r3 = apply(t0, doc, tc.freshState(doc), null, bs);
  const scenes3 = r3.timeline.scenes.slice(r3.first, r3.first + r3.count);
  assert.equal(scenes3.length, 3);
  for (let k = 1; k < scenes3.length; k += 1) assert.equal(scenes3[k].video!.trim_start_ms, scenes3[k - 1].video!.trim_end_ms);
  const run3 = tc.pickRun(r3.timeline, doc.src, doc.fileMs, r3.first)!;
  const back3 = tc.stateFromRun(r3.timeline, run3, doc.fileMs);
  assert.equal(back3.splits.length, 2);
  const r4 = apply(r3.timeline, doc, back3, run3);
  assert.deepEqual(r4.timeline, r3.timeline);
});

/** Three sentences of four 400 ms characters each, 800 ms apart. */
const longDoc = () => {
  const words: ReturnType<typeof W>[] = [];
  const speech: Span[] = [];
  let t = 1000;
  for (const sentence of ["今天天气。", "我们出门。", "去看大海。"]) {
    const chars = [...sentence.slice(0, 3), sentence.slice(3)];
    for (const c of chars) {
      words.push(W(c, t, t + 400));
      t += 400;
    }
    speech.push(S(t - 1600, t));
    t += 800;
  }
  return tc.makeDoc("asset:m_take", t + 1000, words, synthWave(t + 1000, speech));
};

test("re-cuts keep the user's content on the scene with the largest overlap, and say what moved", () => {
  const doc = longDoc();
  const t0 = baseTimeline([plainScene("intro", { text: "Hi" })]);
  const bs = { ...tc.DEFAULT_CUT, bySentence: true };
  const r1 = apply(t0, doc, tc.freshState(doc), null, bs);
  assert.equal(r1.count, 3);
  // The user decorates the three sentence scenes.
  const scenes = r1.timeline.scenes.map((s, i) =>
    i === r1.first ? { ...s, id: "s-one", text: "第一句" } : i === r1.first + 1 ? { ...s, id: "s-two", layers: [{ id: "L", kind: "text", text: "标题" } as never], transition_in: { kind: "fade", duration_ms: 300 } as never } : i === r1.first + 2 ? { ...s, id: "s-three" } : s,
  );
  const t1 = { ...r1.timeline, scenes };
  const run = tc.pickRun(t1, doc.src, doc.fileMs, r1.first)!;
  let st = tc.stateFromRun(t1, run, doc.fileMs);
  // Delete 出 (part of sentence two) — "s-two" still has the largest overlap with its piece.
  st = tc.setWords(doc, st, 6, 6, false);
  const r2 = apply(t1, doc, st, run);
  const ids = r2.timeline.scenes.map((s) => s.id);
  assert.deepEqual(ids.filter((x) => !x.startsWith("m_take")), ["intro", "s-one", "s-two", "s-three"]);
  const two = r2.timeline.scenes.find((s) => s.id === "s-two")!;
  assert.equal(two.layers?.length, 1);
  assert.ok(two.transition_in);
  assert.equal(r2.count, 4, "sentence two is now two pieces");
  assert.ok(r2.notes.join().includes("4 scenes"));
  // Delete the whole of sentence two: its layer and transition move to a scene without content (s-three), and the note says so.
  let st2 = tc.stateFromRun(t1, run, doc.fileMs);
  st2 = tc.setWords(doc, st2, 4, 7, false);
  const r3 = apply(t1, doc, st2, run);
  const ids3 = r3.timeline.scenes.map((s) => s.id);
  assert.deepEqual(ids3, ["intro", "s-one", "s-two"]);
  assert.ok(r3.warnings.some((w) => w.includes("s-two") && w.includes("layers")), r3.warnings.join("\n"));
  assert.ok(r3.notes.some((n) => n.includes("s-three")), r3.notes.join("\n"));
  // The text of s-one and the layer of s-two both survive.
  assert.equal(r3.timeline.scenes.find((s) => s.id === "s-one")!.text, "第一句");
  assert.equal(r3.timeline.scenes.find((s) => s.id === "s-two")!.layers?.length, 1);
  // Nowhere to go: both remaining scenes carry content → it is dropped, loudly.
  const t2 = { ...t1, scenes: t1.scenes.map((s) => (s.id === "s-three" ? { ...s, text: "第三句" } : s)) };
  const r4 = apply(t2, doc, st2, tc.pickRun(t2, doc.src, doc.fileMs, 1));
  assert.ok(r4.warnings.some((w) => w.includes("s-two") && w.includes("deleted")), r4.warnings.join("\n"));
  // Restoring a cut between two scenes merges them: the larger keeps its id, the other's content moves or is reported.
  const r5 = apply(t1, doc, { ...tc.stateFromRun(t1, run, doc.fileMs), splits: [] }, run);
  assert.equal(r5.count, 1);
  assert.ok(r5.warnings.length >= 1);
});

test("padding and snapping never make overlapping or out-of-file trims (random edits)", () => {
  let seed = 7;
  const rnd = () => ((seed = (seed * 1103515245 + 12345) % 2 ** 31) / 2 ** 31);
  for (let round = 0; round < 60; round += 1) {
    const fileMs = 3000 + Math.floor(rnd() * 20_000);
    const words: ReturnType<typeof W>[] = [];
    let t = Math.floor(rnd() * 400);
    while (t < fileMs - 200) {
      const len = 60 + Math.floor(rnd() * 400);
      // Sometimes overlapping or zero-length words, as recognizers give.
      const start = t - (rnd() < 0.1 ? 50 : 0);
      words.push(W(rnd() < 0.2 ? "嗯," : "字", Math.max(0, start), Math.min(fileMs, start + (rnd() < 0.05 ? 0 : len))));
      t += len + (rnd() < 0.3 ? Math.floor(rnd() * 1500) : Math.floor(rnd() * 60));
    }
    const wave = rnd() < 0.5 ? synthWave(fileMs, words.map((w) => S(w.start_ms, w.end_ms)), Math.floor(rnd() * 10)) : null;
    const opts = { ...tc.DEFAULT_CUT, padBeforeMs: Math.floor(rnd() * 150), padAfterMs: Math.floor(rnd() * 150), keepPauseMs: Math.floor(rnd() * 500), bySentence: rnd() < 0.3 };
    const doc = tc.makeDoc("f.mp4", fileMs, words, wave, opts);
    for (let i = 1; i < doc.cuts.length; i += 1) assert.ok(doc.cuts[i] >= doc.cuts[i - 1]);
    assert.ok(doc.cuts.every((c) => c >= 0 && c <= fileMs));
    let st = tc.freshState(doc);
    st = { ...st, kept: tc.subtract(st.kept, tc.pauseCuts(doc, opts)) };
    st = tc.removeHits(doc, st, tc.fillerHits(doc, tc.DEFAULT_FILLERS.zh));
    for (let k = 0; k < 5 && doc.words.length; k += 1) {
      const a = Math.floor(rnd() * doc.words.length);
      st = tc.setWords(doc, st, a, Math.min(doc.words.length - 1, a + Math.floor(rnd() * 4)), rnd() < 0.3);
    }
    const plan = tc.planSegments(doc, st, opts, 30);
    const r = tc.applyCut({ timeline: baseTimeline([plainScene("x")]), src: "f.mp4", fileMs, run: null, insertAfter: 0, segments: plan.segments });
    const clips = r.timeline.scenes.slice(r.first, r.first + r.count).map((s) => s.video!);
    let prevEnd = -1;
    for (const c of clips) {
      const s = c.trim_start_ms ?? 0;
      const e = c.trim_end_ms!;
      assert.ok(s >= 0 && e <= fileMs && e > s, `trim ${s}-${e} in ${fileMs}`);
      assert.ok(s >= prevEnd, `no overlap: ${s} after ${prevEnd}`);
      prevEnd = e;
    }
    // Every kept word plays (its middle is inside some trim).
    for (const w of doc.words) {
      if (!tc.wordKept(st, w)) continue;
      const mid = (w.start + w.end) / 2;
      assert.ok(clips.some((c) => mid >= (c.trim_start_ms ?? 0) && mid < c.trim_end_ms!), `word at ${mid} plays`);
    }
    // A re-read gives back the same segments.
    const run = tc.pickRun(r.timeline, "f.mp4", fileMs, r.first);
    if (run) assert.deepEqual(tc.stateFromRun(r.timeline, run, fileMs).kept, tc.normalize(plan.segments));
  }
});

test("short pieces grow into removed sound; split pieces that short join a neighbour", () => {
  const doc = simpleDoc();
  // Keep only 二, (≈ 400 ms + pads).
  const st: ReturnType<typeof tc.freshState> = { kept: [S(1280, 1700)], splits: [], fixes: {} };
  const p = tc.planSegments(doc, st, tc.DEFAULT_CUT, 30);
  assert.equal(p.segments.length, 1);
  assert.equal(p.segments[0].end - p.segments[0].start, 500);
  assert.ok(p.notes[0].includes("too short"));
  const st2 = { kept: [S(0, 10_000)], splits: [200, 9900], fixes: {} };
  const p2 = tc.planSegments(doc, st2, tc.DEFAULT_CUT, 30);
  assert.deepEqual(p2.segments.map((g) => [g.start, g.end]), [[0, 10_000]]);
  assert.ok(p2.notes.some((n) => n.includes("merged")));
});

// ---- subtitles --------------------------------------------------------------------------------------

test("cues: kept words only, corrected text, word timing that spells the text, in cut time", () => {
  const doc = tc.makeDoc("talk.mp4", fixture.file_ms, fixture.words, realWave);
  let st = tc.freshState(doc);
  st = { ...st, kept: tc.subtract(st.kept, tc.pauseCuts(doc)) };
  st = tc.removeHits(doc, st, tc.fillerHits(doc, tc.DEFAULT_FILLERS.zh));
  st = tc.keepTake(doc, st, tc.retakes(doc)[0], 1);
  // whisper heard 医疗 for 一聊.
  const yi = doc.words.findIndex((w) => w.text === "医");
  st = tc.fixWord(doc, st, yi, "一");
  st = tc.fixWord(doc, st, yi + 1, "聊");
  const plan = tc.planSegments(doc, st, tc.DEFAULT_CUT, 30);
  const cues = tc.cutCues(doc, st, plan.segments, 30, 42);
  const text = cues.map((c) => c.text).join("");
  assert.equal(text, "大家好,今天我们来聊一聊剪辑。这个功能,可以用文字来剪视频。我们先录一段话。删掉停顿以后,视频会更紧凑。");
  let prev = 0;
  for (const c of cues) {
    assert.equal(c.words!.map((w) => w.text).join("").replace(/\s/g, ""), c.text.replace(/\s/g, ""));
    assert.ok(c.start_ms >= prev && c.end_ms > c.start_ms);
    for (const w of c.words!) assert.ok(w.start_ms >= c.start_ms && w.end_ms <= c.end_ms && w.end_ms >= w.start_ms);
    prev = c.start_ms;
    assert.equal(c.auto, undefined);
  }
  const total = plan.segments.reduce((n, g) => n + Math.max(500, Math.round(g.end - g.start)), 0);
  assert.ok(cues[cues.length - 1].end_ms <= total);
  // Applied with cues: they replace the old run's cues and shift later user cues by the change in length.
  const t0 = { ...baseTimeline([plainScene("a"), plainScene("b")]), subtitles: [{ start_ms: 3500, end_ms: 4000, text: "after" }] };
  const r = tc.applyCut({ timeline: t0, src: "talk.mp4", fileMs: doc.fileMs, run: null, insertAfter: 0, segments: plan.segments, cues, runStartMs: 3000 });
  assert.equal(r.timeline.subtitles.length, cues.length + 1);
  assert.equal(r.timeline.subtitles[0].start_ms, 3000 + cues[0].start_ms);
  const after = r.timeline.subtitles.find((c) => c.text === "after")!;
  assert.equal(after.start_ms, 3500 + tc.sceneRunMs(r.timeline.scenes.slice(1, 1 + r.count), 30));
});

test("finding the words in a resolution of the probe timeline", () => {
  const t = { ...baseTimeline([plainScene("a")]), settings: { subtitles: { language: "zh" } } };
  const probe = tc.probeTimeline(t, "asset:m_1");
  assert.equal(probe.scenes[0].video!.src, "asset:m_1");
  assert.equal(probe.scenes[0].video!.volume, 1);
  assert.equal(probe.settings!.subtitles!.auto, "on");
  assert.equal(probe.settings!.subtitles!.language, "zh");
  const got = tc.wordsFromResolution({ measurements: { words: { "clip:asset:m_1": [W("好", 0, 100)] } }, resolved: { scenes: [{ clip: { trim_start_ms: 0, source_ms: 23445 } }] } }, "asset:m_1");
  assert.deepEqual(got, { words: [W("好", 0, 100)], fileMs: 23445 });
  assert.deepEqual(tc.wordsFromResolution({ measurements: {} }, "x"), { words: null, fileMs: null });
});

test("a 10,000-word transcript stays fast", () => {
  const words: ReturnType<typeof W>[] = [];
  const speech: Span[] = [];
  let t = 300;
  const chars = "我们今天来聊一聊怎么用文字剪辑视频嗯这个功能就是很方便";
  for (let i = 0; i < 10_000; i += 1) {
    const len = 180 + (i % 7) * 20;
    const endOfPhrase = i % 9 === 8;
    words.push(W(chars[i % chars.length] + (endOfPhrase ? (i % 27 === 26 ? "。" : ",") : ""), t + ((i * 37) % 300) - 150, t + len));
    speech.push(S(t, t + len));
    t += len + (endOfPhrase ? 300 + ((i * 13) % 1500) : 0);
  }
  const fileMs = t + 500;
  const wave = synthWave(fileMs, tc.normalize(speech));
  const t0 = performance.now();
  const doc = tc.makeDoc("long.mp4", fileMs, words.map((w) => ({ ...w, start_ms: Math.max(0, w.start_ms) })), wave);
  const t1 = performance.now();
  let st = tc.freshState(doc);
  st = { ...st, kept: tc.subtract(st.kept, tc.pauseCuts(doc)) };
  st = tc.removeHits(doc, st, tc.fillerHits(doc, tc.DEFAULT_FILLERS.zh));
  const groups = tc.retakes(doc, tc.DEFAULT_FILLERS.zh);
  for (let k = 0; k < 200; k += 1) st = tc.toggleWords(doc, st, k * 40, k * 40 + 3);
  const t2 = performance.now();
  const plan = tc.planSegments(doc, st, { ...tc.DEFAULT_CUT, bySentence: true }, 30);
  const cues = tc.cutCues(doc, st, plan.segments, 30, 42);
  const r = tc.applyCut({ timeline: baseTimeline([plainScene("a")]), src: "long.mp4", fileMs, run: null, segments: plan.segments, cues });
  const run = tc.pickRun(r.timeline, "long.mp4", fileMs, 1)!;
  tc.stateFromRun(r.timeline, run, fileMs);
  const t3 = performance.now();
  console.log(`10,000 words (${(fileMs / 60000).toFixed(1)} min): open+align ${(t1 - t0).toFixed(0)} ms, clean-ups + 200 edits ${(t2 - t1).toFixed(0)} ms, plan+cues+apply+re-read ${(t3 - t2).toFixed(0)} ms; ${plan.segments.length} scenes, ${cues.length} cues, ${groups.length} retake groups, ${doc.moved} words moved`);
  assert.equal(doc.alignment, "sound");
  assert.ok(t1 - t0 < 3000, "open");
  assert.ok(t2 - t1 < 2000, "edits");
  assert.ok(t3 - t2 < 3000, "apply");
});
