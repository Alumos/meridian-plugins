use quick_xml::{Reader, events::Event};

/// One entry of a feed. `size` is in bytes; sites that only print it leave it out here.
#[derive(Default, Debug)]
pub struct Item {
    pub title: String,
    pub link: Option<String>,
    pub enclosure: Option<String>,
    pub size: Option<u64>,
    pub published: Option<String>,
    pub category: Option<String>,
    pub description: Option<String>,
    /// Nyaa's own fields.
    pub info_hash: Option<String>,
    pub size_text: Option<String>,
    pub seeders: Option<u64>,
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
                                // Feeds that do not know the size write 0 or 1.
                                "length" => {
                                    item.size = val.parse().ok().filter(|n| *n > 1).or(item.size);
                                }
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
        "link" => push(&mut item.link, text),
        "pubDate" => push(&mut item.published, text),
        "category" => push(&mut item.category, text),
        "description" => push(&mut item.description, text),
        "infoHash" => push(&mut item.info_hash, text),
        "size" => push(&mut item.size_text, text),
        "seeders" => item.seeders = text.trim().parse().ok(),
        "contentLength" if item.size.is_none() => item.size = text.trim().parse().ok(),
        _ => {}
    }
}

fn push(field: &mut Option<String>, text: &str) {
    field.get_or_insert_with(String::new).push_str(text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_fields_of_an_item() {
        let input = r#"<rss><channel><item><title>[组 A] 片名 &amp; 副标题 1080P 简日</title><link>https://example.test/a</link>
          <torrent><contentLength>200</contentLength><pubDate>2026-01-02T03:04:00</pubDate></torrent>
          <category><![CDATA[動畫]]></category><enclosure length="1" url="https://example.test/a.torrent"/></item></channel></rss>"#;
        let rows = read(input.as_bytes()).unwrap();
        let row = &rows[0];
        assert_eq!(row.title, "[组 A] 片名 & 副标题 1080P 简日");
        assert_eq!(row.size, Some(200));
        assert_eq!(row.link.as_deref(), Some("https://example.test/a"));
        assert_eq!(
            row.enclosure.as_deref(),
            Some("https://example.test/a.torrent")
        );
        assert_eq!(row.published.as_deref(), Some("2026-01-02T03:04:00"));
        assert_eq!(row.category.as_deref(), Some("動畫"));
    }
}
