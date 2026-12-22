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

use vimmer_storyboard::generate::{LlmHelper, ENV_AI_BASE_URL, ENV_AI_KEY, ENV_AI_MODEL, ENV_API_KEY};

#[cfg(not(windows))]
pub const NO_KEY_MESSAGE: &str =
    "ANTHROPIC_API_KEY was not found. Set ANTHROPIC_API_KEY in ~/.zshrc (export ANTHROPIC_API_KEY=...), then try again.";
/// Windows: the user's environment variables, which the app reads again without a restart.
#[cfg(windows)]
pub const NO_KEY_MESSAGE: &str =
    "ANTHROPIC_API_KEY was not found. Set ANTHROPIC_API_KEY in Windows' environment variables (or run `setx ANTHROPIC_API_KEY ...` in a terminal), then try again.";

/// Why no AI can be asked, for the service in the preferences.
pub fn no_key_message() -> String {
    if crate::prefs::api_endpoint() == EndpointMode::Other {
        if let Err(why) = crate::ai_service::access(&crate::prefs::current()) {
            return why;
        }
    }
    NO_KEY_MESSAGE.to_string()
}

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
    /// Another AI service, with its address and model (see `ai_service.rs`).
    Other(crate::ai_service::Access),
}

impl HelperKey {
    /// The key the caller must scrub from its messages (`None` when inherited: this module
    /// never holds that value).
    pub fn secret(&self) -> Option<&str> {
        match self {
            HelperKey::Inherited => None,
            HelperKey::FromShell(k) => Some(k),
            HelperKey::Other(a) => a.key.as_deref(),
        }
    }

    /// Hands the key to the helper process only. Launch sites call [`prepare_helper`], which
    /// also applies the endpoint preference.
    fn give_to(&self, helper: &mut LlmHelper) {
        match self {
            HelperKey::Inherited => {}
            HelperKey::FromShell(key) => helper.env.set(ENV_API_KEY, key.clone()),
            HelperKey::Other(access) => access.give_to(helper),
        }
    }
}

// No `Debug` that could print the value.
impl std::fmt::Debug for HelperKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            HelperKey::Inherited => "Inherited",
            HelperKey::FromShell(_) => "FromShell(..)",
            HelperKey::Other(_) => "Other(..)",
        })
    }
}

/// The key for the helper, or `None` when neither this process nor the login shell has it.
///
/// This process's key wins, with one exception: when requests go to Anthropic and that key does
/// not look like an Anthropic key while the login shell's does, the shell's is used. A terminal
/// opened before `~/.zshrc` was edited (and the app started from it) still carries the old value;
/// without this the app would keep sending it until that terminal is closed.
pub fn helper_key() -> Option<HelperKey> {
    let mode = crate::prefs::api_endpoint();
    if mode == EndpointMode::Other {
        return crate::ai_service::access(&crate::prefs::current()).ok().map(HelperKey::Other);
    }
    let to_anthropic = mode == EndpointMode::Anthropic;
    let env_key = std::env::var(ENV_API_KEY).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    if let Some(k) = &env_key {
        if !to_anthropic || looks_like_anthropic(k) {
            return Some(HelperKey::Inherited);
        }
    }
    let mut cached = SHELL_KEY.lock().unwrap_or_else(|e| e.into_inner());
    // Read again while what is remembered would not work, so an edit to ~/.zshrc is picked up.
    if cached.as_deref().is_none_or(|k| to_anthropic && !looks_like_anthropic(k)) {
        *cached = read_key_from_shell();
    }
    choose_key(env_key.is_some(), cached.clone(), to_anthropic)
}

fn looks_like_anthropic(key: &str) -> bool {
    key.starts_with("sk-ant-")
}

/// Which key to use once this process's key (if any) was found not to look like Anthropic's (or
/// there is none): the shell's when it helps, else the inherited one, else the shell's as it is.
fn choose_key(env_has_key: bool, shell: Option<String>, to_anthropic: bool) -> Option<HelperKey> {
    match shell {
        Some(k) if !env_has_key || (to_anthropic && looks_like_anthropic(&k)) => Some(HelperKey::FromShell(k)),
        _ if env_has_key => Some(HelperKey::Inherited),
        other => other.map(HelperKey::FromShell),
    }
}


/// `$ANTHROPIC_API_KEY` as a login shell that has read `~/.zshrc` sees it. Only stdout is read;
/// nothing is logged.
fn read_key_from_shell() -> Option<String> {
    shell_var(ENV_API_KEY)
}

/// `$name` (letters, digits and `_` only) as a login shell that has read `~/.zshrc` sees it, for
/// keys the app was not started with. Only stdout is read; nothing is logged.
pub fn shell_var(name: &str) -> Option<String> {
    if cfg!(windows) {
        return crate::platform::user_var(name);
    }
    if !Path::new("/bin/zsh").is_file() || name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    let script = format!(r#"source ~/.zshrc >/dev/null 2>&1; printf %s "${name}""#);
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
// `ANTHROPIC_API_KEY` when it is set (docs/P3-1-素材理解-报告.md 7.4). The preference "接口地址"
// ([`EndpointMode`], default `anthropic`) decides whether the helpers see those two variables:
// with `anthropic` they are removed from every helper's environment ([`prepare_helper`]), so the
// SDK talks to api.anthropic.com with `ANTHROPIC_API_KEY` however the app was started; with
// `environment` the helpers inherit them as before. The CLI is not affected: it never calls this.
// Credential variables are looked at for presence (and, for the key-format hint, a fixed prefix)
// only; their values never enter a report.

pub const ENV_BASE_URL: &str = "ANTHROPIC_BASE_URL";
pub const ENV_AUTH_TOKEN: &str = "ANTHROPIC_AUTH_TOKEN";
const ANTHROPIC_HOST: &str = "api.anthropic.com";
/// What every Anthropic API key starts with. Only this prefix is ever compared.
const ANTHROPIC_KEY_PREFIX: &str = "sk-ant-";

/// The preference "接口地址 API endpoint".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EndpointMode {
    /// Anthropic's own API with `ANTHROPIC_API_KEY`; `ANTHROPIC_BASE_URL` and
    /// `ANTHROPIC_AUTH_TOKEN` never reach a helper. The default.
    #[default]
    Anthropic,
    /// Whatever the app's environment says (the behaviour before the preference existed).
    Environment,
    /// Another AI service with a model of the user's choice (`ai_service.rs`).
    Other,
}

impl EndpointMode {
    pub const ALL: [EndpointMode; 3] = [EndpointMode::Anthropic, EndpointMode::Environment, EndpointMode::Other];

    pub fn as_str(self) -> &'static str {
        match self {
            EndpointMode::Anthropic => "anthropic",
            EndpointMode::Environment => "environment",
            EndpointMode::Other => "other",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.as_str() == s.trim())
    }
}

const AI_VARS: [&str; 3] = [ENV_AI_BASE_URL, ENV_AI_MODEL, ENV_AI_KEY];

/// Applies the endpoint preference to a helper: with `anthropic`, `ANTHROPIC_BASE_URL` and
/// `ANTHROPIC_AUTH_TOKEN` are removed from the child's environment (inherited values included);
/// with `environment`, they stay. In both, Claude answers: the variables that choose another
/// service are for the command line, the app has its preference. With `other`, the key brought
/// everything ([`crate::ai_service::Access::give_to`]).
pub fn apply_endpoint(helper: &mut LlmHelper, mode: EndpointMode) {
    if mode == EndpointMode::Other {
        return;
    }
    for name in AI_VARS {
        helper.env.remove(name);
    }
    if mode == EndpointMode::Anthropic {
        helper.env.remove(ENV_BASE_URL);
        helper.env.remove(ENV_AUTH_TOKEN);
    }
}

/// Readies a helper for launch: the key (when it came from the login shell) and the endpoint
/// preference. EVERY desktop place that starts a helper calls this (generate + illustrate,
/// assistant, media analysis, cut from media).
pub fn prepare_helper(key: &HelperKey, helper: &mut LlmHelper) {
    prepare_helper_with(key, helper, crate::prefs::api_endpoint());
}

pub fn prepare_helper_with(key: &HelperKey, helper: &mut LlmHelper, mode: EndpointMode) {
    key.give_to(helper);
    apply_endpoint(helper, mode);
}

/// A credential reduced to what the report may know: `sk-ant-` when it starts with Anthropic's
/// prefix, else `1`. The value itself goes no further.
fn credential_marker(value: &str) -> String {
    if value.trim().starts_with(ANTHROPIC_KEY_PREFIX) { ANTHROPIC_KEY_PREFIX } else { "1" }.to_string()
}

/// What the helpers will talk to. Serialised for the editor; contains no secret value.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EndpointReport {
    /// The preference this report was made for.
    pub mode: EndpointMode,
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
    /// With `anthropic`: the variables set in the environment (or the login shell) that the
    /// helpers do not get (a non-Anthropic `ANTHROPIC_BASE_URL`, `ANTHROPIC_AUTH_TOKEN`).
    pub ignored: Vec<&'static str>,
    /// A sentence about `ignored`, for the status line; `None` when nothing is ignored.
    pub note: Option<String>,
    /// The endpoint is Anthropic's and the credential that will be used does not start with
    /// `sk-ant-`: it probably belongs to another service. Only the prefix was compared.
    pub key_looks_wrong: bool,
    /// With `other`: the model every AI feature uses.
    pub model: Option<String>,
}

/// The report with `other`: the service in the preferences and whether its key is there.
fn other_report(p: &crate::prefs::Preferences) -> EndpointReport {
    let state = p.ai_base_url.as_deref().and_then(|u| crate::ai_service::key_state(u).ok());
    let present = state.as_ref().is_some_and(|s| s.present || !s.needed);
    EndpointReport {
        mode: EndpointMode::Other,
        custom: true,
        malformed: state.is_none(),
        base_url_origin: crate::prefs::Origin::Preference,
        credential_var: ENV_AI_KEY,
        credential_present: present,
        credential_origin: state.as_ref().map_or(crate::prefs::Origin::Default, |s| s.origin),
        api_key_present: present,
        shell_only: Vec::new(),
        ignored: Vec::new(),
        note: state.as_ref().and_then(|s| s.problem.clone()),
        key_looks_wrong: false,
        model: crate::ai_service::Service::of(p).map(|s| s.model),
        endpoint: state.map(|s| s.endpoint),
    }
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
    mode: EndpointMode,
    env: &dyn Fn(&str) -> Option<String>,
    shell: &dyn Fn(&str) -> Option<String>,
) -> EndpointReport {
    use crate::prefs::Origin;
    let nonblank = |v: Option<String>| v.filter(|v| !v.trim().is_empty());
    let looks_anthropic = |v: &str| v.trim().starts_with(ANTHROPIC_KEY_PREFIX);
    if mode == EndpointMode::Anthropic {
        return anthropic_report(env, shell);
    }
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

    let token_value = nonblank(env(ENV_AUTH_TOKEN));
    let token_env = token_value.is_some();
    let token_shell = !token_env && nonblank(shell(ENV_AUTH_TOKEN)).is_some();
    if token_shell {
        shell_only.push(ENV_AUTH_TOKEN);
    }
    let key_env_value = nonblank(env(ENV_API_KEY));
    let key_env = key_env_value.is_some();
    let key_shell_value = if key_env { None } else { nonblank(shell(ENV_API_KEY)) };
    let key_shell = key_shell_value.is_some();
    let (credential_var, credential_present, credential_origin) = if token_env {
        (ENV_AUTH_TOKEN, true, Origin::Environment)
    } else if key_env {
        (ENV_API_KEY, true, Origin::Environment)
    } else if key_shell {
        (ENV_API_KEY, true, Origin::LoginShell)
    } else {
        (ENV_API_KEY, false, Origin::Default)
    };
    let used = token_value.or(key_env_value).or(key_shell_value);
    let key_looks_wrong = !custom && used.as_deref().is_some_and(|v| !looks_anthropic(v));
    EndpointReport {
        mode,
        ignored: Vec::new(),
        note: None,
        key_looks_wrong,
        custom,
        endpoint,
        malformed,
        base_url_origin: base_origin,
        credential_var,
        credential_present,
        credential_origin,
        api_key_present: key_env || key_shell,
        shell_only,
        model: None,
    }
}

/// The report with `anthropic`: the official endpoint and `ANTHROPIC_API_KEY`; a custom base URL
/// or an auth token found in the environment is listed as ignored.
fn anthropic_report(env: &dyn Fn(&str) -> Option<String>, shell: &dyn Fn(&str) -> Option<String>) -> EndpointReport {
    use crate::prefs::Origin;
    let nonblank = |v: Option<String>| v.filter(|v| !v.trim().is_empty());
    let mut ignored = Vec::new();
    let mut parts = Vec::new();
    if let Some(base) = nonblank(env(ENV_BASE_URL)).or_else(|| nonblank(shell(ENV_BASE_URL))) {
        match parse_endpoint(&base) {
            Some((h, _)) if h == ANTHROPIC_HOST => {}
            Some((h, p)) => {
                ignored.push(ENV_BASE_URL);
                parts.push(format!("{ENV_BASE_URL} ({h}:{p})"));
            }
            None => {
                ignored.push(ENV_BASE_URL);
                parts.push(format!("{ENV_BASE_URL} (unparseable address)"));
            }
        }
    }
    if nonblank(env(ENV_AUTH_TOKEN)).or_else(|| nonblank(shell(ENV_AUTH_TOKEN))).is_some() {
        ignored.push(ENV_AUTH_TOKEN);
        parts.push(ENV_AUTH_TOKEN.to_string());
    }
    let note = (!parts.is_empty()).then(|| {
        format!("Ignored {} from the environment; requests go to Anthropic's own endpoint ({ANTHROPIC_HOST}) using {ENV_API_KEY}.", parts.join(" and "))
    });
    let (key, origin) = match nonblank(env(ENV_API_KEY)) {
        Some(k) => (Some(k), Origin::Environment),
        None => match nonblank(shell(ENV_API_KEY)) {
            Some(k) => (Some(k), Origin::LoginShell),
            None => (None, Origin::Default),
        },
    };
    let present = key.is_some();
    EndpointReport {
        mode: EndpointMode::Anthropic,
        custom: false,
        endpoint: None,
        malformed: false,
        base_url_origin: Origin::Default,
        credential_var: ENV_API_KEY,
        credential_present: present,
        credential_origin: origin,
        api_key_present: present,
        shell_only: Vec::new(),
        ignored,
        note,
        key_looks_wrong: key.as_deref().is_some_and(|k| !k.trim().starts_with(ANTHROPIC_KEY_PREFIX)),
        model: None,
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
    if cfg!(windows) {
        let set = |n: &str| crate::platform::user_var(n).map(|_| "1".to_string());
        vars = [crate::platform::user_var(ENV_BASE_URL), set(ENV_AUTH_TOKEN), set(ENV_API_KEY)];
    } else if Path::new("/bin/zsh").is_file() {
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

/// The effective endpoint report for this machine, for the current preference. Blocks briefly
/// the first time (login shell).
pub fn endpoint_report() -> EndpointReport {
    endpoint_report_for(crate::prefs::api_endpoint())
}

pub fn endpoint_report_for(mode: EndpointMode) -> EndpointReport {
    if mode == EndpointMode::Other {
        return other_report(&crate::prefs::current());
    }
    // The key the helper will really get: when this process's key is passed over for the login
    // shell's (see `helper_key`), the report must describe the shell's, not the stale one.
    let from_shell = matches!(helper_key(), Some(HelperKey::FromShell(_)));
    // Credentials from this process are reduced to a marker before the report code sees them.
    let env = |name: &str| {
        if name == ENV_API_KEY && from_shell {
            return None;
        }
        let v = std::env::var_os(name)?.to_string_lossy().trim().to_string();
        if v.is_empty() {
            return None;
        }
        Some(if name == ENV_BASE_URL { v } else { credential_marker(&v) })
    };
    let shell = |name: &str| {
        let [base, token, key] = shell_endpoint_vars();
        match name {
            ENV_BASE_URL => base,
            ENV_AUTH_TOKEN => token,
            // The key the helper would get from the shell (its prefix only); the shell's own
            // marker when this process holds no copy.
            ENV_API_KEY => match helper_key() {
                Some(HelperKey::FromShell(k)) => Some(credential_marker(&k)),
                Some(HelperKey::Inherited) => key,
                _ => None,
            },
            _ => None,
        }
    };
    endpoint_report_with(mode, &env, &shell)
}

/// `host:port` and its source, e.g. `localhost:11434 (from ANTHROPIC_BASE_URL)`, for messages.
fn describe(r: &EndpointReport) -> String {
    let source = match r.base_url_origin {
        crate::prefs::Origin::LoginShell => format!("{ENV_BASE_URL} from the login shell"),
        _ => ENV_BASE_URL.to_string(),
    };
    match &r.endpoint {
        Some(e) => format!("{e} (from {source})"),
        None => format!("unparseable address (from {source})"),
    }
}

/// For a helper failure of kind `connection`: `message` plus the endpoint it tried and the
/// variable that sets it, when a custom endpoint is configured; unchanged otherwise.
pub fn with_endpoint_note(message: &str, r: &EndpointReport) -> String {
    if !r.custom {
        return message.to_string();
    }
    if r.mode == EndpointMode::Other {
        return format!("{message}\nThe AI service in Preferences could not be reached ({}). Check its address, or that the program is running if it is on this computer.", r.endpoint.as_deref().unwrap_or("no valid address"));
    }
    format!("{message}\nConnection failed: a custom endpoint is in use ({}). Make sure that service is running, or unset {ENV_BASE_URL} to use Anthropic's own endpoint.", describe(r))
}

/// For a rejected key (`auth`): `message` plus a hint when the key does not look like an
/// Anthropic key; unchanged otherwise.
pub fn with_key_note(message: &str, r: &EndpointReport) -> String {
    if !r.key_looks_wrong {
        return message.to_string();
    }
    format!("{message}\n{}", key_format_hint(r))
}

/// "The key does not look like an Anthropic key" (no part of the key).
pub fn key_format_hint(r: &EndpointReport) -> String {
    format!(
        "{} does not look like an Anthropic key (Anthropic keys start with {ANTHROPIC_KEY_PREFIX}); it may be a key for another service.",
        r.credential_var
    )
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
        Err(_) => return mk("unresolved", "Host name not found"),
    };
    let mut last = mk("unresolved", "Host name not found");
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, timeout) {
            Ok(_) => return mk("reachable", "Reachable (only a TCP connection was made; nothing was sent)"),
            Err(e) => {
                last = match e.kind() {
                    ErrorKind::ConnectionRefused => mk("refused", "Connection refused: nothing is listening on that port"),
                    ErrorKind::TimedOut | ErrorKind::WouldBlock => mk("timedOut", "Connection timed out"),
                    _ => mk("error", "Could not connect"),
                }
            }
        }
    }
    last
}

/// Reachability of the configured endpoint (Anthropic's own when none is set).
pub fn check_reachability(r: &EndpointReport, timeout: std::time::Duration) -> Reachability {
    match reachability_target(r) {
        Ok((h, p)) => probe(&h, p, timeout),
        Err(unusable) => unusable,
    }
}

/// The host and port the check tries: the effective endpoint (Anthropic's with `anthropic`).
fn reachability_target(r: &EndpointReport) -> Result<(String, u16), Reachability> {
    if r.malformed {
        let what = if r.mode == EndpointMode::Other { "The AI service's address" } else { ENV_BASE_URL };
        return Err(Reachability { state: "unusable", endpoint: None, detail: format!("{what} is not a valid http(s) address") });
    }
    match &r.endpoint {
        Some(e) => match e.rsplit_once(':').and_then(|(h, p)| Some((h, p.parse::<u16>().ok()?))) {
            Some((h, p)) => Ok((h.to_string(), p)),
            None => Err(Reachability { state: "unusable", endpoint: None, detail: "No address to connect to".into() }),
        },
        None => Ok((ANTHROPIC_HOST.to_string(), 443)),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_stale_key_in_this_process_gives_way_to_a_real_one_in_the_shell() {
        let real = || Some("sk-ant-fake-for-test".to_string());
        let other = || Some("other-service-fake".to_string());
        // The process has a key that is not Anthropic's; the shell has a real one: the shell's.
        assert!(matches!(choose_key(true, real(), true), Some(HelperKey::FromShell(_))));
        // Neither looks right, or the shell has none: the inherited one, as before.
        assert_eq!(choose_key(true, other(), true), Some(HelperKey::Inherited));
        assert_eq!(choose_key(true, None, true), Some(HelperKey::Inherited));
        // Following the environment, the process's key is never replaced.
        assert_eq!(choose_key(true, real(), false), Some(HelperKey::Inherited));
        // No key in the process: the shell's, whatever it is.
        assert!(matches!(choose_key(false, other(), true), Some(HelperKey::FromShell(_))));
        assert_eq!(choose_key(false, None, true), None);
    }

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
            let r = endpoint_report_with(EndpointMode::Environment, &lookup(&c.env), &lookup(&c.shell));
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
        let custom = endpoint_report_with(EndpointMode::Environment, &lookup(&[(ENV_BASE_URL, "http://localhost:11434")]), &lookup(&[]));
        let note = with_endpoint_note("could not reach the API: x", &custom);
        assert!(note.contains("localhost:11434") && note.contains("ANTHROPIC_BASE_URL"));
        let shell = endpoint_report_with(EndpointMode::Environment, &lookup(&[]), &lookup(&[(ENV_BASE_URL, "http://localhost:11434")]));
        assert!(with_endpoint_note("m", &shell).contains("ANTHROPIC_BASE_URL from the login shell"));
        let default = endpoint_report_with(EndpointMode::Environment, &lookup(&[]), &lookup(&[]));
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
        let r = endpoint_report_with(EndpointMode::Environment, &lookup(&[(ENV_BASE_URL, &format!("http://127.0.0.1:{port}"))]), &lookup(&[]));
        assert_eq!(check_reachability(&r, t).state, "refused");
        let bad = endpoint_report_with(EndpointMode::Environment, &lookup(&[(ENV_BASE_URL, "nonsense")]), &lookup(&[]));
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
        prepare_helper_with(&key, &mut helper, EndpointMode::Environment);
        assert_eq!(helper.env.names(), [ENV_API_KEY]);
        assert!(!format!("{helper:?}").contains("sk-fake"));
        let mut inherited = LlmHelper::locate(Some(Path::new("/bin/sh"))).unwrap();
        prepare_helper_with(&HelperKey::Inherited, &mut inherited, EndpointMode::Environment);
        assert!(inherited.env.names().is_empty() && HelperKey::Inherited.secret().is_none());
        assert_eq!(inherited.env.removed(), AI_VARS, "the app chooses the service, not its environment");
        // With `anthropic` (the default) the two variables are removed, the key still given.
        let mut official = LlmHelper::locate(Some(Path::new("/bin/sh"))).unwrap();
        prepare_helper_with(&key, &mut official, EndpointMode::Anthropic);
        assert_eq!(official.env.names(), [ENV_API_KEY]);
        assert_eq!(official.env.removed(), [&AI_VARS[..], &[ENV_BASE_URL, ENV_AUTH_TOKEN]].concat());
        assert!(!format!("{official:?}").contains("sk-fake"));
    }

    #[test]
    fn with_anthropic_the_report_names_the_official_endpoint_and_what_it_ignores() {
        struct Case {
            name: &'static str,
            env: Vec<(&'static str, &'static str)>,
            shell: Vec<(&'static str, &'static str)>,
            present: bool,
            origin: Origin,
            ignored: Vec<&'static str>,
            note: Option<&'static str>,
            looks_wrong: bool,
        }
        const ANT: &str = "sk-ant-fake-secret-value-333";
        let cases = [
            Case { name: "nothing", env: vec![], shell: vec![], present: false, origin: Origin::Default, ignored: vec![], note: None, looks_wrong: false },
            Case { name: "anthropic key", env: vec![(ENV_API_KEY, ANT)], shell: vec![], present: true, origin: Origin::Environment, ignored: vec![], note: None, looks_wrong: false },
            Case {
                name: "the owner's shell: local base url and a token",
                env: vec![(ENV_BASE_URL, "http://localhost:11434"), (ENV_AUTH_TOKEN, TOKEN), (ENV_API_KEY, ANT)],
                shell: vec![],
                present: true,
                origin: Origin::Environment,
                ignored: vec![ENV_BASE_URL, ENV_AUTH_TOKEN],
                note: Some("Ignored ANTHROPIC_BASE_URL (localhost:11434) and ANTHROPIC_AUTH_TOKEN"),
                looks_wrong: false,
            },
            Case {
                name: "finder launch: the same only in the login shell, key from the shell",
                env: vec![],
                shell: vec![(ENV_BASE_URL, "http://localhost:11434/v1"), (ENV_AUTH_TOKEN, "1"), (ENV_API_KEY, ANT)],
                present: true,
                origin: Origin::LoginShell,
                ignored: vec![ENV_BASE_URL, ENV_AUTH_TOKEN],
                note: Some("ANTHROPIC_BASE_URL (localhost:11434)"),
                looks_wrong: false,
            },
            Case { name: "anthropic base url is not ignored", env: vec![(ENV_BASE_URL, "https://api.anthropic.com/"), (ENV_API_KEY, ANT)], shell: vec![], present: true, origin: Origin::Environment, ignored: vec![], note: None, looks_wrong: false },
            Case { name: "token only", env: vec![(ENV_AUTH_TOKEN, TOKEN)], shell: vec![], present: false, origin: Origin::Default, ignored: vec![ENV_AUTH_TOKEN], note: Some("Ignored ANTHROPIC_AUTH_TOKEN"), looks_wrong: false },
            Case { name: "malformed base url", env: vec![(ENV_BASE_URL, "localhost:11434 sk-leak"), (ENV_API_KEY, ANT)], shell: vec![], present: true, origin: Origin::Environment, ignored: vec![ENV_BASE_URL], note: Some("unparseable address"), looks_wrong: false },
            Case { name: "a key of another service", env: vec![(ENV_API_KEY, KEY)], shell: vec![], present: true, origin: Origin::Environment, ignored: vec![], note: None, looks_wrong: true },
            Case { name: "a key of another service from the shell", env: vec![], shell: vec![(ENV_API_KEY, KEY)], present: true, origin: Origin::LoginShell, ignored: vec![], note: None, looks_wrong: true },
        ];
        for c in cases {
            let r = endpoint_report_with(EndpointMode::Anthropic, &lookup(&c.env), &lookup(&c.shell));
            assert_eq!(r.mode, EndpointMode::Anthropic, "{}", c.name);
            assert!(!r.custom && r.endpoint.is_none() && !r.malformed, "{}: the endpoint is Anthropic's", c.name);
            assert_eq!(r.credential_var, ENV_API_KEY, "{}", c.name);
            assert_eq!((r.credential_present, r.api_key_present), (c.present, c.present), "{}", c.name);
            assert_eq!(r.credential_origin, c.origin, "{}", c.name);
            assert_eq!(r.ignored, c.ignored, "{}", c.name);
            assert!(r.shell_only.is_empty(), "{}", c.name);
            match c.note {
                Some(want) => assert!(r.note.as_deref().is_some_and(|n| n.contains(want) && n.contains("api.anthropic.com")), "{}: {:?}", c.name, r.note),
                None => assert_eq!(r.note, None, "{}", c.name),
            }
            assert_eq!(r.key_looks_wrong, c.looks_wrong, "{}", c.name);
            assert_eq!(with_key_note("rejected", &r) != "rejected", c.looks_wrong, "{}", c.name);
            // The reachability test goes to Anthropic, whatever the environment says.
            assert_eq!(reachability_target(&r).unwrap(), (ANTHROPIC_HOST.to_string(), 443), "{}", c.name);
            assert_eq!(with_endpoint_note("m", &r), "m", "{}", c.name);
            let outputs = [serde_json::to_string(&r).unwrap(), format!("{r:?}"), with_key_note("rejected", &r), key_format_hint(&r)];
            for out in outputs {
                for secret in [TOKEN, KEY, ANT, "fake-secret", "sk-leak"] {
                    assert!(!out.contains(secret), "{}: {secret} leaked into {out}", c.name);
                }
            }
        }
    }

    #[test]
    fn the_key_format_hint_compares_the_prefix_for_the_official_endpoint_only() {
        const ANT: &str = "sk-ant-fake-secret-value-444";
        // (mode, env, looks wrong)
        type Case = (EndpointMode, Vec<(&'static str, &'static str)>, bool);
        let cases: [Case; 9] = [
            (EndpointMode::Anthropic, vec![(ENV_API_KEY, ANT)], false),
            (EndpointMode::Anthropic, vec![(ENV_API_KEY, KEY)], true),
            (EndpointMode::Anthropic, vec![(ENV_API_KEY, "  sk-ant-fake-padded  ")], false),
            (EndpointMode::Anthropic, vec![], false),
            // The token is ignored with `anthropic`: the key decides.
            (EndpointMode::Anthropic, vec![(ENV_AUTH_TOKEN, ANT), (ENV_API_KEY, KEY)], true),
            (EndpointMode::Environment, vec![(ENV_API_KEY, KEY)], true),
            // With `environment` the token is what is used.
            (EndpointMode::Environment, vec![(ENV_AUTH_TOKEN, TOKEN), (ENV_API_KEY, ANT)], true),
            (EndpointMode::Environment, vec![(ENV_AUTH_TOKEN, ANT), (ENV_API_KEY, KEY)], false),
            // A custom endpoint takes any credential.
            (EndpointMode::Environment, vec![(ENV_BASE_URL, "http://localhost:11434"), (ENV_AUTH_TOKEN, TOKEN), (ENV_API_KEY, KEY)], false),
        ];
        for (i, (mode, env, wrong)) in cases.into_iter().enumerate() {
            let r = endpoint_report_with(mode, &lookup(&env), &lookup(&[]));
            assert_eq!(r.key_looks_wrong, wrong, "case {i}");
            if wrong {
                let m = with_key_note("Claude rejected the API key", &r);
                assert!(m.contains("does not look like an Anthropic key") && m.contains(r.credential_var), "case {i}: {m}");
            }
            let all = format!("{} {r:?} {}", serde_json::to_string(&r).unwrap(), with_key_note("x", &r));
            for secret in [TOKEN, KEY, ANT, "fake-padded", "fake-secret"] {
                assert!(!all.contains(secret), "case {i}: {secret} leaked into {all}");
            }
        }
        // The marker the real lookup hands over holds the prefix at most.
        assert_eq!(credential_marker(ANT), "sk-ant-");
        assert_eq!(credential_marker(KEY), "1");
    }

    #[test]
    fn with_environment_the_report_is_as_before() {
        let env = lookup(&[(ENV_BASE_URL, "http://localhost:11434"), (ENV_AUTH_TOKEN, TOKEN), (ENV_API_KEY, KEY)]);
        let r = endpoint_report_with(EndpointMode::Environment, &env, &lookup(&[]));
        assert_eq!(r.mode, EndpointMode::Environment);
        assert_eq!((r.custom, r.endpoint.as_deref(), r.credential_var), (true, Some("localhost:11434"), ENV_AUTH_TOKEN));
        assert!(r.ignored.is_empty() && r.note.is_none() && !r.key_looks_wrong);
        assert_eq!(reachability_target(&r).unwrap(), ("localhost".to_string(), 11434));
        let json = serde_json::to_value(&r).unwrap();
        assert_eq!(json["mode"], "environment");
        let a = serde_json::to_value(endpoint_report_with(EndpointMode::Anthropic, &env, &lookup(&[]))).unwrap();
        assert_eq!((a["mode"].as_str(), a["custom"].as_bool(), a["credentialVar"].as_str()), (Some("anthropic"), Some(false), Some(ENV_API_KEY)));
        assert_eq!(a["ignored"], serde_json::json!([ENV_BASE_URL, ENV_AUTH_TOKEN]));
        assert_eq!(a["keyLooksWrong"], true);
        assert_eq!(EndpointMode::parse(" environment "), Some(EndpointMode::Environment));
        assert_eq!(EndpointMode::parse("anthropic"), Some(EndpointMode::Anthropic));
        assert_eq!(EndpointMode::parse("ollama"), None);
        assert_eq!(EndpointMode::default(), EndpointMode::Anthropic);
    }

    /// The parent process has all three variables (a terminal launch from the owner's shell):
    /// with `anthropic` the helper child sees only the key; with `environment`, all three. The
    /// test re-runs itself as a child process with those variables, so this process's own
    /// environment (shared with the other tests) is never changed.
    #[test]
    fn the_helper_child_sees_the_endpoint_variables_only_with_environment() {
        const CHILD: &str = "VIMMER_ENDPOINT_TEST_CHILD";
        const NAME: &str = "api_key::tests::the_helper_child_sees_the_endpoint_variables_only_with_environment";
        if std::env::var_os(CHILD).is_none() {
            let out = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", NAME, "--nocapture", "--test-threads=1"])
                .env(CHILD, "1")
                .env(ENV_BASE_URL, "http://localhost:11434")
                .env(ENV_AUTH_TOKEN, TOKEN)
                .env(ENV_API_KEY, KEY)
                .output()
                .unwrap();
            let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            assert!(out.status.success() && text.contains("1 passed"), "{text}");
            for secret in [TOKEN, KEY] {
                assert!(!text.contains(secret), "{secret} leaked into the test output");
            }
            return;
        }
        // In the child: this process has ANTHROPIC_BASE_URL, ANTHROPIC_AUTH_TOKEN and the key.
        let dir = std::env::temp_dir().join(format!("vimmer-endpoint-child-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("python");
        // Names and presence only: the fake helper never writes a value.
        std::fs::write(
            &script,
            "#!/bin/sh\n: > \"$VIMMER_FAKE_HELPER_OUT\"\nfor v in ANTHROPIC_BASE_URL ANTHROPIC_AUTH_TOKEN ANTHROPIC_API_KEY; do\n  eval \"isset=\\${$v+yes}\"\n  [ -n \"$isset\" ] && echo \"$v\" >> \"$VIMMER_FAKE_HELPER_OUT\"\ndone\nexit 0\n",
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let seen = dir.join("seen.txt");
        let request = dir.join("request.json");
        let cases = [
            (EndpointMode::Anthropic, vec![ENV_API_KEY]),
            (EndpointMode::Environment, vec![ENV_BASE_URL, ENV_AUTH_TOKEN, ENV_API_KEY]),
        ];
        for (mode, want) in cases {
            let mut helper = LlmHelper::locate(Some(&script)).unwrap();
            helper.env.set("VIMMER_FAKE_HELPER_OUT", seen.display().to_string());
            prepare_helper_with(&HelperKey::Inherited, &mut helper, mode);
            for (what, mut cmd) in [
                ("generate", helper.command(&request, None)),
                ("assistant", helper.edit_command(&request, None)),
                ("illustrate", helper.illustrate_command(&request, None)),
                ("cut from media", helper.cut_command(&request, None)),
                ("understanding", helper.understand_command(&request, None)),
            ] {
                let _ = std::fs::remove_file(&seen);
                let out = cmd.output().unwrap();
                assert!(out.status.success(), "{what}");
                let got = std::fs::read_to_string(&seen).unwrap();
                assert_eq!(got.lines().collect::<Vec<_>>(), want, "{mode:?} {what}");
                for secret in [TOKEN, KEY] {
                    assert!(!got.contains(secret) && !String::from_utf8_lossy(&out.stdout).contains(secret), "{what}");
                }
            }
        }
        // The preference's default (no preferences file in tests) is `anthropic`.
        let mut default = LlmHelper::locate(Some(&script)).unwrap();
        prepare_helper(&HelperKey::Inherited, &mut default);
        assert_eq!(default.env.removed(), [&AI_VARS[..], &[ENV_BASE_URL, ENV_AUTH_TOKEN]].concat());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
