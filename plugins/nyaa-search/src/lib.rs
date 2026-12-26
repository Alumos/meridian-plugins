#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
//! Nyaa: the search feed lists the hash, the size and the seeders.

use bt_search::{Release, info_hash, magnet, rss::Item, size};

/// The site's own tracker, first in the magnets it shows.
const TRACKER: &str = "&tr=http%3A%2F%2Fnyaa.tracker.wf%3A7777%2Fannounce";

fn release(item: Item) -> Option<Release> {
    let hash = info_hash(&item.info_hash?)?;
    Some(Release {
        link: magnet(&hash, &item.title) + TRACKER,
        info_hash: Some(hash),
        size: item.size_text.as_deref().and_then(size),
        seeders: item.seeders,
        published: item.published,
        title: item.title,
    })
}

#[cfg(target_arch = "wasm32")]
mod guest {
    use bt_search::Release;
    use bt_search::guest::{MediaKind, PluginError, Site, address, feed};

    struct Nyaa;

    impl Site for Nyaa {
        const NAME: &'static str = "Nyaa";
        const ORIGINS: &'static [&'static str] = &["https://nyaa.si"];

        fn search(keyword: &str, _: Option<MediaKind>) -> Result<Vec<Release>, PluginError> {
            // Category 1_0 is anime.
            let url = address(
                "https://nyaa.si/",
                &[("page", "rss"), ("c", "1_0"), ("f", "0"), ("q", keyword)],
            );
            Ok(feed::<Self>(&url)?
                .into_iter()
                .filter_map(super::release)
                .collect())
        }
    }

    bt_search::export_site!(Nyaa);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_hash_size_seeders_and_date() {
        let feed = r#"<rss xmlns:nyaa="https://nyaa.si/xmlns/nyaa"><channel><item>
          <title>[Example] Star Traveller - 01 (1080p)</title>
          <link>https://nyaa.si/download/1.torrent</link>
          <pubDate>Fri, 02 Jan 2026 03:04:05 -0000</pubDate>
          <nyaa:seeders>35</nyaa:seeders><nyaa:leechers>2</nyaa:leechers>
          <nyaa:infoHash>0123456789ABCDEF0123456789abcdef01234567</nyaa:infoHash>
          <nyaa:size>1.5 GiB</nyaa:size><description><![CDATA[x | 9 GiB]]></description>
          </item></channel></rss>"#;
        let item = bt_search::rss::read(feed.as_bytes()).unwrap().remove(0);
        let found = release(item).unwrap();
        assert_eq!(
            found.link,
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567\
             &dn=%5BExample%5D%20Star%20Traveller%20-%2001%20%281080p%29\
             &tr=http%3A%2F%2Fnyaa.tracker.wf%3A7777%2Fannounce"
        );
        assert_eq!(found.size, Some(1_610_612_736));
        assert_eq!(found.seeders, Some(35));
        assert_eq!(
            found.published.as_deref(),
            Some("Fri, 02 Jan 2026 03:04:05 -0000")
        );
    }
}
