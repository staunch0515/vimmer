// The editor's media store (editor/src/mediaStore.ts) against a fake shell: manifest for project
// files, media_derived for others, progress events, an older shell without the commands.
import assert from "node:assert/strict";
import { test } from "node:test";
import "./support/tsx.mjs";
import type { MediaAsset, MediaDerived, MediaProgress } from "../editor/src/studio/types.ts";

// What @tauri-apps/api/core reaches for: convertFileSrc and invoke (clip_audio, the old extraction).
const invoked: string[] = [];
(globalThis as any).window = {
  __TAURI_INTERNALS__: {
    convertFileSrc: (p: string) => `asset://${p}`,
    invoke: async (cmd: string, args: { file: string }) => {
      invoked.push(`${cmd} ${args.file}`);
      return `/gen/${args.file.split("/").pop()}.m4a`;
    },
    transformCallback: () => 0,
  },
};
(globalThis as any).fetch = async () => ({ ok: false });
const { MediaStore } = await import("../editor/src/mediaStore.ts");

const derived = (p: Partial<MediaDerived> = {}): MediaDerived => ({ state: "ready", error: null, proxy: null, audio: null, strip: null, wave: null, ...p });
const tick = () => new Promise((r) => setTimeout(r, 0));

const fakeShell = (opts: { missing?: boolean } = {}) => {
  const calls: string[] = [];
  let progress: ((p: MediaProgress) => void) | null = null;
  const state = new Map<string, MediaDerived>();
  return {
    calls,
    state,
    emit: (p: MediaProgress) => progress?.(p),
    api: {
      mediaManifest: async (dir: string): Promise<MediaAsset[]> => {
        calls.push(`manifest ${dir}`);
        if (opts.missing) throw new Error("Command media_manifest not found");
        return [{
          id: "m_1", path: "assets/a.mp4", kind: "video", key: "ka", bytes: 1, modifiedMs: 1, durationMs: 5000, width: 1920, height: 1080,
          rotation: 0, fps: 30, hasAudio: true, hdr: false, missing: false, file: `${dir}/assets/a.mp4`,
          derived: state.get(`${dir}/assets/a.mp4`) ?? derived({ state: "pending" }),
        }];
      },
      mediaDerived: async (file: string): Promise<MediaDerived> => {
        calls.push(`derived ${file}`);
        if (opts.missing) throw new Error("Command media_derived not found");
        return state.get(file) ?? derived({ proxy: `/cache/${file}/proxy.mp4` });
      },
      onMediaProgress: async (h: (p: MediaProgress) => void) => {
        progress = h;
        return () => undefined;
      },
    },
  };
};

test("project files go through one manifest call, others through media_derived; ready event re-asks", async () => {
  const shell = fakeShell();
  const store = new MediaStore(shell.api);
  let changes = 0;
  store.subscribe(() => (changes += 1));
  store.want(
    [
      { path: "assets/a.mp4", file: "/p/assets/a.mp4", inProject: true },
      { path: "assets/clips/b.mp4", file: "/pub/assets/clips/b.mp4", inProject: false },
    ],
    "/p",
  );
  assert.equal(store.get("/p/assets/a.mp4")!.state, "unknown");
  await tick();
  assert.deepEqual(shell.calls.sort(), ["derived /pub/assets/clips/b.mp4", "manifest /p"]);
  const a = store.get("/p/assets/a.mp4")!;
  assert.equal(a.state, "pending");
  assert.equal(a.durationMs, 5000);
  assert.equal(store.get("/pub/assets/clips/b.mp4")!.state, "ready");
  assert.ok(changes > 0);
  // Asking again for the same files asks nothing.
  store.want([{ path: "assets/a.mp4", file: "/p/assets/a.mp4", inProject: true }], "/p");
  await tick();
  assert.equal(shell.calls.length, 2);
  // The pipeline finishes a.mp4: the event (by key) makes the store ask for its paths.
  shell.state.set("/p/assets/a.mp4", derived({ proxy: "/cache/ka/proxy.mp4", audio: "/cache/ka/audio.m4a" }));
  shell.emit({ key: "ka", file: "/somewhere/else.mp4", state: "pending", progress: 0.5, error: null });
  assert.equal(store.get("/p/assets/a.mp4")!.progress, 0.5);
  shell.emit({ key: "ka", file: "/p/assets/a.mp4", state: "ready", progress: 1, error: null });
  assert.equal(store.get("/p/assets/a.mp4")!.proxy, null);
  await tick();
  const ready = store.get("/p/assets/a.mp4")!;
  assert.equal(ready.state, "ready");
  assert.equal(ready.proxy, "/cache/ka/proxy.mp4");
  assert.equal(ready.audio, "/cache/ka/audio.m4a");
  assert.equal(ready.durationMs, 5000);
});

test("an older shell without the commands: every file unsupported, asked once, clip_audio on demand", async () => {
  const shell = fakeShell({ missing: true });
  const store = new MediaStore(shell.api);
  store.want([{ path: "assets/a.mp4", file: "/p/assets/a.mp4", inProject: true }], "/p");
  await tick();
  assert.equal(store.get("/p/assets/a.mp4")!.state, "unsupported");
  store.want([{ path: "x.mp4", file: "/pub/x.mp4", inProject: false }], null);
  await tick();
  assert.equal(store.get("/pub/x.mp4")!.state, "unsupported");
  assert.deepEqual(shell.calls, ["manifest /p"]); // no media_derived once a command was missing
  store.legacyAudioFor("/pub/x.mp4");
  store.legacyAudioFor("/pub/x.mp4");
  await tick();
  assert.equal(store.get("/pub/x.mp4")!.legacyAudio, "/gen/x.mp4.m4a");
  assert.deepEqual(invoked.filter((c) => c.includes("/pub/x.mp4")), ["clip_audio /pub/x.mp4"]);
});

test("a proxy the preview could not play is dropped (falls back to the original)", async () => {
  const shell = fakeShell();
  const store = new MediaStore(shell.api);
  store.want([{ path: "b.mp4", file: "/pub/b.mp4", inProject: false }], null);
  await tick();
  assert.equal(store.get("/pub/b.mp4")!.state, "ready");
  store.proxyBroken("/pub/b.mp4", "decode error");
  assert.equal(store.get("/pub/b.mp4")!.state, "failed");
  assert.equal(store.get("/pub/b.mp4")!.proxy, null);
});

test("P2 batch B: the preview and the timeline want files side by side; strips and waves are kept", async () => {
  const shell = fakeShell();
  const strip = { file: "/cache/k/strip.jpg", tiles: 6, tileWidth: 160, tileHeight: 90, intervalMs: 1000 };
  shell.state.set("/pub/v.mp4", derived({ proxy: "/cache/k/proxy.mp4", strip, wave: "/cache/k/wave.json" }));
  shell.state.set("/pub/a.wav", derived({ wave: "/cache/a/wave.json" }));
  const store = new MediaStore(shell.api);
  store.want([{ path: "v.mp4", file: "/pub/v.mp4", inProject: false }], null, "preview");
  store.want([{ path: "v.mp4", file: "/pub/v.mp4", inProject: false }, { path: "a.wav", file: "/pub/a.wav", inProject: false }], null, "timeline");
  await tick();
  await tick();
  assert.deepEqual(store.get("/pub/v.mp4")?.strip, strip);
  assert.equal(store.get("/pub/v.mp4")?.wave, "/cache/k/wave.json");
  assert.equal(store.get("/pub/a.wav")?.wave, "/cache/a/wave.json");
  // The preview asking again for its own list does not drop the timeline's file from what is wanted.
  store.want([{ path: "v.mp4", file: "/pub/v.mp4", inProject: false }], null, "preview");
  shell.state.set("/pub/a.wav", derived({ wave: "/cache/a2/wave.json" }));
  store.forget("/pub/a.wav");
  await tick();
  await tick();
  assert.equal(store.get("/pub/a.wav")?.wave, "/cache/a2/wave.json");
});
