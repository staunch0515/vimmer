import { createContext } from "react";
import { interpolate } from "remotion";
import { resolveAsset, type AssetUrl } from "./assets";
import { layoutScenes, msToFrames, totalFrames } from "./layout";
import { DEFAULT_SFX_VOLUME, sfxFrame } from "./motion/sfx";
import { clipFrames, clipGain } from "./voiceover";
import { clipFrames as videoClipFrames, clipSourceMs } from "./motion/video";
import { layerFrames } from "./motion/layers";
import type { Duck, Music, VideoClip, VideoTimeline } from "./types/timeline";

// The preview's sound, as data. The composition places one Remotion <Audio> per sound; in the
// editor's preview those media elements are replaced by a Web Audio mixer (editor/src/previewMixer.ts),
// because WKWebView's media elements can deadlock its WebContent and GPU processes (see
// side-session notes preview-audio.md). The mixer plays exactly this plan.
//
// Two things the plan has that the composition's <Audio> elements do not (the render gets them
// from the Rust core's mix, vimmer-scheduler/src/audio.rs): the sound of video clips with a
// `volume` (scene backgrounds and video layers; the composition's clips are always muted), and the
// music ducking under the scene audio, the voice-over and those clips (duck.rs).

/**
 * True only inside the editor's Player: the composition then draws no <Audio> and the editor's
 * Web Audio mixer plays `audioPlan(...)` instead. Renders never set it, so render output is unchanged.
 */
export const PreviewAudioContext = createContext<boolean>(false);

/** Gain at a frame: the music volume, faded in and out at the timeline's ends. */
export const musicVolume = (music: Music, timeline: VideoTimeline) => {
  const total = totalFrames(timeline);
  const fadeIn = msToFrames(music.fade_in_ms, timeline.fps);
  const fadeOut = msToFrames(music.fade_out_ms, timeline.fps);
  return (frame: number): number => {
    const inGain = fadeIn > 0 ? interpolate(frame, [0, fadeIn], [0, 1], { extrapolateLeft: "clamp", extrapolateRight: "clamp" }) : 1;
    const outGain =
      fadeOut > 0 ? interpolate(frame, [total - fadeOut, total], [1, 0], { extrapolateLeft: "clamp", extrapolateRight: "clamp" }) : 1;
    return music.volume * Math.min(inGain, outGain);
  };
};

/** One sound of the preview, in timeline frames. */
export type AudioItem = {
  key: string;
  url: string;
  /** First frame it sounds on. */
  from: number;
  /** Frame it stops at (exclusive); null = when the file ends (or the composition does). */
  until: number | null;
  /** File position at `from`, in frames. */
  fileStart: number;
  /**
   * Gain: a number, or a function of the frame passed to Remotion's volume prop. For a looped
   * sound that frame restarts with every loop, as Remotion's `<Audio loop>` does ("repeat").
   */
  gain: number | ((frame: number) => number);
  /** Loops forever (music). Remotion loops every floor(file length × fps) frames. */
  loop: boolean;
  /** File frames per timeline frame (a clip's speed); absent: 1. */
  rate?: number;
  /** With `loop`: the loop's length in timeline frames (a clip loops with its picture); absent: the file's. */
  loopFrames?: number;
  /** The sound of a video file (decoded with a size limit, editor/src/previewMixer.ts). */
  video?: boolean;
  /** Ducking: a factor on the gain at a timeline frame (not restarted by loops). */
  duck?: (frame: number) => number;
};

/**
 * Where a clip's sound plays in its scene or layer, `span` frames from `from`: from the clip's first
 * frame, at its speed (fitted for stretch), looped with the picture, silent after its last frame
 * when it freezes. Mirrors motion/video.ts clipTimeAt, which places its picture; `fileMs` is the
 * file's length when known (needed without trim_end_ms for loop and stretch). Null: no sound.
 */
export const clipSound = (
  clip: VideoClip,
  from: number,
  span: number,
  fps: number,
  fileMs: number | null,
): Pick<AudioItem, "from" | "until" | "fileStart" | "loop" | "rate" | "loopFrames"> | null => {
  if (!((clip.volume ?? 0) > 0) || span <= 0) return null;
  const fileStart = ((clip.trim_start_ms ?? 0) * fps) / 1000;
  const sourceMs = clipSourceMs(clip, fileMs);
  const fit = clip.fit_time ?? "freeze";
  if (sourceMs == null) {
    // Length unknown (being measured): straight on, until the file or the span ends.
    return { from, until: from + span, fileStart, loop: false, rate: clip.speed ?? 1 };
  }
  if (sourceMs <= 0) return null;
  if (fit === "stretch") return { from, until: from + span, fileStart, loop: false, rate: sourceMs / ((span * 1000) / fps) };
  const speed = clip.speed ?? 1;
  const frames = videoClipFrames(sourceMs, speed, fps);
  if (fit === "loop" && frames < span) return { from, until: from + span, fileStart, loop: true, rate: speed, loopFrames: frames };
  return { from, until: from + Math.min(frames, span), fileStart, loop: false, rate: speed };
};

/** The render's ducking defaults (vimmer-dsl Duck). */
const DUCK = { enabled: true, depth_db: -12, attack_ms: 200, release_ms: 400 };

/**
 * The music's ducking factor at a time, from the stretches (ms) when something it ducks under
 * sounds. Mirrors vimmer-scheduler/src/duck.rs: stretches closer than attack + release merge; the
 * music is fully down from the onset to the end, with linear-in-dB ramps before and after.
 */
export const duckFactor = (speech: [number, number][], duck: Duck | undefined): ((ms: number) => number) | null => {
  const d = { ...DUCK, ...Object.fromEntries(Object.entries(duck ?? {}).filter(([, v]) => v != null)) };
  if (!d.enabled || d.depth_db === 0) return null;
  const bridge = d.attack_ms + d.release_ms;
  const merged: [number, number][] = [];
  for (const [s, e] of speech.filter(([s, e]) => e > s).sort((a, b) => a[0] - b[0])) {
    const last = merged[merged.length - 1];
    if (last && s - last[1] < bridge) last[1] = Math.max(last[1], e);
    else merged.push([s, e]);
  }
  if (!merged.length) return null;
  return (ms) => {
    let amount = 0;
    for (const [s, e] of merged) {
      amount += Math.min(Math.max(Math.min((ms - (s - d.attack_ms)) / d.attack_ms, (e + d.release_ms - ms) / d.release_ms), 0), 1);
    }
    return 10 ** ((d.depth_db * Math.min(amount, 1)) / 20);
  };
};

/** Every sound the composition would play, exactly where its <Audio> sits. */
export const audioPlan = (
  timeline: VideoTimeline,
  assetUrl: AssetUrl | null,
  lengths: Record<string, number> | null,
  // Video file lengths in ms by src (the editor measures them); unknown: null.
  clipLength: ((src: string) => number | null) | null = null,
  // The sound of video files extracted to audio files, by src (the desktop app does this because
  // its WebView cannot decode a video file's sound): the URL, null when the video has no sound,
  // undefined while it is being extracted. Without it the video file itself is decoded.
  clipAudio: ((src: string) => string | null | undefined) | null = null,
): AudioItem[] => {
  const out: AudioItem[] = [];
  const layouts = layoutScenes(timeline);
  // Scene audio: <Sequence from durationInFrames> › <Sequence from={offset}> › <Audio>.
  for (const { scene, from, durationInFrames } of layouts) {
    if (!scene.audio) continue;
    const start = from + msToFrames(scene.audio.offset_ms, timeline.fps);
    const first = Math.max(start, from);
    const until = from + durationInFrames;
    if (first >= until) continue;
    out.push({ key: `scene:${scene.id}`, url: resolveAsset(scene.audio.source, assetUrl), from: first, until, fileStart: first - start, gain: 1, loop: false });
  }
  // Sound effects: from the effect's frame until the file ends (they ring out past the cut).
  for (const { scene, from } of layouts) {
    (scene.sfx ?? []).forEach((fx, k) => {
      const at = sfxFrame(fx, scene, timeline.fps);
      if (at == null) return;
      out.push({ key: `sfx:${scene.id}:${k}`, url: resolveAsset(fx.src, assetUrl), from: from + at, until: null, fileStart: 0, gain: fx.volume ?? DEFAULT_SFX_VOLUME, loop: false });
    });
  }
  // Voice-over clips: trimmed at the start, cut after their played length when it is known.
  for (const clip of timeline.voiceover ?? []) {
    const f = clipFrames(clip, timeline.fps, lengths?.[clip.source]);
    if (f.durationInFrames === 0) continue;
    out.push({
      key: `vo:${clip.id}`,
      url: resolveAsset(clip.source, assetUrl),
      from: f.from,
      until: f.durationInFrames == null ? null : f.from + f.durationInFrames,
      fileStart: f.trimBefore,
      gain: clipGain(clip),
      loop: false,
    });
  }
  // Video clip sound (not drawn by the composition: the render mixes it, audio.rs place_clip_sounds).
  // The picture plays from the clip's first frame in its scene or layer; so does the sound.
  for (const { scene, from, durationInFrames } of layouts) {
    const clips: [string, VideoClip, number, number][] = [];
    if (scene.video) clips.push([`clip:${scene.id}`, scene.video, from, durationInFrames]);
    for (const layer of scene.layers ?? []) {
      if (layer.kind !== "video") continue;
      const { start, end } = layerFrames(layer, timeline.fps, durationInFrames);
      clips.push([`clip:${scene.id}:${layer.id}`, layer, from + start, end - start]);
    }
    for (const [key, clip, at, span] of clips) {
      const placed = clipSound(clip, at, span, timeline.fps, clipLength?.(clip.src) ?? null);
      if (!placed) continue;
      const extracted = clipAudio?.(clip.src);
      // No sound track, or not extracted yet (the plan is made again when it is).
      if (clipAudio && !extracted) continue;
      out.push({ key, url: extracted ?? resolveAsset(clip.src, assetUrl), ...placed, gain: clip.volume ?? 0, video: !extracted });
    }
  }
  if (timeline.music?.source) {
    const music: AudioItem = { key: "music", url: resolveAsset(timeline.music.source, assetUrl), from: 0, until: null, fileStart: 0, gain: musicVolume(timeline.music, timeline), loop: true };
    const duck = duckFactor(speechMs(timeline, out, lengths), timeline.music.duck);
    if (duck) music.duck = (frame) => duck((frame * 1000) / timeline.fps);
    out.push(music);
  }
  return out;
};

/**
 * When the music ducks, in ms: scene audio (to its file's end when known), the voice-over track and
 * clip sound, as the render counts them (audio.rs speech_intervals). Sound effects with
 * `duck_music` are left out here: their lengths are not measured in the editor.
 */
const speechMs = (timeline: VideoTimeline, items: AudioItem[], lengths: Record<string, number> | null): [number, number][] => {
  const ms = (frame: number) => (frame * 1000) / timeline.fps;
  const out: [number, number][] = [];
  for (const item of items) {
    if (item.key.startsWith("sfx:")) continue;
    let end = item.until;
    if (item.key.startsWith("scene:")) {
      const scene = timeline.scenes.find((s) => `scene:${s.id}` === item.key);
      const fileMs = scene?.audio ? lengths?.[scene.audio.source] : undefined;
      if (fileMs !== undefined) {
        const fileEnd = item.from + (fileMs * timeline.fps) / 1000 - item.fileStart;
        end = end == null ? fileEnd : Math.min(end, fileEnd);
      }
    }
    if (end == null) continue; // a voice-over clip of unknown length: not ducked until it is measured
    out.push([ms(item.from), ms(end)]);
  }
  return out;
};
