#!/usr/bin/env python3
"""Ask Claude to map the scenes of a reference video to Vimmer's scene library.

Used by `vimmer remake --model-map` after the person has seen the message and agreed. One run
makes one Messages API call and prints one JSON object on stdout:

    {"ok": true, "reply_json": "{\"units\": [...], \"fills\": [...]}", "model": "...",
     "stop_reason": "end_turn", "usage": {...}, "warnings": [...]}
    {"ok": false, "error": {"kind": "...", "message": "..."}, "usage": {...} | null, ...}

The request comes from a JSON file written by the Rust side (`--request FILE`):

    {"message": "<the whole user message, as shown to the person>", "model": .., "effort": ..,
     "timeout_secs": .., "history": [{"assistant": "<earlier reply>", "feedback": "<what was turned down>"}]}

The message is built by Rust (vimmer-storyboard `remake_ai::message`) so that what the person is
shown is exactly what is sent; this script adds only the fixed system prompt
(prompts/remake_map.md, cached) and the reply schema. Only text is sent. The reply is NOT
trusted here: Rust checks every choice and fill (`remake_ai::accept`).
The API key is read from ANTHROPIC_API_KEY only (by the SDK) and is never printed or written.
"""

import argparse
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    sys.path.insert(0, HERE)

import generate_storyboard as gs  # noqa: E402

DEFAULT_MODEL = "claude-sonnet-5-5"
DEFAULT_EFFORT = "low"
DEFAULT_MAX_TOKENS = 16000
DEFAULT_PROMPT_FILE = os.path.join(HERE, "..", "prompts", "remake_map.md")
MAX_MESSAGE_CHARS = 60000


def schema():
    """Two lists of flat objects whose properties are all required strings (optional properties
    made the API refuse a schema as too complex)."""
    def obj(props):
        return {"type": "object", "additionalProperties": False, "required": list(props),
                "properties": {k: {"type": "string", "description": d} for k, d in props.items()}}

    return {
        "type": "object",
        "additionalProperties": False,
        "required": ["units", "fills"],
        "properties": {
            "units": {"type": "array", "items": obj({
                "unit": "The unit's name exactly as given (`scene 3`, `layout A`).",
                "role": "What the scene is for: one of the roles listed.",
                "scene": "The id of the library scene chosen for it.",
                "note": "Why, in a few words; or what fits badly.",
            })},
            "fills": {"type": "array", "items": obj({
                "unit": "The unit's name.",
                "slot": "A text slot id of the chosen library scene.",
                "from": "The unit's field that goes into the slot (`title 1`, `body 2`, `step 1` ...), or \"\" when you write `text`.",
                "text": "The value, when `from` is \"\"; else \"\".",
            })},
        },
    }


def build_system_prompt(text):
    marker = "\n---\n"
    if marker in text:
        text = text.split(marker, 1)[1]
    return text.strip() + "\n"


def build_messages(req):
    messages = [{"role": "user", "content": req["message"]}]
    for turn in req.get("history") or []:
        messages.append({"role": "assistant", "content": turn["assistant"]})
        messages.append({"role": "user", "content": "The checker did not take these:\n" + turn["feedback"].strip()
                         + "\n\nReply with corrected choices and fills for these units only. The rest was accepted and is kept."})
    return messages


def request_params(req, system):
    params = {
        "model": req["model"],
        "max_tokens": req.get("max_tokens") or DEFAULT_MAX_TOKENS,
        "system": [{"type": "text", "text": system, "cache_control": {"type": "ephemeral"}}],
        "messages": build_messages(req),
        "thinking": {"type": "adaptive"},
        "output_config": {"effort": req["effort"], "format": {"type": "json_schema", "schema": schema()}},
    }
    if req["model"] in gs.FALLBACK_MODELS:
        params["betas"] = [gs.FALLBACK_BETA]
        params["fallbacks"] = "default"
    return params


def load_request(path):
    with open(path, encoding="utf-8") as f:
        req = json.load(f)
    req.setdefault("model", DEFAULT_MODEL)
    req.setdefault("effort", DEFAULT_EFFORT)
    message = req.get("message")
    if not isinstance(message, str) or not message.strip():
        raise gs.Failure("usage", "the request needs `message`")
    if len(message) > MAX_MESSAGE_CHARS:
        raise gs.Failure("usage", f"the message is longer than {MAX_MESSAGE_CHARS} characters")
    if req["effort"] not in gs.EFFORTS:
        raise gs.Failure("usage", f"effort must be one of {', '.join(gs.EFFORTS)}")
    return req


def run(req, prompt_file, client_factory=gs.make_client, record=None):
    if not os.environ.get("ANTHROPIC_API_KEY", "").strip():
        raise gs.Failure("no_api_key", "ANTHROPIC_API_KEY is not set (export it in ~/.zshrc, then open a new shell)")
    with open(prompt_file, encoding="utf-8") as f:
        system = build_system_prompt(f.read())
    params = request_params(req, system)
    client = client_factory(float(req.get("timeout_secs") or 180))
    attempt = len(req.get("history") or []) + 1
    print(f"asking {req['model']} to map the scenes (attempt {attempt}) ...", file=sys.stderr, flush=True)
    message = gs.call_api(client, params)
    if record:
        with open(record, "w", encoding="utf-8") as f:
            json.dump(message, f, ensure_ascii=False, indent=1)
    result = gs.interpret(message, req["model"])
    result["reply_json"] = result.pop("storyboard_json")
    return result


def main(argv=None, client_factory=gs.make_client, out=None):
    out = out or sys.stdout
    p = argparse.ArgumentParser(description="Ask Claude to map a reference video's scenes to the scene library.")
    p.add_argument("--request", required=True)
    p.add_argument("--prompt-file", default=DEFAULT_PROMPT_FILE)
    p.add_argument("--record", help="also save the raw API reply (JSON) to this file")
    args = p.parse_args(sys.argv[1:] if argv is None else argv)
    try:
        result = run(load_request(args.request), args.prompt_file, client_factory, args.record)
        code = 0
    except gs.Failure as f:
        result = {"ok": False, "error": {"kind": f.kind, "message": f.message}, "usage": f.usage, "model": f.model, "stop_reason": f.stop_reason}
        code = 1
    except (OSError, ValueError, KeyError) as e:
        result = {"ok": False, "error": {"kind": "input", "message": str(e)}, "usage": None}
        code = 1
    out.write(json.dumps(result, ensure_ascii=False) + "\n")
    out.flush()
    return code


if __name__ == "__main__":
    sys.exit(main())
