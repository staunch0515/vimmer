import { useEffect, useMemo, useRef, useState, type Dispatch, type MutableRefObject, type PointerEvent as ReactPointerEvent } from "react";
import type { VideoTimeline } from "../../../src/types/timeline";
import { msToFrames } from "../../../src/layout";
import { timecode, type Selection } from "../model";
import type { Action } from "../state";
import type { BeatMark } from "../beats";
import { keyframeRange, layerSpan } from "../layerKeyframes";
import { ResizeHandle, usePersistedSize } from "./layout/Split";
import { clamp, restore } from "./layout/layout";
import * as vo from "../voiceover";
import { ASSET_DRAG_TYPE, assetRefOf } from "../studio/AssetPanel";
import { refName, refShortName, refTitle, useProjectFiles } from "../studio/session";
import { gapAt, gapIsNoop, selectedScenes } from "../sceneOps";
import { ROUNDING_MS, cueSpan, dragOutcome, dragPatch, draggedSavedMs, snapPoints as mapSnapPoints, spanLabel, withDraggedLength, type TimeMap } from "../timeMap";

// The track-label column: resizable, remembered like the studio's dividers.
const LABEL_W = 116;
const LABEL_MIN = 64;
const LABEL_MAX = 280;
const SNAP_PX = 8;
const TRACK_H = 46;
const MIN_DURATION_MS = 100;
// Zoom (pixels per second): the slider's range, and the step of ⌘+ / ⌘−.
const PPS_MIN = 4;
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
  | { kind: "reorder"; index: number; indices: number[]; gap: number; clientX: number };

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
  timeline, map, selection, frame, onSeek, onSelect, dispatch, beatMarks = [], lengths = NO_LENGTHS, onDropVoiceover,
  onSceneClick, onReorder, onSplit, onAddScene, onHelp, api,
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

  // While a scene's edge is dragged, the blocks after it move (the drop re-resolves).
  const shown = drag?.kind === "resize" ? withDraggedLength(map, drag.index, drag.duration) : map;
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

  const onPointerMove = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (!drag) return;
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
    setDrag(null);
    setGuide(null);
  };

  const ticks = Array.from({ length: Math.ceil(contentW / pps) + 1 }, (_, s) => s);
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
        <span className="dim mono" data-timeline-total title={map.estimated ? "≈：含估算的长度（未合成的旁白、待检测的节拍或正在更新的解析），渲染时可能变" : "成片时长"}>
          {map.estimated ? "≈" : ""}{timecode(totalMs)} total
        </span>
        {Math.abs(map.savedTotalMs - map.totalMs) > ROUNDING_MS && <span className="dim mono" data-saved-total>（已保存 {timecode(map.savedTotalMs)}）</span>}
        {map.beatsPending && <span className="warn" data-beats-pending title="节拍还没检测：切点还没踩拍，渲染时可能会移动">节拍待检测</span>}
        <span className="spacer" />
        {onSplit && (
          <button className="btn ghost small" onClick={onSplit} title="在播放头处分割场景（S 或 ⌘B）" data-split>
            ✂ 分割
          </button>
        )}
        {onAddScene && (
          <button className="btn ghost small" onClick={onAddScene} title="在选中的场景（或播放头所在场景）之后加一个场景" data-add-scene>
            + 场景
          </button>
        )}
        <label className="zoom" title="缩放：⌘+ / ⌘−，⇧Z 适应窗口">
          <span className="dim">Zoom</span>
          <input type="range" min={PPS_MIN} max={PPS_MAX} step={1} value={pps} onChange={(e) => setPps(Number(e.target.value))} data-zoom />
        </label>
        <button className="btn ghost small" onClick={() => api?.current?.fit()} title="缩放到适应窗口（⇧Z）" data-zoom-fit>
          适应
        </button>
        {onHelp && (
          <button className="btn ghost small" onClick={onHelp} title="快捷键（?）" aria-label="快捷键" data-shortcuts-button>
            ?
          </button>
        )}
      </div>
      <div className="timeline-scroll" ref={scrollRef} onPointerMove={onPointerMove} onPointerUp={onPointerUp} onPointerCancel={onPointerUp}>
        <div className="timeline-canvas" style={{ width: contentW + labelW, ["--track-label-w" as string]: `${labelW}px` }}>
          <div className="ruler-row">
            <div className="track-label ruler-label" />
            <div className="ruler" ref={rulerRef} style={{ width: contentW }} onPointerDown={onRulerDown}>
              {ticks.map((s) => (
                <div key={s} className={s % 5 === 0 ? "tick major" : "tick"} style={{ left: s * pps }}>
                  {s % 5 === 0 && <span className="tick-label mono">{timecode(s * 1000).slice(0, 5)}</span>}
                </div>
              ))}
              {beatMarks.map((b) => (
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
              const active = picked.includes(i);
              const focus = active && picked.length > 1 && selection.kind === "scene" && selection.index === i;
              const moving = drag?.kind === "reorder" && drag.indices.includes(i);
              const resizing = drag?.kind === "resize" && drag.index === i;
              const label = spanLabel(sp);
              // Where the saved length ends, when the block is longer (narration, beat sync, template default).
              const savedEnd = resizing ? drag.duration : sp.baseMs;
              const marker = savedEnd < len - ROUNDING_MS ? (savedEnd / 1000) * pps : null;
              const classes = ["block", "scene", active && "active", focus && "focus", moving && "moving", sp.estimated && "estimated", sp.stale && "stale", label.differs && "differs"].filter(Boolean).join(" ");
              return (
                <div
                  key={`${scene.id}-${i}`}
                  className={classes}
                  style={{ left, width }}
                  onPointerDown={(e) => {
                    if (e.button !== 0) return;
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
                  title={label.title}
                  data-selected={active ? "" : undefined}
                  data-scene-block={scene.id}
                  data-resolved-ms={len}
                  data-saved-ms={scene.duration_ms}
                >
                  <span className="block-title">{scene.id}</span>
                  <span className="block-sub mono">{label.short}</span>
                  {marker !== null && <div className="saved-end" style={{ left: marker }} data-saved-end aria-hidden />}
                  {sp.snap && (
                    <span className="snap-badge" data-snapped={sp.snap.deltaMs} aria-label={`切点踩拍 ${sp.snap.deltaMs} ms`}>
                      ♪
                    </span>
                  )}
                  {resizing && dragOutcome(map.spans[i] ?? sp, drag.duration).fixed && (
                    <span className="resize-note fixes" data-resize-note="fixed">
                      松开后改为固定 {(drag.duration / 1000).toFixed(1)} 秒 · {sp.driverKind === "clip" ? "素材播放" : "旁白需"} {(sp.floorMs / 1000).toFixed(1)} 秒，{sp.driverKind === "clip" ? "之后不再播放" : "会被切掉"}
                    </span>
                  )}
                  {resizing && !dragOutcome(map.spans[i] ?? sp, drag.duration).fixed && sp.flexible && (
                    <span className="resize-note" data-resize-note="minimum">
                      最短 {(drag.duration / 1000).toFixed(1)} 秒 · 仍{sp.driverKind === "clip" ? "随素材" : "随旁白"}
                    </span>
                  )}
                  <div
                    className="resize-handle"
                    title={
                      sp.flexible && sp.floorMs > 0
                        ? `拖动改最短时长（仍${sp.driverKind === "clip" ? "随素材" : "随旁白"}）；拖到 ${(sp.floorMs / 1000).toFixed(1)} 秒以下会改成固定时长（${sp.driverKind === "clip" ? "素材之后不再播放" : "旁白被切掉"}）`
                        : "拖动改场景时长"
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

          <Track label="Keyframes" height={30}>
            {timeline.scenes.map((scene, si) =>
              (scene.keyframes ?? []).map((k, ki) => {
                const dragging = drag?.kind === "keyframe" && drag.sceneIndex === si && drag.index === ki;
                const at = dragging ? drag.atMs : k.at_ms;
                const active = selection.kind === "keyframe" && selection.sceneIndex === si && selection.index === ki;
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
            {timeline.subtitles.map((c, i) => {
              const active = selection.kind === "subtitle" && selection.index === i;
              // Where the render shows it (beat sync moves cues with their scene).
              const at = cueSpan(map, c);
              return (
                <div
                  key={i}
                  className={["block cue", c.auto ? "auto" : "", active ? "active" : ""].filter(Boolean).join(" ")}
                  style={{ left: (at.start / 1000) * pps, width: Math.max(4, ((at.end - at.start) / 1000) * pps) }}
                  onPointerDown={() => onSelect({ kind: "subtitle", index: i })}
                  title={c.auto ? `自动生成（${c.auto.from === "clip" ? "视频原声" : c.auto.from === "voiceover" ? "旁白音轨" : "旁白"}）：${c.text}` : c.text}
                  data-derived-cue={c.auto ? c.auto.from : undefined}
                >
                  <span className="block-title">{c.text}</span>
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

          <Track label="旁白 Voice-over" height={TRACK_H} title="旁白音轨: recorded speech on the video's clock, not cut at scene ends">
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

          <Track label="本幕音频 Scene audio" height={TRACK_H} title="Audio that follows its scene and stops at the scene's end">
            {timeline.scenes.map((scene, i) =>
              scene.audio ? (
                <div
                  key={`audio-${i}`}
                  className="block audio"
                  style={{
                    left: ((starts[i] + scene.audio.offset_ms) / 1000) * pps,
                    width: Math.max(4, ((sceneLen(i) - scene.audio.offset_ms) / 1000) * pps - 2),
                  }}
                  onPointerDown={() => onSelect({ kind: "scene", index: i })}
                  title={refTitle(scene.audio.source)}
                >
                  <span className="block-title">{(scene.audio.source && refName(scene.audio.source)) || "audio"}</span>
                </div>
              ) : null,
            )}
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
