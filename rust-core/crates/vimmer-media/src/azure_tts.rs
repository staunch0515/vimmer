//! Azure neural voices: the paid narration engine (Microsoft Azure Speech, text to speech REST
//! API, <https://learn.microsoft.com/azure/ai-services/speech-service/rest-text-to-speech>).
//!
//! A scene is spoken by Azure when its voice is an Azure voice name (`ja-JP-NanamiNeural`), its
//! own or the timeline's default for its language (`settings.tts.voices`): see
//! [`crate::engine_for_voice`]. Everything else keeps Kokoro or `say`.
//!
//! **Money.** Azure bills by character, every character of the text sent, and each Chinese
//! character (kanji, hanzi) counts as two ([`billable_chars`]); neural voices cost
//! [`USD_PER_MILLION_CHARS`] pay-as-you-go, and a free (F0) resource includes
//! [`FREE_CHARS_PER_MONTH`] a month (Azure's pricing page, checked 2026-11). A clip is kept in the
//! narration cache by voice and text, so a render or a preview of the same line never pays twice;
//! what is not cached is paid only when the caller allows it (the scheduler's `allow_paid`).
//!
//! **Key.** `AZURE_SPEECH_KEY` and `AZURE_SPEECH_REGION` (the Speech resource's region, `japaneast`
//! …). The key is sent by the system's `curl` with its URL and headers on stdin (`-K -`), never on
//! a command line, and never appears in an error.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::speech::Speech;
use crate::MediaError;

pub const ENV_AZURE_KEY: &str = "AZURE_SPEECH_KEY";
pub const ENV_AZURE_REGION: &str = "AZURE_SPEECH_REGION";

/// Pay-as-you-go price of neural voices.
pub const USD_PER_MILLION_CHARS: f64 = 15.0;
/// What a free (F0) Speech resource includes each month.
pub const FREE_CHARS_PER_MONTH: u64 = 500_000;
/// The longest text one request may carry (Azure allows 10 minutes of audio per request; a
/// scene's line is far shorter).
pub const MAX_TEXT_CHARS: usize = 3000;

/// A voice and its speaking style: `zh-CN-XiaoxiaoNeural:cheerful` → (`zh-CN-XiaoxiaoNeural`,
/// `Some("cheerful")`). Without `:style`, the voice's own default way of speaking.
pub fn split_style(voice: &str) -> (&str, Option<&str>) {
    match voice.trim().split_once(':') {
        Some((name, style)) if !style.trim().is_empty() => (name.trim(), Some(style.trim())),
        Some((name, _)) => (name.trim(), None),
        None => (voice.trim(), None),
    }
}

/// Whether `voice` is an Azure voice name: `<language>-<REGION>-<Name>Neural`, as
/// `ja-JP-NanamiNeural`, `zh-CN-XiaoxiaoNeural`, `en-US-JennyMultilingualNeural`, with an
/// optional speaking style after a colon (`zh-CN-YunxiNeural:narration-relaxed`).
pub fn looks_like_azure_voice(voice: &str) -> bool {
    let (v, style) = split_style(voice);
    if style.is_some_and(|s| s.len() > 40 || !s.chars().all(|c| c.is_ascii_lowercase() || c == '-' || c == '_')) {
        return false;
    }
    let mut parts = v.splitn(3, '-');
    let (Some(lang), Some(region), Some(name)) = (parts.next(), parts.next(), parts.next()) else { return false };
    (2..=3).contains(&lang.len())
        && lang.chars().all(|c| c.is_ascii_lowercase())
        && (2..=4).contains(&region.len())
        && region.chars().all(|c| c.is_ascii_alphanumeric())
        && name.ends_with("Neural")
        && name.len() > "Neural".len()
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// The locale a voice speaks (`ja-JP` for `ja-JP-NanamiNeural`).
pub fn locale_of(voice: &str) -> String {
    split_style(voice).0.splitn(3, '-').take(2).collect::<Vec<_>>().join("-")
}

/// An Azure voice offered in the editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AzureVoice {
    pub id: &'static str,
    /// `ja`, `zh` or `en`: the languages narration tells apart.
    pub lang: &'static str,
    pub label: &'static str,
    pub gender: &'static str,
}

/// The voices the editor offers, a few per language, the default of each language first. Any
/// other Azure voice name works too (typed in a scene's voice field).
pub const VOICES: &[AzureVoice] = &[
    AzureVoice { id: "ja-JP-NanamiNeural", lang: "ja", label: "Nanami (七海)", gender: "female" },
    AzureVoice { id: "ja-JP-KeitaNeural", lang: "ja", label: "Keita (圭太)", gender: "male" },
    AzureVoice { id: "ja-JP-AoiNeural", lang: "ja", label: "Aoi (碧衣)", gender: "female" },
    AzureVoice { id: "ja-JP-DaichiNeural", lang: "ja", label: "Daichi (大智)", gender: "male" },
    AzureVoice { id: "zh-CN-XiaoxiaoNeural", lang: "zh", label: "Xiaoxiao (晓晓)", gender: "female" },
    AzureVoice { id: "zh-CN-YunxiNeural", lang: "zh", label: "Yunxi (云希)", gender: "male" },
    AzureVoice { id: "zh-CN-XiaoyiNeural", lang: "zh", label: "Xiaoyi (晓伊)", gender: "female" },
    AzureVoice { id: "zh-CN-YunjianNeural", lang: "zh", label: "Yunjian (云健)", gender: "male" },
    AzureVoice { id: "en-US-JennyNeural", lang: "en", label: "Jenny", gender: "female" },
    AzureVoice { id: "en-US-GuyNeural", lang: "en", label: "Guy", gender: "male" },
    AzureVoice { id: "en-US-AriaNeural", lang: "en", label: "Aria", gender: "female" },
    AzureVoice { id: "en-GB-RyanNeural", lang: "en", label: "Ryan (British)", gender: "male" },
];

/// The speaking styles of the offered voices (Azure's voice list, 2026-11), the ones that suit a
/// video's narration first. A voice not here speaks in its one way; Azure ignores a style a
/// voice does not have.
pub const STYLES: &[(&str, &[&str])] = &[
    ("ja-JP-NanamiNeural", &["cheerful", "chat", "customerservice"]),
    ("zh-CN-XiaoxiaoNeural", &["newscast", "cheerful", "friendly", "gentle", "affectionate", "calm", "excited", "lyrical", "poetry-reading", "assistant", "chat", "chat-casual", "customerservice", "serious", "sorry", "sad", "angry", "disgruntled", "fearful", "whispering"]),
    ("zh-CN-YunxiNeural", &["narration-relaxed", "newscast", "cheerful", "assistant", "chat", "serious", "embarrassed", "sad", "depressed", "angry", "disgruntled", "fearful"]),
    ("zh-CN-XiaoyiNeural", &["cheerful", "gentle", "affectionate", "serious", "embarrassed", "sad", "angry", "disgruntled", "fearful"]),
    ("zh-CN-YunjianNeural", &["documentary-narration", "narration-relaxed", "sports-commentary", "sports-commentary-excited", "cheerful", "serious", "sad", "depressed", "angry", "disgruntled"]),
    ("en-US-JennyNeural", &["newscast", "cheerful", "friendly", "excited", "hopeful", "assistant", "chat", "customerservice", "sad", "angry", "terrified", "shouting", "unfriendly", "whispering"]),
    ("en-US-GuyNeural", &["newscast", "cheerful", "friendly", "excited", "hopeful", "sad", "angry", "terrified", "shouting", "unfriendly", "whispering"]),
    ("en-US-AriaNeural", &["narration-professional", "newscast-formal", "newscast-casual", "cheerful", "friendly", "empathetic", "excited", "hopeful", "chat", "customerservice", "sad", "angry", "terrified", "shouting", "unfriendly", "whispering"]),
    ("en-GB-RyanNeural", &["cheerful", "chat"]),
];

/// The speaking styles of `voice` (its name, with or without a style); empty: unknown or none.
pub fn styles_of(voice: &str) -> &'static [&'static str] {
    let name = split_style(voice).0;
    STYLES.iter().find(|(v, _)| *v == name).map_or(&[], |(_, s)| s)
}

/// The default Azure voice of a language (`ja`, `zh`, `en`).
pub fn default_voice(lang: &str) -> &'static str {
    VOICES.iter().find(|v| v.lang == lang).map_or("en-US-JennyNeural", |v| v.id)
}

/// The characters Azure bills for `text`: every Unicode code point, a Chinese character (CJK
/// ideograph, kanji) counting as two.
pub fn billable_chars(text: &str) -> u64 {
    text.chars()
        .map(|c| if ('\u{4e00}'..='\u{9fff}').contains(&c) || ('\u{3400}'..='\u{4dbf}').contains(&c) || ('\u{f900}'..='\u{faff}').contains(&c) { 2 } else { 1 })
        .sum()
}

/// The pay-as-you-go price of `chars` billable characters, in US dollars.
pub fn cost_usd(chars: u64) -> f64 {
    chars as f64 * USD_PER_MILLION_CHARS / 1_000_000.0
}

fn escape_xml(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '&' => "&amp;".to_string(),
            '<' => "&lt;".to_string(),
            '>' => "&gt;".to_string(),
            '"' => "&quot;".to_string(),
            '\'' => "&apos;".to_string(),
            c => c.to_string(),
        })
        .collect()
}

/// The SSML for `text` in `voice` (with its style, if any) at `rate` percent faster (negative:
/// slower; 0: the voice's own pace).
pub fn ssml(text: &str, voice: &str, rate: i32) -> String {
    let (name, style) = split_style(voice);
    let mut inner = escape_xml(text.trim());
    if rate != 0 {
        inner = format!("<prosody rate=\"{}{rate}%\">{inner}</prosody>", if rate > 0 { "+" } else { "" });
    }
    if let Some(style) = style {
        inner = format!("<mstts:express-as style=\"{}\">{inner}</mstts:express-as>", escape_xml(style));
    }
    format!(
        "<speak version=\"1.0\" xmlns=\"http://www.w3.org/2001/10/synthesis\" xmlns:mstts=\"https://www.w3.org/2001/mstts\" xml:lang=\"{}\"><voice name=\"{}\">{inner}</voice></speak>",
        escape_xml(&locale_of(voice)),
        escape_xml(name),
    )
}

/// The slowest and fastest `rate` (percent).
pub const MIN_RATE: i32 = -50;
pub const MAX_RATE: i32 = 100;

/// Whether `region` is shaped like an Azure region name (`japaneast`, `eastus2`).
pub fn valid_region(region: &str) -> bool {
    !region.is_empty() && region.len() <= 40 && region.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

/// The output Azure is asked for: a WAV the rest of the pipeline reads as is.
pub const OUTPUT_FORMAT: &str = "riff-48khz-16bit-mono-pcm";

/// The curl config for one synthesis: URL and headers (the key among them), quoted for curl.
pub fn curl_config(region: &str, key: &str) -> String {
    let quote = |v: &str| format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\""));
    [
        format!("url = {}", quote(&format!("https://{region}.tts.speech.microsoft.com/cognitiveservices/v1"))),
        format!("header = {}", quote(&format!("Ocp-Apim-Subscription-Key: {key}"))),
        format!("header = {}", quote("Content-Type: application/ssml+xml")),
        format!("header = {}", quote(&format!("X-Microsoft-OutputFormat: {OUTPUT_FORMAT}"))),
        format!("header = {}", quote("User-Agent: vimmer")),
    ]
    .join("\n")
        + "\n"
}

/// Azure text to speech through `curl`.
#[derive(Clone)]
pub struct AzureSpeech {
    pub key: String,
    pub region: String,
    pub curl: PathBuf,
    /// Percent faster (negative: slower); 0: the voice's own pace.
    pub rate: i32,
}

impl std::fmt::Debug for AzureSpeech {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AzureSpeech").field("region", &self.region).field("key", &"[hidden]").finish()
    }
}

impl AzureSpeech {
    pub fn new(key: impl Into<String>, region: impl Into<String>) -> Self {
        Self { key: key.into(), region: region.into(), curl: PathBuf::from("curl"), rate: 0 }
    }

    /// `key` replaced in `text` (every message that leaves this module goes through here).
    fn scrub(&self, text: &str) -> String {
        if self.key.len() >= 8 {
            text.replace(&self.key, "[key removed]")
        } else {
            text.to_string()
        }
    }

    /// What an HTTP failure means to a user.
    fn explain(&self, why: &str) -> String {
        if why.contains("401") || why.contains("403") {
            format!("Azure did not accept the key in {ENV_AZURE_KEY} for region `{}` ({ENV_AZURE_REGION}).", self.region)
        } else if why.contains("429") {
            "Azure says too many requests for now (or the month's free characters are used up); try again later.".into()
        } else if why.contains("400") {
            "Azure could not read the request: is the voice name right?".into()
        } else {
            format!("Could not reach Azure Speech: {why}")
        }
    }
}

impl Speech for AzureSpeech {
    fn synthesize(&self, text: &str, voice: &str, out_wav: &Path) -> Result<(), MediaError> {
        if !valid_region(&self.region) {
            return Err(MediaError::Speech(format!("{ENV_AZURE_REGION} must be an Azure region name such as japaneast (it is `{}`)", self.region)));
        }
        if self.key.trim().is_empty() {
            return Err(MediaError::Speech(format!("an Azure voice needs {ENV_AZURE_KEY}")));
        }
        if !looks_like_azure_voice(voice) {
            return Err(MediaError::Speech(format!("`{voice}` is not an Azure voice name")));
        }
        if text.chars().count() > MAX_TEXT_CHARS {
            return Err(MediaError::Speech(format!("a spoken line longer than {MAX_TEXT_CHARS} characters")));
        }
        let body = out_wav.with_extension("ssml");
        std::fs::write(&body, ssml(text, voice, self.rate.clamp(MIN_RATE, MAX_RATE)))?;
        let part = out_wav.with_extension("part.wav");
        let mut tries = 0;
        let result = loop {
            tries += 1;
            let mut child = Command::new(&self.curl)
                .args(["-sS", "-f", "--max-time", "120", "--proto", "=https", "-K", "-", "--data-binary"])
                .arg(format!("@{}", body.display()))
                .arg("-o")
                .arg(&part)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()?;
            child.stdin.take().ok_or_else(|| MediaError::Speech("curl has no input".into()))?.write_all(curl_config(&self.region, &self.key).as_bytes())?;
            let out = child.wait_with_output()?;
            if out.status.success() {
                break Ok(());
            }
            let why = self.scrub(String::from_utf8_lossy(&out.stderr).trim());
            // Too many requests: once more after a pause.
            if why.contains("429") && tries < 2 {
                std::thread::sleep(std::time::Duration::from_secs(3));
                continue;
            }
            break Err(MediaError::Speech(self.explain(&why)));
        };
        let _ = std::fs::remove_file(&body);
        result?;
        let len = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        if len <= 44 {
            let _ = std::fs::remove_file(&part);
            return Err(MediaError::Speech("Azure sent no audio".into()));
        }
        std::fs::rename(&part, out_wav)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_style_and_a_pace_go_into_the_request() {
        assert_eq!(split_style("zh-CN-YunxiNeural:narration-relaxed"), ("zh-CN-YunxiNeural", Some("narration-relaxed")));
        assert_eq!(split_style(" ja-JP-NanamiNeural "), ("ja-JP-NanamiNeural", None));
        assert_eq!(split_style("ja-JP-NanamiNeural:"), ("ja-JP-NanamiNeural", None));
        assert!(looks_like_azure_voice("zh-CN-YunxiNeural:narration-relaxed") && looks_like_azure_voice("en-US-AriaNeural:newscast-formal"));
        assert!(!looks_like_azure_voice("zh-CN-YunxiNeural:Bad Style") && !looks_like_azure_voice("Kyoko:cheerful"));
        assert_eq!(locale_of("zh-CN-XiaoxiaoNeural:cheerful"), "zh-CN");
        let x = ssml("你好", "zh-CN-XiaoxiaoNeural:cheerful", 10);
        assert!(x.contains("<voice name=\"zh-CN-XiaoxiaoNeural\"><mstts:express-as style=\"cheerful\"><prosody rate=\"+10%\">你好</prosody></mstts:express-as></voice>"), "{x}");
        assert!(ssml("hi", "en-US-GuyNeural", -20).contains("<prosody rate=\"-20%\">hi</prosody>"));
        assert_eq!(styles_of("zh-CN-YunjianNeural:cheerful")[0], "documentary-narration");
        assert!(styles_of("ja-JP-KeitaNeural").is_empty());
        for (voice, _) in STYLES {
            assert!(VOICES.iter().any(|v| v.id == *voice), "{voice} is offered");
        }
    }

    #[test]
    fn azure_voice_names_are_told_apart() {
        for v in ["ja-JP-NanamiNeural", "zh-CN-XiaoxiaoNeural", "en-US-JennyMultilingualNeural", "zh-HK-HiuMaanNeural"] {
            assert!(looks_like_azure_voice(v), "{v}");
        }
        for v in ["af_heart", "zf_001", "Kyoko", "Tingting", "ja-JP", "ja-JP-Neural", "JA-JP-NanamiNeural", "ja-JP-Nanami"] {
            assert!(!looks_like_azure_voice(v), "{v}");
        }
        assert_eq!(locale_of("ja-JP-NanamiNeural"), "ja-JP");
        assert_eq!((default_voice("ja"), default_voice("zh"), default_voice("fr")), ("ja-JP-NanamiNeural", "zh-CN-XiaoxiaoNeural", "en-US-JennyNeural"));
    }

    #[test]
    fn kanji_bill_double_and_the_cost_follows() {
        assert_eq!(billable_chars("Hello, world"), 12);
        assert_eq!(billable_chars("高島平の部屋"), 2 + 2 + 2 + 1 + 2 + 2);
        assert_eq!(billable_chars("家賃は94,500円"), 2 + 2 + 1 + 6 + 2);
        assert!((cost_usd(1_000_000) - 15.0).abs() < 1e-9);
        assert!((cost_usd(2000) - 0.03).abs() < 1e-9);
    }

    #[test]
    fn the_request_is_ssml_and_the_key_only_in_the_curl_config() {
        assert_eq!(
            ssml(" 礼金 & <ナシ> ", "ja-JP-NanamiNeural", 0),
            "<speak version=\"1.0\" xmlns=\"http://www.w3.org/2001/10/synthesis\" xmlns:mstts=\"https://www.w3.org/2001/mstts\" xml:lang=\"ja-JP\"><voice name=\"ja-JP-NanamiNeural\">礼金 &amp; &lt;ナシ&gt;</voice></speak>"
        );
        let c = curl_config("japaneast", "k\"1");
        assert!(c.starts_with("url = \"https://japaneast.tts.speech.microsoft.com/cognitiveservices/v1\"\n"));
        assert!(c.contains("header = \"Ocp-Apim-Subscription-Key: k\\\"1\"\n") && c.contains("riff-48khz-16bit-mono-pcm"));
        assert!(valid_region("japaneast") && !valid_region("japan east") && !valid_region("x.evil.test/"));
        let s = AzureSpeech::new("secret-key-123", "japaneast");
        assert!(!format!("{s:?}").contains("secret"));
        assert_eq!(s.scrub("bad secret-key-123 here"), "bad [key removed] here");
        let tmp = std::env::temp_dir().join("vimmer-azure-test.wav");
        let bad = AzureSpeech::new("k", "Japan East").synthesize("x", "ja-JP-NanamiNeural", &tmp).unwrap_err().to_string();
        assert!(bad.contains("must be an Azure region"), "{bad}");
        assert!(AzureSpeech::new("k", "japaneast").synthesize("x", "Kyoko", &tmp).unwrap_err().to_string().contains("not an Azure voice"));
    }
}
