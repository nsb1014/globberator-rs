//! Deterministic single-page UV atlas. Grow connected normal-cone charts,
//! flatten with a two-pin least-squares conformal solve, and pack their padded
//! column profiles. UV splitting only duplicates indices; it never moves a
//! skinned vertex or interpolates its attributes.
use anyhow::{bail, ensure, Result};
use std::collections::HashMap;

pub(crate) struct Unwrap {
    pub xref: Vec<u32>,
    pub uvs: Vec<f32>,
    pub indices: Vec<u32>,
    pub width: u32,
    pub height: u32,
    pub charts: usize,
}

type V3 = [f64; 3];
type V2 = [f64; 2];
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn mul(a: V3, k: f64) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn unit(a: V3) -> V3 {
    let n = dot(a, a).sqrt();
    if n > 0. {
        mul(a, 1. / n)
    } else {
        [0., 0., 1.]
    }
}
fn orient(a: V2, b: V2, c: V2) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}
fn dist2(a: V2, b: V2) -> f64 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)
}
#[derive(Clone)]
struct Face {
    ids: [u32; 3],
    n: V3,
    area2: f64,
    nb: [usize; 3],
    region: u16,
}
const NONE: usize = usize::MAX;
struct Chart {
    faces: Vec<usize>,
    ids: Vec<u32>,
    tris: Vec<[usize; 3]>,
    uv: Vec<V2>,
    area: f64,
    edges: Vec<[usize; 2]>,
    extent: V2,
}

fn make_faces(pos: &[V3], indices: &[u32], regions: Option<&[u16]>) -> Vec<Face> {
    // Inconsistent windings and non-manifold edges are cuts, not neighbours.
    let mut edges = HashMap::<(u32, u32), (usize, usize, usize)>::new();
    let mut faces = Vec::with_capacity(indices.len() / 3);
    for (f, t) in indices.chunks_exact(3).enumerate() {
        let ids = [t[0], t[1], t[2]];
        let [a, b, c] = ids.map(|v| pos[v as usize]);
        let n = cross(sub(b, a), sub(c, a));
        let region = regions.map_or(0, |r| {
            let [a, b, c] = ids.map(|i| r[i as usize]);
            if b == c {
                b
            } else {
                a
            }
        });
        faces.push(Face {
            ids,
            n: unit(n),
            area2: dot(n, n).sqrt(),
            nb: [NONE; 3],
            region,
        });
        for k in 0..3 {
            let a = ids[k];
            let b = ids[(k + 1) % 3];
            let e = edges.entry((a.min(b), a.max(b))).or_insert((f, k, 0));
            e.2 += 1;
        }
    }
    for f in 0..faces.len() {
        for k in 0..3 {
            let a = faces[f].ids[k];
            let b = faces[f].ids[(k + 1) % 3];
            let &(g, j, count) = &edges[&(a.min(b), a.max(b))];
            if count == 2 && g != f && faces[g].ids[j] == b {
                faces[f].nb[k] = g;
                faces[g].nb[j] = f;
            }
        }
    }
    faces
}

fn grow(faces: &[Face]) -> Vec<(Vec<usize>, V3)> {
    let cap = 512;
    let mut order: Vec<_> = (0..faces.len()).collect();
    order.sort_unstable_by(|&i, &j| faces[j].area2.total_cmp(&faces[i].area2).then(i.cmp(&j)));
    let mut taken: Vec<_> = faces.iter().map(|f| f.area2 == 0.).collect();
    let mut groups = vec![];
    for seed in order {
        if taken[seed] {
            continue;
        }
        let axis = faces[seed].n;
        let region = faces[seed].region;
        let mut group = vec![seed];
        taken[seed] = true;
        let mut at = 0;
        while at < group.len() {
            let f = group[at];
            at += 1;
            for &g in &faces[f].nb {
                if g == NONE || taken[g] || group.len() >= cap {
                    continue;
                }
                // Soft bone-region cue: a change only cuts when accompanied by
                // curvature. Coplanar triangles are not cut at weight changes.
                let cone = if faces[g].region == region {
                    0.50
                } else {
                    0.68
                };
                if dot(axis, faces[g].n) >= cone && dot(faces[f].n, faces[g].n) > 0.25 {
                    taken[g] = true;
                    group.push(g);
                }
            }
        }
        groups.push((group, axis));
    }

    // Tiny islands left by adjoining region fronts can often be absorbed
    // across their longest shared boundary without violating the normal cone.
    let mut label = vec![NONE; faces.len()];
    for (i, (fs, _)) in groups.iter().enumerate() {
        for &f in fs {
            label[f] = i;
        }
    }
    let mut small: Vec<_> = (0..groups.len()).collect();
    small.sort_unstable_by_key(|&i| (groups[i].0.len(), i));
    for i in small {
        if groups[i].0.is_empty() || groups[i].0.len() > 96 {
            continue;
        }
        let mut near = std::collections::BTreeMap::new();
        for &f in &groups[i].0 {
            for &g in &faces[f].nb {
                if g != NONE && label[g] != NONE && label[g] != i {
                    *near.entry(label[g]).or_insert(0usize) += 1;
                }
            }
        }
        let dst = near
            .into_iter()
            .filter(|&(j, _)| {
                groups[j].0.len() >= groups[i].0.len()
                    && groups[i]
                        .0
                        .iter()
                        .all(|&f| dot(groups[j].1, faces[f].n) > 0.20)
            })
            .max_by_key(|&(j, n)| (n, groups[j].0.len(), std::cmp::Reverse(j)));
        if let Some((j, _)) = dst {
            let old = std::mem::take(&mut groups[i].0);
            for &f in &old {
                label[f] = j;
            }
            groups[j].0.extend(old);
        }
    }
    groups.retain(|(fs, _)| !fs.is_empty());
    groups
}

struct Eq {
    i: [usize; 3],
    a: [f64; 3],
    b: [f64; 3],
}
/// Solve the weighted Cauchy-Riemann least-squares problem with two pinned
/// vertices. The planar projection supplies both the initial guess and a
/// bounded-distortion alternative if the iterative solve folds a chart.
fn conformal(pos: &[V3], tris: &[[usize; 3]], initial: &[V2]) -> Vec<V2> {
    if tris.len() < 2 {
        return initial.to_vec();
    }
    let n = pos.len();
    let far = |start: usize| {
        (0..n)
            .max_by(|&i, &j| {
                dist2(initial[start], initial[i]).total_cmp(&dist2(initial[start], initial[j]))
            })
            .unwrap()
    };
    let a = far(0);
    let b = far(a);
    let mut eq = Vec::with_capacity(tris.len());
    let mut diag = vec![0.; n];
    for &ids in tris {
        let [p, q, r] = ids.map(|i| pos[i]);
        let edge = sub(q, p);
        let len = dot(edge, edge).sqrt();
        let v = sub(r, p);
        let area = dot(cross(edge, v), cross(edge, v)).sqrt();
        if area == 0. || len == 0. {
            continue;
        }
        let c = dot(edge, v) / len;
        let d = area / len;
        let scale = area.sqrt().recip();
        let ax = [(c - len) * scale, -c * scale, len * scale];
        let by = [d * scale, -d * scale, 0.];
        for k in 0..3 {
            diag[ids[k]] += ax[k] * ax[k] + by[k] * by[k];
        }
        eq.push(Eq {
            i: ids,
            a: ax,
            b: by,
        });
    }
    let apply = |v: &[V2], out: &mut [V2]| {
        out.fill([0.; 2]);
        for e in &eq {
            let (mut x, mut y) = (0., 0.);
            for k in 0..3 {
                let p = v[e.i[k]];
                x += e.a[k] * p[0] - e.b[k] * p[1];
                y += e.b[k] * p[0] + e.a[k] * p[1];
            }
            for k in 0..3 {
                let p = &mut out[e.i[k]];
                p[0] += e.a[k] * x + e.b[k] * y;
                p[1] += e.a[k] * y - e.b[k] * x;
            }
        }
        out[a] = [0.; 2];
        out[b] = [0.; 2];
    };
    let mut x = initial.to_vec();
    let mut r = vec![[0.; 2]; n];
    apply(&x, &mut r);
    let mut p = vec![[0.; 2]; n];
    let mut ap = p.clone();
    let mut rz = 0.;
    for i in 0..n {
        for j in 0..2 {
            r[i][j] = -r[i][j];
            p[i][j] = r[i][j] / diag[i].max(1e-30);
            rz += p[i][j] * r[i][j]
        }
    }
    let stop = (rz * 1e-10).max(1e-28);
    for _ in 0..72 {
        if rz <= stop {
            break;
        }
        apply(&p, &mut ap);
        let pap: f64 = (0..n)
            .map(|i| p[i][0] * ap[i][0] + p[i][1] * ap[i][1])
            .sum();
        if pap <= 1e-30 {
            break;
        }
        let alpha = rz / pap;
        let mut next = 0.;
        for i in 0..n {
            for j in 0..2 {
                x[i][j] += alpha * p[i][j];
                r[i][j] -= alpha * ap[i][j];
                next += r[i][j] * r[i][j] / diag[i].max(1e-30);
            }
        }
        let beta = next / rz;
        for i in 0..n {
            for j in 0..2 {
                p[i][j] = r[i][j] / diag[i].max(1e-30) + beta * p[i][j];
            }
        }
        rz = next;
    }
    x
}

fn valid(pos: &[V3], tris: &[[usize; 3]], uv: &[V2]) -> bool {
    if uv.iter().flatten().any(|v| !v.is_finite()) {
        return false;
    }
    let mut boxes = Vec::with_capacity(tris.len());
    let mut max_stretch: f64 = 0.;
    let mut min_stretch = f64::INFINITY;
    for (f, &ids) in tris.iter().enumerate() {
        let t = ids.map(|i| uv[i]);
        let [p, q, r] = ids.map(|i| pos[i]);
        let e = sub(q, p);
        let v = sub(r, p);
        let c = cross(e, v);
        let area = dot(c, c).sqrt();
        if area == 0. {
            continue;
        }
        let det = orient(t[0], t[1], t[2]);
        if det <= 0. {
            return false;
        }
        // Principal stretches from trace(J'J) and det(J). A sheared sliver
        // is rejected even when its signed area looks reasonable.
        let g = dot(e, e);
        let h = dot(v, v);
        let j = dot(e, v);
        let u = [t[1][0] - t[0][0], t[1][1] - t[0][1]];
        let w = [t[2][0] - t[0][0], t[2][1] - t[0][1]];
        let tr = (h * (u[0] * u[0] + u[1] * u[1]) + g * (w[0] * w[0] + w[1] * w[1])
            - 2. * j * (u[0] * w[0] + u[1] * w[1]))
            / (area * area);
        let vol = det / area;
        let big = (0.5 * (tr + (tr * tr - 4. * vol * vol).max(0.).sqrt()))
            .max(0.)
            .sqrt();
        if !big.is_finite() || big * big > 4.5 * vol {
            return false;
        }
        max_stretch = max_stretch.max(big);
        min_stretch = min_stretch.min(vol / big);
        let lo = t
            .iter()
            .fold([f64::INFINITY; 2], |a, b| [a[0].min(b[0]), a[1].min(b[1])]);
        let hi = t.iter().fold([f64::NEG_INFINITY; 2], |a, b| {
            [a[0].max(b[0]), a[1].max(b[1])]
        });
        boxes.push((lo, hi, f));
    }
    if max_stretch > 5.0 * min_stretch {
        return false;
    }
    boxes.sort_unstable_by(|a, b| a.0[0].total_cmp(&b.0[0]).then(a.2.cmp(&b.2)));
    for (i, &(lo, hi, f)) in boxes.iter().enumerate() {
        let a = tris[f].map(|i| uv[i]);
        for &(l, h, g) in &boxes[i + 1..] {
            if l[0] >= hi[0] {
                break;
            }
            if l[1] >= hi[1] || h[1] <= lo[1] {
                continue;
            }
            if (0..3).any(|k| {
                (0..3).any(|j| {
                    tris[f][k] == tris[g][(j + 1) % 3] && tris[f][(k + 1) % 3] == tris[g][j]
                })
            }) {
                continue;
            }
            let b = tris[g].map(|i| uv[i]);
            let separated = |x: [V2; 3], y: [V2; 3]| {
                (0..3).any(|k| {
                    let eps = orient(x[0], x[1], x[2]) * 1e-11;
                    y.iter().all(|&p| orient(x[k], x[(k + 1) % 3], p) <= eps)
                })
            };
            if !separated(a, b) && !separated(b, a) {
                return false;
            }
        }
    }
    true
}

fn chart(
    pos: &[V3],
    faces: &[Face],
    mut fs: Vec<usize>,
    axis: V3,
    budget: f64,
    out: &mut Vec<Chart>,
) {
    let mut map = HashMap::new();
    let mut ids = vec![];
    let mut tris = vec![];
    for &f in &fs {
        tris.push(faces[f].ids.map(|id| {
            *map.entry(id).or_insert_with(|| {
                ids.push(id);
                ids.len() - 1
            })
        }));
    }
    let pts: Vec<_> = ids.iter().map(|&id| pos[id as usize]).collect();
    let x = unit(cross(
        if axis[0].abs() < 0.75 {
            [1., 0., 0.]
        } else {
            [0., 1., 0.]
        },
        axis,
    ));
    let y = cross(axis, x);
    let original: Vec<_> = pts
        .iter()
        .map(|&p| {
            let d = sub(p, pts[0]);
            [dot(d, x), dot(d, y)]
        })
        .collect();
    let mut uv = conformal(&pts, &tris, &original);
    if !valid(&pts, &tris, &uv) {
        uv = original;
        if fs.len() > 1 && !valid(&pts, &tris, &uv) {
            // A connected normal cone can still wind around itself. Split by
            // topology, not random triangle order; recurse on smaller pieces.
            let cut = fs.split_off(fs.len() / 2);
            chart(pos, faces, fs, axis, budget, out);
            chart(pos, faces, cut, axis, budget, out);
            return;
        }
    }
    let area: f64 = fs.iter().map(|&f| faces[f].area2 * 0.5).sum();
    let projected: f64 = tris
        .iter()
        .map(|t| orient(uv[t[0]], uv[t[1]], uv[t[2]]).abs() * 0.5)
        .sum();
    let scale = if projected > 0. {
        (area / projected).sqrt()
    } else {
        1.
    };
    // Pick a small bounding rectangle before profile packing (in-plane turns
    // only; reflection would invert tangent-space parity).
    let mut best = (f64::INFINITY, 0., 1., [0.; 2], [0.; 2]);
    for i in 0..16 {
        let (s, c) = (i as f64 * std::f64::consts::FRAC_PI_2 / 16.).sin_cos();
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        for &[u, v] in &uv {
            let p = [c * u - s * v, s * u + c * v];
            for k in 0..2 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        let extent = [hi[0] - lo[0], hi[1] - lo[1]];
        let cost = extent[0] * extent[1];
        if cost < best.0 {
            best = (cost, s, c, lo, extent);
        }
    }
    let (_, s, c, lo, e) = best;
    for p in &mut uv {
        let [u, v] = *p;
        *p = [
            (c * u - s * v - lo[0]) * scale,
            (s * u + c * v - lo[1]) * scale,
        ]
    }

    // Split charts whose footprint or span would strand space in a square atlas.
    let long = e[0].max(e[1]) * scale;
    let footprint = e[0] * e[1] * scale * scale;
    if fs.len() > 12 && (long > budget || (area < 0.41 * footprint && long > 0.3 * budget)) {
        let k = if e[0] > e[1] { 0 } else { 1 };
        let mut cent: Vec<_> = fs
            .iter()
            .zip(&tris)
            .map(|(&id, t)| (id, (uv[t[0]][k] + uv[t[1]][k] + uv[t[2]][k]) / 3.))
            .collect();
        cent.sort_unstable_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        let mid = (cent[0].1 + cent.last().unwrap().1) * 0.5;
        let split = cent
            .partition_point(|&(_, v)| v <= mid)
            .clamp(1, cent.len() - 1);
        for sub in [&cent[..split], &cent[split..]] {
            let mut left: std::collections::BTreeSet<_> = sub.iter().map(|v| v.0).collect();
            while let Some(first) = left.pop_first() {
                let mut group = vec![first];
                let mut at = 0;
                while at < group.len() {
                    let f = group[at];
                    at += 1;
                    for &g in &faces[f].nb {
                        if left.remove(&g) {
                            group.push(g);
                        }
                    }
                }
                chart(pos, faces, group, axis, budget, out);
            }
        }
        return;
    }
    let mut edge_count = HashMap::new();
    for t in &tris {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            *edge_count.entry((a.min(b), a.max(b))).or_insert(0usize) += 1;
        }
    }
    let mut edges: Vec<[usize; 2]> = edge_count
        .into_iter()
        .filter(|(_, n)| *n == 1)
        .map(|((a, b), _)| [a, b])
        .collect();
    edges.sort_unstable();
    if edges.is_empty() {
        edges.extend(
            tris.iter()
                .flat_map(|&t| [[t[0], t[1]], [t[1], t[2]], [t[2], t[0]]]),
        );
    }
    out.push(Chart {
        ids,
        uv,
        faces: fs,
        tris,
        area,
        edges,
        extent: [e[0] * scale, e[1] * scale],
    });
}

fn turn(p: V2, e: V2, k: usize) -> V2 {
    match k {
        0 => p,
        1 => [e[1] - p[1], p[0]],
        2 => [e[0] - p[0], e[1] - p[1]],
        _ => [p[1], e[0] - p[0]],
    }
}
struct Profile {
    cols: Vec<(u16, u16)>,
    h: usize,
}
fn profile(c: &Chart, k: usize, scale: f64, pad: f64, side: usize) -> Option<Profile> {
    let w = (c.extent[k % 2] * scale + 2. * pad).ceil().max(1.) as usize;
    let h = (c.extent[1 - k % 2] * scale + 2. * pad).ceil().max(1.) as usize;
    if w > side || h > side {
        return None;
    }

    let mut col = vec![(u16::MAX, 0_u16); w];
    for &[a, b] in &c.edges {
        let point = |i: usize| {
            let p = turn(c.uv[i], c.extent, k);
            [p[0] * scale + pad, p[1] * scale + pad]
        };
        let mut a = point(a);
        let mut b = point(b);
        if a[0] > b[0] {
            std::mem::swap(&mut a, &mut b)
        }
        let x0 = ((a[0] - pad).floor() as usize).min(w - 1);
        let x1 = ((b[0] + pad).ceil() as usize).clamp(x0 + 1, w);
        let slope = if b[0] > a[0] {
            (b[1] - a[1]) / (b[0] - a[0])
        } else {
            0.
        };
        for x in x0..x1 {
            let v = if a[0] == b[0] {
                [a[1], b[1]]
            } else {
                let l = (x as f64 - pad).clamp(a[0], b[0]);
                let r = (x as f64 + 1. + pad).clamp(a[0], b[0]);
                [a[1] + (l - a[0]) * slope, a[1] + (r - a[0]) * slope]
            };
            let y0 = ((v[0].min(v[1]) - pad).floor() as usize).min(h - 1);
            let y1 = ((v[0].max(v[1]) + pad).ceil() as usize).clamp(y0 + 1, h);
            col[x].0 = col[x].0.min(y0 as u16);
            col[x].1 = col[x].1.max(y1 as u16);
        }
    }
    Some(Profile { cols: col, h })
}
#[derive(Clone, Copy, Default)]
struct Place {
    x: usize,
    y: usize,
    r: usize,
}
fn pack(
    charts: &[Chart],
    order: &[usize],
    scale: f64,
    pad: f64,
    side: usize,
) -> Option<Vec<Place>> {
    // For each column and row, store the end of the last occupied span at
    // or below that row. One lookup tests a whole interval, including holes
    // beneath previously placed charts. A collision gives the next y to try.
    let mut below = vec![0u16; side * side];
    let mut result = vec![Place::default(); charts.len()];
    for &i in order {
        let chart = &charts[i];
        let mut score = (usize::MAX, usize::MAX, usize::MAX, usize::MAX);
        let mut win = Place::default();
        let mut profiles = Vec::with_capacity(4);
        for k in 0..4 {
            let p = profile(chart, k, scale, pad, side)?;
            let w = p.cols.len();
            let mut sequence: Vec<_> = p
                .cols
                .iter()
                .enumerate()
                .filter(|(_, b)| b.0 != u16::MAX)
                .map(|(x, &(b, t))| (x, b as usize, t as usize))
                .collect();
            sequence.sort_unstable_by_key(|&(x, b, t)| (std::cmp::Reverse(t - b), x));
            for x in 0..=side - w {
                let ylimit = side.min(score.0);
                let mut y = 0;
                'find: while y + p.h <= ylimit {
                    let mut gap = 0;
                    for &(cx, b, t) in &sequence {
                        let end = below[(x + cx) * side + y + t - 1] as usize;
                        if end > y + b {
                            y = end - b;
                            continue 'find;
                        }
                        gap += y + b - end;
                    }
                    let cost = (y + p.h, gap, x, k);
                    if cost < score {
                        score = cost;
                        win = Place { x, y, r: k };
                    }
                    break;
                }
            }
            profiles.push(p);
        }
        if score.0 == usize::MAX {
            return None;
        }
        for (dx, &(b, t)) in profiles[win.r].cols.iter().enumerate() {
            if b == u16::MAX {
                continue;
            }
            let (l, h) = (win.y + b as usize, win.y + t as usize);
            let col = &mut below[(win.x + dx) * side..(win.x + dx + 1) * side];
            col[l..h].fill(h as u16);
            for v in &mut col[h..] {
                if *v as usize > l {
                    break;
                }
                *v = h as u16;
            }
        }
        result[i] = win;
    }
    Some(result)
}

pub(crate) fn unwrap(
    positions: &[f32],
    normals: &[f32],
    indices: &[u32],
    resolution: u32,
    padding: u32,
    regions: Option<&[u16]>,
) -> Result<Unwrap> {
    ensure!(
        resolution > 0
            && padding < resolution
            && positions.len() % 3 == 0
            && normals.len() == positions.len(),
        "invalid UV unwrap dimensions or vertex attributes"
    );
    let n = positions.len() / 3;
    ensure!(
        !indices.is_empty() && indices.len() % 3 == 0 && indices.iter().all(|&i| (i as usize) < n),
        "invalid UV unwrap triangle indices"
    );
    ensure!(
        positions.iter().all(|v| v.is_finite()) && regions.map_or(true, |r| r.len() == n),
        "invalid UV unwrap input"
    );
    let pos: Vec<_> = positions
        .chunks_exact(3)
        .map(|p| [p[0] as f64, p[1] as f64, p[2] as f64])
        .collect();
    let faces = make_faces(&pos, indices, regions);
    let mut charts = vec![];
    let span = faces.iter().map(|f| f.area2 * 0.5).sum::<f64>().sqrt() * 0.42;
    for (fs, n) in grow(&faces) {
        chart(&pos, &faces, fs, n, span, &mut charts)
    }
    let mut order: Vec<_> = (0..charts.len()).collect();
    order.sort_unstable_by(|&i, &j| {
        let h = |i: usize| charts[i].extent[0].max(charts[i].extent[1]);
        h(j).total_cmp(&h(i))
            .then(charts[j].area.total_cmp(&charts[i].area))
            .then(i.cmp(&j))
    });
    let side = resolution.min(512) as usize;
    let pad = (padding as f64).max(0.5) * side as f64 / resolution as f64;
    let area = charts.iter().map(|c| c.area).sum::<f64>();
    ensure!(
        area > 0. && area.is_finite(),
        "UV input has no positive-area faces"
    );
    let mut lo = 0.;
    let mut hi = side as f64 / area.sqrt();
    let mut answer = None;
    for _ in 0..12 {
        let scale = (lo + hi) * 0.5;
        if let Some(p) = pack(&charts, &order, scale, pad, side) {
            lo = scale;
            answer = Some(p)
        } else {
            hi = scale
        }
    }
    let Some(places) = answer else {
        bail!(
            "cannot pack {} UV charts with {} px padding in a {} px atlas",
            charts.len(),
            padding,
            resolution
        )
    };
    let mut u = Unwrap {
        xref: vec![],
        uvs: vec![],
        indices: vec![0; indices.len()],
        width: resolution,
        height: resolution,
        charts: charts.len(),
    };
    for (c, p) in charts.into_iter().zip(places) {
        let start = u.xref.len() as u32;
        u.xref.extend(c.ids);
        for v in c.uv {
            let [x, y] = turn(v, c.extent, p.r);
            u.uvs.extend([
                ((p.x as f64 + pad + x * lo) / side as f64) as f32,
                ((p.y as f64 + pad + y * lo) / side as f64) as f32,
            ]);
        }
        for (f, t) in c.faces.into_iter().zip(c.tris) {
            u.indices[3 * f..3 * f + 3].copy_from_slice(&t.map(|v| start + v as u32));
        }
    }
    // Zero-area input triangles consume no texels. Keep their corner-to-source
    // map intact rather than treating collinear geometry as a long, thin chart.
    for (f, face) in faces
        .iter()
        .enumerate()
        .filter(|(_, face)| face.area2 == 0.)
    {
        let point = [u.uvs[0], u.uvs[1]];
        for (k, &v) in face.ids.iter().enumerate() {
            u.indices[f * 3 + k] = u32::try_from(u.xref.len())?;
            u.xref.push(v);
            u.uvs.extend(point);
        }
    }
    Ok(u)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn uv(a: &Unwrap, i: u32) -> V2 {
        [
            a.uvs[i as usize * 2] as f64,
            a.uvs[i as usize * 2 + 1] as f64,
        ]
    }
    fn map_back(a: &Unwrap) -> Vec<u32> {
        a.indices.iter().map(|&i| a.xref[i as usize]).collect()
    }

    #[test]
    fn flat_quad_packs_as_one_island_and_preserves_corner_identity() {
        let p = [0., 0., 0., 1., 0., 0., 1., 1., 0., 0., 1., 0.];
        let t = [0, 1, 2, 0, 2, 3];
        let run = || unwrap(&p, &p, &t, 128, 3, Some(&[1, 1, 2, 2])).unwrap();
        let a = run();
        let b = run();
        assert_eq!(a.charts, 1);
        assert_eq!(map_back(&a), t);
        assert_eq!(a.uvs, b.uvs);
        assert_eq!(a.indices, b.indices);
        assert_eq!(a.xref, b.xref);
        let area: f64 = a
            .indices
            .chunks_exact(3)
            .map(|t| orient(uv(&a, t[0]), uv(&a, t[1]), uv(&a, t[2])) * 0.5)
            .sum();
        assert!(area > 0.85);
        assert!(a.uvs.iter().all(|v| *v >= 3. / 128. && *v <= 125. / 128.));
    }
    fn point_segment(p: V2, a: V2, b: V2) -> f64 {
        let u = [b[0] - a[0], b[1] - a[1]];
        let s = (((p[0] - a[0]) * u[0] + (p[1] - a[1]) * u[1]) / dist2(a, b)).clamp(0., 1.);
        dist2(p, [a[0] + s * u[0], a[1] + s * u[1]]).sqrt()
    }
    #[test]
    fn closed_cube_keeps_six_disjoint_padded_islands() {
        let p = [
            0., 0., 0., 1., 0., 0., 1., 1., 0., 0., 1., 0., 0., 0., 1., 1., 0., 1., 1., 1., 1., 0.,
            1., 1.,
        ];
        let faces = [
            [0, 3, 2, 1],
            [4, 5, 6, 7],
            [0, 1, 5, 4],
            [1, 2, 6, 5],
            [2, 3, 7, 6],
            [3, 0, 4, 7],
        ];
        let t = faces
            .iter()
            .flat_map(|&[a, b, c, d]| [a, b, c, a, c, d])
            .collect::<Vec<_>>();
        let m = unwrap(&p, &p, &t, 128, 3, None).unwrap();
        assert_eq!(m.charts, 6);
        assert_eq!(map_back(&m), t);
        assert_eq!(m.xref.len(), 24, "four UV records per square face");
        let mut outlines = vec![];
        for idx in m.indices.chunks_exact(6) {
            outlines.push([idx[0], idx[1], idx[2], idx[5]].map(|i| uv(&m, i)));
        }
        for (i, one) in outlines.iter().enumerate() {
            for two in &outlines[i + 1..] {
                // Convex faces; disjointness plus 6 pixels of edge clearance,
                // including when one island is rotated or sits below another.
                let separated = |a: &[V2; 4], b: &[V2; 4]| {
                    (0..4).any(|k| b.iter().all(|&p| orient(a[k], a[(k + 1) % 4], p) <= 0.))
                };
                assert!(separated(one, two) || separated(two, one));
                for (a, b) in [(one, two), (two, one)] {
                    for &p in a {
                        for k in 0..4 {
                            assert!(point_segment(p, b[k], b[(k + 1) % 4]) * 128. > 5.999);
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn refuses_impossible_padding_and_bad_input_without_partial_atlas() {
        let p = [0., 0., 0., 1., 0., 0., 0., 1., 0.];
        assert!(unwrap(&p, &p, &[0, 1, 2], 8, 4, None).is_err());
        assert!(unwrap(&p, &p, &[0, 1, 1000], 128, 2, None).is_err());
        assert!(unwrap(&p, &p, &[0, 1, 1], 128, 2, None).is_err());
        let a = unwrap(&p, &p, &[0, 1, 2, 0, 1, 1], 128, 2, None).unwrap();
        assert_eq!(map_back(&a), [0, 1, 2, 0, 1, 1]);
        let i = &a.indices[3..];
        assert_eq!(uv(&a, i[0]), uv(&a, i[1]));
        assert_eq!(uv(&a, i[1]), uv(&a, i[2]));
    }
    #[test]
    fn overlapping_same_winding_faces_and_flipped_uvs_are_not_valid() {
        let p = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0.25, 0.75, 0.]];
        let uv = p.map(|p| [p[0], p[1]]);
        assert!(!valid(&p, &[[0, 1, 2], [0, 1, 3]], &uv));
        let mut folded = uv;
        folded[2][1] = -1.;
        assert!(!valid(&p, &[[0, 1, 2]], &folded));
    }
}
