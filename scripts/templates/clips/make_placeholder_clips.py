#!/usr/bin/env python3
"""Makes the placeholder clips of the video templates that have video slots, and of the two clip
scenes of the scene library. Nothing here is third-party footage:

- **Talking head** (`templates/talking-head/assets/clips/talk-*.mp4`, 9:16): a drawn presenter
  (an SVG rasterized with `vimmer rasterize`) in a drawn room, with a slow camera drift, a speech
  meter under the head and a "placeholder" label, and speech from macOS `say` (Samantha), so the
  sample has sound to hear and to recognize into subtitles.
- **Footage** (`templates/footage-montage/assets/clips/clip-*.mp4`, 16:9, silent): slow camera
  moves (push in, pan, pull out) over the repository's own drawings (the photo-story placeholders
  and the product-intro hero), each with a small "placeholder" label.

The scene library's `full-clip` and `clip-text` copy two of the footage clips
(`write_scene_templates.py`). Run from the repository root, then the two generators:

    python3 scripts/templates/clips/make_placeholder_clips.py [path/to/vimmer]

Needs ffmpeg (with drawtext), `say` and the vimmer binary (for `rasterize`).
"""
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]
VIMMER = sys.argv[1] if len(sys.argv) > 1 else str(REPO / "rust-core" / "target" / "release" / "vimmer")
FONT = "/System/Library/Fonts/Helvetica.ttc"
TALK = REPO / "templates" / "talking-head" / "assets" / "clips"
FOOT = REPO / "templates" / "footage-montage" / "assets" / "clips"

# What the sample presenter says: the intro and one take per point (the template's examples).
LINES = {
    "talk-intro": "Hi, I'm Sam. In the next minute, three ways to sound more confident on camera.",
    "talk-1": "One: look into the lens, not at yourself on the screen.",
    "talk-2": "Two: slow down. A little slower sounds calmer, and it is easier to follow.",
    "talk-3": "Three: pause before your main point. The silence makes people listen.",
}
LABEL = {"talk-intro": "intro", "talk-1": "point 1", "talk-2": "point 2", "talk-3": "point 3"}


def run(*args):
    subprocess.run(list(args), check=True)


def presenter_svg(w, h):
    """A presenter from the chest up in a soft room: wall, window light, a shelf, a plant."""
    cx = w / 2
    head_r = w * 0.13
    head_y = h * 0.42
    return f"""<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">
  <defs>
    <linearGradient id="wall" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="#3b4a5c"/><stop offset="1" stop-color="#1d2531"/>
    </linearGradient>
    <radialGradient id="light" cx="0.78" cy="0.22" r="0.6">
      <stop offset="0" stop-color="#ffe2b8" stop-opacity="0.55"/><stop offset="1" stop-color="#ffe2b8" stop-opacity="0"/>
    </radialGradient>
    <linearGradient id="shirt" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#e86a4a"/><stop offset="1" stop-color="#b8432b"/>
    </linearGradient>
    <radialGradient id="skin" cx="0.4" cy="0.35" r="0.75">
      <stop offset="0" stop-color="#f2c9a5"/><stop offset="1" stop-color="#c98f69"/>
    </radialGradient>
  </defs>
  <rect width="{w}" height="{h}" fill="url(#wall)"/>
  <rect x="{w * 0.62}" y="{h * 0.08}" width="{w * 0.3}" height="{h * 0.3}" rx="{w * 0.01}" fill="#9fc3df" opacity="0.35"/>
  <line x1="{w * 0.77}" y1="{h * 0.08}" x2="{w * 0.77}" y2="{h * 0.38}" stroke="#2a3644" stroke-width="{w * 0.012}"/>
  <rect width="{w}" height="{h}" fill="url(#light)"/>
  <rect x="{w * 0.04}" y="{h * 0.3}" width="{w * 0.26}" height="{h * 0.012}" fill="#6b5442"/>
  <rect x="{w * 0.07}" y="{h * 0.25}" width="{w * 0.05}" height="{h * 0.05}" fill="#d9a441"/>
  <rect x="{w * 0.13}" y="{h * 0.235}" width="{w * 0.035}" height="{h * 0.065}" fill="#5f8f7a"/>
  <ellipse cx="{w * 0.12}" cy="{h * 0.66}" rx="{w * 0.08}" ry="{h * 0.1}" fill="#2f5a47"/>
  <ellipse cx="{w * 0.17}" cy="{h * 0.6}" rx="{w * 0.06}" ry="{h * 0.09}" fill="#3d7059"/>
  <rect x="{w * 0.08}" y="{h * 0.72}" width="{w * 0.1}" height="{h * 0.1}" rx="{w * 0.01}" fill="#a86b4c"/>
  <path d="M{cx - w * 0.36},{h} C{cx - w * 0.34},{h * 0.66} {cx - w * 0.16},{h * 0.6} {cx},{h * 0.6} C{cx + w * 0.16},{h * 0.6} {cx + w * 0.34},{h * 0.66} {cx + w * 0.36},{h} Z" fill="url(#shirt)"/>
  <rect x="{cx - w * 0.05}" y="{head_y + head_r * 0.7}" width="{w * 0.1}" height="{h * 0.09}" fill="#d9a47f"/>
  <path d="M{cx - w * 0.07},{h * 0.6} L{cx},{h * 0.67} L{cx + w * 0.07},{h * 0.6} Z" fill="#f3efe9"/>
  <ellipse cx="{cx}" cy="{head_y}" rx="{head_r}" ry="{head_r * 1.18}" fill="url(#skin)"/>
  <path d="M{cx - head_r * 1.05},{head_y - head_r * 0.15} C{cx - head_r * 1.1},{head_y - head_r * 1.45} {cx + head_r * 1.1},{head_y - head_r * 1.45} {cx + head_r * 1.05},{head_y - head_r * 0.15} C{cx + head_r * 0.7},{head_y - head_r * 0.75} {cx - head_r * 0.7},{head_y - head_r * 0.75} {cx - head_r * 1.05},{head_y - head_r * 0.15} Z" fill="#2b211c"/>
  <circle cx="{cx - head_r * 0.38}" cy="{head_y + head_r * 0.05}" r="{head_r * 0.08}" fill="#2b211c"/>
  <circle cx="{cx + head_r * 0.38}" cy="{head_y + head_r * 0.05}" r="{head_r * 0.08}" fill="#2b211c"/>
</svg>"""


def talking_clips(tmp):
    TALK.mkdir(parents=True, exist_ok=True)
    w, h = 720, 1280
    svg = tmp / "presenter.svg"
    svg.write_text(presenter_svg(w + 80, h + 140))
    run(VIMMER, "rasterize", str(svg), "--out-dir", str(tmp), "--size", f"{w + 80}x{h + 140}",
        "--remotion-dir", str(REPO / "remotion-renderer"))
    png = tmp / "presenter.png"
    for name, line in LINES.items():
        aiff = tmp / f"{name}.aiff"
        run("say", "-v", "Samantha", "-r", "175", "-o", str(aiff), line)
        out = TALK / f"{name}.mp4"
        label = f"PLACEHOLDER · {LABEL[name]} · replace with your recording"
        # The picture drifts a little (a held phone); a speech meter sits where the mouth is.
        graph = (
            f"[0:v]scale={w + 80}:{h + 140},crop={w}:{h}:x='40+28*sin(t*0.6)':y='70+22*sin(t*0.45)',format=yuv420p[bg];"
            f"[1:a]apad=pad_dur=0.6,asplit[a1][a2];[a1]showwaves=s=96x40:mode=cline:colors=0x5a2a1f:rate=30,format=rgba,colorkey=0x000000:0.1:0.0[wave];"
            f"[bg][wave]overlay=x=(W-w)/2:y={int(h * 0.42 + 0.13 * w * 0.55) - 24}[v1];"
            f"[v1]drawtext=fontfile={FONT}:text='{label}':fontcolor=white@0.9:fontsize=22:box=1:boxcolor=black@0.45:boxborderw=10:x=(w-text_w)/2:y=42[v]"
        )
        run("ffmpeg", "-y", "-v", "error", "-loop", "1", "-framerate", "30", "-i", str(png), "-i", str(aiff),
            "-filter_complex", graph, "-map", "[v]", "-map", "[a2]", "-shortest",
            "-c:v", "libx264", "-preset", "slow", "-crf", "30", "-pix_fmt", "yuv420p", "-r", "30",
            "-c:a", "aac", "-b:a", "64k", "-ac", "1", "-movflags", "+faststart", str(out))
        print(f"{out.relative_to(REPO)}: {out.stat().st_size // 1024} KB")


# Footage: (picture, move) per clip. A move is crop expressions over the picture scaled to 1.25x.
PICTURES = REPO / "templates" / "photo-story" / "assets"
FOOTAGE = [
    ("photo-1.jpg", "push"), ("photo-2.jpg", "pan_right"), ("photo-4.jpg", "pan_left"),
    ("photo-5.jpg", "pull"), ("photo-3.jpg", "rise"),
    # A closer shot: the right half of the large lake drawing (scene-library/draw_large_placeholders.py).
    (REPO / "scripts" / "templates" / "scene-library" / "photo-4-large.jpg", "pan_left_close"),
]


def footage_clips():
    FOOT.mkdir(parents=True, exist_ok=True)
    w, h, secs = 960, 540, 3.4
    big_w, big_h = int(w * 1.25), int(h * 1.25)
    dx, dy = big_w - w, big_h - h
    moves = {
        # zoompan would step in whole pixels and shimmer; a crop of a fixed larger frame moves smoothly.
        "pan_right": (f"x='{dx}*t/{secs}'", f"y='{dy / 2}'", None),
        "pan_left": (f"x='{dx}*(1-t/{secs})'", f"y='{dy / 2}'", None),
        "rise": (f"x='{dx / 2}'", f"y='{dy}*(1-t/{secs})'", None),
        "pan_left_close": (f"x='iw-{w}-{dx}*t/{secs}'", f"y='(ih-{h})*0.8'", None),
        "push": (None, None, ("1.0", "1.18")),
        "pull": (None, None, ("1.18", "1.0")),
    }
    for k, (pic, move) in enumerate(FOOTAGE, 1):
        src = pic if isinstance(pic, Path) else PICTURES / pic
        out = FOOT / f"clip-{k}.mp4"
        x, y, zoom = moves[move]
        if zoom:
            z0, z1 = zoom
            z = f"({z0}+({z1}-{z0})*t/{secs})"
            # Scale up per frame, then crop the middle: a smooth push or pull.
            move_f = (f"scale=w='trunc({w}*{z}/2)*2':h='trunc({h}*{z}/2)*2':eval=frame,"
                      f"crop={w}:{h}:x='(iw-{w})/2':y='(ih-{h})/2'")
            base = f"scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h},"
        else:
            move_f = f"crop={w}:{h}:{x}:{y}"
            base = f"scale={big_w}:{big_h}:force_original_aspect_ratio=increase,crop={big_w}:{big_h},"
            if move.endswith("_close"):
                # Twice as close: the picture at 2.5x the frame, the move over its right part.
                base = f"scale={w * 5 // 2}:-2,"
        label = f"PLACEHOLDER CLIP {k}"
        vf = (base + move_f + f",drawtext=fontfile={FONT}:text='{label}':fontcolor=white@0.85:fontsize=16:"
              f"box=1:boxcolor=black@0.4:boxborderw=7:x=w-text_w-64:y=44,format=yuv420p")
        # (inset, so a template's slow push in does not crop it)
        run("ffmpeg", "-y", "-v", "error", "-loop", "1", "-framerate", "30", "-t", str(secs), "-i", str(src),
            "-vf", vf, "-an", "-c:v", "libx264", "-preset", "slow", "-crf", "28", "-pix_fmt", "yuv420p", "-r", "30",
            "-movflags", "+faststart", str(out))
        print(f"{out.relative_to(REPO)}: {out.stat().st_size // 1024} KB")


if __name__ == "__main__":
    if not shutil.which("ffmpeg") or not shutil.which("say"):
        sys.exit("needs ffmpeg and say")
    with tempfile.TemporaryDirectory() as d:
        talking_clips(Path(d))
    footage_clips()
