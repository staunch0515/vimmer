// "Import a video…": a finished video becomes a new project made from Vimmer's scene library,
// with the video's structure (shots, layouts, text, pacing, narration); none of its pictures or
// sound is copied. intro → analysing (local, free; Cancel) → review (scenes beside the frames
// they come from; a layout's scenes as one group; change scene, text, narration; drop; part) →
// name → the project opens. "Ask Claude to map the scenes" shows the exact text and its cost
// first; Cancel is the default and nothing is sent without Send.
import { chargedBy, useOtherAi } from "../otherAi";
import { useEffect, useMemo, useRef, useState } from "react";
import { errorText, useStudioApi } from "./api";
import { formatUsd } from "./format";
import { Modal } from "./Modal";
import type { ImportLibraryScene, ImportModelPreview, ImportModelResult, ImportProgress, ImportReview, ImportStarted } from "./types";
import {
  FLAG_LABEL,
  STAGES,
  STAGE_LABEL,
  applyMappings,
  askModel,
  clock,
  editsOf,
  flagsOf,
  groupFlags,
  headline,
  initialDraft,
  itemsOf,
  partLabel,
  partSummary,
  projectName,
  rowsOf,
  seconds,
  setSpeech,
  setValue,
  stageIndex,
  toggleDropped,
  windowOf,
  withModelResult,
  type Draft,
  type Row,
} from "./videoImport";
import { forPlatform } from "../platform";

type Props = {
  onClose: () => void;
  /** The made project should be opened in the editor. */
  onOpenProject: (dir: string) => void;
};

type Step = "intro" | "analysing" | "review" | "name";

const ROW_H = 60;
const NO_KEY_HELP = forPlatform("Add  export ANTHROPIC_API_KEY=…  to ~/.zshrc, then try again. The key is read when the request is sent and is never stored by the app.");

/** Which list row is selected: a scene, or a group by its layout. */
type Selected = { kind: "scene"; n: number } | { kind: "group"; layout: string };

export const VideoImportDialog = ({ onClose, onOpenProject }: Props) => {
  const api = useStudioApi();
  const [step, setStep] = useState<Step>("intro");
  const [started, setStarted] = useState<ImportStarted | null>(null);
  const [progress, setProgress] = useState<ImportProgress | null>(null);
  const [reached, setReached] = useState(0);
  const [review, setReview] = useState<ImportReview | null>(null);
  const [draft, setDraft] = useState<Draft>({ scenes: {} });
  const [part, setPart] = useState(1);
  const [open, setOpen] = useState<Set<string>>(new Set());
  const [selected, setSelected] = useState<Selected | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [cancelling, setCancelling] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [startedAt, setStartedAt] = useState(0);
  const [elapsed, setElapsed] = useState(0);
  const [confirm, setConfirm] = useState<{
    preview: ImportModelPreview;
    answer: (yes: boolean) => void;
  } | null>(null);
  const [model, setModel] = useState<{
    result: ImportModelResult;
    preview: ImportModelPreview;
  } | null>(null);
  const [name, setName] = useState("");
  const job = useRef<string | null>(null);

  // Progress and the review arrive as events.
  useEffect(() => {
    let off: (() => void) | undefined;
    let closed = false;
    void api
      .onVideoImport({
        progress: (p) => {
          if (job.current && p.job !== job.current) return;
          setProgress(p);
          setReached((r) => Math.max(r, stageIndex(p.stage)));
        },
        analysed: (a) => {
          if (job.current && a.job !== job.current) return;
          setCancelling(false);
          if (a.ok && a.review) {
            const r = a.review;
            setReview(r);
            setDraft(initialDraft(r));
            setPart(1);
            const first = itemsOf(r, 1)[0];
            setSelected(first ? (first.kind === "scene" ? { kind: "scene", n: first.n } : { kind: "group", layout: first.layout }) : null);
            setStep("review");
          } else {
            setError(a.cancelled ? "Stopped. Nothing was made." : (a.error ?? "The video could not be analysed."));
            setStep("intro");
          }
        },
      })
      .then((u) => (closed ? u() : (off = u)));
    return () => {
      closed = true;
      off?.();
    };
  }, [api]);

  useEffect(() => {
    if (step !== "analysing") return;
    const tick = window.setInterval(() => setElapsed(Math.floor((Date.now() - startedAt) / 1000)), 500);
    return () => window.clearInterval(tick);
  }, [step, startedAt]);

  const close = () => {
    if (review) void api.videoImportClose(review.id).catch(() => undefined);
    onClose();
  };

  const choose = async () => {
    setError(null);
    try {
      const path = await api.pickReferenceVideo();
      if (!path) return;
      setProgress(null);
      setReached(0);
      setStartedAt(Date.now());
      setElapsed(0);
      job.current = null;
      setStep("analysing");
      const s = await api.videoImportStart(path);
      job.current = s.job;
      setStarted(s);
    } catch (e) {
      setError(errorText(e));
      setStep("intro");
    }
  };

  const cancel = async () => {
    setCancelling(true);
    await api.videoImportCancel().catch(() => false);
  };

  const lib = useMemo(() => new Map((review?.library ?? []).map((l) => [l.id, l])), [review]);
  const libOf = (id: string): ImportLibraryScene | undefined => lib.get(id);
  const sceneOf = (n: number) => review?.scenes.find((s) => s.n === n);
  const items = useMemo(() => (review ? itemsOf(review, part) : []), [review, part]);
  const rows = useMemo(() => rowsOf(items, open), [items, open]);

  /** Another library scene for scenes `ns` (a group's: all of them). */
  const changeScene = async (ns: number[], template: string) => {
    if (!review) return;
    setBusy("remap");
    setError(null);
    try {
      const maps = await api.videoImportRemap(review.id, ns, template);
      setDraft((d) => applyMappings(d, maps));
    } catch (e) {
      setError(errorText(e));
    }
    setBusy(null);
  };

  /** The one way a request to Claude starts: the confirmation's Send. */
  const ask = async () => {
    if (!review) return;
    setError(null);
    setBusy("preview");
    try {
      const got = await askModel(api, review.id, draft, (preview) => {
        setBusy(null);
        return new Promise<boolean>((answer) => setConfirm({ preview, answer }));
      });
      setConfirm(null);
      if (got) {
        setModel(got);
        setDraft((d) => withModelResult(d, got.result));
      }
    } catch (e) {
      setConfirm(null);
      setError(errorText(e));
    }
    setBusy(null);
  };
  const answer = (yes: boolean) => {
    if (!confirm) return;
    if (yes) setBusy("model");
    setConfirm(null);
    confirm.answer(yes);
  };

  /** Another part: its first scene or group is selected. */
  const choosePart = (p: number) => {
    if (!review) return;
    setPart(p);
    const first = itemsOf(review, p)[0];
    setSelected(first ? (first.kind === "scene" ? { kind: "scene", n: first.n } : { kind: "group", layout: first.layout }) : null);
  };

  const toName = () => {
    if (!review) return;
    setName(projectName(review, part));
    setError(null);
    setStep("name");
  };

  const create = async () => {
    if (!review) return;
    setBusy("create");
    setError(null);
    try {
      const mappedBy = model?.result.ok ? `${model.result.model} (asked in the app)` : null;
      const made = await api.videoImportCreate({
        review: review.id,
        edits: editsOf(draft),
        part,
        name,
        mappedBy,
        modelRequest: model?.result.ok ? model.preview.message : null,
      });
      void api.videoImportClose(review.id).catch(() => undefined);
      onOpenProject(made.project.dir);
    } catch (e) {
      setError(errorText(e));
      setBusy(null);
    }
  };

  const running = step === "analysing" || busy === "model" || busy === "create";
  const title = review && step !== "intro" ? `Import “${review.source}”` : started && step === "analysing" ? `Analysing “${started.source}”` : "Import a video";

  return (
    <Modal title={title} onClose={close} dismissible={!running && !confirm} size={step === "review" ? "xwide" : "wide"}>
      {step === "intro" && (
        <div className="st-form" data-import-intro>
          <p className="st-import-lede">
            Vimmer reads a finished video’s structure — its shots, layouts, text, pacing and narration — and rebuilds it as a new project with Vimmer’s own scenes. The video’s
            pictures and sound are not copied.
          </p>
          <ul className="st-import-points dim">
            <li>The analysis runs on this computer and is free: nothing is sent anywhere.</li>
            <li>You check every scene before the project is made, and can change, rewrite or drop it.</li>
            <li>A video longer than 10 minutes is made in parts; each part becomes its own project.</li>
          </ul>
          {error && (
            <div className="st-result bad" role="alert" style={{ whiteSpace: "pre-wrap" }}>
              <div>{error}</div>
            </div>
          )}
          <div className="st-modal-foot">
            <span className="spacer" />
            <button className="btn ghost" onClick={close}>
              Cancel
            </button>
            <button className="btn primary" data-autofocus data-import-choose onClick={() => void choose()}>
              Choose a video…
            </button>
          </div>
        </div>
      )}

      {step === "analysing" && (
        <div className="st-form" data-import-progress>
          <div className="dim">
            {started?.cached
              ? "This video was analysed before: opening it."
              : started && started.estimateMs >= 60_000
                ? `A ${clock(started.durationMs)} video takes about ${Math.round(started.estimateMs / 60_000)} minute${Math.round(started.estimateMs / 60_000) === 1 ? "" : "s"} to analyse. It runs on this computer and is free. Keep this window open; you can cancel at any time, and what was analysed is not kept.`
                : "It runs on this computer and is free; a short video takes about half a minute."}
          </div>
          <ul className="st-stages">
            {STAGES.map((s, i) => {
              const state = i < reached ? "done" : i === reached ? "now" : "";
              return (
                <li key={s} className={state} data-import-stage={s}>
                  <span className="st-stage-dot" />
                  <span>{STAGE_LABEL[s]}</span>
                  {state === "now" && progress && progress.stage === s && <span className="st-stage-detail dim">{progress.message}</span>}
                </li>
              );
            })}
          </ul>
          {progress?.total ? (
            <div className="render-bar" aria-label="Progress">
              <span
                style={{
                  width: `${Math.min(100, Math.round((100 * (progress.done ?? 0)) / progress.total))}%`,
                }}
              />
            </div>
          ) : (
            <div className="render-bar indeterminate">
              <span />
            </div>
          )}
          <div className="st-modal-foot">
            <span className="dim mono">
              {clock(elapsed * 1000)}
              {started && started.estimateMs > 0 ? ` of about ${clock(started.estimateMs)}` : ""}
            </span>
            <span className="dim">{cancelling ? "Stopping…" : ""}</span>
            <span className="spacer" />
            <button className="btn" disabled={cancelling} onClick={() => void cancel()} data-import-cancel>
              Cancel
            </button>
          </div>
        </div>
      )}

      {step === "review" && review && !confirm && (
        <div className="st-import">
          <div className="st-import-bar">
            <span className="st-summary">
              <span>{clock(review.durationMs)}</span>
              <span>{review.orientation === "portrait" ? "Portrait 9:16" : "Landscape 16:9"}</span>
              <span>{review.scenes.length} scenes</span>
              {review.layouts.length > 0 && (
                <span>
                  {review.layouts.length} shared layout
                  {review.layouts.length === 1 ? "" : "s"}
                </span>
              )}
              {review.cached && <span>analysed before</span>}
            </span>
            {review.parts.length > 1 && (
              <label className="st-import-part">
                <select value={part} data-import-part onChange={(e) => choosePart(Number(e.target.value))}>
                  {review.parts.map((p) => (
                    <option key={p.part} value={p.part}>
                      {partLabel(p, review.parts.length)}
                    </option>
                  ))}
                </select>
              </label>
            )}
          </div>
          {review.parts.length > 1 && (
            <div className="st-import-note" data-import-parts-note>
              This video is longer than a Vimmer video (10 minutes), so it is made in {review.parts.length} parts. Each part becomes its own project; import the video again to make
              another part (the analysis is kept, so it opens at once).
            </div>
          )}
          {(review.textReason || review.speechReason) && (
            <div className="st-import-note warn">
              {review.textReason && <div>Text on screen was not read: {review.textReason}</div>}
              {review.speechReason && <div>Speech was not recognized: {review.speechReason}</div>}
            </div>
          )}
          <div className="st-import-main">
            <SceneList
              key={part}
              rows={rows}
              review={review}
              draft={draft}
              selected={selected}
              libOf={libOf}
              onSelect={setSelected}
              onToggle={(layout) =>
                setOpen((o) => {
                  const next = new Set(o);
                  if (next.has(layout)) next.delete(layout);
                  else next.add(layout);
                  return next;
                })
              }
            />
            <div className="st-import-detail">
              {selected?.kind === "scene" && sceneOf(selected.n) && draft.scenes[selected.n] ? (
                <SceneDetail
                  key={selected.n}
                  review={review}
                  n={selected.n}
                  draft={draft}
                  libOf={libOf}
                  busy={busy !== null}
                  onScene={(t) => void changeScene([selected.n], t)}
                  onValue={(slot, v) => setDraft((d) => setValue(d, selected.n, slot, v))}
                  onSpeech={(v) => setDraft((d) => setSpeech(d, selected.n, v))}
                  onDrop={() => setDraft((d) => toggleDropped(d, [selected.n]))}
                />
              ) : selected?.kind === "group" ? (
                <GroupDetail
                  review={review}
                  layout={selected.layout}
                  scenes={(items.find((i) => i.kind === "group" && i.layout === selected.layout) as { scenes: number[] } | undefined)?.scenes ?? []}
                  draft={draft}
                  libOf={libOf}
                  busy={busy !== null}
                  open={open.has(selected.layout)}
                  onScene={(ns, t) => void changeScene(ns, t)}
                  onDrop={(ns) => setDraft((d) => toggleDropped(d, ns))}
                  onOpen={() => setOpen((o) => new Set(o).add(selected.layout))}
                />
              ) : (
                <div className="dim st-import-empty">Choose a scene on the left.</div>
              )}
            </div>
          </div>
          {model && <ModelOutcome result={model.result} onDismiss={() => setModel(null)} />}
          {error && (
            <div className="st-import-note bad" role="alert">
              {error}
            </div>
          )}
          <div className="st-modal-foot">
            <button
              className="btn ghost"
              disabled={busy !== null}
              onClick={() => void ask()}
              data-import-ask
              title="Shows the exact text that would be sent, and its cost, before anything is sent"
            >
              {busy === "preview" ? "Preparing…" : busy === "model" ? "The AI is mapping…" : "Ask the AI to map the scenes…"}
            </button>
            {busy === "model" && (
              <button className="btn ghost small" onClick={() => void cancel()}>
                Stop
              </button>
            )}
            <span className="spacer" />
            <PartFacts review={review} draft={draft} part={part} />
            <button className="btn ghost" disabled={busy !== null} onClick={close}>
              Cancel
            </button>
            <button className="btn primary" disabled={busy !== null || partSummary(review, draft, part).kept === 0} onClick={toName} data-import-next>
              Create project…
            </button>
          </div>
        </div>
      )}

      {step === "review" && review && confirm && <ModelConfirm preview={confirm.preview} onAnswer={answer} />}

      {step === "name" && review && (
        <form
          className="st-form"
          data-import-name
          onSubmit={(e) => {
            e.preventDefault();
            void create();
          }}
        >
          <label className="field">
            <span className="field-label">Name</span>
            <input data-autofocus value={name} placeholder={projectName(review, part)} onChange={(e) => setName(e.target.value)} />
          </label>
          <div className="dim">
            {(() => {
              const s = partSummary(review, draft, part);
              return `${s.kept} scene${s.kept === 1 ? "" : "s"}${s.dropped ? ` (${s.dropped} dropped)` : ""}, about ${clock(s.durationMs)}. `;
            })()}
            {review.parts.length > 1 ? `This is part ${part} of ${review.parts.length}; it becomes a project of its own. ` : ""}
            The project goes into your projects folder and opens in the editor; the analysis and the mapping are kept in its source folder.
          </div>
          {error && (
            <div className="st-result bad" role="alert" style={{ whiteSpace: "pre-wrap" }}>
              <div>{error}</div>
            </div>
          )}
          <div className="st-modal-foot">
            <span className="spacer" />
            <button type="button" className="btn ghost" disabled={busy === "create"} onClick={() => setStep("review")}>
              Back
            </button>
            <button type="submit" className="btn primary" disabled={busy === "create"} data-import-create>
              {busy === "create" ? "Creating…" : "Create project"}
            </button>
          </div>
        </form>
      )}
    </Modal>
  );
};

const PartFacts = ({ review, draft, part }: { review: ImportReview; draft: Draft; part: number }) => {
  const s = partSummary(review, draft, part);
  return (
    <span className="dim" data-import-facts>
      {s.kept} scene{s.kept === 1 ? "" : "s"} · {clock(s.durationMs)}
      {s.dropped ? ` · ${s.dropped} dropped` : ""}
    </span>
  );
};

// ---- The list ----

type ListProps = {
  rows: Row[];
  review: ImportReview;
  draft: Draft;
  selected: Selected | null;
  libOf: (id: string) => ImportLibraryScene | undefined;
  onSelect: (s: Selected) => void;
  onToggle: (layout: string) => void;
};

/** Fixed-height rows; only those in view are drawn (a 35-minute video has 165 cards). */
const SceneList = ({ rows, review, draft, selected, libOf, onSelect, onToggle }: ListProps) => {
  const api = useStudioApi();
  const box = useRef<HTMLDivElement>(null);
  const [top, setTop] = useState(0);
  const [height, setHeight] = useState(480);
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const measure = () => setHeight(el.clientHeight || 480);
    measure();
    const ro = typeof ResizeObserver !== "undefined" ? new ResizeObserver(measure) : null;
    ro?.observe(el);
    return () => ro?.disconnect();
  }, []);
  const { start, end } = windowOf(top, height, ROW_H, rows.length);
  const isSel = (r: Row) => (r.kind === "scene" ? selected?.kind === "scene" && selected.n === r.n : selected?.kind === "group" && selected.layout === r.layout);
  return (
    <div className="st-import-list" ref={box} onScroll={(e) => setTop(e.currentTarget.scrollTop)} role="listbox" aria-label="Scenes" data-import-list>
      <div style={{ height: rows.length * ROW_H, position: "relative" }}>
        {rows.slice(start, end).map((r, k) => {
          const i = start + k;
          const style = { top: i * ROW_H, height: ROW_H };
          if (r.kind === "group") {
            const first = review.scenes.find((s) => s.n === r.scenes[0]);
            const d = draft.scenes[r.scenes[0]];
            const dropped = r.scenes.filter((n) => draft.scenes[n]?.dropped).length;
            const templates = new Set(r.scenes.map((n) => draft.scenes[n]?.template));
            const flags = groupFlags(review, draft, r.scenes, libOf);
            return (
              <div
                key={`g-${r.layout}`}
                className={`st-import-row group${isSel(r) ? " on" : ""}${dropped === r.scenes.length ? " dropped" : ""}`}
                style={style}
                role="option"
                aria-selected={isSel(r)}
                data-import-group={r.layout}
                onClick={() => onSelect({ kind: "group", layout: r.layout })}
              >
                <button
                  className="st-import-twist"
                  aria-label={r.open ? "Hide the scenes" : "Show the scenes"}
                  onClick={(e) => {
                    e.stopPropagation();
                    onToggle(r.layout);
                  }}
                >
                  {r.open ? "▾" : "▸"}
                </button>
                <Frame src={first?.frame ?? null} api={api} portrait={review.orientation === "portrait"} />
                <div className="st-import-row-text">
                  <div className="st-import-row-title">
                    Layout {r.layout} · {r.scenes.length} scenes
                  </div>
                  <div className="dim st-import-row-sub">
                    {templates.size === 1 ? (libOf(d?.template ?? "")?.name ?? d?.template) : `${templates.size} library scenes`}
                    {dropped ? ` · ${dropped} dropped` : ""}
                    {flags.map((f) => (
                      <span key={f.kind} className={`st-import-chip ${f.kind}`}>
                        {FLAG_LABEL[f.kind]} {f.count}
                      </span>
                    ))}
                  </div>
                </div>
              </div>
            );
          }
          const scene = review.scenes.find((s) => s.n === r.n);
          const d = draft.scenes[r.n];
          if (!scene || !d) return null;
          const flags = flagsOf(scene, d, libOf(d.template));
          const kinds = [...new Set(flags.map((f) => f.kind))];
          return (
            <div
              key={`s-${r.n}`}
              className={`st-import-row${r.member ? " member" : ""}${isSel(r) ? " on" : ""}${d.dropped ? " dropped" : ""}`}
              style={style}
              role="option"
              aria-selected={isSel(r)}
              data-import-scene={r.n}
              onClick={() => onSelect({ kind: "scene", n: r.n })}
            >
              <span className="st-import-n mono">{r.n}</span>
              <Frame src={scene.frame} api={api} portrait={review.orientation === "portrait"} />
              <div className="st-import-row-text">
                <div className="st-import-row-title">{headline(d, scene)}</div>
                <div className="dim st-import-row-sub">
                  {d.dropped ? "dropped" : (libOf(d.template)?.name ?? d.template)} · {seconds(scene.durationMs)}
                  {scene.steps.length >= 2 ? ` · ${scene.steps.length} rows in turn` : ""}
                  {kinds.map((k) => (
                    <span key={k} className={`st-import-chip ${k}`}>
                      {FLAG_LABEL[k]}
                    </span>
                  ))}
                </div>
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
};

const Frame = ({ src, api, portrait, large }: { src: string | null; api: ReturnType<typeof useStudioApi>; portrait: boolean; large?: boolean }) => {
  const [broken, setBroken] = useState(false);
  const cls = `st-import-frame${portrait ? " portrait" : ""}${large ? " large" : ""}`;
  if (!src || broken) return <span className={`${cls} none`}>{large ? "No frame" : ""}</span>;
  return <img className={cls} src={api.fileUrl(src)} alt="" loading="lazy" draggable={false} onError={() => setBroken(true)} />;
};

// ---- The detail of one scene, or of a group ----

const ScenePicker = ({ review, value, onChange, disabled, mixed }: { review: ImportReview; value: string; onChange: (id: string) => void; disabled: boolean; mixed?: boolean }) => {
  const cats = useMemo(() => {
    const m = new Map<string, ImportLibraryScene[]>();
    for (const l of review.library) m.set(l.category, [...(m.get(l.category) ?? []), l]);
    return [...m];
  }, [review]);
  return (
    <select value={mixed ? "" : value} disabled={disabled} onChange={(e) => e.target.value && onChange(e.target.value)} data-import-template aria-label="Library scene">
      {mixed && <option value="">Several — choose one for all</option>}
      {cats.map(([cat, list]) => (
        <optgroup key={cat} label={cat}>
          {list.map((l) => (
            <option key={l.id} value={l.id}>
              {l.name}
            </option>
          ))}
        </optgroup>
      ))}
    </select>
  );
};

type SceneProps = {
  review: ImportReview;
  n: number;
  draft: Draft;
  libOf: (id: string) => ImportLibraryScene | undefined;
  busy: boolean;
  onScene: (template: string) => void;
  onValue: (slot: string, v: string) => void;
  onSpeech: (v: string | null) => void;
  onDrop: () => void;
};

const SceneDetail = ({ review, n, draft, libOf, busy, onScene, onValue, onSpeech, onDrop }: SceneProps) => {
  const api = useStudioApi();
  const scene = review.scenes.find((s) => s.n === n)!;
  const d = draft.scenes[n];
  const l = libOf(d.template);
  const flags = flagsOf(scene, d, l);
  const portrait = review.orientation === "portrait";
  const grouped = scene.layout !== null && scene.steps.length < 2 && review.scenes.filter((s) => s.layout === scene.layout && s.steps.length < 2).length >= 2;
  return (
    <div className={`st-import-scene${d.dropped ? " dropped" : ""}`} data-import-detail={n}>
      <div className="st-import-pair">
        <figure>
          <Frame src={scene.frame} api={api} portrait={portrait} large />
          <figcaption className="dim">
            In the video · {clock(scene.startMs)} · {seconds(scene.durationMs)} · {scene.starts === "start" ? "first shot" : `starts with a ${scene.starts}`}
          </figcaption>
        </figure>
        <span className="st-import-arrow" aria-hidden>
          →
        </span>
        <figure>
          {l?.thumb ? (
            <img className={`st-import-frame large${portrait ? " portrait" : ""}`} src={api.fileUrl(l.thumb)} alt="" draggable={false} />
          ) : (
            <span className="st-import-frame large none">No picture</span>
          )}
          <figcaption className="dim">Becomes (the library’s look; your text below)</figcaption>
        </figure>
      </div>
      <div className="st-row">
        <div className="field">
          <span className="field-label">
            Library scene
            {grouped && <span className="suffix dim">only this scene; the layout’s group changes all</span>}
          </span>
          <ScenePicker review={review} value={d.template} onChange={onScene} disabled={busy || d.dropped} />
        </div>
        <button className={`btn${d.dropped ? " primary" : ""}`} onClick={onDrop} data-import-drop>
          {d.dropped ? "Keep this scene" : "Drop this scene"}
        </button>
      </div>
      {l?.summary && <div className="dim st-hint">{l.summary}</div>}
      {flags.length > 0 && (
        <ul className="st-import-flags" data-import-flags>
          {flags.map((f, i) => (
            <li key={i} className={f.kind}>
              {f.text}
            </li>
          ))}
        </ul>
      )}
      {(l?.slots ?? []).map((slot) => {
        const v = typeof d.values[slot.id] === "string" ? (d.values[slot.id] as string) : "";
        const long = (slot.max ?? 0) > 60;
        return (
          <label key={slot.id} className="field">
            <span className="field-label">
              {slot.label}
              {!slot.required && <span className="dim"> · optional</span>}
              {slot.max !== null && <span className={`suffix mono${[...v].length > slot.max ? " bad" : " dim"}`}>{`${[...v].length}/${slot.max}`}</span>}
            </span>
            {long ? (
              <textarea rows={2} value={v} disabled={d.dropped} onChange={(e) => onValue(slot.id, e.target.value)} data-import-slot={slot.id} />
            ) : (
              <input value={v} disabled={d.dropped} onChange={(e) => onValue(slot.id, e.target.value)} data-import-slot={slot.id} />
            )}
          </label>
        );
      })}
      <label className="field">
        <span className="field-label">
          Narration
          {d.speech === null ? (
            <span className="suffix dim">not known</span>
          ) : (
            <span className="suffix">
              <button type="button" className="btn ghost small" disabled={d.dropped} onClick={() => onSpeech(null)}>
                No narration
              </button>
            </span>
          )}
        </span>
        <textarea
          rows={3}
          value={d.speech ?? ""}
          placeholder={d.speech === null ? "What is said was not recognized. Write a narration, or leave it empty." : "Nothing is said in this scene."}
          disabled={d.dropped || !l?.spoken}
          onChange={(e) => onSpeech(e.target.value)}
          data-import-speech
        />
        {!l?.spoken && <span className="dim st-hint">This library scene has no narration.</span>}
        {scene.speechNotes.length > 0 && <span className="dim st-hint">{scene.speechNotes.join(" · ")}</span>}
      </label>
      {scene.steps.length > 0 && (
        <div className="field">
          <span className="field-label">Rows in turn ({scene.steps.length})</span>
          <ol className="st-import-steps">
            {scene.steps.map((st, i) => (
              <li key={i}>
                <span className="mono dim">
                  {seconds(st.startMs)}–{seconds(st.endMs)}
                </span>{" "}
                {st.text.join(" ")}
                {st.speech && <span className="dim"> — “{st.speech}”</span>}
              </li>
            ))}
          </ol>
          <span className="dim st-hint">Each row lights up when the video lit it (on the video’s clock).</span>
        </div>
      )}
      {scene.texts.length > 0 && (
        <details className="st-import-read">
          <summary className="dim">What the analysis read ({scene.texts.length})</summary>
          <ul>
            {scene.texts.map((t, i) => (
              <li key={i}>
                <span className="dim">{t.role}</span> {t.text}
              </li>
            ))}
          </ul>
        </details>
      )}
    </div>
  );
};

type GroupProps = {
  review: ImportReview;
  layout: string;
  scenes: number[];
  draft: Draft;
  libOf: (id: string) => ImportLibraryScene | undefined;
  busy: boolean;
  open: boolean;
  onScene: (ns: number[], template: string) => void;
  onDrop: (ns: number[]) => void;
  onOpen: () => void;
};

const GroupDetail = ({ review, layout, scenes, draft, libOf, busy, open, onScene, onDrop, onOpen }: GroupProps) => {
  const api = useStudioApi();
  const first = review.scenes.find((s) => s.n === scenes[0]);
  const templates = [...new Set(scenes.map((n) => draft.scenes[n]?.template))];
  const l = libOf(templates[0] ?? "");
  const dropped = scenes.filter((n) => draft.scenes[n]?.dropped).length;
  const flags = groupFlags(review, draft, scenes, libOf);
  const portrait = review.orientation === "portrait";
  const total = scenes.reduce((t, n) => t + (review.scenes.find((s) => s.n === n)?.durationMs ?? 0), 0);
  const slots = review.layouts.find((x) => x.id === layout)?.slots ?? [];
  return (
    <div className="st-import-scene" data-import-group-detail={layout}>
      <div className="st-import-pair">
        <figure>
          <Frame src={first?.frame ?? null} api={api} portrait={portrait} large />
          <figcaption className="dim">
            In the video · scene {scenes[0]}, the first of {scenes.length}
          </figcaption>
        </figure>
        <span className="st-import-arrow" aria-hidden>
          →
        </span>
        <figure>
          {l?.thumb ? (
            <img className={`st-import-frame large${portrait ? " portrait" : ""}`} src={api.fileUrl(l.thumb)} alt="" draggable={false} />
          ) : (
            <span className="st-import-frame large none">No picture</span>
          )}
          <figcaption className="dim">Becomes (one scene master; each card keeps its own text)</figcaption>
        </figure>
      </div>
      <p className="st-import-lede small">
        Layout {layout}: {scenes.length} scenes ({clock(total)}) that look the same in the video, with different text
        {slots.length ? ` (${slots.join(", ")})` : ""}. They become one scene master and its instances, so the design is changed once for all of them.
      </p>
      <div className="st-row">
        <div className="field">
          <span className="field-label">Library scene for all {scenes.length}</span>
          <ScenePicker review={review} value={templates[0] ?? ""} mixed={templates.length > 1} onChange={(t) => onScene(scenes, t)} disabled={busy} />
        </div>
        <button className={`btn${dropped === scenes.length ? " primary" : ""}`} onClick={() => onDrop(scenes)} data-import-drop-group>
          {dropped === scenes.length ? "Keep all" : `Drop all ${scenes.length}`}
        </button>
      </div>
      {l?.summary && <div className="dim st-hint">{l.summary}</div>}
      {dropped > 0 && dropped < scenes.length && <div className="dim">{dropped} of these scenes are dropped.</div>}
      {flags.length > 0 && (
        <ul className="st-import-flags">
          {flags.map((f) => (
            <li key={f.kind} className={f.kind}>
              {f.count} of {scenes.length}: {FLAG_LABEL[f.kind]}
            </li>
          ))}
        </ul>
      )}
      <div className="st-row">
        <span className="dim">To change one card’s text or narration, open the group and choose the card.</span>
        {!open && (
          <button className="btn ghost small" onClick={onOpen} data-import-open-group>
            Show the {scenes.length} scenes
          </button>
        )}
      </div>
    </div>
  );
};

// ---- Claude ----

const ModelConfirm = ({ preview, onAnswer }: { preview: ImportModelPreview; onAnswer: (yes: boolean) => void }) => {
  // Cancel is the default: focused (Enter answers it) and Escape means it too.
  const other = useOtherAi();
  const cancel = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    cancel.current?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        onAnswer(false);
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [onAnswer]);
  return (
    <div className="st-form st-import-confirm" data-import-confirm>
      <div className="st-confirm">
        {!other && <div className="st-confirm-cost">{formatUsd(preview.usd)}</div>}
        <div>
          <div className="st-confirm-title">Send this text to {other ? `${other.model} (${other.service})` : `Claude (${preview.model})`}?</div>
          <div className="dim">
            The AI suggests a library scene and the text of its fields for {preview.units} part{preview.units === 1 ? "" : "s"} of the video ({preview.scenes} scenes). Only the
            text below is sent, with Vimmer’s fixed instructions: no pictures, no files, no paths. About {preview.inputTokens.toLocaleString()} input +{" "}
            {preview.outputTokens.toLocaleString()} output tokens{other ? "" : `, about ${formatUsd(preview.usd)}, paid with your Anthropic API key`} (a second try for turned-down suggestions costs about as
            much again).{other ? ` ${chargedBy(other)}.` : ""} Suggestions that do not fit are turned down; the rest of the mapping stays as it is.
          </div>
        </div>
      </div>
      {!preview.keyPresent && (
        <div className="st-result bad" role="alert" data-import-no-key>
          <div>{preview.noKeyMessage ?? "No Anthropic API key is set."}</div>
          {!other && <div className="dim">{NO_KEY_HELP}</div>}
        </div>
      )}
      <pre className="st-import-message" data-import-message tabIndex={0}>
        {preview.message}
      </pre>
      <div className="st-modal-foot">
        <span className="dim">Nothing has been sent.</span>
        <span className="spacer" />
        <button className="btn" disabled={!preview.keyPresent} onClick={() => onAnswer(true)} data-import-send>
          {other ? "Send" : `Send for about ${formatUsd(preview.usd)}`}
        </button>
        <button ref={cancel} className="btn primary" data-autofocus onClick={() => onAnswer(false)} data-import-confirm-cancel>
          Cancel
        </button>
      </div>
    </div>
  );
};

const ModelOutcome = ({ result, onDismiss }: { result: ImportModelResult; onDismiss: () => void }) => (
  <div className={`st-import-note ${result.ok ? "ok" : "bad"}`} data-import-model-result role="status">
    <div className="st-row">
      <strong>
        {result.ok
          ? `The AI mapped the scenes: ${result.changed.length} changed to another library scene, ${result.refilled.length} refilled.${result.usd > 0 ? ` Actual cost ${formatUsd(result.usd)}.` : ""}`
          : `The AI’s mapping did not work: ${result.error ?? "no usable answer"}. The mapping you had is kept.`}
      </strong>
      <span className="spacer" />
      <button className="btn ghost small" onClick={onDismiss}>
        Dismiss
      </button>
    </div>
    {result.ok && result.changed.length > 0 && <div className="dim">Changed: {result.changed.map((c) => `scene ${c.scene} ${c.from} → ${c.to}`).join(" · ")}</div>}
    {result.rejected.length > 0 && (
      <ul className="st-warnings">
        {result.rejected.map((r, i) => (
          <li key={i}>Turned down: {r}</li>
        ))}
      </ul>
    )}
    {result.missing.length > 0 && <div className="dim">Not answered, kept as they were: {result.missing.join(", ")}</div>}
    {result.errorKind === "no_api_key" && !result.error && <div className="dim">{NO_KEY_HELP}</div>}
  </div>
);
