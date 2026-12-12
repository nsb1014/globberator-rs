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

// Cube faces as corner cycles, for splitting a cell's crossing edges into surface pieces.
const FACES: [[usize; 4]; 6] = [
    [0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5],
];

/// For each corner sign mask: the surface piece of each crossing edge (255 where the
/// edge does not cross) and the number of pieces. Crossing edges on a face join one
/// piece; on a face whose inside corners sit diagonally, the inside corners are kept
/// apart. Two cells sharing a face see the same values and make the same choice, so
/// every mesh edge has exactly two faces. Pieces are numbered by their first edge.
struct Pieces { edge: [[u8; 12]; 256], count: [u8; 256] }

fn pieces() -> &'static Pieces {
    static TABLE: std::sync::OnceLock<Pieces> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let edge_of = |a: usize, b: usize| EDGES.iter().position(|e| (e[0] == a && e[1] == b) || (e[0] == b && e[1] == a)).unwrap();
        let mut t = Pieces { edge: [[255; 12]; 256], count: [0; 256] };
        for mask in 0..256usize {
            let inside = |c: usize| (mask >> c) & 1 == 1;
            let mut parent: [usize; 12] = std::array::from_fn(|i| i);
            fn find(p: &mut [usize; 12], mut i: usize) -> usize { while p[i] != i { p[i] = p[p[i]]; i = p[i]; } i }
            for face in FACES {
                let crossing: Vec<usize> = (0..4).filter(|&k| inside(face[k]) != inside(face[(k + 1) % 4])).collect();
                let edges: Vec<usize> = crossing.iter().map(|&k| edge_of(face[k], face[(k + 1) % 4])).collect();
                let pairs: Vec<(usize, usize)> = match edges.len() {
                    2 => vec![(edges[0], edges[1])],
                    // Four crossings: pair the two edges around each inside corner.
                    4 => {
                        let k0 = if inside(face[1]) { 1 } else { 0 };
                        // Edge k runs face[k] -> face[k+1]; corner face[k0] lies between edges k0-1 and k0.
                        let around = |c: usize| (edge_of(face[(c + 3) % 4], face[c]), edge_of(face[c], face[(c + 1) % 4]));
                        vec![around(k0), around(k0 + 2)]
                    }
                    _ => vec![],
                };
                for (a, b) in pairs { let (ra, rb) = (find(&mut parent, a), find(&mut parent, b)); parent[ra] = rb; }
            }
            let mut ids = [255u8; 12];
            let mut next = 0u8;
            for (e, &[a, b]) in EDGES.iter().enumerate() {
                if inside(a) == inside(b) { continue; }
                let root = find(&mut parent, e);
                if ids[root] == 255 { ids[root] = next; next += 1; }
                t.edge[mask][e] = ids[root];
            }
            t.count[mask] = next;
        }
        t
    })
}

/// Positions (f32 xyz) and CCW-from-outside quads. The surface is closed, and
/// every edge and vertex is manifold.
pub fn surface_nets(grid: &Grid) -> (Vec<f32>, Vec<u32>) {
    let (mut positions, mut quads) = match &grid.bricks {
        Some(bricks) => brick_nets(grid, bricks),
        None => dense_nets(grid),
    };
    split_pinches(&mut positions, &mut quads);
    (positions, quads)
}

/// Gives each fan of quads around a vertex its own copy of the vertex. Fans are
/// joined across edges with exactly two oppositely wound quads, so a vertex where
/// two sheets touch (rare once cells hold one vertex per surface piece: an
/// ambiguous face whose sheets also meet inside both cells) becomes two.
fn split_pinches(positions: &mut Vec<f32>, quads: &mut [u32]) {
    let mut edges: Vec<(u32, u32, u32)> = (0..quads.len() as u32)
        .map(|c| {
            let (a, b) = (quads[c as usize], quads[next_corner(c as usize)]);
            (a.min(b), a.max(b), c)
        })
        .collect();
    edges.sort_unstable();
    let mut parent: Vec<u32> = (0..quads.len() as u32).collect();
    fn find(parent: &mut [u32], mut c: u32) -> u32 {
        while parent[c as usize] != c {
            parent[c as usize] = parent[parent[c as usize] as usize];
            c = parent[c as usize];
        }
        c
    }
    for group in edges.chunk_by(|x, y| (x.0, x.1) == (y.0, y.1)) {
        let &[(_, _, c1), (_, _, c2)] = group else { continue };
        let (c1, c2) = (c1 as usize, c2 as usize);
        if quads[c1] != quads[next_corner(c2)] { continue; }
        // c1 runs a->b and c2 runs b->a: join the two a corners and the two b corners.
        for (x, y) in [(c1, next_corner(c2)), (next_corner(c1), c2)] {
            let (rx, ry) = (find(&mut parent, x as u32), find(&mut parent, y as u32));
            if rx != ry { parent[rx.max(ry) as usize] = rx.min(ry); }
        }
    }
    let mut owner = vec![u32::MAX; positions.len() / 3];
    let mut copies: std::collections::HashMap<u32, u32> = std::collections::HashMap::new();
    for (c, corner) in quads.iter_mut().enumerate() {
        let root = find(&mut parent, c as u32);
        let v = *corner as usize;
        if owner[v] == u32::MAX { owner[v] = root; }
        if owner[v] == root { continue; }
        let id = *copies.entry(root).or_insert_with(|| {
            positions.extend_from_within(3 * v..3 * v + 3);
            (positions.len() / 3 - 1) as u32
        });
        *corner = id;
    }
}

fn next_corner(c: usize) -> usize { c - c % 4 + (c + 1) % 4 }

fn dense_nets(grid: &Grid) -> (Vec<f32>, Vec<u32>) {
    let [nx, ny, nz] = grid.dims;
    let (cx, cy) = (nx - 1, ny - 1);
    let values = &grid.values;
    let table = pieces();
    let mut cell_vertex = vec![u32::MAX; cx * cy * (nz - 1)];
    let mut cell_mask = vec![0u8; cx * cy * (nz - 1)];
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
                let c = x + cx * (y + cy * z);
                cell_vertex[c] = (positions.len() / 3) as u32;
                cell_mask[c] = mask as u8;
                push_vertices(&mut positions, grid, [x, y, z], mask, &f, table);
            }
        }
    }
    // The vertex of the piece that grid edge `e` (cell edge index) belongs to.
    let cell = |x: usize, y: usize, z: usize, e: usize| {
        let c = x + cx * (y + cy * z);
        cell_vertex[c] + table.edge[cell_mask[c] as usize][e] as u32
    };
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
                    emit(inside, cell(x, y - 1, z - 1, 3), cell(x, y, z - 1, 2), cell(x, y, z, 0), cell(x, y - 1, z, 1));
                }
                if inside != (values[i0 + nx] < 0.0) {
                    emit(inside, cell(x - 1, y, z - 1, 7), cell(x - 1, y, z, 5), cell(x, y, z, 4), cell(x, y, z - 1, 6));
                }
                if inside != (values[i0 + nx * ny] < 0.0) {
                    emit(inside, cell(x - 1, y - 1, z, 11), cell(x, y - 1, z, 10), cell(x, y, z, 8), cell(x - 1, y, z, 9));
                }
            }
        }
    }
    (positions, quads)
}

/// One vertex per surface piece of the cell, in piece order.
#[inline]
fn push_vertices(out: &mut Vec<f32>, grid: &Grid, cell: [usize; 3], mask: u32, f: &[f64; 8], table: &Pieces) {
    let n = table.count[mask as usize];
    if n == 1 {
        out.extend(vertex(grid, cell, mask, f, None));
    } else {
        for piece in 0..n { out.extend(vertex(grid, cell, mask, f, Some((&table.edge[mask as usize], piece)))); }
    }
}

#[inline]
fn vertex(grid: &Grid, [x, y, z]: [usize; 3], mask: u32, f: &[f64; 8], piece: Option<(&[u8; 12], u8)>) -> [f32; 3] {
    let (mut sx, mut sy, mut sz, mut count) = (0.0, 0.0, 0.0, 0.0);
    for (e, [i, j]) in EDGES.into_iter().enumerate() {
        if (mask >> i) & 1 == (mask >> j) & 1 {
            continue;
        }
        if let Some((ids, p)) = piece { if ids[e] != p { continue; } }
        let t = f[i] / (f[i] - f[j]);
        let (a, b) = (CORNERS[i], CORNERS[j]);
        sx += a[0] as f64 + (b[0] as f64 - a[0] as f64) * t;
        sy += a[1] as f64 + (b[1] as f64 - a[1] as f64) * t;
        sz += a[2] as f64 + (b[2] as f64 - a[2] as f64) * t;
        count += 1.0;
    }
    [
        (grid.origin[0] + (x as f64 + sx / count) * grid.voxel) as f32,
        (grid.origin[1] + (y as f64 + sy / count) * grid.voxel) as f32,
        (grid.origin[2] + (z as f64 + sz / count) * grid.voxel) as f32,
    ]
}

// Cell and quad order match the dense traversal. Only the preceding and
// current z slice of vertex IDs can participate in the next three quads.
fn brick_nets(grid: &Grid, bricks: &crate::sparse::Bricks) -> (Vec<f32>, Vec<u32>) {
    use crate::sparse::{B, W};
    if bricks.values.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let [nx, ny, nz] = grid.dims;
    let [bx, by, _] = bricks.dims;
    let cx = nx - 1;
    let table = pieces();
    let mut old = vec![u32::MAX; cx * (ny - 1)];
    let mut row = old.clone();
    let mut old_mask = vec![0u8; cx * (ny - 1)];
    let mut row_mask = old_mask.clone();
    let mut pos = Vec::new();
    let mut quads = Vec::new();
    let offsets = CORNERS.map(|c| c[0] + W * (c[1] + W * c[2]));
    for z in 0..nz - 1 {
        for y in 0..ny - 1 {
            let span = ((z / B) * by + y / B) * bx;
            for (col, brick) in bricks.values[span..span + bx].iter().enumerate() {
                let Some(v) = brick else {
                    continue;
                };
                let start = col * B;
                for x in start..(start + B).min(cx) {
                    let base = x - start + W * (y % B + W * (z % B));
                    let f = offsets.map(|off| v[base + off] as f64);
                    let mut mask = 0u32;
                    for (i, &s) in f.iter().enumerate() {
                        if s < 0. {
                            mask |= 1 << i;
                        }
                    }
                    if mask == 0 || mask == 255 {
                        continue;
                    }
                    let j = y * cx + x;
                    row[j] = (pos.len() / 3) as u32;
                    row_mask[j] = mask as u8;
                    push_vertices(&mut pos, grid, [x, y, z], mask, &f, table);
                    if x == 0 || y == 0 || z == 0 {
                        continue;
                    }
                    let inside = mask & 1 != 0;
                    let o = |k: usize, e: usize| old[k] + table.edge[old_mask[k] as usize][e] as u32;
                    let r = |k: usize, e: usize| row[k] + table.edge[row_mask[k] as usize][e] as u32;
                    let mut emit =
                        |a, b, c, d| quads.extend(if inside { [a, b, c, d] } else { [a, d, c, b] });
                    if inside != (mask & 2 != 0) {
                        emit(o(j - cx, 3), o(j, 2), r(j, 0), r(j - cx, 1));
                    }
                    if inside != (mask & 4 != 0) {
                        emit(o(j - 1, 7), r(j - 1, 5), r(j, 4), o(j, 6));
                    }
                    if inside != (mask & 16 != 0) {
                        emit(r(j - 1 - cx, 11), r(j - cx, 10), r(j, 8), r(j - 1, 9));
                    }
                }
            }
        }
        std::mem::swap(&mut row, &mut old);
        std::mem::swap(&mut row_mask, &mut old_mask);
    }
    (pos, quads)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Bounds, Prim};
    use std::collections::HashMap;

    /// Random inside/outside voxels inside two outside layers (the quad loops skip
    /// the first layer, and sampled fields are padded well beyond that). Full of the
    /// ambiguous cells that used to share one vertex between two sheets.
    fn noisy_grid(n: usize, seed: u64) -> Grid {
        let mut state = seed;
        let mut values = vec![1.0f32; n * n * n];
        for z in 2..n - 2 {
            for y in 2..n - 2 {
                for x in 2..n - 2 {
                    state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    let r = ((state >> 33) as f32) / (1u64 << 31) as f32;
                    values[x + n * (y + n * z)] = r - 0.55;
                }
            }
        }
        Grid { origin: [0.0; 3], dims: [n, n, n], voxel: 1.0, values, bricks: None }
    }

    /// Directed use counts per undirected triangle edge.
    fn edge_uses(tris: &[u32]) -> HashMap<(u32, u32), (u32, u32)> {
        let mut edges: HashMap<(u32, u32), (u32, u32)> = HashMap::new();
        for t in tris.chunks_exact(3) {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                let e = edges.entry((a.min(b), a.max(b))).or_default();
                if a < b { e.0 += 1 } else { e.1 += 1 }
            }
        }
        edges
    }

    /// Asserts every vertex's triangles form a single fan.
    fn assert_single_fans(tris: &[u32], what: &str) {
        let mut around: HashMap<u32, Vec<(u32, u32)>> = HashMap::new();
        for t in tris.chunks_exact(3) {
            for k in 0..3 { around.entry(t[k]).or_default().push((t[(k + 1) % 3], t[(k + 2) % 3])); }
        }
        for (v, fan) in around {
            // Walk next-vertex links once around the vertex: a single cycle covers every triangle.
            let next: HashMap<u32, u32> = fan.iter().copied().collect();
            let (mut at, mut steps) = (fan[0].0, 0);
            loop {
                at = next[&at];
                steps += 1;
                if at == fan[0].0 || steps > fan.len() { break; }
            }
            assert_eq!(steps, fan.len(), "{what}: vertex {v} joins more than one fan");
        }
    }

    #[test]
    fn noise_surface_is_manifold() {
        for seed in 1..6 {
            let grid = noisy_grid(16, seed);
            let (positions, quads) = surface_nets(&grid);
            let tris = triangulate(&positions, &quads);
            assert!(!tris.is_empty());
            let edges = edge_uses(&tris);
            for (edge, uses) in edges {
                assert_eq!(uses, (1, 1), "seed {seed}: edge {edge:?} is not shared by exactly two consistently wound faces");
            }
            assert_single_fans(&tris, &format!("seed {seed}"));
        }
    }

    #[test]
    fn near_touching_blobs_are_manifold() {
        // Lobes that kiss and pass close at several offsets, as legs and ears do:
        // the cases where the single-vertex mesher used to pinch two sheets together.
        let axes = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
        let mut prims = vec![Prim::ellipsoid([0.; 3], axes, [0.5, 0.3, 0.3])];
        for k in 0..6 {
            let gap = 0.004 * k as f64;
            let x = -0.4 + 0.16 * k as f64;
            prims.push(Prim::round_cone([x, -0.3 - gap, 0.1], [x + 0.05, -0.75, 0.2], 0.07, 0.05));
            prims.push(Prim::round_cone([x + 0.03, -0.31 - gap, -0.12], [x - 0.04, -0.78, -0.2], 0.07, 0.05));
        }
        let bounds = Bounds { min: [-0.8, -1.0, -0.6], max: [0.8, 0.5, 0.6] };
        for voxel in [0.021, 0.027, 0.033] {
            let mut grid = Grid::new(bounds, voxel).unwrap();
            grid.sample(&prims, &[]).unwrap();
            let mesh = mesh_field(&grid, 0);
            assert!(!mesh.indices.is_empty());
            for (edge, uses) in edge_uses(&mesh.indices) {
                assert_eq!(uses, (1, 1), "voxel {voxel}: edge {edge:?} is not shared by exactly two consistently wound faces");
            }
            assert_single_fans(&mesh.indices, &format!("voxel {voxel}"));
        }
    }

    #[test]
    fn single_piece_cells_keep_one_vertex() {
        let t = pieces();
        assert_eq!(t.count[0], 0);
        assert_eq!(t.count[255], 0);
        assert_eq!(t.count[1], 1);
        // Two inside corners diagonal on the z=0 face: two pieces.
        assert_eq!(t.count[0b0000_1001], 2);
        // Opposite corners of the cube: two pieces.
        assert_eq!(t.count[0b1000_0001], 2);
    }
}
