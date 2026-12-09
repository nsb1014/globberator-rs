#!/usr/bin/env python3
"""Generate the anatomy bench: deliberately varied builds that stress the
rig, motion and part code outside the dog-like examples.

    python3 bench/make.py [name...]   # writes bench/<name>/recipe.json
    bench/run.sh OUT [name...]        # check + render every build

Each build is a simple blockout, not a finished model. The point is
coverage (two to twenty legs, sprawl, bipeds, no legs, floating bodies,
appendage chains, thin features), so motion and process changes are judged
on more than one body plan. Keep the builds readable: a reviewer should be
able to name each animal from its side and front views.
"""
import json, math, os, sys

HERE = os.path.dirname(os.path.abspath(__file__))


def spine(rows):
    """rows: (z, y, w, h) from tail end to head end."""
    return [{"id": f"r{i}", "z": z, "y": y, "w": w, "h": h} for i, (z, y, w, h) in enumerate(rows)]


def rig(names_at):
    return {"spine": [{"name": n, "station": f"r{i}"} for n, i in names_at]}


def leg(uid, role, a, b, t, theta, depth, segs, radii, tip="paw", size=1.0, **kw):
    """tip: "paw" (paw_digitigrade), a prims preset (cap, hoof, foot, pad, claw, bird_foot) or None."""
    d = {"uid": uid, "role": role, "mount": {"bind": [f"r{a}", f"r{b}", t], "theta": theta, "depth": depth},
         "joints": ["upper", "lower", "pastern"][: len(segs)], "terminal": "paw",
         "segments": segs, "radii": radii, "rootBlend": radii[0] * 0.9}
    if "flip" in kw:
        d["tip"] = kw.pop("flip")
    if tip == "paw":
        d["tip"] = {"part": "paw_digitigrade", "params": {"size": size}, "forward": [0, 0, 1], "up": [0, 1, 0]}
    elif tip:
        d["tip"] = {"part": tip, "params": {"size": size}}
    d.update(kw)
    return d


def tail(a, b, segs, radii, theta=75, depth=0.6, uid="tail", **kw):
    d = {"uid": uid, "role": "tail", "mirror": False, "mount": {"bind": [f"r{a}", f"r{b}", 0.5], "theta": theta, "depth": depth},
         "terminal": "tip", "rootBlend": radii[0] * 0.6, "segments": segs, "radii": radii}
    d.update(kw)
    return d


def eye(r, offset, uid="eye"):
    return {"uid": uid, "part": "blob", "on": "head", "params": {"radii": [r, r, r * 0.8], "offset": offset, "blend": r * 0.3, "tone": 0.1}}


def head(st_a, st_b, radii, offset, eye_at, eye_r, snout=None, extra=()):
    parts = [{"uid": "head", "part": "blob", "mount": {"bind": [st_a, st_b, 1], "theta": 0, "depth": 0}, "bone": "head",
              "params": {"radii": radii, "offset": offset, "blend": min(radii) * 0.6}}]
    if snout:
        parts.append({"uid": "snout", "part": "blob", "on": "head", "mirror": False, "params": {"blend": min(snout["radii"]) * 0.8, **snout}})
    parts.append(eye(eye_r, eye_at))
    parts.extend(extra)
    return parts


def prims(uid, params, **kw):
    d = {"uid": uid, "part": "prims", "params": params}
    d.update(kw)
    return d


def recipe(name, notes, sp, rg, limbs, parts, clips=None, motion=None, voxel=0.008, measure=None):
    r = {"format": "globberator3js.recipe", "version": 1, "name": name, "notes": notes,
         "clay": {"voxel": voxel, "smoothing": 3, "weightFalloff": 0.012},
         "scale": {"measure": measure or ("withers" if any(l.get("role") == "foreleg" for l in limbs) else "height"), "meters": 1.0},
         "spine": sp, "rig": rg, "body": {"part": "spine_body", "params": {"samples": 64, "blend": 0.06}},
         "limbs": limbs, "parts": parts, "motion": {"fps": 30, **(motion or {})}}
    if clips:
        r["expectations"] = {"clips": clips}
    return r


B = {}

# Elephant: pillar legs (almost straight), pad feet, big ears, dynamic trunk chain.
B["elephant"] = recipe("Elephant", "Pillar legs (almost no knee bend), heavy slow gait, prehensile trunk as a dynamic chain.",
    spine([(-0.85, 1.7, 0.35, 0.42), (-0.7, 1.8, 0.5, 0.55), (-0.35, 1.9, 0.55, 0.62), (0.05, 1.95, 0.55, 0.62),
           (0.4, 1.95, 0.48, 0.58), (0.62, 2.0, 0.3, 0.35), (0.78, 2.15, 0.3, 0.33)]),
    rig([("pelvis", 1), ("spine1", 2), ("chest", 3), ("neck1", 5), ("head", 6)]),
    [leg("fore", "foreleg", 3, 4, 0.5, -60, 0.8, [[0, -0.6, 0.0], [0, -0.55, 0.02], [0, -0.2, 0.01]], [0.24, 0.2, 0.18, 0.17], tip="pad"),
     leg("hind", "hindleg", 0, 1, 0.7, -55, 0.75, [[0, -0.62, 0.04], [0, -0.55, -0.05], [0, -0.2, 0.0]], [0.26, 0.2, 0.18, 0.17], tip="pad"),
     tail(0, 1, [[0, -0.2, -0.08], [0, -0.25, -0.03], [0, -0.25, 0.0]], [0.05, 0.04, 0.03, 0.02], theta=70, depth=0.8)],
    head("r5", "r6", [0.3, 0.32, 0.32], [0, 0.05, 0.1], [0.22, 0.1, 0.3], 0.035,
         extra=[{"uid": "ear", "part": "blob", "on": "head", "params": {"radii": [0.3, 0.36, 0.05], "offset": [0.3, 0.02, -0.02], "yaw": 25, "blend": 0.1}},
                prims("trunk", {"offset": [0, -0.05, 0.36], "blend": 0.06,
                      "chain": [[0, 0, 0], [0, -0.25, 0.08], [0, -0.55, 0.1], [0, -0.85, 0.06], [0, -1.05, 0.0]],
                      "shapes": [{"type": "loft", "rings": [[0, 0, 0, 0.13, 0.13], [0, -0.25, 0.08, 0.1, 0.1], [0, -0.55, 0.1, 0.075, 0.075], [0, -0.85, 0.06, 0.055, 0.055], [0, -1.05, 0.0, 0.045, 0.045]]}],
                      "dynamics": {"freq": 1.5, "damping": 0.5, "maxDeg": 18}}, on="head", mirror=False)]),
    ["idle", "walk"], voxel=0.016)

# Lizard: sprawling legs (upper segment points sideways), long tail, flat head.
B["lizard"] = recipe("Lizard", "Sprawling posture: humerus/femur point sideways, body low, lateral spine wave.",
    spine([(-0.3, 0.12, 0.05, 0.04), (-0.22, 0.13, 0.075, 0.055), (-0.05, 0.135, 0.09, 0.06), (0.1, 0.135, 0.08, 0.055),
           (0.2, 0.14, 0.05, 0.045), (0.28, 0.15, 0.045, 0.04)]),
    rig([("pelvis", 1), ("spine1", 2), ("chest", 3), ("neck1", 4), ("head", 5)]),
    [leg("fore", "foreleg", 3, 3, 0.0, -20, 0.9, [[0.09, -0.01, 0.01], [0.01, -0.08, 0.02], [0.02, -0.03, 0.03]], [0.025, 0.02, 0.016, 0.012], tip="foot", size=0.8),
     leg("hind", "hindleg", 1, 1, 0.0, -20, 0.9, [[0.1, -0.01, 0.0], [0.01, -0.09, -0.02], [0.03, -0.03, 0.02]], [0.03, 0.022, 0.016, 0.012], tip="foot", size=0.9),
     tail(0, 1, [[0, -0.03, -0.1], [0, -0.03, -0.12], [0, -0.01, -0.12], [0, 0.0, -0.11], [0, 0.0, -0.09]], [0.04, 0.032, 0.025, 0.017, 0.01, 0.005], theta=0, depth=0)],
    head("r4", "r5", [0.045, 0.032, 0.06], [0, 0.0, 0.03], [0.032, 0.015, 0.05], 0.008,
         snout={"radii": [0.03, 0.02, 0.05], "offset": [0, -0.008, 0.07]}),
    ["idle", "walk", "run"])

# Beetle: six legs (fore, mid, hind), domed elytra over the abdomen, small head, antennae.
B["beetle"] = recipe("Beetle", "Hexapod: three leg pairs, alternating tripod gait, rigid shell.",
    spine([(-0.12, 0.06, 0.05, 0.035), (-0.08, 0.065, 0.065, 0.045), (0.0, 0.065, 0.065, 0.045), (0.05, 0.062, 0.042, 0.032),
           (0.085, 0.058, 0.03, 0.024), (0.11, 0.056, 0.024, 0.02)]),
    rig([("pelvis", 1), ("spine1", 2), ("chest", 3), ("neck1", 4), ("head", 5)]),
    [leg("fore", "foreleg", 3, 4, 0.3, -40, 0.9, [[0.035, 0.012, 0.03], [0.02, -0.05, 0.02], [0.01, -0.012, 0.01]], [0.006, 0.005, 0.004, 0.003], tip="claw"),
     leg("mid", "midleg", 2, 3, 0.4, -40, 0.9, [[0.045, 0.015, 0.0], [0.025, -0.06, 0.0], [0.01, -0.012, 0.0]], [0.006, 0.005, 0.004, 0.003], tip="claw"),
     leg("hind", "hindleg", 1, 2, 0.6, -40, 0.9, [[0.04, 0.012, -0.03], [0.02, -0.055, -0.03], [0.01, -0.012, -0.01]], [0.006, 0.005, 0.004, 0.003], tip="claw")],
    head("r4", "r5", [0.02, 0.016, 0.02], [0, 0.0, 0.008], [0.016, 0.005, 0.016], 0.004,
         extra=[prims("shell", {"offset": [0, 0.012, -0.03], "blend": 0.004,
                      "shapes": [{"type": "ellipsoid", "center": [0, 0, 0], "radii": [0.07, 0.045, 0.1]},
                                 {"type": "loft", "across": [1, 0, 0], "rings": [[0, 0.045, -0.09, 0.002, 0.002], [0, 0.047, 0.0, 0.002, 0.002], [0, 0.043, 0.07, 0.002, 0.002]], "subtract": True, "blend": 0.001}]},
                      mount={"bind": ["r1", "r2", 0.5], "theta": 90, "depth": 0}, bone="spine1", mirror=False),
                prims("antenna", {"offset": [0.01, 0.01, 0.015], "yaw": 25, "pitch": -40, "blend": 0.002,
                      "chain": [[0, 0, 0], [0, 0.02, 0], [0, 0.04, 0], [0, 0.06, 0]],
                      "shapes": [{"type": "cone", "a": [0, 0, 0], "b": [0, 0.06, 0], "r": [0.003, 0.002]}], "dynamics": {"freq": 6}}, on="head")]),
    ["idle", "walk", "run"], voxel=0.0015)

# Spider: eight legs from the cephalothorax, knees high, narrow waist to the abdomen.
spider_legs = []
for k, (t, yaw) in enumerate([(0.9, 55), (0.6, 20), (0.35, -20), (0.1, -55)]):
    c, s = math.cos(math.radians(yaw)), math.sin(math.radians(yaw))
    spider_legs.append(leg(f"leg{k}", "leg", 3, 4, t, -10, 0.85,
        [[0.06 * c, 0.05, 0.06 * s], [0.06 * c, -0.02, 0.06 * s], [0.03 * c, -0.075, 0.03 * s]], [0.006, 0.005, 0.004, 0.003], tip="claw"))
B["spider"] = recipe("Spider", "Octopod: legs radiate in a star, knees high above the body, alternating tetrapod gait.",
    spine([(-0.1, 0.07, 0.045, 0.04), (-0.06, 0.075, 0.055, 0.05), (-0.025, 0.065, 0.015, 0.014), (0.0, 0.06, 0.035, 0.024),
           (0.035, 0.06, 0.032, 0.022), (0.05, 0.058, 0.02, 0.016)]),
    rig([("pelvis", 1), ("spine1", 2), ("chest", 3), ("head", 5)]), spider_legs,
    [{"uid": "eye", "part": "blob", "mount": {"bind": ["r4", "r5", 0.5], "theta": 40, "depth": 0.8}, "bone": "head", "params": {"radii": [0.004, 0.004, 0.003], "blend": 0.001, "tone": 0.1}},
     {"uid": "fang", "part": "prims", "mount": {"bind": ["r5", "r5", 0], "theta": -60, "depth": 0.6}, "bone": "head", "params": {"blend": 0.002,
      "shapes": [{"type": "cone", "a": [0, 0, 0], "b": [0, -0.012, 0.006], "r": [0.004, 0.0018]}]}}],
    ["idle", "walk"], voxel=0.0015)

# Centipede: ten leg pairs along a long low segmented body; head with antennae and forcipules.
cl = [leg(f"l{k}", "leg", k + 1, k + 1, 0.0, -30, 0.9, [[0.022, -0.002, 0.0], [0.012, -0.016, 0.004], [0.004, -0.008, 0.004]],
          [0.0035, 0.003, 0.0025, 0.002], tip=None) for k in range(10)]
B["centipede"] = recipe("Centipede", "Ten leg pairs; legs swing in a travelling wave from tail to head; body undulates.",
    spine([(-0.16 + 0.03 * i, 0.02, 0.014 if i % 2 else 0.012, 0.008) for i in range(12)] + [(0.2, 0.021, 0.013, 0.009)]),
    rig([("pelvis", 1)] + [(f"spine{i}", i) for i in range(2, 12)] + [("head", 12)]), cl,
    [prims("antenna", {"offset": [0.006, 0.004, 0.008], "yaw": 30, "pitch": -70, "blend": 0.0015,
           "chain": [[0, 0, 0], [0, 0.015, 0], [0, 0.03, 0]], "shapes": [{"type": "cone", "a": [0, 0, 0], "b": [0, 0.03, 0], "r": [0.002, 0.0015]}],
           "dynamics": {"freq": 5}}, mount={"bind": ["r12", "r12", 0], "theta": 0, "depth": 0}, bone="head"),
     prims("forcipule", {"offset": [0.006, -0.004, 0.006], "yaw": -30, "blend": 0.0015,
           "shapes": [{"type": "cone", "a": [0, 0, 0], "b": [-0.004, -0.002, 0.012], "r": [0.0025, 0.0015]}]},
           mount={"bind": ["r12", "r12", 0], "theta": 0, "depth": 0}, bone="head")],
    ["idle", "walk"], voxel=0.0012, measure="length")

# Bird: biped on bird feet, folded wings as dynamic flat lofts, fanned tail.
B["bird"] = recipe("Bird", "Biped: two legs carry a horizontal body; wings folded; head bob when walking.",
    spine([(-0.12, 0.3, 0.045, 0.045), (-0.08, 0.31, 0.075, 0.08), (0.02, 0.33, 0.085, 0.09), (0.08, 0.37, 0.05, 0.055),
           (0.1, 0.42, 0.032, 0.032), (0.11, 0.45, 0.03, 0.03)]),
    rig([("pelvis", 1), ("spine1", 2), ("neck1", 3), ("neck2", 4), ("head", 5)]),
    [leg("leg", "hindleg", 1, 2, 0.5, -60, 0.6, [[0, -0.06, 0.05], [0, -0.08, -0.05], [0, -0.07, 0.02]], [0.03, 0.012, 0.008, 0.006], tip="bird_foot")],
    head("r4", "r5", [0.03, 0.03, 0.034], [0, 0.0, 0.01], [0.02, 0.008, 0.025], 0.005,
         snout={"radii": [0.009, 0.008, 0.026], "offset": [0, -0.004, 0.045], "tone": 0.3},
         extra=[prims("wing", {"offset": [0.07, 0.02, 0.02], "yaw": 6, "blend": 0.008,
                      "chain": [[0, 0, 0], [0, 0, -0.07], [0, 0, -0.14]],
                      "shapes": [{"type": "loft", "across": [0, 1, 0], "rings": [[0, 0, 0.0, 0.035, 0.012], [0.005, -0.005, -0.07, 0.04, 0.01], [0, -0.01, -0.14, 0.015, 0.005]]}],
                      "cap": "flap", "dynamics": {"freq": 3, "maxDeg": 8}}, mount={"bind": ["r2", "r2", 0], "theta": 0, "depth": 0}, bone="spine1"),
                prims("tailfan", {"offset": [0, 0.01, 0], "pitch": 8, "blend": 0.006,
                      "chain": [[0, 0, 0], [0, 0, -0.06], [0, 0, -0.11]],
                      "shapes": [{"type": "loft", "across": [1, 0, 0], "rings": [[0, 0, 0, 0.02, 0.008], [0, 0, -0.06, 0.035, 0.005], [0, 0, -0.11, 0.045, 0.004]]}],
                      "dynamics": {"freq": 3}}, mount={"bind": ["r0", "r0", 0], "theta": 0, "depth": 0}, bone="pelvis", mirror=False)]),
    ["idle", "walk", "run", "fly", "glide", "takeoff"], voxel=0.002, motion={"locomotion": "flight"})

# Kangaroo: big hindlegs with long feet, small arms, heavy tail.
B["kangaroo"] = recipe("Kangaroo", "Biped hopper: both hindlegs in phase, small forelimbs off the ground, heavy tail.",
    spine([(-0.25, 0.55, 0.13, 0.15), (-0.15, 0.62, 0.17, 0.2), (0.0, 0.75, 0.15, 0.17), (0.08, 0.9, 0.12, 0.13),
           (0.12, 1.02, 0.07, 0.07), (0.15, 1.1, 0.06, 0.07)]),
    rig([("pelvis", 1), ("spine1", 2), ("chest", 3), ("neck1", 4), ("head", 5)]),
    [leg("hind", "hindleg", 0, 1, 0.7, -40, 0.7, [[0, -0.22, 0.14], [0, -0.22, -0.16], [0, -0.06, 0.05]], [0.09, 0.06, 0.035, 0.028], tip="foot", size=1.4),
     {"uid": "arm", "role": "arm", "mount": {"bind": ["r3", "r3", 0], "theta": -30, "depth": 0.8}, "terminal": "hand",
      "segments": [[0.01, -0.1, 0.03], [0, -0.08, 0.05]], "radii": [0.03, 0.025, 0.018], "rootBlend": 0.02},
     tail(0, 1, [[0, -0.12, -0.15], [0, -0.1, -0.18], [0, -0.06, -0.2], [0, -0.03, -0.18]], [0.09, 0.075, 0.055, 0.035, 0.015], theta=-30, depth=0.6)],
    head("r4", "r5", [0.055, 0.06, 0.07], [0, 0.0, 0.03], [0.04, 0.02, 0.06], 0.01,
         snout={"radii": [0.035, 0.035, 0.07], "offset": [0, -0.02, 0.09]},
         extra=[prims("ear", {"offset": [0.03, 0.05, -0.02], "roll": -15, "blend": 0.015, "chain": [[0, 0, 0], [0, 0.05, 0], [0, 0.1, 0]],
                      "shapes": [{"type": "loft", "across": [1, 0, 0], "rings": [[0, 0, 0, 0.035, 0.01], [0, 0.05, 0, 0.03, 0.008], [0, 0.1, 0, 0.004, 0.004]]}], "dynamics": {}}, on="head")]),
    ["idle", "walk", "run", "hop"])

# Humanoid: upright biped, vertical spine, shoulders wider than hips, plantigrade feet.
B["humanoid"] = recipe("Humanoid", "Upright biped: vertical spine, plantigrade feet, counter-swinging arms.",
    spine([(0.0, 0.9, 0.13, 0.09), (0.0, 0.98, 0.16, 0.1), (0.0, 1.12, 0.13, 0.085), (0.0, 1.3, 0.17, 0.1),
           (0.0, 1.42, 0.17, 0.09), (0.0, 1.5, 0.05, 0.05), (0.01, 1.57, 0.05, 0.05)]),
    rig([("pelvis", 1), ("spine1", 2), ("chest", 3), ("neck1", 5), ("head", 6)]),
    [leg("leg", "hindleg", 0, 1, 0.5, -30, 0.7, [[0.0, -0.42, 0.02], [0.0, -0.4, -0.03], [0.0, -0.06, 0.0]], [0.075, 0.05, 0.04, 0.032], tip="foot", size=1.4),
     {"uid": "arm", "role": "arm", "mount": {"bind": ["r4", "r4", 0], "theta": 15, "depth": 1.1}, "terminal": "hand",
      "segments": [[0.05, -0.27, 0.0], [0.01, -0.25, 0.03], [0.0, -0.08, 0.01]], "radii": [0.045, 0.035, 0.03, 0.025], "rootBlend": 0.04}],
    head("r5", "r6", [0.075, 0.1, 0.09], [0, 0.07, 0.0], [0.03, 0.09, 0.075], 0.012,
         snout={"radii": [0.015, 0.02, 0.02], "offset": [0, 0.06, 0.09]}),
    ["idle", "walk", "run"], voxel=0.006)

# Fish: tapered body, vertical caudal fin and dorsal fin, pectoral fins; swims by body wave.
B["fish"] = recipe("Fish", "Swims by a travelling body wave ending in the caudal fin; pectoral fins scull; no ground.",
    spine([(-0.3, 0.5, 0.015, 0.04), (-0.22, 0.5, 0.03, 0.065), (-0.1, 0.5, 0.05, 0.1), (0.02, 0.5, 0.06, 0.11), (0.12, 0.5, 0.05, 0.085), (0.2, 0.5, 0.03, 0.05)]),
    rig([("pelvis", 1), ("spine1", 2), ("chest", 3), ("head", 5)]), [],
    [prims("caudal", {"blend": 0.008, "chain": [[0, 0, 0], [0, 0, -0.06], [0, 0, -0.12]],
           "shapes": [{"type": "loft", "across": [0, 1, 0], "rings": [[0, 0, 0, 0.035, 0.006], [0, 0, -0.06, 0.08, 0.005], [0, 0, -0.12, 0.13, 0.004]]}],
           "dynamics": {"freq": 2, "drag": 1.5}}, mount={"bind": ["r0", "r0", 0], "theta": 0, "depth": 0}, bone="pelvis", mirror=False),
     prims("pec", {"blend": 0.006, "yaw": -40, "roll": -20, "chain": [[0, 0, 0], [0.03, 0, -0.02], [0.06, 0, -0.04]],
           "shapes": [{"type": "loft", "across": [0, 0, 1], "rings": [[0, 0, 0, 0.025, 0.005], [0.03, 0, -0.02, 0.03, 0.004], [0.06, 0, -0.04, 0.015, 0.004]]}],
           "dynamics": {"freq": 3}}, mount={"bind": ["r3", "r4", 0.3], "theta": -40, "depth": 0.9}, bone="chest"),
     prims("dorsal", {"blend": 0.008, "shapes": [{"type": "loft", "across": [0, 0, 1], "rings": [[0, 0, 0, 0.1, 0.005], [0, 0.04, -0.03, 0.06, 0.004], [0, 0.07, -0.06, 0.01, 0.004]]}]},
           mount={"bind": ["r2", "r3", 0.5], "theta": 90, "depth": 0.85}, bone="chest", mirror=False),
     {"uid": "eye", "part": "blob", "mount": {"bind": ["r4", "r5", 0.6], "theta": 20, "depth": 0.85}, "bone": "head",
      "params": {"radii": [0.01, 0.012, 0.012], "blend": 0.003, "tone": 0.1}}],
    ["idle", "swim"], voxel=0.003, measure="length", motion={"locomotion": "axial_lateral"})

# Snake: limbless; the body must carry the motion.
B["snake"] = recipe("Snake", "Limbless: lateral undulation along the spine; no feet to plant.",
    spine([(-0.8 + 0.12 * i, 0.03, 0.012 + 0.018 * min(i, 10 - i) ** 0.4, 0.012 + 0.015 * min(i, 10 - i) ** 0.4) for i in range(11)]),
    rig([("pelvis", 1)] + [(f"spine{i}", i) for i in range(2, 10)] + [("head", 10)]), [],
    head("r9", "r10", [0.04, 0.026, 0.055], [0, 0.0, 0.03], [0.028, 0.012, 0.05], 0.007),
    ["idle", "crawl", "coil"], voxel=0.005, measure="length", motion={"locomotion": "crawl"})

# Jellyfish: domed bell (hollow underneath), eight trailing tentacles on dynamic chains.
tent = [prims(f"tent{k}", {"offset": [0.15 * math.cos(math.radians(k * 45)), -0.04, 0.15 * math.sin(math.radians(k * 45))], "blend": 0.02,
              "chain": [[0, 0, 0], [0, -0.15, 0], [0, -0.3, 0], [0, -0.45, 0]],
              "shapes": [{"type": "cone", "a": [0, 0, 0], "b": [0, -0.45, 0], "r": [0.015, 0.006]}],
              "dynamics": {"freq": 1.2, "damping": 0.3, "drag": 1.5, "maxDeg": 25}},
              mount={"bind": ["r1", "r1", 0], "theta": 0, "depth": 0}, bone="spine1", mirror=False) for k in range(8)]
B["jellyfish"] = recipe("Jellyfish", "No legs, floating: body pulse drives trailing tentacle chains.",
    spine([(-0.03, 0.9, 0.03, 0.03), (0.0, 0.92, 0.04, 0.04), (0.03, 0.94, 0.03, 0.03)]),
    rig([("pelvis", 0), ("spine1", 1), ("head", 2)]), [],
    [prims("bell", {"blend": 0.02, "shapes": [{"type": "ellipsoid", "center": [0, 0.02, 0], "radii": [0.2, 0.14, 0.2]},
                                             {"type": "ellipsoid", "center": [0, -0.06, 0], "radii": [0.17, 0.11, 0.17], "subtract": True}]},
           mount={"bind": ["r1", "r1", 0], "theta": 0, "depth": 0}, bone="spine1", mirror=False)] + tent,
    ["idle", "bell_pulse"], voxel=0.006, motion={"locomotion": "pulse"})


# Walrus: heavy low body on fore flippers. The flipper is the limb: upper arm
# and forearm sit inside the body wall, and a broad flat blade on the wrist
# bone plants palm-down; the hind flippers trail as flat blades. Stock
# strides read as walking on flippers, so the land gait is authored.
def blade(start, mid, tip, width, thick, bone=None):
    shape = {"type": "loft", "across": [1, 0, 0], "rings": [[*start, width * 0.6, thick], [*mid, width * 0.95, thick * 0.65], [*tip, width, thick * 0.35]]}
    if bone is not None:
        shape["bone"] = bone
    return shape
B["walrus"] = recipe("Walrus", "Pinniped: levers its weight over broad fore flippers with an authored gallumph; paddles in water.",
    spine([(-0.8, 0.26, 0.16, 0.15), (-0.6, 0.31, 0.28, 0.24), (-0.25, 0.38, 0.38, 0.31), (0.15, 0.41, 0.4, 0.33),
           (0.45, 0.40, 0.33, 0.29), (0.65, 0.39, 0.2, 0.19), (0.8, 0.38, 0.15, 0.15)]),
    rig([("pelvis", 1), ("spine1", 2), ("chest", 3), ("neck1", 5), ("head", 6)]),
    [{"uid": "fore", "role": "foreleg", "motionCap": "paddle", "mount": {"bind": ["r4", "r4", 0], "theta": -55, "depth": 0.62},
      "joints": ["upper", "lower"], "terminal": "wrist", "segments": [[0.07, -0.1, 0.02], [0.06, -0.08, 0.06]], "radii": [0.08, 0.07, 0.06],
      "rootBlend": 0.06, "stance": "plantigrade",
      "shapes": [{"type": "loft", "across": [1, 0, 0], "rings": [[0, 0, 0, 0.085, 0.08], [0.07, -0.1, 0.02, 0.075, 0.07], [0.13, -0.18, 0.08, 0.07, 0.05]]},
                 blade([0.13, -0.185, 0.08], [0.19, -0.2, 0.2], [0.26, -0.205, 0.33], 0.13, 0.04, bone=2)]},
     {"uid": "hindflip", "role": "flipper", "mount": {"bind": ["r0", "r1", 0.6], "theta": -25, "depth": 0.7}, "terminal": "tip",
      "segments": [[0.05, -0.05, -0.1], [0.03, -0.02, -0.1]], "radii": [0.08, 0.06, 0.05], "rootBlend": 0.05,
      "shapes": [{"type": "loft", "across": [1, 0, 0], "rings": [[0, 0, 0, 0.08, 0.07], [0.05, -0.05, -0.1, 0.07, 0.05], [0.08, -0.07, -0.2, 0.06, 0.035]]},
                 blade([0.08, -0.07, -0.2], [0.12, -0.08, -0.31], [0.17, -0.085, -0.42], 0.15, 0.035, bone=2)],
      "dynamics": {"freq": 1.5, "maxDeg": 12}}],
    head("r5", "r6", [0.14, 0.13, 0.15], [0, 0.0, 0.05], [0.11, 0.06, 0.12], 0.018,
         snout={"radii": [0.15, 0.1, 0.1], "offset": [0, -0.04, 0.16]},
         extra=[prims("tusk", {"offset": [0.06, -0.1, 0.2], "blend": 0.01, "shapes": [{"type": "cone", "a": [0, 0, 0], "b": [0.01, -0.3, 0.04], "r": [0.025, 0.008]}]}, on="head"),
                {"uid": "whiskers", "part": "whiskers", "on": "head", "offset": [0.0, -0.05, 0.25], "span": 0.6, "params": {}}]),
    ["idle", "gallumph", "swim", "bark"], voxel=0.012,
    motion={"locomotion": "paddling", "include": ["idle", "walk", "gallumph", "swim", "bark"], "clips": {
        "gallumph": {"base": "walk", "style": {"offsets": {"fore": 0.0}, "duty": {"walk": 0.6}, "stride": 0.8, "lift": 0.5, "frequency": 0.7, "bob": 1.5},
                     "overlay": {"spine_arch": [[0, 0], [0.3, 18], [0.6, -5], [1, 0]], "body_pitch": [[0, 0], [0.3, -6], [0.65, 4], [1, 0]]}},
        "bark": {"tracks": {"head_pitch": [[0, 0], [0.4, -28], [1.1, -32], [1.6, 0]],
                            "spine_arch": [[0, 0], [0.4, -8], [1.2, -8], [1.6, 0]], "body_lift": [[0, 0], [0.4, 0.05], [1.2, 0.05], [1.6, 0]]}, "length": 1.6}}})

if __name__ == "__main__":
    only = sys.argv[1:]
    for name, r in B.items():
        if only and name not in only:
            continue
        os.makedirs(os.path.join(HERE, name), exist_ok=True)
        with open(os.path.join(HERE, name, "recipe.json"), "w") as f:
            json.dump(r, f, indent=1)
        print(name)
