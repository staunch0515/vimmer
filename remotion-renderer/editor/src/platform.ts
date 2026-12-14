// The editor's words for things that are named differently on Windows: where a key is set
// (`~/.zshrc` on macOS, the user's environment variables on Windows, which the app reads without
// a restart), Finder and the Trash (Explorer and the Recycle Bin), and ⌘ ⇧ ⌥ ⌫ (Ctrl, Shift, Alt,
// Backspace). The shortcuts
// themselves already take ⌘ or Ctrl (shortcuts.ts); only what is shown changes.

export const isWindows: boolean = typeof navigator !== "undefined" && /Windows/i.test(navigator.userAgent);

const ENV = "Windows' environment variables";

/** `text` as macOS words it, in the words of this system (unchanged on macOS). */
export const forPlatform = (text: string, windows: boolean = isWindows): string => {
  if (!windows) return text;
  return text
    .replace(/Add\s+export (\w+)=…\s+to ~\/\.zshrc/g, `Set $1 in ${ENV} (or run  setx $1 …  in a terminal)`)
    .replace(/~\/\.zshrc/g, ENV)
    .replace(/\bin Finder\b/g, "in Explorer")
    .replace(/\bMove to Trash\b/g, "Move to Recycle Bin")
    .replace(/\bthe Trash\b/g, "the Recycle Bin")
    .replace(/⇧⌘/g, "Ctrl+Shift+")
    .replace(/⌘ ?/g, "Ctrl+")
    .replace(/⇧ ?/g, "Shift+")
    .replace(/⌥ ?/g, "Alt+")
    .replace(/⌫/g, "Backspace");
};

/** The line that sets `name` for Vimmer: `export NAME=…` (for ~/.zshrc) or `setx NAME …`. */
export const setVarLine = (name: string, value = "…", windows: boolean = isWindows): string =>
  windows ? `setx ${name} ${value}` : `export ${name}=${value}`;
