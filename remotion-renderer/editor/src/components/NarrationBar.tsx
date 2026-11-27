import { backgroundText, setBackgroundNarration, useBackgroundNarration } from "../resolve";

type Props = {
  /** Narrated scenes by how their length is known (contract 2.7), from the latest resolution; null without one. */
  counts: { measured: number; estimated: number } | null;
  /** Some scene has narration to hear. */
  narratable: boolean;
  status: { busy: boolean; error: string | null; warnings: string[] };
  onListenAll: () => void;
};

/**
 * Under the preview: how the narration's lengths are known (synthesized = measured, the rest
 * estimated by formula; design B.2), and 试听全部 Listen to all, which synthesizes every narrated
 * scene into the render's cache and plays the preview from the start. The preview itself always
 * plays the resolved timeline (scene lengths as the render makes them, synthesized narration
 * heard); this bar keeps no time mapping of its own.
 *
 * In the desktop app, narration still estimated is also synthesized in the background once edits
 * settle (desktop/src-tauri/src/synth.rs, on unless switched off here): its progress
 * ("旁白合成中 3/7") comes from the `measure-progress` event, and the counts turn into
 * "已合成" as the clips land (the editor resolves again).
 */
export const NarrationBar = ({ counts, narratable, status, onListenAll }: Props) => {
  const total = counts ? counts.measured + counts.estimated : 0;
  const bg = useBackgroundNarration();
  const line = backgroundText(bg.status);
  const auto = bg.enabled === true;
  return (
    <div className={counts && counts.estimated === 0 && total > 0 ? "narration-bar on" : "narration-bar"} data-narration-bar role="status">
      <button
        className="btn small"
        data-listen-all
        disabled={status.busy || !narratable}
        title={narratable ? "Synthesize every narrated scene, then play the preview from the start" : "No scene has narration"}
        onClick={onListenAll}
      >
        {status.busy ? (
          <>
            <span className="spinner" aria-hidden /> 正在合成旁白…
          </>
        ) : (
          "🔊 试听全部 Listen to all"
        )}
      </button>
      {counts && total > 0 && (
        <span data-narration-counts className={counts.estimated > 0 ? "warn" : undefined}>
          旁白：已合成 {counts.measured} / 估算 {counts.estimated}
          {counts.estimated > 0
            ? auto
              ? "（≈ 估算的场景长度在合成后会变，后台自动合成）"
              : "（≈ 估算的场景长度在合成后会变，点「试听全部」合成）"
            : "，预览时长与渲染一致"}
        </span>
      )}
      {line && (
        <span data-background-status={bg.status?.state} className={line.tone === "busy" ? undefined : line.tone} title={line.text}>
          {line.tone === "busy" && <span className="spinner" aria-hidden />} {line.text}
        </span>
      )}
      {bg.enabled !== null && (
        <label className="check" title="编辑停止 2 秒后，在后台合成还只是估算的旁白（应用偏好）" style={{ marginLeft: "auto" }}>
          <input type="checkbox" data-background-toggle checked={auto} onChange={(e) => void setBackgroundNarration(e.target.checked)} />
          自动合成 Auto
        </label>
      )}
      {!counts && narratable && !status.busy && !status.error && <span className="dim">点「试听全部」合成旁白并从头播放</span>}
      {status.error && <span className="error" title={status.error}>{status.error}</span>}
      {status.warnings.map((w) => (
        <span key={w} className="warn" title={w}>
          {w}
        </span>
      ))}
    </div>
  );
};
