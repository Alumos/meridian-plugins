//! Cover encoding: a still JPEG, or a looping GIF with one shared palette.

use std::borrow::Cow;

use color_quant::NeuQuant;
use image::RgbImage;
use image::codecs::jpeg::JpegEncoder;

use crate::styles::Style;

pub fn jpeg(img: &RgbImage, quality: u8) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, quality)
        .encode_image(img)
        .map_err(|e| format!("编码 JPEG 失败：{e}"))?;
    Ok(out)
}

/// Renders `frames` frames of one loop at `fps` into an endlessly looping GIF.
///
/// The palette is learnt once from a sample of frames, so colours do not flicker
/// between frames; pixels map through a 15-bit lookup table.
pub fn gif(style: &dyn Style, w: u32, h: u32, frames: usize, fps: f32) -> Result<Vec<u8>, String> {
    let samples = 12.min(frames).max(1);
    let mut rgba = Vec::new();
    for k in 0..samples {
        let frame = style.frame(k as f32 / samples as f32);
        for p in frame.pixels().step_by(3) {
            rgba.extend_from_slice(&[p[0], p[1], p[2], 255]);
        }
    }
    let quant = NeuQuant::new(10, 256, &rgba);
    let palette = quant.color_map_rgb();
    let mut lut = vec![u16::MAX; 1 << 15];

    let mut out = Vec::new();
    {
        let mut encoder = gif::Encoder::new(&mut out, w as u16, h as u16, &palette)
            .map_err(|e| format!("编码 GIF 失败：{e}"))?;
        encoder
            .set_repeat(gif::Repeat::Infinite)
            .map_err(|e| format!("编码 GIF 失败：{e}"))?;
        for i in 0..frames {
            let frame = style.frame(i as f32 / frames as f32);
            let indices: Vec<u8> = frame
                .pixels()
                .map(|p| {
                    let key = (usize::from(p[0] >> 3) << 10)
                        | (usize::from(p[1] >> 3) << 5)
                        | usize::from(p[2] >> 3);
                    if lut[key] == u16::MAX {
                        let center = [p[0] | 4, p[1] | 4, p[2] | 4, 255];
                        lut[key] = quant.index_of(&center) as u16;
                    }
                    lut[key] as u8
                })
                .collect();
            // Centiseconds, accumulated so the loop keeps its exact length.
            let delay = ((i + 1) as f32 * 100.0 / fps).round() - (i as f32 * 100.0 / fps).round();
            let gif_frame = gif::Frame {
                width: w as u16,
                height: h as u16,
                buffer: Cow::Owned(indices),
                delay: delay as u16,
                ..gif::Frame::default()
            };
            encoder
                .write_frame(&gif_frame)
                .map_err(|e| format!("编码 GIF 失败：{e}"))?;
        }
    }
    Ok(out)
}
