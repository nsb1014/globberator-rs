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

    pub fn sample(&mut self, prims: &[Prim]) -> Result<()> {
        if let Some(bricks) = &mut self.bricks {
            return bricks.sample(prims, self.origin, self.dims, self.voxel);
        }
        let [nx, ny, _] = self.dims;
        let (origin, voxel, dims) = (self.origin, self.voxel, self.dims);
        let plane = nx * ny;
        for prim in prims {
            let k = prim.blend;
            let pad = k + 2.0 * voxel;
            let lo: [usize; 3] = [0, 1, 2].map(|a| (((prim.bounds.min[a] - pad - origin[a]) / voxel).floor()).max(0.0) as usize);
            let hi: [usize; 3] = [0, 1, 2].map(|a| {
                let h = ((prim.bounds.max[a] + pad - origin[a]) / voxel).ceil();
                (h.max(0.0) as usize).min(dims[a] - 1)
            });
            if lo[2] > hi[2] || lo[1] > hi[1] || lo[0] > hi[0] { continue; }
            let slab = &mut self.values[lo[2] * plane..(hi[2] + 1) * plane];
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
        Ok(())
    }
}
