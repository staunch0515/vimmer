"""Writes templates/talking-head and templates/footage-montage (template.json and timeline.json):
the two templates built on the user's own video clips (video slots) with optional parts (groups).

Edit this file and run it again rather than editing the JSON by hand. Their placeholder clips are
made by scripts/templates/clips/make_placeholder_clips.py. Run from anywhere:

    python3 scripts/templates/write_video_templates.py
"""
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2] / "templates"


def dump(path, obj):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(obj, indent=2, ensure_ascii=False) + "\n")


def scene(id_, ms, layers, transition=None, sfx=None, **extra):
    s = {"id": id_, "duration_ms": ms, "text": None, "highlights": [], "image": None, "motion": "static", "audio": None}
    s.update(extra)
    if transition:
        s["transition_in"] = transition
    if sfx:
        s["sfx"] = sfx
    s["layers"] = layers
    return s


def kf(at, ease=None, **v):
    k = {"at_ms": at, **v}
    if ease:
        k["ease"] = ease
    return k


def text(id_, x, y, w, t, size, **o):
    return {"id": id_, "kind": "text", "x": x, "y": y, "width": w, "text": t, "font_size": size, **o}


def rect(id_, x, y, w, h, **o):
    return {"id": id_, "kind": "shape", "x": x, "y": y, "width": w, "height": h, **o}


def line(id_, x, y, w, color, width, **o):
    return {"id": id_, "kind": "shape", "shape": "line", "x": x, "y": y, "width": w, "height": 0, "stroke": color, "stroke_width": width, **o}


def item(obj, group, k):
    """`obj` used only when `group` has at least `k` items."""
    return {"$item": f"{group}.{k}", **obj}


def slot(id_, label, kind, example, hint, **o):
    s = {"id": id_, "label": label, "kind": kind}
    if "max" in o:
        s["max"] = o.pop("max")
    s["example"] = example
    s["hint"] = hint
    s.update(o)
    return s


def fade(ms):
    return {"kind": "fade", "duration_ms": ms}


ACC = "{{accent_color}}"


# ------------------------------------------------------------------ talking head (9:16)
def talking_head():
    """The user's recording is the picture and the sound. The template fixes how each clip plays
    (its own sound at full volume, the scene as long as the clip, no trims: those belong to the
    file) and draws around it: a title card, a lower third, key-point cards between takes, an end."""
    D = ROOT / "talking-head"
    BG, INK, SOFT = "#111114", "#f5f5f4", "#a8a29e"
    W = 1080 / 1920  # a square box in 9:16: (w, w * W)
    POINTS = 3

    def clip(src):
        # Its own sound, the whole file, cropped to fill; the scene lasts as long as the clip.
        return {"src": src, "volume": 1, "fit": "cover"}

    title = [
        rect("bg", 0, 0, 1, 1, fill=BG, z=-10),
        {"id": "glow", "kind": "shape", "shape": "ellipse", "x": 0.78, "y": 0.2, "width": 0.7, "height": 0.7 * W, "anchor": "center", "z": -9,
         "fill": ACC, "opacity": 0.22, "keyframes": [kf(0, "ease_in_out", scale=0.9), kf(3200, scale=1.1)]},
        # The title takes up to four lines (48 characters) above the rule.
        text("kicker", 0.08, 0.26, 0.84, "{{kicker}}", 0.03, weight=700, align="left", color=ACC, start_ms=200,
             enter={"kind": "slide_up", "duration_ms": 500, "ease": "ease_out"}),
        text("title", 0.08, 0.3, 0.84, "{{title}}", 0.064, weight=900, align="left", color=INK, line_height=1.08, reveal="words", start_ms=400),
        line("rule", 0.08, 0.64, 0.22, ACC, 0.007, start_ms=1300, enter={"kind": "slide_right", "duration_ms": 500, "ease": "back_out"}),
        text("name", 0.08, 0.665, 0.84, "{{speaker_name}}", 0.03, weight=700, align="left", color=SOFT, start_ms=1500,
             enter={"kind": "fade", "duration_ms": 500}),
    ]
    scenes = [scene("title", 3200, title, sfx=[{"src": "assets/sfx/whoosh.wav", "at_ms": 300, "volume": 0.5}])]

    # The opening take, with the speaker's name as a lower third for its first seconds.
    lower = [
        rect("lt-box", 0.06, 0.70, 0.62, 0.082, fill="#0b0b0dd9", corner_radius=0.008, start_ms=500, end_ms=5200,
             enter={"kind": "slide_right", "duration_ms": 500, "ease": "ease_out"}, exit={"kind": "fade", "duration_ms": 400}),
        rect("lt-bar", 0.06, 0.70, 0.014, 0.082, fill=ACC, start_ms=500, end_ms=5200,
             enter={"kind": "slide_right", "duration_ms": 500, "ease": "ease_out"}, exit={"kind": "fade", "duration_ms": 400}),
        text("lt-name", 0.095, 0.708, 0.56, "{{speaker_name}}", 0.03, weight=800, align="left", color="#ffffff", start_ms=650, end_ms=5200,
             enter={"kind": "fade", "duration_ms": 400}, exit={"kind": "fade", "duration_ms": 400}),
        text("lt-role", 0.095, 0.745, 0.56, "{{speaker_role}}", 0.021, weight=600, align="left", color="#d6d3d1", start_ms=800, end_ms=5200,
             enter={"kind": "fade", "duration_ms": 400}, exit={"kind": "fade", "duration_ms": 400}),
    ]
    scenes.append(scene("talk", 2000, lower, transition=fade(400), duration_mode="clip", video=clip("{{clip_intro}}")))

    # Each key point: a card, then its take with the point pinned at the top.
    for k in range(1, POINTS + 1):
        n = f"{k:02d}"
        card = [
            rect("bg", 0, 0, 1, 1, fill=ACC, z=-10),
            rect("shade", 0, 0.62, 1, 0.38, fill="#00000026", z=-9),
            text("num", 0.08, 0.26, 0.6, n, 0.2, weight=900, align="left", color="#ffffff", start_ms=100,
                 enter={"kind": "pop", "duration_ms": 500, "ease": "elastic_out"}),
            text("headline", 0.08, 0.47, 0.84, "{{point_%d_title}}" % k, 0.068, weight=900, align="left", color="#ffffff", line_height=1.08,
                 reveal="words", start_ms=350),
        ]
        scenes.append(item(scene(f"card-{k}", 2200, card, transition={"kind": "slide_left", "duration_ms": 350},
                                 sfx=[{"src": "assets/sfx/click.wav", "on": {"layer": "num", "event": "enter"}, "volume": 0.5}]), "point", k))
        pinned = [
            rect("pin-box", 0.06, 0.06, 0.88, 0.07, fill="#0b0b0dd9", corner_radius=0.01, enter={"kind": "slide_down", "duration_ms": 400, "ease": "ease_out"}),
            text("pin-num", 0.09, 0.077, 0.1, n, 0.03, weight=900, align="left", color=ACC, enter={"kind": "fade", "duration_ms": 400}),
            text("pin-text", 0.19, 0.079, 0.72, "{{point_%d_title}}" % k, 0.026, weight=700, align="left", color="#ffffff",
                 enter={"kind": "fade", "duration_ms": 400}),
        ]
        scenes.append(item(scene(f"talk-{k}", 2000, pinned, duration_mode="clip", video=clip("{{clip_%d}}" % k)), "point", k))

    ending = [
        rect("bg", 0, 0, 1, 1, fill=BG, z=-10),
        {"id": "glow", "kind": "shape", "shape": "ellipse", "x": 0.22, "y": 0.78, "width": 0.8, "height": 0.8 * W, "anchor": "center", "z": -9,
         "fill": ACC, "opacity": 0.2, "keyframes": [kf(0, "ease_in_out", scale=0.95), kf(3800, scale=1.1)]},
        text("ending", 0.5, 0.36, 0.84, "{{ending}}", 0.062, anchor="center", height=0.16, weight=900, color=INK, line_height=1.1, reveal="words", start_ms=200),
        rect("chip", 0.5, 0.52, 0.62, 0.062, anchor="center", fill=ACC, corner_radius=0.031, start_ms=1100,
             enter={"kind": "pop", "duration_ms": 500, "ease": "back_out"},
             keyframes=[kf(1800, "ease_in_out", scale=1.0), kf(2500, "ease_in_out", scale=1.05), kf(3200, scale=1.0)]),
        text("cta", 0.5, 0.52, 0.58, "{{cta}}", 0.03, anchor="center", height=0.062, weight=800, color="#ffffff", start_ms=1200,
             enter={"kind": "pop", "duration_ms": 500},
             keyframes=[kf(1800, "ease_in_out", scale=1.0), kf(2500, "ease_in_out", scale=1.05), kf(3200, scale=1.0)]),
        text("handle", 0.5, 0.6, 0.84, "{{handle}}", 0.028, anchor="center", height=0.05, weight=600, color=SOFT, start_ms=1700,
             enter={"kind": "fade", "duration_ms": 500}),
    ]
    scenes.append(scene("ending", 3800, ending, transition=fade(400),
                        sfx=[{"src": "assets/sfx/ding.wav", "on": {"layer": "chip", "event": "enter"}, "volume": 0.4}]))

    timeline = {"fps": 30, "resolution": {"width": 1080, "height": 1920}, "subtitles": [],
                # Quiet music that ducks under the speech; the speech in the clips becomes subtitles.
                "music": {"pick": {"mood": "calm"}, "volume": 0.15, "fade_in_ms": 300, "fade_out_ms": 1500},
                "settings": {"subtitles": {"auto": "on"}},
                "scenes": scenes}
    dump(D / "timeline.json", timeline)

    titles = ["Look into the lens", "Slow down", "Pause before the point"]
    take = ("Your take for point {k}: its own sound is kept, its speech becomes subtitles, and the scene lasts as long as the clip. "
            "Replace it in Assets after the project is made (or choose a file here).")
    slots = [
        slot("kicker", "Line above the title", "text", "On camera", "A topic, a series or a date. Optional.", max=28, required=False),
        slot("title", "Title", "text", "How to sound confident on camera", "What the video is about, as a hook. Shown on the opening card.", max=48),
        slot("speaker_name", "Your name", "text", "Sam Rivera", "Shown on the opening card and as a lower third over your first take.", max=28),
        slot("speaker_role", "Your role", "text", "Presenter coach", "Under your name in the lower third. Optional.", max=40, required=False),
        slot("clip_intro", "Opening take", "video", "assets/clips/talk-intro.mp4",
             "Your recording that opens the video: who you are and what this is about. Its own sound is kept, its speech becomes subtitles, "
             "and the scene lasts as long as the clip. Replace it in Assets after the project is made (or choose a file here)."),
    ]
    for k in range(1, POINTS + 1):
        slots.append(slot(f"point_{k}_title", f"Point {k}", "text", titles[k - 1], "The point as a short headline: on its card and pinned over its take.", max=40))
        slots.append(slot(f"clip_{k}", f"Point {k} take", "video", f"assets/clips/talk-{k}.mp4", take.format(k=k)))
    slots += [
        slot("ending", "Closing line", "text", "Try one of these on your next call", "The last words on screen.", max=48),
        slot("cta", "Call to action", "text", "Follow for more", "A button label: what the viewer should do next.", max=22),
        slot("handle", "Handle or site", "text", "@samrivera", "Under the button. Optional.", max=30, required=False),
        slot("accent_color", "Accent color", "color", "#e4572e", "The point cards, the lower third's bar and the button. Pick one dark enough for white text."),
    ]
    meta = {"schema": "vimmer-template/1", "id": "talking-head", "name": "Talking head",
            "description": "A vertical video around your own recordings (口播): an opening card with the title and your name, your opening take with a lower third, up to three key points (a card each, then your take for it with the point pinned on top), and an ending card with a button. Your clips keep their sound, set their own length and get subtitles from their speech; quiet music ducks under them.",
            "orientation": "portrait", "duration_s": 34,
            "summary": "Your own takes with a title, a lower third, key-point cards and subtitles.",
            "good_for": ["Talking to camera", "Tips and opinions", "Shorts and Reels"],
            "poster_ms": 5000,
            "guidance": "The speaker's own recordings carry the content; you write only what is shown around them. The title is a hook of a few words that says what the viewer will get, not a sentence. Write one key point per idea the description lists, at most three, in its order; each is a short imperative or claim, because it is shown on a card and pinned over the take where the speaker says it. Use the speaker's name and role only as the description gives them; never invent a handle or a web address. The closing line is a short invitation, not a summary.",
            "slots": slots,
            "groups": [{"id": "point", "label": "Key points", "item": "point", "min": 0,
                        "items": [[f"point_{k}_title", f"clip_{k}"] for k in range(1, POINTS + 1)]}]}
    dump(D / "template.json", meta)


# ------------------------------------------------------------------ footage montage (16:9)
def footage_montage():
    """Three to six of the user's clips cut to music: each plays muted (its own sound off; turn it
    up in the inspector), loops if it is shorter than its cut, and the cuts snap to the beat."""
    D = ROOT / "footage-montage"
    BG, INK, SOFT = "#0c0c0e", "#fafaf9", "#a8a29e"
    CLIPS = 6
    MS = 2600

    def strip(start):
        # The template's motif: three accent bars like frames of film.
        return [rect(f"frame-{j}", 0.08 + j * 0.05, 0.3, 0.035, 0.06, fill=ACC, opacity=0.4 + j * 0.3, corner_radius=0.004,
                     start_ms=start + j * 120, enter={"kind": "pop", "duration_ms": 400, "ease": "back_out"}) for j in range(3)]

    title = [rect("bg", 0, 0, 1, 1, fill=BG, z=-10)] + strip(100) + [
        text("kicker", 0.08, 0.42, 0.84, "{{kicker}}", 0.034, weight=700, align="left", color=ACC, start_ms=300,
             enter={"kind": "fade", "duration_ms": 500}),
        text("title", 0.08, 0.48, 0.84, "{{title}}", 0.1, weight=900, align="left", color=INK, line_height=1.05, reveal="words", start_ms=500),
    ]
    scenes = [scene("title", 3000, title, sfx=[{"src": "assets/sfx/whoosh.wav", "at_ms": 200, "volume": 0.5}])]

    # The moves end before the cut, so beat sync may shorten a scene by up to that much.
    END = MS - 300
    moves = [
        [kf(0, "ease_in_out", scale=1.0), kf(END, scale=1.08)],
        [kf(0, "ease_in_out", scale=1.08), kf(END, scale=1.0)],
        [kf(0, "ease_in_out", scale=1.06, x=-2), kf(END, scale=1.06, x=2)],
    ]
    # Mostly hard cuts (they land on the beat); a soft one now and then.
    cuts = [fade(300), None, fade(250), None, {"kind": "slide_left", "duration_ms": 300}, None]
    for k in range(1, CLIPS + 1):
        layers = [
            text("caption", 0.05, 0.83, 0.5, "{{caption_%d}}" % k, 0.045, weight=800, align="left", color="#ffffff",
                 background={"color": "#0c0c0ecc", "padding": 0.45, "radius": 0.2}, start_ms=250,
                 enter={"kind": "slide_up", "duration_ms": 450, "ease": "ease_out"}),
        ]
        # Muted, looped if shorter than its cut; a fixed length so the cuts follow the music.
        s = scene(f"clip-{k}", MS, layers, transition=cuts[k - 1], duration_mode="fixed",
                  video={"src": "{{clip_%d}}" % k, "volume": 0, "fit": "cover", "fit_time": "loop"}, keyframes=moves[(k - 1) % 3])
        scenes.append(item(s, "clip", k) if k > 3 else s)

    ending = [
        rect("bg", 0, 0, 1, 1, fill=BG, z=-10),
        text("ending", 0.5, 0.45, 0.84, "{{ending}}", 0.09, anchor="center", height=0.2, weight=900, color=INK, line_height=1.05, reveal="words", start_ms=200),
        line("rule", 0.5, 0.58, 0.1, ACC, 0.006, anchor="center", start_ms=900, enter={"kind": "pop", "duration_ms": 400}),
        text("credit", 0.5, 0.64, 0.84, "{{credit}}", 0.032, anchor="center", height=0.06, weight=600, color=SOFT, start_ms=1300,
             enter={"kind": "fade", "duration_ms": 600}),
    ]
    scenes.append(scene("ending", 3500, ending, transition=fade(500)))

    timeline = {"fps": 30, "resolution": {"width": 1920, "height": 1080}, "subtitles": [],
                "music": {"pick": {"mood": "upbeat"}, "volume": 0.6, "fade_in_ms": 0, "fade_out_ms": 1500,
                          "beat_sync": {"enabled": True, "every": 1, "max_shift_ms": 250, "mode": "nearest"}},
                "scenes": scenes}
    dump(D / "timeline.json", timeline)

    captions = ["First light on the ridge", "A lake like glass", "Through the pines", "Sunset by the water", "Dinner in the old town", "One more walk"]
    slots = [
        slot("title", "Title", "text", "A weekend in the hills", "A few words over the opening.", max=40),
        slot("kicker", "Line above the title", "text", "June 2026", "A place, a date or who was there. Optional.", max=40, required=False),
    ]
    for k in range(1, CLIPS + 1):
        slots.append(slot(f"clip_{k}", f"Clip {k}", "video", f"assets/clips/clip-{k}.mp4",
                          f"Your footage for cut {k}: its first {MS / 1000:g} seconds are used (looped if shorter), muted under the music. "
                          "Replace it in Assets after the project is made (or choose a file here); turn its sound up in the scene inspector."))
        slots.append(slot(f"caption_{k}", f"Caption {k}", "text", captions[k - 1], f"A few words over clip {k}. Optional: left empty, the clip has none.",
                          max=40, required=False))
    slots += [
        slot("ending", "Ending", "text", "Until next summer", "The last words on screen.", max=40),
        slot("credit", "Credit", "text", "Filmed by Alex", "Under the ending. Optional.", max=40, required=False),
        slot("accent_color", "Accent color", "color", "#f4a261", "The film-frame bars, the line above the title and the rule at the end."),
    ]
    meta = {"schema": "vimmer-template/1", "id": "footage-montage", "name": "Footage montage",
            "description": "Three to six of your clips cut to music (素材混剪): a title card, each clip for one beat-synced cut with a slow push or drift and an optional caption, and an ending card. The clips play muted under upbeat music, looped if they are shorter than their cut; the cuts snap to the beat.",
            "orientation": "landscape", "duration_s": 22,
            "summary": "Three to six of your clips cut to the beat, with captions, a title and an ending.",
            "good_for": ["Trips and events", "Recaps", "Social posts"],
            "poster_ms": 4200,
            "guidance": "The clips are the user's footage and you cannot see them. Write one short caption per clip the description mentions, in its order, from three to six; a caption names the moment (a place, an action), a few words, no full sentence. Leave a caption empty when the description says nothing about that clip. The title is a few plain words; the line above it a place or a date only when the description gives one. The ending is a short line, not a summary.",
            "slots": slots,
            "groups": [{"id": "clip", "label": "Clips", "item": "clip", "min": 3,
                        "items": [[f"clip_{k}", f"caption_{k}"] for k in range(1, CLIPS + 1)]}]}
    dump(D / "template.json", meta)


talking_head()
footage_montage()
