#[cfg(any(test, target_arch = "wasm32"))]
mod charts;

#[cfg(target_arch = "wasm32")]
mod guest {
    wit_bindgen::generate!({ world: "browse-plugin", path: "../../wit" });

    use super::charts::{self, Chart};
    use exports::meridian::plugin::browse::Guest;
    use meridian::plugin::{
        host_config, host_http,
        types::{BrowsePage, HttpRequest, PluginError},
    };
    use serde_json::Value;

    struct Charts;

    fn fail(message: &str) -> PluginError {
        PluginError {
            code: "CHART_UNAVAILABLE".into(),
            message: message.into(),
            retryable: false,
        }
    }

    impl Guest for Charts {
        fn list_categories() -> Result<String, PluginError> {
            let settings: Value =
                serde_json::from_str(&host_config::get_config()).unwrap_or_default();
            let shown = |key: &str| settings.get(key).and_then(Value::as_bool).unwrap_or(true);
            serde_json::to_string(&charts::categories(shown)).map_err(|_| fail("无法列出榜单"))
        }

        fn fetch_category(
            category_id: String,
            cursor: Option<String>,
        ) -> Result<BrowsePage, PluginError> {
            let page = cursor.and_then(|c| c.parse().ok()).unwrap_or(1u32);
            match charts::chart(&category_id, page).ok_or_else(|| fail("未知的榜单"))? {
                Chart::Tmdb(query) => Ok(BrowsePage {
                    items_json: query.to_string(),
                    next_cursor: (page < 20).then(|| (page + 1).to_string()),
                }),
                Chart::Iqiyi { url, kind } => {
                    let res = host_http::send(&HttpRequest {
                        method: "GET".into(),
                        url,
                        headers: vec![(
                            "User-Agent".into(),
                            "Alumos/meridian-plugins (https://github.com/Alumos/meridian-plugins)"
                                .into(),
                        )],
                        body: None,
                        timeout_ms: Some(10_000),
                    })?;
                    if res.status != 200 {
                        return Err(fail("爱奇艺暂未返回榜单"));
                    }
                    let items = charts::iqiyi_items(&res.body, kind)
                        .map_err(|_| fail("无法读取爱奇艺榜单"))?;
                    Ok(BrowsePage {
                        items_json: serde_json::to_string(&items)
                            .map_err(|_| fail("无法展示榜单"))?,
                        next_cursor: None,
                    })
                }
            }
        }
    }
    export!(Charts);
}
