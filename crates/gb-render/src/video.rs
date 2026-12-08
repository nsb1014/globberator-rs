//! MP4 through ffmpeg (raw RGB frames on stdin). Needs ffmpeg on PATH or FFMPEG.
use crate::image::Image;
use anyhow::{bail, Context, Result};
use std::io::Write;
use std::process::{Child, Command, Stdio};

/// Streams frames to ffmpeg as they are rendered.
pub struct Mp4Writer { child: Child, w: usize, h: usize, frames: usize }

impl Mp4Writer {
    pub fn new(w: usize, h: usize, fps: f64, out: &std::path::Path) -> Result<Self> {
        let (w, h) = (w & !1, h & !1);
        let ffmpeg = std::env::var("FFMPEG").unwrap_or_else(|_| "ffmpeg".into());
        if let Some(p) = out.parent() { if !p.as_os_str().is_empty() { std::fs::create_dir_all(p)?; } }
        let child = Command::new(&ffmpeg)
            .args(["-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", &format!("{w}x{h}"), "-r", &fps.to_string(), "-i", "-",
                   "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", "-crf", "20"])
            .arg(out)
            .stdin(Stdio::piped()).spawn().with_context(|| format!("could not start {ffmpeg} (install ffmpeg or set FFMPEG)"))?;
        Ok(Mp4Writer { child, w, h, frames: 0 })
    }
    pub fn push(&mut self, f: &Image) -> Result<()> {
        let mut buf = Vec::with_capacity(self.w * self.h * 3);
        for y in 0..self.h { for x in 0..self.w { buf.extend_from_slice(&f.get(x, y)); } }
        self.child.stdin.as_mut().unwrap().write_all(&buf)?;
        self.frames += 1;
        Ok(())
    }
    pub fn finish(mut self) -> Result<usize> {
        drop(self.child.stdin.take());
        let st = self.child.wait()?;
        if !st.success() { bail!("ffmpeg failed ({st})"); }
        if self.frames == 0 { bail!("no frames to encode"); }
        Ok(self.frames)
    }
}

pub fn encode_mp4(frames: &[Image], fps: f64, out: &std::path::Path) -> Result<()> {
    if frames.is_empty() { bail!("no frames to encode"); }
    let mut w = Mp4Writer::new(frames[0].w, frames[0].h, fps, out)?;
    for f in frames { w.push(f)?; }
    w.finish()?;
    Ok(())
}
