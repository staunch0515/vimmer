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
  tts: "合成旁白",
  recording: "录音",
  file: "音频文件",
  none: "无",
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
  picture: "画面",
  text: "文字",
  voice: "声音",
  timing: "时长与编排",
  layers: "图层",
  avatar: "数字人",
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

const FIT_TIME: Record<string, string> = { freeze: "定格", loop: "循环", stretch: "拉伸" };
const MOTION: Record<string, string> = { zoom_in: "推近", zoom_out: "拉远", pan_left: "左移", pan_right: "右移" };
const MODE: Record<DurationMode | "auto", string> = { auto: "自动", speech: "随旁白", clip: "随素材", fixed: "固定" };

export type SummaryContext = {
  /** A media reference's display name (a project file named by id shows its file name). */
  nameOf?: (ref: string) => string;
  /** A media reference's current path (to tell a recording by its folder). */
  pathOf?: (ref: string) => string;
  /** The engine the render uses for a scene without its own voice. */
  engine?: "kokoro" | "say";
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
  const moves = s.keyframes?.length ? `${s.keyframes.length} 个关键帧` : MOTION[s.motion] ?? null;
  if (s.video) return join(["视频", name(s.video.src) || "未选文件", FIT_TIME[s.video.fit_time ?? "freeze"], moves]);
  if (s.image) return join(["图片", name(s.image), moves]);
  return join([s.template ? "模板画面" : "纯色背景", moves]);
};

export const textSummary = (s: Scene, c: SummaryContext = {}): string => {
  const line = (s.text ?? "").replace(/\s+/g, " ").trim();
  const snippet = line ? `“${[...line].length > 14 ? [...line].slice(0, 14).join("") + "…" : line}”` : null;
  const highlights = s.highlights?.length ? `${s.highlights.length} 处高亮` : null;
  if (s.template) return join([`模板 ${c.templateLabel ?? s.template.name}`, snippet, highlights]);
  return snippet ? join([snippet, highlights]) : "无文字";
};

const looksKokoro = (voice: string) => /^[a-z]{2}_[a-z0-9]+$/i.test(voice);

export const voiceSummary = (s: Scene, c: SummaryContext = {}): string => {
  const name = c.nameOf ?? baseName;
  const source = voiceSourceOf(s, c.pathOf);
  let main: string | null;
  switch (source) {
    case "tts": {
      const voice = s.narration?.voice ?? null;
      const engine = voice ? (looksKokoro(voice) ? "Kokoro" : "say") : c.engine === "say" ? "say" : "Kokoro";
      main = join([`旁白 · ${engine} ${voice ?? "默认音色"}`, s.narration?.text?.trim() ? "台词" : null]);
      break;
    }
    case "recording":
      main = `录音 · ${name(s.audio!.source)}`;
      break;
    case "file":
      main = join([`音频 · ${s.audio!.source.trim() ? name(s.audio!.source) : "未选文件"}`, s.audio!.offset_ms ? `偏移 ${sec(s.audio!.offset_ms)} 秒` : null]);
      break;
    case "none":
      main = null;
  }
  const clip = s.video?.volume ? `视频原声 ${Math.round(s.video.volume * 100)}%` : null;
  const sfx = s.sfx?.length ? `${s.sfx.length} 个音效` : null;
  return join([main, clip, sfx]) || "无声音";
};

export const timingSummary = (s: Scene, c: SummaryContext = {}): string => {
  const mode = s.duration_mode ?? "auto";
  const flexible = mode === "speech" || mode === "clip";
  const own = flexible ? `${MODE[mode]} · 最短 ${sec(s.duration_ms)} 秒` : `${MODE[mode]} · ${sec(s.duration_ms)} 秒`;
  const shown = c.shownMs !== undefined && Math.abs(c.shownMs - s.duration_ms) >= 50 ? `成片 ${sec(c.shownMs)} 秒` : null;
  return join([own, shown]);
};

export const layersSummary = (s: Scene): string => (s.layers?.length ? `${s.layers.length} 个图层` : "无图层");

export const avatarSummary = (s: Scene, c: SummaryContext = {}): string => {
  const a = s.avatar;
  if (a?.enabled === false) return "本幕不显示";
  const own = join([a?.photo ? "换照片" : null, a?.corner ? `位置 ${a.corner.replace("_", " ")}` : null]);
  if (own) return own;
  if (a?.enabled) return "本幕显示";
  return c.avatarDefault ? "跟随全片" : "未设置";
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
