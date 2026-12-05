//! Cover encoding: a still JPEG, or a looping GIF with one shared palette.

use std::borrow::Cow;

use color_quant::NeuQuant;
use image::RgbImage;
use image::codecs::jpeg::JpegEncoder;

use crate::styles::Style;

/// Palette slot reserved for "keep the previous frame's pixel".
const TRANSPARENT: u8 = 255;
/// Colours closer than this (squared RGB distance) count as unchanged between
/// frames: invisible at cover size, and the main cost of a naive GIF.
const KEEP_DISTANCE: i32 = 3 * 12 * 12;

pub fn jpeg(img: &RgbImage, quality: u8) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, quality)
        .encode_image(img)
        .map_err(|e| format!("编码 JPEG 失败：{e}"))?;
    Ok(out)
}

fn gif_err(e: impl std::fmt::Display) -> String {
    format!("编码 GIF 失败：{e}")
}

/// Renders `frames` frames of one loop at `fps` into an endlessly looping GIF.
///
/// The palette is learnt once from a sample of frames, so colours do not flicker
/// between frames; pixels map through a 15-bit lookup table. After the first
/// frame only the pixels that visibly changed are stored, cropped to the
/// changed area, and the rest stays transparent over the previous frame.
/// Frames without visible change are folded into the previous frame's delay.
pub fn gif(style: &dyn Style, w: u32, h: u32, frames: usize, fps: f32) -> Result<Vec<u8>, String> {
    let samples = 12.min(frames).max(1);
    let mut rgba = Vec::new();
    for k in 0..samples {
        let frame = style.frame(k as f32 / samples as f32);
        for p in frame.pixels().step_by(3) {
            rgba.extend_from_slice(&[p[0], p[1], p[2], 255]);
        }
    }
    // NeuQuant trains on every `sample_factor`-th pixel; keep ~30k samples so a
    // small cover still learns a good palette.
    let sample_factor = (rgba.len() / 4 / 30_000).clamp(1, 10) as i32;
    let quant = NeuQuant::new(sample_factor, usize::from(TRANSPARENT), &rgba);
    let mut palette = quant.color_map_rgb();
    palette.resize((usize::from(TRANSPARENT) + 1) * 3, 0);
    let color = |i: u8| {
        let i = usize::from(i) * 3;
        [
            i32::from(palette[i]),
            i32::from(palette[i + 1]),
            i32::from(palette[i + 2]),
        ]
    };
    let mut lut = vec![u16::MAX; 1 << 15];

    let (width, height) = (w as usize, h as usize);
    let mut shown: Vec<u8> = Vec::new();
    let mut pending: Option<gif::Frame<'static>> = None;
    let mut out = Vec::new();
    {
        let mut encoder =
            gif::Encoder::new(&mut out, w as u16, h as u16, &palette).map_err(gif_err)?;
        encoder.set_repeat(gif::Repeat::Infinite).map_err(gif_err)?;
        for i in 0..frames {
            // Centiseconds, accumulated so the loop keeps its exact length.
            let delay = ((i + 1) as f32 * 100.0 / fps).round() - (i as f32 * 100.0 / fps).round();
            let indices: Vec<u8> = style
                .frame(i as f32 / frames as f32)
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

            if shown.is_empty() {
                pending = Some(gif::Frame {
                    width: w as u16,
                    height: h as u16,
                    buffer: Cow::Owned(indices.clone()),
                    delay: delay as u16,
                    dispose: gif::DisposalMethod::Keep,
                    ..gif::Frame::default()
                });
                shown = indices;
                continue;
            }

            let (mut x0, mut y0, mut x1, mut y1) = (width, height, 0, 0);
            let mut changed = vec![false; width * height];
            for (k, (&new, old)) in indices.iter().zip(shown.iter_mut()).enumerate() {
                if new == *old {
                    continue;
                }
                let (a, b) = (color(new), color(*old));
                let d = (a[0] - b[0]).pow(2) + (a[1] - b[1]).pow(2) + (a[2] - b[2]).pow(2);
                if d <= KEEP_DISTANCE {
                    continue;
                }
                *old = new;
                changed[k] = true;
                let (x, y) = (k % width, k / width);
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
            if x1 == 0 {
                if let Some(frame) = pending.as_mut() {
                    frame.delay += delay as u16;
                }
                continue;
            }
            let mut buffer = Vec::with_capacity((x1 - x0) * (y1 - y0));
            for y in y0..y1 {
                for x in x0..x1 {
                    let k = y * width + x;
                    buffer.push(if changed[k] { indices[k] } else { TRANSPARENT });
                }
            }
            if let Some(frame) = pending.take() {
                encoder.write_frame(&frame).map_err(gif_err)?;
            }
            pending = Some(gif::Frame {
                left: x0 as u16,
                top: y0 as u16,
                width: (x1 - x0) as u16,
                height: (y1 - y0) as u16,
                buffer: Cow::Owned(buffer),
                delay: delay as u16,
                dispose: gif::DisposalMethod::Keep,
                transparent: Some(TRANSPARENT),
                ..gif::Frame::default()
            });
        }
        if let Some(frame) = pending.take() {
            encoder.write_frame(&frame).map_err(gif_err)?;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use image::Rgb;

    use super::*;

    /// Flat colour bands with a square sliding across them, still for the second half.
    struct Slide;

    impl Style for Slide {
        fn frame(&self, phase: f32) -> RgbImage {
            let x = (phase.min(0.5) * 2.0 * 120.0) as u32;
            RgbImage::from_fn(160, 90, |px, py| {
                if (x..x + 30).contains(&px) && (30..60).contains(&py) {
                    Rgb([240, 200, 40])
                } else {
                    [
                        Rgb([30, 60, 120]),
                        Rgb([200, 40, 60]),
                        Rgb([20, 140, 70]),
                        Rgb([240, 240, 240]),
                    ][(px / 40) as usize]
                }
            })
        }
    }

    #[test]
    fn delta_frames_composite_back_to_the_animation() {
        let (frames, fps) = (20, 10.0);
        let bytes = gif(&Slide, 160, 90, frames, fps).unwrap();
        let mut options = ::gif::DecodeOptions::new();
        options.set_color_output(::gif::ColorOutput::Indexed);
        let mut decoder = options.read_info(bytes.as_slice()).unwrap();
        let palette = decoder.global_palette().unwrap().to_vec();
        let mut canvas = vec![0u8; 160 * 90];
        let (mut elapsed, mut decoded) = (0u32, 0);
        while let Some(frame) = decoder.read_next_frame().unwrap() {
            for (k, &index) in frame.buffer.iter().enumerate() {
                if Some(index) == frame.transparent {
                    continue;
                }
                let (x, y) = (
                    usize::from(frame.left) + k % usize::from(frame.width),
                    usize::from(frame.top) + k / usize::from(frame.width),
                );
                canvas[y * 160 + x] = index;
            }
            let shown = (elapsed as f32 / 100.0 * fps).round() as usize;
            elapsed += u32::from(frame.delay);
            decoded += 1;
            let expected = Slide.frame(shown as f32 / frames as f32);
            let off = expected
                .pixels()
                .zip(&canvas)
                .filter(|(p, i)| {
                    let c = &palette[usize::from(**i) * 3..usize::from(**i) * 3 + 3];
                    (0..3).any(|n| (i32::from(p[n]) - i32::from(c[n])).abs() > 12)
                })
                .count();
            assert_eq!(off, 0, "frame {shown}: {off} pixels off");
        }
        assert_eq!(elapsed, frames as u32 * 10, "the loop keeps its length");
        assert!(decoded < frames, "still frames are folded into one");
    }
}
