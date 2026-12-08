//! Naive surface nets, Taubin smoothing, shorter-diagonal triangulation.
use crate::field::Grid;

const CORNERS: [[usize; 3]; 8] = [
    [0, 0, 0], [1, 0, 0], [0, 1, 0], [1, 1, 0],
    [0, 0, 1], [1, 0, 1], [0, 1, 1], [1, 1, 1],
];
const EDGES: [[usize; 2]; 12] = [
    [0, 1], [2, 3], [4, 5], [6, 7],
    [0, 2], [1, 3], [4, 6], [5, 7],
    [0, 4], [1, 5], [2, 6], [3, 7],
];

/// Positions (f32 xyz) and CCW-from-outside quads.
pub fn surface_nets(grid: &Grid) -> (Vec<f32>, Vec<u32>) {
    let [nx, ny, nz] = grid.dims;
    let (cx, cy) = (nx - 1, ny - 1);
    let values = &grid.values;
    let mut cell_vertex = vec![u32::MAX; cx * cy * (nz - 1)];
    let offsets: Vec<usize> = CORNERS.iter().map(|c| c[0] + nx * (c[1] + ny * c[2])).collect();
    let mut positions: Vec<f32> = Vec::new();
    let mut f = [0f64; 8];
    for z in 0..nz - 1 {
        for y in 0..ny - 1 {
            for x in 0..nx - 1 {
                let base = x + nx * (y + ny * z);
                let mut mask = 0u32;
                for i in 0..8 {
                    f[i] = values[base + offsets[i]] as f64;
                    if f[i] < 0.0 { mask |= 1 << i; }
                }
                if mask == 0 || mask == 255 { continue; }
                let (mut sx, mut sy, mut sz, mut count) = (0.0, 0.0, 0.0, 0.0);
                for [i, j] in EDGES {
                    if (mask >> i) & 1 == (mask >> j) & 1 { continue; }
                    let t = f[i] / (f[i] - f[j]);
                    let (a, b) = (CORNERS[i], CORNERS[j]);
                    sx += a[0] as f64 + (b[0] as f64 - a[0] as f64) * t;
                    sy += a[1] as f64 + (b[1] as f64 - a[1] as f64) * t;
                    sz += a[2] as f64 + (b[2] as f64 - a[2] as f64) * t;
                    count += 1.0;
                }
                cell_vertex[x + cx * (y + cy * z)] = (positions.len() / 3) as u32;
                positions.push((grid.origin[0] + (x as f64 + sx / count) * grid.voxel) as f32);
                positions.push((grid.origin[1] + (y as f64 + sy / count) * grid.voxel) as f32);
                positions.push((grid.origin[2] + (z as f64 + sz / count) * grid.voxel) as f32);
            }
        }
    }
    let cell = |x: usize, y: usize, z: usize| cell_vertex[x + cx * (y + cy * z)];
    let mut quads = Vec::new();
    let mut emit = |inside: bool, a: u32, b: u32, c: u32, d: u32| {
        if inside { quads.extend_from_slice(&[a, b, c, d]) } else { quads.extend_from_slice(&[a, d, c, b]) }
    };
    for z in 1..nz - 1 {
        for y in 1..ny - 1 {
            for x in 1..nx - 1 {
                let i0 = x + nx * (y + ny * z);
                let inside = values[i0] < 0.0;
                if inside != (values[i0 + 1] < 0.0) {
                    emit(inside, cell(x, y - 1, z - 1), cell(x, y, z - 1), cell(x, y, z), cell(x, y - 1, z));
                }
                if inside != (values[i0 + nx] < 0.0) {
                    emit(inside, cell(x - 1, y, z - 1), cell(x - 1, y, z), cell(x, y, z), cell(x, y, z - 1));
                }
                if inside != (values[i0 + nx * ny] < 0.0) {
                    emit(inside, cell(x - 1, y - 1, z), cell(x, y - 1, z), cell(x, y, z), cell(x - 1, y, z));
                }
            }
        }
    }
    (positions, quads)
}

/// Deduplicated vertex adjacency (CSR) from quads, neighbour order as first seen.
pub fn quad_adjacency(n: usize, quads: &[u32]) -> (Vec<u32>, Vec<u32>) {
    let mut degree = vec![0u32; n + 1];
    for q in quads.chunks_exact(4) {
        for e in 0..4 {
            let (a, b) = (q[e] as usize, q[(e + 1) & 3] as usize);
            degree[a + 1] += 1;
            degree[b + 1] += 1;
        }
    }
    for i in 0..n { degree[i + 1] += degree[i]; }
    let mut fill = degree.clone();
    let mut nb = vec![0u32; degree[n] as usize];
    for q in quads.chunks_exact(4) {
        for e in 0..4 {
            let (a, b) = (q[e], q[(e + 1) & 3]);
            nb[fill[a as usize] as usize] = b; fill[a as usize] += 1;
            nb[fill[b as usize] as usize] = a; fill[b as usize] += 1;
        }
    }
    let mut offsets = vec![0u32; n + 1];
    let mut unique = Vec::with_capacity(nb.len() / 2);
    for v in 0..n {
        offsets[v] = unique.len() as u32;
        let start = unique.len();
        for k in degree[v]..degree[v + 1] {
            let u = nb[k as usize];
            if !unique[start..].contains(&u) { unique.push(u); }
        }
    }
    offsets[n] = unique.len() as u32;
    (offsets, unique)
}

/// Taubin λ|μ smoothing in place (f32 storage, f64 sums).
pub fn taubin(positions: &mut [f32], adj: &(Vec<u32>, Vec<u32>), iterations: usize, lambda: f64, mu: f64) {
    let (offsets, nb) = adj;
    let n = positions.len() / 3;
    let mut tmp = vec![0f32; positions.len()];
    let mut step = |pos: &mut [f32], factor: f64| {
        for v in 0..n {
            let (s, e) = (offsets[v] as usize, offsets[v + 1] as usize);
            if e == s {
                tmp[3 * v..3 * v + 3].copy_from_slice(&pos[3 * v..3 * v + 3]);
                continue;
            }
            let mut acc = [0f64; 3];
            for &u in &nb[s..e] {
                let u = u as usize;
                for c in 0..3 { acc[c] += pos[3 * u + c] as f64; }
            }
            let inv = 1.0 / (e - s) as f64;
            for c in 0..3 {
                let p = pos[3 * v + c] as f64;
                tmp[3 * v + c] = (p + factor * (acc[c] * inv - p)) as f32;
            }
        }
        pos.copy_from_slice(&tmp);
    };
    for _ in 0..iterations {
        step(positions, lambda);
        step(positions, mu);
    }
}

pub fn triangulate(positions: &[f32], quads: &[u32]) -> Vec<u32> {
    let d2 = |a: u32, b: u32| {
        let (a, b) = (3 * a as usize, 3 * b as usize);
        let x = positions[a] as f64 - positions[b] as f64;
        let y = positions[a + 1] as f64 - positions[b + 1] as f64;
        let z = positions[a + 2] as f64 - positions[b + 2] as f64;
        x * x + y * y + z * z
    };
    let mut out = Vec::with_capacity(quads.len() / 4 * 6);
    for q in quads.chunks_exact(4) {
        let (a, b, c, d) = (q[0], q[1], q[2], q[3]);
        if d2(a, c) <= d2(b, d) { out.extend_from_slice(&[a, b, c, a, c, d]) } else { out.extend_from_slice(&[a, b, d, b, c, d]) }
    }
    out
}

pub fn signed_volume(positions: &[f32], indices: &[u32]) -> f64 {
    let mut v = 0.0;
    for t in indices.chunks_exact(3) {
        let p = |i: u32| { let i = 3 * i as usize; [positions[i] as f64, positions[i + 1] as f64, positions[i + 2] as f64] };
        let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
        v += a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0]) + a[2] * (b[0] * c[1] - b[1] * c[0]);
    }
    v / 6.0
}

pub struct ClayMesh { pub positions: Vec<f32>, pub indices: Vec<u32>, pub quad_count: usize }

pub fn mesh_field(grid: &Grid, smoothing: usize) -> ClayMesh {
    let (mut positions, quads) = surface_nets(grid);
    if smoothing > 0 {
        let adj = quad_adjacency(positions.len() / 3, &quads);
        taubin(&mut positions, &adj, smoothing, 0.5, -0.53);
    }
    let indices = triangulate(&positions, &quads);
    ClayMesh { positions, indices, quad_count: quads.len() / 4 }
}
