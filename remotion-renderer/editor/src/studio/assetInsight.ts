// What the asset panel shows of P3 (docs/P3-接口约定.md): state labels, the search over names,
// summaries, tags and transcripts, which files "分析素材" covers, and the confirmation text that
// says plainly what is sent. Pure functions (tested in test/editor-asset-insight.test.ts).
import type { EndpointReport } from "../endpoint";
import type { AssetInfo, TranscriptState, UnderstandingEstimate, UnderstandingModel, UnderstandingState } from "./types";

export const UNDERSTANDING_MODELS: { value: UnderstandingModel; label: string }[] = [
  { value: "claude-haiku-5-5", label: "Claude Haiku 5.5（默认，最便宜）" },
  { value: "claude-sonnet-5-5", label: "Claude Sonnet 5.5" },
  { value: "claude-opus-5-5", label: "Claude Opus 5.5（最贵）" },
];
export const DEFAULT_UNDERSTANDING_MODEL: UnderstandingModel = "claude-haiku-5-5";

export const modelLabel = (model: string): string => UNDERSTANDING_MODELS.find((m) => m.value === model)?.label.replace(/（.*$/, "") ?? model;

/** The description state of a file (an older shell sends none: worked out from the fields). */
export const understandingStateOf = (a: AssetInfo): UnderstandingState => {
  if (a.understandingState) return a.understandingState;
  if (!a.understanding) return "none";
  return a.understanding.key ? "done" : "stale";
};

export type Tone = "dim" | "busy" | "ok" | "warn" | "bad";

export const UNDERSTANDING_LABELS: Record<UnderstandingState, { text: string; tone: Tone }> = {
  none: { text: "未分析", tone: "dim" },
  analyzing: { text: "分析中…", tone: "busy" },
  done: { text: "已分析", tone: "ok" },
  stale: { text: "需重新分析", tone: "warn" },
  failed: { text: "分析失败", tone: "bad" },
};

export const TRANSCRIPT_LABELS: Record<TranscriptState, { text: string; tone: Tone }> = {
  none: { text: "无声音", tone: "dim" },
  pending: { text: "等待本机转写…", tone: "busy" },
  done: { text: "已转写", tone: "ok" },
  stale: { text: "转写已过期", tone: "warn" },
  unavailable: { text: "无法转写（未找到 whisper）", tone: "warn" },
  failed: { text: "转写失败", tone: "bad" },
};

export const understandingLabel = (a: AssetInfo) => UNDERSTANDING_LABELS[understandingStateOf(a)];
/** Null when there is nothing to say (no state, or a picture / font, which never has sound). */
export const transcriptLabel = (a: AssetInfo) =>
  a.transcriptState && (a.kind === "video" || a.kind === "audio") ? TRANSCRIPT_LABELS[a.transcriptState] : null;

/** The summary on one line, or null. A stale one is still shown (marked by the state). */
export const summaryLine = (a: AssetInfo, max = 80): string | null => {
  const s = a.understanding?.summary?.replace(/\s+/g, " ").trim();
  if (!s) return null;
  return s.length > max ? `${s.slice(0, max - 1)}…` : s;
};

/** The start of the transcript, or null (no speech / none yet). */
export const transcriptExcerpt = (a: AssetInfo, max = 60): string | null => {
  const t = a.transcript?.text?.replace(/\s+/g, " ").trim();
  if (!t) return null;
  return t.length > max ? `${t.slice(0, max - 1)}…` : t;
};

const fold = (s: string) => s.normalize("NFKC").toLowerCase();

/** The text a search looks in: name, summary, tags, shots and transcript. */
export const searchText = (a: AssetInfo): string =>
  fold(
    [
      a.name,
      a.understanding?.summary ?? "",
      ...(a.understanding?.tags ?? []),
      ...(a.understanding?.shots ?? []).map((s) => s.text),
      a.transcript?.text ?? "",
    ].join("\n"),
  );

/** Every word of `query` (split at spaces) is somewhere in the file's text; an empty query matches all. */
export const matchesQuery = (a: AssetInfo, query: string): boolean => {
  const words = fold(query).split(/\s+/).filter(Boolean);
  if (words.length === 0) return true;
  const text = searchText(a);
  return words.every((w) => text.includes(w));
};

export const searchAssets = (assets: AssetInfo[], query: string): AssetInfo[] => assets.filter((a) => matchesQuery(a, query));

/** Kinds "分析素材" can describe (an audio file only from its transcript). */
export const describable = (a: AssetInfo): boolean =>
  !!a.id && (a.kind === "video" || a.kind === "image" || (a.kind === "audio" && !!a.transcript?.text?.trim()));

/** The files "分析全部未分析的" covers: describable, not analyzed (or stale, or failed), not running. */
export const unanalyzed = (assets: AssetInfo[]): AssetInfo[] =>
  assets.filter((a) => describable(a) && ["none", "stale", "failed"].includes(understandingStateOf(a)));

export const formatUsd = (usd: number): string => {
  if (usd === 0) return "$0";
  if (usd < 0.01) return `$${usd.toFixed(4)}`;
  return `$${usd.toFixed(2)}`;
};

/** Where the confirmation says the frames go: Anthropic's API (always, with the preference
 * `anthropic`), or the custom address the environment configures (preference `environment`). */
export const destinationText = (r: EndpointReport | null | undefined): string => {
  if (!r || !r.custom) return "Anthropic 接口";
  const source = r.baseUrlOrigin === "loginShell" ? "登录 shell 的 ANTHROPIC_BASE_URL" : "ANTHROPIC_BASE_URL";
  return `你配置的接口 ${r.endpoint ?? "（地址无法解析）"}（来自 ${source}，不是 Anthropic 官方）`;
};

/** The confirmation's facts, from an estimate (`names`: id → file name). */
export const confirmFacts = (e: UnderstandingEstimate, names: Record<string, string>) => {
  const images = e.items.reduce((n, i) => n + i.images, 0);
  const withTranscript = e.items.filter((i) => i.transcript).length;
  return {
    files: e.items.length,
    images,
    withTranscript,
    model: modelLabel(e.model),
    cost: formatUsd(e.totalUsd),
    lines: e.items.map((i) => `${names[i.id] ?? i.id}：${i.images ? `${i.images} 张图` : "不发图片"}${i.transcript ? "＋转写文字" : ""}`),
    skipped: e.skipped.map((s) => `${names[s.id] ?? s.id}：${s.reason}`),
    /** The plain statement, shown above the button. */
    statement:
      `将把 ${e.items.length} 个文件的 ${images} 张画面截图` +
      (withTranscript ? `、${withTranscript} 段本机转写文字` : "") +
      `和文件名、时长、尺寸发送到 ${destinationText(e.endpoint)}（${modelLabel(e.model)}），预计费用 ${formatUsd(e.totalUsd)}。` +
      "不发送原始文件、文件路径、工程名或其他素材。",
  };
};
