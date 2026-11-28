#!/usr/bin/env python3
"""Draws the placeholder pictures of templates/before-after: the same living room before and
after a makeover (1600x900 each, the same perspective so the wipe and the split line up).

SVG drawn here, rasterized with `vimmer rasterize` (headless Chrome), saved as JPEG with ffmpeg.
Run from the repository root:

    python3 scripts/templates/before-after/draw_placeholders.py [path/to/vimmer]

Standard library only; the pictures are made here, so they carry no third-party licence.
"""
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

W, H = 1600, 900
OUT = Path("templates/before-after/assets")
WALL_Y = 640  # where the back wall meets the floor


def room(wall, floor, extra):
    s = f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}">'
    s += f'<rect width="{W}" height="{WALL_Y}" fill="{wall}"/>'
    s += f'<rect y="{WALL_Y}" width="{W}" height="{H - WALL_Y}" fill="{floor}"/>'
    return s + extra + "</svg>"


def before():
    x = ""
    # Faded striped wallpaper, a stain, a small dim window with a torn blind.
    for i in range(0, W, 80):
        x += f'<rect x="{i}" y="0" width="36" height="{WALL_Y}" fill="#a39674" opacity="0.35"/>'
    x += '<ellipse cx="1260" cy="170" rx="120" ry="70" fill="#7d6f4f" opacity="0.35"/>'
    x += '<rect x="230" y="150" width="300" height="260" fill="#8d9aa0"/><rect x="230" y="150" width="300" height="150" fill="#cfc6a8"/>'
    x += '<rect x="230" y="150" width="300" height="260" fill="none" stroke="#5e5442" stroke-width="14"/>'
    for i in range(6):
        x += f'<rect x="236" y="{160 + i * 22}" width="288" height="8" fill="#b3a986"/>'
    # Bare bulb.
    x += '<rect x="797" y="0" width="6" height="140" fill="#3b3328"/><circle cx="800" cy="160" r="26" fill="#f2e2a0"/><circle cx="800" cy="160" r="70" fill="#f2e2a0" opacity="0.15"/>'
    # Boxy brown sofa, a crate as a table, a dull worn rug.
    x += '<rect x="560" y="470" width="560" height="150" rx="12" fill="#6b4a33"/><rect x="560" y="410" width="560" height="90" rx="12" fill="#7a5539"/>'
    x += '<rect x="530" y="430" width="60" height="190" rx="10" fill="#5b3e2b"/><rect x="1090" y="430" width="60" height="190" rx="10" fill="#5b3e2b"/>'
    x += '<rect x="560" y="620" width="20" height="40" fill="#3b2a1d"/><rect x="1100" y="620" width="20" height="40" fill="#3b2a1d"/>'
    x += '<polygon points="520,720 1180,720 1260,860 440,860" fill="#8b7f6a"/>'
    x += '<rect x="700" y="690" width="200" height="90" fill="#9a7b52"/><line x1="700" y1="735" x2="900" y2="735" stroke="#6e5638" stroke-width="6"/>'
    # Boxes in the corner.
    x += '<rect x="1290" y="500" width="170" height="140" fill="#b08b5a"/><rect x="1330" y="420" width="120" height="90" fill="#c19a66"/>'
    # A dim, flat light over everything.
    x += f'<rect width="{W}" height="{H}" fill="#2a2418" opacity="0.28"/>'
    return room("#c8bb93", "#7b6d56", x)


def after():
    x = ""
    # A big bright window with a view of trees.
    x += '<rect x="200" y="110" width="380" height="380" fill="#bfe3f2"/>'
    x += '<clipPath id="pane"><rect x="200" y="110" width="380" height="380"/></clipPath>'
    x += '<g clip-path="url(#pane)"><circle cx="300" cy="400" r="90" fill="#7cb68a"/><circle cx="430" cy="430" r="110" fill="#5d9e73"/><circle cx="520" cy="380" r="70" fill="#8cc59a"/></g>'
    x += '<rect x="200" y="110" width="380" height="380" fill="none" stroke="#ffffff" stroke-width="16"/><line x1="390" y1="110" x2="390" y2="490" stroke="#ffffff" stroke-width="10"/>'
    # A framed print and a pendant lamp.
    x += '<rect x="1240" y="150" width="200" height="250" fill="#ffffff"/><rect x="1260" y="170" width="160" height="210" fill="#f4a261"/><circle cx="1340" cy="250" r="50" fill="#e76f51"/>'
    x += '<rect x="797" y="0" width="6" height="110" fill="#2b2b2b"/><path d="M730,170 L870,170 L830,110 L770,110 Z" fill="#2a9d8f"/><ellipse cx="800" cy="180" rx="120" ry="30" fill="#fff6d8" opacity="0.6"/>'
    # Teal sofa with cushions, a round rug, a wooden table, plants.
    x += '<polygon points="520,720 1180,720 1260,860 440,860" fill="#f1e3c8"/>'
    x += '<ellipse cx="850" cy="790" rx="430" ry="70" fill="#e9c46a" opacity="0.55"/>'
    x += '<rect x="560" y="480" width="560" height="140" rx="30" fill="#2a9d8f"/><rect x="560" y="410" width="560" height="100" rx="30" fill="#33b3a3"/>'
    x += '<rect x="600" y="430" width="120" height="80" rx="18" fill="#f4a261"/><rect x="960" y="430" width="120" height="80" rx="18" fill="#e9c46a"/>'
    x += '<rect x="580" y="620" width="14" height="40" fill="#8a5a33"/><rect x="1086" y="620" width="14" height="40" fill="#8a5a33"/>'
    x += '<ellipse cx="800" cy="720" rx="130" ry="26" fill="#a0673c"/><rect x="790" y="720" width="20" height="60" fill="#8a5a33"/>'
    x += '<rect x="1330" y="560" width="90" height="100" rx="12" fill="#ffffff"/>'
    for dx, dy, r in [(-40, -50, 50), (40, -70, 55), (0, -110, 60), (-60, -110, 40), (60, -130, 42)]:
        x += f'<circle cx="{1375 + dx}" cy="{560 + dy}" r="{r}" fill="#4f8f5f"/>'
    # Wood floor boards.
    for i in range(0, W, 140):
        x += f'<line x1="{i}" y1="{WALL_Y}" x2="{i - 60}" y2="{H}" stroke="#c49a6c" stroke-width="3"/>'
    # Warm, even light.
    x += f'<rect width="{W}" height="{H}" fill="#fff7e6" opacity="0.08"/>'
    return room("#f7f4ee", "#d9b383", x)


PICTURES = {"before": before, "after": after}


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
