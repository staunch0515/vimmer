import type { Paging, TextLayout, TextPoint, TextPosition } from "../../../src/types/timeline";
import { DEFAULT_TEXT_PX, MAX_TEXT_PX, MIN_TEXT_PX, type PagePreview } from "../../../src/textPages";
import { Field } from "./fields";
import { DEFAULT_POINT, withPointAxis, type LayoutPart } from "../textLayout";
import { isTextPoint } from "../../../src/textPages";

// 文字 Text: size, position and paging of the scene text (src/textPages.ts), in the Scene tab
// (with the page list) and the Brand tab (the default for every scene). Each part is optional:
// unset follows the brand (or the built-in 92 px, bottom, no paging), shown as a hint. A slider
// drag is one undo step (App.tsx fieldDispatch); a select or button is one step.

const POSITIONS: { value: TextPosition; label: string }[] = [
  { value: "top", label: "Top" },
  { value: "middle", label: "Middle" },
  { value: "bottom", label: "Bottom" },
];
const PAGINGS: { value: Paging; label: string }[] = [
  { value: "off", label: "Off" },
  { value: "auto", label: "Auto (by sentence)" },
  { value: "manual", label: "Manual (blank line starts a page)" },
];
const label = <T extends string>(list: { value: T; label: string }[], v: T) => list.find((x) => x.value === v)?.label ?? v;
const POINT = "point";
const placeLabel = (p: TextLayout["position"]) => (isTextPoint(p) ? `Custom position y ${p.y}` : label(POSITIONS, p ?? "bottom"));

type Props = {
  name: "scene" | "brand";
  layout: TextLayout | null | undefined;
  /** What an unset part falls back to (the brand's layout, for a scene). */
  inherited?: TextLayout | null;
  onChange: <K extends LayoutPart>(part: K, value: TextLayout[K] | undefined) => void;
};

export const TextLayoutFields = ({ name, layout, inherited, onChange }: Props) => {
  const own = layout ?? {};
  const fallbackSize = inherited?.size ?? DEFAULT_TEXT_PX;
  const fallbackPosition = inherited?.position ?? "bottom";
  const fallbackPaging = inherited?.paging ?? "off";
  const from = inherited?.size != null || inherited?.position != null || inherited?.paging != null ? "brand" : "default";
  const size = own.size ?? fallbackSize;
  return (
    <>
      <Field label="Size" suffix={`${size} px`} hint={own.size == null ? `${from}` : "at 1080p"}>
        <div className="row">
          <input
            type="range"
            min={MIN_TEXT_PX}
            max={MAX_TEXT_PX}
            step={2}
            data-layout-size={name}
            value={size}
            onChange={(e) => onChange("size", Number(e.target.value))}
          />
          {own.size != null && (
            <button type="button" className="btn small" data-layout-size-reset={name} onClick={() => onChange("size", undefined)}>
              Reset
            </button>
          )}
        </div>
      </Field>
      <Field label="Position">
        <select
          data-layout-position={name}
          value={isTextPoint(own.position) ? POINT : (own.position ?? "")}
          onChange={(e) => {
            const v = e.target.value;
            if (v === POINT) onChange("position", isTextPoint(fallbackPosition) ? fallbackPosition : DEFAULT_POINT);
            else onChange("position", (v || undefined) as TextPosition | undefined);
          }}
        >
          <option value="">{`${from}: ${placeLabel(fallbackPosition)}`}</option>
          {POSITIONS.map((p) => (
            <option key={p.value} value={p.value}>
              {p.label}
            </option>
          ))}
          <option value={POINT}>Custom (drag up/down and left/right)</option>
        </select>
      </Field>
      {isTextPoint(own.position) && (
        <>
          <Field label="Vertical Y" suffix={`${Math.round(own.position.y * 100)}%`} hint="0 = top, 100% = bottom (text center)">
            <input
              type="range"
              min={0}
              max={1}
              step={0.01}
              data-layout-y={name}
              value={own.position.y}
              onChange={(e) => onChange("position", withPointAxis(own.position as TextPoint, "y", Number(e.target.value)))}
            />
          </Field>
          <Field label="Horizontal X" suffix={`${Math.round((own.position.x ?? 0.5) * 100)}%`} hint="50% = centered">
            <input
              type="range"
              min={0}
              max={1}
              step={0.01}
              data-layout-x={name}
              value={own.position.x ?? 0.5}
              onChange={(e) => onChange("position", withPointAxis(own.position as TextPoint, "x", Number(e.target.value)))}
            />
          </Field>
        </>
      )}
      <Field label="Text paging" hint={name === "scene" ? "Long text is shown over several pages; the background and shot carry on" : "Default for every scene"}>
        <select
          data-layout-paging={name}
          value={own.paging ?? ""}
          onChange={(e) => onChange("paging", (e.target.value || undefined) as Paging | undefined)}
        >
          <option value="">{`${from}: ${label(PAGINGS, fallbackPaging)}`}</option>
          {PAGINGS.map((p) => (
            <option key={p.value} value={p.value}>
              {p.label}
            </option>
          ))}
        </select>
      </Field>
    </>
  );
};

const secs = (ms: number) => (ms / 1000).toFixed(1);

/** The pages of the selected scene with when each shows; a click moves the playhead into that
 * page (past its cross-fade, so the page reads in the preview). */
export const PageList = ({
  pages,
  paging,
  narrated,
  heard,
  onSeek,
  onInsertBreak,
}: {
  pages: PagePreview[];
  paging: Paging;
  /** The scene's narration speaks its text (the render then changes page on the spoken words). */
  narrated: boolean;
  /** Timed over a heard clip (试听). */
  heard: boolean;
  onSeek?: (ms: number) => void;
  onInsertBreak?: () => void;
}) => (
  <div className="page-list" data-page-list>
    {paging === "manual" && (
      <div className="row">
        <button type="button" className="btn small" data-insert-page-break onClick={onInsertBreak}>
          + Insert page break at cursor
        </button>
        <span className="dim">or leave a blank line in the text (a blank line starts a page)</span>
      </div>
    )}
    {pages.length === 0 ? (
      <div className="dim">
        {paging === "manual" ? "No pages yet: a blank line in the text starts a new page." : "The text fits on one page; no paging needed."}
      </div>
    ) : (
      <>
        <div className="dim">
          {pages.length} {pages.length === 1 ? "page" : "pages"} ·{" "}
          {narrated
            ? heard
              ? "Estimated from the narration length you listened to; when rendering, the page changes as this page is read aloud"
              : "The preview estimates from character count; when rendering, the page changes as the narration reaches it (more accurate after listening)"
            : "The scene’s time is split by character count"}
        </div>
        <ol className="pages">
          {pages.map((p, k) => (
            <li key={k}>
              <button type="button" className="page-item" data-page-item={k} onClick={() => onSeek?.(Math.round(Math.min(p.startMs + 600, (p.startMs + p.endMs) / 2)))}>
                <span className="mono dim">
                  {secs(p.startMs)}–{secs(p.endMs)}s
                </span>{" "}
                {p.text}
              </button>
            </li>
          ))}
        </ol>
      </>
    )}
  </div>
);
