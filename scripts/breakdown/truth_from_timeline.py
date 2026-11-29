#!/usr/bin/env python3
"""The known structure of a rendered timeline, for measuring `vimmer breakdown`.

    python3 scripts/breakdown/truth_from_timeline.py TIMELINE.json RESOLVE.json OUT.truth.json

RESOLVE.json is `vimmer resolve TIMELINE.json --tts say --json` after the render (so the scene
lengths are the measured ones). Writes the same shape as make_test_clips.py, plus:

    "texts":    [{"scene": i, "text": "..", "x": .., "y": .., "size": font_size, "from_ms": abs ms, "kind": "title"|"body"|"label"}]
    "other_texts": texts drawn by counters, charts, lower thirds (matched, never counted missed)
    "captions": [{"scene": i, "text": narration, "from_ms": .., "to_ms": ..}]  (burned-in subtitles when settings.subtitles.auto is on)
    "speech":   [{"scene": i, "text": narration}]
"""
import json
import sys

KIND = {"fade": "dissolve", "wipe_left": "wipe", "zoom_in": "zoom"}


def main(tl_path, res_path, out_path):
    tl = json.load(open(tl_path))
    res = json.load(open(res_path))
    fps = tl.get("fps", 30)
    rs = res["resolved"]["scenes"]
    auto = ((tl.get("settings") or {}).get("subtitles") or {}).get("auto") == "on"
    bounds, texts, others, captions, speech = [], [], [], [], []
    for i, (s, r) in enumerate(zip(tl["scenes"], rs)):
        start = r["start_frame"]
        start_ms = start * 1000 / fps
        end_ms = (start + r["frames"]) * 1000 / fps
        if i > 0:
            t = s.get("transition_in")
            if t:
                k = KIND.get(t["kind"], "slide" if t["kind"].startswith("slide") else t["kind"])
                bounds.append({"start_frame": start, "end_frame": start + round(t["duration_ms"] * fps / 1000),
                               "kind": k, "transition": t["kind"]})
            else:
                bounds.append({"start_frame": start, "end_frame": start, "kind": "cut"})
        layers = s.get("layers") or []
        text_layers = [l for l in layers if l["kind"] == "text" and l.get("text", "").strip()]
        biggest = max((l.get("font_size", 0.05) for l in text_layers), default=0)
        for l in text_layers:
            size = l.get("font_size", 0.05)
            kind = "title" if size == biggest and size >= 0.06 else ("label" if size <= 0.03 else "body")
            texts.append({"scene": i, "text": l["text"], "x": l.get("x"), "y": l.get("y"), "size": size,
                          "from_ms": start_ms + (l.get("start_ms") or 0), "kind": kind})
        for l in layers:
            if l["kind"] == "text":
                continue
            for key in ("label", "title", "subtitle", "name", "role", "text", "suffix", "prefix"):
                v = l.get(key)
                if isinstance(v, str) and v.strip():
                    others.append({"scene": i, "text": v})
            for bar in l.get("bars") or l.get("items") or []:
                if isinstance(bar, dict) and isinstance(bar.get("label"), str):
                    others.append({"scene": i, "text": bar["label"]})
                if isinstance(bar, dict) and isinstance(bar.get("value"), (int, float)):
                    others.append({"scene": i, "text": f"{bar['value']:g}{l.get('suffix', '')}"})
            if l["kind"] == "counter":
                others.append({"scene": i, "text": f"{l.get('prefix', '')}{l.get('to', 0):g}{l.get('suffix', '')}"})
        narration = ((s.get("narration") or {}).get("text") or "").strip()
        if narration:
            speech.append({"scene": i, "text": narration})
            if auto:
                captions.append({"scene": i, "text": narration, "from_ms": start_ms, "to_ms": end_ms})
    out = {"fps": fps, "frames": res["resolved"]["total_frames"], "boundaries": bounds, "texts": texts,
           "other_texts": others, "captions": captions, "speech": speech,
           "scene_ids": [s["id"] for s in tl["scenes"]]}
    json.dump(out, open(out_path, "w"), indent=1, ensure_ascii=False)
    print(out_path, len(bounds), "boundaries", len(texts), "texts", len(captions), "captions")


if __name__ == "__main__":
    main(*sys.argv[1:4])
