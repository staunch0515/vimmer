// Several projects exported one after the other: the shell renders one at a time. The queue is
// kept here, not in a page, so it goes on while the user looks at something else.
import { cancelRender, listenRender } from "../render";
import { DEFAULT_OPTIONS } from "../renderOptions";
import { errorText, tauriApi } from "./api";
import { dramaApi } from "./drama";
import { startProjectRender } from "./projectRender";

export type ExportState = "waiting" | "running" | { output: string } | { error: string };
export type ExportJob = { dir: string; name: string; state: ExportState };

let jobs: ExportJob[] = [];
let running = false;
const listeners = new Set<() => void>();
const set = (next: ExportJob[]) => {
  jobs = next;
  listeners.forEach((l) => l());
};
const mark = (dir: string, state: ExportState) => set(jobs.map((j) => (j.dir === dir ? { ...j, state } : j)));
export const exportJobs = (): ExportJob[] => jobs;
export const subscribeExports = (l: () => void): (() => void) => {
  listeners.add(l);
  return () => void listeners.delete(l);
};

/** Renders one project; its video is made first when it has none. */
const exportOne = async (dir: string): Promise<ExportState> => {
  const seen = await dramaApi.view(dir);
  if (seen.drama && !seen.built) await dramaApi.build(dir);
  const { timelineJson } = await tauriApi.openProject(dir);
  let off = () => undefined as void;
  try {
    let done: (s: ExportState) => void = () => undefined;
    const end = new Promise<ExportState>((r) => (done = r));
    off = await listenRender(() => undefined, (f) => done(f.ok && f.output ? { output: f.output } : { error: f.cancelled ? "Stopped." : f.error ?? "It could not be exported." }));
    await startProjectRender(dir, timelineJson, DEFAULT_OPTIONS);
    return await end;
  } finally {
    off();
  }
};

/** Exports these projects into their own folders. What fails says so; the others go on. */
export const exportMany = async (projects: { dir: string; name: string }[]): Promise<void> => {
  if (running) throw new Error("Videos are being exported already. Wait for them, or stop first.");
  running = true;
  set(projects.map((p) => ({ ...p, state: "waiting" })));
  try {
    for (const { dir } of projects) {
      if (jobs.find((j) => j.dir === dir)?.state !== "waiting") continue;
      mark(dir, "running");
      mark(dir, await exportOne(dir).catch((e): ExportState => ({ error: errorText(e) })));
    }
  } finally {
    running = false;
    set([...jobs]);
  }
};
export const exporting = (): boolean => running;
export const stopExports = () => {
  set(jobs.map((j) => (j.state === "waiting" ? { ...j, state: { error: "Stopped." } } : j)));
  void cancelRender();
};
