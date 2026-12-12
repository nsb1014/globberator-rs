use gb_clay::{BoneWeights, Join, Owner, Prim};
use gb_core::{json, math::*, Recipe, Spine};
use gb_parts::{self as parts, BoneSpec, DirectMesh};
use anyhow::{anyhow, bail, Result};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TipContacts { TerminalMesh, Anatomical, TipMesh }

#[derive(Clone, Debug)]
pub struct LimbEntry {
    pub uid: String,
    pub role: String,
    pub side: f64,
    pub suffix: String,
    pub joints: Vec<V3>,
    pub bones: Vec<String>,
    pub parent_bone: String,
    /// The spine bone the limb hangs from (its girdle's parent, if it has one).
    pub spine_bone: String,
    pub contacts: Vec<(String, V3)>,
    pub tip_contacts: TipContacts,
    pub tip_bone: Option<String>,
    /// The actual placed tip frame and hinge channels, separate from the foot-roll frame.
    pub tip_anim: Option<Value>,
}

#[derive(Clone, Debug)]
pub struct PartEntry { pub uid: String, pub part: String, pub origin: V3, pub bone: String, pub size: f64, pub pitch: f64, pub anim: Option<Value> }

pub struct Layout {
    pub spine: Arc<Spine>,
    pub trunk: Trunk,
    pub bones: Vec<BoneSpec>,
    pub primitives: Vec<Prim>,
    pub meshes: Vec<DirectMesh>,
    pub contacts: Vec<(String, V3)>,
    pub limbs: Vec<(String, LimbEntry)>,
    pub parts: Vec<PartEntry>,
    /// Fit report of library parts (seat, size, host-relative and shape ratios).
    pub fits: Vec<Value>,
    /// How each appendage's clay group joins the body: at its root only.
    pub joins: Vec<Join>,
    /// The root bone of each join, in the same order.
    pub join_bones: Vec<String>,
    /// Uids that intentionally share the host's full blend and skin.
    pub continuous: HashSet<String>,
    /// Per-primitive shell indices, empty for a single field. 0 is the body.
    pub(crate) shells: Vec<usize>,
    /// Names for shells 1.. in generator order.
    pub(crate) independent: Vec<String>,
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
    let mut surfaces = crate::surface::Surfaces::default();
    let mut meshes = vec![];
    let mut contacts = vec![];
    let mut limbs = vec![];
    let mut part_entries: Vec<PartEntry> = vec![];
    let mut fits: Vec<Value> = vec![];

    let body = recipe.get("body");
    if !body.is_null() {
        let id = json::s(body, "part").unwrap_or("");
        let params = json::obj(body, "params");
        let p = match id {
            "spine_body" => {
                parts::body::spine_body(&spine, trunk.weights.clone(), &params)
            }
            "profile_body" => parts::body::profile_body(trunk.weights.clone(), &params),
            _ => return Err(parts::missing("body", id, parts::BODY_IDS)),
        };
        primitives.push(p);
    }

    let cell = json::f(recipe.get("clay"), "voxel", 0.008) * 0.75;
    for limb in recipe.limbs() {
        let gen = json::s(limb, "generator").unwrap_or("chain");
        if gen != "chain" { return Err(parts::missing("limb", gen, parts::LIMB_IDS)); }
        let uid = json::s(limb, "uid").unwrap();
        for (side, suffix) in sides(limb) {
            let point = spine.mount_point(limb.get("mount").unwrap_or(&Value::Null), side)?.point;
            // Construction offsets move the chain and everything mounted on it.
            let point = if let Some(v) = limb.get("rootOffset") {
                let [x, y, z]: V3 = serde_json::from_value(v.clone())
                    .map_err(|_| anyhow!("{uid}.rootOffset must be [x,y,z] in recipe units"))?;
                add(point, [side * x, y, z])
            } else { point };
            let spine_bone = trunk.bone_at(spine.project(point)).to_string();
            let lo = parts::limb::chain(limb, side, suffix, point, &spine_bone);
            // The limb hangs from its girdle when it has one.
            let parent_bone = lo.girdle.clone().unwrap_or_else(|| spine_bone.clone());
            let limb_bones: Vec<String> = lo.out.bones.iter().map(|b| b.name.clone()).filter(|n| Some(n) != lo.girdle.as_ref()).collect();
            bones.extend(lo.out.bones.iter().cloned());
            let limb_prims_start = primitives.len();
            surfaces.begin(limb, suffix, limb_prims_start)?;
            // `shapes`: the limb's clay authored along its chain (a flipper blade, a
            // wing, a fin) in the limb frame (x outward, y up, z forward from the
            // mount), weighted along its own bones; replaces the round tubes.
            if let Some(shapes) = limb.get("shapes").filter(|v| v.is_array()) {
                let joints_local: Vec<Value> = lo.joints.iter().map(|jt| { let d = sub(*jt, point); serde_json::json!([d[0] * side, d[1], d[2]]) }).collect();
                let mut params = serde_json::json!({"shapes": shapes, "chain": joints_local, "_bones": limb_bones,
                    "blend": json::f(limb, "shapeBlend", 0.02)});
                if let Some(t) = limb.get("tone") { params["tone"] = t.clone(); }
                let out = parts::prims::prims(&format!("{uid}{suffix}"), side, suffix, point, &parent_bone, &params)?;
                primitives.extend(out.primitives);
                // The girdle's own clay (its first primitive) stays.
                if lo.girdle.is_some() { primitives.push(lo.out.primitives[0].clone()); }
            } else {
                primitives.extend(lo.out.primitives.iter().cloned());
            }
            let mut entry = LimbEntry {
                uid: uid.into(), role: json::s(limb, "role").unwrap_or("").into(), side, suffix: suffix.into(),
                joints: lo.joints.clone(), bones: limb_bones, parent_bone, spine_bone,
                contacts: vec![], tip_contacts: TipContacts::TerminalMesh, tip_bone: None, tip_anim: None,
            };
            let tip = limb.get("tip").unwrap_or(&Value::Null);
            if !tip.is_null() {
                let id = json::s(tip, "part").unwrap_or("");
                let contacts_mode = match tip.get("contactMode") {
                    None => TipContacts::TerminalMesh,
                    Some(v) if v == "anatomical" => TipContacts::Anatomical,
                    Some(v) if v == "tipMesh" => TipContacts::TipMesh,
                    Some(_) => bail!("limb {uid}: tip.contactMode must be anatomical or tipMesh (or omitted for the default)"),
                };
                if contacts_mode != TipContacts::TerminalMesh && (id == "paw_digitigrade" || !parts::library::exists(id)) {
                    bail!("limb {uid}: tip.contactMode {} requires a library foot tip", tip["contactMode"]);
                }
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
                if id != "paw_digitigrade" && parts::library::exists(id) {
                    // A library tip, seated on the chain end like the Python place_tips.
                    let data = parts::library::load(id)?;
                    if data["attach"] != "tip" { bail!("limb {uid}: library part {id} is not a tip"); }
                    let mount = data["mount"].clone();
                    let kinds = mount["kinds"].as_array();
                    let compatible = |kind: &str| kinds.is_some_and(|ks| ks.iter().any(|k| k.as_str() == Some(kind)));
                    let family = json::s(limb, "family").and_then(|f| parts::library::load(f).ok());
                    let family_kind = family.as_ref().and_then(|f| json::s(&f["socket"], "kind")).filter(|k| compatible(k));
                    let role = json::s(limb, "role").unwrap_or("").to_ascii_lowercase();
                    let role_kind = if role.contains("leg") { Some("foot") }
                        else if role.contains("arm") || role.contains("tail") || role == "hand" { Some("hand") }
                        else { None };
                    let kind = family_kind.or_else(|| role_kind.filter(|k| compatible(k)))
                        .or_else(|| kinds.and_then(|ks| ks.first()).and_then(Value::as_str)).unwrap_or("hand");
                    let radius = json::f(&mount, "radius", 0.05);
                    let authored = json::nums(limb.get("radii").unwrap_or(&Value::Null)).last().copied().unwrap_or(0.03) * json::fo(limb, "scale").unwrap_or(1.0);
                    let n = lo.joints.len();
                    // The socket matches the limb end as built (the clay), not the authored radius.
                    let end_j = lo.joints[n - 1];
                    let measured = -primitives[limb_prims_start..].iter().filter(|q| !q.subtract).map(|q| q.sdf(end_j)).fold(f64::INFINITY, f64::min);
                    let rlast = if measured > 1e-6 { measured } else { authored };
                    let mut seg = sub(lo.joints[n - 1], lo.joints[n - 2]);
                    if side < 0.0 { seg[0] = -seg[0]; }
                    let end = lo.joints[n - 1];
                    let origin = if side < 0.0 { [-end[0], end[1], end[2]] } else { end };
                    let basis = parts::library::tip_frame(kind, seg);
                    let params = json::obj(tip, "params");
                    // By default match the socket to the built limb end. Proportion
                    // extremes are reported below, not silently resized.
                    let limb_len: f64 = lo.joints.windows(2).map(|w| len(sub(w[1], w[0]))).sum();
                    let mut size_from = if params.get("size").is_some() { "params" } else { "socket" };
                    // Measured on the seated geometry at a trial size, scaled into the limb.
                    let sc = rlast / radius;
                    let ratios = |params: &Value| -> Result<(f64, f64)> {
                        let m = parts::library::measure_sized(id, params, Some(radius), true)?;
                        Ok((m.extents[0] * sc / (2.0 * rlast).max(1e-9), m.extents[2] * sc / limb_len.max(1e-9)))
                    };
                    // `fit: {length, width}` (fractions of the limb's length and its end's
                    // width): solve the tip's uniform scale for the anatomy the agent wants,
                    // letting the socket differ from the limb end. Without it, the socket
                    // matches the limb end (the Python rule) and the report flags extremes.
                    let mut tip_scale = sc;
                    if let Some(fit) = tip.get("fit").filter(|f| f.is_object()) {
                        let (w1, l1) = ratios(&params)?;
                        let mut logs = vec![];
                        for (key, measured) in [("length", l1), ("width", w1)] {
                            if let Some(value) = fit.get(key) {
                                let ratio = value.as_f64().filter(|v| v.is_finite() && *v > 0.0)
                                    .ok_or_else(|| anyhow!("limb {uid}: tip.fit.{key} must be a positive number"))?;
                                logs.push(ratio.ln() - measured.max(1e-9).ln());
                            }
                        }
                        if !logs.is_empty() { tip_scale = sc * (logs.iter().sum::<f64>() / logs.len() as f64).exp(); size_from = "fit"; }
                    }
                    let pl = parts::library::Placement { uid: &format!("{uid}_tip"), suffix, side, origin, basis, host_bone: &lo.terminal, cell, seated: Some(radius) };
                    let t = parts::library::place(id, &pl, &params, json::v3k(tip, "rot"), tip_scale)?;
                    if contacts_mode != TipContacts::TerminalMesh && (kind != "foot" || !role.contains("leg")) {
                        bail!("limb {uid}: tip.contactMode {} requires a leg with a foot socket ({id})", tip["contactMode"]);
                    }
                    if contacts_mode == TipContacts::Anatomical {
                        if t.contacts.len() != 3 {
                            bail!("limb {uid}: tip.contactMode anatomical requires heel, sole, and toe landmarks ({id})");
                        }
                        for (k, p) in &t.contacts { contacts.push((format!("{uid}{suffix}.{k}"), *p)); }
                        entry.contacts = t.contacts;
                    }
                    entry.tip_contacts = contacts_mode;
                    entry.tip_bone = t.bones.first().map(|b| b.name.clone());
                    entry.tip_anim = t.anim;
                    if side > 0.0 {
                        let m = parts::library::measure(id, &params)?;
                        let (w0, l0) = ratios(&params)?;
                        let (wr, lr) = (w0 * tip_scale / sc, l0 * tip_scale / sc);
                        let mut notes: Vec<String> = vec![];
                        if lr > 0.5 { notes.push(format!("the tip is {lr:.2} of its limb long; set tip.fit {{\"length\": ...}} to the anatomy you want")); }
                        if wr > 3.0 || wr < 0.6 { notes.push(format!("the tip is {wr:.2} limb-end widths wide; set tip.fit {{\"width\": ...}} if that is not intended")); }
                        fits.push(serde_json::json!({"uid": format!("{uid}.tip"), "part": id, "mount": "tip", "size": params["size"], "sizeFrom": size_from,
                            "socketKind": kind, "socketRadius": {"measured": round_dp(measured.max(0.0), 4), "authored": round_dp(authored, 4), "used": round_dp(rlast, 4)},
                            "widthOfLimbEnd": round_dp(wr, 3), "lengthOfLimb": round_dp(lr, 3), "socketOfLimbEnd": round_dp(tip_scale / sc, 3),
                            "shape": parts::library::shape_checks(id, &m), "notes": notes}));
                        if contacts_mode != TipContacts::TerminalMesh { fits.last_mut().unwrap()["contactMode"] = tip["contactMode"].clone(); }
                    }
                    bones.extend(t.bones);
                    primitives.extend(t.primitives);
                    limbs.push((format!("{uid}{suffix}"), entry));
                    continue;
                }
                if id != "paw_digitigrade" { return Err(parts::missing("tip", id, &[parts::TIP_IDS, parts::prims::TIP_PRESETS, &["prims", "(any library part with a socket)"]].concat())); }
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
        if !matches!(id, "profile_head" | "blob" | "prims" | "drop_ear") && parts::library::exists(id) {
            // A library part: mounted on the spine surface (mirrored off the
            // midline) or on a host part, oriented by its family's orient mode.
            let data = parts::library::load(id)?;
            let orient = json::s(&data, "orient").unwrap_or("surface").to_string();
            let spec = parts::library::spec(id);
            let attach = &spec["attach"];
            let nominal = &attach["default_position"];
            let on_limb = json::s(part, "onLimb");
            let auto_mount = part.get("mount").is_none() && on.is_none() && on_limb.is_none() && attach["kind"] == "surface";
            let mount = if auto_mount {
                if attach["host"] == "limb" { bail!("part {uid}: {id} needs onLimb (or an explicit alternative mount)"); }
                serde_json::json!({"bind": spine.bind_for_u(json::f(nominal, "u", 0.5)),
                    "theta": json::f(nominal, "theta", 0.0), "depth": 1.0})
            } else { part.get("mount").cloned().unwrap_or(Value::Null) };
            let theta = json::f(&mount, "theta", 0.0).to_radians();
            let paired_limb = on_limb.is_some_and(|lu| limbs.iter().any(|(_, e)| e.uid == lu && e.side < 0.0));
            let pair = if on_limb.is_some() {
                paired_limb && part.get("mirror") != Some(&Value::Bool(false))
            } else {
                part.get("mirror").and_then(Value::as_bool).unwrap_or_else(|| {
                    if auto_mount && matches!(attach["symmetry"].as_str(), Some("center" | "centre")) { return false; }
                    // A midline spine site is one site; do not duplicate a whole
                    // pair/radial motif in place merely because its card says "pair".
                    on.is_some() || theta.cos().abs() >= 1e-3
                })
            };
            let side_list = if pair { vec![(1.0, "_L"), (-1.0, "_R")] } else { vec![(1.0, "")] };
            let family_inset = attach["sinks_in"]["fraction_of_root_radius"].as_f64().unwrap_or_else(|| json::f(&data, "root_inset", 0.5));
            let inset = match part.get("inset") {
                Some(value) => value.as_f64().ok_or_else(|| anyhow!("part {uid}: inset must be a number in root radii"))?,
                None => family_inset,
            };
            let inst_scale = json::f(part, "scale", 1.0);
            let mut first_fit: Option<Option<(V3, f64)>> = None;
            for (side, suffix) in side_list {
                surfaces.begin(part, suffix, primitives.len())?;
                // Approximate mount point, outward normal, body tangent and host bone (side +1; mirrored on placement).
                let (approx, n, t, bone) = if let Some(on) = on {
                    let h = part_entries.iter().find(|p| p.uid == on).cloned().ok_or_else(|| anyhow!("part {uid} is mounted on unknown part {on}"))?;
                    let (origin, parent) = surfaces.mount(on, "_L").cloned().unwrap_or((h.origin, h.bone));
                    let off = json::v3k(part, "offset").or_else(|| json::v3k(&params, "offset")).unwrap_or([0.0; 3]);
                    let n = json::v3k(part, "normal").unwrap_or_else(|| if len(off) > 1e-9 { norm(off) } else { [0.0, 0.0, 1.0] });
                    (add(origin, off), n, [0.0, 0.0, 1.0], parent)
                } else if let Some(lu) = json::s(part, "onLimb") {
                    // On a limb: a point `at` (0 root .. 1 end) along the chain, `theta` around it.
                    let entry = limbs.iter().find(|(k, e)| e.uid == lu && (k.ends_with("_L") || e.suffix.is_empty())).map(|x| x.1.clone())
                        .ok_or_else(|| anyhow!("part {uid}: no limb {lu}"))?;
                    let jn = &entry.joints;
                    let at = clamp(json::f(part, "at", json::f(nominal, "u", 0.5)), 0.0, 1.0) * (jn.len() - 1) as f64;
                    let k = (at.floor() as usize).min(jn.len() - 2);
                    let (pa, pb) = (jn[k], jn[k + 1]);
                    let d = norm(sub(pb, pa));
                    let mut e90 = sub([0.0, 1.0, 0.0], scale(d, d[1]));
                    if len(e90) < 0.2 { e90 = sub([0.0, 0.0, 1.0], scale(d, d[2])); }
                    let e90 = norm(e90);
                    let e0 = norm(cross(e90, d));
                    let th = json::f(part, "theta", json::f(nominal, "theta", 0.0)).to_radians();
                    let n = norm(add(scale(e0, th.cos()), scale(e90, th.sin())));
                    (lerp3(pa, pb, at - k as f64), n, d, entry.bones[k].clone())
                } else {
                    let mp = spine.mount_point(&mount, 1.0)?;
                    let f = &mp.frame;
                    let n = norm(add(scale(f.lateral, theta.cos() / f.w.max(1e-9)), scale(f.up, theta.sin() / f.h.max(1e-9))));
                    let mut o = mp.point;
                    if let Some(off) = json::v3k(part, "offset") { o = add(o, off); }
                    let b = json::s(part, "bone").map(str::to_string).unwrap_or_else(|| trunk.bone_at(spine.project(o)).to_string());
                    (o, n, f.tangent, b)
                };
                // The real host surface along the normal, and the host's thickness there
                // (solved once: the mirrored copy reuses it rather than finding its twin).
                let host_sdf = |p: V3| primitives.iter().filter(|q| !q.subtract).map(|q| q.sdf(p)).fold(f64::INFINITY, f64::min);
                // Thickness through the host itself (a part's own clay, not the body behind it).
                let host_only = |p: V3| primitives.iter().filter(|q| !q.subtract && (on.is_none() && part.get("onLimb").is_none() || q.bone_name() == Some(bone.as_str()))).map(|q| q.sdf(p)).fold(f64::INFINITY, f64::min);
                let found = match &first_fit { Some(f) => *f, None => {
                    let f = surface_along(&host_sdf, approx, n).map(|(sp, t)| (sp, thickness_along(&host_only, sp, n).unwrap_or(t)));
                    first_fit = Some(f); f
                } };
                let (surface, thickness) = found.unwrap_or((approx, 0.0));
                // Size: given, or `span` (greatest span as a multiple of the host thickness), or 1.
                let mut params = params.clone();
                let m0 = parts::library::measure(id, &params)?;
                let size_from = if params.get("size").is_some() { "params" } else if let (Some(span), true) = (json::fo(part, "span"), thickness > 0.0) {
                    params["size"] = serde_json::json!(span * thickness / (m0.greatest * inst_scale).max(1e-9));
                    "span"
                } else { "default" };
                let size = json::f(&params, "size", 1.0) * inst_scale;
                // Seat: sink the root into the surface by the family's inset (in root radii).
                let origin = sub(surface, scale(n, inset * m0.root_radius * size));
                let basis = parts::library::orient_basis(json::s(part, "orient").unwrap_or(&orient), n, t);
                // Probe in the canonical (+X) frame, but bind the reflected copy
                // to the corresponding physical bone, not to the other limb.
                let right_parent = if side < 0.0 && (on_limb.is_some() || on.is_some()) {
                    bone.strip_suffix("_L").map(|prefix| format!("{prefix}_R"))
                        .filter(|name| bones.iter().any(|b| b.name == *name))
                } else { None };
                let pl = parts::library::Placement { uid, suffix, side, origin, basis, host_bone: right_parent.as_deref().unwrap_or(&bone), cell, seated: None };
                let out = parts::library::place(id, &pl, &params, json::v3k(part, "rot"), inst_scale)?;
                if side > 0.0 {
                    let mut notes = vec![];
                    if found.is_none() { notes.push("no host surface along the mount normal: placed at the authored point".to_string()); }
                    let r = json::nums(&data["params"]["size"]);
                    if r.len() == 3 && (json::f(&params, "size", 1.0) < r[0] || json::f(&params, "size", 1.0) > r[1]) { notes.push(format!("size outside the family's control range [{}, {}]", r[0], r[1])); }
                    fits.push(serde_json::json!({"uid": uid, "part": id, "mount": if on.is_some() { "part" } else if part.get("onLimb").is_some() { "limb" } else { "spine" },
                        "size": round_dp(json::f(&params, "size", 1.0), 4), "sizeFrom": size_from,
                        "spanOfHost": if thickness > 0.0 { serde_json::json!(round_dp(m0.greatest * size / thickness, 3)) } else { Value::Null },
                        "rootOfHost": if thickness > 0.0 { serde_json::json!(round_dp(2.0 * m0.root_radius * size / thickness, 3)) } else { Value::Null },
                        "hostThickness": round_dp(thickness, 4), "seatShift": round_dp(len(sub(surface, approx)), 4), "inset": inset, "insetFrom": if part.get("inset").is_some() { "instance" } else { "family" },
                        "shape": parts::library::shape_checks(id, &m0), "snapped": out.anim.as_ref().map(|a| a["snapped"].clone()), "notes": notes}));
                }
                bones.extend(out.bones);
                primitives.extend(out.primitives);
                let o = if side < 0.0 { [-origin[0], origin[1], origin[2]] } else { origin };
                surfaces.remember(uid, suffix, o, &format!("{uid}{suffix}"));
                part_entries.push(PartEntry { uid: format!("{uid}{suffix}"), part: id.into(), origin: o, bone: format!("{uid}{suffix}"), size, pitch: 0.0, anim: out.anim });
                if suffix != "_R" && part_entries.iter().all(|p| p.uid != uid) {
                    part_entries.push(PartEntry { uid: uid.into(), part: id.into(), origin: o, bone: format!("{uid}{suffix}"), size, pitch: 0.0, anim: None });
                }
            }
            continue;
        }
        // Host-mounted parts mirror by default; spine-mounted ones only with an explicit `"mirror": true`.
        let side_list = if on.is_some() || part.get("mirror") == Some(&Value::Bool(true)) { sides(part) } else { vec![(1.0, "")] };
        for (side, suffix) in side_list {
            surfaces.begin(part, suffix, primitives.len())?;
            let (origin, bone, host) = if let Some(on) = on {
                let mut h = part_entries.iter().find(|p| p.uid == on).cloned()
                    .ok_or_else(|| anyhow!("part {uid} is mounted on unknown part {on}"))?;
                if let Some((origin, parent)) = surfaces.mount(on, suffix) {
                    h.origin = *origin;
                    h.bone = parent.clone();
                }
                (h.origin, h.bone.clone(), Some(h))
            } else {
                let mut o = spine.mount_point(part.get("mount").unwrap_or(&Value::Null), side)?.point;
                if let Some(off) = json::v3k(part, "offset") { o = add(o, [off[0] * side, off[1], off[2]]); }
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
            let parent = out.bones.first().map_or(bone.as_str(), |b| b.name.as_str());
            surfaces.remember(uid, suffix, origin, parent);
            bones.extend(out.bones);
            primitives.extend(out.primitives);
            meshes.extend(out.meshes);
            part_entries.retain(|p| p.uid != uid);
            part_entries.push(PartEntry { uid: uid.into(), part: id.into(), origin, bone: bone.clone(), size: json::f(&params, "size", 1.0), pitch: out.pitch.unwrap_or(0.0), anim: out.anim.clone() });
        }
    }

    let mut names = HashSet::new();
    for b in &bones {
        if names.contains(&b.name) { bail!("duplicate bone {}", b.name); }
        if let Some(p) = &b.parent { if !names.contains(p) { bail!("bone {} has unknown parent {}", b.name, p); } }
        names.insert(b.name.clone());
    }
    let (continuous, shells, independent) = surfaces.finish(primitives.len());
    let (joins, join_bones) = clay_groups(recipe, &bones, &mut primitives, &continuous).into_iter().unzip();
    Ok(Layout { spine, trunk, bones, primitives, meshes, contacts, limbs, parts: part_entries, fits, joins, join_bones, continuous, shells, independent })
}

/// Group the clay by appendage and say where each joins the body.
///
/// An appendage is a limb (with its tip) or a part that owns bones (an ear,
/// horn, antenna or chained part), with everything mounted on it. A part on
/// the spine that other parts mount on (a head) is a section of the body, not
/// an appendage. Each appendage's primitives form one group, numbered from 1
/// in bone order; the body and everything not on an appendage is group 0.
/// The group joins the clay before it with its largest blend radius up to
/// `rootReach` (default a third) of its first bone and by a hard union past
/// it, so it fillets into the body where it grows from it and does not web to
/// the body or a neighbour anywhere else. `rootReach` on a limb or part
/// widens or narrows that root (in lengths of the first bone; `rootBlend`
/// stays the root primitive's blend radius).
fn clay_groups(recipe: &Recipe, bones: &[BoneSpec], prims: &mut [Prim], continuous: &HashSet<String>) -> Vec<(Join, String)> {
    const ROOT_REACH: f64 = 1.0 / 3.0;
    let index: HashMap<&str, usize> = bones.iter().enumerate().map(|(i, b)| (b.name.as_str(), i)).collect();
    let parent: Vec<Option<usize>> = bones.iter().map(|b| b.parent.as_deref().and_then(|p| index.get(p).copied())).collect();
    // Owners: every limb and part uid, with its rootReach; a part that is a
    // body section owns no appendage.
    let hosts: HashSet<&str> = recipe.parts().iter().filter_map(|p| json::s(p, "on")).collect();
    let mut owners: Vec<(String, f64)> = recipe.limbs().iter().filter_map(|l| json::s(l, "uid").map(|u| (u.to_string(), json::f(l, "rootReach", ROOT_REACH)))).collect();
    for p in recipe.parts() {
        let Some(uid) = json::s(p, "uid") else { continue };
        let on_spine = p.get("on").is_none() && p.get("onLimb").is_none();
        let chained = p.get("params").and_then(|q| q.get("chain")).is_some_and(Value::is_array);
        if on_spine && !chained && hosts.contains(uid) { continue; }
        owners.push((uid.to_string(), json::f(p, "rootReach", ROOT_REACH)));
    }
    // A bone belongs to the longest owner uid that names it (`uid`, `uid_...`).
    let owner_of = |name: &str| if parts::limb::is_girdle(name) { None } else { owners.iter().enumerate()
        .filter(|(_, (u, _))| name == u || name.strip_prefix(u.as_str()).is_some_and(|r| r.starts_with('_')))
        .max_by_key(|(_, (u, _))| u.len())
        .filter(|(_, (u, _))| !continuous.contains(u)).map(|(i, _)| i) };
    let owner: Vec<Option<usize>> = bones.iter().map(|b| owner_of(&b.name)).collect();
    let is_root = |b: usize| owner[b].is_some() && parent[b].map_or(true, |p| owner[p] != owner[b]);
    // A bone's group is the appendage root nearest the trunk above it.
    let roots: Vec<usize> = (0..bones.len()).filter(|&b| is_root(b)).collect();
    let group_of_bone: Vec<u32> = (0..bones.len()).map(|b| {
        let mut g = 0;
        let mut c = Some(b);
        while let Some(i) = c {
            if is_root(i) { g = roots.iter().position(|&r| r == i).unwrap() as u32 + 1; }
            c = parent[i];
        }
        g
    }).collect();
    for q in prims.iter_mut() {
        let bone = match &q.owner {
            Owner::Bone(b) => index.get(b.as_str()).copied(),
            Owner::Weights(f) => {
                let c = lerp3(q.bounds.min, q.bounds.max, 0.5);
                f(c).into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).and_then(|(n, _)| index.get(n.as_str()).copied())
            }
            Owner::None => None,
        };
        q.group = bone.map_or(0, |b| group_of_bone[b]);
    }
    roots.iter().enumerate().filter_map(|(i, &r)| {
        let g = i as u32 + 1;
        let members: Vec<&Prim> = prims.iter().filter(|q| q.group == g).collect();
        if members.is_empty() { return None; }
        let root = bones[r].position;
        let k = members.iter().map(|q| q.blend).fold(0.0, f64::max);
        // Out along the first bone, to its first child in the appendage; a
        // single-bone appendage reaches to the far side of its clay.
        let child = (0..bones.len()).find(|&c| parent[c] == Some(r) && owner[c] == owner[r]);
        let (axis, length) = match child {
            Some(c) => { let d = sub(bones[c].position, root); (norm(d), len(d)) }
            None => {
                let mut c = lerp3(members[0].bounds.min, members[0].bounds.max, 0.5);
                for q in &members[1..] { c = add(c, lerp3(q.bounds.min, q.bounds.max, 0.5)); }
                let c = scale(c, 1.0 / members.len() as f64);
                let d = sub(c, root);
                let axis = if len(d) > 1e-9 { norm(d) } else { [0.0, 1.0, 0.0] };
                let far = members.iter().flat_map(|q| (0..8).map(move |m| [
                    if m & 1 == 0 { q.bounds.min[0] } else { q.bounds.max[0] },
                    if m & 2 == 0 { q.bounds.min[1] } else { q.bounds.max[1] },
                    if m & 4 == 0 { q.bounds.min[2] } else { q.bounds.max[2] }]))
                    .map(|p| dot(sub(p, root), axis)).fold(0.0, f64::max);
                (axis, far)
            }
        };
        let blend = owner[r].map_or(ROOT_REACH, |o| owners[o].1);
        Some((Join { group: g, root, axis, reach: length * blend, k, floor: 0.0 }, bones[r].name.clone()))
    }).collect()
}

/// The outermost host surface crossing along `n` near `origin` (within a few
/// body widths), and the host's thickness through it along -n.
fn surface_along(sdf: &dyn Fn(V3) -> f64, origin: V3, n: V3) -> Option<(V3, f64)> {
    let reach = 0.6;
    let steps = 240;
    let at = |t: f64| add(origin, scale(n, t));
    let mut best: Option<f64> = None;
    let mut prev = sdf(at(-reach));
    for i in 1..=steps {
        let t = -reach + 2.0 * reach * i as f64 / steps as f64;
        let cur = sdf(at(t));
        if prev < 0.0 && cur >= 0.0 {
            // Inside to outside: bisect, keep the crossing nearest the authored point.
            let (mut a, mut b) = (t - 2.0 * reach / steps as f64, t);
            for _ in 0..30 { let m = 0.5 * (a + b); if sdf(at(m)) < 0.0 { a = m } else { b = m } }
            let tc = 0.5 * (a + b);
            if best.map_or(true, |bb: f64| tc.abs() < bb.abs()) { best = Some(tc); }
        }
        prev = cur;
    }
    let tc = best?;
    let surface = at(tc);
    // Thickness: march inward until leaving the host again.
    let mut depth = 0.0;
    let h = 0.004;
    while depth < 2.0 * reach { depth += h; if sdf(sub(surface, scale(n, depth))) >= 0.0 { break; } }
    Some((surface, depth))
}

/// Depth of the host below a surface point along -n (None if not inside it).
fn thickness_along(sdf: &dyn Fn(V3) -> f64, surface: V3, n: V3) -> Option<f64> {
    let h = 0.002;
    let mut depth = h;
    if sdf(sub(surface, scale(n, depth))) >= 0.0 { return None; }
    while depth < 1.2 { depth += h; if sdf(sub(surface, scale(n, depth))) >= 0.0 { return Some(depth); } }
    Some(depth)
}
