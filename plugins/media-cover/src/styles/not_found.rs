//! 404: a huge "404" on black reveals a picture through its strokes; a bad-signal
//! flicker turns it into the whole picture, then back into the next 404.

use image::{Rgb, RgbImage};

use super::{Ctx, GHOST_WHITE, SILVER, Style, TypeSpec, text_layer};
use crate::raster::{self, Rng};
use crate::text::{self, Align, Face, Run};

const TEXT: &str = "404";
const BEATS: usize = 4;
const HOLD: f32 = 0.38;
const OUT: f32 = 0.2;
const FULL: f32 = 0.3;
const DIGIT_HEIGHT: f32 = 0.5;
const WASH_X: f32 = 0.92;
const WASH_Y: f32 = 1.5;

const SPEC: TypeSpec = TypeSpec {
    main_cjk: Face::CjkBold,
    main_latin: Face::LatinBold,
    sub: Face::LatinSemi,
    main_size: 150.0,
    sub_size: 58.0,
    main_tracking: 0.02,
    main_tracking_latin: -0.02,
    sub_tracking: 0.04,
    spacing: 22.0,
    line_height: 1.08,
    sub_upper: false,
};

pub struct NotFound {
    w: u32,
    h: u32,
    beats: usize,
    /// Ground with the titles; never moves.
    base: RgbImage,
    /// Digit coverage over the whole frame, 0..1.
    alpha: Vec<f32>,
    /// Digit box (x0, y0, x1, y1).
    digit_box: (u32, u32, u32, u32),
    fills: Vec<RgbImage>,
    full: Vec<RgbImage>,
    white: RgbImage,
}

impl NotFound {
    pub fn new(ctx: &Ctx) -> Self {
        let (w, h, s) = (ctx.w, ctx.h, ctx.s());
        let beats = BEATS.min(ctx.pictures.len()).max(1);

        // Titles, centred under the digits.
        let max_w = w as f32 * 0.84;
        let main = ctx.main_paragraph(&SPEC, max_w, 1.0, Align::Center);
        let sub = ctx
            .has_sub()
            .then(|| ctx.sub_paragraph(&SPEC, max_w, Align::Center));
        let gap_t = SPEC.spacing * s;
        let ink_h = main.ink_height + sub.as_ref().map_or(0.0, |p| gap_t + p.ink_height);

        let digits = digits(ctx);
        let (dx0, dy0, dx1, dy1) = raster::bbox(&digits).unwrap_or((0, 0, 1, 1));
        let (digit_w, digit_h) = (dx1 - dx0, dy1 - dy0);
        let gap = h as f32 * 0.05;
        let top = (h as f32 - digit_h as f32 - gap - ink_h) / 2.0;

        let mut base = raster::solid(w, h, ctx.base_color());
        let title_y = top + digit_h as f32 + gap;
        let place = |base: &mut RgbImage, para: &text::Paragraph, y: f32, color| {
            let layer = text_layer(para, color, None, 0);
            let pad = (para.mask.width() as f32 - para.width) / 2.0;
            let x = (w as f32 - max_w) / 2.0 - pad;
            raster::over(
                base,
                &layer,
                x.round() as i32,
                (y - para.ink_top).round() as i32,
                1.0,
            );
        };
        place(&mut base, &main, title_y, GHOST_WHITE);
        if let Some(sub) = &sub {
            place(&mut base, sub, title_y + main.ink_height + gap_t, SILVER);
        }

        let x0 = (w - digit_w) / 2;
        let y0 = top.max(0.0) as u32;
        let digit_box = (x0, y0, (x0 + digit_w).min(w), (y0 + digit_h).min(h));
        let mut alpha = vec![0f32; (w * h) as usize];
        for y in 0..digit_h {
            for x in 0..digit_w {
                let (tx, ty) = (x0 + x, y0 + y);
                if tx < w && ty < h {
                    alpha[(ty * w + tx) as usize] =
                        f32::from(digits.get_pixel(dx0 + x, dy0 + y)[0]) / 255.0;
                }
            }
        }

        let (bw, bh) = (digit_box.2 - digit_box.0, digit_box.3 - digit_box.1);
        let white = raster::solid(w, h, GHOST_WHITE);
        let mut fills = Vec::new();
        let mut full = Vec::new();
        for i in 0..beats {
            let art = luminous(&raster::cover(
                ctx.picture(i).clean(),
                bw.max(1),
                bh.max(1),
                (0.5, 0.4),
            ));
            let mut fill = white.clone();
            for y in 0..bh {
                for x in 0..bw {
                    let wash = wash(x, y, bw, bh);
                    let a = art.get_pixel(x, y);
                    let p = fill.get_pixel_mut(digit_box.0 + x, digit_box.1 + y);
                    for c in 0..3 {
                        p[c] = (f32::from(GHOST_WHITE[c])
                            + (f32::from(a[c]) - f32::from(GHOST_WHITE[c])) * wash)
                            .round() as u8;
                    }
                }
            }
            fills.push(fill);
            full.push(raster::contrast(
                &raster::cover(ctx.picture(i).clean(), w, h, (0.5, 0.4)),
                1.05,
            ));
        }
        Self {
            w,
            h,
            beats,
            base,
            alpha,
            digit_box,
            fills,
            full,
            white,
        }
    }

    /// `fill` shown through `alpha` (shifted per channel by `split`) over the base.
    fn paint(&self, fill: &RgbImage, alpha: &[f32], split: i32) -> RgbImage {
        let (w, h) = (self.w as i32, self.h as i32);
        let mut out = self.base.clone();
        for y in 0..h {
            for x in 0..w {
                let p = out.get_pixel_mut(x as u32, y as u32);
                let f = fill.get_pixel(x as u32, y as u32);
                for (c, off) in [(0usize, split), (1, 0), (2, -split)] {
                    let sx = (x - off).rem_euclid(w);
                    let a = alpha[(y * w + sx) as usize];
                    if a > 0.0 {
                        p[c] = (f32::from(p[c]) + (f32::from(f[c]) - f32::from(p[c])) * a).round()
                            as u8;
                    }
                }
            }
        }
        out
    }

    fn hold(&self, index: usize, phase: f32) -> RgbImage {
        let mut frame = self.paint(&self.fills[index], &self.alpha, 0);
        // A faint scan line crawls down while the digits hold.
        let y = ((phase * 3.0).fract() * self.h as f32) as u32;
        let thick = ((2.0 * self.h as f32 / 1080.0).round() as u32).max(2);
        for yy in y..(y + thick).min(self.h) {
            for x in 0..self.w {
                let p = frame.get_pixel_mut(x, yy);
                for c in &mut p.0 {
                    *c = (f32::from(*c) + (255.0 - f32::from(*c)) * (16.0 / 255.0)).round() as u8;
                }
            }
        }
        frame
    }

    fn snow(&self, rng: &mut Rng) -> RgbImage {
        let grain = (self.h / 90).max(2);
        let cols = self.w / grain + 1;
        let cells: Vec<u8> = (0..(self.h / grain + 1) * cols)
            .map(|_| (rng.next_f32() * 255.0) as u8)
            .collect();
        RgbImage::from_fn(self.w, self.h, |x, y| {
            let v = cells[((y / grain) * cols + x / grain) as usize];
            Rgb([v, v, v])
        })
    }

    /// Rows shifted sideways in a few bands of every buffer alike.
    fn bands(
        &self,
        rows: (u32, u32),
        strength: f32,
        rng: &mut Rng,
        shift_rows: &mut dyn FnMut(u32, u32, i32),
    ) {
        for _ in 0..(2.0 + 5.0 * strength) as i32 {
            let start = rng.range(rows.0 as i32, (rows.1 as i32).max(rows.0 as i32 + 1)) as u32;
            let height = rng.range((self.h / 90).max(1) as i32, (self.h / 11).max(2) as i32) as u32;
            let shift =
                (rng.range(-1000, 1001) as f32 / 1000.0 * self.w as f32 * 0.07 * strength) as i32;
            shift_rows(start, (start + height).min(self.h), shift);
        }
    }

    fn glitch(&self, fill: &RgbImage, strength: f32, rng: &mut Rng, dim: f32) -> RgbImage {
        let (w, h) = (self.w as i32, self.h as i32);
        let jump = ((rng.range(-1, 2) as f32) * h as f32 * 0.012 * strength).round() as i32;
        let mut alpha = vec![0f32; self.alpha.len()];
        let mut layer = fill.clone();
        for y in 0..h {
            let sy = (y - jump).rem_euclid(h);
            alpha[(y * w) as usize..((y + 1) * w) as usize]
                .copy_from_slice(&self.alpha[(sy * w) as usize..((sy + 1) * w) as usize]);
            if jump != 0 {
                for x in 0..w {
                    layer.put_pixel(x as u32, y as u32, *fill.get_pixel(x as u32, sy as u32));
                }
            }
        }
        let rows = (self.digit_box.1, self.digit_box.3);
        let source = layer.clone();
        self.bands(rows, strength, rng, &mut |y0, y1, shift| {
            for y in y0..y1 {
                let row = &mut alpha[(y as i32 * w) as usize..((y as i32 + 1) * w) as usize];
                row.rotate_right(shift.rem_euclid(w) as usize);
                for x in 0..w {
                    let sx = (x - shift).rem_euclid(w);
                    layer.put_pixel(x as u32, y, *source.get_pixel(sx as u32, y));
                }
            }
        });
        if rng.next_f32() < 0.5 * strength {
            let step = (self.h / 60).max(2) as usize;
            for y in (0..self.h as usize).step_by(step) {
                for a in &mut alpha[y * w as usize..(y + 1) * w as usize] {
                    *a *= 0.35;
                }
            }
        }
        if dim < 1.0 {
            alpha.iter_mut().for_each(|a| *a *= dim);
        }
        self.paint(
            &layer,
            &alpha,
            (self.w as f32 * 0.011 * strength).round() as i32,
        )
    }

    fn glitch_screen(&self, picture: &RgbImage, strength: f32, rng: &mut Rng) -> RgbImage {
        let (w, h) = (self.w as i32, self.h as i32);
        let jump = ((rng.range(-1, 2) as f32) * h as f32 * 0.02 * strength).round() as i32;
        let mut layer = RgbImage::from_fn(self.w, self.h, |x, y| {
            *picture.get_pixel(x, (y as i32 - jump).rem_euclid(h) as u32)
        });
        let source = layer.clone();
        self.bands((0, self.h), strength, rng, &mut |y0, y1, shift| {
            for y in y0..y1 {
                for x in 0..w {
                    layer.put_pixel(
                        x as u32,
                        y,
                        *source.get_pixel((x - shift).rem_euclid(w) as u32, y),
                    );
                }
            }
        });
        let split = (self.w as f32 * 0.012 * strength).round() as i32;
        let lines = rng.next_f32() < 0.6 * strength;
        let step = (self.h / 60).max(2);
        RgbImage::from_fn(self.w, self.h, |x, y| {
            let r = layer.get_pixel((x as i32 - split).rem_euclid(w) as u32, y)[0];
            let g = layer.get_pixel(x, y)[1];
            let b = layer.get_pixel((x as i32 + split).rem_euclid(w) as u32, y)[2];
            let k = if lines && y % step == 0 { 0.45 } else { 1.0 };
            Rgb([r, g, b].map(|v| (f32::from(v) * k) as u8))
        })
    }
}

/// "404" as a coverage mask whose ink is `DIGIT_HEIGHT` of the frame tall.
fn digits(ctx: &Ctx) -> image::GrayImage {
    let probe = Run {
        face: Face::LatinBlack,
        size: 200.0,
        tracking: -0.025,
    };
    let (mask, _) = text::line_mask(ctx.fonts, probe, TEXT);
    let ink = raster::bbox(&mask).map_or(1, |b| b.3 - b.1).max(1) as f32;
    let mut size = ctx.h as f32 * DIGIT_HEIGHT / ink * 200.0;
    let width = text::width(ctx.fonts, Run { size, ..probe }, TEXT);
    size *= (ctx.w as f32 * 0.86 / width.max(1.0)).min(1.0);
    text::line_mask(ctx.fonts, Run { size, ..probe }, TEXT).0
}

/// Where the picture shows (1) versus white (0): a soft ellipse around the middle.
fn wash(x: u32, y: u32, w: u32, h: u32) -> f32 {
    let cx = x as f32 / (w.max(2) - 1) as f32 * 2.0 - 1.0;
    let cy = y as f32 / (h.max(2) - 1) as f32 * 2.0 - 1.0;
    let d = ((cx / WASH_X).powi(2) + (cy / WASH_Y).powi(2)).sqrt();
    1.0 - raster::smooth((d - 0.56) / 0.44)
}

/// Brightens dark art so strokes stay legible on black (`luminous`).
fn luminous(img: &RgbImage) -> RgbImage {
    let img = raster::autocontrast(&raster::saturate(img, 1.3), 0.01);
    let n = (img.width() * img.height()).max(1) as f32;
    let mean = img
        .pixels()
        .map(|p| p.0.iter().map(|&c| f32::from(c)).sum::<f32>() / 3.0)
        .sum::<f32>()
        / n
        / 255.0;
    let target = 150.0 / 255.0;
    let gamma = if mean > 0.01 && mean < target {
        target.ln() / mean.ln()
    } else {
        1.0
    };
    let floor = 46.0 / 255.0;
    let mut out = img;
    for p in out.pixels_mut() {
        for c in &mut p.0 {
            let v = (f32::from(*c) / 255.0).powf(gamma);
            *c = ((floor + v * (1.0 - floor)) * 255.0)
                .round()
                .clamp(0.0, 255.0) as u8;
        }
    }
    out
}

impl Style for NotFound {
    fn frame(&self, phase: f32) -> RgbImage {
        let position = phase.rem_euclid(1.0) * self.beats as f32;
        let current = (position as usize) % self.beats;
        let following = (current + 1) % self.beats;
        let local = position.fract();
        if local < HOLD {
            return self.hold(current, phase);
        }
        let mut rng = Rng::new((current as u64) * 100_000 + (local * 90_000.0) as u64);
        let roll = rng.next_f32();
        if local < HOLD + OUT {
            let amount = (local - HOLD) / OUT;
            if amount < 0.35 {
                let fill = if roll < 0.45 {
                    self.fills[current].clone()
                } else if roll < 0.7 {
                    self.white.clone()
                } else {
                    self.snow(&mut rng)
                };
                return self.glitch(
                    &fill,
                    0.55 + amount,
                    &mut rng,
                    if roll > 0.9 { 0.4 } else { 1.0 },
                );
            }
            if amount < 0.7 {
                if roll < 0.55 {
                    return self.glitch_screen(&self.full[current], 0.9, &mut rng);
                }
                let fill = if roll < 0.8 {
                    self.snow(&mut rng)
                } else {
                    self.white.clone()
                };
                return self.glitch(&fill, 0.9, &mut rng, 1.0);
            }
            return self.glitch_screen(
                &self.full[current],
                0.05 + (1.0 - amount) / 0.3 * 0.65,
                &mut rng,
            );
        }
        if local < HOLD + OUT + FULL {
            return self.full[current].clone();
        }
        let amount = (local - HOLD - OUT - FULL) / (1.0 - HOLD - OUT - FULL);
        if amount < 0.4 {
            return self.glitch_screen(&self.full[current], 0.5 + amount, &mut rng);
        }
        if amount < 0.7 {
            let fill = if roll < 0.7 {
                self.fills[following].clone()
            } else {
                self.snow(&mut rng)
            };
            return self.glitch(&fill, 0.8, &mut rng, 1.0);
        }
        self.glitch(
            &self.fills[following],
            (1.0 - amount) / 0.3 * 0.45 + 0.02,
            &mut rng,
            1.0,
        )
    }
}
