import { useCallback, useEffect, useMemo, useReducer, useRef, useState } from "react";
import type { PlayerRef } from "@remotion/player";
import sample from "../../../fixtures/sample-timeline.json";
import type { Scene, SceneMaster, VideoClip, VideoTimeline } from "../../src/types/timeline";
import { checkTimelineTagged, emptyScene, frameToMs, timecode, ALLOWED_RESOLUTIONS, MAX_DURATION_MS, type Selection } from "./model";
import { msToFrames } from "../../src/layout";
import { fitSceneClip, sceneClip, withClipSound } from "./background";
import { reducer, type Action, type EditorState } from "./state";
import { mergeKey, mergesInput } from "./history";
import { boxOf, nudgeBox } from "./subtitleBox";
import { baseName, confirmDiscard, guardClose, parseTimeline, pickSavePath, pickToOpen, saveTimeline, serialize, setWindowTitle } from "./project";
import { exportSummary } from "./studio/format";
import { Toolbar } from "./components/Toolbar";
import { Preview, ProxyToggle } from "./components/Preview";
import { Inspector, type InspectorTab } from "./components/Inspector";
import { EditorTimeline, type TimelineApi } from "./components/EditorTimeline";
import { ShortcutsHelp } from "./components/ShortcutsHelp";
import {
  clickScene,
  copyScenes,
  deleteScenes,
  duplicateScenes,
  insertAfter,
  insertScene,
  insertLibraryScene,
  moveScenesTo,
  nudgeScenes,
  parseScenesClip,
  pasteScenes,
  selectAllScenes,
  sceneSelection,
  selectedScenes,
  splitScene,
  type OpResult,
  type RefContext,
} from "./sceneOps";
import { keepsDefault, routeKey, type Command } from "./shortcuts";
import { RenderPanel } from "./components/RenderPanel";
import { StudioLayout } from "./components/layout/StudioLayout";
import { onAiOpen, type AiOpen } from "./aiLink";
import { adviseLater, dramaApi } from "./studio/drama";
import { looksLikeAzureVoice } from "./voices";
import { DramaPage, type EditorPage } from "./studio/DramaPage";
import type { Watching } from "./studio/VideoStrip";
import {
  applyProgress,
  cancelRender,
  checkBeforeRender,
  listenRender,
  loadRenderDefaults,
  pickRenderOutput,
  renderSupported,
  revealInFinder,
  startRender,
  type RenderView,
} from "./render";
import {
  FALLBACK_DEFAULTS,
  checkKey,
  dropLegacySettings,
  engineInUse,
  findingSelection,
  hasOptions,
  loadLegacySettings,
  loadOptions,
  patchSettings,
  saveOptions,
  settingsInUse,
  toPanelArgs,
  withSettingsInUse,
  type CheckFinding,
  type CheckView,
  type RenderDefaults,
  type RenderOptions,
  type SettingsPatch,
} from "./renderOptions";
import { inTauri } from "./project";
import { assetUrlFor, loadAssetRoot, measureVideoMs } from "./media";
import { resolveAsset } from "../../src/assets";
import { beatMarks, detectBeats, type DetectedBeats } from "./beats";
import { resolveAutoGrades } from "../../src/motion/look";
import { loadMusicLibrary, musicForBeats, pickKey, pickMusic, resolvedMusic, type MusicLibrary, type PickedTrack } from "./music";
import type { BeatStatus } from "./components/SoundPanel";
import { listenKey, rememberClips, type HeardClips, type ListenClip, type TtsChoice } from "./narration";
import { recognizeKey, sendRecognize, speechCounts, speechWaiting, useBackgroundNarration, useResolved } from "./resolve";
import { hasHeardClips } from "./derivedSubtitles";
import { buildTimeMap, displayToCue, previewTimeline as playedTimeline, sceneIndexAt } from "./timeMap";
import { blocksRender, isNote, mergeProblems } from "./problems";
import { CATALOG, templateInfo } from "./templates";
import { listenNarration } from "./listen";
import { paidGate } from "./paidGate";
import { NarrationBar } from "./components/NarrationBar";
import { forgetAudio, useAudioLengths } from "./audioLengths";
import { togglePlay } from "./mediaGate";
import * as vo from "./voiceover";
import type { VoicePanelProps } from "./components/VoiceoverPanel";
import { SceneRecorder } from "./components/SceneRecorder";
import { Teleprompter } from "./components/Teleprompter";
import { AlignScenes } from "./components/AlignScenes";
import "./studio/studio.css";
import { ASSET_DRAG_TYPE, assetRefOf, type AssetBoard, type AssetDrag } from "./studio/AssetPanel";
import { errorText, tauriApi } from "./studio/api";
import { SaveTemplateDialog } from "./studio/SaveTemplateDialog";
import { SaveSceneDialog } from "./studio/SaveSceneDialog";
import { Home } from "./studio/Home";
import { LeaveDialog } from "./studio/LeaveDialog";
import { checkProjectBeforeRender, startProjectRender, type ProjectRenderFinished } from "./studio/projectRender";
import { PlainFileSidebar, ProjectSidebar } from "./studio/ProjectSidebar";
import { Modal } from "./studio/Modal";
import { BUILTIN_CATEGORY, PROJECT_CATEGORY, SceneLibraryDialog, type LibraryExtra } from "./studio/SceneLibraryDialog";
import { insertMaster, masterOf, newInstance } from "./components";
import { AUTOSAVE_IDLE_MS, autosaveEnabled, clockLabel, saveStateLabel, setAutosaveEnabled, shouldAutosave } from "./studio/history";
import { assetFileUrl, clearOpenProject, draftProject, idOfPath, importIntoOpenProject, isProjectFile, pathOfId, refPath, rememberDraftProject, setOpenProject, setProjectFiles, useProjectFiles } from "./studio/session";
import { toIds } from "./mediaRefs";
import type { AssetInfo, ChangedAsset, FilledScene, OpenedProject, ProjectSummary, SaveKind, VersionInfo } from "./studio/types";
import { mediaStore } from "./clipMedia";
import { useTimelineMedia } from "./timelineMedia";
import { consecutive, spreadClip } from "./clipTrim";
import { TalkEditor } from "./components/TalkEditor";
import { closeTalkEditor, openTalkEditor, subscribeTalk, talkRequest, type TalkRequest } from "./talkOpen";
import type { ApplyResult as TalkApplied } from "./talkCut";
import { CutFromMediaDialog } from "./components/CutFromMediaDialog";
import { closeCutFromMedia, cutRequest, subscribeCut, type CutRequest } from "./cutOpen";
import { forPlatform } from "./platform";

// Unsaved work is mirrored here so a crash or reload does not lose it. Cleared on save.
const DRAFT_KEY = "vimmer-studio-draft";

const readDraft = (): VideoTimeline | null => {
  try {
    const raw = window.localStorage.getItem(DRAFT_KEY);
    return raw ? parseTimeline(raw) : null;
  } catch {
    return null;
  }
};

const newTimeline = (): VideoTimeline => ({
  fps: 30,
  resolution: { width: 1920, height: 1080 },
  scenes: [emptyScene(0)],
  subtitles: [],
});

const storage = (): Storage | null => {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
};

const draft = readDraft();
const startTimeline: VideoTimeline = draft ?? parseTimeline(JSON.stringify(sample));

const initial: EditorState = {
  timeline: startTimeline,
  selection: { kind: "none" },
  history: [],
  future: [],
};

export const App = () => {
  const [state, rawDispatch] = useReducer(reducer, initial);
  // Names shown for files named by id follow the project's files (renames, imports).
  useProjectFiles();
  const [frame, setFrame] = useState(0);
  const [tab, setTab] = useState<InspectorTab>("scene");
  const [path, setPath] = useState<string | null>(null);
  // Bumped whenever another document is loaded (new, open, project): the assistant's chat is per document.
  const [docKey, setDocKey] = useState(0);
  // Studio projects (desktop app). The app starts on the projects screen; the browser editor and
  // a recovered draft go straight to the editor, as before. `project` is the open project, or
  // null for a plain timeline file (`path`) outside any project.
  /** The project that is being opened: its files are read before the editor can show it. */
  const [opening, setOpening] = useState<string | null>(null);
  const [screen, setScreen] = useState<"home" | "editor">(inTauri() && !draft ? "home" : "editor");
  const [project, setProject] = useState<ProjectSummary | null>(null);
  // A video made from a storyboard has two pages in the editor: its shots (DramaPage.tsx) and the
  // video, once there are shots (`dramaReady`): only watched, or with its timeline (Fine-tune).
  const [page, setPage] = useState<EditorPage>("timeline");
  const [dramaReady, setDramaReady] = useState(false);
  const dramaFlush = useRef<(() => Promise<boolean>) | null>(null);
  const dramaGo = useRef<((page: EditorPage) => void) | null>(null);
  const onDramaPage = !!project?.drama && page === "drama";
  const watching = !!project?.drama && page === "video";
  // Where the watched video has its strip of shots and the card of the shot that plays (DramaPage.tsx).
  const [stripSlot, setStripSlot] = useState<HTMLElement | null>(null);
  const [cardSlot, setCardSlot] = useState<HTMLElement | null>(null);
  const [assetsKey, setAssetsKey] = useState(0);
  const [rendersKey, setRendersKey] = useState(0);
  // Bumped when the open project's file list changes, so previews resolve the new files.
  const [filesVersion, setFilesVersion] = useState(0);
  // Asked before a document with unsaved changes is replaced by another one.
  const [leave, setLeave] = useState<{ action: string; then: () => void } | null>(null);
  const [leaveSaving, setLeaveSaving] = useState(false);
  // Saving by itself (studio/history.ts): a project saves a moment after each change, and when the
  // editor is left; every save is a version in the History tab.
  const [autosave, setAutosave] = useState(() => autosaveEnabled(typeof window === "undefined" ? null : window.localStorage));
  const autosaveRef = useRef(autosave);
  autosaveRef.current = autosave;
  const [savingNow, setSavingNow] = useState(false);
  const savingRef = useRef(false);
  const [savedAt, setSavedAt] = useState<number | null>(null);
  const [historyKey, setHistoryKey] = useState(0);
  /** Set by a restore: the next save of the project is recorded as "restore". */
  const nextKindRef = useRef<SaveKind | null>(null);
  const projectRef = useRef(project);
  projectRef.current = project;
  const screenRef = useRef(screen);
  screenRef.current = screen;
  // The last saved (or opened) document. Unsaved changes = the current document differs from it.
  // A recovered draft starts as "different", so it reads as unsaved until the user saves it.
  const [saved, setSaved] = useState<string>(draft ? "" : serialize(startTimeline));
  const [error, setError] = useState<string | null>(null);
  const [saveNote, setSaveNote] = useState<string | null>(null);
  // What assigning a clip did to its scene (background.ts fitSceneClip); goes away by itself.
  const [clipNote, setClipNote] = useState<string | null>(null);
  useEffect(() => {
    if (!clipNote) return;
    const handle = window.setTimeout(() => setClipNote(null), 6000);
    return () => window.clearTimeout(handle);
  }, [clipNote]);
  const [render, setRender] = useState<RenderView>({ status: "idle" });
  const [renderOptions, setRenderOptions] = useState<RenderOptions>(() => loadOptions(storage(), null));
  const [renderDefaults, setRenderDefaults] = useState<RenderDefaults>(FALLBACK_DEFAULTS);
  const [check, setCheck] = useState<CheckView>({ status: "idle" });
  const [assetRoot, setAssetRoot] = useState<string | null>(null);
  const [beats, setBeats] = useState<DetectedBeats | null>(null);
  const [beatStatus, setBeatStatus] = useState<BeatStatus>({ busy: false, error: null });
  const playerRef = useRef<PlayerRef>(null);
  const { timeline } = state;
  const stateRef = useRef(state);
  stateRef.current = state;
  const dispatch = rawDispatch;
  // Music by mood: the library (loaded once) and the track the pick gets, asked again whenever
  // what the choice depends on changes.
  const [library, setLibrary] = useState<MusicLibrary | { error: string } | null>(null);
  const [picked, setPicked] = useState<{ key: string; result: PickedTrack | { error: string } } | null>(null);
  const currentPickKey = pickKey(timeline);
  useEffect(() => {
    if (!currentPickKey || library) return;
    void loadMusicLibrary().then(setLibrary);
  }, [currentPickKey, library]);
  useEffect(() => {
    if (!currentPickKey || picked?.key === currentPickKey) return;
    const key = currentPickKey;
    const handle = window.setTimeout(() => {
      void pickMusic(timeline).then((result) => setPicked({ key, result }));
    }, 150);
    return () => window.clearTimeout(handle);
  }, [currentPickKey, picked, timeline]);
  const pickedTrack = picked && picked.key === currentPickKey && !("error" in picked.result) ? picked.result : null;
  const pickError = picked && picked.key === currentPickKey && "error" in picked.result ? picked.result.error : null;
  // The preview plays what the render will play: a pick becomes the chosen file.
  const previewTimeline = useMemo(
    // `auto` grades follow the pick's mood, so they are settled before the pick becomes a file.
    () => (timeline.music?.pick ? { ...resolveAutoGrades(timeline), music: resolvedMusic(timeline.music, pickedTrack) } : timeline),
    [timeline, pickedTrack],
  );
  const onDetectBeats = () => {
    const source = previewTimeline.music?.source;
    if (!source) return;
    setBeatStatus({ busy: true, error: null });
    void detectBeats(source).then((r) => {
      if ("error" in r) setBeatStatus({ busy: false, error: r.error });
      else {
        setBeats(r);
        setBeatStatus({ busy: false, error: null });
      }
    });
  };
  const localProblems = useMemo(() => checkTimelineTagged(timeline), [timeline]);
  const fps = timeline.fps;
  // Memoized: App re-renders on every playback frame, and a long timeline is ~100 KB of JSON.
  const text = useMemo(() => serialize(timeline), [timeline]);
  const dirty = text !== saved;
  const dirtyRef = useRef(dirty);
  dirtyRef.current = dirty;

  useEffect(() => {
    try {
      if (dirty) window.localStorage.setItem(DRAFT_KEY, text);
      else window.localStorage.removeItem(DRAFT_KEY);
    } catch {
      /* storage unavailable: the document is still saved to disk when the user saves */
    }
  }, [text, dirty]);

  const docName = project ? project.name : baseName(path);
  useEffect(() => {
    setWindowTitle(screen === "home" ? "Vimmer Studio" : `${docName}${dirty ? " •" : ""} — Vimmer Studio`);
  }, [docName, dirty, screen]);

  // An unsaved project document is a draft like any other; remember whose it is.
  useEffect(() => {
    rememberDraftProject(dirty && project ? project.dir : null);
  }, [dirty, project]);
  // A draft recovered at launch that belonged to a project goes back into that project, unsaved.
  useEffect(() => {
    const dir = draft && inTauri() ? draftProject() : null;
    if (!dir) return;
    void (async () => {
      try {
        const opened = await tauriApi.openProject(dir);
        const assets = await tauriApi.listAssets(dir, opened.timelineJson).catch(() => []);
        setOpenProject(dir, assets, () => setAssetsKey((k) => k + 1));
        setProject(opened.project);
        setSaved(serialize(parseTimeline(opened.timelineJson)));
      } catch {
        /* the project is gone: the draft stays an untitled file */
      }
    })();
  }, []);

  useEffect(() => {
    let off: (() => void) | undefined;
    void guardClose(() => dirtyRef.current || dramaFlush.current !== null, "You have unsaved changes. Close anyway?", async () => (!dramaFlush.current || (await dramaFlush.current())) && (await autoSaveNow())).then((f) => (off = f));
    return () => off?.();
  }, []);

  // Machine render options (chunk length, job counts) are remembered per project
  // file in local storage. A file without remembered options (a new "Save as" target, a project
  // opened for the first time) keeps the current choices.
  const renderOptionsRef = useRef(renderOptions);
  renderOptionsRef.current = renderOptions;
  const optionsKey = project ? project.dir : path;
  useEffect(() => {
    const store = storage();
    if (hasOptions(store, optionsKey)) setRenderOptions(loadOptions(store, optionsKey));
    else saveOptions(store, optionsKey, renderOptionsRef.current);
  }, [optionsKey]);
  const changeRenderOptions = (o: RenderOptions) => {
    setRenderOptions(o);
    saveOptions(storage(), optionsKey, o);
  };
  useEffect(() => void loadRenderDefaults().then(setRenderDefaults), []);

  // The settings that change the video (engine, default voices, auto-subtitles, word timing,
  // recognition language) are in the timeline (design B.4). A file an older version rendered may
  // still have them only in local storage: while the timeline has no `settings`, those are
  // offered (shown in the panel and used for the render, the resolution, the check and Listen),
  // and written into the timeline on the first change in the panel. Opening never writes.
  const [legacyVersion, setLegacyVersion] = useState(0);
  const offeredSettings = useMemo(
    () => (timeline.settings ? null : loadLegacySettings(storage(), optionsKey)),
    // `legacyVersion` changes when the offer was taken (and removed from storage).
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [!!timeline.settings, optionsKey, legacyVersion],
  );
  const settings = settingsInUse(timeline, offeredSettings);
  // What the desktop shell and the dev server get: the timeline with the settings in use.
  const sentText = offeredSettings ? serialize(withSettingsInUse(timeline, offeredSettings)) : text;
  const changeSettings = (patch: SettingsPatch) => {
    const action = { type: "setSettings", settings: patchSettings(settings, patch) } as const;
    // Typing a language or a voice name is one undo step, like typing in any field.
    const typed = patch.whisperLanguage !== undefined ? "language" : patch.voice ? `voice:${patch.voice.lang}` : null;
    dispatch(typed ? { type: "coalesce", key: `settings:${typed}`, at: Date.now(), action } : action);
    if (offeredSettings) {
      dropLegacySettings(storage(), optionsKey);
      setLegacyVersion((n) => n + 1);
      setSaveNote("The render settings remembered on this machine (engine, subtitles) were written into the timeline; after saving, it renders the same on other computers.");
    }
  };

  // While the render panel is open, the check follows the timeline (and its settings).
  const renderEngine = engineInUse(settings, renderDefaults);
  const wantedCheck = render.status === "setup" ? checkKey(sentText) : null;
  const [checkRun, setCheckRun] = useState(0);
  useEffect(() => {
    if (!wantedCheck || !inTauri()) return;
    const key = wantedCheck;
    const handle = window.setTimeout(() => {
      setCheck({ status: "running", key });
      // A project's own files are found first, as in its render.
      (project ? checkProjectBeforeRender(project.dir, sentText) : checkBeforeRender(sentText)).then(
        (report) => setCheck((c) => (c.status === "running" && c.key === key ? { status: "done", key, report } : c)),
        (e) => setCheck((c) => (c.status === "running" && c.key === key ? { status: "failed", key, error: String(e) } : c)),
      );
    }, 250);
    return () => window.clearTimeout(handle);
    // `sentText` is `wantedCheck`.
  }, [wantedCheck, checkRun, project?.dir]);
  const currentCheck: CheckView =
    check.status !== "idle" && check.key === wantedCheck ? check : { status: "running", key: wantedCheck ?? "" };

  // The resolved timeline (resolve.ts): what the render will play, asked for ~150 ms after each
  // edit. Display time (the preview, the playhead `frame`, the ruler) is its time; editing still
  // addresses the saved timeline, mapped through `timeMap` (timeMap.ts).
  // `resolveRefresh` changes when new narration was synthesized into the cache (so the resolution
  // measures it instead of estimating) or the project's files changed.
  const [resolveRefresh, setResolveRefresh] = useState(0);
  // The engine is in the timeline's settings (or the machine's default): not sent as an override.
  const resolveRequest = {
    timelineJson: sentText,
    projectDir: project?.dir ?? null,
    tts: null,
    options: inTauri() ? toPanelArgs(renderOptions) : undefined,
  };
  const resolved = useResolved(timeline, resolveRequest, [resolveRefresh, assetsKey, filesVersion], docKey);
  const good = resolved.good;
  const timeMap = useMemo(
    () => buildTimeMap(timeline, good, resolved.current, (s) => (s.template ? templateInfo(s.template.name)?.default_ms : undefined)),
    [timeline, good, resolved.current],
  );
  const played = useMemo(() => playedTimeline(timeline, previewTimeline, good, timeMap), [timeline, previewTimeline, good, timeMap]);
  // While a clip's trim handle is dragged on the timeline (P2 batch B), the preview shows the frame
  // at the handle: that scene's clip is a one-frame still of it, and the playhead stands on the
  // scene's first frame (it goes back where it was when the gesture ends).
  const [trimPeek, setTrimPeek] = useState<{ index: number; clip: VideoClip } | null>(null);
  const preview = useMemo(
    () => (trimPeek && played.scenes[trimPeek.index] ? { ...played, scenes: played.scenes.map((s, i) => (i === trimPeek.index ? { ...s, video: trimPeek.clip } : s)) } : played),
    [played, trimPeek],
  );
  // Filmstrips, waveforms and file lengths for the timeline rows (timelineMedia.ts).
  const timelineMedia = useTimelineMedia(timeline, assetRoot, good?.json ?? null);
  const marks = useMemo(
    () => beatMarks(musicForBeats(timeline.music, pickedTrack), beats, timeMap.totalMs),
    [timeline, beats, pickedTrack, timeMap.totalMs],
  );
  // Derived subtitles (design B.5, step 11): a resolution of this very document brings its derived
  // cues (made, kept or dropped by the resolver) into the document, so the Subtitles tab and the
  // timeline show what renders and the saved file renders the same. Not an undo step
  // (derivedSubtitles.ts); the document becomes unsaved.
  useEffect(() => {
    if (resolved.current && good) dispatch({ type: "syncDerivedSubtitles", resolved: good.json.resolved.timeline });
  }, [resolved.current, good]);
  // "识别视频原声": recognize the speech derived subtitles wait for, then resolve again (the
  // recognition is cached, so the next `fast` resolution has the words).
  const [recognizing, setRecognizing] = useState<{ busy: boolean; error: string | null }>({ busy: false, error: null });
  const doRecognize = async () => {
    setRecognizing({ busy: true, error: null });
    const answer = await sendRecognize(resolveRequest);
    const error = "unavailable" in answer ? answer.unavailable : answer.ok ? null : answer.errors.join("; ");
    setRecognizing({ busy: false, error });
    setResolveRefresh((n) => n + 1);
  };
  const autoOn = (timeline.settings?.subtitles?.auto ?? "off") !== "off";
  // Speech that automatic subtitles wait for is recognized in the background once edits settle,
  // so the cues are there before a render (the button stays for doing it at once). Each set of
  // waiting speech is tried once; off with the background preference ("Auto-synthesize").
  const background = useBackgroundNarration();
  const waitingKey = recognizeKey(resolved.current && good ? good.json : null, autoOn);
  const rendering = render.status === "running"; // the render recognizes for itself
  const recognizeTried = useRef(new Set<string>());
  useEffect(() => {
    if (!waitingKey || recognizing.busy || rendering || background.enabled === false || recognizeTried.current.has(waitingKey)) return;
    const timer = window.setTimeout(() => {
      recognizeTried.current.add(waitingKey);
      void doRecognize();
    }, 2000);
    return () => window.clearTimeout(timer);
  }, [waitingKey, recognizing.busy, rendering, background.enabled]);
  const derived = {
    on: autoOn,
    pending: Boolean(good?.json.resolved.subtitles_pending),
    waiting: good ? speechWaiting(good.json) : { waiting: 0, clips: 0 },
    stale: !resolved.current,
    onRecognize: autoOn && hasHeardClips(timeline) ? () => void doRecognize() : undefined,
    recognizing,
    onRegenerate: (allow: boolean) => {
      dispatch({ type: "regenerateSubtitles", allow });
      setResolveRefresh((n) => n + 1);
    },
  };
  // The problems strip: the editor's instant checks and the resolution's, each thing once.
  const problems = useMemo(
    () => mergeProblems(localProblems, good ? good.json.problems : null, resolved.current),
    [localProblems, good, resolved.current],
  );
  const listed = problems.filter((p) => !isNote(p));
  const blocking = problems.filter(blocksRender);

  // 试听 Listen: narration clips heard so far (made by the render's code into its cache). The
  // preview needs nothing from them: the next resolution finds them in the cache (measured, not
  // estimated) and attaches them. 「试听全部」 then plays from the start.
  const [heard, setHeard] = useState<HeardClips>({});
  const [listenAll, setListenAll] = useState<{ busy: boolean; error: string | null; warnings: string[] }>({ busy: false, error: null, warnings: [] });
  const onHeard = useCallback((engine: TtsChoice, clips: ListenClip[]) => {
    setHeard((h) => rememberClips(h, engine, clips));
    setResolveRefresh((n) => n + 1);
  }, []);
  const narratable = timeline.scenes.some((s) => listenKey(s, renderEngine) !== null);
  const onPlayerFrame = useCallback((f: number) => setFrame(f), []);
  const [playFromStart, setPlayFromStart] = useState(false);
  useEffect(() => {
    if (!playFromStart || !(resolved.current || (resolved.pending === null && resolved.error))) return;
    setPlayFromStart(false);
    setFrame(0);
    // Once the Player has the new timeline: from the start, with sound.
    window.setTimeout(() => {
      playerRef.current?.seekTo(0);
      playerRef.current?.play();
    }, 50);
  }, [playFromStart, resolved.current, resolved.pending, resolved.error]);
  // While the video is watched only Space works: nothing there is edited.
  useEffect(() => {
    if (!watching || screen !== "editor") return;
    const onKey = (e: KeyboardEvent) => {
      if (e.code !== "Space" || e.defaultPrevented || (e.target instanceof HTMLElement && e.target.closest("button, input, textarea, select"))) return;
      e.preventDefault();
      playerRef.current?.toggle();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [watching, screen]);
  // The video is opened to be heard: its voices are made at once, then it plays from the start.
  // Paid voices, which only the timeline can give a scene, wait for the button.
  const [videoOpened, setVideoOpened] = useState(false);
  useEffect(() => {
    if (!videoOpened || listenAll.busy || !(resolved.current || (resolved.pending === null && resolved.error))) return;
    setVideoOpened(false);
    if (timeline.scenes.some((s) => looksLikeAzureVoice(s.narration?.voice))) return;
    if (narratable) void doListenAll();
    else setPlayFromStart(true);
  }, [videoOpened, listenAll.busy, resolved.current, resolved.pending, resolved.error]);
  const doListenAll = async () => {
    setListenAll({ busy: true, error: null, warnings: [] });
    const engine = renderEngine;
    const result = await listenNarration(sentText, []);
    if (!result.ok) {
      setListenAll({ busy: false, error: result.error, warnings: [] });
      return;
    }
    setHeard((h) => rememberClips(h, engine, result.clips));
    setListenAll({ busy: false, error: null, warnings: result.warnings });
    setResolveRefresh((n) => n + 1);
    setPlayFromStart(true);
  };

  useEffect(() => {
    if (!inTauri()) return;
    loadAssetRoot().then(setAssetRoot).catch(() => setAssetRoot(null));
  }, []);

  // Render progress and completion come from the desktop shell as events.
  useEffect(() => {
    if (!inTauri()) return;
    let unlisten: (() => void) | undefined;
    void listenRender(
      (p) => setRender((v) => applyProgress(v, p)),
      (f) => {
        if (f.ok && f.output) setRender({ status: "done", output: f.output });
        else if (f.cancelled) setRender({ status: "cancelled" });
        else setRender({ status: "failed", error: f.error ?? "Unknown error" });
        // A project render is in the project's history now: show it in the sidebar.
        const done = (f as ProjectRenderFinished).project;
        if (done && done.dir === projectRef.current?.dir) {
          setProject(done);
          setRendersKey((k) => k + 1);
        }
      },
    ).then((u) => (unlisten = u));
    return () => unlisten?.();
  }, []);

  // Keep the playhead inside the timeline when edits shorten it.
  useEffect(() => {
    const max = timeMap.totalFrames - 1;
    if (frame > max) playerRef.current?.seekTo(max);
  }, [timeMap.totalFrames, frame]);

  const selectedLayer =
    state.selection.kind === "layer" && tab === "scene"
      ? timeline.scenes[state.selection.sceneIndex]?.layers?.[state.selection.index] ?? null
      : null;

  const [naming, setNaming] = useState<{ resolve: (name: string | null) => void } | null>(null);
  const discardOk = async () => !dirtyRef.current || (await autoSaveNow()) || (await confirmDiscard("Discard unsaved changes?"));

  /** The editor now holds a plain file (or nothing saved yet), not a project. */
  const leaveProject = () => {
    clearOpenProject();
    setProject(null);
  };

  // In the desktop app a video is a project (a folder with its timeline, media and renders):
  // New and Open go to the projects screen. A lone timeline file is only imported there, or
  // exported from a project. The browser build has no projects and keeps plain files.
  const [homeNew, setHomeNew] = useState(0);
  // "Save to my library…": the scene (id) whose review is open, and the timeline it was asked with.
  const [saveSceneFor, setSaveSceneFor] = useState<{ id: string; json: string; startMs: number | null; saved: boolean } | null>(null);
  // "Save as template…": the project (folder) whose review is open, once it is the one open here.
  const [saveTemplateFor, setSaveTemplateFor] = useState<string | null>(null);
  const saveAsTemplate = async () => {
    if (!project) return;
    // The template is made from the project on disk: what is on screen is saved first.
    if (dirtyRef.current && !(await autoSaveNow())) {
      setError("Save the project first: the template is made from what is saved.");
      return;
    }
    setSaveTemplateFor(project.dir);
  };
  const doNew = async () => {
    if (inTauri()) {
      setHomeNew((n) => n + 1);
      setScreen("home");
      return;
    }
    if (!(await discardOk())) return;
    const t = newTimeline();
    dispatch({ type: "load", timeline: t });
    setDocKey((k) => k + 1);
    leaveProject();
    setPath(null);
    setSaved(serialize(t));
    setError(null);
  };

  /** Opens a project folder (desktop app) or a plain timeline file (browser). Resolves to whether one was opened. */
  const doOpen = async (): Promise<boolean> => {
    if (inTauri()) {
      // Any folder with a timeline.json, also one outside the projects root (such as one
      // `vimmer template batch` wrote): it opens where it is. One that is not a project says so.
      try {
        const folder = await tauriApi.pickProjectFolder();
        if (!folder) return false;
        await openProject(await tauriApi.openProjectFolder(folder));
        return true;
      } catch (e) {
        setError(`Could not open the folder: ${errorText(e)}`);
        return false;
      }
    }
    if (!(await discardOk())) return false;
    try {
      const picked = await pickToOpen();
      if (!picked) return false;
      const t = parseTimeline(picked.text);
      dispatch({ type: "load", timeline: t });
      setDocKey((k) => k + 1);
      leaveProject();
      setPath(picked.path);
      setSaved(serialize(t));
      setError(null);
      return true;
    } catch (e) {
      setError(`Could not open the file: ${(e as Error).message}`);
      return false;
    }
  };

  /** Saves the document. Resolves to whether it is saved now. `kind`: why a project is saved (its history keeps the version). */
  const doSave = async (saveAs: boolean, kind: SaveKind = "manual"): Promise<boolean> => {
    try {
      if (project && !saveAs) {
        if (savingRef.current) return false;
        savingRef.current = true;
        setSavingNow(true);
        // A restored version is recorded as such by the save that follows it, whatever starts it.
        const why = nextKindRef.current ?? kind;
        nextKindRef.current = null;
        try {
        // Files of the project are saved by id (`asset:<id>`, mediaRefs.ts): references by path
        // that name one become ids first, here, so the document shown is the one written. The
        // shell does the same for anything this missed (its answer is the text it wrote).
        const named = toIds(state.timeline, idOfPath);
        const sent = named.changed ? serialize(named.timeline) : text;
        const { timelineJson: written, converted, ...summary } = await tauriApi.saveProject(project.dir, sent, why);
        setProject(summary);
        const final = written ?? sent;
        // Only when the document is still the one sent: edits made while it was saving stay (and
        // are saved next), instead of being replaced by the text written.
        if (final !== text && serialize(stateRef.current.timeline) === text) dispatch({ type: "replaceRefs", timeline: parseTimeline(final) });
        setSaved(final);
        setError(null);
        if (named.changed + (converted ?? 0) > 0) {
          setSaveNote("Saved. The project's files are now referenced by id, so renaming or replacing a file keeps the timeline working.");
        }
        setSavedAt(Date.now());
        setHistoryKey((k) => k + 1);
        return true;
        } finally {
          savingRef.current = false;
          setSavingNow(false);
        }
      }
      // In a project, "Save as" writes a copy of the timeline elsewhere, with the project files it
      // names (recordings, voice-over, pictures) in a "-files" folder next to it, so the copy can
      // be imported again with them. The project stays open.
      if (project && inTauri()) {
        const target = await pickSavePath(`${project.name}.json`);
        if (!target) return false;
        const said = exportSummary(await tauriApi.exportTimeline(project.dir, target, text));
        setError(said.problem ? said.text : null);
        setSaveNote(said.problem ? null : said.text);
        return true;
      }
      // Not a project yet (a draft, or a timeline file opened by an older version): Save makes it
      // one. A file on disk is written first and imported with the files it names; a draft asks
      // for a name. "Export" (saveAs) still writes a lone JSON.
      if (!project && !saveAs && inTauri()) {
        if (path) {
          await saveTimeline(text, { path }, { saveAs: false });
          const got = await tauriApi.importTimeline(path);
          await showProject(await tauriApi.openProject(got.project.dir));
          if (got.missing.length) setError(`Not found, so not copied into the project: ${got.missing.join(", ")}`);
          else setSaveNote(`Saved as the project “${got.project.name}”. The files it uses were copied into it.`);
          return true;
        }
        const name = await new Promise<string | null>((resolve) => setNaming({ resolve }));
        setNaming(null);
        if (name === null) return false;
        const { width, height } = state.timeline.resolution;
        const made = await tauriApi.createProject(name, null, height > width ? "portrait" : "landscape");
        await tauriApi.saveProject(made.dir, text);
        await showProject(await tauriApi.openProject(made.dir));
        setSaveNote(`Saved as the project “${made.name}”.`);
        return true;
      }
      const result = await saveTimeline(text, { path: project ? null : path }, { saveAs });
      if (!result) return false;
      if (project) return true;
      if (result.path) setPath(result.path);
      setSaved(text);
      setError(null);
      return true;
    } catch (e) {
      setError(`Could not save: ${errorText(e)}`);
      return false;
    }
  };

  const doSaveRef = useRef(doSave);
  doSaveRef.current = doSave;
  /** Saves the open project now if it saves by itself and has changes. Resolves to whether it is saved now. */
  const autoSaveNow = async (): Promise<boolean> => {
    if (!projectRef.current || !dirtyRef.current) return !dirtyRef.current;
    if (!autosaveRef.current) return false;
    return doSaveRef.current(false, "auto");
  };
  // A moment after the last change (at once after a restore), the project saves by itself.
  useEffect(() => {
    if (!shouldAutosave({ inProject: !!project, dirty, enabled: autosave, saving: savingNow })) return;
    const handle = window.setTimeout(() => void doSaveRef.current(false, "auto"), nextKindRef.current ? 0 : AUTOSAVE_IDLE_MS);
    return () => window.clearTimeout(handle);
  }, [text, saved, project?.dir, autosave, savingNow, dirty]);
  // ...and when the window loses focus or is hidden.
  useEffect(() => {
    const flush = () => void autoSaveNow();
    const onVisibility = () => document.visibilityState === "hidden" && flush();
    window.addEventListener("blur", flush);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      window.removeEventListener("blur", flush);
      document.removeEventListener("visibilitychange", onVisibility);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const changeAutosave = (on: boolean) => {
    setAutosave(on);
    setAutosaveEnabled(typeof window === "undefined" ? null : window.localStorage, on);
  };
  /** Brings a saved version back: the current state is saved first (so it is a version too), and the restore is one undo step. */
  const restoreVersion = async (v: VersionInfo) => {
    const p = projectRef.current;
    if (!p) return;
    if (dirtyRef.current && !(await doSaveRef.current(false, "auto"))) throw new Error("Could not save the current state first, so nothing was restored.");
    const restored = parseTimeline(await tauriApi.readVersion(p.dir, v.id));
    nextKindRef.current = "restore";
    dispatch({ type: "commitTimeline", timeline: restored, selection: { kind: "none" } });
    setEditNote({ text: forPlatform(`Restored the version of ${clockLabel(v.savedMs)}. Undo (⌘Z) goes back.`), warn: false });
  };

  /** Shows a project in the editor. Throws when its timeline cannot be read. `again`: the open one,
   *  whose files were changed by its drama; what is in front stays there. */
  const showProject = async (opened: OpenedProject, again = false) => {
    const t = parseTimeline(opened.timelineJson);
    const dir = opened.project.dir;
    // Known before the timeline loads, so the preview finds the project's files at once.
    if (!again) setOpening(opened.project.name);
    const assets = await tauriApi.listAssets(dir, opened.timelineJson).catch(() => [] as AssetInfo[]);
    setOpening(null);
    setOpenProject(dir, assets, () => setAssetsKey((k) => k + 1));
    dispatch({ type: "load", timeline: t });
    setDocKey((k) => k + 1);
    setProject(opened.project);
    setPath(null);
    setSaved(serialize(t));
    setError(null);
    setRender((r) => (r.status === "running" ? r : { status: "idle" }));
    if (again) return;
    setPage(opened.project.drama ? "drama" : "timeline");
    setScreen("editor");
  };

  /** From Home: opens the project, asking first when the editor holds unsaved changes. */
  const openProject = async (opened: OpenedProject) => {
    if (opened.project.dir === project?.dir) {
      setScreen("editor");
      return;
    }
    if (dramaFlush.current && !(await dramaFlush.current())) {
      // What was changed by hand could not be saved: its page says why.
      setPage("drama");
      setScreen("editor");
      return;
    }
    if (!dirtyRef.current) return showProject(opened);
    // A project that saves by itself is saved now, without asking.
    if (await autoSaveNow()) return showProject(opened);
    setLeave({ action: `Open “${opened.project.name}”`, then: () => void showProject(opened).catch((e) => setError(errorText(e))) });
  };

  /** Saves the timeline before the drama's helpers read or write it. */
  const saveBeforeDrama = async () => {
    if (dirtyRef.current && !(await doSaveRef.current(false, "auto"))) throw new Error("The timeline could not be saved first, so nothing was started.");
  };
  /** The written script gives the project its name; its folder follows (a taken name gets a number). */
  const onDramaWritten = async (title: string) => {
    let dir = projectRef.current?.dir;
    if (!dir) return;
    for (let n = 1; n < 10; n++) {
      try {
        dir = (await tauriApi.renameProject(dir, n > 1 ? `${title} ${n}` : title)).dir;
        break;
      } catch {
        // Taken: the next number.
      }
    }
    adviseLater(dir);
    await showProject(await tauriApi.openProject(dir), true);
  };
  /** New shots are in the timeline file: the editor shows it. */
  const onDramaBuilt = async () => {
    const dir = projectRef.current?.dir;
    if (!dir) return;
    const before = serialize(stateRef.current.timeline);
    await saveBeforeDrama();
    let opened = await tauriApi.openProject(dir);
    // The editor saved over it meanwhile: the shots go into what it saved.
    if (serialize(parseTimeline(opened.timelineJson)) === before) {
      await dramaApi.build(dir);
      opened = await tauriApi.openProject(dir);
    }
    if (projectRef.current?.dir === dir) await showProject(opened, true);
  };
  const showDramaPage = async (to: EditorPage, build: boolean) => {
    playerRef.current?.pause();
    const dir = projectRef.current?.dir;
    if (build && dir) {
      await saveBeforeDrama();
      const { keptEdits } = await dramaApi.build(dir);
      await showProject(await tauriApi.openProject(dir), true);
      if (keptEdits) setEditNote({ text: "The changes are in. What you edited on the timeline is kept.", warn: false });
    }
    // Back from Fine-tune it stays where it is.
    if (to === "video" && (build || page !== "timeline")) setVideoOpened(true);
    setPage(to);
  };

  /** An AI app made or changed this project and wants the user to see it. */
  const showForAi = useRef<(o: AiOpen) => Promise<void>>(null!);
  showForAi.current = async ({ dir, page: to }) => {
    if (projectRef.current?.dir === dir) setScreen("editor");
    else await openProject(await tauriApi.openProject(dir));
    // Once the project is there; not when the user is asked about the one before it.
    window.setTimeout(() => {
      if (projectRef.current?.dir === dir) void showDramaPage(to === "video" ? "video" : "drama", to === "video").catch((e) => setError(errorText(e)));
    }, 50);
  };
  useEffect(() => {
    if (!inTauri()) return;
    let off: (() => void) | undefined, closed = false;
    void onAiOpen((o) => void showForAi.current(o).catch((e) => setError(errorText(e)))).then((u) => (closed ? u() : (off = u)));
    return () => ((closed = true), off?.());
  }, []);

  const onProjectAssets = (dir: string, assets: AssetInfo[]) => {
    setProjectFiles(dir, assets);
    setFilesVersion((v) => v + 1);
  };

  /** Names the project's files by id in the document (before a rename or replace). */
  const nameFilesByIds = (): number => {
    const named = toIds(stateRef.current.timeline, idOfPath);
    if (named.changed) dispatch({ type: "replaceRefs", timeline: named.timeline });
    return named.changed;
  };

  /** A file renamed or replaced under its id: the preview and the time follow it. */
  const onAssetChanged = (change: ChangedAsset, how: "rename" | "replace", dir: string) => {
    if (how === "replace") {
      for (const p of new Set([change.path, change.oldPath])) {
        mediaStore().forget(`${dir}/${p}`);
        if (assetRoot) forgetAudio(assetFileUrl(p, assetRoot));
      }
      setAudioVersion((v) => v + 1);
    }
    // Measured again: a replaced clip may fit its scene differently (duration_mode "clip").
    setFilesVersion((v) => v + 1);
  };

  /** The scene "use this asset" applies to: the selected one, else the one under the playhead. */
  const currentSceneIndex = (): number => {
    const sel = state.selection;
    if (sel.kind === "scene") return sel.index;
    if (sel.kind === "keyframe" || sel.kind === "layer") return sel.sceneIndex;
    return sceneIndexAt(timeMap, frame);
  };

  /** A clip file's length in ms and whether it has sound: from the project's asset list, else the length read from the file. */
  const clipFactsOf = async (path: string): Promise<{ ms: number | null; hasAudio: boolean | null }> => {
    const dir = projectRef.current?.dir;
    let hasAudio: boolean | null = null;
    if (dir) {
      const assets = await tauriApi.listAssets(dir, serialize(stateRef.current.timeline)).catch(() => [] as AssetInfo[]);
      const found = assets.find((a) => a.path === refPath(path));
      hasAudio = found?.hasAudio ?? null;
      if (found?.durationMs) return { ms: found.durationMs, hasAudio };
    }
    return { ms: await measureVideoMs(resolveAsset(path, assetRoot ? assetUrlFor(assetRoot) : null)), hasAudio };
  };

  /**
   * Makes the file `path` the background clip of scene `index` (the image goes; the old clip's trims
   * go) and fits the scene to the clip's length (background.ts fitSceneClip), as one undo step.
   * `fileMs`: the file's length when known; otherwise it is looked up first.
   */
  const assignSceneClip = async (index: number, path: string, fileMs?: number | null, sound?: boolean | null) => {
    const known = fileMs != null && sound != null ? { ms: fileMs, hasAudio: sound } : await clipFactsOf(path);
    const ms = fileMs ?? known.ms;
    const hasAudio = sound ?? known.hasAudio;
    const t = stateRef.current.timeline;
    const scene = t.scenes[index];
    if (!scene) return;
    const fit = withClipSound(scene, fitSceneClip(t, index, sceneClip(scene.video, path), ms, MAX_DURATION_MS), hasAudio);
    dispatch({ type: "patchScene", index, patch: fit.patch });
    setClipNote(fit.note);
  };

  /** Puts a project file into the current scene: as its image, clip or audio, or as an icon layer. */
  const applyAsset = (asset: AssetDrag) => {
    const index = currentSceneIndex();
    const scene = timeline.scenes[index];
    if (!scene) return;
    // The reducer keeps one background: an image removes the clip, a clip clears the image.
    // A project file is named by id (it survives a rename); anything else by path.
    const ref = assetRefOf(asset);
    if (asset.kind === "image") dispatch({ type: "patchScene", index, patch: { image: ref } });
    else if (asset.kind === "video") void assignSceneClip(index, ref, asset.durationMs ?? null, asset.hasAudio ?? null);
    else if (asset.kind === "audio") dispatch({ type: "patchScene", index, patch: { audio: { offset_ms: scene.audio?.offset_ms ?? 0, source: ref } } });
    else if (asset.kind === "icon") {
      dispatch({ type: "addLayer", sceneIndex: index, kind: "icon" });
      dispatch({ type: "patchLayer", sceneIndex: index, index: scene.layers?.length ?? 0, patch: { src: ref } });
    } else return;
    if (asset.kind !== "icon") select({ kind: "scene", index });
  };

  // Arrow keys nudge the subtitle box while a subtitle is selected: 1 px, 10 px with Shift.
  // Presses in a row are one undo step (like typing in a field).
  const nudgeSubtitles = (dx: number, dy: number): boolean => {
    if (state.selection.kind !== "subtitle") return false;
    const box = nudgeBox(boxOf(timeline.subtitle_box, timeline.resolution), dx, dy, timeline.resolution);
    dispatch({ type: "coalesce", key: "nudge-subtitles", at: performance.now(), action: { type: "setSubtitleBox", box } });
    return true;
  };

  // Shortcuts (shortcuts.ts routes a key to a command; `runCommand`, defined below, runs it) call
  // the latest handlers through a ref, so the listeners never see stale state.
  const actions = useRef<{ run: (c: Command) => void; covered: boolean; copyText: () => string | null; cutSelected: () => void; pasteText: (t: string | null) => void }>(null!);

  useEffect(() => {
    const isTyping = (el: EventTarget | null): boolean =>
      el instanceof HTMLElement && (el.matches("input, textarea, select, [contenteditable]") || el.isContentEditable);
    const onKey = (e: KeyboardEvent) => {
      const cmd = routeKey(
        { key: e.key, code: e.code, meta: e.metaKey, ctrl: e.ctrlKey, shift: e.shiftKey, alt: e.altKey },
        {
          typing: isTyping(e.target),
          covered: screenRef.current !== "editor" || actions.current.covered,
          selection: stateRef.current.selection.kind,
          handled: e.defaultPrevented,
        },
      );
      if (!cmd) return;
      // Copy, cut and paste keep the key's own action: the browser then sends the copy / paste
      // event, which carries the system clipboard (see below; a fallback runs when it does not come).
      if (!keepsDefault(cmd)) e.preventDefault();
      actions.current.run(cmd);
    };
    // The clipboard events of ⌘C / ⌘X / ⌘V (and Edit menu items) outside text fields: scenes as JSON
    // text (sceneOps.ts). Text selected on the page is copied as text, as usual.
    const onCopy = (e: ClipboardEvent) => {
      if (screenRef.current !== "editor" || actions.current.covered || isTyping(document.activeElement)) return;
      if (window.getSelection()?.toString()) return;
      const text = actions.current.copyText();
      if (text === null) return;
      e.clipboardData?.setData("text/plain", text);
      e.preventDefault();
      clipEvent.current = e.type;
      if (e.type === "cut") actions.current.cutSelected();
    };
    const onPaste = (e: ClipboardEvent) => {
      if (screenRef.current !== "editor" || actions.current.covered || isTyping(document.activeElement)) return;
      e.preventDefault();
      clipEvent.current = "paste";
      actions.current.pasteText(e.clipboardData?.getData("text/plain") ?? null);
    };
    window.addEventListener("keydown", onKey);
    document.addEventListener("copy", onCopy);
    document.addEventListener("cut", onCopy);
    document.addEventListener("paste", onPaste);
    return () => {
      window.removeEventListener("keydown", onKey);
      document.removeEventListener("copy", onCopy);
      document.removeEventListener("cut", onCopy);
      document.removeEventListener("paste", onPaste);
    };
  }, []);
  // Which clipboard event the last ⌘C / ⌘X / ⌘V brought (null: none yet; the fallback then runs).
  const clipEvent = useRef<string | null>(null);

  // Edits made while typing in an Inspector field (or dragging one of its sliders) merge into one
  // undo step per field, until it loses focus or a second passes without input (history.ts).
  // A native capture listener sees the input event before React's onChange runs the edit.
  const fieldsRef = useRef<HTMLDivElement>(null);
  const typingIn = useRef<HTMLElement | null>(null);
  const fieldIds = useRef({ next: 1, ids: new WeakMap<Element, number>() });
  useEffect(() => {
    const root = fieldsRef.current;
    if (!root) return;
    const onInput = (e: Event) => {
      const el = e.target as HTMLElement;
      if (!mergesInput(el.tagName, el.getAttribute("type"), el.isContentEditable)) return;
      typingIn.current = el;
      queueMicrotask(() => {
        if (typingIn.current === el) typingIn.current = null;
      });
    };
    const onBlur = () => dispatch({ type: "endMerge" });
    root.addEventListener("input", onInput, true);
    root.addEventListener("focusout", onBlur, true);
    return () => {
      root.removeEventListener("input", onInput, true);
      root.removeEventListener("focusout", onBlur, true);
    };
  }, []);
  const fieldDispatch = (action: Action) => {
    const el = typingIn.current;
    if (!el || action.type === "select" || action.type === "undo" || action.type === "redo" || action.type === "load") {
      dispatch(action);
      return;
    }
    const ids = fieldIds.current;
    const id = ids.ids.get(el) ?? ids.next++;
    ids.ids.set(el, id);
    dispatch({ type: "coalesce", key: mergeKey(id, action), at: performance.now(), action });
  };

  const select = (selection: Selection) => {
    dispatch({ type: "select", selection });
    // In the assistant tab, picking a scene only sets the assistant's context.
    if (tab === "assistant") return;
    if (selection.kind === "subtitle") setTab("subtitles");
    if (selection.kind === "scene" || selection.kind === "keyframe" || selection.kind === "layer") setTab("scene");
    if (selection.kind === "music") setTab("music");
    if (selection.kind === "voiceover") setTab("voice");
  };

  /** The video as it plays, for the strip and the card around it. */
  const watched = (): Watching => {
    const at = sceneIndexAt(timeMap, frame);
    const span = timeMap.spans[at];
    return {
      scenes: timeline.scenes.map((s, i) => ({ id: s.id, ms: timeMap.spans[i] ? timeMap.spans[i].endMs - timeMap.spans[i].startMs : s.duration_ms })),
      at,
      part: span ? Math.min(1, Math.max(0, (frameToMs(frame, fps) - span.startMs) / Math.max(1, span.endMs - span.startMs))) : 0,
      onScene: (i) => timeMap.spans[i] && seek(timeMap.spans[i].startFrame),
      strip: stripSlot,
      card: cardSlot,
    };
  };

  const seek = (f: number) => {
    const clamped = Math.max(0, Math.min(f, timeMap.totalFrames - 1));
    playerRef.current?.seekTo(clamped);
    setFrame(clamped);
  };

  const doRender = async () => {
    if (!renderSupported()) {
      setError("Exporting needs the desktop app.");
      return;
    }
    if (blocking.length > 0) {
      setError(`Fix ${blocking.length} issue${blocking.length > 1 ? "s" : ""} before exporting.`);
      return;
    }
    setError(null);
    setRender({ status: "setup" });
  };

  // From the render panel, after the options and the check.
  const doStartRender = async () => {
    // A project renders into its own renders/ folder; a plain file asks where to save.
    const output = project ? null : await pickRenderOutput(`${baseName(path).replace(/\.json$/i, "") || "video"}.mp4`);
    if (!project && !output) return;
    // Paid (Azure) narration not made yet: the user agrees to its cost first.
    const gate = await paidGate(sentText, null);
    if (gate.error) {
      setError(gate.error);
      return;
    }
    if (gate.cancelled) return;
    setRender({ status: "running", stage: "Starting" });
    try {
      if (project) await startProjectRender(project.dir, sentText, renderOptions, gate.allow);
      else await startRender(sentText, output!, renderOptions, gate.allow);
    } catch (e) {
      setRender({ status: "failed", error: String(e) });
    }
  };

  const onFinding = (f: CheckFinding) => {
    const selection = findingSelection(f, timeline);
    if (selection) select(selection);
    if (f.time_ms !== undefined) seek(Math.round((f.time_ms / 1000) * fps));
  };

  // The voice-over track: file lengths (measured from the files) and the 旁白 tab's commands.
  const audioAssetUrl = useMemo(() => (assetRoot ? assetUrlFor(assetRoot) : null), [assetRoot]);
  const [audioVersion, setAudioVersion] = useState(0);
  const [prompter, setPrompter] = useState(false);
  // 口播剪辑 (P3-4): the transcript editor, opened from the timeline's button or by the asset
  // panel through talkOpen.ts. Applying is one undo step (commitTimeline).
  const [talk, setTalk] = useState<TalkRequest | null>(talkRequest);
  useEffect(() => subscribeTalk(setTalk), []);
  const onTalkApplied = (r: TalkApplied) => {
    dispatch({ type: "commitTimeline", timeline: r.timeline, selection: sceneSelection(Array.from({ length: r.count }, (_, k) => r.first + k), r.first) });
    say([...r.warnings, ...r.notes], r.warnings.length > 0);
  };
  // 按素材出片 (P3-3): opened by the asset panel or the Home screen through cutOpen.ts; shown
  // when its project is the open one. Applying is one undo step (commitTimeline).
  const [cut, setCut] = useState<CutRequest | null>(cutRequest);
  useEffect(() => subscribeCut(setCut), []);
  const audioLengths = useAudioLengths(timeline, audioAssetUrl, audioVersion);
  const addVoiceoverClip = (source: string, atMs: number): string | null => {
    const made = vo.addClip(timeline, source, atMs, audioLengths);
    if ("error" in made) return made.error;
    dispatch({ type: "commitTimeline", timeline: made.timeline, selection: { kind: "voiceover", index: made.index } });
    setTab("voice");
    return null;
  };
  const voice: VoicePanelProps = {
    lengths: audioLengths,
    onRecordAll: () => setPrompter(true),
    alignControls: (
      <AlignScenes
        timeline={timeline}
        dispatch={dispatch}
        clipId={state.selection.kind === "voiceover" ? (timeline.voiceover?.[state.selection.index]?.id ?? null) : null}
      />
    ),
    sceneRecorder: (index) => {
      const scene = timeline.scenes[index];
      // Keyed by scene: switching scenes unmounts it, which releases the microphone.
      return scene ? <SceneRecorder key={`${index}:${scene.id}`} scene={scene} index={index} dispatch={dispatch} /> : null;
    },
    onAddClip: (source) => addVoiceoverClip(source, frameToMs(frame, fps)),
    onMoveSceneAudio: (index) => {
      const moved = vo.moveSceneAudioToTrack(timeline, index, audioLengths);
      if ("error" in moved) return moved.error;
      dispatch({ type: "commitTimeline", timeline: moved.timeline, selection: { kind: "voiceover", index: moved.index } });
      setTab("voice");
      return null;
    },
  };

  const addSubtitleAtPlayhead = () => {
    // The playhead is in display time; the cue is saved where the render will show it there.
    dispatch({ type: "addSubtitle", startMs: displayToCue(timeMap, frameToMs(frame, fps)) });
    setTab("subtitles");
  };

  // ---- Scene editing (P2 batch A, sceneOps.ts). Every operation is one undo step; what it did
  // beyond the obvious (a transition dropped, a rule changed, a refusal) shows in a short note.
  const [editNote, setEditNote] = useState<{ text: string; warn: boolean } | null>(null);
  useEffect(() => {
    if (!editNote) return;
    const handle = window.setTimeout(() => setEditNote(null), 8000);
    return () => window.clearTimeout(handle);
  }, [editNote]);
  const say = (notes: string[], warn = false) => setEditNote(notes.length ? { text: notes.join("; "), warn } : null);
  const applyOp = (r: OpResult | null, done?: string): boolean => {
    if (!r) return false;
    if (!r.ok) {
      say([r.reason], true);
      return false;
    }
    dispatch({ type: "commitTimeline", timeline: r.timeline, selection: r.selection });
    if (r.selection.kind === "scene" && tab !== "assistant") setTab("scene");
    say(done ? [done, ...r.notes] : r.notes);
    return true;
  };
  const pickedScenes = selectedScenes(state.selection);
  const focusId = state.selection.kind === "scene" ? timeline.scenes[state.selection.index]?.id : undefined;
  const playheadScene = () => sceneIndexAt(timeMap, frame);
  const onSceneClick = (i: number, mods: { shift: boolean; toggle: boolean }) => select(clickScene(state.selection, i, mods));
  const doAddScene = () => applyOp(insertScene(timeline, insertAfter(state.selection, timeline.scenes.length, playheadScene())));
  // "+ Scene" opens the scene library: a blank scene, this project's scene masters, the ready-made
  // scenes (a project only: the shell fills them) and the built-in scenes. `sceneLibraryAt`: the
  // scene the new one goes after.
  const [sceneLibraryAt, setSceneLibraryAt] = useState<number | null>(null);
  const onAddScene = () => {
    if ((inTauri() && project) || CATALOG.length || timeline.components?.scenes?.length) setSceneLibraryAt(insertAfter(state.selection, timeline.scenes.length, playheadScene()));
    else doAddScene();
  };
  const insertFromLibrary = (filled: FilledScene, name: string, after: number) => {
    let done: boolean;
    if (filled.master) {
      // As a master: the master joins the video's components, the scene is its first instance.
      const r = insertMaster(stateRef.current.timeline, filled.master as unknown as SceneMaster, filled.scene as unknown as Scene, after);
      if (r) dispatch({ type: "componentOp", timeline: r.timeline, selection: { kind: "scene", index: r.index } });
      done = !!r;
    } else done = applyOp(insertLibraryScene(stateRef.current.timeline, filled.scene as unknown as Scene, after), `Added “${name}”`);
    const dir = projectRef.current?.dir;
    // Its sample pictures were copied into the project: the preview and the asset panel follow.
    if (done && dir && filled.copied.length) {
      void tauriApi
        .listAssets(dir, serialize(stateRef.current.timeline))
        .then((assets) => {
          onProjectAssets(dir, assets);
          setAssetsKey((k) => k + 1);
        })
        .catch(() => undefined);
    }
  };
  // The library's other cards: a new instance of one of this project's scene masters (filled in
  // the Scene tab), and the built-in template scenes (their form is in the Scene tab too).
  const libraryExtras = (after: number): LibraryExtra[] => [
    ...(timeline.components?.scenes ?? []).map((m) => ({
      id: `master:${m.id}`,
      name: m.name,
      category: PROJECT_CATEGORY,
      line: `${timeline.scenes.filter((s) => s.master === m.id).length} in this video${typeof (m.scene as { master?: unknown }).master === "string" ? ` · based on “${masterOf(timeline, String((m.scene as { master?: unknown }).master))?.name ?? ""}”` : ""}`,
      description: "A scene master of this project: the new scene has its layout, and you fill in its content in the Scene tab. Changing the layout changes every scene made from it.",
      fills: (masterOf(timeline, m.id)?.slots ?? m.slots).map((x) => x.label || x.id).join(", ") || "nothing",
      use: () => {
        const r = newInstance(stateRef.current.timeline, m.id, after);
        if (r) dispatch({ type: "componentOp", timeline: r.timeline, selection: { kind: "scene", index: r.index } });
      },
    })),
    ...CATALOG.map((t) => ({
      id: `builtin:${t.name}`,
      name: t.label,
      category: BUILTIN_CATEGORY,
      line: t.description,
      description: `${t.description} Its colors and fonts follow the Style tab.`,
      fills: t.params.map((p) => p.label).join(", ") || "nothing",
      use: () => dispatch({ type: "insertTemplate", name: t.name, after }),
    })),
  ];
  const doDeleteScenes = () => applyOp(deleteScenes(timeline, pickedScenes));
  const doDuplicateScenes = () => applyOp(duplicateScenes(timeline, pickedScenes));
  const doNudgeScenes = (delta: -1 | 1) => applyOp(nudgeScenes(timeline, pickedScenes, delta, focusId));
  const doReorder = (indices: number[], gap: number) => applyOp(moveScenesTo(timeline, indices, gap, focusId));

  // ---- Clips on the timeline (P2 batch B, clipTrim.ts) ----
  // The preview follows a trim handle: the still at the handle, on the scene's first frame.
  const peekFrom = useRef<number | null>(null);
  const onTrimPeek = (p: { index: number; clip: VideoClip } | null) => {
    if (p && peekFrom.current === null) {
      peekFrom.current = frame;
      playerRef.current?.pause();
      const sp = timeMap.spans[p.index];
      if (sp) seek(sp.startFrame);
    }
    if (!p && peekFrom.current !== null) {
      seek(peekFrom.current);
      peekFrom.current = null;
    }
    setTrimPeek(p);
  };
  /**
   * The file `src` spread over the consecutive scenes `indices` as one long take (also "重新铺开":
   * the same file again, from where the first scene starts it, at the scenes' current lengths).
   * One undo step; the note says how far the file went.
   */
  const doSpread = async (indices: number[], src: string, facts?: { ms?: number | null; hasAudio?: boolean | null }) => {
    if (!consecutive(indices)) return say(["Spreading a clip needs at least two adjacent scenes selected"], true);
    let fileMs = facts?.ms ?? timelineMedia.fileMs(src);
    let hasAudio = facts?.hasAudio ?? timelineMedia.hasAudio(src);
    if (fileMs == null || hasAudio == null) {
      const known = await clipFactsOf(src);
      fileMs ??= known.ms;
      hasAudio ??= known.hasAudio;
    }
    const t = stateRef.current.timeline;
    // The clip being spread, when a selected scene has it (the shown one first): its settings go to scenes without a clip.
    const shownIndex = state.selection.kind === "scene" ? state.selection.index : -1;
    const template = [shownIndex, ...indices].map((i) => t.scenes[i]?.video).find((v) => v?.src === src) ?? null;
    const r = spreadClip({ timeline: t, indices, src, frames: (i) => timeMap.spans[i]?.frames ?? msToFrames(t.scenes[i]?.duration_ms ?? 0, fps), fileMs, hasAudio, template });
    if ("error" in r) return say([r.error], true);
    dispatch({ type: "commitTimeline", timeline: r.timeline, selection: sceneSelection(indices, state.selection.kind === "scene" && indices.includes(state.selection.index) ? state.selection.index : indices[0]) });
    if (tab !== "assistant") setTab("scene");
    say([r.note, ...(fileMs == null ? ["The file length is unknown, so the media was not checked for being long enough"] : [])], r.partial !== null || r.untouched.length > 0);
  };
  /** An asset dropped on a scene block: a video on a selected scene of a multi-selection spreads over it. */
  const onDropAsset = (index: number, asset: AssetDrag) => {
    const ref = assetRefOf(asset);
    if (asset.kind === "video" && pickedScenes.length > 1 && pickedScenes.includes(index)) {
      void doSpread(pickedScenes, ref, { ms: asset.durationMs ?? null, hasAudio: asset.hasAudio ?? null });
      return;
    }
    if (asset.kind === "video") void assignSceneClip(index, ref, asset.durationMs ?? null, asset.hasAudio ?? null);
    else if (asset.kind === "image") dispatch({ type: "patchScene", index, patch: { image: ref } });
    else if (asset.kind === "audio") dispatch({ type: "patchScene", index, patch: { audio: { offset_ms: timeline.scenes[index]?.audio?.offset_ms ?? 0, source: ref } } });
    else return;
    select({ kind: "scene", index });
  };
  // The asset panel's "铺到所选场景": when consecutive scenes are selected.
  const spreadAsset = pickedScenes.length > 1 && consecutive(pickedScenes)
    ? (asset: AssetInfo) => void doSpread(pickedScenes, assetRefOf(asset), { ms: asset.durationMs ?? null, hasAudio: asset.hasAudio ?? null })
    : undefined;

  /** Splits the scene under the playhead at the playhead (S, ⌘B, the timeline's ✂ button). */
  const doSplit = async () => {
    const t = stateRef.current.timeline;
    const i = playheadScene();
    const sp = timeMap.spans[i];
    const scene = t.scenes[i];
    if (!sp || !scene) return;
    // The lengths of the clips the cut crosses: from the resolution when it has them, else the file.
    const res = good?.json.resolved.scenes[i];
    const fit = res && res.id === scene.id ? res : undefined;
    const clips: { clip: VideoClip; layer: string | null }[] = [];
    if (scene.video) clips.push({ clip: scene.video, layer: null });
    for (const l of scene.layers ?? []) if (l.kind === "video") clips.push({ clip: l, layer: l.id });
    const lengths = new Map<string, number | null>();
    for (const { clip, layer } of clips) {
      const known = layer === null ? fit?.clip : fit?.layer_clips?.find((c) => c.layer === layer);
      // `source_ms` is the trimmed part as played (cut at the end of the file): its end stands for the file's.
      if (known && known.src === clip.src) lengths.set(layer ?? "", known.trim_start_ms + known.source_ms);
      else lengths.set(layer ?? "", await clipFactsOf(clip.src).then((f) => f.ms, () => null));
    }
    if (stateRef.current.timeline !== t) return;
    const heard = scene.audio?.source.trim() ? audioLengths[scene.audio.source] : undefined;
    const r = splitScene(t, i, {
      frames: sp.frames,
      atFrame: frame - sp.startFrame,
      speech: sp.speechNeed,
      audioEndMs: heard !== undefined ? (scene.audio?.offset_ms ?? 0) + heard : null,
      fileMs: (_clip, layer) => lengths.get(layer ?? "") ?? null,
    });
    applyOp(r, r.ok ? `Split "${scene.id}" in two at ${timecode(frameToMs(frame, fps))}` : undefined);
  };

  // Copy / cut / paste of scenes through the system clipboard (JSON text marked "vimmer/scenes").
  // `lastCopied` is the same text kept in memory: pasted when the system clipboard cannot be read.
  const lastCopied = useRef<string | null>(null);
  const refContext = (): RefContext => ({ projectDir: projectRef.current?.dir ?? null, pathOfId, idOfPath, isProjectFile });
  const copyText = (): string | null => {
    if (pickedScenes.length === 0) return null;
    const c = copyScenes(timeline, pickedScenes, refContext());
    lastCopied.current = c.text;
    say([`Copied ${c.count} scenes`, ...(c.missing.length ? [`${c.missing.length} of the files are already missing in this project`] : [])]);
    return c.text;
  };
  const pasteText = async (text: string | null) => {
    const clip = text ? parseScenesClip(text) : null;
    if (!clip) {
      say([forPlatform("The clipboard has no scenes (select scenes and press ⌘C first)")], true);
      return;
    }
    const after = () => insertAfter(stateRef.current.selection, stateRef.current.timeline.scenes.length, playheadScene());
    let r = pasteScenes(stateRef.current.timeline, clip, after(), refContext());
    const extra: string[] = [];
    // Files of another project: copied into this one first (desktop app, a project open).
    if (r.ok && r.foreign.length && projectRef.current && inTauri()) {
      const imported: Record<string, string> = {};
      for (const f of r.foreign) {
        try {
          const ref = await importIntoOpenProject(f.absolute);
          if (ref) imported[f.path] = ref;
        } catch {
          /* listed as missing below */
        }
      }
      if (Object.keys(imported).length) extra.push(`Copied ${Object.keys(imported).length} files from the original project into this one`);
      r = pasteScenes(stateRef.current.timeline, clip, after(), refContext(), imported);
    }
    if (!r.ok) {
      say([r.reason], true);
      return;
    }
    dispatch({ type: "commitTimeline", timeline: r.timeline, selection: r.selection });
    if (tab !== "assistant") setTab("scene");
    say([`Pasted ${clip.scenes.length} scenes`, ...extra, ...r.notes]);
  };
  const cutSelected = () => {
    if (pickedScenes.length === 0) return;
    applyOp(deleteScenes(timeline, pickedScenes), `Cut ${pickedScenes.length} scenes`);
  };

  // J / K / L. The Player cannot play backwards, so J steps back a second (or, while playing
  // faster than 1×, slows down); L plays, and again while playing doubles the speed up to 4×.
  const [rate, setRate] = useState(1);
  const transport = (key: "j" | "k" | "l") => {
    const p = playerRef.current;
    if (!p) return;
    if (key === "k") {
      p.pause();
      setRate(1);
    } else if (key === "l") {
      if (p.isPlaying()) setRate((r) => Math.min(4, r * 2));
      else {
        setRate(1);
        togglePlay();
      }
    } else if (p.isPlaying() && rate > 1) setRate((r) => Math.max(1, r / 2));
    else seek(frame - fps);
  };
  const stepTo = (f: number) => {
    playerRef.current?.pause();
    seek(f);
  };
  /** The previous (-1) or next (1) scene cut from the playhead (display frames, timeMap.ts). */
  const jumpCut = (dir: -1 | 1) => {
    const cuts = [...timeMap.spans.map((sp) => sp.startFrame), timeMap.totalFrames - 1];
    const to = dir < 0 ? [...cuts].reverse().find((c) => c < frame) ?? 0 : cuts.find((c) => c > frame) ?? timeMap.totalFrames - 1;
    stepTo(to);
  };
  const [helpOpen, setHelpOpen] = useState(false);
  const timelineApi = useRef<TimelineApi | null>(null);
  const runCommand = (c: Command) => {
    switch (c.do) {
      case "save":
        return void doSave(c.as);
      case "open":
        return void doOpen();
      case "new":
        return void doNew();
      case "undo":
      case "redo":
        return dispatch({ type: c.do });
      case "togglePlay":
        return togglePlay();
      case "nudgeSubtitles":
        return void nudgeSubtitles(c.dx, c.dy);
      case "split":
        return void doSplit();
      case "delete":
        return void doDeleteScenes();
      case "duplicate":
        return void doDuplicateScenes();
      case "copy":
      case "cut":
      case "paste": {
        // Text selected on the page is copied as text (the browser's own copy).
        if (c.do !== "paste" && window.getSelection()?.toString()) return;
        clipEvent.current = null;
        const kind = c.do;
        // When the key brings no clipboard event (no Edit menu item for it in the desktop shell,
        // or a synthetic key press), the async clipboard API (or the in-memory copy) is used.
        window.setTimeout(() => {
          if (clipEvent.current === kind) return;
          const a = actions.current;
          if (kind === "paste") {
            const read = navigator.clipboard?.readText?.();
            if (!read) return a.pasteText(lastCopied.current);
            void read.then(
              (txt) => a.pasteText(parseScenesClip(txt) ? txt : lastCopied.current ?? txt),
              () => a.pasteText(lastCopied.current),
            );
            return;
          }
          const text = a.copyText();
          if (text !== null) void navigator.clipboard?.writeText?.(text).catch(() => undefined);
          if (kind === "cut") a.cutSelected();
        }, 0);
        return;
      }
      case "selectAll":
        return select(selectAllScenes(state.selection, timeline.scenes.length));
      case "moveScenes":
        return void doNudgeScenes(c.delta);
      case "transport":
        return transport(c.key);
      case "step":
        return stepTo(frame + c.frames);
      case "home":
        return stepTo(0);
      case "end":
        return stepTo(timeMap.totalFrames - 1);
      case "jump":
        return jumpCut(c.dir);
      case "zoom":
        return timelineApi.current?.zoom(c.dir);
      case "zoomFit":
        return timelineApi.current?.fit();
      case "help":
        return setHelpOpen((o) => !o);
      case "escape":
        if (helpOpen) setHelpOpen(false);
        else select({ kind: "none" });
        return;
    }
  };
  actions.current = { run: runCommand, covered: onDramaPage || watching || prompter || leave !== null || talk !== null || (cut !== null && screen === "editor"), copyText, cutSelected, pasteText: (t) => void pasteText(t) };

  const onAssetDrag = (e: React.DragEvent) => {
    if (!e.dataTransfer.types.includes(ASSET_DRAG_TYPE)) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "copy";
  };
  const onAssetDrop = (e: React.DragEvent) => {
    const raw = e.dataTransfer.getData(ASSET_DRAG_TYPE);
    if (!raw) return;
    e.preventDefault();
    try {
      applyAsset(JSON.parse(raw) as AssetDrag);
    } catch {
      /* not one of ours */
    }
  };

  /** The project's files, renders and versions, beside the storyboard (`board`) or the timeline. */
  const projectSidebar = (board?: AssetBoard) =>
    project && (
      <ProjectSidebar
        board={board}
        project={project}
        timelineJson={text}
        sceneLabel={timeline.scenes[currentSceneIndex()]?.id ?? null}
        onUseAsset={applyAsset}
        onSpreadAsset={spreadAsset}
        spreadCount={pickedScenes.length}
        assetsKey={assetsKey}
        rendersKey={rendersKey}
        onProjectChanged={setProject}
        onAssets={onProjectAssets}
        onNameByIds={nameFilesByIds}
        onAssetChanged={onAssetChanged}
        onHome={() => (void autoSaveNow(), setScreen("home"))}
        history={board ? undefined : { refreshKey: historyKey, dirty, autosave, onAutosave: changeAutosave, onRestore: restoreVersion }}
      />
    );

  return (
    <>
    <div className="studio" inert={screen === "home"}>
      <Toolbar
        onHome={inTauri() ? () => (void dramaFlush.current?.(), void autoSaveNow(), setScreen("home")) : undefined}
        page={project?.drama ? { shown: page, ready: dramaReady, onShow: (to) => dramaGo.current?.(to) } : undefined}
        fileName={docName}
        dirty={dirty}
        saveState={project ? saveStateLabel({ saving: savingNow, dirty, savedAt, auto: autosave }) : null}
        problemCount={listed.length}
        format={timeline.resolution}
        formats={[...ALLOWED_RESOLUTIONS]}
        canUndo={state.history.length > 0}
        canRedo={state.future.length > 0}
        onNew={() => void doNew()}
        onOpen={() => void doOpen()}
        onSave={() => void (onDramaPage ? dramaFlush.current?.() : doSave(false))}
        onSaveAs={() => void doSave(true)}
        onSaveAsTemplate={inTauri() && project ? () => void saveAsTemplate() : undefined}
        onUndo={() => dispatch({ type: "undo" })}
        onRedo={() => dispatch({ type: "redo" })}
        onResolution={(w, h) => dispatch({ type: "setResolution", width: w, height: h })}
        onRender={() => void doRender()}
        rendering={render.status === "running"}
      />
      <RenderPanel
        view={render}
        options={renderOptions}
        defaults={renderDefaults}
        onOptions={changeRenderOptions}
        settings={settings}
        settingsOffered={!!offeredSettings}
        onSettings={changeSettings}
        check={currentCheck}
        onRecheck={() => {
          setCheck({ status: "idle" });
          setCheckRun((n) => n + 1);
        }}
        onFinding={onFinding}
        onRender={() => void doStartRender()}
        onCancel={() => void cancelRender()}
        onReveal={(p) => void revealInFinder(p).catch((e) => setError(String(e)))}
        onDismiss={() => setRender({ status: "idle" })}
      />
      {project?.drama && (
        <DramaPage
          key={project.dir}
          dir={project.dir}
          page={page}
          at={timeline.scenes[currentSceneIndex()]?.id ?? null}
          watch={watching ? watched() : null}
          beforeWork={saveBeforeDrama}
          onWritten={onDramaWritten}
          onBuilt={onDramaBuilt}
          onPage={showDramaPage}
          onReady={setDramaReady}
          onOpen={(to) => void tauriApi.openProject(to).then(openProject).catch((e) => setError(errorText(e)))}
          onFiles={() => setAssetsKey((k) => k + 1)}
          sidebar={projectSidebar}
          flush={dramaFlush}
          go={dramaGo}
          audioUrl={(path) => resolveAsset(path, assetRoot ? assetUrlFor(assetRoot) : null)}
        />
      )}
      <StudioLayout
        hidden={onDramaPage}
        only={watching}
        left={
          !inTauri() ? undefined : project ? (
            // One panel at a time: beside the storyboard it is that page's.
            onDramaPage && dramaReady ? null : projectSidebar()
          ) : (
            <PlainFileSidebar fileName={docName} onHome={() => setScreen("home")} onMakeProject={() => void doSave(false)} />
          )
        }
        center={
        <section className="stage" onDragOver={onAssetDrag} onDrop={onAssetDrop}>
          {/* Notices lie over the top edge of the stage: one that appears or goes must not move the page. */}
          <div className="notices">
      {error && (
        <div className="problems error" role="alert">
          <strong style={{ whiteSpace: "pre-line" }}>{error}</strong>
          <button className="btn ghost small" onClick={() => setError(null)}>Dismiss</button>
        </div>
      )}
      {saveNote && (
        <div className="problems" role="status" data-save-note>
          <span style={{ whiteSpace: "pre-line" }}>{saveNote}</span>
          <button className="btn ghost small" onClick={() => setSaveNote(null)}>Dismiss</button>
        </div>
      )}
      {clipNote && (
        <div className="problems" role="status" data-clip-note>
          <span>{clipNote}</span>
          <button className="btn ghost small" onClick={() => setClipNote(null)}>Dismiss</button>
        </div>
      )}
      {editNote && (
        <div className={editNote.warn ? "problems error" : "problems"} role="status" data-edit-note>
          <span>{editNote.text}</span>
          <button className="btn ghost small" onClick={() => setEditNote(null)}>Dismiss</button>
        </div>
      )}
      {listed.length > 0 && (
        <div className="problems" role="status" data-problems>
          <strong>{listed.length} issue{listed.length > 1 ? "s" : ""}</strong>
          <span>
            {listed.slice(0, 2).map((p) => `${p.estimated ? "(estimated) " : ""}${p.message}`).join("  ·  ")}
            {problems.length > Math.min(2, listed.length) && (
              <details>
                <summary> …all {problems.length}</summary>
                <ul className="problem-list">
                  {problems.map((p, i) => (
                    <li key={i} data-problem={p.code ?? p.from}>
                      {p.severity === "info" ? "Note: " : p.severity === "warning" ? "Warning: " : ""}
                      {p.estimated ? "(estimated) " : ""}
                      {p.message}
                    </li>
                  ))}
                </ul>
              </details>
            )}
          </span>
        </div>
      )}
          </div>
          <div className="stage-view">
          <Preview
            timeline={preview}
            durationInFrames={timeMap.totalFrames}
            assetRoot={assetRoot}
            playerRef={playerRef}
            playbackRate={rate}
            onFrame={onPlayerFrame}
            audioLengths={audioLengths}
            selectedLayer={watching ? null : selectedLayer}
            subtitlesSelected={!watching && state.selection.kind === "subtitle"}
            onMoveSubtitles={(box) => dispatch({ type: "setSubtitleBox", box })}
            onMoveLayer={(x, y) => {
              if (state.selection.kind !== "layer") return;
              const { sceneIndex, index } = state.selection;
              dispatch({ type: "patchLayer", sceneIndex, index, patch: { x, y } });
            }}
          />
          {watching && <div className="video-card-slot" ref={setCardSlot} />}
          </div>
          <div className="stage-meta">
            <span className="mono">{timecode(frameToMs(frame, fps))}</span>
            <span className="dim mono" data-preview-total>/ <span className="approx" style={{ visibility: timeMap.estimated ? "visible" : "hidden" }}>≈</span>{timecode(timeMap.totalMs)}</span>
            {watching ? <span className="dim">Shot {sceneIndexAt(timeMap, frame) + 1} of {timeline.scenes.length}</span> : <span className="dim">frame {frame} of {timeMap.totalFrames}</span>}
            {resolved.unavailable ? (
              <span className="dim resolve-note" data-resolve-note="unavailable" title={resolved.unavailable}>Previewing at the saved lengths (no timing resolution)</span>
            ) : resolved.error ? (
              <span className="warn resolve-note" data-resolve-note="error" title={resolved.error}>
                Timing resolution failed{good ? "; showing the last result" : "; previewing at the saved lengths"}: {resolved.error.slice(0, 120)}
              </span>
            ) : resolved.pending !== null && good ? (
              <span className="dim resolve-note" data-resolve-note="pending">Updating timing…</span>
            ) : null}
            <span className="spacer" />
            {!watching && <ProxyToggle />}
            <span className="dim" data-keys-hint>{forPlatform("Space play · S split · ⌘S save · ⌘Z undo · ")}<button className="linklike" onClick={() => setHelpOpen(true)} data-shortcuts-link>? Shortcuts</button></span>
          </div>
          {watching && <div ref={setStripSlot} />}
          <NarrationBar
            quiet={watching}
            counts={good ? speechCounts(good.json) : null}
            narratable={narratable}
            status={listenAll}
            onListenAll={() => void doListenAll()}
          />
        </section>
        }
        right={
        <div ref={fieldsRef} style={{ display: "contents" }}>
        <Inspector
          timeline={timeline}
          selection={state.selection}
          tab={tab}
          setTab={setTab}
          playheadMs={frameToMs(frame, fps)}
          dispatch={fieldDispatch}
          onSeekMs={(ms) => seek(msToFrames(ms, fps))}
          timeMap={timeMap}
          docKey={docKey}
          onSelect={select}
          onAddSubtitle={addSubtitleAtPlayhead}
          onSceneClip={(index, path) => void assignSceneClip(index, path)}
          onSaveToLibrary={
            inTauri() && project
              ? (index) => {
                  const scene = timeline.scenes[index];
                  if (scene) setSaveSceneFor({ id: scene.id, json: text, startMs: timeMap.spans[index]?.startMs ?? null, saved: !dirtyRef.current });
                }
              : undefined
          }
          beats={beats}
          beatStatus={beatStatus}
          onDetectBeats={onDetectBeats}
          musicLibrary={library}
          onLoadMusicLibrary={() => void loadMusicLibrary().then(setLibrary)}
          pickedTrack={pickedTrack}
          pickError={pickError}
          audioUrl={(path) => resolveAsset(path, assetRoot ? assetUrlFor(assetRoot) : null)}
          listen={{
            engine: renderEngine,
            heard,
            onHeard,
            timelineJson: () => sentText,
            audioUrl: (path) => resolveAsset(path, assetRoot ? assetUrlFor(assetRoot) : null),
          }}
          voice={voice}
          derived={derived}
        />
        </div>
        }
        bottom={
      <EditorTimeline
        timeline={timeline}
        map={timeMap}
        selection={state.selection}
        frame={frame}
        onSeek={seek}
        onToStart={() => stepTo(0)}
        onPlayFrom={(f) => {
          seek(f);
          playerRef.current?.play();
        }}
        onSelect={select}
        dispatch={dispatch}
        beatMarks={marks}
        lengths={audioLengths}
        onDropVoiceover={(path, atMs) => {
          const err = addVoiceoverClip(path, atMs);
          if (err) setError(err);
        }}
        onSceneClick={onSceneClick}
        onReorder={doReorder}
        onSplit={() => void doSplit()}
        onAddScene={onAddScene}
        onHelp={() => setHelpOpen((o) => !o)}
        api={timelineApi}
        media={timelineMedia}
        onTrimPeek={onTrimPeek}
        onSpread={(indices, src) => void doSpread(indices, src)}
        onDropAsset={onDropAsset}
        onTalkEdit={(index, src) => openTalkEditor(src, index)}
      />
        }
      />
    </div>
    {helpOpen && screen === "editor" && <ShortcutsHelp onClose={() => setHelpOpen(false)} />}
    {talk && screen === "editor" && (
      <TalkEditor
        key={`${talk.src}@${talk.at}`}
        request={talk}
        timeline={timeline}
        settingsTimeline={{ ...timeline, settings }}
        projectDir={project?.dir ?? null}
        assetRoot={assetRoot}
        spans={timeMap.spans}
        playheadMs={frameToMs(frame, fps)}
        insertAfter={talk.scene ?? (state.selection.kind === "scene" ? state.selection.index : timeline.scenes.length - 1)}
        fileMsHint={timelineMedia.fileMs(talk.src)}
        waveHint={timelineMedia.wave(talk.src)}
        onApply={onTalkApplied}
        onSeekVideoMs={(ms) => seek(msToFrames(ms, fps))}
        onClose={closeTalkEditor}
      />
    )}
    {cut && screen === "editor" && project?.dir === cut.dir && (
      <CutFromMediaDialog
        key={cut.at}
        request={cut}
        timeline={timeline}
        onApply={(r) => {
          dispatch({ type: "commitTimeline", timeline: r.timeline, selection: sceneSelection(Array.from({ length: r.count }, (_, k) => r.first + k), r.first) });
          say([forPlatform("Cut from media done; ⌘Z to undo"), ...r.notes]);
          closeCutFromMedia();
        }}
        onClose={closeCutFromMedia}
      />
    )}
    {prompter && (
      <Teleprompter
        timeline={timeline}
        playheadMs={frameToMs(frame, fps)}
        lengths={audioLengths}
        dispatch={dispatch}
        onSeekMs={(ms) => seek(msToFrames(ms, fps))}
        onClose={() => setPrompter(false)}
      />
    )}
    {opening !== null && (
      <div className="opening-layer" role="status" data-opening>
        <div className="opening-card">
          <span className="spinner" aria-hidden />
          <span>Opening “{opening}”…</span>
        </div>
      </div>
    )}
    {screen === "home" && (
      <div className="st-home-layer">
        <Home
          onOpen={openProject}
          currentDir={project?.dir ?? null}
          onBack={() => setScreen("editor")}
          startNew={homeNew}
          onStartedNew={() => setHomeNew(0)}
          onSaveAsTemplate={async (opened) => {
            await openProject(opened);
            setSaveTemplateFor(opened.project.dir);
          }}
        />
      </div>
    )}
    {saveTemplateFor && project?.dir === saveTemplateFor && screen === "editor" && (
      <SaveTemplateDialog
        dir={saveTemplateFor}
        timeline={preview}
        assetRoot={assetRoot}
        durations={timeMap.spans.map((x) => x.endMs - x.startMs)}
        onClose={() => setSaveTemplateFor(null)}
      />
    )}
    {saveSceneFor && project && screen === "editor" && (
      <SaveSceneDialog
        dir={project.dir}
        timelineJson={saveSceneFor.json}
        timeline={preview}
        sceneId={saveSceneFor.id}
        assetRoot={assetRoot}
        startMs={saveSceneFor.startMs}
        saved={saveSceneFor.saved}
        onClose={() => setSaveSceneFor(null)}
      />
    )}
    {naming && <NameProjectDialog onDone={naming.resolve} />}
    {sceneLibraryAt !== null && (
      <SceneLibraryDialog
        dir={inTauri() && project ? project.dir : null}
        timelineJson={text}
        after={sceneLibraryAt}
        onClose={() => setSceneLibraryAt(null)}
        onBlank={() => applyOp(insertScene(stateRef.current.timeline, sceneLibraryAt))}
        onInsert={(filled, name) => insertFromLibrary(filled, name, sceneLibraryAt)}
        extras={libraryExtras(sceneLibraryAt)}
      />
    )}
    {/* While "Save" asks for the draft's project name, the name dialog must be the one on top: the
        leave dialog waits for that save, so drawn over it, it would block the very dialog it waits for. */}
    {leave && !naming && (
      <LeaveDialog
        name={docName}
        action={leave.action}
        saving={leaveSaving}
        onCancel={() => setLeave(null)}
        onDiscard={() => {
          const { then } = leave;
          setLeave(null);
          then();
        }}
        onSave={() => {
          const { then } = leave;
          setLeaveSaving(true);
          void doSave(false).then((saved) => {
            setLeaveSaving(false);
            if (!saved) return;
            setLeave(null);
            then();
          });
        }}
      />
    )}
    </>
  );
};


/** Asks for the name of the project a draft is saved as. `onDone(null)`: cancelled. */
const NameProjectDialog = ({ onDone }: { onDone: (name: string | null) => void }) => {
  const [name, setName] = useState("");
  return (
    <Modal title="Save as a project" onClose={() => onDone(null)}>
      <form
        className="st-form"
        onSubmit={(e) => {
          e.preventDefault();
          onDone(name);
        }}
      >
        <p className="dim">A project is a folder that keeps the video's timeline, the media you import and its renders together.</p>
        <label className="field">
          <span className="field-label">Name</span>
          <input data-autofocus data-project-name value={name} placeholder="Untitled" onChange={(e) => setName(e.target.value)} />
        </label>
        <div className="st-modal-foot">
          <span className="spacer" />
          <button type="button" className="btn ghost" onClick={() => onDone(null)}>
            Cancel
          </button>
          <button type="submit" className="btn primary">
            Save project
          </button>
        </div>
      </form>
    </Modal>
  );
};
