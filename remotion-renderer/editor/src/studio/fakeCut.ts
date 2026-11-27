// The mocked shell's answers for P3-2 and P3-3 (studio/app-dev.tsx): an editing proposal that
// picks a project file by its description, and "按素材出片" (estimate, a pretend run with progress
// and cancel, a proposal built by the same rules as `vimmer_storyboard::cut`). Fixed results;
// nothing is sent anywhere.
import type { CutArgs, CutEstimate, CutProposal, CutResult, PlannedScene } from "../cutFromMedia";
import { usableForCut, analyzed } from "../cutFromMedia";
import type { AssetInfo } from "./types";
import type { EndpointReport } from "../endpoint";

const PRICES: Record<string, [number, number]> = {
  "claude-opus-5-5": [4, 20],
  "claude-sonnet-5-5": [2, 10],
  "claude-haiku-5-5": [0.1, 0.5],
};

const roughTokens = (text: string) => [...text].reduce((n, c) => n + (c.charCodeAt(0) > 0x2e80 ? 1 : 0.25), 0);

const picked = (assets: AssetInfo[], ids: string[] | null) =>
  assets.filter(usableForCut).filter((a) => (ids ? ids.includes(a.id!) : analyzed(a)));

export const fakeCutEstimate = (assets: AssetInfo[], args: CutArgs, noApiKey = false, endpoint?: EndpointReport): CutEstimate => {
  const files = picked(assets, args.ids);
  const chars = files.reduce((n, a) => n + 80 + (a.understanding?.summary.length ?? 0) + (a.transcript?.text.length ?? 0), 0);
  const input = Math.round(2400 + chars * 0.8 + roughTokens(args.intent) + 120);
  const scenes = args.targetSeconds ? Math.min(40, Math.max(3, Math.floor(args.targetSeconds / 3))) : Math.min(12, Math.max(3, files.length * 2));
  const output = 2500 + 120 * scenes;
  const [pIn, pOut] = PRICES[args.model] ?? [4, 20];
  const typical = ((input + 600) * pIn + output * pOut) / 1e6;
  const retry = ((input + output + 300) * pIn + output * pOut) / 1e6;
  const skipped = (args.ids ?? [])
    .filter((id) => !files.some((a) => a.id === id))
    .map((id) => ({ id, reason: "Audio, icons and fonts are not used as pictures" }));
  return {
    model: args.model,
    files: files.length,
    unanalyzed: files.filter((a) => !analyzed(a)).length,
    skipped,
    catalogChars: chars,
    shortened: 0,
    inputTokens: input,
    outputTokens: output,
    typicalUsd: Math.round(typical * 1e6) / 1e6,
    worstUsd: Math.round((typical + 2 * retry) * 1e6) / 1e6,
    problem: noApiKey
      ? "ANTHROPIC_API_KEY is not set (mocked shell: ?noApiKey)."
      : files.length === 0
        ? "The project has no analyzed videos or images yet: analyze media in the Media panel first, or select the files to use."
        : null,
    sendsImages: false,
    ...(endpoint ? { endpoint } : {}),
  };
};

/** The pretend model's cut: one piece per file in order (the first shot, at most 3 s; a picture 2.5 s). */
export const fakeCutProposal = (assets: AssetInfo[], args: CutArgs): CutProposal => {
  const files = picked(assets, args.ids);
  const narrate = /旁白|解说|narrat|ナレーション/i.test(args.intent);
  const scenes: PlannedScene[] = files.slice(0, 8).map((a, i) => {
    const id = `scene-${String(i + 1).padStart(2, "0")}`;
    if (a.kind === "image") {
      return {
        sceneId: id, assetId: a.id!, name: a.name, kind: "image", startMs: 0, endMs: 2500, lengthMs: narrate ? 3000 : 2500,
        text: i === 0 ? "Opening" : null, narration: narrate ? `This is ${a.name.replace(/\.\w+$/, "")}.` : null, sound: "none", speech: null,
        reason: a.understanding?.summary ? `The picture is "${a.understanding.summary.slice(0, 20)}", which fits here (mock).` : "Unanalyzed image, picked by file name (mock).",
        analyzed: analyzed(a),
      };
    }
    const shot = a.understanding?.shots?.[0];
    const length = a.durationMs ?? 4000;
    const start = shot?.startMs ?? 0;
    const end = Math.min(length, shot ? Math.min(shot.endMs, start + 3000) : 3000);
    const speech = a.transcript?.segments?.find((s) => s.endMs > start && s.startMs < end) ?? null;
    return {
      sceneId: id, assetId: a.id!, name: a.name, kind: "video", startMs: start, endMs: end, lengthMs: end - start,
      text: null, narration: narrate && !speech ? "(Mock narration) The scene slowly unfolds." : null,
      sound: speech ? "speech" : narrate ? "muted" : a.hasAudio ? "ambient" : "none", speech: speech?.text ?? null,
      reason: shot ? `Uses the first shot "${shot.text.slice(0, 20)}" (${(start / 1000).toFixed(1)}–${(end / 1000).toFixed(1)} s, mock).` : "Unanalyzed video; takes the first 3 s (mock).",
      analyzed: analyzed(a),
    };
  });
  const portrait = args.orientation === "portrait";
  let images = 0;
  const timeline = {
    fps: 30,
    resolution: portrait ? { width: 1080, height: 1920 } : { width: 1920, height: 1080 },
    subtitles: [],
    scenes: scenes.map((s) => {
      const imageNo = s.kind === "image" ? images++ : 0;
      const base = {
        id: s.sceneId, duration_ms: s.kind === "image" ? s.endMs : s.endMs - s.startMs, text: s.text, highlights: [], image: null as string | null,
        motion: s.kind === "image" ? (imageNo % 2 ? "zoom_out" : "zoom_in") : "static", audio: null, transition_in: null,
        narration: s.narration ? { voice: null, text: s.narration } : null,
      };
      if (s.kind === "image") return { ...base, image: `asset:${s.assetId}` };
      const video: Record<string, unknown> = { src: `asset:${s.assetId}` };
      if (s.startMs > 0) video.trim_start_ms = s.startMs;
      video.trim_end_ms = s.endMs;
      if (s.sound === "speech") video.volume = 1;
      if (s.sound === "ambient") video.volume = 0.6;
      if (s.narration) video.fit_time = "stretch";
      return { ...base, video, ...(s.narration ? {} : { duration_mode: "clip" }) };
    }),
  };
  const totalMs = scenes.reduce((n, s) => n + s.lengthMs, 0);
  const targetMs = args.targetSeconds ? args.targetSeconds * 1000 : null;
  const toleranceMs = targetMs ? Math.max(3000, Math.floor(targetMs * 0.15)) : null;
  const warnings = targetMs && toleranceMs && Math.abs(totalMs - targetMs) > toleranceMs
    ? [`Total ${(totalMs / 1000).toFixed(1)} s differs from the ${(targetMs / 1000).toFixed(1)} s target by more than ${(toleranceMs / 1000).toFixed(1)} s (the model was asked to correct it once)`]
    : [];
  if (scenes.length === 0) {
    return {
      ok: true, status: "no_match", explanation: "The selected media has no usable videos or images (mock).", title: "", timeline: null, scenes: [], totalMs: 0,
      targetMs, toleranceMs, orientation: portrait ? "portrait" : "landscape", files: 0, unanalyzed: 0, skipped: [], warnings: [],
      usage: { cost_usd: 0.004, input_tokens: 2500, output_tokens: 300, cache_read_input_tokens: 0, cache_creation_input_tokens: 0 }, retries: 0,
    };
  }
  return {
    ok: true,
    status: "ok",
    explanation: `Used ${scenes.length} files in the order of "${args.intent.slice(0, 30)}" (mock result).`,
    title: "Mock cut from media",
    timeline: timeline as unknown as CutProposal["timeline"],
    scenes,
    totalMs,
    targetMs,
    toleranceMs,
    orientation: portrait ? "portrait" : "landscape",
    files: files.length,
    unanalyzed: new Set(scenes.filter((s) => !s.analyzed).map((s) => s.assetId)).size,
    skipped: [],
    warnings: warnings.length ? warnings : [],
    usage: { cost_usd: warnings.length ? 0.052 : 0.026, input_tokens: 3100, output_tokens: 900, cache_read_input_tokens: 2400, cache_creation_input_tokens: 0 },
    retries: warnings.length ? 1 : 0,
  };
};

/** A pretend run: progress, then the proposal (or "cancelled"). `?cutMs=` sets each step's time. */
export const fakeCutRunner = (emit: (event: string, payload: unknown) => void, stepMs = 700) => {
  const jobs = new Map<string, { cancelled: boolean }>();
  let seq = 0;
  return {
    start(assets: AssetInfo[], args: CutArgs): { job: string } {
      const job = `cut-${++seq}`;
      const state = { cancelled: false };
      jobs.set(job, state);
      const at = (ms: number, run: () => void) => window.setTimeout(() => !state.cancelled && run(), ms);
      at(stepMs * 0.2, () => emit("cut-from-media-progress", { job, stage: "asking", attempt: 1, message: `Asking ${args.model} for a cut from ${picked(assets, args.ids).length} files` }));
      at(stepMs * 2, () => emit("cut-from-media-progress", { job, stage: "checking", attempt: 1, message: "Checking the cut" }));
      at(stepMs * 3, () => {
        jobs.delete(job);
        const result: CutResult = fakeCutProposal(assets, args);
        emit("cut-from-media-finished", { job, result });
      });
      return { job };
    },
    cancel(job: string): boolean {
      const j = jobs.get(job);
      if (!j) return false;
      j.cancelled = true;
      jobs.delete(job);
      window.setTimeout(() => emit("cut-from-media-finished", { job, result: { ok: false, error: { kind: "cancelled", message: "cancelled" }, usage: null } }), 50);
      return true;
    },
  };
};

type Json = Record<string, any>;

/**
 * The editing assistant's pretend answer: the first analyzed video whose description matches a
 * word of the instruction (else the first analyzed video, else the first video) goes into the
 * selected scene (or the first), trimmed to its first shot, with a reason. No such file: a
 * `clarify` that says nothing matches.
 */
export const fakeProposeEdit = (args: { timelineJson: string; instruction: string; sceneId: string | null }, assets: AssetInfo[]): Json => {
  const timeline = JSON.parse(args.timelineJson) as Json;
  const usage = { input_tokens: 3200, output_tokens: 260, cache_creation_input_tokens: 0, cache_read_input_tokens: 9000, cost_usd: 0.0181 };
  const videos = assets.filter((a) => a.id && a.kind === "video");
  const words = args.instruction.split(/[\s，。,.]+/).filter((w) => w.length >= 2);
  const described = videos.filter(analyzed);
  const match =
    described.find((a) => words.some((w) => `${a.understanding?.summary} ${a.understanding?.tags.join(" ")}`.includes(w))) ?? described[0] ?? videos[0];
  if (!match) {
    return { ok: true, status: "clarify", explanation: "The project has no video media, so the picture cannot be swapped (mock).", patch: [], outcome: { timeline, summary: [], warnings: [], changed: false }, media: [], usage, retries: 0 };
  }
  const index = Math.max(0, timeline.scenes.findIndex((s: Json) => s.id === args.sceneId));
  const scene = timeline.scenes[index];
  const shot = match.understanding?.shots?.[0];
  const end = shot ? shot.endMs : Math.min(match.durationMs ?? 3000, 3000);
  const video = { src: `asset:${match.id}`, trim_start_ms: shot?.startMs ?? 0, trim_end_ms: end };
  const next = { ...timeline, scenes: timeline.scenes.map((s: Json, i: number) => (i === index ? { ...s, image: null, video, duration_mode: "clip" } : s)) };
  const reason = analyzed(match)
    ? `The first shot of ${match.name} is "${shot?.text ?? match.understanding?.summary}", the closest match for this scene (mock).`
    : null;
  return {
    ok: true,
    status: "edited",
    explanation: `The background of scene ${index + 1} (${scene.id}) was changed to ${match.name} (mock answer). ${analyzed(match) ? "" : "This file has not been analyzed; it was picked by file name."}`,
    patch: [{ op: "add", path: `/scenes/${index}/video`, value: video }],
    outcome: { timeline: next, summary: [`scene ${scene.id}: video ${video.src} trim ${video.trim_start_ms}..${end} ms`], warnings: [], changed: true },
    media: [{ scene_id: scene.id, asset: video.src, field: "video", name: match.name, path: match.path, kind: "video", trim_start_ms: video.trim_start_ms, trim_end_ms: end, reason }],
    usage,
    retries: 0,
  };
};
