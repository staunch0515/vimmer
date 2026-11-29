// "+ Scene" in a project: the scene library.
//
// The picker shows the ready-made scenes that suit the video's format (16:9 or 9:16), by category:
// a card each (picture, name, length, one line) and, for the selected one, its moving preview, its
// description and what there is to fill. The first card is "Blank scene", which does what the
// button always did. Choosing a scene opens its short form, with the template dialog's rules: every
// field shows the example as its placeholder and a field left empty keeps it, limits are shown, the
// accent field shows the color the scene will take from the video. "Insert scene" asks the shell
// for the filled scene (fitted to the video, with a free id, its files copied into the project);
// the editor inserts it after the selected scene (or the one at the playhead) as one undo step.
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { errorText, useStudioApi } from "./api";
import { Modal } from "./Modal";
import { BLANK, categoriesOf, formatOf, imageChoices, inCategory, MY_SCENES, sceneFitNote, scenePlaceholder, sceneFillSummary, scenesFor, secondsLabel, stillTimeline } from "./sceneLibrary";
import { SceneStill } from "./SceneStill";
import type { VideoTimeline } from "../../../src/types/timeline";
import { moveInGrid, slotProblem, typedValues } from "./templateForm";
import { SlotField, TemplatePicture, type PictureSource } from "./TemplateParts";
import type { AssetInfo, FilledScene, SceneFormat, SceneLibrary, SceneTemplateInfo } from "./types";

type Props = {
  /** The open project's folder (the scene's files are copied into it). Null: no project (the
   * browser editor), so only the blank scene and the extras are offered. */
  dir: string | null;
  /** The timeline as it is now, serialized. */
  timelineJson: string;
  /** The new scene goes after this scene (its index). */
  after: number;
  onClose: () => void;
  /** Adds an empty scene, as "+ Scene" did before. */
  onBlank: () => void;
  /** Inserts the filled scene (one undo step). */
  onInsert: (filled: FilledScene, name: string) => void;
  /**
   * Scenes made without the shell's form: this project's scene masters (a new instance, filled in
   * the Scene tab) and the built-in template scenes. Shown under their own categories.
   */
  extras?: LibraryExtra[];
};

/** A card of the library that is not a scene template: `use` adds it (one undo step). */
export type LibraryExtra = { id: string; name: string; category: string; line: string; description: string; fills: string; use: () => void };

/** The extras' categories: this project's masters first, the built-in scenes last. */
export const PROJECT_CATEGORY = "This project";
export const BUILTIN_CATEGORY = "Built-in";

const picture = (t: SceneTemplateInfo, format: SceneFormat): PictureSource => ({
  name: t.name,
  orientation: format,
  thumb: t.formats[format]?.thumb ?? null,
  preview: t.formats[format]?.preview ?? null,
});

const formatName = (f: SceneFormat) => (f === "portrait" ? "9:16" : "16:9");

/** A scene's picture: its file, or (one of the user's scenes without one) the scene drawn. */
const ScenePic = ({ t, format, large }: { t: SceneTemplateInfo; format: SceneFormat; large?: boolean }) => {
  const v = t.formats[format];
  if (!v?.thumb && v?.still) {
    return (
      <span className={`st-scene-still ${format}`} data-scene-still-of={t.id}>
        <SceneStill timeline={stillTimeline(v.still, format) as unknown as VideoTimeline} sceneId={String(v.still.id)} assetRoot={t.dir ?? null} />
      </span>
    );
  }
  return <TemplatePicture key={t.id} t={picture(t, format)} large={large} />;
};

export const SceneLibraryDialog = ({ dir, timelineJson, after, onClose, onBlank, onInsert, extras = [] }: Props) => {
  const api = useStudioApi();
  const [library, setLibrary] = useState<SceneLibrary | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [selected, setSelected] = useState<string>(BLANK);
  const [chosen, setChosen] = useState<SceneTemplateInfo | null>(null);
  // What was typed per scene template, kept while the dialog is open.
  const [typed, setTyped] = useState<Record<string, Record<string, string>>>({});
  const [assets, setAssets] = useState<AssetInfo[]>([]);

  useEffect(() => {
    if (!dir) {
      let format: SceneFormat = "landscape";
      try {
        format = formatOf(JSON.parse(timelineJson));
      } catch {
        // The format stays landscape.
      }
      setLibrary({ templates: [], format, fit: { bg: null, bgFrom: null, ink: null, soft: null, accent: null, accentFrom: null } });
      return;
    }
    api
      .sceneLibrary(timelineJson, Math.max(0, after))
      .then(setLibrary)
      .catch((e) => {
        setError(errorText(e));
        setLibrary({ templates: [], format: "landscape", fit: { bg: null, bgFrom: null, ink: null, soft: null, accent: null, accentFrom: null } });
      });
    api.listAssets(dir, timelineJson).then(setAssets).catch(() => setAssets([]));
    // The library is read once per opening.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const blank = () => {
    onBlank();
    onClose();
  };

  if (chosen && library) {
    return (
      <SceneForm
        key={chosen.id}
        template={chosen}
        library={library}
        assets={assets}
        typed={typed[chosen.id] ?? {}}
        onType={(id, v) => setTyped((all) => ({ ...all, [chosen.id]: { ...all[chosen.id], [id]: v } }))}
        onBack={() => {
          setSelected(chosen.id);
          setChosen(null);
        }}
        onClose={onClose}
        insert={async (values, asMaster) => {
          if (!dir) return;
          const filled = await api.fillSceneTemplate({ dir, templateId: chosen.id, values, timelineJson, after: Math.max(0, after), asMaster });
          onInsert(filled, chosen.name);
          onClose();
        }}
      />
    );
  }
  const useExtra = (x: LibraryExtra) => {
    x.use();
    onClose();
  };
  return (
    <Picker
      library={library}
      error={error}
      selected={selected}
      typed={typed}
      extras={extras}
      onSelect={setSelected}
      onUse={setChosen}
      onUseExtra={useExtra}
      onBlank={blank}
      onClose={onClose}
      onLibrary={setLibrary}
    />
  );
};

// ---------------------------------------------------------------------------------------------
// The picker

type PickerProps = {
  library: SceneLibrary | null;
  error: string | null;
  selected: string;
  typed: Record<string, Record<string, string>>;
  extras: LibraryExtra[];
  onSelect: (id: string) => void;
  onUse: (t: SceneTemplateInfo) => void;
  onUseExtra: (x: LibraryExtra) => void;
  onBlank: () => void;
  onClose: () => void;
  /** The library after one of the user's scenes was renamed or deleted. */
  onLibrary: (next: SceneLibrary) => void;
};

const Picker = ({ library, error, selected, typed, extras, onSelect, onUse, onUseExtra, onBlank, onClose, onLibrary }: PickerProps) => {
  const [chosenCategory, setCategory] = useState("All");
  const grid = useRef<HTMLDivElement>(null);
  const format = library?.format ?? "landscape";
  const offered = useMemo(() => (library ? scenesFor(library.templates, format) : []), [library, format]);
  const mine = extras.filter((x) => x.category === PROJECT_CATEGORY);
  const builtin = extras.filter((x) => x.category !== PROJECT_CATEGORY);
  const categories = [...(mine.length ? [PROJECT_CATEGORY] : []), ...categoriesOf(offered), ...(builtin.length ? [BUILTIN_CATEGORY] : [])];
  // A category that is gone (its last scene of yours deleted) shows them all.
  const category = chosenCategory === "All" || categories.includes(chosenCategory) ? chosenCategory : "All";
  const shown = category === PROJECT_CATEGORY || category === BUILTIN_CATEGORY ? [] : inCategory(offered, category);
  const shownMine = category === "All" || category === PROJECT_CATEGORY ? mine : [];
  const shownBuiltin = category === "All" || category === BUILTIN_CATEGORY ? builtin : [];
  // The cards in order: "Blank scene" first (under All), this project's masters, the scenes, the built-in ones.
  const ids = [...(category === "All" ? [BLANK] : []), ...shownMine.map((x) => x.id), ...shown.map((t) => t.id), ...shownBuiltin.map((x) => x.id)];
  const currentId = ids.includes(selected) ? selected : ids[0] ?? BLANK;
  const current = shown.find((t) => t.id === currentId) ?? null;
  const currentExtra = extras.find((x) => x.id === currentId) ?? null;

  const focusCard = (id: string) => grid.current?.querySelector<HTMLElement>(`[data-scene-card="${CSS.escape(id)}"]`)?.focus();
  const loaded = library !== null;
  useLayoutEffect(() => {
    if (loaded) focusCard(currentId);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [loaded, category]);

  const use = (id: string) => {
    const extra = extras.find((x) => x.id === id);
    if (extra) onUseExtra(extra);
    else if (id === BLANK) onBlank();
    else {
      const t = shown.find((x) => x.id === id);
      if (t) onUse(t);
    }
  };
  const columns = () => (grid.current ? getComputedStyle(grid.current).gridTemplateColumns.split(" ").filter(Boolean).length || 1 : 1);
  const onKey = (e: React.KeyboardEvent) => {
    if (e.key === "Enter") {
      e.preventDefault();
      use(currentId);
      return;
    }
    const index = ids.indexOf(currentId);
    const next = moveInGrid(index, e.key, columns(), ids.length);
    if (next !== index && next >= 0) {
      e.preventDefault();
      onSelect(ids[next]);
      focusCard(ids[next]);
    }
  };
  const started = (id: string) => Object.values(typed[id] ?? {}).some((v) => v.trim() !== "");

  return (
    <Modal key="scene-picker" title="Add a scene" onClose={onClose} size="xwide">
      <div className="st-gallery" data-scene-library>
        <div className="st-gallery-main">
          <div className="st-gallery-intro">
            <p className="dim">Ready-made scenes for {formatName(format)} videos. Pick one, fill in a few words, and it takes your video's colors.</p>
          </div>
          {categories.length > 1 && (
            <div className="st-seg st-scene-cats" role="tablist" aria-label="Category">
              {["All", ...categories].map((c) => (
                <button key={c} role="tab" className={`st-seg-btn${category === c ? " on" : ""}`} aria-selected={category === c} onClick={() => setCategory(c)} data-scene-category={c}>
                  {c}
                </button>
              ))}
            </div>
          )}
          {library === null && <p className="dim">Loading scenes…</p>}
          {library?.problems && library.problems.length > 0 && (
            <details className="st-inline st-scene-problems" data-scene-problems={library.problems.length}>
              <summary>
                {library.problems.length} {library.problems.length === 1 ? "folder" : "folders"} in My scenes could not be read
              </summary>
              <ul>
                {library.problems.map((b) => (
                  <li key={b.folder}>
                    <b>{b.folder}</b>: {b.why}
                  </li>
                ))}
              </ul>
            </details>
          )}
          {error && <div className="st-inline bad" role="alert">{error} You can still add a blank scene.</div>}
          <div className="st-tgrid st-scene-grid" ref={grid} role="listbox" aria-label="Scenes" onKeyDown={onKey}>
            {category === "All" && (
              <button
                type="button"
                role="option"
                aria-selected={currentId === BLANK}
                tabIndex={currentId === BLANK ? 0 : -1}
                className={`st-tcard${currentId === BLANK ? " on" : ""}`}
                onClick={() => onSelect(BLANK)}
                onDoubleClick={onBlank}
                data-scene-card={BLANK}
              >
                <span className={`st-tpic st-scene-blank ${format}`}>
                  <span aria-hidden>+</span>
                </span>
                <span className="st-tcard-body">
                  <span className="st-tcard-name">Blank scene</span>
                  <span className="st-tcard-line dim">An empty scene to build yourself.</span>
                </span>
              </button>
            )}
            {shownMine.map((x) => {
              const on = currentId === x.id;
              return (
                <button
                  key={x.id}
                  type="button"
                  role="option"
                  aria-selected={on}
                  tabIndex={on ? 0 : -1}
                  className={`st-tcard${on ? " on" : ""}`}
                  onClick={() => onSelect(x.id)}
                  onDoubleClick={() => onUseExtra(x)}
                  data-scene-card={x.id}
                >
                  <span className={`st-tpic st-scene-extra ${format}${x.category === PROJECT_CATEGORY ? " mine" : ""}`}>
                    <span aria-hidden>{x.name}</span>
                  </span>
                  <span className="st-tcard-body">
                    <span className="st-tcard-name">{x.name}</span>
                    <span className="st-tcard-line dim">{x.line}</span>
                  </span>
                </button>
              );
            })}
            {shown.map((t) => {
              const on = currentId === t.id;
              return (
                <button
                  key={t.id}
                  type="button"
                  role="option"
                  aria-selected={on}
                  tabIndex={on ? 0 : -1}
                  className={`st-tcard${on ? " on" : ""}`}
                  onClick={() => onSelect(t.id)}
                  onDoubleClick={() => onUse(t)}
                  data-scene-card={t.id}
                >
                  <span className="st-tpic">
                    <ScenePic t={t} format={format} />
                    <span className="st-duration mono">{secondsLabel(t.formats[format]?.durationMs ?? 0)}</span>
                  </span>
                  <span className="st-tcard-body">
                    <span className="st-tcard-name">
                      {t.name}
                      {t.fixedColors && (
                        <span className="st-tag" title="Keeps its own colours: it does not follow your video's look" data-scene-fixed>
                          Own colours
                        </span>
                      )}
                      {started(t.id) && <span className="st-tag ok">Started</span>}
                    </span>
                    <span className="st-tcard-line dim">{t.summary}</span>
                  </span>
                </button>
              );
            })}
            {shownBuiltin.map((x) => {
              const on = currentId === x.id;
              return (
                <button
                  key={x.id}
                  type="button"
                  role="option"
                  aria-selected={on}
                  tabIndex={on ? 0 : -1}
                  className={`st-tcard${on ? " on" : ""}`}
                  onClick={() => onSelect(x.id)}
                  onDoubleClick={() => onUseExtra(x)}
                  data-scene-card={x.id}
                >
                  <span className={`st-tpic st-scene-extra ${format}${x.category === PROJECT_CATEGORY ? " mine" : ""}`}>
                    <span aria-hidden>{x.name}</span>
                  </span>
                  <span className="st-tcard-body">
                    <span className="st-tcard-name">{x.name}</span>
                    <span className="st-tcard-line dim">{x.line}</span>
                  </span>
                </button>
              );
            })}
          </div>
        </div>
        <aside className="st-tdetail" data-scene-detail={currentId} aria-live="polite">
          {currentExtra ? (
            <div className="st-tdetail-text">
              <h3 className="st-tdetail-name">{currentExtra.name}</h3>
              <div className="st-tdetail-facts dim">{currentExtra.category === PROJECT_CATEGORY ? "Scene master of this project" : "Built-in scene"}</div>
              <p className="st-tdetail-desc">{currentExtra.description}</p>
              <div className="st-tdetail-row">
                <span className="field-label">You fill in</span>
                <span>{currentExtra.fills}</span>
              </div>
            </div>
          ) : current ? (
            <>
              <div className={`st-tdetail-media ${format}`}>
                <ScenePic key={current.id} t={current} format={format} large />
              </div>
              <div className="st-tdetail-text">
                <h3 className="st-tdetail-name">{current.name}</h3>
                <div className="st-tdetail-facts dim">
                  {[current.category, formatName(format), `about ${secondsLabel(current.formats[format]?.durationMs ?? 0)}`].join(" · ")}
                </div>
                {current.mine && Object.keys(current.formats).length === 1 && (
                  <div className="dim st-tdetail-facts" data-scene-one-format>
                    Saved from a {formatName(format)} video: offered in {formatName(format)} videos only.
                  </div>
                )}
                <p className="st-tdetail-desc">{current.description}</p>
                <div className="st-tdetail-row">
                  <span className="field-label">You fill in</span>
                  <span>{sceneFillSummary(current.slots)}</span>
                </div>
                {library && <p className="dim st-scene-fit">{sceneFitNote(current, library.fit)}</p>}
                {current.mine && library && (
                  <MineSceneActions
                    key={current.id}
                    t={current}
                    onRenamed={(t) => onLibrary({ ...library, templates: library.templates.map((x) => (x.id === t.id ? t : x)) })}
                    onDeleted={() => onLibrary({ ...library, templates: library.templates.filter((x) => x.id !== current.id) })}
                  />
                )}
              </div>
            </>
          ) : (
            <div className="st-tdetail-text">
              <h3 className="st-tdetail-name">Blank scene</h3>
              <p className="st-tdetail-desc">An empty scene with a line of text, to build from scratch: the same as “+ Scene” without the library.</p>
            </div>
          )}
        </aside>
      </div>
      <div className="st-modal-foot">
        <span className="dim st-gallery-hint">Double-click a scene or press Enter to use it.</span>
        <span className="spacer" />
        <button type="button" className="btn ghost" onClick={onClose}>
          Cancel
        </button>
        <button type="button" className="btn primary" onClick={() => use(currentId)} data-scene-use>
          {currentExtra ? `Use ${currentExtra.name}` : current ? `Use ${current.name}` : "Add blank scene"}
        </button>
      </div>
    </Modal>
  );
};

// ---------------------------------------------------------------------------------------------
// The form

type FormProps = {
  template: SceneTemplateInfo;
  library: SceneLibrary;
  assets: AssetInfo[];
  typed: Record<string, string>;
  onType: (id: string, v: string) => void;
  onBack: () => void;
  onClose: () => void;
  /** `asMaster`: the scene becomes a scene master of the video, and this its first instance. */
  insert: (values: Record<string, string | number>, asMaster: boolean) => Promise<void>;
};

const SceneForm = ({ template: t, library, assets, typed, onType, onBack, onClose, insert }: FormProps) => {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const format = library.format;
  const fields = t.slots.filter((s) => s.kind !== "image" && s.kind !== "video");
  const images = t.slots.filter((s) => s.kind === "image" || s.kind === "video");
  const choicesOf = (kind: string) => imageChoices(assets, kind === "video" ? "video" : "image");
  const problems = fields.filter((s) => slotProblem(s, typed[s.id]));

  const submit = async (asMaster = false) => {
    setBusy(true);
    setError(null);
    try {
      await insert(typedValues(t.slots, typed), asMaster);
    } catch (e) {
      setError(errorText(e));
      setBusy(false);
    }
  };

  return (
    <Modal key="scene-form" title={`Add a scene: ${t.name}`} onClose={onClose} dismissible={!busy} size="wide">
      <form
        className="st-form"
        data-scene-form={t.id}
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
      >
        <div className="st-tform-head">
          <span className={`st-tpic small ${format}`}>
            <ScenePic t={t} format={format} />
          </span>
          <p className="dim">
            <span className="st-tform-facts">{[t.category, formatName(format), `about ${secondsLabel(t.formats[format]?.durationMs ?? 0)}`].join(" · ")}</span>
            {t.description} Leave a field empty to keep the sample shown in it; everything can be changed afterwards.
            <span className="st-scene-fit" data-scene-fit>
              {" "}
              {sceneFitNote(t, library.fit)}
            </span>
          </p>
        </div>
        <div className="st-template-fields">
          {fields.map((slot, i) => (
            <span key={slot.id} data-autofocus={i === 0 ? "" : undefined} style={{ display: "contents" }}>
              <SlotField slot={slot} value={typed[slot.id] ?? ""} onChange={(v) => onType(slot.id, v)} placeholder={scenePlaceholder(slot, library.fit)} />
            </span>
          ))}
          {images.map((slot) => (
            <label key={slot.id} className="field" data-slot={slot.id}>
              <span className="field-label">{slot.label}</span>
              <select value={typed[slot.id] ?? ""} onChange={(e) => onType(slot.id, e.target.value)} title={slot.hint}>
                {choicesOf(slot.kind).map((c) => (
                  <option key={c.value} value={c.value}>
                    {c.label}
                  </option>
                ))}
              </select>
            </label>
          ))}
        </div>
        {images.length > 0 && images.every((s) => choicesOf(s.kind).length === 1) && (
          <p className="dim" data-scene-images>
            The scene starts with its sample {images.some((s) => s.kind === "video") ? "clip" : "picture"}
            {images.length === 1 ? "" : "s"}; import your own in Assets to pick them here, or replace the file later.
          </p>
        )}
        {error && <div className="st-inline bad" role="alert">{error}</div>}
        <div className="st-modal-foot">
          <button type="button" className="btn ghost" onClick={onBack} disabled={busy} data-scene-back>
            ← Scenes
          </button>
          <span className="spacer" />
          <button type="button" className="btn ghost" onClick={onClose} disabled={busy}>
            Cancel
          </button>
          <button
            type="button"
            className="btn ghost"
            disabled={busy || problems.length > 0}
            onClick={() => void submit(true)}
            title="The scene becomes a scene master of this video: more scenes like it come from + Scene → This project, and changing the layout changes all of them"
            data-scene-insert-master
          >
            Insert as master
          </button>
          <button type="submit" className="btn primary" disabled={busy || problems.length > 0} data-scene-insert>
            {busy ? "Adding…" : "Insert scene"}
          </button>
        </div>
      </form>
    </Modal>
  );
};

// ---------------------------------------------------------------------------------------------
// One of the user's scenes: rename, show in Finder, delete (after a confirmation).

const MineSceneActions = ({ t, onRenamed, onDeleted }: { t: SceneTemplateInfo; onRenamed: (t: SceneTemplateInfo) => void; onDeleted: () => void }) => {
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
    <div className="st-tdetail-row" data-scene-mine-actions={t.id}>
      <span className="field-label">{MY_SCENES}</span>
      {mode === "rename" ? (
        <form
          className="st-row"
          onSubmit={(e) => {
            e.preventDefault();
            void run(async () => {
              onRenamed(await api.renameMyScene(t.id, name));
              setMode("idle");
            });
          }}
        >
          <input autoFocus onFocus={(e) => e.currentTarget.select()} value={name} maxLength={40} onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.stopPropagation()} aria-label="Scene name" data-scene-rename-input />
          <button type="submit" className="btn small primary" disabled={!name.trim()} data-scene-rename-save>
            Rename
          </button>
          <button type="button" className="btn small ghost" onClick={() => setMode("idle")}>
            Cancel
          </button>
        </form>
      ) : mode === "delete" ? (
        <div className="st-inline warn" role="alert">
          Delete “{t.name}”? Its folder moves to the Trash; videos that use it keep their scenes.
          <div className="st-row">
            <button type="button" className="btn small danger" onClick={() => void run(async () => (await api.trashMyScene(t.id), onDeleted()))} data-scene-delete-confirm>
              Delete
            </button>
            <button type="button" className="btn small ghost" onClick={() => setMode("idle")}>
              Cancel
            </button>
          </div>
        </div>
      ) : (
        <span className="st-row">
          <button type="button" className="btn small" onClick={() => setMode("rename")} data-scene-rename>
            Rename…
          </button>
          <button type="button" className="btn small" onClick={() => void run(() => api.revealMyScenes(t.id))} data-scene-reveal>
            Show in Finder
          </button>
          <button type="button" className="btn small ghost danger" onClick={() => setMode("delete")} data-scene-delete>
            Delete…
          </button>
        </span>
      )}
      {error && <div className="st-inline bad">{error}</div>}
    </div>
  );
};
