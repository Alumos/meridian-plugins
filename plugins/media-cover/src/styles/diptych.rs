//! 对开: the whole poster on the left, a block coloured from it on the right with
//! the titles. The next poster cuts in from the top while its block rises from below.

use image::{GrayImage, Luma, RgbImage, RgbaImage};

use super::{Ctx, Style, TypeSpec, ease_in_out, ease_out, gradient, text_layer};
use crate::color::{self, hue_distance, oklch};
use crate::raster::{self, Color};
use crate::text::{Align, Face, Paragraph};

const GAP: f32 = 50.0;
const PARALLAX: f32 = 0.28;
/// Hues (yellow, yellow-green) that turn muddy when dark: light blocks, dark text.
const LIGHT: (f32, f32) = (65.0, 135.0);

const SPEC: TypeSpec = TypeSpec {
    main_cjk: Face::CjkHeavy,
    main_latin: Face::LatinBlack,
    sub: Face::LatinSemi,
    main_size: 256.0,
    sub_size: 56.0,
    main_tracking: 0.02,
    main_tracking_latin: -0.025,
    sub_tracking: 0.16,
    spacing: 40.0,
    line_height: 1.08,
    sub_upper: true,
};

struct Line {
    layer: RgbaImage,
    x: f32,
    y: f32,
}

pub struct Diptych {
    w: u32,
    h: u32,
    s: f32,
    count: usize,
    left_w: u32,
    panel_w: u32,
    text_x: f32,
    dots_y: f32,
    hues: Vec<f32>,
    vivids: Vec<f32>,
    light: Vec<bool>,
    posters: Vec<RgbImage>,
    panels: Vec<RgbImage>,
    lines: Vec<Vec<Line>>,
    slabs: Vec<RgbImage>,
    stills: Vec<RgbImage>,
}

fn is_light(hue: f32) -> bool {
    (LIGHT.0..LIGHT.1).contains(&hue.rem_euclid(360.0))
}

/// Fits a paragraph to `width`, shrinking until it is at most `height` tall.
fn bounded(f: impl Fn(f32) -> Paragraph, height: f32) -> Paragraph {
    let mut factor = 1.0;
    let mut p = f(factor);
    while p.ink_height > height && factor > 0.05 {
        factor *= 0.9;
        p = f(factor);
    }
    p
}

impl Diptych {
    pub fn new(ctx: &Ctx) -> Self {
        let (w, h, s) = (ctx.w, ctx.h, ctx.s());
        let count = ctx.pictures.len().clamp(1, 3);
        let left_w = ((h as f32 * 2.0 / 3.0).round() as u32).min(w - 1);
        let panel_w = w - left_w;
        let (hues, vivids) = choose_hues(ctx, count);
        let light: Vec<bool> = hues.iter().map(|&h| is_light(h)).collect();

        let text_x = left_w as f32 + 132.0 * s;
        let text_w = (w as f32 - text_x - 120.0 * s).max(1.0);
        let main = bounded(
            |f| ctx.main_paragraph(&SPEC, text_w, f, Align::Left),
            540.0 * s,
        );
        let sub = ctx
            .has_sub()
            .then(|| ctx.sub_paragraph(&SPEC, text_w, Align::Left));
        let (bar_h, bar_w) = ((10.0 * s).round().max(2.0), (92.0 * s).round().max(4.0));
        let bar_gap = 52.0 * s;
        let gap = if sub.is_some() { SPEC.spacing * s } else { 0.0 };
        let total =
            bar_h + bar_gap + main.ink_height + gap + sub.as_ref().map_or(0.0, |p| p.ink_height);
        let top = (h as f32 - total) / 2.0 - 18.0 * s;
        let dots_y = h as f32 - 118.0 * s;
        let title_y = top + bar_h + bar_gap;
        let sub_y = title_y + main.ink_height + gap;

        // Calm the picture behind the text.
        let mut calm = GrayImage::new(panel_w, h);
        let pad = 70.0 * s;
        let mut boxes = vec![
            (text_x, top, text_x + bar_w, top + bar_h),
            (
                text_x,
                title_y,
                text_x + main.width,
                title_y + main.ink_height,
            ),
        ];
        if let Some(sub) = &sub {
            boxes.push((text_x, sub_y, text_x + sub.width, sub_y + sub.ink_height));
        }
        for (x0, y0, x1, y1) in boxes {
            let (x0, x1) = (
                (x0 - pad - left_w as f32).max(0.0) as u32,
                ((x1 + pad - left_w as f32).max(0.0) as u32).min(panel_w),
            );
            let (y0, y1) = ((y0 - pad).max(0.0) as u32, ((y1 + pad) as u32).min(h));
            for y in y0..y1 {
                for x in x0..x1 {
                    calm.put_pixel(x, y, Luma([255]));
                }
            }
        }
        let calm = raster::blur_gray(&calm, 45.0 * s);

        let mut this = Self {
            w,
            h,
            s,
            count,
            left_w,
            panel_w,
            text_x,
            dots_y,
            hues,
            vivids,
            light,
            posters: Vec::new(),
            panels: Vec::new(),
            lines: Vec::new(),
            slabs: Vec::new(),
            stills: Vec::new(),
        };
        for i in 0..count {
            let mut poster = raster::cover(ctx.picture(i).poster(), left_w, h, (0.5, 0.5));
            let edge = (2.0 * s).round().max(1.0) as u32;
            for y in 0..h {
                for x in left_w.saturating_sub(edge)..left_w {
                    let p = poster.get_pixel_mut(x, y);
                    for c in &mut p.0 {
                        *c = (f32::from(*c) * 0.82 + 255.0 * 0.18) as u8;
                    }
                }
            }
            this.posters.push(poster);
            this.panels.push(this.panel(ctx, i, &calm));

            let lt = this.light[i];
            let bar_mask = GrayImage::from_pixel(bar_w as u32, bar_h as u32, Luma([255]));
            let bar = if lt {
                gradient(
                    &bar_mask,
                    this.tone(i, 0.42, 0.14, 0.0),
                    this.tone(i, 0.55, 0.18, 28.0),
                )
            } else {
                gradient(
                    &bar_mask,
                    this.tone(i, 0.93, 0.08, 0.0),
                    this.tone(i, 0.80, 0.16, 28.0),
                )
            };
            let mut lines = vec![Line {
                layer: bar,
                x: text_x,
                y: top,
            }];
            let place = |p: &Paragraph, color: Color, y: f32| {
                let pad = (p.mask.width() as f32 - p.width) / 2.0;
                Line {
                    layer: text_layer(p, color, None, 0),
                    x: text_x - pad,
                    y: y - p.ink_top,
                }
            };
            let main_fill = if lt {
                this.tone(i, 0.25, 0.05, 0.0)
            } else {
                this.tone(i, 0.975, 0.022, 0.0)
            };
            lines.push(place(&main, main_fill, title_y));
            if let Some(sub) = &sub {
                let fill = if lt {
                    this.tone(i, 0.40, 0.09, 20.0)
                } else {
                    this.tone(i, 0.86, 0.10, 20.0)
                };
                lines.push(place(sub, fill, sub_y));
            }
            this.lines.push(lines);
        }
        this.slabs = (0..count).map(|i| this.slab(i, 0.0)).collect();
        this.stills = (0..count)
            .map(|i| {
                let mut canvas = RgbImage::new(w, h);
                raster::paste(&mut canvas, &this.posters[i], 0, 0);
                raster::paste(&mut canvas, &this.slabs[i], i64::from(left_w), 0);
                canvas
            })
            .collect();
        this
    }

    fn tone(&self, index: usize, lightness: f32, chroma: f32, shift: f32) -> Color {
        oklch(
            lightness,
            chroma * self.vivids[index % self.count],
            (self.hues[index % self.count] + shift).rem_euclid(360.0),
        )
    }

    /// The colour block: the backdrop blurred to light and shade, re-tinted in one hue.
    fn panel(&self, ctx: &Ctx, index: usize, calm: &GrayImage) -> RgbImage {
        let (w, h, s) = (self.panel_w, self.h, self.s);
        let pic = ctx.picture(index);
        let clean = pic.backdrop.is_some();
        let grey = raster::autocontrast(&raster::cover(pic.clean(), w, h, (0.5, 0.4)), 0.01);
        let grey = raster::blur_rgb(&grey, (if clean { 3.5 } else { 18.0 }) * s / 2.0);
        let lum_of = |x: u32, y: u32| {
            let p = grey.get_pixel(x, y);
            (0.299 * f32::from(p[0]) + 0.587 * f32::from(p[1]) + 0.114 * f32::from(p[2])) / 255.0
        };
        let n = (w * h).max(1) as f32;
        let mean = (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .map(|(x, y)| lum_of(x, y))
            .sum::<f32>()
            / n;
        let (hue, light) = (self.hues[index], self.light[index]);
        let mut vivid = self.vivids[index];
        let red = (25.0..65.0).contains(&hue.rem_euclid(360.0));
        if red && !light {
            vivid = vivid.max(0.9);
        }
        let seam = if light { 0.24 } else { 0.5 };
        RgbImage::from_fn(w, h, |x, y| {
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            let glow =
                0.10 * (-(((fx - 0.18).powi(2)) / 0.10 + ((fy - 0.30).powi(2)) / 0.14)).exp();
            let base = (0.76 - 0.46 * fy - 0.22 * fx + glow).clamp(0.0, 1.0);
            let quiet = 1.0 - 0.8 * f32::from(calm.get_pixel(x, y)[0]) / 255.0;
            let amount = if light { 0.26 } else { 0.50 }
                * quiet
                * (0.55 + 0.45 * raster::smooth((fx - 0.15) / 0.6));
            let lum = (base + amount * (lum_of(x, y) - mean)).clamp(0.0, 1.0);
            let (l, c) = if light {
                (0.83 + 0.11 * lum, (0.115 + 0.07 * lum) * vivid)
            } else if red {
                (0.34 + 0.27 * lum, (0.085 + 0.09 * lum) * vivid)
            } else {
                (0.22 + 0.31 * lum, (0.07 + 0.10 * lum) * vivid)
            };
            let rgb = oklch(l, c, hue + (lum - 0.5) * 24.0);
            let px = x as f32;
            let shade = 1.0
                - seam
                    * (0.55 * (-px / (9.0 * s).max(1.0)).exp()
                        + 0.45 * (-px / (64.0 * s).max(1.0)).exp());
            image::Rgb(rgb.map(|v| (f32::from(v) * shade) as u8))
        })
    }

    /// The right half with its text and page dots; `lag` delays the text upwards.
    fn slab(&self, index: usize, lag: f32) -> RgbImage {
        let s = self.s;
        let mut slab = self.panels[index].clone();
        let lines = &self.lines[index];
        for (n, line) in lines.iter().enumerate() {
            let delay = lag * (120.0 + 80.0 * (lines.len() - 1 - n) as f32) * s;
            raster::over(
                &mut slab,
                &line.layer,
                (line.x - self.left_w as f32).round() as i32,
                (line.y + delay).round() as i32,
                1.0,
            );
        }
        if self.count > 1 {
            let (short, long, gap, height) =
                (34.0 * s, 104.0 * s, 14.0 * s, (5.0 * s).round().max(2.0));
            let mut pen = self.text_x - self.left_w as f32;
            for n in 0..self.count {
                let lit = if n == index { 1.0 - lag } else { 0.0 };
                let width = short + (long - short) * lit;
                let color = if self.light[index] {
                    self.tone(index, 0.68 - 0.40 * lit, 0.04 + 0.05 * lit, 0.0)
                } else {
                    self.tone(index, 0.6 + 0.36 * lit, 0.05 + 0.07 * lit, 0.0)
                };
                let pill = raster::rounded_mask(
                    width.round().max(1.0) as u32,
                    height as u32,
                    height / 2.0,
                );
                raster::paint(
                    &mut slab,
                    &pill,
                    pen.round() as i32,
                    self.dots_y.round() as i32,
                    color,
                    1.0,
                );
                pen += width + gap;
            }
        }
        slab
    }
}

/// Block hues from each poster's own dominant colours, neighbours at least `GAP` apart.
fn choose_hues(ctx: &Ctx, count: usize) -> (Vec<f32>, Vec<f32>) {
    let peaks: Vec<Vec<(f32, f32, f32)>> = (0..count)
        .map(|i| color::hue_peaks(ctx.picture(i).poster(), 3))
        .collect();
    let vivids = peaks
        .iter()
        .map(|p| {
            p.first()
                .map_or(0.8, |top| ((top.1 - 0.12) / 0.5).clamp(0.72, 1.0))
        })
        .collect();
    let mut hues: Vec<f32> = Vec::new();
    for (i, options) in peaks.iter().enumerate() {
        let mut avoid: Vec<f32> = hues.last().copied().into_iter().collect();
        if i == count - 1 && count >= 3 {
            avoid.push(hues[0]);
        }
        if let Some(fit) = options
            .iter()
            .map(|o| o.0)
            .find(|&h| avoid.iter().all(|&a| hue_distance(h, a) >= GAP))
        {
            hues.push(fit);
            continue;
        }
        let want = options.first().map_or_else(
            || hues.last().map_or(250.0, |h| (h + 150.0) % 360.0),
            |o| o.0,
        );
        let light_before = hues.last().is_some_and(|&h| is_light(h));
        let pick = (0..72)
            .map(|k| (want + k as f32 * 5.0) % 360.0)
            .filter(|&h| avoid.iter().all(|&a| hue_distance(h, a) >= GAP))
            .min_by(|&a, &b| {
                let cost = |h: f32| {
                    hue_distance(h, want)
                        + if light_before && is_light(h) {
                            30.0
                        } else {
                            0.0
                        }
                };
                cost(a).total_cmp(&cost(b))
            })
            .unwrap_or(want);
        hues.push(pick);
    }
    (hues, vivids)
}

impl Style for Diptych {
    fn frame(&self, phase: f32) -> RgbImage {
        let hold = (1.0 - 1.45 * self.count as f32 / 12.0).clamp(0.1, 0.9);
        let position = phase.rem_euclid(1.0) * self.count as f32;
        let current = (position as usize) % self.count;
        let local = position.fract();
        let progress = if local > hold {
            (local - hold) / (1.0 - hold)
        } else {
            0.0
        };
        if progress == 0.0 {
            return self.stills[current].clone();
        }
        let following = (current + 1) % self.count;
        let (h, lw, pw, s) = (self.h, self.left_w, self.panel_w, self.s);
        let mut canvas = RgbImage::new(self.w, h);
        let shadow_h = (80.0 * s).round().max(1.0) as u32;

        // Left: the new poster cuts in from the top; the old one sinks and darkens.
        let a = ease_in_out((progress / 0.8).min(1.0));
        let old = raster::brightness(&self.posters[current], 1.0 - 0.6 * a);
        let sink = (h as f32 * PARALLAX * a).round() as u32;
        raster::paste(
            &mut canvas,
            &raster::crop(&old, 0, 0, lw, h - sink),
            0,
            i64::from(sink),
        );
        let edge = (h as f32 * a).round() as u32;
        if edge > 0 {
            shade_band(&mut canvas, 0, lw, edge, shadow_h, false);
            let layer = raster::crop(&self.posters[following], 0, h - edge, lw, edge);
            raster::paste(&mut canvas, &layer, 0, 0);
        }

        // Right: the new block rises from below, pushing the old one up; text lags.
        let b = ease_in_out(((progress - 0.12) / 0.8).clamp(0.0, 1.0));
        let old = raster::brightness(&self.slabs[current], 1.0 - 0.55 * b);
        let lift = (h as f32 * PARALLAX * b).round() as u32;
        raster::paste(
            &mut canvas,
            &raster::crop(&old, 0, lift, pw, h - lift),
            i64::from(lw),
            0,
        );
        let top = (h as f32 * (1.0 - b)).round() as u32;
        if top < h {
            shade_band(&mut canvas, lw, pw, top, shadow_h, true);
            let lag = 1.0 - ease_out(((progress - 0.3) / 0.7).clamp(0.0, 1.0));
            let slab = if lag <= 0.0 {
                self.slabs[following].clone()
            } else {
                self.slab(following, lag)
            };
            raster::paste(
                &mut canvas,
                &raster::crop(&slab, 0, 0, pw, h - top),
                i64::from(lw),
                i64::from(top),
            );
        }
        canvas
    }
}

/// A soft shadow cast by a moving edge: below `edge` (or above it when `above`).
fn shade_band(canvas: &mut RgbImage, x0: u32, width: u32, edge: u32, height: u32, above: bool) {
    for k in 0..height {
        let (y, a) = if above {
            (
                edge as i64 - height as i64 + k as i64,
                0.6 * k as f32 / height as f32,
            )
        } else {
            (
                edge as i64 + k as i64,
                0.6 * (1.0 - k as f32 / height as f32),
            )
        };
        if y < 0 || y >= canvas.height() as i64 {
            continue;
        }
        for x in x0..(x0 + width).min(canvas.width()) {
            let p = canvas.get_pixel_mut(x, y as u32);
            for c in &mut p.0 {
                *c = (f32::from(*c) * (1.0 - a)) as u8;
            }
        }
    }
}
