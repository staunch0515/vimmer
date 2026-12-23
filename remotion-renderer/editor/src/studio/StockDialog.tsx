// "Stock…" in the Assets panel: the photos that come with the app (BuiltInPhotos.tsx, when there
// are any), or search Pexels or Pixabay for free pictures and clips and bring one
// into the project (the shell downloads it, imports it and keeps its credit: desktop stock.rs).
// The libraries ask for a visible link to them wherever results are shown, and for the author's
// credit: both are always on screen here. Results are only shown; a file is fetched when it is
// added.
import { useEffect, useState } from "react";
import { errorText, useStudioApi } from "./api";
import { BuiltInPhotos } from "./BuiltInPhotos";
import { Modal } from "./Modal";
import type { LibraryPhoto, StockItem, StockKind, StockOrientation, StockProvider, StockStatus } from "./types";
import { creditLine, orientationOf } from "./stockFormat";
import "./stock.css";

import { NAMES } from "./stockFormat";
import { isWindows, setVarLine } from "../platform";
const HOMES: Record<StockProvider, string> = { pexels: "https://www.pexels.com", pixabay: "https://pixabay.com" };
const KEY_VARS: Record<StockProvider, string> = { pexels: "PEXELS_API_KEY", pixabay: "PIXABAY_API_KEY" };

const seconds = (s?: number | null) => (s ? `${Math.floor(s / 60)}:${String(Math.round(s % 60)).padStart(2, "0")}` : "");

type Props = {
  dir: string;
  timelineJson: string;
  onClose: () => void;
  /** A file was added (its project path). */
  onAdded: (path: string) => void;
};

export const StockDialog = ({ dir, timelineJson, onClose, onAdded }: Props) => {
  const api = useStudioApi();
  const own = orientationOf(timelineJson);
  const [status, setStatus] = useState<StockStatus | null>(null);
  // The app's own photos: shown first when there are any.
  const [photos, setPhotos] = useState<LibraryPhoto[]>([]);
  const [builtIn, setBuiltIn] = useState(false);
  const [provider, setProvider] = useState<StockProvider>("pexels");
  const [kind, setKind] = useState<StockKind>("image");
  const [shape, setShape] = useState<StockOrientation | "any">(own ?? "any");
  const [text, setText] = useState("");
  const [items, setItems] = useState<StockItem[]>([]);
  const [page, setPage] = useState(1);
  const [more, setMore] = useState(false);
  const [searching, setSearching] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [adding, setAdding] = useState<string | null>(null);
  const [added, setAdded] = useState<Record<string, string>>({});

  useEffect(() => {
    void api.libraryPhotos().then(
      (p) => {
        setPhotos(p);
        setBuiltIn(p.length > 0);
      },
      (e) => setError(errorText(e)),
    );
    void api.stockStatus().then(
      (s) => {
        setStatus(s);
        if (!s.pexels && s.pixabay) setProvider("pixabay");
      },
      (e) => setError(errorText(e)),
    );
  }, [api]);

  const keyed = status ? status[provider] : false;
  const search = async (next = 1) => {
    if (!text.trim()) return;
    setSearching(true);
    setError(null);
    try {
      const got = await api.stockSearch({ provider, kind, text: text.trim(), orientation: shape === "any" ? null : shape, page: next });
      setItems(next === 1 ? got.items : [...items, ...got.items.filter((i) => !items.some((x) => x.id === i.id))]);
      setPage(next);
      setMore(got.more);
    } catch (e) {
      setError(errorText(e));
    }
    setSearching(false);
  };
  // A new library, kind or shape: the old results do not apply.
  useEffect(() => {
    setItems([]);
    setMore(false);
  }, [provider, kind, shape]);

  const add = async (item: StockItem) => {
    const k = `${item.provider}:${item.id}`;
    setAdding(k);
    setError(null);
    try {
      const got = await api.stockImport(dir, item);
      setAdded((a) => ({ ...a, [k]: got.path }));
      onAdded(got.path);
    } catch (e) {
      setError(errorText(e));
    }
    setAdding(null);
  };
  const open = (url: string) => void api.stockOpen(url).catch((e) => setError(errorText(e)));

  return (
    <Modal title="Free stock pictures and clips" onClose={onClose} size="wide">
      <div className="st-stock" data-stock>
        <div className="st-stock-bar">
          <div className="segmented" role="radiogroup" aria-label="Library">
            {photos.length > 0 && (
              <button role="radio" aria-checked={builtIn} className={builtIn ? "seg active" : "seg"} onClick={() => setBuiltIn(true)} data-stock-builtin>
                Built in
              </button>
            )}
            {(["pexels", "pixabay"] as StockProvider[]).map((p) => (
              <button key={p} role="radio" aria-checked={!builtIn && provider === p} className={!builtIn && provider === p ? "seg active" : "seg"} onClick={() => { setBuiltIn(false); setProvider(p); }} data-stock-provider={p}>
                {NAMES[p]}
              </button>
            ))}
          </div>
          {!builtIn && (<>
          <div className="segmented" role="radiogroup" aria-label="Kind">
            {(["image", "video"] as StockKind[]).map((k) => (
              <button key={k} role="radio" aria-checked={kind === k} className={kind === k ? "seg active" : "seg"} onClick={() => setKind(k)} data-stock-kind={k}>
                {k === "image" ? "Photos" : "Videos"}
              </button>
            ))}
          </div>
          <select value={shape} onChange={(e) => setShape(e.target.value as StockOrientation | "any")} aria-label="Shape" data-stock-shape>
            <option value="any">Any shape</option>
            <option value="landscape">Landscape{own === "landscape" ? " (like the video)" : ""}</option>
            <option value="portrait">Portrait{own === "portrait" ? " (like the video)" : ""}</option>
            <option value="square">Square{own === "square" ? " (like the video)" : ""}</option>
          </select>
          </>)}
        </div>
        {builtIn ? <BuiltInPhotos dir={dir} photos={photos} onAdded={onAdded} /> : (<>
        {status && !keyed ? (
          <div className="st-stock-nokey" data-stock-nokey>
            <p>
              {NAMES[provider]} needs a free API key. Get one at {HOMES[provider].replace("https://", "")}, {isWindows ? <>then run this line in a terminal (Windows keeps it in your environment variables) and search again:</> : <>then add this line to <code>~/.zshrc</code> and search again:</>}
            </p>
            <pre>{setVarLine(KEY_VARS[provider], "your-key")}</pre>
          </div>
        ) : (
          <form
            className="st-stock-search"
            onSubmit={(e) => {
              e.preventDefault();
              void search(1);
            }}
          >
            <input
              type="search"
              value={text}
              autoFocus
              placeholder={kind === "image" ? "What the picture shows: harbour at dawn, 東京 夜景…" : "What the clip shows: city traffic at night…"}
              onChange={(e) => setText(e.target.value)}
              onKeyDown={(e) => e.stopPropagation()}
              maxLength={100}
              data-stock-text
            />
            <button className="btn primary small" type="submit" disabled={searching || !text.trim()} data-stock-go>
              {searching ? "Searching…" : "Search"}
            </button>
          </form>
        )}
        <div className="st-stock-credit">
          {/* The libraries' terms: a visible link to them wherever their results are shown. */}
          <button className="link" onClick={() => open(HOMES[provider])} data-stock-home>
            {provider === "pexels" ? "Photos provided by Pexels" : "Images and videos from Pixabay"}
          </button>
          <span className="dim"> · Free to use under the library's license; the author's credit is kept with the file.</span>
        </div>
        {error && <div className="st-inline bad" role="alert">{error}</div>}
        <div className="st-stock-grid" data-stock-results>
          {items.map((item) => {
            const k = `${item.provider}:${item.id}`;
            const done = added[k];
            return (
              <div key={k} className="st-stock-item" data-stock-item={item.id}>
                <button className="st-stock-pic" disabled={!!adding || !!done} onClick={() => void add(item)} title={done ? `Added as ${done}` : `Add to the project (${item.downloadWidth}×${item.downloadHeight})`}>
                  <img src={item.thumb} alt={item.alt} loading="lazy" />
                  {item.kind === "video" && <span className="st-stock-len">{seconds(item.durationS)}</span>}
                  <span className="st-stock-add">{done ? "Added ✓" : adding === k ? "Adding…" : "Add"}</span>
                </button>
                <button className="link st-stock-by" onClick={() => open(item.pageUrl || item.authorUrl)} title="Open its page">
                  {creditLine(item)}
                </button>
              </div>
            );
          })}
        </div>
        {items.length > 0 && more && (
          <button className="btn ghost small st-stock-more" disabled={searching} onClick={() => void search(page + 1)} data-stock-more>
            More
          </button>
        )}
        <p className="dim st-stock-note">
          Stock pictures show other places and people: for a listing or a product, use your own photos.
        </p>
        </>)}
      </div>
    </Modal>
  );
};
