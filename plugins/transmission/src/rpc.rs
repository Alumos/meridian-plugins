use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use url::Url;

pub fn rpc_url(base: &str) -> Option<String> {
    let mut url = Url::parse(base).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let path = url.path().trim_end_matches('/');
    let rpc = if path.ends_with("/rpc") {
        path.to_owned()
    } else if path.ends_with("/transmission") {
        format!("{path}/rpc")
    } else {
        format!("{path}/transmission/rpc")
    };
    url.set_path(&rpc);
    Some(url.into())
}

pub fn basic_auth(user: &str, password: &str) -> String {
    format!("Basic {}", STANDARD.encode(format!("{user}:{password}")))
}

pub fn session_header(headers: &[(String, String)]) -> Option<&str> {
    headers
        .iter()
        .find(|(name, value)| {
            name.eq_ignore_ascii_case("X-Transmission-Session-Id")
                && !value.is_empty()
                && value.len() <= 512
                && value.bytes().all(|c| c.is_ascii_graphic())
        })
        .map(|(_, value)| value.as_str())
}

pub fn download_path(base: &str, child: &str) -> Option<String> {
    if child.starts_with('/')
        || child.contains(['\\', '\0'])
        || child.split('/').any(|part| matches!(part, "." | ".."))
    {
        return None;
    }
    if base.is_empty() {
        return child.is_empty().then(String::new);
    }
    let child = child.trim_end_matches('/');
    Some(if child.is_empty() {
        base.to_owned()
    } else {
        format!("{}/{child}", base.trim_end_matches('/'))
    })
}

pub fn added_id(value: &Value) -> Option<String> {
    let torrent = value
        .get("torrent-added")
        .or_else(|| value.get("torrent-duplicate"))?;
    torrent
        .get("hashString")
        .and_then(Value::as_str)
        .filter(|s| s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase)
        .or_else(|| {
            torrent
                .get("id")
                .and_then(Value::as_u64)
                .map(|id| id.to_string())
        })
}

pub fn normalized_status(value: &Value) -> Value {
    let Some(torrent) = value.get("torrents").and_then(|v| v.get(0)) else {
        return json!({"state":"missing"});
    };
    let progress = torrent
        .get("percentDone")
        .and_then(Value::as_f64)
        .unwrap_or(0.0)
        .clamp(0.0, 1.0);
    let error = torrent.get("error").and_then(Value::as_i64).unwrap_or(0);
    let status = torrent.get("status").and_then(Value::as_i64).unwrap_or(0);
    let state = if progress >= 1.0 {
        "done"
    } else if error == 3 {
        "failed"
    } else if status == 4 {
        "downloading"
    } else {
        "waiting"
    };
    json!({"state":state, "progress":progress, "name":torrent.get("name"), "save_path":torrent.get("downloadDir"),
        "error":if error == 3 { Some("Transmission 报告本地下载错误，请在下载器中查看") } else { None }})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rpc_endpoint_and_headers() {
        assert_eq!(
            rpc_url("http://host:9091").as_deref(),
            Some("http://host:9091/transmission/rpc")
        );
        assert_eq!(
            rpc_url("https://host/proxy/transmission/").as_deref(),
            Some("https://host/proxy/transmission/rpc")
        );
        assert!(rpc_url("http://user:pass@host").is_none());
        assert_eq!(basic_auth("u", "p"), "Basic dTpw");
        let headers = vec![("x-transmission-session-id".into(), "token".into())];
        assert_eq!(session_header(&headers), Some("token"));
    }
    #[test]
    fn duplicate_and_download_states() {
        assert_eq!(
            added_id(&json!({"torrent-duplicate":{"id":14}})).as_deref(),
            Some("14")
        );
        assert_eq!(
            normalized_status(&json!({"torrents":[{"status":4,"percentDone":0.2}]}))["state"],
            "downloading"
        );
        assert_eq!(
            normalized_status(&json!({"torrents":[{"status":0,"percentDone":1.0}]}))["state"],
            "done"
        );
        assert_eq!(
            normalized_status(&json!({"torrents":[{"error":3}]}))["state"],
            "failed"
        );
        assert_eq!(
            normalized_status(&json!({"torrents":[]}))["state"],
            "missing"
        );
        assert_eq!(
            download_path("/downloads", "series/one").as_deref(),
            Some("/downloads/series/one")
        );
        assert!(download_path("/downloads", "../outside").is_none());
    }
}
