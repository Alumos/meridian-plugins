//! Raster helpers: fitting, blur, masks and compositing on 8-bit images.
//!
//! Frames are opaque `RgbImage`s; layers (titles, chips) are `RgbaImage`s or a
//! `GrayImage` coverage mask plus a colour.

use image::imageops::{self, FilterType};
use image::{GrayImage, Luma, Rgb, RgbImage, Rgba, RgbaImage};

pub type Color = [u8; 3];

pub fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

pub fn smooth(v: f32) -> f32 {
    let v = clamp01(v);
    v * v * (3.0 - 2.0 * v)
}

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let f = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    [f(a[0], b[0]), f(a[1], b[1]), f(a[2], b[2])]
}

fn to_u8(v: f32) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

/// Scales `src` to cover `w`×`h` and crops; `focus` (0..1) picks which part stays.
pub fn cover(src: &RgbImage, w: u32, h: u32, focus: (f32, f32)) -> RgbImage {
    let (sw, sh) = (src.width() as f32, src.height() as f32);
    let scale = (w as f32 / sw).max(h as f32 / sh);
    let (cw, ch) = ((w as f32 / scale).min(sw), (h as f32 / scale).min(sh));
    let x = ((sw - cw) * focus.0).clamp(0.0, sw - cw);
    let y = ((sh - ch) * focus.1).clamp(0.0, sh - ch);
    let cropped = imageops::crop_imm(
        src,
        x as u32,
        y as u32,
        (cw as u32).max(1),
        (ch as u32).max(1),
    )
    .to_image();
    imageops::resize(&cropped, w.max(1), h.max(1), FilterType::Triangle)
}

/// PIL `ImageEnhance.Brightness`.
pub fn brightness(img: &RgbImage, factor: f32) -> RgbImage {
    let mut out = img.clone();
    for p in out.pixels_mut() {
        for c in &mut p.0 {
            *c = to_u8(f32::from(*c) * factor);
        }
    }
    out
}

/// PIL `ImageEnhance.Contrast`: blends with the mean grey.
pub fn contrast(img: &RgbImage, factor: f32) -> RgbImage {
    let n = (img.width() * img.height()).max(1) as f32;
    let mean = img
        .pixels()
        .map(|p| 0.299 * f32::from(p[0]) + 0.587 * f32::from(p[1]) + 0.114 * f32::from(p[2]))
        .sum::<f32>()
        / n;
    let mut out = img.clone();
    for p in out.pixels_mut() {
        for c in &mut p.0 {
            *c = to_u8(mean + (f32::from(*c) - mean) * factor);
        }
    }
    out
}

/// PIL `ImageEnhance.Color`: blends with the pixel's own grey.
pub fn saturate(img: &RgbImage, factor: f32) -> RgbImage {
    let mut out = img.clone();
    for p in out.pixels_mut() {
        let g = 0.299 * f32::from(p[0]) + 0.587 * f32::from(p[1]) + 0.114 * f32::from(p[2]);
        for c in &mut p.0 {
            *c = to_u8(g + (f32::from(*c) - g) * factor);
        }
    }
    out
}

pub fn blend(a: &RgbImage, b: &RgbImage, t: f32) -> RgbImage {
    let mut out = a.clone();
    for (o, q) in out.pixels_mut().zip(b.pixels()) {
        for i in 0..3 {
            o[i] = to_u8(f32::from(o[i]) + (f32::from(q[i]) - f32::from(o[i])) * t);
        }
    }
    out
}

/// Autocontrast with `cutoff` (fraction) clipped at each end, per channel.
pub fn autocontrast(img: &RgbImage, cutoff: f32) -> RgbImage {
    let mut out = img.clone();
    let n = (img.width() * img.height()) as f32;
    for ch in 0..3 {
        let mut hist = [0u32; 256];
        for p in img.pixels() {
            hist[p[ch] as usize] += 1;
        }
        let cut = (n * cutoff) as u32;
        let (mut lo, mut acc) = (0usize, 0u32);
        while lo < 255 && acc + hist[lo] <= cut {
            acc += hist[lo];
            lo += 1;
        }
        let (mut hi, mut acc) = (255usize, 0u32);
        while hi > 0 && acc + hist[hi] <= cut {
            acc += hist[hi];
            hi -= 1;
        }
        if hi <= lo {
            continue;
        }
        let scale = 255.0 / (hi - lo) as f32;
        for p in out.pixels_mut() {
            p[ch] = to_u8((f32::from(p[ch]) - lo as f32) * scale);
        }
    }
    out
}

fn box_pass(data: &mut [f32], w: usize, h: usize, ch: usize, r: usize, horizontal: bool) {
    if r == 0 {
        return;
    }
    let (len, lines) = if horizontal { (w, h) } else { (h, w) };
    let idx = |line: usize, i: usize| {
        if horizontal {
            (line * w + i) * ch
        } else {
            (i * w + line) * ch
        }
    };
    let mut buf = vec![0f32; len * ch];
    let norm = 1.0 / (2 * r + 1) as f32;
    for line in 0..lines {
        for c in 0..ch {
            let at = |i: isize| data[idx(line, i.clamp(0, len as isize - 1) as usize) + c];
            let mut sum: f32 = (-(r as isize)..=r as isize).map(at).sum();
            for i in 0..len {
                buf[i * ch + c] = sum * norm;
                sum += at(i as isize + r as isize + 1) - at(i as isize - r as isize);
            }
        }
        for i in 0..len {
            for c in 0..ch {
                data[idx(line, i) + c] = buf[i * ch + c];
            }
        }
    }
}

/// Three box passes approximate a Gaussian of standard deviation `sigma`.
fn blur_f32(data: &mut [f32], w: usize, h: usize, ch: usize, sigma: f32) {
    let r = ((sigma * sigma * 4.0 + 1.0).sqrt() / 2.0).round() as usize;
    for _ in 0..3 {
        box_pass(data, w, h, ch, r, true);
        box_pass(data, w, h, ch, r, false);
    }
}

pub fn blur_rgb(img: &RgbImage, sigma: f32) -> RgbImage {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let mut data: Vec<f32> = img.as_raw().iter().map(|&v| f32::from(v)).collect();
    blur_f32(&mut data, w, h, 3, sigma);
    RgbImage::from_raw(w as u32, h as u32, data.into_iter().map(to_u8).collect()).expect("size")
}

pub fn blur_gray(img: &GrayImage, sigma: f32) -> GrayImage {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let mut data: Vec<f32> = img.as_raw().iter().map(|&v| f32::from(v)).collect();
    blur_f32(&mut data, w, h, 1, sigma);
    GrayImage::from_raw(w as u32, h as u32, data.into_iter().map(to_u8).collect()).expect("size")
}

/// Anti-aliased rounded rectangle coverage.
pub fn rounded_mask(w: u32, h: u32, radius: f32) -> GrayImage {
    let r = radius.min(w as f32 / 2.0).min(h as f32 / 2.0).max(0.0);
    GrayImage::from_fn(w, h, |x, y| {
        let px = x as f32 + 0.5;
        let py = y as f32 + 0.5;
        let dx = (r - px).max(px - (w as f32 - r)).max(0.0);
        let dy = (r - py).max(py - (h as f32 - r)).max(0.0);
        let d = (dx * dx + dy * dy).sqrt() - r;
        let cover = if dx > 0.0 && dy > 0.0 {
            clamp01(0.5 - d)
        } else {
            1.0
        };
        Luma([to_u8(cover * 255.0)])
    })
}

/// Ring of `width` inside a rounded rectangle.
pub fn rounded_border(w: u32, h: u32, radius: f32, width: f32) -> GrayImage {
    let outer = rounded_mask(w, h, radius);
    let iw = (w as f32 - 2.0 * width).max(0.0) as u32;
    let ih = (h as f32 - 2.0 * width).max(0.0) as u32;
    let inner = rounded_mask(iw, ih, (radius - width).max(0.0));
    let off = width.round() as u32;
    GrayImage::from_fn(w, h, |x, y| {
        let o = outer.get_pixel(x, y)[0];
        let i = if x >= off && y >= off && x - off < iw && y - off < ih {
            inner.get_pixel(x - off, y - off)[0]
        } else {
            0
        };
        Luma([o.saturating_sub(i)])
    })
}

/// Paints `color` through `mask` placed at (`x`, `y`) with `opacity`.
pub fn paint(canvas: &mut RgbImage, mask: &GrayImage, x: i32, y: i32, color: Color, opacity: f32) {
    let (cw, ch) = (canvas.width() as i32, canvas.height() as i32);
    for my in 0..mask.height() as i32 {
        let ty = y + my;
        if ty < 0 || ty >= ch {
            continue;
        }
        for mx in 0..mask.width() as i32 {
            let tx = x + mx;
            if tx < 0 || tx >= cw {
                continue;
            }
            let a = f32::from(mask.get_pixel(mx as u32, my as u32)[0]) / 255.0 * opacity;
            if a <= 0.0 {
                continue;
            }
            let p = canvas.get_pixel_mut(tx as u32, ty as u32);
            for i in 0..3 {
                p[i] = to_u8(f32::from(p[i]) + (f32::from(color[i]) - f32::from(p[i])) * a);
            }
        }
    }
}

/// Composites an RGBA layer at (`x`, `y`) with extra `opacity`.
pub fn over(canvas: &mut RgbImage, layer: &RgbaImage, x: i32, y: i32, opacity: f32) {
    let (cw, ch) = (canvas.width() as i32, canvas.height() as i32);
    for ly in 0..layer.height() as i32 {
        let ty = y + ly;
        if ty < 0 || ty >= ch {
            continue;
        }
        for lx in 0..layer.width() as i32 {
            let tx = x + lx;
            if tx < 0 || tx >= cw {
                continue;
            }
            let s = layer.get_pixel(lx as u32, ly as u32);
            let a = f32::from(s[3]) / 255.0 * opacity;
            if a <= 0.0 {
                continue;
            }
            let p = canvas.get_pixel_mut(tx as u32, ty as u32);
            for i in 0..3 {
                p[i] = to_u8(f32::from(p[i]) + (f32::from(s[i]) - f32::from(p[i])) * a);
            }
        }
    }
}

/// Composites `src` onto an RGBA layer (straight alpha "over").
pub fn over_rgba(dst: &mut RgbaImage, src: &RgbaImage, x: i32, y: i32) {
    for sy in 0..src.height() as i32 {
        for sx in 0..src.width() as i32 {
            let (tx, ty) = (x + sx, y + sy);
            if tx < 0 || ty < 0 || tx >= dst.width() as i32 || ty >= dst.height() as i32 {
                continue;
            }
            let s = src.get_pixel(sx as u32, sy as u32);
            let sa = f32::from(s[3]) / 255.0;
            if sa <= 0.0 {
                continue;
            }
            let d = dst.get_pixel_mut(tx as u32, ty as u32);
            let da = f32::from(d[3]) / 255.0;
            let oa = sa + da * (1.0 - sa);
            for i in 0..3 {
                let v = (f32::from(s[i]) * sa + f32::from(d[i]) * da * (1.0 - sa)) / oa.max(1e-6);
                d[i] = to_u8(v);
            }
            d[3] = to_u8(oa * 255.0);
        }
    }
}

/// A solid-colour RGBA layer from a coverage mask.
pub fn colored(mask: &GrayImage, color: Color, alpha: f32) -> RgbaImage {
    RgbaImage::from_fn(mask.width(), mask.height(), |x, y| {
        let a = f32::from(mask.get_pixel(x, y)[0]) * alpha;
        Rgba([color[0], color[1], color[2], to_u8(a)])
    })
}

/// Drop shadow of `mask`, padded by `pad` pixels on each side.
pub fn shadow(mask: &GrayImage, sigma: f32, pad: u32) -> GrayImage {
    let mut padded = GrayImage::new(mask.width() + pad * 2, mask.height() + pad * 2);
    imageops::overlay(&mut padded, mask, i64::from(pad), i64::from(pad));
    blur_gray(&padded, sigma)
}

pub fn crop(img: &RgbImage, x: u32, y: u32, w: u32, h: u32) -> RgbImage {
    imageops::crop_imm(img, x, y, w.max(1), h.max(1)).to_image()
}

pub fn paste(canvas: &mut RgbImage, img: &RgbImage, x: i64, y: i64) {
    imageops::replace(canvas, img, x, y);
}

pub fn solid(w: u32, h: u32, color: Color) -> RgbImage {
    RgbImage::from_pixel(w, h, Rgb(color))
}

/// Ink bounding box of a mask: (x0, y0, x1, y1), exclusive.
pub fn bbox(mask: &GrayImage) -> Option<(u32, u32, u32, u32)> {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for (x, y, p) in mask.enumerate_pixels() {
        if p[0] > 0 {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x + 1);
            y1 = y1.max(y + 1);
        }
    }
    (x1 > x0).then_some((x0, y0, x1, y1))
}

/// Deterministic pseudo-random numbers (xorshift64*), so frames are reproducible.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub fn next_f32(&mut self) -> f32 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        ((self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 40) as f32) / (1u64 << 24) as f32
    }

    /// Integer in `lo..hi`.
    pub fn range(&mut self, lo: i32, hi: i32) -> i32 {
        if hi <= lo {
            return lo;
        }
        lo + (self.next_f32() * (hi - lo) as f32) as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_mask_is_full_inside_and_soft_at_corners() {
        let m = rounded_mask(40, 20, 8.0);
        assert_eq!(m.get_pixel(20, 10)[0], 255);
        assert_eq!(m.get_pixel(0, 0)[0], 0);
        assert!(m.get_pixel(39, 10)[0] > 200);
    }

    #[test]
    fn blur_keeps_flat_images_flat() {
        let img = solid(30, 20, [100, 150, 200]);
        let b = blur_rgb(&img, 4.0);
        assert_eq!(b.get_pixel(3, 3).0, [100, 150, 200]);
    }

    #[test]
    fn cover_fills_target() {
        let src = solid(300, 100, [1, 2, 3]);
        let out = cover(&src, 50, 80, (0.5, 0.5));
        assert_eq!(out.dimensions(), (50, 80));
    }
}

/// Resizes without changing the colour space.
pub fn resize_rgb(img: &RgbImage, w: u32, h: u32) -> RgbImage {
    imageops::resize(img, w.max(1), h.max(1), FilterType::Triangle)
}

/// Zooms in and pans over the available crop, with pan in -1..=1.
pub fn slid(img: &RgbImage, zoom: f32, pan_x: f32, pan_y: f32) -> RgbImage {
    let (w, h) = img.dimensions();
    let zoom = zoom.max(1.0);
    let (cw, ch) = (
        ((w as f32 / zoom).round() as u32).max(1),
        ((h as f32 / zoom).round() as u32).max(1),
    );
    let x = ((w - cw) as f32 * clamp01(pan_x * 0.5 + 0.5)).round() as u32;
    let y = ((h - ch) as f32 * clamp01(pan_y * 0.5 + 0.5)).round() as u32;
    imageops::resize(
        &imageops::crop_imm(img, x, y, cw, ch).to_image(),
        w,
        h,
        FilterType::Triangle,
    )
}

pub fn rounded_card(img: &RgbImage, radius: f32) -> RgbaImage {
    let mask = rounded_mask(img.width(), img.height(), radius);
    RgbaImage::from_fn(img.width(), img.height(), |x, y| {
        let [r, g, b] = img.get_pixel(x, y).0;
        Rgba([r, g, b, mask.get_pixel(x, y)[0]])
    })
}

/// Rotates around the layer centre, sampling premultiplied colour across transparent edges.
pub fn rotate_rgba(src: &RgbaImage, deg: f32) -> RgbaImage {
    if deg.abs() < 0.001 {
        return src.clone();
    }
    let (sin, cos) = deg.to_radians().sin_cos();
    let (sw, sh) = (src.width() as f32, src.height() as f32);
    let w = (sw * cos.abs() + sh * sin.abs()).ceil() as u32;
    let h = (sw * sin.abs() + sh * cos.abs()).ceil() as u32;
    RgbaImage::from_fn(w, h, |x, y| {
        let (x, y) = (
            x as f32 + 0.5 - w as f32 / 2.0,
            y as f32 + 0.5 - h as f32 / 2.0,
        );
        let sx = cos * x + sin * y + (sw - 1.0) / 2.0;
        let sy = cos * y - sin * x + (sh - 1.0) / 2.0;
        let (bx, by) = (sx.floor() as i32, sy.floor() as i32);
        let (fx, fy) = (sx - bx as f32, sy - by as f32);
        let mut rgba = [0.0; 4];
        for (dy, v) in [(0, 1.0 - fy), (1, fy)] {
            for (dx, u) in [(0, 1.0 - fx), (1, fx)] {
                let (ix, iy) = ((bx + dx) as u32, (by + dy) as u32);
                if ix < src.width() && iy < src.height() {
                    let p = src.get_pixel(ix, iy);
                    let a = u * v * f32::from(p[3]);
                    rgba[3] += a;
                    for c in 0..3 {
                        rgba[c] += a * f32::from(p[c]);
                    }
                }
            }
        }
        let a = rgba[3];
        if a == 0.0 {
            Rgba([0; 4])
        } else {
            Rgba([
                to_u8(rgba[0] / a),
                to_u8(rgba[1] / a),
                to_u8(rgba[2] / a),
                to_u8(a),
            ])
        }
    })
}

pub fn card_with_shadow(
    img: &RgbImage,
    radius: f32,
    border_alpha: f32,
    shadow_sigma: f32,
    shadow_alpha: f32,
    pad: u32,
) -> RgbaImage {
    let (w, h) = img.dimensions();
    let mask = rounded_mask(w, h, radius);
    let mut out = colored(&shadow(&mask, shadow_sigma, pad), [0, 0, 0], shadow_alpha);
    let offset = pad as i32;
    over_rgba(&mut out, &rounded_card(img, radius), offset, offset);
    if border_alpha > 0.0 {
        let edge = colored(
            &rounded_border(w, h, radius, (h as f32 * 0.006).round().max(1.0)),
            [255, 255, 255],
            border_alpha,
        );
        over_rgba(&mut out, &edge, offset, offset);
    }
    out
}

pub fn arch_mask(w: u32, h: u32, arch_ratio: f32) -> GrayImage {
    let rx = w as f32 * 0.5;
    let ry = (w as f32 * arch_ratio).clamp(1.0, h.max(1) as f32);
    GrayImage::from_fn(w, h, |x, y| {
        let x = (x as f32 + 0.5 - rx) / rx.max(1.0);
        let y = ((ry - y as f32 - 0.5) / ry).max(0.0);
        Luma([to_u8(
            255.0 * clamp01(0.5 + (1.0 - x.hypot(y)) * rx.min(ry)),
        )])
    })
}

fn over_pixel(dst: &mut Rgba<u8>, color: Color, alpha: f32) {
    let sa = clamp01(alpha);
    let keep = f32::from(dst[3]) / 255.0 * (1.0 - sa);
    let a = sa + keep;
    if a > 0.0 {
        for c in 0..3 {
            dst[c] = to_u8((f32::from(color[c]) * sa + f32::from(dst[c]) * keep) / a);
        }
        dst[3] = to_u8(a * 255.0);
    }
}

pub fn draw_rect_rgba(
    dst: &mut RgbaImage,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    color: Color,
    alpha: f32,
) {
    for y in y0.max(0)..y1.min(dst.height() as i32) {
        for x in x0.max(0)..x1.min(dst.width() as i32) {
            over_pixel(dst.get_pixel_mut(x as u32, y as u32), color, alpha);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_line_rgba(
    dst: &mut RgbaImage,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    thickness: f32,
    color: Color,
    alpha: f32,
) {
    let (dx, dy) = (x1 - x0, y1 - y0);
    let len2 = dx * dx + dy * dy;
    let r = thickness / 2.0;
    let pad = r + 1.0;
    for y in ((y0.min(y1) - pad).floor() as i32).max(0)
        ..((y0.max(y1) + pad).ceil() as i32).min(dst.height() as i32)
    {
        for x in ((x0.min(x1) - pad).floor() as i32).max(0)
            ..((x0.max(x1) + pad).ceil() as i32).min(dst.width() as i32)
        {
            let (px, py) = (x as f32 + 0.5 - x0, y as f32 + 0.5 - y0);
            let t = clamp01((px * dx + py * dy) / len2.max(0.0001));
            let a = clamp01(r + 0.5 - (px - dx * t).hypot(py - dy * t));
            if a > 0.0 {
                over_pixel(dst.get_pixel_mut(x as u32, y as u32), color, a * alpha);
            }
        }
    }
}
