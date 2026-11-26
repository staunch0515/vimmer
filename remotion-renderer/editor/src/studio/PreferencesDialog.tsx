// 偏好设置 (desktop app): tool paths, the engine of new projects, background synthesis, render
// defaults, the projects folder, and a read-only status of every tool. Stored in the app's own
// preferences.json (desktop/src-tauri/src/prefs.rs), never in a timeline. A path set here wins over
// its environment variable, which stays the fallback; each row says where the value in use comes
// from. Saved changes take effect at once (no restart).
import { open } from "@tauri-apps/plugin-dialog";
import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import {
  TOOL_FIELDS, endpointCheck, endpointReport, getPreferences, originText, preferencesStatus, setPreferences,
  type Engine, type Preferences, type PreferencesView, type ToolKey, type ToolStatus,
} from "../prefs";
import {
  DEFAULT_ENDPOINT_MODE, ENDPOINT_MODES, endpointNotes, endpointStatusText, reachabilityText, type EndpointReport,
} from "../endpoint";
import { errorText, useStudioApi } from "./api";
import { DEFAULT_UNDERSTANDING_MODEL, UNDERSTANDING_MODELS } from "./assetInsight";
import { Modal } from "./Modal";
import type { StudioSettings } from "./types";
import "./prefs.css";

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
      <Modal title="偏好设置 Preferences" onClose={onClose} wide>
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
      const v = await setPreferences(draft);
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
    <Modal title="偏好设置 Preferences" onClose={onClose} wide dismissible={!saving}>
      <div className="st-form prefs" data-preferences>
        <p className="dim">
          这台电脑上的设置，保存在应用自己的设置文件里，不进工程。这里填了路径就用它；留空时用环境变量（如 $VIMMER_KOKORO_PYTHON），再没有就用默认位置。改动保存后立即生效。
        </p>

        <section className="prefs-group" data-prefs-group="tools">
          <div className="prefs-title">工具路径</div>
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
                    <button type="button" className="btn small" onClick={() => void pick(f.key, f.kind)}>选择…</button>
                    <button type="button" className="btn small ghost" disabled={!value} onClick={() => set({ [f.key]: null })} title="清除：改用环境变量或默认">
                      清除
                    </button>
                  </div>
                </label>
              </div>
            );
          })}
        </section>

        <section className="prefs-group" data-prefs-group="new">
          <div className="prefs-title">新工程</div>
          <label className="field">
            <span className="field-label">
              默认旁白引擎
              <span className={`prefs-origin ${view.newProjectEngineOrigin}`} data-origin={view.newProjectEngineOrigin}>
                {originText(view.newProjectEngineOrigin, "VIMMER_TTS")}：{view.newProjectEngine}
              </span>
            </span>
            <select
              value={draft.newProjectEngine ?? ""}
              data-pref="newProjectEngine"
              onChange={(e) => set({ newProjectEngine: (e.target.value || null) as Engine | null })}
            >
              <option value="">不指定（新工程跟随 $VIMMER_TTS，否则 Kokoro）</option>
              <option value="kokoro">Kokoro</option>
              <option value="say">say（macOS 系统语音）</option>
            </select>
            <span className="dim small-text">
              选定后写进新建或生成的工程（时间线的 settings.tts.engine），之后在渲染面板里按工程改。已有工程不受影响。
            </span>
          </label>
          <label className="check">
            <input
              type="checkbox"
              checked={draft.backgroundNarration}
              data-pref="backgroundNarration"
              onChange={(e) => set({ backgroundNarration: e.target.checked })}
            />
            <span>后台合成旁白（编辑停下后提前合成，预览和渲染用同一份）</span>
          </label>
        </section>

        <section className="prefs-group" data-prefs-group="understanding">
          <div className="prefs-title">素材分析</div>
          <label className="field">
            <span className="field-label">描述素材用的模型</span>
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
              素材面板的「分析素材…」只在你确认后才把画面截图和本机转写发送到下面「接口地址」所选的接口；费用估算按这里选的模型计算。本机转写始终只在本机进行。
            </span>
          </label>
        </section>

        <section className="prefs-group" data-prefs-group="endpoint">
          <div className="prefs-title">接口地址 API endpoint</div>
          <p className="dim small-text">文案生成、配图、编辑助手、素材分析和按素材出片的请求发到哪里。命令行 vimmer 不受这里影响，仍按环境变量。</p>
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
          {(draft.apiEndpoint ?? DEFAULT_ENDPOINT_MODE) !== (view.stored.apiEndpoint ?? DEFAULT_ENDPOINT_MODE) ? (
            <span className="dim small-text">保存后生效。</span>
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
          <div className="prefs-title">渲染默认值</div>
          <p className="dim small-text">渲染面板里留在「默认」的项用这里的值；面板里为某个文件改过的值仍优先。</p>
          <div className="prefs-3">
            <label className="field">
              <span className="field-label">分块长度 <span className="suffix">秒</span></span>
              <input type="number" min={1} step={1} data-pref="chunkMs" value={numText(draft.chunkMs, 1000)} placeholder={`${r.builtinChunkMs / 1000}（默认）`} onChange={(e) => num("chunkMs", e.target.value, 1000)} />
            </label>
            <label className="field">
              <span className="field-label">图片并行数</span>
              <input type="number" min={1} max={32} step={1} data-pref="imageJobs" value={numText(draft.imageJobs)} placeholder={`${r.builtinImageJobs}（默认）`} onChange={(e) => num("imageJobs", e.target.value)} />
            </label>
            <label className="field">
              <span className="field-label">渲染并行数</span>
              <input type="number" min={1} max={32} step={1} data-pref="renderJobs" value={numText(draft.renderJobs)} placeholder={`${r.builtinRenderJobs}（默认）`} onChange={(e) => num("renderJobs", e.target.value)} />
            </label>
          </div>
        </section>

        <section className="prefs-group" data-prefs-group="root">
          <div className="prefs-title">工程文件夹</div>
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
          <span className="dim small-text">立即生效；已有工程不会被移动。</span>
        </section>

        <section className="prefs-group" data-prefs-group="status">
          <div className="prefs-title">
            状态 <span className="dim small-text">只读：现在实际用的是哪个</span>
            <button className="btn ghost small" disabled={checking} onClick={() => void check()} style={{ marginLeft: "auto" }}>
              {checking ? "检测中…" : "重新检测"}
            </button>
          </div>
          {status === null ? (
            <span className="dim">检测中…</span>
          ) : (
            <ul className="prefs-status" data-prefs-status>
              {status.map((s) => (
                <li key={s.id} className={s.found ? "ok" : "missing"} data-tool={s.id} data-found={s.found}>
                  <span className="prefs-mark" aria-label={s.found ? "found" : "missing"}>{s.found ? "✓" : "✗"}</span>
                  <span className="prefs-tool">{s.label}</span>
                  <span className="dim small-text">{s.id === "apiKey"
                      ? endpoint
                        ? endpointStatusText(endpoint, originText(s.origin, s.label))
                        : s.found ? `已找到（${originText(s.origin, "ANTHROPIC_API_KEY")}；不保存在这里）` : "未找到"
                      : originText(s.origin, null)}</span>
                  {s.path && <span className="mono small-text prefs-path" title={s.path}>{s.path}</span>}
                  {s.version && <span className="dim small-text prefs-path" title={s.version}>{s.version}</span>}
                  {s.hint && <span className={`small-text prefs-hint${s.found ? " dim" : ""}`}>{s.hint}</span>}
                  {s.id === "apiKey" && endpoint && endpointNotes(endpoint).map((n) => <span key={n} className="small-text prefs-hint" data-endpoint-note>{n}</span>)}
                  {s.id === "apiKey" && endpoint && (
                    <span className="row" style={{ gap: 8, flexWrap: "wrap" }}>
                      <button className="btn ghost small" disabled={probe.busy} onClick={() => void testConnection()} data-endpoint-test>
                        {probe.busy ? "测试中…" : "测试连接"}
                      </button>
                      <span className="dim small-text">
                        {endpoint.custom ? "只尝试连接上面的地址" : "只尝试连接 api.anthropic.com:443"}，不发送任何内容，也不带密钥。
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
        {view.file && <span className="dim small-text mono" title="设置文件">{view.file}</span>}
        <div className="st-modal-foot">
          {saved && !dirty && <span className="dim">已保存，已生效。</span>}
          <span className="spacer" />
          <button className="btn ghost" disabled={saving} onClick={onClose}>{dirty ? "Cancel" : "Close"}</button>
          <button className="btn primary" disabled={saving || !dirty} onClick={() => void save()} data-prefs-save>
            {saving ? "Saving…" : "保存"}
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
      <button className={className} onClick={() => setOpen(true)} title="偏好设置 Preferences" data-open-preferences>
        偏好设置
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
