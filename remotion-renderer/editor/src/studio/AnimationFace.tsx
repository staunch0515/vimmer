// An animated shot as it will look: moving in the open shot, a still in the lists. Drawn by the
// renderer's own layer, so what is seen here is what the video shows.
import { useEffect, useMemo, useRef, useState } from "react";
import { Player, Thumbnail } from "@remotion/player";
import { AnimationView } from "../../../src/animations";
import catalog from "../../../src/animations/catalog.json";
import { AssetUrlContext } from "../../../src/assets";
import type { AnimationLayer } from "../../../src/types/timeline";
import type { DramaShot, Format } from "./drama";
import type { Lang } from "./types";

export const ANIMATIONS = catalog.animations;
export const animationOf = (id: string | undefined) => ANIMATIONS.find((a) => a.id === id);
const FPS = 30;
/** A moment at which most of an animation is there. */
const STILL = 0.72;

const Scene = ({ layer, span }: { layer: AnimationLayer; span: number }) => <AnimationView layer={layer} span={span} fps={FPS} />;

type Props = {
  shot: Pick<DramaShot, "animation" | "texts" | "pics" | "caps">;
  language: Lang;
  format: Format;
  moving?: boolean;
  /** URL of a file of the project, and of one that comes with Vimmer. */
  url: (file: string) => string;
  builtIn: (path: string) => string;
};

export const AnimationFace = ({ shot, language, format, moving = false, url, builtIn }: Props) => {
  const box = useRef<HTMLDivElement>(null);
  const [seen, setSeen] = useState(moving);
  useEffect(() => {
    const el = box.current;
    if (!el || seen) return;
    const io = new IntersectionObserver((all) => all.some((e) => e.isIntersecting) && setSeen(true), { rootMargin: "150px" });
    io.observe(el);
    return () => io.disconnect();
  }, [seen]);
  const about = animationOf(shot.animation);
  const span = about ? Math.max(FPS, Math.round((about.to - about.from) * FPS)) : FPS;
  const key = JSON.stringify([shot.animation, shot.texts, shot.pics, shot.caps, language]);
  const props = useMemo(() => ({ span, layer: { id: "a", kind: "animation", name: shot.animation, texts: shot.texts, pictures: shot.pics, caps: shot.caps, lang: language, x: 0, y: 0, width: 1, height: 1 } as unknown as AnimationLayer }), [key, span]);
  const mine = shot.pics ?? [];
  const at = (path: string) => (mine.includes(path) ? url(path) : builtIn(path));
  const latest = useRef(at);
  latest.current = at;
  const assets = useMemo(() => (path: string) => latest.current(path), [key]);
  if (!about) return <div className="sb-blank">Choose an animation</div>;
  const [compositionWidth, compositionHeight] = format === "landscape" ? [1920, 1080] : [1080, 1920];
  const same = { component: Scene, inputProps: props, compositionWidth, compositionHeight, durationInFrames: span, fps: FPS };
  return (
    <div ref={box} className="sb-moves" data-animation={shot.animation}>
      {seen && (
        <AssetUrlContext.Provider value={assets}>
          {moving ? <Player {...same} autoPlay loop initiallyMuted /> : <Thumbnail {...same} frameToDisplay={Math.round(span * STILL)} />}
        </AssetUrlContext.Provider>
      )}
    </div>
  );
};
