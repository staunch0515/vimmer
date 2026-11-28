#!/usr/bin/env python3
"""Draws the six placeholder pictures of templates/property-listing (a housing estate in
illustrations: the buildings, a room, the kitchen, a park, the station street, the view).

Each picture is an SVG (flat shapes, no text) rasterized with `vimmer rasterize` (headless
Chrome) and saved as a 1600x1200 JPEG with ffmpeg. Run from the repository root:

    python3 scripts/templates/property-listing/draw_placeholders.py [path/to/vimmer]

Standard library only; the pictures are made here, so they carry no third-party licence.
"""
import random
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

W, H = 1600, 1200
OUT = Path("templates/property-listing/assets")


def lin(id_, stops, vertical=True):
    xy = 'x1="0" y1="0" x2="0" y2="1"' if vertical else 'x1="0" y1="0" x2="1" y2="0"'
    s = "".join(f'<stop offset="{o}" stop-color="{c}"/>' for o, c in stops)
    return f'<linearGradient id="{id_}" {xy}>{s}</linearGradient>'


def svg(defs, body):
    return f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}"><defs>{defs}</defs>{body}</svg>'


def tree(x, y, r, leaf="#5f8f5a", trunk="#6b4e3a"):
    return f'<rect x="{x - r * 0.08:.0f}" y="{y:.0f}" width="{r * 0.16:.0f}" height="{r * 0.9:.0f}" fill="{trunk}"/><circle cx="{x:.0f}" cy="{y:.0f}" r="{r:.0f}" fill="{leaf}"/><circle cx="{x - r * 0.5:.0f}" cy="{y + r * 0.2:.0f}" r="{r * 0.7:.0f}" fill="{leaf}" opacity="0.85"/>'


def block(x, y, w, h, wall, win="#cfe3ef", rows=None, cols=None, balcony="#e9e4da"):
    rows = rows or int(h // 70)
    cols = cols or int(w // 80)
    out = f'<rect x="{x}" y="{y}" width="{w}" height="{h}" fill="{wall}"/>'
    cw, rh = w / cols, h / rows
    for r in range(rows):
        out += f'<rect x="{x}" y="{y + r * rh + rh * 0.78:.0f}" width="{w}" height="{rh * 0.1:.0f}" fill="{balcony}"/>'
        for c in range(cols):
            out += f'<rect x="{x + c * cw + cw * 0.2:.0f}" y="{y + r * rh + rh * 0.22:.0f}" width="{cw * 0.6:.0f}" height="{rh * 0.5:.0f}" fill="{win}"/>'
    return out


def exterior():
    defs = lin("sky", [(0, "#7cb6e6"), (1, "#dff0fb")])
    b = '<rect width="100%" height="100%" fill="url(#sky)"/>'
    b += '<circle cx="1320" cy="220" r="90" fill="#fff6d6"/>'
    b += block(140, 420, 520, 560, "#efe8dc") + block(760, 340, 640, 640, "#e6ddcf") + block(1440, 520, 260, 460, "#efe8dc")
    b += '<rect y="980" width="100%" height="220" fill="#8fb27a"/><rect y="1040" width="100%" height="60" fill="#cfc7b8"/>'
    rnd = random.Random(3)
    for i in range(12):
        b += tree(60 + i * 140 + rnd.uniform(-20, 20), 950 + rnd.uniform(-10, 20), 70 + rnd.uniform(-10, 20))
    return svg(defs, b)


def room():
    defs = lin("wall", [(0, "#f6f1e8"), (1, "#ece4d6")]) + lin("light", [(0, "#fff8e6"), (1, "#cfe6f5")])
    b = '<rect width="100%" height="100%" fill="url(#wall)"/>'
    b += '<rect y="860" width="100%" height="340" fill="#c8a57e"/>'
    for i in range(9):
        b += f'<rect x="{i * 180}" y="860" width="4" height="340" fill="#b8956f"/>'
    b += '<rect x="880" y="180" width="560" height="560" fill="url(#light)" stroke="#ffffff" stroke-width="22"/><rect x="1150" y="180" width="18" height="560" fill="#ffffff"/>'
    b += '<rect x="860" y="160" width="40" height="640" fill="#e8d9c4"/><rect x="1420" y="160" width="40" height="640" fill="#e8d9c4"/>'
    b += '<rect x="200" y="700" width="520" height="170" rx="30" fill="#7e8f9e"/><rect x="200" y="620" width="520" height="110" rx="30" fill="#8d9eae"/>'
    b += '<ellipse cx="560" cy="1020" rx="300" ry="60" fill="#e7dccb"/><rect x="460" y="900" width="200" height="16" rx="8" fill="#a07a55"/>'
    b += tree(1540, 640, 60, "#6c9a60", "#9b7b5c")
    return svg(defs, b)


def kitchen():
    defs = lin("wall", [(0, "#f2f4f3"), (1, "#e3e8e6")])
    b = '<rect width="100%" height="100%" fill="url(#wall)"/>'
    b += '<rect x="0" y="640" width="100%" height="560" fill="#ffffff"/><rect x="0" y="620" width="100%" height="40" fill="#cfd6d4"/>'
    for i in range(6):
        b += f'<rect x="{80 + i * 250}" y="700" width="220" height="420" rx="10" fill="#f4efe6" stroke="#dcd5c8" stroke-width="6"/><rect x="{170 + i * 250}" y="740" width="40" height="8" rx="4" fill="#b9b2a5"/>'
    for i in range(4):
        b += f'<rect x="{140 + i * 300}" y="160" width="260" height="300" rx="10" fill="#f4efe6" stroke="#dcd5c8" stroke-width="6"/>'
    b += '<rect x="1300" y="140" width="220" height="380" fill="#cfe6f5" stroke="#ffffff" stroke-width="16"/>'
    b += '<rect x="520" y="560" width="300" height="60" rx="10" fill="#9aa6a3"/><circle cx="600" cy="590" r="20" fill="#6f7b78"/><circle cx="740" cy="590" r="20" fill="#6f7b78"/>'
    b += '<path d="M1000,560 q30,-90 60,0" fill="none" stroke="#9aa6a3" stroke-width="14"/>'
    return svg(defs, b)


def park():
    defs = lin("sky", [(0, "#a9d4f0"), (1, "#eaf6fb")])
    b = '<rect width="100%" height="100%" fill="url(#sky)"/>'
    b += '<path d="M0,700 C400,620 900,660 1600,600 L1600,1200 L0,1200 Z" fill="#9cc27f"/>'
    b += '<path d="M700,1200 C760,1000 820,880 900,700 L960,700 C920,880 900,1000 960,1200 Z" fill="#e3d6b8"/>'
    rnd = random.Random(7)
    for i in range(16):
        x = rnd.uniform(0, W)
        b += tree(x, rnd.uniform(560, 760), rnd.uniform(60, 120), rnd.choice(["#5f8f5a", "#6fa364", "#4f7e4c"]))
    b += '<rect x="300" y="900" width="200" height="20" rx="8" fill="#a07a55"/><rect x="310" y="920" width="12" height="60" fill="#7b5a3f"/><rect x="478" y="920" width="12" height="60" fill="#7b5a3f"/>'
    b += '<circle cx="1250" cy="960" r="70" fill="#f2c6d0"/><circle cx="1300" cy="1000" r="60" fill="#f6d4dc"/>'
    return svg(defs, b)


def station():
    defs = lin("sky", [(0, "#f6c98a"), (1, "#fdebd0")])
    b = '<rect width="100%" height="100%" fill="url(#sky)"/>'
    shops = ["#e9d7c3", "#d9c6b0", "#efe2d0", "#e2cdb6", "#d6c2ad"]
    for i, c in enumerate(shops):
        x = i * 340 - 20
        h = 420 + (i % 2) * 120
        b += f'<rect x="{x}" y="{900 - h}" width="320" height="{h}" fill="{c}"/>'
        b += f'<rect x="{x + 30}" y="{780 - h // 3}" width="260" height="40" fill="{["#c94f3d", "#3d6fa5", "#5a8f4e", "#d18b2f", "#7a5aa5"][i]}"/>'
        b += f'<rect x="{x + 40}" y="{840 - h // 3}" width="240" height="{h // 3}" fill="#cfe3ef"/>'
    b += '<rect y="900" width="100%" height="300" fill="#bdb5a8"/><rect y="1000" width="100%" height="12" fill="#ffffff" opacity="0.7"/>'
    b += '<rect x="1000" y="560" width="600" height="180" rx="40" fill="#2f9e6e"/><rect x="1040" y="600" width="520" height="70" rx="16" fill="#d7f0ff"/><rect x="1000" y="700" width="600" height="14" fill="#f2c94c"/>'
    b += '<rect x="1000" y="740" width="600" height="24" fill="#6b6b6b"/>'
    return svg(defs, b)


def view():
    defs = lin("sky", [(0, "#5b7fb8"), (0.6, "#f2a97f"), (1, "#f6d3a8")])
    b = '<rect width="100%" height="100%" fill="url(#sky)"/>'
    rnd = random.Random(11)
    x = 0
    while x < W:
        w = rnd.uniform(60, 160)
        h = rnd.uniform(160, 520)
        b += f'<rect x="{x:.0f}" y="{900 - h:.0f}" width="{w:.0f}" height="{h:.0f}" fill="#3e4a6b" opacity="{rnd.uniform(0.6, 0.9):.2f}"/>'
        x += w + rnd.uniform(4, 20)
    b += '<path d="M1180,900 L1260,300 L1340,900 Z" fill="#2e3854"/>'
    b += '<rect y="900" width="100%" height="300" fill="#5f8f5a"/>'
    for i in range(10):
        b += tree(80 + i * 160, 900, 60, "#4f7e4c")
    return svg(defs, b)


def plan():
    """A floor plan: walls, doors and a balcony, black on white (no text)."""
    b = '<rect width="100%" height="100%" fill="#ffffff"/>'
    wall = 'fill="none" stroke="#222222" stroke-width="14"'
    thin = 'fill="none" stroke="#222222" stroke-width="5"'
    b += f'<rect x="420" y="140" width="760" height="860" {wall}/>'
    b += f'<line x1="420" y1="520" x2="860" y2="520" {thin}/><line x1="860" y1="140" x2="860" y2="1000" {thin}/>'
    b += f'<line x1="860" y1="420" x2="1180" y2="420" {thin}/><line x1="860" y1="600" x2="1180" y2="600" {thin}/>'
    b += f'<rect x="420" y="1000" width="760" height="90" {thin}/>'
    b += '<path d="M860,470 A50,50 0 0 1 910,420" fill="none" stroke="#222222" stroke-width="4"/>'
    b += '<rect x="440" y="160" width="400" height="340" fill="#f1e9d8"/><rect x="440" y="540" width="400" height="440" fill="#f6f1e6"/>'
    b += '<rect x="880" y="620" width="280" height="360" fill="#f6f1e6"/><rect x="1080" y="640" width="70" height="300" fill="#dddddd"/>'
    b += '<rect x="880" y="160" width="280" height="240" fill="#e9f1f5"/><rect x="900" y="180" width="160" height="110" rx="20" fill="#ffffff" stroke="#222222" stroke-width="4"/>'
    b += '<rect x="880" y="440" width="280" height="140" fill="#eef2f0"/><ellipse cx="1110" cy="510" rx="30" ry="40" fill="#ffffff" stroke="#222222" stroke-width="4"/>'
    return svg("", b)


PICTURES = {"plan": plan, "photo-1": exterior, "photo-2": room, "photo-3": kitchen, "photo-4": park, "photo-5": station, "photo-6": view}


def main():
    vimmer = sys.argv[1] if len(sys.argv) > 1 else shutil.which("vimmer") or "/Volumes/XDisk/cargo-target/release/vimmer"
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        for name, draw in PICTURES.items():
            (tmp / f"{name}.svg").write_text(draw())
        subprocess.run([vimmer, "rasterize", "--size", f"{W}x{H}", "--out-dir", str(tmp), *[str(tmp / f"{n}.svg") for n in PICTURES]], check=True)
        for name in PICTURES:
            # The plan is a drawing: kept as PNG, sharp lines; the pictures are JPEG.
            out = OUT / (f"{name}.png" if name == "plan" else f"{name}.jpg")
            args = ["-compression_level", "9"] if name == "plan" else ["-q:v", "4"]
            subprocess.run(["ffmpeg", "-y", "-v", "error", "-i", str(tmp / f"{name}.png"), *args, str(out)], check=True)
            print(out, out.stat().st_size // 1000, "KB")


if __name__ == "__main__":
    main()
