// 口播剪辑 (P3-4): the transcript editor of one talking take. The recognized words of the file as
// text; deleting words cuts the video (struck through, restorable), one-click clean-ups (pauses,
// fillers) previewed before they apply, repeated takes marked as suggestions, word corrections
// for the subtitles. "应用到时间线" writes the cut as a run of scenes (talkCut.ts applyCut) in one
// undo step. Keyboard inside the panel: Delete/⌫ cut or restore the selection, ⌘Z/⇧⌘Z undo/redo
// (before applying), Space play the cut, ←/→ (⇧ extends) move, Enter correct a word, Esc close.

import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type ReactElement } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import type { VideoTimeline } from "../../../src/types/timeline";
import { resolveAsset } from "../../../src/assets";
import * as tc from "../talkCut";
import { sendRecognize } from "../resolve";
import { useClipMedia } from "../clipMedia";
import { assetUrlFor } from "../media";
import { parseWave, type Wave } from "../waveform";
import { refPath } from "../studio/session";
import { inTauri } from "../project";
import type { TalkRequest } from "../talkOpen";
import "./talk.css";
import { forPlatform } from "../platform";

export type TalkEditorProps = {
  request: TalkRequest;
  /** The saved document. */
  timeline: VideoTimeline;
  /** The same with the render settings in use (language, auto subtitles). */
  settingsTimeline: VideoTimeline;
  projectDir: string | null;
  assetRoot: string | null;
  /** Where each scene plays (display ms, timeMap spans). */
  spans: readonly { startMs: number; endMs: number }[];
  /** The editor's playhead (display ms). */
  playheadMs: number;
  /** New scenes go after this scene when the file has no run yet. */
  insertAfter: number;
  fileMsHint: number | null;
  waveHint: Wave | "pending" | null;
  onApply: (r: tc.ApplyResult) => void;
  onSeekVideoMs: (ms: number) => void;
  onClose: () => void;
};

type Load = { state: "loading" } | { state: "error"; error: string } | { state: "ready"; words: tc.RawWord[]; fileMs: number | null };
type History = { past: tc.TalkState[]; now: tc.TalkState; future: tc.TalkState[] };
type Preview = { kind: "pauses"; cuts: tc.Span[] } | { kind: "fillers"; hits: tc.Hit[] } | null;

const OPTIONS_KEY = "vimmer.talk.options";
const FILLERS_KEY = (lang: string) => `vimmer.talk.fillers.${lang}`;
const DECODE_MAX_MS = 20 * 60_000;

const readJson = <T,>(key: string): T | null => {
  try {
    const t = window.localStorage.getItem(key);
    return t ? (JSON.parse(t) as T) : null;
  } catch {
    return null;
  }
};
const writeJson = (key: string, v: unknown) => {
  try {
    window.localStorage.setItem(key, JSON.stringify(v));
  } catch {
    /* private mode */
  }
};

const sec = (ms: number, digits = 1) => `${(ms / 1000).toFixed(digits)} s`;
const fileUrl = (path: string): string | null => {
  try {
    return convertFileSrc(path);
  } catch {
    return null;
  }
};

export const TalkEditor = (p: TalkEditorProps) => {
  const { request, timeline } = p;
  const src = request.src;
  const fps = timeline.fps;
  const media = useClipMedia(useMemo(() => [src], [src]), p.assetRoot, "talk");
  const known = media?.get(src) ?? null;
  const [opts, setOpts] = useState<tc.CutOptions>(() => ({ ...tc.DEFAULT_CUT, ...(readJson<Partial<tc.CutOptions>>(OPTIONS_KEY) ?? {}) }));
  useEffect(() => writeJson(OPTIONS_KEY, opts), [opts]);
  const autoOn = (p.settingsTimeline.settings?.subtitles?.auto ?? "off") !== "off";
  const [writeSubs, setWriteSubs] = useState(autoOn);

  // ---- The words (the resolver's recognition of the file, cached by content) ----
  const [load, setLoad] = useState<Load>({ state: "loading" });
  const [reload, setReload] = useState(0);
  useEffect(() => {
    let live = true;
    setLoad({ state: "loading" });
    const probe = tc.probeTimeline(p.settingsTimeline, src);
    void sendRecognize({ timelineJson: JSON.stringify(probe), projectDir: p.projectDir, tts: null }).then((answer) => {
      if (!live) return;
      if ("unavailable" in answer) return setLoad({ state: "error", error: `No recognition service: ${answer.unavailable}` });
      if (!answer.ok) return setLoad({ state: "error", error: answer.errors.join("; ") });
      const got = tc.wordsFromResolution(answer as never, src);
      if (!got.words) {
        const heardNothing = (answer.measurements as Record<string, unknown>)?.speech_sources as Record<string, { heard_nothing?: boolean }> | undefined;
        const silent = heardNothing?.[`clip:${src}`]?.heard_nothing;
        return setLoad({ state: "error", error: silent ? "No speech was recognized in this file." : "Could not get a recognition result for this file (whisper is unavailable, or the file has no sound)." });
      }
      setLoad({ state: "ready", words: got.words, fileMs: got.fileMs });
    });
    return () => {
      live = false;
    };
    // The probe depends only on the file and the language.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [src, p.projectDir, p.settingsTimeline.settings?.subtitles?.language, reload]);

  // ---- The file: where to play it, its length, its peaks ----
  const videoUrl = useMemo(() => {
    const proxy = known?.proxy ? fileUrl(known.proxy) : null;
    if (proxy && inTauri()) return proxy;
    return resolveAsset(refPath(src), p.assetRoot != null ? assetUrlFor(p.assetRoot) : null);
  }, [known?.proxy, src, p.assetRoot]);
  const fileMs = (load.state === "ready" ? load.fileMs : null) ?? p.fileMsHint ?? known?.durationMs ?? null;
  const [wave, setWave] = useState<{ wave: Wave; from: "cache" | "decoded" } | null>(null);
  const [waveNote, setWaveNote] = useState<string | null>(null);
  useEffect(() => {
    if (p.waveHint && p.waveHint !== "pending") setWave({ wave: p.waveHint, from: "cache" });
  }, [p.waveHint]);
  useEffect(() => {
    if (wave || p.waveHint === "pending") return;
    let live = true;
    const fromCache = known?.wave ? fileUrl(known.wave) : null;
    const run = async () => {
      if (fromCache) {
        try {
          const w = parseWave(await (await fetch(fromCache)).json());
          if (w && live) return setWave({ wave: w, from: "cache" });
        } catch {
          /* decode below */
        }
      }
      if (fileMs == null || fileMs > DECODE_MAX_MS || typeof AudioContext === "undefined") {
        if (live) setWaveNote(fileMs != null && fileMs > DECODE_MAX_MS ? "The file is too long to decode a waveform in the browser: cutting by recognized timing" : "No waveform: cutting by recognized timing");
        return;
      }
      try {
        const buf = await (await fetch(videoUrl)).arrayBuffer();
        const ctx = new AudioContext();
        const audio = await ctx.decodeAudioData(buf);
        void ctx.close();
        const chans = Array.from({ length: audio.numberOfChannels }, (_, k) => audio.getChannelData(k));
        if (live) setWave({ wave: tc.peaksFromSamples(chans, audio.sampleRate), from: "decoded" });
      } catch (e) {
        if (live) setWaveNote(`Could not read the waveform (${String(e).slice(0, 80)}): cutting by recognized timing`);
      }
    };
    void run();
    return () => {
      live = false;
    };
  }, [wave, known?.wave, p.waveHint, fileMs, videoUrl]);

  const lang = useMemo(() => (load.state === "ready" ? tc.detectLang(load.words.map((w) => ({ text: w.text }))) : "zh"), [load]);
  // Cut points depend on the pads; alignment on the words and peaks.
  const doc = useMemo(() => {
    if (load.state !== "ready" || fileMs == null) return null;
    return tc.makeDoc(src, fileMs, load.words, wave?.wave ?? null, opts, lang);
  }, [load, fileMs, wave, opts.padBeforeMs, opts.padAfterMs, opts.snapMs, lang]); // eslint-disable-line react-hooks/exhaustive-deps

  // ---- The run on the timeline and the editing state ----
  const [anchorScene, setAnchorScene] = useState<number | null>(request.scene ?? null);
  const run = useMemo(() => (fileMs != null ? tc.pickRun(timeline, src, fileMs, anchorScene) : null), [timeline, src, fileMs, anchorScene]);
  const [hist, setHist] = useState<History | null>(null);
  const [applied, setApplied] = useState<tc.TalkState | null>(null);
  useEffect(() => {
    if (!doc || hist) return;
    const start = run ? tc.stateFromRun(timeline, run, doc.fileMs) : tc.freshState(doc);
    setHist({ past: [], now: start, future: [] });
    setApplied(run ? start : null);
  }, [doc, hist, run, timeline]);
  const state = hist?.now ?? null;
  const push = useCallback((next: tc.TalkState) => {
    setHist((h) => (h && JSON.stringify(h.now) !== JSON.stringify(next) ? { past: [...h.past.slice(-199), h.now], now: next, future: [] } : h));
  }, []);
  const undo = () => setHist((h) => (h && h.past.length ? { past: h.past.slice(0, -1), now: h.past[h.past.length - 1], future: [h.now, ...h.future] } : h));
  const redo = () => setHist((h) => (h && h.future.length ? { past: [...h.past, h.now], now: h.future[0], future: h.future.slice(1) } : h));
  const reread = () => {
    if (!doc) return;
    const start = run ? tc.stateFromRun(timeline, run, doc.fileMs) : tc.freshState(doc);
    setHist((h) => (h ? { past: [...h.past, h.now], now: { ...start, fixes: h.now.fixes }, future: [] } : h));
  };

  // ---- Fillers (per language, editable) and suggestions ----
  const [fillers, setFillers] = useState<tc.FillerList>(() => readJson<tc.FillerList>(FILLERS_KEY(lang)) ?? tc.DEFAULT_FILLERS[lang]);
  useEffect(() => setFillers(readJson<tc.FillerList>(FILLERS_KEY(lang)) ?? tc.DEFAULT_FILLERS[lang]), [lang]);
  const saveFillers = (f: tc.FillerList) => {
    setFillers(f);
    writeJson(FILLERS_KEY(lang), f);
  };
  const retakes = useMemo(() => (doc ? tc.retakes(doc, fillers) : []), [doc, fillers]);
  const takeOf = useMemo(() => {
    const m = new Map<number, { g: number; k: number }>();
    retakes.forEach((r, g) => r.takes.forEach((t, k) => m.set(t.a, { g, k })));
    return m;
  }, [retakes]);
  const inRetake = useMemo(() => {
    const s = new Set<number>();
    for (const r of retakes) for (const t of r.takes) for (let i = t.a; i <= t.b; i += 1) s.add(i);
    return s;
  }, [retakes]);
  const [preview, setPreview] = useState<Preview>(null);

  // ---- Plan of the cut ----
  const plan = useMemo(() => (doc && state ? tc.planSegments(doc, state, opts, fps) : null), [doc, state, opts, fps]);
  const dirty = !!state && JSON.stringify(state) !== JSON.stringify(applied);

  // ---- Selection, playback ----
  const [sel, setSel] = useState<{ a: number; b: number } | null>(null);
  const anchor = useRef<number | null>(null);
  const dragging = useRef(false);
  const [editing, setEditing] = useState<{ i: number; text: string } | null>(null);
  const videoRef = useRef<HTMLVideoElement>(null);
  const textRef = useRef<HTMLDivElement>(null);
  const rootRef = useRef<HTMLDivElement>(null);
  const [playing, setPlaying] = useState(false);
  const cur = useRef(-1);
  const places = useMemo(() => (fileMs != null ? tc.runPlaces(timeline, run, p.spans, fileMs) : []), [timeline, run, p.spans, fileMs]);
  const mark = useCallback((i: number, follow: boolean) => {
    if (i === cur.current) return;
    const box = textRef.current;
    box?.querySelector(`[data-w="${cur.current}"]`)?.classList.remove("talk-now");
    cur.current = i;
    const el = box?.querySelector(`[data-w="${i}"]`);
    el?.classList.add("talk-now");
    if (follow && el && box) {
      const r = el.getBoundingClientRect();
      const b = box.getBoundingClientRect();
      if (r.top < b.top + 20 || r.bottom > b.bottom - 20) el.scrollIntoView({ block: "center" });
    }
  }, []);
  // While the editor's own player plays (not the panel's), follow its playhead inside the run.
  useEffect(() => {
    if (playing || !doc) return;
    const t = tc.fileAtVideo(places, p.playheadMs);
    mark(t != null ? tc.wordAt(doc, t) : -1, false);
  }, [p.playheadMs, places, doc, playing, mark]);
  useEffect(() => {
    if (!playing || !doc || !plan) return;
    let raf = 0;
    const tick = () => {
      const v = videoRef.current;
      if (!v) return;
      const t = v.currentTime * 1000;
      const next = tc.playFrom(plan.segments, t);
      if (next == null) {
        v.pause();
        setPlaying(false);
        return;
      }
      if (next - t > 30) v.currentTime = next / 1000;
      mark(tc.wordAt(doc, next), true);
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [playing, doc, plan, mark]);
  const togglePlay = () => {
    const v = videoRef.current;
    if (!v || !plan) return;
    if (playing) {
      v.pause();
      setPlaying(false);
      return;
    }
    const from = sel && doc ? doc.words[sel.a].start : v.currentTime * 1000;
    const start = tc.playFrom(plan.segments, from) ?? plan.segments[0]?.start ?? 0;
    v.currentTime = start / 1000;
    void v.play().then(
      () => setPlaying(true),
      () => setPlaying(false),
    );
  };
  const seekWord = (i: number) => {
    if (!doc) return;
    const t = doc.words[i].start;
    const v = videoRef.current;
    if (v) v.currentTime = Math.max(0, t - 30) / 1000;
    mark(i, false);
    const at = tc.videoAtFile(places, t);
    if (at != null) p.onSeekVideoMs(at);
  };

  // ---- Commands ----
  const cutSelection = () => {
    if (!doc || !state || !sel) return;
    push(tc.toggleWords(doc, state, sel.a, sel.b));
  };
  const commitEdit = () => {
    if (!doc || !state || !editing) return;
    push(tc.fixWord(doc, state, editing.i, editing.text));
    setEditing(null);
    rootRef.current?.focus();
  };
  const showPauses = () => doc && state && setPreview({ kind: "pauses", cuts: tc.intersect(tc.pauseCuts(doc, opts), state.kept) });
  const showFillers = () => doc && state && setPreview({ kind: "fillers", hits: tc.fillerHits(doc, fillers, state).filter((h) => tc.wordKept(state, doc.words[h.a])) });
  const confirmPreview = () => {
    if (!doc || !state || !preview) return;
    if (preview.kind === "pauses") push({ ...state, kept: tc.subtract(state.kept, preview.cuts) });
    else push(tc.removeHits(doc, state, preview.hits));
    setPreview(null);
  };
  const togglePause = (i: number) => {
    // The pause before word i (i = n: the tail).
    if (!doc || !state) return;
    const lo = i > 0 ? doc.words[i - 1].end : 0;
    const hi = i < doc.words.length ? doc.words[i].start : doc.fileMs;
    const half = opts.keepPauseMs / 2;
    const inner = { start: i === 0 ? 0 : lo + Math.max(opts.padAfterMs, half), end: i === doc.words.length ? doc.fileMs : hi - Math.max(opts.padBeforeMs, half) };
    if (inner.end <= inner.start) return;
    const keptPart = tc.spanTotal(tc.intersect(state.kept, [inner]));
    push(keptPart > 0 ? { ...state, kept: tc.subtract(state.kept, [inner]) } : { ...state, kept: tc.union(state.kept, [{ start: lo, end: hi }], doc.fileMs) });
  };
  const apply = () => {
    if (!doc || !state || !plan || !plan.segments.length || fileMs == null) return;
    const current = tc.pickRun(timeline, src, fileMs, anchorScene);
    const runStartMs = current ? p.spans[current.from]?.startMs ?? 0 : p.insertAfter >= 0 ? p.spans[p.insertAfter]?.endMs ?? 0 : 0;
    const oldRunEndMs = current ? p.spans[current.to]?.endMs ?? runStartMs : runStartMs;
    const cues = writeSubs ? tc.cutCues(doc, state, plan.segments, fps, tc.maxCols(timeline)) : null;
    const r = tc.applyCut({ timeline, src, fileMs, run: current, insertAfter: p.insertAfter, segments: plan.segments, cues, runStartMs, oldRunEndMs });
    r.notes.push(...plan.notes);
    p.onApply(r);
    setAnchorScene(r.first);
    // The state as the new scenes read back (short spans grown, splits).
    const back = tc.stateFromRun(r.timeline, { from: r.first, to: r.first + r.count - 1, src }, fileMs);
    const now = { ...back, fixes: state.fixes };
    setHist((h) => (h ? { past: [...h.past, h.now], now, future: [] } : h));
    setApplied(now);
  };

  const onKeyDown = (e: ReactKeyboardEvent) => {
    if (editing) return;
    const target = e.target as HTMLElement;
    if (target.matches("input, textarea, select")) return;
    const mod = e.metaKey || e.ctrlKey;
    const n = doc?.words.length ?? 0;
    if (e.key === "Escape") {
      e.preventDefault();
      if (preview) setPreview(null);
      else if (sel) setSel(null);
      else p.onClose();
    } else if (mod && e.key.toLowerCase() === "z") {
      e.preventDefault();
      if (e.shiftKey) redo();
      else undo();
    } else if (mod && e.key.toLowerCase() === "y") {
      e.preventDefault();
      redo();
    } else if (e.key === "Delete" || e.key === "Backspace") {
      e.preventDefault();
      cutSelection();
    } else if (e.key === " ") {
      e.preventDefault();
      togglePlay();
    } else if (e.key === "Enter" && sel && doc && state) {
      e.preventDefault();
      if (preview) confirmPreview();
      else setEditing({ i: sel.b, text: tc.wordText(doc, state, sel.b) });
    } else if ((e.key === "ArrowRight" || e.key === "ArrowLeft") && n) {
      e.preventDefault();
      const d = e.key === "ArrowRight" ? 1 : -1;
      const head = sel ? (anchor.current === sel.a ? sel.b : sel.a) : d > 0 ? -1 : n;
      const next = Math.max(0, Math.min(n - 1, head + d));
      if (e.shiftKey && sel && anchor.current != null) setSel({ a: Math.min(anchor.current, next), b: Math.max(anchor.current, next) });
      else {
        anchor.current = next;
        setSel({ a: next, b: next });
      }
      seekWord(next);
    }
  };
  useEffect(() => {
    rootRef.current?.focus();
  }, []);
  useEffect(() => {
    const up = () => (dragging.current = false);
    window.addEventListener("pointerup", up);
    return () => window.removeEventListener("pointerup", up);
  }, []);

  // ---- Drawing ----
  const removing = useMemo(() => {
    const s = new Set<number>();
    if (preview?.kind === "fillers") for (const h of preview.hits) for (let i = h.a; i <= h.b; i += 1) s.add(i);
    return s;
  }, [preview]);
  const paragraphs = useMemo(() => (doc ? tc.sentences(doc) : []), [doc]);
  const kept = state?.kept ?? [];
  const keptWords = doc && state ? doc.words.filter((w) => tc.wordKept(state, w)).length : 0;
  const cutMs = plan ? tc.cutLength(plan.segments) : 0;
  const pauseChip = (i: number) => {
    if (!doc) return null;
    const lo = i > 0 ? doc.words[i - 1].end : 0;
    const hi = i < doc.words.length ? doc.words[i].start : doc.fileMs;
    const gap = hi - lo;
    if (gap < 300) return null;
    const keptMs = tc.spanTotal(tc.intersect(kept, [{ start: lo, end: hi }]));
    const proposed = preview?.kind === "pauses" ? tc.spanTotal(tc.intersect(preview.cuts, [{ start: lo, end: hi }])) : 0;
    const cls = ["talk-pause", keptMs < gap - 20 ? "cut" : "", proposed > 0 ? "proposed" : ""].join(" ");
    return (
      <button
        key={`p${i}`}
        className={cls}
        data-pause={i}
        title={`Pause ${sec(gap, 2)}${keptMs < gap - 20 ? `, ${sec(keptMs, 2)} left after cutting` : ""}${proposed ? `; Remove pauses would delete ${sec(proposed, 2)}` : ""} (click: shorten / restore)`}
        onClick={() => togglePause(i)}
        tabIndex={-1}
      >
        ⏸ {(gap / 1000).toFixed(1)}s{keptMs < gap - 20 ? ` → ${(keptMs / 1000).toFixed(1)}s` : ""}
      </button>
    );
  };

  const title = refPath(src).split("/").pop() ?? src;
  return (
    <div className="talk-layer" role="dialog" aria-label="Talk edit" data-talk-editor>
      <div className="talk-panel" ref={rootRef} tabIndex={0} onKeyDown={onKeyDown}>
        <header className="talk-head">
          <strong>Talk edit</strong>
          <span className="dim" title={src}>{title}</span>
          {doc && (
            <span className="dim mono" data-talk-summary>
              {sec(doc.fileMs)} → {sec(cutMs)} · {plan?.segments.length ?? 0} scenes · keeping {keptWords}/{doc.words.length} words
            </span>
          )}
          <span className="spacer" />
          {run ? <span className="dim" data-talk-run>In the timeline: scenes {run.from + 1}–{run.to + 1}</span> : <span className="dim" data-talk-run>Not in the timeline yet: applying inserts it after scene {p.insertAfter + 1}</span>}
          <button className="btn ghost small" onClick={p.onClose} data-talk-close title="Close (Esc)">Close</button>
        </header>
        <div className="talk-tools">
          <button className="btn small" disabled={!doc} onClick={showPauses} data-talk-pauses>Remove pauses…</button>
          <label className="dim">Longer than <input type="number" min={200} max={5000} step={50} value={opts.silenceMs} onChange={(e) => setOpts({ ...opts, silenceMs: Math.max(200, Number(e.target.value) || 600) })} data-talk-silence /> ms</label>
          <label className="dim">Keep <input type="number" min={0} max={2000} step={50} value={opts.keepPauseMs} onChange={(e) => setOpts({ ...opts, keepPauseMs: Math.max(0, Number(e.target.value) || 0) })} data-talk-keep /> ms for breath</label>
          <span className="sep" />
          <button className="btn small" disabled={!doc} onClick={showFillers} data-talk-fillers>Remove filler words…</button>
          <details className="talk-fillers">
            <summary className="dim">Word list ({lang})</summary>
            <label>Always count: <textarea rows={2} value={fillers.always.join(", ")} onChange={(e) => saveFillers({ ...fillers, always: tc.parseFillerText(e.target.value) })} data-talk-filler-always /></label>
            <label>Only when alone in a sentence: <textarea rows={2} value={fillers.alone.join(", ")} onChange={(e) => saveFillers({ ...fillers, alone: tc.parseFillerText(e.target.value) })} data-talk-filler-alone /></label>
            <button className="btn ghost small" onClick={() => saveFillers(tc.DEFAULT_FILLERS[lang])}>Restore default</button>
          </details>
          <span className="sep" />
          <label className="dim" title="Extra sound kept around each cut, so words are not clipped">Padding before <input type="number" min={0} max={300} step={10} value={opts.padBeforeMs} onChange={(e) => setOpts({ ...opts, padBeforeMs: Math.max(0, Number(e.target.value) || 0) })} data-talk-pad-before /> after <input type="number" min={0} max={300} step={10} value={opts.padAfterMs} onChange={(e) => setOpts({ ...opts, padAfterMs: Math.max(0, Number(e.target.value) || 0) })} data-talk-pad-after /> ms</label>
          <label><input type="checkbox" checked={opts.bySentence} onChange={(e) => setOpts({ ...opts, bySentence: e.target.checked })} data-talk-by-sentence /> Split scenes by sentence</label>
          <label title={autoOn ? "Write subtitles from the corrected text (replacing this section’s existing subtitles)" : "Auto subtitles are off; tick to still write subtitles for this section"}><input type="checkbox" checked={writeSubs} onChange={(e) => setWriteSubs(e.target.checked)} data-talk-subs /> Write subtitles</label>
        </div>
        {preview && (
          <div className="talk-preview" role="status" data-talk-preview={preview.kind}>
            {preview.kind === "pauses"
              ? `Will remove ${preview.cuts.length} ${preview.cuts.length === 1 ? "pause" : "pauses"}, ${sec(tc.spanTotal(preview.cuts))} in all (pauses longer than ${opts.silenceMs} ms keep only ${opts.keepPauseMs} ms)`
              : `Will remove ${preview.hits.length} filler ${preview.hits.length === 1 ? "word" : "words"}: ${[...new Set(preview.hits.map((h) => tc.bare(h.text)))].join(", ") || "(none)"}`}
            <span className="spacer" />
            <button className="btn small" onClick={confirmPreview} data-talk-confirm>Delete (Enter)</button>
            <button className="btn ghost small" onClick={() => setPreview(null)}>Cancel</button>
          </div>
        )}
        <div className="talk-body">
          <div className="talk-text" ref={textRef} data-talk-text onPointerLeave={() => (dragging.current = false)}>
            {load.state === "loading" && <p className="dim" data-talk-loading>Recognizing (local whisper; results are cached by file content; the first time may take a while)…</p>}
            {load.state === "error" && (
              <p className="warn" data-talk-error>
                {load.error} <button className="btn ghost small" onClick={() => setReload((n) => n + 1)}>Retry</button>
              </p>
            )}
            {doc && state &&
              paragraphs.map((para, k) => (
                <p key={k} className="talk-para">
                  {pauseChip(para.a)}
                  {Array.from({ length: para.b - para.a + 1 }, (_, x) => {
                    const i = para.a + x;
                    const w = doc.words[i];
                    const out: ReactElement[] = [];
                    if (x > 0) {
                      const chip = pauseChip(i);
                      if (chip) out.push(chip);
                    }
                    const take = takeOf.get(i);
                    if (take) {
                      const g = retakes[take.g];
                      out.push(
                        <span key={`r${i}`} className="talk-take" data-talk-take={`${take.g}:${take.k}`}>
                          Retake {take.k + 1}/{g.takes.length}
                          <button className="linklike" onClick={() => push(tc.keepTake(doc, state, g, take.k))} data-talk-keep-take title="Keep this take and delete the others">Keep this take</button>
                        </span>,
                      );
                    }
                    const isKept = tc.wordKept(state, w);
                    const fixed = state.fixes[i] !== undefined;
                    const selected = sel && i >= sel.a && i <= sel.b;
                    const cls = ["talk-w", isKept ? "" : "cut", selected ? "sel" : "", removing.has(i) ? "proposed" : "", inRetake.has(i) ? "retake" : "", fixed ? "fixed" : ""].filter(Boolean).join(" ");
                    if (editing?.i === i) {
                      out.push(
                        <input
                          key={`e${i}`}
                          className="talk-edit"
                          autoFocus
                          value={editing.text}
                          size={Math.max(2, editing.text.length + 1)}
                          onChange={(e) => setEditing({ i, text: e.target.value })}
                          onKeyDown={(e) => {
                            if (e.key === "Enter") commitEdit();
                            if (e.key === "Escape") {
                              setEditing(null);
                              rootRef.current?.focus();
                            }
                            e.stopPropagation();
                          }}
                          onBlur={commitEdit}
                          data-talk-edit-input
                        />,
                      );
                    } else {
                      out.push(
                        <span
                          key={i}
                          className={cls}
                          data-w={i}
                          title={`${sec(w.start, 2)}–${sec(w.end, 2)}${fixed ? ` (recognized as “${w.text.trim()}”)` : ""}${Math.abs(w.start - w.heard.start) > 200 ? `; recognized at ${sec(w.heard.start, 2)}, aligned to the sound` : ""}`}
                          onPointerDown={(e) => {
                            if (e.button !== 0) return;
                            dragging.current = true;
                            if (e.shiftKey && anchor.current != null) setSel({ a: Math.min(anchor.current, i), b: Math.max(anchor.current, i) });
                            else {
                              anchor.current = i;
                              setSel({ a: i, b: i });
                              seekWord(i);
                            }
                            rootRef.current?.focus();
                          }}
                          onPointerEnter={() => {
                            if (dragging.current && anchor.current != null) setSel({ a: Math.min(anchor.current, i), b: Math.max(anchor.current, i) });
                          }}
                          onDoubleClick={() => setEditing({ i, text: tc.wordText(doc, state, i) })}
                        >
                          {tc.wordText(doc, state, i)}
                        </span>,
                      );
                    }
                    return out;
                  })}
                </p>
              ))}
            {doc && pauseChip(doc.words.length)}
          </div>
          <aside className="talk-side">
            <video ref={videoRef} src={videoUrl} className="talk-video" playsInline preload="auto" onPause={() => setPlaying(false)} data-talk-video />
            <div className="talk-play">
              <button className="btn small" onClick={togglePlay} disabled={!plan} data-talk-play>{playing ? "❚❚ Pause" : "▶ Play the cut (Space)"}</button>
            </div>
            {doc && (
              <p className="dim small" data-talk-align>
                {doc.alignment === "sound"
                  ? `Aligned to the sound (${wave?.from === "decoded" ? "waveform decoded in the browser" : "media waveform"}): ${doc.moved} ${doc.moved === 1 ? "word" : "words"} had recognized timing off by more than 0.2 s and were corrected`
                  : waveNote ?? (p.waveHint === "pending" || (!wave && !waveNote) ? "Waiting for the waveform…" : "Cutting by recognized timing")}
              </p>
            )}
            {retakes.length > 0 && <p className="small" data-talk-retakes>Found {retakes.length} repeated {retakes.length === 1 ? "sentence" : "sentences"} (dotted underline): pick one with “Keep this take”; nothing is deleted automatically.</p>}
            <ul className="talk-keys dim small">
              <li>Click a word: jump there · Drag / ⇧-click: select a range</li>
              <li>Delete: remove / restore the selection (the file is not deleted)</li>
              <li>Double-click or Enter: fix a wrong word (changes the subtitle only, not the timing)</li>
              <li>{forPlatform("⌘Z / ⇧⌘Z: undo / redo (before applying)")}</li>
            </ul>
            {plan && plan.notes.length > 0 && <p className="dim small" data-talk-plan-notes>{plan.notes.join("; ")}</p>}
            <div className="talk-apply">
              <button className="btn primary" disabled={!plan || !plan.segments.length || !dirty} onClick={apply} data-talk-apply>
                {applied ? "Update the timeline" : "Apply to the timeline"}
              </button>
              {!dirty && applied && <span className="dim small" data-talk-applied>The timeline already has this cut</span>}
              {run && <button className="btn ghost small" onClick={reread} title="Re-read the cut from the scenes now in the timeline (keeps corrected words)">Re-read from timeline</button>}
            </div>
          </aside>
        </div>
      </div>
    </div>
  );
};
