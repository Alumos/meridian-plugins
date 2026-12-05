//! Cover styles. Each style prepares its layers once, then renders any `phase`
//! (0..1, one loop of the animation); phase 0 is also the still cover.
//!
//! Compositions, timings and type specs follow wio-ki/MoviePilot-Plugins
//! `style/covers.py`, `style/poster_covers.py` and `style/catalog.py` (GPL-3.0).

mod diptych;
mod gallery;
mod not_found;

use image::{GrayImage, Luma, RgbImage, RgbaImage};

use crate::raster::{self, Color};
use crate::text::{self, Align, Face, Fonts, Paragraph, Run};

pub const GHOST_WHITE: Color = [248, 248, 255];
pub const SILVER: Color = [198, 203, 210];
pub const INK: Color = [15, 15, 17];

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
    NotFound,
    Diptych,
}

impl StyleId {
    pub const ALL: [Self; 3] = [Self::Gallery, Self::NotFound, Self::Diptych];

    pub fn key(self) -> &'static str {
        match self {
            Self::Gallery => "gallery",
            Self::NotFound => "not_found",
            Self::Diptych => "diptych",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.key() == key)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Gallery => "序幕",
            Self::NotFound => "404",
            Self::Diptych => "对开",
        }
    }

    /// How many pictures one loop shows.
    pub fn slots(self) -> usize {
        match self {
            Self::Gallery => 6,
            Self::NotFound => 4,
            Self::Diptych => 3,
        }
    }

    /// Whether the style shows whole vertical posters (else wide backdrops).
    pub fn wants_posters(self) -> bool {
        self == Self::Diptych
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
        StyleId::NotFound => Box::new(not_found::NotFound::new(ctx)),
        StyleId::Diptych => Box::new(diptych::Diptych::new(ctx)),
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
