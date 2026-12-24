// The storyboard of a video (desktop/src-tauri/src/drama.rs): its data, the shell's commands, and
// the small decisions of its page (DramaPage.tsx). "Drama" in the names is from its first version,
// which knew filmed stories only.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { Lang, ProjectSummary } from "./types";

export type VideoModel = "kling" | "seedance";
/** What a shot shows: filmed by a video model, a drawn picture that moves slowly, the user's own
 *  picture or clip, or words. */
export type Seen = "film" | "draw" | "own" | "text";
/** Who says a line that no person in the video says. */
export const NARRATOR = "narrator";
export type DramaShot = {
  id: string;
  see: Seen;
  /** Worth filming: what "Key shots" films. */
  key: boolean;
  /** The user's own picture or clip, a file of the project; "": none chosen. */
  own: string;
  /** It is a phone's screen, shown in a phone's frame. */
  phone: boolean;
  /** The large words of a text shot, and up to five short lines under them. */
  big: string;
  points: string[];
  /** What is seen and what happens, for the user to read; not sent to fal.ai. */
  about?: string;
  seconds: number;
  /** Seconds of it that the video shows, from its middle; 0 or none: all. */
  show?: number;
  place: string;
  characters: string[];
  /** The props seen in the shot; dramas made before props have none. */
  props?: string[];
  picture: string;
  action: string;
  speaker: string;
  line: string;
  sound: string;
  caption: string;
  cut: "cut" | "fade";
  /** The user's own pictures laid over it, large; not sent anywhere. */
  screens?: DramaScreen[];
};
/** `at`: the words of the line it comes on with; "" for by itself. `phone`: in a phone's frame. */
export type DramaScreen = { file: string; at: string; phone: boolean };
export type DramaProp = { id: string; name: string; about?: string; look: string };
export type DramaCharacter = DramaProp & { voice: string };
export type Format = "portrait" | "landscape";
export type DramaScript = {
  schema: string;
  format: Format;
  /** The narrator's voice (Kokoro). */
  narrator: string;
  title: string;
  language: Lang;
  model: VideoModel;
  mood: string;
  characters: DramaCharacter[];
  props?: DramaProp[];
  places: { id: string; look: string }[];
  shots: DramaShot[];
};
/** `old`: made, but the script or a picture changed since. `sent`: being made at fal.ai.
 *  `unclear`: sending it broke off; it is never sent again by itself. */
export type ItemState = "none" | "done" | "sent" | "unclear" | "failed" | "refused" | "old";
export type DramaItem = { id: string; kind: "character" | "prop" | "picture" | "shot"; of: string; state: ItemState; usd: number; file: string | null; why: string | null;
  /** What the AI's look at it found; `ok` null: it could not be looked at. */
  check?: { ok: boolean | null; why?: string } | null };
export type DramaView = {
  dir: string;
  drama: DramaScript;
  /** Seconds that are filmed. */
  seconds: number;
  /** About how long each shot lasts in the video, and all of it. */
  lengths: Record<string, number>;
  length: number;
  /** What each choice of "How much is filmed" still costs in all; `why`: it cannot be chosen. */
  amounts: Record<Much, { usd: number | null; filmed: number | null; on?: boolean; why: string | null }>;
  items: DramaItem[];
  /** What is still to be paid for each stage, at list prices. */
  price: Record<DramaStage, number>;
  sentUsd: number;
  models: { id: VideoModel; label: string; usdPerSecond: number; usd: number; speaks: boolean }[];
  /** The project's timeline has been made. */
  built: boolean;
  /** Made from the user's own script; `leftOut`: its words that no shot says or shows,
   *  null when no spoken words were recognised in it. */
  follow: boolean;
  leftOut: string[] | null;
  running?: boolean;
  /** The project's timeline has been made from it at some time. */
  timeline: boolean;
  /** The text it was made from. */
  material?: string | null;
  /** There is an earlier script to go back to. */
  canUndo?: boolean;
};
/** How much of the video is filmed. */
export type Much = "none" | "key" | "all";
/** A new one: its script is still to be written, or `writing` just now. */
export type DramaEmpty = { dir: string; drama: null; writing: boolean };
/** What the AI made of a wish: the drama as it would be, not saved yet. */
export type DramaChange = DramaView & {
  answer: string;
  /** Ids of characters, props, places and shots. */
  changes: { changed: string[]; added: string[]; removed: string[]; moved: boolean };
  usd: number | null;
};
export type DramaWriteArgs = { dir: string; material: string; follow: boolean; language: Lang; seconds: number; format: Format; wish: string; model: VideoModel };
export type PlanRequest = Omit<DramaWriteArgs, "dir">;
/** One after the other, each looked at before the next is paid for: the characters and props,
 *  the scenes' stills drawn from them, the shots filmed from the stills. */
export type DramaStage = "cast" | "pictures" | "shots";
export type DramaRunArgs = { dir: string; stage: DramaStage; limitUsd: number; again?: string; only?: string[]; check?: boolean };
export type DramaFinished = { dir: string; ok: boolean; cancelled: boolean; problems: Record<string, string>; error: string | null; view: DramaView | null; keptEdits: boolean; built?: boolean; checked?: number; wrong?: number };

export const dramaApi = {
  keyState: (): Promise<boolean> => invoke("drama_key_state"),
  /** Saves the fal.ai key in the system keychain; blank removes it. */
  setKey: (key: string): Promise<boolean> => invoke("drama_set_key", { key }),
  writeEstimate: (material: string, follow: boolean): Promise<number> => invoke("drama_write_estimate", { material, follow }),
  /** The empty project a new one is written in. */
  create: (format: Format): Promise<ProjectSummary> => invoke("drama_new", { format }),
  /** Asks the AI for the script. Call only after the user saw the price. */
  write: (args: DramaWriteArgs): Promise<DramaView> => invoke("drama_write", { args }),
  view: (dir: string): Promise<DramaView | DramaEmpty> => invoke("drama_view", { dir }),
  save: (dir: string, drama: DramaScript): Promise<DramaView> => invoke("drama_save", { dir, drama }),
  /** What a change and one look cost, about. Nothing is sent. */
  aiEstimate: (chars: number): Promise<{ changeUsd: number; checkUsd: number }> => invoke("drama_ai_estimate", { chars }),
  /** Asks the AI to change the drama; saves nothing. Call only after the user saw the price. */
  change: (dir: string, change: string): Promise<DramaChange> => invoke("drama_change", { dir, change }),
  undo: (dir: string): Promise<DramaView> => invoke("drama_undo", { dir }),
  /** Has the AI look at all that was made and not looked at. */
  check: (dir: string): Promise<void> => invoke("drama_check", { dir }),
  /** Has pictures or shots made. Call only after the user confirmed `limitUsd`. */
  run: (args: DramaRunArgs): Promise<void> => invoke("drama_run", { args }),
  cancel: (): Promise<boolean> => invoke("drama_cancel"),
  build: (dir: string): Promise<{ keptEdits: boolean }> => invoke("drama_build", { dir }),
  onEvents: async (on: { progress: (dir: string) => void; finished: (f: DramaFinished) => void }): Promise<() => void> => {
    const off = await Promise.all([
      listen<{ dir: string }>("drama-progress", (e) => on.progress(e.payload.dir)),
      listen<DramaFinished>("drama-finished", (e) => on.finished(e.payload)),
    ]);
    return () => off.forEach((u) => u());
  },
};

export const dollars = (usd: number): string => `$${usd.toFixed(2)}`;
export const itemOf = (v: DramaView, id: string): DramaItem | undefined => v.items.find((i) => i.id === id);

export const stageOf = (i: DramaItem): DramaStage => (i.kind === "shot" ? "shots" : i.kind === "picture" ? "pictures" : "cast");
const STAGES: { stage: DramaStage; label: string }[] = [
  { stage: "cast", label: "Draw the people and props" },
  { stage: "pictures", label: "Draw the scenes" },
  { stage: "shots", label: "Film the shots" },
];

/** What the main button does now: the first stage that is not done; null when everything is made
 *  (or waits for a decision: one whose sending is unclear is only made again by itself). */
export const nextStep = (v: DramaView): { stage: DramaStage; usd: number; label: string } | null => {
  for (const { stage, label } of STAGES) {
    const open = v.items.filter((i) => stageOf(i) === stage && i.state !== "done");
    if (!open.length) continue;
    if (stage === "shots" ? open.every((i) => i.state === "unclear") : open.some((i) => i.state === "unclear")) return null;
    return { stage, usd: v.price[stage], label };
  }
  return null;
};

/** Whether a shot not filmed yet can be filmed by itself (a trial before paying for them all):
 *  its people, props and scenes are all there. */
export const canFilmAlone = (v: DramaView, i: DramaItem): boolean =>
  i.kind === "shot" && i.state === "none" && v.items.every((x) => x.kind === "shot" || x.state === "done");

/** The shots that can be chosen to be filmed now. */
export const choosable = (v: DramaView): DramaItem[] =>
  v.items.every((x) => x.kind === "shot" || x.state === "done") ? v.items.filter((i) => i.kind === "shot" && ["none", "old", "failed", "refused"].includes(i.state)) : [];

/** Whole cents, rounded up: the confirmed price must hold what is sent. */
export const cents = (usd: number): number => Math.ceil(Math.round(usd * 1e6) / 1e4) / 100;

/** What may be spent beyond the price on drawing wrong pictures again: two more tries for one,
 *  half the price for many. Shots are never filmed again by themselves. */
export const spare = (stage: DramaStage, usd: number, single: boolean): number => (stage === "shots" ? 0 : cents(single ? usd * 2 : Math.max(usd / 2, Math.min(usd * 2, 0.16))));

/** What was made and not looked at yet. */
export const unchecked = (v: DramaView): DramaItem[] => v.items.filter((i) => i.state === "done" && (i.check?.ok ?? null) === null);

/** The parts of a line a picture can come on with. */
export const phrases = (line: string): string[] => line.split(/[，。！？；：、,.!?;:…—]+/u).map((x) => x.trim()).filter(Boolean);

/** A change in words: "Changed: shots 3 and 8, Wang". Shots by their numbers, removed ones by the old. */
export const changeText = (before: DramaScript, after: DramaScript, c: DramaChange["changes"]): string[] => {
  const name = (d: DramaScript, id: string): string | null => {
    const n = d.shots.findIndex((s) => s.id === id);
    if (n >= 0) return `shot ${n + 1}`;
    const who = d.characters.find((x) => x.id === id) ?? d.props?.find((x) => x.id === id);
    return who ? `“${who.name || id}”` : d.places.some((p) => p.id === id) ? "a place" : null;
  };
  const list = (d: DramaScript, ids: string[]) => [...new Set(ids.map((i) => name(d, i)).filter((x): x is string => !!x))].join(", ");
  return [
    c.changed.length ? `Changed: ${list(after, c.changed)}` : "",
    c.added.length ? `Added: ${list(after, c.added)}` : "",
    c.removed.length ? `Removed: ${list(before, c.removed)}` : "",
    c.moved ? "The order of the shots changed" : "",
  ].filter(Boolean);
};

/** What a change adds to what is still to be paid. */
export const changeUsd = (before: DramaView, after: DramaView): number =>
  Math.max(0, Math.round((["cast", "pictures", "shots"] as const).reduce((n, s) => n + after.price[s] - before.price[s], 0) * 100) / 100);

/** The id for a prop the user adds: the first free one. */
export const newPropId = (props: DramaProp[]): string => {
  let n = props.length + 1;
  while (props.some((p) => p.id === `prop-${n}`)) n += 1;
  return `prop-${n}`;
};

/** The drama without a prop, in its shots too. */
export const withoutProp = (d: DramaScript, id: string): DramaScript => ({
  ...d,
  props: (d.props ?? []).filter((p) => p.id !== id),
  shots: d.shots.map((s) => (s.props?.includes(id) ? { ...s, props: s.props.filter((p) => p !== id) } : s)),
});

/** Shots to be filmed that are still pictures. */
export const stills = (v: DramaView): DramaItem[] => v.items.filter((i) => i.kind === "shot" && i.state !== "done" && i.state !== "old");
/** What is still to be paid for the video as it is now. */
export const leftUsd = (v: DramaView): number => cents(v.price.cast + v.price.pictures + v.price.shots);

/** The storyboard with `much` of it filmed. The user's own pictures and texts stay. */
export const asFilmed = (d: DramaScript, much: Much): DramaScript => ({
  ...d,
  shots: d.shots.map((s) => (s.see !== "film" && s.see !== "draw" ? s : { ...s, see: much === "all" || (much === "key" && s.key) ? "film" : "draw" })),
});
/** What choosing what one shot shows changes in it. */
export const seenAs = (see: Seen): Partial<DramaShot> => (see === "film" || see === "draw" ? { see, key: see === "film" } : { see });
export const speakerName = (d: DramaScript, s: DramaShot): string => (!s.speaker ? "Nobody speaks" : s.speaker === NARRATOR ? "Narrator" : d.characters.find((c) => c.id === s.speaker)?.name ?? s.speaker);

/** What Home was asked to plan, for the project it opens: its page starts at once. */
const asked = new Map<string, PlanRequest>();
export const planLater = (dir: string, request: PlanRequest) => void asked.set(dir, request);
export const takePlan = (dir: string): PlanRequest | null => {
  const r = asked.get(dir) ?? null;
  asked.delete(dir);
  return r;
};

/** About how long the user's own script plays: Chinese and Japanese about 4 characters a second
 *  with the actions between, English 2 words. Only to choose with; the shots decide. */
export const scriptSeconds = (text: string, language: Lang): number =>
  Math.round(language === "en" ? text.split(/\s+/).filter(Boolean).length / 2 : text.replace(/[\s\p{P}]/gu, "").length / 4);

/** About how long the run takes: a picture about 20 s, two at a time; a shot about 4 min with
 *  Kling, one at a time, and about 3 min with Seedance, two at a time. */
export const minutes = (v: DramaView, stage: DramaStage, count?: number): number => {
  const open = count ?? v.items.filter((i) => stageOf(i) === stage && i.state !== "done" && i.state !== "unclear").length;
  return Math.max(1, Math.round(stage !== "shots" ? (open * 20) / 120 : v.drama.model === "kling" ? open * 4 : Math.ceil(open / 2) * 3));
};
