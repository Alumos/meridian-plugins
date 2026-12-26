#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
//! 动漫花园: reads the search page. The feed has no sizes and repeats every post in full, which
//! makes it many times larger.

use bt_search::{Release, info_hash, magnet, size};
use quick_xml::escape::unescape;

/// 其他, 動畫, 日劇, ＲＡＷ, 特攝 and 季度全集; the others are music, books and games.
const VIDEO: [&str; 6] = ["1", "2", "6", "7", "12", "31"];

/// Text between `from` and `to`, and what follows.
fn between<'a>(text: &'a str, from: &str, to: &str) -> Option<(&'a str, &'a str)> {
    let (_, rest) = text.split_once(from)?;
    rest.split_once(to)
}

/// Text of an HTML fragment, its whitespace collapsed.
fn plain(html: &str) -> String {
    let mut text = String::with_capacity(html.len());
    let mut tag = false;
    for c in html.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            _ if !tag => text.push(c),
            _ => {}
        }
    }
    let text = text.replace("&nbsp;", " ");
    let text = unescape(&text).map_or_else(|_| text.clone(), |t| t.into_owned());
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `None` when the page is not the list of the site.
fn releases(page: &str) -> Option<Vec<Release>> {
    let Some((_, table)) = page.split_once(r#"id="topic_list""#) else {
        return page.contains("沒有可顯示資源").then(Vec::new);
    };
    let rows = table.split_once("</table>").map_or(table, |(rows, _)| rows);
    Some(rows.split("<tr").filter_map(release).collect())
}

fn release(row: &str) -> Option<Release> {
    let (category, _) = between(row, "/topics/list/sort_id/", "\"")?;
    if !VIDEO.contains(&category) {
        return None;
    }
    // Local time, `2026/01/02 03:04`; the column shows days as 今天 and 昨天 first.
    let (date, _) = between(row, "display: none;\">", "<")?;
    let (_, link) = row.split_once("href=\"/topics/view/")?;
    let (title, rest) = between(link, ">", "</a>")?;
    let title = plain(title);
    let (hash, rest) = between(rest, "data-magnet=\"magnet:?xt=urn:btih:", "\"")?;
    let hash = info_hash(hash.split('&').next()?)?;
    let mut cells = rest.split("<td").skip(1).filter_map(|cell| {
        let (cell, _) = cell.split_once("</td>")?;
        Some(plain(cell.split_once('>')?.1))
    });
    Some(Release {
        link: magnet(&hash, &title),
        info_hash: Some(hash),
        size: cells.next().as_deref().and_then(size),
        // Uncounted ones show `-` or 0.
        seeders: cells.next().and_then(|n| n.parse().ok()).filter(|n| *n > 0),
        published: published(date),
        title,
    })
}

fn published(date: &str) -> Option<String> {
    let (day, time) = date.trim().split_once(' ')?;
    Some(format!("{}T{time}:00+08:00", day.replace('/', "-")))
}

#[cfg(target_arch = "wasm32")]
mod guest {
    use bt_search::Release;
    use bt_search::guest::{MediaKind, PluginError, Site, address, fail, get};

    struct Dmhy;

    impl Site for Dmhy {
        const NAME: &'static str = "动漫花园";
        const ORIGINS: &'static [&'static str] = &["https://share.dmhy.org"];

        fn search(keyword: &str, _: Option<MediaKind>) -> Result<Vec<Release>, PluginError> {
            let url = address(
                "https://share.dmhy.org/topics/list",
                &[("keyword", keyword)],
            );
            let page = get::<Self>(&url)?;
            super::releases(&String::from_utf8_lossy(&page))
                .ok_or_else(|| fail("动漫花园没有返回资源列表，可能要求人机验证"))
        }
    }

    bt_search::export_site!(Dmhy);
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

    fn row(category: &str, title: &str, size: &str, seeders: &str) -> String {
        format!(
            r##"<tr class="">
            <td width="98">今天 03:04 <span style="display: none;">2026/01/02 03:04</span></td>
            <td width="6%" align="center"><a class="sort-2" href="/topics/list/sort_id/{category}"><b>類</b></a></td>
            <td class="title"><span class="tag"><a href="/topics/list/team_id/1">示例组</a></span>
              <a href="/topics/view/1_x.html" target="_blank" >
              {title}</a></td>
            <td nowrap="nowrap" align="center"><a class="download-arrow" title="磁力下載" href="magnet:?xt=urn:btih:AAAA&dn=&tr=x">&nbsp;</a>
              <a class="download-xl" data-magnet="magnet:?xt=urn:btih:{HASH}" onclick="x();"><img src="/x.png"></a></td>
            <td nowrap="nowrap" align="center">{size}</td>
            <td nowrap="nowrap" align="center"><span class="btl_1">{seeders}</span></td>
            <td nowrap="nowrap" align="center"><span class="bts_1">0</span></td></tr>"##
        )
    }

    fn page(rows: &str) -> String {
        format!(
            r#"<table class="jmd"></table><table class="tablesorter" id="topic_list"><thead><tr><th>大小</th></tr></thead><tbody>{rows}</tbody></table><tr>"#
        )
    }

    #[test]
    fn reads_the_rows_of_the_list() {
        let title = r#"[示例组] <span class="keyword">星之旅人</span> &amp; 朋友 [01]"#;
        let found = releases(&page(
            &[row("2", title, "1.5GB", "14"), row("31", "合集", "-", "-")].concat(),
        ))
        .unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].title, "[示例组] 星之旅人 & 朋友 [01]");
        assert_eq!(found[0].info_hash.as_deref(), Some(HASH));
        assert!(
            found[0]
                .link
                .starts_with(&format!("magnet:?xt=urn:btih:{HASH}&dn="))
        );
        assert_eq!(found[0].size, Some(1_610_612_736));
        assert_eq!(found[0].seeders, Some(14));
        assert_eq!(
            found[0].published.as_deref(),
            Some("2026-01-02T03:04:00+08:00")
        );
        assert_eq!((found[1].size, found[1].seeders), (None, None));
    }

    #[test]
    fn uncounted_seeders_and_other_categories_are_left_out() {
        let rows = [
            row("2", "片名", "1GB", "0"),
            row("43", "OST", "1GB", "9"),
            row("3", "漫画", "1GB", "9"),
        ]
        .concat();
        let found = releases(&page(&rows)).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].seeders, None);
    }

    #[test]
    fn an_empty_list_is_not_a_failure() {
        assert_eq!(releases("<div>沒有可顯示資源</div>"), Some(vec![]));
        assert_eq!(releases("<title>Just a moment...</title>"), None);
    }
}
