//! Static motion study. All pose and trajectory panels use a single isotropic
//! transform so apparent stride, height and reference error stay comparable.
use serde_json::Value;
use std::fmt::Write;

type Point = [f64; 2];

fn array(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn point(v: &Value) -> Option<Point> {
    Some([v[0].as_f64()?, v[1].as_f64()?])
}

fn phase(v: &Value) -> f64 {
    v["phase"].as_f64().unwrap_or_default()
}

fn escape(s: &str) -> String {
    s.chars()
        .filter(|&c| matches!(c, '\t' | '\n' | '\r' | ' '..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}'))
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn label(s: &str, limit: usize) -> String {
    let mut chars = s.chars();
    let mut short: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        short.push('…');
    }
    format!("<title>{}</title>{}", escape(s), escape(&short))
}

// Select reference keys first, then subdivide the largest uncovered intervals.
fn poses(frames: &[Value], refs: &[Value]) -> Vec<usize> {
    if frames.is_empty() {
        return vec![];
    }
    let mut ids = vec![0, frames.len() - 1];
    ids.extend(
        refs.iter()
            .filter_map(|r| frames.iter().position(|f| phase(f) == phase(r))),
    );
    ids.sort_unstable();
    ids.dedup();
    while ids.len() < 8.min(frames.len()) {
        let distance = |i: usize| {
            ids.iter()
                .map(|&j| (phase(&frames[i]) - phase(&frames[j])).abs())
                .fold(f64::INFINITY, f64::min)
        };
        let Some(next) = (0..frames.len())
            .filter(|i| !ids.contains(i))
            .max_by(|&a, &b| distance(a).total_cmp(&distance(b)))
        else {
            break;
        };
        ids.push(next);
    }
    ids.sort_unstable();
    ids
}

struct Projection {
    center: Point,
    scale: f64,
}
impl Projection {
    fn new(frames: &[Value], refs: &[Value]) -> Self {
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        let samples = frames.iter().flat_map(|f| array(&f["points"]));
        let targets = refs
            .iter()
            .filter_map(|r| r["points"].as_object())
            .flat_map(|map| map.values());
        for p in samples.chain(targets).filter_map(point) {
            for i in 0..2 {
                lo[i] = lo[i].min(p[i]);
                hi[i] = hi[i].max(p[i]);
            }
        }
        if !lo[0].is_finite() {
            return Self {
                center: [0.; 2],
                scale: 1.,
            };
        }
        Self {
            center: [(hi[0] + lo[0]) / 2., (hi[1] + lo[1]) / 2.],
            scale: (234. / (hi[0] - lo[0]).max(1e-8)).min(154. / (hi[1] - lo[1]).max(1e-8)),
        }
    }

    fn map(&self, [x, y]: Point) -> Point {
        [
            137. + (x - self.center[0]) * self.scale,
            116. - (y - self.center[1]) * self.scale,
        ]
    }
}

fn skeleton(out: &mut String, proj: &Projection, bones: &[Value], pose: &Value, reference: bool) {
    let at = |idx: usize| {
        // The world origin is an export control, not an anatomical limb.
        if !reference && bones[idx]["name"] == "root" && bones[idx]["parent"].is_null() {
            return None;
        }
        let p = if reference {
            &pose["points"][bones.get(idx)?["name"].as_str()?]
        } else {
            &pose["points"][idx]
        };
        point(p).map(|p| proj.map(p))
    };
    let class = if reference { "target" } else { "pose" };
    write!(out, r#"<g class="{class}">"#).unwrap();
    for (i, b) in bones.iter().enumerate() {
        let parent = b["parent"].as_u64().and_then(|j| at(j as usize));
        if let (Some([x, y]), Some([u, v])) = (at(i), parent) {
            write!(out, r#"<path d="M{x:.2} {y:.2}L{u:.2} {v:.2}"/>"#).unwrap();
        }
    }
    let radius = if reference { 4.2 } else { 2.3 };
    for [x, y] in (0..bones.len()).filter_map(at) {
        write!(out, r#"<circle cx="{x:.2}" cy="{y:.2}" r="{radius}"/>"#).unwrap();
    }
    out.push_str("</g>");
}

fn nearest_turn(angle: f64, last: f64) -> f64 {
    angle + ((last - angle) / 360.).round() * 360.
}

fn trace(out: &mut String, samples: impl Iterator<Item = Option<Point>>, class: &str) {
    let mut path = String::new();
    let mut cmd = 'M';
    for p in samples {
        if let Some([x, y]) = p {
            write!(path, "{cmd}{x:.2} {y:.2}").unwrap();
            // A zero-length segment with round caps keeps isolated keys visible.
            if cmd == 'M' {
                path.push_str("h0");
            }
            cmd = 'L';
        } else {
            cmd = 'M';
        }
    }
    if !path.is_empty() {
        write!(out, r#"<path class="{class}" d="{path}"/>"#).unwrap();
    }
}

fn segment(out: &mut String, proj: &Projection, data: &Value, index: usize) {
    let frames = array(&data["frames"]);
    let refs = array(&data["references"]);
    let seg = &data["segments"][index];
    let ends = ["from", "to"].map(|key| seg[key].as_u64().unwrap_or_default() as usize);
    let names = ends.map(|i| data["bones"][i]["name"].as_str().unwrap_or_default());
    let title = label(seg["name"].as_str().unwrap_or_default(), 25);
    write!(out,r#"<rect width="1136" height="230" rx="10"/><text class="bold" x="16" y="23">{title}</text>"#).unwrap();
    for j in 0..2 {
        let class = if j == 0 { "start" } else { "end" };
        let name = label(names[j], 13);
        let x = 16 + 132 * j;
        write!(
            out,
            r#"<text class="{class}" x="{x}" y="216">{name}</text>"#
        )
        .unwrap();
        trace(
            out,
            frames
                .iter()
                .map(|f| point(&f["points"][ends[j]]).map(|p| proj.map(p))),
            class,
        );
        for p in refs.iter().filter_map(|r| point(&r["points"][names[j]])) {
            let [x, y] = proj.map(p);
            write!(
                out,
                r#"<circle class="target" cx="{x:.2}" cy="{y:.2}" r="4"/>"#
            )
            .unwrap();
        }
    }

    // Angles originate at the downward vertical. Preserve winding between
    // successive valid samples and break the line across undefined angles.
    let mut previous = None;
    let angles: Vec<_> = frames
        .iter()
        .map(|f| {
            let a = f["angles"][index].as_f64()?;
            let a = nearest_turn(a, previous.unwrap_or(a));
            previous = Some(a);
            Some(a)
        })
        .collect();
    let mut targets = vec![];
    for r in refs {
        let (Some([x, y]), Some([u, v])) =
            (point(&r["points"][names[0]]), point(&r["points"][names[1]]))
        else {
            continue;
        };
        if x == u && y == v {
            continue;
        }
        let a = (u - x).atan2(y - v).to_degrees();
        let near = frames
            .iter()
            .zip(&angles)
            .filter_map(|(f, &a)| Some(((phase(f) - phase(r)).abs(), a?)))
            .min_by(|p, q| p.0.total_cmp(&q.0))
            .map_or(a, |p| p.1);
        targets.push((phase(r), nearest_turn(a, near)));
    }
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for &a in angles
        .iter()
        .flatten()
        .chain(targets.iter().map(|(_, a)| a))
    {
        lo = lo.min(a);
        hi = hi.max(a);
    }
    if !lo.is_finite() {
        out.push_str(r#"<text x="340" y="110">No defined angle</text>"#);
        return;
    }
    let mid = ((lo + hi) / 2.).round();
    let span = (hi - mid).max(mid - lo).ceil().max(5.) + 1.;
    let map = |p: f64, a: f64| [350. + 748. * p, 113. - 72. * (a - mid) / span];
    for a in [mid - span, mid, mid + span] {
        let [_, y] = map(0., a);
        write!(out,r#"<path class="grid" d="M350 {y}h748"/><text x="340" y="{}" text-anchor="end">{a:.0}°</text>"#,y+4.).unwrap();
    }
    for pct in [0, 25, 50, 75, 100] {
        let [x, _] = map(pct as f64 / 100., mid);
        write!(out,r#"<path class="grid" d="M{x} 41v144"/><text x="{x}" y="209" text-anchor="middle">{pct}%</text>"#).unwrap();
    }
    trace(
        out,
        frames
            .iter()
            .zip(angles)
            .map(|(f, a)| a.map(|a| map(phase(f), a))),
        "end",
    );
    for (p, a) in targets {
        let [x, y] = map(p, a);
        write!(
            out,
            r#"<circle class="target" cx="{x:.2}" cy="{y:.2}" r="5"/>"#
        )
        .unwrap();
    }
}

/// Render an independent SVG containing the selected projection of a clip.
pub fn svg(data: &Value) -> String {
    let frames = array(&data["frames"]);
    let refs = array(&data["references"]);
    let bones = array(&data["bones"]);
    let segments = array(&data["segments"]);
    let proj = Projection::new(frames, refs);
    let ids = poses(frames, refs);
    let split = 80 + ids.len().div_ceil(4) * 242;
    let height = split + 64 + segments.len() * 242;
    let title = label(
        &format!(
            "{} · {} · {}",
            data["clip"].as_str().unwrap_or(""),
            data["view"].as_str().unwrap_or(""),
            if data["draft"] == true {
                "draft"
            } else {
                "assembled"
            }
        ),
        40,
    );
    let mut out = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="{height}" viewBox="0 0 1200 {height}">
<style>
text{{font:14px sans-serif;fill:#45586a}}.bold{{font-weight:bold;fill:#173347}}
.heading{{font:bold 21px sans-serif;fill:#173347}}
rect{{fill:white}}path{{fill:none;stroke-width:2;stroke-linecap:round;stroke-linejoin:round}}
.pose{{stroke:#006c74;fill:#006c74}}.target{{stroke:#cc540f;fill:none;stroke-width:2}}
.target path{{stroke-dasharray:5 4}}.grid{{stroke:#dde4ea;stroke-width:1}}
path.start{{stroke:#7664a9}}text.start{{fill:#655294}}
path.end{{stroke:#00787e;stroke-width:2.6}}text.end{{fill:#006c74}}
</style>
<rect width="1200" height="{height}" style="fill:#eff3f5"/>
<text class="heading" x="32" y="47">{title}</text>
<text x="32" y="67">Selected poses · check phase labels for timing</text>"##
    );
    if refs.is_empty() {
        out.push_str(
            r#"<text x="1160" y="46" text-anchor="end">Animation only · no observed points</text>"#,
        );
    } else {
        out.push_str(
            r#"<path class="end" d="M824 41h32"/><text x="865" y="46">Animation</text>
<circle class="target" cx="996" cy="41" r="5"/><text x="1010" y="46">Reference</text>"#,
        );
    }
    for (i, k) in ids.into_iter().enumerate() {
        let f = &frames[k];
        let (x, y) = (32 + 288 * (i % 4), 80 + 242 * (i / 4));
        write!(out,r#"<g transform="translate({x} {y})"><rect width="272" height="230" rx="10"/><text class="bold" x="16" y="23">{:.2}%</text>"#,100.*phase(f)).unwrap();
        skeleton(&mut out, &proj, bones, f, false);
        let mut sources = vec![];
        let mut names = vec![];
        for r in refs.iter().filter(|r| phase(r) == phase(f)) {
            for (idx, bone) in bones.iter().enumerate() {
                let Some(name) = bone["name"].as_str() else {
                    continue;
                };
                let (Some(actual), Some(target)) =
                    (point(&f["points"][idx]), point(&r["points"][name]))
                else {
                    continue;
                };
                let [x, y] = proj.map(actual);
                let [u, v] = proj.map(target);
                write!(out,r#"<path class="target" stroke-dasharray="2 3" d="M{x:.2} {y:.2}L{u:.2} {v:.2}"><title>{}</title></path>"#,escape(name)).unwrap();
                names.push(name);
            }
            skeleton(&mut out, &proj, bones, r, true);
            sources.push(r["source"].as_str().unwrap_or("Reference"));
        }
        if !sources.is_empty() {
            write!(
                out,
                r#"<text x="256" y="23" text-anchor="end">{}</text><text x="16" y="216">{}</text>"#,
                label(&names.join(" · "), 22),
                label(&sources.join(" · "), 27)
            )
            .unwrap();
        }
        out.push_str("</g>");
    }
    write!(out,r#"<g transform="translate(32 {split})"><text class="bold" y="30">Endpoint paths</text><text class="bold" x="350" y="30">Angle by phase</text><text x="500" y="30">0° down · positive toward the right · unwrapped · each row uses its own scale</text></g>"#).unwrap();
    for i in 0..segments.len() {
        write!(
            out,
            r#"<g transform="translate(32 {})">"#,
            split + 48 + i * 242
        )
        .unwrap();
        segment(&mut out, &proj, data, i);
        out.push_str("</g>");
    }
    out.push_str("</svg>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn mandatory_keys_survive_even_when_they_are_close() {
        let frames: Vec<_> = (0..=100).map(|i| json!({"phase":i as f64/100.})).collect();
        let refs = [json!({"phase":0.21}), json!({"phase":0.22})];
        let selected = poses(&frames, &refs);
        assert_eq!(selected.len(), 8);
        assert!(selected.windows(2).all(|s| s[0] < s[1]));
        assert!([0, 21, 22, 100].iter().all(|k| selected.contains(k)));
    }

    #[test]
    fn wraps_signed_angles_and_breaks_traces_at_missing_keys() {
        assert_eq!(nearest_turn(-179., 179.), 181.);
        assert_eq!(nearest_turn(179., -179.), -181.);
        let mut plot = String::new();
        trace(
            &mut plot,
            [Some([0., 0.]), None, Some([1., 2.]), Some([2., 3.])].into_iter(),
            "end",
        );
        assert_eq!(plot.matches('M').count(), 2);
        assert_eq!(plot.matches('L').count(), 1);
    }

    #[test]
    fn sparse_landmarks_do_not_invent_reference_angles() {
        let mut data = json!({
            "clip":"fast <run>","view":"side",
            "bones":[{"name":"hip","parent":null},{"name":"tip","parent":0}],
            "frames":[{"phase":0.5,"points":[[0.,0.],[0.,0.]],"angles":[null]}],
            "segments":[{"name":"arm & leg","from":0,"to":1}],
            "references":[{"phase":0.5,"points":{"tip":[0.,1.]},"source":"</text><script>"}]
        });
        let image = svg(&data);
        assert!(image.starts_with("<svg") && image.ends_with("</svg>"));
        assert!(image.contains("fast &lt;run&gt;") && image.contains("arm &amp; leg"));
        assert!(!image.contains("<script>"));
        assert!(image.contains("No defined angle"));
        assert!(image.contains(r#"<g class="target"><circle"#));
        data["references"][0]["points"]["hip"] = json!([0., 0.]);
        let image = svg(&data);
        assert!(image.contains("180°"));
        assert!(image.contains(r#"<g class="target"><path"#));
        assert!(!image.contains("NaN"));
    }
}
