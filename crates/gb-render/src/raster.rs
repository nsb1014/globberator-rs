//! Deferred CPU rasterizer: G-buffer by row bands in parallel, then shading
//! with hemisphere + sun light, PCF sun shadows, ground shadow and grid.
use crate::image::{lin_to_srgb_fast, srgb_to_lin, Image};
use crate::view::Camera;
use gb_core::math::*;
use rayon::prelude::*;
use std::sync::Arc;

pub struct Textures { pub w: usize, pub h: usize, pub base: Vec<[f32; 3]>, pub normal: Option<Vec<[f32; 3]>>, pub occlusion: Option<Vec<f32>> }

impl Textures {
    pub fn from_png(base: &[u8], normal: Option<&[u8]>, orm: Option<&[u8]>) -> anyhow::Result<Self> {
        let (w, h, b) = Image::load_png(base)?;
        let base = b.chunks_exact(4).map(|p| [srgb_to_lin(p[0]), srgb_to_lin(p[1]), srgb_to_lin(p[2])]).collect();
        let normal = normal.map(Image::load_png).transpose()?.map(|(_, _, n)| n.chunks_exact(4).map(|p| [p[0] as f32 / 127.5 - 1.0, p[1] as f32 / 127.5 - 1.0, p[2] as f32 / 127.5 - 1.0]).collect());
        let occlusion = orm.map(Image::load_png).transpose()?.map(|(_, _, o)| o.chunks_exact(4).map(|p| p[0] as f32 / 255.0).collect());
        Ok(Textures { w, h, base, normal, occlusion })
    }
    fn texel<T: Copy>(&self, v: &[T], u: f64, vv: f64) -> T {
        let x = ((u.clamp(0.0, 1.0) * self.w as f64) as usize).min(self.w - 1);
        let y = ((vv.clamp(0.0, 1.0) * self.h as f64) as usize).min(self.h - 1);
        v[y * self.w + x]
    }
}

#[derive(Clone, Default)]
pub struct RenderMesh {
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    /// Linear RGB per vertex.
    pub colors: Vec<f32>,
    pub indices: Vec<u32>,
    pub uvs: Option<Vec<f32>>,
    pub tangents: Option<Vec<f32>>,
    pub textures: Option<Arc<Textures>>,
    /// 0..1 per vertex: replaces colour with a heat ramp.
    pub heat: Option<Vec<f32>>,
}

#[derive(Clone, Debug)]
pub struct Options { pub width: usize, pub height: usize, pub supersample: usize, pub ground: bool, pub grid: f64, pub shadows: bool, pub wire: bool }
impl Default for Options { fn default() -> Self { Options { width: 1200, height: 800, supersample: 2, ground: true, grid: 0.1, shadows: true, wire: false } } }

const BG: [f32; 3] = [0.6939, 0.6724, 0.6308]; // 0xd9d6d0 in linear
const SKY: V3 = [1.0, 1.0, 1.0];
const GROUND_LIGHT: V3 = [0.2542, 0.2307, 0.1845]; // 0x8a8478 linear

pub fn heat_ramp(t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    let stops = [[0.05, 0.05, 0.35], [0.0, 0.45, 0.9], [0.1, 0.8, 0.3], [0.95, 0.85, 0.1], [0.9, 0.1, 0.05]];
    let x = t * 4.0;
    let i = (x as usize).min(3);
    let f = x - i as f32;
    let (a, b) = (stops[i], stops[i + 1]);
    [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, a[2] + (b[2] - a[2]) * f]
}

impl Drop for ShadowMap { fn drop(&mut self) { let d = std::mem::take(&mut self.depth); SDEPTH.with(|c| *c.borrow_mut() = d); } }

struct ShadowMap { res: usize, origin: V3, right: V3, up: V3, fwd: V3, half: f64, depth: Vec<f32>, occupied: [i64; 4] }

impl ShadowMap {
    fn build(meshes: &[RenderMesh], light: V3, res: usize) -> Self {
        let fwd = scale(light, -1.0);
        let right = norm(cross(fwd, [0.0, 1.0, 0.0]));
        let up = cross(right, fwd);
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for m in meshes { for p in m.positions.chunks_exact(3) { for k in 0..3 { lo[k] = lo[k].min(p[k] as f64); hi[k] = hi[k].max(p[k] as f64); } } }
        let center = lerp3(lo, hi, 0.5);
        let half = len(sub(hi, lo)) * 0.5 * 1.05 + 1e-6;
        let origin = sub(center, scale(fwd, half * 2.0));
        let mut sm = ShadowMap { res, origin, right, up, fwd, half, depth: vec![], occupied: [0; 4] };
        let proj: Vec<Vec<[f64; 3]>> = meshes.iter().map(|m| m.positions.chunks_exact(3).map(|p| sm.project([p[0] as f64, p[1] as f64, p[2] as f64])).collect()).collect();
        // Store only the texel rectangle the meshes cover: outside it every tap is lit.
        let (mut x0, mut y0, mut x1, mut y1) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
        for q in proj.iter().flatten() {
            x0 = x0.min(q[0].floor() as i64); x1 = x1.max(q[0].ceil() as i64);
            y0 = y0.min(q[1].floor() as i64); y1 = y1.max(q[1].ceil() as i64);
        }
        let (x0, y0) = (x0.clamp(0, res as i64), y0.clamp(0, res as i64));
        let (x1, y1) = ((x1 + 1).clamp(x0, res as i64), (y1 + 1).clamp(y0, res as i64));
        let (rw, rh) = ((x1 - x0) as usize, (y1 - y0) as usize);
        sm.occupied = [x0, y0, rw as i64, rh as i64];
        let (fx, fy) = (x0 as f64, y0 as f64);
        let band = 32;
        let nb = rh.div_ceil(band).max(1);
        let mut bins: Vec<Vec<(u32, u32)>> = vec![vec![]; nb];
        for (mi, m) in meshes.iter().enumerate() {
            for (ti, t) in m.indices.chunks_exact(3).enumerate() {
                let (a, b, c) = (proj[mi][t[0] as usize], proj[mi][t[1] as usize], proj[mi][t[2] as usize]);
                if signed_area(a, b, c) >= 0.0 { continue; }
                let (lo, hi) = (a[1].min(b[1]).min(c[1]) - fy, a[1].max(b[1]).max(c[1]) - fy);
                if hi < 0.0 || lo > rh as f64 { continue; }
                let b0 = (lo.max(0.0) as usize / band).min(nb - 1);
                let b1 = (hi.max(0.0) as usize / band).min(nb - 1);
                for bin in &mut bins[b0..=b1] { bin.push((mi as u32, ti as u32)); }
            }
        }
        let mut depth = SDEPTH.with(|c| std::mem::take(&mut *c.borrow_mut()));
        depth.clear();
        depth.resize(rw * rh, f32::INFINITY);
        if rw > 0 {
            depth.par_chunks_mut(rw * band).enumerate().for_each(|(bi, rows)| {
                let (r0, r1) = (bi * band, ((bi + 1) * band).min(rh));
                for &(mi, ti) in &bins[bi] {
                    let t = &meshes[mi as usize].indices[3 * ti as usize..3 * ti as usize + 3];
                    let pr = &proj[mi as usize];
                    let sh = |q: [f64; 3]| [q[0] - fx, q[1] - fy, q[2]];
                    let (a, b, c) = (sh(pr[t[0] as usize]), sh(pr[t[1] as usize]), sh(pr[t[2] as usize]));
                    raster_tri(a, b, c, rw, rh, r0, r1, |x, y, w| {
                        let z = (w[0] * a[2] + w[1] * b[2] + w[2] * c[2]) as f32;
                        let i = (y - r0) * rw + x;
                        if z < rows[i] { rows[i] = z; }
                    });
                }
            });
        }
        sm.depth = depth;
        sm
    }
    fn project(&self, p: V3) -> [f64; 3] {
        let d = sub(p, self.origin);
        let s = self.res as f64 / (2.0 * self.half);
        [(dot(d, self.right) + self.half) * s, (self.half - dot(d, self.up)) * s, dot(d, self.fwd)]
    }
    /// 1 = lit, 0 = shadowed (3x3 PCF). `occupied` = [x0, y0, width, height] of the stored texels.
    fn lit(&self, p: V3, bias: f64) -> f64 {
        let q = self.project(p);
        let (cx, cy) = (q[0].floor() as i64, q[1].floor() as i64);
        let [x0, y0, rw, rh] = self.occupied;
        if cx + 1 < x0 || cx - 1 >= x0 + rw || cy + 1 < y0 || cy - 1 >= y0 + rh { return 1.0; }
        let mut lit = 0.0;
        for dy in -1..=1 { for dx in -1..=1 {
            let (x, y) = (cx + dx - x0, cy + dy - y0);
            if x < 0 || y < 0 || x >= rw || y >= rh { lit += 1.0; continue; }
            if q[2] - bias <= self.depth[(y * rw + x) as usize] as f64 { lit += 1.0; }
        } }
        lit / 9.0
    }
}

/// Edge-function rasterizer over pixel centres in rows [y0, y1); calls f(x, y, screen barycentrics).
/// Background sample: colour without shadow, and the ground point (NaN = no ground).
#[derive(Clone, Copy)]
struct Bg { c: [f32; 3], g: [f32; 3] }

/// Ground and grid depend only on the camera: computed once and reused while
/// the camera stays put (every frame of a video).
#[allow(clippy::too_many_arguments)]
fn background(cam: &Camera, w: usize, h: usize, aspect: f64, tanh: f64, fwd: V3, right: V3, up: V3, opts: &Options) -> Arc<Vec<Bg>> {
    static CACHE: std::sync::Mutex<Option<(Vec<u64>, Arc<Vec<Bg>>)>> = std::sync::Mutex::new(None);
    let key: Vec<u64> = [cam.eye[0], cam.eye[1], cam.eye[2], cam.target[0], cam.target[1], cam.target[2], cam.fov_deg, cam.far, opts.grid, w as f64, h as f64, opts.ground as u8 as f64]
        .iter().map(|v| v.to_bits()).collect();
    if let Some((k, v)) = &*CACHE.lock().unwrap() { if *k == key { return v.clone(); } }
    let px: Vec<Bg> = (0..w * h).into_par_iter().map(|i| {
        let (x, y) = (i % w, i / w);
        let sx = ((x as f64 + 0.5) / w as f64 * 2.0 - 1.0) * tanh * aspect;
        let sy = (1.0 - (y as f64 + 0.5) / h as f64 * 2.0) * tanh;
        let dir = norm(add(add(fwd, scale(right, sx)), scale(up, sy)));
        let mut c = BG;
        let mut g = [f32::NAN; 3];
        if opts.ground && dir[1] < -1e-6 {
            let t = -cam.eye[1] / dir[1];
            let gp = add(cam.eye, scale(dir, t));
            if gp[0].abs() <= 2.0 && gp[2].abs() <= 2.0 && t < cam.far {
                if opts.grid > 0.0 {
                    let px_world = t * 2.0 * tanh / h as f64 * 1.2;
                    let line = |v: f64| { let m = (v / opts.grid).round() * opts.grid; (v - m).abs() < px_world * 0.6 };
                    if line(gp[0]) || line(gp[2]) {
                        let center = gp[0].abs() < px_world || gp[2].abs() < px_world;
                        let gc = if center { 0.3185 } else { 0.4969 };
                        for k in 0..3 { c[k] = c[k] * 0.65 + gc * 0.35; }
                    }
                }
                g = gp.map(|v| v as f32);
            }
        }
        Bg { c, g }
    }).collect();
    let px = Arc::new(px);
    *CACHE.lock().unwrap() = Some((key, px.clone()));
    px
}

/// Twice the screen-space area (y down): negative for front faces (CCW in the world).
/// Meshes are closed, so culling back faces changes no pixel (checked on clay and LODs).
#[inline]
fn signed_area(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> f64 { (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]) }

fn raster_tri(a: [f64; 3], b: [f64; 3], c: [f64; 3], w: usize, h: usize, y0: usize, y1: usize, mut f: impl FnMut(usize, usize, [f64; 3])) {
    let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    if area.abs() < 1e-12 { return; }
    let minx = a[0].min(b[0]).min(c[0]).floor().max(0.0) as usize;
    let maxx = (a[0].max(b[0]).max(c[0]).ceil().max(0.0) as usize).min(w);
    let miny = (a[1].min(b[1]).min(c[1]).floor().max(0.0) as usize).max(y0);
    let maxy = (a[1].max(b[1]).max(c[1]).ceil().max(0.0) as usize).min(h).min(y1);
    if minx >= maxx || miny >= maxy { return; }
    // Edge functions as planes in (px, py), pre-divided by the area.
    let inv = 1.0 / area;
    // w0 = ((b-p) x (c-p)) / area, w1 = ((c-p) x (a-p)) / area
    let (e0x, e0y, e0c) = ((b[1] - c[1]) * inv, (c[0] - b[0]) * inv, (b[0] * c[1] - b[1] * c[0]) * inv);
    let (e1x, e1y, e1c) = ((c[1] - a[1]) * inv, (a[0] - c[0]) * inv, (c[0] * a[1] - c[1] * a[0]) * inv);
    for y in miny..maxy {
        let py = y as f64 + 0.5;
        let px0 = minx as f64 + 0.5;
        let mut w0 = e0x * px0 + e0y * py + e0c;
        let mut w1 = e1x * px0 + e1y * py + e1c;
        for x in minx..maxx {
            let w2 = 1.0 - w0 - w1;
            if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 { f(x, y, [w0, w1, w2]); }
            w0 += e0x;
            w1 += e1x;
        }
    }
}

#[derive(Clone, Copy)]
struct GPix { depth: f32, mesh: u16, tri: u32, b: [f32; 2] }
impl GPix { #[inline] fn bary(&self) -> [f32; 3] { [self.b[0], self.b[1], 1.0 - self.b[0] - self.b[1]] } }

thread_local! {
    static GBUF: std::cell::RefCell<Vec<GPix>> = const { std::cell::RefCell::new(Vec::new()) };
    static SDEPTH: std::cell::RefCell<Vec<f32>> = const { std::cell::RefCell::new(Vec::new()) };
    static SHADE: std::cell::RefCell<Vec<[f32; 3]>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub fn render(meshes: &[RenderMesh], cam: &Camera, opts: &Options) -> Image {
    render_projection(meshes, cam, opts, None)
}

/// Parallel rays over a vertical extent in scene units. The ground grid is
/// perspective-only. From directly above, screen up is -Z and right is +X.
pub fn render_orthographic(meshes: &[RenderMesh], cam: &Camera, opts: &Options, height: f64) -> Image {
    render_projection(meshes, cam, &Options { ground: false, ..opts.clone() }, Some(height))
}

fn render_projection(meshes: &[RenderMesh], cam: &Camera, opts: &Options, ortho: Option<f64>) -> Image {
    let ss = opts.supersample.max(1);
    let (w, h) = (opts.width * ss, opts.height * ss);
    let aspect = opts.width as f64 / opts.height as f64;
    let fwd = norm(sub(cam.target, cam.eye));
    let vertical = if ortho.is_some() && fwd[1].abs() > 1.0 - 1e-12 { [0., 0., -1.] } else { [0., 1., 0.] };
    let right = norm(cross(fwd, vertical));
    let up = cross(right, fwd);
    let f = ortho.map_or_else(|| 1.0 / (cam.fov_deg.to_radians() / 2.0).tan(), |height| 2.0 / height);
    // Screen coords + clip w per vertex.
    let screen: Vec<Vec<[f64; 3]>> = meshes.iter().map(|m| m.positions.chunks_exact(3).map(|p| {
        let d = sub([p[0] as f64, p[1] as f64, p[2] as f64], cam.eye);
        let z = dot(d, fwd);
        let divisor = if ortho.is_some() { 1.0 } else { z };
        let x = dot(d, right) * f / aspect / divisor;
        let y = dot(d, up) * f / divisor;
        [(x * 0.5 + 0.5) * w as f64, (0.5 - y * 0.5) * h as f64, z]
    }).collect()).collect();
    let band = 16 * ss;
    let nb = h.div_ceil(band);
    // Bin triangles to row bands once (in mesh, triangle order: depth ties stay deterministic).
    let mut bins: Vec<Vec<(u32, u32)>> = vec![vec![]; nb];
    for (mi, m) in meshes.iter().enumerate() {
        let sc = &screen[mi];
        for (ti, t) in m.indices.chunks_exact(3).enumerate() {
            let (a, b, c) = (sc[t[0] as usize], sc[t[1] as usize], sc[t[2] as usize]);
            if a[2] < cam.near || b[2] < cam.near || c[2] < cam.near { continue; }
            if signed_area(a, b, c) >= 0.0 { continue; }
            let (lo, hi) = (a[1].min(b[1]).min(c[1]), a[1].max(b[1]).max(c[1]));
            if hi < 0.0 || lo > h as f64 { continue; }
            if a[0].max(b[0]).max(c[0]) < 0.0 || a[0].min(b[0]).min(c[0]) > w as f64 { continue; }
            let b0 = (lo.max(0.0) as usize / band).min(nb - 1);
            let b1 = (hi.max(0.0) as usize / band).min(nb - 1);
            for bin in &mut bins[b0..=b1] { bin.push((mi as u32, ti as u32)); }
        }
    }
    // Shadow map first; then each row band is rasterized, shaded and resolved
    // while its buffers are in cache (no full-frame G-buffer).
    let light = norm([2.5, 4.0, 3.0]);
    let shadow = if opts.shadows { Some(ShadowMap::build(meshes, light, 2048)) } else { None };
    let bias = shadow.as_ref().map_or(0.0, |s| 2.0 * s.half * 2.5 / s.res as f64);
    let tanh = 1.0 / f;
    let bgs = background(cam, w, h, aspect, tanh, fwd, right, up, opts);
    let bgs = &bgs[..];
    let shade = |x: usize, y: usize, p: GPix| -> [f32; 3] {
        if p.mesh != u16::MAX {
            let m = &meshes[p.mesh as usize];
            let t = &m.indices[3 * p.tri as usize..3 * p.tri as usize + 3];
            let bw = p.bary().map(|v| v as f64);
            let at = |arr: &[f32], s: usize, k: usize| bw[0] * arr[s * t[0] as usize + k] as f64 + bw[1] * arr[s * t[1] as usize + k] as f64 + bw[2] * arr[s * t[2] as usize + k] as f64;
            let pos = [at(&m.positions, 3, 0), at(&m.positions, 3, 1), at(&m.positions, 3, 2)];
            let mut n = norm([at(&m.normals, 3, 0), at(&m.normals, 3, 1), at(&m.normals, 3, 2)]);
            let mut albedo = if m.colors.is_empty() { [0.26; 3] } else { [at(&m.colors, 3, 0), at(&m.colors, 3, 1), at(&m.colors, 3, 2)] };
            let mut occ = 1.0;
            if let (Some(uv), Some(tex)) = (&m.uvs, &m.textures) {
                let (u, v) = (at(uv, 2, 0), at(uv, 2, 1));
                albedo = tex.texel(&tex.base, u, v).map(|c| c as f64);
                if let Some(o) = &tex.occlusion { occ = tex.texel(o, u, v) as f64; }
                if let (Some(nm), Some(tg)) = (&tex.normal, &m.tangents) {
                    let tn = tex.texel(nm, u, v);
                    let t0 = [at(tg, 4, 0), at(tg, 4, 1), at(tg, 4, 2)];
                    let tt = norm(sub(t0, scale(n, dot(t0, n))));
                    let bt = scale(cross(n, tt), tg[4 * t[0] as usize + 3] as f64);
                    n = norm(add(add(scale(tt, tn[0] as f64), scale(bt, tn[1] as f64)), scale(n, tn[2] as f64)));
                }
            }
            if let Some(hv) = &m.heat { albedo = heat_ramp((bw[0] * hv[t[0] as usize] as f64 + bw[1] * hv[t[1] as usize] as f64 + bw[2] * hv[t[2] as usize] as f64) as f32).map(|c| c as f64); }
            // Face the camera (closed meshes; guards interpolated normals at silhouettes).
            let view = if ortho.is_some() { scale(fwd, -1.) } else { norm(sub(cam.eye, pos)) };
            if dot(n, view) < 0.0 { n = norm(add(n, scale(view, -1.2 * dot(n, view)))); }
            let hemi = lerp3(GROUND_LIGHT, SKY, 0.5 * n[1] + 0.5);
            let lit = shadow.as_ref().map_or(1.0, |s| s.lit(add(pos, scale(n, bias)), bias));
            let ndl = dot(n, light).max(0.0);
            let hv = norm(add(light, view));
            let spec = 0.04 * { let x = dot(n, hv).max(0.0); let x3 = x * x * x; let x6 = x3 * x3; x6 * x6 } * ndl * lit * 2.2;
            let k = std::f64::consts::FRAC_1_PI;
            let mut out = [0, 1, 2].map(|c| (albedo[c] * (hemi[c] * 1.6 * occ + 2.2 * ndl * lit) * k + spec) as f32);
            if opts.wire && p.bary().iter().cloned().fold(1.0f32, f32::min) < 0.04 { out = out.map(|v| v * 0.35); }
            out
        } else {
            // Background: ground plane y = 0 with grid (cached per camera) and shadow.
            let bgp = bgs[y * w + x];
            let mut c = bgp.c;
            if let (Some(s), false) = (&shadow, bgp.g[0].is_nan()) {
                let gp = bgp.g.map(|v| v as f64);
                let l = s.lit(add(gp, [0.0, bias, 0.0]), bias);
                for k in 0..3 { c[k] *= (1.0 - 0.18 * (1.0 - l)) as f32; }
            }
            c
        }
    };
    let empty = GPix { depth: f32::INFINITY, mesh: u16::MAX, tri: 0, b: [0.0; 2] };
    let (ow, oh) = (opts.width, opts.height);
    let inv = 1.0 / (ss * ss) as f32;
    let mut px = vec![[0u8; 3]; ow * oh];
    px.par_chunks_mut(ow * (band / ss)).enumerate().for_each(|(bi, out)| {
        let (y0, y1) = (bi * band, ((bi + 1) * band).min(h));
        let rows_n = y1 - y0;
        GBUF.with(|gc| SHADE.with(|lc| {
            let (mut g, mut lin) = (gc.borrow_mut(), lc.borrow_mut());
            g.clear();
            g.resize(w * rows_n, empty);
            for &(mi, ti) in &bins[bi] {
                let (m, sc) = (&meshes[mi as usize], &screen[mi as usize]);
                let t = &m.indices[3 * ti as usize..3 * ti as usize + 3];
                let (a, b, c) = (sc[t[0] as usize], sc[t[1] as usize], sc[t[2] as usize]);
                raster_tri(a, b, c, w, h, y0, y1, |x, y, s| {
                    let (z, weights) = if ortho.is_some() {
                        (s[0]*a[2] + s[1]*b[2] + s[2]*c[2], [s[0], s[1]])
                    } else {
                        // Perspective-correct barycentrics.
                        let (p0, p1, p2) = (s[0] / a[2], s[1] / b[2], s[2] / c[2]);
                        let sum = p0 + p1 + p2;
                        (1.0 / sum, [p0 / sum, p1 / sum])
                    };
                    let px = &mut g[(y - y0) * w + x];
                    if (z as f32) < px.depth {
                        *px = GPix { depth: z as f32, mesh: mi as u16, tri: ti, b: weights.map(|v| v as f32) };
                    }
                });
            }
            lin.clear();
            lin.extend((0..w * rows_n).map(|i| shade(i % w, y0 + i / w, g[i])));
            // Average supersamples in linear light, then encode once.
            for (oy, orow) in out.chunks_mut(ow).enumerate() {
                for (ox, o) in orow.iter_mut().enumerate() {
                    let mut acc = [0f32; 3];
                    for dy in 0..ss { let r = &lin[(oy * ss + dy) * w..]; for dx in 0..ss { let p = r[ox * ss + dx]; for k in 0..3 { acc[k] += p[k]; } } }
                    *o = acc.map(|v| lin_to_srgb_fast(v * inv));
                }
            }
        }));
    });
    Image { w: ow, h: oh, px }
}
