// The desktop commands of "按素材出片" (desktop/src-tauri/src/cut_media.rs). The mocked shell
// (studio/app-dev.tsx) answers the same commands with studio/fakeCut.ts.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { CutArgs, CutEstimate, CutProgress, CutResult } from "./cutFromMedia";
import { inTauri } from "./project";

const unavailable = "Cutting from media needs the desktop app.";

/** What a cut would send and cost. Sends nothing. */
export const cutEstimate = async (dir: string, args: CutArgs): Promise<CutEstimate> => {
  if (!inTauri()) throw new Error(unavailable);
  return invoke<CutEstimate>("cut_from_media_estimate", { dir, args: { ...args, confirmed: false } });
};

/** Starts the paid request. Call only from the confirm button. */
export const cutStart = async (dir: string, args: CutArgs): Promise<{ job: string }> => {
  if (!inTauri()) throw new Error(unavailable);
  // `confirmed` is set here and nowhere else: this is the call behind the confirm button.
  return invoke<{ job: string }>("cut_from_media_start", { dir, args: { ...args, confirmed: true } });
};

export const cutCancel = (job: string): Promise<boolean> => invoke<boolean>("cut_from_media_cancel", { job });

/** Progress and the result of `job`. Resolves to a function that stops listening. */
export const onCut = async (
  job: () => string | null,
  onProgress: (p: CutProgress) => void,
  onFinished: (r: CutResult) => void,
): Promise<() => void> => {
  const offs = await Promise.all([
    listen<CutProgress>("cut-from-media-progress", (e) => {
      if (e.payload.job === job()) onProgress(e.payload);
    }),
    listen<{ job: string; result: CutResult }>("cut-from-media-finished", (e) => {
      if (e.payload.job === job()) onFinished(e.payload.result);
    }),
  ]);
  return () => offs.forEach((o) => o());
};
