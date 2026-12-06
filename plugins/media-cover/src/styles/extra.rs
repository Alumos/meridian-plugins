//! Viewfinder, gallery stack, 35 mm film and the veined eye (GPL-3.0-only).
//! Compositions and transitions follow MoviePilot-Plugins `style/extra_covers.py`.

use std::f32::consts::{PI, TAU};

use image::{Rgb, RgbImage, Rgba, RgbaImage, imageops};

use super::{
    Ctx, GHOST_WHITE, MINT, SILVER, Style, TypeSpec, beats, bounded, ease, ease_back, ease_in_out,
    ease_out, text_layer,
};
use crate::color::mean_color;
use crate::raster::{self, Color, clamp01, mix, smooth};
use crate::text::{self, Align, Face, Run};

const TITLE: TypeSpec = TypeSpec {
    main_cjk: Face::CjkHeavy,
    main_latin: Face::LatinBlack,
    sub: Face::LatinSemi,
    main_size: 151.0,
    sub_size: 42.0,
    main_tracking: 0.012,
    main_tracking_latin: -0.026,
    sub_tracking: 0.115,
    spacing: 22.0,
    line_height: 1.01,
    sub_upper: true,
};
const BONE: Color = [240, 228, 205];
const CRIMSON: Color = [216, 67, 83];

fn px(value: f32) -> i32 {
    value.round() as i32
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn line(layer: &mut RgbaImage, a: (f32, f32), b: (f32, f32), width: f32, col: Color, alpha: f32) {
    raster::draw_line_rgba(layer, a.0, a.1, b.0, b.1, width, col, alpha);
}

fn caption(ctx: &Ctx, text: &str, size: f32, color: Color) -> RgbaImage {
    let run = Run {
        face: Face::LatinSemi,
        size: size * ctx.s(),
        tracking: 0.10,
    };
    let (mask, _) = text::line_mask(ctx.fonts, run, text);
    raster::colored(&mask, color, 0.91)
}

fn title(
    ctx: &Ctx,
    spec: &TypeSpec,
    area: (f32, f32, f32, f32),
    align: Align,
    colors: (Color, Color),
) -> RgbaImage {
    let (left, middle, width, height) = area;
    let main = bounded(|f| ctx.main_paragraph(spec, width, f, align), height);
    let sub = ctx.has_sub().then(|| ctx.sub_paragraph(spec, width, align));
    let gap = sub.as_ref().map_or(0.0, |_| spec.spacing * ctx.s());
    let total_h = main.ink_height + gap + sub.as_ref().map_or(0.0, |p| p.ink_height);
    let top = middle - total_h * 0.5;
    let pad = (ctx.h as f32 * 0.02).ceil() as u32;
    let shade = Some(ctx.text_shadow(0.78));
    let mut layer = RgbaImage::new(ctx.w, ctx.h);
    raster::over_rgba(
        &mut layer,
        &text_layer(&main, colors.0, shade, pad),
        px(left) - pad as i32,
        px(top - main.ink_top) - pad as i32,
    );
    if let Some(sub) = sub {
        raster::over_rgba(
            &mut layer,
            &text_layer(&sub, colors.1, shade, pad),
            px(left) - pad as i32,
            px(top + main.ink_height + gap - sub.ink_top) - pad as i32,
        );
    }
    layer
}

// Aperture -------------------------------------------------------------------

const LENS: [&str; 4] = [
    "24 MM   F/1.4   1/500",
    "35 MM   F/1.4   1/250",
    "50 MM   F/1.2   1/1000",
    "85 MM   F/1.4   1/500",
];

pub struct Aperture {
    pictures: Vec<RgbImage>,
    hud: Vec<RgbaImage>,
    focus: RgbaImage,
    lock: RgbaImage,
}

fn reticle(w: u32, h: u32, locked: bool) -> RgbaImage {
    let mut out = RgbaImage::new(w, h);
    let (cx, cy, s) = (w as f32 * 0.5, h as f32 * 0.46, h as f32 / 1080.0);
    let scale = if locked { 0.82 } else { 1.0 };
    let color = if locked { MINT } else { GHOST_WHITE };
    for a in [-1.0, 1.0] {
        for b in [-1.0, 1.0] {
            let corner = (
                cx + a * w as f32 * 0.22 * scale,
                cy + b * h as f32 * 0.26 * scale,
            );
            for end in [
                (corner.0 - a * 55.0 * s, corner.1),
                (corner.0, corner.1 - b * 55.0 * s),
            ] {
                line(&mut out, corner, end, 9.0 * s, [3, 9, 11], 0.62);
                line(&mut out, corner, end, 3.5 * s, color, 0.98);
            }
        }
        for (dx, dy) in [(a, 0.0), (0.0, a)] {
            let start = (cx + dx * 11.0 * s, cy + dy * 11.0 * s);
            let end = (cx + dx * 40.0 * s, cy + dy * 40.0 * s);
            line(&mut out, start, end, 7.0 * s, [3, 9, 11], 0.58);
            line(&mut out, start, end, 2.6 * s, color, 0.96);
        }
    }
    out
}

impl Aperture {
    pub fn new(ctx: &Ctx) -> Self {
        let (w, h, s) = (ctx.w as f32, ctx.h as f32, ctx.s());
        let count = ctx.pictures.len().min(LENS.len());
        let mut overlay = title(
            ctx,
            &TypeSpec {
                main_size: 108.0,
                sub_size: 32.0,
                ..TITLE
            },
            (w * 0.048, h * 0.861, w * 0.75, h * 0.175),
            Align::Left,
            (GHOST_WHITE, MINT),
        );
        for i in -6i32..=6 {
            let x = w * 0.5 + w * 0.018 * i as f32;
            let tick = if i % 3 == 0 { 18.0 } else { 10.0 };
            line(
                &mut overlay,
                (x, h * 0.067),
                (x, h * 0.067 + tick * s),
                2.7 * s,
                SILVER,
                0.93,
            );
        }
        for (x, label) in [(0.38, "−2"), (0.493, "0"), (0.604, "+2")] {
            raster::over_rgba(
                &mut overlay,
                &caption(ctx, label, 22.0, SILVER),
                px(w * x),
                px(h * 0.095),
            );
        }
        let af = caption(ctx, "AF-S", 27.0, MINT);
        raster::over_rgba(
            &mut overlay,
            &af,
            px(w * 0.954) - af.width() as i32,
            px(h * 0.889),
        );
        let mut hud = Vec::new();
        let mut pictures = Vec::new();
        for (i, lens) in LENS.iter().take(count).enumerate() {
            let mut layer = overlay.clone();
            let number = caption(
                ctx,
                &format!("FRAME {:02} / {:02}", i + 1, count),
                27.0,
                GHOST_WHITE,
            );
            let readout = caption(ctx, lens, 27.0, GHOST_WHITE);
            raster::over_rgba(&mut layer, &number, px(w * 0.048), px(h * 0.045));
            raster::over_rgba(
                &mut layer,
                &readout,
                px(w * 0.955) - readout.width() as i32,
                px(h * 0.045),
            );
            for j in 0..17 {
                let y = h * (0.225 + j as f32 * 0.027);
                let selected = j == 4 + i * 3;
                let length = if selected {
                    48.0
                } else if j % 4 == 0 {
                    28.0
                } else {
                    15.0
                };
                line(
                    &mut layer,
                    (w * 0.952 - length * s, y),
                    (w * 0.952, y),
                    2.6 * s,
                    if selected { MINT } else { SILVER },
                    if selected { 1.0 } else { 0.58 },
                );
            }
            hud.push(layer);
            let mut art = raster::cover(ctx.picture(i).clean(), ctx.w, ctx.h, (0.5, 0.42));
            for (_, y, p) in art.enumerate_pixels_mut() {
                let v = y as f32 / h;
                let alpha = 0.43 * smooth((0.24 - v) / 0.24) + 0.78 * smooth((v - 0.58) / 0.42);
                *p = Rgb(mix(p.0, [9, 12, 16], alpha));
            }
            pictures.push(art);
        }
        Self {
            pictures,
            hud,
            focus: reticle(ctx.w, ctx.h, false),
            lock: reticle(ctx.w, ctx.h, true),
        }
    }
}

impl Style for Aperture {
    fn frame(&self, phase: f32) -> RgbImage {
        let (current, next, t) = beats(phase, self.pictures.len(), 0.65, clamp01);
        let i = if t >= 0.50 { next } else { current };
        let locked = (0.05..0.53).contains(&t);
        let mut out = self.pictures[i].clone();
        raster::over(&mut out, &self.hud[i], 0, 0, 1.0);
        raster::over(
            &mut out,
            if locked { &self.lock } else { &self.focus },
            0,
            0,
            1.0,
        );
        let close = if t < 0.50 {
            ease((t - 0.29) / 0.18)
        } else {
            1.0 - ease_out((t - 0.54) / 0.25)
        };
        if close > 0.0 {
            let h = out.height() as f32;
            let blade = h * close * 0.5;
            let edge = (h * 0.007).max(1.0);
            let flash = if (0.60..0.76).contains(&t) {
                0.15 * (PI * (t - 0.60) / 0.16).sin()
            } else {
                0.0
            };
            for (x, y, p) in out.enumerate_pixels_mut() {
                let distance = ((y as f32 + 0.5) - h * 0.5).abs();
                let depth = distance - (h * 0.5 - blade);
                if depth >= 0.0 {
                    let grain = ((x.wrapping_mul(691) ^ y.wrapping_mul(313)) & 15) as f32 / 15.0;
                    let steel = 0.14 + 0.22 * (1.0 - depth / (h * 0.5)) + grain * 0.08;
                    let face = mix([8, 10, 14], [93, 102, 114], steel);
                    let lip = (1.0 - depth / edge).max(0.0);
                    *p = Rgb(mix(face, [165, 183, 197], lip * 0.66));
                }
                if flash > 0.0 {
                    p.0 = mix(p.0, [215, 233, 236], flash);
                }
            }
        }
        out
    }
}

// Layer card -----------------------------------------------------------------

#[derive(Clone, Copy)]
struct Pose {
    x: f32,
    y: f32,
    angle: f32,
    scale: f32,
    light: f32,
}

impl Pose {
    fn toward(self, next: Self, t: f32) -> Self {
        Self {
            x: lerp(self.x, next.x, t),
            y: lerp(self.y, next.y, t),
            angle: lerp(self.angle, next.angle, t),
            scale: lerp(self.scale, next.scale, t),
            light: lerp(self.light, next.light, t),
        }
    }
}

const POSES: [Pose; 3] = [
    Pose {
        x: 0.613,
        y: 0.502,
        angle: -2.6,
        scale: 1.0,
        light: 1.0,
    },
    Pose {
        x: 0.699,
        y: 0.52,
        angle: 4.4,
        scale: 0.91,
        light: 0.82,
    },
    Pose {
        x: 0.779,
        y: 0.542,
        angle: 11.0,
        scale: 0.83,
        light: 0.64,
    },
];

pub struct LayerCard {
    cards: Vec<RgbaImage>,
    walls: Vec<RgbImage>,
    labels: Vec<RgbaImage>,
    title: RgbaImage,
    stills: Vec<RgbImage>,
}

impl LayerCard {
    pub fn new(ctx: &Ctx) -> Self {
        let (w, h, s) = (ctx.w as f32, ctx.h as f32, ctx.s());
        let width = (h * 0.875 / 1.5).min(w * 0.342).round() as u32;
        let height = (width as f32 * 1.5).round() as u32;
        let count = ctx.pictures.len().min(3);
        let mut cards = Vec::new();
        let mut walls = Vec::new();
        let mut labels = Vec::new();
        for i in 0..count {
            let poster = ctx.picture(i).poster();
            // Fit the whole poster, including any lettering, inside the mount.
            let fit =
                (width as f32 / poster.width() as f32).min(height as f32 / poster.height() as f32);
            let scaled = raster::resize_rgb(
                poster,
                (poster.width() as f32 * fit).round() as u32,
                (poster.height() as f32 * fit).round() as u32,
            );
            let mut mounted = raster::solid(width, height, [18, 15, 14]);
            raster::paste(
                &mut mounted,
                &scaled,
                i64::from(width - scaled.width()) / 2,
                i64::from(height - scaled.height()) / 2,
            );
            let radius = 21.0 * s;
            let pad = (38.0 * s).ceil() as u32;
            let mut card = raster::card_with_shadow(&mounted, radius, 0.0, 14.0 * s, 0.77, pad);
            let ring = raster::rounded_border(width, height, radius, (6.5 * s).max(1.0));
            let bevel = RgbaImage::from_fn(width, height, |x, y| {
                let shade = clamp01(
                    0.96 - 0.40 * x as f32 / width as f32 - 0.58 * y as f32 / height as f32,
                );
                let [r, g, b] = mix([26, 19, 17], [252, 236, 210], shade);
                Rgba([r, g, b, (f32::from(ring.get_pixel(x, y)[0]) * 0.88) as u8])
            });
            raster::over_rgba(&mut card, &bevel, pad as i32, pad as i32);
            cards.push(card);
            let hue = mean_color(poster);
            let dark = mix([18, 15, 18], hue, 0.16);
            let lit = mix([119, 96, 83], hue, 0.35);
            walls.push(RgbImage::from_fn(ctx.w, ctx.h, |x, y| {
                let (u, v) = (x as f32 / w, y as f32 / h);
                let spot = 1.0 / (1.0 + 5.0 * ((u - 0.71).powi(2) + (v - 0.38).powi(2)));
                let beam = (1.0 - ((u - 0.83) + (v - 0.26) * 0.52).abs() * 3.5).max(0.0);
                let grain = ((x.wrapping_mul(1567) ^ y.wrapping_mul(3137)) & 31) as f32 / 31.0;
                Rgb(mix(
                    dark,
                    lit,
                    0.59 * spot + 0.29 * beam * (1.0 - v) + 0.04 * grain,
                ))
            }));
            let mut layer = RgbaImage::new(ctx.w, ctx.h);
            raster::over_rgba(
                &mut layer,
                &caption(ctx, &format!("{:02} / {:02}", i + 1, count), 41.0, BONE),
                px(w * 0.058),
                px(h * 0.215),
            );
            line(
                &mut layer,
                (w * 0.061, h * 0.32),
                (w * 0.148, h * 0.32),
                (3.0 * s).max(1.0),
                BONE,
                0.84,
            );
            for j in 0..count {
                let x = w * (0.061 + 0.025 * j as f32);
                line(
                    &mut layer,
                    (x, h * 0.776),
                    (x + w * 0.015, h * 0.776),
                    (5.2 * s).max(1.0),
                    BONE,
                    if j == i { 0.94 } else { 0.30 },
                );
            }
            labels.push(layer);
        }
        let mut style = Self {
            cards,
            walls,
            labels,
            title: title(
                ctx,
                &TITLE,
                (w * 0.058, h * 0.55, w * 0.325, h * 0.34),
                Align::Left,
                (BONE, [204, 183, 156]),
            ),
            stills: Vec::new(),
        };
        style.stills = (0..count)
            .map(|i| style.compose(i, (i + 1) % count, 0.0))
            .collect();
        style
    }

    fn place(&self, out: &mut RgbImage, i: usize, pose: Pose, sheen: f32, opacity: f32) {
        let card = &self.cards[i % self.cards.len()];
        let (w, h) = (card.width() as f32, card.height() as f32);
        let mut card = imageops::resize(
            card,
            (w * pose.scale).round() as u32,
            (h * pose.scale).round() as u32,
            imageops::FilterType::Triangle,
        );
        let (cw, ch) = (card.width() as f32, card.height() as f32);
        for (x, y, p) in card.enumerate_pixels_mut() {
            if p[3] == 0 {
                continue;
            }
            let u = x as f32 / cw + 0.34 * y as f32 / ch;
            let glow = (1.0 - (u - sheen).abs() * 9.0).max(0.0) * 0.18;
            let lit = mix([19, 15, 15], [p[0], p[1], p[2]], pose.light);
            let [r, g, b] = mix(lit, [252, 230, 200], glow);
            *p = Rgba([r, g, b, p[3]]);
        }
        let card = raster::rotate_rgba(&card, pose.angle);
        let x = out.width() as f32 * pose.x - card.width() as f32 * 0.5;
        let y = out.height() as f32 * pose.y - card.height() as f32 * 0.5;
        raster::over(out, &card, px(x), px(y), opacity);
    }

    fn compose(&self, i: usize, next: usize, t: f32) -> RgbImage {
        let g = ease_in_out(t);
        let mut out = if t == 0.0 {
            self.walls[i].clone()
        } else {
            raster::blend(&self.walls[i], &self.walls[next], g)
        };
        let [hero, middle, rear] = POSES;
        let arc = (g * PI).sin();
        let front = middle.toward(hero, ease_back(t, 0.45));
        let back = rear.toward(middle, g);
        let mut flying = hero.toward(rear, g);
        flying.x += 0.165 * arc;
        flying.y -= 0.143 * arc;
        flying.angle += 15.5 * arc;
        let outgoing_to_rear = g >= 0.5;
        if outgoing_to_rear {
            self.place(&mut out, i + 3, rear, -1.0, 1.0);
            let opacity = if self.cards.len() == 2 {
                1.0 - ease((g - 0.5) * 2.0)
            } else {
                1.0
            };
            self.place(&mut out, i, flying, -1.0, opacity);
        }
        self.place(&mut out, i + 2, back, -1.0, 1.0);
        self.place(
            &mut out,
            i + 1,
            front,
            if t > 0.22 { lerp(-0.18, 1.62, t) } else { -1.0 },
            1.0,
        );
        if !outgoing_to_rear {
            self.place(&mut out, i, flying, if t == 0.0 { 0.25 } else { -1.0 }, 1.0);
        }
        raster::over(&mut out, &self.title, 0, 0, 1.0);
        raster::over(
            &mut out,
            &self.labels[if g < 0.5 { i } else { next }],
            0,
            0,
            1.0,
        );
        out
    }
}

impl Style for LayerCard {
    fn frame(&self, phase: f32) -> RgbImage {
        let (i, next, t) = beats(phase, self.cards.len(), 0.48, clamp01);
        if t == 0.0 {
            self.stills[i].clone()
        } else {
            self.compose(i, next, t)
        }
    }
}

// Filmstrip ------------------------------------------------------------------

pub struct Filmstrip {
    grounds: Vec<RgbImage>,
    tiles: Vec<RgbaImage>,
    labels: Vec<RgbaImage>,
    title: RgbaImage,
    stills: Vec<RgbImage>,
}

impl Filmstrip {
    pub fn new(ctx: &Ctx) -> Self {
        let (w, h, s) = (ctx.w as f32, ctx.h as f32, ctx.s());
        let count = ctx.pictures.len().min(4);
        let strip_h = (h * 0.66).round() as u32;
        let image_h = (h * 0.477).round() as u32;
        let image_w = (image_h as f32 * 1.62).round() as u32;
        let pitch = image_w + (26.0 * s).round().max(3.0) as u32;
        let pad_x = (pitch - image_w) / 2;
        let pad_y = (strip_h - image_h) / 2;
        let mut substrate = RgbaImage::from_fn(pitch, strip_h, |x, y| {
            let edge = y.min(strip_h - 1 - y) as f32;
            let scratch = f32::from((x.wrapping_mul(1151) & 23) as u8) / 23.0;
            let [r, g, b] = mix(
                [29, 23, 25],
                [128, 100, 83],
                0.56 * (1.0 - edge / (3.0 * s).max(1.0)).max(0.0) + 0.10 * scratch,
            );
            Rgba([r, g, b, 228])
        });
        let holes = 8u32;
        let hw = (pitch as f32 / holes as f32 * 0.52).round() as u32;
        let hh = (pad_y as f32 * 0.40).round() as u32;
        let hole = raster::rounded_mask(hw, hh, (4.0 * s).max(1.0));
        let lip = raster::rounded_border(hw, hh, (4.0 * s).max(1.0), (1.7 * s).max(0.9));
        for i in 0..holes {
            let lx = (2 * i + 1) * pitch / (2 * holes) - hw / 2;
            for ly in [pad_y / 2 - hh / 2, strip_h - pad_y / 2 - hh / 2] {
                for (x, y, mask) in hole.enumerate_pixels() {
                    let a = f32::from(mask[0]) / 255.0;
                    let glow = f32::from(lip.get_pixel(x, y)[0]) / 255.0;
                    let p = substrate.get_pixel_mut(lx + x, ly + y);
                    let [r, g, b] = mix([31, 26, 26], [193, 155, 111], glow);
                    *p = Rgba([r, g, b, lerp(f32::from(p[3]), 38.0 + glow * 120.0, a) as u8]);
                }
            }
        }
        let border = raster::colored(
            &raster::rounded_border(image_w, image_h, 13.0 * s, (2.0 * s).max(1.0)),
            BONE,
            0.33,
        );
        let mut grounds = Vec::new();
        let mut tiles = Vec::new();
        let mut labels = Vec::new();
        for i in 0..count {
            let src = ctx.picture(i).clean();
            let art = raster::cover(src, image_w, image_h, (0.50, 0.43));
            let mut tile = substrate.clone();
            let position = (pad_x as i32, pad_y as i32);
            raster::over_rgba(
                &mut tile,
                &raster::rounded_card(&art, 13.0 * s),
                position.0,
                position.1,
            );
            raster::over_rgba(&mut tile, &border, position.0, position.1);
            tiles.push(tile);
            // Blur a thumbnail; upscale the darkroom glow, not the sharp film frames.
            let ground = raster::cover(src, 64, 36, (0.5, 0.5));
            let ground = raster::blur_rgb(&raster::saturate(&ground, 1.64), 6.0);
            let mut ground = raster::resize_rgb(&ground, ctx.w, ctx.h);
            for (x, y, p) in ground.enumerate_pixels_mut() {
                let (u, v) = (x as f32 / w, y as f32 / h);
                let light = 0.36 + 0.36 / (1.0 + 5.0 * ((u - 0.66).powi(2) + (v - 0.28).powi(2)));
                p.0 = mix([12, 7, 13], mix(p.0, [153, 56, 35], 0.14), light);
            }
            grounds.push(ground);
            labels.push(caption(
                ctx,
                &format!("{:02} / {:02}", i + 1, count),
                32.0,
                SILVER,
            ));
        }
        let mut label_title = title(
            ctx,
            &TITLE,
            (w * 0.072, h * 0.851, w * 0.77, h * 0.152),
            Align::Left,
            (GHOST_WHITE, SILVER),
        );
        line(
            &mut label_title,
            (w * 0.05, h * 0.782),
            (w * 0.05, h * 0.919),
            (6.0 * s).max(1.0),
            MINT,
            1.0,
        );
        let mut style = Self {
            grounds,
            tiles,
            labels,
            title: label_title,
            stills: Vec::new(),
        };
        style.stills = (0..count)
            .map(|i| style.compose(i, (i + 1) % count, 0.0))
            .collect();
        style
    }

    fn compose(&self, i: usize, next: usize, t: f32) -> RgbImage {
        let g = ease_in_out(t);
        let travel = ease_back(g, 0.23);
        let mut out = if t == 0.0 {
            self.grounds[i].clone()
        } else {
            raster::blend(&self.grounds[i], &self.grounds[next], g)
        };
        let (w, h) = (out.width() as f32, out.height() as f32);
        let (pitch, strip_h) = (self.tiles[i].width() as f32, self.tiles[i].height() as f32);
        let (sn, cs) = (-7.5f32).to_radians().sin_cos();
        let flash = (PI * t).sin() * 0.18;
        for (x, y, p) in out.enumerate_pixels_mut() {
            let (u, v) = (x as f32 + 0.5 - w * 0.5, y as f32 + 0.5 - h * 0.415);
            let offset = v * cs - u * sn;
            let dy = offset + strip_h * 0.5;
            let shadow = (1.0 - (offset.abs() - strip_h * 0.45).max(0.0) / (h * 0.064)).max(0.0);
            p.0 = mix(p.0, [8, 6, 10], shadow * 0.43);
            if (0.0..strip_h).contains(&dy) {
                let on_film = u * cs + v * sn + pitch * (0.5 + travel);
                let cell = (on_film / pitch).floor() as i32;
                let index = (i as i32 + cell).rem_euclid(self.tiles.len() as i32) as usize;
                let tile = &self.tiles[index];
                let sx = (on_film.rem_euclid(pitch) as u32).min(tile.width() - 1);
                let ink = tile.get_pixel(sx, dy as u32);
                p.0 = mix(p.0, [ink[0], ink[1], ink[2]], f32::from(ink[3]) / 255.0);
            }
            let leak = (1.0 - ((u / w + 0.66 - t * 1.35) + v / h * 0.33).abs() * 4.2).max(0.0);
            p.0 = mix(p.0, [255, 175, 112], flash * leak);
            p.0 = mix(p.0, [8, 8, 13], 0.96 * smooth((y as f32 / h - 0.58) / 0.42));
        }
        raster::over(&mut out, &self.title, 0, 0, 1.0);
        let number = &self.labels[if g < 0.5 { i } else { next }];
        raster::over(
            &mut out,
            number,
            px(w * 0.956) - number.width() as i32,
            px(h * 0.872),
            1.0,
        );
        out
    }
}

impl Style for Filmstrip {
    fn frame(&self, phase: f32) -> RgbImage {
        let (i, next, t) = beats(phase, self.tiles.len(), 0.40, clamp01);
        if t == 0.0 {
            self.stills[i].clone()
        } else {
            self.compose(i, next, t)
        }
    }
}

// Gaze -----------------------------------------------------------------------

pub struct Gaze {
    abyss: RgbImage,
    veins: RgbaImage,
    art: Vec<RgbImage>,
    title: RgbaImage,
    stills: Vec<RgbImage>,
}

fn vein(
    out: &mut RgbaImage,
    rand: &mut raster::Rng,
    start: (f32, f32),
    angle: f32,
    length: f32,
    width: f32,
    depth: u8,
) {
    let mut p = start;
    let mut angle = angle;
    for j in 0..6 {
        angle += (rand.next_f32() - 0.5) * 0.65;
        let (y, x) = angle.sin_cos();
        let next = (p.0 + x * length / 6.0, p.1 + y * length / 6.0);
        let taper = 1.0 - 0.11 * j as f32;
        line(out, p, next, width * taper * 2.7, [106, 12, 25], 0.27);
        line(out, p, next, (width * taper).max(0.65), [174, 31, 53], 0.66);
        if depth > 0 && (j == 2 || j == 4) {
            let side = if rand.next_f32() < 0.5 { -1.0 } else { 1.0 };
            let fork = angle + side * (0.45 + 0.59 * rand.next_f32());
            vein(
                out,
                rand,
                next,
                fork,
                length * 0.54,
                width * 0.68,
                depth - 1,
            );
        }
        p = next;
    }
}

impl Gaze {
    pub fn new(ctx: &Ctx) -> Self {
        let (w, h, s) = (ctx.w as f32, ctx.h as f32, ctx.s());
        let mut veins = RgbaImage::new(ctx.w, ctx.h);
        let mut rand = raster::Rng::new(702);
        let center = (w * 0.5, h * 0.385);
        // Grow from both eyelids and the perimeter; the open eye occludes the roots.
        for i in 0..31 {
            let angle = TAU * i as f32 / 31.0 + (rand.next_f32() - 0.5) * 0.22;
            let (sn, cs) = angle.sin_cos();
            let length = h * (0.15 + 0.23 * rand.next_f32());
            let width = (2.4 + 2.2 * rand.next_f32()) * s;
            vein(
                &mut veins,
                &mut rand,
                (center.0 + w * 0.249 * cs, center.1 + h * 0.095 * sn),
                angle,
                length,
                width,
                2,
            );
        }
        for i in 0..17 {
            let x = w * (i as f32 + rand.next_f32()) / 17.0;
            let length = h * (0.10 + 0.20 * rand.next_f32());
            let angle = PI * (0.29 + 0.42 * rand.next_f32());
            vein(&mut veins, &mut rand, (x, 0.0), angle, length, 3.5 * s, 2);
        }
        let abyss = RgbImage::from_fn(ctx.w, ctx.h, |x, y| {
            let dist = ((x as f32 - center.0) / (w * 0.50)).powi(2)
                + ((y as f32 - center.1) / (h * 0.46)).powi(2);
            let grain = ((x.wrapping_mul(1123) ^ y.wrapping_mul(349)) & 15) as f32 / 15.0;
            Rgb(mix(
                [6, 4, 7],
                [60, 12, 18],
                0.59 / (1.0 + 4.0 * dist) + 0.065 * grain,
            ))
        });
        let count = ctx.pictures.len().min(4);
        let art = (0..count)
            .map(|i| {
                let width = (w * 0.84).round() as u32;
                let height = (h * 0.59).round() as u32;
                raster::cover(ctx.picture(i).clean(), width, height, (0.5, 0.36))
            })
            .collect();
        let mut bone = title(
            ctx,
            &TypeSpec {
                main_size: 163.0,
                sub_size: 41.0,
                ..TITLE
            },
            (w * 0.079, h * 0.842, w * 0.842, h * 0.164),
            Align::Center,
            (BONE, CRIMSON),
        );
        for (x, y, p) in bone.enumerate_pixels_mut() {
            if p[0] < 145 || p[3] == 0 {
                continue;
            }
            let v = y as f32 / h;
            let scratches = (x.wrapping_mul(13).wrapping_add(y.wrapping_mul(7)) % 53) < 2;
            let stain = smooth((v - 0.835) * 29.0) * 0.37 + if scratches { 0.31 } else { 0.0 };
            let [r, g, b] = mix([p[0], p[1], p[2]], [141, 29, 45], stain);
            *p = Rgba([r, g, b, p[3]]);
        }
        let mut style = Self {
            abyss,
            veins,
            art,
            title: bone,
            stills: Vec::new(),
        };
        style.stills = (0..count).map(|i| style.compose(i, 1.0, 0.0)).collect();
        style
    }

    fn compose(&self, i: usize, open: f32, pulse: f32) -> RgbImage {
        let mut out = self.abyss.clone();
        let (w, h) = (out.width() as f32, out.height() as f32);
        let (rx, ry, cy) = (w * 0.415, h * 0.291, h * 0.385);
        let art = &self.art[i];
        for (x, y, p) in out.enumerate_pixels_mut() {
            let u = (x as f32 + 0.5 - w * 0.5) / rx;
            let v = y as f32 + 0.5 - cy;
            let radius = (u * u + (v / (h * 0.5)).powi(2)).sqrt();
            let signal = (1.0 - (radius - pulse * 1.4).abs() * 3.0).max(0.0) * pulse;
            let vein = self.veins.get_pixel(x, y);
            let ember = mix([123, 35, 52], [240, 53, 74], signal);
            p.0 = mix(
                p.0,
                ember,
                f32::from(vein[3]) / 255.0 * (0.73 + signal * 0.27),
            );
            if u.abs() > 1.0 {
                continue;
            }
            let width_factor = (1.0 - u * u).powf(0.84);
            let crease = 0.07 * ry * u * (1.0 - u * u);
            let lid = if v < crease { ry } else { ry * 0.94 };
            let d = (v - crease).abs() - lid * width_factor * open;
            let glow_radius = (h * (0.016 + 0.018 * pulse)).max(1.0);
            let glow = (1.0 - d.abs() / glow_radius).max(0.0);
            let rim = (1.0 - d.abs() / (h * 0.005).max(1.0)).max(0.0);
            p.0 = mix(p.0, [107, 17, 32], glow * (0.52 + 0.34 * pulse));
            if d < 0.5 && open > 0.015 {
                let sx = (x as f32 + art.width() as f32 * 0.5 - w * 0.5) as u32;
                let sy = (y as f32 + art.height() as f32 * 0.5 - cy) as u32;
                let src = art.get_pixel(sx.min(art.width() - 1), sy.min(art.height() - 1));
                p.0 = mix(p.0, src.0, clamp01(0.5 - d) * smooth(open * 5.0));
            }
            p.0 = mix(p.0, [235, 72, 92], rim * (0.70 + 0.28 * pulse));
        }
        raster::over(&mut out, &self.title, 0, 0, 1.0);
        out
    }
}

fn eyelid(t: f32) -> (bool, f32, f32) {
    if t < 0.36 {
        (false, lerp(1.0, 0.008, ease_in_out(t / 0.36)), t * 1.66)
    } else if t < 0.54 {
        (true, 0.008, 0.60 + 0.40 * (PI * (t - 0.36) / 0.18).sin())
    } else {
        let p = ease_out((t - 0.54) / 0.46);
        (true, lerp(0.008, 1.0, p), (1.0 - p) * 0.60)
    }
}

impl Style for Gaze {
    fn frame(&self, phase: f32) -> RgbImage {
        let (i, next, t) = beats(phase, self.art.len(), 0.56, clamp01);
        if t == 0.0 {
            return self.stills[i].clone();
        }
        let (swapped, open, pulse) = eyelid(t);
        self.compose(if swapped { next } else { i }, open, pulse)
    }
}

#[cfg(test)]
mod tests {
    use super::eyelid;

    #[test]
    fn eye_switches_while_shut() {
        assert_eq!(eyelid(0.0), (false, 1.0, 0.0));
        let (swapped, open, pulse) = eyelid(0.45);
        assert!(swapped && open < 0.01 && pulse > 0.9);
        assert_eq!(eyelid(1.0), (true, 1.0, 0.0));
    }
}
