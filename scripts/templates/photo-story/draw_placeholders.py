#!/usr/bin/env python3
"""Draws the five placeholder pictures of templates/photo-story (a trip in illustrations).

Each picture is an SVG (gradients and silhouettes, no text) rasterized with `vimmer rasterize`
(headless Chrome) and saved as a 1600x900 JPEG with ffmpeg. Run from the repository root:

    python3 scripts/templates/photo-story/draw_placeholders.py [path/to/vimmer]

Standard library only; the pictures are made here, so they carry no third-party licence.
"""
import math
import random
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

W, H = 1600, 900
OUT = Path("templates/photo-story/assets")


def ridge(seed, base, amp, rough, step=40):
    """A mountain ridge as an SVG path closed at the bottom."""
    rnd = random.Random(seed)
    pts, y = [], base
    for x in range(-step, W + 2 * step, step):
        y += rnd.uniform(-rough, rough)
        y = min(max(y, base - amp), base + amp)
        pts.append((x, y))
    d = f"M{-step},{H} " + " ".join(f"L{x:.0f},{y:.0f}" for x, y in pts) + f" L{W + 2 * step},{H} Z"
    return d


def pines(seed, n, y0, y1, color, scale=1.0):
    rnd = random.Random(seed)
    out = []
    for _ in range(n):
        x = rnd.uniform(0, W)
        y = rnd.uniform(y0, y1)
        h = rnd.uniform(70, 150) * scale * (0.6 + (y - y0) / max(1, y1 - y0))
        w = h * 0.38
        out.append(f'<path d="M{x:.0f},{y - h:.0f} L{x + w / 2:.0f},{y:.0f} L{x - w / 2:.0f},{y:.0f} Z" fill="{color}"/>')
    return "".join(out)


def svg(defs, body):
    return f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}"><defs>{defs}</defs>{body}</svg>'


def lin(id_, stops, x2=0, y2=1):
    s = "".join(f'<stop offset="{o}" stop-color="{c}"/>' for o, c in stops)
    return f'<linearGradient id="{id_}" x1="0" y1="0" x2="{x2}" y2="{y2}">{s}</linearGradient>'


def rad(id_, stops):
    s = "".join(f'<stop offset="{o}" stop-color="{c}" stop-opacity="{a}"/>' for o, c, a in stops)
    return f'<radialGradient id="{id_}">{s}</radialGradient>'


def dawn():
    defs = lin("sky", [(0, "#2b2d5c"), (0.45, "#b0567a"), (0.8, "#f4a261"), (1, "#ffd6a0")]) + rad("sun", [(0, "#fff4d6", 1), (0.35, "#ffd08a", 0.9), (1, "#ffb36b", 0)])
    body = '<rect width="100%" height="100%" fill="url(#sky)"/>'
    body += '<circle cx="1050" cy="560" r="260" fill="url(#sun)"/>'
    for seed, base, col in [(1, 470, "#7a4a7e"), (2, 560, "#5a3768"), (3, 650, "#3d2752"), (4, 760, "#24173a")]:
        body += f'<path d="{ridge(seed, base, 120, 45)}" fill="{col}"/>'
    return svg(defs, body)


def lake():
    defs = lin("sky", [(0, "#9fd3e6"), (0.5, "#d8eef2"), (1, "#f2f6ef")]) + lin("water", [(0, "#4f8fa6"), (1, "#1d4a5e")])
    body = '<rect width="100%" height="100%" fill="url(#sky)"/>'
    body += f'<path d="{ridge(7, 380, 90, 40)}" fill="#8aa9b8"/>'
    body += f'<path d="{ridge(8, 450, 60, 30)}" fill="#5f8696"/>'
    body += '<rect y="520" width="100%" height="380" fill="url(#water)"/>'
    body += pines(11, 60, 470, 540, "#20403a", 1.0)
    for i in range(14):
        y = 560 + i * 24
        body += f'<rect x="{200 + (i * 97) % 900}" y="{y}" width="{260 + (i * 53) % 300}" height="3" fill="#ffffff" opacity="0.25"/>'
    return svg(defs, body)


def town():
    defs = lin("sky", [(0, "#14213d"), (0.6, "#3a3f78"), (1, "#e07a5f")])
    body = '<rect width="100%" height="100%" fill="url(#sky)"/>'
    body += '<circle cx="300" cy="180" r="46" fill="#f6e7c1"/>'
    rnd = random.Random(21)
    x = -20
    while x < W:
        w = rnd.randint(110, 200)
        h = rnd.randint(260, 520)
        col = rnd.choice(["#1b1b33", "#222244", "#17172b"])
        body += f'<rect x="{x}" y="{H - h}" width="{w}" height="{h}" fill="{col}"/>'
        body += f'<path d="M{x - 8},{H - h} L{x + w / 2},{H - h - 70} L{x + w + 8},{H - h} Z" fill="{col}"/>'
        for wy in range(H - h + 40, H - 60, 70):
            for wx in range(x + 18, x + w - 30, 46):
                if rnd.random() < 0.55:
                    body += f'<rect x="{wx}" y="{wy}" width="22" height="34" rx="3" fill="#ffd58a" opacity="{rnd.uniform(0.6, 1):.2f}"/>'
        x += w + rnd.randint(-10, 14)
    return svg(defs, body)


def forest():
    defs = lin("sky", [(0, "#dfe9c8"), (1, "#a7c79a")]) + rad("light", [(0, "#fffbe0", 0.9), (1, "#fffbe0", 0)])
    body = '<rect width="100%" height="100%" fill="url(#sky)"/>'
    body += '<circle cx="800" cy="200" r="520" fill="url(#light)"/>'
    for seed, (y0, y1, col, sc) in enumerate([(380, 460, "#7fa47a", 0.9), (470, 600, "#4d7a55", 1.4), (620, 820, "#2a4a35", 2.2)]):
        body += pines(30 + seed, 40 - seed * 10, y0, y1, col, sc)
    body += '<path d="M620,900 C700,760 760,700 800,640 C840,700 900,760 980,900 Z" fill="#c9b48a"/>'
    return svg(defs, body)


def sea():
    defs = lin("sky", [(0, "#3b1f4a"), (0.5, "#c2456b"), (1, "#ff9f5a")]) + lin("sea", [(0, "#d9603f"), (1, "#3a1840")]) + rad("sun", [(0, "#fff1c9", 1), (0.5, "#ffc36b", 0.85), (1, "#ff9f5a", 0)])
    body = '<rect width="100%" height="100%" fill="url(#sky)"/>'
    body += '<circle cx="800" cy="560" r="300" fill="url(#sun)"/>'
    body += '<rect y="560" width="100%" height="340" fill="url(#sea)"/>'
    for i in range(18):
        y = 580 + i * 18
        w = 420 - i * 14
        body += f'<rect x="{800 - w / 2:.0f}" y="{y}" width="{w}" height="4" rx="2" fill="#ffe2a8" opacity="{0.8 - i * 0.04:.2f}"/>'
    body += '<path d="M260,640 L420,640 L390,668 L290,668 Z" fill="#1f0f26"/><path d="M335,640 L335,520 L400,630 Z" fill="#1f0f26"/>'
    body += f'<path d="{ridge(41, 600, 30, 12)}" fill="none"/>'
    return svg(defs, body)


PICTURES = {"photo-1": dawn, "photo-2": lake, "photo-3": town, "photo-4": forest, "photo-5": sea}


def main():
    vimmer = sys.argv[1] if len(sys.argv) > 1 else shutil.which("vimmer") or "/Volumes/XDisk/cargo-target/release/vimmer"
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        for name, draw in PICTURES.items():
            (tmp / f"{name}.svg").write_text(draw())
        subprocess.run([vimmer, "rasterize", "--size", f"{W}x{H}", "--out-dir", str(tmp), *[str(tmp / f"{n}.svg") for n in PICTURES]], check=True)
        for name in PICTURES:
            subprocess.run(["ffmpeg", "-y", "-v", "error", "-i", str(tmp / f"{name}.png"), "-q:v", "4", str(OUT / f"{name}.jpg")], check=True)
            print(OUT / f"{name}.jpg", (OUT / f"{name}.jpg").stat().st_size // 1000, "KB")


if __name__ == "__main__":
    main()
