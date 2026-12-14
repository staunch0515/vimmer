//! Render options as a front end (the CLI's flags, the desktop app's render panel) chooses them,
//! and the one place that turns them, together with the timeline's own `settings` and the
//! environment, into a [`SchedulerConfig`]: every caller (the render, `vimmer resolve`, `vimmer
//! check`, `vimmer tts`, the desktop render, pre-render check, `resolve_timeline`, background
//! synthesis and "Listen") goes through [`RenderOptions::config`], so they all narrate and
//! subtitle the same way.
//!
//! Precedence of the settings that change the video (design `docs/P1-时间解析设计.md` B.4,
//! decision 7), highest first:
//!
//! 1. an explicit choice of the front end (`--tts`, `--auto-subtitles`, `--word-subtitles`,
//!    `--whisper-language`; a field of [`RenderOptions`] that is `Some`);
//! 2. the timeline's `settings` ([`vimmer_dsl::Settings`]);
//! 3. the environment (`$VIMMER_TTS`, for the engine only);
//! 4. the built-in default (Kokoro, auto-subtitles off, word timing on, language guessed).
//!
//! A timeline without `settings` therefore renders exactly as before.

use std::path::PathBuf;

use serde::Serialize;
use vimmer_dsl::{AutoSubtitlesSetting, EngineName, Settings, Voices};
use vimmer_media::{TtsEngine, ENV_TTS};

use crate::plan::DEFAULT_CHUNK_MS;
use crate::run::SchedulerConfig;
use crate::wordsubs::AutoSubtitles;

/// Where an effective setting came from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// The front end's explicit choice (a CLI flag).
    Flag,
    /// The timeline's `settings`.
    Timeline,
    /// The environment (`$VIMMER_TTS`).
    Env,
    /// Nothing chose it: the built-in default.
    #[default]
    Default,
}

/// The user-facing render choices. `Default` is what the CLI does without flags.
///
/// The first group belongs to this machine and this render. The second group changes what the
/// video is; each is an *override*: `None` means "not given", and the timeline's `settings`, the
/// environment and the default decide (see the module docs).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderOptions {
    /// Target length of each render chunk, in milliseconds.
    pub chunk_ms: u64,
    /// Parallel image normalization jobs.
    pub preprocess_jobs: usize,
    /// Parallel Remotion render jobs.
    pub render_jobs: usize,
    /// `None`: `$VIMMER_WHISPER_CLI`, then `whisper-cli` on PATH.
    pub whisper_cli: Option<PathBuf>,
    /// `None`: `$VIMMER_WHISPER_MODEL`, then the default model.
    pub whisper_model: Option<PathBuf>,
    /// `None`: `$VIMMER_KOKORO_PYTHON`, then the default venv.
    pub kokoro_python: Option<PathBuf>,
    /// `None`: `$VIMMER_KOKORO_MODELS`, then the default directory.
    pub kokoro_models: Option<PathBuf>,

    /// Narration engine. `None`: `settings.tts.engine`, else `$VIMMER_TTS`, else Kokoro.
    pub tts: Option<TtsEngine>,
    /// Word-by-word subtitle timing. `None`: `settings.subtitles.word_timing`, else on.
    pub word_subtitles: Option<bool>,
    /// Which narrated scenes get generated cues. `None`: `settings.subtitles.auto`, else off.
    pub auto_subtitles: Option<AutoSubtitles>,
    /// A whisper code or `auto`. `None`: `settings.subtitles.language`, else guessed from each
    /// scene's text.
    pub whisper_language: Option<String>,
    /// Paid narration (Azure voices) may be made: the user agreed to its cost.
    pub allow_paid_voices: bool,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            chunk_ms: DEFAULT_CHUNK_MS,
            preprocess_jobs: 4,
            render_jobs: 2,
            whisper_cli: None,
            whisper_model: None,
            kokoro_python: None,
            kokoro_models: None,
            tts: None,
            word_subtitles: None,
            auto_subtitles: None,
            whisper_language: None,
            allow_paid_voices: false,
        }
    }
}

/// The settings that change the video, as they will be used, and where each came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectiveOptions {
    pub tts: TtsEngine,
    pub tts_from: Source,
    /// Default voices by language (from the timeline; empty: the built-in ones).
    pub voices: Voices,
    /// Azure voices' pace, percent (from the timeline; 0: their own).
    pub rate: i32,
    pub word_subtitles: bool,
    pub word_subtitles_from: Source,
    pub auto_subtitles: AutoSubtitles,
    pub auto_subtitles_from: Source,
    /// `None`: guessed from each scene's text.
    pub whisper_language: Option<String>,
    pub whisper_language_from: Source,
    /// `$VIMMER_TTS` names no engine (it then means Kokoro, as before).
    pub warnings: Vec<String>,
}

/// The process environment, for [`RenderOptions::config`]. The desktop app passes its own
/// lookup (which also reads the login shell's variables).
pub fn process_env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn engine_of(name: EngineName) -> TtsEngine {
    match name {
        EngineName::Kokoro => TtsEngine::Kokoro,
        EngineName::Say => TtsEngine::Say,
        EngineName::Azure => TtsEngine::Azure,
    }
}

fn auto_of(setting: AutoSubtitlesSetting) -> AutoSubtitles {
    match setting {
        AutoSubtitlesSetting::Off => AutoSubtitles::Off,
        AutoSubtitlesSetting::On => AutoSubtitles::On,
        AutoSubtitlesSetting::All => AutoSubtitles::All,
    }
}

/// The first of (flag, timeline) that is given, else `fallback`.
fn pick<T>(flag: Option<T>, timeline: Option<T>, fallback: (T, Source)) -> (T, Source) {
    match (flag, timeline) {
        (Some(v), _) => (v, Source::Flag),
        (None, Some(v)) => (v, Source::Timeline),
        (None, None) => fallback,
    }
}

impl RenderOptions {
    /// The effective settings for a timeline with `settings`, the environment read through `env`
    /// (`$VIMMER_TTS`). The one precedence rule of the module docs; pure.
    pub fn effective(
        &self,
        settings: Option<&Settings>,
        env: &dyn Fn(&str) -> Option<String>,
    ) -> EffectiveOptions {
        let tts_set = settings.and_then(|s| s.tts.as_ref());
        let subs_set = settings.and_then(|s| s.subtitles.as_ref());
        let mut warnings = Vec::new();

        let env_engine = match env(ENV_TTS) {
            Some(v) if !v.trim().is_empty() => match TtsEngine::parse(&v) {
                Some(e) => (e, Source::Env),
                None => {
                    warnings.push(format!(
                        "{ENV_TTS}=`{v}` is not a narration engine (say or kokoro), using kokoro"
                    ));
                    (TtsEngine::Kokoro, Source::Default)
                }
            },
            _ => (TtsEngine::Kokoro, Source::Default),
        };
        let (tts, tts_from) = pick(
            self.tts,
            tts_set.and_then(|t| t.engine).map(engine_of),
            env_engine,
        );
        let (word_subtitles, word_subtitles_from) = pick(
            self.word_subtitles,
            subs_set.and_then(|s| s.word_timing),
            (true, Source::Default),
        );
        let (auto_subtitles, auto_subtitles_from) = pick(
            self.auto_subtitles,
            subs_set.and_then(|s| s.auto).map(auto_of),
            (AutoSubtitles::Off, Source::Default),
        );
        let clean = |l: &String| Some(l.trim().to_string()).filter(|l| !l.is_empty());
        let (whisper_language, whisper_language_from) = pick(
            self.whisper_language.as_ref().and_then(clean).map(Some),
            subs_set
                .and_then(|s| s.language.as_ref())
                .and_then(clean)
                .map(Some),
            (None, Source::Default),
        );
        EffectiveOptions {
            tts,
            tts_from,
            voices: tts_set.map(|t| t.voices.clone()).unwrap_or_default(),
            rate: tts_set.and_then(|t| t.rate).unwrap_or(0),
            word_subtitles,
            word_subtitles_from,
            auto_subtitles,
            auto_subtitles_from,
            whisper_language,
            whisper_language_from,
            warnings,
        }
    }

    /// The scheduler config for these options and a timeline with `settings` (`env` as in
    /// [`Self::effective`]; usually [`process_env`]). Fields the options do not cover (ffmpeg,
    /// the child PATH, the public dir, the Kokoro timeout) keep [`SchedulerConfig::new`]'s
    /// defaults.
    ///
    /// The engine is written into the config only when something chose it (a flag, the
    /// timeline, the environment); left to the default, the config says `None` and the scheduler
    /// decides as it always did (Kokoro, with its own warning about an unknown `$VIMMER_TTS`).
    pub fn config(
        self,
        settings: Option<&Settings>,
        env: &dyn Fn(&str) -> Option<String>,
        work_dir: PathBuf,
        output: PathBuf,
        remotion_dir: PathBuf,
    ) -> SchedulerConfig {
        let e = self.effective(settings, env);
        let mut cfg = SchedulerConfig::new(work_dir, output, remotion_dir);
        cfg.chunk_ms = self.chunk_ms;
        cfg.preprocess_concurrency = self.preprocess_jobs;
        cfg.render_concurrency = self.render_jobs;
        cfg.word_subtitles.enabled = e.word_subtitles;
        cfg.word_subtitles.auto_subtitles = e.auto_subtitles;
        cfg.word_subtitles.whisper_cli = self.whisper_cli;
        cfg.word_subtitles.model = self.whisper_model;
        cfg.word_subtitles.language = e.whisper_language;
        cfg.tts.engine = (e.tts_from != Source::Default).then_some(e.tts);
        cfg.tts.source = e.tts_from;
        cfg.tts.voices = e.voices;
        cfg.tts.rate = e.rate;
        cfg.tts.kokoro_python = self.kokoro_python;
        cfg.tts.kokoro_models = self.kokoro_models;
        cfg.tts.azure = crate::narrate::AzureKey::from_env(env);
        cfg.tts.allow_paid = self.allow_paid_voices;
        cfg
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn dirs() -> (PathBuf, PathBuf, PathBuf) {
        (PathBuf::from("w"), PathBuf::from("o.mp4"), PathBuf::from("r"))
    }

    fn no_env(_: &str) -> Option<String> {
        None
    }

    fn settings(v: serde_json::Value) -> Settings {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn defaults_give_the_plain_scheduler_config() {
        let (w, o, r) = dirs();
        let built = RenderOptions::default().config(None, &no_env, w.clone(), o.clone(), r.clone());
        assert_eq!(format!("{built:?}"), format!("{:?}", SchedulerConfig::new(w, o, r)));
        // Settings with nothing in them are no settings.
        let (w, o, r) = dirs();
        let empty = settings(json!({ "tts": {}, "subtitles": {} }));
        let built = RenderOptions::default().config(Some(&empty), &no_env, w.clone(), o.clone(), r.clone());
        assert_eq!(format!("{built:?}"), format!("{:?}", SchedulerConfig::new(w, o, r)));
    }

    #[test]
    fn every_option_reaches_the_config() {
        let (w, o, r) = dirs();
        let opts = RenderOptions {
            chunk_ms: 7_000,
            preprocess_jobs: 3,
            render_jobs: 5,
            word_subtitles: Some(false),
            auto_subtitles: Some(AutoSubtitles::All),
            whisper_cli: Some("wc".into()),
            whisper_model: Some("m.bin".into()),
            whisper_language: Some("ja".into()),
            tts: Some(TtsEngine::Kokoro),
            kokoro_python: Some("py".into()),
            kokoro_models: Some("models".into()),
            allow_paid_voices: true,
        };
        let cfg = opts.config(None, &no_env, w, o, r.clone());
        assert!(cfg.tts.allow_paid && cfg.tts.azure.is_none(), "no key in the environment");
        assert_eq!(cfg.chunk_ms, 7_000);
        assert_eq!(cfg.preprocess_concurrency, 3);
        assert_eq!(cfg.render_concurrency, 5);
        assert!(!cfg.word_subtitles.enabled);
        assert_eq!(cfg.word_subtitles.auto_subtitles, AutoSubtitles::All);
        assert_eq!(cfg.word_subtitles.whisper_cli, Some("wc".into()));
        assert_eq!(cfg.word_subtitles.model, Some("m.bin".into()));
        assert_eq!(cfg.word_subtitles.language.as_deref(), Some("ja"));
        assert_eq!(cfg.tts.engine, Some(TtsEngine::Kokoro));
        assert_eq!(cfg.tts.source, Source::Flag);
        assert_eq!(cfg.tts.kokoro_python, Some("py".into()));
        assert_eq!(cfg.tts.kokoro_models, Some("models".into()));
        // Untouched: derived from the Remotion dir, and the scheduler's own defaults.
        assert_eq!(cfg.public_dir, r.join("public"));
        assert_eq!(cfg.ffmpeg, PathBuf::from("ffmpeg"));
        assert!(cfg.child_path.is_none());
        assert!(cfg.tts.kokoro_timeout.is_none());
    }

    /// Design B.4 / decision 7: flag > timeline > environment > default, for every setting.
    #[test]
    fn precedence_table() {
        use AutoSubtitles as A;
        use Source::*;
        use TtsEngine::{Kokoro as K, Say as S};
        let full = settings(json!({
            "tts": { "engine": "say", "voices": { "zh": "zm_010" } },
            "subtitles": { "auto": "all", "word_timing": false, "language": "ja" }
        }));
        let kokoro_timeline = settings(json!({ "tts": { "engine": "kokoro" } }));
        let only_subs = settings(json!({ "subtitles": { "auto": "on" } }));
        let flags = RenderOptions {
            tts: Some(K),
            word_subtitles: Some(true),
            auto_subtitles: Some(A::On),
            whisper_language: Some("en".into()),
            ..RenderOptions::default()
        };
        let none = RenderOptions::default();
        let one_flag = RenderOptions { tts: Some(K), ..RenderOptions::default() };
        let blank_language = RenderOptions { whisper_language: Some(" ".into()), ..RenderOptions::default() };
        type Row<'a> = (
            &'a str,
            &'a RenderOptions,
            Option<&'a Settings>,
            Option<&'a str>,
            (TtsEngine, Source),
            (bool, Source),
            (A, Source),
            (Option<&'a str>, Source),
        );
        let rows: Vec<Row> = vec![
            ("nothing anywhere", &none, None, None, (K, Default), (true, Default), (A::Off, Default), (None, Default)),
            ("env only", &none, None, Some("say"), (S, Env), (true, Default), (A::Off, Default), (None, Default)),
            ("env in another case", &none, None, Some(" Say "), (S, Env), (true, Default), (A::Off, Default), (None, Default)),
            ("env unknown", &none, None, Some("espeak"), (K, Default), (true, Default), (A::Off, Default), (None, Default)),
            ("env empty", &none, None, Some(""), (K, Default), (true, Default), (A::Off, Default), (None, Default)),
            ("timeline beats env", &none, Some(&full), Some("kokoro"), (S, Timeline), (false, Timeline), (A::All, Timeline), (Some("ja"), Timeline)),
            ("timeline kokoro beats env say", &none, Some(&kokoro_timeline), Some("say"), (K, Timeline), (true, Default), (A::Off, Default), (None, Default)),
            ("timeline without engine: env", &none, Some(&only_subs), Some("say"), (S, Env), (true, Default), (A::On, Timeline), (None, Default)),
            ("flags beat timeline", &flags, Some(&full), Some("say"), (K, Flag), (true, Flag), (A::On, Flag), (Some("en"), Flag)),
            ("flags beat env", &flags, None, Some("say"), (K, Flag), (true, Flag), (A::On, Flag), (Some("en"), Flag)),
            ("one flag, the rest timeline", &one_flag, Some(&full), None, (K, Flag), (false, Timeline), (A::All, Timeline), (Some("ja"), Timeline)),
            ("blank language flag is no flag", &blank_language, Some(&full), None, (S, Timeline), (false, Timeline), (A::All, Timeline), (Some("ja"), Timeline)),
        ];
        for (name, opts, set, env_tts, tts, word, auto, lang) in rows {
            let env = |n: &str| (n == ENV_TTS).then(|| env_tts.map(String::from)).flatten();
            let e = opts.effective(set, &env);
            assert_eq!((e.tts, e.tts_from), tts, "{name}: engine");
            assert_eq!((e.word_subtitles, e.word_subtitles_from), word, "{name}: word timing");
            assert_eq!((e.auto_subtitles, e.auto_subtitles_from), auto, "{name}: auto-subtitles");
            assert_eq!(
                (e.whisper_language.as_deref(), e.whisper_language_from),
                lang,
                "{name}: language"
            );
            assert_eq!(e.warnings.len(), usize::from(name == "env unknown"), "{name}: {:?}", e.warnings);
        }
    }

    #[test]
    fn the_config_carries_the_engine_only_when_something_chose_it() {
        let (w, o, r) = dirs();
        let timeline = settings(json!({ "tts": { "engine": "say", "voices": { "zh": "Tingting" } } }));
        let env_say = |n: &str| (n == ENV_TTS).then(|| "say".to_string());
        let cfg = RenderOptions::default().config(Some(&timeline), &env_say, w.clone(), o.clone(), r.clone());
        assert_eq!((cfg.tts.engine, cfg.tts.source), (Some(TtsEngine::Say), Source::Timeline));
        assert_eq!(cfg.tts.voices.get("zh"), Some("Tingting"));
        let cfg = RenderOptions::default().config(None, &env_say, w.clone(), o.clone(), r.clone());
        assert_eq!((cfg.tts.engine, cfg.tts.source), (Some(TtsEngine::Say), Source::Env));
        // Left to the default, the scheduler decides (and warns about a bad `$VIMMER_TTS`).
        let cfg = RenderOptions::default().config(None, &no_env, w, o, r);
        assert_eq!((cfg.tts.engine, cfg.tts.source), (None, Source::Default));
    }
}
