//! Renders every style from a folder of local artwork, for looking at the result.
//!
//! cargo run --release -p meridian-plugin-media-cover --example preview -- <images> <out> [title] [sub]
//!
//! Images taller than wide count as posters, the rest as backdrops.

use std::path::Path;
use std::time::Instant;

use meridian_plugin_media_cover::render::{self, Output};
use meridian_plugin_media_cover::styles::{Picture, StyleId, Title};
use meridian_plugin_media_cover::text::Fonts;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (images, out) = match args.as_slice() {
        [images, out, ..] => (Path::new(images), Path::new(out)),
        _ => panic!("usage: preview <images> <out> [title] [sub]"),
    };
    let title = Title {
        main: args.get(2).cloned().unwrap_or_else(|| "电影".to_owned()),
        sub: args.get(3).cloned().unwrap_or_else(|| "MOVIES".to_owned()),
    };
    std::fs::create_dir_all(out).unwrap();
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let fonts = Fonts::load(|p| std::fs::read(assets.join(p)).map_err(|e| e.to_string())).unwrap();

    let mut files: Vec<_> = walk(images);
    files.sort();
    let (mut posters, mut backdrops) = (Vec::new(), Vec::new());
    for file in files {
        let Ok(img) = image::open(&file) else {
            continue;
        };
        let img = img.to_rgb8();
        if img.height() > img.width() {
            posters.push(img)
        } else {
            backdrops.push(img)
        }
    }
    println!("{} posters, {} backdrops", posters.len(), backdrops.len());

    for output in [Output::Still, Output::Animated] {
        for style in StyleId::ALL {
            let shrink = |img: &image::RgbImage, poster| {
                let w = output.source_width(poster);
                let h = (img.height() as f32 * w as f32 / img.width() as f32).round() as u32;
                image::imageops::resize(img, w, h.max(1), image::imageops::FilterType::Triangle)
            };
            let pictures: Vec<Picture> = (0..style.slots())
                .map(|i| Picture {
                    poster: posters.get(i).map(|p| shrink(p, true)),
                    backdrop: backdrops.get(i).map(|b| shrink(b, false)),
                })
                .collect();
            let start = Instant::now();
            let (bytes, mime) = render::render(&fonts, &pictures, &title, style, output).unwrap();
            let ext = if mime == "image/gif" { "gif" } else { "jpg" };
            let path = out.join(format!("{}.{ext}", style.key()));
            std::fs::write(&path, &bytes).unwrap();
            println!(
                "{:<28} {:>6} KiB  {:?}",
                path.display(),
                bytes.len() / 1024,
                start.elapsed()
            );
        }
    }
}

fn walk(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(walk(&path));
        } else {
            out.push(path);
        }
    }
    out
}
