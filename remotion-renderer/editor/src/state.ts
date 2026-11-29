import type { Avatar, Brand, Look, SceneAvatar, SubtitleBox, TimelineSettings, Keyframe, Layer, LayerKind, Music, Scene, SceneTemplate, Transition, SubtitleCue, VideoTimeline } from "../../src/types/timeline";
import { templateScene } from "./templates";
import { checkedScene, type Selection } from "./model";
import { clampLayers, moveInStack, newLayer } from "./layers";
import { patchCue } from "../../src/subtitles/words";
import * as kfs from "./layerKeyframes";
import { clampBox } from "./subtitleBox";
import { endMerge, record, redo, undo, type Merge } from "./history";
import * as vo from "./voiceover";
import { withAvatar, withSceneAvatar } from "./avatarUi";
import { withBackground, withoutCarriedTrims } from "./background";
import { allowAll, deleteCue, ownCue, regenerate, syncDerived } from "./derivedSubtitles";
import { deleteScenes, duplicateScenes, insertScene, keptSceneSelection } from "./sceneOps";
import { copyLayerTo } from "./layerCopy";
import { materialize, settle, sharedIds } from "./components";

export type EditorState = {
  timeline: VideoTimeline;
  selection: Selection;
  history: VideoTimeline[];
  future: VideoTimeline[];
  // The edit run the next coalesced edit may join (see history.ts).
  merge?: Merge;
};

export type Action =
  | { type: "load"; timeline: VideoTimeline }
  // The same document with its media references written another way (paths of project files as
  // ids, on save): no undo step, the selection stays.
  | { type: "replaceRefs"; timeline: VideoTimeline }
  | { type: "select"; selection: Selection }
  // A scene keeps exactly one background: setting a clip clears the image and the other way round
  // (background.ts withBackground).
  | { type: "patchScene"; index: number; patch: Partial<Scene> }
  // A new scene after scene `after` (-1: first); without `after`, at the end.
  | { type: "addScene"; after?: number }
  // The last remaining scene is never deleted.
  | { type: "deleteScene"; index: number }
  | { type: "duplicateScene"; index: number }
  | { type: "moveScene"; index: number; delta: -1 | 1 }
  | { type: "setTransition"; index: number; transition: Transition | null }
  | { type: "addKeyframe"; sceneIndex: number; keyframe: Keyframe }
  | { type: "patchKeyframe"; sceneIndex: number; index: number; patch: Partial<Keyframe> }
  | { type: "moveKeyframe"; sceneIndex: number; index: number; atMs: number }
  | { type: "deleteKeyframe"; sceneIndex: number; index: number }
  // `src`: the file of a new image, icon or video layer (chosen before the layer is added).
  | { type: "addLayer"; sceneIndex: number; kind: LayerKind; src?: string }
  // `patch` replaces whole keys; a key set to undefined is removed (back to its default).
  | { type: "patchLayer"; sceneIndex: number; index: number; patch: Partial<Record<string, unknown>> }
  // Layer `index` of scene `sceneIndex` copied into the scenes `targets` (layerCopy.ts copyLayerTo):
  // one undo step; the selection stays.
  | { type: "copyLayerTo"; sceneIndex: number; index: number; targets: number[] }
  | { type: "deleteLayer"; sceneIndex: number; index: number }
  // Keyframes of layer `index`; `keyframe` is the keyframe's index in the layer's list.
  | { type: "addLayerKeyframe"; sceneIndex: number; index: number; atMs: number; pose: kfs.Pose }
  | { type: "patchLayerKeyframe"; sceneIndex: number; index: number; keyframe: number; patch: Partial<Omit<Keyframe, "at_ms">> }
  | { type: "moveLayerKeyframe"; sceneIndex: number; index: number; keyframe: number; atMs: number }
  | { type: "deleteLayerKeyframe"; sceneIndex: number; index: number; keyframe: number }
  | { type: "moveLayer"; sceneIndex: number; index: number; delta: -1 | 1 }
  // A derived cue (`auto`, derivedSubtitles.ts) becomes the user's when patched or when a sibling
  // is deleted; `toCue` converts its video time to saved cue time (timeMap.ts displayToCue).
  | { type: "patchSubtitle"; index: number; patch: Partial<SubtitleCue>; toCue?: (ms: number) => number }
  | { type: "addSubtitle"; startMs: number }
  | { type: "deleteSubtitle"; index: number; toCue?: (ms: number) => number }
  // The derived cues of a resolution of the current document (`resolved`: its resolved timeline)
  // written into the document. Not an undo step (derivedSubtitles.ts says why).
  | { type: "syncDerivedSubtitles"; resolved: VideoTimeline }
  // Every derived cue dropped, so the next resolution makes them again (`allow`: also turn them
  // back on where the user had deleted one). One undo step.
  | { type: "regenerateSubtitles"; allow?: boolean }
  | { type: "setResolution"; width: number; height: number }
  | { type: "setMusic"; music: Music | null }
  | { type: "patchMusic"; patch: Partial<Music> }
  // The whole brand (null removes it). Brand edits are undoable like any other edit.
  | { type: "setBrand"; brand: Brand | null }
  // Where the subtitles sit (null: the built-in place).
  | { type: "setSubtitleBox"; box: SubtitleBox | null }
  // The default look of every scene (null removes it).
  | { type: "setLook"; look: Look | null }
  // The render settings that change the video (`settings`, design B.4); undefined removes them.
  | { type: "setSettings"; settings: TimelineSettings | undefined }
  // 数字人讲解人: the timeline's avatar (photo and look; null removes it) and a scene's own
  // settings (show it here or not, corner, other photo; null removes them). avatarUi.ts.
  | { type: "setAvatar"; patch: Partial<Avatar> | null }
  | { type: "setSceneAvatar"; index: number; patch: Partial<SceneAvatar> | null }
  // A new scene made from a template, after scene `after` (-1: at the start).
  | { type: "insertTemplate"; name: string; after: number; params?: SceneTemplate["params"] }
  | { type: "patchTemplate"; index: number; params: SceneTemplate["params"] }
  // The voice-over track (旁白音轨, voiceover.ts). `lengths`: file lengths measured so far.
  | { type: "moveVoiceover"; index: number; startMs: number; lengths: vo.Lengths }
  | { type: "trimVoiceover"; index: number; edge: "start" | "end"; trimMs: number; lengths: vo.Lengths }
  | { type: "setVoiceoverGain"; index: number; gain: number }
  | { type: "deleteVoiceover"; index: number }
  // A whole new document made by an editor command that was checked first (adding a clip, moving
  // a scene's audio to the track, aligning scenes to the voice-over): one undo step.
  | { type: "commitTimeline"; timeline: VideoTimeline; selection?: Selection }
  // An operation on shared layers or scene masters (components.ts: make shared, reset, detach…):
  // its result is already derived and is taken as it is (one undo step), not written back.
  | { type: "componentOp"; timeline: VideoTimeline; selection?: Selection }
  // 按旁白对齐场景: every scene's new length at once (one undo step); keyframes, layers and
  // transitions are kept inside the new lengths like after a resize.
  | { type: "setSceneDurations"; durations: number[]; ids: string[] }
  // A whole timeline proposed by the editing assistant and accepted by the user: one undo step.
  | { type: "applyAssistant"; timeline: VideoTimeline }
  | { type: "undo" }
  | { type: "redo" }
  // An edit made by typing in a field (or dragging a slider): consecutive ones with the same `key`,
  // each within a second of the last, are one undo step. `at` is the event time in ms.
  | { type: "coalesce"; key: string; at: number; action: Action }
  // The field lost focus: the next edit starts a new undo step.
  | { type: "endMerge" };

// An edit's new document and selection. The reducer records it in the history (history.ts).
const commit = (state: EditorState, timeline: VideoTimeline, selection = state.selection): EditorState => ({
  ...state,
  timeline,
  selection,
});

const sameTimeline = (a: VideoTimeline, b: VideoTimeline): boolean => JSON.stringify(a) === JSON.stringify(b);

/** `t` with layer `index` of scene `sceneIndex` patched (a key set to undefined is removed), or null when there is no such layer. */
const patchedLayer = (t: VideoTimeline, sceneIndex: number, index: number, patch: Partial<Record<string, unknown>>): VideoTimeline | null => {
  const layer = t.scenes[sceneIndex]?.layers?.[index];
  if (!layer) return null;
  // A layer timed by hand no longer follows the narration's words (`cue`).
  const retimed = ("start_ms" in patch || "end_ms" in patch) && !("cue" in patch) ? { cue: undefined } : {};
  let merged = Object.fromEntries(Object.entries({ ...layer, ...patch, ...retimed }).filter(([, v]) => v !== undefined)) as Layer;
  // Another file in a video layer: the old file's trims do not carry over.
  if (layer.kind === "video" && merged.kind === "video") merged = withoutCarriedTrims(layer, merged);
  const layers = t.scenes[sceneIndex].layers!.map((l, i) => (i === index ? merged : l));
  return withLayers(t, sceneIndex, layers);
};

/**
 * An edit's result with its changes to derived content (shared layers, instances of a scene
 * master) written back to their source in the scope the user chose, and everything derived
 * again (components.ts `settle`).
 */
const settled = (before: EditorState, after: EditorState): EditorState => {
  if (after.timeline === before.timeline) return after;
  const timeline = settle(before.timeline, after.timeline);
  if (timeline === after.timeline) return after;
  // Shared layers go back to the end of each scene, so a selected layer is found again by its id.
  let selection = after.selection;
  if (selection.kind === "layer") {
    const id = after.timeline.scenes[selection.sceneIndex]?.layers?.[selection.index]?.id;
    const index = (timeline.scenes[selection.sceneIndex]?.layers ?? []).findIndex((l) => l.id === id);
    selection = index >= 0 ? { ...selection, index } : { kind: "scene", index: selection.sceneIndex };
  }
  return { ...after, timeline, selection };
};

export const reducer = (state: EditorState, action: Action): EditorState => {
  switch (action.type) {
    case "load":
      // Derived content is derived again on opening (a hand-edited or stale copy never shows).
      return { timeline: materialize(action.timeline), selection: { kind: "none" }, history: [], future: [], merge: null };
    case "replaceRefs":
      return { ...state, timeline: action.timeline };
    case "select":
      return { ...state, selection: action.selection };
    case "undo":
    case "redo": {
      const next = action.type === "undo" ? undo(state) : redo(state);
      return next ? { ...next, selection: keptSelection(state.selection, next.timeline) } : state;
    }
    case "endMerge":
      return endMerge(state);
    case "syncDerivedSubtitles": {
      const next = syncDerived(state.timeline, action.resolved);
      if (!next) return state;
      const selection = keptSelection(state.selection, next);
      return { ...state, timeline: next, selection };
    }
    case "componentOp":
      return record(state, commit(state, action.timeline, action.selection ?? keptSelection(state.selection, action.timeline)), null, sameTimeline);
    case "coalesce":
      return record(state, settled(state, edit(state, action.action)), { key: action.key, at: action.at }, sameTimeline);
    default:
      return record(state, settled(state, edit(state, action)), null, sameTimeline);
  }
};

// After undo or redo, the selection stays when what it points at still exists.
const keptSelection = (sel: Selection, t: VideoTimeline): Selection => {
  switch (sel.kind) {
    case "scene":
      return keptSceneSelection(sel, t.scenes.length);
    case "keyframe":
      return t.scenes[sel.sceneIndex]?.keyframes?.[sel.index] ? sel : { kind: "none" };
    case "layer": {
      const layer = t.scenes[sel.sceneIndex]?.layers?.[sel.index];
      if (!layer) return { kind: "none" };
      return sel.keyframe !== undefined && !layer.keyframes?.[sel.keyframe] ? { kind: "layer", sceneIndex: sel.sceneIndex, index: sel.index } : sel;
    }
    case "subtitle":
      return t.subtitles[sel.index] ? sel : { kind: "none" };
    case "music":
      return t.music ? sel : { kind: "none" };
    case "voiceover":
      return t.voiceover?.[sel.index] ? sel : { kind: "none" };
    case "none":
      return sel;
  }
};

// A clip's index changes when the track is re-sorted by time: follow the clip by its id.
const clipSelection = (t: VideoTimeline, id: string | undefined): Selection => {
  const index = vo.clipsOf(t).findIndex((c) => c.id === id);
  return index >= 0 ? { kind: "voiceover", index } : { kind: "none" };
};

// Keeps scene-local motion valid after structural edits (resize, reorder, delete):
// no transition on the first scene, transitions and keyframes stay inside the scene.
const normalizeScenes = (scenes: Scene[]): Scene[] =>
  scenes.map((s, i) => {
    let next = s;
    // Times inside a scene are kept within the length it is sure to have: `duration_ms`, or under
    // 随旁白 / 随素材 (where that is only a minimum) at least its floor (model.ts `checkedScene`).
    const len = checkedScene(s).duration_ms;
    if (next.transition_in) {
      if (i === 0) {
        const { transition_in: _drop, ...rest } = next;
        next = rest;
      } else if (next.transition_in.duration_ms > len) {
        next = { ...next, transition_in: { ...next.transition_in, duration_ms: len } };
      }
    }
    if (next.keyframes?.some((k) => k.at_ms > len)) {
      const kept: Keyframe[] = [];
      for (const k of next.keyframes) {
        const at = Math.min(k.at_ms, len);
        if (kept.length && kept[kept.length - 1].at_ms >= at) continue; // would duplicate: drop
        kept.push({ ...k, at_ms: at });
      }
      next = { ...next, keyframes: kept };
    }
    const layers = clampLayers(next.layers, len);
    if (layers !== next.layers) next = { ...next, layers };
    return next;
  });

const withScene = (t: VideoTimeline, i: number, fn: (s: Scene) => Scene): VideoTimeline => ({
  ...t,
  scenes: t.scenes.map((s, j) => (j === i ? fn(s) : s)),
});

const withLayers = (t: VideoTimeline, sceneIndex: number, layers: Layer[]): VideoTimeline =>
  withScene(t, sceneIndex, (s) => {
    if (layers.length > 0) return { ...s, layers };
    const { layers: _l, ...rest } = s;
    return rest;
  });

// Removes optional keys whose value is undefined so they are not written to the JSON.
const compactKeyframe = (k: Keyframe): Keyframe =>
  Object.fromEntries(Object.entries(k).filter(([, v]) => v !== undefined)) as Keyframe;

const withLayer = (state: EditorState, sceneIndex: number, index: number, fn: (l: Layer, sceneMs: number) => Layer): VideoTimeline | null => {
  const t = state.timeline;
  const scene = t.scenes[sceneIndex];
  const layer = scene?.layers?.[index];
  if (!layer) return null;
  const next = fn(layer, scene.duration_ms);
  if (next === layer) return null;
  return withLayers(t, sceneIndex, scene.layers!.map((l, i) => (i === index ? next : l)));
};

// Applies one edit to the document (history is handled by `reducer`).
const edit = (state: EditorState, action: Action): EditorState => {
  const t = state.timeline;
  switch (action.type) {
    case "load":
    case "replaceRefs":
    case "select":
    case "undo":
    case "redo":
    case "coalesce":
    case "endMerge":
    case "syncDerivedSubtitles":
    case "componentOp":
      return state;
    case "patchScene": {
      const scenes = t.scenes.map((s, i) => {
        if (i !== action.index) return s;
        const next = withBackground(s, action.patch);
        // 自动 is the absence of `duration_mode` (never written as a value).
        if ("duration_mode" in next && next.duration_mode === undefined) delete next.duration_mode;
        return next;
      });
      return commit(state, { ...t, scenes: normalizeScenes(scenes) });
    }
    case "setTransition": {
      if (action.index === 0 && action.transition) return state;
      return commit(
        state,
        withScene(t, action.index, (s) => {
          const { transition_in: _old, ...rest } = s;
          if (!action.transition) return rest;
          const ms = Math.max(1, Math.min(Math.round(action.transition.duration_ms), s.duration_ms));
          return { ...rest, transition_in: { kind: action.transition.kind, duration_ms: ms } };
        }),
      );
    }
    case "addKeyframe": {
      const scene = t.scenes[action.sceneIndex];
      if (!scene) return state;
      const existing = scene.keyframes ?? [];
      const at = Math.max(0, Math.min(Math.round(action.keyframe.at_ms), scene.duration_ms));
      if (existing.some((k) => k.at_ms === at)) return state;
      const list = [...existing, compactKeyframe({ ...action.keyframe, at_ms: at })].sort((a, b) => a.at_ms - b.at_ms);
      const index = list.findIndex((k) => k.at_ms === at);
      return commit(state, withScene(t, action.sceneIndex, (s) => ({ ...s, keyframes: list })), {
        kind: "keyframe", sceneIndex: action.sceneIndex, index,
      });
    }
    case "patchKeyframe": {
      const scene = t.scenes[action.sceneIndex];
      const kf = scene?.keyframes?.[action.index];
      if (!scene || !kf) return state;
      const list = scene.keyframes!.map((k, i) => (i === action.index ? compactKeyframe({ ...k, ...action.patch, at_ms: k.at_ms }) : k));
      return commit(state, withScene(t, action.sceneIndex, (s) => ({ ...s, keyframes: list })));
    }
    case "moveKeyframe": {
      const scene = t.scenes[action.sceneIndex];
      const list = scene?.keyframes;
      if (!scene || !list?.[action.index]) return state;
      // Stay strictly between the neighbours (order kept, no duplicates) and inside the scene.
      const lo = action.index > 0 ? list[action.index - 1].at_ms + 1 : 0;
      const hi = action.index < list.length - 1 ? list[action.index + 1].at_ms - 1 : scene.duration_ms;
      if (lo > hi) return state;
      const at = Math.max(lo, Math.min(Math.round(action.atMs), hi));
      if (at === list[action.index].at_ms) return state;
      const next = list.map((k, i) => (i === action.index ? { ...k, at_ms: at } : k));
      return commit(state, withScene(t, action.sceneIndex, (s) => ({ ...s, keyframes: next })));
    }
    case "deleteKeyframe": {
      const scene = t.scenes[action.sceneIndex];
      if (!scene?.keyframes) return state;
      const next = scene.keyframes.filter((_, i) => i !== action.index);
      return commit(
        state,
        withScene(t, action.sceneIndex, (s) => {
          if (next.length > 0) return { ...s, keyframes: next };
          const { keyframes: _k, ...rest } = s;
          return rest;
        }),
        { kind: "scene", index: action.sceneIndex },
      );
    }
    case "addLayer": {
      const scene = t.scenes[action.sceneIndex];
      if (!scene) return state;
      // Not the id of a shared layer (even one this scene leaves out): that id is the shared layer.
      const made = newLayer(action.kind, scene, t.resolution, sharedIds(t));
      const layer = action.src && "src" in made ? ({ ...made, src: action.src } as Layer) : made;
      const layers = [...(scene.layers ?? []), layer];
      return commit(state, withLayers(t, action.sceneIndex, layers), {
        kind: "layer", sceneIndex: action.sceneIndex, index: layers.length - 1,
      });
    }
    case "patchLayer": {
      const next = patchedLayer(t, action.sceneIndex, action.index, action.patch);
      return next ? commit(state, next) : state;
    }
    case "copyLayerTo": {
      const r = copyLayerTo(t, action.sceneIndex, action.index, action.targets);
      return r.copied.length ? commit(state, r.timeline) : state;
    }
    case "deleteLayer": {
      const list = t.scenes[action.sceneIndex]?.layers;
      if (!list?.[action.index]) return state;
      return commit(state, withLayers(t, action.sceneIndex, list.filter((_, i) => i !== action.index)), {
        kind: "scene", index: action.sceneIndex,
      });
    }
    case "addLayerKeyframe": {
      const layer = t.scenes[action.sceneIndex]?.layers?.[action.index];
      const sceneMs = t.scenes[action.sceneIndex]?.duration_ms ?? 0;
      const added = layer ? kfs.addKeyframe(layer, sceneMs, action.atMs, action.pose) : null;
      if (!added) return state;
      const next = withLayer(state, action.sceneIndex, action.index, () => added.layer);
      return next ? commit(state, next, { kind: "layer", sceneIndex: action.sceneIndex, index: action.index, keyframe: added.index }) : state;
    }
    case "patchLayerKeyframe": {
      const next = withLayer(state, action.sceneIndex, action.index, (l) => kfs.patchKeyframe(l, action.keyframe, action.patch));
      return next ? commit(state, next) : state;
    }
    case "moveLayerKeyframe": {
      const next = withLayer(state, action.sceneIndex, action.index, (l, ms) => kfs.moveKeyframe(l, ms, action.keyframe, action.atMs));
      return next ? commit(state, next) : state;
    }
    case "deleteLayerKeyframe": {
      const next = withLayer(state, action.sceneIndex, action.index, (l) => kfs.deleteKeyframe(l, action.keyframe));
      return next ? commit(state, next, { kind: "layer", sceneIndex: action.sceneIndex, index: action.index }) : state;
    }
    case "moveLayer": {
      const list = t.scenes[action.sceneIndex]?.layers;
      if (!list?.[action.index]) return state;
      const moved = list[action.index];
      const next = moveInStack(list, action.index, action.delta);
      if (next === list) return state;
      const index = next.findIndex((l) => l.id === moved.id);
      return commit(state, withLayers(t, action.sceneIndex, next), { kind: "layer", sceneIndex: action.sceneIndex, index });
    }
    case "addScene": {
      const made = insertScene(t, action.after ?? t.scenes.length - 1);
      return made.ok ? commit(state, { ...made.timeline, scenes: normalizeScenes(made.timeline.scenes) }, made.selection) : state;
    }
    case "deleteScene": {
      const made = deleteScenes(t, [action.index]);
      return made.ok ? commit(state, { ...made.timeline, scenes: normalizeScenes(made.timeline.scenes) }, { kind: "none" }) : state;
    }
    case "duplicateScene": {
      // The copy gets a free id (`<id>-2`…), so duplicating twice never makes two equal ids.
      const made = duplicateScenes(t, [action.index]);
      return made.ok ? commit(state, made.timeline, made.selection) : state;
    }
    case "moveScene": {
      const target = action.index + action.delta;
      if (target < 0 || target >= t.scenes.length) return state;
      const scenes = [...t.scenes];
      [scenes[action.index], scenes[target]] = [scenes[target], scenes[action.index]];
      return commit(state, { ...t, scenes: normalizeScenes(scenes) }, { kind: "scene", index: target });
    }
    case "patchSubtitle": {
      const subtitles = t.subtitles.map((c, i) => (i === action.index ? patchCue(ownCue(c, action.toCue), action.patch) : c));
      return commit(state, { ...t, subtitles });
    }
    case "addSubtitle": {
      const cue: SubtitleCue = { start_ms: action.startMs, end_ms: action.startMs + 2000, text: "Subtitle" };
      const subtitles = [...t.subtitles, cue];
      return commit(state, { ...t, subtitles }, { kind: "subtitle", index: subtitles.length - 1 });
    }
    case "deleteSubtitle":
      return commit(state, deleteCue(t, action.index, action.toCue), { kind: "none" });
    case "regenerateSubtitles": {
      const next = regenerate(action.allow ? allowAll(t) : t);
      return commit(state, next, state.selection.kind === "subtitle" ? { kind: "none" } : state.selection);
    }
    case "setResolution":
      return commit(state, { ...t, resolution: { width: action.width, height: action.height } });
    case "setMusic":
      return commit(state, { ...t, music: action.music }, action.music ? { kind: "music" } : { kind: "none" });
    case "patchMusic": {
      if (!t.music) return state;
      return commit(state, { ...t, music: { ...t.music, ...action.patch } });
    }
    case "setSubtitleBox": {
      const { subtitle_box: _old, ...rest } = t;
      return commit(state, action.box ? { ...rest, subtitle_box: clampBox(action.box) } : rest);
    }
    case "setLook": {
      const { look: _old, ...rest } = t;
      return commit(state, action.look ? { ...rest, look: action.look } : rest);
    }
    case "setSettings": {
      const { settings: _old, ...rest } = t;
      return commit(state, action.settings ? { ...rest, settings: action.settings } : rest);
    }
    case "setAvatar":
      return commit(state, withAvatar(t, action.patch));
    case "setSceneAvatar":
      return t.scenes[action.index] ? commit(state, withSceneAvatar(t, action.index, action.patch)) : state;
    case "setBrand": {
      const { brand: _old, ...rest } = t;
      return commit(state, action.brand ? { ...rest, brand: action.brand } : rest);
    }
    case "insertTemplate": {
      const scene = templateScene(action.name, t, action.params);
      const at = Math.max(0, Math.min(action.after + 1, t.scenes.length));
      // Fade in from the previous scene like the demo; the first scene cannot have a transition.
      if (at > 0) scene.transition_in = { kind: "fade", duration_ms: 400 };
      const scenes = [...t.scenes.slice(0, at), scene, ...t.scenes.slice(at)];
      return commit(state, { ...t, scenes: normalizeScenes(scenes) }, { kind: "scene", index: at });
    }
    case "patchTemplate": {
      const scene = t.scenes[action.index];
      if (!scene?.template) return state;
      const params = Object.fromEntries(Object.entries(action.params ?? {}).filter(([, v]) => v !== undefined && v !== ""));
      return commit(state, withScene(t, action.index, (s) => ({ ...s, template: { ...scene.template!, params } })));
    }
    case "moveVoiceover": {
      const clip = vo.clipsOf(t)[action.index];
      const next = vo.moveClip(t, action.index, action.startMs, action.lengths);
      return next === t ? state : commit(state, next, clipSelection(next, clip?.id));
    }
    case "trimVoiceover": {
      const clip = vo.clipsOf(t)[action.index];
      const next = vo.trimClip(t, action.index, action.edge, action.trimMs, action.lengths);
      return next === t ? state : commit(state, next, clipSelection(next, clip?.id));
    }
    case "setVoiceoverGain": {
      const next = vo.setGain(t, action.index, action.gain);
      return next === t ? state : commit(state, next);
    }
    case "deleteVoiceover": {
      const next = vo.deleteClip(t, action.index);
      return next === t ? state : commit(state, next, { kind: "none" });
    }
    case "commitTimeline":
      return commit(state, action.timeline, action.selection ?? keptSelection(state.selection, action.timeline));
    case "setSceneDurations": {
      const next = vo.withSceneDurations(t, action.durations, action.ids);
      if ("error" in next || next === t) return state;
      // The scenes it changes become 固定 at their new length (design B.3: the voice-over track
      // does not drive scene lengths, so an aligned scene must not grow back to its narration).
      const scenes = next.scenes.map((s, i) => (s === t.scenes[i] ? s : { ...s, duration_mode: "fixed" as const }));
      return commit(state, { ...next, scenes: normalizeScenes(scenes) });
    }
    case "applyAssistant": {
      const next = { ...action.timeline, subtitles: action.timeline.subtitles ?? [] };
      return commit(state, next, keptSelection(state.selection, next));
    }
  }
};
