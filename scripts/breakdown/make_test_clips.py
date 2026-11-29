#!/usr/bin/env python3
"""Clips with a known structure for measuring `vimmer breakdown` (docs/导入成片-第1步-本地分析-报告.md).

Every picture comes from ffmpeg's own test sources (lavfi) or the photo-story template's drawings,
so nothing is third-party footage. Writes <out>/<name>.mp4 and <out>/<name>.truth.json:

    {"fps": 30, "frames": N, "boundaries": [{"start_frame": s, "end_frame": e, "kind": "cut"|"dissolve"|...}],
     "notes": [...]}

A boundary's start_frame is the first frame that shows the new shot (a cut) or the first frame of
the transition; end_frame is the first frame after it (start_frame for a cut).

Usage: python3 scripts/breakdown/make_test_clips.py OUT_DIR [NAME... | music] [--vimmer=PATH]
(the two music clips need `vimmer beats`; the music is a track of the repository's library)
"""
import json
import os
import subprocess
import sys

FPS = 30
W, H = 1280, 720
ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
PHOTOS = os.path.join(ROOT, "templates", "photo-story", "assets")
FONT = "/System/Library/Fonts/Supplemental/Arial Bold.ttf"


def photo(n):
    return os.path.join(PHOTOS, f"photo-{n}.jpg")


# A segment: (name, seconds, input args, filter turning [0:v] into the picture)
def seg_lavfi(src, secs, extra=""):
    return (["-f", "lavfi", "-i", f"{src}=s={W}x{H}:r={FPS}:d={secs}"], f"[0:v]{extra}format=yuv420p")


def seg_photo(n, secs, zoom_from=1.0, zoom_to=1.08, pan=0.0, extra=""):
    frames = int(round(secs * FPS))
    z = f"{zoom_from}+({zoom_to}-{zoom_from})*on/{frames}"
    x = f"(iw-iw/zoom)/2+{pan}*on"
    return (["-loop", "1", "-framerate", str(FPS), "-t", str(secs), "-i", photo(n)],
            f"[0:v]scale=2560:-2,zoompan=z='{z}':x='{x}':y='(ih-ih/zoom)/2':d=1:s={W}x{H}:fps={FPS}{extra},format=yuv420p")


def seg_color(color, secs, extra=""):
    return (["-f", "lavfi", "-i", f"color=c={color}:s={W}x{H}:r={FPS}:d={secs}"], f"[0:v]{extra}format=yuv420p")


def text(t, x, y, size, start=None, end=None, color="white"):
    en = ""
    if start is not None:
        en = f":enable='between(t,{start},{end if end is not None else 999})'"
    t = t.replace(":", "\\:")
    return f"drawtext=fontfile='{FONT}':text='{t}':fontsize={size}:fontcolor={color}:x={x}:y={y}{en},"


def render_segment(path, secs, spec):
    inputs, filt = spec
    cmd = ["ffmpeg", "-y", "-loglevel", "error", *inputs, "-filter_complex", filt + "[v]", "-map", "[v]",
           "-frames:v", str(int(round(secs * FPS))), "-r", str(FPS), "-c:v", "libx264", "-crf", "18",
           "-preset", "veryfast", path]
    subprocess.run(cmd, check=True)


SEGMENTS = {
    # name: (seconds, spec)
    "testsrc": lambda s: seg_lavfi("testsrc2", s),
    "mandel": lambda s: (["-f", "lavfi", "-i", f"mandelbrot=s={W}x{H}:r={FPS}"], f"[0:v]trim=duration={s},format=yuv420p"),
    "life": lambda s: (["-f", "lavfi", "-i", f"life=s=320x180:r={FPS}:mold=10:ratio=0.3:death_color=#1e1b4b:life_color=#a5b4fc"],
                       f"[0:v]scale={W}:{H}:flags=neighbor,trim=duration={s},format=yuv420p"),
    "cells": lambda s: (["-f", "lavfi", "-i", f"cellauto=s=320x180:r={FPS}:rule=30:full=1:scroll=1"],
                        f"[0:v]scale={W}:{H}:flags=neighbor,lutyuv=u=170:v=110,trim=duration={s},format=yuv420p"),
    "grad": lambda s: (["-f", "lavfi", "-i", f"gradients=s={W}x{H}:r={FPS}:n=5:speed=0.02:seed=7:d={s}"], "[0:v]format=yuv420p"),
    "grad2": lambda s: (["-f", "lavfi", "-i", f"gradients=s={W}x{H}:r={FPS}:n=3:speed=0.01:seed=42:d={s}"], "[0:v]format=yuv420p"),
    "p1": lambda s: seg_photo(1, s),
    "p1close": lambda s: seg_photo(1, s, 1.18, 1.22),  # the same picture, a little closer: a cut between similar pictures
    "p2": lambda s: seg_photo(2, s),
    "p2fast": lambda s: seg_photo(2, s, 1.6, 1.6, pan=22),  # a fast pan: motion, not a cut
    "p3": lambda s: seg_photo(3, s, 1.05, 1.0),
    "p3text": lambda s: seg_photo(3, s, 1.0, 1.04, extra="," + text("Big title pops in", "(w-tw)/2", "h*0.4", 96, start=1.2)[:-1]),
    "p4": lambda s: seg_photo(4, s),
    "p4flash": lambda s: seg_photo(4, s, extra=",drawbox=x=0:y=0:w=iw:h=ih:color=white:t=fill:enable='between(t,1.0,1.06)'"),  # a 2-frame flash
    "p5": lambda s: seg_photo(5, s, 1.1, 1.0),
    "navy": lambda s: seg_color("0x1e1b4b", s, text("Chapter one", "(w-tw)/2", "h*0.42", 110)),
    "navy2": lambda s: seg_color("0x1e1b4b", s, text("Chapter two", "(w-tw)/2", "h*0.42", 110)),  # same background, other title
    "dark": lambda s: seg_color("0x111827", s, text("Captions change", "(w-tw)/2", "h*0.2", 80)
                                + text("first caption line", "(w-tw)/2", "h*0.85", 44, 0, 1.4)
                                + text("second caption line", "(w-tw)/2", "h*0.85", 44, 1.4, 2.8)
                                + text("third caption line", "(w-tw)/2", "h*0.85", 44, 2.8)),
}

# name: list of (segment, seconds) and the joins between them: ("cut",) or (xfade kind, seconds)
CLIPS = {
    # tuning set
    "A1-cuts": dict(segs=[("testsrc", 2.5), ("p1", 3), ("p1close", 2.5), ("p2fast", 2), ("p3text", 3.5), ("navy", 2),
                          ("navy2", 2), ("p4flash", 3), ("life", 2), ("dark", 4)],
                    joins=["cut"] * 9),
    "B1-dissolves": dict(segs=[("p1", 3), ("p2", 3), ("mandel", 3), ("p3", 3), ("grad", 3), ("p4", 3), ("navy", 3), ("p5", 3)],
                         joins=[("fade", 0.2), ("fade", 0.5), ("fade", 1.0), ("fade", 1.5), ("fadeblack", 0.8),
                                ("fadewhite", 0.6), ("fade", 0.3)]),
    "C1-wipes": dict(segs=[("p2", 3), ("p5", 3), ("testsrc", 3), ("p1", 3), ("navy", 3), ("p3", 3)],
                     joins=[("wipeleft", 0.5), ("slideleft", 0.6), ("circleopen", 0.8), "cut", ("slideup", 0.5)]),
    # report set
    "A2-cuts": dict(segs=[("p5", 2), ("grad", 2.5), ("grad2", 2.5), ("p3", 1.2), ("cells", 2), ("p4", 3), ("p2fast", 2.5),
                          ("navy2", 2.5), ("p1", 1.5), ("p1close", 2), ("mandel", 2), ("p3text", 3)],
                    joins=["cut"] * 11),
    "B2-dissolves": dict(segs=[("p3", 3), ("testsrc", 3), ("p5", 3), ("p1", 3), ("life", 3), ("p2", 3), ("dark", 4)],
                         joins=[("fade", 0.4), ("fade", 0.7), ("dissolve", 1.0), ("fadeblack", 1.2), ("fade", 2.0), ("fade", 0.25)]),
    "C2-wipes": dict(segs=[("p4", 3), ("p1", 3), ("navy", 3), ("p2", 3), ("grad", 3), ("p5", 3)],
                     joins=[("wiperight", 0.4), ("slideright", 0.5), ("wipeup", 0.6), ("smoothleft", 0.7), ("radial", 0.8)]),
}

KIND = {"fade": "dissolve", "dissolve": "dissolve", "fadeblack": "fade", "fadewhite": "fade"}


def build(out, name, clip):
    tmp = os.path.join(out, "segments")
    os.makedirs(tmp, exist_ok=True)
    files = []
    for i, (seg, secs) in enumerate(clip["segs"]):
        p = os.path.join(tmp, f"{name}-{i}-{seg}.mp4")
        render_segment(p, secs, SEGMENTS[seg](secs))
        files.append(p)
    inputs = sum((["-i", f] for f in files), [])
    chain = [f"[{i}:v]settb=AVTB,setpts=PTS-STARTPTS[s{i}]" for i in range(len(files))]
    label = "[s0]"
    t = clip["segs"][0][1]  # length of the output so far, s
    boundaries = []
    for i, join in enumerate(clip["joins"], start=1):
        nxt = f"[s{i}]"
        out_label = f"[j{i}]"
        if join == "cut":
            chain.append(f"{label}{nxt}concat=n=2:v=1:a=0,settb=AVTB{out_label}")
            f0 = int(round(t * FPS))
            boundaries.append({"start_frame": f0, "end_frame": f0, "kind": "cut"})
            t += clip["segs"][i][1]
        else:
            kind, d = join
            offset = t - d
            chain.append(f"{label}{nxt}xfade=transition={kind}:duration={d}:offset={offset:.4f}{out_label}")
            f0 = int(round(offset * FPS))
            boundaries.append({"start_frame": f0, "end_frame": f0 + int(round(d * FPS)), "kind": KIND.get(kind, "slide" if kind.startswith("slide") else "wipe"),
                               "xfade": kind})
            t = offset + clip["segs"][i][1]
        label = out_label
    path = os.path.join(out, f"{name}.mp4")
    subprocess.run(["ffmpeg", "-y", "-loglevel", "error", *inputs, "-filter_complex", ";".join(chain), "-map", label,
                    "-r", str(FPS), "-c:v", "libx264", "-crf", "20", "-preset", "veryfast", "-pix_fmt", "yuv420p", path],
                   check=True)
    truth = {"fps": FPS, "frames": int(round(t * FPS)), "boundaries": boundaries,
             "segments": [s for s, _ in clip["segs"]]}
    with open(os.path.join(out, f"{name}.truth.json"), "w") as f:
        json.dump(truth, f, indent=1)
    print(name, f"{t:.2f} s", len(boundaries), "boundaries")


MUSIC = os.path.join(ROOT, "remotion-renderer", "public", "assets", "music", "library", "playful-hop.m4a")


def build_music(out, vimmer):
    """M1-beat: cuts every 4 beats of a 128 BPM library track; M2-offbeat: the same cuts half a
    beat later. Beat times come from `vimmer beats` on the track itself."""
    beats = json.loads(subprocess.run([vimmer, "beats", MUSIC, "--json"], capture_output=True, text=True,
                                      check=True).stdout)["beats_ms"]
    period = (beats[-1] - beats[0]) / (len(beats) - 1)
    segs = ["p1", "testsrc", "p2", "navy", "p4", "grad"]
    for name, shift in (("M1-beat", 0.0), ("M2-offbeat", period / 2)):
        cuts = [beats[i] + shift for i in range(4, 4 * len(segs), 4)][: len(segs) - 1]
        frames = [round(c * FPS / 1000) for c in cuts]
        edges = [0] + frames + [frames[-1] + 3 * FPS]
        tmp = os.path.join(out, "segments")
        os.makedirs(tmp, exist_ok=True)
        files = []
        for i, seg in enumerate(segs):
            secs = (edges[i + 1] - edges[i]) / FPS
            p = os.path.join(tmp, f"{name}-{i}-{seg}.mp4")
            render_segment(p, secs, SEGMENTS[seg](secs))
            files.append(p)
        inputs = sum((["-i", f] for f in files), [])
        chain = "".join(f"[{i}:v]" for i in range(len(files))) + f"concat=n={len(files)}:v=1:a=0[v]"
        path = os.path.join(out, f"{name}.mp4")
        subprocess.run(["ffmpeg", "-y", "-loglevel", "error", *inputs, "-i", MUSIC, "-filter_complex", chain,
                        "-map", "[v]", "-map", f"{len(files)}:a", "-shortest", "-r", str(FPS), "-c:v", "libx264",
                        "-crf", "20", "-preset", "veryfast", "-pix_fmt", "yuv420p", "-c:a", "aac", path], check=True)
        truth = {"fps": FPS, "frames": edges[-1], "segments": segs, "on_beat": shift == 0,
                 "boundaries": [{"start_frame": f, "end_frame": f, "kind": "cut"} for f in frames]}
        with open(os.path.join(out, f"{name}.truth.json"), "w") as f:
            json.dump(truth, f, indent=1)
        print(name, len(frames), "cuts", "on the beat" if shift == 0 else "half a beat off")


if __name__ == "__main__":
    out = sys.argv[1]
    os.makedirs(out, exist_ok=True)
    only = [a for a in sys.argv[2:] if not a.startswith("--")]
    vimmer = next((a.split("=", 1)[1] for a in sys.argv[2:] if a.startswith("--vimmer=")), "vimmer")
    for name, clip in CLIPS.items():
        if not only or name in only:
            build(out, name, clip)
    if not only or "music" in only:
        build_music(out, vimmer)
