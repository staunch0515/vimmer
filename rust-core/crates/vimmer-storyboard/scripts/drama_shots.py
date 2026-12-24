#!/usr/bin/env python3
"""A storyboard's pictures and shots, made by fal.ai (Kling, Seedance), and the video from them.

Every shot chooses by itself what is seen (`see`) and who speaks (`speaker`):

    see      film  filmed by the video model from a drawn still     draw  the drawn still, moving slowly
             own   the user's own picture or clip                   text  big words and points
    speaker  a character's id (in the picture; heard from off it when the shot is not filmed),
             "narrator", or "" (nobody)

`key` marks the shots worth filming, for "how much is filmed" (None, Key shots, All it can). Voices
that are not filmed are spoken by the timeline's own free narration. The video can be put together
at any time: what is not filmed yet shows its still, what is not drawn yet its words (the sample).

The drama lives in its project folder: `drama/drama.json` (the script), `drama/source.json` (the
text it was made from), `drama/files.json` (the user's own files given with it), `drama/advice.json`
(what the AI would change), `drama/state.json` (every job sent, with its price), `assets/drama/` (the pictures and shots).

    drama_shots.py take  --dir PROJECT < reply.json   check an AI reply or an edit, save it
    drama_shots.py view  --dir PROJECT                what is made, what is not, what it costs
    drama_shots.py change --dir PROJECT < reply.json  what an AI reply to "change this" would make of
                                                      it (`change_drama.py`); nothing is saved
    drama_shots.py advise --dir PROJECT < reply.json  keep what the AI would change (`advise_drama.py`)
    drama_shots.py tip   --dir PROJECT --tip ID [--drop]  make such a change, or put it away
    drama_shots.py undo  --dir PROJECT                back to the script before the last save
    drama_shots.py run   --dir PROJECT --stage cast|pictures|shots --limit USD [--again ID | --only ID,ID]
                         [--check] [--ffmpeg F] [--whisper F --whisper-model F]
    drama_shots.py check --dir PROJECT ...            look at what is made and was not looked at yet
    drama_shots.py build --dir PROJECT --ffmpeg F     timeline.json from the finished shots

One JSON object on stdout (`run`: one line per event, the last one `{"event": "end", ...}`).

Three stages, each looked at and confirmed before the next: `cast` (the characters and the props,
one picture each), `pictures` (a still of every shot, drawn from those), `shots` (filmed from the
stills).

Money. A job is written to state.json before it is sent. A job that was sent is never sent again
by itself: its request is picked up again. A job whose sending ended unclearly stays `unclear`
until the user asks for it `--again`. `run` sends nothing beyond `--limit` (the price the user
confirmed). Prices are fal.ai's list prices; what is charged is on fal.ai's bill.

Checking (`--check`). Each finished picture and shot is looked at by the AI (`check_drama.py`, in a
process of its own that gets the AI's key and not fal.ai's); a shot's words are also recognised on
this computer. A wrong picture is drawn again with what was wrong, at most twice and within
`--limit`, before anything is drawn from it. A wrong shot is only marked: it costs far more. A check
that cannot be made changes nothing.

The key comes from VIMMER_FAL_KEY, goes to queue.fal.run only, and is never printed.
Standard library only.
"""

import argparse
import difflib
import hashlib
import json
import math
import os
import re
import struct
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from urllib.parse import urlparse

BASE = os.environ.get("VIMMER_FAL_BASE") or "https://queue.fal.run"
POLL_SECS = float(os.environ.get("VIMMER_FAL_POLL") or 4)
MAX_WAIT_SECS = 1800
# How long fal.ai keeps the files: the shots are made from the pictures' addresses there.
KEEP_SECS = 30 * 24 * 3600

PICTURE = "fal-ai/nano-banana-2"
PICTURE_EDIT = "fal-ai/nano-banana-2/edit"
PICTURE_USD = 0.08
# List prices of 2026-12-24, with sound.
MODELS = {
    "kling": {
        "label": "Kling 3.0 Pro",
        "endpoint": "fal-ai/kling-video/v3/pro/image-to-video",
        "image": "start_image_url",
        "usd_per_s": 0.168,
        "min_seconds": 3,
        "languages": ["zh", "en"],
        "input": {"generate_audio": True},
        "at_once": 1,
    },
    "seedance": {
        "label": "Seedance 2.5",
        "endpoint": "bytedance/seedance-2.5/us/image-to-video",
        "image": "image_url",
        "usd_per_s": 0.473,
        "min_seconds": 4,
        "languages": ["zh", "en", "ja"],
        "input": {"generate_audio": True, "resolution": "720p", "codec": "H264"},
        "at_once": 2,
    },
}
SPOKEN = {"zh": "Mandarin Chinese", "ja": "Japanese", "en": "English"}
STYLE = (
    "Photorealistic live-action short drama still, vertical 9:16, cinematic lighting, shallow depth of field, "
    "natural skin texture, 35mm film look. "
)
NO_WRITING = "No readable text, no logos, no captions, no watermark."
# How a drawn still moves when it is filmed and nothing says how.
MOVES = "Subtle natural movement, slow camera push in."
INVENTED = "a fictional adult who does not resemble any real person"
MAX_SECONDS = 15
# The longest a shot that is not filmed can be told to last.
MAX_STILL = 60
SEEN = ("film", "draw", "own", "text")
FORMATS = {"portrait": (1080, 1920), "landscape": (1920, 1080)}
NARRATOR = "narrator"
MAX_SHOTS, MAX_CHARACTERS, MAX_PLACES, MAX_PROPS = 60, 8, 8, 8
STAGES = {"cast": ("character", "prop"), "pictures": ("picture",), "shots": ("shot",)}
LIMITS = {"title": 80, "mood": 30, "name": 40, "look": 800, "picture": 1000, "action": 1000, "line": 120, "said": 300, "big": 80, "point": 40, "sound": 300, "caption": 40, "about": 300}
MOODS = ("calm", "warm", "hopeful", "happy", "tense", "epic", "playful", "reflective")
# The video: no spoken shot shorter than this, and how long it goes on after the last word.
MIN_CUT, TAIL = 1.6, 0.5
# The shortest a shot without words can be shown.
MIN_SHOW = 0.5
# A wrong picture is drawn again by itself at most this often.
MAX_REDO = 2
# Pictures of the user's own (phone screens) laid over a shot.
MAX_SCREENS = 4
MAX_POINTS = 5
OWN_FILE = re.compile(r"assets/(?!\.\./|.*/\.\./)[^\\\x00-\x1f]+\.(?:png|jpe?g|webp|mp4|mov|m4v|webm)", re.I)
CLIP = re.compile(r"\.(?:mp4|mov|m4v|webm)$", re.I)
SCREEN_FILE = re.compile(r"assets/(?!\.\./|.*/\.\./)[^\\\x00-\x1f]+\.(?:png|jpe?g|webp)", re.I)
# The free voices (Kokoro) of each language; a speaker without one of their own gets the next.
VOICES = {
    "zh": {"f": ["zf_001", "zf_002", "zf_003", "zf_004", "zf_005"], "m": ["zm_009", "zm_010", "zm_011", "zm_012", "zm_013"]},
    "en": {"f": ["af_heart", "af_bella", "af_sarah", "bf_emma", "af_nicole"], "m": ["am_michael", "am_adam", "am_eric", "bm_george", "bm_lewis"]},
    "ja": {"f": ["jf_alpha", "jf_gongitsune", "jf_nezumi", "jf_tebukuro"], "m": ["jm_kumo"]},
}
VOICE = re.compile(r"[a-z][fm]_[a-z0-9]{1,30}")
HERE = os.path.dirname(os.path.abspath(__file__))


class Problem(Exception):
    pass


# ---- The script ---------------------------------------------------------------------------------


FIELDS = {"about": "summary", "look": "description", "said": "line", "big": "text", "point": "point"}


def _text(v, field, what, required=True):
    v = " ".join(str(v or "").split())
    if required and not v:
        raise Problem(f"{what} has no {FIELDS.get(field, field)}.")
    if len(v) > LIMITS[field]:
        raise Problem(f"The {FIELDS.get(field, field)} of {what[0].lower() + what[1:]} is longer than {LIMITS[field]} characters.")
    return v


def speech_seconds(line, language):
    """About how long a line takes to say."""
    if language == "en":
        return len(line.split()) / 2.7
    return sum(1 for c in line if c.isalnum()) / 5.0


def _rests(line):
    return len(re.findall(r"[，。！？；：,.!?;:…—]+(?=\s*\w)", line))


def voice_seconds(line, language):
    """About how long the free voices take for a line, and the moment after it: slower than people
    in a filmed shot. The video measures it."""
    return 0.65 + speech_seconds(line, language) * 1.15 + 0.25 * _rests(line)


def _screens(raw, line, what):
    """The user's own pictures over a shot: the file, the words of the line it comes on with (""
    for the first moment, or evenly shared when nobody speaks), whether it is a phone's screen."""
    out = []
    for x in raw if isinstance(raw, list) else []:
        f = str((x or {}).get("file") or "")
        if not SCREEN_FILE.fullmatch(f):
            raise Problem(f"{what}: {f or 'the picture'} is not a picture of this project.")
        at = " ".join(str(x.get("at") or "").split())
        out.append({"file": f, "at": at if at and at in line else "", "phone": x.get("phone") is not False})
    if len(out) > MAX_SCREENS:
        raise Problem(f"{what} can have at most {MAX_SCREENS} overlay pictures.")
    return out


def shot_seconds(line, language):
    """How long a shot has to be filmed for its line: people start after up to a second, rest
    at the marks inside the line, and must not be cut off at the end. Longer than needed costs a
    little; the video is cut after the last word anyway."""
    return 0.9 + speech_seconds(line, language) + 0.22 * _rests(line) + 0.3


def filmed_voice(s):
    """Whether the video model itself says the shot's line: a person in a filmed shot."""
    return s["see"] == "film" and bool(s["line"]) and s["speaker"] != NARRATOR


def _voice(v, taken, language, look):
    """A free voice: the one named, or for "female", "male" or none the next one nobody has."""
    v = str(v or "").strip().lower()
    if VOICE.fullmatch(v):
        return v
    if v not in ("female", "male"):
        v = "female" if re.search(r"\b(?:woman|female|girl|lady|grandmother|mother)\b|女", look, re.I) else "male"
    mine = VOICES[language][v[0]]
    return next((x for x in mine if x not in taken), mine[len(taken) % len(mine)])


def _big(s, what):
    """The big words of a text shot: up to four lines, as the user broke them. A shot that was
    something else before begins with the words it has."""
    lines = [" ".join(x.split()) for x in str(s.get("big") or "").splitlines()]
    text = "\n".join([x for x in lines if x][:4])
    if s.get("see") == "text" and not text:
        text = next((" ".join(str(s.get(k) or "").split()) for k in ("caption", "line", "about") if str(s.get(k) or "").strip()), "")[: LIMITS["big"]]
        if not text:
            raise Problem(f"{what} has no text to show.")
    if len(text) > LIMITS["big"]:
        raise Problem(f"The text of {what[0].lower() + what[1:]} is longer than {LIMITS['big']} characters.")
    return text


def tidy(raw, language, model, before=None, form=None):
    """The script as it is saved, or a Problem in words. Extra fields are dropped. A shot whose
    line and length are as in `before` keeps its length: it may be filmed already."""
    same = {(s["id"], s.get("see", "film"), s["line"], s["seconds"]) for s in (before or {}).get("shots") or []}
    known = {s["id"] for s in (before or {}).get("shots") or []}
    if not isinstance(raw, dict):
        raise Problem("The script is not in the expected format.")
    if language not in SPOKEN:
        raise Problem("The dialogue can be Chinese, Japanese or English.")
    if model not in MODELS:
        raise Problem(f"There is no video model {model}.")
    if language not in MODELS[model]["languages"]:
        raise Problem(f"{MODELS[model]['label']} does not speak this language. Choose Seedance.")

    def ids(items, kind, most):
        out, seen = [], set()
        if not isinstance(items, list):
            raise Problem(f"The script has no {kind}s.")
        if len(items) > most:
            raise Problem(f"There can be at most {most} {kind}s.")
        for x in items:
            i = re.sub(r"[^a-z0-9]+", "-", str(x.get("id") or "").lower()).strip("-")[:30]
            if not i or i in seen:
                raise Problem(f"A {kind} has no id of its own, or shares one.")
            seen.add(i)
            out.append((i, x))
        return out

    def ref(v):
        return re.sub(r"[^a-z0-9]+", "-", str(v or "").lower()).strip("-")[:30]

    voices = [v for v in [raw.get("narrator")] + [x.get("voice") for x in raw.get("characters") or []] if VOICE.fullmatch(str(v or ""))]

    def voice(v, look):
        v = _voice(v, voices, language, look)
        voices.append(v)
        return v

    narrator = voice(raw.get("narrator") or "female", "")
    characters = [{"id": i, "name": _text(x.get("name"), "name", f"Character “{x.get('name') or i}”"), "about": _text(x.get("about"), "about", f"Character “{x.get('name') or i}”", False), "look": _text(x.get("look"), "look", f"Character “{x.get('name') or i}”"), "voice": voice(x.get("voice"), str(x.get("look")))} for i, x in ids(raw.get("characters") or [], "character", MAX_CHARACTERS)]
    places = [{"id": i, "look": _text(x.get("look"), "look", f"Place {i}")} for i, x in ids(raw.get("places") or [], "place", MAX_PLACES)]
    props = [{"id": i, "name": _text(x.get("name"), "name", f"Prop “{x.get('name') or i}”"), "about": _text(x.get("about"), "about", f"Prop “{x.get('name') or i}”", False), "look": _text(x.get("look"), "look", f"Prop “{x.get('name') or i}”")} for i, x in ids(raw.get("props"), "prop", MAX_PROPS)] if raw.get("props") else []
    who, where, things = {c["id"] for c in characters}, {p["id"] for p in places}, {p["id"] for p in props}
    if NARRATOR in who:
        raise Problem("A character cannot have the id narrator.")
    shots = raw.get("shots")
    if not isinstance(shots, list) or not shots:
        raise Problem("The script has no shots.")
    if len(shots) > MAX_SHOTS:
        raise Problem(f"There can be at most {MAX_SHOTS} shots.")
    out, taken = [], {str(s.get("id")) for s in shots if s.get("id")}
    for n, s in enumerate(shots, 1):
        what = f"Shot {n}"
        sid = str(s.get("id") or "")
        if not re.fullmatch(r"shot-\d{1,3}", sid) or sid in {o["id"] for o in out}:
            k = n
            while f"shot-{k}" in taken:
                k += 1
            sid = f"shot-{k}"
            taken.add(sid)
        see = s.get("see") or "film"
        if see not in SEEN:
            raise Problem(f"{what}: there is no kind of picture {see}.")
        speaker = ref(s.get("speaker"))
        acted = see == "film" and speaker != NARRATOR
        line = _text(s.get("line"), "line" if acted else "said", what, False)
        if not line:
            speaker = ""
        cast = [c for c in dict.fromkeys(ref(c) for c in s.get("characters") or []) if c]
        if line and speaker and acted and speaker not in cast:
            cast.append(speaker)
        if speaker and speaker != NARRATOR and speaker not in who:
            raise Problem(f"{what} is spoken by someone who does not exist: {speaker}.")
        if line and not speaker:
            raise Problem(f"{what} has a line but no speaker.")
        unknown = [c for c in cast if c not in who]
        if unknown:
            raise Problem(f"{what} uses characters that do not exist: {', '.join(unknown)}.")
        held = [p for p in dict.fromkeys(ref(p) for p in s.get("props") or []) if p]
        unknown = [p for p in held if p not in things]
        if unknown:
            raise Problem(f"{what} uses props that do not exist: {', '.join(unknown)}.")
        place = ref(s.get("place"))
        if place not in where and (place or not s.get("see")):
            raise Problem(f"{what} is at a place that does not exist: {place or 'none given'}.")
        try:
            seconds = int(s.get("seconds") or 5)
        except (TypeError, ValueError):
            seconds = 5
        # The line has to fit, with a breath.
        need = math.ceil(round(shot_seconds(line, language), 3)) if line and see == "film" else 0
        # Words from off the picture never make a shot that is there already longer: it would be
        # filmed again for them. The video stretches it a little.
        if (sid, see, line, seconds) in same or not acted and sid in known:
            need = 0
        if need > MAX_SECONDS:
            raise Problem(f"The line of {what[0].lower() + what[1:]} is too long for one shot. Split it into two shots.")
        length = max(MODELS[model]["min_seconds"], need, min(MAX_SECONDS, seconds)) if see == "film" else max(1, min(MAX_STILL, seconds))
        try:
            show = round(float(s.get("show") or 0), 1)
        except (TypeError, ValueError):
            show = 0
        try:
            start = max(0, round(float(s.get("from") or 0), 2))
        except (TypeError, ValueError):
            start = 0
        own = str(s.get("own") or "")
        if own and not OWN_FILE.fullmatch(own):
            raise Problem(f"{what}: {own} is not a picture or clip of this project.")
        points = [_text(p, "point", what) for p in s.get("points") or [] if str(p or "").strip()]
        if len(points) > MAX_POINTS:
            raise Problem(f"{what} can have at most {MAX_POINTS} points.")
        drawn = see in ("film", "draw")
        # A shot that becomes a picture begins with what it is about.
        picture = _text(s.get("picture"), "picture", what, False) or (_text(s.get("about"), "about", what, False) or " ".join(_big(s, what).split()) if s.get("see") and drawn else "")
        if drawn and not picture:
            raise Problem(f"{what} has no picture.")
        out.append({
            "id": sid,
            "see": see,
            # Worth filming: what "Key shots" films.
            "key": s["key"] if isinstance(s.get("key"), bool) else see == "film",
            # For the user to read beside the shot, in the dialogue's language; never sent.
            "about": _text(s.get("about"), "about", what, False),
            "seconds": length,
            # How much of it the video shows, from its middle, when that is less than the model
            # films; 0: all. A shot with a line lasts as long as its words.
            "show": max(MIN_SHOW, show) if not line and 0 < show < length else 0,
            "place": place,
            "characters": cast,
            "props": held,
            "picture": picture,
            "action": _text(s.get("action"), "action", what, see == "film" and not s.get("see")),
            # The user's own picture or clip; `phone`: a phone's screen, shown in its frame.
            "own": own,
            "phone": bool(s.get("phone")),
            # Where the shot starts in the user's clip, in seconds.
            "from": start if CLIP.search(own) else 0,
            "big": _big(s, what),
            "points": points,
            "speaker": speaker,
            "line": line,
            "sound": _text(s.get("sound"), "sound", what, False),
            "caption": _text(s.get("caption"), "caption", what, False),
            "cut": "fade" if s.get("cut") == "fade" else "cut",
            "screens": _screens(s.get("screens"), line, what),
        })
    mood = _text(raw.get("mood"), "mood", "The script", False).lower()
    form = raw.get("format") or form or "portrait"
    if form not in FORMATS:
        raise Problem(f"There is no format {form}.")
    return {
        "schema": "vimmer-drama/1",
        "title": _text(raw.get("title"), "title", "The script"),
        "language": language,
        "model": model,
        "format": form,
        "mood": mood if mood in MOODS else "warm",
        "narrator": narrator,
        "characters": characters,
        "props": props,
        "places": places,
        "shots": out,
    }


def named(raw, files, strict=False):
    """The AI's shots with the user's files by their paths instead of ids, inside a clip's length.
    An id that does not exist: a Problem when `strict`, else a shot whose file the user chooses."""
    known = {f["id"]: f for f in files or []}
    shots = []
    for n, s in enumerate(raw.get("shots") or [], 1) if isinstance(raw, dict) and isinstance(raw.get("shots"), list) else []:
        s = dict(s)
        own = str(s.get("own") or "")
        f = known.get(own)
        if f:
            s["own"] = f["file"]
            if f["kind"] == "video":
                s.update(inside(s, f.get("seconds") or 0), phone=False)
        elif not own and "id" in s:
            # A file the AI was not told of: what the shot has stays.
            for k in ("own", "phone", "from"):
                s.pop(k, None)
        elif own and not own.startswith("assets/"):
            if strict:
                raise Problem(f"There is no file {own}.")
            s["own"] = ""
        shots.append(s)
    return {**raw, "shots": shots} if shots else raw


def inside(s, length):
    """`from`, `seconds` and `show` of a shot of a clip, so that the clip does not run out."""
    try:
        start, wanted = max(0.0, float(s.get("from") or 0)), float(s.get("show") or 0) or float(s.get("seconds") or 4)
    except (TypeError, ValueError):
        start, wanted = 0.0, 4.0
    if length <= 0:
        return {"from": round(start, 2)}
    if start > length - 0.5:
        start = 0.0
    wanted = max(0.5, min(wanted, length - start))
    whole = math.ceil(round(wanted, 2))
    return {"from": round(start, 2), "seconds": whole, "show": 0 if whole - wanted < 0.05 else math.floor(wanted * 10 + 1e-6) / 10}


def changed(d, reply, used=()):
    """The drama after the AI's answer to "change this": `characters`, `props`, `places` and
    `shots` are whole new versions of those with the same id, or new ones (a shot's `after`: the
    shot it follows, "start", or "" where it is); `move` puts shots elsewhere; `remove` lists ids.
    What the answer does not name stays exactly as it is, so it is not made again."""
    out = json.loads(json.dumps(d))
    gone = {str(x) for x in reply.get("remove") or []}
    for kind in ("characters", "props", "places"):
        rows = [x for x in out.get(kind) or [] if x["id"] not in gone]
        for new in reply.get(kind) or []:
            k = next((n for n, x in enumerate(rows) if x["id"] == new.get("id")), None)
            if k is None:
                rows.append(new)
            else:
                # The AI knows a voice as "female" or "male": the same one stays.
                had = rows[k].get("voice")
                rows[k] = {**rows[k], **new}
                if had and str(new.get("voice") or had)[:1] in (had[1:2], had[:1]):
                    rows[k]["voice"] = had
        out[kind] = rows
    left = {x["id"] for x in out["props"]}
    shots = [s for s in out["shots"] if s["id"] not in gone]
    # A new shot never takes the id of an earlier one: that one's files are still there.
    top = max([int(m.group(1)) for i in [s["id"] for s in d["shots"]] + list(used) for m in [re.search(r"shot-(\d+)$", i)] if m] or [0])
    names = {}
    for new in reply.get("shots") or []:
        new = dict(new)
        sid, after = str(new.pop("id", "") or ""), str(new.pop("after", "") or "")
        k = next((n for n, s in enumerate(shots) if s["id"] == sid), None)
        if k is not None:
            s = {**shots.pop(k), **new}
        else:
            top += 1
            s = {**new, "id": f"shot-{top}"}
            names[sid] = s["id"]
        after = names.get(after, after)
        if after == "start":
            k = 0
        elif after:
            at = next((n for n, x in enumerate(shots) if x["id"] == after), None)
            k = len(shots) if at is None else at + 1
        elif k is None:
            k = len(shots)
        shots.insert(k, s)
    for m in reply.get("move") or []:
        k = next((n for n, s in enumerate(shots) if s["id"] == m.get("id")), None)
        if k is None:
            continue
        s, after = shots.pop(k), str(m.get("after") or "")
        at = next((n for n, x in enumerate(shots) if x["id"] == names.get(after, after)), None)
        shots.insert(0 if after == "start" else k if at is None else at + 1, s)
    for s in shots:
        s["props"] = [p for p in s.get("props") or [] if p in left]
    out["shots"] = shots
    voice = str(reply.get("narrator") or "")
    if voice and voice[:1] != str(d.get("narrator") or "")[1:2]:
        out["narrator"] = voice
    for k in ("title", "mood"):
        if str(reply.get(k) or "").strip():
            out[k] = reply[k]
    return tidy(out, d["language"], d["model"], d)


def differences(old, new):
    """What a change did, for the user to see: ids changed, added and removed; whether the order
    of the shots is another."""
    # A drama saved by an earlier version lacks newer fields: that is no change.
    old = tidy(old, old["language"], old["model"], old)
    out = {"changed": [], "added": [], "removed": []}
    for kind in ("characters", "props", "places", "shots"):
        a, b = ({x["id"]: x for x in d.get(kind) or []} for d in (old, new))
        out["changed"] += [i for i in b if i in a and a[i] != b[i]]
        out["added"] += [i for i in b if i not in a]
        out["removed"] += [i for i in a if i not in b]
    both = {s["id"] for s in old["shots"]} & {s["id"] for s in new["shots"]}
    out["moved"] = [s["id"] for s in old["shots"] if s["id"] in both] != [s["id"] for s in new["shots"] if s["id"] in both]
    return out


# ---- The jobs -----------------------------------------------------------------------------------


def stop(text):
    """A sentence that ends, before another follows it."""
    return text if text.endswith((".", "!", "?")) else text + "."


def writing(*texts):
    """The words a picture is asked to show: what its description has in double quotes."""
    return list(dict.fromkeys(w.strip() for t in texts for w in re.findall(r'["\u201c]([^"\u201c\u201d]+)["\u201d]', t) if w.strip()))


def jobs(d):
    """Every job in the order it can be made: id, kind, file, price, endpoint, body and the jobs
    whose pictures it is made from."""
    look = {c["id"]: c for c in d["characters"]}
    place_look = {p["id"]: p["look"] for p in d["places"]}
    props = {p["id"]: p for p in d.get("props") or []}

    # What is drawn: the stills of filmed and drawn shots, and who is in them.
    stills = [s for s in d["shots"] if s["see"] in ("film", "draw")]
    seen = {c for s in stills for c in s["characters"]}
    mixed = any(s["see"] != "film" for s in d["shots"])
    wide = d.get("format") == "landscape"

    def words_of(s):
        """The writing a shot shows, on what is in it and where it is."""
        return writing(s["picture"], *(props[p]["look"] for p in s.get("props") or []), place_look.get(s["place"], ""))

    look_of = STYLE.replace("vertical 9:16", "horizontal 16:9") if wide else STYLE

    def style(words):
        if not words:
            return look_of + NO_WRITING
        shown = " and ".join('"' + w + '"' for w in words)
        return f"{look_of}The only readable writing in the picture is {shown}: large, sharp, every character correct. No other text, no captions, no watermark."

    out = []
    still = {"aspect_ratio": "16:9" if wide else "9:16", "resolution": "1K", "output_format": "png"}
    for c in d["characters"]:
        # Only heard, never seen: nobody has to be drawn.
        if mixed and c["id"] not in seen:
            continue
        out.append({
            "id": f"character-{c['id']}", "kind": "character", "of": c["id"], "usd": PICTURE_USD, "ext": "png", "from": [], "endpoint": PICTURE,
            "body": {**still, "aspect_ratio": "9:16", "prompt": f"Character reference of {INVENTED}: {stop(c['look'])} Waist-up, facing the camera, neutral expression, plain warm grey background. {STYLE}{NO_WRITING}"},
        })
    for p in props.values():
        out.append({
            "id": f"prop-{p['id']}", "kind": "prop", "of": p["id"], "usd": PICTURE_USD, "ext": "png", "from": [], "endpoint": PICTURE,
            "body": {**still, "aspect_ratio": "1:1", "prompt": f"Reference picture of one prop: {stop(p['look'])} The whole prop alone, seen from the front, centred, plain light grey studio background, nobody in the picture, no hands. {style(writing(p['look'])).replace('vertical 9:16, ', '')}"},
        })
    first_at = {}
    for s in stills:
        refs = [f"character-{c}" for c in s["characters"]]
        said = [f"{c} is the person in reference image {k} (identical face, hair and clothes)" for k, c in enumerate(s["characters"], 1)]
        for p in s.get("props") or []:
            refs.append(f"prop-{p}")
            said.append(f"reference image {len(refs)} shows a prop ({props[p]['look'].replace(chr(34), chr(39))[:160]}): where it is in the picture it looks exactly like this, same design, colours and writing, at its natural size in the scene")
        if s["place"] in first_at:
            refs.append(first_at[s["place"]])
            said.append(f"reference image {len(refs)} shows the same place: keep its room, furniture and objects")
        prompt = f"{'; '.join(said)}. " if said else ""
        prompt += f"New picture: {stop(s['picture'])} " + (f"The place: {stop(place_look[s['place']])} " if s["place"] else "") + style(words_of(s))
        out.append({
            "id": f"picture-{s['id']}", "kind": "picture", "of": s["id"], "usd": PICTURE_USD, "ext": "png", "from": refs,
            "endpoint": PICTURE_EDIT if refs else PICTURE, "body": {**still, "prompt": prompt},
        })
        if s["place"]:
            first_at.setdefault(s["place"], f"picture-{s['id']}")
    m = MODELS[d["model"]]
    for s in d["shots"]:
        if s["see"] != "film":
            continue
        prompt = stop(s["action"] or MOVES)
        if filmed_voice(s):
            c = look[s["speaker"]]
            line, spoken = s["line"].replace('"', "'"), SPOKEN[d["language"]]
            prompt += f' {c["id"]} ({c["look"][:120]}) says in {spoken}: "{line}" Only this person speaks, natural acting, accurate lip sync.'
        else:
            prompt += " Nobody speaks."
        prompt += f" Sound: {s['sound'] or 'quiet room sound'}, no music. No subtitles, no on-screen text."
        if words_of(s):
            prompt += " The signs and screens in the scene, with their writing and codes, stay exactly as in the first frame."
        out.append({
            "id": s["id"], "kind": "shot", "of": s["id"], "usd": round(m["usd_per_s"] * s["seconds"], 4), "ext": "mp4", "from": [f"picture-{s['id']}"],
            "endpoint": m["endpoint"], "body": {**m["input"], "prompt": prompt, "duration": str(s["seconds"])}, "image": m["image"],
        })
    return out


def digest(job, made):
    """What a job is made from: its own request and the files it starts from. A change makes the
    earlier result out of date."""
    src = [job["endpoint"], job["body"], [made.get(f) for f in job["from"]]]
    return hashlib.sha256(json.dumps(src, sort_keys=True, ensure_ascii=False).encode()).hexdigest()[:20]


class Drama:
    def __init__(self, project):
        self.project = Path(project)
        self.dir = self.project / "drama"
        self.files = self.project / "assets" / "drama"
        self.lock = threading.Lock()
        self.state = self._read("state.json") or {"jobs": {}, "earlier_usd": 0.0}

    def _read(self, name):
        f = self.dir / name
        return json.loads(f.read_text(encoding="utf-8")) if f.is_file() else None

    def write(self, name, value):
        self.dir.mkdir(parents=True, exist_ok=True)
        tmp = self.dir / (name + ".new")
        with open(tmp, "w", encoding="utf-8") as f:
            f.write(json.dumps(value, ensure_ascii=False, indent=1) + "\n")
            f.flush()
            os.fsync(f.fileno())
        os.replace(tmp, self.dir / name)

    def script(self):
        d = self._read("drama.json")
        if not d:
            raise Problem("This project has no storyboard.")
        # One saved by an earlier version: all filmed, everybody speaks in the picture.
        return d if all("see" in s for s in d["shots"]) else tidy(d, d["language"], d["model"], d)

    def save_script(self, d):
        """Saves the script; the one before is kept for `undo`."""
        before = self._read("drama.json")
        if before and before != d:
            kept = self._kept()
            (self.dir / "earlier").mkdir(parents=True, exist_ok=True)
            self.write(f"earlier/{(int(kept[-1].stem) if kept else 0) + 1:04}.json", before)
        self.write("drama.json", d)

    def user_files(self):
        """The user's own files given for the video: id, file, name, kind, seconds, what is seen
        (`about`) and said in them."""
        return self._read("files.json") or []

    def take(self, raw):
        """The writer's script with the user's files by path; what it saw in them is kept."""
        files = self.user_files()
        if not files or not isinstance(raw, dict):
            return raw
        seen = {str(x.get("id")): str(x.get("about") or "").strip()[:300] for x in raw.get("files") or [] if isinstance(x, dict)}
        if seen:
            self.write("files.json", [{**f, "about": seen.get(f["id"]) or f.get("about") or ""} for f in files])
        return named(raw, files)

    def _kept(self):
        return sorted((self.dir / "earlier").glob("[0-9]*.json"))

    def undo(self):
        kept = self._kept()
        if not kept:
            raise Problem("There is no earlier version to go back to.")
        # Written anew, not moved: the video is older than the script then, and is made again.
        self.write("drama.json", json.loads(kept[-1].read_text(encoding="utf-8")))
        kept[-1].unlink()

    def save_state(self):
        self.write("state.json", self.state)

    def sent_usd(self):
        return self.state.get("earlier_usd", 0.0) + sum(j["usd"] for j in self.state["jobs"].values() if j["status"] != "refused")

    def status(self, d):
        """Each job with its state: `none`, `done`, `sent` (being made there), `unclear`,
        `failed`, `refused`, `old` (made, but the script changed since)."""
        made, out = {}, []
        for job in jobs(d):
            j = self.state["jobs"].get(job["id"])
            key = digest(job, made)
            s = "none"
            if j:
                s = j["status"]
                if s == "done" and not (self.files / j["file"]).is_file():
                    s = "none"
                elif s in ("done", "failed", "refused") and j["key"] != key:
                    s = "old" if s == "done" else "none"
            # What is made from this one follows its content, so an `old` one makes them old too.
            made[job["id"]] = f"{key}:{j.get('take', 1) if j else 0}"
            out.append({**job, "key": key, "state": s, "record": j})
        return out


NARRATORS = ("旁白", "画外音", "字幕", "ナレーション", "ナレーター", "テロップ", "narrator", "v.o.", "caption")


def _bare(text):
    return re.sub(r"[\W_]+", "", text).lower()


CAST = {"人物", "角色", "主要人物", "人物表", "人物介绍", "出场人物", "道具", "主要道具", "重要道具", "小道具", "props", "登場人物", "characters", "cast"}


def _spoken_part(text):
    """The rows of a script without its list of characters ("人物", then "王大妈：六十多岁…" up to
    the next empty row) and of its props: they describe, nobody says them."""
    cast = False
    for row in text.splitlines():
        if _bare(row) in CAST:
            cast = True
        elif not row.strip():
            cast = False
        elif not cast:
            yield row


def left_out(text, d):
    """The clauses spoken in the user's own script that no shot says or shows, as written there.
    Read are the lines "NAME: words" of the script's characters and narrator; a script with none
    is read for its quotations. None when no spoken words were found to check."""
    names = [_bare(c["name"]) for c in d["characters"]] + [_bare(n) for n in NARRATORS]
    said = []
    for row in _spoken_part(text):
        m = re.match(r"[\s*#>\-\d.、]*([^：:]{1,30})[：:]\s*(.+)", row)
        if not m:
            continue
        who = _bare(re.sub(r"[（(\[【].*?[)）\]】]", "", m.group(1)))
        if who and any(who in n or n in who for n in names if n):
            said.append(re.sub(r"[（(【\[].*?[)）】\]]", "", m.group(2)))
    if not said:
        said = [a or b or c for a, b, c in re.findall(r"“([^”]+)”|「([^」]+)」|\"([^\"\n]+)\"", text)]
    if not said:
        return None
    there = "\n".join(_bare("".join(x)) for x in ([s["line"] for s in d["shots"]], [s["caption"] for s in d["shots"]], [s.get("big", "") + "".join(s.get("points") or []) for s in d["shots"]]))
    out = []
    for words in said:
        for clause in re.split(r"[，。！？；,.!?;…—]+", words):
            if _bare(clause) and _bare(clause) not in there and clause.strip() not in out:
                out.append(clause.strip())
    return out


def cents_up(usd):
    """A price as shown and confirmed: never below what it adds up to, or the last job would not
    fit under the limit."""
    return math.ceil(round(usd * 100, 6)) / 100


PENDING = ("none", "old", "refused", "failed")


def as_filmed(d, much):
    """The drama with only `much` of it filmed: "none", "key" or "all" it can. A still and a filmed
    shot are the same picture; the user's own pictures and texts stay."""
    m = MODELS[d["model"]]["min_seconds"]

    def one(s):
        if s["see"] not in ("film", "draw"):
            return s
        film = much == "all" or much == "key" and s["key"]
        return {**s, "see": "film" if film else "draw", "seconds": max(m, min(MAX_SECONDS, s["seconds"])) if film else s["seconds"]}

    out = {**d, "shots": [one(s) for s in d["shots"]]}
    # A person's line can need a longer shot, or be too long to film at all.
    return tidy(out, d["language"], d["model"], d)


def amounts(dr, d):
    """What each choice of "how much is filmed" would still cost in all, and how many are filmed;
    `why` when it cannot be chosen."""
    out = {}
    for much in ("none", "key", "all"):
        try:
            x = as_filmed(d, much)
        except Problem as e:
            out[much] = {"usd": None, "filmed": None, "why": str(e)}
            continue
        out[much] = {"usd": cents_up(sum(i["usd"] for i in dr.status(x) if i["state"] in PENDING)), "filmed": sum(s["see"] == "film" for s in x["shots"]), "on": [s["see"] for s in x["shots"]] == [s["see"] for s in d["shots"]], "why": None}
    return out


def about_seconds(s, language):
    """About how long a shot lasts in the video."""
    if s["line"]:
        return round(min(max(MIN_CUT, speech_seconds(s["line"], language) + 0.4) + 0.4, s["seconds"]) if filmed_voice(s) else voice_seconds(s["line"], language), 1)
    return s["show"] or s["seconds"]


def uses(s, file):
    return s["see"] == "own" and s["own"] == file or any(x["file"] == file for x in s.get("screens") or [])


# ---- Advice -------------------------------------------------------------------------------------

# What the page shows at once: more is noise.
MOST_TIPS = 4
KINDS = {"film": "filmed", "draw": "drawn pictures", "text": "text"}
PARTS = ("characters", "props", "places", "shots")


def left_usd(dr, d):
    return sum(i["usd"] for i in dr.status(d) if i["state"] in PENDING)


def base_of(d, reply):
    """The things of `d` a tip changes, as they are now: once one is another, the tip is old. Of a
    shot that something is put after, only that it is there."""
    touched = {str(x.get("id")) for k in PARTS for x in reply.get(k) or []} | {str(x) for x in reply.get("remove") or []} | {str(x.get("id")) for x in reply.get("move") or []}
    after = {str(x.get("after")) for x in (reply.get("shots") or []) + (reply.get("move") or []) if x.get("after")}

    def mark(x):
        # What is empty does not count: a later version may add empty fields.
        full = {k: v for k, v in x.items() if v}
        return hashlib.sha256(json.dumps(full, sort_keys=True, ensure_ascii=False).encode()).hexdigest()[:16]

    return {x["id"]: mark(x) if x["id"] in touched else "" for k in PARTS for x in d.get(k) or [] if x["id"] in touched | after}


def keep_advice(dr, reply, snapshot):
    """Saves what the AI said of the storyboard `snapshot`: the tips whose change can be made."""
    tips = []
    for t in reply.get("tips") or []:
        change, text = t.get("change") or {}, str(t.get("text") or "").strip()[:400]
        try:
            change = named(change, dr.user_files(), True)
            new = changed(snapshot, change, dr.state["jobs"])
        except (Problem, ValueError, TypeError, AttributeError, KeyError):
            continue
        what = differences(snapshot, new)
        if text and (what["changed"] or what["added"] or what["removed"] or what["moved"]):
            tips.append({"id": f"ai-{len(tips) + 1}", "text": text, "change": change, "base": base_of(snapshot, change)})
    dr.write("advice.json", {"good": str(reply.get("good") or "").strip()[:300], "tips": tips[:MOST_TIPS], "gone": [x for x in (dr._read("advice.json") or {}).get("gone") or [] if not x.startswith("ai-")]})


def local_tips(d, items, lengths, files, follow):
    """What can be told without asking anybody: `change` is made as it is, free; `words` are a
    wish for the AI."""
    shots, out = d["shots"], []
    state = {i["id"]: i for i in items}
    first = lengths[shots[0]["id"]]
    if first > 6 and not follow:
        out.append({"id": "opening", "text": f"The first shot takes {first:g} seconds. Most people decide in the first two whether to stay.", "shots": [shots[0]["id"]], "words": "Make the opening shorter: start with the question or the trouble."})
    for s in shots:
        most = 8 if s["points"] and s["see"] == "text" else 6
        if s["see"] in ("draw", "text") and not s["line"] and lengths[s["id"]] > most:
            out.append({"id": f"long-{s['id']}", "text": f"Shot {{{s['id']}}} stays on one picture for {lengths[s['id']]:g} seconds while nobody speaks.", "shots": [s["id"]], "change": {"shots": [{"id": s["id"], "seconds": most - 2, "show": 0}]}})
    # A filmed shot whose people say nothing, under the narrator: the dearest of them.
    cheap = [s for s in shots[1:-1] if s["see"] == "film" and s["speaker"] == NARRATOR and state.get(s["id"], {}).get("state") in PENDING]
    if cheap:
        s = max(cheap, key=lambda x: x["seconds"])
        out.append({"id": f"film-{s['id']}", "text": f"Shot {{{s['id']}}} is filmed, but only the narrator is heard. A drawn picture may do the same.", "shots": [s["id"]], "change": {"shots": [{"id": s["id"], "see": "draw", "key": False}]}})
    if len(shots) > 4 and not any(s["see"] == "text" for s in shots[-3:]) and not shots[-1]["caption"]:
        out.append({"id": "remember", "text": "What people should remember is not on the screen near the end.", "shots": [shots[-1]["id"]], "words": "Near the end, show what people must remember in large words, and have it said."})
    if not follow:
        run = 1
        for n in range(1, len(shots) + 1):
            if n < len(shots) and shots[n]["see"] == shots[n - 1]["see"]:
                run += 1
                continue
            kind = shots[n - 1]["see"]
            if run > 3 and kind in ("draw", "text"):
                a, b = shots[n - run]["id"], shots[n - 1]["id"]
                out.append({"id": f"row-{a}-{b}", "text": f"Shots {{{a}}} to {{{b}}} are all {KINDS[kind]}. That gets tiring.", "shots": [s["id"] for s in shots[n - run : n]], "words": f"Shots {n - run + 1} to {n} are all {KINDS[kind]}: break them up with another kind of shot."})
            run = 1
    spare = [f for f in files if not f.get("page") and not any(uses(s, f["file"]) for s in shots)]
    if spare:
        names = ", ".join(f["name"] for f in spare[:3]) + (" and more" if len(spare) > 3 else "")
        out.append({"id": "files-" + "-".join(f["id"][5:] for f in spare), "text": f"{'One of your files is' if len(spare) == 1 else f'{len(spare)} of your files are'} in no shot: {names}.", "shots": [], "words": "Use my files " + ", ".join(f["id"] for f in spare[:8]) + " where they fit, instead of drawn or filmed shots. If one does not help, say why."})
    return out


def advice(dr, d, items, lengths):
    """What Vimmer would change: the AI's tips that still fit, then what is told without it. In a
    text, {shot-3} stands for that shot's number."""
    kept = dr._read("advice.json") or {}
    gone, tips = set(kept.get("gone") or []), []
    now = left_usd(dr, d)
    follow = bool((dr._read("source.json") or {}).get("follow"))
    said = [t for t in kept.get("tips") or [] if base_of(d, t["change"]) == t["base"]]
    for t in said + local_tips(d, items, lengths, dr.user_files(), follow):
        if t["id"] in gone or len(tips) >= MOST_TIPS:
            continue
        usd, shots = None, t.get("shots") or [x["id"] for x in t.get("change", {}).get("shots") or [] if any(s["id"] == x["id"] for s in d["shots"])]
        # What the AI already speaks of is not told a second time.
        if "base" not in t and any(set(shots) & set(x["shots"]) for x in tips if x["ai"]):
            continue
        if "change" in t:
            try:
                new = changed(d, t["change"], dr.state["jobs"])
            except Problem:
                continue
            usd = round(left_usd(dr, new) - now, 2)
        tips.append({"id": t["id"], "text": t["text"], "shots": shots, "words": t.get("words"), "usd": usd, "ai": "base" in t})
    return {"good": kept.get("good") or "", "looked": "good" in kept, "tips": tips}


def tip(dr, i, drop):
    """Makes the change of a tip, or puts the tip away."""
    d = dr.script()
    kept = dr._read("advice.json") or {}
    if not drop:
        v = view(dr)
        files, follow = dr.user_files(), v["follow"]
        t = next((t for t in (kept.get("tips") or []) + local_tips(d, dr.status(d), v["lengths"], files, follow) if t["id"] == i and "change" in t), None)
        if not t or i not in [x["id"] for x in v["advice"]["tips"]]:
            raise Problem("The storyboard changed since; this no longer fits.")
        # Not noted: when the change is taken back, the tip is there again.
        dr.save_script(changed(d, t["change"], dr.state["jobs"]))
    else:
        dr.write("advice.json", {"tips": [], **kept, "gone": sorted({*(kept.get("gone") or []), i})})


def view(dr, d=None):
    """What there is of the drama; of `d`, not saved, when it is given."""
    d = d or dr.script()
    items = dr.status(d)
    pending = PENDING
    price = {k: cents_up(sum(i["usd"] for i in items if i["kind"] in kinds and i["state"] in pending)) for k, kinds in STAGES.items()}
    seconds = sum(s["seconds"] for s in d["shots"] if s["see"] == "film")
    lengths = {s["id"]: about_seconds(s, d["language"]) for s in d["shots"]}
    source = dr._read("source.json") or {}
    return {
        "ok": True,
        "drama": d,
        "seconds": seconds,
        "lengths": lengths,
        "length": round(sum(lengths.values())),
        "amounts": amounts(dr, d),
        "follow": bool(source.get("follow")),
        "leftOut": left_out(source.get("material", ""), d) if source.get("follow") else None,
        "items": [{
            "id": i["id"], "kind": i["kind"], "of": i["of"], "state": i["state"], "usd": i["usd"],
            "file": f"assets/drama/{i['record']['file']}" if i["state"] in ("done", "old") else None,
            "why": (i["record"] or {}).get("why") if i["state"] in ("refused", "failed", "unclear") else None,
            # What the look at it found: {"ok": bool or null (could not be looked at), "why": …}.
            "check": {k: v for k, v in i["record"]["check"].items() if k in ("ok", "why")} if i["state"] in ("done", "old") and i["record"].get("check") else None,
        } for i in items],
        "price": price,
        "sentUsd": round(dr.sent_usd(), 2),
        "canUndo": bool(dr._kept()),
        "files": [{**{k: f.get(k) for k in ("id", "file", "name", "kind", "seconds", "about")}, "used": sum(uses(s, f["file"]) for s in d["shots"])} for f in dr.user_files()],
        "advice": advice(dr, d, items, lengths),
        "models": [{"id": k, "label": m["label"], "usdPerSecond": m["usd_per_s"], "usd": cents_up(m["usd_per_s"] * seconds), "speaks": d["language"] in m["languages"]} for k, m in MODELS.items()],
    }


# ---- The service --------------------------------------------------------------------------------


class NoRedirect(urllib.request.HTTPRedirectHandler):
    """The key must not follow a redirect to another host."""

    def redirect_request(self, *a, **k):
        return None


class Fal:
    def __init__(self, key):
        self.key = key
        self.opener = urllib.request.build_opener(NoRedirect)

    def call(self, method, url, body=None):
        a, b = urlparse(url), urlparse(BASE)
        if (a.scheme, a.netloc) != (b.scheme, b.netloc):
            raise Problem("fal.ai gave an address elsewhere; the key was not sent there.")
        headers = {"Authorization": "Key " + self.key, "Content-Type": "application/json", "User-Agent": "vimmer"}
        if method == "POST":
            headers["X-Fal-Object-Lifecycle-Preference"] = json.dumps({"expiration_duration_seconds": KEEP_SECS})
        req = urllib.request.Request(url, method=method, data=None if body is None else json.dumps(body).encode(), headers=headers)
        with self.opener.open(req, timeout=60) as r:
            return json.load(r)


def explain(code, raw):
    """A refusal in words a person can act on."""
    try:
        detail = json.loads(raw).get("detail")
    except (ValueError, AttributeError):
        detail = None
    if isinstance(detail, list):
        detail = "; ".join(str(x.get("msg") or x) for x in detail if isinstance(x, dict)) or None
    detail = str(detail or raw or "").strip()[:400]
    if code == 401 or (code == 403 and "balance" not in detail.lower()):
        return f"fal.ai does not accept this key ({detail or code})."
    if code == 403:
        return "Your fal.ai balance is used up. Add credit at fal.ai/dashboard/billing, then press the button again to go on. Everything made so far is kept."
    if code == 422 and re.search(r"content|policy|safety|moderat|nsfw", detail, re.I):
        return f"fal.ai's content check refused it: {detail}. Change the wording and try again."
    return f"fal.ai refused it ({code}): {detail}"


def fetch(url, out):
    if urlparse(url).scheme != "https" and not BASE.startswith("http://127.0.0.1"):
        raise Problem("fal.ai gave an unsafe file address (not https).")
    tmp = out.with_name(out.name + ".part")
    out.parent.mkdir(parents=True, exist_ok=True)
    with urllib.request.urlopen(url, timeout=120) as f, open(tmp, "wb") as g:
        size = f.headers.get("Content-Length")
        got = 0
        while True:
            b = f.read(1 << 20)
            if not b:
                break
            got += len(b)
            g.write(b)
    if not got or (size and int(size) != got):
        tmp.unlink()
        raise OSError("The download broke off")
    os.replace(tmp, out)


class Stopped(Exception):
    pass


class Run:
    def __init__(self, dr, fal, limit, emit, judge=None):
        self.dr, self.fal, self.limit, self.emit, self.judge = dr, fal, limit, emit, judge
        self.redone = {}
        self.used = 0.0
        self.halt = None

    def stopped(self):
        return (self.dr.dir / "stop").exists()

    def one(self, item, urls):
        """Makes one item (or picks up its earlier request). Errors are kept in its record."""
        dr, i = self.dr, item["id"]
        j = item["record"]
        if not (j and item["state"] == "sent"):
            body = dict(item["body"])
            if item["kind"] == "shot":
                body[item["image"]] = urls[item["from"][0]]
            elif item["from"]:
                body["image_urls"] = [urls[f] for f in item["from"]]
            fix = ((j or {}).get("check") or {}).get("fix")
            if fix and j["key"] == "again":
                # Drawn again because of what the check found: say it.
                body["prompt"] += f" Important, the last attempt got this wrong: {fix}"
            with dr.lock:
                if self.halt:
                    raise Problem(self.halt)
                if self.stopped():
                    raise Stopped()
                if self.used + item["usd"] > self.limit + 1e-6:
                    raise Problem("Not made: it would go beyond the price you confirmed.")
                self.used += item["usd"]
                if j and j["status"] != "refused":
                    dr.state["earlier_usd"] = dr.state.get("earlier_usd", 0.0) + j["usd"]
                j = dr.state["jobs"][i] = {"status": "unclear", "why": "Sending it broke off, so it is unclear whether fal.ai received it. Check fal.ai/dashboard before making it again.", "key": item["key"], "usd": item["usd"], "take": (j or {}).get("take", 0) + 1}
                dr.save_state()
            try:
                a = self.fal.call("POST", f"{BASE}/{item['endpoint']}", body)
                sent = {"request": a["request_id"], "status_url": a["status_url"], "response_url": a["response_url"]}
            except urllib.error.HTTPError as e:
                why = explain(e.code, e.read(4000).decode(errors="replace"))
                with dr.lock:
                    # 4xx: not taken, so not charged. 5xx stays unclear.
                    if 400 <= e.code < 500:
                        j.update(status="refused", why=why)
                        self.used -= item["usd"]
                    if e.code in (401, 402, 403, 429):
                        self.halt = why
                    dr.save_state()
                raise Problem(j["why"])
            except (OSError, ValueError, KeyError):
                raise Problem(j["why"])
            with dr.lock:
                j.update(status="sent", at=int(time.time()), **sent)
                j.pop("why", None)
                dr.save_state()
        self.emit({"event": "item", "id": i, "state": "sent"})
        t0, bad = time.time(), 0
        while True:
            if self.stopped():
                raise Stopped()
            try:
                s = self.fal.call("GET", j["status_url"]).get("status")
                bad = 0
            except (OSError, ValueError) as e:
                bad += 1
                s = None
                if bad > 15:
                    raise Problem(f"fal.ai does not answer ({e}). It is still being made there; press the button again to pick it up at no extra cost.")
            if s == "COMPLETED":
                break
            if time.time() - t0 > MAX_WAIT_SECS:
                raise Problem("fal.ai is still making it. Press the button again later to pick it up at no extra cost.")
            time.sleep(POLL_SECS)
        try:
            r = self.fal.call("GET", j["response_url"])
            url = (r.get("video") or (r.get("images") or [{}])[0])["url"]
        except urllib.error.HTTPError as e:
            if e.code >= 500:
                raise Problem("fal.ai cannot give the result right now. Press the button again to pick it up at no extra cost.")
            why = explain(e.code, e.read(4000).decode(errors="replace"))
            with dr.lock:
                j.update(status="failed", why=why)
                dr.save_state()
            raise Problem(why)
        except (KeyError, IndexError):
            with dr.lock:
                j.update(status="failed", why="fal.ai finished but gave no file.")
                dr.save_state()
            raise Problem(j["why"])
        # A new take gets a new name: the old file stays, and nothing shows a stale one.
        name = f"{i}-{j['take']}.{item['ext']}"
        fetch(url, dr.files / name)
        with dr.lock:
            j.update(status="done", url=url, file=name)
            dr.save_state()
        if self.judge:
            self.emit({"event": "item", "id": i, "state": "checking"})
            check = self.judge(item, name)
            with dr.lock:
                j["check"] = check
                dr.save_state()
        self.emit({"event": "item", "id": i, "state": "done", "file": f"assets/drama/{name}"})

    def redo(self, items, rest):
        """Of the pictures just made, the ones found wrong are marked to be drawn again, as long
        as the confirmed price has room for them and for the `rest` still to be made."""
        out, planned = [], 0.0
        with self.dr.lock:
            for i in items:
                j = self.dr.state["jobs"].get(i["id"]) or {}
                n = self.redone.get(i["id"], 0)
                if j.get("status") != "done" or (j.get("check") or {}).get("ok") is not False or n >= MAX_REDO:
                    continue
                if self.used + rest + planned + i["usd"] > self.limit + 1e-6:
                    continue
                planned += i["usd"]
                self.redone[i["id"]] = n + 1
                j["key"] = "again"
                out.append(i["id"])
            if out:
                self.dr.save_state()
        return out

    def go(self, stage, again=None, only=None):
        dr = self.dr
        d = dr.script()
        (dr.dir / "stop").unlink(missing_ok=True)
        # What has to be made before this stage: a picture drawn from a face that is still to
        # change would be paid for twice.
        before = [k for s in list(STAGES)[:list(STAGES).index(stage)] for k in STAGES[s]]
        problems, tried, cancelled = {}, set(), False
        if again:
            with dr.lock:
                j = dr.state["jobs"].get(again)
                if j and j["status"] == "sent":
                    raise Problem("This one is still being made.")
                if j:
                    j["key"] = "again"
                    if j["status"] == "unclear":
                        j["status"] = "failed"
                    dr.save_state()
        at_once = MODELS[d["model"]]["at_once"] if stage == "shots" else 2
        while True:
            items = dr.status(d)
            state = {i["id"]: i["state"] for i in items}
            if any(i["kind"] in before and i["state"] != "done" for i in items):
                raise Problem("Some scenes are not drawn yet. Draw the scenes first." if stage == "shots" else "Some people or props are not drawn yet. Draw them first.")
            ready = [i for i in items if i["kind"] in STAGES[stage] and i["id"] not in tried and i["state"] not in ("done", "unclear") and all(state[f] == "done" for f in i["from"])]
            if again or only:
                ready = [i for i in ready if i["id"] in (only or [again])]
            if not ready or self.halt or cancelled:
                break
            urls = {k: j["url"] for k, j in dr.state["jobs"].items() if j.get("url")}

            def work(i):
                try:
                    self.one(i, urls)
                except Stopped:
                    return "stop"
                except (Problem, OSError) as e:
                    problems[i["id"]] = str(e)
                    self.emit({"event": "item", "id": i["id"], "state": "problem", "why": str(e)})
                return None

            tried.update(i["id"] for i in ready)
            with ThreadPoolExecutor(at_once) as pool:
                cancelled = "stop" in list(pool.map(work, ready))
            if self.judge and stage != "shots" and not cancelled and not self.halt:
                left = [i for i in dr.status(d) if i["kind"] in STAGES[stage] and i["id"] not in tried and i["state"] not in ("done", "unclear") and (not (again or only) or i["id"] in (only or [again]))]
                tried -= set(self.redo(ready, sum(i["usd"] for i in left)))
        (dr.dir / "stop").unlink(missing_ok=True)
        return {"event": "end", "ok": not problems and not cancelled, "cancelled": cancelled, "problems": problems, "halted": self.halt}


# ---- Looking at what was made --------------------------------------------------------------------


def bare(text):
    """A line for comparing: no marks, figures as Chinese recognition and scripts both write them."""
    return re.sub(r"[\W_]+", "", text).lower().translate(str.maketrans("0123456789", "零一二三四五六七八九"))


def levels(ffmpeg, file):
    """The sound of a clip as loudness (dB) of each 50 ms."""
    r = subprocess.run([ffmpeg, "-v", "error", "-nostdin", "-i", str(file), "-ac", "1", "-ar", "8000", "-f", "s16le", "-"], capture_output=True)
    pcm = struct.unpack(f"<{len(r.stdout) // 2}h", r.stdout[: len(r.stdout) // 2 * 2])
    out = []
    for n in range(0, len(pcm) - 399, 400):
        rms = math.sqrt(sum(x * x for x in pcm[n : n + 400]) / 400)
        out.append(20 * math.log10(max(rms, 1) / 32768))
    return out


def cut_off(db):
    """Whether somebody still speaks when the clip ends: its last 0.1 s about as loud as the
    speech, and well above the quiet of the place (a noisy crowd is loud everywhere)."""
    if len(db) < 20:
        return False
    rank = sorted(db)
    quiet, loud = rank[len(rank) // 10], rank[-max(1, len(rank) // 5)]
    return loud - quiet > 14 and min(db[-2:]) > loud - 5


class Judge:
    """Looks at one finished item: {"ok", "why" (for the user), "fix" (for drawing it again)}."""

    def __init__(self, dr, ffmpeg="ffmpeg", whisper=None, whisper_model=None, whisper_cpu=False):
        self.dr, self.d, self.ffmpeg = dr, dr.script(), ffmpeg
        self.whisper = [whisper, "-m", whisper_model] + (["-ng"] if whisper_cpu else []) if whisper and whisper_model else None
        self.hearing = threading.Lock()

    def heard(self, file, work):
        """The words recognised in a clip on this computer; None when that is not possible."""
        if not self.whisper:
            return None
        wav = Path(work) / "sound.wav"
        try:
            subprocess.run([self.ffmpeg, "-v", "error", "-nostdin", "-y", "-i", str(file), "-ac", "1", "-ar", "16000", str(wav)], check=True, capture_output=True, timeout=60)
            with self.hearing:
                r = subprocess.run([*self.whisper, "-l", self.d["language"], "-np", "-nt", "-f", str(wav)], check=True, capture_output=True, timeout=300)
            return " ".join(r.stdout.decode("utf-8", errors="replace").split())
        except (OSError, subprocess.SubprocessError):
            return None

    def small(self, file, out, vf):
        """The picture (or a sheet of a clip's frames) as a JPEG small enough to send."""
        try:
            subprocess.run([self.ffmpeg, "-v", "error", "-nostdin", "-y", "-i", str(file), "-vf", vf, "-frames:v", "1", "-q:v", "4", str(out)], check=True, capture_output=True, timeout=60)
            return str(out)
        except (OSError, subprocess.SubprocessError):
            return None

    def __call__(self, item, name):
        try:
            with tempfile.TemporaryDirectory() as work:
                return self.look(item, name, work)
        except (OSError, ValueError, KeyError, subprocess.SubprocessError) as e:
            return {"ok": None, "why": f"Not checked: {e}"}

    def look(self, item, name, work):
        d, file, facts, sure = self.d, self.dr.files / name, [], []
        shot = next((s for s in d["shots"] if s["id"] == item["of"]), None)
        images = []
        if item["kind"] == "shot":
            sheet = self.small(file, Path(work) / "made.jpg", f"fps=6/{shot['seconds']},scale=360:-2,tile=3x2")
            images.append({"label": "Six moments of the finished shot, in order (left to right, top row first)", "file": sheet})
            still = self.dr.state["jobs"].get(f"picture-{shot['id']}") or {}
            if still.get("file"):
                images.append({"label": "The approved still the shot starts from", "file": self.small(self.dr.files / still["file"], Path(work) / "still.jpg", "scale=512:-2")})
            if filmed_voice(shot):
                heard = self.heard(file, work)
                if heard is not None:
                    facts.append(f"Speech recognition heard: \"{heard}\".")
                    if difflib.SequenceMatcher(None, bare(heard), bare(shot["line"])).ratio() < 0.45:
                        sure.append("words")
                if cut_off(levels(self.ffmpeg, file)):
                    sure.append("cut")
        else:
            images.append({"label": "The finished picture", "file": self.small(file, Path(work) / "made.jpg", "scale=768:-2")})
            for f in item["from"]:
                ref = self.dr.state["jobs"].get(f) or {}
                if ref.get("file") and not f.startswith("picture-"):
                    images.append({"label": f"Reference: {f.split('-', 1)[1]}", "file": self.small(self.dr.files / ref["file"], Path(work) / f"{f}.jpg", "scale=320:-2")})
        images = [x for x in images if x["file"]]
        found = self.ask(item, shot, images, facts, work) if images else {"ok": None, "why": "Not checked: the file does not open."}
        if sure:
            # What this computer can tell by itself holds whatever the AI says.
            words = {"cut": "The end of the line is cut off.", "words": "What is said differs from the line."}
            why = "".join([words[x] for x in sure] + ([found["why"]] if found.get("ok") is False else []))
            return {**found, "ok": False, "why": why}
        return found

    def ask(self, item, shot, images, facts, work):
        d = self.d
        want = {"kind": item["kind"], "asked": item["body"]["prompt"]}
        if shot:
            place = next((p["look"] for p in d["places"] if p["id"] == shot["place"]), "")
            want.update({k: shot[k] for k in ("about", "characters", "props", "picture", "action", "speaker", "line")}, place=place)
            # What a narrator says is not in the shot.
            if item["kind"] == "shot" and not filmed_voice(shot):
                want.update(speaker="", line="")
        request = Path(work) / "request.json"
        request.write_text(json.dumps({"language": d["language"], "want": want, "facts": facts, "images": images}), encoding="utf-8")
        # The checker gets the AI's key and not fal.ai's; what it is sent holds no text of the user's
        # that would need keeping.
        env = {k: v for k, v in os.environ.items() if k not in ("VIMMER_FAL_KEY", "VIMMER_SENT_DIR")}
        r = subprocess.run([sys.executable, "-I", os.path.join(HERE, "check_drama.py"), "--request", str(request)], capture_output=True, timeout=240, env=env)
        lines = r.stdout.decode("utf-8", errors="replace").strip().splitlines()
        a = json.loads(lines[-1]) if lines else {"ok": False, "error": {"message": "no answer"}}
        if not a.get("ok"):
            return {"ok": None, "why": f"Not checked: {(a.get('error') or {}).get('message')}"}
        with self.dr.lock:
            self.dr.state["check_usd"] = self.dr.state.get("check_usd", 0.0) + ((a.get("usage") or {}).get("cost_usd") or 0.0)
        return {"ok": a["fine"], "why": a["why"], "fix": a["fix"]}


def check(dr, judge, emit):
    """Looks at everything that is made and was not looked at (or could not be)."""
    todo = [i for i in dr.status(dr.script()) if i["state"] == "done" and ((i["record"].get("check") or {}).get("ok") is None)]
    wrong = 0

    def one(i):
        if (dr.dir / "stop").exists():
            return None
        v = judge(i, i["record"]["file"])
        with dr.lock:
            dr.state["jobs"][i["id"]]["check"] = v
            dr.save_state()
        emit({"event": "item", "id": i["id"], "state": "done", "check": v["ok"]})
        return v["ok"]

    (dr.dir / "stop").unlink(missing_ok=True)
    with ThreadPoolExecutor(3) as pool:
        wrong = sum(1 for ok in pool.map(one, todo) if ok is False)
    cancelled = (dr.dir / "stop").exists()
    (dr.dir / "stop").unlink(missing_ok=True)
    return {"event": "end", "ok": True, "cancelled": cancelled, "problems": {}, "halted": None, "checked": len(todo), "wrong": wrong}


# ---- The video ----------------------------------------------------------------------------------


def speech_parts(ffmpeg, file, seconds, line, language):
    """Where the line is spoken in the shot: [(start, end)], from the clip's own sound. Noises
    before the line (paper, a door) are left out: parts are taken from the end back until they
    are long enough for the words."""
    r = subprocess.run([ffmpeg, "-hide_banner", "-nostdin", "-i", str(file), "-af", "highpass=f=150,silencedetect=n=-30dB:d=0.25", "-f", "null", "-"], capture_output=True, text=True, errors="replace")
    parts, at = [], 0.0
    for kind, t in re.findall(r"silence_(start|end): (-?[\d.]+)", r.stderr):
        t = min(max(float(t), 0.0), seconds)
        if kind == "start":
            if t - at > 0.05:
                parts.append((at, t))
            at = seconds
        else:
            at = t
    if seconds - at > 0.05:
        parts.append((at, seconds))
    parts = [(a, b) for a, b in parts if b - a >= 0.08]
    need, got, out = speech_seconds(line, language) * 0.7, 0.0, []
    for a, b in reversed(parts):
        # Long enough already: only a first word just before still belongs to it.
        if got >= need and (out[0][0] - b > 0.5 or b - a < 0.25):
            break
        out.insert(0, (a, b))
        got += b - a
    return out or [(0.3, seconds - 0.1)]


def pieces(line, language):
    """The line in subtitle pieces, cut at its punctuation; the marks at a piece's end go."""
    cut = re.split(r"(?<=[，。！？；、,.!?;])\s*", line) if language != "en" else re.split(r"(?<=[,.!?;])\s+", line)
    out = []
    for p in (p.strip() for p in cut):
        if not re.search(r"\w", p):
            continue
        # Very short pieces ("嗯，") join the next.
        if out and len(re.sub(r"\W", "", out[-1])) < (3 if language != "en" else 6):
            out[-1] += ("" if language != "en" else " ") + p
        else:
            out.append(p)
    return [re.sub(r"[，。、；,;.]+$", "", p) for p in out] or [line]


def cues(parts, line, language, offset, seconds):
    """Each piece from where it is said. A piece starts after the pause nearest to where its
    share of the words puts it; without a pause near there, at that place."""
    texts = pieces(line, language)
    total = sum(b - a for a, b in parts)
    weight = [max(1, len(re.sub(r"\W", "", t))) for t in texts]
    # The pauses: how much was spoken before each, where it begins, where it ends.
    pauses, spoken = [], 0.0
    for (a, b), (c, _) in zip(parts, parts[1:]):
        spoken += b - a
        pauses.append((spoken, b, c))

    def at(said):
        for a, b in parts:
            if said <= b - a + 1e-9:
                return a + said
            said -= b - a
        return parts[-1][1]

    starts, ends, done = [parts[0][0]], [], 0
    for w in weight[:-1]:
        done += w
        said = done / sum(weight) * total
        near = min((p for p in pauses if p[2] > starts[-1]), key=lambda p: abs(p[0] - said), default=None)
        if near and abs(near[0] - said) <= total * 0.2:
            ends.append(min(near[2], near[1] + 0.3))
            starts.append(near[2])
        else:
            ends.append(at(said))
            starts.append(at(said))
    ends.append(min(seconds, parts[-1][1] + 0.3))
    out = [{"start_ms": int((offset + a) * 1000), "end_ms": int((offset + max(b, a + 0.4)) * 1000), "text": t} for a, b, t in zip(starts, ends, texts)]
    for x, y in zip(out, out[1:]):
        x["end_ms"] = min(x["end_ms"], y["start_ms"])
    end = int((offset + seconds) * 1000)
    out[-1]["end_ms"] = min(out[-1]["end_ms"], end)
    return [c for c in out if c["end_ms"] > c["start_ms"]]


def own_cues(heard, start, language, offset, seconds):
    """The subtitles of what is said in the user's clip while the shot shows it."""
    out = []
    for x in heard:
        a, b = max(0.0, x["from"] - start), min(seconds, x["to"] - start)
        # Half a sentence at a cut is not worth its subtitle.
        if b > a and (b - a) * 2 >= x["to"] - x["from"]:
            out += cues([(a, b)], x["text"], language, offset, seconds)
    for a, b in zip(out, out[1:]):
        a["end_ms"] = min(a["end_ms"], b["start_ms"])
    return out


def picture_size(file):
    """(width, height) of a PNG, JPEG or WebP, or None."""
    with open(file, "rb") as f:
        b = f.read(1 << 20)
    if b[:8] == b"\x89PNG\r\n\x1a\n" and len(b) >= 24:
        return struct.unpack(">II", b[16:24])
    if b[:4] == b"RIFF" and b[8:12] == b"WEBP" and len(b) >= 30:
        if b[12:16] == b"VP8X":
            return 1 + int.from_bytes(b[24:27], "little"), 1 + int.from_bytes(b[27:30], "little")
        if b[12:16] == b"VP8 ":
            return struct.unpack("<H", b[26:28])[0] & 0x3FFF, struct.unpack("<H", b[28:30])[0] & 0x3FFF
        if b[12:16] == b"VP8L":
            n = int.from_bytes(b[21:25], "little")
            return (n & 0x3FFF) + 1, (n >> 14 & 0x3FFF) + 1
    if b[:2] == b"\xff\xd8":
        at = 2
        while at + 9 < len(b):
            if b[at] != 0xFF:
                at += 1
                continue
            kind = b[at + 1]
            if kind in (0xC0, 0xC1, 0xC2, 0xC3):
                h, w = struct.unpack(">HH", b[at + 5 : at + 9])
                return w, h
            if kind == 0xFF:
                at += 1
            elif 0xD0 <= kind <= 0xD8 or kind == 1:
                at += 2
            else:
                at += 2 + struct.unpack(">H", b[at + 2 : at + 4])[0]
    return None


# When the first of the user's pictures comes on, so that the people are seen before it.
SCREEN_AFTER = 0.8


def fitted(file, room, wide, top, size):
    """The box (x, y, width, height) that shows a picture whole, in the middle of the room for it."""
    W, H = size
    w, h = picture_size(file) or (9, 16)
    height = min(room, wide * W * h / w / H)
    width = height * H * w / h / W
    return (1 - width) / 2, top + (room - height) / 2, width, height


def phone_frame(name, box, size, time):
    W, H = size
    x, y, width, height = box
    edge = 0.007
    return {"id": name, "kind": "shape", "shape": "rect", "fill": "#0b0b0e", "stroke": "#3a3a40", "stroke_width": 0.001, "corner_radius": 0.03 + edge, "x": x - edge * H / W, "y": y - edge, "width": width + 2 * edge * H / W, "height": height + 2 * edge, **time}


def rounded(layers):
    return [{k: round(v, 4) if isinstance(v, float) else v for k, v in x.items()} for x in layers]


def screen_layers(project, s, seconds, said, size=FORMATS["portrait"]):
    """The user's own pictures over a shot, large in the middle with the scene dimmed behind, each
    from its words on (`said`: when each piece of the line begins, in ms from the shot's start)."""
    screens = [x for x in s.get("screens") or [] if (project / x["file"]).is_file()]
    if not screens:
        return []
    total, first = round(seconds * 1000), round(min(SCREEN_AFTER, seconds / 4) * 1000)
    starts = []
    for n, x in enumerate(screens):
        at = None
        if x["at"]:
            words = bare(x["at"])
            at = next((ms for text, ms in said if words in bare(text) or bare(text) in words), None)
        if at is None:
            at = first + (total - first) * n // len(screens)
        starts.append(min(max(at, first, starts[-1] + 300 if starts else 0), max(first, total - 300)))
    # Without a line the last moment belongs to the people again.
    end = total if s["line"] or total < 2500 else total - 700
    fade = {"kind": "fade", "duration_ms": 200}
    out = [{"id": "screen-dim", "kind": "shape", "shape": "rect", "fill": "#000000", "opacity": 0.55, "x": 0, "y": 0, "width": 1, "height": 1, "start_ms": starts[0], "end_ms": end, "enter": fade, "exit": fade}]
    # Above the subtitles.
    top, room, wide = 0.04, 0.68, 0.86
    for n, x in enumerate(screens):
        left, y, width, height = box = fitted(project / x["file"], room, wide, top, size)
        time = {"start_ms": starts[n], "end_ms": starts[n + 1] + 200 if n + 1 < len(screens) else end}
        round_ = 0.03 if x["phone"] else 0.01
        if x["phone"]:
            out.append({**phone_frame(f"screen-{n + 1}-frame", box, size, time), "enter": fade})
        out.append({"id": f"screen-{n + 1}", "kind": "image", "src": x["file"], "fit": "contain", "corner_radius": round_, "x": left, "y": y, "width": width, "height": height, **time, "enter": fade})
    out[-1]["exit"] = fade
    if out[-2]["id"].endswith("-frame"):
        out[-2]["exit"] = fade
    return rounded(out)


# Background, light and accent of the text shots, by the video's mood.
COLOURS = {
    "calm": ("#0f1f2e", "#2b6f8f", "#8fd3f0"), "warm": ("#2a1a12", "#a4552a", "#ffc48a"), "hopeful": ("#10261f", "#2c8a68", "#9ff0c8"), "happy": ("#2b1430", "#b0418c", "#ffd166"),
    "tense": ("#16161c", "#7a1f2b", "#ff8f8f"), "epic": ("#141433", "#4a3fb5", "#c3b8ff"), "playful": ("#132a3a", "#d1613a", "#ffe08a"), "reflective": ("#1d1b26", "#5a5278", "#d8cff5"),
}
# How stills move, one after the other.
MOTIONS = ("zoom_in", "pan_left", "zoom_out", "pan_right")
FADE = {"kind": "fade", "duration_ms": 300}


def rows_of(line, f, wide, size):
    """How many rows a line takes in a box of this width, with letters of this size."""
    return max(1, math.ceil(sum(1.0 if ord(c) > 0x2E7F else 0.56 for c in line) * f / (wide * size[0] / size[1])))


def text_size(text, wide, room, size, most, least=0.026):
    """The largest letters (a fraction of the frame's height) with which `text` fits a box."""
    f = most
    while f > least and sum(rows_of(x, f, wide, size) for x in text.splitlines() or [""]) * f * 1.25 > room:
        f -= 0.002
    return round(f, 4)


def text_layers(s, seconds, d, size):
    """A text shot: the big words, its caption as a small line above them, and the points one
    after the other while the words are said."""
    base, glow, accent = COLOURS[d["mood"]]
    end, points = round(seconds * 1000), s["points"]
    out = [
        {"id": "text-ground", "kind": "shape", "shape": "rect", "fill": base, "x": 0, "y": 0, "width": 1, "height": 1, "z": -10},
        {"id": "text-glow", "kind": "shape", "shape": "ellipse", "fill": glow, "opacity": 0.35, "x": 0.5, "y": 0.2, "width": 1.5, "height": 0.6, "anchor": "center", "z": -9, "keyframes": [{"at_ms": 0, "scale": 0.9}, {"at_ms": end, "scale": 1.15}]},
    ]
    top, room = 0.2, (0.24 if points else 0.46)
    # A wide frame is lower: letters of the same height are smaller in it.
    k = 1 if size[1] > size[0] else 1.6
    if s["caption"]:
        out.append({"id": "text-label", "kind": "text", "x": 0.08, "y": 0.12, "width": 0.84, "height": 0.06, "text": s["caption"], "font_size": text_size(s["caption"], 0.84, 0.06, size, 0.032 * min(k, 1.4)), "weight": 600, "align": "center", "color": accent, "enter": FADE})
    big = text_size(s["big"], 0.84, room, size, (0.075 if points else 0.11) * k)
    # A layer of its own for each line: the renderer makes one paragraph of a text.
    lines = [(x, rows_of(x, big, 0.84, size) * big * 1.25) for x in s["big"].splitlines()]
    y = top + (room - sum(h for _, h in lines)) / 2
    for n, (x, h) in enumerate(lines, 1):
        out.append({"id": f"text-big-{n}", "kind": "text", "x": 0.08, "y": y, "width": 0.84, "height": h, "text": x, "font_size": big, "weight": 800, "align": "center", "enter": {"kind": "pop", "duration_ms": 400}})
        y += h
    # The rows share the time after the headline; the last one stays long enough to be read.
    row, first = 0.3 / max(1, len(points)), min(500, end // 4)
    row = min(row, 0.075)
    for n, p in enumerate(points):
        y = top + room + 0.015 + n * row
        at = first + round((end * 0.75 - first) * n / len(points))
        rise = {"start_ms": max(0, at), "enter": {"kind": "slide_up", "duration_ms": 300}}
        out.append({"id": f"text-point-{n + 1}-row", "kind": "shape", "shape": "rect", "fill": "#ffffff1a", "corner_radius": 0.012, "x": 0.08, "y": y, "width": 0.84, "height": row * 0.86, **rise})
        out.append({"id": f"text-point-{n + 1}", "kind": "text", "x": 0.12, "y": y, "width": 0.76, "height": row * 0.86, "text": p, "font_size": text_size(p, 0.76, row * 0.8, size, 0.036 * min(k, 1.3), 0.018), "weight": 700, "align": "left", **rise})
    return rounded(out)


def caption_layer(shots, n, seconds):
    """The words on the picture. The same ones over several shots in a row stand still instead of
    blinking."""
    s = shots[n]
    first = not n or shots[n - 1]["caption"] != s["caption"]
    last = n + 1 == len(shots) or shots[n + 1]["caption"] != s["caption"]
    layer = {
        "id": "caption", "kind": "text", "x": 0.06, "y": 0.14 if s["line"] else 0.76, "width": 0.88, "text": s["caption"], "font_size": 0.034, "weight": 700, "align": "center",
        # Read on any picture, also over a sign; without a line it has the subtitles' place, and stays.
        "background": {"color": "#000000b3", "padding": 0.4, "radius": 0.25},
        "start_ms": 200 if first else 0, "end_ms": min(2400, round(seconds * 1000)) if last and s["line"] else round(seconds * 1000),
    }
    if first:
        layer["enter"] = FADE
    if last:
        layer["exit"] = FADE
    return layer


def timeline(dr, ffmpeg):
    """The video from what there is now. A shot not filmed yet shows its still and is spoken by the
    free voices, one not drawn yet shows what it is about: so the whole can be watched before
    anything is paid for, and each shot takes its place in it when it is made."""
    d = dr.script()
    size = FORMATS[d["format"]]
    items = {i["id"]: i for i in dr.status(d)}
    files = dr.user_files()
    voices = {NARRATOR: d["narrator"], **{c["id"]: c["voice"] for c in d["characters"]}}

    def made(i):
        return items[i]["record"]["file"] if i in items and items[i]["state"] in ("done", "old") else None

    scenes, subtitles, at, spoken_free, moved = [], [], 0.0, False, 0
    for n, s in enumerate(d["shots"]):
        clip = made(s["id"]) if s["see"] == "film" else None
        still = made(f"picture-{s['id']}")
        own = s["own"] if s["see"] == "own" and s["own"] and (dr.project / s["own"]).is_file() else None
        heard = []
        acted = clip and filmed_voice(s)
        parts = speech_parts(ffmpeg, dr.files / clip, s["seconds"], s["line"], d["language"]) if acted else []
        if parts:
            # A spoken shot is cut soon after its last word; what was filmed beyond stays in the file.
            seconds = round(min(s["seconds"], max(MIN_CUT, parts[-1][1] + TAIL)), 2)
        elif s["line"] and not acted:
            # Shorter than it will be: the timeline makes it as long as the voice, once that is there.
            seconds = round(voice_seconds(s["line"], d["language"]) * 0.8, 2)
        else:
            seconds = s["show"] or s["seconds"]
        scene = {"id": s["id"], "duration_ms": round(seconds * 1000), "text": None, "highlights": [], "image": None, "motion": "static", "audio": None}
        layers = []
        if clip:
            scene["video"] = {"src": f"assets/drama/{clip}", "volume": 1}
            if s["show"]:
                scene["video"]["trim_start_ms"] = round((s["seconds"] - seconds) * 500)
            if s["line"] and not acted:
                # Its own sound under the voice; a little slower when the voice needs longer.
                scene["video"].update(volume=0.3, fit_time="stretch")
        elif own and CLIP.search(own):
            scene["video"] = {"src": own, "volume": 0.2 if s["line"] else 1, **({"trim_start_ms": round(s["from"] * 1000)} if s.get("from") else {})}
            heard = [] if s["line"] else [x for f in files if f["file"] == own for x in f.get("said") or []]
        elif own and s["phone"]:
            box, whole = fitted(dr.project / own, 0.7, 0.86, 0.05, size), {}
            base, glow, _ = COLOURS[d["mood"]]
            layers = rounded([
                {"id": "own-ground", "kind": "shape", "shape": "rect", "fill": base, "x": 0, "y": 0, "width": 1, "height": 1, "z": -10},
                {"id": "own-glow", "kind": "shape", "shape": "ellipse", "fill": glow, "opacity": 0.35, "x": 0.5, "y": 0.4, "width": 1.5, "height": 0.7, "anchor": "center", "z": -9},
                {**phone_frame("own-frame", box, size, whole), "enter": FADE},
                {"id": "own-screen", "kind": "image", "src": own, "fit": "contain", "corner_radius": 0.03, "x": box[0], "y": box[1], "width": box[2], "height": box[3], "enter": FADE},
            ])
        elif s["see"] == "text":
            layers = text_layers(s, seconds, d, size)
        elif own or s["see"] != "own" and still:
            scene["image"] = own or f"assets/drama/{still}"
            scene["motion"] = MOTIONS[moved % len(MOTIONS)]
            moved += 1
        else:
            about = s["about"] or ("Your picture goes here" if s["see"] == "own" else s["picture"])
            layers = text_layers({**s, "caption": "", "big": about, "points": []}, seconds, {**d, "mood": "reflective"}, size)
        if s["line"] and not acted:
            scene["narration"] = {"voice": voices.get(s["speaker"]) or None, "text": s["line"]}
            spoken_free = True
        elif clip or own:
            # Its subtitles are the script's words, or it has none.
            scene["auto_subtitles"] = False
        if n and s["cut"] == "fade":
            scene["transition_in"] = {"kind": "fade", "duration_ms": 500}
        if s["caption"] and s["see"] != "text":
            layers = layers + [caption_layer(d["shots"], n, seconds)]
        spoken = cues(parts, s["line"], d["language"], at, seconds) if parts else own_cues(heard, s.get("from") or 0, d["language"], at, seconds)
        layers = screen_layers(dr.project, s, seconds, [(c["text"], c["start_ms"] - int(at * 1000)) for c in spoken], size) + layers
        if layers:
            scene["layers"] = layers
        scenes.append(scene)
        subtitles += spoken
        at += seconds
    out = {
        "fps": 30, "resolution": {"width": size[0], "height": size[1]}, "scenes": scenes, "subtitles": subtitles,
        "music": {"pick": {"mood": d["mood"]}, "volume": 0.25, "fade_in_ms": 800, "fade_out_ms": 1200},
        # Away from the buttons phone apps lay over the bottom of the picture.
        "subtitle_box": {"x": 0.5, "y": 0.8 if size[1] > size[0] else 0.93},
    }
    if spoken_free:
        out["settings"] = {"subtitles": {"auto": "on"}}
    else:
        for x in scenes:
            x.pop("auto_subtitles", None)
    return out


# ---- Commands -----------------------------------------------------------------------------------


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("what", choices=["take", "view", "change", "undo", "run", "check", "build", "advise", "tip"])
    p.add_argument("--dir", required=True)
    p.add_argument("--language", default="zh")
    p.add_argument("--model", default="kling")
    p.add_argument("--format", choices=list(FORMATS), help="for a script that names none")
    p.add_argument("--stage", choices=list(STAGES), default="cast")
    p.add_argument("--limit", type=float, default=0.0)
    p.add_argument("--again", help="make this item anew although it is made")
    p.add_argument("--only", help="make only these of the stage (ids, comma separated)")
    p.add_argument("--tip", help="the tip to follow")
    p.add_argument("--drop", action="store_true", help="put the tip away instead")
    p.add_argument("--check", action="store_true", help="have the AI look at each finished one")
    p.add_argument("--ffmpeg", default="ffmpeg")
    p.add_argument("--whisper")
    p.add_argument("--whisper-model")
    p.add_argument("--whisper-cpu", action="store_true")
    a = p.parse_args(argv)
    out_lock = threading.Lock()

    def emit(v):
        with out_lock:
            # ASCII: a Windows pipe is not UTF-8.
            print(json.dumps(v), flush=True)

    def judge():
        return Judge(dr, a.ffmpeg, a.whisper, a.whisper_model, a.whisper_cpu)

    try:
        dr = Drama(a.dir)
        if a.what == "take":
            d = tidy(dr.take(json.loads(sys.stdin.buffer.read().decode("utf-8"))), a.language, a.model, dr._read("drama.json"), a.format)
            dr.save_script(d)
            emit(view(dr))
        elif a.what == "undo":
            dr.undo()
            emit(view(dr))
        elif a.what == "change":
            reply = json.loads(sys.stdin.buffer.read().decode("utf-8"))
            before = dr.script()
            d = changed(before, named(reply, dr.user_files()), dr.state["jobs"])
            emit({**view(dr, d), "answer": str(reply.get("answer") or ""), "changes": differences(before, d)})
        elif a.what == "advise":
            # {"reply": what the AI said, "drama": the storyboard it was shown}
            got = json.loads(sys.stdin.buffer.read().decode("utf-8"))
            keep_advice(dr, got["reply"], got["drama"])
            emit(view(dr))
        elif a.what == "tip":
            tip(dr, a.tip, a.drop)
            emit(view(dr))
        elif a.what == "view":
            emit(view(dr))
        elif a.what == "check":
            emit(check(dr, judge(), emit))
        elif a.what == "build":
            emit({"ok": True, "timeline": timeline(dr, a.ffmpeg)})
        else:
            key = os.environ.get("VIMMER_FAL_KEY", "").strip()
            if not key:
                raise Problem("No fal.ai key is saved.")
            only = [x for x in (a.only or "").split(",") if x]
            emit(Run(dr, Fal(key), a.limit, emit, judge() if a.check else None).go(a.stage, a.again, only))
        return 0
    except (Problem, OSError, ValueError, KeyError) as e:
        why = str(e) if isinstance(e, Problem) else f"{type(e).__name__}: {e}"
        emit({"event": "end", "ok": False, "error": why})
        return 1


if __name__ == "__main__":
    sys.exit(main())
