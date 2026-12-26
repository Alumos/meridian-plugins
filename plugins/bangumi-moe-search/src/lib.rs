#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
//! 萌番组: the site's own JSON search. It always reports zero seeders, so they are left out.

use bt_search::{Release, decimal_size, info_hash, magnet};
use serde::Deserialize;

/// Categories that hold no video.
const OTHER: [&str; 4] = ["Music", "Comic", "Game", "Other"];

#[derive(Deserialize)]
struct Page {
    torrents: Vec<Torrent>,
}

#[derive(Deserialize)]
struct Torrent {
    title: String,
    #[serde(rename = "infoHash")]
    info_hash: String,
    size: Option<String>,
    publish_time: Option<String>,
    category_tag: Option<Tag>,
}

#[derive(Deserialize)]
struct Tag {
    name: String,
}

fn releases(body: &[u8]) -> serde_json::Result<Vec<Release>> {
    let page: Page = serde_json::from_slice(body)?;
    Ok(page.torrents.into_iter().filter_map(release).collect())
}

fn release(torrent: Torrent) -> Option<Release> {
    if torrent
        .category_tag
        .is_some_and(|tag| OTHER.contains(&tag.name.as_str()))
    {
        return None;
    }
    let hash = info_hash(&torrent.info_hash)?;
    Some(Release {
        link: magnet(&hash, &torrent.title),
        info_hash: Some(hash),
        size: torrent.size.as_deref().and_then(decimal_size),
        seeders: None,
        published: torrent.publish_time,
        title: torrent.title,
    })
}

#[cfg(target_arch = "wasm32")]
mod guest {
    use bt_search::Release;
    use bt_search::guest::{MediaKind, PluginError, Site, fail, post_json};
    use serde_json::json;

    struct BangumiMoe;

    impl Site for BangumiMoe {
        const NAME: &'static str = "萌番组";
        const ORIGINS: &'static [&'static str] = &["https://bangumi.moe"];

        fn search(keyword: &str, _: Option<MediaKind>) -> Result<Vec<Release>, PluginError> {
            let body = post_json::<Self>(
                "https://bangumi.moe/api/v2/torrent/search",
                &json!({ "query": keyword, "p": 1 }),
            )?;
            super::releases(&body).map_err(|_| fail("无法读取萌番组的搜索结果"))
        }
    }

    bt_search::export_site!(BangumiMoe);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_torrents_without_the_fake_seeders() {
        let row = |title: &str, tag: &str| {
            format!(
                r#"{{"_id":"1","title":"{title}","seeders":0,"publish_time":"2026-01-02T03:04:05.678Z",
                "infoHash":"0123456789abcdef0123456789abcdef01234567","size":"1.5 GB",
                "category_tag":{{"name":"{tag}","type":"misc"}}}}"#
            )
        };
        let body = format!(
            r#"{{"count":2,"torrents":[{},{}]}}"#,
            row("[示例组] 星之旅人 - 01", "Donga"),
            row("星之旅人 OST", "Music")
        );
        let found = releases(body.as_bytes()).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, "[示例组] 星之旅人 - 01");
        assert_eq!(found[0].seeders, None);
        assert_eq!(found[0].size, Some(1_500_000_000));
        assert_eq!(
            found[0].published.as_deref(),
            Some("2026-01-02T03:04:05.678Z")
        );
        assert!(
            releases(br#"{"count":0,"torrents":[]}"#)
                .unwrap()
                .is_empty()
        );
        assert!(releases(b"<html>").is_err());
    }
}
