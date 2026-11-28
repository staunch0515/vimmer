// Scene editing operations of the timeline (P2 batch A): the scene selection set, insert,
// delete, duplicate, reorder, split at the playhead, and copy / paste through the clipboard.
//
// Pure (type imports, the renderer's pure frame and keyframe math, and model.ts), so every rule is
// unit-tested with Node (test/editor-scene-ops.test.ts). Each operation returns a whole new
// document that App.tsx commits as ONE undo step (`commitTimeline`), with the selection it leaves
// and short notes for the user. The rules for the ambiguous cases are written out in
// docs/P2-A-剪辑操作-报告.md.
//
// Times: an operation that starts from the playhead gets the cut in DISPLAY (resolved) frames,
// relative to the scene's resolved start (timeMap.ts gives both); times inside a scene
// (keyframes, layers, sound effects, the transition) are scene-relative and the same in saved and
// resolved time, so the cut is used for them as it is. Only the scene LENGTHS differ, and the
// halves of a split get lengths that keep the resolved total (see `splitScene`).
import { renameInComponents } from "./components";
import type { Keyframe, Layer, Scene, SoundEffect, VideoClip, VideoLayer, VideoTimeline } from "../../src/types/timeline";
import { sampleKeyframes } from "../../src/motion/keyframes";
import { clipSourceMs } from "../../src/motion/video";
import { MIN_FLEXIBLE_MS, MIN_SCENE_MS, checkTimelineTagged, emptyScene, sceneFloorMs, type Selection } from "./model";
import { assetIdOf, assetRef, forEachMediaRef } from "./mediaRefs";

// ---- the scene selection ---------------------------------------------------------------------

/**
 * The selected scenes, in timeline order. A scene selection is `{ kind: "scene", index }` (one
 * scene; `index` is the one the inspector shows) with `scenes` listing every selected scene when
 * there are more (sorted, `index` among them). Any other selection kind selects no scene here.
 */
export const selectedScenes = (sel: Selection): number[] =>
  sel.kind !== "scene" ? [] : sel.scenes && sel.scenes.length > 1 ? sel.scenes : [sel.index];

const sorted = (xs: Iterable<number>): number[] => [...new Set(xs)].sort((a, b) => a - b);

/** A scene selection of `indices` (non-empty) showing `focus` (one of them; default the first). */
export const sceneSelection = (indices: number[], focus?: number): Selection => {
  const set = sorted(indices);
  if (set.length === 0) return { kind: "none" };
  const index = focus !== undefined && set.includes(focus) ? focus : set[0];
  return set.length > 1 ? { kind: "scene", index, scenes: set } : { kind: "scene", index };
};

/**
 * A click on scene `i`: plain selects it alone; ⇧ selects the range from the shown scene (the
 * anchor, which stays shown) to `i`; ⌘/Ctrl adds or removes `i` (an added scene is shown; removing
 * the shown one shows the nearest left). A ⌘-click that would empty the set keeps `i`.
 */
export const clickScene = (sel: Selection, i: number, mods: { shift?: boolean; toggle?: boolean }): Selection => {
  const set = selectedScenes(sel);
  if (mods.shift && sel.kind === "scene") {
    const a = sel.index;
    const range = Array.from({ length: Math.abs(i - a) + 1 }, (_, k) => Math.min(a, i) + k);
    return sceneSelection(range, a);
  }
  if (mods.toggle && sel.kind === "scene") {
    if (set.includes(i)) {
      const rest = set.filter((x) => x !== i);
      if (rest.length === 0) return sceneSelection([i]);
      const focus = sel.index === i ? [...rest].reverse().find((x) => x < i) ?? rest[0] : sel.index;
      return sceneSelection(rest, focus);
    }
    return sceneSelection([...set, i], i);
  }
  return { kind: "scene", index: i };
};

/** Every scene, showing the one shown now (or the first). */
export const selectAllScenes = (sel: Selection, count: number): Selection =>
  count === 0 ? { kind: "none" } : sceneSelection(Array.from({ length: count }, (_, i) => i), sel.kind === "scene" ? sel.index : 0);

/** The selection kept when scenes may have gone (undo, redo): the scenes that still exist. */
export const keptSceneSelection = (sel: Extract<Selection, { kind: "scene" }>, count: number): Selection => {
  const set = selectedScenes(sel).filter((i) => i < count);
  if (set.length === 0) return { kind: "none" };
  return sceneSelection(set, sel.index < count ? sel.index : set[set.length - 1]);
};

/** Where an insertion goes: after the last selected scene, else after the scene under the playhead (`playheadScene`), else at the end. */
export const insertAfter = (sel: Selection, count: number, playheadScene?: number | null): number => {
  const set = selectedScenes(sel);
  if (set.length) return Math.min(set[set.length - 1], count - 1);
  if (sel.kind === "keyframe" || sel.kind === "layer") return sel.sceneIndex;
  if (playheadScene != null && playheadScene >= 0 && playheadScene < count) return playheadScene;
  return count - 1;
};

// ---- the playhead on a click -------------------------------------------------------------------

/**
 * Where a click on a scene block moves the playhead: to the frame clicked (`clicked`, kept inside
 * the scene) when the playhead is not in that scene already, so the preview shows the scene just
 * selected; `null` (stay) when it is, so a time the user set inside the scene (to look at a layer,
 * to add a keyframe or split there) is kept. Frames are display frames (timeMap.ts spans).
 */
export const clickSeekFrame = (span: { startFrame: number; frames: number }, playhead: number, clicked: number): number | null => {
  const last = span.startFrame + Math.max(1, span.frames) - 1;
  if (playhead >= span.startFrame && playhead <= last) return null;
  return Math.max(span.startFrame, Math.min(Math.round(clicked), last));
};

// ---- ids ---------------------------------------------------------------------------------------

/**
 * A scene id not in `taken`: `id` itself when free, else `id-2`, `id-3`… An id that already ends in
 * a plain number (`intro-2`, not a padded `scene-01`) counts on from it (`intro-3`).
 */
export const uniqueId = (id: string, taken: Set<string>): string => {
  if (!taken.has(id)) return id;
  const m = /^(.*)-([1-9]\d*)$/.exec(id);
  const base = m ? m[1] : id;
  let n = m ? Number(m[2]) + 1 : 2;
  while (taken.has(`${base}-${n}`)) n += 1;
  return `${base}-${n}`;
};

const idsOf = (scenes: Scene[]): Set<string> => new Set(scenes.map((s) => s.id));

/** Why `name` cannot be scene `index`'s name (its id), or null. */
export const sceneNameProblem = (t: VideoTimeline, index: number, name: string): string | null => {
  const next = name.trim();
  if (!next) return "A scene needs a name.";
  if (t.scenes.some((s, i) => i !== index && s.id === next)) return `Another scene is already called “${next}”.`;
  return null;
};

/**
 * Scene `index` renamed (its id is its name). What names the scene elsewhere follows: the logo's
 * `hide_on` list and the derived subtitle cues of its speech (`auto.scene`), so nothing is
 * orphaned. The selection stays on the scene. `null` when the name does not change.
 */
export const renameScene = (t: VideoTimeline, index: number, name: string): OpResult | null => {
  const scene = t.scenes[index];
  if (!scene) return fail("That scene no longer exists");
  const next = name.trim();
  if (next === scene.id) return null;
  const problem = sceneNameProblem(t, index, next);
  if (problem) return fail(problem);
  const old = scene.id;
  const scenes = t.scenes.map((s, i) => (i === index ? { ...s, id: next } : s));
  let out: VideoTimeline = { ...t, scenes };
  const logo = t.brand?.logo;
  if (t.brand && logo?.hide_on?.includes(old)) {
    out = { ...out, brand: { ...t.brand, logo: { ...logo, hide_on: logo.hide_on.map((id) => (id === old ? next : id)) } } };
  }
  if (t.subtitles.some((c) => c.auto?.scene === old)) {
    out = { ...out, subtitles: t.subtitles.map((c) => (c.auto?.scene === old ? { ...c, auto: { ...c.auto, scene: next } } : c)) };
  }
  // Where shared layers show and what they change per scene name scenes too.
  if (t.components) out = { ...out, components: renameInComponents(t.components, old, next) };
  return { ok: true, timeline: out, selection: { kind: "scene", index }, notes: [] };
};

// ---- result ------------------------------------------------------------------------------------

export type OpResult =
  | { ok: true; timeline: VideoTimeline; selection: Selection; notes: string[] }
  | { ok: false; reason: string };

const fail = (reason: string): OpResult => ({ ok: false, reason });

/** The first scene cannot have a transition (validation rejects it): it is dropped, with a note. */
const dropLeadingTransition = (scenes: Scene[], notes: string[]): Scene[] => {
  const first = scenes[0];
  if (!first?.transition_in) return scenes;
  const { transition_in: _t, ...rest } = first;
  notes.push(`"${first.id}" became the first scene, and the first scene cannot have a transition, so its transition was removed`);
  return [rest as Scene, ...scenes.slice(1)];
};

/**
 * Problems `after` has that `before` did not (checkTimelineTagged topics), counting a scene made
 * from another (`origin`: new id → the id it came from) as that scene. Messages only.
 */
export const newProblems = (before: VideoTimeline, after: VideoTimeline, origin: Record<string, string> = {}): string[] => {
  const was = new Set(checkTimelineTagged(before).map((p) => `${p.topic}|${p.message}`));
  const back = (s: string): string => {
    let out = s;
    for (const [id, from] of Object.entries(origin)) out = out.split(`“${id}”`).join(`“${from}”`).split(`:${id}`).join(`:${from}`);
    return out;
  };
  // Subtitle problems are numbered by cue; a cue past the end is about the total, not a scene.
  return checkTimelineTagged(after)
    .filter((p) => !was.has(back(`${p.topic}|${p.message}`)))
    .map((p) => p.message);
};

// ---- insert, delete, duplicate, reorder ----------------------------------------------------------

/** A new empty scene after scene `after` (-1: first), with a free id. */
export const insertScene = (t: VideoTimeline, after: number): OpResult => {
  const at = Math.max(0, Math.min(after + 1, t.scenes.length));
  const made = emptyScene(t.scenes.length);
  const scene = { ...made, id: uniqueId(made.id, idsOf(t.scenes)) };
  const notes: string[] = [];
  const scenes = dropLeadingTransition([...t.scenes.slice(0, at), scene, ...t.scenes.slice(at)], notes);
  return { ok: true, timeline: { ...t, scenes }, selection: { kind: "scene", index: at }, notes };
};

/**
 * A scene from the scene library (filled by the shell) after scene `after` (-1: first): one undo
 * step, the new scene selected. Its id is made free again here (the timeline may have changed
 * since the shell filled it); first in the video, it loses its transition.
 */
export const insertLibraryScene = (t: VideoTimeline, made: Scene, after: number): OpResult => {
  if (!made || typeof made !== "object" || typeof made.id !== "string" || !made.id) return fail("The scene library gave no scene");
  const at = Math.max(0, Math.min(after + 1, t.scenes.length));
  const scene = { ...made, id: uniqueId(made.id, idsOf(t.scenes)) };
  const notes: string[] = [];
  let scenes = [...t.scenes.slice(0, at), scene, ...t.scenes.slice(at)];
  if (at === 0 && scene.transition_in) {
    const { transition_in: _t, ...rest } = scene;
    scenes = [rest as Scene, ...scenes.slice(1)];
  }
  return { ok: true, timeline: { ...t, scenes }, selection: { kind: "scene", index: at }, notes };
};

/** The scenes at `indices` removed. Never every scene: the timeline keeps at least one. */
export const deleteScenes = (t: VideoTimeline, indices: number[]): OpResult => {
  const set = new Set(indices.filter((i) => i >= 0 && i < t.scenes.length));
  if (set.size === 0) return fail("No scenes selected");
  if (set.size >= t.scenes.length) return fail(t.scenes.length === 1 ? "Cannot delete the last scene" : "Cannot delete all scenes: the timeline needs at least one scene");
  const notes: string[] = [];
  const scenes = dropLeadingTransition(t.scenes.filter((_, i) => !set.has(i)), notes);
  const first = Math.min(...set);
  // The scene now where the first deleted one was (or the new last one) is shown.
  const index = Math.min(first, scenes.length - 1);
  const timeline = { ...t, scenes };
  notes.push(...newProblems(t, timeline));
  return { ok: true, timeline, selection: { kind: "scene", index }, notes };
};

/** A deep copy of a scene without the render-only fields. */
const copyScene = (s: Scene): Scene => {
  const { avatar_clip: _a, text_pages: _p, ...rest } = JSON.parse(JSON.stringify(s)) as Scene;
  return rest as Scene;
};

/** Copies of the scenes at `indices`, in order, right after the last of them; the copies are selected. */
export const duplicateScenes = (t: VideoTimeline, indices: number[]): OpResult => {
  const set = sorted(indices.filter((i) => i >= 0 && i < t.scenes.length));
  if (set.length === 0) return fail("No scenes selected");
  const taken = idsOf(t.scenes);
  const origin: Record<string, string> = {};
  const copies = set.map((i) => {
    const s = copyScene(t.scenes[i]);
    const id = uniqueId(s.id, taken);
    taken.add(id);
    origin[id] = s.id;
    return { ...s, id };
  });
  const at = set[set.length - 1] + 1;
  const scenes = [...t.scenes.slice(0, at), ...copies, ...t.scenes.slice(at)];
  const timeline = { ...t, scenes };
  const made = copies.map((_, k) => at + k);
  return { ok: true, timeline, selection: sceneSelection(made, made[0]), notes: newProblems(t, timeline, origin) };
};

/**
 * The scenes at `indices` moved, in their order, into gap `gap` of the ORIGINAL list (0: before the
 * first scene, n: after the last). The moved scenes stay selected; a scene that becomes first loses
 * its transition. `null` when nothing moves.
 */
export const moveScenesTo = (t: VideoTimeline, indices: number[], gap: number, focusId?: string): OpResult | null => {
  const set = sorted(indices.filter((i) => i >= 0 && i < t.scenes.length));
  if (set.length === 0) return null;
  const g = Math.max(0, Math.min(gap, t.scenes.length));
  const moving = set.map((i) => t.scenes[i]);
  const staying = t.scenes.filter((_, i) => !set.includes(i));
  const at = g - set.filter((i) => i < g).length;
  const order = [...staying.slice(0, at), ...moving, ...staying.slice(at)];
  if (order.every((s, i) => s === t.scenes[i])) return null;
  const notes: string[] = [];
  const scenes = dropLeadingTransition(order, notes);
  const made = moving.map((_, k) => at + k);
  const focus = focusId ? at + moving.findIndex((s) => s.id === focusId) : made[0];
  const timeline = { ...t, scenes };
  notes.push(...newProblems(t, timeline));
  return { ok: true, timeline, selection: sceneSelection(made, focus >= at ? focus : made[0]), notes };
};

/**
 * ⌥← / ⌥→: the selected scenes one place earlier or later, each keeping its distance to the next
 * selected one (a block moves as a block). `null` at the start or the end.
 */
export const nudgeScenes = (t: VideoTimeline, indices: number[], delta: -1 | 1, focusId?: string): OpResult | null => {
  const set = sorted(indices.filter((i) => i >= 0 && i < t.scenes.length));
  if (set.length === 0) return null;
  if (delta < 0 ? set[0] === 0 : set[set.length - 1] === t.scenes.length - 1) return null;
  const order = [...t.scenes];
  const walk = delta < 0 ? set : [...set].reverse();
  for (const i of walk) [order[i], order[i + delta]] = [order[i + delta], order[i]];
  const notes: string[] = [];
  const scenes = dropLeadingTransition(order, notes);
  const made = set.map((i) => i + delta);
  const focus = focusId ? scenes.findIndex((s) => s.id === focusId) : made[0];
  const timeline = { ...t, scenes };
  notes.push(...newProblems(t, timeline));
  return { ok: true, timeline, selection: sceneSelection(made, made.includes(focus) ? focus : made[0]), notes };
};

/** The gap (0..n) nearest to display time `ms`: before the first scene whose middle is after it. */
export const gapAt = (spans: { startMs: number; endMs: number }[], ms: number): number => {
  const k = spans.findIndex((sp) => ms < (sp.startMs + sp.endMs) / 2);
  return k < 0 ? spans.length : k;
};

/** Whether dropping `indices` into gap `gap` would change nothing (the gap touches the moved block). */
export const gapIsNoop = (indices: number[], gap: number): boolean => {
  const set = sorted(indices);
  if (set.length === 0) return true;
  const contiguous = set[set.length - 1] - set[0] === set.length - 1;
  return contiguous && gap >= set[0] && gap <= set[set.length - 1] + 1;
};

// ---- split ---------------------------------------------------------------------------------------

/** What the split needs to know about the scene beyond the document (from the resolution, timeMap.ts). */
export type SplitFacts = {
  /** The scene's resolved length in frames, and the cut in frames from its resolved start. */
  frames: number;
  atFrame: number;
  /**
   * The scene's speech (narration, or its own audio under 随旁白) as the resolution has it: what
   * drives it (speech + the 300 ms pause, `driver.ms`) and whether that is an estimate. null: none
   * or not known (no resolution).
   */
  speech?: { driverMs: number; estimated: boolean } | null;
  /** Where the scene's own audio (本幕音频) ends, ms from the scene start, when known. */
  audioEndMs?: number | null;
  /** The length of a clip's file (the background: `layer` null; a video layer: its id), when known. */
  fileMs?: (clip: VideoClip, layer: string | null) => number | null;
};

/** The 300 ms pause after speech that vimmer-dsl adds to a speech-driven scene (`SPEECH_TAIL_MS`). */
export const SPEECH_TAIL_MS = 300;

const r4 = (v: number): number => Math.round(v * 1e4) / 1e4;

/** A keyframe with the pose sampled at `atMs` of `list`, placed at `at`; `ease` for the segment leaving it. */
const sampledKeyframe = (list: Keyframe[], atMs: number, at: number): Keyframe => {
  const p = sampleKeyframes(list, atMs);
  // The easing of the segment the cut falls in (approximate: an eased segment cut in two keeps the
  // curve's ends, not its exact shape).
  const seg = [...list].reverse().find((k) => k.at_ms <= atMs);
  const k: Keyframe = { at_ms: at, scale: r4(p.scale), x: r4(p.x), y: r4(p.y), opacity: r4(p.opacity), rotation: r4(p.rotation) };
  if (seg?.ease) k.ease = seg.ease;
  return k;
};

/**
 * Keyframes (scene-relative) cut at `c`: the first part keeps those before the cut and ends on the
 * pose at the cut when the motion goes on; the second starts on that pose and keeps those after,
 * moved to its start. Absent stays absent.
 */
export const splitKeyframeList = (list: Keyframe[] | undefined, c: number): { a?: Keyframe[]; b?: Keyframe[] } => {
  if (!list?.length) return {};
  const before = list.filter((k) => k.at_ms < c);
  const after = list.filter((k) => k.at_ms > c);
  const at = list.find((k) => k.at_ms === c);
  const a = after.length > 0 || at ? [...before, at ? { ...at } : sampledKeyframe(list, c, c)] : before;
  const b = [at ? { ...at, at_ms: 0 } : sampledKeyframe(list, c, 0), ...after.map((k) => ({ ...k, at_ms: k.at_ms - c }))];
  return { a: a.length ? a : undefined, b };
};

/**
 * A `motion` preset (moves linearly over the scene, KenBurnsImage.tsx `transformFor`) as keyframes
 * over a scene of `lengthMs`, cut at `c`: each half then shows its part of the one move instead of
 * the whole move again.
 */
const motionKeyframes = (motion: Scene["motion"], lengthMs: number, c: number): { a: Keyframe[]; b: Keyframe[] } | null => {
  const pose = (p: number): Omit<Keyframe, "at_ms"> => {
    switch (motion) {
      case "zoom_in":
        return { scale: r4(1 + 0.12 * p) };
      case "zoom_out":
        return { scale: r4(1.12 - 0.12 * p) };
      case "pan_left":
        return { scale: 1.08, x: r4(3 - 6 * p) };
      case "pan_right":
        return { scale: 1.08, x: r4(-3 + 6 * p) };
      default:
        return {};
    }
  };
  if (motion === "static" || !(lengthMs > 0)) return null;
  const p = Math.min(1, c / lengthMs);
  return {
    a: [{ at_ms: 0, ...pose(0) }, { at_ms: c, ...pose(p) }],
    b: [{ at_ms: 0, ...pose(p) }, { at_ms: lengthMs - c, ...pose(1) }],
  };
};

/**
 * A clip shown over `spanMs` (its scene or layer time), cut `atMs` into it: the first part plays
 * up to the frame shown at the cut, the second continues from there (`trim_start_ms` = where the
 * first ends), so the picture does not jump.
 * - freeze / loop: the cut is `atMs × speed` into the trimmed part. Past the clip's end, freeze
 *   leaves the second part on the last frame; loop continues from the same point of the loop (the
 *   second part then loops over what is left after that point: noted).
 * - stretch: the clip is spread over its time, so the cut is at the same fraction of it.
 * `fileMs`: the file's length, needed for stretch and to know whether the cut is past the end.
 */
export const splitClip = <C extends VideoClip>(
  clip: C,
  atMs: number,
  spanMs: number,
  fileMs: number | null,
  fps: number,
): { a: C; b: C; note: string | null } | { error: string } => {
  const ts = clip.trim_start_ms ?? 0;
  const source = clipSourceMs(clip, fileMs);
  const fit = clip.fit_time ?? "freeze";
  const speed = clip.speed ?? 1;
  const withTrims = (start: number, end: number | null | undefined): C => {
    const out = { ...clip } as C;
    if (start > 0) out.trim_start_ms = start;
    else delete out.trim_start_ms;
    if (end != null) out.trim_end_ms = end;
    else delete out.trim_end_ms;
    return out;
  };
  if (fit === "stretch") {
    if (source == null || !(source > 0) || !(spanMs > 0)) return { error: "A stretched clip needs a known clip length to be split: let the clip load (preview it once) or set an out point" };
    const cut = Math.round(ts + (atMs * source) / spanMs);
    return { a: withTrims(ts, cut), b: withTrims(cut, clip.trim_end_ms), note: null };
  }
  const played = atMs * speed;
  if (source != null && played >= source) {
    const end = ts + source;
    if (fit === "freeze") {
      // The second part holds the last frame: one frame of the clip, then the hold.
      const frame = Math.max(1, Math.round((1000 / fps) * speed));
      return { a: { ...clip }, b: withTrims(Math.max(ts, end - frame), end), note: null };
    }
    const into = Math.round(played % source);
    if (into === 0) return { a: { ...clip }, b: { ...clip }, note: null };
    return {
      a: { ...clip },
      b: withTrims(ts + into, end),
      note: "Looping clip: the second part continues from the cut point, and what loops afterwards is the part after the cut",
    };
  }
  const cut = Math.round(ts + played);
  const unknown = source == null ? "The clip length is unknown; calculated as if the clip had not finished playing at the cut" : null;
  return { a: withTrims(ts, cut), b: withTrims(cut, clip.trim_end_ms), note: unknown };
};

/** The moment of a sound effect in its scene (as sceneFloorMs computes it); null when it plays on a layer that is gone. */
const sfxMoment = (fx: SoundEffect, layers: Layer[], sceneMs: number): number | null => {
  if (fx.at_ms != null) return fx.at_ms;
  if (!fx.on) return null;
  const l = layers.find((x) => x.id === fx.on!.layer);
  if (!l) return null;
  return fx.on.event === "enter" ? l.start_ms ?? 0 : l.end_ms ?? sceneMs;
};

/** Layers whose content plays from the layer's start: a part cut off its start plays it again. */
const restarts = (l: Layer): boolean =>
  l.kind === "counter" ||
  l.kind === "bar_chart" ||
  l.kind === "progress_ring" ||
  (l.kind === "text" && (l.reveal ?? "none") !== "none") ||
  (l.kind === "lower_third" && !l.enter && !l.exit);

/**
 * Scene `index` cut in two at the playhead (`facts.atFrame` frames into its resolved length). The
 * first half keeps the scene's id (what names it — derived subtitles, the logo's `hide_on`, the
 * assistant's scope — stays valid) and the second gets a new one (`uniqueId`, `<id>-2`). Lengths:
 * the halves show exactly the frames before and after the cut, so the resolved total is unchanged
 * (beat sync aside, which may snap the new cut to a beat). Rules (docs/P2-A-剪辑操作-报告.md):
 * - narration and the scene's own audio stay on the first half; a cut inside the speech is refused
 *   (speech cannot be split); a cut inside the 300 ms pause after it makes the first half 固定.
 * - 随旁白 / 自动: the first half keeps its rule when the cut is after its speech and the pause; the
 *   second half has nothing to follow, so 随旁白 becomes 固定 (自动 stays 自动 = its length).
 * - 随素材: both halves stay 随素材 with the clip cut between them, each following its part.
 * - 固定: both 固定.
 * - the background clip (and every video layer the cut crosses) continues across the cut.
 * - keyframes and a `motion` preset are cut so the movement continues; layers, sound effects and
 *   keyframes go to the half they fall in, moved to its start; a layer across the cut is in both
 *   halves (the first without its exit animation, the second without its enter animation).
 * - the transition stays on the first half; the second starts with a hard cut (it continues the
 *   picture). A cut inside the transition is refused.
 * - the text, its style, the look, the avatar and the subtitle cues (global time) are unchanged.
 */
export const splitScene = (t: VideoTimeline, index: number, facts: SplitFacts): OpResult => {
  const s = t.scenes[index];
  if (!s) return fail("No scene under the playhead");
  if (s.template) return fail(`"${s.id}" is a template scene; templates expand as a whole and cannot be split`);
  const fps = t.fps;
  const msOf = (frames: number) => Math.round((frames * 1000) / fps);
  const A = facts.atFrame;
  const B = facts.frames - facts.atFrame;
  const c = msOf(A);
  const lengthMs = msOf(facts.frames);
  const bMs = msOf(B);
  if (A <= 0 || B <= 0) return fail("The playhead is on a scene cut: move it into the middle of the scene before splitting");
  if (c < MIN_SCENE_MS || bMs < MIN_SCENE_MS) return fail(`Each part must be at least ${MIN_SCENE_MS / 1000} s after splitting: the playhead is too close to the ${c < MIN_SCENE_MS ? "start" : "end"} of the scene`);
  const tr = s.transition_in;
  if (tr && c < tr.duration_ms) return fail(`The playhead is inside the transition of "${s.id}" (first ${(tr.duration_ms / 1000).toFixed(1)} s): move it past the transition before splitting`);
  const notes: string[] = [];

  // ---- speech: stays on the first half; never cut.
  const speaks = Boolean(s.narration);
  const sp = facts.speech ?? null;
  const speechEnd = sp ? sp.driverMs - SPEECH_TAIL_MS : null;
  if (speechEnd != null && c < speechEnd) {
    return fail(`The playhead is inside the narration of "${s.id}" (narration runs to ${(speechEnd / 1000).toFixed(1)} s${sp!.estimated ? ", estimated" : ""}): narration cannot be split, so move the playhead past the end of the narration`);
  }
  if (s.audio?.source.trim() && facts.audioEndMs != null && c < facts.audioEndMs) {
    return fail(`The playhead is inside the scene audio of "${s.id}" (runs to ${(facts.audioEndMs / 1000).toFixed(1)} s): audio cannot be split, so move the playhead past its end`);
  }
  if (speaks && !sp) notes.push(`The narration length of "${s.id}" is unknown (timing not resolved yet); the narration stays in the first part, and if it is longer than the first part, the first part gets longer`);
  if (sp?.estimated) notes.push(`The narration length of "${s.id}" is estimated: if it gets longer after synthesis, the first part gets longer too (and so does the total)`);
  if (s.audio?.source.trim() && facts.audioEndMs == null) notes.push(`The scene audio length of "${s.id}" is unknown; the audio stays in the first part, and anything beyond it stops at the end of the first part`);

  // ---- lengths and rules
  const mode = s.duration_mode;
  const speechDriven = sp != null && (mode === undefined || mode === "speech");
  let modeA = mode;
  if (speechDriven && c < sp!.driverMs) {
    modeA = "fixed";
    notes.push(`The cut is in the pause after the narration, so the first part is fixed at ${(c / 1000).toFixed(2)} s (no longer follows the narration)`);
  }
  const modeB = mode === "speech" ? "fixed" : mode;

  // ---- background clip
  let clipA: VideoClip | null | undefined = s.video;
  let clipB: VideoClip | null | undefined = s.video;
  if (s.video) {
    const cut = splitClip(s.video, c, lengthMs, facts.fileMs?.(s.video, null) ?? null, fps);
    if ("error" in cut) return fail(cut.error);
    clipA = cut.a;
    clipB = cut.b;
    if (cut.note) notes.push(cut.note);
  }

  // ---- keyframes, or the motion preset as keyframes
  let kfA: Keyframe[] | undefined;
  let kfB: Keyframe[] | undefined;
  if (s.keyframes?.length) {
    ({ a: kfA, b: kfB } = splitKeyframeList(s.keyframes, c));
  } else if ((s.image || s.video) && s.motion !== "static") {
    const m = motionKeyframes(s.motion, lengthMs, c);
    if (m) {
      kfA = m.a;
      kfB = m.b;
    }
  }

  // ---- layers
  const layersA: Layer[] = [];
  const layersB: Layer[] = [];
  const restarted: string[] = [];
  const shortened = new Set<string>();
  for (const l of s.layers ?? []) {
    const start = l.start_ms ?? 0;
    const end = l.end_ms ?? lengthMs;
    if (end <= c) {
      layersA.push(l);
      continue;
    }
    const kf = splitKeyframeList(l.keyframes, c);
    if (start >= c) {
      const moved = { ...l, start_ms: start - c, ...(l.end_ms != null ? { end_ms: l.end_ms - c } : {}) } as Layer;
      if (moved.start_ms === 0) delete moved.start_ms;
      if (l.keyframes?.length) {
        moved.keyframes = l.keyframes.every((k) => k.at_ms >= c) ? l.keyframes.map((k) => ({ ...k, at_ms: k.at_ms - c })) : kf.b;
      }
      layersB.push(moved);
      continue;
    }
    // Across the cut: in both halves.
    const a = { ...l } as Layer;
    delete a.exit;
    if (l.end_ms != null) a.end_ms = c;
    if (kf.a) a.keyframes = kf.a;
    else delete a.keyframes;
    const b = { ...l } as Layer;
    delete b.enter;
    delete b.start_ms;
    if (l.end_ms != null) b.end_ms = l.end_ms - c;
    if (kf.b) b.keyframes = kf.b;
    // Each part must fit what plays in it: an enter (exit) animation longer than the first (second)
    // part is shortened to it; a count / fill duration is cut to its part, and one that finished
    // before the cut leaves the second part on its final value.
    const lenA = c - start;
    const lenB = end - c;
    const fitAnim = (x: Layer, key: "enter" | "exit", len: number) => {
      const an = x[key];
      if (an && (an.duration_ms ?? 400) > len) {
        x[key] = { ...an, duration_ms: len };
        shortened.add(l.id);
      }
    };
    fitAnim(a, "enter", lenA);
    fitAnim(b, "exit", lenB);
    if ((l.kind === "counter" || l.kind === "progress_ring") && l.duration_ms != null) {
      const la = a as typeof l;
      const lb = b as typeof l;
      if (start + l.duration_ms <= c) {
        delete lb.duration_ms;
        if (l.kind === "counter") (lb as typeof l).from = l.to;
        else (lb as typeof l).from = l.value;
      } else {
        la.duration_ms = Math.min(l.duration_ms, lenA);
        lb.duration_ms = Math.min(l.duration_ms, lenB);
      }
    }
    if (l.kind === "video") {
      const into = c - start;
      const cut = splitClip(l as VideoLayer, into, end - start, facts.fileMs?.(l as VideoLayer, l.id) ?? null, fps);
      if ("error" in cut) return fail(`Layer "${l.id}": ${cut.error}`);
      // Only the trims come from the cut clip (the halves' own edits above stay).
      const trims = (into: Record<string, unknown>, from: VideoClip) => {
        for (const k of ["trim_start_ms", "trim_end_ms"] as const) {
          if (from[k] != null) into[k] = from[k];
          else delete into[k];
        }
      };
      trims(a as Record<string, unknown>, cut.a);
      trims(b as Record<string, unknown>, cut.b);
      if (cut.note) notes.push(`Layer "${l.id}": ${cut.note}`);
    }
    const finished = (l.kind === "counter" || l.kind === "progress_ring") && l.duration_ms != null && start + l.duration_ms <= c;
    if (restarts(l) && !finished) restarted.push(l.id);
    layersA.push(a);
    layersB.push(b);
  }
  if (shortened.size) notes.push(`The enter / exit animation of layer ${[...shortened].map((x) => `"${x}"`).join(", ")} is longer than its time in this half, so it was shortened to fit`);
  if (restarted.length) notes.push(`The animation of layer ${restarted.map((x) => `"${x}"`).join(", ")} counts from the start of the layer, so the second part plays it again from the beginning`);

  // ---- sound effects
  const sfxA: SoundEffect[] = [];
  const sfxB: SoundEffect[] = [];
  for (const fx of s.sfx ?? []) {
    // A sound on a layer's exit goes where the layer ends (the half with its exit animation).
    const at = sfxMoment(fx, s.layers ?? [], lengthMs);
    const first = at == null || (fx.on?.event === "exit" ? at <= c : at < c);
    if (first) sfxA.push(fx);
    else sfxB.push(fx.at_ms != null ? { ...fx, at_ms: fx.at_ms - c } : fx);
  }

  // ---- the two scenes
  const base = copyScene(s);
  const half = (part: "a" | "b"): Scene => {
    const out: Scene = { ...base };
    const a = part === "a";
    const m = a ? modeA : modeB;
    const shown = a ? c : bMs;
    if (m) out.duration_mode = m;
    else delete out.duration_mode;
    const clip = a ? clipA : clipB;
    if (clip) out.video = clip;
    const kfs = a ? kfA : kfB;
    if (kfs?.length) out.keyframes = kfs;
    else delete out.keyframes;
    const layers = a ? layersA : layersB;
    if (layers.length) out.layers = layers;
    else delete out.layers;
    const sfx = a ? sfxA : sfxB;
    if (sfx.length) out.sfx = sfx;
    else delete out.sfx;
    if (!a) {
      delete out.transition_in;
      out.narration = null;
      out.audio = null;
    }
    // 随素材 follows its part of the clip both ways (duration_ms is its minimum: the floor, at least
    // 1 s, when the part plays as long as the half shows; else the shown length, so it is held).
    if (m === "clip") {
      const fileMs = facts.fileMs?.(s.video!, null) ?? null;
      const source = clip ? clipSourceMs(clip, fileMs) : null;
      const play = source != null ? source / (clip!.fit_time === "stretch" ? 1 : clip!.speed ?? 1) : null;
      const floor = sceneFloorMs({ ...out, duration_ms: shown });
      out.duration_ms = play != null && play >= shown - 1 ? Math.min(shown, Math.max(MIN_FLEXIBLE_MS, floor)) : shown;
    } else {
      // The second half is never shorter than what is timed inside it: when beat sync made the
      // scene shorter than saved, its keyframes, layers and sounds may reach past the shown end.
      out.duration_ms = a ? shown : Math.max(shown, sceneFloorMs({ ...out, duration_ms: shown }));
      if (out.duration_ms !== shown) longer = true;
    }
    return out;
  };
  let longer = false;
  const first = half("a");
  const second = { ...half("b"), id: uniqueId(s.id, idsOf(t.scenes)) };
  const scenes = [...t.scenes.slice(0, index), first, second, ...t.scenes.slice(index + 1)];
  let timeline: VideoTimeline = { ...t, scenes };
  // The logo hidden on the scene stays hidden on both halves.
  const hide = t.brand?.logo?.hide_on;
  if (hide?.includes(s.id)) timeline = { ...timeline, brand: { ...t.brand!, logo: { ...t.brand!.logo!, hide_on: [...hide, second.id] } } };
  if (longer) notes.push(`The second part must hold its keyframes / layers, so it is longer than the remaining part shown (${(second.duration_ms / 1000).toFixed(2)} s) and the total length changes`);
  const added = newProblems(t, timeline, { [second.id]: s.id });
  if (added.length) return fail(`Splitting would cause problems, so it was cancelled: ${added.join("; ")}`);
  return { ok: true, timeline, selection: { kind: "scene", index: index + 1 }, notes };
};

// ---- copy and paste --------------------------------------------------------------------------------

/** The clipboard format: JSON text with this marker, so any text editor shows what it is. */
export const CLIPBOARD_TYPE = "vimmer/scenes";

export type ScenesClip = {
  type: typeof CLIPBOARD_TYPE;
  version: 1;
  /** The project the scenes were copied from (null: a plain file). */
  project: string | null;
  /** Paths (project-relative) that were files of that project. */
  projectFiles: string[];
  scenes: Scene[];
};

export type RefContext = {
  /** The open project's folder (null: a plain timeline file). */
  projectDir: string | null;
  /** The current path of a file of the open project named by id; null when unknown. */
  pathOfId: (id: string) => string | null;
  /** The id of a file of the open project by its path (null: not one). */
  idOfPath: (path: string) => string | null;
  /** Whether a path is a file of the open project. */
  isProjectFile: (path: string) => boolean;
};

/**
 * The scenes at `indices` as clipboard text. Files named by id (`asset:<id>`) become their paths,
 * since an id means nothing outside its project; the paths that are the project's own files are
 * listed, so a paste into another project can copy those files in. `missing`: ids the project does
 * not know any more (the file is gone): they stay as they are and are missing wherever pasted.
 */
export const copyScenes = (t: VideoTimeline, indices: number[], ctx: RefContext): { text: string; count: number; missing: string[] } => {
  const set = sorted(indices.filter((i) => i >= 0 && i < t.scenes.length));
  const scenes = set.map((i) => copyScene(t.scenes[i]));
  const files = new Set<string>();
  const missing: string[] = [];
  const holder = { scenes };
  forEachMediaRef(holder, (ref, _site, put) => {
    const id = assetIdOf(ref);
    if (id !== null) {
      const path = ctx.pathOfId(id);
      if (path) {
        put(path);
        files.add(path);
      } else missing.push(ref);
    } else if (ctx.projectDir && ctx.isProjectFile(ref)) files.add(ref);
  });
  const clip: ScenesClip = { type: CLIPBOARD_TYPE, version: 1, project: ctx.projectDir, projectFiles: [...files].sort(), scenes };
  return { text: JSON.stringify(clip, null, 2), count: scenes.length, missing };
};

// Required fields a hand-written clipboard scene may leave out.
const SCENE_DEFAULTS: Partial<Scene> = { highlights: [], image: null, motion: "static", audio: null, text: null };

/** Clipboard text as scenes, or null when it is not ours (any other text). */
export const parseScenesClip = (text: string): ScenesClip | null => {
  let v: unknown;
  try {
    v = JSON.parse(text);
  } catch {
    return null;
  }
  if (typeof v !== "object" || v === null) return null;
  const o = v as Partial<ScenesClip>;
  if (o.type !== CLIPBOARD_TYPE || !Array.isArray(o.scenes) || o.scenes.length === 0) return null;
  const okScene = (s: unknown) =>
    typeof s === "object" && s !== null && typeof (s as Scene).id === "string" && typeof (s as Scene).duration_ms === "number";
  if (!o.scenes.every(okScene)) return null;
  return {
    type: CLIPBOARD_TYPE,
    version: 1,
    project: typeof o.project === "string" ? o.project : null,
    projectFiles: Array.isArray(o.projectFiles) ? o.projectFiles.filter((p): p is string => typeof p === "string") : [],
    scenes: o.scenes.map((s) => ({ ...SCENE_DEFAULTS, ...(s as Partial<Scene>) }) as Scene),
  };
};

/** A file of another project that the pasted scenes use: where it is, to be copied into this one. */
export type ForeignFile = { path: string; absolute: string };

export type PasteResult =
  | { ok: true; timeline: VideoTimeline; selection: Selection; notes: string[]; foreign: ForeignFile[] }
  | { ok: false; reason: string };

/**
 * `clip` pasted after scene `after` (-1: first). Ids are made unique; a transition on what lands
 * first is dropped. References:
 * - same project (or plain file to plain file): paths of this project's files become ids again;
 * - another project: its own files cannot be found here by their paths, so they are listed as
 *   `foreign` (App copies them into this project and passes `imported`: path → new reference);
 *   until then (or in a plain file) they stay paths and a note says they are missing here;
 * - files outside any project (the shared `public/` assets) stay paths.
 */
export const pasteScenes = (t: VideoTimeline, clip: ScenesClip, after: number, ctx: RefContext, imported: Record<string, string> = {}): PasteResult => {
  if (clip.scenes.length === 0) return { ok: false, reason: "The clipboard has no scenes" };
  const taken = idsOf(t.scenes);
  const origin: Record<string, string> = {};
  const scenes = clip.scenes.map((s) => {
    const copy = copyScene(s);
    const id = uniqueId(copy.id, taken);
    taken.add(id);
    origin[id] = copy.id;
    return { ...copy, id };
  });
  const elsewhere = clip.project !== null && clip.project !== ctx.projectDir;
  const own = new Set(clip.projectFiles);
  const foreign = new Map<string, ForeignFile>();
  const lost = new Set<string>();
  const missing = new Set<string>();
  forEachMediaRef({ scenes }, (ref, _site, put) => {
    const id = assetIdOf(ref);
    if (id !== null) {
      // An id the source project no longer knew: if this project knows it, it is this project's file.
      if (!ctx.pathOfId(id)) missing.add(ref);
      return;
    }
    if (elsewhere && own.has(ref)) {
      if (imported[ref]) return put(imported[ref]);
      foreign.set(ref, { path: ref, absolute: `${clip.project}/${ref}` });
      lost.add(ref);
      return;
    }
    const known = ctx.idOfPath(ref);
    if (known) put(assetRef(known));
  });
  const at = Math.max(0, Math.min(after + 1, t.scenes.length));
  const notes: string[] = [];
  const list = dropLeadingTransition([...t.scenes.slice(0, at), ...scenes, ...t.scenes.slice(at)], notes);
  const timeline = { ...t, scenes: list };
  if (lost.size) notes.push(`${lost.size} files belong to another project and are not here yet: ${[...lost].join(", ")}`);
  if (missing.size) notes.push(`${missing.size} files were already missing in the original project and stay missing after pasting`);
  notes.push(...newProblems(t, timeline, origin).filter((m) => !notes.includes(m)));
  const made = scenes.map((_, k) => at + k);
  return { ok: true, timeline, selection: sceneSelection(made, made[0]), notes, foreign: [...foreign.values()] };
};
