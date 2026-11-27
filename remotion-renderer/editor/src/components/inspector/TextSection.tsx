// 文字: template params, the scene text, keyword highlights and its pages; under 高级 the text's
// size/position/paging (layout) and outline/box/shadow (style). The spoken line (台词) is in 声音.
import type { Dispatch } from "react";
import type { Scene, VideoTimeline } from "../../../../src/types/timeline";
import type { Action } from "../../state";
import { pagePreview, resolveTextLayout } from "../../../../src/textPages";
import { KEYWORD_YELLOW, addHighlight, insertPageBreak, removeHighlight, withLayoutPart } from "../../textLayout";
import { clipFor, spokenText } from "../../narration";
import { TemplateParams } from "../BrandPanel";
import { PageList, TextLayoutFields } from "../TextLayoutFields";
import { TextStyleFields, withPart } from "../TextStyleFields";
import type { ListenProps } from "../ListenButton";
import { Field } from "../fields";
import { Advanced } from "./Section";

export const TextSection = ({
  timeline, scene, index, sceneStartMs, dispatch, listen, onSeekMs,
}: {
  timeline: VideoTimeline;
  scene: Scene;
  index: number;
  sceneStartMs: number;
  dispatch: Dispatch<Action>;
  listen?: ListenProps;
  onSeekMs?: (ms: number) => void;
}) => {
  const patch = (p: Partial<Scene>) => dispatch({ type: "patchScene", index, patch: p });
  const ownLayout = Boolean(scene.text_layout && Object.keys(scene.text_layout).length);
  const ownStyle = Boolean(scene.text_style && Object.keys(scene.text_style).length);
  return (
    <>
      {scene.template && <TemplateParams index={index} template={scene.template} dispatch={dispatch} />}
      <Field label="Text" hint={scene.template ? "drawn over the template" : undefined}>
        <textarea rows={3} data-scene-text value={scene.text ?? ""} onChange={(e) => patch({ text: e.target.value || null })} />
      </Field>
      <Field label="Keyword highlights" hint="Comma-separated; you can also highlight just a few characters">
        <input
          data-highlights
          value={(scene.highlights ?? []).join(", ")}
          onChange={(e) => patch({ highlights: e.target.value.split(/[,，]/).map((w) => w.trim()).filter(Boolean) })}
        />
        <div className="row" style={{ flexWrap: "wrap", gap: 6, marginTop: 6 }}>
          <button
            type="button"
            className="btn small"
            data-highlight-selection
            title="Select some text above first, then click here"
            // Keep the text box's selection: the click must not take the focus.
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => {
              const el = document.querySelector<HTMLTextAreaElement>("textarea[data-scene-text]");
              const picked = el ? el.value.slice(el.selectionStart, el.selectionEnd) : "";
              const next = addHighlight(scene.highlights, picked);
              if (next.length !== (scene.highlights ?? []).length) patch({ highlights: next });
            }}
          >
            ★ Highlight selection
          </button>
          {(scene.highlights ?? []).map((w) => (
            <span key={w} className="chip" data-highlight-chip={w} style={{ color: timeline.brand?.colors?.accent ?? undefined }}>
              {w}{" "}
              <button type="button" className="btn ghost small" aria-label={`Remove highlight ${w}`} onClick={() => patch({ highlights: removeHighlight(scene.highlights, w) })}>
                ×
              </button>
            </span>
          ))}
        </div>
        {(timeline.brand?.colors?.accent ?? "").toLowerCase() !== KEYWORD_YELLOW && (
          <div className="row dim" style={{ marginTop: 4 }}>
            Highlight color = the style’s Accent color
            <button
              type="button"
              className="btn ghost small"
              data-keyword-yellow
              onClick={() =>
                dispatch({
                  type: "setBrand",
                  brand: { ...(timeline.brand ?? {}), colors: { ...(timeline.brand?.colors ?? {}), accent: KEYWORD_YELLOW } },
                })
              }
            >
              <span style={{ display: "inline-block", width: 10, height: 10, background: KEYWORD_YELLOW, borderRadius: 2 }} /> Use yellow for keywords
            </button>
          </div>
        )}
      </Field>
      {(() => {
        const paging = resolveTextLayout(scene.text_layout, timeline.brand).paging;
        if (paging === "off") return null;
        const ownText = Boolean(scene.narration) && !scene.audio && spokenText(scene) === scene.text;
        const clip = ownText && listen ? clipFor(listen.heard, scene, listen.engine) : null;
        return (
          <PageList
            pages={pagePreview(scene, timeline.brand, timeline.resolution, clip?.speech_ms)}
            paging={paging}
            narrated={ownText}
            heard={clip != null}
            onSeek={(ms) => onSeekMs?.(sceneStartMs + Math.min(ms, scene.duration_ms - 1))}
            onInsertBreak={() => {
              const el = document.querySelector<HTMLTextAreaElement>("textarea[data-scene-text]");
              const text = scene.text ?? "";
              const at = el && document.activeElement === el ? el.selectionStart : (el?.selectionStart ?? text.length);
              patch({ text: insertPageBreak(text, at).text });
            }}
          />
        );
      })()}
      <Advanced
        label="Advanced: layout, outline and box"
        hint={[ownLayout ? "Scene layout" : null, ownStyle ? "Scene style" : null].filter(Boolean).join(" · ") || "Follows the Style tab"}
        hasValues={ownLayout || ownStyle}
        data-advanced="text"
      >
        <div className="section-title">Text layout</div>
        <TextLayoutFields
          name="scene"
          layout={scene.text_layout}
          inherited={timeline.brand?.text_layout}
          onChange={(part, value) => patch({ text_layout: withLayoutPart(scene.text_layout, part, value) ?? undefined })}
        />
        <div className="section-title">Text style</div>
        <TextStyleFields
          name="scene"
          style={scene.text_style}
          inherited={timeline.brand?.text_style}
          builtinShadow="soft"
          onChange={(part, value) => patch({ text_style: withPart(scene.text_style, part, value) ?? undefined })}
        />
      </Advanced>
    </>
  );
};
