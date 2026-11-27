// The problems strip above the workspace: the editor's own instant checks (model.ts
// `checkTimelineTagged`) plus what the resolution reports (`problems`, contract 2.5), each thing
// once. Pure; unit-tested in test/editor-resolve.test.ts.
//
// Both sides are matched by topic: the family of the Rust validation (`validation.<variant>`,
// grouped where the editor checks several variants at once) and the scene. The editor's message
// wins (it is there at once), except for the checks that depend on the RESOLVED length (the
// length cap of limits.ts, cues and music fades past the end): the editor can only measure the
// saved lengths, so once a resolution of this very timeline is in, its verdict replaces the editor's.
import type { LocalProblem } from "./model";
import type { ResolveProblem, Severity } from "./resolve";

export type ShownProblem = {
  severity: Severity;
  message: string;
  /** Based on an estimate: may go away (or appear) once narration is synthesized. */
  estimated: boolean;
  from: "editor" | "resolve";
  scene?: string;
  code?: string;
};

// Rust validation variants the editor checks as one group.
const FAMILY: Record<string, string> = {
  too_many_frames: "too_long",
  transition_on_first_scene: "motion",
  zero_transition: "motion",
  transition_too_long: "motion",
  keyframe_out_of_scene: "motion",
  keyframes_not_sorted: "motion",
  duplicate_keyframe: "motion",
  bad_keyframe_scale: "motion",
  bad_keyframe_opacity: "motion",
  non_finite_keyframe: "motion",
  too_many_layers: "layers",
  duplicate_layer_id: "layers",
  bad_layer: "layers",
  too_many_video_layers: "layers",
  bad_text_style: "layers",
  empty_music_source: "music",
  music_source_or_pick: "music",
  bad_music_pick: "music",
  bad_music_volume: "music",
  bad_beat_grid: "music",
  bad_beat_sync: "music",
  bad_sfx: "sfx",
  too_many_sfx: "sfx",
  bad_voiceover: "voiceover",
  voiceover_track: "voiceover",
};

/** Checks whose answer depends on the resolved length: the resolution's verdict wins. */
const TIMING = new Set(["too_long", "subtitle_out_of_range", "music_fades_too_long"]);

const familyOf = (topic: string): string => topic.split(":")[0];

/** The topic of a resolve problem, comparable with `LocalProblem.topic`; null when the editor has no such check. */
export const topicOf = (p: Pick<ResolveProblem, "code" | "scene">): string | null => {
  if (!p.code.startsWith("validation.")) return null;
  const variant = p.code.slice("validation.".length);
  const family = FAMILY[variant] ?? variant;
  return p.scene ? `${family}:${p.scene}` : family;
};

/**
 * The strip's problems: the editor's, then the resolution's that the editor does not already
 * show. `current`: the resolution is of exactly this timeline (else it is the last good one,
 * shown until the newer one arrives).
 *
 * Length checks follow the resolution whenever there is one, current or not: the editor's own
 * answer comes from the saved lengths and often differs (a narrated scene runs longer than saved),
 * so switching to it for the moment between an edit and its resolution made a problem appear and
 * vanish on every keystroke. The last verdict stands for that moment instead.
 */
export const mergeProblems = (local: LocalProblem[], resolved: ResolveProblem[] | null, _current: boolean): ShownProblem[] => {
  const fromResolve = resolved ?? [];
  // Timing checks: the resolution of this timeline knows the real length.
  const keepLocal = local.filter((p) => !(resolved !== null && TIMING.has(familyOf(p.topic))));
  const localTopics = new Set(keepLocal.map((p) => p.topic));
  const out: ShownProblem[] = keepLocal.map((p) => ({ severity: "error", message: p.message, estimated: false, from: "editor" }));
  const seen = new Set<string>();
  for (const p of fromResolve) {
    const topic = topicOf(p);
    if (topic && localTopics.has(topic)) continue;
    const key = `${p.code}\n${p.scene ?? ""}\n${p.layer ?? ""}\n${p.message}`;
    if (seen.has(key)) continue;
    seen.add(key);
    out.push({ severity: p.severity, message: p.message, estimated: p.estimated, from: "resolve", scene: p.scene, code: p.code });
  }
  return out;
};

/** What blocks the render button: the editor's own problems and the resolution's model errors (the render's check reports the rest). */
export const blocksRender = (p: ShownProblem): boolean =>
  p.from === "editor" || (p.severity === "error" && !p.estimated && (p.code ?? "").startsWith("validation."));

/** The strip lists errors and warnings; notes ("info") only on request. */
export const isNote = (p: ShownProblem): boolean => p.severity === "info";
