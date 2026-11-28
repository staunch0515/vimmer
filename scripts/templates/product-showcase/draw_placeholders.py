#!/usr/bin/env python3
"""Draws the six placeholder pictures of templates/product-showcase (a generic product: a device
in soft light, its detail, in a hand, on a stand, in a gift box, its colours), flat shapes and no
text, rasterized with `vimmer rasterize` and saved as 1600x1067 JPEGs. Run from the repository root:

    python3 scripts/templates/product-showcase/draw_placeholders.py [path/to/vimmer]

Standard library only; the pictures are made here, so they carry no third-party licence.
"""
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

W, H = 1600, 1067
OUT = Path("templates/product-showcase/assets")


def svg(body, bg=("#efe6da", "#d9c8b4")):
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}"><defs>'
            f'<linearGradient id="bg" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="{bg[0]}"/><stop offset="1" stop-color="{bg[1]}"/></linearGradient>'
            f'<linearGradient id="metal" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#f4efe9"/><stop offset="0.5" stop-color="#c9beb2"/><stop offset="1" stop-color="#8f857b"/></linearGradient>'
            f'</defs><rect width="100%" height="100%" fill="url(#bg)"/>{body}</svg>')


def device(x, y, s=1.0, color="url(#metal)"):
    return (f'<g transform="translate({x},{y}) scale({s})">'
            f'<rect x="0" y="0" width="420" height="130" rx="65" fill="{color}"/>'
            f'<circle cx="380" cy="65" r="52" fill="#5b524a"/><circle cx="380" cy="65" r="38" fill="#3a332e"/>'
            f'<rect x="150" y="110" width="70" height="300" rx="30" fill="{color}"/>'
            f'<rect x="40" y="45" width="90" height="16" rx="8" fill="#d97a5b" opacity="0.8"/></g>')


def p1():
    return svg('<circle cx="1150" cy="300" r="380" fill="#ffffff" opacity="0.35"/>' + device(600, 300, 1.3))


def p2():
    return svg(device(200, 200, 2.4) + '<circle cx="1300" cy="250" r="120" fill="#ffffff" opacity="0.4"/>', ("#e8ddd0", "#bfa98f"))


def p3():
    return svg(device(330, 280, 1.0) + device(900, 280, 1.0, "#7a5a45"), ("#f3ece4", "#e2d6c8"))


def p4():
    return svg('<path d="M0,1067 C300,800 500,700 800,760 C1100,820 1300,700 1600,600 L1600,1067 Z" fill="#c8b39b"/>' + device(520, 220, 1.4), ("#2e2a27", "#5a4e44"))


def p5():
    return svg('<rect x="420" y="560" width="760" height="40" rx="20" fill="#bfae9a"/>' + device(560, 160, 1.1) + '<rect x="700" y="600" width="200" height="220" rx="16" fill="#d8cbbb"/>', ("#f6f1ea", "#e6dccf"))


def p6():
    return svg('<rect x="330" y="420" width="560" height="380" rx="12" fill="#cbb79f"/><rect x="330" y="420" width="560" height="90" rx="12" fill="#bba58b"/>'
               '<rect x="590" y="420" width="40" height="380" fill="#e9dccb"/>' + device(950, 360, 0.9), ("#f4efe8", "#e5d9ca"))


PICTURES = {"photo-1": p1, "photo-2": p2, "photo-3": p3, "photo-4": p4, "photo-5": p5, "photo-6": p6}


def main():
    vimmer = sys.argv[1] if len(sys.argv) > 1 else shutil.which("vimmer") or "/Volumes/XDisk/cargo-target/release/vimmer"
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        for name, draw in PICTURES.items():
            (tmp / f"{name}.svg").write_text(draw())
        subprocess.run([vimmer, "rasterize", "--size", f"{W}x{H}", "--out-dir", str(tmp), *[str(tmp / f"{n}.svg") for n in PICTURES]], check=True, capture_output=True)
        for name in PICTURES:
            subprocess.run(["ffmpeg", "-y", "-v", "error", "-i", str(tmp / f"{name}.png"), "-q:v", "4", str(OUT / f"{name}.jpg")], check=True)
            print(OUT / f"{name}.jpg", (OUT / f"{name}.jpg").stat().st_size // 1000, "KB")


if __name__ == "__main__":
    main()
