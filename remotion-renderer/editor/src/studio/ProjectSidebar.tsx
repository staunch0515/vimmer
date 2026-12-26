import { useState } from "react";
import { AssetPanel, type AssetBoard } from "./AssetPanel";
import { HistoryPanel } from "./HistoryPanel";
import { RendersPanel } from "./RendersPanel";
import type { AssetInfo, ChangedAsset, ProjectSummary, VersionInfo } from "./types";
import { forPlatform } from "../platform";

type Props = {
  /** Beside the storyboard. */
  board?: AssetBoard;
  project: ProjectSummary;
  /** The editor's current document. */
  timelineJson: string;
  sceneLabel?: string | null;
  onUseAsset?: (asset: AssetInfo) => void;
  /** Spreads a video over the selected scenes (present when consecutive scenes are selected). */
  onSpreadAsset?: (asset: AssetInfo) => void;
  spreadCount?: number;
  /** Bumped when project files changed outside the sidebar. */
  assetsKey?: number;
  /** Bumped when a render finished; also switches to the Exports tab. */
  rendersKey?: number;
  onProjectChanged?: (project: ProjectSummary) => void;
  /** Leaves the editor for the Home screen. */
  onHome?: () => void;
  onAssets?: (dir: string, assets: AssetInfo[]) => void;
  onNameByIds?: () => number;
  onAssetChanged?: (change: ChangedAsset, how: "rename" | "replace", dir: string) => void;
  /** The History tab: saved versions and the autosave switch (absent: no tab). */
  history?: { refreshKey: number; dirty: boolean; autosave: boolean; onAutosave: (on: boolean) => void; onRestore: (v: VersionInfo) => Promise<void> };
};

type Tab = "assets" | "renders" | "history";

/** The editor's left sidebar for a project: its files and its renders. */
export const ProjectSidebar = ({ board, project, timelineJson, sceneLabel, onUseAsset, onSpreadAsset, spreadCount, assetsKey, rendersKey = 0, onProjectChanged, onHome, onAssets, onNameByIds, onAssetChanged, history }: Props) => {
  const [tab, setTab] = useState<Tab>("assets");
  // A finished render brings its history forward once.
  const [seenRenders, setSeenRenders] = useState(rendersKey);
  if (rendersKey !== seenRenders) {
    setSeenRenders(rendersKey);
    setTab("renders");
  }
  return (
    <div className="st-sidebar">
      <div className="st-sidebar-head">
        {onHome && (
          <button className="btn ghost small" onClick={onHome} title="All projects">
            ← Projects
          </button>
        )}
        <span className="st-sidebar-name" title={project.dir}>
          {project.name}
        </span>
      </div>
      <div className="tabs" role="tablist">
        <button role="tab" aria-selected={tab === "assets"} className={`tab${tab === "assets" ? " active" : ""}`} onClick={() => setTab("assets")}>
          Assets
        </button>
        <button role="tab" aria-selected={tab === "renders"} className={`tab${tab === "renders" ? " active" : ""}`} onClick={() => setTab("renders")}>
          Exports{project.renders > 0 ? ` ${project.renders}` : ""}
        </button>
        {history && (
          <button role="tab" aria-selected={tab === "history"} className={`tab${tab === "history" ? " active" : ""}`} onClick={() => setTab("history")} data-history-tab>
            History
          </button>
        )}
      </div>
      {tab === "history" && history ? (
        <HistoryPanel dir={project.dir} {...history} />
      ) : tab === "assets" ? (
        <AssetPanel board={board} dir={project.dir} timelineJson={timelineJson} sceneLabel={sceneLabel} onUse={onUseAsset} onSpread={onSpreadAsset} spreadCount={spreadCount} refreshKey={assetsKey} onAssets={onAssets} onNameByIds={onNameByIds} onChanged={onAssetChanged} />
      ) : (
        <RendersPanel dir={project.dir} refreshKey={rendersKey} onProjectChanged={onProjectChanged} />
      )}
    </div>
  );
};

type PlainProps = {
  /** The file's name, or "Untitled". */
  fileName: string;
  onHome: () => void;
  /** Makes a project from the saved file. Absent while there is nothing saved to import. */
  onMakeProject?: () => void;
};

/** The sidebar for a timeline file that is not in a project: where its files are, and the way to projects. */
export const PlainFileSidebar = ({ fileName, onHome, onMakeProject }: PlainProps) => (
  <div className="st-sidebar">
    <div className="st-sidebar-head">
      <button className="btn ghost small" onClick={onHome} title="All projects">
        ← Projects
      </button>
      <span className="st-sidebar-name" title={fileName}>
        {fileName}
      </span>
    </div>
    <div className="st-plain">
      <div className="section-label">Not a project yet</div>
      <p className="dim">This video is not saved as a project. Until it is, its images, audio and clips are read from the app's shared folder and it has no exported videos.</p>
      <p className="dim">{forPlatform("Save (⌘S) makes it a project: a folder that keeps its timeline, media and exported videos together.")}</p>
      <button className="btn small" disabled={!onMakeProject} onClick={onMakeProject} data-make-project>
        Save as a project…
      </button>
    </div>
  </div>
);
