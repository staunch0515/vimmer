// The clock of an animation. Its scenes are drawn for the times of one recording; another voice or
// language says the same at other moments. `cues` tell when what is said at a time of the scene
// (seconds) is said here (milliseconds, or parts of the shot's length): between them the clock runs
// evenly, so every movement still falls on its word.
export type Cue = [number, number];

/** The scene's time at `ms` of a shot `total` ms long. */
export const sceneTime = (ms: number, total: number, from: number, to: number, cues: Cue[] = [], parts = false): number => {
  const at: Cue[] = [[from, 0]];
  for (const [t, m] of cues) {
    const here = parts ? m * total : m, last = at[at.length - 1];
    if (t > last[0] && t < to && here > last[1] && here < total) at.push([t, here]);
  }
  at.push([to, Math.max(total, at[at.length - 1][1] + 1)]);
  const i = Math.max(1, at.findIndex(([, m]) => ms <= m));
  const [t0, m0] = at[ms > at[at.length - 1][1] ? at.length - 2 : i - 1], [t1, m1] = at[ms > at[at.length - 1][1] ? at.length - 1 : i];
  return Math.min(to, t0 + ((t1 - t0) * (ms - m0)) / (m1 - m0));
};
