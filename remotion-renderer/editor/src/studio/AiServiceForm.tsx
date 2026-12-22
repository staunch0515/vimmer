// Preferences → AI service → "Another AI service": which one, its key, the model. The address and
// the model are part of the preferences draft; the key goes straight to the system keychain.
import { forwardRef, useEffect, useImperativeHandle, useState } from "react";
import type { Preferences } from "../prefs";
import { AI_SERVICES, aiKeyState, aiModels, aiSetKey, aiTest, keyStateText, serviceOf, type AiKeyState } from "../otherAi";
import { errorText } from "./api";

/** Saves a key that was typed but not saved yet (the dialog's Save does this too). */
export type AiServiceHandle = { saveKey: () => Promise<void> };

type Props = { draft: Preferences; set: (p: Partial<Preferences>) => void };

export const AiServiceForm = forwardRef<AiServiceHandle, Props>(({ draft, set }, ref) => {
  const url = draft.aiBaseUrl ?? "";
  const model = draft.aiModel ?? "";
  const known = serviceOf(url);
  const [own, setOwn] = useState(!!url && !known);
  const [key, setKey] = useState("");
  const [state, setState] = useState<AiKeyState | null>(null);
  const [models, setModels] = useState<string[]>([]);
  const [busy, setBusy] = useState<"key" | "models" | "test" | null>(null);
  const [said, setSaid] = useState<{ ok: boolean; text: string } | null>(null);

  useEffect(() => {
    setState(null);
    setModels([]);
    setSaid(null);
    if (!url.trim()) return;
    let live = true;
    // A pause: the address may still be being typed.
    const t = window.setTimeout(() => void aiKeyState(url).then((s) => live && setState(s), () => undefined), 300);
    return () => {
      live = false;
      window.clearTimeout(t);
    };
  }, [url]);

  const saveKey = async () => {
    if (!key.trim() || !url.trim()) return;
    setState(await aiSetKey(url, key));
    setKey("");
  };
  useImperativeHandle(ref, () => ({ saveKey }));

  const run = async (what: "key" | "models" | "test", work: () => Promise<string | null>) => {
    setBusy(what);
    setSaid(null);
    try {
      const text = await work();
      if (text) setSaid({ ok: true, text });
    } catch (e) {
      setSaid({ ok: false, text: errorText(e) });
    } finally {
      setBusy(null);
    }
  };

  return (
    <div className="prefs-ai" data-ai-service>
      <label className="field">
        <span className="field-label">Service</span>
        <select
          value={own ? "own" : known?.id ?? ""}
          data-pref="aiService"
          onChange={(e) => {
            const s = AI_SERVICES.find((x) => x.id === e.target.value);
            setOwn(e.target.value === "own");
            setKey("");
            // A model name belongs to its service.
            set({ aiBaseUrl: s?.baseUrl ?? null, aiModel: null });
          }}
        >
          <option value="" disabled>Choose…</option>
          {AI_SERVICES.map((s) => <option key={s.id} value={s.id}>{s.label}</option>)}
          <option value="own">Another address…</option>
        </select>
      </label>
      {own && (
        <label className="field">
          <span className="field-label">Address <span className="dim">OpenAI-compatible, usually ends with /v1</span></span>
          <input className="mono" value={url} data-pref="aiBaseUrl" placeholder="https://api.example.com/v1" onChange={(e) => set({ aiBaseUrl: e.target.value || null })} />
        </label>
      )}
      {url.trim() && (
        <>
          <label className="field">
            <span className="field-label">API key {state && <span className="dim" data-ai-key-state>{keyStateText(state)}</span>}</span>
            <div className="media-input">
              <input
                type="password"
                autoComplete="off"
                value={key}
                data-ai-key
                placeholder={state?.present ? "Paste a new key to replace it" : "Paste the key"}
                onChange={(e) => setKey(e.target.value)}
              />
              <button type="button" className="btn small" disabled={!key.trim() || !!busy} onClick={() => void run("key", async () => (await saveKey(), null))}>Save key</button>
              <button type="button" className="btn small ghost" disabled={state?.origin !== "preference" || !!busy} onClick={() => void run("key", async () => (setState(await aiSetKey(url, "")), "The key was removed."))}>
                Remove
              </button>
            </div>
          </label>
          <label className="field">
            <span className="field-label">Model <span className="dim">used by every AI feature; “Analyze media” and picture checks need one that can see pictures</span></span>
            <div className="media-input">
              <input className="mono" value={model} list="ai-models" data-pref="aiModel" placeholder={known?.example ?? "the model’s name"} onChange={(e) => set({ aiModel: e.target.value || null })} />
              <button
                type="button"
                className="btn small"
                disabled={!!busy}
                data-ai-models
                onClick={() => void run("models", async () => {
                  await saveKey();
                  const got = await aiModels(url);
                  setModels(got);
                  return got.length ? `${got.length} models: click the box and type to pick one.` : "The service lists no models; type the name.";
                })}
              >
                {busy === "models" ? "Asking…" : "List models"}
              </button>
              <button type="button" className="btn small" disabled={!model.trim() || !!busy} data-ai-test onClick={() => void run("test", async () => {
                await saveKey();
                return `It works: ${await aiTest(url, model)} answered.`;
              })}>
                {busy === "test" ? "Testing…" : "Test"}
              </button>
            </div>
            <datalist id="ai-models">{models.map((m) => <option key={m} value={m} />)}</datalist>
          </label>
          {said && <span className={`small-text${said.ok ? "" : " prefs-hint"}`} role="status" data-ai-said={said.ok ? "ok" : "bad"}>{said.text}</span>}
          <span className="dim small-text">Test sends one short request, which the service may charge a tiny amount for.</span>
        </>
      )}
    </div>
  );
});
