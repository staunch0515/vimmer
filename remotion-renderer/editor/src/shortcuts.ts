// The editor's keyboard shortcuts: which command a key press is, given what has focus and what is
// selected. Pure (no imports), so the routing is unit-tested with Node (test/editor-shortcuts.test.ts);
// App.tsx runs the commands. `SHORTCUTS` is the table the `?` help shows.
//
// Rules:
// - while typing (an input, textarea, select or editable element has focus) only ⌘S / ⇧⌘S / ⌘O /
//   ⌘N work, as before; every other key is the field's;
// - while another screen or a dialog covers the editor, nothing here fires;
// - arrows: a selected subtitle takes ←→↑↓ (⇧: 10 px) to move the subtitle box, as before; ⌥←/→
//   with scenes selected moves them; otherwise ←/→ step a frame (⇧: 10 frames) and ↑/↓ jump to the
//   previous / next scene cut;
// - Delete / Backspace deletes selected scenes only. A focused keyframe marker or voice-over clip
//   deletes itself (its own handler, which marks the event handled first);
// - ⌘C / ⌘X / ⌘V are routed only when not typing, so copying text in a field stays the field's.

export type KeyPress = {
  key: string;
  /** `KeyboardEvent.code` (Space, KeyB…), for keys whose `key` changes with the layout. */
  code?: string;
  meta?: boolean;
  ctrl?: boolean;
  shift?: boolean;
  alt?: boolean;
};

export type KeyContext = {
  /** A text field (input, textarea, select, contenteditable) has focus. */
  typing: boolean;
  /** Another screen (projects) or a dialog covers the editor. */
  covered?: boolean;
  /** The selection's kind (model.ts Selection). */
  selection: "scene" | "subtitle" | "keyframe" | "layer" | "music" | "voiceover" | "none";
  /** Another handler took the key already (a focused marker deleting itself). */
  handled?: boolean;
};

export type Command =
  | { do: "save"; as: boolean }
  | { do: "open" }
  | { do: "new" }
  | { do: "undo" }
  | { do: "redo" }
  | { do: "togglePlay" }
  | { do: "nudgeSubtitles"; dx: number; dy: number }
  | { do: "split" }
  | { do: "delete" }
  | { do: "duplicate" }
  | { do: "copy" }
  | { do: "cut" }
  | { do: "paste" }
  | { do: "selectAll" }
  | { do: "moveScenes"; delta: -1 | 1 }
  /** J / K / L (see App.tsx: J steps back a second, or slows a fast play; no reverse play in the Player). */
  | { do: "transport"; key: "j" | "k" | "l" }
  | { do: "step"; frames: number }
  | { do: "home" }
  | { do: "end" }
  /** ↑ / ↓: to the previous / next scene cut. */
  | { do: "jump"; dir: -1 | 1 }
  | { do: "zoom"; dir: -1 | 1 }
  | { do: "zoomFit" }
  | { do: "help" }
  | { do: "escape" };

/** Whether the default action of the key must be kept (the native copy / paste events carry the clipboard). */
export const keepsDefault = (c: Command): boolean => c.do === "copy" || c.do === "cut" || c.do === "paste";

export const routeKey = (k: KeyPress, ctx: KeyContext): Command | null => {
  if (ctx.covered || ctx.handled) return null;
  const mod = Boolean(k.meta || k.ctrl);
  const key = k.key.length === 1 ? k.key.toLowerCase() : k.key;
  // Document commands work everywhere, even while typing (as before).
  if (mod && !k.alt && key === "s") return { do: "save", as: Boolean(k.shift) };
  if (mod && !k.alt && key === "o") return { do: "open" };
  if (mod && !k.alt && key === "n") return { do: "new" };
  if (ctx.typing) return null;
  const scenes = ctx.selection === "scene";
  if (mod) {
    if (k.alt) return null;
    if (key === "z") return k.shift ? { do: "redo" } : { do: "undo" };
    if (key === "y") return { do: "redo" };
    if (key === "b") return { do: "split" };
    if (key === "d") return scenes ? { do: "duplicate" } : null;
    if (key === "c") return scenes ? { do: "copy" } : null;
    if (key === "x") return scenes ? { do: "cut" } : null;
    if (key === "v") return { do: "paste" };
    if (key === "a") return { do: "selectAll" };
    if (key === "=" || key === "+") return { do: "zoom", dir: 1 };
    if (key === "-" || key === "_") return { do: "zoom", dir: -1 };
    return null;
  }
  const arrow = key.startsWith("Arrow") ? key.slice(5) : null;
  if (arrow) {
    if (k.alt) {
      if (scenes && (arrow === "Left" || arrow === "Right")) return { do: "moveScenes", delta: arrow === "Left" ? -1 : 1 };
      return null;
    }
    if (ctx.selection === "subtitle") {
      const step = k.shift ? 10 : 1;
      const d = { Left: [-step, 0], Right: [step, 0], Up: [0, -step], Down: [0, step] }[arrow];
      return d ? { do: "nudgeSubtitles", dx: d[0], dy: d[1] } : null;
    }
    if (arrow === "Left" || arrow === "Right") return { do: "step", frames: (arrow === "Left" ? -1 : 1) * (k.shift ? 10 : 1) };
    if (arrow === "Up" || arrow === "Down") return k.shift ? null : { do: "jump", dir: arrow === "Up" ? -1 : 1 };
    return null;
  }
  if (k.alt) return null;
  if (k.code === "Space" || key === " ") return { do: "togglePlay" };
  if (key === "Delete" || key === "Backspace") return scenes ? { do: "delete" } : null;
  if (key === "Home") return { do: "home" };
  if (key === "End") return { do: "end" };
  if (key === "Escape") return { do: "escape" };
  if (key === "?") return { do: "help" };
  if (k.shift) return key === "z" ? { do: "zoomFit" } : null;
  if (key === "s") return { do: "split" };
  if (key === "j" || key === "k" || key === "l") return { do: "transport", key };
  return null;
};

/** The help table: keys as shown on a Mac, and what they do. */
export const SHORTCUTS: { group: string; items: [string, string][] }[] = [
  {
    group: "Editing",
    items: [
      ["S / ⌘B", "Split the scene at the playhead"],
      ["Delete / ⌫", "Delete the selected scenes (at least one stays)"],
      ["⌘D", "Duplicate the selected scenes (placed after)"],
      ["⌘C / ⌘X / ⌘V", "Copy / cut / paste scenes (pasted after the selected scene)"],
      ["⌥← / ⌥→", "Move the selected scenes earlier / later by one"],
      ["Drag a scene block", "Reorder (the blue line is the insert position)"],
      ["⌘Z / ⇧⌘Z", "Undo / redo"],
    ],
  },
  {
    group: "Selection",
    items: [
      ["Click", "Select a scene"],
      ["⇧ Click", "Select a range of scenes"],
      ["⌘ Click", "Add / remove a scene from the selection"],
      ["⌘A", "Select all scenes"],
      ["Esc", "Clear selection"],
    ],
  },
  {
    group: "Playback and navigation",
    items: [
      ["Space", "Play / pause"],
      ["L", "Play; press again while playing to speed up (2×, 4×)"],
      ["K", "Pause (speed returns to 1×)"],
      ["J", "Back 1 second; while playing fast, slow down (the preview cannot play in reverse)"],
      ["← / →", "Back / forward one frame (⇧: 10 frames)"],
      ["↑ / ↓", "Jump to the previous / next scene cut"],
      ["Home / End", "Jump to the start / end"],
    ],
  },
  {
    group: "Timeline",
    items: [
      ["⌘+ / ⌘−", "Zoom the timeline in / out"],
      ["⇧Z", "Zoom to fit the window"],
      ["?", "Show / hide this list"],
    ],
  },
  {
    group: "Other",
    items: [
      ["⌘S / ⇧⌘S", "Save the project / export the timeline"],
      ["←→↑↓ with subtitles selected", "Move the subtitle box (⇧: 10 pixels)"],
    ],
  },
];
