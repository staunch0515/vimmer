// The History tab of a project: the saved versions of its timeline (every save leaves one, see
// desktop `history.rs`), newest first by day, and "Restore" to bring one back. Restoring keeps the
// current state as a version first and is one undo step, so nothing is lost. The "Save
// automatically" switch lives here too.
import { useEffect, useState } from "react";
import { errorText, useStudioApi } from "./api";
import { KIND_LABEL, byDay, clockLabel, versionFacts } from "./history";
import type { VersionInfo } from "./types";

type Props = {
  dir: string;
  /** Bumped after every save of the project: the list is read again. */
  refreshKey: number;
  /** Whether the editor holds changes not saved yet. */
  dirty: boolean;
  autosave: boolean;
  onAutosave: (on: boolean) => void;
  /** Brings a version back into the editor. */
  onRestore: (v: VersionInfo) => Promise<void>;
};

export const HistoryPanel = ({ dir, refreshKey, dirty, autosave, onAutosave, onRestore }: Props) => {
  const api = useStudioApi();
  const [versions, setVersions] = useState<VersionInfo[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    api
      .projectHistory(dir)
      .then((v) => live && (setVersions(v), setError(null)))
      .catch((e) => live && (setVersions([]), setError(errorText(e))));
    return () => {
      live = false;
    };
  }, [api, dir, refreshKey]);

  const restore = async (v: VersionInfo) => {
    setBusy(v.id);
    setError(null);
    try {
      await onRestore(v);
    } catch (e) {
      setError(errorText(e));
    }
    setBusy(null);
  };

  const now = Date.now();
  return (
    <div className="st-renders" data-history>
      <div className="st-panel-head">
        <span className="section-label">History</span>
        <span className="dim">{versions ? versions.length : ""}</span>
        <span className="spacer" />
        <label className="st-autosave" title="Save the project by itself a moment after each change, and when you leave it">
          <input type="checkbox" checked={autosave} onChange={(e) => onAutosave(e.target.checked)} data-autosave />
          Save automatically
        </label>
      </div>
      {error && (
        <div className="st-inline bad" role="alert">
          {error}
        </div>
      )}
      <div className="st-asset-scroll">
        {versions === null ? (
          <p className="dim st-pad">Loading…</p>
        ) : versions.length === 0 ? (
          <div className="st-drop-hint">
            <p>No saved versions yet</p>
            <p className="dim">Each save keeps a version here, and saving by itself keeps one every couple of minutes, so you can go back to any of them.</p>
          </div>
        ) : (
          byDay(versions, now).map(({ day, versions: list }) => (
            <div key={day}>
              <div className="section-label st-history-day">{day}</div>
              <ul className="st-render-list">
                {list.map((v) => {
                  const current = v.id === versions[0].id && !dirty;
                  return (
                    <li key={v.id} className="st-render" data-version={v.id}>
                      <div className="st-render-text">
                        <div className="st-render-when">
                          {clockLabel(v.savedMs)}
                          <span className={`st-tag${v.kind === "manual" ? " ok" : ""}`}>{KIND_LABEL[v.kind]}</span>
                          {current && <span className="st-tag">Current</span>}
                        </div>
                        <div className="dim">{versionFacts(v)}</div>
                        {!current && (
                          <div className="st-actions">
                            <button className="btn ghost small" disabled={busy !== null} onClick={() => void restore(v)} data-restore={v.id}>
                              {busy === v.id ? "Restoring…" : "Restore"}
                            </button>
                          </div>
                        )}
                      </div>
                    </li>
                  );
                })}
              </ul>
            </div>
          ))
        )}
      </div>
    </div>
  );
};
