// How other parts of the editor open the 口播剪辑 panel (P3-4): the asset panel's "口播剪辑" on a
// video calls `openTalkEditor(assetRef(asset.id))`; the timeline's button passes the scene too.
// App subscribes and shows the panel. A tiny store so the asset panel needs no new props.

export type TalkRequest = { src: string; scene?: number | null; at: number };

let current: TalkRequest | null = null;
const listeners = new Set<(r: TalkRequest | null) => void>();

/** Opens the transcript editor for the video `src` (a timeline reference: `asset:<id>` or a path); `scene`: the scene it was opened from. */
export const openTalkEditor = (src: string, scene?: number | null): void => {
  current = { src, scene: scene ?? null, at: Date.now() };
  listeners.forEach((l) => l(current));
};

export const closeTalkEditor = (): void => {
  current = null;
  listeners.forEach((l) => l(null));
};

export const subscribeTalk = (l: (r: TalkRequest | null) => void): (() => void) => {
  listeners.add(l);
  return () => void listeners.delete(l);
};

export const talkRequest = (): TalkRequest | null => current;
