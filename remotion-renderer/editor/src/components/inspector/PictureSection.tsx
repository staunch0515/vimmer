// 画面: the scene's background (image or video clip with its trims), motion and transition; under
// 高级 the scene's own look and the keyframes. The clip's sound (`video.volume`) is in 声音.
import { useState, type Dispatch } from "react";
import type { Keyframe, Scene, TransitionKind, VideoClip, VideoTimeline } from "../../../../src/types/timeline";
import { DEFAULT_TRANSITION_MS, EASINGS, TRANSITION_KINDS, keyframeFieldError, type Selection } from "../../model";
import { sampleKeyframes } from "../../../../src/motion/keyframes";
import { autoPreset } from "../../../../src/motion/look";
import type { Action } from "../../state";
import { canChooseMedia, chooseAndImport } from "../../media";
import { DEFAULT_CLIP } from "../../layers";
import { ClipFields } from "../ClipFields";
import { LookFields } from "../LookFields";
import { Field, MediaInput, NumField } from "../fields";
import { Advanced } from "./Section";

const MOTIONS: Scene["motion"][] = ["static", "zoom_in", "zoom_out", "pan_left", "pan_right"];

export const PictureSection = ({
  timeline, scene, index, selection, playheadMs, sceneStartMs, dispatch, onSceneClip,
}: {
  timeline: VideoTimeline;
  scene: Scene;
  index: number;
  selection: Selection;
  playheadMs: number;
  sceneStartMs: number;
  dispatch: Dispatch<Action>;
  onSceneClip?: (index: number, path: string) => void;
}) => {
  const patch = (p: Partial<Scene>) => dispatch({ type: "patchScene", index, patch: p });
  const keyframeSelected = selection.kind === "keyframe";
  return (
    <>
      <BackgroundSelect
        isVideo={Boolean(scene.video)}
        onImage={() => patch({ video: undefined })}
        onClip={(path) => (onSceneClip ? onSceneClip(index, path) : patch({ video: { src: path } }))}
        onPlaceholder={() => patch({ video: { src: DEFAULT_CLIP } })}
      />
      {scene.video ? (
        <ClipFields
          clip={scene.video}
          // The clip's sound is the scene's sound: 声音 → 视频原声.
          hideVolume
          onChosen={onSceneClip ? (path) => onSceneClip(index, path) : undefined}
          patch={(p) => {
            const merged = Object.fromEntries(
              Object.entries({ ...scene.video, ...p }).filter(([, v]) => v !== undefined),
            ) as unknown as VideoClip;
            patch({ video: merged });
          }}
        />
      ) : (
        <Field label="Image" hint="Path relative to public/">
          <MediaInput kind="image" value={scene.image ?? ""} placeholder="assets/sample.png" onChange={(v) => patch({ image: v || null })} />
        </Field>
      )}
      <Field label="Motion" hint={scene.keyframes?.length ? "replaced by the keyframes" : undefined}>
        <select value={scene.motion} onChange={(e) => patch({ motion: e.target.value as Scene["motion"] })}>
          {MOTIONS.map((m) => (
            <option key={m} value={m}>{m.replace("_", " ")}</option>
          ))}
        </select>
      </Field>
      <TransitionFields scene={scene} index={index} dispatch={dispatch} />
      <Advanced
        label="Advanced: look, keyframes"
        hint={[scene.look ? "Scene look" : null, scene.keyframes?.length ? `${scene.keyframes.length} keyframes` : null].filter(Boolean).join(" · ") || undefined}
        hasValues={Boolean(scene.look) || Boolean(scene.keyframes?.length)}
        forceOpen={keyframeSelected}
        data-advanced="picture"
      >
        <div className="section-title">Look</div>
        <LookFields scope="scene" look={scene.look} inherited={timeline.look} autoAs={autoPreset(timeline)} onChange={(look) => patch({ look })} />
        <div className="section-title">Keyframes</div>
        <KeyframeEditor
          scene={scene}
          sceneIndex={index}
          selectedIndex={selection.kind === "keyframe" ? selection.index : -1}
          sceneStartMs={sceneStartMs}
          playheadMs={playheadMs}
          dispatch={dispatch}
        />
      </Advanced>
    </>
  );
};

const TransitionFields = ({ scene, index, dispatch }: { scene: Scene; index: number; dispatch: Dispatch<Action> }) => {
  if (index === 0) {
    return (
      <Field label="Transition in">
        <span className="dim">The first scene has nothing to transition from.</span>
      </Field>
    );
  }
  return (
    <div className="two-col">
      <Field label="Transition in">
        <select
          value={scene.transition_in?.kind ?? "none"}
          onChange={(e) => {
            const v = e.target.value;
            dispatch({
              type: "setTransition",
              index,
              transition: v === "none" ? null : {
                kind: v as TransitionKind,
                duration_ms: Math.min(scene.transition_in?.duration_ms ?? DEFAULT_TRANSITION_MS, scene.duration_ms),
              },
            });
          }}
        >
          <option value="none">none</option>
          {TRANSITION_KINDS.map((k) => (
            <option key={k} value={k}>{k.replace("_", " ")}</option>
          ))}
        </select>
      </Field>
      {scene.transition_in && (
        <NumField
          label="Duration"
          suffix="ms"
          hint={`max ${scene.duration_ms}`}
          value={scene.transition_in.duration_ms}
          step={100}
          validate={(v) =>
            !Number.isInteger(v) || v <= 0 ? "Must be a whole number above 0."
            : v > scene.duration_ms ? `Cannot be longer than the scene (${scene.duration_ms} ms).` : null}
          onCommit={(v) => dispatch({ type: "setTransition", index, transition: { ...scene.transition_in!, duration_ms: v } })}
        />
      )}
    </div>
  );
};

/**
 * Image or video clip as the scene's background (the reducer keeps exactly one). Choosing "Video
 * clip" in the desktop app asks for the file first and sets nothing when the dialog is cancelled;
 * in the browser editor, which cannot choose files, it starts from the sample clip under public/.
 */
const BackgroundSelect = ({
  isVideo, onImage, onClip, onPlaceholder,
}: {
  isVideo: boolean;
  onImage: () => void;
  onClip: (path: string) => void;
  onPlaceholder: () => void;
}) => {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const chooseClip = async () => {
    setBusy(true);
    setError(null);
    try {
      const path = await chooseAndImport("video");
      if (path) onClip(path);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Field label="Background">
      <select
        value={isVideo ? "video" : "image"}
        data-scene-background
        disabled={busy}
        onChange={(e) => {
          if (e.target.value !== "video") onImage();
          else if (canChooseMedia()) void chooseClip();
          else onPlaceholder();
        }}
      >
        <option value="image">Image</option>
        <option value="video">{busy ? "Video clip…" : "Video clip"}</option>
      </select>
      {error && <span className="field-error">{error}</span>}
    </Field>
  );
};

const KeyframeEditor = ({
  scene, sceneIndex, selectedIndex, sceneStartMs, playheadMs, dispatch,
}: {
  scene: Scene; sceneIndex: number; selectedIndex: number; sceneStartMs: number; playheadMs: number;
  dispatch: Dispatch<Action>;
}) => {
  const list = scene.keyframes ?? [];
  const rel = Math.round(playheadMs - sceneStartMs);
  const inScene = rel >= 0 && rel <= scene.duration_ms;
  const taken = list.some((k) => k.at_ms === rel);
  const kf: Keyframe | undefined = list[selectedIndex];
  const add = () => {
    const r = (v: number) => Math.round(v * 1000) / 1000;
    const p = sampleKeyframes(list, rel);
    const keyframe: Keyframe = list.length === 0
      ? { at_ms: rel }
      : { at_ms: rel, scale: r(p.scale), x: r(p.x), y: r(p.y), opacity: r(p.opacity), rotation: r(p.rotation) };
    dispatch({ type: "addKeyframe", sceneIndex, keyframe });
  };
  const patch = (p: Partial<Keyframe>) => dispatch({ type: "patchKeyframe", sceneIndex, index: selectedIndex, patch: p });
  const num = (field: "scale" | "x" | "y" | "opacity" | "rotation", fallback: number, label: string, step: number, suffix?: string) => (
    <NumField
      label={label}
      suffix={suffix}
      value={kf![field] ?? fallback}
      step={step}
      validate={(v) => keyframeFieldError(field, v)}
      onCommit={(v) => patch({ [field]: v })}
    />
  );
  return (
    <>
      <button className="btn primary small full" disabled={!inScene || taken} onClick={add}
        title={!inScene ? "Move the playhead into this scene" : taken ? "A keyframe already exists at the playhead" : undefined}>
        + Keyframe at playhead ({inScene ? `${rel} ms` : "outside scene"})
      </button>
      {list.length > 0 && <div className="dim">A non-empty keyframe list replaces the scene's Motion.</div>}
      <ul className="cue-list">
        {list.map((k, i) => (
          <li key={i}>
            <button
              className={i === selectedIndex ? "cue active" : "cue"}
              onClick={() => dispatch({ type: "select", selection: { kind: "keyframe", sceneIndex, index: i } })}
            >
              <span className="mono dim">{k.at_ms} ms</span>
              <span className="cue-text">scale {k.scale ?? 1} · {k.ease ?? "ease_in_out"}</span>
            </button>
          </li>
        ))}
      </ul>
      {kf && (
        <>
          <div className="section-title">Keyframe at {kf.at_ms} ms</div>
          <div className="two-col">
            {num("scale", 1, "Scale", 0.05)}
            {num("opacity", 1, "Opacity", 0.1)}
          </div>
          <div className="two-col">
            {num("x", 0, "X", 1, "%")}
            {num("y", 0, "Y", 1, "%")}
          </div>
          {num("rotation", 0, "Rotation", 1, "°")}
          <Field label="Ease" hint="into the next keyframe">
            <select value={kf.ease ?? "ease_in_out"} onChange={(e) => patch({ ease: e.target.value as Keyframe["ease"] })}>
              {EASINGS.map((e) => (
                <option key={e} value={e}>{e.replace(/_/g, " ")}</option>
              ))}
            </select>
          </Field>
          <button className="btn danger small" onClick={() => dispatch({ type: "deleteKeyframe", sceneIndex, index: selectedIndex })}>
            Delete keyframe
          </button>
        </>
      )}
    </>
  );
};
