#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
//! ACG.RIP: the search feed links a `.torrent`; its hash is read once the release is taken.

use bt_search::{Release, rss::Item};

fn release(item: Item) -> Option<Release> {
    Some(Release {
        link: item.enclosure?,
        info_hash: None,
        size: item.size,
        seeders: None,
        published: item.published,
        title: item.title,
    })
}

#[cfg(target_arch = "wasm32")]
mod guest {
    use bt_search::Release;
    use bt_search::guest::{MediaKind, PluginError, Site, address, feed};

    /// Anime, and complete seasons; the others are music, shows and the like.
    const CATEGORIES: [u8; 2] = [1, 5];

    struct AcgRip;

    impl Site for AcgRip {
        const NAME: &'static str = "ACG.RIP";
        const ORIGINS: &'static [&'static str] = &["https://acg.rip"];

        fn search(keyword: &str, _: Option<MediaKind>) -> Result<Vec<Release>, PluginError> {
            let mut found = vec![];
            for category in CATEGORIES {
                let url = address(
                    &format!("https://acg.rip/{category}.xml"),
                    &[("term", keyword)],
                );
                found.extend(feed::<Self>(&url)?.into_iter().filter_map(super::release));
            }
            Ok(found)
        }
    }

    bt_search::export_site!(AcgRip);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_torrent_link_size_and_date() {
        let feed = r#"<rss xmlns:torrent="http://xmlns.ezrss.it/0.1/"><channel><item>
          <title>[示例组] 星之旅人 [01-12][1080p]</title><link>https://acg.rip/t/1</link>
          <pubDate>Fri, 02 Jan 2026 03:04:05 +0000</pubDate>
          <enclosure url="https://acg.rip/t/1.torrent" type="application/x-bittorrent"></enclosure>
          <torrent:contentLength>4096</torrent:contentLength></item></channel></rss>"#;
        let item = bt_search::rss::read(feed.as_bytes()).unwrap().remove(0);
        let found = release(item).unwrap();
        assert_eq!(found.link, "https://acg.rip/t/1.torrent");
        assert_eq!(found.size, Some(4096));
        assert_eq!(
            found.published.as_deref(),
            Some("Fri, 02 Jan 2026 03:04:05 +0000")
        );
    }
}
