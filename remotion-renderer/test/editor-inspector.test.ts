import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";
import {
  SECTION_DEFAULT_OPEN,
  SECTION_TITLE,
  VOICE_SOURCES,
  chooseVoiceSource,
  isRecordingPath,
  sectionSummary,
  voiceSourceOf,
  withVoiceFile,
  type SectionId,
  type VoiceMemo,
  type VoiceSource,
} from "../editor/src/inspectorModel.ts";
import type { Scene } from "../src/types/timeline.ts";

const scene = (p: Partial<Scene>): Scene =>
  ({ id: "a", duration_ms: 4000, text: "On screen", highlights: [], image: null, motion: "static", audio: null, ...p }) as Scene;

const fixturesDir = new URL("../../fixtures/", import.meta.url);
const fixtureScenes = (): { where: string; scene: Scene }[] =>
  readdirSync(fixturesDir)
    .filter((f) => f.endsWith(".json"))
    .flatMap((f) => {
      const t = JSON.parse(readFileSync(new URL(f, fixturesDir), "utf8")) as { scenes?: Scene[] };
      return (t.scenes ?? []).map((s) => ({ where: `${f}#${s.id}`, scene: s }));
    });

/** The voice fields as the render reads them: undefined and null are the same (no value). */
const voice = (s: Pick<Scene, "audio" | "narration">) => ({ audio: s.audio ?? null, narration: s.narration ?? null });
const apply = (s: Scene, patch: Partial<Scene>): Scene => ({ ...s, ...patch });

// Combinations the fixtures do not have, made from the ones they do.
const synthetic: { where: string; scene: Scene }[] = [
  { where: "narration + file (audio wins)", scene: scene({ narration: { voice: "zf_001", text: "台词" }, audio: { source: "assets/voice.wav", offset_ms: 500 } }) },
  { where: "recording", scene: scene({ audio: { source: "assets/recordings/intro-1.wav", offset_ms: 0 } }) },
  { where: "recording + narration", scene: scene({ narration: { voice: null }, audio: { source: "assets/recordings/a-2.wav", offset_ms: 0 } }) },
  { where: "file with no path yet (old Add audio)", scene: scene({ audio: { source: "", offset_ms: 0 } }) },
  { where: "clip sound only", scene: scene({ video: { src: "assets/clips/a.mp4", volume: 0.6 } }) },
];

test("the source is read as the render plays it", () => {
  assert.equal(voiceSourceOf(scene({})), "none");
  assert.equal(voiceSourceOf(scene({ narration: null, audio: null })), "none");
  assert.equal(voiceSourceOf(scene({ narration: { voice: null } })), "tts");
  assert.equal(voiceSourceOf(scene({ audio: { source: "assets/voice.wav", offset_ms: 0 } })), "file");
  assert.equal(voiceSourceOf(scene({ audio: { source: "assets/recordings/x-1.wav", offset_ms: 0 } })), "recording");
  // The scene's audio wins over its narration (no narration is synthesized).
  assert.equal(voiceSourceOf(synthetic[0].scene), "file");
  // A project file named by id: its current path decides.
  const byId = scene({ audio: { source: "asset:abc", offset_ms: 0 } });
  assert.equal(voiceSourceOf(byId, (r) => (r === "asset:abc" ? "assets/recordings/take-3.wav" : r)), "recording");
  assert.equal(voiceSourceOf(byId), "file");
  assert.ok(isRecordingPath("./assets/recordings/a.wav"));
  assert.ok(!isRecordingPath("assets/recordings-old/a.wav"));
  assert.ok(!isRecordingPath("public/assets/voice.wav"));
});

test("each choice sets and clears exactly the documented fields", () => {
  const narrated = scene({ narration: { voice: "zf_001", text: "说的话" } });
  const filed = scene({ audio: { source: "assets/voice.wav", offset_ms: 250 } });

  // 合成旁白: audio cleared, narration kept (or a new one with the automatic voice).
  assert.deepEqual(chooseVoiceSource(filed, "tts").patch, { audio: null, narration: { voice: null } });
  assert.deepEqual(chooseVoiceSource(synthetic[0].scene, "tts").patch, { audio: null, narration: { voice: "zf_001", text: "台词" } });
  // 无: both cleared.
  assert.deepEqual(chooseVoiceSource(narrated, "none").patch, { audio: null, narration: null });
  assert.deepEqual(chooseVoiceSource(filed, "none").patch, { audio: null, narration: null });
  // 录音 / 音频文件 with nothing to play yet: nothing written, the controls show.
  for (const c of ["recording", "file"] as const) {
    const r = chooseVoiceSource(narrated, c);
    assert.deepEqual(r.patch, {});
    assert.equal(r.pending, true);
    assert.deepEqual(r.memo.narration, narrated.narration, "the narration is remembered");
  }
  // A new file or take: the file plays, narration cleared.
  assert.deepEqual(withVoiceFile("assets/recordings/a-1.wav"), { audio: { source: "assets/recordings/a-1.wav", offset_ms: 0 }, narration: null });
  // The same choice again: nothing.
  assert.deepEqual(chooseVoiceSource(filed, "file").patch, {});
});

test("every combination in the fixtures (and the ones they lack) survives a switch and back", () => {
  const all = [...fixtureScenes(), ...synthetic];
  const seen = new Set<string>();
  for (const { where, scene: s } of all) {
    const from = voiceSourceOf(s);
    seen.add(from);
    for (const to of VOICE_SOURCES) {
      const there = chooseVoiceSource(s, to);
      const switched = apply(s, there.patch);
      if (!there.pending) assert.equal(voiceSourceOf(switched), to, `${where}: ${from} → ${to}`);
      else assert.deepEqual(voice(switched), voice(s), `${where}: a pending choice writes nothing`);
      // Never anything but the two voice fields.
      for (const k of Object.keys(there.patch)) assert.ok(k === "audio" || k === "narration", `${where}: wrote ${k}`);
      // Recording files are never touched: only `audio` points elsewhere.
      const back = chooseVoiceSource(switched, from, there.memo);
      const restored = apply(switched, back.patch);
      const want = voice(s);
      if (back.pending) {
        // Only an empty file entry (old "Add audio" before a file was chosen) is not restored: it
        // comes back as a pending file choice.
        assert.ok(from === "file" && !s.audio!.source.trim(), `${where}: ${from} → ${to} → pending`);
        continue;
      }
      assert.equal(voiceSourceOf(restored), from, `${where}: ${from} → ${to} → ${from}`);
      // A scene with both a file and an (ignored) narration comes back without the ignored
      // narration once its file had to be restored after a switch away; it stays remembered.
      if (s.audio && s.narration && to !== from && !there.pending) {
        assert.deepEqual(voice(restored).audio, want.audio, `${where}: audio restored`);
        assert.deepEqual(back.memo.narration, s.narration, `${where}: narration remembered`);
      } else {
        assert.deepEqual(voice(restored), want, `${where}: ${from} → ${to} → ${from}`);
      }
    }
    // The video's own sound is not a voice field: no choice changes it.
    if (s.video) for (const to of VOICE_SOURCES) assert.equal(apply(s, chooseVoiceSource(s, to).patch).video, s.video);
  }
  assert.deepEqual([...seen].sort(), ["file", "none", "recording", "tts"] as VoiceSource[]);
});

test("switching file → recording → file restores each from memory", () => {
  let s = scene({ audio: { source: "assets/voice.wav", offset_ms: 300 } });
  let memo: VoiceMemo = {};
  // A take is kept: the scene now plays it.
  s = apply(s, withVoiceFile("assets/recordings/a-1.wav"));
  memo = { file: { source: "assets/voice.wav", offset_ms: 300 } };
  let r = chooseVoiceSource(s, "file", memo);
  s = apply(s, r.patch);
  assert.deepEqual(s.audio, { source: "assets/voice.wav", offset_ms: 300 });
  r = chooseVoiceSource(s, "recording", r.memo);
  s = apply(s, r.patch);
  assert.deepEqual(s.audio, { source: "assets/recordings/a-1.wav", offset_ms: 0 }, "the take is attached again, never deleted");
});

test("section summaries", () => {
  const sum = (id: SectionId, p: Partial<Scene>, c = {}) => sectionSummary(id, scene(p), c);
  assert.equal(sum("picture", { video: { src: "assets/clips/IMG_3103.mp4", fit_time: "loop" } }), "Video · IMG_3103.mp4 · Loop");
  assert.equal(sum("picture", { video: { src: "asset:9", fit_time: "stretch" } }, { nameOf: () => "IMG_1.mov" }), "Video · IMG_1.mov · Stretch");
  assert.equal(sum("picture", { video: { src: "a/b.mp4" }, motion: "zoom_in" }), "Video · b.mp4 · Freeze · Zoom in");
  assert.equal(sum("picture", { image: "assets/sample.png", keyframes: [{ at_ms: 0 }, { at_ms: 500 }] }), "Image · sample.png · 2 keyframes");
  assert.equal(sum("picture", {}), "Solid background");

  assert.equal(sum("text", { text: "Hello world", highlights: ["world"] }), "“Hello world” · 1 highlights");
  assert.equal(sum("text", { text: "一二三四五六七八九十一二三四五" }), "“一二三四五六七八九十一二三四…”");
  assert.equal(sum("text", { text: null }), "No text");
  assert.equal(sum("text", { text: null, template: { name: "title_card", params: {} } }, { templateLabel: "标题卡" }), "Template 标题卡");

  assert.equal(sum("voice", { narration: { voice: "zf_001" } }), "Narration · Kokoro zf_001");
  assert.equal(sum("voice", { narration: { voice: null } }, { engine: "say" }), "Narration · say default voice");
  assert.equal(sum("voice", { narration: { voice: "Tingting", text: "台词" } }), "Narration · say Tingting · script");
  assert.equal(sum("voice", { audio: { source: "assets/recordings/intro-1.wav", offset_ms: 0 } }), "Recording · intro-1.wav");
  assert.equal(sum("voice", { audio: { source: "assets/v.m4a", offset_ms: 1500 } }), "Audio · v.m4a · offset 1.5 s");
  assert.equal(sum("voice", { audio: { source: "", offset_ms: 0 } }), "Audio · No file chosen");
  assert.equal(sum("voice", { video: { src: "c.mp4", volume: 0.5 }, sfx: [{ src: "a.wav", at_ms: 0 }] as Scene["sfx"] }), "Video audio 50% · 1 sound effects");
  assert.equal(sum("voice", {}), "No audio");

  assert.equal(sum("timing", { duration_mode: "speech", duration_ms: 1000 }), "Follows narration · min 1.0 s");
  assert.equal(sum("timing", { duration_mode: "fixed", duration_ms: 4000 }), "Fixed · 4.0 s");
  assert.equal(sum("timing", { duration_ms: 4000 }, { shownMs: 5230 }), "Auto · 4.0 s · final 5.2 s");
  assert.equal(sum("timing", { duration_mode: "clip", duration_ms: 1000 }, { shownMs: 1000 }), "Follows media · min 1.0 s");

  assert.equal(sum("layers", {}), "No layers");
  assert.equal(sum("layers", { layers: [{}, {}] as Scene["layers"] }), "2 layers");
  assert.equal(sum("avatar", {}), "Not set");
  assert.equal(sum("avatar", {}, { avatarDefault: true }), "Follows whole video");
  assert.equal(sum("avatar", { avatar: { enabled: false } }), "Hidden in this scene");
  assert.equal(sum("avatar", { avatar: { photo: "p.png", corner: "top_left" } }), "Custom photo · position top left");

  // Every section has a title and a default; the heavy ones start closed.
  for (const id of Object.keys(SECTION_TITLE) as SectionId[]) assert.equal(typeof SECTION_DEFAULT_OPEN[id], "boolean");
  assert.equal(SECTION_DEFAULT_OPEN.layers, false);
});
