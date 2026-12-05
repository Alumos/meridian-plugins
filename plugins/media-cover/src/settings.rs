//! The instance's settings, parsed from the host's config JSON.

use serde_json::Value;

use crate::render::Output;
use crate::styles::{StyleId, Title};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Server {
    Emby,
    Jellyfin,
}

#[derive(Debug)]
pub struct Settings {
    /// `None` rotates through the styles.
    pub style: Option<StyleId>,
    pub output: Output,
    /// Library names to cover; empty means all.
    pub libraries: Vec<String>,
    /// (library name, main title, sub-title).
    pub titles: Vec<(String, String, String)>,
    pub push: Option<Server>,
    pub server_url: String,
}

fn split(raw: &str) -> impl Iterator<Item = &str> {
    raw.split([',', '，', ';', '；', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn default_sub(kind: &str) -> &'static str {
    match kind {
        "movie" => "MOVIES",
        "tv" => "TV SHOWS",
        "anime" => "ANIME",
        _ => "COLLECTION",
    }
}

impl Settings {
    pub fn parse(config: &str) -> Self {
        let config: Value = serde_json::from_str(config).unwrap_or_default();
        let get = |k: &str| {
            config
                .get(k)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_owned()
        };
        let titles = split(&get("titles"))
            .filter_map(|entry| {
                let (name, rest) = entry.split_once('=')?;
                let (main, sub) = rest.split_once('|').unwrap_or((rest, ""));
                Some((
                    name.trim().to_owned(),
                    main.trim().to_owned(),
                    sub.trim().to_owned(),
                ))
            })
            .collect();
        Self {
            style: StyleId::from_key(&get("style")),
            output: if get("output") == "jpeg" {
                Output::Still
            } else {
                Output::Animated
            },
            libraries: split(&get("libraries")).map(str::to_owned).collect(),
            titles,
            push: match get("push").as_str() {
                "emby" => Some(Server::Emby),
                "jellyfin" => Some(Server::Jellyfin),
                _ => None,
            },
            server_url: get("server_url").trim_end_matches('/').to_owned(),
        }
    }

    pub fn covers(&self, library: &str) -> bool {
        self.libraries.is_empty() || self.libraries.iter().any(|l| l == library)
    }

    pub fn title(&self, library: &str, kind: &str) -> Title {
        match self.titles.iter().find(|(name, ..)| name == library) {
            Some((_, main, sub)) => Title {
                main: if main.is_empty() {
                    library.to_owned()
                } else {
                    main.clone()
                },
                sub: sub.clone(),
            },
            None => Title {
                main: library.to_owned(),
                sub: default_sub(kind).to_owned(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_settings() {
        let s = Settings::parse(
            r#"{"style":"diptych","output":"jpeg","libraries":"电影，剧集","titles":"电影=院线|FILMS；剧集=","push":"jellyfin","server_url":"http://jf:8096/"}"#,
        );
        assert_eq!(s.style, Some(StyleId::Diptych));
        assert_eq!(s.output, Output::Still);
        assert!(s.covers("剧集") && !s.covers("动漫"));
        assert_eq!(s.push, Some(Server::Jellyfin));
        assert_eq!(s.server_url, "http://jf:8096");
        let t = s.title("电影", "movie");
        assert_eq!((t.main.as_str(), t.sub.as_str()), ("院线", "FILMS"));
        let t = s.title("剧集", "tv");
        assert_eq!((t.main.as_str(), t.sub.as_str()), ("剧集", ""));
        assert_eq!(s.title("动漫", "anime").sub, "ANIME");
    }

    #[test]
    fn empty_config_rotates_gifs_for_all() {
        let s = Settings::parse("{}");
        assert_eq!(s.style, None);
        assert_eq!(s.output, Output::Animated);
        assert!(s.covers("任意") && s.push.is_none());
    }
}
