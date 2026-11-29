// A still of one scene of the open video, drawn by the real composition (Remotion's Thumbnail),
// so the review of "Save as template" shows each scene as it looks. Drawn only once it scrolls
// into view: a 20-scene video does not draw 20 compositions at once.
import { useEffect, useMemo, useRef, useState } from "react";
import { Thumbnail } from "@remotion/player";
import { Timeline } from "../../../src/compositions/Timeline";
import type { VideoTimeline } from "../../../src/types/timeline";
import { AssetUrlContext } from "../../../src/assets";
import { assetUrlFor } from "../media";
import { timelineToPaths } from "../mediaRefs";
import { pathOfId } from "./session";

type Props = {
  /** The video as the preview plays it (components expanded). */
  timeline: VideoTimeline;
  sceneId: string;
  assetRoot: string | null;
  /** How far into the scene, 0..1. */
  at?: number;
};

/** The timeline of one scene alone, without what belongs to the whole video (transition in,
 *  subtitles, music, voice-over). */
export const sceneAlone = (timeline: VideoTimeline, sceneId: string): VideoTimeline | null => {
  const scene = timeline.scenes.find((s) => s.id === sceneId);
  if (!scene) return null;
  const { transition_in: _t, ...rest } = scene as VideoTimeline["scenes"][number] & { transition_in?: unknown };
  void _t;
  return { ...timeline, scenes: [rest as VideoTimeline["scenes"][number]], subtitles: [], music: undefined, voiceover: undefined } as VideoTimeline;
};

export const SceneStill = ({ timeline, sceneId, assetRoot, at = 0.6 }: Props) => {
  const box = useRef<HTMLDivElement>(null);
  const [seen, setSeen] = useState(false);
  useEffect(() => {
    const el = box.current;
    if (!el || seen) return;
    if (typeof IntersectionObserver === "undefined") {
      setSeen(true);
      return;
    }
    const io = new IntersectionObserver((entries) => entries.some((e) => e.isIntersecting) && setSeen(true), { rootMargin: "200px" });
    io.observe(el);
    return () => io.disconnect();
  }, [seen]);
  const alone = useMemo(() => {
    const t = sceneAlone(timelineToPaths(timeline, pathOfId), sceneId);
    return t;
  }, [timeline, sceneId]);
  const { width, height } = timeline.resolution;
  const fps = timeline.fps || 30;
  const frames = Math.max(1, Math.round(((alone?.scenes[0]?.duration_ms ?? 1000) / 1000) * fps));
  const assetUrl = assetRoot ? assetUrlFor(assetRoot) : null;
  return (
    <div ref={box} className="st-still" style={{ aspectRatio: `${width} / ${height}` }} data-scene-still={sceneId}>
      {seen && alone && (
        <AssetUrlContext.Provider value={assetUrl}>
          <Thumbnail
            component={Timeline as never}
            inputProps={alone as never}
            compositionWidth={width}
            compositionHeight={height}
            durationInFrames={frames}
            fps={fps}
            frameToDisplay={Math.min(frames - 1, Math.round(frames * at))}
            style={{ width: "100%", height: "100%" }}
          />
        </AssetUrlContext.Provider>
      )}
    </div>
  );
};
