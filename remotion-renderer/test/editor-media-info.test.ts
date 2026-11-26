// The editor's derived-media state per clip source (editor/src/mediaInfo.ts): manifest and
// media_derived answers, media-progress events, clip sound, meta.json.
import assert from "node:assert/strict";
import { test } from "node:test";
import "./support/tsx.mjs";
import type { MediaAsset, MediaDerived } from "../editor/src/studio/types.ts";
const m = await import("../editor/src/mediaInfo.ts");

const derived = (p: Partial<MediaDerived> = {}): MediaDerived => ({ state: "ready", error: null, proxy: null, audio: null, strip: null, wave: null, ...p });
const asset = (p: Partial<MediaAsset> = {}): MediaAsset => ({
  id: "m_00000001", path: "assets/a.mp4", kind: "video", key: "k1", bytes: 1, modifiedMs: 1,
  durationMs: 30327, width: 1080, height: 1920, rotation: 90, fps: 29.97, hasAudio: true, hdr: true,
  missing: false, file: "/p/assets/a.mp4", derived: derived({ state: "pending" }), ...p,
});

test("a manifest entry gives length, size and state; pending has no proxy yet", () => {
  const s = m.fromAsset(asset(), "/p/assets/a.mp4");
  assert.equal(s.state, "pending");
  assert.equal(s.proxy, null);
  assert.equal(s.durationMs, 30327);
  assert.equal(s.width, 1080);
  assert.equal(s.key, "k1");
  assert.equal(m.isWaiting(s), true);
  assert.equal(m.clipAudioOf(s), undefined);
});

test("pending -> progress -> ready event -> refresh -> ready with paths", () => {
  const file = "/p/assets/a.mp4";
  let map: Map<string, ReturnType<typeof m.fromAsset>> = new Map([[file, m.fromAsset(asset(), file)]]);
  let r = m.applyProgress(map, { key: "k1", file: "/elsewhere/a.mp4", state: "pending", progress: 0.4, error: null });
  assert.equal(r.map.get(file)!.progress, 0.4);
  assert.deepEqual(r.refresh, []);
  r = m.applyProgress(r.map, { key: "k1", file, state: "ready", progress: 1, error: null });
  assert.deepEqual(r.refresh, [file]);
  // Still no proxy until the paths come.
  assert.equal(r.map.get(file)!.state, "pending");
  assert.equal(r.map.get(file)!.proxy, null);
  map = r.map;
  const ready = m.fromDerived(file, derived({ proxy: "/cache/k1/proxy.mp4", audio: "/cache/k1/audio.m4a" }), map.get(file));
  assert.equal(ready.state, "ready");
  assert.equal(ready.proxy, "/cache/k1/proxy.mp4");
  assert.equal(ready.durationMs, 30327); // kept from the manifest
  assert.equal(m.clipAudioOf(ready), "/cache/k1/audio.m4a");
});

test("events match by key or by file; others are untouched", () => {
  const a = m.unknownSource("/x/a.mp4");
  const b = m.unknownSource("/x/b.mp4");
  const map = new Map([[a.file, { ...a, state: "pending" as const }], [b.file, { ...b, state: "pending" as const }]]);
  const r = m.applyProgress(map, { key: "zz", file: "/x/b.mp4", state: "failed", progress: 0, error: "boom" });
  assert.equal(r.map.get("/x/a.mp4")!.state, "pending");
  assert.equal(r.map.get("/x/b.mp4")!.state, "failed");
  assert.equal(r.map.get("/x/b.mp4")!.error, "boom");
});

test("an unsupported (older shell) source ignores events", () => {
  const s = { ...m.unknownSource("/x/a.mp4"), state: "unsupported" as const };
  const r = m.applyProgress(new Map([[s.file, s]]), { key: "k", file: s.file, state: "ready", progress: 1, error: null });
  assert.equal(r.map.get(s.file)!.state, "unsupported");
  assert.deepEqual(r.refresh, []);
});

test("clip sound: ready without audio is silent; none is silent; no derived files use clip_audio's answer", () => {
  assert.equal(m.clipAudioOf(m.fromDerived("/a", derived({ proxy: "/p" }))), null);
  assert.equal(m.clipAudioOf(m.fromDerived("/a", derived({ state: "none" }))), null);
  const legacy = { ...m.unknownSource("/a"), state: "unsupported" as const };
  assert.equal(m.clipAudioOf(legacy), undefined);
  assert.equal(m.clipAudioOf({ ...legacy, legacyAudio: null }), null);
  assert.equal(m.clipAudioOf({ ...legacy, legacyAudio: "/gen/a.m4a" }), "/gen/a.m4a");
  assert.equal(m.clipAudioOf({ ...legacy, state: "failed", legacyAudio: "/gen/a.m4a" }), "/gen/a.m4a");
  assert.equal(m.clipAudioOf(undefined), undefined);
});

test("a failed answer carries its error and no paths", () => {
  const s = m.fromDerived("/a", derived({ state: "failed", error: "ffmpeg", proxy: "/stale" }));
  assert.equal(s.state, "failed");
  assert.equal(s.proxy, null);
  assert.equal(s.error, "ffmpeg");
});

test("meta.json: likely spellings, nested probe, unknown fields ignored", () => {
  assert.deepEqual(m.readMeta({ durationMs: 1200, width: 1280, height: 720 }), { durationMs: 1200, width: 1280, height: 720 });
  assert.deepEqual(m.readMeta({ probe: { duration_ms: 900, display_width: 720, display_height: 1280 } }), { durationMs: 900, width: 720, height: 1280 });
  assert.deepEqual(m.readMeta({ source: { duration: 2.5 } }), { durationMs: 2500, width: null, height: null });
  assert.deepEqual(m.readMeta(null), { durationMs: null, width: null, height: null });
});

test("missing command errors are recognised", () => {
  assert.equal(m.isMissingCommand("Command media_manifest not found"), true);
  assert.equal(m.isMissingCommand(new Error("disk full")), false);
  assert.equal(m.dirOf("/c/k/proxy.mp4"), "/c/k");
  assert.equal(m.fileName("/a/b/IMG_1.MOV"), "IMG_1.MOV");
});
