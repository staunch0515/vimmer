#!/usr/bin/env python3
"""Draws the placeholder pictures of templates/event-invite: a stage cover (1080x1920) and a
speaker silhouette (800x800).

SVG drawn here, rasterized with `vimmer rasterize` (headless Chrome), saved as JPEG with ffmpeg.
Run from the repository root:

    python3 scripts/templates/event-invite/draw_placeholders.py [path/to/vimmer]

Standard library only; the pictures are made here, so they carry no third-party licence.
"""
import random
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

OUT = Path("templates/event-invite/assets")


def cover(w=1080, h=1920):
    rnd = random.Random(3)
    s = f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><defs>'
    s += '<linearGradient id="bg" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#120a2a"/><stop offset="0.6" stop-color="#2a1150"/><stop offset="1" stop-color="#0b0716"/></linearGradient>'
    s += '<linearGradient id="beam" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#ffe7b0" stop-opacity="0.75"/><stop offset="1" stop-color="#ffe7b0" stop-opacity="0"/></linearGradient>'
    s += '<radialGradient id="spot"><stop offset="0" stop-color="#fff3d1" stop-opacity="0.9"/><stop offset="1" stop-color="#fff3d1" stop-opacity="0"/></radialGradient>'
    s += '</defs><rect width="100%" height="100%" fill="url(#bg)"/>'
    k = w / 1080  # the beams and the spot are placed for a 1080-wide picture
    for x0, x1 in [(160, 380), (540, 540), (920, 700)]:
        s += f'<path d="M{x0 * k:.0f},0 L{(x1 - 260) * k:.0f},{h * 0.72} L{(x1 + 260) * k:.0f},{h * 0.72} Z" fill="url(#beam)" opacity="0.55"/>'
    s += f'<rect x="0" y="{h * 0.70}" width="{w}" height="{h * 0.05}" fill="#3a1d6e"/>'
    s += f'<ellipse cx="{w / 2}" cy="{h * 0.72}" rx="{420 * k:.0f}" ry="70" fill="url(#spot)"/>'
    # Small lights along the stage edge.
    for i in range(18):
        x = 40 + i * (w - 80) / 17
        s += f'<circle cx="{x:.0f}" cy="{h * 0.725:.0f}" r="7" fill="#ffd58a" opacity="{rnd.uniform(0.5, 1):.2f}"/>'
    # The audience: rows of heads and shoulders.
    for row in range(5):
        y = h * 0.80 + row * 85
        col = ["#1d1233", "#170e2a", "#120b22", "#0e0819", "#0a0612"][row]
        x = -40 + rnd.uniform(0, 60)
        while x < w + 60:
            r = rnd.uniform(34, 44) + row * 4
            s += f'<circle cx="{x:.0f}" cy="{y:.0f}" r="{r:.0f}" fill="{col}"/>'
            s += f'<rect x="{x - r * 1.5:.0f}" y="{y + r * 0.7:.0f}" width="{r * 3:.0f}" height="{r * 3:.0f}" rx="{r:.0f}" fill="{col}"/>'
            x += r * 2.4 + rnd.uniform(0, 30)
    # Confetti in the light.
    for _ in range(70):
        x, y = rnd.uniform(0, w), rnd.uniform(80, h * 0.65)
        c = rnd.choice(["#ffd166", "#ef476f", "#06d6a0", "#ffffff"])
        s += f'<rect x="{x:.0f}" y="{y:.0f}" width="10" height="18" rx="3" fill="{c}" opacity="0.7" transform="rotate({rnd.uniform(0, 180):.0f} {x:.0f} {y:.0f})"/>'
    return s + "</svg>", (w, h)


def speaker(w=800, h=800):
    s = f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><defs>'
    s += '<linearGradient id="bg" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#ffd6a5"/><stop offset="1" stop-color="#f08a5d"/></linearGradient></defs>'
    s += '<rect width="100%" height="100%" fill="url(#bg)"/>'
    s += '<circle cx="640" cy="140" r="120" fill="#ffffff" opacity="0.18"/><circle cx="110" cy="660" r="160" fill="#ffffff" opacity="0.12"/>'
    s += '<path d="M150,800 C160,600 270,520 400,520 C530,520 640,600 650,800 Z" fill="#3d2c4e"/>'
    s += '<path d="M340,520 L400,610 L460,520 Z" fill="#f4efe6"/>'
    s += '<rect x="360" y="440" width="80" height="100" rx="30" fill="#c98b6b"/>'
    s += '<ellipse cx="400" cy="340" rx="125" ry="145" fill="#d99a78"/>'
    s += '<path d="M272,330 C262,190 360,150 420,165 C500,170 545,230 530,330 C510,260 470,235 400,240 C330,245 290,280 272,330 Z" fill="#2b1d2f"/>'
    return s + "</svg>", (w, h)


PICTURES = {"cover": cover, "speaker": speaker}
# The same stage, square, for the scene library's Event cover (it fills both 16:9 and 9:16).
SQUARE = Path("scripts/templates/scene-library/event-cover-large.jpg")


def main():
    vimmer = sys.argv[1] if len(sys.argv) > 1 else shutil.which("vimmer") or "/Volumes/XDisk/cargo-target/release/vimmer"
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        for name, draw in PICTURES.items():
            svg, (w, h) = draw()
            (tmp / f"{name}.svg").write_text(svg)
            subprocess.run([vimmer, "rasterize", "--size", f"{w}x{h}", "--out-dir", str(tmp), str(tmp / f"{name}.svg")], check=True)
            subprocess.run(["ffmpeg", "-y", "-v", "error", "-i", str(tmp / f"{name}.png"), "-q:v", "4", str(OUT / f"{name}.jpg")], check=True)
            print(OUT / f"{name}.jpg", (OUT / f"{name}.jpg").stat().st_size // 1000, "KB")
        svg, (w, h) = cover(1920, 1920)
        (tmp / "square.svg").write_text(svg)
        subprocess.run([vimmer, "rasterize", "--size", f"{w}x{h}", "--out-dir", str(tmp), str(tmp / "square.svg")], check=True)
        subprocess.run(["ffmpeg", "-y", "-v", "error", "-i", str(tmp / "square.png"), "-q:v", "5", str(SQUARE)], check=True)
        print(SQUARE, SQUARE.stat().st_size // 1000, "KB")


if __name__ == "__main__":
    main()
