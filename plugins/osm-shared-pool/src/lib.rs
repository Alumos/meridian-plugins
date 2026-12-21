//! OSM / ETKvNext shared pool plugin for Meridian.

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
        host_config, host_http, host_kv, host_secrets,
        types::{HttpRequest, MediaKind, PluginError, SearchCandidate, SearchQuery},
    };
    use serde_json::{Value, json};
    use url::form_urlencoded;

    use super::ledger::{self, QuotaSnapshot};
    use super::protocol::{self, Fail, Reply};

    const TIMEOUT_MS: u32 = 15_000;
    const RELAY_TIMEOUT_MS: u32 = 75_000;
    const QUOTA_KV_KEY: &str = "last_quota";
    const NOT_CONNECTED: &str = "请先填写 Pro 授权码并点击「激活 / 换绑并连接」";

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

    fn identity(cfg: &Value) -> (&'static str, String) {
        (
            protocol::client_family(cfg.get("client_family").and_then(Value::as_str)),
            protocol::client_version(cfg.get("client_version").and_then(Value::as_str)),
        )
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

    fn send_raw(
        method: &str,
        url: String,
        headers: Vec<(String, String)>,
        body: Option<&Value>,
        timeout_ms: u32,
    ) -> Result<Reply, PluginError> {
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
        Ok(Reply {
            status: resp.status,
            retry_after,
            body: serde_json::from_slice(&resp.body).unwrap_or(Value::Null),
        })
    }

    fn auth_post(cfg: &Value, payload: &Value) -> Result<Value, PluginError> {
        let (family, version) = identity(cfg);
        let url = auth_base(cfg)?;
        let r = send_raw(
            "POST",
            url,
            protocol::auth_headers(family, &version),
            Some(payload),
            TIMEOUT_MS,
        )?;
        if r.body.is_null() {
            return Err(err("BAD_RESPONSE", "授权服务返回了空响应"));
        }
        Ok(r.body)
    }

    fn center_call(
        cfg: &Value,
        method: &str,
        path: &str,
        body: Option<&Value>,
        with_identity: bool,
        timeout_ms: u32,
    ) -> Result<Value, PluginError> {
        let (family, version) = identity(cfg);
        let id_hash = if with_identity {
            let sid = secret("server_id")?.ok_or_else(|| err("NOT_CONFIGURED", NOT_CONNECTED))?;
            Some(protocol::sha256_hex(&sid))
        } else {
            None
        };
        let url = format!("{}{path}", center_base(cfg)?);
        let headers =
            protocol::center_headers(family, &version, id_hash.as_deref(), body.is_some());
        let r = send_raw(method, url, headers, body, timeout_ms)?;
        if r.ok() {
            Ok(r.body)
        } else {
            Err(protocol::center_failure(&r, &version).into())
        }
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

        let (_, version) = identity(&cfg);
        let server_id_hash = protocol::sha256_hex(&server_id);
        let reg_payload = json!({
            "name": if protocol::client_family(cfg.get("client_family").and_then(Value::as_str)) == "etkn" { "ETKN" } else { "OSM" },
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
        let (_, version) = identity(cfg);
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
        let ledger_items = center_call(
            &cfg,
            "GET",
            "/api/v1/credit/ledger?limit=50",
            None,
            true,
            TIMEOUT_MS,
        )
        .ok()
        .and_then(|v| v.get("items").and_then(Value::as_array).cloned())
        .unwrap_or_default();
        ledger::format_points_view(
            me.as_ref().map_err(|e| e.message.clone()),
            quota.as_ref(),
            &ledger_items,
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
            .append_pair("limit", "100")
            .append_pair("offset", "0")
            .finish();
        let body = center_call(
            &cfg,
            "GET",
            &format!("/api/v1/sources/cloud-search?{query}"),
            None,
            true,
            TIMEOUT_MS,
        )?;
        let items = protocol::parse_cloud_search(&body, q.season, prefer_share, include_episodes);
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
        let source_id = protocol::source_id_of(&source);
        if source_kind.is_empty() || source_id.is_empty() {
            return Err(err("BAD_REQUEST", "共享池资源缺少 source_kind/source_id"));
        }

        if prefer_share && matches!(source_kind.as_str(), "movie" | "logical_season") {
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
        }

        let mut files = Vec::new();
        let default_kind = if source_kind == "logical_season" {
            "logical_episode"
        } else {
            source_kind.as_str()
        };
        if source_kind == "logical_season" {
            let manifest = center_call(
                &cfg,
                "GET",
                &format!("/api/v1/logical-seasons/{source_id}/manifest"),
                None,
                true,
                TIMEOUT_MS,
            )?;
            files = protocol::extract_rapid_files(&manifest, "logical_episode");
        }
        if files.is_empty()
            && matches!(
                source_kind.as_str(),
                "movie" | "episode" | "logical_episode"
            )
        {
            files = protocol::extract_rapid_files(&source, default_kind);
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
                .append_pair("limit", "500")
                .append_pair("include_people", "0");
            if let Some(s) = source.get("season_number").and_then(Value::as_u64) {
                qs.append_pair("season_number", &s.to_string());
            }
            if let Ok(detail) = center_call(
                &cfg,
                "GET",
                &format!("/api/v1/sources/display-detail?{}", qs.finish()),
                None,
                true,
                TIMEOUT_MS,
            ) {
                files = protocol::extract_rapid_files(&detail, default_kind);
            }
            if files.is_empty() {
                let cqs = form_urlencoded::Serializer::new(String::new())
                    .append_pair("source_kind", &source_kind)
                    .append_pair("source_id", &source_id)
                    .append_pair("source_ids", &source_id)
                    .append_pair("hub_id", &hub_id)
                    .append_pair("limit", "500")
                    .append_pair("offset", "0")
                    .finish();
                let children = center_call(
                    &cfg,
                    "GET",
                    &format!("/api/v1/sources/display-children?{cqs}"),
                    None,
                    true,
                    TIMEOUT_MS,
                )?;
                files = protocol::extract_rapid_files(&children, default_kind);
            }
        }
        let selected = protocol::select_files_for_source(&source, files);
        let plan = protocol::build_rapid_plan(&source, &selected)?;
        Ok(plan.to_string())
    }

    fn rapid_prepare(payload_json: &str) -> Result<String, PluginError> {
        let cfg = config();
        let payload: Value = serde_json::from_str(payload_json).unwrap_or_default();
        let token = payload.get("token").cloned().unwrap_or(Value::Null);
        let lease_req = json!({
            "source_kind": token.get("source_kind"),
            "source_id": token.get("source_id"),
            "sha1": payload.get("sha1"),
            "transfer_mode": "rapid",
            "request_meta_json": { "client_gate": "etkn_manual_resource_acquisition_v1" },
        });
        let reply = center_call(
            &cfg,
            "POST",
            "/api/v1/transfers/lease",
            Some(&lease_req),
            true,
            TIMEOUT_MS,
        )?;
        Ok(protocol::parse_lease_reply(&reply).to_string())
    }

    fn rapid_sign(payload_json: &str) -> Result<String, PluginError> {
        let cfg = config();
        let payload: Value = serde_json::from_str(payload_json).unwrap_or_default();
        let token = payload.get("token").cloned().unwrap_or(Value::Null);
        let size_bytes = payload
            .get("size_bytes")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let sign_check =
            cfg_str(&payload, "sign_check").ok_or_else(|| err("BAD_REQUEST", "缺少 sign_check"))?;
        let (start, end) = protocol::parse_sign_range(&sign_check, size_bytes)?;
        let (family, _) = identity(&cfg);

        let mut excluded: Vec<String> = Vec::new();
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
                "request_meta_json": { "client": if family == "etkn" { "ETKvNext" } else { "OSM" } },
            });
            let created = center_call(
                &cfg,
                "POST",
                "/api/v1/rapid-sign/jobs",
                Some(&create_req),
                true,
                TIMEOUT_MS,
            )?;
            let job = created.get("job").unwrap_or(&Value::Null);
            let job_id = cfg_str(job, "job_id").unwrap_or_default();
            let holder_id = job
                .get("holder")
                .and_then(|h| h.get("holder_id"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            if job_id.is_empty() || holder_id.is_empty() {
                return Err(err("BAD_RESPONSE", "共享中心未返回完整的签名任务"));
            }

            let relay_res = center_call(
                &cfg,
                "POST",
                &format!("/api/v1/rapid-sign/jobs/{job_id}/relay"),
                Some(&json!({})),
                true,
                RELAY_TIMEOUT_MS,
            );
            let result = match relay_res {
                Ok(v) => v,
                Err(e) => {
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
                    return Err(e.into());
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
                return Err(err("CONFLICT", msg));
            }
            if complete.get("status").and_then(Value::as_str) == Some("done")
                && !sign_val.is_empty()
            {
                return Ok(json!({ "sign_val": sign_val, "job_id": job_id }).to_string());
            }
            excluded.push(holder_id);
        }
        Err(protocol::fail("SIGNER_UNAVAILABLE", "签名端暂不可达，请稍后重试", true).into())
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

    impl Actions for OsmSharedPool {
        fn handle_action(action_id: String, payload_json: String) -> Result<String, PluginError> {
            match action_id.as_str() {
                "activate" => activate(),
                "test" => test_conn(),
                "checkin" => sync_pro_quota(&config()),
                "points" => Ok(points_view()),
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
