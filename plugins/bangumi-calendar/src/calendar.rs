use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;

pub const DAY_NAMES: [&str; 7] = ["周一", "周二", "周三", "周四", "周五", "周六", "周日"];

#[derive(Deserialize)]
struct Day {
    weekday: Weekday,
    #[serde(default)]
    items: Vec<Subject>,
}
#[derive(Deserialize)]
struct Weekday {
    id: u8,
}
#[derive(Deserialize)]
struct Subject {
    id: u64,
    name: String,
    #[serde(default)]
    name_cn: String,
    air_date: Option<String>,
    rating: Option<Rating>,
    images: Option<Images>,
}
#[derive(Deserialize)]
struct Rating {
    score: Option<f32>,
}
#[derive(Deserialize)]
struct Images {
    large: Option<String>,
    common: Option<String>,
}

pub fn items(
    body: &[u8],
    day: Option<u8>,
    unrated: bool,
    limit: usize,
) -> serde_json::Result<Vec<Value>> {
    let mut days: Vec<Day> = serde_json::from_slice(body)?;
    days.sort_by_key(|d| d.weekday.id);
    let mut seen = HashSet::new();
    Ok(days.into_iter().filter(|d| day.is_none_or(|n| n == d.weekday.id)).flat_map(|d| {
        let label = DAY_NAMES.get(usize::from(d.weekday.id.saturating_sub(1))).copied().unwrap_or("播出时间待定");
        d.items.into_iter().map(move |s| (label, s))
    }).filter_map(|(label, s)| {
        let score = s.rating.and_then(|r| r.score).filter(|n| *n > 0.0 && *n <= 10.0);
        let title = if s.name_cn.trim().is_empty() { s.name.trim() } else { s.name_cn.trim() };
        if s.id == 0 || title.is_empty() || (!unrated && score.is_none()) || !seen.insert(s.id) { return None; }
        let date = s.air_date.as_deref().filter(|date| !date.is_empty() && *date != "0000-00-00");
        let year = date.and_then(|date| date.get(..4)?.parse::<u16>().ok()).filter(|n| (1900..=2100).contains(n));
        Some(json!({"title":title, "original_title":s.name, "media_kind":"anime", "release_year":year,
            "vote_average":score, "bangumi_id":s.id, "poster_url":s.images.and_then(|i| i.large.or(i.common)),
            "external_url":format!("https://bgm.tv/subject/{}", s.id),
            "overview":date.map_or_else(|| format!("{label}播出"), |date| format!("{label}播出 · 首播 {date}")) }))
    }).take(limit).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filters_day_and_rating_and_uses_original_name_if_needed() {
        let fixture = br#"[{"weekday":{"id":2},"items":[{"id":2,"name":"Other"}]},
            {"weekday":{"id":1},"items":[{"id":1,"name":"Original","name_cn":"","air_date":"2026-01-12","rating":{"score":8.0}}]}]"#;
        let monday = items(fixture, Some(1), false, 40).unwrap();
        assert_eq!(monday.len(), 1);
        assert_eq!(monday[0]["title"], "Original");
        assert_eq!(monday[0]["release_year"], 2026);
        assert_eq!(items(fixture, None, true, 40).unwrap().len(), 2);
        assert_eq!(items(fixture, None, false, 40).unwrap().len(), 1);
    }
}
