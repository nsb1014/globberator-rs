#!/usr/bin/env python3
"""Export globberator's part library (the Blender-side sculpt builders) as
geometry data for the Rust part generator.

    pip install mathutils numpy scipy
    python3 tools/export_parts.py PY_GLOBBERATOR_DIR [part_id...]

Writes library/parts_geometry/ID.json.gz. Each part is built without Blender
(the builders only need mathutils, numpy and scipy). Every builder emits the
same primitive topology for any continuous control value, the property the
Python library already used for shape keys, so a part is stored as closed
primitive meshes at the default controls (size 1) plus, per control, the
vertex offsets at its minimum and maximum. Integer controls and the few
controls that switch topology at an end of their range get their own variants.
The Rust generator interpolates the offsets piecewise linearly, scales by
size, mounts the part and turns each primitive into clay.
"""
import base64, gzip, itertools, json, math, os, sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "library", "parts_geometry")


def b64(a):
    return base64.b64encode(np.ascontiguousarray(a).tobytes()).decode()


def build(part, params):
    """Primitive meshes of a built part: [(piece, slot, negative, verts Nx3, tris Mx3)], pivots, piece finishes."""
    ctx = part.build(params, seated=False)
    prims, finishes = [], {}
    for name, piece in ctx.pieces.items():
        finishes[name] = {"finish": piece.finish, "voxel": piece.voxel, "slot_finish": dict(piece.slot_finish)}
        for pr in piece.prims:
            tris = [(f[0], f[k], f[k + 1]) for f in pr.f for k in range(1, len(f) - 1)]
            prims.append((name, pr.slot, bool(pr.negative), np.array([tuple(v) for v in pr.v], float), np.array(tris, np.int64)))
    pivots = {k: list(v) for k, v in ctx.pivots.items()}
    return prims, pivots, finishes


def signature(prims):
    return [(p[0], p[1], p[2], len(p[3]), len(p[4])) for p in prims]


def export(part):
    params = {k: list(v) for k, v in part.params.items()}
    defaults = part.defaults()
    defaults["size"] = 1.0
    base_prims, _, _ = build(part, defaults)
    base_sig = signature(base_prims)
    # Integer controls are discrete only if they really change topology
    # (many are whole-degree angles that bend the same mesh).
    discrete = []
    for k in sorted(part.discrete):
        lo, hi, df = params[k]
        probes = sorted({int(lo), int(hi), int(round((lo + hi) / 2))} - {int(df)})
        if any(signature(build(part, {**defaults, k: v})[0]) != base_sig for v in probes):
            discrete.append(k)
    continuous = [k for k in params if k != "size" and k not in discrete]
    # Controls that change topology at an end of their range are switches there.
    switches = {}
    for k in continuous:
        lo, hi, _ = params[k]
        for end, v in (("min", lo), ("max", hi)):
            q = dict(defaults); q[k] = v
            if signature(build(part, q)[0]) != base_sig:
                switches.setdefault(k, []).append(end)
    # Variant assignments: every discrete combination (capped), plus each switch end.
    def sampled(k):
        lo, hi, df = (int(x) for x in params[k])
        vals = list(range(lo, hi + 1))
        if len(vals) > 8:  # representative counts; the generator snaps to the nearest
            vals = sorted({lo, hi, df} | {int(round(lo + (hi - lo) * i / 7)) for i in range(8)})
        return vals
    ranges = {k: sampled(k) for k in discrete}
    combos = list(itertools.product(*[ranges[k] for k in discrete])) if discrete else [()]
    if len(combos) > 24:  # vary one integer control at a time around the defaults
        combos = [tuple(defaults[k] for k in discrete)]
        for i, k in enumerate(discrete):
            for v in ranges[k]:
                c = [defaults[d] for d in discrete]; c[i] = v
                if tuple(c) not in combos: combos.append(tuple(c))
    assignments = [dict(zip(discrete, c)) for c in combos]
    for k, ends in switches.items():
        for end in ends:
            a = {d: defaults[d] for d in discrete}
            a[k] = params[k][0] if end == "min" else params[k][1]
            assignments.append(a)
    variants = []
    scale_max = 1e-9
    built = []
    for a in assignments:
        q = dict(defaults); q.update(a)
        prims, pivots, finishes = build(part, q)
        sig = signature(prims)
        deltas = {}
        for k in continuous:
            if k in a:
                continue
            lo, hi, _ = params[k]
            for end, v in (("min", lo), ("max", hi)):
                if k in switches and end in switches[k]:
                    continue
                if abs(v - q[k]) < 1e-12:
                    continue
                r = dict(q); r[k] = v
                other = build(part, r)[0]
                if signature(other) != sig:
                    continue
                d = [o[3] - p[3] for o, p in zip(other, prims)]
                if max((np.abs(x).max() if len(x) else 0.0) for x in d) > 1e-9:
                    deltas[(k, end, v)] = d
        built.append((a, prims, pivots, finishes, deltas))
        for p in prims:
            if len(p[3]): scale_max = max(scale_max, np.abs(p[3]).max())
        for d in deltas.values():
            for x in d:
                if len(x): scale_max = max(scale_max, np.abs(x).max())
    unit = scale_max / 32000.0
    q16 = lambda x: np.clip(np.round(x / unit), -32767, 32767).astype("<i2")
    for a, prims, pivots, finishes, deltas in built:
        out = []
        for i, (piece, slot, neg, v, t) in enumerate(prims):
            item = {"piece": piece, "slot": slot, "negative": neg, "n": int(len(v)),
                    "verts": b64(q16(v)), "tris": b64(t.astype("<u2" if len(v) < 65536 else "<u4")), "wide": len(v) >= 65536, "offsets": {}}
            for (k, end, value), d in deltas.items():
                if len(d[i]) and np.abs(d[i]).max() > 1e-9:
                    item["offsets"].setdefault(k, {})[end] = b64(q16(d[i]))
            out.append(item)
        variants.append({"assign": a, "prims": out, "pivots": pivots, "finishes": finishes,
                         "offset_ends": {k: {end: value for (kk, end, value) in deltas if kk == k} for k in {kk for (kk, _, _) in deltas}}})
    mount = part.mount
    return {
        "id": part.id, "category": part.category, "attach": part.attach, "orient": part.orient, "cap": part.cap,
        "mirror": part.mirror, "hint": part.hint, "symmetry": part.symmetry, "host": part.host, "root_inset": part.root_inset,
        "params": params, "discrete": discrete, "switches": switches,
        "bones": [{"name": b["name"], "pivot": list(b["pivot"]), "axis": list(b["axis"]), "angle": b["angle"]} for b in part.bones],
        "mount": mount, "surface_mount": part.surface_mount, "socket": part.socket,
        "preset": part.preset if isinstance(part.preset, (dict, list, type(None))) else None,
        "unit": unit, "variants": variants,
    }


def main():
    sys.path.insert(0, HERE)
    import pyshim  # noqa: F401  (mathutils.bvhtree stand-in)
    sys.path.insert(0, sys.argv[1])
    from globberator import catalog
    only = set(sys.argv[2:])
    os.makedirs(OUT, exist_ok=True)
    total = 0
    for part in catalog.PARTS:
        if only and part.id not in only:
            continue
        data = export(part)
        raw = json.dumps(data, separators=(",", ":"), default=lambda o: list(o) if hasattr(o, "__iter__") else float(o)).encode()
        path = os.path.join(OUT, part.id + ".json.gz")
        with open(path, "wb") as f:
            f.write(gzip.compress(raw, 9, mtime=0))
        total += os.path.getsize(path)
        print(part.id, len(data["variants"]), "variants", os.path.getsize(path) // 1024, "KiB", flush=True)
    print("total", total // 1024, "KiB")


if __name__ == "__main__":
    main()
