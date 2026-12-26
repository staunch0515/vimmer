// Save to my library (a scene's "Save to my library…" in the Scene tab): one scene of the open
// video becomes a library scene of the user's own, offered under "My scenes" in "+ Scene".
//
// The shell proposes (vimmer-storyboard `scene_save`, local rules): the fields, a role for every
// colour, and whether the colours follow the video the scene joins. The review shows, side by
// side, the scene as it is and the same scene in a video of the opposite look (light for a dark
// scene, dark for a light one) with another accent and another font, drawn by the real render
// components: that picture is the check. A click on a role redraws it at once; a text that would
// not read there is named under it. "Keep this scene's own colours" is the way out.
import { useEffect, useMemo, useState } from "react";
import { errorText, useStudioApi } from "./api";
import { Modal } from "./Modal";
import { SceneStill } from "./SceneStill";
import {
  colorsLine,
  colorsShown,
  contrastName,
  contrastTimeline,
  fieldKept,
  fieldLabel,
  layerText,
  MAX_NAME,
  mergedOnContrast,
  MAX_SUMMARY,
  ROLE_HINTS,
  ROLE_LABELS,
  roleOf,
  sceneChoicesOf,
  sceneProblemsOf,
  sceneReviewOf,
  setAdapt,
  setFieldKept,
  setFieldLabel,
  setRole,
  unreadableOnContrast,
  type SceneReview,
} from "./saveScene";
import type { SavedScene, SceneSaveView } from "./types";
import type { VideoTimeline } from "../../../src/types/timeline";

type Props = {
  dir: string;
  /** The timeline as it is now, serialized (what is saved). */
  timelineJson: string;
  /** The video as the preview plays it (components expanded), for the "In this video" picture. */
  timeline: VideoTimeline;
  sceneId: string;
  assetRoot: string | null;
  /** Where the scene starts in the video (ms), for its picture from a render. */
  startMs: number | null;
  /** The video in the editor is the one saved on disk. */
  saved: boolean;
  onClose: () => void;
};

const formatName = (f: string) => (f === "portrait" ? "9:16" : "16:9");

export const SaveSceneDialog = ({ dir, timelineJson, timeline, sceneId, assetRoot, startMs, saved, onClose }: Props) => {
  const api = useStudioApi();
  const [view, setView] = useState<SceneSaveView | null>(null);
  const [review, setReview] = useState<SceneReview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState<SavedScene | null>(null);

  useEffect(() => {
    api
      .proposeSceneSave(dir, timelineJson, sceneId)
      .then((v) => {
        setView(v);
        setReview(sceneReviewOf(v.proposal));
      })
      .catch((e) => setError(errorText(e)));
    // Proposed once, for the scene as it was when the dialog opened.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  if (done) return <SavedPanel saved={done} onClose={onClose} onReveal={() => void api.revealMyScenes(done.scene.id)} />;
  if (!view || !review) {
    return (
      <Modal title="Save to my library" onClose={onClose}>
        <div className="st-form">{error ? <div className="st-inline bad" role="alert">{error}</div> : <p className="dim">Looking at the scene…</p>}</div>
      </Modal>
    );
  }
  const p = view.proposal;
  const problems = sceneProblemsOf(review);
  const save = async () => {
    setBusy(true);
    setError(null);
    try {
      setDone(await api.saveSceneToLibrary({ dir, timelineJson, sceneId, choices: sceneChoicesOf(p, review), startMs, saved }));
    } catch (e) {
      setError(errorText(e));
    }
    setBusy(false);
  };
  return (
    <Modal title="Save to my library" onClose={onClose} size="xwide" dismissible={!busy}>
      <div className="st-savescene" data-save-scene={sceneId}>
        <Preview view={view} review={review} timeline={timeline} sceneId={sceneId} assetRoot={assetRoot} />
        <div className="st-savescene-cols">
          <Colors view={view} review={review} onReview={setReview} />
          <Fields view={view} review={review} onReview={setReview} />
        </div>
      </div>
      <div className="st-modal-foot">
        {problems.length > 0 ? (
          <span className="st-savetpl-problem" role="alert" data-save-scene-problem>
            {problems[0]}
          </span>
        ) : error ? (
          <span className="st-savetpl-problem" role="alert">
            {error}
          </span>
        ) : (
          <span className="dim">Saved in My scenes, in your projects folder. Nothing is sent anywhere.</span>
        )}
        <span className="spacer" />
        <button type="button" className="btn ghost" onClick={onClose} disabled={busy}>
          Cancel
        </button>
        <button type="button" className="btn primary" disabled={busy || problems.length > 0} onClick={() => void save()} data-save-scene-save>
          {busy ? "Saving…" : "Save to my library"}
        </button>
      </div>
    </Modal>
  );
};

// ---------------------------------------------------------------------------------------------

const Preview = ({ view, review, timeline, sceneId, assetRoot }: { view: SceneSaveView; review: SceneReview; timeline: VideoTimeline; sceneId: string; assetRoot: string | null }) => {
  const p = view.proposal;
  const other = useMemo(() => contrastTimeline(p, review, timeline.resolution, timeline.fps) as VideoTimeline, [p, review, timeline.resolution, timeline.fps]);
  const unreadable = useMemo(() => unreadableOnContrast(p, review), [p, review]);
  const merged = useMemo(() => mergedOnContrast(p, review), [p, review]);
  const shape = p.format === "portrait" ? "portrait" : "landscape";
  return (
    <section className={`st-savescene-preview ${shape}`} data-save-scene-preview>
      <figure>
        <div className="st-savescene-pic">
          <SceneStill timeline={timeline} sceneId={sceneId} assetRoot={assetRoot} />
        </div>
        <figcaption>In this video</figcaption>
      </figure>
      <span className="st-savescene-arrow" aria-hidden>
        →
      </span>
      <figure>
        <div className="st-savescene-pic" data-save-scene-after={review.adapt ? "adapt" : "keep"}>
          <SceneStill key={JSON.stringify(review.roles) + review.adapt} timeline={other} sceneId={String(p.scene.id)} assetRoot={assetRoot} />
        </div>
        <figcaption>
          In a {contrastName(p)} video with another accent and font
          {!review.adapt && <span className="st-tag">keeps its colours</span>}
        </figcaption>
      </figure>
      <div className="st-savescene-check" aria-live="polite">
        {unreadable.length === 0 ? (
          <span className="ok" data-save-scene-reads>
            ✓ Every text reads there.
          </span>
        ) : (
          <span className="bad" data-save-scene-unreadable={unreadable.length}>
            Hard to read there: {unreadable.map((u) => `“${layerText(p, u.layer)}”`).join(", ")}. Change a colour’s role, or keep the scene’s own colours.
          </span>
        )}
        {merged.length > 0 && (
          <span className="dim" data-save-scene-merged>
            {" "}
            There, {merged.join("; ")} become the same colour.
          </span>
        )}
      </div>
    </section>
  );
};

const Swatch = ({ color }: { color: string }) => (
  <span className="st-swatch" style={{ background: color }} title={color}>
    <span className="st-swatch-check" aria-hidden />
  </span>
);

const Colors = ({ view, review, onReview }: { view: SceneSaveView; review: SceneReview; onReview: (r: SceneReview) => void }) => {
  const p = view.proposal;
  return (
    <section className="st-savescene-colors" data-save-scene-colors>
      <h3 className="st-savescene-h">Colours</h3>
      <div className="st-seg" role="radiogroup" aria-label="Colours">
        <button type="button" role="radio" aria-checked={review.adapt} className={`st-seg-btn${review.adapt ? " on" : ""}`} onClick={() => onReview(setAdapt(review, true))} disabled={p.picture} data-save-scene-adapt>
          Follow the video it joins
        </button>
        <button type="button" role="radio" aria-checked={!review.adapt} className={`st-seg-btn${!review.adapt ? " on" : ""}`} onClick={() => onReview(setAdapt(review, false))} data-save-scene-keep-all>
          Keep this scene’s own colours
        </button>
      </div>
      <p className="dim st-savescene-line">{colorsLine(p, review)}</p>
      {!p.adapt && p.reasons.length > 0 && (
        <div className="st-savescene-why" data-save-scene-reasons>
          <span>Vimmer suggests keeping them because:</span>
          <ul>
            {p.reasons.map((r) => (
              <li key={r}>{r}</li>
            ))}
          </ul>
        </div>
      )}
      <ul className={`st-savescene-roles${review.adapt ? "" : " off"}`}>
        {colorsShown(p).map((c) => {
          const role = roleOf(review, c);
          return (
            <li key={c.color} data-save-scene-color={c.color}>
              <Swatch color={c.color} />
              <span className="st-savescene-hex mono">{c.color}</span>
              <span className="dim st-savescene-colorwhy" title={c.sure ? c.why : `${c.why} (Vimmer is not sure)`}>
                {c.why}
                {!c.sure && " ?"}
              </span>
              <span className="st-savescene-chips" role="radiogroup" aria-label={`Role of ${c.color}`}>
                {c.roles.map((r) => (
                  <button
                    key={r}
                    type="button"
                    role="radio"
                    aria-checked={role === r}
                    className={`st-chip${role === r ? " active" : ""}`}
                    title={ROLE_HINTS[r]}
                    disabled={!review.adapt}
                    onClick={() => onReview(setRole(review, c.color, r))}
                    data-save-scene-role={r}
                  >
                    {ROLE_LABELS[r]}
                  </button>
                ))}
              </span>
            </li>
          );
        })}
      </ul>
      <p className="dim st-savescene-small">Pictures and clips are never changed. Fonts always follow the video’s brand fonts, like every library scene.</p>
    </section>
  );
};

const Fields = ({ view, review, onReview }: { view: SceneSaveView; review: SceneReview; onReview: (r: SceneReview) => void }) => {
  const p = view.proposal;
  return (
    <section className="st-savescene-fields" data-save-scene-fields>
      <label className="field">
        <span className="field-label">Name</span>
        <input value={review.name} maxLength={MAX_NAME + 10} onChange={(e) => onReview({ ...review, name: e.target.value })} data-save-scene-name data-autofocus />
      </label>
      <label className="field">
        <span className="field-label">Line on its card</span>
        <input value={review.summary} maxLength={MAX_SUMMARY + 10} onChange={(e) => onReview({ ...review, summary: e.target.value })} data-save-scene-summary />
      </label>
      <h3 className="st-savescene-h">What you fill in when you use it</h3>
      {p.fields.length === 0 && <p className="dim">Nothing: the scene is used as it is.</p>}
      <ul className="st-savescene-fieldlist">
        {p.fields.map((f) => {
          const kept = fieldKept(review, f);
          return (
            <li key={f.id} className={kept ? "" : "off"} data-save-scene-field={f.id}>
              <input type="checkbox" checked={kept} aria-label={`Fill in ${fieldLabel(review, f)}`} onChange={(e) => onReview(setFieldKept(review, f.id, e.target.checked))} />
              <span className="st-savescene-fieldbody">
                <input className="st-savescene-label" value={fieldLabel(review, f)} disabled={!kept} onChange={(e) => onReview(setFieldLabel(review, f.id, e.target.value))} aria-label="Field name" />
                <span className="dim st-savescene-example">
                  {f.kind === "image" ? "Picture: " : f.kind === "video" ? "Clip: " : ""}
                  {String(f.example)}
                  {!kept && " · stays as it is"}
                  {kept && f.why ? ` · ${f.why}` : ""}
                </span>
              </span>
            </li>
          );
        })}
      </ul>
      <p className="dim st-savescene-small">
        Spoken line: starts empty, like every library scene{p.narration ? ` (this scene says “${p.narration.length > 60 ? `${p.narration.slice(0, 59)}…` : p.narration}”)` : ""}. You can type one when you insert it.
      </p>
      <p className="dim st-savescene-small" data-save-scene-format>
        Saved for {formatName(p.format)} videos and offered only there: a {formatName(p.format === "portrait" ? "landscape" : "portrait")} version would need a layout of its own.
      </p>
      {p.master && <p className="dim st-savescene-small">This scene comes from the scene master “{p.master}”: its design is saved, with this scene’s content as the example.</p>}
      {p.notes
        .filter((n) => !n.startsWith("This scene is one of a scene master"))
        .map((n) => (
          <p key={n} className="dim st-savescene-small">
            {n}
          </p>
        ))}
      <p className="dim st-savescene-small">{view.render ? "Its picture and moving preview are cut from your latest exported video." : "Its picture is drawn from the scene. Export the video first to give it a moving preview too."}</p>
    </section>
  );
};

const SavedPanel = ({ saved, onClose, onReveal }: { saved: SavedScene; onClose: () => void; onReveal: () => void }) => (
  <Modal title="Saved to my library" onClose={onClose}>
    <div className="st-form" data-save-scene-done={saved.scene.id}>
      <p>
        “{saved.scene.name}” is in <b>My scenes</b>. Find it under <b>+ Scene → My scenes</b> in any {formatName(Object.keys(saved.scene.formats)[0] ?? "landscape")} video.
      </p>
      <p className="dim">
        {saved.fields} {saved.fields === 1 ? "thing" : "things"} to fill in · {saved.adapt ? "its colours follow the video it joins" : "it keeps its own colours"}
      </p>
      {saved.notes.map((n) => (
        <p key={n} className="dim">
          {n}
        </p>
      ))}
      <div className="st-modal-foot">
        <button type="button" className="btn ghost" onClick={onReveal} data-save-scene-reveal>
          Show in Finder
        </button>
        <span className="spacer" />
        <button type="button" className="btn primary" onClick={onClose} data-save-scene-close>
          Done
        </button>
      </div>
    </div>
  </Modal>
);
