// Where the Claude helpers send requests (desktop/src-tauri/src/api_key.rs `EndpointReport`) and the
// words the app uses for it. Presence of a credential only: no key or token value ever reaches here.

export type EndpointOrigin = "preference" | "environment" | "loginShell" | "default";

/** The preference "接口地址 API endpoint" (prefs.rs `apiEndpoint`); missing: `anthropic`. */
export type EndpointMode = "anthropic" | "environment" | "other";

export const DEFAULT_ENDPOINT_MODE: EndpointMode = "anthropic";

/** The choices with their one-line explanations, for the preferences dialog. */
export const ENDPOINT_MODES: { value: EndpointMode; label: string; hint: string }[] = [
  {
    value: "anthropic",
    label: "Claude, from Anthropic (default)",
    hint: "Always sends to api.anthropic.com using ANTHROPIC_API_KEY; ANTHROPIC_BASE_URL and ANTHROPIC_AUTH_TOKEN from the environment are not passed to the Claude assistant.",
  },
  {
    value: "environment",
    label: "Claude, at the address in the environment variables",
    hint: "Decided by the environment when the app starts: if ANTHROPIC_BASE_URL / ANTHROPIC_AUTH_TOKEN are set, they are used (launching from a terminal and from Finder may differ).",
  },
  {
    value: "other",
    label: "Another AI service",
    hint: "OpenAI, Gemini, DeepSeek, Qwen, OpenRouter, a model on this computer, or any service with an OpenAI-compatible address. Every AI feature then uses the model you name.",
  },
];

export type EndpointReport = {
  /** The preference the report was made for (older shells: missing, i.e. the environment decides). */
  mode?: EndpointMode;
  /** A base URL other than Anthropic's own is set (also when it cannot be parsed). */
  custom: boolean;
  /** `host:port` of the custom address; null for Anthropic's own or a malformed URL. */
  endpoint: string | null;
  malformed: boolean;
  baseUrlOrigin: EndpointOrigin;
  credentialVar: "ANTHROPIC_AUTH_TOKEN" | "ANTHROPIC_API_KEY" | "VIMMER_AI_API_KEY";
  credentialPresent: boolean;
  credentialOrigin: EndpointOrigin;
  /** The helper scripts refuse to start without ANTHROPIC_API_KEY, even when the token is used. */
  apiKeyPresent: boolean;
  /** Variables only the login shell has: the helper processes do not inherit them. */
  shellOnly: string[];
  /** With `anthropic`: variables found in the environment that the helpers do not get. */
  ignored?: string[];
  /** A sentence about `ignored` ("已忽略环境里的 ANTHROPIC_BASE_URL（localhost:11434）和 …"). */
  note?: string | null;
  /** The endpoint is Anthropic's and the credential does not start with `sk-ant-` (prefix only). */
  keyLooksWrong?: boolean;
  /** With `other`: the model every AI feature uses. */
  model?: string | null;
};

/** "ANTHROPIC_API_KEY 看起来不是 Anthropic 的密钥 …" — never any part of the key. */
export const keyFormatHint = (r: Pick<EndpointReport, "credentialVar">): string =>
  `${r.credentialVar} does not look like an Anthropic key (Anthropic keys start with sk-ant-); it may be a key for another service.`;

export type Reachability = {
  state: "reachable" | "refused" | "timedOut" | "unresolved" | "unusable" | "error";
  endpoint: string | null;
  detail: string;
};

/** "ANTHROPIC_BASE_URL", or "ANTHROPIC_BASE_URL from the login shell" when only the login shell has it. */
const baseUrlSource = (r: EndpointReport): string =>
  r.baseUrlOrigin === "loginShell" ? "ANTHROPIC_BASE_URL from the login shell" : "ANTHROPIC_BASE_URL";

/** The address as a phrase: "自定义地址 localhost:11434（来自 ANTHROPIC_BASE_URL）". */
export const customAddressText = (r: EndpointReport): string =>
  `Custom address ${r.endpoint ?? "(cannot be parsed)"} (from ${baseUrlSource(r)})`;

/** The preferences status line for the credential row. The default endpoint keeps the old wording. */
export const endpointStatusText = (r: EndpointReport, originLabel: string): string => {
  if (r.mode === "other") {
    const key = !r.credentialPresent ? "Not found" : r.credentialOrigin === "preference" ? "Saved in the system keychain" : r.credentialOrigin === "default" ? "Not needed" : `Found (${originLabel})`;
    return `AI service: ${r.endpoint ?? "no valid address"} · Model: ${r.model ?? "none chosen"} · Key: ${key}`;
  }
  const credential = r.credentialPresent ? `Found (${r.credentialVar})` : "Not found";
  if (r.mode === "anthropic") {
    const key = r.credentialPresent ? `Found (${originLabel}; not stored here)` : "ANTHROPIC_API_KEY not found";
    return `Endpoint: Anthropic official (api.anthropic.com) · Credential: ${key}${r.keyLooksWrong ? " · does not look like an Anthropic key" : ""}`;
  }
  if (!r.custom) {
    if (r.mode === "environment") {
      const key = r.credentialPresent ? `Found (${r.credentialVar}, ${originLabel})` : "Not found";
      return `Endpoint: Anthropic official (no other address set in the environment) · Credential: ${key}${r.keyLooksWrong ? " · does not look like an Anthropic key" : ""}`;
    }
    return r.credentialPresent ? `Found (${originLabel}; not stored here)` : "Not found";
  }
  return `Endpoint: ${customAddressText(r)} · Credential: ${credential}`;
};

/** Extra lines under the status: what would surprise someone reading only the first line. */
export const endpointNotes = (r: EndpointReport): string[] => {
  const notes: string[] = [];
  if (r.note) notes.push(r.note);
  if (r.mode === "other") return notes;
  if (r.keyLooksWrong) notes.push(keyFormatHint(r));
  if (r.malformed) notes.push("ANTHROPIC_BASE_URL is not a valid http(s) address; requests will fail.");
  if (r.shellOnly.length) {
    notes.push(`${r.shellOnly.join(", ")} is only set in the login shell; the AI helper process inherits only the app's own environment and will not use it.`);
  }
  if (r.credentialPresent && r.credentialVar === "ANTHROPIC_AUTH_TOKEN" && !r.apiKeyPresent) {
    notes.push("The assistant script still requires a non-empty ANTHROPIC_API_KEY (any placeholder value works). There is none now, so generation and analysis will report a missing key.");
  }
  return notes;
};

/** "测试连接" result. */
export const reachabilityText = (x: Reachability): string => {
  const at = x.endpoint ? `${x.endpoint}: ` : "";
  switch (x.state) {
    case "reachable": return `${at}reachable (only a TCP connection was tested; nothing was sent)`;
    case "refused": return `${at}refused; nothing is listening on that port`;
    case "timedOut": return `${at}connection timed out`;
    case "unresolved": return `${at}host name not found`;
    case "unusable": return x.detail;
    default: return `${at}cannot connect`;
  }
};
