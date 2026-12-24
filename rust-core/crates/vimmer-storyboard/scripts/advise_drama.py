#!/usr/bin/env python3
"""Have the AI look a storyboard over and say what it would change, before money is spent on it.

    advise_drama.py --request FILE    {"drama": {…}, "lengths": {"shot-1": 4.2, …}, "usd": {"shot-1": 0.75, …},
                                       "material": "…", "wish": "…", "follow": false,
                                       "files": [as in drama/files.json], "dir": the project,
                                       "model": .., "effort": .., "timeout_secs": ..}

One JSON object on stdout as from write_drama.py; `reply_json` holds `good` and `tips`, each with
the change it means (`drama_shots.py advise` keeps those that can be made).
"""

import argparse
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    sys.path.insert(0, HERE)

import change_drama as cd  # noqa: E402
import generate_storyboard as gs  # noqa: E402
import write_drama as wd  # noqa: E402

MAX_TOKENS = 24000
_CHANGE = {k: v for k, v in cd.SCHEMA["properties"].items() if k in ("characters", "props", "places", "shots", "move", "remove")}
SCHEMA = wd._obj({"good": wd.TEXT, "tips": {"type": "array", "items": wd._obj({"text": wd.TEXT, "change": wd._obj(_CHANGE)})}})


def message(req):
    d = req["drama"]
    lengths, usd = req.get("lengths") or {}, req.get("usd") or {}
    d = {**d, "shots": [{**s, "lasts": lengths.get(s["id"]), "usd": round(usd.get(s["id"]) or 0, 2)} for s in d["shots"]]}
    asked = ["The text is the user's own script." if req.get("follow") else "The storyboard was written from the user's text."]
    if req.get("wish"):
        asked += ["What the user wants of the video:", str(req["wish"]).strip()]
    if req.get("material"):
        asked += ["<material>", str(req["material"]).strip(), "</material>"]
    return cd.told(d, req.get("files") or [], req.get("dir") or "", "\n".join(asked))


def run(req, writer_prompt, advice_prompt, client_factory=gs.make_client):
    if not isinstance(req.get("drama"), dict) or not req["drama"].get("shots"):
        raise gs.Failure("usage", "there is no storyboard to look at")
    gs.require_key()
    params = {
        "model": req["model"],
        "max_tokens": MAX_TOKENS,
        "system": [{"type": "text", "text": cd.rules(writer_prompt) + "\n" + cd.rules(advice_prompt), "cache_control": {"type": "ephemeral"}}],
        "messages": [{"role": "user", "content": message(req)}],
        "thinking": {"type": "adaptive"},
        "output_config": {"effort": req.get("effort") or "medium", "format": {"type": "json_schema", "schema": SCHEMA}},
    }
    if req["model"] in gs.FALLBACK_MODELS:
        params["betas"] = [gs.FALLBACK_BETA]
        params["fallbacks"] = "default"
    result = gs.interpret(gs.call_api(client_factory(float(req.get("timeout_secs") or 300)), params), req["model"])
    result["reply_json"] = result.pop("storyboard_json")
    return result


def main(argv=None, client_factory=gs.make_client, out=None):
    out = out or sys.stdout
    p = argparse.ArgumentParser(description="Have the AI look a storyboard over.")
    p.add_argument("--request", required=True)
    p.add_argument("--writer-prompt", default=wd.DEFAULT_PROMPT_FILE)
    p.add_argument("--advice-prompt", default=os.path.join(HERE, "..", "prompts", "drama_advice.md"))
    args = p.parse_args(argv)
    try:
        with open(args.request, encoding="utf-8") as f:
            result, code = run(json.load(f), args.writer_prompt, args.advice_prompt, client_factory), 0
    except gs.Failure as f:
        result, code = {"ok": False, "error": {"kind": f.kind, "message": f.message}, "usage": f.usage, "model": f.model, "stop_reason": f.stop_reason}, 1
    except (OSError, ValueError, KeyError) as e:
        result, code = {"ok": False, "error": {"kind": "input", "message": str(e)}, "usage": None}, 1
    out.write(json.dumps(result) + "\n")  # ASCII: a Windows pipe is not UTF-8
    out.flush()
    return code


if __name__ == "__main__":
    sys.exit(main())
