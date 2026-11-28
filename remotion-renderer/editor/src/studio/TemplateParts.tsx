// The parts the two template dialogs share: New from a template (TemplateDialog.tsx) and the scene
// library behind "+ Scene" (SceneLibraryDialog.tsx). A card's picture (its thumbnail, its moving
// preview when large) and one field of a template's form (the example as placeholder, the count
// against the limit, what does not fit).
import { useState } from "react";
import { errorText, useStudioApi } from "./api";
import { cardHue } from "./format";
import { fileName, slotProblem } from "./templateForm";
import type { Orientation, TemplateSlot } from "./types";

const reducedMotion = () => typeof window !== "undefined" && !!window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;

/** What a picture is made from. */
export type PictureSource = { name: string; orientation: Orientation; thumb: string | null; preview?: string | null };

/** A template's picture: its thumbnail, else a title card in its own color. Portrait pictures sit
 *  on a blurred copy of themselves so every card has the same shape. `large`: the moving preview. */
export const TemplatePicture = ({ t, large }: { t: PictureSource; large?: boolean }) => {
  const api = useStudioApi();
  const [broken, setBroken] = useState(false);
  const [videoBroken, setVideoBroken] = useState(false);
  const thumb = t.thumb && !broken ? api.fileUrl(t.thumb) : null;
  const preview = large && t.preview && !videoBroken && !reducedMotion() ? api.fileUrl(t.preview) : null;
  if (!thumb && !preview) {
    const hue = cardHue(t.name);
    return (
      <span className="st-tpic-card" style={{ background: `linear-gradient(135deg, hsl(${hue} 45% 22%), hsl(${(hue + 40) % 360} 50% 12%))` }}>
        <span>{t.name}</span>
      </span>
    );
  }
  return (
    <>
      {t.orientation === "portrait" && thumb && <img className="st-tpic-blur" src={thumb} alt="" aria-hidden draggable={false} />}
      {preview ? (
        <video
          key={preview}
          className="st-tpic-img"
          src={preview}
          poster={thumb ?? undefined}
          muted
          loop
          autoPlay
          playsInline
          aria-label={`A short look at ${t.name}`}
          onError={() => setVideoBroken(true)}
          data-template-preview
        />
      ) : (
        <img className="st-tpic-img" src={thumb!} alt="" draggable={false} onError={() => setBroken(true)} />
      )}
    </>
  );
};

type FieldProps = {
  slot: TemplateSlot;
  value: string;
  onChange: (v: string) => void;
  /** What the empty field shows (default: the slot's example). */
  placeholder?: string;
};

/** One text, number or color field of a template's form. */
export const SlotField = ({ slot, value, onChange, placeholder }: FieldProps) => {
  const problem = slotProblem(slot, value);
  const count = slot.kind === "text" && slot.max ? `${[...value.trim()].length} / ${slot.max}` : null;
  const long = slot.kind === "text" && (slot.max ?? 0) > 60;
  const shown = placeholder ?? String(slot.example);
  return (
    <label className={`field${long ? " wide" : ""}`} data-slot={slot.id}>
      <span className="field-label">
        {slot.label}
        {slot.spoken && <span className="dim"> · spoken</span>}
        {slot.required === false && <span className="dim"> · optional</span>}
        {value !== "" && count && <span className={problem ? "st-count bad" : "st-count dim"}>{count}</span>}
      </span>
      {slot.kind === "color" ? (
        <span className="st-color">
          <input type="color" value={/^#[0-9a-f]{6}$/i.test(value) ? value : /^#[0-9a-f]{6}$/i.test(shown) ? shown : "#6366f1"} onChange={(e) => onChange(e.target.value)} aria-label={slot.label} />
          <input value={value} placeholder={shown} onChange={(e) => onChange(e.target.value)} />
        </span>
      ) : long ? (
        <textarea rows={2} value={value} placeholder={shown} title={slot.hint} onChange={(e) => onChange(e.target.value)} />
      ) : (
        <input value={value} placeholder={shown} title={slot.hint} inputMode={slot.kind === "number" ? "decimal" : undefined} onChange={(e) => onChange(e.target.value)} />
      )}
      {problem && slot.kind !== "text" && <span className="st-count bad">{problem}</span>}
    </label>
  );
};

type MediaProps = {
  slot: TemplateSlot;
  /** The file chosen on this computer, or null: the template's placeholder. */
  file: string | null;
  /** Whether a file can be chosen here (its placeholder is its own). */
  canChoose: boolean;
  onChoose: (path: string | null) => void;
};

/** A picture or clip field of a template's form: the placeholder it starts with, or a file chosen
 *  on this computer (imported into the project when it is made). */
export const MediaSlotField = ({ slot, file, canChoose, onChoose }: MediaProps) => {
  const api = useStudioApi();
  const [problem, setProblem] = useState<string | null>(null);
  const video = slot.kind === "video";
  const choose = async () => {
    setProblem(null);
    try {
      if (video) {
        const picked = await api.pickVideoFile();
        if (picked) onChoose(picked);
      } else {
        const picked = (await api.pickMediaFiles()).find((p) => /\.(png|jpe?g|webp|gif|heic|avif)$/i.test(p));
        if (picked) onChoose(picked);
      }
    } catch (e) {
      setProblem(errorText(e));
    }
  };
  return (
    <div className="field" data-slot={slot.id} data-media-slot={slot.kind}>
      <span className="field-label">
        {slot.label}
        <span className="dim"> · {video ? "clip" : "picture"}</span>
      </span>
      <span className="st-media-slot" title={slot.hint}>
        {file ? (
          <span className="st-media-name" data-media-chosen>{fileName(file)}</span>
        ) : (
          <span className="st-media-name dim">Placeholder: {fileName(String(slot.example))}</span>
        )}
        {canChoose && (
          <button type="button" className="btn small" onClick={() => void choose()} data-media-choose>
            {file ? "Change…" : "Choose file…"}
          </button>
        )}
        {file && (
          <button type="button" className="btn ghost small" onClick={() => onChoose(null)} aria-label={`Use the placeholder for ${slot.label}`}>
            ×
          </button>
        )}
      </span>
      {problem && <span className="st-count bad">{problem}</span>}
    </div>
  );
};
