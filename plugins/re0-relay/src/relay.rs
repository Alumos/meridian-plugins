//! Host-independent parts: reading relay replies, explaining failures, and turning RE0 releases
//! into search candidates and unlock results into links.

use serde_json::{Value, json};

pub const DEFAULT_RELAY: &str = "https://hdhive.55565576.xyz";

/// A failure to hand back to Meridian.
#[derive(Debug, PartialEq, Eq)]
pub struct Fail {
    pub code: String,
    pub message: String,
    pub retryable: bool,
}

pub fn fail(code: &str, message: impl Into<String>, retryable: bool) -> Fail {
    Fail {
        code: code.to_owned(),
        message: message.into(),
        retryable,
    }
}

/// One relay reply: HTTP status, `Retry-After` seconds when sent, and the JSON body.
pub struct Reply {
    pub status: u16,
    pub retry_after: Option<u64>,
    pub body: Value,
}

impl Reply {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status) && self.body.get("success") != Some(&Value::Bool(false))
    }

    pub fn code(&self) -> &str {
        self.body
            .get("code")
            .and_then(Value::as_str)
            .unwrap_or_default()
    }

    pub fn data(&self) -> Value {
        self.body.get("data").cloned().unwrap_or(Value::Null)
    }
}

/// Relay base address: the configured one when it is an http(s) address, else the default.
pub fn relay_base(configured: Option<&str>) -> Result<String, Fail> {
    let Some(raw) = configured.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(DEFAULT_RELAY.to_owned());
    };
    let rest = raw
        .strip_prefix("https://")
        .or_else(|| raw.strip_prefix("http://"))
        .ok_or_else(|| {
            fail(
                "NOT_CONFIGURED",
                "中转地址需以 http:// 或 https:// 开头",
                false,
            )
        })?;
    if rest.split('/').next().unwrap_or_default().is_empty() {
        return Err(fail("NOT_CONFIGURED", "中转地址无效", false));
    }
    Ok(raw.trim_end_matches('/').to_owned())
}

/// A readable error for a failed relay reply.
pub fn failure(r: &Reply) -> Fail {
    let code = r.code();
    let said = ["message", "description"]
        .iter()
        .find_map(|k| r.body.get(*k).and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let own_code = |fallback: &str| {
        if code.is_empty() {
            fallback.to_owned()
        } else {
            code.to_owned()
        }
    };
    match r.status {
        429 => {
            let wait = r
                .body
                .get("retry_after_seconds")
                .and_then(Value::as_u64)
                .or(r.retry_after);
            let msg = match wait {
                Some(s) => format!("RE0 请求太频繁，请 {s} 秒后再试"),
                None => "RE0 请求太频繁，请稍后再试".to_owned(),
            };
            fail("RATE_LIMITED", msg, true)
        }
        402 => fail("INSUFFICIENT_POINTS", "RE0 积分不足", false),
        401 if code.starts_with("OPENAPI_") || code == "INVALID_OPENAPI_USER_TOKEN" => fail(
            "REAUTH_REQUIRED",
            "RE0 授权已失效，请重新点「打开授权页」",
            false,
        ),
        401 | 403 => Fail {
            code: own_code("UNAUTHORIZED"),
            message: said
                .unwrap_or_else(|| "中转服务拒绝了请求，请重新点「打开授权页」".to_owned()),
            retryable: false,
        },
        s if s >= 500 => Fail {
            code: "UPSTREAM".to_owned(),
            message: match said {
                Some(m) => format!("RE0 中转暂时不可用（{s}）：{m}"),
                None => format!("RE0 中转暂时不可用（{s}）"),
            },
            retryable: true,
        },
        s => Fail {
            code: own_code("BAD_RESPONSE"),
            message: said.unwrap_or_else(|| format!("RE0 中转返回 {s}")),
            retryable: false,
        },
    }
}

/// Whether a `/api/re0/status` reply says the relay holds a RE0 token (top level or in `data`).
pub fn has_access_token(body: &Value) -> bool {
    body.get("has_access_token")
        .or_else(|| body.get("data").and_then(|d| d.get("has_access_token")))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// `nickname · 积分 N` of a `/api/re0/me` reply.
pub fn account_line(me: &Value) -> Option<String> {
    let name = ["nickname", "username", "name"]
        .iter()
        .find_map(|k| me.get(*k).and_then(Value::as_str).filter(|s| !s.is_empty()))?;
    Some(match me.get("points").and_then(Value::as_i64) {
        Some(p) => format!("{name} · 积分 {p}"),
        None => name.to_owned(),
    })
}

pub fn list_of(data: &Value) -> Vec<Value> {
    if let Some(a) = data.as_array() {
        return a.clone();
    }
    ["items", "resources", "list", "data"]
        .iter()
        .find_map(|k| data.get(*k).and_then(Value::as_array))
        .cloned()
        .unwrap_or_default()
}

/// Text of a string, number or array of strings.
fn joined(v: Option<&Value>) -> Option<String> {
    let text = match v? {
        Value::String(s) => s.trim().to_owned(),
        Value::Array(a) => a
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" / "),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    };
    (!text.is_empty()).then_some(text)
}

/// Bytes of `12.5 GB`, `800M`, `1.2T` or a plain byte count.
pub fn parse_size(v: Option<&Value>) -> Option<u64> {
    match v? {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => {
            let s = s.trim().to_ascii_uppercase().replace(' ', "");
            let split = s
                .find(|c: char| !(c.is_ascii_digit() || c == '.'))
                .unwrap_or(s.len());
            let (num, unit) = s.split_at(split);
            let n: f64 = num.parse().ok()?;
            let mul: f64 = match unit.trim_end_matches("IB").trim_end_matches('B') {
                "" => 1.0,
                "K" => 1024.0,
                "M" => 1024.0 * 1024.0,
                "G" => 1024.0 * 1024.0 * 1024.0,
                "T" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
                _ => return None,
            };
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            Some((n * mul) as u64)
        }
        _ => None,
    }
}

/// `115` or `magnet`; other cloud drives are left out, Meridian cannot use them.
fn pan_of(item: &Value) -> Option<&'static str> {
    let pan = item
        .get("pan_type")
        .or_else(|| item.get("website"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    if pan.contains("115") {
        Some("115")
    } else if pan.contains("magnet") {
        Some("magnet")
    } else {
        None
    }
}

/// A RE0 release as Meridian lists it; the link comes later, from an explicit unlock.
#[derive(Debug, PartialEq, Eq)]
pub struct Release {
    pub slug: String,
    pub title: String,
    pub size_bytes: Option<u64>,
    pub resolution: Option<String>,
    pub source: Option<String>,
    pub subtitle: Option<String>,
    pub extra_json: String,
}

pub fn release(item: &Value) -> Option<Release> {
    let slug = item
        .get("slug")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let pan = pan_of(item)?;
    let title = ["title", "share_title", "name"]
        .iter()
        .find_map(|k| {
            item.get(*k)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .unwrap_or("RE0 资源")
        .to_owned();
    let subtitle = [
        joined(item.get("subtitle_language")),
        joined(item.get("subtitle_type")),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" ");
    // `null` when RE0 names no price: Meridian then never unlocks it on its own.
    let points = item.get("unlock_points").and_then(Value::as_u64);
    let unlocked = item
        .get("is_unlocked")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    Some(Release {
        slug: slug.to_owned(),
        title,
        size_bytes: parse_size(item.get("share_size")),
        resolution: joined(item.get("video_resolution")),
        source: joined(item.get("source")),
        subtitle: (!subtitle.is_empty()).then_some(subtitle),
        extra_json:
            json!({ "pan": pan, "unlock_points": points, "unlocked": unlocked, "slug": slug })
                .to_string(),
    })
}

/// Slug of the release a `resolve` payload names.
pub fn slug_of(payload: &Value) -> Option<String> {
    payload
        .get("extra")
        .and_then(|e| e.get("slug"))
        .or_else(|| payload.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Share link (with its access code) or magnet of an unlock reply.
pub fn unlocked_link(data: &Value) -> Result<String, Fail> {
    let item = list_of(data)
        .into_iter()
        .next()
        .unwrap_or_else(|| data.clone());
    if item.get("success") == Some(&Value::Bool(false)) {
        let msg = item
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("RE0 没能解锁这个资源");
        return Err(fail("UNLOCK_FAILED", msg, false));
    }
    let text = |k: &str| {
        item.get(k)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };
    if let Some(full) = text("full_url") {
        return Ok(full.to_owned());
    }
    let url = text("url").ok_or_else(|| fail("BAD_RESPONSE", "RE0 没有返回链接", false))?;
    Ok(match text("access_code") {
        Some(code) if !url.starts_with("magnet:") && !url.contains("password=") => {
            let sep = if url.contains('?') { '&' } else { '?' };
            format!("{url}{sep}password={code}")
        }
        _ => url.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(status: u16, body: Value) -> Reply {
        Reply {
            status,
            retry_after: None,
            body,
        }
    }

    #[test]
    fn relay_base_defaults_and_validates() {
        assert_eq!(relay_base(None).unwrap(), DEFAULT_RELAY);
        assert_eq!(relay_base(Some("  ")).unwrap(), DEFAULT_RELAY);
        assert_eq!(
            relay_base(Some("https://relay.example.org/")).unwrap(),
            "https://relay.example.org"
        );
        assert!(relay_base(Some("relay.example.org")).is_err());
        assert!(relay_base(Some("https://")).is_err());
    }

    #[test]
    fn failures_read_like_re0() {
        let mut r = reply(429, json!({}));
        r.retry_after = Some(30);
        assert_eq!(failure(&r).message, "RE0 请求太频繁，请 30 秒后再试");
        assert!(failure(&r).retryable);
        assert_eq!(failure(&reply(402, json!({}))).code, "INSUFFICIENT_POINTS");
        let reauth = reply(401, json!({ "code": "OPENAPI_REAUTH_REQUIRED" }));
        assert_eq!(failure(&reauth).code, "REAUTH_REQUIRED");
        let relay = reply(401, json!({ "success": false, "message": "实例凭据无效" }));
        assert_eq!(failure(&relay).message, "实例凭据无效");
        assert!(failure(&reply(502, json!({}))).retryable);
        assert!(!reply(200, json!({ "success": false })).ok());
    }

    #[test]
    fn releases_keep_115_and_magnet_only() {
        let items = list_of(&json!([
            { "slug": "a1", "pan_type": "115", "title": "Movie 2160p", "share_size": "1.5 GB",
              "video_resolution": ["2160p"], "subtitle_language": ["简中"], "unlock_points": 5 },
            { "slug": "b2", "pan_type": "quark", "title": "Other" },
            { "slug": "c3", "pan_type": "magnet", "is_unlocked": true },
        ]));
        let found: Vec<Release> = items.iter().filter_map(release).collect();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].size_bytes, Some(1_610_612_736));
        assert_eq!(found[0].resolution.as_deref(), Some("2160p"));
        let extra: Value = serde_json::from_str(&found[0].extra_json).unwrap();
        assert_eq!(extra["unlock_points"], 5);
        assert_eq!(found[1].title, "RE0 资源");
        let extra: Value = serde_json::from_str(&found[1].extra_json).unwrap();
        assert!(extra["unlock_points"].is_null(), "no price is not free");
    }

    #[test]
    fn unlock_reply_becomes_a_link() {
        let share = json!({ "url": "https://115cdn.com/s/abc", "access_code": "x1y2" });
        assert_eq!(
            unlocked_link(&share).unwrap(),
            "https://115cdn.com/s/abc?password=x1y2"
        );
        let full = json!({ "full_url": "https://115cdn.com/s/abc?password=k", "url": "u" });
        assert_eq!(
            unlocked_link(&full).unwrap(),
            "https://115cdn.com/s/abc?password=k"
        );
        let magnet = json!({ "url": "magnet:?xt=urn:btih:abc", "access_code": "zz" });
        assert_eq!(unlocked_link(&magnet).unwrap(), "magnet:?xt=urn:btih:abc");
        let refused = json!({ "success": false, "message": "积分不足" });
        assert_eq!(unlocked_link(&refused).unwrap_err().message, "积分不足");
        assert!(unlocked_link(&json!({})).is_err());
    }

    #[test]
    fn status_token_flag_is_found_at_either_level() {
        assert!(has_access_token(&json!({ "has_access_token": true })));
        assert!(has_access_token(
            &json!({ "data": { "has_access_token": true } })
        ));
        assert!(!has_access_token(&json!({ "success": true })));
    }

    #[test]
    fn resolve_payload_names_its_slug() {
        assert_eq!(
            slug_of(&json!({ "id": "x", "extra": { "slug": "s9" } })).as_deref(),
            Some("s9")
        );
        assert_eq!(slug_of(&json!({ "id": "x" })).as_deref(), Some("x"));
        assert_eq!(slug_of(&json!({})), None);
    }
}
