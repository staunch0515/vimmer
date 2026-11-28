#!/usr/bin/env python3
"""Card clips with steps inside a shot, for measuring `vimmer breakdown` (the report's section on
steps). All content is made up and drawn with ffmpeg; the narration (D1, D2) is macOS `say`.

    python3 scripts/breakdown/make_card_clips.py OUT_DIR [NAME...]

Tuning set: D1 (a card whose rows are highlighted one by one, with gaps, the frame pulsing),
E1 (a list whose items appear one by one), F1 (a card with highlights, a real cut to a second
card of the same layout and title, more highlights).
Held-out set: D2 (landscape, the highlight is a tint plus an underline and moves straight from
row to row), E2 (landscape, items fade in), F2 (landscape, the second card keeps the first row).
D2 and F2 were looked at before the last rule change (the tint highlight), so a third set, D3,
E3 and F3, was made afterwards and run once, with nothing changed after: D3 (1080x1920 like a
phone video, four rows, the frame jumps straight between some rows and pauses between others),
E3 (portrait, four items fading in), F3 (a cut to a second card that differs from the first in
one row only).

Writes <out>/<name>.mp4 and <out>/<name>.truth.json in the format of make_test_clips.py plus

    "texts": [{"text", "kind", "scene", "from_ms"}],
    "steps": [{"scene", "start_frame", "end_frame", "region": [x, y, w, h], "kind", "says"}]

A step's region is the box of its row (fractions of the frame); `says` is the sentence narrated
during it ("" without narration).
"""
import json
import os
import subprocess
import sys
import tempfile

FPS = 30
BOLD = "/System/Library/Fonts/Supplemental/Arial Bold.ttf"
REG = "/System/Library/Fonts/Supplemental/Arial.ttf"
CJK = "/System/Library/Fonts/STHeiti Medium.ttc"


def esc(t):
    return t.replace("\\", "\\\\").replace(":", "\\:").replace("'", "’").replace(",", "\\,")


def dt(t, x, y, size, color="0x1f2937", font=BOLD, enable=None, alpha=None):
    s = f"drawtext=fontfile='{font}':text='{esc(t)}':fontsize={size}:fontcolor={color}:x={x}:y={y}"
    if alpha:
        s += f":alpha='{alpha}'"
    if enable:
        s += f":enable='{enable}'"
    return s


def fit(text, size, width):
    """Font size at most `size` at which `text` fits in `width` px (Arial Bold is about 0.58 em
    per Latin character, a CJK character 1 em)."""
    ems = sum(1.0 if ord(c) > 0x2e80 else 0.58 for c in text)
    return int(min(size, width / max(1.0, ems)))


def box(x, y, w, h, color, t="fill", enable=None):
    s = f"drawbox=x={x}:y={y}:w={w}:h={h}:color={color}:t={t}"
    if enable:
        s += f":enable='{enable}'"
    return s


def card(W, H, spec, t0=0.0):
    """Filters drawing one card. spec: title, subtitle, badge, rows [(text, translation, tag)],
    chips, highlights [(row, from_s, to_s)], style, appear [(row, at_s)] (rows not listed are
    always shown), colors. Times are relative to the card. Returns (filters, row boxes px,
    texts [(text, kind, from_s)])."""
    f, texts = [], []
    land = W > H
    m = int(W * 0.06)
    cw = W - 2 * m
    # Title bar.
    th = int(H * (0.11 if land else 0.075))
    f.append(box(m, int(H * 0.04), cw, th, spec.get("bar", "0x2b2d7c")))
    bw = int(cw * 0.26) if spec.get("badge") else 0
    ts = fit(spec["title"], int(th * 0.42), cw - bw - 72)
    f.append(dt(spec["title"], m + 24, int(H * 0.04) + int(th * 0.12), ts, "white"))
    texts.append((spec["title"], "title", 0))
    if spec.get("subtitle"):
        f.append(dt(spec["subtitle"], m + 24, int(H * 0.04) + int(th * 0.62), int(th * 0.22), "0xc7d2fe", REG))
        texts.append((spec["subtitle"], "label", 0))
    if spec.get("badge"):
        f.append(box(m + cw - bw - 16, int(H * 0.04) + int(th * 0.2), bw, int(th * 0.6), "white"))
        f.append(dt(spec["badge"], m + cw - bw - 4, int(H * 0.04) + int(th * 0.33), fit(spec["badge"], int(th * 0.26), bw - 24), "0x2b2d7c"))
        texts.append((spec["badge"], "label", 0))
    # Rows.
    rows = spec["rows"]
    top = int(H * 0.04) + th + int(H * 0.025)
    bottom = int(H * (0.78 if spec.get("chips") else 0.95))
    gap = int(H * 0.015)
    rh = (bottom - top - gap * (len(rows) - 1)) // len(rows)
    appear = dict(spec.get("appear", []))
    boxes = []
    for i, (text, trans, tag) in enumerate(rows):
        y = top + i * (rh + gap)
        boxes.append((m, y, cw, rh))
        en = None
        alpha = None
        if i in appear:
            a = t0 + appear[i]
            if spec.get("fade_in"):
                alpha = f"if(lt(t,{a}),0,min(1,(t-{a})/0.4))"
                en = f"gte(t,{a})"
            else:
                en = f"gte(t,{a})"
        f.append(box(m, y, cw, rh, "white", enable=en))
        cs = int(rh * 0.42)
        f.append(box(m + 18, y + (rh - cs) // 2 - (8 if tag else 0), cs, cs, spec["accents"][i % len(spec["accents"])], enable=en))
        f.append(dt(str(i + 1), m + 18 + cs // 3, y + (rh - cs) // 2 - (8 if tag else 0) + cs // 6, int(cs * 0.7), "white", enable=en, alpha=alpha))
        tx = m + 18 + cs + 24
        size = fit(text, int(rh * (0.2 if trans else 0.28)), m + cw - tx - 20)
        f.append(dt(text, tx, y + int(rh * 0.18), size, enable=en, alpha=alpha))
        texts.append((text, "body", appear.get(i, 0)))
        if trans:
            f.append(dt(trans, tx, y + int(rh * 0.18) + int(size * 1.5), int(size * 0.85), "0x4b5563", CJK, enable=en, alpha=alpha))
            texts.append((trans, "body", appear.get(i, 0)))
        if tag:
            f.append(dt(tag, m + 12, y + rh - int(rh * 0.22), int(rh * 0.13), spec["accents"][i % len(spec["accents"])], CJK, enable=en, alpha=alpha))
            texts.append((tag, "label", appear.get(i, 0)))
    # Chips.
    if spec.get("chips"):
        y = bottom + int(H * 0.02)
        f.append(dt(spec["chips_title"], m, y, int(H * 0.018), "0x2b2d7c", CJK))
        texts.append((spec["chips_title"], "label", 0))
        n = len(spec["chips"])
        chw = (cw - 10 * (n - 1)) // n
        for k, c in enumerate(spec["chips"]):
            x = m + k * (chw + 10)
            f.append(box(x, y + int(H * 0.03), chw, int(H * 0.05), "0xfef3c7"))
            f.append(dt(c, x + 8, y + int(H * 0.045), fit(c, int(H * 0.013), chw - 16), "0x92400e"))
            texts.append((c, "label", 0))
    # Highlights.
    style = spec.get("style", "frame")
    for row, a, b in spec.get("highlights", []):
        x, y, w, h = boxes[row]
        a, b = t0 + a, t0 + b
        on = f"between(t,{a},{b - 1 / FPS / 2})"
        color = spec["accents"][row % len(spec["accents"])]
        if style == "frame":
            # A frame round the row whose glow pulses (thick, thin, every 0.25 s).
            f.append(box(x - 8, y - 8, w + 16, h + 16, color, t=8, enable=on))
            f.append(box(x - 14, y - 14, w + 28, h + 28, f"{color}@0.35", t=6, enable=f"{on}*lt(mod(t,0.5),0.25)"))
        else:
            # A tint over the row and a bar under its text.
            f.append(box(x, y, w, h, f"{color}@0.22", enable=on))
            f.append(box(x + int(w * 0.18), y + h - 10, int(w * 0.7), 6, color, enable=on))
    return f, boxes, texts


def render(path, W, H, bg, secs, filters, audio=None):
    chain = ",".join(filters) if filters else "null"
    cmd = ["ffmpeg", "-y", "-loglevel", "error", "-f", "lavfi", "-i", f"color=c={bg}:s={W}x{H}:r={FPS}:d={secs}"]
    if audio:
        cmd += ["-i", audio]
    cmd += ["-filter_complex", f"[0:v]{chain},format=yuv420p[v]", "-map", "[v]"]
    if audio:
        cmd += ["-map", "1:a", "-c:a", "aac", "-shortest"]
    cmd += ["-frames:v", str(int(round(secs * FPS))), "-r", str(FPS), "-c:v", "libx264", "-crf", "20", "-preset", "veryfast", path]
    subprocess.run(cmd, check=True)


def narration(lines, total, tmp):
    """lines [(at_s, text)] -> a wav of `total` seconds with each line said at its time."""
    parts = []
    for k, (at, text) in enumerate(lines):
        p = os.path.join(tmp, f"say{k}.aiff")
        subprocess.run(["say", "-v", "Samantha", "-r", "185", "-o", p, text], check=True)
        parts.append((at, p))
    inputs = sum((["-i", p] for _, p in parts), [])
    delays = "".join(f"[{k}:a]aresample=22050,adelay={int(at * 1000)}:all=1[a{k}];" for k, (at, _) in enumerate(parts))
    mix = "".join(f"[a{k}]" for k in range(len(parts))) + f"amix=inputs={len(parts)}:normalize=0:duration=longest,apad=whole_dur={total},atrim=end={total}[out]"
    out = os.path.join(tmp, "voice.wav")
    subprocess.run(["ffmpeg", "-y", "-loglevel", "error", *inputs, "-filter_complex", delays + mix, "-map", "[out]", out], check=True)
    return out


def say_len(text):
    """Rough length of `say -r 185` saying text, s."""
    return 0.35 * len(text.split()) + 0.3


ACCENTS = ["0xf59e0b", "0x10b981", "0x3b82f6", "0x8b5cf6", "0xef4444"]

CLIPS = {
    "D1-highlight": dict(
        W=720, H=1280, bg="0xd9d6f2", narrate=True,
        cards=[dict(secs=21.0, title="Morning Routine Builder", subtitle="One habit at a time", badge="Step by step",
                    rows=[("I wake up.", "我起床。", "动作"),
                          ("I wake up at six.", "我六点起床。", "时间"),
                          ("I wake up at six and stretch.", "我六点起床并伸展。", "动作"),
                          ("I wake up at six and stretch for ten minutes.", "我六点起床伸展十分钟。", "时长"),
                          ("I wake up at six and stretch so I feel awake.", "我六点起床伸展让自己清醒。", "目的")],
                    chips_title="要点", chips=["wake up", "at six", "stretch", "ten minutes", "feel awake"],
                    accents=ACCENTS, style="frame",
                    highlights=[(0, 1.0, 2.6), (1, 3.4, 5.4), (2, 6.2, 8.8), (3, 9.6, 13.0), (4, 13.8, 18.0)])]),
    "D2-highlight": dict(
        W=1280, H=720, bg="0xf1f5f9", narrate=True,
        cards=[dict(secs=17.0, title="Ordering Coffee", subtitle="Polite requests", badge=None,
                    rows=[("A coffee, please.", "", ""),
                          ("A large coffee, please.", "", ""),
                          ("A large coffee with milk, please.", "", ""),
                          ("Could I have a large coffee with milk, please?", "", "")],
                    accents=["0x0ea5e9", "0x22c55e", "0xf97316", "0xa855f7"], style="tint", bar="0x0f172a",
                    highlights=[(0, 1.2, 4.0), (1, 4.0, 7.2), (2, 7.2, 10.8), (3, 10.8, 15.5)])]),
    "E1-appear": dict(
        W=720, H=1280, bg="0xfef9c3", narrate=False,
        cards=[dict(secs=12.0, title="Packing List", subtitle="Weekend trip", badge=None,
                    rows=[("Passport and tickets", "", ""), ("Phone charger", "", ""), ("Rain jacket", "", ""),
                          ("Walking shoes", "", ""), ("Snacks for the train", "", "")],
                    accents=ACCENTS, appear=[(0, 1.0), (1, 3.0), (2, 5.0), (3, 7.0), (4, 9.0)], bar="0x854d0e")]),
    "E2-appear": dict(
        W=1280, H=720, bg="0xecfeff", narrate=False,
        cards=[dict(secs=11.0, title="Three Reasons to Walk", subtitle=None, badge="Health",
                    rows=[("It clears your head", "", ""), ("It is free", "", ""), ("You see your neighbourhood", "", "")],
                    accents=["0x0891b2", "0x65a30d", "0xdb2777"], appear=[(0, 1.5), (1, 4.5), (2, 7.5)], fade_in=True,
                    bar="0x155e75")]),
    "F1-card-cut": dict(
        W=720, H=1280, bg="0xe0e7ff", narrate=False,
        cards=[dict(secs=7.0, title="Weekly Plan", subtitle="Week one", badge="Plan",
                    rows=[("Monday: swim", "", ""), ("Tuesday: read", "", ""), ("Wednesday: cook", "", ""), ("Thursday: rest", "", "")],
                    accents=ACCENTS, style="frame", highlights=[(0, 1.0, 3.0), (2, 3.8, 6.0)]),
               dict(secs=7.0, title="Weekly Plan", subtitle="Week two", badge="Plan",
                    rows=[("Monday: run", "", ""), ("Tuesday: paint", "", ""), ("Wednesday: bake", "", ""), ("Thursday: visit", "", "")],
                    accents=ACCENTS, style="frame", highlights=[(1, 1.2, 3.2), (3, 4.0, 6.2)])]),
    "F2-card-cut": dict(
        W=1280, H=720, bg="0xfff7ed", narrate=False,
        cards=[dict(secs=8.0, title="Kitchen Rules", subtitle=None, badge="Home",
                    rows=[("Wash your hands", "", ""), ("Clean as you go", "", ""), ("Put knives away", "", "")],
                    accents=["0xea580c", "0x16a34a", "0x2563eb"], style="tint", bar="0x7c2d12",
                    highlights=[(0, 1.0, 2.8), (1, 3.2, 5.0), (2, 5.4, 7.2)]),
               dict(secs=6.0, title="Kitchen Rules", subtitle=None, badge="Home",
                    rows=[("Wash your hands", "", ""), ("Taste before salting", "", ""), ("Keep the floor dry", "", "")],
                    accents=["0xea580c", "0x16a34a", "0x2563eb"], style="tint", bar="0x7c2d12",
                    highlights=[(1, 1.0, 2.8), (2, 3.2, 5.0)])]),
    # Third set (run once).
    "D3-highlight": dict(
        W=1080, H=1920, bg="0xe7e5e4", narrate=True,
        cards=[dict(secs=16.0, title="Asking for Directions", subtitle="Travel English", badge="Level 1",
                    rows=[("Excuse me.", "打扰一下。", "开场"),
                          ("Excuse me, where is the station?", "打扰一下，车站在哪里？", "地点"),
                          ("Is it far from here?", "离这里远吗？", "距离"),
                          ("Thank you so much for your help.", "非常感谢你的帮助。", "感谢")],
                    chips_title="Key phrases", chips=["excuse me", "where is", "far", "thank you"],
                    accents=["0xdc2626", "0x0284c7", "0x16a34a", "0x9333ea"], style="frame", bar="0x1c1917",
                    highlights=[(0, 1.0, 2.6), (1, 2.6, 5.6), (2, 6.6, 9.0), (3, 10.2, 13.6)])]),
    "E3-appear": dict(
        W=720, H=1280, bg="0xf0fdf4", narrate=False,
        cards=[dict(secs=9.5, title="Before You Paint", subtitle="Four checks", badge=None,
                    rows=[("Sand the wall smooth", "", ""), ("Cover the floor", "", ""), ("Tape the edges", "", ""),
                          ("Stir the paint well", "", "")],
                    accents=["0x15803d", "0x0369a1", "0xb45309", "0xbe123c"], appear=[(0, 0.8), (1, 2.6), (2, 4.4), (3, 6.2)],
                    fade_in=True, bar="0x14532d")]),
    "F3-card-cut": dict(
        W=720, H=1280, bg="0xfdf2f8", narrate=False,
        cards=[dict(secs=6.0, title="Daily Water", subtitle="Glasses per day", badge="Health",
                    rows=[("Morning: two glasses", "", ""), ("Lunch: one glass", "", ""), ("Evening: one glass", "", "")],
                    accents=["0xdb2777", "0x7c3aed", "0x0891b2"], style="tint", bar="0x831843",
                    highlights=[(0, 1.0, 2.5), (1, 3.0, 4.6)]),
               dict(secs=6.0, title="Daily Water", subtitle="Glasses per day", badge="Health",
                    rows=[("Morning: two glasses", "", ""), ("Lunch: one glass", "", ""), ("Evening: two glasses", "", "")],
                    accents=["0xdb2777", "0x7c3aed", "0x0891b2"], style="tint", bar="0x831843",
                    highlights=[(2, 1.2, 3.4)])]),
}


def build(out, name, clip):
    W, H = clip["W"], clip["H"]
    tmp = tempfile.mkdtemp(prefix=f"{name}-", dir=out)
    files, steps, texts, lines, boundaries, others = [], [], [], [], [], []
    t = 0.0
    for k, c in enumerate(clip["cards"]):
        filters, boxes, tx = card(W, H, c)
        p = os.path.join(tmp, f"card{k}.mp4")
        render(p, W, H, clip["bg"], c["secs"], filters)
        files.append(p)
        # The row numbers in their squares: not scored (counted neither found nor wrong).
        others += [dict(text=str(i + 1)) for i in range(len(c["rows"]))]
        for text, kind, at in tx:
            texts.append(dict(text=text, kind=kind, scene=k, from_ms=round((t + at) * 1000)))
        events = [(r, a, b) for r, a, b in c.get("highlights", [])] + [(r, a, None) for r, a in c.get("appear", [])]
        events.sort(key=lambda e: e[1])
        for j, (row, a, b) in enumerate(events):
            if b is None:  # an item appearing: the step runs to the next one, or the card's end
                b = events[j + 1][1] if j + 1 < len(events) else c["secs"]
            x, y, w, h = boxes[row]
            says = c["rows"][row][0] if clip["narrate"] else ""
            if says:
                lines.append((t + a + 0.15, says))
            steps.append(dict(scene=k, start_frame=round((t + a) * FPS), end_frame=round((t + b) * FPS),
                              region=[round(x / W, 3), round(y / H, 3), round(w / W, 3), round(h / H, 3)],
                              kind="appear" if "appear" in c else "highlight", says=says))
        if k:
            boundaries.append(dict(start_frame=round(t * FPS), end_frame=round(t * FPS), kind="cut"))
        t += c["secs"]
    joined = os.path.join(tmp, "joined.mp4")
    inputs = sum((["-i", f] for f in files), [])
    chain = "".join(f"[{i}:v]" for i in range(len(files))) + f"concat=n={len(files)}:v=1:a=0[v]"
    subprocess.run(["ffmpeg", "-y", "-loglevel", "error", *inputs, "-filter_complex", chain, "-map", "[v]", "-r", str(FPS),
                    "-c:v", "libx264", "-crf", "20", "-preset", "veryfast", "-pix_fmt", "yuv420p", joined], check=True)
    path = os.path.join(out, f"{name}.mp4")
    if lines:
        voice = narration(lines, t, tmp)
        subprocess.run(["ffmpeg", "-y", "-loglevel", "error", "-i", joined, "-i", voice, "-map", "0:v", "-map", "1:a", "-c:v", "copy",
                        "-c:a", "aac", "-shortest", path], check=True)
    else:
        os.replace(joined, path)
    truth = {"fps": FPS, "frames": round(t * FPS), "boundaries": boundaries, "segments": [f"card{k}" for k in range(len(files))],
             "texts": texts, "other_texts": others, "steps": steps}
    with open(os.path.join(out, f"{name}.truth.json"), "w") as f:
        json.dump(truth, f, indent=1, ensure_ascii=False)
    for p in os.listdir(tmp):
        os.remove(os.path.join(tmp, p))
    os.rmdir(tmp)
    print(name, f"{t:.1f} s", len(boundaries), "cuts", len(steps), "steps")


if __name__ == "__main__":
    out = sys.argv[1]
    os.makedirs(out, exist_ok=True)
    only = sys.argv[2:]
    for name, clip in CLIPS.items():
        if not only or name in only:
            build(out, name, clip)
