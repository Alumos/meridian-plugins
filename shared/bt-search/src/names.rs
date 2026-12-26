//! What fansubs write into a release name.

pub fn subgroup(title: &str) -> Option<&str> {
    let title = title.trim_start();
    let group = match title.strip_prefix('[') {
        Some(rest) => rest.split_once(']')?.0,
        None => title.strip_prefix('【')?.split_once('】')?.0,
    }
    .trim();
    (!group.is_empty()).then_some(group)
}

pub fn selected(title: &str, filter: &str) -> bool {
    let words = filter
        .split([',', '，'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    if words.is_empty() {
        return true;
    }
    let group = subgroup(title).unwrap_or_default().to_lowercase();
    words
        .iter()
        .any(|word| group.contains(&word.to_lowercase()))
}

pub fn resolution(title: &str) -> Option<&'static str> {
    let lower = title.to_ascii_lowercase();
    [
        ("2160p", "3840x2160"),
        ("1080p", "1920x1080"),
        ("720p", "1280x720"),
    ]
    .into_iter()
    .find(|(label, frame)| lower.contains(label) || lower.contains(frame))
    .map(|(label, _)| label)
}

pub fn subtitles(title: &str) -> Option<&'static str> {
    [
        "简繁日",
        "簡繁日",
        "简繁",
        "簡繁",
        "简日",
        "簡日",
        "繁日",
        "简中",
        "繁中",
        "简体",
        "繁體",
    ]
    .into_iter()
    .find(|label| title.contains(label))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_group_resolution_and_subtitles() {
        let title = "[组 A] 片名 1080P 简日";
        assert_eq!(subgroup(title), Some("组 A"));
        assert_eq!(subgroup("【组 B】★新番★[片名]"), Some("组 B"));
        assert_eq!(subgroup("片名 [01]"), None);
        assert!(selected(title, "组 B,组 a"));
        assert!(!selected(title, "组 B"));
        assert!(selected(title, ""));
        assert_eq!(resolution(title), Some("1080p"));
        assert_eq!(subtitles(title), Some("简日"));
        assert_eq!(subtitles("片名 [简繁日内封]"), Some("简繁日"));
        assert_eq!(resolution("片名 (Web 3840x2160 HEVC)"), Some("2160p"));
    }
}
