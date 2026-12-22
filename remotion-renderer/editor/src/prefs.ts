// 偏好设置 (application preferences, desktop app only): the shapes of desktop/src-tauri/src/prefs.rs
// and its three commands. Machine settings only — nothing here is in a timeline.
import { invoke } from "@tauri-apps/api/core";
import type { EndpointMode, EndpointReport, Reachability } from "./endpoint";

/** Where an effective value comes from: 偏好设置 > environment variable > login shell > built-in. */
export type Origin = "preference" | "environment" | "loginShell" | "default";

export type Engine = "kokoro" | "say";

/** `preferences.json` (every field optional; unset fields are left out). */
export type Preferences = {
  backgroundNarration: boolean;
  ffmpeg?: string | null;
  whisperCli?: string | null;
  whisperModel?: string | null;
  kokoroPython?: string | null;
  kokoroModels?: string | null;
  llmPython?: string | null;
  newProjectEngine?: Engine | null;
  chunkMs?: number | null;
  imageJobs?: number | null;
  renderJobs?: number | null;
  /** The model "分析素材" uses (P3); missing: claude-haiku-5-5. */
  understandingModel?: string | null;
  /** 接口地址: `anthropic` (missing), `environment` or `other` (desktop/src-tauri/src/api_key.rs `EndpointMode`). */
  apiEndpoint?: EndpointMode | null;
  /** With `other`: the service's address and model. Its key is in the system keychain, never here. */
  aiBaseUrl?: string | null;
  aiModel?: string | null;
};

export type ToolKey = "ffmpeg" | "whisperCli" | "whisperModel" | "kokoroPython" | "kokoroModels" | "llmPython";

export type Effective = { key: ToolKey; env: string | null; value: string | null; origin: Origin };

export type RenderMachineDefaults = {
  chunkMs: number;
  imageJobs: number;
  renderJobs: number;
  builtinChunkMs: number;
  builtinImageJobs: number;
  builtinRenderJobs: number;
};

export type PreferencesView = {
  stored: Preferences;
  effective: Effective[];
  newProjectEngine: Engine;
  newProjectEngineOrigin: Origin;
  render: RenderMachineDefaults;
  file: string | null;
};

export type ToolStatus = {
  id: string;
  label: string;
  found: boolean;
  path: string | null;
  version: string | null;
  origin: Origin;
  hint: string | null;
};

export const TOOL_FIELDS: { key: ToolKey; label: string; kind: "program" | "file" | "folder"; hint: string }[] = [
  { key: "ffmpeg", label: "ffmpeg", kind: "program", hint: "Transcoding, probing, preview proxies, recording conversion" },
  { key: "whisperCli", label: "whisper-cli", kind: "program", hint: "Speech recognition (auto subtitles, word-level subtitles, alignment)" },
  { key: "whisperModel", label: "Whisper model file", kind: "file", hint: "ggml-*.bin" },
  { key: "kokoroPython", label: "Kokoro Python", kind: "program", hint: "Narration synthesis (Kokoro engine)" },
  { key: "kokoroModels", label: "Kokoro models folder", kind: "folder", hint: "Contains models such as kokoro-v1.0" },
  { key: "llmPython", label: "AI helper Python", kind: "program", hint: "Script generation, editing assistant (with the anthropic SDK installed)" },
];

export const ORIGIN_LABEL: Record<Origin, string> = {
  preference: "Preferences",
  environment: "Environment variable",
  loginShell: "Login shell",
  default: "Default",
};

/** "环境变量 $VIMMER_KOKORO_PYTHON" etc. */
export const originText = (origin: Origin, env: string | null): string =>
  (origin === "environment" || origin === "loginShell") && env ? `${ORIGIN_LABEL[origin]} $${env}` : ORIGIN_LABEL[origin];

export const getPreferences = (): Promise<PreferencesView> => invoke("get_preferences");
export const setPreferences = (preferences: Preferences): Promise<PreferencesView> => invoke("set_preferences", { preferences });
export const preferencesStatus = (): Promise<ToolStatus[]> => invoke("preferences_status");

/** Where the Claude helpers send requests, and which credential they use (presence only). */
export const endpointReport = (): Promise<EndpointReport> => invoke("endpoint_report");
/** "测试连接": a TCP connect to the endpoint's host and port; nothing is sent. */
export const endpointCheck = (): Promise<Reachability> => invoke("endpoint_check");

/** What each tool is for, and whether a video can be made without it (the home screen's setup banner). */
const TOOL_NEEDS: Record<string, { what: string; required: boolean }> = {
  ffmpeg: { what: "every render", required: true },
  kokoro: { what: "the built-in narration voices", required: true },
  whisper: { what: "word-by-word subtitles", required: false },
  llm: { what: "the AI features: generate, recipes, the assistant", required: false },
  apiKey: { what: "the AI features", required: false },
};

/** The tools missing (once each), the ones a video needs first. */
export const missingTools = (status: ToolStatus[]): { tool: ToolStatus; what: string; required: boolean }[] => {
  const seen = new Set<string>();
  return status
    .filter((t) => !t.found && TOOL_NEEDS[t.id] && !seen.has(t.id) && (seen.add(t.id), true))
    .map((tool) => ({ tool, ...TOOL_NEEDS[tool.id] }))
    .sort((a, b) => Number(b.required) - Number(a.required));
};
