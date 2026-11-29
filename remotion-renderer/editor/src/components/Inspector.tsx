import type { Dispatch } from "react";
import type { SubtitleCue, VideoTimeline } from "../../../src/types/timeline";
import { timecode, type Selection, sortCues } from "../model";
import { boxOf } from "../subtitleBox";
import type { Action } from "../state";
import { useEffect } from "react";
import { AssistantPanel } from "./AssistantPanel";
import { BrandEditor } from "./BrandPanel";
import type { AvatarController } from "./AvatarFields";
import type { CheckFinding } from "../renderOptions";
import { BeatSyncFields, type BeatStatus } from "./SoundPanel";
import type { DetectedBeats } from "../beats";
import { MoodMusicFields, MusicModeSwitch } from "./MusicPanel";
import type { MusicLibrary, PickedTrack } from "../music";
import type { ListenProps } from "./ListenButton";
import { VoiceoverPanel, type VoicePanelProps } from "./VoiceoverPanel";
import { displayToCue, type TimeMap } from "../timeMap";
import { derivedLabel, isDerived, optedOut } from "../derivedSubtitles";
import { Empty, Field, MediaInput, NumField } from "./fields";
import { SceneEditor } from "./inspector/SceneEditor";

// The field primitives moved to ./fields (P2 batch C); other panels import them from here.
export { CommitNumField, Field, MediaInput, NumField, RefText } from "./fields";

export type InspectorTab = "scene" | "subtitles" | "music" | "voice" | "brand" | "assistant";

type Props = {
  timeline: VideoTimeline;
  selection: Selection;
  tab: InspectorTab;
  setTab: (tab: InspectorTab) => void;
  playheadMs: number;
  dispatch: Dispatch<Action>;
  onSelect: (s: Selection) => void;
  onAddSubtitle: () => void;
  /**
   * Makes a chosen file the background clip of a scene and fits the scene to it (App.tsx
   * assignSceneClip). Missing: the clip is only set.
   */
  onSceneClip?: (index: number, path: string) => void;
  /** "Save to my library…" on a scene (desktop app, a project open). Missing: no button. */
  onSaveToLibrary?: (index: number) => void;
  beats: DetectedBeats | null;
  beatStatus: BeatStatus;
  onDetectBeats: () => void;
  musicLibrary: MusicLibrary | { error: string } | null;
  onLoadMusicLibrary: () => void;
  pickedTrack: PickedTrack | null;
  pickError: string | null;
  /** URL for a public-relative file (auditioning a music track). */
  audioUrl: (path: string) => string;
  /** Moves the playhead to a timeline time in ms (display time: the resolved timeline's). */
  onSeekMs?: (ms: number) => void;
  /** Display time of each saved scene (timeMap.ts). Missing: the saved lengths. */
  timeMap?: TimeMap;
  /** Changes when another document is opened (the assistant's chat starts over). */
  docKey: number;
  /** 试听: hearing a scene's narration before a render. Missing: no Listen button. */
  listen?: ListenProps;
  /** The voice-over track (旁白音轨). Missing: no 旁白 tab. */
  voice?: VoicePanelProps;
  /** 数字人讲解人: engine, status and job; the latest check's findings for one-click fixes. */
  avatar?: { av: AvatarController; findings: CheckFinding[]; onCheck?: () => void };
  /** Derived subtitles (step 11): what waits for recognition, and the actions. Missing: none. */
  derived?: DerivedProps;
};

/** The Subtitles tab's derived-subtitle state and actions (App.tsx). */
export type DerivedProps = {
  /** Auto-subtitles are on (`settings.subtitles.auto` not `off`). */
  on: boolean;
  /** Some speech would get cues once recognized ("字幕待生成"). */
  pending: boolean;
  /** Speech sources not recognized yet (of which the sound of video clips). */
  waiting: { waiting: number; clips: number };
  /** The resolution shown is of an older edit (the list may change). */
  stale: boolean;
  /** "识别视频原声": recognize what derived subtitles wait for. Missing: not possible here. */
  onRecognize?: () => void;
  recognizing: { busy: boolean; error: string | null };
  /** Drop every derived cue (they are made again); `allow`: also where the user had deleted one. */
  onRegenerate: (allow: boolean) => void;
};

export const Inspector = (props: Props) => {
  const { tab, setTab } = props;
  return (
    <aside className="inspector panel">
      <div className="tabs" role="tablist">
        <button role="tab" aria-selected={tab === "scene"} className={tab === "scene" ? "tab active" : "tab"} onClick={() => setTab("scene")}>
          Scene
        </button>
        <button role="tab" aria-selected={tab === "subtitles"} className={tab === "subtitles" ? "tab active" : "tab"} onClick={() => setTab("subtitles")}>
          Subtitles <span className="count">{props.timeline.subtitles.length}</span>
        </button>
        <button role="tab" aria-selected={tab === "music"} className={tab === "music" ? "tab active" : "tab"} onClick={() => setTab("music")}>
          Music
        </button>
        {props.voice && (
          <button role="tab" aria-selected={tab === "voice"} className={tab === "voice" ? "tab active" : "tab"} onClick={() => setTab("voice")} data-tab="voice">
            Voice-over <span className="count">{props.timeline.voiceover?.length ?? 0}</span>
          </button>
        )}
        <button role="tab" aria-selected={tab === "brand"} className={tab === "brand" ? "tab active" : "tab"} onClick={() => setTab("brand")} data-tab="brand">
          Style
        </button>
        <button role="tab" aria-selected={tab === "assistant"} className={tab === "assistant" ? "tab active" : "tab"} onClick={() => setTab("assistant")}>
          Assistant
        </button>
      </div>
      <div className="inspector-body">
        {tab === "scene" && <SceneEditor {...props} />}
        {tab === "subtitles" && <SubtitleEditor {...props} />}
        {tab === "music" && <MusicEditor {...props} />}
        {tab === "voice" && props.voice && <VoiceoverPanel {...props} voice={props.voice} />}
        {tab === "brand" && <BrandEditor timeline={props.timeline} selection={props.selection} dispatch={props.dispatch} av={props.avatar?.av} />}
        {/* Stays mounted so the chat and a pending proposal survive switching tabs. */}
        <div hidden={tab !== "assistant"}>
          <AssistantPanel timeline={props.timeline} selection={props.selection} dispatch={props.dispatch} docKey={props.docKey} />
        </div>
      </div>
    </aside>
  );
};

const SubtitleEditor = ({ timeline, selection, playheadMs, dispatch, onSelect, onAddSubtitle, timeMap, derived }: Props) => {
  const sorted = sortCues(timeline.subtitles);
  const selectedIndex = selection.kind === "subtitle" ? selection.index : -1;
  const cue: SubtitleCue | undefined = timeline.subtitles[selectedIndex];
  // A derived cue is in video time; made the user's it is saved where it shows (timeMap.ts).
  const toCue = timeMap ? (ms: number) => displayToCue(timeMap, ms) : undefined;
  const patch = (p: Partial<SubtitleCue>) => {
    const timed: Partial<SubtitleCue> = { ...p };
    if (cue && isDerived(cue) && toCue) {
      if (p.start_ms !== undefined) timed.start_ms = toCue(p.start_ms);
      if (p.end_ms !== undefined) timed.end_ms = Math.max(0, p.end_ms + (toCue(cue.start_ms) - cue.start_ms));
    }
    dispatch({ type: "patchSubtitle", index: selectedIndex, patch: timed, toCue });
  };
  const derivedCount = timeline.subtitles.filter(isDerived).length;
  const offFor = optedOut(timeline);

  return (
    <div className="form">
      <button className="btn primary small full" onClick={onAddSubtitle}>+ Cue at playhead ({timecode(playheadMs)})</button>
      {derived && (derived.on || derivedCount > 0) && (
        <div className="derived-subtitles" data-derived-subtitles>
          <div className="section-title">Auto subtitles</div>
          <p className="hint dim">
            {derivedCount > 0 ? `${derivedCount} generated from speech (marked as auto-generated). ` : ""}
            If you edit one (text, timing, line breaks) it becomes your own subtitle and regenerating will not overwrite it; after you delete one, that scene is no longer auto-generated.
            {offFor.length > 0 ? ` Scenes with auto subtitles turned off: ${offFor.join(", ")}.` : ""}
          </p>
          {derived.pending && (
            <p className="hint warn" data-subtitles-pending>
              Subtitles pending: {derived.waiting.waiting > 0 ? `${derived.waiting.waiting} speech segments not yet recognized` : "narration not yet synthesized"}
              {derived.waiting.clips > 0 ? ` (${derived.waiting.clips} of them are video audio)` : ""}. Speech is recognized in the background a moment after you stop editing (and in any case when rendering); subtitles follow the result.
            </p>
          )}
          {derived.stale && <p className="hint dim">Timing is updating; the list may still change.</p>}
          <div className="row">
            {derived.onRecognize && (
              <button className="btn small" data-recognize-speech disabled={derived.recognizing.busy} onClick={derived.onRecognize}>
                {derived.recognizing.busy ? "Recognizing…" : "Recognize video audio"}
              </button>
            )}
            <button className="btn ghost small" data-regenerate-subtitles disabled={derivedCount === 0 && offFor.length === 0} onClick={() => derived.onRegenerate(false)}>
              Regenerate
            </button>
            {offFor.length > 0 && (
              <button className="btn ghost small" onClick={() => derived.onRegenerate(true)}>Regenerate (including deleted scenes)</button>
            )}
          </div>
          {derived.recognizing.error && <p className="hint error">Recognition failed: {derived.recognizing.error.slice(0, 200)}</p>}
        </div>
      )}
      <div className="section-title">Cues</div>
      {sorted.length === 0 && <Empty title="No subtitles yet" hint="Add a cue at the playhead, or import an SRT from the CLI." />}
      <ul className="cue-list">
        {sorted.map((c) => {
          const i = timeline.subtitles.indexOf(c);
          const tag = derivedLabel(c);
          return (
            <li key={i}>
              <button className={[i === selectedIndex ? "cue active" : "cue", tag ? "auto" : ""].join(" ").trim()} onClick={() => onSelect({ kind: "subtitle", index: i })} title={tag ? `${tag}: generated from speech; editing it makes it your own subtitle` : undefined}>
                <span className="mono dim">{timecode(c.start_ms)}</span>
                <span className="cue-text">{c.text}</span>
                {tag && <span className="badge auto" data-derived-cue>{tag}</span>}
              </button>
            </li>
          );
        })}
      </ul>
      {cue && (
        <>
          <div className="section-title">Selected cue{isDerived(cue) ? ` (${derivedLabel(cue)})` : ""}</div>
          {isDerived(cue) && <p className="hint dim">Generated from speech. Editing it makes it your own subtitle; after deleting it, that scene no longer gets auto subtitles.</p>}
          <Field label="Text">
            <textarea rows={2} value={cue.text} onChange={(e) => patch({ text: e.target.value })} />
          </Field>
          <div className="two-col">
            <Field label="Start" suffix="ms">
              <input type="number" min={0} step={10} value={cue.start_ms} onChange={(e) => patch({ start_ms: Math.max(0, Number(e.target.value) || 0) })} />
            </Field>
            <Field label="End" suffix="ms">
              <input type="number" min={0} step={10} value={cue.end_ms} onChange={(e) => patch({ end_ms: Math.max(0, Number(e.target.value) || 0) })} />
            </Field>
          </div>
          <button className="btn danger small" onClick={() => dispatch({ type: "deleteSubtitle", index: selectedIndex, toCue })}>Delete cue</button>
        </>
      )}
      <SubtitlePosition timeline={timeline} dispatch={dispatch} />
    </div>
  );
};

/** Where every cue sits (`subtitle_box`): fields, and the reset to the built-in place. */
const SubtitlePosition = ({ timeline, dispatch }: { timeline: VideoTimeline; dispatch: Dispatch<Action> }) => {
  const box = boxOf(timeline.subtitle_box, timeline.resolution);
  const set = (p: Partial<typeof box>) => dispatch({ type: "setSubtitleBox", box: { ...box, ...p } });
  return (
    <div data-subtitle-position>
      <div className="section-title">Position <span className="dim">all cues</span></div>
      <div className="dim">
        {timeline.subtitle_box ? "Moved." : "Built-in place."} Select a cue, then drag its box in the preview or use the arrow keys (Shift: 10 px).
      </div>
      <div className="two-col">
        <NumField
          label="X"
          hint="center"
          value={Math.round(box.x * 1000) / 1000}
          step={0.01}
          validate={(v) => (v >= 0 && v <= 1 ? null : "0 to 1")}
          onCommit={(v) => set({ x: v })}
        />
        <NumField
          label="Y"
          hint="bottom edge"
          value={Math.round(box.y * 1000) / 1000}
          step={0.01}
          validate={(v) => (v > 0 && v <= 1 ? null : "above 0, at most 1")}
          onCommit={(v) => set({ y: v })}
        />
      </div>
      <button className="btn ghost small" disabled={!timeline.subtitle_box} onClick={() => dispatch({ type: "setSubtitleBox", box: null })}>
        Reset to the built-in place
      </button>
    </div>
  );
};

const MusicEditor = (props: Props) => {
  const { timeline, dispatch, beats, beatStatus, onDetectBeats, musicLibrary, onLoadMusicLibrary, pickedTrack, pickError, audioUrl } = props;
  const music = timeline.music;
  useEffect(() => {
    if (!musicLibrary) onLoadMusicLibrary();
  }, [musicLibrary, onLoadMusicLibrary]);
  const library = musicLibrary && !("error" in musicLibrary) ? musicLibrary : null;
  const libraryError = musicLibrary && "error" in musicLibrary ? musicLibrary.error : null;
  const firstMood = library?.main_moods.includes("calm") ? "calm" : library?.main_moods[0] ?? "calm";
  if (!music) {
    return (
      <div className="form">
        <Empty title="No background music" hint="Music loops under the whole video and fades at the ends." />
        <Field label="Music file" hint="Path relative to public/">
          <MediaInput
            kind="audio"
            value=""
            placeholder="assets/music.mp3"
            onChange={(source) => source && dispatch({ type: "setMusic", music: { source, volume: 0.3, fade_in_ms: 0, fade_out_ms: 0 } })}
          />
        </Field>
        <button
          className="btn small"
          data-music-add-mood
          onClick={() => dispatch({ type: "setMusic", music: { pick: { mood: firstMood }, volume: 0.3, fade_in_ms: 0, fade_out_ms: 0 } })}
        >
          Or pick music by mood…
        </button>
        {libraryError && <span className="field-error">{libraryError}</span>}
      </div>
    );
  }
  const patch = (p: Partial<typeof music>) => dispatch({ type: "patchMusic", patch: p });
  // Beat sync works on the file the render will play (the chosen track for a pick).
  const playing = music.pick ? (pickedTrack ? { ...music, pick: undefined, source: pickedTrack.track.source } : null) : music;
  return (
    <div className="form">
      <div className="section-title">Background music</div>
      <MusicModeSwitch music={music} patch={patch} firstMood={firstMood} pickedTrack={pickedTrack} />
      {music.pick ? (
        <MoodMusicFields
          pick={music.pick}
          patch={patch}
          library={library}
          libraryError={libraryError}
          pickedTrack={pickedTrack}
          pickError={pickError}
          audioUrl={audioUrl}
        />
      ) : (
        <Field label="File" hint="Path relative to public/">
          <MediaInput kind="audio" value={music.source ?? ""} placeholder="assets/music.mp3" onChange={(v) => patch({ source: v })} />
        </Field>
      )}
      <Field label="Volume" suffix={`${Math.round(music.volume * 100)} %`}>
        <input
          type="range"
          min={0}
          max={1}
          step={0.05}
          value={music.volume}
          onChange={(e) => patch({ volume: Number(e.target.value) })}
        />
      </Field>
      <div className="two-col">
        <Field label="Fade in" suffix="ms">
          <input type="number" min={0} step={100} value={music.fade_in_ms} onChange={(e) => patch({ fade_in_ms: Math.max(0, Number(e.target.value) || 0) })} />
        </Field>
        <Field label="Fade out" suffix="ms">
          <input type="number" min={0} step={100} value={music.fade_out_ms} onChange={(e) => patch({ fade_out_ms: Math.max(0, Number(e.target.value) || 0) })} />
        </Field>
      </div>
      {playing && <BeatSyncFields music={playing} patch={patch} detected={beats} status={beatStatus} onDetect={onDetectBeats} />}
      <button className="btn danger small" onClick={() => dispatch({ type: "setMusic", music: null })}>Remove music</button>
    </div>
  );
};
