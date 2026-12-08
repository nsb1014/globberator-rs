//! dense clay ─simplify→ LOD0 ─xatlas→ LOD0 (UV) ─simplify→ LOD1, LOD2.
//! LOD0 vertices are dense vertices (exact skin weights). Smaller LODs keep
//! UV seams because meshopt treats co-located vertices as attribute seams.
use anyhow::{bail, Result};
use serde_json::{json, Value};

#[derive(Clone, Debug)]
pub struct Lod {
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    pub uvs: Vec<f32>,
    pub indices: Vec<u32>,
    pub skin_index: Vec<u16>,
    pub skin_weight: Vec<f32>,
    pub source: Vec<u32>,
    pub group: Vec<u32>,
    pub tangents: Vec<f32>,
}

pub struct Atlas { pub info: Value }

pub struct Dense<'a> { pub positions: &'a [f32], pub normals: &'a [f32], pub indices: &'a [u32], pub skin_index: &'a [u16], pub skin_weight: &'a [f32] }

fn simplify(indices: &[u32], positions: &[f32], normals: &[f32], target_tris: usize) -> Vec<u32> {
    if indices.len() / 3 <= target_tris { return indices.to_vec(); }
    let bytes: &[u8] = unsafe { std::slice::from_raw_parts(positions.as_ptr() as *const u8, positions.len() * 4) };
    let adapter = meshopt::VertexDataAdapter::new(bytes, 12, 0).expect("vertex adapter");
    let locks = vec![false; positions.len() / 3];
    meshopt::simplify_with_attributes_and_locks(indices, &adapter, normals, &[0.25, 0.25, 0.25], 12, &locks,
        target_tris * 3, 1.0, meshopt::SimplifyOptions::empty(), None)
}

fn compact(indices: &[u32]) -> (Vec<u32>, Vec<u32>) {
    let max = indices.iter().copied().max().unwrap_or(0) as usize;
    let mut map = vec![u32::MAX; max + 1];
    let mut remap = vec![];
    let out = indices.iter().map(|&v| {
        if map[v as usize] == u32::MAX { map[v as usize] = remap.len() as u32; remap.push(v); }
        map[v as usize]
    }).collect();
    (out, remap)
}

fn gather<T: Copy>(src: &[T], remap: &[u32], size: usize) -> Vec<T> {
    let mut out = Vec::with_capacity(remap.len() * size);
    for &i in remap { out.extend_from_slice(&src[i as usize * size..i as usize * size + size]); }
    out
}

/// Smooth normals accumulated per weld group so both sides of a UV seam match.
/// Area-weighted normals shared across UV seams (by `group`). A vertex whose
/// faces cancel (or that has none) keeps its `fallback` normal: a zero normal
/// is invalid glTF.
pub fn welded_normals(positions: &[f32], indices: &[u32], group: &[u32], fallback: &[f32]) -> Vec<f32> {
    let groups = group.iter().copied().max().unwrap_or(0) as usize + 1;
    let mut acc = vec![0f64; groups * 3];
    for t in indices.chunks_exact(3) {
        let p = |i: u32| { let i = 3 * i as usize; [positions[i] as f64, positions[i + 1] as f64, positions[i + 2] as f64] };
        let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
        let u = gb_core::sub(b, a);
        let v = gb_core::sub(c, a);
        let n = gb_core::cross(u, v);
        for &vi in t { let g = group[vi as usize] as usize; for k in 0..3 { acc[3 * g + k] += n[k]; } }
    }
    group.iter().enumerate().flat_map(|(v, &g)| {
        let g = g as usize;
        let a = [acc[3 * g], acc[3 * g + 1], acc[3 * g + 2]];
        let n = if gb_core::len(a) > 1e-30 { gb_core::norm(a) } else { gb_core::norm([fallback[3 * v] as f64, fallback[3 * v + 1] as f64, fallback[3 * v + 2] as f64]) };
        [n[0] as f32, n[1] as f32, n[2] as f32]
    }).collect()
}

pub fn build_lods(dense: &Dense, targets: &[usize], resolution: u32) -> Result<(Vec<Lod>, Atlas)> {
    let padding = (resolution as f64 / 256.0).round().max(2.0) as u32;
    let lod0 = simplify(dense.indices, dense.positions, dense.normals, targets[0]);
    let (base_idx, base_remap) = compact(&lod0);
    let base_pos = gather(dense.positions, &base_remap, 3);
    let base_nrm = gather(dense.normals, &base_remap, 3);

    let decl = xatlas_rs_v2::MeshDecl {
        vertex_position_data: xatlas_rs_v2::MeshData::Contiguous(&base_pos),
        vertex_normal_data: Some(xatlas_rs_v2::MeshData::Contiguous(&base_nrm)),
        index_data: Some(xatlas_rs_v2::IndexData::U32(&base_idx)),
        face_count: (base_idx.len() / 3) as u32,
        ..Default::default()
    };
    let mut atlas = xatlas_rs_v2::Xatlas::new();
    if let Err(e) = atlas.add_mesh(&decl) { bail!("xatlas addMesh failed ({e:?})"); }
    atlas.generate(&xatlas_rs_v2::ChartOptions::default(), &xatlas_rs_v2::PackOptions {
        resolution, padding, bilinear: true, block_align: false, brute_force: false, ..Default::default()
    });
    let (w, h, atlases, charts) = (atlas.width(), atlas.height(), atlas.atlas_count(), atlas.chart_count());
    let size = w.max(h).max(1) as f32;
    let meshes = atlas.meshes();
    let m = &meshes[0];
    let xref: Vec<u32> = m.vertex_array.iter().map(|v| v.xref).collect();
    let uvs: Vec<f32> = m.vertex_array.iter().flat_map(|v| [v.uv[0] / size, v.uv[1] / size]).collect();
    let uv_idx = m.index_array.to_vec();
    drop(meshes);
    if atlases > 1 { bail!("UV atlas overflowed into {atlases} pages; raise the texture resolution"); }
    let info = json!({"width": w, "height": h, "charts": charts, "atlases": atlases, "resolution": resolution, "padding": padding});

    let source: Vec<u32> = xref.iter().map(|&b| base_remap[b as usize]).collect();
    let positions = gather(dense.positions, &source, 3);
    let normals = welded_normals(&positions, &uv_idx, &xref, &gather(dense.normals, &source, 3));
    let full = Lod {
        skin_index: gather(dense.skin_index, &source, 4), skin_weight: gather(dense.skin_weight, &source, 4),
        positions, normals, uvs, indices: uv_idx, source, group: xref, tangents: vec![],
    };
    let mut lods = vec![full.clone()];
    for &t in &targets[1..] {
        let idx = simplify(&full.indices, &full.positions, &full.normals, t);
        let (ci, remap) = compact(&idx);
        let positions = gather(&full.positions, &remap, 3);
        let group = gather(&full.group, &remap, 1);
        let normals = welded_normals(&positions, &ci, &group, &gather(&full.normals, &remap, 3));
        lods.push(Lod {
            uvs: gather(&full.uvs, &remap, 2), skin_index: gather(&full.skin_index, &remap, 4),
            skin_weight: gather(&full.skin_weight, &remap, 4), source: gather(&full.source, &remap, 1),
            positions, normals, indices: ci, group, tangents: vec![],
        });
    }
    Ok((lods, Atlas { info }))
}
