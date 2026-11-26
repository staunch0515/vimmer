// Pure math for the editor preview's proxy playback (components/ClipVideo.tsx, ProxyClipVideo).
// Never used by a render: a render shows the scheduler's normalized clip frame by frame.
//
// The preview proxy of a video file (docs/P1-接口约定.md section 2) is the whole source file at a
// constant 30 fps: its frame n is source time n/30 s. So "where in the source" (motion/video.ts
// clipTimeAt) is also "where in the proxy". Instead of seeking that time on every frame, the
// preview lets a <video> element play the proxy at the clip's speed and only corrects it:
// - `run`: whether the picture is moving on this frame. False on the frozen tail (`freeze`, and the
//   end of a `stretch`), where the element is paused on the last clip frame.
// - `segment`: which pass of a `loop` this frame is in. A new segment means the element jumps back
//   to the clip's start (seek), and keeps playing.
// - `rate`: the element's playbackRate, the clip speed (fitted for `stretch`) times the Player's.
//   A rate the element cannot play (negative: the Player playing backwards; outside what browsers
//   accept) gives run false: the element is then paused and seeked on every frame, as before.

import { clipFrames, clipSourceMs, clipTimeAt } from "./video";
import type { VideoClip } from "../types/timeline";

/** Frames per second of every preview proxy (contract section 2). */
export const PROXY_FPS = 30;

/** playbackRate values every browser engine accepts on a media element. */
export const MIN_ELEMENT_RATE = 0.0625;
export const MAX_ELEMENT_RATE = 16;

export type ProxyPlan = {
  /** Source (and proxy) time to show on this frame, in seconds. */
  time: number;
  /** The element's playbackRate while running. */
  rate: number;
  /** The picture moves on this frame (else: pause and hold `time`). */
  run: boolean;
  /** Pass of the clip this frame belongs to (loop); 0 otherwise. */
  segment: number;
};

/**
 * What the proxy element does on frame `frame` of a clip shown `span` frames at `fps`, with the
 * Player at `playerRate`. `fileMs` is the source length when known (needed without trim_end_ms).
 */
export const proxyPlanAt = (
  clip: VideoClip,
  frame: number,
  span: number,
  fps: number,
  fileMs: number | null,
  playerRate = 1,
): ProxyPlan => {
  const t = clipTimeAt(clip, frame, span, fps, fileMs);
  const time = t.fileMs / 1000;
  const rate = t.speed * playerRate;
  const playable = Number.isFinite(rate) && rate >= MIN_ELEMENT_RATE && rate <= MAX_ELEMENT_RATE;
  const sourceMs = clipSourceMs(clip, fileMs);
  const f = Math.max(0, frame);
  if (sourceMs == null) {
    // Length unknown: play straight on (the element holds its last frame at the end).
    return { time, rate, run: playable, segment: 0 };
  }
  const fit = clip.fit_time ?? "freeze";
  const s = Math.max(1, span);
  const frames = fit === "stretch" ? s : Math.min(clipFrames(sourceMs, t.speed, fps), s);
  if (fit === "loop") {
    const segment = Math.floor(f / Math.max(1, frames));
    // A one-frame clip never moves.
    return { time, rate, run: playable && frames > 1, segment };
  }
  // freeze and stretch: moving up to the last clip frame, then held there.
  return { time, rate, run: playable && f < frames - 1, segment: 0 };
};

/**
 * The element time that shows the proxy frame holding source time `time`: the middle of that
 * frame, so a paused seek never lands on the frame before by rounding. Clamped into the file when
 * its `duration` (seconds) is known.
 */
export const proxySeekTime = (time: number, duration?: number | null): number => {
  const n = Math.max(0, Math.floor(time * PROXY_FPS + 1e-6));
  let at = (n + 0.5) / PROXY_FPS;
  if (duration != null && Number.isFinite(duration) && duration > 0) at = Math.min(at, Math.max(0, duration - 0.5 / PROXY_FPS));
  return at;
};

/** How far a running element may drift from the Player before it is seeked back, in seconds. */
export const driftTolerance = (rate: number): number => 0.25 * Math.max(1, Math.abs(rate));

export type ElementState = {
  currentTime: number;
  duration: number;
  paused: boolean;
  seeking: boolean;
};

export type ProxyAction = {
  /** Pause the element (it is playing and should not be). */
  pause: boolean;
  /** Seek the element to this time; null: leave it. */
  seek: number | null;
  /** Ask the element to play (before seeking: see ProxyClipVideo). */
  play: boolean;
  /** When the element did start: seek it here (exactly where the Player is); null: leave it. */
  seekIfStarted: number | null;
  /** Set this playbackRate; null: leave it. */
  rate: number | null;
};

/**
 * What to do with the element on this frame: the plan, whether the Player is playing, the
 * element's state, the segment it was last put in (null: never), and whether the Player's frame
 * moved since the last call. Pure, so the whole policy is unit-tested; ProxyClipVideo only applies
 * it.
 */
export const proxyAction = (
  plan: ProxyPlan,
  playing: boolean,
  el: ElementState,
  lastSegment: number | null,
  currentRate: number,
  advanced = true,
): ProxyAction => {
  const duration = Number.isFinite(el.duration) && el.duration > 0 ? el.duration : null;
  // Past the end of the file (length unknown, or the file is a bit shorter than the manifest says):
  // hold the last frame rather than restart.
  const pastEnd = duration != null && plan.time >= duration - 0.5 / PROXY_FPS;
  const run = playing && plan.run && !pastEnd;
  if (!run) {
    const target = proxySeekTime(plan.time, duration);
    const off = Math.abs(el.currentTime - target) > 0.25 / PROXY_FPS;
    return { pause: !el.paused, seek: off ? target : null, play: false, seekIfStarted: null, rate: null };
  }
  const rate = currentRate !== plan.rate ? plan.rate : null;
  const jumped = lastSegment !== plan.segment;
  const drifted = Math.abs(el.currentTime - plan.time) > driftTolerance(plan.rate);
  // Only corrected when it jumped (a new loop pass, the first frame) or drifted, and not while a
  // seek is still under way (each frame would restart it).
  const correct = (jumped || drifted) && !el.seeking && Math.abs(el.currentTime - plan.time) > 1e-3 ? plan.time : null;
  if (!el.paused) return { pause: false, seek: correct, play: false, seekIfStarted: null, rate };
  // A paused element starts once the Player's clock has really moved (the Player's "play" comes
  // a few frames before its first new frame: starting on it would put the clip ahead for good), and
  // then from exactly the Player's place. That seek comes after play(): a seek before it would
  // drop the element back to "loading", and the host only plays an element that can play now.
  // Not started (declined, or the clock did not move yet): left alone unless far off.
  const startAt = Math.abs(el.currentTime - plan.time) > 0.5 / PROXY_FPS ? plan.time : null;
  return { pause: false, seek: correct, play: advanced, seekIfStarted: advanced ? startAt : null, rate };
};
