#!/usr/bin/env python3
"""Scores `vimmer breakdown` JSON against known answers (scripts/breakdown/*.truth.json).

    python3 scripts/breakdown/eval_breakdown.py NAME=BREAKDOWN.json,TRUTH.json ...  [--verbose]

Shots: a truth cut is found when a shot starts within 2 frames of it; a truth transition when
a found transition (or cut) overlaps it (2 frames slack). Timing error: frames between the found
start and the truth start. Text: a truth text is found when an item visible in its scene reads
at least 50 % like it (normalized edit similarity); character accuracy = 1 - CER over found
texts. Items matching no truth text (nor a counter/chart label, nor a burned-in subtitle of the
narration) are wrong. Captions: subtitle chunks (items whose letters are >= 70 % in the scene's
narration and that match no scene text) should be `caption`; scene texts should not.

Steps (truth files with "steps", see make_card_clips.py): a truth step is found when a found step
starts within 6 frames of it and their regions overlap by at least half of the smaller one (a
found region may be the row's text where the truth is the row's box). Start and end errors are in frames; "says ok" counts found steps whose speech reads
at least 80 % like the narrated sentence. For videos without step truth, the steps found are
only counted (a template's titles coming in are steps too, and nobody wrote down which).
"""
import json
import sys

# Segments whose picture has text of its own (ffmpeg's testsrc2 draws numbers and a timecode):
# items read there are not counted wrong.
SEG_OWN_TEXT = {"testsrc"}
# Text drawn by make_test_clips.py, per segment: (text, kind, from_s)
SEG_TEXTS = {
    "navy": [("Chapter one", "title", 0)],
    "navy2": [("Chapter two", "title", 0)],
    "p3text": [("Big title pops in", "title", 1.2)],
    "dark": [("Captions change", "title", 0), ("first caption line", "caption", 0),
             ("second caption line", "caption", 1.4), ("third caption line", "caption", 2.8)],
}


def norm(t):
    return [c for c in t.lower() if c.isalnum()]


def lev(a, b):
    prev = list(range(len(b) + 1))
    for i, ca in enumerate(a):
        cur = [i + 1]
        for j, cb in enumerate(b):
            cur.append(min(prev[j + 1] + 1, cur[j] + 1, prev[j] + (ca != cb)))
        prev = cur
    return prev[-1]


def sim(a, b):
    a, b = norm(a), norm(b)
    n = max(len(a), len(b))
    return 1.0 if n == 0 else 1 - lev(a, b) / n


def cer(truth, found):
    t, f = norm(truth), norm(found)
    return lev(t, f) / max(1, len(t))


def covered(text, by):
    t, s = norm(text), norm(by)
    if not t:
        return 0
    prev = [0] * (len(s) + 1)
    for ca in t:
        cur = [0]
        for j, cb in enumerate(s):
            cur.append(prev[j] + 1 if ca == cb else max(prev[j + 1], cur[j]))
        prev = cur
    return prev[-1] / len(t)


def truth_scenes(truth):
    """(start_ms, end_ms) per scene."""
    fps = truth["fps"]
    starts = [0] + [b["start_frame"] for b in truth["boundaries"]]
    ends = starts[1:] + [truth["frames"]]
    return [(s * 1000 / fps, e * 1000 / fps) for s, e in zip(starts, ends)]


def truth_texts(truth):
    scenes = truth_scenes(truth)
    out = []
    if "texts" in truth:
        for t in truth["texts"]:
            if len(norm(t["text"])) < 2:
                continue
            out.append(dict(text=t["text"], kind=t["kind"], scene=t["scene"], frm=t["from_ms"], to=scenes[t["scene"]][1]))
    else:
        for i, seg in enumerate(truth.get("segments", [])):
            for text, kind, at in SEG_TEXTS.get(seg, []):
                a, b = scenes[i]
                out.append(dict(text=text, kind=kind, scene=i, frm=a + at * 1000, to=b))
    return out


def overlap(a, b):
    """Intersection of two boxes over the smaller one's area."""
    ax, ay, aw, ah = a
    bx, by, bw, bh = b
    ix = max(0.0, min(ax + aw, bx + bw) - max(ax, bx))
    iy = max(0.0, min(ay + ah, by + bh) - max(ay, by))
    small = min(aw * ah, bw * bh)
    return ix * iy / small if small > 0 else 0.0


def score_steps(name, doc, truth, verbose):
    found = [st for s in doc["shots"] for st in s.get("steps", [])]
    if "steps" not in truth:
        return dict(steps_unscored=len(found))
    used = [False] * len(found)
    r = dict(steps_truth=len(truth["steps"]), steps_found=0, steps_missed=0, start_err=0, end_err=0, says_ok=0, says_total=0)
    for t in truth["steps"]:
        best = None
        for i, st in enumerate(found):
            reg = st["region"]
            o = overlap(t["region"], [reg["x"], reg["y"], reg["w"], reg["h"]])
            d = abs(st["start_frame"] - t["start_frame"])
            if not used[i] and d <= 6 and o >= 0.5 and (best is None or d < best[0]):
                best = (d, i, o)
        if best is None:
            r["steps_missed"] += 1
            if verbose:
                print(f"   {name}: STEP MISSED {t['start_frame']}-{t['end_frame']} {t['region']}")
            continue
        d, i, o = best
        used[i] = True
        st = found[i]
        r["steps_found"] += 1
        r["start_err"] += d
        r["end_err"] += abs(st["end_frame"] - t["end_frame"])
        if t.get("says"):
            r["says_total"] += 1
            r["says_ok"] += sim(t["says"], st["speech"]["text"]) >= 0.8
            if verbose and sim(t["says"], st["speech"]["text"]) < 0.8:
                print(f"   {name}: STEP SAYS {st['speech']['text']!r} truth {t['says']!r}")
        if verbose and (d or abs(st["end_frame"] - t["end_frame"]) > 3):
            print(f"   {name}: STEP {t['start_frame']}-{t['end_frame']} found {st['start_frame']}-{st['end_frame']} overlap {o:.2f}")
    r["steps_false"] = used.count(False)
    if verbose:
        for i, st in enumerate(found):
            if not used[i]:
                print(f"   {name}: STEP FALSE {st['start_frame']}-{st['end_frame']} {st['region']}")
    return r


def score(name, doc, truth, verbose):
    fps = truth["fps"]
    r = score_steps(name, doc, truth, verbose)
    # --- shots
    det = []
    for s in doc["shots"][1:]:
        det.append((s["start_frame"], round(s["starts"]["transition_ms"] * fps / 1000), s["starts"]["kind"]))
    used = [False] * len(det)
    found = missed = errsum = exact = kind_ok = 0
    errs = []
    for b in truth["boundaries"]:
        s, e, k = b["start_frame"], b["end_frame"], b["kind"]
        grad = k != "cut"
        cands = [(abs(d[0] - s), i) for i, d in enumerate(det) if not used[i] and (
            (d[0] <= e + 2 and d[0] + d[1] + 2 >= s) if grad else abs(d[0] - s) <= 2)]
        if cands:
            err, i = min(cands)
            used[i] = True
            found += 1
            errsum += err
            exact += err == 0
            errs.append(err)
            tk = {"cut": "cut", "dissolve": "dissolve", "fade": "fade", "wipe": "wipe"}.get(k, "transition")
            kind_ok += det[i][2] == tk
            if verbose and (err or det[i][2] != tk):
                print(f"   {name}: truth {s}-{e} {k} found {det[i]} err {err}")
        else:
            missed += 1
            if verbose:
                print(f"   {name}: MISSED {s}-{e} {k}")
    false = [d for i, d in enumerate(det) if not used[i]]
    if verbose:
        for d in false:
            print(f"   {name}: FALSE {d}")
    r.update(cuts_truth=len(truth["boundaries"]), cuts_found=found, cuts_missed=missed, cuts_false=len(false),
             err_sum=errsum, exact=exact, kind_ok=kind_ok, max_err=max(errs) if errs else 0)
    # --- text
    if not doc["text_recognition"]["available"]:
        return r
    items = []
    for s in doc["shots"]:
        for it in s["text"]:
            items.append(dict(it, shot=s["index"]))
    tts = truth_texts(truth)
    scenes = truth_scenes(truth)
    narr = {sp["scene"]: sp["text"] for sp in truth.get("captions", [])}
    matched = [None] * len(items)
    t_found = t_missed = 0
    cer_sum = 0.0
    chars = 0
    kinds = {}
    for t in tts:
        if t["kind"] == "caption":
            continue
        best = None
        for i, it in enumerate(items):
            if matched[i] is not None or it["to_ms"] <= t["frm"] or it["from_ms"] >= t["to"]:
                continue
            sc = sim(t["text"], it["text"])
            if sc >= 0.5 and (best is None or sc > best[0]):
                best = (sc, i)
        if best:
            i = best[1]
            matched[i] = t
            t_found += 1
            c = cer(t["text"], items[i]["text"])
            cer_sum += c * len(norm(t["text"]))
            chars += len(norm(t["text"]))
            kinds[(t["kind"], items[i]["kind"])] = kinds.get((t["kind"], items[i]["kind"]), 0) + 1
            if verbose and t["kind"] != items[i]["kind"]:
                print(f"   {name}: KIND {t['text']!r} truth {t['kind']} found {items[i]['kind']} size {items[i]['size']:.3f}")
            if verbose and c > 0.1:
                print(f"   {name}: READ {t['text']!r} as {items[i]['text']!r}")
        else:
            t_missed += 1
            if verbose:
                print(f"   {name}: TEXT MISSED {t['text']!r} ({t['kind']})")
    # Captions of the clips (truth kind caption) and subtitle chunks of the narration.
    cap_ok = cap_total = 0
    for t in tts:
        if t["kind"] != "caption":
            continue
        cand = [i for i, it in enumerate(items) if matched[i] is None and sim(t["text"], it["text"]) >= 0.5
                and it["to_ms"] > t["frm"] and it["from_ms"] < t["to"]]
        if cand:
            i = max(cand, key=lambda i: sim(t["text"], items[i]["text"]))
            matched[i] = t
            t_found += 1
            c = cer(t["text"], items[i]["text"])
            cer_sum += c * len(norm(t["text"]))
            chars += len(norm(t["text"]))
            cap_total += 1
            cap_ok += items[i]["kind"] == "caption"
        else:
            t_missed += 1
            if verbose:
                print(f"   {name}: CAPTION MISSED {t['text']!r}")
    others = [o["text"] for o in truth.get("other_texts", [])]
    own_text = [scenes[i] for i, seg in enumerate(truth.get("segments", [])) if seg in SEG_OWN_TEXT]
    wrong = 0
    sub_chunks = 0
    for i, it in enumerate(items):
        if matched[i] is not None:
            continue
        # A subtitle chunk of the narration of a scene it overlaps?
        scene_narr = " ".join(narr.get(k, "") for k, (a, b) in enumerate(scenes) if it["to_ms"] > a and it["from_ms"] < b)
        if scene_narr and covered(it["text"], scene_narr) >= 0.7:
            sub_chunks += 1
            cap_total += 1
            cap_ok += it["kind"] == "caption"
            if verbose and it["kind"] != "caption":
                print(f"   {name}: SUBTITLE NOT CAPTION {it['text']!r} ({it['kind']})")
            continue
        if any(sim(o, it["text"]) >= 0.5 or (len(norm(o)) >= 2 and "".join(norm(o)) in "".join(norm(it["text"]))) for o in others):
            continue
        # Counters show changing numbers on the way to their value.
        t = it["text"].strip()
        if t and t[0].isdigit() and all(c.isdigit() or c in "%.,+-$€¥ " for c in t[:-1]) and any(o for o in others):
            continue
        if any(it["from_ms"] < b and it["to_ms"] > a for a, b in own_text):
            continue
        wrong += 1
        if verbose:
            print(f"   {name}: WRONG ITEM {it['text']!r} ({it['kind']}) shot {it['shot']}")
    scene_as_caption = sum(1 for i, it in enumerate(items) if matched[i] is not None and matched[i]["kind"] != "caption" and it["kind"] == "caption")
    if verbose:
        for i, it in enumerate(items):
            if matched[i] is not None and matched[i]["kind"] != "caption" and it["kind"] == "caption":
                print(f"   {name}: SCENE TEXT AS CAPTION {it['text']!r}")
    r.update(text_truth=t_found + t_missed, text_found=t_found, text_missed=t_missed, text_wrong=wrong, cer_sum=cer_sum,
             chars=chars, caption_ok=cap_ok, caption_total=cap_total, scene_as_caption=scene_as_caption,
             scene_texts=sum(1 for m in matched if m is not None and m["kind"] != "caption"), kinds=kinds)
    return r


def main():
    verbose = "--verbose" in sys.argv
    rows = []
    for a in sys.argv[1:]:
        if a.startswith("--"):
            continue
        name, rest = a.split("=", 1)
        bpath, tpath = rest.split(",")
        rows.append((name, score(name, json.load(open(bpath)), json.load(open(tpath)), verbose)))
    print(f"{'video':<15}{'cuts':>5}{'found':>6}{'miss':>5}{'false':>6}{'exact':>7}{'mean err':>9}{'max':>5}{'kind ok':>8} |"
          f"{'texts':>6}{'found':>6}{'miss':>5}{'wrong':>6}{'char acc':>9}{'capt ok':>8}{'scene->capt':>12}")
    tot = {}
    for name, r in rows:
        for k, v in r.items():
            if k == "kinds":
                for kk, vv in v.items():
                    tot.setdefault("kinds", {})[kk] = tot.get("kinds", {}).get(kk, 0) + vv
            elif k == "max_err":
                tot[k] = max(tot.get(k, 0), v)
            else:
                tot[k] = tot.get(k, 0) + v
    for name, r in rows + [("TOTAL", tot)]:
        line = (f"{name:<15}{r['cuts_truth']:>5}{r['cuts_found']:>6}{r['cuts_missed']:>5}{r['cuts_false']:>6}"
                f"{r['exact']:>4}/{r['cuts_found']:<2}{r['err_sum'] / max(1, r['cuts_found']):>9.2f}{r['max_err']:>5}"
                f"{r['kind_ok']:>5}/{r['cuts_found']:<2} |")
        if "text_truth" in r:
            line += (f"{r['text_truth']:>6}{r['text_found']:>6}{r['text_missed']:>5}{r['text_wrong']:>6}"
                     f"{100 * (1 - r['cer_sum'] / max(1, r['chars'])):>8.1f}%"
                     f"{r['caption_ok']:>5}/{r['caption_total']:<3}{r['scene_as_caption']:>6}/{r['scene_texts']:<5}")
        print(line)
    if "kinds" in tot:
        print("scene text kinds (truth -> found):", ", ".join(f"{a}->{b}: {n}" for (a, b), n in sorted(tot["kinds"].items())))
    if any("steps_truth" in r for _, r in rows):
        print(f"{'steps':<15}{'truth':>6}{'found':>6}{'miss':>5}{'false':>6}{'start err':>10}{'end err':>8}{'says ok':>8}")
        for name, r in rows + [("TOTAL", tot)]:
            if "steps_truth" not in r:
                continue
            n = max(1, r["steps_found"])
            print(f"{name:<15}{r['steps_truth']:>6}{r['steps_found']:>6}{r['steps_missed']:>5}{r['steps_false']:>6}"
                  f"{r['start_err'] / n:>10.2f}{r['end_err'] / n:>8.2f}{r['says_ok']:>5}/{r['says_total']:<2}")
    unscored = [(name, r["steps_unscored"]) for name, r in rows if r.get("steps_unscored")]
    if unscored:
        print("steps found where nobody wrote them down:", ", ".join(f"{n} {k}" for n, k in unscored))


if __name__ == "__main__":
    main()
