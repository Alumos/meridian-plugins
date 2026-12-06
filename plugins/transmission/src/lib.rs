#[cfg(any(test, target_arch = "wasm32"))]
mod rpc;

#[cfg(target_arch = "wasm32")]
mod guest {
    wit_bindgen::generate!({ world: "downloader-plugin", path: "../../wit" });

    use super::rpc;
    use exports::meridian::plugin::{
        downloader::Guest as Downloader, ui_actions::Guest as Actions,
    };
    use meridian::plugin::{
        host_config, host_http, host_kv, host_secrets,
        types::{HttpRequest, PluginError},
    };
    use serde_json::{Value, json};

    struct Transmission;

    fn fail(message: &str) -> PluginError {
        PluginError {
            code: "TRANSMISSION_RPC".into(),
            message: message.into(),
            retryable: false,
        }
    }

    fn setting<'a>(cfg: &'a Value, key: &str) -> &'a str {
        cfg.get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
    }

    fn call(cfg: &Value, method: &str, arguments: Value) -> Result<Value, PluginError> {
        let url = rpc::rpc_url(setting(cfg, "base_url"))
            .ok_or_else(|| fail("请填写有效的 Transmission 地址"))?;
        let mut headers = vec![("Content-Type".into(), "application/json".into())];
        let user = setting(cfg, "username");
        if !user.is_empty() {
            let password = host_secrets::get_secret("password")?.unwrap_or_default();
            headers.push(("Authorization".into(), rpc::basic_auth(user, &password)));
        }
        let body = serde_json::to_vec(&json!({"method":method, "arguments":arguments}))
            .map_err(|_| fail("无法构建 RPC 请求"))?;
        let key = format!("session:{url}");
        let mut session = host_kv::get(&key)
            .ok()
            .flatten()
            .and_then(|bytes| String::from_utf8(bytes).ok());
        let mut response = None;
        for _ in 0..2 {
            let mut request_headers = headers.clone();
            if let Some(id) = &session {
                request_headers.push(("X-Transmission-Session-Id".into(), id.clone()));
            }
            let reply = host_http::send(&HttpRequest {
                method: "POST".into(),
                url: url.clone(),
                headers: request_headers,
                body: Some(body.clone()),
                timeout_ms: Some(10_000),
            })?;
            if reply.status != 409 {
                response = Some(reply);
                break;
            }
            let id =
                rpc::session_header(&reply.headers).ok_or_else(|| fail("RPC 没有返回会话标识"))?;
            let _ = host_kv::set(&key, id.as_bytes());
            session = Some(id.to_owned());
        }
        let response = response.ok_or_else(|| fail("Transmission 会话未能建立"))?;
        if matches!(response.status, 401 | 403) {
            return Err(fail("Transmission 拒绝访问，请检查凭据和 RPC 设置"));
        }
        if response.status != 200 {
            return Err(fail("Transmission RPC 暂不可用"));
        }
        let data: Value = serde_json::from_slice(&response.body)
            .map_err(|_| fail("Transmission 的响应不是有效 JSON"))?;
        if data.get("result").and_then(Value::as_str) != Some("success") {
            return Err(fail("Transmission 拒绝执行 RPC 请求，请查看下载器日志"));
        }
        Ok(data.get("arguments").cloned().unwrap_or_else(|| json!({})))
    }

    impl Downloader for Transmission {
        fn submit_task(
            link: String,
            save_subpath: String,
            _tag: String,
        ) -> Result<String, PluginError> {
            if !link.starts_with("magnet:?") {
                return Err(fail("Transmission 插件只接收磁力链接"));
            }
            let cfg = serde_json::from_str::<Value>(&host_config::get_config()).unwrap_or_default();
            let path = rpc::download_path(setting(&cfg, "save_dir"), &save_subpath)
                .ok_or_else(|| fail("请设置 Transmission 下载目录，子目录不能越界"))?;
            let mut args = json!({"filename":link, "paused":cfg.get("paused").and_then(Value::as_bool).unwrap_or(false)});
            if !path.is_empty() {
                args["download-dir"] = Value::String(path);
            }
            rpc::added_id(&call(&cfg, "torrent-add", args)?)
                .ok_or_else(|| fail("Transmission 未返回任务标识"))
        }

        fn query_status(id: String) -> Result<String, PluginError> {
            let id = if id.len() == 40 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
                Value::String(id)
            } else {
                json!(
                    id.parse::<u64>()
                        .map_err(|_| fail("Transmission 任务标识无效"))?
                )
            };
            let cfg = serde_json::from_str::<Value>(&host_config::get_config()).unwrap_or_default();
            let result = call(
                &cfg,
                "torrent-get",
                json!({"ids":[id], "fields":["status","percentDone","error","name","downloadDir"]}),
            )?;
            Ok(rpc::normalized_status(&result).to_string())
        }
    }

    impl Actions for Transmission {
        fn handle_action(action: String, _payload: String) -> Result<String, PluginError> {
            if action != "test" {
                return Err(fail("未知操作"));
            }
            let cfg = serde_json::from_str::<Value>(&host_config::get_config()).unwrap_or_default();
            call(&cfg, "session-get", json!({}))?;
            Ok("Transmission 连接正常".into())
        }
    }

    export!(Transmission);
}
