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

photo_story()
tips_list()
