//! Jointed limb chains (legs, arms, tails). Segments are offsets from joint to
//! joint for the left side; the right mirrors X. One bone and one round cone
//! per segment, plus a terminal bone.
use crate::{BoneSpec, PartOut};
use gb_clay::Prim;
use gb_core::{json, math::*};
use serde_json::Value;

pub struct LimbOut { pub out: PartOut, pub joints: Vec<V3>, pub terminal: String, pub girdle: Option<String> }

/// Whether a bone is a limb's girdle (`UID_girdle`, `UID_girdle_L`): a body
/// bone that carries the limb's root joint, not part of the limb.
pub fn is_girdle(name: &str) -> bool {
    name.ends_with("_girdle") || name.ends_with("_girdle_L") || name.ends_with("_girdle_R")
}

pub fn chain(limb: &Value, side: f64, suffix: &str, origin: V3, parent_bone: &str) -> LimbOut {
    let uid = json::s(limb, "uid").unwrap_or("limb");
    let sc = json::f(limb, "scale", 1.0);
    let segs = json::rows(limb.get("segments").unwrap_or(&Value::Null));
    let mut joints = vec![origin];
    for s in &segs {
        let prev = *joints.last().unwrap();
        joints.push(add(prev, [s[0] * side * sc, s[1] * sc, s[2] * sc]));
    }
    let names: Vec<String> = match limb.get("joints").and_then(Value::as_array) {
        Some(a) => a.iter().map(|v| v.as_str().unwrap_or("").to_string()).collect(),
        None => (0..segs.len()).map(|i| i.to_string()).collect(),
    };
    let radii: Vec<f64> = json::nums(limb.get("radii").unwrap_or(&Value::Null)).into_iter().map(|r| r * sc).collect();
    let mut out = PartOut::default();
    let mut parent = parent_bone.to_string();
    let tag = format!("{uid}{suffix}");
    // `girdle`: a bone inside the body (a shoulder blade, the side of a
    // pelvis) from a point offset from the mount (limb frame, x outward) down
    // to the limb's root joint. It carries that joint and the skin over it,
    // and follows the limb by a share of its swing (`girdleFollow`).
    let girdle = limb.get("girdle").filter(|g| g.is_array()).map(|g| {
        let o = json::nums(g);
        let top = add(origin, [o.first().copied().unwrap_or(0.0) * side * sc, o.get(1).copied().unwrap_or(0.0) * sc, o.get(2).copied().unwrap_or(0.0) * sc]);
        let name = format!("{uid}_girdle{suffix}");
        out.bones.push(BoneSpec::new(&name, Some(&parent), top));
        let r = radii.first().copied().unwrap_or(0.03);
        let width = json::f(limb, "girdleWidth", 0.8);
        out.primitives.push(Prim::round_cone(top, origin, r * width * 0.6, r * width).bone(&name).blend(json::f(limb, "rootBlend", 0.05)).tag(&tag));
        parent = name.clone();
        name
    });
    for i in 0..segs.len() {
        let name = format!("{uid}_{}{suffix}", names[i]);
        out.bones.push(BoneSpec::new(&name, Some(&parent), joints[i]));
        parent = name.clone();
        // Consecutive cones share their joint sphere: a hard union is smooth.
        let blend = if i == 0 { json::f(limb, "rootBlend", 0.05) } else { json::f(limb, "blend", 0.0) };
        out.primitives.push(Prim::round_cone(joints[i], joints[i + 1], radii[i], radii[i + 1]).bone(&name).blend(blend).tag(&tag));
    }
    let terminal = format!("{uid}_{}{suffix}", json::s(limb, "terminal").unwrap_or("end"));
    let mut tb = BoneSpec::new(&terminal, Some(&parent), *joints.last().unwrap());
    tb.leaf = limb.get("tip").map_or(true, Value::is_null);
    out.bones.push(tb);
    LimbOut { out, joints, terminal, girdle }
}
