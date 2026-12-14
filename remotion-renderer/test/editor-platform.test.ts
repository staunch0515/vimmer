// The editor's words on Windows (platform.ts): keys are set in the user's environment variables,
// Finder and the Trash are Explorer and the Recycle Bin, ⌘ ⇧ ⌥ are Ctrl Shift Alt. macOS: as written.
import assert from "node:assert/strict";
import { test } from "node:test";
import { forPlatform, setVarLine } from "../editor/src/platform.ts";
import { missingKeyMessage } from "../editor/src/paidText.ts";

test("macOS text is left exactly as written", () => {
  for (const t of ["Add  export ANTHROPIC_API_KEY=…  to ~/.zshrc, then try again.", "Show in Finder", "⇧⌘Z"]) {
    assert.equal(forPlatform(t, false), t);
  }
  assert.equal(setVarLine("PEXELS_API_KEY", "k", false), "export PEXELS_API_KEY=k");
});

test("on Windows keys, places and shortcuts use Windows' names", () => {
  assert.equal(
    forPlatform("Add  export ANTHROPIC_API_KEY=…  to ~/.zshrc, then try again.", true),
    "Set ANTHROPIC_API_KEY in Windows' environment variables (or run  setx ANTHROPIC_API_KEY …  in a terminal), then try again.",
  );
  assert.equal(forPlatform("Check ANTHROPIC_API_KEY in ~/.zshrc: Claude did not accept it.", true), "Check ANTHROPIC_API_KEY in Windows' environment variables: Claude did not accept it.");
  assert.equal(forPlatform("Show in Finder", true), "Show in Explorer");
  assert.equal(forPlatform("Move to Trash…", true), "Move to Recycle Bin…");
  assert.equal(forPlatform("You can put it back from the Trash.", true), "You can put it back from the Recycle Bin.");
  assert.equal(forPlatform("⌘Z / ⇧⌘Z", true), "Ctrl+Z / Ctrl+Shift+Z");
  assert.equal(forPlatform("⌘ Click", true), "Ctrl+Click");
  assert.equal(forPlatform("⌥← / ⌥→ · Delete / ⌫ · ⇧ Click", true), "Alt+← / Alt+→ · Delete / Backspace · Shift+Click");
  assert.equal(setVarLine("PEXELS_API_KEY", "k", true), "setx PEXELS_API_KEY k");
  const azure = missingKeyMessage({ scenes: ["a"], chars: 1, usd: 0, voices: [], missingKey: true }, true);
  assert.ok(azure.includes("Windows' environment variables") && !azure.includes("zshrc"), azure);
});
