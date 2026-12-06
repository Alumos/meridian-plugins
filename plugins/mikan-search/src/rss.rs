use quick_xml::{Reader, events::Event};

#[derive(Default, Debug)]
pub struct Item {
    pub title: String,
    pub link: Option<String>,
    pub enclosure: Option<String>,
    pub size: Option<u64>,
}

pub fn read(body: &[u8]) -> Result<Vec<Item>, quick_xml::Error> {
    let mut reader = Reader::from_reader(body);
    let mut items = Vec::new();
    let mut row: Option<Item> = None;
    let mut field = String::new();
    loop {
        match reader.read_event()? {
            Event::Eof => break,
            Event::Start(ref e) if e.local_name().as_ref() == "item" => row = Some(Item::default()),
            Event::Start(ref e) | Event::Empty(ref e) if row.is_some() => {
                field = e.local_name().as_ref().to_owned();
                if field == "enclosure"
                    && let Some(item) = &mut row
                {
                    for attribute in e.attributes().flatten() {
                        if let Ok(val) =
                            attribute.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                        {
                            match attribute.key.local_name().as_ref() {
                                "url" => item.enclosure = Some(val.into_owned()),
                                "length" => item.size = val.parse().ok().filter(|n| *n > 0),
                                _ => {}
                            }
                        }
                    }
                }
            }
            Event::End(ref e) if e.local_name().as_ref() == "item" => {
                if let Some(mut item) = row.take() {
                    item.title = item.title.trim().to_owned();
                    if !item.title.is_empty() {
                        items.push(item);
                    }
                }
                field.clear();
            }
            Event::End(_) => field.clear(),
            Event::Text(text) => {
                if let Some(item) = row.as_mut() {
                    append(item, &field, &text.xml10_content());
                }
            }
            Event::CData(text) => {
                if let Some(item) = row.as_mut() {
                    append(item, &field, &text.xml10_content());
                }
            }
            Event::GeneralRef(reference) => {
                if let Some(item) = row.as_mut() {
                    if let Some(ch) = reference.resolve_char_ref()? {
                        append(item, &field, ch.encode_utf8(&mut [0; 4]));
                    } else if let Some(value) =
                        quick_xml::escape::resolve_predefined_entity(&reference.xml10_content())
                    {
                        append(item, &field, value);
                    }
                }
            }
            _ => {}
        }
        if items.len() >= 100 {
            break;
        }
    }
    Ok(items)
}

fn append(item: &mut Item, field: &str, text: &str) {
    match field {
        "title" => item.title.push_str(text),
        "link" => item.link.get_or_insert_with(String::new).push_str(text),
        "contentLength" if item.size.is_none() => item.size = text.trim().parse().ok(),
        _ => {}
    }
}

pub fn subgroup(title: &str) -> Option<&str> {
    let group = title
        .trim_start()
        .strip_prefix('[')?
        .split_once(']')?
        .0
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
    ["2160p", "1080p", "720p"]
        .into_iter()
        .find(|label| lower.contains(label))
}

pub fn subtitles(title: &str) -> Option<&'static str> {
    ["简日", "繁日", "简中", "繁中", "簡日", "繁體", "简体"]
        .into_iter()
        .find(|label| title.contains(label))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_mikan_fields_and_subgroup() {
        let input = r#"<rss><channel><item><title>[组 A] 片名 &amp; 副标题 1080P 简日</title><link>https://example.test/a</link>
          <torrent><contentLength>200</contentLength></torrent><enclosure url="https://example.test/a.torrent"/></item></channel></rss>"#;
        let rows = read(input.as_bytes()).unwrap();
        let row = &rows[0];
        assert_eq!(row.title, "[组 A] 片名 & 副标题 1080P 简日");
        assert_eq!(row.size, Some(200));
        assert!(row.link.is_some() && row.enclosure.is_some());
        assert_eq!(subgroup(&row.title), Some("组 A"));
        assert!(selected(&row.title, "组 B,组 a"));
        assert!(!selected(&row.title, "组 B"));
        assert_eq!(resolution(&row.title), Some("1080p"));
        assert_eq!(subtitles(&row.title), Some("简日"));
    }
}
