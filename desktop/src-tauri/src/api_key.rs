//! The Anthropic API key for the Claude helper, shared by "generate from text" and the editing
//! assistant.
//!
//! When `ANTHROPIC_API_KEY` is in this process's environment the helper inherits it, as in the
//! CLI. Otherwise (the app was started from Finder) it is read from the user's login shell once,
//! kept in memory only, and handed to the helper process alone (`LlmHelper.env`). It is never
//! written to an event, an error, a log, a file or the settings; as a last line of defence every
//! message is passed through [`scrub`] before it leaves the calling module.

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Mutex;

use vimmer_storyboard::generate::{LlmHelper, ENV_API_KEY};

pub const NO_KEY_MESSAGE: &str =
    "ANTHROPIC_API_KEY was not found. Set ANTHROPIC_API_KEY in ~/.zshrc (export ANTHROPIC_API_KEY=...), then try again.";

/// The key as read from the user's shell. Memory only; only a found key is remembered, so
/// adding it to ~/.zshrc works without restarting the app.
static SHELL_KEY: Mutex<Option<String>> = Mutex::new(None);

/// Where the helper's key comes from.
#[derive(PartialEq)]
pub enum HelperKey {
    /// This process has `ANTHROPIC_API_KEY`; the helper inherits it.
    Inherited,
    /// Read from the login shell; give it to the helper with [`HelperKey::give_to`].
    FromShell(String),
}

impl HelperKey {
    /// The key the caller must scrub from its messages (`None` when inherited: this module
    /// never holds that value).
    pub fn secret(&self) -> Option<&str> {
        match self {
            HelperKey::Inherited => None,
            HelperKey::FromShell(k) => Some(k),
        }
    }

    /// Hands the key to the helper process only.
    pub fn give_to(&self, helper: &mut LlmHelper) {
        if let HelperKey::FromShell(key) = self {
            helper.env.set(ENV_API_KEY, key.clone());
        }
    }
}

// No `Debug` that could print the value.
impl std::fmt::Debug for HelperKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            HelperKey::Inherited => "Inherited",
            HelperKey::FromShell(_) => "FromShell(..)",
        })
    }
}

/// The key for the helper, or `None` when neither this process nor the login shell has it.
pub fn helper_key() -> Option<HelperKey> {
    if key_in_env() {
        return Some(HelperKey::Inherited);
    }
    let mut cached = SHELL_KEY.lock().unwrap_or_else(|e| e.into_inner());
    if cached.is_none() {
        *cached = read_key_from_shell();
    }
    cached.clone().map(HelperKey::FromShell)
}

fn key_in_env() -> bool {
    std::env::var_os(ENV_API_KEY).is_some_and(|v| !v.to_string_lossy().trim().is_empty())
}

/// `$ANTHROPIC_API_KEY` as a login shell that has read `~/.zshrc` sees it. Only stdout is read;
/// nothing is logged.
fn read_key_from_shell() -> Option<String> {
    if !Path::new("/bin/zsh").is_file() {
        return None;
    }
    let script = format!(r#"source ~/.zshrc >/dev/null 2>&1; printf %s "${ENV_API_KEY}""#);
    let out = Command::new("/bin/zsh")
        .args(["-lc", &script])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|k| !k.is_empty())
}

/// `text` without `secret` in it.
pub fn scrub(text: &str, secret: Option<&str>) -> String {
    match secret.filter(|s| s.len() >= 8) {
        Some(s) => text.replace(s, "[api key removed]"),
        None => text.to_string(),
    }
}

// ---- The endpoint the helpers will talk to ---------------------------------------------------------
//
// The Anthropic SDK follows `ANTHROPIC_BASE_URL`, and uses `ANTHROPIC_AUTH_TOKEN` instead of
// `ANTHROPIC_API_KEY` when it is set (docs/P3-1-素材理解-报告.md 7.4). This only REPORTS that: where
// requests go is decided by the helpers' environment, which nothing here changes. Credential
// variables are looked at for presence only; their values never enter a report.

pub const ENV_BASE_URL: &str = "ANTHROPIC_BASE_URL";
pub const ENV_AUTH_TOKEN: &str = "ANTHROPIC_AUTH_TOKEN";
const ANTHROPIC_HOST: &str = "api.anthropic.com";

/// What the helpers will talk to. Serialised for the editor; contains no secret value.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EndpointReport {
    /// True when a base URL other than Anthropic's own is set (also when it cannot be parsed).
    pub custom: bool,
    /// `host:port` of the custom address (never the path, query or any user info); `None` for
    /// Anthropic's own endpoint or when the URL is malformed.
    pub endpoint: Option<String>,
    /// A base URL is set but is not a usable http(s) URL.
    pub malformed: bool,
    /// Where `ANTHROPIC_BASE_URL` was found (`default` when unset).
    pub base_url_origin: crate::prefs::Origin,
    /// The variable the SDK will authenticate with: `ANTHROPIC_AUTH_TOKEN` when the app's
    /// environment has it, else `ANTHROPIC_API_KEY`.
    pub credential_var: &'static str,
    pub credential_present: bool,
    pub credential_origin: crate::prefs::Origin,
    /// `ANTHROPIC_API_KEY` is available. The helper scripts refuse to start without it even when
    /// the auth token is what gets used.
    pub api_key_present: bool,
    /// Variables only the login shell has. The helper processes inherit this app's environment
    /// (plus the key), so these do NOT reach them.
    pub shell_only: Vec<&'static str>,
}

/// Host and port of a base URL, or `None` when it is not an http(s) URL with a host.
pub fn parse_endpoint(raw: &str) -> Option<(String, u16)> {
    let raw = raw.trim();
    let (scheme, rest) = raw.split_once("://")?;
    let default_port = match scheme.to_ascii_lowercase().as_str() {
        "http" => 80,
        "https" => 443,
        _ => return None,
    };
    let authority = rest.split(['/', '?', '#']).next()?;
    // User info (`user:pass@`) may hold a secret: dropped, never shown.
    let hostport = authority.rsplit('@').next()?;
    let (host, port) = if let Some(inner) = hostport.strip_prefix('[') {
        let (h, after) = inner.split_once(']')?;
        let port = match after.strip_prefix(':') {
            Some(p) => p.parse().ok()?,
            None if after.is_empty() => default_port,
            None => return None,
        };
        (format!("[{h}]"), port)
    } else {
        match hostport.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse().ok()?),
            None => (hostport.to_string(), default_port),
        }
    };
    let bare = host.trim_matches(['[', ']']);
    if bare.is_empty() || bare.chars().any(|c| c.is_whitespace() || c == '@') || port == 0 {
        return None;
    }
    Some((host.to_ascii_lowercase(), port))
}

/// The report from two lookups: `env` (this process) and `shell` (the login shell). Both are
/// consulted for presence of credentials only; a lookup may return the real value (tests do) but
/// it is never copied into the report.
pub fn endpoint_report_with(
    env: &dyn Fn(&str) -> Option<String>,
    shell: &dyn Fn(&str) -> Option<String>,
) -> EndpointReport {
    use crate::prefs::Origin;
    let nonblank = |v: Option<String>| v.filter(|v| !v.trim().is_empty());
    let mut shell_only = Vec::new();

    let (base, base_origin) = match (nonblank(env(ENV_BASE_URL)), nonblank(shell(ENV_BASE_URL))) {
        (Some(v), _) => (Some(v), Origin::Environment),
        (None, Some(v)) => (Some(v), Origin::LoginShell),
        (None, None) => (None, Origin::Default),
    };
    let parsed = base.as_deref().map(parse_endpoint);
    let (custom, endpoint, malformed) = match &parsed {
        None => (false, None, false),
        Some(None) => (true, None, true),
        Some(Some((h, _))) if h == ANTHROPIC_HOST => (false, None, false),
        Some(Some((h, p))) => (true, Some(format!("{h}:{p}")), false),
    };
    if base_origin == Origin::LoginShell {
        shell_only.push(ENV_BASE_URL);
    }

    let token_env = nonblank(env(ENV_AUTH_TOKEN)).is_some();
    let token_shell = !token_env && nonblank(shell(ENV_AUTH_TOKEN)).is_some();
    if token_shell {
        shell_only.push(ENV_AUTH_TOKEN);
    }
    let key_env = nonblank(env(ENV_API_KEY)).is_some();
    let key_shell = !key_env && nonblank(shell(ENV_API_KEY)).is_some();
    let (credential_var, credential_present, credential_origin) = if token_env {
        (ENV_AUTH_TOKEN, true, Origin::Environment)
    } else if key_env {
        (ENV_API_KEY, true, Origin::Environment)
    } else if key_shell {
        (ENV_API_KEY, true, Origin::LoginShell)
    } else {
        (ENV_API_KEY, false, Origin::Default)
    };
    EndpointReport {
        custom,
        endpoint,
        malformed,
        base_url_origin: base_origin,
        credential_var,
        credential_present,
        credential_origin,
        api_key_present: key_env || key_shell,
        shell_only,
    }
}

/// Values the login shell has for the endpoint variables, asked at most every 20 seconds.
/// Credentials come back as the marker `1` only.
fn shell_endpoint_vars() -> [Option<String>; 3] {
    static CACHE: Mutex<Option<(std::time::Instant, [Option<String>; 3])>> = Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, v)) = cache.as_ref() {
        if at.elapsed() < std::time::Duration::from_secs(20) {
            return v.clone();
        }
    }
    let mut vars = [None, None, None];
    if Path::new("/bin/zsh").is_file() {
        let script = format!(
            r#"source ~/.zshrc >/dev/null 2>&1; printf '%s\0%s\0%s' "${ENV_BASE_URL}" "${{{ENV_AUTH_TOKEN}:+1}}" "${{{ENV_API_KEY}:+1}}""#
        );
        if let Some(out) = Command::new("/bin/zsh")
            .args(["-lc", &script])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
        {
            let text = String::from_utf8_lossy(&out.stdout).into_owned();
            for (slot, part) in vars.iter_mut().zip(text.split('\0')) {
                *slot = Some(part.trim().to_string()).filter(|p| !p.is_empty());
            }
        }
    }
    *cache = Some((std::time::Instant::now(), vars.clone()));
    vars
}

/// The effective endpoint report for this machine. Blocks briefly the first time (login shell).
pub fn endpoint_report() -> EndpointReport {
    // Credentials from this process are reduced to a marker before the report code sees them.
    let env = |name: &str| {
        let v = std::env::var_os(name)?.to_string_lossy().trim().to_string();
        if v.is_empty() {
            return None;
        }
        Some(if name == ENV_BASE_URL { v } else { "1".to_string() })
    };
    let shell = |name: &str| {
        let [base, token, key] = shell_endpoint_vars();
        match name {
            ENV_BASE_URL => base,
            ENV_AUTH_TOKEN => token,
            ENV_API_KEY => key.or_else(|| helper_key().map(|_| "1".to_string())),
            _ => None,
        }
    };
    endpoint_report_with(&env, &shell)
}

/// `host:port` and its source, e.g. `localhost:11434（来自 ANTHROPIC_BASE_URL）`, for messages.
fn describe(r: &EndpointReport) -> String {
    let source = match r.base_url_origin {
        crate::prefs::Origin::LoginShell => format!("登录 shell 的 {ENV_BASE_URL}"),
        _ => ENV_BASE_URL.to_string(),
    };
    match &r.endpoint {
        Some(e) => format!("{e}（来自 {source}）"),
        None => format!("无法解析的地址（来自 {source}）"),
    }
}

/// For a helper failure of kind `connection`: `message` plus the endpoint it tried and the
/// variable that sets it, when a custom endpoint is configured; unchanged otherwise.
pub fn with_endpoint_note(message: &str, r: &EndpointReport) -> String {
    if !r.custom {
        return message.to_string();
    }
    format!("{message}\n连接失败：当前使用自定义接口 {}。请确认该服务正在运行，或取消设置 {ENV_BASE_URL} 以使用 Anthropic 官方接口。", describe(r))
}

/// How the reachability check ended.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reachability {
    /// `reachable`, `refused`, `timedOut`, `unresolved`, `unusable` (no host to try) or `error`.
    pub state: &'static str,
    /// `host:port` that was tried.
    pub endpoint: Option<String>,
    pub detail: String,
}

/// TCP connect to `host:port` with a timeout; no bytes are sent.
pub fn probe(host: &str, port: u16, timeout: std::time::Duration) -> Reachability {
    use std::io::ErrorKind;
    use std::net::{TcpStream, ToSocketAddrs};
    let target = format!("{host}:{port}");
    let mk = |state: &'static str, detail: &str| Reachability { state, endpoint: Some(target.clone()), detail: detail.to_string() };
    let addrs: Vec<_> = match (host.trim_matches(['[', ']']), port).to_socket_addrs() {
        Ok(a) => a.collect(),
        Err(_) => return mk("unresolved", "找不到这个主机名"),
    };
    let mut last = mk("unresolved", "找不到这个主机名");
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, timeout) {
            Ok(_) => return mk("reachable", "可以连上（只做了 TCP 连接，没有发送任何内容）"),
            Err(e) => {
                last = match e.kind() {
                    ErrorKind::ConnectionRefused => mk("refused", "连接被拒绝：该端口没有服务在监听"),
                    ErrorKind::TimedOut | ErrorKind::WouldBlock => mk("timedOut", "连接超时"),
                    _ => mk("error", "无法连接"),
                }
            }
        }
    }
    last
}

/// Reachability of the configured endpoint (Anthropic's own when none is set).
pub fn check_reachability(r: &EndpointReport, timeout: std::time::Duration) -> Reachability {
    if r.malformed {
        return Reachability { state: "unusable", endpoint: None, detail: format!("{ENV_BASE_URL} 不是有效的 http(s) 地址") };
    }
    match &r.endpoint {
        Some(e) => match e.rsplit_once(':').and_then(|(h, p)| Some((h, p.parse::<u16>().ok()?))) {
            Some((h, p)) => probe(h, p, timeout),
            None => Reachability { state: "unusable", endpoint: None, detail: "没有可连接的地址".into() },
        },
        None => probe(ANTHROPIC_HOST, 443, timeout),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::Origin;

    const TOKEN: &str = "tok-fake-secret-value-111";
    const KEY: &str = "sk-fake-secret-value-222";

    fn lookup(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let pairs: Vec<(String, String)> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        move |n: &str| pairs.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone())
    }

    #[test]
    fn the_report_is_table_driven_and_never_holds_a_secret() {
        struct Case {
            name: &'static str,
            env: Vec<(&'static str, &'static str)>,
            shell: Vec<(&'static str, &'static str)>,
            custom: bool,
            endpoint: Option<&'static str>,
            malformed: bool,
            var: &'static str,
            present: bool,
            shell_only: Vec<&'static str>,
        }
        let cases = [
            Case { name: "unset, nothing", env: vec![], shell: vec![], custom: false, endpoint: None, malformed: false, var: ENV_API_KEY, present: false, shell_only: vec![] },
            Case { name: "unset, key", env: vec![(ENV_API_KEY, KEY)], shell: vec![], custom: false, endpoint: None, malformed: false, var: ENV_API_KEY, present: true, shell_only: vec![] },
            Case { name: "anthropic url", env: vec![(ENV_BASE_URL, "https://api.anthropic.com"), (ENV_API_KEY, KEY)], shell: vec![], custom: false, endpoint: None, malformed: false, var: ENV_API_KEY, present: true, shell_only: vec![] },
            Case { name: "custom with token", env: vec![(ENV_BASE_URL, "http://localhost:11434/v1?x=1"), (ENV_AUTH_TOKEN, TOKEN), (ENV_API_KEY, KEY)], shell: vec![], custom: true, endpoint: Some("localhost:11434"), malformed: false, var: ENV_AUTH_TOKEN, present: true, shell_only: vec![] },
            Case { name: "custom without credential", env: vec![(ENV_BASE_URL, "https://proxy.example.com")], shell: vec![], custom: true, endpoint: Some("proxy.example.com:443"), malformed: false, var: ENV_API_KEY, present: false, shell_only: vec![] },
            Case { name: "user info is dropped", env: vec![(ENV_BASE_URL, "http://user:hunter2@10.0.0.5:8080/")], shell: vec![], custom: true, endpoint: Some("10.0.0.5:8080"), malformed: false, var: ENV_API_KEY, present: false, shell_only: vec![] },
            Case { name: "ipv6", env: vec![(ENV_BASE_URL, "http://[::1]:9000")], shell: vec![], custom: true, endpoint: Some("[::1]:9000"), malformed: false, var: ENV_API_KEY, present: false, shell_only: vec![] },
            Case { name: "malformed", env: vec![(ENV_BASE_URL, "localhost:11434 sk-leak")], shell: vec![(ENV_API_KEY, KEY)], custom: true, endpoint: None, malformed: true, var: ENV_API_KEY, present: true, shell_only: vec![] },
            Case { name: "wrong scheme", env: vec![(ENV_BASE_URL, "ftp://example.com")], shell: vec![], custom: true, endpoint: None, malformed: true, var: ENV_API_KEY, present: false, shell_only: vec![] },
            Case { name: "shell only url and token", env: vec![(ENV_API_KEY, KEY)], shell: vec![(ENV_BASE_URL, "http://localhost:4000"), (ENV_AUTH_TOKEN, TOKEN)], custom: true, endpoint: Some("localhost:4000"), malformed: false, var: ENV_API_KEY, present: true, shell_only: vec![ENV_BASE_URL, ENV_AUTH_TOKEN] },
        ];
        for c in cases {
            let r = endpoint_report_with(&lookup(&c.env), &lookup(&c.shell));
            assert_eq!(r.custom, c.custom, "{}", c.name);
            assert_eq!(r.endpoint.as_deref(), c.endpoint, "{}", c.name);
            assert_eq!(r.malformed, c.malformed, "{}", c.name);
            assert_eq!(r.credential_var, c.var, "{}", c.name);
            assert_eq!(r.credential_present, c.present, "{}", c.name);
            assert_eq!(r.shell_only, c.shell_only, "{}", c.name);
            let outputs = [
                serde_json::to_string(&r).unwrap(),
                format!("{r:?}"),
                with_endpoint_note("could not reach the API", &r),
                serde_json::to_string(&check_reachability(&r, std::time::Duration::from_millis(1))).unwrap_or_default(),
            ];
            for out in outputs {
                for secret in [TOKEN, KEY, "hunter2", "sk-leak"] {
                    assert!(!out.contains(secret), "{}: {secret} leaked into {out}", c.name);
                }
            }
        }
    }

    #[test]
    fn the_note_names_the_endpoint_only_for_a_custom_one() {
        let custom = endpoint_report_with(&lookup(&[(ENV_BASE_URL, "http://localhost:11434")]), &lookup(&[]));
        let note = with_endpoint_note("could not reach the API: x", &custom);
        assert!(note.contains("localhost:11434") && note.contains("ANTHROPIC_BASE_URL"));
        let shell = endpoint_report_with(&lookup(&[]), &lookup(&[(ENV_BASE_URL, "http://localhost:11434")]));
        assert!(with_endpoint_note("m", &shell).contains("登录 shell 的 ANTHROPIC_BASE_URL"));
        let default = endpoint_report_with(&lookup(&[]), &lookup(&[]));
        assert_eq!(with_endpoint_note("m", &default), "m");
        assert_eq!(custom.base_url_origin, Origin::Environment);
    }

    #[test]
    fn reachability_tells_a_listener_from_a_closed_port() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let t = std::time::Duration::from_secs(2);
        let up = probe("127.0.0.1", port, t);
        assert_eq!((up.state, up.endpoint.as_deref()), ("reachable", Some(format!("127.0.0.1:{port}").as_str())));
        drop(listener);
        assert_eq!(probe("127.0.0.1", port, t).state, "refused");
        // Through the report: the configured address is what is tried.
        let r = endpoint_report_with(&lookup(&[(ENV_BASE_URL, &format!("http://127.0.0.1:{port}"))]), &lookup(&[]));
        assert_eq!(check_reachability(&r, t).state, "refused");
        let bad = endpoint_report_with(&lookup(&[(ENV_BASE_URL, "nonsense")]), &lookup(&[]));
        assert_eq!(check_reachability(&bad, t).state, "unusable");
        // A non-routable address times out (or is unreachable on a machine without a route).
        let slow = probe("10.255.255.1", 9, std::time::Duration::from_millis(200));
        assert!(matches!(slow.state, "timedOut" | "error"), "{slow:?}");
    }

    #[test]
    fn the_key_is_scrubbed_and_never_debug_printed() {
        assert_eq!(scrub("a sk-fake-test-value-000 b", Some("sk-fake-test-value-000")), "a [api key removed] b");
        assert_eq!(scrub("short secrets are left", Some("ab")), "short secrets are left");
        let key = HelperKey::FromShell("sk-fake-test-value-000".into());
        assert!(!format!("{key:?}").contains("sk-fake"));
        let mut helper = LlmHelper::locate(Some(Path::new("/bin/sh"))).unwrap();
        key.give_to(&mut helper);
        assert_eq!(helper.env.names(), [ENV_API_KEY]);
        assert!(!format!("{helper:?}").contains("sk-fake"));
        let mut inherited = LlmHelper::locate(Some(Path::new("/bin/sh"))).unwrap();
        HelperKey::Inherited.give_to(&mut inherited);
        assert!(inherited.env.is_empty() && HelperKey::Inherited.secret().is_none());
    }
}
