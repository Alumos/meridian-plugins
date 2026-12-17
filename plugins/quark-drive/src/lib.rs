//! "夸克网盘": a Quark drive as a Meridian storage account, through the API of Quark's own web
//! page and desktop client.
//!
//! The login cookie stays in the vault. Quark renews part of it as it goes, and the plugin
//! writes it back when it changed. Download links only open with that cookie, so Meridian
//! relays playback, unless the user also signs in the way Quark's TV app does: converted videos
//! from there open without a login.

#[cfg(any(test, target_arch = "wasm32"))]
#[cfg_attr(test, allow(dead_code))]
mod quark;
#[cfg(any(test, target_arch = "wasm32"))]
#[cfg_attr(test, allow(dead_code))]
mod tv;

#[cfg(target_arch = "wasm32")]
mod guest {
    wit_bindgen::generate!({ world: "cloud-drive-plugin", path: "../../wit" });

    use std::hash::{BuildHasher, RandomState};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use exports::meridian::plugin::{
        cloud_drive::{DriveAccount, DriveEntry, DriveLink, DrivePage, Guest as Drive, SharePage},
        ui_actions::Guest as Actions,
    };
    use meridian::plugin::{
        host_http, host_secrets,
        types::{HttpRequest, HttpResponse, PluginError},
    };
    use serde_json::{Value, json};

    use super::quark::{self, Entry, Fail, PAGE, REFERER, ROOT, Scan, USER_AGENT, api, fail};
    use super::tv;

    const COOKIE: &str = "cookie";
    const TV: &str = "tv";
    /// Quark signs links for hours; a refused one is renewed at once.
    const LINK_TTL_SECS: u32 = 1800;
    /// Waits between looks at a background task, in milliseconds; about 40 seconds in all.
    const TASK_WAITS_MS: [u64; 4] = [300, 500, 1000, 1000];
    const TASK_LOOKS: usize = 40;

    struct Quark;

    impl From<Fail> for PluginError {
        fn from(f: Fail) -> Self {
            PluginError {
                code: f.code.to_owned(),
                message: f.message,
                retryable: f.retryable,
            }
        }
    }

    fn cookie() -> Result<String, PluginError> {
        host_secrets::get_secret(COOKIE)?
            .map(|c| quark::clean_cookie(&c))
            .filter(|c| !c.is_empty())
            .ok_or_else(|| fail("AUTH_EXPIRED", "还没有登录，请在插件设置里扫码登录").into())
    }

    fn fetch(
        method: &str,
        url: String,
        cookie: &str,
        body: Option<&Value>,
    ) -> Result<HttpResponse, PluginError> {
        let mut headers = vec![
            ("accept".to_owned(), "application/json".to_owned()),
            ("referer".to_owned(), REFERER.to_owned()),
            ("user-agent".to_owned(), USER_AGENT.to_owned()),
        ];
        if !cookie.is_empty() {
            headers.push(("cookie".to_owned(), cookie.to_owned()));
        }
        if body.is_some() {
            headers.push(("content-type".to_owned(), "application/json".to_owned()));
        }
        host_http::send(&HttpRequest {
            method: method.to_owned(),
            url,
            headers,
            body: body.map(|b| b.to_string().into_bytes()),
            timeout_ms: None,
        })
    }

    fn set_cookies(resp: &HttpResponse) -> impl Iterator<Item = &str> {
        resp.headers
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie"))
            .map(|(_, value)| value.as_str())
    }

    /// Calls the drive API and keeps the part of the session it renewed.
    fn call(method: &str, url: String, body: Option<&Value>) -> Result<Value, PluginError> {
        let before = cookie()?;
        let resp = fetch(method, url, &before, body)?;
        let answer = quark::answer(resp.status, &resp.body)?;
        let after = quark::merge_cookies(&before, set_cookies(&resp), |name| {
            matches!(name, "__puus" | "__pus")
        });
        if after != before {
            host_secrets::set_secret(COOKIE, Some(&after))?;
        }
        Ok(answer)
    }

    fn get(path: &str, query: &[(&str, &str)]) -> Result<Value, PluginError> {
        call("GET", api(path, query), None)
    }

    fn post(path: &str, body: &Value) -> Result<Value, PluginError> {
        call("POST", api(path, &[]), Some(body))
    }

    /// Waits for the background task an operation started, if it did.
    fn finish(answer: &Value) -> Result<(), PluginError> {
        let Some(task) = quark::task_of(answer) else {
            return Ok(());
        };
        for look in 0..TASK_LOOKS {
            let wait = TASK_WAITS_MS[look.min(TASK_WAITS_MS.len() - 1)];
            std::thread::sleep(Duration::from_millis(wait));
            let state = get(
                "/task",
                &[("task_id", &task), ("retry_index", &look.to_string())],
            )?;
            if quark::task_done(&state)? {
                return Ok(());
            }
        }
        Err(fail("HTTP_FAILED", "夸克还没处理完这个操作，请稍后再看").into())
    }

    /// Reads `limit` entries from `offset` out of a listing served in fixed pages.
    fn read(
        offset: u64,
        limit: u32,
        page: impl Fn(u64) -> Result<Value, PluginError>,
    ) -> Result<(Vec<Entry>, u64), PluginError> {
        let (numbers, skip) = quark::pages(offset, limit);
        let mut entries = Vec::new();
        let mut total = 0;
        for number in numbers {
            let (found, all) = quark::listing(&page(number)?);
            total = all;
            let last = found.is_empty() || number * PAGE >= total;
            entries.extend(found);
            if last {
                break;
            }
        }
        let entries = entries
            .into_iter()
            .skip(skip)
            .take(limit as usize)
            .collect();
        Ok((entries, total))
    }

    fn list(folder: &str, offset: u64, limit: u32) -> Result<(Vec<Entry>, u64), PluginError> {
        read(offset, limit, |number| {
            get(
                "/file/sort",
                &[
                    ("pdir_fid", folder),
                    ("_page", &number.to_string()),
                    ("_size", &PAGE.to_string()),
                    ("_fetch_total", "1"),
                    ("_fetch_sub_dirs", "0"),
                    ("_sort", "file_type:asc,file_name:asc"),
                    ("fetch_all_file", "1"),
                    ("fetch_risk_file_name", "1"),
                ],
            )
        })
    }

    fn stat(id: &str) -> Result<Entry, PluginError> {
        let direct = get("/file/info", &[("fid", id)]);
        if let Ok(found) = &direct
            && let Some(entry) = quark::find_entry(found, id)
        {
            return Ok(entry);
        }
        if let Err(err) = direct
            && err.code != "REJECTED"
        {
            return Err(err);
        }
        let found = get("/file", &[("fids", id)])?;
        quark::find_entry(&found, id).ok_or_else(|| fail("NOT_FOUND", "文件或目录不存在").into())
    }

    /// Folder `name` directly under `parent`; folders are listed first.
    fn folder_named(parent: &str, name: &str) -> Result<Option<String>, PluginError> {
        let mut offset = 0;
        loop {
            let (entries, total) = list(parent, offset, 100)?;
            if let Some(found) = entries.iter().find(|e| e.is_dir && e.name == name) {
                return Ok(Some(found.id.clone()));
            }
            offset += PAGE;
            if offset >= total || !entries.last().is_some_and(|e| e.is_dir) {
                return Ok(None);
            }
        }
    }

    fn create_folder(parent: &str, name: &str) -> Result<String, PluginError> {
        let body = json!({
            "pdir_fid": parent, "file_name": name, "dir_path": "", "dir_init_lock": false,
        });
        match post("/file", &body) {
            Ok(answer) => answer
                .pointer("/data/fid")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| fail("BAD_RESPONSE", "夸克没有返回新目录的编号").into()),
            // Refused: most likely the name is taken.
            Err(err) if err.code == "REJECTED" => folder_named(parent, name)?.ok_or(err),
            Err(err) => Err(err),
        }
    }

    fn nickname(cookie: &str) -> Result<String, PluginError> {
        let resp = fetch(
            "GET",
            "https://pan.quark.cn/account/info?fr=pc&platform=pc".to_owned(),
            cookie,
            None,
        )?;
        let body: Value = serde_json::from_slice(&resp.body).unwrap_or_default();
        body.pointer("/data/nickname")
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| fail("AUTH_EXPIRED", "登录已失效，请在插件设置里重新扫码登录").into())
    }

    fn account() -> Result<DriveAccount, PluginError> {
        let name = nickname(&cookie()?)?;
        let member = get(
            "/member",
            &[("fetch_subscribe", "true"), ("fetch_identity", "true")],
        )?;
        let number = |key: &str| {
            member
                .pointer(&format!("/data/{key}"))
                .and_then(Value::as_u64)
        };
        Ok(DriveAccount {
            name,
            is_vip: member
                .pointer("/data/member_type")
                .and_then(Value::as_str)
                .is_some_and(|kind| !kind.is_empty() && kind != "NORMAL"),
            total_bytes: number("total_capacity"),
            used_bytes: number("use_capacity"),
        })
    }

    fn link(id: &str) -> Result<DriveLink, PluginError> {
        let answer = post("/file/download", &json!({ "fids": [id] }))?;
        let url = answer
            .pointer("/data/0/download_url")
            .and_then(Value::as_str)
            .filter(|url| url.starts_with("https://") || url.starts_with("http://"))
            .ok_or_else(|| fail("REJECTED", "夸克没有返回下载地址"))?;
        Ok(DriveLink {
            url: url.to_owned(),
            headers: vec![
                // Read again: the call above may have renewed it.
                ("cookie".to_owned(), cookie()?),
                ("referer".to_owned(), REFERER.to_owned()),
                ("user-agent".to_owned(), USER_AGENT.to_owned()),
            ],
            expires_in_secs: LINK_TTL_SECS,
        })
    }

    /// Opens a share: its id, access token and title.
    fn open_share(
        pasted: &str,
        passcode: Option<&str>,
    ) -> Result<(String, String, Option<String>), PluginError> {
        let (id, code) = quark::share(pasted, passcode)?;
        let answer = post(
            "/share/sharepage/token",
            &json!({ "pwd_id": id, "passcode": code }),
        )?;
        let field = |key: &str| {
            answer
                .pointer(&format!("/data/{key}"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        let stoken = field("stoken").ok_or_else(|| fail("REJECTED", "分享已失效或提取码不正确"))?;
        Ok((id, stoken, field("title").map(|t| quark::unescape(&t))))
    }

    fn drive_entry(entry: Entry, id: String) -> DriveEntry {
        DriveEntry {
            id,
            parent_id: entry.parent_id,
            name: entry.name,
            is_dir: entry.is_dir,
            size_bytes: entry.size,
            modified_at: entry.mtime,
        }
    }

    fn own_entry(entry: Entry) -> DriveEntry {
        let id = entry.id.clone();
        drive_entry(entry, id)
    }

    fn json_of(resp: &HttpResponse) -> Value {
        serde_json::from_slice(&resp.body).unwrap_or_default()
    }

    fn qr_start() -> Result<String, PluginError> {
        let resp = fetch("GET", quark::QR_TOKEN_URL.to_owned(), "", None)?;
        let token = quark::qr_token(&json_of(&resp))
            .ok_or_else(|| fail("HTTP_FAILED", "夸克没有返回登录二维码，请稍后再试"))?;
        Ok(json!({ "qr": quark::qr_content(&token), "ticket": token }).to_string())
    }

    fn qr_poll(payload: &str) -> Result<String, PluginError> {
        let payload: Value = serde_json::from_str(payload).unwrap_or_default();
        let token = payload
            .get("ticket")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let resp = fetch("GET", quark::qr_poll_url(token), "", None)?;
        Ok(match quark::scan(&json_of(&resp)) {
            Scan::Waiting => json!({ "status": "waiting" }),
            Scan::Expired => json!({ "status": "expired", "message": "二维码已失效" }),
            Scan::Confirmed(ticket) => {
                let url = format!(
                    "https://pan.quark.cn/account/info?st={}&lw=scan",
                    quark::encode(&ticket)
                );
                let resp = fetch("GET", url, "", None)?;
                let session = quark::merge_cookies("", set_cookies(&resp), |_| true);
                if session.is_empty() {
                    return Err(fail("HTTP_FAILED", "夸克没有返回登录信息，请重新扫码").into());
                }
                let name = nickname(&session)?;
                host_secrets::set_secret(COOKIE, Some(&session))?;
                json!({ "status": "done", "message": format!("已登录：{name}") })
            }
        }
        .to_string())
    }

    fn now() -> u128 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |t| t.as_millis())
    }

    fn tv_get(
        path: &str,
        query: &[(&str, &str)],
        device: &str,
        access: &str,
    ) -> Result<Value, PluginError> {
        let (url, headers) = tv::request(path, query, device, access, now());
        let resp = host_http::send(&HttpRequest {
            method: "GET".to_owned(),
            url,
            headers,
            body: None,
            timeout_ms: None,
        })?;
        Ok(json_of(&resp))
    }

    /// Trades a scan or an old session for a new one, and keeps it.
    fn tv_sign_in(key: &str, value: &str, device: &str) -> Result<tv::Session, PluginError> {
        let resp = host_http::send(&HttpRequest {
            method: "POST".to_owned(),
            url: tv::TOKEN_URL.to_owned(),
            headers: vec![
                ("content-type".to_owned(), "application/json".to_owned()),
                ("user-agent".to_owned(), tv::USER_AGENT.to_owned()),
            ],
            body: Some(
                tv::token_body(key, value, device, now())
                    .to_string()
                    .into_bytes(),
            ),
            timeout_ms: None,
        })?;
        let session = tv::session(&json_of(&resp), device)?;
        let kept = serde_json::to_string(&session).unwrap_or_default();
        host_secrets::set_secret(TV, Some(&kept))?;
        Ok(session)
    }

    fn tv_session() -> Result<Option<tv::Session>, PluginError> {
        Ok(host_secrets::get_secret(TV)?.and_then(|s| serde_json::from_str(&s).ok()))
    }

    /// Calls the TV API, renewing the session once when it ran out.
    fn tv_call(
        session: tv::Session,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<Value, PluginError> {
        let mut answer = tv_get(path, query, &session.device, &session.access)?;
        if tv::token_expired(&answer) {
            let renewed = tv_sign_in("refresh_token", &session.refresh, &session.device)
                // Each renewal uses up the old session: another playback may have just done it.
                .or_else(|err| match tv_session()? {
                    Some(other) if other != session => Ok(other),
                    _ => Err(err),
                })?;
            answer = tv_get(path, query, &renewed.device, &renewed.access)?;
        }
        match tv::trouble(&answer) {
            Some(text) => Err(fail("REJECTED", text).into()),
            None => Ok(answer),
        }
    }

    fn tv_start() -> Result<String, PluginError> {
        let seed = RandomState::new().hash_one(now());
        let device = tv::md5_hex(&format!("{seed}{}", now()));
        let answer = tv_get(
            "/oauth/authorize",
            &[
                ("auth_type", "code"),
                ("client_id", tv::CLIENT_ID),
                ("scope", "netdisk"),
                ("qrcode", "1"),
                ("qr_width", "460"),
                ("qr_height", "460"),
            ],
            &device,
            "",
        )?;
        let field = |key: &str| {
            answer
                .get(key)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
        };
        let (Some(image), Some(query)) = (field("qr_data"), field("query_token")) else {
            return Err(fail("HTTP_FAILED", "夸克没有返回登录二维码，请稍后再试").into());
        };
        Ok(json!({
            "qr": format!("data:image/png;base64,{image}"),
            "ticket": format!("{device}:{query}"),
        })
        .to_string())
    }

    fn tv_poll(payload: &str) -> Result<String, PluginError> {
        let payload: Value = serde_json::from_str(payload).unwrap_or_default();
        let (device, query) = payload
            .get("ticket")
            .and_then(Value::as_str)
            .and_then(|t| t.split_once(':'))
            .unwrap_or_default();
        let answer = tv_get(
            "/oauth/code",
            &[
                ("client_id", tv::CLIENT_ID),
                ("scope", "netdisk"),
                ("query_token", query),
            ],
            device,
            "",
        )?;
        let code = answer.get("code").and_then(Value::as_str).unwrap_or("");
        if code.is_empty() {
            return Ok(json!({ "status": "waiting" }).to_string());
        }
        tv_sign_in("code", code, device)?;
        Ok(json!({ "status": "done", "message": "已启用，播放优先走直链" }).to_string())
    }

    /// A converted video players open on their own; none without the TV sign-in.
    fn playback_link(id: &str) -> Result<Option<DriveLink>, PluginError> {
        let Some(session) = tv_session()? else {
            return Ok(None);
        };
        let answer = tv_call(
            session,
            "/file",
            &[
                ("method", "streaming"),
                ("group_by", "source"),
                ("fid", id),
                ("resolution", "low,normal,high,super,2k,4k"),
                ("support", "dolby_vision"),
            ],
        )?;
        Ok(tv::best_video(&answer).map(|url| DriveLink {
            url: url.to_owned(),
            headers: Vec::new(),
            expires_in_secs: LINK_TTL_SECS,
        }))
    }

    impl Drive for Quark {
        fn account() -> Result<DriveAccount, PluginError> {
            account()
        }

        fn list_folder(
            folder_id: String,
            offset: u64,
            limit: u32,
        ) -> Result<DrivePage, PluginError> {
            let (entries, total) = list(&folder_id, offset, limit)?;
            Ok(DrivePage {
                entries: entries.into_iter().map(own_entry).collect(),
                total,
                path: Vec::new(),
            })
        }

        fn stat_entry(id: String) -> Result<DriveEntry, PluginError> {
            stat(&id).map(own_entry)
        }

        fn create_folder(parent_id: String, name: String) -> Result<String, PluginError> {
            create_folder(&parent_id, &name)
        }

        fn move_entries(ids: Vec<String>, target_id: String) -> Result<(), PluginError> {
            finish(&post(
                "/file/move",
                &json!({
                    "action_type": 1, "exclude_fids": [], "filelist": ids, "to_pdir_fid": target_id,
                }),
            )?)
        }

        fn rename_entry(id: String, name: String) -> Result<(), PluginError> {
            post("/file/rename", &json!({ "fid": id, "file_name": name })).map(|_| ())
        }

        fn delete_entries(ids: Vec<String>) -> Result<(), PluginError> {
            finish(&post(
                "/file/delete",
                &json!({ "action_type": 2, "exclude_fids": [], "filelist": ids }),
            )?)
        }

        fn resolve_link(id: String, _user_agent: String) -> Result<DriveLink, PluginError> {
            link(&id)
        }

        fn playback_link(
            id: String,
            _user_agent: String,
        ) -> Result<Option<DriveLink>, PluginError> {
            playback_link(&id)
        }

        fn list_share(
            share: String,
            passcode: Option<String>,
            folder_id: String,
            offset: u64,
            limit: u32,
        ) -> Result<SharePage, PluginError> {
            let (id, stoken, title) = open_share(&share, passcode.as_deref())?;
            let folder = match quark::split_share_entry(&folder_id).0 {
                "" => ROOT,
                folder => folder,
            };
            let (entries, total) = read(offset, limit, |number| {
                get(
                    "/share/sharepage/detail",
                    &[
                        ("pwd_id", &id),
                        ("stoken", &stoken),
                        ("pdir_fid", folder),
                        ("force", "0"),
                        ("_page", &number.to_string()),
                        ("_size", &PAGE.to_string()),
                        ("_fetch_total", "1"),
                        ("_sort", "file_type:asc,file_name:asc"),
                        ("ver", "2"),
                    ],
                )
            })?;
            Ok(SharePage {
                title,
                entries: entries
                    .into_iter()
                    .map(|e| {
                        let id = quark::share_entry_id(&e, &stoken);
                        drive_entry(e, id)
                    })
                    .collect(),
                total,
            })
        }

        fn save_share(
            share: String,
            passcode: Option<String>,
            ids: Vec<String>,
            target_id: String,
        ) -> Result<(), PluginError> {
            let (id, _) = quark::share(&share, passcode.as_deref())?;
            for body in quark::save_bodies(&id, &ids, &target_id) {
                finish(&post("/share/sharepage/save", &body)?)?;
            }
            Ok(())
        }
    }

    impl Actions for Quark {
        fn handle_action(action_id: String, payload_json: String) -> Result<String, PluginError> {
            match action_id.as_str() {
                "qr_start" => qr_start(),
                "qr_poll" => qr_poll(&payload_json),
                "test" => account().map(|a| format!("连接正常：{}", a.name)),
                "tv_start" => tv_start(),
                "tv_poll" => tv_poll(&payload_json),
                "tv_off" => {
                    host_secrets::set_secret(TV, None)?;
                    Ok("已停用，播放改由 Meridian 转发原画".to_owned())
                }
                "logout" => {
                    host_secrets::set_secret(COOKIE, None)?;
                    host_secrets::set_secret(TV, None)?;
                    Ok("已退出登录".to_owned())
                }
                other => Err(fail("UNKNOWN_ACTION", format!("不支持的操作：{other}")).into()),
            }
        }
    }

    export!(Quark);
}
