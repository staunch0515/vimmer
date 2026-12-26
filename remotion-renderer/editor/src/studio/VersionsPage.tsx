// "Versions" of a storyboard: the same video in another shape or language, shorter, with another
// opening, or one for each row of a table. Each is a project of its own, a copy in which what looks
// the same is made already. Changes in words ask the AI, whose price stands on the button.
import { useCallback, useEffect, useState, useSyncExternalStore } from "react";
import { errorText, useStudioApi } from "./api";
import { count, dollars, dramaApi, remakeUsd, rowsChosen, type DramaView, type RowsPlan, type Version, type VersionWish } from "./drama";
import { exportJobs, exportMany, exporting, stopExports, subscribeExports } from "./exportMany";
import type { Lang } from "./types";

const LANGUAGES: { id: Lang; label: string }[] = [{ id: "zh", label: "Chinese" }, { id: "en", label: "English" }, { id: "ja", label: "Japanese" }];
const shorter = (s: number) => `Make this a version of about ${s} seconds. Keep what must be remembered, the offers and the strongest moment; take out or join the other shots. It begins with something that makes people stay and ends clearly.`;
const OPENING = "Give this video a quite different opening: other first seconds, with another reason to stay (a question, a surprise or the result first). Change only the first one or two shots, and what must fit them after that.";

type Props = {
  dir: string;
  board: DramaView;
  /** The storyboard cannot be copied just now: something is made or not saved. */
  locked: boolean;
  /** What a change by the AI costs, in words ("" for another AI service). */
  price: string;
  beforeWork: () => Promise<void>;
  onOpen: (dir: string) => void;
};

export const VersionsPage = ({ dir, board, locked, price, beforeWork, onOpen }: Props) => {
  const api = useStudioApi();
  const [all, setAll] = useState<Version[] | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  /** The AI works on it: that can be stopped. */
  const [asking, setAsking] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [made, setMade] = useState<Version["dir"][]>([]);
  const [words, setWords] = useState("");
  const [file, setFile] = useState<string | null>(null);
  const [table, setTable] = useState<RowsPlan | null>(null);
  const [find, setFind] = useState<string[]>([]);
  const [ticked, setTicked] = useState<number[]>([]);
  const [out, setOut] = useState<string[] | null>(null);
  const jobs = useSyncExternalStore(subscribeExports, exportJobs);

  const read = useCallback(() => dramaApi.versions(dir).then(setAll, (e) => (setAll([]), setError(errorText(e)))), [dir]);
  useEffect(() => void read(), [read]);
  const attempt = async (what: string, work: () => Promise<void>) => {
    setBusy(what);
    setError(null);
    try {
      await work();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(null);
    }
  };
  const make = (what: string, wish: Omit<VersionWish, "dir" | "what">) =>
    attempt(what, async () => {
      setAsking(!!(wish.language || wish.change));
      await beforeWork();
      const p = await dramaApi.version({ dir, what, ...wish });
      setMade([p.dir]);
      setWords("");
      await read();
    });
  /** What each row would be, with these words to replace; none: Vimmer finds them. */
  const look = async (source: string, words?: string[]) => {
    const r = await dramaApi.rows(dir, source, words);
    setFile(source);
    setTable(r);
    setFind(r.columns.map((c) => c.find));
    setTicked(rowsChosen(r));
  };
  const pick = () =>
    attempt("table", async () => {
      const source = (await api.pickMaterialFiles()).find((f) => /\.(csv|tsv|xlsx|xlsm|xls|ods)$/i.test(f));
      if (source) await look(source);
    });
  const again = () => file && table && find.some((f, n) => f !== table.columns[n].find) && void attempt("table", () => look(file, find));
  const makeRows = () =>
    attempt("rows", async () => {
      if (!file || !table) return;
      await beforeWork();
      const r = await dramaApi.makeRows(dir, file, find, ticked);
      setMade(r.flatMap((x) => (x.dir ? [x.dir] : [])));
      const bad = r.filter((x) => x.error).map((x) => `${table.rows[x.row]?.title}: ${x.error}`);
      if (bad.length) setError(bad.join("\n"));
      else setTable(null);
      await read();
    });

  const off = locked || busy !== null;
  const wide = board.drama.format === "landscape";
  const changed = !!table && find.some((f, n) => f !== table.columns[n].find);
  const shot = (id: string) => board.drama.shots.findIndex((s) => s.id === id) + 1;
  const chosen = (all ?? []).filter((v) => out?.includes(v.dir));
  return (
    <div className="versions" data-versions={all?.length}>
      <p className="dim small-text">Each version is a video of its own. What looks the same in it is made already and not paid for again.</p>
      {error && <div className="st-result bad" role="alert" style={{ whiteSpace: "pre-wrap" }}><div>{error}</div></div>}
      <ul className="versions-list">
        {(all ?? []).map((v) => {
          const job = jobs.find((j) => j.dir === v.dir)?.state;
          return (
            <li key={v.dir} data-version={v.name} className={made.includes(v.dir) ? "new" : undefined}>
              {out && <input type="checkbox" checked={out.includes(v.dir)} aria-label={`Export ${v.name}`} onChange={(e) => setOut(e.target.checked ? [...out, v.dir] : out.filter((x) => x !== v.dir))} />}
              <span className="versions-name"><b>{v.name}</b><span className="dim small-text">{v.what || "The first one"} · {v.orientation === "landscape" ? "16:9" : "9:16"}{v.durationMs > 0 && v.what !== "" ? ` · ${Math.round(v.durationMs / 1000)} s` : ""}</span></span>
              {made.includes(v.dir) && <span className="st-tag ok">New</span>}
              {job && <span className="small-text dim" data-export={typeof job === "string" ? job : "output" in job ? "done" : "failed"} title={typeof job !== "string" && "error" in job ? job.error : undefined}>{job === "waiting" ? "Waiting" : job === "running" ? "Exporting…" : "output" in job ? "✓ Exported" : "Not exported"}</span>}
              {job && typeof job !== "string" && "output" in job && <button type="button" className="btn small ghost" onClick={() => void api.reveal(job.output).catch((e) => setError(errorText(e)))}>Show the file</button>}
              {v.dir === dir ? <span className="dim small-text">This one</span> : <button type="button" className="btn small" data-version-open onClick={() => onOpen(v.dir)}>Open</button>}
            </li>
          );
        })}
      </ul>
      {(all?.length ?? 0) > 1 && (
        <div className="st-row">
          {exporting() ? <button type="button" className="btn small" onClick={stopExports}>Stop exporting</button>
            : out === null ? <button type="button" className="btn small" disabled={off} data-versions-export onClick={() => setOut(all!.map((v) => v.dir))}>Export several…</button>
            : (
              <>
                <button type="button" className="btn small primary" disabled={!chosen.length || off} data-versions-export-go onClick={() => (setOut(null), setError(null), void beforeWork().then(() => exportMany(chosen.map(({ dir: d, name }) => ({ dir: d, name })))).catch((e) => setError(errorText(e))))}>Export {count(chosen.length, "video")}</button>
                <button type="button" className="btn small ghost" onClick={() => setOut(null)}>Cancel</button>
                <span className="dim small-text">One after the other, each into its own folder. Shots not filmed yet stay pictures.</span>
              </>
            )}
        </div>
      )}

      <h3 className="st-drama-step">Make a version</h3>
      <div className="versions-ways">
        <section>
          <b>Another shape</b>
          <p className="dim small-text">Props, pictures and shots are made anew for it, {dollars(remakeUsd(board))} in all when you want them. Nothing is paid now.</p>
          <button type="button" className="btn small" disabled={off} data-version-shape onClick={() => void make(wide ? "Upright" : "Wide", { format: wide ? "portrait" : "landscape" })}>{wide ? "Upright, 9:16" : "Wide, 16:9"}</button>
        </section>
        <section>
          <b>Another language</b>
          <p className="dim small-text">The pictures stay. Only shots in which people speak are filmed again.</p>
          <div className="st-row">{LANGUAGES.filter((l) => l.id !== board.drama.language).map((l) => <button key={l.id} type="button" className="btn small" disabled={off} data-version-language={l.id} onClick={() => void make(l.label, { language: l.id })}>{l.label}{price}</button>)}</div>
        </section>
        <section>
          <b>Shorter</b>
          <p className="dim small-text">For places where people swipe on sooner. Made from the shots you have.</p>
          <div className="st-row">{[15, 30].filter((s) => s < board.length - 4).map((s) => <button key={s} type="button" className="btn small" disabled={off} data-version-short={s} onClick={() => void make(`${s} seconds`, { change: shorter(s) })}>{s} seconds{price}</button>)}{board.length <= 19 && <span className="dim small-text">This one is short already.</span>}</div>
        </section>
        <section>
          <b>Another opening</b>
          <p className="dim small-text">Post both and see which one people watch longer.</p>
          <button type="button" className="btn small" disabled={off} data-version-opening onClick={() => void make("Another opening", { change: OPENING })}>Try one{price}</button>
        </section>
      </div>
      <form className="media-input" onSubmit={(e) => (e.preventDefault(), void make(words.trim().slice(0, 40), { change: words.trim() }))}>
        <input value={words} maxLength={1000} disabled={off} placeholder="Or say what is different: for young people, with more humour" aria-label="What is different in the version" data-version-words onChange={(e) => setWords(e.target.value)} />
        <button type="submit" className="btn small" disabled={off || !words.trim()}>Make it{price}</button>
      </form>

      <h3 className="st-drama-step">One for each row of a table</h3>
      {!table ? (
        <>
          <p className="dim small-text">One line for each shop, product or offer. The words of the row this video is about are replaced by those of the others. Free, without AI.</p>
          <div className="st-row"><button type="button" className="btn small" disabled={off} data-version-table onClick={() => void pick()}>Choose a table…</button></div>
        </>
      ) : (
        <div data-version-rows={table.rows.length} className="versions-table">
          <table>
            <thead><tr><th>Column</th><th>Words it replaces</th><th>Where</th></tr></thead>
            <tbody>
              {table.columns.map((c, n) => (
                <tr key={n}>
                  <td>{c.name || `Column ${n + 1}`}</td>
                  <td><input value={find[n] ?? ""} disabled={off} placeholder="Nothing" aria-label={`Words that ${c.name} replaces`} data-version-find={n} onChange={(e) => setFind(find.map((f, m) => (m === n ? e.target.value : f)))} onBlur={again} onKeyDown={(e) => e.key === "Enter" && again()} /></td>
                  <td className="dim small-text">{!find[n]?.trim() ? "Not used" : find[n] !== c.find ? "…" : !c.uses.length ? "Not in the video" : c.uses[0] === "title" ? "The title" : `Shot${c.uses.length > 1 ? "s" : ""} ${c.uses.map(shot).join(", ")}`}</td>
                </tr>
              ))}
            </tbody>
          </table>
          {!table.columns.some((c) => c.uses.length) && <p className="small-text prefs-hint">None of the table's words are in this video. Write beside a column which words of the video it replaces.</p>}
          <ul className="versions-rows">
            {table.rows.map((r, n) => (
              <li key={n}>
                <label><input type="checkbox" checked={ticked.includes(n)} disabled={off || r.same || !!r.why} data-version-row={n} onChange={(e) => setTicked(e.target.checked ? [...ticked, n].sort((a, b) => a - b) : ticked.filter((x) => x !== n))} /> {r.title}</label>
                <span className={`small-text ${r.why ? "prefs-hint" : "dim"}`}>{r.why ?? (r.same ? "The video you have" : r.usd > 0 ? `${dollars(r.usd)} still to draw or film` : "Nothing to pay")}</span>
              </li>
            ))}
          </ul>
          <div className="st-row">
            <button type="button" className="btn primary" disabled={off || !ticked.length || changed} data-version-rows-make onClick={() => void makeRows()}>{busy === "rows" ? "Making them…" : `Make ${count(ticked.length, "video")}`}</button>
            <button type="button" className="btn ghost" disabled={busy !== null} onClick={() => setTable(null)}>Close the table</button>
          </div>
        </div>
      )}
      {busy && busy !== "table" && busy !== "rows" && (
        <div className="st-row" role="status" data-version-busy><span className="spinner" aria-hidden /> <span className="dim">Making “{busy}”…</span>{asking && <button type="button" className="btn small ghost" onClick={() => void dramaApi.cancel()}>Stop</button>}</div>
      )}
    </div>
  );
};
