// Save as template (editor toolbar, and a project's menu on the projects screen): the open project
// becomes a template of the user's own, in "My templates", and then shows in New from a template
// next to the built-in ones.
//
// Vimmer proposes the template (desktop `propose_template`: local rules, nothing is sent): which
// texts, narration lines, pictures, clips, numbers and colours become fields, what stays as it is,
// the repeated parts ("Repeats 3 times: can be 2 to 6") and the scenes that may be left out. The
// review shows it scene by scene with a still of each scene; the user only corrects it (a
// checkbox per row, its name, its limit), names the template and picks its cover. Pressing Save
// at once gives a good template. The logic is in saveTemplate.ts.
import { useEffect, useMemo, useState } from "react";
import { errorText, useStudioApi } from "./api";
import { Modal } from "./Modal";
import { SceneStill } from "./SceneStill";
import {
  type Review,
  type Row,
  choicesOf,
  countsOf,
  exampleText,
  groupHasFields,
  groupLine,
  kindLabel,
  MAX_NAME,
  MAX_SUMMARY,
  optionalOf,
  problemsOf,
  reviewOf,
  rowKept,
  rowLabel,
  rowMax,
  sectionsOf,
  setGroup,
  setOptional,
  setRowKept,
  setRowLabel,
  setRowMax,
} from "./saveTemplate";
import type { ProposalView, ProposedScene, SavedTemplate, TemplateProposal } from "./types";
import type { VideoTimeline } from "../../../src/types/timeline";

type Props = {
  /** The project's folder. */
  dir: string;
  /** The video as the preview plays it, for the scene stills (absent: no stills). */
  timeline?: VideoTimeline | null;
  assetRoot?: string | null;
  /** Each scene's length after narration, when the editor knows it (for the cover's moment). */
  durations?: number[];
  onClose: () => void;
};

const secs = (ms: number) => `${(ms / 1000).toFixed(ms < 10_000 ? 1 : 0)} s`;

export const SaveTemplateDialog = ({ dir, timeline, assetRoot, durations, onClose }: Props) => {
  const api = useStudioApi();
  const [view, setView] = useState<ProposalView | null>(null);
  const [review, setReview] = useState<Review | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [saved, setSaved] = useState<SavedTemplate | null>(null);

  useEffect(() => {
    api
      .proposeTemplate(dir)
      .then((v) => {
        setView(v);
        setReview(reviewOf(v.proposal));
      })
      .catch((e) => setError(errorText(e)));
  }, [api, dir]);

  if (saved) return <SavedPanel saved={saved} onClose={onClose} />;
  if (!view || !review) {
    return (
      <Modal title="Save as template" onClose={onClose}>
        <div className="st-form">
          {error ? <div className="st-inline bad" role="alert">{error}</div> : <p className="dim">Looking at the project…</p>}
        </div>
      </Modal>
    );
  }
  const p = view.proposal;
  const problems = problemsOf(p, review);
  const save = async () => {
    setBusy(true);
    setError(null);
    try {
      setSaved(await api.saveAsTemplate(dir, choicesOf(p, review, durations)));
    } catch (e) {
      setError(errorText(e));
    }
    setBusy(false);
  };
  return (
    <Modal title="Save as template" onClose={onClose} size="xwide" dismissible={!busy}>
      <div className="st-savetpl" data-save-template>
        <div className="st-savetpl-main">
          <p className="dim st-savetpl-intro">
            Vimmer has picked what you would change next time: each ticked row becomes a field to fill in (or for the AI to write). Untick what should stay as it is. The project’s own
            content is kept as the example, so the template starts as this video.
          </p>
          <Sections p={p} review={review} onReview={setReview} timeline={timeline ?? null} assetRoot={assetRoot ?? null} />
        </div>
        <aside className="st-savetpl-side">
          <TemplateSide view={view} review={review} onReview={setReview} timeline={timeline ?? null} assetRoot={assetRoot ?? null} />
        </aside>
      </div>
      <div className="st-modal-foot">
        {problems.length > 0 ? (
          <span className="st-savetpl-problem" role="alert" data-save-template-problem>
            {problems[0]}
          </span>
        ) : error ? (
          <span className="st-savetpl-problem" role="alert">
            {error}
          </span>
        ) : (
          <span className="dim">Saved in My templates, in your projects folder. Nothing is sent anywhere.</span>
        )}
        <span className="spacer" />
        <button type="button" className="btn ghost" onClick={onClose} disabled={busy}>
          Cancel
        </button>
        <button type="button" className="btn primary" disabled={busy || problems.length > 0} onClick={() => void save()} data-save-template-save>
          {busy ? "Saving…" : "Save template"}
        </button>
      </div>
    </Modal>
  );
};

// ---------------------------------------------------------------------------------------------

type SectionsProps = { p: TemplateProposal; review: Review; onReview: (r: Review) => void; timeline: VideoTimeline | null; assetRoot: string | null };

const Sections = ({ p, review, onReview, timeline, assetRoot }: SectionsProps) => {
  const sections = useMemo(() => sectionsOf(p), [p]);
  const still = (s: ProposedScene) =>
    timeline ? <SceneStill timeline={timeline} sceneId={s.id} assetRoot={assetRoot} /> : <div className={`st-still none ${p.orientation}`}>{s.index + 1}</div>;
  return (
    <div className="st-savetpl-sections">
      {sections.map((sec) => {
        if (sec.kind === "scene") {
          const s = sec.scene;
          return (
            <section key={`s${s.index}`} className="st-savetpl-section" data-review-scene={s.id}>
              <div className={`st-savetpl-pic ${p.orientation}`}>{still(s)}</div>
              <div className="st-savetpl-body">
                <div className="st-savetpl-head">
                  <span className="st-savetpl-name">
                    {s.index + 1}. {s.label}
                  </span>
                  <span className="dim mono">{secs(s.durationMs)}</span>
                  <span className="spacer" />
                  {s.canBeOptional && (
                    <label className="st-check" title="The form can leave this scene out">
                      <input type="checkbox" checked={optionalOf(review, s)} onChange={(e) => onReview(setOptional(review, s, e.target.checked))} data-review-optional={s.id} />
                      Can be left out
                    </label>
                  )}
                </div>
                <Rows p={p} rows={sec.rows} review={review} onReview={onReview} />
              </div>
            </section>
          );
        }
        if (sec.kind === "group") {
          const g = sec.group;
          const at = review.groups[g.id] ?? { keep: g.keep, min: g.min, max: g.max };
          const offered = groupHasFields(review, p, g);
          return (
            <section key={`g${g.id}`} className="st-savetpl-section group" data-review-group={g.id}>
              <div className="st-savetpl-body">
                <div className="st-savetpl-head">
                  <span className="st-savetpl-name">
                    {sec.scenes[0].index + 1}–{sec.scenes[sec.scenes.length - 1].index + 1}. {g.label}
                  </span>
                  <span className="st-tag" data-review-group-line>
                    {offered ? groupLine(review, g) : `${g.count} ${g.item}s, all fixed`}
                  </span>
                  <span className="spacer" />
                  {offered && (
                    <>
                      <label className="st-check">
                        <input type="checkbox" checked={at.keep} onChange={(e) => onReview(setGroup(review, g, { keep: e.target.checked }))} data-review-group-keep={g.id} />
                        More or fewer
                      </label>
                      {at.keep && (
                        <span className="st-savetpl-range">
                          <select aria-label={`Fewest ${g.item}s`} value={at.min} onChange={(e) => onReview(setGroup(review, g, { min: Number(e.target.value) }))} data-review-group-min={g.id}>
                            {Array.from({ length: g.count }, (_, i) => i + 1).map((n) => (
                              <option key={n} value={n}>{n}</option>
                            ))}
                          </select>
                          to
                          <select aria-label={`Most ${g.item}s`} value={at.max} onChange={(e) => onReview(setGroup(review, g, { max: Number(e.target.value) }))} data-review-group-max={g.id}>
                            {Array.from({ length: Math.max(12, g.count) - g.count + 1 }, (_, i) => g.count + i).map((n) => (
                              <option key={n} value={n}>{n}</option>
                            ))}
                          </select>
                        </span>
                      )}
                    </>
                  )}
                </div>
                <div className="st-savetpl-strip">
                  {sec.scenes.map((s) => (
                    <div key={s.id} className={`st-savetpl-pic small ${p.orientation}`} title={s.label}>
                      {still(s)}
                    </div>
                  ))}
                </div>
                <Rows p={p} rows={sec.rows} review={review} onReview={onReview} />
              </div>
            </section>
          );
        }
        return (
          <section key="video" className="st-savetpl-section" data-review-video>
            <div className="st-savetpl-body">
              <div className="st-savetpl-head">
                <span className="st-savetpl-name">Whole video</span>
                <span className="dim">Colours, the logo and what every scene shows</span>
              </div>
              <Rows p={p} rows={sec.rows} review={review} onReview={onReview} />
            </div>
          </section>
        );
      })}
    </div>
  );
};

type RowsProps = { p: TemplateProposal; rows: Row[]; review: Review; onReview: (r: Review) => void };

const Rows = ({ p, rows, review, onReview }: RowsProps) => {
  if (rows.length === 0) return <p className="dim st-savetpl-none">Nothing to fill in: this scene stays as it is.</p>;
  return (
    <div className="st-savetpl-rows">
      {rows.map((row) => {
        const f = row.fields[0];
        const kept = rowKept(review, row);
        const max = rowMax(review, row);
        const examples = row.fields.map((x) => exampleText(p, x));
        return (
          <div key={row.key} className={`st-savetpl-row${kept ? "" : " fixed"}`} data-review-row={row.key}>
            <input type="checkbox" checked={kept} aria-label={kept ? "A field: untick to keep it as it is" : "Fixed: tick to make it a field"} onChange={(e) => onReview(setRowKept(review, row, e.target.checked))} data-review-keep={row.key} />
            <div className="st-savetpl-what">
              <div className="st-savetpl-line">
                <input className="st-savetpl-label" value={rowLabel(review, row)} disabled={!kept} maxLength={80} aria-label="Field name" onChange={(e) => onReview(setRowLabel(review, row, e.target.value))} data-review-label={row.key} />
                <span className="st-tag">{kindLabel(f)}</span>
                {kept && max !== undefined && (f.kind === "text" || f.kind === "number") && (
                  <label className="st-savetpl-max" title={f.kind === "text" ? "Most characters that fit" : "Largest number"}>
                    <span className="dim">{f.kind === "text" ? "max" : "up to"}</span>
                    <input type="number" min={1} value={max} onChange={(e) => onReview(setRowMax(review, row, Number(e.target.value)))} data-review-max={row.key} />
                  </label>
                )}
                {f.why && <span className="dim st-savetpl-why">{f.why}</span>}
              </div>
              {f.kind === "color" ? (
                <span className="st-savetpl-example">
                  <i className="st-swatch" style={{ background: String(f.example) }} /> {String(f.example)}
                </span>
              ) : row.fields.length > 1 ? (
                <ol className="st-savetpl-examples">
                  {examples.map((e, k) => (
                    <li key={k} title={e}>{e || <span className="dim">(empty)</span>}</li>
                  ))}
                </ol>
              ) : (
                <span className="st-savetpl-example" title={examples[0]}>
                  {f.kind === "image" || f.kind === "video" ? examples[0].split("/").pop() : examples[0]}
                </span>
              )}
            </div>
          </div>
        );
      })}
    </div>
  );
};

// ---------------------------------------------------------------------------------------------

type SideProps = { view: ProposalView; review: Review; onReview: (r: Review) => void; timeline: VideoTimeline | null; assetRoot: string | null };

const TemplateSide = ({ view, review, onReview, timeline, assetRoot }: SideProps) => {
  const p = view.proposal;
  const n = countsOf(p, review);
  const cover = p.scenes[review.cover];
  return (
    <div className="st-savetpl-sideinner">
      <label className="field">
        <span className="field-label">Template name</span>
        <input data-autofocus value={review.name} maxLength={MAX_NAME} onChange={(e) => onReview({ ...review, name: e.target.value })} data-review-name />
      </label>
      <label className="field">
        <span className="field-label">
          One line for the gallery <span className="dim">{[...review.summary].length}/{MAX_SUMMARY}</span>
        </span>
        <input value={review.summary} maxLength={MAX_SUMMARY} onChange={(e) => onReview({ ...review, summary: e.target.value })} data-review-summary />
      </label>
      <label className="field">
        <span className="field-label">Description</span>
        <textarea rows={3} value={review.description} onChange={(e) => onReview({ ...review, description: e.target.value })} data-review-description />
      </label>
      <label className="field">
        <span className="field-label">Cover</span>
        <select value={review.cover} onChange={(e) => onReview({ ...review, cover: Number(e.target.value) })} data-review-cover>
          {p.scenes.map((s) => (
            <option key={s.index} value={s.index}>
              {s.index + 1}. {s.label}
            </option>
          ))}
        </select>
      </label>
      {cover && (
        <div className={`st-savetpl-cover ${p.orientation}`}>
          {timeline ? <SceneStill key={cover.id} timeline={timeline} sceneId={cover.id} assetRoot={assetRoot} /> : <div className="st-still none">{cover.label}</div>}
        </div>
      )}
      <p className="dim st-savetpl-facts" data-review-counts>
        {n.fields} {n.fields === 1 ? "field" : "fields"}
        {n.repeated > 0 && ` · ${n.repeated} repeated ${n.repeated === 1 ? "part" : "parts"}`}
        {n.optional > 0 && ` · ${n.optional} can be left out`}
        {n.fixed > 0 && ` · ${n.fixed} kept as ${n.fixed === 1 ? "it is" : "they are"}`}
      </p>
      <p className="dim st-savetpl-facts">
        {view.render
          ? "The gallery picture and moving preview are made from your latest exported video."
          : "The gallery shows the project’s picture. Export the project first to give the template a moving preview."}
      </p>
      {p.notes.map((note) => (
        <div key={note} className="st-inline warn">{note}</div>
      ))}
    </div>
  );
};

const SavedPanel = ({ saved, onClose }: { saved: SavedTemplate; onClose: () => void }) => {
  const api = useStudioApi();
  const [error, setError] = useState<string | null>(null);
  return (
    <Modal title="Template saved" onClose={onClose}>
      <div className="st-form" data-save-template-done>
        <p>
          “{saved.template.name}” is in <b>My templates</b>: {saved.fields} {saved.fields === 1 ? "field" : "fields"}
          {saved.groups > 0 && `, ${saved.groups} repeated or optional ${saved.groups === 1 ? "part" : "parts"}`}. Use it from <b>More → Fill in a template…</b> on the projects screen, like any
          other template.
        </p>
        {saved.notes.map((n) => (
          <p key={n} className="dim">{n}</p>
        ))}
        {error && <div className="st-inline bad">{error}</div>}
        <div className="st-modal-foot">
          <button type="button" className="btn ghost" onClick={() => api.revealMyTemplates(saved.template.id).catch((e) => setError(errorText(e)))} data-save-template-reveal>
            Show in Finder
          </button>
          <span className="spacer" />
          <button type="button" className="btn primary" data-autofocus onClick={onClose}>
            Done
          </button>
        </div>
      </div>
    </Modal>
  );
};
