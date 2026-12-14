// The words of the paid-voice question (paidGate.ts): pure, so they are unit-tested with Node.
/** Azure's pay-as-you-go price and a free resource's monthly allowance (azure_tts.rs). */
export const AZURE_USD_PER_MILLION = 15;
export const AZURE_FREE_CHARS = 500_000;

/** `paid_narration_estimate`'s answer (vimmer_scheduler::PaidNarration). */
export type PaidNarration = { scenes: string[]; chars: number; usd: number; voices: string[]; missingKey: boolean };

/** The question asked before paying (pure, for tests). */
export const paidQuestion = (p: PaidNarration): string => {
  const n = p.scenes.length;
  const usd = p.usd < 0.01 ? "less than $0.01" : `about $${p.usd.toFixed(2)}`;
  return (
    `${n} scene${n === 1 ? "" : "s"} use${n === 1 ? "s" : ""} a paid Azure voice (${p.voices.join(", ")}) and ${n === 1 ? "is" : "are"} not made yet: ` +
    `${p.chars.toLocaleString("en-US")} characters, ${usd} at Azure's pay-as-you-go price ` +
    `(a free Azure Speech resource includes ${AZURE_FREE_CHARS.toLocaleString("en-US")} characters a month). ` +
    `Made once, then kept: listening again or rendering costs nothing more.`
  );
};

/** The message when Azure's key is not set (Windows: the user's environment variables, read
 * without a restart; the check is platform.ts's isWindows, inline: no runtime imports here). */
export const missingKeyMessage = (
  p: PaidNarration,
  windows: boolean = typeof navigator !== "undefined" && /Windows/i.test(navigator.userAgent),
): string =>
  windows
    ? `Scenes ${p.scenes.join(", ")} use an Azure voice: set AZURE_SPEECH_KEY and AZURE_SPEECH_REGION (your Speech resource's key and region, e.g. japaneast) in Windows' environment variables, or pick another voice.`
    : `Scenes ${p.scenes.join(", ")} use an Azure voice: add \`export AZURE_SPEECH_KEY=…\` and \`export AZURE_SPEECH_REGION=…\` (your Speech resource's key and region, e.g. japaneast) to ~/.zshrc, or pick another voice.`;
