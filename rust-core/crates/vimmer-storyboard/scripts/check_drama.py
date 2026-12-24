#!/usr/bin/env python3
"""Have the AI look at one finished picture or shot of a short drama (started by drama_shots.py).

    check_drama.py --request FILE    {"language": "zh", "want": {…}, "facts": ["…"],
                                      "images": [{"label": "…", "file": "/…/made.jpg"}, …]}

    {"ok": true, "fine": false, "why": "for the user", "fix": "for drawing it again", "usage": {…}}
    {"ok": false, "error": {"kind": "…", "message": "…"}, "usage": …}
"""

import argparse
import base64
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    sys.path.insert(0, HERE)

import generate_storyboard as gs  # noqa: E402
import write_drama as wd  # noqa: E402

MODEL = "claude-opus-5-5"
SCHEMA = wd._obj({"seen": {"type": "string", "description": "first, briefly: who and what is seen, where, and the writing, letter by letter"}, "fine": {"type": "boolean"}, "why": wd.TEXT, "fix": wd.TEXT})


def content(req):
    out = []
    for x in req["images"]:
        with open(x["file"], "rb") as f:
            data = base64.b64encode(f.read()).decode("ascii")
        out += [{"type": "text", "text": x["label"] + ":"}, {"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": data}}]
    facts = "".join("\n" + f for f in req.get("facts") or [])
    out.append({"type": "text", "text": f"<asked>\n{json.dumps(req['want'], ensure_ascii=False)}\n</asked>{facts}\n\nWrite `why` in English."})
    return out


def run(req, prompt_file, client_factory=gs.make_client):
    gs.require_key()
    with open(prompt_file, encoding="utf-8") as f:
        system = f.read().split("\n---\n", 1)[-1].strip() + "\n"
    params = {
        "model": MODEL,
        "max_tokens": 8000,
        "system": [{"type": "text", "text": system, "cache_control": {"type": "ephemeral"}}],
        "messages": [{"role": "user", "content": content(req)}],
        "thinking": {"type": "adaptive"},
        "output_config": {"effort": "low", "format": {"type": "json_schema", "schema": SCHEMA}},
    }
    if MODEL in gs.FALLBACK_MODELS:
        params["betas"] = [gs.FALLBACK_BETA]
        params["fallbacks"] = "default"
    result = gs.interpret(gs.call_api(client_factory(120.0), params), MODEL)
    a = json.loads(result["storyboard_json"])
    if not isinstance(a, dict) or not isinstance(a.get("fine"), bool):
        raise gs.Failure("invalid", "the answer was not usable", result["usage"], result["model"], None)
    fine = a["fine"]
    return {"ok": True, "fine": fine, "why": "" if fine else str(a.get("why") or "")[:400], "fix": "" if fine else str(a.get("fix") or "")[:600], "usage": result["usage"]}


def main(argv=None, client_factory=gs.make_client, out=None):
    out = out or sys.stdout
    p = argparse.ArgumentParser(description="Have the AI look at one finished picture or shot.")
    p.add_argument("--request", required=True)
    here = os.path.join(HERE, "drama_check.md")
    p.add_argument("--prompt-file", default=here if os.path.isfile(here) else os.path.join(HERE, "..", "prompts", "drama_check.md"))
    args = p.parse_args(argv)
    try:
        with open(args.request, encoding="utf-8") as f:
            result, code = run(json.load(f), args.prompt_file, client_factory), 0
    except gs.Failure as f:
        result, code = {"ok": False, "error": {"kind": f.kind, "message": f.message}, "usage": f.usage}, 1
    except (OSError, ValueError, KeyError) as e:
        result, code = {"ok": False, "error": {"kind": "input", "message": str(e)}, "usage": None}, 1
    out.write(json.dumps(result) + "\n")
    out.flush()
    return code


if __name__ == "__main__":
    sys.exit(main())
