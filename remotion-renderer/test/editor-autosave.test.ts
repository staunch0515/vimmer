// Saving by itself and the History tab (studio/history.ts; desktop history.rs): when a project saves
// on its own, the on/off switch, how versions are described, and the mocked shell's history.
import assert from "node:assert/strict";
import { test } from "node:test";
import "./support/tsx.mjs";

const h = await import("../editor/src/studio/history.ts");

const store = () => {
  const m = new Map<string, string>();
  return { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v) };
};

test("a project with changes saves by itself unless switched off; drafts and running saves wait", () => {
  const base = { inProject: true, dirty: true, enabled: true, saving: false };
  assert.equal(h.shouldAutosave(base), true);
  assert.equal(h.shouldAutosave({ ...base, inProject: false }), false, "a draft has no folder yet");
  assert.equal(h.shouldAutosave({ ...base, dirty: false }), false);
  assert.equal(h.shouldAutosave({ ...base, enabled: false }), false);
  assert.equal(h.shouldAutosave({ ...base, saving: true }), false, "one save at a time");
  assert.ok(h.AUTOSAVE_IDLE_MS >= 1000 && h.AUTOSAVE_IDLE_MS <= 5000);
});

test("the switch is on unless turned off, and survives without storage", () => {
  const s = store();
  assert.equal(h.autosaveEnabled(s), true);
  h.setAutosaveEnabled(s, false);
  assert.equal(h.autosaveEnabled(s), false);
  h.setAutosaveEnabled(s, true);
  assert.equal(h.autosaveEnabled(s), true);
  assert.equal(h.autosaveEnabled(null), true);
  const broken = { getItem: () => { throw new Error("no"); }, setItem: () => { throw new Error("no"); } };
  assert.equal(h.autosaveEnabled(broken), true);
  h.setAutosaveEnabled(broken, false);
});

test("versions are listed by day with their time, kind and contents", () => {
  const now = new Date(2026, 10, 27, 15, 0).getTime();
  const at = (d: number, hh: number, mm: number) => new Date(2026, 10, d, hh, mm).getTime();
  const versions = [
    { id: "c", savedMs: at(27, 14, 3), kind: "auto" as const, scenes: 8, durationMs: 47_200 },
    { id: "b", savedMs: at(27, 9, 5), kind: "manual" as const, scenes: 1, durationMs: null },
    { id: "a", savedMs: at(26, 18, 0), kind: "restore" as const, scenes: null, durationMs: 4000 },
    { id: "z", savedMs: new Date(2025, 0, 2, 8, 0).getTime(), kind: "manual" as const, scenes: 2, durationMs: 2000 },
  ];
  assert.deepEqual(h.byDay(versions, now).map((d) => [d.day, d.versions.map((v) => v.id)]), [["Today", ["c", "b"]], ["Yesterday", ["a"]], ["Jan 2 2025", ["z"]]]);
  assert.equal(h.dayLabel(at(20, 10, 0), now), "Nov 20");
  assert.equal(h.clockLabel(at(27, 9, 5)), "09:05");
  assert.equal(h.versionFacts(versions[0]), "8 scenes · 47 s");
  assert.equal(h.versionFacts(versions[1]), "1 scene");
  assert.equal(h.versionFacts(versions[2]), "4 s");
  assert.deepEqual(h.KIND_LABEL, { manual: "Saved", auto: "Autosaved", restore: "Restored" });
});

test("the line next to the file name says what saving did", () => {
  const t = new Date(2026, 10, 27, 14, 3).getTime();
  assert.equal(h.saveStateLabel({ saving: true, dirty: true, savedAt: t, auto: true }), "Saving…");
  assert.equal(h.saveStateLabel({ saving: false, dirty: true, savedAt: t, auto: true }), "Unsaved changes, saving soon");
  assert.equal(h.saveStateLabel({ saving: false, dirty: true, savedAt: t, auto: false }), null, "the dot says it");
  assert.equal(h.saveStateLabel({ saving: false, dirty: false, savedAt: t, auto: true }), "Saved 14:03");
  assert.equal(h.saveStateLabel({ saving: false, dirty: false, savedAt: null, auto: true }), null);
});

test("the mocked shell keeps a version per save, skips unchanged text and merges quick automatic saves", async () => {
  const { createFakeApi } = await import("../editor/src/studio/fake.ts");
  const api = createFakeApi();
  const dir = (await api.listProjects())[0].dir;
  const opened = await api.openProject(dir);
  const doc = JSON.parse(opened.timelineJson);
  const with_ = (n: number) => JSON.stringify({ ...doc, scenes: doc.scenes.slice(0, n) }, null, 2);
  await api.saveProject(dir, with_(1), "manual");
  await api.saveProject(dir, with_(1), "manual");
  await api.saveProject(dir, with_(2), "auto");
  await api.saveProject(dir, with_(3), "auto");
  const versions = await api.projectHistory(dir);
  // The oldest is the state the project was opened in, kept before its first save.
  assert.deepEqual(versions.map((v) => [v.kind, v.scenes]), [["auto", Math.min(3, doc.scenes.length)], ["manual", 1], ["manual", doc.scenes.length]]);
  assert.equal(await api.readVersion(dir, versions[2].id), opened.timelineJson);
  assert.equal(JSON.parse(await api.readVersion(dir, versions[1].id)).scenes.length, 1);
  await assert.rejects(api.readVersion(dir, "nope"), /no longer/);
});
