// 时长与编排: the scene's length rule and length (design B.3, step 9), its place in the list
// (arrange); under 高级 its id.
import type { Dispatch } from "react";
import type { DurationMode, Scene } from "../../../../src/types/timeline";
import { isFlexibleMode, timecode } from "../../model";
import type { Action } from "../../state";
import { MODE_LABEL, modeChoicePatch, type Span } from "../../timeMap";
import { CommitNumField, Field } from "../fields";
import { Advanced } from "./Section";

export const TimingSection = ({
  scene, index, count, span, shown, dispatch,
}: {
  scene: Scene;
  index: number;
  count: number;
  span: Span | undefined;
  shown: { short: string; differs: boolean } | null;
  dispatch: Dispatch<Action>;
}) => {
  const patch = (p: Partial<Scene>) => dispatch({ type: "patchScene", index, patch: p });
  const isLast = index === count - 1;
  return (
    <>
      <DurationFields scene={scene} span={span} shown={shown} patch={patch} />
      <div className="section-title">Arrange</div>
      <div className="button-row">
        <button className="btn ghost small" disabled={index === 0} onClick={() => dispatch({ type: "moveScene", index, delta: -1 })}>Move up</button>
        <button className="btn ghost small" disabled={isLast} onClick={() => dispatch({ type: "moveScene", index, delta: 1 })}>Move down</button>
        <button className="btn ghost small" onClick={() => dispatch({ type: "duplicateScene", index })}>Duplicate</button>
        <button className="btn danger small" onClick={() => dispatch({ type: "deleteScene", index })}>Delete</button>
      </div>
      <button className="btn small full" onClick={() => dispatch({ type: "addScene", after: index })}>+ Add scene after</button>
      <Advanced label="Advanced: scene ID" hint={scene.id} data-advanced="timing">
        <Field label="ID" hint="Used elsewhere to refer to this scene (subtitles, hiding the logo, the assistant)">
          <input value={scene.id} onChange={(e) => patch({ id: e.target.value })} />
        </Field>
      </Advanced>
    </>
  );
};

const MODES: (DurationMode | "auto")[] = ["auto", "speech", "clip", "fixed"];
const MODE_HINT: Record<DurationMode | "auto", string> = {
  auto: "Follows the narration when there is one, otherwise the duration below (the default for older projects)",
  speech: "Lasts until the narration or scene audio finishes, plus 0.3 s; shorten the text and the scene gets shorter",
  clip: "Lasts until the background clip finishes (counting trim and speed); trim the clip and the scene changes with it",
  fixed: "Exactly this long; longer narration or audio is cut off at the end of the scene",
};

/**
 * The scene's length (design B.3, step 9): its rule — 自动 (no `duration_mode`), 随旁白, 随素材,
 * 固定 — with a line on what it does, and the number. Under 随旁白 / 随素材 the number is only the
 * minimum length, so it moves under a disclosure; picking one of them sets it to the scene's floor
 * (at least 1 s) so the scene can shrink with its speech or clip, picking 固定 sets it to the length
 * the scene has now (timeMap.ts `modeChoicePatch`).
 */
const DurationFields = ({ scene, span, shown, patch }: {
  scene: Scene; span: Span | undefined; shown: { short: string; differs: boolean } | null; patch: (p: Partial<Scene>) => void;
}) => {
  const mode: DurationMode | "auto" = scene.duration_mode ?? "auto";
  const flexible = isFlexibleMode(scene.duration_mode);
  // Committed on Enter or blur, not per keystroke: typing "5000" must not pass through a 5 ms
  // scene that clamps the keyframes and layers on the way.
  const number = (
    <CommitNumField
      // A scene that follows its speech or clip (or an auto narrated one) is at least this long.
      label={flexible ? "Minimum duration" : span?.speech ? "Duration (minimum)" : "Duration"}
      suffix="ms"
      hint={shown?.differs ? `${timecode(scene.duration_ms)} · in the video ${shown.short}` : timecode(scene.duration_ms)}
      value={scene.duration_ms}
      step={100}
      min={100}
      validate={(v) => (Number.isInteger(v) && v >= 100 ? null : "A whole number, at least 100.")}
      onCommit={(v) => patch({ duration_ms: v })}
      data-scene-duration
    />
  );
  const driver = span?.driverKind === "clip" ? "Footage" : "Narration";
  return (
    <div className="duration-mode" data-duration-mode={mode}>
      <Field label="Duration" hint={shown ? `In the video ${shown.short}` : undefined}>
        <div className="segmented" role="radiogroup" aria-label="Duration mode">
          {MODES.map((m) => {
            const disabled = m === "clip" && !scene.video && mode !== "clip";
            return (
              <button
                key={m}
                type="button"
                role="radio"
                aria-checked={mode === m}
                className={`seg${mode === m ? " active" : ""}`}
                data-mode={m}
                disabled={disabled}
                title={disabled ? "Following the footage needs a background video" : MODE_HINT[m]}
                onClick={() => mode !== m && patch(modeChoicePatch(scene, span, m))}
              >
                {MODE_LABEL[m]}
              </button>
            );
          })}
        </div>
        <span className="mode-hint" data-mode-hint>{MODE_HINT[mode]}</span>
        {flexible && span && span.flexible && span.floorMs > 0 && (
          <span className="mode-why" data-mode-why>
            {driver} {span.driverKind === "clip" ? "plays" : "needs"} {span.floorEstimated ? "≈" : ""}{(span.floorMs / 1000).toFixed(1)} s
            {span.floorMs > scene.duration_ms ? `, so the scene is no shorter than that` : `, shorter than the minimum duration of ${(scene.duration_ms / 1000).toFixed(1)} s`}
            ; dragging the right edge below it switches to a fixed length
          </span>
        )}
        {mode === "clip" && !scene.video && <span className="mode-why mode-cut">No background video: following the footage has no effect</span>}
      </Field>
      {flexible ? (
        <details data-duration-advanced>
          <summary>Advanced: minimum duration {(scene.duration_ms / 1000).toFixed(1)} s</summary>
          {number}
        </details>
      ) : (
        number
      )}
    </div>
  );
};
