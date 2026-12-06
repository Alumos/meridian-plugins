//! Cover styles. Each style prepares its layers once, then renders any `phase`
//! (0..1, one loop of the animation); phase 0 is also the still cover.
//!
//! Compositions, timings and type specs follow wio-ki/MoviePilot-Plugins
//! `style/covers.py`, `style/poster_covers.py` and `style/catalog.py` (GPL-3.0).

mod covers;
mod diptych;
mod extra;
mod gallery;
mod not_found;
mod poster;

use image::{GrayImage, Luma, RgbImage, RgbaImage};

use crate::raster::{self, Color};
use crate::text::{self, Align, Face, Fonts, Paragraph, Run};

pub const GHOST_WHITE: Color = [248, 248, 255];
pub const SILVER: Color = [198, 203, 210];
pub const INK: Color = [15, 15, 17];
pub const MINT: Color = [88, 221, 163];

/// Artwork of one title. At least one of the two is set.
pub struct Picture {
    pub poster: Option<RgbImage>,
    pub backdrop: Option<RgbImage>,
}

impl Picture {
    /// Artwork without the title lettering, for crops: the backdrop if there is one.
    pub fn clean(&self) -> &RgbImage {
        self.backdrop
            .as_ref()
            .or(self.poster.as_ref())
            .expect("a picture has artwork")
    }

    /// The whole poster, for styles that show it uncut.
    pub fn poster(&self) -> &RgbImage {
        self.poster
            .as_ref()
            .or(self.backdrop.as_ref())
            .expect("a picture has artwork")
    }
}

pub struct Title {
    pub main: String,
    pub sub: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StyleId {
    Gallery,
    Titan,
    NotFound,
    Trailer,
    Surround,
    Depth,
    Detail,
    Fan,
    Lenticular,
    Diptych,
    MoonGate,
    Hanging,
    Aperture,
    LayerCard,
    Filmstrip,
    Gaze,
}

impl StyleId {
    pub const ALL: [Self; 16] = [
        Self::Gallery,
        Self::Titan,
        Self::NotFound,
        Self::Trailer,
        Self::Surround,
        Self::Depth,
        Self::Detail,
        Self::Fan,
        Self::Lenticular,
        Self::Diptych,
        Self::MoonGate,
        Self::Hanging,
        Self::Aperture,
        Self::LayerCard,
        Self::Filmstrip,
        Self::Gaze,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Gallery => "gallery",
            Self::Titan => "titan",
            Self::NotFound => "not_found",
            Self::Trailer => "trailer",
            Self::Surround => "surround",
            Self::Depth => "depth",
            Self::Detail => "detail",
            Self::Fan => "fan",
            Self::Lenticular => "lenticular",
            Self::Diptych => "diptych",
            Self::MoonGate => "moon_gate",
            Self::Hanging => "hanging",
            Self::Aperture => "aperture",
            Self::LayerCard => "layer_card",
            Self::Filmstrip => "filmstrip",
            Self::Gaze => "gaze",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.key() == key)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Gallery => "序幕",
            Self::Titan => "巨幕",
            Self::NotFound => "404",
            Self::Trailer => "预告",
            Self::Surround => "环幕",
            Self::Depth => "景深",
            Self::Detail => "详情",
            Self::Fan => "扇面",
            Self::Lenticular => "百叶",
            Self::Diptych => "对开",
            Self::MoonGate => "月洞",
            Self::Hanging => "展墙",
            Self::Aperture => "焦距",
            Self::LayerCard => "叠影",
            Self::Filmstrip => "胶卷",
            Self::Gaze => "窥视",
        }
    }

    /// How many pictures one loop shows.
    pub fn slots(self) -> usize {
        match self {
            Self::Gallery => 6,
            Self::Titan => 4,
            Self::NotFound => 4,
            Self::Trailer => 4,
            Self::Surround => 6,
            Self::Depth => 5,
            Self::Detail => 6,
            Self::Fan => 8,
            Self::Lenticular => 3,
            Self::Diptych => 3,
            Self::MoonGate => 3,
            Self::Hanging => 3,
            Self::Aperture => 4,
            Self::LayerCard => 3,
            Self::Filmstrip => 4,
            Self::Gaze => 4,
        }
    }

    /// Whether the style prioritizes whole vertical posters over backdrops.
    pub fn wants_posters(self) -> bool {
        matches!(
            self,
            Self::Fan
                | Self::Lenticular
                | Self::Diptych
                | Self::MoonGate
                | Self::Hanging
                | Self::LayerCard
        )
    }
}

/// Text spec at 1080p (`catalog.py` `TypeSpec`).
#[derive(Debug, Clone, Copy)]
pub struct TypeSpec {
    pub main_cjk: Face,
    pub main_latin: Face,
    pub sub: Face,
    pub main_size: f32,
    pub sub_size: f32,
    pub main_tracking: f32,
    pub main_tracking_latin: f32,
    pub sub_tracking: f32,
    pub spacing: f32,
    pub line_height: f32,
    pub sub_upper: bool,
}

pub struct Ctx<'a> {
    pub w: u32,
    pub h: u32,
    pub fonts: &'a Fonts,
    pub pictures: &'a [Picture],
    pub title: &'a Title,
}

impl Ctx<'_> {
    pub fn s(&self) -> f32 {
        self.h as f32 / 1080.0
    }

    pub fn picture(&self, index: usize) -> &Picture {
        &self.pictures[index % self.pictures.len()]
    }

    pub fn has_sub(&self) -> bool {
        !self.title.sub.trim().is_empty()
    }

    /// Near-black ground with a hint of the artwork's colour.
    pub fn base_color(&self) -> Color {
        raster::mix(INK, crate::color::mean_color(self.picture(0).clean()), 0.04)
    }

    pub fn main_run(&self, spec: &TypeSpec, factor: f32) -> Run {
        let cjk = text::is_cjk(&self.title.main);
        Run {
            face: if cjk { spec.main_cjk } else { spec.main_latin },
            size: spec.main_size * self.s() * factor,
            tracking: if cjk {
                spec.main_tracking
            } else {
                spec.main_tracking_latin
            },
        }
    }

    pub fn sub_text(&self, spec: &TypeSpec) -> String {
        let sub = self.title.sub.trim();
        if spec.sub_upper {
            sub.to_uppercase()
        } else {
            sub.to_owned()
        }
    }

    pub fn sub_run(&self, spec: &TypeSpec) -> Run {
        Run {
            face: if text::is_cjk(&self.title.sub) {
                Face::CjkBold
            } else {
                spec.sub
            },
            size: spec.sub_size * self.s(),
            tracking: spec.sub_tracking,
        }
    }

    /// Main title fitted to `max_width`.
    pub fn main_paragraph(
        &self,
        spec: &TypeSpec,
        max_width: f32,
        factor: f32,
        align: Align,
    ) -> Paragraph {
        let (lines, run) = text::fit(
            self.fonts,
            self.main_run(spec, factor),
            self.title.main.trim(),
            max_width,
        );
        text::paragraph(
            self.fonts,
            run,
            &lines,
            spec.line_height,
            align,
            if align == Align::Center {
                max_width
            } else {
                0.0
            },
        )
    }

    pub fn sub_paragraph(&self, spec: &TypeSpec, max_width: f32, align: Align) -> Paragraph {
        let (lines, run) = text::fit(
            self.fonts,
            self.sub_run(spec),
            &self.sub_text(spec),
            max_width,
        );
        text::paragraph(
            self.fonts,
            run,
            &lines,
            1.2,
            align,
            if align == Align::Center {
                max_width
            } else {
                0.0
            },
        )
    }

    /// Soft text shadow parameters: (alpha, blur sigma, y offset).
    pub fn text_shadow(&self, alpha: f32) -> (f32, f32, f32) {
        (alpha, self.h as f32 * 0.012 / 2.0, self.h as f32 * 0.004)
    }
}

pub trait Style {
    fn frame(&self, phase: f32) -> RgbImage;
}

pub fn build(id: StyleId, ctx: &Ctx) -> Box<dyn Style> {
    match id {
        StyleId::Gallery => Box::new(gallery::Gallery::new(ctx)),
        StyleId::Titan => Box::new(covers::Titan::new(ctx)),
        StyleId::NotFound => Box::new(not_found::NotFound::new(ctx)),
        StyleId::Trailer => Box::new(covers::Trailer::new(ctx)),
        StyleId::Surround => Box::new(covers::Surround::new(ctx)),
        StyleId::Depth => Box::new(covers::Depth::new(ctx)),
        StyleId::Detail => Box::new(covers::Detail::new(ctx)),
        StyleId::Fan => Box::new(covers::Fan::new(ctx)),
        StyleId::Lenticular => Box::new(poster::Lenticular::new(ctx)),
        StyleId::Diptych => Box::new(diptych::Diptych::new(ctx)),
        StyleId::MoonGate => Box::new(poster::MoonGate::new(ctx)),
        StyleId::Hanging => Box::new(poster::Hanging::new(ctx)),
        StyleId::Aperture => Box::new(extra::Aperture::new(ctx)),
        StyleId::LayerCard => Box::new(extra::LayerCard::new(ctx)),
        StyleId::Filmstrip => Box::new(extra::Filmstrip::new(ctx)),
        StyleId::Gaze => Box::new(extra::Gaze::new(ctx)),
    }
}

// ---------------------------------------------------------------- timing

pub fn ease(v: f32) -> f32 {
    0.5 - 0.5 * (std::f32::consts::PI * raster::clamp01(v)).cos()
}

pub fn ease_in_out(v: f32) -> f32 {
    let v = raster::clamp01(v);
    if v < 0.5 {
        4.0 * v.powi(3)
    } else {
        1.0 - (-2.0 * v + 2.0).powi(3) / 2.0
    }
}

pub fn ease_out(v: f32) -> f32 {
    1.0 - (1.0 - raster::clamp01(v)).powi(3)
}

pub fn ease_back(v: f32, overshoot: f32) -> f32 {
    let x = raster::clamp01(v) - 1.0;
    1.0 + (overshoot + 1.0) * x.powi(3) + overshoot * x.powi(2)
}

pub fn alpha_of(layer: &RgbaImage) -> GrayImage {
    GrayImage::from_fn(layer.width(), layer.height(), |x, y| {
        Luma([layer.get_pixel(x, y)[3]])
    })
}

/// Splits the loop into `count` beats that hold, then transition:
/// (current, next, eased progress of the transition).
pub fn beats(phase: f32, count: usize, hold: f32, curve: fn(f32) -> f32) -> (usize, usize, f32) {
    let position = phase.rem_euclid(1.0) * count as f32;
    let current = (position as usize) % count;
    let local = position.fract();
    let progress = if local > hold {
        curve((local - hold) / (1.0 - hold))
    } else {
        0.0
    };
    (current, (current + 1) % count, progress)
}

// ---------------------------------------------------------------- title pieces

/// Layer of `para` in `color` with an optional soft shadow; `margin` pads every side.
pub fn text_layer(
    para: &Paragraph,
    color: Color,
    shadow: Option<(f32, f32, f32)>,
    margin: u32,
) -> RgbaImage {
    let mask = text::padded(&para.mask, margin);
    let mut layer = RgbaImage::new(mask.width(), mask.height());
    if let Some((alpha, sigma, dy)) = shadow {
        let blurred = raster::blur_gray(&mask, sigma.max(0.6));
        let shade = raster::colored(&blurred, [0, 0, 0], alpha);
        raster::over_rgba(&mut layer, &shade, 0, dy.round() as i32);
    }
    raster::over_rgba(&mut layer, &raster::colored(&mask, color, 1.0), 0, 0);
    layer
}

/// Sub-title in a thin outlined tag (`Cover.label`).
pub fn tag(ctx: &Ctx, spec: &TypeSpec, max_width: f32, color: Color) -> Option<RgbaImage> {
    if !ctx.has_sub() {
        return None;
    }
    let sub = ctx.sub_paragraph(spec, max_width, Align::Left);
    let size = spec.sub_size * ctx.s();
    let (pad_x, pad_y) = (size * 0.52, size * 0.36);
    let w = (sub.width + pad_x * 2.0).round() as u32;
    let h = (sub.ink_height + pad_y * 2.0).round() as u32;
    let radius = (h as f32 * 0.26).max(2.0);
    let ring = raster::rounded_border(w, h, radius, (3.0 * ctx.s()).max(1.0));
    let mut layer = raster::colored(&ring, color, 215.0 / 255.0);
    let pad = (size * 0.15).ceil();
    let text = raster::colored(&sub.mask, color, 1.0);
    raster::over_rgba(
        &mut layer,
        &text,
        (pad_x - pad).round() as i32,
        (pad_y - sub.ink_top).round() as i32,
    );
    Some(layer)
}

/// White rounded play key with a dark triangle (`play_chip`).
pub fn play_chip(height: u32) -> RgbaImage {
    let width = (height as f32 * 1.5).round() as u32;
    let body = raster::rounded_mask(width, height, height as f32 * 0.28);
    let mut layer = raster::colored(&body, GHOST_WHITE, 1.0);
    let (cx, cy, r) = (
        width as f32 * 0.51,
        height as f32 * 0.5,
        height as f32 * 0.2,
    );
    let tri = [
        (cx - r * 0.75, cy - r),
        (cx - r * 0.75, cy + r),
        (cx + r * 1.0, cy),
    ];
    let mask = triangle_mask(width, height, tri);
    raster::over_rgba(&mut layer, &raster::colored(&mask, [27, 27, 29], 1.0), 0, 0);
    layer
}

fn triangle_mask(w: u32, h: u32, t: [(f32, f32); 3]) -> GrayImage {
    let edge = |a: (f32, f32), b: (f32, f32), p: (f32, f32)| {
        (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
    };
    let area = edge(t[0], t[1], t[2]);
    GrayImage::from_fn(w, h, |x, y| {
        let mut hits = 0;
        for sy in 0..4 {
            for sx in 0..4 {
                let p = (
                    x as f32 + (sx as f32 + 0.5) / 4.0,
                    y as f32 + (sy as f32 + 0.5) / 4.0,
                );
                let (e0, e1, e2) = (
                    edge(t[1], t[2], p),
                    edge(t[2], t[0], p),
                    edge(t[0], t[1], p),
                );
                if e0 * area >= 0.0 && e1 * area >= 0.0 && e2 * area >= 0.0 {
                    hits += 1;
                }
            }
        }
        Luma([(hits * 255 / 16) as u8])
    })
}

/// Linear gradient across a mask from `left` to `right`.
pub fn gradient(mask: &GrayImage, left: Color, right: Color) -> RgbaImage {
    let w = mask.width().max(2) - 1;
    RgbaImage::from_fn(mask.width(), mask.height(), |x, y| {
        let c = raster::mix(left, right, x as f32 / w as f32);
        image::Rgba([c[0], c[1], c[2], mask.get_pixel(x, y)[0]])
    })
}

/// Fits a paragraph to `width`, shrinking until it is at most `height` tall.
pub fn bounded(f: impl Fn(f32) -> Paragraph, height: f32) -> Paragraph {
    let mut factor = 1.0;
    let mut p = f(factor);
    while p.ink_height > height && factor > 0.05 {
        factor *= 0.9;
        p = f(factor);
    }
    p
}

pub fn choose_poster_hues(ctx: &Ctx, count: usize) -> (Vec<f32>, Vec<f32>) {
    use crate::color::{self, hue_distance};
    const GAP: f32 = 50.0;
    let is_light = |hue: f32| (65.0..135.0).contains(&hue.rem_euclid(360.0));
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
