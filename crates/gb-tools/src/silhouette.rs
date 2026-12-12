//! Compare orthographic rest geometry to a cropped PNG without discarding
//! aspect ratio. Both paths use the outer envelope within the same 32 strips.
use anyhow::{bail, ensure, Context, Result};
use gb_rig::Asset;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs::File, io::BufReader, path::PathBuf};

const STRIPS: usize = 32;
type Point = [f64; 2];

struct Envelope {
    origin: Point,
    width: f64,
    spans: [Point; STRIPS],
}

impl Envelope {
    fn new(origin: Point, width: f64) -> Self {
        Self {
            origin,
            width,
            spans: [[f64::INFINITY, f64::NEG_INFINITY]; STRIPS],
        }
    }

    // Each projected triangle extremum occurs at a vertex or where an edge
    // crosses a strip boundary. Nonvertical edges include their endpoints.
    fn edge(&mut self, mut a: Point, mut b: Point) {
        if a[0] > b[0] {
            std::mem::swap(&mut a, &mut b);
        }
        if b[0] == a[0] {
            return;
        }
        let x = |p: Point| (p[0] - self.origin[0]) * STRIPS as f64 / self.width;
        let (l, r) = (x(a), x(b));
        if r <= l {
            return;
        }
        let y = |k: f64| {
            let t = ((k - l) / (r - l)).clamp(0., 1.);
            (a[1] + t * (b[1] - a[1]) - self.origin[1]) / self.width
        };
        for i in l.floor() as usize..(r.ceil() as usize).min(STRIPS) {
            let (u, v) = (y(i as f64), y(i as f64 + 1.));
            let span = &mut self.spans[i];
            span[0] = span[0].min(u).min(v);
            span[1] = span[1].max(u).max(v);
        }
    }

    fn finish(self, flip: bool) -> Vec<f64> {
        let mut spans = self
            .spans
            .map(|s| if s[0].is_finite() { s } else { [-1., -1.] });
        if flip {
            spans.reverse();
        }
        spans.into_iter().flatten().collect()
    }
}

// Screen right and down, matching rig inspect.
pub(crate) fn projection(view: &str) -> Result<fn([f64; 3]) -> Point> {
    Ok(match view {
        "front" => |[x, y, _]| [x, -y],
        "side" => |[_, y, z]| [-z, -y],
        "top" => |[x, _, z]| [x, z],
        _ => bail!("view must be front, side or top"),
    })
}

/// Top and bottom distances from the silhouette's top, divided by width,
/// for 32 equal-width strips left to right. Empty strips use [-1,-1].
pub fn profile(asset: &Asset, view: &str) -> Result<Vec<f64>> {
    let project = projection(view)?;
    let points: Vec<_> = asset
        .positions
        .chunks_exact(3)
        .map(|v| project([v[0] as f64, v[1] as f64, v[2] as f64]))
        .collect();
    mesh_profile(&points, &asset.indices)
}

fn mesh_profile(points: &[Point], indices: &[u32]) -> Result<Vec<f64>> {
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    for &i in indices {
        let p = points[i as usize];
        for k in 0..2 {
            min[k] = min[k].min(p[k]);
            max[k] = max[k].max(p[k]);
        }
    }
    ensure!(
        max[0] > min[0] && max[1] > min[1],
        "empty or degenerate mesh projection"
    );
    let mut envelope = Envelope::new(min, max[0] - min[0]);
    for tri in indices.chunks_exact(3) {
        let [a, b, c] = [0, 1, 2].map(|k| points[tri[k] as usize]);
        envelope.edge(a, b);
        envelope.edge(b, c);
        envelope.edge(c, a);
    }
    Ok(envelope.finish(false))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Spec {
    image: PathBuf,
    view: String,
    #[serde(default)]
    flip_x: bool,
    mask: Option<Mask>,
    #[serde(default)]
    landmarks: BTreeMap<String, Point>,
    baseline: Option<[String; 2]>,
    #[serde(default)]
    ratios: BTreeMap<String, [String; 2]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mask {
    mode: String,
    threshold: Option<u8>,
}

fn distance(landmarks: &BTreeMap<String, Point>, pair: &[String; 2]) -> Result<f64> {
    let get = |n: &str| {
        landmarks
            .get(n)
            .with_context(|| format!("unknown landmark {n:?}"))
    };
    let (a, b) = (get(&pair[0])?, get(&pair[1])?);
    let d = (a[0] - b[0]).hypot(a[1] - b[1]);
    ensure!(d > 0., "zero length between {} and {}", pair[0], pair[1]);
    Ok(d)
}

/// Read a PNG and optional human- or agent-supplied landmark pairs.
/// Input landmarks remain in the image frame even when the profile is flipped.
pub fn measure(spec: &Value) -> Result<Value> {
    let spec: Spec = serde_json::from_value(spec.clone()).context("invalid measurement spec")?;
    projection(&spec.view)?;
    let file = File::open(&spec.image).with_context(|| spec.image.display().to_string())?;
    let mut decoder = png::Decoder::new(BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info()?;
    ensure!(
        reader.output_buffer_size() <= 128 * 1024 * 1024,
        "reference PNG exceeds 128 MiB decoded"
    );
    let mut data = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut data)?;
    let (w, h) = (info.width as usize, info.height as usize);
    let channels = info.color_type.samples();
    let pixels = || data[..info.buffer_size()].chunks_exact(channels);
    let has_alpha = matches!(
        info.color_type,
        png::ColorType::Rgba | png::ColorType::GrayscaleAlpha
    );
    let alpha = |p: &[u8]| if has_alpha { p[channels - 1] } else { 255 };
    let mode = spec
        .mask
        .as_ref()
        .map(|m| m.mode.as_str())
        .unwrap_or_else(|| {
            if has_alpha && pixels().any(|p| alpha(p) < 128) {
                "alpha"
            } else {
                "dark"
            }
        });
    ensure!(
        matches!(mode, "alpha" | "dark" | "light"),
        "mask.mode must be alpha, dark or light"
    );
    ensure!(
        mode != "alpha" || has_alpha,
        "no alpha channel, choose dark or light mode"
    );
    let threshold = spec.mask.as_ref().and_then(|m| m.threshold).unwrap_or(128);
    let mut columns = vec![(h, 0); w];
    let (mut left, mut right, mut top, mut bottom) = (w, 0, h, 0);
    let mut count = 0usize;
    for (i, p) in pixels().enumerate() {
        let gray = if channels <= 2 {
            p[0]
        } else {
            ((2126 * p[0] as u32 + 7152 * p[1] as u32 + 722 * p[2] as u32 + 5000) / 10000) as u8
        };
        let foreground = match mode {
            "alpha" => alpha(p) >= threshold,
            "dark" => alpha(p) > 0 && gray < threshold,
            _ => alpha(p) > 0 && gray >= threshold,
        };
        if !foreground {
            continue;
        }
        count += 1;
        let (x, y) = (i % w, i / w);
        columns[x].0 = columns[x].0.min(y);
        columns[x].1 = columns[x].1.max(y + 1);
        left = left.min(x);
        right = right.max(x + 1);
        top = top.min(y);
        bottom = bottom.max(y + 1);
    }
    ensure!(
        count > 0 && count < w * h,
        "mask must contain both foreground and background. Check mask.mode and threshold"
    );
    let mut envelope = Envelope::new([left as f64, top as f64], (right - left) as f64);
    for (x, (y0, y1)) in columns.into_iter().enumerate() {
        if y0 == h {
            continue;
        }
        for y in [y0, y1] {
            envelope.edge([x as f64, y as f64], [(x + 1) as f64, y as f64]);
        }
    }
    for (name, &[x, y]) in &spec.landmarks {
        ensure!(
            !name.trim().is_empty()
                && (0.0..=w as f64).contains(&x)
                && (0.0..=h as f64).contains(&y),
            "expected a named landmark within {w}x{h}, got {name:?} at [{x}, {y}]"
        );
    }
    let base = spec
        .baseline
        .as_ref()
        .map(|p| distance(&spec.landmarks, p))
        .transpose()?;
    let mut ratios = BTreeMap::new();
    for (name, pair) in &spec.ratios {
        ensure!(!name.trim().is_empty(), "ratio name is empty");
        let ratio = distance(&spec.landmarks, pair)?
            / base.context("ratios require a baseline landmark pair")?;
        ensure!(ratio.is_finite(), "invalid ratio for {name}");
        ratios.insert(name, ratio);
    }
    let mut warnings = vec![];
    if left == 0 || right == w || top == 0 || bottom == h {
        warnings
            .push("Foreground touches the image edge. Check for cropping or background leakage.");
    }
    if right - left < STRIPS {
        warnings.push("Fewer than 32 pixels across the silhouette. Prefer a larger image.");
    }
    Ok(
        json!({"image":spec.image,"view":spec.view,"flipX":spec.flip_x,"size":[w,h],"bounds":[left,top,right,bottom],
        "mask":{"mode":mode,"threshold":threshold},"foregroundPixels":count,"warnings":warnings,
        "landmarks":spec.landmarks,"baseline":spec.baseline,"baselinePixels":base,"ratios":ratios,
        "profile":envelope.finish(spec.flip_x)}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_and_mesh_agree_after_translation_and_uniform_scaling() {
        let path = std::env::temp_dir().join(format!("gb-mask-{}.png", std::process::id()));
        let mut img = gb_render::Image::new(90, 50, [255; 3]);
        img.fill(10, 5, 64, 32, [0; 3]);
        img.save(&path).unwrap();
        let mut spec = json!({"image":path,"view":"side","landmarks":{"a":[10,5],"b":[74,5],"c":[10,37]},
            "baseline":["a","b"],"ratios":{"body_depth":["a","c"]}});
        let report = measure(&spec).unwrap();
        assert_eq!(report["mask"]["mode"], "dark");
        assert_eq!(report["bounds"], json!([10, 5, 74, 37]));
        assert_eq!(report["ratios"]["body_depth"], 0.5);
        let p = mesh_profile(
            &[[3., 4.], [7., 4.], [7., 6.], [3., 6.]],
            &[0, 1, 2, 0, 2, 3],
        )
        .unwrap();
        assert_eq!(report["profile"], json!(p));
        assert_eq!(p.len(), 64);
        spec["baseline"] = json!(["a", "a"]);
        assert!(measure(&spec).is_err());
        spec["baseline"] = json!(["a", "missing"]);
        assert!(measure(&spec).is_err());
        spec["baseline"] = json!(["a", "b"]);
        spec["mask"] = json!({"mode":"dark","threshold":0});
        assert!(measure(&spec).is_err());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn alpha_handles_disconnected_regions_gaps_and_horizontal_flip() {
        let path = std::env::temp_dir().join(format!("gb-alpha-{}.png", std::process::id()));
        let mut bytes = vec![0; 34 * 20 * 4];
        for (x, y) in [(1, 2), (32, 17)] {
            bytes[(y * 34 + x) * 4 + 3] = 255;
        }
        {
            let mut encoder = png::Encoder::new(File::create(&path).unwrap(), 34, 20);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&bytes)
                .unwrap();
        }
        let r = measure(&json!({"image":path,"view":"top","flipX":true})).unwrap();
        assert_eq!(r["mask"]["mode"], "alpha");
        assert_eq!(r["profile"][0], 15. / 32.);
        assert_eq!(r["profile"][1], 0.5);
        assert_eq!(r["profile"][2], -1.);
        assert_eq!(r["profile"][62], 0.);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn projections_match_the_inspection_cameras() {
        let p = [2., 3., 4.];
        assert_eq!(projection("side").unwrap()(p), [-4., -3.]);
        assert_eq!(projection("front").unwrap()(p), [2., -3.]);
        assert_eq!(projection("top").unwrap()(p), [2., 4.]);
        assert!(projection("rear").is_err());
        let t = mesh_profile(&[[0., 1.], [1., 1.], [1., 0.]], &[0, 1, 2]).unwrap();
        assert_eq!(t[0], 31. / 32.);
        assert_eq!(t[1], 1.);
        assert_eq!(t[62], 0.);
    }
}
