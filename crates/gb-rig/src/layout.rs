use gb_clay::{BoneWeights, Prim};
use gb_core::{json, math::*, Recipe, Spine};
use gb_parts::{self as parts, BoneSpec, DirectMesh};
use anyhow::{anyhow, bail, Result};
use serde_json::Value;
use std::collections::HashSet;
use std::sync::Arc;

pub struct Trunk {
    pub bones: Vec<BoneSpec>,
    pub weights: BoneWeights,
    pub arcs: Vec<f64>,
    pub names: Vec<String>,
}
impl Trunk {
    /// The trunk bone that owns a given arc-length position.
    pub fn bone_at(&self, s: f64) -> &str {
        let mut k = 0;
        for (i, a) in self.arcs.iter().enumerate() { if s >= a - 1e-9 { k = i; } }
        &self.names[k]
    }
}

fn spine_rig(spine: &Arc<Spine>, rig: &Value) -> Result<Trunk> {
    let chain: Vec<(String, String)> = match rig.get("spine").and_then(Value::as_array) {
        Some(a) if !a.is_empty() => a.iter().map(|c| (json::s(c, "name").unwrap_or("").to_string(), json::s(c, "station").unwrap_or("").to_string())).collect(),
        _ => {
            let st = &spine.stations;
            vec![("pelvis".into(), st[0].id.clone()), ("chest".into(), st[st.len() / 2].id.clone()), ("head".into(), st[st.len() - 1].id.clone())]
        }
    };
    let mut bones = vec![BoneSpec::new("root", None, [0.0; 3])];
    let mut parent = "root".to_string();
    let mut arcs = vec![];
    for (name, station) in &chain {
        let st = &spine.stations[spine.station(station)?];
        bones.push(BoneSpec::new(name, Some(&parent), [0.0, st.y, st.z]));
        arcs.push(spine.arc_of(station)?);
        parent = name.clone();
    }
    let names: Vec<String> = chain.iter().map(|c| c.0.clone()).collect();
    let mids: Vec<f64> = arcs.iter().enumerate().map(|(i, a)| if i < arcs.len() - 1 { (a + arcs[i + 1]) / 2.0 } else { a + 1e-3 }).collect();
    let (sp, nm) = (spine.clone(), names.clone());
    let weights: BoneWeights = Arc::new(move |p: V3| {
        let s = sp.project(p);
        if s <= mids[0] { return vec![(nm[0].clone(), 1.0)]; }
        for i in 0..mids.len() - 1 {
            if s <= mids[i + 1] {
                let t = (s - mids[i]) / (mids[i + 1] - mids[i]);
                return vec![(nm[i].clone(), 1.0 - t), (nm[i + 1].clone(), t)];
            }
        }
        vec![(nm[nm.len() - 1].clone(), 1.0)]
    });
    Ok(Trunk { bones, weights, arcs, names })
}

#[derive(Clone, Debug)]
pub struct LimbEntry {
    pub uid: String,
    pub role: String,
    pub side: f64,
    pub suffix: String,
    pub joints: Vec<V3>,
    pub bones: Vec<String>,
    pub parent_bone: String,
    pub contacts: Vec<(String, V3)>,
}

#[derive(Clone, Debug)]
pub struct PartEntry { pub uid: String, pub part: String, pub origin: V3, pub bone: String, pub size: f64, pub pitch: f64 }

pub struct Layout {
    pub spine: Arc<Spine>,
    pub trunk: Trunk,
    pub bones: Vec<BoneSpec>,
    pub primitives: Vec<Prim>,
    pub meshes: Vec<DirectMesh>,
    pub contacts: Vec<(String, V3)>,
    pub limbs: Vec<(String, LimbEntry)>,
    pub parts: Vec<PartEntry>,
}

fn sides(item: &Value) -> Vec<(f64, &'static str)> {
    if item.get("mirror") == Some(&Value::Bool(false)) { vec![(1.0, "")] } else { vec![(1.0, "_L"), (-1.0, "_R")] }
}

pub fn layout(recipe: &Recipe) -> Result<Layout> {
    recipe.validate()?;
    let spine = Arc::new(recipe.spine()?);
    let trunk = spine_rig(&spine, recipe.get("rig"))?;
    let mut bones = trunk.bones.clone();
    let mut primitives: Vec<Prim> = vec![];
    let mut meshes = vec![];
    let mut contacts = vec![];
    let mut limbs = vec![];
    let mut part_entries: Vec<PartEntry> = vec![];

    let body = recipe.get("body");
    if !body.is_null() {
        let id = json::s(body, "part").unwrap_or("");
        let params = json::obj(body, "params");
        let p = match id {
            "spine_body" => {
                let mut params = params.clone();
                if json::s(&recipe.0, "compat") == Some("globberator-3js") && params.is_object() { params["caps"] = Value::Bool(false); }
                parts::body::spine_body(&spine, trunk.weights.clone(), &params)
            }
            "profile_body" => parts::body::profile_body(trunk.weights.clone(), &params),
            _ => return Err(parts::missing("body", id, parts::BODY_IDS)),
        };
        primitives.push(p);
    }

    for limb in recipe.limbs() {
        let gen = json::s(limb, "generator").unwrap_or("chain");
        if gen != "chain" { return Err(parts::missing("limb", gen, parts::LIMB_IDS)); }
        let uid = json::s(limb, "uid").unwrap();
        for (side, suffix) in sides(limb) {
            let point = spine.mount_point(limb.get("mount").unwrap_or(&Value::Null), side)?.point;
            let parent_bone = trunk.bone_at(spine.project(point)).to_string();
            let lo = parts::limb::chain(limb, side, suffix, point, &parent_bone);
            bones.extend(lo.out.bones.iter().cloned());
            primitives.extend(lo.out.primitives);
            let mut entry = LimbEntry {
                uid: uid.into(), role: json::s(limb, "role").unwrap_or("").into(), side, suffix: suffix.into(),
                joints: lo.joints.clone(), bones: lo.out.bones.iter().map(|b| b.name.clone()).collect(), parent_bone, contacts: vec![],
            };
            let tip = limb.get("tip").unwrap_or(&Value::Null);
            if !tip.is_null() {
                let id = json::s(tip, "part").unwrap_or("");
                if id == "prims" || parts::prims::TIP_PRESETS.contains(&id) {
                    // Stock presets are sized from the limb's end radius; "prims" takes explicit shapes.
                    let mut params = json::obj(tip, "params");
                    let u = json::nums(limb.get("radii").unwrap_or(&Value::Null)).last().copied().unwrap_or(0.03)
                        * json::f(&params, "size", 1.0) * json::fo(limb, "scale").unwrap_or(1.0);
                    if id != "prims" {
                        let mut base = parts::prims::tip_preset(id, u).unwrap();
                        for (k, v) in params.as_object().cloned().unwrap_or_default() { base[k] = v; }
                        params = base;
                    }
                    if params.get("yaw").is_none() {
                        if let Some(f) = json::v3k(tip, "forward") { params["yaw"] = serde_json::json!(f[0].atan2(f[2]).to_degrees()); }
                    }
                    let t = parts::prims::prims(&format!("{uid}_tip"), side, suffix, *lo.joints.last().unwrap(), &lo.terminal, &params)?;
                    primitives.extend(t.primitives);
                    for (k, p) in &t.contacts { contacts.push((format!("{uid}{suffix}.{k}"), *p)); }
                    entry.contacts = t.contacts;
                    limbs.push((format!("{uid}{suffix}"), entry));
                    continue;
                }
                if id != "paw_digitigrade" { return Err(parts::missing("tip", id, &[parts::TIP_IDS, parts::prims::TIP_PRESETS, &["prims"]].concat())); }
                let ctx = parts::paw::TipCtx {
                    side, suffix, origin: *lo.joints.last().unwrap(), bone: &lo.terminal,
                    forward: json::v3k(tip, "forward"), up: json::v3k(tip, "up"), scale: json::fo(limb, "scale"),
                };
                let t = parts::paw::paw_digitigrade(&ctx, &json::obj(tip, "params"));
                primitives.extend(t.primitives);
                meshes.extend(t.meshes);
                for (k, p) in &t.contacts { contacts.push((format!("{uid}{suffix}.{k}"), *p)); }
                entry.contacts = t.contacts;
            }
            limbs.push((format!("{uid}{suffix}"), entry));
        }
    }

    for part in recipe.parts() {
        let id = json::s(part, "part").unwrap_or("");
        let uid = json::s(part, "uid").unwrap();
        let on = json::s(part, "on");
        let params = json::obj(part, "params");
        let side_list = if on.is_some() { sides(part) } else { vec![(1.0, "")] };
        for (side, suffix) in side_list {
            let (origin, bone, host) = if let Some(on) = on {
                let h = part_entries.iter().find(|p| p.uid == on).cloned()
                    .ok_or_else(|| anyhow!("part {uid} is mounted on unknown part {on}"))?;
                (h.origin, h.bone.clone(), Some(h))
            } else {
                let mut o = spine.mount_point(part.get("mount").unwrap_or(&Value::Null), 1.0)?.point;
                if let Some(off) = json::v3k(part, "offset") { o = add(o, off); }
                let b = json::s(part, "bone").map(str::to_string).unwrap_or_else(|| trunk.bone_at(spine.project(o)).to_string());
                (o, b, None)
            };
            let out = match id {
                "profile_head" => parts::head::profile_head(origin, &bone, &params).out,
                "blob" => parts::blob::blob(uid, side, suffix, origin, &bone, &params),
                "prims" => parts::prims::prims(uid, side, suffix, origin, &bone, &params)?,
                "drop_ear" => {
                    let h = host.as_ref().ok_or_else(|| anyhow!("drop_ear {uid} needs `on` a host part"))?;
                    let others: Vec<&Prim> = primitives.iter().filter(|p| p.bone_name() != Some(bone.as_str())).collect();
                    let clearance = |p: V3| {
                        let mut d = f64::INFINITY;
                        for q in &others { if q.bounds.contains(p, 0.0) { d = d.min(q.sdf(p)); } }
                        d
                    };
                    let hh = parts::ear::Host { origin: h.origin, size: h.size, pitch: h.pitch, bone: &h.bone };
                    parts::ear::drop_ear(uid, side, suffix, &hh, Some(&clearance), &params)
                }
                _ => return Err(parts::missing("part", id, parts::PART_IDS)),
            };
            bones.extend(out.bones);
            primitives.extend(out.primitives);
            meshes.extend(out.meshes);
            part_entries.retain(|p| p.uid != uid);
            part_entries.push(PartEntry { uid: uid.into(), part: id.into(), origin, bone: bone.clone(), size: json::f(&params, "size", 1.0), pitch: out.pitch.unwrap_or(0.0) });
        }
    }

    let mut names = HashSet::new();
    for b in &bones {
        if names.contains(&b.name) { bail!("duplicate bone {}", b.name); }
        if let Some(p) = &b.parent { if !names.contains(p) { bail!("bone {} has unknown parent {}", b.name, p); } }
        names.insert(b.name.clone());
    }
    Ok(Layout { spine, trunk, bones, primitives, meshes, contacts, limbs, parts: part_entries })
}
