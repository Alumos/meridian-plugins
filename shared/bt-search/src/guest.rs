//! The plugin side: settings, requests and the exported interfaces, the same for every site.

wit_bindgen::generate!({
    world: "search-plugin",
    path: "../../wit",
    pub_export_macro: true,
    default_bindings_module: "bt_search::guest",
});

use std::marker::PhantomData;

use exports::meridian::plugin::{search, ui_actions};
use meridian::plugin::host_config;
use meridian::plugin::host_http::{self, HttpRequest};
use meridian::plugin::types::{SearchCandidate, SearchQuery};
use serde_json::{Value, json};
use url::Url;

pub use meridian::plugin::types::{MediaKind, PluginError};

use crate::{Release, bencode, magnet, names};

const DEFAULT_RESULTS: u64 = 50;
const MAX_RESULTS: u64 = 100;
/// Some of these sites answer from another domain of theirs.
const MAX_REDIRECTS: usize = 2;

/// A public BT site.
pub trait Site {
    /// Shown in messages.
    const NAME: &'static str;
    /// Origins `.torrent` files may come from.
    const ORIGINS: &'static [&'static str];

    /// Releases under `keyword`, newest first.
    fn search(keyword: &str, kind: Option<MediaKind>) -> Result<Vec<Release>, PluginError>;
}

/// Exports the search plugin of a [`Site`].
#[macro_export]
macro_rules! export_site {
    ($site:ty) => {
        type Exported = $crate::guest::Plugin<$site>;
        $crate::guest::export!(Exported with_types_in $crate::guest);
    };
}

pub fn fail(message: impl Into<String>) -> PluginError {
    PluginError {
        code: "SITE_UNAVAILABLE".into(),
        message: message.into(),
        retryable: false,
    }
}

/// The instance's settings.
pub fn config() -> Value {
    serde_json::from_str(&host_config::get_config()).unwrap_or_default()
}

/// `url` with `query` appended.
pub fn address(url: &str, query: &[(&str, &str)]) -> String {
    match Url::parse_with_params(url, query) {
        Ok(url) => url.into(),
        Err(_) => url.to_owned(),
    }
}

pub fn get<S: Site>(url: &str) -> Result<Vec<u8>, PluginError> {
    request::<S>("GET", url, None)
}

pub fn post_json<S: Site>(url: &str, body: &Value) -> Result<Vec<u8>, PluginError> {
    request::<S>("POST", url, Some(body.to_string().into_bytes()))
}

fn request<S: Site>(
    method: &str,
    url: &str,
    body: Option<Vec<u8>>,
) -> Result<Vec<u8>, PluginError> {
    let mut url = Url::parse(url).map_err(|_| fail("地址无效"))?;
    for _ in 0..=MAX_REDIRECTS {
        let mut headers = vec![];
        if body.is_some() {
            headers.push(("Content-Type".to_owned(), "application/json".to_owned()));
        }
        // The host refuses domains the plugin did not ask for, also after a redirect.
        let response = host_http::send(&HttpRequest {
            method: method.into(),
            url: url.to_string(),
            headers,
            body: body.clone(),
            timeout_ms: Some(15_000),
        })?;
        match response.status {
            200 => return Ok(response.body),
            301 | 302 | 303 | 307 | 308 => {
                url = response
                    .headers
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case("location"))
                    .and_then(|(_, to)| url.join(to).ok())
                    .ok_or_else(|| fail(format!("{}返回了无效的跳转", S::NAME)))?;
            }
            403 | 429 | 503 => {
                return Err(fail(format!(
                    "{}拒绝了请求（{}），可能在限流或要求人机验证",
                    S::NAME,
                    response.status
                )));
            }
            status => return Err(fail(format!("{}返回 {status}", S::NAME))),
        }
    }
    Err(fail(format!("{}跳转次数过多", S::NAME)))
}

/// The entries of an RSS feed.
pub fn feed<S: Site>(url: &str) -> Result<Vec<crate::rss::Item>, PluginError> {
    let body = get::<S>(url)?;
    if !body.windows(4).take(1024).any(|w| w == b"<rss") {
        return Err(fail(format!("{}没有返回 RSS，可能要求人机验证", S::NAME)));
    }
    crate::rss::read(&body).map_err(|_| fail(format!("无法读取{}的 RSS", S::NAME)))
}

/// `raw` when it is a `.torrent` on the site itself.
fn torrent<S: Site>(raw: &str) -> Option<Url> {
    let url = Url::parse(raw.trim()).ok()?;
    let origin = url.origin().ascii_serialization();
    (S::ORIGINS.contains(&origin.as_str())
        && url.username().is_empty()
        && url.password().is_none()
        && url.path().ends_with(".torrent"))
    .then_some(url)
}

/// Folder tags Meridian adds to names mean nothing to these sites.
fn keyword(raw: &str) -> String {
    raw.split_whitespace()
        .filter(|s| !s.starts_with("{tmdb-") && !s.starts_with("[tmdbid="))
        .collect::<Vec<_>>()
        .join(" ")
}

pub struct Plugin<S>(PhantomData<S>);

impl<S: Site> search::Guest for Plugin<S> {
    fn search_resources(q: SearchQuery) -> Result<Vec<SearchCandidate>, PluginError> {
        let keyword = keyword(&q.keyword);
        if keyword.is_empty() {
            return Ok(vec![]);
        }
        let config = config();
        let groups = config
            .get("subgroup_filter")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let max = config
            .get("max_results")
            .and_then(Value::as_u64)
            .unwrap_or(DEFAULT_RESULTS)
            .clamp(1, MAX_RESULTS) as usize;
        Ok(S::search(&keyword, q.kind)?
            .into_iter()
            .filter(|r| r.link.starts_with("magnet:?") || torrent::<S>(&r.link).is_some())
            .filter(|r| names::selected(&r.title, groups))
            .take(max)
            .map(|r| SearchCandidate {
                candidate_id: r.info_hash.clone().unwrap_or_else(|| r.link.clone()),
                size_bytes: r.size,
                resolution: names::resolution(&r.title).map(str::to_owned),
                source_tag: Some(names::subgroup(&r.title).unwrap_or(S::NAME).to_owned()),
                subtitle_tag: names::subtitles(&r.title).map(str::to_owned),
                title: r.title,
                magnet_or_url: Some(r.link),
                share_code: None,
                extra_json: Some(
                    json!({
                        "info_hash": r.info_hash,
                        "seeders": r.seeders,
                        "published": r.published,
                    })
                    .to_string(),
                ),
            })
            .collect())
    }
}

impl<S: Site> ui_actions::Guest for Plugin<S> {
    fn handle_action(action: String, payload: String) -> Result<String, PluginError> {
        match action.as_str() {
            "test" => {
                let found = S::search("1080p", None)?;
                if found.is_empty() {
                    return Err(fail(format!("{}可以访问，但没有返回资源", S::NAME)));
                }
                Ok(format!("{}可以访问", S::NAME))
            }
            "resolve" => {
                let value: Value =
                    serde_json::from_str(&payload).map_err(|_| fail("资源参数无效"))?;
                let text = |key| value.get(key).and_then(Value::as_str).unwrap_or_default();
                let link = text("url");
                if link.starts_with("magnet:?") {
                    return Ok(link.to_owned());
                }
                let url = torrent::<S>(link)
                    .ok_or_else(|| fail(format!("不是{}提供的种子链接", S::NAME)))?;
                let hash = bencode::info_hash(&get::<S>(url.as_str())?)
                    .ok_or_else(|| fail(format!("{}没有返回有效的种子", S::NAME)))?;
                Ok(magnet(&hash, text("title")))
            }
            _ => Err(fail("未知操作")),
        }
    }
}
