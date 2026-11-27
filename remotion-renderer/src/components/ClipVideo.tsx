import { createContext, useContext, useEffect, useLayoutEffect, useRef, type CSSProperties } from "react";
import { Freeze, Internals, OffthreadVideo, useVideoConfig } from "remotion";
import { AssetUrlContext, resolveAsset } from "../assets";
import { clipTimeAt } from "../motion/video";
import { proxyAction, proxyPlanAt, proxySeekTime } from "../motion/proxy";
import type { VideoClip } from "../types/timeline";

// File lengths in ms by src, when the host knows them (the editor learns them from the browser, so
// a preview of an untrimmed clip can loop and freeze). The renderer needs none: the scheduler gives
// every clip a trim_end_ms.
export type ClipLength = (src: string) => number | null;
export const ClipLengthContext = createContext<ClipLength | null>(null);

// The editor preview's proxy playback (never provided in a render). With it, and a proxy for the
// clip's src, the clip is shown by a <video> playing the light preview proxy at normal speed
// (ProxyClipVideo) instead of seeking the original file on every frame. Without it, or without a
// proxy for that src, ClipVideo draws exactly what it always drew.
export type ClipProxy = {
  /** URL of the preview proxy of `src`, or null: draw the clip from the file, frame by frame. */
  proxyUrl: (src: string) => string | null;
  /**
   * Starts a paused element. The host owns this (and every play() call): it must never block,
   * and may decline (the element then stays paused and is seeked frame by frame).
   */
  play: (video: HTMLVideoElement) => void;
  /** The proxy of `src` could not be played (decode error): the host stops offering it. */
  broken: (src: string, error: string) => void;
};
export const ClipProxyContext = createContext<ClipProxy | null>(null);

// A frame number that is a whole frame up to float noise (g * 1000 / fps * fps / 1000) is made
// exact, so a normalized clip is asked for exactly its frame g.
const snapFrame = (at: number): number => (Math.abs(at - Math.round(at)) < 1e-6 ? Math.round(at) : at);

// One video clip, showing the file frame for `frame` of its `span` frames (motion/video.ts). The
// player never runs the clip on its own clock: the frame is chosen here and held with <Freeze>, so
// a chunk shows exactly what a full render shows. Always muted: clip sound is mixed by the Rust core
// (render) or played by the editor's Web Audio mixer from audioPlan's clip items (preview).
export const ClipVideo: React.FC<{ clip: VideoClip; frame: number; span: number; style?: CSSProperties }> = ({
  clip,
  frame,
  span,
  style,
}) => {
  const { fps } = useVideoConfig();
  const url = resolveAsset(clip.src, useContext(AssetUrlContext));
  const fileMs = useContext(ClipLengthContext)?.(clip.src) ?? null;
  const proxy = useContext(ClipProxyContext);
  const proxyUrl = proxy?.proxyUrl(clip.src) ?? null;
  if (proxy && proxyUrl) {
    const proxyStyle: CSSProperties = { display: "block", width: "100%", height: "100%", objectFit: clip.fit ?? "cover", ...style };
    return <ProxyClipVideo clip={clip} frame={frame} span={span} fileMs={fileMs} url={proxyUrl} host={proxy} style={proxyStyle} />;
  }
  const t = clipTimeAt(clip, frame, span, fps, fileMs);
  return (
    <Freeze frame={snapFrame((t.fileMs * fps) / 1000)}>
      <OffthreadVideo
        src={url}
        muted
        style={{ display: "block", width: "100%", height: "100%", objectFit: clip.fit ?? "cover", ...style }}
      />
    </Freeze>
  );
};

// The clip from its preview proxy, played by a muted <video> of its own (not Remotion's media
// tags: the Player never calls play() on it, so every play() goes through `host.play`). Each
// drawn frame, motion/proxy.ts says what the element should do: run at the clip's speed times the
// Player's (corrected when it drifts, jumped back at each loop), or stand paused on the exact frame
// (Player paused, scrubbing, a frame step, the frozen tail, a held scene under a transition: inside
// <Freeze> the Player reads as not playing).
const ProxyClipVideo: React.FC<{
  clip: VideoClip;
  frame: number;
  span: number;
  fileMs: number | null;
  url: string;
  host: ClipProxy;
  style: CSSProperties;
}> = ({ clip, frame, span, fileMs, url, host, style }) => {
  const { fps } = useVideoConfig();
  const playing = Internals.usePlaying();
  const { playbackRate } = Internals.usePlaybackRate();
  const ref = useRef<HTMLVideoElement>(null);
  const lastSegment = useRef<number | null>(null);
  const lastFrame = useRef<number | null>(null);
  // A seek asked while the element is still seeking waits for `seeked` (scrubbing stays responsive).
  const pendingSeek = useRef<number | null>(null);
  const plan = proxyPlanAt(clip, frame, span, fps, fileMs, playbackRate);
  const planTime = useRef(plan.time);
  planTime.current = plan.time;
  const sync = useRef<() => void>(() => undefined);
  sync.current = () => {
    const el = ref.current;
    if (!el || el.error) return;
    const action = proxyAction(
      plan,
      playing,
      { currentTime: el.currentTime, duration: el.duration, paused: el.paused, seeking: el.seeking },
      lastSegment.current,
      el.playbackRate,
      lastFrame.current !== null && lastFrame.current !== frame,
    );
    const seekTo = (t: number) => {
      if (el.seeking) pendingSeek.current = t;
      else el.currentTime = t;
    };
    if (action.pause) el.pause();
    if (action.rate != null) {
      el.defaultPlaybackRate = action.rate;
      el.playbackRate = action.rate;
    }
    // Play before seeking: the host only plays an element that can play now, which a seek undoes.
    if (action.play) {
      host.play(el);
      if (!el.paused && action.seekIfStarted != null) seekTo(action.seekIfStarted);
    }
    if (action.seek != null) seekTo(action.seek);
    lastSegment.current = plan.segment;
    lastFrame.current = frame;
  };
  useLayoutEffect(() => sync.current());
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    el.muted = true;
    const onSeeked = () => {
      const t = pendingSeek.current;
      pendingSeek.current = null;
      if (t != null && Math.abs(el.currentTime - t) > 1e-3) el.currentTime = t;
    };
    // Once the file's length is known, the target can be clamped into it; once it can play, a
    // play that was declined while it loaded is asked again.
    const again = () => sync.current();
    // A paused element that has just loaded is seeked to its frame once more, even when it
    // already reports that time: WebKit (the desktop app) paints nothing for a video that was
    // never played until a seek completes, so the preview stayed black at the start of a clip.
    const onLoaded = () => {
      if (el.paused && !el.seeking) el.currentTime = proxySeekTime(planTime.current, el.duration);
    };
    const onError = () => host.broken(clip.src, el.error?.message || `media error ${el.error?.code ?? "?"}`);
    el.addEventListener("seeked", onSeeked);
    el.addEventListener("loadedmetadata", again);
    el.addEventListener("canplay", again);
    el.addEventListener("loadeddata", onLoaded);
    el.addEventListener("error", onError);
    return () => {
      el.removeEventListener("seeked", onSeeked);
      el.removeEventListener("loadedmetadata", again);
      el.removeEventListener("canplay", again);
      el.removeEventListener("loadeddata", onLoaded);
      el.removeEventListener("error", onError);
      el.pause();
    };
  }, [host, clip.src]);
  return (
    <video
      ref={ref}
      src={url}
      muted
      playsInline
      preload="auto"
      disableRemotePlayback
      data-proxy-clip={clip.src}
      style={style}
    />
  );
};

