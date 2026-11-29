// The scene picker's pure parts (SceneLibraryDialog.tsx): which scene templates a video is offered,
// how they are grouped, how a card and the fitting are described, and what a field shows.
import type { SceneFit, SceneFormat, SceneTemplateInfo, TemplateSlot } from "./types.ts";

/** The categories in the picker's order (vimmer-storyboard `scene_template::CATEGORIES`); others follow. */
export const CATEGORIES = ["Titles", "Text", "Lists and steps", "Numbers and charts", "Pictures", "People", "Endings"];

/** The slot whose blank value is the video's accent (`scene_template::ACCENT_SLOT`). */
export const ACCENT_SLOT = "accent_color";

/** The user's own scenes ("Save to my library"; vimmer-storyboard `scene_save::CATEGORY`): first. */
export const MY_SCENES = "My scenes";

const rank = (c: string): number => {
  if (c === MY_SCENES) return -1;
  const i = CATEGORIES.indexOf(c);
  return i < 0 ? CATEGORIES.length : i;
};

/** The format of a timeline: portrait when it is taller than wide. */
export const formatOf = (t: { resolution: { width: number; height: number } }): SceneFormat =>
  t.resolution.height > t.resolution.width ? "portrait" : "landscape";

/** The templates offered for `format` (those with a version for it), by category then name. */
export const scenesFor = (list: SceneTemplateInfo[], format: SceneFormat): SceneTemplateInfo[] =>
  list
    .filter((t) => !!t.formats[format])
    .sort((a, b) => rank(a.category) - rank(b.category) || a.category.localeCompare(b.category) || a.name.localeCompare(b.name));

/** The categories of `list` that have a template, in the picker's order. */
export const categoriesOf = (list: SceneTemplateInfo[]): string[] =>
  [...new Set(list.map((t) => t.category))].sort((a, b) => rank(a) - rank(b) || a.localeCompare(b));

/** The cards a category tab shows ("All": every one). */
export const inCategory = (list: SceneTemplateInfo[], category: string): SceneTemplateInfo[] =>
  category === "All" ? list : list.filter((t) => t.category === category);

/** "5 s" (one decimal under ten seconds when it is not whole). */
export const secondsLabel = (ms: number): string => {
  const s = ms / 1000;
  return `${s < 10 && !Number.isInteger(s) ? s.toFixed(1) : Math.round(s)} s`;
};

/** How many things there are to fill: "3 texts, 1 picture". Narration and color are extras. */
export const sceneFillSummary = (slots: TemplateSlot[]): string => {
  const texts = slots.filter((s) => (s.kind === "text" || s.kind === "number") && !s.spoken).length;
  const pictures = slots.filter((s) => s.kind === "image").length;
  const clips = slots.filter((s) => s.kind === "video").length;
  const parts = [`${texts} ${texts === 1 ? "text" : "texts"}`];
  if (pictures) parts.push(`${pictures} ${pictures === 1 ? "picture" : "pictures"}`);
  if (clips) parts.push(`${clips} ${clips === 1 ? "clip" : "clips"}`);
  return parts.join(", ") + (slots.some((s) => s.spoken) ? " · optional narration" : "");
};

const BG_NAME = { dark: "dark", light: "light" } as const;

/** Whether a color is dark (white text reads better on it than black). */
export const isDark = (hex: string): boolean => {
  const m = /^#([0-9a-f]{6}|[0-9a-f]{3})(?![0-9a-f])/i.exec(hex) ?? /^#([0-9a-f]{6})/i.exec(hex);
  if (!m) return true;
  const h = m[1].length === 3 ? [...m[1]].map((c) => c + c).join("") : m[1];
  const lin = (i: number) => {
    const c = parseInt(h.slice(i, i + 2), 16) / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  };
  const l = 0.2126 * lin(0) + 0.7152 * lin(2) + 0.0722 * lin(4);
  return (1.05 / (l + 0.05)) >= ((l + 0.05) / 0.05);
};

/** One line on how the new scene will match the video (shown above the form). */
export const fitNote = (fit: SceneFit, own: "dark" | "light"): string => {
  const look = fit.bg ? BG_NAME[isDark(fit.bg) ? "dark" : "light"] : own;
  const where =
    fit.bg === null ? "its own look (nothing in the video to match)" : fit.bgFrom === "brand" ? "your brand background" : fit.bgFrom === "frame" ? "the video's background" : `the background of “${fit.bgFrom}”`;
  const accent = fit.accent ? ` and the accent ${fit.accent} ${fit.accentFrom === "brand" ? "from your brand" : "your video already uses"}` : "";
  return `Matches your video: a ${look} background like ${where}${accent}.`;
};

/** One line on how a scene will match the video: a scene that keeps its own colours says so. */
export const sceneFitNote = (t: { look: "dark" | "light"; fixedColors?: boolean }, fit: SceneFit): string =>
  t.fixedColors ? "Keeps its own colours: it does not take your video’s background or accent (fonts still follow the video)." : fitNote(fit, t.look);

/** A one-scene video of a user scene's still (its picture when it has none). */
export const stillTimeline = (still: Record<string, unknown>, format: SceneFormat) => {
  const { transition_in: _t, ...scene } = still as Record<string, unknown> & { transition_in?: unknown };
  void _t;
  return { fps: 30, resolution: format === "portrait" ? { width: 1080, height: 1920 } : { width: 1920, height: 1080 }, subtitles: [], scenes: [scene] };
};

/** What an empty field shows: the example; for the accent, the color it will really get; for a spoken line, that it is optional. */
export const scenePlaceholder = (slot: TemplateSlot, fit: SceneFit | null): string => {
  if (slot.id === ACCENT_SLOT && fit?.accent) return fit.accent;
  if (slot.spoken && String(slot.example) === "") return "No narration (optional)";
  return String(slot.example);
};

/** An image (or video) field's choices: the template's own placeholder, then the project's pictures (or clips). */
export const imageChoices = (
  assets: { path: string; id?: string | null; kind: string; name: string }[],
  kind: "image" | "video" = "image",
): { value: string; label: string }[] => [
  { value: "", label: kind === "video" ? "The scene's sample clip" : "The scene's sample picture" },
  ...assets.filter((a) => a.kind === kind).map((a) => ({ value: a.id ? `asset:${a.id}` : a.path, label: a.name })),
];

/** The blank-scene choice's card id (no template has it: ids are lowercase words). */
export const BLANK = "__blank";
