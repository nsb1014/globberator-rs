//! Minimal glTF 2.0 binary writer and reader for skinned, animated creatures.
//!
//! Layout written: one skeleton (joint node hierarchy with world-aligned rest
//! frames), one or more skinned meshes at the scene root sharing that skin,
//! one material, optional embedded PNG textures, and animations of joint
//! rotations/translations with linear interpolation.
use anyhow::{bail, Context, Result};
use serde_json::{json, Map, Value};

/// `rest` is the joint's world position. `local`, when set, is the node
/// translation to write as is (a file read back keeps its exact values).
pub struct Joint { pub name: String, pub parent: Option<usize>, pub rest: [f64; 3], pub local: Option<[f64; 3]> }

#[derive(Default)]
pub struct MeshData {
    pub name: String,
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    pub colors: Option<Vec<f32>>,
    pub uvs: Option<Vec<f32>>,
    pub tangents: Option<Vec<f32>>,
    pub joints: Vec<u16>,
    pub weights: Vec<f32>,
    pub indices: Vec<u32>,
}

pub enum Material {
    /// Vertex-coloured clay.
    Clay { name: String, roughness: f64 },
    /// Baked PBR textures (PNG bytes): base colour, normal, ORM.
    Textured { name: String, base_color: (String, Vec<u8>), normal: (String, Vec<u8>), orm: (String, Vec<u8>) },
}

pub enum Channel { Rotation(Vec<[f32; 4]>), Translation(Vec<[f32; 3]>), Scale(Vec<[f32; 3]>) }
pub struct Track { pub joint: usize, pub times: Vec<f32>, pub channel: Channel }
pub struct Animation { pub name: String, pub tracks: Vec<Track>, pub extras: Option<Value> }

pub struct Document {
    pub scene_name: String,
    pub joints: Vec<Joint>,
    pub meshes: Vec<MeshData>,
    pub material: Material,
    pub animations: Vec<Animation>,
    pub scene_extras: Option<Value>,
}

struct Builder { bin: Vec<u8>, views: Vec<Value>, accessors: Vec<Value> }

impl Builder {
    fn align(&mut self) { while self.bin.len() % 4 != 0 { self.bin.push(0); } }
    fn view(&mut self, bytes: &[u8], target: Option<u32>) -> usize {
        self.align();
        let off = self.bin.len();
        self.bin.extend_from_slice(bytes);
        let mut v = json!({"buffer": 0, "byteOffset": off, "byteLength": bytes.len()});
        if let Some(t) = target { v["target"] = json!(t); }
        self.views.push(v);
        self.views.len() - 1
    }
    fn accessor_f32(&mut self, data: &[f32], comps: usize, ty: &str, target: Option<u32>, minmax: bool) -> usize {
        let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
        let view = self.view(&bytes, target);
        let count = data.len() / comps;
        let mut a = json!({"bufferView": view, "componentType": 5126, "count": count, "type": ty});
        if minmax && count > 0 {
            let mut lo = vec![f32::INFINITY; comps];
            let mut hi = vec![f32::NEG_INFINITY; comps];
            for c in data.chunks_exact(comps) { for k in 0..comps { lo[k] = lo[k].min(c[k]); hi[k] = hi[k].max(c[k]); } }
            a["min"] = json!(lo);
            a["max"] = json!(hi);
        }
        self.accessors.push(a);
        self.accessors.len() - 1
    }
    fn accessor_u16(&mut self, data: &[u16], comps: usize, ty: &str, target: Option<u32>) -> usize {
        let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
        let view = self.view(&bytes, target);
        self.accessors.push(json!({"bufferView": view, "componentType": 5123, "count": data.len() / comps, "type": ty}));
        self.accessors.len() - 1
    }
    fn indices(&mut self, data: &[u32], vertex_count: usize) -> usize {
        if vertex_count <= 65535 {
            let d: Vec<u16> = data.iter().map(|&i| i as u16).collect();
            self.accessor_u16(&d, 1, "SCALAR", Some(34963))
        } else {
            let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
            let view = self.view(&bytes, Some(34963));
            self.accessors.push(json!({"bufferView": view, "componentType": 5125, "count": data.len(), "type": "SCALAR"}));
            self.accessors.len() - 1
        }
    }
}

impl Document {
    pub fn to_glb(&self) -> Result<Vec<u8>> {
        let mut b = Builder { bin: vec![], views: vec![], accessors: vec![] };
        let nj = self.joints.len();
        // Nodes: joints first (0..nj), then one node per mesh.
        let mut nodes: Vec<Value> = self.joints.iter().map(|j| {
            let t = if let Some(l) = j.local { l } else { match j.parent { Some(p) => {
                let q = self.joints[p].rest;
                [j.rest[0] - q[0], j.rest[1] - q[1], j.rest[2] - q[2]]
            } None => j.rest } };
            json!({"name": j.name, "translation": t})
        }).collect();
        for (i, j) in self.joints.iter().enumerate() {
            if let Some(p) = j.parent {
                let children = nodes[p].as_object_mut().unwrap().entry("children").or_insert(json!([]));
                children.as_array_mut().unwrap().push(json!(i));
            }
        }
        let ibm: Vec<f32> = self.joints.iter().flat_map(|j| {
            let r = j.rest;
            [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, -r[0] as f32, -r[1] as f32, -r[2] as f32, 1.0]
        }).collect();
        let ibm_acc = b.accessor_f32(&ibm, 16, "MAT4", None, false);
        let root = self.joints.iter().position(|j| j.parent.is_none()).context("skeleton has no root")?;
        let skin = json!({"inverseBindMatrices": ibm_acc, "joints": (0..nj).collect::<Vec<_>>(), "skeleton": root, "name": self.scene_name});

        let mut images = vec![];
        let mut textures = vec![];
        let material = match &self.material {
            Material::Clay { name, roughness } => json!({"name": name, "pbrMetallicRoughness": {"baseColorFactor": [1, 1, 1, 1], "metallicFactor": 0, "roughnessFactor": roughness}}),
            Material::Textured { name, base_color, normal, orm } => {
                for (n, png) in [base_color, normal, orm] {
                    let view = b.view(png, None);
                    images.push(json!({"name": n, "mimeType": "image/png", "bufferView": view}));
                    textures.push(json!({"name": n, "source": images.len() - 1, "sampler": 0}));
                }
                json!({"name": name,
                    "pbrMetallicRoughness": {"baseColorFactor": [1, 1, 1, 1], "baseColorTexture": {"index": 0}, "metallicFactor": 1, "roughnessFactor": 1, "metallicRoughnessTexture": {"index": 2}},
                    "normalTexture": {"index": 1}, "occlusionTexture": {"index": 2}})
            }
        };

        let mut meshes = vec![];
        let mut scene_nodes: Vec<usize> = vec![root];
        for m in &self.meshes {
            let n = m.positions.len() / 3;
            if m.normals.len() != n * 3 || m.joints.len() != n * 4 || m.weights.len() != n * 4 { bail!("mesh {} has mismatched attribute lengths", m.name); }
            let mut attrs = Map::new();
            attrs.insert("POSITION".into(), json!(b.accessor_f32(&m.positions, 3, "VEC3", Some(34962), true)));
            attrs.insert("NORMAL".into(), json!(b.accessor_f32(&m.normals, 3, "VEC3", Some(34962), false)));
            if let Some(t) = &m.tangents { attrs.insert("TANGENT".into(), json!(b.accessor_f32(t, 4, "VEC4", Some(34962), false))); }
            if let Some(uv) = &m.uvs { attrs.insert("TEXCOORD_0".into(), json!(b.accessor_f32(uv, 2, "VEC2", Some(34962), false))); }
            if let Some(c) = &m.colors { attrs.insert("COLOR_0".into(), json!(b.accessor_f32(c, 3, "VEC3", Some(34962), false))); }
            attrs.insert("JOINTS_0".into(), json!(b.accessor_u16(&m.joints, 4, "VEC4", Some(34962))));
            attrs.insert("WEIGHTS_0".into(), json!(b.accessor_f32(&m.weights, 4, "VEC4", Some(34962), false)));
            let idx = b.indices(&m.indices, n);
            meshes.push(json!({"name": m.name, "primitives": [{"attributes": attrs, "indices": idx, "material": 0, "mode": 4}]}));
            nodes.push(json!({"name": m.name, "mesh": meshes.len() - 1, "skin": 0}));
            scene_nodes.push(nodes.len() - 1);
        }

        let mut animations = vec![];
        for a in &self.animations {
            let mut samplers = vec![];
            let mut channels = vec![];
            for t in &a.tracks {
                let input = b.accessor_f32(&t.times, 1, "SCALAR", None, true);
                let (output, path) = match &t.channel {
                    Channel::Rotation(q) => (b.accessor_f32(&q.iter().flatten().copied().collect::<Vec<_>>(), 4, "VEC4", None, false), "rotation"),
                    Channel::Translation(p) => (b.accessor_f32(&p.iter().flatten().copied().collect::<Vec<_>>(), 3, "VEC3", None, false), "translation"),
                    Channel::Scale(p) => (b.accessor_f32(&p.iter().flatten().copied().collect::<Vec<_>>(), 3, "VEC3", None, false), "scale"),
                };
                samplers.push(json!({"input": input, "output": output, "interpolation": "LINEAR"}));
                channels.push(json!({"sampler": samplers.len() - 1, "target": {"node": t.joint, "path": path}}));
            }
            let mut v = json!({"name": a.name, "samplers": samplers, "channels": channels});
            if let Some(e) = &a.extras { v["extras"] = json!({"globberator": e}); }
            animations.push(v);
        }

        b.align();
        let mut scene = json!({"name": self.scene_name, "nodes": scene_nodes});
        if let Some(e) = &self.scene_extras { scene["extras"] = json!({"globberator": e}); }
        let mut gltf = json!({
            "asset": {"version": "2.0", "generator": "globberator-rs"},
            "scene": 0,
            "scenes": [scene],
            "nodes": nodes,
            "meshes": meshes,
            "materials": [material],
            "skins": [skin],
            "accessors": b.accessors,
            "bufferViews": b.views,
            "buffers": [{"byteLength": b.bin.len()}],
        });
        if !animations.is_empty() { gltf["animations"] = json!(animations); }
        if !images.is_empty() {
            gltf["images"] = json!(images);
            gltf["textures"] = json!(textures);
            gltf["samplers"] = json!([{"magFilter": 9729, "minFilter": 9987, "wrapS": 33071, "wrapT": 33071}]);
        }
        Ok(pack(&gltf, &b.bin))
    }
}

fn pack(gltf: &Value, bin: &[u8]) -> Vec<u8> {
    let mut js = serde_json::to_vec(gltf).unwrap();
    while js.len() % 4 != 0 { js.push(b' '); }
    let total = 12 + 8 + js.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(js.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&js);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(bin);
    out
}

/// Parsed GLB: JSON plus binary chunk, with typed accessor reads.
pub struct Glb { pub json: Value, pub bin: Vec<u8> }

impl Glb {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 20 || &bytes[0..4] != b"glTF" { bail!("not a GLB file"); }
        let u = |o: usize| u32::from_le_bytes(bytes[o..o + 4].try_into().unwrap()) as usize;
        if u(4) != 2 { bail!("unsupported glTF version {}", u(4)); }
        if u(8) != bytes.len() { bail!("GLB length header {} != file size {}", u(8), bytes.len()); }
        let jl = u(12);
        if &bytes[16..20] != b"JSON" { bail!("first chunk is not JSON"); }
        let json: Value = serde_json::from_slice(&bytes[20..20 + jl])?;
        let mut bin = vec![];
        let o = 20 + jl;
        if o + 8 <= bytes.len() {
            let bl = u(o);
            if &bytes[o + 4..o + 8] != b"BIN\0" { bail!("second chunk is not BIN"); }
            bin = bytes[o + 8..o + 8 + bl].to_vec();
        }
        Ok(Glb { json, bin })
    }
    fn comps(ty: &str) -> usize { match ty { "SCALAR" => 1, "VEC2" => 2, "VEC3" => 3, "VEC4" => 4, "MAT4" => 16, _ => 0 } }
    /// Read any accessor as f64 values (flattened). Normalised integer
    /// components are mapped to [0, 1] (unsigned) or [-1, 1] (signed).
    pub fn read(&self, accessor: usize) -> Result<(Vec<f64>, usize)> {
        let a = &self.json["accessors"][accessor];
        let count = a["count"].as_u64().context("accessor count")? as usize;
        let comps = Self::comps(a["type"].as_str().unwrap_or(""));
        let ct = a["componentType"].as_u64().unwrap_or(0);
        let v = &self.json["bufferViews"][a["bufferView"].as_u64().context("sparse/empty accessor")? as usize];
        let off = v["byteOffset"].as_u64().unwrap_or(0) as usize + a["byteOffset"].as_u64().unwrap_or(0) as usize;
        let size = match ct { 5126 | 5125 => 4, 5123 | 5122 => 2, 5121 | 5120 => 1, _ => bail!("component type {ct}") };
        let normalized = a["normalized"].as_bool() == Some(true);
        let stride = v["byteStride"].as_u64().map(|s| s as usize).unwrap_or(size * comps);
        let mut out = Vec::with_capacity(count * comps);
        for i in 0..count {
            for c in 0..comps {
                let o = off + i * stride + c * size;
                let b = &self.bin.get(o..o + size).context("accessor out of range")?;
                let x = match ct {
                    5126 => f32::from_le_bytes(b[..4].try_into().unwrap()) as f64,
                    5125 => u32::from_le_bytes(b[..4].try_into().unwrap()) as f64,
                    5123 => u16::from_le_bytes(b[..2].try_into().unwrap()) as f64,
                    5122 => i16::from_le_bytes(b[..2].try_into().unwrap()) as f64,
                    5121 => b[0] as f64,
                    _ => b[0] as i8 as f64,
                };
                out.push(match (normalized, ct) {
                    (true, 5123) => x / 65535.0,
                    (true, 5122) => (x / 32767.0).max(-1.0),
                    (true, 5121) => x / 255.0,
                    (true, 5120) => (x / 127.0).max(-1.0),
                    _ => x,
                });
            }
        }
        Ok((out, comps))
    }
}
