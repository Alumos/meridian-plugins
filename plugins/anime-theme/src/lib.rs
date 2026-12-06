//! Minimal Rust/WASM example of Meridian's declarative theme capability.

pub mod theme;

#[cfg(target_arch = "wasm32")]
mod component {
    wit_bindgen::generate!({ world: "theme-plugin", path: "../../wit" });

    use exports::meridian::plugin::{theme::Guest as Theme, ui_actions::Guest as Actions};
    use meridian::plugin::{host_config, host_kv, types::PluginError};

    const WALLPAPER_SEED: &str = "wallpaper_seed";
    struct Plugin;

    fn seed() -> Result<u64, PluginError> {
        Ok(host_kv::get(WALLPAPER_SEED)?
            .as_deref()
            .and_then(|bytes| bytes.try_into().ok())
            .map(u64::from_le_bytes)
            .unwrap_or_default())
    }

    impl Theme for Plugin {
        fn resolve_theme(_mode: String) -> Result<String, PluginError> {
            Ok(super::theme::resolve(&host_config::get_config(), seed()?).to_string())
        }
    }

    impl Actions for Plugin {
        fn handle_action(action: String, _payload: String) -> Result<String, PluginError> {
            if action != "refresh_wallpaper" {
                return Err(PluginError {
                    code: "UNKNOWN_ACTION".into(),
                    message: "不支持的主题操作".into(),
                    retryable: false,
                });
            }
            host_kv::set(WALLPAPER_SEED, &seed()?.wrapping_add(1).to_le_bytes())?;
            Ok("已请求换一张壁纸".into())
        }
    }

    export!(Plugin);
}
