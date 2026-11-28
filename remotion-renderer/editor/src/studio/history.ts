// Saving by itself, and going back to an earlier version (desktop `history.rs`). Pure parts:
// whether to save now, the on/off setting, and how a version is described in the History tab.
import type { SaveKind, VersionInfo } from "./types.ts";

/** How long the editor waits after the last change before it saves a project by itself. */
export const AUTOSAVE_IDLE_MS = 2000;
/** Local-storage key of the "Save automatically" switch (on unless turned off). */
export const AUTOSAVE_KEY = "vimmer-studio-autosave";

type Store = Pick<Storage, "getItem" | "setItem">;

export const autosaveEnabled = (store: Store | null): boolean => {
  try {
    return store?.getItem(AUTOSAVE_KEY) !== "off";
  } catch {
    return true;
  }
};

export const setAutosaveEnabled = (store: Store | null, on: boolean): void => {
  try {
    store?.setItem(AUTOSAVE_KEY, on ? "on" : "off");
  } catch {
    /* storage unavailable: the switch lasts until the window closes */
  }
};

/** A project with changes saves by itself, unless the switch is off or a save is under way. Drafts never do (they have no folder yet). */
export const shouldAutosave = (s: { inProject: boolean; dirty: boolean; enabled: boolean; saving: boolean }): boolean =>
  s.inProject && s.dirty && s.enabled && !s.saving;

const pad = (n: number) => String(n).padStart(2, "0");
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const dayStart = (ms: number) => {
  const d = new Date(ms);
  return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
};

/** "14:03" */
export const clockLabel = (ms: number): string => {
  const d = new Date(ms);
  return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
};

/** The heading of a day of versions: "Today", "Yesterday" or "Nov 25" (with the year when not this year). */
export const dayLabel = (ms: number, now: number): string => {
  const days = Math.round((dayStart(now) - dayStart(ms)) / 86_400_000);
  if (days === 0) return "Today";
  if (days === 1) return "Yesterday";
  const d = new Date(ms);
  const year = d.getFullYear() === new Date(now).getFullYear() ? "" : ` ${d.getFullYear()}`;
  return `${MONTHS[d.getMonth()]} ${d.getDate()}${year}`;
};

export const KIND_LABEL: Record<SaveKind, string> = { manual: "Saved", auto: "Autosaved", restore: "Restored" };

/** What a version holds: "8 scenes · 47 s". */
export const versionFacts = (v: Pick<VersionInfo, "scenes" | "durationMs">): string => {
  const parts: string[] = [];
  if (v.scenes != null) parts.push(`${v.scenes} ${v.scenes === 1 ? "scene" : "scenes"}`);
  if (v.durationMs != null) parts.push(`${Math.round(v.durationMs / 1000)} s`);
  return parts.join(" · ");
};

/** Versions (newest first) in days, newest day first. */
export const byDay = <V extends Pick<VersionInfo, "savedMs">>(versions: V[], now: number): { day: string; versions: V[] }[] => {
  const out: { day: string; versions: V[] }[] = [];
  for (const v of versions) {
    const day = dayLabel(v.savedMs, now);
    const last = out[out.length - 1];
    if (last?.day === day) last.versions.push(v);
    else out.push({ day, versions: [v] });
  }
  return out;
};

/** The line next to the file name: what the last save did. */
export const saveStateLabel = (s: { saving: boolean; dirty: boolean; savedAt: number | null; auto: boolean }): string | null => {
  if (s.saving) return "Saving…";
  if (s.dirty) return s.auto ? "Unsaved changes, saving soon" : null;
  return s.savedAt ? `Saved ${clockLabel(s.savedAt)}` : null;
};
