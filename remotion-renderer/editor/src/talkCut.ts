// 口播剪辑 (P3-4, `docs/P3-4-口播剪辑-报告.md`): editing one long take of someone talking by editing
// its transcript. Pure: the recognized words of the file (the resolver's `measurements.words`
// under `clip:<src>`, ms from the file start), its `wave.json` peaks when there are some, and the
// timeline in; the kept parts of the file, the scenes that play them and their subtitle cues out.
// Tested in test/editor-talk-cut.test.ts.
//
// The model adds nothing: the result is a run of consecutive scenes that all use the same file
// with `trim_start_ms` / `trim_end_ms` set to one kept span each, `duration_mode: "clip"`,
// `volume: 1` (what P2's "spread" makes, cut at speech boundaries). Reopening the editor reads
// the kept spans back from such a run (`findRuns`, `stateFromRun`).
//
// All times are ms of the FILE unless a name says otherwise. A span is [start, end).

import type { Scene, SubtitleCue, VideoClip, VideoTimeline, WordTiming } from "../../src/types/timeline";
import type { Wave } from "./waveform";

// ---- Span algebra ----------------------------------------------------------------------------

export type Span = { start: number; end: number };

const byStart = (a: Span, b: Span) => a.start - b.start || a.end - b.end;

/** Sorted, disjoint, non-empty spans inside [0, fileMs] (when given); touching spans are joined. */
export const normalize = (spans: readonly Span[], fileMs?: number | null): Span[] => {
  const out: Span[] = [];
  const max = fileMs ?? Infinity;
  for (const s of [...spans].sort(byStart)) {
    const start = Math.max(0, Math.min(s.start, max));
    const end = Math.max(0, Math.min(s.end, max));
    if (!(end > start)) continue;
    const last = out[out.length - 1];
    if (last && start <= last.end) last.end = Math.max(last.end, end);
    else out.push({ start, end });
  }
  return out;
};

export const union = (a: readonly Span[], b: readonly Span[], fileMs?: number | null): Span[] => normalize([...a, ...b], fileMs);

/** `a` without `b`. */
export const subtract = (a: readonly Span[], b: readonly Span[]): Span[] => {
  const cut = normalize(b);
  const out: Span[] = [];
  for (const s of normalize(a)) {
    let from = s.start;
    for (const c of cut) {
      if (c.end <= from || c.start >= s.end) continue;
      if (c.start > from) out.push({ start: from, end: c.start });
      from = Math.max(from, c.end);
      if (from >= s.end) break;
    }
    if (from < s.end) out.push({ start: from, end: s.end });
  }
  return out;
};

export const intersect = (a: readonly Span[], b: readonly Span[]): Span[] => {
  const nb = normalize(b);
  const out: Span[] = [];
  for (const s of normalize(a)) {
    for (const c of nb) {
      const start = Math.max(s.start, c.start);
      const end = Math.min(s.end, c.end);
      if (end > start) out.push({ start, end });
    }
  }
  return normalize(out);
};

export const spanTotal = (spans: readonly Span[]): number => spans.reduce((n, s) => n + (s.end - s.start), 0);

/** Spans separated by less than `gapMs` become one (the gap is kept). */
export const closeGaps = (spans: readonly Span[], gapMs: number): Span[] => {
  const out: Span[] = [];
  for (const s of normalize(spans)) {
    const last = out[out.length - 1];
    if (last && s.start - last.end < gapMs) last.end = s.end;
    else out.push({ ...s });
  }
  return out;
};

/** The index of the span containing `t` in sorted disjoint `spans`, or -1. */
export const spanAt = (spans: readonly Span[], t: number): number => {
  let lo = 0;
  let hi = spans.length - 1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (t < spans[mid].start) hi = mid - 1;
    else if (t >= spans[mid].end) lo = mid + 1;
    else return mid;
  }
  return -1;
};

export const overlap = (a: Span, b: Span): number => Math.max(0, Math.min(a.end, b.end) - Math.max(a.start, b.start));

// ---- Words and text ----------------------------------------------------------------------------

/** A recognized word as the resolver gives it (`measurements.words["clip:<src>"]`). */
export type RawWord = { text: string; start_ms: number; end_ms: number; joined?: boolean };

export type TalkWord = {
  text: string;
  start: number;
  end: number;
  /** Same whisper token as the word before (no line break before it). */
  joined: boolean;
  /** The recognizer's own time, before alignment to the sound. */
  heard: Span;
};

export type Lang = "zh" | "en" | "ja";

const CJK = /[㐀-䶿一-鿿豈-﫿\u{20000}-\u{2fa1f}]/u;
const KANA = /[぀-ヿㇰ-ㇿｦ-ﾟ]/;
const SENTENCE_END = /[。！？.!?；;…]["'”’」』)）]*\s*$/;
const CLAUSE_END = /[，,、：:]["'”’」』)）]*\s*$/;
const PUNCT_END = /[。！？.!?；;…，,、：:]["'”’」』)）]*\s*$/;

/** The text of a word for comparing: lower case, no punctuation or spaces. */
export const bare = (text: string): string => text.toLowerCase().replace(/[\s\p{P}\p{S}]+/gu, "");

/** Columns as the subtitle line breaker counts them (vimmer-dsl `width`): CJK and full-width 2. */
export const cols = (text: string): number => {
  let n = 0;
  for (const c of text.trim()) n += CJK.test(c) || KANA.test(c) || /[　-〿＀-￯가-힯]/.test(c) ? 2 : 1;
  return n;
};

/** How much speech a word is: a CJK / kana character is one unit, a Latin word its syllables. */
export const units = (text: string): number => {
  let n = 0;
  for (const c of text) if (CJK.test(c) || KANA.test(c)) n += 1;
  for (const w of text.toLowerCase().match(/[a-zÀ-ɏ']+/g) ?? []) n += Math.max(1, (w.match(/[aeiouyà-ÿ]+/g) ?? []).length);
  n += (text.match(/[0-9]/g) ?? []).length;
  return Math.max(n, 0.3);
};

/** The language of a transcript: kana → ja, else CJK → zh, else en. */
export const detectLang = (words: readonly { text: string }[]): Lang => {
  let cjk = 0;
  let kana = 0;
  let latin = 0;
  for (const w of words) {
    for (const c of w.text) {
      if (KANA.test(c)) kana += 1;
      else if (CJK.test(c)) cjk += 1;
      else if (/[a-z]/i.test(c)) latin += 1;
    }
  }
  if (kana > 0 && kana * 5 >= cjk) return "ja";
  if (cjk > 0 && cjk * 3 >= latin) return "zh";
  return "en";
};

export const fromRaw = (raw: readonly RawWord[]): TalkWord[] =>
  raw
    .filter((w) => Number.isFinite(w.start_ms) && Number.isFinite(w.end_ms) && w.text.trim() !== "")
    .map((w) => ({ text: w.text, start: w.start_ms, end: Math.max(w.start_ms, w.end_ms), joined: !!w.joined, heard: { start: w.start_ms, end: Math.max(w.start_ms, w.end_ms) } }))
    .sort((a, b) => a.start - b.start);

// ---- The sound: silences and speech regions from `wave.json` ------------------------------------

const msPerPeak = (wave: Wave) => 1000 / wave.perSecond;

/**
 * The peak level below which the file is silent: a little above its noise floor (10th percentile
 * of the peaks), 8 % of the way to its loud parts (95th percentile), at least 2 (of 255).
 */
export const silenceLevel = (wave: Wave): number => {
  if (wave.peaks.length === 0) return 2;
  const sorted = [...wave.peaks].sort((a, b) => a - b);
  const at = (q: number) => sorted[Math.min(sorted.length - 1, Math.floor(q * sorted.length))];
  const floor = at(0.1);
  const loud = at(0.95);
  return floor + Math.max(2, 0.08 * (loud - floor));
};

/** Quiet stretches of at least `minMs` (file ms; the last one may end at `fileMs`). */
export const silences = (wave: Wave, fileMs: number, minMs: number, level = silenceLevel(wave)): Span[] => {
  const step = msPerPeak(wave);
  const out: Span[] = [];
  let from = -1;
  const n = Math.min(wave.peaks.length, Math.ceil(fileMs / step));
  for (let i = 0; i <= n; i += 1) {
    const quiet = i < n && wave.peaks[i] < level;
    if (quiet && from < 0) from = i;
    if (!quiet && from >= 0) {
      const s = { start: Math.round(from * step), end: Math.min(fileMs, Math.round(i * step)) };
      // Past the last peak the file is taken as silent to its end.
      if (i === n && n * step < fileMs) s.end = fileMs;
      if (s.end - s.start >= minMs) out.push(s);
      from = -1;
    }
  }
  return out;
};

/** Where someone is speaking: the file minus pauses of 150 ms or more. */
export const speechRegions = (wave: Wave, fileMs: number): Span[] =>
  subtract([{ start: 0, end: fileMs }], silences(wave, fileMs, 150)).filter((r) => r.end - r.start >= 40);

/** The loudest peak around `t` (one peak, 0..255; 0 outside the file). */
const peakAt = (wave: Wave, t: number): number => wave.peaks[Math.floor(t / msPerPeak(wave))] ?? 0;

// ---- Aligning the recognizer's times to the sound ----------------------------------------------

/** Words grouped into phrases: after clause / sentence punctuation, or at a 350 ms gap. */
export const phrases = (words: readonly TalkWord[]): { a: number; b: number }[] => {
  const out: { a: number; b: number }[] = [];
  let a = 0;
  for (let i = 0; i < words.length; i += 1) {
    const last = i === words.length - 1;
    if (last || PUNCT_END.test(words[i].text) || words[i + 1].heard.start - words[i].heard.end >= 350) {
      out.push({ a, b: i });
      a = i + 1;
    }
  }
  return out;
};

export type Alignment = {
  words: TalkWord[];
  /** "sound": placed on the file's speech; "recognizer": its own times (no peaks, or no fit). */
  method: "sound" | "recognizer";
  /** Words moved by more than 200 ms. */
  moved: number;
};

const W_RATE = 1.5;
const W_TIME = 0.4; // per second of difference
const W_MERGE = 0.6;
const W_INNER_GAP = 0.8; // per second of pause inside one step
const SKIP_BASE = 0.4;
const SKIP_PER_S = 3;
const BAND_MS = 8000;

/**
 * The words placed on the speech the file actually has. Whisper's times drift around pauses (in
 * the test take it put words into 1–2 s silences, up to 1.8 s early), which would cut the wrong
 * sound. The words are grouped into phrases and the file's speech into regions (between pauses
 * of ≥ 150 ms); a dynamic program matches phrases to regions in order (a step takes 1–3 phrases
 * and 1–4 regions, and may skip a region: a cough, a breath), scoring how far the speaking rate
 * of a step is from the take's, how far the recognizer's times are, and merges. Inside a step the
 * words share the speech time by their units, word boundaries at the pauses between the step's
 * regions, then each boundary moves to the quietest point within 60 ms. Without peaks, or when
 * nothing fits, the recognizer's times stay.
 */
export const alignWords = (words: readonly TalkWord[], wave: Wave | null, fileMs: number): Alignment => {
  const keep: Alignment = { words: words.map((w) => ({ ...w })), method: "recognizer", moved: 0 };
  if (!wave || words.length === 0) return keep;
  const regions = speechRegions(wave, fileMs);
  if (regions.length === 0) return keep;
  const ph = phrases(words);
  const n = ph.length;
  const m = regions.length;
  const wu = words.map((w) => units(w.text));
  const pu = ph.map((p) => {
    let u = 0;
    for (let i = p.a; i <= p.b; i += 1) u += wu[i];
    return u;
  });
  const totalU = pu.reduce((x, y) => x + y, 0);
  const totalMs = regions.reduce((x, r) => x + (r.end - r.start), 0);
  const rate0 = totalU / Math.max(1, totalMs);
  const ws = ph.map((p) => words[p.a].heard.start);
  const we = ph.map((p) => Math.min(words[p.b].heard.end, words[p.b].heard.start + 800));
  const skipCost = (j: number) => SKIP_BASE + (SKIP_PER_S * (regions[j].end - regions[j].start)) / 1000;
  // The band of regions phrase k may start at (by the recognizer's time).
  const firstAtOrAfter = (t: number) => {
    let lo = 0;
    let hi = m;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (regions[mid].start < t) lo = mid + 1;
      else hi = mid;
    }
    return lo;
  };
  const lo = new Int32Array(n + 1);
  const hi = new Int32Array(n + 1);
  for (let k = 0; k < n; k += 1) {
    lo[k] = Math.max(0, firstAtOrAfter(ws[k] - BAND_MS) - 1);
    hi[k] = Math.min(m, firstAtOrAfter(ws[k] + BAND_MS) + 1);
  }
  lo[n] = 0;
  hi[n] = m;
  // Keep the band monotone so a path through it always exists.
  for (let k = 1; k <= n; k += 1) hi[k] = Math.max(hi[k], hi[k - 1]);
  for (let k = n - 1; k >= 0; k -= 1) lo[k] = Math.min(lo[k], lo[k + 1]);
  const cost: Float64Array[] = [];
  const back: Int32Array[] = [];
  for (let k = 0; k <= n; k += 1) {
    cost.push(new Float64Array(hi[k] - lo[k] + 1).fill(Infinity));
    back.push(new Int32Array(hi[k] - lo[k] + 1).fill(-1));
  }
  const get = (k: number, j: number) => (j < lo[k] || j > hi[k] ? Infinity : cost[k][j - lo[k]]);
  const set = (k: number, j: number, c: number, from: number) => {
    if (j < lo[k] || j > hi[k]) return;
    if (c < cost[k][j - lo[k]]) {
      cost[k][j - lo[k]] = c;
      back[k][j - lo[k]] = from;
    }
  };
  // Encode a predecessor (k, j) as k * (m + 1) + j.
  const enc = (k: number, j: number) => k * (m + 1) + j;
  let skipped = 0;
  for (let j = 0; j <= hi[0]; j += 1) {
    if (j >= lo[0]) set(0, j, skipped, -1);
    if (j < m) skipped += skipCost(j);
  }
  for (let k = 0; k <= n; k += 1) {
    for (let j = lo[k]; j <= hi[k]; j += 1) {
      const c = get(k, j);
      if (c === Infinity) continue;
      if (j < m) set(k, j + 1, c + skipCost(j), enc(k, j));
      if (k === n) continue;
      for (let p = 1; p <= 3 && k + p <= n; p += 1) {
        let u = 0;
        for (let x = k; x < k + p; x += 1) u += pu[x];
        let speech = 0;
        let gaps = 0;
        for (let q = 1; q <= 4 && j + q <= m; q += 1) {
          const r = regions[j + q - 1];
          speech += r.end - r.start;
          if (q > 1) gaps += r.start - regions[j + q - 2].end;
          const rate = u / Math.max(1, speech) / rate0;
          const step =
            W_RATE * Math.abs(Math.log(rate)) +
            (W_TIME * (Math.abs(ws[k] - regions[j].start) + Math.abs(we[k + p - 1] - r.end))) / 2000 +
            W_MERGE * (p - 1 + q - 1) +
            (W_INNER_GAP * gaps) / 1000;
          set(k + p, j + q, c + step, enc(k, j));
        }
      }
    }
  }
  if (get(n, m) === Infinity) return keep;
  // Walk back: the steps (phrases k..k2-1 on regions j..j2-1).
  const steps: { k: number; k2: number; j: number; j2: number }[] = [];
  let k = n;
  let j = m;
  while (true) {
    const from = back[k][j - lo[k]];
    if (from < 0) break;
    const pk = Math.floor(from / (m + 1));
    const pj = from % (m + 1);
    if (pk < k) steps.push({ k: pk, k2: k, j: pj, j2: j });
    k = pk;
    j = pj;
  }
  steps.reverse();
  const out = words.map((w) => ({ ...w }));
  for (const st of steps) {
    const a = ph[st.k].a;
    const b = ph[st.k2 - 1].b;
    const regs = regions.slice(st.j, st.j2);
    // Word boundaries at the pauses between the step's regions: where the units' share best
    // matches the regions' share of speech time.
    const stepU = wu.slice(a, b + 1);
    const cum = [0];
    for (const x of stepU) cum.push(cum[cum.length - 1] + x);
    const total = cum[cum.length - 1];
    const speech = regs.reduce((x, r) => x + (r.end - r.start), 0);
    const cuts = [0];
    let acc = 0;
    for (let r = 0; r < regs.length - 1; r += 1) {
      acc += regs[r].end - regs[r].start;
      const want = (acc / speech) * total;
      let best = cuts[cuts.length - 1];
      for (let x = best; x <= stepU.length; x += 1) if (Math.abs(cum[x] - want) < Math.abs(cum[best] - want)) best = x;
      cuts.push(best);
    }
    cuts.push(stepU.length);
    for (let r = 0; r < regs.length; r += 1) {
      const x0 = cuts[r];
      const x1 = cuts[r + 1];
      if (x1 <= x0) continue;
      const reg = regs[r];
      const u = cum[x1] - cum[x0];
      for (let x = x0; x < x1; x += 1) {
        const w = out[a + x];
        w.start = Math.round(reg.start + ((reg.end - reg.start) * (cum[x] - cum[x0])) / u);
        w.end = Math.round(reg.start + ((reg.end - reg.start) * (cum[x + 1] - cum[x0])) / u);
      }
      // Each boundary inside the region to the quietest point within 60 ms.
      for (let x = x0 + 1; x < x1; x += 1) {
        const prev = out[a + x - 1];
        const w = out[a + x];
        const t0 = w.start;
        const lim0 = Math.max(prev.start + 20, t0 - 60);
        const lim1 = Math.min(w.end - 20, t0 + 60);
        let best = t0;
        let bestPeak = peakAt(wave, t0);
        for (let t = lim0; t <= lim1; t += msPerPeak(wave) / 2) {
          const p = peakAt(wave, t);
          if (p < bestPeak * 0.7) {
            best = Math.round(t);
            bestPeak = p;
          }
        }
        prev.end = best;
        w.start = best;
      }
    }
  }
  // Words of a step without any region time (more regions than words is fine; the reverse is
  // not produced) keep their order: make sure times never go backwards.
  for (let i = 1; i < out.length; i += 1) {
    if (out[i].start < out[i - 1].end) out[i].start = out[i - 1].end;
    if (out[i].end < out[i].start) out[i].end = out[i].start;
  }
  const moved = out.filter((w, i) => Math.abs(w.start - words[i].heard.start) > 200).length;
  return { words: out, method: "sound", moved };
};

// ---- The document: words, cut points ----------------------------------------------------------

export type CutOptions = {
  /** Kept before a word's start at a cut, so its onset is not clipped. */
  padBeforeMs: number;
  /** Kept after a word's end at a cut, so its tail is not clipped. */
  padAfterMs: number;
  /** A cut point may move this far to the quietest place. */
  snapMs: number;
  /** "去停顿": pauses at least this long are shortened. */
  silenceMs: number;
  /** "保留换气": what is left of a shortened pause. */
  keepPauseMs: number;
  /** "按句分幕": a scene per sentence instead of one per kept span. */
  bySentence: boolean;
};

export const DEFAULT_CUT: CutOptions = {
  padBeforeMs: 60,
  padAfterMs: 90,
  snapMs: 80,
  silenceMs: 600,
  keepPauseMs: 250,
  bySentence: false,
};

export type TalkDoc = {
  src: string;
  fileMs: number;
  words: TalkWord[];
  /**
   * `cuts[i]`: where the file is cut before word i (between word i-1 and i, padded and snapped);
   * `cuts[n]`: after the last word. A word's slot is [cuts[i], cuts[i+1]): the word and the pause
   * after it. Before `cuts[0]` is the lead-in, after `cuts[n]` the tail.
   */
  cuts: number[];
  wave: Wave | null;
  lang: Lang;
  alignment: Alignment["method"];
  moved: number;
};

/** The cut point in the pause [lo, hi]: `hi - padBefore` (or `lo + padAfter`), moved to the quietest place nearby. */
export const cutPoint = (lo: number, hi: number, prefer: "before" | "after", opts: CutOptions, wave: Wave | null): number => {
  if (hi <= lo) return Math.round((lo + hi) / 2);
  const gap = hi - lo;
  const padA = Math.min(opts.padAfterMs, gap / 2);
  const padB = Math.min(opts.padBeforeMs, gap / 2);
  const w0 = lo + padA;
  const w1 = hi - padB;
  if (w1 <= w0) return Math.round(lo + (gap * opts.padAfterMs) / (opts.padAfterMs + opts.padBeforeMs));
  const desired = prefer === "before" ? w1 : w0;
  if (!wave) return Math.round(desired);
  const from = Math.max(w0, desired - opts.snapMs);
  const to = Math.min(w1, desired + opts.snapMs);
  let best = desired;
  let score = Infinity;
  const step = msPerPeak(wave) / 2;
  for (let t = from; t <= to + 1e-6; t += step) {
    const s = peakAt(wave, t) + (Math.abs(t - desired) / Math.max(1, opts.snapMs)) * 2;
    if (s < score) {
      score = s;
      best = t;
    }
  }
  return Math.round(Math.min(w1, Math.max(w0, best)));
};

/** The transcript of `src` ready for editing: aligned words and cut points. */
export const makeDoc = (src: string, fileMs: number, raw: readonly RawWord[], wave: Wave | null, opts: CutOptions = DEFAULT_CUT, lang?: Lang): TalkDoc => {
  const heard = fromRaw(raw).filter((w) => w.start < fileMs);
  const al = alignWords(heard, wave, fileMs);
  const words = al.words.map((w) => ({ ...w, end: Math.min(w.end, fileMs) }));
  const n = words.length;
  const cuts: number[] = [];
  for (let i = 0; i < n; i += 1) cuts.push(cutPoint(i > 0 ? words[i - 1].end : 0, words[i].start, "before", opts, wave));
  cuts.push(n ? cutPoint(words[n - 1].end, fileMs, "after", opts, wave) : 0);
  // Never backwards (overlapping recognizer times).
  for (let i = 1; i <= n; i += 1) if (cuts[i] < cuts[i - 1]) cuts[i] = cuts[i - 1];
  return { src, fileMs, words, cuts, wave, lang: lang ?? detectLang(words), alignment: al.method, moved: al.moved };
};

/** Words i..j (inclusive) as file time: their slots. */
export const wordsSpan = (doc: TalkDoc, i: number, j: number): Span => ({ start: doc.cuts[i], end: doc.cuts[j + 1] ?? doc.fileMs });

// ---- The editing state --------------------------------------------------------------------------

export type TalkState = {
  /** The parts of the file in the cut. */
  kept: Span[];
  /** File times where a scene ends without a cut (the run's scenes that continue one another). */
  splits: number[];
  /** Corrected word text, by word index. */
  fixes: Record<number, string>;
};

export const freshState = (doc: TalkDoc): TalkState => ({ kept: [{ start: 0, end: doc.fileMs }], splits: [], fixes: {} });

/** A word is in the cut when its middle is. */
export const wordKept = (state: TalkState, w: Pick<TalkWord, "start" | "end">): boolean => spanAt(state.kept, (w.start + w.end) / 2) >= 0;

export const wordText = (doc: TalkDoc, state: TalkState, i: number): string => state.fixes[i] ?? doc.words[i].text;

/** Deletes (keep false) or restores words i..j (their slots: the words and the pauses after them). */
export const setWords = (doc: TalkDoc, state: TalkState, i: number, j: number, keep: boolean): TalkState => {
  const a = Math.max(0, Math.min(i, j));
  const b = Math.min(doc.words.length - 1, Math.max(i, j));
  if (b < a) return state;
  const s = wordsSpan(doc, a, b);
  return { ...state, kept: keep ? union(state.kept, [s], doc.fileMs) : subtract(state.kept, [s]) };
};

/** Delete when every word of i..j is kept, else restore them all. */
export const toggleWords = (doc: TalkDoc, state: TalkState, i: number, j: number): TalkState => {
  const a = Math.min(i, j);
  const b = Math.max(i, j);
  let all = true;
  for (let x = a; x <= b; x += 1) if (!wordKept(state, doc.words[x])) all = false;
  return setWords(doc, state, a, b, !all);
};

/** A corrected word text (the original text, or empty, removes the correction). Timing never changes. */
export const fixWord = (doc: TalkDoc, state: TalkState, i: number, text: string): TalkState => {
  const fixes = { ...state.fixes };
  if (!text.trim() || text === doc.words[i]?.text) delete fixes[i];
  else fixes[i] = text;
  return { ...state, fixes };
};

// ---- Clean-ups: pauses, fillers, retakes --------------------------------------------------------

/**
 * "去停顿": the parts of pauses of at least `silenceMs` to remove, leaving `keepPauseMs` (but at
 * least the pads) around the speech. Pauses are the quiet stretches of the sound when there are
 * peaks, else the gaps between words. The lead-in keeps only the pad before the first speech,
 * the tail only the pad after the last.
 */
export const pauseCuts = (doc: TalkDoc, opts: CutOptions = DEFAULT_CUT): Span[] => {
  const { fileMs, words } = doc;
  let quiet: Span[];
  if (doc.wave) quiet = silences(doc.wave, fileMs, opts.silenceMs);
  else {
    quiet = [];
    const edges = [0, ...words.flatMap((w) => [w.start, w.end]), fileMs];
    for (let k = 0; k + 1 < edges.length; k += 2) if (edges[k + 1] - edges[k] >= opts.silenceMs) quiet.push({ start: edges[k], end: edges[k + 1] });
  }
  const half = opts.keepPauseMs / 2;
  const out: Span[] = [];
  for (const q of quiet) {
    const start = q.start <= 0 ? 0 : q.start + Math.max(opts.padAfterMs, half);
    const end = q.end >= fileMs ? fileMs : q.end - Math.max(opts.padBeforeMs, half);
    if (end - start >= 1) out.push({ start: Math.round(start), end: Math.round(end) });
  }
  return normalize(out, fileMs);
};

export type FillerList = { always: string[]; alone: string[] };

/**
 * Filler words by language. `always`: a filler wherever it is (嗯, um); `alone`: only when it is
 * a phrase of its own (punctuation or a pause on both sides), since 就是 / like are also words.
 */
export const DEFAULT_FILLERS: Record<Lang, FillerList> = {
  zh: { always: ["嗯", "呃", "额", "啊", "唔", "哦", "诶", "嗯嗯"], alone: ["那个", "就是", "然后", "这个", "就是说", "对吧", "其实", "反正"] },
  en: { always: ["um", "uh", "erm", "er", "uhm", "hmm", "mm"], alone: ["like", "you know", "i mean", "so", "well", "actually", "basically", "right", "okay"] },
  ja: { always: ["えー", "えーと", "えっと", "あー", "うーん", "んー", "えーっと"], alone: ["あの", "あのー", "その", "まあ", "なんか", "ええ"] },
};

/** A list as the user edits it: words separated by commas, 、 or new lines. */
export const parseFillerText = (text: string): string[] =>
  text
    .split(/[,，、\n;；]+/)
    .map((s) => s.trim())
    .filter(Boolean);

export type Hit = { a: number; b: number; text: string };

/**
 * Where the fillers are: runs of consecutive words whose bare text is a list entry. An `alone`
 * entry counts only with a phrase boundary before (start, punctuation, or a 200 ms pause) and
 * after (punctuation on its last word, a 200 ms pause, or the end).
 */
export const fillerHits = (doc: TalkDoc, list: FillerList, state?: TalkState): Hit[] => {
  const words = doc.words;
  const key = (i: number) => bare(state ? wordText(doc, state, i) : words[i].text);
  const entries = [
    ...list.always.map((e) => ({ e: bare(e), alone: false })),
    ...list.alone.map((e) => ({ e: bare(e), alone: true })),
  ].filter((x) => x.e !== "");
  // Longest first, so 就是说 wins over 就是.
  entries.sort((x, y) => y.e.length - x.e.length);
  // A word that is only punctuation (、 as its own token) is a boundary too.
  const before = (i: number) => i === 0 || PUNCT_END.test(words[i - 1].text) || bare(words[i - 1].text) === "" || words[i].start - words[i - 1].end >= 200;
  const after = (j: number) => j === words.length - 1 || PUNCT_END.test(words[j].text) || bare(words[j + 1].text) === "" || words[j + 1].start - words[j].end >= 200;
  const hits: Hit[] = [];
  let i = 0;
  while (i < words.length) {
    let found: Hit | null = null;
    for (const { e, alone } of entries) {
      let s = "";
      let j = i;
      while (j < words.length && s.length < e.length) {
        s += key(j);
        j += 1;
      }
      if (s !== e) continue;
      const b = j - 1;
      // Repeated sounds (嗯嗯嗯, uh uh) are one hit.
      if (alone && !(before(i) && after(b))) continue;
      found = { a: i, b, text: words.slice(i, b + 1).map((w) => w.text).join("").trim() };
      break;
    }
    if (found) {
      hits.push(found);
      i = found.b + 1;
    } else i += 1;
  }
  return hits;
};

/** Removes the hits (each with the pause after it). */
export const removeHits = (doc: TalkDoc, state: TalkState, hits: readonly Hit[]): TalkState =>
  hits.reduce((s, h) => setWords(doc, s, h.a, h.b, false), state);

/** Clauses: word ranges ending at punctuation or a 500 ms pause. */
export const clauses = (doc: TalkDoc): { a: number; b: number; text: string }[] => {
  const out: { a: number; b: number; text: string }[] = [];
  let a = 0;
  const w = doc.words;
  for (let i = 0; i < w.length; i += 1) {
    if (i === w.length - 1 || PUNCT_END.test(w[i].text) || w[i + 1].start - w[i].end >= 500) {
      out.push({ a, b: i, text: w.slice(a, i + 1).map((x) => x.text).join("").trim() });
      a = i + 1;
    }
  }
  return out;
};

/** Sentences: word ranges ending at sentence punctuation or a 700 ms pause. */
export const sentences = (doc: TalkDoc): { a: number; b: number }[] => {
  const out: { a: number; b: number }[] = [];
  let a = 0;
  const w = doc.words;
  for (let i = 0; i < w.length; i += 1) {
    if (i === w.length - 1 || SENTENCE_END.test(w[i].text) || w[i + 1].start - w[i].end >= 700) {
      out.push({ a, b: i });
      a = i + 1;
    }
  }
  return out;
};

const lev = (a: string, b: string): number => {
  if (a === b) return 0;
  const prev = Array.from({ length: b.length + 1 }, (_, k) => k);
  for (let i = 1; i <= a.length; i += 1) {
    let diag = prev[0];
    prev[0] = i;
    for (let k = 1; k <= b.length; k += 1) {
      const t = prev[k];
      prev[k] = Math.min(prev[k] + 1, prev[k - 1] + 1, diag + (a[i - 1] === b[k - 1] ? 0 : 1));
      diag = t;
    }
  }
  return prev[b.length];
};

/** How alike two texts are, 0..1: 1 − edit distance / longer length; a restart (one is the end or start of the other) counts as the shorter's share. */
export const similarity = (x: string, y: string): number => {
  const a = bare(x);
  const b = bare(y);
  if (!a || !b) return 0;
  const long = a.length >= b.length ? a : b;
  const short = a.length >= b.length ? b : a;
  const edit = 1 - lev(a, b) / long.length;
  const restart = short.length >= 3 && (long.startsWith(short) || long.endsWith(short)) ? 0.85 + (0.15 * short.length) / long.length : 0;
  return Math.max(edit, restart);
};

export type Retake = {
  /** Clause ranges said again, in order (the last is usually the good one). */
  takes: { a: number; b: number; text: string }[];
  /** Suggested take to keep (index into `takes`): the last. */
  keep: number;
};

/**
 * "重复的句子" (a suggestion, never applied by itself): consecutive clauses that say nearly the
 * same thing (similarity ≥ 0.75, at least 3 characters/units), as groups. A filler clause between
 * two takes (嗯，) does not break a group.
 */
export const retakes = (doc: TalkDoc, list?: FillerList): Retake[] => {
  const cl = clauses(doc).filter((c) => bare(c.text).length >= 1);
  const filler = new Set(list ? [...list.always, ...list.alone].map(bare) : []);
  const groups: Retake[] = [];
  let cur: Retake["takes"] = [];
  const flush = () => {
    if (cur.length >= 2) groups.push({ takes: cur, keep: cur.length - 1 });
    cur = [];
  };
  for (const c of cl) {
    const b = bare(c.text);
    if (filler.has(b)) continue;
    if (b.length < 3) {
      flush();
      continue;
    }
    const last = cur[cur.length - 1];
    if (last && similarity(last.text, c.text) >= 0.75) cur.push(c);
    else {
      flush();
      cur = [c];
    }
  }
  flush();
  return groups;
};

/**
 * Keeps take `keep` of a retake group and removes the others. The kept take is restored only when
 * some of its words were cut (and then with its pauses, like any restore); otherwise it is left as
 * it is, so pauses already shortened stay short.
 */
export const keepTake = (doc: TalkDoc, state: TalkState, group: Retake, keep: number): TalkState => {
  let s = group.takes.reduce((acc, t, k) => (k === keep ? acc : setWords(doc, acc, t.a, t.b, false)), state);
  const t = group.takes[keep];
  if (t && doc.words.slice(t.a, t.b + 1).some((w) => !wordKept(s, w))) s = setWords(doc, s, t.a, t.b, true);
  return s;
};

// ---- From the cut to scenes ------------------------------------------------------------------------

export type Segment = Span & {
  /** Continues the segment before without a cut (a scene boundary only). */
  joined: boolean;
};

export type SegmentPlan = { segments: Segment[]; notes: string[] };

export const frameMsOf = (fps: number) => 1000 / fps;

/**
 * How far from `t` (toward `dir`, at most `limit` ms) the file stays quiet and wordless: where a
 * too-short piece may grow without playing removed speech. Quiet = under the silence level of the
 * peaks; without peaks, up to the nearest word.
 */
export const quietRoom = (doc: TalkDoc, t: number, dir: 1 | -1, limit: number): number => {
  let room = Math.max(0, limit);
  for (const w of doc.words) {
    const d = dir > 0 ? w.start - t : t - w.end;
    if (d >= 0 && d < room) room = d;
    if (w.start < t && w.end > t) return 0;
  }
  if (!doc.wave) return room;
  const level = silenceLevel(doc.wave);
  const step = msPerPeak(doc.wave) / 2;
  let d = 0;
  while (d + step <= room && peakAt(doc.wave, t + dir * (d + step / 2)) < level) d += step;
  return Math.floor(d);
};

/**
 * The scenes of the cut: the kept spans (spans less than a frame apart become one; leftover bits
 * of pause shorter than a scene with no word in them are dropped), each split where the run
 * already had a scene boundary without a cut (`splits`) and, with "按句分幕", at sentence ends
 * (the cut point before the next sentence). A piece shorter than a scene can be (`minMs`,
 * vimmer-dsl MIN_SCENE_MS) joins a neighbour it continues; a span that short on its own grows
 * into the quiet removed sound around it (never into removed words), and what is still missing
 * is held on the last frame by the scene (noted). Notes say what was changed.
 */
export const planSegments = (doc: TalkDoc, state: TalkState, opts: CutOptions, fps: number, minMs = 500): SegmentPlan => {
  const notes: string[] = [];
  const frame = frameMsOf(fps);
  let spans = closeGaps(normalize(state.kept, doc.fileMs), frame).filter((s) => s.end - s.start >= frame);
  const mids = doc.words.map((w) => (w.start + w.end) / 2).sort((a, b) => a - b);
  const hasWord = (s: Span) => {
    let lo = 0;
    let hi = mids.length;
    while (lo < hi) {
      const m = (lo + hi) >> 1;
      if (mids[m] < s.start) lo = m + 1;
      else hi = m;
    }
    return lo < mids.length && mids[lo] < s.end;
  };
  const before = spans.length;
  spans = spans.filter((s) => s.end - s.start >= minMs || hasWord(s));
  if (spans.length < before) notes.push(`Removed ${before - spans.length} leftover fragments of silence (under ${(minMs / 1000).toFixed(1)} s, no words)`);
  const points = new Set(state.splits.map(Math.round));
  if (opts.bySentence) for (const s of sentences(doc)) if (s.b + 1 < doc.words.length) points.add(doc.cuts[s.b + 1]);
  const out: Segment[] = [];
  let merged = 0;
  for (const s of spans) {
    const inner = [...points].filter((p) => p > s.start && p < s.end).sort((a, b) => a - b);
    const pieces: Segment[] = [];
    let from = s.start;
    for (const p of [...inner, s.end]) {
      pieces.push({ start: from, end: p, joined: pieces.length > 0 });
      from = p;
    }
    // Pieces shorter than a scene join the one before (the first joins the next).
    for (let k = 0; k < pieces.length; k += 1) {
      if (pieces.length > 1 && pieces[k].end - pieces[k].start < minMs) {
        merged += 1;
        if (k > 0) {
          pieces[k - 1].end = pieces[k].end;
          pieces.splice(k, 1);
        } else {
          pieces[1].start = pieces[0].start;
          pieces[1].joined = false;
          pieces.splice(0, 1);
        }
        k -= 1;
      }
    }
    out.push(...pieces);
  }
  if (merged) notes.push(`${merged} scene breaks would make scenes that are too short, so they were merged with the neighboring scenes`);
  // A span still too short: grow into quiet removed sound on both sides.
  let grown = 0;
  let held = 0;
  for (let k = 0; k < out.length; k += 1) {
    const g = out[k];
    const need = minMs - (g.end - g.start);
    if (need <= 0) continue;
    const prevEnd = k > 0 ? out[k - 1].end : 0;
    const nextStart = k + 1 < out.length ? out[k + 1].start : doc.fileMs;
    const room0 = quietRoom(doc, g.start, -1, g.start - prevEnd);
    const room1 = quietRoom(doc, g.end, 1, nextStart - g.end);
    let add1 = Math.min(room1, Math.ceil(need / 2));
    const add0 = Math.min(room0, need - add1);
    add1 = Math.min(room1, need - add0);
    if (add0 + add1 > 0) grown += 1;
    if (add0 + add1 < need) held += 1;
    out[k] = { ...g, start: g.start - add0, end: g.end + add1 };
  }
  if (grown) notes.push(`${grown} parts were too short and were extended into the removed pauses on either side (up to ${(minMs / 1000).toFixed(1)} s)`);
  if (held) notes.push(`${held} parts are under ${(minMs / 1000).toFixed(1)} s with no usable pause on either side: the scene will hold for a moment at the end (minimum scene length ${(minMs / 1000).toFixed(1)} s)`);
  return { segments: out, notes };
};

/** The length of the cut: how long the kept parts play (ms, at speed 1). */
export const cutLength = (segments: readonly Span[]): number => spanTotal(segments);

/** Cut time (ms from the start of the cut) of file time `t`, or null when `t` is cut out. */
export const cutTimeOf = (segments: readonly Span[], t: number): number | null => {
  let acc = 0;
  for (const s of segments) {
    if (t >= s.start && t < s.end) return acc + (t - s.start);
    acc += s.end - s.start;
  }
  return null;
};

/** File time of cut time `ms`. */
export const fileTimeOf = (segments: readonly Span[], ms: number): number | null => {
  let acc = 0;
  for (const s of segments) {
    const len = s.end - s.start;
    if (ms < acc + len) return s.start + Math.max(0, ms - acc);
    acc += len;
  }
  return null;
};

/** Where playback continues from file time `t`: `t` when kept, else the next kept start (null: the cut is over). */
export const playFrom = (kept: readonly Span[], t: number): number | null => {
  for (const s of kept) {
    if (t < s.start) return s.start;
    if (t < s.end) return t;
  }
  return null;
};

// ---- Scenes ⇄ transcript ---------------------------------------------------------------------------

export type TalkRun = { from: number; to: number; src: string };

const clipSpan = (v: VideoClip, fileMs: number): Span => ({ start: v.trim_start_ms ?? 0, end: Math.min(fileMs, v.trim_end_ms ?? fileMs) });

/**
 * Runs of consecutive scenes that play `src` forward without going back: each scene's clip starts
 * at or after the end of the one before (±1 ms), not stretched. A run of one scene counts.
 */
export const findRuns = (t: VideoTimeline, src: string, fileMs: number): TalkRun[] => {
  const runs: TalkRun[] = [];
  let k = 0;
  const ok = (s: Scene | undefined) => !!s?.video && s.video.src === src && s.video.fit_time !== "stretch";
  while (k < t.scenes.length) {
    if (!ok(t.scenes[k])) {
      k += 1;
      continue;
    }
    let j = k;
    while (j + 1 < t.scenes.length && ok(t.scenes[j + 1]) && clipSpan(t.scenes[j + 1].video!, fileMs).start >= clipSpan(t.scenes[j].video!, fileMs).end - 1) j += 1;
    runs.push({ from: k, to: j, src });
    k = j + 1;
  }
  return runs;
};

/** The run of `src` to edit: the one containing scene `at`, else the longest. */
export const pickRun = (t: VideoTimeline, src: string, fileMs: number, at?: number | null): TalkRun | null => {
  const runs = findRuns(t, src, fileMs);
  if (!runs.length) return null;
  const hit = at != null ? runs.find((r) => at >= r.from && at <= r.to) : undefined;
  return hit ?? runs.reduce((a, b) => (b.to - b.from > a.to - a.from ? b : a));
};

/** The editing state a run of scenes stands for: its trims are the kept spans; scenes that continue one another are splits. */
export const stateFromRun = (t: VideoTimeline, run: TalkRun, fileMs: number): TalkState => {
  const spans = t.scenes.slice(run.from, run.to + 1).map((s) => clipSpan(s.video!, fileMs));
  const splits: number[] = [];
  for (let k = 1; k < spans.length; k += 1) if (Math.abs(spans[k].start - spans[k - 1].end) <= 1) splits.push(spans[k].start);
  return { kept: normalize(spans, fileMs), splits, fixes: {} };
};

/** What a scene carries that the user put there (kept on re-cuts, never dropped silently). */
export const contentOf = (s: Scene): string[] => {
  const out: string[] = [];
  if (s.text?.trim()) out.push(`text "${s.text.trim().slice(0, 12)}${s.text.trim().length > 12 ? "…" : ""}"`);
  if (s.layers?.length) out.push(`${s.layers.length} layers`);
  if (s.keyframes?.length) out.push(`${s.keyframes.length} keyframes`);
  if (s.transition_in) out.push("transition");
  if (s.sfx?.length) out.push(`${s.sfx.length} sound effects`);
  if (s.template) out.push("template");
  if (s.narration) out.push("narration");
  if (s.audio) out.push("scene audio");
  return out;
};

/** A scene of the run without the user's content (what a new piece of the cut starts from). */
const bareScene = (s: Scene, id: string): Scene => {
  const out: Scene = { ...s, id, text: null, highlights: [], image: null, audio: null, narration: null };
  delete out.layers;
  delete out.keyframes;
  delete out.transition_in;
  delete out.sfx;
  delete out.template;
  delete out.text_pages;
  return out;
};

const uniqueIdIn = (base: string, taken: Set<string>): string => {
  let id = base;
  for (let k = 2; taken.has(id); k += 1) id = `${base}-${k}`;
  taken.add(id);
  return id;
};

export type ApplyInput = {
  timeline: VideoTimeline;
  src: string;
  fileMs: number;
  /** The run being re-cut; null: new scenes after scene `insertAfter` (-1: at the start). */
  run: TalkRun | null;
  insertAfter?: number;
  segments: readonly Segment[];
  /** Subtitle cues for the new run (cut time, from `cutCues`); null: leave subtitles alone. */
  cues?: SubtitleCue[] | null;
  /** Where the run starts in video time (ms), and the old run's end, for replacing its cues. */
  runStartMs?: number;
  oldRunEndMs?: number;
};

export type ApplyResult = {
  timeline: VideoTimeline;
  /** Index of the first scene of the new run, and how many. */
  first: number;
  count: number;
  /** What happened, for the note. */
  notes: string[];
  /** Content that moved or was lost. */
  warnings: string[];
};

/**
 * The cut as scenes (one undo step for the caller). Each segment is a scene playing that part of
 * the file: `video` = the run's clip settings with the segment as trims and volume 1,
 * `duration_mode: "clip"`, `duration_ms` = its play length (at least 500 ms). Nothing else is
 * set. On a re-cut every old scene keeps its id and content on the segment it overlaps most (when
 * two want the same segment, the larger overlap wins); an old scene left without a segment that
 * carries content moves to the nearest segment that has none, else it is removed and the warning
 * says what went with it. Segments without an old scene are new scenes copied from the nearest
 * old one without its content.
 */
export const applyCut = (input: ApplyInput): ApplyResult => {
  const { timeline: t, src, fileMs, run, segments } = input;
  const notes: string[] = [];
  const warnings: string[] = [];
  const old = run ? t.scenes.slice(run.from, run.to + 1) : [];
  const oldSpans = old.map((s) => clipSpan(s.video!, fileMs));
  const taken = new Set(t.scenes.filter((_, i) => !run || i < run.from || i > run.to).map((s) => s.id));
  // Each old scene's best segment.
  const best = oldSpans.map((sp) => {
    let b = -1;
    let ov = 0;
    segments.forEach((g, k) => {
      const o = overlap(sp, g);
      if (o > ov) {
        ov = o;
        b = k;
      }
    });
    return { seg: b, ov };
  });
  const owner: number[] = segments.map(() => -1);
  old.forEach((_, i) => {
    const { seg, ov } = best[i];
    if (seg < 0) return;
    if (owner[seg] < 0 || ov > best[owner[seg]].ov) owner[seg] = i;
  });
  const placed = new Set(owner.filter((o) => o >= 0));
  // Old scenes left out: with content, to the nearest segment whose scene carries none.
  for (let i = 0; i < old.length; i += 1) {
    if (placed.has(i)) continue;
    const content = contentOf(old[i]);
    if (!content.length) {
      notes.push(`The part of scene "${old[i].id}" was ${best[i].seg < 0 ? "deleted entirely" : "merged into a neighboring scene"}, so the scene was removed`);
      continue;
    }
    const mid = (oldSpans[i].start + oldSpans[i].end) / 2;
    const order = segments
      .map((g, k) => ({ k, d: g.end <= mid ? mid - g.end : g.start >= mid ? g.start - mid : 0 }))
      .sort((a, b) => a.d - b.d);
    const free = order.find(({ k }) => owner[k] < 0 || !contentOf(old[owner[k]]).length);
    if (free) {
      if (owner[free.k] >= 0) notes.push(`Scene "${old[owner[free.k]].id}" gave way to "${old[i].id}" (which has ${content.join(", ")})`);
      owner[free.k] = i;
      placed.add(i);
      warnings.push(`The ${content.join(", ")} of scene "${old[i].id}" were in a part that was ${best[i].seg < 0 ? "deleted" : "merged into another scene"}, and moved to the scene at ${(segments[free.k].start / 1000).toFixed(1)}–${(segments[free.k].end / 1000).toFixed(1)} s`);
    } else {
      warnings.push(`The ${content.join(", ")} of scene "${old[i].id}" were deleted with their part (no empty scene to put them in; ⌘Z restores)`);
    }
  }
  const base: VideoClip = (old.find((s) => s.video)?.video ?? { src }) as VideoClip;
  const template: Scene = old[0] ?? { id: "talk", duration_ms: 1000, text: null, highlights: [], image: null, motion: "static", audio: null, narration: null };
  const stem = (src.split("/").pop() ?? "talk").replace(/^asset:/, "").replace(/\.[^.]+$/, "").replace(/[^\w-]+/g, "-").slice(0, 16) || "talk";
  const made: Scene[] = segments.map((g, k) => {
    const o = owner[k] >= 0 ? old[owner[k]] : null;
    const clip0: VideoClip = { ...(o?.video ?? base), src };
    const speed = clip0.speed && clip0.speed > 0 && clip0.fit_time !== "stretch" ? clip0.speed : 1;
    const video: VideoClip = { ...clip0, trim_start_ms: Math.round(g.start), trim_end_ms: Math.round(g.end), volume: 1 };
    if (!(video.trim_start_ms! > 0)) delete video.trim_start_ms;
    const playMs = Math.round((g.end - g.start) / speed);
    let scene: Scene;
    if (o) scene = { ...o };
    else {
      let near = template;
      let d = Infinity;
      oldSpans.forEach((sp, i) => {
        const dist = Math.abs((sp.start + sp.end) / 2 - (g.start + g.end) / 2);
        if (dist < d) {
          d = dist;
          near = old[i];
        }
      });
      scene = bareScene(near, uniqueIdIn(`${stem}-${String(k + 1).padStart(2, "0")}`, taken));
    }
    return { ...scene, image: null, video, duration_mode: "clip", duration_ms: Math.max(500, playMs) };
  });
  // Content longer than its new piece: the scene holds its last frame.
  for (const s of made) {
    const floor = innerEndMs(s);
    if (floor > s.duration_ms + 1) warnings.push(`The content of scene "${s.id}" runs to ${(floor / 1000).toFixed(1)} s, longer than this ${(s.duration_ms / 1000).toFixed(1)} s part: it will hold on the last frame until the end`);
  }
  const at = run ? run.from : Math.max(-1, Math.min(t.scenes.length - 1, input.insertAfter ?? t.scenes.length - 1)) + 1;
  // The first scene of the video cannot have a transition (validation rejects it).
  if (at === 0 && made[0]?.transition_in) {
    const { transition_in: _t, ...rest } = made[0];
    made[0] = rest as Scene;
    warnings.push(`"${made[0].id}" became the first scene, and the first scene cannot have a transition, so its transition was removed`);
  }
  const scenes = [...t.scenes.slice(0, at), ...made, ...t.scenes.slice(run ? run.to + 1 : at)];
  let subtitles = t.subtitles;
  if (input.cues) {
    const oldIds = new Set(old.map((s) => s.id));
    const startMs = input.runStartMs ?? 0;
    const endMs = input.oldRunEndMs ?? startMs;
    const before = subtitles.length;
    subtitles = subtitles.filter((c) => {
      if (c.auto && oldIds.has(c.auto.scene)) return false;
      // A cue inside the old run's time (it showed the speech that is being re-cut).
      const mid = (c.start_ms + c.end_ms) / 2;
      return !(run && mid >= startMs && mid < endMs);
    });
    const replaced = before - subtitles.length;
    const placedCues = input.cues.map((c) => shiftCue(c, startMs));
    // Cues after the run move with the change in its length.
    const delta = sceneRunMs(made, t.fps) - (run ? endMs - startMs : 0);
    subtitles = subtitles.map((c) => (!c.auto && c.start_ms >= (run ? endMs : startMs) && delta !== 0 ? shiftCue(c, delta) : c));
    subtitles = [...subtitles, ...placedCues].sort((a, b) => a.start_ms - b.start_ms || a.end_ms - b.end_ms);
    notes.push(`Wrote ${placedCues.length} subtitles (using the corrected text)${replaced ? `, replacing ${replaced} existing ones in this range` : ""}`);
  }
  const removed = old.filter((s) => !made.some((m) => m.id === s.id)).length;
  notes.unshift(`${made.length} scenes, ${(spanTotal(segments) / 1000).toFixed(2)} s in total${run ? ` (was ${old.length}${removed ? `, ${removed} removed` : ""})` : ""}`);
  return { timeline: { ...t, scenes, subtitles }, first: at, count: made.length, notes, warnings };
};

const shiftCue = (c: SubtitleCue, d: number): SubtitleCue => ({
  ...c,
  start_ms: Math.max(0, Math.round(c.start_ms + d)),
  end_ms: Math.max(0, Math.round(c.end_ms + d)),
  ...(c.words ? { words: c.words.map((w) => ({ ...w, start_ms: Math.max(0, Math.round(w.start_ms + d)), end_ms: Math.max(0, Math.round(w.end_ms + d)) })) } : {}),
});

/** The last moment a scene's own content needs (layers, keyframes, sound effects), as `sceneFloorMs` counts it. */
const innerEndMs = (s: Scene): number => {
  let end = 0;
  for (const l of s.layers ?? []) end = Math.max(end, l.end_ms ?? 0, ...(l.keyframes ?? []).map((k) => k.at_ms));
  for (const k of s.keyframes ?? []) end = Math.max(end, k.at_ms);
  for (const fx of s.sfx ?? []) end = Math.max(end, (fx.at_ms ?? 0) + 1);
  end = Math.max(end, s.transition_in?.duration_ms ?? 0);
  return end;
};

/** Frames a scene of `ms` lasts (vimmer-dsl `ms_to_frames`: round half up). */
export const msToFrames = (ms: number, fps: number): number => Math.floor((ms * fps + 500) / 1000);

/** How long the made scenes play in video time (ms), frame by frame as the resolver counts. */
export const sceneRunMs = (scenes: readonly Scene[], fps: number): number =>
  Math.round((scenes.reduce((n, s) => n + msToFrames(s.duration_ms, fps), 0) * 1000) / fps);

// ---- Subtitles of the cut --------------------------------------------------------------------------

const LINE_HOLD_MS = 600;
const LINE_JOIN_MS = 1000;

/**
 * Subtitle cues for the cut (video time from the start of the run): the kept words with their
 * corrected text, placed where each plays in its segment (segments counted in whole frames, as
 * the scenes will be), cut into lines like the resolver's derived cues — at sentence ends, and
 * where a line would be wider than `maxCols` at the best place (clause punctuation, then the
 * longest pause or cut, never inside a whisper token). A line stays up 600 ms after its last word
 * or until the next line when that comes within a second. These are the user's cues (no `auto`):
 * the derived ones would be made from the recognizer's own text and times.
 */
export const cutCues = (doc: TalkDoc, state: TalkState, segments: readonly Segment[], fps: number, maxCols: number): SubtitleCue[] => {
  type W = { text: string; start: number; end: number; joined: boolean; brk: number };
  const placed: W[] = [];
  let offset = 0;
  // Validation measures the timeline by the saved lengths (vimmer-dsl subtitle_out_of_range):
  // no cue may end after them, though the frames may run a little longer.
  let savedTotal = 0;
  for (const g of segments) {
    const playMs = Math.max(500, g.end - g.start);
    savedTotal += Math.max(500, Math.round(g.end - g.start));
    const sceneMs = Math.round((msToFrames(playMs, fps) * 1000) / fps);
    let first = true;
    // Segments are in file order: start at the first word that can be in this one.
    let lo = 0;
    let hi = doc.words.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (doc.words[mid].end < g.start) lo = mid + 1;
      else hi = mid;
    }
    for (let i = lo; i < doc.words.length && doc.words[i].start < g.end; i += 1) {
      const w = doc.words[i];
      const mid = (w.start + w.end) / 2;
      if (mid < g.start || mid >= g.end) continue;
      const text = wordText(doc, state, i);
      if (!text.trim()) continue;
      const s = offset + Math.max(0, w.start - g.start);
      const e = offset + Math.min(g.end - g.start, w.end - g.start);
      const prev = placed[placed.length - 1];
      // A pause, or a cut, before this word is a place to break.
      const brk = !prev ? 0 : first && !g.joined ? 10_000 : Math.max(0, s - prev.end);
      placed.push({ text, start: Math.round(s), end: Math.round(Math.max(s, e)), joined: w.joined && !first, brk });
      first = false;
    }
    offset += sceneMs;
  }
  // Lines.
  const lines: [number, number][] = [];
  let a = 0;
  let width = 0;
  for (let i = 0; i < placed.length; i += 1) {
    const w = cols(placed[i].text);
    if (i > a && width + w > maxCols) {
      let cut = -1;
      let score = -1;
      for (let c = a + 1; c <= i; c += 1) {
        if (placed[c].joined) continue;
        let wid = 0;
        for (let x = a; x < c; x += 1) wid += cols(placed[x].text);
        if (wid * 3 < maxCols) continue;
        const sc = (CLAUSE_END.test(placed[c - 1].text) ? 1_000_000 : 0) + Math.min(placed[c].brk, 99_999) * 10 + c;
        if (sc > score) {
          score = sc;
          cut = c;
        }
      }
      if (cut < 0) cut = i;
      lines.push([a, cut]);
      a = cut;
      width = 0;
      for (let x = a; x < i; x += 1) width += cols(placed[x].text);
    }
    width += w;
    if (SENTENCE_END.test(placed[i].text)) {
      lines.push([a, i + 1]);
      a = i + 1;
      width = 0;
    }
  }
  if (a < placed.length) lines.push([a, placed.length]);
  const total = Math.min(offset, savedTotal);
  const cues: SubtitleCue[] = [];
  lines.forEach(([x, y], n) => {
    const line = placed.slice(x, y);
    if (!line.length) return;
    const start = line[0].start;
    const lastEnd = line[line.length - 1].end;
    const next = lines[n + 1] ? placed[lines[n + 1][0]]?.start : undefined;
    let end = next != null && next <= lastEnd + LINE_JOIN_MS ? next : lastEnd + LINE_HOLD_MS;
    end = Math.max(Math.min(end, total), Math.min(lastEnd, total));
    if (end <= start) return;
    const words: WordTiming[] = line.map((w, k) => ({
      text: k === 0 ? w.text.trimStart() : k === line.length - 1 ? w.text.trimEnd() : w.text,
      start_ms: Math.min(Math.max(w.start, start), end),
      end_ms: Math.min(Math.max(w.end, start), end),
    }));
    if (line.length === 1) words[0].text = words[0].text.trim();
    cues.push({ start_ms: start, end_ms: end, text: words.map((w) => w.text).join(""), words });
  });
  return cues;
};

/** Subtitle columns of the timeline (vimmer-dsl `max_cols`). */
export const maxCols = (t: VideoTimeline): number => (t.resolution.width >= t.resolution.height ? 42 : 28);

// ---- Asking for the words -------------------------------------------------------------------------

/**
 * A timeline that makes the resolver recognize the speech of `src` (and nothing else): one scene
 * playing the whole file with its sound, derived subtitles on. `measurements.words["clip:<src>"]`
 * of its `recognize` resolution are the file's words from its start. The language is the
 * timeline's when it sets one.
 */
export const probeTimeline = (t: VideoTimeline, src: string): VideoTimeline => ({
  fps: t.fps,
  resolution: t.resolution,
  settings: { subtitles: { auto: "on", ...(t.settings?.subtitles?.language ? { language: t.settings.subtitles.language } : {}) } },
  scenes: [{ id: "talk-probe", duration_ms: 1000, duration_mode: "clip", text: null, highlights: [], image: null, motion: "static", audio: null, narration: null, video: { src, volume: 1 } }],
  subtitles: [],
});

/** The words and file length out of a resolution of `probeTimeline`. */
export const wordsFromResolution = (json: { measurements?: Record<string, unknown>; resolved?: { scenes?: { clip?: { trim_start_ms: number; source_ms: number } }[] } }, src: string): { words: RawWord[] | null; fileMs: number | null } => {
  const all = (json.measurements?.words ?? {}) as Record<string, RawWord[]>;
  const words = all[`clip:${src}`] ?? null;
  const clip = json.resolved?.scenes?.[0]?.clip;
  return { words, fileMs: clip ? clip.trim_start_ms + clip.source_ms : null };
};

// ---- Peaks when the media cache has none ---------------------------------------------------------

/**
 * `wave.json`-like peaks (50 a second, 0..255 absolute peaks of the sound mixed to mono, as
 * vimmer-media `wave_peaks`) from decoded samples: the panel decodes the file in the browser when
 * the import pipeline has not made `wave.json` (plain browser editor, import still running).
 */
export const peaksFromSamples = (channels: readonly Float32Array[], sampleRate: number, perSecond = 50): Wave => {
  const len = channels.reduce((n, c) => Math.max(n, c.length), 0);
  const win = Math.max(1, Math.round(sampleRate / perSecond));
  const peaks: number[] = [];
  for (let i = 0; i < len; i += win) {
    let m = 0;
    const end = Math.min(len, i + win);
    for (let k = i; k < end; k += 1) {
      let v = 0;
      for (const c of channels) v += c[k] ?? 0;
      v = Math.abs(v / Math.max(1, channels.length));
      if (v > m) m = v;
    }
    peaks.push(Math.min(255, Math.round(m * 255)));
  }
  return { perSecond, peaks };
};

// ---- The run on the timeline: video time ⇄ file time ------------------------------------------------

/** Where each scene of the run plays: video time (display ms) ⇄ file time. */
export type RunPlace = { index: number; startMs: number; endMs: number; trimStart: number; trimEnd: number; speed: number }[];

export const runPlaces = (t: VideoTimeline, run: TalkRun | null, spans: readonly { startMs: number; endMs: number }[], fileMs: number): RunPlace => {
  if (!run) return [];
  const out: RunPlace = [];
  for (let i = run.from; i <= run.to; i += 1) {
    const v = t.scenes[i]?.video;
    const sp = spans[i];
    if (!v || !sp) continue;
    const c = clipSpan(v, fileMs);
    out.push({ index: i, startMs: sp.startMs, endMs: sp.endMs, trimStart: c.start, trimEnd: c.end, speed: v.speed && v.speed > 0 ? v.speed : 1 });
  }
  return out;
};

/** File time shown at video time `ms` (null: not in the run, or a frozen tail). */
export const fileAtVideo = (places: RunPlace, ms: number): number | null => {
  for (const p of places) {
    if (ms < p.startMs || ms >= p.endMs) continue;
    const t = p.trimStart + (ms - p.startMs) * p.speed;
    return t < p.trimEnd ? t : null;
  }
  return null;
};

/** Video time where file time `t` plays (null: cut out). */
export const videoAtFile = (places: RunPlace, t: number): number | null => {
  for (const p of places) if (t >= p.trimStart && t < p.trimEnd) return Math.min(p.endMs - 1, p.startMs + (t - p.trimStart) / p.speed);
  return null;
};

/** The word being said at file time `t` (binary search; -1: before the first word, or none). */
export const wordAt = (doc: TalkDoc, t: number): number => {
  let lo = 0;
  let hi = doc.words.length - 1;
  let ans = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (doc.words[mid].start <= t) {
      ans = mid;
      lo = mid + 1;
    } else hi = mid - 1;
  }
  return ans >= 0 && t < doc.words[ans].end + 150 ? ans : -1;
};
