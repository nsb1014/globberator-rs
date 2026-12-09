"""Run globberator's Blender-free part code outside Blender: the standalone
`mathutils` package lacks `mathutils.bvhtree`; provide the one call the part
builders use (an upward ray cast onto a polygon surface)."""
import sys, types
import numpy as np
import mathutils
from mathutils import Vector


class BVHTree:
    def __init__(self, verts, faces):
        self.tris = []
        for f in faces:
            for k in range(1, len(f) - 1):
                self.tris.append((np.array(verts[f[0]], float), np.array(verts[f[k]], float), np.array(verts[f[k + 1]], float)))

    @classmethod
    def FromPolygons(cls, verts, faces, **kw):
        return cls([tuple(v) for v in verts], faces)

    def ray_cast(self, origin, direction, distance=1e30):
        o, d = np.array(origin, float), np.array(direction, float)
        best = None
        for a, b, c in self.tris:  # Moller-Trumbore
            e1, e2 = b - a, c - a
            p = np.cross(d, e2); det = e1 @ p
            if abs(det) < 1e-12: continue
            inv = 1 / det; s = o - a; u = (s @ p) * inv
            if u < 0 or u > 1: continue
            q = np.cross(s, e1); v = (d @ q) * inv
            if v < 0 or u + v > 1: continue
            t = (e2 @ q) * inv
            if 0 <= t <= distance and (best is None or t < best[0]):
                best = (t, np.cross(e1, e2))
        if best is None:
            return None, None, None, None
        t, n = best
        return Vector(o + t * d), Vector(n / np.linalg.norm(n)), 0, t


mod = types.ModuleType("mathutils.bvhtree")
mod.BVHTree = BVHTree
sys.modules["mathutils.bvhtree"] = mod
