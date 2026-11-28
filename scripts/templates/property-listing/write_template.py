#!/usr/bin/env python3
"""Writes templates/property-listing (template.json and timeline.json): a vertical video for one
property listing, meant to be made in batches from a table (`vimmer template batch`), one row per
listing.

Six parts, about 36 s with six pictures: the building with its name and the line that sells it,
the rent counting up with the layout and size, the pictures (two to five more, from the table), how
to get there, three reasons to live there, and whom to call. The words on screen that are not
data (家賃, アクセス…) are slots too, so the same template serves listings in any language; the
examples are Japanese. Run from the repository root:

    python3 scripts/templates/property-listing/write_template.py
"""
import json
from pathlib import Path

DIR = Path("templates/property-listing")
ACCENT = "{{accent_color}}"
INK = "#1f2a26"
SOFT = "#5d6b66"
PAPER = "#f7f4ee"
PHOTOS = 8  # pictures after the first (the first is the cover): up to nine in all
FACTS = 4  # label and value pairs under the rent
FEATURES = 8  # feature tags


def text(id_, x, y, w, t, size, **kw):
    out = {"id": id_, "kind": "text", "x": x, "y": y, "width": w, "text": t, "font_size": size, "align": "left"}
    out.update(kw)
    return out


def shape(id_, x, y, w, h, **kw):
    out = {"id": id_, "kind": "shape", "x": x, "y": y, "width": w, "height": h}
    out.update(kw)
    return out


def scene(id_, ms, layers, **kw):
    out = {"id": id_, "duration_ms": ms, "text": None, "highlights": [], "image": None, "motion": "static", "audio": None, "layers": layers}
    out.update(kw)
    return out


def enter(kind, ms=500, ease=None):
    e = {"kind": kind, "duration_ms": ms}
    if ease:
        e["ease"] = ease
    return e


def pan(src, forward=True):
    """A listing picture filling the frame and moving across what is cropped off (`pan`): a wide
    one from side to side, a tall one from top to bottom, whatever its size."""
    return {"id": "picture", "kind": "image", "src": src, "x": 0, "y": 0, "width": 1, "height": 1, "z": -10, "pan": "forward" if forward else "back"}


def chip(id_, x, y, w, t, start, size=0.026, color="#ffffff", bg=ACCENT, align="center"):
    return text(id_, x, y, w, t, size, weight=700, align=align, color=color, background={"color": bg, "padding": 0.45, "radius": 0.4}, start_ms=start, enter=enter("pop", 450, "back_out"))


def cover():
    return scene(
        "cover",
        4800,
        [
            pan("{{photo_1}}"),
            shape("shade", 0, 0.5, 1, 0.5, fill="#0d1512", opacity=0.62, z=-1),
            chip("badge", 0.06, 0.06, 0.3, "{{badge}}", 200, size=0.022, align="left"),
            text("kana", 0.07, 0.565, 0.86, "{{kana}}", 0.024, weight=500, color="#e6efe9", start_ms=400, enter=enter("fade", 500)),
            text("name", 0.07, 0.59, 0.86, "{{name}}", 0.06, weight=800, color="#ffffff", line_height=1.1, start_ms=500, reveal="words"),
            chip("area", 0.07, 0.75, 0.5, "{{area}}", 1100, size=0.024, align="left"),
            text("catch", 0.07, 0.805, 0.86, "{{catch}}", 0.032, weight=700, color="#ffffff", line_height=1.3, start_ms=1000, enter=enter("slide_up", 600, "ease_out")),
        ],
        narration={"voice": None, "text": "{{narration_intro}}"},
    )


def rent():
    return scene(
        "rent",
        4200,
        [
            shape("bg", 0, 0, 1, 1, fill=PAPER, z=-10),
            shape("blob", 0.78, 0.2, 0.7, 0.4, shape="ellipse", anchor="center", fill=ACCENT, opacity=0.12, z=-9,
                  keyframes=[{"at_ms": 0, "scale": 0.9, "ease": "ease_in_out"}, {"at_ms": 4200, "scale": 1.08}]),
            text("label", 0.08, 0.27, 0.84, "{{label_rent}}", 0.03, weight=700, color=SOFT, start_ms=100, enter=enter("fade", 400)),
            {"id": "rent", "kind": "counter", "x": 0.08, "y": 0.31, "width": 0.84, "from": 0, "to": "{{rent}}", "duration_ms": 1100, "ease": "ease_out",
             "suffix": "{{rent_suffix}}", "separator": ",", "font_size": 0.085, "weight": 900, "align": "left", "color": ACCENT, "start_ms": 250},
            text("fee", 0.08, 0.42, 0.84, "{{fee}}", 0.026, weight=500, color=SOFT, start_ms=800, enter=enter("fade", 400)),
            shape("rule", 0.08, 0.47, 0.84, 0, shape="line", stroke="#d9d2c4", stroke_width=0.003, start_ms=1400, enter=enter("slide_right", 500)),
            *facts(),
            chip("units", 0.08, 0.75, 0.6, "{{units}}", 2600, size=0.024, align="left"),
        ],
        transition_in={"kind": "slide_up", "duration_ms": 500},
    )


def facts():
    """Up to four label / value pairs in two columns (間取り 2DK, 床面積 46㎡, 階数, 敷金…)."""
    out = []
    for i in range(FACTS):
        x, y = 0.08 + (i % 2) * 0.44, 0.5 + (i // 2) * 0.11
        item = {"$item": f"fact.{i + 1}"} if i > 0 else {}
        out.append({**text(f"fact-label-{i + 1}", x, y, 0.4, f"{{{{fact_label_{i + 1}}}}}", 0.022, weight=700, color=SOFT, start_ms=1500 + i * 200, enter=enter("fade", 400)), **item})
        out.append({**text(f"fact-{i + 1}", x, y + 0.03, 0.4, f"{{{{fact_{i + 1}}}}}", 0.04, weight=800, color=INK, start_ms=1600 + i * 200, enter=enter("slide_up", 500, "ease_out")), **item})
    return out


def plan():
    """The floor plan, whole, on white (never cropped)."""
    return {
        **scene(
            "plan",
            4200,
            [
                shape("bg", 0, 0, 1, 1, fill="#ffffff", z=-10),
                text("label", 0.08, 0.1, 0.84, "{{label_plan}}", 0.03, weight=700, color=SOFT, start_ms=100, enter=enter("fade", 400)),
                text("plan-caption", 0.08, 0.135, 0.84, "{{plan_caption}}", 0.042, weight=800, color=INK, start_ms=250, enter=enter("slide_up", 500, "ease_out")),
                {"id": "plan", "kind": "image", "src": "{{floor_plan}}", "fit": "contain", "x": 0.06, "y": 0.22, "width": 0.88, "height": 0.7, "start_ms": 300,
                 "enter": enter("fade", 600), "keyframes": [{"at_ms": 300, "scale": 0.96, "ease": "ease_out"}, {"at_ms": 4200, "scale": 1.0}]},
            ],
            transition_in={"kind": "fade", "duration_ms": 500},
        ),
        "$item": "plan.1",
    }


def features():
    """Up to eight feature tags in two columns."""
    layers = [
        shape("bg", 0, 0, 1, 1, fill=PAPER, z=-10),
        text("label", 0.08, 0.22, 0.84, "{{label_features}}", 0.03, weight=700, color=SOFT, start_ms=100, enter=enter("fade", 400)),
    ]
    for i in range(FEATURES):
        x, y = 0.08 + (i % 2) * 0.44, 0.29 + (i // 2) * 0.085
        tag = text(f"feature-{i + 1}", x, y, 0.4, f"{{{{feature_{i + 1}}}}}", 0.028, weight=700, align="center", color=INK,
                   background={"color": "#ffffff", "padding": 0.6, "radius": 0.5}, start_ms=300 + i * 180, enter=enter("pop", 450, "back_out"))
        layers.append({**tag, **({"$item": f"feature.{i + 1}"} if i > 0 else {})})
    return {**scene("features", 4600, layers, transition_in={"kind": "slide_up", "duration_ms": 500}), "$item": "feature.1"}


def photo(k):
    s = scene(
        f"photo-{k}",
        3600,
        [
            pan(f"{{{{photo_{k}}}}}", forward=k % 2 == 1),
            text("caption", 0.07, 0.82, 0.86, f"{{{{caption_{k}}}}}", 0.032, weight=700, align="left", color="#ffffff", line_height=1.25,
                 background={"color": "#0d1512cc", "padding": 0.5, "radius": 0.3}, start_ms=250, enter=enter("slide_up", 600, "ease_out")),
            text("index", 0.07, 0.06, 0.2, f"{k - 1:02d} / 0{{{{count.photo}}}}", 0.022, weight=700, color="#ffffff",
                 background={"color": "#0d1512cc", "padding": 0.45, "radius": 0.5}, start_ms=200, enter=enter("fade", 400)),
        ],
        transition_in={"kind": "fade", "duration_ms": 500},
    )
    if k > 3:
        s["$item"] = f"photo.{k - 1}"
    return s


def access():
    rows = []
    for i in range(3):
        y = 0.4 + i * 0.1
        item = {"$item": f"access.{i + 1}"} if i > 0 else {}
        rows.append({**shape(f"dot-{i + 1}", 0.08, y + 0.008, 0.016, 0.009, shape="ellipse", fill=ACCENT, start_ms=500 + i * 350, enter=enter("pop", 400, "back_out")), **item})
        rows.append({**text(f"access-{i + 1}", 0.12, y, 0.8, f"{{{{access_{i + 1}}}}}", 0.028, weight=600, color=INK, line_height=1.3, start_ms=550 + i * 350, enter=enter("slide_left", 500, "ease_out")), **item})
    return scene(
        "access",
        4500,
        [
            shape("bg", 0, 0, 1, 1, fill=PAPER, z=-10),
            text("label", 0.08, 0.27, 0.84, "{{label_access}}", 0.03, weight=700, color=SOFT, start_ms=100, enter=enter("fade", 400)),
            text("address", 0.08, 0.31, 0.84, "{{address}}", 0.046, weight=800, color=INK, line_height=1.2, start_ms=250, reveal="words"),
            *rows,
        ],
        transition_in={"kind": "slide_left", "duration_ms": 500},
    )


def points():
    layers = [
        shape("bg", 0, 0, 1, 1, fill="#1d2a24", z=-10),
        text("label", 0.08, 0.24, 0.84, "{{label_points}}", 0.03, weight=700, color="#a9c2b6", start_ms=100, enter=enter("fade", 400)),
    ]
    for i in range(3):
        y = 0.32 + i * 0.15
        item = {"$item": f"point.{i + 1}"} if i > 0 else {}
        layers.append({**text(f"num-{i + 1}", 0.08, y, 0.12, f"{i + 1}", 0.05, weight=900, color="#7fd1ae", start_ms=400 + i * 500, enter=enter("pop", 450, "back_out")), **item})
        layers.append({**text(f"point-{i + 1}", 0.2, y + 0.006, 0.72, f"{{{{point_{i + 1}}}}}", 0.032, weight=700, color="#ffffff", line_height=1.3, start_ms=500 + i * 500, enter=enter("slide_left", 500, "ease_out")), **item})
    return scene("points", 5600, layers, transition_in={"kind": "fade", "duration_ms": 500})


def contact():
    return scene(
        "contact",
        5200,
        [
            shape("bg", 0, 0, 1, 1, fill=PAPER, z=-10),
            shape("band", 0, 0, 1, 0.3, fill=ACCENT, z=-9),
            text("perks", 0.08, 0.11, 0.84, "{{perks}}", 0.03, weight=800, align="center", color="#ffffff", line_height=1.35, start_ms=200, reveal="words"),
            text("cta", 0.08, 0.38, 0.84, "{{cta}}", 0.03, weight=700, align="center", color=SOFT, start_ms=600, enter=enter("fade", 400)),
            text("shop", 0.08, 0.44, 0.84, "{{shop}}", 0.038, weight=800, align="center", color=INK, start_ms=800, enter=enter("slide_up", 500, "ease_out")),
            text("phone", 0.06, 0.51, 0.88, "{{phone}}", 0.054, weight=900, align="center", color=ACCENT, start_ms=1100, enter=enter("pop", 500, "back_out")),
            text("hours", 0.08, 0.6, 0.84, "{{hours}}", 0.024, weight=500, align="center", color=SOFT, line_height=1.4, start_ms=1500, enter=enter("fade", 400)),
            text("name", 0.08, 0.86, 0.84, "{{name}}", 0.026, weight=700, align="center", color=SOFT, start_ms=1800, enter=enter("fade", 500)),
        ],
        transition_in={"kind": "slide_up", "duration_ms": 500},
        narration={"voice": None, "text": "{{narration_end}}"},
    )


def slot(id_, label, kind, example, hint, **kw):
    s = {"id": id_, "label": label, "kind": kind, "example": example, "hint": hint}
    s.update(kw)
    return s


FACT_EXAMPLES = [("間取り", "2DK"), ("床面積", "46㎡"), ("階数", "6階 / 11階"), ("敷金", "2か月")]
FEATURE_EXAMPLES = ["バス・トイレ別", "南向き", "エアコン", "追い焚き", "2階以上", "敷地内駐車場", "独立洗面所", "エレベーター"]
PHOTO_EXAMPLES = ["陽当たりのいいリビング", "使いやすいキッチン", "すぐそばに大きな公園", "駅前には商店街", "高台からの眺め"]


def slots():
    s = [
        slot("name", "Property name", "text", "希望ヶ丘", "The listing's name, as on the listing (two lines at most).", max=16),
        slot("kana", "Reading", "text", "きぼうがおか", "How the name is read (kana), shown small above it.", max=30, required=False),
        slot("area", "Area", "text", "東京都世田谷区", "Prefecture and city or ward.", max=24),
        slot("catch", "Line that sells it", "text", "「新宿」駅まで直通。緑に囲まれた街。", "One short line from the listing: what makes it worth a look.", max=34),
        slot("badge", "Badge", "text", "UR賃貸住宅", "A small label at the top: the brand or the kind of listing.", max=16, required=False),
        slot("photo_1", "Cover picture", "image", "assets/photo-1.jpg", "The building or the best picture; it fills the screen."),
        slot("label_rent", "Word for rent", "text", "家賃", "The heading over the rent, in the video's language.", max=12),
        slot("rent", "Rent (number)", "number", 76100, "The rent as a number (the lowest, when it is a range).", min=0, max=100000000),
        slot("rent_suffix", "After the rent", "text", "円～", "What follows the number: the currency, and ～ for 'from'.", max=8),
        slot("fee", "Fees line", "text", "共益費 3,600円", "Service charges or other costs, one line.", max=40, required=False),
    ]
    for i, (label, value) in enumerate(FACT_EXAMPLES, start=1):
        s.append(slot(f"fact_label_{i}", f"Fact {i} heading", "text", label, "A short heading: layout, size, floor, deposit…", max=10))
        s.append(slot(f"fact_{i}", f"Fact {i}", "text", value, "Its value, as the listing gives it.", max=14))
    s += [
        slot("units", "Extra fact", "text", "入居可能時期 随時", "One more fact as a tag: when it is free, number of units, year built…", max=24, required=False),
        slot("label_plan", "Word for floor plan", "text", "間取り図", "The heading over the floor plan.", max=12),
        slot("plan_caption", "Floor plan line", "text", "2DK / 46㎡", "The layout and size, above the plan.", max=24, required=False),
        slot("floor_plan", "Floor plan", "image", "assets/plan.png", "The floor plan; it is shown whole on white."),
        slot("label_features", "Word for features", "text", "設備・特徴", "The heading over the feature tags.", max=16),
    ]
    for i, f in enumerate(FEATURE_EXAMPLES, start=1):
        s.append(slot(f"feature_{i}", f"Feature {i}", "text", f, "A feature of the room, in a few words.", max=14))
    for k in range(2, PHOTOS + 2):
        ex = f"assets/photo-{2 + (k - 2) % 5}.jpg"
        s.append(slot(f"photo_{k}", f"Picture {k}", "image", ex, "A picture of the rooms, the building or the neighbourhood."))
        s.append(slot(f"caption_{k}", f"Caption {k}", "text", PHOTO_EXAMPLES[(k - 2) % len(PHOTO_EXAMPLES)], "What the picture shows, in a few words.", max=24, required=False))
    s += [
        slot("label_access", "Word for access", "text", "アクセス", "The heading over the address and the trains.", max=12),
        slot("address", "Address", "text", "世田谷区船橋6ほか", "The address, as much as the listing gives.", max=30),
        slot("access_1", "Access 1", "text", "小田急線「千歳船橋」駅 バス4～10分", "A station and how long it takes.", max=34),
        slot("access_2", "Access 2", "text", "京王線「八幡山」駅 バス5～8分", "Another way to get there.", max=34),
        slot("access_3", "Access 3", "text", "「千歳船橋」駅 徒歩16～20分", "A third way to get there.", max=34),
        slot("label_points", "Word for highlights", "text", "おすすめポイント", "The heading over the three highlights.", max=16),
        slot("point_1", "Highlight 1", "text", "新宿まで乗り換えなし", "A reason to live there, from the listing.", max=22),
        slot("point_2", "Highlight 2", "text", "芦花公園など緑がいっぱい", "Another reason.", max=22),
        slot("point_3", "Highlight 3", "text", "小・中学校がすぐ近く", "A third reason.", max=22),
        slot("perks", "Terms that sell", "text", "礼金・仲介手数料・更新料・保証人 ナシ", "The terms worth saying out loud, one line.", max=40, required=False),
        slot("cta", "Call to action", "text", "お問い合わせはこちら", "What to do next.", max=24),
        slot("shop", "Shop or agent", "text", "UR賃貸ショップ経堂", "Who to contact.", max=24),
        slot("phone", "Phone", "text", "03-5450-2071", "The number to call.", max=20),
        slot("hours", "Hours", "text", "10:00～18:00（水曜定休）", "Opening hours or another line.", max=40, required=False),
        slot("narration_intro", "Spoken opening", "text", "", "Spoken over the first part. Left empty: no narration.", max=120, required=False, spoken=True),
        slot("narration_end", "Spoken ending", "text", "", "Spoken over the last part. Left empty: no narration.", max=120, required=False, spoken=True),
        slot("accent_color", "Accent color", "color", "#237a5c", "Tags, the rent, the phone number."),
    ]
    return s


def main():
    DIR.mkdir(parents=True, exist_ok=True)
    meta = {
        "schema": "vimmer-template/1",
        "id": "property-listing",
        "name": "Property listing",
        "description": "A vertical video for one property listing or room: the building with its name and the line that sells it, the rent counting up with up to four facts (layout, size, floor, deposit), the floor plan, up to eight more pictures (rooms, bath, view) that pan across, up to eight feature tags, how to get there, three highlights, and whom to call. About 60 seconds with every part; the parts a listing has no data for are left out. Made to be filled from a table, one row per listing (vimmer template batch); every heading is a field, so it works in any language.",
        "orientation": "portrait",
        "duration_s": 60,
        "summary": "One listing or room: rent and facts, floor plan, pictures, features, access, who to call.",
        "good_for": ["Real estate listings", "Rentals", "Videos from a table"],
        "poster_ms": 2600,
        "guidance": "Write a short, factual video for one property listing, in the language of the description. Use only facts the description gives (name, area, rent, layout, size, access, terms, contact); never invent numbers, distances or features. The catch line and the highlights come from what the description says makes the place good. Captions say plainly what a picture shows. Leave optional fields empty when the description does not say.",
        "slots": slots(),
        "groups": [
            {"id": "photo", "label": "Pictures", "item": "picture", "min": 2, "items": [[f"photo_{k}", f"caption_{k}"] for k in range(2, PHOTOS + 2)]},
            {"id": "fact", "label": "Facts", "item": "fact", "items": [[f"fact_label_{i}", f"fact_{i}"] for i in range(1, FACTS + 1)]},
            {"id": "plan", "label": "Floor plan", "item": "floor plan", "min": 0, "items": [["floor_plan", "plan_caption"]]},
            {"id": "feature", "label": "Features", "item": "feature", "min": 0, "items": [[f"feature_{i}"] for i in range(1, FEATURES + 1)]},
            {"id": "access", "label": "Ways to get there", "item": "way", "items": [[f"access_{i}"] for i in range(1, 4)]},
            {"id": "point", "label": "Highlights", "item": "highlight", "items": [[f"point_{i}"] for i in range(1, 4)]},
        ],
    }
    scenes = [cover(), rent(), plan(), *[photo(k) for k in range(2, PHOTOS + 2)], features(), access(), points(), contact()]
    timeline = {
        "fps": 30,
        "resolution": {"width": 1080, "height": 1920},
        "subtitles": [],
        "music": {"pick": {"mood": "upbeat"}, "volume": 0.25, "fade_in_ms": 800, "fade_out_ms": 2000},
        "scenes": scenes,
    }
    (DIR / "template.json").write_text(json.dumps(meta, ensure_ascii=False, indent=2) + "\n")
    (DIR / "timeline.json").write_text(json.dumps(timeline, ensure_ascii=False, indent=2) + "\n")
    print("wrote", DIR / "template.json", DIR / "timeline.json")


if __name__ == "__main__":
    main()
