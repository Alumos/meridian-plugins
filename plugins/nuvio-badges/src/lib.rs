//! Nuvio media badges plugin (`org.meridian.nuvio-badges`).

pub mod parser;
pub mod presets;

#[cfg(target_arch = "wasm32")]
mod component {
    wit_bindgen::generate!({ world: "media-badges-plugin", path: "../../wit" });

    use exports::meridian::plugin::{
        media_badges::Guest as MediaBadges, ui_actions::Guest as Actions,
    };
    use meridian::plugin::{
        host_config,
        host_http::{self, HttpRequest},
        host_kv,
        types::PluginError,
    };
    use serde_json::Value;

    use crate::parser::{ParsedBadgePack, build_spec_json, parse_nuvio_pack};
    use crate::presets::find_preset;

    struct Plugin;

    fn err(code: &str, message: impl Into<String>, retryable: bool) -> PluginError {
        PluginError {
            code: code.to_owned(),
            message: message.into(),
            retryable,
        }
    }

    fn resolve_target(cfg: &Value) -> Result<(String, String), PluginError> {
        let preset_id = cfg
            .get("pack_preset")
            .and_then(Value::as_str)
            .unwrap_or("xperience_prism");
        if preset_id == "custom" {
            let url = cfg
                .get("custom_pack_url")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default();
            if !url.starts_with("https://") {
                return Err(err(
                    "INVALID_URL",
                    "请先填写以 https:// 开头的自定义 Nuvio 徽章包 JSON 地址",
                    false,
                ));
            }
            return Ok(("自定义徽章包".to_owned(), url.to_owned()));
        }
        let preset = find_preset(preset_id).unwrap_or(&crate::presets::PRESETS[0]);
        Ok((preset.display_name.to_owned(), preset.url.to_owned()))
    }

    fn kv_key(url: &str) -> String {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in url.as_bytes() {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        format!("pack:{h:016x}")
    }

    fn fetch_and_cache(url: &str) -> Result<ParsedBadgePack, PluginError> {
        let resp = host_http::send(&HttpRequest {
            method: "GET".to_owned(),
            url: url.to_owned(),
            headers: vec![("Accept".to_owned(), "application/json".to_owned())],
            body: None,
            timeout_ms: Some(12_000),
        })?;
        if resp.status < 200 || resp.status >= 300 {
            return Err(err(
                "HTTP_STATUS",
                format!("拉取 Nuvio 徽章包失败（HTTP {}）", resp.status),
                resp.status >= 500 || resp.status == 429,
            ));
        }
        let text = std::str::from_utf8(&resp.body)
            .map_err(|_| err("INVALID_UTF8", "徽章包内容不是有效的 UTF-8 JSON", false))?;
        let parsed = parse_nuvio_pack(text).map_err(|msg| err("INVALID_PACK", msg, false))?;
        if let Ok(encoded) = serde_json::to_vec(&parsed)
            && encoded.len() <= 60 * 1024
        {
            let _ = host_kv::set(&kv_key(url), &encoded);
        }
        Ok(parsed)
    }

    fn load_pack(url: &str, force_refresh: bool) -> Result<ParsedBadgePack, PluginError> {
        let key = kv_key(url);
        if !force_refresh
            && let Some(bytes) = host_kv::get(&key)?
            && let Ok(parsed) = serde_json::from_slice::<ParsedBadgePack>(&bytes)
        {
            return Ok(parsed);
        }
        fetch_and_cache(url)
    }

    impl MediaBadges for Plugin {
        fn resolve_badges() -> Result<String, PluginError> {
            let raw_cfg = host_config::get_config();
            let cfg: Value = serde_json::from_str(&raw_cfg).unwrap_or(Value::Null);
            let (pack_name, url) = resolve_target(&cfg)?;
            let pack = load_pack(&url, false)?;
            Ok(build_spec_json(&pack_name, &cfg, &pack))
        }
    }

    impl Actions for Plugin {
        fn handle_action(action_id: String, _payload_json: String) -> Result<String, PluginError> {
            if action_id != "refresh_pack" {
                return Err(err("UNKNOWN_ACTION", "不支持的操作", false));
            }
            let raw_cfg = host_config::get_config();
            let cfg: Value = serde_json::from_str(&raw_cfg).unwrap_or(Value::Null);
            let (pack_name, url) = resolve_target(&cfg)?;
            let pack = load_pack(&url, true)?;
            Ok(format!(
                "已刷新「{pack_name}」，匹配 {} 个规格徽章（{} 个带图标，原始 {} 条规则）",
                pack.badges.len(),
                pack.raster_count,
                pack.total_filters
            ))
        }
    }

    export!(Plugin);
}
