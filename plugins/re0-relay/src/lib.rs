//! "RE0 临时通道": finds 115 shares and magnets of a title on RE0 by TMDb ID through the RE0
//! relay run by the ETKvNext author, and unlocks the chosen one with the connected RE0 account.
//!
//! The relay holds the approved RE0 OpenAPI app and the user's RE0 tokens. The plugin registers
//! one relay instance (its id and secret stay in the vault), asks the relay for the RE0
//! authorization page, and from then on calls RE0 through the relay as that instance. Releases
//! carry no link: `resolve` unlocks them, so only an explicit pick ever spends points.

#[cfg(any(test, target_arch = "wasm32"))]
mod relay;

#[cfg(target_arch = "wasm32")]
mod guest {
    wit_bindgen::generate!({ world: "search-plugin", path: "../../wit" });

    use exports::meridian::plugin::{search::Guest as Search, ui_actions::Guest as Actions};
    use meridian::plugin::{
        host_config, host_http, host_secrets,
        types::{HttpRequest, MediaKind, PluginError, SearchCandidate, SearchQuery},
    };
    use serde_json::{Value, json};

    use super::relay::{self, Fail, Reply};

    const TIMEOUT_MS: u32 = 15_000;
    const UNLOCK_TIMEOUT_MS: u32 = 60_000;
    const NOT_CONNECTED: &str = "请先点「打开授权页」完成 RE0 授权";

    struct Re0Relay;

    impl From<Fail> for PluginError {
        fn from(f: Fail) -> Self {
            PluginError {
                code: f.code,
                message: f.message,
                retryable: f.retryable,
            }
        }
    }

    fn err(code: &str, message: &str) -> PluginError {
        relay::fail(code, message, false).into()
    }

    fn base() -> Result<String, PluginError> {
        let cfg: Value = serde_json::from_str(&host_config::get_config()).unwrap_or_default();
        Ok(relay::relay_base(
            cfg.get("relay_url").and_then(Value::as_str),
        )?)
    }

    fn secret(name: &str) -> Result<Option<String>, PluginError> {
        Ok(host_secrets::get_secret(name)?
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty()))
    }

    /// Stored relay instance credentials, if this plugin has registered one.
    fn instance() -> Result<Option<(String, String)>, PluginError> {
        Ok(secret("instance_id")?.zip(secret("instance_secret")?))
    }

    fn forget_instance() -> Result<(), PluginError> {
        host_secrets::set_secret("instance_id", None)?;
        host_secrets::set_secret("instance_secret", None)?;
        Ok(())
    }

    fn send(
        method: &str,
        path: &str,
        body: Option<&Value>,
        auth: Option<&(String, String)>,
        timeout_ms: u32,
    ) -> Result<Reply, PluginError> {
        let mut headers = vec![("accept".to_owned(), "application/json".to_owned())];
        if body.is_some() {
            headers.push(("content-type".to_owned(), "application/json".to_owned()));
        }
        if let Some((id, secret)) = auth {
            headers.push(("x-etk-instance-id".to_owned(), id.clone()));
            headers.push(("x-etk-instance-secret".to_owned(), secret.clone()));
        }
        let resp = host_http::send(&HttpRequest {
            method: method.to_owned(),
            url: format!("{}{path}", base()?),
            headers,
            body: body.map(|b| b.to_string().into_bytes()),
            timeout_ms: Some(timeout_ms),
        })?;
        let retry_after = resp
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("retry-after"))
            .and_then(|(_, v)| v.trim().parse().ok());
        Ok(Reply {
            status: resp.status,
            retry_after,
            body: serde_json::from_slice(&resp.body).unwrap_or(Value::Null),
        })
    }

    /// Registers a fresh relay instance and keeps its credentials in the vault.
    fn register() -> Result<(String, String), PluginError> {
        let r = send("POST", "/api/etk/register", None, None, TIMEOUT_MS)?;
        if !r.ok() {
            return Err(relay::failure(&r).into());
        }
        let data = r.data();
        let field = |k: &str| {
            data.get(k)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        let (Some(id), Some(secret)) = (field("instance_id"), field("instance_secret")) else {
            return Err(err("BAD_RESPONSE", "中转服务没有返回实例凭据"));
        };
        host_secrets::set_secret("instance_id", Some(&id))?;
        host_secrets::set_secret("instance_secret", Some(&secret))?;
        Ok((id, secret))
    }

    /// Calls the relay as the registered instance; returns `data`.
    fn call(
        method: &str,
        path: &str,
        body: Option<&Value>,
        timeout_ms: u32,
    ) -> Result<Value, PluginError> {
        let auth = instance()?.ok_or_else(|| err("NOT_CONNECTED", NOT_CONNECTED))?;
        let r = send(method, path, body, Some(&auth), timeout_ms)?;
        if r.ok() {
            Ok(r.data())
        } else {
            Err(relay::failure(&r).into())
        }
    }

    /// Fails with a clear message unless the relay holds a RE0 token for this instance.
    fn ensure_authorized() -> Result<(), PluginError> {
        let auth = instance()?.ok_or_else(|| err("NOT_CONNECTED", NOT_CONNECTED))?;
        let r = send("GET", "/api/re0/status", None, Some(&auth), TIMEOUT_MS)?;
        if !r.ok() {
            return Err(relay::failure(&r).into());
        }
        if relay::has_access_token(&r.body) {
            Ok(())
        } else {
            Err(err("NOT_CONNECTED", NOT_CONNECTED))
        }
    }

    fn authorize() -> Result<String, PluginError> {
        let mut auth = match instance()? {
            Some(auth) => auth,
            None => register()?,
        };
        let mut r = send(
            "POST",
            "/api/etk/authorize-url",
            None,
            Some(&auth),
            TIMEOUT_MS,
        )?;
        if matches!(r.status, 401 | 403) {
            // The relay no longer knows this instance: start over with a new one.
            forget_instance()?;
            auth = register()?;
            r = send(
                "POST",
                "/api/etk/authorize-url",
                None,
                Some(&auth),
                TIMEOUT_MS,
            )?;
        }
        if !r.ok() {
            return Err(relay::failure(&r).into());
        }
        r.data()
            .get("authorize_url")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
            .map(str::to_owned)
            .ok_or_else(|| err("BAD_RESPONSE", "中转服务没有返回授权地址"))
    }

    fn test() -> Result<String, PluginError> {
        ensure_authorized()?;
        let me = call("GET", "/api/re0/me", None, TIMEOUT_MS)?;
        Ok(match relay::account_line(&me) {
            Some(who) => format!("连接正常：{who}"),
            None => "连接正常".to_owned(),
        })
    }

    fn disconnect() -> Result<String, PluginError> {
        if instance()?.is_none() {
            return Ok("尚未连接 RE0".to_owned());
        }
        call("DELETE", "/api/re0/authorization", None, TIMEOUT_MS)?;
        Ok("已断开 RE0，中转服务已删除授权".to_owned())
    }

    fn search(q: &SearchQuery) -> Result<Vec<SearchCandidate>, PluginError> {
        let Some(tmdb) = q
            .tmdb_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        else {
            return Ok(Vec::new());
        };
        let kinds: &[&str] = match q.kind {
            Some(MediaKind::Movie) => &["movie"],
            Some(MediaKind::Tv) => &["tv"],
            Some(MediaKind::Anime) => &["tv", "movie"],
            None => &["movie", "tv"],
        };
        for kind in kinds {
            let data = call(
                "GET",
                &format!("/api/re0/resources/{kind}/{tmdb}"),
                None,
                TIMEOUT_MS,
            )?;
            let found: Vec<SearchCandidate> = relay::list_of(&data)
                .iter()
                .filter_map(relay::release)
                .map(|r| SearchCandidate {
                    candidate_id: r.slug,
                    title: r.title,
                    size_bytes: r.size_bytes,
                    resolution: r.resolution,
                    source_tag: r.source,
                    subtitle_tag: r.subtitle,
                    magnet_or_url: None,
                    share_code: None,
                    extra_json: Some(r.extra_json),
                })
                .collect();
            if !found.is_empty() {
                return Ok(found);
            }
        }
        Ok(Vec::new())
    }

    fn unlock(payload_json: &str) -> Result<String, PluginError> {
        let payload: Value = serde_json::from_str(payload_json).unwrap_or_default();
        let slug = relay::slug_of(&payload).ok_or_else(|| err("BAD_REQUEST", "缺少资源编号"))?;
        let data = call(
            "POST",
            "/api/re0/unlock",
            Some(&json!({ "slug": slug })),
            UNLOCK_TIMEOUT_MS,
        )?;
        Ok(relay::unlocked_link(&data)?)
    }

    impl Search for Re0Relay {
        fn search_resources(q: SearchQuery) -> Result<Vec<SearchCandidate>, PluginError> {
            search(&q)
        }
    }

    impl Actions for Re0Relay {
        fn handle_action(action_id: String, payload_json: String) -> Result<String, PluginError> {
            match action_id.as_str() {
                "authorize" => authorize(),
                "test" => test(),
                "disconnect" => disconnect(),
                "resolve" => unlock(&payload_json),
                other => Err(err("UNKNOWN_ACTION", &format!("不支持的操作：{other}"))),
            }
        }
    }

    export!(Re0Relay);
}
