import assert from "node:assert/strict";
import { test } from "node:test";
import { createElement, isValidElement, type ReactElement, type ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { Audio, Sequence } from "remotion";
import "./support/tsx.mjs";
import type { AudioItem } from "../src/audioPlan.ts";
// The composition and the plan import their modules without extensions (and .tsx): loaded through
// the test hooks registered above.
const { Timeline } = await import("../src/compositions/Timeline.tsx");
const { PreviewAudioContext, audioPlan, clipSound, duckFactor, musicVolume } = await import("../src/audioPlan.ts");
const { AudioLengthsContext } = await import("../src/voiceover.ts");
import {
  BufferCache,
  LoadError,
  MAX_VIDEO_AUDIO_BYTES,
  PreviewMixer,
  bufferBytes,
  gainAt,
  planVoice,
  planKey,
  type ContextLike,
  type GainLike,
  type SourceLike,
} from "../editor/src/previewMixer.ts";
import type { Scene, VideoTimeline } from "../src/types/timeline.ts";

const FPS = 30;
const scene = (id: string, ms: number, p: Partial<Scene> = {}): Scene =>
  ({ id, duration_ms: ms, text: id, highlights: [], image: null, ...p }) as Scene;

// 3 scenes (2 s, 3 s, 1 s = 180 frames) with scene audio (one late, one early), sound effects, two
// voice-over clips (trims, gain) and faded music.
const timeline = {
  version: 1,
  fps: FPS,
  resolution: { width: 1920, height: 1080 },
  scenes: [
    scene("a", 2000, { audio: { source: "assets/a.wav", offset_ms: 500 } } as Partial<Scene>),
    scene("b", 3000, { audio: { source: "assets/b.wav", offset_ms: -1000 }, sfx: [{ src: "sfx/pop.wav", at_ms: 100 }, { src: "sfx/w.wav", at_ms: 9000, volume: 0.3 }] } as Partial<Scene>),
    scene("c", 1000),
  ],
  subtitles: [],
  voiceover: [
    { id: "v1", source: "assets/recordings/vo-1.wav", start_ms: 1000, trim_start_ms: 400, trim_end_ms: 600, gain: 1.5 },
    { id: "v2", source: "assets/recordings/vo-2.wav", start_ms: 4000 },
  ],
  music: { source: "music/bed.mp3", volume: 0.5, fade_in_ms: 1000, fade_out_ms: 2000 },
} as unknown as VideoTimeline;
const lengths = { "assets/recordings/vo-1.wav": 3000 };
const url = (p: string) => `asset://${p}`;

// ---------------------------------------------------------------- the composition's <Audio> elements

type Found = { src: string; from: number; lo: number; until: number | null; trimBefore: number; volume: unknown; loop: boolean };

/**
 * Walks the element tree Timeline returns: each <Audio> with where its Sequences put it: `from` is
 * its own Sequence start (file position = frame − from + trimBefore), `lo` the first frame every
 * enclosing Sequence shows, `until` the first frame one of them hides.
 */
const audiosOf = (node: ReactNode, from = 0, lo = 0, until: number | null = null, out: Found[] = []): Found[] => {
  if (Array.isArray(node)) {
    for (const n of node) audiosOf(n, from, lo, until, out);
    return out;
  }
  if (!isValidElement(node)) return out;
  const el = node as ReactElement<Record<string, unknown> & { children?: ReactNode }>;
  if (el.type === Audio) {
    const p = el.props as { src: string; trimBefore?: number; volume?: unknown; loop?: boolean };
    out.push({ src: p.src, from, lo, until, trimBefore: p.trimBefore ?? 0, volume: p.volume, loop: !!p.loop });
    return out;
  }
  if (el.type === Sequence) {
    const p = el.props as { from?: number; durationInFrames?: number };
    const start = from + (p.from ?? 0);
    const end = p.durationInFrames === undefined ? null : start + p.durationInFrames;
    const capped = until === null ? end : end === null ? until : Math.min(until, end);
    return audiosOf(el.props.children, start, Math.max(lo, start), capped, out);
  }
  return audiosOf(el.props.children, from, lo, until, out);
};

/** Timeline's returned tree, rendered inside a component so its hooks (contexts) run. */
const timelineTree = (preview: boolean): ReactNode => {
  let tree: ReactNode = null;
  const Capture = () => {
    tree = (Timeline as unknown as (p: VideoTimeline) => ReactNode)(timeline);
    return null;
  };
  renderToStaticMarkup(
    createElement(
      AudioLengthsContext.Provider,
      { value: lengths },
      createElement(PreviewAudioContext.Provider, { value: preview }, createElement(Capture)),
    ),
  );
  return tree;
};

test("renders keep every <Audio> (no preview flag); the preview draws none", () => {
  const render = audiosOf(timelineTree(false));
  assert.equal(render.length, 7); // 2 scene audio, 2 sfx, 2 voice-over, music
  assert.deepEqual(audiosOf(timelineTree(true)), []);
  // The default context is the render's.
  let flag: boolean | null = null;
  const Read = () => {
    flag = (PreviewAudioContext as unknown as { _currentValue: boolean })._currentValue;
    return null;
  };
  renderToStaticMarkup(createElement(Read));
  assert.equal(flag, false);
});

test("the plan is exactly where the composition's <Audio> elements sound", () => {
  const els = audiosOf(timelineTree(false));
  const plan = audioPlan(timeline, null, lengths);
  assert.equal(plan.length, els.length);
  for (const el of els) {
    const item = plan.find((i) => i.url === el.src);
    assert.ok(item, el.src);
    assert.equal(item.from, el.lo, el.src);
    assert.equal(item.from - item.fileStart, el.from - el.trimBefore, el.src); // same file position at every frame
    assert.equal(item.until, el.until, el.src);
    assert.equal(item.loop, el.loop);
    if (typeof el.volume === "function") assert.equal(typeof item.gain, "function");
    else assert.equal(item.gain, el.volume ?? 1, el.src);
  }
});

test("audioPlan: offsets, trims, gains and fades", () => {
  const plan = Object.fromEntries(audioPlan(timeline, url, lengths).map((i) => [i.key, i]));
  // Scene a: from 0, offset 0.5 s → starts at 15, cut at the scene end (60).
  assert.deepEqual({ ...plan["scene:a"], gain: plan["scene:a"].gain }, { key: "scene:a", url: "asset://assets/a.wav", from: 15, until: 60, fileStart: 0, gain: 1, loop: false });
  // Scene b: from 60, offset −1 s → starts at the scene's first frame, 30 frames into the file.
  assert.equal(plan["scene:b"].from, 60);
  assert.equal(plan["scene:b"].fileStart, 30);
  assert.equal(plan["scene:b"].until, 150);
  // Sound effects ring past the cut; a late one is held to the scene's last frame.
  assert.deepEqual([plan["sfx:b:0"].from, plan["sfx:b:0"].until, plan["sfx:b:0"].gain], [63, null, 0.8]);
  assert.deepEqual([plan["sfx:b:1"].from, plan["sfx:b:1"].gain], [149, 0.3]);
  // Voice-over 1: 3 s file, 0.4 s off the start, 0.6 s off the end → 2 s from frame 30.
  assert.deepEqual([plan["vo:v1"].from, plan["vo:v1"].until, plan["vo:v1"].fileStart, plan["vo:v1"].gain], [30, 90, 12, 1.5]);
  // Voice-over 2: length unknown → plays to the end of its file.
  assert.equal(plan["vo:v2"].until, null);
  // Music: the same fade function as the composition's.
  const m = plan.music;
  assert.equal(m.loop, true);
  const ref = musicVolume(timeline.music!, timeline);
  for (const f of [0, 15, 30, 100, 150, 165, 180]) assert.equal((m.gain as (f: number) => number)(f), ref(f));
});

// ---------------------------------------------------------------- scheduling math

const item = (p: Partial<AudioItem>): AudioItem => ({ key: "k", url: "u", from: 0, until: null, fileStart: 0, gain: 1, loop: false, ...p });
const clock = (frame: number, rate = 1) => ({ frame, fps: FPS, rate, endFrame: 300 });

test("planVoice: start ahead, seek mid-clip, trims, cuts, file end, rate", () => {
  // Starts 1 s after the playhead, at its trim.
  assert.deepEqual(planVoice(item({ from: 60, until: 120, fileStart: 12 }), clock(30), 5), { when: 1, offset: 0.4, stopAt: 3, loopStart: null, loopEnd: null, rate: 1, startFrame: 60 });
  // Seek into the middle: plays now, 0.4 + 1 s into the file, stops at its end.
  assert.deepEqual(planVoice(item({ from: 60, until: 120, fileStart: 12 }), clock(90), 5), { when: 0, offset: 1.4, stopAt: 1, loopStart: null, loopEnd: null, rate: 1, startFrame: 90 });
  // Fractional anchor frames are kept.
  assert.ok(Math.abs(planVoice(item({ from: 0 }), clock(15.5), 5)!.offset - 15.5 / 30) < 1e-12);
  // Past its cut, or past the end of its file: nothing.
  assert.equal(planVoice(item({ from: 60, until: 120 }), clock(120), 5), null);
  assert.equal(planVoice(item({ from: 0 }), clock(160), 5), null);
  // No cut: stops with the composition.
  assert.equal(planVoice(item({ from: 0 }), clock(0), 50)!.stopAt, 10);
  // Double speed: half the wall time to reach it and to the cut; the file offset is the same.
  assert.deepEqual(planVoice(item({ from: 60, until: 120 }), clock(30, 2), 5), { when: 0.5, offset: 0, stopAt: 1.5, loopStart: null, loopEnd: null, rate: 1, startFrame: 60 });
  // Reverse or stopped: silent.
  assert.equal(planVoice(item({}), clock(0, -1), 5), null);
  assert.equal(planVoice(item({}), clock(0, 0), 5), null);
});

test("planVoice: looping music wraps at floor(length × fps) frames", () => {
  // A 2.51 s file loops every 75 frames (2.5 s).
  const m = item({ loop: true });
  assert.deepEqual(planVoice(m, clock(80), 2.51), { when: 0, offset: 5 / 30, stopAt: (300 - 80) / 30, loopStart: 0, loopEnd: 2.5, rate: 1, startFrame: 80 });
  assert.equal(planVoice(m, clock(150), 2.51)!.offset, 0);
});

test("gainAt: numbers, Remotion's per-loop volume frame, never negative", () => {
  assert.equal(gainAt(item({ gain: 1.5 }), 10, 1, FPS), 1.5);
  assert.equal(gainAt(item({ gain: -1 }), 10, 1, FPS), 0);
  const fadeIn = (f: number) => Math.min(1, f / 30);
  // Looped: the volume frame restarts every loop (Remotion's "repeat"), as the preview did.
  assert.equal(gainAt(item({ gain: fadeIn, loop: true }), 15, 2, FPS), 0.5);
  assert.equal(gainAt(item({ gain: fadeIn, loop: true }), 75, 2, FPS), 0.5);
  // Not looped: the frame inside its Sequence, plus the trim.
  assert.equal(gainAt(item({ gain: fadeIn, from: 30, fileStart: 6 }), 39, 2, FPS), 0.5);
});

// ---------------------------------------------------------------- the decoded-buffer cache

const buf = (seconds: number, channels = 1) => ({ duration: seconds, length: seconds * 48000, numberOfChannels: channels });

test("BufferCache: one load per URL, shared by concurrent asks", async () => {
  let loads = 0;
  const c = new BufferCache(async (u: string) => {
    loads++;
    return buf(u.length);
  });
  const [a, b] = await Promise.all([c.ensure("abc"), c.ensure("abc")]);
  assert.equal(a, b);
  await c.ensure("abc");
  assert.equal(loads, 1);
  assert.equal(c.bytes(), bufferBytes(buf(3)));
});

test("BufferCache: evicts least recently used past the budget, never what is kept", async () => {
  const budget = bufferBytes(buf(10)) * 2;
  const c = new BufferCache(async () => buf(10), budget);
  await c.ensure("a");
  await c.ensure("b");
  c.get("a"); // a is now more recent than b
  await c.ensure("c");
  assert.deepEqual(["a", "b", "c"].map((u) => c.has(u)), [true, false, true]);
  // Kept URLs stay even over budget.
  await c.ensure("d", new Set(["a", "c"]));
  assert.ok(c.has("a") && c.has("c") && c.has("d"));
  c.evict(new Set(["d"]));
  assert.ok(c.bytes() <= budget);
  assert.ok(c.has("d"));
});

test("BufferCache: a failed load is not retried at once", async () => {
  let now = 0;
  let loads = 0;
  const c = new BufferCache(
    async () => {
      loads++;
      throw new Error("404");
    },
    1e9,
    () => now,
  );
  assert.equal(await c.ensure("x"), null);
  assert.equal(await c.ensure("x"), null);
  assert.equal(loads, 1);
  now = 6000;
  await c.ensure("x");
  assert.equal(loads, 2);
});

// ---------------------------------------------------------------- the mixer, on a fake Web Audio

type Started = { url: string; when: number; offset: number; stop: number | null; loopStart: number | null; loopEnd: number | null; rate: number; gain: GainLike; stopped: boolean };

const fakeAudio = () => {
  const started: Started[] = [];
  let resumes = 0;
  const param = () => ({ value: 1, events: [] as [number, number][], setValueAtTime(v: number, t: number) { this.events.push([v, t]); }, cancelScheduledValues() {} });
  const ctx: ContextLike & { currentTime: number } = {
    currentTime: 100,
    state: "suspended",
    destination: {},
    createGain: () => ({ gain: param(), connect: () => undefined, disconnect: () => undefined }),
    createBufferSource: () => {
      const rec: Partial<Started> = {};
      const src: SourceLike = {
        buffer: null,
        loop: false,
        loopStart: 0,
        loopEnd: 0,
        playbackRate: { value: 1 },
        onended: null,
        connect: (g: unknown) => {
          rec.gain = g as GainLike;
        },
        disconnect: () => undefined,
        start(when: number, offset: number) {
          Object.assign(rec, { url: (this.buffer as { url: string }).url, when, offset, stop: null, loopStart: this.loop ? this.loopStart : null, loopEnd: this.loop ? this.loopEnd : null, rate: this.playbackRate.value, stopped: false });
          started.push(rec as Started);
        },
        stop(when?: number) {
          if (when === undefined) rec.stopped = true;
          else rec.stop = when;
        },
      };
      return src;
    },
    resume: async () => {
      resumes++;
      ctx.state = "running";
    },
  };
  return { ctx, started, resumes: () => resumes };
};

const settle = () => new Promise((r) => setTimeout(r, 0));

const mixerWith = (lengthsSec: Record<string, number>) => {
  const fake = fakeAudio();
  let decodes = 0;
  const timers: (() => void)[] = [];
  const m = new PreviewMixer({
    createContext: () => fake.ctx,
    decode: async (_ctx, u) => {
      decodes++;
      return { ...buf(lengthsSec[u] ?? 1), url: u };
    },
    setTimer: (fn) => (timers.push(fn), timers.length),
    clearTimer: () => undefined,
  });
  return { m, fake, decodes: () => decodes, tick: () => timers.forEach((t) => t()) };
};

test("mixer: play schedules each sound at its frame; late decodes join at the right offset", async () => {
  const { m, fake } = mixerWith({ "a.wav": 4, "b.wav": 4 });
  m.setPlan([item({ key: "a", url: "a.wav", from: 30, until: 90, fileStart: 6 }), item({ key: "b", url: "b.wav", from: 0 })], FPS, 300);
  m.play(15);
  assert.equal(fake.resumes(), 1);
  await settle(); // decodes resolve → the tick runs again (the playhead is still at 15 by the fake clock)
  const a = fake.started.find((s) => s.url === "a.wav")!;
  const b = fake.started.find((s) => s.url === "b.wav")!;
  assert.deepEqual([a.when, a.offset, a.stop], [100.5, 0.2, 102.5]);
  assert.deepEqual([b.when, b.offset], [100, 0.5]);
});

test("mixer: seek while playing restarts at the new frame; pause stops; the context is resumed once", async () => {
  const { m, fake } = mixerWith({ "a.wav": 10 });
  m.setPlan([item({ key: "a", url: "a.wav", from: 0, until: 300 })], FPS, 300);
  m.play(0);
  await settle();
  assert.equal(fake.started.length, 1);
  fake.ctx.currentTime += 1;
  m.seek(150);
  assert.equal(fake.started[0].stopped, true);
  assert.equal(fake.started.length, 2);
  assert.deepEqual([fake.started[1].when, fake.started[1].offset], [101, 5]);
  m.pause();
  assert.equal(fake.started[1].stopped, true);
  assert.deepEqual(m.activeKeys(), []);
  m.play(150);
  assert.equal(fake.resumes(), 1);
});

test("mixer: small drift is left alone, large drift re-anchors to the Player's frame", async () => {
  const { m, fake } = mixerWith({ "a.wav": 10 });
  m.setPlan([item({ key: "a", url: "a.wav" })], FPS, 300);
  m.play(0);
  await settle();
  fake.ctx.currentTime += 1; // audio clock says frame 30
  m.frame(29);
  assert.equal(fake.started.length, 1);
  m.frame(45); // 0.5 s off
  assert.equal(fake.started.length, 2);
  assert.equal(fake.started[1].offset, 1.5);
});

test("mixer: rate change re-anchors with the new playback rate", async () => {
  const { m, fake } = mixerWith({ "a.wav": 10 });
  m.setPlan([item({ key: "a", url: "a.wav", from: 60, until: 120 })], FPS, 300);
  m.play(0);
  await settle();
  assert.equal(fake.started.length, 0); // 2 s away: beyond the lookahead
  m.setRate(2);
  await settle();
  const s = fake.started.at(-1)!;
  assert.deepEqual([s.when, s.rate, s.stop], [101, 2, 102]);
});

test("mixer: an edit that sounds the same keeps playing; a real change restarts", async () => {
  const { m, fake } = mixerWith({ "a.wav": 10 });
  const fade = () => (f: number) => Math.min(1, f / 30);
  m.setPlan([item({ key: "a", url: "a.wav", gain: fade(), loop: true })], FPS, 300);
  m.play(0);
  await settle();
  m.setPlan([item({ key: "a", url: "a.wav", gain: fade(), loop: true })], FPS, 300);
  assert.equal(fake.started.length, 1);
  m.setPlan([item({ key: "a", url: "a.wav", gain: 0.5, loop: true })], FPS, 300);
  assert.equal(fake.started.length, 2);
  assert.equal(planKey([item({ gain: fade() })]), planKey([item({ gain: fade() })]));
});

test("mixer: music fades step per frame; the Player's volume and mute act on the master", async () => {
  const { m, fake } = mixerWith({ "m.wav": 30 });
  m.setPlan([item({ key: "m", url: "m.wav", gain: (f) => Math.min(1, f / 30) * 0.5, loop: true })], FPS, 300);
  m.play(0);
  await settle();
  const g = fake.started[0].gain.gain as unknown as { value: number; events: [number, number][] };
  assert.equal(g.value, 0);
  // 1.5 s lookahead → frames 0..45 stepped, each at its time.
  assert.deepEqual(g.events[15], [0.25, 100.5]);
  assert.deepEqual(g.events.at(-1), [0.5, 101.5]);
  m.setVolume(0.4, false);
  m.setVolume(0.4, true);
  // (the master gain is the first gain the context made)
});

test("mixer: playOnce plays a file to the end and can be stopped", async () => {
  const { m, fake } = mixerWith({ "t.wav": 2 });
  let ended = 0;
  const stop = m.playOnce("t.wav", () => ended++);
  await settle();
  assert.equal(fake.started.length, 1);
  stop();
  assert.equal(fake.started[0].stopped, true);
  assert.equal(ended, 0);
  const errors: string[] = [];
  const bad = new PreviewMixer({
    createContext: () => fake.ctx,
    decode: async () => {
      throw new Error("x");
    },
  });
  bad.playOnce("missing.wav", (e) => e && errors.push(e));
  await settle();
  await settle();
  assert.equal(errors.length, 1);
});

// ---------------------------------------------------------------- video clip sound and ducking

test("clipSound: from the clip's first frame, trims, speed, freeze/loop/stretch, muted", () => {
  // 6 s file, freeze, scene of 300 frames: sounds the 180 clip frames, then silent.
  assert.deepEqual(clipSound({ src: "c.mp4", volume: 0.5 }, 60, 300, FPS, 6000), { from: 60, until: 240, fileStart: 0, loop: false, rate: 1 });
  // Longer than its scene: cut with the scene.
  assert.equal(clipSound({ src: "c.mp4", volume: 1 }, 0, 90, FPS, 6000)!.until, 90);
  // Trim 1..3 s at 2×: 30 frames, from 1 s into the file.
  assert.deepEqual(clipSound({ src: "c.mp4", volume: 1, trim_start_ms: 1000, trim_end_ms: 3000, speed: 2 }, 0, 300, FPS, 6000), { from: 0, until: 30, fileStart: 30, loop: false, rate: 2 });
  // Loop: repeats every clip length with the picture, to the scene end.
  assert.deepEqual(clipSound({ src: "c.mp4", volume: 1, fit_time: "loop", trim_start_ms: 500 }, 0, 300, FPS, 2500), { from: 0, until: 300, fileStart: 15, loop: true, rate: 1, loopFrames: 60 });
  // Loop of a clip as long as the scene: plain.
  assert.equal(clipSound({ src: "c.mp4", volume: 1, fit_time: "loop" }, 0, 60, FPS, 2000)!.loop, false);
  // Stretch: the fitted speed (4 s of file over 2 s of scene = 2×).
  assert.deepEqual(clipSound({ src: "c.mp4", volume: 1, fit_time: "stretch" }, 0, 60, FPS, 4000), { from: 0, until: 60, fileStart: 0, loop: false, rate: 2 });
  // Muted (the default) or an empty span: no sound.
  assert.equal(clipSound({ src: "c.mp4" }, 0, 300, FPS, 6000), null);
  assert.equal(clipSound({ src: "c.mp4", volume: 0 }, 0, 300, FPS, 6000), null);
  // Length not measured yet: straight on, cut at the span.
  assert.deepEqual(clipSound({ src: "c.mp4", volume: 1, fit_time: "loop", speed: 1.5 }, 0, 300, FPS, null), { from: 0, until: 300, fileStart: 0, loop: false, rate: 1.5 });
});

test("audioPlan: scene and layer clips with a volume sound; muted ones do not", () => {
  const t = {
    ...timeline,
    voiceover: [],
    scenes: [
      scene("a", 2000, { video: { src: "assets/bg.mp4", volume: 0.7, fit_time: "loop" } } as Partial<Scene>),
      scene("b", 3000, {
        video: { src: "assets/quiet.mp4" },
        layers: [{ id: "pip", kind: "video", src: "assets/pip.mp4", volume: 0.4, x: 0, y: 0, width: 0.3, start_ms: 1000 }],
      } as Partial<Scene>),
    ],
  } as unknown as VideoTimeline;
  const lengths: Record<string, number> = { "assets/bg.mp4": 1000, "assets/pip.mp4": 10_000 };
  const plan = Object.fromEntries(audioPlan(t, url, null, (src) => lengths[src] ?? null).map((i) => [i.key, i]));
  assert.deepEqual(Object.keys(plan).sort(), ["clip:a", "clip:b:pip", "music"]);
  assert.deepEqual(
    { ...plan["clip:a"] },
    { key: "clip:a", url: "asset://assets/bg.mp4", from: 0, until: 60, fileStart: 0, loop: true, rate: 1, loopFrames: 30, gain: 0.7, video: true },
  );
  // The layer starts 1 s into scene b (frame 60 + 30) and runs to the scene end.
  assert.deepEqual([plan["clip:b:pip"].from, plan["clip:b:pip"].until, plan["clip:b:pip"].gain], [90, 150, 0.4]);
});

test("duckFactor: mirrors duck.rs (merge, attack before the onset, release after, linear in dB)", () => {
  const d = duckFactor([[1000, 2000]], undefined)!;
  const db = (ms: number) => 20 * Math.log10(d(ms));
  assert.ok(Math.abs(db(0)) < 1e-9);
  assert.ok(Math.abs(db(900) - -6) < 1e-9); // halfway down the 200 ms attack
  assert.ok(Math.abs(db(1000) - -12) < 1e-9); // fully down at the onset
  assert.ok(Math.abs(db(2200) - -6) < 1e-9); // halfway up the 400 ms release
  assert.ok(Math.abs(db(2400)) < 1e-9);
  // Gaps shorter than attack + release are bridged.
  const merged = duckFactor([[0, 1000], [1500, 2000]], undefined)!;
  assert.ok(Math.abs(20 * Math.log10(merged(1250)) - -12) < 1e-9);
  // Off, zero depth or nothing to duck under: no envelope.
  assert.equal(duckFactor([[0, 1000]], { enabled: false }), null);
  assert.equal(duckFactor([[0, 1000]], { depth_db: 0 }), null);
  assert.equal(duckFactor([], undefined), null);
  assert.ok(Math.abs(20 * Math.log10(duckFactor([[0, 1000]], { depth_db: -20 })!(500)) - -20) < 1e-9);
});

test("audioPlan: the music ducks under scene audio, the voice-over and clip sound", () => {
  const t = {
    ...timeline,
    scenes: [scene("a", 2000), scene("b", 2000, { video: { src: "assets/bg.mp4", volume: 1 } } as Partial<Scene>), scene("c", 2000)],
    voiceover: [],
    music: { source: "music/bed.mp3", volume: 1, fade_in_ms: 0, fade_out_ms: 0 },
  } as unknown as VideoTimeline;
  const m = audioPlan(t, url, null, () => 1000).find((i) => i.key === "music")!;
  // Clip sound: frames 60..90 (1 s of file) → down there, up again before and after.
  assert.equal(gainAt(m, 0, 30, FPS), 1);
  assert.ok(Math.abs(gainAt(m, 75, 30, FPS) - 10 ** (-12 / 20)) < 1e-9);
  assert.equal(gainAt(m, 150, 30, FPS), 1);
  // Without anything to duck under, the music item is as before (no duck).
  assert.equal(audioPlan({ ...t, scenes: [scene("a", 2000)] } as VideoTimeline, url, null).find((i) => i.key === "music")!.duck, undefined);
});

test("planVoice: a clip plays at its speed and loops its own part of the file", () => {
  // Loop of frames [15, 15 + 60×1) in file frames, every 60 timeline frames; at frame 70 it is 10 frames in.
  const c = item({ loop: true, fileStart: 15, loopFrames: 60, rate: 1 });
  assert.deepEqual(planVoice(c, clock(70), 10), { when: 0, offset: 25 / 30, stopAt: (300 - 70) / 30, loopStart: 0.5, loopEnd: 2.5, rate: 1, startFrame: 70 });
  // 2×: 30 timeline frames in = 60 file frames in.
  const fast = item({ from: 0, until: 300, fileStart: 0, rate: 2 });
  assert.equal(planVoice(fast, clock(30), 10)!.offset, 2);
  assert.equal(planVoice(fast, clock(30), 10)!.rate, 2);
});

test("mixer: a clip's speed multiplies the Player's rate; its loop region is set", async () => {
  const { m, fake } = mixerWith({ "c.mp4": 10 });
  m.setPlan([item({ key: "c", url: "c.mp4", loop: true, fileStart: 15, loopFrames: 30, rate: 1.5, video: true })], FPS, 300);
  m.setRate(2);
  m.play(0);
  await settle();
  const s = fake.started[0];
  assert.equal(s.rate, 3);
  assert.deepEqual([s.loopStart, s.loopEnd], [0.5, 0.5 + 1.5]);
});

test("mixer: a video too large (or without sound) is not fetched again and gets a note", async () => {
  const fake = fakeAudio();
  const asked: (number | undefined)[] = [];
  const m = new PreviewMixer({
    createContext: () => fake.ctx,
    decode: async (_ctx, u, maxBytes) => {
      asked.push(maxBytes);
      if (u === "big.mp4") throw new LoadError("{name} is too large", true);
      if (u === "mute.mp4") throw new Error("EncodingError");
      return { ...buf(5), url: u };
    },
    setTimer: () => 1,
    clearTimer: () => undefined,
  });
  let notified = 0;
  m.onProblems(() => notified++);
  m.setPlan(
    [
      item({ key: "big", url: "big.mp4", video: true, until: 300 }),
      item({ key: "mute", url: "mute.mp4", video: true, until: 300 }),
      item({ key: "vo", url: "vo.wav", until: 300 }),
    ],
    FPS,
    300,
  );
  m.play(0);
  await settle();
  await settle();
  // Only video sounds are size-capped.
  assert.deepEqual(asked.sort(), [MAX_VIDEO_AUDIO_BYTES, MAX_VIDEO_AUDIO_BYTES, undefined]);
  assert.deepEqual(m.activeKeys(), ["vo"]);
  assert.equal(m.currentProblems().length, 2);
  assert.match(m.currentProblems()[0], /^big\.mp4 is too large$/);
  assert.ok(notified >= 2);
  // Never retried, unlike a missing file.
  m.seek(10);
  await settle();
  assert.equal(asked.length, 3);
  // Out of the plan: no note.
  m.setPlan([item({ key: "vo", url: "vo.wav", until: 300 })], FPS, 300);
  assert.deepEqual(m.currentProblems(), []);
});
