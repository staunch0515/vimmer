// Paid narration (Azure voices) is made only after the user agrees to its cost. Before a render
// or a "Listen", the desktop app says what would have to be paid (`paid_narration_estimate`:
// scenes whose Azure clip is not cached yet); when there is any, the user is asked, and the call
// goes on with `allowPaidVoices` only on a yes. A missing key is said before anything is asked.
// In the browser editor (no desktop shell) nothing is paid: the gate lets the call through as is.
import { invoke } from "@tauri-apps/api/core";
import { ask } from "@tauri-apps/plugin-dialog";
import { inTauri } from "./project";
import { openProjectDir } from "./studio/session";
import { missingKeyMessage, paidQuestion, type PaidNarration } from "./paidText";

/** What to do: go on (paying when `allow`), or stop with `error` (said to the user) or quietly (`cancelled`). */
export type Gate = { allow: boolean; cancelled?: boolean; error?: string };

/** Asks before narration that would be paid; see the module comment. `sceneIds` null: a whole render. */
export const paidGate = async (timelineJson: string, sceneIds: string[] | null): Promise<Gate> => {
  if (!inTauri()) return { allow: false };
  let p: PaidNarration;
  try {
    p = await invoke<PaidNarration>("paid_narration_estimate", { timelineJson, sceneIds, projectDir: openProjectDir() });
  } catch {
    // An older shell without paid voices: nothing to pay for.
    return { allow: false };
  }
  if (p.scenes.length === 0) return { allow: false };
  if (p.missingKey) return { allow: false, error: missingKeyMessage(p) };
  const yes = await ask(paidQuestion(p), { title: "Paid voices", kind: "warning", okLabel: `Make them (${p.usd < 0.01 ? "<$0.01" : `~$${p.usd.toFixed(2)}`})`, cancelLabel: "Cancel" });
  return yes ? { allow: true } : { allow: false, cancelled: true };
};
