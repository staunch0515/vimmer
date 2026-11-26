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
      <div className="section-title">编排 Arrange</div>
      <div className="button-row">
        <button className="btn ghost small" disabled={index === 0} onClick={() => dispatch({ type: "moveScene", index, delta: -1 })}>Move up</button>
        <button className="btn ghost small" disabled={isLast} onClick={() => dispatch({ type: "moveScene", index, delta: 1 })}>Move down</button>
        <button className="btn ghost small" onClick={() => dispatch({ type: "duplicateScene", index })}>Duplicate</button>
        <button className="btn danger small" onClick={() => dispatch({ type: "deleteScene", index })}>Delete</button>
      </div>
      <button className="btn small full" onClick={() => dispatch({ type: "addScene", after: index })}>+ 在这一幕之后加场景 Add scene after</button>
      <Advanced label="高级：场景 ID" hint={scene.id} data-advanced="timing">
        <Field label="ID" hint="其他地方用它指这一幕（字幕、Logo 隐藏、助手）">
          <input value={scene.id} onChange={(e) => patch({ id: e.target.value })} />
        </Field>
      </Advanced>
    </>
  );
};

const MODES: (DurationMode | "auto")[] = ["auto", "speech", "clip", "fixed"];
const MODE_HINT: Record<DurationMode | "auto", string> = {
  auto: "有旁白时随旁白变长，否则就是下面的时长（旧工程的默认）",
  speech: "持续到旁白或本幕音频说完再停 0.3 秒；文案改短，场景跟着变短",
  clip: "持续到背景片段播完（按修剪和速度计）；修剪片段，场景跟着变",
  fixed: "就是这么长；旁白或音频更长时在场景末被切掉",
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
      label={flexible ? "最短时长" : span?.speech ? "Duration（最短时长）" : "Duration"}
      suffix="ms"
      hint={shown?.differs ? `${timecode(scene.duration_ms)} · 成片 ${shown.short}` : timecode(scene.duration_ms)}
      value={scene.duration_ms}
      step={100}
      min={100}
      validate={(v) => (Number.isInteger(v) && v >= 100 ? null : "A whole number, at least 100.")}
      onCommit={(v) => patch({ duration_ms: v })}
      data-scene-duration
    />
  );
  const driver = span?.driverKind === "clip" ? "素材" : "旁白";
  return (
    <div className="duration-mode" data-duration-mode={mode}>
      <Field label="时长" hint={shown ? `成片 ${shown.short}` : undefined}>
        <div className="segmented" role="radiogroup" aria-label="时长策略">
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
                title={disabled ? "随素材需要背景视频" : MODE_HINT[m]}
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
            {driver}{span.driverKind === "clip" ? "播放" : "需"} {span.floorEstimated ? "≈" : ""}{(span.floorMs / 1000).toFixed(1)} 秒
            {span.floorMs > scene.duration_ms ? `，所以成片不短于它` : `，短于最短时长 ${(scene.duration_ms / 1000).toFixed(1)} 秒`}
            ；拖动右边缘到它以下会改成固定
          </span>
        )}
        {mode === "clip" && !scene.video && <span className="mode-why mode-cut">没有背景视频：随素材不起作用</span>}
      </Field>
      {flexible ? (
        <details data-duration-advanced>
          <summary>高级：最短时长 {(scene.duration_ms / 1000).toFixed(1)} 秒</summary>
          {number}
        </details>
      ) : (
        number
      )}
    </div>
  );
};
