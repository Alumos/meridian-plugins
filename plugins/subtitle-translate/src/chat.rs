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
         3. 一条输入对应一条输出，条数和顺序不变；输入里的换行（\\n）在译文中保留为换行；\n\
         4. 拟声词、歌词、专有名词按影视字幕惯例处理，无法翻译的原样保留；\n\
         5. before 只是上文，帮助理解，不要翻译它；\n\
         6. 只输出 JSON：{\"t\": [\"译文1\", \"译文2\", ...]}。",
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
    let user = json!({
        "from": language_name(source_language),
        "work": work,
        "before": preceding,
        "lines": lines,
        "count": lines.len(),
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

/// Why a reply could not be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplyError {
    /// The API answered, but not with the expected JSON; worth asking again.
    Malformed(String),
    /// The model returned a different number of lines; worth asking again.
    Count { got: usize, expected: usize },
}

impl std::fmt::Display for ReplyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed(why) => write!(f, "模型回复无法解析：{why}"),
            Self::Count { got, expected } => {
                write!(f, "模型返回了 {got} 条译文，应为 {expected} 条")
            }
        }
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

/// Extracts the translated lines from a chat completions response body.
pub fn parse_reply(body: &[u8], expected: usize) -> Result<Vec<String>, ReplyError> {
    let reply: Value = serde_json::from_slice(body)
        .map_err(|_| ReplyError::Malformed("响应不是 JSON".to_owned()))?;
    let content = reply
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .ok_or_else(|| ReplyError::Malformed("响应里没有译文内容".to_owned()))?;
    let object = json_object(content)
        .ok_or_else(|| ReplyError::Malformed("译文不是 JSON 对象".to_owned()))?;
    let parsed: Value = serde_json::from_str(object)
        .map_err(|_| ReplyError::Malformed("译文 JSON 格式错误".to_owned()))?;
    let lines: Vec<String> = parsed
        .get("t")
        .and_then(Value::as_array)
        .ok_or_else(|| ReplyError::Malformed("译文缺少 t 数组".to_owned()))?
        .iter()
        .map(|v| match v {
            Value::String(s) => s.trim().to_owned(),
            other => other.to_string(),
        })
        .collect();
    if lines.len() == expected {
        Ok(lines)
    } else {
        Err(ReplyError::Count {
            got: lines.len(),
            expected,
        })
    }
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
    if translated.trim() == original.trim() {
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
        assert_eq!(user["lines"], json!(["Hi.", "Bye."]));
        assert_eq!(user["count"], 2);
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

    #[test]
    fn parses_plain_fenced_and_thinking_replies() {
        assert_eq!(
            parse_reply(&reply(r#"{"t":["你好","再见"]}"#), 2).unwrap(),
            vec!["你好", "再见"]
        );
        assert_eq!(
            parse_reply(&reply("```json\n{\"t\": [\"一\\n二\"]}\n```"), 1).unwrap(),
            vec!["一\n二"]
        );
        assert_eq!(
            parse_reply(
                &reply("<think>{\"t\":[\"x\"]}</think>\n{\"t\":[\"好\"]}"),
                1
            )
            .unwrap(),
            vec!["好"]
        );
    }

    #[test]
    fn rejects_bad_replies() {
        assert_eq!(
            parse_reply(&reply(r#"{"t":["一"]}"#), 2),
            Err(ReplyError::Count {
                got: 1,
                expected: 2
            })
        );
        assert!(matches!(
            parse_reply(&reply("抱歉，我无法完成"), 1),
            Err(ReplyError::Malformed(_))
        ));
        assert!(matches!(
            parse_reply(b"oops", 1),
            Err(ReplyError::Malformed(_))
        ));
    }

    #[test]
    fn api_errors_and_bilingual() {
        assert_eq!(
            api_error_message(br#"{"error":{"message":"Invalid API key"}}"#).as_deref(),
            Some("Invalid API key")
        );
        assert_eq!(bilingual("你好", "Hello"), "你好\nHello");
        assert_eq!(bilingual("OK", "OK"), "OK");
    }
}
