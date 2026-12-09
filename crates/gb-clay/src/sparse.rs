//! Surface-cell bricks for fine grids. A brick owns B³ cells and samples its
//! own positive halo, so neighbouring bricks use identical corner values.
//! Interval tests may overestimate a primitive's range but must never omit a
//! zero crossing. User SDFs and lofts have no assumed Lipschitz constant.
use crate::field::{smin, OUTSIDE};
use crate::prim::{Prim, Shape};
use anyhow::{bail, Result};
use rayon::prelude::*;

pub(crate) const B: usize = 8;
pub(crate) const W: usize = B + 1;
const N: usize = W * W * W;
pub(crate) struct Bricks {
    pub dims: [usize; 3],
    pub values: Vec<Option<Box<[f32]>>>,
}

struct Entry<'a> {
    prim: &'a Prim,
    lo: [usize; 3],
    hi: [usize; 3],
}

impl Bricks {
    pub fn new(dims: [usize; 3]) -> Self {
        Self {
            dims: dims.map(|n| (n - 1).div_ceil(B)),
            values: Vec::new(),
        }
    }

    pub fn sample(
        &mut self,
        prims: &[Prim],
        origin: [f64; 3],
        dims: [usize; 3],
        voxel: f64,
    ) -> Result<()> {
        let entries: Vec<_> = prims
            .iter()
            .map(|p| {
                let pad = p.blend + 2.0 * voxel;
                Entry {
                    prim: p,
                    lo: std::array::from_fn(|k| {
                        ((p.bounds.min[k] - pad - origin[k]) / voxel)
                            .floor()
                            .max(0.) as usize
                    }),
                    hi: std::array::from_fn(|k| {
                        (((p.bounds.max[k] + pad - origin[k]) / voxel).ceil().max(0.) as usize)
                            .min(dims[k] - 1)
                    }),
                }
            })
            .collect();
        let [bx, by, bz] = self.dims;
        let count = bx * by * bz;
        self.values.clear();
        self.values.reserve(count);
        let mut active = 0usize;
        // Bound peak memory even when a custom SDF crosses every cell.
        for first in (0..count).step_by(1024) {
            let end = (first + 1024).min(count);
            let group: Vec<_> = (first..end)
                .into_par_iter()
                .map(|i| {
                    let lo = [i % bx * B, (i / bx) % by * B, i / (bx * by) * B];
                    let hi = std::array::from_fn(|k| (lo[k] + B).min(dims[k] - 1));
                    brick(&entries, lo, hi, origin, voxel)
                })
                .collect();
            active += group.iter().filter(|v| v.is_some()).count();
            if active * N > 60_000_000 {
                bail!("surface bricks exceed the 60 million sample budget; raise the voxel size");
            }
            self.values.extend(group);
        }
        Ok(())
    }
}

fn brick(
    entries: &[Entry],
    lo: [usize; 3],
    hi: [usize; 3],
    origin: [f64; 3],
    voxel: f64,
) -> Option<Box<[f32]>> {
    let mut window = [OUTSIDE as f64; 2];
    let mut candidates = Vec::new();
    let center: [f64; 3] =
        std::array::from_fn(|k| origin[k] + ((hi[k] + lo[k]) as f64 * 0.5) * voxel);
    let half: [f64; 3] = std::array::from_fn(|k| (hi[k] - lo[k]) as f64 * 0.5 * voxel);
    for e in entries {
        if (0..3).any(|k| e.lo[k] > hi[k] || e.hi[k] < lo[k]) {
            continue;
        }
        candidates.push(e);
        let p = e.prim;
        let range = match &p.shape {
            Shape::RoundCone { a2, l2, .. } if *a2 >= 0. && *l2 > 1e-9 => {
                let mid = p.sdf(center);
                let rad = (half[0] * half[0] + half[1] * half[1] + half[2] * half[2]).sqrt();
                [mid - rad, mid + rad]
            }
            Shape::Ellipsoid {
                center: c,
                axes,
                radii,
            } if radii.iter().all(|r| *r > 0. && r.is_finite()) => {
                // ||p/r|| ranges for the transformed box. k0/k1 lies
                // between the smallest and largest radius (also at center).
                let mut d0 = 0.;
                let mut d1 = 0.;
                for k in 0..3 {
                    let a = axes[k];
                    let m: f64 = (0..3).map(|i| (center[i] - c[i]) * a[i]).sum();
                    let h: f64 = (0..3).map(|i| half[i] * a[i].abs()).sum();
                    d0 += ((m.abs() - h).max(0.) / radii[k]).powi(2);
                    d1 += ((m.abs() + h) / radii[k]).powi(2);
                }
                let (d0, d1) = (d0.sqrt() - 1., d1.sqrt() - 1.);
                let r0 = radii.iter().copied().fold(f64::INFINITY, f64::min);
                let r1 = radii.iter().copied().fold(0., f64::max);
                let mut range = [(d0 * r0).min(d0 * r1), (d1 * r0).max(d1 * r1)];
                // The ellipsoid primitive returns -r_min instead of dividing
                // very near its centre (k1 < EPS). Include that branch, too.
                if (d0 + 1.) / r1 < 1e-9 {
                    range[0] = range[0].min(-r0);
                    range[1] = range[1].max(-r0);
                }
                range
            }
            _ => [f64::NEG_INFINITY, f64::INFINITY],
        };
        // Smooth min/max are monotonic. Avoid smin(inf, inf) by using
        // finite bounds from f32 storage; a partial support box can also
        // leave the incoming field untouched. Round outward at every store.
        let bounded = range.map(|x| x.clamp(-(f32::MAX as f64), f32::MAX as f64));
        let op = |a: f64, b: f64| {
            if p.subtract {
                -smin(-a, b, p.blend)
            } else {
                smin(a, b, p.blend)
            }
        };
        let out = if p.subtract {
            [op(window[0], bounded[1]), op(window[1], bounded[0])]
        } else {
            [op(window[0], bounded[0]), op(window[1], bounded[1])]
        };
        let partial = (0..3).any(|k| e.lo[k] > lo[k] || e.hi[k] < hi[k]);
        let out = if partial {
            [out[0].min(window[0]), out[1].max(window[1])]
        } else {
            out
        };
        window = [
            (out[0] as f32).next_down() as f64,
            (out[1] as f32).next_up() as f64,
        ];
    }
    if window[0] > 1e-9 || window[1] < -1e-9 {
        return None;
    }
    let mut data = [OUTSIDE; N];
    for e in candidates {
        let p = e.prim;
        for z in lo[2].max(e.lo[2])..=hi[2].min(e.hi[2]) {
            for y in lo[1].max(e.lo[1])..=hi[1].min(e.hi[1]) {
                let row = (W * (z - lo[2]) + y - lo[1]) * W;
                for x in lo[0].max(e.lo[0])..=hi[0].min(e.hi[0]) {
                    let d = p.sdf([
                        origin[0] + x as f64 * voxel,
                        origin[1] + y as f64 * voxel,
                        origin[2] + z as f64 * voxel,
                    ]);
                    let f = &mut data[row + x - lo[0]];
                    *f = if p.subtract {
                        -smin(-(*f as f64), d, p.blend)
                    } else {
                        smin(*f as f64, d, p.blend)
                    } as f32;
                }
            }
        }
    }
    // Ignore the unused padding on the outermost brick.
    let mut inside = false;
    let mut outside = false;
    for z in 0..=hi[2] - lo[2] {
        for y in 0..=hi[1] - lo[1] {
            for &v in &data[(z * W + y) * W..=(z * W + y) * W + hi[0] - lo[0]] {
                inside |= v < 0.;
                outside |= v >= 0.;
            }
        }
    }
    (inside && outside).then(|| data.to_vec().into_boxed_slice())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{surface_nets, Bounds, Grid, Ring};

    #[test]
    fn sparse_matches_dense_across_halos_and_clipped_bricks() {
        let axes = [[0.8, 0.6, 0.], [-0.6, 0.8, 0.], [0., 0., 1.]];
        let mut hole = Prim::ellipsoid([0.031, 0.086, 0.22], axes, [0.063, 0.19, 0.27]).blend(0.08);
        hole.subtract = true;
        let ring = |z, ra, rb| Ring {
            c: [0.28, 0.15, z],
            n: [0., 0., 1.],
            a: axes[0],
            b: axes[1],
            ra,
            rb,
        };
        let unknown = Prim::custom(
            std::sync::Arc::new(|p| {
                let p = [p[0] + 0.4, p[1] - 0.3, p[2] + 0.1];
                (p[0].powi(2) + p[1].powi(2) + p[2].powi(2)).sqrt() - 0.18
                    + 0.025 * (80. * p[0]).sin()
            }),
            [-0.61, 0.09, -0.31],
            [-0.19, 0.51, 0.11],
        );
        let prims = vec![
            Prim::ellipsoid([0.; 3], axes, [0.55, 0.28, 0.4]),
            Prim::round_cone([-0.7, -0.3, -0.62], [0.4, 0.5, 0.7], 0.04, 0.12).blend(0.05),
            hole,
            unknown,
            Prim::loft(vec![ring(-0.5, 0.13, 0.08), ring(0.2, 0.23, 0.17)]).blend(0.08),
        ];
        let bounds = Bounds {
            min: [-1.1, -0.81, -0.98],
            max: [0.95, 0.9, 0.95],
        };
        let mut dense = Grid::new(bounds, 0.029).unwrap();
        let mut sparse = Grid::new(bounds, 0.029).unwrap();
        sparse.values.clear();
        sparse.bricks = Some(Bricks::new(sparse.dims));
        dense.sample(&prims).unwrap();
        sparse.sample(&prims).unwrap();
        let (v, f) = surface_nets(&dense);
        assert!(!f.is_empty());
        let (vs, fs) = surface_nets(&sparse);
        assert_eq!(v, vs);
        assert_eq!(f, fs);
        assert!(sparse.bricks.unwrap().values.iter().any(Option::is_none));
    }

    #[test]
    fn fine_grid_uses_sparse_storage_with_bounded_dimensions() {
        let box1 = Bounds {
            min: [0.; 3],
            max: [1.; 3],
        };
        assert!(Grid::new(box1, 0.002).unwrap().values.is_empty());
        assert!(Grid::new(box1, 0.00000001).is_err());
        assert!(Grid::new(box1, f64::NAN).is_err());
    }
}
