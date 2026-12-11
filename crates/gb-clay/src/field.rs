//! Sample primitives onto a regular f32 grid with smooth union, in primitive
//! order. Each primitive touches only the cells inside its padded box; slabs
//! along z are filled in parallel, so results are deterministic.
use crate::prim::{Bounds, Prim};
use anyhow::{bail, Result};
use rayon::prelude::*;

pub const OUTSIDE: f32 = 1e3;

/// Quadratic smooth minimum; k <= 0 is a hard union.
#[inline]
pub fn smin(a: f64, b: f64, k: f64) -> f64 {
    if k <= 0.0 { return a.min(b); }
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

/// How an appendage's clay group joins everything before it: a smooth union
/// with the group's blend radius `k` at its root, fading to a hard union
/// past it, so a limb fillets into the body where it grows from it and
/// nowhere else (a leg lying near the chest wall does not web to it).
/// `root` is the root joint, `axis` the unit direction out along the first
/// bone; the blend is full up to `reach` along the axis and fades over `k`
/// to `floor`, a fillet of a voxel or two that softens a seam where shapes
/// cross without webbing across any gap wider than it.
#[derive(Clone, Debug)]
pub struct Join { pub group: u32, pub root: [f64; 3], pub axis: [f64; 3], pub reach: f64, pub k: f64, pub floor: f64 }

impl Join {
    #[inline]
    pub fn k_at(&self, p: [f64; 3]) -> f64 {
        let t = (p[0] - self.root[0]) * self.axis[0] + (p[1] - self.root[1]) * self.axis[1] + (p[2] - self.root[2]) * self.axis[2];
        if t <= self.reach { return self.k; }
        let floor = self.floor.min(self.k);
        let s = 1.0 - (t - self.reach) / self.k.max(1e-9);
        if s <= 0.0 { floor } else { floor + (self.k - floor) * s * s * (3.0 - 2.0 * s) }
    }
}

impl Join {
    /// How much this appendage shares with the rest at `p`: 1 up to `reach`
    /// along the axis, easing to 0 over `fade` past it. Skinning uses it so a
    /// vertex takes weight across the join only where the clay blends.
    #[inline]
    pub fn share(&self, p: [f64; 3], fade: f64) -> f64 {
        let t = (p[0] - self.root[0]) * self.axis[0] + (p[1] - self.root[1]) * self.axis[1] + (p[2] - self.root[2]) * self.axis[2];
        if t <= self.reach { return 1.0; }
        let s = 1.0 - (t - self.reach) / fade.max(1e-9);
        if s <= 0.0 { 0.0 } else { s * s * (3.0 - 2.0 * s) }
    }
}

/// The base primitives (group 0 and any group without a join) and, for each
/// join in order, its group's primitives. Primitive order is kept within each.
pub fn staged<'a>(prims: &'a [Prim], joins: &'a [Join]) -> Vec<(Option<&'a Join>, Vec<&'a Prim>)> {
    let joined = |g: u32| joins.iter().any(|j| j.group == g && g != 0);
    let mut out = vec![(None, prims.iter().filter(|p| !joined(p.group)).collect::<Vec<_>>())];
    for j in joins.iter().filter(|j| j.group != 0) {
        out.push((Some(j), prims.iter().filter(|p| p.group == j.group).collect()));
    }
    out
}

pub fn primitive_bounds(prims: &[Prim], voxel: f64) -> Bounds {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for p in prims {
        let pad = p.blend + 2.0 * voxel;
        for k in 0..3 {
            min[k] = min[k].min(p.bounds.min[k] - pad);
            max[k] = max[k].max(p.bounds.max[k] + pad);
        }
    }
    Bounds { min, max }
}

pub struct Grid {
    pub origin: [f64; 3],
    pub dims: [usize; 3],
    pub voxel: f64,
    pub values: Vec<f32>,
    pub(crate) bricks: Option<crate::sparse::Bricks>,
}

impl Grid {
    pub fn new(bounds: Bounds, voxel: f64) -> Result<Self> {
        if !voxel.is_finite() || voxel <= 0. { bail!("voxel size must be finite and positive"); }
        let origin = [0, 1, 2].map(|k| bounds.min[k] - voxel);
        let ext = [0, 1, 2].map(|k| (bounds.max[k] - bounds.min[k]) / voxel);
        if ext.iter().any(|n| !n.is_finite() || *n < 0. || *n > 1_000_000.) { bail!("invalid or unreasonably large grid bounds"); }
        let dims = ext.map(|n| n.ceil() as usize + 3);
        let count = dims.iter().try_fold(1usize, |n, d| n.checked_mul(*d));
        let Some(count) = count else { bail!("grid dimensions overflow"); };
        if count > 1_000_000_000 || dims[0] * dims[1] > 16_000_000 {
            bail!("grid of {}×{}×{} is too large; raise the voxel size", dims[0], dims[1], dims[2]);
        }
        // The small dense path is faster for coarse previews.
        let sparse = count > 8_000_000;
        Ok(Grid { origin, dims, voxel,
            values: if sparse { Vec::new() } else { vec![OUTSIDE; count] },
            bricks: sparse.then(|| crate::sparse::Bricks::new(dims)) })
    }

    /// Sample the primitives: the base group by smooth union in primitive
    /// order, then each joined group on its own, merged in through its join.
    pub fn sample(&mut self, prims: &[Prim], joins: &[Join]) -> Result<()> {
        if let Some(bricks) = &mut self.bricks {
            return bricks.sample(prims, joins, self.origin, self.dims, self.voxel);
        }
        let (origin, voxel, dims) = (self.origin, self.voxel, self.dims);
        for (join, group) in staged(prims, joins) {
            let Some(join) = join else { fill(&mut self.values, origin, dims, voxel, &group); continue; };
            if group.is_empty() { continue; }
            // The group's own field over its padded box, then merged in.
            let (mut lo, mut hi) = ([usize::MAX; 3], [0usize; 3]);
            for p in &group {
                let (a, b) = cell_box(p, origin, dims, voxel);
                for k in 0..3 { lo[k] = lo[k].min(a[k]); hi[k] = hi[k].max(b[k]); }
            }
            if (0..3).any(|k| lo[k] > hi[k]) { continue; }
            let sub = [hi[0] - lo[0] + 1, hi[1] - lo[1] + 1, hi[2] - lo[2] + 1];
            let so = [0, 1, 2].map(|k| origin[k] + lo[k] as f64 * voxel);
            let mut scratch = vec![OUTSIDE; sub[0] * sub[1] * sub[2]];
            fill(&mut scratch, so, sub, voxel, &group);
            let [nx, ny, _] = dims;
            let plane = nx * ny;
            let slab = &mut self.values[lo[2] * plane..(hi[2] + 1) * plane];
            slab.par_chunks_mut(plane).enumerate().for_each(|(dz, vals)| {
                let pz = so[2] + dz as f64 * voxel;
                for y in 0..sub[1] {
                    let py = so[1] + y as f64 * voxel;
                    for x in 0..sub[0] {
                        let g = scratch[(dz * sub[1] + y) * sub[0] + x] as f64;
                        if g >= OUTSIDE as f64 { continue; }
                        let i = (lo[1] + y) * nx + lo[0] + x;
                        let k = join.k_at([so[0] + x as f64 * voxel, py, pz]);
                        vals[i] = smin(vals[i] as f64, g, k) as f32;
                    }
                }
            });
        }
        Ok(())
    }
}

/// The grid cells a primitive touches (its box padded by its blend and two voxels).
fn cell_box(prim: &Prim, origin: [f64; 3], dims: [usize; 3], voxel: f64) -> ([usize; 3], [usize; 3]) {
    let pad = prim.blend + 2.0 * voxel;
    let lo = [0, 1, 2].map(|a| (((prim.bounds.min[a] - pad - origin[a]) / voxel).floor()).max(0.0) as usize);
    let hi = [0, 1, 2].map(|a| {
        let h = ((prim.bounds.max[a] + pad - origin[a]) / voxel).ceil();
        (h.max(0.0) as usize).min(dims[a] - 1)
    });
    (lo, hi)
}

/// Smooth-union primitives into a dense block of values, in order.
fn fill(values: &mut [f32], origin: [f64; 3], dims: [usize; 3], voxel: f64, prims: &[&Prim]) {
    let [nx, ny, _] = dims;
    let plane = nx * ny;
    for prim in prims {
        let k = prim.blend;
        let (lo, hi) = cell_box(prim, origin, dims, voxel);
        if lo[2] > hi[2] || lo[1] > hi[1] || lo[0] > hi[0] { continue; }
        let slab = &mut values[lo[2] * plane..(hi[2] + 1) * plane];
        slab.par_chunks_mut(plane).enumerate().for_each(|(dz, vals)| {
            let z = lo[2] + dz;
            let pz = origin[2] + z as f64 * voxel;
            for y in lo[1]..=hi[1] {
                let py = origin[1] + y as f64 * voxel;
                let row = y * nx;
                for x in lo[0]..=hi[0] {
                    let d = prim.sdf([origin[0] + x as f64 * voxel, py, pz]);
                    let f = vals[row + x] as f64;
                    vals[row + x] = if prim.subtract { -smin(-f, d, k) } else { smin(f, d, k) } as f32;
                }
            }
        });
    }
}
