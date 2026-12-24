// The one box a video starts from, on Home and in a project whose storyboard is still to be
// written: a text of any kind, and "Plan the video". The AI then chooses for every shot what is
// seen and who speaks; all of it is changed on the storyboard (DramaPage.tsx).
import { useEffect, useState } from "react";
import { useOtherAi } from "../otherAi";
import { errorText, useStudioApi } from "./api";
import { dramaApi, scriptSeconds, type Format, type PlanRequest } from "./drama";
import { keepText, keptText } from "./draft";
import { formatUsd } from "./format";
import { guessLang } from "./GenerateDialog";
import type { Lang } from "./types";

const LANGS: { value: Lang; label: string }[] = [
  { value: "zh", label: "Chinese" },
  { value: "ja", label: "Japanese" },
  { value: "en", label: "English" },
];

type Props = {
  /** What was asked for before, when planning it did not work. */
  before?: PlanRequest | null;
  busy: boolean;
  /** Resolves when it is under way. Rejects with the reason. */
  onPlan: (request: PlanRequest) => Promise<void>;
};

export const PlanBox = ({ before, busy, onPlan }: Props) => {
  const api = useStudioApi();
  const other = useOtherAi();
  const [text, write] = useState(() => before?.material || keptText("drama"));
  const [follow, setFollow] = useState(before?.follow ?? false);
  const [chosen, setChosen] = useState<Lang | null>(before?.language ?? null);
  const [seconds, setSeconds] = useState(before?.seconds ?? 45);
  const [format, setFormat] = useState<Format>(before?.format ?? "portrait");
  const [usd, setUsd] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const language = chosen ?? (text.trim() ? guessLang(text) : "zh");
  const setText = (t: string) => {
    write(t);
    keepText("drama", t);
  };
  useEffect(() => {
    const t = window.setTimeout(() => void dramaApi.writeEstimate(text, follow).then(setUsd, () => setUsd(null)), 250);
    return () => window.clearTimeout(t);
  }, [text, follow]);

  const addFile = async () => {
    setError(null);
    try {
      const file = await api.pickTextFile();
      if (file) setText((text.trim() ? `${text.trimEnd()}\n\n` : "") + file.text);
    } catch (e) {
      setError(errorText(e));
    }
  };
  const plan = async () => {
    if (!text.trim() || busy) return;
    setError(null);
    try {
      // Kling speaks no Japanese.
      await onPlan({ material: text, follow, language, seconds, format, wish: "", model: language === "ja" ? "seedance" : "kling" });
    } catch (e) {
      setError(errorText(e));
    }
  };

  return (
    <form className="plan" data-plan onSubmit={(e) => (e.preventDefault(), void plan())}>
      <h1>What do you want people to remember?</h1>
      <div className="plan-box">
        <textarea
          aria-label="What the video is about"
          data-plan-text
          placeholder={follow ? "Paste your script. Write lines as “Name: words”." : "Say what the video is about, or paste any text: an announcement, an article, notes. You can also say who it is for and what should happen in it."}
          maxLength={20000}
          disabled={busy}
          value={text}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) (e.preventDefault(), void plan());
          }}
        />
        <div className="plan-row">
          <button type="button" className="btn" disabled={busy} data-plan-file onClick={() => void addFile()}>Add a text file…</button>
          <span className="spacer" />
          <span className="dim small-text" data-plan-usd>{other ? `${other.model} plans it, at its own price` : `Planning uses about ${formatUsd(usd ?? 0)} of Claude credit`}</span>
          <button type="submit" className="btn primary" disabled={!text.trim() || busy} data-plan-go>{busy ? "Planning…" : "Plan the video"}</button>
        </div>
      </div>
      <div className="plan-row plan-options">
        <select aria-label="What your text is" value={follow ? "follow" : "free"} disabled={busy} data-plan-follow onChange={(e) => setFollow(e.target.value === "follow")}>
          <option value="free">Let Vimmer write it</option>
          <option value="follow">It is my script: keep every line</option>
        </select>
        {follow ? (
          <span className="dim small-text" data-plan-length>{text.trim() ? `About ${scriptSeconds(text, language)} seconds, as long as your script` : "As long as your script"}</span>
        ) : (
          <select aria-label="Length" value={seconds} disabled={busy} onChange={(e) => setSeconds(Number(e.target.value))}>
            {[15, 30, 45, 60, 90].map((s) => <option key={s} value={s}>About {s} seconds</option>)}
          </select>
        )}
        <select aria-label="Shape" value={format} disabled={busy} data-plan-format onChange={(e) => setFormat(e.target.value as Format)}>
          <option value="portrait">Upright, 9:16</option>
          <option value="landscape">Wide, 16:9</option>
        </select>
        <select aria-label="Language of the video" value={language} disabled={busy} data-plan-language onChange={(e) => setChosen(e.target.value as Lang)}>
          {LANGS.map((l) => <option key={l.value} value={l.value}>{l.label}</option>)}
        </select>
        <span className="dim small-text">Nothing is drawn or filmed before you see the storyboard and its price.</span>
      </div>
      {error && <div className="st-result bad" role="alert" style={{ whiteSpace: "pre-wrap" }}><div>{error}</div></div>}
    </form>
  );
};
