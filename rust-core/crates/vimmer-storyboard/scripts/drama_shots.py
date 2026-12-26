#!/usr/bin/env python3
"""A storyboard's pictures and shots, made by fal.ai (Kling, Seedance), and the video from them.

Every shot chooses by itself what is seen (`see`) and who speaks (`speaker`):

    see      film  filmed by the video model from a drawn still     draw  the drawn still, moving slowly
             own   the user's own picture or clip                   text  big words and points
             animate  one of Vimmer's animations (`drama_animate.py`) with the shot's words in it
    speaker  a character's id (in the picture; heard from off it when the shot is not filmed),
             "narrator", or "" (nobody)

A filmed shot with `presenter` is one person speaking straight to the viewer. It is not acted by the
video model: the avatar model moves the still to the person's free voice, spoken on this computer
(`drama/speech/`, by the desktop app before the run). Cheaper, in every language, always the same voice.

People and props with an `image` look as in the user's own picture of them: nothing is drawn or paid
for them, and every shot is drawn from that picture. A prop's `phone` says that it is a phone's screen.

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
    drama_shots.py run   --dir PROJECT --stage cast|pictures|voices|shots --limit USD [--again ID | --only ID,ID]
                         [--check] [--ffmpeg F] [--whisper F --whisper-model F]
    drama_shots.py check --dir PROJECT ...            look at what is made and was not looked at yet
    drama_shots.py hear  --dir PROJECT ...            what is heard in each recorded line, on this computer
    drama_shots.py build --dir PROJECT --ffmpeg F     timeline.json from the finished shots
    drama_shots.py keep  --dir PROJECT --series DIR   its people, props and places, with their pictures
                                                      and voices, for the next videos of the series DIR;
                                                      `take --series DIR` gives them to a new one
    drama_shots.py version --dir COPY < {"format", "language", "replace": [[from, to], …], "title"}
                                                      makes a fresh copy of a project another version
    drama_shots.py rows  --dir PROJECT < {"names", "rows", "find"}  what a video for each row of a
                                                      table would be; nothing is saved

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

Voices (`same_voice`, Kling only). The video model gives a person another voice in every shot. With
`same_voice` a voice is made once for everybody who speaks in a filmed shot (a `voice` job, part of
the stage `shots`) from a sample of their free voice, `drama/voices/VOICE.wav`, which the desktop app
speaks before the run: so they sound as in the sample. Such shots cost a little more a second.

Studio voices (`sf_…`, `sm_…`) sound like people and cost a little: the lines one of them says one after
the other are recorded together (a `say` job, the stage `voices`), so that they flow, and cut into the
shots' lines (`assets/drama/say-….wav`). The free voices are used until then. An animated shot moves
with its words, so its line is always a recording: a free one is spoken on this computer before the
video is put together.

The key comes from VIMMER_FAL_KEY, goes to queue.fal.run only, and is never printed.
Standard library only.
"""

import argparse
import array
import base64
import copy
import difflib
import hashlib
import io
import json
import math
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request
import wave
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
        # A second in which a person speaks with a voice made for them.
        "voice_usd_per_s": 0.196,
    },
    "seedance": {
        "label": "Seedance 2.5",
        "endpoint": "bytedance/seedance-2.5/us/image-to-video",
        "image": "image_url",
        "usd_per_s": 0.473,
        "min_seconds": 4,
        "languages": ["zh", "en", "ja"],
        "input": {"generate_audio": True, "resolution": "720p", "codec": "H264"},
    },
}
# Who speaks to the viewer: a still moved to a recording. List prices of 2026-12-25.
AVATARS = {
    "pro": {"label": "Kling Avatar Pro", "endpoint": "fal-ai/kling-video/ai-avatar/v2/pro", "usd_per_s": 0.115},
    "standard": {"label": "Kling Avatar Standard", "endpoint": "fal-ai/kling-video/ai-avatar/v2/standard", "usd_per_s": 0.0562},
}
MAX_PRESENTED = 60
TO_CAMERA = "The person faces the viewer and looks straight into the camera, head, shoulders and hands visible, mouth closed, nobody else near."
MAKE_VOICE = "fal-ai/kling-video/create-voice"
VOICE_USD = 0.007
# Sent at once. What is beyond the account's own limit waits in fal.ai's queue.
AT_ONCE = 4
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
SEEN = ("film", "draw", "own", "text", "animate")
# How the AI says "filmed, by the presenter".
PRESENT = "present"
FORMATS = {"portrait": (1080, 1920), "landscape": (1920, 1080)}
NARRATOR = "narrator"
MAX_SHOTS, MAX_CHARACTERS, MAX_PLACES, MAX_PROPS = 60, 8, 8, 24
STAGES = {"cast": ("character", "prop"), "pictures": ("picture",), "voices": ("say",), "shots": ("voice", "shot")}
# What has to be made before a stage: a picture drawn from a face that is still to change would be
# paid for twice.
BEFORE = {"cast": (), "pictures": ("character", "prop"), "voices": (), "shots": ("character", "prop", "picture", "say")}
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
SONG = re.compile(r"assets/(?!\.\./|.*/\.\./)[^\\\x00-\x1f]+\.(?:mp3|wav|m4a|aac|flac|ogg)", re.I)
CLIP = re.compile(r"\.(?:mp4|mov|m4v|webm)$", re.I)
SCREEN_FILE = re.compile(r"assets/(?!\.\./|.*/\.\./)[^\\\x00-\x1f]+\.(?:png|jpe?g|webp)", re.I)
# The free voices (Kokoro) of each language; a speaker without one of their own gets the next.
VOICES = {
    "zh": {"f": ["zf_001", "zf_002", "zf_003", "zf_004", "zf_005"], "m": ["zm_009", "zm_010", "zm_011", "zm_012", "zm_013"]},
    "en": {"f": ["af_heart", "af_bella", "af_sarah", "bf_emma", "af_nicole"], "m": ["am_michael", "am_adam", "am_eric", "bm_george", "bm_lewis"]},
    "ja": {"f": ["jf_alpha", "jf_gongitsune", "jf_nezumi", "jf_tebukuro"], "m": ["jm_kumo"]},
}
VOICE = re.compile(r"[a-z][fm]_[a-z0-9_]{1,40}")
# The studio voices offered first, for each language; any other of the service's can be named too.
SAY = "bytedance/seed-tts/v3"
SAY_USD_PER_CHARACTER = 0.00002
MAX_SAID = 900
STUDIO = {
    "zh": {"f": ["sf_ji_xin_zh"], "m": ["sm_xiao_tian_zh"]},
    "en": {"f": ["sf_grace_en"], "m": ["sm_david_en"]},
    "ja": {"f": ["sf_haruka_ja"], "m": ["sm_takumi_ja"]},
}
SAY_LIKE = {
    "zh": "像真人在跟朋友聊天一样，自然、放松、有起伏，句与句之间正常停顿，不要播音腔。",
    "en": "Like a real person talking to a friend: natural, relaxed, lively, with normal pauses between sentences. Not an announcer.",
    "ja": "友人に話しかけるように、自然でリラックスした、抑揚のある話し方で。文と文の間は普通に間を置く。アナウンサー口調にはしない。",
}
HERE = os.path.dirname(os.path.abspath(__file__))
# Run with `python -I`, so the script directory is not on sys.path by default.
if HERE not in sys.path:
    sys.path.insert(0, HERE)

import drama_animate as da  # noqa: E402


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


def _number(v):
    try:
        v = float(v or 0)
    except (TypeError, ValueError):
        return 0.0
    return v if 0 <= v < 1e6 else 0.0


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


def _image(x, what):
    """The user's own picture of a person or a prop, or ""."""
    f = str(x.get("image") or "")
    if f and not SCREEN_FILE.fullmatch(f):
        raise Problem(f"{what}: {f} is not a picture of this project.")
    return f


# The look of what is only in the user's picture: nobody has to describe it.
AS_GIVEN = "As in the picture"


def _look(x, what):
    look = str(x.get("look") or "").strip()
    if x.get("image"):
        look = look or AS_GIVEN
    elif look == AS_GIVEN:
        look = ""
    return _text(look, "look", what)


def shot_seconds(line, language):
    """How long a shot has to be filmed for its line: people start after up to a second, rest
    at the marks inside the line, and must not be cut off at the end. Longer than needed costs a
    little; the video is cut after the last word anyway."""
    return 0.9 + speech_seconds(line, language) + 0.22 * _rests(line) + 0.3


def presents(s):
    """Whether the shot is a person speaking to the viewer, made from their free voice."""
    return s["see"] == "film" and bool(s.get("presenter"))


def speech_name(voice, line):
    """The recording of a line in a free voice."""
    return f"{voice}-{hashlib.sha256(line.encode()).hexdigest()[:16]}.wav"


def paid_seconds(seconds):
    """What a presenter's recording is charged for: never less than it may come to."""
    return max(2, math.ceil(round(seconds, 2)))


def filmed_voice(s):
    """Whether the video model itself says the shot's line: a person in a filmed shot."""
    return s["see"] == "film" and bool(s["line"]) and s["speaker"] != NARRATOR


def studio(voice):
    """Whether it is one of the voices that are paid for."""
    return str(voice or "").startswith(("sf_", "sm_"))


def free_voice(voice, language):
    """The free voice heard until a studio voice has said the line."""
    return VOICES[language][voice[1]][0] if studio(voice) else voice


def voice_of(d, s):
    """The voice that says a shot's line; "" when nobody does, or the video model."""
    if not s["line"] or filmed_voice(s) and not presents(s):
        return ""
    return d["narrator"] if s["speaker"] == NARRATOR else next(c["voice"] for c in d["characters"] if c["id"] == s["speaker"])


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
    characters = [{"id": i, "name": _text(x.get("name"), "name", f"Character “{x.get('name') or i}”"), "about": _text(x.get("about"), "about", f"Character “{x.get('name') or i}”", False), "look": _look(x, f"Character “{x.get('name') or i}”"), "voice": voice(x.get("voice"), str(x.get("look"))), "image": _image(x, f"Character “{x.get('name') or i}”")} for i, x in ids(raw.get("characters") or [], "character", MAX_CHARACTERS)]
    places = [{"id": i, "look": _text(x.get("look"), "look", f"Place {i}")} for i, x in ids(raw.get("places") or [], "place", MAX_PLACES)]
    props = [{"id": i, "name": _text(x.get("name"), "name", f"Prop “{x.get('name') or i}”"), "about": _text(x.get("about"), "about", f"Prop “{x.get('name') or i}”", False), "look": _look(x, f"Prop “{x.get('name') or i}”"), "image": _image(x, f"Prop “{x.get('name') or i}”"), "phone": bool(x.get("image") and x.get("phone"))} for i, x in ids(raw.get("props"), "prop", MAX_PROPS)] if raw.get("props") else []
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
        presenter = bool(s.get("presenter")) and see in ("film", "draw")
        if see == PRESENT:
            see, presenter = "film", bool(str(s.get("line") or "").strip()) and ref(s.get("speaker")) in who
        if see not in SEEN:
            raise Problem(f"{what}: there is no kind of picture {see}.")
        speaker = ref(s.get("speaker"))
        acted = see == "film" and speaker != NARRATOR and not presenter
        line = _text(s.get("line"), "line" if acted else "said", what, False)
        if not line:
            speaker = ""
        cast = [c for c in dict.fromkeys(ref(c) for c in s.get("characters") or []) if c]
        if line and speaker and acted and speaker not in cast:
            cast.append(speaker)
        if see == "draw" and not (line and speaker in who):
            presenter = False
        if presenter and speaker in who:
            cast = [speaker]
        if presenter and see == "film" and not (line and speaker in who):
            raise Problem(f"{what} is a presenter's: choose who speaks and write what they say.")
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
            seconds = int(s.get("seconds") or (round(da.length(da.ANIMATIONS[s["animation"]])) if s.get("animation") in da.ANIMATIONS else 5))
        except (TypeError, ValueError):
            seconds = 5
        # The line has to fit, with a breath.
        need = math.ceil(round(shot_seconds(line, language), 3)) if line and see == "film" else 0
        # Words from off the picture never make a shot that is there already longer: it would be
        # filmed again for them. The video stretches it a little.
        if (sid, see, line, seconds) in same or not acted and sid in known:
            need = 0
        if need > MAX_SECONDS and not presenter:
            raise Problem(f"The line of {what[0].lower() + what[1:]} is too long for one shot. Split it into two shots.")
        if presenter and see == "film" and voice_seconds(line, language) > MAX_PRESENTED:
            raise Problem(f"The line of {what[0].lower() + what[1:]} is too long for one shot. Split it into two shots.")
        length = paid_seconds(voice_seconds(line, language)) if presenter and see == "film" else max(MODELS[model]["min_seconds"], need, min(MAX_SECONDS, seconds)) if see == "film" else max(1, min(MAX_STILL, seconds))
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
        a = da.ANIMATIONS.get(str(s.get("animation") or ""))
        if see == "animate" and not a:
            raise Problem(f"{what}: choose an animation.")
        if a:
            moving = {"animation": a["id"], "texts": da.texts_of(s.get("texts"), a), "pics": [], "caps": bool(s.get("caps")) and a["caps"]}
            if any(len(x) > da.MAX_TEXT for x in moving["texts"]):
                raise Problem(f"A text of {what[0].lower() + what[1:]} is longer than {da.MAX_TEXT} characters.")
            given = s.get("pics") if isinstance(s.get("pics"), list) else []
            for k in range(len(a["pictures"])):
                f = str(given[k] if k < len(given) and given[k] else "")
                if f and not SCREEN_FILE.fullmatch(f):
                    raise Problem(f"{what}: {f} is not a picture of this project.")
                moving["pics"].append(f)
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
            # Filmed as one person speaking to the viewer; a drawn shot remembers it.
            "presenter": presenter,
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
            # The animation and what is in it; a shot that is another kind now remembers it.
            **(moving if a else {}),
        })
    song = raw.get("music") if isinstance(raw.get("music"), dict) else {}
    if song.get("file") and not SONG.fullmatch(str(song["file"])):
        raise Problem("The music is not a sound file of this project.")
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
        # People sound the same in every filmed shot, as in the sample.
        "same_voice": bool(raw.get("same_voice")),
        # Which avatar model moves the presenter.
        "avatar": raw.get("avatar") if raw.get("avatar") in AVATARS else "pro",
        "characters": characters,
        "props": props,
        "places": places,
        "shots": out,
        # The user's own song, and its beats when they were found: the cuts fall on them.
        **({"music": {"file": song["file"], "bpm": round(_number(song.get("bpm")), 3), "offset_ms": round(_number(song.get("offset_ms"))), "seconds": round(_number(song.get("seconds")), 3)}} if song.get("file") else {}),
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
        if isinstance(s.get("pics"), list):
            s["pics"] = [known[p]["file"] if p in known and known[p]["kind"] != "video" else p if str(p).startswith("assets/") else "" for p in s["pics"]]
            if "id" in s and not any(s["pics"]):
                # None the AI knows: those the shot has stay.
                s.pop("pics")
        shots.append(s)
    raw = {**raw, "shots": shots} if shots else raw
    for kind in ("characters", "props"):
        if not isinstance(raw, dict) or not isinstance(raw.get(kind), list):
            continue
        rows = []
        for x in raw[kind]:
            x, f = dict(x), known.get(str(x.get("image") or ""))
            if f and f["kind"] != "video":
                x["image"] = f["file"]
            elif not str(x.get("image") or "").startswith("assets/"):
                # None named: one it has already stays.
                x.pop("image", None)
                x.pop("phone", None)
            rows.append(x)
        raw = {**raw, kind: rows}
    return raw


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
        if "see" in new and "presenter" not in new:
            # Drawn for now, it is still the presenter's.
            new["presenter"] = new["see"] == PRESENT or new["see"] == "draw" and k is not None and bool(shots[k].get("presenter"))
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
        k = next((n for n, s in enumerate(shots) if s["id"] == names.get(m.get("id"), m.get("id"))), None)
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


def jobs(d, recorded=lambda name: None):
    """Every job in the order it can be made: id, kind, file, price, endpoint, body and the jobs
    whose pictures it is made from. `recorded`: how long a presenter's recording is, once it is there."""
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
        return writing(s["picture"], *(props[p]["look"] for p in s.get("props") or [] if not props[p].get("image")), place_look.get(s["place"], ""))

    look_of = STYLE.replace("vertical 9:16", "horizontal 16:9") if wide else STYLE

    def style(words, given=()):
        # `given`: props whose writing is on the user's own picture of them.
        if given:
            kept = f"The writing on the {' and the '.join(given)} is exactly as in its reference image. "
            return look_of + kept + (style(words)[len(look_of):] if words else "No other readable text, no captions, no watermark.")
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
        if c.get("image"):
            out.append(given_picture("character", c))
            continue
        out.append({
            "id": f"character-{c['id']}", "kind": "character", "of": c["id"], "usd": PICTURE_USD, "ext": "png", "from": [], "endpoint": PICTURE,
            "body": {**still, "aspect_ratio": "9:16", "prompt": f"Character reference of {INVENTED}: {stop(c['look'])} Waist-up, facing the camera, neutral expression, plain warm grey background. {STYLE}{NO_WRITING}"},
        })
    for p in props.values():
        if p.get("image"):
            out.append(given_picture("prop", p))
            continue
        out.append({
            "id": f"prop-{p['id']}", "kind": "prop", "of": p["id"], "usd": PICTURE_USD, "ext": "png", "from": [], "endpoint": PICTURE,
            "body": {**still, "aspect_ratio": "1:1", "prompt": f"Reference picture of one prop: {stop(p['look'])} The whole prop alone, seen from the front, centred, plain light grey studio background, nobody in the picture, no hands. {style(writing(p['look'])).replace('vertical 9:16, ', '')}"},
        })
    first_at = {}
    photos = any(c.get("image") for c in d["characters"])
    for s in stills:
        refs = [f"character-{c}" for c in s["characters"]]
        said = [f"{c} is the {'main ' if look[c].get('image') else ''}person in reference image {k} (identical face, hair and clothes{', worn the same way' if look[c].get('image') else ''})" for k, c in enumerate(s["characters"], 1)]
        for p in s.get("props") or []:
            refs.append(f"prop-{p}")
            if props[p].get("phone"):
                said.append(f"reference image {len(refs)} is what the screen of a phone shows ({p}): where it is in the picture it is a modern phone with exactly this on its screen, the screen facing the viewer, same layout, colours, words and codes. The phone is large in the picture and held so that the viewer reads it, unless the picture says otherwise")
                continue
            said.append(f"reference image {len(refs)} shows a prop ({props[p]['look'].replace(chr(34), chr(39))[:160]}): where it is in the picture it looks exactly like this, same design, colours and writing, at its natural size in the scene")
        if s["place"] in first_at:
            refs.append(first_at[s["place"]])
            said.append(f"reference image {len(refs)} shows the same place: keep its room, furniture and objects{', not its people' if photos else ''}")
        prompt = f"{'; '.join(said)}. " if said else ""
        if photos:
            # A photo brings the people behind the person along, and the first picture of a place
            # hands them on to the others.
            who = s["characters"]
            only = f"The only {'people' if len(who) > 1 else 'person'} in the new picture {'are' if len(who) > 1 else 'is'} {' and '.join(who)}" if who else "Nobody is in the new picture"
            prompt += f"{only}, unless the sentence after \"New picture\" names others; what is said of the place tells only where things stand. Everybody else in the reference images, and what is behind a person there, stays out. "
        given = [p for p in s.get("props") or [] if props[p].get("image")]
        prompt += f"New picture: {stop(s['picture'])} " + (f"{TO_CAMERA} " if s.get("presenter") else "") + (f"The place: {stop(place_look[s['place']])} " if s["place"] else "") + style(words_of(s), given)
        out.append({
            "id": f"picture-{s['id']}", "kind": "picture", "of": s["id"], "usd": PICTURE_USD, "ext": "png", "from": refs,
            "endpoint": PICTURE_EDIT if refs else PICTURE, "body": {**still, "prompt": prompt},
        })
        if s["place"]:
            first_at.setdefault(s["place"], f"picture-{s['id']}")
    m = MODELS[d["model"]]
    same = bool(d.get("same_voice")) and "voice_usd_per_s" in m
    speaking = {s["speaker"] for s in d["shots"] if filmed_voice(s) and not presents(s)}
    for c in d["characters"]:
        if same and c["id"] in speaking:
            out.append({"id": f"voice-{c['id']}", "kind": "voice", "of": c["id"], "usd": VOICE_USD, "ext": "", "from": [], "endpoint": MAKE_VOICE, "body": {"voice": free_voice(c["voice"], d["language"])}})
    # What the studio voices say: the lines of one of them, one after the other, together.
    groups = []
    for s in d["shots"]:
        v = voice_of(d, s)
        if not v:
            continue
        if studio(v) and groups and groups[-1][0] == v and sum(len(x["line"]) for x in groups[-1][1]) + len(s["line"]) <= MAX_SAID:
            groups[-1][1].append(s)
        else:
            groups.append((v, [s]))
    said_in = {}
    for v, group in groups:
        if not studio(v):
            continue
        text = "\n\n".join(s["line"] for s in group)
        i = f"say-{group[0]['id']}"
        said_in.update({s["id"]: i for s in group})
        out.append({
            "id": i, "kind": "say", "of": group[0]["id"], "usd": round(max(1, len(text)) * SAY_USD_PER_CHARACTER, 6), "ext": "mp3", "from": [], "endpoint": SAY, "lines": [s["line"] for s in group], "shots": [s["id"] for s in group], "voice": v,
            "body": {"text": text, "voice": v[3:], "language": d["language"], "voice_instruction": SAY_LIKE[d["language"]], "speed": 1, "output_format": "mp3", "sample_rate": 48000},
        })
    for s in d["shots"]:
        if s["see"] != "film":
            continue
        if presents(s):
            a, name = AVATARS[d.get("avatar") or "pro"], speech_name(look[s["speaker"]]["voice"], s["line"])
            seconds = paid_seconds(recorded(name) or voice_seconds(s["line"], d["language"]) * 1.1 + 0.5)
            out.append({
                "id": s["id"], "kind": "shot", "of": s["id"], "usd": round(a["usd_per_s"] * seconds, 4), "ext": "mp4", "from": [f"picture-{s['id']}", *([said_in[s["id"]]] if s["id"] in said_in else [])], "endpoint": a["endpoint"], "speech": name, "image": "image_url",
                "body": {"speech": name, "prompt": f"{stop(s['action'] or 'Small natural gestures with the hands')} The person speaks to the viewer like a good presenter: warm, lively, eyes on the camera, natural head movement. The camera is still."},
            })
            continue
        prompt = stop(s["action"] or MOVES)
        given = [f"character-{s['speaker']}", f"voice-{s['speaker']}"] if same and filmed_voice(s) else []
        if filmed_voice(s):
            c = look[s["speaker"]]
            line, spoken = s["line"].replace('"', "'"), SPOKEN[d["language"]]
            who = f'{c["id"]} ({c["look"][:120]})'
            prompt += f' {"@Element1, " if given else ""}{who} says in {spoken}: "{line}" Only this person speaks, natural acting, accurate lip sync.'
        else:
            prompt += " Nobody speaks."
        prompt += f" Sound: {s['sound'] or 'quiet room sound'}, no music. No subtitles, no on-screen text."
        if words_of(s) or any(props[p].get("image") for p in s.get("props") or []):
            prompt += " The signs and screens in the scene, with their writing and codes, stay exactly as in the first frame."
        out.append({
            "id": s["id"], "kind": "shot", "of": s["id"], "usd": round(m["voice_usd_per_s" if given else "usd_per_s"] * s["seconds"], 4), "ext": "mp4", "from": [f"picture-{s['id']}", *given],
            "endpoint": m["endpoint"], "body": {**m["input"], "prompt": prompt, "duration": str(s["seconds"])}, "image": m["image"],
        })
    return out


def given_picture(kind, x):
    """A person or a prop as in the user's own picture: there already, and free."""
    body = {"image": x["image"], **({"phone": True} if x.get("phone") else {})}
    return {"id": f"{kind}-{x['id']}", "kind": kind, "of": x["id"], "usd": 0.0, "ext": Path(x["image"]).suffix[1:].lower(), "from": [], "endpoint": "own", "body": body}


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

    def path(self, record):
        """The file of something made, or the user's own picture in its place."""
        return self.project / record["own"] if record.get("own") else self.files / record["file"]

    def spoken(self, name):
        """How long a presenter's recording is; None before it is there."""
        try:
            with wave.open(str(self.dir / "speech" / name), "rb") as w:
                return w.getnframes() / w.getframerate()
        except (OSError, EOFError, wave.Error, ZeroDivisionError):
            return None

    def recording(self, d, s):
        """The recording of a shot's line, as a file the video can use (its path in the project);
        None when the video speaks the line itself, or it is not there yet."""
        v = voice_of(d, s)
        if not v or presents(s) or not (studio(v) or s["see"] == "animate"):
            return None
        for name in (speech_name(v, s["line"]), speech_name(free_voice(v, d["language"]), s["line"])):
            made, file = self.dir / "speech" / name, self.files / f"say-{name}"
            if made.is_file() and (s["see"] == "animate" or name.startswith(v)):
                if not file.is_file() or file.stat().st_size != made.stat().st_size or file.stat().st_mtime < made.stat().st_mtime:
                    self.files.mkdir(parents=True, exist_ok=True)
                    shutil.copyfile(made, file)
                return f"assets/drama/{file.name}"
        return None

    def said_seconds(self, d, s):
        """How long the recording of an animated shot is; None while there is none."""
        v = voice_of(d, s) if s["see"] == "animate" else ""
        return v and next((x for x in (self.spoken(speech_name(n, s["line"])) for n in (v, free_voice(v, d["language"]))) if x), None) or None

    def to_speak(self, d):
        """The lines of animated shots that a free voice still has to say, on this computer, before
        the video is put together."""
        out = {}
        for s in d["shots"]:
            v = voice_of(d, s) if s["see"] == "animate" else ""
            if v and not any(self.spoken(speech_name(x, s["line"])) for x in {v, free_voice(v, d["language"])}):
                v = free_voice(v, d["language"])
                out[speech_name(v, s["line"])] = {"name": speech_name(v, s["line"]), "voice": v, "line": s["line"]}
        return list(out.values())

    def status(self, d):
        """Each job with its state: `none`, `done`, `sent` (being made there), `unclear`,
        `failed`, `refused`, `old` (made, but the script changed since)."""
        made, out, records = {}, [], {}
        for job in jobs(d, self.spoken):
            j = self.state["jobs"].get(job["id"])
            key = digest(job, made)
            s = "none"
            if job["endpoint"] == "own":
                # What was drawn before stays in the state: it is there again without the picture.
                j = {"status": "done", "key": key, "usd": 0.0, "own": job["body"]["image"]}
                if not self.path(j).is_file():
                    j.update(status="failed", why="Your picture of it is not in the project any more. Choose it again.")
                else:
                    # Another picture can take the same name.
                    j["key"] = key = hashlib.sha256(key.encode() + self.path(j).read_bytes()).hexdigest()[:20]
                s = j["status"]
            elif j:
                s = j["status"]
                if s == "done" and job["kind"] != "voice" and not (self.files / j["file"]).is_file():
                    s = "none"
                elif s in ("done", "failed", "refused") and j["key"] != key:
                    s = "old" if s == "done" else "none"
            # What is made from this one follows its content, so an `old` one makes them old too.
            made[job["id"]] = f"{key}:{j.get('take', 1) if j else 0}"
            records[job["id"]] = j
            out.append({**job, "key": key, "state": s, "record": j, "refs": {f: records.get(f) for f in job["from"]}})
        return out


NARRATORS = ("旁白", "画外音", "字幕", "ナレーション", "ナレーター", "テロップ", "narrator", "v.o.", "caption", "on-screen text")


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


QUOTED = re.compile(r"“([^”]+)”|「([^」]+)」|\"([^\"\n]+)\"")


def left_out(text, d):
    """The clauses spoken in the user's own script that no shot says or shows, as written there.
    Read are the lines "NAME: words" of the script's characters and narrator; a script with none
    is read for its quotations. None when no spoken words were found to check."""
    names = [_bare(c["name"]) for c in d["characters"]] + [_bare(n) for n in NARRATORS]
    said = []
    for row in _spoken_part(text):
        # Under "NAME:" in a row of its own, what they say stands in quotation marks.
        if re.match(r"\s*[\"“「]", row):
            said += [a or b or c for a, b, c in QUOTED.findall(row)]
            continue
        m = re.match(r"[\s*#>\-\d.、]*([^：:]{1,80})[：:]\s*(.+)", row)
        if not m:
            continue
        who = _bare(re.sub(r"[（(\[【].*?[)）\]】]", "", m.group(1)))
        if who and any(who in n or n in who for n in names if n):
            said.append(re.sub(r"[（(【\[].*?[)）】\]]", "", m.group(2)))
    if not said:
        said = [a or b or c for a, b, c in QUOTED.findall(text)]
    if not said:
        return None
    there = "\n".join(_bare("".join(x)) for x in ([s["line"] for s in d["shots"]], [s["caption"] for s in d["shots"]], [s.get("big", "") + "".join(s.get("points") or []) + "".join(s.get("texts") or []) for s in d["shots"]]))
    out = []
    for words in said:
        for clause in re.split(r"[，。！？；,.!?;…—]+", words):
            if _bare(clause) and _bare(clause) not in there and clause.strip(' "“”') not in out:
                out.append(clause.strip(' "“”'))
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


def about_seconds(s, language, said=None):
    """About how long a shot lasts in the video. `said`: how long its recording is."""
    if s["see"] == "animate" and s["line"]:
        a = da.ANIMATIONS[s["animation"]]
        lead, tail = around(a)
        return round(lead + (said or voice_seconds(s["line"], language)) + tail, 1)
    if s["line"] and presents(s):
        return round(voice_seconds(s["line"], language), 1)
    if s["line"]:
        return round(min(max(MIN_CUT, speech_seconds(s["line"], language) + 0.4) + 0.4, s["seconds"]) if filmed_voice(s) else voice_seconds(s["line"], language), 1)
    return s["show"] or s["seconds"]


def around(a):
    """How long an animation moves before the first word and after the last."""
    return (a["beats"][0][0][0] - a["from"], a["to"] - a["beats"][-1][-1][1]) if a["beats"] else (0.8, 2.0)


def uses(s, file):
    return s["see"] == "own" and s["own"] == file or s["see"] == "animate" and file in (s.get("pics") or []) or any(x["file"] == file for x in s.get("screens") or [])


# ---- Advice -------------------------------------------------------------------------------------

# What the page shows at once: more is noise.
MOST_TIPS = 4
KINDS = {"film": "filmed", "draw": "drawn pictures", "text": "text", "animate": "animations"}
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
    spare = [f for f in files if not f.get("page") and not any(uses(s, f["file"]) for s in shots) and not any(x.get("image") == f["file"] for x in [*d["characters"], *d["props"]])]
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
    seconds = sum(s["seconds"] for s in d["shots"] if s["see"] == "film" and not presents(s))
    lengths = {s["id"]: about_seconds(s, d["language"], dr.said_seconds(d, s)) for s in d["shots"]}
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
            # The voices it needs, made with it when they are not there yet.
            "voices": [f for f in i["from"] if f.startswith("voice-")],
            # The words a presenter's shot is made from: spoken on this computer before it is sent.
            "speech": {"name": i["speech"], "voice": i["speech"].rsplit("-", 1)[0], "line": next(s["line"] for s in d["shots"] if s["id"] == i["of"]), "there": studio(i["speech"]) or dr.spoken(i["speech"]) is not None} if i.get("speech") else None,
            # The shots whose lines a recording has.
            **({"shots": i["shots"], "voice": i["voice"]} if i["kind"] == "say" else {}),
            # The free voice of which a person's voice is made.
            **({"sample": i["body"]["voice"]} if i["kind"] == "voice" else {}),
            "own": i["endpoint"] == "own",
            "file": (i["record"].get("own") or f"assets/drama/{i['record']['file']}") if i["state"] in ("done", "old") and i["kind"] != "voice" else None,
            "why": (i["record"] or {}).get("why") if i["state"] in ("refused", "failed", "unclear") else None,
            # What the look at it found: {"ok": bool or null (could not be looked at), "why": …}.
            "check": {k: v for k, v in i["record"]["check"].items() if k in ("ok", "why")} if i["state"] in ("done", "old") and i["record"].get("check") else None,
        } for i in items],
        "price": price,
        "avatars": [{"id": k, "label": a["label"], "usdPerSecond": a["usd_per_s"]} for k, a in AVATARS.items()],
        "toSpeak": dr.to_speak(d),
        "sentUsd": round(dr.sent_usd(), 2),
        "canUndo": bool(dr._kept()),
        "files": [{**{k: f.get(k) for k in ("id", "file", "name", "kind", "seconds", "about")}, "used": sum(uses(s, f["file"]) for s in d["shots"]) + sum(x.get("image") == f["file"] for x in [*d["characters"], *d["props"]])} for f in dr.user_files()],
        "advice": advice(dr, d, items, lengths),
        "models": [{"id": k, "label": m["label"], "usdPerSecond": m["usd_per_s"], "voiceUsdPerSecond": m.get("voice_usd_per_s"), "usd": cents_up(m["usd_per_s"] * seconds), "speaks": d["language"] in m["languages"]} for k, m in MODELS.items()],
    }


# ---- Series and versions --------------------------------------------------------------------------


def keep_series(dr, folder):
    """The people, props and places of the storyboard for the next videos of a series, with the
    pictures and voices that are made. What the series has already stays unless it is here too."""
    d, folder = dr.script(), Path(folder)
    file = folder / "series.json"
    s = json.loads(file.read_text(encoding="utf-8")) if file.is_file() else {"jobs": {}}
    for kind in ("characters", "props", "places"):
        here = {x["id"] for x in d[kind]}
        s[kind] = [x for x in s.get(kind) or [] if x["id"] not in here] + d[kind]
    s.update({k: d[k] for k in ("language", "format", "model", "narrator", "mood")}, same_voice=bool(d.get("same_voice")), avatar=d.get("avatar"))
    (folder / "files").mkdir(parents=True, exist_ok=True)
    for i in dr.status(d):
        if i["kind"] not in ("character", "prop", "voice"):
            continue
        s["jobs"].pop(i["id"], None)
        if i["state"] != "done":
            continue
        j = dict(i["record"])
        if j.get("file") or j.get("own"):
            # A name of its own: another project's first take has the same.
            name = f"{i['id']}-{i['key']}.{i['ext']}"
            shutil.copyfile(dr.path(j), folder / "files" / name)
            j["file"] = name
        s["jobs"][i["id"]] = j
    known = {f"{k}-{x['id']}" for k, kind in (("character", "characters"), ("prop", "props"), ("voice", "characters")) for x in s[kind]}
    s["jobs"] = {i: j for i, j in s["jobs"].items() if i in known}
    tmp = folder / "series.json.new"
    tmp.write_text(json.dumps(s, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
    os.replace(tmp, file)
    used = {j["file"] for j in s["jobs"].values() if j.get("file")}
    for f in (folder / "files").iterdir():
        if f.name not in used:
            f.unlink()
    return s


def of_series(dr, raw, folder, language):
    """A new storyboard whose people, props and places from the series look and sound as there;
    their pictures and voices come with them and are not paid for again."""
    folder = Path(folder)
    s = json.loads((folder / "series.json").read_text(encoding="utf-8"))
    raw = dict(raw)
    here = set()
    for kind, job in (("characters", "character"), ("props", "prop"), ("places", "")):
        known = {x["id"]: x for x in s.get(kind) or []}
        rows = []
        for x in raw.get(kind) or []:
            x = {**x, **known.get(str(x.get("id")), {})}
            here.add(f"{job}-{x.get('id')}")
            here.add(f"voice-{x.get('id')}" if job == "character" else "")
            rows.append(x)
        # Someone the AI uses without listing them again.
        named = {str(x.get("id")) for x in rows}
        used = {str(i) for shot in raw.get("shots") or [] if isinstance(shot, dict) for i in ([shot.get("speaker")] + list(shot.get("characters") or []) if job == "character" else list(shot.get("props") or []) if job else [shot.get("place")])}
        for i in sorted((used - named) & set(known)):
            here.update((f"{job}-{i}", f"voice-{i}" if job == "character" else ""))
            rows.append(known[i])
        raw[kind] = rows
    raw["narrator"] = s["narrator"] if s["language"] == language else raw.get("narrator")
    if s["language"] != language:
        raw["characters"] = [{**c, "voice": {"f": "female", "m": "male"}.get(str(c.get("voice"))[1:2], c.get("voice"))} for c in raw["characters"]]
    raw["same_voice"], raw["avatar"] = s.get("same_voice"), s.get("avatar")
    raw["characters"], raw["props"] = ([dict(x) for x in raw[k]] for k in ("characters", "props"))
    dr.files.mkdir(parents=True, exist_ok=True)
    for i, j in s.get("jobs", {}).items():
        if i not in here:
            continue
        if j.get("file"):
            if not (folder / "files" / j["file"]).is_file():
                continue
            if j.get("own"):
                # The user's own picture of them goes along.
                name = f"assets/drama/own-{j['file']}"
                shutil.copyfile(folder / "files" / j["file"], dr.project / name)
                for x in raw["characters" if i.startswith("character-") else "props"]:
                    if f"{i.split('-', 1)[0]}-{x.get('id')}" == i:
                        x["image"] = name
                continue
            shutil.copyfile(folder / "files" / j["file"], dr.files / f"{i}-{j.get('take', 1)}.png")
            j = {**j, "file": f"{i}-{j.get('take', 1)}.png"}
        # Paid for already, in the video it was made for.
        dr.state["jobs"][i] = {**j, "usd": 0.0}
    dr.save_state()
    return raw


# The words of a storyboard: what a version says or shows differently.
WORDS = {"title", "line", "big", "caption", "about", "name", "look", "picture", "action"}


def said_otherwise(d, pairs):
    """The storyboard with words replaced, all at once, so that two can change places. A number or a
    Latin word is only replaced where it stands by itself: 5 is not a part of 15."""
    pairs = {a.strip(): b.strip() for a, b in pairs if a.strip()}
    if not pairs:
        return d

    def part(a):
        return (r"(?<![0-9A-Za-z.,])" if re.match(r"[0-9A-Za-z]", a) else "") + re.escape(a) + (r"(?![0-9A-Za-z]|[.,][0-9])" if re.search(r"[0-9A-Za-z]$", a) else "")

    pattern = re.compile("|".join(part(a) for a in sorted(pairs, key=len, reverse=True)))

    def walk(v, key=""):
        if isinstance(v, dict):
            return {k: walk(x, k) for k, x in v.items()}
        if isinstance(v, list):
            return [walk(x, "line" if key in ("points", "texts") else "") if isinstance(x, str) else walk(x) for x in v]
        return pattern.sub(lambda m: pairs[m.group(0)], v) if isinstance(v, str) and key in WORDS else v

    out = walk(d)
    # A picture over a shot comes on with words of the line.
    for s in out["shots"]:
        s["screens"] = [{**x, "at": pattern.sub(lambda m: pairs[m.group(0)], x["at"])} for x in s.get("screens") or []]
    return out


def version(dr, want):
    """Makes the project, a fresh copy, another version. What it was made with was paid for in the
    first one."""
    d = copy.deepcopy(dr.script())
    jobs_ = {i: {**j, "usd": 0.0} for i, j in dr.state["jobs"].items() if j["status"] in ("done", "sent")}
    dr.state = {"jobs": jobs_, "earlier_usd": 0.0}
    dr.save_state()
    shutil.rmtree(dr.dir / "earlier", ignore_errors=True)
    for name in ("advice.json", "stop"):
        (dr.dir / name).unlink(missing_ok=True)
    if want.get("replace"):
        d = said_otherwise(d, want["replace"])
    if want.get("title"):
        d["title"] = str(want["title"])[: LIMITS["title"]]
    if want.get("format"):
        d["format"] = want["format"]
    language = want.get("language")
    if not language or language == d["language"]:
        dr.write("drama.json", tidy(d, d["language"], d["model"], d))
        return
    # Its words are translated next: only then can it be checked.
    if language not in SPOKEN:
        raise Problem("The dialogue can be Chinese, Japanese or English.")
    d["language"] = language
    if language not in MODELS[d["model"]]["languages"]:
        d["model"] = "seedance"
    taken = []
    for x, k in [(d, "narrator")] + [(c, "voice") for c in d["characters"]]:
        had = str(x.get(k))
        better = STUDIO[language][had[1]] if studio(had) else []
        x[k] = next((v for v in better if v not in taken), None) or _voice({"f": "female", "m": "male"}.get(had[1:2], ""), taken, language, str(x.get("look") or ""))
        taken.append(x[k])
    dr.write("drama.json", d)


def rows(dr, names, table, find=None):
    """What a video for each row of a table would be. The storyboard speaks of one of the rows
    (`base`, the one whose words are found in it most); its words are what the others replace.
    `find`: the words of each column, when the user has said them."""
    d = dr.script()
    plain = json.dumps(d, ensure_ascii=False)

    def uses(word):
        if not word.strip():
            return []
        other = said_otherwise(d, [(word, "\u0000")])
        out = [s["id"] for a, s in zip(other["shots"], d["shots"]) if a != s]
        return out or (["title"] if other != d else [])

    base = max(range(len(table)), key=lambda n: sum(len(c.strip()) for c in table[n] if len(c.strip()) > 1 and c.strip() in plain), default=0)
    if find is None:
        find = [c.strip() if len(c.strip()) > 1 and uses(c) else "" for c in table[base]]
    columns = [{"name": n, "find": f, "uses": uses(f)} for n, f in zip(names, find)]
    # A row is called by the first column that tells them all apart, else by what it replaces.
    cells = [[c.strip() for c in row] for row in table]
    own = next((c for c in range(len(names)) if all(r[c] for r in cells) and len({r[c] for r in cells}) == len(cells)), None)
    used = [n for n, f in enumerate(find) if f.strip()]

    def called(r):
        return r[own] if own is not None else " ".join(r[n] for n in used if r[n]) or next((c for c in r if c), "")

    out = []
    for r, row in zip(cells, table):
        pairs = [(f, v) for f, v in zip(find, row) if f.strip()]
        one = {"title": called(r), "usd": 0.0, "why": None, "same": all(f.strip() == v.strip() for f, v in pairs)}
        missing = [n for n, f, v in zip(names, find, row) if f.strip() and not v.strip()]
        try:
            if missing:
                raise Problem(f"Nothing in the column {missing[0]}.")
            x = said_otherwise(d, pairs)
            x["title"] = x["title"][: LIMITS["title"]]
            x = tidy(x, d["language"], d["model"], d)
            one["usd"] = cents_up(sum(i["usd"] for i in dr.status(x) if i["state"] in PENDING))
        except Problem as e:
            one["why"] = str(e)
        out.append(one)
    return {"ok": True, "base": base, "columns": columns, "rows": out}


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


def inline(file, kind):
    """A file of this computer inside a request."""
    return f"data:{kind};base64," + base64.b64encode(file.read_bytes()).decode("ascii")


def one_channel(file):
    """A recording inside a request, half the size when both its channels say the same."""
    with wave.open(str(file), "rb") as w:
        if (w.getnchannels(), w.getsampwidth()) != (2, 2):
            return inline(file, "audio/wav")
        rate, samples = w.getframerate(), array.array("h", w.readframes(w.getnframes()))
    out = io.BytesIO()
    with wave.open(out, "wb") as w:
        w.setparams((1, 2, rate, 0, "NONE", ""))
        w.writeframes(samples[0::2].tobytes())
    return "data:audio/wav;base64," + base64.b64encode(out.getvalue()).decode("ascii")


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


# A photo of the user's beyond this is sent smaller.
BIG_PICTURE = 3 << 20


class Run:
    def __init__(self, dr, fal, limit, emit, judge=None, ffmpeg="ffmpeg"):
        self.ffmpeg = ffmpeg
        self.dr, self.fal, self.limit, self.emit, self.judge = dr, fal, limit, emit, judge
        self.redone = {}
        self.used = 0.0
        self.halt = None

    def stopped(self):
        return (self.dr.dir / "stop").exists()

    def address(self, j):
        """Where fal.ai reads a finished picture: at its own address there, or, when that is about
        to be deleted or it is the user's own, from this computer."""
        if j.get("own"):
            file = self.dr.path(j)
            if file.stat().st_size > BIG_PICTURE:
                small = self.dr.dir / "sent" / f"{hashlib.sha256(j['own'].encode()).hexdigest()[:16]}-{threading.get_ident()}.jpg"
                small.parent.mkdir(parents=True, exist_ok=True)
                try:
                    subprocess.run([self.ffmpeg, "-v", "error", "-nostdin", "-y", "-i", str(file), "-vf", "scale='min(2048,iw)':'min(2048,ih)':force_original_aspect_ratio=decrease", "-frames:v", "1", "-q:v", "3", str(small)], check=True, capture_output=True, timeout=60)
                    return inline(small, "image/jpeg")
                except (OSError, subprocess.SubprocessError):
                    pass
                finally:
                    small.unlink(missing_ok=True)
            return inline(file, {".png": "image/png", ".webp": "image/webp"}.get(file.suffix.lower(), "image/jpeg"))
        if time.time() - j.get("at", time.time()) < KEEP_SECS - 24 * 3600:
            return j["url"]
        return inline(self.dr.files / j["file"], "image/png")

    def one(self, item):
        """Makes one item (or picks up its earlier request). Errors are kept in its record."""
        dr, i = self.dr, item["id"]
        j = item["record"]
        if not (j and item["state"] == "sent"):
            body = dict(item["body"])
            if item["kind"] == "shot":
                refs = [item["refs"][f] for f in item["from"]]
                body[item["image"]] = self.address(refs[0])
                if len(refs) == 3 and not item.get("speech"):
                    face = self.address(refs[1])
                    body["elements"] = [{"frontal_image_url": face, "reference_image_urls": [face], "voice_id": refs[2]["voice"]}]
                if item.get("speech"):
                    said = dr.dir / "speech" / body.pop("speech")
                    if not said.is_file():
                        raise Problem("What the presenter says could not be spoken on this computer. Listen to the voice under “People and props”, then try again.")
                    body["audio_url"] = one_channel(said)
            elif item["kind"] == "voice":
                sample = dr.dir / "voices" / f"{body['voice']}.wav"
                if not sample.is_file():
                    raise Problem("The sample of this voice could not be made. Listen to it under “People and props”, then try again.")
                body = {"voice_url": inline(sample, "audio/wav")}
            elif item["from"]:
                body["image_urls"] = [self.address(item["refs"][f]) for f in item["from"]]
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
            if item["kind"] == "say":
                name = f"{i}-{j['take']}.{item['ext']}"
                fetch(r["audio"]["url"], dr.files / name)
                try:
                    da.cut_lines(self.ffmpeg, dr.files / name, item["lines"], [dr.dir / "speech" / speech_name(item["voice"], x) for x in item["lines"]], lambda x: da.said_seconds(x, item["body"]["language"]))
                except ValueError as e:
                    with dr.lock:
                        j.update(status="failed", why=f"{e} Record it again.")
                        dr.save_state()
                    raise Problem(j["why"])
                with dr.lock:
                    j.update(status="done", file=name)
                    dr.save_state()
                self.emit({"event": "item", "id": i, "state": "done", "file": f"assets/drama/{name}"})
                return
            if item["kind"] == "voice":
                with dr.lock:
                    j.update(status="done", voice=str(r["voice_id"]))
                    dr.save_state()
                self.emit({"event": "item", "id": i, "state": "done"})
                return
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
        before = BEFORE[stage]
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
        while True:
            items = dr.status(d)
            state = {i["id"]: i["state"] for i in items}
            if any(i["kind"] in before and i["state"] != "done" for i in items):
                raise Problem("Some scenes are not drawn yet, or some lines not recorded. Do that first." if stage == "shots" and any(i["kind"] == "say" and i["state"] != "done" for i in items) else "Some scenes are not drawn yet. Draw the scenes first." if stage == "shots" else "Some people or props are not drawn yet. Draw them first.")
            ready = [i for i in items if i["kind"] in STAGES[stage] and i["id"] not in tried and i["state"] not in ("done", "unclear") and all(state[f] == "done" for f in i["from"])]
            if again or only:
                # With the voices they need.
                named = set(only or [again])
                named |= {f for i in items if i["id"] in named for f in i["from"] if f.startswith("voice-")}
                ready = [i for i in ready if i["id"] in named]
            if not ready or self.halt or cancelled:
                break

            def work(i):
                try:
                    self.one(i)
                except Stopped:
                    return "stop"
                except (Problem, OSError) as e:
                    problems[i["id"]] = str(e)
                    self.emit({"event": "item", "id": i["id"], "state": "problem", "why": str(e)})
                return None

            tried.update(i["id"] for i in ready)
            with ThreadPoolExecutor(AT_ONCE) as pool:
                cancelled = "stop" in list(pool.map(work, ready))
            if self.judge and stage in ("cast", "pictures") and not cancelled and not self.halt:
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
            still = (item.get("refs") or {}).get(f"picture-{shot['id']}") or {}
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
                ref = (item.get("refs") or {}).get(f) or {}
                if (ref.get("file") or ref.get("own")) and not f.startswith("picture-"):
                    images.append({"label": f"Reference: {f.split('-', 1)[1]}", "file": self.small(self.dr.path(ref), Path(work) / f"{f}.jpg", "scale=320:-2")})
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
    todo = [i for i in dr.status(dr.script()) if i["state"] == "done" and i["kind"] not in ("voice", "say") and i["endpoint"] != "own" and ((i["record"].get("check") or {}).get("ok") is None)]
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


def hear(dr, judge):
    """What is recognised in the recording of each line, beside the line."""
    out = []
    with tempfile.TemporaryDirectory() as work:
        for s in judge.d["shots"]:
            file = dr.recording(judge.d, s) if s["line"] else None
            if file:
                out.append({"id": s["id"], "line": s["line"], "heard": judge.heard(dr.project / file, work)})
    return {"ok": True, "shots": out}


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
    starts, ends = da.said_at([max(1, len(re.sub(r"\W", "", t))) for t in texts], parts)
    # A subtitle stays a moment into the pause after it.
    ends = [min(b, a + 0.3) if b > a else a for a, b in zip(ends, starts[1:])]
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


def animated(s, scene, sound, parts, seconds, language):
    """How long an animated shot is: as long as it moves before, during and after the words. Its
    recording starts when the animation's own did."""
    a = da.ANIMATIONS[s["animation"]]
    lead, tail = around(a)
    if parts:
        # What is quiet at the recording's start is part of the wait.
        scene["audio"] = {"source": sound, "offset_ms": round(max(0.0, lead - parts[0][0]) * 1000)}
        return max(da.length(a) if not a["beats"] else 0, max(lead, parts[0][0]) + parts[-1][1] - parts[0][0] + tail)
    return seconds


def on_beat(d, at, seconds):
    """The length with which the next shot begins on a beat of the user's song."""
    song = d.get("music") or {}
    if not song.get("bpm"):
        return round(seconds, 3)
    beat, first = 60 / song["bpm"], song["offset_ms"] / 1000
    return round(first + math.ceil((at + seconds - first) / beat - 0.08) * beat - at, 3)


def the_song(dr, ffmpeg, song, seconds):
    """The user's song for a video that long. A song that is over before is made longer: going on from
    its start would be a hole in the middle of the video, and off the beat."""
    if not song.get("bpm") or not song.get("seconds") or song["seconds"] >= seconds:
        return song["file"]
    file = dr.project / song["file"]
    try:
        was = file.stat()
    except OSError:
        return song["file"]
    of = json.dumps([song, was.st_size, was.st_mtime_ns, math.ceil(seconds / 4) * 4])
    name = f"song-{hashlib.sha256(of.encode()).hexdigest()[:12]}.m4a"
    if (dr.files / name).is_file() or da.as_long(ffmpeg, file, dr.files / name, song, math.ceil(seconds / 4) * 4):
        return f"assets/drama/{name}"
    return song["file"]


def animation_layer(s, scene, parts, seconds, language):
    a, pairs, layer = da.ANIMATIONS[s["animation"]], [], {}
    if parts:
        wait = scene["audio"]["offset_ms"] / 1000
        pairs = da.cues(a, s["line"], language, [(x + wait, y + wait) for x, y in parts])
        layer["cues"] = [[x, round(y * 1000)] for x, y in pairs]
    elif s["line"]:
        # The voice is not there yet, nor its length: in parts of the shot.
        pairs = da.cues(a, s["line"], language, [(0.0, seconds * 0.96)])
        layer = {"cues": [[x, round(y / seconds, 4)] for x, y in pairs], "cue_parts": True}
    scene["sfx"] = da.sounds(a, pairs, seconds)
    return {"id": "animation", "kind": "animation", "name": a["id"], "x": 0, "y": 0, "width": 1, "height": 1, "texts": s["texts"], **({"pictures": s["pics"]} if any(s["pics"]) else {}), **({"caps": True} if s["caps"] else {}), "lang": language, **{k: v for k, v in layer.items() if v}}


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
        # The line as a recording: spoken by a studio voice, or for an animation.
        sound = dr.recording(d, s)
        # A presenter's shot is as long as the recording.
        whole = (dr.spoken(items[s["id"]]["speech"]) if clip and presents(s) else None) or s["seconds"]
        parts = speech_parts(ffmpeg, dr.files / clip, whole, s["line"], d["language"]) if acted else []
        if parts:
            # A spoken shot is cut soon after its last word; what was filmed beyond stays in the file.
            seconds = round(min(whole, max(MIN_CUT, parts[-1][1] + TAIL)), 2)
        elif sound:
            whole = dr.spoken(Path(sound).name[4:]) or 1.0
            parts = speech_parts(ffmpeg, dr.project / sound, whole, s["line"], d["language"])
            seconds = max(MIN_CUT, parts[-1][1] + TAIL)
        elif s["line"] and not acted:
            # Shorter than it will be: the timeline makes it as long as the voice, once that is there.
            seconds = round(voice_seconds(s["line"], d["language"]) * 0.8, 2)
        else:
            seconds = s["show"] or s["seconds"]
        scene = {"id": s["id"], "duration_ms": round(seconds * 1000), "text": None, "highlights": [], "image": None, "motion": "static", "audio": None}
        layers = []
        if s["see"] == "animate":
            seconds = animated(s, scene, sound, parts, seconds, d["language"])
        if s["see"] == "animate" or sound:
            seconds = on_beat(d, at, seconds)
            scene["duration_ms"] = round(seconds * 1000)
        if s["see"] == "animate":
            layers = [animation_layer(s, scene, parts, seconds, d["language"])]
        elif clip:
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
        if sound:
            scene.setdefault("audio", None)
            scene["audio"] = scene["audio"] or {"source": sound, "offset_ms": 0}
            scene["auto_subtitles"] = False
        elif s["line"] and not acted:
            scene["narration"] = {"voice": free_voice(voices.get(s["speaker"]) or "", d["language"]) or None, "text": s["line"]}
            spoken_free = True
            if s["see"] == "animate":
                scene["auto_subtitles"] = False
        elif clip or own:
            # Its subtitles are the script's words, or it has none.
            scene["auto_subtitles"] = False
        if n and s["see"] == "animate" and s["cut"] != "fade" and da.ANIMATIONS[s["animation"]]["enter"] in da.COMES:
            scene["transition_in"] = {"kind": da.COMES[da.ANIMATIONS[s["animation"]]["enter"]], "duration_ms": da.COMES_MS}
        if n and s["cut"] == "fade":
            scene["transition_in"] = {"kind": "fade", "duration_ms": 500}
        if s["caption"] and s["see"] not in ("text", "animate"):
            layers = layers + [caption_layer(d["shots"], n, seconds)]
        # An animation shows its words itself.
        spoken = [] if s["see"] == "animate" else cues(parts, s["line"], d["language"], at, seconds) if parts else own_cues(heard, s.get("from") or 0, d["language"], at, seconds)
        layers = screen_layers(dr.project, s, seconds, [(c["text"], c["start_ms"] - int(at * 1000)) for c in spoken], size) + layers if s["see"] != "animate" else layers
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
    if d.get("music"):
        out["music"] = {"source": the_song(dr, ffmpeg, d["music"], at), "volume": 0.45, "fade_in_ms": 200, "fade_out_ms": 1500, "duck": {"depth_db": -7}}
    if spoken_free:
        out["settings"] = {"subtitles": {"auto": "on"}}
    else:
        for x in scenes:
            x.pop("auto_subtitles", None)
    return out


# ---- Commands -----------------------------------------------------------------------------------


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("what", choices=["take", "view", "change", "undo", "run", "check", "build", "advise", "tip", "keep", "version", "rows", "hear"])
    p.add_argument("--dir", required=True)
    p.add_argument("--language", default="zh")
    p.add_argument("--model", default="kling")
    p.add_argument("--format", choices=list(FORMATS), help="for a script that names none")
    p.add_argument("--stage", choices=list(STAGES), default="cast")
    p.add_argument("--limit", type=float, default=0.0)
    p.add_argument("--again", help="make this item anew although it is made")
    p.add_argument("--only", help="make only these of the stage (ids, comma separated)")
    p.add_argument("--series", help="the folder of a series")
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
            raw = dr.take(json.loads(sys.stdin.buffer.read().decode("utf-8")))
            if a.series and isinstance(raw, dict):
                raw = of_series(dr, raw, a.series, a.language)
            d = tidy(raw, a.language, a.model, dr._read("drama.json"), a.format)
            dr.save_script(d)
            emit(view(dr))
        elif a.what == "keep":
            emit({"ok": True, "series": keep_series(dr, a.series)})
        elif a.what == "version":
            version(dr, json.loads(sys.stdin.buffer.read().decode("utf-8")))
            emit(view(dr))
        elif a.what == "rows":
            got = json.loads(sys.stdin.buffer.read().decode("utf-8"))
            emit(rows(dr, got["names"], got["rows"], got.get("find")))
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
        elif a.what == "hear":
            emit(hear(dr, judge()))
        elif a.what == "build":
            emit({"ok": True, "timeline": timeline(dr, a.ffmpeg), "toSpeak": dr.to_speak(dr.script())})
        else:
            key = os.environ.get("VIMMER_FAL_KEY", "").strip()
            if not key:
                raise Problem("No fal.ai key is saved.")
            only = [x for x in (a.only or "").split(",") if x]
            emit(Run(dr, Fal(key), a.limit, emit, judge() if a.check else None, a.ffmpeg).go(a.stage, a.again, only))
        return 0
    except (Problem, OSError, ValueError, KeyError) as e:
        why = str(e) if isinstance(e, Problem) else f"{type(e).__name__}: {e}"
        emit({"event": "end", "ok": False, "error": why})
        return 1


if __name__ == "__main__":
    sys.exit(main())
