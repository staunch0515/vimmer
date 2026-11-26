import type { AssetInfo } from "../studio/types";

/**
 * A small picture of a project file for proposals (P3-2, P3-3): a picture itself, a video at
 * `atMs` (the first frame of the chosen piece, loaded without the whole clip), else a glyph.
 */
export const MediaThumb = ({ asset, url, atMs = 100 }: { asset: AssetInfo | null; url: string | null; atMs?: number }) => {
  if (!asset || !url) return <span className="mc-thumb mc-thumb-none" aria-hidden>▢</span>;
  if (asset.kind === "image" || asset.kind === "icon") return <img className="mc-thumb" src={url} alt="" draggable={false} />;
  if (asset.kind === "video") {
    return <video className="mc-thumb" src={`${url}#t=${(Math.max(0, atMs) / 1000).toFixed(2)}`} preload="metadata" muted playsInline />;
  }
  return <span className="mc-thumb mc-thumb-none" aria-hidden>♪</span>;
};
