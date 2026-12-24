//! Another AI service than Anthropic's for every AI feature (the preference `apiEndpoint: other`):
//! any that speaks the OpenAI-compatible chat API, with a model the user names. The address and
//! the model are preferences; the key is kept in the system's keychain (macOS Keychain, Windows
//! Credential Manager), one per service, so a key only ever goes to the service it was entered
//! for. `VIMMER_AI_API_KEY` in the environment stands in when none was entered. The key never
//! enters the settings file, a log, an event or an error.

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::Mutex;

use serde::Serialize;
use serde_json::{json, Value};
use vimmer_storyboard::generate::{LlmHelper, ENV_AI_BASE_URL, ENV_AI_KEY, ENV_AI_MODEL};

use crate::api_key::{parse_endpoint, scrub, ENV_AUTH_TOKEN, ENV_BASE_URL};
use crate::prefs::{Origin, Preferences};

/// The service in use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    pub base_url: String,
    pub model: String,
}

impl Service {
    /// `host:port`: what the key is filed under and what messages show.
    pub fn endpoint(&self) -> String {
        endpoint_of(&self.base_url).unwrap_or_default()
    }

    /// The service in `p`; `None` when the address or the model is missing.
    pub fn of(p: &Preferences) -> Option<Self> {
        Some(Self {
            base_url: clean_base_url(p.ai_base_url.as_deref()?).ok()?,
            model: p.ai_model.as_deref().map(str::trim).filter(|m| !m.is_empty())?.to_string(),
        })
    }
}

fn endpoint_of(base_url: &str) -> Option<String> {
    parse_endpoint(base_url).map(|(h, p)| format!("{h}:{p}"))
}

/// On this computer or the local network: no key is needed and plain http is fine.
fn is_local(host: &str) -> bool {
    let h = host.trim_matches(['[', ']']);
    if h == "localhost" || h.ends_with(".localhost") || h.ends_with(".local") {
        return true;
    }
    match h.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private(),
        Ok(std::net::IpAddr::V6(ip)) => ip.is_loopback(),
        Err(_) => false,
    }
}

/// The address as it is used: no trailing slash, and without the `/chat/completions` that
/// services' own examples often end with.
pub fn clean_base_url(raw: &str) -> Result<String, String> {
    let url = raw.trim().trim_end_matches('/');
    let url = url.strip_suffix("/chat/completions").unwrap_or(url).trim_end_matches('/');
    let bad = || "The AI service's address must look like https://api.example.com/v1.".to_string();
    let (host, _) = parse_endpoint(url).ok_or_else(bad)?;
    if url.contains(['?', '#', '@']) || url.chars().any(char::is_whitespace) {
        return Err(bad());
    }
    if !is_local(&host) && !url.to_ascii_lowercase().starts_with("https://") {
        return Err(format!("{host} is not on this computer or network, so its address must start with https:// (the key would travel unprotected)."));
    }
    Ok(url.to_string())
}

// ---- The key ------------------------------------------------------------------------------------

/// Keys read from or written to the keychain this session: the keychain may ask the user each
/// time it is read.
static KEYS: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

/// Tests never touch the real keychain: only what they put in [`KEYS`] exists.
mod keychain {
    const SERVICE: &str = "Vimmer Studio AI key";

    fn entry(account: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(SERVICE, account).map_err(|e| format!("The system keychain cannot be used: {e}"))
    }
    pub fn read(account: &str) -> Result<Option<String>, String> {
        if cfg!(test) {
            return Ok(None);
        }
        match entry(account)?.get_password() {
            Ok(k) => Ok(Some(k)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(format!("The key could not be read from the system keychain: {e}")),
        }
    }
    pub fn write(account: &str, key: &str) -> Result<(), String> {
        if cfg!(test) {
            return Ok(());
        }
        entry(account)?.set_password(key).map_err(|e| format!("The key could not be saved in the system keychain: {e}"))
    }
    pub fn delete(account: &str) -> Result<(), String> {
        if cfg!(test) {
            return Ok(());
        }
        match entry(account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("The key could not be removed from the system keychain: {e}")),
        }
    }
}

fn stored_key(endpoint: &str) -> Result<Option<String>, String> {
    let mut keys = KEYS.lock().unwrap_or_else(|e| e.into_inner());
    let keys = keys.get_or_insert_with(HashMap::new);
    if let Some(k) = keys.get(endpoint) {
        return Ok(Some(k.clone()));
    }
    let found = keychain::read(endpoint)?;
    if let Some(k) = &found {
        keys.insert(endpoint.to_string(), k.clone());
    }
    Ok(found)
}

/// Saves the key of the service at `base_url`; a blank one removes it.
fn store_key(base_url: &str, key: &str) -> Result<(), String> {
    let url = clean_base_url(base_url)?;
    let endpoint = endpoint_of(&url).unwrap_or_default();
    let key = key.trim();
    if key.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("The key has a space or a line break in it; copy it again.".into());
    }
    let mut keys = KEYS.lock().unwrap_or_else(|e| e.into_inner());
    let keys = keys.get_or_insert_with(HashMap::new);
    if key.is_empty() {
        keychain::delete(&endpoint)?;
        keys.remove(&endpoint);
    } else {
        keychain::write(&endpoint, key)?;
        keys.insert(endpoint, key.to_string());
    }
    Ok(())
}

/// The folder of every text sent to an AI, each kept by the helper before it goes
/// (`keep_sent` in generate_storyboard.py): it may be the only copy of what someone wrote.
fn sent_dir(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
    use tauri::Manager;
    Ok(app.path().app_data_dir().map_err(|e| format!("No data folder: {e}"))?.join("sent-to-ai"))
}

pub fn keep_sent_texts(app: &tauri::AppHandle) {
    if let Ok(dir) = sent_dir(app) {
        std::env::set_var("VIMMER_SENT_DIR", dir);
    }
}

/// Shows that folder in the Finder or Explorer.
#[tauri::command]
pub fn reveal_sent_texts(app: tauri::AppHandle) -> Result<(), String> {
    let dir = sent_dir(&app)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    // The newest one, so that the folder opens on it; the folder itself while it is empty.
    let newest = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "txt")).max();
    crate::platform::reveal(&newest.unwrap_or(dir))
}

/// fal.ai (Kling, Seedance, pictures: `drama.rs`). Not an AI service of the preferences, and only
/// the key entered for it is ever used: never `VIMMER_AI_API_KEY`, which is another service's.
const FAL_URL: &str = "https://queue.fal.run";

pub fn fal_key() -> Result<Option<String>, String> {
    stored_key(&endpoint_of(FAL_URL).unwrap_or_default())
}

pub fn set_fal_key(key: &str) -> Result<(), String> {
    store_key(FAL_URL, key)
}

/// The key for a service and where it is from ([`Origin::Preference`]: entered in the app).
fn key_for(endpoint: &str) -> Result<Option<(String, Origin)>, String> {
    let nonblank = |v: Option<String>| v.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    let stored = stored_key(endpoint);
    if let Ok(Some(k)) = stored {
        return Ok(Some((k, Origin::Preference)));
    }
    // Tests do not depend on this machine's environment (and start no login shell).
    if cfg!(test) {
        return stored.map(|_| None);
    }
    if let Some(k) = nonblank(std::env::var(ENV_AI_KEY).ok()) {
        return Ok(Some((k, Origin::Environment)));
    }
    if let Some(k) = nonblank(crate::render::shell_var(ENV_AI_KEY)) {
        return Ok(Some((k, Origin::LoginShell)));
    }
    stored.map(|_| None)
}

/// Whether a service has a key (never the key itself).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyState {
    /// `host:port` the key belongs to.
    pub endpoint: String,
    pub present: bool,
    pub origin: Origin,
    /// False on this computer and the local network (e.g. Ollama).
    pub needed: bool,
    /// Why the keychain could not be read.
    pub problem: Option<String>,
}

pub fn key_state(base_url: &str) -> Result<KeyState, String> {
    let url = clean_base_url(base_url)?;
    let (host, port) = parse_endpoint(&url).ok_or("no host")?;
    let endpoint = format!("{host}:{port}");
    let (found, problem) = match key_for(&endpoint) {
        Ok(f) => (f, None),
        Err(e) => (None, Some(e)),
    };
    Ok(KeyState {
        present: found.is_some(),
        origin: found.map_or(Origin::Default, |(_, o)| o),
        needed: !is_local(&host),
        problem,
        endpoint,
    })
}

// ---- What the helpers get -------------------------------------------------------------------------

/// The service with its key, ready to be used.
#[derive(Clone, PartialEq)]
pub struct Access {
    pub service: Service,
    pub key: Option<String>,
}

impl Access {
    /// Points a helper process at this service. Anthropic's variables are taken away: they are
    /// of no use there.
    pub fn give_to(&self, helper: &mut LlmHelper) {
        for name in [ENV_BASE_URL, ENV_AUTH_TOKEN, vimmer_storyboard::generate::ENV_API_KEY] {
            helper.env.remove(name);
        }
        helper.env.set(ENV_AI_BASE_URL, self.service.base_url.clone());
        helper.env.set(ENV_AI_MODEL, self.service.model.clone());
        match &self.key {
            Some(k) => helper.env.set(ENV_AI_KEY, k.clone()),
            None => helper.env.remove(ENV_AI_KEY),
        }
    }
}

/// Access to the service in the preferences, or what is missing.
pub fn access(p: &Preferences) -> Result<Access, String> {
    let service = Service::of(p).ok_or("Choose an AI service and a model in Preferences, under AI service.")?;
    access_to(service)
}

fn access_to(service: Service) -> Result<Access, String> {
    let endpoint = service.endpoint();
    let key = key_for(&endpoint)?.map(|(k, _)| k);
    let local = parse_endpoint(&service.base_url).is_some_and(|(h, _)| is_local(&h));
    if key.is_none() && !local {
        return Err(format!("There is no API key for {endpoint}. Enter it in Preferences, under AI service."));
    }
    Ok(Access { service, key })
}

// ---- Commands -------------------------------------------------------------------------------------

/// Runs `openai_compat.py --check` / `--models` for a service that may not be saved yet.
fn ask(base_url: &str, model: &str, what: &str) -> Result<Value, String> {
    let access = access_to(Service { base_url: clean_base_url(base_url)?, model: model.trim().to_string() })?;
    let mut helper = crate::prefs::llm_helper()?;
    helper.install_files().map_err(|e| format!("Could not write the AI helper's files: {e}"))?;
    access.give_to(&mut helper);
    let out = helper
        .compat_command(what)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Could not run {}: {e}", helper.python.display()))?;
    let text = scrub(&String::from_utf8_lossy(&out.stdout), access.key.as_deref());
    let reply: Value = serde_json::from_str(text.trim()).map_err(|_| {
        let err = scrub(&String::from_utf8_lossy(&out.stderr), access.key.as_deref());
        format!("The AI helper failed: {}", err.lines().last().unwrap_or("no output"))
    })?;
    if reply["ok"] == json!(true) {
        return Ok(reply);
    }
    Err(reply["error"]["message"].as_str().unwrap_or("The AI service did not answer.").to_string())
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| format!("The AI service check stopped: {e}"))?
}

#[tauri::command]
pub async fn ai_key_state(base_url: String) -> Result<KeyState, String> {
    blocking(move || key_state(&base_url)).await
}

/// Saves (or, blank, removes) the key of the service at `base_url` in the system keychain.
#[tauri::command]
pub async fn ai_set_key(base_url: String, key: String) -> Result<KeyState, String> {
    blocking(move || {
        store_key(&base_url, &key)?;
        key_state(&base_url)
    })
    .await
}

/// One tiny real request; answers with the model's name as the service gives it.
#[tauri::command]
pub async fn ai_test(base_url: String, model: String) -> Result<String, String> {
    if model.trim().is_empty() {
        return Err("Enter a model name first.".into());
    }
    blocking(move || Ok(ask(&base_url, &model, "--check")?["model"].as_str().unwrap_or(&model).to_string())).await
}

/// The model names the service lists.
#[tauri::command]
pub async fn ai_models(base_url: String) -> Result<Vec<String>, String> {
    blocking(move || {
        let reply = ask(&base_url, "", "--models")?;
        Ok(reply["models"].as_array().into_iter().flatten().filter_map(|m| m.as_str().map(str::to_string)).collect())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_tidied_and_checked() {
        for (raw, want) in [
            (" https://api.deepseek.com/v1/ ", "https://api.deepseek.com/v1"),
            ("https://api.openai.com/v1/chat/completions", "https://api.openai.com/v1"),
            ("http://localhost:11434/v1", "http://localhost:11434/v1"),
            ("http://192.168.1.5:8000/v1", "http://192.168.1.5:8000/v1"),
        ] {
            assert_eq!(clean_base_url(raw).as_deref(), Ok(want));
        }
        for bad in ["", "api.openai.com/v1", "ftp://a.com", "http://api.openai.com/v1", "https://u:p@a.com/v1", "https://a.com/v1?key=1", "http://10.evil.com/v1"] {
            assert!(clean_base_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_key_goes_only_to_the_service_it_was_entered_for() {
        let service = |host: &str| Service { base_url: format!("https://{host}/v1"), model: "m".into() };
        store_key("https://one.example/v1", " key-for-one-123 ").unwrap();
        let one = access_to(service("one.example")).unwrap();
        assert_eq!(one.key.as_deref(), Some("key-for-one-123"));
        assert!(access_to(service("two.example")).is_err_and(|e| e.contains("two.example")));
        assert!(store_key("https://one.example/v1", "a b").is_err());

        let mut helper = LlmHelper { python: "/x".into(), dir: "/x".into(), env: Default::default() };
        one.give_to(&mut helper);
        assert_eq!(helper.env.names(), [ENV_AI_BASE_URL, ENV_AI_MODEL, ENV_AI_KEY]);
        assert!(helper.env.removed().contains(&"ANTHROPIC_API_KEY"));
        assert_eq!(helper.other_model().as_deref(), Some("m"));
        assert!(!format!("{helper:?}").contains("key-for-one"));

        let state = key_state("https://one.example/v1").unwrap();
        assert_eq!((state.present, state.origin, state.needed), (true, Origin::Preference, true));
        store_key("https://one.example/v1", "").unwrap();
        assert!(!key_state("https://one.example/v1").unwrap().present);
    }

    #[test]
    fn a_service_on_this_computer_needs_no_key() {
        let ollama = Service { base_url: "http://localhost:11434/v1".into(), model: "qwen3".into() };
        assert!(access_to(ollama).is_ok());
        assert!(!key_state("http://localhost:11434/v1").unwrap().needed);
        assert!(access(&Preferences::default()).is_err());
    }
}
