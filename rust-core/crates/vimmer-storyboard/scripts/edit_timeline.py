#!/usr/bin/env python3
"""Ask Claude for a timeline edit as a JSON Patch (see README "Editing assistant").

Used by `vimmer edit` and the editor's assistant panel. One run makes one Messages API call
and prints one JSON object on stdout:

    {"ok": true, "reply_json": "{\"status\": ..., \"explanation\": ..., \"patch\": [...]}",
     "model": "...", "stop_reason": "end_turn", "usage": {...}, "warnings": [...]}
    {"ok": false, "error": {"kind": "...", "message": "..."}, "usage": {...} | null, ...}

The request comes from a JSON file written by the Rust side (`--request FILE`):

    {"timeline": {...}, "instruction": "...", "scene_id": "scene-02" | null,
     "assets": ["assets/sample.png", ...], "model": .., "effort": .., "max_tokens": ..,
     "timeout_secs": .., "history": [{"assistant": "<earlier reply>", "feedback": "<error>"}],
     "conversation": {"turns": [{"user": "..", "status": "edited", "reply": "..",
                                 "changes": [".."], "decision": "accepted"}], "dropped": 0}}

`history` is the retry loop of this one request (a rejected reply and the validator's error).
`conversation` is optional and different: the earlier exchanges of the editor's chat, sent as
compact text inside the user message (old timelines are never resent). Without it, the
messages are exactly what they were before chats existed.

The patch is NOT trusted here: the Rust side applies it to a copy and validates it, and sends
any rejection back through `history`. The system prompt (prompts/edit.md) is the same for every
request, so it is cached. The API key is read from ANTHROPIC_API_KEY only (by the SDK) and is
never printed or written. Usage accounting, prices, the API client and error mapping are shared
with generate_storyboard.py, which sits in the same directory.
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
DEFAULT_EFFORT = "low"
DEFAULT_MAX_TOKENS = 16000
DEFAULT_PROMPT_FILE = os.path.join(HERE, "..", "prompts", "edit.md")
STATUSES = ("edited", "clarify", "refused")
OPS = ("add", "remove", "replace", "move", "copy", "test")

EDIT_SCHEMA = {
    "type": "object",
    "additionalProperties": False,
    "required": ["status", "explanation", "patch", "media"],
    "properties": {
        "status": {"type": "string", "enum": list(STATUSES)},
        "explanation": {
            "type": "string",
            "description": "1-3 short sentences in the user's language.",
        },
        "patch": {
            "type": "array",
            "description": "RFC 6902 operations; empty unless status is edited.",
            "items": {
                "type": "object",
                "additionalProperties": False,
                "required": ["op", "path", "from", "value_json"],
                "properties": {
                    "op": {"type": "string", "enum": list(OPS)},
                    "path": {"type": "string", "description": "JSON Pointer, e.g. /scenes/1/duration_ms"},
                    "from": {"type": "string", "description": "Source pointer for move/copy, else empty."},
                    "value_json": {
                        "type": "string",
                        "description": "The value as JSON text for add/replace/test, else empty.",
                    },
                },
            },
        },
        "media": {
            "type": "array",
            "description": "One entry per scene whose image or clip the patch sets to a file: "
            "the scene id, the file exactly as the patch writes it, and why it fits (one short "
            "sentence in the user's language, citing what the file shows or says). Empty when "
            "no scene gets a new file.",
            "items": {
                "type": "object",
                "additionalProperties": False,
                "required": ["scene_id", "asset", "reason"],
                "properties": {
                    "scene_id": {"type": "string"},
                    "asset": {"type": "string", "description": "e.g. asset:m_3f9a1c2e"},
                    "reason": {"type": "string"},
                },
            },
        },
    },
}


def build_system_prompt(template):
    """The part of prompts/edit.md below the first `---` line."""
    marker = "\n---\n"
    if marker in template:
        template = template.split(marker, 1)[1]
    return template.strip() + "\n"


def _clip(text, n=60):
    text = " ".join(str(text).split())
    return text if len(text) <= n else text[: n - 1] + "…"


def scene_table(timeline):
    """One line per scene: number, id, start, length and the fields people talk about."""
    lines = []
    start = 0
    for i, s in enumerate(timeline.get("scenes") or []):
        dur = s.get("duration_ms") or 0
        parts = [
            f"{i + 1}. id={s.get('id')} path=/scenes/{i}",
            f"start={start / 1000:.2f}s",
            f"duration={dur}ms",
        ]
        tr = s.get("transition_in")
        if tr:
            parts.append(f"transition_in={tr.get('kind')} {tr.get('duration_ms')}ms")
        if s.get("narration") and not s.get("audio"):
            parts.append("narrated")
        if s.get("keyframes"):
            parts.append(f"keyframes={len(s['keyframes'])}")
        if s.get("video"):
            parts.append(f"video={(s['video'] or {}).get('src')}")
        tpl = s.get("template")
        if tpl:
            # The template and its params; their text lives in params, not in `text`.
            params = json.dumps(tpl.get("params") or {}, ensure_ascii=False)
            parts.append(f"template={tpl.get('name')} params={_clip(params, 120)}")
        if s.get("layers"):
            # Index, id and kind of each layer, so "the logo" maps to /scenes/i/layers/j.
            names = ",".join(
                f"{j}:{l.get('id')}({l.get('kind')})" for j, l in enumerate(s["layers"])
            )
            parts.append(f"layers=[{names}]")
        parts.append(f"text={json.dumps(_clip(s.get('text') or ''), ensure_ascii=False)}")
        spoken = (s.get("narration") or {}).get("text")
        if spoken:
            # The spoken line, only when the scene has one (old timelines list as before).
            parts.append(f"spoken={json.dumps(_clip(spoken), ensure_ascii=False)}")
        if s.get("text_layout"):
            # Size / position / paging of the text, only when the scene sets any.
            layout = json.dumps(s["text_layout"], ensure_ascii=False, separators=(",", ":"))
            parts.append(f"layout={_clip(layout, 80)}")
        if s.get("look"):
            # The scene's own look (grade / overlays), only when it has one.
            look = json.dumps(s["look"], ensure_ascii=False, separators=(",", ":"))
            parts.append(f"look={_clip(look, 160)}")
        if s.get("avatar"):
            # The scene's own narrator avatar settings (off / corner / photo), only when set.
            av = json.dumps(s["avatar"], ensure_ascii=False, separators=(",", ":"))
            parts.append(f"avatar={_clip(av, 100)}")
        lines.append("  ".join(parts))
        start += dur
    return lines, start


DECISIONS = {
    "accepted": "the user ACCEPTED it, so it is in the current timeline",
    "rejected": "the user REJECTED it, so it was not applied",
    "ignored": "the user moved on without accepting it, so it was not applied",
}


def conversation_block(conversation):
    """The earlier chat turns as compact text, oldest first; [] when there are none."""
    turns = (conversation or {}).get("turns") or []
    if not turns:
        return []
    out = [
        "<conversation>",
        "Earlier turns of this chat, oldest first. The timeline above is the current one: "
        "accepted edits are already in it, others are not, and the user may have changed it "
        "by hand since.",
    ]
    dropped = int((conversation or {}).get("dropped") or 0)
    if dropped:
        out.append(f"({dropped} older turn{'s' if dropped != 1 else ''} not shown.)")
    for t in turns:
        out.append("User: " + " ".join(str(t.get("user", "")).split()))
        status = t.get("status", "edited")
        head = f"Assistant ({status}"
        if status == "edited" and t.get("decision") in DECISIONS:
            head += "; " + DECISIONS[t["decision"]]
        out.append(head + "): " + " ".join(str(t.get("reply", "")).split()))
        changes = [" ".join(str(c).split()) for c in t.get("changes") or []]
        if changes:
            out.append("  Changes: " + " | ".join(changes))
    out += ["</conversation>", ""]
    return out


def avatar_summary(timeline):
    """One line about the narrator avatar (数字人讲解人) and where it is set; none without one."""
    own = timeline.get("avatar")
    brand = (timeline.get("brand") or {}).get("avatar")
    av, path = (own, "/avatar") if own else (brand, "/brand/avatar")
    if not av:
        return []
    settings = json.dumps(av, ensure_ascii=False, separators=(",", ":"))
    return [f"Narrator avatar (数字人讲解人) at {path}: {_clip(settings, 160)}"]


def file_size(n):
    """Bytes as `512 KB` / `3.4 MB`."""
    if n < 1024 * 1024:
        return f"{max(1, round(n / 1024))} KB"
    return f"{n / (1024 * 1024):.1f} MB"


def asset_line(a):
    """One asset as `path — kind, 12.4 s, 1080×1920` (a plain string is just the path). A project
    file with an id is `asset:<id> — name (path), kind, 12.4 s, 1080×1920, 3.4 MB`: the timeline
    names it by the id. Its `about` lines (what it shows and says, written by the Rust side under
    a size budget) follow, indented."""
    if isinstance(a, str):
        return f"- {a}"
    line = _asset_head(a)
    about = [str(x) for x in a.get("about") or []]
    return "\n".join([line] + ["    " + x for x in about])


def _asset_head(a):
    bits = [str(a.get("kind") or "file")]
    if a.get("duration_ms") is not None:
        bits.append(f"{a['duration_ms'] / 1000:.1f} s")
    if a.get("width") and a.get("height"):
        bits.append(f"{a['width']}×{a['height']}")
    if a.get("bytes") is not None:
        bits.append(file_size(a["bytes"]))
    if a.get("id"):
        name = a["path"].rsplit("/", 1)[-1]
        return f"- asset:{a['id']} — {name} ({a['path']}), {', '.join(bits)}"
    return f"- {a['path']} — {', '.join(bits)}"


def asset_block(assets, note=None):
    """The asset list: the project's own files first, then the shared library. `note` (from the
    Rust side: descriptions shortened, files not analyzed) follows the project files."""
    if not assets:
        return ["Asset files available: only the paths already used in the timeline."]
    project = [a for a in assets if isinstance(a, dict) and a.get("origin") == "project"]
    rest = [a for a in assets if not (isinstance(a, dict) and a.get("origin") == "project")]
    out = []
    if project:
        by_id = any(isinstance(a, dict) and a.get("id") for a in project)
        out.append(
            "Project files (imported by the user into this project; name each by its `asset:` id "
            "exactly as listed, its file name and path follow; kind, length, size in pixels, file "
            "size as shown):"
            if by_id
            else "Project files (imported by the user into this project; use exactly these paths; "
            "kind, length, size in pixels as shown):"
        )
        out.extend(asset_line(a) for a in project)
        if note:
            out.append("(" + str(note).strip() + ")")
        if rest:
            out.append("Shared library files (bundled with Vimmer):")
            out.extend(asset_line(a) for a in rest)
    else:
        out.append("Asset files available (use exactly these paths):")
        out.extend(asset_line(a) for a in rest)
    return out


def build_user_message(req):
    timeline = req["timeline"]
    lines, total = scene_table(timeline)
    res = timeline.get("resolution") or {}
    out = [
        f"Format: {res.get('width')}x{res.get('height')}, {len(lines)} scenes, total {total} ms, "
        f"{len(timeline.get('subtitles') or [])} subtitle cues, music: "
        f"{'yes' if timeline.get('music') else 'none'}, brand: "
        f"{'yes' if timeline.get('brand') else 'none'}.",
        *avatar_summary(timeline),
        "Scenes (numbered from 1 as people say them; JSON indices start at 0):",
        *lines,
        "",
    ]
    clips = timeline.get("voiceover") or []
    if clips:
        out.append("Voice-over track (旁白音轨, on the global clock; JSON indices start at 0):")
        for i, c in enumerate(clips):
            line = f"- {i}: {c.get('id')} at {c.get('start_ms', 0)} ms, file {c.get('source')}"
            if c.get("trim_start_ms") or c.get("trim_end_ms"):
                line += f", trimmed {c.get('trim_start_ms', 0)}/{c.get('trim_end_ms', 0)} ms"
            if c.get("gain", 1) != 1:
                line += f", gain {c.get('gain')}"
            out.append(line)
        out.append("")
    scene_id = req.get("scene_id")
    if scene_id:
        out.append(f"Selected scene: {scene_id} (\"this scene\" means this one).")
    else:
        out.append("Selected scene: none.")
    out.extend(asset_block(req.get("assets") or [], req.get("media_note")))
    tracks = req.get("music_tracks") or []
    if tracks:
        out.append(
            "Music library (for music.pick; mood must be one of these tags, energy 0 calm .. 1 intense):"
        )
        for t in tracks:
            line = f"- {t['id']}: moods {', '.join(t['moods'])}; energy {t['energy']}"
            if t.get("title"):
                line += f"; \"{t['title']}\""
            if t.get("placeholder"):
                line += "; synthesized placeholder, played only when no real track has the mood"
            out.append(line)
    if req.get("music_now"):
        out.append(f"The music pick plays the track {req['music_now']} now.")
    out += [
        "",
        "<timeline>",
        json.dumps(timeline, ensure_ascii=False, indent=1),
        "</timeline>",
        "",
        *conversation_block(req.get("conversation")),
        "<instruction>",
        str(req["instruction"]).strip(),
        "</instruction>",
    ]
    return "\n".join(out)


def build_messages(req):
    messages = [{"role": "user", "content": build_user_message(req)}]
    for turn in req.get("history") or []:
        messages.append({"role": "assistant", "content": turn["assistant"]})
        messages.append(
            {
                "role": "user",
                "content": "The validator rejected that reply:\n"
                + turn["feedback"].strip()
                + "\n\nFix it and reply with the complete corrected JSON object. Patch ops "
                "apply to the original timeline above, not to your earlier attempt.",
            }
        )
    return messages


def request_params(req, system):
    params = {
        "model": req["model"],
        "max_tokens": req.get("max_tokens") or DEFAULT_MAX_TOKENS,
        # The prompt is the same for every edit: cache it (helps retries and repeated edits).
        "system": [{"type": "text", "text": system, "cache_control": {"type": "ephemeral"}}],
        "messages": build_messages(req),
        "thinking": {"type": "adaptive"},
        "output_config": {
            "effort": req["effort"],
            "format": {"type": "json_schema", "schema": EDIT_SCHEMA},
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
    if not isinstance(req.get("timeline"), dict):
        raise gs.Failure("usage", "the request needs a `timeline` object")
    if not str(req.get("instruction", "")).strip():
        raise gs.Failure("usage", "the instruction is empty")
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
        f"asking {req['model']} for an edit (effort {req['effort']}, attempt {attempt}) ...",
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
    p = argparse.ArgumentParser(description="Ask Claude for a timeline edit (JSON Patch).")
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
