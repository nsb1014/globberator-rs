//! Recipe → deliverable:
//! assemble → clips → metres → sockets → (LODs + bake | dense clay) → GLB
//! (with extras) → validation → sidecar JSON.
use anyhow::Result;
use gb_core::{json as j, math::*, Recipe};
use gb_game::{bake, lod};
use gb_gltf as gl;
use gb_motion::{Channel, Clip};
use gb_rig::{AssembleOptions, Asset};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub struct BuildOptions {
    pub voxel: Option<f64>,
    pub smoothing: Option<usize>,
    pub anim: bool,
    pub clips: Option<Vec<String>>,
    pub dense: bool,
    pub triangles: Vec<usize>,
    pub texture: usize,
    pub ao_rays: usize,
    pub root_motion: bool,
    pub scale: Option<Value>,
}
impl Default for BuildOptions {
    fn default() -> Self {
        BuildOptions { voxel: None, smoothing: None, anim: true, clips: None, dense: false, triangles: vec![20000, 8000, 3000], texture: 1024, ao_rays: 32, root_motion: false, scale: None }
    }
}

pub struct BuildResult {
    pub glb: Vec<u8>,
    pub sidecar: Value,
    pub report: Value,
    pub textures: BTreeMap<String, Vec<u8>>,
    pub asset: Asset,
    pub clips: Vec<Clip>,
    pub lods: Vec<lod::Lod>,
}

fn r(v: f64, d: i32) -> f64 { round_dp(v, d) }

pub fn gl_animations(asset: &Asset, clips: &[Clip], meta: &Map<String, Value>) -> Vec<gl::Animation> {
    clips.iter().map(|c| gl::Animation {
        name: c.name.clone(),
        extras: meta.get(&c.name).cloned(),
        tracks: c.tracks.iter().map(|t| gl::Track {
            joint: t.bone,
            times: c.times.clone(),
            channel: match &t.channel { Channel::Rotation(q) => gl::Channel::Rotation(q.clone()), Channel::Translation(p) => gl::Channel::Translation(p.clone()), Channel::Scale(p) => gl::Channel::Scale(p.clone()) },
        }).collect(),
    }).filter(|_| !asset.bones.is_empty()).collect()
}

pub fn joints(asset: &Asset) -> Vec<gl::Joint> {
    asset.bones.iter().map(|b| gl::Joint { name: b.name.clone(), parent: b.parent, rest: b.rest, local: None }).collect()
}

/// LODs, UV atlas, tangents and baked maps for a dense skinned clay mesh.
pub struct GameMeshes {
    pub meshes: Vec<gl::MeshData>,
    pub material: gl::Material,
    pub summary: Value,
    pub textures: BTreeMap<String, Vec<u8>>,
    pub report: Value,
    pub lods: Vec<lod::Lod>,
}

/// The game half of the pipeline, shared by recipe builds and `game --glb`:
/// LODs sharing one atlas, MikkTSpace tangents, and maps baked from `dense`.
pub fn game_meshes(name: &str, dense: &lod::Dense, colors: &[f32], opts: &BuildOptions) -> Result<GameMeshes> {
    let tl = std::time::Instant::now();
    let (mut lods, atlas) = gb_game::build_lods(dense, &opts.triangles, opts.texture as u32)?;
    let mut split = vec![];
    for l in &mut lods {
        let (t, sc) = gb_game::mikk_tangents(&l.positions, &l.normals, &l.uvs, &l.indices);
        l.tangents = t;
        split.push(sc);
    }
    let t_lod = tl.elapsed().as_millis() as u64;
    let tb = std::time::Instant::now();
    let maps = bake::bake_maps(&bake::DenseRef { positions: dense.positions, normals: dense.normals, colors, indices: dense.indices }, &lods[0], opts.texture, opts.ao_rays, 0.85);
    let t_bake = tb.elapsed().as_millis() as u64;
    let tex = |kind: &str| format!("{name}_{kind}");
    let (bc, nm, orm) = (bake::encode_png(maps.size, &maps.color), bake::encode_png(maps.size, &maps.normal), bake::encode_png(maps.size, &maps.orm));
    let mut textures = BTreeMap::new();
    textures.insert(format!("{}.png", tex("basecolor")), bc.clone());
    textures.insert(format!("{}.png", tex("normal")), nm.clone());
    textures.insert(format!("{}.png", tex("orm")), orm.clone());
    let summary: Vec<Value> = lods.iter().enumerate().map(|(i, l)| json!({"name": format!("{name}_LOD{i}"), "triangles": l.indices.len() / 3, "vertices": l.positions.len() / 3})).collect();
    let mut tex_report = json!({"size": maps.size});
    for (k, v) in maps.stats.as_object().unwrap() { tex_report[k] = v.clone(); }
    let report = json!({"lods": summary, "atlas": atlas.info, "texture": tex_report, "splitTangents": split, "timings": {"lod": t_lod, "unwrap": atlas.unwrap_ms, "bake": t_bake}});
    let meshes = lods.iter().enumerate().map(|(i, l)| gl::MeshData {
        name: format!("{name}_LOD{i}"), positions: l.positions.clone(), normals: l.normals.clone(), uvs: Some(l.uvs.clone()),
        tangents: Some(l.tangents.clone()), joints: l.skin_index.clone(), weights: l.skin_weight.clone(), indices: l.indices.clone(), colors: None,
    }).collect();
    let material = gl::Material::Textured { name: format!("{name} Clay"), base_color: (tex("basecolor"), bc), normal: (tex("normal"), nm), orm: (tex("orm"), orm) };
    Ok(GameMeshes { meshes, material, summary: json!(summary), textures, report, lods })
}

/// Sidecar `material` entry for baked maps.
pub fn textured_material_info(name: &str, texture: usize) -> Value {
    json!({"baseColor": format!("{name}_basecolor.png"), "normal": format!("{name}_normal.png"), "orm": format!("{name}_orm.png"),
           "textureSize": texture, "normalConvention": "glTF / OpenGL (+Y green)", "ormChannels": "R occlusion, G roughness, B metalness"})
}

pub fn build_asset(recipe: &Recipe, opts: &BuildOptions) -> Result<BuildResult> {
    let t0 = std::time::Instant::now();
    let mut asset = gb_rig::assemble(recipe, &AssembleOptions { voxel: opts.voxel, smoothing: opts.smoothing, falloff: None })?;
    let mut clips = if opts.anim { gb_motion::build_clips(&asset, recipe, opts.clips.as_deref())? } else { vec![] };
    let t_motion = t0.elapsed().as_millis() as u64;
    let scale = gb_game::resolve_scale(&asset, recipe, opts.scale.as_ref())?;
    let s = scale.meters_per_unit;
    let ground_units = asset.ground;
    gb_game::scale_asset(&mut asset, &mut clips, s);
    let skinned_bones = asset.bones.len();
    let sockets = gb_game::add_sockets(&mut asset, recipe, s, ground_units)?;
    let collision = gb_game::collision_shapes(&asset, recipe);

    let mut clip_meta = Map::new();
    let mut out_clips = vec![];
    for c in &clips {
        let rp = &c.report;
        let speed = j::f(rp, "speed", 0.0) * s;
        let root_motion = opts.root_motion && speed != 0.0;
        let mut m = json!({
            "type": j::s(rp, "type").unwrap_or("action"),
            "loop": rp.get("loop") != Some(&Value::Bool(false)),
            "duration": r(c.duration, 6),
            "speed": r(speed, 4),
            "rootMotion": root_motion,
            "events": rp.get("events").cloned().unwrap_or(json!([])),
        });
        if rp.get("grounded") == Some(&Value::Bool(false)) { m["grounded"] = json!(false); }
        if let Some(t) = rp.get("travel").and_then(Value::as_array) {
            m["travel"] = json!(t.iter().map(|row| { let v = j::nums(row); json!([r(v[0] * s, 6), r(v[1] * s, 6), r(v[2] * s, 6), v[3]]) }).collect::<Vec<_>>());
        }
        if let Some(g) = rp.get("gait").filter(|g| g.get("stride").is_some()) {
            let mut g = g.clone();
            g["stride"] = json!(r(j::f(&g, "stride", 0.0) * s, 4));
            m["gait"] = g;
        }
        clip_meta.insert(c.name.clone(), m);
        out_clips.push(if root_motion { gb_game::with_root_motion(c, speed) } else { c.clone() });
    }

    let name = asset.name.clone();
    let mut textures = BTreeMap::new();
    let mut game_report = Value::Null;
    let mut lods_out = vec![];
    let (meshes, material, lods_summary) = if opts.dense {
        let m = gl::MeshData { name: name.clone(), positions: asset.positions.clone(), normals: asset.normals.clone(), colors: Some(asset.colors.clone()),
            joints: asset.skin_index.clone(), weights: asset.skin_weight.clone(), indices: asset.indices.clone(), ..Default::default() };
        (vec![m], gl::Material::Clay { name: "Globberator Clay".into(), roughness: 0.85 },
         json!([{"name": name, "triangles": asset.indices.len() / 3, "vertices": asset.vertex_count()}]))
    } else {
        let dense = lod::Dense { positions: &asset.positions, normals: &asset.normals, indices: &asset.indices, skin_index: &asset.skin_index, skin_weight: &asset.skin_weight };
        let g = game_meshes(&name, &dense, &asset.colors, opts)?;
        textures = g.textures;
        game_report = g.report;
        lods_out = g.lods;
        (g.meshes, g.material, g.summary)
    };

    let bone_names: Vec<String> = asset.bones.iter().map(|b| b.name.clone()).collect();
    let material_info = if opts.dense { json!({"vertexColors": true}) } else { textured_material_info(&name, opts.texture) };
    let sidecar = json!({
        "format": "globberator3js.asset", "version": 1, "name": recipe.name(),
        "units": "meters", "up": "+Y", "forward": "+Z",
        "metersPerUnit": r(s, 6), "scaleSource": scale.source,
        "lods": lods_summary, "material": material_info,
        "skeleton": {"root": "root", "bones": bone_names.len(), "sockets": sockets.iter().map(|k| k["name"].clone()).collect::<Vec<_>>()},
        "sockets": sockets, "collision": collision, "clips": clip_meta,
    });
    let doc = gl::Document {
        scene_name: name.clone(), joints: joints(&asset), meshes, material,
        animations: gl_animations(&asset, &out_clips, &clip_meta), scene_extras: Some(sidecar.clone()),
    };
    let glb = doc.to_glb()?;
    let validation = crate::validate::validate_bytes(&glb, &format!("{}.glb", name));
    let expected: Vec<String> = j::arr(recipe.get("expectations"), "clips").iter().filter_map(|v| v.as_str().map(String::from)).collect();
    let names: Vec<String> = clips.iter().map(|c| c.name.clone()).collect();
    let mut report = asset.report.clone();
    report["metersPerUnit"] = json!(s);
    report["skinnedBones"] = json!(skinned_bones);
    report["contacts"] = Value::Object(asset.contacts.iter().map(|(k, p)| (k.clone(), json!(p))).collect());
    report["clips"] = json!(clips.iter().map(|c| { let mut v = c.report.clone(); v["speedMetersPerSecond"] = json!(r(j::f(&c.report, "speed", 0.0) * s, 4)); v }).collect::<Vec<_>>());
    report["game"] = game_report;
    report["validation"] = validation;
    report["namingIssues"] = json!(gb_game::check_bone_names(&bone_names));
    report["exportChecks"] = json!({
        "missingClips": if opts.anim { expected.iter().filter(|n| !names.contains(n)).cloned().collect::<Vec<_>>() } else { vec![] },
        "unexpectedClips": if expected.is_empty() { vec![] } else { names.iter().filter(|n| !expected.contains(n)).cloned().collect::<Vec<_>>() },
    });
    report["bytes"] = json!(glb.len());
    report["timings"]["motion"] = json!(t_motion);
    report["timings"]["build"] = json!(t0.elapsed().as_millis() as u64);
    Ok(BuildResult { glb, sidecar, report, textures, asset, clips: out_clips, lods: lods_out })
}
