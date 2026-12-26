// "Connect an AI": puts Vimmer into the settings of an AI app on this computer, so that it can make
// videos here when the user asks it to. Paying stays in Vimmer.
import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { aiLinkState, connectAi, type AiApp, type AiLinkState } from "../aiLink";
import { errorText } from "./api";
import { Modal } from "./Modal";

const APPS: Record<AiApp["id"], { name: string; get: string }> = {
  claude: { name: "Claude", get: "claude.ai/download" },
  chatgpt: { name: "ChatGPT", get: "chatgpt.com/download" },
};
const TRY = "Make an ad for my shop with Vimmer.";

const Dialog = ({ onClose }: { onClose: () => void }) => {
  const [state, setState] = useState<AiLinkState | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [fresh, setFresh] = useState<{ id: AiApp["id"]; on: boolean } | null>(null);
  const [copied, setCopied] = useState(false);
  useEffect(() => void aiLinkState().then(setState, (e) => setError(errorText(e))), []);
  const connect = async (id: AiApp["id"], on: boolean) => {
    setBusy(id);
    setError(null);
    try {
      setState(await connectAi(id, on));
      setFresh({ id, on });
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(null);
    }
  };
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(state!.settings);
      setCopied(true);
    } catch (e) {
      setError(errorText(e));
    }
  };
  return (
    <Modal title="Connect an AI" onClose={onClose} wide>
      <div className="st-form" data-connect-ai>
        <p className="dim">Tell your AI what the video is for, and it makes an animated ad here: it writes the storyboard, brings in your pictures, makes the film and corrects it. You watch in Vimmer. Whatever costs money is only ever paid when you agree here.</p>
        {state?.problem && <p className="field-error">{state.problem}</p>}
        {state?.apps.map((a) => (
          <div key={a.id} className="st-row" data-ai-app={a.id}>
            <b>{APPS[a.id].name}</b>
            <span className="dim">{!a.here ? `Not found on this computer (${APPS[a.id].get})` : a.connected ? "Connected" : "Not connected"}</span>
            <span className="spacer" />
            {a.here && (a.connected
              ? <button type="button" className="btn small ghost" disabled={busy !== null} onClick={() => void connect(a.id, false)}>Disconnect</button>
              : <button type="button" className="btn small primary" disabled={busy !== null || !!state.problem} onClick={() => void connect(a.id, true)}>Connect</button>)}
          </div>
        ))}
        {fresh && (
          <p data-ai-next>
            {fresh.on
              ? <>Now quit {APPS[fresh.id].name} completely and open it again. Then write to it: <b>“{TRY}”</b></>
              : <>{APPS[fresh.id].name} stops using Vimmer when you open it the next time.</>}
          </p>
        )}
        <details>
          <summary>Another AI app</summary>
          <p className="dim">Any AI app that can use local MCP servers works. Add a server there with these settings:</p>
          <pre className="mono small-text" style={{ whiteSpace: "pre-wrap", overflowWrap: "anywhere", userSelect: "text" }}>{state?.settings}</pre>
          <button type="button" className="btn small" disabled={!state || !!state.problem} onClick={() => void copy()}>{copied ? "Copied" : "Copy"}</button>
        </details>
        {error && <span className="field-error">{error}</span>}
      </div>
    </Modal>
  );
};

export const ConnectAiButton = () => {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" className="btn ghost" onClick={() => setOpen(true)} data-open-connect-ai>Connect an AI</button>
      {open && createPortal(<Dialog onClose={() => setOpen(false)} />, document.body)}
    </>
  );
};
