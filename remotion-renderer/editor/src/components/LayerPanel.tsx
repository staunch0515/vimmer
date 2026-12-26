import type { Dispatch } from "react";
import { useEffect, useRef, useState } from "react";
import animations from "../../../src/animations/catalog.json";
import type { AnimationLayer, BarChartLayer, ChartBar, CounterLayer, Easing, Keyframe, ProgressRingLayer, Layer, LayerAnimation, LayerAnimationKind, LowerThirdLayer, Scene, Brand, VideoTimeline } from "../../../src/types/timeline";
import { copyProblem } from "../layerCopy";
import { LayerOrigin, originTag } from "./ComponentControls";
import { ANIMATION_KINDS, LAYER_KINDS, MAX_LAYERS } from "../layers";
import { LIST_TOOLS_FROM, kindLabel, kindsIn, layerPreview, layerRows, layerTime } from "../layerList";
import { sampleKeyframes } from "../../../src/motion/keyframes";
import { MAX_LAYER_KEYFRAMES, fieldError, layerSpan, timeError, type PoseField } from "../layerKeyframes";
import { EASINGS } from "../model";
import type { Action } from "../state";
import { Field, MediaInput, NumField } from "./fields";
import { ClipFields } from "./ClipFields";
import { canChooseMedia, chooseAndImport } from "../media";
import { TextStyleFields } from "./TextStyleFields";

type Props = {
  // The whole video: where each layer comes from (shared, the master) and copying into other scenes.
  timeline?: VideoTimeline;
  scene: Scene;
  sceneIndex: number;
  selectedIndex: number;
  dispatch: Dispatch<Action>;
  // The selected keyframe of the selected layer (index in its keyframes), if any.
  selectedKeyframe?: number;
  // Playhead and scene start, in timeline ms, for "keyframe at playhead".
  playheadMs: number;
  sceneStartMs: number;
  // Moves the playhead to a timeline time in ms.
  onSeekMs?: (ms: number) => void;
  // For the text style's "follows the brand" hints.
  brand?: Brand | null;
  // Opens the scene's own text for editing (the Scene tab's 文字 section).
  onEditSceneText?: () => void;
};

const label = (s: string) => s.replace(/_/g, " ");

/**
 * The scene's layers (the scene inspector's Layers tab): an add menu, the list in stacking order
 * (top first, the scene text between the layers above and below it) with a search and a kind
 * filter once it is long, and the selected layer's editor under it. Rows say what each layer
 * shows and when (layerList.ts).
 */
export const LayerPanel = ({ timeline, scene, sceneIndex, selectedIndex, dispatch, selectedKeyframe, playheadMs, sceneStartMs, onSeekMs, brand, onEditSceneText }: Props) => {
  const layers = scene.layers ?? [];
  const layer: Layer | undefined = layers[selectedIndex];
  const select = (index: number) => dispatch({ type: "select", selection: { kind: "layer", sceneIndex, index } });
  const [query, setQuery] = useState("");
  const [kind, setKind] = useState<Layer["kind"] | "">("");
  const tools = layers.length >= LIST_TOOLS_FROM;
  // A filter that hides everything after the layers changed (another scene) is dropped.
  const present = kindsIn(layers, LAYER_KINDS);
  useEffect(() => {
    if (kind && !present.includes(kind)) setKind("");
  }, [kind, present]);
  const rows = layerRows(layers, tools ? query : "", tools ? kind : "", scene.text);
  const listRef = useRef<HTMLUListElement>(null);
  // The selected layer's row stays in view (it may have been picked on the canvas or the timeline).
  useEffect(() => {
    listRef.current?.querySelector<HTMLElement>(".layer-row.active")?.scrollIntoView({ block: "nearest" });
  }, [selectedIndex, sceneIndex]);
  // A video layer starts with the file the user picks (nothing is added when the dialog is
  // cancelled); without a file dialog (browser editor) it starts with the sample clip.
  const [choosing, setChoosing] = useState(false);
  const [addError, setAddError] = useState<string | null>(null);
  const add = async (kind: Layer["kind"]) => {
    setAddError(null);
    if (kind !== "video" || !canChooseMedia()) return dispatch({ type: "addLayer", sceneIndex, kind });
    setChoosing(true);
    try {
      const src = await chooseAndImport("video");
      if (src) dispatch({ type: "addLayer", sceneIndex, kind, src });
    } catch (e) {
      setAddError(String(e));
    } finally {
      setChoosing(false);
    }
  };
  const full = layers.length >= MAX_LAYERS;
  return (
    <div className="layer-panel" data-layer-panel>
      <div className="layer-tools">
        <select
          className="layer-add"
          value=""
          disabled={choosing || full}
          title={full ? `A scene holds at most ${MAX_LAYERS} layers` : "Add a layer above the others"}
          onChange={(e) => e.target.value && void add(e.target.value as Layer["kind"])}
          data-layer-add
        >
          <option value="">{choosing ? "Choosing a video…" : "+ Add layer…"}</option>
          {LAYER_KINDS.map((k) => (
            <option key={k} value={k}>
              {kindLabel(k)}
            </option>
          ))}
        </select>
        {tools && (
          <>
            <input
              type="search"
              className="layer-search"
              placeholder="Find a layer"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              onKeyDown={(e) => e.stopPropagation()}
              aria-label="Find a layer by name, kind or content"
              data-layer-search
            />
            <select className="layer-kind-filter" value={kind} onChange={(e) => setKind(e.target.value as Layer["kind"] | "")} aria-label="Show one kind of layer" data-layer-filter>
              <option value="">All kinds</option>
              {present.map((k) => (
                <option key={k} value={k}>
                  {kindLabel(k)}
                </option>
              ))}
            </select>
          </>
        )}
      </div>
      {addError && <span className="field-error">{addError}</span>}
      {layers.length === 0 && <p className="dim layer-empty">No layers yet. Text, shapes, pictures, counters and charts drawn over the scene go here.</p>}
      {layers.length > 0 && rows.length === 0 && <p className="dim layer-empty">No layer matches.</p>}
      {rows.length > 0 && (
        <ul ref={listRef} className={`layer-list${layer ? " with-editor" : ""}`} aria-label="Layers, top first">
          {rows.map((r) => {
            if (r.kind === "sceneText")
              return (
                <li key="scene-text">
                  <button
                    className="layer-row scene-text-row"
                    onClick={onEditSceneText}
                    disabled={!onEditSceneText}
                    title="The scene's own text (the Text section of the Scene tab) is drawn here: layers above this row cover it, layers below are behind it. Click to edit it."
                    data-scene-text-row
                  >
                    <span className="layer-badge k-scene-text">Scene text</span>
                    <span className="layer-name">
                      <span className="layer-id">{r.text}</span>
                      <span className="layer-preview dim">Layers above cover it · layers below are behind it</span>
                    </span>
                    <span className="layer-when mono dim">Edit ›</span>
                  </button>
                </li>
              );
            const l = layers[r.index];
            const preview = layerPreview(l);
            const tag = timeline ? originTag(timeline, sceneIndex, r.index) : null;
            return (
              <li key={`${l.id}-${r.index}`}>
                <button className={r.index === selectedIndex ? "layer-row active" : "layer-row"} onClick={() => select(r.index)} data-layer-row={l.id} title={`${l.id} · z ${l.z ?? 0}`}>
                  <span className={`layer-badge k-${l.kind}`}>{kindLabel(l.kind)}</span>
                  <span className="layer-name">
                    <span className="layer-id">{l.id}</span>
                    {preview && <span className="layer-preview dim">{preview}</span>}
                  </span>
                  <span className="layer-when mono dim">
                    {tag && (
                      <span className={`comp-tag ${tag.cls}`} title={tag.title} data-layer-origin={tag.cls}>
                        {tag.label}
                      </span>
                    )}
                    {layerTime(l, scene.duration_ms)}
                  </span>
                </button>
              </li>
            );
          })}
        </ul>
      )}
      {layer && timeline && <LayerOrigin key={`origin-${sceneIndex}-${selectedIndex}`} timeline={timeline} sceneIndex={sceneIndex} index={selectedIndex} layer={layer} dispatch={dispatch} />}
      {layer && timeline && timeline.scenes.length > 1 && originTag(timeline, sceneIndex, selectedIndex) === null && (
        <CopyToScenes key={`copy-${sceneIndex}-${selectedIndex}`} timeline={timeline} sceneIndex={sceneIndex} index={selectedIndex} layer={layer} dispatch={dispatch} />
      )}
      {layer && (
        <LayerEditor key={`${sceneIndex}-${selectedIndex}`} layer={layer} scene={scene} sceneIndex={sceneIndex} index={selectedIndex} dispatch={dispatch} brand={brand}>
          <LayerKeyframes
            layer={layer}
            scene={scene}
            sceneIndex={sceneIndex}
            index={selectedIndex}
            selected={selectedKeyframe}
            playheadMs={playheadMs}
            sceneStartMs={sceneStartMs}
            onSeekMs={onSeekMs}
            dispatch={dispatch}
          />
        </LayerEditor>
      )}
    </div>
  );
};

/**
 * "Copy to other scenes…": the selected layer copied, under the same name, into the scenes ticked
 * (one undo step; layerCopy.ts copyLayerTo). A scene that already has a layer of that name, or is
 * full, says why it cannot take it. The copies are independent; "Make shared…" keeps one layer.
 */
const CopyToScenes = ({ timeline, sceneIndex, index, layer, dispatch }: { timeline: VideoTimeline; sceneIndex: number; index: number; layer: Layer; dispatch: Dispatch<Action> }) => {
  const [open, setOpen] = useState(false);
  const [picked, setPicked] = useState<number[]>([]);
  const [done, setDone] = useState<string | null>(null);
  const rows = timeline.scenes.map((s, si) => ({ si, id: s.id, why: si === sceneIndex ? null : copyProblem(timeline, sceneIndex, index, si) })).filter((r) => r.si !== sceneIndex);
  const free = rows.filter((r) => !r.why).map((r) => r.si);
  if (!open) {
    return (
      <div className="layer-copy-row">
        <button className="btn small" onClick={() => (setOpen(true), setDone(null))} disabled={free.length === 0} title={free.length ? `Copy “${layer.id}” into other scenes` : `Every other scene already has a layer named “${layer.id}” or is full`} data-layer-copy-open>
          Copy to other scenes…
        </button>
        {done && <span className="dim" data-layer-copy-done>{done}</span>}
      </div>
    );
  }
  const toggle = (si: number, on: boolean) => setPicked((p) => (on ? [...p, si] : p.filter((x) => x !== si)));
  const copy = () => {
    if (picked.length === 0) return;
    dispatch({ type: "copyLayerTo", sceneIndex, index, targets: picked });
    const names = picked.map((si) => timeline.scenes[si].id);
    setDone(`Copied into ${names.join(", ")}.`);
    setPicked([]);
    setOpen(false);
  };
  return (
    <div className="layer-copy" data-layer-copy>
      <div className="layer-copy-head">
        <span>Copy “{layer.id}” into:</span>
        <button className="btn ghost small" onClick={() => setPicked(picked.length === free.length ? [] : free)} disabled={free.length === 0}>
          {picked.length === free.length && free.length > 0 ? "None" : "All"}
        </button>
      </div>
      <div className="layer-copy-list">
        {rows.map((r) => (
          <label key={r.si} className={`check${r.why ? " dim" : ""}`} title={r.why ?? undefined}>
            <input type="checkbox" disabled={!!r.why} checked={picked.includes(r.si)} onChange={(e) => toggle(r.si, e.target.checked)} data-layer-copy-scene={r.id} />
            {r.id}
            {r.why && <span className="dim"> · {r.why}</span>}
          </label>
        ))}
      </div>
      <div className="layer-copy-foot">
        <button className="btn ghost small" onClick={() => (setOpen(false), setPicked([]))}>
          Cancel
        </button>
        <button className="btn primary small" disabled={picked.length === 0} onClick={copy} data-layer-copy-go>
          {picked.length ? `Copy into ${picked.length} scene${picked.length === 1 ? "" : "s"}` : "Copy"}
        </button>
      </div>
    </div>
  );
};

const LayerEditor = ({
  layer, scene, sceneIndex, index, dispatch, children, brand,
}: { layer: Layer; scene: Scene; sceneIndex: number; index: number; dispatch: Dispatch<Action>; children?: React.ReactNode; brand?: Brand | null }) => {
  const patch = (p: Record<string, unknown>) => dispatch({ type: "patchLayer", sceneIndex, index, patch: p });
  const frac = (key: "x" | "y" | "width", name: string) => (
    <NumField
      label={name}
      value={layer[key]}
      step={0.01}
      validate={(v) => (key === "width" ? (v >= 0 && v <= 4 ? null : "0 to 4") : v >= -1 && v <= 2 ? null : "-1 to 2")}
      onCommit={(v) => patch({ [key]: v })}
    />
  );
  return (
    <div className="layer-editor">
      <div className="section-title">Layer “{layer.id}” · {layer.kind}</div>
      <div className="button-row">
        <button className="btn ghost small" onClick={() => dispatch({ type: "moveLayer", sceneIndex, index, delta: 1 })}>Bring forward</button>
        <button className="btn ghost small" onClick={() => dispatch({ type: "moveLayer", sceneIndex, index, delta: -1 })}>Send backward</button>
        <button className="btn danger small" onClick={() => dispatch({ type: "deleteLayer", sceneIndex, index })}>Delete layer</button>
      </div>
      <div className="two-col">
        <Field label="ID">
          <input value={layer.id} onChange={(e) => patch({ id: e.target.value })} />
        </Field>
        <NumField
          label="Z"
          hint="< 0 under the scene text"
          value={layer.z ?? 0}
          step={1}
          validate={(v) => (Number.isInteger(v) ? null : "Whole number")}
          onCommit={(v) => patch({ z: v === 0 ? undefined : v })}
        />
      </div>
      <div className="two-col">
        {frac("x", "X")}
        {frac("y", "Y")}
      </div>
      <div className="two-col">
        {frac("width", "Width")}
        <OptionalNum
          label="Height"
          placeholder={layer.kind === "text" ? "auto" : ""}
          value={layer.height ?? undefined}
          step={0.01}
          onCommit={(v) => patch({ height: v })}
        />
      </div>
      <Field label="Anchor" hint="what x / y place">
        <select value={layer.anchor ?? "top_left"} onChange={(e) => patch({ anchor: e.target.value === "top_left" ? undefined : e.target.value })}>
          <option value="top_left">top left</option>
          <option value="center">center</option>
        </select>
      </Field>
      <div className="two-col">
        <NumField
          label="Start"
          suffix="ms"
          value={layer.start_ms ?? 0}
          step={100}
          validate={(v) => (Number.isInteger(v) && v >= 0 && v < scene.duration_ms ? null : `0 to ${scene.duration_ms - 1}`)}
          onCommit={(v) => patch({ start_ms: v === 0 ? undefined : v })}
        />
        <OptionalNum
          label="End"
          suffix="ms"
          placeholder={`${scene.duration_ms} (scene end)`}
          value={layer.end_ms ?? undefined}
          step={100}
          onCommit={(v) => patch({ end_ms: v })}
        />
      </div>
      {layer.cue && (
        <div className="hint-block dim" data-layer-cue>
          Starts when the narration says “{layer.cue.length > 60 ? `${layer.cue.slice(0, 57)}…` : layer.cue}” (once the narration is made). Changing Start or End times it by hand
          instead.
        </div>
      )}
      <div className="two-col">
        <NumField
          label="Opacity"
          value={layer.opacity ?? 1}
          step={0.1}
          validate={(v) => (v >= 0 && v <= 1 ? null : "0 to 1")}
          onCommit={(v) => patch({ opacity: v === 1 ? undefined : v })}
        />
        <NumField
          label="Rotation"
          suffix="°"
          value={layer.rotation ?? 0}
          step={1}
          validate={(v) => (Math.abs(v) <= 360 ? null : "±360")}
          onCommit={(v) => patch({ rotation: v === 0 ? undefined : v })}
        />
      </div>
      <div className="two-col">
        <AnimationField label="Enter" value={layer.enter ?? null} onChange={(a) => patch({ enter: a ?? undefined })} />
        <AnimationField label="Exit" value={layer.exit ?? null} onChange={(a) => patch({ exit: a ?? undefined })} />
      </div>
      {children}
      <KindFields layer={layer} patch={patch} brand={brand} />
    </div>
  );
};

const KindFields = ({ layer, patch, brand }: { layer: Layer; patch: (p: Record<string, unknown>) => void; brand?: Brand | null }) => {
  switch (layer.kind) {
    case "text":
      return (
        <>
          <Field label="Text">
            <textarea rows={2} value={layer.text} onChange={(e) => patch({ text: e.target.value })} />
          </Field>
          <div className="two-col">
            <NumField
              label="Font size"
              hint="of frame height"
              value={layer.font_size ?? 0.06}
              step={0.005}
              validate={(v) => (v > 0 && v <= 0.5 ? null : "above 0, at most 0.5")}
              onCommit={(v) => patch({ font_size: v })}
            />
            <ColorField label="Color" value={layer.color ?? "#fafafa"} onChange={(c) => patch({ color: c })} />
          </div>
          <div className="two-col">
            <Field label="Weight">
              <select value={layer.weight ?? 600} onChange={(e) => patch({ weight: Number(e.target.value) })}>
                {[300, 400, 500, 600, 700, 800, 900].map((w) => <option key={w} value={w}>{w}</option>)}
              </select>
            </Field>
            <Field label="Align">
              <select value={layer.align ?? "center"} onChange={(e) => patch({ align: e.target.value })}>
                {["left", "center", "right"].map((a) => <option key={a} value={a}>{a}</option>)}
              </select>
            </Field>
          </div>
          <Field label="Brand font">
            <select value={layer.font ?? "body"} onChange={(e) => patch({ font: e.target.value === "body" ? undefined : e.target.value })}>
              <option value="body">body</option>
              <option value="heading">heading</option>
            </select>
          </Field>
          <div className="two-col">
            <Field label="Reveal">
              <select value={layer.reveal ?? "none"} onChange={(e) => patch({ reveal: e.target.value === "none" ? undefined : e.target.value })}>
                <option value="none">all at once</option>
                <option value="words">word by word</option>
                <option value="typewriter">typewriter</option>
              </select>
            </Field>
            <ColorField
              label="Background"
              optional
              value={layer.background?.color ?? ""}
              onChange={(c) => {
                const bg = layer.background ?? null;
                // Clearing the fill keeps a border (a frame without fill); without one the box goes.
                const frame = bg?.border ? { ...bg, color: undefined } : undefined;
                patch({ background: c ? { ...(bg ?? {}), color: c } : frame });
              }}
            />
          </div>
          <TextStyleFields
            name="layer"
            parts={["outline", "border", "shadow"]}
            style={{ outline: layer.outline, shadow: layer.shadow, background: layer.background }}
            inherited={brand?.text_style}
            builtinShadow="none"
            onChange={(part, value) => patch({ [part]: value ?? undefined })}
          />
          {layer.reveal === "typewriter" && (
            <div className="two-col">
              <NumField
                label="Typing speed"
                suffix="chars/s"
                value={layer.typing_cps ?? 20}
                step={1}
                validate={(v) => (v >= 1 && v <= 200 ? null : "1 to 200")}
                onCommit={(v) => patch({ typing_cps: v === 20 ? undefined : v })}
              />
              <Field label="Cursor">
                <label className="check">
                  <input type="checkbox" checked={Boolean(layer.cursor)} onChange={(e) => patch({ cursor: e.target.checked || undefined })} />
                  blinking cursor
                </label>
              </Field>
            </div>
          )}
          <Field label="Highlights" hint="Comma-separated words">
            <input
              value={(layer.highlights ?? []).join(", ")}
              onChange={(e) => {
                const list = e.target.value.split(",").map((w) => w.trim()).filter(Boolean);
                patch({ highlights: list.length ? list : undefined });
              }}
            />
          </Field>
        </>
      );
    case "shape":
      return (
        <>
          <Field label="Shape">
            <select value={layer.shape ?? "rect"} onChange={(e) => patch({ shape: e.target.value })}>
              {["rect", "ellipse", "line"].map((s) => <option key={s} value={s}>{s}</option>)}
            </select>
          </Field>
          <div className="two-col">
            <ColorField label="Fill" optional value={layer.fill ?? ""} onChange={(c) => patch({ fill: c || undefined })} />
            <ColorField label="Stroke" optional value={layer.stroke ?? ""} onChange={(c) => patch({ stroke: c || undefined })} />
          </div>
          <div className="two-col">
            <NumField
              label="Stroke width"
              value={layer.stroke_width ?? 0}
              step={0.001}
              validate={(v) => (v >= 0 && v <= 0.1 ? null : "0 to 0.1")}
              onCommit={(v) => patch({ stroke_width: v || undefined })}
            />
            <NumField
              label="Corner radius"
              value={layer.corner_radius ?? 0}
              step={0.005}
              validate={(v) => (v >= 0 && v <= 0.5 ? null : "0 to 0.5")}
              onCommit={(v) => patch({ corner_radius: v || undefined })}
            />
          </div>
        </>
      );
    case "image":
      return (
        <>
          <Field label="Image" hint="Path relative to public/">
            <MediaInput kind="image" value={layer.src} placeholder="assets/sample.png" onChange={(v) => patch({ src: v })} />
          </Field>
          <div className="two-col">
            <Field label="Fit">
              <select value={layer.fit ?? "cover"} onChange={(e) => patch({ fit: e.target.value })}>
                <option value="cover">cover (crop)</option>
                <option value="contain">contain</option>
              </select>
            </Field>
            <Field label="Pan">
              <select value={layer.pan ?? ""} onChange={(e) => patch({ pan: e.target.value || undefined })} title="Fill the box and move across what is cropped off">
                <option value="">none</option>
                <option value="forward">across →</option>
                <option value="back">across ←</option>
              </select>
            </Field>
            <NumField
              label="Corner radius"
              value={layer.corner_radius ?? 0}
              step={0.005}
              validate={(v) => (v >= 0 && v <= 0.5 ? null : "0 to 0.5")}
              onCommit={(v) => patch({ corner_radius: v || undefined })}
            />
          </div>
        </>
      );
    case "icon":
      return (
        <>
          <Field label="Icon" hint=".svg under public/">
            <MediaInput kind="icon" value={layer.src} placeholder="assets/icons/star.svg" onChange={(v) => patch({ src: v })} />
          </Field>
          <ColorField label="Color" value={layer.color ?? "#fafafa"} onChange={(c) => patch({ color: c })} />
        </>
      );
    case "video":
      return <ClipFields clip={layer} patch={patch} />;
    case "lower_third":
      return <LowerThirdFields layer={layer} patch={patch} />;
    case "counter":
      return <CounterFields layer={layer} patch={patch} />;
    case "bar_chart":
      return <BarChartFields layer={layer} patch={patch} />;
    case "animation":
      return <AnimationFields layer={layer} patch={patch} />;
    case "progress_ring":
      return <ProgressRingFields layer={layer} patch={patch} />;
  }
};

const AnimationFields = ({ layer, patch }: { layer: AnimationLayer; patch: (p: Record<string, unknown>) => void }) => {
  const about = animations.animations.find((a) => a.id === layer.name);
  if (!about) return null;
  const put = (key: "texts" | "pictures", n: number, i: number, v: string) => patch({ [key]: Array.from({ length: n }, (_, k) => (k === i ? v : layer[key]?.[k] ?? "")) });
  return (
    <>
      {about.texts.map((s, i) => (
        <Field key={s.id} label={s.id} hint={s.what}>
          <input value={layer.texts?.[i] ?? ""} maxLength={120} onChange={(e) => put("texts", about.texts.length, i, e.target.value)} />
        </Field>
      ))}
      {about.pictures.map((s, i) => (
        <Field key={s.id} label={s.id} hint={s.what}>
          <MediaInput kind="image" value={layer.pictures?.[i] ?? ""} placeholder="the picture that comes with it" onChange={(v) => put("pictures", about.pictures.length, i, v)} />
        </Field>
      ))}
    </>
  );
};

const LowerThirdFields = ({ layer, patch }: { layer: LowerThirdLayer; patch: (p: Record<string, unknown>) => void }) => (
  <>
    <Field label="Title">
      <input value={layer.title} onChange={(e) => patch({ title: e.target.value })} />
    </Field>
    <Field label="Subtitle" hint="empty = none">
      <input value={layer.subtitle ?? ""} onChange={(e) => patch({ subtitle: e.target.value || undefined })} />
    </Field>
    <div className="two-col">
      <NumField
        label="Font size"
        hint="title, of frame height"
        value={layer.font_size ?? 0.045}
        step={0.005}
        validate={(v) => (v > 0 && v <= 0.2 ? null : "above 0, at most 0.2")}
        onCommit={(v) => patch({ font_size: v })}
      />
      <ColorField label="Accent" value={layer.accent_color ?? "#6366f1"} onChange={(c) => patch({ accent_color: c })} />
    </div>
    <div className="two-col">
      <ColorField label="Title color" value={layer.color ?? "#fafafa"} onChange={(c) => patch({ color: c })} />
      <ColorField label="Subtitle color" value={layer.subtitle_color ?? "#d4d4d8"} onChange={(c) => patch({ subtitle_color: c })} />
    </div>
    <ColorField
      label="Background"
      optional
      value={layer.background_color === undefined ? "#09090bd9" : layer.background_color ?? ""}
      onChange={(c) => patch({ background_color: c === "" ? null : c })}
    />
    <p className="dim">Wipes in and out by itself unless Enter / Exit is set.</p>
  </>
);

const EaseField = ({ label, value, onChange }: { label: string; value: Easing; onChange: (e: Easing) => void }) => (
  <Field label={label}>
    <select value={value} onChange={(e) => onChange(e.target.value as Easing)}>
      {EASINGS.map((k) => (
        <option key={k} value={k}>{k.replace(/_/g, " ")}</option>
      ))}
    </select>
  </Field>
);

const CounterFields = ({ layer, patch }: { layer: CounterLayer; patch: (p: Record<string, unknown>) => void }) => (
  <>
    <div className="two-col">
      <NumField label="From" value={layer.from ?? 0} step={1} validate={(v) => (Math.abs(v) <= 1e15 ? null : "±1e15")} onCommit={(v) => patch({ from: v })} />
      <NumField label="To" value={layer.to} step={1} validate={(v) => (Math.abs(v) <= 1e15 ? null : "±1e15")} onCommit={(v) => patch({ to: v })} />
    </div>
    <div className="two-col">
      <OptionalNum label="Count time" suffix="ms" placeholder="until the exit" value={layer.duration_ms ?? undefined} step={100} onCommit={(v) => patch({ duration_ms: v })} />
      <EaseField label="Easing" value={layer.ease ?? "ease_out"} onChange={(e) => patch({ ease: e })} />
    </div>
    <div className="two-col">
      <NumField label="Decimals" value={layer.decimals ?? 0} step={1} validate={(v) => (Number.isInteger(v) && v >= 0 && v <= 6 ? null : "0 to 6")} onCommit={(v) => patch({ decimals: v || undefined })} />
      <Field label="Separator" hint="thousands; empty = none">
        <input value={layer.separator ?? ","} onChange={(e) => patch({ separator: e.target.value === "," ? undefined : e.target.value })} />
      </Field>
    </div>
    <div className="two-col">
      <Field label="Prefix">
        <input value={layer.prefix ?? ""} onChange={(e) => patch({ prefix: e.target.value || undefined })} />
      </Field>
      <Field label="Suffix">
        <input value={layer.suffix ?? ""} onChange={(e) => patch({ suffix: e.target.value || undefined })} />
      </Field>
    </div>
    <div className="two-col">
      <NumField
        label="Font size"
        hint="of frame height"
        value={layer.font_size ?? 0.12}
        step={0.01}
        validate={(v) => (v > 0 && v <= 0.5 ? null : "above 0, at most 0.5")}
        onCommit={(v) => patch({ font_size: v })}
      />
      <ColorField label="Color" value={layer.color ?? "#fafafa"} onChange={(c) => patch({ color: c })} />
    </div>
  </>
);

const BarChartFields = ({ layer, patch }: { layer: BarChartLayer; patch: (p: Record<string, unknown>) => void }) => {
  const setBar = (i: number, p: Partial<ChartBar>) =>
    patch({ bars: layer.bars.map((b, j) => (j === i ? Object.fromEntries(Object.entries({ ...b, ...p }).filter(([, v]) => v !== undefined)) : b)) });
  return (
    <>
      <div className="two-col">
        <Field label="Orientation">
          <select value={layer.orientation ?? "vertical"} onChange={(e) => patch({ orientation: e.target.value === "vertical" ? undefined : e.target.value })}>
            <option value="vertical">vertical</option>
            <option value="horizontal">horizontal</option>
          </select>
        </Field>
        <OptionalNum label="Max" placeholder="largest value" value={layer.max ?? undefined} step={1} onCommit={(v) => patch({ max: v })} />
      </div>
      <Field label="Bars" hint="label · value · color (empty = chart color)">
        <div className="bar-rows">
          {layer.bars.map((b, i) => (
            <div key={i} className="bar-row" data-bar-row={i}>
              <input value={b.label} aria-label={`Bar ${i + 1} label`} onChange={(e) => setBar(i, { label: e.target.value })} />
              <input
                type="number"
                value={b.value}
                aria-label={`Bar ${i + 1} value`}
                onChange={(e) => {
                  const v = Number(e.target.value);
                  if (e.target.value.trim() !== "" && Number.isFinite(v)) setBar(i, { value: v });
                }}
              />
              <input value={b.color ?? ""} placeholder="#rrggbb" aria-label={`Bar ${i + 1} color`} onChange={(e) => setBar(i, { color: e.target.value.trim() || undefined })} />
              <button className="btn ghost small" aria-label={`Remove bar ${i + 1}`} disabled={layer.bars.length <= 1} onClick={() => patch({ bars: layer.bars.filter((_, j) => j !== i) })}>
                ×
              </button>
            </div>
          ))}
          <button
            className="btn small"
            disabled={layer.bars.length >= 12}
            onClick={() => patch({ bars: [...layer.bars, { label: String.fromCharCode(65 + (layer.bars.length % 26)), value: layer.bars[layer.bars.length - 1]?.value ?? 50 }] })}
          >
            + bar
          </button>
        </div>
      </Field>
      <div className="two-col">
        <ColorField label="Bar color" value={layer.color ?? "#6366f1"} onChange={(c) => patch({ color: c })} />
        <ColorField label="Label color" value={layer.label_color ?? "#e4e4e7"} onChange={(c) => patch({ label_color: c })} />
      </div>
      <div className="two-col">
        <NumField
          label="Font size"
          hint="of frame height"
          value={layer.font_size ?? 0.032}
          step={0.002}
          validate={(v) => (v > 0 && v <= 0.2 ? null : "above 0, at most 0.2")}
          onCommit={(v) => patch({ font_size: v })}
        />
        <Field label="Values">
          <label className="check">
            <input type="checkbox" checked={layer.show_values ?? true} onChange={(e) => patch({ show_values: e.target.checked ? undefined : false })} />
            show values
          </label>
        </Field>
      </div>
      <div className="two-col">
        <NumField label="Grow" suffix="ms" value={layer.grow_ms ?? 800} step={100} validate={(v) => (v >= 1 && v <= 10000 ? null : "1 to 10000")} onCommit={(v) => patch({ grow_ms: v })} />
        <NumField label="Stagger" suffix="ms" value={layer.stagger_ms ?? 120} step={20} validate={(v) => (v >= 0 && v <= 2000 ? null : "0 to 2000")} onCommit={(v) => patch({ stagger_ms: v })} />
      </div>
      <div className="two-col">
        <EaseField label="Easing" value={layer.ease ?? "ease_out"} onChange={(e) => patch({ ease: e })} />
        <NumField label="Decimals" value={layer.decimals ?? 0} step={1} validate={(v) => (Number.isInteger(v) && v >= 0 && v <= 6 ? null : "0 to 6")} onCommit={(v) => patch({ decimals: v || undefined })} />
      </div>
      <div className="two-col">
        <Field label="Prefix">
          <input value={layer.prefix ?? ""} onChange={(e) => patch({ prefix: e.target.value || undefined })} />
        </Field>
        <Field label="Suffix">
          <input value={layer.suffix ?? ""} onChange={(e) => patch({ suffix: e.target.value || undefined })} />
        </Field>
      </div>
    </>
  );
};

const ProgressRingFields = ({ layer, patch }: { layer: ProgressRingLayer; patch: (p: Record<string, unknown>) => void }) => (
  <>
    <div className="two-col">
      <NumField label="Value" hint="0 to 1" value={layer.value} step={0.05} validate={(v) => (v >= 0 && v <= 1 ? null : "0 to 1")} onCommit={(v) => patch({ value: v })} />
      <NumField label="From" value={layer.from ?? 0} step={0.05} validate={(v) => (v >= 0 && v <= 1 ? null : "0 to 1")} onCommit={(v) => patch({ from: v || undefined })} />
    </div>
    <div className="two-col">
      <OptionalNum label="Fill time" suffix="ms" placeholder="until the exit" value={layer.duration_ms ?? undefined} step={100} onCommit={(v) => patch({ duration_ms: v })} />
      <EaseField label="Easing" value={layer.ease ?? "ease_out"} onChange={(e) => patch({ ease: e })} />
    </div>
    <div className="two-col">
      <ColorField label="Ring" value={layer.color ?? "#6366f1"} onChange={(c) => patch({ color: c })} />
      <ColorField label="Track" value={layer.track_color ?? "#ffffff26"} onChange={(c) => patch({ track_color: c })} />
    </div>
    <div className="two-col">
      <NumField
        label="Thickness"
        hint="of the diameter"
        value={layer.thickness ?? 0.12}
        step={0.01}
        validate={(v) => (v >= 0.02 && v <= 0.5 ? null : "0.02 to 0.5")}
        onCommit={(v) => patch({ thickness: v })}
      />
      <Field label="Center">
        <select
          value={layer.show_label === false ? "none" : layer.label != null ? "text" : "percent"}
          onChange={(e) => {
            const v = e.target.value;
            patch(v === "none" ? { show_label: false, label: undefined } : v === "text" ? { show_label: undefined, label: layer.label ?? "Done" } : { show_label: undefined, label: undefined });
          }}
        >
          <option value="percent">percentage</option>
          <option value="text">custom text</option>
          <option value="none">nothing</option>
        </select>
      </Field>
    </div>
    {layer.label != null && layer.show_label !== false && (
      <Field label="Center text">
        <input value={layer.label} onChange={(e) => patch({ label: e.target.value })} />
      </Field>
    )}
  </>
);

/** Number input whose empty value means "default" (undefined). */
const OptionalNum = ({
  label, suffix, placeholder, value, step, onCommit,
}: { label: string; suffix?: string; placeholder: string; value: number | undefined; step: number; onCommit: (v: number | undefined) => void }) => {
  const [text, setText] = useState(value === undefined ? "" : String(value));
  useEffect(() => setText(value === undefined ? "" : String(value)), [value]);
  return (
    <Field label={label} suffix={suffix}>
      <input
        type="number"
        step={step}
        placeholder={placeholder}
        value={text}
        onChange={(e) => {
          setText(e.target.value);
          if (e.target.value.trim() === "") onCommit(undefined);
          else if (Number.isFinite(Number(e.target.value))) onCommit(Number(e.target.value));
        }}
      />
    </Field>
  );
};

/** A #rgb / #rrggbb / #rrggbbaa text field with a swatch. Empty = none when `optional`. */
const ColorField = ({
  label, value, optional, onChange,
}: { label: string; value: string; optional?: boolean; onChange: (c: string) => void }) => {
  const valid = /^#([0-9a-fA-F]{3}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$/.test(value);
  return (
    <Field label={label} hint={optional ? "empty = none" : undefined}>
      <div className="color-field">
        <span className="swatch" style={{ background: valid ? value : "transparent" }} />
        <input
          value={value}
          placeholder={optional ? "none" : "#rrggbb"}
          aria-invalid={value !== "" && !valid ? true : undefined}
          onChange={(e) => onChange(e.target.value.trim())}
        />
      </div>
    </Field>
  );
};

const AnimationField = ({
  label, value, onChange,
}: { label: string; value: LayerAnimation | null; onChange: (a: LayerAnimation | null) => void }) => (
  <Field label={label} suffix={value ? `${value.duration_ms ?? 400} ms` : undefined}>
    <div className="anim-field">
      <select
        value={value?.kind ?? "none"}
        onChange={(e) =>
          onChange(e.target.value === "none" ? null : { kind: e.target.value as LayerAnimationKind, duration_ms: value?.duration_ms ?? 400 })
        }
      >
        <option value="none">none</option>
        {ANIMATION_KINDS.map((k) => (
          <option key={k} value={k}>{labelOf(k)}</option>
        ))}
      </select>
      {value && (
        <input
          type="number"
          min={1}
          step={50}
          value={value.duration_ms ?? 400}
          aria-label={`${label} duration in ms`}
          onChange={(e) => {
            const ms = Math.round(Number(e.target.value));
            if (ms > 0) onChange({ ...value, duration_ms: ms });
          }}
        />
      )}
      {value && (
        <select
          value={value.ease ?? ""}
          aria-label={`${label} easing`}
          onChange={(e) => onChange({ ...value, ease: (e.target.value || undefined) as Easing | undefined })}
        >
          <option value="">default curve</option>
          {EASINGS.map((k) => (
            <option key={k} value={k}>{k.replace(/_/g, " ")}</option>
          ))}
        </select>
      )}
    </div>
  </Field>
);

const labelOf = (k: LayerAnimationKind) => label(k);

/**
 * The layer's keyframes: add one at the playhead (holding the pose there), select one (the
 * playhead jumps to it), edit its time, values and ease, delete it. Times are from the scene
 * start and stay inside the layer's time, sorted, without duplicates.
 */
const LayerKeyframes = ({
  layer, scene, sceneIndex, index, selected, playheadMs, sceneStartMs, onSeekMs, dispatch,
}: {
  layer: Layer; scene: Scene; sceneIndex: number; index: number; selected?: number;
  playheadMs: number; sceneStartMs: number; onSeekMs?: (ms: number) => void; dispatch: Dispatch<Action>;
}) => {
  const list = layer.keyframes ?? [];
  const span = layerSpan(layer, scene.duration_ms);
  const rel = Math.round(playheadMs - sceneStartMs);
  const inSpan = rel >= span.start && rel <= span.end;
  const taken = list.some((k) => k.at_ms === rel);
  const full = list.length >= MAX_LAYER_KEYFRAMES;
  const kf: Keyframe | undefined = selected === undefined ? undefined : list[selected];
  const pick = (k: number) => {
    dispatch({ type: "select", selection: { kind: "layer", sceneIndex, index, keyframe: k } });
    onSeekMs?.(sceneStartMs + list[k].at_ms);
  };
  const patch = (p: Partial<Omit<Keyframe, "at_ms">>) =>
    selected !== undefined && dispatch({ type: "patchLayerKeyframe", sceneIndex, index, keyframe: selected, patch: p });
  const num = (field: PoseField, fallback: number, label: string, step: number, suffix?: string) => (
    <NumField
      label={label}
      suffix={suffix}
      value={kf![field] ?? fallback}
      step={step}
      validate={(v) => fieldError(field, v)}
      onCommit={(v) => patch({ [field]: v })}
    />
  );
  return (
    <div className="layer-keyframes" data-layer-keyframes={layer.id}>
      <div className="section-title">Keyframes <span className="count">{list.length}</span></div>
      <button
        className="btn primary small full"
        data-add-layer-keyframe
        disabled={!inSpan || taken || full}
        title={!inSpan ? `Move the playhead into the layer's time (${span.start}–${span.end} ms in the scene)` : taken ? "A keyframe already exists at the playhead" : full ? `At most ${MAX_LAYER_KEYFRAMES} keyframes` : undefined}
        onClick={() => dispatch({ type: "addLayerKeyframe", sceneIndex, index, atMs: rel, pose: sampleKeyframes(list, rel) })}
      >
        + Keyframe at playhead ({inSpan ? `${rel} ms` : "outside layer"})
      </button>
      {list.length > 0 && (
        <ul className="cue-list" aria-label={`Keyframes of ${layer.id}`}>
          {list.map((k, i) => {
            const outside = k.at_ms < span.start || k.at_ms > span.end;
            return (
              <li key={i}>
                <button className={i === selected ? "cue active" : "cue"} onClick={() => pick(i)} data-layer-keyframe-row={i}>
                  <span className="mono dim">{k.at_ms} ms</span>
                  <span className="cue-text">
                    x {k.x ?? 0} · y {k.y ?? 0} · scale {k.scale ?? 1} · {(k.ease ?? "ease_in_out").replace(/_/g, " ")}
                    {outside ? " · outside the layer" : ""}
                  </span>
                </button>
              </li>
            );
          })}
        </ul>
      )}
      {kf && selected !== undefined && (
        <>
          <div className="section-title">Keyframe {selected + 1} at {kf.at_ms} ms</div>
          <NumField
            label="Time"
            suffix="ms"
            hint="from the scene start"
            value={kf.at_ms}
            step={10}
            validate={(v) => timeError(layer, scene.duration_ms, selected, v)}
            onCommit={(v) => dispatch({ type: "moveLayerKeyframe", sceneIndex, index, keyframe: selected, atMs: v })}
          />
          <div className="two-col">
            {num("x", 0, "X offset", 1, "%")}
            {num("y", 0, "Y offset", 1, "%")}
          </div>
          <div className="two-col">
            {num("scale", 1, "Scale", 0.05)}
            {num("opacity", 1, "Opacity", 0.1)}
          </div>
          <div className="two-col">
            {num("rotation", 0, "Rotation", 1, "°")}
            <Field label="Ease" hint="to the next">
              <select value={kf.ease ?? "ease_in_out"} onChange={(e) => patch({ ease: e.target.value as Easing })}>
                {EASINGS.map((e) => (
                  <option key={e} value={e}>{label(e)}</option>
                ))}
              </select>
            </Field>
          </div>
          <div className="button-row">
            <button className="btn ghost small" onClick={() => onSeekMs?.(sceneStartMs + kf.at_ms)}>Go to keyframe</button>
            <button className="btn danger small" onClick={() => dispatch({ type: "deleteLayerKeyframe", sceneIndex, index, keyframe: selected })}>
              Delete keyframe
            </button>
          </div>
        </>
      )}
      {list.length > 0 && (
        <button className="btn ghost small" onClick={() => dispatch({ type: "patchLayer", sceneIndex, index, patch: { keyframes: undefined } })}>
          Clear all keyframes
        </button>
      )}
    </div>
  );
};
