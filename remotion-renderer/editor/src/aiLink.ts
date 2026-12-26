// AI apps that make videos in Vimmer (desktop/src-tauri/src/ai_link.rs): which are connected, and
// what they ask the editor to show.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type AiApp = { id: "claude" | "chatgpt"; here: boolean; connected: boolean };
export type AiLinkState = { apps: AiApp[]; settings: string; problem: string | null };
export type AiOpen = { dir: string; page: "storyboard" | "sample" };

export const aiLinkState = () => invoke<AiLinkState>("ai_link_state");
export const connectAi = (id: string, on: boolean) => invoke<AiLinkState>("ai_link_connect", { id, on });

/** Calls `show` when an AI wants a project shown, also one it asked for before the editor was there. */
export const onAiOpen = async (show: (o: AiOpen) => void): Promise<() => void> => {
  const take = async () => {
    const o = await invoke<AiOpen | null>("ai_link_pending");
    if (o) show(o);
  };
  const off = await listen("ai-open", () => void take().catch(() => undefined));
  void take().catch(() => undefined);
  return off;
};
/** Calls `changed` when an AI changed the storyboard of the project `dir`. */
export const onAiChanged = (dir: string, changed: () => void) => listen<{ dir: string }>("ai-changed", (e) => e.payload.dir === dir && changed());
