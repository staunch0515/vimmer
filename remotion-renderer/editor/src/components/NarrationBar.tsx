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
 */
export const NarrationBar = ({ counts, narratable, status, onListenAll }: Props) => {
  const total = counts ? counts.measured + counts.estimated : 0;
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
          {counts.estimated > 0 ? "（≈ 估算的场景长度在合成后会变，点「试听全部」合成）" : "，预览时长与渲染一致"}
        </span>
      )}
      {!counts && narratable && !status.busy && !status.error && <span className="dim">点「试听全部」合成旁白并从头播放</span>}
      {status.error && <span className="error">{status.error}</span>}
      {status.warnings.map((w) => (
        <span key={w} className="warn">
          {w}
        </span>
      ))}
    </div>
  );
};
