//! Signed distance to a closed triangle mesh, precomputed on a local grid:
//! exact distances within a narrow band of the surface, sign from ray parity
//! along x rows, clamped beyond the band, trilinear between cells. Used for
//! library parts, whose sculpted primitives arrive as closed polygon meshes.
use crate::prim::{CustomSdf, Prim};
use gb_core::math::*;
use std::sync::Arc;

fn point_triangle(p: V3, a: V3, b: V3, c: V3) -> f64 {
    // Ericson, Real-Time Collision Detection 5.1.5.
    let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
    let (d1, d2) = (dot(ab, ap), dot(ac, ap));
    if d1 <= 0.0 && d2 <= 0.0 { return len(ap); }
    let bp = sub(p, b);
    let (d3, d4) = (dot(ab, bp), dot(ac, bp));
    if d3 >= 0.0 && d4 <= d3 { return len(bp); }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 { let v = d1 / (d1 - d3); return len(sub(p, add(a, scale(ab, v)))); }
    let cp = sub(p, c);
    let (d5, d6) = (dot(ab, cp), dot(ac, cp));
    if d6 >= 0.0 && d5 <= d6 { return len(cp); }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 { let w = d2 / (d2 - d6); return len(sub(p, add(a, scale(ac, w)))); }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return len(sub(p, add(b, scale(sub(c, b), w))));
    }
    let denom = 1.0 / (va + vb + vc);
    let (v, w) = (vb * denom, vc * denom);
    len(sub(p, add(a, add(scale(ab, v), scale(ac, w)))))
}

/// A clay primitive for a closed mesh. `cell` is the grid spacing (use the
/// clay voxel or finer); `band` cells around the surface hold exact distances.
pub fn mesh_prim(verts: &[V3], tris: &[[u32; 3]], cell: f64) -> Option<Prim> {
    if verts.is_empty() || tris.is_empty() { return None; }
    let band = 3.0;
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for v in verts { for k in 0..3 { lo[k] = lo[k].min(v[k]); hi[k] = hi[k].max(v[k]); } }
    let pad = (band + 1.0) * cell;
    let origin = [lo[0] - pad, lo[1] - pad, lo[2] - pad];
    let dims: [usize; 3] = [0, 1, 2].map(|k| (((hi[k] - lo[k]) + 2.0 * pad) / cell).ceil() as usize + 1);
    let (nx, ny, nz) = (dims[0], dims[1], dims[2]);
    if nx * ny * nz > 60_000_000 { return None; }
    let idx = move |i: usize, j: usize, k: usize| (k * ny + j) * nx + i;
    let far = band * cell;
    let mut dist = vec![far as f32; nx * ny * nz];
    let pos = |i: usize, j: usize, k: usize| [origin[0] + i as f64 * cell, origin[1] + j as f64 * cell, origin[2] + k as f64 * cell];
    // Exact distance within the band, triangle by triangle.
    for t in tris {
        let (a, b, c) = (verts[t[0] as usize], verts[t[1] as usize], verts[t[2] as usize]);
        let tl: [usize; 3] = [0, 1, 2].map(|k| (((a[k].min(b[k]).min(c[k]) - far - origin[k]) / cell).floor().max(0.0)) as usize);
        let th: [usize; 3] = [0, 1, 2].map(|k| ((((a[k].max(b[k]).max(c[k]) + far - origin[k]) / cell).ceil()) as usize).min(dims[k] - 1));
        for k in tl[2]..=th[2] { for j in tl[1]..=th[1] { for i in tl[0]..=th[0] {
            let d = point_triangle(pos(i, j, k), a, b, c) as f32;
            let e = &mut dist[idx(i, j, k)];
            if d < *e { *e = d; }
        } } }
    }
    // Sign by parity of crossings along +x for every (y, z) row.
    let mut inside = vec![false; nx * ny * nz];
    let mut crossings: Vec<Vec<f64>> = vec![vec![]; ny * nz];
    for t in tris {
        let (a, b, c) = (verts[t[0] as usize], verts[t[1] as usize], verts[t[2] as usize]);
        let (ymin, ymax) = (a[1].min(b[1]).min(c[1]), a[1].max(b[1]).max(c[1]));
        let (zmin, zmax) = (a[2].min(b[2]).min(c[2]), a[2].max(b[2]).max(c[2]));
        let j0 = (((ymin - origin[1]) / cell).ceil().max(0.0)) as usize;
        let j1 = (((ymax - origin[1]) / cell).floor()) as isize;
        let k0 = (((zmin - origin[2]) / cell).ceil().max(0.0)) as usize;
        let k1 = (((zmax - origin[2]) / cell).floor()) as isize;
        if j1 < 0 || k1 < 0 { continue; }
        for k in k0..=(k1 as usize).min(nz - 1) { for j in j0..=(j1 as usize).min(ny - 1) {
            // Row point (y, z), nudged off exact edges.
            let (y, z) = (origin[1] + j as f64 * cell + 1.234e-7 * cell, origin[2] + k as f64 * cell + 2.345e-7 * cell);
            let (e1, e2) = ([b[1] - a[1], b[2] - a[2]], [c[1] - a[1], c[2] - a[2]]);
            let det = e1[0] * e2[1] - e1[1] * e2[0];
            if det.abs() < 1e-30 { continue; }
            let (py, pz) = (y - a[1], z - a[2]);
            let u = (py * e2[1] - pz * e2[0]) / det;
            let v = (e1[0] * pz - e1[1] * py) / det;
            if u < 0.0 || v < 0.0 || u + v > 1.0 { continue; }
            crossings[k * ny + j].push(a[0] + u * (b[0] - a[0]) + v * (c[0] - a[0]));
        } }
    }
    for k in 0..nz { for j in 0..ny {
        let xs = &mut crossings[k * ny + j];
        if xs.len() < 2 { continue; }
        xs.sort_by(|p, q| p.partial_cmp(q).unwrap());
        for pair in xs.chunks_exact(2) {
            let i0 = (((pair[0] - origin[0]) / cell).ceil().max(0.0)) as usize;
            let i1 = (((pair[1] - origin[0]) / cell).floor()) as isize;
            if i1 < 0 { continue; }
            for i in i0..=(i1 as usize).min(nx - 1) { inside[idx(i, j, k)] = true; }
        }
    } }
    for (d, &ins) in dist.iter_mut().zip(&inside) { if ins { *d = -*d; } }
    let dist = Arc::new(dist);
    let sdf: CustomSdf = Arc::new(move |p: V3| {
        let f = [(p[0] - origin[0]) / cell, (p[1] - origin[1]) / cell, (p[2] - origin[2]) / cell];
        // Outside the grid: distance to the box plus the band.
        let mut out = 0f64;
        for k in 0..3 { let m = (dims[k] - 1) as f64; if f[k] < 0.0 { out += (-f[k]).powi(2) } else if f[k] > m { out += (f[k] - m).powi(2) } }
        if out > 0.0 { return far + out.sqrt() * cell; }
        let i = [0, 1, 2].map(|k| (f[k].floor() as usize).min(dims[k] - 2));
        let t = [0, 1, 2].map(|k| f[k] - i[k] as f64);
        let g = |a: usize, b: usize, c: usize| dist[idx(i[0] + a, i[1] + b, i[2] + c)] as f64;
        let l = |a: f64, b: f64, s: f64| a + (b - a) * s;
        l(l(l(g(0, 0, 0), g(1, 0, 0), t[0]), l(g(0, 1, 0), g(1, 1, 0), t[0]), t[1]),
          l(l(g(0, 0, 1), g(1, 0, 1), t[0]), l(g(0, 1, 1), g(1, 1, 1), t[0]), t[1]), t[2])
    });
    Some(Prim::custom(sdf, lo, hi))
}
