"""Writes the scene library: scene-templates/<id>/ (scene-template.json, landscape.json, portrait.json, assets).

Each scene template is one ready-made scene that "+ Scene" in the editor inserts into the video being
edited (vimmer-storyboard `scene_template`). Most are generalized from the scenes of the three video
templates (product-intro, photo-story, tips-list); the rest are what a library needs besides.

Colors are not written in: a scene names `{{look.bg}}`, `{{look.ink}}`, `{{look.soft}}`, `{{look.faint}}`,
`{{look.surface}}`, `{{look.edge}}`, `{{look.on_accent}}`, `{{look.accent_text}}` / `{{look.accent_big}}` (the
accent where text in it reads) and the `{{accent_color}}` slot, and they are chosen
when the scene is inserted so it matches its neighbours. Fonts are never named (headings say
"font": "heading"). Each scene has a version per format it supports, with its own layout.

Edit this file and run it again rather than editing the JSON by hand:

    python3 scripts/templates/write_scene_templates.py

then make the pictures and previews (from rust-core/, with the release CLI built):

    vimmer scene-template previews -- --tts say
"""
import json, shutil
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
ROOT = REPO / "scene-templates"
L, P = "landscape", "portrait"
SQ_L = 1920 / 1080   # landscape: a square box of width w is w * SQ_L tall (in frame heights)
SQ_P = 1080 / 1920   # portrait: a square box of width w is w * SQ_P tall

BG, INK, SOFT, FAINT, SURF, EDGE, ON_ACC = ("{{look.bg}}", "{{look.ink}}", "{{look.soft}}", "{{look.faint}}",
                                            "{{look.surface}}", "{{look.edge}}", "{{look.on_accent}}")
ACC = "{{accent_color}}"
# The accent for text: itself where it reads on the background, else lightened or darkened until it does.
ACC_T, ACC_B = "{{look.accent_text}}", "{{look.accent_big}}"
STAR, CHECK, ARROW = "assets/icons/star.svg", "assets/icons/check-circle.svg", "assets/icons/arrow-right.svg"
POP, CLICK, DING, WHOOSH = "assets/sfx/pop.wav", "assets/sfx/click.wav", "assets/sfx/ding.wav", "assets/sfx/whoosh.wav"


def dump(path, obj):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(obj, indent=2, ensure_ascii=False) + "\n")


def kf(at, ease=None, **v):
    k = {"at_ms": at, **v}
    if ease:
        k["ease"] = ease
    return k


def text(id_, x, y, w, t, size, color=INK, **o):
    return {"id": id_, "kind": "text", "x": x, "y": y, "width": w, "text": t, "font_size": size, "color": color, **o}


def head(id_, x, y, w, t, size, color=INK, **o):
    """A headline: the brand's heading font."""
    return text(id_, x, y, w, t, size, color, font="heading", **o)


def rect(id_, x, y, w, h, **o):
    return {"id": id_, "kind": "shape", "x": x, "y": y, "width": w, "height": h, **o}


def line(id_, x, y, w, color=ACC, sw=0.006, **o):
    return {"id": id_, "kind": "shape", "shape": "line", "x": x, "y": y, "width": w, "height": 0, "stroke": color, "stroke_width": sw, **o}


def ellipse(id_, x, y, w, h, **o):
    return {"id": id_, "kind": "shape", "shape": "ellipse", "x": x, "y": y, "width": w, "height": h, "anchor": "center", **o}


def icon(id_, src, x, y, w, h, color, **o):
    return {"id": id_, "kind": "icon", "src": src, "color": color, "x": x, "y": y, "width": w, "height": h, "anchor": "center", **o}


def image(id_, src, x, y, w, h, **o):
    return {"id": id_, "kind": "image", "src": src, "fit": "cover", "x": x, "y": y, "width": w, "height": h, **o}


def enter(kind, ms=500, ease=None):
    e = {"kind": kind, "duration_ms": ms}
    if ease:
        e["ease"] = ease
    return e


def scene(id_, ms, layers, image=None, keyframes=None, transition=None, sfx=None):
    s = {"id": id_, "duration_ms": ms, "text": None, "highlights": [], "image": image, "motion": "static", "audio": None,
         "narration": {"voice": None, "text": "{{narration}}"}}
    if transition:
        s["transition_in"] = transition
    if keyframes:
        s["keyframes"] = keyframes
    if sfx:
        s["sfx"] = sfx
    s["layers"] = layers
    return s


def slot(id_, label, kind, example, hint, **o):
    s = {"id": id_, "label": label, "kind": kind}
    if "max" in o:
        s["max"] = o.pop("max")
    s["example"] = example
    s["hint"] = hint
    s.update(o)
    return s


def accent(example, hint="Lines, numbers and highlights. Left empty: the video's own accent."):
    return slot("accent_color", "Accent color", "color", example, hint)


def voice(hint="Spoken over this scene. Left empty: no narration."):
    return slot("narration", "Spoken line", "text", "", hint, max=200, required=False, spoken=True)


def background(ms, glow_at=(0.18, 0.25), size=(0.7, 0.9), opacity=0.2):
    """The product-intro backdrop: the look's background and a slowly breathing accent glow."""
    x, y = glow_at
    return [rect("bg", 0, 0, 1, 1, fill=BG, z=-10),
            ellipse("glow", x, y, size[0], size[1], z=-9, fill=ACC, opacity=opacity,
                    keyframes=[kf(0, "ease_in_out", scale=0.9, x=-3, y=0), kf(ms // 2, "ease_in_out", scale=1.12, x=3, y=2), kf(ms, scale=0.95, x=0, y=-1)])]


PHOTOS = REPO / "templates" / "photo-story" / "assets"
HERO = REPO / "templates" / "product-intro" / "assets" / "hero.jpg"
# The same drawings at 3200x1800, for scenes that fill a 9:16 frame (scene-library/draw_large_placeholders.py).
LARGE = Path(__file__).resolve().parent / "scene-library"

LIBRARY = []


def template(id_, name, category, look, summary, description, slots, scenes, files=None, poster_ms=None, credits=None):
    LIBRARY.append(dict(id=id_, name=name, category=category, look=look, summary=summary, description=description,
                        slots=slots, scenes=scenes, files=files or {}, poster_ms=poster_ms, credits=credits))


def own(id_, name):
    return f"assets/scene-library/{id_}/{name}"


# ====================================================================== Titles

def opening_title():
    i = "opening-title"
    ms = 5000
    hero = own(i, "hero.jpg")

    def build(fmt):
        if fmt == L:
            pic = dict(x=0.74, y=0.5, w=0.42, h=0.62)
            name = head("title", 0.07, 0.3, 0.44, "{{title}}", 0.1, weight=800, align="left", line_height=1.05,
                        enter=enter("slide_up", 600, "back_out"))
            rule_ = line("rule", 0.07, 0.57, 0.22, sw=0.008, start_ms=500, enter=enter("slide_right"))
            tag = text("tagline", 0.07, 0.61, 0.44, "{{tagline}}", 0.046, SOFT, weight=500, align="left",
                       reveal="typewriter", typing_cps=22, cursor=True, start_ms=800)
            fr = (0.45, 0.67)
        else:
            pic = dict(x=0.5, y=0.29, w=0.84, h=0.34)
            name = head("title", 0.08, 0.53, 0.84, "{{title}}", 0.068, weight=800, align="left", line_height=1.05,
                        enter=enter("slide_up", 600, "back_out"))
            rule_ = line("rule", 0.08, 0.705, 0.3, sw=0.006, start_ms=500, enter=enter("slide_right"))
            tag = text("tagline", 0.08, 0.725, 0.84, "{{tagline}}", 0.034, SOFT, weight=500, align="left",
                       reveal="typewriter", typing_cps=22, cursor=True, start_ms=800)
            fr = (0.9, 0.37)
        layers = background(ms) + [
            image("hero", "{{image}}", pic["x"], pic["y"], pic["w"], pic["h"], anchor="center", corner_radius=0.03, z=-1,
                  enter=enter("slide_left", 700, "back_out"),
                  keyframes=[kf(0, "ease_out", scale=1.12, rotation=3), kf(1800, "ease_in_out", scale=1.0, rotation=0), kf(ms, scale=1.05, rotation=-1.5)]),
            rect("frame", pic["x"], pic["y"], fr[0], fr[1], anchor="center", z=-2, stroke=ACC, stroke_width=0.004, corner_radius=0.035,
                 start_ms=500, enter=enter("fade", 600), keyframes=[kf(500, "ease_in_out", rotation=-4, scale=0.96), kf(ms, rotation=3, scale=1.03)]),
            name, rule_, tag,
        ]
        return scene(i, ms, layers, sfx=[{"src": WHOOSH, "on": {"layer": "hero", "event": "enter"}, "volume": 0.6}])

    template(i, "Opening title", "Titles", "dark", "A name with a framed picture and a typed-out tagline.",
             "Opens a video: a big name that slides up, an accent rule, a tagline typed out beside (16:9) or under (9:16) a picture in a tilted accent frame, on a softly glowing background.",
             [slot("title", "Title", "text", "Acme Notes", "The name or the subject, in a few words.", max=24),
              slot("tagline", "Tagline", "text", "Notes that organize themselves", "One line: what it is or what it promises.", max=48),
              slot("image", "Picture", "image", hero, "A product shot, a screenshot or a photo."),
              accent("#6366f1"), voice()],
             {L: build(L), P: build(P)}, {hero: HERO}, poster_ms=2600)


def photo_title():
    i = "photo-title"
    ms = 5000
    PAPER = "#f6f1e7"

    def prints(fmt):
        out = []
        if fmt == L:
            spots = [("print-a", "photo_1", 0.62, 0.46, -7, 200, -1.2), ("print-b", "photo_2", 0.83, 0.52, 6, 500, 1.2), ("print-c", "photo_3", 0.72, 0.56, -1.5, 800, 0.6)]
            fw, fh, pw, ph, dy = 0.27, 0.40, 0.245, 0.30, -0.025
        else:
            spots = [("print-a", "photo_1", 0.33, 0.24, -7, 200, -1.2), ("print-b", "photo_2", 0.67, 0.28, 6, 500, 1.2), ("print-c", "photo_3", 0.5, 0.33, -1.5, 800, 0.6)]
            fw, fh, pw, ph, dy = 0.52, 0.24, 0.47, 0.18, -0.014
        for id_, photo, x, y, rot, start, drift in spots:
            moves = [kf(start, "ease_in_out", x=0, y=0, rotation=0), kf(ms, x=drift, y=-1, rotation=drift * 0.6)]
            out.append(rect(id_ + "-frame", x, y, fw, fh, anchor="center", rotation=rot, fill=PAPER, stroke=EDGE, stroke_width=0.0015, corner_radius=0.004, start_ms=start,
                            enter=enter("slide_up", 700, "back_out"), keyframes=moves))
            out.append(image(id_, "{{%s}}" % photo, x, y + dy, pw, ph, anchor="center", rotation=rot, start_ms=start,
                             enter=enter("slide_up", 700, "back_out"), keyframes=moves))
        return out

    def build(fmt):
        layers = [rect("bg", 0, 0, 1, 1, fill=BG, z=-10)]
        if fmt == L:
            layers.append(rect("table", 0.5, 0, 0.5, 1, fill=SURF, z=-9))
        else:
            layers.append(rect("table", 0, 0, 1, 0.47, fill=SURF, z=-9))
        layers += prints(fmt)
        if fmt == L:
            layers += [text("kicker", 0.07, 0.30, 0.42, "{{kicker}}", 0.032, ACC_T, weight=600, align="left", start_ms=300, enter=enter("fade", 600)),
                       head("title", 0.07, 0.37, 0.42, "{{title}}", 0.085, weight=800, align="left", line_height=1.08, reveal="words", start_ms=500),
                       line("rule", 0.07, 0.68, 0.12, start_ms=1300, enter=enter("slide_right", 600, "ease_out"))]
        else:
            layers += [text("kicker", 0.08, 0.54, 0.84, "{{kicker}}", 0.028, ACC_T, weight=600, align="left", start_ms=300, enter=enter("fade", 600)),
                       head("title", 0.08, 0.58, 0.84, "{{title}}", 0.062, weight=800, align="left", line_height=1.08, reveal="words", start_ms=500),
                       line("rule", 0.08, 0.81, 0.22, start_ms=1300, enter=enter("slide_right", 600, "ease_out"))]
        return scene(i, ms, layers)

    files = {own(i, f"photo-{n}.jpg"): PHOTOS / f"photo-{n}.jpg" for n in (1, 2, 3)}
    template(i, "Title over prints", "Titles", "dark", "A title beside a stack of three photo prints.",
             "A story's title: three pictures land as paper prints on a table and drift slowly, beside (16:9) or above (9:16) a short line, the title revealed word by word and an accent rule.",
             [slot("title", "Title", "text", "A weekend up north", "What the story is, in a few words.", max=40),
              slot("kicker", "Line above", "text", "Three days, five places", "The place, the date or who.", max=40, required=False),
              slot("photo_1", "Picture 1", "image", own(i, "photo-1.jpg"), "Cropped to fill the print."),
              slot("photo_2", "Picture 2", "image", own(i, "photo-2.jpg"), "Cropped to fill the print."),
              slot("photo_3", "Picture 3", "image", own(i, "photo-3.jpg"), "On top of the stack."),
              accent("#f4a261"), voice()],
             {L: build(L), P: build(P)}, files, poster_ms=3600)


def count_title():
    i = "count-title"
    ms = 4500

    def build(fmt):
        blob_w = 0.56 if fmt == P else 0.4
        layers = [rect("bg", 0, 0, 1, 1, fill=BG, z=-10),
                  ellipse("blob", 0.7, 0.24 if fmt == P else 0.3, blob_w, blob_w * (SQ_P if fmt == P else SQ_L), z=-9, fill=ACC, opacity=0.14,
                          keyframes=[kf(0, "ease_in_out", scale=0.9, x=0, y=0), kf(ms // 2, "ease_in_out", scale=1.06, x=-2, y=1), kf(ms, scale=0.98, x=0, y=0)])]
        pulse = [kf(900, "back_out", scale=1.0), kf(1200, "ease_in_out", scale=1.1), kf(1600, scale=1.0)]
        if fmt == P:
            layers += [{"id": "count", "kind": "counter", "x": 0.08, "y": 0.2, "width": 0.6, "from": 0, "to": "{{count}}", "duration_ms": 900, "ease": "ease_out",
                        "font_size": 0.22, "weight": 900, "align": "left", "color": ACC_B, "font": "heading", "keyframes": pulse},
                       line("underline", 0.08, 0.435, 0.3, sw=0.007, start_ms=1800, enter=enter("slide_right", 600, "back_out")),
                       text("kicker", 0.08, 0.46, 0.84, "{{kicker}}", 0.036, SOFT, weight=700, align="left", start_ms=500, enter=enter("slide_up", 500, "ease_out")),
                       head("title", 0.08, 0.5, 0.84, "{{title}}", 0.07, weight=900, align="left", line_height=1.08, reveal="words", start_ms=800)]
        else:
            layers += [{"id": "count", "kind": "counter", "x": 0.07, "y": 0.24, "width": 0.3, "from": 0, "to": "{{count}}", "duration_ms": 900, "ease": "ease_out",
                        "font_size": 0.4, "weight": 900, "align": "left", "color": ACC_B, "font": "heading", "keyframes": pulse},
                       line("underline", 0.4, 0.33, 0.16, sw=0.008, start_ms=1800, enter=enter("slide_right", 600, "back_out")),
                       text("kicker", 0.4, 0.36, 0.53, "{{kicker}}", 0.04, SOFT, weight=700, align="left", start_ms=500, enter=enter("slide_up", 500, "ease_out")),
                       head("title", 0.4, 0.43, 0.53, "{{title}}", 0.085, weight=900, align="left", line_height=1.08, reveal="words", start_ms=800)]
        return scene(i, ms, layers, sfx=[{"src": POP, "at_ms": 900, "volume": 0.5}])

    template(i, "List title", "Titles", "light", "A big number that counts up, then the list's title.",
             "Opens a list: a large number counts up and pops, a short line says what kind of list it is and the title comes in word by word, over a soft accent blob.",
             [slot("count", "How many", "number", 5, "How many points the list has.", min=1, max=99),
              slot("kicker", "Line above the title", "text", "things to know about", "Reads on from the number.", max=30),
              slot("title", "Title", "text", "Making better coffee at home", "What the list is about.", max=40),
              accent("#d9381e"), voice()],
             {L: build(L), P: build(P)}, poster_ms=2600)


def chapter():
    i = "chapter"
    ms = 4000

    def build(fmt):
        big = fmt == L
        layers = [rect("bg", 0, 0, 1, 1, fill=BG, z=-10),
                  line("hair-top", 0, 0.3 if big else 0.36, 1, EDGE, 0.002, keyframes=[kf(0, "ease_out", x=-60), kf(1200, x=0)]),
                  line("hair-bottom", 0, 0.7 if big else 0.64, 1, EDGE, 0.002, keyframes=[kf(0, "ease_out", x=60), kf(1200, x=0)]),
                  text("label", 0.5, 0.39 if big else 0.42, 0.8, "{{label}}", 0.036 if big else 0.03, ACC_T, anchor="center", weight=700, start_ms=200,
                       enter=enter("fade", 500)),
                  head("title", 0.5, 0.51 if big else 0.5, 0.8 if big else 0.86, "{{title}}", 0.09 if big else 0.06, anchor="center", weight=800, line_height=1.08,
                       reveal="words", start_ms=500),
                  line("rule", 0.45 if big else 0.4, 0.62 if big else 0.58, 0.1 if big else 0.2, sw=0.006, start_ms=1300,
                       enter=enter("pop", 500, "back_out"))]
        return scene(i, ms, layers, transition={"kind": "fade", "duration_ms": 500})

    template(i, "Chapter divider", "Titles", "dark", "Marks a new part: a label and a title between two lines.",
             "Separates the parts of a longer video: two hairlines sweep in, a small label (Part 2, Chapter 3) and the part's title appear in the middle, with an accent mark under them.",
             [slot("label", "Label", "text", "Part 2", "Which part this is. Left empty: the title alone.", max=20, required=False),
              slot("title", "Title", "text", "Getting started", "What this part is about.", max=36),
              accent("#6366f1"), voice()],
             {L: build(L), P: build(P)}, poster_ms=2400)


# ====================================================================== Text

def statement():
    i = "statement"
    ms = 5000

    def build(fmt):
        big = fmt == L
        layers = background(ms) + [
            text("label", 0.5, 0.2 if big else 0.3, 0.6 if big else 0.84, "{{label}}", 0.03 if big else 0.026, SOFT, anchor="center", weight=700, enter=enter("fade", 400)),
            head("line", 0.5, 0.46 if big else 0.46, 0.76 if big else 0.84, "{{statement}}", 0.075 if big else 0.055, anchor="center", weight=700, line_height=1.15,
                 reveal="words", start_ms=300),
            line("mark", 0.34 if big else 0.3, 0.72 if big else 0.63, 0.32 if big else 0.4, "#ef4444", 0.008, start_ms=1800, enter=enter("slide_right", 450),
                 keyframes=[kf(1800, "elastic_out", scale=0.6), kf(2800, scale=1.0)]),
        ]
        return scene(i, ms, layers, transition={"kind": "fade", "duration_ms": 500})

    template(i, "Problem statement", "Text", "dark", "One sentence that names the problem, underlined in red.",
             "States the problem a video answers: a small heading, one sentence revealed word by word in the middle of the screen, and a red line drawn under it.",
             [slot("label", "Heading", "text", "THE PROBLEM", "Two or three words above the sentence.", max=20),
              slot("statement", "Sentence", "text", "Your notes are everywhere, and never where you need them", "The pain, as one short sentence.", max=80),
              accent("#6366f1"), voice()],
             {L: build(L), P: build(P)}, poster_ms=3200)


def quote():
    i = "quote"
    ms = 6000

    def build(fmt):
        if fmt == L:
            g = dict(mx=0.08, my=0.1, ms_=0.32, qx=0.16, qy=0.3, qw=0.7, qs=0.056, ry=0.68, ay=0.71, ry2=0.765, a_s=0.036, r_s=0.028)
        else:
            g = dict(mx=0.07, my=0.15, ms_=0.18, qx=0.08, qy=0.29, qw=0.84, qs=0.04, ry=0.65, ay=0.67, ry2=0.705, a_s=0.03, r_s=0.024)
        layers = background(ms, glow_at=(0.85, 0.8) if fmt == L else (0.8, 0.85), opacity=0.14) + [
            head("mark", g["mx"], g["my"], 0.2, "“", g["ms_"], ACC_B, weight=400, align="left", line_height=1.0, enter=enter("pop", 600, "back_out")),
            text("quote", g["qx"], g["qy"], g["qw"], "{{quote}}", g["qs"], weight=600, align="left", line_height=1.28, reveal="words", start_ms=400),
            line("rule", g["qx"], g["ry"], 0.06 if fmt == L else 0.12, sw=0.005, start_ms=1800, enter=enter("slide_right", 500)),
            text("author", g["qx"], g["ay"], g["qw"], "{{author}}", g["a_s"], weight=700, align="left", start_ms=2000, enter=enter("slide_up", 500)),
            text("role", g["qx"], g["ry2"], g["qw"], "{{role}}", g["r_s"], SOFT, weight=500, align="left", start_ms=2300, enter=enter("fade", 500)),
        ]
        return scene(i, ms, layers, transition={"kind": "fade", "duration_ms": 500})

    template(i, "Quote", "Text", "dark", "A quotation revealed word by word, with who said it.",
             "A large accent quotation mark, the quote revealed word by word, then an accent rule with the name of who said it and a line about them.",
             [slot("quote", "Quote", "text", "It is the first tool that made our whole team faster, not just me.", "The words, without quotation marks.", max=120),
              slot("author", "Who said it", "text", "Maya Lindqvist", "A name.", max=40),
              slot("role", "About them", "text", "Head of design, Northwind", "Their role, or where it was said.", max=50, required=False),
              accent("#6366f1"), voice()],
             {L: build(L), P: build(P)}, poster_ms=4500)


def comparison():
    i = "comparison"
    ms = 6000

    def column(side, x, y, w, h, title_size, body_size, delay, pad):
        accent_side = side == "right"
        return [
            rect(f"{side}-panel", x, y, w, h, z=-1, fill=SURF, stroke=ACC if accent_side else EDGE, stroke_width=0.003 if accent_side else 0.002,
                 corner_radius=0.025, start_ms=delay, enter=enter("slide_up", 600, "back_out")),
            icon(f"{side}-icon", CHECK if accent_side else ARROW, x + pad + 0.02, y + pad + 0.03, 0.035 if h > 0.4 else 0.06,
                 (0.035 * SQ_L) if h > 0.4 else (0.06 * SQ_P), ACC if accent_side else FAINT, start_ms=delay + 300, enter=enter("pop", 500, "elastic_out")),
            head(f"{side}-title", x + pad + 0.06 if h > 0.4 else x + pad + 0.1, y + pad, w - 2 * pad - 0.06, "{{%s_title}}" % side, title_size,
                 ACC_T if accent_side else SOFT, weight=800, align="left", start_ms=delay + 300, enter=enter("fade", 400)),
            text(f"{side}-body", x + pad, y + pad + title_size * 1.9, w - 2 * pad, "{{%s_body}}" % side, body_size, INK if accent_side else SOFT,
                 weight=500, align="left", line_height=1.35, start_ms=delay + 600, enter=enter("slide_up", 500)),
        ]

    def build(fmt):
        layers = [rect("bg", 0, 0, 1, 1, fill=BG, z=-10)]
        if fmt == L:
            layers.append(head("title", 0.5, 0.12, 0.84, "{{title}}", 0.055, anchor="center", weight=800, enter=enter("fade", 500)))
            layers += column("left", 0.06, 0.26, 0.42, 0.5, 0.05, 0.042, 300, 0.04)
            layers += column("right", 0.52, 0.26, 0.42, 0.5, 0.05, 0.042, 1100, 0.04)
        else:
            layers.append(head("title", 0.5, 0.11, 0.84, "{{title}}", 0.042, anchor="center", weight=800, enter=enter("fade", 500)))
            layers += column("left", 0.06, 0.18, 0.88, 0.3, 0.036, 0.032, 300, 0.05)
            layers += column("right", 0.06, 0.52, 0.88, 0.3, 0.036, 0.032, 1100, 0.05)
        return scene(i, ms, layers, transition={"kind": "fade", "duration_ms": 500},
                     sfx=[{"src": POP, "on": {"layer": "right-icon", "event": "enter"}, "volume": 0.5}])

    template(i, "Before and after", "Text", "light", "Two cards side by side: how it was, and how it is.",
             "Compares two things: a quiet card for the first (before, them, the old way) and an accented card with a check for the second (after, us, the new way), side by side in 16:9 and one above the other in 9:16.",
             [slot("title", "Title", "text", "What changes", "Above both cards.", max=36, required=False),
              slot("left_title", "First heading", "text", "Before", "The old way, in a word or two.", max=20),
              slot("left_body", "First text", "text", "Notes in five apps, and an hour a week spent looking for them.", "One or two short sentences.", max=90),
              slot("right_title", "Second heading", "text", "After", "The new way, in a word or two.", max=20),
              slot("right_body", "Second text", "text", "One place that files every note by itself, and finds it in seconds.", "One or two short sentences.", max=90),
              accent("#d9381e"), voice()],
             {L: build(L), P: build(P)}, poster_ms=4000)


# ====================================================================== Lists and steps

def feature(side):
    """product-intro's feature scene: a numbered panel with a big icon in a turning halo (16:9 only)."""
    i = f"feature-{side}"
    ms = 5000
    px, hx = (0.07, 0.78) if side == "left" else (0.47, 0.22)
    src = STAR if side == "left" else CHECK
    layers = background(ms) + [
        rect("panel", px, 0.2, 0.46, 0.6, z=-1, fill=SURF, stroke=EDGE, stroke_width=0.002, corner_radius=0.03,
             keyframes=[kf(0, "back_out", x=-60 if side == "left" else 60, opacity=0), kf(700, x=0, opacity=1)]),
        text("num", px + 0.04, 0.27, 0.1, "{{number}}", 0.05, ACC_T, weight=800, align="left", start_ms=300, enter=enter("pop", 450, "elastic_out")),
        head("title", px + 0.04, 0.37, 0.38, "{{title}}", 0.07, weight=700, align="left", line_height=1.1, reveal="words", start_ms=500),
        text("body", px + 0.04, 0.58, 0.38, "{{body}}", 0.036, SOFT, weight=400, align="left", line_height=1.35, start_ms=1100, enter=enter("slide_up", 500)),
        ellipse("halo", hx, 0.5, 0.2, 0.2 * SQ_L, z=-1, stroke=ACC, stroke_width=0.004, start_ms=400, enter=enter("pop", 600, "back_out"),
                keyframes=[kf(400, "ease_in_out", scale=0.9, rotation=0), kf(2700, "ease_in_out", scale=1.12, rotation=20), kf(ms, scale=0.95, rotation=40)]),
        icon("icon", src, hx, 0.5, 0.1, 0.1 * SQ_L, INK, start_ms=600, enter=enter("pop", 500, "elastic_out"),
             keyframes=[kf(600, "back_out", rotation=-20, y=0), kf(1400, "ease_in_out", rotation=0, y=0), kf(3200, "ease_in_out", rotation=8, y=-2), kf(ms, rotation=-4, y=1)]),
    ]
    s = scene(i, ms, layers, transition={"kind": "slide_left" if side == "left" else "slide_right", "duration_ms": 500},
              sfx=[{"src": POP, "on": {"layer": "icon", "event": "enter"}, "volume": 0.7}])
    where = "on the left, a star in a turning halo on the right" if side == "left" else "on the right, a check in a turning halo on the left"
    template(i, f"Feature card ({side})", "Lists and steps", "dark", f"A numbered feature on a panel, its icon to the {'right' if side == 'left' else 'left'}.",
             f"One feature or point: a panel slides in {where}, with a number, a headline revealed word by word and a sentence. For 16:9 videos; in 9:16 use Feature card (stacked).",
             [slot("number", "Number", "text", "01" if side == "left" else "02", "A short number or label.", max=3, required=False),
              slot("title", "Headline", "text", "Capture in one tap" if side == "left" else "Find anything instantly", "A benefit in a few words.", max=32),
              slot("body", "Detail", "text", "Text, voice or a photo: it lands in the right notebook by itself." if side == "left" else "Search understands what you meant, not just what you typed.",
                   "One sentence that makes it concrete.", max=110),
              accent("#6366f1"), voice()],
             {L: s}, poster_ms=2600)


def feature_stack():
    """The feature card for vertical videos: the icon above, the panel below (9:16 only)."""
    i = "feature-stack"
    ms = 5000
    layers = background(ms, glow_at=(0.3, 0.2), size=(0.9, 0.5)) + [
        ellipse("halo", 0.5, 0.25, 0.36, 0.36 * SQ_P, z=-1, stroke=ACC, stroke_width=0.003, start_ms=400, enter=enter("pop", 600, "back_out"),
                keyframes=[kf(400, "ease_in_out", scale=0.9, rotation=0), kf(2700, "ease_in_out", scale=1.12, rotation=20), kf(ms, scale=0.95, rotation=40)]),
        icon("icon", STAR, 0.5, 0.25, 0.18, 0.18 * SQ_P, INK, start_ms=600, enter=enter("pop", 500, "elastic_out"),
             keyframes=[kf(600, "back_out", rotation=-20), kf(1400, "ease_in_out", rotation=0), kf(3200, "ease_in_out", rotation=8), kf(ms, rotation=-4)]),
        rect("panel", 0.06, 0.42, 0.88, 0.42, z=-1, fill=SURF, stroke=EDGE, stroke_width=0.0015, corner_radius=0.02,
             keyframes=[kf(0, "back_out", y=8, opacity=0), kf(700, y=0, opacity=1)]),
        text("num", 0.12, 0.46, 0.2, "{{number}}", 0.036, ACC_T, weight=800, align="left", start_ms=300, enter=enter("pop", 450, "elastic_out")),
        head("title", 0.12, 0.52, 0.76, "{{title}}", 0.05, weight=700, align="left", line_height=1.1, reveal="words", start_ms=500),
        text("body", 0.12, 0.66, 0.76, "{{body}}", 0.03, SOFT, weight=400, align="left", line_height=1.4, start_ms=1100, enter=enter("slide_up", 500)),
    ]
    s = scene(i, ms, layers, transition={"kind": "slide_up", "duration_ms": 450}, sfx=[{"src": POP, "on": {"layer": "icon", "event": "enter"}, "volume": 0.7}])
    template(i, "Feature card (stacked)", "Lists and steps", "dark", "A numbered feature on a panel under a big icon.",
             "One feature or point for vertical videos: a star pops in a turning halo, and a panel rises under it with a number, a headline revealed word by word and a sentence.",
             [slot("number", "Number", "text", "01", "A short number or label.", max=3, required=False),
              slot("title", "Headline", "text", "Capture in one tap", "A benefit in a few words.", max=32),
              slot("body", "Detail", "text", "Text, voice or a photo: it lands in the right notebook by itself.", "One sentence that makes it concrete.", max=110),
              accent("#6366f1"), voice()],
             {P: s}, poster_ms=2600)


def numbered_point():
    i = "numbered-point"
    ms = 6000

    def build(fmt):
        blob_w = 0.56 if fmt == P else 0.36
        layers = [rect("bg", 0, 0, 1, 1, fill=BG, z=-10),
                  ellipse("blob", 0.68 if fmt == P else 0.18, 0.22 if fmt == P else 0.32, blob_w, blob_w * (SQ_P if fmt == P else SQ_L), z=-9, fill=ACC, opacity=0.14,
                          keyframes=[kf(0, "ease_in_out", scale=0.9, x=0, y=0), kf(ms // 2, "ease_in_out", scale=1.06, x=-2, y=1), kf(ms, scale=0.98, x=0, y=0)])]
        wobble = [kf(750, "ease_in_out", rotation=0), kf(3400, "ease_in_out", rotation=-3), kf(ms, rotation=0)]
        if fmt == P:
            layers += [head("num", 0.08, 0.24, 0.6, "{{number}}", 0.22, ACC_B, weight=900, align="left", start_ms=150, enter=enter("pop", 600, "elastic_out"), keyframes=wobble),
                       head("headline", 0.08, 0.48, 0.84, "{{title}}", 0.064, weight=800, align="left", line_height=1.1, reveal="words", start_ms=500),
                       line("rule", 0.08, 0.645, 0.18, start_ms=1100, enter=enter("slide_right", 500, "ease_out")),
                       text("body", 0.08, 0.67, 0.84, "{{body}}", 0.038, SOFT, weight=500, align="left", line_height=1.4, reveal="typewriter", typing_cps=40, start_ms=1300)]
        else:
            layers += [head("num", 0.07, 0.22, 0.28, "{{number}}", 0.38, ACC_B, weight=900, align="left", start_ms=150, enter=enter("pop", 600, "elastic_out"), keyframes=wobble),
                       head("headline", 0.4, 0.28, 0.53, "{{title}}", 0.08, weight=800, align="left", line_height=1.1, reveal="words", start_ms=500),
                       line("rule", 0.4, 0.52, 0.1, start_ms=1100, enter=enter("slide_right", 500, "ease_out")),
                       text("body", 0.4, 0.56, 0.53, "{{body}}", 0.042, SOFT, weight=500, align="left", line_height=1.4, reveal="typewriter", typing_cps=40, start_ms=1300)]
        layers.append(rect("timer", 0, 0.992, 1, 0.008, fill=ACC, z=5, keyframes=[kf(0, "linear", x=-100), kf(ms, x=0)]))
        return scene(i, ms, layers, transition={"kind": "slide_up", "duration_ms": 450},
                     sfx=[{"src": CLICK, "on": {"layer": "num", "event": "enter"}, "volume": 0.5}])

    template(i, "Numbered point", "Lists and steps", "light", "A big number, a headline and a typed-out sentence.",
             "One point of a list: a big number pops in and sways, the headline comes word by word, an accent rule, a sentence typed out, and a thin bar across the bottom that runs out with the scene.",
             [slot("number", "Number", "text", "01", "The point's number.", max=3),
              slot("title", "Headline", "text", "Buy whole beans", "The point, as a short headline.", max=36),
              slot("body", "Detail", "text", "Ground coffee goes stale within days. Grind just before you brew.", "One sentence that explains or proves it.", max=100),
              accent("#d9381e"), voice()],
             {L: build(L), P: build(P)}, poster_ms=4500)


def three_steps():
    i = "three-steps"
    ms = 6000
    starts = [600, 1500, 2400]

    def build(fmt):
        layers = [rect("bg", 0, 0, 1, 1, fill=BG, z=-10)]
        if fmt == L:
            layers.append(head("title", 0.5, 0.17, 0.84, "{{title}}", 0.06, anchor="center", weight=800, enter=enter("fade", 500)))
            xs, y, d = [0.2, 0.5, 0.8], 0.47, 0.085
            layers.append(rect("track", 0.2, y - 0.003, 0.6, 0.006, fill=EDGE, z=-2))
            for n in range(2):
                layers.append(rect(f"link-{n + 1}", xs[n], y - 0.003, 0.3, 0.006, fill=ACC, z=-1, start_ms=starts[n] + 300, enter=enter("slide_right", 600, "ease_out")))
            for n, x in enumerate(xs):
                layers += [rect(f"dot-{n + 1}", x, y, d, d * SQ_L, anchor="center", corner_radius=d * SQ_L / 2, fill=ACC, start_ms=starts[n], enter=enter("pop", 500, "back_out")),
                           text(f"num-{n + 1}", x, y, d, str(n + 1), 0.06, ON_ACC, anchor="center", height=d * SQ_L, weight=800, start_ms=starts[n] + 100, enter=enter("pop", 400)),
                           text(f"step-{n + 1}", x, 0.6, 0.27, "{{step_%d}}" % (n + 1), 0.04, INK, anchor="center", weight=600, line_height=1.25,
                                start_ms=starts[n] + 200, enter=enter("slide_up", 500))]
        else:
            layers.append(head("title", 0.08, 0.14, 0.84, "{{title}}", 0.05, weight=800, align="left", line_height=1.1, enter=enter("fade", 500)))
            ys, x, d = [0.34, 0.52, 0.70], 0.18, 0.15
            layers.append(rect("track", x - 0.004, ys[0], 0.008, ys[2] - ys[0], fill=EDGE, z=-2))
            for n in range(2):
                layers.append(rect(f"link-{n + 1}", x - 0.004, ys[n], 0.008, ys[n + 1] - ys[n], fill=ACC, z=-1, start_ms=starts[n] + 300, enter=enter("slide_down", 600, "ease_out")))
            for n, y in enumerate(ys):
                layers += [rect(f"dot-{n + 1}", x, y, d, d * SQ_P, anchor="center", corner_radius=d * SQ_P / 2, fill=ACC, start_ms=starts[n], enter=enter("pop", 500, "back_out")),
                           text(f"num-{n + 1}", x, y, d, str(n + 1), 0.042, ON_ACC, anchor="center", height=d * SQ_P, weight=800, start_ms=starts[n] + 100, enter=enter("pop", 400)),
                           text(f"step-{n + 1}", 0.31, y - 0.06, 0.62, "{{step_%d}}" % (n + 1), 0.036, INK, height=0.12, weight=600, align="left", line_height=1.25,
                                start_ms=starts[n] + 200, enter=enter("slide_left", 500))]
        return scene(i, ms, layers, transition={"kind": "fade", "duration_ms": 500},
                     sfx=[{"src": CLICK, "on": {"layer": f"dot-{n + 1}", "event": "enter"}, "volume": 0.45} for n in range(3)])

    template(i, "Three steps", "Lists and steps", "light", "Three numbered steps joined by a line that fills in.",
             "A process in three steps: numbered dots pop in one after another and the line between them fills with the accent, each with its step underneath (16:9) or beside it (9:16).",
             [slot("title", "Title", "text", "How it works", "Above the steps.", max=32),
              slot("step_1", "Step 1", "text", "Sign up in a minute", "A few words.", max=36),
              slot("step_2", "Step 2", "text", "Import your notes", "A few words.", max=36),
              slot("step_3", "Step 3", "text", "Find anything instantly", "A few words.", max=36),
              accent("#d9381e"), voice()],
             {L: build(L), P: build(P)}, poster_ms=4500)


def checklist():
    i = "checklist"
    ms = 6000
    starts = [900, 1800, 2700]

    def build(fmt):
        layers = background(ms, glow_at=(0.85, 0.2), opacity=0.12)
        if fmt == L:
            layers.append(head("title", 0.1, 0.14, 0.8, "{{title}}", 0.065, weight=800, align="left", enter=enter("slide_up", 500)))
            ys, ix, iw, tx, tw, ts, ih = [0.4, 0.54, 0.68], 0.13, 0.045, 0.18, 0.72, 0.045, 0.12
            ihh = iw * SQ_L
        else:
            layers.append(head("title", 0.08, 0.2, 0.84, "{{title}}", 0.055, weight=800, align="left", line_height=1.1, enter=enter("slide_up", 500)))
            ys, ix, iw, tx, tw, ts, ih = [0.42, 0.54, 0.66], 0.15, 0.09, 0.25, 0.68, 0.034, 0.11
            ihh = iw * SQ_P
        for n, y in enumerate(ys):
            layers += [ellipse(f"box-{n + 1}", ix, y, iw, ihh, stroke=EDGE, stroke_width=0.004, start_ms=200 + n * 150, enter=enter("fade", 400)),
                       icon(f"check-{n + 1}", CHECK, ix, y, iw, ihh, ACC, start_ms=starts[n], enter=enter("pop", 500, "elastic_out")),
                       text(f"item-{n + 1}", tx, y - ih / 2, tw, "{{item_%d}}" % (n + 1), ts, INK, height=ih, weight=600, align="left",
                            start_ms=200 + n * 150, enter=enter("slide_left", 500),
                            keyframes=[kf(starts[n], "ease_out", opacity=0.55), kf(starts[n] + 300, opacity=1)])]
        return scene(i, ms, layers, transition={"kind": "fade", "duration_ms": 500},
                     sfx=[{"src": POP, "on": {"layer": f"check-{n + 1}", "event": "enter"}, "volume": 0.5} for n in range(3)])

    template(i, "Checklist", "Lists and steps", "dark", "Three items that tick themselves off one by one.",
             "A short checklist: a title and three items, each with an empty circle that a check pops into, one after another, as its item brightens.",
             [slot("title", "Title", "text", "Before you start", "Above the list.", max=36),
              slot("item_1", "Item 1", "text", "Charge the camera", "A few words.", max=40),
              slot("item_2", "Item 2", "text", "Clear the memory card", "A few words.", max=40),
              slot("item_3", "Item 3", "text", "Pack a spare battery", "A few words.", max=40),
              accent("#22c55e"), voice()],
             {L: build(L), P: build(P)}, poster_ms=4800)


# ====================================================================== Numbers and charts

def key_number():
    i = "key-number"
    ms = 5000

    def build(fmt):
        if fmt == L:
            rx, ry, rw = 0.27, 0.5, 0.26
            rh, tw = rw * SQ_L, 0.11 * SQ_L
            stat = {"x": 0.46, "y": 0.3, "width": 0.48, "font_size": 0.16, "align": "left"}
            label = text("label", 0.46, 0.58, 0.46, "{{label}}", 0.042, SOFT, weight=500, align="left", line_height=1.3, start_ms=900, enter=enter("slide_up", 500))
            iw = 0.11
        else:
            rx, ry, rw = 0.5, 0.29, 0.56
            rh, tw = rw * SQ_P, 0.24 * SQ_P
            stat = {"x": 0.08, "y": 0.5, "width": 0.84, "font_size": 0.12, "align": "center"}
            label = text("label", 0.5, 0.7, 0.84, "{{label}}", 0.034, SOFT, anchor="center", weight=500, line_height=1.3, start_ms=900, enter=enter("slide_up", 500))
            iw = 0.24
        layers = background(ms) + [
            {"id": "ring", "kind": "progress_ring", "x": rx, "y": ry, "width": rw, "height": rh, "anchor": "center", "value": 1.0, "duration_ms": 1600,
             "ease": "ease_in_out", "color": ACC, "track_color": EDGE, "show_label": False, "thickness": 0.06, "start_ms": 300, "enter": enter("pop", 500),
             "keyframes": [kf(300, "ease_out", rotation=-90), kf(1900, rotation=0)]},
            icon("trend", ARROW, rx, ry, iw, tw, ACC, rotation=-45, start_ms=1500, enter=enter("pop", 500, "elastic_out"),
                 keyframes=[kf(1500, "back_out", x=-1.5, y=1.5), kf(2300, "ease_in_out", x=0, y=0), kf(3600, "ease_in_out", x=0.6, y=-0.6), kf(ms, x=0, y=0)]),
            {"id": "stat", "kind": "counter", **stat, "from": 0, "to": "{{value}}", "prefix": "{{prefix}}", "suffix": "{{suffix}}", "duration_ms": 2200, "ease": "ease_out",
             "weight": 800, "color": INK, "font": "heading", "start_ms": 300,
             "keyframes": [kf(2500, "back_out", scale=1.0), kf(2900, "ease_in_out", scale=1.08), kf(3400, scale=1.0)]},
            label,
        ]
        return scene(i, ms, layers, transition={"kind": "fade", "duration_ms": 500}, sfx=[{"src": DING, "at_ms": 2500, "volume": 0.5}])

    template(i, "Key number", "Numbers and charts", "dark", "One number that counts up beside a ring that closes.",
             "Proves a point with one number: a ring draws itself closed with a rising arrow inside, the number counts up and pulses, and the sentence it belongs to slides in.",
             [slot("value", "Number", "number", 86, "The number. Only one you can stand behind.", min=0, max=1000000000),
              slot("prefix", "Before the number", "text", "", "A currency sign or a short word.", max=4, required=False),
              slot("suffix", "After the number", "text", "%", "%, k, + or a short unit.", max=6, required=False),
              slot("label", "What it means", "text", "of users find a note in under five seconds", "The sentence the number belongs to.", max=70),
              accent("#6366f1"), voice()],
             {L: build(L), P: build(P)}, poster_ms=3600)


def bar_chart():
    i = "bar-chart"
    ms = 6000

    def build(fmt):
        bars = [{"label": "{{label_%d}}" % n, "value": "{{value_%d}}" % n} for n in (1, 2, 3)]
        chart = {"id": "chart", "kind": "bar_chart", "bars": bars, "orientation": "vertical", "color": ACC, "label_color": SOFT, "suffix": "{{suffix}}",
                 "grow_ms": 900, "stagger_ms": 250, "ease": "back_out", "start_ms": 500}
        if fmt == L:
            chart.update(x=0.12, y=0.26, width=0.76, height=0.64, font_size=0.036)
            title = head("title", 0.08, 0.1, 0.84, "{{title}}", 0.06, weight=800, align="left", enter=enter("slide_up", 500))
            base = line("base", 0.12, 0.84, 0.76, EDGE, 0.003)
        else:
            chart.update(x=0.08, y=0.27, width=0.84, height=0.56, font_size=0.03)
            title = head("title", 0.08, 0.12, 0.84, "{{title}}", 0.05, weight=800, align="left", line_height=1.1, enter=enter("slide_up", 500))
            base = line("base", 0.08, 0.7876, 0.84, EDGE, 0.002)
        layers = [rect("bg", 0, 0, 1, 1, fill=BG, z=-10), title, chart]
        return scene(i, ms, layers, transition={"kind": "fade", "duration_ms": 500})

    template(i, "Bar chart", "Numbers and charts", "dark", "Three bars that grow with their values.",
             "Compares three numbers: a title, then three bars in the accent color grow one after another with a springy finish while their values count up.",
             [slot("title", "Title", "text", "Hours saved per week", "What the bars measure.", max=36),
              slot("label_1", "Bar 1", "text", "Week 1", "Its label.", max=14),
              slot("value_1", "Bar 1 value", "number", 2, "A number, 0 or more.", min=0, max=1000000000),
              slot("label_2", "Bar 2", "text", "Week 4", "Its label.", max=14),
              slot("value_2", "Bar 2 value", "number", 5, "A number, 0 or more.", min=0, max=1000000000),
              slot("label_3", "Bar 3", "text", "Week 12", "Its label.", max=14),
              slot("value_3", "Bar 3 value", "number", 9, "A number, 0 or more.", min=0, max=1000000000),
              slot("suffix", "Unit", "text", " h", "After each value.", max=6, required=False),
              accent("#6366f1"), voice()],
             {L: build(L), P: build(P)}, poster_ms=4500)


def stat_pair():
    i = "stat-pair"
    ms = 5500

    def counter(id_, x, y, w, size, value, suffix, start, align):
        return {"id": id_, "kind": "counter", "x": x, "y": y, "width": w, "from": 0, "to": "{{%s}}" % value, "suffix": "{{%s}}" % suffix,
                "duration_ms": 1800, "ease": "ease_out", "font_size": size, "weight": 800, "color": ACC_B, "align": align, "font": "heading", "start_ms": start}

    def build(fmt):
        layers = background(ms, glow_at=(0.5, 0.5), size=(0.9, 0.9), opacity=0.1)
        if fmt == L:
            layers += [counter("stat-1", 0.08, 0.3, 0.38, 0.16, "value_1", "suffix_1", 300, "left"),
                       text("label-1", 0.08, 0.53, 0.36, "{{label_1}}", 0.04, SOFT, weight=500, align="left", line_height=1.3, start_ms=900, enter=enter("slide_up", 500)),
                       rect("divider", 0.5, 0.25, 0.003, 0.5, fill=EDGE, keyframes=[kf(0, "ease_out", opacity=0, y=-10), kf(800, opacity=1, y=0)]),
                       counter("stat-2", 0.56, 0.3, 0.38, 0.16, "value_2", "suffix_2", 1200, "left"),
                       text("label-2", 0.56, 0.53, 0.36, "{{label_2}}", 0.04, SOFT, weight=500, align="left", line_height=1.3, start_ms=1800, enter=enter("slide_up", 500))]
        else:
            layers += [counter("stat-1", 0.08, 0.2, 0.84, 0.11, "value_1", "suffix_1", 300, "left"),
                       text("label-1", 0.08, 0.34, 0.84, "{{label_1}}", 0.034, SOFT, weight=500, align="left", line_height=1.3, start_ms=900, enter=enter("slide_up", 500)),
                       line("divider", 0.08, 0.48, 0.84, EDGE, 0.002, keyframes=[kf(0, "ease_out", opacity=0, x=-10), kf(800, opacity=1, x=0)]),
                       counter("stat-2", 0.08, 0.53, 0.84, 0.11, "value_2", "suffix_2", 1200, "left"),
                       text("label-2", 0.08, 0.67, 0.84, "{{label_2}}", 0.034, SOFT, weight=500, align="left", line_height=1.3, start_ms=1800, enter=enter("slide_up", 500))]
        return scene(i, ms, layers, transition={"kind": "fade", "duration_ms": 500})

    template(i, "Two numbers", "Numbers and charts", "dark", "Two numbers that count up side by side.",
             "Two facts at once: two numbers in the accent color count up one after the other, each with the sentence it belongs to, divided by a thin line.",
             [slot("value_1", "First number", "number", 3, "A number.", min=0, max=1000000000),
              slot("suffix_1", "After the first", "text", "x", "%, x, k or a short unit.", max=6, required=False),
              slot("label_1", "First meaning", "text", "faster to find a note", "What the first number means.", max=50),
              slot("value_2", "Second number", "number", 40, "A number.", min=0, max=1000000000),
              slot("suffix_2", "After the second", "text", "k", "%, x, k or a short unit.", max=6, required=False),
              slot("label_2", "Second meaning", "text", "teams use it every day", "What the second number means.", max=50),
              accent("#6366f1"), voice()],
             {L: build(L), P: build(P)}, poster_ms=4000)


# ====================================================================== Pictures

def full_photo():
    i = "full-photo"
    ms = 6000

    def build(fmt):
        box = {"color": "#0c0b0acc", "padding": 0.5, "radius": 0.25}
        if fmt == L:
            cap = text("caption", 0.06, 0.74, 0.62, "{{caption}}", 0.05, "#ffffff", weight=600, align="left", line_height=1.2, background=box,
                       start_ms=600, enter=enter("slide_up", 700, "ease_out"))
            rule_ = line("rule", 0.06, 0.69, 0.05, sw=0.005, start_ms=400, enter=enter("slide_right", 500))
        else:
            cap = text("caption", 0.07, 0.72, 0.86, "{{caption}}", 0.036, "#ffffff", weight=600, align="left", line_height=1.25, background=box,
                       start_ms=600, enter=enter("slide_up", 700, "ease_out"))
            rule_ = line("rule", 0.07, 0.69, 0.1, sw=0.004, start_ms=400, enter=enter("slide_right", 500))
        photo = image("photo", "{{photo}}", 0, 0, 1, 1, z=-10, keyframes=[kf(0, "ease_in_out", scale=1.02), kf(ms, scale=1.14)])
        return scene(i, ms, [photo, cap, rule_], transition={"kind": "fade", "duration_ms": 800})

    template(i, "Full-screen photo", "Pictures", "dark", "A photo with a slow push in and a boxed caption.",
             "One picture fills the screen and the camera pushes in slowly; a short accent rule and a caption in a dark box rise in at the bottom. Crossfades in.",
             [slot("photo", "Picture", "image", own(i, "photo.jpg"), "Cropped to fill the screen."),
              slot("caption", "Caption", "text", "Up before sunrise to watch the ridges turn pink", "What the picture shows, in one short line.", max=70),
              accent("#f4a261"), voice()],
             {L: build(L), P: build(P)}, {own(i, "photo.jpg"): LARGE / "photo-1-large.jpg"}, poster_ms=3000)


def framed_print():
    i = "framed-print"
    ms = 6000
    PAPER = "#f6f1e7"

    def build(fmt):
        sway = [kf(0, "ease_in_out", rotation=0, scale=1.0), kf(ms, rotation=1.2, scale=1.03)]
        if fmt == L:
            fr, ph = (0.37, 0.54, 0.52, 0.74), (0.37, 0.51, 0.48, 0.6)
            cap = text("caption", 0.68, 0.42, 0.26, "{{caption}}", 0.05, INK, weight=600, align="left", line_height=1.2, start_ms=700, reveal="words")
            rule_ = line("caption-rule", 0.68, 0.38, 0.06, sw=0.005, start_ms=500, enter=enter("slide_right", 500))
        else:
            fr, ph = (0.5, 0.36, 0.86, 0.4), (0.5, 0.345, 0.79, 0.32)
            cap = text("caption", 0.08, 0.63, 0.84, "{{caption}}", 0.042, INK, weight=600, align="left", line_height=1.25, start_ms=700, reveal="words")
            rule_ = line("caption-rule", 0.08, 0.61, 0.12, sw=0.004, start_ms=500, enter=enter("slide_right", 500))
        layers = [
            rect("bg", 0, 0, 1, 1, fill=BG, z=-10),
            image("backdrop", "{{photo}}", 0, 0, 1, 1, z=-9, opacity=0.25, keyframes=[kf(0, "ease_in_out", scale=1.25, x=2), kf(ms, scale=1.32, x=-2)]),
            rect("frame", *fr, anchor="center", rotation=-2, fill=PAPER, stroke=EDGE, stroke_width=0.0015, corner_radius=0.004, z=-2, enter=enter("pop", 700, "back_out"), keyframes=sway),
            image("print", "{{photo}}", *ph, anchor="center", rotation=-2, z=-1, enter=enter("pop", 700, "back_out"), keyframes=sway),
            cap, rule_,
        ]
        return scene(i, ms, layers, transition={"kind": "wipe_left", "duration_ms": 700})

    template(i, "Framed print", "Pictures", "dark", "A photo as a paper print over a faded copy of itself.",
             "A change of pace among full-screen pictures: the photo pops in as a slightly tilted paper print over a faded, slowly drifting copy of itself, with its caption beside (16:9) or under it (9:16). Wipes in.",
             [slot("photo", "Picture", "image", own(i, "photo.jpg"), "Any shape works; the print crops it a little."),
              slot("caption", "Caption", "text", "Dinner in the old town as the windows lit up", "What the picture shows, in one short line.", max=60),
              accent("#f4a261"), voice()],
             {L: build(L), P: build(P)}, {own(i, "photo.jpg"): LARGE / "photo-3-large.jpg"}, poster_ms=3000)


def photo_split():
    i = "photo-split"
    ms = 6000

    def build(fmt):
        push = [kf(0, "ease_in_out", scale=1.0), kf(ms, scale=1.08)]
        if fmt == L:
            pic = image("photo", "{{photo}}", 0, 0, 0.5, 1, z=-5, keyframes=push, enter=enter("slide_right", 700, "ease_out"))
            t = [text("kicker", 0.56, 0.28, 0.38, "{{kicker}}", 0.03, ACC_T, weight=700, align="left", start_ms=400, enter=enter("fade", 500)),
                 head("title", 0.56, 0.34, 0.38, "{{title}}", 0.068, weight=800, align="left", line_height=1.1, reveal="words", start_ms=600),
                 line("rule", 0.56, 0.6, 0.08, start_ms=1200, enter=enter("slide_right", 500)),
                 text("body", 0.56, 0.63, 0.38, "{{body}}", 0.034, SOFT, weight=500, align="left", line_height=1.4, start_ms=1400, enter=enter("slide_up", 500))]
        else:
            pic = image("photo", "{{photo}}", 0, 0, 1, 0.48, z=-5, keyframes=push, enter=enter("slide_down", 700, "ease_out"))
            t = [text("kicker", 0.08, 0.53, 0.84, "{{kicker}}", 0.026, ACC_T, weight=700, align="left", start_ms=400, enter=enter("fade", 500)),
                 head("title", 0.08, 0.565, 0.84, "{{title}}", 0.054, weight=800, align="left", line_height=1.1, reveal="words", start_ms=600),
                 line("rule", 0.08, 0.735, 0.16, start_ms=1200, enter=enter("slide_right", 500)),
                 text("body", 0.08, 0.755, 0.84, "{{body}}", 0.03, SOFT, weight=500, align="left", line_height=1.4, start_ms=1400, enter=enter("slide_up", 500))]
        return scene(i, ms, [rect("bg", 0, 0, 1, 1, fill=BG, z=-10), pic] + t, transition={"kind": "fade", "duration_ms": 600})

    template(i, "Photo and text", "Pictures", "light", "A photo on one half, a headline and a sentence on the other.",
             "A picture slides in on the left half (16:9) or the top half (9:16) and pushes in slowly; beside it a small accent line, a headline revealed word by word, a rule and a sentence.",
             [slot("photo", "Picture", "image", own(i, "photo.jpg"), "Cropped to fill its half."),
              slot("kicker", "Line above", "text", "Day two", "A place, a time or a topic.", max=30, required=False),
              slot("title", "Headline", "text", "A lake so still it looked like glass", "The point of the picture.", max=44),
              slot("body", "Detail", "text", "We walked for an hour and did not meet a soul.", "One or two short sentences.", max=100, required=False),
              accent("#d9381e"), voice()],
             {L: build(L), P: build(P)}, {own(i, "photo.jpg"): PHOTOS / "photo-2.jpg"}, poster_ms=3500)


CLIPS = REPO / "templates" / "footage-montage" / "assets" / "clips"


def full_clip():
    """full-photo with a video clip: muted, looped to the scene's length, a boxed caption."""
    i = "full-clip"
    ms = 5000

    def build(fmt):
        box = {"color": "#0c0b0acc", "padding": 0.5, "radius": 0.25}
        if fmt == L:
            cap = text("caption", 0.06, 0.74, 0.62, "{{caption}}", 0.05, "#ffffff", weight=600, align="left", line_height=1.2, background=box,
                       start_ms=500, enter=enter("slide_up", 600, "ease_out"))
            rule_ = line("rule", 0.06, 0.69, 0.05, sw=0.005, start_ms=300, enter=enter("slide_right", 500))
        else:
            cap = text("caption", 0.07, 0.72, 0.86, "{{caption}}", 0.036, "#ffffff", weight=600, align="left", line_height=1.25, background=box,
                       start_ms=500, enter=enter("slide_up", 600, "ease_out"))
            rule_ = line("rule", 0.07, 0.69, 0.1, sw=0.004, start_ms=300, enter=enter("slide_right", 500))
        s = scene(i, ms, [cap, rule_], keyframes=[kf(0, "ease_in_out", scale=1.0), kf(ms, scale=1.06)], transition={"kind": "fade", "duration_ms": 500})
        # The clip fills the frame, muted and looped if it is shorter than the scene.
        s["video"] = {"src": "{{clip}}", "volume": 0, "fit": "cover", "fit_time": "loop"}
        return s

    template(i, "Full-screen clip", "Pictures", "dark", "A video clip filling the screen, with a boxed caption.",
             "One of your clips fills the screen with a slow push in; a short accent rule and a caption in a dark box rise in at the bottom. The clip plays muted and loops if it is shorter than the scene (turn its sound up, or let the scene follow its length, in the scene inspector). Crossfades in.",
             [slot("clip", "Clip", "video", own(i, "clip.mp4"), "A video of the project; cropped to fill the screen, its start is used."),
              slot("caption", "Caption", "text", "First light on the ridge", "What the clip shows, in one short line.", max=70, required=False),
              accent("#f4a261"), voice()],
             {L: build(L), P: build(P)}, {own(i, "clip.mp4"): CLIPS / "clip-1.mp4"}, poster_ms=2500)


def clip_text():
    """photo-split with a video clip: the clip on one half, a headline and a sentence on the other."""
    i = "clip-text"
    ms = 6000

    def build(fmt):
        if fmt == L:
            vid = {"id": "clip", "kind": "video", "src": "{{clip}}", "x": 0, "y": 0, "width": 0.5, "height": 1, "z": -5, "fit": "cover",
                   "fit_time": "loop", "volume": 0, "enter": enter("slide_right", 700, "ease_out")}
            t = [text("kicker", 0.56, 0.28, 0.38, "{{kicker}}", 0.03, ACC_T, weight=700, align="left", start_ms=400, enter=enter("fade", 500)),
                 head("title", 0.56, 0.34, 0.38, "{{title}}", 0.068, weight=800, align="left", line_height=1.1, reveal="words", start_ms=600),
                 line("rule", 0.56, 0.6, 0.08, start_ms=1200, enter=enter("slide_right", 500)),
                 text("body", 0.56, 0.63, 0.38, "{{body}}", 0.034, SOFT, weight=500, align="left", line_height=1.4, start_ms=1400, enter=enter("slide_up", 500))]
        else:
            vid = {"id": "clip", "kind": "video", "src": "{{clip}}", "x": 0, "y": 0, "width": 1, "height": 0.48, "z": -5, "fit": "cover",
                   "fit_time": "loop", "volume": 0, "enter": enter("slide_down", 700, "ease_out")}
            t = [text("kicker", 0.08, 0.53, 0.84, "{{kicker}}", 0.026, ACC_T, weight=700, align="left", start_ms=400, enter=enter("fade", 500)),
                 head("title", 0.08, 0.565, 0.84, "{{title}}", 0.054, weight=800, align="left", line_height=1.1, reveal="words", start_ms=600),
                 line("rule", 0.08, 0.735, 0.16, start_ms=1200, enter=enter("slide_right", 500)),
                 text("body", 0.08, 0.755, 0.84, "{{body}}", 0.03, SOFT, weight=500, align="left", line_height=1.4, start_ms=1400, enter=enter("slide_up", 500))]
        return scene(i, ms, [rect("bg", 0, 0, 1, 1, fill=BG, z=-10), vid] + t, transition={"kind": "fade", "duration_ms": 600})

    template(i, "Clip and text", "Pictures", "light", "A video clip on one half, a headline and a sentence on the other.",
             "One of your clips plays on the left half (16:9) or the top half (9:16), muted and looped; beside it a small accent line, a headline revealed word by word, a rule and a sentence.",
             [slot("clip", "Clip", "video", own(i, "clip.mp4"), "A video of the project; cropped to fill its half, muted."),
              slot("kicker", "Line above", "text", "Day two", "A place, a time or a topic.", max=30, required=False),
              slot("title", "Headline", "text", "A lake so still it looked like glass", "The point of the clip.", max=44),
              slot("body", "Detail", "text", "We walked for an hour and did not meet a soul.", "One or two short sentences.", max=100, required=False),
              accent("#d9381e"), voice()],
             {L: build(L), P: build(P)}, {own(i, "clip.mp4"): CLIPS / "clip-2.mp4"}, poster_ms=3500)


# ====================================================================== People

def lower_third():
    i = "lower-third"
    ms = 6000

    def build(fmt):
        lt = {"id": "name", "kind": "lower_third", "title": "{{name}}", "subtitle": "{{role}}", "accent_color": ACC, "start_ms": 500}
        if fmt == L:
            lt.update(x=0.06, y=0.7, width=0.5, font_size=0.05)
        else:
            lt.update(x=0.06, y=0.66, width=0.8, font_size=0.034)
        photo = image("photo", "{{photo}}", 0, 0, 1, 1, z=-10, keyframes=[kf(0, "ease_in_out", scale=1.04, x=1), kf(ms, scale=1.1, x=-1)])
        return scene(i, ms, [photo, lt], transition={"kind": "fade", "duration_ms": 600})

    template(i, "Name and role", "People", "dark", "A lower third that introduces a person over a picture.",
             "Introduces who is speaking or shown: their picture (or any shot) fills the screen with a slow drift, and a lower third with an accent bar wipes in with their name and role, then out again.",
             [slot("photo", "Picture", "image", own(i, "photo.jpg"), "The person, or where they are."),
              slot("name", "Name", "text", "Maya Lindqvist", "Their name.", max=40),
              slot("role", "Role", "text", "Head of design, Northwind", "Their role or why they are here.", max=60, required=False),
              accent("#6366f1"), voice()],
             {L: build(L), P: build(P)}, {own(i, "photo.jpg"): LARGE / "photo-4-large.jpg"}, poster_ms=3000)


def speaker_card():
    i = "speaker-card"
    ms = 5500

    def build(fmt):
        if fmt == L:
            cx, cy, w = 0.3, 0.5, 0.26
            h = w * SQ_L
            t = [head("name", 0.5, 0.36, 0.44, "{{name}}", 0.08, weight=800, align="left", line_height=1.05, reveal="words", start_ms=600),
                 line("rule", 0.5, 0.56, 0.1, start_ms=1100, enter=enter("slide_right", 500)),
                 text("role", 0.5, 0.59, 0.44, "{{role}}", 0.038, SOFT, weight=500, align="left", line_height=1.3, start_ms=1300, enter=enter("slide_up", 500))]
        else:
            cx, cy, w = 0.5, 0.31, 0.56
            h = w * SQ_P
            t = [head("name", 0.5, 0.54, 0.84, "{{name}}", 0.06, anchor="center", weight=800, line_height=1.05, reveal="words", start_ms=600),
                 line("rule", 0.44, 0.6, 0.12, start_ms=1100, enter=enter("pop", 500)),
                 text("role", 0.5, 0.65, 0.84, "{{role}}", 0.03, SOFT, anchor="center", weight=500, line_height=1.3, start_ms=1300, enter=enter("slide_up", 500))]
        ring_w = w * 1.16
        layers = background(ms, glow_at=(cx, cy), size=(0.6, 0.8) if fmt == L else (0.9, 0.5), opacity=0.16) + [
            ellipse("ring", cx, cy, ring_w, ring_w * (SQ_L if fmt == L else SQ_P), z=-2, stroke=ACC, stroke_width=0.004, start_ms=300, enter=enter("pop", 600, "back_out"),
                    keyframes=[kf(300, "ease_in_out", scale=0.95), kf(ms // 2, "ease_in_out", scale=1.04), kf(ms, scale=0.98)]),
            image("portrait", "{{photo}}", cx, cy, w, h, anchor="center", corner_radius=h / 2, z=-1, enter=enter("pop", 700, "back_out"),
                  keyframes=[kf(0, "ease_out", scale=1.0), kf(ms, scale=1.04)]),
        ] + t
        return scene(i, ms, layers, transition={"kind": "fade", "duration_ms": 500})

    template(i, "Speaker card", "People", "dark", "A round portrait in an accent ring, with a name and a role.",
             "Introduces a person on a plain background: their picture pops in as a circle inside a breathing accent ring, their name comes word by word and their role slides in under an accent rule.",
             [slot("photo", "Picture", "image", own(i, "photo.jpg"), "A head-and-shoulders shot works best; it is cropped to a circle."),
              slot("name", "Name", "text", "Maya Lindqvist", "Their name.", max=30),
              slot("role", "Role", "text", "Head of design, Northwind", "Their role or why they are here.", max=60, required=False),
              accent("#6366f1"), voice()],
             {L: build(L), P: build(P)}, {own(i, "photo.jpg"): PHOTOS / "photo-5.jpg"}, poster_ms=3500)


# ====================================================================== Endings

def call_to_action():
    i = "call-to-action"
    ms = 5000
    pulse = [kf(900, "ease_in_out", scale=1.0), kf(1700, "ease_in_out", scale=1.06), kf(2500, "ease_in_out", scale=1.0), kf(3300, "ease_in_out", scale=1.06), kf(4100, scale=1.0)]

    def build(fmt):
        if fmt == L:
            g = dict(ny=0.27, ns=0.06, by=0.52, bw=0.5, bh=0.2, cs=0.06, sy=0.76, ss=0.04, nw=0.8)
        else:
            g = dict(ny=0.33, ns=0.045, by=0.5, bw=0.78, bh=0.11, cs=0.048, sy=0.64, ss=0.03, nw=0.84)
        layers = background(ms) + [
            head("name", 0.5, g["ny"], g["nw"], "{{name}}", g["ns"], SOFT, anchor="center", weight=700, enter=enter("fade", 400)),
            rect("button", 0.5, g["by"], g["bw"], g["bh"], anchor="center", z=-1, fill=ACC, corner_radius=g["bh"] / 2, start_ms=300,
                 enter=enter("pop", 600, "back_out"), keyframes=pulse),
            head("cta", 0.5, g["by"], g["bw"] - 0.04, "{{cta}}", g["cs"], ON_ACC, anchor="center", height=g["bh"], weight=800, start_ms=500,
                 enter=enter("pop", 500), keyframes=pulse),
            text("site", 0.5, g["sy"], g["nw"], "{{website}}", g["ss"], FAINT, anchor="center", weight=500, reveal="typewriter", typing_cps=24, start_ms=1200),
        ]
        return scene(i, ms, layers, transition={"kind": "zoom_in", "duration_ms": 500},
                     sfx=[{"src": POP, "on": {"layer": "button", "event": "enter"}, "volume": 0.7}])

    template(i, "Call to action", "Endings", "dark", "A pulsing button with what to do next, and where.",
             "Ends with what the viewer should do: the name above, a big button in the accent color that pops in and pulses, and a web address typed out under it.",
             [slot("name", "Name", "text", "Acme Notes", "Who or what it is about.", max=28, required=False),
              slot("cta", "Button", "text", "Try it free", "What to do next, as a button label.", max=22),
              slot("website", "Where", "text", "acme.example/notes", "A web address or a place.", max=40, required=False),
              accent("#6366f1"), voice()],
             {L: build(L), P: build(P)}, poster_ms=2200)


def wrap_up():
    i = "wrap-up"
    ms = 5000
    pulse = [kf(2400, "ease_in_out", scale=1.0), kf(3100, "ease_in_out", scale=1.05), kf(3800, scale=1.0)]

    def build(fmt):
        if fmt == L:
            g = dict(ry=0.3, rw=0.18, sq=SQ_L, iw=0.085, ty=0.56, tw=0.8, ts=0.07, th=0.13, by=0.67, bs=0.036, cy=0.82, cw=0.3, ch=0.1, cs=0.04)
        else:
            g = dict(ry=0.3, rw=0.36, sq=SQ_P, iw=0.17, ty=0.5, tw=0.84, ts=0.06, th=0.15, by=0.62, bs=0.032, cy=0.72, cw=0.6, ch=0.06, cs=0.03)
        layers = [rect("bg", 0, 0, 1, 1, fill=BG, z=-10),
                  {"id": "ring", "kind": "progress_ring", "x": 0.5, "y": g["ry"], "width": g["rw"], "height": g["rw"] * g["sq"], "anchor": "center", "value": 1.0,
                   "duration_ms": 1100, "ease": "ease_in_out", "color": ACC, "track_color": EDGE, "show_label": False, "thickness": 0.07, "start_ms": 200,
                   "keyframes": [kf(200, "ease_out", rotation=-90), kf(1300, rotation=0)]},
                  icon("check", CHECK, 0.5, g["ry"], g["iw"], g["iw"] * g["sq"], INK, start_ms=1000, enter=enter("pop", 500, "elastic_out")),
                  head("title", 0.5, g["ty"], g["tw"], "{{title}}", g["ts"], anchor="center", height=g["th"], weight=900, line_height=1.1, reveal="words", start_ms=600),
                  text("body", 0.5, g["by"], 0.8, "{{body}}", g["bs"], SOFT, anchor="center", weight=500, line_height=1.4, start_ms=1300, enter=enter("fade", 600)),
                  rect("chip", 0.5, g["cy"], g["cw"], g["ch"], anchor="center", fill=ACC, corner_radius=g["ch"] / 2, start_ms=1800,
                       enter=enter("pop", 500, "back_out"), keyframes=pulse),
                  head("cta", 0.5, g["cy"], g["cw"] - 0.04, "{{cta}}", g["cs"], ON_ACC, anchor="center", height=g["ch"], weight=800, start_ms=1900,
                       enter=enter("pop", 500), keyframes=pulse)]
        return scene(i, ms, layers, transition={"kind": "slide_up", "duration_ms": 450},
                     sfx=[{"src": DING, "on": {"layer": "check", "event": "enter"}, "volume": 0.5}])

    template(i, "Wrap-up", "Endings", "light", "A ring that closes on a check, a closing line and a button.",
             "Closes a list or a lesson: a ring fills and a check pops in its middle, a closing headline and one line under it, and a pulsing button with what to do next.",
             [slot("title", "Closing headline", "text", "Your best cup starts now", "The last thing to remember.", max=36),
              slot("body", "Line under it", "text", "Try one change tomorrow and taste the difference.", "One short line.", max=70, required=False),
              slot("cta", "Button", "text", "Save this for later", "What to do next.", max=22),
              accent("#d9381e"), voice()],
             {L: build(L), P: build(P)}, poster_ms=3600)


def photo_strip():
    i = "photo-strip"
    ms = 6000

    def build(fmt):
        layers = [rect("bg", 0, 0, 1, 1, fill=BG, z=-10)]
        if fmt == L:
            layers.append(rect("strip", 0, 0.53, 1, 0.26, fill=SURF, z=-9))
            spots = [(0.5 + (n - 2.5) * 0.19, 0.66, 0.17, 0.17) for n in range(1, 5)]
            layers += [head("ending", 0.5, 0.33, 0.8, "{{ending}}", 0.075, anchor="center", weight=800, line_height=1.1, reveal="words", start_ms=300),
                       line("rule", 0.46, 0.45, 0.08, start_ms=1000, enter=enter("pop", 500)),
                       text("credit", 0.5, 0.88, 0.8, "{{credit}}", 0.03, FAINT, anchor="center", weight=500, start_ms=2200, enter=enter("fade", 800))]
        else:
            layers.append(rect("strip", 0, 0.45, 1, 0.38, fill=SURF, z=-9))
            spots = [(0.285, 0.545, 0.41, 0.15), (0.715, 0.545, 0.41, 0.15), (0.285, 0.73, 0.41, 0.15), (0.715, 0.73, 0.41, 0.15)]
            layers += [head("ending", 0.5, 0.3, 0.84, "{{ending}}", 0.06, anchor="center", weight=800, line_height=1.1, reveal="words", start_ms=300),
                       line("rule", 0.42, 0.39, 0.16, start_ms=1000, enter=enter("pop", 500)),
                       text("credit", 0.5, 0.88, 0.84, "{{credit}}", 0.026, FAINT, anchor="center", weight=500, start_ms=2200, enter=enter("fade", 800))]
        for n, (x, y, w, h) in enumerate(spots, 1):
            start = 900 + n * 200
            layers.append(image(f"thumb-{n}", "{{photo_%d}}" % n, x, y, w, h, anchor="center", corner_radius=0.01, start_ms=start,
                                enter=enter("slide_up", 600, "back_out"), keyframes=[kf(start, "ease_in_out", y=0), kf(ms, y=-1)]))
        return scene(i, ms, layers, transition={"kind": "fade", "duration_ms": 900})

    template(i, "Photo strip ending", "Endings", "dark", "A last line over a strip of four pictures.",
             "Ends a story told in pictures: the last line comes word by word, four pictures rise into a strip (a grid in 9:16) one after another, and a credit fades in.",
             [slot("ending", "Last line", "text", "Some places stay with you.", "A thought, not a summary.", max=44),
              slot("credit", "Credit", "text", "Photos and words: Alex", "Who made it.", max=50, required=False),
              slot("photo_1", "Picture 1", "image", own(i, "photo-1.jpg"), "Cropped to fill."),
              slot("photo_2", "Picture 2", "image", own(i, "photo-2.jpg"), "Cropped to fill."),
              slot("photo_3", "Picture 3", "image", own(i, "photo-3.jpg"), "Cropped to fill."),
              slot("photo_4", "Picture 4", "image", own(i, "photo-4.jpg"), "Cropped to fill."),
              accent("#f4a261"), voice()],
             {L: build(L), P: build(P)}, {own(i, f"photo-{n}.jpg"): PHOTOS / f"photo-{n}.jpg" for n in range(1, 5)}, poster_ms=4000)


# ====================================================================== write

# ====================================================================== From the later video templates
# Scenes of event-invite, before-after, profile, field-report and testimonials, generalized. The
# real photographs come from those templates (public domain or CC0, see their CREDITS.md).

TPL = REPO / "templates"
NOAA = ("The sample picture is in the public domain: \"Scooping up marine debris (8009118373).jpg\" by the NOAA Marine Debris "
        "Program, 15 September 2012, International Coastal Cleanup, Honolulu "
        "(https://commons.wikimedia.org/wiki/File:Scooping_up_marine_debris_(8009118373).jpg).")
HOPPER = ("The sample picture is in the public domain: \"Commodore Grace M. Hopper, USN (covered) head and shoulders crop.jpg\", "
          "by James S. Davis, US Navy, 20 January 1984 "
          "(https://commons.wikimedia.org/wiki/File:Commodore_Grace_M._Hopper,_USN_(covered)_head_and_shoulders_crop.jpg).")
BUG = ("The sample picture is in the public domain: \"First Computer Bug, 1947.jpg\", courtesy of the Naval Surface Warfare "
       "Center, Dahlgren, VA, 9 September 1947 (https://commons.wikimedia.org/wiki/File:First_Computer_Bug,_1947.jpg).")
CUP = ("The sample picture is CC0 (no face is shown): \"Close-up of Woman Holding Coffee Cup at Cafe (28217840617).jpg\" by "
       "Chevanon Photography (https://commons.wikimedia.org/wiki/File:Close-up_of_Woman_Holding_Coffee_Cup_at_Cafe_(28217840617).jpg). "
       "The name and the words in the sample are invented.")
WHITE, GREY_TAG = "#ffffff", "#3a3a3ae6"


def event_cover():
    i = "event-cover"
    ms = 5000

    def build(fmt):
        if fmt == L:
            g = dict(tx=0.07, ty=0.16, tw=0.25, ts=0.03, hx=0.07, hy=0.3, hw=0.62, hs=0.085, by=0.78, bh=0.16, ws=0.05, wy=0.755, hs2=0.034, hy2=0.81)
        else:
            g = dict(tx=0.08, ty=0.1, tw=0.84, ts=0.028, hx=0.08, hy=0.34, hw=0.84, hs=0.066, by=0.76, bh=0.13, ws=0.04, wy=0.737, hs2=0.03, hy2=0.787)
        layers = [
            image("photo", "{{photo}}", 0, 0, 1, 1, z=-10, keyframes=[kf(0, "ease_in_out", scale=1.04), kf(ms, scale=1.14, y=-1)]),
            rect("shade", 0, 0, 1, 1, fill="#0b0716", opacity=0.42, z=-1),
            text("tag", g["tx"], g["ty"], g["tw"], "{{tag}}", g["ts"], ON_ACC, weight=800, align="left",
                 background={"color": ACC, "padding": 0.5, "radius": 0.2}, enter=enter("slide_right", 500, "back_out")),
            head("title", g["hx"], g["hy"], g["hw"], "{{title}}", g["hs"], WHITE, weight=900, align="left", line_height=1.05, reveal="words", start_ms=400),
            rect("band", 0.5, g["by"], 1.0, g["bh"], anchor="center", fill=ACC, start_ms=1300, enter=enter("slide_left", 600, "back_out")),
            head("when", 0.5, g["wy"], 0.84, "{{when}}", g["ws"], ON_ACC, anchor="center", height=g["ws"] * 1.4, weight=900,
                 start_ms=1500, enter=enter("slide_left", 600, "back_out")),
            text("hours", 0.5, g["hy2"], 0.84, "{{hours}}", g["hs2"], ON_ACC, anchor="center", height=g["hs2"] * 1.5, weight=700,
                 start_ms=1650, enter=enter("slide_left", 600, "back_out")),
        ]
        return scene(i, ms, layers, transition={"kind": "fade", "duration_ms": 500}, sfx=[{"src": WHOOSH, "on": {"layer": "band", "event": "enter"}, "volume": 0.5}])

    template(i, "Event cover", "Titles", "dark", "An event's name over a picture, with the date on an accent band.",
             "Opens an invitation: a picture fills the screen and pushes in, a tag and the event's name come in over it, and an accent band slides across the lower part with the day and the time.",
             [slot("photo", "Picture", "image", own(i, "cover.jpg"), "The venue, the stage or the people; cropped to fill the screen."),
              slot("tag", "Kind of event", "text", "Free evening talk", "Talk, workshop, live stream, opening.", max=24, required=False),
              slot("title", "Event name", "text", "Made by hand: stories from the workshop", "The event's name.", max=48),
              slot("when", "Day", "text", "Thursday 14 May", "The day, as people say it.", max=30),
              slot("hours", "Time", "text", "7:00 – 9:00 pm", "When it starts (and ends).", max=24, required=False),
              accent("#ffd23f", "The tag and the band. Left empty: the video's own accent."), voice()],
             {L: build(L), P: build(P)}, {own(i, "cover.jpg"): LARGE / "event-cover-large.jpg"}, poster_ms=2600)


def date_card():
    i = "date-card"
    ms = 5000
    CARD, CARD_INK, CARD_SOFT = "#ffffff", "#141118", "#55505a"

    def build(fmt):
        if fmt == L:
            g = dict(ky=0.14, ks=0.04, cy=0.47, cw=0.3, ch=0.56, th=0.11, ms_=0.05, ds=0.22, dh=0.3, ws=0.042, wy=0.66, ty=0.86, ts=0.05)
        else:
            g = dict(ky=0.15, ks=0.04, cy=0.45, cw=0.64, ch=0.34, th=0.072, ms_=0.036, ds=0.14, dh=0.19, ws=0.032, wy=0.575, ty=0.72, ts=0.05)
        top = g["cy"] - g["ch"] / 2 + g["th"] / 2
        sway = [kf(900, "ease_in_out", rotation=-2), kf(3000, "ease_in_out", rotation=1.5), kf(ms, rotation=-1)]
        layers = background(ms, glow_at=(0.85, 0.15), size=(0.5, 0.5) if fmt == L else (0.6, 0.35), opacity=0.16) + [
            head("kicker", 0.5, g["ky"], 0.84, "{{kicker}}", g["ks"], ACC_T, anchor="center", height=g["ks"] * 1.5, weight=900, enter=enter("slide_down", 500)),
            rect("card", 0.5, g["cy"], g["cw"], g["ch"], anchor="center", fill=CARD, stroke=EDGE, stroke_width=0.0015, corner_radius=0.02,
                 start_ms=200, enter=enter("pop", 700, "back_out"), keyframes=sway),
            rect("card-top", 0.5, top, g["cw"], g["th"], anchor="center", fill=ACC, corner_radius=0.02, start_ms=200, enter=enter("pop", 700, "back_out"), keyframes=sway),
            text("month", 0.5, top, g["cw"] - 0.04, "{{month}}", g["ms_"], ON_ACC, anchor="center", height=g["th"], weight=800, start_ms=500,
                 enter=enter("fade", 400), keyframes=sway),
            head("day", 0.5, g["cy"] + 0.01, g["cw"] - 0.04, "{{day}}", g["ds"], CARD_INK, anchor="center", height=g["dh"], weight=900, start_ms=700,
                 enter=enter("pop", 600, "elastic_out"), keyframes=sway),
            text("weekday", 0.5, g["wy"], g["cw"] - 0.04, "{{weekday}}", g["ws"], CARD_SOFT, anchor="center", height=g["ws"] * 1.5, weight=700,
                 start_ms=1000, enter=enter("fade", 400), keyframes=sway),
            head("time", 0.5, g["ty"], 0.84, "{{time}}", g["ts"], INK, anchor="center", height=g["ts"] * 1.6, weight=900, start_ms=1400,
                 reveal="typewriter", typing_cps=24),
        ]
        return scene(i, ms, layers, transition={"kind": "slide_up", "duration_ms": 500}, sfx=[{"src": POP, "on": {"layer": "day", "event": "enter"}, "volume": 0.6}])

    template(i, "Save the date", "Titles", "dark", "A calendar page that pops in with the day, and the time typed under it.",
             "Gives a date the weight it needs: a white calendar page with the month on an accent strip pops in and sways, the day number springs in, then the weekday and the time typed out beneath.",
             [slot("kicker", "Line above", "text", "Save the date", "A short call above the date.", max=24, required=False),
              slot("month", "Month", "text", "May", "The month, as on a calendar.", max=12),
              slot("day", "Day", "text", "14", "The day of the month.", max=4),
              slot("weekday", "Weekday", "text", "Thursday", "The day of the week.", max=14, required=False),
              slot("time", "Time", "text", "7:00 – 9:00 pm", "When it starts (and ends).", max=24, required=False),
              accent("#ffd23f", "The calendar's strip and the line above. Left empty: the video's own accent."), voice()],
             {L: build(L), P: build(P)}, poster_ms=3000)


def photo_quote():
    i = "photo-quote"
    ms = 7000

    def build(fmt):
        if fmt == L:
            g = dict(my=0.2, ms_=0.16, qy=0.47, qw=0.76, qs=0.058, qh=0.34, ry=0.68, sy=0.74, ss=0.03)
        else:
            g = dict(my=0.22, ms_=0.12, qy=0.45, qw=0.84, qs=0.044, qh=0.3, ry=0.64, sy=0.69, ss=0.026)
        layers = [
            image("photo", "{{photo}}", 0, 0, 1, 1, z=-10, keyframes=[kf(0, "ease_in_out", scale=1.04), kf(ms, scale=1.12)]),
            rect("shade", 0, 0, 1, 1, fill="#000000", opacity=0.62, z=-1),
            head("mark", 0.5, g["my"], 0.3, "\u201c", g["ms_"], WHITE, anchor="center", height=g["ms_"] * 1.5, weight=800, enter=enter("pop", 600, "back_out")),
            text("quote", 0.5, g["qy"], g["qw"], "{{quote}}", g["qs"], WHITE, anchor="center", height=g["qh"], weight=700, line_height=1.2, reveal="words", start_ms=400),
            line("rule", 0.5 - 0.04, g["ry"], 0.08, sw=0.005, start_ms=2000, enter=enter("pop", 500)),
            text("source", 0.5, g["sy"], g["qw"], "{{source}}", g["ss"], "#d6d3d1", anchor="center", height=g["ss"] * 2.8, weight=500, line_height=1.3,
                 start_ms=2200, enter=enter("fade", 700)),
        ]
        return scene(i, ms, layers, transition={"kind": "fade", "duration_ms": 900})

    template(i, "Quote over a photo", "Text", "dark", "Someone's own words over their dimmed picture, with the source.",
             "Lets a person speak: their picture fills the screen, dimmed, while a large quotation mark pops in, their words come word by word and the source fades in under an accent rule. Use only words the person really said.",
             [slot("photo", "Picture", "image", own(i, "portrait.jpg"), "The person, or where they said it; shown dimmed."),
              slot("quote", "Quote", "text", "It's easier to ask forgiveness than it is to get permission.", "Their real words, without quotation marks.", max=160),
              slot("source", "Source", "text", "Grace Hopper, Chips Ahoy magazine, July 1986", "Who said it and where it was published.", max=80, required=False),
              accent("#f59e0b", "The rule under the quote. Left empty: the video's own accent."), voice()],
             {L: build(L), P: build(P)}, {own(i, "portrait.jpg"): LARGE / "hopper-portrait-large.jpg"}, poster_ms=4000, credits=HOPPER)


def facts_glance():
    i = "facts-glance"
    ms = 6000
    facts = [("Date", "15 September 2012"), ("Place", "Honolulu, Hawaiʻi"), ("Part of", "2012 International Coastal Cleanup")]

    def build(fmt):
        layers = [rect("bg", 0, 0, 1, 1, fill=BG, z=-10)]
        if fmt == L:
            layers += [rect("bar", 0.06, 0.14, 0.008, 0.1, fill=ACC, enter=enter("slide_down", 400)),
                       head("title", 0.08, 0.14, 0.7, "{{title}}", 0.06, weight=800, align="left", start_ms=100, enter=enter("fade", 500))]
            for j in range(1, 4):
                y, start = 0.36 + (j - 1) * 0.17, 500 + (j - 1) * 450
                layers += [line(f"line-{j}", 0.08, y - 0.025, 0.84, EDGE, 0.0015, start_ms=start, enter=enter("slide_right", 500)),
                           text(f"label-{j}", 0.08, y, 0.24, "{{label_%d}}" % j, 0.03, ACC_T, weight=700, align="left", start_ms=start, enter=enter("fade", 400)),
                           text(f"value-{j}", 0.33, y - 0.005, 0.59, "{{value_%d}}" % j, 0.042, weight=700, align="left", start_ms=start + 100,
                                enter=enter("slide_left", 500, "ease_out"))]
        else:
            layers += [rect("bar", 0.08, 0.12, 0.012, 0.05, fill=ACC, enter=enter("slide_down", 400)),
                       head("title", 0.11, 0.12, 0.81, "{{title}}", 0.05, weight=800, align="left", start_ms=100, enter=enter("fade", 500))]
            for j in range(1, 4):
                y, start = 0.3 + (j - 1) * 0.17, 500 + (j - 1) * 450
                layers += [line(f"line-{j}", 0.08, y - 0.02, 0.84, EDGE, 0.001, start_ms=start, enter=enter("slide_right", 500)),
                           text(f"label-{j}", 0.08, y, 0.84, "{{label_%d}}" % j, 0.026, ACC_T, weight=700, align="left", start_ms=start, enter=enter("fade", 400)),
                           text(f"value-{j}", 0.08, y + 0.035, 0.84, "{{value_%d}}" % j, 0.036, weight=700, align="left", line_height=1.2, start_ms=start + 100,
                                enter=enter("slide_left", 500, "ease_out"))]
        return scene(i, ms, layers, transition={"kind": "slide_up", "duration_ms": 500})

    slots = [slot("title", "Heading", "text", "At a glance", "The heading over the three facts.", max=30)]
    for j, (lab, val) in enumerate(facts, 1):
        slots += [slot(f"label_{j}", f"Fact {j}", "text", lab, "A short label.", max=16),
                  slot(f"value_{j}", f"Fact {j} value", "text", val, "The fact; only what can be checked.", max=48)]
    template(i, "Facts at a glance", "Lists and steps", "dark", "Three short facts as label and value rows.",
             "Sums up the what, where and when: a heading behind an accent bar, then three rows slide in one after another, a label in the accent and the fact beside it (16:9) or under it (9:16).",
             slots + [accent("#c92a2a"), voice()], {L: build(L), P: build(P)}, poster_ms=3500)


def before_after_photos():
    i = "before-after-photos"
    ms = 6000

    def build(fmt):
        push = [kf(0, "ease_in_out", scale=1.0), kf(ms, scale=1.05)]
        def chip(id_, x, y, label, color, ink, start, size):
            return text(id_, x, y, 0.14 if fmt == L else 0.3, label, size, ink, weight=800, align="left", background={"color": color, "padding": 0.45, "radius": 0.5},
                        start_ms=start, enter=enter("pop", 500, "back_out"))
        if fmt == L:
            sq = SQ_L
            pics = [image("before", "{{before}}", 0, 0, 0.5, 1, z=-2, enter=enter("slide_right", 700, "ease_out"), keyframes=push),
                    image("after", "{{after}}", 0.5, 0, 0.5, 1, z=-2, enter=enter("slide_left", 700, "ease_out"), keyframes=push),
                    line("divider", 0.5, 0, 0, WHITE, 0.006, start_ms=600, enter=enter("fade", 400))]
            pics[-1]["height"] = 1
            chips = [chip("before-tag", 0.055, 0.07, "{{before_label}}", GREY_TAG, WHITE, 900, 0.03), chip("after-tag", 0.555, 0.07, "{{after_label}}", ACC, ON_ACC, 1100, 0.03)]
            hw, rot = 0.06, 0
        else:
            sq = SQ_P
            pics = [image("before", "{{before}}", 0, 0, 1, 0.5, z=-2, enter=enter("slide_down", 700, "ease_out"), keyframes=push),
                    image("after", "{{after}}", 0, 0.5, 1, 0.5, z=-2, enter=enter("slide_up", 700, "ease_out"), keyframes=push),
                    line("divider", 0, 0.5, 1, WHITE, 0.004, start_ms=600, enter=enter("fade", 400))]
            chips = [chip("before-tag", 0.07, 0.05, "{{before_label}}", GREY_TAG, WHITE, 900, 0.024), chip("after-tag", 0.07, 0.55, "{{after_label}}", ACC, ON_ACC, 1100, 0.024)]
            hw, rot = 0.12, 90
        handle = [ellipse("handle", 0.5, 0.5, hw, hw * sq, fill=WHITE, start_ms=800, enter=enter("pop", 500, "elastic_out"),
                          keyframes=[kf(1400, "ease_in_out", scale=1.0), kf(2100, "ease_in_out", scale=1.08), kf(2800, "ease_in_out", scale=1.0), kf(3500, scale=1.08), kf(4200, scale=1.0)]),
                  icon("arrow", ARROW, 0.5, 0.5, hw / 2, hw / 2 * sq, "#1c1c1c", rotation=rot, start_ms=900, enter=enter("pop", 500))]
        return scene(i, ms, [rect("bg", 0, 0, 1, 1, fill="#1c1c1c", z=-10)] + pics + handle + chips,
                     transition={"kind": "wipe_left", "duration_ms": 700}, sfx=[{"src": POP, "on": {"layer": "handle", "event": "enter"}, "volume": 0.5}])

    template(i, "Before & after photos", "Pictures", "dark", "Two pictures side by side (16:9) or stacked (9:16), with a divider and tags.",
             "Shows a change at a glance: the before picture and the after picture slide in from either side (16:9) or from the top and bottom (9:16), a white divider with a round handle appears between them, and a grey and an accent tag name them.",
             [slot("before", "Before picture", "image", own(i, "before.jpg"), "How it was; best taken from the same spot as the after picture."),
              slot("after", "After picture", "image", own(i, "after.jpg"), "How it is now."),
              slot("before_label", "Before tag", "text", "BEFORE", "In the video's language.", max=12),
              slot("after_label", "After tag", "text", "AFTER", "In the video's language.", max=12),
              accent("#1f7a6e", "The after tag. Left empty: the video's own accent."), voice()],
             {L: build(L), P: build(P)},
             {own(i, "before.jpg"): TPL / "before-after" / "assets" / "before.jpg", own(i, "after.jpg"): TPL / "before-after" / "assets" / "after.jpg"},
             poster_ms=2500)


def news_photo():
    i = "news-photo"
    ms = 6000
    box = {"color": "#0d0f12e6", "padding": 0.5, "radius": 0.1}

    def build(fmt):
        if fmt == L:
            g = dict(tx=0.05, ty=0.72, tgw=0.22, ts=0.026, cx=0.05, cy=0.785, cw=0.72, cs=0.042, rx=0.55, ry=0.06, rw=0.4, rs=0.024)
        else:
            g = dict(tx=0.07, ty=0.665, tgw=0.6, ts=0.024, cx=0.07, cy=0.73, cw=0.86, cs=0.034, rx=0.33, ry=0.05, rw=0.6, rs=0.02)
        layers = [
            image("photo", "{{photo}}", 0, 0, 1, 1, z=-10, keyframes=[kf(0, "ease_in_out", scale=1.1, x=-2), kf(ms, scale=1.1, x=2)]),
            text("tag", g["tx"], g["ty"], g["tgw"], "{{tag}}", g["ts"], ON_ACC, weight=800, align="left", background={"color": ACC, "padding": 0.45, "radius": 0.1},
                 start_ms=300, enter=enter("slide_right", 500)),
            text("caption", g["cx"], g["cy"], g["cw"], "{{caption}}", g["cs"], WHITE, weight=700, align="left", line_height=1.2, background=box,
                 start_ms=500, enter=enter("slide_up", 600, "ease_out")),
            text("credit", g["rx"], g["ry"], g["rw"], "{{credit}}", g["rs"], WHITE, weight=600, align="right", background={"color": "#00000099", "padding": 0.4, "radius": 0.2},
                 start_ms=900, enter=enter("fade", 500)),
        ]
        return scene(i, ms, layers, transition={"kind": "fade", "duration_ms": 600})

    template(i, "News photo", "Pictures", "dark", "A photo with a news-style caption bar, a tag and the photographer's credit.",
             "Reports what a picture shows: the photo fills the screen and drifts, an accent tag (a place, a date) and a caption bar rise in at the bottom, and the photographer's credit fades in at the top.",
             [slot("photo", "Picture", "image", own(i, "photo.jpg"), "Cropped to fill the screen."),
              slot("tag", "Tag", "text", "15 September 2012", "A place, a date or a topic.", max=24, required=False),
              slot("caption", "Caption", "text", "A volunteer reaches between moored boats to scoop debris from the water", "Only what is in the picture.", max=90),
              slot("credit", "Credit", "text", "Photo: NOAA Marine Debris Program", "Who took the picture.", max=50, required=False),
              accent("#c92a2a", "The tag. Left empty: the video's own accent."), voice()],
             {L: build(L), P: build(P)}, {own(i, "photo.jpg"): LARGE / "field-cover-large.jpg"}, poster_ms=3000, credits=NOAA)


def milestone():
    i = "milestone"
    ms = 6500

    def build(fmt):
        drift = [kf(200, "ease_in_out", scale=1.0), kf(ms, scale=1.05)]
        if fmt == L:
            px, py, pw, ph = 0.72, 0.45, 0.4, 0.62
            cap = text("caption", 0.52, 0.8, 0.4, "{{photo_caption}}", 0.024, SOFT, weight=500, align="left", line_height=1.3, start_ms=900, enter=enter("fade", 600))
            t = [head("year", 0.07, 0.16, 0.4, "{{year}}", 0.13, ACC_B, weight=800, align="left", start_ms=100, enter=enter("slide_up", 700, "back_out")),
                 head("headline", 0.07, 0.4, 0.4, "{{headline}}", 0.05, weight=800, align="left", line_height=1.12, reveal="words", start_ms=600),
                 line("rule", 0.07, 0.6, 0.08, sw=0.005, start_ms=1100, enter=enter("slide_right", 500)),
                 text("detail", 0.07, 0.63, 0.4, "{{detail}}", 0.032, SOFT, weight=500, align="left", line_height=1.4, start_ms=1300, enter=enter("fade", 700))]
        else:
            px, py, pw, ph = 0.5, 0.25, 0.84, 0.3
            cap = text("caption", 0.08, 0.415, 0.84, "{{photo_caption}}", 0.02, SOFT, weight=500, align="left", line_height=1.3, start_ms=900, enter=enter("fade", 600))
            t = [head("year", 0.08, 0.46, 0.84, "{{year}}", 0.09, ACC_B, weight=800, align="left", start_ms=100, enter=enter("slide_up", 700, "back_out")),
                 head("headline", 0.08, 0.57, 0.84, "{{headline}}", 0.046, weight=800, align="left", line_height=1.12, reveal="words", start_ms=600),
                 line("rule", 0.08, 0.7, 0.14, sw=0.004, start_ms=1100, enter=enter("slide_right", 500)),
                 text("detail", 0.08, 0.72, 0.84, "{{detail}}", 0.03, SOFT, weight=500, align="left", line_height=1.4, start_ms=1300, enter=enter("fade", 700))]
        pad_h = 0.025 if fmt == L else 0.014
        layers = [rect("bg", 0, 0, 1, 1, fill=BG, z=-10),
                  rect("frame", px, py, pw + 0.014, ph + pad_h, anchor="center", fill=WHITE, stroke=EDGE, stroke_width=0.0015, z=-2, start_ms=200, enter=enter("fade", 700)),
                  image("photo", "{{photo}}", px, py, pw, ph, anchor="center", z=-1, start_ms=200, enter=enter("fade", 700), keyframes=drift),
                  cap] + t
        return scene(i, ms, layers, transition={"kind": "fade", "duration_ms": 700})

    template(i, "Milestone", "Pictures", "light", "A year in large numerals, what happened, and a framed photo of it.",
             "One moment in a life or a story: the year rises in large accent numerals, a headline comes word by word, a sentence fades in under a rule, and a framed photo of the moment with its caption sits beside (16:9) or above (9:16). Stack a few for a timeline.",
             [slot("year", "When", "text", "1947", "A year, or a short period.", max=12),
              slot("headline", "Headline", "text", "The first actual bug", "What happened, in a few words.", max=50),
              slot("detail", "Detail", "text", "Operators of the Harvard Mark II found a moth trapped in a relay and taped it into the logbook.", "One or two factual sentences.", max=140),
              slot("photo", "Picture", "image", own(i, "photo.jpg"), "A photo of the moment; shown framed."),
              slot("photo_caption", "Picture caption", "text", "Mark II logbook, 9 September 1947 (US Navy)", "What the picture shows and where it is from.", max=80, required=False),
              accent("#a8322a", "The year and the rule. Left empty: the video's own accent."), voice()],
             {L: build(L), P: build(P)}, {own(i, "photo.jpg"): TPL / "profile" / "assets" / "milestone-1.jpg"}, poster_ms=3500, credits=BUG)


def portrait_intro():
    i = "portrait-intro"
    ms = 6000

    def build(fmt):
        if fmt == L:
            px, py, pw, ph, pad = 0.25, 0.5, 0.3, 0.8, 0.025
            t = [text("role", 0.47, 0.25, 0.46, "{{role}}", 0.032, SOFT, weight=600, align="left", start_ms=400, enter=enter("fade", 600)),
                 head("name", 0.47, 0.31, 0.46, "{{name}}", 0.095, weight=800, align="left", line_height=1.05, reveal="words", start_ms=600),
                 text("years", 0.47, 0.55, 0.46, "{{years}}", 0.045, ACC_T, weight=700, align="left", start_ms=1300, enter=enter("slide_up", 500)),
                 line("rule", 0.47, 0.635, 0.1, sw=0.005, start_ms=1500, enter=enter("slide_right", 500)),
                 text("intro", 0.47, 0.67, 0.46, "{{intro}}", 0.036, SOFT, weight=500, align="left", line_height=1.4, start_ms=1800, enter=enter("fade", 700))]
        else:
            px, py, pw, ph, pad = 0.5, 0.27, 0.56, 0.4, 0.014
            t = [text("role", 0.08, 0.5, 0.84, "{{role}}", 0.024, SOFT, weight=600, align="left", line_height=1.25, start_ms=400, enter=enter("fade", 600)),
                 head("name", 0.08, 0.565, 0.84, "{{name}}", 0.062, weight=800, align="left", line_height=1.05, reveal="words", start_ms=600),
                 text("years", 0.08, 0.68, 0.84, "{{years}}", 0.032, ACC_T, weight=700, align="left", start_ms=1300, enter=enter("slide_up", 500)),
                 line("rule", 0.08, 0.725, 0.16, sw=0.004, start_ms=1500, enter=enter("slide_right", 500)),
                 text("intro", 0.08, 0.745, 0.84, "{{intro}}", 0.03, SOFT, weight=500, align="left", line_height=1.4, start_ms=1800, enter=enter("fade", 700))]
        layers = [rect("bg", 0, 0, 1, 1, fill=BG, z=-10),
                  rect("frame", px, py, pw + 0.014, ph + pad, anchor="center", fill=WHITE, stroke=EDGE, stroke_width=0.0015, z=-2, enter=enter("fade", 700)),
                  image("portrait", "{{photo}}", px, py, pw, ph, anchor="center", z=-1, enter=enter("fade", 700),
                        keyframes=[kf(0, "ease_in_out", scale=1.0, x=0), kf(ms, scale=1.05, x=0.3)])] + t
        return scene(i, ms, layers, transition={"kind": "fade", "duration_ms": 600})

    template(i, "Portrait introduction", "People", "light", "A framed portrait with the person's name, years and one line about them.",
             "Introduces a real person, editorial style: their portrait fades in as a framed print, their role and name come in beside it (16:9) or under it (9:16), then their years in the accent and one line on why they matter.",
             [slot("photo", "Portrait", "image", own(i, "portrait.jpg"), "Upright works best; use a photo of this person you may use."),
              slot("name", "Name", "text", "Grace Hopper", "The person's name.", max=36),
              slot("role", "Who they are", "text", "Computer scientist · US Navy rear admiral", "What they are known for.", max=60, required=False),
              slot("years", "Years", "text", "1906 – 1992", "Born and died, or since when.", max=20, required=False),
              slot("intro", "Introduction", "text", "A pioneer of programming who believed computers should speak our language.", "One sentence on why they matter.", max=110, required=False),
              accent("#a8322a", "The years and the rule. Left empty: the video's own accent."), voice()],
             {L: build(L), P: build(P)}, {own(i, "portrait.jpg"): TPL / "profile" / "assets" / "portrait.jpg"}, poster_ms=2800, credits=HOPPER)


def testimonial():
    i = "testimonial"
    ms = 6000

    def build(fmt):
        if fmt == L:
            cx, cy, d, sq = 0.24, 0.5, 0.24, SQ_L
            g = dict(mx=0.44, my=0.16, mss=0.14, qx=0.44, qy=0.3, qw=0.5, qs=0.05, ry=0.66, ny=0.69, ns=0.04, dy=0.75, ds=0.03, cx2=0.7, cw=0.18, rs=0.07, sx=0.92, sy=0.715, sw=0.035)
        else:
            cx, cy, d, sq = 0.5, 0.2, 0.42, SQ_P
            g = dict(mx=0.08, my=0.33, mss=0.12, qx=0.08, qy=0.4, qw=0.84, qs=0.046, ry=0.7, ny=0.72, ns=0.036, dy=0.765, ds=0.028, cx2=0.6, cw=0.24, rs=0.05, sx=0.88, sy=0.73, sw=0.06)
        h = d * sq
        layers = [
            rect("bg", 0, 0, 1, 1, fill=BG, z=-10),
            ellipse("ring", cx, cy, d + 0.04, (d + 0.04) * sq, stroke=ACC, stroke_width=0.004, start_ms=200, enter=enter("pop", 600, "back_out"),
                    keyframes=[kf(200, "ease_in_out", rotation=0, scale=1.0), kf(ms, rotation=20, scale=1.03)]),
            image("photo", "{{photo}}", cx, cy, d, h, anchor="center", corner_radius=h / 2, enter=enter("pop", 600, "back_out"),
                  keyframes=[kf(0, "ease_in_out", scale=1.0), kf(ms, scale=1.04)]),
            head("mark", g["mx"], g["my"], 0.2, "\u201c", g["mss"], ACC_B, weight=900, align="left", start_ms=300, enter=enter("pop", 500)),
            text("quote", g["qx"], g["qy"], g["qw"], "{{quote}}", g["qs"], weight=700, align="left", line_height=1.3, reveal="words", start_ms=500),
            line("rule", g["qx"], g["ry"], 0.08 if fmt == L else 0.12, sw=0.005, start_ms=1500, enter=enter("slide_right", 500)),
            text("name", g["qx"], g["ny"], 0.3 if fmt == L else 0.5, "{{name}}", g["ns"], weight=800, align="left", start_ms=1600, enter=enter("slide_up", 500)),
            text("detail", g["qx"], g["dy"], 0.3 if fmt == L else 0.5, "{{detail}}", g["ds"], SOFT, weight=500, align="left", start_ms=1750, enter=enter("slide_up", 500)),
            {"id": "rating", "kind": "counter", "x": g["cx2"], "y": g["ny"] - 0.005, "width": g["cw"], "from": 0, "to": "{{rating}}", "decimals": 1,
             "duration_ms": 1000, "ease": "ease_out", "font_size": g["rs"], "weight": 900, "align": "right", "color": ACC_B, "font": "heading", "start_ms": 1800},
            icon("star", STAR, g["sx"], g["sy"], g["sw"], g["sw"] * sq, ACC_B, start_ms=2600, enter=enter("pop", 500, "elastic_out")),
        ]
        return scene(i, ms, layers, transition={"kind": "slide_left", "duration_ms": 500}, sfx=[{"src": DING, "on": {"layer": "star", "event": "enter"}, "volume": 0.4}])

    template(i, "Customer review", "People", "light", "A customer's words, name and rating, with their photo in a circle.",
             "One review: the customer's photo pops in as a circle in an accent ring, their words come word by word after a large quotation mark, then their name, a line about them and their rating counting up beside a star. Use only real reviews, with the customer's consent.",
             [slot("photo", "Photo", "image", own(i, "photo.jpg"), "Shown in a circle. A photo the customer agreed to, or one that does not show a face."),
              slot("quote", "What they said", "text", "The oat latte is worth the walk across town. Every single morning.", "Their real words.", max=120),
              slot("name", "Name", "text", "Ana R.", "As they agreed to be named.", max=30),
              slot("detail", "Who they are", "text", "Comes in before work", "A few words about them.", max=40, required=False),
              slot("rating", "Rating", "number", 5, "Their rating out of 5.", min=0, max=5),
              accent("#b4471c", "The ring, the rating and the star. Left empty: the video's own accent."), voice()],
             {L: build(L), P: build(P)}, {own(i, "photo.jpg"): TPL / "testimonials" / "assets" / "customer-1.jpg"}, poster_ms=3500, credits=CUP)


# ====================================================================== Rows in turn, cards and slides
# Made for remaking a finished video (vimmer remake): the shapes the owner's reference videos have
# that the library had nothing for. They work as ordinary library scenes too.

STEP_ROWS = 5


def highlight_rows():
    """Up to five numbered rows that stay on screen while a highlight moves from one to the next.

    Convention read by `vimmer remake` (vimmer-storyboard `remake`): every layer of row n is named
    `step-<n>-...`; the ones with an `end_ms` are the row's highlight and are timed to the step it
    shows (start_ms / end_ms), and the rows a remade scene has no content for are taken out."""
    i = "highlight-rows"
    ms = 7500
    on = [600 + 1300 * n for n in range(STEP_ROWS)]
    off = [t + 1100 for t in on]

    def build(fmt):
        layers = [rect("bg", 0, 0, 1, 1, fill=BG, z=-10)]
        if fmt == P:
            layers += [rect("bar", 0.06, 0.055, 0.88, 0.095, fill=ACC, corner_radius=0.02, z=-2, enter=enter("fade", 400)),
                       head("title", 0.1, 0.066, 0.8, "{{title}}", 0.03, ON_ACC, weight=800, align="left", height=0.04, enter=enter("fade", 400)),
                       text("subtitle", 0.1, 0.106, 0.8, "{{subtitle}}", 0.017, ON_ACC, weight=600, align="left", height=0.03, opacity=0.85, enter=enter("fade", 500))]
            top, row_h, gap = 0.175, 0.138, 0.014
            bx, bw = 0.145, 0.075
            tx, tw, ts, ns = 0.24, 0.67, 0.022, 0.017
            main_h, note_y, note_h = 0.075, 0.083, 0.045
        else:
            layers += [rect("bar", 0.05, 0.05, 0.9, 0.11, fill=ACC, corner_radius=0.02, z=-2, enter=enter("fade", 400)),
                       head("title", 0.08, 0.06, 0.5, "{{title}}", 0.05, ON_ACC, weight=800, align="left", height=0.09, enter=enter("fade", 400)),
                       text("subtitle", 0.58, 0.06, 0.34, "{{subtitle}}", 0.03, ON_ACC, weight=600, align="right", height=0.09, opacity=0.85, enter=enter("fade", 500))]
            top, row_h, gap = 0.19, 0.142, 0.012
            bx, bw = 0.1, 0.045
            tx, tw, ts, ns = 0.15, 0.5, 0.036, 0.028
            main_h, note_y, note_h = 0.11, 0.015, 0.11
        x0, w0 = (0.06, 0.88) if fmt == P else (0.05, 0.9)
        bottom = top + STEP_ROWS * (row_h + gap) - gap
        layers.append(rect("card", x0, top - 0.01, w0, bottom - top + 0.02, fill=SURF, stroke=EDGE, stroke_width=0.0015, corner_radius=0.02, z=-4,
                           start_ms=100, enter=enter("slide_up", 500, "back_out")))
        for n in range(1, STEP_ROWS + 1):
            y = top + (n - 1) * (row_h + gap)
            appear = 150 + n * 90
            cy = y + row_h * (0.36 if fmt == P else 0.5)
            layers += [
                # The row's highlight: an accent frame around the row while its step lasts.
                rect(f"step-{n}-hl", x0 + 0.01, y, w0 - 0.02, row_h, fill=SURF, stroke=ACC, stroke_width=0.005, corner_radius=0.016, z=-2,
                     start_ms=on[n - 1], end_ms=off[n - 1], enter=enter("pop", 300, "back_out"), exit=enter("fade", 250)),
                text(f"step-{n}-num", bx, cy, bw, str(n), 0.03 if fmt == P else 0.034, ON_ACC, anchor="center", weight=800,
                     background={"color": ACC, "padding": 0.45, "radius": 1.0}, start_ms=appear + 100, enter=enter("pop", 400, "back_out")),
                text(f"step-{n}-text", tx, y + 0.008, tw, "{{row_%d}}" % n, ts, INK, height=main_h, weight=700, align="left", line_height=1.15,
                     start_ms=appear + 150, enter=enter("fade", 400)),
            ]
            if fmt == P:
                layers += [text(f"step-{n}-tag", bx, y + row_h * 0.72, 0.11, "{{tag_%d}}" % n, 0.0145, ACC_T, anchor="center", weight=700,
                                start_ms=appear + 200, enter=enter("fade", 400)),
                           text(f"step-{n}-note", tx, y + note_y, tw, "{{note_%d}}" % n, ns, SOFT, height=note_h, weight=500, align="left",
                                line_height=1.2, start_ms=appear + 200, enter=enter("fade", 400))]
            else:
                layers += [text(f"step-{n}-tag", tx + tw + 0.02, y + 0.015, 0.25, "{{tag_%d}}" % n, 0.022, ACC_T, weight=700, align="left",
                                start_ms=appear + 200, enter=enter("fade", 400)),
                           text(f"step-{n}-note", tx + tw + 0.02, y + 0.045, 0.25, "{{note_%d}}" % n, ns, SOFT, height=row_h - 0.06, weight=500,
                                align="left", line_height=1.2, start_ms=appear + 200, enter=enter("fade", 400))]
        return scene(i, ms, layers, transition={"kind": "fade", "duration_ms": 400})

    examples = [("Wake up early.", "早起。", "core"), ("Wake up early every day.", "每天早起。", "+ when"),
                ("Wake up early every day to run.", "每天早起去跑步。", "+ why"),
                ("Wake up early every day to run in the park.", "每天早起去公园跑步。", "+ where"),
                ("Wake up early every day to run in the park with a friend.", "每天和朋友早起去公园跑步。", "+ who")]
    slots_ = [slot("title", "Title", "text", "One sentence, five steps", "Above the rows.", max=36),
              slot("subtitle", "Subtitle", "text", "Adding one detail at a time", "A line under (9:16) or beside (16:9) the title.", max=48, required=False)]
    for n, (row, note, tag) in enumerate(examples, 1):
        slots_ += [slot(f"row_{n}", f"Row {n}", "text", row, "The row's main line." + (" Left empty: the row is not shown." if n > 1 else ""), max=110, required=n == 1),
                   slot(f"note_{n}", f"Row {n} note", "text", note, "A smaller line: a translation, a detail.", max=44, required=False),
                   slot(f"tag_{n}", f"Row {n} tag", "text", tag, "A word or two that names the row.", max=10, required=False)]
    template(i, "Rows in turn", "Lists and steps", "light", "Numbered rows that stay on screen while a highlight moves down them.",
             "A title bar and up to five numbered rows, each with a main line, a smaller note and a tag; the rows come in, then a highlight lights up one row after another, in step with what is said. Made for a sentence built up step by step, a list read out, or the steps of a process.",
             slots_ + [accent("#e11d63", "The title bar, the numbers and the highlight. Left empty: the video's own accent."), voice()],
             {L: build(L), P: build(P)}, poster_ms=3300)


def phrase_card():
    i = "phrase-card"
    ms = 6000

    def build(fmt):
        layers = [rect("bg", 0, 0, 1, 1, fill=BG, z=-10)]
        if fmt == L:
            g = dict(tx=0.03, ty=0.035, ts=0.035, py=0.1, ph=0.34, ps=0.1, sy=0.46, sh=0.07, ss=0.045, my=0.57, mh=0.1, ms_=0.068, m2y=0.68, w=0.86, x=0.07)
        else:
            g = dict(tx=0.05, ty=0.03, ts=0.022, py=0.17, ph=0.25, ps=0.042, sy=0.44, sh=0.05, ss=0.024, my=0.51, mh=0.07, ms_=0.036, m2y=0.585, w=0.88, x=0.06)
        layers += [
            text("tag", g["tx"], g["ty"], 0.3, "{{tag}}", g["ts"], SOFT, weight=600, align="left", enter=enter("fade", 400)),
            head("phrase", g["x"], g["py"], g["w"], "{{phrase}}", g["ps"], INK, height=g["ph"], weight=700, line_height=1.15, enter=enter("slide_up", 500)),
            text("sound", g["x"], g["sy"], g["w"], "{{sound}}", g["ss"], SOFT, height=g["sh"], weight=400, start_ms=350, enter=enter("fade", 500)),
            line("rule", 0.5 - (0.04 if fmt == L else 0.07), g["sy"] + g["sh"] + 0.008, 0.08 if fmt == L else 0.14, ACC, 0.004, start_ms=500, enter=enter("pop", 400)),
            text("meaning", g["x"], g["my"], g["w"], "{{meaning}}", g["ms_"], ACC_B, height=g["mh"], weight=700, start_ms=650, enter=enter("slide_up", 450)),
            text("meaning-2", g["x"], g["m2y"], g["w"], "{{meaning_2}}", g["ms_"], INK, height=g["mh"], weight=700, start_ms=850, enter=enter("slide_up", 450)),
        ]
        return scene(i, ms, layers, transition={"kind": "fade", "duration_ms": 300})

    template(i, "Phrase card", "Text", "light", "A sentence, how it sounds, and its meaning in one or two lines.",
             "One phrase to learn: the sentence large in the middle, how it is said in small type under it, then its meaning in the accent color and a second meaning (another script or language) under that, with a small tag in the corner. Made for cards repeated many times with different content, such as a sentence drill.",
             [slot("phrase", "Phrase", "text", "Could you say that again?", "The sentence itself.", max=80),
              slot("sound", "How it sounds", "text", "/kʊd ju seɪ ðæt əˈɡen/", "A pronunciation or reading. Left empty: no line.", max=80, required=False),
              slot("meaning", "Meaning", "text", "你能再说一遍吗？", "Its meaning or translation.", max=60),
              slot("meaning_2", "Second meaning", "text", "你能再說一遍嗎？", "Another script or language. Left empty: no line.", max=60, required=False),
              slot("tag", "Tag", "text", "12", "A lesson number or a word, in the corner.", max=12, required=False),
              accent("#2b46c8", "The meaning. Left empty: the video's own accent."), voice()],
             {L: build(L), P: build(P)}, poster_ms=2500)


def text_slide():
    i = "text-slide"
    ms = 8000

    def build(fmt):
        layers = [rect("bg", 0, 0, 1, 1, fill=BG, z=-10)]
        if fmt == L:
            g = dict(x=0.07, w=0.86, hy=0.07, hs=0.06, ry=0.175, ty=0.21, ts=0.055, t2y=0.6, t2s=0.042, ps=0.024)
        else:
            g = dict(x=0.08, w=0.84, hy=0.07, hs=0.036, ry=0.135, ty=0.165, ts=0.034, t2y=0.6, t2s=0.026, ps=0.018)
        layers += [
            head("heading", g["x"], g["hy"], g["w"], "{{heading}}", g["hs"], ACC_B, weight=800, align="left", line_height=1.1, enter=enter("fade", 400)),
            line("rule", g["x"], g["ry"], 0.12 if fmt == L else 0.2, sw=0.005, start_ms=200, enter=enter("slide_right", 450)),
            text("text", g["x"], g["ty"], g["w"], "{{text}}", g["ts"], INK, weight=600, align="left", line_height=1.4, start_ms=300, enter=enter("fade", 600)),
            text("text-2", g["x"], g["t2y"], g["w"], "{{text_2}}", g["t2s"], SOFT, weight=500, align="left", line_height=1.4, start_ms=700, enter=enter("fade", 600)),
            text("page", 0.94 if fmt == L else 0.9, 0.93, 0.1, "{{page}}", g["ps"], FAINT, anchor="center", weight=600, enter=enter("fade", 400)),
        ]
        return scene(i, ms, layers, transition={"kind": "fade", "duration_ms": 300})

    template(i, "Text slide", "Text", "light", "A heading and one or two paragraphs, like a slide.",
             "A page of reading: a heading in the accent color with a short rule, a main paragraph, a smaller second paragraph under it (a translation, a comment) and a page number in the corner. For lessons, readings and presentations where the words themselves are the content.",
             [slot("heading", "Heading", "text", "The Analects, 2.13", "What the page is about.", max=40),
              slot("text", "Text", "text", "Act first, then speak: let your words follow what you have already done.", "The main paragraph.", max=280),
              slot("text_2", "Second text", "text", "先做了，再说出来；说出来的话，要和做过的事一致。", "A smaller paragraph under it. Left empty: none.", max=320, required=False),
              slot("page", "Page", "text", "1", "A page number. Left empty: none.", max=6, required=False),
              accent("#2f7d4f", "The heading and the rule. Left empty: the video's own accent."), voice()],
             {L: build(L), P: build(P)}, poster_ms=3000)


def write():
    for fn in [opening_title, photo_title, count_title, chapter, statement, quote, comparison, lambda: feature("left"), lambda: feature("right"),
               feature_stack, numbered_point, three_steps, checklist, key_number, bar_chart, stat_pair, full_photo, framed_print, photo_split, full_clip, clip_text,
               lower_third, speaker_card, call_to_action, wrap_up, photo_strip,
               event_cover, date_card, photo_quote, facts_glance, before_after_photos, news_photo, milestone, portrait_intro, testimonial,
               highlight_rows, phrase_card, text_slide]:
        fn()
    ROOT.mkdir(exist_ok=True)
    known = {t["id"] for t in LIBRARY}
    for d in ROOT.iterdir():
        if d.is_dir() and not d.name.startswith(".") and d.name not in known:
            print(f"note: {d.name} is not in the generator (left as it is)")
    for t in LIBRARY:
        d = ROOT / t["id"]
        d.mkdir(exist_ok=True)
        formats = [f for f in (L, P) if f in t["scenes"]]
        meta = {"schema": "vimmer-scene-template/1", "id": t["id"], "name": t["name"], "summary": t["summary"], "description": t["description"],
                "category": t["category"], "formats": formats, "look": t["look"]}
        if t["poster_ms"] is not None:
            meta["poster_ms"] = t["poster_ms"]
        meta["slots"] = t["slots"]
        dump(d / "scene-template.json", meta)
        for f in (L, P):
            path = d / f"{f}.json"
            if f in t["scenes"]:
                dump(path, t["scenes"][f])
            elif path.exists():
                path.unlink()
        # Its own files, copied from the video templates' placeholders (only when changed).
        assets = d / "assets"
        wanted = {d / rel for rel in t["files"]}
        for rel, src in t["files"].items():
            to = d / rel
            to.parent.mkdir(parents=True, exist_ok=True)
            if not to.exists() or to.read_bytes() != Path(src).read_bytes():
                shutil.copyfile(src, to)
        if assets.exists():
            for f in assets.rglob("*"):
                if f.is_file() and f not in wanted and not f.name.startswith("._"):
                    f.unlink()
        # Where a real photograph comes from (beside the template, not copied into projects).
        if t["credits"]:
            (d / "CREDITS.md").write_text(f"# Picture credits: scene-templates/{t['id']}\n\n" + t["credits"].strip() + "\n")
        elif (d / "CREDITS.md").exists():
            (d / "CREDITS.md").unlink()
    write_fake_catalog()
    print(f"wrote {len(LIBRARY)} scene templates to {ROOT}")


def write_fake_catalog():
    """The editor's mocked shell (studio/fakeScenes.ts) imports every shipped scene template."""
    out = REPO / "remotion-renderer" / "editor" / "src" / "studio" / "sceneCatalog.generated.ts"
    lines = ["// Written by scripts/templates/write_scene_templates.py: every shipped scene template, for the",
             "// mocked desktop shell (fakeScenes.ts). Do not edit; run the generator.", ""]
    entries = []
    for n, t in enumerate(sorted(LIBRARY, key=lambda t: t["id"])):
        base = f"../../../../scene-templates/{t['id']}"
        lines.append(f'import m{n} from "{base}/scene-template.json";')
        parts = [f"meta: m{n}"]
        for f in (L, P):
            if f in t["scenes"]:
                lines.append(f'import {f[0]}{n} from "{base}/{f}.json";')
                parts.append(f'{f}: {{ scene: {f[0]}{n}, thumb: new URL("{base}/thumb-{f}.jpg", import.meta.url).href, '
                             f'preview: new URL("{base}/preview-{f}.mp4", import.meta.url).href }}')
        entries.append("  { " + ", ".join(parts) + " },")
    lines += ["", "export const shippedScenes = ["] + entries + ["];", ""]
    out.write_text("\n".join(lines))


write()
