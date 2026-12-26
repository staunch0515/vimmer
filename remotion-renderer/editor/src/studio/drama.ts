// The storyboard of a video (desktop/src-tauri/src/drama.rs): its data, the shell's commands, and
// the small decisions of its page (DramaPage.tsx). "Drama" in the names is from its first version,
// which knew filmed stories only.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { Lang, ProjectSummary } from "./types";

export type VideoModel = "kling" | "seedance";
/** What a shot shows: filmed by a video model, a drawn picture that moves slowly, the user's own
 *  picture or clip, words, or one of the animations. */
export type Seen = "film" | "draw" | "own" | "text" | "animate";
/** The same as the user chooses it: a presenter's shot is filmed too, by another model. */
export type Kind = Seen | "present";
/** Who says a line that no person in the video says. */
export const NARRATOR = "narrator";
export type DramaShot = {
  id: string;
  see: Seen;
  /** One person speaks to the viewer, in their free voice; kept while the shot is only drawn. */
  presenter?: boolean;
  /** Worth filming: what "Key shots" films. */
  key: boolean;
  /** The user's own picture or clip, a file of the project; "": none chosen. */
  own: string;
  /** It is a phone's screen, shown in a phone's frame. */
  phone: boolean;
  /** The second of the user's clip the shot starts at. */
  from?: number;
  /** The large words of a text shot, and up to five short lines under them. */
  big: string;
  points: string[];
  /** An animated shot's: which animation, the words and pictures in it, graduation caps. Kept when
   *  the shot becomes another kind. */
  animation?: string;
  texts?: string[];
  pics?: string[];
  caps?: boolean;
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
/** `image`: the user's own picture of it, a file of the project: then nothing is drawn. `phone`: that
 *  picture is a phone's screen. */
export type DramaProp = { id: string; name: string; about?: string; look: string; image?: string; phone?: boolean };
export type DramaCharacter = DramaProp & { voice: string };
export type Format = "portrait" | "landscape";
export type DramaScript = {
  schema: string;
  format: Format;
  /** The narrator's voice (Kokoro). */
  narrator: string;
  /** People sound the same in every filmed shot, as in the sample (Kling only). */
  same_voice?: boolean;
  /** The model that moves presenters. */
  avatar?: string;
  title: string;
  language: Lang;
  model: VideoModel;
  mood: string;
  characters: DramaCharacter[];
  props?: DramaProp[];
  places: { id: string; look: string }[];
  shots: DramaShot[];
  /** The user's own song; with its beats the cuts of animated shots fall on them. */
  music?: { file: string; bpm: number; offset_ms: number; seconds?: number };
};
/** `old`: made, but the script or a picture changed since. `sent`: being made at fal.ai.
 *  `unclear`: sending it broke off; it is never sent again by itself. */
export type ItemState = "none" | "done" | "sent" | "unclear" | "failed" | "refused" | "old";
export type DramaItem = { id: string; kind: "character" | "prop" | "picture" | "voice" | "say" | "shot"; of: string; state: ItemState; usd: number; file: string | null; why: string | null;
  /** What the AI's look at it found; `ok` null: it could not be looked at. */
  check?: { ok: boolean | null; why?: string } | null;
  /** The voices a shot is filmed with: ids of items, made with it when they are not there yet. */
  voices?: string[];
  /** The user's own picture: free, and never made again. */
  own?: boolean;
  /** The shots whose lines a recording of a studio voice has. */
  shots?: string[] };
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
  models: { id: VideoModel; label: string; usdPerSecond: number; voiceUsdPerSecond?: number | null; usd: number; speaks: boolean }[];
  /** The models for presenters. */
  avatars: { id: string; label: string; usdPerSecond: number }[];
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
  /** The series it is a video of. */
  series?: string | null;
  /** The names of what was in the box beside the text. */
  from?: string[];
  /** The user's own files given for it; `used`: how often. */
  files?: OwnFile[];
  advice?: Advice;
  /** The AI is looking the storyboard over just now. */
  advising?: boolean;
};
export type OwnFile = { id: string; file: string; name: string; kind: "image" | "video"; seconds: number | null; about: string | null; used: number };
/** What Vimmer would change. In `text`, "{shot-3}" stands for that shot's number. `usd`: what the
 *  change adds to (or takes off) what is still to pay; null when it is a wish for the AI (`words`). */
export type Tip = { id: string; text: string; shots: string[]; usd: number | null; words: string | null; ai: boolean };
/** `looked`: the AI has looked it over, and `good` is what it liked. */
export type Advice = { good: string; looked: boolean; tips: Tip[] };
/** Something in the box a video starts from. `learn`: a finished video whose build is learned. */
export type Material = { kind: "image" | "video" | "table" | "page"; source: string; name: string; learn: boolean };
/** What was found in a file or behind an address (drama_material.rs). */
export type Looked = { kind: Material["kind"] | "text"; source: string; name: string; seconds: number | null; thumb: string | null; note: string; text: string | null; tokens: number };
export type BoxItem = Omit<Looked, "text" | "kind"> & Material;
/** A finished video to learn from: its contact sheet and its shots in words. */
const LEARN_TOKENS = 3500;
export const boxTokens = (items: BoxItem[]): number => items.reduce((n, i) => n + (i.learn ? LEARN_TOKENS : i.tokens), 0);
/** The web addresses in a text, each once. */
export const addresses = (text: string): string[] => [...new Set((text.match(/https?:\/\/[^\s<>"'“”‘’（）()，。、；！？]+/g) ?? []).map((u) => u.replace(/[.,;:!?]+$/, "")))];
/** An address as people type it: with or without https://. null: it is none. */
export const asAddress = (typed: string): string | null => {
  const t = typed.trim();
  if (/^https?:\/\/[^\s/]+\S*$/.test(t)) return t;
  return /^[\w-]+(\.[\w-]+)+([/?#]\S*)?$/.test(t) ? `https://${t}` : null;
};
/** A tip with the numbers the user sees: "{shot-3}" is "shot 4", or "4" after "shots", "to"… */
export const tipText = (d: DramaScript, text: string): string =>
  text.replace(/\{([\w-]+)\}/g, (_, id: string, at: number) => {
    const n = String(d.shots.findIndex((s) => s.id === id) + 1 || "?");
    const before = text.slice(0, at);
    if (/\bshots?\s+$/i.test(before) || /\}\s*(,|and|or|to|-|–)\s*$/.test(before)) return n;
    return `${/(^|[.!?:]\s+)$/.test(before) ? "Shot" : "shot"} ${n}`;
  });
/** The two questions under a short text, as a wish for the AI. */
export const wishOf = (who: string, remember: string): string => [who.trim() && `It is for: ${who.trim()}`, remember.trim() && `What people should remember: ${remember.trim()}`].filter(Boolean).join("\n");
/** One of the user's own styles: how an earlier storyboard was mixed. */
export type OwnStyle = { id: string; name: string; shots: [Seen, number][]; seconds: number; format: Format; text: string };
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
  /** From the timeline: what changes on the cards, and what has no place on one. */
  says?: string[];
  stays?: string[];
};
export type DramaWriteArgs = { dir: string; material: string; follow: boolean; language: Lang; seconds: number; format: Format; wish: string; model: VideoModel; materials?: Material[]; style?: string; series?: string };
export type PlanRequest = Omit<DramaWriteArgs, "dir">;
/** People, props and places kept for the next videos (drama_series.rs). */
export type Series = { id: string; name: string; people: { id: string; name: string; face: string | null }[]; episodes: number; language: Lang; format: Format; model: VideoModel };
/** One of the versions of a storyboard, each a project; `what` is empty for the first one. */
export type Version = { dir: string; name: string; what: string; orientation: Format; durationMs: number };
export type VersionWish = { dir: string; what: string; format?: Format; language?: Lang; change?: string };
/** What a video for each row of a table would be. `uses`: the shots a column's words are in;
 *  `same`: the row this video is about. */
export type RowsPlan = { base: number; columns: { name: string; find: string; uses: string[] }[]; rows: { title: string; usd: number; why: string | null; same: boolean }[] };
/** The rows that are made when nothing else is chosen: all others that can be. */
export const rowsChosen = (p: RowsPlan): number[] => (p.columns.some((c) => c.uses.length) ? p.rows.flatMap((r, n) => (r.same || r.why ? [] : [n])) : []);
/** One after the other, each looked at before the next is paid for: the characters and props,
 *  the scenes' stills drawn from them, what the studio voices say, the shots filmed from the stills. */
export type DramaStage = "cast" | "pictures" | "voices" | "shots";
export type DramaRunArgs = { dir: string; stage: DramaStage; limitUsd: number; again?: string; only?: string[]; check?: boolean };
export type DramaFinished = { dir: string; ok: boolean; cancelled: boolean; problems: Record<string, string>; error: string | null; view: DramaView | null; keptEdits: boolean; built?: boolean; checked?: number; wrong?: number };

export const dramaApi = {
  keyState: (): Promise<boolean> => invoke("drama_key_state"),
  /** Saves the fal.ai key in the system keychain; blank removes it. */
  setKey: (key: string): Promise<boolean> => invoke("drama_set_key", { key }),
  /** Planning, with one look over the storyboard; `tokens`: what is in the box beside the text. */
  writeEstimate: (material: string, follow: boolean, tokens = 0): Promise<number> => invoke("drama_write_estimate", { material, follow, tokens }),
  /** What a file or a web address is; a page is read. Nothing goes to the AI. */
  look: (source: string): Promise<Looked> => invoke("drama_material_look", { source }),
  styles: (): Promise<OwnStyle[]> => invoke("drama_styles"),
  saveStyle: (dir: string, name: string): Promise<OwnStyle[]> => invoke("drama_style_save", { dir, name }),
  series: (): Promise<Series[]> => invoke("drama_series"),
  /** Keeps the storyboard's people, props and places in the series `id`, or in a new one. */
  keepSeries: (dir: string, id: string | null, name: string): Promise<Series[]> => invoke("drama_series_keep", { dir, id, name }),
  removeSeries: (id: string): Promise<Series[]> => invoke("drama_series_remove", { id }),
  versions: (dir: string): Promise<Version[]> => invoke("drama_versions", { dir }),
  /** Makes a version. With a language or a change the AI is asked: only after the user saw the price. */
  version: (args: VersionWish): Promise<ProjectSummary> => invoke("drama_version", { args }),
  rows: (dir: string, file: string, find?: string[]): Promise<RowsPlan> => invoke("drama_rows", { dir, file, find: find ?? null }),
  makeRows: (dir: string, file: string, find: string[], rows: number[]): Promise<{ row: number; dir?: string; name?: string; error?: string }[]> => invoke("drama_rows_make", { dir, file, find, rows }),
  removeStyle: (id: string): Promise<OwnStyle[]> => invoke("drama_style_remove", { id }),
  /** Has the AI look the storyboard over. The first look is part of planning's price. */
  advise: (dir: string): Promise<DramaView> => invoke("drama_advise", { dir }),
  /** Makes a tip's change, or puts the tip away. */
  tip: (dir: string, tip: string, drop: boolean): Promise<DramaView> => invoke("drama_tip", { dir, tip, drop }),
  /** The empty project a new one is written in. */
  create: (format: Format): Promise<ProjectSummary> => invoke("drama_new", { format }),
  /** Asks the AI for the script. Call only after the user saw the price. */
  write: (args: DramaWriteArgs): Promise<DramaView> => invoke("drama_write", { args }),
  view: (dir: string): Promise<DramaView | DramaEmpty> => invoke("drama_view", { dir }),
  save: (dir: string, drama: DramaScript): Promise<DramaView> => invoke("drama_save", { dir, drama }),
  /** What a change and one look cost, about. Nothing is sent. */
  aiEstimate: (chars: number): Promise<{ changeUsd: number; checkUsd: number; adviceUsd: number }> => invoke("drama_ai_estimate", { chars }),
  /** Asks the AI to change the drama; saves nothing. Call only after the user saw the price. */
  change: (dir: string, change: string): Promise<DramaChange> => invoke("drama_change", { dir, change }),
  /** What was changed on the timeline, for the cards; nothing is saved. */
  back: (dir: string): Promise<DramaChange> => invoke("drama_back", { dir }),
  /** Saves it: `drama` is what the user agreed to. */
  takeBack: (dir: string, drama: DramaScript): Promise<DramaView> => invoke("drama_back_take", { dir, drama }),
  undo: (dir: string): Promise<DramaView> => invoke("drama_undo", { dir }),
  /** Has the AI look at all that was made and not looked at. */
  check: (dir: string): Promise<void> => invoke("drama_check", { dir }),
  /** Has pictures or shots made. Call only after the user confirmed `limitUsd`. */
  run: (args: DramaRunArgs): Promise<void> => invoke("drama_run", { args }),
  cancel: (): Promise<boolean> => invoke("drama_cancel"),
  build: (dir: string): Promise<{ keptEdits: boolean }> => invoke("drama_build", { dir }),
  onEvents: async (on: { planning?: (dir: string, message: string) => void; progress: (dir: string) => void; finished: (f: DramaFinished) => void }): Promise<() => void> => {
    const off = await Promise.all([
      listen<{ dir: string; message: string }>("drama-planning", (e) => on.planning?.(e.payload.dir, e.payload.message)),
      listen<{ dir: string }>("drama-progress", (e) => on.progress(e.payload.dir)),
      listen<DramaFinished>("drama-finished", (e) => on.finished(e.payload)),
    ]);
    return () => off.forEach((u) => u());
  },
};

export const count = (n: number, what: string) => `${n} ${what}${n === 1 ? "" : "s"}`;
export const dollars = (usd: number): string => `$${usd.toFixed(2)}`;
export const itemOf = (v: DramaView, id: string): DramaItem | undefined => v.items.find((i) => i.id === id);

export const stageOf = (i: DramaItem): DramaStage => (i.kind === "shot" || i.kind === "voice" ? "shots" : i.kind === "say" ? "voices" : i.kind === "picture" ? "pictures" : "cast");
const STAGES: { stage: DramaStage; label: string }[] = [
  { stage: "cast", label: "Draw the people and props" },
  { stage: "pictures", label: "Draw the scenes" },
  { stage: "voices", label: "Record the voices" },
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

/** Everything the shots are filmed from is there; their voices are made with them. */
const drawn = (v: DramaView): boolean => v.items.every((x) => stageOf(x) === "shots" || x.state === "done");
const unclearVoice = (v: DramaView, i: DramaItem): boolean => !!i.voices?.some((id) => itemOf(v, id)?.state === "unclear");
/** What filming these shots costs, with the voices they still need. */
export const filmUsd = (v: DramaView, shots: DramaItem[]): number => {
  const voices = new Set(shots.flatMap((i) => i.voices ?? []));
  return cents([...shots, ...v.items.filter((i) => voices.has(i.id) && i.state !== "done" && i.state !== "sent")].reduce((n, i) => n + i.usd, 0));
};
/** What a copy in another shape costs in all: props, pictures and shots are made anew. */
export const remakeUsd = (v: DramaView): number => cents(v.items.filter((i) => i.kind !== "character" && i.kind !== "voice" && i.kind !== "say").reduce((n, i) => n + i.usd, 0));

/** Whether a shot not filmed yet can be filmed by itself (a trial before paying for them all):
 *  its people, props and scenes are all there. */
export const canFilmAlone = (v: DramaView, i: DramaItem): boolean =>
  i.kind === "shot" && i.state === "none" && drawn(v) && !unclearVoice(v, i);

/** The shots that can be chosen to be filmed now. */
export const choosable = (v: DramaView): DramaItem[] =>
  drawn(v) ? v.items.filter((i) => i.kind === "shot" && ["none", "old", "failed", "refused"].includes(i.state) && !unclearVoice(v, i)) : [];

/** Whole cents, rounded up: the confirmed price must hold what is sent. */
export const cents = (usd: number): number => Math.ceil(Math.round(usd * 1e6) / 1e4) / 100;

/** What may be spent beyond the price on drawing wrong pictures again: two more tries for one,
 *  half the price for many. Shots are never filmed again by themselves. */
export const spare = (stage: DramaStage, usd: number, single: boolean): number => (stage === "shots" || stage === "voices" ? 0 : cents(single ? usd * 2 : Math.max(usd / 2, Math.min(usd * 2, 0.16))));

/** What was made and not looked at yet. */
export const unchecked = (v: DramaView): DramaItem[] => v.items.filter((i) => i.kind !== "voice" && i.kind !== "say" && !i.own && i.state === "done" && (i.check?.ok ?? null) === null);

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
  Math.max(0, Math.round((["cast", "pictures", "voices", "shots"] as const).reduce((n, s) => n + after.price[s] - before.price[s], 0) * 100) / 100);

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
export const leftUsd = (v: DramaView): number => cents(v.price.cast + v.price.pictures + v.price.voices + v.price.shots);

/** The storyboard with `much` of it filmed. The user's own pictures and texts stay. */
export const asFilmed = (d: DramaScript, much: Much): DramaScript => ({
  ...d,
  shots: d.shots.map((s) => (s.see !== "film" && s.see !== "draw" ? s : { ...s, see: much === "all" || (much === "key" && s.key) ? "film" : "draw" })),
});
export const kindOf = (s: DramaShot): Kind => (s.see === "film" && s.presenter ? "present" : s.see);
/** What choosing what one shot shows changes in it. A presenter's still stays theirs. */
export const seenAs = (kind: Kind): Partial<DramaShot> =>
  kind === "present" ? { see: "film", key: true, presenter: true } : kind === "film" ? { see: kind, key: true, presenter: false } : kind === "draw" ? { see: kind, key: false } : { see: kind };
/** What choosing an animation changes: its words are taken over slot by slot, or come from what the
 *  shot says already. */
export const animatedAs = (s: DramaShot, id: string, slots: number, pictures: number): Partial<DramaShot> => {
  const had = s.texts?.some(Boolean) ? s.texts : [s.big || s.caption, ...s.points].filter(Boolean);
  return { see: "animate", animation: id, texts: Array.from({ length: slots }, (_, n) => had[n] ?? ""), pics: Array.from({ length: pictures }, (_, n) => s.pics?.[n] ?? "") };
};
/** Somebody to present a video that has nobody yet. */
export const newPerson = (people: DramaCharacter[], language: Lang): DramaCharacter => {
  let n = people.length + 1;
  while (people.some((p) => p.id === `person-${n}`)) n += 1;
  const voice = { zh: "zf_001", en: "af_heart", ja: "jf_alpha" }[language];
  return { id: `person-${n}`, name: people.length ? `Person ${n}` : "Presenter", look: "A friendly woman of 35 with shoulder-length dark hair, a plain blue blouse and an open, trustworthy face", voice };
};
/** The storyboard with this shot spoken to the viewer by one of its people: whoever speaks in it, or
 *  the first who presents, or the first there is. What the narrator said there they say now. */
export const presented = (d: DramaScript, id: string): DramaScript => {
  const shot = d.shots.find((s) => s.id === id)!;
  const known = (who: string | undefined) => d.characters.find((c) => c.id === who);
  const who = known(shot.speaker) ?? known(d.shots.find((s) => s.presenter)?.speaker) ?? d.characters[0] ?? newPerson([], d.language);
  // A picture without them becomes what is behind them.
  const front = `${who.id} stands in front and looks at the viewer, friendly, waist-up`;
  return {
    ...d,
    characters: known(who.id) ? d.characters : [...d.characters, who],
    shots: d.shots.map((s) => (s.id === id ? { ...s, ...seenAs("present"), speaker: who.id, characters: [who.id], picture: s.characters.includes(who.id) && s.picture ? s.picture : front + (s.picture ? `. Behind, a little blurred: ${s.picture}`.slice(0, 900) : "") } : s)),
  };
};
// ---- What is under Assets, on the storyboard ----

/** Drawn, filmed or recorded by Vimmer, not brought by the user. */
export const madeByVimmer = (path: string): boolean => path.startsWith("assets/drama/");
const shotList = (n: number[]): string => `shot${n.length === 1 ? "" : "s"} ${n.join(", ")}`;
/** Where the storyboard uses a file: "Maya", "Prop “Phone”", "Shot 4", "Over shots 2, 5". */
export const usesOf = (d: DramaScript, items: DramaItem[], path: string): string[] => {
  const shots = (f: (s: DramaShot) => boolean) => d.shots.flatMap((s, n) => (f(s) ? [n + 1] : []));
  const seen = shots((s) => (s.see === "own" && s.own === path) || (s.see === "animate" && !!s.pics?.includes(path)));
  const over = shots((s) => (s.see === "film" || s.see === "draw") && !!s.screens?.some((x) => x.file === path));
  const made = items.filter((i) => i.file === path && !i.own);
  const madeFor = shots((s) => made.some((i) => (i.kind === "picture" || i.kind === "shot") && i.of === s.id));
  return [
    ...d.characters.filter((c) => c.image === path || made.some((i) => i.kind === "character" && i.of === c.id)).map((c) => c.name),
    ...(d.props ?? []).filter((x) => x.image === path || made.some((i) => i.kind === "prop" && i.of === x.id)).map((x) => `Prop “${x.name || "no name"}”`),
    ...(seen.length ? [shotList(seen).replace("s", "S")] : []),
    ...(madeFor.length ? [shotList(madeFor).replace("s", "S")] : []),
    ...(over.length ? [`Over ${shotList(over)}`] : []),
    ...(d.music?.file === path ? ["Music"] : []),
  ];
};
/** The prop that already looks like this picture. */
export const propOf = (d: DramaScript, path: string): DramaProp | undefined => (d.props ?? []).find((x) => x.image === path);
/** How many props show a picture that another prop shows already. */
export const doubled = (d: DramaScript): number => {
  const images = (d.props ?? []).flatMap((x) => (x.image ? [x.image] : []));
  return images.length - new Set(images).size;
};
/** One prop for each picture: the one that is in the most shots stays, and takes the others' shots. */
export const merged = (d: DramaScript): DramaScript => {
  const props = d.props ?? [];
  const to = new Map<string, string>();
  for (const x of props) {
    const same = x.image ? props.filter((y) => y.image === x.image) : [x];
    to.set(x.id, same.reduce((a, b) => (shotsWith(d, b.id).length > shotsWith(d, a.id).length ? b : a)).id);
  }
  return {
    ...d,
    props: props.filter((x) => to.get(x.id) === x.id),
    shots: d.shots.map((s) => (s.props?.some((x) => to.has(x) && to.get(x) !== x) ? { ...s, props: [...new Set(s.props.map((x) => to.get(x) ?? x))] } : s)),
  };
};
/** "red-mall_app 2.png" as a prop's name. */
export const nameOfFile = (path: string): string => (path.split(/[\\/]/).pop() ?? "").replace(/\.[^.]+$/, "").replace(/[-_]+/g, " ").trim().slice(0, 40);
/** The numbers of the shots a prop is in. */
export const shotsWith = (d: DramaScript, prop: string): number[] => d.shots.flatMap((s, n) => ((s.see === "film" || s.see === "draw") && s.props?.includes(prop) ? [n + 1] : []));
export const speakerName = (d: DramaScript, s: DramaShot): string => (!s.speaker ? "Nobody speaks" : s.speaker === NARRATOR ? "Narrator" : d.characters.find((c) => c.id === s.speaker)?.name ?? s.speaker);

/** What Home was asked to plan, for the project it opens: its page starts at once. */
const asked = new Map<string, PlanRequest>();
export const planLater = (dir: string, request: PlanRequest) => void asked.set(dir, request);
export const takePlan = (dir: string): PlanRequest | null => {
  const r = asked.get(dir) ?? null;
  asked.delete(dir);
  return r;
};

/** Storyboards just written, still to be looked over (part of planning's price). The project takes
 *  its title as its folder's name first: the look starts on the page that shows it then. */
const unseen = new Set<string>();
export const adviseLater = (dir: string) => void unseen.add(dir);
export const takeAdvise = (dir: string): boolean => unseen.delete(dir);

const HEADING = /^[\s*#>【\[]*(scene|shot|int\.|ext\.|场景|镜头|シーン|第\s*[一二三四五六七八九十百\d]{1,4}\s*[场幕集個场])/i;
const LINE_OF = /^[\s*#>\-\d.、]*([^：:“”"「」]{1,60})[：:]\s*(.*)$/;
/** The even beat that the beats found in a song lie on: its exact tempo and first downbeat. What is
 * found is rounded a little, and over a whole song that would be a beat off at its end. */
export function evenBeat(b: { bpm: number; beats_ms: number[]; downbeat: number }): { bpm: number; offset_ms: number } {
  const ms = b.beats_ms.slice(b.downbeat);
  let step = 60000 / b.bpm, first = ms[0] ?? 0;
  for (let round = 0; round < 3; round++) {
    const on = ms.map((t) => [Math.round((t - first) / step), t] as const).filter(([k, t]) => Math.abs(t - first - k * step) < step * 0.12);
    const n = on.length, k0 = on.reduce((a, [k]) => a + k, 0) / n, t0 = on.reduce((a, [, t]) => a + t, 0) / n;
    const spread = on.reduce((a, [k]) => a + (k - k0) ** 2, 0);
    if (n < 8 || !spread) break;
    step = on.reduce((a, [k, t]) => a + (k - k0) * (t - t0), 0) / spread;
    first = t0 - k0 * step;
  }
  return { bpm: 60000 / step, offset_ms: Math.max(0, Math.round(first)) };
}

/** Whether a text is a finished script and not material: people (or a narrator) speak in it several
 *  times as "Name: words", or it has scenes in which somebody speaks. Rows such as "Date: Friday"
 *  each have another name, and questions with answers are no script. */
export const isScript = (text: string): boolean => {
  const rows = text.split("\n").map((r) => r.trim()).filter(Boolean);
  const quoted = (r: string | undefined) => !!r && /^["“「]/.test(r);
  const names = new Map<string, number>();
  let spoken = 0;
  rows.forEach((row, n) => {
    if (quoted(row)) return void (spoken += 1);
    const m = LINE_OF.exec(row);
    if (!m || (!m[2] && !quoted(rows[n + 1]))) return;
    const name = m[1].replace(/[（(【\[].*?[)）】\]]/g, "").trim().toLowerCase();
    if (!name || name.length > 24 || /^(q|a|问|答|問|visual|画面|format|tone|style|https?)$/.test(name)) return;
    names.set(name, (names.get(name) ?? 0) + 1);
    if (quoted(m[2])) spoken += 1;
  });
  const again = [...names.values()].filter((n) => n > 1).reduce((a, b) => a + b, 0);
  const scenes = rows.filter((r) => HEADING.test(r)).length;
  return again >= 3 || (scenes >= 1 && again >= 2) || (scenes >= 2 && again + spoken >= 2);
};
/** The shape a text asks for; null when it names none, or both. */
export const shapeIn = (text: string): Format | null => {
  // A ratio says it best; "a vertical video" can also be what is seen in a scene.
  const only = (wide: boolean, tall: boolean): Format | null => (wide === tall ? null : wide ? "landscape" : "portrait");
  const wide = /(?<!\d)16\s*[:：]\s*9(?!\d)/.test(text);
  const tall = /(?<!\d)9\s*[:：]\s*16(?!\d)/.test(text);
  return wide || tall ? only(wide, tall) : only(/横屏|横版/.test(text), /竖屏|竖版|縦型/.test(text));
};
/** The length a script gives itself ("about 90 seconds"), or null. */
export const secondsIn = (text: string): number | null => Number(/(?<!\d)(\d{2,3})\s*(?:seconds|秒)/i.exec(text)?.[1] ?? 0) || null;

/** About how long the user's own script plays: Chinese and Japanese about 4 characters a second
 *  with the actions between, English 2 words. Only to choose with; the shots decide. */
export const scriptSeconds = (text: string, language: Lang): number =>
  Math.round(language === "en" ? text.split(/\s+/).filter(Boolean).length / 2 : text.replace(/[\s\p{P}]/gu, "").length / 4);

/** About how long the run takes: a picture about 20 s, two at a time; a shot about 4 min with
 *  Kling and 3 with Seedance. Four are sent at once; a new fal.ai account makes two at a time. */
export const minutes = (v: DramaView, stage: DramaStage, count?: number): number => {
  const open = count ?? v.items.filter((i) => i.kind !== "voice" && stageOf(i) === stage && i.state !== "done" && i.state !== "unclear").length;
  return Math.max(1, Math.round(stage === "voices" ? open / 4 : stage !== "shots" ? (open * 20) / 120 : Math.ceil(open / 2) * (v.drama.model === "kling" ? 4 : 3)));
};
