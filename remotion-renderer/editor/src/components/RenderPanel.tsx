import { useEffect, useState } from "react";
import {
  CACHE_BOUNDS,
  acceptNewTime,
  cacheText,
  chunkLine,
  clearRenderCache,
  clearRenderOutcome,
  fraction,
  loadRenderCacheInfo,
  reasonText,
  renderSupported,
  resumeNote,
  reviewRows,
  setRenderCacheMax,
  sizeText,
  useLastChunks,
  useRenderOutcome,
  type RenderCacheInfo,
  type RenderView,
  type TimeReview,
} from "../render";
import {
  AUTO_SUBTITLE_MODES,
  TTS_ENGINES,
  blocksRender,
  settingsView,
  sortFindings,
  summaryText,
  type CheckFinding,
  type CheckView,
  type RenderDefaults,
  type RenderOptions,
  type SettingsPatch,
  type TtsName,
} from "../renderOptions";
import type { TimelineSettings } from "../../../src/types/timeline";
import { AZURE_RATES, AZURE_VOICES, DEFAULT_KOKORO, KOKORO_VOICES, LANG_LABELS, looksLikeAzureVoice, looksLikeKokoroVoice, splitAzure, type VoiceLang } from "../voices";
import { AzureStyleSelect, keepStyle } from "./AzureStyle";
import { CORNER_LABELS, overTextFix, type AvatarRenderWarning } from "../avatarUi";

type Props = {
  view: RenderView;
  /** Machine choices (local storage). */
  options: RenderOptions;
  defaults: RenderDefaults;
  onOptions: (o: RenderOptions) => void;
  /** The settings that change the video, as in use: the timeline's `settings` (or, while it has
   * none, the ones an older version remembered for this file: `settingsOffered`). */
  settings?: TimelineSettings;
  settingsOffered?: boolean;
  /** A change of a setting: written into the timeline (one undoable edit). */
  onSettings?: (patch: SettingsPatch) => void;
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
  return fix ? `Move to ${CORNER_LABELS[fix.corner].toLowerCase()}` : null;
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

/**
 * 渲染缓存: rendered chunks are kept (under the Remotion public folder) and reused when nothing
 * that draws them changed; a failed or cancelled render resumes from them. Its size bound (a
 * preference of this Mac, default 4 GB, least recently used chunks go first) and 「清除渲染缓存」.
 */
const RenderCache = () => {
  const [info, setInfo] = useState<RenderCacheInfo | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (!renderSupported()) return;
    let live = true;
    loadRenderCacheInfo().then((i) => live && setInfo(i), (e) => live && setNote(String(e)));
    return () => {
      live = false;
    };
  }, []);
  if (!renderSupported()) return null;
  const run = (job: Promise<RenderCacheInfo>, done?: (i: RenderCacheInfo) => string) => {
    setBusy(true);
    job.then(
      (i) => {
        setInfo(i);
        setNote(done ? done(i) : null);
      },
      (e) => setNote(String(e)),
    ).finally(() => setBusy(false));
  };
  const bound = info ? (CACHE_BOUNDS.some((b) => b.value === info.maxBytes) ? String(info.maxBytes) : "custom") : "";
  return (
    <div className="field" data-render-cache>
      <span className="field-label">Render cache</span>
      <span className="hint dim" data-render-cache-info>
        {info ? cacheText(info) : "…"}. Unchanged segments are reused; after a failed or cancelled render, rendering again only fills in the remaining segments.
      </span>
      <div className="row">
        <select
          value={bound}
          disabled={!info || busy}
          data-render-cache-max
          aria-label="Render cache size"
          onChange={(e) => run(setRenderCacheMax(e.target.value === "custom" ? null : Number(e.target.value)))}
        >
          {info && bound === "custom" && <option value="custom">{sizeText(info.maxBytes)}</option>}
          {CACHE_BOUNDS.map((b) => (
            <option key={b.value} value={String(b.value)}>{b.label}</option>
          ))}
        </select>
        <button
          className="btn small"
          data-render-cache-clear
          disabled={!info || busy || info.entries === 0}
          onClick={() => run(clearRenderCache(), (i) => `Cleared, freed ${sizeText(i.freedBytes ?? 0)}`)}
        >
          Clear render cache
        </button>
      </div>
      {note && <span className="hint" data-render-cache-note>{note}</span>}
    </div>
  );
};

const LANGS: VoiceLang[] = ["zh", "en", "ja"];

/**
 * 默认音色: the voice of scenes that name none, per language (`settings.tts.voices`). Under Kokoro
 * a list of Kokoro voices; under `say` a macOS voice name. A voice of the other engine is shown
 * as kept but not used.
 */
const DefaultVoices = ({ engine, voices, onVoice }: {
  engine: TtsName;
  voices: { zh?: string; en?: string; ja?: string };
  onVoice: (lang: VoiceLang, voice: string | null) => void;
}) => (
  <div className="field" data-default-voices>
    <span className="field-label">Default voices (when a scene sets no voice)</span>
    <div className="render-grid">
      {LANGS.map((lang) => {
        const v = voices[lang] ?? "";
        const azure = looksLikeAzureVoice(v);
        const base = splitAzure(v).name;
        // An Azure voice (paid) speaks under either engine.
        const other = v !== "" && !azure && (engine === "azure" || looksLikeKokoroVoice(v) !== (engine === "kokoro"));
        const azureOptions = AZURE_VOICES.filter((k) => k.lang === lang).map((k) => (
          <option key={k.id} value={k.id}>{k.label} · Azure</option>
        ));
        return (
          <label className="field" key={lang}>
            <span className="field-label">{LANG_LABELS[lang]}</span>
            {engine === "azure" && !other ? (
              <select value={base} data-voice-lang={lang} onChange={(e) => onVoice(lang, e.target.value ? keepStyle(v, e.target.value) : null)}>
                <option value="">Azure default ({AZURE_VOICES.find((k) => k.lang === lang)?.label ?? "Azure"})</option>
                {azureOptions}
              </select>
            ) : engine === "kokoro" && !other ? (
              <select value={azure ? base : v} data-voice-lang={lang} onChange={(e) => onVoice(lang, e.target.value ? keepStyle(v, e.target.value) : null)}>
                <option value="">Built-in ({DEFAULT_KOKORO[lang]})</option>
                {KOKORO_VOICES.filter((k) => k.lang === lang).map((k) => (
                  <option key={k.id} value={k.id}>{k.label} · {k.id}</option>
                ))}
                <optgroup label="Azure (paid)">{azureOptions}</optgroup>
              </select>
            ) : (
              <input
                value={v}
                data-voice-lang={lang}
                placeholder={engine === "say" ? "Built-in (by language)" : "Built-in"}
                onChange={(e) => onVoice(lang, e.target.value || null)}
              />
            )}
            {azure && <AzureStyleSelect voice={v} onChange={(next) => onVoice(lang, next)} />}
            {other && <span className="hint dim">{looksLikeKokoroVoice(v) ? "Kokoro" : "say"} voice; the current engine does not use it</span>}
          </label>
        );
      })}
    </div>
  </div>
);

/** The pace of Azure voices (`settings.tts.rate`), shown when Azure speaks. */
const AzureRate = ({ rate, onRate }: { rate: number; onRate: (rate: number | null) => void }) => (
  <label className="field" data-azure-rate>
    <span className="field-label">Azure voices' pace</span>
    <select value={String(rate)} onChange={(e) => onRate(Number(e.target.value) || null)}>
      {AZURE_RATES.map((r) => (
        <option key={r} value={String(r)}>{r === 0 ? "The voice's own pace" : `${r > 0 ? "+" : ""}${r}%`}</option>
      ))}
      {!AZURE_RATES.includes(rate) && <option value={String(rate)}>{`${rate > 0 ? "+" : ""}${rate}%`}</option>}
    </select>
    <span className="hint dim">A new pace makes new clips (paid); clips made at a pace stay in the cache.</span>
  </label>
);

const Setup = (p: Props) => {
  const { options: o, defaults: d, onOptions } = p;
  const set = (patch: Partial<RenderOptions>) => onOptions({ ...o, ...patch });
  const v = settingsView(p.settings, d);
  const setting = (patch: SettingsPatch) => p.onSettings?.(patch);
  const engine = v.engine;
  const ready = p.check.status === "done" || p.check.status === "failed";
  const blocked = p.check.status === "done" && blocksRender(p.check.report);
  const mode = AUTO_SUBTITLE_MODES.find((m) => m.value === v.autoSubtitles);

  return (
    <>
      <div className="render-head">
        <div className="render-title">Render</div>
        <span className="spacer" />
        <button className="btn small ghost" onClick={p.onDismiss} aria-label="Close">✕</button>
      </div>

      <div className="render-body">
        <div className="hint dim" data-settings-note>
          {p.settingsOffered
            ? "The engine and subtitle settings below come from what this computer remembered for this file; changing any of them writes them into the timeline (can be undone) and saves them with the project."
            : "Engine, voice and subtitle settings are saved in the timeline, so another computer renders the same result; changes can be undone."}
        </div>
        <label className="field">
          <span className="field-label">Voice engine</span>
          <select value={engine} data-setting="engine" onChange={(e) => setting({ engine: e.target.value as TtsName })}>
            {TTS_ENGINES.map((t) => <option key={t.value} value={t.value}>{t.label}</option>)}
          </select>
          <span className="hint dim">
            {p.settingsOffered && v.engineSet
              ? `Remembered on this machine for this file; written into the timeline on your first change. This machine's default: ${d.tts}${d.ttsFromEnv ? " (from $VIMMER_TTS)" : ""}.`
              : v.engineSet
              ? `Set in this timeline (settings.tts.engine). This machine's default: ${d.tts}${d.ttsFromEnv ? " (from $VIMMER_TTS)" : ""}.`
              : `Not set in this timeline: this machine's default, ${d.tts}${d.ttsFromEnv ? " (from $VIMMER_TTS)" : ""}. Picking one writes it into the timeline.`}{" "}
            When the engine cannot run here the render stops and says so; it never switches engines on its own.
          </span>
        </label>

        <DefaultVoices engine={engine} voices={v.voices} onVoice={(lang, voice) => setting({ voice: { lang, voice } })} />
        {(engine === "azure" || Object.values(v.voices).some((x) => looksLikeAzureVoice(x)) || v.rate !== 0) && (
          <AzureRate rate={v.rate} onRate={(rate) => setting({ rate })} />
        )}

        <div className="field">
          <span className="field-label">Auto-subtitles</span>
          <div className="segmented" role="radiogroup" aria-label="Auto-subtitles">
            {AUTO_SUBTITLE_MODES.map((m) => (
              <button
                key={m.value}
                role="radio"
                aria-checked={v.autoSubtitles === m.value}
                className={`seg${v.autoSubtitles === m.value ? " active" : ""}`}
                onClick={() => setting({ autoSubtitles: m.value })}
              >
                {m.label}
              </button>
            ))}
          </div>
          <span className="hint dim">{mode?.help}</span>
        </div>

        <label className="check">
          <input type="checkbox" data-setting="word-timing" checked={v.wordSubtitles} onChange={(e) => setting({ wordSubtitles: e.target.checked })} />
          Word-by-word subtitle timing (whisper.cpp)
        </label>

        <details className="render-advanced">
          <summary>Advanced</summary>
          <div className="render-grid">
            <NumberField label="Chunk length (s)" value={o.chunkMs} placeholder={d.chunkMs} min={1000} scale={1000} onChange={(v) => set({ chunkMs: v })} />
            <NumberField label="Render jobs" value={o.renderJobs} placeholder={d.renderJobs} min={1} onChange={(v) => set({ renderJobs: v })} />
            <NumberField label="Image jobs" value={o.preprocessJobs} placeholder={d.preprocessJobs} min={1} onChange={(v) => set({ preprocessJobs: v })} />
            <label className="field">
              <span className="field-label">Recognition language (timeline setting)</span>
              <input value={v.whisperLanguage} placeholder="guess" data-setting="language" onChange={(e) => setting({ whisperLanguage: e.target.value })} />
            </label>
          </div>
          <RenderCache />
        </details>

        {p.hasAvatar && (
          <label className="check">
            <input type="checkbox" data-require-avatar checked={o.requireAvatar} onChange={(e) => set({ requireAvatar: e.target.checked })} />
            Require the narrator avatar (stop instead of rendering if it is not generated)
          </label>
        )}
        {p.avatarWarning && (
          <div className={`render-check avatar-warning ${p.avatarWarning.level === "block" ? "bad" : "warn"}`} data-avatar-warning={p.avatarWarning.level}>
            <strong>{p.avatarWarning.text}</strong>
            <div className="row">
              {p.onGenerateThenRender && <button className="btn small primary" onClick={p.onGenerateThenRender} data-generate-then-render>Generate, then render</button>}
              {p.onRenderWithoutAvatar && <button className="btn small" onClick={p.onRenderWithoutAvatar} data-render-without-avatar>Render without the avatar</button>}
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
      <div className="render-title" style={{ color: "var(--amber)" }} data-render-review>Check the new lengths: they differ from the preview</div>
      <div className="render-body">
        <ul className="findings" data-review-reasons style={{ fontSize: 12 }}>
          {review.reasons.map((r, i) => (
            <li key={i}>{reasonText(r, c.fps)}</li>
          ))}
        </ul>
        {rows.length > 0 && (
          <table data-review-scenes style={{ width: "100%", fontSize: 12, borderCollapse: "collapse", textAlign: "left" }}>
            <thead>
              <tr><th>Scene</th><th>Preview</th><th>Measured</th><th /></tr>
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
          Total length {(c.seen_total_ms / 1000).toFixed(2)} s → {(c.total_ms / 1000).toFixed(2)} s. Nothing was rendered; the preview now uses the new lengths.
        </div>
      </div>
      <div className="render-foot">
        <span className="spacer" />
        <button className="btn small ghost" data-review-cancel onClick={() => { clearRenderOutcome(); onDismiss(); }}>Cancel</button>
        <button className="btn small primary" data-review-accept onClick={() => { acceptNewTime(); onRender(); }}>Render with the new lengths</button>
      </div>
    </>
  );
};

// Floating card in the corner: options and the pre-render check, then progress, then the result.
export const RenderPanel = (props: Props) => {
  const { view, onCancel, onReveal, onDismiss } = props;
  const outcome = useRenderOutcome();
  const chunks = useLastChunks();
  if (view.status === "idle") return null;
  const resume = view.status === "failed" || view.status === "cancelled" ? resumeNote(chunks) : null;
  const review = view.status === "failed" && outcome.kind === "review" ? outcome.review : null;
  const pct = Math.round(fraction(view) * 100);

  return (
    <div className={`render-card glass${view.status === "setup" || review ? " setup" : ""}`} role="status" aria-live="polite">
      {view.status === "setup" && <Setup {...props} />}
      {view.status === "running" && (
        <>
          <div className="render-title">Rendering</div>
          <div className="render-stage dim">
            {view.stage}
            {view.chunks && view.chunks.total > 0 ? ` · segment ${Math.min(view.chunks.done + 1, view.chunks.total)} of ${view.chunks.total}` : ""}
            {view.chunks?.reused ? <span data-render-reused>{` · reused ${view.chunks.reused}`}</span> : null}
          </div>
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
          {chunks?.finished && <div className="render-stage dim" data-render-chunks>{chunkLine(chunks.finished)}</div>}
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
          {resume && <div className="render-stage dim" data-render-resume>{resume}</div>}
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
          {resume && <div className="render-stage dim" data-render-resume>{resume}</div>}
          <div className="render-foot">
            <span className="spacer" />
            <button className="btn small ghost" onClick={onDismiss}>Close</button>
          </div>
        </>
      )}
    </div>
  );
};
