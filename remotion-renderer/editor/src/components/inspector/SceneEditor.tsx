// The Scene tab: one scene's fields in collapsible sections — 画面, 文字, 声音, 时长与编排, 图层,
// 数字人 — each with a one-line summary while closed (inspectorModel.ts `sectionSummary`) and its
// rarely used fields behind 高级. Every field of the former single form is in one of them
// (docs/P2-C-界面梳理-报告.md, field table).
import type { Dispatch } from "react";
import type { VideoTimeline } from "../../../../src/types/timeline";
import type { Selection } from "../../model";
import type { Action } from "../../state";
import { sectionSummary, type SectionId, type SummaryContext } from "../../inspectorModel";
import { spanLabel, type TimeMap } from "../../timeMap";
import { refName, refPath, useProjectFiles } from "../../studio/session";
import { templateInfo } from "../../templates";
import type { CheckFinding } from "../../renderOptions";
import type { ListenProps } from "../ListenButton";
import type { VoicePanelProps } from "../VoiceoverPanel";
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
};

export const SceneEditor = (props: SceneEditorProps) => {
  const { timeline, selection, playheadMs, dispatch, onSeekMs, listen, voice, avatar, onSceneClip, timeMap } = props;
  // Names of project files (named by id) in the summaries follow renames.
  useProjectFiles();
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
      <div className="section-title">Scene {index + 1} of {timeline.scenes.length} <span className="dim mono">{scene.id}</span></div>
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
      <Section id="text" summary={summary("text")}>
        <TextSection key={key} timeline={timeline} scene={scene} index={index} sceneStartMs={sceneStartMs} dispatch={dispatch} listen={listen} onSeekMs={onSeekMs} />
      </Section>
      <Section id="voice" summary={summary("voice")}>
        <VoiceSection key={key} scene={scene} index={index} dispatch={dispatch} listen={listen} voice={voice} />
      </Section>
      <Section id="timing" summary={summary("timing")}>
        <TimingSection key={key} scene={scene} index={index} count={timeline.scenes.length} span={span} shown={shownLength} dispatch={dispatch} />
      </Section>
      <Section id="layers" summary={summary("layers")} forceOpen={selection.kind === "layer"}>
        <LayerPanel
          scene={scene}
          sceneIndex={index}
          selectedIndex={selection.kind === "layer" ? selection.index : -1}
          selectedKeyframe={selection.kind === "layer" ? selection.keyframe : undefined}
          playheadMs={playheadMs}
          sceneStartMs={sceneStartMs}
          onSeekMs={onSeekMs}
          dispatch={dispatch}
          brand={timeline.brand}
        />
      </Section>
      <Section id="avatar" summary={summary("avatar")}>
        <SceneAvatarFields timeline={timeline} index={index} dispatch={dispatch} findings={avatar?.findings ?? []} onCheck={avatar?.onCheck} />
      </Section>
    </div>
  );
};
