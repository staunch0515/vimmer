#!/usr/bin/env python3
"""The baseline `vimmer breakdown` was measured against: ffmpeg's own scene-change score.

    python3 scripts/breakdown/ffmpeg_baseline.py NAME=VIDEO,TRUTH ...

For every frame ffmpeg's `select` filter computes `scene` (0..1); a frame above a threshold is a
boundary (consecutive frames above it count once). Scored like eval_breakdown.py: a cut within 2
frames, a transition anywhere within it (2 frames slack). Prints found / missed / false per
threshold, over all videos given.
"""
import json
import re
import subprocess
import sys

THRESHOLDS = [0.05, 0.1, 0.2, 0.3, 0.4]


def scores(video):
    out = subprocess.run(["ffmpeg", "-hide_banner", "-nostats", "-i", video, "-an", "-vf",
                          "select='gte(scene,0)',metadata=print:key=lavfi.scene_score", "-f", "null", "-"],
                         capture_output=True, text=True).stderr
    vals = [float(v) for v in re.findall(r"lavfi\.scene_score=([0-9.]+)", out)]
    return [0.0] + vals  # ffmpeg gives no score for the first frame


def main():
    data = []
    for a in sys.argv[1:]:
        name, rest = a.split("=", 1)
        video, truth = rest.split(",")
        data.append((name, scores(video), json.load(open(truth))))
    print(f"{'threshold':>9} {'truth':>6} {'found':>6} {'missed':>7} {'false':>6}   cuts found  transitions found")
    for t in THRESHOLDS:
        tot = dict(truth=0, found=0, missed=0, false=0, cuts=0, cuts_found=0, grad=0, grad_found=0)
        for name, sc, truth in data:
            dets = []
            for i, v in enumerate(sc):
                if v > t and not (dets and dets[-1][1] == i - 1):
                    dets.append([i, i])
                elif v > t:
                    dets[-1][1] = i
            used = [False] * len(dets)
            for b in truth["boundaries"]:
                s, e, k = b["start_frame"], b["end_frame"], b["kind"]
                grad = k != "cut"
                tot["truth"] += 1
                tot["grad" if grad else "cuts"] += 1
                hit = None
                for j, (a0, a1) in enumerate(dets):
                    if used[j]:
                        continue
                    if (a0 <= e + 2 and a1 + 2 >= s) if grad else abs(a0 - s) <= 2:
                        hit = j
                        break
                if hit is None:
                    tot["missed"] += 1
                else:
                    used[hit] = True
                    tot["found"] += 1
                    tot["grad_found" if grad else "cuts_found"] += 1
            tot["false"] += used.count(False)
        print(f"{t:>9} {tot['truth']:>6} {tot['found']:>6} {tot['missed']:>7} {tot['false']:>6}   "
              f"{tot['cuts_found']:>4}/{tot['cuts']:<6} {tot['grad_found']:>4}/{tot['grad']}")


if __name__ == "__main__":
    main()
