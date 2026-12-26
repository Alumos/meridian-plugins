#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
//! 蜜柑计划: the search feed lists the size, the date and a `.torrent`.

use bt_search::{Release, info_hash, magnet, rss::Item};

/// The torrent file is named after its hash.
fn release(item: Item) -> Option<Release> {
    let link = item.enclosure.or(item.link)?;
    let hash = link
        .rsplit('/')
        .next()
        .and_then(|file| info_hash(file.strip_suffix(".torrent")?));
    Some(Release {
        link: match &hash {
            Some(hash) => magnet(hash, &item.title),
            None => link,
        },
        info_hash: hash,
        size: item.size,
        seeders: None,
        // The site writes local time without saying so.
        published: item
            .published
            .map(|at| format!("{}+08:00", at.trim().split('.').next().unwrap_or_default())),
        title: item.title,
    })
}

#[cfg(target_arch = "wasm32")]
mod guest {
    use bt_search::Release;
    use bt_search::guest::{MediaKind, PluginError, Site, address, config, feed};

    struct Mikan;

    impl Site for Mikan {
        const NAME: &'static str = "蜜柑计划";
        const ORIGINS: &'static [&'static str] = &["https://mikanani.me", "https://mikanime.tv"];

        fn search(keyword: &str, kind: Option<MediaKind>) -> Result<Vec<Release>, PluginError> {
            if kind == Some(MediaKind::Movie) {
                return Ok(vec![]);
            }
            let config = config();
            let base = config
                .get("base_url")
                .and_then(|url| url.as_str())
                .filter(|url| Self::ORIGINS.contains(url))
                .unwrap_or(Self::ORIGINS[0]);
            let url = address(&format!("{base}/RSS/Search"), &[("searchstr", keyword)]);
            Ok(feed::<Self>(&url)?
                .into_iter()
                .filter_map(super::release)
                .collect())
        }
    }

    bt_search::export_site!(Mikan);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_date_and_size_come_from_the_feed() {
        let feed = r#"<rss><channel><item><title>[示例组] 星之旅人 - 01 [1080p]</title>
          <link>https://mikanani.me/Home/Episode/0123456789abcdef0123456789abcdef01234567</link>
          <torrent xmlns="https://mikanani.me/0.1/"><contentLength>1024</contentLength><pubDate>2026-01-02T03:04:05.678</pubDate></torrent>
          <enclosure type="application/x-bittorrent" length="1024" url="https://mikanani.me/Download/20260102/0123456789abcdef0123456789abcdef01234567.torrent"/>
          </item></channel></rss>"#;
        let item = bt_search::rss::read(feed.as_bytes()).unwrap().remove(0);
        let found = release(item).unwrap();
        assert_eq!(
            found.info_hash.as_deref(),
            Some("0123456789abcdef0123456789abcdef01234567")
        );
        assert!(
            found
                .link
                .starts_with("magnet:?xt=urn:btih:0123456789abcdef")
        );
        assert_eq!(found.size, Some(1024));
        assert_eq!(
            found.published.as_deref(),
            Some("2026-01-02T03:04:05+08:00")
        );
    }

    #[test]
    fn a_torrent_named_otherwise_is_read_when_taken() {
        let item = Item {
            title: "x".into(),
            enclosure: Some("https://mikanani.me/Download/1.torrent".into()),
            ..Item::default()
        };
        let found = release(item).unwrap();
        assert_eq!(found.info_hash, None);
        assert_eq!(found.link, "https://mikanani.me/Download/1.torrent");
    }
}
