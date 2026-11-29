#!/usr/bin/env python3
"""Writes templates/product-showcase (template.json and timeline.json): a landscape product video
of one to two and a half minutes, made to be filled from a product page (`vimmer product import`
gives the pictures, the shop's data and the page's words).

Parts, each a group so a short product and a rich one both fit: the opening (hero picture, name,
the line that sells it), the concept (2-3 lines beside a cut-out or a picture), price and options
(colours, sizes), one number that proves it, an overview of the features, one scene per feature
(1-6: picture, title, words, an optional number, its footnote), two card scenes (modes,
attachments, steps: 1-4 cards each, or none), a grid of functions (0-8 tiles), reviews (0-6),
stories (0-3: a hotel's use, the gift box…), photos (0-8), the spec table (0-10 rows) and the
call to buy. Every scene can be narrated. Claims keep their footnote ("※本公司调查"). Run from
the repository root:

    python3 scripts/templates/product-showcase/write_template.py
"""
import json
from pathlib import Path

DIR = Path("templates/product-showcase")
ACCENT = "{{accent_color}}"
INK = "#2a2622"
SOFT = "#6e655c"
PAPER = "#f6f1ea"
DARK = "#1c1916"
LIGHT_ACCENT = "#d8b089"  # numbers on the dark scenes (the accent itself is for light ones)

FEATURES, CARDS, FUNCTIONS, REVIEWS, STORIES, PHOTOS, SPECS, CONCEPT, OPTIONS = 6, 4, 8, 6, 3, 8, 10, 3, 4


def text(id_, x, y, w, t, size, **kw):
    out = {"id": id_, "kind": "text", "x": x, "y": y, "width": w, "text": t, "font_size": size, "align": "left"}
    out.update(kw)
    return out


def shape(id_, x, y, w, h, **kw):
    out = {"id": id_, "kind": "shape", "x": x, "y": y, "width": w, "height": h}
    out.update(kw)
    return out


def image(id_, src, x, y, w, h, **kw):
    out = {"id": id_, "kind": "image", "src": src, "x": x, "y": y, "width": w, "height": h}
    out.update(kw)
    return out


def enter(kind, ms=500, ease=None):
    e = {"kind": kind, "duration_ms": ms}
    if ease:
        e["ease"] = ease
    return e


def scene(id_, ms, layers, narration=None, **kw):
    out = {"id": id_, "duration_ms": ms, "text": None, "highlights": [], "image": None, "motion": "static", "audio": None, "layers": layers}
    if narration:
        out["narration"] = {"voice": None, "text": "{{" + narration + "}}"}
    out.update(kw)
    return out


def item(group, k, layer_or_scene):
    """Only when the group uses item k (k > 1; the first is always there when the group is)."""
    return {**layer_or_scene, "$item": f"{group}.{k}"}


def note(id_, slot, y=0.93, color=SOFT, start=600):
    return text(id_, 0.06, y, 0.88, "{{" + slot + "}}", 0.018, weight=400, color=color, line_height=1.3, start_ms=start, enter=enter("fade", 500))


def fade_in():
    return {"kind": "fade", "duration_ms": 500}


# ---- scenes --------------------------------------------------------------------------------------

def opening():
    return scene("opening", 6000, [
        image("hero", "{{hero_image}}", 0, 0, 1, 1, z=-10, pan="forward"),
        shape("shade", 0, 0, 0.62, 1, fill=DARK, opacity=0.55, z=-5),
        text("brand", 0.07, 0.24, 0.5, "{{brand}}", 0.03, weight=700, color="#e9dfd2", start_ms=200, enter=enter("fade", 600)),
        text("name", 0.07, 0.31, 0.5, "{{name}}", 0.075, weight=800, color="#ffffff", line_height=1.1, start_ms=500, reveal="words"),
        shape("rule", 0.07, 0.56, 0.12, 0, shape="line", stroke=ACCENT, stroke_width=0.004, start_ms=1300, enter=enter("slide_right", 500)),
        text("catch", 0.07, 0.6, 0.5, "{{catch}}", 0.036, weight=600, color="#ffffff", line_height=1.35, start_ms=1500, enter=enter("slide_up", 600, "ease_out")),
    ], narration="narration_opening")


def concept():
    lines = []
    for k in range(1, CONCEPT + 1):
        layer = text(f"line-{k}", 0.08, 0.3 + (k - 1) * 0.13, 0.48, "{{concept_" + str(k) + "}}", 0.046, weight=700, color=INK, line_height=1.3, start_ms=400 + (k - 1) * 900, enter=enter("slide_up", 700, "ease_out"))
        lines.append(item("concept", k, layer) if k > 1 else layer)
    return scene("concept", 7000, [
        shape("bg", 0, 0, 1, 1, fill=PAPER, z=-10),
        shape("glow", 0.78, 0.5, 0.5, 0.9, shape="ellipse", anchor="center", fill=ACCENT, opacity=0.12, z=-9),
        image("picture", "{{concept_image}}", 0.56, 0.06, 0.4, 0.94, fit="contain", z=-2, start_ms=200, enter=enter("fade", 900),
              keyframes=[{"at_ms": 0, "scale": 1.0, "ease": "ease_in_out"}, {"at_ms": 7000, "scale": 1.05}]),
        *lines,
    ], narration="narration_concept", transition_in=fade_in())


def price():
    chips = []
    for k in range(1, OPTIONS + 1):
        x = 0.55 + ((k - 1) % 2) * 0.2
        y = 0.66 + ((k - 1) // 2) * 0.09
        chip = text(f"option-{k}", x, y, 0.18, "{{option_" + str(k) + "}}", 0.03, weight=700, align="center", color=INK,
                    background={"color": "#ffffff", "padding": 0.5, "radius": 0.5}, start_ms=1600 + (k - 1) * 200, enter=enter("pop", 450, "back_out"))
        chips.append(item("option", k, chip) if k > 1 else chip)
    return scene("price", 6500, [
        shape("bg", 0, 0, 1, 1, fill=PAPER, z=-10),
        image("picture", "{{price_image}}", 0.04, 0.08, 0.46, 0.84, fit="contain", z=-2, start_ms=100, enter=enter("fade", 700),
              keyframes=[{"at_ms": 0, "scale": 0.97, "ease": "ease_out"}, {"at_ms": 6500, "scale": 1.03}]),
        text("label", 0.55, 0.2, 0.4, "{{label_price}}", 0.03, weight=700, color=SOFT, start_ms=200, enter=enter("fade", 400)),
        {"id": "price", "kind": "counter", "x": 0.55, "y": 0.26, "width": 0.42, "from": 0, "to": "{{price}}", "duration_ms": 1200, "ease": "ease_out",
         "prefix": "{{price_prefix}}", "suffix": "{{price_suffix}}", "separator": ",", "font_size": 0.1, "weight": 900, "align": "left", "color": ACCENT, "start_ms": 300},
        text("price-note", 0.55, 0.42, 0.4, "{{price_note}}", 0.026, weight=500, color=SOFT, line_height=1.4, start_ms=1200, enter=enter("fade", 500)),
        text("options-label", 0.55, 0.59, 0.4, "{{label_options}}", 0.026, weight=700, color=SOFT, start_ms=1400, enter=enter("fade", 400)),
        *chips,
    ], narration="narration_price", transition_in={"kind": "slide_left", "duration_ms": 500})


def proof():
    return {**scene("proof", 7000, [
        image("picture", "{{proof_image}}", 0, 0, 1, 1, z=-10, pan="back"),
        shape("shade", 0, 0, 1, 1, fill=DARK, opacity=0.6, z=-5),
        {"id": "number", "kind": "counter", "x": 0.1, "y": 0.28, "width": 0.8, "from": 0, "to": "{{proof_number}}", "duration_ms": 1400, "ease": "ease_out",
         "suffix": "{{proof_unit}}", "separator": ",", "font_size": 0.2, "weight": 900, "align": "center", "color": "#ffffff", "start_ms": 300},
        text("label", 0.1, 0.56, 0.8, "{{proof_label}}", 0.045, weight=700, align="center", color="#ffffff", line_height=1.3, start_ms=1300, enter=enter("slide_up", 600, "ease_out")),
        note("note", "proof_note", y=0.88, color="#d8cfc4", start=800),
    ], narration="narration_proof", transition_in=fade_in()), "$item": "proof.1"}


def overview():
    rows = []
    for k in range(1, FEATURES + 1):
        y = 0.28 + (k - 1) * 0.1
        rows.append(item("feature", k, text(f"n-{k}", 0.1, y, 0.08, f"0{k}", 0.04, weight=900, color=LIGHT_ACCENT, start_ms=300 + (k - 1) * 350, enter=enter("pop", 400, "back_out"))) if k > 1 else
                    text(f"n-{k}", 0.1, y, 0.08, f"0{k}", 0.04, weight=900, color=LIGHT_ACCENT, start_ms=300, enter=enter("pop", 400, "back_out")))
        t = text(f"t-{k}", 0.18, y + 0.004, 0.7, "{{feature_" + str(k) + "_title}}", 0.038, weight=700, color="#ffffff", start_ms=380 + (k - 1) * 350, enter=enter("slide_left", 500, "ease_out"))
        rows.append(item("feature", k, t) if k > 1 else t)
    return scene("overview", 6500, [
        shape("bg", 0, 0, 1, 1, fill=DARK, z=-10),
        text("label", 0.1, 0.14, 0.8, "{{label_features}}", 0.034, weight=700, color="#c9bcae", start_ms=100, enter=enter("fade", 400)),
        *rows,
    ], narration="narration_overview", transition_in=fade_in())


def feature(k):
    left = k % 2 == 1
    ix, tx = (0.0, 0.56) if left else (0.5, 0.06)
    s = scene(f"feature-{k}", 6500, [
        shape("bg", 0, 0, 1, 1, fill=PAPER, z=-10),
        image("picture", "{{feature_" + str(k) + "_image}}", ix, 0, 0.5, 1, z=-5, pan="forward" if left else "back"),
        text("index", tx, 0.16, 0.38, f"FEATURE 0{k}", 0.024, weight=800, color=ACCENT, start_ms=150, enter=enter("fade", 400)),
        text("title", tx, 0.22, 0.38, "{{feature_" + str(k) + "_title}}", 0.05, weight=800, color=INK, line_height=1.2, start_ms=300, reveal="words"),
        text("stat", tx, 0.42, 0.38, "{{feature_" + str(k) + "_stat}}", 0.07, weight=900, color=ACCENT, start_ms=900, enter=enter("pop", 500, "back_out")),
        text("body", tx, 0.56, 0.38, "{{feature_" + str(k) + "_body}}", 0.028, weight=500, color=SOFT, line_height=1.55, start_ms=1300, enter=enter("slide_up", 600, "ease_out")),
        text("note", tx, 0.88, 0.38, "{{feature_" + str(k) + "_note}}", 0.017, weight=400, color=SOFT, line_height=1.3, start_ms=700, enter=enter("fade", 500)),
    ], narration=f"narration_feature_{k}", transition_in={"kind": "slide_left" if left else "slide_right", "duration_ms": 500})
    return item("feature", k, s) if k > 1 else s


def cards(which):
    g = f"cards_{which}"
    layers = [
        shape("bg", 0, 0, 1, 1, fill=PAPER, z=-10),
        image("picture", "{{" + g + "_image}}", 0.04, 0.12, 0.36, 0.76, fit="contain", z=-2, start_ms=100, enter=enter("fade", 700)),
        text("title", 0.44, 0.1, 0.5, "{{" + g + "_title}}", 0.046, weight=800, color=INK, start_ms=200, reveal="words"),
    ]
    for k in range(1, CARDS + 1):
        y = 0.24 + (k - 1) * 0.18
        box = shape(f"card-{k}", 0.44, y, 0.52, 0.155, fill="#ffffff", corner_radius=0.02, z=-3, start_ms=400 + (k - 1) * 350, enter=enter("slide_left", 500, "ease_out"))
        t = text(f"card-{k}-title", 0.46, y + 0.022, 0.48, "{{card_" + which + "_" + str(k) + "_title}}", 0.03, weight=800, color=ACCENT, start_ms=500 + (k - 1) * 350, enter=enter("fade", 400))
        b = text(f"card-{k}-body", 0.46, y + 0.072, 0.48, "{{card_" + which + "_" + str(k) + "_body}}", 0.022, weight=500, color=SOFT, line_height=1.4, start_ms=600 + (k - 1) * 350, enter=enter("fade", 400))
        for layer in (box, t, b):
            layers.append(item(g, k, layer) if k > 1 else layer)
    layers.append(note("note", g + "_note", y=0.92))
    return {**scene(f"cards-{which}", 7500, layers, narration=f"narration_cards_{which}", transition_in=fade_in()), "$item": f"{g}.1"}


def functions():
    layers = [
        shape("bg", 0, 0, 1, 1, fill="#ffffff", z=-10),
        text("title", 0.05, 0.06, 0.9, "{{functions_title}}", 0.042, weight=800, color=INK, align="center", start_ms=100, enter=enter("fade", 400)),
    ]
    for k in range(1, FUNCTIONS + 1):
        col, row = (k - 1) % 4, (k - 1) // 4
        x, y = 0.055 + col * 0.225, 0.17 + row * 0.39
        pic = image(f"f-{k}", "{{function_" + str(k) + "_image}}", x, y, 0.2, 0.26, corner_radius=0.015, start_ms=300 + (k - 1) * 220, enter=enter("pop", 450, "back_out"))
        lab = text(f"f-{k}-label", x, y + 0.28, 0.2, "{{function_" + str(k) + "_label}}", 0.024, weight=700, color=INK, align="center", line_height=1.3, start_ms=400 + (k - 1) * 220, enter=enter("fade", 400))
        for layer in (pic, lab):
            layers.append(item("function", k, layer) if k > 1 else layer)
    layers.append(note("note", "functions_note", y=0.92))
    return {**scene("functions", 8500, layers, narration="narration_functions", transition_in=fade_in()), "$item": "function.1"}


def review(k):
    s = scene(f"review-{k}", 6000, [
        shape("bg", 0, 0, 1, 1, fill=DARK, z=-10),
        text("mark", 0.08, 0.1, 0.2, "“", 0.3, weight=900, color=LIGHT_ACCENT, start_ms=100, enter=enter("pop", 500, "back_out")),
        text("quote", 0.12, 0.3, 0.76, "{{review_" + str(k) + "_quote}}", 0.04, weight=600, color="#ffffff", line_height=1.5, start_ms=400, reveal="words"),
        shape("rule", 0.12, 0.72, 0.08, 0, shape="line", stroke=LIGHT_ACCENT, stroke_width=0.003, start_ms=1400, enter=enter("slide_right", 400)),
        text("name", 0.12, 0.75, 0.6, "{{review_" + str(k) + "_name}}", 0.032, weight=800, color="#ffffff", start_ms=1500, enter=enter("fade", 400)),
        text("role", 0.12, 0.81, 0.6, "{{review_" + str(k) + "_role}}", 0.024, weight=500, color="#c9bcae", start_ms=1600, enter=enter("fade", 400)),
        note("note", "reviews_note", y=0.92, color="#a99c8e", start=1800),
    ], narration=f"narration_review_{k}", transition_in=fade_in())
    return item("review", k, s)


def story(k):
    left = k % 2 == 0
    ix, tx = (0.0, 0.56) if left else (0.5, 0.06)
    s = scene(f"story-{k}", 6000, [
        shape("bg", 0, 0, 1, 1, fill=PAPER, z=-10),
        image("picture", "{{story_" + str(k) + "_image}}", ix, 0, 0.5, 1, z=-5, pan="forward"),
        text("title", tx, 0.3, 0.38, "{{story_" + str(k) + "_title}}", 0.05, weight=800, color=INK, line_height=1.2, start_ms=300, reveal="words"),
        text("body", tx, 0.5, 0.38, "{{story_" + str(k) + "_text}}", 0.03, weight=500, color=SOFT, line_height=1.55, start_ms=900, enter=enter("slide_up", 600, "ease_out")),
        text("note", tx, 0.88, 0.38, "{{story_" + str(k) + "_note}}", 0.017, weight=400, color=SOFT, line_height=1.3, start_ms=1400, enter=enter("fade", 500)),
    ], narration=f"narration_story_{k}", transition_in=fade_in())
    return item("story", k, s)


def photo(k):
    s = scene(f"photo-{k}", 3200, [
        shape("bg", 0, 0, 1, 1, fill="#ffffff", z=-10),
        image("picture", "{{photo_" + str(k) + "}}", 0.1, 0.05, 0.8, 0.9, fit="contain", start_ms=0,
              keyframes=[{"at_ms": 0, "scale": 1.0, "ease": "ease_in_out"}, {"at_ms": 3200, "scale": 1.06}]),
    ], transition_in=fade_in())
    return item("photo", k, s)


def specs():
    layers = [
        shape("bg", 0, 0, 1, 1, fill=PAPER, z=-10),
        text("title", 0.08, 0.07, 0.84, "{{specs_title}}", 0.042, weight=800, color=INK, start_ms=100, enter=enter("fade", 400)),
    ]
    for k in range(1, SPECS + 1):
        y = 0.17 + (k - 1) * 0.072
        row = [
            text(f"k-{k}", 0.08, y + 0.012, 0.26, "{{spec_" + str(k) + "_label}}", 0.024, weight=700, color=SOFT, start_ms=250 + (k - 1) * 120, enter=enter("fade", 300)),
            text(f"v-{k}", 0.34, y + 0.012, 0.58, "{{spec_" + str(k) + "_value}}", 0.024, weight=600, color=INK, start_ms=300 + (k - 1) * 120, enter=enter("fade", 300)),
        ]
        layers += [item("spec", k, l) if k > 1 else l for l in row]
    layers.append(note("note", "specs_note", y=0.9))
    return {**scene("specs", 8000, layers, narration="narration_specs", transition_in=fade_in()), "$item": "spec.1"}


def closing():
    return scene("closing", 7000, [
        image("picture", "{{closing_image}}", 0, 0, 1, 1, z=-10, pan="forward"),
        shape("shade", 0.5, 0, 0.5, 1, fill=DARK, opacity=0.62, z=-5),
        text("brand", 0.56, 0.2, 0.38, "{{brand}}", 0.03, weight=700, color="#e9dfd2", start_ms=200, enter=enter("fade", 500)),
        text("name", 0.56, 0.27, 0.38, "{{name}}", 0.05, weight=800, color="#ffffff", line_height=1.15, start_ms=400, enter=enter("slide_up", 600, "ease_out")),
        text("price", 0.56, 0.48, 0.38, "{{closing_price}}", 0.05, weight=900, color="#ffffff", start_ms=900, enter=enter("pop", 500, "back_out")),
        text("cta", 0.56, 0.62, 0.38, "{{cta}}", 0.034, weight=800, align="center", color="#ffffff",
             background={"color": ACCENT, "padding": 0.6, "radius": 0.5}, start_ms=1400, enter=enter("pop", 500, "back_out")),
        text("shop", 0.56, 0.76, 0.38, "{{shop}}", 0.026, weight=600, color="#e9dfd2", line_height=1.4, start_ms=1800, enter=enter("fade", 500)),
    ], narration="narration_closing", transition_in=fade_in())


# ---- slots ---------------------------------------------------------------------------------------

def slot(id_, label, kind, example, hint, **kw):
    s = {"id": id_, "label": label, "kind": kind, "example": example, "hint": hint}
    s.update(kw)
    return s


def spoken(id_, label, example=""):
    return slot(id_, label, "text", example, "Spoken over this part. Left empty: no narration.", max=160, required=False, spoken=True)


def note_slot(id_, label):
    return slot(id_, label, "text", "", "A footnote the claims here need (※本公司调查…), as the page writes it.", max=90, required=False)


EX = {
    "features": [("大风量速干", "2.7㎥/分", "强劲气流，快速带走水分。"), ("温和加热", "", "热量均匀，不伤发质。"), ("离子护理", "", "抑制毛躁，顺滑有光泽。"),
                 ("智能感应", "", "自动调节风量，省心省力。"), ("轻量设计", "约392g", "长时间使用也不累。"), ("易于清洁", "", "进气口可拆卸。")],
}


def slots():
    s = [
        slot("brand", "Brand", "text", "BRAND", "The maker or the shop.", max=24),
        slot("name", "Product name", "text", "Silk Dryer", "The product's name (two lines at most).", max=36),
        slot("catch", "Line that sells it", "text", "速干与光泽，一次拥有。", "One line from the page: why it is worth it.", max=40),
        slot("hero_image", "Opening picture", "image", "assets/photo-1.jpg", "The product in use, or its best picture; it fills the screen."),
        spoken("narration_opening", "Spoken opening"),
        slot("concept_image", "Concept picture", "image", "assets/photo-2.jpg", "A cut-out of the product or a person with it; shown whole."),
    ]
    for k in range(1, CONCEPT + 1):
        s.append(slot(f"concept_{k}", f"Concept line {k}", "text", ["把每天的吹发时光", "变成幸福的享受。", "从今天开始。"][k - 1], "A short line of the brand's words.", max=22))
    s += [
        spoken("narration_concept", "Spoken concept"),
        slot("price_image", "Price picture", "image", "assets/photo-3.jpg", "The product, its colours side by side if there are several."),
        slot("label_price", "Word for price", "text", "价格", "The heading over the price.", max=12),
        slot("price", "Price (number)", "number", 49500, "The price as a number (the lowest when there are several).", min=0, max=100000000),
        slot("price_prefix", "Before the price", "text", "¥", "The currency sign before the number, or nothing.", max=4, required=False),
        slot("price_suffix", "After the price", "text", "", "What follows the number (起, 円, tax).", max=10, required=False),
        slot("price_note", "Price note", "text", "含税 · 2年保修", "Tax, other versions' prices, warranty: one line or two.", max=60, required=False),
        slot("label_options", "Word for options", "text", "颜色", "The heading over the colours or sizes.", max=12),
    ]
    for k in range(1, OPTIONS + 1):
        s.append(slot(f"option_{k}", f"Option {k}", "text", ["银色", "棕色", "白色", "黑色"][k - 1], "A colour or a size.", max=12))
    s += [
        spoken("narration_price", "Spoken price"),
        slot("proof_image", "Proof picture", "image", "assets/photo-4.jpg", "Behind the number (dimmed)."),
        slot("proof_number", "Proof number", "number", 102, "One number that proves it (the page's).", min=0, max=100000000),
        slot("proof_unit", "After the number", "text", "位", "Its unit.", max=8, required=False),
        slot("proof_label", "What the number says", "text", "发型师亲身体验认可", "What it counts.", max=30),
        note_slot("proof_note", "Proof footnote"),
        spoken("narration_proof", "Spoken proof"),
        slot("label_features", "Word for features", "text", "FEATURES", "The heading over the feature list.", max=20),
        spoken("narration_overview", "Spoken overview"),
    ]
    for k in range(1, FEATURES + 1):
        t, st, b = EX["features"][k - 1]
        s += [
            slot(f"feature_{k}_image", f"Feature {k} picture", "image", f"assets/photo-{(k % 6) + 1}.jpg", "What shows this feature; it fills half the screen and pans."),
            slot(f"feature_{k}_title", f"Feature {k}", "text", t, "The feature in a few words.", max=18),
            slot(f"feature_{k}_stat", f"Feature {k} number", "text", st, "A number that shows it (2.7㎥/分, 392g), or nothing.", max=14, required=False),
            slot(f"feature_{k}_body", f"Feature {k} words", "text", b, "One or two sentences from the page.", max=70),
            note_slot(f"feature_{k}_note", f"Feature {k} footnote"),
            spoken(f"narration_feature_{k}", f"Spoken feature {k}"),
        ]
    for which in ("a", "b"):
        s += [
            slot(f"cards_{which}_title", f"Cards {which.upper()} heading", "text", "三种模式" if which == "a" else "三种风嘴", "What the cards are (modes, attachments, steps)." + (" A different set from Cards A." if which == "b" else ""), max=24),
            slot(f"cards_{which}_image", f"Cards {which.upper()} picture", "image", "assets/photo-5.jpg", "Shown whole beside the cards."),
        ]
        for k in range(1, CARDS + 1):
            s += [
                slot(f"card_{which}_{k}_title", f"Card {which.upper()}{k}", "text", f"项目 {k}", f"A card's heading: one of the things cards_{which}_title names (one card each).", max=18),
                slot(f"card_{which}_{k}_body", f"Card {which.upper()}{k} words", "text", "一句话说明。", f"One sentence about this card of cards_{which}_title.", max=60),
            ]
        s += [note_slot(f"cards_{which}_note", f"Cards {which.upper()} footnote"), spoken(f"narration_cards_{which}", f"Spoken cards {which.upper()}")]
    s.append(slot("functions_title", "Functions heading", "text", "FUNCTIONS", "The heading over the function grid.", max=24))
    for k in range(1, FUNCTIONS + 1):
        s += [
            slot(f"function_{k}_image", f"Function {k} picture", "image", f"assets/photo-{((k + 2) % 6) + 1}.jpg", "A small picture for this function."),
            slot(f"function_{k}_label", f"Function {k}", "text", f"功能 {k}", "The function in a few words.", max=16),
        ]
    s += [note_slot("functions_note", "Functions footnote"), spoken("narration_functions", "Spoken functions")]
    for k in range(1, REVIEWS + 1):
        s += [
            slot(f"review_{k}_quote", f"Review {k}", "text", "用了就回不去了，头发顺滑了很多。", "What they said, from the page (shortened only where it says so).", max=90),
            slot(f"review_{k}_name", f"Reviewer {k}", "text", "某某", "Their name, as the page gives it.", max=24),
            slot(f"review_{k}_role", f"Reviewer {k} role", "text", "发型师", "Who they are.", max=30, required=False),
            spoken(f"narration_review_{k}", f"Spoken review {k}"),
        ]
    s.append(note_slot("reviews_note", "Reviews footnote"))
    for k in range(1, STORIES + 1):
        s += [
            slot(f"story_{k}_image", f"Story {k} picture", "image", "assets/photo-6.jpg", "The story's picture."),
            slot(f"story_{k}_title", f"Story {k}", "text", "精致礼盒", "A heading.", max=20),
            slot(f"story_{k}_text", f"Story {k} words", "text", "以适合送礼的礼盒配送。", "One or two sentences.", max=70),
            note_slot(f"story_{k}_note", f"Story {k} footnote"),
            spoken(f"narration_story_{k}", f"Spoken story {k}"),
        ]
    for k in range(1, PHOTOS + 1):
        s.append(slot(f"photo_{k}", f"Photo {k}", "image", f"assets/photo-{(k % 6) + 1}.jpg", "A product photo; shown whole on white."))
    s.append(slot("specs_title", "Specs heading", "text", "产品规格", "The heading over the spec table.", max=20))
    for k in range(1, SPECS + 1):
        s += [
            slot(f"spec_{k}_label", f"Spec {k}", "text", ["型号", "重量", "功率", "尺寸", "附件", "电源", "电源线", "温度", "风量", "保修"][k - 1], "A row's name.", max=10),
            slot(f"spec_{k}_value", f"Spec {k} value", "text", "—", "Its value, as the page gives it.", max=50),
        ]
    s += [
        note_slot("specs_note", "Specs footnote"),
        spoken("narration_specs", "Spoken specs"),
        slot("closing_image", "Closing picture", "image", "assets/photo-1.jpg", "The product, in a setting; fills the screen."),
        slot("closing_price", "Closing price line", "text", "¥49,500", "The price as it should read.", max=24, required=False),
        slot("cta", "Call to action", "text", "立即购买", "What to do.", max=16),
        slot("shop", "Where to buy", "text", "官方网店", "The shop or its address.", max=50),
        spoken("narration_closing", "Spoken closing"),
        slot("accent_color", "Accent color", "color", "#87583a", "Numbers, titles, buttons."),
    ]
    return s


def group(id_, label, item_name, items, min_=1):
    g = {"id": id_, "label": label, "item": item_name, "items": items}
    if min_ != 1:
        g["min"] = min_
    return g


def main():
    DIR.mkdir(parents=True, exist_ok=True)
    groups = [
        group("concept", "Concept lines", "line", [[f"concept_{k}"] for k in range(1, CONCEPT + 1)]),
        group("option", "Options", "option", [[f"option_{k}"] for k in range(1, OPTIONS + 1)]),
        group("proof", "Proof number", "number", [["proof_image", "proof_number", "proof_unit", "proof_label", "proof_note", "narration_proof"]], 0),
        group("feature", "Features", "feature", [[f"feature_{k}_image", f"feature_{k}_title", f"feature_{k}_stat", f"feature_{k}_body", f"feature_{k}_note", f"narration_feature_{k}"] for k in range(1, FEATURES + 1)]),
        *[group(f"cards_{w}", f"Cards {w.upper()}", "card", [[f"card_{w}_{k}_title", f"card_{w}_{k}_body"] for k in range(1, CARDS + 1)], 0) for w in ("a", "b")],
        group("function", "Functions", "function", [[f"function_{k}_image", f"function_{k}_label"] for k in range(1, FUNCTIONS + 1)], 0),
        group("review", "Reviews", "review", [[f"review_{k}_quote", f"review_{k}_name", f"review_{k}_role", f"narration_review_{k}"] for k in range(1, REVIEWS + 1)], 0),
        group("story", "Stories", "story", [[f"story_{k}_image", f"story_{k}_title", f"story_{k}_text", f"story_{k}_note", f"narration_story_{k}"] for k in range(1, STORIES + 1)], 0),
        group("photo", "Photos", "photo", [[f"photo_{k}"] for k in range(1, PHOTOS + 1)], 0),
        group("spec", "Specs", "row", [[f"spec_{k}_label", f"spec_{k}_value"] for k in range(1, SPECS + 1)], 0),
    ]
    meta = {
        "schema": "vimmer-template/1",
        "id": "product-showcase",
        "name": "Product showcase",
        "description": "A landscape product video of one to two and a half minutes, made from a product page: the opening, the brand's concept, price and colours, one number that proves it, every feature in its own scene with its footnote, modes and attachments as cards, a grid of functions, reviews, stories, product photos, the spec table and the call to buy. Every part but the opening, concept, price, features and closing can be left out; every scene can be narrated.",
        "orientation": "landscape",
        "duration_s": 150,
        "summary": "A full product video from its page: features, functions, reviews, specs.",
        "good_for": ["Product pages", "Online shops", "Product launches"],
        "poster_ms": 2600,
        "limits": "full-width",
        "guidance": "Write a product video in the language of the page, using only what the page and the shop's data say: never invent numbers, awards, reviews or features. A claim keeps the footnote the page gives it (※本公司调查 …) in the matching note field. Reviews are quoted as the page quotes them, with the name and role it gives. Narration is spoken, one or two short sentences per part, adding to what is on screen rather than reading it out.",
        "slots": slots(),
        "groups": groups,
    }
    scenes = [opening(), concept(), price(), proof(), overview(), *[feature(k) for k in range(1, FEATURES + 1)], cards("a"), cards("b"), functions(),
              *[review(k) for k in range(1, REVIEWS + 1)], *[story(k) for k in range(1, STORIES + 1)], *[photo(k) for k in range(1, PHOTOS + 1)], specs(), closing()]
    timeline = {"fps": 30, "resolution": {"width": 1920, "height": 1080}, "subtitles": [],
                "music": {"pick": {"mood": "calm"}, "volume": 0.22, "fade_in_ms": 1200, "fade_out_ms": 3000}, "scenes": scenes}
    (DIR / "template.json").write_text(json.dumps(meta, ensure_ascii=False, indent=2) + "\n")
    (DIR / "timeline.json").write_text(json.dumps(timeline, ensure_ascii=False, indent=2) + "\n")
    print("wrote", DIR / "template.json", DIR / "timeline.json")


if __name__ == "__main__":
    main()
