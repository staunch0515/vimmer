#!/usr/bin/env python3
"""Ask the AI for a storyboard: a short video whose shots are filmed, drawn or text, spoken by the
people in it or a narrator.

Used by the desktop app (the box on its home screen). One run makes one request and prints one JSON object:

    {"ok": true, "reply_json": "{\"title\": ...}", "model": "...", "usage": {...}, ...}
    {"ok": false, "error": {"kind": "...", "message": "..."}, "usage": {...} | null, ...}

The request file (`--request FILE`, written by the Rust side):

    {"material": "…", "follow": false, "language": "zh", "seconds": 30, "format": "portrait", "wish": "optional: what the user wants",
     "model": .., "effort": .., "timeout_secs": ..}

`follow`: the material is the user's own script, to be filmed as written (`seconds` is not used).
Only these texts are sent: no file, no path. The reply is checked by drama_shots.py.
"""

import argparse
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
# Run with `python -I`, so the script directory is not on sys.path by default.
if HERE not in sys.path:
    sys.path.insert(0, HERE)

import generate_storyboard as gs  # noqa: E402

DEFAULT_PROMPT_FILE = os.path.join(HERE, "..", "prompts", "drama.md")
LANGUAGE_NAMES = {"zh": "Simplified Chinese (Mandarin)", "en": "English", "ja": "Japanese"}
MAX_MATERIAL_CHARS = 20000
MAX_WISH_CHARS = 1000
MAX_TOKENS = 16000
# A whole script: up to 60 shots.
MAX_TOKENS_FOLLOW = 48000


def _obj(props):
    return {"type": "object", "additionalProperties": False, "required": list(props), "properties": props}


TEXT = {"type": "string"}
VOICE = {"type": "string", "enum": ["female", "male"]}
SHOT = {
    "see": {"type": "string", "enum": ["film", "draw", "text"], "description": "what is seen: filmed with people acting, a drawn picture that moves slowly, or words on the screen"},
    "about": {"type": "string", "description": "what is seen and what happens, in the dialogue's language, for the user to read"},
    "seconds": {"type": "integer"},
    "show": {"type": "number", "description": "seconds of the shot that the video shows; 0 for all of it"},
    "place": {"type": "string", "description": "a place's id; \"\" for a text shot"},
    "characters": {"type": "array", "items": {"type": "string", "description": "a character's id"}},
    "props": {"type": "array", "items": {"type": "string", "description": "a prop's id"}},
    "picture": TEXT,
    "action": TEXT,
    "big": {"type": "string", "description": "a text shot's big words, lines separated by a line break; else \"\""},
    "points": {"type": "array", "items": {"type": "string"}, "description": "a text shot's short rows, at most 5; else empty"},
    "speaker": {"type": "string", "description": "the speaking character's id, \"narrator\", or \"\" when nobody speaks"},
    "line": {"type": "string", "description": "the spoken words; \"\" when nobody speaks"},
    "sound": TEXT,
    "caption": TEXT,
    "cut": {"type": "string", "enum": ["cut", "fade"]},
}
SCHEMA = _obj(
    {
        "title": TEXT,
        "mood": TEXT,
        "narrator": VOICE,
        "characters": {"type": "array", "items": _obj({"id": {"type": "string", "description": "short, lowercase English"}, "name": TEXT, "voice": VOICE, "about": {"type": "string", "description": "in one short sentence, in the dialogue's language, for the user to read"}, "look": TEXT})},
        "props": {"type": "array", "items": _obj({"id": {"type": "string", "description": "short, lowercase English"}, "name": TEXT, "about": {"type": "string", "description": "in one short sentence, in the dialogue's language, for the user to read"}, "look": TEXT})},
        "places": {"type": "array", "items": _obj({"id": {"type": "string", "description": "short, lowercase English"}, "look": TEXT})},
        "shots": {"type": "array", "items": _obj(SHOT)},
    }
)


def load_request(path):
    with open(path, encoding="utf-8") as f:
        req = json.load(f)
    material = str(req.get("material") or "").strip()
    if not material:
        raise gs.Failure("usage", "the material is empty")
    if len(material) > MAX_MATERIAL_CHARS:
        raise gs.Failure("usage", f"the material is longer than {MAX_MATERIAL_CHARS} characters")
    if len(str(req.get("wish") or "")) > MAX_WISH_CHARS:
        raise gs.Failure("usage", f"the wish is longer than {MAX_WISH_CHARS} characters")
    if req.get("language") not in LANGUAGE_NAMES:
        raise gs.Failure("usage", "language must be zh, ja or en")
    if req.get("effort", "medium") not in gs.EFFORTS:
        raise gs.Failure("usage", "unknown effort")
    return req


def build_user_message(req):
    follow = bool(req.get("follow"))
    out = [f"Language of everything said and shown: {LANGUAGE_NAMES[req['language']]}.", "The picture is wide (16:9)." if req.get("format") == "landscape" else "The picture is upright (9:16)."]
    if follow:
        out.append("The text is the user's own script: break all of it into shots as written. Its lines stay as they are.")
    else:
        seconds = int(req["seconds"])
        out.append(f"Length: about {seconds} seconds in all (about {max(2, round(seconds / 4))} shots).")
    wish = str(req.get("wish") or "").strip()
    if wish:
        out += ["", "What the user wants of the video:", wish]
    tag = "script" if follow else "material"
    out += ["", f"<{tag}>", str(req["material"]).strip(), f"</{tag}>"]
    return "\n".join(out)


def request_params(req, system):
    params = {
        "model": req["model"],
        "max_tokens": MAX_TOKENS_FOLLOW if req.get("follow") else MAX_TOKENS,
        "system": [{"type": "text", "text": system, "cache_control": {"type": "ephemeral"}}],
        "messages": [{"role": "user", "content": build_user_message(req)}],
        "thinking": {"type": "adaptive"},
        "output_config": {"effort": req.get("effort") or "medium", "format": {"type": "json_schema", "schema": SCHEMA}},
    }
    if req["model"] in gs.FALLBACK_MODELS:
        params["betas"] = [gs.FALLBACK_BETA]
        params["fallbacks"] = "default"
    return params


def run(req, prompt_file, client_factory=gs.make_client):
    gs.require_key()
    with open(prompt_file, encoding="utf-8") as f:
        system = f.read().split("\n---\n", 1)[-1].strip() + "\n"
    message = gs.call_api(client_factory(float(req.get("timeout_secs") or 240)), request_params(req, system))
    result = gs.interpret(message, req["model"])
    result["reply_json"] = result.pop("storyboard_json")
    return result


def main(argv=None, client_factory=gs.make_client, out=None):
    out = out or sys.stdout
    p = argparse.ArgumentParser(description="Ask the AI for a storyboard.")
    p.add_argument("--request", required=True)
    p.add_argument("--prompt-file", default=DEFAULT_PROMPT_FILE)
    args = p.parse_args(argv)
    try:
        result, code = run(load_request(args.request), args.prompt_file, client_factory), 0
    except gs.Failure as f:
        result = {"ok": False, "error": {"kind": f.kind, "message": f.message}, "usage": f.usage, "model": f.model, "stop_reason": f.stop_reason}
        code = 1
    except (OSError, ValueError, KeyError) as e:
        result, code = {"ok": False, "error": {"kind": "input", "message": str(e)}, "usage": None}, 1
    out.write(json.dumps(result) + "\n")  # ASCII: a Windows pipe is not UTF-8
    out.flush()
    return code


if __name__ == "__main__":
    sys.exit(main())
