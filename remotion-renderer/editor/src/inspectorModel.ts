// The scene inspector's pure parts (P2 batch C): the voice source and the section summaries.
// Pure (type imports only), unit-tested in test/editor-inspector.test.ts.
//
// ---- One voice per scene ------------------------------------------------------------------------
// 声音来源: what the scene inspector's 声音 section shows as ONE choice —
// 合成旁白 / 录音 / 音频文件 / 无 — mapped onto the SAME model fields as before (no model change).
//
// The fields, and what the render does with them (vimmer-scheduler narrate.rs):
//   scene.audio      a file played in this scene (本幕音频). When set it is the scene's voice: the
//                    render synthesizes no narration for the scene ("audio.narration_ignored").
//   scene.narration  TTS at render time (voice, optional spoken line `text`), used when there is
//                    no `audio`.
// A recording (录音) is a scene audio whose file lies under `assets/recordings/` (where
// save_recording stores takes). So the source is read as:
//   audio set, file under assets/recordings/  → 录音
//   audio set, any other file (or none typed) → 音频文件
//   no audio, narration set                   → 合成旁白
//   neither                                   → 无
//
// Choosing a source writes:
//   合成旁白  audio → null;  narration → kept, else the one remembered, else { voice: null }
//   录音      narration → null; audio → the recording remembered; with none yet NOTHING is written
//            (the recorder shows; keeping a take writes audio = the take and narration = null)
//   音频文件  narration → null; audio → the file remembered; with none yet NOTHING is written (the
//            file field shows; the first path typed or chosen writes audio and narration = null)
//   无        audio → null, narration → null
// What a choice clears is remembered for this editing session (`VoiceMemo`, per scene id), so
// switching back restores the voice, spoken line, file and offset; undo restores it too. A
// recording file is never deleted: it is only detached from the scene and stays in the project
// (asset panel), where it can be chosen again.

import type { AudioMapping, DurationMode, Narration, Scene } from "../../src/types/timeline";

export type VoiceSource = "tts" | "recording" | "file" | "none";

export const VOICE_SOURCES: VoiceSource[] = ["tts", "recording", "file", "none"];

export const VOICE_SOURCE_LABEL: Record<VoiceSource, string> = {
  tts: "Synthesized narration",
  recording: "Recording",
  file: "Audio file",
  none: "None",
};

/** Where save_recording puts takes (desktop recording.rs `RECORDINGS_DIR`). */
export const RECORDINGS_DIR = "assets/recordings/";

/** A path (as the timeline names it, or a project file's current path) inside the recordings folder. */
export const isRecordingPath = (path: string): boolean => {
  const p = path.trim().replace(/\\/g, "/").replace(/^(\.\/)+/, "").replace(/^\/+/, "");
  return p.startsWith(RECORDINGS_DIR);
};

/**
 * The scene's voice. `pathOf` turns a project file id (`asset:<id>`) into its current path
 * (studio/session.ts `refPath`); a plain path is itself.
 */
export const voiceSourceOf = (
  scene: Pick<Scene, "audio" | "narration">,
  pathOf: (ref: string) => string = (r) => r,
): VoiceSource => {
  if (scene.audio) return isRecordingPath(pathOf(scene.audio.source)) ? "recording" : "file";
  if (scene.narration) return "tts";
  return "none";
};

/** What a choice cleared, to restore when switching back (per scene, this session only). */
export type VoiceMemo = { narration?: Narration; recording?: AudioMapping; file?: AudioMapping };

export type VoiceChoice = {
  /** The fields to set (`null` clears); empty when nothing is written yet. */
  patch: Partial<Pick<Scene, "audio" | "narration">>;
  memo: VoiceMemo;
  /** The choice has nothing to write yet (no recording / file): its controls show, the data is unchanged. */
  pending: boolean;
};

/** Remembers what the scene has now, by kind. */
const remember = (scene: Pick<Scene, "audio" | "narration">, memo: VoiceMemo, pathOf: (r: string) => string): VoiceMemo => {
  const next = { ...memo };
  if (scene.narration) next.narration = scene.narration;
  if (scene.audio) {
    if (isRecordingPath(pathOf(scene.audio.source))) next.recording = scene.audio;
    else if (scene.audio.source.trim()) next.file = scene.audio;
  }
  return next;
};

export const chooseVoiceSource = (
  scene: Pick<Scene, "audio" | "narration">,
  choice: VoiceSource,
  memo: VoiceMemo = {},
  pathOf: (ref: string) => string = (r) => r,
): VoiceChoice => {
  if (voiceSourceOf(scene, pathOf) === choice) return { patch: {}, memo, pending: false };
  const kept = remember(scene, memo, pathOf);
  switch (choice) {
    case "tts":
      return { patch: { audio: null, narration: scene.narration ?? kept.narration ?? { voice: null } }, memo: kept, pending: false };
    case "recording":
    case "file": {
      const audio = choice === "recording" ? kept.recording : kept.file;
      if (!audio) return { patch: {}, memo: kept, pending: true };
      return { patch: { narration: null, audio }, memo: kept, pending: false };
    }
    case "none":
      return { patch: { audio: null, narration: null }, memo: kept, pending: false };
  }
};

/** The patch of a new file or take for the scene's voice: the file plays, narration is cleared. */
export const withVoiceFile = (source: string, offsetMs = 0): Pick<Scene, "audio" | "narration"> => ({
  audio: { source, offset_ms: Math.max(0, Math.round(offsetMs)) },
  narration: null,
});

// ---- Section summaries ----------------------------------------------------------------------------
// The one-line summary on a collapsed section header ("视频 · IMG_3103.mp4 · 循环", "旁白 · Kokoro
// zf_001", "随旁白 · 最短 1.0 秒").

export type SectionId = "picture" | "text" | "voice" | "timing" | "layers" | "avatar";

export const SECTION_TITLE: Record<SectionId, string> = {
  picture: "Picture",
  text: "Text",
  voice: "Audio",
  timing: "Timing",
  layers: "Layers",
  avatar: "Narrator avatar",
};

/** Open unless the user closed it (remembered per section on this machine). */
export const SECTION_DEFAULT_OPEN: Record<SectionId, boolean> = {
  picture: true,
  text: true,
  voice: true,
  timing: true,
  layers: false,
  avatar: false,
};

const baseName = (ref: string): string => ref.split(/[\\/]/).pop() || ref;

const sec = (ms: number): string => (ms / 1000).toFixed(1);

const FIT_TIME: Record<string, string> = { freeze: "Freeze", loop: "Loop", stretch: "Stretch" };
const MOTION: Record<string, string> = { zoom_in: "Zoom in", zoom_out: "Zoom out", pan_left: "Pan left", pan_right: "Pan right" };
const MODE: Record<DurationMode | "auto", string> = { auto: "Auto", speech: "Follows narration", clip: "Follows media", fixed: "Fixed" };

export type SummaryContext = {
  /** A media reference's display name (a project file named by id shows its file name). */
  nameOf?: (ref: string) => string;
  /** A media reference's current path (to tell a recording by its folder). */
  pathOf?: (ref: string) => string;
  /** The engine the render uses for a scene without its own voice. */
  engine?: "kokoro" | "say" | "azure";
  /** The length the render plays (resolved), when known. */
  shownMs?: number;
  /** The template's label. */
  templateLabel?: string;
  /** The timeline has a narrator avatar (brand.avatar). */
  avatarDefault?: boolean;
};

const join = (parts: (string | null | undefined | false)[]): string => parts.filter(Boolean).join(" · ");

export const pictureSummary = (s: Scene, c: SummaryContext = {}): string => {
  const name = c.nameOf ?? baseName;
  const moves = s.keyframes?.length ? `${s.keyframes.length} keyframes` : MOTION[s.motion] ?? null;
  if (s.video) return join(["Video", name(s.video.src) || "No file chosen", FIT_TIME[s.video.fit_time ?? "freeze"], moves]);
  if (s.image) return join(["Image", name(s.image), moves]);
  return join([s.template ? "Template picture" : "Solid background", moves]);
};

export const textSummary = (s: Scene, c: SummaryContext = {}): string => {
  const line = (s.text ?? "").replace(/\s+/g, " ").trim();
  const snippet = line ? `“${[...line].length > 14 ? [...line].slice(0, 14).join("") + "…" : line}”` : null;
  const highlights = s.highlights?.length ? `${s.highlights.length} highlights` : null;
  if (s.template) return join([`Template ${c.templateLabel ?? s.template.name}`, snippet, highlights]);
  return snippet ? join([snippet, highlights]) : "No text";
};

const looksKokoro = (voice: string) => /^[a-z]{2}_[a-z0-9]+$/i.test(voice);

export const voiceSummary = (s: Scene, c: SummaryContext = {}): string => {
  const name = c.nameOf ?? baseName;
  const source = voiceSourceOf(s, c.pathOf);
  let main: string | null;
  switch (source) {
    case "tts": {
      const voice = s.narration?.voice ?? null;
      const engine = voice
        ? /Neural(:|$)/.test(voice) ? "Azure" : looksKokoro(voice) ? "Kokoro" : "say"
        : c.engine === "say" ? "say" : c.engine === "azure" ? "Azure" : "Kokoro";
      main = join([`Narration · ${engine} ${voice ?? "default voice"}`, s.narration?.text?.trim() ? "script" : null]);
      break;
    }
    case "recording":
      main = `Recording · ${name(s.audio!.source)}`;
      break;
    case "file":
      main = join([`Audio · ${s.audio!.source.trim() ? name(s.audio!.source) : "No file chosen"}`, s.audio!.offset_ms ? `offset ${sec(s.audio!.offset_ms)} s` : null]);
      break;
    case "none":
      main = null;
  }
  const clip = s.video?.volume ? `Video audio ${Math.round(s.video.volume * 100)}%` : null;
  const sfx = s.sfx?.length ? `${s.sfx.length} sound effects` : null;
  return join([main, clip, sfx]) || "No audio";
};

export const timingSummary = (s: Scene, c: SummaryContext = {}): string => {
  const mode = s.duration_mode ?? "auto";
  const flexible = mode === "speech" || mode === "clip";
  const own = flexible ? `${MODE[mode]} · min ${sec(s.duration_ms)} s` : `${MODE[mode]} · ${sec(s.duration_ms)} s`;
  const shown = c.shownMs !== undefined && Math.abs(c.shownMs - s.duration_ms) >= 50 ? `final ${sec(c.shownMs)} s` : null;
  return join([own, shown]);
};

export const layersSummary = (s: Scene): string => (s.layers?.length ? `${s.layers.length} layers` : "No layers");

export const avatarSummary = (s: Scene, c: SummaryContext = {}): string => {
  const a = s.avatar;
  if (a?.enabled === false) return "Hidden in this scene";
  const own = join([a?.photo ? "Custom photo" : null, a?.corner ? `position ${a.corner.replace("_", " ")}` : null]);
  if (own) return own;
  if (a?.enabled) return "Shown in this scene";
  return c.avatarDefault ? "Follows whole video" : "Not set";
};

export const sectionSummary = (id: SectionId, s: Scene, c: SummaryContext = {}): string => {
  switch (id) {
    case "picture":
      return pictureSummary(s, c);
    case "text":
      return textSummary(s, c);
    case "voice":
      return voiceSummary(s, c);
    case "timing":
      return timingSummary(s, c);
    case "layers":
      return layersSummary(s);
    case "avatar":
      return avatarSummary(s, c);
  }
};
