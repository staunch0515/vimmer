// The Stock dialog's pure parts (StockDialog.tsx): the shape that matches the video and the
// credit line (as vimmer_media::stock::credit writes it).
import type { StockItem, StockOrientation, StockProvider } from "./types";

export const NAMES: Record<StockProvider, string> = { pexels: "Pexels", pixabay: "Pixabay" };

/** The orientation of a timeline's frame, for "Same as the video". */
export const orientationOf = (timelineJson: string): StockOrientation | null => {
  try {
    const r = (JSON.parse(timelineJson) as { resolution?: { width?: number; height?: number } }).resolution;
    if (!r?.width || !r?.height) return null;
    return r.width > r.height * 1.1 ? "landscape" : r.height > r.width * 1.1 ? "portrait" : "square";
  } catch {
    return null;
  }
};

/** "Photo by Ann on Pexels". */
export const creditLine = (item: Pick<StockItem, "kind" | "author" | "provider">): string => {
  const what = item.kind === "video" ? "Video" : "Photo";
  return item.author.trim() ? `${what} by ${item.author.trim()} on ${NAMES[item.provider]}` : `${what} from ${NAMES[item.provider]}`;
};

