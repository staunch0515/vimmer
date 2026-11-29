// The Scene tab: one scene's fields in collapsible sections — 画面, 文字, 声音, 时长与编排, 图层,
// 数字人 — each with a one-line summary while closed (inspectorModel.ts `sectionSummary`) and its
// rarely used fields behind 高级. Every field of the former single form is in one of them
// (docs/P2-C-界面梳理-报告.md, field table).
import { useEffect, useRef, useState, type Dispatch } from "react";
import type { VideoTimeline } from "../../../../src/types/timeline";
import type { Selection } from "../../model";
import type { Action } from "../../state";
import { renameScene, sceneNameProblem } from "../../sceneOps";
import { subTabFor, type SceneSubTab } from "../../layerList";
import { sectionSummary, type SectionId, type SummaryContext } from "../../inspectorModel";
import { spanLabel, type TimeMap } from "../../timeMap";
import { refName, refPath, useProjectFiles } from "../../studio/session";
import { templateInfo } from "../../templates";
import type { CheckFinding } from "../../renderOptions";
import type { ListenProps } from "../ListenButton";
import type { VoicePanelProps } from "../VoiceoverPanel";
import { InstanceContent, MakeMaster } from "../ComponentControls";
import { LayerPanel } from "../LayerPanel";
import { SceneAvatarFields, type AvatarController } from "../AvatarFields";
import { Empty } from "../fields";
import { Section } from "./Section";
import { PictureSection } from "./PictureSection";
import { TextSection } from "./TextSection";
import { VoiceSection } from "./VoiceSection";
import { TimingSection } from "./TimingSection";
import "./inspector.css";

export type SceneEditorProps = {
  timeline: VideoTimeline;
  selection: Selection;
  playheadMs: number;
  dispatch: Dispatch<Action>;
  onSeekMs?: (ms: number) => void;
  onSceneClip?: (index: number, path: string) => void;
  timeMap?: TimeMap;
  listen?: ListenProps;
  voice?: VoicePanelProps;
  avatar?: { av: AvatarController; findings: CheckFinding[]; onCheck?: () => void };
  /** "Save to my library…" (desktop app, a project open): opens the review for scene `index`. Missing: no button. */
  onSaveToLibrary?: (index: number) => void;
};

const SUB_TAB_KEY = "vimmer-scene-subtab";
const readSubTab = (): SceneSubTab => {
  try {
    return window.localStorage.getItem(SUB_TAB_KEY) === "layers" ? "layers" : "scene";
  } catch {
    return "scene";
  }
};

/**
 * Which of the two sub-tabs shows: the one last chosen (remembered on this machine), switched to
 * Layers when a layer is selected anywhere and to Scene for a keyframe of the scene's picture.
 */
const useSubTab = (selection: Selection): [SceneSubTab, (t: SceneSubTab) => void] => {
  const [tab, setTab] = useState<SceneSubTab>(readSubTab);
  const key = JSON.stringify(selection);
  const [seen, setSeen] = useState(key);
  if (seen !== key) {
    // A new selection: decided while rendering, so the right tab shows at once.
    setSeen(key);
    const next = subTabFor(selection, tab);
    if (next !== tab) setTab(next);
  }
  const choose = (t: SceneSubTab) => {
    setTab(t);
    try {
      window.localStorage.setItem(SUB_TAB_KEY, t);
    } catch {
      /* storage unavailable: the choice lasts until reload */
    }
  };
  return [tab, choose];
};

export const SceneEditor = (props: SceneEditorProps) => {
  const { timeline, selection, playheadMs, dispatch, onSeekMs, listen, voice, avatar, onSceneClip, timeMap, onSaveToLibrary } = props;
  // Names of project files (named by id) in the summaries follow renames.
  useProjectFiles();
  const [sub, setSub] = useSubTab(selection);
  // "Edit" on the scene-text row of the Layers tab: the Scene tab with the 文字 section open.
  const [textFocus, setTextFocus] = useState(0);
  useEffect(() => {
    if (!textFocus) return;
    const section = document.querySelector<HTMLElement>('[data-scene-editor] [data-section="text"]');
    section?.scrollIntoView({ block: "start", behavior: "smooth" });
    section?.querySelector<HTMLTextAreaElement>("[data-scene-text]")?.focus({ preventScroll: true });
  }, [textFocus]);
  if (selection.kind !== "scene" && selection.kind !== "keyframe" && selection.kind !== "layer") {
    return <Empty title="No scene selected" hint="Click a scene block on the timeline to edit it." />;
  }
  const index = selection.kind === "scene" ? selection.index : selection.sceneIndex;
  const scene = timeline.scenes[index];
  if (!scene) return <Empty title="Scene not found" hint="It may have been deleted." />;
  // Where the scene starts in the preview (resolved time): keyframes and pages are scene-relative.
  const span = timeMap?.spans[index];
  const sceneStartMs = span ? span.startMs : timeline.scenes.slice(0, index).reduce((a, s) => a + s.duration_ms, 0);
  const shownLength = span ? spanLabel(span) : null;
  const ctx: SummaryContext = {
    nameOf: refName,
    pathOf: refPath,
    engine: listen?.engine,
    shownMs: span ? span.endMs - span.startMs : undefined,
    templateLabel: scene.template ? templateInfo(scene.template.name)?.label : undefined,
    avatarDefault: Boolean(timeline.brand?.avatar?.photo),
  };
  const summary = (id: SectionId) => sectionSummary(id, scene, ctx);
  // Sections keep their open state across scenes; their content (高级 disclosures, recorder) starts
  // over for another scene.
  const key = `${index}:${scene.id}`;

  return (
    <div className="form scene-sections" data-scene-editor>
      <div className="section-title">
        Scene {index + 1} of {timeline.scenes.length} <span className="dim mono scene-title-id">{scene.id}</span>
      </div>
      <div className="scene-subtabs" role="tablist" aria-label="Scene or its layers">
        <button role="tab" aria-selected={sub === "scene"} className={sub === "scene" ? "scene-subtab active" : "scene-subtab"} onClick={() => setSub("scene")} data-scene-subtab="scene">
          Scene
        </button>
        <button role="tab" aria-selected={sub === "layers"} className={sub === "layers" ? "scene-subtab active" : "scene-subtab"} onClick={() => setSub("layers")} data-scene-subtab="layers">
          Layers <span className="count">{scene.layers?.length ?? 0}</span>
        </button>
      </div>
      {sub === "layers" ? (
        <LayerPanel
          timeline={timeline}
          scene={scene}
          sceneIndex={index}
          selectedIndex={selection.kind === "layer" ? selection.index : -1}
          selectedKeyframe={selection.kind === "layer" ? selection.keyframe : undefined}
          playheadMs={playheadMs}
          sceneStartMs={sceneStartMs}
          onSeekMs={onSeekMs}
          dispatch={dispatch}
          brand={timeline.brand}
          onEditSceneText={() => {
            setSub("scene");
            setTextFocus((n) => n + 1);
          }}
        />
      ) : (
      <>
      <SceneName timeline={timeline} index={index} selection={selection} dispatch={dispatch} />
      {scene.master ? <InstanceContent key={`inst-${key}`} timeline={timeline} index={index} dispatch={dispatch} /> : <MakeMaster key={`mm-${key}`} timeline={timeline} index={index} dispatch={dispatch} />}
      {onSaveToLibrary && (
        <div className="layer-copy-row">
          <button
            className="btn small"
            title="Keep this scene in your own library: it shows under + Scene → My scenes in every video, to fill with new words and pictures"
            onClick={() => onSaveToLibrary(index)}
            data-scene-save-to-library
          >
            Save to my library…
          </button>
        </div>
      )}
      <Section id="picture" summary={summary("picture")} forceOpen={selection.kind === "keyframe"}>
        <PictureSection
          key={key}
          timeline={timeline}
          scene={scene}
          index={index}
          selection={selection}
          playheadMs={playheadMs}
          sceneStartMs={sceneStartMs}
          dispatch={dispatch}
          onSceneClip={onSceneClip}
        />
      </Section>
      <Section id="text" summary={summary("text")} openKey={textFocus}>
        <TextSection key={key} timeline={timeline} scene={scene} index={index} sceneStartMs={sceneStartMs} dispatch={dispatch} listen={listen} onSeekMs={onSeekMs} />
      </Section>
      <Section id="voice" summary={summary("voice")}>
        <VoiceSection key={key} scene={scene} index={index} dispatch={dispatch} listen={listen} voice={voice} />
      </Section>
      <Section id="timing" summary={summary("timing")}>
        <TimingSection key={key} scene={scene} index={index} count={timeline.scenes.length} span={span} shown={shownLength} dispatch={dispatch} />
      </Section>
      <Section id="avatar" summary={summary("avatar")}>
        <SceneAvatarFields timeline={timeline} index={index} dispatch={dispatch} findings={avatar?.findings ?? []} onCheck={avatar?.onCheck} />
      </Section>
      </>
      )}
    </div>
  );
};

/**
 * The scene's name (its id): typed freely, saved on Enter or when the field is left (one undo
 * step), Escape puts the current name back. A name still being typed is also saved when the field
 * goes away (the scene deselected by a click elsewhere, which removes the field before it can
 * blur) or another scene is selected. An empty name or one another scene has is never saved; the
 * field says why. What refers to the scene by name follows (sceneOps.ts `renameScene`).
 */
const SceneName = ({ timeline, index, selection, dispatch }: { timeline: VideoTimeline; index: number; selection: Selection; dispatch: Dispatch<Action> }) => {
  const current = timeline.scenes[index]?.id ?? "";
  const [draft, setDraft] = useState(current);
  // The latest document and draft, for saving when the field goes away.
  const latest = useRef({ timeline, index, draft, dispatch });
  latest.current = { timeline, index, draft, dispatch };
  const save = (selectionAfter?: Selection) => {
    const { timeline: t, index: i, draft: d, dispatch: send } = latest.current;
    const r = renameScene(t, i, d);
    if (r?.ok) send({ type: "commitTimeline", timeline: r.timeline, selection: selectionAfter });
    return r;
  };
  // Another scene selected: save what was typed for the previous one, then show this one's name.
  const shownIndex = useRef(index);
  useEffect(() => {
    if (shownIndex.current !== index) {
      const prev = latest.current;
      const r = renameScene(prev.timeline, shownIndex.current, prev.draft);
      if (r?.ok) prev.dispatch({ type: "commitTimeline", timeline: r.timeline });
      shownIndex.current = index;
    }
    setDraft(current);
    // Only when the scene or its name changes (undo, another scene).
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [current, index]);
  // The field goes away (deselected): save a valid name still being typed.
  useEffect(() => () => void save(), []);
  const problem = draft.trim() === current ? null : sceneNameProblem(timeline, index, draft);
  const commit = () => {
    if (problem) return;
    if (!save(selection)) setDraft(current);
  };
  return (
    <label className="field scene-name">
      <span className="field-label">Name</span>
      <input
        data-scene-name
        value={draft}
        spellCheck={false}
        aria-invalid={problem ? true : undefined}
        title="The scene's name: shown on the timeline, and how other parts of the video refer to it"
        onChange={(e) => setDraft(e.target.value)}
        onBlur={() => (problem ? setDraft(current) : commit())}
        onKeyDown={(e) => {
          e.stopPropagation();
          if (e.key === "Enter" && !e.nativeEvent.isComposing) commit();
          if (e.key === "Escape") setDraft(current);
        }}
      />
      {problem && (
        <span className="scene-name-problem" role="alert">
          {problem}
        </span>
      )}
    </label>
  );
};
