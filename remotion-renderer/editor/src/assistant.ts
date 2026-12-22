import { invoke } from "@tauri-apps/api/core";
import type { VideoTimeline } from "../../src/types/timeline";
import { inTauri } from "./project";
import type { Conversation } from "./chat";
import type { MediaChoice } from "./mediaChoice";
import { forPlatform } from "./platform";

// The editing assistant: Claude proposes a JSON Patch, the Rust core checks it (the desktop app
// runs that in-process; the dev server runs `vimmer edit --dry-run --json`, same JSON), and the
// editor shows the result. The API key stays with the
// backend process (desktop shell or the local Vite dev server); it never reaches this page.

export const ASSISTANT_MODELS = [
  { id: "claude-opus-5-5", label: "Claude Opus 5.5" },
  { id: "claude-sonnet-5-5", label: "Claude Sonnet 5.5" },
  { id: "claude-haiku-5-5", label: "Claude Haiku 5.5" },
] as const;

export type AssistantModel = (typeof ASSISTANT_MODELS)[number]["id"];

export type EditUsage = {
  input_tokens: number;
  output_tokens: number;
  cache_creation_input_tokens: number;
  cache_read_input_tokens: number;
  cost_usd: number;
};

/** Mirrors `vimmer_storyboard::edit_claude::Proposal` as printed by `vimmer edit --json`. */
export type EditProposal = {
  ok: true;
  status: "edited" | "clarify" | "refused";
  explanation: string;
  patch: unknown[];
  outcome: { timeline: VideoTimeline; summary: string[]; warnings: string[]; changed: boolean };
  /** The scenes whose picture changes, with the chosen file and the reason (P3-2); absent from an older backend. */
  media?: MediaChoice[];
  usage: EditUsage;
  retries: number;
};

export type EditFailure = {
  ok: false;
  error: { kind: string; message: string };
  usage?: EditUsage | null;
};

export type EditResult = EditProposal | EditFailure;

export type ProposeArgs = {
  timelineJson: string;
  instruction: string;
  sceneId: string | null;
  model: AssistantModel;
  /** The chat so far. Left out when there is none, so a first message is the same request as before. */
  conversation?: Conversation;
};

const DEV_ENDPOINT = "/__vimmer/edit";

const failure = (kind: string, message: string): EditFailure => ({ ok: false, error: { kind, message } });

/** Asks the backend for a proposal. Never throws: problems come back as an `EditFailure`. */
export const proposeEdit = async (args: ProposeArgs): Promise<EditResult> => {
  try {
    if (inTauri()) return await invoke<EditResult>("propose_edit", { args });
    const res = await fetch(DEV_ENDPOINT, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(args),
    });
    if (res.status === 404) {
      return failure(
        "unavailable",
        "The assistant needs the desktop app or the editor dev server (npm run editor). A static build has no backend.",
      );
    }
    const body = (await res.json()) as EditResult;
    return body;
  } catch (e) {
    return failure("unavailable", `Could not reach the assistant backend: ${String(e)}`);
  }
};

/** A clear next step for the common setup problems. */
export const failureHint = (
  f: EditFailure,
  endpoint?: { custom: boolean; endpoint: string | null; credentialVar: string; mode?: string; ignored?: string[]; keyLooksWrong?: boolean } | null,
): string | null => {
  if (endpoint?.mode === "other") {
    if (f.error.kind === "auth") return "Check the key in Preferences, under AI service.";
    if (f.error.kind === "not_found") return "Check the address and the model name in Preferences, under AI service.";
    if (f.error.kind === "no_api_key" || f.error.kind === "connection") return null;
  }
  // A custom ANTHROPIC_BASE_URL (endpoint report): say which address and credential, not Anthropic.
  if (endpoint?.custom && (f.error.kind === "no_api_key" || f.error.kind === "auth" || f.error.kind === "connection")) {
    const where = `${endpoint.endpoint ?? "unparseable address"} (ANTHROPIC_BASE_URL)`;
    return `Using a custom endpoint ${where} with credential ${endpoint.credentialVar}. Make sure the service is running and the credential is valid; the assistant script also requires a non-empty ANTHROPIC_API_KEY.`;
  }
  // 接口地址 = Anthropic 官方: a token in the environment does not stand in for the key.
  if (f.error.kind === "no_api_key" && endpoint?.mode === "anthropic" && endpoint.ignored?.includes("ANTHROPIC_AUTH_TOKEN")) {
    return forPlatform("Requests go to the Anthropic endpoint and need ANTHROPIC_API_KEY; ANTHROPIC_AUTH_TOKEN from the environment is not used. Set ANTHROPIC_API_KEY in ~/.zshrc and restart the app.");
  }
  if (f.error.kind === "auth" && endpoint?.keyLooksWrong) {
    return forPlatform(`Check ${endpoint.credentialVar} in ~/.zshrc: Claude did not accept it, and it does not look like an Anthropic key (those start with sk-ant-).`);
  }
  switch (f.error.kind) {
    case "no_api_key":
      return forPlatform("Set ANTHROPIC_API_KEY in ~/.zshrc, then restart the editor. The rest of the editor works without it.");
    case "helper_missing":
      return "Install the AI helper: sh rust-core/crates/vimmer-storyboard/scripts/install_llm.sh";
    case "auth":
      return forPlatform("Check ANTHROPIC_API_KEY in ~/.zshrc: Claude did not accept it.");
    case "no_binary":
      return "Build the CLI first: cd rust-core && cargo build -p vimmer-cli (or set VIMMER_BIN).";
    case "invalid":
      return "The AI's changes kept failing the checks. Rephrase the request or make it smaller.";
    default:
      return null;
  }
};

export const formatCost = (u: EditUsage | null | undefined): string =>
  // No cost: another AI service answered, whose prices are not known.
  u ? `${u.cost_usd > 0 ? `$${u.cost_usd.toFixed(4)} · ` : ""}${u.input_tokens + u.cache_read_input_tokens + u.cache_creation_input_tokens} in / ${u.output_tokens} out tokens` : "";
