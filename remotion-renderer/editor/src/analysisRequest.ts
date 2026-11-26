// How the assistant panel's "分析素材…" hint opens the asset panel's analysis flow (P3-2): a tiny
// sticky store, so the asset panel needs no new props. The asset panel opens its own
// confirmation (the estimate, what is sent, the cost); nothing is analyzed from here.

let pending: number | null = null;
const listeners = new Set<() => void>();

/** Asks the asset panel to open "分析 N 个未分析的…" (it shows the confirmation first). */
export const requestAnalysis = (): void => {
  pending = Date.now();
  listeners.forEach((l) => l());
};

/** The open request, taken once (the asset panel calls it when it mounts or is notified). */
export const takeAnalysisRequest = (): boolean => {
  const had = pending !== null;
  pending = null;
  return had;
};

export const subscribeAnalysis = (l: () => void): (() => void) => {
  listeners.add(l);
  return () => void listeners.delete(l);
};
