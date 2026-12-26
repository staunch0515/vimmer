"""Animated shots of a storyboard: the animations there are (`animations.json`), how one is fitted to
what is said over it, and how a recording of several lines is cut into them.

Every animation is drawn for the times of one recording. `beats` of the catalogue are the moments, in
its own seconds, at which that recording said each part of each sentence; the same parts of another
line, in any language, are said at other moments. The pairs (its time, the time here) are the cues by
which the renderer turns its clock (remotion-renderer/src/animations/time.ts).

Used by drama_shots.py, write_drama.py and change_drama.py. Standard library only.
"""

import array
import json
import math
import os
import re
import subprocess
import wave

HERE = os.path.dirname(os.path.abspath(__file__))
with open(os.path.join(HERE, "animations.json"), encoding="utf-8") as _f:
    ANIMATIONS = {a["id"]: a for a in json.load(_f)["animations"]}
MAX_TEXT = 120
COMES = {"up": "slide_up", "left": "slide_left"}
COMES_MS = 340
RATE = 48000


def length(a):
    return a["to"] - a["from"]


def texts_of(raw, a):
    """The words of its slots, one for each, "" for one left empty."""
    raw = raw if isinstance(raw, list) else []
    return [" ".join(str(raw[n] if n < len(raw) and raw[n] else "").split()) for n in range(len(a["texts"]))]


def told():
    """What the AI is told of the animations."""
    out = []
    for a in ANIMATIONS.values():
        slots = "; ".join(f"{n}. {x['what']} (at most {x['max']} Chinese characters or {round(x['max'] * 1.8)} letters)" for n, x in enumerate(a["texts"], 1))
        pics = "; ".join(f"{n}. {x['what']}" for n, x in enumerate(a["pictures"], 1))
        out.append(f"- `{a['id']}`: {a['what']} The line: {a['say']} `texts`: {slots or 'none'}.{f' `pics`: {pics}.' if pics else ''}")
    return "\n".join(out)


# ---- What is said when --------------------------------------------------------------------------


def parts_of(line, language):
    """The sentences of a line, each in its clauses."""
    gap = r"\s*" if language != "en" else r"\s+"
    out = []
    for sentence in re.split(rf"(?<=[。！？!?])(?![。！？!?])\s*|(?<=\.){gap}(?=\S)(?<!\.\.)", line):
        clauses = [c for c in re.split(rf"(?<=[，、；：,;:]){gap}|(?<=[—…])(?![—…])\s*", sentence) if re.search(r"\w", c)]
        if clauses:
            out.append(clauses)
    return out


def weight(text):
    return max(1, sum(1 for c in text if c.isalnum()))


def said_at(weights, parts):
    """When each piece of a line begins and ends, from the pauses in its recording. `parts`: where
    somebody speaks. A piece begins after the pause nearest to where its share of the words puts it."""
    total = sum(b - a for a, b in parts)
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
    for w in weights[:-1]:
        done += w
        said = done / sum(weights) * total
        near = min((p for p in pauses if p[2] > starts[-1]), key=lambda p: abs(p[0] - said), default=None)
        if near and abs(near[0] - said) <= total * 0.2:
            ends.append(near[1])
            starts.append(near[2])
        else:
            ends.append(max(starts[-1], at(said)))
            starts.append(max(starts[-1], at(said)))
    return starts, ends + [parts[-1][1]]


def cues(a, line, language, parts):
    """The pairs (time of the animation, time here) of what is said, both in seconds. Sentence by
    sentence, clause by clause, as far as the line is built like the animation's own."""
    beats, said = a["beats"], parts_of(line, language)
    if not beats or not said:
        return []
    flat = [c for s in said for c in s]
    starts, ends = said_at([weight(c) for c in flat], parts)
    ours, n = [], 0
    for s in said:
        ours.append([(starts[k], ends[k]) for k in range(n, n + len(s))])
        n += len(s)
    pairs = []
    if len(ours) == len(beats):
        for theirs, here in zip(beats, ours):
            if len(theirs) != len(here):
                theirs, here = [(theirs[0][0], theirs[-1][1])], [(here[0][0], here[-1][1])]
            pairs += zip(theirs, here)
    elif len(flat) == sum(len(s) for s in beats):
        pairs = list(zip([c for s in beats for c in s], [c for s in ours for c in s]))
    else:
        pairs = [((beats[0][0][0], beats[-1][-1][1]), (starts[0], ends[-1]))]
    out = []
    for (t0, t1), (m0, m1) in pairs:
        for t, m in ((t0, m0), (t1, m1)):
            # Two that touch are one moment.
            if not out or t > out[-1][0] + 0.02 and m > out[-1][1] + 0.02:
                out.append((t, m))
    return out


def here(a, pairs, total, t):
    """The time in the shot, `total` seconds long, of a time of the animation."""
    at = [(a["from"], 0.0), *[(x, m) for x, m in pairs if a["from"] < x < a["to"] and 0 < m < total], (a["to"], total)]
    k = next((n for n in range(1, len(at)) if t <= at[n][0]), len(at) - 1)
    (t0, m0), (t1, m1) = at[k - 1], at[k]
    return m0 + (m1 - m0) * (t - t0) / (t1 - t0)


def sounds(a, pairs, total):
    """Its little sounds, on their movements."""
    out = []
    for t, kind, db in a["sfx"]:
        at = round(here(a, pairs, total, max(t, a["from"])) * 1000)
        if 0 <= at < round(total * 1000) - 20:
            out.append({"src": f"assets/sfx/{kind}.wav", "at_ms": at, "volume": round(min(1.0, 10 ** (db / 20)), 3)})
    return out


# ---- A recording of several lines ---------------------------------------------------------------


def silences(ffmpeg, file, noise=-38, least=0.12):
    """The pauses of a recording: [(start, end)], and how long it is."""
    r = subprocess.run([ffmpeg, "-hide_banner", "-nostdin", "-i", str(file), "-af", f"silencedetect=n={noise}dB:d={least}", "-f", "null", "-"], capture_output=True, text=True, errors="replace")
    marks = [(k, float(t)) for k, t in re.findall(r"silence_(start|end): (-?[\d.]+)", r.stderr)]
    out, begun = [], None
    for k, t in marks:
        if k == "start":
            begun = max(0.0, t)
        elif begun is not None:
            out.append((begun, t))
            begun = None
    return out, begun


def said_seconds(text, language):
    """About how long words take to say, compared with each other: Chinese characters are two beats
    in Japanese, small letters none."""
    if language == "en":
        return max(1, len(text.split())) / 2.7
    beats = sum(0 if c in "ゃゅょぁぃぅぇぉャュョァィゥェォ" else 2 if language == "ja" and "\u4e00" <= c <= "\u9fff" else 1 for c in text if c.isalnum())
    return max(1, beats) / (7 if language == "ja" else 5) + 0.25 * len(re.findall(r"[，、；：,;:](?=\s*\w)", text))


def sentences(line):
    """The sentences of a line, each with its marks. A piece without words belongs to the next one."""
    out, held = [], ""
    for x in re.findall(r'''.+?(?:[。！？!?…]+[」』”"’)]*|\.+[”"’)]*(?=\s|$)|$)''', line, re.S):
        held += x
        if any(c.isalnum() for c in x):
            out.append(held)
            held = ""
    if held and out:
        out[-1] += held
    return out or [line]


def between(lines, pauses, first, last, seconds_of):
    """The pause after each line but the last. Chosen together, sentence by sentence: every one about
    as long as its words take at the pace of the whole recording, with a pause after it, and rather a
    long one than a short one. Two sentences of a line may be said without a pause between them."""
    inner = [p for p in pauses if p[0] > first + 0.05 and p[1] < last - 0.05]
    if len(inner) < len(lines) - 1:
        return None
    want, ends = [], []
    for line in lines:
        for x in sentences(line):
            want.append(seconds_of(x))
            ends.append(False)
        ends[-1] = True
    n, usual = len(want), sorted(b - a for a, b in inner)[-len(lines) :][0] if inner else 0
    pace = (last - first - usual * (n - 1)) / sum(want)
    if pace <= 0:
        return None
    longest = max((b - a for a, b in inner), default=1)
    stops = [(first, first), *inner, (last, last)]
    # best[k][j]: the cheapest way to have the first k sentences end at stop j.
    best = [[(math.inf, [])] * len(stops) for _ in range(n + 1)]
    best[0][0] = (0.0, [])
    for k in range(1, n + 1):
        for j in range(1, len(stops)):
            if (j == len(stops) - 1) != (k == n):
                continue
            pause = 0 if k == n else 1.2 * (1 - (stops[j][1] - stops[j][0]) / longest)
            for before in range(k - 1, -1, -1):
                if before < k - 1 and ends[before]:
                    break
                here_ = sum(want[before:k]) * pace
                for i in range(j):
                    c, way = best[before][i]
                    if c == math.inf:
                        continue
                    c += pause + 1.2 * (k - 1 - before) + abs(math.log(max(0.05, stops[j][0] - stops[i][1]) / here_)) ** 1.5
                    if c < best[k][j][0]:
                        best[k][j] = (c, way + [j] if ends[k - 1] and k < n else way)
    cost, way = best[n][-1]
    return [stops[j] for j in way] if cost < math.inf else None


def cut_lines(ffmpeg, file, lines, outs, seconds_of):
    """Cuts a recording of `lines` into a WAV for each, all equally loud together."""
    raw = subprocess.run([ffmpeg, "-v", "error", "-nostdin", "-i", str(file), "-ac", "1", "-ar", str(RATE), "-f", "s16le", "-"], capture_output=True).stdout
    pcm = array.array("h", raw[: len(raw) // 2 * 2])
    if len(pcm) < RATE // 5:
        raise ValueError("The recording is empty.")
    total = len(pcm) / RATE
    pauses, open_end = silences(ffmpeg, file)
    first = pauses[0][1] if pauses and pauses[0][0] < 0.05 else 0.0
    last = open_end if open_end is not None else pauses[-1][0] if pauses and pauses[-1][1] > total - 0.05 else total
    if len(lines) == 1:
        gaps = []
    else:
        gaps = between(lines, pauses, first, last, seconds_of)
        if gaps is None:
            raise ValueError("The lines run into each other in this recording.")
    edges = [first, *[t for g in gaps for t in g], last]
    # As loud as speech in a video is; the loudest moment stays below the top.
    loud = sorted(max(abs(x) for x in pcm[k : k + 4800]) for k in range(0, len(pcm) - 4800, 4800)) or [1]
    speech = [x for x in loud if x > loud[-1] * 0.15]
    gain = min(31000 / max(1, loud[-1]), 17000 / max(1, speech[len(speech) // 2]))
    for k, out in enumerate(outs):
        a, b = edges[2 * k], edges[2 * k + 1]
        # A little of the quiet around it, never of its neighbours.
        a = max(0.0 if not k else edges[2 * k - 1], a - 0.05)
        b = min(total if k == len(outs) - 1 else edges[2 * k + 2] - 0.03, b + 0.25)
        piece = array.array("h", (max(-32767, min(32767, round(x * gain))) for x in pcm[round(a * RATE) : round(b * RATE)]))
        fade = min(len(piece) // 4, RATE // 100)
        for n in range(fade):
            piece[n] = round(piece[n] * n / fade)
            piece[-1 - n] = round(piece[-1 - n] * n / fade)
        out.parent.mkdir(parents=True, exist_ok=True)
        tmp = out.with_name(out.name + ".part")
        with wave.open(str(tmp), "wb") as w:
            w.setparams((1, 2, RATE, 0, "NONE", ""))
            w.writeframes(piece.tobytes())
        os.replace(tmp, out)


# ---- A song as long as the video -----------------------------------------------------------------


def _listened(ffmpeg, file, first, beat):
    """What each beat of a song sounds like: how loud each note of the scale is, and the low and the
    whole of it."""
    rate, notes = 4000, [261.63 * 2 ** (k / 12) for k in range(12)]
    n = len(notes) + 2
    parts = [f"bandpass=f={f:.2f}:width_type=q:w=17" for f in notes] + ["lowpass=f=150", "anull"]
    graph = f"[0:a]aformat=channel_layouts=mono,asplit={n}" + "".join(f"[i{k}]" for k in range(n)) + ";"
    graph += ";".join(f"[i{k}]{p},aresample={rate},aformat=sample_fmts=s16:channel_layouts=mono[o{k}]" for k, p in enumerate(parts))
    graph += ";" + "".join(f"[o{k}]" for k in range(n)) + f"amerge=inputs={n}[a]"
    raw = subprocess.run([ffmpeg, "-v", "error", "-nostdin", "-i", str(file), "-filter_complex", graph, "-map", "[a]", "-f", "s16le", "-"], capture_output=True).stdout
    pcm = array.array("h", raw[: len(raw) // (2 * n) * (2 * n)])
    out, k = [], 0
    while True:
        a, b = round((first + k * beat) * rate), round((first + (k + 1) * beat) * rate)
        if b * n > len(pcm):
            return out
        loud = [math.sqrt(sum(x * x for x in pcm[a * n + c : b * n : n]) / (b - a)) for c in range(n)]
        most = max(loud[:12]) or 1
        # The notes compared with each other; the low and the whole in steps of loudness.
        out.append([x / most for x in loud[:12]] + [math.log2(max(1, x)) / 4 for x in loud[12:]])
        k += 1


def longer(heard, extra):
    """Where a song goes back to be `extra` beats longer: (the beat it goes back at, by how many
    beats, how many times), where what follows sounds most like what would have followed. None for a
    song too short for it."""
    usable, best = len(heard) - 16, None
    alike = lambda a, b: math.dist(heard[a], heard[b]) if 0 <= a < len(heard) and 0 <= b < len(heard) else 3
    for times in range(1, 60):
        least = max(16, math.ceil(extra / times / 8) * 8)
        # Longer than needed is fine: the music fades out with the video.
        for back in range(least, min(least + 64, int(usable * 0.7)) + 1, 8):
            for at in range(back + 4, usable + 1, 4):
                # A long way back a few times rather than a short one often.
                cost = sum(alike(at + k, at - back + k) for k in range(-8, 8)) / 16 * times + 0.05 * times + 0.002 * (back - least)
                if best is None or cost < best[0]:
                    best = (cost, at, back, times)
        if best and times >= best[3] + 2:
            break
    return best and best[1:]


def as_long(ffmpeg, file, out, song, seconds):
    """Writes `file` to `out`, at least `seconds` long: it goes back on a beat, so that the beat goes
    on. False when that cannot be done."""
    beat, first = 60 / song["bpm"], song["offset_ms"] / 1000
    where = longer(_listened(ffmpeg, file, first, beat), math.ceil((seconds - song["seconds"]) / beat))
    if not where:
        return False
    at, back, times = first + where[0] * beat, where[1] * beat, where[2]
    half, cut = 0.015, [(0.0, at)] + [(at - back, at)] * (times - 1) + [(at - back, None)]
    graph = f"[0:a]aresample=48000,asplit={len(cut)}" + "".join(f"[i{k}]" for k in range(len(cut))) + ";"
    for k, (a, b) in enumerate(cut):
        graph += f"[i{k}]atrim=start={max(0, a - (half if k else 0)):.5f}" + (f":end={b + half:.5f}" if b else "") + f",asetpts=PTS-STARTPTS[p{k}];"
    was = "p0"
    for k in range(1, len(cut)):
        graph += f"[{was}][p{k}]acrossfade=d={2 * half}:c1=qsin:c2=qsin[x{k}];"
        was = f"x{k}"
    out.parent.mkdir(parents=True, exist_ok=True)
    tmp = out.with_name("part-" + out.name)
    r = subprocess.run([ffmpeg, "-v", "error", "-nostdin", "-y", "-i", str(file), "-filter_complex", graph + f"[{was}]anull[a]", "-map", "[a]", "-c:a", "aac", "-b:a", "224k", str(tmp)], capture_output=True)
    if r.returncode or not tmp.is_file():
        return False
    os.replace(tmp, out)
    return True
