// The 「旁白」 tab: the voice-over track (旁白音轨). Add a clip from a file, record the whole
// voice-over with the teleprompter, align the scene cuts to it, and edit the selected clip.
import { useState, type Dispatch, type ReactNode } from "react";
import type { VideoTimeline } from "../../../src/types/timeline";
import type { Selection } from "../model";
import { timecode } from "../model";
import type { Action } from "../state";
import * as vo from "../voiceover";
import { CommitNumField, Field, MediaInput } from "./fields";
import { refShortName, refTitle } from "../studio/session";

export type VoicePanelProps = {
  lengths: vo.Lengths;
  /** Adds a clip of `source` at the playhead; returns an error message, or null. */
  onAddClip: (source: string) => string | null;
  /** Opens the teleprompter to record the whole voice-over (录制整段旁白). */
  onRecordAll?: () => void;
  /** 按旁白对齐场景: proposes scene lengths from the voice-over. */
  alignControls?: ReactNode;
  /** 移到旁白音轨: the scene's own audio becomes a voice-over clip; returns an error, or null. */
  onMoveSceneAudio: (sceneIndex: number) => string | null;
  /** Per-scene recording (🎙) in the scene inspector. */
  sceneRecorder?: (sceneIndex: number) => ReactNode;
};

type Props = {
  timeline: VideoTimeline;
  selection: Selection;
  playheadMs: number;
  dispatch: Dispatch<Action>;
  onSelect: (s: Selection) => void;
  onSeekMs?: (ms: number) => void;
  voice: VoicePanelProps;
};

export const VoiceoverPanel = ({ timeline, selection, playheadMs, dispatch, onSelect, onSeekMs, voice }: Props) => {
  const clips = vo.clipsOf(timeline);
  const [source, setSource] = useState("");
  const [error, setError] = useState<string | null>(null);
  const selected = selection.kind === "voiceover" ? clips[selection.index] : undefined;
  const index = selection.kind === "voiceover" ? selection.index : -1;
  const { lengths } = voice;

  const add = () => {
    const err = voice.onAddClip(source.trim());
    setError(err);
    if (!err) setSource("");
  };

  return (
    <div className="form" data-voiceover-panel>
      <div className="section-title">Voice-over</div>
      <p className="hint-block dim">
        A voice-over plays on the video's clock across scene cuts; the music ducks under it.
      </p>
      {voice.onRecordAll && (
        <button className="btn primary small" onClick={voice.onRecordAll} data-record-all>
          🎙 Record the whole voice-over (teleprompter)
        </button>
      )}
      <Field label="Add a file" hint={`Added at the playhead, ${timecode(playheadMs)}`}>
        <MediaInput kind="audio" value={source} placeholder="assets/recordings/voice.wav" onChange={setSource} />
      </Field>
      <div className="button-row">
        <button className="btn small" disabled={!source.trim()} onClick={add} data-add-voiceover>
          + Add to voice-over
        </button>
      </div>
      {error && <span className="field-error" role="alert">{error}</span>}
      {voice.alignControls}

      <div className="section-title">Clips <span className="count">{clips.length}</span></div>
      {clips.length === 0 ? (
        <p className="dim">No voice-over yet. Record one, or drag an audio file from the media onto the timeline’s Voice-over track.</p>
      ) : (
        <ul className="vo-list">
          {clips.map((c, i) => (
            <li key={c.id}>
              <button
                className={i === index ? "vo-row active" : "vo-row"}
                onClick={() => {
                  onSelect({ kind: "voiceover", index: i });
                  onSeekMs?.(c.start_ms);
                }}
              >
                <span className="mono">{timecode(c.start_ms)}</span>
                <span className="vo-name" title={refTitle(c.source)}>{refShortName(c.source)}</span>
                <span className="dim mono">{(vo.playedMs(c, lengths) / 1000).toFixed(1)} s{lengths[c.source] === undefined ? "?" : ""}</span>
              </button>
            </li>
          ))}
        </ul>
      )}

      {selected && (
        <>
          <div className="section-title">Clip {selected.id}</div>
          <Field label="File">
            <span className="mono small-text">{refTitle(selected.source)}</span>
          </Field>
          <CommitNumField
            label="Start"
            suffix="ms"
            hint={timecode(selected.start_ms)}
            value={selected.start_ms}
            step={100}
            min={0}
            validate={(v) => (Number.isInteger(v) && v >= 0 ? null : "A whole number, 0 or more.")}
            onCommit={(v) => dispatch({ type: "moveVoiceover", index, startMs: v, lengths })}
          />
          <CommitNumField
            label="Trim start"
            suffix="ms"
            value={selected.trim_start_ms ?? 0}
            step={50}
            min={0}
            validate={(v) => (Number.isInteger(v) && v >= 0 ? null : "A whole number, 0 or more.")}
            onCommit={(v) => dispatch({ type: "trimVoiceover", index, edge: "start", trimMs: v, lengths })}
          />
          <CommitNumField
            label="Trim end"
            suffix="ms"
            value={selected.trim_end_ms ?? 0}
            step={50}
            min={0}
            validate={(v) => (Number.isInteger(v) && v >= 0 ? null : "A whole number, 0 or more.")}
            onCommit={(v) => dispatch({ type: "trimVoiceover", index, edge: "end", trimMs: v, lengths })}
          />
          <Field label="Gain" hint={`×${(selected.gain ?? 1).toFixed(2)}`}>
            <input
              type="range"
              min={0}
              max={vo.MAX_VOICEOVER_GAIN}
              step={0.05}
              value={selected.gain ?? 1}
              onChange={(e) => dispatch({ type: "setVoiceoverGain", index, gain: Number(e.target.value) })}
              data-voiceover-gain
            />
          </Field>
          <div className="button-row">
            <button className="btn ghost small" onClick={() => onSeekMs?.(selected.start_ms)}>⏮ Jump to start</button>
            <button className="btn ghost small danger" onClick={() => dispatch({ type: "deleteVoiceover", index })} data-delete-voiceover>
              Delete clip
            </button>
          </div>
          <p className="dim small-text">
            Length {(vo.playedMs(selected, lengths) / 1000).toFixed(2)} s (file {lengths[selected.source] !== undefined ? `${(lengths[selected.source] / 1000).toFixed(2)} s` : "length unknown"}),
            Covers scenes: {vo.scenesUnder(timeline, selected, lengths).map((i) => timeline.scenes[i].id).join(", ") || "none"}
          </p>
        </>
      )}
    </div>
  );
};
