// Media references by id (`asset:<id>`, P1 stage 3): the editor's visitor (editor/src/mediaRefs.ts)
// visits what rust-core's `vimmer_dsl::media_ref` visits, conversion both ways is the identity,
// the UI shows names (never ids), and the open project's session, reducer, validation and media
// store understand ids.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";
import "./support/tsx.mjs";

// What @tauri-apps/api/core reaches for.
const invoked: string[] = [];
(globalThis as any).window = {
  __TAURI_INTERNALS__: {
    convertFileSrc: (p: string) => `asset://${p}`,
    invoke: async (cmd: string, args: any) => {
      invoked.push(cmd);
      if (cmd === "asset_ids") return args.paths.map((p: string) => (p === "assets/recordings/intro-1.wav" ? "m_0000rec1" : null));
      if (cmd === "media_derived") return { state: "pending", error: null, proxy: null, audio: null, strip: null, wave: null };
      return null;
    },
    transformCallback: () => 0,
  },
};
(globalThis as any).fetch = async () => ({ ok: false });

const refs = await import("../editor/src/mediaRefs.ts");
const session = await import("../editor/src/studio/session.ts");
const { reducer } = await import("../editor/src/state.ts");
const { checkClip, checkLayers } = await import("../editor/src/layers.ts");

/** The same timeline as rust-core `media_ref_tests.rs` MAXIMAL: one of every media field. */
const MAXIMAL = {
  fps: 30,
  resolution: { width: 1920, height: 1080 },
  scenes: [
    {
      id: "a",
      duration_ms: 2000,
      image: "f/01-image.png",
      audio: { source: "f/02-audio.wav" },
      video: { src: "f/03-video.mp4" },
      layers: [
        { id: "img", kind: "image", src: "f/04-layer.png", x: 0, y: 0, width: 0.2, height: 0.2 },
        { id: "t", kind: "text", text: "logo.png is just words", x: 0, y: 0, width: 0.2 },
        { id: "ico", kind: "icon", src: "f/05-icon.svg", x: 0, y: 0, width: 0.2, height: 0.2 },
        { id: "clip", kind: "video", src: "f/06-clip.mp4", x: 0, y: 0, width: 0.2, height: 0.2 },
      ],
      sfx: [
        { src: "f/07-pop.wav", at_ms: 0 },
        { src: "f/08-whoosh.wav", at_ms: 10 },
      ],
      avatar: { photo: "f/09-scene-face.png" },
    },
  ],
  music: { source: "f/10-music.mp3" },
  voiceover: [{ id: "v1", source: "f/11-vo.wav", start_ms: 0 }],
  avatar: { photo: "f/12-face.png" },
  brand: {
    fonts: { heading: { family: "H", src: "f/13-h.woff2" }, body: { family: "B", src: "f/14-b.ttf" } },
    logo: { src: "f/15-logo.png" },
    avatar: { photo: "f/16-brand-face.jpg" },
  },
};

test("every media field is visited, in the Rust visitors' order, with who uses it", () => {
  const seen: string[] = [];
  refs.forEachMediaRef(MAXIMAL, (r, site) => seen.push(`${site.user}:${r}`));
  assert.deepEqual(seen, [
    "a:f/01-image.png",
    "a:f/02-audio.wav",
    "a:f/03-video.mp4",
    "a:f/04-layer.png",
    "a:f/05-icon.svg",
    "a:f/06-clip.mp4",
    "a:f/07-pop.wav",
    "a:f/08-whoosh.wav",
    "a:f/09-scene-face.png",
    "Music:f/10-music.mp3",
    "Voice-over:f/11-vo.wav",
    "Avatar:f/12-face.png",
    "Brand:f/13-h.woff2",
    "Brand:f/14-b.ttf",
    "Brand:f/15-logo.png",
    "Brand:f/16-brand-face.jpg",
  ]);
});

const fixtures = (): [string, unknown][] =>
  readdirSync(new URL("../../fixtures/", import.meta.url))
    .filter((n) => n.endsWith(".json") && !n.startsWith("._") && !n.startsWith("brand."))
    .map((n) => [n, JSON.parse(readFileSync(new URL(`../../fixtures/${n}`, import.meta.url), "utf8"))]);

test("paths → ids → paths is the identity on every fixture, key order and all", () => {
  let converted = 0;
  for (const [name, t] of fixtures()) {
    const paths = [...new Set(refs.mediaRefs(t).filter((r) => r.trim() && !r.includes("://")))].sort();
    const idOf = new Map(paths.map((p, i) => [p, `m_${i.toString(16).padStart(8, "0")}`]));
    const pathOf = new Map([...idOf].map(([p, id]) => [id, p]));
    const before = JSON.stringify(t);
    const byId = refs.toIds(t, (p) => idOf.get(p));
    assert.equal(JSON.stringify(t), before, `${name}: the input is not changed`);
    assert.equal(byId.changed, refs.mediaRefs(t).filter((r) => idOf.has(r)).length, name);
    for (const r of refs.mediaRefs(byId.timeline)) assert.ok(r.includes("://") || refs.isAssetRef(r), `${name}: ${r}`);
    assert.equal(refs.toIds(byId.timeline, (p) => idOf.get(p)).changed, 0, `${name}: converting twice changes nothing`);
    const back = refs.toPaths(byId.timeline, (id) => pathOf.get(id));
    assert.equal(JSON.stringify(back.timeline), before, name);
    converted += byId.changed;
  }
  assert.ok(converted >= 30, `${converted}`);
  // Nothing to convert: the very same object (React memos stay valid).
  const t = { scenes: [{ id: "s", image: "x.png" }] };
  assert.equal(refs.toPaths(t, () => "y.png").timeline, t);
});

test("the UI shows a file named by id by its current name, never the id", () => {
  const pathOf = (id: string) => (id === "m_00000001" ? "assets/clips/beach.mp4" : null);
  assert.equal(refs.refLabel("asset:m_00000001", pathOf), "beach.mp4");
  assert.equal(refs.refLabel("asset:m_00000001", pathOf, true), "assets/clips/beach.mp4");
  assert.equal(refs.refLabel("asset:m_99999999", pathOf), "Missing file");
  assert.equal(refs.refLabel("assets/sfx/pop.wav", pathOf), "assets/sfx/pop.wav");
  assert.ok(refs.isAssetRef("asset:m_3f9a1c2e") && !refs.isAssetRef("asset:") && !refs.isAssetRef("asset:a b"));
});

test("the open project's session resolves ids, names files, and names new files by id", async () => {
  session.setOpenProject("/P", [{ path: "assets/beach.mp4", id: "m_0000beac" }, { path: "assets/plain.png", id: null }, "assets/old.png"]);
  assert.equal(session.refPath("asset:m_0000beac"), "assets/beach.mp4");
  assert.equal(session.refName("asset:m_0000beac"), "beach.mp4");
  assert.equal(session.refTitle("asset:m_0000beac"), "assets/beach.mp4");
  assert.equal(session.refName("asset:m_00000bad"), "Missing file");
  assert.equal(session.refShortName("assets/sfx/pop.wav"), "pop.wav");
  assert.equal(session.refFor("assets/beach.mp4"), "asset:m_0000beac");
  assert.equal(session.refFor("assets/plain.png"), "assets/plain.png", "no id: by path");
  assert.equal(session.resolveAssetPath("asset:m_0000beac", "/pub"), "/P/assets/beach.mp4");
  assert.equal(session.resolveAssetPath("assets/old.png", "/pub"), "/P/assets/old.png");
  assert.equal(session.resolveAssetPath("assets/sfx/pop.wav", "/pub"), "/pub/assets/sfx/pop.wav");
  assert.ok(session.isProjectFile("asset:m_0000beac") && !session.isProjectFile("asset:m_00000bad"));
  // After a rename the asset list is read again: the same id, the new name.
  const before = session.projectVersion();
  session.setProjectFiles("/P", [{ path: "assets/sunset.mp4", id: "m_0000beac" }]);
  assert.ok(session.projectVersion() > before, "subscribers re-render");
  assert.equal(session.refName("asset:m_0000beac"), "sunset.mp4");
  assert.equal(session.resolveAssetPath("asset:m_0000beac", "/pub"), "/P/assets/sunset.mp4");
  // A recording written into the project: named by the id the media list gives it.
  assert.equal(await session.addProjectFile("assets/recordings/intro-1.wav"), "asset:m_0000rec1");
  assert.equal(session.refPath("asset:m_0000rec1"), "assets/recordings/intro-1.wav");
  session.clearOpenProject();
  assert.equal(session.refName("asset:m_0000beac"), "Missing file");
});

test("naming references by id is no undo step and keeps the selection", () => {
  const t0 = JSON.parse(JSON.stringify(MAXIMAL));
  let s = reducer({ timeline: t0, selection: { kind: "none" }, history: [], future: [], merge: null } as any, { type: "load", timeline: t0 });
  s = reducer(s, { type: "patchScene", index: 0, patch: { duration_ms: 3000 } } as any);
  s = reducer(s, { type: "select", selection: { kind: "scene", index: 0 } } as any);
  const named = refs.toIds(s.timeline, (p) => (p === "f/01-image.png" ? "m_00000001" : null)).timeline;
  const after = reducer(s, { type: "replaceRefs", timeline: named });
  assert.equal(after.timeline.scenes[0].image, "asset:m_00000001");
  assert.equal(after.history.length, s.history.length);
  assert.deepEqual(after.selection, { kind: "scene", index: 0 });
});

test("validation takes a well-formed id where a file of a type is needed", () => {
  assert.deepEqual(checkClip("Scene a", { src: "asset:m_3f9a1c2e" } as any), []);
  assert.equal(checkClip("Scene a", { src: "asset:" } as any).length, 1);
  assert.equal(checkClip("Scene a", { src: "assets/x.txt" } as any).length, 1, "a path still needs a clip extension");
  const scene = {
    id: "s",
    duration_ms: 1000,
    layers: [{ id: "i", kind: "icon", src: "asset:m_00000001", color: "#fff", x: 0, y: 0, width: 0.1, height: 0.1 }],
  };
  assert.deepEqual(checkLayers(scene as any), []);
});

test("a replaced file is asked for again by the media store", async () => {
  const { MediaStore } = await import("../editor/src/mediaStore.ts");
  const calls: string[] = [];
  const store = new MediaStore({
    mediaManifest: async () => [],
    mediaDerived: async (file: string) => {
      calls.push(file);
      return { state: "pending", error: null, proxy: null, audio: null, strip: null, wave: null };
    },
    onMediaProgress: async () => () => undefined,
  } as any);
  store.want([{ file: "/pub/a.mp4", path: "a.mp4", inProject: false }], null);
  await new Promise((r) => setTimeout(r, 0));
  assert.equal(calls.length, 1);
  store.forget("/pub/a.mp4");
  await new Promise((r) => setTimeout(r, 0));
  assert.equal(calls.length, 2, "asked again for the new content");
  store.forget("/pub/never-seen.mp4");
  assert.equal(calls.length, 2);
});

test("a master based on another: pictures for inherited slots, and those it gives its base, are references (as in Rust)", () => {
  const f = JSON.parse(readFileSync(new URL("../../fixtures/components/nested.json", import.meta.url), "utf8"));
  const t = f.input;
  t.scenes[4].values.photo = "assets/c4.jpg";
  t.components.scenes[3].scene.values = { photo: "assets/dark.jpg" };
  const all = refs.mediaRefs(t);
  assert.ok(all.includes("assets/c4.jpg") && all.includes("assets/dark.jpg"), all.join(", "));
});
