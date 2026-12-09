//! Library parts: the 328 sculpted families of globberator's part library,
//! exported by tools/export_parts.py as closed primitive meshes at default
//! controls plus per-control offsets (library/parts_geometry/ID.json.gz).
//! A part is evaluated for its controls (piecewise-linear offsets, integer
//! controls and topology switches choose a variant), scaled by `size`,
//! placed in its mount frame, and turned into clay primitives; hinged
//! pieces become bones the animator drives by role.
use crate::{BoneSpec, PartOut};
use anyhow::{anyhow, bail, Result};
use gb_core::{json, math::*};
use serde_json::{json as j, Value};
use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

pub fn root() -> PathBuf {
    std::env::var_os("GLOBBERATOR_LIBRARY").map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../library"))
}

pub fn exists(id: &str) -> bool { root().join("parts_geometry").join(format!("{id}.json.gz")).is_file() }

/// The part's geometry data (parsed once per process).
pub fn load(id: &str) -> Result<Arc<Value>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Arc<Value>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(v) = cache.lock().unwrap().get(id) { return Ok(v.clone()); }
    let path = root().join("parts_geometry").join(format!("{id}.json.gz"));
    let bytes = std::fs::read(&path).map_err(|e| anyhow!("library part {id}: {e} ({})", path.display()))?;
    let mut s = String::new();
    flate2::read::GzDecoder::new(&bytes[..]).read_to_string(&mut s)?;
    let v: Arc<Value> = Arc::new(serde_json::from_str(&s)?);
    cache.lock().unwrap().insert(id.to_string(), v.clone());
    Ok(v)
}

/// The library spec (library/parts/ID.json): motion roles, hinge roles, attach rules.
pub fn spec(id: &str) -> Value {
    std::fs::read_to_string(root().join("parts").join(format!("{id}.json"))).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null)
}

fn b64(s: &str) -> Vec<u8> {
    let val = |c: u8| -> u32 { match c { b'A'..=b'Z' => (c - b'A') as u32, b'a'..=b'z' => (c - b'a' + 26) as u32, b'0'..=b'9' => (c - b'0' + 52) as u32, b'+' => 62, b'/' => 63, _ => 0 } };
    let bytes: Vec<u8> = s.bytes().filter(|&c| c != b'=').collect();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    for chunk in bytes.chunks(4) {
        let n = chunk.iter().enumerate().fold(0u32, |acc, (i, &c)| acc | (val(c) << (18 - 6 * i)));
        out.push((n >> 16) as u8);
        if chunk.len() > 2 { out.push((n >> 8) as u8); }
        if chunk.len() > 3 { out.push(n as u8); }
    }
    out
}
fn i16s(s: &str) -> Vec<i16> { b64(s).chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect() }

pub struct EvalPrim { pub piece: String, pub slot: String, pub negative: bool, pub verts: Vec<V3>, pub tris: Vec<[u32; 3]> }
pub struct Evaluated { pub prims: Vec<EvalPrim>, pub pivots: HashMap<String, V3>, pub snapped: Vec<String> }

/// Geometry of a part for the given controls, at size 1 in the part frame.
pub fn evaluate(data: &Value, params: &Value) -> Result<Evaluated> {
    let id = json::s(data, "id").unwrap_or("?");
    let defs = data["params"].as_object().ok_or_else(|| anyhow!("library part {id}: no params"))?;
    for k in params.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()).unwrap_or_default() {
        if k != "size" && k != "blend" && k != "tone" && !defs.contains_key(&k) {
            bail!("library part {id}: unknown control \"{k}\" (controls: {})", defs.keys().cloned().collect::<Vec<_>>().join(", "));
        }
    }
    let value = |k: &str| -> f64 { let r = json::nums(&defs[k]); params.get(k).and_then(Value::as_f64).unwrap_or(r[2]).clamp(r[0].min(r[1]), r[0].max(r[1])) };
    let switches = data["switches"].as_object().cloned().unwrap_or_default();
    let discrete: Vec<String> = data["discrete"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    // Choose the variant: switch ends first, then the nearest integer controls.
    let variants = data["variants"].as_array().ok_or_else(|| anyhow!("library part {id}: no variants"))?;
    let mut cands: Vec<&Value> = variants.iter().collect();
    for (k, ends) in &switches {
        let r = json::nums(&defs[k]);
        let at_end = ends.as_array().into_iter().flatten().filter_map(Value::as_str).find(|e| (value(k) - if *e == "min" { r[0] } else { r[1] }).abs() < 1e-9);
        cands.retain(|v| match at_end { Some(e) => v["assign"].get(k).and_then(Value::as_f64) == Some(if e == "min" { r[0] } else { r[1] }), None => v["assign"].get(k).is_none() });
    }
    let mut snapped = vec![];
    let cost = |v: &Value| -> f64 { discrete.iter().map(|d| { let r = json::nums(&defs[d]); ((v["assign"][d.as_str()].as_f64().unwrap_or(r[2]) - value(d)) / (r[1] - r[0]).abs().max(1.0)).abs() }).sum() };
    let variant = cands.iter().min_by(|a, b| cost(a).partial_cmp(&cost(b)).unwrap()).copied().ok_or_else(|| anyhow!("library part {id}: no variant for these controls"))?;
    for d in &discrete {
        let got = variant["assign"][d.as_str()].as_f64().unwrap_or(0.0);
        if (got - value(d).round()).abs() > 1e-9 { snapped.push(format!("{d} {} -> {got}", value(d))); }
    }
    let unit = json::f(data, "unit", 1e-5);
    let mut prims = vec![];
    for p in variant["prims"].as_array().into_iter().flatten() {
        let n = p["n"].as_u64().unwrap_or(0) as usize;
        let q = i16s(json::s(p, "verts").unwrap_or(""));
        let mut v: Vec<V3> = (0..n).map(|i| [q[3 * i] as f64 * unit, q[3 * i + 1] as f64 * unit, q[3 * i + 2] as f64 * unit]).collect();
        if let Some(offs) = p["offsets"].as_object() {
            for (k, ends) in offs {
                if variant["assign"].get(k).is_some() { continue; }
                let r = json::nums(&defs[k]);
                let x = value(k);
                let (end, w) = if x >= r[2] { ("max", if r[1] > r[2] { (x - r[2]) / (r[1] - r[2]) } else { 0.0 }) } else { ("min", if r[2] > r[0] { (r[2] - x) / (r[2] - r[0]) } else { 0.0 }) };
                if w == 0.0 { continue; }
                let Some(s) = ends.get(end).and_then(Value::as_str) else { continue };
                let d = i16s(s);
                for (i, vv) in v.iter_mut().enumerate() { for c in 0..3 { vv[c] += w * d[3 * i + c] as f64 * unit; } }
            }
        }
        let wide = p["wide"].as_bool() == Some(true);
        let tb = b64(json::s(p, "tris").unwrap_or(""));
        let idx: Vec<u32> = if wide { tb.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect() } else { tb.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]]) as u32).collect() };
        let tris = idx.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect();
        prims.push(EvalPrim { piece: json::s(p, "piece").unwrap_or("self").into(), slot: json::s(p, "slot").unwrap_or("base").into(), negative: p["negative"].as_bool() == Some(true), verts: v, tris });
    }
    let pivots = variant["pivots"].as_object().map(|o| o.iter().filter_map(|(k, v)| json::v3(v).map(|p| (k.clone(), p))).collect()).unwrap_or_default();
    Ok(Evaluated { prims, pivots, snapped })
}

/// Columns x, y, z with y along `y_dir` and z close to `z_hint` (builder.frame).
pub fn frame(y_dir: V3, z_hint: V3) -> [V3; 3] {
    let y = norm(y_dir);
    let mut z = sub(z_hint, scale(y, dot(z_hint, y)));
    if len(z) < 0.2 { z = sub([0.0, 1.0, 0.0], scale(y, y[1])); if len(z) < 0.2 { z = sub([1.0, 0.0, 0.0], scale(y, y[0])); } }
    let z = norm(z);
    [norm(cross(y, z)), y, z]
}

/// Basis for a part's orient mode from the surface normal and body tangent.
pub fn orient_basis(orient: &str, n: V3, t: V3) -> [V3; 3] {
    let up = [0.0, 1.0, 0.0];
    match orient {
        "native" => [[1.0, 0.0, 0.0], up, [0.0, 0.0, 1.0]],
        "forward" => {
            let mut vertical = sub(up, scale(n, dot(up, n)));
            if len(vertical) < 0.15 { vertical = if n[1] > 0.0 { scale(t, -1.0) } else { t }; }
            frame(vertical, n)
        }
        "face" => { let zh = sub(up, scale(n, dot(up, n))); frame(n, if len(zh) > 0.25 { up } else { t }) }
        _ => frame(n, t),
    }
}

/// Euler ZXY (degrees) as columns, the Python Euler(rot, "ZXY").to_matrix().
fn euler_zxy(r: V3) -> [V3; 3] {
    let (x, y, z) = (r[0].to_radians(), r[1].to_radians(), r[2].to_radians());
    let rx = |v: V3| [v[0], v[1] * x.cos() - v[2] * x.sin(), v[1] * x.sin() + v[2] * x.cos()];
    let ry = |v: V3| [v[0] * y.cos() + v[2] * y.sin(), v[1], -v[0] * y.sin() + v[2] * y.cos()];
    let rz = |v: V3| [v[0] * z.cos() - v[1] * z.sin(), v[0] * z.sin() + v[1] * z.cos(), v[2]];
    // Blender ZXY: rotate about Z, then X, then Y (matrix Ry * Rx * Rz).
    let m = |v: V3| ry(rx(rz(v)));
    [m([1.0, 0.0, 0.0]), m([0.0, 1.0, 0.0]), m([0.0, 0.0, 1.0])]
}

pub struct Placement<'a> {
    pub uid: &'a str, pub suffix: &'a str, pub side: f64, pub origin: V3, pub basis: [V3; 3],
    pub host_bone: &'a str, pub cell: f64,
    /// Limb tips: the socket radius whose seat keeps unit size as `size` changes.
    pub seated: Option<f64>,
}

/// Socket frame of a tip on a free chain (sockets.rest_frame without a host):
/// feet stand level facing forward; hands follow the last span with an inward palm.
pub fn tip_frame(kind: &str, segment: V3) -> [V3; 3] {
    let basis = |normal: V3, forward: V3| -> [V3; 3] {
        let y = scale(norm(normal), -1.0);
        let z = norm(sub(forward, scale(y, dot(y, forward))));
        [cross(y, z), y, z]
    };
    if kind == "foot" { return basis([0.0, -1.0, 0.0], [0.0, 0.0, 1.0]); }
    let distal = norm(segment);
    let palm = [-1.0, 0.0, 0.35];
    let mut normal = sub(palm, scale(distal, dot(distal, palm)));
    if dot(normal, normal) < 1e-8 { normal = [0.0, 1.0, 0.0]; }
    basis(normal, distal)
}

/// Build a library part's clay and bones at a placement.
pub fn place(id: &str, pl: &Placement, params: &Value, rot: Option<V3>, inst_scale: f64) -> Result<PartOut> {
    let data = load(id)?;
    let ev = evaluate(&data, params)?;
    let size = json::f(params, "size", 1.0) * inst_scale;
    let r = euler_zxy(rot.unwrap_or([0.0; 3]));
    let b = pl.basis;
    // World = origin + basis * (R * (size * v)), mirrored across x for the right side.
    let base_size = json::f(params, "size", 1.0);
    let to_world = |v: V3| -> V3 {
        // A seated tip keeps its socket seat at unit size (Part.build's fit).
        let v = match pl.seated {
            Some(radius) if (base_size - 1.0).abs() > 1e-12 => {
                let d = len(v);
                let f = if d <= radius { 1.0 } else { (radius + (d - radius) * (base_size + (1.0 - base_size) * radius / d)) / d };
                scale(v, f * inst_scale)
            }
            _ => scale(v, size),
        };
        let rv = add(add(scale(r[0], v[0]), scale(r[1], v[1])), scale(r[2], v[2]));
        let w = add(add(scale(b[0], rv[0]), scale(b[1], rv[1])), scale(b[2], rv[2]));
        let w = add(pl.origin, w);
        if pl.side < 0.0 { [-w[0], w[1], w[2]] } else { w }
    };
    let own = format!("{}{}", pl.uid, pl.suffix);
    let mut out = PartOut::default();
    let origin_w = to_world([0.0; 3]);
    out.bones.push(BoneSpec::new(&own, Some(pl.host_bone), origin_w));
    let spec = spec(id);
    // Contact landmarks are in the same canonical frame as the geometry.
    // Apply the same seat-preserving size, placement, rotation and reflection.
    if data["attach"] == "tip" {
        for name in ["heel", "sole", "toe"] {
            if let Some(point) = json::v3(&spec["motion"]["contacts"][name]) {
                out.contacts.push((name.into(), to_world(point)));
            }
        }
    }
    let hinge_roles = spec["motion"]["hinges"].clone();
    let mut hinges = vec![];
    for bone in data["bones"].as_array().into_iter().flatten() {
        let name = json::s(bone, "name").unwrap_or("hinge");
        let pivot = ev.pivots.get(name).copied().or_else(|| json::v3k(bone, "pivot")).unwrap_or([0.0; 3]);
        let bn = format!("{}_{}{}", pl.uid, name, pl.suffix);
        out.bones.push(BoneSpec::new(&bn, Some(&own), to_world(pivot)));
        hinges.push(j!({"bone": bn, "axis": bone["axis"], "angle": bone["angle"], "role": json::s(&hinge_roles, name).unwrap_or("jaw")}));
    }
    let blend = json::f(params, "blend", 0.004 * size.max(0.25));
    for p in &ev.prims {
        let verts: Vec<V3> = p.verts.iter().map(|v| to_world(*v)).collect();
        let Some(prim) = gb_clay::mesh_sdf::mesh_prim(&verts, &p.tris, pl.cell) else { continue };
        let bone = if p.piece == "self" { own.clone() } else { format!("{}_{}{}", pl.uid, p.piece, pl.suffix) };
        let bone = if out.bones.iter().any(|b| b.name == bone) { bone } else { own.clone() };
        let tone = if p.slot == "accent" { Some(0.3) } else { json::fo(params, "tone") };
        let mut prim = prim.blend(if p.slot == "skin" { blend * 2.0 } else { blend }).bone(&bone).tone(tone).tag(pl.uid);
        prim.subtract = p.negative;
        out.primitives.push(prim);
    }
    // The part frame (rotation only) for capability motion; mirrored copies flip x.
    let fr: [V3; 3] = [0, 1, 2].map(|k| { let c = add(add(scale(b[0], r[k][0]), scale(b[1], r[k][1])), scale(b[2], r[k][2])); if pl.side < 0.0 { [-c[0], c[1], c[2]] } else { c } });
    out.anim = Some(j!({"cap": data["cap"], "frame": fr, "mirrored": pl.side < 0.0, "hinges": hinges, "part": id, "snapped": ev.snapped}));
    Ok(out)
}

/// Size-1 measurements of a part for its controls, in its own frame
/// (y along the mount normal): bounding extents (x, y, z), the greatest
/// span, and the radius of its root footprint where it meets the host.
pub struct Measure { pub principal_spans: V3, pub extents: V3, pub greatest: f64, pub root_radius: f64, pub min: V3, pub max: V3 }

/// Full bounding spans projected onto covariance eigenvectors (not eigenvalues,
/// and not the three part-frame dimensions). Translation and tilt do not matter.
fn principal_spans(points: &[V3]) -> V3 {
    use nalgebra::{Matrix3, Vector3};
    let mean = points.iter().fold(Vector3::zeros(), |sum, p| sum + Vector3::from(*p)) / points.len() as f64;
    let cov = points.iter().fold(Matrix3::zeros(), |sum, p| {
        let d = Vector3::from(*p) - mean;
        sum + d * d.transpose()
    });
    let axes = cov.symmetric_eigen().eigenvectors.transpose();
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in points {
        let q = axes * (Vector3::from(*p) - mean);
        for k in 0..3 { lo[k] = lo[k].min(q[k]); hi[k] = hi[k].max(q[k]); }
    }
    let mut spans = sub(hi, lo);
    spans.sort_by(f64::total_cmp);
    spans
}

pub fn measure(id: &str, params: &Value) -> Result<Measure> { measure_sized(id, params, None, false) }

/// As `measure`; with `sized`, at the params' size (a seated tip keeps its seat
/// of radius `seated` at unit size, as placement does).
pub fn measure_sized(id: &str, params: &Value, seated: Option<f64>, sized: bool) -> Result<Measure> {
    let data = load(id)?;
    let mut ev = evaluate(&data, params)?;
    if sized {
        let size = json::f(params, "size", 1.0);
        for p in ev.prims.iter_mut() {
            for v in p.verts.iter_mut() {
                let f = match seated {
                    Some(radius) => { let d = len(*v); if d <= radius { 1.0 } else { (radius + (d - radius) * (size + (1.0 - size) * radius / d)) / d } }
                    None => size,
                };
                *v = scale(*v, f);
            }
        }
    }
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    let mut pts: Vec<V3> = vec![];
    for p in ev.prims.iter().filter(|p| !p.negative) {
        for v in &p.verts { for k in 0..3 { lo[k] = lo[k].min(v[k]); hi[k] = hi[k].max(v[k]); } pts.push(*v); }
    }
    if pts.is_empty() { bail!("library part {id}: no geometry"); }
    let ext = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
    // Root footprint: material within the lowest 15% of the part along its mount normal.
    let band = lo[1] + 0.15 * ext[1].max(1e-9);
    let mut radial: Vec<f64> = pts.iter().filter(|v| v[1] <= band).map(|v| hypot2(v[0], v[2])).collect();
    radial.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let root_radius = radial.get((radial.len() as f64 * 0.8) as usize).copied().unwrap_or(0.25 * ext[0].max(ext[2]));
    Ok(Measure { principal_spans: principal_spans(&pts), extents: ext, greatest: ext[0].max(ext[1]).max(ext[2]), root_radius, min: lo, max: hi })
}

/// Shape ratios from the spec card that geometry can measure directly,
/// against their design ranges (the spec's default_proportions).
pub fn shape_checks(id: &str, m: &Measure) -> Vec<Value> {
    let spec = spec(id);
    let mut spans = m.extents.to_vec();
    spans.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let (w, h, l) = (m.extents[0], m.extents[1], m.extents[2]);
    let metric = |name: &str| -> Option<f64> {
        Some(match name {
            "width/length" => w / l.max(1e-9),
            "width/height" => w / h.max(1e-9),
            "height/length" => h / l.max(1e-9),
            "least/greatest span" => spans[0] / spans[2].max(1e-9),
            "middle/greatest span" => spans[1] / spans[2].max(1e-9),
            "minor_principal_span/major_principal_span" => m.principal_spans[0] / m.principal_spans[2].max(1e-9),
            "middle_principal_span/major_principal_span" => m.principal_spans[1] / m.principal_spans[2].max(1e-9),
            _ => return None,
        })
    };
    spec["spec_card"]["default_proportions"].as_array().into_iter().flatten().filter_map(|r| {
        let name = json::s(r, "metric")?;
        let v = metric(name)?;
        let (lo, hi) = (json::f(r, "min", f64::NEG_INFINITY), json::f(r, "max", f64::INFINITY));
        Some(j!({"metric": name, "value": (v * 1000.0).round() / 1000.0, "range": [lo, hi], "inRange": v >= lo && v <= hi}))
    }).collect()
}

#[cfg(test)]
mod metric_tests {
    use super::*;

    #[test]
    fn projected_spans_of_translated_tilted_box() {
        let mut points = vec![];
        let (s, c) = 0.73_f64.sin_cos();
        for x in [-2., 2.] { for y in [-1., 1.] { for z in [-0.25, 0.25] {
            points.push([10. + c*x - s*y, -3. + s*x + c*y, z]);
        } } }
        let got = principal_spans(&points);
        assert!(len(sub(got, [0.5, 2., 4.])) < 1e-8, "{got:?}");
    }
}
