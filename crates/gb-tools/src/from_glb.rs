//! `game --glb`: the game half of the pipeline on an existing dense GLB (from
//! `build --dense`, possibly edited and re-exported by a DCC tool). The mesh,
//! skeleton, clips and metadata come from the file; LODs, the UV atlas,
//! tangents and baked maps are made as `build` makes them, so an unedited
//! dense export gives the same game GLB as building the recipe directly.
use crate::pipeline::{game_meshes, textured_material_info, BuildOptions};
use anyhow::{bail, Context, Result};
use gb_game::lod;
use gb_gltf::{self as gl, Glb};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

pub struct GameFromGlb {
    pub glb: Vec<u8>,
    pub sidecar: Value,
    pub report: Value,
    pub textures: BTreeMap<String, Vec<u8>>,
}

/// Rest frames must be world-aligned, as `build` writes them: rotation and
/// scale within this of identity, and bind matrices within it of the rest pose.
const BASIS_TOLERANCE: f64 = 1e-4;

type M4 = [f64; 16];

fn mul(a: &M4, b: &M4) -> M4 {
    let mut m = [0.0; 16];
    for c in 0..4 {
        for r in 0..4 {
            m[4 * c + r] = (0..4).map(|k| a[4 * k + r] * b[4 * c + k]).sum();
        }
    }
    m
}

fn nums(v: &Value) -> Option<Vec<f64>> { v.as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()) }

fn local_matrix(node: &Value) -> M4 {
    if let Some(m) = nums(&node["matrix"]).filter(|m| m.len() == 16) { return m.try_into().unwrap(); }
    let t = nums(&node["translation"]).filter(|v| v.len() == 3).unwrap_or(vec![0.; 3]);
    let q = nums(&node["rotation"]).filter(|v| v.len() == 4).unwrap_or(vec![0., 0., 0., 1.]);
    let s = nums(&node["scale"]).filter(|v| v.len() == 3).unwrap_or(vec![1.; 3]);
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    let r = [
        1. - 2. * (y * y + z * z), 2. * (x * y + z * w), 2. * (x * z - y * w),
        2. * (x * y - z * w), 1. - 2. * (x * x + z * z), 2. * (y * z + x * w),
        2. * (x * z + y * w), 2. * (y * z - x * w), 1. - 2. * (x * x + y * y),
    ];
    [r[0] * s[0], r[1] * s[0], r[2] * s[0], 0., r[3] * s[1], r[4] * s[1], r[5] * s[1], 0., r[6] * s[2], r[7] * s[2], r[8] * s[2], 0., t[0], t[1], t[2], 1.]
}

/// Largest deviation of the upper 3x3 from identity.
fn basis_error(m: &M4) -> f64 {
    (0..3).flat_map(|c| (0..3).map(move |r| (c, r))).map(|(c, r)| (m[4 * c + r] - if c == r { 1. } else { 0. }).abs()).fold(0., f64::max)
}

fn read_f32(glb: &Glb, accessor: &Value, what: &str) -> Result<(Vec<f32>, usize)> {
    let i = accessor.as_u64().with_context(|| format!("missing {what}"))? as usize;
    let (v, comps) = glb.read(i).with_context(|| format!("reading {what}"))?;
    Ok((v.into_iter().map(|x| x as f32).collect(), comps))
}

/// Mesh, skeleton, clips and sidecar of a dense GLB, as `build` would hold them.
struct Dense {
    name: String,
    positions: Vec<f32>,
    normals: Vec<f32>,
    colors: Vec<f32>,
    indices: Vec<u32>,
    skin_index: Vec<u16>,
    skin_weight: Vec<f32>,
    joints: Vec<gl::Joint>,
    animations: Vec<gl::Animation>,
    sidecar: Value,
}

fn read_dense(bytes: &[u8]) -> Result<Dense> {
    let glb = Glb::parse(bytes)?;
    let js = &glb.json;
    let scene = &js["scenes"][js["scene"].as_u64().unwrap_or(0) as usize];
    let sidecar = scene["extras"]["globberator"].clone();
    if sidecar["format"].as_str() != Some("globberator3js.asset") {
        bail!("the scene has no globberator metadata (extras.globberator): export with custom properties included, from a GLB made by `build --dense`");
    }
    let nodes = js["nodes"].as_array().cloned().unwrap_or_default();
    let skins = js["skins"].as_array().map_or(0, Vec::len);
    if skins != 1 { bail!("expected one skin, found {skins}"); }
    let skinned: Vec<usize> = (0..nodes.len()).filter(|&i| nodes[i].get("mesh").is_some() && nodes[i].get("skin").is_some()).collect();
    let [mesh_node] = skinned[..] else {
        bail!("expected one skinned mesh (the dense clay mesh), found {}; game GLBs already have LODs", skinned.len())
    };
    let prims = js["meshes"][nodes[mesh_node]["mesh"].as_u64().unwrap_or(0) as usize]["primitives"].as_array().cloned().unwrap_or_default();
    let [prim] = &prims[..] else { bail!("the skinned mesh has {} primitives; join them into one", prims.len()) };
    if prim["mode"].as_u64().unwrap_or(4) != 4 { bail!("the skinned mesh is not triangles"); }
    let attrs = &prim["attributes"];
    if attrs.get("JOINTS_1").is_some() { bail!("more than four bone influences per vertex (JOINTS_1); limit influences to four"); }

    let (positions, _) = read_f32(&glb, &attrs["POSITION"], "POSITION")?;
    let n = positions.len() / 3;
    let (normals, _) = read_f32(&glb, &attrs["NORMAL"], "NORMAL")?;
    let (c, comps) = read_f32(&glb, &attrs["COLOR_0"], "COLOR_0 (vertex colours)")?;
    let colors: Vec<f32> = if comps == 3 { c } else { c.chunks_exact(comps).flat_map(|v| v[..3].to_vec()).collect() };
    let (ji, _) = glb.read(attrs["JOINTS_0"].as_u64().context("missing JOINTS_0")? as usize)?;
    let skin_index: Vec<u16> = ji.into_iter().map(|x| x as u16).collect();
    let (mut skin_weight, _) = read_f32(&glb, &attrs["WEIGHTS_0"], "WEIGHTS_0")?;
    // Exporters renormalise after dropping tiny weights; fix only what is off.
    for w in skin_weight.chunks_exact_mut(4) {
        let s: f32 = w.iter().sum();
        if s > 0. && (s - 1.).abs() > 1e-6 { for x in w { *x /= s; } }
    }
    let indices: Vec<u32> = match prim["indices"].as_u64() {
        Some(i) => glb.read(i as usize)?.0.into_iter().map(|x| x as u32).collect(),
        None => (0..n as u32).collect(),
    };
    for (what, len, per) in [("NORMAL", normals.len(), 3), ("COLOR_0", colors.len(), 3), ("JOINTS_0", skin_index.len(), 4), ("WEIGHTS_0", skin_weight.len(), 4)] {
        if len != n * per { bail!("{what} has {} entries for {n} vertices", len / per); }
    }

    // Skeleton: world matrices through the node tree, joints in skin order.
    let skin = &js["skins"][0];
    let joint_nodes: Vec<usize> = skin["joints"].as_array().context("skin has no joints")?.iter().filter_map(|v| v.as_u64().map(|x| x as usize)).collect();
    let mut parent = vec![None; nodes.len()];
    for (i, node) in nodes.iter().enumerate() {
        for c in node["children"].as_array().into_iter().flatten().filter_map(Value::as_u64) { parent[c as usize] = Some(i); }
    }
    let mut world: Vec<Option<M4>> = vec![None; nodes.len()];
    fn world_of(i: usize, nodes: &[Value], parent: &[Option<usize>], world: &mut Vec<Option<M4>>) -> M4 {
        if let Some(m) = world[i] { return m; }
        let local = local_matrix(&nodes[i]);
        let m = match parent[i] { Some(p) => mul(&world_of(p, nodes, parent, world), &local), None => local };
        world[i] = Some(m);
        m
    }
    let slot: BTreeMap<usize, usize> = joint_nodes.iter().enumerate().map(|(k, &node)| (node, k)).collect();
    let ibm = match skin["inverseBindMatrices"].as_u64() { Some(a) => Some(glb.read(a as usize)?.0), None => None };
    let mut joints = vec![];
    for (k, &node) in joint_nodes.iter().enumerate() {
        let name = nodes[node]["name"].as_str().unwrap_or("").to_string();
        let m = world_of(node, &nodes, &parent, &mut world);
        if basis_error(&m) > BASIS_TOLERANCE {
            bail!("joint {name} has a rotated or scaled rest frame; rest frames must stay world-aligned (do not change bone rolls or apply rotations to the armature)");
        }
        let mut up = parent[node];
        while let Some(p) = up.filter(|p| !slot.contains_key(p)) {
            if basis_error(&world_of(p, &nodes, &parent, &mut world)) > BASIS_TOLERANCE || world_of(p, &nodes, &parent, &mut world)[12..15].iter().any(|x| x.abs() > BASIS_TOLERANCE) {
                bail!("node {} above the skeleton is transformed; apply the armature object's transform", nodes[p]["name"].as_str().unwrap_or("?"));
            }
            up = parent[p];
        }
        let mut rest = [m[12], m[13], m[14]];
        if let Some(b) = &ibm {
            let b = &b[16 * k..16 * k + 16];
            let off = (0..3).map(|i| (b[12 + i] + rest[i]).abs()).fold(0., f64::max);
            let rot = basis_error(&b.try_into().unwrap());
            if off > BASIS_TOLERANCE || rot > BASIS_TOLERANCE {
                bail!("joint {name} is bound in a different pose from its rest pose; apply the pose as rest pose");
            }
            // The bind position as stored, so the written bind matrices match the input's.
            rest = [-b[12], -b[13], -b[14]];
        }
        // The node's own translation, unless other nodes sit between it and its joint parent.
        let local = (parent[node] == up && nodes[node].get("matrix").is_none())
            .then(|| nums(&nodes[node]["translation"]).filter(|t| t.len() == 3).map_or([0.; 3], |t| [t[0], t[1], t[2]]));
        joints.push(gl::Joint { name, parent: up.map(|p| slot[&p]), rest, local });
    }
    let roots = joints.iter().filter(|j| j.parent.is_none()).count();
    if roots != 1 { bail!("expected one root joint, found {roots}"); }

    // Clips: linear keys on joints, metadata from extras (or the sidecar).
    let mut animations = vec![];
    for a in js["animations"].as_array().into_iter().flatten() {
        let name = a["name"].as_str().unwrap_or("").to_string();
        let samplers = a["samplers"].as_array().cloned().unwrap_or_default();
        let mut tracks = vec![];
        for ch in a["channels"].as_array().into_iter().flatten() {
            let node = ch["target"]["node"].as_u64().context("channel without target node")? as usize;
            let Some(&joint) = slot.get(&node) else {
                bail!("clip {name} animates {}, which is not a joint", nodes[node]["name"].as_str().unwrap_or("?"));
            };
            let s = &samplers[ch["sampler"].as_u64().context("channel without sampler")? as usize];
            let interp = s["interpolation"].as_str().unwrap_or("LINEAR");
            if interp != "LINEAR" { bail!("clip {name} uses {interp} interpolation; export without resampling from linear keys"); }
            let (times, _) = read_f32(&glb, &s["input"], "keyframe times")?;
            let (out, _) = read_f32(&glb, &s["output"], "keyframe values")?;
            let channel = match ch["target"]["path"].as_str() {
                Some("rotation") => gl::Channel::Rotation(out.chunks_exact(4).map(|v| [v[0], v[1], v[2], v[3]]).collect()),
                Some("translation") => gl::Channel::Translation(out.chunks_exact(3).map(|v| [v[0], v[1], v[2]]).collect()),
                Some("scale") => gl::Channel::Scale(out.chunks_exact(3).map(|v| [v[0], v[1], v[2]]).collect()),
                other => bail!("clip {name} animates {other:?}; only joint rotation, translation and scale are kept"),
            };
            tracks.push(gl::Track { joint, times, channel });
        }
        let extras = a["extras"].get("globberator").cloned().or_else(|| sidecar["clips"].get(&name).cloned());
        animations.push(gl::Animation { name, tracks, extras });
    }
    // Clips in the sidecar's order (DCC exporters sort them by name); others after, as found.
    let order = |a: &gl::Animation| sidecar["clips"].as_object().and_then(|c| c.keys().position(|k| *k == a.name)).unwrap_or(usize::MAX);
    animations.sort_by_key(order);
    // The dense mesh is named after the creature; DCC tools rename the scene but keep mesh names.
    let mesh_name = js["meshes"][nodes[mesh_node]["mesh"].as_u64().unwrap_or(0) as usize]["name"].as_str();
    let name = mesh_name.or(scene["name"].as_str()).map(String::from).unwrap_or_else(|| sidecar["name"].as_str().unwrap_or("creature").to_string());
    Ok(Dense { name, positions, normals, colors, indices, skin_index, skin_weight, joints, animations, sidecar })
}

/// Build the game GLB (LODs, baked maps, sockets, collision, metadata) from a dense GLB.
pub fn game_from_glb(bytes: &[u8], opts: &BuildOptions) -> Result<GameFromGlb> {
    let t0 = std::time::Instant::now();
    let d = read_dense(bytes)?;
    let dense = lod::Dense { positions: &d.positions, normals: &d.normals, indices: &d.indices, skin_index: &d.skin_index, skin_weight: &d.skin_weight };
    let g = game_meshes(&d.name, &dense, &d.colors, opts)?;

    // The sidecar keeps its keys and order; only what the game build changes is replaced.
    let mut sidecar = d.sidecar.clone();
    sidecar["lods"] = g.summary.clone();
    sidecar["material"] = textured_material_info(&d.name, opts.texture);
    sidecar["skeleton"]["bones"] = json!(d.joints.len());
    let clips: Map<String, Value> = d.animations.iter().filter_map(|a| a.extras.clone().map(|e| (a.name.clone(), e))).collect();
    sidecar["clips"] = Value::Object(clips);

    let doc = gl::Document {
        scene_name: d.name.clone(), joints: d.joints, meshes: g.meshes, material: g.material,
        animations: d.animations, scene_extras: Some(sidecar.clone()),
    };
    let glb = doc.to_glb()?;
    let validation = crate::validate::validate_bytes(&glb, &format!("{}.glb", d.name));
    let report = json!({
        "source": "dense GLB",
        "metersPerUnit": sidecar["metersPerUnit"],
        "dense": {"vertices": d.positions.len() / 3, "triangles": d.indices.len() / 3},
        "game": g.report,
        "validation": validation,
        "namingIssues": gb_game::check_bone_names(&doc.joints.iter().map(|j| j.name.clone()).collect::<Vec<_>>()),
        "bytes": glb.len(),
        "timings": {"build": t0.elapsed().as_millis() as u64},
    });
    Ok(GameFromGlb { glb, sidecar, report, textures: g.textures })
}
