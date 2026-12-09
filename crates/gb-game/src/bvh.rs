//! Triangle BVH (binned SAH) with nearest-hit, double-sided ray casts.
use gb_core::math::*;

#[derive(Clone, Copy)]
struct Node { lo: [f32; 3], hi: [f32; 3], left: u32, count: u32 }

pub struct Bvh { nodes: Vec<Node>, tris: Vec<u32>, v: Vec<[f32; 3]>, idx: Vec<u32> }

pub struct Hit { pub t: f64, pub face: usize, pub point: V3 }

impl Bvh {
    pub fn new(positions: &[f32], indices: &[u32]) -> Self {
        let v: Vec<[f32; 3]> = positions.chunks_exact(3).map(|p| [p[0], p[1], p[2]]).collect();
        let nt = indices.len() / 3;
        let mut tris: Vec<u32> = (0..nt as u32).collect();
        let cent: Vec<[f32; 3]> = (0..nt).map(|t| {
            let (a, b, c) = (v[indices[3 * t] as usize], v[indices[3 * t + 1] as usize], v[indices[3 * t + 2] as usize]);
            [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0, (a[2] + b[2] + c[2]) / 3.0]
        }).collect();
        let tb: Vec<([f32; 3], [f32; 3])> = (0..nt).map(|t| {
            let mut lo = [f32::INFINITY; 3];
            let mut hi = [f32::NEG_INFINITY; 3];
            for k in 0..3 { let p = v[indices[3 * t + k] as usize]; for a in 0..3 { lo[a] = lo[a].min(p[a]); hi[a] = hi[a].max(p[a]); } }
            (lo, hi)
        }).collect();
        let mut nodes = vec![Node { lo: [0.0; 3], hi: [0.0; 3], left: 0, count: nt as u32 }];
        let mut stack = vec![(0usize, 0usize, nt)];
        while let Some((ni, start, count)) = stack.pop() {
            let mut lo = [f32::INFINITY; 3];
            let mut hi = [f32::NEG_INFINITY; 3];
            let mut clo = [f32::INFINITY; 3];
            let mut chi = [f32::NEG_INFINITY; 3];
            for &t in &tris[start..start + count] {
                let (a, b) = tb[t as usize];
                let c = cent[t as usize];
                for k in 0..3 { lo[k] = lo[k].min(a[k]); hi[k] = hi[k].max(b[k]); clo[k] = clo[k].min(c[k]); chi[k] = chi[k].max(c[k]); }
            }
            nodes[ni].lo = lo;
            nodes[ni].hi = hi;
            if count <= 4 { nodes[ni].left = start as u32; nodes[ni].count = count as u32; continue; }
            // Binned SAH split on the widest centroid axis.
            let axis = (0..3).max_by(|&a, &b| (chi[a] - clo[a]).partial_cmp(&(chi[b] - clo[b])).unwrap()).unwrap();
            let ext = chi[axis] - clo[axis];
            let mid = if ext <= 0.0 { start + count / 2 } else {
                const B: usize = 16;
                let bin = |t: u32| (((cent[t as usize][axis] - clo[axis]) / ext * B as f32) as usize).min(B - 1);
                let mut bc = [0usize; B];
                let mut bb = [([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]); B];
                for &t in &tris[start..start + count] {
                    let i = bin(t);
                    bc[i] += 1;
                    let (a, b) = tb[t as usize];
                    for k in 0..3 { bb[i].0[k] = bb[i].0[k].min(a[k]); bb[i].1[k] = bb[i].1[k].max(b[k]); }
                }
                let area = |lo: [f32; 3], hi: [f32; 3]| { let d = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]]; if d[0] < 0.0 { 0.0 } else { d[0] * d[1] + d[1] * d[2] + d[2] * d[0] } };
                let (mut best, mut best_i) = (f32::INFINITY, B / 2);
                for s in 1..B {
                    let (mut l, mut r) = (([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]), ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]));
                    let (mut nl, mut nr) = (0, 0);
                    for i in 0..B {
                        let tgt = if i < s { nl += bc[i]; &mut l } else { nr += bc[i]; &mut r };
                        for k in 0..3 { tgt.0[k] = tgt.0[k].min(bb[i].0[k]); tgt.1[k] = tgt.1[k].max(bb[i].1[k]); }
                    }
                    if nl == 0 || nr == 0 { continue; }
                    let cost = area(l.0, l.1) * nl as f32 + area(r.0, r.1) * nr as f32;
                    if cost < best { best = cost; best_i = s; }
                }
                let slice = &mut tris[start..start + count];
                let mut i = 0;
                for j in 0..slice.len() { if bin(slice[j]) < best_i { slice.swap(i, j); i += 1; } }
                if i == 0 || i == count { start + count / 2 } else { start + i }
            };
            let l = nodes.len();
            nodes.push(Node { lo: [0.0; 3], hi: [0.0; 3], left: 0, count: 0 });
            nodes.push(Node { lo: [0.0; 3], hi: [0.0; 3], left: 0, count: 0 });
            nodes[ni].left = l as u32;
            nodes[ni].count = 0;
            stack.push((l, start, mid - start));
            stack.push((l + 1, mid, start + count - mid));
        }
        Bvh { nodes, tris, v, idx: indices.to_vec() }
    }

    #[inline]
    fn slab(n: &Node, o: [f32; 3], inv: [f32; 3], tmax: f32) -> Option<f32> {
        let (mut t0, mut t1) = (0f32, tmax);
        for k in 0..3 {
            let (mut a, mut b) = ((n.lo[k] - o[k]) * inv[k], (n.hi[k] - o[k]) * inv[k]);
            if a > b { std::mem::swap(&mut a, &mut b); }
            t0 = t0.max(a);
            t1 = t1.min(b);
            if t0 > t1 { return None; }
        }
        Some(t0)
    }

    /// Nearest hit with near <= t <= far, either face orientation.
    pub fn raycast(&self, origin: V3, dir: V3, near: f64, far: f64) -> Option<Hit> {
        let o = origin.map(|x| x as f32);
        let d = norm(dir);
        let inv = d.map(|x| (1.0 / x) as f32);
        let mut best_t = far;
        let mut best: Option<usize> = None;
        let mut stack = [0u32; 64];
        let mut sp = 1;
        while sp > 0 {
            sp -= 1;
            let n = &self.nodes[stack[sp] as usize];
            if Self::slab(n, o, inv, best_t as f32 * 1.0001 + 1e-6).is_none() { continue; }
            if n.count > 0 {
                for &t in &self.tris[n.left as usize..(n.left + n.count) as usize] {
                    let t = t as usize;
                    let p = |k: usize| { let q = self.v[self.idx[3 * t + k] as usize]; [q[0] as f64, q[1] as f64, q[2] as f64] };
                    let (a, b, c) = (p(0), p(1), p(2));
                    let e1 = sub(b, a);
                    let e2 = sub(c, a);
                    let pv = cross(d, e2);
                    let det = dot(e1, pv);
                    if det.abs() < 1e-14 { continue; }
                    let id = 1.0 / det;
                    let tv = sub(origin, a);
                    let u = dot(tv, pv) * id;
                    if !(0.0..=1.0).contains(&u) { continue; }
                    let qv = cross(tv, e1);
                    let v = dot(d, qv) * id;
                    if v < 0.0 || u + v > 1.0 { continue; }
                    let tt = dot(e2, qv) * id;
                    if tt >= near && tt <= best_t { best_t = tt; best = Some(t); }
                }
            } else {
                let (l, r) = (n.left, n.left + 1);
                let dl = Self::slab(&self.nodes[l as usize], o, inv, best_t as f32 + 1e-6);
                let dr = Self::slab(&self.nodes[r as usize], o, inv, best_t as f32 + 1e-6);
                match (dl, dr) {
                    (Some(a), Some(b)) => { if a < b { stack[sp] = r; stack[sp + 1] = l; } else { stack[sp] = l; stack[sp + 1] = r; } sp += 2; }
                    (Some(_), None) => { stack[sp] = l; sp += 1; }
                    (None, Some(_)) => { stack[sp] = r; sp += 1; }
                    _ => {}
                }
            }
        }
        best.map(|f| Hit { t: best_t, face: f, point: add(origin, scale(d, best_t)) })
    }
    /// Transfer near a silhouette where neither normal ray hits. Search for an
    /// actual surface point within the same world-space cage; reject triangles
    /// facing >60 degrees away from the low normal, including opposite shells.
    pub(crate) fn closest_facing(&self, p: V3, normal: V3, radius: f64) -> Option<Hit> {
        if self.tris.is_empty() { return None; }
        let mut limit = radius * radius;
        let mut best: Option<Hit> = None;
        let mut stack = vec![0usize];
        while let Some(i) = stack.pop() {
            let node = &self.nodes[i];
            let mut bound = 0.;
            for k in 0..3 {
                let delta = ((node.lo[k] as f64)-p[k]).max(p[k]-(node.hi[k] as f64)).max(0.);
                bound += delta*delta;
            }
            if bound > limit { continue; }
            if node.count == 0 {
                stack.push(node.left as usize + 1);
                stack.push(node.left as usize);
                continue;
            }
            for &id in &self.tris[node.left as usize..(node.left+node.count) as usize] {
                let face = id as usize;
                let [a,b,c] = self.face(face).map(|v| self.v[v as usize].map(f64::from));
                let cross_n = cross(sub(b,a),sub(c,a));
                let n2 = dot(cross_n,cross_n);
                if n2 == 0. || dot(cross_n,normal) < 0.5*n2.sqrt() { continue; }
                // Project to the plane. The closest point is that projection
                // if it lies inside; otherwise it must lie on one of the edges.
                let projected = sub(p, scale(cross_n, dot(sub(p,a),cross_n)/n2));
                let edges = [(a,b),(b,c),(c,a)];
                let point = if edges.iter().all(|&(u,v)| dot(cross(sub(v,u),sub(projected,u)),cross_n) >= 0.) {
                    projected
                } else {
                    let on_segment = |(u,v)| {
                        let e = sub(v,u);
                        add(u,scale(e,(dot(sub(p,u),e)/dot(e,e)).clamp(0.,1.)))
                    };
                    let squared = |q| { let d = sub(q,p); dot(d,d) };
                    edges.map(on_segment).into_iter()
                        .min_by(|&a,&b| squared(a).total_cmp(&squared(b))).unwrap()
                };
                let delta = sub(point,p);
                let distance = dot(delta,delta);
                if distance < limit || (distance == limit && best.as_ref().is_none_or(|hit| face < hit.face)) {
                    limit = distance;
                    best = Some(Hit { t: distance.sqrt(), face, point });
                }
            }
        }
        best
    }
    pub fn face(&self, f: usize) -> [u32; 3] { [self.idx[3 * f], self.idx[3 * f + 1], self.idx[3 * f + 2]] }
}

#[cfg(test)]
mod projection_tests {
    use super::*;
    #[test]
    fn silhouette_transfer_uses_real_triangle_point_inside_the_cage() {
        let bvh = Bvh::new(&[0.,0.,0., 1.,0.,0., 0.,1.,0.], &[0,1,2]);
        let p = [-0.02,0.3,0.01];
        let n = [0.,0.,1.];
        assert!(bvh.raycast(p,n,0.,0.1).is_none());
        assert!(bvh.raycast(p,scale(n,-1.),0.,0.1).is_none());
        let hit = bvh.closest_facing(p,n,0.1).unwrap();
        assert_eq!(hit.face,0);
        assert!(len(sub(hit.point,[0.,0.3,0.])) < 1e-12);
        assert!(bvh.closest_facing(p,n,0.01).is_none());
        assert!(bvh.closest_facing(p,scale(n,-1.),0.1).is_none());
    }
}
