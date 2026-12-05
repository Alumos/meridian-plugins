//! Plugin template: a `task` that Meridian's workflows can run on a schedule, plus
//! two settings-page actions. Shows the host imports most plugins need: settings
//! (`host-config`), logging (`host-log`) and outbound HTTP (`host-http`).

wit_bindgen::generate!({
    world: "task-ui-plugin",
    path: "../wit",
});

use exports::meridian::plugin::task::Guest as Task;
use exports::meridian::plugin::ui_actions::Guest as UiActions;
use meridian::plugin::host_config::get_config;
use meridian::plugin::host_http::{HttpRequest, send};
use meridian::plugin::host_log::log;
use meridian::plugin::types::PluginError;
use serde_json::Value;

struct Template;

fn err(code: &str, message: impl Into<String>) -> PluginError {
    PluginError {
        code: code.to_owned(),
        message: message.into(),
        retryable: false,
    }
}

/// A string setting, trimmed; empty counts as unset.
fn setting(key: &str) -> Option<String> {
    let config: Value = serde_json::from_str(&get_config()).unwrap_or_default();
    config
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn ping() -> Result<String, PluginError> {
    let url = setting("ping_url").ok_or_else(|| err("NOT_CONFIGURED", "请先填写检测地址"))?;
    let resp = send(&HttpRequest {
        method: "GET".to_owned(),
        url,
        headers: Vec::new(),
        body: None,
        timeout_ms: Some(10_000),
    })?;
    Ok(format!("地址可访问，状态码 {}", resp.status))
}

impl UiActions for Template {
    fn handle_action(action_id: String, _payload_json: String) -> Result<String, PluginError> {
        match action_id.as_str() {
            "hello" => Ok(setting("greeting").unwrap_or_else(|| "你好".to_owned())),
            "ping" => ping(),
            other => Err(err("UNKNOWN_ACTION", format!("不支持的操作：{other}"))),
        }
    }
}

impl Task for Template {
    fn run_scheduled(trigger_kind: String) -> Result<String, PluginError> {
        log("info", &format!("示例插件被触发：{trigger_kind}"));
        if setting("ping_url").is_some() {
            ping()
        } else {
            Ok("没有配置检测地址，跳过".to_owned())
        }
    }
}

export!(Template);
