// Narration voices in the editor: the Kokoro voices to pick from (by language and gender, with
// Chinese labels), old macOS `say` voices, and 「换成 Kokoro」 (a sensible Kokoro voice for an old
// `say` voice). Pure (type imports only), so it is unit-tested with Node (test/editor-voices.test.ts).
// Mirrors `looks_like_kokoro_voice` / `is_say_voice` in vimmer-media/src/kokoro.rs.

import type { VideoTimeline } from "../../src/types/timeline";

export type VoiceLang = "zh" | "en" | "ja";
export type KokoroVoice = { id: string; lang: VoiceLang; gender: "f" | "m"; label: string };

/** A curated set of the installed Kokoro voices (v1.1-zh for Chinese, v1.0 for English and Japanese). */
export const KOKORO_VOICES: KokoroVoice[] = [
  { id: "zf_001", lang: "zh", gender: "f", label: "Female 1 (default)" },
  { id: "zf_002", lang: "zh", gender: "f", label: "Female 2" },
  { id: "zf_003", lang: "zh", gender: "f", label: "Female 3" },
  { id: "zf_004", lang: "zh", gender: "f", label: "Female 4" },
  { id: "zf_005", lang: "zh", gender: "f", label: "Female 5" },
  { id: "zm_009", lang: "zh", gender: "m", label: "Male 1" },
  { id: "zm_010", lang: "zh", gender: "m", label: "Male 2" },
  { id: "zm_011", lang: "zh", gender: "m", label: "Male 3" },
  { id: "zm_012", lang: "zh", gender: "m", label: "Male 4" },
  { id: "zm_013", lang: "zh", gender: "m", label: "Male 5" },
  { id: "af_heart", lang: "en", gender: "f", label: "US female Heart (default)" },
  { id: "af_bella", lang: "en", gender: "f", label: "US female Bella" },
  { id: "af_nicole", lang: "en", gender: "f", label: "US female Nicole (soft)" },
  { id: "af_sarah", lang: "en", gender: "f", label: "US female Sarah" },
  { id: "am_michael", lang: "en", gender: "m", label: "US male Michael" },
  { id: "am_adam", lang: "en", gender: "m", label: "US male Adam" },
  { id: "am_eric", lang: "en", gender: "m", label: "US male Eric" },
  { id: "bf_emma", lang: "en", gender: "f", label: "UK female Emma" },
  { id: "bf_isabella", lang: "en", gender: "f", label: "UK female Isabella" },
  { id: "bm_george", lang: "en", gender: "m", label: "UK male George" },
  { id: "bm_lewis", lang: "en", gender: "m", label: "UK male Lewis" },
  { id: "jf_alpha", lang: "ja", gender: "f", label: "Japanese female Alpha (default)" },
  { id: "jf_gongitsune", lang: "ja", gender: "f", label: "Japanese female Gongitsune" },
  { id: "jf_nezumi", lang: "ja", gender: "f", label: "Japanese female Nezumi" },
  { id: "jf_tebukuro", lang: "ja", gender: "f", label: "Japanese female Tebukuro" },
  { id: "jm_kumo", lang: "ja", gender: "m", label: "Japanese male Kumo" },
];

/** Voices of fal.ai's Seed TTS that sound like people (`STUDIO` in drama_shots.py). A sample of each
 *  comes with Vimmer: public/assets/voices. */
export const STUDIO_VOICES: KokoroVoice[] = [
  { id: "sm_xiao_tian_zh", lang: "zh", gender: "m", label: "Studio male Xiaotian" },
  { id: "sm_wen_yu_zh", lang: "zh", gender: "m", label: "Studio male Wenyu" },
  { id: "sf_ji_xin_zh", lang: "zh", gender: "f", label: "Studio female Jixin" },
  { id: "sf_chen_rou_zh", lang: "zh", gender: "f", label: "Studio female Chenrou" },
  { id: "sm_david_en", lang: "en", gender: "m", label: "Studio male David" },
  { id: "sm_grant_en", lang: "en", gender: "m", label: "Studio male Grant" },
  { id: "sf_grace_en", lang: "en", gender: "f", label: "Studio female Grace" },
  { id: "sf_rachel_en", lang: "en", gender: "f", label: "Studio female Rachel" },
  { id: "sm_kaito_ja", lang: "ja", gender: "m", label: "Studio male Kaito" },
  { id: "sm_takumi_ja", lang: "ja", gender: "m", label: "Studio male Takumi" },
  { id: "sf_nanami_ja", lang: "ja", gender: "f", label: "Studio female Nanami" },
  { id: "sf_haruka_ja", lang: "ja", gender: "f", label: "Studio female Haruka" },
];

export const LANG_LABELS: Record<VoiceLang, string> = { zh: "Chinese", en: "English", ja: "Japanese" };

/** Kokoro's voice when a scene names none (mirrors `KokoroLang::default_voice`). */
export const DEFAULT_KOKORO: Record<VoiceLang, string> = { zh: "zf_001", en: "af_heart", ja: "jf_alpha" };

/** A language letter, `f` or `m`, `_`, then lowercase letters or digits (`zf_001`, `af_heart`). */
export const looksLikeKokoroVoice = (v: string): boolean => /^[a-z][fm]_[a-z0-9]+$/.test(v);

/** An Azure voice and its speaking style: `zh-CN-XiaoxiaoNeural:cheerful` (azure_tts.rs `split_style`). */
export const splitAzure = (v: string | null | undefined): { name: string; style: string | null } => {
  const t = (v ?? "").trim();
  const i = t.indexOf(":");
  if (i < 0) return { name: t, style: null };
  const style = t.slice(i + 1).trim();
  return { name: t.slice(0, i).trim(), style: style || null };
};

/** `name` with `style` (none: the voice's own way of speaking). */
export const withAzureStyle = (name: string, style: string | null): string => (style ? `${name}:${style}` : name);

/** An Azure voice name (`ja-JP-NanamiNeural`, optionally `:style`): mirrors `looks_like_azure_voice` in vimmer-media/src/azure_tts.rs. */
export const looksLikeAzureVoice = (v: string | null | undefined): boolean => {
  const { name: base, style } = splitAzure(v);
  if (style !== null && !/^[a-z_-]{1,40}$/.test(style)) return false;
  const parts = base.split("-");
  if (parts.length < 3) return false;
  const [lang, region, ...rest] = parts;
  const name = rest.join("-");
  return /^[a-z]{2,3}$/.test(lang) && /^[A-Za-z0-9]{2,4}$/.test(region) && /^[A-Za-z0-9-]+Neural$/.test(name) && name.length > 6;
};

/** A voice name that is a macOS `say` voice: set, and shaped like neither a Kokoro nor an Azure voice. */
export const isSayVoice = (v: string | null | undefined): v is string => !!v && !!v.trim() && !looksLikeKokoroVoice(v.trim()) && !looksLikeAzureVoice(v);

/** Azure neural voices offered (paid; mirrors `VOICES` in vimmer-media/src/azure_tts.rs), the default of each language first. */
export type AzureVoice = { id: string; lang: VoiceLang; gender: "f" | "m"; label: string };
export const AZURE_VOICES: AzureVoice[] = [
  { id: "ja-JP-NanamiNeural", lang: "ja", gender: "f", label: "Nanami (七海)" },
  { id: "ja-JP-KeitaNeural", lang: "ja", gender: "m", label: "Keita (圭太)" },
  { id: "ja-JP-AoiNeural", lang: "ja", gender: "f", label: "Aoi (碧衣)" },
  { id: "ja-JP-DaichiNeural", lang: "ja", gender: "m", label: "Daichi (大智)" },
  { id: "zh-CN-XiaoxiaoNeural", lang: "zh", gender: "f", label: "Xiaoxiao (晓晓)" },
  { id: "zh-CN-YunxiNeural", lang: "zh", gender: "m", label: "Yunxi (云希)" },
  { id: "zh-CN-XiaoyiNeural", lang: "zh", gender: "f", label: "Xiaoyi (晓伊)" },
  { id: "zh-CN-YunjianNeural", lang: "zh", gender: "m", label: "Yunjian (云健)" },
  { id: "en-US-JennyNeural", lang: "en", gender: "f", label: "Jenny" },
  { id: "en-US-GuyNeural", lang: "en", gender: "m", label: "Guy" },
  { id: "en-US-AriaNeural", lang: "en", gender: "f", label: "Aria" },
  { id: "en-GB-RyanNeural", lang: "en", gender: "m", label: "Ryan (British)" },
];

/** The speaking styles of the offered Azure voices (mirrors `STYLES` in azure_tts.rs: Azure's voice list, 2026-11), the ones that suit narration first. */
export const AZURE_STYLES: Record<string, string[]> = {
  "ja-JP-NanamiNeural": ["cheerful", "chat", "customerservice"],
  "zh-CN-XiaoxiaoNeural": ["newscast", "cheerful", "friendly", "gentle", "affectionate", "calm", "excited", "lyrical", "poetry-reading", "assistant", "chat", "chat-casual", "customerservice", "serious", "sorry", "sad", "angry", "disgruntled", "fearful", "whispering"],
  "zh-CN-YunxiNeural": ["narration-relaxed", "newscast", "cheerful", "assistant", "chat", "serious", "embarrassed", "sad", "depressed", "angry", "disgruntled", "fearful"],
  "zh-CN-XiaoyiNeural": ["cheerful", "gentle", "affectionate", "serious", "embarrassed", "sad", "angry", "disgruntled", "fearful"],
  "zh-CN-YunjianNeural": ["documentary-narration", "narration-relaxed", "sports-commentary", "sports-commentary-excited", "cheerful", "serious", "sad", "depressed", "angry", "disgruntled"],
  "en-US-JennyNeural": ["newscast", "cheerful", "friendly", "excited", "hopeful", "assistant", "chat", "customerservice", "sad", "angry", "terrified", "shouting", "unfriendly", "whispering"],
  "en-US-GuyNeural": ["newscast", "cheerful", "friendly", "excited", "hopeful", "sad", "angry", "terrified", "shouting", "unfriendly", "whispering"],
  "en-US-AriaNeural": ["narration-professional", "newscast-formal", "newscast-casual", "cheerful", "friendly", "empathetic", "excited", "hopeful", "chat", "customerservice", "sad", "angry", "terrified", "shouting", "unfriendly", "whispering"],
  "en-GB-RyanNeural": ["cheerful", "chat"],
};

/** The styles of `voice` (with or without its style); empty: none known. */
export const azureStyles = (voice: string | null | undefined): string[] => AZURE_STYLES[splitAzure(voice).name] ?? [];

const STYLE_WORDS: Record<string, string> = {
  "narration-relaxed": "Narration, relaxed",
  "narration-professional": "Narration, professional",
  "documentary-narration": "Documentary narration",
  newscast: "Newscast",
  "newscast-formal": "Newscast, formal",
  "newscast-casual": "Newscast, casual",
  customerservice: "Customer service",
  "chat-casual": "Chat, casual",
  "poetry-reading": "Poetry reading",
  "sports-commentary": "Sports commentary",
  "sports-commentary-excited": "Sports commentary, excited",
};

/** A style as people read it (`narration-relaxed` → "Narration, relaxed", `cheerful` → "Cheerful"). */
export const styleLabel = (style: string): string => STYLE_WORDS[style] ?? style.charAt(0).toUpperCase() + style.slice(1).replace(/[-_]/g, " ");

/** The paces offered for Azure voices (percent; 0: the voice's own). */
export const AZURE_RATES = [-20, -10, 0, 10, 20, 30];

/** The characters Azure bills: every code point, a Chinese character (kanji) counting as two (azure_tts.rs `billable_chars`). */
export const billableChars = (text: string): number =>
  [...text].reduce((n, c) => n + (/[\u4e00-\u9fff\u3400-\u4dbf\uf900-\ufaff]/.test(c) ? 2 : 1), 0);

/** The language a text is read in (mirrors `guess_language`: kana → ja, other CJK → zh, else en). */
export const textLang = (text: string | null | undefined): VoiceLang => {
  const t = text ?? "";
  if (/[぀-ヿ]/.test(t)) return "ja";
  if (/[一-鿿㐀-䶿]/.test(t)) return "zh";
  return "en";
};

// Known macOS `say` voices: language, gender, and British English.
const SAY_VOICES: Record<string, { lang: VoiceLang; gender: "f" | "m"; british?: boolean }> = {
  tingting: { lang: "zh", gender: "f" }, "ting-ting": { lang: "zh", gender: "f" }, meijia: { lang: "zh", gender: "f" },
  "mei-jia": { lang: "zh", gender: "f" }, sinji: { lang: "zh", gender: "f" }, "sin-ji": { lang: "zh", gender: "f" },
  lili: { lang: "zh", gender: "f" }, yushu: { lang: "zh", gender: "f" }, "yu-shu": { lang: "zh", gender: "f" },
  limu: { lang: "zh", gender: "m" }, "li-mu": { lang: "zh", gender: "m" }, binbin: { lang: "zh", gender: "m" },
  kyoko: { lang: "ja", gender: "f" }, otoya: { lang: "ja", gender: "m" }, hattori: { lang: "ja", gender: "m" }, "o-ren": { lang: "ja", gender: "f" },
  samantha: { lang: "en", gender: "f" }, allison: { lang: "en", gender: "f" }, ava: { lang: "en", gender: "f" },
  susan: { lang: "en", gender: "f" }, victoria: { lang: "en", gender: "f" }, karen: { lang: "en", gender: "f" },
  moira: { lang: "en", gender: "f" }, tessa: { lang: "en", gender: "f" }, zoe: { lang: "en", gender: "f" },
  alex: { lang: "en", gender: "m" }, fred: { lang: "en", gender: "m" }, tom: { lang: "en", gender: "m" },
  aaron: { lang: "en", gender: "m" }, evan: { lang: "en", gender: "m" }, nathan: { lang: "en", gender: "m" },
  daniel: { lang: "en", gender: "m", british: true }, oliver: { lang: "en", gender: "m", british: true },
  serena: { lang: "en", gender: "f", british: true }, kate: { lang: "en", gender: "f", british: true },
  stephanie: { lang: "en", gender: "f", british: true }, arthur: { lang: "en", gender: "m", british: true },
};

/**
 * 「换成 Kokoro」: the Kokoro voice for an old `say` voice. A known voice keeps its language and
 * gender (Tingting → zf_001, Kyoko → jf_alpha, Samantha → af_heart, Alex → am_michael, Daniel →
 * bm_george); an unknown one gets the default voice of the language the scene speaks.
 */
export const sayToKokoro = (sayVoice: string, spoken: string | null | undefined): string => {
  const known = SAY_VOICES[sayVoice.trim().toLowerCase().replace(/\s*\(.*\)$/, "")];
  if (!known) return DEFAULT_KOKORO[textLang(spoken)];
  if (known.lang === "zh") return known.gender === "f" ? "zf_001" : "zm_009";
  if (known.lang === "ja") return known.gender === "f" ? "jf_alpha" : "jm_kumo";
  if (known.british) return known.gender === "f" ? "bf_emma" : "bm_george";
  return known.gender === "f" ? "af_heart" : "am_michael";
};

export const kokoroVoice = (id: string | null | undefined): KokoroVoice | undefined => KOKORO_VOICES.find((v) => v.id === id);

/** A short sentence in the voice's language, for ▶ 试听这个声音. */
export const SAMPLE_TEXT: Record<VoiceLang, string> = {
  zh: "你好，这是我的声音。欢迎收看这个视频。",
  en: "Hello, this is my voice. Welcome to this video.",
  ja: "こんにちは、これは私の声です。",
};

/** A one-scene timeline that makes the voice's sample through the render's narration code. */
export const sampleTimeline = (voice: KokoroVoice): VideoTimeline => ({
  fps: 30,
  resolution: { width: 1920, height: 1080 },
  scenes: [
    {
      id: `voice-sample-${voice.id.replace(/_/g, "-")}`,
      duration_ms: 1000,
      text: SAMPLE_TEXT[voice.lang],
      highlights: [],
      image: null,
      motion: "static",
      audio: null,
      narration: { voice: voice.id },
    },
  ],
  subtitles: [],
});

/** Scenes that name a `say` voice (shown 「这个声音已不推荐」). */
export const sayVoiceScenes = (t: VideoTimeline): number[] =>
  t.scenes.flatMap((s, i) => (isSayVoice(s.narration?.voice) ? [i] : []));
