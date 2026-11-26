#!/usr/bin/env python3
"""Ask Claude for a cut made from a project's own files ("按素材出片", P3-3).

Used by `vimmer generate-from-media` and the editor's 按素材出片 dialog. One run makes one
Messages API call and prints one JSON object on stdout:

    {"ok": true, "reply_json": "{\"status\": ..., \"scenes\": [...]}", "model": "...",
     "stop_reason": "end_turn", "usage": {...}, "warnings": [...]}
    {"ok": false, "error": {"kind": "...", "message": "..."}, "usage": {...} | null, ...}

The request comes from a JSON file written by the Rust side (`--request FILE`):

    {"intent": "30 秒的旅行回顾…", "language": "zh", "orientation": "landscape",
     "target_seconds": 30 | null, "tolerance_seconds": 4.5 | null,
     "catalog": ["- asset:m_1 — beach.mp4, video, 12.4 s, 1920×1080, sound", "    content: …"],
     "media_note": "…" | null, "ids": ["asset:m_1", ...],
     "model": .., "effort": .., "max_tokens": .., "timeout_secs": ..,
     "history": [{"assistant": "<earlier reply>", "feedback": "<checker's problems>"}]}

Only text is sent: the file names, lengths and sizes, the stored descriptions and the local
transcripts. No image, no path, no project name. The reply is NOT trusted here: the Rust side
checks it (ids, times inside each file, speech vs narration, total length) and converts it into
a timeline. The system prompt (prompts/cut.md) is the same for every request, so it is cached.
The API key is read from ANTHROPIC_API_KEY only (by the SDK) and is never printed or written.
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

DEFAULT_MODEL = "claude-opus-5-5"
DEFAULT_EFFORT = "medium"
# Streaming request (see generate_storyboard.call_api): a long cut is up to 200 pieces of about
# 120 tokens each, plus thinking.
DEFAULT_MAX_TOKENS = 32000
DEFAULT_PROMPT_FILE = os.path.join(HERE, "..", "prompts", "cut.md")
LANGUAGE_NAMES = {"zh": "Simplified Chinese", "en": "English", "ja": "Japanese"}
ORIENTATION_NAMES = {
    "landscape": "landscape 16:9 (1920×1080)",
    "portrait": "portrait 9:16 (1080×1920)",
}
MAX_INTENT_CHARS = 1000


def schema(ids):
    """The reply schema; `asset` may only be one of the selected files."""
    return {
        "type": "object",
        "additionalProperties": False,
        "required": ["status", "explanation", "title", "scenes"],
        "properties": {
            "status": {"type": "string", "enum": ["ok", "no_match"]},
            "explanation": {"type": "string", "description": "1-3 sentences in the user's language."},
            "title": {"type": "string"},
            "scenes": {
                "type": "array",
                "description": "In play order; empty when status is no_match.",
                "items": {
                    "type": "object",
                    "additionalProperties": False,
                    "required": ["asset", "start_ms", "end_ms", "text", "narration", "reason"],
                    "properties": {
                        "asset": {"type": "string", "enum": list(ids)},
                        "start_ms": {"type": "integer", "description": "ms of the file"},
                        "end_ms": {"type": "integer", "description": "ms of the file"},
                        "text": {"type": "string", "description": "on-screen text, or empty"},
                        "narration": {"type": "string", "description": "spoken line, or empty"},
                        "reason": {"type": "string"},
                    },
                },
            },
        },
    }


def build_system_prompt(template):
    """The part of prompts/cut.md below the first `---` line."""
    marker = "\n---\n"
    if marker in template:
        template = template.split(marker, 1)[1]
    return template.strip() + "\n"


def target_text(req):
    t = req.get("target_seconds")
    if not t:
        return "Target length: none given; choose what the material and the intent call for (usually 15-60 s)."
    tol = req.get("tolerance_seconds")
    tol_text = f" (the total must be within ±{tol:g} s)" if tol else ""
    return f"Target length: {t} s{tol_text}."


def build_user_message(req):
    lang = req.get("language") or "zh"
    orientation = req.get("orientation")
    out = [
        "<intent>",
        str(req["intent"]).strip(),
        "</intent>",
        "",
        target_text(req),
        "Frame: " + (ORIENTATION_NAMES.get(orientation) or "chosen by the program from the files") + ".",
        f"Language of on-screen text and narration: {LANGUAGE_NAMES.get(lang, lang)} ({lang}).",
        "",
        "Files (the only ones you may use; times are seconds of each file):",
        *[str(line) for line in req.get("catalog") or []],
    ]
    note = req.get("media_note")
    if note:
        out.append("(" + str(note).strip() + ")")
    return "\n".join(out)


def build_messages(req):
    messages = [{"role": "user", "content": build_user_message(req)}]
    for turn in req.get("history") or []:
        messages.append({"role": "assistant", "content": turn["assistant"]})
        messages.append(
            {
                "role": "user",
                "content": "The checker rejected that cut:\n"
                + turn["feedback"].strip()
                + "\n\nFix these problems and reply with the complete corrected JSON object.",
            }
        )
    return messages


def request_params(req, system):
    params = {
        "model": req["model"],
        "max_tokens": req.get("max_tokens") or DEFAULT_MAX_TOKENS,
        # The prompt is the same for every request: cache it (helps the repair turns).
        "system": [{"type": "text", "text": system, "cache_control": {"type": "ephemeral"}}],
        "messages": build_messages(req),
        "thinking": {"type": "adaptive"},
        "output_config": {
            "effort": req["effort"],
            "format": {"type": "json_schema", "schema": schema(req["ids"])},
        },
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
    intent = str(req.get("intent", "")).strip()
    if not intent:
        raise gs.Failure("usage", "the intent is empty")
    if len(intent) > MAX_INTENT_CHARS:
        raise gs.Failure("usage", f"the intent is longer than {MAX_INTENT_CHARS} characters")
    ids = req.get("ids")
    if not isinstance(ids, list) or not ids or not all(isinstance(i, str) and i.startswith("asset:") for i in ids):
        raise gs.Failure("usage", "the request needs `ids`: the selected files as asset:<id>")
    if req["effort"] not in gs.EFFORTS:
        raise gs.Failure("usage", f"effort must be one of {', '.join(gs.EFFORTS)}")
    return req


def run(req, prompt_file, client_factory=gs.make_client, record=None):
    if not os.environ.get("ANTHROPIC_API_KEY", "").strip():
        raise gs.Failure(
            "no_api_key",
            "ANTHROPIC_API_KEY is not set (export it in ~/.zshrc, then open a new shell)",
        )
    with open(prompt_file, encoding="utf-8") as f:
        system = build_system_prompt(f.read())
    params = request_params(req, system)
    client = client_factory(float(req.get("timeout_secs") or 300))
    attempt = len(req.get("history") or []) + 1
    print(
        f"asking {req['model']} for a cut from {len(req['ids'])} files (attempt {attempt}) ...",
        file=sys.stderr,
        flush=True,
    )
    message = gs.call_api(client, params)
    if record:
        with open(record, "w", encoding="utf-8") as f:
            json.dump(message, f, ensure_ascii=False, indent=1)
    result = gs.interpret(message, req["model"])
    result["reply_json"] = result.pop("storyboard_json")
    return result


def main(argv=None, client_factory=gs.make_client, out=None):
    out = out or sys.stdout
    p = argparse.ArgumentParser(description="Ask Claude for a cut from a project's files.")
    p.add_argument("--request", required=True, help="request JSON written by vimmer")
    p.add_argument("--prompt-file", default=DEFAULT_PROMPT_FILE)
    p.add_argument("--record", help="also save the raw API reply (JSON) to this file")
    args = p.parse_args(sys.argv[1:] if argv is None else argv)
    try:
        result = run(load_request(args.request), args.prompt_file, client_factory, args.record)
        code = 0
    except gs.Failure as f:
        result = {
            "ok": False,
            "error": {"kind": f.kind, "message": f.message},
            "usage": f.usage,
            "model": f.model,
            "stop_reason": f.stop_reason,
        }
        code = 1
    except (OSError, ValueError, KeyError) as e:
        result = {"ok": False, "error": {"kind": "input", "message": str(e)}, "usage": None}
        code = 1
    out.write(json.dumps(result, ensure_ascii=False) + "\n")
    out.flush()
    return code


if __name__ == "__main__":
    sys.exit(main())
