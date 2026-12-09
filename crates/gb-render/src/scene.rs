//! Renderable scenes: an assembled asset posed at a clip time, or an exported
//! GLB (skinned and animated from the file itself, so deliverables are
//! checked exactly as an engine would load them).
use crate::raster::{RenderMesh, Textures};
use anyhow::{anyhow, bail, Result};
use gb_core::math::*;
use gb_gltf::Glb;
use gb_motion::{pose_at, skin_vertices, Clip};
use gb_rig::Asset;
use std::sync::Arc;

pub struct Scene {
    pub meshes: Vec<RenderMesh>,
    /// World positions of named joints in this pose.
    pub joints: Vec<(String, V3)>,
}

impl Scene {
    pub fn bounds(&self) -> (V3, V3) {
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for m in &self.meshes { for p in m.positions.chunks_exact(3) { for k in 0..3 { lo[k] = lo[k].min(p[k] as f64); hi[k] = hi[k].max(p[k] as f64); } } }
        (lo, hi)
    }
    pub fn joint(&self, name: &str) -> Option<V3> { self.joints.iter().find(|(n, _)| n == name).map(|j| j.1) }
    pub fn joint_names(&self) -> Vec<String> { self.joints.iter().map(|(n, _)| n.clone()).collect() }
}

/// Asset at time t of a clip (None = rest), optionally as a weight heat map of one bone.
pub fn from_asset(asset: &Asset, clip: Option<&Clip>, t: f64, heat_bone: Option<&str>) -> Result<Scene> {
    let (wq, wp) = pose_at(asset, clip, t);
    let (positions, normals) = skin_vertices(asset, &wq, &wp);
    let heat = match heat_bone {
        Some(b) => {
            let bi = *asset.bone_index.get(b).ok_or_else(|| anyhow!("no bone {b}"))? as u16;
            Some((0..asset.vertex_count()).map(|v| (0..4).filter(|&k| asset.skin_index[4 * v + k] == bi).map(|k| asset.skin_weight[4 * v + k]).sum()).collect())
        }
        None => None,
    };
    Ok(Scene {
        meshes: vec![RenderMesh { positions, normals, colors: asset.colors.clone(), indices: asset.indices.clone(), heat, ..Default::default() }],
        joints: asset.bones.iter().zip(&wp).map(|(b, p)| (b.name.clone(), *p)).collect(),
    })
}

type M4 = [f64; 16];
fn m_mul(a: &M4, b: &M4) -> M4 {
    let mut o = [0.0; 16];
    for c in 0..4 { for r in 0..4 { o[c * 4 + r] = (0..4).map(|k| a[k * 4 + r] * b[c * 4 + k]).sum(); } }
    o
}
fn m_trs(t: V3, q: Quat, s: V3) -> M4 {
    let m = quat_to_mat3(q);
    [m[0] * s[0], m[1] * s[0], m[2] * s[0], 0.0, m[3] * s[1], m[4] * s[1], m[5] * s[1], 0.0, m[6] * s[2], m[7] * s[2], m[8] * s[2], 0.0, t[0], t[1], t[2], 1.0]
}
fn m_point(m: &M4, p: V3) -> V3 { [0, 1, 2].map(|r| m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r]) }
fn m_dir(m: &M4, p: V3) -> V3 { [0, 1, 2].map(|r| m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2]) }

/// A loaded GLB: node hierarchy, skin, meshes and animations.
pub struct GlbAsset { pub glb: Glb, parents: Vec<Option<usize>>, names: Vec<String>, tex_cache: std::sync::Mutex<std::collections::HashMap<u64, Option<Arc<Textures>>>> }

impl GlbAsset {
    pub fn load(bytes: &[u8]) -> Result<Self> {
        let glb = Glb::parse(bytes)?;
        let nodes = glb.json["nodes"].as_array().cloned().unwrap_or_default();
        let mut parents = vec![None; nodes.len()];
        for (i, n) in nodes.iter().enumerate() {
            for c in n["children"].as_array().into_iter().flatten() { parents[c.as_u64().unwrap() as usize] = Some(i); }
        }
        let names = nodes.iter().map(|n| n["name"].as_str().unwrap_or("").to_string()).collect();
        Ok(GlbAsset { glb, parents, names, tex_cache: Default::default() })
    }
    pub fn animation_names(&self) -> Vec<String> {
        self.glb.json["animations"].as_array().into_iter().flatten().map(|a| a["name"].as_str().unwrap_or("").to_string()).collect()
    }
    pub fn mesh_nodes(&self) -> Vec<(usize, String)> {
        self.glb.json["nodes"].as_array().into_iter().flatten().enumerate().filter(|(_, n)| n.get("mesh").is_some()).map(|(i, n)| (i, n["name"].as_str().unwrap_or("").to_string())).collect()
    }
    pub fn animation_duration(&self, name: &str) -> Option<f64> {
        let a = self.glb.json["animations"].as_array()?.iter().find(|a| a["name"] == name)?;
        let mut d = 0f64;
        for s in a["samplers"].as_array()? { d = d.max(self.glb.json["accessors"][s["input"].as_u64()? as usize]["max"][0].as_f64().unwrap_or(0.0)); }
        Some(d)
    }

    /// Local TRS of every node at time t of an animation (None = rest).
    fn locals(&self, anim: Option<&str>, t: f64) -> Result<Vec<(V3, Quat, V3)>> {
        let nodes = self.glb.json["nodes"].as_array().cloned().unwrap_or_default();
        let v3 = |v: &serde_json::Value, d: V3| v.as_array().map(|a| [a[0].as_f64().unwrap(), a[1].as_f64().unwrap(), a[2].as_f64().unwrap()]).unwrap_or(d);
        let mut out: Vec<(V3, Quat, V3)> = nodes.iter().map(|n| {
            let q = n["rotation"].as_array().map(|a| [a[0].as_f64().unwrap(), a[1].as_f64().unwrap(), a[2].as_f64().unwrap(), a[3].as_f64().unwrap()]).unwrap_or(QID);
            (v3(&n["translation"], [0.0; 3]), q, v3(&n["scale"], [1.0; 3]))
        }).collect();
        if let Some(name) = anim {
            let a = self.glb.json["animations"].as_array().and_then(|x| x.iter().find(|a| a["name"] == name)).ok_or_else(|| anyhow!("no animation {name}"))?.clone();
            for ch in a["channels"].as_array().into_iter().flatten() {
                let s = &a["samplers"][ch["sampler"].as_u64().unwrap() as usize];
                let (times, _) = self.glb.read(s["input"].as_u64().unwrap() as usize)?;
                let (vals, comps) = self.glb.read(s["output"].as_u64().unwrap() as usize)?;
                let node = ch["target"]["node"].as_u64().unwrap() as usize;
                let n = times.len();
                let tc = clamp(t, times[0], times[n - 1]);
                let mut i = 0;
                while i + 1 < n - 1 && times[i + 1] <= tc { i += 1; }
                let j = (i + 1).min(n - 1);
                let f = if times[j] > times[i] { (tc - times[i]) / (times[j] - times[i]) } else { 0.0 };
                let get = |k: usize| &vals[k * comps..k * comps + comps];
                match ch["target"]["path"].as_str() {
                    Some("rotation") => { let (a, b) = (get(i), get(j)); out[node].1 = quat_slerp([a[0], a[1], a[2], a[3]], [b[0], b[1], b[2], b[3]], f); }
                    Some("translation") => { let (a, b) = (get(i), get(j)); out[node].0 = lerp3([a[0], a[1], a[2]], [b[0], b[1], b[2]], f); }
                    Some("scale") => { let (a, b) = (get(i), get(j)); out[node].2 = lerp3([a[0], a[1], a[2]], [b[0], b[1], b[2]], f); }
                    _ => bail!("unsupported animation path"),
                }
            }
        }
        Ok(out)
    }

    fn worlds(&self, locals: &[(V3, Quat, V3)]) -> Vec<M4> {
        let n = locals.len();
        let mut w: Vec<Option<M4>> = vec![None; n];
        fn get(i: usize, w: &mut Vec<Option<M4>>, p: &[Option<usize>], l: &[(V3, Quat, V3)]) -> M4 {
            if let Some(m) = w[i] { return m; }
            let local = m_trs(l[i].0, l[i].1, l[i].2);
            let m = match p[i] { Some(pi) => { let pm = get(pi, w, p, l); m_mul(&pm, &local) } None => local };
            w[i] = Some(m);
            m
        }
        (0..n).map(|i| get(i, &mut w, &self.parents, locals)).collect()
    }

    /// World positions of every named node at time t.
    pub fn joint_positions(&self, anim: Option<&str>, t: f64) -> Result<Vec<(String, V3)>> {
        let w = self.worlds(&self.locals(anim, t)?);
        Ok(self.names.iter().zip(&w).map(|(n, m)| (n.clone(), [m[12], m[13], m[14]])).collect())
    }

    /// Skinned scene of one mesh node (by LOD index among mesh nodes) at time t.
    pub fn scene(&self, lod: usize, anim: Option<&str>, t: f64, textures: bool) -> Result<Scene> {
        let j = &self.glb.json;
        let locals = self.locals(anim, t)?;
        let worlds = self.worlds(&locals);
        let mesh_nodes = self.mesh_nodes();
        let (node, _) = *mesh_nodes.get(lod).ok_or_else(|| anyhow!("GLB has {} mesh nodes; no LOD {lod}", mesh_nodes.len()))?;
        let nd = &j["nodes"][node];
        let mesh = &j["meshes"][nd["mesh"].as_u64().unwrap() as usize];
        let skin = nd["skin"].as_u64().map(|s| &j["skins"][s as usize]);
        let skin_mats: Vec<M4> = match skin {
            Some(s) => {
                let joints: Vec<usize> = s["joints"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as usize).collect();
                let ibm = match s["inverseBindMatrices"].as_u64() { Some(a) => self.glb.read(a as usize)?.0, None => [1.0, 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.].repeat(joints.len()) };
                joints.iter().enumerate().map(|(k, &jn)| { let mut b = [0.0; 16]; b.copy_from_slice(&ibm[16 * k..16 * k + 16]); m_mul(&worlds[jn], &b) }).collect()
            }
            None => vec![worlds[node]],
        };
        let mut meshes = vec![];
        for prim in mesh["primitives"].as_array().into_iter().flatten() {
            let attr = |n: &str| prim["attributes"][n].as_u64().map(|a| self.glb.read(a as usize).map(|r| r.0)).transpose();
            let pos = attr("POSITION")?.ok_or_else(|| anyhow!("primitive without POSITION"))?;
            let nrm = attr("NORMAL")?.unwrap_or_else(|| vec![0.0; pos.len()]);
            let joints = attr("JOINTS_0")?;
            let weights = attr("WEIGHTS_0")?;
            let nv = pos.len() / 3;
            let mut p_out = Vec::with_capacity(pos.len());
            let mut n_out = Vec::with_capacity(pos.len());
            let tangents = attr("TANGENT")?;
            let mut t_out = tangents.as_ref().map(|_| Vec::with_capacity(nv * 4));
            for v in 0..nv {
                let (p, n) = ([pos[3 * v], pos[3 * v + 1], pos[3 * v + 2]], [nrm[3 * v], nrm[3 * v + 1], nrm[3 * v + 2]]);
                let (mut pp, mut nn, mut tt) = ([0.0; 3], [0.0; 3], [0.0; 3]);
                let tv = tangents.as_ref().map(|t| [t[4 * v], t[4 * v + 1], t[4 * v + 2]]);
                match (&joints, &weights) {
                    (Some(js), Some(ws)) => for k in 0..4 {
                        let w = ws[4 * v + k];
                        if w == 0.0 { continue; }
                        let m = &skin_mats[js[4 * v + k] as usize];
                        pp = add(pp, scale(m_point(m, p), w));
                        nn = add(nn, scale(m_dir(m, n), w));
                        if let Some(tv) = tv { tt = add(tt, scale(m_dir(m, tv), w)); }
                    },
                    _ => { pp = m_point(&skin_mats[0], p); nn = m_dir(&skin_mats[0], n); if let Some(tv) = tv { tt = m_dir(&skin_mats[0], tv); } }
                }
                let nn = norm(nn);
                p_out.extend(pp.map(|c| c as f32));
                n_out.extend(nn.map(|c| c as f32));
                if let (Some(to), Some(t)) = (&mut t_out, &tangents) { let u = norm(tt); to.extend([u[0] as f32, u[1] as f32, u[2] as f32, t[4 * v + 3] as f32]); }
            }
            let colors = attr("COLOR_0")?.map(|c| c.iter().map(|&x| x as f32).collect()).unwrap_or_default();
            let uvs = attr("TEXCOORD_0")?.map(|u| u.iter().map(|&x| x as f32).collect::<Vec<f32>>());
            let idx: Vec<u32> = match prim["indices"].as_u64() { Some(a) => self.glb.read(a as usize)?.0.iter().map(|&i| i as u32).collect(), None => (0..nv as u32).collect() };
            let tex = if textures { self.textures(prim["material"].as_u64())? } else { None };
            meshes.push(RenderMesh { positions: p_out, normals: n_out, colors, indices: idx, uvs, tangents: t_out, textures: tex, heat: None });
        }
        let jp = self.names.iter().zip(&worlds).map(|(n, m)| (n.clone(), [m[12], m[13], m[14]])).collect();
        Ok(Scene { meshes, joints: jp })
    }

    fn image_bytes(&self, tex: &serde_json::Value) -> Option<Vec<u8>> {
        let j = &self.glb.json;
        let ti = tex["index"].as_u64()? as usize;
        let src = j["textures"][ti]["source"].as_u64()? as usize;
        let bv = &j["bufferViews"][j["images"][src]["bufferView"].as_u64()? as usize];
        let off = bv["byteOffset"].as_u64().unwrap_or(0) as usize;
        Some(self.glb.bin[off..off + bv["byteLength"].as_u64()? as usize].to_vec())
    }

    fn textures(&self, material: Option<u64>) -> Result<Option<Arc<Textures>>> {
        let Some(mi) = material else { return Ok(None) };
        // Decoded once per material (video renders hundreds of frames).
        if let Some(t) = self.tex_cache.lock().unwrap().get(&mi) { return Ok(t.clone()); }
        let t = self.decode_textures(mi)?;
        self.tex_cache.lock().unwrap().insert(mi, t.clone());
        Ok(t)
    }

    fn decode_textures(&self, mi: u64) -> Result<Option<Arc<Textures>>> {
        let m = &self.glb.json["materials"][mi as usize];
        let Some(base) = self.image_bytes(&m["pbrMetallicRoughness"]["baseColorTexture"]) else { return Ok(None) };
        let normal = self.image_bytes(&m["normalTexture"]);
        let orm = self.image_bytes(&m["occlusionTexture"]);
        Ok(Some(Arc::new(Textures::from_png(&base, normal.as_deref(), orm.as_deref())?)))
    }
}
