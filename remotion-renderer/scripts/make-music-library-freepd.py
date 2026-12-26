#!/usr/bin/env python3
"""Adds the FreePD.com tracks (CC0) to the music library.

  scripts/make-music-library-freepd.py DIR [--vimmer PATH]

DIR holds "<title>.mp3" for every row of freepd-tracks.json, exactly as archived at
https://archive.org/details/freepd (FreePD.com itself closed in 2025; its pages, kept by
web.archive.org, state "all licensed CC0 1.0 Universal Public Domain Dedication").

Each track is finished as in make-music-library-real.sh: 44.1 kHz stereo, -18 LUFS, a limiter at
-3 dBFS, the gain corrected once after it, AAC 128 kb/s without metadata. Silence at the start is
cut, and `start` skips a slow opening, because an ad has no time for one. A track longer than
MAX_S ends there with a fade. Tempo and first beat come from `vimmer beats` on the finished file,
and are kept only when the detector is sure and its beats lie on one even grid.
"""
import argparse, json, math, re, statistics, subprocess, sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
LIB = HERE.parent / "public/assets/music/library"
PAGE = "https://archive.org/details/freepd"
MAX_S, FADE_S, LUFS = 100.0, 4.0, -18.0
LIMIT = "alimiter=limit=0.708:attack=5:release=80:level=disabled:latency=1"


def ff(*a):
    r = subprocess.run(["ffmpeg", "-y", "-hide_banner", "-nostats", *map(str, a)], capture_output=True, text=True)
    if r.returncode:
        raise RuntimeError(r.stderr[-600:])
    return r.stderr


def loudness(src, pre, chain):
    return float(re.findall(r"I:\s+(-?[\d.]+) LUFS", ff(*pre, "-i", src, "-af", f"{chain},ebur128", "-f", "null", "-"))[-1])


def length(f):
    return float(subprocess.run(["ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", str(f)], capture_output=True, text=True, check=True).stdout)


def grid(beats):
    """(bpm, first beat) when every beat lies within 45 ms of one even grid, else None."""
    if len(beats) < 16:
        return None
    n = len(beats)
    mx, my = (n - 1) / 2, statistics.fmean(beats)
    step = sum((i - mx) * (b - my) for i, b in enumerate(beats)) / sum((i - mx) ** 2 for i in range(n))
    first = my - step * mx
    if max(abs(b - first - i * step) for i, b in enumerate(beats)) > 45:
        return None
    return round(60000 / step, 2), max(0, round(first % step))


def slug(t):
    return re.sub(r"[^a-z0-9]+", "-", t.lower().replace("'", "")).strip("-")


def make(row, src_dir, vimmer):
    src, out = src_dir / f"{row['title']}.mp3", LIB / f"{slug(row['title'])}.m4a"
    pre = ["-ss", row["start"]] if row.get("start") else []
    chain = "aresample=44100,aformat=sample_fmts=fltp:channel_layouts=stereo,silenceremove=start_periods=1:start_threshold=-50dB"
    if length(src) - row.get("start", 0) > MAX_S + 5:
        chain += f",atrim=end={MAX_S},afade=t=out:st={MAX_S - FADE_S}:d={FADE_S}"
    g = LUFS - loudness(src, pre, chain)
    g += LUFS - loudness(src, pre, f"{chain},volume={g:.3f}dB,{LIMIT}")
    ff(*pre, "-i", src, "-af", f"{chain},volume={g:.3f}dB,{LIMIT}", "-ac", 2, "-ar", 44100, "-c:a", "aac", "-b:a", "128k",
       "-map_metadata", -1, "-vn", "-fflags", "+bitexact", "-flags:a", "+bitexact", out)
    b = json.loads(subprocess.run([vimmer, "beats", str(out), "--json"], capture_output=True, text=True).stdout or "{}")
    even = grid(b["beats_ms"]) if b.get("ok") and not b.get("low_confidence") else None
    credit = {"title": row["title"], "artist": row["artist"], "page": PAGE, "license": "CC0-1.0"}
    return {
        "id": slug(row["title"]), "file": out.name, "title": row["title"], "moods": row["moods"], "energy": row["energy"],
        **({"bpm": even[0]} if even else {}), "beat_offset_ms": even[1] if even else 0,
        "duration_ms": round(length(out) * 1000), "loopable": False,
        "license": f"CC0-1.0, {row['artist']}, FreePD.com, {PAGE}", "credit": credit,
        "how_made": "scripts/make-music-library-freepd.py from the FreePD.com file: 44.1 kHz stereo, -18 LUFS, peaks limited to -3 dBFS, at most 100 s, AAC 128 kb/s",
    }


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("dir", type=Path)
    p.add_argument("--vimmer", default="vimmer")
    a = p.parse_args()
    rows = json.loads((HERE / "freepd-tracks.json").read_text())
    missing = [r["title"] for r in rows if not (a.dir / f"{r['title']}.mp3").is_file()]
    if missing:
        sys.exit("missing: " + ", ".join(missing))
    with ThreadPoolExecutor(5) as pool:
        new = list(pool.map(lambda r: make(r, a.dir, a.vimmer), rows))
    index = LIB / "library.json"
    lib = json.loads(index.read_text())
    ids = {t["id"] for t in new}
    old = [t for t in lib["tracks"] if t["id"] not in ids]
    lib["tracks"] = [t for t in old if not t.get("placeholder")] + new + [t for t in old if t.get("placeholder")]
    index.write_text(json.dumps(lib, ensure_ascii=False, indent=2) + "\n")
    for t in new:
        print(f"{t['id']:<28}{t['duration_ms'] / 1000:>6.1f} s  {t.get('bpm', '-'):>7} bpm  {(LIB / t['file']).stat().st_size / 1e6:.2f} MB")


if __name__ == "__main__":
    main()
