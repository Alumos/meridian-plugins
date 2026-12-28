//! What each platform ranks, and how to read it. Order and names are the platform's own; Meridian
//! looks the details up on TMDb.

use serde::Deserialize;
use serde_json::{Value, json};

/// Meridian looks every title up on TMDb, which allows a few a second.
const LENGTH: usize = 30;

pub struct Platform {
    /// Key of its switch in the settings, and the first part of its chart ids.
    pub key: &'static str,
    name: &'static str,
    /// Which ranking of the platform this is.
    note: &'static str,
    charts: &'static [Chart],
}

pub struct Chart {
    id: &'static str,
    name: &'static str,
    /// `movie`, `tv` or `anime`.
    kind: &'static str,
    source: Source,
}

/// Where a ranking is published, with what tells it apart there.
enum Source {
    /// Channel number.
    Iqiyi(u8),
    /// Channel number.
    Tencent(u8),
    /// Page, and the name of the tab or section on it.
    Youku(&'static str, &'static str),
    /// Channel number.
    Mgtv(u8),
    /// Page.
    Bilibili(&'static str),
}

const fn chart(id: &'static str, name: &'static str, kind: &'static str, source: Source) -> Chart {
    Chart {
        id,
        name,
        kind,
        source,
    }
}

pub const PLATFORMS: [Platform; 5] = [
    Platform {
        key: "iqiyi",
        name: "爱奇艺",
        note: "爱奇艺热度榜",
        charts: &[
            chart("tv", "电视剧", "tv", Source::Iqiyi(2)),
            chart("movie", "电影", "movie", Source::Iqiyi(1)),
            chart("variety", "综艺", "tv", Source::Iqiyi(6)),
            chart("anime", "动漫", "anime", Source::Iqiyi(4)),
            chart("documentary", "纪录片", "tv", Source::Iqiyi(3)),
        ],
    },
    Platform {
        key: "tencent",
        name: "腾讯视频",
        note: "腾讯视频热搜榜",
        charts: &[
            chart("tv", "电视剧", "tv", Source::Tencent(2)),
            chart("movie", "电影", "movie", Source::Tencent(1)),
            chart("variety", "综艺", "tv", Source::Tencent(10)),
            chart("anime", "动漫", "anime", Source::Tencent(3)),
            chart("documentary", "纪录片", "tv", Source::Tencent(9)),
        ],
    },
    Platform {
        key: "youku",
        name: "优酷",
        note: "优酷频道页的排行榜",
        charts: &[
            chart(
                "tv",
                "电视剧",
                "tv",
                Source::Youku("channel/webtv/list", "独播榜"),
            ),
            chart(
                "movie",
                "电影",
                "movie",
                Source::Youku("channel/webmovie/list", "热度榜"),
            ),
            chart(
                "variety",
                "综艺",
                "tv",
                Source::Youku("channel/webzy/list", "新热榜"),
            ),
            chart(
                "documentary",
                "纪录片",
                "tv",
                Source::Youku("ku/webdocumentary", "纪录片热度榜"),
            ),
        ],
    },
    Platform {
        key: "mgtv",
        name: "芒果 TV",
        note: "芒果 TV 片库的最热排序",
        charts: &[
            chart("tv", "电视剧", "tv", Source::Mgtv(2)),
            chart("movie", "电影", "movie", Source::Mgtv(3)),
            chart("variety", "综艺", "tv", Source::Mgtv(1)),
            chart("anime", "动漫", "anime", Source::Mgtv(50)),
            chart("documentary", "纪录片", "tv", Source::Mgtv(51)),
        ],
    },
    Platform {
        key: "bilibili",
        name: "哔哩哔哩",
        note: "哔哩哔哩热播榜",
        charts: &[
            chart("anime", "番剧", "anime", Source::Bilibili("anime")),
            chart("guochuang", "国创", "anime", Source::Bilibili("guochuang")),
            chart("tv", "电视剧", "tv", Source::Bilibili("tv")),
            chart("movie", "电影", "movie", Source::Bilibili("movie")),
            chart("variety", "综艺", "tv", Source::Bilibili("variety")),
            chart(
                "documentary",
                "纪录片",
                "tv",
                Source::Bilibili("documentary"),
            ),
        ],
    },
];

pub fn categories(shown: impl Fn(&str) -> bool) -> Vec<Value> {
    PLATFORMS
        .iter()
        .filter(|p| shown(p.key))
        .flat_map(|p| {
            p.charts.iter().map(|c| {
                json!({"id": format!("{}.{}", p.key, c.id), "name": c.name, "group": p.name,
                    "description": p.note})
            })
        })
        .collect()
}

/// The platform's name and the chart behind an id from [`categories`].
pub fn find(id: &str) -> Option<(&'static str, &'static Chart)> {
    let (platform, chart) = id.split_once('.')?;
    let platform = PLATFORMS.iter().find(|p| p.key == platform)?;
    let chart = platform.charts.iter().find(|c| c.id == chart)?;
    Some((platform.name, chart))
}

/// A title as its platform lists it.
#[derive(Default)]
struct Entry {
    title: String,
    year: Option<u16>,
    overview: String,
    poster: String,
    link: String,
}

impl Chart {
    pub fn url(&self) -> String {
        match self.source {
            Source::Iqiyi(channel) => format!(
                "https://mesh.if.iqiyi.com/portal/pcw/rankList/comSecRankList?category_id={channel}&type=heat"
            ),
            Source::Tencent(channel) => format!(
                "https://pbaccess.video.qq.com/trpc.tencentvideohotlistdata.hotlistdata.DoSearchHotListHttp/getSearchHotListHttp?ChannelID={channel}&PageSize={LENGTH}&PageNum=0&SceneID=2"
            ),
            Source::Youku(page, _) => format!("https://www.youku.com/{page}"),
            Source::Mgtv(channel) => format!(
                "https://pianku.api.mgtv.com/rider/list/pcweb/v3?platform=pcweb&channelId={channel}&pn=1&pc={LENGTH}&sort=c2"
            ),
            Source::Bilibili(page) => format!("https://www.bilibili.com/{page}/"),
        }
    }

    /// The chart in the platform's order; `None` when the response is not what it used to be.
    pub fn items(&self, body: &[u8]) -> Option<Vec<Value>> {
        let entries = match self.source {
            Source::Iqiyi(_) => iqiyi(body),
            Source::Tencent(_) => tencent(body),
            Source::Youku(_, name) => youku(body, name),
            Source::Mgtv(_) => mgtv(body),
            Source::Bilibili(_) => bilibili(body),
        }?;
        let items: Vec<_> = entries
            .into_iter()
            .filter(|e| !e.title.trim().is_empty())
            .take(LENGTH)
            .zip(1..)
            .map(|(e, rank)| {
                json!({"title": e.title, "media_kind": self.kind, "rank": rank,
                    "release_year": e.year.filter(|y| (1900..=2100).contains(y)),
                    "overview": e.overview, "poster_url": https(&e.poster),
                    "external_url": https(&e.link)})
            })
            .collect();
        (!items.is_empty()).then_some(items)
    }
}

fn https(url: &str) -> String {
    match url.strip_prefix("http:").unwrap_or(url) {
        rest if rest.starts_with("//") => format!("https:{rest}"),
        rest => rest.to_owned(),
    }
}

fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_owned()
}

fn iqiyi(body: &[u8]) -> Option<Vec<Entry>> {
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
        contents: Vec<Value>,
    }
    let response: Response = serde_json::from_slice(body).ok()?;
    let mut contents: Vec<_> = response
        .data
        .items
        .into_iter()
        .flat_map(|list| list.contents)
        .collect();
    contents.sort_by_key(|e| e["order"].as_u64());
    Some(
        contents
            .iter()
            .map(|e| Entry {
                title: text(e, "title"),
                // Year, genres and cast: `2026 / 悬疑 / …`.
                year: text(e, "tags")
                    .split('/')
                    .next()
                    .and_then(|y| y.trim().parse().ok()),
                overview: text(e, "desc"),
                poster: text(e, "img"),
                link: text(e, "pageUrl"),
            })
            .collect(),
    )
}

fn tencent(body: &[u8]) -> Option<Vec<Entry>> {
    let response: Value = serde_json::from_slice(body).ok()?;
    let list = response
        .pointer("/data/Results/0/Result/ListInfo")?
        .as_array()?;
    Some(
        list.iter()
            .map(|e| Entry {
                title: text(e, "Query"),
                poster: text(e, "HzImgURL"),
                link: e["ID"]
                    .as_str()
                    .filter(|id| !id.is_empty())
                    .map(|id| format!("https://v.qq.com/x/cover/{id}.html"))
                    .unwrap_or_default(),
                ..Entry::default()
            })
            .collect(),
    )
}

/// The ranking called `name`: a tab of the ranking block, or a section of its own.
fn youku(body: &[u8], name: &str) -> Option<Vec<Entry>> {
    let data = page_data(body, "window.__INITIAL_DATA__ =")?;
    let list = data["moduleList"].as_array()?.iter().find_map(|module| {
        let parts = module["components"].as_array()?;
        let tab = module["tabTitle"]
            .as_array()
            .and_then(|tabs| tabs.iter().position(|tab| tab["name"] == name));
        match tab {
            Some(tab) => parts.get(tab),
            None => parts.iter().find(|part| part["title"] == name),
        }?["itemList"]
            .as_array()
    })?;
    Some(
        list.iter()
            .map(|e| Entry {
                title: text(e, "title"),
                poster: text(e, "img"),
                link: match text(e, "link") {
                    link if link.is_empty() => e["action_value"]
                        .as_str()
                        .map(|id| format!("https://v.youku.com/v_nextstage/id_{id}.html"))
                        .unwrap_or_default(),
                    link => link,
                },
                ..Entry::default()
            })
            .collect(),
    )
}

fn mgtv(body: &[u8]) -> Option<Vec<Entry>> {
    let response: Value = serde_json::from_slice(body).ok()?;
    Some(
        response
            .pointer("/data/hitDocs")?
            .as_array()?
            .iter()
            .map(|e| Entry {
                title: text(e, "title"),
                year: text(e, "year").parse().ok(),
                overview: text(e, "story"),
                poster: text(e, "img"),
                link: format!(
                    "https://www.mgtv.com/b/{}/{}.html",
                    text(e, "clipId"),
                    text(e, "playPartId")
                ),
            })
            .collect(),
    )
}

fn bilibili(body: &[u8]) -> Option<Vec<Entry>> {
    let data = page_data(body, "window.__INITIAL_STATE__=")?;
    let list = data
        .pointer("/modules/ext")?
        .as_array()?
        .iter()
        .find(|module| {
            module["title"]
                .as_str()
                .is_some_and(|t| t.contains("热播榜"))
        })?["items"]
        .as_array()?;
    Some(
        list.iter()
            .map(|e| Entry {
                title: text(e, "title"),
                overview: match text(e, "evaluate") {
                    full if full.is_empty() => text(e, "brief"),
                    full => full,
                },
                poster: text(e, "cover"),
                link: text(e, "link")
                    .split('?')
                    .next()
                    .unwrap_or_default()
                    .to_owned(),
                ..Entry::default()
            })
            .collect(),
    )
}

/// The object a page assigns to `variable` for its own scripts.
fn page_data(body: &[u8], variable: &str) -> Option<Value> {
    let page = std::str::from_utf8(body).ok()?;
    let (_, data) = page.split_once(variable)?;
    let (data, _) = data.split_once("</script>")?;
    // The object is JavaScript, which has a value JSON lacks.
    let data = data.replace(":undefined", ":null");
    serde_json::Deserializer::from_str(&data)
        .into_iter()
        .next()?
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(id: &str, body: &str) -> Vec<Value> {
        find(id).unwrap().1.items(body.as_bytes()).unwrap()
    }

    #[test]
    fn every_listed_chart_can_be_fetched() {
        let all = categories(|_| true);
        assert_eq!(all.len(), 25);
        for c in &all {
            let (platform, chart) = find(c["id"].as_str().unwrap()).unwrap();
            assert_eq!(c["group"], platform);
            assert!(chart.url().starts_with("https://"));
        }
        for p in &PLATFORMS {
            assert!(p.charts.iter().any(|c| c.kind == "movie"), "{}", p.name);
        }
        assert!(
            categories(|key| key == "youku")
                .iter()
                .all(|c| c["group"] == "优酷")
        );
        assert!(find("iqiyi.nothing").is_none());
        assert!(find("elsewhere.tv").is_none());
    }

    #[test]
    fn iqiyi_gives_rank_and_year() {
        let body = r#"{"data":{"items":[{"contents":[
            {"title":"某综艺","order":2,"tags":"综艺 / 某某"},
            {"title":"山河旧梦","order":1,"tags":"2026 / 古装 / 某某","desc":"简介",
             "img":"http://pic.example/a.jpg","pageUrl":"http://www.example/v.html"}]}]}}"#;
        let items = items("iqiyi.tv", body);
        assert_eq!(items[0]["title"], "山河旧梦");
        assert_eq!(items[0]["release_year"], 2026);
        assert_eq!(items[0]["poster_url"], "https://pic.example/a.jpg");
        assert_eq!(items[1]["rank"], 2);
        assert!(items[1]["release_year"].is_null());
    }

    #[test]
    fn tencent_keeps_its_order() {
        let body = r#"{"data":{"Results":[{"ChannelID":1,"Result":{"ListInfo":[
            {"Query":"甲片","ID":"abc","HzImgURL":"https://pic.example/a/0"},
            {"Query":"乙片","ID":""}]}}]}}"#;
        let items = items("tencent.movie", body);
        assert_eq!(
            items[0]["external_url"],
            "https://v.qq.com/x/cover/abc.html"
        );
        assert_eq!(items[0]["media_kind"], "movie");
        assert_eq!(
            (&items[1]["title"], &items[1]["rank"]),
            (&json!("乙片"), &json!(2))
        );
        let empty = br#"{"data":{"Results":[]}}"#;
        assert!(find("tencent.tv").unwrap().1.items(empty).is_none());
    }

    #[test]
    fn youku_reads_the_named_ranking() {
        let page = r#"<script>window.__INITIAL_DATA__ ={"moduleList":[{"components":null},
            {"tabTitle":[{"name":"上新榜"},{"name":"热度榜"}],"components":[
                {"itemList":[{"title":"新片"}]},
                {"title":undefined,"itemList":[{"title":"热片","img":"//pic.example/b.jpg","link":"//v.example/1"}]}]}
            ]};</script>"#;
        let ranked = items("youku.movie", page);
        assert_eq!(ranked.len(), 1);
        assert_eq!(ranked[0]["title"], "热片");
        assert_eq!(ranked[0]["external_url"], "https://v.example/1");
        let section = r#"window.__INITIAL_DATA__ ={"moduleList":[{"components":[{"title":"正在热播","itemList":[]},
            {"title":"纪录片热度榜","itemList":[{"title":"某纪录片","action_value":"f0"}]}]}]}</script>"#;
        let ranked = items("youku.documentary", section);
        assert_eq!(
            ranked[0]["external_url"],
            "https://v.youku.com/v_nextstage/id_f0.html"
        );
        assert!(
            find("youku.tv")
                .unwrap()
                .1
                .items(section.as_bytes())
                .is_none()
        );
    }

    #[test]
    fn mgtv_and_bilibili_are_ranked_by_position() {
        let body = r#"{"data":{"hitDocs":[{"title":"甲剧","year":"2026","clipId":"1","playPartId":"2"}]}}"#;
        let ranked = items("mgtv.tv", body);
        assert_eq!(ranked[0]["release_year"], 2026);
        assert_eq!(ranked[0]["external_url"], "https://www.mgtv.com/b/1/2.html");
        let page = r#"<script>window.__INITIAL_STATE__={"modules":{"ext":[{"title":"独家","items":[]},
            {"title":"国创热播榜单","items":[{"title":"甲漫","cover":"//i.example/c.jpg","link":"//b.example/ss1?from=2","brief":"简介"}]}]}};(function(){}())</script>"#;
        let ranked = items("bilibili.guochuang", page);
        assert_eq!(ranked[0]["external_url"], "https://b.example/ss1");
        assert_eq!(ranked[0]["overview"], "简介");
        assert!(find("bilibili.tv").unwrap().1.items(b"<html>").is_none());
    }
}
