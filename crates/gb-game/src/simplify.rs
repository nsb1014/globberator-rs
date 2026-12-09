//! Endpoint-only quadric edge collapse. Per-corner source indices survive even
//! when two wedges of a UV seam are collapsed in lockstep. Disjoint one-ring
//! batches keep adjacency immutable while checking each proposed collapse.

type V = [f64; 3];
fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: V) -> V {
    let n = dot(a, a).sqrt();
    if n > 0.0 {
        a.map(|v| v / n)
    } else {
        [0.; 3]
    }
}
fn triple(a: &[f32], i: usize) -> V {
    [a[i * 3] as f64, a[i * 3 + 1] as f64, a[i * 3 + 2] as f64]
}
fn next(c: u32) -> u32 {
    if c % 3 == 2 {
        c - 2
    } else {
        c + 1
    }
}
fn prev(c: u32) -> u32 {
    if c % 3 == 0 {
        c + 2
    } else {
        c - 1
    }
}

#[derive(Clone, Copy, Default)]
struct Quad([f64; 10]);
impl Quad {
    fn plane(&mut self, n: V, p: V, weight: f64) {
        let [x, y, z] = n;
        let w = -dot(n, p);
        let terms = [
            x * x,
            x * y,
            x * z,
            x * w,
            y * y,
            y * z,
            y * w,
            z * z,
            z * w,
            w * w,
        ];
        for (v, t) in self.0.iter_mut().zip(terms) {
            *v += weight * t;
        }
    }
    fn add(&mut self, q: Self) {
        for (v, t) in self.0.iter_mut().zip(q.0) {
            *v += t;
        }
    }
    fn eval(&self, p: V) -> f64 {
        let [x, y, z] = p;
        let [a, b, c, d, e, f, g, h, i, j] = self.0;
        (x * (a * x + 2.0 * (b * y + c * z + d))
            + y * (e * y + 2.0 * (f * z + g))
            + z * (h * z + 2.0 * i)
            + j)
            .max(0.0)
    }
}
#[derive(Clone, Copy)]
struct Edge {
    a: u32,
    b: u32,
    c: u32,
    d: Option<u32>,
    border: bool,
}
struct Round {
    off: Vec<usize>,
    corners: Vec<u32>,
    wedge_degree: Vec<u32>,
    edges: Vec<Edge>,
    border_degree: Vec<u8>,
    nonmanifold: Vec<bool>,
}
impl Round {
    fn fan(&self, v: u32) -> &[u32] {
        &self.corners[self.off[v as usize]..self.off[v as usize + 1]]
    }
    fn build(ix: &[u32], weld: &[u32]) -> Self {
        let n = weld.len();
        let mut off = vec![0; n + 1];
        let mut wedge_degree = vec![0; n];
        let mut table = Vec::with_capacity(ix.len());
        for (c, &i) in ix.iter().enumerate() {
            let a = weld[i as usize];
            let b = weld[ix[next(c as u32) as usize] as usize];
            off[a as usize + 1] += 1;
            wedge_degree[i as usize] += 1;
            table.push(((a.min(b) as u64) << 32 | a.max(b) as u64, c as u32));
        }
        for i in 1..off.len() {
            off[i] += off[i - 1];
        }
        let mut cursor = off.clone();
        let mut corners = vec![0; ix.len()];
        for (c, &i) in ix.iter().enumerate() {
            let j = &mut cursor[weld[i as usize] as usize];
            corners[*j] = c as u32;
            *j += 1;
        }
        table.sort_unstable();
        let mut edges = Vec::with_capacity(table.len() / 2);
        let mut border_degree = vec![0u8; n];
        let mut nonmanifold = vec![false; n];
        let mut i = 0;
        while i < table.len() {
            let (key, c) = table[i];
            let a = (key >> 32) as u32;
            let b = key as u32;
            let mut j = i + 1;
            while j < table.len() && table[j].0 == key {
                j += 1;
            }
            let d = if j - i == 2 {
                Some(table[i + 1].1)
            } else {
                None
            };
            if j - i > 2
                || d.is_some_and(|d| weld[ix[c as usize] as usize] == weld[ix[d as usize] as usize])
            {
                nonmanifold[a as usize] = true;
                nonmanifold[b as usize] = true;
            } else {
                let border = d.is_none_or(|d| {
                    ix[c as usize] != ix[next(d) as usize] || ix[next(c) as usize] != ix[d as usize]
                });
                if border {
                    for v in [a, b] {
                        let k = &mut border_degree[v as usize];
                        *k = k.saturating_add(1);
                    }
                }
                edges.push(Edge { a, b, c, d, border });
            }
            i = j;
        }
        Self {
            off,
            corners,
            wedge_degree,
            edges,
            border_degree,
            nonmanifold,
        }
    }
}
#[derive(Clone, Copy)]
struct Choice {
    cost: f32,
    rev: bool,
    e: usize,
}
#[derive(Clone, Copy)]
struct Map {
    src: [u32; 2],
    dst: [u32; 2],
}
impl Map {
    fn get(self, i: u32) -> Option<u32> {
        if i == self.src[0] {
            Some(self.dst[0])
        } else if i == self.src[1] {
            Some(self.dst[1])
        } else {
            None
        }
    }
}
fn legal_src(r: &Round, e: Edge, src: u32) -> bool {
    let d = r.border_degree[src as usize];
    d == 0 || d == 2 && e.border
}
struct Mesh<'a> {
    ix: &'a [u32],
    weld: &'a [u32],
    p: &'a [V],
    uv: Option<&'a [f32]>,
}
impl Mesh<'_> {
    fn wedge(&self, c: u32) -> u32 {
        self.ix[c as usize]
    }
    fn geo(&self, c: u32) -> u32 {
        self.weld[self.wedge(c) as usize]
    }
    fn normal(&self, c: u32, p: V) -> V {
        cross(
            sub(self.p[self.geo(next(c)) as usize], p),
            sub(self.p[self.geo(prev(c)) as usize], p),
        )
    }
    fn map_edge(&self, e: Edge, from: u32) -> Option<Map> {
        let pair = |c| {
            if self.geo(c) == from {
                (self.wedge(c), self.wedge(next(c)))
            } else {
                (self.wedge(next(c)), self.wedge(c))
            }
        };
        let (a, b) = pair(e.c);
        let (a2, b2) = e.d.map(pair).unwrap_or((a, b));
        if a == a2 && b != b2 {
            None
        } else {
            Some(Map {
                src: [a, a2],
                dst: [b, b2],
            })
        }
    }
    fn check(
        &self,
        r: &Round,
        e: Edge,
        from: u32,
        to: u32,
        stamp: &mut [u32],
        key: u32,
    ) -> Option<Map> {
        if !legal_src(r, e, from) {
            return None;
        }
        let map = self.map_edge(e, from)?;
        // Do not reduce a disconnected piece (or UV island) to zero faces.
        // A paired edge in the same chart removes two faces; a seam removes
        // one from each side. Count original wedges rather than welded fans.
        let same = map.src[0] == map.src[1] && map.dst[0] == map.dst[1];
        let lost = 1 + u32::from(e.d.is_some() && same);
        if (0..2).any(|k| {
            r.wedge_degree[map.src[k] as usize] == lost
                && r.wedge_degree[map.dst[k] as usize] == lost
        }) {
            return None;
        }
        let opposite = [
            self.geo(prev(e.c)),
            e.d.map(|d| self.geo(prev(d))).unwrap_or(u32::MAX),
        ];
        for &c in r.fan(to) {
            stamp[self.geo(next(c)) as usize] = key;
            stamp[self.geo(prev(c)) as usize] = key;
        }
        for &c in r.fan(from) {
            let target_wedge = map.get(self.wedge(c))?;
            let ca = next(c);
            let cb = prev(c);
            let a = self.geo(ca);
            let b = self.geo(cb);
            if a == to || b == to {
                continue;
            }
            // Link condition: an extra shared neighbor would pinch two sheets.
            if [a, b]
                .iter()
                .any(|&x| stamp[x as usize] == key && !opposite.contains(&x))
            {
                return None;
            }
            // The tetrahedral cap is the remaining duplicate-face case.
            if opposite.contains(&a)
                && opposite.contains(&b)
                && r.fan(to).iter().any(|&k| {
                    let x = self.geo(next(k));
                    let y = self.geo(prev(k));
                    (x == a && y == b) || (x == b && y == a)
                })
            {
                return None;
            }
            let old = self.normal(c, self.p[from as usize]);
            let new = self.normal(c, self.p[to as usize]);
            let d = dot(old, new);
            let so = dot(old, old);
            let sn = dot(new, new);
            if so > 0. && (sn < so * 1e-10 || d <= 0. || d * d < 0.04 * so * sn) {
                return None;
            }
            if let Some(uv) = self.uv {
                let a = self.wedge(ca) as usize * 2;
                let b = self.wedge(cb) as usize * 2;
                let area = |v: u32| {
                    let k = v as usize * 2;
                    (uv[a] as f64 - uv[k] as f64) * (uv[b + 1] as f64 - uv[k + 1] as f64)
                        - (uv[a + 1] as f64 - uv[k + 1] as f64) * (uv[b] as f64 - uv[k] as f64)
                };
                let old = area(self.wedge(c));
                let new = area(target_wedge);
                if old != 0.0 && (old.signum() != new.signum() || new.abs() < old.abs() * 1e-6) {
                    return None;
                }
            }
        }
        Some(map)
    }
}

/// Simplify by selecting original endpoints, never interpolated vertices.
/// UV data is paired with the atlas's geometric source groups, not a fuzzy
/// position weld (which could stitch contacting disconnected components).
/// Optional four-lane joint IDs/weights penalize changes of influence and
/// keep strongly bound vertices on opposite sides of a rigid boundary.
/// The budget is a goal; do not break topology merely to hit a count.
pub(crate) fn simplify(
    indices: &[u32],
    positions: &[f32],
    normals: &[f32],
    target_tris: usize,
    uvs_and_groups: Option<(&[f32], &[u32])>,
    skin: Option<(&[u16], &[f32])>,
) -> Vec<u32> {
    if indices.len() / 3 <= target_tris {
        return indices.to_vec();
    }
    let n = positions.len() / 3;
    let weld: Vec<u32> = if let Some((_, groups)) = uvs_and_groups {
        // Groups come from the atlas xref array; first wedge is canonical.
        let mut first = vec![u32::MAX; groups.iter().copied().max().unwrap_or(0) as usize + 1];
        groups
            .iter()
            .enumerate()
            .map(|(i, &g)| {
                let v = &mut first[g as usize];
                if *v == u32::MAX {
                    *v = i as u32;
                }
                *v
            })
            .collect()
    } else {
        (0..n as u32).collect()
    };
    let p: Vec<_> = (0..n).map(|i| triple(positions, i)).collect();
    let normal: Vec<_> = (0..n).map(|i| triple(normals, i)).collect();
    let mut q = vec![Quad::default(); n];
    let mut mass = vec![0.; n];
    let mut ix = Vec::with_capacity(indices.len());
    for t in indices.chunks_exact(3) {
        let (a, b, c) = (
            weld[t[0] as usize] as usize,
            weld[t[1] as usize] as usize,
            weld[t[2] as usize] as usize,
        );
        if a == b || b == c || a == c {
            continue;
        }
        ix.extend_from_slice(t);
        let plane = cross(sub(p[b], p[a]), sub(p[c], p[a]));
        let area = dot(plane, plane).sqrt();
        if area > 0. {
            let plane = plane.map(|v| v / area);
            for v in [a, b, c] {
                q[v].plane(plane, p[a], area);
                mass[v] += area;
            }
        }
    }
    let uv = uvs_and_groups.map(|(uv, _)| uv);
    let mut stamp = vec![0; n];
    let mut serial = 0u32;
    let mut first = true;
    while ix.len() / 3 > target_tris {
        let mesh = Mesh {
            ix: &ix,
            weld: &weld,
            p: &p,
            uv,
        };
        let r = Round::build(&ix, &weld);
        if first {
            for &e in r.edges.iter().filter(|e| e.border) {
                let (a, b) = (e.a as usize, e.b as usize);
                let tangent = sub(p[b], p[a]);
                for c in [Some(e.c), e.d].into_iter().flatten() {
                    let plane = norm(cross(tangent, mesh.normal(c, p[mesh.geo(c) as usize])));
                    let weight = 8. * dot(tangent, tangent);
                    for v in [a, b] {
                        q[v].plane(plane, p[a], weight);
                    }
                }
            }
            // A normal quadric alone understates error along a silhouette. For
            // lower LODs also accumulate tangent planes of projected contours,
            // evaluated in an object-space basis plus oblique directions.
            if uv.is_some() {
                // Once UV seams and their exact endpoints are known, a projected
                // outline is a strong (but not absolute) shape constraint.
                let strength = 1024.0;
                let dirs: [V; 7] = [
                    [1., 0., 0.],
                    [0., 1., 0.],
                    [0., 0., 1.],
                    [1., 1., 1.],
                    [-1., 1., 1.],
                    [1., -1., 1.],
                    [1., 1., -1.],
                ];
                for &e in &r.edges {
                    let Some(d) = e.d else { continue };
                    let a = e.a as usize;
                    let b = e.b as usize;
                    let n0 = mesh.normal(e.c, p[mesh.geo(e.c) as usize]);
                    let n1 = mesh.normal(d, p[mesh.geo(d) as usize]);
                    let tangent = sub(p[b], p[a]);
                    let edge2 = dot(tangent, tangent);
                    for dir in dirs {
                        if (dot(n0, dir) < 0.) != (dot(n1, dir) < 0.) {
                            let plane = norm(cross(tangent, dir));
                            for v in [a, b] {
                                q[v].plane(plane, p[a], strength * edge2);
                            }
                        }
                    }
                }
            }
            first = false;
        }
        let mut choices = Vec::with_capacity(r.edges.len());
        for (i, &e) in r.edges.iter().enumerate() {
            let (a, b) = (e.a as usize, e.b as usize);
            if r.nonmanifold[a] || r.nonmanifold[b] {
                continue;
            }
            let (ab, ba) = (legal_src(&r, e, e.a), legal_src(&r, e, e.b));
            if !ab && !ba {
                continue;
            }
            let delta = sub(p[a], p[b]);
            let length2 = dot(delta, delta);
            let nd = sub(normal[a], normal[b]);
            let mut attr = 0.018 * dot(nd, nd) + 0.0001;
            if let Some((bones, weights)) = skin {
                let (ai, bi) = (4 * a, 4 * b);
                let mut wa = 0.;
                let mut wb = 0.;
                let mut ja = 0;
                let mut jb = 0;
                let mut overlap = 0f32;
                for j in 0..4 {
                    if weights[ai + j] > wa {
                        wa = weights[ai + j];
                        ja = bones[ai + j];
                    }
                    if weights[bi + j] > wb {
                        wb = weights[bi + j];
                        jb = bones[bi + j];
                    }
                    if weights[ai + j] > 0. {
                        for k in 0..4 {
                            if bones[ai + j] == bones[bi + k] {
                                overlap += weights[ai + j].min(weights[bi + k]);
                            }
                        }
                    }
                }
                if ja != jb && wa > 0.95 && wb > 0.95 {
                    continue;
                }
                attr += 0.12 * (1. - overlap.clamp(0., 1.) as f64).powi(2);
            }
            let ab_cost = if ab {
                q[a].eval(p[b]) + q[b].eval(p[b]) + attr * length2 * mass[a]
            } else {
                f64::INFINITY
            };
            let ba_cost = if ba {
                q[a].eval(p[a]) + q[b].eval(p[a]) + attr * length2 * mass[b]
            } else {
                f64::INFINITY
            };
            choices.push(Choice {
                cost: ab_cost.min(ba_cost) as f32,
                rev: ba_cost < ab_cost,
                e: i,
            });
        }
        choices.sort_unstable_by(|a, b| a.cost.total_cmp(&b.cost).then_with(|| a.e.cmp(&b.e)));
        let mut blocked = vec![false; n];
        let mut remap: Vec<_> = (0..n as u32).collect();
        let mut remaining = ix.len() / 3;
        let initial = remaining;
        for (rank, choice) in choices.iter().enumerate() {
            if remaining <= target_tris {
                break;
            }
            // Don't pick a costly collapse just to fill this batch when an
            // inexpensive neighbor will become available after rebuilding it.
            if rank > choices.len() / 3 && initial - remaining > initial / 30 {
                break;
            }
            let e = r.edges[choice.e];
            let removed = 1 + usize::from(e.d.is_some());
            if remaining - removed < target_tris || blocked[e.a as usize] || blocked[e.b as usize] {
                continue;
            }
            for rev in [choice.rev, !choice.rev] {
                let (src, dst) = if rev { (e.b, e.a) } else { (e.a, e.b) };
                serial = serial.wrapping_add(1);
                if serial == 0 {
                    stamp.fill(0);
                    serial = 1;
                }
                if let Some(map) = mesh.check(&r, e, src, dst, &mut stamp, serial) {
                    for j in 0..2 {
                        remap[map.src[j] as usize] = map.dst[j];
                    }
                    let s = src as usize;
                    let t = dst as usize;
                    let qs = q[s];
                    q[t].add(qs);
                    mass[t] += mass[s];
                    remaining -= removed;
                    for v in [src, dst] {
                        blocked[v as usize] = true;
                        for &c in r.fan(v) {
                            blocked[mesh.geo(next(c)) as usize] = true;
                            blocked[mesh.geo(prev(c)) as usize] = true;
                        }
                    }
                    break;
                }
            }
        }
        if remaining == initial {
            break;
        }
        let mut write = 0;
        for read in (0..ix.len()).step_by(3) {
            let (a, b, c) = (
                remap[ix[read] as usize],
                remap[ix[read + 1] as usize],
                remap[ix[read + 2] as usize],
            );
            let (ga, gb, gc) = (weld[a as usize], weld[b as usize], weld[c as usize]);
            if ga != gb && gb != gc && ga != gc {
                ix[write..write + 3].copy_from_slice(&[a, b, c]);
                write += 3;
            }
        }
        ix.truncate(write);
        debug_assert_eq!(write / 3, remaining);
    }
    ix
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    struct Grid {
        pos: Vec<f32>,
        nor: Vec<f32>,
        uv: Vec<f32>,
        group: Vec<u32>,
        ix: Vec<u32>,
    }
    // Two charts share a geometric edge but have distant UVs and separate
    // wedges. Its seam should get shorter without opening a crack.
    fn grid(n: usize) -> Grid {
        let mut g = Grid {
            pos: vec![],
            nor: vec![],
            uv: vec![],
            group: vec![],
            ix: vec![],
        };
        let width = n / 2 + 1;
        for half in 0..2 {
            let base = g.group.len();
            for y in 0..=n {
                for x in 0..width {
                    let xx = x + half * (n / 2);
                    g.pos.extend_from_slice(&[xx as f32, y as f32, 0.0]);
                    g.nor.extend_from_slice(&[0., 0., 1.]);
                    g.uv.extend_from_slice(&[
                        x as f32 / n as f32 + half as f32 * 2.,
                        y as f32 / n as f32,
                    ]);
                    g.group.push((y * (n + 1) + xx) as u32);
                }
            }
            for y in 0..n {
                for x in 0..width - 1 {
                    let a = (base + y * width + x) as u32;
                    let b = a + 1;
                    let c = a + width as u32;
                    let d = c + 1;
                    g.ix.extend_from_slice(&[a, b, d, a, d, c]);
                }
            }
        }
        g
    }
    #[test]
    fn preserves_uv_charts_winding_boundary_and_face_budget() {
        let n = 20;
        let g = grid(n);
        let run = || simplify(&g.ix, &g.pos, &g.nor, 120, Some((&g.uv, &g.group)), None);
        let out = run();
        assert_eq!(out.len() / 3, 120);
        assert_eq!(out, run());
        let mut seam_edges: BTreeMap<(u32, u32), Vec<(usize, f32)>> = BTreeMap::new();
        for f in out.chunks_exact(3) {
            let a = triple(&g.pos, f[0] as usize);
            let b = triple(&g.pos, f[1] as usize);
            let c = triple(&g.pos, f[2] as usize);
            assert!(cross(sub(b, a), sub(c, a))[2] > 0.0);
            let tx = [f[0], f[1], f[2]].map(|i| g.uv[2 * i as usize]);
            assert!(tx.iter().all(|&u| u < 1.0) || tx.iter().all(|&u| u >= 2.));
            for j in 0..3 {
                let a = f[j] as usize;
                let b = f[(j + 1) % 3] as usize;
                if g.pos[3 * a] == n as f32 * 0.5 && g.pos[3 * b] == n as f32 * 0.5 {
                    let (a0, b0) = (g.group[a], g.group[b]);
                    seam_edges
                        .entry((a0.min(b0), a0.max(b0)))
                        .or_default()
                        .push((a, g.uv[2 * a]));
                }
            }
        }
        assert!(!seam_edges.is_empty());
        assert!(seam_edges.len() < n);
        for pair in seam_edges.values() {
            assert_eq!(pair.len(), 2, "cracked geometric seam");
            assert!((pair[0].1 - pair[1].1).abs() > 1.0, "UV seam welded");
        }
        let used: BTreeSet<_> = out.iter().map(|&i| g.group[i as usize]).collect();
        for corner in [0, n, n * (n + 1), n * (n + 2)] {
            assert!(
                used.contains(&(corner as u32)),
                "lost boundary corner {corner}"
            );
        }
    }
    #[test]
    fn a_budget_cannot_delete_a_disconnected_component() {
        let p = [
            0., 0., 0., 1., 0., 0., 0., 1., 0., 3., 0., 0., 4., 0., 0., 3., 1., 0.,
        ];
        let ix = [0, 1, 2, 3, 4, 5];
        assert_eq!(
            simplify(&ix, &p, &[0., 0., 1.].repeat(6), 1, None, None),
            ix
        );
    }
    #[test]
    fn tetrahedron_does_not_collapse_to_duplicate_faces() {
        let p = [1., 1., 1., -1., -1., 1., -1., 1., -1., 1., -1., -1.];
        let ix = [0, 1, 2, 0, 3, 1, 0, 2, 3, 1, 3, 2];
        assert_eq!(simplify(&ix, &p, &p, 2, None, None), ix);
    }
    #[test]
    fn a_rigid_joint_boundary_cannot_be_collapsed_across() {
        let p = [0., 0., 0., 1., 0., 0., 1., 1., 0., 0., 1., 0.];
        let ix = [0, 1, 2, 0, 2, 3];
        let n = [0., 0., 1.].repeat(4);
        let w = [1., 0., 0., 0.].repeat(4);
        let joints: Vec<u16> = (0..4).flat_map(|j| [j, 0, 0, 0]).collect();
        assert_eq!(simplify(&ix, &p, &n, 1, None, Some((&joints, &w))), ix);
        assert_eq!(simplify(&ix, &p, &n, 1, None, None).len(), 3);
    }
}
