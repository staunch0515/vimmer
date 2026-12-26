import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { errorText, useStudioApi } from "./api";
import { madeByVimmer } from "./drama";
import {
  confirmFacts, describable, formatUsd, searchAssets, summaryLine, transcriptExcerpt, transcriptLabel,
  understandingLabel, understandingStateOf, unanalyzed,
} from "./assetInsight";
import { takeDrops } from "./drops";
import { ASSET_FILTERS, assetFacts, countAssets, filterAssets, usedByLabel, type AssetFilter } from "./format";
import { Modal } from "./Modal";
import { StockDialog } from "./StockDialog";
import type { AssetInfo, AssetKind, ChangedAsset, UnderstandingEstimate } from "./types";
import { assetRef } from "../mediaRefs";
import { openTalkEditor } from "../talkOpen";
import { subscribeAnalysis, takeAnalysisRequest } from "../analysisRequest";
import { openCutFromMedia } from "../cutOpen";
import "./assetInsight.css";

/**
 * The drag type of an asset dragged out of the panel; the data is `{path, kind, durationMs, width,
 * height}` as JSON (an AssetDrag), so a clip dropped on the stage fits its scene at once.
 */
export const ASSET_DRAG_TYPE = "application/x-vimmer-asset";

/** What "use" does with each kind in the current scene; null: nothing to do from here. */
export type AssetDrag = Pick<AssetInfo, "path" | "kind"> & Partial<Pick<AssetInfo, "id" | "durationMs" | "width" | "height" | "hasAudio">>;

/** How the timeline names a file of the panel: `asset:<id>` when it has an id, else its path. */
export const assetRefOf = (a: { path: string; id?: string | null }): string => (a.id ? assetRef(a.id) : a.path);

export const USE_LABEL: Record<AssetKind, string | null> = {
  image: "Use as scene image",
  video: "Use as scene video",
  audio: "Use as scene audio",
  icon: "Add as icon layer",
  font: null,
};

/** The panel beside a storyboard: where that uses a file, and what can be done with it there. */
export type AssetBoard = { uses: (asset: AssetInfo) => string[]; actions: (asset: AssetInfo) => ReactNode; onAssets: (assets: AssetInfo[]) => void; /** Counts up with every change of the storyboard: files may be new, or used now. */ version: number };

type Props = {
  /** On the storyboard instead of the timeline. */
  board?: AssetBoard;
  /** The project folder. */
  dir: string;
  /** The editor's current document (saved or not): decides what counts as used. */
  timelineJson: string;
  /** The scene "use" applies to, for the button's tooltip. */
  sceneLabel?: string | null;
  /** Puts the asset into the current scene. Absent: the panel only manages files. */
  onUse?: (asset: AssetInfo) => void;
  /** "铺到所选场景": the video over the selected consecutive scenes, one long take (P2 batch B). */
  onSpread?: (asset: AssetInfo) => void;
  spreadCount?: number;
  /** Bumped by the owner when files changed outside the panel (an import from the inspector). */
  refreshKey?: number;
  /** The project's media files, each time the list is read. */
  onAssets?: (dir: string, assets: AssetInfo[]) => void;
  /**
   * Before a rename or a replace: the editor names the project's files by id in its document (a
   * reference by path would not follow the file). Returns how many references it changed.
   */
  onNameByIds?: () => number;
  /** A file was renamed or replaced (same id). */
  onChanged?: (change: ChangedAsset, how: "rename" | "replace", dir: string) => void;
};

const Tile = ({ asset, url }: { asset: AssetInfo; url: string }) => {
  switch (asset.kind) {
    case "image":
    case "icon":
      return <img className={`st-asset-img ${asset.kind}`} src={url} alt="" draggable={false} />;
    case "video":
      // The first frame, without downloading the clip.
      return <video className="st-asset-img" src={`${url}#t=0.1`} preload="metadata" muted playsInline />;
    case "audio":
      return (
        <span className="st-asset-glyph" aria-hidden>
          ♪
        </span>
      );
    case "font":
      return (
        <span className="st-asset-glyph" aria-hidden>
          Aa
        </span>
      );
  }
};

const Preview = ({ asset, url }: { asset: AssetInfo; url: string }) => {
  switch (asset.kind) {
    case "image":
    case "icon":
      return <img className={`st-preview-media ${asset.kind}`} src={url} alt={asset.name} />;
    case "video":
      return <video className="st-preview-media" src={url} controls preload="metadata" />;
    case "audio":
      return <audio className="st-preview-audio" src={url} controls preload="metadata" />;
    case "font":
      return <div className="st-preview-font">Aa Bb Cc 123</div>;
  }
};

const secs = (ms: number) => `${(ms / 1000).toFixed(1).replace(/\.0$/, "")} s`;

/** The description, tags, shots and transcript of the selected file (P3). */
const Insight = ({ asset }: { asset: AssetInfo }) => {
  const u = asset.understanding;
  const state = understandingLabel(asset);
  const t = transcriptLabel(asset);
  return (
    <div className="st-insight" data-insight>
      <div className="st-insight-row">
        <span className={`st-badge ${state.tone}`} data-understanding-state={understandingStateOf(asset)}>
          {state.text}
        </span>
        {t && (
          <span className={`st-badge ${t.tone}`} data-transcript-state={asset.transcriptState} title={asset.transcriptError ?? undefined}>
            {t.text}
          </span>
        )}
        {u?.model && <span className="dim small-text">{u.model}</span>}
      </div>
      {asset.understandingError && <div className="st-insight-error">{asset.understandingError}</div>}
      {u?.summary && <p className="st-insight-summary">{u.summary}</p>}
      {u && u.tags.length > 0 && (
        <div className="st-tags">
          {u.tags.map((tag) => (
            <span key={tag} className="st-tag">
              {tag}
            </span>
          ))}
        </div>
      )}
      {u && u.shots.length > 0 && (
        <ol className="st-shots">
          {u.shots.map((s) => (
            <li key={`${s.startMs}-${s.endMs}`}>
              <span className="dim">
                {secs(s.startMs)}–{secs(s.endMs)}
              </span>{" "}
              {s.text}
            </li>
          ))}
        </ol>
      )}
      {u?.quality && (!u.quality.usable || u.quality.notes) && (
        <div className={u.quality.usable ? "dim" : "st-insight-error"}>
          {u.quality.usable ? "" : "May be unusable."}
          {u.quality.notes}
        </div>
      )}
      {asset.transcript?.text ? (
        <details className="st-transcript">
          <summary>Transcript: {transcriptExcerpt(asset, 40)}</summary>
          <div>
            {asset.transcript.segments.length
              ? asset.transcript.segments.map((s) => (
                  <div key={s.startMs}>
                    <span className="dim">{secs(s.startMs)}</span> {s.text}
                  </div>
                ))
              : asset.transcript.text}
          </div>
        </details>
      ) : asset.transcript && asset.transcriptState === "done" ? (
        <div className="dim">Transcript: no speech</div>
      ) : null}
    </div>
  );
};

type AnalyzeRun = { job: string; ids: string[]; done: number; failed: number; usd: number };

/** "分析素材…": the estimate, what is sent, the cost; nothing is sent before 开始分析. */
const AnalyzeDialog = ({
  dir,
  targets,
  onClose,
  onStarted,
}: {
  dir: string;
  targets: AssetInfo[];
  onClose: () => void;
  onStarted: (run: AnalyzeRun) => void;
}) => {
  const api = useStudioApi();
  const [estimate, setEstimate] = useState<UnderstandingEstimate | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [starting, setStarting] = useState(false);
  const ids = targets.map((a) => a.id!).filter(Boolean);
  useEffect(() => {
    api.understandingEstimate(dir, ids).then(setEstimate, (e) => setError(errorText(e)));
    // Once per opening.
  }, []);
  const names = Object.fromEntries(targets.map((a) => [a.id!, a.name]));
  const facts = estimate ? confirmFacts(estimate, names) : null;
  const start = async () => {
    if (!estimate) return;
    setStarting(true);
    try {
      const sent = estimate.items.map((i) => i.id);
      const { job } = await api.understandingStart(dir, sent);
      onStarted({ job, ids: sent, done: 0, failed: 0, usd: 0 });
      onClose();
    } catch (e) {
      setError(errorText(e));
      setStarting(false);
    }
  };
  return (
    <Modal title="Analyze media" onClose={onClose} dismissible={!starting}>
      <div className="st-form st-analyze" data-analyze-dialog>
        {!estimate && !error && <span className="dim">Estimating (nothing is sent)…</span>}
        {error && <span className="field-error">{error}</span>}
        {facts && estimate && (
          <>
            <p className="st-analyze-statement" data-analyze-statement>
              {facts.statement}
            </p>
            {facts.files > 0 && (
              <ul className="st-analyze-list">
                {facts.lines.map((l) => (
                  <li key={l}>{l}</li>
                ))}
              </ul>
            )}
            {facts.skipped.length > 0 && (
              <div className="dim small-text">
                Not analyzed:
                {facts.skipped.map((l) => (
                  <div key={l}>{l}</div>
                ))}
              </div>
            )}
            <div className="dim small-text">
              Model {facts.model} (change it in Preferences). On-device transcription stays on this machine; the results are written to the project's media.json, which the assistant uses to pick media by content. The actual cost is whatever the endpoint reports.
            </div>
            {estimate.problem && (
              <div className="field-error" data-analyze-problem>
                {estimate.problem}
              </div>
            )}
          </>
        )}
        <div className="st-actions end">
          <button className="btn ghost" onClick={onClose} disabled={starting}>
            Cancel
          </button>
          <button
            className="btn primary"
            data-analyze-confirm
            disabled={!estimate || !!estimate.problem || estimate.items.length === 0 || starting}
            onClick={() => void start()}
          >
            {starting ? "Starting…" : facts && facts.cost === null ? "Send and analyze" : `Send and analyze (about ${facts?.cost ?? "…"})`}
          </button>
        </div>
      </div>
    </Modal>
  );
};

export const AssetPanel = ({ board, dir, timelineJson, sceneLabel, onUse, onSpread, spreadCount, refreshKey = 0, onAssets, onNameByIds, onChanged }: Props) => {
  const api = useStudioApi();
  const [assets, setAssets] = useState<AssetInfo[] | null>(null);
  const [filter, setFilter] = useState<AssetFilter>("all");
  const [selected, setSelected] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [stock, setStock] = useState(false);
  /** The new name being typed for the selected file (null: not renaming). */
  const [renaming, setRenaming] = useState<string | null>(null);
  /** Search over names, summaries, tags and transcripts. */
  const [query, setQuery] = useState("");
  /** What Vimmer made for the storyboard is folded away: the user's own files come first. */
  const [showMade, setShowMade] = useState(false);
  /** The files the "分析素材" dialog is open for. */
  const [analyzing, setAnalyzing] = useState<AssetInfo[] | null>(null);
  /** The description job running (its progress), or the last one's result. */
  const [run, setRun] = useState<AnalyzeRun | null>(null);
  const [runNote, setRunNote] = useState<string | null>(null);
  const latest = useRef({ dir, timelineJson });
  latest.current = { dir, timelineJson };
  const report = useRef(onAssets);
  report.current = (from, list) => (onAssets?.(from, list), board?.onAssets(list));

  const load = useCallback(async () => {
    const asked = latest.current;
    try {
      const list = await api.listAssets(asked.dir, asked.timelineJson);
      // An answer for an older document or another project is dropped.
      if (latest.current.dir !== asked.dir) return;
      report.current?.(asked.dir, list);
      if (latest.current.timelineJson === asked.timelineJson) setAssets(list);
    } catch (e) {
      setError(errorText(e));
      setAssets((a) => a ?? []);
    }
  }, [api]);

  // Usage follows the document; wait for a pause in typing before asking again.
  useEffect(() => {
    const handle = window.setTimeout(() => void load(), assets === null ? 0 : 300);
    return () => window.clearTimeout(handle);
    // `assets` only decides the first delay.
  }, [load, dir, timelineJson, refreshKey, board?.version]);
  useEffect(() => {
    setAssets(null);
    setSelected(null);
    setRenaming(null);
    setError(null);
    setNote(null);
  }, [dir]);

  const importFiles = useCallback(
    async (sources: string[]) => {
      if (sources.length === 0) return;
      setBusy(true);
      setError(null);
      try {
        const got = await api.importAssets(latest.current.dir, sources);
        const added = got.filter((g) => !g.reused).length;
        const reused = got.length - added;
        setNote(
          [added ? `Added ${added} file${added === 1 ? "" : "s"}.` : "", reused ? `${reused} already in the project.` : ""].filter(Boolean).join(" "),
        );
        if (got.length) setSelected(got[got.length - 1].path);
        setFilter("all");
      } catch (e) {
        setError(errorText(e));
      }
      setBusy(false);
      await load();
    },
    [api, load],
  );

  // Files dropped from Finder anywhere on the window go into the project.
  useEffect(() => takeDrops((on) => api.onFilesDropped(on), (paths) => void importFiles(paths)), [api, importFiles]);

  // Description progress (P3) and finished transcripts: the list is read again.
  const runRef = useRef(run);
  runRef.current = run;
  useEffect(() => {
    let offs: (() => void)[] = [];
    let closed = false;
    void Promise.all([
      api.onUnderstandingProgress((p) => {
        const current = runRef.current;
        if (!current || p.job !== current.job) return;
        if (p.state === "finished") {
          setRun(null);
          setRunNote(
            `Analysis finished: ${p.done} succeeded${p.failed ? `, ${p.failed} failed` : ""}${p.cancelled ? `, ${p.cancelled} cancelled` : ""}.${p.usd > 0 ? ` Actual cost ${formatUsd(p.usd)}.` : ""}`,
          );
          void load();
          return;
        }
        if (p.state === "done" || p.state === "failed") {
          setRun({ ...current, done: current.done + (p.state === "done" ? 1 : 0), failed: current.failed + (p.state === "failed" ? 1 : 0), usd: current.usd + p.usd });
        }
        void load();
      }),
      api.onTranscriptProgress((p) => {
        if (p.dir === latest.current.dir) void load();
      }),
    ]).then((u) => (closed ? u.forEach((f) => f()) : (offs = u)));
    return () => {
      closed = true;
      offs.forEach((f) => f());
    };
  }, [api, load]);

  const run_ = async (work: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    setNote(null);
    try {
      await work();
    } catch (e) {
      setError(errorText(e));
    }
    setBusy(false);
    await load();
  };

  const counts = countAssets(assets ?? []);
  const shown = searchAssets(filterAssets(assets ?? [], filter), query);
  const pendingAnalysis = unanalyzed(assets ?? []);
  // P3-2: the assistant panel's "分析素材…" hint opens this panel's own confirmation.
  const pendingRef = useRef(pendingAnalysis);
  pendingRef.current = pendingAnalysis;
  const runningRef = useRef(run);
  runningRef.current = run;
  useEffect(() => {
    const open = () => {
      if (!takeAnalysisRequest()) return;
      if (runningRef.current) return;
      if (pendingRef.current.length) setAnalyzing(pendingRef.current);
      else setRunNote("All analyzable media has been analyzed.");
    };
    if (assets !== null) open();
    return subscribeAnalysis(open);
  }, [assets !== null]);
  const current = assets?.find((a) => a.path === selected) ?? null;

  const removeUnused = () =>
    run_(async () => {
      const yes = await api.confirm(
        `Move ${counts.unused} unused file${counts.unused === 1 ? "" : "s"} to the Trash?\n\nOnly files no scene, music, brand setting or short drama uses are moved. You can put them back from the Trash.`,
        "Move to Trash",
      );
      if (!yes) return;
      const removed = await api.trashUnusedAssets(dir, timelineJson);
      setNote(`Moved ${removed.length} file${removed.length === 1 ? "" : "s"} to the Trash.`);
      setSelected(null);
    });
  /** Names the document's references by id first, and says so when that changed it. */
  const byIds = (): string => {
    const n = onNameByIds?.() ?? 0;
    return n ? ` The timeline now names ${n === 1 ? "it" : "its files"} by id (save to keep that).` : "";
  };
  const rename = (asset: AssetInfo, name: string) =>
    run_(async () => {
      if (!asset.id) throw new Error("This file has no id yet; open the project again and retry.");
      const trimmed = name.trim();
      if (!trimmed || trimmed === asset.name) return;
      const said = byIds();
      const changed = await api.renameAsset(dir, asset.id, trimmed);
      setRenaming(null);
      setSelected(changed.path);
      onChanged?.(changed, "rename", dir);
      setNote(`Renamed to ${trimmed}. Every scene that uses it keeps it.${said}`);
    });
  const replace = (asset: AssetInfo) =>
    run_(async () => {
      if (!asset.id) throw new Error("This file has no id yet; open the project again and retry.");
      const [source] = await api.pickMediaFiles();
      if (!source) return;
      const users = asset.usedBy.length ? `\n\nUsed by ${asset.usedBy.join(", ")}: they show the new file, and scenes that follow the clip's length are timed again.` : "";
      const yes = await api.confirm(`Replace “${asset.name}” with “${source.split("/").pop()}”?${users}`, "Replace");
      if (!yes) return;
      const said = byIds();
      const changed = await api.replaceAsset(dir, asset.id, source);
      setSelected(changed.path);
      onChanged?.(changed, "replace", dir);
      setNote(`Replaced. Its preview files are being made again.${said}`);
    });
  const removeOne = (asset: AssetInfo) =>
    run_(async () => {
      const yes = await api.confirm(`Move “${asset.name}” to the Trash?`, "Move to Trash");
      if (!yes) return;
      await api.trashAsset(dir, asset.path, timelineJson);
      setSelected(null);
    });

  const tile = (a: AssetInfo) => {
    const uses = board?.uses(a);
    const used = uses ? (uses.length ? uses[0] + (uses.length > 1 ? ` +${uses.length - 1}` : "") : "Not used") : a.usedBy.length ? `Used ×${a.usedBy.length}` : "Not used";
    const users = usedByLabel(uses ?? a.usedBy);
    return (
        <button
          key={a.path}
          className={`st-asset${selected === a.path ? " selected" : ""}`}
          onClick={() => setSelected(selected === a.path ? null : a.path)}
          draggable
          onDragStart={(e) => {
            const drag: AssetDrag = { path: a.path, id: a.id, kind: a.kind, durationMs: a.durationMs, width: a.width, height: a.height, hasAudio: a.hasAudio };
            e.dataTransfer.setData(ASSET_DRAG_TYPE, JSON.stringify(drag));
            e.dataTransfer.setData("text/plain", a.path);
            e.dataTransfer.effectAllowed = "copy";
          }}
          title={[a.path, assetFacts(a), users, a.credit, summaryLine(a, 200), a.understanding?.tags.join(" · ")].filter(Boolean).join("\n")}
        >
          <span className="st-asset-thumb">
            <Tile asset={a} url={api.fileUrl(a.file, a.modifiedMs)} />
            <span className={`st-used${used === "Not used" ? "" : " on"}`}>{used}</span>
          </span>
          <span className="st-asset-name">
            <span className={`st-dot ${understandingLabel(a).tone}`} title={understandingLabel(a).text} data-state={understandingStateOf(a)} />
            {a.name}
          </span>
          {summaryLine(a, 40) && <span className="st-asset-summary">{summaryLine(a, 40)}</span>}
        </button>
    );
  };
  const mine = shown.filter((a) => !madeByVimmer(a.path));
  const theirs = shown.filter((a) => madeByVimmer(a.path));
  const madeOpen = showMade || (query.trim() !== "" && theirs.length > 0) || (!!current && madeByVimmer(current.path));

  return (
    <div className="st-assets">
      <div className="st-panel-head">
        <button className="btn small" disabled={busy} data-assets-add title="Photos, clips, songs, icons and fonts from this computer; or drop them on the window" onClick={() => void api.pickMediaFiles().then(importFiles, (e) => setError(errorText(e)))}>
          Add files…
        </button>
        <button className="btn small" disabled={busy} onClick={() => setStock(true)} title="Free pictures and clips: built-in photos, Pexels and Pixabay" data-stock-open>
          Free photos…
        </button>
      </div>
      {stock && (
        <StockDialog
          dir={dir}
          timelineJson={timelineJson}
          onClose={() => setStock(false)}
          onAdded={(path) => {
            setSelected(path);
            setFilter("all");
            void load();
          }}
        />
      )}

      {assets && assets.length > 0 && (
        <div className="st-filters" role="tablist" aria-label="Filter assets">
          {ASSET_FILTERS.filter((f) => f.value === "all" || counts[f.value] > 0).map((f) => (
            <button
              key={f.value}
              role="tab"
              aria-selected={filter === f.value}
              className={`st-chip${filter === f.value ? " active" : ""}`}
              onClick={() => setFilter(f.value)}
            >
              {f.label}
              <span className="dim"> {counts[f.value]}</span>
            </button>
          ))}
        </div>
      )}

      {assets && assets.length > 0 && (
        <div className="st-asset-tools">
          <input
            type="search"
            value={query}
            placeholder="Search…"
            title="Search file names, descriptions, tags and transcripts"
            aria-label="Search assets: file names, descriptions, tags, transcripts"
            data-asset-search
            onChange={(e) => setQuery(e.target.value)}
          />
          {!board && pendingAnalysis.length > 0 && !run && (
            <button
              className="btn small"
              data-analyze-all
              title={`Analyze ${pendingAnalysis.length} unanalyzed file${pendingAnalysis.length === 1 ? "" : "s"}: send frame screenshots and transcripts to the AI to generate descriptions (shows what will be sent and the cost first)`}
              onClick={() => setAnalyzing(pendingAnalysis)}
            >
              <span aria-hidden>✦</span>
              <span className="st-tool-label">Analyze {pendingAnalysis.length}…</span>
              <span className="st-tool-short">{pendingAnalysis.length}</span>
            </button>
          )}
          {!board && (assets ?? []).some((a) => a.id && (a.kind === "video" || a.kind === "image")) && (
            <button
              className="btn small"
              data-cut-from-media
              title="Cut from media: build a video from the analyzed media (you can change the selection) and a one-line request; only text descriptions and transcripts are sent, and the cost is shown first"
              onClick={() => openCutFromMedia(dir, null)}
              aria-label="Cut from media…"
            >
              <span aria-hidden>✂</span>
              <span className="st-tool-label">Cut…</span>
            </button>
          )}
        </div>
      )}
      {run && (
        <div className="st-inline st-analyze-progress" data-analyze-progress>
          Analyzing {run.done + run.failed}/{run.ids.length}
          {run.failed ? `(${run.failed} failed)` : ""}{run.usd > 0 ? `, ${formatUsd(run.usd)} spent` : ""}
          <button className="btn small ghost" data-analyze-cancel onClick={() => void api.understandingCancel(run.job)}>
            Cancel
          </button>
        </div>
      )}
      {runNote && !run && <div className="st-inline">{runNote}</div>}

      {error && (
        <div className="st-inline bad" role="alert">
          {error}
        </div>
      )}
      {note && !error && <div className="st-inline">{note}</div>}

      <div className="st-asset-scroll">
        {assets === null ? (
          <p className="dim st-pad">Loading…</p>
        ) : assets.length === 0 ? (
          <div className="st-drop-hint">
            <p>No files yet</p>
            <p className="dim">Drop images, video, audio, SVG icons or fonts here, or use “Add files…”.</p>
          </div>
        ) : (
          <>
            {shown.length === 0 && <p className="dim st-pad">No files match "{query}".</p>}
            {theirs.length > 0 && <div className="st-asset-group" data-assets-mine={mine.length}>Yours <span className="dim">{mine.length}</span></div>}
            {mine.length === 0 && theirs.length > 0 && !query && <p className="dim st-pad">Your photos, clips and songs go here: “Add files…”, or drop them on the window.</p>}
            <div className="st-asset-grid">{mine.map(tile)}</div>
            {theirs.length > 0 && (
              <>
                <button type="button" className="st-asset-group" aria-expanded={madeOpen} data-assets-made={theirs.length} onClick={() => setShowMade(!madeOpen)}>
                  <span aria-hidden>{madeOpen ? "▾" : "▸"}</span> Made by Vimmer <span className="dim">{theirs.length}</span>
                </button>
                {madeOpen && <div className="st-asset-grid">{theirs.map(tile)}</div>}
              </>
            )}
          </>
        )}
      </div>

      {current && (
        <div className="st-asset-detail">
          {/* The details can be taller than the panel: this bar always leads back to the list. */}
          <div className="st-asset-detail-bar">
            <button className="btn ghost small" onClick={() => setSelected(null)} data-asset-back title="Close the details and show the file list">
              ← All files
            </button>
          </div>
          <Preview asset={current} url={api.fileUrl(current.file, current.modifiedMs)} />
          {renaming !== null ? (
            <form
              className="st-rename"
              onSubmit={(e) => {
                e.preventDefault();
                void rename(current, renaming);
              }}
            >
              <input autoFocus value={renaming} aria-label="New file name" onChange={(e) => setRenaming(e.target.value)} onKeyDown={(e) => e.key === "Escape" && setRenaming(null)} />
              <button className="btn small primary" type="submit" disabled={busy}>
                Rename
              </button>
              <button className="btn small ghost" type="button" onClick={() => setRenaming(null)}>
                Cancel
              </button>
            </form>
          ) : (
            <div className="st-asset-detail-name" title={current.path}>
              {current.name}
            </div>
          )}
          {board?.actions(current)}
          <div className="dim">{assetFacts(current)}</div>
          <div className={(board?.uses(current) ?? current.usedBy).length ? "" : "dim"}>{usedByLabel(board?.uses(current) ?? current.usedBy)}</div>
          {current.credit && (
            <div className="dim st-asset-credit" data-asset-credit>
              {current.credit}
            </div>
          )}
          {!board && <Insight asset={current} />}
          <div className="st-actions">
            {!board && onUse && USE_LABEL[current.kind] && (
              <button
                className="btn small primary"
                onClick={() => onUse(current)}
                title={sceneLabel ? `In scene ${sceneLabel}` : "In the current scene"}
              >
                {USE_LABEL[current.kind]}
              </button>
            )}
            {!board && onSpread && current.kind === "video" && (
              <button
                className="btn small"
                onClick={() => onSpread(current)}
                title="Spread this video from the start across the selected adjacent scenes: one long shot played on, each scene taking the next part for its own length"
                data-spread-asset
              >
                Spread across {spreadCount ?? ""} selected scenes
              </button>
            )}
            {!board && describable(current) && understandingStateOf(current) !== "analyzing" && !run && (
              <button
                className="btn small"
                data-analyze-one
                title="Send this file's frame screenshots and transcript to the AI to generate a description (shows what will be sent and the cost first)"
                onClick={() => setAnalyzing([current])}
              >
                {understandingStateOf(current) === "done" ? "Re-analyze…" : "Analyze media…"}
              </button>
            )}
            {!board && current.id && (current.transcriptState === "failed" || current.transcriptState === "unavailable" || current.transcriptState === "stale") && (
              <button className="btn small" title="Transcribe again with on-device whisper (nothing leaves this machine)" onClick={() => void run_(() => api.transcribeAssets(dir, [current.id!]))}>
                Re-transcribe
              </button>
            )}
            {!board && current.id && (current.kind === "video" || current.kind === "image") && (
              <button
                className="btn small"
                data-cut-from-asset
                title="Cut from media: build a video from this file (you can tick other files too); only text descriptions and transcripts are sent, and the cost is shown first"
                onClick={() => openCutFromMedia(dir, [current.id!])}
              >
                Cut from media…
              </button>
            )}
            {!board && current.kind === "video" && current.hasAudio !== false && (
              <button
                className="btn small"
                data-talk-edit
                title="Edit this video by its recognized text: delete words to delete picture, and remove pauses and filler words in one click (all done on this machine)"
                onClick={() => openTalkEditor(current.id ? assetRef(current.id) : current.path)}
              >
                ✎ Talk edit
              </button>
            )}
            <button className="btn small" onClick={() => void run_(() => api.reveal(current.file))}>
              Show in Finder
            </button>
            {current.id && (
              <>
                <button className="btn small" disabled={busy} title="Rename the file; scenes that use it keep it" onClick={() => setRenaming(current.name)}>
                  Rename…
                </button>
                <button className="btn small" disabled={busy} title="Put another file of the same kind in its place; scenes that use it follow" onClick={() => void replace(current)}>
                  Replace file…
                </button>
              </>
            )}
            <button
              className="btn small danger"
              disabled={busy || current.usedBy.length > 0 || !!board?.uses(current).length}
              title={current.usedBy.length ? board && !board.uses(current).length ? "“Undo last change” would need it" : "In use: take it out of the storyboard or the timeline first" : "Move to the Trash"}
              onClick={() => void removeOne(current)}
            >
              Remove
            </button>
          </div>
        </div>
      )}

      {analyzing && (
        <AnalyzeDialog
          dir={dir}
          targets={analyzing}
          onClose={() => setAnalyzing(null)}
          onStarted={(r) => {
            setRunNote(null);
            setRun(r);
            void load();
          }}
        />
      )}

      {assets && counts.unused > 0 && !current && (
        <div className="st-panel-foot">
          <button className="btn ghost small" disabled={busy} onClick={() => void removeUnused()}>
            Remove {counts.unused} unused…
          </button>
        </div>
      )}
    </div>
  );
};
