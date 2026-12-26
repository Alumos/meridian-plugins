#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
//! 末日动漫: the search feed carries magnets; the size is only in the description.

use bt_search::{Release, magnet, magnet_hash, rss::Item, size};

/// Categories that hold no video.
const OTHER: [&str; 5] = ["音樂", "漫畫", "出版品", "遊戲", "周邊"];

fn release(item: Item) -> Option<Release> {
    let category = item.category.unwrap_or_default();
    if OTHER.iter().any(|other| category.contains(other)) {
        return None;
    }
    let hash = magnet_hash(&item.enclosure?)?;
    Some(Release {
        link: magnet(&hash, &item.title),
        info_hash: Some(hash),
        // `<a …>name</a> | 7.6GB | category | <a …>hash</a>`
        size: item
            .description
            .and_then(|text| size(text.rsplit(" | ").nth(2)?)),
        seeders: None,
        published: item.published,
        title: item.title,
    })
}

#[cfg(target_arch = "wasm32")]
mod guest {
    use bt_search::Release;
    use bt_search::guest::{MediaKind, PluginError, Site, address, feed};

    struct AcgnX;

    impl Site for AcgnX {
        const NAME: &'static str = "末日动漫";
        const ORIGINS: &'static [&'static str] = &["https://share.acgnx.se"];

        fn search(keyword: &str, _: Option<MediaKind>) -> Result<Vec<Release>, PluginError> {
            let url = address("https://share.acgnx.se/rss.xml", &[("keyword", keyword)]);
            Ok(feed::<Self>(&url)?
                .into_iter()
                .filter_map(super::release)
                .collect())
        }
    }

    bt_search::export_site!(AcgnX);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(category: &str) -> Option<Release> {
        let feed = format!(
            r#"<rss><channel><item><title><![CDATA[[示例组] 星之旅人 | Star Traveller [01]]]></title>
            <description><![CDATA[<a href="https://share.acgnx.se/show-1.html">someone | [示例组] 星之旅人 | Star Traveller [01]</a> | 1.5GB | {category} | <a href="magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567">0123456789abcdef0123456789abcdef01234567</a>]]></description>
            <enclosure url="magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567" length="1" type="application/x-bittorrent" />
            <pubDate>Fri, 02 Jan 2026 03:04:05 +0800</pubDate>
            <category domain="https://share.acgnx.se/sort-1-1.html"><![CDATA[{category}]]></category></item></channel></rss>"#
        );
        release(bt_search::rss::read(feed.as_bytes()).unwrap().remove(0))
    }

    #[test]
    fn size_is_read_from_the_description() {
        let found = read("動畫").unwrap();
        assert_eq!(found.title, "[示例组] 星之旅人 | Star Traveller [01]");
        assert_eq!(found.size, Some(1_610_612_736));
        assert!(
            found
                .link
                .starts_with("magnet:?xt=urn:btih:0123456789abcdef")
        );
    }

    #[test]
    fn music_and_books_are_left_out() {
        assert_eq!(read("動漫音樂"), None);
        assert_eq!(read("出版品"), None);
    }
}
