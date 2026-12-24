import { PreferencesButton } from "../studio/PreferencesDialog";
import { forPlatform } from "../platform";
import type { EditorPage } from "../studio/DramaPage";

type Props = {
  fileName: string;
  dirty: boolean;
  /** What saving did last ("Saved 14:03", "Saving…"); shown after the file name. */
  saveState?: string | null;
  problemCount: number;
  format: { width: number; height: number };
  formats: { width: number; height: number; label: string }[];
  canUndo: boolean;
  canRedo: boolean;
  onNew: () => void;
  onOpen: () => void;
  onSave: () => void;
  onSaveAs: () => void;
  /** Save as template… (desktop app, a project open). Absent: no button. */
  onSaveAsTemplate?: () => void;
  onUndo: () => void;
  onRedo: () => void;
  onResolution: (w: number, h: number) => void;
  onRender: () => void;
  rendering: boolean;
  /** A video made from a storyboard: which of its pages is in front (`ready`: there are shots). */
  page?: { shown: EditorPage; ready: boolean; onShow: (page: EditorPage) => void };
  /** Goes to the projects screen (desktop app). Absent: no button. */
  onHome?: () => void;
};

export const Toolbar = (p: Props) => {
  // The timeline's own tools go while the storyboard or the sample is in front.
  const timeline = !p.page || p.page.shown === "timeline";
  const current = `${p.format.width}x${p.format.height}`;
  return (
    <header className="toolbar glass">
      <div className="brand">
        <span className="logo" aria-hidden />
        <span>Vimmer</span>
        <span className="brand-sub">Studio</span>
      </div>
      <div className="divider" />
      {p.onHome && <button className="btn ghost" onClick={p.onHome} title="All projects">Projects</button>}
      {/* 偏好设置: the desktop app only (where there is a Projects button). */}
      {p.onHome && <PreferencesButton />}
      {/* Desktop app: a video is a project; New goes to the projects screen, Open asks for a project folder. */}
      <button className="btn ghost" onClick={p.onNew} title={forPlatform(p.onHome ? "New project (⌘N)" : "New (⌘N)")}>New</button>
      <button className="btn ghost" onClick={p.onOpen} title={forPlatform(p.onHome ? "Open a project folder, also one outside the projects folder (⌘O)" : "Open (⌘O)")} data-open>Open</button>
      <button className="btn ghost" onClick={p.onSave} title={forPlatform(p.onHome ? "Save the project (⌘S)" : "Save (⌘S)")}>Save</button>
      {!timeline ? null : p.onHome ? (
        <button className="btn ghost" onClick={p.onSaveAs} title={forPlatform("Export a copy of the timeline as a JSON file, with the project files it uses (⇧⌘S)")} data-export>Export…</button>
      ) : (
        <button className="btn ghost" onClick={p.onSaveAs} title={forPlatform("Save as (⇧⌘S)")}>Save as</button>
      )}
      {!p.page && p.onSaveAsTemplate && (
        <button className="btn ghost" onClick={p.onSaveAsTemplate} title="Turn this project into a template of your own: next time, fill in new words and pictures (or let the AI write them) and get a video like this one" data-save-as-template>
          Save as template…
        </button>
      )}
      <div className="divider" />
      {p.page && (
        <div className="segmented" role="group" aria-label="Page" data-page={p.page.shown}>
          <button type="button" className={`seg${p.page.shown === "drama" ? " active" : ""}`} aria-pressed={p.page.shown === "drama"} onClick={() => p.page!.onShow("drama")} data-page-drama>Storyboard</button>
          <button type="button" className={`seg${p.page.shown === "sample" ? " active" : ""}`} aria-pressed={p.page.shown === "sample"} disabled={!p.page.ready} title={p.page.ready ? "The whole video from what is made by now, with every voice" : "There are no shots yet"} onClick={() => p.page!.onShow("sample")} data-page-sample>Sample</button>
          <button type="button" className={`seg${timeline ? " active" : ""}`} aria-pressed={timeline} disabled={!p.page.ready && !timeline} title={p.page.ready ? undefined : "There are no shots yet"} onClick={() => p.page!.onShow("timeline")} data-page-timeline>Timeline</button>
        </div>
      )}
      {timeline && <>
      {p.page && <div className="divider" />}
      <button className="btn ghost" onClick={p.onUndo} disabled={!p.canUndo} title={forPlatform("Undo (⌘Z)")}>Undo</button>
      <button className="btn ghost" onClick={p.onRedo} disabled={!p.canRedo} title={forPlatform("Redo (⇧⌘Z)")}>Redo</button>
      <div className="divider" />
      <label className="field-inline">
        <span className="dim">Format</span>
        <select value={current} onChange={(e) => {
          const [w, h] = e.target.value.split("x").map(Number);
          p.onResolution(w, h);
        }}>
          {p.formats.map((r) => (
            <option key={r.label} value={`${r.width}x${r.height}`}>{r.label}</option>
          ))}
        </select>
      </label>
      </>}
      <span className="file-name" title={p.fileName}>
        {p.fileName}
        {p.dirty && <span className="dirty" aria-label="unsaved changes"> •</span>}
        {p.saveState && <span className="save-state" data-save-state>{p.saveState}</span>}
      </span>
      <span className="spacer" />
      {timeline && <>
      <span className={`status ${p.problemCount ? "warn" : "ok"}`}>
        <span className="dot" />
        {p.problemCount ? `${p.problemCount} issue${p.problemCount > 1 ? "s" : ""}` : "Ready to render"}
      </span>
      <button className="btn primary" onClick={p.onRender} disabled={p.rendering} title="Render to MP4">
        {p.rendering ? "Rendering…" : "Render"}
      </button>
      </>}
    </header>
  );
};
