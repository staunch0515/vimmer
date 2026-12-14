//! Paid voices (Azure neural voices, `vimmer_media::azure_tts`) in the desktop app: whether a key
//! is set, the voices offered, and what a render or a "Listen" would cost before it is asked for.
//!
//! - **Key**: `AZURE_SPEECH_KEY` and `AZURE_SPEECH_REGION`, from this process's environment or the
//!   login shell (`~/.zshrc`), like the Anthropic key ([`crate::api_key::shell_var`]). Memory only;
//!   handed to the scheduler's config, which gives it to `curl` on stdin.
//! - **Cost first**: the editor asks [`paid_narration_estimate`] before a render or a "Listen"
//!   whose scenes use an Azure voice; it passes `allowPaidVoices` only after the user agreed.
//!   Background synthesis never makes a paid clip (`vimmer_scheduler::measure::narration_files`).

use std::sync::Mutex;

use serde::Serialize;
use tauri::{AppHandle, Manager};
use vimmer_dsl::VideoTimeline;
use vimmer_media::azure_tts::{self, AzureVoice, ENV_AZURE_KEY, ENV_AZURE_REGION};
use vimmer_scheduler::{paid_narration, AzureKey, PaidNarration};

use crate::render::{default_remotion_dir, scheduler_config, vimmer_env, PanelOptions};
use crate::studio::blocking;

/// Key and region read from the login shell (memory only; only a found pair is kept).
static SHELL_KEY: Mutex<Option<AzureKey>> = Mutex::new(None);

/// Azure's key and region: this process's environment, else the login shell's.
pub fn azure_key() -> Option<AzureKey> {
    if let Some(k) = AzureKey::from_env(&|n| std::env::var(n).ok()) {
        return Some(k);
    }
    if let Some(k) = SHELL_KEY.lock().ok().and_then(|g| g.clone()) {
        return Some(k);
    }
    let found = AzureKey::from_env(&crate::api_key::shell_var)?;
    if let Ok(mut g) = SHELL_KEY.lock() {
        *g = Some(found.clone());
    }
    Some(found)
}

/// What the editor shows about paid voices.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaidVoices {
    /// A key and a region are set.
    pub azure: bool,
    /// The region set (the key is never sent to the editor).
    pub region: Option<String>,
    pub voices: &'static [AzureVoice],
    pub usd_per_million_chars: f64,
    pub free_chars_per_month: u64,
    pub key_var: &'static str,
    pub region_var: &'static str,
}

#[tauri::command]
pub async fn paid_voices() -> Result<PaidVoices, String> {
    blocking(|| {
        let key = azure_key();
        Ok(PaidVoices {
            azure: key.is_some(),
            region: key.map(|k| k.region),
            voices: azure_tts::VOICES,
            usd_per_million_chars: azure_tts::USD_PER_MILLION_CHARS,
            free_chars_per_month: azure_tts::FREE_CHARS_PER_MONTH,
            key_var: ENV_AZURE_KEY,
            region_var: ENV_AZURE_REGION,
        })
    })
    .await
}

/// What a render (`scene_ids` missing) or a "Listen" of `scene_ids` would have to pay for: the
/// scenes whose Azure clip is not in the cache, their characters and the cost. Nothing is made.
#[tauri::command]
pub async fn paid_narration_estimate(app: AppHandle, timeline_json: String, scene_ids: Option<Vec<String>>, project_dir: Option<String>) -> Result<PaidNarration, String> {
    let work = app.path().app_cache_dir().map_err(|e| format!("No cache folder: {e}"))?.join("paid-estimate");
    blocking(move || estimate(&timeline_json, scene_ids.as_deref(), project_dir.as_deref(), work, &vimmer_env)).await
}

/// See [`paid_narration_estimate`]; the timeline is read as "Listen" and the render read it.
pub fn estimate(
    timeline_json: &str,
    scene_ids: Option<&[String]>,
    project_dir: Option<&str>,
    work: std::path::PathBuf,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<PaidNarration, String> {
    let mut timeline: VideoTimeline = serde_json::from_str(timeline_json).map_err(|e| format!("The timeline is not valid JSON: {e}"))?;
    crate::paths::resolve_ids_lenient(&mut timeline, project_dir.map(std::path::Path::new));
    let _ = vimmer_dsl::expand_templates(&mut timeline);
    let cfg = scheduler_config(&PanelOptions::default(), timeline.settings.as_ref(), env, work.clone(), work.join("unused.mp4"), default_remotion_dir())?;
    let only = scene_ids.filter(|ids| !ids.is_empty());
    Ok(paid_narration(&timeline, only, &cfg))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_render_with_an_azure_voice_is_estimated_before_it_pays() {
        let t = serde_json::json!({"fps": 30, "resolution": {"width": 1080, "height": 1920}, "subtitles": [],
            "settings": {"tts": {"voices": {"ja": "ja-JP-NanamiNeural"}}},
            "scenes": [
                {"id": "a", "duration_ms": 2000, "text": "家賃は九万円", "highlights": [], "image": null, "motion": "static", "audio": null, "narration": {}},
                {"id": "b", "duration_ms": 2000, "text": "Hello", "highlights": [], "image": null, "motion": "static", "audio": null, "narration": {"voice": "Samantha"}}]});
        let work = std::env::temp_dir().join(format!("vimmer-paid-{}", std::process::id()));
        let p = estimate(&t.to_string(), None, None, work.clone(), &|_| None).unwrap();
        assert_eq!((p.scenes.clone(), p.chars, p.voices.clone()), (vec!["a".to_string()], 11, vec!["ja-JP-NanamiNeural".to_string()]));
        // The app also reads the key from the login shell: missing only where this machine has none.
        assert_eq!(serde_json::to_value(&p).unwrap()["missingKey"], azure_key().is_none());
        let only_b = estimate(&t.to_string(), Some(&["b".to_string()]), None, work, &|_| None).unwrap();
        assert_eq!(only_b.chars, 0);
    }
}
