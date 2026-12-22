import { chargedBy, useOtherAi } from "../otherAi";
import { OtherModel } from "./OtherModel";
import { useEffect, useMemo, useRef, useState } from "react";
import type { VideoTimeline } from "../../../src/types/timeline";
import { serialize } from "../project";
import { cutCancel, cutEstimate, cutStart, onCut } from "../cutApi";
import {
  CUT_MODELS, analyzed, applyCut, confirmStatement, cutFailureHint, idsToSend, initialPicks, parseSeconds, sceneRows, totalLine,
  unanalyzedNote, unanalyzedPicked, usableForCut,
  type ApplyMode, type CutArgs, type CutEstimate, type CutModel, type CutProposal, type CutResult,
} from "../cutFromMedia";
import type { CutRequest } from "../cutOpen";
import { MAX_DURATION_S } from "../limits";
import { errorText, useStudioApi } from "../studio/api";
import { formatUsd, understandingStateOf } from "../studio/assetInsight";
import { Modal } from "../studio/Modal";
import type { AssetInfo } from "../studio/types";
import { MediaThumb } from "./MediaThumb";
import "./mediaChoice.css";
import { forPlatform } from "../platform";

type Props = {
  request: CutRequest;
  timeline: VideoTimeline;
  /** Applies the cut as one undo step. */
  onApply: (applied: ReturnType<typeof applyCut>, mode: ApplyMode) => void;
  onClose: () => void;
};

type Step = "form" | "confirm" | "running" | "result";

/**
 * "按素材出片" (P3-3): pick files, say what the video should be, see the cost, confirm; the
 * answer is a proposal (scene list with thumbnails, lengths, total) applied as one undo step or
 * discarded. Only text descriptions and transcripts are sent, never pictures.
 */
export const CutFromMediaDialog = ({ request, timeline, onApply, onClose }: Props) => {
  const api = useStudioApi();
  const [assets, setAssets] = useState<AssetInfo[] | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [picked, setPicked] = useState<string[]>([]);
  const [intent, setIntent] = useState("");
  const [seconds, setSeconds] = useState("");
  const [orientation, setOrientation] = useState<CutArgs["orientation"]>(null);
  const other = useOtherAi();
  const [model, setModel] = useState<CutModel>("claude-opus-5-5");
  const [step, setStep] = useState<Step>("form");
  const [estimate, setEstimate] = useState<CutEstimate | null>(null);
  const [estimateError, setEstimateError] = useState<string | null>(null);
  const [job, setJob] = useState<string | null>(null);
  const [progress, setProgress] = useState<string>("");
  const [result, setResult] = useState<CutResult | null>(null);
  const [startError, setStartError] = useState<string | null>(null);
  const [startedAt, setStartedAt] = useState(0);
  const [elapsed, setElapsed] = useState(0);
  const jobRef = useRef<string | null>(null);
  jobRef.current = job;

  // The project's files (once): what can be ticked.
  useEffect(() => {
    let alive = true;
    api.listAssets(request.dir, serialize(timeline)).then(
      (list) => {
        if (!alive) return;
        setAssets(list);
        setPicked(initialPicks(list, request.ids));
      },
      (e) => alive && setLoadError(errorText(e)),
    );
    return () => {
      alive = false;
    };
    // The list is read when the dialog opens; the document's later edits do not matter here.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [api, request.dir, request.at]);

  const usable = (assets ?? []).filter(usableForCut);
  const target = parseSeconds(seconds);
  const targetBad = Number.isNaN(target);
  const args: CutArgs = useMemo(
    () => ({ intent, ids: assets ? idsToSend(assets, picked) : picked, targetSeconds: targetBad ? null : target, orientation, model }),
    [intent, assets, picked, target, targetBad, orientation, model],
  );
  const missing = picked.length === 0 ? "Pick the files to use first." : !intent.trim() ? "Describe the video you want in one sentence (for example “a 30-second travel recap, fast-paced, with narration”)." : null;

  // The estimate follows the form (free: nothing is sent).
  const wanted = useRef(0);
  useEffect(() => {
    if (step !== "form" || picked.length === 0) return;
    const id = ++wanted.current;
    const handle = window.setTimeout(() => {
      cutEstimate(request.dir, { ...args, intent: args.intent.trim() || "(not filled in)" }).then(
        (e) => id === wanted.current && (setEstimate(e), setEstimateError(null)),
        (e) => id === wanted.current && (setEstimate(null), setEstimateError(errorText(e))),
      );
    }, 300);
    return () => window.clearTimeout(handle);
  }, [args, step, picked.length, request.dir]);

  // Progress and the answer of the running job.
  useEffect(() => {
    let off: (() => void) | undefined;
    let closed = false;
    void onCut(
      () => jobRef.current,
      (p) => setProgress(p.message),
      (r) => {
        setResult(r);
        setJob(null);
        setStep("result");
      },
    ).then((u) => (closed ? u() : (off = u)));
    return () => {
      closed = true;
      off?.();
    };
  }, []);
  useEffect(() => {
    if (step !== "running") return;
    const t = window.setInterval(() => setElapsed(Math.round((Date.now() - startedAt) / 1000)), 500);
    return () => window.clearInterval(t);
  }, [step, startedAt]);

  const start = async () => {
    setStartError(null);
    try {
      setProgress("Starting…");
      setStartedAt(Date.now());
      setElapsed(0);
      setStep("running");
      const { job } = await cutStart(request.dir, args);
      setJob(job);
    } catch (e) {
      setStartError(errorText(e));
      setStep("confirm");
    }
  };

  const toggle = (id: string) => setPicked((p) => (p.includes(id) ? p.filter((x) => x !== id) : [...p, id]));
  const byId = (id: string) => assets?.find((a) => a.id === id) ?? null;
  const urlOf = (a: AssetInfo | null) => (a ? api.fileUrl(a.file, a.modifiedMs) : null);
  const notAnalyzed = assets ? unanalyzedPicked(assets, picked) : 0;
  const proposal: CutProposal | null = result?.ok ? result : null;

  return (
    <Modal title="Cut from media" onClose={onClose} dismissible={step !== "running"} wide>
      <div className="st-form cut-dialog" data-cut-dialog data-step={step}>
        {step === "form" && (
          <>
            <div className="field">
              <span className="field-label">
                Which media to use
                <span className="suffix">
                  {picked.length} / {usable.length} selected
                </span>
              </span>
              {loadError && <div className="field-error">{loadError}</div>}
              {assets && usable.length === 0 && <div className="dim">The project has no videos or images yet. Import some media first.</div>}
              {usable.length > 0 && (
                <div className="cut-files" data-cut-files>
                  {usable.map((a) => (
                    <label key={a.id} className="cut-file">
                      <input type="checkbox" checked={picked.includes(a.id!)} onChange={() => toggle(a.id!)} data-cut-pick={a.name} />
                      <MediaThumb asset={a} url={urlOf(a)} />
                      <span className="cut-file-name" title={a.understanding?.summary ?? a.name}>
                        {a.name}
                        {a.understanding?.summary && analyzed(a) ? <span className="dim"> · {a.understanding.summary}</span> : null}
                      </span>
                      {!analyzed(a) && <span className="cut-tag warn">{understandingStateOf(a) === "stale" ? "Needs re-analysis" : "Not analyzed"}</span>}
                    </label>
                  ))}
                </div>
              )}
              <div className="st-row">
                <button className="btn ghost small" onClick={() => assets && setPicked(initialPicks(assets, null))} data-cut-all-analyzed>
                  Only analyzed
                </button>
                <button className="btn ghost small" onClick={() => setPicked(usable.map((a) => a.id!))}>
                  Select all
                </button>
                <button className="btn ghost small" onClick={() => setPicked([])}>
                  Clear
                </button>
              </div>
            </div>

            <label className="field">
              <span className="field-label">What video do you want (one sentence)</span>
              <textarea
                rows={2}
                value={intent}
                data-autofocus
                data-cut-intent
                placeholder="e.g. a 30-second travel recap, fast-paced, with narration"
                onChange={(e) => setIntent(e.target.value)}
              />
            </label>
            <div className="st-row top">
              <label className="field st-narrow">
                <span className="field-label">Target length (seconds)</span>
                <input inputMode="numeric" value={seconds} placeholder="Auto" aria-invalid={targetBad} onChange={(e) => setSeconds(e.target.value.replace(/[^\d]/g, ""))} data-cut-seconds />
                {targetBad && <span className="field-error">Between 3 and {MAX_DURATION_S}.</span>}
              </label>
              <div className="field">
                <span className="field-label">Aspect</span>
                <div className="segmented">
                  {([[null, "From media"], ["landscape", "Landscape"], ["portrait", "Portrait"]] as const).map(([v, label]) => (
                    <button key={label} className={`seg${orientation === v ? " active" : ""}`} onClick={() => setOrientation(v)}>
                      {label}
                    </button>
                  ))}
                </div>
              </div>
              <label className="field">
                <span className="field-label">Model</span>
                {other ? <OtherModel ai={other} /> : <select value={model} onChange={(e) => setModel(e.target.value as CutModel)} aria-label="Model">
                  {CUT_MODELS.map((m) => (
                    <option key={m.id} value={m.id}>
                      {m.label}
                    </option>
                  ))}
                </select>}
              </label>
            </div>

            <div className={`st-estimate${estimate?.problem || estimateError ? " bad" : ""}`} aria-live="polite" data-cut-estimate>
              {picked.length === 0 ? (
                <span className="dim">The estimated cost appears here once you pick media.</span>
              ) : estimateError ? (
                <span>{estimateError}</span>
              ) : !estimate ? (
                <span className="dim">Estimating…</span>
              ) : estimate.problem ? (
                <span>{estimate.problem}</span>
              ) : (
                <>
                  <span className="st-estimate-main">{other ? `${chargedBy(other)}.` : `Estimated cost ${formatUsd(estimate.typicalUsd)}`}</span>
                  <span className="dim">
                    {estimate.files} files · about {estimate.inputTokens.toLocaleString()} input + {estimate.outputTokens.toLocaleString()} output tokens · only text descriptions and transcripts are sent
                    {estimate.shortened ? ` · descriptions of ${estimate.shortened} files were shortened` : ""}
                  </span>
                </>
              )}
            </div>
            {unanalyzedNote(notAnalyzed) && <div className="cut-warning">{unanalyzedNote(notAnalyzed)}</div>}
            <div className="st-modal-foot">
              <span className="dim">{missing ?? "Nothing is sent until you confirm."}</span>
              <span className="spacer" />
              <button className="btn ghost" onClick={onClose}>
                Cancel
              </button>
              <button
                className="btn primary"
                data-cut-review
                disabled={!!missing || targetBad || !estimate || !!estimate.problem}
                onClick={() => setStep("confirm")}
              >
                {other ? "Continue…" : "Review cost…"}
              </button>
            </div>
          </>
        )}

        {step === "confirm" && estimate && (
          <>
            <div className="st-confirm">
              {!other && <div className="st-confirm-cost">{formatUsd(estimate.typicalUsd)}</div>}
              <div className="cut-statement" data-cut-statement>
                {confirmStatement(estimate)}
              </div>
            </div>
            {unanalyzedNote(estimate.unanalyzed) && (
              <div className="cut-warning" data-cut-unanalyzed>
                {unanalyzedNote(estimate.unanalyzed)}
              </div>
            )}
            {estimate.skipped.length > 0 && (
              <div className="dim">Not used: {estimate.skipped.map((s) => `${byId(s.id)?.name ?? s.id} (${s.reason})`).join("; ")}</div>
            )}
            <div className="dim">“{intent.trim()}”</div>
            {startError && <div className="field-error">{startError}</div>}
            <div className="st-modal-foot">
              <span className="spacer" />
              <button className="btn ghost" onClick={() => setStep("form")}>
                Back
              </button>
              <button className="btn primary" data-autofocus data-cut-confirm onClick={() => void start()}>
                {other ? "Send" : `Send (about ${formatUsd(estimate.typicalUsd)})`}
              </button>
            </div>
          </>
        )}

        {step === "running" && (
          <>
            <div className="st-estimate" data-cut-progress>
              <span className="st-estimate-main">{progress}</span>
              <span className="dim">{elapsed} s elapsed</span>
            </div>
            <div className="st-modal-foot">
              <span className="spacer" />
              <button className="btn" data-cut-cancel disabled={!job} onClick={() => job && void cutCancel(job)}>
                Cancel
              </button>
            </div>
          </>
        )}

        {step === "result" && result && !result.ok && (
          <>
            <div className="st-estimate bad" role="alert" data-cut-failed>
              <span>{result.error.kind === "cancelled" ? "Cancelled." : result.error.message}</span>
              {cutFailureHint(result) && <span className="dim">{cutFailureHint(result)}</span>}
              {result.usage?.cost_usd ? <span className="dim">Spent {formatUsd(result.usage.cost_usd)}</span> : null}
            </div>
            <div className="st-modal-foot">
              <span className="spacer" />
              <button className="btn ghost" onClick={onClose}>
                Close
              </button>
              <button className="btn" onClick={() => setStep("form")}>
                Edit and retry
              </button>
            </div>
          </>
        )}

        {step === "result" && proposal && (
          <>
            {proposal.status === "no_match" ? (
              <div className="st-estimate bad" data-cut-nomatch>
                <span className="st-estimate-main">No suitable content in the media</span>
                <span>{proposal.explanation}</span>
              </div>
            ) : (
              <>
                <div className="cut-scene-head">
                  <span className="st-modal-title">{proposal.title || "Cut from media"}</span>
                  <span className="cut-total" data-cut-total>
                    {totalLine(proposal)}
                  </span>
                </div>
                <div>{proposal.explanation}</div>
                {proposal.warnings.map((w) => (
                  <div key={w} className="cut-warning">
                    ⚠ {w}
                  </div>
                ))}
                <ol className="cut-scenes" data-cut-scenes>
                  {sceneRows(proposal).map((r) => {
                    const a = byId(r.assetId);
                    return (
                      <li key={r.sceneId} className="cut-scene" data-cut-scene={r.sceneId}>
                        <MediaThumb asset={a ?? ({ kind: r.kind } as AssetInfo)} url={urlOf(a)} atMs={r.thumbAtMs} />
                        <div className="cut-scene-body">
                          <div className="cut-scene-head">
                            <span className="mono">{r.index}.</span>
                            <span className="mc-choice-name">{r.name}</span>
                            <span className="dim">
                              {r.piece} · {r.length} · {r.sound}
                            </span>
                            {!r.analyzed && <span className="cut-tag warn">Not analyzed</span>}
                          </div>
                          {r.text && <div>Subtitles: {r.text}</div>}
                          {r.narration && <div>Narration: {r.narration}</div>}
                          {r.speech && <div className="dim">Original audio: “{r.speech}”</div>}
                          {r.reason && <div className="mc-choice-reason">{r.reason}</div>}
                        </div>
                      </li>
                    );
                  })}
                </ol>
              </>
            )}
            <div className="dim mono small">
              {proposal.usage.cost_usd > 0 ? formatUsd(proposal.usage.cost_usd) : `${proposal.usage.output_tokens.toLocaleString()} output tokens`}
              {proposal.retries > 0 ? ` · ${proposal.retries} ${proposal.retries === 1 ? "correction" : "corrections"}` : ""}
            </div>
            <div className="st-modal-foot">
              <span className="dim">{forPlatform("You can undo with ⌘Z after applying.")}</span>
              <span className="spacer" />
              <button className="btn ghost" onClick={onClose} data-cut-discard>
                Discard
              </button>
              {proposal.status === "ok" && (
                <>
                  <button className="btn" data-cut-append onClick={() => onApply(applyCut(timeline, proposal, "append"), "append")}>
                    Append to the end
                  </button>
                  <button className="btn primary" data-cut-apply onClick={() => onApply(applyCut(timeline, proposal, "replace"), "replace")}>
                    Replace current scenes
                  </button>
                </>
              )}
            </div>
          </>
        )}
      </div>
    </Modal>
  );
};
