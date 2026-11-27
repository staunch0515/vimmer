// New project from a template (Home).
//
// A template is a whole video with named places to fill (vimmer-storyboard `template`): the
// dialog lists the templates, then shows the chosen one's slots as a form. Every field shows the
// template's example as its placeholder, and a field left empty takes that example, so "Create"
// with nothing typed gives the sample video. A model can write the texts from a description:
// it only fills these fields (it cannot change the video's structure), the cost is shown first
// and nothing is sent before the user confirms it; what it writes lands in the form to review.
import { useEffect, useMemo, useState } from "react";
import { errorText, useStudioApi } from "./api";
import { Modal } from "./Modal";
import { slotProblem, typedValues } from "./templateForm";
import type { Lang, TemplateFillEstimate, TemplateInfo, TemplateValues } from "./types";

const MODELS: [string, string][] = [
  ["claude-sonnet-5-5", "Sonnet 5.5"],
  ["claude-opus-5-5", "Opus 5.5"],
  ["claude-haiku-5-5", "Haiku 5.5"],
];
const MAX_DESCRIPTION = 4000;

const usd = (n: number): string => (n < 0.01 ? "under $0.01" : `about $${n.toFixed(2)}`);

type Props = {
  onClose: () => void;
  /** Makes the project and opens it. Throws with the shell's message when a value does not fit. */
  onCreate: (templateId: string, name: string, values: TemplateValues) => Promise<void>;
};

export const TemplateDialog = ({ onClose, onCreate }: Props) => {
  const api = useStudioApi();
  const [templates, setTemplates] = useState<TemplateInfo[] | null>(null);
  const [chosen, setChosen] = useState<TemplateInfo | null>(null);
  const [name, setName] = useState("");
  const [typed, setTyped] = useState<Record<string, string>>({});
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // Writing with a model.
  const [description, setDescription] = useState("");
  const [language, setLanguage] = useState<Lang>("en");
  const [model, setModel] = useState(MODELS[0][0]);
  const [estimate, setEstimate] = useState<TemplateFillEstimate | null>(null);
  const [ai, setAi] = useState<{ state: "idle" | "estimating" | "writing"; note: string | null; rejected: string[]; problem: string | null }>({
    state: "idle",
    note: null,
    rejected: [],
    problem: null,
  });

  useEffect(() => {
    api
      .listTemplates()
      .then((list) => {
        setTemplates(list);
        if (list.length === 1) setChosen(list[0]);
      })
      .catch((e) => {
        setTemplates([]);
        setError(errorText(e));
      });
  }, [api]);
  // A changed request needs a new estimate before anything is sent.
  useEffect(() => setEstimate(null), [description, language, model, chosen]);

  const shown = useMemo(() => (chosen ? chosen.slots.filter((s) => s.kind !== "image") : []), [chosen]);
  const images = chosen ? chosen.slots.filter((s) => s.kind === "image") : [];
  const problems = shown.filter((s) => slotProblem(s, typed[s.id]));

  const create = async () => {
    if (!chosen) return;
    setBusy(true);
    setError(null);
    try {
      await onCreate(chosen.id, name, typedValues(chosen.slots, typed));
    } catch (e) {
      setError(errorText(e));
    }
    setBusy(false);
  };

  const fillArgs = () => ({ templateId: chosen!.id, description: description.trim(), language, model });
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
      setTyped((t) => ({ ...t, ...Object.fromEntries(Object.entries(got.values).map(([k, v]) => [k, String(v)])) }));
      setAi({ state: "idle", note: `Filled ${Object.keys(got.values).length} fields for $${got.usd.toFixed(3)}. Read them before you create the project.${got.note ? ` ${got.note}` : ""}`, rejected: got.rejected, problem: null });
      setEstimate(null);
    } catch (e) {
      setAi({ state: "idle", note: null, rejected: [], problem: errorText(e) });
    }
  };

  if (!chosen) {
    return (
      <Modal title="New from a template" onClose={onClose}>
        <div className="st-form">
          {templates === null && <p className="dim">Loading…</p>}
          {templates?.length === 0 && !error && <p className="dim">No templates found.</p>}
          {error && <div className="st-inline bad" role="alert">{error}</div>}
          <div className="st-template-list">
            {templates?.map((t) => (
              <button key={t.id} className="st-template" onClick={() => setChosen(t)} data-template={t.id}>
                <strong>{t.name}</strong>
                <span className="dim">about {t.durationS} s · {t.orientation === "portrait" ? "9:16" : "16:9"} · {t.slots.length} things to fill</span>
                <span>{t.description}</span>
              </button>
            ))}
          </div>
        </div>
      </Modal>
    );
  }

  return (
    <Modal title={`New from a template: ${chosen.name}`} onClose={onClose} dismissible={!busy && ai.state !== "writing"} wide>
      <form
        className="st-form"
        onSubmit={(e) => {
          e.preventDefault();
          void create();
        }}
      >
        <p className="dim">{chosen.description} Leave a field empty to keep the sample text shown in it; everything can be changed later in the editor.</p>
        <label className="field">
          <span className="field-label">Project name</span>
          <input data-autofocus data-template-name value={name} placeholder={chosen.name} onChange={(e) => setName(e.target.value)} />
        </label>

        <fieldset className="st-template-ai">
          <legend>Write it for me</legend>
          <p className="dim">Describe what the video is about. A model writes the fields below from it; it cannot change the video's structure. Only this description and the template's field list are sent, and only after you confirm the cost.</p>
          <textarea
            data-template-description
            rows={3}
            maxLength={MAX_DESCRIPTION}
            value={description}
            placeholder="What the product is, who it is for, what it does best, a number you can prove, where to get it…"
            onChange={(e) => setDescription(e.target.value)}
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
            const set = (v: string) => setTyped((t) => ({ ...t, [slot.id]: v }));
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
            {images.map((s) => s.label).join(", ")}: the project starts with the template's placeholder. Swap in your own in the editor (Assets → the file → Replace file…); every scene that uses it follows.
          </p>
        )}
        {error && <div className="st-inline bad" role="alert">{error}</div>}
        <div className="st-modal-foot">
          <button type="button" className="btn ghost" onClick={() => setChosen(null)} disabled={busy || (templates?.length ?? 0) < 2}>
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
