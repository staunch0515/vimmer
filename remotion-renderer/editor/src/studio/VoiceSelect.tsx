// The voice of a person or the narrator on the storyboard, with ▶ to hear it: the free ones, spoken on
// this computer, and studio voices, which sound like people and cost a little for each recording.
import { useEffect, useRef, useState } from "react";
import { AudioClip } from "../audioClip";
import { listenNarration } from "../listen";
import { KOKORO_VOICES, STUDIO_VOICES, kokoroVoice, sampleTimeline } from "../voices";
import type { Lang } from "./types";

const samples = new Map<string, string>();

type Props = {
  of: string;
  voice: string;
  language: Lang;
  disabled: boolean;
  onChange: (voice: string) => void;
  /** URL of a public-relative file (the sample). */
  audioUrl: (path: string) => string;
};

export const VoiceSelect = ({ of, voice, language, disabled, onChange, audioUrl }: Props) => {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const audio = useRef<AudioClip | null>(null);
  useEffect(() => () => audio.current?.pause(), []);
  const play = async () => {
    const v = kokoroVoice(voice), better = STUDIO_VOICES.find((x) => x.id === voice);
    if (!v && !better) return;
    audio.current?.pause();
    setBusy(true);
    setError(null);
    try {
      let source = better ? `assets/voices/${better.id}.mp3` : samples.get(v!.id);
      if (!source) {
        const got = await listenNarration(JSON.stringify(sampleTimeline(v!)), [], "kokoro");
        if (!got.ok) throw got.error;
        source = got.clips[0]?.source;
        if (!source) throw "No sample was made.";
        samples.set(v!.id, source);
      }
      audio.current = new AudioClip(audioUrl(source));
      await audio.current.play();
    } catch (e) {
      setError(String(e));
    }
    setBusy(false);
  };
  return (
    <>
      <div className="st-row">
        <select value={voice} disabled={disabled} aria-label={`Voice of ${of}`} data-drama-voice={of} onChange={(e) => onChange(e.target.value)}>
          <optgroup label="Studio voices, about a cent a video">{STUDIO_VOICES.filter((v) => v.lang === language || v.id === voice).map((v) => <option key={v.id} value={v.id}>{v.label}</option>)}</optgroup>
          <optgroup label="Free voices">{KOKORO_VOICES.filter((v) => v.lang === language || v.id === voice).map((v) => <option key={v.id} value={v.id}>{v.label}</option>)}</optgroup>
        </select>
        <button type="button" className="btn small ghost" disabled={busy} title={kokoroVoice(voice) ? "The first time takes tens of seconds" : undefined} onClick={() => void play()}>{busy ? "Making it…" : "▶ Listen"}</button>
      </div>
      {error && <span className="small-text prefs-hint">{error}</span>}
    </>
  );
};
