//! The API of Quark's TV app, used for one thing: addresses of converted videos that players open
//! without a login. Requests are signed with the app's key; the sign-in is separate from the
//! drive's own and is renewed by the app maker's server.

use std::fmt::Write as _;

use md5::Md5;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::quark::{Fail, encode, fail};

const API: &str = "https://open-api-drive.quark.cn";
pub const TOKEN_URL: &str = "https://api.extscreen.com/quarkdrive/token";
pub const USER_AGENT: &str = "Mozilla/5.0 (Linux; U; Android 13; zh-cn; M2004J7AC Build/UKQ1.231108.001) AppleWebKit/533.1 (KHTML, like Gecko) Mobile Safari/533.1";
pub const CLIENT_ID: &str = "d3194e61504e493eb6222857bccfed94";
const SIGN_KEY: &str = "kw2dvtd7p4t3pjl2d9ed9yc8yej8kw2d";
/// What the app says about itself and the box it runs on.
const APP: [(&str, &str); 10] = [
    ("app_ver", "1.8.2.2"),
    ("device_brand", "Xiaomi"),
    ("platform", "tv"),
    ("device_name", "M2004J7AC"),
    ("device_model", "M2004J7AC"),
    ("build_device", "M2004J7AC"),
    ("build_product", "M2004J7AC"),
    ("device_gpu", "Adreno (TM) 550"),
    ("activity_rect", "{}"),
    ("channel", "GENERAL"),
];

/// The TV sign-in, as kept in the vault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub device: String,
    pub refresh: String,
    pub access: String,
}

pub fn md5_hex(text: &str) -> String {
    hex(&Md5::digest(text.as_bytes()))
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Address and signature headers of a GET request; `now` is in milliseconds.
pub fn request(
    path: &str,
    query: &[(&str, &str)],
    device: &str,
    access: &str,
    now: u128,
) -> (String, Vec<(String, String)>) {
    let req_id = md5_hex(&format!("{device}{now}"));
    let mut url = format!(
        "{API}{path}?req_id={req_id}&access_token={}",
        encode(access)
    );
    let own = [("device_id", device)];
    for (key, value) in own.iter().chain(&APP).chain(query) {
        let _ = write!(url, "&{key}={}", encode(value));
    }
    let sign = hex(&Sha256::digest(format!("GET&{path}&{now}&{SIGN_KEY}")));
    let headers = [
        ("accept", "application/json".to_owned()),
        ("user-agent", USER_AGENT.to_owned()),
        ("x-pan-tm", now.to_string()),
        ("x-pan-token", sign),
        ("x-pan-client-id", CLIENT_ID.to_owned()),
    ];
    (url, headers.map(|(k, v)| (k.to_owned(), v)).into())
}

/// Body for [`TOKEN_URL`]: `key` is `code` after a scan, `refresh_token` later on.
pub fn token_body(key: &str, value: &str, device: &str, now: u128) -> Value {
    let mut body = json!({
        "req_id": md5_hex(&format!("{device}{now}")),
        "device_id": device,
        key: value,
    });
    for (name, value) in APP {
        body[name] = value.into();
    }
    body
}

/// The session in an answer of [`TOKEN_URL`].
pub fn session(answer: &Value, device: &str) -> Result<Session, Fail> {
    let field = |key: &str| {
        answer
            .pointer(&format!("/data/{key}"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    match (field("refresh_token"), field("access_token")) {
        (Some(refresh), Some(access)) => Ok(Session {
            device: device.to_owned(),
            refresh,
            access,
        }),
        _ => {
            let reason = field("error_info")
                .or_else(|| Some(answer.get("message")?.as_str()?.to_owned()))
                .unwrap_or_default();
            Err(fail(
                "AUTH_EXPIRED",
                format!("直链登录没有成功，请重新扫码 {reason}")
                    .trim_end()
                    .to_owned(),
            ))
        }
    }
}

/// What an API answer says went wrong, if anything.
pub fn trouble(answer: &Value) -> Option<String> {
    let number = |key: &str| answer.get(key).and_then(Value::as_i64).unwrap_or(0);
    let info = answer
        .get("error_info")
        .and_then(Value::as_str)
        .unwrap_or_default();
    (answer.is_null() || number("errno") != 0 || number("status") >= 400).then(|| {
        if info.is_empty() {
            format!("夸克没有返回直链（{}）", number("errno"))
        } else {
            info.chars().take(120).collect()
        }
    })
}

/// Whether the access token has to be renewed.
pub fn token_expired(answer: &Value) -> bool {
    let errno = answer.get("errno").and_then(Value::as_i64);
    let info = answer
        .get("error_info")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(errno, Some(10001 | 11001))
        || info.contains("access token")
        || info.contains("access_token")
        || info.contains("token无效")
}

/// Address of the largest version there is, which is the file itself when Quark lists it as `raw`.
/// Often an MP4, sometimes a segment playlist (m3u8); neither needs the sign-in.
pub fn best_video(answer: &Value) -> Option<&str> {
    answer
        .pointer("/data/video_info")?
        .as_array()?
        .iter()
        .filter_map(|v| {
            let url = v.get("url")?.as_str()?;
            let side = |key: &str| v.get(key).and_then(Value::as_u64).unwrap_or(0);
            url.starts_with("http")
                .then(|| (side("width") * side("height"), url))
        })
        .max_by_key(|(pixels, _)| *pixels)
        .map(|(_, url)| url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_requests() {
        let (url, headers) = request("/file", &[("fid", "a b")], "dev", "t+k", 1_700_000_000_000);
        assert!(url.starts_with("https://open-api-drive.quark.cn/file?req_id="));
        assert!(url.contains("&access_token=t%2Bk&device_id=dev&"));
        assert!(url.ends_with("&fid=a%20b"));
        let token = &headers.iter().find(|(k, _)| k == "x-pan-token").unwrap().1;
        assert_eq!(token.len(), 64);
        assert_eq!(md5_hex("abc"), "900150983cd24fb0d6963f7d28e17f72");
    }

    #[test]
    fn reads_sessions() {
        let good = json!({"code": 200, "data": {"refresh_token": "r", "access_token": "a"}});
        assert_eq!(
            session(&good, "d").unwrap(),
            Session {
                device: "d".into(),
                refresh: "r".into(),
                access: "a".into()
            }
        );
        let bad = json!({"code": 200, "data": {"error_info": "refresh token invalid"}});
        assert!(
            session(&bad, "d")
                .unwrap_err()
                .message
                .contains("refresh token invalid")
        );
    }

    #[test]
    fn tells_troubles_apart() {
        assert_eq!(trouble(&json!({"status": 0, "errno": 0, "data": {}})), None);
        assert!(trouble(&Value::Null).is_some());
        let old = json!({"status": -1, "errno": 10001, "error_info": "x"});
        assert!(trouble(&old).is_some() && token_expired(&old));
        assert!(!token_expired(
            &json!({"status": -1, "errno": 5, "error_info": "busy"})
        ));
    }

    #[test]
    fn picks_the_largest_version() {
        let answer = json!({"data": {"video_info": [
            {"resolution": "low", "width": 640, "height": 360, "url": "https://a/low"},
            {"resolution": "4k", "width": 3840, "height": 2160},
            {"resolution": "super", "width": 1920, "height": 1080, "url": "https://a/super"},
        ]}});
        assert_eq!(best_video(&answer), Some("https://a/super"));
        assert_eq!(best_video(&json!({"data": {}})), None);
    }
}
