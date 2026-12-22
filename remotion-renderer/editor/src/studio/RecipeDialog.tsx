import { chargedBy, useOtherAi } from "../otherAi";
import { OtherModel } from "../components/OtherModel";
import { useEffect, useMemo, useRef, useState } from "react";
import { errorText, useStudioApi } from "./api";
import { formatUsd } from "./format";
import { Modal } from "./Modal";
import type { GenerateModel, Lang, RecipeEstimate, RecipeFinished, RecipeInfo, RecipeMakeArgs, RecipeProgress, RecipeRead } from "./types";
import { forPlatform } from "../platform";

type Props = {
  onClose: () => void;
  /** A made project should be opened in the editor. */
  onOpenProject: (dir: string) => void;
};

// choose a recipe → input (address or file) → reading (free) → options (items, languages,
// model; the estimate follows) → confirm → running → done | failed. Only the confirm button
// starts a paid call.
type Step = "choose" | "input" | "reading" | "options" | "confirm" | "running" | "done" | "failed";

const LANGS: { value: Lang; label: string }[] = [
  { value: "zh", label: "Chinese" },
  { value: "ja", label: "Japanese" },
  { value: "en", label: "English" },
];
const label = (l: Lang) => LANGS.find((x) => x.value === l)?.label ?? l;

const MODELS: { value: GenerateModel; label: string; note: string }[] = [
  { value: "claude-sonnet-5-5", label: "Sonnet 5.5", note: "good and economical" },
  { value: "claude-opus-5-5", label: "Opus 5.5", note: "the most careful; costs more" },
];

const NO_KEY_HELP = forPlatform("Add  export ANTHROPIC_API_KEY=…  to ~/.zshrc, then try again. The key is read when the writing starts and is never stored by the app.");

/** The languages to translate into: the ones offered and chosen, without the standard one. */
export const otherLanguages = (standard: Lang, offered: Lang[], chosen: Lang[]): Lang[] => offered.filter((l, i) => l !== standard && chosen.includes(l) && offered.indexOf(l) === i);

const isAddress = (s: string) => /^https?:\/\/\S+/.test(s.trim());

export const RecipeDialog = ({ onClose, onOpenProject }: Props) => {
  const api = useStudioApi();
  const [step, setStep] = useState<Step>("choose");
  const [recipes, setRecipes] = useState<RecipeInfo[] | null>(null);
  const [recipe, setRecipe] = useState<RecipeInfo | null>(null);
  const [input, setInput] = useState("");
  const [read, setRead] = useState<RecipeRead | null>(null);
  const [chosen, setChosen] = useState<number[]>([]);
  const [standard, setStandard] = useState<Lang>("zh");
  const [also, setAlso] = useState<Lang[]>([]);
  const other = useOtherAi();
  const [model, setModel] = useState<GenerateModel>("claude-sonnet-5-5");
  const [pictures, setPictures] = useState(true);
  const [estimate, setEstimate] = useState<RecipeEstimate | null>(null);
  const [estimateError, setEstimateError] = useState<string | null>(null);
  const [progress, setProgress] = useState<RecipeProgress[]>([]);
  const [result, setResult] = useState<RecipeFinished | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [cancelling, setCancelling] = useState(false);
  const [startedAt, setStartedAt] = useState(0);
  const [elapsed, setElapsed] = useState(0);

  const loadRecipes = async () => {
    try {
      setRecipes(await api.listRecipes());
    } catch (e) {
      setError(errorText(e));
      setRecipes([]);
    }
  };
  useEffect(() => {
    void loadRecipes();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [api]);

  const others = recipe ? otherLanguages(standard, recipe.offer, also) : [];
  const args: RecipeMakeArgs | null = useMemo(
    () =>
      read && recipe
        ? { read: read.id, items: chosen.length === read.items.length ? null : chosen, language: standard, also: others, model: recipe.claude || others.length ? model : null, pictures: recipe.seePictures ? pictures : null }
        : null,
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [read, recipe, chosen.join(","), standard, others.join(","), model, pictures],
  );

  // Progress and results arrive as events.
  useEffect(() => {
    let off: (() => void) | undefined;
    let closed = false;
    void api
      .onRecipe({
        progress: (p) => setProgress((list) => [...list.slice(-200), p]),
        read: (r) => {
          setCancelling(false);
          if (r.ok && r.read) {
            setRead(r.read);
            setChosen(r.read.items.map((i) => i.index));
            setStandard(r.read.language);
            setStep("options");
          } else {
            setError(r.cancelled ? "Stopped. Nothing was read." : (r.error ?? "The source could not be read."));
            setStep("input");
          }
        },
        finished: (f) => {
          setCancelling(false);
          setResult(f);
          setStep(f.ok ? "done" : "failed");
        },
      })
      .then((u) => (closed ? u() : (off = u)));
    return () => {
      closed = true;
      off?.();
    };
  }, [api]);

  // The estimate follows the options (free: it only counts tokens).
  const wanted = useRef(0);
  useEffect(() => {
    if (!args || step !== "options" || args.items?.length === 0) return;
    const id = ++wanted.current;
    setEstimate(null);
    setEstimateError(null);
    api.recipeEstimate(args).then(
      (e) => id === wanted.current && setEstimate(e),
      (e) => id === wanted.current && setEstimateError(errorText(e)),
    );
  }, [api, args, step]);

  useEffect(() => {
    if (step !== "running" && step !== "reading") return;
    const tick = window.setInterval(() => setElapsed(Math.floor((Date.now() - startedAt) / 1000)), 500);
    return () => window.clearInterval(tick);
  }, [step, startedAt]);

  const choose = (r: RecipeInfo) => {
    setRecipe(r);
    setInput("");
    setRead(null);
    setAlso([]);
    setError(null);
    setModel((MODELS.find((m) => m.value === r.model)?.value ?? "claude-sonnet-5-5") as GenerateModel);
    setPictures(r.seePictures);
    setStep("input");
  };

  const importRecipe = async () => {
    setError(null);
    setNotice(null);
    try {
      const folder = await api.pickFolder();
      if (!folder) return;
      const got = await api.importRecipe(folder);
      setNotice(`Imported “${got.name}”.`);
      await loadRecipes();
    } catch (e) {
      setError(errorText(e));
    }
  };

  const pickFile = async () => {
    if (!recipe) return;
    try {
      const file = await api.pickDataFile(recipe.formats.length ? recipe.formats : recipe.kind === "json" ? ["json"] : ["csv", "xlsx"]);
      if (file) setInput(file);
    } catch (e) {
      setError(errorText(e));
    }
  };

  const readSource = async () => {
    if (!recipe) return;
    setError(null);
    setProgress([]);
    setStartedAt(Date.now());
    setElapsed(0);
    setStep("reading");
    try {
      await api.recipeRead(recipe.id, input.trim());
    } catch (e) {
      setError(errorText(e));
      setStep("input");
    }
  };

  /** The confirm button: the only place a paid call starts. */
  const start = async () => {
    if (!args) return;
    setProgress([]);
    setResult(null);
    setError(null);
    setStartedAt(Date.now());
    setElapsed(0);
    setStep("running");
    try {
      await api.recipeMake(args);
    } catch (e) {
      setError(errorText(e));
      setStep("failed");
    }
  };

  const cancel = async () => {
    setCancelling(true);
    await api.recipeCancel().catch(() => false);
  };

  const toggleLang = (l: Lang) => setAlso((list) => (list.includes(l) ? list.filter((x) => x !== l) : [...list, l]));
  const toggleItem = (i: number) => setChosen((list) => (list.includes(i) ? list.filter((x) => x !== i) : [...list, i].sort((a, b) => a - b)));
  const last = progress[progress.length - 1];
  const clock = `${Math.floor(elapsed / 60)}:${String(elapsed % 60).padStart(2, "0")}`;
  const busy = step === "reading" || step === "running";
  const videos = chosen.length * (1 + others.length);
  const free = estimate !== null && estimate.total.calls === 0;
  const doneCount = progress.filter((p) => p.stage === "project").length;
  const inputOk = recipe ? (recipe.kind === "url" ? isAddress(input) : input.trim().length > 0) : false;

  const projectList = (list: RecipeFinished["projects"]) => (
    <ul className="st-product-projects">
      {list.map((p) => (
        <li key={p.dir}>
          <span>{p.name}</span>
          <span className="spacer" />
          <button className="btn small" onClick={() => onOpenProject(p.dir)}>
            Open
          </button>
        </li>
      ))}
    </ul>
  );

  return (
    <Modal title={recipe && step !== "choose" ? recipe.name : "Make a video from…"} onClose={onClose} dismissible={!busy} wide>
      {step === "choose" && (
        <div className="st-form">
          {recipes === null ? (
            <div className="dim">Loading…</div>
          ) : recipes.length === 0 ? (
            <div className="dim">No recipes yet. Import one (a folder with recipe.json).</div>
          ) : (
            <ul className="st-recipes" data-recipe-list>
              {recipes.map((r) => (
                <li key={r.id}>
                  <button className="st-recipe" disabled={r.problems.length > 0} onClick={() => choose(r)} data-recipe={r.id} title={r.problems.length ? r.problems.join("\n") : r.description}>
                    <span className="st-recipe-title">{r.button}</span>
                    <span className="dim">{r.description}</span>
                    <span className="st-recipe-tags">
                      <span>{r.kind === "url" ? "Web page" : r.kind === "table" ? "Table (CSV, Excel)" : "JSON"}</span>
                      <span>{r.claude ? "The AI writes part of it" : "Free (no AI)"}</span>
                      {r.offer.length > 0 && <span>{r.offer.map(label).join(" · ")}</span>}
                      {r.imported && <span>Imported</span>}
                      {r.problems.length > 0 && <span className="bad">{r.problems.length} problem(s)</span>}
                    </span>
                  </button>
                </li>
              ))}
            </ul>
          )}
          {error && (
            <div className="st-result bad" role="alert" style={{ whiteSpace: "pre-wrap" }}>
              <div>{error}</div>
            </div>
          )}
          {notice && <div className="dim">{notice}</div>}
          <div className="st-modal-foot">
            <button className="btn ghost" onClick={() => void importRecipe()} data-recipe-import>
              Import a recipe…
            </button>
            <span className="spacer" />
            <button className="btn ghost" onClick={onClose}>
              Cancel
            </button>
          </div>
        </div>
      )}

      {step === "input" && recipe && (
        <form
          className="st-form"
          onSubmit={(e) => {
            e.preventDefault();
            if (inputOk) void readSource();
          }}
        >
          {recipe.kind === "url" ? (
            <label className="field">
              <span className="field-label">{recipe.prompt || "Address"}</span>
              <input data-autofocus data-recipe-input value={input} placeholder={recipe.placeholder || "https://…"} onChange={(e) => setInput(e.target.value)} />
            </label>
          ) : (
            <div className="field">
              <span className="field-label">{recipe.prompt || "File"}</span>
              <div className="st-row">
                <button type="button" className="btn" onClick={() => void pickFile()} data-recipe-pick>
                  Choose a file…
                </button>
                <span className="dim mono" data-recipe-input-file>
                  {input || "No file chosen"}
                </span>
              </div>
            </div>
          )}
          <div className="dim">{recipe.description}</div>
          {error && (
            <div className="st-result bad" role="alert" style={{ whiteSpace: "pre-wrap" }}>
              <div>{error}</div>
            </div>
          )}
          <div className="st-modal-foot">
            <span className="dim">Reading is free; nothing is sent to the AI yet.</span>
            <span className="spacer" />
            <button type="button" className="btn ghost" onClick={() => setStep("choose")}>
              Back
            </button>
            <button type="submit" className="btn primary" disabled={!inputOk}>
              Read
            </button>
          </div>
        </form>
      )}

      {step === "reading" && (
        <div className="st-form">
          <div className="st-result">
            <div className="st-result-title">Reading</div>
            <div className="dim" data-recipe-progress>
              {last?.message ?? "Starting…"}
            </div>
          </div>
          <div className="render-bar indeterminate">
            <span />
          </div>
          <div className="st-modal-foot">
            <span className="dim mono">{clock}</span>
            <span className="dim">{cancelling ? "Stopping…" : "A page with many pictures takes a minute or two."}</span>
            <span className="spacer" />
            <button className="btn" disabled={cancelling} onClick={() => void cancel()}>
              Cancel
            </button>
          </div>
        </div>
      )}

      {step === "options" && read && recipe && (
        <div className="st-form">
          {read.items.length === 1 ? (
            <div className="st-result ok">
              <div className="st-result-title">{read.items[0].name}</div>
              <div className="dim">
                {read.items[0].fields} facts · {read.items[0].pictures} pictures
                {read.items[0].missing.length ? ` · not found: ${read.items[0].missing.join(", ")}` : ""}
              </div>
            </div>
          ) : (
            <div className="field">
              <span className="field-label">
                {read.items.length} items
                <span className="suffix">
                  <button className="btn ghost small" onClick={() => setChosen(chosen.length === read.items.length ? [] : read.items.map((i) => i.index))}>
                    {chosen.length === read.items.length ? "None" : "All"}
                  </button>
                </span>
              </span>
              <ul className="st-recipe-items" data-recipe-items>
                {read.items.map((i) => (
                  <li key={i.index}>
                    <label className="st-check">
                      <input type="checkbox" checked={chosen.includes(i.index)} onChange={() => toggleItem(i.index)} />
                      <span>
                        {i.name}
                        <span className="dim">
                          {" "}
                          · {i.pictures} pictures{i.missing.length ? ` · not found: ${i.missing.join(", ")}` : ""}
                        </span>
                      </span>
                    </label>
                  </li>
                ))}
              </ul>
            </div>
          )}

          <div className="st-row top">
            <label className="field">
              <span className="field-label">Written in</span>
              <select data-recipe-standard value={standard} onChange={(e) => setStandard(e.target.value as Lang)}>
                {LANGS.map((l) => (
                  <option key={l.value} value={l.value}>
                    {l.label}
                    {l.value === read.language ? " (the source's)" : ""}
                  </option>
                ))}
              </select>
            </label>
            {recipe.offer.filter((l) => l !== standard).length > 0 && (
              <div className="field">
                <span className="field-label">Also in</span>
                <div className="st-checks">
                  {recipe.offer
                    .filter((l) => l !== standard)
                    .map((l) => (
                      <label key={l} className="st-check">
                        <input type="checkbox" data-recipe-also={l} checked={also.includes(l)} onChange={() => toggleLang(l)} />
                        <span>{label(l)}</span>
                      </label>
                    ))}
                </div>
                <span className="dim st-hint">Translated: the same pictures and parts; the voice follows the language.</span>
              </div>
            )}
          </div>

          {(recipe.claude || others.length > 0) && (
            <div className="st-row top">
              <div className="field">
                <span className="field-label">Model</span>
                {other ? <OtherModel ai={other} /> : <><div className="segmented">
                  {MODELS.map((m) => (
                    <button key={m.value} className={`seg${model === m.value ? " active" : ""}`} onClick={() => setModel(m.value)} title={m.note}>
                      {m.label}
                    </button>
                  ))}
                </div>
                <span className="dim st-hint">{MODELS.find((m) => m.value === model)!.note}</span></>}
              </div>
              {recipe.seePictures && (
                <label className="st-check">
                  <input type="checkbox" checked={pictures} onChange={(e) => setPictures(e.target.checked)} />
                  <span>
                    Let the AI see the pictures <span className="dim">— it picks the right ones; costs a little more</span>
                  </span>
                </label>
              )}
            </div>
          )}

          <div className={`st-estimate${estimateError ? " bad" : ""}`} aria-live="polite" data-recipe-estimate>
            {chosen.length === 0 ? (
              <span className="dim">Choose at least one item.</span>
            ) : estimateError ? (
              <span>{estimateError}</span>
            ) : !estimate ? (
              <span className="dim">Estimating…</span>
            ) : free ? (
              <span className="st-estimate-main">
                {videos} video{videos === 1 ? "" : "s"} · free (no AI)
              </span>
            ) : (
              <>
                <span className="st-estimate-main">
                  {videos} video{videos === 1 ? "" : "s"} · {other ? `${chargedBy(other)}` : `estimated cost about ${formatUsd(estimate.total.usd)}`}
                </span>
                <span className="dim">
                  {other ? `${estimate.total.calls} calls` : <>{label(standard)} {estimate.standard.calls === 0 ? "free" : formatUsd(estimate.standard.usd)}
                  {others.length > 0 ? ` + ${others.map(label).join(" and ")} ${formatUsd(estimate.translations.usd)}` : ""} · {estimate.total.calls} calls · paid with your
                  Anthropic API key</>}
                </span>
              </>
            )}
          </div>

          <div className="st-modal-foot">
            <span className="dim">{free ? "" : "Nothing is sent until you confirm."}</span>
            <span className="spacer" />
            <button className="btn ghost" onClick={() => setStep("input")}>
              Back
            </button>
            <button className="btn primary" disabled={!estimate || chosen.length === 0} onClick={() => (free ? void start() : setStep("confirm"))} data-recipe-next>
              {free ? `Make ${videos} video${videos === 1 ? "" : "s"}` : other ? "Continue…" : "Review cost…"}
            </button>
          </div>
        </div>
      )}

      {step === "confirm" && estimate && recipe && (
        <div className="st-form">
          <div className="st-confirm">
            {!other && <div className="st-confirm-cost">{formatUsd(estimate.total.usd)}</div>}
            <div>
              <div className="st-confirm-title">
                {videos} video{videos === 1 ? "" : "s"} ({[standard, ...others].map(label).join(", ")}) {other ? `take ${estimate.total.calls} calls to ${other.model} (${other.service})` : `cost about ${formatUsd(estimate.total.usd)}`}.
              </div>
              <div className="dim">
                Facts from the source are filled in as they are; the AI writes the rest{others.length ? ` and translates it into ${others.map(label).join(" and ")}` : ""}. Each
                video becomes a project you can edit and render. {other ? `${chargedBy(other)}.` : "The amount is charged to your Anthropic API key; the actual cost shows when it is done."}
              </div>
            </div>
          </div>
          <div className="st-modal-foot">
            <span className="spacer" />
            <button className="btn ghost" onClick={() => setStep("options")}>
              Back
            </button>
            <button className="btn primary" data-autofocus data-recipe-go onClick={() => void start()}>
              {other ? "Make" : `Make for about ${formatUsd(estimate.total.usd)}`}
            </button>
          </div>
        </div>
      )}

      {step === "running" && (
        <div className="st-form">
          <div className="st-result">
            <div className="st-result-title">
              Making the videos · {doneCount} of {videos} done
            </div>
            <div className="dim" data-recipe-progress>
              {last?.message ?? "Starting…"}
            </div>
          </div>
          <div className="render-bar indeterminate">
            <span />
          </div>
          <div className="st-modal-foot">
            <span className="dim mono">{clock}</span>
            <span className="dim">{cancelling ? "Stopping…" : "Each video takes about half a minute to a few minutes."}</span>
            <span className="spacer" />
            <button className="btn" disabled={cancelling} onClick={() => void cancel()}>
              Cancel
            </button>
          </div>
        </div>
      )}

      {step === "done" && result && (
        <div className="st-form">
          <div className="st-result ok">
            <div className="st-result-title">{result.projects.length === 1 ? "The project is ready" : `${result.projects.length} projects are ready`}</div>
            <div className="dim">
              {result.costUsd > 0
                ? `actual cost ${formatUsd(result.costUsd)} (${result.inputTokens.toLocaleString()} input + ${result.outputTokens.toLocaleString()} output tokens). `
                : ""}
              Open one to check it, then render it.
            </div>
          </div>
          {projectList(result.projects)}
          {result.problems.length > 0 && (
            <ul className="st-warnings">
              {result.problems.map((w, i) => (
                <li key={i}>{w}</li>
              ))}
            </ul>
          )}
          <div className="st-modal-foot">
            <span className="spacer" />
            <button className="btn ghost" onClick={onClose}>
              Close
            </button>
          </div>
        </div>
      )}

      {step === "failed" && (
        <div className="st-form">
          <div className="st-result bad" role="alert">
            <div className="st-result-title">{result?.cancelled ? "Stopped" : "The video was not made"}</div>
            <div>{error ?? result?.error ?? "Something went wrong."}</div>
            {result?.errorKind === "no_api_key" && !other && <div className="dim">{NO_KEY_HELP}</div>}
            <div className="dim">{result && result.costUsd > 0 ? `The calls made before this cost ${formatUsd(result.costUsd)}.` : "No cost was reported."}</div>
          </div>
          {result && result.problems.length > 0 && (
            <ul className="st-warnings">
              {result.problems.map((w, i) => (
                <li key={i}>{w}</li>
              ))}
            </ul>
          )}
          {result && result.projects.length > 0 && projectList(result.projects)}
          <div className="st-modal-foot">
            <span className="spacer" />
            <button className="btn ghost" onClick={onClose}>
              Close
            </button>
            <button className="btn primary" onClick={() => setStep(read ? "options" : "input")}>
              Back
            </button>
          </div>
        </div>
      )}
    </Modal>
  );
};
