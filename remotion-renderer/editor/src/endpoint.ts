// Where the Claude helpers send requests (desktop/src-tauri/src/api_key.rs `EndpointReport`) and the
// words the app uses for it. Presence of a credential only: no key or token value ever reaches here.

export type EndpointOrigin = "preference" | "environment" | "loginShell" | "default";

/** The preference "接口地址 API endpoint" (prefs.rs `apiEndpoint`); missing: `anthropic`. */
export type EndpointMode = "anthropic" | "environment";

export const DEFAULT_ENDPOINT_MODE: EndpointMode = "anthropic";

/** The choices with their one-line explanations, for the preferences dialog. */
export const ENDPOINT_MODES: { value: EndpointMode; label: string; hint: string }[] = [
  {
    value: "anthropic",
    label: "Anthropic 官方接口（默认）",
    hint: "始终发送到 api.anthropic.com，使用 ANTHROPIC_API_KEY；环境里的 ANTHROPIC_BASE_URL 和 ANTHROPIC_AUTH_TOKEN 不会传给 Claude 助手。",
  },
  {
    value: "environment",
    label: "跟随环境变量",
    hint: "按应用启动时的环境决定：设置了 ANTHROPIC_BASE_URL / ANTHROPIC_AUTH_TOKEN 就用它们（从终端和从访达启动可能不同）。",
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
  credentialVar: "ANTHROPIC_AUTH_TOKEN" | "ANTHROPIC_API_KEY";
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
};

/** "ANTHROPIC_API_KEY 看起来不是 Anthropic 的密钥 …" — never any part of the key. */
export const keyFormatHint = (r: Pick<EndpointReport, "credentialVar">): string =>
  `${r.credentialVar} 看起来不是 Anthropic 的密钥（Anthropic 的密钥以 sk-ant- 开头），可能是其他服务的密钥。`;

export type Reachability = {
  state: "reachable" | "refused" | "timedOut" | "unresolved" | "unusable" | "error";
  endpoint: string | null;
  detail: string;
};

/** "ANTHROPIC_BASE_URL", or "登录 shell 的 ANTHROPIC_BASE_URL" when only the login shell has it. */
const baseUrlSource = (r: EndpointReport): string =>
  r.baseUrlOrigin === "loginShell" ? "登录 shell 的 ANTHROPIC_BASE_URL" : "ANTHROPIC_BASE_URL";

/** The address as a phrase: "自定义地址 localhost:11434（来自 ANTHROPIC_BASE_URL）". */
export const customAddressText = (r: EndpointReport): string =>
  `自定义地址 ${r.endpoint ?? "（无法解析）"}（来自 ${baseUrlSource(r)}）`;

/** The preferences status line for the credential row. The default endpoint keeps the old wording. */
export const endpointStatusText = (r: EndpointReport, originLabel: string): string => {
  const credential = r.credentialPresent ? `已找到（${r.credentialVar}）` : "未找到";
  if (r.mode === "anthropic") {
    const key = r.credentialPresent ? `已找到（${originLabel}；不保存在这里）` : "未找到 ANTHROPIC_API_KEY";
    return `接口：Anthropic 官方（api.anthropic.com） · 凭据：${key}${r.keyLooksWrong ? " · 不像 Anthropic 的密钥" : ""}`;
  }
  if (!r.custom) {
    if (r.mode === "environment") {
      const key = r.credentialPresent ? `已找到（${r.credentialVar}，${originLabel}）` : "未找到";
      return `接口：Anthropic 官方（环境未设置其他地址） · 凭据：${key}${r.keyLooksWrong ? " · 不像 Anthropic 的密钥" : ""}`;
    }
    return r.credentialPresent ? `已找到（${originLabel}；不保存在这里）` : "未找到";
  }
  return `接口：${customAddressText(r)} · 凭据：${credential}`;
};

/** Extra lines under the status: what would surprise someone reading only the first line. */
export const endpointNotes = (r: EndpointReport): string[] => {
  const notes: string[] = [];
  if (r.note) notes.push(r.note);
  if (r.keyLooksWrong) notes.push(keyFormatHint(r));
  if (r.malformed) notes.push("ANTHROPIC_BASE_URL 不是有效的 http(s) 地址，请求会失败。");
  if (r.shellOnly.length) {
    notes.push(`${r.shellOnly.join("、")} 只在登录 shell 里设置；Claude 助手进程只继承应用自己的环境，不会用到它。`);
  }
  if (r.credentialPresent && r.credentialVar === "ANTHROPIC_AUTH_TOKEN" && !r.apiKeyPresent) {
    notes.push("助手脚本仍要求 ANTHROPIC_API_KEY 非空（可填任意占位值），目前没有，生成和分析会提示未找到密钥。");
  }
  return notes;
};

/** "测试连接" result. */
export const reachabilityText = (x: Reachability): string => {
  const at = x.endpoint ? `${x.endpoint}：` : "";
  switch (x.state) {
    case "reachable": return `${at}可以连上（只测了 TCP 连接，未发送任何内容）`;
    case "refused": return `${at}被拒绝，该端口没有服务在监听`;
    case "timedOut": return `${at}连接超时`;
    case "unresolved": return `${at}找不到这个主机名`;
    case "unusable": return x.detail;
    default: return `${at}无法连接`;
  }
};
