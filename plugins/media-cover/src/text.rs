//! Title typesetting with the fonts shipped in `assets/fonts/`.
//!
//! Sizes follow PIL: a font size is the em size in pixels, specified at 1080p and
//! scaled by `s = height / 1080`. Tracking is a fraction of the font size.

use ab_glyph::{Font, FontVec, PxScale, ScaleFont, point};
use image::{GrayImage, Luma, imageops};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    /// 未来荧黑 Glow Sans SC Bold.
    CjkBold,
    /// 未来荧黑 Glow Sans SC Heavy.
    CjkHeavy,
    LatinBold,
    LatinBlack,
    LatinSemi,
}

pub const FONT_FILES: [(Face, &str); 5] = [
    (Face::CjkBold, "fonts/glowbold.otf"),
    (Face::CjkHeavy, "fonts/glowheavy.otf"),
    (Face::LatinBold, "fonts/interbold.ttf"),
    (Face::LatinBlack, "fonts/interblack.ttf"),
    (Face::LatinSemi, "fonts/intersemi.ttf"),
];

pub struct Fonts {
    faces: Vec<(Face, FontVec)>,
}

impl Fonts {
    /// Loads every face through `read` (asset path → bytes).
    pub fn load(read: impl Fn(&str) -> Result<Vec<u8>, String>) -> Result<Self, String> {
        let mut faces = Vec::new();
        for (face, path) in FONT_FILES {
            let font =
                FontVec::try_from_vec(read(path)?).map_err(|_| format!("字体 {path} 无法解析"))?;
            faces.push((face, font));
        }
        Ok(Self { faces })
    }

    fn get(&self, face: Face) -> &FontVec {
        &self
            .faces
            .iter()
            .find(|(f, _)| *f == face)
            .expect("all faces are loaded")
            .1
    }

    /// The face that has a glyph for `c`, falling back to the CJK face.
    fn for_char(&self, face: Face, c: char) -> Face {
        if self.get(face).glyph_id(c).0 != 0 {
            face
        } else {
            match face {
                Face::LatinBlack | Face::CjkHeavy => Face::CjkHeavy,
                _ => Face::CjkBold,
            }
        }
    }

    fn scale(&self, face: Face, size: f32) -> PxScale {
        self.get(face)
            .pt_to_px_scale(size)
            .unwrap_or(PxScale::from(size))
    }

    /// Ascent and descent (negative) of `face` at `size`.
    pub fn metrics(&self, face: Face, size: f32) -> (f32, f32) {
        let scaled = self.get(face).as_scaled(self.scale(face, size));
        (scaled.ascent(), scaled.descent())
    }
}

/// Text in one face, size and tracking.
#[derive(Debug, Clone, Copy)]
pub struct Run {
    pub face: Face,
    pub size: f32,
    pub tracking: f32,
}

pub fn is_cjk(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(c as u32,
            0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x2FA1F)
    })
}

/// Pen positions of each character: (face, char, x).
fn layout(fonts: &Fonts, run: Run, text: &str) -> (Vec<(Face, char, f32)>, f32) {
    let mut out = Vec::new();
    let mut pen = 0.0f32;
    let mut prev: Option<(Face, ab_glyph::GlyphId)> = None;
    let chars: Vec<char> = text.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        let face = fonts.for_char(run.face, c);
        let font = fonts.get(face);
        let scaled = font.as_scaled(fonts.scale(face, run.size));
        let id = font.glyph_id(c);
        if let Some((pf, pid)) = prev
            && pf == face
        {
            pen += scaled.kern(pid, id);
        }
        out.push((face, c, pen));
        pen += scaled.h_advance(id);
        if i + 1 < chars.len() {
            pen += run.tracking * run.size;
        }
        prev = Some((face, id));
    }
    (out, pen)
}

pub fn width(fonts: &Fonts, run: Run, text: &str) -> f32 {
    layout(fonts, run, text).1
}

/// One line as a coverage mask: the box spans the face's ascent to descent, so lines
/// of the same run stack evenly. Returns the mask and the baseline's y.
pub fn line_mask(fonts: &Fonts, run: Run, text: &str) -> (GrayImage, f32) {
    let (glyphs, advance) = layout(fonts, run, text);
    let (ascent, descent) = fonts.metrics(run.face, run.size);
    let pad = (run.size * 0.15).ceil();
    let w = (advance + pad * 2.0).ceil().max(1.0) as u32;
    let h = (ascent - descent + pad * 2.0).ceil().max(1.0) as u32;
    let mut mask = GrayImage::new(w, h);
    let baseline = pad + ascent;
    for (face, c, x) in glyphs {
        let font = fonts.get(face);
        let glyph = font
            .glyph_id(c)
            .with_scale_and_position(fonts.scale(face, run.size), point(pad + x, baseline));
        if let Some(outlined) = font.outline_glyph(glyph) {
            let b = outlined.px_bounds();
            outlined.draw(|gx, gy, cov| {
                let (px, py) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                if px >= 0 && py >= 0 && (px as u32) < w && (py as u32) < h {
                    let p = mask.get_pixel_mut(px as u32, py as u32);
                    p[0] = p[0].max((cov * 255.0).round() as u8);
                }
            });
        }
    }
    (mask, baseline)
}

/// Splits a title into two balanced lines (by words, else by characters).
pub fn split_title(text: &str) -> [String; 2] {
    let words: Vec<&str> = text.split(' ').collect();
    if words.len() > 1 {
        let best = (1..words.len())
            .min_by_key(|&i| {
                let (a, b) = (words[..i].join(" "), words[i..].join(" "));
                a.chars().count().abs_diff(b.chars().count())
            })
            .unwrap_or(1);
        return [words[..best].join(" "), words[best..].join(" ")];
    }
    let chars: Vec<char> = text.chars().collect();
    let mid = chars.len().div_ceil(2);
    [chars[..mid].iter().collect(), chars[mid..].iter().collect()]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
}

/// Stacked lines; the mask is as wide as the widest line (or `min_width`).
pub struct Paragraph {
    pub mask: GrayImage,
    /// Distance from the mask's top to the first line's ink top.
    pub ink_top: f32,
    /// Height from the first line's ink top to the last line's ink bottom.
    pub ink_height: f32,
    pub width: f32,
}

pub fn paragraph(
    fonts: &Fonts,
    run: Run,
    lines: &[String],
    line_height: f32,
    align: Align,
    min_width: f32,
) -> Paragraph {
    let masks: Vec<(GrayImage, f32)> = lines.iter().map(|l| line_mask(fonts, run, l)).collect();
    let widths: Vec<f32> = lines.iter().map(|l| width(fonts, run, l)).collect();
    let pad = (run.size * 0.15).ceil();
    let max_w = widths.iter().copied().fold(min_width, f32::max);
    let step = run.size * line_height;
    let first_h = masks.first().map_or(1, |m| m.0.height());
    let h = first_h as f32 + step * (lines.len().saturating_sub(1)) as f32;
    let mut mask = GrayImage::new((max_w + pad * 2.0).ceil() as u32, h.ceil().max(1.0) as u32);
    for (i, ((m, _), w)) in masks.iter().zip(&widths).enumerate() {
        let x = match align {
            Align::Left => 0.0,
            Align::Center => (max_w - w) / 2.0,
        };
        let y = step * i as f32;
        for (mx, my, p) in m.enumerate_pixels() {
            let (tx, ty) = (x as i64 + i64::from(mx), y as i64 + i64::from(my));
            if tx >= 0 && ty >= 0 && (tx as u32) < mask.width() && (ty as u32) < mask.height() {
                let d = mask.get_pixel_mut(tx as u32, ty as u32);
                d[0] = d[0].max(p[0]);
            }
        }
    }
    let (ink_top, ink_height) = match crate::raster::bbox(&mask) {
        Some((_, y0, _, y1)) => (y0 as f32, (y1 - y0) as f32),
        None => (pad, 0.0),
    };
    Paragraph {
        mask,
        ink_top,
        ink_height,
        width: max_w,
    }
}

/// Lines and size for `text` within `max_width`: one line, else two, shrinking as needed.
pub fn fit(fonts: &Fonts, mut run: Run, text: &str, max_width: f32) -> (Vec<String>, Run) {
    if width(fonts, run, text) <= max_width {
        return (vec![text.to_owned()], run);
    }
    let lines: Vec<String> = if text.chars().count() > 1 {
        split_title(text)
            .into_iter()
            .filter(|l| !l.is_empty())
            .collect()
    } else {
        vec![text.to_owned()]
    };
    for _ in 0..40 {
        if lines.iter().all(|l| width(fonts, run, l) <= max_width) {
            break;
        }
        run.size *= 0.93;
    }
    (lines, run)
}

/// Pads a mask on every side.
pub fn padded(mask: &GrayImage, pad: u32) -> GrayImage {
    let mut out = GrayImage::from_pixel(mask.width() + pad * 2, mask.height() + pad * 2, Luma([0]));
    imageops::overlay(&mut out, mask, i64::from(pad), i64::from(pad));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_titles_evenly() {
        assert_eq!(
            split_title("The Lord of the Rings"),
            ["The Lord of".to_owned(), "the Rings".to_owned()]
        );
        assert_eq!(
            split_title("精选电影库"),
            ["精选电".to_owned(), "影库".to_owned()]
        );
    }

    #[test]
    fn detects_cjk() {
        assert!(is_cjk("电影 Movies"));
        assert!(!is_cjk("MOVIES"));
    }
}
