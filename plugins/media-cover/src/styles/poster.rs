//! Poster compositions adapted from wio-ki/MoviePilot-Plugins (GPL-3.0).

use image::{GrayImage, Rgb, RgbImage, RgbaImage, imageops};

use super::{Ctx, Style, TypeSpec, beats, bounded, choose_poster_hues, ease_in_out, gradient};
use crate::color::oklch;
use crate::raster::{self, Color};
use crate::text::{self, Align, Face, Paragraph};

const LENTICULAR: TypeSpec = TypeSpec {
    main_cjk: Face::CjkHeavy,
    main_latin: Face::LatinBlack,
    sub: Face::LatinSemi,
    main_size: 220.0,
    sub_size: 56.0,
    main_tracking: 0.02,
    main_tracking_latin: -0.025,
    sub_tracking: 0.16,
    spacing: 34.0,
    line_height: 1.12,
    sub_upper: true,
};
const MOON: TypeSpec = TypeSpec {
    main_cjk: Face::CjkBold,
    main_latin: Face::LatinBold,
    main_size: 228.0,
    spacing: 32.0,
    ..LENTICULAR
};
const HANGING: TypeSpec = TypeSpec {
    main_size: 236.0,
    sub_size: 54.0,
    ..MOON
};
const SLATS: u32 = 12;

fn px(value: f32) -> u32 {
    value.round().max(1.0) as u32
}

fn whole(src: &RgbImage, w: u32, h: u32, matte: Color) -> RgbImage {
    let scale = (w as f32 / src.width() as f32).min(h as f32 / src.height() as f32);
    let (sw, sh) = (
        px(src.width() as f32 * scale).min(w),
        px(src.height() as f32 * scale).min(h),
    );
    let mut out = raster::solid(w, h, matte);
    raster::paste(
        &mut out,
        &raster::resize_rgb(src, sw, sh),
        ((w - sw) / 2).into(),
        ((h - sh) / 2).into(),
    );
    out
}

fn ink_origin(p: &Paragraph, x: f32, y: f32) -> (i32, i32) {
    let left = raster::bbox(&p.mask).map_or(0, |b| b.0);
    (
        x.round() as i32 - left as i32,
        (y - p.ink_top).round() as i32,
    )
}

fn title_row(
    ctx: &Ctx,
    spec: &TypeSpec,
    width: f32,
    height: f32,
) -> (Paragraph, Option<Paragraph>, f32) {
    let main = bounded(
        |f| ctx.main_paragraph(spec, width.max(1.0), f, Align::Left),
        height,
    );
    let sub = ctx
        .has_sub()
        .then(|| ctx.sub_paragraph(spec, width.max(1.0), Align::Left));
    let total = main.ink_height
        + sub
            .as_ref()
            .map_or(0.0, |p| spec.spacing * ctx.s() + p.ink_height);
    (main, sub, total)
}

fn rule(canvas: &mut RgbImage, x: u32, y: u32, w: u32, h: u32, color: Color) {
    for row in y..(y + h).min(canvas.height()) {
        for col in x..(x + w).min(canvas.width()) {
            canvas.put_pixel(col, row, Rgb(color));
        }
    }
}

fn grain(rng: &mut raster::Rng, x: u32, y: u32) -> f32 {
    let fleck = (x / 3).wrapping_mul(2_654_435_761) ^ (y / 3).wrapping_mul(1_597_334_677);
    let fleck = (fleck ^ (fleck >> 16)).wrapping_mul(2_246_822_519);
    rng.next_f32() * 5.0 + (fleck >> 29) as f32 * 0.55 - 4.4
}

pub struct Lenticular {
    stills: Vec<RgbImage>,
    shadows: Vec<Color>,
}

impl Lenticular {
    pub fn new(ctx: &Ctx) -> Self {
        let (w, h, s) = (ctx.w, ctx.h, ctx.s());
        let (wf, hf) = (w as f32, h as f32);
        let (hues, vivids) = choose_poster_hues(ctx, ctx.pictures.len().clamp(1, 3));
        let left = wf * 0.106;
        let max_text = wf * 0.48;
        let (main, sub, total) = title_row(ctx, &LENTICULAR, max_text, hf * 0.49);
        let top = (hf - total) / 2.0;
        let mut stills = Vec::new();
        let mut shadows = Vec::new();
        for (i, (&hue, &vivid)) in hues.iter().zip(&vivids).enumerate() {
            let dark_hue = if (75.0..110.0).contains(&hue) {
                46.0
            } else if (110.0..140.0).contains(&hue) {
                153.0
            } else {
                hue - 22.0
            };
            let low = oklch(0.15, 0.08 * vivid, dark_hue);
            let mid = oklch(0.41, 0.19 * vivid, dark_hue + 12.0);
            let high = oklch(0.74, 0.16 * vivid, hue + 22.0);
            let bright = oklch(0.93, 0.06, hue);
            let tinted = oklch(0.82, 0.14, hue + 24.0);
            let mut tones = [[0; 3]; 256];
            for (level, tone) in tones.iter_mut().enumerate() {
                let v = level as f32 / 255.0;
                *tone = if v < 0.55 {
                    raster::mix(low, mid, v / 0.55)
                } else {
                    raster::mix(mid, high, (v - 0.55) / 0.45)
                };
            }
            let picture = ctx.picture(i);
            let poster = picture.poster();
            let poster_h =
                px((hf * 0.704).min(wf * 0.27 * poster.height() as f32 / poster.width() as f32));
            let poster_w = px(poster_h as f32 * poster.width() as f32 / poster.height() as f32)
                .min(px(wf * 0.27));
            let post_x = w - px(wf * 0.088) - poster_w;
            let post_y = (h - poster_h) / 2;
            let clean = raster::cover(picture.clean(), w, h, (0.5, 0.44));
            let gray = imageops::grayscale(&raster::autocontrast(&clean, 0.01));
            let sharp = raster::blur_gray(&gray, (4.0 * s).max(0.5));
            let soft = raster::blur_gray(&gray, (20.0 * s).max(1.0));
            let glow = oklch(0.66, 0.15, hue);
            let mut canvas = RgbImage::from_fn(w, h, |x, y| {
                let u = x as f32 / wf;
                let v = y as f32 / hf;
                let blur = raster::smooth((0.54 - u) / 0.35);
                let g = f32::from(sharp.get_pixel(x, y)[0]);
                let shade = tones[(g + (f32::from(soft.get_pixel(x, y)[0]) - g) * blur) as usize];
                let local = (u * SLATS as f32).fract();
                let curve = 1.0 + 0.11 * (1.0 - local).powi(2) - 0.24 * local.powi(3);
                let seam = (2.0 * s).max(1.0) * SLATS as f32 / wf;
                let (edge, lip) = if local > 1.0 - seam {
                    (0.50, 0.0)
                } else if local < seam {
                    (1.08, 9.0)
                } else {
                    (1.0, 0.0)
                };
                let light =
                    curve * edge * (0.54 + 0.32 * raster::smooth(u / 0.75)) * (1.05 - 0.13 * v);
                let shade = shade.map(|c| (f32::from(c) * light + lip) as u8);
                let dx =
                    (x as f32 - post_x as f32 - poster_w as f32 * 0.5) / (poster_w as f32 * 1.25);
                let dy = (v - 0.5) / 0.47;
                Rgb(raster::mix(shade, glow, 0.27 * (-dx * dx - dy * dy).exp()))
            });
            let pad = px(52.0 * s);
            let poster = raster::card_with_shadow(
                &whole(poster, poster_w, poster_h, low),
                0.0,
                0.28,
                17.0 * s,
                0.61,
                pad,
            );
            raster::over(
                &mut canvas,
                &poster,
                post_x as i32 - pad as i32,
                post_y as i32 - pad as i32,
                1.0,
            );
            let (x, y) = ink_origin(&main, left, top);
            let title = gradient(&main.mask, bright, tinted);
            let shadow = raster::shadow(&main.mask, (13.0 * s).max(0.5), pad);
            raster::paint(
                &mut canvas,
                &shadow,
                x - pad as i32,
                y - pad as i32 + px(4.0 * s) as i32,
                [0, 0, 0],
                0.66,
            );
            raster::over(&mut canvas, &title, x, y, 1.0);
            if let Some(sub) = &sub {
                let (x, y) = ink_origin(sub, left, top + main.ink_height + LENTICULAR.spacing * s);
                raster::paint(&mut canvas, &sub.mask, x, y, oklch(0.87, 0.10, hue), 1.0);
            }
            if total > 0.0 {
                let bar = px(10.0 * s);
                let len = px(total);
                for y in 0..len {
                    rule(
                        &mut canvas,
                        px(wf * 0.078),
                        px(top) + y,
                        bar,
                        1,
                        raster::mix(bright, tinted, y as f32 / len as f32),
                    );
                }
            }
            stills.push(canvas);
            shadows.push(low);
        }
        Self { stills, shadows }
    }
}

fn slat_progress(progress: f32, slat: u32) -> f32 {
    if progress >= 1.0 {
        1.0
    } else {
        raster::clamp01((progress * 1.10 - slat as f32 * 0.65 / (SLATS - 1) as f32) / 0.45)
    }
}

impl Style for Lenticular {
    fn frame(&self, phase: f32) -> RgbImage {
        let (current, next, p) = beats(
            phase,
            self.stills.len(),
            1.0 - 1.1 * self.stills.len() as f32 / 12.0,
            |v| v,
        );
        let old = &self.stills[current];
        if p == 0.0 || current == next {
            return old.clone();
        }
        let (w, h) = old.dimensions();
        let mut out = raster::solid(
            w,
            h,
            raster::mix(self.shadows[current], self.shadows[next], p),
        );
        for i in 0..SLATS {
            let left = (w * i + SLATS / 2) / SLATS;
            let right = (w * (i + 1) + SLATS / 2) / SLATS;
            let t = slat_progress(p, i);
            let angle = std::f32::consts::PI * ease_in_out(t);
            let width = ((right - left) as f32 * angle.cos().abs()).round() as u32;
            if width == 0 {
                continue;
            }
            let src = if t < 0.5 { old } else { &self.stills[next] };
            let strip = raster::crop(src, left, 0, right - left, h);
            let strip = if width == right - left {
                strip
            } else {
                let light = 1.0 + 0.21 * (2.0 * angle).sin() - 0.34 * angle.sin().powi(2);
                raster::brightness(&raster::resize_rgb(&strip, width, h), light)
            };
            raster::paste(
                &mut out,
                &strip,
                (left + (right - left - width) / 2).into(),
                0,
            );
        }
        out
    }
}

pub struct MoonGate {
    walls: Vec<RgbImage>,
    sheets: Vec<RgbImage>,
    arch: GrayImage,
    lip: RgbaImage,
    opening: (i32, i32),
    position: (i32, i32),
    travel: i32,
}

impl MoonGate {
    pub fn new(ctx: &Ctx) -> Self {
        let (w, h, s) = (ctx.w, ctx.h, ctx.s());
        let (wf, hf) = (w as f32, h as f32);
        let (ox, oy, aw, ah) = (px(wf * 0.038), px(hf * 0.025), px(wf * 0.40), px(hf * 0.94));
        let arch = raster::arch_mask(aw, ah, 0.44);
        let edge = px(12.0 * s).min((aw.min(ah) - 1) / 2);
        let inner = raster::arch_mask(aw - 2 * edge, ah - 2 * edge, 0.44);
        let lip = RgbaImage::from_fn(aw, ah, |x, y| {
            let inside = x >= edge && y >= edge && x < aw - edge && y < ah - edge;
            let a = arch.get_pixel(x, y)[0].saturating_sub(if inside {
                inner.get_pixel(x - edge, y - edge)[0]
            } else {
                0
            });
            let t = x as f32 / aw as f32;
            let light = 0.13 + 0.23 * (1.0 - t) * (1.0 - y as f32 / ah as f32);
            let c = (70.0 * (1.0 - t).powi(4)) as u8;
            image::Rgba([c, c, c, (f32::from(a) * (1.0 - light)) as u8])
        });
        let (hues, vivids) = choose_poster_hues(ctx, ctx.pictures.len().clamp(1, 3));
        let pad = px(13.0 * s);
        let ph = px(hf * 0.748);
        let pw = px(ph as f32 * 2.0 / 3.0).min(aw - 2 * edge);
        let (sw, sh) = (pw + 2 * pad, ph + 2 * pad);
        let position = (
            ox as i32 + (aw as i32 - sw as i32) / 2,
            px(hf * 0.151) as i32,
        );
        let text_x = wf * 0.52;
        let text_right = wf * 0.948;
        let (main, sub, total) = title_row(ctx, &MOON, text_right - text_x, hf * 0.49);
        let top = (hf - total) / 2.0;
        let mut walls = Vec::new();
        let mut sheets = Vec::new();
        for (i, (&hue, &vivid)) in hues.iter().zip(&vivids).enumerate() {
            let wall_hue = if (75.0..110.0).contains(&hue) {
                46.0
            } else {
                hue
            };
            let low = oklch(0.185, 0.036, wall_hue);
            let high = oklch(0.345, 0.088 * vivid, wall_hue);
            let deep = oklch(0.086, 0.023, wall_hue);
            let mut rng = raster::Rng::new(11);
            let mut wall = RgbImage::from_fn(w, h, |x, y| {
                let u = x as f32 / wf;
                let v = y as f32 / hf;
                let spot = (-((u - 0.30) / 0.58).powi(2) - ((v - 0.17) / 0.72).powi(2)).exp();
                let tooth = grain(&mut rng, x, y);
                let mut c = raster::mix(low, high, spot).map(|c| (f32::from(c) + tooth) as u8);
                if x >= ox && y >= oy && x - ox < aw && y - oy < ah {
                    c = raster::mix(
                        c,
                        deep,
                        f32::from(arch.get_pixel(x - ox, y - oy)[0]) / 255.0,
                    );
                }
                Rgb(c)
            });
            let (x, y) = ink_origin(&main, text_x, top);
            let inset = px(2.7 * s) as i32;
            raster::paint(
                &mut wall,
                &main.mask,
                x,
                y + inset,
                oklch(0.56, 0.025, hue),
                0.82,
            );
            raster::paint(&mut wall, &main.mask, x, y - inset, deep, 0.9);
            raster::over(
                &mut wall,
                &gradient(&main.mask, oklch(0.96, 0.025, hue), oklch(0.81, 0.065, hue)),
                x,
                y,
                1.0,
            );
            if let Some(sub) = &sub {
                let (x, y) = ink_origin(sub, text_x, top + main.ink_height + MOON.spacing * s);
                raster::paint(&mut wall, &sub.mask, x, y, oklch(0.79, 0.087, hue), 1.0);
            }
            let bar_y = px(top - 44.0 * s);
            rule(
                &mut wall,
                px(text_x),
                bar_y,
                px(wf * 0.009),
                px(3.5 * s),
                oklch(0.73, 0.16, hue),
            );
            rule(
                &mut wall,
                px(text_x + wf * 0.022),
                bar_y + px(s),
                px(text_right - text_x - wf * 0.022),
                1,
                oklch(0.46, 0.033, hue),
            );
            rule(
                &mut wall,
                px(text_x),
                px(top + total + 40.0 * s),
                px(wf * 0.087),
                1,
                oklch(0.49, 0.040, hue),
            );
            walls.push(wall);
            let matte = oklch(0.48, 0.030, wall_hue);
            let img = whole(ctx.picture(i).poster(), pw, ph, matte);
            let mut sheet = raster::solid(sw, sh, matte);
            let bevel = px(1.2 * s);
            rule(&mut sheet, 0, 0, sw, bevel, oklch(0.62, 0.028, hue));
            rule(&mut sheet, 0, sh - bevel, sw, bevel, deep);
            raster::paste(&mut sheet, &img, pad.into(), pad.into());
            sheets.push(sheet);
        }
        Self {
            walls,
            sheets,
            arch,
            lip,
            opening: (ox as i32, oy as i32),
            position,
            travel: sh as i32 + px(34.0 * s) as i32,
        }
    }

    fn sheet(&self, canvas: &mut RgbImage, i: usize, offset: i32) {
        let (x, y) = self.position;
        let (ox, oy) = self.opening;
        let sheet = &self.sheets[i];
        let y = y + offset;
        for oy_src in 0.max(oy - y)..(sheet.height() as i32).min(oy + self.arch.height() as i32 - y)
        {
            for ox_src in
                0.max(ox - x)..(sheet.width() as i32).min(ox + self.arch.width() as i32 - x)
            {
                let (tx, ty) = (x + ox_src, y + oy_src);
                let a = self.arch.get_pixel((tx - ox) as u32, (ty - oy) as u32)[0];
                let dst = canvas.get_pixel_mut(tx as u32, ty as u32);
                let src = sheet.get_pixel(ox_src as u32, oy_src as u32).0;
                dst.0 = raster::mix(dst.0, src, f32::from(a) / 255.0);
            }
        }
    }
}

impl Style for MoonGate {
    fn frame(&self, phase: f32) -> RgbImage {
        let hold = 1.0 - 1.75 * self.walls.len() as f32 / 12.0;
        let (current, next, p) = beats(phase, self.walls.len(), hold, ease_in_out);
        let mut canvas = if p == 0.0 || current == next {
            self.walls[current].clone()
        } else {
            raster::blend(&self.walls[current], &self.walls[next], p)
        };
        if current == next || p == 0.0 {
            self.sheet(&mut canvas, current, 0);
        } else {
            let travel = (self.travel as f32 * p).round() as i32;
            self.sheet(&mut canvas, current, -travel);
            self.sheet(&mut canvas, next, self.travel - travel);
        }
        raster::over(&mut canvas, &self.lip, self.opening.0, self.opening.1, 1.0);
        canvas
    }
}

pub struct Hanging {
    wall: RgbImage,
    plaque: RgbaImage,
    plaque_origin: (i32, i32),
    prints: Vec<(RgbaImage, i32)>,
    fade: Vec<f32>,
    start: f32,
    pitch: f32,
}

impl Hanging {
    pub fn new(ctx: &Ctx) -> Self {
        let (w, h, s) = (ctx.w, ctx.h, ctx.s());
        let (wf, hf) = (w as f32, h as f32);
        let count = if ctx.pictures.len() == 1 {
            3
        } else {
            ctx.pictures.len().min(3)
        };
        let (hues, _) = choose_poster_hues(ctx, ctx.pictures.len().min(count));
        let hue = hues[0];
        let paper = oklch(0.96, 0.014, hue);
        let shade = oklch(0.78, 0.025, hue);
        let mut rng = raster::Rng::new(5);
        let mut wall = RgbImage::from_fn(w, h, |x, y| {
            let (u, v) = (x as f32 / wf, y as f32 / hf);
            let light = (-((u - 0.48) / 0.60).powi(2) - ((v + 0.04) / 0.65).powi(2)).exp();
            let bg = raster::mix(paper, [255; 3], 0.47 * light);
            let bg = raster::mix(bg, shade, 0.45 * raster::smooth((v - 0.59) / 0.41));
            let tooth = grain(&mut rng, x, y) * 0.80;
            Rgb(bg.map(|c| (f32::from(c) + tooth) as u8))
        });
        let rail = px(hf * 0.15);
        let rail_w = px(2.5 * s);
        rule(&mut wall, 0, rail, w, rail_w, oklch(0.34, 0.027, hue));
        rule(&mut wall, 0, rail + rail_w, w, 1, [255; 3]);
        let (bx, by, bw, bh) = (
            px(wf * 0.045),
            px(hf * 0.075),
            px(wf * 0.241),
            px(hf * 0.85),
        );
        let pad = px(36.0 * s);
        let board = raster::solid(bw, bh, oklch(0.985, 0.006, hue));
        let mut plaque = raster::card_with_shadow(&board, 0.0, 0.42, 12.0 * s, 0.32, pad);
        let text = vertical_label(ctx, (bw as f32 * 0.64, bh as f32 * 0.73), hue);
        let tx = pad as i32 + (bw as i32 - text.width() as i32) / 2;
        let ty = pad as i32 + (bh as i32 - text.height() as i32) / 2 - px(16.0 * s) as i32;
        raster::over_rgba(&mut plaque, &text, tx, ty);
        let tick_y = ty + text.height() as i32 + px(45.0 * s) as i32;
        raster::draw_rect_rgba(
            &mut plaque,
            tx,
            tick_y,
            tx + px(wf * 0.057) as i32,
            tick_y + px(3.0 * s) as i32,
            oklch(0.58, 0.17, hue),
            1.0,
        );
        let prints = (0..count)
            .map(|i| {
                let hue = hues[i % hues.len()];
                let ph = px(hf * 0.545 * [1.0, 0.88, 0.94][i]);
                let pw = px(ph as f32 * 2.0 / 3.0);
                let mat = px(7.0 * s);
                let mut print = raster::solid(pw + 2 * mat, ph + 2 * mat, oklch(0.91, 0.017, hue));
                let art = whole(ctx.picture(i).poster(), pw, ph, oklch(0.94, 0.013, hue));
                raster::paste(&mut print, &art, mat.into(), mat.into());
                let top = px(hf * [0.041, 0.079, 0.056][i]);
                let card = raster::card_with_shadow(&print, 0.0, 0.48, 12.0 * s, 0.30, pad);
                let layer_top = top.saturating_sub(pad);
                let mut layer = RgbaImage::new(card.width(), layer_top + card.height());
                raster::over_rgba(&mut layer, &card, 0, top as i32 - pad as i32);
                let cord = oklch(0.26, 0.025, hue);
                for side in [0.20, 0.80] {
                    let x = pad as f32 + print.width() as f32 * side;
                    raster::draw_line_rgba(
                        &mut layer,
                        x,
                        0.0,
                        x,
                        top as f32,
                        (1.6 * s).max(1.0),
                        cord,
                        0.9,
                    );
                    let clip = px(3.0 * s) as i32;
                    let (x, y) = (x.round() as i32, top as i32);
                    raster::draw_rect_rgba(
                        &mut layer,
                        x - clip,
                        y - 2 * clip,
                        x + clip,
                        y + clip,
                        cord,
                        1.0,
                    );
                }
                (layer, pad as i32)
            })
            .collect();
        let fade = (0..w)
            .map(|x| {
                let u = x as f32 / wf;
                raster::smooth((u - 0.282) / 0.045) * raster::smooth((1.0 - u) / 0.075)
            })
            .collect();
        Self {
            wall,
            plaque,
            plaque_origin: (bx as i32 - pad as i32, by as i32 - pad as i32),
            prints,
            fade,
            start: wf * 0.300,
            pitch: wf * 0.238,
        }
    }
}

fn vertical_label(ctx: &Ctx, (max_w, max_h): (f32, f32), hue: f32) -> RgbaImage {
    let mut main = ctx.main_run(&HANGING, 1.0);
    let title = ctx.title.main.trim();
    let stacked = text::is_cjk(title);
    let mut sub = ctx.sub_run(&HANGING);
    sub.size = sub.size.min(max_w * 0.20);
    let sub_title = ctx.sub_text(&HANGING);
    let sub_width = text::width(ctx.fonts, sub, &sub_title);
    if sub_width > max_h {
        sub.size *= max_h / sub_width;
    }
    let caption = imageops::rotate90(&text::line_mask(ctx.fonts, sub, &sub_title).0);
    let available = (max_w
        - if ctx.has_sub() {
            caption.width() as f32 * 1.10
        } else {
            0.0
        })
    .max(1.0);
    let tone = oklch(0.18, 0.029, hue);
    let mut layer = RgbaImage::new(px(max_w), px(max_h));
    let content_w = if stacked {
        let glyphs: Vec<_> = title.chars().filter(|c| !c.is_whitespace()).collect();
        let columns = if glyphs.len() as f32 * main.size > max_h * 1.28 {
            2
        } else {
            1
        };
        let rows = glyphs.len().div_ceil(columns).max(1);
        main.size = main
            .size
            .min(max_h / (rows as f32 * 1.05))
            .min(available / (columns as f32 * 1.15));
        let step = main.size * 1.05;
        let gap = main.size * 1.15;
        for (column, glyphs) in glyphs.chunks(rows).enumerate() {
            for (row, glyph) in glyphs.iter().enumerate() {
                let mask = text::line_mask(ctx.fonts, main, &glyph.to_string()).0;
                if let Some((x0, y0, x1, y1)) = raster::bbox(&mask) {
                    let x = ((columns - column - 1) as f32 * gap + (gap - (x1 - x0) as f32) / 2.0)
                        .round() as i32
                        - x0 as i32;
                    let y = (row as f32 * step + (step - (y1 - y0) as f32) / 2.0).round() as i32
                        - y0 as i32;
                    raster::over_rgba(&mut layer, &raster::colored(&mask, tone, 1.0), x, y);
                }
            }
        }
        columns as f32 * gap
    } else {
        main.size = main.size.min(available * 0.77);
        let span = text::width(ctx.fonts, main, title);
        if span > max_h {
            main.size *= max_h / span;
        }
        let mask = imageops::rotate90(&text::line_mask(ctx.fonts, main, title).0);
        if let Some((x0, y0, x1, _)) = raster::bbox(&mask) {
            raster::over_rgba(
                &mut layer,
                &raster::colored(&mask, tone, 1.0),
                -(x0 as i32),
                -(y0 as i32),
            );
            (x1 - x0) as f32
        } else {
            0.0
        }
    };
    if ctx.has_sub()
        && let Some((x0, y0, _, _)) = raster::bbox(&caption)
    {
        raster::over_rgba(
            &mut layer,
            &raster::colored(&caption, oklch(0.48, 0.056, hue), 1.0),
            (content_w + sub.size * 0.50).round() as i32 - x0 as i32,
            -(y0 as i32),
        );
    }
    raster::bbox(&super::alpha_of(&layer)).map_or(layer.clone(), |(x0, y0, x1, y1)| {
        imageops::crop_imm(&layer, x0, y0, x1 - x0, y1 - y0).to_image()
    })
}

impl Style for Hanging {
    fn frame(&self, phase: f32) -> RgbImage {
        let count = self.prints.len() as i32;
        let track = phase.rem_euclid(1.0) * count as f32;
        let base = track.floor() as i32;
        let mut out = self.wall.clone();
        let width = out.width() as i32;
        let rail = px(out.height() as f32 * 0.15) as i32;
        for step in -1..=((width as f32 - self.start) / self.pitch).ceil() as i32 + 1 {
            let (layer, pad) = &self.prints[(base + step).rem_euclid(count) as usize];
            let left =
                (self.start + (step as f32 - track.fract()) * self.pitch).round() as i32 - pad;
            for x in left.max(0)..(left + layer.width() as i32).min(width) {
                let a = self.fade[x as usize];
                if a > 0.0 {
                    for y in 0..layer.height().min(out.height() - rail as u32) {
                        let [r, g, b, alpha] = layer.get_pixel((x - left) as u32, y).0;
                        if alpha > 0 {
                            let p = out.get_pixel_mut(x as u32, y + rail as u32);
                            p.0 = raster::mix(p.0, [r, g, b], a * f32::from(alpha) / 255.0);
                        }
                    }
                }
            }
        }
        raster::over(
            &mut out,
            &self.plaque,
            self.plaque_origin.0,
            self.plaque_origin.1,
            1.0,
        );
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slats_finish_in_order_and_reach_both_stills() {
        for i in 0..SLATS {
            assert_eq!(slat_progress(0.0, i), 0.0);
            assert_eq!(slat_progress(1.0, i), 1.0);
        }
        assert_eq!(slat_progress(0.5, 0), 1.0);
        assert_eq!(slat_progress(0.5, SLATS - 1), 0.0);
    }
}
