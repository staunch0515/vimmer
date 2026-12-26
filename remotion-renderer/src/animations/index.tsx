// An animation as a layer: one of the scenes of catalog.json, drawn for a stage of 1920 × 1080,
// with the user's words and pictures in its slots. In an upright video the stage is as wide as the
// picture and its ground goes on above and below.
import React, { useState } from "react";
import { continueRender, delayRender, useCurrentFrame, useVideoConfig } from "remotion";
import type { AnimationLayer } from "../types/timeline";
import * as Answer from "./answer";
import catalog from "./catalog.json";
import { FontContext, RoomContext, type SceneProps } from "./parts";
import * as Problem from "./problem";
import * as Shop from "./shop";
import { sceneTime } from "./time";

export const SCENES: Record<string, React.FC<SceneProps>> = {
  numbers: Problem.Numbers, "looked-past": Problem.LookedPast, skipped: Problem.Skipped, blocked: Problem.Blocked, robots: Problem.Bots, "look-away": Problem.LookAway, "one-second": Problem.OneSecond, "rising-cost": Problem.RisingCost, doubt: Problem.Doubt,
  awake: Answer.Awake, "post-video": Answer.PostVideo, audience: Answer.Audience, "quiz-reward": Answer.QuizReward, "no-skipping": Answer.NoSkipping, "watch-to-win": Answer.WatchToWin, "real-people": Answer.RealPeople, "right-people": Answer.RightPeople, answers: Answer.Answers, "gets-it": Answer.GetsIt, cheers: Answer.Cheers, "try-one": Answer.TryOne, "name-card": Answer.NameCard,
  product: Shop.Product, reasons: Shop.Reasons, "close-up": Shop.CloseUp, steps: Shop.Steps, offer: Shop.Offer, count: Shop.Count, "before-after": Shop.BeforeAfter, "customer-says": Shop.CustomerSays, visit: Shop.Visit,
};

/** How much larger the scenes without a layout for a stage of 1080 × 1920 are drawn in an upright
 *  picture: as much as their outermost things allow. Each knows (`up`) and uses the height. */
const UP: Record<string, number> = { numbers: 1.4, "looked-past": 1.4, skipped: 1.5, blocked: 1.6, robots: 1.7, "look-away": 1.6, "one-second": 1.25, "rising-cost": 1.15, doubt: 1.35, awake: 1.12, audience: 1.1, "gets-it": 1.5, cheers: 1.5, "name-card": 1.15 };

/** The heaviest face of each language that comes with macOS or Windows. Said to be every weight, or
 *  the browser would thicken it once more and close the small spaces in the characters. */
const FACES: Record<string, string[]> = {
  zh: ["HiraginoSansGB-W6", "Hiragino Sans GB W6", "MicrosoftYaHei-Bold", "Microsoft YaHei Bold", "NotoSansCJKsc-Bold", "Noto Sans CJK SC Bold"],
  ja: ["HiraginoSans-W7", "Hiragino Sans W7", "HiraKakuProN-W6", "YuGothic-Bold", "Yu Gothic Bold", "Meiryo-Bold", "Meiryo Bold", "NotoSansCJKjp-Bold", "Noto Sans CJK JP Bold"],
};
const loaded = new Map<string, Promise<void>>();
const load = (lang: string): Promise<void> => {
  let p = loaded.get(lang);
  if (!p) {
    const face = new FontFace(`VimmerHeavy-${lang}`, FACES[lang].map((n) => `local("${n}")`).join(", "), { weight: "100 900" });
    // Without any of them the system's own font is used.
    p = face.load().then((f) => void (document.fonts as unknown as { add: (x: FontFace) => void }).add(f), () => undefined);
    loaded.set(lang, p);
  }
  return p;
};
const useHeavy = (lang: string): string => {
  const known = lang in FACES;
  const [handle] = useState(() => (known ? delayRender(`Loading the ${lang} font`) : null));
  const [, setReady] = useState(false);
  React.useEffect(() => {
    if (!known) return;
    void load(lang).then(() => (setReady(true), handle !== null && continueRender(handle)));
  }, [lang, known, handle]);
  return `'Avenir Next', 'Segoe UI', ${known ? `'VimmerHeavy-${lang}', ` : ""}'PingFang SC', 'Hiragino Sans', system-ui, sans-serif`;
};

export const AnimationView: React.FC<{ layer: AnimationLayer; span: number; fps: number }> = ({ layer, span, fps }) => {
  const frame = useCurrentFrame() - Math.round(((layer.start_ms ?? 0) * fps) / 1000);
  const { width, height } = useVideoConfig();
  const lang = layer.lang ?? "en", font = useHeavy(lang);
  const about = catalog.animations.find((a) => a.id === layer.name), Scene = SCENES[layer.name];
  if (!about || !Scene) return null;
  const t = sceneTime((frame * 1000) / fps, (span * 1000) / fps, about.from, about.to, layer.cues, layer.cue_parts);
  // Some have a layout of their own for an upright picture.
  const tall = "tall" in about && !!about.tall && height > width;
  const up = !tall && height > width, zoom = (up && UP[layer.name]) || 1;
  const [W, H] = tall ? [1080, 1920] : [1920, 1080], scale = Math.min(width / W, height / H) * zoom;
  const slots = (have: string[] | undefined, n: number) => Array.from({ length: n }, (_, i) => have?.[i] ?? "");
  return (
    <div lang={lang} style={{ position: "absolute", inset: 0, overflow: "hidden" }}>
      <div style={{ position: "absolute", left: (width - W * scale) / 2, top: (height - H * scale) / 2, width: W, height: H, transform: `scale(${scale})`, transformOrigin: "0 0" }}>
        <FontContext.Provider value={font}>
          <RoomContext.Provider value={up ? 1720 / zoom : 1720}><Scene t={t} x={slots(layer.texts, about.texts.length)} pics={slots(layer.pictures, about.pictures.length)} caps={!!layer.caps} tall={tall} up={up} /></RoomContext.Provider>
        </FontContext.Provider>
      </div>
    </div>
  );
};
