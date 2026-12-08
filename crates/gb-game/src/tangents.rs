//! MikkTSpace tangents in the glTF convention (sign flipped as three.js does).
struct G<'a> { p: &'a [f32], n: &'a [f32], uv: &'a [f32], idx: &'a [u32], out: Vec<[f32; 4]> }

impl mikktspace::Geometry for G<'_> {
    fn num_faces(&self) -> usize { self.idx.len() / 3 }
    fn num_vertices_of_face(&self, _: usize) -> usize { 3 }
    fn position(&self, f: usize, v: usize) -> [f32; 3] { let i = self.idx[3 * f + v] as usize; [self.p[3 * i], self.p[3 * i + 1], self.p[3 * i + 2]] }
    fn normal(&self, f: usize, v: usize) -> [f32; 3] { let i = self.idx[3 * f + v] as usize; [self.n[3 * i], self.n[3 * i + 1], self.n[3 * i + 2]] }
    fn tex_coord(&self, f: usize, v: usize) -> [f32; 2] { let i = self.idx[3 * f + v] as usize; [self.uv[2 * i], self.uv[2 * i + 1]] }
    fn set_tangent_encoded(&mut self, t: [f32; 4], f: usize, v: usize) { self.out[3 * f + v] = t; }
}

/// Per-vertex tangents (first corner wins) and the count of split corners.
pub fn mikk_tangents(positions: &[f32], normals: &[f32], uvs: &[f32], indices: &[u32]) -> (Vec<f32>, usize) {
    let mut g = G { p: positions, n: normals, uv: uvs, idx: indices, out: vec![[1.0, 0.0, 0.0, 1.0]; indices.len()] };
    mikktspace::generate_tangents(&mut g);
    let count = positions.len() / 3;
    let mut out = vec![0f32; count * 4];
    let mut seen = vec![false; count];
    let mut split = 0;
    for (c, &v) in indices.iter().enumerate() {
        let v = v as usize;
        let [x, y, z, w] = g.out[c];
        let w = -w;
        if !seen[v] {
            seen[v] = true;
            // Degenerate UV corners can yield a zero tangent: use any unit vector
            // perpendicular to the normal instead.
            let l = (x * x + y * y + z * z).sqrt();
            let [x, y, z] = if l > 1e-6 { [x / l, y / l, z / l] } else {
                let n = [normals[3 * v] as f64, normals[3 * v + 1] as f64, normals[3 * v + 2] as f64];
                let base = if n[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
                let t = gb_core::norm(gb_core::sub(base, gb_core::scale(n, gb_core::dot(base, n))));
                [t[0] as f32, t[1] as f32, t[2] as f32]
            };
            out[4 * v..4 * v + 4].copy_from_slice(&[x, y, z, if w < 0.0 { -1.0 } else { 1.0 }]);
        } else if (out[4 * v] - x).abs() + (out[4 * v + 1] - y).abs() + (out[4 * v + 2] - z).abs() > 1e-3 { split += 1; }
    }
    for v in 0..count { if !seen[v] { out[4 * v] = 1.0; out[4 * v + 3] = 1.0; } }
    (out, split)
}
