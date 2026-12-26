// 偏好设置 (desktop app): tool paths, the engine of new projects, background synthesis, render
// defaults, the projects folder, and a read-only status of every tool. Stored in the app's own
// preferences.json (desktop/src-tauri/src/prefs.rs), never in a timeline. A path set here wins over
// its environment variable, which stays the fallback; each row says where the value in use comes
// from. Saved changes take effect at once (no restart).
import { open } from "@tauri-apps/plugin-dialog";
import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  TOOL_FIELDS, endpointCheck, endpointReport, getPreferences, originText, preferencesStatus, setPreferences,
  type Engine, type Preferences, type PreferencesView, type ToolKey, type ToolStatus,
} from "../prefs";
import {
  DEFAULT_ENDPOINT_MODE, ENDPOINT_MODES, endpointNotes, endpointStatusText, reachabilityText, type EndpointReport,
} from "../endpoint";
import { aiChanged } from "../otherAi";
import { AiServiceForm, type AiServiceHandle } from "./AiServiceForm";
import { errorText, useStudioApi } from "./api";
import { DEFAULT_UNDERSTANDING_MODEL, UNDERSTANDING_MODELS } from "./assetInsight";
import { Modal } from "./Modal";
import type { StudioSettings } from "./types";
import "./prefs.css";
import { isWindows } from "../platform";

/** The form's text of a number preference ("" = default). */
const numText = (v: number | null | undefined, scale = 1) => (v == null ? "" : String(v / scale));

export const PreferencesDialog = ({ onClose }: { onClose: () => void }) => {
  const api = useStudioApi();
  const [view, setView] = useState<PreferencesView | null>(null);
  const [draft, setDraft] = useState<Preferences | null>(null);
  const [status, setStatus] = useState<ToolStatus[] | null>(null);
  const [checking, setChecking] = useState(false);
  const [root, setRoot] = useState<StudioSettings | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState(false);

  const aiForm = useRef<AiServiceHandle>(null);
  const [endpoint, setEndpoint] = useState<EndpointReport | null>(null);
  const [probe, setProbe] = useState<{ busy: boolean; text: string | null; ok: boolean }>({ busy: false, text: null, ok: false });
  const testConnection = async () => {
    setProbe({ busy: true, text: null, ok: false });
    try {
      const r = await endpointCheck();
      setProbe({ busy: false, text: reachabilityText(r), ok: r.state === "reachable" });
    } catch (e) {
      setProbe({ busy: false, text: errorText(e), ok: false });
    }
  };

  const check = async () => {
    setChecking(true);
    try {
      setStatus(await preferencesStatus());
      // Older shells have no endpoint report: the plain wording is used.
      setEndpoint(await endpointReport().catch(() => null));
    } catch (e) {
      setError(errorText(e));
    } finally {
      setChecking(false);
    }
  };

  useEffect(() => {
    void (async () => {
      try {
        const v = await getPreferences();
        setView(v);
        setDraft(v.stored);
        setRoot(await api.settings());
      } catch (e) {
        setError(errorText(e));
      }
    })();
    void check();
    // Once, when the dialog opens.
  }, []);

  if (!view || !draft) {
    return (
      <Modal title="Preferences" onClose={onClose} wide>
        <div className="st-form">{error ? <span className="field-error">{error}</span> : <span className="dim">Loading…</span>}</div>
      </Modal>
    );
  }

  const set = (p: Partial<Preferences>) => {
    setDraft({ ...draft, ...p });
    setSaved(false);
  };
  const dirty = JSON.stringify(draft) !== JSON.stringify(view.stored);
  const save = async () => {
    setSaving(true);
    setError(null);
    try {
      await aiForm.current?.saveKey();
      const v = await setPreferences(draft);
      aiChanged();
      setView(v);
      setDraft(v.stored);
      setSaved(true);
      void check();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setSaving(false);
    }
  };
  const pick = async (key: ToolKey, kind: "program" | "file" | "folder") => {
    try {
      const picked = await open({ multiple: false, directory: kind === "folder" });
      if (typeof picked === "string") set({ [key]: picked });
    } catch (e) {
      setError(errorText(e));
    }
  };
  const changeRoot = async (to: "pick" | "default") => {
    try {
      const folder = to === "pick" ? await api.pickFolder() : root?.defaultRoot;
      if (folder) setRoot(await api.setProjectsRoot(folder));
    } catch (e) {
      setError(errorText(e));
    }
  };
  const num = (key: "chunkMs" | "imageJobs" | "renderJobs", text: string, scale = 1) => {
    const t = text.trim();
    const v = t === "" ? null : Math.round(Number(t) * scale);
    set({ [key]: t === "" || !Number.isFinite(v) ? null : v });
  };
  const r = view.render;

  return (
    <Modal title="Preferences" onClose={onClose} wide dismissible={!saving}>
      <div className="st-form prefs" data-preferences>
        <p className="dim">
          Settings for this computer, stored in the app's own settings file and not in the project. A path entered here is used; if left empty, the environment variable (such as $VIMMER_KOKORO_PYTHON) is used, and then the default location. Changes take effect as soon as they are saved.
        </p>

        <section className="prefs-group" data-prefs-group="tools">
          <div className="prefs-title">Tool paths</div>
          {TOOL_FIELDS.map((f) => {
            const eff = view.effective.find((e) => e.key === f.key);
            const value = (draft[f.key] as string | null | undefined) ?? "";
            return (
              <div key={f.key} className="prefs-row" data-pref={f.key}>
                <label className="field">
                  <span className="field-label">
                    {f.label} <span className="dim">{f.hint}</span>
                    {eff && (
                      <span className={`prefs-origin ${eff.origin}`} data-origin={eff.origin} title={eff.value ?? ""}>
                        {originText(eff.origin, eff.env)}
                      </span>
                    )}
                  </span>
                  <div className="media-input">
                    <input
                      className="mono"
                      value={value}
                      placeholder={eff && eff.origin !== "preference" ? eff.value ?? "" : ""}
                      onChange={(e) => set({ [f.key]: e.target.value || null })}
                    />
                    <button type="button" className="btn small" onClick={() => void pick(f.key, f.kind)}>Choose…</button>
                    <button type="button" className="btn small ghost" disabled={!value} onClick={() => set({ [f.key]: null })} title="Clear: use the environment variable or default instead">
                      Clear
                    </button>
                  </div>
                </label>
              </div>
            );
          })}
        </section>

        <section className="prefs-group" data-prefs-group="new">
          <div className="prefs-title">New projects</div>
          <label className="field">
            <span className="field-label">
              Default narration engine
              <span className={`prefs-origin ${view.newProjectEngineOrigin}`} data-origin={view.newProjectEngineOrigin}>
                {originText(view.newProjectEngineOrigin, "VIMMER_TTS")}: {view.newProjectEngine}
              </span>
            </span>
            <select
              value={draft.newProjectEngine ?? ""}
              data-pref="newProjectEngine"
              onChange={(e) => set({ newProjectEngine: (e.target.value || null) as Engine | null })}
            >
              <option value="">Not set (new projects follow $VIMMER_TTS, otherwise Kokoro)</option>
              <option value="kokoro">Kokoro</option>
              {!isWindows && <option value="say">say (macOS system voices)</option>}
            </select>
            <span className="dim small-text">
              Once chosen, it is written into newly created or generated projects (the timeline's settings.tts.engine) and can then be changed per project in the Export panel. Existing projects are not affected.
            </span>
          </label>
          <label className="check">
            <input
              type="checkbox"
              checked={draft.backgroundNarration}
              data-pref="backgroundNarration"
              onChange={(e) => set({ backgroundNarration: e.target.checked })}
            />
            <span>Synthesize narration in the background (starts after you stop editing; the preview and the exported video use the same audio)</span>
          </label>
        </section>

        <section className="prefs-group" data-prefs-group="understanding">
          <div className="prefs-title">Media analysis</div>
          <label className="field">
            <span className="field-label">Model used to describe media</span>
            <select
              value={draft.understandingModel ?? DEFAULT_UNDERSTANDING_MODEL}
              data-pref="understandingModel"
              onChange={(e) => set({ understandingModel: e.target.value === DEFAULT_UNDERSTANDING_MODEL ? null : e.target.value })}
            >
              {UNDERSTANDING_MODELS.map((m) => (
                <option key={m.value} value={m.value}>
                  {m.label}
                </option>
              ))}
            </select>
            <span className="dim small-text">
              "Analyze media…" in the Media panel only sends frame screenshots and on-device transcripts to the endpoint chosen under AI service below after you confirm. This choice is for Claude; another AI service uses its own model for everything. On-device transcription always stays on this machine.
            </span>
          </label>
        </section>

        <section className="prefs-group" data-prefs-group="endpoint">
          <div className="prefs-title">AI service</div>
          <p className="dim small-text">Which AI writes scripts, draws pictures, edits, describes media and cuts from media. The vimmer command line does not use this; it follows the environment variables.</p>
          {ENDPOINT_MODES.map((m) => (
            <label key={m.value} className="check" data-endpoint-mode={m.value}>
              <input
                type="radio"
                name="apiEndpoint"
                checked={(draft.apiEndpoint ?? DEFAULT_ENDPOINT_MODE) === m.value}
                data-pref="apiEndpoint"
                onChange={() => set({ apiEndpoint: m.value === DEFAULT_ENDPOINT_MODE ? null : m.value })}
              />
              <span>
                {m.label}
                <span className="dim small-text" style={{ display: "block" }}>{m.hint}</span>
              </span>
            </label>
          ))}
          {draft.apiEndpoint === "other" && <AiServiceForm ref={aiForm} draft={draft} set={set} />}
          {(draft.apiEndpoint ?? DEFAULT_ENDPOINT_MODE) !== (view.stored.apiEndpoint ?? DEFAULT_ENDPOINT_MODE) ? (
            <span className="dim small-text">Takes effect after saving.</span>
          ) : endpoint ? (
            <>
              <span className="dim small-text" data-endpoint-status>
                {endpointStatusText(endpoint, originText(endpoint.credentialOrigin, endpoint.credentialVar))}
              </span>
              {endpointNotes(endpoint).map((n) => <span key={n} className="small-text prefs-hint" data-endpoint-mode-note>{n}</span>)}
            </>
          ) : null}
        </section>

        <section className="prefs-group" data-prefs-group="render">
          <div className="prefs-title">Export defaults</div>
          <p className="dim small-text">Items left on Default in the Export panel use the values here; values changed in the panel for a specific file still take priority.</p>
          <div className="prefs-3">
            <label className="field">
              <span className="field-label">Chunk length <span className="suffix">s</span></span>
              <input type="number" min={1} step={1} data-pref="chunkMs" value={numText(draft.chunkMs, 1000)} placeholder={`${r.builtinChunkMs / 1000}(default)`} onChange={(e) => num("chunkMs", e.target.value, 1000)} />
            </label>
            <label className="field">
              <span className="field-label">Image jobs in parallel</span>
              <input type="number" min={1} max={32} step={1} data-pref="imageJobs" value={numText(draft.imageJobs)} placeholder={`${r.builtinImageJobs}(default)`} onChange={(e) => num("imageJobs", e.target.value)} />
            </label>
            <label className="field">
              <span className="field-label">Export jobs in parallel</span>
              <input type="number" min={1} max={32} step={1} data-pref="renderJobs" value={numText(draft.renderJobs)} placeholder={`${r.builtinRenderJobs}(default)`} onChange={(e) => num("renderJobs", e.target.value)} />
            </label>
          </div>
        </section>

        <section className="prefs-group" data-prefs-group="root">
          <div className="prefs-title">Projects folder</div>
          {root ? (
            <div className="row" style={{ flexWrap: "wrap", gap: 6 }}>
              <span className="mono small-text st-root" title={root.root}>{root.root}</span>
              <button className="btn ghost small" onClick={() => void changeRoot("pick")}>Change…</button>
              {!root.isDefault && (
                <button className="btn ghost small" onClick={() => void changeRoot("default")} title={root.defaultRoot}>Use default</button>
              )}
              <button className="btn ghost small" onClick={() => void api.reveal(root.root).catch((e) => setError(errorText(e)))}>Show in Finder</button>
            </div>
          ) : (
            <span className="dim">…</span>
          )}
          <span className="dim small-text">Takes effect immediately; existing projects are not moved.</span>
        </section>

        <section className="prefs-group" data-prefs-group="status">
          <div className="prefs-title">
            Status <span className="dim small-text">Read-only: what is actually in use now</span>
            <button className="btn ghost small" disabled={checking} onClick={() => void check()} style={{ marginLeft: "auto" }}>
              {checking ? "Checking…" : "Check again"}
            </button>
          </div>
          {status === null ? (
            <span className="dim">Checking…</span>
          ) : (
            <ul className="prefs-status" data-prefs-status>
              {status.map((s) => (
                <li key={s.id} className={s.found ? "ok" : "missing"} data-tool={s.id} data-found={s.found}>
                  <span className="prefs-mark" aria-label={s.found ? "found" : "missing"}>{s.found ? "✓" : "✗"}</span>
                  <span className="prefs-tool">{s.label}</span>
                  <span className="dim small-text">{s.id === "apiKey"
                      ? endpoint
                        ? endpointStatusText(endpoint, originText(s.origin, s.label))
                        : s.found ? `Found (${originText(s.origin, "ANTHROPIC_API_KEY")}; not stored here)` : "Not found"
                      : originText(s.origin, null)}</span>
                  {s.path && <span className="mono small-text prefs-path" title={s.path}>{s.path}</span>}
                  {s.version && <span className="dim small-text prefs-path" title={s.version}>{s.version}</span>}
                  {s.hint && <span className={`small-text prefs-hint${s.found ? " dim" : ""}`}>{s.hint}</span>}
                  {s.id === "apiKey" && endpoint && endpointNotes(endpoint).map((n) => <span key={n} className="small-text prefs-hint" data-endpoint-note>{n}</span>)}
                  {s.id === "apiKey" && endpoint && (
                    <span className="row" style={{ gap: 8, flexWrap: "wrap" }}>
                      <button className="btn ghost small" disabled={probe.busy} onClick={() => void testConnection()} data-endpoint-test>
                        {probe.busy ? "Testing…" : "Test connection"}
                      </button>
                      <span className="dim small-text">
                        {endpoint.custom ? "Only tries to connect to the address above" : "Only tries to connect to api.anthropic.com:443"}; nothing is sent and no key is included.
                      </span>
                      {probe.text && <span className={`small-text${probe.ok ? "" : " prefs-hint"}`} role="status" data-endpoint-result>{probe.text}</span>}
                    </span>
                  )}
                </li>
              ))}
            </ul>
          )}
        </section>

        {error && <span className="field-error" role="alert">{error}</span>}
        {view.file && <span className="dim small-text mono" title="Settings file">{view.file}</span>}
        <div className="st-modal-foot">
          {saved && !dirty && <span className="dim">Saved and in effect.</span>}
          <span className="spacer" />
          <button className="btn ghost" disabled={saving} onClick={onClose}>{dirty ? "Cancel" : "Close"}</button>
          <button className="btn primary" disabled={saving || !dirty} onClick={() => void save()} data-prefs-save>
            {saving ? "Saving…" : "Save"}
          </button>
        </div>
      </div>
    </Modal>
  );
};

/** The toolbar / Home button that opens the dialog (desktop app only: callers check). */
export const PreferencesButton = ({ className = "btn ghost", onClosed }: { className?: string; onClosed?: () => void }) => {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button className={className} onClick={() => setOpen(true)} title="Preferences" data-open-preferences>
        Preferences
      </button>
      {/* On the body: a toolbar with backdrop-filter would otherwise contain the fixed backdrop. */}
      {open &&
        createPortal(
          <PreferencesDialog
            onClose={() => {
              setOpen(false);
              onClosed?.();
            }}
          />,
          document.body,
        )}
    </>
  );
};
