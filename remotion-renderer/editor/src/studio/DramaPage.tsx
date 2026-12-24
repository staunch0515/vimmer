// The Storyboard page of the editor, for a project made from one: beside the Sample and Timeline
// pages, and the same page for a new video and for every later change. A text → shots, each filmed,
// drawn, words or the user's own, spoken by a person or a narrator (PlanBox.tsx, the AI) → people
// and props → pictures → the sample, everything heard and seen before filming is paid for → filmed
// shots. The middle holds the shots, the side what is done with them or with the chosen one. Paid
// work starts only from the plan and "Suggest the change" (the price stands beside the button) and
// from the price question at the foot, whose sum is then the run's limit.
import { useCallback, useEffect, useRef, useState, type MutableRefObject, type ReactNode } from "react";
import { useOtherAi } from "../otherAi";
import { errorText, useStudioApi } from "./api";
import { NARRATOR, adviseLater, asFilmed, canFilmAlone, cents, changeText, changeUsd, choosable, dollars, dramaApi, itemOf, leftUsd, minutes, newPropId, nextStep, phrases, seenAs, spare, speakerName, stageOf, stills, takeAdvise, takePlan, tipText, unchecked, withoutProp, type DramaChange, type DramaFinished, type DramaItem, type DramaProp, type DramaScreen, type DramaScript, type DramaShot, type DramaStage, type DramaView, type Much, type PlanRequest, type Seen, type Tip, type VideoModel } from "./drama";
import { keepItems, keepText } from "./draft";
import { formatUsd } from "./format";
import { PlanBox } from "./PlanBox";
import { StockDialog } from "./StockDialog";
import { VoiceSelect } from "./VoiceSelect";

type Props = {
  dir: string;
  /** The page of the editor that is in front. This one goes on, unseen, behind the others; over the
   *  sample it shows what filming costs. */
  page: EditorPage;
  /** The shot the sample is at. */
  at: string | null;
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
  /** Files were added to the project. */
  onFiles: () => void;
  /** Saves what was changed by hand; false when it could not be. */
  flush: MutableRefObject<(() => Promise<boolean>) | null>;
  /** Goes to a page, with what changed since. */
  go: MutableRefObject<((page: EditorPage) => void) | null>;
  /** URL of a public-relative file (a voice's sample). */
  audioUrl: (path: string) => string;
};
export type EditorPage = "drama" | "sample" | "timeline";
/** `usd`: the price; `spare`: what drawing wrong ones again may add to it. */
type Ask = { stage: DramaStage; usd: number; spare: number; count: number; again?: string; only?: string[]; what: string };
type Busy = "write" | "save" | "open" | "change";
const PICTURE = /\.(png|jpe?g|webp)$/i;
const CLIP = /\.(mp4|mov|m4v|webm)$/i;
const SEEN: { see: Seen; label: string; short: string }[] = [
  { see: "film", label: "Filmed by AI", short: "Film" },
  { see: "draw", label: "Drawn picture", short: "Picture" },
  { see: "own", label: "My photo or clip", short: "Yours" },
  { see: "text", label: "Text", short: "Text" },
];
const MUCH: { much: Much; label: string }[] = [
  { much: "none", label: "None" },
  { much: "key", label: "Key shots" },
  { much: "all", label: "All it can" },
];
const count = (n: number, what: string) => `${n} ${what}${n === 1 ? "" : "s"}`;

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

export const DramaPage = (p: Props) => {
  const api = useStudioApi();
  const other = useOtherAi();
  const { dir } = p;
  /** null: still being read; "new": no script yet. */
  const [view, setView] = useState<DramaView | "new" | null>(null);
  const [draft, setDraft] = useState<DramaScript | null>(null);
  const [hasKey, setHasKey] = useState<boolean | null>(null);
  const [request, setRequest] = useState<PlanRequest | null>(null);
  /** The shot whose panel is open; the people instead of the shots; choosing from the photo library. */
  const [picked, setPicked] = useState<string | null>(null);
  const [people, setPeople] = useState(false);
  const [library, setLibrary] = useState(false);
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
  const [styleName, setStyleName] = useState<string | null>(null);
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
  const addFiles = () =>
    attempt("open", async () => {
      const files = (await api.pickMediaFiles()).filter((f) => PICTURE.test(f) || CLIP.test(f));
      if (!files.length) return;
      show(await dramaApi.addFiles(dir, files));
      p.onFiles();
    });
  const saveStyle = () =>
    attempt("open", async () => {
      await dramaApi.saveStyle(dir, styleName ?? "");
      setStyleName(null);
      setNotice("Saved. It is among the styles when you start a video.");
    });
  const accept = () =>
    attempt("save", async () => {
      if (!plan) return;
      show(await dramaApi.save(dir, plan.drama));
      setWords("");
      setNotice("Changed. Use the button below to make what is out of date again, or “Undo last change” to go back.");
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
  /** The user's own pictures for a shot, copied into the project. */
  const addScreens = (s: DramaShot) =>
    attempt("open", async () => {
      const files = (await api.pickMediaFiles()).filter((f) => PICTURE.test(f)).slice(0, 4 - (s.screens?.length ?? 0));
      if (!files.length) return;
      const added = await api.importAssets(dir, files);
      // One after the other, each with the next part of the line.
      const parts = phrases(s.line);
      const had = s.screens?.length ?? 0;
      change(s.id, { screens: [...(s.screens ?? []), ...added.map((a, k): DramaScreen => ({ file: a.path, at: parts[had + k] ?? "", phone: true }))] });
      p.onFiles();
    });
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
        setNotice("The first sample can be made when this run is finished.");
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
    setAsk({ stage: "shots", usd: only ? cents(only.reduce((n, i) => n + i.usd, 0)) : board.price.shots, spare: 0, count: items.length, only: only?.map((i) => i.id), what: `Film ${count(items.length, "shot")}` });
  };

  // A shot that plays stops when its page goes behind another.
  useEffect(() => {
    if (p.page !== "drama") document.querySelectorAll<HTMLVideoElement>(".drama-page video").forEach((v) => v.pause());
  }, [p.page]);

  // ⌘S saves what was changed by hand; Escape closes the large picture.
  const keys = useRef<(e: KeyboardEvent) => void>(() => undefined);
  keys.current = (e) => {
    if (p.page !== "drama") return;
    if (e.key === "Escape" && !library) (big ? setBig : setPicked)(null);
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
        <div className="drama-main"><Messages error={error} notice={null} />{!error && <p className="dim">Opening the storyboard…</p>}</div>
        <aside className="drama-side" />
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
  const chosenUsd = cents(board.items.filter((i) => chosen?.includes(i.id)).reduce((n, i) => n + i.usd, 0));
  const one = (i: DramaItem, what: string): Ask => ({ stage: stageOf(i), usd: cents(i.usd), spare: spare(stageOf(i), i.usd, true), count: 1, again: i.id, what });
  const waiting = stills(board);
  const sum = leftUsd(board);
  const rate = board.models.find((m) => m.id === draft.model)?.usdPerSecond ?? 0;

  /** What the AI's look at an item found. */
  const found = (i: DramaItem | undefined) =>
    i?.state === "done" && i.check ? (
      <span className={`small-text ${i.check.ok === false ? "prefs-hint" : "dim"}`} data-drama-check={i.id} data-ok={String(i.check.ok)}>
        {i.check.ok === false ? `Check: ${i.check.why}` : i.check.ok ? "✓ Checked, no problems" : i.check.why}
      </span>
    ) : null;
  /** One item made by itself: anew, or a shot for the first time. */
  const again = (i: DramaItem | undefined, verb: "Draw" | "Film", of: string) =>
    i && (i.state !== "none" || canFilmAlone(board, i)) && i.state !== "sent" && !locked && !dirty && hasKey ? (
      <button type="button" className="btn small" data-drama-again={i.id} onClick={() => setAsk(one(i, `${verb} ${of}${i.state === "none" ? "" : " again"}`))}>
        {i.state === "none" ? `${verb} only this` : `${verb} again`} · {dollars(cents(i.usd))}
      </button>
    ) : null;
  const see = (file: string, name: string) => <img src={url(file)} alt={name} title="Click to see it large" className="st-drama-see" onClick={() => setBig({ file, name })} />;
  const lookBox = (of: DramaProp, name: string, onLook: (look: string) => void) => (
    <textarea rows={3} value={of.look} disabled={locked} maxLength={800} placeholder="What it looks like" aria-label={`Look of ${name}`} onChange={(e) => onLook(e.target.value)} />
  );
  /** One character or prop: its picture, its description, and making it again. */
  const reference = (i: DramaItem | undefined, name: string, head: ReactNode, of: DramaProp, onLook: (look: string) => void, more?: ReactNode) => (
    <figure key={of.id} data-drama-reference={of.id} data-state={i?.state ?? "none"}>
      {i?.file ? see(i.file, name) : <div className="st-drama-blank">{i?.state === "sent" ? "Drawing…" : i ? "No picture yet" : "Only heard"}</div>}
      <figcaption>
        {head}
        {of.about && <span className="small-text" data-drama-cast-about={of.id}>{of.about}</span>}
        {of.about ? (
          <details><summary className="dim">Description for the picture AI</summary>{lookBox(of, name, onLook)}</details>
        ) : (
          lookBox(of, name, onLook)
        )}
        {i?.state === "old" && <span className="small-text prefs-hint">{STATE.old}</span>}
        {i?.why && <span className="small-text prefs-hint">{i.why}</span>}
        {found(i)}
        {more}
        {again(i, "Draw", name)}
      </figcaption>
    </figure>
  );
  const planned = plan ? changeText(board.drama, plan.drama, plan.changes) : [];

  /** What a shot looks like now: its clip or picture, or what stands for it. */
  const face = (s: DramaShot, large = false): ReactNode => {
    const shot = itemOf(board, s.id);
    const picture = itemOf(board, `picture-${s.id}`);
    if (s.see === "text") return <div className="sb-words"><b>{s.big}</b>{s.points.map((x) => <span key={x}>{x}</span>)}</div>;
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
  const pickOwn = (s: DramaShot) =>
    attempt("open", async () => {
      const file = (await api.pickMediaFiles()).find((f) => PICTURE.test(f) || CLIP.test(f));
      if (!file) return;
      const [added] = await api.importAssets(dir, [file]);
      p.onFiles();
      show(await dramaApi.save(dir, edited(s.id, { see: "own", own: added.path, from: 0 })));
    });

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
            <b style={{ whiteSpace: "pre-wrap" }}>{plan.answer}</b>
            {planned.map((x) => <div key={x}>{x}</div>)}
            {plan.drama.shots.map((s, n) => {
              const was = board.drama.shots.find((x) => x.id === s.id);
              if (![...plan.changes.changed, ...plan.changes.added].includes(s.id)) return null;
              return (
                <div key={s.id} className="small-text st-drama-diff">
                  <b>Shot {n + 1}{was ? "" : " (new)"}</b> {was?.see !== s.see && `${SEEN.find((x) => x.see === s.see)?.label}. `}{s.about}{s.line && <> {speakerName(plan.drama, s)}: “{s.line}”{was && was.line !== s.line && <span className="dim"> (was “{was.line}”)</span>}</>} {s.seconds} s{was && was.seconds !== s.seconds && <span className="dim"> (was {was.seconds} s)</span>}
                </div>
              );
            })}
            <div className="small-text dim" data-drama-plan-usd>{changeUsd(board, plan) > 0 ? `Making it adds ${dollars(changeUsd(board, plan))}. You are asked again before that.` : "It adds nothing to pay."}</div>
            <div className="st-row" style={{ marginTop: 8 }}>
              {planned.length > 0 && <button type="button" className="btn small primary" disabled={busy !== null} data-drama-accept onClick={() => void accept()}>Make the change</button>}
              <button type="button" className="btn small ghost" disabled={busy !== null} data-drama-refuse onClick={() => setPlan(null)}>{planned.length > 0 ? "Keep as it was" : "Close"}</button>
            </div>
          </div>
        </div>
      )}
    </div>
  );

  const files = board.files ?? [];
  const thumb = (f: { file: string; kind: string }) => (f.kind === "video" ? <video src={`${url(f.file)}#t=1`} muted preload="metadata" playsInline /> : <img src={url(f.file)} alt="" />);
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
  const filesPanel = (
    <div className="field" data-drama-files={files.length}>
      <span className="field-label">Your files <span className="dim">{files.length ? "Free to use in any shot" : "Photos and clips the AI can use when you ask for a change"}</span></span>
      {files.length > 0 && (
        <ul className="sb-files">
          {files.map((f) => <li key={f.id} title={[f.name, f.about].filter(Boolean).join(": ")} className={f.used ? undefined : "spare"}>{thumb(f)}<span>{f.used ? count(f.used, "shot") : "Not used"}</span></li>)}
        </ul>
      )}
      <div className="st-row"><button type="button" className="btn small" disabled={locked || dirty} data-drama-files-add onClick={() => void addFiles()}>Add files…</button></div>
    </div>
  );

  const shotPanel = (s: DramaShot) => {
    const shot = itemOf(board, s.id);
    const picture = itemOf(board, `picture-${s.id}`);
    const why = shot?.why ?? picture?.why;
    const drawn = s.see === "film" || s.see === "draw";
    const price: Record<Seen, string> = { film: `about ${dollars(cents(rate * s.seconds + 0.08))}`, draw: "moves slowly, $0.08", own: "free", text: "free" };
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
        <div className={`sb-face large ${draft.format}`}>{face(s, true)}</div>
        {why && <span className="small-text prefs-hint">{why}</span>}
        {found(shot?.state === "done" ? shot : picture)}
        {(shot?.state === "old" || picture?.state === "old") && <span className="small-text prefs-hint">Changed since it was made. Make it again when you are ready.</span>}
        <div className="st-row">{again(picture, "Draw", `the picture of shot ${at + 1}`)}{again(shot, "Film", `shot ${at + 1}`)}</div>
        <div className="field">
          <span className="field-label">What we see</span>
          <div className="sb-options">
            {SEEN.map((x) => (
              <button key={x.see} type="button" className={`sb-option ${x.see}`} aria-pressed={s.see === x.see} disabled={locked} data-drama-see={x.see} onClick={() => s.see !== x.see && choose(s.id, seenAs(x.see))}>
                {x.label}<small>{price[x.see]}</small>
              </button>
            ))}
          </div>
        </div>
        {s.see === "own" && (
          <>
            {files.length > 0 && (
              <ul className="sb-files" aria-label="Your files">
                {files.map((f) => <li key={f.id}><button type="button" aria-pressed={s.own === f.file} aria-label={f.name} title={f.name} disabled={locked} data-drama-file={f.id} onClick={() => s.own !== f.file && choose(s.id, { own: f.file, from: 0, phone: false })}>{thumb(f)}</button></li>)}
              </ul>
            )}
            <div className="st-row">
              <button type="button" className="btn small" disabled={locked} data-drama-own={s.id} onClick={() => void pickOwn(s)}>{s.own ? "Another file…" : "Choose a file…"}</button>
              <button type="button" className="btn small" disabled={locked} data-drama-library onClick={() => setLibrary(true)}>Free photos…</button>
              {s.own && !CLIP.test(s.own) && <label className="small-text"><input type="checkbox" checked={s.phone} disabled={locked} data-drama-phone onChange={(e) => choose(s.id, { phone: e.target.checked })} /> In a phone frame</label>}
            </div>
            {CLIP.test(s.own) && <label className="field"><span className="field-label">Starts at second <span className="dim">Of your clip</span></span><input type="number" min={0} step={0.5} value={s.from ?? 0} disabled={locked} data-drama-from onChange={(e) => change(s.id, { from: Number(e.target.value) })} /></label>}
          </>
        )}
        {s.see === "text" && (
          <>
            <label className="field"><span className="field-label">Large words</span><textarea rows={3} value={s.big} disabled={locked} maxLength={80} data-drama-big-words onChange={(e) => change(s.id, { big: e.target.value })} /></label>
            <label className="field"><span className="field-label">Points <span className="dim">One on each line, at most five</span></span><textarea rows={3} value={s.points.join("\n")} disabled={locked} data-drama-points onChange={(e) => change(s.id, { points: e.target.value ? e.target.value.split("\n").slice(0, 5).map((x) => x.slice(0, 40)) : [] })} /></label>
          </>
        )}
        <div className="field">
          <span className="field-label">Who speaks</span>
          <div className="st-row">
            {[...draft.characters.map((c) => ({ id: c.id, name: c.name })), { id: NARRATOR, name: "Narrator" }, { id: "", name: "Nobody" }].map((x) => (
              <button key={x.id} type="button" className={`st-chip${s.speaker === x.id ? " active" : ""}`} aria-pressed={s.speaker === x.id} disabled={locked} data-drama-speaker={x.id || "nobody"}
                onClick={() => s.speaker !== x.id && (x.id && !s.line ? change(s.id, { speaker: x.id }) : choose(s.id, x.id ? { speaker: x.id } : { speaker: "", line: "" }))}>{x.name}</button>
            ))}
          </div>
        </div>
        {s.speaker && <label className="field"><span className="field-label">Words</span><textarea rows={3} value={s.line} disabled={locked} maxLength={s.see === "film" && s.speaker !== NARRATOR ? 120 : 300} aria-label={`Line of shot ${at + 1}`} data-drama-line={s.id} onChange={(e) => change(s.id, { line: e.target.value })} /></label>}
        <details>
          <summary className="dim">More</summary>
          <label className="field"><span className="field-label">What happens <span className="dim">For you to read</span></span><textarea rows={2} value={s.about ?? ""} disabled={locked} maxLength={300} onChange={(e) => change(s.id, { about: e.target.value })} /></label>
          <label className="field"><span className="field-label">Title on the picture</span><input value={s.caption} disabled={locked} maxLength={40} onChange={(e) => change(s.id, { caption: e.target.value })} /></label>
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
          <label className="field"><span className="field-label">{s.see === "film" ? "Seconds to film" : "Seconds"} <span className="dim">{s.see === "film" ? `${least} to 15; made longer when the line needs it` : "With words it lasts as long as they do"}</span></span><input type="number" min={least} max={s.see === "film" ? 15 : 60} value={s.seconds} disabled={locked} onChange={(e) => change(s.id, { seconds: Number(e.target.value), ...(s.see === "film" ? {} : { show: 0 }) })} /></label>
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
              {(s.screens?.length ?? 0) < 4 && <button type="button" className="btn small" disabled={locked} data-drama-add-screen={s.id} onClick={() => void addScreens(s)}>Add a picture…</button>}
            </div>
          )}
        </details>
      </div>
    );
  };

  const peoplePage = (
    <>
      <p className="dim small-text" style={{ margin: 0 }}>Every picture is drawn from these, so get them right first. The voices are free; in filmed shots people speak with the voice the video AI gives them.</p>
      <div className="st-drama-cast">
        {draft.characters.map((c) => reference(itemOf(board, `character-${c.id}`), c.name, <b>{c.name}</b>, c, (look) => setDraft({ ...draft, characters: draft.characters.map((x) => (x.id === c.id ? { ...x, look } : x)) }),
          <VoiceSelect of={c.name} voice={c.voice} language={draft.language} disabled={locked} audioUrl={p.audioUrl} onChange={(voice) => void save({ ...draft, characters: draft.characters.map((x) => (x.id === c.id ? { ...x, voice } : x)) })} />))}
        <figure data-drama-reference={NARRATOR}>
          <div className="st-drama-blank">Only heard</div>
          <figcaption><b>Narrator</b><VoiceSelect of="the narrator" voice={draft.narrator} language={draft.language} disabled={locked} audioUrl={p.audioUrl} onChange={(narrator) => void save({ ...draft, narrator })} /></figcaption>
        </figure>
      </div>
      <h3 className="st-drama-step">Props</h3>
      <div className="st-drama-cast props" data-drama-props={props.length}>
        {props.map((x) => {
          const edit = (part: Partial<DramaProp>) => setDraft({ ...draft, props: props.map((y) => (y.id === x.id ? { ...y, ...part } : y)) });
          return reference(
            itemOf(board, `prop-${x.id}`),
            x.name || "the prop",
            <input value={x.name} disabled={locked} maxLength={40} placeholder="Name" aria-label="Name of the prop" data-drama-prop-name={x.id} onChange={(e) => edit({ name: e.target.value })} />,
            x,
            (look) => edit({ look }),
            <button type="button" className="btn small ghost" disabled={locked} data-drama-prop-remove={x.id} onClick={() => setDraft(withoutProp(draft, x.id))}>Remove</button>,
          );
        })}
      </div>
      <div className="st-row">
        {props.length < 8 && <button type="button" className="btn small" disabled={locked} data-drama-prop-add onClick={() => setDraft({ ...draft, props: [...props, { id: newPropId(props), name: "", look: "" }] })}>Add a prop</button>}
        {props.length > 0 && <span className="dim small-text">Put writing on a prop in double quotes in its description. Choose the shots it is in under “More” of a shot.</span>}
      </div>
    </>
  );

  const shotsPage = (
    <>
      <div className="sb-strip" role="group" aria-label="The rhythm of the video: width is time">
        {draft.shots.map((s, n) => (
          <button key={s.id} type="button" className={`${s.see}${s.id === picked ? " on" : ""}`} style={{ flexGrow: board.lengths[s.id] ?? s.seconds }} title={`Shot ${n + 1}, ${board.lengths[s.id] ?? s.seconds} s`} aria-label={`Shot ${n + 1}`} onClick={() => setPicked(s.id)} />
        ))}
      </div>
      <div className="sb-key small-text dim">{SEEN.map((x) => <span key={x.see}><i className={x.see} />{x.short}</span>)}<span>Width is time</span></div>
      <ol className={`sb-cards ${draft.format}`}>
        {draft.shots.map((s, n) => {
          const t = tag(s);
          return (
            <li key={s.id} className={s.id === picked ? "on" : undefined} data-drama-shot={s.id} data-see={s.see} data-state={itemOf(board, s.id)?.state} data-picture={itemOf(board, `picture-${s.id}`)?.state}>
              {chosen !== null && choosable(board).some((i) => i.id === s.id) && <input type="checkbox" className="sb-pick" checked={chosen.includes(s.id)} aria-label={`Film shot ${n + 1}`} data-drama-pick={s.id} onChange={(e) => setChosen(e.target.checked ? [...chosen, s.id] : chosen.filter((x) => x !== s.id))} />}
              <button type="button" className="sb-card" aria-pressed={s.id === picked} onClick={() => setPicked(s.id === picked ? null : s.id)}>
                <span className={`sb-face ${draft.format}`}>
                  {face(s)}
                  <span className="sb-n">{n + 1} · {board.lengths[s.id] ?? s.seconds} s</span>
                  <span className={`sb-kind ${s.see}`}>{SEEN.find((x) => x.see === s.see)?.short}</span>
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

  const samplePage = (
    <div className="sample-bar" role="status" data-sample-bar={waiting.length}>
      <span>
        <b>{waiting.length ? "Sample" : "Everything is made"}</b>{" "}
        <span className="dim">
          {running
            ? `${made} of ${board.items.length} made. New shots come in by themselves.`
            : next && next.stage !== "shots"
              ? "Some pictures are still missing. Draw them on the storyboard first."
              : waiting.length
                ? `${count(waiting.length, "shot")} to be filmed ${waiting.length === 1 ? "is" : "are"} still a picture with a stand-in voice. See if the story works before you pay for filming.`
                : "This is the whole video. Fine cuts, music and subtitles are on the Timeline."}
        </span>
      </span>
      <span className="spacer" />
      {p.at && draft.shots.some((s) => s.id === p.at) && <button type="button" className="btn" data-sample-change onClick={() => (setPeople(false), setPicked(p.at), void p.onPage("drama", false))}>Change this shot</button>}
      {!running && next?.stage === "shots" && choosable(board).length > 2 && <button type="button" className="btn" data-sample-two onClick={() => askFilm(choosable(board).slice(0, 2))}>Film 2 to try · {dollars(cents(choosable(board).slice(0, 2).reduce((n, i) => n + i.usd, 0)))}</button>}
      {!running && next?.stage === "shots" && <button type="button" className="btn primary" data-sample-all onClick={() => askFilm(null)}>Film {waiting.length > 1 ? `all ${waiting.length}` : "it"} · {dollars(board.price.shots)}</button>}
      {!running && next && next.stage !== "shots" && <button type="button" className="btn primary" onClick={() => void p.onPage("drama", false)}>Back to the storyboard</button>}
    </div>
  );

  return (
    <>
      {p.page === "sample" && samplePage}
      <div className="drama-page" hidden={p.page !== "drama"} data-drama="board">
        <div className="drama-main">
          <div className="st-row">
            <h2 className="drama-title">{board.drama.title}</h2>
            <span className="dim small-text" data-drama-size>{count(draft.shots.length, "shot")} · about {board.length} s · {draft.format === "landscape" ? "16:9" : "9:16"}</span>
            <span className="spacer" />
            {chosen === null && choosable(board).length > 1 && <button type="button" className="btn small" disabled={locked || dirty || !hasKey} data-drama-choose onClick={() => (setPeople(false), setPicked(null), setChosen([]))}>Film some first…</button>}
            {unchecked(board).length > 0 && <button type="button" className="btn small" disabled={locked || dirty} data-drama-check-all title="The AI looks at people, props, writing and places, and listens to the lines" onClick={() => void checkAll()}>Check {count(unchecked(board).length, "item")}{other ? "" : ` · about ${formatUsd(aiUsd.checkUsd * unchecked(board).length)}`}</button>}
            <div className="segmented" role="group" aria-label="Part of the storyboard">
              <button type="button" className={`seg${people ? "" : " active"}`} aria-pressed={!people} data-drama-shots onClick={() => setPeople(false)}>Shots</button>
              <button type="button" className={`seg${people ? " active" : ""}`} aria-pressed={people} data-drama-people onClick={() => (setPicked(null), setPeople(true))}>People and voices</button>
            </div>
          </div>
          {people ? peoplePage : shotsPage}
        </div>

        <aside className="drama-side" aria-label={open ? `Shot ${at + 1}` : "The storyboard"}>
          <div className="drama-side-body">
            {open ? shotPanel(open) : !plan && busy !== "change" && advicePanel}
            {wordsBox}
            {!open && filesPanel}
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
                <label className="small-text st-drama-checking"><input type="checkbox" checked={check} data-drama-checking onChange={(e) => setCheck(e.target.checked)} /> Have the AI check the result{ask.stage === "shots" ? ": complete lines, the same people and props. Problems are marked, never filmed again by themselves" : `: wrong pictures are drawn again, at most twice${ask.spare > 0 ? `, from the extra ${dollars(ask.spare)}` : ""}`}.{other ? "" : ` About ${formatUsd(aiUsd.checkUsd * ask.count)} of Claude credit.`}</label>
                <div className="st-row">
                  <button type="button" className="btn ghost" onClick={() => setAsk(null)}>Back</button>
                  <button type="button" className="btn primary" data-drama-confirm onClick={() => void start()}>Pay and start</button>
                </div>
              </div>
            ) : dirty ? (
              <>
                <p className="dim">Only what you changed has to be made again.</p>
                <div className="st-row">
                  <button type="button" className="btn ghost" disabled={locked} onClick={() => setDraft(board.drama)}>Discard</button>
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
                <span className="field-label">How much is filmed</span>
                <div className="segmented sb-much" role="group" aria-label="How much is filmed">
                  {MUCH.map(({ much, label }) => {
                    const a = board.amounts[much];
                    return (
                      <button key={much} type="button" className={`seg${a.on ? " active" : ""}`} aria-pressed={!!a.on} disabled={locked || !!a.why} title={a.why ?? `${a.filmed} filmed`} data-drama-much={much} onClick={() => !a.on && void save(asFilmed(draft, much))}>
                        {label}<small>{a.usd === null ? "not possible" : dollars(a.usd)}</small>
                      </button>
                    );
                  })}
                </div>
                <div className="st-row">
                  <span className="dim">{draft.shots.filter((s) => s.see === "film").length} of {count(draft.shots.length, "shot")} on film</span>
                  <span className="spacer" />
                  <b className="sb-sum" data-drama-sum>{sum > 0 ? `${dollars(sum)} to pay` : "Nothing to pay"}</b>
                </div>
                <p className="dim" data-drama-spent>{board.sentUsd > 0 ? `Sent to fal.ai so far: ${dollars(board.sentUsd)} at list prices.` : "Nothing is paid yet."}{next && !hasKey ? " Add your fal.ai key to draw and film." : ""}</p>
                <div className="st-row">
                  {next && (
                    <button type="button" className={`btn${next.stage === "shots" ? "" : " primary"}`} disabled={!hasKey || locked} data-drama-make title={hasKey ? undefined : "Add your fal.ai key first"} onClick={() => setAsk({ stage: next.stage, usd: next.usd, spare: spare(next.stage, next.usd, false), count: board.items.filter((i) => stageOf(i) === next.stage && i.state !== "done" && i.state !== "unclear").length, what: next.label })}>
                      {next.label} · {dollars(next.usd)}
                    </button>
                  )}
                  <button type="button" className={`btn${!next || next.stage === "shots" ? " primary" : ""}`} disabled={locked} data-drama-sample onClick={() => goTo("sample")}>{busy === "open" ? "Putting it together…" : waiting.length || next ? "Watch the sample" : "Watch the video"}</button>
                </div>
              </>
            )}
          </div>
        </aside>
        {big && (
          <button type="button" className="st-drama-big" data-drama-big aria-label={`Close the large picture of ${big.name}`} onClick={() => setBig(null)}>
            <img src={url(big.file)} alt={big.name} />
          </button>
        )}
        {library && open && (
          <StockDialog dir={dir} timelineJson={JSON.stringify({ resolution: draft.format === "landscape" ? { width: 1920, height: 1080 } : { width: 1080, height: 1920 } })} onClose={() => setLibrary(false)}
            onAdded={(path) => (setLibrary(false), p.onFiles(), choose(open.id, { see: "own", own: path, phone: false }))} />
        )}
      </div>
    </>
  );
};
