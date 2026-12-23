// The built-in photo library's pure parts (BuiltInPhotos.tsx): its categories and its search.
import type { LibraryPhoto } from "./types";

/** The categories, in the order they are offered, by the name shown. */
export const PHOTO_CATEGORIES: Record<string, string> = {
  people: "People",
  work: "Work",
  study: "Study",
  tech: "Phones & computers",
  money: "Money",
  health: "Health & sport",
  life: "Daily life",
  food: "Food",
  city: "City",
  nature: "Nature",
  travel: "Travel",
  japan: "Japan",
  china: "China",
  animals: "Animals",
  music: "Music",
  holiday: "Holidays",
  background: "Backgrounds",
};

/** The categories that have photos, with how many. A category not known here comes last. */
export const categoriesOf = (photos: LibraryPhoto[]): { id: string; name: string; count: number }[] => {
  const ids = [...new Set([...Object.keys(PHOTO_CATEGORIES), ...photos.map((p) => p.category)])];
  return ids
    .map((id) => ({ id, name: PHOTO_CATEGORIES[id] ?? id, count: photos.filter((p) => p.category === id).length }))
    .filter((c) => c.count > 0);
};

/** How well one typed word fits a photo: 3 one of its words, 2 the start of one, 1 inside one, 0 not. */
const fit = (words: string[], typed: string): number => {
  // "books" finds "book" too.
  const forms = /^[a-z]{4,}s$/.test(typed) ? [typed, typed.slice(0, -1)] : [typed];
  return Math.max(0, ...forms.flatMap((f) => words.map((w) => (w === f ? 3 : w.startsWith(f) ? 2 : w.includes(f) ? 1 : 0))));
};

/** The photos that fit every word typed (English, Chinese or Japanese), the best first; of one category, or all. */
export const searchPhotos = (photos: LibraryPhoto[], text: string, category: string | null): LibraryPhoto[] => {
  const typed = text.normalize("NFKC").toLowerCase().split(/[\s,、，。]+/).filter(Boolean);
  return photos
    .filter((p) => !category || p.category === category)
    .map((p) => {
      const words = [...p.words, ...p.title.split(/\s+/), PHOTO_CATEGORIES[p.category] ?? p.category].map((w) => w.normalize("NFKC").toLowerCase());
      const fits = typed.map((t) => fit(words, t));
      return { p, score: fits.some((f) => f === 0) ? -1 : fits.reduce((a, b) => a + b, 0) };
    })
    .filter((x) => x.score >= 0)
    .sort((a, b) => b.score - a.score)
    .map((x) => x.p);
};
