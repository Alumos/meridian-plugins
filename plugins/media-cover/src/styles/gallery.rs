//! 序幕: a full-screen gallery of vertical strips; one unfolds, carrying the title.

use image::{GrayImage, Luma, RgbImage, RgbaImage};

use super::{Ctx, GHOST_WHITE, Style, TypeSpec, beats, ease_in_out, play_chip, tag, text_layer};
use crate::raster;
use crate::text::{Align, Face};

const STRIPS: usize = 6;
const START: usize = 2;

const SPEC: TypeSpec = TypeSpec {
    main_cjk: Face::CjkBold,
    main_latin: Face::LatinBold,
    sub: Face::LatinSemi,
    main_size: 192.0,
    sub_size: 60.0,
    main_tracking: 0.01,
    main_tracking_latin: -0.02,
    sub_tracking: 0.01,
    spacing: 34.0,
    line_height: 1.08,
    sub_upper: false,
};

pub struct Gallery {
    w: u32,
    h: u32,
    s: f32,
    active_w: u32,
    rest_w: f32,
    bright: Vec<RgbImage>,
    dim: Vec<RgbImage>,
    scrim: GrayImage,
    block: RgbaImage,
    margin: f32,
    block_y: f32,
    block_right: f32,
}

impl Gallery {
    pub fn new(ctx: &Ctx) -> Self {
        let (w, h, s) = (ctx.w, ctx.h, ctx.s());
        let active_w = (w as f32 * 0.34) as u32;
        let rest_w = (w - active_w) as f32 / (STRIPS - 1) as f32;
        // Narrow strips would cut through poster lettering: prefer clean backdrops,
        // framed slightly above centre where faces usually are.
        let bright: Vec<RgbImage> = (0..STRIPS)
            .map(|i| {
                raster::contrast(
                    &raster::cover(ctx.picture(i).clean(), active_w, h, (0.5, 0.4)),
                    1.04,
                )
            })
            .collect();
        let dim = bright.iter().map(|b| raster::brightness(b, 0.84)).collect();

        let strength = 0.72 + 0.35 * 0.8;
        let scrim = GrayImage::from_fn(w, h, |_, y| {
            let a = raster::smooth((y as f32 / h as f32 - 0.4) / 0.6) * 0.98 * strength;
            Luma([(a.clamp(0.0, 1.0) * 255.0) as u8])
        });

        let (block, margin, ink_h) = title_block(ctx, w as f32 * 0.62);
        let block_y = h as f32 * 0.925 - ink_h - margin;
        let block_right = raster::bbox(&alpha_of(&block)).map_or(block.width(), |b| b.2) as f32;
        Self {
            w,
            h,
            s,
            active_w,
            rest_w,
            bright,
            dim,
            scrim,
            block,
            margin,
            block_y,
            block_right,
        }
    }

    fn block_x(&self, strip: usize) -> f32 {
        let limit = self.w as f32 - self.block_right - self.w as f32 * 0.024;
        (strip as f32 * self.rest_w + self.w as f32 * 0.024 - self.margin).min(limit)
    }
}

fn alpha_of(layer: &RgbaImage) -> GrayImage {
    GrayImage::from_fn(layer.width(), layer.height(), |x, y| {
        Luma([layer.get_pixel(x, y)[3]])
    })
}

/// Main title over a row of play key + sub-title tag: (layer, margin, ink height).
fn title_block(ctx: &Ctx, max_width: f32) -> (RgbaImage, f32, f32) {
    let s = ctx.s();
    let margin = (60.0 * s).round();
    let main = ctx.main_paragraph(&SPEC, max_width, 1.0, Align::Left);
    let gap = SPEC.spacing * s;
    let label = tag(ctx, &SPEC, max_width, GHOST_WHITE);
    let chip_h = label
        .as_ref()
        .map_or((SPEC.sub_size * s * 1.72) as u32, RgbaImage::height);
    let chip = play_chip(chip_h);
    let row_h = chip_h as f32;
    let ink_h = main.ink_height + gap + row_h;
    let mut layer = RgbaImage::new(
        (max_width + margin * 2.0) as u32,
        (ink_h + margin * 2.0) as u32,
    );

    let pad = (main.mask.width() as f32 - main.width) / 2.0;
    let text = text_layer(
        &main,
        GHOST_WHITE,
        Some(ctx.text_shadow(110.0 / 255.0)),
        margin as u32,
    );
    raster::over_rgba(
        &mut layer,
        &text,
        (-pad).round() as i32,
        (-main.ink_top).round() as i32,
    );

    let row_y = margin + main.ink_height + gap;
    let mut cursor = margin;
    for item in std::iter::once(&chip).chain(label.as_ref()) {
        let y = row_y + (row_h - item.height() as f32) / 2.0;
        raster::over_rgba(&mut layer, item, cursor.round() as i32, y.round() as i32);
        cursor += item.width() as f32 + 18.0 * s;
    }
    (layer, margin, ink_h)
}

impl Style for Gallery {
    fn frame(&self, phase: f32) -> RgbImage {
        let (current, following, progress) = beats(phase, STRIPS, 0.56, ease_in_out);
        let active = (START + current) % STRIPS;
        let upcoming = (START + following) % STRIPS;
        let mut canvas = RgbImage::new(self.w, self.h);
        let mut cursor = 0.0f32;
        for i in 0..STRIPS {
            let amount = if i == active { 1.0 - progress } else { 0.0 }
                + if i == upcoming { progress } else { 0.0 };
            let width = self.rest_w + (self.active_w as f32 - self.rest_w) * amount;
            let (x0, x1) = (
                cursor.round() as u32,
                (cursor + width).round().min(self.w as f32) as u32,
            );
            cursor += width;
            let shown = (x1.saturating_sub(x0)).max(1);
            let left = ((self.active_w as f32 - shown as f32) / 2.0).max(0.0) as u32;
            let strip = if amount <= 0.0 {
                raster::crop(&self.dim[i], left, 0, shown, self.h)
            } else if amount >= 1.0 {
                raster::crop(&self.bright[i], left, 0, shown, self.h)
            } else {
                raster::blend(
                    &raster::crop(&self.dim[i], left, 0, shown, self.h),
                    &raster::crop(&self.bright[i], left, 0, shown, self.h),
                    amount,
                )
            };
            raster::paste(&mut canvas, &strip, i64::from(x0), 0);
        }
        sheen(&mut canvas, phase);
        raster::paint(&mut canvas, &self.scrim, 0, 0, [4, 4, 6], 1.0);

        // The title never slides across: it fades out, then rises in the new strip.
        let (amount, strip, rise) = if progress < 0.42 {
            (1.0 - progress / 0.42, active, 0.0)
        } else if progress > 0.58 {
            let a = (progress - 0.58) / 0.42;
            (a, upcoming, (1.0 - a) * 34.0 * self.s)
        } else {
            return canvas;
        };
        let x = self.block_x(strip);
        raster::over(
            &mut canvas,
            &self.block,
            x.round() as i32,
            (self.block_y + rise).round() as i32,
            amount,
        );
        canvas
    }
}

/// A slow band of light sweeping across, like glass in front of the picture.
fn sheen(canvas: &mut RgbImage, phase: f32) {
    let amount = 0.5 + 0.5 * ((phase + 0.2) * std::f32::consts::TAU).sin();
    if amount < 0.16 {
        return;
    }
    let (w, h) = (canvas.width() as f32, canvas.height() as f32);
    let center = -0.35 + amount * 1.7;
    let strength = 0.16 * ((amount - 0.1) * 2.2).min(1.0);
    for (x, y, p) in canvas.enumerate_pixels_mut() {
        let d = ((x as f32 / w + y as f32 / h * 0.35) - center) / 0.17;
        let a = (-d * d).exp() * strength;
        if a > 0.004 {
            for c in &mut p.0 {
                *c = (f32::from(*c) + (255.0 - f32::from(*c)) * a).round() as u8;
            }
        }
    }
}
