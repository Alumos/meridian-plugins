//! Colour science for the poster styles: OKLab/OKLCH and the dominant hues of an image.

use image::RgbImage;
use image::imageops::{self, FilterType};

use crate::raster::Color;

fn to_linear(v: f32) -> f32 {
    let v = v / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn to_srgb(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let v = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (v * 255.0).round() as u8
}

pub fn oklab(rgb: Color) -> (f32, f32, f32) {
    let [r, g, b] = rgb.map(|c| to_linear(f32::from(c)));
    let l = (0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    (
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    )
}

/// OKLCH to sRGB; out-of-gamut colours lose chroma, keeping lightness and hue.
pub fn oklch(lightness: f32, mut chroma: f32, hue: f32) -> Color {
    let angle = hue.to_radians();
    let mut rgb = [0.0f32; 3];
    for _ in 0..30 {
        let (a, b) = (chroma * angle.cos(), chroma * angle.sin());
        let l = (lightness + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
        let m = (lightness - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
        let s = (lightness - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
        rgb = [
            4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
            -1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s,
            -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
        ];
        if rgb.iter().all(|v| (-0.001..=1.001).contains(v)) {
            break;
        }
        chroma *= 0.9;
    }
    rgb.map(to_srgb)
}

/// HSV (all 0..1) of an RGB colour.
pub fn hsv(rgb: Color) -> (f32, f32, f32) {
    let [r, g, b] = rgb.map(|c| f32::from(c) / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if max == g {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    (h, if max == 0.0 { 0.0 } else { d / max }, max)
}

pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> Color {
    let h = h.rem_euclid(1.0) * 6.0;
    let i = h.floor();
    let f = h - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    let (r, g, b) = match i as i32 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    [r, g, b].map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// OKLCH hue of an HSV hue rendered vivid.
fn oklch_hue(hsv_hue: f32, saturation: f32) -> f32 {
    let (_, a, b) = oklab(hsv_to_rgb(hsv_hue, saturation.max(0.55), 0.9));
    b.atan2(a).to_degrees().rem_euclid(360.0)
}

/// Dominant colour clusters: (OKLCH hue, HSV saturation, weight), strongest first,
/// at least 40° apart. Vivid, not-too-dark pixels count most; skin tones count less.
/// Empty for near-greyscale images.
pub fn hue_peaks(image: &RgbImage, limit: usize) -> Vec<(f32, f32, f32)> {
    let small = imageops::thumbnail(image, 72, 72.min(image.height().max(1)));
    let small = if small.width() > 72 {
        imageops::resize(&small, 72, 72, FilterType::Triangle)
    } else {
        small
    };
    let pixels: Vec<(f32, f32, f32)> = small.pixels().map(|p| hsv(p.0)).collect();
    let weights: Vec<f32> = pixels
        .iter()
        .map(|&(h, s, v)| {
            let w = s.powf(1.4) * ((v - 0.12) / 0.45).clamp(0.0, 1.0);
            let skin = h < 0.11 && s > 0.12 && s < 0.62 && v > 0.3;
            if skin { w * 0.3 } else { w }
        })
        .collect();
    if weights.iter().sum::<f32>() < 0.035 * weights.len() as f32 {
        return Vec::new();
    }
    const BINS: usize = 36;
    let index: Vec<usize> = pixels
        .iter()
        .map(|p| ((p.0 * BINS as f32) as usize) % BINS)
        .collect();
    let mut hist = [0f32; BINS];
    for (i, w) in index.iter().zip(&weights) {
        hist[*i] += w;
    }
    let at = |i: isize| hist[i.rem_euclid(BINS as isize) as usize];
    let mut spread: Vec<f32> = (0..BINS as isize)
        .map(|i| at(i) + 0.6 * (at(i - 1) + at(i + 1)) + 0.25 * (at(i - 2) + at(i + 2)))
        .collect();
    let mut peaks: Vec<(f32, f32, f32)> = Vec::new();
    for _ in 0..limit {
        let (peak, &top) = spread
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .expect("bins");
        if top <= 0.0 || peaks.first().is_some_and(|p| top < 0.22 * p.2) {
            break;
        }
        let near = |i: usize| ((i as isize - peak as isize + 18).rem_euclid(36) - 18).abs() <= 1;
        let (mut sx, mut cx, mut ws, mut wsum) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        for ((i, w), p) in index.iter().zip(&weights).zip(&pixels) {
            if near(*i) {
                let angle = p.0 * std::f32::consts::TAU;
                sx += w * angle.sin();
                cx += w * angle.cos();
                ws += w * p.1;
                wsum += w;
            }
        }
        if wsum <= 0.0 {
            break;
        }
        let mean = (sx.atan2(cx) / std::f32::consts::TAU).rem_euclid(1.0);
        let saturation = ws / wsum.max(1e-6);
        peaks.push((oklch_hue(mean, saturation), saturation, top));
        for off in -4..=4isize {
            spread[(peak as isize + off).rem_euclid(BINS as isize) as usize] = 0.0;
        }
    }
    peaks
}

pub fn hue_distance(a: f32, b: f32) -> f32 {
    ((a - b + 180.0).rem_euclid(360.0) - 180.0).abs()
}

/// Mean colour, used to tint near-black grounds per library.
pub fn mean_color(image: &RgbImage) -> Color {
    let small = imageops::thumbnail(image, 32, 32);
    let n = (small.width() * small.height()).max(1) as f32;
    let mut sum = [0f32; 3];
    for p in small.pixels() {
        for i in 0..3 {
            sum[i] += f32::from(p[i]);
        }
    }
    sum.map(|v| (v / n).round() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oklch_round_trips_hue() {
        let red = oklch(0.6, 0.2, 25.0);
        let (_, a, b) = oklab(red);
        assert!(hue_distance(b.atan2(a).to_degrees(), 25.0) < 3.0);
    }

    #[test]
    fn finds_the_dominant_hue() {
        let img = RgbImage::from_pixel(80, 120, image::Rgb([30, 90, 220]));
        let peaks = hue_peaks(&img, 3);
        assert_eq!(peaks.len(), 1);
        let blue = oklab([30, 90, 220]);
        assert!(hue_distance(peaks[0].0, blue.2.atan2(blue.1).to_degrees()) < 15.0);
        assert!(
            hue_peaks(
                &RgbImage::from_pixel(10, 10, image::Rgb([128, 128, 128])),
                3
            )
            .is_empty()
        );
    }
}
