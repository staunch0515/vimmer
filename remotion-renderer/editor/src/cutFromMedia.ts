// "按素材出片" (P3-3) in the editor: which files a cut may use, what the confirmation says, how
// the proposal is shown, and how it is applied (one undo step). Pure functions, tested in
// test/editor-cut-from-media.test.ts. The desktop side is desktop/src-tauri/src/cut_media.rs
// (`vimmer_storyboard::cut`), which checks the model's answer and builds the timeline.
import type { Scene, VideoTimeline } from "../../src/types/timeline";
import type { EndpointReport } from "./endpoint";
import { destinationText, formatUsd, understandingStateOf } from "./studio/assetInsight";
import type { AssetInfo } from "./studio/types";
import { MAX_DURATION_S } from "./limits";

export const CUT_MODELS = [
  { id: "claude-opus-5-5", label: "Claude Opus 5.5" },
  { id: "claude-sonnet-5-5", label: "Claude Sonnet 5.5" },
  { id: "claude-haiku-5-5", label: "Claude Haiku 5.5" },
] as const;
export type CutModel = (typeof CUT_MODELS)[number]["id"];

/** `cut_from_media_*`'s arguments (`CutArgs` in cut_media.rs). */
export type CutArgs = {
  intent: string;
  /** null: every analyzed video and picture. */
  ids: string[] | null;
  targetSeconds: number | null;
  orientation: "landscape" | "portrait" | null;
  model: CutModel;
};

export type CutEstimate = {
  model: string;
  files: number;
  unanalyzed: number;
  skipped: { id: string; reason: string }[];
  catalogChars: number;
  shortened: number;
  inputTokens: number;
  outputTokens: number;
  typicalUsd: number;
  worstUsd: number;
  problem: string | null;
  /** Always false: only text is sent. */
  sendsImages: boolean;
  endpoint?: EndpointReport;
};

export type PlannedScene = {
  sceneId: string;
  assetId: string;
  name: string;
  kind: "video" | "image";
  startMs: number;
  endMs: number;
  lengthMs: number;
  text: string | null;
  narration: string | null;
  sound: "speech" | "ambient" | "muted" | "none";
  speech: string | null;
  reason: string;
  analyzed: boolean;
};

/** `vimmer generate-from-media --json`'s proposal (`CutProposal` + `ok`, `retries`). */
export type CutProposal = {
  ok: true;
  status: "ok" | "no_match";
  explanation: string;
  title: string;
  timeline: VideoTimeline | null;
  scenes: PlannedScene[];
  totalMs: number;
  targetMs: number | null;
  toleranceMs: number | null;
  orientation: "landscape" | "portrait";
  files: number;
  unanalyzed: number;
  skipped: { id: string; reason: string }[];
  warnings: string[];
  usage: { cost_usd: number; input_tokens: number; output_tokens: number; cache_read_input_tokens: number; cache_creation_input_tokens: number };
  retries: number;
};

export type CutFailure = { ok: false; error: { kind: string; message: string }; usage?: { cost_usd: number } | null };
export type CutResult = CutProposal | CutFailure;

export type CutProgress = { job: string; stage: "asking" | "checking" | "repairing"; attempt: number; message: string };

// ---- Which files ---------------------------------------------------------------------------

/** A file a cut can use: a video or a picture with an id (audio, icons and fonts are not pictures). */
export const usableForCut = (a: AssetInfo): boolean => !!a.id && (a.kind === "video" || a.kind === "image");

/** True when the model has a current description of the file. */
export const analyzed = (a: AssetInfo): boolean => understandingStateOf(a) === "done";

/**
 * The files ticked when the dialog opens: the ones asked for (usable ones only), else every
 * analyzed usable file.
 */
export const initialPicks = (assets: AssetInfo[], ids: string[] | null): string[] => {
  const usable = assets.filter(usableForCut);
  if (ids && ids.length) return usable.filter((a) => ids.includes(a.id!)).map((a) => a.id!);
  return usable.filter(analyzed).map((a) => a.id!);
};

/** The ids to send: null ("all analyzed") when exactly the analyzed files are ticked, else the list. */
export const idsToSend = (assets: AssetInfo[], picked: string[]): string[] | null => {
  const all = initialPicks(assets, null);
  const same = all.length === picked.length && all.every((id) => picked.includes(id));
  return same && all.length > 0 ? null : picked;
};

/** How many ticked files have no description. */
export const unanalyzedPicked = (assets: AssetInfo[], picked: string[]): number =>
  assets.filter((a) => a.id && picked.includes(a.id) && !analyzed(a)).length;

/** A target length typed in the box: null when blank, NaN when not a whole number in 3..200. */
export const parseSeconds = (text: string): number | null => {
  const t = text.trim();
  if (!t) return null;
  const n = Number(t);
  return Number.isInteger(n) && n >= 3 && n <= MAX_DURATION_S ? n : Number.NaN;
};

// ---- The confirmation ------------------------------------------------------------------------

/** The plain statement above the confirm button: how many files, how many un-analyzed, what is sent, where, the cost. */
export const confirmStatement = (e: CutEstimate): string => {
  const model = CUT_MODELS.find((m) => m.id === e.model)?.label ?? e.model;
  const cost = e.worstUsd > e.typicalUsd * 1.05 ? `${formatUsd(e.typicalUsd)}（需要修正时最多 ${formatUsd(e.worstUsd)}）` : formatUsd(e.typicalUsd);
  return (
    `将把 ${e.files} 个文件的文件名、时长、尺寸、已保存的文字描述和本机转写发送到 ${destinationText(e.endpoint)}（${model}），预计费用 ${cost}。` +
    "只发送文字，不发送任何画面或图片，也不发送文件路径和工程名。"
  );
};

/** The line about files without a description, or null. */
export const unanalyzedNote = (n: number): string | null =>
  n > 0 ? `其中 ${n} 个文件还没分析：模型只知道它们的文件名、时长和转写，选材可能不准。先分析素材效果更好。` : null;

// ---- The proposal ----------------------------------------------------------------------------

export const secs = (ms: number): string => `${(ms / 1000).toFixed(1)} 秒`;

const SOUND: Record<PlannedScene["sound"], string> = {
  speech: "保留原声（有人说话）",
  ambient: "环境声",
  muted: "静音，配旁白",
  none: "无声",
};

/** One line per scene for the proposal list. */
export type SceneRow = {
  index: number;
  sceneId: string;
  assetId: string;
  name: string;
  kind: "video" | "image";
  /** The piece of the file: "2.0–6.0 秒", or "显示 2.5 秒" for a picture. */
  piece: string;
  length: string;
  sound: string;
  text: string | null;
  narration: string | null;
  speech: string | null;
  reason: string;
  analyzed: boolean;
  /** Where the thumbnail shows the file (ms of the file). */
  thumbAtMs: number;
};

export const sceneRows = (p: CutProposal): SceneRow[] =>
  p.scenes.map((s, i) => ({
    index: i + 1,
    sceneId: s.sceneId,
    assetId: s.assetId,
    name: s.name,
    kind: s.kind,
    piece: s.kind === "image" ? `显示 ${secs(s.endMs)}` : `${(s.startMs / 1000).toFixed(1)}–${(s.endMs / 1000).toFixed(1)} 秒`,
    length: secs(s.lengthMs),
    sound: SOUND[s.sound],
    text: s.text,
    narration: s.narration,
    speech: s.speech,
    reason: s.reason,
    analyzed: s.analyzed,
    thumbAtMs: s.kind === "video" ? Math.min(s.endMs - 1, s.startMs + 100) : 0,
  }));

/** "共 28.2 秒（目标 30 秒 ±4.5 秒）". */
export const totalLine = (p: CutProposal): string => {
  const total = `共 ${p.scenes.length} 幕，${secs(p.totalMs)}`;
  if (p.targetMs == null) return total;
  const tol = p.toleranceMs ? ` ±${(p.toleranceMs / 1000).toFixed(1)} 秒` : "";
  return `${total}（目标 ${(p.targetMs / 1000).toFixed(0)} 秒${tol}）`;
};

// ---- Applying ---------------------------------------------------------------------------------

export type ApplyMode = "replace" | "append";

/** A scene id not in `taken` (`cut-01`, `cut-02`, …). */
const freshId = (taken: Set<string>, n: number): string => {
  for (let k = n; ; k += 1) {
    const id = `cut-${String(k).padStart(2, "0")}`;
    if (!taken.has(id)) return id;
  }
};

/**
 * The document after applying the cut (one commit). `replace`: the cut's scenes and frame
 * replace the current scenes; subtitles (they belonged to the old scenes) and the voice-over
 * track (timed against them) are cleared; brand, music, look, avatar and settings stay.
 * `append`: the scenes go after the current ones with fresh ids; the frame stays.
 */
export const applyCut = (current: VideoTimeline, p: CutProposal, mode: ApplyMode): { timeline: VideoTimeline; first: number; count: number; notes: string[] } => {
  const cut = p.timeline;
  if (!cut || p.status !== "ok") return { timeline: current, first: 0, count: 0, notes: [] };
  const notes: string[] = [];
  if (mode === "replace") {
    const next: VideoTimeline = { ...current, resolution: cut.resolution, scenes: cut.scenes as Scene[], subtitles: [] };
    if (current.voiceover?.length) {
      delete (next as { voiceover?: unknown }).voiceover;
      notes.push("旁白音轨属于原来的场景，已一起移除（可撤销）。");
    }
    if (current.subtitles?.length) notes.push("原来的字幕已移除。");
    return { timeline: next, first: 0, count: cut.scenes.length, notes };
  }
  const taken = new Set(current.scenes.map((s) => s.id));
  const added = (cut.scenes as Scene[]).map((s, i) => {
    const id = taken.has(s.id) ? freshId(taken, i + 1) : s.id;
    taken.add(id);
    return { ...s, id };
  });
  if (cut.resolution.width !== current.resolution.width || cut.resolution.height !== current.resolution.height) {
    notes.push("追加的场景沿用当前画幅。");
  }
  return { timeline: { ...current, scenes: [...current.scenes, ...added] }, first: current.scenes.length, count: added.length, notes };
};

/** What the editor's hint says when a failure has a clear next step. */
export const cutFailureHint = (f: CutFailure): string | null => {
  switch (f.error.kind) {
    case "no_api_key":
      return "在 ~/.zshrc 里设置 ANTHROPIC_API_KEY 后重启应用。";
    case "helper_missing":
      return "先安装 Claude 助手：sh rust-core/crates/vimmer-storyboard/scripts/install_llm.sh";
    case "invalid":
      return "模型给出的剪辑多次没有通过检查。换个说法，或少选几个文件再试。";
    case "cancelled":
      return null;
    default:
      return null;
  }
};
