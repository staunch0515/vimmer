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
// The user's own templates (made with "Save as template", or folders copied into "My templates")
// follow the built-in ones under their own heading; they can be renamed, shown in Finder and
// deleted (moved to the Trash, after a confirmation), and are used exactly like the others. A
// folder there that is not a usable template is named with the reason, under the cards.
// Optional, repeated parts ("3 to 5 points") are a section each: the count the video will have,
// each item's fields, Remove and Add within the template's range. Picture and clip fields start as
// the template's placeholders; a file on this computer can be chosen for them (imported when the
// project is made), or swapped afterwards in Assets (Replace file…).
import { chargedBy, useOtherAi } from "../otherAi";
import { OtherModel } from "../components/OtherModel";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { errorText, useStudioApi } from "./api";
import { Modal } from "./Modal";
import { MediaSlotField, SlotField, TemplatePicture } from "./TemplateParts";
import {
  type Draft,
  type FormatFilter,
  addItem,
  canChooseFile,
  countOf,
  draftOf,
  exampleOf,
  formFiles,
  formValues,
  groupMin,
  groupOf,
  groupSummary,
  removeItem,
  slotInUse,
  withModelValues,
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
  withDraft,
} from "./templateForm";
import type { BrokenTemplate, Lang, TemplateFillEstimate, TemplateGroup, TemplateInfo, TemplateSlot, TemplateValues } from "./types";

const MODELS: [string, string][] = [
  ["claude-sonnet-5-5", "Sonnet 5.5"],
  ["claude-opus-5-5", "Opus 5.5"],
  ["claude-haiku-5-5", "Haiku 5.5"],
];
const MAX_DESCRIPTION = 4000;

const usd = (n: number): string => (n < 0.01 ? "under $0.01" : `about $${n.toFixed(2)}`);

type Props = {
  onClose: () => void;
  /** Makes the project and opens it. Throws with the shell's message when a value does not fit.
   *  `files`: slot id to a picture or clip chosen on this computer. */
  onCreate: (templateId: string, name: string, values: TemplateValues, files: Record<string, string>) => Promise<void>;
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
  const [broken, setBroken] = useState<BrokenTemplate[]>([]);
  const [loads, setLoads] = useState(0);

  useEffect(() => {
    api
      .listTemplates()
      .then((list) => {
        // Built-in first, then the user's own (the gallery shows them in two sections).
        const ordered = [...list.filter((t) => !t.mine), ...list.filter((t) => t.mine)];
        setTemplates(ordered);
        setSelected((s) => (s && ordered.some((t) => t.id === s) ? s : ordered[0]?.id ?? null));
      })
      .catch((e) => {
        setTemplates([]);
        setLoadError(errorText(e));
      });
    // A broken folder never breaks the gallery: it is listed apart.
    api.myTemplateProblems().then(setBroken, () => setBroken([]));
  }, [api, loads]);

  if (!chosen) {
    return (
      <Gallery
        templates={templates}
        error={loadError}
        selected={selected}
        drafts={drafts}
        broken={broken}
        onSelect={setSelected}
        onUse={setChosen}
        onChanged={(id) => {
          if (id !== undefined) setSelected(id);
          setLoads((n) => n + 1);
        }}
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

type GalleryProps = {
  templates: TemplateInfo[] | null;
  error: string | null;
  selected: string | null;
  drafts: Record<string, Draft>;
  broken: BrokenTemplate[];
  onSelect: (id: string) => void;
  onUse: (t: TemplateInfo) => void;
  /** A template of the user's was renamed or deleted: the list is read again (`id`: select it). */
  onChanged: (id?: string | null) => void;
  onClose: () => void;
};

const Gallery = ({ templates, error, selected, drafts, broken, onSelect, onUse, onChanged, onClose }: GalleryProps) => {
  const api = useStudioApi();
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
            {shown.map((t, i) => {
              const on = current?.id === t.id;
              const heading =
                t.mine && !shown[i - 1]?.mine ? (
                  <div key="mine-heading" className="st-tsection" role="presentation" data-template-mine-heading>
                    My templates
                    <button type="button" className="btn ghost small" onClick={() => void api.revealMyTemplates().catch(() => undefined)} title="The folder in your projects folder; copy a template folder there to add it">
                      Show folder
                    </button>
                  </div>
                ) : !t.mine && i === 0 && shown.some((x) => x.mine) ? (
                  <div key="builtin-heading" className="st-tsection" role="presentation">Built-in</div>
                ) : null;
              return [
                heading,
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
                      {t.mine && <span className="st-tag" data-template-mine>Mine</span>}
                      {hasDraft(drafts[t.id]) && <span className="st-tag ok">Started</span>}
                    </span>
                    <span className="st-tcard-line dim">{summaryOf(t)}</span>
                  </span>
                </button>,
              ];
            })}
            {broken.length > 0 && (
              <div className="st-inline warn st-tbroken" role="status" data-template-broken>
                {broken.length === 1 ? "A folder in My templates could not be used:" : "Some folders in My templates could not be used:"}
                <ul>
                  {broken.map((b) => (
                    <li key={b.folder}>
                      <b>{b.folder}</b>: {b.why}
                    </li>
                  ))}
                </ul>
              </div>
            )}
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
                <span>{fillSummary(current.slots, current.groups)}</span>
              </div>
              {current.mine && <MineActions key={current.id} t={current} onChanged={onChanged} />}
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

// One of the user's templates: rename, show in Finder, delete (after a confirmation).
const MineActions = ({ t, onChanged }: { t: TemplateInfo; onChanged: (id?: string | null) => void }) => {
  const api = useStudioApi();
  const [mode, setMode] = useState<"idle" | "rename" | "delete">("idle");
  const [name, setName] = useState(t.name);
  const [error, setError] = useState<string | null>(null);
  const run = async (work: () => Promise<void>) => {
    setError(null);
    try {
      await work();
    } catch (e) {
      setError(errorText(e));
    }
  };
  return (
    <div className="st-tdetail-row" data-template-mine-actions>
      <span className="field-label">Your template</span>
      {mode === "rename" ? (
        <form
          className="st-row"
          onSubmit={(e) => {
            e.preventDefault();
            void run(async () => {
              const renamed = await api.renameMyTemplate(t.id, name);
              setMode("idle");
              onChanged(renamed.id);
            });
          }}
        >
          <input autoFocus onFocus={(e) => e.currentTarget.select()} value={name} maxLength={60} onChange={(e) => setName(e.target.value)} aria-label="Template name" data-template-rename-input />
          <button type="submit" className="btn small primary" disabled={!name.trim()} data-template-rename-save>
            Rename
          </button>
          <button type="button" className="btn small ghost" onClick={() => setMode("idle")}>
            Cancel
          </button>
        </form>
      ) : mode === "delete" ? (
        <div className="st-inline warn" role="alert">
          Delete “{t.name}”? Its folder moves to the Trash; projects made from it are not touched.
          <div className="st-row">
            <button type="button" className="btn small danger" onClick={() => void run(async () => (await api.trashMyTemplate(t.id), onChanged(null)))} data-template-delete-confirm>
              Delete
            </button>
            <button type="button" className="btn small ghost" onClick={() => setMode("idle")}>
              Cancel
            </button>
          </div>
        </div>
      ) : (
        <span className="st-row">
          <button type="button" className="btn small" onClick={() => setMode("rename")} data-template-rename>
            Rename…
          </button>
          <button type="button" className="btn small" onClick={() => void run(() => api.revealMyTemplates(t.id))} data-template-reveal>
            Show in Finder
          </button>
          <button type="button" className="btn small ghost danger" onClick={() => setMode("delete")} data-template-delete>
            Delete…
          </button>
        </span>
      )}
      {error && <div className="st-inline bad">{error}</div>}
    </div>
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
  const other = useOtherAi();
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

  const groups = chosen.groups ?? [];
  const problems = chosen.slots.filter((s) => slotInUse(groups, draft, s.id) && slotProblem(s, typed[s.id]));
  const media = chosen.slots.filter((s) => (s.kind === "image" || s.kind === "video") && slotInUse(groups, draft, s.id));
  // The form in the template's order; a group is one section where its first slot is.
  const parts = useMemo(() => {
    const out: ({ slot: TemplateSlot } | { group: TemplateGroup })[] = [];
    for (const slot of chosen.slots) {
      const at = groupOf(chosen.groups, slot.id);
      if (!at) out.push({ slot });
      else if (!out.some((p) => "group" in p && p.group.id === at.group.id)) out.push({ group: at.group });
    }
    return out;
  }, [chosen]);
  const field = (slot: TemplateSlot) =>
    slot.kind === "image" || slot.kind === "video" ? (
      <MediaSlotField
        key={slot.id}
        slot={slot}
        file={draft.files?.[slot.id] ?? null}
        canChoose={canChooseFile(chosen.slots, slot)}
        onChoose={(path) => onDraft({ files: { ...draft.files, [slot.id]: path ?? "" } })}
      />
    ) : (
      <SlotField key={slot.id} slot={slot} value={typed[slot.id] ?? ""} placeholder={exampleOf(slot, groups, draft)} onChange={(v) => onDraft({ typed: { [slot.id]: v } })} />
    );

  const create = async () => {
    setBusy(true);
    setError(null);
    try {
      await onCreate(chosen.id, name, formValues(chosen, draft), formFiles(chosen, draft));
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
      // What the model wrote goes into the form (over what was there), to be read and changed;
      // a group gets the number of items it wrote.
      onDraft(withModelValues(chosen, draft, got.values));
      const filledCount = Object.keys(got.values).filter((k) => !groups.some((g) => g.id === k)).length;
      setAi({ state: "idle", note: `Filled ${filledCount} fields${got.usd > 0 ? ` for $${got.usd.toFixed(3)}` : ""}. Read them before you create the project.${got.note ? ` ${got.note}` : ""}`, rejected: got.rejected, problem: null });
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
              {other ? <OtherModel ai={other} /> : <select value={model} onChange={(e) => setModel(e.target.value)}>
                {MODELS.map(([id, label]) => (
                  <option key={id} value={id}>{label}</option>
                ))}
              </select>}
            </label>
            <span className="spacer" />
            {estimate ? (
              <button type="button" className="btn primary" disabled={ai.state !== "idle"} onClick={() => void write()} data-template-write>
                {ai.state === "writing" ? "Writing…" : other ? `Send to ${other.service}` : `Write for ${usd(estimate.usd)}`}
              </button>
            ) : (
              <button type="button" className="btn" disabled={ai.state !== "idle" || description.trim().length < 10} onClick={() => void askEstimate()} data-template-estimate title={other ? `Nothing is sent yet. ${chargedBy(other)}.` : "Shows the cost; nothing is sent yet"}>
                {ai.state === "estimating" ? "Checking…" : other ? "Continue…" : "Review cost…"}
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
          {parts.map((p) =>
            "slot" in p ? (
              field(p.slot)
            ) : (
              <GroupSection
                key={p.group.id}
                group={p.group}
                count={countOf(p.group, draft)}
                field={(id) => {
                  const slot = chosen.slots.find((s) => s.id === id);
                  return slot ? field(slot) : null;
                }}
                onAdd={() => onDraft(addItem(p.group, draft))}
                onRemove={(k) => onDraft(removeItem(p.group, draft, k))}
              />
            ),
          )}
        </div>
        {media.length > 0 && (
          <p className="dim" data-template-images>
            {media.some((s) => s.kind === "video") ? "Pictures and clips" : "Pictures"} start as the template's placeholders (a clip's placeholder is a short sample with its own sound, so the video plays as it will with yours). Choose your own files here, or swap them later in the editor (Assets → the file → Replace file…); every scene that uses a file follows, and a clip's scene keeps the template's rules (its sound, and whether the scene follows the clip's length).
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

// ---------------------------------------------------------------------------------------------
// An optional, repeated part ("3 to 5 points"): the count the video will have, each item's fields
// with Remove, and Add, within the template's range.

type GroupProps = {
  group: TemplateGroup;
  count: number;
  field: (slotId: string) => React.ReactNode;
  onAdd: () => void;
  onRemove: (item: number) => void;
};

const GroupSection = ({ group, count, field, onAdd, onRemove }: GroupProps) => {
  const name = group.item ?? group.label;
  const min = groupMin(group);
  const max = group.items.length;
  return (
    <fieldset className="st-template-group wide" data-template-group={group.id}>
      <legend>
        {group.label} <span className="dim" data-template-group-count>· {groupSummary(group, count)}</span>
      </legend>
      {group.items.slice(0, count).map((item, k) => (
        <div key={k} className="st-template-item" data-template-item={k + 1}>
          <div className="st-template-item-head">
            <span className="field-label">
              {name.charAt(0).toUpperCase() + name.slice(1)} {k + 1}
            </span>
            <button
              type="button"
              className="btn ghost small"
              disabled={count <= min}
              title={count <= min ? `This template needs at least ${min}` : `Leave out ${name} ${k + 1}; the ones after it move up`}
              onClick={() => onRemove(k + 1)}
              data-template-remove={k + 1}
            >
              Remove
            </button>
          </div>
          <div className="st-template-item-fields">{item.map((id) => field(id))}</div>
        </div>
      ))}
      {count < max ? (
        <button type="button" className="btn small" onClick={onAdd} data-template-add={group.id}>
          + Add {name} ({count + 1} of {max})
        </button>
      ) : (
        <span className="dim">{max} is the most this template has.</span>
      )}
    </fieldset>
  );
};
