// The inspector's field primitives (labels, number fields, media paths). Split out of
// Inspector.tsx (P2 batch C); Inspector.tsx re-exports them, so `from "./Inspector"` keeps working.
import { useEffect, useState } from "react";
import { canChooseMedia, chooseAndImport, type MediaKind } from "../media";
import { assetIdOf } from "../mediaRefs";
import { refName, refPath, refTitle, useProjectFiles } from "../studio/session";

export const Field = ({ label, hint, suffix, children }: { label: string; hint?: string; suffix?: string; children: React.ReactNode }) => (
  <label className="field">
    <span className="field-label">
      {label}
      {hint && <span className="dim mono"> {hint}</span>}
      {suffix && <span className="suffix">{suffix}</span>}
    </span>
    {children}
  </label>
);

export const Empty = ({ title, hint }: { title: string; hint: string }) => (
  <div className="empty">
    <div className="empty-title">{title}</div>
    <div className="dim">{hint}</div>
  </div>
);

/**
 * A media field's text: a path is typed as before; a file of the project named by id
 * (`asset:<id>`) shows its current name (its path in the tooltip), never the id. "Path" turns it
 * back into an editable path.
 */
export const RefText = ({
  value,
  placeholder,
  onChange,
  className,
}: {
  value: string;
  placeholder: string;
  onChange: (value: string) => void;
  className?: string;
}) => {
  useProjectFiles();
  if (assetIdOf(value) === null) {
    return <input className={className} value={value} placeholder={placeholder} onChange={(e) => onChange(e.target.value)} />;
  }
  const known = refPath(value) !== value;
  return (
    <>
      <input
        className={`${className ?? ""} ref-name${known ? "" : " missing"}`}
        readOnly
        value={refName(value)}
        title={refTitle(value)}
        aria-label={`Project file ${refName(value)}`}
      />
      <button
        type="button"
        className="btn small ghost"
        title={known ? "Type a path instead (renaming the file then breaks it)" : "Clear"}
        onClick={() => onChange(known ? refPath(value) : "")}
      >
        {known ? "Path" : "Clear"}
      </button>
    </>
  );
};

export const MediaInput = ({
  kind,
  value,
  placeholder,
  onChange,
  onChosen,
}: {
  kind: MediaKind;
  value: string;
  placeholder: string;
  onChange: (value: string) => void;
  /** A file chosen with the dialog (default: `onChange`). */
  onChosen?: (value: string) => void;
}) => {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const choose = async () => {
    setBusy(true);
    setError(null);
    try {
      const path = await chooseAndImport(kind);
      if (path) (onChosen ?? onChange)(path);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="media-field">
      <div className="media-input">
        <RefText value={value} placeholder={placeholder} onChange={onChange} />
        <button
          type="button"
          className="btn small"
          disabled={!canChooseMedia() || busy}
          title={canChooseMedia() ? "Choose a file; it is copied into the project's public folder" : "Choosing files needs the desktop app"}
          onClick={() => void choose()}
        >
          {busy ? "…" : "Choose"}
        </button>
      </div>
      {error && <span className="field-error">{error}</span>}
    </div>
  );
};

/**
 * Number input that commits once, on Enter or blur (Escape reverts), for values whose
 * in-between states would change other data (a scene's length clamps its keyframes and layers).
 * The spinner arrows commit right away.
 */
export const CommitNumField = ({
  label, suffix, hint, value, step, min, validate, onCommit, ...rest
}: {
  label: string; suffix?: string; hint?: string; value: number; step: number; min?: number;
  validate: (v: number) => string | null; onCommit: (v: number) => void; "data-scene-duration"?: boolean;
}) => {
  const [text, setText] = useState(String(value));
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    setText(String(value));
    setError(null);
  }, [value]);
  const parse = (t: string) => (t.trim() === "" ? NaN : Number(t));
  const commit = () => {
    const v = parse(text);
    const err = Number.isFinite(v) ? validate(v) : "Enter a number.";
    if (err) {
      setText(String(value));
      setError(null);
      return;
    }
    setError(null);
    if (v !== value) onCommit(v);
  };
  return (
    <Field label={label} suffix={suffix} hint={hint}>
      <input
        type="number"
        step={step}
        min={min}
        value={text}
        aria-invalid={error ? true : undefined}
        data-scene-duration={rest["data-scene-duration"] || undefined}
        onChange={(e) => {
          setText(e.target.value);
          const v = parse(e.target.value);
          setError(Number.isFinite(v) ? validate(v) : "Enter a number.");
          // A spinner click (or arrow key) is a whole value, not a keystroke on the way.
          const native = e.nativeEvent as InputEvent;
          if (native.inputType === undefined || native.inputType === "insertReplacementText") {
            if (Number.isFinite(v) && !validate(v) && v !== value) onCommit(v);
          }
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter") commit();
          if (e.key === "Escape") {
            setText(String(value));
            setError(null);
          }
        }}
        onBlur={commit}
      />
      {error && <span className="field-error">{error}</span>}
    </Field>
  );
};

/** Number input that only commits values passing `validate`; otherwise it shows the reason. */
export const NumField = ({
  label, suffix, hint, value, step, validate, onCommit,
}: {
  label: string; suffix?: string; hint?: string; value: number; step: number;
  validate: (v: number) => string | null; onCommit: (v: number) => void;
}) => {
  const [text, setText] = useState(String(value));
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    setText(String(value));
    setError(null);
  }, [value]);
  return (
    <Field label={label} suffix={suffix} hint={hint}>
      <input
        type="number"
        step={step}
        value={text}
        aria-invalid={error ? true : undefined}
        onChange={(e) => {
          setText(e.target.value);
          const v = e.target.value.trim() === "" ? NaN : Number(e.target.value);
          const err = Number.isFinite(v) ? validate(v) : "Enter a number.";
          setError(err);
          if (!err) onCommit(v);
        }}
        onBlur={() => {
          setText(String(value));
          setError(null);
        }}
      />
      {error && <span className="field-error">{error}</span>}
    </Field>
  );
};
