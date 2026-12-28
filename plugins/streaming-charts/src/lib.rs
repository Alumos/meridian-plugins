#[cfg(any(test, target_arch = "wasm32"))]
mod charts;

#[cfg(target_arch = "wasm32")]
mod guest {
    wit_bindgen::generate!({ world: "browse-plugin", path: "../../wit" });

    use super::charts;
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
            _cursor: Option<String>,
        ) -> Result<BrowsePage, PluginError> {
            let (platform, chart) = charts::find(&category_id).ok_or_else(|| fail("未知的榜单"))?;
            let res = host_http::send(&HttpRequest {
                method: "GET".into(),
                url: chart.url(),
                headers: vec![(
                    "User-Agent".into(),
                    "Mozilla/5.0 (compatible; meridian-plugins; +https://github.com/Alumos/meridian-plugins)"
                        .into(),
                )],
                body: None,
                timeout_ms: Some(10_000),
            })?;
            if res.status != 200 {
                return Err(fail(&format!("{platform}没有返回榜单（{}）", res.status)));
            }
            let items = chart
                .items(&res.body)
                .ok_or_else(|| fail(&format!("{platform}的榜单暂时读不到")))?;
            Ok(BrowsePage {
                items_json: serde_json::to_string(&items).map_err(|_| fail("无法展示榜单"))?,
                next_cursor: None,
            })
        }
    }
    export!(Charts);
}
