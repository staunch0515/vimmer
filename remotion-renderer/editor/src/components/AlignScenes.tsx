// 「按旁白对齐场景」: listens to a voice-over clip (local whisper), shows the proposed scene lengths
// old → new, and applies them as one undo step. Scenes outside the clip are never changed.
import { useState, type Dispatch } from "react";
import type { VideoTimeline } from "../../../src/types/timeline";
import type { Action } from "../state";
import { alignScenes, type AlignResult } from "../align";
import { clipsOf } from "../voiceover";

const s = (ms: number) => `${(ms / 1000).toFixed(2)} s`;

export const AlignScenes = ({ timeline, dispatch, clipId }: { timeline: VideoTimeline; dispatch: Dispatch<Action>; clipId: string | null }) => {
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<(AlignResult & { ok: true }) | null>(null);
  const [error, setError] = useState<string | null>(null);
  const clips = clipsOf(timeline);
  const clip = clips.find((c) => c.id === clipId) ?? clips[0];
  if (!clip) return null;
  const run = async () => {
    setBusy(true);
    setError(null);
    setResult(null);
    const got = await alignScenes(JSON.stringify(timeline), clip.id);
    setBusy(false);
    if (got.ok) setResult(got);
    else setError(got.error);
  };
  const ids = timeline.scenes.map((sc) => sc.id);
  const stale = result !== null && (result.durations.length !== ids.length || result.changes.some((c) => ids[c.index] !== c.id));
  const changed = result?.changes.filter((c) => c.new_ms !== c.old_ms) ?? [];
  return (
    <div className="align-box" data-align>
      <button className="btn small" disabled={busy} onClick={() => void run()} data-align-run>
        {busy ? "Listening to the narration… (may take a minute)" : `Align scenes to the narration (${clip.id})`}
      </button>
      <span className="dim small-text">Suggests scene lengths from where each sentence falls in the narration, so cuts land between sentences.</span>
      {error && <span className="field-error" role="alert">{error}</span>}
      {result && (
        <div className="align-result">
          <table className="align-table">
            <thead>
              <tr><th>Scene</th><th>Now</th><th>Suggested</th><th>Sentence</th></tr>
            </thead>
            <tbody>
              {result.changes.map((c) => (
                <tr key={c.index} className={c.new_ms === c.old_ms ? "dim" : ""} data-align-row={c.id}>
                  <td>{c.id}</td>
                  <td className="mono">{s(c.old_ms)}</td>
                  <td className="mono">{c.new_ms === c.old_ms ? "Unchanged" : s(c.new_ms)}</td>
                  <td className="mono dim">{c.said_from_ms === null ? "Not heard" : `${s(c.said_from_ms)}–${s(c.said_to_ms ?? c.said_from_ms)}`}</td>
                </tr>
              ))}
            </tbody>
          </table>
          {result.notes.map((n) => <span key={n} className="dim small-text">{n}</span>)}
          {stale && <span className="field-error">The scenes have changed. Align again.</span>}
          <div className="button-row">
            <button
              className="btn primary small"
              disabled={stale || changed.length === 0}
              onClick={() => {
                dispatch({ type: "setSceneDurations", durations: result.durations, ids });
                setResult(null);
              }}
              data-align-apply
            >
              {changed.length === 0 ? "Already aligned" : `Apply (changes ${changed.length} ${changed.length === 1 ? "scene" : "scenes"}; can be undone)`}
            </button>
            <button className="btn ghost small" onClick={() => setResult(null)}>Cancel</button>
          </div>
        </div>
      )}
    </div>
  );
};
