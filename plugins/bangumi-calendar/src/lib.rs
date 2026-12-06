#[cfg(any(test, target_arch = "wasm32"))]
mod calendar;

#[cfg(target_arch = "wasm32")]
mod guest {
    wit_bindgen::generate!({ world: "browse-plugin", path: "../../wit" });

    use super::calendar::{self, DAY_NAMES};
    use exports::meridian::plugin::browse::Guest;
    use meridian::plugin::{
        host_config, host_http,
        types::{BrowsePage, HttpRequest, PluginError},
    };
    use serde_json::{Value, json};

    struct Calendar;

    fn fail(message: &str) -> PluginError {
        PluginError {
            code: "CALENDAR_UNAVAILABLE".into(),
            message: message.into(),
            retryable: false,
        }
    }

    impl Guest for Calendar {
        fn list_categories() -> Result<String, PluginError> {
            let mut categories = vec![json!({"id":"all", "name":"本周新番"})];
            categories.extend(
                DAY_NAMES
                    .iter()
                    .enumerate()
                    .map(|(i, day)| json!({"id":(i + 1).to_string(), "name":day})),
            );
            serde_json::to_string(&categories).map_err(|_| fail("无法读取新番分类"))
        }

        fn fetch_category(
            category_id: String,
            cursor: Option<String>,
        ) -> Result<BrowsePage, PluginError> {
            if cursor.is_some() {
                return Ok(BrowsePage {
                    items_json: "[]".into(),
                    next_cursor: None,
                });
            }
            let day = if category_id == "all" {
                None
            } else {
                Some(
                    category_id
                        .parse::<u8>()
                        .ok()
                        .filter(|n| (1..=7).contains(n))
                        .ok_or_else(|| fail("未知的新番分类"))?,
                )
            };
            let settings: Value =
                serde_json::from_str(&host_config::get_config()).unwrap_or_default();
            let unrated = settings
                .get("include_unrated")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let limit = settings
                .get("max_items")
                .and_then(Value::as_u64)
                .unwrap_or(40)
                .clamp(1, 100) as usize;
            let res = host_http::send(&HttpRequest {
                method: "GET".into(),
                url: "https://api.bgm.tv/calendar".into(),
                headers: vec![(
                    "User-Agent".into(),
                    "Alumos/meridian-plugins (https://github.com/Alumos/meridian-plugins)".into(),
                )],
                body: None,
                timeout_ms: Some(10_000),
            })?;
            if res.status != 200 {
                return Err(fail("Bangumi 暂未返回新番日历"));
            }
            let items = calendar::items(&res.body, day, unrated, limit)
                .map_err(|_| fail("无法读取 Bangumi 日历数据"))?;
            Ok(BrowsePage {
                items_json: serde_json::to_string(&items).map_err(|_| fail("无法展示新番"))?,
                next_cursor: None,
            })
        }
    }
    export!(Calendar);
}
