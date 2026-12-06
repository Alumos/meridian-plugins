//! Cinematic cover compositions adapted from wio-ki/MoviePilot-Plugins (GPL-3.0).

use std::f32::consts::TAU;

use image::imageops::{self, FilterType};
use image::{GrayImage, Luma, Rgb, RgbImage, RgbaImage};

use super::{
    Ctx, GHOST_WHITE, INK, MINT, SILVER, Style, TypeSpec, beats, bounded, ease, ease_back,
    ease_in_out, ease_out, play_chip, tag, text_layer,
};
use crate::raster::{self, Color, clamp01, smooth};
use crate::text::{self, Align, Face, Run};

const BOLD: TypeSpec = TypeSpec {
    main_cjk: Face::CjkBold,
    main_latin: Face::LatinBold,
    sub: Face::LatinSemi,
    main_size: 186.0,
    sub_size: 60.0,
    main_tracking: 0.01,
    main_tracking_latin: -0.02,
    sub_tracking: 0.01,
    spacing: 30.0,
    line_height: 1.08,
    sub_upper: false,
};
const HEAVY: TypeSpec = TypeSpec {
    main_cjk: Face::CjkHeavy,
    main_latin: Face::LatinBlack,
    main_size: 214.0,
    main_tracking: 0.02,
    main_tracking_latin: -0.025,
    ..BOLD
};
// shortcut: use the bundled heavy sans faces until there are bundled serif faces.
const TITAN_TYPE: TypeSpec = TypeSpec {
    main_size: 240.0,
    main_tracking: 0.03,
    main_tracking_latin: -0.005,
    spacing: 40.0,
    ..HEAVY
};
const TRAILER_TYPE: TypeSpec = TypeSpec {
    main_size: 250.0,
    spacing: 38.0,
    ..BOLD
};
const FAN_TYPE: TypeSpec = TypeSpec {
    main_size: 196.0,
    sub_size: 58.0,
    spacing: 18.0,
    ..TITAN_TYPE
};

fn pixels(v: f32) -> u32 {
    v.round().max(1.0) as u32
}

fn fit(ctx: &Ctx, i: usize, (w, h): (u32, u32)) -> RgbImage {
    raster::cover(ctx.picture(i).clean(), w, h, (0.5, 0.5))
}

fn grounds(ctx: &Ctx, slots: usize, light: f32) -> Vec<RgbImage> {
    let small = (ctx.w.div_ceil(4), ctx.h.div_ceil(4));
    (0..slots)
        .map(|i| {
            let img = raster::blur_rgb(&fit(ctx, i, small), (11.25 * ctx.s()).max(1.0));
            raster::resize_rgb(&raster::brightness(&img, light), ctx.w, ctx.h)
        })
        .collect()
}

fn ground_at(images: &[RgbImage], current: usize, next: usize, amount: f32) -> RgbImage {
    if amount <= 0.0 {
        images[current].clone()
    } else if amount >= 1.0 {
        images[next].clone()
    } else {
        raster::blend(&images[current], &images[next], amount)
    }
}

fn shade(w: u32, h: u32, color: Color, alpha: impl Fn(f32, f32) -> f32) -> RgbaImage {
    let mask = GrayImage::from_fn(w, h, |x, y| {
        Luma([(clamp01(alpha(x as f32 / w as f32, y as f32 / h as f32)) * 255.0).round() as u8])
    });
    raster::colored(&mask, color, 1.0)
}

fn breath(phase: f32, amount: f32) -> f32 {
    1.0 + (0.5 - 0.5 * (phase * TAU * 2.0).cos()) * amount
}

fn over(canvas: &mut RgbImage, layer: &RgbaImage, x: f32, y: f32, opacity: f32) {
    raster::over(canvas, layer, x.round() as i32, y.round() as i32, opacity);
}

fn stamp(canvas: &mut RgbaImage, layer: &RgbaImage, x: f32, y: f32) {
    raster::over_rgba(canvas, layer, x.round() as i32, y.round() as i32);
}

fn centered(canvas: &mut RgbImage, layer: &RgbaImage, x: f32, y: f32, opacity: f32) {
    over(
        canvas,
        layer,
        x - layer.width() as f32 / 2.0,
        y - layer.height() as f32 / 2.0,
        opacity,
    );
}

fn bordered(image: &RgbImage, radius: f32, opacity: f32) -> RgbaImage {
    let (w, h) = image.dimensions();
    let mut card = raster::rounded_card(image, radius);
    let edge = raster::rounded_border(w, h, radius, (h as f32 * 0.005).max(1.0));
    raster::over_rgba(
        &mut card,
        &raster::colored(&edge, GHOST_WHITE, opacity),
        0,
        0,
    );
    card
}

fn play_badge(diameter: u32, light: bool) -> RgbaImage {
    use image::Rgba;

    let r = diameter as f32 * 0.5;
    let vs = [(r * 0.76, r * 0.58), (r * 1.40, r), (r * 0.76, r * 1.42)];
    RgbaImage::from_fn(diameter, diameter, |x, y| {
        let p = (x as f32 + 0.5, y as f32 + 0.5);
        let dist = (p.0 - r).hypot(p.1 - r);
        let coverage = clamp01(r + 0.5 - dist);
        let ring = dist >= r - (r * 0.09).max(1.0);
        let triangle = (0..3).all(|i| {
            let (a, b) = (vs[i], vs[(i + 1) % 3]);
            (b.0 - a.0) * (p.1 - a.1) >= (b.1 - a.1) * (p.0 - a.0)
        });
        let (rgb, opacity) = if ring || triangle {
            (GHOST_WHITE, 235.0)
        } else if light {
            (GHOST_WHITE, 48.0)
        } else {
            ([5, 5, 7], 96.0)
        };
        Rgba([rgb[0], rgb[1], rgb[2], (coverage * opacity) as u8])
    })
}

#[derive(Clone, Copy)]
enum Subtitle {
    None,
    Tag,
    Plain(Color),
}

struct Block {
    image: RgbaImage,
    pad: f32,
    height: f32,
}

impl Block {
    fn stamp(&self, canvas: &mut RgbaImage, x: f32, y: f32) {
        stamp(canvas, &self.image, x - self.pad, y - self.pad);
    }
}

fn title_block(
    ctx: &Ctx,
    spec: &TypeSpec,
    size: (f32, f32),
    align: Align,
    subtitle: Subtitle,
    play: bool,
) -> Block {
    let (width, max_height) = size;
    let s = ctx.s();
    let pad = (60.0 * s).ceil().max(1.0);
    let shadow = Some(ctx.text_shadow(140.0 / 255.0));
    let plain = match subtitle {
        Subtitle::Plain(color) if ctx.has_sub() => {
            Some((ctx.sub_paragraph(spec, width, align), color))
        }
        _ => None,
    };
    let chip_gap = 18.0 * s;
    let chip_h = pixels(spec.sub_size * s * 1.72);
    let label = if matches!(subtitle, Subtitle::Tag) {
        let reserve = if play {
            chip_h as f32 * 1.5 + chip_gap
        } else {
            0.0
        };
        tag(
            ctx,
            spec,
            (width - reserve - spec.sub_size * s * 1.25).max(1.0),
            GHOST_WHITE,
        )
    } else {
        None
    };
    let chip = play.then(|| play_chip(label.as_ref().map_or(chip_h, RgbaImage::height)));
    let row: Vec<_> = chip.iter().chain(label.iter()).collect();
    let row_h = row.iter().map(|item| item.height()).max().unwrap_or(0) as f32;
    let plain_h = plain.as_ref().map_or(0.0, |(sub, _)| sub.ink_height);
    let tail = row_h.max(plain_h);
    let main = bounded(
        |factor| ctx.main_paragraph(spec, width, factor, align),
        (max_height - tail - spec.spacing * s).max(s * spec.main_size * 0.35),
    );
    let gap = if tail > 0.0 && main.ink_height > 0.0 {
        spec.spacing * s
    } else {
        0.0
    };
    let height = main.ink_height + gap + tail;
    let mut image = RgbaImage::new(pixels(width + pad * 2.0), pixels(height + pad * 2.0));
    let main_left_pad = (main.mask.width() as f32 - main.width) * 0.5;
    stamp(
        &mut image,
        &text_layer(&main, GHOST_WHITE, shadow, pad as u32),
        -main_left_pad,
        -main.ink_top,
    );
    let row_y = pad + main.ink_height + gap;
    if let Some((sub, color)) = plain {
        let sub_left_pad = (sub.mask.width() as f32 - sub.width) * 0.5;
        stamp(
            &mut image,
            &text_layer(&sub, color, shadow, pad as u32),
            -sub_left_pad,
            row_y - pad - sub.ink_top,
        );
    } else {
        let mut x = pad;
        if align == Align::Center && !row.is_empty() {
            let total = row.iter().map(|item| item.width() as f32).sum::<f32>()
                + chip_gap * (row.len() - 1) as f32;
            x += (width - total) * 0.5;
        }
        for item in row {
            stamp(
                &mut image,
                item,
                x,
                row_y + (row_h - item.height() as f32) * 0.5,
            );
            x += item.width() as f32 + chip_gap;
        }
    }
    Block { image, pad, height }
}

fn cast_shadow(mask: &GrayImage, s: f32) -> (RgbaImage, f32) {
    let pad = pixels(32.0 * s);
    let blur = raster::shadow(mask, (16.0 * s).max(0.8), pad);
    (raster::colored(&blur, [0, 0, 0], 0.66), pad as f32)
}

pub struct Titan {
    frames: Vec<RgbImage>,
    previews: Vec<RgbImage>,
    radius: f32,
    preview_at: (f32, f32),
    glass: RgbaImage,
    overlay: RgbaImage,
}

impl Titan {
    pub fn new(ctx: &Ctx) -> Self {
        let slots = ctx.pictures.len().clamp(1, 4);
        let (w, h) = (ctx.w as f32, ctx.h as f32);
        let frames = (0..slots)
            .map(|i| {
                let art = raster::cover(ctx.picture(i).clean(), ctx.w, ctx.h, (0.57, 0.47));
                raster::contrast(&art, 1.05)
            })
            .collect();
        let (cw, ch) = (pixels(w * 0.20), pixels(h * 0.235));
        let previews = (0..slots)
            .map(|i| raster::brightness(&fit(ctx, i, (cw, ch)), 0.90))
            .collect();
        let radius = 32.0 * ctx.s();
        let preview_at = (w * 0.964 - cw as f32, h * 0.925 - ch as f32);
        let mut overlay = shade(ctx.w, ctx.h, [6, 6, 8], |x, y| {
            let side = smooth((0.62 - x) / 0.62) * 0.72;
            let bottom = smooth((y - 0.38) / 0.62) * 0.92;
            1.0 - (1.0 - side) * (1.0 - bottom)
        });
        let mask = raster::rounded_mask(cw, ch, radius);
        let (shadow, pad) = cast_shadow(&mask, ctx.s());
        stamp(
            &mut overlay,
            &shadow,
            preview_at.0 - pad,
            preview_at.1 - pad + h * 0.009,
        );
        let title = title_block(
            ctx,
            &TITAN_TYPE,
            (w * 0.68, h * 0.57),
            Align::Left,
            Subtitle::Tag,
            true,
        );
        title.stamp(&mut overlay, w * 0.046, h * 0.915 - title.height);
        let edge = raster::rounded_border(cw, ch, radius, (2.0 * ctx.s()).max(1.0));
        let mut glass = raster::colored(&edge, GHOST_WHITE, 0.4);
        let badge = play_badge(pixels(ch as f32 * 0.3), true);
        let inset = ch as f32 * 0.07;
        stamp(
            &mut glass,
            &badge,
            cw as f32 - badge.width() as f32 - inset,
            ch as f32 - badge.height() as f32 - inset,
        );
        Self {
            frames,
            previews,
            radius,
            preview_at,
            glass,
            overlay,
        }
    }
}

impl Style for Titan {
    fn frame(&self, phase: f32) -> RgbImage {
        let count = self.frames.len();
        let (current, next, progress) = beats(phase, count, 0.54, ease_in_out);
        let zoom = breath(phase, 0.035);
        let pan = (phase * TAU).sin() * 0.20;
        let mut canvas = raster::slid(&self.frames[current], zoom + progress * 0.09, pan, 0.0);
        if progress > 0.0 && count > 1 {
            let incoming =
                raster::slid(&self.frames[next], zoom + (1.0 - progress) * 0.09, pan, 0.0);
            canvas = raster::blend(&canvas, &incoming, progress);
        }
        raster::over(&mut canvas, &self.overlay, 0, 0, 1.0);

        let preview = &self.previews[next];
        let mut card = if progress > 0.0 && count > 1 {
            let (w, h) = preview.dimensions();
            let mut sliding = RgbImage::new(w, h);
            let shift = i64::from((h as f32 * progress).round() as u32);
            raster::paste(&mut sliding, preview, 0, -shift);
            raster::paste(
                &mut sliding,
                &self.previews[(next + 1) % count],
                0,
                i64::from(h) - shift,
            );
            raster::rounded_card(&sliding, self.radius)
        } else {
            raster::rounded_card(preview, self.radius)
        };
        raster::over_rgba(&mut card, &self.glass, 0, 0);
        over(
            &mut canvas,
            &card,
            self.preview_at.0,
            self.preview_at.1,
            1.0,
        );
        canvas
    }
}

struct Slant {
    // At the top, the left edge is `left`; the entire span leans left by `skew`.
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    skew: f32,
}

impl Slant {
    fn art_size(&self) -> (u32, u32) {
        (pixels(self.width + self.skew), pixels(self.height))
    }

    fn draw(&self, canvas: &mut RgbImage, art: &RgbImage, incoming: Option<(&RgbImage, [f32; 5])>) {
        let origin = self.left - self.skew;
        let slope = self.skew / self.height;
        for y in self.top.ceil() as u32..(self.top + self.height).ceil() as u32 {
            let v = y as f32 + 0.5 - self.top;
            let edge = self.left - v * slope;
            for x in (edge - 0.5).floor().max(0.0) as u32
                ..((edge + self.width + 0.5).ceil() as u32).min(canvas.width())
            {
                let u = x as f32 + 0.5 - edge;
                let coverage = clamp01(0.5 + u.min(self.width - u));
                if coverage <= 0.0 {
                    continue;
                }
                let mut sample = art;
                let (mut sx, mut sy) = (x as f32 + 0.5 - origin, v);
                if let Some((next, offsets)) = incoming {
                    let band = ((5.0 * u / self.width) as usize).min(4);
                    let offset = offsets[band];
                    if (0.0..self.height).contains(&(v - offset)) {
                        sample = next;
                        sx += offset * slope;
                        sy -= offset;
                    }
                }
                let rgb = imageops::interpolate_bilinear(
                    sample,
                    (sx - 0.5).clamp(0.0, (sample.width() - 1) as f32),
                    (sy - 0.5).clamp(0.0, (sample.height() - 1) as f32),
                )
                .unwrap_or(Rgb([0, 0, 0]));
                let pixel = canvas.get_pixel_mut(x, y);
                *pixel = Rgb(raster::mix(pixel.0, rgb.0, coverage));
            }
        }
    }
}

pub struct Trailer {
    grounds: Vec<RgbImage>,
    main: Slant,
    bar: Slant,
    scenes: Vec<RgbImage>,
    glimpses: Vec<RgbImage>,
    shade: RgbaImage,
    overlay: RgbaImage,
    numbers: Vec<RgbaImage>,
}

impl Trailer {
    pub fn new(ctx: &Ctx) -> Self {
        let slots = ctx.pictures.len().clamp(1, 4);
        let (w, h, s) = (ctx.w as f32, ctx.h as f32, ctx.s());
        let main = Slant {
            left: w * 0.492,
            top: h * 0.075,
            width: w * 0.38,
            height: h * 0.85,
            skew: w * 0.098,
        };
        let bar = Slant {
            left: w * 0.894,
            width: w * 0.038,
            ..main
        };
        let scenes = (0..slots)
            .map(|i| raster::contrast(&fit(ctx, i, main.art_size()), 1.05))
            .collect();
        let glimpses = (0..slots).map(|i| fit(ctx, i, bar.art_size())).collect();
        let shade = shade(ctx.w, ctx.h, ctx.base_color(), |x, _| {
            0.10 + 0.90 * smooth((0.62 - x) / 0.50)
        });
        let mut overlay = RgbaImage::new(ctx.w, ctx.h);
        let mut ribbon_bottom = h * 0.085;
        if ctx.has_sub() {
            let sub = ctx.sub_paragraph(&TRAILER_TYPE, w * 0.275, Align::Left);
            let padding = TRAILER_TYPE.sub_size * s * 0.42;
            let ribbon_h = sub.ink_height + padding * 2.0;
            let end = w * 0.068 + sub.width;
            let ribbon = shade_mask(pixels(end + ribbon_h * 0.62), pixels(ribbon_h), |x, y| {
                clamp01(0.5 + end + (ribbon_h - y) * 0.62 - x)
            });
            stamp(
                &mut overlay,
                &raster::colored(&ribbon, MINT, 1.0),
                0.0,
                ribbon_bottom,
            );
            let pad = (sub.mask.width() as f32 - sub.width) / 2.0;
            stamp(
                &mut overlay,
                &raster::colored(&sub.mask, INK, 1.0),
                w * 0.05 - pad,
                ribbon_bottom + padding - sub.ink_top,
            );
            ribbon_bottom += ribbon_h;
        }
        let title = title_block(
            ctx,
            &TRAILER_TYPE,
            (w * 0.345, h * 0.55),
            Align::Left,
            Subtitle::None,
            false,
        );
        title.stamp(
            &mut overlay,
            w * 0.05,
            (ribbon_bottom + h * 0.84 - title.height) / 2.0,
        );
        let badge = play_badge(pixels(h * 0.135), false);
        stamp(
            &mut overlay,
            &badge,
            w * 0.774 - h * 0.035 - badge.width() as f32,
            h * 0.89 - badge.height() as f32,
        );
        let run = Run {
            face: Face::LatinSemi,
            size: 68.0 * s,
            tracking: 0.015,
        };
        let numbers = (0..slots)
            .map(|i| {
                let text = format!("{:02} / {slots:02}", i + 1);
                let para = text::paragraph(ctx.fonts, run, &[text], 1.0, Align::Left, 0.0);
                let mut layer = RgbaImage::new(para.mask.width(), pixels(para.ink_height));
                stamp(
                    &mut layer,
                    &raster::colored(&para.mask, SILVER, 1.0),
                    0.0,
                    -para.ink_top,
                );
                layer
            })
            .collect();
        Self {
            grounds: grounds(ctx, slots, 0.36),
            main,
            bar,
            scenes,
            glimpses,
            shade,
            overlay,
            numbers,
        }
    }
}

fn shade_mask(w: u32, h: u32, alpha: impl Fn(f32, f32) -> f32) -> GrayImage {
    GrayImage::from_fn(w, h, |x, y| {
        Luma([(alpha(x as f32 + 0.5, y as f32 + 0.5) * 255.0).round() as u8])
    })
}

fn linear(progress: f32) -> f32 {
    progress
}

impl Style for Trailer {
    fn frame(&self, phase: f32) -> RgbImage {
        let count = self.scenes.len();
        let (current, next, raw) = beats(phase, count, 0.56, linear);
        let progress = ease(raw);
        let mut canvas = ground_at(&self.grounds, current, next, progress);
        raster::over(&mut canvas, &self.shade, 0, 0, 1.0);
        let incoming = (raw > 0.0 && count > 1).then(|| {
            let offsets = std::array::from_fn(|band| {
                let shift = (1.0 - ease_out((raw - band as f32 * 0.1) / 0.6)) * self.main.height;
                if band % 2 == 0 { -shift } else { shift }
            });
            (&self.scenes[next], offsets)
        });
        self.main.draw(&mut canvas, &self.scenes[current], incoming);
        let bar = ground_at(&self.glimpses, next, (next + 1) % count, progress);
        self.bar.draw(&mut canvas, &bar, None);
        raster::over(&mut canvas, &self.overlay, 0, 0, 1.0);

        let (w, h) = (canvas.width() as f32, canvas.height() as f32);
        let tick_w = pixels(w * 0.23);
        let tick_h = pixels(h * 0.11);
        let mut ticks = RgbaImage::new(tick_w, tick_h);
        for i in 0..count {
            let amount = if i == current { 1.0 - progress } else { 0.0 }
                + if i == next { progress } else { 0.0 };
            let x = 3.0 + i as f32 * w * 0.032;
            let y = (tick_h as f32 - 1.0).max(0.0);
            let height = (h * (0.0578 + amount * 0.0272)).max(9.0);
            let stroke = (w * 0.0034).max(2.4) + amount * (w * 0.0051).max(2.2);
            raster::draw_line_rgba(
                &mut ticks,
                x,
                y,
                x + height * self.main.skew / self.main.height,
                y - height,
                stroke,
                raster::mix(GHOST_WHITE, MINT, amount),
                0.72 + 0.28 * amount,
            );
        }
        over(
            &mut canvas,
            &ticks,
            w * 0.05,
            h * 0.925 - tick_h as f32,
            1.0,
        );
        let number = &self.numbers[if progress >= 0.5 { next } else { current }];
        over(
            &mut canvas,
            number,
            w * (0.099 + count as f32 * 0.032),
            h * 0.925 - number.height() as f32,
            1.0,
        );
        canvas
    }
}

pub struct Surround {
    cards: Vec<RgbaImage>,
    ground: RgbImage,
    overlay: RgbaImage,
}

impl Surround {
    pub fn new(ctx: &Ctx) -> Self {
        let (w, h) = (ctx.w as f32, ctx.h as f32);
        let size = (pixels(w * 0.415), pixels(h * 0.87));
        let cards = (0..6)
            .map(|i| {
                let art = raster::contrast(&fit(ctx, i, size), 1.05);
                bordered(&art, 26.0 * ctx.s(), 0.15)
            })
            .collect();
        let ground = raster::solid(ctx.w, ctx.h, raster::mix([6, 6, 8], ctx.base_color(), 0.20));
        let mut overlay = shade(ctx.w, ctx.h, [4, 4, 6], |_, y| {
            smooth((y - 0.46) / 0.54) * 0.95
        });
        let title = title_block(
            ctx,
            &HEAVY,
            (w * 0.74, h * 0.54),
            Align::Center,
            Subtitle::Tag,
            false,
        );
        title.stamp(&mut overlay, w * 0.13, h * 0.925 - title.height);
        Self {
            cards,
            ground,
            overlay,
        }
    }
}

/// Inverse projection of a card tangent to the cylinder. The projected vertical
/// edges stay vertical; each column has its own foreshortening factor.
fn project_scene(canvas: &mut RgbImage, card: &RgbaImage, angle: f32, shade: f32) {
    let (w, h) = (canvas.width() as f32, canvas.height() as f32);
    let (cw, ch) = (card.width() as f32, card.height() as f32);
    let (radius, focal) = (w * 0.62, w * 0.98);
    let (sin, cos) = angle.sin_cos();
    let (cx, depth) = (radius * sin, focal - radius * (1.0 - cos));
    let screen = |u: f32| w * 0.5 + focal * (cx + u * cos) / (depth - u * sin);
    let (left, right) = (screen(-cw * 0.5), screen(cw * 0.5));
    for x in (left.floor().max(0.0) as u32)..((right.ceil() as u32).min(canvas.width())) {
        let dx = x as f32 + 0.5 - w * 0.5;
        let u = (dx * depth - focal * cx) / (focal * cos + dx * sin);
        if !(-cw * 0.5..cw * 0.5).contains(&u) {
            continue;
        }
        let scale = focal / (depth - u * sin);
        let span = ch * scale * 0.5;
        let sx = (u + (cw - 1.0) * 0.5).clamp(0.0, cw - 1.0);
        let top = h * 0.5 - span;
        let bottom = h * 0.5 + span;
        for y in (top.floor().max(0.0) as u32)..((bottom.ceil() as u32).min(canvas.height())) {
            let v = (y as f32 + 0.5 - h * 0.5) / scale;
            let sy = (v + (ch - 1.0) * 0.5).clamp(0.0, ch - 1.0);
            if let Some(src) = imageops::interpolate_bilinear(card, sx, sy) {
                let alpha = f32::from(src[3]) / 255.0
                    * clamp01(span + 0.5 - (y as f32 + 0.5 - h * 0.5).abs());
                let rgb = std::array::from_fn(|c| (f32::from(src[c]) * shade).round() as u8);
                let dst = canvas.get_pixel_mut(x, y);
                *dst = Rgb(raster::mix(dst.0, rgb, alpha));
            }
        }
    }
}

fn slot_index(current: usize, slot: i32, count: usize) -> usize {
    (current as i32 + slot).rem_euclid(count as i32) as usize
}

impl Style for Surround {
    fn frame(&self, phase: f32) -> RgbImage {
        let (current, _, progress) = beats(phase, self.cards.len(), 0.62, ease_in_out);
        let mut canvas = self.ground.clone();
        let swing = 0.05 * (phase * 3.0 * TAU).sin();
        let w = canvas.width() as f32;
        let step = (self.cards[0].width() as f32 + w * 0.022) / (w * 0.62);
        let mut slots = [-2, -1, 0, 1, 2, 3];
        let position = |slot: i32| slot as f32 - progress + swing;
        slots.sort_by(|&a, &b| position(b).abs().total_cmp(&position(a).abs()));
        for slot in slots {
            let pos = position(slot);
            let angle = pos * step;
            if angle.abs() < 84.0_f32.to_radians() {
                let card = &self.cards[slot_index(current, slot, self.cards.len())];
                project_scene(&mut canvas, card, angle, 1.0 - (pos.abs() * 0.36).min(0.5));
            }
        }
        raster::over(&mut canvas, &self.overlay, 0, 0, 1.0);
        canvas
    }
}

pub struct Depth {
    grounds: Vec<RgbImage>,
    cards: Vec<RgbaImage>,
    front: Vec<RgbaImage>,
    shadow: RgbaImage,
    center: (f32, f32),
}

impl Depth {
    pub fn new(ctx: &Ctx) -> Self {
        let slots = 5;
        let (w, h, s) = (ctx.w as f32, ctx.h as f32, ctx.s());
        let size = (pixels(w * 0.70), pixels(h * 0.72));
        let radius = 38.0 * s;
        let cards: Vec<_> = (0..slots)
            .map(|i| bordered(&raster::contrast(&fit(ctx, i, size), 1.05), radius, 0.22))
            .collect();
        let mask = raster::rounded_mask(size.0, size.1, radius);
        let title = title_block(
            ctx,
            &BOLD,
            (size.0 as f32 * 0.86, size.1 as f32 * 0.62),
            Align::Left,
            Subtitle::Tag,
            true,
        );
        let front = cards
            .iter()
            .map(|card| {
                let mut layer = card.clone();
                for (x, y, p) in layer.enumerate_pixels_mut() {
                    let a = smooth((y as f32 / size.1 as f32 - 0.30) / 0.70) * 0.94;
                    let c = raster::mix(
                        card.get_pixel(x, y).0[..3].try_into().unwrap(),
                        [4, 4, 6],
                        a,
                    );
                    p.0[..3].copy_from_slice(&c);
                }
                title.stamp(
                    &mut layer,
                    size.0 as f32 * 0.05,
                    size.1 as f32 * 0.92 - title.height,
                );
                layer
            })
            .collect();
        let (shadow, _) = cast_shadow(&mask, s * 1.35);
        Self {
            grounds: grounds(ctx, slots, 0.34),
            cards,
            front,
            shadow,
            center: (w / 2.0, h * 0.595),
        }
    }

    fn draw(
        &self,
        canvas: &mut RgbImage,
        image: &RgbaImage,
        level: f32,
        darken: bool,
        opacity: f32,
    ) {
        if opacity <= 0.0 {
            return;
        }
        let h = canvas.height() as f32;
        let (scale, rise) = if level >= 0.0 {
            (1.0 - 0.105 * level, level * h * 0.098)
        } else {
            (1.0 - level * 0.34, level * h * 0.05)
        };
        let (x, y) = (self.center.0, self.center.1 - rise);
        if level.abs() < f32::EPSILON {
            centered(canvas, image, x, y, opacity);
            return;
        }
        let mut layer = imageops::resize(
            image,
            pixels(image.width() as f32 * scale),
            pixels(image.height() as f32 * scale),
            FilterType::Triangle,
        );
        if darken && level > 0.0 {
            darken_layer(&mut layer, 1.0 - 0.24 * level);
        }
        centered(canvas, &layer, x, y, opacity);
    }
}

fn darken_layer(layer: &mut RgbaImage, factor: f32) {
    for p in layer.pixels_mut() {
        for c in &mut p.0[..3] {
            *c = (f32::from(*c) * factor).round() as u8;
        }
    }
}

impl Style for Depth {
    fn frame(&self, phase: f32) -> RgbImage {
        let count = self.cards.len();
        let (current, next, p) = beats(phase, count, 0.62, ease_in_out);
        let mut canvas = ground_at(&self.grounds, current, next, p);
        for depth in (1..=3).rev() {
            let level = depth as f32 - p;
            let opacity = (3.0 - level).min(1.0);
            let card = &self.cards[(current + depth) % count];
            if depth == 1 && p > 0.0 {
                centered(
                    &mut canvas,
                    &self.shadow,
                    self.center.0,
                    self.center.1 * 1.02,
                    p,
                );
                self.draw(&mut canvas, card, level, true, 1.0);
                self.draw(
                    &mut canvas,
                    &self.front[next],
                    level,
                    false,
                    smooth((p - 0.35) / 0.65),
                );
            } else {
                self.draw(&mut canvas, card, level, true, opacity);
            }
        }
        if p <= 0.0 {
            centered(
                &mut canvas,
                &self.shadow,
                self.center.0,
                self.center.1 * 1.02,
                1.0,
            );
        }
        self.draw(
            &mut canvas,
            &self.front[current],
            -p,
            false,
            clamp01(1.0 - 1.15 * p),
        );
        canvas
    }
}

pub struct Detail {
    grounds: Vec<RgbImage>,
    heroes: Vec<RgbImage>,
    hero_cards: Vec<RgbaImage>,
    thumbs: Vec<RgbaImage>,
    hero_at: (f32, f32),
    thumb_at: (f32, f32),
    thumb_step: f32,
    badge: RgbaImage,
    badge_at: (f32, f32),
    overlay: RgbaImage,
}

impl Detail {
    pub fn new(ctx: &Ctx) -> Self {
        let slots = 6;
        let (w, h, s) = (ctx.w as f32, ctx.h as f32, ctx.s());
        let hero_at = (w * 0.046, h * 0.085);
        let hero_size = (pixels(w * 0.50), pixels(h * 0.585));
        let heroes: Vec<_> = (0..slots)
            .map(|i| raster::contrast(&fit(ctx, i, hero_size), 1.05))
            .collect();
        let hero_cards = heroes
            .iter()
            .map(|hero| bordered(hero, 36.0 * s, 0.20))
            .collect();
        let mut overlay = shade(ctx.w, ctx.h, ctx.base_color(), |_, y| {
            0.58 + smooth((y - 0.45) / 0.45) * 0.36
        });
        let hero_mask = raster::rounded_mask(hero_size.0, hero_size.1, 36.0 * s);
        let (shadow, pad) = cast_shadow(&hero_mask, s * 1.35);
        stamp(
            &mut overlay,
            &shadow,
            hero_at.0 - pad,
            hero_at.1 - pad + 10.0 * s,
        );
        let title = title_block(
            ctx,
            &BOLD,
            (w * 0.37, h * 0.43),
            Align::Left,
            Subtitle::Plain(SILVER),
            false,
        );
        let chip = play_chip(pixels(BOLD.sub_size * s * 1.72));
        let gap = 44.0 * s;
        let text_y =
            hero_at.1 + (hero_size.1 as f32 - title.height - gap - chip.height() as f32) * 0.5;
        title.stamp(&mut overlay, w * 0.588, text_y);
        stamp(&mut overlay, &chip, w * 0.588, text_y + title.height + gap);
        let badge = play_badge(pixels(hero_size.1 as f32 * 0.17), false);
        let inset = hero_size.1 as f32 * 0.05;
        let badge_at = (
            hero_at.0 + hero_size.0 as f32 - badge.width() as f32 - inset,
            hero_at.1 + hero_size.1 as f32 - badge.height() as f32 - inset,
        );
        let thumb_gap = w * 0.0125;
        let thumb_size = (
            pixels((w - hero_at.0 * 2.0 - thumb_gap * 3.0) / 4.0),
            pixels(h * 0.235),
        );
        let thumbs = (0..slots)
            .map(|i| {
                bordered(
                    &raster::brightness(&fit(ctx, i, thumb_size), 0.86),
                    26.0 * s,
                    0.18,
                )
            })
            .collect();
        Self {
            grounds: grounds(ctx, slots, 0.32),
            heroes,
            hero_cards,
            thumbs,
            hero_at,
            thumb_at: (hero_at.0, h * 0.715),
            thumb_step: thumb_size.0 as f32 + thumb_gap,
            badge,
            badge_at,
            overlay,
        }
    }
}

impl Style for Detail {
    fn frame(&self, phase: f32) -> RgbImage {
        let count = self.heroes.len();
        let (current, next, p) = beats(phase, count, 0.56, ease_in_out);
        let blurred = ground_at(&self.grounds, current, next, p);
        let mut canvas = raster::slid(&blurred, breath(phase, 0.03), 0.0, 0.0);
        raster::over(&mut canvas, &self.overlay, 0, 0, 1.0);
        over(
            &mut canvas,
            &self.hero_cards[current],
            self.hero_at.0,
            self.hero_at.1,
            1.0 - p * 0.40,
        );
        let (first, end) = if p > 0.0 { (1, 5) } else { (0, 4) };
        for slot in first..end {
            let thumb = &self.thumbs[(next + slot) % count];
            let x = self.thumb_at.0 + (slot as f32 - p) * self.thumb_step;
            let opacity = if slot == 4 { p } else { 1.0 };
            over(&mut canvas, thumb, x, self.thumb_at.1, opacity);
        }
        if p > 0.0 {
            let grow = ease_out(p);
            let hero = &self.heroes[next];
            let thumb = &self.thumbs[next];
            let width =
                pixels(thumb.width() as f32 + (hero.width() as f32 - thumb.width() as f32) * grow);
            let height = pixels(
                thumb.height() as f32 + (hero.height() as f32 - thumb.height() as f32) * grow,
            );
            let y = self.thumb_at.1 + (self.hero_at.1 - self.thumb_at.1) * grow;
            let s = canvas.height() as f32 / 1080.0;
            let art = raster::cover(hero, width, height, (0.5, 0.5));
            let art = raster::brightness(&art, 0.86 + 0.14 * grow);
            let tile = bordered(&art, (26.0 + 10.0 * grow) * s, 0.20);
            over(&mut canvas, &tile, self.hero_at.0, y, 1.0);
        }
        let badge_alpha = if p <= 0.0 {
            1.0
        } else {
            clamp01((p - 0.8) / 0.2).max(1.0 - p * 12.0)
        };
        over(
            &mut canvas,
            &self.badge,
            self.badge_at.0,
            self.badge_at.1,
            badge_alpha,
        );
        canvas
    }
}

pub struct Fan {
    grounds: Vec<RgbImage>,
    posters: Vec<RgbaImage>,
    shade: RgbaImage,
    title: Block,
}

impl Fan {
    pub fn new(ctx: &Ctx) -> Self {
        let slots = 8;
        let (w, h, s) = (ctx.w as f32, ctx.h as f32, ctx.s());
        let size = (pixels(h * 0.65 * 0.68), pixels(h * 0.65));
        let posters = (0..slots)
            .map(|i| {
                let art = raster::cover(ctx.picture(i).poster(), size.0, size.1, (0.5, 0.5));
                let art = raster::contrast(&art, 1.05);
                raster::card_with_shadow(
                    &art,
                    30.0 * s,
                    0.25,
                    (12.0 * s).max(0.8),
                    0.50,
                    pixels(22.0 * s),
                )
            })
            .collect();
        Self {
            grounds: grounds(ctx, slots, 0.30),
            posters,
            shade: shade(ctx.w, ctx.h, ctx.base_color(), |_, y| 0.86 - y * 0.5),
            title: title_block(
                ctx,
                &FAN_TYPE,
                (w * 0.80, h * 0.28),
                Align::Center,
                Subtitle::Plain(MINT),
                false,
            ),
        }
    }
}

fn rebound(value: f32) -> f32 {
    ease_back(value, 1.1)
}

impl Style for Fan {
    fn frame(&self, phase: f32) -> RgbImage {
        let count = self.posters.len();
        let (current, next, p) = beats(phase, count, 0.62, rebound);
        let ground = ground_at(&self.grounds, current, next, clamp01(p));
        let mut canvas = raster::slid(&ground, breath(phase, 0.026), 0.0, 0.0);
        raster::over(&mut canvas, &self.shade, 0, 0, 1.0);
        let (w, h) = (canvas.width() as f32, canvas.height() as f32);
        let orbit = h * 1.42;
        let mut slots = [-4, -3, -2, -1, 0, 1, 2, 3, 4, 5];
        let position = |slot: i32| slot as f32 - p;
        slots.sort_by(|&a, &b| position(b).abs().total_cmp(&position(a).abs()));
        for slot in slots {
            let pos = position(slot);
            if pos.abs() > 4.6 {
                continue;
            }
            let angle = pos * 17.0_f32.to_radians();
            let (sin, cos) = angle.sin_cos();
            let x = w * 0.5 + sin * orbit;
            let y = h * 0.65 + (1.0 - cos) * orbit;
            let poster = &self.posters[slot_index(current, slot, count)];
            let half_w =
                (poster.width() as f32 * cos.abs() + poster.height() as f32 * sin.abs()) * 0.5;
            let half_h =
                (poster.width() as f32 * sin.abs() + poster.height() as f32 * cos.abs()) * 0.5;
            if x + half_w <= 0.0 || x - half_w >= w || y - half_h >= h {
                continue;
            }
            let mut turned = raster::rotate_rgba(poster, angle.to_degrees());
            darken_layer(&mut turned, 1.0 - (pos.abs() * 0.20).min(0.52));
            centered(&mut canvas, &turned, x, y, 1.0);
        }
        over(
            &mut canvas,
            &self.title.image,
            w * 0.10 - self.title.pad,
            h * 0.05 - self.title.pad,
            1.0,
        );
        canvas
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn head_on_panorama_card_covers_the_middle_only() {
        let mut canvas = raster::solid(40, 24, [0, 0, 0]);
        let card = bordered(&raster::solid(16, 18, [200, 60, 20]), 2.0, 0.0);
        project_scene(&mut canvas, &card, 0.0, 0.75);
        assert_eq!(canvas.get_pixel(20, 12).0, [150, 45, 15]);
        assert_eq!(canvas.get_pixel(8, 12).0, [0, 0, 0]);
        assert_eq!(slot_index(0, -1, 6), 5);
    }
}
