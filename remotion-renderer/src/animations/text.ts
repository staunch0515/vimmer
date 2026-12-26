// The words of an animation: which stand together, how wide they are. No React here, for the tests.

/** Words that come up together. `mark`: they stood between *stars*; `gap`: a space before them. */
export type Chunk = { text: string; mark: boolean; gap: boolean };
const WIDE = /[\u1100-\u11ff\u2e80-\u9fff\uac00-\ud7af\uf900-\ufaff\uff00-\uff60]/;

/** A line in its chunks, cut at the spaces. Between Chinese or Japanese ones no space is shown. */
export const chunks = (line: string): Chunk[] => {
  const out: Chunk[] = [];
  let last = "";
  for (const m of line.trim().matchAll(/(\s*)(?:\*([^*]+)\*|([^\s*]+)|\*)/gu)) {
    const text = (m[2] ?? m[3] ?? "").trim().replace(/(?<=[\u2e80-\u9fff\uf900-\ufaff\uff00-\uff60])\s+(?=[\u2e80-\u9fff\uf900-\ufaff\uff00-\uff60])/gu, "");
    if (!text) continue;
    out.push({ text, mark: m[2] !== undefined, gap: !!m[1] && !!last && !(WIDE.test(last) && WIDE.test(text[0])) });
    last = [...text].at(-1)!;
  }
  return out;
};
/** About how wide a text is, in letters' heights. */
export const em = (text: string): number => [...text.replace(/\*/g, "")].reduce((n, c) => n + (WIDE.test(c) ? 1 : /[A-ZMW@%&]/.test(c) ? 0.72 : /[ilj.,'!:;|]/.test(c) ? 0.3 : c === " " ? 0.27 : 0.59), 0);
/** The chunks in at most `rows` rows, cut where the words come out largest, and their size. */
export const rowsOf = (text: string, size: number, max: number, rows: number): { size: number; rows: Chunk[][] } => {
  const list = chunks(text);
  const wide = (r: Chunk[]) => r.reduce((n, c, i) => n + em(c.text) + (c.gap && i ? 0.27 : 0), 0);
  let best = { size: Math.min(size, max / Math.max(0.1, wide(list))), rows: [list] };
  for (let cut = 1; rows > 1 && cut < list.length; cut++) {
    const two = [list.slice(0, cut), list.slice(cut)], fits = Math.min(size, max / Math.max(wide(two[0]), wide(two[1])));
    if (fits > best.size * 1.05) best = { size: fits, rows: two };
  }
  return best;
};
/** The size with which a text is no wider than `max`, at most `size`. */
export const fit = (text: string, size: number, max: number): number => Math.min(size, max / Math.max(0.1, chunks(text).reduce((n, c) => n + em(c.text) + (c.gap ? 0.27 : 0), 0)));
