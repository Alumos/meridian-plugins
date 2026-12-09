//! OpenAI-compatible chat completions: the request for one subtitle batch and the
//! parsing of its reply. Pure, so it is tested natively.

use serde_json::{Value, json};

/// The user's model settings.
#[derive(Debug, Clone, Default)]
pub struct Settings {
    pub model: String,
    pub reasoning_effort: Option<String>,
    pub extra_prompt: Option<String>,
}

/// `{base}/chat/completions`, accepting a base that already ends with it.
#[must_use]
pub fn completions_url(base: &str) -> String {
    let base = base.trim().trim_end_matches('/');
    if base.ends_with("/chat/completions") {
        base.to_owned()
    } else {
        format!("{base}/chat/completions")
    }
}

fn language_name(code: &str) -> &str {
    match code {
        "en" => "英语",
        "ja" => "日语",
        "ko" => "韩语",
        "fr" => "法语",
        "de" => "德语",
        "es" => "西班牙语",
        "ru" => "俄语",
        "und" => "外语（请自行判断）",
        other => other,
    }
}

fn system_prompt(extra: Option<&str>) -> String {
    let mut prompt = String::from(
        "你是专业的影视字幕译者，把字幕逐条翻译成简体中文。\n\
         要求：\n\
         1. 口语自然、简洁，符合中文字幕习惯，不加解释或注释；\n\
         2. 人名、地名用中国大陆通行译名，同一名字前后一致；\n\
         3. lines 是编号到原文的对象，每个编号都要给出译文，编号不变、不合并不拆分；输入里的换行（\\n）在译文中保留为换行；\n\
         4. 拟声词、歌词、专有名词按影视字幕惯例处理，无法翻译的原样保留；\n\
         5. before 只是上文，帮助理解，不要翻译它；\n\
         6. 只输出 JSON：{\"t\": {\"1\": \"译文\", \"2\": \"译文\", ...}}。",
    );
    if let Some(extra) = extra.map(str::trim).filter(|s| !s.is_empty()) {
        prompt.push_str("\n补充要求：");
        prompt.push_str(extra);
    }
    prompt
}

/// The chat completions request body for one batch.
#[must_use]
pub fn request_body(
    settings: &Settings,
    source_language: &str,
    context_json: &str,
    preceding: &[String],
    lines: &[String],
) -> Value {
    let work: Value = serde_json::from_str(context_json).unwrap_or(Value::Null);
    let numbered: serde_json::Map<String, Value> = lines
        .iter()
        .enumerate()
        .map(|(i, line)| ((i + 1).to_string(), json!(line)))
        .collect();
    let user = json!({
        "from": language_name(source_language),
        "work": work,
        "before": preceding,
        "lines": numbered,
    });
    let mut body = json!({
        "model": settings.model,
        "messages": [
            { "role": "system", "content": system_prompt(settings.extra_prompt.as_deref()) },
            { "role": "user", "content": user.to_string() },
        ],
        "temperature": 0.3,
        "stream": false,
    });
    if let Some(effort) = settings
        .reasoning_effort
        .as_deref()
        .filter(|e| !e.is_empty())
    {
        body["reasoning_effort"] = json!(effort);
        // Reasoning models reject a custom temperature.
        if let Some(map) = body.as_object_mut() {
            map.remove("temperature");
        }
    }
    body
}

/// A reply that cannot be used; worth asking again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyError(pub String);

impl std::fmt::Display for ReplyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "模型回复无法使用：{}", self.0)
    }
}

/// The JSON object inside a model's text: fenced, after a `</think>` block, or bare.
fn json_object(content: &str) -> Option<&str> {
    let content = content
        .rsplit_once("</think>")
        .map_or(content, |(_, after)| after);
    let start = content.find('{')?;
    let end = content.rfind('}')?;
    (end > start).then(|| &content[start..=end])
}

/// Extracts the translated lines from a chat completions response body, by position:
/// `None` where the model left a line out or blank. A plain array is accepted only when it
/// has exactly `expected` lines, since its lines cannot be matched up otherwise.
pub fn parse_reply(body: &[u8], expected: usize) -> Result<Vec<Option<String>>, ReplyError> {
    let bad = |why: &str| ReplyError(why.to_owned());
    let reply: Value = serde_json::from_slice(body).map_err(|_| bad("响应不是 JSON"))?;
    let content = reply
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .ok_or_else(|| bad("响应里没有译文内容"))?;
    let object = json_object(content).ok_or_else(|| bad("译文不是 JSON 对象"))?;
    let parsed: Value = serde_json::from_str(object).map_err(|_| bad("译文 JSON 格式错误"))?;
    let text = |v: &Value| {
        let line = match v {
            Value::String(s) => s.trim().to_owned(),
            other => other.to_string(),
        };
        (!line.is_empty()).then_some(line)
    };
    match parsed.get("t") {
        Some(Value::Object(map)) => Ok((1..=expected)
            .map(|n| map.get(&n.to_string()).and_then(text))
            .collect()),
        Some(Value::Array(list)) if list.len() == expected => Ok(list.iter().map(text).collect()),
        Some(Value::Array(list)) => Err(ReplyError(format!(
            "返回了 {} 条译文，应为 {expected} 条",
            list.len()
        ))),
        _ => Err(bad("译文缺少 t")),
    }
}

/// Positions of the lines a reply left out.
#[must_use]
pub fn missing(lines: &[Option<String>]) -> Vec<usize> {
    lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| l.is_none().then_some(i))
        .collect()
}

/// The lines to hand back once the left-out ones were asked for again: a line still
/// missing comes back empty (Meridian keeps the original), unless most of them are, in
/// which case the whole reply is no good.
pub fn finish(lines: Vec<Option<String>>) -> Result<Vec<String>, ReplyError> {
    let gaps = missing(&lines).len();
    if gaps * 2 > lines.len() {
        return Err(ReplyError(format!("缺少 {gaps} 条译文")));
    }
    Ok(lines.into_iter().map(Option::unwrap_or_default).collect())
}

/// The API's own error message, if the body carries one.
#[must_use]
pub fn api_error_message(body: &[u8]) -> Option<String> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let message = value
        .pointer("/error/message")
        .or_else(|| value.get("message"))
        .or_else(|| value.get("error"))?
        .as_str()?;
    Some(message.chars().take(200).collect())
}

/// The translation with the original kept beneath it.
#[must_use]
pub fn bilingual(translated: &str, original: &str) -> String {
    if translated.is_empty() || translated.trim() == original.trim() {
        translated.to_owned()
    } else {
        format!("{translated}\n{original}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(content: &str) -> Vec<u8> {
        json!({"choices": [{"message": {"content": content}}]})
            .to_string()
            .into_bytes()
    }

    #[test]
    fn urls() {
        assert_eq!(
            completions_url("https://api.openai.com/v1/"),
            "https://api.openai.com/v1/chat/completions"
        );
        assert_eq!(
            completions_url("http://llm:8000/v1/chat/completions"),
            "http://llm:8000/v1/chat/completions"
        );
    }

    #[test]
    fn body_carries_lines_and_context() {
        let settings = Settings {
            model: "m".into(),
            reasoning_effort: None,
            extra_prompt: Some("人名保留英文".into()),
        };
        let body = request_body(
            &settings,
            "en",
            r#"{"title":"绝命毒师","season":1}"#,
            &["Before.".into()],
            &["Hi.".into(), "Bye.".into()],
        );
        assert_eq!(body["model"], "m");
        assert_eq!(body["temperature"], 0.3);
        let system = body["messages"][0]["content"].as_str().unwrap();
        assert!(system.ends_with("补充要求：人名保留英文"));
        let user: Value =
            serde_json::from_str(body["messages"][1]["content"].as_str().unwrap()).unwrap();
        assert_eq!(user["from"], "英语");
        assert_eq!(user["work"]["title"], "绝命毒师");
        assert_eq!(user["lines"], json!({"1": "Hi.", "2": "Bye."}));
    }

    #[test]
    fn reasoning_effort_drops_temperature() {
        let settings = Settings {
            model: "o".into(),
            reasoning_effort: Some("low".into()),
            extra_prompt: None,
        };
        let body = request_body(&settings, "ja", "{}", &[], &["x".into()]);
        assert_eq!(body["reasoning_effort"], "low");
        assert!(body.get("temperature").is_none());
    }

    fn some(lines: &[&str]) -> Vec<Option<String>> {
        lines.iter().map(|l| Some((*l).to_owned())).collect()
    }

    #[test]
    fn parses_numbered_fenced_and_thinking_replies() {
        assert_eq!(
            parse_reply(&reply(r#"{"t":{"1":"你好","2":"再见"}}"#), 2).unwrap(),
            some(&["你好", "再见"])
        );
        assert_eq!(
            parse_reply(&reply("```json\n{\"t\": {\"1\": \"一\\n二\"}}\n```"), 1).unwrap(),
            some(&["一\n二"])
        );
        assert_eq!(
            parse_reply(
                &reply("<think>{\"t\":{\"1\":\"x\"}}</think>\n{\"t\":{\"1\":\"好\"}}"),
                1
            )
            .unwrap(),
            some(&["好"])
        );
        // An array of the right length still works.
        assert_eq!(
            parse_reply(&reply(r#"{"t":["你好","再见"]}"#), 2).unwrap(),
            some(&["你好", "再见"])
        );
    }

    #[test]
    fn left_out_lines_are_found_and_finished() {
        let lines = parse_reply(&reply(r#"{"t":{"1":"一","3":"  ","4":"四"}}"#), 4).unwrap();
        assert_eq!(
            lines,
            vec![Some("一".into()), None, None, Some("四".into())]
        );
        assert_eq!(missing(&lines), vec![1, 2]);
        assert_eq!(finish(lines).unwrap(), vec!["一", "", "", "四"]);
        assert!(finish(vec![Some("一".into()), None, None]).is_err());
    }

    #[test]
    fn rejects_bad_replies() {
        assert!(parse_reply(&reply(r#"{"t":["一"]}"#), 2).is_err());
        assert!(parse_reply(&reply("抱歉，我无法完成"), 1).is_err());
        assert!(parse_reply(b"oops", 1).is_err());
    }

    #[test]
    fn api_errors_and_bilingual() {
        assert_eq!(
            api_error_message(br#"{"error":{"message":"Invalid API key"}}"#).as_deref(),
            Some("Invalid API key")
        );
        assert_eq!(bilingual("你好", "Hello"), "你好\nHello");
        assert_eq!(bilingual("OK", "OK"), "OK");
        assert_eq!(bilingual("", "Hello"), "");
    }
}
