// 声音: the scene's ONE voice — 合成旁白 / 录音 / 音频文件 / 无 (inspectorModel.ts says which fields
// each choice sets and clears) — with only the chosen source's controls; the clip's own sound
// (视频原声, `video.volume`); the sound effects.
import { useState, type Dispatch } from "react";
import type { Scene, VideoClip } from "../../../../src/types/timeline";
import type { Action } from "../../state";
import {
  VOICE_SOURCES, VOICE_SOURCE_LABEL, chooseVoiceSource, voiceSourceOf, withVoiceFile, type VoiceMemo, type VoiceSource,
} from "../../inspectorModel";
import { spokenText, withSpokenLine } from "../../narration";
import { scriptOf } from "../../recording";
import { refName, refPath, refTitle } from "../../studio/session";
import { ListenButton, type ListenProps } from "../ListenButton";
import { SceneRecorder } from "../SceneRecorder";
import { SfxList } from "../SoundPanel";
import type { VoicePanelProps } from "../VoiceoverPanel";
import { VoicePicker } from "../VoicePicker";
import { Field, MediaInput } from "../fields";
import { Advanced } from "./Section";

/** What a choice cleared, per scene id, for this editing session (switching back restores it). */
const memos = new Map<string, VoiceMemo>();

const HINT: Record<VoiceSource, string> = {
  tts: "渲染时用本机的语音引擎朗读（念台词；没写台词就念屏幕文字）",
  recording: "用麦克风录这一幕，录音保存在工程的 assets/recordings/ 里",
  file: "播放一个音频文件，只在这一幕里播放，到这一幕结束就停",
  none: "这一幕没有人声（背景音乐、视频原声和音效照常）",
};

export const VoiceSection = ({
  scene, index, dispatch, listen, voice,
}: {
  scene: Scene;
  index: number;
  dispatch: Dispatch<Action>;
  listen?: ListenProps;
  voice?: VoicePanelProps;
}) => {
  const patch = (p: Partial<Scene>) => dispatch({ type: "patchScene", index, patch: p });
  const actual = voiceSourceOf(scene, refPath);
  // A choice with nothing to write yet (no recording / file): its controls show, the data waits.
  const [pending, setPending] = useState<VoiceSource | null>(null);
  const shown = pending && pending !== actual ? pending : actual;
  const choose = (choice: VoiceSource) => {
    const r = chooseVoiceSource(scene, choice, memos.get(scene.id) ?? {}, refPath);
    memos.set(scene.id, r.memo);
    setPending(r.pending ? choice : null);
    if (Object.keys(r.patch).length) patch(r.patch);
  };
  const remembered = memos.get(scene.id)?.narration;

  return (
    <>
      <Field label="声音来源 Voice">
        <div className="segmented" role="radiogroup" aria-label="声音来源" data-voice-source={shown}>
          {VOICE_SOURCES.map((s) => (
            <button
              key={s}
              type="button"
              role="radio"
              aria-checked={shown === s}
              className={`seg${shown === s ? " active" : ""}`}
              data-voice-choice={s}
              title={HINT[s]}
              onClick={() => shown !== s && choose(s)}
            >
              {VOICE_SOURCE_LABEL[s]}
            </button>
          ))}
        </div>
        <span className="mode-hint">{HINT[shown]}</span>
        {shown !== actual && actual === "tts" && <span className="mode-why">保留录音或选好文件之前，仍用合成旁白。</span>}
      </Field>

      {shown === "tts" && scene.narration && (
        <>
          <Field label="音色 Voice">
            <VoicePicker narration={scene.narration} spoken={spokenText(scene)} onChange={(n) => patch({ narration: n })} audioUrl={listen?.audioUrl} />
          </Field>
          {/* What the narration says, when it differs from the text on screen. Empty: it reads the
              text; clearing it removes `narration.text`. */}
          <Field label="台词 Spoken line" hint="可选，与屏幕文字不同时填写">
            <textarea
              rows={2}
              data-spoken-line
              value={scene.narration.text ?? ""}
              placeholder="留空 = 念屏幕上的文字"
              onChange={(e) => patch({ narration: withSpokenLine(scene.narration!, e.target.value) })}
            />
          </Field>
          {/* Keyed by scene: switching scenes unmounts it, which stops the sound. */}
          {listen && <ListenButton key={`${index}:${scene.id}`} scene={scene} listen={listen} />}
        </>
      )}

      {shown === "recording" && (
        <>
          {actual === "recording" && scene.audio && (
            <Field label="录音 Recording">
              <span className="mono small-text" title={refTitle(scene.audio.source)} data-voice-file>
                {refName(scene.audio.source)}
              </span>
            </Field>
          )}
          <SceneRecorder
            key={`${index}:${scene.id}`}
            scene={scene}
            index={index}
            dispatch={dispatch}
            keepPatch={{ narration: null }}
            startOpen={actual !== "recording"}
            script={remembered && !scene.narration ? scriptOf({ ...scene, narration: remembered }) : undefined}
          />
          {voice?.onRecordAll && (
            <button type="button" className="btn ghost small" onClick={voice.onRecordAll} data-record-all-from-scene title="录到「旁白」音轨，不跟着场景切断">
              🎙 提词器：录整段旁白…
            </button>
          )}
          {actual === "recording" && scene.audio && <AudioAdvanced scene={scene} index={index} patch={patch} voice={voice} withSource />}
          {actual === "recording" && <p className="dim small-text">换成别的来源只会把录音从这一幕拿下，文件仍在工程里（素材面板可见），可以撤销或再选回录音。</p>}
        </>
      )}

      {shown === "file" && (
        <>
          <Field label="音频文件 Source" hint="Path relative to public/">
            <MediaInput
              kind="audio"
              value={scene.audio?.source ?? ""}
              placeholder="assets/voice.wav"
              onChange={(v) => {
                if (scene.audio) patch({ audio: { ...scene.audio, source: v } });
                else if (v) {
                  patch(withVoiceFile(v));
                  setPending(null);
                }
              }}
            />
          </Field>
          {scene.audio && <AudioAdvanced scene={scene} index={index} patch={patch} voice={voice} />}
        </>
      )}

      {scene.video && <ClipSound clip={scene.video} onChange={(video) => patch({ video })} />}

      <div className="section-title">音效 Sound effects</div>
      <SfxList scene={scene} index={index} dispatch={dispatch} />
    </>
  );
};

/** The scene audio's offset and 「移到旁白音轨」 (and, for a recording, its path). */
const AudioAdvanced = ({
  scene, index, patch, voice, withSource,
}: {
  scene: Scene;
  index: number;
  patch: (p: Partial<Scene>) => void;
  voice?: VoicePanelProps;
  withSource?: boolean;
}) => {
  const audio = scene.audio!;
  return (
    <Advanced
      label={withSource ? "高级：文件、偏移、移到旁白音轨" : "高级：偏移、移到旁白音轨"}
      hint={audio.offset_ms ? `偏移 ${audio.offset_ms} ms` : undefined}
      hasValues={audio.offset_ms > 0}
      data-advanced="voice"
    >
      {withSource && (
        <Field label="Source" hint="Path relative to public/">
          <MediaInput kind="audio" value={audio.source} placeholder="assets/recordings/take.wav" onChange={(v) => patch({ audio: { ...audio, source: v } })} />
        </Field>
      )}
      <Field label="Offset" suffix="ms" hint="从文件的这一刻开始播">
        <input
          type="number"
          min={0}
          step={100}
          value={audio.offset_ms}
          onChange={(e) => patch({ audio: { ...audio, offset_ms: Math.max(0, Number(e.target.value) || 0) } })}
        />
      </Field>
      {voice && (
        <div className="button-row">
          <MoveToTrackButton onMove={() => voice.onMoveSceneAudio(index)} disabled={!audio.source.trim()} />
        </div>
      )}
      <p className="dim small-text">本幕音频只在这一幕里播放，到这一幕结束就停。整段的旁白请放到「旁白」音轨，它不会被场景切换截断。</p>
    </Advanced>
  );
};

/** 视频原声: the background clip's own sound (`video.volume`, 0 = muted, the default). */
const ClipSound = ({ clip, onChange }: { clip: VideoClip; onChange: (clip: VideoClip) => void }) => {
  const volume = clip.volume ?? 0;
  const set = (v: number) => {
    const next = { ...clip, volume: v > 0 ? Math.round(v * 100) / 100 : undefined };
    if (next.volume === undefined) delete next.volume;
    onChange(next);
  };
  return (
    <Field label="视频原声 Clip sound" suffix={volume > 0 ? `${Math.round(volume * 100)} %` : "静音"}>
      <div className="row">
        <input type="range" min={0} max={1} step={0.05} value={volume} onChange={(e) => set(Number(e.target.value))} data-clip-volume aria-label="视频原声音量" />
        <button type="button" className="btn ghost small" disabled={volume === 0} onClick={() => set(0)}>静音</button>
      </div>
    </Field>
  );
};

// 「移到旁白音轨」: one undo step; an error (a clip already playing there) is shown under it.
const MoveToTrackButton = ({ onMove, disabled }: { onMove: () => string | null; disabled: boolean }) => {
  const [error, setError] = useState<string | null>(null);
  return (
    <>
      <button
        className="btn ghost small"
        disabled={disabled}
        title="The file plays at the same time on the voice-over track, and is no longer cut at the scene end"
        onClick={() => setError(onMove())}
        data-move-to-track
      >
        移到旁白音轨
      </button>
      {error && <span className="field-error" role="alert">{error}</span>}
    </>
  );
};
