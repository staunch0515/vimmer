#!/usr/bin/env node
// The derived preview files the mocked desktop shell (editor/src/studio/fake.ts) serves for the
// dev server's test media: `strip.jpg` (filmstrip) for each clip under public/assets/clips and
// `wave.json` (waveform peaks) for each file with sound, made with ffmpeg exactly as the import
// pipeline makes them (rust-core/crates/vimmer-media/src/media_cache.rs: strip_geometry,
// strip_args, wave_decode_args, wave_peaks). Written to public/generated/media/fake-<file name>/
// (git-ignored, a few kB each). Run once: `node scripts/make-fake-derived-media.mjs`.
// Without them the mocked shell still works; the timeline then shows plain blocks.
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, writeFileSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const pub = join(dirname(fileURLToPath(import.meta.url)), "..", "public");
const out = join(pub, "generated", "media");
const ffmpeg = process.env.FFMPEG ?? "ffmpeg";
const ffprobe = process.env.FFPROBE ?? "ffprobe";

const probe = (file) => {
  const json = JSON.parse(execFileSync(ffprobe, ["-v", "error", "-show_entries", "format=duration:stream=codec_type,width,height", "-of", "json", file]).toString());
  const video = json.streams.find((s) => s.codec_type === "video");
  return {
    durationMs: Math.round(Number(json.format.duration) * 1000),
    width: video?.width ?? 0,
    height: video?.height ?? 0,
    hasVideo: !!video,
    hasAudio: json.streams.some((s) => s.codec_type === "audio"),
  };
};

// media_cache.rs strip_geometry
const geometry = (durationMs, width, height) => {
  const intervalMs = Math.max(1000, Math.ceil(durationMs / 120));
  const tiles = Math.min(120, Math.max(1, Math.ceil(durationMs / intervalMs)));
  const aspect = width > 0 && height > 0 ? width / height : 16 / 9;
  const tileWidth = Math.min(Math.max(1, Math.round(90 * aspect)), Math.floor(65000 / tiles));
  return { tiles, tileWidth, tileHeight: 90, intervalMs };
};

const strip = (file, dir, g) =>
  execFileSync(ffmpeg, [
    "-y", "-hide_banner", "-nostdin", "-loglevel", "error", "-i", file, "-map", "0:v:0",
    "-vf", `fps=1000/${g.intervalMs}:round=up,scale=${g.tileWidth}:${g.tileHeight},setsar=1,tile=${g.tiles}x1`,
    "-frames:v", "1", "-update", "1", "-q:v", "4", join(dir, "strip.jpg"),
  ]);

// media_cache.rs wave_decode_args + wave_peaks (8 kHz mono, 50 peaks a second)
const wave = (file, dir) => {
  const pcm = execFileSync(ffmpeg, ["-y", "-hide_banner", "-nostdin", "-loglevel", "error", "-i", file, "-map", "0:a:0", "-vn", "-ac", "1", "-ar", "8000", "-f", "s16le", "-c:a", "pcm_s16le", "pipe:1"], { maxBuffer: 1 << 28 });
  const samples = new Int16Array(pcm.buffer, pcm.byteOffset, Math.floor(pcm.length / 2));
  const peaks = [];
  for (let i = 0; i < samples.length; i += 160) {
    let m = 0;
    for (let k = i; k < Math.min(samples.length, i + 160); k += 1) m = Math.max(m, Math.abs(samples[k]));
    peaks.push(Math.min(255, Math.round((m / 32768) * 255)));
  }
  writeFileSync(join(dir, "wave.json"), JSON.stringify({ per_second: 50, peaks }));
};

const files = [
  ...readdirSync(join(pub, "assets", "clips")).filter((f) => /\.(mp4|mov|m4v|webm)$/i.test(f)).map((f) => join(pub, "assets", "clips", f)),
  ...["voiceover-demo.wav", "pad-loop.m4a"].map((f) => join(pub, "assets", f)),
  ...(existsSync(join(pub, "assets", "recordings")) ? readdirSync(join(pub, "assets", "recordings")).filter((f) => /\.(wav|m4a|mp3)$/i.test(f)).map((f) => join(pub, "assets", "recordings", f)) : []),
].filter((f) => existsSync(f) && !basename(f).startsWith("._"));

const facts = {};
for (const file of files) {
  const name = basename(file);
  const dir = join(out, `fake-${name}`);
  mkdirSync(dir, { recursive: true });
  const p = probe(file);
  const made = [];
  if (p.hasVideo) {
    const g = geometry(p.durationMs, p.width, p.height);
    strip(file, dir, g);
    facts[name] = g;
    made.push(`strip ${g.tiles}×${g.tileWidth}px every ${g.intervalMs} ms`);
  }
  if (p.hasAudio) {
    wave(file, dir);
    made.push("wave");
  }
  console.log(`${name}: ${made.join(", ") || "nothing"}`);
}
writeFileSync(join(out, "fake-index.json"), JSON.stringify(facts, null, 1));
