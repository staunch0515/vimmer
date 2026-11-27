// Derived subtitles in the editor (design B.5, P1 step 11). Pure (type imports only); tested in
// test/editor-derived-subtitles.test.ts.
//
// The resolver (vimmer-dsl `subtitles_auto`) makes subtitle cues from speech: narration,
// recordings, the voice-over track, the sound of video clips. They carry a marker (`cue.auto`:
// from what, which scene, a key of their inputs). The editor:
//
// - writes them into the document (`syncDerived`) whenever a resolution of the current timeline
//   has other derived cues than the document: the Subtitles tab and the timeline show what renders,
//   and the saved file renders the same cues on any machine. Not an undo step: it is not the
//   user's edit, and re-adding it after an undo would make undo useless (the resolver would put it
//   back at once). It never touches a cue without a marker;
// - makes a derived cue the user's as soon as the user changes it (text, times, line break):
//   `ownCue` drops the marker, so the resolver never replaces it again;
// - remembers a deletion (`deleteCue`): the scene (or voice-over clip) gets `auto_subtitles:
//   false`, so nothing is derived for it again, and its other derived cues become the user's (they
//   stay as they are);
// - regenerates on request (`regenerate`): drops every derived cue, so the next resolution makes
//   them again from the current speech.
//
// Derived cues are in video time (the resolved timeline's), while the user's cues are saved in
// cue time (moved by beat sync with their scene; timeMap.ts). `ownCue` converts with the map's
// `displayToCue`, so a cue made the user's stays where it was shown.
import type { AutoCue, SubtitleCue, VideoTimeline } from "../../src/types/timeline";

export const isDerived = (c: SubtitleCue): boolean => c.auto !== undefined;

const derivedOf = (t: VideoTimeline): SubtitleCue[] => t.subtitles.filter(isDerived);

const sameCues = (a: SubtitleCue[], b: SubtitleCue[]): boolean => JSON.stringify(a) === JSON.stringify(b);

/**
 * `doc` with its derived cues replaced by those of `resolved` (the resolved timeline of `doc`),
 * the user's cues untouched, all in start order. `null` when they are the same already.
 */
export const syncDerived = (doc: VideoTimeline, resolved: VideoTimeline): VideoTimeline | null => {
  const want = derivedOf(resolved);
  if (sameCues(derivedOf(doc), want)) return null;
  const own = doc.subtitles.filter((c) => !isDerived(c));
  // Stable: the user's cues keep their order among equal starts, derived ones after them.
  const subtitles = [...own, ...want]
    .map((c, i) => ({ c, i }))
    .sort((a, b) => a.c.start_ms - b.c.start_ms || a.i - b.i)
    .map((x) => x.c);
  return { ...doc, subtitles };
};

/** A derived cue as the user's: no marker, at the saved time that shows where it was shown. */
export const ownCue = (c: SubtitleCue, toCue: (ms: number) => number = (ms) => ms): SubtitleCue => {
  if (!isDerived(c)) return c;
  const { auto: _marker, ...rest } = c;
  const delta = toCue(c.start_ms) - c.start_ms;
  if (delta === 0) return rest;
  const at = (ms: number) => Math.max(0, ms + delta);
  return {
    ...rest,
    start_ms: at(c.start_ms),
    end_ms: at(c.end_ms),
    ...(c.words ? { words: c.words.map((w) => ({ ...w, start_ms: at(w.start_ms), end_ms: at(w.end_ms) })) } : {}),
  };
};

/** Who a marker's `scene` names: a scene, or (voice-over) a voice-over clip. */
const isVoiceover = (a: AutoCue) => a.from === "voiceover";

/**
 * Deletes cue `index`. A derived cue's scene (or voice-over clip) is opted out (`auto_subtitles:
 * false`) so the cue does not come back, and the scene's other derived cues become the user's.
 */
export const deleteCue = (t: VideoTimeline, index: number, toCue?: (ms: number) => number): VideoTimeline => {
  const cue = t.subtitles[index];
  if (!cue) return t;
  const rest = t.subtitles.filter((_, i) => i !== index);
  const marker = cue.auto;
  if (!marker) return { ...t, subtitles: rest };
  const sameOwner = (c: SubtitleCue) => c.auto !== undefined && c.auto.scene === marker.scene && isVoiceover(c.auto) === isVoiceover(marker);
  const subtitles = rest.map((c) => (sameOwner(c) ? ownCue(c, toCue) : c));
  if (isVoiceover(marker)) {
    const voiceover = (t.voiceover ?? []).map((v) => (v.id === marker.scene ? { ...v, auto_subtitles: false } : v));
    return { ...t, subtitles, voiceover };
  }
  const scenes = t.scenes.map((s) => (s.id === marker.scene ? { ...s, auto_subtitles: false } : s));
  return { ...t, scenes, subtitles };
};

/** Every derived cue removed: the next resolution makes them again from the speech as it is now. */
export const regenerate = (t: VideoTimeline): VideoTimeline => ({ ...t, subtitles: t.subtitles.filter((c) => !isDerived(c)) });

/** Scenes (and voice-over clips) the user turned derived subtitles off for, by deleting one. */
export const optedOut = (t: VideoTimeline): string[] => [
  ...t.scenes.filter((s) => s.auto_subtitles === false).map((s) => s.id),
  ...(t.voiceover ?? []).filter((v) => v.auto_subtitles === false).map((v) => v.id),
];

/** Derived subtitles back on for every scene and voice-over clip (the opt-outs removed). */
export const allowAll = (t: VideoTimeline): VideoTimeline => ({
  ...t,
  scenes: t.scenes.map((s) => {
    if (s.auto_subtitles !== false) return s;
    const { auto_subtitles: _off, ...rest } = s;
    return rest;
  }),
  ...(t.voiceover
    ? {
        voiceover: t.voiceover.map((v) => {
          if (v.auto_subtitles !== false) return v;
          const { auto_subtitles: _off, ...rest } = v;
          return rest;
        }),
      }
    : {}),
});

/** The Subtitles tab's tag for a cue. */
export const derivedLabel = (c: SubtitleCue): string | null => {
  switch (c.auto?.from) {
    case "narration":
      return "Auto · narration";
    case "voiceover":
      return "Auto · narration track";
    case "clip":
      return "Auto · video audio";
    default:
      return null;
  }
};

/** Whether the timeline has video clips whose own sound is heard (the "识别视频原声" action). */
export const hasHeardClips = (t: VideoTimeline): boolean =>
  t.scenes.some(
    (s) =>
      (s.video !== undefined && s.video !== null && (s.video.volume ?? 0) > 0) ||
      (s.layers ?? []).some((l) => l.kind === "video" && ((l as { volume?: number }).volume ?? 0) > 0),
  );
