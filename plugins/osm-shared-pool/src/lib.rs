//! OSM shared pool plugin for Meridian.

#[cfg(any(test, target_arch = "wasm32"))]
mod ledger;
#[cfg(any(test, target_arch = "wasm32"))]
mod protocol;

#[cfg(target_arch = "wasm32")]
mod guest {
    wit_bindgen::generate!({ world: "search-task-plugin", path: "../../wit" });

    use std::time::{SystemTime, UNIX_EPOCH};

    use exports::meridian::plugin::{
        search::Guest as Search, task::Guest as Task, ui_actions::Guest as Actions,
    };
    use meridian::plugin::{
        host_config, host_http, host_kv, host_log, host_secrets,
        types::{HttpRequest, MediaKind, PluginError, SearchCandidate, SearchQuery},
    };
    use serde_json::{Value, json};
    use url::form_urlencoded;

    use super::ledger::{self, QuotaSnapshot};
    use super::protocol::{self, Fail, Reply};

    const TIMEOUT_MS: u32 = 15_000;
    const RELAY_TIMEOUT_MS: u32 = 75_000;
    const QUOTA_KV_KEY: &str = "last_quota";
    const OFFICIAL_QR_DATA_URL: &str = include_str!(concat!(env!("OUT_DIR"), "/ptskm.dataurl"));

    struct OsmSharedPool;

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
        protocol::fail(code, message, false).into()
    }

    fn log_info(msg: &str) {
        host_log::log("info", msg);
    }

    fn log_warn(msg: &str) {
        host_log::log("warn", msg);
    }

    fn config() -> Value {
        serde_json::from_str(&host_config::get_config()).unwrap_or_default()
    }

    fn cfg_str(cfg: &Value, key: &str) -> Option<String> {
        cfg.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    }

    fn center_base(cfg: &Value) -> Result<String, PluginError> {
        Ok(protocol::validate_base_url(
            cfg.get("center_url").and_then(Value::as_str),
            protocol::DEFAULT_CENTER,
            "共享中心地址",
        )?)
    }

    fn auth_base(cfg: &Value) -> Result<String, PluginError> {
        Ok(protocol::validate_base_url(
            cfg.get("auth_url").and_then(Value::as_str),
            protocol::DEFAULT_AUTH,
            "授权服务地址",
        )?)
    }

    const NOT_CONNECTED: &str = "请先填写 Pro 授权码并点击「激活 / 换绑并连接」";

    fn client_version(cfg: &Value) -> String {
        protocol::client_version(cfg.get("client_version").and_then(Value::as_str))
    }

    fn secret(name: &str) -> Result<Option<String>, PluginError> {
        Ok(host_secrets::get_secret(name)?
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty()))
    }

    fn random_hex(bytes_len: usize) -> Result<String, PluginError> {
        let mut buf = vec![0_u8; bytes_len];
        getrandom::fill(&mut buf)
            .map_err(|e| err("RNG_FAILED", &format!("无法生成随机密钥：{e}")))?;
        Ok(hex::encode(buf))
    }

    fn now() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
    }

    struct RawReply {
        status: u16,
        retry_after: Option<u64>,
        body: Vec<u8>,
    }

    fn send_raw_bytes(
        method: &str,
        url: String,
        headers: Vec<(String, String)>,
        body: Option<&Value>,
        timeout_ms: u32,
    ) -> Result<RawReply, PluginError> {
        let resp = host_http::send(&HttpRequest {
            method: method.to_owned(),
            url,
            headers,
            body: body.map(|b| b.to_string().into_bytes()),
            timeout_ms: Some(timeout_ms),
        })?;
        let retry_after = resp
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("retry-after"))
            .and_then(|(_, v)| v.trim().parse().ok());
        Ok(RawReply {
            status: resp.status,
            retry_after,
            body: resp.body,
        })
    }

    fn send_raw(
        method: &str,
        url: String,
        headers: Vec<(String, String)>,
        body: Option<&Value>,
        timeout_ms: u32,
    ) -> Result<Reply, PluginError> {
        let r = send_raw_bytes(method, url, headers, body, timeout_ms)?;
        Ok(Reply {
            status: r.status,
            retry_after: r.retry_after,
            body: serde_json::from_slice(&r.body).unwrap_or(Value::Null),
        })
    }

    fn auth_post(cfg: &Value, payload: &Value) -> Result<Value, PluginError> {
        let version = client_version(cfg);
        let url = auth_base(cfg)?;
        let r = send_raw(
            "POST",
            url,
            protocol::auth_headers(&version),
            Some(payload),
            TIMEOUT_MS,
        )?;
        if r.body.is_null() {
            return Err(err("BAD_RESPONSE", "授权服务返回了空响应"));
        }
        Ok(r.body)
    }

    fn center_call_bytes(
        cfg: &Value,
        method: &str,
        path: &str,
        body: Option<&Value>,
        with_identity: bool,
        timeout_ms: u32,
    ) -> Result<Vec<u8>, PluginError> {
        let version = client_version(cfg);
        let id_hash = if with_identity {
            let sid = secret("server_id")?.ok_or_else(|| err("NOT_CONFIGURED", NOT_CONNECTED))?;
            Some(protocol::sha256_hex(&sid))
        } else {
            None
        };
        let url = format!("{}{path}", center_base(cfg)?);
        let headers = protocol::center_headers(&version, id_hash.as_deref(), body.is_some());
        let r = send_raw_bytes(method, url, headers, body, timeout_ms)?;
        if (200..300).contains(&r.status) {
            Ok(r.body)
        } else {
            let err_reply = Reply {
                status: r.status,
                retry_after: r.retry_after,
                body: serde_json::from_slice(&r.body).unwrap_or(Value::Null),
            };
            Err(protocol::center_failure(&err_reply, &version).into())
        }
    }

    /// GETs a reply that is too large to build as a `Value`.
    fn center_call_text(cfg: &Value, path: &str) -> Result<String, PluginError> {
        let bytes = center_call_bytes(cfg, "GET", path, None, true, TIMEOUT_MS)?;
        String::from_utf8(bytes).map_err(|_| err("BAD_RESPONSE", "共享中心返回了无效文本"))
    }

    fn center_call(
        cfg: &Value,
        method: &str,
        path: &str,
        body: Option<&Value>,
        with_identity: bool,
        timeout_ms: u32,
    ) -> Result<Value, PluginError> {
        let bytes = center_call_bytes(cfg, method, path, body, with_identity, timeout_ms)?;
        Ok(serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    fn activate() -> Result<String, PluginError> {
        let cfg = config();
        let license_key = secret("license_key")?
            .ok_or_else(|| err("NOT_CONFIGURED", "请先填写并保存 Plus / Pro 授权码"))?;
        let server_id = match secret("server_id")? {
            Some(s) => s,
            None => random_hex(16)?,
        };
        let sign_secret = match secret("sign_secret")? {
            Some(s) if s.len() == 64 => s,
            _ => random_hex(32)?,
        };

        let mut auth_res = auth_post(
            &cfg,
            &json!({
                "action": "activate",
                "license_key": license_key,
                "server_id": server_id,
            }),
        )?;
        let mut ent = protocol::parse_auth_entitlement(&auth_res);
        if !ent.is_pro {
            auth_res = auth_post(
                &cfg,
                &json!({
                    "action": "transfer",
                    "license_key": license_key,
                    "server_id": server_id,
                }),
            )?;
            ent = protocol::parse_auth_entitlement(&auth_res);
        }
        if !ent.is_pro {
            let msg = auth_res
                .get("msg")
                .or_else(|| auth_res.get("message"))
                .and_then(Value::as_str)
                .unwrap_or("授权激活或换绑失败");
            return Err(err("UNAUTHORIZED", msg));
        }

        host_secrets::set_secret("server_id", Some(&server_id))?;
        host_secrets::set_secret("sign_secret", Some(&sign_secret))?;

        let version = client_version(&cfg);
        let server_id_hash = protocol::sha256_hex(&server_id);
        let reg_payload = json!({
            "name": "OSM",
            "server_id_hash": server_id_hash,
            "rapid_sign_service": {
                "protocol": protocol::RAPID_PROTOCOL,
                "transport": "p2p-wss-v1",
                "secret": sign_secret,
            },
            "douban_rating_center_v1": true,
        });
        // A pre-existing registered device may refuse overwriting rapid_sign_service.secret;
        // verify status instead of failing if it already belongs to this server_id.
        if let Err(reg_err) = center_call(
            &cfg,
            "POST",
            "/api/v1/devices/register",
            Some(&reg_payload),
            false,
            TIMEOUT_MS,
        ) && center_call(
            &cfg,
            "GET",
            "/api/v1/devices/status",
            None,
            true,
            TIMEOUT_MS,
        )
        .is_err()
        {
            return Err(reg_err);
        }
        let synced = sync_pro_quota(&cfg)?;
        Ok(format!(
            "已激活并连接（{} · 客户端 {version}）· {synced}",
            ent.tier
        ))
    }

    fn test_conn() -> Result<String, PluginError> {
        let cfg = config();
        let _ = center_call(
            &cfg,
            "GET",
            "/api/v1/devices/status",
            None,
            true,
            TIMEOUT_MS,
        )?;
        let me = center_call(&cfg, "GET", "/api/v1/me", None, true, TIMEOUT_MS)?;
        let quota = center_call(&cfg, "GET", "/api/v1/pro-quota/me", None, true, TIMEOUT_MS)
            .unwrap_or(Value::Null);
        let snap = ledger::extract_snapshot(&me, &quota, now());
        Ok(format!("连接正常 · {}", ledger::summary_line(&snap, None)))
    }

    fn sync_pro_quota(cfg: &Value) -> Result<String, PluginError> {
        let server_id = secret("server_id")?.ok_or_else(|| err("NOT_CONFIGURED", NOT_CONNECTED))?;
        let license_key = secret("license_key")?.unwrap_or_default();
        let version = client_version(cfg);
        let auth_res = auth_post(
            cfg,
            &json!({
                "action": "check",
                "server_id": server_id,
            }),
        )?;
        let ent = protocol::parse_auth_entitlement(&auth_res);
        let now_ts = now();
        let license_hash = if license_key.is_empty() {
            String::new()
        } else {
            protocol::sha256_hex(&license_key)
        };
        let report_payload = json!({
            "is_pro_active": ent.is_pro,
            "pro_tier": ent.tier,
            "pro_expire_time": ent.expire_time,
            "pro_license_hash": license_hash,
            "pro_server_id_hash": protocol::sha256_hex(&server_id),
            "client_version": version,
            "auth_source": "etkn_pro_check",
            "raw_json": {
                "auth_state": ent.status,
                "local_app_is_pro_active": ent.is_pro,
                "last_checked_at": now_ts.to_string(),
            }
        });
        let report_res = center_call(
            cfg,
            "POST",
            "/api/v1/pro-quota/report",
            Some(&report_payload),
            true,
            TIMEOUT_MS,
        )
        .unwrap_or(Value::Null);
        let me = center_call(cfg, "GET", "/api/v1/me", None, true, TIMEOUT_MS)?;
        let quota = center_call(cfg, "GET", "/api/v1/pro-quota/me", None, true, TIMEOUT_MS)
            .unwrap_or(report_res);
        let prev: Option<QuotaSnapshot> = host_kv::get(QUOTA_KV_KEY)
            .ok()
            .flatten()
            .and_then(|b| serde_json::from_slice(&b).ok());
        let snap = ledger::extract_snapshot(&me, &quota, now_ts);
        if let Ok(bytes) = serde_json::to_vec(&snap) {
            let _ = host_kv::set(QUOTA_KV_KEY, &bytes);
        }
        Ok(ledger::summary_line(&snap, prev.as_ref()))
    }

    fn points_view() -> String {
        let cfg = config();
        let me = center_call(&cfg, "GET", "/api/v1/me", None, true, TIMEOUT_MS);
        let quota = center_call(&cfg, "GET", "/api/v1/pro-quota/me", None, true, TIMEOUT_MS).ok();
        let ledger_rows = center_call_bytes(
            &cfg,
            "GET",
            "/api/v1/credit/ledger?limit=50",
            None,
            true,
            TIMEOUT_MS,
        )
        .ok()
        .map(|bytes| ledger::parse_ledger_items_bytes(&bytes))
        .unwrap_or_default();
        ledger::format_points_view_rows(
            me.as_ref().map_err(|e| e.message.clone()),
            quota.as_ref(),
            &ledger_rows,
        )
        .to_string()
    }

    fn search(q: &SearchQuery) -> Result<Vec<SearchCandidate>, PluginError> {
        let cfg = config();
        let prefer_share = cfg
            .get("prefer_share_channel")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let include_episodes = cfg
            .get("include_episodes")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let tmdb_id = q
            .tmdb_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            .unwrap_or_default();
        let item_type = match (q.season, q.kind) {
            (Some(_), _) => "Pack",
            (None, Some(MediaKind::Movie)) => "Movie",
            (None, Some(MediaKind::Tv | MediaKind::Anime)) => "Pack",
            (None, None) => "",
        };
        let keyword = if tmdb_id.is_empty() {
            q.keyword.trim()
        } else {
            ""
        };
        let query = form_urlencoded::Serializer::new(String::new())
            .append_pair("q", keyword)
            .append_pair("status", "alive,available,updating,inconsistent,incomplete")
            .append_pair("item_type", item_type)
            .append_pair("tmdb_id", tmdb_id)
            .append_pair("order_by", "latest")
            .append_pair("limit", "25")
            .append_pair("offset", "0")
            .finish();
        let raw = center_call_bytes(
            &cfg,
            "GET",
            &format!("/api/v1/sources/cloud-search?{query}"),
            None,
            true,
            TIMEOUT_MS,
        )?;
        let items =
            protocol::parse_cloud_search_bytes(raw, q.season, prefer_share, include_episodes);
        Ok(items
            .into_iter()
            .map(|c| SearchCandidate {
                candidate_id: c.id,
                title: c.title,
                size_bytes: c.size_bytes,
                resolution: c.resolution,
                source_tag: c.source_tag,
                subtitle_tag: c.subtitle_tag,
                magnet_or_url: None,
                share_code: None,
                extra_json: Some(c.extra_json),
            })
            .collect())
    }

    fn resolve(payload_json: &str) -> Result<String, PluginError> {
        let cfg = config();
        let prefer_share = cfg
            .get("prefer_share_channel")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let payload: Value = serde_json::from_str(payload_json).unwrap_or_default();
        let source = payload
            .get("extra")
            .and_then(|e| e.get("osm_source"))
            .cloned()
            .ok_or_else(|| err("BAD_REQUEST", "缺少共享池资源标识"))?;
        let source_kind = protocol::normalize_source_kind(&source);
        let source_id = protocol::source_id_of_kind(&source, &source_kind);
        if source_kind.is_empty() || source_id.is_empty() {
            return Err(err("BAD_REQUEST", "共享池资源缺少 source_kind/source_id"));
        }

        let share_valid = source.get("share_valid").and_then(Value::as_bool) == Some(true);
        if prefer_share && share_valid && matches!(source_kind.as_str(), "movie" | "logical_season")
        {
            let path = if source_id.starts_with("mov_") {
                Some(format!("/api/v1/movies/{source_id}/share-channel"))
            } else if source_id.starts_with("svg_") {
                Some(format!("/api/v1/logical-seasons/{source_id}/share-channel"))
            } else {
                None
            };
            if let Some(p) = path
                && let Ok(ch) = center_call(&cfg, "GET", &p, None, true, TIMEOUT_MS)
                && let Some(link) = protocol::share_url_from_channel(&ch)
            {
                return Ok(link);
            }
            if let Some(code) = cfg_str(&source, "share_code") {
                let link = match cfg_str(&source, "receive_code") {
                    Some(pass) => format!("https://115.com/s/{code}?password={pass}"),
                    None => format!("https://115.com/s/{code}"),
                };
                return Ok(link);
            }
        }

        let mut files = Vec::new();
        let default_kind = if source_kind == "logical_season" {
            "logical_episode"
        } else {
            source_kind.as_str()
        };
        if source_kind == "logical_season" {
            let raw = center_call_bytes(
                &cfg,
                "GET",
                &format!("/api/v1/logical-seasons/{source_id}/manifest"),
                None,
                true,
                TIMEOUT_MS,
            )?;
            files = protocol::parse_manifest_bytes(&raw);
            if files.is_empty() {
                log_warn(&format!(
                    "manifest returned no usable episodes for logical_season {source_id}"
                ));
                return Err(err("NOT_FOUND", "共享中心整季分集清单缺失或不完整"));
            }
        } else {
            if matches!(
                source_kind.as_str(),
                "movie" | "episode" | "logical_episode"
            ) {
                files = protocol::parse_rapid_files(&source.to_string(), default_kind);
            }
            if files.is_empty() {
                let hub_id = cfg_str(&source, "hub_id").unwrap_or_default();
                let tmdb_id = cfg_str(&source, "tmdb_id").unwrap_or_default();
                let item_type = cfg_str(&source, "item_type").unwrap_or_default();
                let mut qs = form_urlencoded::Serializer::new(String::new());
                qs.append_pair("source_kind", &source_kind)
                    .append_pair("source_id", &source_id)
                    .append_pair("hub_id", &hub_id)
                    .append_pair("tmdb_id", &tmdb_id)
                    .append_pair("item_type", &item_type)
                    .append_pair("limit", "100")
                    .append_pair("include_people", "0");
                if let Some(s) = source.get("season_number").and_then(Value::as_u64) {
                    qs.append_pair("season_number", &s.to_string());
                }
                if let Ok(detail) = center_call_text(
                    &cfg,
                    &format!("/api/v1/sources/display-detail?{}", qs.finish()),
                ) {
                    files = protocol::parse_rapid_files(&detail, default_kind);
                }
                if files.is_empty() {
                    let cqs = form_urlencoded::Serializer::new(String::new())
                        .append_pair("source_kind", &source_kind)
                        .append_pair("source_id", &source_id)
                        .append_pair("source_ids", &source_id)
                        .append_pair("hub_id", &hub_id)
                        .append_pair("limit", "100")
                        .append_pair("offset", "0")
                        .finish();
                    let children =
                        center_call_text(&cfg, &format!("/api/v1/sources/display-children?{cqs}"))?;
                    files = protocol::parse_rapid_files(&children, default_kind);
                }
            }
        }
        let selected = protocol::select_files_for_source(&source, files);
        Ok(protocol::build_rapid_plan_json(&source, &selected)?)
    }

    fn rapid_prepare(payload_json: &str) -> Result<String, PluginError> {
        let cfg = config();
        let payload: Value = serde_json::from_str(payload_json).unwrap_or_default();
        let token = payload.get("token").cloned().unwrap_or(Value::Null);
        let s_kind = cfg_str(&token, "source_kind").unwrap_or_default();
        let s_id = cfg_str(&token, "source_id").unwrap_or_default();
        let lease_req = json!({
            "source_kind": token.get("source_kind"),
            "source_id": token.get("source_id"),
            "sha1": payload.get("sha1"),
            "transfer_mode": "rapid",
            "request_meta_json": { "client_gate": "etkn_manual_resource_acquisition_v1" },
        });
        let reply = match center_call(
            &cfg,
            "POST",
            "/api/v1/transfers/lease",
            Some(&lease_req),
            true,
            TIMEOUT_MS,
        ) {
            Ok(v) => v,
            Err(e) => {
                log_warn(&format!(
                    "[租约] source={s_kind}:{s_id} code={} retryable={} err={}",
                    e.code, e.retryable, e.message
                ));
                return Err(PluginError {
                    code: e.code,
                    message: format!("[租约] {}", e.message),
                    retryable: e.retryable,
                });
            }
        };
        let mut parsed = protocol::parse_lease_reply(&reply);
        if parsed.get("allow").and_then(Value::as_bool) == Some(false)
            && let Some(obj) = parsed.as_object_mut()
        {
            let raw_msg = obj
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("秒传许可被拒绝")
                .to_owned();
            let code = obj
                .get("code")
                .and_then(Value::as_str)
                .unwrap_or("LEASE_DENIED");
            log_warn(&format!(
                "[租约] denied source={s_kind}:{s_id} code={code} msg={raw_msg}"
            ));
            obj.insert("message".to_owned(), json!(format!("[租约] {raw_msg}")));
        }
        Ok(parsed.to_string())
    }

    fn rapid_sign(payload_json: &str) -> Result<String, PluginError> {
        let cfg = config();
        let payload: Value = serde_json::from_str(payload_json).unwrap_or_default();
        let token = payload.get("token").cloned().unwrap_or(Value::Null);
        let s_kind = cfg_str(&token, "source_kind").unwrap_or_default();
        let s_id = cfg_str(&token, "source_id").unwrap_or_default();
        let size_bytes = payload
            .get("size_bytes")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let sign_check =
            cfg_str(&payload, "sign_check").ok_or_else(|| err("BAD_REQUEST", "缺少 sign_check"))?;
        let (start, end) = protocol::parse_sign_range(&sign_check, size_bytes)?;

        let mut excluded: Vec<String> = Vec::new();
        let mut last_holder_err: Option<String> = None;
        for _ in 0..3 {
            let create_req = json!({
                "source_kind": token.get("source_kind"),
                "source_id": token.get("source_id"),
                "sha1": payload.get("sha1"),
                "size": size_bytes,
                "file_name": payload.get("file_name"),
                "preid": payload.get("pre_sha1").and_then(Value::as_str).unwrap_or(""),
                "backend": "cookie",
                "sign_key": payload.get("sign_key"),
                "sign_check": sign_check,
                "exclude_holder_ids": excluded,
                "request_meta_json": { "client": "OSM" },
            });
            let created = match center_call(
                &cfg,
                "POST",
                "/api/v1/rapid-sign/jobs",
                Some(&create_req),
                true,
                TIMEOUT_MS,
            ) {
                Ok(v) => v,
                Err(e) => {
                    log_warn(&format!(
                        "[创建签名任务] source={s_kind}:{s_id} excluded={} code={} err={}",
                        excluded.len(),
                        e.code,
                        e.message
                    ));
                    if !excluded.is_empty()
                        && let Some(prev) = last_holder_err
                    {
                        return Err(PluginError {
                            code: e.code,
                            message: format!(
                                "[中转签名] 已尝试 {} 个在线签名端均失败（{prev}）；后续分配签名端失败：{}",
                                excluded.len(),
                                e.message
                            ),
                            retryable: e.retryable,
                        });
                    }
                    return Err(PluginError {
                        code: e.code,
                        message: format!("[创建签名任务] {}", e.message),
                        retryable: e.retryable,
                    });
                }
            };
            let job = created.get("job").unwrap_or(&Value::Null);
            let job_id = cfg_str(job, "job_id").unwrap_or_default();
            let holder_id = job
                .get("holder")
                .and_then(|h| h.get("holder_id"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let signing_mode = cfg_str(job, "signing_mode").unwrap_or_else(|| "relay".to_owned());
            if job_id.is_empty() || holder_id.is_empty() {
                return Err(err(
                    "BAD_RESPONSE",
                    "[创建签名任务] 共享中心未返回完整的签名任务",
                ));
            }
            log_info(&format!(
                "[创建签名任务] source={s_kind}:{s_id} job={job_id} holder={holder_id} mode={signing_mode}"
            ));

            let relay_started = now();
            let mut relay_res = Err(err("HTTP_FAILED", "未发起中转签名请求"));
            for attempt in 0..2 {
                let res = center_call(
                    &cfg,
                    "POST",
                    &format!("/api/v1/rapid-sign/jobs/{job_id}/relay"),
                    Some(&json!({})),
                    true,
                    RELAY_TIMEOUT_MS,
                );
                let retry = match &res {
                    Err(e) => {
                        attempt == 0
                            && now().saturating_sub(relay_started) < 25
                            && (e.retryable
                                || matches!(
                                    e.code.as_str(),
                                    "RATE_LIMITED" | "UPSTREAM" | "HTTP_FAILED"
                                ))
                    }
                    Ok(_) => false,
                };
                relay_res = res;
                if !retry {
                    break;
                }
            }
            let result = match relay_res {
                Ok(v) => v,
                Err(e) => {
                    let msg = format!("[中转签名 job={job_id}] {}", e.message);
                    log_warn(&format!("{msg} holder={holder_id} code={}", e.code));
                    last_holder_err = Some(msg);
                    let _ = center_call(
                        &cfg,
                        "POST",
                        &format!("/api/v1/rapid-sign/jobs/{job_id}/complete"),
                        Some(&json!({
                            "status": "failed",
                            "holder_id": holder_id,
                            "error_code": "transport",
                            "message": e.message,
                        })),
                        true,
                        TIMEOUT_MS,
                    );
                    excluded.push(holder_id);
                    continue;
                }
            };
            let sign_val = match protocol::validate_sign_result(&result, &job_id, start, end) {
                Ok(sv) => sv,
                Err(e) => {
                    log_warn(&format!(
                        "[中转签名结果] job={job_id} holder={holder_id} err={}",
                        e.message
                    ));
                    let _ = center_call(
                        &cfg,
                        "POST",
                        &format!("/api/v1/rapid-sign/jobs/{job_id}/complete"),
                        Some(&json!({
                            "status": "failed",
                            "holder_id": holder_id,
                            "error_code": "invalid_response",
                            "message": e.message,
                        })),
                        true,
                        TIMEOUT_MS,
                    );
                    return Err(PluginError {
                        code: e.code,
                        message: format!("[中转签名结果] {}", e.message),
                        retryable: e.retryable,
                    });
                }
            };
            let status = result
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("failed");
            let complete = center_call(
                &cfg,
                "POST",
                &format!("/api/v1/rapid-sign/jobs/{job_id}/complete"),
                Some(&json!({
                    "status": status,
                    "holder_id": holder_id,
                    "receipt": result.get("receipt"),
                })),
                true,
                TIMEOUT_MS,
            )?;
            if complete.get("source_unavailable").and_then(Value::as_bool) == Some(true) {
                let msg = complete
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("签名端无法完成该文件校验，资源不可用");
                return Err(err("CONFLICT", &format!("[签名确认] {msg}")));
            }
            if complete.get("status").and_then(Value::as_str) == Some("done")
                && !sign_val.is_empty()
            {
                return Ok(json!({ "sign_val": sign_val, "job_id": job_id }).to_string());
            }
            let detail = cfg_str(&complete, "message")
                .or_else(|| cfg_str(&complete, "reason"))
                .or_else(|| cfg_str(&result, "message"))
                .unwrap_or_else(|| "签名任务未完成".to_owned());
            let msg = format!("[签名确认 job={job_id}] {detail}");
            log_warn(&format!("{msg} holder={holder_id}"));
            last_holder_err = Some(msg);
            excluded.push(holder_id);
        }
        let message = last_holder_err.unwrap_or_else(|| "签名端暂不可达，请稍后重试".to_owned());
        Err(protocol::fail("SIGNER_UNAVAILABLE", message, true).into())
    }

    fn rapid_report(payload_json: &str) -> Result<String, PluginError> {
        let cfg = config();
        let payload: Value = serde_json::from_str(payload_json).unwrap_or_default();
        let token = payload.get("token").cloned().unwrap_or(Value::Null);
        let job_ids: Vec<Value> = payload
            .get("job_id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(|s| vec![json!(s)])
            .unwrap_or_default();
        let req = json!({
            "source_kind": token.get("source_kind"),
            "source_id": token.get("source_id"),
            "result": payload.get("result"),
            "transfer_mode": "rapid",
            "sha1": payload.get("sha1"),
            "message": payload.get("message"),
            "lease_id": payload.get("lease_id"),
            "rapid_sign_job_ids": job_ids,
        });
        let _ = center_call(
            &cfg,
            "POST",
            "/api/v1/transfers/report",
            Some(&req),
            true,
            TIMEOUT_MS,
        )?;
        Ok("ok".to_owned())
    }

    impl Search for OsmSharedPool {
        fn search_resources(q: SearchQuery) -> Result<Vec<SearchCandidate>, PluginError> {
            search(&q)
        }
    }

    impl Task for OsmSharedPool {
        fn run_scheduled(_trigger_kind: String) -> Result<String, PluginError> {
            let cfg = config();
            let summary = sync_pro_quota(&cfg)?;
            Ok(json!({ "summary": summary }).to_string())
        }
    }

    fn purchase_info() -> String {
        let cfg = config();
        let pricing = match auth_post(&cfg, &json!({ "action": "pricing" })) {
            Ok(v) => Some(v),
            Err(e) => {
                log_warn(&format!("[获取实时报价失败] {}: {}", e.code, e.message));
                None
            }
        };
        protocol::build_purchase_info_json_trusted_qr(pricing.as_ref(), OFFICIAL_QR_DATA_URL)
    }

    impl Actions for OsmSharedPool {
        fn handle_action(action_id: String, payload_json: String) -> Result<String, PluginError> {
            match action_id.as_str() {
                "activate" => activate(),
                "test" => test_conn(),
                "checkin" => sync_pro_quota(&config()),
                "points" => Ok(points_view()),
                "purchase_info" => Ok(purchase_info()),
                "resolve" => resolve(&payload_json),
                "rapid_prepare" => rapid_prepare(&payload_json),
                "rapid_sign" => rapid_sign(&payload_json),
                "rapid_report" => rapid_report(&payload_json),
                other => Err(err("UNKNOWN_ACTION", &format!("不支持的操作：{other}"))),
            }
        }
    }

    export!(OsmSharedPool);
}
