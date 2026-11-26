// Where the Claude helpers send requests (desktop/src-tauri/src/api_key.rs `EndpointReport`) and the
// words the app uses for it. Presence of a credential only: no key or token value ever reaches here.

export type EndpointOrigin = "preference" | "environment" | "loginShell" | "default";

export type EndpointReport = {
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
};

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
  if (!r.custom) {
    return r.credentialPresent ? `已找到（${originLabel}；不保存在这里）` : "未找到";
  }
  return `接口：${customAddressText(r)} · 凭据：${credential}`;
};

/** Extra lines under the status: what would surprise someone reading only the first line. */
export const endpointNotes = (r: EndpointReport): string[] => {
  const notes: string[] = [];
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
