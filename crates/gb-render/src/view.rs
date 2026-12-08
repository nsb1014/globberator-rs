//! Review cameras (same framing as the old viewer: 30° vertical fov).
use gb_core::math::*;

pub const VIEWS: &[&str] = &["side", "front", "three_quarter", "top", "rear", "head", "paw", "paw_side", "low_side"];

#[derive(Clone, Copy, Debug)]
pub struct Camera { pub eye: V3, pub target: V3, pub fov_deg: f64, pub near: f64, pub far: f64 }

/// `lo/hi` posed bounds; `head`/`paw` world positions of the head and fore_paw_L bones.
pub fn camera_for(view: &str, lo: V3, hi: V3, head: Option<V3>, paw: Option<V3>, aspect: f64) -> Camera {
    let fov = 30.0f64;
    let center = lerp3(lo, hi, 0.5);
    let size = sub(hi, lo);
    let radius = len(size) * 0.5;
    // Fit the horizontal extent too on narrow frames.
    let half = (fov.to_radians() / 2.0).sin().min(((fov.to_radians() / 2.0).tan() * aspect).atan().sin());
    let dist = radius / half * 0.95;
    let (mut target, mut d) = (center, dist);
    let mut dir = match view {
        "side" => [1.0, 0.05, 0.0],
        "front" => [0.0, 0.08, 1.0],
        "top" => [0.001, 1.0, 0.0001],
        "rear" => [0.0, 0.1, -1.0],
        "low_side" => [1.0, -0.02, 0.0],
        _ => [0.75, 0.35, 0.85],
    };
    if view == "paw" || view == "paw_side" {
        if let Some(p) = paw {
            target = add(p, [0.0, -size[1] * 0.01, size[2] * 0.03]);
            d = dist * 0.13;
            dir = if view == "paw" { [0.9, 0.35, 0.8] } else { [1.0, 0.08, 0.0] };
        }
    }
    if view == "head" {
        if let Some(h) = head {
            target = add(h, [0.0, 0.0, size[2] * 0.107]);
            d = dist * 0.32;
            dir = [0.8, 0.15, 0.75];
        }
    }
    if view == "low_side" { target[1] = lo[1] + size[1] * 0.2; d = dist * 0.6; }
    if matches!(view, "side" | "front" | "three_quarter" | "top" | "rear") {
        d = fit_box(lo, hi, target, norm(dir), fov, aspect, 0.92);
    }
    let eye = add(target, scale(norm(dir), d));
    Camera { eye, target, fov_deg: fov, near: d / 100.0, far: d * 10.0 }
}

/// Distance along `dir` from `target` at which every corner of the box fits the
/// frame (fraction `fill` of the half-extent in the tighter axis).
fn fit_box(lo: V3, hi: V3, target: V3, dir: V3, fov: f64, aspect: f64, fill: f64) -> f64 {
    let fwd = scale(dir, -1.0);
    let right = norm(cross(fwd, [0.0, 1.0, 0.0]));
    let up = cross(right, fwd);
    let ty = (fov.to_radians() / 2.0).tan() * fill;
    let tx = ty * aspect;
    let mut d: f64 = 0.0;
    for i in 0..8 {
        let c = [if i & 1 == 0 { lo[0] } else { hi[0] }, if i & 2 == 0 { lo[1] } else { hi[1] }, if i & 4 == 0 { lo[2] } else { hi[2] }];
        let r = sub(c, target);
        let z = dot(r, dir); // toward the eye
        d = d.max(z + dot(r, right).abs() / tx).max(z + dot(r, up).abs() / ty);
    }
    d
}
