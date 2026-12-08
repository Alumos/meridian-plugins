//! AI subtitle translation (`org.meridian.subtitle-translate`).
//!
//! Meridian's subtitle fill hands this plugin batches of cue texts. Traditional Chinese is
//! converted locally with OpenCC; any other language goes to an OpenAI-compatible chat
//! completions API the user configures. Everything else (reading subtitle files, timing,
//! styling, saving) stays in Meridian.

pub mod chat;
pub mod convert;

#[cfg(target_arch = "wasm32")]
mod component {
    wit_bindgen::generate!({ world: "subtitle-translate-plugin", path: "../../wit" });

    use exports::meridian::plugin::subtitle_translate::{Guest as Translate, SubtitleLines};
    use exports::meridian::plugin::ui_actions::Guest as Actions;
    use meridian::plugin::host_config::get_config;
    use meridian::plugin::host_http::{HttpRequest, send};
    use meridian::plugin::host_log::log;
    use meridian::plugin::host_secrets::get_secret;
    use meridian::plugin::types::PluginError;
    use serde_json::Value;

    use crate::chat::{self, Settings};
    use crate::convert;

    struct Plugin;

    fn err(code: &str, message: impl Into<String>, retryable: bool) -> PluginError {
        PluginError {
            code: code.to_owned(),
            message: message.into(),
            retryable,
        }
    }

    struct Config {
        url: String,
        api_key: String,
        settings: Settings,
        bilingual: bool,
    }

    fn config() -> Result<Config, PluginError> {
        let cfg: Value = serde_json::from_str(&get_config()).unwrap_or_default();
        let text = |key: &str| {
            cfg.get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        let base = text("base_url")
            .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
            .ok_or_else(|| err("NOT_CONFIGURED", "请先在插件设置里填写接口地址", false))?;
        let model = text("model")
            .ok_or_else(|| err("NOT_CONFIGURED", "请先在插件设置里填写模型", false))?;
        let api_key = get_secret("api_key")?
            .filter(|k| !k.trim().is_empty())
            .ok_or_else(|| err("NOT_CONFIGURED", "请先在插件设置里填写 API Key", false))?;
        Ok(Config {
            url: chat::completions_url(&base),
            api_key,
            settings: Settings {
                model,
                reasoning_effort: text("reasoning_effort"),
                extra_prompt: text("extra_prompt"),
            },
            bilingual: cfg
                .get("bilingual")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }

    fn complete(
        config: &Config,
        body: &Value,
        expected: usize,
    ) -> Result<Vec<String>, PluginError> {
        let resp = send(&HttpRequest {
            method: "POST".to_owned(),
            url: config.url.clone(),
            headers: vec![
                ("Content-Type".to_owned(), "application/json".to_owned()),
                (
                    "Authorization".to_owned(),
                    format!("Bearer {}", config.api_key),
                ),
            ],
            body: Some(body.to_string().into_bytes()),
            timeout_ms: Some(90_000),
        })?;
        if !(200..300).contains(&resp.status) {
            let detail = chat::api_error_message(&resp.body)
                .map(|m| format!("：{m}"))
                .unwrap_or_default();
            let (code, text, retryable) = match resp.status {
                401 | 403 => ("UNAUTHORIZED", "API Key 无效或没有权限", false),
                404 => ("NOT_FOUND", "接口地址或模型不存在", false),
                429 => ("RATE_LIMITED", "请求过于频繁", true),
                s if s >= 500 => ("UPSTREAM", "模型服务暂时不可用", true),
                _ => ("HTTP_STATUS", "模型接口返回错误", false),
            };
            return Err(err(
                code,
                format!("{text}（HTTP {}）{detail}", resp.status),
                retryable,
            ));
        }
        chat::parse_reply(&resp.body, expected).map_err(|e| err("BAD_REPLY", e.to_string(), true))
    }

    fn translate(batch: &SubtitleLines) -> Result<Vec<String>, PluginError> {
        let config = config()?;
        let body = chat::request_body(
            &config.settings,
            &batch.source_language,
            &batch.context_json,
            &batch.preceding,
            &batch.lines,
        );
        let expected = batch.lines.len();
        // A model that miscounts once usually gets it right when asked again.
        let lines = match complete(&config, &body, expected) {
            Err(e) if e.code == "BAD_REPLY" => {
                log("warn", &format!("{}，重新请求一次", e.message));
                complete(&config, &body, expected)?
            }
            other => other?,
        };
        Ok(if config.bilingual {
            lines
                .iter()
                .zip(&batch.lines)
                .map(|(t, o)| chat::bilingual(t, o))
                .collect()
        } else {
            lines
        })
    }

    impl Translate for Plugin {
        fn translate_lines(batch: SubtitleLines) -> Result<Vec<String>, PluginError> {
            if batch.lines.is_empty() {
                return Ok(Vec::new());
            }
            if batch.source_language.starts_with("zh") {
                return convert::to_simplified(&batch.lines)
                    .map_err(|e| err("CONVERT_FAILED", e, false));
            }
            translate(&batch)
        }
    }

    impl Actions for Plugin {
        fn handle_action(action_id: String, _payload: String) -> Result<String, PluginError> {
            match action_id.as_str() {
                "test" => {
                    let sample = SubtitleLines {
                        source_language: "en".to_owned(),
                        context_json: "{}".to_owned(),
                        preceding: Vec::new(),
                        lines: vec!["I'll be back.".to_owned()],
                    };
                    let line = translate(&sample)?.join(" / ");
                    Ok(format!("配置可用：I'll be back. → {line}"))
                }
                other => Err(err(
                    "UNKNOWN_ACTION",
                    format!("不支持的操作：{other}"),
                    false,
                )),
            }
        }
    }

    export!(Plugin);
}
