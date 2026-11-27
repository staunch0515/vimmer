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
  const missing = picked.length === 0 ? "先选择要用的文件。" : !intent.trim() ? "写一句想要的视频（比如“30 秒的旅行回顾，节奏快一点，配上旁白”）。" : null;

  // The estimate follows the form (free: nothing is sent).
  const wanted = useRef(0);
  useEffect(() => {
    if (step !== "form" || picked.length === 0) return;
    const id = ++wanted.current;
    const handle = window.setTimeout(() => {
      cutEstimate(request.dir, { ...args, intent: args.intent.trim() || "（未填写）" }).then(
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
    <Modal title="按素材出片" onClose={onClose} dismissible={step !== "running"} wide>
      <div className="st-form cut-dialog" data-cut-dialog data-step={step}>
        {step === "form" && (
          <>
            <div className="field">
              <span className="field-label">
                用哪些素材
                <span className="suffix">
                  已选 {picked.length} / {usable.length}
                </span>
              </span>
              {loadError && <div className="field-error">{loadError}</div>}
              {assets && usable.length === 0 && <div className="dim">项目里还没有视频或图片。先导入素材。</div>}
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
                      {!analyzed(a) && <span className="cut-tag warn">{understandingStateOf(a) === "stale" ? "需重新分析" : "未分析"}</span>}
                    </label>
                  ))}
                </div>
              )}
              <div className="st-row">
                <button className="btn ghost small" onClick={() => assets && setPicked(initialPicks(assets, null))} data-cut-all-analyzed>
                  只选已分析的
                </button>
                <button className="btn ghost small" onClick={() => setPicked(usable.map((a) => a.id!))}>
                  全选
                </button>
                <button className="btn ghost small" onClick={() => setPicked([])}>
                  清空
                </button>
              </div>
            </div>

            <label className="field">
              <span className="field-label">想要什么样的视频（一句话）</span>
              <textarea
                rows={2}
                value={intent}
                data-autofocus
                data-cut-intent
                placeholder="例如：30 秒的旅行回顾，节奏快一点，配上旁白"
                onChange={(e) => setIntent(e.target.value)}
              />
            </label>
            <div className="st-row top">
              <label className="field st-narrow">
                <span className="field-label">目标长度（秒）</span>
                <input inputMode="numeric" value={seconds} placeholder="自动" aria-invalid={targetBad} onChange={(e) => setSeconds(e.target.value.replace(/[^\d]/g, ""))} data-cut-seconds />
                {targetBad && <span className="field-error">3 到 {MAX_DURATION_S} 之间。</span>}
              </label>
              <div className="field">
                <span className="field-label">画幅</span>
                <div className="segmented">
                  {([[null, "按素材"], ["landscape", "横屏"], ["portrait", "竖屏"]] as const).map(([v, label]) => (
                    <button key={label} className={`seg${orientation === v ? " active" : ""}`} onClick={() => setOrientation(v)}>
                      {label}
                    </button>
                  ))}
                </div>
              </div>
              <label className="field">
                <span className="field-label">模型</span>
                <select value={model} onChange={(e) => setModel(e.target.value as CutModel)} aria-label="Model 模型">
                  {CUT_MODELS.map((m) => (
                    <option key={m.id} value={m.id}>
                      {m.label}
                    </option>
                  ))}
                </select>
              </label>
            </div>

            <div className={`st-estimate${estimate?.problem || estimateError ? " bad" : ""}`} aria-live="polite" data-cut-estimate>
              {picked.length === 0 ? (
                <span className="dim">选好素材后这里显示预计费用。</span>
              ) : estimateError ? (
                <span>{estimateError}</span>
              ) : !estimate ? (
                <span className="dim">Estimating…</span>
              ) : estimate.problem ? (
                <span>{estimate.problem}</span>
              ) : (
                <>
                  <span className="st-estimate-main">预计费用 {formatUsd(estimate.typicalUsd)}</span>
                  <span className="dim">
                    {estimate.files} 个文件 · 约 {estimate.inputTokens.toLocaleString()} 输入 + {estimate.outputTokens.toLocaleString()} 输出 token · 只发送文字描述和转写
                    {estimate.shortened ? ` · ${estimate.shortened} 个文件的描述已缩短` : ""}
                  </span>
                </>
              )}
            </div>
            {unanalyzedNote(notAnalyzed) && <div className="cut-warning">{unanalyzedNote(notAnalyzed)}</div>}
            <div className="st-modal-foot">
              <span className="dim">{missing ?? "确认费用之前不会发送任何内容。"}</span>
              <span className="spacer" />
              <button className="btn ghost" onClick={onClose}>
                取消
              </button>
              <button
                className="btn primary"
                data-cut-review
                disabled={!!missing || targetBad || !estimate || !!estimate.problem}
                onClick={() => setStep("confirm")}
              >
                查看费用…
              </button>
            </div>
          </>
        )}

        {step === "confirm" && estimate && (
          <>
            <div className="st-confirm">
              <div className="st-confirm-cost">{formatUsd(estimate.typicalUsd)}</div>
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
              <div className="dim">不使用：{estimate.skipped.map((s) => `${byId(s.id)?.name ?? s.id}（${s.reason}）`).join("；")}</div>
            )}
            <div className="dim">“{intent.trim()}”</div>
            {startError && <div className="field-error">{startError}</div>}
            <div className="st-modal-foot">
              <span className="spacer" />
              <button className="btn ghost" onClick={() => setStep("form")}>
                返回
              </button>
              <button className="btn primary" data-autofocus data-cut-confirm onClick={() => void start()}>
                发送（约 {formatUsd(estimate.typicalUsd)}）
              </button>
            </div>
          </>
        )}

        {step === "running" && (
          <>
            <div className="st-estimate" data-cut-progress>
              <span className="st-estimate-main">{progress}</span>
              <span className="dim">已用 {elapsed} 秒</span>
            </div>
            <div className="st-modal-foot">
              <span className="spacer" />
              <button className="btn" data-cut-cancel disabled={!job} onClick={() => job && void cutCancel(job)}>
                取消
              </button>
            </div>
          </>
        )}

        {step === "result" && result && !result.ok && (
          <>
            <div className="st-estimate bad" role="alert" data-cut-failed>
              <span>{result.error.kind === "cancelled" ? "已取消。" : result.error.message}</span>
              {cutFailureHint(result) && <span className="dim">{cutFailureHint(result)}</span>}
              {result.usage?.cost_usd ? <span className="dim">已花 {formatUsd(result.usage.cost_usd)}</span> : null}
            </div>
            <div className="st-modal-foot">
              <span className="spacer" />
              <button className="btn ghost" onClick={onClose}>
                关闭
              </button>
              <button className="btn" onClick={() => setStep("form")}>
                修改后重试
              </button>
            </div>
          </>
        )}

        {step === "result" && proposal && (
          <>
            {proposal.status === "no_match" ? (
              <div className="st-estimate bad" data-cut-nomatch>
                <span className="st-estimate-main">素材里没有合适的内容</span>
                <span>{proposal.explanation}</span>
              </div>
            ) : (
              <>
                <div className="cut-scene-head">
                  <span className="st-modal-title">{proposal.title || "按素材出片"}</span>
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
                            {!r.analyzed && <span className="cut-tag warn">未分析</span>}
                          </div>
                          {r.text && <div>字幕：{r.text}</div>}
                          {r.narration && <div>旁白：{r.narration}</div>}
                          {r.speech && <div className="dim">原声：“{r.speech}”</div>}
                          {r.reason && <div className="mc-choice-reason">{r.reason}</div>}
                        </div>
                      </li>
                    );
                  })}
                </ol>
              </>
            )}
            <div className="dim mono small">
              {formatUsd(proposal.usage.cost_usd)}
              {proposal.retries > 0 ? ` · 修正 ${proposal.retries} 次` : ""}
            </div>
            <div className="st-modal-foot">
              <span className="dim">应用后可用 ⌘Z 撤销。</span>
              <span className="spacer" />
              <button className="btn ghost" onClick={onClose} data-cut-discard>
                放弃
              </button>
              {proposal.status === "ok" && (
                <>
                  <button className="btn" data-cut-append onClick={() => onApply(applyCut(timeline, proposal, "append"), "append")}>
                    追加到末尾
                  </button>
                  <button className="btn primary" data-cut-apply onClick={() => onApply(applyCut(timeline, proposal, "replace"), "replace")}>
                    替换当前场景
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
