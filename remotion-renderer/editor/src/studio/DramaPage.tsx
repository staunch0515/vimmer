// The Storyboard page of the editor, for a project made from one: beside its Video page
// (watched, or fine-tuned on the timeline), and the same page for a new video and for every later change. A text → shots, each filmed,
// drawn, words or the user's own, spoken by a person or a narrator (PlanBox.tsx, the AI) → people
// and props → pictures → the video, everything heard and seen before filming is paid for → filmed
// shots. The middle holds the shots, the side what is done with them or with the chosen one. Paid
// work starts only from the plan and "Suggest the change" (the price stands beside the button) and
// from the price question at the foot, whose sum is then the run's limit.
import { Split, useMediaQuery } from "../components/layout/Split";
import { NARROW_QUERY } from "../components/layout/StudioLayout";
import { useCallback, useEffect, useRef, useState, type DragEvent, type MutableRefObject, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { useOtherAi } from "../otherAi";
import { errorText, useStudioApi } from "./api";
import { ASSET_DRAG_TYPE, type AssetBoard, type AssetDrag } from "./AssetPanel";
import { onAiChanged } from "../aiLink";
import { detectBeats } from "../beats";
import { ANIMATIONS, AnimationFace, animationOf } from "./AnimationFace";
import { evenBeat, NARRATOR, adviseLater, animatedAs, asFilmed, canFilmAlone, cents, changeText, changeUsd, choosable, count, dollars, dramaApi, filmUsd, itemOf, kindOf, leftUsd, minutes, nameOfFile, newPerson, newPropId, nextStep, doubled, madeByVimmer, merged, propOf, usesOf, phrases, presented, seenAs, shotsWith, spare, speakerName, stageOf, stills, takeAdvise, takePlan, tipText, unchecked, withoutProp, type DramaChange, type DramaCharacter, type DramaFinished, type DramaItem, type DramaProp, type DramaScreen, type DramaScript, type DramaShot, type DramaStage, type DramaView, type Kind, type Much, type PlanRequest, type Series, type Tip, type VideoModel } from "./drama";
import { keepItems, keepText } from "./draft";
import { formatUsd } from "./format";
import type { AssetInfo } from "./types";
import { MusicList } from "./MusicList";
import { PlanBox } from "./PlanBox";
import { VersionsPage } from "./VersionsPage";
import { VideoStrip, type Watching } from "./VideoStrip";
import { VoiceSelect } from "./VoiceSelect";

type Props = {
  dir: string;
  /** The page of the editor that is in front. This one goes on, unseen, behind the others; over the
   *  video it shows what is still to be made. */
  page: EditorPage;
  /** The scene the timeline is at. */
  at: string | null;
  /** The video as it plays, while it is watched. */
  watch: Watching | null;
  /** Saves the editor's own changes, before the AI writes or the timeline is made. */
  beforeWork: () => Promise<void>;
  /** The script was written: the project has its title now. */
  onWritten: (title: string) => Promise<void>;
  /** The timeline file was made anew. */
  onBuilt: () => Promise<void>;
  /** Shows a page; the timeline is made anew first when `build`. */
  onPage: (page: EditorPage, build: boolean) => Promise<void>;
  /** Whether there are shots, so something to watch. */
  onReady: (ready: boolean) => void;
  /** Shows another project (a version of this one). */
  onOpen: (dir: string) => void;
  /** Files were added to the project. */
  onFiles: () => void;
  /** The project's files, on the left. */
  sidebar: (board: AssetBoard) => ReactNode;
  /** Saves what was changed by hand; false when it could not be. */
  flush: MutableRefObject<(() => Promise<boolean>) | null>;
  /** Goes to a page, with what changed since. */
  go: MutableRefObject<((page: EditorPage) => void) | null>;
  /** URL of a public-relative file (a voice's sample). */
  audioUrl: (path: string) => string;
};
/** The storyboard, the video to watch, and the same video with its timeline (Fine-tune). */
export type EditorPage = "drama" | "video" | "timeline";
/** `usd`: the price; `spare`: what drawing wrong ones again may add to it. */
type Ask = { stage: DramaStage; usd: number; spare: number; count: number; again?: string; only?: string[]; what: string };
type Busy = "write" | "save" | "open" | "change";
/** The look of what is only in the user's picture (drama_shots.py). */
const AS_GIVEN = "As in the picture";
/** As in drama_shots.py. */
const MAX_PROPS = 24;
const PICTURE = /\.(png|jpe?g|webp)$/i;
const SONG = /\.(mp3|wav|m4a|aac|flac|ogg)$/i;
const CLIP = /\.(mp4|mov|m4v|webm)$/i;
const SEEN: { see: Kind; label: string; short: string }[] = [
  { see: "film", label: "Filmed by AI", short: "Film" },
  { see: "present", label: "Presenter", short: "Presenter" },
  { see: "draw", label: "Drawn picture", short: "Picture" },
  { see: "own", label: "My photo or clip", short: "Yours" },
  { see: "text", label: "Text", short: "Text" },
  { see: "animate", label: "Animation", short: "Animation" },
];
const MUCH: { much: Much; label: string }[] = [
  { much: "none", label: "None" },
  { much: "key", label: "Key shots" },
  { much: "all", label: "All it can" },
];

/** The fal.ai account's key: asked for once, kept in the system keychain. */
const FalKey = ({ saved, onSaved }: { saved: boolean | null; onSaved: (saved: boolean) => void }) => {
  const [key, setKey] = useState("");
  const [open, setOpen] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const save = async (value: string) => {
    setError(null);
    try {
      onSaved(await dramaApi.setKey(value));
      setKey("");
      setOpen(false);
    } catch (e) {
      setError(errorText(e));
    }
  };
  if (saved === null) return null;
  if (saved && !open) {
    return (
      <div className="st-row small-text">
        <span className="dim" data-drama-key="saved">Your fal.ai key is saved.</span>
        <button type="button" className="btn small ghost" onClick={() => setOpen(true)}>Change…</button>
      </div>
    );
  }
  return (
    <label className="field" data-drama-key={saved ? "change" : "missing"}>
      <span className="field-label">
        fal.ai key <span className="dim">Pictures and shots are paid from this account. Get a key at fal.ai/dashboard/keys</span>
      </span>
      <div className="media-input">
        <input type="password" autoComplete="off" value={key} placeholder="Paste the key here" onChange={(e) => setKey(e.target.value)} />
        <button type="button" className="btn small" disabled={!key.trim()} onClick={() => void save(key)}>Save</button>
        {saved && <button type="button" className="btn small ghost" onClick={() => void save("")}>Remove</button>}
      </div>
      {error && <span className="small-text prefs-hint">{error}</span>}
    </label>
  );
};

const STATE: Record<DramaItem["state"], string> = { none: "Not made", done: "Filmed", sent: "In progress", unclear: "Unclear", failed: "Failed", refused: "Refused", old: "Out of date" };

const Messages = ({ error, notice }: { error: string | null; notice: string | null }) => (
  <>
    {error && <div className="st-result bad" role="alert" style={{ whiteSpace: "pre-wrap" }}><div>{error}</div></div>}
    {notice && <div className="st-result" role="status"><div>{notice}</div></div>}
  </>
);

/** The project's files beside the storyboard; as wide as beside the timeline, and folded like there. */
const WithFiles = ({ files, children }: { files: ReactNode; children: ReactNode }) => {
  const narrow = useMediaQuery(NARROW_QUERY);
  return (
    <Split id={`sidebar${narrow ? "-narrow" : ""}`} direction="row" side="start" defaultSize={240} min={160} max={480} minRest={narrow ? 320 : 640} collapsible defaultCollapsed={narrow} label="Resize sidebar" reopenLabel="Show sidebar">
      <aside className="sidebar panel" aria-label="Project">{files}</aside>
      {children}
    </Split>
  );
};
/** The storyboard and its side panel, with a divider to drag between them. */
const Sides = ({ children }: { children: [ReactNode, ReactNode] }) => {
  const narrow = useMediaQuery(NARROW_QUERY);
  return (
    <Split id={`storyboard-side${narrow ? "-narrow" : ""}`} direction={narrow ? "column" : "row"} side="end" defaultSize={360} min={narrow ? 160 : 280} max={narrow ? 900 : 760} minRest={narrow ? 180 : 360} keep="pixels" label="Resize the side panel">
      {children}
    </Split>
  );
};

export const DramaPage = (p: Props) => {
  const api = useStudioApi();
  const other = useOtherAi();
  const { dir } = p;
  /** null: still being read; "new": no script yet. */
  const [view, setView] = useState<DramaView | "new" | null>(null);
  const [draft, setDraft] = useState<DramaScript | null>(null);
  const [hasKey, setHasKey] = useState<boolean | null>(null);
  const [request, setRequest] = useState<PlanRequest | null>(null);
  /** The shot whose panel is open; the people instead of the shots; the project's files. */
  const [picked, setPicked] = useState<string | null>(null);
  /** Vimmer's songs are listed under Music. */
  const [songs, setSongs] = useState(false);
  const [tab, setTab] = useState<"shots" | "people" | "versions">("shots");
  const people = tab === "people";
  /** The project's files, as the panel on the left read them. */
  const [assets, setAssets] = useState<AssetInfo[]>([]);
  /** The shot a file is being chosen for: which place of an animation, or over the picture. */
  const [choosing, setChoosing] = useState<{ shot: string; for: "over" | number } | null>(null);
  /** The file a shot or a person is being chosen for; the prop shots are being chosen for. */
  const [placing, setPlacing] = useState<{ file: string; as: "own" | "over" | "person" } | null>(null);
  const [propShots, setPropShots] = useState<string | null>(null);
  /** The animations to choose from are shown for this shot. */
  const [animating, setAnimating] = useState<string | null>(null);
  const [busy, setBusy] = useState<Busy | null>(null);
  const [running, setRunning] = useState(false);
  const [stopping, setStopping] = useState(false);
  const [ask, setAsk] = useState<Ask | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [version, setVersion] = useState(0);
  const [big, setBig] = useState<{ file: string; name: string } | null>(null);
  const [words, setWords] = useState("");
  const [plan, setPlan] = useState<DramaChange | null>(null);
  const [aiUsd, setAiUsd] = useState({ changeUsd: 0, checkUsd: 0, adviceUsd: 0 });
  /** The AI looks the storyboard over; why it could not; what planning is doing. */
  const [advising, setAdvising] = useState(false);
  const [noAdvice, setNoAdvice] = useState<string | null>(null);
  const [step, setStep] = useState("");
  /** The person or prop a picture is being chosen for. */
  const [picturing, setPicturing] = useState<string | null>(null);
  const [styleName, setStyleName] = useState<string | null>(null);
  /** The user's series; the name being given to a new one. */
  const [series, setSeries] = useState<Series[]>([]);
  const [seriesName, setSeriesName] = useState<string | null>(null);
  useEffect(() => void dramaApi.series().then(setSeries, () => undefined), []);
  const [check, setCheck] = useState(true);
  const [chosen, setChosen] = useState<string[] | null>(null);
  const [checking, setChecking] = useState(false);
  const alive = useRef(true);
  const look = useRef<() => Promise<void>>(null!);
  /** Counts what was shown and asked for: an answer older than what is shown is not shown. */
  const turn = useRef(0);
  const now = useRef(p);
  now.current = p;

  const show = useCallback((v: DramaView) => {
    if (!alive.current) return;
    turn.current += 1;
    setView(v);
    setDraft(v.drama);
    setPlan(null);
    setVersion((n) => n + 1);
    now.current.onReady(true);
  }, []);
  /** Reads the drama as it is on disk. Resolves to whether its script is being written. */
  const read = useCallback(async (): Promise<boolean> => {
    const v = await dramaApi.view(dir);
    if (!alive.current) return false;
    if (v.drama) {
      show(v);
      setRunning(!!v.running);
      setAdvising(!!v.advising);
      return false;
    }
    setView("new");
    now.current.onReady(false);
    return v.writing;
  }, [dir, show]);

  useEffect(() => {
    alive.current = true;
    let timer: number | undefined;
    const open = async (): Promise<void> => {
      try {
        const writing = await read();
        if (!alive.current) return;
        // Written for a page that was left meanwhile: this one waits for it.
        setBusy((b) => (writing ? "write" : b === "write" ? null : b));
        if (writing) timer = window.setTimeout(() => void open(), 2000);
        // Asked for on Home: it starts at once.
        const plan = takePlan(dir);
        if (!writing && takeAdvise(dir)) void look.current();
        if (plan && !writing) void write.current(plan).catch((e) => setError(errorText(e)));
      } catch (e) {
        if (alive.current) setError(errorText(e));
      }
    };
    void open();
    void dramaApi.keyState().then(setHasKey, (e) => (setHasKey(false), setError(errorText(e))));
    return () => {
      alive.current = false;
      window.clearTimeout(timer);
    };
  }, [read]);
  const chars = view && view !== "new" ? JSON.stringify(view.drama).length : 0;
  useEffect(() => void dramaApi.aiEstimate(chars).then(setAiUsd, () => undefined), [chars]);
  useEffect(() => {
    let off: (() => void) | undefined;
    let closed = false;
    void dramaApi
      .onEvents({
        planning: (d, message) => d === dir && setStep(message),
        progress: (d) => {
          if (d !== dir) return;
          const mine = (turn.current += 1);
          void dramaApi.view(d).then((v) => !closed && mine === turn.current && v.drama && show(v), () => undefined);
        },
        finished: (f: DramaFinished) => {
          if (f.dir !== dir) return;
          setRunning(false);
          setStopping(false);
          setChecking(false);
          if (f.view) show(f.view);
          const n = Object.keys(f.problems ?? {}).length;
          if (f.error) setError(f.error);
          else if (f.cancelled) setNotice("Stopped. What was already sent is still being made at fal.ai; the main button picks it up at no extra cost.");
          else if (n) setError(`${count(n, "item")} could not be made; the reason stands beside each. Everything else is kept.`);
          else if (f.checked !== undefined) setNotice(f.wrong ? `Checked ${count(f.checked, "item")}: ${f.wrong} with a problem, described beside each.` : `Checked ${count(f.checked, "item")}: no problems found.`);
          else if (f.keptEdits) setNotice("The video has them now. What you changed on the timeline is kept.");
          if (f.built) void now.current.onBuilt().catch((e) => setError(errorText(e)));
        },
      })
      .then((u) => (closed ? u() : (off = u)));
    return () => {
      closed = true;
      off?.();
    };
  }, [dir, show]);

  const attempt = async (what: Busy, work: () => Promise<void>): Promise<boolean> => {
    setBusy(what);
    setError(null);
    setNotice(null);
    try {
      await work();
      return true;
    } catch (e) {
      setError(errorText(e));
      return false;
    } finally {
      setBusy(null);
    }
  };

  const board = view && view !== "new" ? view : null;
  /** What the AI would change comes in while the storyboard is worked on: only that is taken over. */
  const advised = (v: DramaView) => alive.current && setView((b) => (b && b !== "new" ? { ...b, advice: v.advice } : b));
  const advise = async () => {
    setAdvising(true);
    setNoAdvice(null);
    try {
      await dramaApi.advise(dir);
      // As the storyboard is by now.
      const v = await dramaApi.view(dir);
      if (v.drama) advised(v);
    } catch (e) {
      if (alive.current) setNoAdvice(errorText(e));
    } finally {
      if (alive.current) setAdvising(false);
    }
  };
  look.current = advise;
  // Begun by a page that was left meanwhile: this one waits for it.
  const elsewhere = !!board?.advising;
  useEffect(() => {
    if (!elsewhere) return;
    const timer = window.setInterval(() => {
      void dramaApi.view(dir).then((v) => {
        if (!alive.current || !v.drama || v.advising) return;
        setView((b) => (b && b !== "new" ? { ...b, advice: v.advice, advising: false } : b));
        setAdvising(false);
      }, () => undefined);
    }, 3000);
    return () => window.clearInterval(timer);
  }, [elsewhere, dir]);
  const dirty = !!board && !!draft && JSON.stringify(board.drama) !== JSON.stringify(draft);
  const editing = useRef(false);
  editing.current = dirty;
  useEffect(() => {
    let off: (() => void) | undefined, closed = false;
    void onAiChanged(dir, () => {
      if (editing.current) return setNotice("Your AI changed this storyboard while you were changing it too. Discard shows its changes; saving keeps yours instead.");
      void read().then(() => now.current.onFiles(), (e) => alive.current && setError(errorText(e)));
    }).then((u) => (closed ? u() : (off = u)));
    return () => ((closed = true), off?.());
  }, [dir, read]);
  const write = useRef<(r: PlanRequest) => Promise<void>>(null!);
  write.current = async (r) => {
    setRequest(r);
    setStep("");
    setBusy("write");
    setError(null);
    try {
      await p.beforeWork();
      const v = await dramaApi.write({ ...r, dir });
      // The project keeps the text from here on.
      keepText("drama", "");
      keepText("drama-who", "");
      keepText("drama-remember", "");
      keepItems([]);
      if (!alive.current) return adviseLater(dir);
      show(v);
      await p.onWritten(v.drama.title);
      // The same page still: its folder had the title's name already.
      if (alive.current && takeAdvise(dir)) void advise();
    } finally {
      setBusy(null);
    }
  };
  const save = (next: DramaScript) => attempt("save", async () => show(await dramaApi.save(dir, next)));
  const saveDraft = async () => !dirty || !draft || running || busy !== null ? !dirty : save(draft);
  p.flush.current = saveDraft;
  useEffect(() => {
    const flush = p.flush;
    const go = p.go;
    return () => void ((flush.current = null), (go.current = null));
  }, [p.flush, p.go]);
  /** With a shot open, only that one is meant. */
  const propose = (n: number, wish = words) => attempt("change", async () => setPlan(await dramaApi.change(dir, n >= 0 ? `Change only shot ${n + 1}: ${wish}` : wish)));
  const follow = (t: Tip, drop: boolean) =>
    attempt("save", async () => {
      show(await dramaApi.tip(dir, t.id, drop));
      if (!drop) setNotice("Changed. “Undo last change” takes it back.");
    });
  const saveStyle = () =>
    attempt("open", async () => {
      await dramaApi.saveStyle(dir, styleName ?? "");
      setStyleName(null);
      setNotice("Saved. It is among the styles when you start a video.");
    });
  const keepSeries = (id: string | null, name: string) =>
    attempt("open", async () => {
      setSeries(await dramaApi.keepSeries(dir, id, name));
      await read();
      setSeriesName(null);
      setNotice(`Kept. Choose “${name}” under Series when you start its next video.`);
    });
  const accept = () =>
    attempt("save", async () => {
      if (!plan) return;
      if (plan.says) {
        show(await dramaApi.takeBack(dir, plan.drama));
        await p.onBuilt();
        await read();
        setNotice("The storyboard is as on the timeline now. “Undo last change” takes it back, on the timeline too.");
        return;
      }
      show(await dramaApi.save(dir, plan.drama));
      setWords("");
      setNotice("Changed. Use the button below to make what is out of date again, or “Undo last change” to go back.");
    });
  /** What was changed on the timeline, shown on the storyboard to agree to. */
  const fromTimeline = () =>
    attempt("open", async () => {
      if (!board) return;
      await p.beforeWork();
      if (!board.built) {
        await p.onPage("timeline", true);
        await read();
      }
      const got = await dramaApi.back(dir);
      setPicked(null);
      setPlan(got);
      await p.onPage("drama", false);
    });
  const undo = () => attempt("save", async () => (show(await dramaApi.undo(dir)), setNotice("Back to how it was before the last change.")));
  const checkAll = async () => {
    setError(null);
    setNotice(null);
    setRunning(true);
    setChecking(true);
    try {
      await dramaApi.check(dir);
    } catch (e) {
      setRunning(false);
      setChecking(false);
      setError(errorText(e));
    }
  };
  /** The price question's button: the only place pictures and shots are paid from. */
  const start = async () => {
    if (!ask) return;
    setAsk(null);
    setChosen(null);
    setError(null);
    setNotice(null);
    setRunning(true);
    try {
      await dramaApi.run({ dir, stage: ask.stage, limitUsd: cents(ask.usd + (check ? ask.spare : 0)), again: ask.again, only: ask.only, check });
    } catch (e) {
      setRunning(false);
      setError(errorText(e));
    }
  };
  const goTo = (page: EditorPage) => {
    if (page === "drama") return void p.onPage("drama", false);
    if (!board || busy !== null) return;
    void (async () => {
      const changed = dirty;
      if (changed && !(await saveDraft())) return void p.onPage("drama", false);
      // While something is made the files change under it: the last one is shown.
      const build = !running && (changed || !board.built);
      if (running && !board.timeline) {
        setNotice("There is something to watch when this run is finished.");
        return;
      }
      await attempt("open", async () => {
        await p.onPage(page, build);
        if (build) await read();
      });
    })();
  };
  p.go.current = goTo;
  /** The price question for these shots, on this page. */
  const askFilm = (only: DramaItem[] | null) => {
    if (!board) return;
    const items = only ?? board.items.filter((i) => i.kind === "shot" && i.state !== "done" && i.state !== "unclear");
    void p.onPage("drama", false);
    if (dirty || running || busy !== null || !hasKey) return;
    setAsk({ stage: "shots", usd: only ? filmUsd(board, only) : board.price.shots, spare: 0, count: items.length, only: only?.map((i) => i.id), what: `Film ${count(items.length, "shot")}` });
  };

  // A shot that plays stops when its page goes behind another.
  useEffect(() => {
    if (p.page !== "drama") document.querySelectorAll<HTMLVideoElement>(".drama-page video").forEach((v) => v.pause());
  }, [p.page]);

  // The chosen shot is always seen in the list, however it was chosen: on the strip, with ‹ ›, from
  // an advice or from the video.
  useEffect(() => {
    const card = picked && p.page === "drama" && tab === "shots" ? document.querySelector<HTMLElement>(`.sb-cards [data-drama-shot="${CSS.escape(picked)}"]`) : null;
    const list = card?.closest<HTMLElement>(".drama-main");
    if (!card || !list) return;
    const seen = list.getBoundingClientRect(), box = card.getBoundingClientRect();
    const top = list.querySelector(".sb-top")?.getBoundingClientRect().bottom ?? seen.top;
    if (box.top >= top && box.bottom <= seen.bottom) return;
    list.scrollTop += box.top - top - Math.max(12, (seen.bottom - top - box.height) / 2);
  }, [picked, p.page, tab]);

  // ⌘S saves what was changed by hand; Escape closes the large picture.
  const keys = useRef<(e: KeyboardEvent) => void>(() => undefined);
  keys.current = (e) => {
    if (p.page !== "drama") return;
    if (e.key === "Escape") (big ? setBig : setPicked)(null);
    if ((e.metaKey || e.ctrlKey) && !e.shiftKey && e.key.toLowerCase() === "s") {
      e.preventDefault();
      void saveDraft();
    }
  };
  useEffect(() => {
    const on = (e: KeyboardEvent) => keys.current(e);
    window.addEventListener("keydown", on);
    return () => window.removeEventListener("keydown", on);
  }, []);

  if (view === null) {
    return (
      <div className="drama-page" hidden={p.page !== "drama"} data-drama="opening">
        <Sides>
        <div className="drama-main"><Messages error={error} notice={null} />{!error && <p className="drama-opening dim" role="status"><span className="spinner" aria-hidden /> Opening the storyboard…</p>}</div>
        <aside className="drama-side" />
        </Sides>
      </div>
    );
  }

  if (!board || !draft) {
    const writing = busy === "write";
    return (
      <div className="drama-page empty" hidden={p.page !== "drama"} data-drama="start">
        <div className="drama-main">
          {writing ? (
            <div className="plan-wait" data-drama-writing role="status">
              <span className="spinner" aria-hidden />
              <h2 className="drama-title">Planning the video…</h2>
              <p data-drama-step>{step}</p>
              <p className="dim">{request?.follow ? "Your script becomes shots. This takes a few minutes." : "It decides what is seen in each shot and who speaks. This takes one to three minutes."} You can go back to your projects meanwhile.</p>
              <button type="button" className="btn ghost" onClick={() => void dramaApi.cancel()}>Stop</button>
            </div>
          ) : (
            <>
              <Messages error={error} notice={notice} />
              <PlanBox key={request?.material ?? ""} before={request} busy={busy !== null} onPlan={(r) => write.current(r)} />
            </>
          )}
        </div>
      </div>
    );
  }

  const next = nextStep(board);
  const url = (file: string) => api.fileUrl(`${dir}/${file}`, version);
  const edited = (id: string, part: Partial<DramaShot>): DramaScript => ({ ...draft, shots: draft.shots.map((s) => (s.id === id ? { ...s, ...part } : s)) });
  const change = (id: string, part: Partial<DramaShot>) => setDraft(edited(id, part));
  /** A choice, not a text: saved at once, so its price shows. */
  const choose = (id: string, part: Partial<DramaShot>) => void save(edited(id, part));
  const locked = running || busy !== null || !!plan;
  const made = board.items.filter((i) => i.state === "done").length;
  const props = draft.props ?? [];
  const chosenUsd = filmUsd(board, board.items.filter((i) => chosen?.includes(i.id)));
  const one = (i: DramaItem, what: string): Ask => ({ stage: stageOf(i), usd: filmUsd(board, [i]), spare: spare(stageOf(i), i.usd, true), count: 1, again: i.id, what });
  const waiting = stills(board);
  const filmable = draft.shots.some((s) => s.see === "film" || s.see === "draw");
  const sum = leftUsd(board);
  const avatar = board.avatars.find((a) => a.id === draft.avatar) ?? board.avatars[0];
  const avatarRate = avatar?.usdPerSecond ?? 0;
  const rate = board.models.find((m) => m.id === draft.model)?.usdPerSecond ?? 0;

  /** What the AI's look at an item found. */
  const found = (i: DramaItem | undefined) =>
    i?.state === "done" && i.check ? (
      <span className={`small-text ${i.check.ok === false ? "prefs-hint" : "dim"}`} data-drama-check={i.id} data-ok={String(i.check.ok)}>
        {i.check.ok === false ? `Check: ${i.check.why}` : i.check.ok ? "✓ Checked, no problems" : i.check.why}
      </span>
    ) : null;
  /** What a studio voice says in a shot, and saying it again. */
  const recording = (s: DramaShot): ReactNode => {
    const i = board.items.find((x) => x.shots?.includes(s.id));
    if (!i) return null;
    return (
      <>
        <span className={`small-text ${i.why ? "prefs-hint" : "dim"}`} data-drama-recording={i.state}>{i.why ?? (i.state === "done" ? "Recorded." : i.state === "old" ? "The words changed since they were recorded." : "Not recorded yet: a stand-in voice is heard.")}{(i.shots?.length ?? 0) > 1 ? ` It is one recording with ${count(i.shots!.length - 1, "other shot")}, so that it flows.` : ""}</span>
        {i.state !== "none" && i.state !== "sent" && !locked && !dirty && hasKey && <div className="st-row"><button type="button" className="btn small" data-drama-again={i.id} onClick={() => setAsk(one(i, "Record these lines again"))}>Record again · {dollars(cents(i.usd))}</button></div>}
      </>
    );
  };
  /** One item made by itself: anew, or a shot for the first time. */
  const again = (i: DramaItem | undefined, verb: "Draw" | "Film", of: string) =>
    i && (i.state !== "none" || canFilmAlone(board, i)) && i.state !== "sent" && !locked && !dirty && hasKey ? (
      <button type="button" className="btn small" data-drama-again={i.id} onClick={() => setAsk(one(i, `${verb} ${of}${i.state === "none" ? "" : " again"}`))}>
        {i.state === "none" ? `${verb} only this` : `${verb} again`} · {dollars(filmUsd(board, [i]))}
      </button>
    ) : null;
  const see = (file: string, name: string) => <img src={url(file)} alt={name} title="Click to see it large" className="st-drama-see" onClick={() => setBig({ file, name })} />;
  const lookBox = (of: DramaProp, name: string, onLook: (look: string) => void) => (
    <textarea rows={3} value={of.look} disabled={locked} maxLength={800} placeholder="What it looks like" aria-label={`Look of ${name}`} onChange={(e) => onLook(e.target.value)} />
  );
  /** A person or a prop with something else about it. */
  const withPart = (id: string, part: Partial<DramaProp>): DramaScript => ({ ...draft, characters: draft.characters.map((x) => (x.id === id ? { ...x, ...part } : x)), props: props.map((x) => (x.id === id ? { ...x, ...part } : x)) });
  const lookLike = async (of: DramaProp, file: string) => {
    setPicturing(null);
    await save(withPart(of.id, { image: file, ...(props.some((x) => x.id === of.id) ? { phone: await isPhone(file) } : {}) }));
  };
  const unpicture = (of: DramaProp) => {
    const next = withPart(of.id, { image: "", phone: false, ...(of.look === AS_GIVEN ? { look: "" } : {}) });
    // Nothing says yet what to draw: that is written first.
    if (of.look !== AS_GIVEN) return save(next);
    setDraft(next);
    setNotice(`Write what ${of.name || "it"} looks like, then save.`);
  };
  /** Whether a picture has a phone's shape: taller than 16:9. */
  const isPhone = (file: string) =>
    new Promise<boolean>((done) => {
      const img = new Image();
      img.onload = () => done(img.naturalHeight > img.naturalWidth * 1.8);
      img.onerror = () => done(false);
      img.src = url(file);
    });
  /** The user's own files under Assets; what a storyboard shows but nobody listed comes along. */
  const mine = assets.filter((a) => !madeByVimmer(a.path));
  const isPicture = (a: { kind: string; path: string }) => a.kind === "image" && PICTURE.test(a.path);
  /** The user's files to choose from. They come in at one place only: under Assets. */
  const filesToChoose = (label: string, now: string | undefined, onPick: (path: string) => void, clips = false) => {
    const some = mine.filter((a) => isPicture(a) || (clips && a.kind === "video"));
    return (
      <>
        {some.length > 0 && (
          <ul className="sb-files" aria-label={label}>
            {some.map((a) => <li key={a.path}><button type="button" aria-pressed={now === a.path} aria-label={a.name} title={a.name} disabled={locked} data-drama-file={a.path} onClick={() => now !== a.path && onPick(a.path)}>{thumb({ file: a.path, kind: a.kind })}</button></li>)}
          </ul>
        )}
        <span className="dim small-text">{some.length ? "Another one: “Add files…” under Assets, on the left." : "Nothing here yet. Use “Add files…” under Assets, on the left."}</span>
      </>
    );
  };
  const thumb = (f: { file: string; kind: string }) => (f.kind === "video" ? <video src={`${url(f.file)}#t=1`} muted preload="metadata" playsInline /> : <img src={url(f.file)} alt="" />);
  const pictureChoice = (of: DramaProp, name: string) => (
    <div className="field" data-drama-picture-choice={of.id}>
      <span className="small-text dim">{props.some((x) => x.id === of.id) ? "The thing alone, or a phone screenshot." : "One person, from the front, with the face and clothes clearly seen."}</span>
      {filesToChoose(`Pictures for ${name}`, of.image, (f) => void lookLike(of, f))}
      <div className="st-row"><button type="button" className="btn small ghost" onClick={() => setPicturing(null)}>Cancel</button></div>
    </div>
  );
  /** Takes a picture or clip dropped on it from Assets. */
  const takes = (onFile: (a: AssetDrag) => void, clips = false) => ({
    onDragOver: (e: DragEvent) => {
      if (!e.dataTransfer.types.includes(ASSET_DRAG_TYPE) || locked) return;
      e.preventDefault();
      e.dataTransfer.dropEffect = "copy" as const;
      e.currentTarget.classList.add("drop-here");
    },
    onDragLeave: (e: DragEvent) => !e.currentTarget.contains(e.relatedTarget as Node | null) && e.currentTarget.classList.remove("drop-here"),
    onDrop: (e: DragEvent) => {
      e.currentTarget.classList.remove("drop-here");
      const raw = e.dataTransfer.getData(ASSET_DRAG_TYPE);
      if (!raw || locked) return;
      e.preventDefault();
      e.stopPropagation();
      const a = JSON.parse(raw) as AssetDrag;
      if (isPicture(a) || (clips && a.kind === "video")) onFile(a);
      else setNotice(clips ? "Only pictures and clips can be seen in a shot." : "Only a picture can be used here.");
    },
  });
  const showPeople = (id: string) => {
    setPicked(null);
    setTab("people");
    window.setTimeout(() => document.querySelector(`[data-drama-reference="${CSS.escape(id)}"]`)?.scrollIntoView({ block: "center" }), 60);
  };
  /** A picture under Assets becomes a prop, named after its file; never twice. */
  const asProp = async (file: string) => {
    const had = propOf(draft, file);
    if (had) return void (showPeople(had.id), setNotice(`This picture is the prop “${had.name}” already.`));
    const x: DramaProp = { id: newPropId(props), name: nameOfFile(file) || "My picture", look: "", image: file, phone: await isPhone(file) };
    if (!(await save({ ...draft, props: [...props, x] }))) return;
    showPeople(x.id);
    setPropShots(x.id);
    setNotice(`“${x.name}” is a prop now. Choose the shots it is in.`);
  };
  const asPerson = async (file: string, id: string | null) => {
    setPlacing(null);
    const who = id ? null : newPerson(draft.characters, draft.language);
    const next = who ? { ...draft, characters: [...draft.characters, { ...who, name: nameOfFile(file) || who.name, look: AS_GIVEN, image: file }] } : withPart(id!, { image: file });
    if (await save(next)) (showPeople(id ?? who!.id), setNotice(who ? "Added. Give them a name and a voice; then choose them under “Who speaks” of a shot." : null));
  };
  const intoShot = async (file: string, as: "own" | "over", id: string) => {
    setPlacing(null);
    const s = draft.shots.find((x) => x.id === id)!;
    const n = draft.shots.indexOf(s) + 1;
    const had = s.screens?.length ?? 0;
    const phone = !CLIP.test(file) && (await isPhone(file));
    const part: Partial<DramaShot> = as === "own" ? { ...seenAs("own"), own: file, from: 0, phone } : { screens: [...(s.screens ?? []), { file, at: phrases(s.line)[had] ?? "", phone }] };
    if (!(await save(edited(id, part)))) return;
    setTab("shots");
    setPicked(id);
    setNotice(as === "own" ? `Shot ${n} shows it now. “Undo last change” takes it back.` : `It lies over shot ${n} now. When it appears stands under “More” of the shot.`);
  };
  /** Shots something can be laid over. */
  const canLie = (s: DramaShot) => (s.see === "film" || s.see === "draw") && (s.screens?.length ?? 0) < 4;
  const shotChips = (label: string, can: (s: DramaShot) => boolean, on: (s: DramaShot) => boolean, onPick: (s: DramaShot) => void) => (
    <div className="st-row sb-chips" role="group" aria-label={label}>
      {draft.shots.map((s, n) => <button key={s.id} type="button" className={`st-chip${on(s) ? " active" : ""}`} aria-pressed={on(s)} aria-label={`Shot ${n + 1}`} title={s.about || s.line} disabled={locked || !can(s)} data-drama-chip={s.id} onClick={() => onPick(s)}>{n + 1}</button>)}
    </div>
  );
  /** What can be done with a file under Assets, there. */
  const assetActions = (a: AssetInfo): ReactNode => {
    const picture = isPicture(a);
    if (a.kind === "audio" && SONG.test(a.path)) return draft.music?.file === a.path ? null : <div className="st-actions"><button type="button" className="btn small primary" disabled={locked || dirty} data-asset-song onClick={() => void playSong(a.path)}>Use as the music</button></div>;
    if (!picture && a.kind !== "video") return null;
    const now = placing?.file === a.path ? placing.as : null;
    const shot = draft.shots.find((s) => s.id === picked);
    const n = shot ? draft.shots.indexOf(shot) + 1 : 0;
    const place = (as: "own" | "over") => (shot && (as === "own" || canLie(shot)) ? void intoShot(a.path, as, shot.id) : setPlacing(now === as ? null : { file: a.path, as }));
    const prop = propOf(draft, a.path);
    return (
      <div className="st-asset-does" data-asset-does>
        {picture && <button type="button" className="btn small" disabled={locked || (!prop && props.length >= MAX_PROPS)} title={!prop && props.length >= MAX_PROPS ? `A video has at most ${MAX_PROPS} props` : undefined} data-asset-prop onClick={() => void asProp(a.path)}>{prop ? "Show the prop" : "Use as a prop"}</button>}
        {picture && <button type="button" className="btn small" disabled={locked} aria-expanded={now === "person"} data-asset-person onClick={() => (draft.characters.length ? setPlacing(now === "person" ? null : { file: a.path, as: "person" }) : void asPerson(a.path, null))}>Use as a person{draft.characters.length ? "…" : ""}</button>}
        {now === "person" && (
          <div className="st-row sb-chips" role="group" aria-label="Who looks like this">
            {draft.characters.map((c) => <button key={c.id} type="button" className={`st-chip${c.image === a.path ? " active" : ""}`} disabled={locked} data-asset-who={c.id} onClick={() => void asPerson(a.path, c.id)}>{c.name}</button>)}
            {draft.characters.length < 8 && <button type="button" className="st-chip" disabled={locked} data-asset-who="new" onClick={() => void asPerson(a.path, null)}>Somebody new</button>}
          </div>
        )}
        <button type="button" className="btn small" disabled={locked} aria-expanded={now === "own"} data-asset-shot onClick={() => place("own")}>{shot ? `Put in shot ${n}` : "Put in a shot…"}</button>
        {now === "own" && <>{shotChips("Shot to put it in", () => true, (s) => s.see === "own" && s.own === a.path, (s) => void intoShot(a.path, "own", s.id))}<span className="dim small-text">The shot shows it instead of what is there now.</span></>}
        {picture && draft.shots.some(canLie) && <button type="button" className="btn small" disabled={locked} aria-expanded={now === "over"} data-asset-over onClick={() => place("over")}>{shot && canLie(shot) ? `Lay over shot ${n}` : "Lay over a shot…"}</button>}
        {now === "over" && <>{shotChips("Shot to lay it over", canLie, (s) => !!s.screens?.some((x) => x.file === a.path), (s) => void intoShot(a.path, "over", s.id))}<span className="dim small-text">Large, on top of a drawn or filmed shot: small words stay readable.</span></>}
      </div>
    );
  };
  const playSong = (song: string | (() => Promise<string>)) =>
    attempt("open", async () => {
      const file = typeof song === "string" ? song : await song();
      if (typeof song !== "string") p.onFiles();
      // Without clear beats it only plays.
      const b = await detectBeats(file).catch(() => null);
      const sure = b && !("error" in b) && !b.low_confidence && b.bpm > 0;
      show(await dramaApi.save(dir, { ...board.drama, music: { file, ...(sure ? evenBeat(b) : { bpm: 0, offset_ms: 0 }), seconds: b && !("error" in b) ? b.duration_ms / 1000 : 0 } }));
    });
  /** One character or prop: its picture, its description, and making it again. */
  const reference = (i: DramaItem | undefined, name: string, head: ReactNode, of: DramaProp, onLook: (look: string) => void, more?: ReactNode, remove?: ReactNode) => (
    <figure key={of.id} data-drama-reference={of.id} data-state={i?.state ?? "none"} data-phone={of.phone || undefined} {...takes((a) => void lookLike(of, a.path))}>
      {i?.file ?? of.image ? see((i?.file ?? of.image)!, name) : <div className="st-drama-blank">{i?.state === "sent" ? "Drawing…" : i ? "No picture yet" : "Only heard"}</div>}
      <figcaption>
        {head}
        {of.about && !of.image && <span className="small-text" data-drama-cast-about={of.id}>{of.about}</span>}
        {of.image ? (
          <span className="small-text dim" data-drama-own-picture={of.id}>Your picture</span>
        ) : of.about ? (
          <details><summary className="dim">Description for the picture AI</summary>{lookBox(of, name, onLook)}</details>
        ) : (
          lookBox(of, name, onLook)
        )}
        {i?.state === "old" && <span className="small-text prefs-hint">{STATE.old}</span>}
        {i?.why && <span className="small-text prefs-hint">{i.why}</span>}
        {found(i)}
        {more}
        {picturing === of.id ? pictureChoice(of, name) : (
          <div className="st-row cast-does">
            <button type="button" className="btn small" disabled={locked || dirty} data-drama-picture={of.id} onClick={() => setPicturing(of.id)}>{of.image ? "Another picture…" : "Use my picture…"}</button>
            {of.image && <button type="button" className="btn small ghost" disabled={locked || dirty} data-drama-drawn={of.id} onClick={() => void unpicture(of)}>Have it drawn</button>}
            {remove}
          </div>
        )}
        {!i?.own && again(i, "Draw", name)}
      </figcaption>
    </figure>
  );
  const planned = plan ? changeText(board.drama, plan.drama, plan.changes) : [];

  /** What a shot looks like now: its clip or picture, or what stands for it. */
  const face = (s: DramaShot, large = false): ReactNode => {
    const shot = itemOf(board, s.id);
    const picture = itemOf(board, `picture-${s.id}`);
    if (s.see === "text") return <div className="sb-words"><b>{s.big}</b>{s.points.map((x) => <span key={x}>{x}</span>)}</div>;
    if (s.see === "animate") return <AnimationFace shot={s} language={draft.language} format={draft.format} moving={large && p.page === "drama"} url={url} builtIn={p.audioUrl} />;
    if (s.see === "own") {
      if (!s.own) return <div className="sb-blank">Choose a file</div>;
      return CLIP.test(s.own) ? <video src={url(s.own) + (s.from ? `#t=${s.from}` : "")} controls={large} muted={!large} preload="metadata" playsInline /> : <img src={url(s.own)} alt="Your picture" className={s.phone ? "phone" : undefined} />;
    }
    if (large && shot?.file) return <video src={url(shot.file)} poster={picture?.file ? url(picture.file) : undefined} controls preload="metadata" playsInline />;
    if (picture?.file) return large ? see(picture.file, "The shot") : <img src={url(picture.file)} alt="" />;
    if (shot?.file) return <video src={url(shot.file)} muted preload="metadata" playsInline />;
    return <div className="sb-blank">{picture?.state === "sent" ? "Drawing…" : "No picture yet"}</div>;
  };
  /** A shot's state in a word; what is still a picture, though it is to be filmed, says so. */
  const tag = (s: DramaShot): { text: string; tone: "" | "ok" | "bad" } => {
    const shot = itemOf(board, s.id);
    const picture = itemOf(board, `picture-${s.id}`);
    const at = shot && shot.state !== "none" ? shot : picture;
    if (!at) return { text: s.see === "own" && !s.own ? "No file" : "Ready", tone: s.see === "own" && !s.own ? "bad" : "ok" };
    if (shot?.why ?? picture?.why) return { text: STATE[at.state], tone: "bad" };
    if (at.state === "done" && at.check?.ok === false) return { text: "Problem", tone: "bad" };
    return at.state === "done" ? { text: at.kind === "shot" ? "Filmed" : shot ? "Not filmed" : "Drawn", tone: shot && at.kind !== "shot" ? "" : "ok" } : { text: STATE[at.state], tone: "" };
  };

  const at = draft.shots.findIndex((s) => s.id === picked);
  const open = at >= 0 ? draft.shots[at] : null;
  /** The words box: for the whole video, or for the open shot. */
  const wordsBox = (
    <div className="st-drama-change" data-drama-change>
      <label className="field">
        <span className="field-label">{open ? "Say what to change in this shot" : "Say what to change"}</span>
        <textarea rows={open ? 2 : 4} value={words} maxLength={2000} disabled={locked || dirty} placeholder={open ? "For example: closer, and she smiles" : "For example: make it funnier; shot 6 is too long; let the narrator say the offers again at the end"} data-drama-words onChange={(e) => setWords(e.target.value)} />
      </label>
      <span className="dim small-text">{dirty ? "Save or discard your changes first." : `${other ? `${other.model} makes the change` : `About ${formatUsd(aiUsd.changeUsd)} of Claude credit each`}. You see what changes before anything is saved.`}</span>
      <div className="st-row">
        <button type="button" className="btn small" disabled={locked || dirty || !words.trim()} data-drama-propose onClick={() => void propose(at)}>{busy === "change" ? "Working on it…" : "Suggest the change"}</button>
        {busy === "change" && <button type="button" className="btn small ghost" onClick={() => void dramaApi.cancel()}>Stop</button>}
        {board.canUndo && <button type="button" className="btn small ghost" disabled={locked || dirty} data-drama-undo onClick={() => void undo()}>Undo last change</button>}
      </div>
      {plan && (
        <div className="st-result" data-drama-plan>
          <div>
            <b style={{ whiteSpace: "pre-wrap" }}>{plan.says ? (plan.says.length ? "From the timeline to the cards" : plan.stays?.length ? "What you changed on the timeline has no place on a card" : "The cards are as on the timeline already") : plan.answer}</b>
            {plan.says ? plan.says.map((x) => <div key={x}>{x}</div>) : planned.map((x) => <div key={x}>{x}</div>)}
            {!!plan.stays?.length && (
              <div className="small-text dim" data-back-stays>
                <b>Stays on the timeline only</b>
                {plan.stays.map((x, n) => <div key={n}>{x}</div>)}
              </div>
            )}
            {!plan.says && plan.drama.shots.map((s, n) => {
              const was = board.drama.shots.find((x) => x.id === s.id);
              if (![...plan.changes.changed, ...plan.changes.added].includes(s.id)) return null;
              return (
                <div key={s.id} className="small-text st-drama-diff">
                  <b>Shot {n + 1}{was ? "" : " (new)"}</b> {(!was || kindOf(was) !== kindOf(s)) && `${SEEN.find((x) => x.see === kindOf(s))?.label}. `}{s.about}{s.line && <> {speakerName(plan.drama, s)}: “{s.line}”{was && was.line !== s.line && <span className="dim"> (was “{was.line}”)</span>}</>} {s.seconds} s{was && was.seconds !== s.seconds && <span className="dim"> (was {was.seconds} s)</span>}
                </div>
              );
            })}
            {(!plan.says || planned.length > 0) && <div className="small-text dim" data-drama-plan-usd>{changeUsd(board, plan) > 0 ? `Making it adds ${dollars(changeUsd(board, plan))}. You are asked again before that.` : "It adds nothing to pay."}</div>}
            <div className="st-row" style={{ marginTop: 8 }}>
              {planned.length > 0 && <button type="button" className="btn small primary" disabled={busy !== null} data-drama-accept onClick={() => void accept()}>Make the change</button>}
              <button type="button" className="btn small ghost" disabled={busy !== null} data-drama-refuse onClick={() => setPlan(null)}>{planned.length > 0 ? "Keep as it was" : "Close"}</button>
            </div>
          </div>
        </div>
      )}
    </div>
  );

  /** What Vimmer would change, before anybody asks. */
  const tips = board.advice?.tips ?? [];
  const advicePanel = (
    <section className="sb-advice" data-drama-advice={tips.length} aria-label="What Vimmer would change">
      <h3>What Vimmer would change</h3>
      {board.advice?.good && <p data-drama-good><span className="ok" aria-hidden>✓</span> {board.advice.good}</p>}
      {tips.map((t) => (
        <div key={t.id} className="sb-tip" data-drama-tip={t.id}>
          <p>{tipText(board.drama, t.text)}</p>
          <div className="st-row">
            <button type="button" className="btn small" disabled={locked || dirty} data-drama-tip-do onClick={() => void (t.usd === null ? propose(-1, t.words ?? "") : follow(t, false))}>
              Change it{t.usd === null ? (other ? "" : ` · about ${formatUsd(aiUsd.changeUsd)}`) : Math.abs(t.usd) >= 0.01 ? ` · ${dollars(Math.abs(t.usd))} ${t.usd < 0 ? "less" : "more"} to pay` : ""}
            </button>
            {t.shots.length > 0 && <button type="button" className="btn small ghost" onClick={() => setPicked(t.shots[0])}>Show</button>}
            <button type="button" className="btn small ghost" disabled={locked || dirty} data-drama-tip-drop onClick={() => void follow(t, true)}>Keep it</button>
          </div>
        </div>
      ))}
      {advising ? (
        <p className="dim small-text" role="status" data-drama-advising><span className="spinner" aria-hidden /> Looking it over: the opening, the point, what is not worth filming…</p>
      ) : (
        <>
          {noAdvice && <p className="small-text prefs-hint">It could not be looked over: {noAdvice}</p>}
          {!tips.length && board.advice?.looked && <p className="dim small-text">Nothing else to change.</p>}
          <button type="button" className="btn small ghost" disabled={locked || dirty} data-drama-advise onClick={() => void advise()}>{board.advice?.looked ? "Look it over again" : "Look it over"}{other ? "" : ` · about ${formatUsd(aiUsd.adviceUsd)}`}</button>
        </>
      )}
    </section>
  );
  /** The shot becomes a presenter's: at once when there are words, else once they are written. */
  const present = (s: DramaShot) => {
    const next = presented(draft, s.id);
    if (s.line) void save(next);
    else setDraft(next);
  };
  const animate = (s: DramaShot, id: string, choosing = false) => {
    const a = animationOf(id)!;
    setAnimating(choosing ? s.id : null);
    choose(s.id, animatedAs(s, id, a.texts.length, a.pictures.length));
  };
  const animationFields = (s: DramaShot) => {
    const a = animationOf(s.animation);
    const set = (n: number, v: string) => change(s.id, { texts: a!.texts.map((_, k) => (k === n ? v : s.texts?.[k] ?? "")) });
    const capital = (t: string) => t.charAt(0).toUpperCase() + t.slice(1);
    return (
      <>
        <div className="st-row">
          <b>{a?.name}</b>
          <span className="spacer" />
          <button type="button" className="btn small" disabled={locked} aria-expanded={animating === s.id} data-drama-animations onClick={() => setAnimating(animating === s.id ? null : s.id)}>{animating === s.id ? "Close" : "Another animation…"}</button>
        </div>
        {animating === s.id ? (
          <ul className="sb-animations" aria-label="Animations">
            {ANIMATIONS.map((x) => (
              <li key={x.id}>
                <button type="button" aria-pressed={x.id === s.animation} disabled={locked} title={x.what} data-drama-animation={x.id} onClick={() => animate(s, x.id)}>
                  <AnimationFace shot={{ animation: x.id, texts: [], pics: [], caps: false }} language={draft.language} format="landscape" url={url} builtIn={p.audioUrl} />
                  <span>{x.name}</span>
                </button>
              </li>
            ))}
          </ul>
        ) : a && (
          <>
            <span className="dim small-text">{a.what}</span>
            {a.texts.map((t, n) => (
              <label key={t.id} className="field">
                <span className="field-label">{capital(t.what)}</span>
                <input value={s.texts?.[n] ?? ""} maxLength={120} disabled={locked} data-drama-animation-text={n} onChange={(e) => set(n, e.target.value)} />
              </label>
            ))}
            {a.texts.length > 0 && <span className="dim small-text">Put *stars* around the words to mark. A space lets the next words come up after the others.</span>}
            {a.pictures.map((t, n) => (
              <div key={t.id} className="field">
                <span className="field-label">Picture: {t.what}</span>
                <div className="st-row">
                  {s.pics?.[n] ? <><img className="sb-pic" src={url(s.pics[n])} alt="Your picture" /><button type="button" className="btn small ghost" disabled={locked} onClick={() => choose(s.id, { pics: s.pics!.map((x, k) => (k === n ? "" : x)) })}>Take it out</button></> : <span className="dim small-text">One that comes with it</span>}
                  <button type="button" className="btn small" disabled={locked} aria-expanded={choosing?.shot === s.id && choosing.for === n} data-drama-animation-picture={n} onClick={() => setChoosing(choosing?.shot === s.id && choosing.for === n ? null : { shot: s.id, for: n })}>{s.pics?.[n] ? "Another…" : "Use my picture…"}</button>
                </div>
                {choosing?.shot === s.id && choosing.for === n && filesToChoose(`Pictures for ${t.what}`, s.pics?.[n], (f) => (setChoosing(null), choose(s.id, { pics: s.pics!.map((x, k) => (k === n ? f : x)) })))}
              </div>
            ))}
            {a.caps && <label className="small-text"><input type="checkbox" checked={!!s.caps} disabled={locked} data-drama-caps onChange={(e) => choose(s.id, { caps: e.target.checked })} /> The people in it wear graduation caps</label>}
          </>
        )}
      </>
    );
  };
  const shotPanel = (s: DramaShot) => {
    const shot = itemOf(board, s.id);
    const picture = itemOf(board, `picture-${s.id}`);
    const why = shot?.why ?? picture?.why;
    const drawn = s.see === "film" || s.see === "draw";
    const price: Record<Kind, string> = { present: `speaks to the viewer, about ${dollars(cents(avatarRate * Math.max(2, s.line ? Math.ceil(board.lengths[s.id] ?? s.seconds) : 5) + 0.08))}`, film: `about ${dollars(cents(rate * s.seconds + 0.08))}`, draw: "moves slowly, $0.08", own: "free", text: "free", animate: "moves with the words, free" };
    const least = s.see === "film" ? (draft.model === "kling" ? 3 : 4) : 1;
    return (
      <div className="sb-shot" data-drama-open-shot={s.id}>
        <div className="st-row">
          <b>Shot {at + 1}</b>
          <span className="spacer" />
          <button type="button" className="btn small ghost" disabled={at === 0} aria-label="Previous shot" onClick={() => setPicked(draft.shots[at - 1].id)}>‹</button>
          <button type="button" className="btn small ghost" disabled={at === draft.shots.length - 1} aria-label="Next shot" onClick={() => setPicked(draft.shots[at + 1].id)}>›</button>
          <button type="button" className="btn small ghost" data-drama-close onClick={() => setPicked(null)}>All shots</button>
        </div>
        <div className={`sb-face large ${draft.format}`} {...takes((a) => void intoShot(a.path, "own", s.id), true)}>{face(s, true)}</div>
        {why && <span className="small-text prefs-hint">{why}</span>}
        {found(shot?.state === "done" ? shot : picture)}
        {(shot?.state === "old" || picture?.state === "old") && <span className="small-text prefs-hint">Changed since it was made. Make it again when you are ready.</span>}
        <div className="st-row">{again(picture, "Draw", `the picture of shot ${at + 1}`)}{again(shot, "Film", `shot ${at + 1}`)}</div>
        <div className="field">
          <span className="field-label">What we see</span>
          <div className="sb-options">
            {SEEN.map((x) => (
              <button key={x.see} type="button" className={`sb-option ${x.see}`} aria-pressed={kindOf(s) === x.see} disabled={locked} data-drama-see={x.see} onClick={() => kindOf(s) !== x.see && (x.see === "present" ? present(s) : x.see === "animate" ? animate(s, animationOf(s.animation) ? s.animation! : "awake", true) : choose(s.id, seenAs(x.see)))}>
                {x.label}<small>{price[x.see]}</small>
              </button>
            ))}
          </div>
        </div>
        {s.see === "own" && (
          <>
            {filesToChoose("Your files", s.own, (f) => choose(s.id, { own: f, from: 0, phone: false }), true)}
            <div className="st-row">
              {s.own && !CLIP.test(s.own) && <label className="small-text"><input type="checkbox" checked={s.phone} disabled={locked} data-drama-phone onChange={(e) => choose(s.id, { phone: e.target.checked })} /> In a phone frame</label>}
            </div>
            {CLIP.test(s.own) && <label className="field"><span className="field-label">Starts at second <span className="dim">Of your clip</span></span><input type="number" min={0} step={0.5} value={s.from ?? 0} disabled={locked} data-drama-from onChange={(e) => change(s.id, { from: Number(e.target.value) })} /></label>}
          </>
        )}
        {s.see === "animate" && animationFields(s)}
        {s.see === "text" && (
          <>
            <label className="field"><span className="field-label">Large words</span><textarea rows={3} value={s.big} disabled={locked} maxLength={80} data-drama-big-words onChange={(e) => change(s.id, { big: e.target.value })} /></label>
            <label className="field"><span className="field-label">Points <span className="dim">One on each line, at most five</span></span><textarea rows={3} value={s.points.join("\n")} disabled={locked} data-drama-points onChange={(e) => change(s.id, { points: e.target.value ? e.target.value.split("\n").slice(0, 5).map((x) => x.slice(0, 40)) : [] })} /></label>
          </>
        )}
        <div className="field">
          <span className="field-label">Who speaks</span>
          <div className="st-row">
            {[...draft.characters.map((c) => ({ id: c.id, name: c.name })), ...(kindOf(s) === "present" ? [] : [{ id: NARRATOR, name: "Narrator" }, { id: "", name: "Nobody" }])].map((x) => (
              <button key={x.id} type="button" className={`st-chip${s.speaker === x.id ? " active" : ""}`} aria-pressed={s.speaker === x.id} disabled={locked} data-drama-speaker={x.id || "nobody"}
                onClick={() => s.speaker !== x.id && (x.id && !s.line ? change(s.id, { speaker: x.id }) : choose(s.id, x.id ? { speaker: x.id } : { speaker: "", line: "" }))}>{x.name}</button>
            ))}
          </div>
        </div>
        {s.speaker && <label className="field"><span className="field-label">Words</span><textarea rows={3} value={s.line} disabled={locked} maxLength={kindOf(s) === "film" && s.speaker !== NARRATOR ? 120 : 300} aria-label={`Line of shot ${at + 1}`} data-drama-line={s.id} onChange={(e) => change(s.id, { line: e.target.value })} /></label>}
        {s.see === "animate" && s.speaker && animationOf(s.animation)?.say && <span className="dim small-text" data-drama-say>It moves best with: {animationOf(s.animation)!.say}</span>}
        {recording(s)}
        {kindOf(s) === "present" && <span className="dim small-text" data-drama-present-note>{s.line ? "Spoken in the voice you hear under “People and props”; as long as the words take." : "Write what they say to the viewer, then save."}</span>}
        <details>
          <summary className="dim">More</summary>
          <label className="field"><span className="field-label">What happens <span className="dim">For you to read</span></span><textarea rows={2} value={s.about ?? ""} disabled={locked} maxLength={300} onChange={(e) => change(s.id, { about: e.target.value })} /></label>
          {s.see !== "animate" && <label className="field"><span className="field-label">Title on the picture</span><input value={s.caption} disabled={locked} maxLength={40} onChange={(e) => change(s.id, { caption: e.target.value })} /></label>}
          {drawn && <label className="field"><span className="field-label">Picture <span className="dim">For the picture AI</span></span><textarea rows={3} value={s.picture} disabled={locked} maxLength={1000} onChange={(e) => change(s.id, { picture: e.target.value })} /></label>}
          {s.see === "film" && <label className="field"><span className="field-label">Action and camera <span className="dim">For the video AI</span></span><textarea rows={3} value={s.action} disabled={locked} maxLength={1000} onChange={(e) => change(s.id, { action: e.target.value })} /></label>}
          {drawn && props.length > 0 && (
            <div className="field">
              <span className="field-label">Props in the picture</span>
              <div className="st-row">
                {props.map((x) => {
                  const on = !!s.props?.includes(x.id);
                  return <button key={x.id} type="button" className={`st-chip${on ? " active" : ""}`} aria-pressed={on} disabled={locked} data-drama-shot-prop={`${s.id}:${x.id}`} onClick={() => change(s.id, { props: on ? s.props!.filter((y) => y !== x.id) : [...(s.props ?? []), x.id] })}>{x.name || x.id}</button>;
                })}
              </div>
            </div>
          )}
          {kindOf(s) !== "present" && !(s.see === "animate" && s.line) && <label className="field"><span className="field-label">{s.see === "film" ? "Seconds to film" : "Seconds"} <span className="dim">{s.see === "film" ? `${least} to 15; made longer when the line needs it` : "With words it lasts as long as they do"}</span></span><input type="number" min={least} max={s.see === "film" ? 15 : 60} value={s.seconds} disabled={locked} onChange={(e) => change(s.id, { seconds: Number(e.target.value), ...(s.see === "film" ? {} : { show: 0 }) })} /></label>}
          {s.see === "film" && !s.line && <label className="field"><span className="field-label">Seconds in the video <span className="dim">For a glimpse; 0 shows all of it</span></span><input type="number" min={0} max={s.seconds} step={0.5} value={s.show ?? 0} disabled={locked} data-drama-show={s.id} onChange={(e) => change(s.id, { show: Number(e.target.value) })} /></label>}
          {drawn && (
            <div className="field">
              <span className="field-label">Your pictures over it <span className="dim">Such as phone screenshots, free</span></span>
              {!!s.screens?.length && (
                <div className="st-drama-screens" data-drama-screens={s.id}>
                  {s.screens.map((x, k) => {
                    const set = (part: Partial<DramaScreen>) => change(s.id, { screens: s.screens!.map((y, m) => (m === k ? { ...y, ...part } : y)) });
                    return (
                      <div key={`${x.file}-${k}`} className="st-row">
                        <img src={url(x.file)} alt={`Your picture ${k + 1}`} />
                        {s.line && (
                          <select value={x.at} disabled={locked} aria-label="When it appears" data-drama-screen-at onChange={(e) => set({ at: e.target.value })}>
                            <option value="">Placed automatically</option>
                            {[...new Set([...phrases(s.line), ...(x.at ? [x.at] : [])])].map((w) => <option key={w} value={w}>At “{w}”</option>)}
                          </select>
                        )}
                        <label className="small-text"><input type="checkbox" checked={x.phone} disabled={locked} onChange={(e) => set({ phone: e.target.checked })} /> Phone frame</label>
                        <button type="button" className="btn small ghost" disabled={locked} aria-label={`Remove picture ${k + 1}`} onClick={() => change(s.id, { screens: s.screens!.filter((_, m) => m !== k) })}>Remove</button>
                      </div>
                    );
                  })}
                </div>
              )}
              {(s.screens?.length ?? 0) < 4 && <button type="button" className="btn small" disabled={locked} aria-expanded={choosing?.shot === s.id && choosing.for === "over"} data-drama-add-screen={s.id} onClick={() => setChoosing(choosing?.shot === s.id && choosing.for === "over" ? null : { shot: s.id, for: "over" })}>Add a picture…</button>}
              {choosing?.shot === s.id && choosing.for === "over" && filesToChoose("Pictures to lay over it", undefined, (f) => (setChoosing(null), void intoShot(f, "over", s.id)))}
            </div>
          )}
        </details>
      </div>
    );
  };

  /** A person's own voice at the video AI, when something is wrong with it. */
  const voiceState = (id: string, name: string): ReactNode => {
    const i = itemOf(board, `voice-${id}`);
    if (!i?.why) return null;
    return (
      <>
        <span className="small-text prefs-hint" data-drama-voice-why={id}>The voice for filmed shots: {i.why}</span>
        {!locked && !dirty && hasKey && <button type="button" className="btn small" data-drama-again={i.id} onClick={() => setAsk(one(i, `Make the voice of ${name} again`))}>Make the voice again · {dollars(cents(i.usd))}</button>}
      </>
    );
  };
  const voiceRate = board.models.find((m) => m.id === draft.model)?.voiceUsdPerSecond ?? null;
  const speaksOnFilm = draft.shots.some((s) => kindOf(s) === "film" && s.line && s.speaker !== NARRATOR);
  const mySeries = series.find((s) => s.id === board.series);
  const newcomers = mySeries ? draft.characters.filter((c) => !mySeries.people.some((x) => x.id === c.id)) : [];
  const seriesPanel = (
    <section className="sb-series" data-drama-series={mySeries?.id ?? ""}>
      <h3 className="st-drama-step">Series</h3>
      {mySeries ? (
        <>
          <p className="dim small-text">This is a video of “{mySeries.name}”. {newcomers.length ? `${newcomers.map((c) => c.name).join(", ")} ${newcomers.length === 1 ? "is" : "are"} new and not in the series yet.` : "Its next videos have the same people, voices, props and places."}</p>
          <div className="st-row"><button type="button" className="btn small" disabled={locked || dirty} data-drama-series-update onClick={() => void keepSeries(mySeries.id, mySeries.name)}>{newcomers.length ? `Keep ${newcomers.length === 1 ? "them" : `all ${newcomers.length}`} in the series` : "Update the series with how they are here"}</button></div>
        </>
      ) : (
        <>
          <p className="dim small-text">Keep these people, voices, props and places for the next videos. They look and sound the same there and are not paid for again.</p>
          {seriesName === null ? (
            <div className="st-row">
              <button type="button" className="btn small" disabled={locked || dirty} data-drama-series-new onClick={() => setSeriesName("")}>Start a series…</button>
              {series.length > 0 && (
                <select value="" disabled={locked || dirty} aria-label="Add to a series" data-drama-series-add onChange={(e) => { const s = series.find((x) => x.id === e.target.value); if (s) void keepSeries(s.id, s.name); }}>
                  <option value="">Add to a series…</option>
                  {series.map((s) => <option key={s.id} value={s.id}>{s.name}</option>)}
                </select>
              )}
            </div>
          ) : (
            <form className="media-input" onSubmit={(e) => (e.preventDefault(), void keepSeries(null, seriesName.trim()))}>
              <input autoFocus value={seriesName} maxLength={40} placeholder="Name of the series" aria-label="Name of the series" data-drama-series-name onChange={(e) => setSeriesName(e.target.value)} />
              <button type="submit" className="btn small" disabled={!seriesName.trim() || locked}>Keep them</button>
              <button type="button" className="btn small ghost" onClick={() => setSeriesName(null)}>Cancel</button>
            </form>
          )}
        </>
      )}
    </section>
  );
  const editPerson = (id: string, part: Partial<DramaCharacter>) => setDraft({ ...draft, characters: draft.characters.map((x) => (x.id === id ? { ...x, ...part } : x)) });
  /** Nobody speaks as them, nobody sees them. */
  const idle = (id: string) => !draft.shots.some((s) => s.speaker === id || s.characters.includes(id));
  /** Shots whose picture is drawn, so a prop can be in it. */
  const inPicture = (s: DramaShot) => s.see === "film" || s.see === "draw";
  const peoplePage = (
    <>
      <p className="dim small-text" style={{ margin: 0 }}>Every picture is drawn from these, so get them right first. The voices are free{draft.same_voice && voiceRate ? "." : "; in filmed shots people speak with the voice the video AI gives them."}</p>
      {speaksOnFilm && (
        <label className="small-text st-drama-checking" data-drama-same-voice={draft.same_voice && voiceRate ? "on" : "off"}>
          <input type="checkbox" checked={!!draft.same_voice && !!voiceRate} disabled={locked || dirty || !voiceRate} onChange={(e) => void save({ ...draft, same_voice: e.target.checked })} />{" "}
          {voiceRate
            ? <>Keep each person's voice in filmed shots: they sound as they do here, in every shot. ${voiceRate.toFixed(3)} instead of ${rate.toFixed(3)} a second in which somebody speaks, and less than a cent for each voice.{board.items.some((i) => i.kind === "shot" && i.file) ? " Shots in which somebody speaks have to be filmed again for it." : ""}</>
            : "Keeping each person's voice in filmed shots needs Kling, which films in Chinese and English."}
        </label>
      )}
      <div className="st-drama-cast">
        {draft.characters.map((c) => reference(itemOf(board, `character-${c.id}`), c.name, <input value={c.name} disabled={locked} maxLength={40} aria-label="Name of the person" data-drama-person-name={c.id} onChange={(e) => editPerson(c.id, { name: e.target.value })} />, c, (look) => editPerson(c.id, { look }),
          <><VoiceSelect of={c.name} voice={c.voice} language={draft.language} disabled={locked} audioUrl={p.audioUrl} onChange={(voice) => void save({ ...draft, characters: draft.characters.map((x) => (x.id === c.id ? { ...x, voice } : x)) })} />{voiceState(c.id, c.name)}{idle(c.id) && <><span className="dim small-text">In no shot yet: choose them under “Who speaks” of a shot.</span><button type="button" className="btn small ghost" disabled={locked} data-drama-person-remove={c.id} onClick={() => setDraft({ ...draft, characters: draft.characters.filter((x) => x.id !== c.id) })}>Remove</button></>}</>))}
        <figure data-drama-reference={NARRATOR}>
          <div className="st-drama-blank">Only heard</div>
          <figcaption><b>Narrator</b><VoiceSelect of="the narrator" voice={draft.narrator} language={draft.language} disabled={locked} audioUrl={p.audioUrl} onChange={(narrator) => void save({ ...draft, narrator })} /></figcaption>
        </figure>
      </div>
      {draft.characters.length < 8 && <div className="st-row"><button type="button" className="btn small" disabled={locked || dirty} data-drama-person-add onClick={() => void save({ ...draft, characters: [...draft.characters, newPerson(draft.characters, draft.language)] })}>Add a person</button></div>}
      <h3 className="st-drama-step">Props</h3>
      {props.some((x) => x.phone) && <p className="dim small-text" data-drama-phone-hint>On a phone in a scene, small words and codes are drawn anew and may come out wrong. Where they must be read, lay the screenshot over the shot: click it under Assets, “Lay over a shot…”.</p>}
      {doubled(draft) > 0 && (
        <div className="st-result" data-drama-doubled={doubled(draft)}>
          <div>
            {count(doubled(draft), "prop")} {doubled(draft) === 1 ? "shows" : "show"} a picture that another prop shows too. Put together, each picture is one prop, in all its shots.
            <div className="st-row" style={{ marginTop: 8 }}><button type="button" className="btn small" disabled={locked} data-drama-merge onClick={() => void save(merged(draft)).then((ok) => ok && setNotice("Put together. “Undo last change” takes it back."))}>Put them together</button></div>
          </div>
        </div>
      )}
      <div className="st-drama-cast props" data-drama-props={props.length}>
        {props.map((x) => {
          const edit = (part: Partial<DramaProp>) => setDraft({ ...draft, props: props.map((y) => (y.id === x.id ? { ...y, ...part } : y)) });
          return reference(
            itemOf(board, `prop-${x.id}`),
            x.name || "the prop",
            <input value={x.name} disabled={locked} maxLength={40} placeholder="Name" aria-label="Name of the prop" data-drama-prop-name={x.id} onChange={(e) => edit({ name: e.target.value })} />,
            x,
            (look) => edit({ look }),
            <>
              {x.image && <label className="small-text cast-tick" title="In the scenes somebody holds a phone that shows it"><input type="checkbox" checked={!!x.phone} disabled={locked || dirty} data-drama-prop-phone={x.id} onChange={(e) => void save(withPart(x.id, { phone: e.target.checked }))} /> A phone's screen</label>}
              <span className="dim small-text" data-drama-prop-shots={x.id}>{shotsWith(draft, x.id).length ? `In ${shotsWith(draft, x.id).length === 1 ? "shot" : "shots"} ${shotsWith(draft, x.id).join(", ")}` : "In no shot yet"}{" · "}<button type="button" className="link" aria-expanded={propShots === x.id} data-drama-prop-choose={x.id} onClick={() => setPropShots(propShots === x.id ? null : x.id)}>{propShots === x.id ? "Close" : "Choose shots…"}</button></span>
              {propShots === x.id && shotChips(`Shots with ${x.name || "the prop"}`, inPicture, (s) => !!s.props?.includes(x.id), (s) => change(s.id, { props: s.props?.includes(x.id) ? s.props.filter((y) => y !== x.id) : [...(s.props ?? []), x.id] }))}
            </>,
            <button type="button" className="btn small ghost" disabled={locked} data-drama-prop-remove={x.id} onClick={() => setDraft(withoutProp(draft, x.id))}>Remove</button>,
          );
        })}
      </div>
      <div className="st-row">
        {props.length < MAX_PROPS && <button type="button" className="btn small" disabled={locked} data-drama-prop-add onClick={() => setDraft({ ...draft, props: [...props, { id: newPropId(props), name: "", look: "" }] })}>Add a prop</button>}
        {props.length > 0 && <span className="dim small-text">Put writing on a prop in double quotes in its description. A picture of yours: click it under Assets, then “Use as a prop”.</span>}
      </div>
      {seriesPanel}
    </>
  );

  const shotsPage = (
    <>
      <div className="sb-top">
        <div className="sb-strip" role="group" aria-label="The rhythm of the video: width is time">
          {draft.shots.map((s, n) => (
            <button key={s.id} type="button" className={`${kindOf(s)}${s.id === picked ? " on" : ""}`} style={{ flexGrow: board.lengths[s.id] ?? s.seconds }} title={`Shot ${n + 1}, ${board.lengths[s.id] ?? s.seconds} s`} aria-label={`Shot ${n + 1}`} onClick={() => setPicked(s.id)} />
          ))}
        </div>
        <div className="sb-key small-text dim">{SEEN.map((x) => <span key={x.see}><i className={x.see} />{x.short}</span>)}<span>Width is time</span></div>
      </div>
      <ol className={`sb-cards ${draft.format}`}>
        {draft.shots.map((s, n) => {
          const t = tag(s);
          return (
            <li key={s.id} {...takes((a) => void intoShot(a.path, "own", s.id), true)} className={s.id === picked ? "on" : undefined} data-drama-shot={s.id} data-see={kindOf(s)} data-state={itemOf(board, s.id)?.state} data-picture={itemOf(board, `picture-${s.id}`)?.state}>
              {chosen !== null && choosable(board).some((i) => i.id === s.id) && <input type="checkbox" className="sb-pick" checked={chosen.includes(s.id)} aria-label={`Film shot ${n + 1}`} data-drama-pick={s.id} onChange={(e) => setChosen(e.target.checked ? [...chosen, s.id] : chosen.filter((x) => x !== s.id))} />}
              <button type="button" className="sb-card" aria-pressed={s.id === picked} onClick={() => setPicked(s.id === picked ? null : s.id)}>
                <span className={`sb-face ${draft.format}`}>
                  {face(s)}
                  <span className="sb-n">{n + 1} · {board.lengths[s.id] ?? s.seconds} s</span>
                  <span className={`sb-kind ${kindOf(s)}`}>{SEEN.find((x) => x.see === kindOf(s))?.short}</span>
                </span>
                <span className="sb-says"><b>{speakerName(draft, s)}</b>{s.line && ` “${s.line}”`}</span>
                {s.about && <span className="sb-about" data-drama-about={s.id}>{s.about}</span>}
                <span className={`st-tag${t.tone ? ` ${t.tone}` : ""}`}>{t.text}</span>
              </button>
            </li>
          );
        })}
      </ol>
    </>
  );

  /** Goes to a shot on the storyboard. */
  const changeShot = (id: string) => (setTab("shots"), setPicked(id), void p.onPage("drama", false));
  /** What is still to be made, over the video. Nothing when everything is there. */
  const videoBar = (running || next) && (
    <div className="video-bar" role="status" data-video-bar={waiting.length}>
      <span>
        <b>{running ? `${made} of ${board.items.length} made` : next!.stage !== "shots" ? "Not everything is made yet" : `${count(waiting.length, "shot")} ${waiting.length === 1 ? "is" : "are"} not filmed yet`}</b>{" "}
        <span className="dim">
          {running
            ? "What is finished comes in by itself."
            : next!.stage !== "shots"
              ? "What is missing is made on the storyboard."
              : `${waiting.length === 1 ? "It shows" : "They show"} a still picture and a stand-in voice. See if the story works before you pay for filming.`}
        </span>
      </span>
      <span className="spacer" />
      {!running && next!.stage === "shots" && choosable(board).length > 2 && <button type="button" className="btn" data-video-two onClick={() => askFilm(choosable(board).slice(0, 2))}>Film 2 to try · {dollars(filmUsd(board, choosable(board).slice(0, 2)))}</button>}
      {!running && next!.stage === "shots" && <button type="button" className="btn" data-video-all onClick={() => askFilm(null)}>Film {waiting.length > 1 ? `all ${waiting.length}` : "it"} · {dollars(board.price.shots)}</button>}
      {!running && next!.stage !== "shots" && <button type="button" className="btn" onClick={() => void p.onPage("drama", false)}>Back to the storyboard</button>}
    </div>
  );
  const tuneBar = (
    <div className="video-bar tune" data-tune-bar>
      <span><b>Fine-tune</b> <span className="dim">What you change here stays, also when you change the storyboard later.</span></span>
      <span className="spacer" />
      {p.at && draft.shots.some((s) => s.id === p.at) && <button type="button" className="btn" title="Opens it on the storyboard" onClick={() => changeShot(p.at!)} data-video-change>Change this shot</button>}
      <button type="button" className="btn" data-tune-back disabled={running || busy !== null || dirty || !!plan} title={running ? "Wait until the pictures and shots are made." : "Puts what you changed here on the shots' cards. You see what changes first."} onClick={() => void fromTimeline()}>Update the storyboard</button>
      <button type="button" className="btn" data-tune-done onClick={() => goTo("video")}>Done</button>
    </div>
  );
  const watch = p.watch;
  const seen = watch && draft.shots.find((s) => s.id === watch.scenes[watch.at]?.id);
  const videoParts = watch && (
    <>
      {watch.strip && createPortal(
        <VideoStrip
          watch={watch}
          still={waiting.map((i) => i.id)}
          version={[draft, board]}
          face={(id) => {
            const s = draft.shots.find((x) => x.id === id);
            return s ? face(s) : null;
          }}
        >
          <span className="dim small-text">Click a shot to go there.{waiting.length > 0 && " A yellow line: not filmed yet."}</span>
          <span className="spacer" />
          <button type="button" className="btn" title="Cuts, subtitles, music and everything else, on a timeline" data-fine-tune onClick={() => goTo("timeline")}>Fine-tune</button>
        </VideoStrip>, watch.strip)}
      {watch.card && watch.scenes[watch.at] && createPortal(
        <div className="video-card" data-video-card={watch.scenes[watch.at].id}>
          <div className="st-row"><b>Shot {watch.at + 1}</b><span className="spacer" /><span className="dim">{Math.round(watch.scenes[watch.at].ms / 100) / 10} s{seen && ` · ${tag(seen).text}`}</span></div>
          {seen ? (
            <>
              <b>{speakerName(draft, seen)}</b>
              {seen.line && <p>“{seen.line}”</p>}
              {seen.about && <p className="dim">{seen.about}</p>}
              <button type="button" className="btn" data-video-change onClick={() => changeShot(seen.id)}>Change this shot</button>
              <span className="dim small-text">Opens it on the storyboard.</span>
            </>
          ) : <p className="dim">Made under Fine-tune. Change it there.</p>}
        </div>, watch.card)}
    </>
  );

  const storyboard: AssetBoard = { uses: (a) => usesOf(draft, board.items, a.path), actions: assetActions, onAssets: setAssets, version };

  return (
    <>
      {p.page === "video" && videoBar}
      {p.page === "timeline" && tuneBar}
      {p.page === "video" && videoParts}
      <div className="drama-page" hidden={p.page !== "drama"} data-drama="board">
        <WithFiles files={p.page === "drama" ? p.sidebar(storyboard) : null}>
        <Sides>
        <div className="drama-main">
          <div className="st-row">
            <h2 className="drama-title">{board.drama.title}</h2>
            <span className="dim small-text" data-drama-size>{count(draft.shots.length, "shot")} · about {board.length} s · {draft.format === "landscape" ? "16:9" : "9:16"}</span>
            <span className="spacer" />
            {chosen === null && choosable(board).length > 1 && <button type="button" className="btn small" disabled={locked || dirty || !hasKey} data-drama-choose onClick={() => (setTab("shots"), setPicked(null), setChosen([]))}>Film some first…</button>}
            {unchecked(board).length > 0 && <button type="button" className="btn small" disabled={locked || dirty} data-drama-check-all title="The AI looks at people, props, writing and places, and listens to the lines" onClick={() => void checkAll()}>Check {count(unchecked(board).length, "item")}{other ? "" : ` · about ${formatUsd(aiUsd.checkUsd * unchecked(board).length)}`}</button>}
            <div className="segmented" role="group" aria-label="Part of the storyboard">
              <button type="button" className={`seg${tab === "shots" ? " active" : ""}`} aria-pressed={tab === "shots"} data-drama-shots onClick={() => setTab("shots")}>Shots</button>
              <button type="button" className={`seg${people ? " active" : ""}`} aria-pressed={people} data-drama-people onClick={() => (setPicked(null), setTab("people"))}>People and props</button>
              <button type="button" className={`seg${tab === "versions" ? " active" : ""}`} aria-pressed={tab === "versions"} data-drama-versions onClick={() => (setPicked(null), setTab("versions"))}>Versions</button>
            </div>
          </div>
          {people ? peoplePage : tab === "versions" ? <VersionsPage dir={dir} board={board} locked={locked || dirty} price={other ? "" : ` · about ${formatUsd(aiUsd.changeUsd)}`} beforeWork={p.beforeWork} onOpen={p.onOpen} /> : shotsPage}
        </div>

        <aside className="drama-side" aria-label={open ? `Shot ${at + 1}` : "The storyboard"}>
          <div className="drama-side-body">
            {open ? shotPanel(open) : !plan && busy !== "change" && advicePanel}
            {wordsBox}
            {!open && board.follow && (
              <div className={`st-result${board.leftOut?.length ? " bad" : ""}`} data-drama-left-out={board.leftOut?.length}>
                <div className="small-text">
                  {board.leftOut === null ? "No spoken lines were recognised in your script, so please check yourself that nothing is missing." : board.leftOut.length ? `In your script but in no shot: ${board.leftOut.map((x) => `“${x}”`).join(" ")}. Ask for them above.` : "Every line of your script is in a shot."}
                </div>
              </div>
            )}
            {!open && (
              <>
                <label className="field">
                  <span className="field-label">Who films</span>
                  <select value={draft.model} data-drama-model disabled={locked || dirty} onChange={(e) => void save({ ...board.drama, model: e.target.value as VideoModel })}>
                    {board.models.map((m) => <option key={m.id} value={m.id} disabled={!m.speaks}>{m.label} · ${m.usdPerSecond.toFixed(2)} a second{m.speaks ? "" : " · does not speak this language"}</option>)}
                  </select>
                </label>
                {draft.shots.some((s) => s.presenter) && (
                  <label className="field">
                    <span className="field-label">Who makes the presenter speak</span>
                    <select value={avatar?.id} data-drama-avatar disabled={locked || dirty} onChange={(e) => void save({ ...board.drama, avatar: e.target.value })}>
                      {board.avatars.map((m) => <option key={m.id} value={m.id}>{m.label} · ${m.usdPerSecond.toFixed(3)} a second</option>)}
                    </select>
                  </label>
                )}
                <div className="field" data-drama-music={draft.music?.file ?? ""}>
                  <span className="field-label">Music</span>
                  {draft.music ? <span className="small-text">{nameOfFile(draft.music.file)}{draft.music.bpm ? <span className="dim"> · {Math.round(draft.music.bpm)} beats a minute; animations change on the beat</span> : null}</span> : <span className="dim small-text">{`Vimmer plays one that fits (${draft.mood}).`}</span>}
                  <div className="st-row">
                    <button type="button" className="btn small" aria-expanded={songs} data-drama-songs onClick={() => setSongs(!songs)}>{songs ? "Close the list" : "Choose…"}</button>
                    {draft.music && <button type="button" className="btn small ghost" disabled={locked || dirty} onClick={() => { const { music: _m, ...rest } = board.drama; void save(rest); }}>Take it out</button>}
                  </div>
                  {songs && <MusicList mood={draft.mood} now={draft.music?.file ?? null} locked={locked || dirty} audioUrl={p.audioUrl} onUse={(t) => void playSong(async () => (await api.addLibrarySong(dir, t.id)).path)} />}
                  {(songs || !draft.music) && <span className="dim small-text">Your own song: click it under Assets.</span>}
                </div>
                <FalKey saved={hasKey} onSaved={setHasKey} />
                {board.material && <details data-drama-source><summary className="dim">Your text</summary><p className="drama-material">{board.material}</p></details>}
                {styleName === null ? (
                  <div className="st-row"><button type="button" className="btn small ghost" disabled={locked || dirty} title="The kinds of shots, their lengths and who speaks, for your next videos; not what is said" data-drama-style onClick={() => setStyleName("")}>Save this mix as a style…</button></div>
                ) : (
                  <form className="media-input" onSubmit={(e) => (e.preventDefault(), void saveStyle())}>
                    <input autoFocus value={styleName} maxLength={40} placeholder="Name of the style" aria-label="Name of the style" data-drama-style-name onChange={(e) => setStyleName(e.target.value)} />
                    <button type="submit" className="btn small" disabled={!styleName.trim() || locked}>Save</button>
                    <button type="button" className="btn small ghost" onClick={() => setStyleName(null)}>Cancel</button>
                  </form>
                )}
              </>
            )}
          </div>

          <div className="drama-side-foot">
            <Messages error={error} notice={notice} />
            {ask ? (
              <div data-drama="confirm" style={{ display: "contents" }}>
                <p><b>{ask.what}: {dollars(ask.usd)}{check && ask.spare > 0 ? `, at most ${dollars(cents(ask.usd + ask.spare))}` : ""}</b></p>
                <p className="dim">Paid from your fal.ai balance; nothing is sent beyond this. About {count(minutes(board, ask.stage, ask.count), "minute")}.</p>
                {ask.stage !== "voices" && <label className="small-text st-drama-checking"><input type="checkbox" checked={check} data-drama-checking onChange={(e) => setCheck(e.target.checked)} /> Have the AI check the result{ask.stage === "shots" ? ": complete lines, the same people and props. Problems are marked, never filmed again by themselves" : `: wrong pictures are drawn again, at most twice${ask.spare > 0 ? `, from the extra ${dollars(ask.spare)}` : ""}`}.{other ? "" : ` About ${formatUsd(aiUsd.checkUsd * ask.count)} of Claude credit.`}</label>}
                <div className="st-row">
                  <button type="button" className="btn ghost" onClick={() => setAsk(null)}>Back</button>
                  <button type="button" className="btn primary" data-drama-confirm onClick={() => void start()}>Pay and start</button>
                </div>
              </div>
            ) : dirty ? (
              <>
                <p className="dim">Only what you changed has to be made again.</p>
                <div className="st-row">
                  <button type="button" className="btn ghost" disabled={locked} onClick={() => (setDraft(board.drama), void read().catch((e) => setError(errorText(e))))}>Discard</button>
                  <button type="button" className="btn primary" data-drama-save disabled={locked} onClick={() => void save(draft)}>Save changes</button>
                </div>
              </>
            ) : running ? (
              <div data-drama="running" style={{ display: "contents" }}>
                <p className="dim">{checking ? "The AI is checking them one by one." : `${made} of ${board.items.length} made.`} You can work on something else meanwhile; just keep Vimmer open.</p>
                <button type="button" className="btn ghost" disabled={stopping} onClick={() => (setStopping(true), void dramaApi.cancel())}>{stopping ? "Stopping…" : "Stop"}</button>
              </div>
            ) : chosen !== null ? (
              <div data-drama="choosing" style={{ display: "contents" }}>
                <p className="dim">Tick the shots to film now. {count(chosen.length, "shot")} chosen.</p>
                <div className="st-row">
                  <button type="button" className="btn ghost" onClick={() => setChosen(null)}>Cancel</button>
                  <button type="button" className="btn primary" disabled={!chosen.length} data-drama-film-chosen onClick={() => setAsk({ stage: "shots", usd: chosenUsd, spare: 0, count: chosen.length, only: chosen, what: `Film ${count(chosen.length, "shot")}` })}>Film the chosen · {dollars(chosenUsd)}</button>
                </div>
              </div>
            ) : (
              <>
{filmable && <><span className="field-label">How much is filmed</span>
                <div className="segmented sb-much" role="group" aria-label="How much is filmed">
                  {MUCH.map(({ much, label }) => {
                    const a = board.amounts[much];
                    return (
                      <button key={much} type="button" className={`seg${a.on ? " active" : ""}`} aria-pressed={!!a.on} disabled={locked || !!a.why} title={a.why ?? `${a.filmed} filmed`} data-drama-much={much} onClick={() => !a.on && void save(asFilmed(draft, much))}>
                        {label}<small>{a.usd === null ? "not possible" : dollars(a.usd)}</small>
                      </button>
                    );
                  })}
                </div></>}
                <div className="st-row">
                  {filmable && <span className="dim">{draft.shots.filter((s) => s.see === "film").length} of {count(draft.shots.length, "shot")} on film</span>}
                  <span className="spacer" />
                  <b className="sb-sum" data-drama-sum>{sum > 0 ? `${dollars(sum)} to pay` : "Nothing to pay"}</b>
                </div>
                <p className="dim" data-drama-spent>{board.sentUsd > 0 ? `Sent to fal.ai so far: ${dollars(board.sentUsd)} at list prices.` : "Nothing is paid yet."}{next && !hasKey ? ` Add your fal.ai key to ${filmable ? "draw and film" : "record the voices"}.` : ""}</p>
                <div className="st-row">
                  {next && (
                    <button type="button" className={`btn${next.stage === "shots" ? "" : " primary"}`} disabled={!hasKey || locked} data-drama-make title={hasKey ? undefined : "Add your fal.ai key first"} onClick={() => setAsk({ stage: next.stage, usd: next.usd, spare: spare(next.stage, next.usd, false), count: board.items.filter((i) => i.kind !== "voice" && stageOf(i) === next.stage && i.state !== "done" && i.state !== "unclear").length, what: next.label })}>
                      {next.label} · {dollars(next.usd)}
                    </button>
                  )}
                  <button type="button" className={`btn${!next || next.stage === "shots" ? " primary" : ""}`} disabled={locked} data-drama-watch onClick={() => goTo("video")}>{busy === "open" ? "Putting it together…" : "Watch the video"}</button>
                </div>
              </>
            )}
          </div>
        </aside>
        </Sides>
        </WithFiles>
        {big && (
          <button type="button" className="st-drama-big" data-drama-big aria-label={`Close the large picture of ${big.name}`} onClick={() => setBig(null)}>
            <img src={url(big.file)} alt={big.name} />
          </button>
        )}
      </div>
    </>
  );
};
