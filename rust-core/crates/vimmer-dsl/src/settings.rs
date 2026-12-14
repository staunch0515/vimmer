//! Render settings that change what the video is (`timeline.settings`, design
//! `docs/P1-时间解析设计.md` B.4): the narration engine and default voices, and the generated
//! subtitles. They live in the timeline so the same project renders the same on another machine.
//! Machine choices (chunk length, job counts, tool paths) stay with each front end.
//!
//! Every field is optional and left out of the JSON when absent. A timeline without `settings`
//! renders exactly as before: each missing value falls back to the environment (`$VIMMER_TTS`
//! for the engine) and then to the built-in default.
//!
//! Precedence (design B.4, decision 7), applied by `vimmer_scheduler::RenderOptions`:
//! an explicit CLI flag > `settings` > the environment > the built-in default.
//!
//! ```json
//! "settings": {
//!   "tts": { "engine": "kokoro", "voices": { "zh": "zf_001", "en": "af_heart" } },
//!   "subtitles": { "auto": "on", "word_timing": true, "language": "zh" }
//! }
//! ```

use serde::{Deserialize, Serialize};

/// `timeline.settings`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// Narration: engine and default voices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tts: Option<TtsSettings>,
    /// Generated subtitles and their word timing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitles: Option<SubtitleSettings>,
}

/// A narration engine a timeline can ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineName {
    /// Local neural TTS (the built-in default).
    Kokoro,
    /// macOS `say`.
    Say,
    /// Azure neural voices (paid): every scene that names no voice speaks its language's Azure
    /// voice (`voices`, else Azure's default for the language).
    Azure,
}

impl EngineName {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Kokoro => "kokoro",
            Self::Say => "say",
            Self::Azure => "azure",
        }
    }
}

/// `settings.tts`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TtsSettings {
    /// Absent: `$VIMMER_TTS`, else Kokoro.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<EngineName>,
    /// The voice of a scene that names none, by the language of what it says. A scene's own
    /// `narration.voice` always wins. Absent (or a language left out): the built-in voice.
    #[serde(default, skip_serializing_if = "Voices::is_empty")]
    pub voices: Voices,
    /// Azure voices only: percent faster (10 = +10%), negative slower; absent or 0: the voice's
    /// own pace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate: Option<i32>,
}

/// Default voices by language (`zh`, `en`, `ja`: the languages narration tells apart). A voice
/// is used only by the engine it belongs to: a Kokoro voice (`zf_001`) under Kokoro, a `say`
/// voice (`Tingting`) under `say`; under the other engine the built-in default speaks instead.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Voices {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zh: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub en: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ja: Option<String>,
}

impl Voices {
    pub fn is_empty(&self) -> bool {
        self.zh.is_none() && self.en.is_none() && self.ja.is_none()
    }

    /// The voice for a language code (`zh`, `en`, `ja`), when set and not blank.
    pub fn get(&self, lang: &str) -> Option<&str> {
        match lang {
            "zh" => self.zh.as_deref(),
            "en" => self.en.as_deref(),
            "ja" => self.ja.as_deref(),
            _ => None,
        }
        .map(str::trim)
        .filter(|v| !v.is_empty())
    }

    /// The voice for a scene that names none and speaks language `lang` (`zh`, `en`, `ja`), when
    /// the engine that speaks it is Kokoro (`kokoro == true`) or `say`. A voice of the other
    /// engine is not used: the built-in voice speaks instead.
    pub fn for_engine(&self, lang: &str, kokoro: bool) -> Option<&str> {
        let voice = self.get(lang)?;
        // An Azure voice (paid) speaks under any engine.
        (azure_shaped(voice) || kokoro_shaped(voice) == kokoro).then_some(voice)
    }

    /// The voice for a scene that names none and speaks `lang` under the Azure engine: the
    /// language's voice when it is an Azure voice.
    pub fn for_azure(&self, lang: &str) -> Option<&str> {
        self.get(lang).filter(|v| azure_shaped(v))
    }

    /// `(language, voice)` for every voice set.
    pub fn entries(&self) -> impl Iterator<Item = (&'static str, &str)> {
        [("zh", &self.zh), ("en", &self.en), ("ja", &self.ja)]
            .into_iter()
            .filter_map(|(l, v)| v.as_deref().map(|v| (l, v)))
    }
}

/// Which narrated scenes get generated subtitle cues (the CLI's `--auto-subtitles`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoSubtitlesSetting {
    /// Only cues already in the timeline (they still get word timing). The default.
    Off,
    /// Narration that is not already on screen as text.
    On,
    /// Every narrated scene.
    All,
}

/// `settings.subtitles`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubtitleSettings {
    /// Absent: `off`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto: Option<AutoSubtitlesSetting>,
    /// Word-by-word timing from speech recognition. Absent: on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub word_timing: Option<bool>,
    /// Recognition language: a whisper code (`zh`, `en`, `ja` …) or `auto`. Absent: guessed from
    /// each scene's text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

/// True for a name shaped like an Azure voice (`ja-JP-NanamiNeural`): see
/// `vimmer_media::azure_tts::looks_like_azure_voice`, which this mirrors.
pub fn azure_shaped(voice: &str) -> bool {
    // A speaking style may follow a colon (`zh-CN-YunxiNeural:narration-relaxed`).
    let voice = voice.trim().split(':').next().unwrap_or("");
    let mut parts = voice.trim().splitn(3, '-');
    let (Some(lang), Some(region), Some(name)) = (parts.next(), parts.next(), parts.next()) else { return false };
    (2..=3).contains(&lang.len())
        && lang.chars().all(|c| c.is_ascii_lowercase())
        && (2..=4).contains(&region.len())
        && region.chars().all(|c| c.is_ascii_alphanumeric())
        && name.len() > 6
        && name.ends_with("Neural")
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// True for a name shaped like a Kokoro voice (`zf_001`, `af_heart`): a language letter, `f` or
/// `m`, `_`, then lowercase letters or digits. Same rule as `vimmer_media::looks_like_kokoro_voice`.
fn kokoro_shaped(voice: &str) -> bool {
    let b = voice.as_bytes();
    b.len() >= 4
        && b[0].is_ascii_lowercase()
        && matches!(b[1], b'f' | b'm')
        && b[2] == b'_'
        && b[3..]
            .iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

/// Kokoro voice letters per language (`z` Chinese, `j` Japanese, `a`/`b` English).
fn kokoro_speaks(lang: &str, voice: &str) -> bool {
    match lang {
        "zh" => voice.starts_with('z'),
        "ja" => voice.starts_with('j'),
        "en" => voice.starts_with('a') || voice.starts_with('b'),
        _ => false,
    }
}

impl Settings {
    /// What is wrong with these settings, in words (empty: nothing). Unknown engines and modes
    /// are already refused when the JSON is read.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(tts) = &self.tts {
            for (lang, voice) in tts.voices.entries() {
                let v = voice.trim();
                if v.is_empty() {
                    out.push(format!(
                        "settings.tts.voices.{lang} is empty; leave it out for the built-in voice"
                    ));
                } else if kokoro_shaped(v) && !kokoro_speaks(lang, v) {
                    out.push(format!(
                        "settings.tts.voices.{lang} is `{v}`, a Kokoro voice of another language"
                    ));
                } else if azure_shaped(v) && !v.starts_with(&format!("{lang}-")) {
                    out.push(format!(
                        "settings.tts.voices.{lang} is `{v}`, an Azure voice of another language"
                    ));
                }
            }
        }
        if let Some(subs) = &self.subtitles {
            if let Some(lang) = &subs.language {
                let l = lang.trim();
                if l.is_empty() {
                    out.push(
                        "settings.subtitles.language is empty; leave it out to guess the language from each scene's text"
                            .into(),
                    );
                } else if l != "auto"
                    && !(l.len() <= 8 && l.chars().all(|c| c.is_ascii_lowercase() || c == '-'))
                {
                    out.push(format!(
                        "settings.subtitles.language `{l}` is not a recognition language code (zh, en, ja … or auto)"
                    ));
                }
            }
        }
        out
    }

    /// The default voice for a scene that names none (see [`Voices::for_engine`]).
    pub fn default_voice(&self, lang: &str, kokoro: bool) -> Option<&str> {
        self.tts.as_ref()?.voices.for_engine(lang, kokoro)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn absent_parts_are_not_written() {
        let s: Settings = serde_json::from_value(json!({})).unwrap();
        assert_eq!(s, Settings::default());
        assert_eq!(serde_json::to_string(&s).unwrap(), "{}");
        let s: Settings = serde_json::from_value(json!({ "tts": { "engine": "say" } })).unwrap();
        assert_eq!(
            serde_json::to_string(&s).unwrap(),
            r#"{"tts":{"engine":"say"}}"#
        );
        let full = json!({
            "tts": { "engine": "kokoro", "voices": { "zh": "zf_001", "en": "af_heart" } },
            "subtitles": { "auto": "on", "word_timing": false, "language": "zh" }
        });
        let s: Settings = serde_json::from_value(full.clone()).unwrap();
        assert_eq!(serde_json::to_value(&s).unwrap(), full);
        assert!(s.problems().is_empty());
    }

    #[test]
    fn unknown_values_are_refused_when_read() {
        for bad in [
            json!({ "tts": { "engine": "espeak" } }),
            json!({ "subtitles": { "auto": "yes" } }),
            json!({ "subtitles": { "word_timing": "on" } }),
            json!({ "tts": { "voices": { "fr": "ff_siwis" } } }),
        ] {
            assert!(
                serde_json::from_value::<Settings>(bad.clone()).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn problems_name_the_field() {
        let s: Settings = serde_json::from_value(json!({
            "tts": { "voices": { "zh": "af_heart", "en": " ", "ja": "Kyoko" } },
            "subtitles": { "language": "Chinese" }
        }))
        .unwrap();
        let p = s.problems();
        assert_eq!(p.len(), 3, "{p:?}");
        assert!(p[0].contains("voices.zh") && p[0].contains("another language"));
        assert!(p[1].contains("voices.en is empty"));
        assert!(p[2].contains("`Chinese`"));
        let ok: Settings =
            serde_json::from_value(json!({ "subtitles": { "language": "auto" } })).unwrap();
        assert!(ok.problems().is_empty());
    }

    #[test]
    fn an_azure_default_voice_speaks_under_any_engine() {
        let v = Voices { ja: Some("ja-JP-NanamiNeural".into()), zh: Some("ja-JP-KeitaNeural".into()), en: None };
        assert_eq!((v.for_engine("ja", true), v.for_engine("ja", false)), (Some("ja-JP-NanamiNeural"), Some("ja-JP-NanamiNeural")));
        let s = Settings { tts: Some(TtsSettings { engine: None, voices: v, rate: None }), ..Settings::default() };
        assert_eq!(s.problems(), ["settings.tts.voices.zh is `ja-JP-KeitaNeural`, an Azure voice of another language"]);
        assert!(azure_shaped("zh-CN-XiaoxiaoNeural") && !azure_shaped("zf_001") && !azure_shaped("Kyoko"));
    }

    #[test]
    fn a_default_voice_is_used_only_by_its_engine() {
        let s: Settings = serde_json::from_value(json!({
            "tts": { "voices": { "zh": "zm_010", "en": "Samantha" } }
        }))
        .unwrap();
        assert_eq!(s.default_voice("zh", true), Some("zm_010"));
        assert_eq!(s.default_voice("zh", false), None);
        assert_eq!(s.default_voice("en", false), Some("Samantha"));
        assert_eq!(s.default_voice("en", true), None);
        assert_eq!(s.default_voice("ja", true), None);
        assert_eq!(Settings::default().default_voice("zh", true), None);
    }
}
