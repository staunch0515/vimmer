// A collapsible section of the scene inspector (画面 / 文字 / 声音 / 时长与编排 / 图层 / 数字人) and the
// "高级" disclosure inside one. Open or closed is remembered per section on this machine
// (localStorage, a per-viewer convenience: the timeline does not change).
import { useEffect, useState, type ReactNode } from "react";
import { SECTION_DEFAULT_OPEN, SECTION_TITLE, type SectionId } from "../../inspectorModel";

const KEY = "vimmer-inspector-sections";

const readOpen = (): Partial<Record<SectionId, boolean>> => {
  try {
    const raw = window.localStorage.getItem(KEY);
    const v = raw ? JSON.parse(raw) : null;
    return v && typeof v === "object" ? v : {};
  } catch {
    return {};
  }
};

const writeOpen = (id: SectionId, open: boolean) => {
  try {
    window.localStorage.setItem(KEY, JSON.stringify({ ...readOpen(), [id]: open }));
  } catch {
    /* storage unavailable: the choice lasts until reload */
  }
};

export const isSectionOpen = (id: SectionId): boolean => readOpen()[id] ?? SECTION_DEFAULT_OPEN[id];

export const Section = ({
  id,
  summary,
  forceOpen,
  openKey,
  children,
}: {
  id: SectionId;
  /** Shown on the header while closed. */
  summary: string;
  /** Opens it (a layer or keyframe of this section was selected on the timeline). */
  forceOpen?: boolean;
  /** Opens it again each time it changes to a new non-zero value (a "go and edit this" link). */
  openKey?: number;
  children: ReactNode;
}) => {
  const [open, setOpen] = useState(() => isSectionOpen(id));
  useEffect(() => {
    if (forceOpen) setOpen(true);
  }, [forceOpen]);
  useEffect(() => {
    if (openKey) setOpen(true);
  }, [openKey]);
  const toggle = () => {
    setOpen(!open);
    writeOpen(id, !open);
  };
  return (
    <section className={`insp-section${open ? " open" : ""}`} data-section={id} data-open={open || undefined}>
      <button type="button" className="insp-head" aria-expanded={open} onClick={toggle}>
        <span className="insp-caret" aria-hidden>{open ? "▾" : "▸"}</span>
        <span className="insp-title">{SECTION_TITLE[id]}</span>
        {!open && (
          <span className="insp-summary" data-section-summary title={summary}>
            {summary}
          </span>
        )}
      </button>
      {open && <div className="insp-body form">{children}</div>}
    </section>
  );
};

/**
 * "高级": fields most scenes leave alone. Starts open when it holds a value the scene sets, so
 * nothing the scene uses is hidden; then the user decides.
 */
export const Advanced = ({
  label = "Advanced",
  hint,
  hasValues,
  forceOpen,
  children,
  ...rest
}: {
  label?: string;
  hint?: string;
  hasValues?: boolean;
  /** Opens it (something inside was selected on the timeline). */
  forceOpen?: boolean;
  children: ReactNode;
  "data-advanced"?: string;
}) => {
  const [open, setOpen] = useState(!!hasValues || !!forceOpen);
  useEffect(() => {
    if (forceOpen) setOpen(true);
  }, [forceOpen]);
  return (
    <div className={`insp-advanced${open ? " open" : ""}`} data-advanced={rest["data-advanced"] ?? true}>
      <button type="button" className="insp-adv-head" aria-expanded={open} onClick={() => setOpen(!open)}>
        <span aria-hidden>{open ? "▾" : "▸"}</span> {label}
        {hint && !open && <span className="dim"> · {hint}</span>}
      </button>
      {open && <div className="insp-adv-body form">{children}</div>}
    </div>
  );
};
