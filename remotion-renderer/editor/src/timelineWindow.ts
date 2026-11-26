// What part of the timeline is drawn (P4 "10 分钟"): a 10-minute timeline is 36,000 px wide at the
// default zoom with hundreds of scene, cue and keyframe blocks, and every edit (and every playback
// frame) re-renders the rows. Only the blocks near the visible part are rendered; the ruler's
// ticks thin out as the zoom goes down. Pure; unit-tested in test/editor-timeline-window.test.ts.

/** The x range of the tracks (px from the time origin) worth rendering. */
export type XRange = { lo: number; hi: number };

/** Everything: before the scroll area has been measured. */
export const ALL: XRange = { lo: -Infinity, hi: Infinity };

/**
 * The tracks' x range to render for a scroll area scrolled to `scrollLeft`, `clientWidth` wide,
 * whose sticky label column is `labelW` wide: what shows, plus one screen on each side so a scroll
 * or a drag never reaches an unrendered block before the next update.
 */
export const visibleRange = (scrollLeft: number, clientWidth: number, labelW: number): XRange => {
  if (!(clientWidth > 0)) return ALL;
  const lo = scrollLeft - labelW;
  const hi = scrollLeft + clientWidth - labelW;
  return { lo: lo - clientWidth, hi: hi + clientWidth };
};

/** True when a block from `x0` to `x1` (px) is in `r`. */
export const inRange = (r: XRange, x0: number, x1: number): boolean => x1 >= r.lo && x0 <= r.hi;

// Tick steps in seconds: the minor one is at least MINOR_PX apart, the labelled one LABEL_PX.
const MINOR_STEPS = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600];
const LABEL_STEPS = [5, 10, 15, 30, 60, 120, 300, 600];
const MINOR_PX = 8;
const LABEL_PX = 60;

/** Ruler steps for `pps` pixels a second: a tick every `minor` s, a label every `label` s. */
export const tickSteps = (pps: number): { minor: number; label: number } => {
  const minor = MINOR_STEPS.find((s) => s * pps >= MINOR_PX) ?? MINOR_STEPS[MINOR_STEPS.length - 1];
  const label = LABEL_STEPS.find((s) => s % minor === 0 && s * pps >= LABEL_PX) ?? LABEL_STEPS[LABEL_STEPS.length - 1];
  return { minor, label: Math.max(label, minor) };
};

/** The ruler's ticks (seconds) up to `widthPx`, inside `r`, and which of them carry a label. */
export const rulerTicks = (widthPx: number, pps: number, r: XRange): { s: number; labelled: boolean }[] => {
  const { minor, label } = tickSteps(pps);
  const last = Math.ceil(widthPx / pps);
  const first = Number.isFinite(r.lo) ? Math.max(0, Math.floor(r.lo / pps / minor) * minor) : 0;
  const end = Number.isFinite(r.hi) ? Math.min(last, Math.ceil(r.hi / pps)) : last;
  const out: { s: number; labelled: boolean }[] = [];
  for (let s = first; s <= end; s += minor) out.push({ s, labelled: s % label === 0 });
  return out;
};
