//! Theme documents are plain data. The host owns CSS and network requests.

use serde::Deserialize;
use serde_json::{Value, json};

const DEFAULT_WALLPAPER: &str = "https://www.loliapi.com/acg/";

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Palette {
    #[default]
    Sakura,
    Sky,
    Twilight,
}

#[derive(Deserialize)]
#[serde(default)]
struct Settings {
    palette: Palette,
    button_style: String,
    glass_blur: f64,
    wallpaper_enabled: bool,
    wallpaper_url: String,
    wallpaper_opacity: f64,
    wallpaper_blur: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            palette: Palette::Sakura,
            button_style: "anime".into(),
            glass_blur: 24.0,
            wallpaper_enabled: true,
            wallpaper_url: String::new(),
            wallpaper_opacity: 38.0,
            wallpaper_blur: 2.0,
        }
    }
}

struct Tints {
    canvas: &'static str,
    accent: &'static str,
    secondary: &'static str,
    glass: &'static str,
    popover: &'static str,
    gradient: &'static str,
    ink: [&'static str; 3],
}

fn tints(palette: &Palette) -> (Tints, Tints) {
    let light_ink = ["#291d35", "#503d60", "#64546f"];
    let dark_ink = ["#fff5fa", "#dfcde8", "#b4a1c2"];
    match palette {
        Palette::Sakura => (
            Tints {
                canvas: "#faeef8",
                accent: "#9e2e63",
                secondary: "#8ac9fa",
                glass: "rgba(255, 248, 252, 0.73)",
                popover: "#fff5fb",
                gradient: "linear-gradient(135deg, #a53065, #5358a3)",
                ink: light_ink,
            },
            Tints {
                canvas: "#181123",
                accent: "#ff8cc5",
                secondary: "#9b9af5",
                glass: "rgba(28, 21, 46, 0.74)",
                popover: "#30213c",
                gradient: "linear-gradient(135deg, #a43874, #5e49ae)",
                ink: dark_ink,
            },
        ),
        Palette::Sky => (
            Tints {
                canvas: "#edf9fd",
                accent: "#125788",
                secondary: "#7bdbc7",
                glass: "rgba(240, 253, 255, 0.74)",
                popover: "#edfdff",
                gradient: "linear-gradient(135deg, #116793, #16675b)",
                ink: light_ink,
            },
            Tints {
                canvas: "#101e30",
                accent: "#80d7ff",
                secondary: "#77dbc4",
                glass: "rgba(17, 35, 55, 0.76)",
                popover: "#1f3855",
                gradient: "linear-gradient(135deg, #285f9a, #17685e)",
                ink: dark_ink,
            },
        ),
        Palette::Twilight => (
            Tints {
                canvas: "#fff0e9",
                accent: "#9a354f",
                secondary: "#bda0ee",
                glass: "rgba(255, 249, 240, 0.75)",
                popover: "#fff3ec",
                gradient: "linear-gradient(135deg, #a84245, #6c428e)",
                ink: light_ink,
            },
            Tints {
                canvas: "#211629",
                accent: "#ffadac",
                secondary: "#c099f5",
                glass: "rgba(41, 25, 49, 0.76)",
                popover: "#432b4e",
                gradient: "linear-gradient(135deg, #a14656, #75449d)",
                ink: dark_ink,
            },
        ),
    }
}

fn tokens(t: Tints, dark: bool) -> Value {
    let (line, stronger, subtle) = if dark {
        ("#ffffff24", "#ffffff48", "#ffffff16")
    } else {
        ("#45254825", "#4525484a", "#45254812")
    };
    json!({
        "--mrd-bg-canvas": t.canvas, "--mrd-bg-elevated": t.popover, "--mrd-bg-popover": t.popover,
        "--mrd-bg-surface": t.glass, "--mrd-bg-glass": t.glass, "--mrd-bg-subtle": subtle,
        "--mrd-border-subtle": line, "--mrd-border-strong": stronger, "--mrd-border-glass-highlight": "#ffffff60",
        "--mrd-text-primary": t.ink[0], "--mrd-text-secondary": t.ink[1], "--mrd-text-tertiary": t.ink[2],
        "--mrd-accent": t.accent, "--mrd-accent-hover": t.accent, "--mrd-accent-soft": format!("{}24", t.accent),
        "--mrd-glow-1": format!("{}45", t.accent), "--mrd-glow-2": format!("{}55", t.secondary),
        "--mrd-btn-gradient": t.gradient, "--mrd-btn-border": format!("{}70", t.secondary),
        "--mrd-btn-shadow": "0 5px 15px #6448854d, inset 0 1px 0 #ffffff6b",
    })
}

fn wallpaper_url(custom: &str, seed: u64) -> String {
    let url = custom.trim();
    let url = if url.is_empty() {
        DEFAULT_WALLPAPER
    } else {
        url
    };
    if seed == 0 {
        return url.to_owned();
    }
    let (base, fragment) = url.split_once('#').unwrap_or((url, ""));
    let sep = if base.contains('?') { '&' } else { '?' };
    let revised = format!("{base}{sep}t={seed}");
    if fragment.is_empty() {
        revised
    } else {
        format!("{revised}#{fragment}")
    }
}

/// Build both palettes so changing the browser's light/dark choice needs no WASM call.
pub fn resolve(config: &str, seed: u64) -> Value {
    let cfg: Settings = serde_json::from_str(config).unwrap_or_default();
    let (light, dark) = tints(&cfg.palette);
    let blur = cfg.glass_blur.clamp(0.0, 48.0);
    json!({
        "button_style": if cfg.button_style == "default" { "default" } else { "anime" },
        "light_tokens": tokens(light, false),
        "dark_tokens": tokens(dark, true),
        "glass": { "blur_px": blur, "saturate_pct": 180, "surface_blur_px": (blur * 0.66).min(36.0) },
        "wallpaper": cfg.wallpaper_enabled.then(|| json!({
            "url": wallpaper_url(&cfg.wallpaper_url, seed),
            "opacity": cfg.wallpaper_opacity.clamp(10.0, 90.0) / 100.0,
            "blur_px": cfg.wallpaper_blur.clamp(0.0, 24.0),
            "overlay_light": "rgba(255, 237, 248, 0.20)",
            "overlay_dark": "rgba(16, 13, 26, 0.30)",
            "position": "center",
        })),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_schema_for_each_palette() {
        let schema: Value = serde_json::from_str(include_str!("../ui/schema.json")).unwrap();
        let options = schema["sections"][0]["fields"][0]["options"]
            .as_array()
            .unwrap();
        let accents: Vec<_> = options
            .iter()
            .map(|opt| {
                let spec = resolve(&json!({"palette": opt["value"]}).to_string(), 0);
                assert_ne!(
                    spec["light_tokens"]["--mrd-accent"],
                    spec["dark_tokens"]["--mrd-accent"]
                );
                spec["light_tokens"]["--mrd-accent"].clone()
            })
            .collect();
        assert_eq!(accents, ["#9e2e63", "#125788", "#9a354f"]);
    }

    #[test]
    fn defaults_and_refresh() {
        assert_eq!(resolve("{}", 0)["wallpaper"]["url"], DEFAULT_WALLPAPER);
        assert_eq!(
            resolve("{}", 7)["wallpaper"]["url"],
            "https://www.loliapi.com/acg/?t=7"
        );
        assert_eq!(
            wallpaper_url(" https://example.com/img?mode=a#top ", 3),
            "https://example.com/img?mode=a&t=3#top"
        );
    }

    #[test]
    fn permits_turning_off_wallpaper_and_styling() {
        let spec = resolve(
            r#"{"wallpaper_enabled":false,"button_style":"default","glass_blur":100}"#,
            9,
        );
        assert!(spec["wallpaper"].is_null());
        assert_eq!(spec["button_style"], "default");
        assert_eq!(spec["glass"]["blur_px"].as_f64(), Some(48.0));
    }
}
