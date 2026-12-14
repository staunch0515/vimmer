import assert from "node:assert/strict";
import { test } from "node:test";
import { missingTools, type ToolStatus } from "../editor/src/prefs.ts";

const tool = (id: string, found: boolean): ToolStatus => ({ id, label: id, found, path: null, version: null, origin: "default", hint: null } as ToolStatus);

test("the setup banner names what is missing, what a video needs first, each tool once", () => {
  const got = missingTools([tool("whisper", false), tool("ffmpeg", true), tool("kokoro", false), tool("kokoro", false), tool("say", false), tool("llm", false)]);
  assert.deepEqual(got.map((m) => [m.tool.id, m.required]), [["kokoro", true], ["whisper", false], ["llm", false]]);
  assert.deepEqual(missingTools([tool("ffmpeg", true), tool("kokoro", true)]), []);
});
