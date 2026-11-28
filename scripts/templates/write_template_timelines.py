"""Writes templates/photo-story and templates/tips-list (template.json and timeline.json).

The two templates are generated so their layouts stay consistent (one place for each scene's
geometry); edit this file and run it again rather than editing the JSON by hand.

Both have a group (3 to 5 points, 3 to 5 pictures; README "Optional and repeated parts"): the
scenes and layers of items 4 and 5 carry `"$item"`, what depends on the count is a `"$by_count"`
choice or `{{count.<group>}}`. With every item used they write exactly what they wrote before.
"""
import json, sys
from pathlib import Path
# Run from the repository root: python3 scripts/templates/write_template_timelines.py
ROOT = Path(__file__).resolve().parents[2] / "templates"

def dump(path, obj):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(obj, indent=2, ensure_ascii=False) + "\n")

def scene(id_, ms, layers, narration=None, image=None, keyframes=None, transition=None, sfx=None):
    s = {"id": id_, "duration_ms": ms, "text": None, "highlights": [], "image": image, "motion": "static", "audio": None}
    if narration: s["narration"] = {"voice": None, "text": "{{%s}}" % narration}
    if transition: s["transition_in"] = transition
    if keyframes: s["keyframes"] = keyframes
    if sfx: s["sfx"] = sfx
    s["layers"] = layers
    return s

def kf(at, ease=None, **v):
    k = {"at_ms": at, **v}
    if ease: k["ease"] = ease
    return k

def text(id_, x, y, w, t, size, **o):
    return {"id": id_, "kind": "text", "x": x, "y": y, "width": w, "text": t, "font_size": size, **o}

def rect(id_, x, y, w, h, **o):
    return {"id": id_, "kind": "shape", "x": x, "y": y, "width": w, "height": h, **o}

def item(obj, group, k):
    """`obj` used only when `group` has at least `k` items."""
    return {"$item": f"{group}.{k}", **obj}

def by_count(group, choices):
    """A value chosen by the number of items of `group` ({count: value})."""
    return {"$by_count": group, **{str(n): v for n, v in sorted(choices.items())}}

def slot(id_, label, kind, example, hint, **o):
    s = {"id": id_, "label": label, "kind": kind}
    if "max" in o: s["max"] = o.pop("max")
    s["example"] = example
    s["hint"] = hint
    s.update(o)
    return s

# ------------------------------------------------------------------ photo story (16:9)
COUNTS = range(3, 6)  # both groups: 3 to 5 items

def photo_story():
    D = ROOT / "photo-story"
    BG = "#100e0c"
    PAPER = "#f6f1e7"
    ACC = "{{accent_color}}"

    def print_(id_, photo, x, y, rot, start, drift):
        # A print: a paper frame with the picture inset (more margin below, like an instant photo).
        frame = rect(id_ + "-frame", x, y, 0.27, 0.40, anchor="center", rotation=rot, fill=PAPER, corner_radius=0.004, start_ms=start,
                     enter={"kind": "slide_up", "duration_ms": 700, "ease": "back_out"},
                     keyframes=[kf(start, "ease_in_out", x=0, y=0, rotation=0), kf(5000, x=drift, y=-1, rotation=drift * 0.6)])
        pic = {"id": id_, "kind": "image", "src": "{{%s}}" % photo, "fit": "cover", "x": x, "y": y - 0.025, "width": 0.245, "height": 0.30,
               "anchor": "center", "rotation": rot, "start_ms": start,
               "enter": {"kind": "slide_up", "duration_ms": 700, "ease": "back_out"},
               "keyframes": [kf(start, "ease_in_out", x=0, y=0, rotation=0), kf(5000, x=drift, y=-1, rotation=drift * 0.6)]}
        return [frame, pic]

    cover = [rect("bg", 0, 0, 1, 1, fill=BG, z=-10),
             rect("table", 0.5, 0, 0.5, 1, fill="#1c1814", z=-9)]
    cover += print_("print-a", "photo_2", 0.62, 0.46, -7, 200, -1.2)
    cover += print_("print-b", "photo_5", 0.83, 0.52, 6, 500, 1.2)
    # The second print is the last picture used, whatever their number.
    cover[-1]["src"] = by_count("photo", {n: "{{photo_%d}}" % n for n in COUNTS})
    cover += print_("print-c", "photo_1", 0.72, 0.56, -1.5, 800, 0.6)
    cover += [
        text("kicker", 0.07, 0.30, 0.42, "{{subtitle}}", 0.032, weight=600, align="left", color=ACC, start_ms=300, enter={"kind": "fade", "duration_ms": 600}),
        text("title", 0.07, 0.37, 0.42, "{{title}}", 0.085, weight=800, align="left", line_height=1.08, reveal="words", start_ms=500),
        {"id": "rule", "kind": "shape", "shape": "line", "x": 0.07, "y": 0.68, "width": 0.12, "height": 0, "stroke": ACC, "stroke_width": 0.006,
         "start_ms": 1300, "enter": {"kind": "slide_right", "duration_ms": 600, "ease": "ease_out"}},
    ]
    scenes = [scene("cover", 5000, cover, "narration_intro")]

    # Full-bleed pictures, each with its own camera move; the third is a framed print for a change of pace.
    moves = [
        [kf(0, "ease_in_out", scale=1.02), kf(6000, scale=1.14)],                                   # slow push in
        [kf(0, "ease_in_out", scale=1.12, x=-3), kf(6000, scale=1.12, x=3)],                        # drift right
        None,                                                                                        # framed print
        [kf(0, "ease_in_out", scale=1.12, x=3, y=2), kf(6000, scale=1.12, x=-3, y=-2)],             # drift up-left
        [kf(0, "ease_in_out", scale=1.16, rotation=1), kf(6000, scale=1.03, rotation=0)],          # pull out
    ]
    transitions = [{"kind": "fade", "duration_ms": 900}, {"kind": "fade", "duration_ms": 800}, {"kind": "wipe_left", "duration_ms": 700},
                   {"kind": "fade", "duration_ms": 800}, {"kind": "fade", "duration_ms": 900}]
    for i in range(1, 6):
        n = f"{i:02d}"
        caption_box = {"color": "#0c0b0acc", "padding": 0.5, "radius": 0.25}
        index = [text("index", 0.06, 0.08, 0.1, f"{n} / 0{{{{count.photo}}}}", 0.03, weight=700, align="left", color="#ffffff", start_ms=200,
                      background={"color": "#0c0b0acc", "padding": 0.45, "radius": 0.5},
                      shadow={"color": "#000000aa", "blur": 12, "x": 0, "y": 2} if False else None,
                      enter={"kind": "fade", "duration_ms": 500})]
        index[0] = {k: v for k, v in index[0].items() if v is not None}
        index.append({"id": "index-rule", "kind": "shape", "shape": "line", "x": 0.06, "y": 0.145, "width": 0.05, "height": 0, "stroke": ACC,
                      "stroke_width": 0.005, "start_ms": 400, "enter": {"kind": "slide_right", "duration_ms": 500}})
        if moves[i - 1] is not None:
            layers = [
                text("caption", 0.06, 0.74, 0.62, "{{caption_%d}}" % i, 0.05, weight=600, align="left", line_height=1.2, background=caption_box,
                     start_ms=600, enter={"kind": "slide_up", "duration_ms": 700, "ease": "ease_out"}),
            ] + index
            scenes.append(scene(f"photo-{i}", 6000, layers, f"narration_{i}", image="{{photo_%d}}" % i, keyframes=moves[i - 1], transition=transitions[i - 1]))
            if i > 3:
                scenes[-1] = item(scenes[-1], "photo", i)
        else:
            layers = [
                rect("bg", 0, 0, 1, 1, fill=BG, z=-10),
                {"id": "backdrop", "kind": "image", "src": "{{photo_%d}}" % i, "fit": "cover", "x": 0, "y": 0, "width": 1, "height": 1, "z": -9, "opacity": 0.28,
                 "keyframes": [kf(0, "ease_in_out", scale=1.25, x=2), kf(6000, scale=1.32, x=-2)]},
                rect("frame", 0.37, 0.54, 0.52, 0.74, anchor="center", rotation=-2, fill=PAPER, corner_radius=0.004, z=-2,
                     enter={"kind": "pop", "duration_ms": 700, "ease": "back_out"},
                     keyframes=[kf(0, "ease_in_out", rotation=0, scale=1.0), kf(6000, rotation=1.2, scale=1.03)]),
                {"id": "photo", "kind": "image", "src": "{{photo_%d}}" % i, "fit": "cover", "x": 0.37, "y": 0.51, "width": 0.48, "height": 0.6,
                 "anchor": "center", "rotation": -2, "z": -1, "enter": {"kind": "pop", "duration_ms": 700, "ease": "back_out"},
                 "keyframes": [kf(0, "ease_in_out", rotation=0, scale=1.0), kf(6000, rotation=1.2, scale=1.03)]},
                text("caption", 0.68, 0.42, 0.255, "{{caption_%d}}" % i, 0.05, weight=600, align="left", line_height=1.2, start_ms=700,
                     reveal="words"),
                {"id": "caption-rule", "kind": "shape", "shape": "line", "x": 0.68, "y": 0.38, "width": 0.06, "height": 0, "stroke": ACC,
                 "stroke_width": 0.005, "start_ms": 500, "enter": {"kind": "slide_right", "duration_ms": 500}},
            ] + index
            scenes.append(scene(f"photo-{i}", 6000, layers, f"narration_{i}", transition=transitions[i - 1]))

    ending = [rect("bg", 0, 0, 1, 1, fill=BG, z=-10),
              rect("strip", 0, 0.53, 1, 0.26, fill="#1c1814", z=-9)]
    for i in range(1, 6):
        # The strip is centred for the number of pictures used.
        x = by_count("photo", {n: (0.5 + (i - 3) * 0.175 if n == 5 else round(0.5 + (i - (n + 1) / 2) * 0.175, 4)) for n in COUNTS})
        ending.append({"id": f"thumb-{i}", "kind": "image", "src": "{{photo_%d}}" % i, "fit": "cover", "x": x, "y": 0.66, "width": 0.16, "height": 0.16,
                       "anchor": "center", "corner_radius": 0.01, "start_ms": 900 + i * 180,
                       "enter": {"kind": "slide_up", "duration_ms": 600, "ease": "back_out"},
                       "keyframes": [kf(900 + i * 180, "ease_in_out", y=0), kf(6000, y=-1)]})
        if i > 3:
            ending[-1] = item(ending[-1], "photo", i)
    ending += [
        text("ending", 0.5, 0.36, 0.8, "{{ending}}", 0.075, anchor="center", weight=800, line_height=1.1, reveal="words", start_ms=300),
        text("credit", 0.5, 0.86, 0.8, "{{credit}}", 0.03, anchor="center", weight=500, color="#a8a29e", start_ms=2200, enter={"kind": "fade", "duration_ms": 800}),
    ]
    scenes.append(scene("ending", 6000, ending, "narration_end", transition={"kind": "fade", "duration_ms": 900}))

    timeline = {"fps": 30, "resolution": {"width": 1920, "height": 1080}, "subtitles": [],
                "music": {"pick": {"mood": "calm"}, "volume": 0.3, "fade_in_ms": 1200, "fade_out_ms": 2500}, "scenes": scenes}
    dump(D / "timeline.json", timeline)

    captions = ["Up before sunrise to watch the ridges turn pink", "A still lake, and not another soul in sight",
                "Dinner in the old town as the windows lit up", "The long way back, through the pines", "One last sunset by the water"]
    lines = ["We were up before sunrise, just to watch the ridges turn pink.",
             "By noon we found a lake so still it looked like glass.",
             "In the evening, the old town lit up one window at a time.",
             "We took the long way back, through the pines.",
             "And we ended where every trip should: watching the sun go down."]
    slots = [
        slot("title", "Title", "text", "A weekend up north", "What the story is, in a few words.", max=40),
        slot("subtitle", "Where and when", "text", "Three days, five places · May 2026", "A short line above the title: the place, the date, who.", max=50, required=False),
    ]
    for i in range(1, 6):
        slots.append(slot(f"photo_{i}", f"Picture {i}", "image", f"assets/photo-{i}.jpg", "A landscape picture works best; it is cropped to fill the frame." if i != 3 else "Shown as a framed print, so any shape works."))
    # (The slots stay in their old order; the group says which belong together.)
    for i in range(1, 6):
        slots.append(slot(f"caption_{i}", f"Caption {i}", "text", captions[i - 1], f"What picture {i} shows, as one short line.", max=70))
    slots.append(slot("ending", "Ending line", "text", "Some places stay with you.", "The last words on screen: a thought, not a summary.", max=50))
    slots.append(slot("credit", "Credit", "text", "Photos and words: Alex", "Who took the pictures or wrote the story.", max=50, required=False))
    slots.append(slot("accent_color", "Accent color", "color", "#f4a261", "Lines, the picture numbers and a soft glow."))
    slots.append(slot("narration_intro", "Voice: opening", "text", "This is the story of a weekend up north, in five pictures.", "Spoken over the title. One sentence; if it says how many pictures, say the number used.", max=160, spoken=True))
    for i in range(1, 6):
        slots.append(slot(f"narration_{i}", f"Voice: picture {i}", "text", lines[i - 1], f"Spoken over picture {i}. One or two short sentences.", max=160, spoken=True))
    slots.append(slot("narration_end", "Voice: ending", "text", "Some places stay with you long after you leave.", "Spoken over the ending.", max=140, spoken=True))
    meta = {"schema": "vimmer-template/1", "id": "photo-story", "name": "Photo story",
            "description": "A calm story in three to five pictures (40 seconds with five): a title over a stack of prints, each picture full screen with a slow camera move and its caption, the third shown as a framed print, and an ending with all of them. Narration over every picture, soft crossfades and calm music.",
            "orientation": "landscape", "duration_s": 40,
            "summary": "Three to five pictures with captions and narration, slow camera moves and crossfades.",
            "good_for": ["Trips and holidays", "Events", "How it was made"],
            "poster_ms": 3600,
            "guidance": "Write a short, warm story told in three to five pictures, one per picture the description mentions (five when it gives five or more), in the order it gives. You cannot see the pictures: each caption names the moment the description says that picture shows, in one short line (no \"in this picture\"). The narration for a picture adds to its caption instead of repeating it, in the first person when the description is personal. Keep the title plain and specific, and the ending line a quiet thought rather than a summary. Never invent places, dates or names the description does not give; leave optional fields empty when it does not say.",
            "slots": slots,
            "groups": [{"id": "photo", "label": "Pictures", "item": "picture", "min": 3,
                        "items": [[f"photo_{i}", f"caption_{i}", f"narration_{i}"] for i in range(1, 6)]}]}
    dump(D / "template.json", meta)

# ------------------------------------------------------------------ tips list (9:16)
def tips_list():
    D = ROOT / "tips-list"
    PAPER = "#f4efe6"
    INK = "#161412"
    SOFT = "#5b554e"
    ACC = "{{accent_color}}"
    W = 1080 / 1920  # one unit of width in frame heights: a square box is (w, w * 9/16)

    def background(seed, ms=6000):
        return [rect("bg", 0, 0, 1, 1, fill=PAPER, z=-10),
                {"id": "blob", "kind": "shape", "shape": "ellipse", "x": 0.68 if seed % 2 else 0.32, "y": 0.22, "width": 0.56, "height": 0.56 * W,
                 "anchor": "center", "z": -9, "fill": ACC, "opacity": 0.14,
                 "keyframes": [kf(0, "ease_in_out", scale=0.9, x=0, y=0), kf(ms // 2, "ease_in_out", scale=1.06, x=-2 if seed % 2 else 2, y=1), kf(ms, scale=0.98, x=0, y=0)]},
                rect("band", 0, 0.8, 1, 0.2, fill="#ebe4d6", z=-9)]

    intro = background(1, 4500) + [
        {"id": "count", "kind": "counter", "x": 0.08, "y": 0.2, "width": 0.5, "from": 0, "to": "{{count.point}}", "duration_ms": 900, "ease": "ease_out",
         "font_size": 0.22, "weight": 900, "align": "left", "color": ACC,
         "keyframes": [kf(900, "back_out", scale=1.0), kf(1200, "ease_in_out", scale=1.1), kf(1600, scale=1.0)]},
        text("kicker", 0.08, 0.46, 0.84, "{{kicker}}", 0.036, weight=700, align="left", color=SOFT, start_ms=500,
             enter={"kind": "slide_up", "duration_ms": 500, "ease": "ease_out"}),
        text("title", 0.08, 0.5, 0.84, "{{title}}", 0.07, weight=900, align="left", color=INK, line_height=1.08, reveal="words", start_ms=800),
        {"id": "underline", "kind": "shape", "shape": "line", "x": 0.08, "y": 0.435, "width": 0.3, "height": 0, "stroke": ACC, "stroke_width": 0.007,
         "start_ms": 1800, "enter": {"kind": "slide_right", "duration_ms": 600, "ease": "back_out"}},
    ]
    scenes = [scene("intro", 4500, intro, "narration_intro", sfx=[{"src": "assets/sfx/pop.wav", "at_ms": 900, "volume": 0.5}])]

    for i in range(1, 6):
        n = f"{i:02d}"
        layers = background(i)
        # Where we are: a segment per point at the top, the current one in the accent color.
        # The row spans 0.08..0.92 with 0.02 gaps, whatever the number of points.
        def seg_x(n, j):
            return 0.08 + (j - 1) * 0.172 if n == 5 else round(0.08 + (j - 1) * ((0.84 - (n - 1) * 0.02) / n + 0.02), 4)
        def seg_w(n):
            return 0.152 if n == 5 else round((0.84 - (n - 1) * 0.02) / n, 4)
        for j in range(1, 6):
            seg = rect(f"seg-{j}", by_count("point", {n: seg_x(n, j) for n in COUNTS}), 0.045,
                       by_count("point", {n: seg_w(n) for n in COUNTS}), 0.005, corner_radius=0.0025,
                       fill=ACC if j == i else (INK if j < i else "#d8d0c3"))
            if j == i:
                seg["keyframes"] = [kf(0, "back_out", scale=0.4), kf(500, scale=1.0)]
            layers.append(item(seg, "point", j) if j > 3 else seg)
        layers += [
            text("topic", 0.08, 0.065, 0.84, "{{title}}", 0.024, weight=600, align="left", color=SOFT),
            text("num", 0.08, 0.24, 0.6, n, 0.22, weight=900, align="left", color=ACC, start_ms=150,
                 enter={"kind": "pop", "duration_ms": 600, "ease": "elastic_out"},
                 keyframes=[kf(750, "ease_in_out", rotation=0), kf(3400, "ease_in_out", rotation=-3), kf(6000, rotation=0)]),
            text("headline", 0.08, 0.48, 0.84, "{{point_%d_title}}" % i, 0.064, weight=800, align="left", color=INK, line_height=1.1,
                 reveal="words", start_ms=500),
            {"id": "rule", "kind": "shape", "shape": "line", "x": 0.08, "y": 0.645, "width": 0.18, "height": 0, "stroke": ACC, "stroke_width": 0.006,
             "start_ms": 1100, "enter": {"kind": "slide_right", "duration_ms": 500, "ease": "ease_out"}},
            text("body", 0.08, 0.67, 0.84, "{{point_%d_body}}" % i, 0.038, weight=500, align="left", color=SOFT, line_height=1.4,
                 reveal="typewriter", typing_cps=40, start_ms=1300),
            # Time left on this point: a bar that crosses the bottom.
            rect("timer", 0, 0.992, 1, 0.008, fill=ACC, z=5, keyframes=[kf(0, "linear", x=-100), kf(6000, x=0)]),
        ]
        scenes.append(scene(f"point-{i}", 6000, layers, f"narration_{i}", transition={"kind": "slide_up", "duration_ms": 450},
                            sfx=[{"src": "assets/sfx/click.wav", "on": {"layer": "num", "event": "enter"}, "volume": 0.5}]))
        if i > 3:
            scenes[-1] = item(scenes[-1], "point", i)

    wrap = background(0, 5000) + [
        {"id": "ring", "kind": "progress_ring", "x": 0.5, "y": 0.3, "width": 0.36, "height": 0.36 * W, "anchor": "center", "value": 1.0,
         "duration_ms": 1100, "ease": "ease_in_out", "color": ACC, "show_label": False, "thickness": 0.07, "start_ms": 200,
         "keyframes": [kf(200, "ease_out", rotation=-90), kf(1300, rotation=0)]},
        {"id": "check", "kind": "icon", "src": "assets/icons/check-circle.svg", "color": INK, "x": 0.5, "y": 0.3, "width": 0.17, "height": 0.17 * W,
         "anchor": "center", "start_ms": 1000, "enter": {"kind": "pop", "duration_ms": 500, "ease": "elastic_out"}},
        text("wrap-title", 0.5, 0.5, 0.84, "{{wrap_title}}", 0.06, anchor="center", height=0.15, weight=900, color=INK, line_height=1.1, reveal="words", start_ms=600),
        text("wrap-body", 0.5, 0.62, 0.8, "{{wrap_body}}", 0.032, anchor="center", height=0.1, weight=500, color=SOFT, line_height=1.4, start_ms=1300,
             enter={"kind": "fade", "duration_ms": 600}),
        rect("chip", 0.5, 0.72, 0.6, 0.06, anchor="center", fill=ACC, corner_radius=0.03, start_ms=1800,
             enter={"kind": "pop", "duration_ms": 500, "ease": "back_out"},
             keyframes=[kf(2400, "ease_in_out", scale=1.0), kf(3100, "ease_in_out", scale=1.05), kf(3800, scale=1.0)]),
        text("cta", 0.5, 0.72, 0.56, "{{cta}}", 0.03, anchor="center", height=0.06, weight=800, color="#ffffff", start_ms=1900,
             enter={"kind": "pop", "duration_ms": 500},
             keyframes=[kf(2400, "ease_in_out", scale=1.0), kf(3100, "ease_in_out", scale=1.05), kf(3800, scale=1.0)]),
    ]
    scenes.append(scene("wrap", 5000, wrap, "narration_wrap", transition={"kind": "slide_up", "duration_ms": 450},
                        sfx=[{"src": "assets/sfx/ding.wav", "on": {"layer": "check", "event": "enter"}, "volume": 0.5}]))

    timeline = {"fps": 30, "resolution": {"width": 1080, "height": 1920}, "subtitles": [],
                "music": {"pick": {"mood": "playful"}, "volume": 0.3, "fade_in_ms": 300, "fade_out_ms": 1500}, "scenes": scenes}
    dump(D / "timeline.json", timeline)

    pts = [("Buy whole beans", "Ground coffee goes stale within days. Grind just before you brew."),
           ("Weigh, don't scoop", "Use about one gram of coffee for every sixteen grams of water."),
           ("Mind the water", "Just off the boil, around 94 °C, brings out the best flavor."),
           ("Let it bloom", "Pour a little water first, wait thirty seconds, then pour the rest."),
           ("Keep it clean", "Old oils turn bitter. Rinse your gear after every cup.")]
    lines = ["First, buy whole beans, and grind them just before you brew.",
             "Second, weigh your coffee: about one gram for every sixteen of water.",
             "Third, let the water cool for a moment, to around ninety-four degrees.",
             "Fourth, let it bloom: a splash of water, thirty seconds, then the rest.",
             "And fifth, keep your gear clean, because old oils taste bitter."]
    slots = [
        slot("kicker", "Line above the title", "text", "{{count.point}} things to know about", "Says how many things the list has, in the video's language.", max=32),
        slot("title", "Topic", "text", "Making better coffee at home", "What the points are about. Also shown small on every point.", max=40),
    ]
    for i, (h, b) in enumerate(pts, 1):
        slots.append(slot(f"point_{i}_title", f"Point {i}", "text", h, "The point as a short headline.", max=36))
        slots.append(slot(f"point_{i}_body", f"Point {i} detail", "text", b, "One sentence that explains or proves it.", max=100))
    slots += [
        slot("wrap_title", "Wrap-up", "text", "Your best cup starts now", "The closing headline.", max=36),
        slot("wrap_body", "Wrap-up detail", "text", "Try one change tomorrow and taste the difference.", "One line under the closing headline.", max=80, required=False),
        slot("cta", "Call to action", "text", "Save this for later", "What the viewer should do next, as a button label.", max=22),
        slot("accent_color", "Accent color", "color", "#d9381e", "The numbers, lines, the ring and the button. Pick one dark enough to read on cream, with white text on it."),
        slot("narration_intro", "Voice: opening", "text", "Five simple things that make better coffee at home.", "Spoken over the title. One sentence; if it says how many, say the number of points.", max=140, spoken=True),
    ]
    for i, l in enumerate(lines, 1):
        slots.append(slot(f"narration_{i}", f"Voice: point {i}", "text", l, f"Spoken over point {i}. One sentence.", max=150, spoken=True))
    slots.append(slot("narration_wrap", "Voice: closing", "text", "Try one tomorrow morning, and save this for later.", "Spoken over the wrap-up.", max=120, spoken=True))
    meta = {"schema": "vimmer-template/1", "id": "tips-list", "name": "Tips list",
            "description": "A vertical video of three to five tips (36 seconds with five): a title card that counts up to their number, then one point per screen with a big number, a headline and a typed-out sentence, and a wrap-up with a button. Progress segments at the top, a timer bar, bold type on cream; narration and playful music.",
            "orientation": "portrait", "duration_s": 36,
            "summary": "Three to five numbered tips, one per screen, for vertical feeds.",
            "good_for": ["Shorts and Reels", "How-tos", "Explainers"],
            "poster_ms": 9500,
            "guidance": "Write a list of three to five tips about the topic in the description (as many as it really supports; five when it gives five or more), in a sensible order (simplest or most important first). Each headline is a short imperative or claim; each detail is one concrete sentence that explains or proves it, with a number only when the description supports it. The line above the title says how many things there are, in the video's language, and so does the opening narration if it names a number. Narration lines count the points (first, second, ..., and the last one with \"and\") and say each tip in different words from the screen. No filler, no hashtags, no emoji.",
            "slots": slots,
            "groups": [{"id": "point", "label": "Points", "item": "point", "min": 3,
                        "items": [[f"point_{i}_title", f"point_{i}_body", f"narration_{i}"] for i in range(1, 6)]}]}
    dump(D / "template.json", meta)


def line(id_, x, y, w, h, color, width, **o):
    return {"id": id_, "kind": "shape", "shape": "line", "x": x, "y": y, "width": w, "height": h, "stroke": color, "stroke_width": width, **o}

def ellipse(id_, x, y, w, h, **o):
    return {"id": id_, "kind": "shape", "shape": "ellipse", "x": x, "y": y, "width": w, "height": h, "anchor": "center", **o}

def pulse(start, scale=1.05):
    return [kf(start, "ease_in_out", scale=1.0), kf(start + 700, "ease_in_out", scale=scale), kf(start + 1400, "ease_in_out", scale=1.0),
            kf(start + 2100, "ease_in_out", scale=scale), kf(start + 2800, scale=1.0)]

# ------------------------------------------------------------------ by the numbers (16:9)
def by_the_numbers():
    D = ROOT / "by-the-numbers"
    BG, INK, SOFT = "#0b1630", "#f8fafc", "#94a3b8"
    ACC = "{{accent_color}}"
    SQ = 16 / 9  # a square box in landscape: height = width * 16/9

    def backdrop(ms):
        out = [rect("bg", 0, 0, 1, 1, fill=BG, z=-10)]
        for i in range(1, 10):
            out.append(line(f"grid-{i}", i / 10, 0, 0, 1, "#ffffff", 0.0015, opacity=0.05, z=-9))
        out.append(line("base", 0, 0.88, 1, 0, "#ffffff", 0.002, opacity=0.12, z=-9))
        return out

    def mini_bars(x0, start):
        # Three bars that rise from the base line: the template's motif.
        out = []
        for j, (h, op) in enumerate([(0.2, 0.45), (0.34, 0.7), (0.5, 1.0)]):
            out.append(rect(f"motif-{j}", x0 + j * 0.065, 0.88 - h, 0.045, h, fill=ACC, opacity=op, corner_radius=0.004, z=-1,
                            start_ms=start + j * 150, enter={"kind": "slide_up", "duration_ms": 700, "ease": "back_out"}))
        return out

    title = backdrop(5000) + mini_bars(0.72, 600) + [
        text("period", 0.08, 0.3, 0.6, "{{period}}", 0.034, weight=700, align="left", color=ACC, enter={"kind": "fade", "duration_ms": 500}),
        text("title", 0.08, 0.37, 0.58, "{{title}}", 0.085, weight=800, align="left", color=INK, line_height=1.08, reveal="words", start_ms=300),
        line("rule", 0.08, 0.72, 0.16, 0, ACC, 0.006, start_ms=1200, enter={"kind": "slide_right", "duration_ms": 600, "ease": "ease_out"}),
    ]
    scenes = [scene("title", 5000, title, "narration_intro")]

    icons = ["assets/icons/star.svg", "assets/icons/check-circle.svg", "assets/icons/arrow-right.svg"]
    for i in range(1, 4):
        left = i != 2  # the second number is mirrored
        nx, ix = (0.08, 0.78) if left else (0.34, 0.22)
        align = "left" if left else "right"
        layers = backdrop(5500) + [
            text("period", 0.08, 0.08, 0.5, "{{period}}", 0.026, weight=600, align="left", color=SOFT),
            text("index", 0.72, 0.08, 0.2, f"0{i} / 03", 0.026, weight=700, align="right", color=SOFT),
            {"id": "number", "kind": "counter", "x": nx, "y": 0.3, "width": 0.58, "from": 0, "to": "{{stat_%d_value}}" % i,
             "prefix": "{{stat_%d_prefix}}" % i, "suffix": "{{stat_%d_suffix}}" % i, "duration_ms": 1800, "ease": "ease_out",
             "font_size": 0.2, "weight": 800, "align": align, "color": ACC, "start_ms": 200,
             "keyframes": [kf(2000, "back_out", scale=1.0), kf(2300, "ease_in_out", scale=1.06), kf(2700, scale=1.0)]},
            text("label", nx, 0.62, 0.58, "{{stat_%d_label}}" % i, 0.05, weight=600, align=align, color=INK, line_height=1.2, start_ms=900,
                 enter={"kind": "slide_up", "duration_ms": 600, "ease": "ease_out"}),
            ellipse("ring", ix, 0.52, 0.2, 0.2 * SQ, stroke=ACC, stroke_width=0.005, start_ms=300,
                    enter={"kind": "pop", "duration_ms": 600, "ease": "back_out"},
                    keyframes=[kf(300, "ease_in_out", rotation=0, scale=0.95), kf(5500, rotation=30, scale=1.05)]),
            {"id": "icon", "kind": "icon", "src": icons[i - 1], "color": INK, "x": ix, "y": 0.52, "width": 0.09, "height": 0.09 * SQ,
             "anchor": "center", "rotation": -45 if i == 3 else 0, "start_ms": 700, "enter": {"kind": "pop", "duration_ms": 500, "ease": "elastic_out"}},
        ]
        scenes.append(scene(f"number-{i}", 5500, layers, f"narration_{i}",
                            transition={"kind": "slide_left" if i != 2 else "slide_right", "duration_ms": 500},
                            sfx=[{"src": "assets/sfx/ding.wav", "at_ms": 2000, "volume": 0.4}]))

    chart = backdrop(7000) + [
        text("chart-title", 0.08, 0.08, 0.84, "{{chart_title}}", 0.05, weight=700, align="left", color=INK, enter={"kind": "fade", "duration_ms": 500}),
        {"id": "chart", "kind": "bar_chart", "x": 0.08, "y": 0.2, "width": 0.84, "height": 0.66, "z": 0,
         "bars": [{"label": "{{bar_%d_label}}" % j, "value": "{{bar_%d_value}}" % j} for j in range(1, 5)],
         "color": ACC, "label_color": SOFT, "font_size": 0.034, "suffix": "{{chart_suffix}}", "grow_ms": 900, "stagger_ms": 250, "ease": "back_out",
         "start_ms": 400},
    ]
    scenes.append(scene("chart", 7000, chart, "narration_chart", transition={"kind": "fade", "duration_ms": 500}))

    closing = backdrop(5000) + mini_bars(0.405, 1200) + [
        text("closing", 0.5, 0.22, 0.8, "{{closing}}", 0.075, anchor="center", height=0.2, weight=800, color=INK, line_height=1.1, reveal="words", start_ms=200),
        text("credit", 0.5, 0.925, 0.8, "{{credit}}", 0.03, anchor="center", height=0.05, weight=600, color=SOFT, start_ms=1800,
             enter={"kind": "fade", "duration_ms": 700}),
    ]
    scenes.append(scene("closing", 5000, closing, "narration_closing", transition={"kind": "zoom_in", "duration_ms": 500}))

    dump(D / "timeline.json", {"fps": 30, "resolution": {"width": 1920, "height": 1080}, "subtitles": [],
                                "music": {"pick": {"mood": "hopeful"}, "volume": 0.3, "fade_in_ms": 600, "fade_out_ms": 2000}, "scenes": scenes})

    stats = [(1248, "", "", "bikes repaired and back on the road"), (36, "$", "k", "raised from neighbors and local shops"),
             (92, "", "%", "of riders were cycling again within a week")]
    lines = ["Here is our year at the workshop, in numbers.",
             "We repaired one thousand two hundred and forty-eight bikes.",
             "Neighbors and local shops gave thirty-six thousand dollars.",
             "And ninety-two percent of riders were back on their bikes within a week.",
             "Every season, more volunteers joined in, with summer the busiest.",
             "Thank you for riding with us. See you next year."]
    slots = [
        slot("title", "Title", "text", "A year of fixing bikes together", "What the numbers are about.", max=44),
        slot("period", "Period", "text", "2026 at a glance", "The time the numbers cover, or a short label. Shown on every screen.", max=32),
    ]
    for i, (v, pre, suf, lab) in enumerate(stats, 1):
        slots += [
            slot(f"stat_{i}_value", f"Number {i}", "number", v, "A whole number you can stand behind; use the suffix for units (36 and k for 36,000).", min=0, max=1000000000000),
            slot(f"stat_{i}_prefix", f"Number {i} before", "text", pre, "Shown before the number, such as $ or €.", max=4, required=False),
            slot(f"stat_{i}_suffix", f"Number {i} after", "text", suf, "Shown after the number: %, k, M, + or a short unit.", max=8, required=False),
            slot(f"stat_{i}_label", f"Number {i} means", "text", lab, "The sentence the number belongs to.", max=60),
        ]
    bars = [("Spring", 18), ("Summer", 34), ("Autumn", 27), ("Winter", 12)]
    slots.append(slot("chart_title", "Chart title", "text", "Volunteers each season", "What the four bars compare.", max=40))
    for j, (lab, v) in enumerate(bars, 1):
        slots.append(slot(f"bar_{j}_label", f"Bar {j}", "text", lab, "A short name under the bar.", max=14))
        slots.append(slot(f"bar_{j}_value", f"Bar {j} value", "number", v, "Zero or more; the tallest bar fills the chart.", min=0, max=1000000000000))
    slots += [
        slot("chart_suffix", "Chart unit", "text", "", "Shown after each bar's value, such as % or k.", max=6, required=False),
        slot("closing", "Closing line", "text", "Thank you for riding with us", "The last words on screen.", max=48),
        slot("credit", "Credit", "text", "Northside Bike Workshop", "Who the numbers are from.", max=48, required=False),
        slot("accent_color", "Accent color", "color", "#fbbf24", "The numbers, bars and lines. A bright color that reads on navy."),
        slot("narration_intro", "Voice: opening", "text", lines[0], "Spoken over the title.", max=140, spoken=True),
    ]
    for i in range(1, 4):
        slots.append(slot(f"narration_{i}", f"Voice: number {i}", "text", lines[i], f"Spoken over number {i}. Say the number in words.", max=150, spoken=True))
    slots.append(slot("narration_chart", "Voice: chart", "text", lines[4], "Spoken over the chart: what it shows, not every value.", max=150, spoken=True))
    slots.append(slot("narration_closing", "Voice: closing", "text", lines[5], "Spoken over the closing line.", max=120, spoken=True))
    dump(D / "template.json", {"schema": "vimmer-template/1", "id": "by-the-numbers", "name": "By the numbers",
        "description": "A 33-second data highlight: a title, three big numbers that count up, a bar chart of four values, and a closing line. Navy with a fine grid, one bright accent, rising bars as a motif; narration and hopeful music.",
        "orientation": "landscape", "duration_s": 33,
        "summary": "Three big numbers that count up and a four-bar chart.",
        "good_for": ["Year in review", "Reports", "Fundraising"],
        "poster_ms": 7800,
        "guidance": "Write a short data highlight from the facts in the description. Use only numbers the description gives; never invent or round them up. Pick the three strongest numbers for the big screens and four comparable values for the chart (same unit, such as months, regions or products). Each label is the sentence the number belongs to, read right after it. Narration says each number in words, with its meaning, and does not repeat the label word for word. If the description has fewer numbers than the template needs, leave those fields empty.",
        "slots": slots})

# ------------------------------------------------------------------ event invite (9:16)
def event_invite():
    D = ROOT / "event-invite"
    INK, DARK, PAPER, WHITE = "#141118", "#121016", "#fff8e7", "#ffffff"
    ACC = "{{accent_color}}"
    W = 1080 / 1920  # one unit of width in frame heights

    cover = [
        rect("shade", 0, 0, 1, 1, fill="#0b0716", opacity=0.35, z=-1),
        text("type", 0.08, 0.1, 0.84, "{{event_type}}", 0.028, weight=800, align="left", color=INK,
             background={"color": ACC, "padding": 0.5, "radius": 0.2}, enter={"kind": "slide_right", "duration_ms": 500, "ease": "back_out"}),
        text("title", 0.08, 0.34, 0.84, "{{title}}", 0.066, weight=900, align="left", color=WHITE, line_height=1.05, reveal="words", start_ms=400),
        rect("band", 0.5, 0.76, 1.0, 0.13, anchor="center", rotation=-5, fill=ACC, start_ms=1300,
             enter={"kind": "slide_left", "duration_ms": 600, "ease": "back_out"}),
        text("when", 0.5, 0.737, 0.84, "{{weekday}} {{day}} {{month}}", 0.04, anchor="center", height=0.055, rotation=-5,
             weight=900, color=INK, start_ms=1500, enter={"kind": "slide_left", "duration_ms": 600, "ease": "back_out"}),
        text("hours", 0.5, 0.787, 0.84, "{{time}}", 0.03, anchor="center", height=0.045, rotation=-5,
             weight=700, color=INK, start_ms=1650, enter={"kind": "slide_left", "duration_ms": 600, "ease": "back_out"}),
    ]
    scenes = [scene("cover", 5000, cover, "narration_intro", image="{{cover_image}}",
                    keyframes=[kf(0, "ease_in_out", scale=1.04), kf(5000, scale=1.14, y=-1)],
                    sfx=[{"src": "assets/sfx/whoosh.wav", "on": {"layer": "band", "event": "enter"}, "volume": 0.5}])]

    date = [
        rect("bg", 0, 0, 1, 1, fill=ACC, z=-10),
        ellipse("ring", 0.85, 0.12, 0.5, 0.5 * W, stroke=INK, stroke_width=0.004, opacity=0.25, z=-9,
                keyframes=[kf(0, "ease_in_out", rotation=0, scale=1.0), kf(5000, rotation=40, scale=1.1)]),
        text("kicker", 0.5, 0.15, 0.84, "{{date_kicker}}", 0.04, anchor="center", height=0.06, weight=900, color=INK,
             enter={"kind": "slide_down", "duration_ms": 500}),
        rect("card", 0.5, 0.45, 0.64, 0.34, anchor="center", fill=WHITE, corner_radius=0.02, start_ms=200,
             enter={"kind": "pop", "duration_ms": 700, "ease": "back_out"},
             keyframes=[kf(900, "ease_in_out", rotation=-2), kf(3000, "ease_in_out", rotation=1.5), kf(5000, rotation=-1)]),
        rect("card-top", 0.5, 0.315, 0.64, 0.072, anchor="center", fill=INK, corner_radius=0.02, start_ms=200,
             enter={"kind": "pop", "duration_ms": 700, "ease": "back_out"},
             keyframes=[kf(900, "ease_in_out", rotation=-2), kf(3000, "ease_in_out", rotation=1.5), kf(5000, rotation=-1)]),
        text("month", 0.5, 0.315, 0.6, "{{month}}", 0.036, anchor="center", height=0.072, weight=800, color=WHITE, start_ms=500,
             enter={"kind": "fade", "duration_ms": 400},
             keyframes=[kf(900, "ease_in_out", rotation=-2), kf(3000, "ease_in_out", rotation=1.5), kf(5000, rotation=-1)]),
        text("day", 0.5, 0.46, 0.6, "{{day}}", 0.14, anchor="center", height=0.19, weight=900, color=INK, start_ms=700,
             enter={"kind": "pop", "duration_ms": 600, "ease": "elastic_out"},
             keyframes=[kf(900, "ease_in_out", rotation=-2), kf(3000, "ease_in_out", rotation=1.5), kf(5000, rotation=-1)]),
        text("weekday", 0.5, 0.575, 0.6, "{{weekday}}", 0.032, anchor="center", height=0.05, weight=700, color="#4a4452", start_ms=1000,
             enter={"kind": "fade", "duration_ms": 400},
             keyframes=[kf(900, "ease_in_out", rotation=-2), kf(3000, "ease_in_out", rotation=1.5), kf(5000, rotation=-1)]),
        text("time", 0.5, 0.72, 0.84, "{{time}}", 0.05, anchor="center", height=0.08, weight=900, color=INK, start_ms=1400,
             reveal="typewriter", typing_cps=24),
    ]
    scenes.append(scene("date", 5000, date, "narration_date", transition={"kind": "slide_up", "duration_ms": 500},
                        sfx=[{"src": "assets/sfx/pop.wav", "on": {"layer": "day", "event": "enter"}, "volume": 0.6}]))

    speaker = [
        rect("bg", 0, 0, 1, 1, fill=DARK, z=-10),
        rect("block", 0.5, 0.33, 0.66, 0.66 * W, anchor="center", rotation=6, fill=ACC, corner_radius=0.03, z=-2,
             enter={"kind": "pop", "duration_ms": 600, "ease": "back_out"},
             keyframes=[kf(0, "ease_in_out", rotation=6), kf(6000, rotation=10)]),
        {"id": "photo", "kind": "image", "src": "{{speaker_photo}}", "fit": "cover", "x": 0.5, "y": 0.33, "width": 0.62, "height": 0.62 * W,
         "anchor": "center", "corner_radius": 0.025, "z": -1, "start_ms": 200, "enter": {"kind": "pop", "duration_ms": 600, "ease": "back_out"},
         "keyframes": [kf(200, "ease_in_out", scale=1.0), kf(6000, scale=1.04)]},
        text("kicker", 0.08, 0.07, 0.84, "{{speaker_kicker}}", 0.03, weight=800, align="left", color=ACC, enter={"kind": "fade", "duration_ms": 400}),
        {"id": "name", "kind": "lower_third", "x": 0.08, "y": 0.56, "width": 0.84, "title": "{{speaker_name}}", "subtitle": "{{speaker_role}}",
         "font_size": 0.04, "accent_color": ACC, "start_ms": 800},
        text("line", 0.08, 0.7, 0.84, "{{speaker_line}}", 0.036, weight=500, align="left", color="#e7e2ec", line_height=1.4, reveal="words", start_ms=1600),
    ]
    scenes.append(scene("speaker", 6000, speaker, "narration_speaker", transition={"kind": "slide_left", "duration_ms": 500}))

    place = [
        rect("bg", 0, 0, 1, 1, fill=PAPER, z=-10),
        rect("stripe", 0, 0, 0.03, 1, fill=ACC, z=-9),
        {"id": "pin", "kind": "icon", "src": "assets/icons/arrow-right.svg", "color": INK, "x": 0.08, "y": 0.13, "width": 0.07, "height": 0.07 * W,
         "enter": {"kind": "slide_right", "duration_ms": 500, "ease": "back_out"}},
        text("place", 0.17, 0.12, 0.75, "{{place}}", 0.046, weight=900, align="left", color=INK, line_height=1.15, start_ms=200,
             enter={"kind": "slide_up", "duration_ms": 500, "ease": "ease_out"}),
        line("rule", 0.08, 0.28, 0.84, 0, INK, 0.003, opacity=0.25, start_ms=500, enter={"kind": "slide_right", "duration_ms": 600}),
    ]
    for j in range(1, 4):
        y = 0.36 + (j - 1) * 0.17
        start = 900 + (j - 1) * 700
        place += [
            ellipse(f"dot-{j}", 0.135, y + 0.035, 0.11, 0.11 * W, fill=ACC, start_ms=start, enter={"kind": "pop", "duration_ms": 500, "ease": "back_out"}),
            {"id": f"check-{j}", "kind": "icon", "src": "assets/icons/check-circle.svg", "color": INK, "x": 0.135, "y": y + 0.035,
             "width": 0.07, "height": 0.07 * W, "anchor": "center", "start_ms": start + 150, "enter": {"kind": "pop", "duration_ms": 500, "ease": "elastic_out"}},
            text(f"point-{j}", 0.23, y, 0.69, "{{highlight_%d}}" % j, 0.038, weight=700, align="left", color=INK, line_height=1.25,
                 start_ms=start + 100, enter={"kind": "slide_left", "duration_ms": 500, "ease": "ease_out"}),
        ]
    scenes.append(scene("place", 6000, place, "narration_place", transition={"kind": "wipe_left", "duration_ms": 600},
                        sfx=[{"src": "assets/sfx/click.wav", "at_ms": 900 + k * 700, "volume": 0.4} for k in range(3)]))

    cta = [
        rect("shade", 0, 0, 1, 1, fill="#0b0716", opacity=0.6, z=-1),
        text("title", 0.5, 0.3, 0.84, "{{title}}", 0.05, anchor="center", height=0.2, weight=900, color=WHITE, line_height=1.08,
             enter={"kind": "fade", "duration_ms": 500}),
        rect("button", 0.5, 0.55, 0.7, 0.085, anchor="center", fill=ACC, corner_radius=0.0425, start_ms=400,
             enter={"kind": "pop", "duration_ms": 600, "ease": "back_out"}, keyframes=pulse(1200)),
        text("cta", 0.5, 0.55, 0.66, "{{cta}}", 0.04, anchor="center", height=0.085, weight=900, color=INK, start_ms=500,
             enter={"kind": "pop", "duration_ms": 600}, keyframes=pulse(1200)),
        text("link", 0.5, 0.66, 0.84, "{{link}}", 0.032, anchor="center", height=0.05, weight=600, color="#e7e2ec", start_ms=1100,
             reveal="typewriter", typing_cps=26),
    ]
    scenes.append(scene("cta", 5000, cta, "narration_cta", image="{{cover_image}}", keyframes=[kf(0, "ease_in_out", scale=1.2, y=2), kf(5000, scale=1.1, y=0)],
                        transition={"kind": "slide_up", "duration_ms": 500},
                        sfx=[{"src": "assets/sfx/pop.wav", "on": {"layer": "button", "event": "enter"}, "volume": 0.6}]))

    dump(D / "timeline.json", {"fps": 30, "resolution": {"width": 1080, "height": 1920}, "subtitles": [],
                                "music": {"pick": {"mood": "energetic"}, "volume": 0.3, "fade_in_ms": 200, "fade_out_ms": 1500}, "scenes": scenes})

    lines = ["Join us for an evening of stories from people who build with their hands.",
             "Thursday, the fourteenth of May, from seven to nine.",
             "Our host is Maya Chen, furniture maker and teacher.",
             "We meet at the Old Mill, with talks, a live demo and drinks after.",
             "Seats are free but limited, so save yours today."]
    slots = [
        slot("event_type", "Kind of event", "text", "Free evening talk", "A short tag: talk, workshop, live stream, opening.", max=24),
        slot("title", "Event name", "text", "Made by hand: stories from the workshop", "The event's name or what it is about.", max=48),
        slot("cover_image", "Cover picture", "image", "assets/cover.jpg", "Shown full screen behind the title and the invitation; a tall picture works best."),
        slot("date_kicker", "Line above the date", "text", "Save the date", "A short call above the date, in the video's language.", max=24),
        slot("month", "Month", "text", "May", "The month, as on a calendar.", max=12),
        slot("day", "Day", "text", "14", "The day of the month.", max=4),
        slot("weekday", "Weekday", "text", "Thursday", "The day of the week.", max=14),
        slot("time", "Time", "text", "7:00 – 9:00 pm", "When it starts (and ends).", max=24),
        slot("speaker_kicker", "Line above the speaker", "text", "Your host", "Host, speaker, guest, with...", max=20),
        slot("speaker_photo", "Speaker photo", "image", "assets/speaker.jpg", "A square photo of the speaker or host; a face in the middle works best."),
        slot("speaker_name", "Speaker name", "text", "Maya Chen", "As it should appear on screen.", max=32),
        slot("speaker_role", "Speaker role", "text", "Furniture maker and teacher", "What they do, in a few words.", max=44),
        slot("speaker_line", "About the speaker", "text", "Twenty years of chairs, tables and mistakes worth learning from.", "One sentence about them or what they will share.", max=90),
        slot("place", "Place", "text", "The Old Mill, 12 River Street", "Where it happens: a venue and address, or online.", max=48),
    ]
    hl = ["Three short talks from local makers", "A live demo you can try yourself", "Drinks and time to meet after"]
    for j, h in enumerate(hl, 1):
        slots.append(slot(f"highlight_{j}", f"Highlight {j}", "text", h, "A reason to come, in a few words.", max=44))
    slots += [
        slot("cta", "Call to action", "text", "Save your seat", "What to do next, as a button label.", max=22),
        slot("link", "Where to sign up", "text", "oldmill.example/makers", "A web address or how to sign up.", max=36),
        slot("accent_color", "Accent color", "color", "#ffd23f", "Bands, the date page and the button. A bright color: dark text sits on it."),
        slot("narration_intro", "Voice: opening", "text", lines[0], "Spoken over the title.", max=140, spoken=True),
        slot("narration_date", "Voice: date", "text", lines[1], "Spoken over the date: say it in words.", max=120, spoken=True),
        slot("narration_speaker", "Voice: speaker", "text", lines[2], "Spoken over the speaker.", max=140, spoken=True),
        slot("narration_place", "Voice: place", "text", lines[3], "Spoken over the place and highlights.", max=150, spoken=True),
        slot("narration_cta", "Voice: closing", "text", lines[4], "Spoken over the invitation.", max=120, spoken=True),
    ]
    dump(D / "template.json", {"schema": "vimmer-template/1", "id": "event-invite", "name": "Event invite",
        "description": "A 27-second vertical invitation: the event over a full-screen cover with a slanted band, a calendar page for the date, the speaker with a name bar, the place with three highlights, and a pulsing sign-up button. Poster colors, bold type; narration and energetic music.",
        "orientation": "portrait", "duration_s": 27,
        "summary": "Date, speaker, place and highlights, with a sign-up button.",
        "good_for": ["Talks and workshops", "Live streams", "Openings"],
        "poster_ms": 2600,
        "guidance": "Write an invitation from the facts in the description. Dates, times, places, names and links must come from the description exactly; never invent them. If one is missing, leave that field empty so the user fills it. Month, day and weekday are short, as on a calendar, in the video's language. Highlights are three concrete reasons to come, a few words each. Narration is warm and direct, says the date in words, and invites rather than sells.",
        "slots": slots})

# ------------------------------------------------------------------ before and after (16:9)
def before_after():
    D = ROOT / "before-after"
    BG, INK, SOFT, GREY, WHITE = "#f6f5f2", "#1c1c1c", "#5f5f5f", "#4b4b4b", "#ffffff"
    ACC = "{{accent_color}}"
    SQ = 16 / 9

    def chip(id_, x, y, label, color, start, anchor=None):
        o = {"anchor": anchor} if anchor else {}
        return text(id_, x, y, 0.16, label, 0.03, weight=800, align="left", color=WHITE, **o,
                    background={"color": color, "padding": 0.45, "radius": 0.5}, start_ms=start,
                    enter={"kind": "pop", "duration_ms": 500, "ease": "back_out"})

    caption_box = {"color": "#121212cc", "padding": 0.5, "radius": 0.25}

    def card(id_, src, x, y, rot, start, w=0.3):
        h = w * 9 / 16 * SQ
        return [
            rect(id_ + "-frame", x, y, w + 0.012, h + 0.021, anchor="center", rotation=rot, fill=WHITE, corner_radius=0.008, z=-2, start_ms=start,
                 enter={"kind": "slide_up", "duration_ms": 700, "ease": "back_out"},
                 keyframes=[kf(start, "ease_in_out", rotation=0, y=0), kf(4500, rotation=rot * 0.3, y=-1)]),
            {"id": id_, "kind": "image", "src": src, "fit": "cover", "x": x, "y": y, "width": w, "height": h, "anchor": "center", "rotation": rot,
             "corner_radius": 0.006, "z": -1, "start_ms": start, "enter": {"kind": "slide_up", "duration_ms": 700, "ease": "back_out"},
             "keyframes": [kf(start, "ease_in_out", rotation=0, y=0), kf(4500, rotation=rot * 0.3, y=-1)]},
        ]

    title = [rect("bg", 0, 0, 1, 1, fill=BG, z=-10), rect("panel", 0.55, 0, 0.45, 1, fill="#ebe8e1", z=-9)]
    title += card("before", "{{before_image}}", 0.7, 0.4, -6, 300) + card("after", "{{after_image}}", 0.79, 0.6, 4, 800)
    title += [
        chip("before-chip", 0.565, 0.18, "{{before_label}}", GREY, 700),
        chip("after-chip", 0.86, 0.84, "{{after_label}}", ACC, 1200, anchor="center"),
        text("subtitle", 0.07, 0.3, 0.44, "{{subtitle}}", 0.032, weight=700, align="left", color=ACC, enter={"kind": "fade", "duration_ms": 500}),
        text("title", 0.07, 0.37, 0.44, "{{title}}", 0.08, weight=800, align="left", color=INK, line_height=1.08, reveal="words", start_ms=300),
    ]
    scenes = [scene("title", 4500, title, "narration_intro")]

    scenes.append(scene("before", 5500, [
        chip("chip", 0.05, 0.08, "{{before_label}}", GREY, 300),
        text("caption", 0.05, 0.78, 0.6, "{{before_text}}", 0.045, weight=600, align="left", line_height=1.2, color=WHITE, background=caption_box,
             start_ms=700, enter={"kind": "slide_up", "duration_ms": 600, "ease": "ease_out"}),
    ], "narration_before", image="{{before_image}}", keyframes=[kf(0, "ease_in_out", scale=1.0), kf(5500, scale=1.08)],
        transition={"kind": "fade", "duration_ms": 600}))

    scenes.append(scene("after", 5500, [
        chip("chip", 0.05, 0.08, "{{after_label}}", ACC, 900),
        text("caption", 0.05, 0.78, 0.6, "{{after_text}}", 0.045, weight=600, align="left", line_height=1.2, color=WHITE, background=caption_box,
             start_ms=1200, enter={"kind": "slide_up", "duration_ms": 600, "ease": "ease_out"}),
    ], "narration_after", image="{{after_image}}", keyframes=[kf(0, "ease_in_out", scale=1.08), kf(5500, scale=1.0)],
        transition={"kind": "wipe_left", "duration_ms": 1000},
        sfx=[{"src": "assets/sfx/whoosh.wav", "at_ms": 0, "volume": 0.5}]))

    split = [
        rect("bg", 0, 0, 1, 1, fill=INK, z=-10),
        {"id": "left", "kind": "image", "src": "{{before_image}}", "fit": "cover", "x": 0, "y": 0, "width": 0.5, "height": 1, "z": -2,
         "enter": {"kind": "slide_right", "duration_ms": 700, "ease": "ease_out"}, "keyframes": [kf(0, "ease_in_out", scale=1.0), kf(6000, scale=1.04)]},
        {"id": "right", "kind": "image", "src": "{{after_image}}", "fit": "cover", "x": 0.5, "y": 0, "width": 0.5, "height": 1, "z": -2,
         "enter": {"kind": "slide_left", "duration_ms": 700, "ease": "ease_out"}, "keyframes": [kf(0, "ease_in_out", scale=1.0), kf(6000, scale=1.04)]},
        line("divider", 0.5, 0, 0, 1, WHITE, 0.006, start_ms=600, enter={"kind": "fade", "duration_ms": 400}),
        ellipse("handle", 0.5, 0.5, 0.06, 0.06 * SQ, fill=WHITE, start_ms=800, enter={"kind": "pop", "duration_ms": 500, "ease": "elastic_out"},
                keyframes=pulse(1400, 1.08)),
        {"id": "arrow", "kind": "icon", "src": "assets/icons/arrow-right.svg", "color": INK, "x": 0.5, "y": 0.5, "width": 0.03, "height": 0.03 * SQ,
         "anchor": "center", "start_ms": 900, "enter": {"kind": "pop", "duration_ms": 500}},
        chip("before-chip", 0.055, 0.07, "{{before_label}}", GREY, 900),
        chip("after-chip", 0.555, 0.07, "{{after_label}}", ACC, 1100),
    ]
    scenes.append(scene("side-by-side", 6000, split, "narration_compare", transition={"kind": "zoom_in", "duration_ms": 500},
                        sfx=[{"src": "assets/sfx/pop.wav", "on": {"layer": "handle", "event": "enter"}, "volume": 0.5}]))

    changes = [rect("bg", 0, 0, 1, 1, fill=BG, z=-10),
               text("heading", 0.07, 0.14, 0.5, "{{changes_title}}", 0.06, weight=800, align="left", color=INK, enter={"kind": "fade", "duration_ms": 500})]
    for j in range(1, 4):
        y = 0.34 + (j - 1) * 0.19
        start = 600 + (j - 1) * 700
        changes += [
            text(f"num-{j}", 0.07, y, 0.08, f"0{j}", 0.05, weight=900, align="left", color=ACC, start_ms=start,
                 enter={"kind": "pop", "duration_ms": 500, "ease": "elastic_out"}),
            text(f"change-{j}", 0.15, y + 0.005, 0.4, "{{change_%d}}" % j, 0.038, weight=600, align="left", color=INK, line_height=1.25,
                 start_ms=start + 100, enter={"kind": "slide_left", "duration_ms": 500, "ease": "ease_out"}),
        ]
    changes += card("after", "{{after_image}}", 0.78, 0.5, 2.5, 300, w=0.36)
    changes.append(chip("after-chip", 0.62, 0.22, "{{after_label}}", ACC, 900))
    scenes.append(scene("changes", 6500, changes, "narration_changes", transition={"kind": "slide_up", "duration_ms": 500},
                        sfx=[{"src": "assets/sfx/click.wav", "at_ms": 600 + k * 700, "volume": 0.4} for k in range(3)]))

    closing = [
        rect("shade", 0, 0, 1, 1, fill="#000000", opacity=0.5, z=-1),
        text("closing", 0.5, 0.4, 0.8, "{{closing}}", 0.075, anchor="center", height=0.22, weight=800, color=WHITE, line_height=1.1, reveal="words", start_ms=200),
        rect("button", 0.5, 0.66, 0.34, 0.11, anchor="center", fill=ACC, corner_radius=0.055, start_ms=1200,
             enter={"kind": "pop", "duration_ms": 600, "ease": "back_out"}, keyframes=pulse(1900)),
        text("cta", 0.5, 0.66, 0.32, "{{cta}}", 0.04, anchor="center", height=0.11, weight=800, color=WHITE, start_ms=1300,
             enter={"kind": "pop", "duration_ms": 500}, keyframes=pulse(1900)),
    ]
    scenes.append(scene("closing", 5000, closing, "narration_closing", image="{{after_image}}", keyframes=[kf(0, "ease_in_out", scale=1.05), kf(5000, scale=1.12)],
                        transition={"kind": "fade", "duration_ms": 700}))

    dump(D / "timeline.json", {"fps": 30, "resolution": {"width": 1920, "height": 1080}, "subtitles": [],
                                "music": {"pick": {"mood": "warm"}, "volume": 0.3, "fade_in_ms": 600, "fade_out_ms": 2000}, "scenes": scenes})

    lines = ["Here is what three weeks can do to a tired living room.",
             "Before: dark walls, a bare bulb, and boxes nobody unpacked.",
             "After: light, warm wood, and a sofa you want to sit on.",
             "Side by side, it is hard to believe it is the same room.",
             "We opened up the window, warmed the light, and chose furniture that fits.",
             "Thinking about your own space? Let's talk."]
    slots = [
        slot("title", "Title", "text", "A tired living room, made new", "What changed, in a few words.", max=44),
        slot("subtitle", "Line above the title", "text", "Three-week makeover", "A short tag above the title: the project, the time it took.", max=40, required=False),
        slot("before_image", "Before picture", "image", "assets/before.jpg", "How it was. Take it from the same spot as the after picture; landscape works best."),
        slot("after_image", "After picture", "image", "assets/after.jpg", "How it is now, from the same spot."),
        slot("before_label", "Before label", "text", "BEFORE", "The tag on the old picture, in the video's language.", max=12),
        slot("after_label", "After label", "text", "AFTER", "The tag on the new picture.", max=12),
        slot("before_text", "Before caption", "text", "Dark walls, one bare bulb, and boxes nobody unpacked", "What was wrong, as one short line.", max=70),
        slot("after_text", "After caption", "text", "Daylight, warm wood and a sofa you want to sit on", "What it is like now, as one short line.", max=70),
        slot("changes_title", "Changes heading", "text", "What we changed", "The heading over the three changes.", max=32),
    ]
    ch = ["Opened up the window and painted the walls white", "Swapped the bare bulb for warm, layered light", "Chose furniture that fits the room"]
    for j, c in enumerate(ch, 1):
        slots.append(slot(f"change_{j}", f"Change {j}", "text", c, "One change, as a short line.", max=60))
    slots += [
        slot("closing", "Closing line", "text", "Your space could be next", "The last words on screen.", max=48),
        slot("cta", "Call to action", "text", "Book a visit", "What to do next, as a button label.", max=20),
        slot("accent_color", "Accent color", "color", "#1f7a6e", "The after tag, the numbers and the button. Dark enough for white text on it."),
        slot("narration_intro", "Voice: opening", "text", lines[0], "Spoken over the title.", max=140, spoken=True),
        slot("narration_before", "Voice: before", "text", lines[1], "Spoken over the before picture.", max=140, spoken=True),
        slot("narration_after", "Voice: after", "text", lines[2], "Spoken over the after picture.", max=140, spoken=True),
        slot("narration_compare", "Voice: side by side", "text", lines[3], "Spoken over the two pictures side by side.", max=140, spoken=True),
        slot("narration_changes", "Voice: changes", "text", lines[4], "Spoken over the three changes.", max=160, spoken=True),
        slot("narration_closing", "Voice: closing", "text", lines[5], "Spoken over the closing line.", max=120, spoken=True),
    ]
    dump(D / "template.json", {"schema": "vimmer-template/1", "id": "before-after", "name": "Before & after",
        "description": "A 33-second before-and-after: a title with both pictures as prints, the before picture full screen, a wipe to the after picture, both side by side with a divider, three things that changed, and a call to action. Light and clean, grey and accent tags; narration and warm music.",
        "orientation": "landscape", "duration_s": 33,
        "summary": "Two pictures, a wipe between them, side by side and what changed.",
        "good_for": ["Makeovers", "Redesigns", "Services"],
        "poster_ms": 17200,
        "guidance": "Write a before-and-after story from the description. You cannot see the pictures: describe the before and after only as the description does. The before caption names the problem, the after caption the result, both concrete and short. The three changes are what was done, in the order that matters most. The labels are the words for before and after in the video's language. Narration is plain and specific; no claims the description does not support.",
        "slots": slots})


# ------------------------------------------------------------------ profile (16:9), real photographs
def profile():
    D = ROOT / "profile"
    PAPER, INK, SOFT, WHITE = "#f3efe7", "#1a1a1a", "#57534e", "#ffffff"
    ACC = "{{accent_color}}"

    def framed(id_, src, x, y, w, h, start, drift, end=6500):
        return [
            rect(id_ + "-frame", x, y, w + 0.014, h + 0.025, anchor="center", fill=WHITE, z=-2, start_ms=start,
                 enter={"kind": "fade", "duration_ms": 700}),
            {"id": id_, "kind": "image", "src": src, "fit": "cover", "x": x, "y": y, "width": w, "height": h, "anchor": "center", "z": -1,
             "start_ms": start, "enter": {"kind": "fade", "duration_ms": 700},
             "keyframes": [kf(start, "ease_in_out", scale=1.0, x=0), kf(end, scale=1.05, x=drift)]},
        ]

    intro = [rect("bg", 0, 0, 1, 1, fill=PAPER, z=-10)]
    intro += framed("portrait", "{{portrait}}", 0.25, 0.5, 0.3, 0.8, 0, 0.3, end=6000)
    intro += [
        text("role", 0.47, 0.25, 0.46, "{{role}}", 0.032, weight=600, align="left", color=SOFT, start_ms=400, enter={"kind": "fade", "duration_ms": 600}),
        text("name", 0.47, 0.31, 0.46, "{{name}}", 0.095, weight=800, align="left", color=INK, line_height=1.05, reveal="words", start_ms=600),
        text("years", 0.47, 0.55, 0.46, "{{years}}", 0.045, weight=700, align="left", color=ACC, start_ms=1300, enter={"kind": "slide_up", "duration_ms": 500}),
        line("rule", 0.47, 0.635, 0.1, 0, ACC, 0.005, start_ms=1500, enter={"kind": "slide_right", "duration_ms": 500}),
        text("intro", 0.47, 0.67, 0.46, "{{intro}}", 0.036, weight=500, align="left", color=SOFT, line_height=1.4, start_ms=1800,
             enter={"kind": "fade", "duration_ms": 700}),
    ]
    scenes = [scene("intro", 6000, intro, "narration_intro")]

    for i in range(1, 4):
        left = i != 2  # text left, picture right; the second one mirrored
        tx, px = (0.07, 0.72) if left else (0.53, 0.28)
        layers = [rect("bg", 0, 0, 1, 1, fill=PAPER, z=-10)]
        layers += framed("photo", "{{photo_%d}}" % i, px, 0.45, 0.4, 0.62, 200, -0.4 if left else 0.4)
        layers += [
            text("photo-caption", px - 0.2, 0.8, 0.4, "{{photo_caption_%d}}" % i, 0.024, weight=500, align="left", color=SOFT, line_height=1.3,
                 start_ms=900, enter={"kind": "fade", "duration_ms": 600}),
            text("year", tx, 0.16, 0.4, "{{year_%d}}" % i, 0.13, weight=800, align="left", color=ACC, start_ms=100,
                 enter={"kind": "slide_up", "duration_ms": 700, "ease": "back_out"}),
            text("headline", tx, 0.4, 0.4, "{{headline_%d}}" % i, 0.05, weight=800, align="left", color=INK, line_height=1.12, reveal="words", start_ms=600),
            line("rule", tx, 0.6, 0.08, 0, ACC, 0.005, start_ms=1100, enter={"kind": "slide_right", "duration_ms": 500}),
            text("detail", tx, 0.63, 0.4, "{{detail_%d}}" % i, 0.032, weight=500, align="left", color=SOFT, line_height=1.4, start_ms=1300,
                 enter={"kind": "fade", "duration_ms": 700}),
        ]
        scenes.append(scene(f"milestone-{i}", 6500, layers, f"narration_{i}", transition={"kind": "fade", "duration_ms": 700}))

    quote = [
        rect("shade", 0, 0, 1, 1, fill="#000000", opacity=0.62, z=-1),
        text("mark", 0.5, 0.2, 0.2, "\u201c", 0.16, anchor="center", height=0.24, weight=800, color="#ffffff", enter={"kind": "pop", "duration_ms": 600, "ease": "back_out"}),
        text("quote", 0.5, 0.47, 0.76, "{{quote}}", 0.06, anchor="center", height=0.34, weight=700, color=WHITE, line_height=1.2, reveal="words", start_ms=400),
        text("source", 0.5, 0.74, 0.76, "{{quote_source}}", 0.03, anchor="center", height=0.06, weight=500, color="#d6d3d1", start_ms=2200,
             enter={"kind": "fade", "duration_ms": 700}),
    ]
    scenes.append(scene("quote", 7000, quote, "narration_quote", image="{{closing_photo}}",
                        keyframes=[kf(0, "ease_in_out", scale=1.04), kf(7000, scale=1.12)], transition={"kind": "fade", "duration_ms": 900}))

    dump(D / "timeline.json", {"fps": 30, "resolution": {"width": 1920, "height": 1080}, "subtitles": [],
                                "music": {"pick": {"mood": "reflective"}, "volume": 0.28, "fade_in_ms": 1000, "fade_out_ms": 2500}, "scenes": scenes})

    ms = [("1947", "The first actual bug", "Operators of the Harvard Mark II found a moth trapped in a relay and taped it into the logbook.",
           "Mark II logbook, 9 September 1947 (US Navy)", "assets/milestone-1.jpg"),
          ("Lectures", "A nanosecond you can hold", "In her talks she handed out wires about 30 cm long: as far as light travels in a billionth of a second.",
           "Her \"nanoseconds\" (National Museum of American History)", "assets/milestone-2.jpg"),
          ("1983", "Commodore at 77", "She was promoted to commodore at the White House, and kept serving the Navy until 1986.",
           "With President Reagan and Navy Secretary Lehman, December 1983", "assets/milestone-3.jpg")]
    lines = ["Grace Hopper, computer pioneer and US Navy rear admiral, believed computers should speak our language.",
             "In 1947, operators of the Mark II found a moth in a relay, and logged the first actual bug.",
             "To show how short a nanosecond is, she handed out wires as long as light travels in one.",
             "In 1983, at seventy-seven, she was promoted to commodore at the White House.",
             "In her words: it's easier to ask forgiveness than it is to get permission."]
    slots = [
        slot("name", "Name", "text", "Grace Hopper", "The person's name.", max=36),
        slot("role", "Who they are", "text", "Computer scientist · US Navy rear admiral", "What they are known for, in a few words.", max=60),
        slot("years", "Years", "text", "1906 – 1992", "Born and died, or since when, or empty.", max=20, required=False),
        slot("intro", "Introduction", "text", "A pioneer of programming who believed computers should speak our language.", "One sentence on why they matter.", max=110),
        slot("portrait", "Portrait", "image", "assets/portrait.jpg", "A portrait; upright pictures work best. Use a photo you may use and that shows this person."),
    ]
    for i, (y, h, d, cap, img) in enumerate(ms, 1):
        slots += [
            slot(f"year_{i}", f"Moment {i}: when", "text", y, "A year, or a short period.", max=12),
            slot(f"photo_{i}", f"Moment {i}: picture", "image", img, "A photo of this moment."),
            slot(f"headline_{i}", f"Moment {i}: headline", "text", h, "What happened, in a few words.", max=50),
            slot(f"detail_{i}", f"Moment {i}: detail", "text", d, "One or two factual sentences.", max=140),
            slot(f"photo_caption_{i}", f"Moment {i}: picture caption", "text", cap, "What the picture shows and where it is from.", max=80, required=False),
        ]
    slots += [
        slot("quote", "Quote", "text", "It's easier to ask forgiveness than it is to get permission.", "Words the person really said or wrote.", max=160),
        slot("quote_source", "Quote source", "text", "Grace Hopper, Chips Ahoy magazine, July 1986", "Who said it, and where it was published.", max=80),
        slot("closing_photo", "Closing picture", "image", "assets/closing.jpg", "Shown dimmed behind the quote."),
        slot("accent_color", "Accent color", "color", "#a8322a", "Years, lines and the quote mark. Dark enough to read on cream."),
        slot("narration_intro", "Voice: introduction", "text", lines[0], "Spoken over the portrait.", max=160, spoken=True),
    ]
    for i in range(1, 4):
        slots.append(slot(f"narration_{i}", f"Voice: moment {i}", "text", lines[i], f"Spoken over moment {i}.", max=160, spoken=True))
    slots.append(slot("narration_quote", "Voice: quote", "text", lines[4], "Spoken over the quote; say whose words they are.", max=160, spoken=True))
    dump(D / "template.json", {"schema": "vimmer-template/1", "id": "profile", "name": "Profile",
        "description": "A 32-second portrait of a real person: a portrait with name and years, three moments of their life or work each with a photo, a year and a few factual lines, and a quote in their own words. Editorial look on cream; narration and reflective music. The sample is Grace Hopper, with public-domain photos.",
        "orientation": "landscape", "duration_s": 32,
        "summary": "A real person's portrait, three moments with photos, and a quote.",
        "good_for": ["People and founders", "History", "Tributes"],
        "poster_ms": 2600,
        "guidance": "Write a factual profile of the person in the description. Every name, year, place and number must come from the description; never invent or guess them, and never write a quote the description does not give as the person's own words (leave the quote empty instead). The three moments go in time order, each one specific. Captions say what the picture shows and where it is from. Narration is respectful and plain, in the third person.",
        "slots": slots})

# ------------------------------------------------------------------ field report (16:9), real photographs
def field_report():
    D = ROOT / "field-report"
    DARK, WHITE, SOFT = "#121417", "#ffffff", "#b8bec6"
    ACC = "{{accent_color}}"
    caption_box = {"color": "#0d0f12e6", "padding": 0.5, "radius": 0.1}

    cover = [
        rect("shade", 0, 0, 1, 1, fill="#000000", opacity=0.45, z=-1),
        text("kicker", 0.06, 0.52, 0.2, "{{kicker}}", 0.03, weight=800, align="left", color=DARK, background={"color": ACC, "padding": 0.45, "radius": 0.1},
             enter={"kind": "slide_right", "duration_ms": 500, "ease": "ease_out"}),
        text("headline", 0.06, 0.6, 0.8, "{{headline}}", 0.075, weight=800, align="left", color=WHITE, line_height=1.08, reveal="words", start_ms=300),
        text("dateline", 0.06, 0.86, 0.8, "{{place}} · {{date}}", 0.032, weight=600, align="left", color=WHITE, start_ms=1500,
             reveal="typewriter", typing_cps=30),
    ]
    scenes = [scene("cover", 6000, cover, "narration_intro", image="{{cover_image}}", keyframes=[kf(0, "ease_in_out", scale=1.02), kf(6000, scale=1.12, x=-1)])]

    for i in range(1, 5):
        n = f"{i} / 4"
        if i <= 2:  # an upright picture beside its caption
            layers = [
                rect("bg", 0, 0, 1, 1, fill=DARK, z=-10),
                {"id": "photo", "kind": "image", "src": "{{photo_%d}}" % i, "fit": "cover", "x": 0 if i == 1 else 0.55, "y": 0, "width": 0.45, "height": 1,
                 "z": -2, "enter": {"kind": "slide_right" if i == 1 else "slide_left", "duration_ms": 700, "ease": "ease_out"},
                 "keyframes": [kf(0, "ease_in_out", scale=1.0, y=0), kf(6000, scale=1.06, y=-1)]},
            ]
            tx = 0.51 if i == 1 else 0.06
            layers += [
                text("index", tx, 0.2, 0.2, n, 0.03, weight=800, align="left", color=ACC, enter={"kind": "fade", "duration_ms": 400}),
                text("caption", tx, 0.28, 0.42, "{{caption_%d}}" % i, 0.056, weight=700, align="left", color=WHITE, line_height=1.18, reveal="words", start_ms=300),
                line("rule", tx, 0.78, 0.06, 0, ACC, 0.005, start_ms=1200, enter={"kind": "slide_right", "duration_ms": 500}),
                text("credit", tx, 0.81, 0.42, "Photo: {{photo_credit}}", 0.026, weight=500, align="left", color=SOFT, start_ms=1400,
                     enter={"kind": "fade", "duration_ms": 600}),
            ]
            scenes.append(scene(f"photo-{i}", 6000, layers, f"narration_{i}", transition={"kind": "fade", "duration_ms": 600}))
        else:  # a wide picture with a caption bar, as on the news
            layers = [
                rect("tag", 0.05, 0.765, 0.07, 0.06, fill=ACC, start_ms=300, enter={"kind": "slide_right", "duration_ms": 500}),
                text("index", 0.085, 0.795, 0.07, n, 0.026, anchor="center", height=0.06, weight=800, color=DARK, start_ms=400,
                     enter={"kind": "fade", "duration_ms": 400}),
                text("caption", 0.13, 0.765, 0.7, "{{caption_%d}}" % i, 0.042, weight=700, align="left", color=WHITE, line_height=1.2,
                     background=caption_box, start_ms=500, enter={"kind": "slide_up", "duration_ms": 600, "ease": "ease_out"}),
                text("credit", 0.55, 0.06, 0.4, "Photo: {{photo_credit}}", 0.024, weight=600, align="right", color=WHITE,
                     background={"color": "#00000099", "padding": 0.4, "radius": 0.2}, start_ms=900, enter={"kind": "fade", "duration_ms": 500}),
            ]
            moves = [kf(0, "ease_in_out", scale=1.1, x=-2), kf(6000, scale=1.1, x=2)] if i == 3 else [kf(0, "ease_in_out", scale=1.15), kf(6000, scale=1.03)]
            scenes.append(scene(f"photo-{i}", 6000, layers, f"narration_{i}", image="{{photo_%d}}" % i, keyframes=moves,
                                transition={"kind": "wipe_left" if i == 3 else "fade", "duration_ms": 700}))

    facts = [rect("bg", 0, 0, 1, 1, fill=DARK, z=-10),
             rect("bar", 0.06, 0.14, 0.008, 0.1, fill=ACC, enter={"kind": "slide_down", "duration_ms": 400}),
             text("facts-title", 0.08, 0.14, 0.6, "{{facts_title}}", 0.06, weight=800, align="left", color=WHITE, start_ms=100,
                  enter={"kind": "fade", "duration_ms": 500})]
    for j in range(1, 5):
        y = 0.33 + (j - 1) * 0.15
        start = 500 + (j - 1) * 450
        facts += [
            line(f"line-{j}", 0.08, y - 0.025, 0.84, 0, "#ffffff", 0.0015, opacity=0.2, start_ms=start, enter={"kind": "slide_right", "duration_ms": 500}),
            text(f"label-{j}", 0.08, y, 0.24, "{{fact_%d_label}}" % j, 0.034, weight=700, align="left", color=ACC, start_ms=start,
                 enter={"kind": "fade", "duration_ms": 400}),
            text(f"value-{j}", 0.33, y - 0.008, 0.59, "{{fact_%d_value}}" % j, 0.048, weight=700, align="left", color=WHITE, start_ms=start + 100,
                 enter={"kind": "slide_left", "duration_ms": 500, "ease": "ease_out"}),
        ]
    scenes.append(scene("facts", 6000, facts, "narration_facts", transition={"kind": "slide_up", "duration_ms": 500}))

    closing = [
        rect("shade", 0, 0, 1, 1, fill="#000000", opacity=0.6, z=-1),
        text("closing", 0.5, 0.42, 0.8, "{{closing}}", 0.065, anchor="center", height=0.26, weight=800, color=WHITE, line_height=1.15, reveal="words", start_ms=200),
        text("credit", 0.5, 0.7, 0.8, "Photos: {{photo_credit}}", 0.028, anchor="center", height=0.05, weight=500, color=WHITE, start_ms=1800,
             enter={"kind": "fade", "duration_ms": 700}),
    ]
    scenes.append(scene("closing", 5500, closing, "narration_closing", image="{{cover_image}}",
                        keyframes=[kf(0, "ease_in_out", scale=1.15), kf(5500, scale=1.05)], transition={"kind": "fade", "duration_ms": 800}))

    dump(D / "timeline.json", {"fps": 30, "resolution": {"width": 1920, "height": 1080}, "subtitles": [],
                                "music": {"pick": {"mood": "reflective"}, "volume": 0.25, "fade_in_ms": 800, "fade_out_ms": 2500}, "scenes": scenes})

    caps = ["A volunteer reaches between moored boats to scoop debris from the water",
            "A volunteer shows what his net brought up",
            "Long-handled nets reach the debris floating along the docks",
            "Volunteers pull floating debris from behind an orange boom"]
    lines = ["On the fifteenth of September 2012, volunteers in Honolulu cleared debris from the water.",
             "Working from the docks, they reached between the boats with long nets.",
             "Every net brought something up.",
             "Piece by piece, the floating debris came out of the water.",
             "Further along, a boom held the debris together, so it could be lifted out.",
             "It was part of the International Coastal Cleanup, photographed by NOAA's Marine Debris Program.",
             "Every piece pulled from the water is one less in the ocean."]
    slots = [
        slot("kicker", "Tag", "text", "Field report", "A short tag above the headline.", max=20),
        slot("headline", "Headline", "text", "Volunteers clear debris from the water in Honolulu", "What happened, as a headline.", max=60),
        slot("place", "Place", "text", "Honolulu, Hawaiʻi", "Where it happened.", max=40),
        slot("date", "Date", "text", "15 September 2012", "When it happened.", max=30),
        slot("cover_image", "Cover picture", "image", "assets/cover.jpg", "A wide picture of the scene; shown behind the headline and the ending."),
    ]
    for i in range(1, 5):
        hint = "An upright picture works best: it fills the side of the frame." if i <= 2 else "A wide picture: it fills the frame."
        slots.append(slot(f"photo_{i}", f"Picture {i}", "image", f"assets/photo-{i}.jpg", hint))
    for i in range(1, 5):
        slots.append(slot(f"caption_{i}", f"Caption {i}", "text", caps[i - 1], f"What picture {i} shows. Only what is in the picture.", max=90))
    slots.append(slot("photo_credit", "Photographer", "text", "NOAA Marine Debris Program", "Who took the pictures; shown on every picture.", max=50))
    slots.append(slot("facts_title", "Facts heading", "text", "At a glance", "The heading over the four facts.", max=30))
    facts_ex = [("Date", "15 September 2012"), ("Place", "Honolulu, Hawaiʻi"), ("Part of", "2012 International Coastal Cleanup"), ("Photos", "NOAA Marine Debris Program")]
    for j, (lab, val) in enumerate(facts_ex, 1):
        slots.append(slot(f"fact_{j}_label", f"Fact {j}", "text", lab, "A short label.", max=16))
        slots.append(slot(f"fact_{j}_value", f"Fact {j} value", "text", val, "The fact itself; only what you can check.", max=48))
    slots += [
        slot("closing", "Closing line", "text", "Every piece pulled from the water is one less in the ocean.", "The last words on screen.", max=70),
        slot("accent_color", "Accent color", "color", "#ff5555", "Tags, numbers and lines. Bright enough to read on near-black; dark text sits on it."),
        slot("narration_intro", "Voice: opening", "text", lines[0], "Spoken over the headline: what, where, when.", max=160, spoken=True),
    ]
    for i in range(1, 5):
        slots.append(slot(f"narration_{i}", f"Voice: picture {i}", "text", lines[i], f"Spoken over picture {i}.", max=150, spoken=True))
    slots.append(slot("narration_facts", "Voice: facts", "text", lines[5], "Spoken over the facts.", max=150, spoken=True))
    slots.append(slot("narration_closing", "Voice: closing", "text", lines[6], "Spoken over the closing line.", max=120, spoken=True))
    dump(D / "template.json", {"schema": "vimmer-template/1", "id": "field-report", "name": "Field report",
        "description": "A 41-second report from a real event in real photographs: a headline over the scene with place and date, four pictures with factual captions and a photo credit (two upright beside their caption, two wide with a news-style caption bar), four facts at a glance, and a closing line. Dark documentary look; narration and reflective music. The sample is the 2012 International Coastal Cleanup in Honolulu, in public-domain photos by NOAA.",
        "orientation": "landscape", "duration_s": 41,
        "summary": "A real event in four photos, with captions, credits and the facts.",
        "good_for": ["Event recaps", "Community projects", "Reportage"],
        "poster_ms": 2700,
        "guidance": "Write a factual report from the description. Captions say only what the description says each picture shows; never add people, numbers, names or outcomes it does not give. Dates, places and the photographer's name come from the description exactly; if one is missing, leave that field empty. The four facts are short label and value pairs anyone could check. Narration is calm and specific, like a radio report, and does not repeat the captions word for word.",
        "slots": slots})

# ------------------------------------------------------------------ testimonials (9:16), real photographs
def testimonials():
    D = ROOT / "testimonials"
    CREAM, INK, SOFT, WHITE = "#f7f1e8", "#1f1a17", "#6b6058", "#ffffff"
    ACC = "{{accent_color}}"
    W = 1080 / 1920

    def stars(y, start, size=0.09):
        out = []
        for k in range(5):
            x = 0.5 + (k - 2) * (size + 0.02)
            out.append({"id": f"star-{k}", "kind": "icon", "src": "assets/icons/star.svg", "color": ACC, "x": x, "y": y, "width": size, "height": size * W,
                        "anchor": "center", "start_ms": start + k * 120, "enter": {"kind": "pop", "duration_ms": 450, "ease": "elastic_out"}})
        return out

    intro = [
        rect("shade", 0, 0, 1, 1, fill="#140f0c", opacity=0.62, z=-1),
        text("brand", 0.5, 0.3, 0.84, "{{brand}}", 0.03, anchor="center", height=0.05, weight=800, color=WHITE,
             enter={"kind": "fade", "duration_ms": 500}),
        text("headline", 0.5, 0.45, 0.84, "{{headline}}", 0.07, anchor="center", height=0.2, weight=900, color=WHITE, line_height=1.08, reveal="words", start_ms=300),
    ] + stars(0.6, 1200)
    scenes = [scene("intro", 4500, intro, "narration_intro", image="{{background_image}}",
                    keyframes=[kf(0, "ease_in_out", scale=1.05), kf(4500, scale=1.15)],
                    sfx=[{"src": "assets/sfx/pop.wav", "at_ms": 1200, "volume": 0.4}])]

    for i in range(1, 4):
        layers = [rect("bg", 0, 0, 1, 1, fill=CREAM, z=-10)]
        for j in range(1, 4):
            seg = rect(f"seg-{j}", 0.08 + (j - 1) * 0.29, 0.045, 0.26, 0.005, corner_radius=0.0025, fill=ACC if j == i else ("#cfc5b8" if j > i else INK))
            if j == i:
                seg["keyframes"] = [kf(0, "back_out", scale=0.4), kf(500, scale=1.0)]
            layers.append(seg)
        d = 0.48  # the photo's diameter, in widths
        layers += [
            ellipse("ring", 0.5, 0.2, d + 0.04, (d + 0.04) * W, stroke=ACC, stroke_width=0.004, start_ms=200,
                    enter={"kind": "pop", "duration_ms": 600, "ease": "back_out"},
                    keyframes=[kf(200, "ease_in_out", rotation=0, scale=1.0), kf(6000, rotation=20, scale=1.03)]),
            {"id": "photo", "kind": "image", "src": "{{photo_%d}}" % i, "fit": "cover", "x": 0.5, "y": 0.2, "width": d, "height": d * W, "anchor": "center",
             "corner_radius": d * W / 2, "enter": {"kind": "pop", "duration_ms": 600, "ease": "back_out"},
             "keyframes": [kf(0, "ease_in_out", scale=1.0), kf(6000, scale=1.04)]},
            text("mark", 0.08, 0.35, 0.2, "\u201c", 0.12, weight=900, align="left", color=ACC, start_ms=300, enter={"kind": "pop", "duration_ms": 500}),
            text("quote", 0.08, 0.41, 0.84, "{{quote_%d}}" % i, 0.042, height=0.29, weight=700, align="left", color=INK, line_height=1.3, reveal="words", start_ms=500),
            line("rule", 0.08, 0.72, 0.12, 0, ACC, 0.005, start_ms=1500, enter={"kind": "slide_right", "duration_ms": 500}),
            text("name", 0.08, 0.74, 0.6, "{{name_%d}}" % i, 0.036, weight=800, align="left", color=INK, start_ms=1600, enter={"kind": "slide_up", "duration_ms": 500}),
            text("detail", 0.08, 0.785, 0.6, "{{detail_%d}}" % i, 0.028, weight=500, align="left", color=SOFT, start_ms=1750, enter={"kind": "slide_up", "duration_ms": 500}),
            {"id": "rating", "kind": "counter", "x": 0.56, "y": 0.735, "width": 0.26, "from": 0, "to": "{{rating_%d}}" % i, "decimals": 1, "suffix": "",
             "duration_ms": 1000, "ease": "ease_out", "font_size": 0.05, "weight": 900, "align": "right", "color": ACC, "start_ms": 1800},
            {"id": "star", "kind": "icon", "src": "assets/icons/star.svg", "color": ACC, "x": 0.88, "y": 0.757, "width": 0.07, "height": 0.07 * W,
             "anchor": "center", "start_ms": 2600, "enter": {"kind": "pop", "duration_ms": 500, "ease": "elastic_out"}},
            line("foot-rule", 0.08, 0.89, 0.84, 0, INK, 0.0015, opacity=0.2),
            text("brand", 0.08, 0.91, 0.84, "{{brand}}", 0.026, weight=700, align="left", color=SOFT),
        ]
        scenes.append(scene(f"customer-{i}", 6000, layers, f"narration_{i}", transition={"kind": "slide_left", "duration_ms": 500},
                            sfx=[{"src": "assets/sfx/ding.wav", "on": {"layer": "star", "event": "enter"}, "volume": 0.4}]))

    outro = [
        rect("shade", 0, 0, 1, 1, fill="#140f0c", opacity=0.66, z=-1),
        text("closing", 0.5, 0.38, 0.84, "{{closing}}", 0.062, anchor="center", height=0.2, weight=900, color=WHITE, line_height=1.1, reveal="words", start_ms=200),
        rect("button", 0.5, 0.55, 0.7, 0.08, anchor="center", fill=ACC, corner_radius=0.04, start_ms=900,
             enter={"kind": "pop", "duration_ms": 600, "ease": "back_out"}, keyframes=pulse(1600)),
        text("cta", 0.5, 0.55, 0.66, "{{cta}}", 0.036, anchor="center", height=0.08, weight=900, color=WHITE, start_ms=1000,
             enter={"kind": "pop", "duration_ms": 500}, keyframes=pulse(1600)),
        text("link", 0.5, 0.65, 0.84, "{{link}}", 0.03, anchor="center", height=0.05, weight=600, color="#e7e0d8", start_ms=1500, reveal="typewriter", typing_cps=26),
    ]
    scenes.append(scene("outro", 5000, outro, "narration_outro", image="{{background_image}}",
                        keyframes=[kf(0, "ease_in_out", scale=1.15), kf(5000, scale=1.05)], transition={"kind": "slide_up", "duration_ms": 500}))

    dump(D / "timeline.json", {"fps": 30, "resolution": {"width": 1080, "height": 1920}, "subtitles": [],
                                "music": {"pick": {"mood": "warm"}, "volume": 0.3, "fade_in_ms": 400, "fade_out_ms": 1500}, "scenes": scenes})

    people = [("The oat latte is worth the walk across town. Every single morning.", "Ana R.", "Comes in before work", 5),
              ("They remember my order and my dog's name. That is why I keep coming back.", "Tom K.", "A regular since 2019", 4.8),
              ("Quiet corner, good wifi, better coffee. My favorite place to write.", "Lea M.", "Writes here on Fridays", 4.9)]
    lines = ["Here is what our regulars say about Corner Cup.",
             "Ana says the oat latte is worth the walk across town.",
             "Tom keeps coming back because we remember his order, and his dog's name.",
             "And for Lea, it is the best quiet corner to write in.",
             "Come and find your corner. We will save you a seat."]
    slots = [
        slot("brand", "Name", "text", "Corner Cup Coffee", "Your business or product.", max=28),
        slot("headline", "Headline", "text", "What our regulars say", "The opening line.", max=40),
        slot("background_image", "Background picture", "image", "assets/background.jpg", "Your place or product; shown dimmed behind the opening and the ending. An upright picture works best."),
    ]
    for i, (q, n, dtl, r) in enumerate(people, 1):
        slots += [
            slot(f"photo_{i}", f"Customer {i}: photo", "image", f"assets/customer-{i}.jpg", "Shown in a circle. Use a photo the customer agreed to, or one that does not show a face."),
            slot(f"quote_{i}", f"Customer {i}: what they said", "text", q, "Their real words, shortened if needed but not changed in meaning.", max=100),
            slot(f"name_{i}", f"Customer {i}: name", "text", n, "As they agreed to be named (a first name and an initial is enough).", max=30),
            slot(f"detail_{i}", f"Customer {i}: who", "text", dtl, "A few words about them.", max=40, required=False),
            slot(f"rating_{i}", f"Customer {i}: rating", "number", r, "Their rating out of 5.", min=0, max=5),
        ]
    slots += [
        slot("closing", "Closing line", "text", "Come and find your corner", "The last words on screen.", max=40),
        slot("cta", "Call to action", "text", "Visit us today", "What to do next, as a button label.", max=22),
        slot("link", "Where", "text", "cornercup.example", "A web address or an address.", max=36, required=False),
        slot("accent_color", "Accent color", "color", "#b4471c", "Stars, ratings, lines and the button. Dark enough for white text on it."),
        slot("narration_intro", "Voice: opening", "text", lines[0], "Spoken over the opening.", max=120, spoken=True),
    ]
    for i in range(1, 4):
        slots.append(slot(f"narration_{i}", f"Voice: customer {i}", "text", lines[i], f"Spoken over customer {i}: what they said, in the third person.", max=140, spoken=True))
    slots.append(slot("narration_outro", "Voice: closing", "text", lines[4], "Spoken over the ending.", max=120, spoken=True))
    dump(D / "template.json", {"schema": "vimmer-template/1", "id": "testimonials", "name": "Testimonials",
        "description": "A 27-second vertical video of three customer reviews: an opening over your own photo with five stars, then one customer per screen with a round photo, their words, their name and a rating that counts up, and an ending with a button. Warm and simple; narration and warm music. The sample is a made-up café: the names and words are invented and the CC0 photos show no faces.",
        "orientation": "portrait", "duration_s": 27,
        "summary": "Three customers' words, photos and ratings, for vertical feeds.",
        "good_for": ["Shops and cafés", "Services", "Courses"],
        "poster_ms": 7200,
        "guidance": "Use only reviews the description quotes or clearly gives, with the names and ratings it gives; never invent a review, a name or a rating, and leave those fields empty when they are missing. Shorten a review only by cutting words, keeping its meaning. Narration retells each review in the third person and names the customer as the description does. No superlatives the reviews do not contain.",
        "slots": slots})

photo_story()
tips_list()
by_the_numbers()
event_invite()
before_after()
profile()
field_report()
testimonials()
