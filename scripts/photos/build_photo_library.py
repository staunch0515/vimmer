#!/usr/bin/env python3
"""Puts downloaded photos into the built-in photo library (photo-library/).

The photos are those of catalog.tsv (beside this file): CC0 pictures, with the words they are found
by in English, Chinese and Japanese. Download a photo from its `page` in the browser and keep the
file's name (it holds the photo's code, the end of the page's address), or name it by its number
("6.jpg"). Then:

    python3 scripts/photos/build_photo_library.py ~/Downloads/photos

Each photo is written upright as photos/photo-NNN.jpg (at most 2560 px) with a small
thumbs/photo-NNN.jpg, without the camera's data, and listed in library.json. Photos already in the
library stay, so the rest can be added later. Needs ffmpeg.
"""
import argparse
import csv
import json
import os
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
LIBRARY = HERE.parents[1] / "photo-library"
SCHEMA = "vimmer-photo-library/1"
MAX_SIDE = 2560
THUMB_SIDE = 400
# Below this a photo is soft in a full HD video.
MIN_SIDE = 1920
PICTURES = {".jpg", ".jpeg", ".png", ".webp"}


def catalog():
    with open(HERE / "catalog.tsv", encoding="utf-8", newline="") as f:
        return list(csv.DictReader(f, delimiter="\t"))


def find(folder, rows):
    """The file of each catalog row in `folder` (by the page's code, or the number as the name)."""
    files = [p for p in sorted(Path(folder).rglob("*")) if p.suffix.lower() in PICTURES and not p.name.startswith(".")]
    found, left = {}, []
    codes = {r["page"].rstrip("/")[-10:].upper(): r["number"] for r in rows if r["source"] == "stocksnap"}
    numbers = {r["number"] for r in rows}
    for p in files:
        name = p.stem.upper()
        number = next((n for code, n in codes.items() if code in name), None)
        if number is None and re.fullmatch(r"0*\d{1,3}", p.stem):
            number = p.stem.lstrip("0") if p.stem.lstrip("0") in numbers else None
        if number is None:
            left.append(p)
        else:
            found.setdefault(number, p)
    return found, left


def convert(src, out, side, quality):
    """`src` upright in `out`, at most `side` px, never enlarged; (width, height)."""
    tmp = out.with_name(out.stem + ".new.jpg")
    scale = f"scale=w='min({side},iw)':h='min({side},ih)':force_original_aspect_ratio=decrease:flags=lanczos"
    done = subprocess.run(
        ["ffmpeg", "-v", "error", "-y", "-i", str(src), "-map_metadata", "-1", "-frames:v", "1", "-vf", scale, "-pix_fmt", "yuvj420p", "-q:v", str(quality), str(tmp)],
        capture_output=True, text=True,
    )
    if done.returncode != 0:
        tmp.unlink(missing_ok=True)
        raise ValueError((done.stderr.strip().splitlines() or ["ffmpeg failed"])[-1])
    size = subprocess.run(
        ["ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height", "-of", "csv=p=0", str(tmp)],
        capture_output=True, text=True, check=True,
    ).stdout.strip().split(",")
    os.replace(tmp, out)
    return int(size[0]), int(size[1])


def entry(row, size):
    words = []
    for lang in ("en", "zh", "ja"):
        words += [w for w in row[lang].split() if w not in words]
    name = f"photo-{int(row['number']):03d}"
    return {
        "id": name, "file": f"photos/{name}.jpg", "thumb": f"thumbs/{name}.jpg",
        "width": size[0], "height": size[1], "category": row["category"], "title": row["title"], "words": words,
        "license": "CC0-1.0", "author": row["author"], "source": row["source"], "page": row["page"],
    }


def build(folder, library=LIBRARY, rows=None):
    """Adds what `folder` has to `library`; a report: added, small, failed, left (files), missing."""
    rows = rows if rows is not None else catalog()
    library = Path(library)
    for d in ("photos", "thumbs"):
        (library / d).mkdir(parents=True, exist_ok=True)
    listing = library / "library.json"
    have = {}
    if listing.is_file():
        have = {p["id"]: (p["width"], p["height"]) for p in json.loads(listing.read_text(encoding="utf-8"))["photos"] if (library / p["file"]).is_file() and (library / p["thumb"]).is_file()}
    found, left = find(folder, rows) if folder else ({}, [])
    report = {"added": [], "small": [], "failed": [], "left": [p.name for p in left], "missing": []}

    def one(row):
        name = f"photo-{int(row['number']):03d}"
        photo, thumb = library / "photos" / f"{name}.jpg", library / "thumbs" / f"{name}.jpg"
        try:
            size = convert(found[row["number"]], photo, MAX_SIDE, 4)
            if max(size) < MIN_SIDE:
                photo.unlink()
                return name, None, size
            convert(photo, thumb, THUMB_SIDE, 5)
            return name, size, None
        except (ValueError, OSError, subprocess.CalledProcessError) as e:
            return name, None, str(e)

    with ThreadPoolExecutor(4) as pool:
        for name, size, why in pool.map(one, [r for r in rows if r["number"] in found]):
            if size:
                have[name] = size
                report["added"].append(name)
            else:
                # Too small: its file is gone. Unreadable: an earlier one was not touched.
                small = isinstance(why, tuple)
                if small:
                    have.pop(name, None)
                report["small" if small else "failed"].append((name, why))
    photos = [entry(r, have[f"photo-{int(r['number']):03d}"]) for r in rows if f"photo-{int(r['number']):03d}" in have]
    report["missing"] = [int(r["number"]) for r in rows if f"photo-{int(r['number']):03d}" not in have]
    tmp = listing.with_suffix(".new")
    tmp.write_text(json.dumps({"schema": SCHEMA, "photos": photos}, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
    os.replace(tmp, listing)
    report["total"] = len(photos)
    return report


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("folder", nargs="?", help="the downloaded photos (none: only rewrite library.json from the catalog)")
    ap.add_argument("--library", default=str(LIBRARY))
    a = ap.parse_args()
    if a.folder and not Path(a.folder).is_dir():
        sys.exit(f"No folder {a.folder}")
    r = build(a.folder, a.library)
    print(f"Added or replaced {len(r['added'])}; the library has {r['total']} photos.")
    for name, size in r["small"]:
        print(f"  left out {name}: only {size[0]}×{size[1]} (at least {MIN_SIDE} px is needed)")
    for name, why in r["failed"]:
        print(f"  could not read {name}: {why}")
    for name in r["left"]:
        print(f"  not in the catalog: {name}")
    if r["missing"]:
        print(f"Not in the library yet ({len(r['missing'])}): {', '.join(map(str, r['missing']))}")


if __name__ == "__main__":
    main()
