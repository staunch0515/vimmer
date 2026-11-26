// How the asset panel and the Home screen open the "按素材出片" dialog (P3-3): a tiny sticky
// store (like talkOpen.ts), so neither needs new props. App subscribes and shows the dialog
// once the project named here is open in the editor.

export type CutRequest = {
  /** The project folder. */
  dir: string;
  /** The files to start with; null: every analyzed video and picture. */
  ids: string[] | null;
  at: number;
};

let current: CutRequest | null = null;
const listeners = new Set<(r: CutRequest | null) => void>();

export const openCutFromMedia = (dir: string, ids: string[] | null = null): void => {
  current = { dir, ids, at: Date.now() };
  listeners.forEach((l) => l(current));
};

export const closeCutFromMedia = (): void => {
  current = null;
  listeners.forEach((l) => l(null));
};

export const subscribeCut = (l: (r: CutRequest | null) => void): (() => void) => {
  listeners.add(l);
  return () => void listeners.delete(l);
};

export const cutRequest = (): CutRequest | null => current;
