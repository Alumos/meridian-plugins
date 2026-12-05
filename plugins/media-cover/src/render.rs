//! Rendering a cover from pictures and a title, independent of the host.

use crate::encode;
use crate::styles::{self, Ctx, Picture, StyleId, Title};
use crate::text::Fonts;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    /// 1280×720 JPEG.
    Still,
    /// 384×216 looping GIF, 12 s at 10 fps.
    Animated,
}

pub const STILL_SIZE: (u32, u32) = (1280, 720);
pub const ANIMATED_SIZE: (u32, u32) = (384, 216);
const FPS: f32 = 10.0;
const SECONDS: f32 = 12.0;

impl Output {
    /// Width to read artwork at; posters need less than backdrops.
    pub fn source_width(self, poster: bool) -> u32 {
        match (self, poster) {
            (Self::Still, false) => 1280,
            (Self::Still, true) => 720,
            (Self::Animated, false) => 480,
            (Self::Animated, true) => 320,
        }
    }
}

/// The encoded cover and its MIME type.
pub fn render(
    fonts: &Fonts,
    pictures: &[Picture],
    title: &Title,
    style: StyleId,
    output: Output,
) -> Result<(Vec<u8>, &'static str), String> {
    if pictures.is_empty() {
        return Err("没有可用的海报或剧照".to_owned());
    }
    let (w, h) = match output {
        Output::Still => STILL_SIZE,
        Output::Animated => ANIMATED_SIZE,
    };
    let ctx = Ctx {
        w,
        h,
        fonts,
        pictures,
        title,
    };
    let cover = styles::build(style, &ctx);
    match output {
        Output::Still => Ok((encode::jpeg(&cover.frame(0.0), 90)?, "image/jpeg")),
        Output::Animated => Ok((
            encode::gif(cover.as_ref(), w, h, (FPS * SECONDS) as usize, FPS)?,
            "image/gif",
        )),
    }
}
