#[cfg(any(test, target_arch = "wasm32"))]
mod bencode;
#[cfg(any(test, target_arch = "wasm32"))]
mod rss;

#[cfg(target_arch = "wasm32")]
mod guest {
    wit_bindgen::generate!({ world: "search-plugin", path: "../../wit" });

    use super::{bencode, rss};
    use exports::meridian::plugin::{search::Guest as Search, ui_actions::Guest as Actions};
    use meridian::plugin::{
        host_config, host_http,
        types::{HttpRequest, PluginError, SearchCandidate, SearchQuery},
    };
    use serde_json::Value;
    use url::Url;

    const ORIGIN: &str = "https://mikanani.me";
    struct Mikan;

    fn fail(message: &str) -> PluginError {
        PluginError {
            code: "MIKAN_UNAVAILABLE".into(),
            message: message.into(),
            retryable: false,
        }
    }

    fn config() -> Value {
        serde_json::from_str(&host_config::get_config()).unwrap_or_default()
    }
    fn origin(cfg: &Value) -> &str {
        match cfg.get("base_url").and_then(Value::as_str) {
            Some("https://mikanime.tv") => "https://mikanime.tv",
            _ => ORIGIN,
        }
    }
    fn get(url: Url) -> Result<Vec<u8>, PluginError> {
        let response = host_http::send(&HttpRequest {
            method: "GET".into(),
            url: url.into(),
            headers: vec![],
            body: None,
            timeout_ms: Some(10_000),
        })?;
        if response.status != 200 {
            return Err(fail(
                "蜜柑计划暂不可访问；如遇到限流或验证，请稍后在站点确认",
            ));
        }
        Ok(response.body)
    }
    fn feed(cfg: &Value, keyword: &str) -> Result<Vec<rss::Item>, PluginError> {
        let mut url = Url::parse(&format!("{}/RSS/Search", origin(cfg)))
            .map_err(|_| fail("蜜柑计划地址无效"))?;
        url.query_pairs_mut().append_pair("searchstr", keyword);
        let body = get(url)?;
        if !body.windows(4).take(1024).any(|w| w == b"<rss") {
            return Err(fail("站点未返回公开 RSS，可能要求验证"));
        }
        rss::read(&body).map_err(|_| fail("无法读取蜜柑计划 RSS"))
    }
    fn allowed_torrent(base: &str, raw: &str) -> Option<Url> {
        let root = Url::parse(base).ok()?;
        let path = root.join(raw.trim()).ok()?;
        (path.origin() == root.origin()
            && path.username().is_empty()
            && path.password().is_none()
            && path.path().ends_with(".torrent"))
        .then_some(path)
    }
    impl Search for Mikan {
        fn search_resources(q: SearchQuery) -> Result<Vec<SearchCandidate>, PluginError> {
            if matches!(q.kind, Some(meridian::plugin::types::MediaKind::Movie))
                || q.keyword.trim().is_empty()
            {
                return Ok(vec![]);
            }
            let config = config();
            let filter = config
                .get("subgroup_filter")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let max = config
                .get("max_results")
                .and_then(Value::as_u64)
                .unwrap_or(20)
                .clamp(1, 30) as usize;
            let cleaned = q
                .keyword
                .split_whitespace()
                .filter(|s| !s.starts_with("{tmdb-") && !s.starts_with("[tmdbid="))
                .collect::<Vec<_>>()
                .join(" ");
            if cleaned.is_empty() {
                return Ok(vec![]);
            }
            Ok(feed(&config, &cleaned)?
                .into_iter()
                .filter_map(|item| {
                    if !rss::selected(&item.title, filter) {
                        return None;
                    }
                    let link = item.enclosure.or(item.link)?;
                    let link: String = if link.starts_with("magnet:?") {
                        link
                    } else {
                        allowed_torrent(origin(&config), &link)?.into()
                    };
                    Some(SearchCandidate {
                        candidate_id: link.clone(),
                        size_bytes: item.size,
                        resolution: rss::resolution(&item.title).map(str::to_owned),
                        source_tag: Some(
                            rss::subgroup(&item.title).unwrap_or("蜜柑计划").to_owned(),
                        ),
                        subtitle_tag: rss::subtitles(&item.title).map(str::to_owned),
                        title: item.title,
                        magnet_or_url: Some(link),
                        share_code: None,
                        extra_json: None,
                    })
                })
                .take(max)
                .collect())
        }
    }
    impl Actions for Mikan {
        fn handle_action(action: String, payload: String) -> Result<String, PluginError> {
            let cfg = config();
            if action == "test" {
                feed(&cfg, "anime")?;
                return Ok("蜜柑计划 RSS 可访问".into());
            }
            if action != "resolve" {
                return Err(fail("未知操作"));
            }
            let value: Value = serde_json::from_str(&payload).map_err(|_| fail("资源参数无效"))?;
            let raw = value
                .get("url")
                .and_then(Value::as_str)
                .ok_or_else(|| fail("没有可用链接"))?;
            if raw.starts_with("magnet:?") {
                return Ok(raw.to_owned());
            }
            let torrent = allowed_torrent(origin(&cfg), raw)
                .ok_or_else(|| fail("仅支持本蜜柑站点提供的种子链接"))?;
            let hash =
                bencode::info_hash(&get(torrent)?).ok_or_else(|| fail("站点未返回有效种子"))?;
            let title = value
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let encoded: String = url::form_urlencoded::byte_serialize(title.as_bytes()).collect();
            Ok(format!("magnet:?xt=urn:btih:{hash}&dn={encoded}"))
        }
    }
    export!(Mikan);
}
