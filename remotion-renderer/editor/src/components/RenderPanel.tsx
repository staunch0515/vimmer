import { useState } from "react";
import {
  acceptNewTime,
  clearRenderOutcome,
  fraction,
  reasonText,
  reviewRows,
  useRenderOutcome,
  type RenderView,
  type TimeReview,
} from "../render";
import {
  AUTO_SUBTITLE_MODES,
  TTS_ENGINES,
  blocksRender,
  sortFindings,
  summaryText,
  type CheckFinding,
  type CheckView,
  type RenderDefaults,
  type RenderOptions,
} from "../renderOptions";
import { CORNER_LABELS, overTextFix, type AvatarRenderWarning } from "../avatarUi";

type Props = {
  view: RenderView;
  options: RenderOptions;
  defaults: RenderDefaults;
  onOptions: (o: RenderOptions) => void;
  /** The check for the current timeline and engine (a stale one shows as running). */
  check: CheckView;
  onRecheck: () => void;
  onFinding: (f: CheckFinding) => void;
  onRender: () => void;
  onCancel: () => void;
  onReveal: (path: string) => void;
  onDismiss: () => void;
  /** 数字人: missing clips (null: none, or every clip is ready). */
  avatarWarning?: AvatarRenderWarning;
  /** Whether the timeline shows an avatar at all (the 「必须带数字人」 option is shown then). */
  hasAvatar?: boolean;
  /** 「先生成再渲染」; missing: this Mac cannot generate (the button is left out). */
  onGenerateThenRender?: () => void;
  /** 「不带数字人渲染」. */
  onRenderWithoutAvatar?: () => void;
  /** A one-click fix of a finding (the avatar's corner); missing: none offered. */
  onFix?: (f: CheckFinding) => void;
};

/** The one-click fix's button text, or null when the finding has none. */
const fixLabel = (f: CheckFinding): string | null => {
  const fix = overTextFix(f);
  return fix ? `移到${CORNER_LABELS[fix.corner]}角` : null;
};

const SEVERITY_LABEL = { error: "Error", warning: "Warning", info: "Info" } as const;

/**
 * A number field that may be left empty (= the default). `min` and the stored value are in the
 * option's unit (ms for the chunk length); the field shows `value / scale`. What is typed stays as
 * typed until it is valid, so a half-typed number is never clamped.
 */
const NumberField = ({ label, value, placeholder, min, scale = 1, onChange }: {
  label: string;
  value: number | null;
  placeholder: number;
  min: number;
  scale?: number;
  onChange: (v: number | null) => void;
}) => {
  const [draft, setDraft] = useState<string | null>(null);
  const parsed = (text: string): number | null | undefined => {
    if (text.trim() === "") return null;
    const n = Math.round(Number(text) * scale);
    return Number.isFinite(n) && n >= min ? n : undefined;
  };
  const invalid = draft !== null && parsed(draft) === undefined;
  return (
    <label className="field">
      <span className="field-label">{label}</span>
      <input
        type="number"
        min={min / scale}
        value={draft ?? (value === null ? "" : String(value / scale))}
        placeholder={String(placeholder / scale)}
        aria-invalid={invalid}
        onChange={(e) => {
          setDraft(e.target.value);
          const v = parsed(e.target.value);
          if (v !== undefined) onChange(v);
        }}
        onBlur={() => setDraft(null)}
      />
      {invalid && <span className="field-error">At least {min / scale}</span>}
    </label>
  );
};

const Findings = ({ check, onRecheck, onFinding, onFix }: Pick<Props, "check" | "onRecheck" | "onFinding" | "onFix">) => {
  if (check.status === "idle" || check.status === "running")
    return <div className="render-check dim">Checking the timeline…</div>;
  if (check.status === "failed")
    return (
      <div className="render-check">
        <span className="bad">The check could not run: {check.error}</span>
        <button className="btn small ghost" onClick={onRecheck}>Retry</button>
      </div>
    );
  const findings = sortFindings(check.report.findings);
  const { errors } = check.report.summary;
  return (
    <div className="render-check">
      <div className="render-check-head">
        <strong className={errors ? "bad" : findings.length ? "warn" : "ok"}>{summaryText(check.report)}</strong>
        <span className="spacer" />
        <button className="btn small ghost" onClick={onRecheck}>Check again</button>
      </div>
      {findings.length > 0 && (
        <ul className="findings">
          {findings.map((f, i) => (
            <li key={i}>
              <button className={`finding ${f.severity}`} onClick={() => onFinding(f)}>
                <span className="finding-top">
                  <span className={`sev ${f.severity}`}>{SEVERITY_LABEL[f.severity]}</span>
                  <span className="mono dim">{f.code}</span>
                  {f.scene_id && <span className="dim">scene {f.scene_id}</span>}
                </span>
                <span className="finding-msg">{f.message}</span>
                {f.suggestion.text && <span className="finding-fix">Fix: {f.suggestion.text}</span>}
                {f.suggestion.path && <span className="mono dim finding-path">{f.suggestion.path}</span>}
              </button>
              {onFix && fixLabel(f) && (
                <button className="btn small" data-finding-fix={f.code} onClick={() => onFix(f)}>{fixLabel(f)}</button>
              )}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
};

const Setup = (p: Props) => {
  const { options: o, defaults: d, onOptions } = p;
  const set = (patch: Partial<RenderOptions>) => onOptions({ ...o, ...patch });
  const engine = o.tts ?? d.tts;
  const ready = p.check.status === "done" || p.check.status === "failed";
  const blocked = p.check.status === "done" && blocksRender(p.check.report);
  const mode = AUTO_SUBTITLE_MODES.find((m) => m.value === o.autoSubtitles);

  return (
    <>
      <div className="render-head">
        <div className="render-title">Render</div>
        <span className="spacer" />
        <button className="btn small ghost" onClick={p.onDismiss} aria-label="Close">✕</button>
      </div>

      <div className="render-body">
        <label className="field">
          <span className="field-label">Voice engine</span>
          <select value={engine} onChange={(e) => set({ tts: e.target.value as RenderOptions["tts"] })}>
            {TTS_ENGINES.map((t) => <option key={t.value} value={t.value}>{t.label}</option>)}
          </select>
          <span className="hint dim">
            Default: {d.tts}{d.ttsFromEnv ? " (from $VIMMER_TTS)" : ""}. Kokoro falls back to say when it cannot run.
          </span>
        </label>

        <div className="field">
          <span className="field-label">Auto-subtitles</span>
          <div className="segmented" role="radiogroup" aria-label="Auto-subtitles">
            {AUTO_SUBTITLE_MODES.map((m) => (
              <button
                key={m.value}
                role="radio"
                aria-checked={o.autoSubtitles === m.value}
                className={`seg${o.autoSubtitles === m.value ? " active" : ""}`}
                onClick={() => set({ autoSubtitles: m.value })}
              >
                {m.label}
              </button>
            ))}
          </div>
          <span className="hint dim">{mode?.help}</span>
        </div>

        <label className="check">
          <input type="checkbox" checked={o.wordSubtitles} onChange={(e) => set({ wordSubtitles: e.target.checked })} />
          Word-by-word subtitle timing (whisper.cpp)
        </label>

        <details className="render-advanced">
          <summary>Advanced</summary>
          <div className="render-grid">
            <NumberField label="Chunk length (s)" value={o.chunkMs} placeholder={d.chunkMs} min={1000} scale={1000} onChange={(v) => set({ chunkMs: v })} />
            <NumberField label="Render jobs" value={o.renderJobs} placeholder={d.renderJobs} min={1} onChange={(v) => set({ renderJobs: v })} />
            <NumberField label="Image jobs" value={o.preprocessJobs} placeholder={d.preprocessJobs} min={1} onChange={(v) => set({ preprocessJobs: v })} />
            <label className="field">
              <span className="field-label">Recognition language</span>
              <input value={o.whisperLanguage} placeholder="guess" onChange={(e) => set({ whisperLanguage: e.target.value })} />
            </label>
          </div>
        </details>

        {p.hasAvatar && (
          <label className="check">
            <input type="checkbox" data-require-avatar checked={o.requireAvatar} onChange={(e) => set({ requireAvatar: e.target.checked })} />
            必须带数字人（没生成就停下，不渲染）
          </label>
        )}
        {p.avatarWarning && (
          <div className={`render-check avatar-warning ${p.avatarWarning.level === "block" ? "bad" : "warn"}`} data-avatar-warning={p.avatarWarning.level}>
            <strong>{p.avatarWarning.text}</strong>
            <div className="row">
              {p.onGenerateThenRender && <button className="btn small primary" onClick={p.onGenerateThenRender} data-generate-then-render>先生成再渲染</button>}
              {p.onRenderWithoutAvatar && <button className="btn small" onClick={p.onRenderWithoutAvatar} data-render-without-avatar>不带数字人渲染</button>}
            </div>
          </div>
        )}

        <Findings check={p.check} onRecheck={p.onRecheck} onFinding={p.onFinding} onFix={p.onFix} />
      </div>

      <div className="render-foot">
        <span className="spacer" />
        <button className="btn small ghost" onClick={p.onDismiss}>Cancel</button>
        {blocked && p.avatarWarning?.level !== "block" ? (
          <button className="btn small danger" onClick={p.onRender}>Render anyway</button>
        ) : (
          <button className="btn small primary" disabled={!ready || p.avatarWarning?.level === "block"} onClick={p.onRender}>Render…</button>
        )}
      </div>
    </>
  );
};

/**
 * The render stopped before rendering because the time it measured differs from the preview more
 * than it may accept on its own (design B.1, C.4 decision 2): which scenes, shown vs measured, why.
 * The narration is in the cache now, so the preview already shows the new lengths.
 */
const Review = ({ review, onRender, onDismiss }: { review: TimeReview; onRender: () => void; onDismiss: () => void }) => {
  const rows = reviewRows(review);
  const c = review.changes;
  return (
    <>
      <div className="render-title" style={{ color: "var(--amber)" }} data-render-review>时长与预览不同 · Check the new lengths</div>
      <div className="render-body">
        <ul className="findings" data-review-reasons style={{ fontSize: 12 }}>
          {review.reasons.map((r, i) => (
            <li key={i}>{reasonText(r, c.fps)}</li>
          ))}
        </ul>
        {rows.length > 0 && (
          <table data-review-scenes style={{ width: "100%", fontSize: 12, borderCollapse: "collapse", textAlign: "left" }}>
            <thead>
              <tr><th>场景</th><th>预览</th><th>实测</th><th /></tr>
            </thead>
            <tbody>
              {rows.map((r) => (
                <tr key={r.id}>
                  <td className="mono">{r.id}</td>
                  <td>{r.shown}</td>
                  <td>{r.measured}</td>
                  <td className="dim">{r.delta}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
        <div className="render-stage dim">
          总长 {(c.seen_total_ms / 1000).toFixed(2)} 秒 → {(c.total_ms / 1000).toFixed(2)} 秒。没有渲染任何内容；预览已按新的时长更新。
        </div>
      </div>
      <div className="render-foot">
        <span className="spacer" />
        <button className="btn small ghost" data-review-cancel onClick={() => { clearRenderOutcome(); onDismiss(); }}>取消</button>
        <button className="btn small primary" data-review-accept onClick={() => { acceptNewTime(); onRender(); }}>按新的时长渲染</button>
      </div>
    </>
  );
};

// Floating card in the corner: options and the pre-render check, then progress, then the result.
export const RenderPanel = (props: Props) => {
  const { view, onCancel, onReveal, onDismiss } = props;
  const outcome = useRenderOutcome();
  if (view.status === "idle") return null;
  const review = view.status === "failed" && outcome.kind === "review" ? outcome.review : null;
  const pct = Math.round(fraction(view) * 100);

  return (
    <div className={`render-card glass${view.status === "setup" || review ? " setup" : ""}`} role="status" aria-live="polite">
      {view.status === "setup" && <Setup {...props} />}
      {view.status === "running" && (
        <>
          <div className="render-title">Rendering</div>
          <div className="render-stage dim">{view.stage}{view.chunks && view.chunks.total > 0 ? ` · segment ${Math.min(view.chunks.done + 1, view.chunks.total)} of ${view.chunks.total}` : ""}</div>
          <div className="render-bar" aria-label={`${pct} percent`}>
            <span style={{ width: `${pct}%` }} />
          </div>
          <div className="render-foot">
            <span className="mono dim">{pct}%</span>
            <span className="spacer" />
            <button className="btn small danger" onClick={onCancel}>Cancel</button>
          </div>
        </>
      )}
      {view.status === "done" && (
        <>
          <div className="render-title ok">Render complete</div>
          <div className="render-stage mono dim">{view.output}</div>
          {outcome.kind === "adjusted" && <div className="render-stage" style={{ color: "var(--amber)" }} data-render-adjusted>{outcome.note}</div>}
          <div className="render-foot">
            <button className="btn small" onClick={() => onReveal(view.output)}>Show in Finder</button>
            <span className="spacer" />
            <button className="btn small ghost" onClick={onDismiss}>Close</button>
          </div>
        </>
      )}
      {view.status === "cancelled" && (
        <>
          <div className="render-title">Render cancelled</div>
          <div className="render-foot">
            <span className="spacer" />
            <button className="btn small ghost" onClick={onDismiss}>Close</button>
          </div>
        </>
      )}
      {review && <Review review={review} onRender={props.onRender} onDismiss={onDismiss} />}
      {view.status === "failed" && !review && (
        <>
          <div className="render-title bad">Render failed</div>
          <div className="render-stage">{view.error}</div>
          <div className="render-foot">
            <span className="spacer" />
            <button className="btn small ghost" onClick={onDismiss}>Close</button>
          </div>
        </>
      )}
    </div>
  );
};
