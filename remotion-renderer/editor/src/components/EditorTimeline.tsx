import { useEffect, useMemo, useRef, useState, type Dispatch, type MutableRefObject, type PointerEvent as ReactPointerEvent } from "react";
import type { SubtitleCue, VideoClip, VideoTimeline } from "../../../src/types/timeline";
import { msToFrames } from "../../../src/layout";
import { timecode, type Selection } from "../model";
import type { Action } from "../state";
import type { BeatMark } from "../beats";
import { keyframeRange, layerSpan } from "../layerKeyframes";
import { ResizeHandle, usePersistedSize } from "./layout/Split";
import { clamp, restore } from "./layout/layout";
import * as vo from "../voiceover";
import { ASSET_DRAG_TYPE, assetRefOf, type AssetDrag } from "../studio/AssetPanel";
import { refName, refShortName, refTitle, useProjectFiles } from "../studio/session";
import { clickSeekFrame, gapAt, gapIsNoop, selectedScenes } from "../sceneOps";
import { ROUNDING_MS, cueSpan, dragOutcome, dragPatch, draggedSavedMs, frameMs, snapPoints as mapSnapPoints, spanLabel, withDraggedLength, withSpanFrames, type TimeMap } from "../timeMap";
import { clipView, consecutive, peekClip, spreadRuns, trimGesture, trimReadout, trimStartOf, type TrimEdge, type TrimOutcome, type TrimStart } from "../clipTrim";
import { audioOffsetAfter, cueChanged, cueEdges, dragCue, snapDelta, type CueOp } from "../timelineDrag";
import type { TimelineMedia } from "../timelineMedia";
import { FileTiles, FileWave, SceneStrip } from "./TimelineMediaViews";
import { ALL, inRange, rulerTicks, visibleRange, type XRange } from "../timelineWindow";
import { forPlatform } from "../platform";

// The track-label column: resizable, remembered like the studio's dividers.
const LABEL_W = 116;
const LABEL_MIN = 64;
const LABEL_MAX = 280;
const SNAP_PX = 8;
const TRACK_H = 46;
const MIN_DURATION_MS = 100;
// Zoom (pixels per second): the slider's range, and the step of ⌘+ / ⌘−. At 1 px/s a 10-minute
// video (the length cap) fits a 600 px wide timeline.
const PPS_MIN = 1;
const PPS_MAX = 160;
const ZOOM_STEP = 1.25;
// A press on a scene block becomes a reorder drag after this many pixels.
const DRAG_START_PX = 4;
// Reorder drag: the pointer this close to the scroll area's edge scrolls it (up to EDGE_SPEED px a frame).
const EDGE_PX = 48;
const EDGE_SPEED = 18;

/** What App.tsx can ask of the timeline (keyboard zoom). */
export type TimelineApi = { zoom: (dir: -1 | 1) => void; fit: () => void };

type Props = {
  timeline: VideoTimeline;
  // Display time (timeMap.ts): where each saved scene and cue is in the resolved timeline. The
  // frame, the ruler and every block are in this time; edits still address `timeline`.
  map: TimeMap;
  selection: Selection;
  frame: number;
  onSeek: (frame: number) => void;
  // Plays the preview from a frame (a double-click on a scene block plays it from its start).
  onPlayFrom?: (frame: number) => void;
  // Back to frame 0 (playback paused), like the Home key; the timeline also scrolls to its start.
  onToStart?: () => void;
  onSelect: (s: Selection) => void;
  dispatch: Dispatch<Action>;
  // Beats of the music in video time (after "Detect beats", or from a hand-set tempo).
  beatMarks?: BeatMark[];
  // Measured lengths of the voice-over files (audioLengths.ts).
  lengths?: vo.Lengths;
  // An audio asset dropped on the voice-over lane, at a time in ms.
  onDropVoiceover?: (path: string, atMs: number) => void;
  // A click on scene block `i` (⇧: range, ⌘/Ctrl: toggle). Default: select it alone.
  onSceneClick?: (i: number, mods: { shift: boolean; toggle: boolean }) => void;
  // The scenes `indices` dropped into gap `gap` (0..n of the current order). One undo step.
  onReorder?: (indices: number[], gap: number) => void;
  // The header's commands.
  onSplit?: () => void;
  onAddScene?: () => void;
  onHelp?: () => void;
  api?: MutableRefObject<TimelineApi | null>;
  // Derived media (timelineMedia.ts): filmstrips, waveforms, file lengths. Absent: plain blocks.
  media?: TimelineMedia;
  // While a clip's trim handle (or slip) is dragged: the still the preview shows, the frame at the
  // handle (null: the gesture ended). The drop itself is one patchScene.
  onTrimPeek?: (peek: { index: number; clip: VideoClip } | null) => void;
  // The file `src` spread over the consecutive scenes `indices` (one long take; clipTrim.ts spreadClip).
  onSpread?: (indices: number[], src: string) => void;
  // An asset dropped on scene block `index` (a video on a multi-selection spreads over it).
  onDropAsset?: (index: number, asset: AssetDrag) => void;
  // 口播剪辑 (P3-4): edit the shown scene's video by its transcript.
  onTalkEdit?: (index: number, src: string) => void;
};

type Drag =
  | { kind: "scrub" }
  | { kind: "keyframe"; sceneIndex: number; index: number; atMs: number; moved: boolean }
  // A keyframe of layer `index`: `keyframe` is its index in the layer's list.
  | { kind: "layerKeyframe"; sceneIndex: number; index: number; keyframe: number; atMs: number; moved: boolean }
  // A scene's right edge: `duration` is the SAVED length the drop will set (a minimum for a scene
  // that follows its speech or clip; below what drives it the drop makes the scene fixed, timeMap.ts dragOutcome).
  | { kind: "resize"; index: number; startDuration: number; duration: number }
  // A voice-over clip: moved by its body, trimmed by its edges. Committed once, when the drag ends.
  | { kind: "voMove"; index: number; startX: number; startMs: number; atMs: number }
  | { kind: "voTrim"; index: number; edge: "start" | "end"; startX: number; startTrim: number; trim: number }
  // A press on a scene block: a click until the pointer moves DRAG_START_PX, then a reorder drag of
  // `indices` (the selected scenes when the pressed one is among them) to gap `gap` (display time,
  // timeMap.ts spans). `alone`: on a click without moving, select the pressed scene alone.
  | { kind: "press"; index: number; indices: number[]; startX: number; alone: boolean }
  | { kind: "reorder"; index: number; indices: number[]; gap: number; clientX: number }
  // A background clip's in or out point, or both (slip), of scene `index` (clipTrim.ts trimGesture).
  | { kind: "trim"; index: number; edge: TrimEdge; startX: number; start: TrimStart; outcome: TrimOutcome }
  // A subtitle cue moved by its body or trimmed by an edge; `next` is the cue as it will be written.
  | { kind: "cue"; index: number; op: CueOp; startX: number; next: SubtitleCue }
  // A scene's audio moved inside its scene (its offset).
  | { kind: "audio"; index: number; startX: number; offset0: number; offset: number };

/** Where a trim gesture's source times lie on the timeline: the scene start and speed at its start. */
const trimAnchor = (start: TrimStart, fps: number) => {
  const v = clipView(start.clip, start.fileMs ?? start.clip.trim_end_ms ?? null, start.sceneFrames, fps);
  return { ts0: v.ts, s0: v.speed > 0 ? v.speed : 1 };
};

const STRIP_H = 38;
const ROW_STRIP_H = 30;

// Magnetic snapping: a point within SNAP_PX of a boundary pulls onto it and shows a guide.
const snapTo = (ms: number, points: number[], pps: number): { ms: number; guide: number | null } => {
  let best: number | null = null;
  for (const p of points) {
    if (Math.abs(p - ms) * (pps / 1000) <= SNAP_PX && (best === null || Math.abs(p - ms) < Math.abs(best - ms))) {
      best = p;
    }
  }
  return best === null ? { ms, guide: null } : { ms: best, guide: best };
};

const NO_LENGTHS: vo.Lengths = {};

export const EditorTimeline = ({
  timeline, map, selection, frame, onSeek, onPlayFrom, onToStart, onSelect, dispatch, beatMarks = [], lengths = NO_LENGTHS, onDropVoiceover,
  onSceneClick, onReorder, onSplit, onAddScene, onHelp, api, media, onTrimPeek, onSpread, onDropAsset, onTalkEdit,
}: Props) => {
  useProjectFiles();
  const [pps, setPps] = useState(60);
  const scrollRef = useRef<HTMLDivElement>(null);
  const picked = selectedScenes(selection);
  const [drag, setDrag] = useState<Drag | null>(null);
  const [guide, setGuide] = useState<number | null>(null);
  const rulerRef = useRef<HTMLDivElement>(null);
  const fps = timeline.fps;
  const [labelStored, saveLabel] = usePersistedSize("timeline-labels", LABEL_W);
  const [labelLive, setLabelLive] = useState<number | null>(null);
  const labelLiveRef = useRef<number | null>(null);
  const setLabel = (w: number | null) => {
    labelLiveRef.current = w;
    setLabelLive(w);
  };
  const labelStart = useRef(LABEL_W);
  const labelW = labelLive ?? clamp(Math.round(labelStored.size), LABEL_MIN, LABEL_MAX);
  const keepLabel = (w: number) => saveLabel({ size: clamp(Math.round(w), LABEL_MIN, LABEL_MAX), basis: null, collapsed: false });

  // The part of the tracks that is rendered (timelineWindow.ts): what shows plus a screen on each
  // side, updated when the scroll has moved half a screen, so a long timeline renders only the
  // blocks near the view on each edit and each playback frame.
  const [view, setView] = useState<XRange>(ALL);
  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    let raf = 0;
    const update = () => {
      raf = 0;
      const next = visibleRange(el.scrollLeft, el.clientWidth, labelW);
      const half = el.clientWidth / 2;
      setView((prev) => (Math.abs(prev.lo - next.lo) < half && Math.abs(prev.hi - next.hi) < half ? prev : next));
    };
    const later = () => {
      if (!raf) raf = requestAnimationFrame(update);
    };
    update();
    el.addEventListener("scroll", later, { passive: true });
    const ro = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(later);
    ro?.observe(el);
    return () => {
      el.removeEventListener("scroll", later);
      ro?.disconnect();
      if (raf) cancelAnimationFrame(raf);
    };
  }, [labelW]);

  // While a scene's edge is dragged, the blocks after it move (the drop re-resolves); so do they
  // while the clip of a scene that follows its clip is trimmed.
  const shown =
    drag?.kind === "resize"
      ? withDraggedLength(map, drag.index, drag.duration)
      : drag?.kind === "trim"
        ? withSpanFrames(map, drag.index, drag.outcome.sceneFrames)
        : map;
  // The clip a scene shows now (the dragged one while it is trimmed).
  const clipOf = (i: number): VideoClip | null | undefined =>
    drag?.kind === "trim" && drag.index === i ? drag.outcome.clip : timeline.scenes[i]?.video;
  const [dropTarget, setDropTarget] = useState<number | null>(null);
  const [trimNote, setTrimNote] = useState<string | null>(null);
  // Scenes that continue one file (a spread) and the cuts where it no longer continues.
  const runs = useMemo(
    () => spreadRuns(timeline, (i) => map.spans[i]?.frames ?? 0, (src) => media?.fileMs(src) ?? null),
    [timeline, map, media],
  );
  const brokenRun = (i: number) => runs.find((r) => r.broken.includes(i)) ?? null;
  // The file the header's "铺到所选场景" spreads: the shown scene's clip, else the first selected one's.
  const anchorIndex = selection.kind === "scene" ? selection.index : null;
  const spreadSrc =
    picked.length >= 2 && consecutive(picked)
      ? (anchorIndex !== null ? timeline.scenes[anchorIndex]?.video?.src : undefined) ?? picked.map((i) => timeline.scenes[i]?.video?.src).find(Boolean) ?? null
      : null;
  const starts = useMemo(() => shown.spans.map((sp) => sp.startMs), [shown]);
  const sceneLen = (i: number) => (shown.spans[i] ? shown.spans[i].endMs - shown.spans[i].startMs : 0);

  const totalMs = shown.totalMs;
  const contentW = Math.max(totalMs, 30_000) * (pps / 1000) + 240;
  // Scene ends, cue ends and beats (so a cut can be dragged onto one), all in display time.
  const snapPoints = useMemo(() => mapSnapPoints(map, timeline.subtitles, beatMarks.map((b) => b.ms)), [map, timeline.subtitles, beatMarks]);

  const msFromClientX = (clientX: number): number => {
    const rect = rulerRef.current!.getBoundingClientRect();
    return Math.max(0, (clientX - rect.left) / (pps / 1000));
  };

  // ⌘+ / ⌘− and ⇧Z (App.tsx): zoom about the playhead, and zoom to fit the whole video.
  const zoomTo = (next: number) => {
    const el = scrollRef.current;
    const v = clamp(Math.round(next * 10) / 10, PPS_MIN, PPS_MAX);
    if (el) {
      // Keep the playhead where it is on screen.
      const x = (frame / fps) * pps - el.scrollLeft;
      requestAnimationFrame(() => (el.scrollLeft = Math.max(0, (frame / fps) * v - x)));
    }
    setPps(v);
  };
  if (api) {
    api.current = {
      zoom: (dir) => zoomTo(dir > 0 ? pps * ZOOM_STEP : pps / ZOOM_STEP),
      fit: () => {
        const el = scrollRef.current;
        const room = (el?.clientWidth ?? 900) - labelW - 24;
        setPps(clamp(Math.floor((room / Math.max(1, totalMs / 1000)) * 10) / 10, PPS_MIN, PPS_MAX));
        if (el) el.scrollLeft = 0;
      },
    };
  }

  // Reorder drag: the gap under the pointer, and the scroll area following the pointer at its edges.
  const gapFor = (clientX: number) => gapAt(map.spans, msFromClientX(clientX));
  const reorderRef = useRef<Drag | null>(null);
  reorderRef.current = drag;
  const reordering = drag?.kind === "reorder";
  useEffect(() => {
    if (!reordering) return;
    let raf = 0;
    const step = () => {
      const d = reorderRef.current;
      const el = scrollRef.current;
      if (d?.kind === "reorder" && el) {
        const r = el.getBoundingClientRect();
        const left = r.left + labelW;
        const v = d.clientX < left + EDGE_PX ? -EDGE_SPEED * (1 - Math.max(0, d.clientX - left) / EDGE_PX) : d.clientX > r.right - EDGE_PX ? EDGE_SPEED * (1 - Math.max(0, r.right - d.clientX) / EDGE_PX) : 0;
        if (v !== 0) {
          const before = el.scrollLeft;
          el.scrollLeft = Math.max(0, before + v);
          if (el.scrollLeft !== before) setDrag({ ...d, gap: gapFor(d.clientX) });
        }
      }
      raf = requestAnimationFrame(step);
    };
    raf = requestAnimationFrame(step);
    return () => cancelAnimationFrame(raf);
    // gapFor reads the latest map through msFromClientX; restarting per render is not needed.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [reordering]);

  // Ruler scrubbing: pointer capture keeps the drag alive outside the element.
  const onRulerDown = (e: ReactPointerEvent<HTMLDivElement>) => {
    e.currentTarget.setPointerCapture(e.pointerId);
    setDrag({ kind: "scrub" });
    scrubTo(e.clientX);
  };
  const scrubTo = (clientX: number) => {
    const snapped = snapTo(msFromClientX(clientX), snapPoints, pps);
    setGuide(snapped.guide);
    onSeek(msToFrames(snapped.ms, fps));
  };

  useEffect(() => {
    if (!trimNote) return;
    const h = window.setTimeout(() => setTrimNote(null), 5000);
    return () => window.clearTimeout(h);
  }, [trimNote]);

  // Snapping in ms: SNAP_PX on screen, the playhead (display time), the beats.
  const snapTolMs = (SNAP_PX / pps) * 1000;
  const playheadMs = frameMs(frame, fps);
  const beatMs = beatMarks.map((b) => b.ms);

  /** Starts trimming scene `i`'s clip: its in point, out point, or both (slip). */
  const startTrim = (e: ReactPointerEvent<HTMLElement>, i: number, edge: TrimEdge) => {
    const scene = timeline.scenes[i];
    const sp = map.spans[i];
    if (!scene?.video || !sp) return;
    e.stopPropagation();
    e.preventDefault();
    if (!picked.includes(i)) onSelect({ kind: "scene", index: i });
    const start = trimStartOf(scene, media?.fileMs(scene.video.src) ?? null, sp.frames, fps);
    const outcome = start ? trimGesture(start, edge, 0) : null;
    if (!start || !outcome) {
      setTrimNote("This file’s length is not known yet, so trimming by dragging is unavailable (enter numbers in the inspector’s Clip settings)");
      return;
    }
    e.currentTarget.setPointerCapture(e.pointerId);
    setTrimNote(null);
    setDrag({ kind: "trim", index: i, edge, startX: e.clientX, start, outcome });
    onTrimPeek?.({ index: i, clip: peekClip(outcome, edge, fps) });
  };

  /** Points a cue edge snaps to: scene cuts, the ends, the playhead, beats, the other cues. */
  const cuePoints = (except: number): number[] => {
    const pts = [0, map.totalMs, playheadMs, ...beatMs, ...map.spans.map((sp) => sp.endMs)];
    timeline.subtitles.forEach((c, k) => {
      if (k === except) return;
      const d = cueSpan(map, c);
      pts.push(d.start, d.end);
    });
    return pts;
  };

  const onPointerMove = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (!drag) return;
    if (drag.kind === "trim") {
      const sp = map.spans[drag.index];
      if (!sp) return;
      const dx = ((e.clientX - drag.startX) / pps) * 1000;
      const outcome = trimGesture(drag.start, drag.edge, dx, { points: [playheadMs - sp.startMs], tolMs: snapTolMs });
      if (!outcome) return;
      // The guide shows where a handle snapped (the playhead, the scene's end).
      const { ts0, s0 } = trimAnchor(drag.start, fps);
      const at = drag.edge === "out" ? outcome.trimEnd : outcome.trimStart;
      const x = sp.startMs + (at - ts0) / s0;
      setGuide(drag.edge !== "slip" && Math.abs(x - playheadMs) < 1 ? playheadMs : drag.edge === "out" && !drag.start.follow && Math.abs(x - sp.endMs) < 1 ? sp.endMs : null);
      setDrag({ ...drag, outcome });
      onTrimPeek?.({ index: drag.index, clip: peekClip(outcome, drag.edge, fps) });
      return;
    }
    if (drag.kind === "cue") {
      const cue = timeline.subtitles[drag.index];
      if (!cue) return;
      const dx = ((e.clientX - drag.startX) / pps) * 1000;
      const s = snapDelta(cueEdges(map, cue, drag.op), dx, cuePoints(drag.index), snapTolMs);
      setGuide(s.guide);
      setDrag({ ...drag, next: dragCue(map, cue, drag.op, s.delta) });
      return;
    }
    if (drag.kind === "audio") {
      const scene = timeline.scenes[drag.index];
      const sp = map.spans[drag.index];
      if (!scene?.audio || !sp) return;
      const dx = ((e.clientX - drag.startX) / pps) * 1000;
      const pts = [0, map.totalMs, playheadMs, ...beatMs, ...map.spans.map((x) => x.startMs)];
      const s = snapDelta([sp.startMs + drag.offset0], dx, pts, snapTolMs);
      setGuide(s.guide);
      setDrag({ ...drag, offset: audioOffsetAfter(drag.offset0, s.delta, sp.endMs - sp.startMs, scene.duration_mode === "speech") });
      return;
    }
    if (drag.kind === "scrub") {
      scrubTo(e.clientX);
      return;
    }
    if (drag.kind === "press") {
      if (Math.abs(e.clientX - drag.startX) < DRAG_START_PX || !onReorder) return;
      setDrag({ kind: "reorder", index: drag.index, indices: drag.indices, gap: gapFor(e.clientX), clientX: e.clientX });
      return;
    }
    if (drag.kind === "reorder") {
      setDrag({ ...drag, gap: gapFor(e.clientX), clientX: e.clientX });
      return;
    }
    if (drag.kind === "keyframe") {
      const scene = timeline.scenes[drag.sceneIndex];
      const list = scene.keyframes ?? [];
      const lo = drag.index > 0 ? list[drag.index - 1].at_ms + 1 : 0;
      const hi = drag.index < list.length - 1 ? list[drag.index + 1].at_ms - 1 : scene.duration_ms;
      const raw = Math.round(msFromClientX(e.clientX) - starts[drag.sceneIndex]);
      setDrag({ ...drag, atMs: Math.max(lo, Math.min(raw, hi)), moved: true });
      return;
    }
    if (drag.kind === "layerKeyframe") {
      const scene = timeline.scenes[drag.sceneIndex];
      const layer = scene?.layers?.[drag.index];
      if (!layer) return;
      // Clamped like the reducer: between its neighbours, inside the layer's time.
      const { lo, hi } = keyframeRange(layer, scene.duration_ms, drag.keyframe);
      const raw = Math.round(msFromClientX(e.clientX) - starts[drag.sceneIndex]);
      setDrag({ ...drag, atMs: Math.max(lo, Math.min(raw, hi)), moved: true });
      return;
    }
    if (drag.kind === "voMove") {
      const dx = ((e.clientX - drag.startX) / pps) * 1000;
      const snapped = snapTo(drag.startMs + dx, snapPoints, pps);
      setGuide(snapped.guide);
      setDrag({ ...drag, atMs: Math.max(0, Math.round(snapped.ms)) });
      return;
    }
    if (drag.kind === "voTrim") {
      const dx = ((e.clientX - drag.startX) / pps) * 1000;
      // Dragging the left edge right trims more; dragging the right edge left trims more.
      const trim = Math.max(0, Math.round(drag.startTrim + (drag.edge === "start" ? dx : -dx)));
      setDrag({ ...drag, trim });
      return;
    }
    // The edge follows the pointer: the saved length becomes "pointer − scene start" (display
    // time). A scene that follows its speech or clip becomes fixed below it (shown on the block).
    const span = map.spans[drag.index];
    if (!span) return;
    const snapped = snapTo(msFromClientX(e.clientX), snapPoints, pps);
    setGuide(snapped.guide);
    setDrag({ ...drag, duration: draggedSavedMs(span, snapped.ms, MIN_DURATION_MS) });
  };

  const onPointerUp = () => {
    if (drag?.kind === "press" && drag.alone) onSceneClick?.(drag.index, { shift: false, toggle: false });
    // A click (not a drag): the preview goes to the scene, at the point clicked, unless the
    // playhead is in it already (sceneOps.ts clickSeekFrame).
    if (drag?.kind === "press") {
      const span = map.spans[drag.index];
      const to = span ? clickSeekFrame(span, frame, msToFrames(msFromClientX(drag.startX), fps)) : null;
      if (to !== null) onSeek(to);
    }
    if (drag?.kind === "reorder" && !gapIsNoop(drag.indices, drag.gap)) onReorder?.(drag.indices, drag.gap);
    if (drag?.kind === "resize") {
      const span = map.spans[drag.index];
      const patch = span ? dragPatch(span, drag.duration) : { duration_ms: drag.duration };
      if (drag.duration !== drag.startDuration || "duration_mode" in patch) {
        dispatch({ type: "patchScene", index: drag.index, patch });
      }
    }
    if (drag?.kind === "layerKeyframe" && drag.moved) {
      // One dispatch when the drag ends: a drag is one undo step.
      dispatch({ type: "moveLayerKeyframe", sceneIndex: drag.sceneIndex, index: drag.index, keyframe: drag.keyframe, atMs: drag.atMs });
    }
    if (drag?.kind === "voMove" && drag.atMs !== drag.startMs) {
      dispatch({ type: "moveVoiceover", index: drag.index, startMs: drag.atMs, lengths });
    }
    if (drag?.kind === "voTrim" && drag.trim !== drag.startTrim) {
      dispatch({ type: "trimVoiceover", index: drag.index, edge: drag.edge, trimMs: drag.trim, lengths });
    }
    if (drag?.kind === "keyframe" && drag.moved) {
      dispatch({ type: "moveKeyframe", sceneIndex: drag.sceneIndex, index: drag.index, atMs: drag.atMs });
    }
    if (drag?.kind === "trim") {
      onTrimPeek?.(null);
      // One step: the clip (and a lowered minimum), only when something changed.
      const before = timeline.scenes[drag.index]?.video;
      if (before && (JSON.stringify(before) !== JSON.stringify(drag.outcome.clip) || drag.outcome.patch.duration_ms !== undefined)) {
        dispatch({ type: "patchScene", index: drag.index, patch: drag.outcome.patch });
      }
    }
    if (drag?.kind === "cue") {
      const cue = timeline.subtitles[drag.index];
      if (cue && cueChanged(cue, drag.next)) {
        const subtitles = timeline.subtitles.map((c, k) => (k === drag.index ? drag.next : c));
        dispatch({ type: "commitTimeline", timeline: { ...timeline, subtitles }, selection: { kind: "subtitle", index: drag.index } });
      }
    }
    if (drag?.kind === "audio" && drag.offset !== drag.offset0) {
      const audio = timeline.scenes[drag.index]?.audio;
      if (audio) dispatch({ type: "patchScene", index: drag.index, patch: { audio: { ...audio, offset_ms: drag.offset } } });
    }
    setDrag(null);
    setGuide(null);
  };

  // The clip row (片段): the shown scene's clip laid on its file. The file's source runs along the
  // timeline at the clip's speed, so that its trim start sits at the scene's start: the used part
  // is bright between the IN and OUT handles, the rest of the file dimmed on both sides (how much
  // there is to trim into), what plays past the scene's end is struck out. During a gesture the
  // layout stays as it was when it began, so a handle stays under the pointer.
  const clipRow = () => {
    const hint = (text: string) => <span className="track-hint dim">{text}</span>;
    const i = anchorIndex;
    if (i === null) return hint(trimNote ?? "Select a scene with a video background, then drag its in / out points here (⌥-drag on the scene block = slip)");
    const scene = timeline.scenes[i];
    const sp = shown.spans[i];
    const sp0 = map.spans[i];
    if (!scene || !sp || !sp0) return null;
    if (!scene.video) return hint(trimNote ?? `“${scene.id}” has no video background`);
    const trimming = drag?.kind === "trim" && drag.index === i ? drag : null;
    const orig = trimming ? trimming.start.clip : scene.video;
    const fileMs = media?.fileMs(orig.src) ?? null;
    const start0 = trimming?.start ?? trimStartOf(scene, fileMs, sp0.frames, fps);
    if (!start0) return null;
    const { ts0, s0 } = trimAnchor(start0, fps);
    const now = trimming ? trimming.outcome : trimGesture(start0, "in", 0);
    if (!now) return hint(trimNote ?? `${refShortName(orig.src)}: the file length is not known yet, so trimming by dragging is unavailable`);
    const x = (src: number) => ((sp0.startMs + (src - ts0) / s0) / 1000) * pps;
    const inX = x(now.trimStart);
    const outX = x(now.trimEnd);
    const endX = (sp.endMs / 1000) * pps;
    const startX = (sp.startMs / 1000) * pps;
    const strip = media?.strip(orig.src) ?? null;
    const fileEnd = fileMs ?? now.trimEnd;
    const fileX0 = x(0);
    const fileX1 = x(fileEnd);
    const beyond = !start0.follow && outX > endX + 1;
    const readout = trimReadout(now, start0);
    const run = brokenRun(i) ?? runs.find((r) => r.indices.includes(i)) ?? null;
    const handle = (edge: "in" | "out") => (
      <div
        className={`clip-handle ${edge}${trimming?.edge === edge ? " active" : ""}`}
        // Inside the used part (an IN at the timeline's start would sit under the label column).
        style={{ left: edge === "in" ? inX : outX - 10 }}
        role="slider"
        aria-label={edge === "in" ? `In point ${(now.trimStart / 1000).toFixed(2)} s` : `Out point ${(now.trimEnd / 1000).toFixed(2)} s`}
        aria-valuenow={edge === "in" ? now.trimStart : now.trimEnd}
        data-clip-handle={edge}
        title={edge === "in" ? "Drag to change the in point (snaps to the playhead and whole frames)" : start0.follow ? "Drag to change the out point: the scene follows the footage, so its length changes with it" : "Drag to change the out point: the scene length stays the same; extra time freezes or loops, anything beyond the scene is not played"}
        onPointerDown={(e) => startTrim(e, i, edge)}
      />
    );
    return (
      <>
        <div className="clip-file" style={{ left: fileX0, width: Math.max(2, fileX1 - fileX0) }} data-clip-file aria-hidden>
          {strip && strip !== "pending" && fileMs != null && <FileTiles strip={strip} fileMs={fileMs} x={(ms) => x(ms) - fileX0} height={ROW_STRIP_H} />}
        </div>
        <div className="clip-dim" style={{ left: fileX0, width: Math.max(0, inX - fileX0) }} aria-hidden />
        <div className="clip-dim" style={{ left: outX, width: Math.max(0, fileX1 - outX) }} aria-hidden />
        {beyond && <div className="clip-beyond" style={{ left: endX, width: outX - endX }} title="Beyond the scene length: this part will not play" aria-hidden />}
        <div
          className={`clip-used${trimming ? " dragging" : ""}`}
          style={{ left: inX, width: Math.max(2, outX - inX) }}
          data-clip-used={`${now.trimStart}-${now.trimEnd}`}
          title="Drag to slip: the in and out points move together; the scene length stays the same"
          onPointerDown={(e) => {
            if (e.button !== 0) return;
            startTrim(e, i, "slip");
          }}
        />
        <div className="clip-scene-mark" style={{ left: startX }} aria-hidden />
        <div className="clip-scene-mark end" style={{ left: endX }} title="Scene end" aria-hidden />
        {handle("in")}
        {handle("out")}
        <span className={`clip-readout${trimming ? " live" : ""}`} style={{ left: Math.max(4, Math.min(inX, endX) + 8) }} data-clip-readout>
          {readout}
        </span>
        {run && run.broken.length > 0 && (
          <button className="btn ghost small clip-respread" style={{ left: Math.max(outX, endX, fileX1) + 8 }} onPointerDown={(e) => e.stopPropagation()} onClick={() => onSpread?.(run.indices, run.src)} data-clip-respread>
            ⟲ Re-spread
          </button>
        )}
      </>
    );
  };

  const ticks = rulerTicks(contentW, pps, view);
  // Scenes kept rendered wherever they are: the selection and whatever a gesture holds.
  const held = (i: number): boolean =>
    picked.includes(i) ||
    dropTarget === i ||
    (!!drag && (drag.kind === "resize" || drag.kind === "press" || drag.kind === "reorder" || drag.kind === "trim" || drag.kind === "audio") &&
      (drag.index === i || ("indices" in drag && drag.indices.includes(i))));
  const playheadPx = (frame / fps) * pps;
  // While a clip is dragged, the lane shows where it would land (the same rules as the commit).
  const shownTrack =
    drag?.kind === "voMove"
      ? vo.moveClip(timeline, drag.index, drag.atMs, lengths)
      : drag?.kind === "voTrim"
        ? vo.trimClip(timeline, drag.index, drag.edge, drag.trim, lengths)
        : timeline;

  return (
    <section className="timeline panel" aria-label="Timeline">
      <div className="timeline-head">
        <span className="section-label">Timeline</span>
        {onToStart && (
          <button
            className="btn ghost small"
            onClick={() => {
              onToStart();
              if (scrollRef.current) scrollRef.current.scrollLeft = 0;
            }}
            disabled={frame === 0}
            title="Move the playhead back to the start, 0:00 (Home)"
            aria-label="Back to the start"
            data-to-start
          >
            ⏮ Start
          </button>
        )}
        <span className="dim mono" data-timeline-total title={map.estimated ? "≈: includes estimated lengths (narration not yet synthesized, beats not yet detected, or analysis still updating); may change when rendered" : "Final video length"}>
          <span style={{ visibility: map.estimated ? "visible" : "hidden" }}>≈</span>{timecode(totalMs)} total
        </span>
        {Math.abs(map.savedTotalMs - map.totalMs) > ROUNDING_MS && <span className="dim mono" data-saved-total>(saved {timecode(map.savedTotalMs)})</span>}
        {map.beatsPending && <span className="warn" data-beats-pending title="Beats not detected yet: cuts are not snapped to the beat and may move when rendered">Beats pending</span>}
        <span className="spacer" />
        {onSplit && (
          <button className="btn ghost small" onClick={onSplit} title={forPlatform("Split the scene at the playhead (S or ⌘B)")} data-split>
            ✂ Split
          </button>
        )}
        {onSpread && spreadSrc && (
          <button
            className="btn ghost small"
            onClick={() => onSpread(picked, spreadSrc)}
            title={`Spread ${refShortName(spreadSrc)} across the ${picked.length} selected scenes: one long shot played continuously (each scene takes the next part, at its own length and speed)`}
            data-spread
          >
            ⇶ Spread across {picked.length} selected scenes
          </button>
        )}
        {onTalkEdit && anchorIndex !== null && timeline.scenes[anchorIndex]?.video?.src && (
          <button
            className="btn ghost small"
            onClick={() => onTalkEdit(anchorIndex, timeline.scenes[anchorIndex].video!.src)}
            title={`Talk edit: transcribe ${refShortName(timeline.scenes[anchorIndex].video!.src)}, then delete words to cut the video (remove pauses, filler words, repeated takes)`}
            data-talk-edit
          >
            ✎ Talk edit
          </button>
        )}
        {onAddScene && (
          <button className="btn ghost small" onClick={onAddScene} title="Add a scene after the selected scene (or the scene at the playhead)" data-add-scene>
            + Scene
          </button>
        )}
        <label className="zoom" title={forPlatform("Zoom: ⌘+ / ⌘−, ⇧Z to fit the window")}>
          <span className="dim">Zoom</span>
          <input type="range" min={PPS_MIN} max={PPS_MAX} step={1} value={pps} onChange={(e) => setPps(Number(e.target.value))} data-zoom />
        </label>
        <button className="btn ghost small" onClick={() => api?.current?.fit()} title={forPlatform("Zoom to fit the window (⇧Z)")} data-zoom-fit>
          Fit
        </button>
        {onHelp && (
          <button className="btn ghost small" onClick={onHelp} title="Keyboard shortcuts (?)" aria-label="Keyboard shortcuts" data-shortcuts-button>
            ?
          </button>
        )}
      </div>
      <div className="timeline-scroll" ref={scrollRef} onPointerMove={onPointerMove} onPointerUp={onPointerUp} onPointerCancel={onPointerUp}>
        <div className="timeline-canvas" style={{ width: contentW + labelW, ["--track-label-w" as string]: `${labelW}px` }}>
          <div className="ruler-row">
            <div className="track-label ruler-label" />
            <div className="ruler" ref={rulerRef} style={{ width: contentW }} onPointerDown={onRulerDown}>
              {ticks.map(({ s, labelled }) => (
                <div key={s} className={labelled ? "tick major" : "tick"} style={{ left: s * pps }}>
                  {labelled && <span className="tick-label mono">{timecode(s * 1000).slice(0, 5)}</span>}
                </div>
              ))}
              {beatMarks.filter((b) => inRange(view, (b.ms / 1000) * pps, (b.ms / 1000) * pps)).map((b) => (
                <div
                  key={b.ms}
                  className={b.bar ? "beat-mark bar" : "beat-mark"}
                  style={{ left: (b.ms / 1000) * pps }}
                  title={`beat ${timecode(b.ms)}`}
                  data-beat-mark
                />
              ))}
            </div>
          </div>

          <Track label="Scenes" height={TRACK_H + 6}>
            {timeline.scenes.map((scene, i) => {
              const sp = shown.spans[i];
              if (!sp) return null;
              const left = (sp.startMs / 1000) * pps;
              const len = sp.endMs - sp.startMs;
              const width = Math.max(4, (len / 1000) * pps - 2);
              if (!inRange(view, left, left + width) && !held(i)) return null;
              const active = picked.includes(i);
              const focus = active && picked.length > 1 && selection.kind === "scene" && selection.index === i;
              const moving = drag?.kind === "reorder" && drag.indices.includes(i);
              const resizing = drag?.kind === "resize" && drag.index === i;
              const label = spanLabel(sp);
              // Where the saved length ends, when the block is longer (narration, beat sync, template default).
              const savedEnd = resizing ? drag.duration : sp.baseMs;
              const marker = savedEnd < len - ROUNDING_MS ? (savedEnd / 1000) * pps : null;
              const clip = clipOf(i);
              const strip = clip && media ? media.strip(clip.src) : null;
              const broken = brokenRun(i);
              // A video dragged over a selected scene of a multi-selection spreads over the selection.
              const dropping = dropTarget !== null && (dropTarget === i || (picked.length > 1 && picked.includes(dropTarget) && picked.includes(i)));
              const classes = ["block", "scene", active && "active", focus && "focus", moving && "moving", sp.estimated && "estimated", sp.stale && !sp.held && "stale", label.differs && "differs", clip && strip && strip !== "pending" && "has-strip", dropping && "drop-target"].filter(Boolean).join(" ");
              return (
                <div
                  key={`${scene.id}-${i}`}
                  className={classes}
                  style={{ left, width }}
                  onDragOver={(e) => {
                    if (!onDropAsset || !e.dataTransfer.types.includes(ASSET_DRAG_TYPE)) return;
                    e.preventDefault();
                    e.dataTransfer.dropEffect = "copy";
                    if (dropTarget !== i) setDropTarget(i);
                  }}
                  onDragLeave={() => setDropTarget((t) => (t === i ? null : t))}
                  onDrop={(e) => {
                    setDropTarget(null);
                    const raw = e.dataTransfer.getData(ASSET_DRAG_TYPE);
                    if (!raw || !onDropAsset) return;
                    e.preventDefault();
                    e.stopPropagation();
                    try {
                      onDropAsset(i, JSON.parse(raw) as AssetDrag);
                    } catch {
                      /* not one of ours */
                    }
                  }}
                  onPointerDown={(e) => {
                    if (e.button !== 0) return;
                    // ⌥-drag on the picture: slip the clip (both points move, the scene stays).
                    if (e.altKey && scene.video) {
                      startTrim(e, i, "slip");
                      return;
                    }
                    const shift = e.shiftKey;
                    const toggle = e.metaKey || e.ctrlKey;
                    if (shift || toggle) {
                      (onSceneClick ?? ((k) => onSelect({ kind: "scene", index: k })))(i, { shift, toggle });
                      return;
                    }
                    // Pressing a selected scene keeps the set (it may be dragged); a click selects it alone.
                    const inSet = picked.includes(i);
                    if (!inSet) (onSceneClick ?? ((k) => onSelect({ kind: "scene", index: k })))(i, { shift: false, toggle: false });
                    e.currentTarget.setPointerCapture(e.pointerId);
                    setDrag({ kind: "press", index: i, indices: inSet ? picked : [i], startX: e.clientX, alone: inSet && picked.length > 1 });
                  }}
                  onDoubleClick={(e) => {
                    if (e.altKey || e.shiftKey || e.metaKey || e.ctrlKey || !onPlayFrom) return;
                    onPlayFrom(sp.startFrame);
                  }}
                  title={label.title}
                  data-selected={active ? "" : undefined}
                  data-scene-block={scene.id}
                  data-resolved-ms={len}
                  data-saved-ms={scene.duration_ms}
                >
                  {clip && (
                    <SceneStrip
                      clip={clip}
                      fileMs={media?.fileMs(clip.src) ?? null}
                      frames={sp.frames}
                      fps={fps}
                      pps={pps}
                      strip={strip}
                      height={STRIP_H}
                      wave={(clip.volume ?? 0) > 0 && media ? (() => { const w = media.wave(clip.src); return w === "pending" ? null : w; })() : null}
                    />
                  )}
                  {dropping && picked.length > 1 && picked.includes(i) && i === picked[0] && (
                    <span className="drop-note">Release to spread across {picked.length} selected scenes</span>
                  )}
                  {broken && (
                    <button
                      className="respread-badge"
                      data-respread={scene.id}
                      title={`This footage continues into the next scene, but the length of “${scene.id}” has changed, so the picture will jump or freeze at the cut. Click to re-spread ${refShortName(broken.src)} at the current lengths (${broken.indices.length} scenes)`}
                      onPointerDown={(e) => e.stopPropagation()}
                      onClick={(e) => {
                        e.stopPropagation();
                        onSpread?.(broken.indices, broken.src);
                      }}
                    >
                      ⟲ Re-spread
                    </button>
                  )}
                  <span className="block-title">{scene.id}</span>
                  <span className="block-sub mono">{label.short}</span>
                  {marker !== null && <div className="saved-end" style={{ left: marker }} data-saved-end aria-hidden />}
                  {sp.snap && (
                    <span className="snap-badge" data-snapped={sp.snap.deltaMs} aria-label={`Cut snapped to beat ${sp.snap.deltaMs} ms`}>
                      ♪
                    </span>
                  )}
                  {resizing && dragOutcome(map.spans[i] ?? sp, drag.duration).fixed && (
                    <span className="resize-note fixes" data-resize-note="fixed">
                      Fixed at {(drag.duration / 1000).toFixed(1)} s on release · {sp.driverKind === "clip" ? "footage plays" : "narration needs"} {(sp.floorMs / 1000).toFixed(1)} s, {sp.driverKind === "clip" ? "the rest will not play" : "the rest will be cut off"}
                    </span>
                  )}
                  {resizing && !dragOutcome(map.spans[i] ?? sp, drag.duration).fixed && sp.flexible && (
                    <span className="resize-note" data-resize-note="minimum">
                      Minimum {(drag.duration / 1000).toFixed(1)} s · still follows {sp.driverKind === "clip" ? "the footage" : "the narration"}
                    </span>
                  )}
                  <div
                    className="resize-handle"
                    title={
                      sp.flexible && sp.floorMs > 0
                        ? `Drag to change the minimum length (still follows ${sp.driverKind === "clip" ? "the footage" : "the narration"}); dragging below ${(sp.floorMs / 1000).toFixed(1)} s switches to a fixed length (${sp.driverKind === "clip" ? "the rest of the footage will not play" : "the narration will be cut off"})`
                        : "Drag to change the scene length"
                    }
                    onPointerDown={(e) => {
                      e.stopPropagation();
                      e.currentTarget.setPointerCapture(e.pointerId);
                      setDrag({ kind: "resize", index: i, startDuration: scene.duration_ms, duration: scene.duration_ms });
                    }}
                    aria-label={`Resize ${scene.id}`}
                  />
                </div>
              );
            })}
          </Track>

          <Track label="Clip" height={44} title="Select a scene with a video background: drag the ends to change the in / out points, drag the middle (or ⌥-drag on the scene block) to slip">
            {clipRow()}
          </Track>

          <Track label="Keyframes" height={30}>
            {timeline.scenes.map((scene, si) =>
              (scene.keyframes ?? []).map((k, ki) => {
                const dragging = drag?.kind === "keyframe" && drag.sceneIndex === si && drag.index === ki;
                const at = dragging ? drag.atMs : k.at_ms;
                const active = selection.kind === "keyframe" && selection.sceneIndex === si && selection.index === ki;
                const x = ((starts[si] + at) / 1000) * pps;
                if (!active && !dragging && !inRange(view, x, x)) return null;
                return (
                  <div
                    key={`kf-${si}-${ki}`}
                    role="button"
                    aria-label={`Keyframe ${ki + 1} of ${scene.id} at ${at} ms`}
                    className={active ? "kf-marker active" : "kf-marker"}
                    style={{ left: ((starts[si] + at) / 1000) * pps }}
                    title={`${scene.id} · ${at} ms`}
                    onPointerDown={(e) => {
                      e.stopPropagation();
                      e.currentTarget.setPointerCapture(e.pointerId);
                      onSelect({ kind: "keyframe", sceneIndex: si, index: ki });
                      setDrag({ kind: "keyframe", sceneIndex: si, index: ki, atMs: k.at_ms, moved: false });
                    }}
                    onKeyDown={(e) => {
                      if (e.key === "Delete" || e.key === "Backspace") {
                      // Handled here: the editor's Delete shortcut (scenes) leaves it alone.
                      e.preventDefault();
                      dispatch({ type: "deleteKeyframe", sceneIndex: si, index: ki });
                    }
                    }}
                    tabIndex={0}
                  />
                );
              }),
            )}
          </Track>

          <LayerTrack
            timeline={timeline}
            selection={selection}
            starts={starts}
            lengthOf={sceneLen}
            pps={pps}
            drag={drag}
            onSelect={onSelect}
            dispatch={dispatch}
            onStartDrag={setDrag}
          />

          <Track label="Subtitles" height={TRACK_H}>
            {timeline.subtitles.map((c0, i) => {
              const active = selection.kind === "subtitle" && selection.index === i;
              // While dragged: the cue as it will be written (a derived one is then the user's).
              const dragging = drag?.kind === "cue" && drag.index === i ? drag : null;
              const c = dragging ? dragging.next : c0;
              // Where the render shows it (beat sync moves cues with their scene).
              const at = cueSpan(map, c);
              if (!active && !dragging && !inRange(view, (at.start / 1000) * pps, (at.end / 1000) * pps)) return null;
              const begin = (op: CueOp) => (e: ReactPointerEvent<HTMLDivElement>) => {
                if (e.button !== 0) return;
                e.stopPropagation();
                e.currentTarget.setPointerCapture(e.pointerId);
                onSelect({ kind: "subtitle", index: i });
                setDrag({ kind: "cue", index: i, op, startX: e.clientX, next: c0 });
              };
              return (
                <div
                  key={i}
                  className={["block cue", c.auto ? "auto" : "", active ? "active" : "", dragging ? "dragging" : ""].filter(Boolean).join(" ")}
                  style={{ left: (at.start / 1000) * pps, width: Math.max(4, ((at.end - at.start) / 1000) * pps) }}
                  onPointerDown={begin("move")}
                  title={`${c.auto ? `Auto-generated (${c.auto.from === "clip" ? "video audio" : c.auto.from === "voiceover" ? "voice-over" : "narration"}): ${c.text}` : c.text} · Drag to move, drag the ends to change start / end${c.auto ? " (once moved, it becomes your subtitle and stops updating automatically)" : ""}`}
                  data-derived-cue={c.auto ? c.auto.from : undefined}
                  data-cue={i}
                  data-cue-ms={`${at.start}-${at.end}`}
                >
                  <div className="trim-handle left" aria-label={`Trim the start of subtitle ${i + 1}`} onPointerDown={begin("start")} />
                  <span className="block-title">{c.text}</span>
                  <div className="trim-handle right" aria-label={`Trim the end of subtitle ${i + 1}`} onPointerDown={begin("end")} />
                  {dragging && <span className="drag-readout mono">{(at.start / 1000).toFixed(2)}–{(at.end / 1000).toFixed(2)} s</span>}
                </div>
              );
            })}
          </Track>

          <Track label="Music" height={TRACK_H}>
            {timeline.music && (
              <div
                className={selection.kind === "music" ? "block music active" : "block music"}
                style={{ left: 0, width: Math.max(4, (totalMs / 1000) * pps - 2) }}
                onPointerDown={() => onSelect({ kind: "music" })}
                title={timeline.music.source ? refTitle(timeline.music.source) : `music by mood: ${timeline.music.pick?.mood ?? ""}`}
              >
                <span className="block-title">♪ {(timeline.music.source && refName(timeline.music.source)) || (timeline.music.pick ? `mood: ${timeline.music.pick.mood}` : "music")}</span>
              </div>
            )}
          </Track>

          <Track label="Voice-over" height={TRACK_H} title="Voice-over track: recorded speech on the video's clock, not cut at scene ends">
            <div
              className="vo-drop"
              data-voiceover-lane
              onDragOver={(e) => {
                if (!onDropVoiceover || !e.dataTransfer.types.includes(ASSET_DRAG_TYPE)) return;
                e.preventDefault();
                e.stopPropagation();
                e.dataTransfer.dropEffect = "copy";
              }}
              onDrop={(e) => {
                const raw = e.dataTransfer.getData(ASSET_DRAG_TYPE);
                if (!raw || !onDropVoiceover) return;
                e.preventDefault();
                e.stopPropagation();
                try {
                  const asset = JSON.parse(raw) as { path: string; kind: string; id?: string | null };
                  if (asset.kind === "audio") onDropVoiceover(assetRefOf(asset), Math.round(msFromClientX(e.clientX)));
                } catch {
                  /* not one of ours */
                }
              }}
            />
            {vo.clipsOf(shownTrack).map((clip, i) => {
              const active = selection.kind === "voiceover" && selection.index === i;
              const played = vo.playedMs(clip, lengths);
              const voHeld = active || ((drag?.kind === "voMove" || drag?.kind === "voTrim") && drag.index === i);
              if (!voHeld && !inRange(view, (clip.start_ms / 1000) * pps, ((clip.start_ms + played) / 1000) * pps)) return null;
              const known = lengths[clip.source] !== undefined;
              return (
                <div
                  key={`vo-${clip.id}`}
                  role="button"
                  tabIndex={0}
                  data-voiceover-clip={clip.id}
                  className={`block voiceover${active ? " active" : ""}${known ? "" : " unknown"}`}
                  style={{ left: (clip.start_ms / 1000) * pps, width: Math.max(6, (played / 1000) * pps - 2) }}
                  title={`${clip.id} · ${refTitle(clip.source)} · ${(clip.start_ms / 1000).toFixed(2)} s, ${(played / 1000).toFixed(2)} s`}
                  onPointerDown={(e) => {
                    e.stopPropagation();
                    e.currentTarget.setPointerCapture(e.pointerId);
                    onSelect({ kind: "voiceover", index: i });
                    setDrag({ kind: "voMove", index: i, startX: e.clientX, startMs: clip.start_ms, atMs: clip.start_ms });
                  }}
                  onKeyDown={(e) => {
                    if (e.key === "Delete" || e.key === "Backspace") {
                      // Handled here: the editor's Delete shortcut (scenes) leaves it alone.
                      e.preventDefault();
                      dispatch({ type: "deleteVoiceover", index: i });
                    }
                  }}
                >
                  <div
                    className="trim-handle left"
                    aria-label={`Trim the start of ${clip.id}`}
                    onPointerDown={(e) => {
                      e.stopPropagation();
                      e.currentTarget.setPointerCapture(e.pointerId);
                      onSelect({ kind: "voiceover", index: i });
                      const t0 = clip.trim_start_ms ?? 0;
                      setDrag({ kind: "voTrim", index: i, edge: "start", startX: e.clientX, startTrim: t0, trim: t0 });
                    }}
                  />
                  {(() => {
                    const w = media?.wave(clip.source);
                    if (!w || w === "pending") return null;
                    const from = clip.trim_start_ms ?? 0;
                    return <FileWave wave={w} fromMs={from} toMs={from + played} widthPx={(played / 1000) * pps} gain={clip.gain ?? 1} data="voiceover" />;
                  })()}
                  <span className="block-title">
                    🎙 {refShortName(clip.source)} · {(played / 1000).toFixed(2)} s{clip.gain !== undefined && clip.gain !== 1 ? ` · ×${clip.gain}` : ""}
                  </span>
                  <div
                    className="trim-handle right"
                    aria-label={`Trim the end of ${clip.id}`}
                    onPointerDown={(e) => {
                      e.stopPropagation();
                      e.currentTarget.setPointerCapture(e.pointerId);
                      onSelect({ kind: "voiceover", index: i });
                      const t0 = clip.trim_end_ms ?? 0;
                      setDrag({ kind: "voTrim", index: i, edge: "end", startX: e.clientX, startTrim: t0, trim: t0 });
                    }}
                  />
                </div>
              );
            })}
          </Track>

          <Track label="Scene audio" height={TRACK_H} title="Audio that follows its scene and stops at the scene's end">
            {timeline.scenes.map((scene, i) => {
              if (!scene.audio) return null;
              const dragging = drag?.kind === "audio" && drag.index === i ? drag : null;
              const offset = dragging ? dragging.offset : scene.audio.offset_ms;
              const len = Math.max(0, sceneLen(i) - offset);
              const x0 = ((starts[i] + offset) / 1000) * pps;
              if (!dragging && !held(i) && !inRange(view, x0, x0 + (len / 1000) * pps)) return null;
              const w = scene.audio.source ? media?.wave(scene.audio.source) : null;
              return (
                <div
                  key={`audio-${i}`}
                  className={`block audio${dragging ? " dragging" : ""}`}
                  style={{ left: ((starts[i] + offset) / 1000) * pps, width: Math.max(4, (len / 1000) * pps - 2) }}
                  onPointerDown={(e) => {
                    if (e.button !== 0) return;
                    e.currentTarget.setPointerCapture(e.pointerId);
                    onSelect({ kind: "scene", index: i });
                    setDrag({ kind: "audio", index: i, startX: e.clientX, offset0: scene.audio!.offset_ms, offset: scene.audio!.offset_ms });
                  }}
                  title={`${refTitle(scene.audio.source)} · Offset ${(offset / 1000).toFixed(2)} s · Drag to change the offset (within the scene)`}
                  data-scene-audio={scene.id}
                  data-offset-ms={offset}
                >
                  {w && w !== "pending" && <FileWave wave={w} fromMs={0} toMs={len} widthPx={(len / 1000) * pps} data="scene-audio" />}
                  <span className="block-title">{(scene.audio.source && refName(scene.audio.source)) || "audio"}</span>
                  {dragging && <span className="drag-readout mono">Offset {(offset / 1000).toFixed(2)} s</span>}
                </div>
              );
            })}
          </Track>

          {drag?.kind === "reorder" && !gapIsNoop(drag.indices, drag.gap) && (
            <div
              className="insert-mark"
              style={{ left: labelW + ((drag.gap < map.spans.length ? map.spans[drag.gap].startMs : map.totalMs) / 1000) * pps }}
              data-insert-gap={drag.gap}
              aria-hidden
            />
          )}
          <div className="playhead" style={{ left: labelW + playheadPx }} aria-hidden>
            <span className="playhead-cap" />
            {/* The cap can be grabbed itself (at 0 half of it lies outside the ruler). */}
            <span
              className="playhead-grab"
              data-playhead-grab
              onPointerDown={(e) => {
                e.stopPropagation();
                e.currentTarget.setPointerCapture(e.pointerId);
                setDrag({ kind: "scrub" });
              }}
            />
          </div>
          {guide !== null && <div className="snap-guide" style={{ left: labelW + (guide / 1000) * pps }} aria-hidden />}
        </div>
      </div>
      {/* Outside the scroll area: the label column is sticky, so the line stays put. */}
        <ResizeHandle
        className="label-handle"
        style={{ left: labelW - 1 }}
        axis="x"
        sign={1}
        value={labelW}
        min={LABEL_MIN}
        max={LABEL_MAX}
        label="Resize track labels"
        onDragStart={() => (labelStart.current = labelW)}
        onDrag={(d) => setLabel(clamp(Math.round(labelStart.current + d), LABEL_MIN, LABEL_MAX))}
        onDragEnd={() => {
          if (labelLiveRef.current !== null) keepLabel(labelLiveRef.current);
          setLabel(null);
        }}
        onKey={(r) => {
          if (r.kind === "delta") keepLabel(labelW + r.delta);
          else if (r.kind === "min") keepLabel(LABEL_MIN);
          else if (r.kind === "max") keepLabel(LABEL_MAX);
        }}
        onReset={() => {
          setLabel(null);
          saveLabel(restore(LABEL_W));
        }}
      />
    </section>
  );
};

// The selected layer's time in its scene, with its keyframes as draggable markers.
const LayerTrack = ({
  timeline, selection, starts, lengthOf, pps, drag, onSelect, dispatch, onStartDrag,
}: {
  timeline: VideoTimeline; selection: Selection; starts: number[]; lengthOf: (sceneIndex: number) => number; pps: number; drag: Drag | null;
  onSelect: (s: Selection) => void; dispatch: Dispatch<Action>; onStartDrag: (d: Drag) => void;
}) => {
  const sel = selection.kind === "layer" ? selection : null;
  const scene = sel ? timeline.scenes[sel.sceneIndex] : undefined;
  const layer = sel ? scene?.layers?.[sel.index] : undefined;
  if (!sel || !scene || !layer) {
    return (
      <Track label="Layer" height={30}>
        <span className="track-hint dim">Select a layer to see its keyframes</span>
      </Track>
    );
  }
  const { sceneIndex, index } = sel;
  // The layer as it plays: over the scene's resolved length.
  const span = layerSpan(layer, lengthOf(sceneIndex));
  const base = starts[sceneIndex];
  return (
    <Track label={layer.id.length > 12 ? `${layer.id.slice(0, 11)}…` : layer.id} height={30} title={`Layer “${layer.id}” in ${scene.id}`}>
      <div
        className="layer-span"
        style={{ left: ((base + span.start) / 1000) * pps, width: Math.max(2, ((span.end - span.start) / 1000) * pps) }}
        data-layer-span={layer.id}
        onPointerDown={() => onSelect({ kind: "layer", sceneIndex, index })}
      />
      {(layer.keyframes ?? []).map((k, ki) => {
        const dragging = drag?.kind === "layerKeyframe" && drag.sceneIndex === sceneIndex && drag.index === index && drag.keyframe === ki;
        const at = dragging ? drag.atMs : k.at_ms;
        const active = sel.keyframe === ki;
        return (
          <div
            key={`lkf-${ki}`}
            role="button"
            aria-label={`Keyframe ${ki + 1} of layer ${layer.id} at ${at} ms`}
            className={active ? "kf-marker layer active" : "kf-marker layer"}
            data-layer-kf-marker={ki}
            style={{ left: ((base + at) / 1000) * pps }}
            title={`${layer.id} · ${at} ms`}
            onPointerDown={(e) => {
              e.stopPropagation();
              e.currentTarget.setPointerCapture(e.pointerId);
              onSelect({ kind: "layer", sceneIndex, index, keyframe: ki });
              onStartDrag({ kind: "layerKeyframe", sceneIndex, index, keyframe: ki, atMs: k.at_ms, moved: false });
            }}
            onKeyDown={(e) => {
              if (e.key === "Delete" || e.key === "Backspace") {
                      // Handled here: the editor's Delete shortcut (scenes) leaves it alone.
                      e.preventDefault();
                      dispatch({ type: "deleteLayerKeyframe", sceneIndex, index, keyframe: ki });
                    }
            }}
            tabIndex={0}
          />
        );
      })}
    </Track>
  );
};

const Track = ({ label, height, title, children }: { label: string; height: number; title?: string; children: React.ReactNode }) => (
  <div className="track-row" style={{ height }}>
    <div className="track-label" title={title ?? label}>{label}</div>
    <div className="track-content">{children}</div>
  </div>
);
