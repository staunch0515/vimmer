// 🎙 Recording one scene (录这一幕): the scene's script to read, a take, and keeping it as the
// scene's own audio (本幕音频). Keeping is one undo step; a take longer than the scene can lengthen
// the scene in the same step, so nothing is cut at the scene end.
import { useState, type Dispatch } from "react";
import type { Scene } from "../../../src/types/timeline";
import type { Action } from "../state";
import { useRecorder, saveTake } from "../recorder";
import { scriptOf } from "../recording";
import { RecordControls } from "./RecordControls";
import { audioChanging } from "../mediaGate";
import { TAIL_MS } from "../narration";

export const SceneRecorder = ({
  scene,
  index,
  dispatch,
  keepPatch,
  startOpen = false,
  script: scriptOverride,
}: {
  scene: Scene;
  index: number;
  dispatch: Dispatch<Action>;
  /** Also set when the take is kept (the 声音 section clears the narration: the take is the voice). */
  keepPatch?: Partial<Scene>;
  /** Shows the recorder at once instead of the 🎙 button. */
  startOpen?: boolean;
  /** What to read (default: the scene's spoken line, else its text). */
  script?: string;
}) => {
  const [open, setOpen] = useState(startOpen);
  const rec = useRecorder();
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [stretch, setStretch] = useState(true);
  const script = scriptOverride ?? scriptOf(scene);
  if (!open) {
    return (
      <button className="btn small" onClick={() => setOpen(true)} data-scene-record>
        🎙 Record this scene
      </button>
    );
  }
  const take = rec.take;
  const needed = take ? take.ms + TAIL_MS : 0;
  const longer = take !== null && needed > scene.duration_ms;
  const keep = async () => {
    if (!take) return null;
    setSaving(true);
    setSaveError(null);
    const saved = await saveTake(scene.id, take.wav);
    setSaving(false);
    if ("error" in saved) {
      setSaveError(saved.error);
      return saved.error;
    }
    // Stop the take's playback and hold the preview before the timeline's audio changes.
    rec.discard();
    audioChanging();
    dispatch({
      type: "patchScene",
      index,
      patch: { ...keepPatch, audio: { source: saved.path, offset_ms: 0 }, ...(longer && stretch ? { duration_ms: needed } : {}) },
    });
    setOpen(false);
    return null;
  };
  return (
    <div className="rec-panel" data-scene-recorder>
      <div className="rec-head">
        <strong>🎙 Record this scene</strong>
        <button className="btn ghost small" onClick={() => { rec.discard(); setOpen(false); }}>Close</button>
      </div>
      <p className={script ? "rec-script" : "rec-script dim"}>{script || "This scene has no text. Just speak, or write the lines first."}</p>
      <RecordControls
        rec={rec}
        startLabel="Start recording (3 s countdown)"
        keepLabel="Keep as this scene’s audio"
        onKeep={keep}
        saving={saving}
        saveError={saveError}
        takeNote={
          longer ? (
            <label className="check small-text">
              <input type="checkbox" checked={stretch} onChange={(e) => setStretch(e.target.checked)} />
              <span>
                Longer than this scene ({(scene.duration_ms / 1000).toFixed(1)} s) and would be cut off; also lengthen the scene to {(needed / 1000).toFixed(1)} s
              </span>
            </label>
          ) : null
        }
      />
      {scene.audio && <p className="dim small-text">Keeping it replaces the scene’s current audio (can be undone).</p>}
    </div>
  );
};
