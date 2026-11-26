// The preview's proxy playback switch and its guarded play().
//
// Playing a clip's preview proxy as a normal <video> (components/ClipVideo.tsx, ProxyClipVideo)
// is smooth where seeking the original file on every frame is not (4K, HEVC, long GOP). But in the
// desktop app (WKWebView) the page once hung for good inside HTMLMediaElement.play() for audio
// (previewMixer.ts and mediaGate.ts say why). So:
// - It can be switched off at runtime ("流畅预览（代理）" under the preview), persisted.
// - Every play() of a proxy element goes through `playProxy`: muted, never awaited, only once
//   the element can play (no play racing a load), never while a play is still unanswered, never
//   while the play gate holds (mediaGate.ts).
// - A breadcrumb is written right before each play() and removed right after it returns. If the
//   page hangs inside play(), the user has to quit the app and the breadcrumb stays; at the next
//   start proxy playback is switched off, with a note saying why.

import * as gate from "./mediaGate";

const PREF_KEY = "vimmer-preview:proxy-playback";
const CRUMB_KEY = "vimmer-preview:proxy-play-in-progress";
/** A play() promise unanswered this long is reported (it does not block anything). */
const SLOW_PLAY_MS = 4000;

const HAVE_FUTURE_DATA = 3;

const storage = (): Storage | null => {
  try {
    return typeof window === "undefined" ? null : window.localStorage;
  } catch {
    return null;
  }
};

type Listener = () => void;
const listeners = new Set<Listener>();
const notify = () => listeners.forEach((l) => l());

let enabled: boolean = (() => {
  const s = storage();
  try {
    return s?.getItem(PREF_KEY) !== "off";
  } catch {
    return true;
  }
})();

/** Set at start when the last session hung inside a proxy play(). Shown once under the preview. */
let hungLastTime = false;
(() => {
  const s = storage();
  try {
    if (s?.getItem(CRUMB_KEY) != null) {
      s.removeItem(CRUMB_KEY);
      hungLastTime = true;
      enabled = false;
      s.setItem(PREF_KEY, "off");
    }
  } catch {
    /* storage unavailable */
  }
})();

export const proxyPlaybackOn = (): boolean => enabled;

export const setProxyPlayback = (on: boolean): void => {
  enabled = on;
  hungLastTime = false;
  try {
    storage()?.setItem(PREF_KEY, on ? "on" : "off");
  } catch {
    /* storage unavailable */
  }
  notify();
};

/** True when proxy playback was switched off at start because the last session hung in it. */
export const proxyHungLastTime = (): boolean => hungLastTime;

export const onProxyPlayback = (l: Listener): (() => void) => {
  listeners.add(l);
  return () => void listeners.delete(l);
};

const inFlight = new WeakSet<HTMLVideoElement>();
let slowPlays = 0;

/** How many proxy play() calls went unanswered for SLOW_PLAY_MS (diagnostics, shown in the console). */
export const slowProxyPlays = (): number => slowPlays;

/** What `playProxy` decides for an element (pure, tested). */
export type PlayCheck = { paused: boolean; readyState: number; inFlight: boolean; holding: boolean; enabled: boolean };
export const mayPlayProxy = (c: PlayCheck): boolean =>
  c.enabled && c.paused && !c.inFlight && !c.holding && c.readyState >= HAVE_FUTURE_DATA;

/**
 * Starts a paused proxy element, or declines (it stays paused; ProxyClipVideo keeps seeking it
 * frame by frame and asks again on the next frame or its `canplay`). Never awaits.
 */
export const playProxy = (el: HTMLVideoElement): void => {
  if (!mayPlayProxy({ paused: el.paused, readyState: el.readyState, inFlight: inFlight.has(el), holding: gate.holding(), enabled })) return;
  el.muted = true;
  const s = storage();
  let promise: Promise<void> | undefined;
  try {
    s?.setItem(CRUMB_KEY, String(Date.now()));
  } catch {
    /* storage unavailable */
  }
  try {
    promise = el.play();
  } catch (e) {
    console.warn("proxy play", e);
  } finally {
    try {
      s?.removeItem(CRUMB_KEY);
    } catch {
      /* storage unavailable */
    }
  }
  if (!promise) return;
  inFlight.add(el);
  const slow = window.setTimeout(() => {
    slowPlays += 1;
    console.warn(`proxy play() unanswered after ${SLOW_PLAY_MS} ms`, el.currentSrc);
  }, SLOW_PLAY_MS);
  promise.then(
    () => undefined,
    (e: unknown) => {
      // A pause() before the play started, or the element left the page: expected while scrubbing.
      const msg = e instanceof Error ? e.message : String(e);
      if (!/interrupted|aborted|removed from the document/i.test(msg)) console.warn("proxy play", msg);
    },
  ).finally(() => {
    window.clearTimeout(slow);
    inFlight.delete(el);
  });
};
