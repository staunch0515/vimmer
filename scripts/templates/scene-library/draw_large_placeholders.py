#!/usr/bin/env python3
"""Draws the photo-story placeholder pictures at twice their size (3200x1800) for the scene library.

The full-screen picture scenes (full-photo, framed-print, lower-third) also come in 9:16, where a
16:9 picture is cropped to a third of its width and enlarged to fill the frame: from a 1600x900
picture that is soft (and `vimmer check` says so). The same drawings rasterized at 3200x1800 fill
a 1080x1920 frame at about 1x. Run from the repository root, then run the scene generator:

    python3 scripts/templates/scene-library/draw_large_placeholders.py [path/to/vimmer]
    python3 scripts/templates/write_scene_templates.py
"""
import importlib.util
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("draw", HERE.parent / "photo-story" / "draw_placeholders.py")
draw = importlib.util.module_from_spec(spec)
spec.loader.exec_module(draw)

W, H = draw.W * 2, draw.H * 2
WANTED = ["photo-1", "photo-3", "photo-4"]


def main():
    vimmer = sys.argv[1] if len(sys.argv) > 1 else shutil.which("vimmer") or "/Volumes/XDisk/cargo-target/release/vimmer"
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        for name in WANTED:
            # Same drawing (its viewBox stays 1600x900), drawn at twice the size.
            svg = draw.PICTURES[name]().replace(f'width="{draw.W}" height="{draw.H}"', f'width="{W}" height="{H}"', 1)
            (tmp / f"{name}.svg").write_text(svg)
        subprocess.run([vimmer, "rasterize", "--size", f"{W}x{H}", "--out-dir", str(tmp), *[str(tmp / f"{n}.svg") for n in WANTED]], check=True)
        for name in WANTED:
            out = HERE / f"{name}-large.jpg"
            subprocess.run(["ffmpeg", "-y", "-v", "error", "-i", str(tmp / f"{name}.png"), "-q:v", "5", str(out)], check=True)
            print(out, out.stat().st_size // 1000, "KB")


if __name__ == "__main__":
    main()
