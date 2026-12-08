use anyhow::Result;

/// sRGB8 RGB image.
#[derive(Clone)]
pub struct Image { pub w: usize, pub h: usize, pub px: Vec<[u8; 3]> }

impl Image {
    pub fn new(w: usize, h: usize, c: [u8; 3]) -> Self { Image { w, h, px: vec![c; w * h] } }
    pub fn get(&self, x: usize, y: usize) -> [u8; 3] { self.px[y * self.w + x] }
    pub fn set(&mut self, x: usize, y: usize, c: [u8; 3]) { if x < self.w && y < self.h { self.px[y * self.w + x] = c; } }
    pub fn blit(&mut self, src: &Image, ox: usize, oy: usize) {
        for y in 0..src.h { for x in 0..src.w { self.set(ox + x, oy + y, src.get(x, y)); } }
    }
    pub fn png(&self) -> Vec<u8> {
        let mut out = vec![];
        {
            let mut enc = png::Encoder::new(&mut out, self.w as u32, self.h as u32);
            enc.set_color(png::ColorType::Rgb);
            enc.set_depth(png::BitDepth::Eight);
            let mut wr = enc.write_header().unwrap();
            wr.write_image_data(&self.px.iter().flatten().copied().collect::<Vec<u8>>()).unwrap();
        }
        out
    }
    pub fn save(&self, path: &std::path::Path) -> Result<()> {
        if let Some(p) = path.parent() { std::fs::create_dir_all(p)?; }
        std::fs::write(path, self.png())?;
        Ok(())
    }
    pub fn load_png(bytes: &[u8]) -> Result<(usize, usize, Vec<u8>)> {
        let dec = png::Decoder::new(std::io::Cursor::new(bytes));
        let mut r = dec.read_info()?;
        let mut buf = vec![0; r.output_buffer_size()];
        let info = r.next_frame(&mut buf)?;
        let ch = match info.color_type { png::ColorType::Rgba => 4, png::ColorType::Rgb => 3, png::ColorType::Grayscale => 1, png::ColorType::GrayscaleAlpha => 2, _ => 4 };
        let (w, h) = (info.width as usize, info.height as usize);
        let mut rgba = vec![0u8; w * h * 4];
        for i in 0..w * h {
            for k in 0..4 {
                rgba[4 * i + k] = match (ch, k) { (1, 3) | (3, 3) => 255, (1, _) | (2, 0..=2) => buf[i * ch], (2, 3) => buf[i * ch + 1], _ => buf[i * ch + k] };
            }
        }
        Ok((w, h, rgba))
    }
    /// Box-filter downsample by an integer factor (sRGB averaged in linear).
    pub fn downsample(&self, f: usize) -> Image {
        let (w, h) = (self.w / f, self.h / f);
        let mut out = Image::new(w, h, [0; 3]);
        for y in 0..h { for x in 0..w {
            let mut acc = [0f32; 3];
            for dy in 0..f { for dx in 0..f { let p = self.get(x * f + dx, y * f + dy); for k in 0..3 { acc[k] += srgb_to_lin(p[k]); } } }
            out.set(x, y, acc.map(|v| lin_to_srgb(v / (f * f) as f32)));
        } }
        out
    }
    pub fn text(&mut self, x: usize, y: usize, s: &str, scale: usize, c: [u8; 3]) { crate::font::draw(self, x, y, s, scale, c); }
    pub fn fill(&mut self, x0: usize, y0: usize, w: usize, h: usize, c: [u8; 3]) {
        for y in y0..(y0 + h).min(self.h) { for x in x0..(x0 + w).min(self.w) { self.px[y * self.w + x] = c; } }
    }
}

pub fn srgb_to_lin(c: u8) -> f32 { let c = c as f32 / 255.0; if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) } }
/// Table-driven `lin_to_srgb` (16384 steps; differs by at most one level).
pub fn lin_to_srgb_fast(c: f32) -> u8 {
    static LUT: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let t = LUT.get_or_init(|| (0..=16383).map(|i| lin_to_srgb(i as f32 / 16383.0)).collect());
    t[(c.clamp(0.0, 1.0) * 16383.0 + 0.5) as usize]
}
pub fn lin_to_srgb(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.0031308 { 12.92 * c } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0).round() as u8
}

/// Grid of labelled tiles.
pub fn contact_sheet(tiles: &[(String, Image)], cols: usize, title: Option<&str>) -> Image {
    let (tw, th) = (tiles[0].1.w, tiles[0].1.h);
    let rows = tiles.len().div_ceil(cols);
    let head = if title.is_some() { 28 } else { 0 };
    let mut sheet = Image::new(tw * cols.min(tiles.len()), th * rows + head, [245, 244, 240]);
    if let Some(t) = title { sheet.text(8, 6, t, 2, [40, 40, 40]); }
    for (i, (label, img)) in tiles.iter().enumerate() {
        let (ox, oy) = ((i % cols) * tw, (i / cols) * th + head);
        sheet.blit(img, ox, oy);
        sheet.fill(ox, oy, label.len() * 12 + 10, 22, [255, 255, 255]);
        sheet.text(ox + 5, oy + 4, label, 2, [30, 30, 30]);
    }
    sheet
}
