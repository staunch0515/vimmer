// The one box a video starts from, on Home and in a project whose storyboard is still to be
// written: a text of any kind, the user's own pictures and clips, web pages, tables and finished
// videos, mixed freely, an optional style, and "Plan the video". The AI then chooses for every
// shot what is seen and who speaks; all of it is changed on the storyboard (DramaPage.tsx).
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useOtherAi } from "../otherAi";
import { errorText, useStudioApi } from "./api";
import { addresses, asAddress, boxTokens, count, dramaApi, isScript, scriptSeconds, secondsIn, shapeIn, wishOf, type BoxItem, type Format, type OwnStyle, type PlanRequest, type Series } from "./drama";
import { keepItems, keepText, keptItems, keptText } from "./draft";
import { takeDrops } from "./drops";
import { formatUsd } from "./format";
import { guessLang } from "./GenerateDialog";
import { FIRST_STYLES, STYLES, type StyleTile } from "./styles";
import type { Lang } from "./types";

const LANGS: { value: Lang; label: string }[] = [
  { value: "zh", label: "Chinese" },
  { value: "ja", label: "Japanese" },
  { value: "en", label: "English" },
];
const LENGTHS = [15, 30, 45, 60, 90];
/** `MAX_FILES` in drama_material.rs. */
const MOST = 24;
/** A text shorter than this leaves questions open. */
const SHORT = 80;
const KIND = { image: "Picture", video: "Clip", table: "Table", page: "Web page" };

/** A page's host, a file's name. */
const shortName = (source: string): string => {
  const parts = source.replace(/^https?:\/\//, "").split(/[\\/]/).filter(Boolean);
  return (source.startsWith("http") ? parts[0] : parts.at(-1)) ?? source;
};

type Props = {
  /** What was asked for before, when planning it did not work. */
  before?: PlanRequest | null;
  busy: boolean;
  /** Resolves when it is under way. Rejects with the reason. */
  onPlan: (request: PlanRequest) => Promise<void>;
};

const Tile = ({ tile, on, busy, onPick, onRemove }: { tile: StyleTile; on: boolean; busy: boolean; onPick: () => void; onRemove?: () => void }) => (
  <div className="plan-tile-wrap">
    <button type="button" className="plan-tile" aria-pressed={on} disabled={busy} data-plan-style={tile.id || "auto"} onClick={onPick}>
      <span className="plan-rhythm" aria-hidden>{tile.shots.map(([see, w], n) => <i key={n} className={see} style={{ flexGrow: w }} />)}</span>
      <b>{tile.name}</b>
      <span>{tile.hint}</span>
    </button>
    {onRemove && <button type="button" className="plan-tile-x" disabled={busy} aria-label={`Remove the style ${tile.name}`} onClick={onRemove}>×</button>}
  </div>
);

export const PlanBox = ({ before, busy, onPlan }: Props) => {
  const api = useStudioApi();
  const other = useOtherAi();
  const [text, write] = useState(() => before?.material || keptText("drama"));
  const [items, setItems] = useState<BoxItem[]>(keptItems);
  const [looking, setLooking] = useState<{ source: string; name: string }[]>([]);
  const [address, setAddress] = useState<string | null>(null);
  /** Chosen by hand; null: as the text itself looks. */
  const [followed, setFollow] = useState<boolean | null>(before?.follow ?? null);
  const script = useMemo(() => isScript(text), [text]);
  const follow = followed ?? script;
  const [chosen, setChosen] = useState<Lang | null>(before?.language ?? null);
  const [seconds, setSeconds] = useState(before?.seconds ?? 45);
  const [shaped, setFormat] = useState<Format | null>(before?.format ?? null);
  const shape = useMemo(() => shapeIn(text), [text]);
  const format = shaped ?? shape ?? "portrait";
  const [style, setStyle] = useState(before?.style ?? "");
  const [mine, setMine] = useState<OwnStyle[]>([]);
  /** The series the video belongs to; "": none. */
  const [inSeries, setInSeries] = useState(before?.series ?? "");
  const [series, setSeries] = useState<Series[]>([]);
  useEffect(() => void dramaApi.series().then(setSeries, (e) => setError(errorText(e))), []);
  const [all, setAll] = useState(false);
  const [who, setWho] = useState(() => keptText("drama-who"));
  const [remember, setRemember] = useState(() => keptText("drama-remember"));
  const [usd, setUsd] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const language = chosen ?? (text.trim() ? guessLang(text) : "zh");
  const textNow = useRef(text);
  const setText = useCallback((t: string) => {
    textNow.current = t;
    write(t);
    keepText("drama", t);
  }, []);
  const itemsNow = useRef(items);
  const change = useCallback((next: (items: BoxItem[]) => BoxItem[]) => {
    itemsNow.current = next(itemsNow.current);
    setItems(itemsNow.current);
    keepItems(itemsNow.current);
  }, []);
  const tokens = boxTokens(items);
  useEffect(() => {
    const t = window.setTimeout(() => void dramaApi.writeEstimate(text, follow, tokens).then(setUsd, () => setUsd(null)), 250);
    return () => window.clearTimeout(t);
  }, [text, follow, tokens]);
  useEffect(() => void dramaApi.styles().then(setMine, (e) => setError(errorText(e))), []);

  /** What was taken out while it was still being looked at. */
  const taken = useRef(new Set<string>());
  const pending = useRef(new Set<string>());
  const add = useCallback(
    async (sources: string[]) => {
      const fresh = [...new Set(sources)].filter((s) => !pending.current.has(s) && !itemsNow.current.some((i) => i.source === s));
      const room = Math.max(0, MOST - itemsNow.current.length - pending.current.size);
      setError(fresh.length > room ? `The box holds ${MOST} files and pages. The rest was left out.` : null);
      const problems: string[] = [];
      await Promise.all(
        fresh.slice(0, room).map(async (source) => {
          taken.current.delete(source);
          pending.current.add(source);
          setLooking((l) => [...l, { source, name: shortName(source) }]);
          try {
            const { text: words, ...found } = await dramaApi.look(source);
            if (taken.current.has(source)) return;
            if (found.kind === "text") setText((textNow.current.trim() ? `${textNow.current.trimEnd()}\n\n` : "") + (words ?? ""));
            else change((now) => [...now, { ...found, kind: found.kind as BoxItem["kind"], learn: false }]);
          } catch (e) {
            if (!taken.current.has(source)) problems.push(errorText(e));
          } finally {
            pending.current.delete(source);
            setLooking((l) => l.filter((x) => x.source !== source));
          }
        }),
      );
      if (problems.length) setError(problems.join("\n"));
    },
    [change, setText],
  );
  const locked = useRef(busy);
  locked.current = busy;
  useEffect(() => takeDrops((on) => api.onFilesDropped(on), (paths) => void (locked.current || add(paths)), true), [api, add]);

  const addFiles = async () => {
    setError(null);
    try {
      await add(await api.pickMaterialFiles());
    } catch (e) {
      setError(errorText(e));
    }
  };
  const addAddress = () => {
    const url = asAddress(address ?? "");
    if (!url) return setError("That is not a web address. It looks like example.com/page.");
    setAddress(null);
    void add([url]);
  };
  const unread = addresses(text).filter((u) => !items.some((i) => i.source === u) && !looking.some((l) => l.source === u)).slice(0, 3);
  const used = items.filter((i) => !i.learn);
  const something = !!text.trim() || used.length > 0;
  const ask = !follow && something && text.trim().length < SHORT;
  const ready = follow ? !!text.trim() : something;
  const plan = async () => {
    if (!ready || busy || looking.length) return;
    setError(null);
    try {
      // Kling speaks no Japanese.
      await onPlan({
        material: text, follow, language, seconds, format, wish: ask ? wishOf(who, remember) : "", model: language === "ja" ? "seedance" : series.find((s) => s.id === inSeries)?.model ?? "kling",
        materials: items.map(({ kind, source, name, learn }) => ({ kind, source, name, learn })), style: follow ? "" : style, series: inSeries,
      });
    } catch (e) {
      setError(errorText(e));
    }
  };
  const pickSeries = (s: Series | null) => {
    setInSeries(s?.id ?? "");
    if (!s) return;
    setFormat(s.format);
    setChosen(s.language);
  };
  const pickMine = (s: OwnStyle) => {
    setStyle(s.id);
    setFormat(s.format);
    setSeconds(LENGTHS.reduce((a, b) => (Math.abs(b - s.seconds) < Math.abs(a - s.seconds) ? b : a)));
  };

  /** The user's own right after "Let Vimmer decide"; the chosen one is never hidden. */
  const every: (StyleTile | OwnStyle)[] = [STYLES[0], ...mine, ...STYLES.slice(1)];
  const chosenAt = every.findIndex((s) => s.id === style);
  const tiles = all ? every : chosenAt < FIRST_STYLES ? every.slice(0, FIRST_STYLES) : [...every.slice(0, FIRST_STYLES - 1), every[chosenAt]];

  return (
    <form className="plan" data-plan onSubmit={(e) => (e.preventDefault(), void plan())}>
      <header className="plan-head">
        <h1>What do you want people to remember?</h1>
        <p className="dim" data-plan-usd>{other ? `${other.model} plans it, at its own price.` : `Planning uses about ${formatUsd(usd ?? 0)} of Claude credit.`} Nothing is drawn or filmed before you see the storyboard and its price.</p>
      </header>
      <div className={`plan-main${follow ? " alone" : ""}`}>
        <div className="plan-box">
          {(items.length > 0 || looking.length > 0) && (
            <ul className="plan-items" data-plan-items={items.length} aria-label="Your material">
              {items.map((i) => (
                <li key={i.source} data-plan-item={i.kind} title={i.source}>
                  {i.thumb ? <img src={i.thumb} alt="" /> : <span className="plan-kind" aria-hidden>{i.kind === "table" ? "▦" : i.kind === "page" ? "◍" : "▣"}</span>}
                  <span className="plan-item-name"><b>{i.name}</b><span>{KIND[i.kind]}{i.note && `, ${i.note}`}</span></span>
                  {i.kind === "video" && (
                    <select aria-label={`What ${i.name} is for`} value={i.learn ? "learn" : "use"} disabled={busy} data-plan-learn onChange={(e) => change((now) => now.map((x) => (x.source === i.source ? { ...x, learn: e.target.value === "learn" } : x)))}>
                      <option value="use">Use its pictures</option>
                      <option value="learn">Learn how it is built</option>
                    </select>
                  )}
                  <button type="button" className="plan-x" disabled={busy} aria-label={`Take out ${i.name}`} onClick={() => change((now) => now.filter((x) => x.source !== i.source))}>×</button>
                </li>
              ))}
              {looking.map((l) => (
                <li key={l.source} data-plan-item="looking" role="status">
                  <span className="plan-kind"><span className="spinner" aria-hidden /></span>
                  <span className="plan-item-name"><b>{l.name}</b><span>{/^https?:/.test(l.source) ? "Reading the page…" : "Looking…"}</span></span>
                  <button type="button" className="plan-x" aria-label={`Take out ${l.name}`} onClick={() => (taken.current.add(l.source), pending.current.delete(l.source), setLooking((x) => x.filter((y) => y.source !== l.source)))}>×</button>
                </li>
              ))}
            </ul>
          )}
          <textarea
            aria-label="What the video is about"
            data-plan-text
            placeholder={follow ? "Paste your script. Write lines as “Name: words”." : items.length ? "Anything to add? What happened, what is on offer, who it is for. You can leave this empty." : "Say what the video is about, or paste any text: an announcement, an article, notes. You can also say who it is for and what should happen in it."}
            maxLength={20000}
            disabled={busy}
            value={text}
            onChange={(e) => setText(e.target.value)}
            onPaste={(e) => {
              // An address alone is a page to read, not a text.
              const url = e.clipboardData.getData("text").trim();
              if (/^https?:\/\/\S+$/.test(url) && asAddress(url)) (e.preventDefault(), void add([url]));
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) (e.preventDefault(), void plan());
            }}
          />
          {address !== null && (
            <div className="plan-row">
              <input autoFocus className="plan-address" value={address} placeholder="example.com/page" aria-label="Web address" data-plan-address onChange={(e) => setAddress(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") (e.preventDefault(), addAddress());
                  if (e.key === "Escape") (e.stopPropagation(), setAddress(null));
                }} />
              <button type="button" className="btn" disabled={!address.trim()} data-plan-read onClick={addAddress}>Read this page</button>
              <button type="button" className="btn ghost" onClick={() => setAddress(null)}>Cancel</button>
            </div>
          )}
          {unread.length > 0 && !busy && (
            <div className="plan-row">
              {unread.map((u) => <button key={u} type="button" className="btn small" data-plan-unread title={u} onClick={() => void add([u])}>Read {u.replace(/^https?:\/\/(www\.)?/, "").slice(0, 40)} too</button>)}
            </div>
          )}
          <div className="plan-row">
            <button type="button" className="btn" disabled={busy} data-plan-file onClick={() => void addFiles()}>Add files…</button>
            <button type="button" className="btn" disabled={busy} data-plan-page onClick={() => (setError(null), setAddress((a) => a ?? ""))}>Add a web page…</button>
            {!items.length && <span className="dim small-text plan-hint">Photos, clips, a finished video, a table, a text. Or drop them here.</span>}
          </div>
          {ask && (
            <div className="plan-ask" data-plan-ask>
              <label className="field"><span className="field-label">Who is it for? <span className="dim">Optional</span></span><input value={who} maxLength={200} disabled={busy} placeholder="For example: families living nearby" data-plan-who onChange={(e) => (setWho(e.target.value), keepText("drama-who", e.target.value))} /></label>
              <label className="field"><span className="field-label">What should they remember? <span className="dim">Optional</span></span><input value={remember} maxLength={300} disabled={busy} placeholder="For example: Wednesdays, 20% off everything" data-plan-remember onChange={(e) => (setRemember(e.target.value), keepText("drama-remember", e.target.value))} /></label>
            </div>
          )}
          {((followed === null && script) || (shaped === null && shape)) && (
            <p className="dim small-text" role="status" data-plan-script>
              {followed === null && script && "This looks like your own script, so every line is kept. If it is only material, choose “Let Vimmer write it”. "}
              {shaped === null && shape && `${shape === "landscape" ? "16:9" : "9:16"} is taken from your text.`}
            </p>
          )}
          <div className="plan-row plan-options">
            <select aria-label="What your text is" value={follow ? "follow" : "free"} disabled={busy} data-plan-follow onChange={(e) => setFollow(e.target.value === "follow")}>
              <option value="free">Let Vimmer write it</option>
              <option value="follow">It is my script: keep every line</option>
            </select>
            {follow ? (
              <span className="dim small-text" data-plan-length>{text.trim() ? (secondsIn(text) ? `Your script says ${secondsIn(text)} seconds; the storyboard shows how long its lines take` : `About ${scriptSeconds(text, language)} seconds, as long as your script`) : "As long as your script"}</span>
            ) : (
              <select aria-label="Length" value={seconds} disabled={busy} onChange={(e) => setSeconds(Number(e.target.value))}>
                {LENGTHS.map((s) => <option key={s} value={s}>About {s} seconds</option>)}
              </select>
            )}
            <select aria-label="Shape" value={format} disabled={busy} data-plan-format onChange={(e) => setFormat(e.target.value as Format)}>
              <option value="portrait">Upright, 9:16</option>
              <option value="landscape">Wide, 16:9</option>
            </select>
            <select aria-label="Language of the video" value={language} disabled={busy} data-plan-language onChange={(e) => setChosen(e.target.value as Lang)}>
              {LANGS.map((l) => <option key={l.value} value={l.value}>{l.label}</option>)}
            </select>
            <span className="spacer" />
            <button type="submit" className="btn primary" disabled={!ready || busy || looking.length > 0} data-plan-go>{busy ? "Planning…" : "Plan the video"}</button>
          </div>
        </div>
        {!follow && (
          <section className="plan-side" aria-label="Style">
            <div className="plan-styles-head">
              <b>Style</b>
              <span className="spacer" />
              <button type="button" className="btn ghost small" disabled={busy} aria-expanded={all} data-plan-more-styles onClick={() => setAll(!all)}>{all ? "Fewer styles" : "More styles"}</button>
            </div>
            <div className="plan-tiles" role="group" aria-label="Style">
              {tiles.map((s) => "seconds" in s ? (
                <Tile key={s.id} tile={{ ...s, hint: `Yours, ${s.shots.length} shots in ${Math.round(s.seconds)} s` }} on={style === s.id} busy={busy} onPick={() => pickMine(s)}
                  onRemove={() => {
                    if (style === s.id) setStyle("");
                    void dramaApi.removeStyle(s.id).then(setMine, (e) => setError(errorText(e)));
                  }} />
              ) : <Tile key={s.id} tile={s} on={style === s.id} busy={busy} onPick={() => setStyle(s.id)} />)}
            </div>
          </section>
        )}
      </div>
      {series.length > 0 && (
        <section className="plan-styles">
          <div className="plan-styles-head"><b>Series</b> <span className="dim">The same people, voices and places as in its other videos. One sentence of what happens is enough.</span></div>
          <div className="plan-tiles" role="group" aria-label="Series">
            <div className="plan-tile-wrap"><button type="button" className="plan-tile" aria-pressed={!inSeries} disabled={busy} data-plan-series="none" onClick={() => pickSeries(null)}><b>None</b><span>A video of its own</span></button></div>
            {series.map((s) => (
              <div key={s.id} className="plan-tile-wrap">
                <button type="button" className="plan-tile" aria-pressed={inSeries === s.id} disabled={busy} data-plan-series={s.id} onClick={() => pickSeries(s)}>
                  <span className="plan-faces" aria-hidden>{s.people.slice(0, 5).map((x) => (x.face ? <img key={x.id} src={x.face} alt="" /> : <i key={x.id}>{x.name.slice(0, 1)}</i>))}</span>
                  <b>{s.name}</b>
                  <span>{s.people.slice(0, 3).map((x) => x.name).join(", ")}{s.people.length > 3 ? "…" : ""} · {count(s.episodes, "video")}</span>
                </button>
                <button type="button" className="plan-tile-x" disabled={busy} aria-label={`Remove the series ${s.name}`}
                  onClick={() => void api.confirm(`Move the series “${s.name}” to the Trash? Its videos stay.`, "Move to Trash").then(async (yes) => {
                    if (!yes) return;
                    setSeries(await dramaApi.removeSeries(s.id));
                    if (inSeries === s.id) setInSeries("");
                  }).catch((e) => setError(errorText(e)))}>×</button>
              </div>
            ))}
          </div>
        </section>
      )}
      {error && <div className="st-result bad" role="alert" style={{ whiteSpace: "pre-wrap" }}><div>{error}</div></div>}
    </form>
  );
};
