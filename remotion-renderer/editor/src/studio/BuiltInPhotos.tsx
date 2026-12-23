// The photos that come with the app, in the Stock dialog (StockDialog.tsx): browse by category or
// search in English, Chinese or Japanese, and add one to the project. No key and no network; the
// photos are CC0, so there is no credit to show (desktop photo_library.rs).
import { useMemo, useState } from "react";
import { errorText, useStudioApi } from "./api";
import { categoriesOf, searchPhotos } from "./photoSearch";
import type { LibraryPhoto } from "./types";

type Props = { dir: string; photos: LibraryPhoto[]; onAdded: (path: string) => void };

export const BuiltInPhotos = ({ dir, photos, onAdded }: Props) => {
  const api = useStudioApi();
  const [text, setText] = useState("");
  const [category, setCategory] = useState<string | null>(null);
  const [adding, setAdding] = useState<string | null>(null);
  const [added, setAdded] = useState<Record<string, string>>({});
  const [error, setError] = useState<string | null>(null);
  const categories = useMemo(() => categoriesOf(photos), [photos]);
  const shown = useMemo(() => searchPhotos(photos, text, category), [photos, text, category]);

  const add = async (photo: LibraryPhoto) => {
    setAdding(photo.id);
    setError(null);
    try {
      const got = await api.addLibraryPhoto(dir, photo.id);
      setAdded((a) => ({ ...a, [photo.id]: got.path }));
      onAdded(got.path);
    } catch (e) {
      setError(errorText(e));
    }
    setAdding(null);
  };

  return (
    <>
      <input
        type="search"
        className="st-photo-text"
        value={text}
        autoFocus
        placeholder="Search: study, 手机, 桜…"
        aria-label="Search the built-in photos"
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => e.stopPropagation()}
        maxLength={100}
        data-photo-text
      />
      <div className="st-photo-cats" role="group" aria-label="Category">
        {[{ id: null, name: "All", count: photos.length }, ...categories].map((c) => (
          <button key={c.id ?? "all"} className={category === c.id ? "st-photo-cat active" : "st-photo-cat"} aria-pressed={category === c.id} onClick={() => setCategory(c.id)} data-photo-category={c.id ?? "all"}>
            {c.name} <span className="dim">{c.count}</span>
          </button>
        ))}
      </div>
      {error && <div className="st-inline bad" role="alert">{error}</div>}
      {shown.length === 0 ? (
        <p className="dim" data-photo-none>
          No photo fits. Try a simpler word{category ? ", or all categories" : ""}.
        </p>
      ) : (
        <div className="st-stock-grid" data-photo-results>
          {shown.map((p) => {
            const done = added[p.id];
            return (
              <div key={p.id} className="st-stock-item" data-photo={p.id}>
                <button className="st-stock-pic" disabled={!!adding || !!done} onClick={() => void add(p)} title={done ? `Added as ${done}` : `Add to the project (${p.width}×${p.height})`}>
                  <img src={api.fileUrl(p.thumb)} alt={p.title} loading="lazy" />
                  <span className="st-stock-add">{done ? "Added ✓" : adding === p.id ? "Adding…" : "Add"}</span>
                </button>
                <span className="dim st-stock-by">{p.title}</span>
              </div>
            );
          })}
        </div>
      )}
      <p className="dim st-stock-note">These photos come with Vimmer and are free to use in any video, without a credit.</p>
    </>
  );
};
