//! The Quark web API without any I/O: URLs, request bodies and what its answers mean.

use std::collections::BTreeMap;

use serde_json::{Value, json};

/// The desktop client's user agent: download links are refused to browsers above a size limit,
/// and only open with the agent they were made for.
pub const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; WOW64) AppleWebKit/537.36 (KHTML, like Gecko) quark-cloud-drive/2.5.20 Chrome/100.0.4896.160 Electron/18.3.5.4-b478491100 Safari/537.36 Channel/pckk_other_ch";
pub const REFERER: &str = "https://pan.quark.cn/";
/// The most entries one listing request returns.
pub const PAGE: u64 = 100;
pub const ROOT: &str = "0";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fail {
    pub code: &'static str,
    pub message: String,
    pub retryable: bool,
}

pub fn fail(code: &'static str, message: impl Into<String>) -> Fail {
    Fail {
        code,
        message: message.into(),
        retryable: code == "HTTP_FAILED",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    /// Unix seconds.
    pub mtime: Option<i64>,
    /// Needed to save the entry when it was listed from a share.
    pub share_token: Option<String>,
}

pub fn encode(text: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// Address of a drive API call; `query` values are encoded here.
pub fn api(path: &str, query: &[(&str, &str)]) -> String {
    let mut url =
        format!("https://drive-pc.quark.cn/1/clouddrive{path}?pr=ucpro&fr=pc&uc_param_str=");
    for (key, value) in query {
        url.push('&');
        url.push_str(key);
        url.push('=');
        url.push_str(&encode(value));
    }
    url
}

/// What an answer holds under `data`, with the metadata beside it, or why there is none.
pub fn answer(status: u16, body: &[u8]) -> Result<Value, Fail> {
    let value: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let code = value.get("code").and_then(Value::as_i64);
    let message = value
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if status == 401 || code == Some(31001) || message.contains("require login") {
        return Err(fail(
            "AUTH_EXPIRED",
            "登录已失效，请在插件设置里重新扫码登录",
        ));
    }
    if status == 429 {
        return Err(fail("RATE_LIMITED", "请求太频繁，夸克暂时限制了访问"));
    }
    if (200..300).contains(&status) && code == Some(0) {
        return Ok(value);
    }
    if status >= 500 || value.is_null() {
        return Err(fail(
            "HTTP_FAILED",
            format!("夸克服务暂时不可用（HTTP {status}）"),
        ));
    }
    let lower = message.to_ascii_lowercase();
    if status == 404 || lower.contains("not found") || message.contains("不存在") {
        return Err(fail("NOT_FOUND", "文件或目录不存在"));
    }
    if lower.contains("capacity limit") {
        return Err(fail("REJECTED", "夸克网盘空间不足"));
    }
    Err(fail(
        "REJECTED",
        match message {
            "" => format!("夸克拒绝了请求（HTTP {status}）"),
            text => text.chars().take(120).collect(),
        },
    ))
}

/// Names come HTML-escaped.
pub fn unescape(name: &str) -> String {
    const ENTITIES: [(&str, char); 7] = [
        ("&amp;", '&'),
        ("&lt;", '<'),
        ("&gt;", '>'),
        ("&quot;", '"'),
        ("&#34;", '"'),
        ("&#39;", '\''),
        ("&apos;", '\''),
    ];
    let mut out = String::with_capacity(name.len());
    let mut rest = name;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        match ENTITIES.iter().find(|(text, _)| rest.starts_with(text)) {
            Some((text, ch)) => {
                out.push(*ch);
                rest = &rest[text.len()..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

pub fn entry(value: &Value) -> Option<Entry> {
    let flag = |key: &str| value.get(key).and_then(Value::as_bool);
    let is_dir = flag("dir")
        .or_else(|| flag("file").map(|file| !file))
        .unwrap_or_else(|| value.get("file_type").and_then(Value::as_i64) == Some(0));
    Some(Entry {
        id: text(value, "fid")?,
        parent_id: text(value, "pdir_fid"),
        name: unescape(value.get("file_name")?.as_str()?),
        is_dir,
        size: value.get("size").and_then(Value::as_u64).unwrap_or(0),
        mtime: value
            .get("updated_at")
            .or_else(|| value.get("l_updated_at"))
            .and_then(Value::as_i64)
            .map(|ms| ms / 1000),
        share_token: text(value, "share_fid_token"),
    })
}

/// Entries of a listing answer and how many there are in all.
pub fn listing(answer: &Value) -> (Vec<Entry>, u64) {
    let entries: Vec<Entry> = answer
        .pointer("/data/list")
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(entry).collect())
        .unwrap_or_default();
    let total = answer
        .pointer("/metadata/_total")
        .and_then(Value::as_u64)
        .unwrap_or(entries.len() as u64);
    (entries, total)
}

/// The entry `id` in an info answer, which holds it directly, in an array or in a list.
pub fn find_entry(answer: &Value, id: &str) -> Option<Entry> {
    let data = answer.get("data")?;
    let many = data
        .as_array()
        .or_else(|| data.get("list").and_then(Value::as_array));
    let matches = |v: &Value| entry(v).filter(|e| e.id == id);
    match many {
        Some(list) => list.iter().find_map(matches),
        None => matches(data),
    }
}

/// Pages of [`PAGE`] entries to read for `limit` entries from `offset`, and how many entries of
/// the first one come before `offset`.
pub fn pages(offset: u64, limit: u32) -> (std::ops::RangeInclusive<u64>, usize) {
    let last = (offset + u64::from(limit).max(1) - 1) / PAGE;
    let skip = usize::try_from(offset % PAGE).unwrap_or(0);
    (offset / PAGE + 1..=last + 1, skip)
}

/// How a background task stands: `Ok(true)` when it is done.
pub fn task_done(answer: &Value) -> Result<bool, Fail> {
    let data = answer.get("data").unwrap_or(&Value::Null);
    match data.get("status").and_then(Value::as_i64) {
        Some(2) => Ok(true),
        Some(3) => Err(fail(
            "REJECTED",
            text(data, "message").unwrap_or_else(|| "夸克没能完成这个操作".to_owned()),
        )),
        _ => Ok(false),
    }
}

/// Task to wait for; small operations finish at once and have none.
pub fn task_of(answer: &Value) -> Option<String> {
    let data = answer.get("data")?;
    if data.get("finish").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    text(data, "task_id")
}

/// Id and code of a share, from its link or the text it was pasted in.
pub fn share(pasted: &str, passcode: Option<&str>) -> Result<(String, String), Fail> {
    let word = |s: &str| -> String {
        s.chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect::<String>()
    };
    let id = match pasted.split_once("pan.quark.cn/s/") {
        Some((_, rest)) => word(rest),
        None => {
            let bare = pasted.trim();
            if word(bare) == bare {
                bare.to_owned()
            } else {
                String::new()
            }
        }
    };
    if id.is_empty() {
        return Err(fail("BAD_SHARE", "这不是夸克网盘的分享链接"));
    }
    let given = passcode.map(str::trim).filter(|p| !p.is_empty());
    let code = given.map(str::to_owned).or_else(|| {
        [
            "?pwd=",
            "&pwd=",
            "提取码：",
            "提取码:",
            "访问码：",
            "访问码:",
        ]
        .iter()
        .find_map(|mark| pasted.split_once(mark))
        .map(|(_, rest)| word(rest.trim_start()))
        .filter(|code| !code.is_empty())
    });
    Ok((id, code.unwrap_or_default()))
}

/// Id of a share entry as the host keeps it: the file, then the opened share and the file's token.
/// Quark accepts the token only together with the `stoken` it was listed with.
pub fn share_entry_id(entry: &Entry, stoken: &str) -> String {
    let token = entry.share_token.as_deref().unwrap_or_default();
    format!("{}:{stoken}:{token}", entry.id)
}

/// File, `stoken` and token of a [`share_entry_id`].
pub fn split_share_entry(id: &str) -> (&str, &str, &str) {
    let mut parts = id.splitn(3, ':');
    let mut next = || parts.next().unwrap_or_default();
    (next(), next(), next())
}

/// Bodies that save `ids` of a share into `target`, one per `stoken` they were listed with.
pub fn save_bodies(share: &str, ids: &[String], target: &str) -> Vec<Value> {
    let mut opened: BTreeMap<&str, (Vec<&str>, Vec<&str>)> = BTreeMap::new();
    for id in ids {
        let (fid, stoken, token) = split_share_entry(id);
        let (fids, tokens) = opened.entry(stoken).or_default();
        fids.push(fid);
        tokens.push(token);
    }
    opened
        .into_iter()
        .map(|(stoken, (fids, tokens))| {
            json!({
                "fid_list": fids,
                "fid_token_list": tokens,
                "to_pdir_fid": target,
                "pwd_id": share,
                "stoken": stoken,
                "pdir_fid": ROOT,
                "scene": "link",
            })
        })
        .collect()
}

/// `name=value` of a `Set-Cookie` header; `None` when it clears the cookie.
fn set_cookie(header: &str) -> Option<(&str, &str)> {
    let (name, value) = header.split(';').next()?.trim().split_once('=')?;
    let (name, value) = (name.trim(), value.trim());
    (!name.is_empty() && !value.is_empty() && value != "deleted").then_some((name, value))
}

/// `cookie` with the `Set-Cookie` headers applied that `keep` accepts.
pub fn merge_cookies<'a>(
    cookie: &str,
    headers: impl Iterator<Item = &'a str>,
    keep: impl Fn(&str) -> bool,
) -> String {
    let mut jar: Vec<(&str, &str)> = cookie
        .split(';')
        .filter_map(|part| part.trim().split_once('='))
        .collect();
    for (name, value) in headers.filter_map(set_cookie) {
        if !keep(name) {
            continue;
        }
        match jar.iter_mut().find(|(known, _)| *known == name) {
            Some(slot) => slot.1 = value,
            None => jar.push((name, value)),
        }
    }
    jar.iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join("; ")
}

/// A cookie as pasted: without line breaks or a leading `Cookie:`.
pub fn clean_cookie(pasted: &str) -> String {
    let one_line = pasted.replace(['\r', '\n'], "");
    let text = one_line.trim();
    match text.get(..7) {
        Some(prefix) if prefix.eq_ignore_ascii_case("cookie:") => text[7..].trim().to_owned(),
        _ => text.to_owned(),
    }
}

pub const QR_TOKEN_URL: &str =
    "https://uop.quark.cn/cas/ajax/getTokenForQrcodeLogin?client_id=532&v=1.2";

pub fn qr_poll_url(token: &str) -> String {
    format!(
        "https://uop.quark.cn/cas/ajax/getServiceTicketByQrcodeToken?client_id=532&v=1.2&token={}",
        encode(token)
    )
}

/// What the login QR code holds; the Quark app opens it.
pub fn qr_content(token: &str) -> String {
    format!(
        "https://su.quark.cn/4_eMHBJ?token={}&client_id=532&ssb=weblogin&uc_param_str=&uc_biz_str={}",
        encode(token),
        encode("S:custom|OPT:SAREA@0|OPT:IMMERSIVE@1|OPT:BACK_BTN_STYLE@0")
    )
}

pub fn qr_token(body: &Value) -> Option<String> {
    text(body.pointer("/data/members")?, "token")
}

#[derive(Debug, PartialEq, Eq)]
pub enum Scan {
    Waiting,
    Expired,
    Confirmed(String),
}

pub fn scan(body: &Value) -> Scan {
    let ticket = body
        .pointer("/data/members")
        .and_then(|members| text(members, "service_ticket"));
    match (body.get("status").and_then(Value::as_i64), ticket) {
        (Some(2_000_000), Some(ticket)) => Scan::Confirmed(ticket),
        // Expired, cancelled or already used.
        (Some(50_004_002..=50_004_004), _) => Scan::Expired,
        _ => Scan::Waiting,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_listings() {
        let body = br#"{"status":200,"code":0,"message":"ok","data":{"list":[
            {"fid":"a1","file_name":"Tom &amp; Jerry &#39;40","pdir_fid":"0","size":0,"file_type":0,"dir":true,"file":false,"updated_at":1700000000000},
            {"fid":"b2","file_name":"m.mkv","pdir_fid":"0","size":5368709120,"file_type":1,"dir":false,"file":true,"updated_at":1700000001999}
        ]},"metadata":{"_total":205}}"#;
        let (entries, total) = listing(&answer(200, body).unwrap());
        assert_eq!(total, 205);
        assert_eq!(entries[0].name, "Tom & Jerry '40");
        assert!(entries[0].is_dir && !entries[1].is_dir);
        assert_eq!(
            (entries[1].size, entries[1].mtime),
            (5_368_709_120, Some(1_700_000_001))
        );
        assert_eq!(entries[1].parent_id.as_deref(), Some("0"));
    }

    #[test]
    fn explains_refusals() {
        let code = |status, body: &str| answer(status, body.as_bytes()).unwrap_err().code;
        assert_eq!(
            code(401, r#"{"code":31001,"message":"require login [guest]"}"#),
            "AUTH_EXPIRED"
        );
        assert_eq!(code(429, ""), "RATE_LIMITED");
        assert_eq!(code(502, "<html>"), "HTTP_FAILED");
        assert_eq!(
            code(400, r#"{"code":23000,"message":"file not found"}"#),
            "NOT_FOUND"
        );
        let full = answer(400, br#"{"code":32003,"message":"capacity limit[{0}]"}"#).unwrap_err();
        assert_eq!(full.message, "夸克网盘空间不足");
    }

    #[test]
    fn splits_reads_into_pages() {
        assert_eq!(pages(0, 100), (1..=1, 0));
        assert_eq!(pages(0, 1150), (1..=12, 0));
        assert_eq!(pages(200, 100), (3..=3, 0));
        assert_eq!(pages(50, 50), (1..=1, 50));
        assert_eq!(pages(150, 150), (2..=3, 50));
    }

    #[test]
    fn finds_an_entry_in_any_answer_shape() {
        let item = json!({ "fid": "x", "file_name": "n", "pdir_fid": "p", "dir": false });
        let other = json!({ "fid": "y", "file_name": "m" });
        for data in [
            item.clone(),
            json!([other, item]),
            json!({ "list": [other, item] }),
        ] {
            let found = find_entry(&json!({ "data": data }), "x").unwrap();
            assert_eq!(found.parent_id.as_deref(), Some("p"));
        }
        assert_eq!(
            find_entry(&json!({ "data": { "list": [other] } }), "x"),
            None
        );
    }

    #[test]
    fn reads_share_links() {
        let pair = |id: &str, code: &str| Ok((id.to_owned(), code.to_owned()));
        assert_eq!(
            share(
                "https://pan.quark.cn/s/1a2b3c4d5e6f?pwd=Ab12#/list/share",
                None
            ),
            pair("1a2b3c4d5e6f", "Ab12")
        );
        assert_eq!(
            share(
                "我用夸克网盘分享了「片名」，链接：https://pan.quark.cn/s/1a2b3c 提取码：x9Yz",
                None
            ),
            pair("1a2b3c", "x9Yz")
        );
        assert_eq!(
            share("https://pan.quark.cn/s/1a2b3c?pwd=old", Some("new1")),
            pair("1a2b3c", "new1")
        );
        assert_eq!(share("1a2b3c", None), pair("1a2b3c", ""));
        assert!(share("https://115.com/s/abc?password=1234", None).is_err());
    }

    #[test]
    fn saves_with_the_token_of_each_entry() {
        let entry = entry(
            &json!({ "fid": "f1", "file_name": "a", "file": true, "share_fid_token": "t=:1" }),
        )
        .unwrap();
        // A token only works with the `stoken` of the listing it came from.
        let ids = [
            share_entry_id(&entry, "st2"),
            share_entry_id(&entry, "st1"),
            share_entry_id(&entry, "st2"),
        ];
        let bodies = save_bodies("share", &ids, "target");
        assert_eq!(bodies.len(), 2);
        assert_eq!(bodies[0]["stoken"], "st1");
        assert_eq!(bodies[0]["fid_token_list"], json!(["t=:1"]));
        assert_eq!(bodies[1]["stoken"], "st2");
        assert_eq!(bodies[1]["fid_list"], json!(["f1", "f1"]));
    }

    #[test]
    fn keeps_the_session_cookie_current() {
        let set = [
            "__puus=new; Path=/; HttpOnly",
            "tracking=1; Path=/",
            "__pus=; Max-Age=0",
        ];
        assert_eq!(
            merge_cookies("__pus=keep; __puus=old", set.into_iter(), |name| name
                == "__puus"),
            "__pus=keep; __puus=new"
        );
        assert_eq!(
            merge_cookies("", ["a=1; Path=/", "b=x=y"].into_iter(), |_| true),
            "a=1; b=x=y"
        );
        assert_eq!(clean_cookie("Cookie: a=1;\n b=2 "), "a=1; b=2");
    }

    #[test]
    fn follows_a_scan() {
        assert_eq!(
            scan(&json!({ "status": 50004001, "message": "waiting" })),
            Scan::Waiting
        );
        assert_eq!(scan(&json!({ "status": 50004002 })), Scan::Expired);
        assert_eq!(
            scan(
                &json!({ "status": 2000000, "message": "ok", "data": { "members": { "service_ticket": "st" } } })
            ),
            Scan::Confirmed("st".to_owned())
        );
        assert!(qr_content("t/1").contains("token=t%2F1&client_id=532"));
    }

    #[test]
    fn knows_when_a_task_is_done() {
        assert_eq!(task_done(&json!({ "data": { "status": 0 } })), Ok(false));
        assert_eq!(task_done(&json!({ "data": { "status": 2 } })), Ok(true));
        assert!(task_done(&json!({ "data": { "status": 3 } })).is_err());
        assert_eq!(
            task_of(&json!({ "data": { "task_id": "t", "finish": true } })),
            None
        );
        assert_eq!(
            task_of(&json!({ "data": { "task_id": "t", "finish": false } })).as_deref(),
            Some("t")
        );
    }
}
