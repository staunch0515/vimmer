// Files dropped on the window go to one place only: the box a video starts from while one is on
// screen (the last one, as Home lies over the editor), the project's files otherwise.
type Taker = { box: boolean };
const takers: Taker[] = [];
const first = (): Taker | undefined => takers.filter((t) => t.box).at(-1) ?? takers.at(-1);

/** Hands `take` the files dropped while it is its turn. `listen`: the shell's `onFilesDropped`.
 *  Returns the end of it. */
export const takeDrops = (listen: (on: (paths: string[]) => void) => Promise<() => void>, take: (paths: string[]) => void, box = false): (() => void) => {
  const me: Taker = { box };
  takers.push(me);
  let off: (() => void) | undefined;
  let closed = false;
  void listen((paths) => void (first() === me && take(paths))).then((u) => (closed ? u() : (off = u)));
  return () => {
    closed = true;
    takers.splice(takers.indexOf(me), 1);
    off?.();
  };
};
