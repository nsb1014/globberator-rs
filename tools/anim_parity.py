#!/usr/bin/env python3
"""Compare the Rust animator with the original Python animator (globberator).

    python3 tools/anim_parity.py PY_GLOBBERATOR_DIR RECIPE.json CLIP [CLIP...]

Needs the standalone `mathutils` package (pip install mathutils); no Blender.
Rust exports its rig in the Python dict schema and its posed bone transforms
per frame (`globberator describe --motion RECIPE --debug-clip CLIP`); the
Python Animator runs the same steps on the same rig and the worst position
and rotation differences are printed per clip.
"""
import json, math, os, subprocess, sys

HERE = os.path.dirname(os.path.abspath(__file__))
BIN = os.path.join(HERE, "..", "target", "release", "globberator")


def run_python(rig, clip, frames, fps=30.0):
    from globberator.animator import Animator, GROUND_CLIPS, IDLE_LOOP, ACTIONS, FREE_CLIPS
    an = Animator(rig)
    n = len(frames) - 1
    if clip in GROUND_CLIPS:
        an.play(clip)
        cyc = an.cycle_length() if an.legs or clip == "crawl" else 1.0 / max(an._slither_rate(), 0.05)
        dt = cyc / n
        for _ in range(n * 3):
            an.step(dt)
    elif clip == "idle":
        an.play("idle"); an.advance_to(IDLE_LOOP); dt = IDLE_LOOP / n
    elif clip in FREE_CLIPS:
        an.play(clip); dt = an.cycle_length() / n
    else:
        an.play("idle"); an.advance_to(IDLE_LOOP); an.play(clip); dt = ACTIONS[clip]["length"] / n
    out = []
    for f in range(n + 1):
        out.append([[*(g.b[r][c] for r in range(3) for c in range(3)), *g.o] for g in an.G])
        if f < n:
            an.step(dt)
    return out


def compare(a, b):
    worst_p, worst_r, where = 0.0, 0.0, None
    for f, (fa, fb) in enumerate(zip(a, b)):
        for i, (x, y) in enumerate(zip(fa, fb)):
            dp = math.dist(x[9:], y[9:])
            dr = max(abs(u - v) for u, v in zip(x[:9], y[:9]))
            if dp > worst_p:
                worst_p, where = dp, (f, i)
            worst_r = max(worst_r, dr)
    return worst_p, worst_r, where


def main():
    py, recipe, clips = sys.argv[1], sys.argv[2], sys.argv[3:]
    sys.path.insert(0, py)
    for clip in clips:
        data = json.loads(subprocess.check_output([BIN, "describe", "--motion", recipe, "--debug-clip", clip]))
        rig, rust = data["rig"], data["frames"]
        python = run_python(rig, clip, rust)
        p, r, where = compare(rust, python)
        name = rig["names"][where[1]] if where else "-"
        print(f"{clip}: worst position {p:.2e} (frame {where[0] if where else '-'}, bone {name}), worst basis entry {r:.2e}")


if __name__ == "__main__":
    main()
