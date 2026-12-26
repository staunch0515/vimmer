// Under the video of a storyboard: every scene as a small picture whose width is its time. A click
// goes there. The scenes are the timeline's, so what was split or added under Fine-tune is here too.
import { memo, useMemo, type ReactNode } from "react";

/** The video as it plays, for the page that shows it (App.tsx). */
export type Watching = {
  scenes: { id: string; ms: number }[];
  /** The scene that plays, and how much of it is over (0 to 1). */
  at: number;
  part: number;
  onScene: (index: number) => void;
  /** Where the strip and the card of the scene go: they stand around the preview. */
  strip: HTMLElement | null;
  card: HTMLElement | null;
};

const Pictures = memo(({ scenes, at, still, faces, onScene }: { scenes: Watching["scenes"]; at: number; still: Set<string>; faces: ReactNode[]; onScene: (index: number) => void }) => (
  <>
    {scenes.map((s, n) => (
      <button
        key={s.id}
        type="button"
        className={n === at ? "on" : undefined}
        style={{ flexGrow: s.ms }}
        aria-label={`Shot ${n + 1}${still.has(s.id) ? ", not filmed yet" : ""}`}
        aria-current={n === at || undefined}
        title={`Shot ${n + 1}, ${Math.round(s.ms / 100) / 10} s${still.has(s.id) ? ", not filmed yet" : ""}`}
        data-video-shot={s.id}
        // After a click with the mouse, Space plays; it does not press the shot again.
        onClick={(e) => (e.detail > 0 && e.currentTarget.blur(), onScene(n))}
      >
        {faces[n]}
        {still.has(s.id) && <i data-not-filmed />}
      </button>
    ))}
  </>
));

/** `face` draws a scene; it is asked again only when `version` or the scenes change, not on every frame. */
export const VideoStrip = ({ watch, still, face, version, children }: { watch: Watching; still: string[]; face: (id: string) => ReactNode; version: unknown[]; children: ReactNode }) => {
  const key = watch.scenes.map((s) => `${s.id}:${s.ms}`).join("|");
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const [scenes, faces, open] = useMemo(() => [watch.scenes, watch.scenes.map((s) => face(s.id)), new Set(still)] as const, [key, ...version]);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const onScene = useMemo(() => (n: number) => watch.onScene(n), [key]);
  const total = scenes.reduce((n, s) => n + s.ms, 0) || 1;
  const before = scenes.slice(0, watch.at).reduce((n, s) => n + s.ms, 0);
  const here = before + (scenes[watch.at]?.ms ?? 0) * watch.part;
  return (
    <div className="video-under" data-video-strip={watch.at}>
      <div className="video-strip" role="group" aria-label="The shots of the video: width is time">
        <Pictures scenes={scenes} at={watch.at} still={open} faces={faces} onScene={onScene} />
        <span className="video-head" style={{ left: `${(100 * here) / total}%` }} aria-hidden />
      </div>
      <div className="st-row">{children}</div>
    </div>
  );
};
