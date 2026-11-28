// "Listen" (试听) before a render: asks the render's own narration code for clips. In the desktop
// app that is the `listen_narration` command; in the browser dev editor the dev server runs
// `vimmer tts` (see editor/assistant-server.ts). Either way the clips land in the render's TTS cache.
import { invoke } from "@tauri-apps/api/core";
import { inTauri } from "./project";
import { paidGate } from "./paidGate";
import { openProjectDir } from "./studio/session";
import type { ListenResult, TtsChoice } from "./narration";

const failed = (error: string): ListenResult => ({ ok: false, error });

/**
 * Synthesizes `sceneIds` (all narrated scenes when empty) of the timeline with the engine and
 * voices its `settings` ask for (else the machine's default), as the render will. `tts` overrides
 * the engine for this call only (the voice picker's samples are always Kokoro).
 */
export const listenNarration = async (timelineJson: string, sceneIds: string[], tts?: TtsChoice): Promise<ListenResult> => {
  try {
    const args = { timelineJson, sceneIds, ...(tts ? { tts } : {}) };
    if (inTauri()) {
      // Paid (Azure) clips not made yet: the user agrees to the cost first.
      const gate = await paidGate(timelineJson, sceneIds);
      if (gate.error) return failed(gate.error);
      if (gate.cancelled) return failed("Not made: paid voices need your OK.");
      if (gate.allow) return await invoke<ListenResult>("listen_narration", { args: { ...args, allowPaidVoices: true, projectDir: openProjectDir() } });
      return await invoke<ListenResult>("listen_narration", { args: { ...args, projectDir: openProjectDir() } });
    }
    const res = await fetch("/__vimmer/tts", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(args),
    });
    if (res.status === 404) return failed("Listening needs the editor dev server (npm run editor) or the desktop app.");
    return (await res.json()) as ListenResult;
  } catch (e) {
    return failed(`Narration could not be made: ${String(e)}`);
  }
};
