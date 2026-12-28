use serde::Deserialize;
use serde_json::{Value, json};

/// Genres on TMDb.
const ANIMATION: u32 = 16;
const DOCUMENTARY: u32 = 99;
const REALITY: u32 = 10764;
const TALK: u32 = 10767;
/// Without it, old series that are always popular fill the charts.
const RECENT_DAYS: u16 = 180;

pub struct Platform {
    /// Key of its switch in the settings, and the first part of its chart ids.
    pub key: &'static str,
    name: &'static str,
    source: Source,
}

enum Source {
    /// Its own ranking: chart id, name, media kind, channel number.
    Iqiyi(&'static [(&'static str, &'static str, &'static str, u8)]),
    /// Popular titles of this network on TMDb.
    Tmdb(u32),
}

pub const PLATFORMS: [Platform; 5] = [
    Platform {
        key: "iqiyi",
        name: "爱奇艺",
        source: Source::Iqiyi(&[
            ("tv", "电视剧", "tv", 2),
            ("movie", "电影", "movie", 1),
            ("variety", "综艺", "tv", 6),
            ("anime", "动漫", "anime", 4),
            ("documentary", "纪录片", "tv", 3),
        ]),
    },
    Platform {
        key: "tencent",
        name: "腾讯视频",
        source: Source::Tmdb(2007),
    },
    Platform {
        key: "youku",
        name: "优酷",
        source: Source::Tmdb(1419),
    },
    Platform {
        key: "mgtv",
        name: "芒果 TV",
        source: Source::Tmdb(1631),
    },
    Platform {
        key: "bilibili",
        name: "哔哩哔哩",
        source: Source::Tmdb(1605),
    },
];

const TMDB_CHARTS: [(&str, &str); 3] = [("tv", "剧集"), ("variety", "综艺"), ("anime", "动漫")];

pub fn categories(shown: impl Fn(&str) -> bool) -> Vec<Value> {
    let category = |p: &Platform, chart: &str, name: &str, description: &str| json!({"id": format!("{}.{chart}", p.key), "name": name, "group": p.name, "description": description});
    PLATFORMS
        .iter()
        .filter(|p| shown(p.key))
        .flat_map(|p| match p.source {
            Source::Iqiyi(charts) => charts
                .iter()
                .map(|(id, name, ..)| category(p, id, name, "爱奇艺站内热度榜，每天多次更新"))
                .collect::<Vec<_>>(),
            Source::Tmdb(_) => TMDB_CHARTS
                .iter()
                .map(|(id, name)| category(p, id, name, "近半年有更新的作品，按 TMDb 热度排名"))
                .collect(),
        })
        .collect()
}

/// Where the titles of a chart come from.
#[derive(Debug, PartialEq)]
pub enum Chart {
    Iqiyi {
        url: String,
        kind: &'static str,
    },
    /// Meridian looks these up on TMDb itself.
    Tmdb(Value),
}

pub fn chart(id: &str, page: u32) -> Option<Chart> {
    let (platform, chart) = id.split_once('.')?;
    match PLATFORMS.iter().find(|p| p.key == platform)?.source {
        Source::Iqiyi(charts) => {
            let (.., kind, channel) = charts.iter().find(|c| c.0 == chart)?;
            Some(Chart::Iqiyi {
                url: format!(
                    "https://mesh.if.iqiyi.com/portal/pcw/rankList/comSecRankList?category_id={channel}&type=heat"
                ),
                kind,
            })
        }
        Source::Tmdb(network) => {
            let mut query = json!({"kind": "tv", "networks": [network],
                "aired_within_days": RECENT_DAYS, "page": page});
            match chart {
                "tv" => query["without_genres"] = json!([ANIMATION, DOCUMENTARY, REALITY, TALK]),
                "variety" => query["genre"] = json!(REALITY),
                "anime" => query["kind"] = json!("anime"),
                _ => return None,
            }
            Some(Chart::Tmdb(json!({"tmdb": query})))
        }
    }
}

#[derive(Deserialize)]
struct Response {
    data: Data,
}
#[derive(Deserialize)]
struct Data {
    items: Vec<List>,
}
#[derive(Deserialize)]
struct List {
    #[serde(default)]
    contents: Vec<Entry>,
}
#[derive(Deserialize)]
struct Entry {
    title: String,
    order: u32,
    /// Year, genres and cast: `2026 / 悬疑 / …`.
    #[serde(default)]
    tags: String,
    #[serde(default)]
    desc: String,
    #[serde(default)]
    img: String,
    #[serde(default, rename = "pageUrl")]
    page_url: String,
}

/// Name, year and rank decide which work it is; the rest is shown only if TMDb does not know it.
pub fn iqiyi_items(body: &[u8], kind: &str) -> serde_json::Result<Vec<Value>> {
    let response: Response = serde_json::from_slice(body)?;
    let https = |url: String| url.replacen("http://", "https://", 1);
    Ok(response
        .data
        .items
        .into_iter()
        .flat_map(|list| list.contents)
        .map(|e| {
            let year = e
                .tags
                .split('/')
                .next()
                .and_then(|y| y.trim().parse::<u16>().ok());
            json!({"title": e.title, "media_kind": kind, "rank": e.order,
                "release_year": year.filter(|y| (1900..=2100).contains(y)),
                "overview": e.desc, "poster_url": https(e.img), "external_url": https(e.page_url)})
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_listed_chart_can_be_fetched() {
        let all = categories(|_| true);
        assert_eq!(all.len(), 17);
        for c in &all {
            assert!(chart(c["id"].as_str().unwrap(), 1).is_some(), "{c}");
        }
        assert!(
            categories(|key| key == "youku")
                .iter()
                .all(|c| c["group"] == "优酷")
        );
        assert_eq!(chart("iqiyi.nothing", 1), None);
        assert_eq!(chart("elsewhere.tv", 1), None);
    }

    #[test]
    fn reads_rank_and_year() {
        let body = r#"{"code":0,"data":{"items":[{"name":"榜单","contents":[
            {"title":"山河旧梦","order":1,"tags":"2026 / 古装 / 某某","desc":"简介",
             "img":"http://pic.example/a.jpg","pageUrl":"http://www.example/v.html"},
            {"title":"某综艺","order":2,"tags":"综艺 / 某某"}]}]}}"#;
        let items = iqiyi_items(body.as_bytes(), "tv").unwrap();
        assert_eq!(items[0]["release_year"], 2026);
        assert_eq!(items[0]["poster_url"], "https://pic.example/a.jpg");
        assert_eq!(items[1]["rank"], 2);
        assert!(items[1]["release_year"].is_null());
        assert!(iqiyi_items(b"<html>", "tv").is_err());
    }
}
