// "Open folder…" (Home and the editor's Open, desktop app): a project folder anywhere opens where
// it is. The shell's rules are tested in desktop/src-tauri/src/studio.rs; this checks that the
// in-memory fake the browser harness uses (app-dev.tsx) follows them, so the screens are tried
// against the same behaviour.
import assert from "node:assert/strict";
import { test } from "node:test";
import "./support/tsx.mjs";

test("a folder written by the CLI opens in place, with its files, and stays in the list", async () => {
  const { createFakeApi, FAKE_CLI_FOLDER } = await import("../editor/src/studio/fake.ts");
  const api = createFakeApi();
  const folder = await api.pickProjectFolder();
  assert.equal(folder, FAKE_CLI_FOLDER);
  const opened = await api.openProjectFolder(`${folder}/`);
  assert.equal(opened.project.dir, FAKE_CLI_FOLDER, "opened where it is, not copied into the root");
  assert.equal(opened.project.name, "silk-dryer");
  assert.equal(opened.project.origin, "opened");
  assert.equal(opened.project.orientation, "portrait");
  // Its relative paths are files of the project, so the preview loads them from the folder.
  const t = JSON.parse(opened.timelineJson) as { scenes: { image: string | null }[] };
  const assets = await api.listAssets(opened.project.dir, opened.timelineJson);
  for (const s of t.scenes) assert.ok(assets.some((a) => a.path === s.image), `${s.image} is a file of the project`);
  assert.ok((await api.listProjects()).some((p) => p.dir === FAKE_CLI_FOLDER));
  assert.equal((await api.settings()).recent[0].dir, FAKE_CLI_FOLDER);
  // Saving works as for any project; opening it again is the same project.
  await api.saveProject(opened.project.dir, opened.timelineJson);
  await api.openProjectFolder(FAKE_CLI_FOLDER);
  assert.equal((await api.listProjects()).filter((p) => p.dir === FAKE_CLI_FOLDER).length, 1);
});

test("a folder of the projects root opens as that project", async () => {
  const { createFakeApi } = await import("../editor/src/studio/fake.ts");
  const api = createFakeApi();
  const list = await api.listProjects();
  const opened = await api.openProjectFolder(list[0].dir);
  assert.equal(opened.project.dir, list[0].dir);
  assert.equal((await api.listProjects()).length, list.length, "no second entry");
});

test("a folder that is not a project says why", async () => {
  const { createFakeApi } = await import("../editor/src/studio/fake.ts");
  const api = createFakeApi({ projectFolder: "/Users/you/Pictures" });
  const before = (await api.listProjects()).length;
  await assert.rejects(api.openProjectFolder((await api.pickProjectFolder())!), (e: Error) => {
    assert.match(e.message, /“\/Users\/you\/Pictures” is not a Vimmer project: it has no timeline\.json/);
    return true;
  });
  assert.equal((await api.listProjects()).length, before);
});
