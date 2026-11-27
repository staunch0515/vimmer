// New project from a template (Home).
//
// A template is a whole video with named places to fill (vimmer-storyboard `template`). The dialog
// opens on a gallery of the templates: a card each (picture, name, format, length, one line, what
// it is good for) and, for the selected one, a larger look (its moving preview when it has one),
// the full description and what there is to fill. Choosing one opens its form: every field shows
// the template's example as its placeholder, and a field left empty takes that example, so
// "Create" with nothing typed gives the sample video. "← Templates" goes back to the gallery; what
// was typed for a template is kept while the dialog is open. A model can write the texts from a
// description: it only fills these fields (it cannot change the video's structure), the cost is
// shown first and nothing is sent before the user confirms it; what it writes lands in the form.
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { errorText, useStudioApi } from "./api";
import { cardHue } from "./format";
import { Modal } from "./Modal";
import {
  type Draft,
  type FormatFilter,
  draftOf,
  factsOf,
  fillSummary,
  filterByFormat,
  formatLabel,
  hasDraft,
  lengthLabel,
  moveInGrid,
  showFormatFilter,
  slotProblem,
  summaryOf,
  typedValues,
  withDraft,
} from "./templateForm";
import type { Lang, TemplateFillEstimate, TemplateInfo, TemplateValues } from "./types";

const MODELS: [string, string][] = [
  ["claude-sonnet-5-5", "Sonnet 5.5"],
  ["claude-opus-5-5", "Opus 5.5"],
  ["claude-haiku-5-5", "Haiku 5.5"],
];
const MAX_DESCRIPTION = 4000;

const usd = (n: number): string => (n < 0.01 ? "under $0.01" : `about $${n.toFixed(2)}`);

const reducedMotion = () => typeof window !== "undefined" && !!window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;

type Props = {
  onClose: () => void;
  /** Makes the project and opens it. Throws with the shell's message when a value does not fit. */
  onCreate: (templateId: string, name: string, values: TemplateValues) => Promise<void>;
};

export const TemplateDialog = ({ onClose, onCreate }: Props) => {
  const api = useStudioApi();
  const [templates, setTemplates] = useState<TemplateInfo[] | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  /** The card highlighted in the gallery. */
  const [selected, setSelected] = useState<string | null>(null);
  /** The template whose form is open. */
  const [chosen, setChosen] = useState<TemplateInfo | null>(null);
  const [drafts, setDrafts] = useState<Record<string, Draft>>({});

  useEffect(() => {
    api
      .listTemplates()
      .then((list) => {
        setTemplates(list);
        setSelected((s) => s ?? list[0]?.id ?? null);
      })
      .catch((e) => {
        setTemplates([]);
        setLoadError(errorText(e));
      });
  }, [api]);

  if (!chosen) {
    return (
      <Gallery
        templates={templates}
        error={loadError}
        selected={selected}
        drafts={drafts}
        onSelect={setSelected}
        onUse={setChosen}
        onClose={onClose}
      />
    );
  }
  return (
    <TemplateForm
      key={chosen.id}
      template={chosen}
      draft={draftOf(drafts, chosen.id)}
      onDraft={(patch) => setDrafts((d) => withDraft(d, chosen.id, patch))}
      onBack={() => {
        setSelected(chosen.id);
        setChosen(null);
      }}
      onClose={onClose}
      onCreate={onCreate}
    />
  );
};

// ---------------------------------------------------------------------------------------------
// The gallery

/** A template's picture: its thumbnail, else a title card in its own color. Portrait pictures sit
 *  on a blurred copy of themselves so every card has the same shape. */
const TemplatePicture = ({ t, large }: { t: TemplateInfo; large?: boolean }) => {
  const api = useStudioApi();
  const [broken, setBroken] = useState(false);
  const [videoBroken, setVideoBroken] = useState(false);
  const thumb = t.thumb && !broken ? api.fileUrl(t.thumb) : null;
  const preview = large && t.preview && !videoBroken && !reducedMotion() ? api.fileUrl(t.preview) : null;
  if (!thumb && !preview) {
    const hue = cardHue(t.name);
    return (
      <span className="st-tpic-card" style={{ background: `linear-gradient(135deg, hsl(${hue} 45% 22%), hsl(${(hue + 40) % 360} 50% 12%))` }}>
        <span>{t.name}</span>
      </span>
    );
  }
  return (
    <>
      {t.orientation === "portrait" && thumb && <img className="st-tpic-blur" src={thumb} alt="" aria-hidden draggable={false} />}
      {preview ? (
        <video
          key={preview}
          className="st-tpic-img"
          src={preview}
          poster={thumb ?? undefined}
          muted
          loop
          autoPlay
          playsInline
          aria-label={`A short look at ${t.name}`}
          onError={() => setVideoBroken(true)}
          data-template-preview
        />
      ) : (
        <img className="st-tpic-img" src={thumb!} alt="" draggable={false} onError={() => setBroken(true)} />
      )}
    </>
  );
};

type GalleryProps = {
  templates: TemplateInfo[] | null;
  error: string | null;
  selected: string | null;
  drafts: Record<string, Draft>;
  onSelect: (id: string) => void;
  onUse: (t: TemplateInfo) => void;
  onClose: () => void;
};

const Gallery = ({ templates, error, selected, drafts, onSelect, onUse, onClose }: GalleryProps) => {
  const [filter, setFilter] = useState<FormatFilter>("all");
  const grid = useRef<HTMLDivElement>(null);
  const all = templates ?? [];
  const withFilter = showFormatFilter(all);
  const shown = withFilter ? filterByFormat(all, filter) : all;
  const current = shown.find((t) => t.id === selected) ?? shown[0] ?? null;

  // The selected card has the focus, so arrows and Enter work at once.
  const focusCard = (id: string) => grid.current?.querySelector<HTMLElement>(`[data-template="${CSS.escape(id)}"]`)?.focus();
  const loaded = templates !== null;
  useLayoutEffect(() => {
    if (loaded && current) focusCard(current.id);
    // Only when the list arrives or the filter changes; clicks focus their card themselves.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [loaded, filter]);

  const columns = () => {
    const g = grid.current;
    if (!g) return 1;
    return getComputedStyle(g).gridTemplateColumns.split(" ").filter(Boolean).length || 1;
  };
  const onKey = (e: React.KeyboardEvent) => {
    if (!current) return;
    if (e.key === "Enter") {
      e.preventDefault();
      onUse(current);
      return;
    }
    const index = shown.findIndex((t) => t.id === current.id);
    const next = moveInGrid(index, e.key, columns(), shown.length);
    if (next !== index && next >= 0) {
      e.preventDefault();
      onSelect(shown[next].id);
      focusCard(shown[next].id);
    }
  };

  return (
    <Modal key="gallery" title="New from a template" onClose={onClose} size="xwide">
      <div className="st-gallery" data-template-gallery>
        <div className="st-gallery-main">
          <div className="st-gallery-intro">
            <p className="dim">
              Each template is a whole video with sample words and pictures. Pick one, put in your own, and change anything later in the editor.
            </p>
            {withFilter && (
              <div className="st-seg" role="group" aria-label="Format">
                {(["all", "16:9", "9:16"] as FormatFilter[]).map((f) => (
                  <button key={f} className={`st-seg-btn${filter === f ? " on" : ""}`} aria-pressed={filter === f} onClick={() => setFilter(f)}>
                    {f === "all" ? "All" : f}
                  </button>
                ))}
              </div>
            )}
          </div>
          {templates === null && <p className="dim">Loading templates…</p>}
          {templates?.length === 0 && !error && <p className="dim">No templates found.</p>}
          {error && <div className="st-inline bad" role="alert">{error}</div>}
          {templates !== null && all.length > 0 && shown.length === 0 && <p className="dim">No {filter} templates.</p>}
          <div className="st-tgrid" ref={grid} role="listbox" aria-label="Templates" onKeyDown={onKey}>
            {shown.map((t) => {
              const on = current?.id === t.id;
              return (
                <button
                  key={t.id}
                  type="button"
                  role="option"
                  aria-selected={on}
                  tabIndex={on ? 0 : -1}
                  data-autofocus={on ? "" : undefined}
                  className={`st-tcard${on ? " on" : ""}`}
                  onClick={() => onSelect(t.id)}
                  onDoubleClick={() => onUse(t)}
                  data-template={t.id}
                >
                  <span className="st-tpic">
                    <TemplatePicture t={t} />
                    <span className={`st-tformat ${t.orientation}`} aria-label={`Format ${formatLabel(t)}`}>
                      <i aria-hidden />
                      {formatLabel(t)}
                    </span>
                    <span className="st-duration mono">{lengthLabel(t.durationS)}</span>
                  </span>
                  <span className="st-tcard-body">
                    <span className="st-tcard-name">
                      {t.name}
                      {hasDraft(drafts[t.id]) && <span className="st-tag ok">Started</span>}
                    </span>
                    <span className="st-tcard-line dim">{summaryOf(t)}</span>
                  </span>
                </button>
              );
            })}
          </div>
        </div>
        {current && (
          <aside className="st-tdetail" data-template-detail={current.id} aria-live="polite">
            <div className={`st-tdetail-media ${current.orientation}`}>
              <TemplatePicture key={current.id} t={current} large />
            </div>
            <div className="st-tdetail-text">
              <h3 className="st-tdetail-name">{current.name}</h3>
              <div className="st-tdetail-facts dim">{factsOf(current).join(" · ")}</div>
              <p className="st-tdetail-desc">{current.description}</p>
              {current.goodFor && current.goodFor.length > 0 && (
                <div className="st-tdetail-row">
                  <span className="field-label">Good for</span>
                  <span className="st-tchips">
                    {current.goodFor.map((g) => (
                      <span key={g} className="st-tag">{g}</span>
                    ))}
                  </span>
                </div>
              )}
              <div className="st-tdetail-row">
                <span className="field-label">You fill in</span>
                <span>{fillSummary(current.slots)}</span>
              </div>
            </div>
          </aside>
        )}
      </div>
      <div className="st-modal-foot">
        <span className="dim st-gallery-hint">Double-click a template or press Enter to start with it.</span>
        <span className="spacer" />
        <button type="button" className="btn ghost" onClick={onClose}>
          Cancel
        </button>
        <button type="button" className="btn primary" disabled={!current} onClick={() => current && onUse(current)} data-template-use>
          {current ? `Use ${current.name}` : "Use this template"}
        </button>
      </div>
    </Modal>
  );
};

// ---------------------------------------------------------------------------------------------
// The form

type FormProps = {
  template: TemplateInfo;
  draft: Draft;
  onDraft: (patch: Partial<Draft>) => void;
  onBack: () => void;
  onClose: () => void;
  onCreate: Props["onCreate"];
};

const TemplateForm = ({ template: chosen, draft, onDraft, onBack, onClose, onCreate }: FormProps) => {
  const api = useStudioApi();
  const { name, typed, description } = draft;
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // Writing with a model.
  const [language, setLanguage] = useState<Lang>("en");
  const [model, setModel] = useState(MODELS[0][0]);
  const [estimate, setEstimate] = useState<TemplateFillEstimate | null>(null);
  const [ai, setAi] = useState<{ state: "idle" | "estimating" | "writing"; note: string | null; rejected: string[]; problem: string | null }>({
    state: "idle",
    note: null,
    rejected: [],
    problem: null,
  });

  // A changed request needs a new estimate before anything is sent.
  useEffect(() => setEstimate(null), [description, language, model]);

  const shown = useMemo(() => chosen.slots.filter((s) => s.kind !== "image"), [chosen]);
  const images = chosen.slots.filter((s) => s.kind === "image");
  const problems = shown.filter((s) => slotProblem(s, typed[s.id]));

  const create = async () => {
    setBusy(true);
    setError(null);
    try {
      await onCreate(chosen.id, name, typedValues(chosen.slots, typed));
    } catch (e) {
      setError(errorText(e));
    }
    setBusy(false);
  };

  const fillArgs = () => ({ templateId: chosen.id, description: description.trim(), language, model });
  const askEstimate = async () => {
    setAi({ state: "estimating", note: null, rejected: [], problem: null });
    try {
      setEstimate(await api.templateFillEstimate(fillArgs()));
      setAi((a) => ({ ...a, state: "idle" }));
    } catch (e) {
      setAi({ state: "idle", note: null, rejected: [], problem: errorText(e) });
    }
  };
  const write = async () => {
    setAi({ state: "writing", note: null, rejected: [], problem: null });
    try {
      const got = await api.templateFill(fillArgs());
      // What the model wrote goes into the form (over what was there), to be read and changed.
      onDraft({ typed: Object.fromEntries(Object.entries(got.values).map(([k, v]) => [k, String(v)])) });
      setAi({ state: "idle", note: `Filled ${Object.keys(got.values).length} fields for $${got.usd.toFixed(3)}. Read them before you create the project.${got.note ? ` ${got.note}` : ""}`, rejected: got.rejected, problem: null });
      setEstimate(null);
    } catch (e) {
      setAi({ state: "idle", note: null, rejected: [], problem: errorText(e) });
    }
  };

  return (
    <Modal key="form" title={`New from a template: ${chosen.name}`} onClose={onClose} dismissible={!busy && ai.state !== "writing"} size="wide">
      <form
        className="st-form"
        onSubmit={(e) => {
          e.preventDefault();
          void create();
        }}
      >
        <div className="st-tform-head">
          <span className={`st-tpic small ${chosen.orientation}`}>
            <TemplatePicture t={chosen} />
          </span>
          <p className="dim">
            <span className="st-tform-facts">{factsOf(chosen).join(" · ")}</span>
            {chosen.description} Leave a field empty to keep the sample text shown in it; everything can be changed later in the editor.
          </p>
        </div>
        <label className="field">
          <span className="field-label">Project name</span>
          <input data-autofocus data-template-name value={name} placeholder={chosen.name} onChange={(e) => onDraft({ name: e.target.value })} />
        </label>

        <fieldset className="st-template-ai">
          <legend>Write it for me</legend>
          <p className="dim">Describe what the video is about. A model writes the fields below from it; it cannot change the video's structure. Only this description and the template's field list are sent, and only after you confirm the cost.</p>
          <textarea
            data-template-description
            rows={3}
            maxLength={MAX_DESCRIPTION}
            value={description}
            placeholder="What it is about, who it is for, and the facts, names and numbers to use…"
            onChange={(e) => onDraft({ description: e.target.value })}
          />
          <div className="st-row">
            <label className="field st-narrow">
              <span className="field-label">Language</span>
              <select value={language} onChange={(e) => setLanguage(e.target.value as Lang)}>
                <option value="en">English</option>
                <option value="zh">Chinese</option>
                <option value="ja">Japanese</option>
              </select>
            </label>
            <label className="field st-narrow">
              <span className="field-label">Model</span>
              <select value={model} onChange={(e) => setModel(e.target.value)}>
                {MODELS.map(([id, label]) => (
                  <option key={id} value={id}>{label}</option>
                ))}
              </select>
            </label>
            <span className="spacer" />
            {estimate ? (
              <button type="button" className="btn primary" disabled={ai.state !== "idle"} onClick={() => void write()} data-template-write>
                {ai.state === "writing" ? "Writing…" : `Write for ${usd(estimate.usd)}`}
              </button>
            ) : (
              <button type="button" className="btn" disabled={ai.state !== "idle" || description.trim().length < 10} onClick={() => void askEstimate()} data-template-estimate title="Shows the cost; nothing is sent yet">
                {ai.state === "estimating" ? "Estimating…" : "Review cost…"}
              </button>
            )}
          </div>
          {ai.problem && <div className="st-inline bad" role="alert">{ai.problem}</div>}
          {ai.note && <div className="st-inline" data-template-ai-note>{ai.note}</div>}
          {ai.rejected.length > 0 && (
            <div className="st-inline warn" data-template-rejected>
              Not used (the field keeps what it had):
              <ul>
                {ai.rejected.map((r) => (
                  <li key={r}>{r}</li>
                ))}
              </ul>
            </div>
          )}
        </fieldset>

        <div className="st-template-fields">
          {shown.map((slot) => {
            const value = typed[slot.id] ?? "";
            const problem = slotProblem(slot, typed[slot.id]);
            const count = slot.kind === "text" && slot.max ? `${[...value.trim()].length} / ${slot.max}` : null;
            const set = (v: string) => onDraft({ typed: { [slot.id]: v } });
            const long = slot.kind === "text" && (slot.max ?? 0) > 60;
            return (
              <label key={slot.id} className={`field${long ? " wide" : ""}`} data-slot={slot.id}>
                <span className="field-label">
                  {slot.label}
                  {slot.spoken && <span className="dim"> · spoken</span>}
                  {slot.required === false && <span className="dim"> · optional</span>}
                  {value !== "" && count && <span className={problem ? "st-count bad" : "st-count dim"}>{count}</span>}
                </span>
                {slot.kind === "color" ? (
                  <span className="st-color">
                    <input type="color" value={/^#[0-9a-f]{6}$/i.test(value) ? value : String(slot.example)} onChange={(e) => set(e.target.value)} aria-label={slot.label} />
                    <input value={value} placeholder={String(slot.example)} onChange={(e) => set(e.target.value)} />
                  </span>
                ) : long ? (
                  <textarea rows={2} value={value} placeholder={String(slot.example)} title={slot.hint} onChange={(e) => set(e.target.value)} />
                ) : (
                  <input value={value} placeholder={String(slot.example)} title={slot.hint} inputMode={slot.kind === "number" ? "decimal" : undefined} onChange={(e) => set(e.target.value)} />
                )}
                {problem && slot.kind !== "text" && <span className="st-count bad">{problem}</span>}
              </label>
            );
          })}
        </div>
        {images.length > 0 && (
          <p className="dim" data-template-images>
            {images.map((s) => s.label).join(", ")}: the project starts with the template's placeholder{images.length === 1 ? "" : "s"}. Swap in your own in the editor (Assets → the file → Replace file…); every scene that uses it follows.
          </p>
        )}
        {error && <div className="st-inline bad" role="alert">{error}</div>}
        <div className="st-modal-foot">
          <button type="button" className="btn ghost" onClick={onBack} disabled={busy || ai.state === "writing"} data-template-back>
            ← Templates
          </button>
          <span className="spacer" />
          <button type="button" className="btn ghost" onClick={onClose} disabled={busy}>
            Cancel
          </button>
          <button type="submit" className="btn primary" disabled={busy || problems.length > 0 || ai.state === "writing"} data-template-create>
            {busy ? "Creating…" : "Create project"}
          </button>
        </div>
      </form>
    </Modal>
  );
};
