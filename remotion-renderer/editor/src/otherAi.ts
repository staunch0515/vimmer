// Another AI service than Anthropic's for every AI feature (desktop/src-tauri/src/ai_service.rs):
// the services the preferences offer, and what the dialogs show while one is in use — its model
// instead of the Claude ones, and no dollar figures, because only Claude's prices are known here.
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { inTauri } from "./project";
import type { EndpointOrigin, EndpointReport } from "./endpoint";

export type AiService = { id: string; label: string; baseUrl: string; example: string };

/** Services with their OpenAI-compatible addresses. `example`: how its model names look. */
export const AI_SERVICES: AiService[] = [
  { id: "openai", label: "OpenAI", baseUrl: "https://api.openai.com/v1", example: "gpt-…" },
  { id: "gemini", label: "Google Gemini", baseUrl: "https://generativelanguage.googleapis.com/v1beta/openai", example: "gemini-…" },
  { id: "deepseek", label: "DeepSeek", baseUrl: "https://api.deepseek.com/v1", example: "deepseek-…" },
  { id: "qwen", label: "Qwen (Alibaba Cloud, China)", baseUrl: "https://dashscope.aliyuncs.com/compatible-mode/v1", example: "qwen-…" },
  { id: "openrouter", label: "OpenRouter (many models)", baseUrl: "https://openrouter.ai/api/v1", example: "maker/model" },
  { id: "ollama", label: "Ollama (on this computer)", baseUrl: "http://localhost:11434/v1", example: "the name `ollama list` shows" },
];

const bare = (url: string) => url.trim().replace(/\/+$/, "").toLowerCase();

/** The offered service an address belongs to; undefined for an address of the user's own. */
export const serviceOf = (baseUrl: string | null | undefined): AiService | undefined =>
  AI_SERVICES.find((s) => bare(s.baseUrl) === bare(baseUrl ?? ""));

/** Whether an address has a key (`needed`: false on this computer or the local network). */
export type AiKeyState = { endpoint: string; present: boolean; origin: EndpointOrigin; needed: boolean; problem: string | null };

export const aiKeyState = (baseUrl: string): Promise<AiKeyState> => invoke("ai_key_state", { baseUrl });
/** Saves the key in the system keychain; blank removes it. */
export const aiSetKey = (baseUrl: string, key: string): Promise<AiKeyState> => invoke("ai_set_key", { baseUrl, key });
/** One tiny real request; the model's name as the service gives it. */
export const aiTest = (baseUrl: string, model: string): Promise<string> => invoke("ai_test", { baseUrl, model });
export const aiModels = (baseUrl: string): Promise<string[]> => invoke("ai_models", { baseUrl });

export const keyStateText = (s: AiKeyState): string => {
  if (s.problem) return s.problem;
  if (s.present) return s.origin === "preference" ? "A key is saved in the system keychain." : "Using VIMMER_AI_API_KEY from the environment.";
  return s.needed ? "No key yet." : "No key needed on this computer or network.";
};

/** The other AI in use. */
export type OtherAi = { model: string; service: string };

export const otherAiOf = (r: EndpointReport | null | undefined): OtherAi | null =>
  r?.mode === "other" ? { model: r.model ?? "no model chosen", service: r.endpoint?.replace(/:443$/, "") ?? "the AI service" } : null;

const CHANGED = "vimmer-ai-changed";
/** The preferences were saved: everything on screen asks again. */
export const aiChanged = (): boolean => window.dispatchEvent(new Event(CHANGED));

/** The other AI in use, or null while Claude is (also outside the desktop app). */
export const useOtherAi = (): OtherAi | null => {
  const [ai, setAi] = useState<OtherAi | null>(null);
  useEffect(() => {
    let live = true;
    const ask = () =>
      void invoke<EndpointReport>("endpoint_report").then(
        (r) => live && setAi(otherAiOf(r)),
        () => live && setAi(null),
      );
    // Outside the desktop app `invoke` itself throws.
    if (inTauri()) ask();
    window.addEventListener(CHANGED, ask);
    return () => {
      live = false;
      window.removeEventListener(CHANGED, ask);
    };
  }, []);
  return ai;
};

/** Stands where a dollar figure would. */
export const chargedBy = (ai: OtherAi): string => `Vimmer does not know the prices of ${ai.service}`;
