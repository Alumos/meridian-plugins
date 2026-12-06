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

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    fn fonts() -> Fonts {
        Fonts::load(|path| {
            std::fs::read(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("assets")
                    .join(path),
            )
            .map_err(|err| err.to_string())
        })
        .unwrap()
    }

    fn pictures(count: usize) -> Vec<Picture> {
        (0..count)
            .map(|i| Picture {
                poster: Some(RgbImage::from_fn(91, 140, |x, y| {
                    Rgb([
                        (x * 2 + i as u32 * 23) as u8,
                        (y + i as u32 * 17) as u8,
                        170,
                    ])
                })),
                backdrop: Some(RgbImage::from_fn(224, 126, |x, y| {
                    Rgb([
                        (i * 47) as u8,
                        (x + y + i as u32 * 31) as u8,
                        (180 + x / 3) as u8,
                    ])
                })),
            })
            .collect()
    }

    #[test]
    fn renders_all_styles_with_sparse_and_full_artwork() {
        let fonts = fonts();
        let title = Title {
            main: "电影 Film".to_owned(),
            sub: "NOW SHOWING".to_owned(),
        };
        for count in [1, 6] {
            let pictures = pictures(count);
            let ctx = Ctx {
                w: ANIMATED_SIZE.0,
                h: ANIMATED_SIZE.1,
                fonts: &fonts,
                pictures: &pictures,
                title: &title,
            };
            for id in StyleId::ALL {
                let style = styles::build(id, &ctx);
                let first = style.frame(0.0);
                assert_eq!(first.dimensions(), ANIMATED_SIZE, "{}", id.key());
                let mut changes = false;
                for phase in [0.25, 0.5, 0.75, 0.98] {
                    let frame = style.frame(phase);
                    assert_eq!(frame.dimensions(), ANIMATED_SIZE, "{}", id.key());
                    changes |= frame != first;
                }
                if count > 1 {
                    assert!(changes, "{} does not animate", id.key());
                }
            }
        }
    }

    #[test]
    fn encodes_static_jpeg_and_looping_gif() {
        let fonts = fonts();
        let pictures = pictures(4);
        let title = Title {
            main: "专辑".to_owned(),
            sub: "COLLECTION".to_owned(),
        };
        let (jpeg, mime) =
            render(&fonts, &pictures, &title, StyleId::Titan, Output::Still).unwrap();
        assert_eq!(mime, "image/jpeg");
        assert!(jpeg.starts_with(&[0xff, 0xd8, 0xff]));
        assert_eq!(
            image::load_from_memory(&jpeg)
                .unwrap()
                .to_rgb8()
                .dimensions(),
            STILL_SIZE
        );
        let (gif, mime) = render(
            &fonts,
            &pictures,
            &title,
            StyleId::Aperture,
            Output::Animated,
        )
        .unwrap();
        assert_eq!(mime, "image/gif");
        assert!(gif.starts_with(b"GIF89a"));
        let mut decoder = gif::DecodeOptions::new().read_info(gif.as_slice()).unwrap();
        assert_eq!(
            (u32::from(decoder.width()), u32::from(decoder.height())),
            ANIMATED_SIZE
        );
        assert!(decoder.read_next_frame().unwrap().is_some());
        assert!(decoder.read_next_frame().unwrap().is_some());
    }

    #[test]
    fn schema_style_values_match_the_catalog_including_legacy_keys() {
        let schema: serde_json::Value =
            serde_json::from_str(include_str!("../ui/schema.json")).unwrap();
        let values: Vec<_> = schema["sections"][0]["fields"][0]["options"]
            .as_array()
            .unwrap()
            .iter()
            .map(|option| option["value"].as_str().unwrap())
            .collect();
        assert_eq!(
            values,
            std::iter::once("rotate")
                .chain(StyleId::ALL.map(StyleId::key))
                .collect::<Vec<_>>()
        );
        for (value, expected) in [
            ("gallery", Some(StyleId::Gallery)),
            ("not_found", Some(StyleId::NotFound)),
            ("diptych", Some(StyleId::Diptych)),
            ("rotate", None),
        ] {
            let settings = crate::settings::Settings::parse(&format!("{{\"style\":\"{value}\"}}"));
            assert_eq!(settings.style, expected);
        }
    }
}
