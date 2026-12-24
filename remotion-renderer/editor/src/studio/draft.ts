// The long texts people write in a dialog, kept on every change: until the text is sent or becomes
// a project, the box may hold its only copy.

type Kept = "generate" | "drama" | "drama-who" | "drama-remember";
const key = (of: Kept) => `vimmer.${of}.draft`;

export const keptText = (of: Kept): string => {
  try {
    return window.localStorage.getItem(key(of)) ?? "";
  } catch {
    return "";
  }
};

export const keepText = (of: Kept, text: string) => {
  try {
    window.localStorage.setItem(key(of), text);
  } catch {
    // Storage is off: nothing to keep it in.
  }
};

/** What is in the box beside the text, kept the same way. */
export const keptItems = <T>(): T[] => {
  try {
    const v = JSON.parse(window.localStorage.getItem("vimmer.drama.items") ?? "[]");
    return Array.isArray(v) ? v : [];
  } catch {
    return [];
  }
};
export const keepItems = (items: unknown[]) => {
  try {
    window.localStorage.setItem("vimmer.drama.items", JSON.stringify(items));
  } catch {
    // As above.
  }
};
