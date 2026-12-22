//! Host-independent protocol helpers for the OSM shared pool.

use std::collections::HashSet;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub const DEFAULT_CENTER: &str = "https://shared.55565576.xyz";
pub const DEFAULT_AUTH: &str = "https://auth.55565576.xyz";
pub const DEFAULT_VERSION: &str = "1.0.49";
pub const OFFICIAL_WIKI_URL: &str = "https://hbq0405.github.io/emby-toolkit/zh/";
pub const OFFICIAL_BOT_URL: &str = "https://t.me/metkd_bot";
pub const LIFETIME_EXPIRE: &str = "2099-12-31T23:59:59Z";
pub const RAPID_PROTOCOL: &str = "direct-v1";
const MAX_SIGN_BYTES: u64 = 1024 * 1024;
const VIDEO_EXTS: &[&str] = &[
    "avi", "flv", "iso", "m2ts", "mkv", "mov", "mp4", "mpg", "mpeg", "rmvb", "ts", "wmv",
];

#[derive(Debug, PartialEq, Eq)]
pub struct Fail {
    pub code: String,
    pub message: String,
    pub retryable: bool,
}

pub fn fail(code: &str, message: impl Into<String>, retryable: bool) -> Fail {
    Fail {
        code: code.to_owned(),
        message: message.into(),
        retryable,
    }
}

pub struct Reply {
    pub status: u16,
    pub retry_after: Option<u64>,
    pub body: Value,
}

impl Reply {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub id: String,
    pub title: String,
    pub size_bytes: Option<u64>,
    pub resolution: Option<String>,
    pub source_tag: Option<String>,
    pub subtitle_tag: Option<String>,
    pub extra_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProEntitlement {
    pub is_pro: bool,
    pub tier: String,
    pub plan: String,
    pub expire_time: Option<String>,
    pub status: String,
}

pub fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn validate_base_url(
    configured: Option<&str>,
    default: &str,
    label: &str,
) -> Result<String, Fail> {
    let Some(raw) = configured.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(default.to_owned());
    };
    let rest = raw
        .strip_prefix("https://")
        .or_else(|| raw.strip_prefix("http://"))
        .ok_or_else(|| {
            fail(
                "NOT_CONFIGURED",
                format!("{label}需以 http:// 或 https:// 开头"),
                false,
            )
        })?;
    if rest.split('/').next().unwrap_or_default().is_empty() {
        return Err(fail("NOT_CONFIGURED", format!("{label}无效"), false));
    }
    Ok(raw.trim_end_matches('/').to_owned())
}

pub fn client_version(configured: Option<&str>) -> String {
    configured
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_VERSION)
        .to_owned()
}

pub fn center_headers(
    version: &str,
    server_id_hash: Option<&str>,
    has_body: bool,
) -> Vec<(String, String)> {
    let mut h = vec![("accept".to_owned(), "application/json".to_owned())];
    if has_body {
        h.push(("content-type".to_owned(), "application/json".to_owned()));
    }
    h.push(("user-agent".to_owned(), format!("OSM/{version}")));
    h.push(("x-client-version".to_owned(), version.to_owned()));
    h.push(("x-osm-version".to_owned(), version.to_owned()));
    if let Some(hash) = server_id_hash.filter(|s| !s.is_empty()) {
        h.push(("x-server-id-hash".to_owned(), hash.to_owned()));
    }
    h
}

pub fn auth_headers(version: &str) -> Vec<(String, String)> {
    vec![
        ("content-type".to_owned(), "application/json".to_owned()),
        ("accept".to_owned(), "application/json".to_owned()),
        ("user-agent".to_owned(), format!("OSM/{version}")),
    ]
}

/// Encodes raw bytes with the standard Base64 alphabet (with `=` padding).
pub fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 {
            u32::from(chunk[1])
        } else {
            0
        };
        let b2 = if chunk.len() > 2 {
            u32::from(chunk[2])
        } else {
            0
        };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn format_cny(val: Option<&Value>) -> Option<String> {
    let raw = match val? {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => s.trim().parse::<f64>().ok()?,
        _ => return None,
    };
    if !raw.is_finite() || raw <= 0.0 {
        return None;
    }
    if (raw - raw.round()).abs() < 0.005 {
        Some(format!("￥{}", raw.round() as i64))
    } else {
        Some(format!("￥{raw:.2}"))
    }
}

fn format_cny_cents(cents: u64) -> Option<String> {
    if cents == 0 {
        return None;
    }
    if cents.is_multiple_of(100) {
        Some(format!("￥{}", cents / 100))
    } else {
        Some(format!("￥{}.{:02}", cents / 100, cents % 100))
    }
}

fn find_pricing_tier<'a>(tiers: &'a Value, id: &str) -> Option<&'a Value> {
    if let Some(obj) = tiers.as_object() {
        return obj.get(id);
    }
    tiers.as_array()?.iter().find(|item| {
        text_field(item, &["key", "id"]).is_some_and(|k| k.eq_ignore_ascii_case(id))
            || text_field(item, &["plan"]).is_some_and(|p| normalize_plan(&p) == id)
            || text_field(item, &["tier"]).is_some_and(|t| plan_from_tier(normalize_tier(&t)) == id)
    })
}

fn parse_pricing_tier(
    raw: Option<&Value>,
    id: &str,
    default_name: &str,
    default_price: &str,
    default_summary: &str,
    default_features: &[&str],
    badge: Option<&str>,
) -> (Value, bool) {
    let mut name = default_name.to_owned();
    let mut price = default_price.to_owned();
    let mut original_price: Option<String> = None;
    let mut summary = default_summary.to_owned();
    let mut live_price = false;
    if let Some(raw_val) = raw
        && let Some(obj) = raw_val.as_object()
    {
        if let Some(label) = text_field(raw_val, &["label", "name", "title"]) {
            name = label;
        }
        if let Some(p) = opt_u64(obj.get("amount_cents"))
            .and_then(format_cny_cents)
            .or_else(|| {
                format_cny(
                    obj.get("price")
                        .or_else(|| obj.get("current_price"))
                        .or_else(|| obj.get("amount")),
                )
            })
        {
            price = p;
            live_price = true;
        }
        if let Some(orig) = opt_u64(obj.get("original_amount_cents"))
            .and_then(format_cny_cents)
            .or_else(|| format_cny(obj.get("original_price").or_else(|| obj.get("list_price"))))
            && orig != price
        {
            original_price = Some(orig);
        }
        if let Some(desc) = text_field(raw_val, &["summary", "note", "description", "subtitle"]) {
            summary = desc;
        } else if let Some(limit) = opt_u64(
            obj.get("library_limit")
                .or_else(|| obj.get("max_libraries")),
        ) && limit > 0
        {
            summary = format!("最多 {limit} 个媒体库");
        }
    }
    (
        json!({
            "id": id,
            "name": name,
            "price": price,
            "original_price": original_price,
            "badge": badge,
            "summary": summary,
            "features": default_features,
        }),
        live_price,
    )
}

/// Builds the generic `PluginInfoTab` payload displaying OSM official authorization channels.
pub fn build_purchase_info(pricing_body: Option<&Value>, qr_data_url: &str) -> Value {
    let tiers_val = pricing_body.and_then(|v| v.get("tiers"));
    let server_fallback = pricing_body
        .and_then(|v| v.get("fallback"))
        .and_then(Value::as_bool)
        == Some(true);
    let (plus, plus_live) = parse_pricing_tier(
        tiers_val.and_then(|t| find_pricing_tier(t, "plus")),
        "plus",
        "Plus 终身",
        "￥188",
        "最多 8 个媒体库",
        &[
            "共享池资源检索与 115 入库",
            "每日按档位获赠共享池额度",
            "永久授权支持换绑",
        ],
        Some("轻量之选"),
    );
    let (pro, pro_live) = parse_pricing_tier(
        tiers_val.and_then(|t| find_pricing_tier(t, "pro")),
        "pro",
        "Pro 终身",
        "￥299",
        "媒体库无限制",
        &[
            "共享池完整检索与双通道入库",
            "每日按档位获赠更高额度",
            "永久授权支持换绑",
        ],
        Some("推荐"),
    );
    let live_ok = !server_fallback && (plus_live || pro_live);
    let fetched_at = if live_ok {
        "报价实时同步自 OSM 官方授权服务（auth.55565576.xyz）"
    } else {
        "未能实时获取当前优惠价，以上为参考价，请以作者官方报价为准"
    };
    json!({
        "title": "获取 OSM 官方授权",
        "subtitle": "所有费用均直接归属 OSM 原作者，Meridian 插件不收取任何费用，也不经手任何交易。",
        "badges": ["原作者官方收款码", "支持微信扫码"],
        "tiers": [plus, pro],
        "qr": {
            "title": "微信扫码付款（原作者官方收款码）",
            "image_data_url": qr_data_url,
            "caption": "付款时无需备注敏感信息，完成后请保留微信支付交易单号用于兑换。"
        },
        "steps": [
            "选择 Plus 或 Pro 档位，使用微信扫描左侧收款码完成付款。",
            "在微信账单中复制本次付款的「交易单号」。",
            "点击下方「联系 @ETK大管家」发送付款凭证与交易单号，领取授权码。",
            "切回「插件设置」分页填入授权码，点击「激活 / 换绑并连接」。"
        ],
        "notices": [
            {
                "title": "共享池贡献点充值说明",
                "body": "若每日获赠额度不够用，可同样扫描上方作者官方微信收款码进行共享池贡献点充值。付款后将微信支付单号与你在 OSM 中心绑定的 Telegram 账号（TGID）发给 @ETK大管家 即可入账。选集转存功能可按需勾选单集秒传，避免整季秒传消耗过多点数。"
            }
        ],
        "links": [
            { "label": "联系 @ETK大管家 兑换授权 / 充值", "url": OFFICIAL_BOT_URL },
            { "label": "OSM 官方文档 (Wiki)", "url": OFFICIAL_WIKI_URL }
        ],
        "fetched_at": fetched_at,
    })
}

fn detail_text(body: &Value) -> String {
    if let Some(detail) = body.get("detail") {
        if let Some(s) = detail.as_str() {
            return s.trim().to_owned();
        }
        if let Some(m) = detail.get("message").and_then(Value::as_str) {
            return m.trim().to_owned();
        }
    }
    body.get("message")
        .or_else(|| body.get("msg"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_owned()
}

pub fn center_failure(r: &Reply, current_version: &str) -> Fail {
    let detail = detail_text(&r.body);
    match r.status {
        426 => {
            let min_ver = r
                .body
                .get("min_client_version")
                .and_then(Value::as_str)
                .unwrap_or("未知");
            fail(
                "UPGRADE_VERSION",
                format!(
                    "共享中心要求最低版本 {min_ver}（当前 {current_version}），请在插件设置中更新「客户端版本号」"
                ),
                false,
            )
        }
        401 | 403 => fail(
            "UNAUTHORIZED",
            if detail.is_empty() || detail.eq_ignore_ascii_case("invalid ServerID") {
                "设备身份未激活或已被中心拒绝，请重新点击「激活 / 换绑并连接」".to_owned()
            } else {
                detail
            },
            false,
        ),
        429 => {
            let wait = r
                .body
                .get("detail")
                .and_then(|d| d.get("retry_after"))
                .and_then(Value::as_u64)
                .or(r.retry_after);
            let msg = match wait {
                Some(s) => format!("共享中心请求过于频繁，请 {s} 秒后再试"),
                None => "共享中心请求过于频繁，请稍后再试".to_owned(),
            };
            fail("RATE_LIMITED", msg, true)
        }
        409 => {
            let retryable = detail.contains("no_available_holder")
                || detail.contains("没有在线签名端")
                || detail.contains("正在处理其他任务")
                || detail.contains("冷却");
            fail(
                "CONFLICT",
                if detail.is_empty() {
                    "共享中心返回冲突（409）".to_owned()
                } else {
                    detail
                },
                retryable,
            )
        }
        s if s >= 500 => fail(
            "UPSTREAM",
            if detail.is_empty() {
                format!("共享中心暂时不可用（{s}）")
            } else {
                format!("共享中心暂时不可用（{s}）：{detail}")
            },
            true,
        ),
        s => fail(
            "BAD_RESPONSE",
            if detail.is_empty() {
                format!("共享中心返回 {s}")
            } else {
                detail
            },
            false,
        ),
    }
}

pub fn normalize_tier(value: &str) -> &'static str {
    match value.trim().to_ascii_uppercase().as_str() {
        "M" | "MONTH" | "MONTHLY" | "MONTH_CARD" | "月" | "月卡" | "月付" | "月费" => "M",
        "Q" | "QUARTER" | "QUARTERLY" | "QUARTER_CARD" | "季" | "季卡" | "季付" | "季费" => {
            "Q"
        }
        "Y" | "YEAR" | "YEARLY" | "ANNUAL" | "YEAR_CARD" | "年" | "年卡" | "年付" | "年费" => {
            "Y"
        }
        "L" | "LIFETIME" | "FOREVER" | "PERMANENT" | "LIFETIME_CARD" | "永久" | "终身"
        | "终身卡" => "L",
        "PLUS" | "PL" | "P_PLUS" | "PLUS_CARD" => "PLUS",
        "PRO" | "P_PRO" | "PRO_CARD" => "PRO",
        "C" | "TRIAL" | "TRIAL_CARD" | "体验" | "体验卡" => "C",
        _ => "",
    }
}

fn normalize_plan(value: &str) -> &'static str {
    let norm = value.trim().to_ascii_lowercase().replace(['-', ' '], "_");
    match norm.as_str() {
        "plus" | "pl" | "p_plus" => "plus",
        "pro" | "p_pro" => "pro",
        "legacy" | "legacy_pro" | "old_pro" => "legacy_pro",
        _ => "",
    }
}

fn plan_from_tier(tier: &str) -> &'static str {
    match tier {
        "PLUS" => "plus",
        "PRO" | "L" => "pro",
        "M" | "Q" | "Y" | "C" => "legacy_pro",
        _ => "",
    }
}

fn tier_from_plan(plan: &str) -> &'static str {
    match plan {
        "plus" => "PLUS",
        "pro" => "PRO",
        _ => "",
    }
}

pub fn parse_auth_entitlement(body: &Value) -> ProEntitlement {
    let ok = body.get("success").and_then(Value::as_bool) == Some(true);
    let is_pro = ok && body.get("is_pro").and_then(Value::as_bool) == Some(true);
    let raw_plan = body
        .get("plan")
        .or_else(|| body.get("pro_plan"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let raw_tier = body
        .get("tier")
        .or_else(|| body.get("pro_tier"))
        .or_else(|| body.get("level"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let mut plan = normalize_plan(raw_plan);
    let mut tier = normalize_tier(raw_tier);
    if tier.is_empty() {
        tier = tier_from_plan(plan);
    }
    if plan.is_empty() {
        plan = plan_from_tier(tier);
    }
    let expire_time = body
        .get("expire_time")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            (is_pro && (matches!(plan, "plus" | "pro") || tier == "L"))
                .then(|| LIFETIME_EXPIRE.to_owned())
        });
    let status = if is_pro {
        "active"
    } else if ok {
        "free"
    } else {
        "invalid"
    };
    ProEntitlement {
        is_pro,
        tier: tier.to_owned(),
        plan: if is_pro { plan } else { "free" }.to_owned(),
        expire_time,
        status: status.to_owned(),
    }
}

fn truthy(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        Some(Value::String(s)) => matches!(
            s.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "y" | "on"
        ),
        _ => false,
    }
}

fn opt_u64(v: Option<&Value>) -> Option<u64> {
    match v? {
        Value::Number(n) => n
            .as_u64()
            .or_else(|| n.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64)),
        Value::String(s) => {
            let t = s.trim().replace(',', "").to_ascii_uppercase();
            if t.is_empty() {
                return None;
            }
            if let Ok(n) = t.parse::<u64>() {
                return Some(n);
            }
            let split = t
                .find(|c: char| !(c.is_ascii_digit() || c == '.'))
                .unwrap_or(t.len());
            let (num, unit) = t.split_at(split);
            let n = num.parse::<f64>().ok()?;
            let mul = match unit.trim() {
                "" | "B" => 1.0,
                "KB" | "K" | "KIB" => 1024.0,
                "MB" | "M" | "MIB" => 1024.0 * 1024.0,
                "GB" | "G" | "GIB" => 1024.0 * 1024.0 * 1024.0,
                "TB" | "T" | "TIB" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
                _ => return None,
            };
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            Some((n * mul) as u64)
        }
        _ => None,
    }
}

fn opt_i64(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn text_field(v: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| match v.get(*k) {
        Some(Value::String(s)) => {
            let t = s.trim();
            (!t.is_empty()).then(|| t.to_owned())
        }
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    })
}

fn parse_json_obj(v: Option<&Value>) -> Value {
    match v {
        Some(Value::Object(_)) => v.cloned().unwrap_or(Value::Null),
        Some(Value::String(s)) => serde_json::from_str(s).unwrap_or(Value::Null),
        _ => Value::Null,
    }
}

fn is_hex_40(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn normalize_source_kind(item: &Value) -> String {
    let raw = text_field(item, &["source_kind", "kind", "item_type", "display_type"])
        .unwrap_or_default()
        .to_ascii_lowercase()
        .replace('-', "_");
    match raw.as_str() {
        "movie" | "movie_file" | "movie_folder" | "film" => "movie".to_owned(),
        "episode" | "episode_file" | "single" => "episode".to_owned(),
        "logical_episode" | "logical_episode_asset" => "logical_episode".to_owned(),
        "logical_season"
        | "season_version_group"
        | "completed_season"
        | "season_pack"
        | "tv_pack"
        | "pack" => "logical_season".to_owned(),
        "season_hub" | "season" | "hub" | "ongoing_hub" => {
            let id = text_field(
                item,
                &["group_id", "logical_group_id", "source_id", "source_ref_id"],
            )
            .unwrap_or_default()
            .to_ascii_lowercase();
            if id.starts_with("svg_") {
                "logical_season".to_owned()
            } else {
                "season_hub".to_owned()
            }
        }
        other => other.to_owned(),
    }
}

pub fn source_id_of_kind(item: &Value, kind: &str) -> String {
    match kind {
        "logical_season" => {
            if let Some(svg) = text_field(item, &["logical_group_id", "group_id"])
                .filter(|id| id.to_ascii_lowercase().starts_with("svg_"))
            {
                return svg;
            }
            text_field(
                item,
                &[
                    "source_id",
                    "source_ref_id",
                    "logical_group_id",
                    "group_id",
                    "id",
                    "hub_id",
                ],
            )
            .unwrap_or_default()
        }
        "logical_episode" => text_field(
            item,
            &[
                "asset_id",
                "source_id",
                "source_ref_id",
                "episode_source_id",
                "id",
            ],
        )
        .unwrap_or_default(),
        _ => text_field(
            item,
            &[
                "source_id",
                "source_ref_id",
                "episode_source_id",
                "asset_id",
                "id",
                "hub_id",
            ],
        )
        .unwrap_or_default(),
    }
}

pub fn source_id_of(item: &Value) -> String {
    source_id_of_kind(item, &normalize_source_kind(item))
}

pub fn has_valid_share_channel(row: &Value) -> bool {
    let channel = row
        .get("share_channel")
        .or_else(|| row.get("logical_season_share_channel"))
        .or_else(|| {
            row.get("logical_group")
                .and_then(|g| g.get("share_channel"))
        });
    let ch_status = channel
        .and_then(|c| c.get("status"))
        .or_else(|| row.get("share_channel_status"))
        .or_else(|| {
            row.get("logical_group")
                .and_then(|g| g.get("share_channel_status"))
        })
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mode = text_field(row, &["preferred_transfer_mode", "transfer_mode"])
        .unwrap_or_default()
        .to_ascii_lowercase();
    truthy(row.get("share_transfer_available"))
        || truthy(row.get("has_valid_share_channel"))
        || truthy(
            row.get("logical_group")
                .and_then(|g| g.get("share_transfer_available")),
        )
        || truthy(
            row.get("logical_group")
                .and_then(|g| g.get("has_valid_share_channel")),
        )
        || mode == "share"
        || ch_status == "valid"
}

fn resource_rows(payload: &Value) -> Vec<Value> {
    if let Some(arr) = payload.as_array() {
        return arr.clone();
    }
    for key in ["items", "results", "resources", "sources"] {
        if let Some(arr) = payload.get(key).and_then(Value::as_array) {
            return arr.clone();
        }
    }
    if let Some(data) = payload.get("data")
        && data != payload
    {
        return resource_rows(data);
    }
    Vec::new()
}

fn version_summary_value(row: &Value, keys: &[&str]) -> Option<String> {
    let containers = [
        Some(row.clone()),
        Some(parse_json_obj(row.get("version_summary"))),
        Some(parse_json_obj(row.get("summary_json"))),
        Some(parse_json_obj(row.get("media_signature_json"))),
        Some(parse_json_obj(row.get("raw_summary_json"))),
        Some(parse_json_obj(row.get("rapid_meta_json"))),
    ];
    for c in containers.into_iter().flatten() {
        if !c.is_object() {
            continue;
        }
        if let Some(val) = text_field(&c, keys) {
            return Some(val);
        }
    }
    None
}

fn parse_season_number(item: &Value) -> Option<u32> {
    if let Some(s) = opt_i64(
        item.get("season_number")
            .or_else(|| item.get("_shared_pool_season_number")),
    ) && s >= 0
    {
        return u32::try_from(s).ok();
    }
    let text = text_field(item, &["title", "name"]).unwrap_or_default();
    let lower = text.to_ascii_lowercase();
    for (idx, _) in lower.match_indices('s') {
        let before_ok = idx == 0 || !lower.as_bytes()[idx - 1].is_ascii_alphanumeric();
        if !before_ok {
            continue;
        }
        let rest = &lower[idx + 1..];
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if (1..=3).contains(&digits.len())
            && let Ok(n) = digits.parse::<u32>()
        {
            return Some(n);
        }
    }
    None
}

fn file_count_of(item: &Value) -> usize {
    if let Some(n) = opt_u64(
        item.get("file_count")
            .or_else(|| item.get("progress_current"))
            .or_else(|| item.get("episode_available")),
    ) && n > 0
    {
        return usize::try_from(n).unwrap_or(1);
    }
    let bam = parse_json_obj(item.get("best_asset_map"));
    if let Some(map) = bam.as_object()
        && !map.is_empty()
    {
        return map.len();
    }
    let lg_bam = parse_json_obj(
        item.get("logical_group")
            .and_then(|g| g.get("best_asset_map")),
    );
    if let Some(map) = lg_bam.as_object()
        && !map.is_empty()
    {
        return map.len();
    }
    1
}

fn subtitle_summary(row: &Value) -> Option<String> {
    let mut tags = Vec::new();
    if truthy(row.get("has_mandarin_audio")) {
        tags.push("国语");
    }
    if truthy(row.get("has_chinese_subtitle")) {
        tags.push("中字");
    }
    if truthy(row.get("has_special_effect_subtitle")) {
        tags.push("特效字幕");
    }
    if truthy(row.get("has_bilingual_subtitle")) {
        tags.push("双语");
    }
    let raw_labels = row.get("tag_labels").and_then(Value::as_array);
    if let Some(labels) = raw_labels {
        for l in labels.iter().filter_map(Value::as_str) {
            match l.trim() {
                "国语" | "中字" | "特效" | "特效字幕" if !tags.contains(&l.trim()) => {
                    tags.push(l.trim());
                }
                _ => {}
            }
        }
    }
    (!tags.is_empty()).then(|| tags.join(" "))
}

fn version_key(item: &Value, idx: usize) -> String {
    if let Some(v) = text_field(item, &["logical_group_id"]).or_else(|| {
        item.get("logical_group")
            .and_then(|g| text_field(g, &["logical_group_id"]))
    }) {
        return format!("lg:{v}");
    }
    if let Some(v) = text_field(item, &["content_version_key"]).or_else(|| {
        item.get("logical_group")
            .and_then(|g| text_field(g, &["content_version_key"]))
    }) {
        return format!("cv:{v}");
    }
    if let Some(v) = text_field(item, &["sha1", "file_sha1"]) {
        return format!("sha1:{}", v.to_ascii_uppercase());
    }
    let id = source_id_of(item);
    if !id.is_empty() {
        return format!("id:{id}");
    }
    format!("row:{idx}")
}

fn flatten_versions(payload: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    for parent in resource_rows(payload) {
        let Some(versions) = parent
            .get("versions")
            .and_then(Value::as_array)
            .filter(|v| !v.is_empty())
        else {
            out.push(parent);
            continue;
        };
        let mut groups: Vec<(String, Vec<Value>)> = Vec::new();
        for (idx, ver) in versions.iter().enumerate() {
            if !ver.is_object() {
                continue;
            }
            let mut item = ver.clone();
            if let Some(obj) = item.as_object_mut() {
                for key in [
                    "title",
                    "name",
                    "tmdb_id",
                    "season_number",
                    "pan_type",
                    "release_year",
                    "year",
                    "poster_path",
                ] {
                    let missing = obj
                        .get(key)
                        .is_none_or(|v| v.is_null() || v.as_str() == Some(""));
                    if missing && let Some(pv) = parent.get(key) {
                        obj.insert(key.to_owned(), pv.clone());
                    }
                }
                obj.remove("versions");
            }
            let key = version_key(&item, idx);
            if let Some((_, list)) = groups.iter_mut().find(|(k, _)| k == &key) {
                list.push(item);
            } else {
                groups.push((key, vec![item]));
            }
        }
        for (_, mut items) in groups {
            items.sort_by_key(|it| !has_valid_share_channel(it));
            if let Some(first) = items.into_iter().next() {
                out.push(first);
            }
        }
    }
    out
}

pub fn parse_cloud_search(
    payload: &Value,
    requested_season: Option<u32>,
    prefer_share_channel: bool,
    include_episodes: bool,
) -> Vec<Candidate> {
    let mut out = Vec::new();
    for item in flatten_versions(payload) {
        if truthy(item.get("is_mine")) {
            continue;
        }
        let source_kind = normalize_source_kind(&item);
        let source_id = source_id_of_kind(&item, &source_kind);
        if source_id.is_empty() {
            continue;
        }
        if !include_episodes && matches!(source_kind.as_str(), "episode" | "logical_episode") {
            continue;
        }
        let season = parse_season_number(&item);
        if let Some(want_season) = requested_season
            && let Some(got_season) = season
            && got_season != want_season
        {
            continue;
        }
        let resolution = version_summary_value(
            &item,
            &["resolution", "resolution_display", "video_resolution"],
        );
        let effect = version_summary_value(
            &item,
            &[
                "effect",
                "effect_key",
                "effect_display",
                "hdr_effect",
                "dynamic_range",
            ],
        );
        let codec = version_summary_value(&item, &["video_codec", "codec", "codec_display"]);
        let subtitle_tag = subtitle_summary(&item);
        let base_title = text_field(&item, &["title", "name", "display_title", "file_name"])
            .unwrap_or_else(|| format!("共享资源 {source_id}"));
        let year = text_field(&item, &["release_year", "year"]);
        let ep_num = opt_i64(item.get("episode_number")).and_then(|e| u32::try_from(e).ok());

        let mut parts = vec![base_title.clone()];
        if source_kind == "movie"
            && let Some(y) = year.as_deref()
            && !base_title.contains(y)
        {
            parts.push(y.to_owned());
        }
        if let Some(s) = season {
            if let Some(e) = ep_num {
                let tag = format!("S{s:02}E{e:02}");
                if !base_title.to_ascii_uppercase().contains(&tag) {
                    parts.push(tag);
                }
            } else {
                let tag = format!("S{s:02}");
                if !base_title.to_ascii_uppercase().contains(&tag) {
                    parts.push(tag);
                }
            }
        }
        for spec in [resolution.as_deref(), effect.as_deref(), codec.as_deref()] {
            if let Some(s) = spec
                && !s.is_empty()
                && s != "-"
                && !s.eq_ignore_ascii_case("unknown")
                && !base_title
                    .to_ascii_lowercase()
                    .contains(&s.to_ascii_lowercase())
            {
                parts.push(s.to_owned());
            }
        }
        let progress_text = text_field(&item, &["progress_text"]);
        if let Some(pt) = progress_text {
            parts.push(format!("{pt}集"));
        } else if matches!(source_kind.as_str(), "logical_season" | "season_hub") {
            let cur = opt_u64(
                item.get("progress_current")
                    .or_else(|| item.get("episode_available")),
            );
            let tot = opt_u64(
                item.get("progress_total")
                    .or_else(|| item.get("episode_total")),
            );
            if let (Some(c), Some(t)) = (cur, tot)
                && t > 0
            {
                parts.push(format!("{c}/{t}集"));
            }
        }
        let is_consistent = item
            .get("season_resource_status")
            .or_else(|| item.get("season_status"))
            .and_then(Value::as_str)
            .is_some_and(|s| s.eq_ignore_ascii_case("consistent"))
            || truthy(item.get("is_completed_certified"));
        if is_consistent {
            parts.push("一致版".to_owned());
        }
        if let Some(st) = subtitle_tag.as_deref() {
            parts.push(st.to_owned());
        }

        let size_bytes = opt_u64(
            item.get("size")
                .or_else(|| item.get("total_size"))
                .or_else(|| item.get("file_size"))
                .or_else(|| item.get("size_bytes")),
        );
        let share_valid = has_valid_share_channel(&item);
        let delivery = if prefer_share_channel && share_valid {
            "p115_share"
        } else {
            "p115_rapid"
        };
        let files_est = file_count_of(&item).max(1) as u64;
        let unlock_points = if delivery == "p115_share" {
            0
        } else {
            opt_u64(item.get("credit_cost")).unwrap_or(files_est)
        };
        let channel = item
            .get("share_channel")
            .or_else(|| item.get("logical_season_share_channel"))
            .or_else(|| {
                item.get("logical_group")
                    .and_then(|g| g.get("share_channel"))
            });
        let share_code = channel.and_then(|c| text_field(c, &["share_code"]));
        let receive_code = channel.and_then(|c| text_field(c, &["receive_code"]));
        let share_channel_id = channel.and_then(|c| text_field(c, &["channel_id"]));

        let osm_source = json!({
            "source_kind": source_kind,
            "source_id": source_id,
            "hub_id": text_field(&item, &["hub_id"]),
            "tmdb_id": text_field(&item, &["tmdb_id"]),
            "item_type": text_field(&item, &["item_type", "display_type"]),
            "season_number": season,
            "episode_number": ep_num,
            "title": base_title,
            "release_year": year,
            "sha1": text_field(&item, &["sha1", "file_sha1"]).map(|s| s.to_ascii_uppercase()),
            "size": size_bytes,
            "file_name": text_field(&item, &["file_name", "name"]),
            "preid": text_field(&item, &["preid", "pre_sha1"]),
            "content_version_key": text_field(&item, &["content_version_key"])
                .or_else(|| item.get("logical_group").and_then(|g| text_field(g, &["content_version_key"]))),
            "share_code": share_code,
            "receive_code": receive_code,
            "share_channel_id": share_channel_id,
            "share_valid": share_valid,
        });

        let expandable = source_kind == "logical_season" || files_est > 1;
        let extra = json!({
            "pan": "115",
            "delivery": delivery,
            "unlock_points": unlock_points,
            "file_count": files_est,
            "expandable": expandable,
            "osm_source": osm_source,
        });
        out.push(Candidate {
            id: format!("{source_kind}:{source_id}"),
            title: parts.join(" "),
            size_bytes,
            resolution,
            source_tag: effect.or(codec),
            subtitle_tag,
            extra_json: extra.to_string(),
        });
    }
    out
}

pub fn share_url_from_channel(channel: &Value) -> Option<String> {
    let item = channel.get("item").unwrap_or(channel);
    let status = item
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    if status != "valid" {
        return None;
    }
    let code = text_field(item, &["share_code"])?;
    let pass = text_field(item, &["receive_code"]);
    Some(match pass {
        Some(p) => format!("https://115.com/s/{code}?password={p}"),
        None => format!("https://115.com/s/{code}"),
    })
}

fn file_size_from_value(v: &Value) -> u64 {
    if let Some(s) = opt_u64(
        v.get("size")
            .or_else(|| v.get("file_size"))
            .or_else(|| v.get("size_bytes")),
    ) && s > 0
    {
        return s;
    }
    for key in [
        "rapid_meta_json",
        "media_signature_json",
        "summary_json",
        "raw_summary_json",
        "version_summary",
    ] {
        let nested = parse_json_obj(v.get(key));
        if let Some(s) = opt_u64(
            nested
                .get("size")
                .or_else(|| nested.get("file_size"))
                .or_else(|| nested.get("size_bytes"))
                .or_else(|| nested.get("total_size")),
        ) && s > 0
        {
            return s;
        }
    }
    0
}

fn is_video_name(name: &str) -> bool {
    let Some((_, ext)) = name.rsplit_once('.') else {
        return false;
    };
    VIDEO_EXTS.contains(&ext.to_ascii_lowercase().as_str())
}

fn extract_best_asset_map_files(container: &Value, default_kind: &str) -> Vec<Value> {
    let map_val = parse_json_obj(container.get("best_asset_map"));
    let Some(map) = map_val.as_object().filter(|m| !m.is_empty()) else {
        return Vec::new();
    };
    let mut keys: Vec<&String> = map.keys().collect();
    keys.sort_by_key(|k| k.parse::<u32>().unwrap_or(u32::MAX));
    let mut out = Vec::new();
    for k in keys {
        let Some(entry) = map.get(k).filter(|v| v.is_object()) else {
            return Vec::new();
        };
        let sha1 = text_field(entry, &["sha1", "file_sha1"])
            .map(|s| s.to_ascii_uppercase())
            .unwrap_or_default();
        let size = file_size_from_value(entry);
        let file_name = text_field(entry, &["file_name", "name"]).unwrap_or_default();
        if !is_hex_40(&sha1) || size == 0 || file_name.is_empty() {
            return Vec::new();
        }
        let mut obj = entry.clone();
        if let Some(m) = obj.as_object_mut() {
            m.insert("sha1".to_owned(), json!(sha1));
            m.insert("size".to_owned(), json!(size));
            m.insert("file_name".to_owned(), json!(file_name));
            if default_kind == "logical_episode" {
                m.insert("source_kind".to_owned(), json!("logical_episode"));
            } else {
                m.entry("source_kind".to_owned())
                    .or_insert_with(|| json!(default_kind));
            }
            if let Some(aid) = text_field(entry, &["asset_id", "source_id", "source_ref_id"]) {
                m.insert("source_id".to_owned(), json!(aid));
            }
        }
        out.push(obj);
    }
    out
}

pub fn extract_manifest_files(manifest: &Value) -> Vec<Value> {
    let Some(rows) = manifest
        .get("files")
        .or_else(|| manifest.get("items"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut seen: HashSet<(String, String)> = HashSet::new();
    for raw in rows {
        if !raw.is_object() {
            continue;
        }
        let Some(sha1) = text_field(raw, &["sha1", "file_sha1"])
            .map(|s| s.to_ascii_uppercase())
            .filter(|s| is_hex_40(s))
        else {
            continue;
        };
        let size = file_size_from_value(raw);
        let Some(file_name) = text_field(raw, &["file_name", "name"]) else {
            continue;
        };
        let Some(id) = text_field(
            raw,
            &[
                "asset_id",
                "source_id",
                "source_ref_id",
                "episode_source_id",
            ],
        ) else {
            continue;
        };
        if size == 0 || !seen.insert((sha1.clone(), file_name.clone())) {
            continue;
        }
        let mut entry = raw.clone();
        if let Some(m) = entry.as_object_mut() {
            m.insert("sha1".to_owned(), json!(sha1));
            m.insert("size".to_owned(), json!(size));
            m.insert("file_name".to_owned(), json!(file_name));
            m.insert("source_kind".to_owned(), json!("logical_episode"));
            m.insert("source_id".to_owned(), json!(id));
        }
        found.push(entry);
    }
    found
}

pub fn extract_rapid_files(payload: &Value, default_kind: &str) -> Vec<Value> {
    for candidate in [
        Some(payload),
        payload.get("logical_group"),
        payload.get("item"),
        payload.get("detail"),
    ]
    .into_iter()
    .flatten()
    {
        let fixed = extract_best_asset_map_files(candidate, default_kind);
        if !fixed.is_empty() {
            return fixed;
        }
    }
    let mut found = Vec::new();
    let mut seen: HashSet<(String, String)> = HashSet::new();
    fn walk(
        value: &Value,
        depth: usize,
        default_kind: &str,
        found: &mut Vec<Value>,
        seen: &mut HashSet<(String, String)>,
    ) {
        if depth > 8 {
            return;
        }
        if let Some(arr) = value.as_array() {
            for item in arr {
                walk(item, depth + 1, default_kind, found, seen);
            }
            return;
        }
        let Some(obj) = value.as_object() else { return };
        if let Some(sha1) =
            text_field(value, &["sha1", "file_sha1"]).map(|s| s.to_ascii_uppercase())
            && is_hex_40(&sha1)
        {
            let size = file_size_from_value(value);
            if size > 0 {
                let name = text_field(value, &["file_name", "name"]).unwrap_or_default();
                let key = (sha1.clone(), name.clone());
                if seen.insert(key) {
                    let mut entry = value.clone();
                    if let Some(m) = entry.as_object_mut() {
                        m.insert("sha1".to_owned(), json!(sha1));
                        m.insert("size".to_owned(), json!(size));
                        if !name.is_empty() {
                            m.insert("file_name".to_owned(), json!(name));
                        }
                        m.entry("source_kind".to_owned())
                            .or_insert_with(|| json!(default_kind));
                    }
                    found.push(entry);
                }
            }
        }
        for key in [
            "files",
            "items",
            "item",
            "sources",
            "resources",
            "versions",
            "children",
            "pack_items",
            "data",
            "results",
            "detail",
            "manifest",
            "payload_json",
            "rapid_meta_json",
        ] {
            if let Some(child) = obj.get(key) {
                walk(child, depth + 1, default_kind, found, seen);
            }
        }
    }
    walk(payload, 0, default_kind, &mut found, &mut seen);
    found
}

pub fn select_files_for_source(source: &Value, mut files: Vec<Value>) -> Vec<Value> {
    let kind = normalize_source_kind(source);
    let wanted_sha1 = text_field(source, &["sha1", "file_sha1"]).map(|s| s.to_ascii_uppercase());
    let wanted_id = source_id_of_kind(source, &kind);
    if matches!(kind.as_str(), "movie" | "episode" | "logical_episode")
        && let Some(sha1) = wanted_sha1.as_deref()
        && is_hex_40(sha1)
    {
        let mut fallback = None;
        for f in files {
            let fs = text_field(&f, &["sha1", "file_sha1"])
                .map(|s| s.to_ascii_uppercase())
                .unwrap_or_default();
            if fs != sha1 {
                continue;
            }
            if !wanted_id.is_empty() && source_id_of_kind(&f, &kind) == wanted_id {
                return vec![f];
            }
            if fallback.is_none() {
                fallback = Some(f);
            }
        }
        return fallback.into_iter().collect();
    }
    let videos: Vec<Value> = files
        .drain(..)
        .filter(|f| {
            let name = text_field(f, &["file_name", "name"]).unwrap_or_default();
            name.is_empty() || is_video_name(&name)
        })
        .collect();
    videos
}

pub fn build_rapid_plan(source: &Value, files: &[Value]) -> Result<Value, Fail> {
    let source_kind = normalize_source_kind(source);
    let source_id = source_id_of_kind(source, &source_kind);
    let mut plan_files = Vec::new();
    for f in files {
        let sha1 = text_field(f, &["sha1", "file_sha1"])
            .map(|s| s.to_ascii_uppercase())
            .filter(|s| is_hex_40(s))
            .ok_or_else(|| fail("BAD_RESPONSE", "共享中心返回的文件缺少有效 SHA-1", false))?;
        let size_bytes = file_size_from_value(f);
        if size_bytes == 0 {
            return Err(fail("BAD_RESPONSE", "共享中心返回的文件大小无效", false));
        }
        let file_name =
            text_field(f, &["file_name", "name"]).unwrap_or_else(|| format!("{sha1}.mkv"));
        let pre_sha1 = text_field(f, &["preid", "pre_sha1"])
            .map(|s| s.to_ascii_uppercase())
            .filter(|s| is_hex_40(s));
        let f_kind = {
            let k = normalize_source_kind(f);
            if k.is_empty() { source_kind.clone() } else { k }
        };
        let f_id = {
            let id = source_id_of_kind(f, &f_kind);
            if id.is_empty() { source_id.clone() } else { id }
        };
        let episode_number = opt_i64(f.get("episode_number").or_else(|| f.get("ep_num")))
            .filter(|&e| e > 0)
            .and_then(|e| u32::try_from(e).ok());
        let mut entry = json!({
            "file_name": file_name,
            "sha1": sha1,
            "size_bytes": size_bytes,
            "pre_sha1": pre_sha1,
            "points": 1,
            "token": {
                "source_kind": f_kind,
                "source_id": f_id,
            }
        });
        if let (Some(ep), Some(obj)) = (episode_number, entry.as_object_mut()) {
            obj.insert("episode_number".to_owned(), json!(ep));
        }
        plan_files.push(entry);
    }
    if plan_files.is_empty() {
        return Err(fail(
            "NOT_FOUND",
            "共享中心没有返回可秒传的视频文件清单",
            false,
        ));
    }
    let atomic = source_kind == "logical_season" && plan_files.len() > 1;
    let folder_name = if atomic {
        let title = text_field(source, &["title"]).unwrap_or_else(|| "共享季包".to_owned());
        let year = text_field(source, &["release_year"])
            .map(|y| format!(" ({y})"))
            .unwrap_or_default();
        let tmdb = text_field(source, &["tmdb_id"])
            .map(|id| format!(" {{tmdb={id}}}"))
            .unwrap_or_default();
        let season = opt_i64(source.get("season_number"))
            .map(|s| format!(" - Season {s:02}"))
            .unwrap_or_default();
        Some(format!("{title}{year}{tmdb}{season}"))
    } else {
        None
    };
    Ok(json!({
        "kind": "p115_rapid",
        "folder_name": folder_name,
        "atomic": atomic,
        "files": plan_files,
    }))
}

pub fn parse_lease_reply(body: &Value) -> Value {
    let allow = body.get("allow").and_then(Value::as_bool) != Some(false)
        && body.get("deferred").and_then(Value::as_bool) != Some(true);
    if allow {
        return json!({
            "allow": true,
            "lease_id": text_field(body, &["lease_id"]),
        });
    }
    let reason =
        text_field(body, &["reason"]).unwrap_or_else(|| "transfer_lease_deferred".to_owned());
    let retryable = matches!(
        reason.as_str(),
        "no_available_holder" | "sign_holder_rate_limited" | "sign_job_busy_waiting_more_holders"
    );
    let code = match reason.as_str() {
        "insufficient_credit" => "INSUFFICIENT_POINTS",
        "no_available_holder"
        | "sign_holder_rate_limited"
        | "sign_job_busy_waiting_more_holders" => "RATE_LIMITED",
        _ => "LEASE_DENIED",
    };
    let label = match reason.as_str() {
        "no_available_holder" => "当前没有在线签名端，请稍后重试",
        "sign_holder_rate_limited" => "签名端正在冷却，请稍后重试",
        "sign_job_busy_waiting_more_holders" => "签名端正在处理其他任务，请稍后重试",
        "source_unavailable:sign_failed" => "资源不可用：签名端无法完成该文件校验",
        "insufficient_credit" => "贡献点/额度不足，共享中心拒绝发放秒传许可",
        _ => "",
    };
    let message = text_field(body, &["message"])
        .filter(|m| m.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)))
        .or_else(|| (!label.is_empty()).then(|| label.to_owned()))
        .unwrap_or_else(|| format!("共享中心未发放秒传许可：{reason}"));
    json!({
        "allow": false,
        "code": code,
        "retryable": retryable,
        "retry_after_secs": 5,
        "message": message,
    })
}

pub fn parse_sign_range(value: &str, size: u64) -> Result<(u64, u64), Fail> {
    let (s, e) = value
        .trim()
        .split_once('-')
        .ok_or_else(|| fail("BAD_REQUEST", "非法签名校验范围", false))?;
    let start = s
        .parse::<u64>()
        .map_err(|_| fail("BAD_REQUEST", "非法签名起始字节", false))?;
    let end = e
        .parse::<u64>()
        .map_err(|_| fail("BAD_REQUEST", "非法签名结束字节", false))?;
    if end < start || end - start + 1 > MAX_SIGN_BYTES || (size > 0 && end >= size) {
        return Err(fail("BAD_REQUEST", "签名校验范围超出限制", false));
    }
    Ok((start, end))
}

pub fn validate_sign_result(
    result: &Value,
    job_id: &str,
    start: u64,
    end: u64,
) -> Result<String, Fail> {
    if result.get("job_id").and_then(Value::as_str) != Some(job_id) {
        return Err(fail("BAD_RESPONSE", "签名端返回的任务编号不匹配", false));
    }
    let has_receipt = match result.get("receipt") {
        None | Some(Value::Null | Value::Bool(false)) => false,
        Some(Value::String(s)) => !s.trim().is_empty(),
        Some(Value::Object(m)) => !m.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(_) => true,
    };
    if !has_receipt {
        return Err(fail("BAD_RESPONSE", "签名端未返回回执", false));
    }
    let status = result
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if status == "failed" {
        return Ok(String::new());
    }
    let sign_val = text_field(result, &["sign_val"])
        .map(|s| s.to_ascii_uppercase())
        .filter(|s| is_hex_40(s))
        .ok_or_else(|| fail("BAD_RESPONSE", "签名端返回的 sign_val 无效", false))?;
    let expected_len = end - start + 1;
    let byte_len = opt_u64(result.get("byte_len")).unwrap_or(0);
    let r_start = opt_u64(result.get("range_start")).unwrap_or(u64::MAX);
    let r_end = opt_u64(result.get("range_end")).unwrap_or(u64::MAX);
    if byte_len != expected_len || r_start != start || r_end != end {
        return Err(fail("BAD_RESPONSE", "签名端返回的校验区间不匹配", false));
    }
    Ok(sign_val)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn to_map(headers: Vec<(String, String)>) -> HashMap<String, String> {
        headers.into_iter().collect()
    }

    #[test]
    fn headers_use_osm_only() {
        let h = to_map(center_headers("1.0.49", Some("abc"), true));
        assert_eq!(h["user-agent"], "OSM/1.0.49");
        assert_eq!(h["x-client-version"], "1.0.49");
        assert_eq!(h["x-osm-version"], "1.0.49");
        assert_eq!(h["x-server-id-hash"], "abc");
        assert!(!h.contains_key("x-etkn-version"));
        assert!(!h.contains_key("x-etk-version"));

        let h2 = to_map(center_headers("1.0.49", None, false));
        assert_eq!(h2["user-agent"], "OSM/1.0.49");
        assert!(!h2.contains_key("x-server-id-hash"));
        assert!(!h2.contains_key("content-type"));

        let ah = to_map(auth_headers("1.0.49"));
        assert_eq!(ah["user-agent"], "OSM/1.0.49");
    }

    #[test]
    fn purchase_info_supports_live_pricing_and_fallback() {
        let live_array = json!({
            "success": true,
            "ok": true,
            "source": "PAY_AMOUNT_TIER_MAP",
            "currency": "CNY",
            "tiers": [
                { "tier": "PLUS", "plan": "plus", "key": "plus", "label": "Plus 终身", "amount_cents": 3300, "amount": "33", "currency": "CNY", "note": "最多 8 个媒体库" },
                { "tier": "PRO", "plan": "pro", "key": "pro", "label": "Pro 终身", "amount_cents": 6600, "amount": "66", "currency": "CNY", "note": "媒体库无限制" }
            ],
            "fallback": false
        });
        let info = build_purchase_info(Some(&live_array), "data:image/jpeg;base64,AA==");
        assert_eq!(info["tiers"][0]["price"], "￥33");
        assert_eq!(info["tiers"][0]["summary"], "最多 8 个媒体库");
        assert_eq!(info["tiers"][1]["price"], "￥66");
        assert_eq!(info["tiers"][1]["summary"], "媒体库无限制");
        assert!(info["fetched_at"].as_str().unwrap().contains("实时同步"));
        assert!(
            info["notices"][0]["title"]
                .as_str()
                .unwrap()
                .contains("贡献点")
        );
        assert!(
            info["links"]
                .as_array()
                .unwrap()
                .iter()
                .any(|l| l["url"] == OFFICIAL_WIKI_URL)
        );

        let cents = json!({
            "tiers": [
                { "key": "plus", "amount_cents": 3350, "original_amount_cents": 18800, "note": "活动价" }
            ],
            "fallback": false
        });
        let cents_info = build_purchase_info(Some(&cents), "data:image/jpeg;base64,AA==");
        assert_eq!(cents_info["tiers"][0]["price"], "￥33.50");
        assert_eq!(cents_info["tiers"][0]["original_price"], "￥188");
        assert_eq!(cents_info["tiers"][0]["summary"], "活动价");
        assert!(
            cents_info["fetched_at"]
                .as_str()
                .unwrap()
                .contains("实时同步")
        );

        let live_object = json!({
            "tiers": {
                "plus": { "price": 33, "original_price": 188, "library_limit": 8 },
                "pro": { "price": 66, "original_price": 299, "summary": "媒体库无限制" }
            }
        });
        let obj_info = build_purchase_info(Some(&live_object), "data:image/jpeg;base64,AA==");
        assert_eq!(obj_info["tiers"][0]["price"], "￥33");
        assert_eq!(obj_info["tiers"][0]["original_price"], "￥188");
        assert_eq!(obj_info["tiers"][0]["summary"], "最多 8 个媒体库");
        assert_eq!(obj_info["tiers"][1]["price"], "￥66");
        assert_eq!(obj_info["tiers"][1]["original_price"], "￥299");
        assert!(
            obj_info["fetched_at"]
                .as_str()
                .unwrap()
                .contains("实时同步")
        );

        let server_fb = json!({
            "tiers": [
                { "key": "plus", "amount_cents": 18800, "note": "最多 8 个媒体库" }
            ],
            "fallback": true
        });
        let fb_info = build_purchase_info(Some(&server_fb), "data:image/jpeg;base64,AA==");
        assert!(fb_info["fetched_at"].as_str().unwrap().contains("参考价"));

        let fallback = build_purchase_info(None, "data:image/jpeg;base64,AA==");
        assert_eq!(fallback["tiers"][0]["price"], "￥188");
        assert_eq!(fallback["tiers"][1]["price"], "￥299");
        assert!(fallback["fetched_at"].as_str().unwrap().contains("参考价"));
    }

    #[test]
    fn base64_encode_matches_standard_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn failure_messages_cover_426_401_429() {
        let r426 = Reply {
            status: 426,
            retry_after: None,
            body: json!({ "min_client_version": "1.0.99" }),
        };
        let f = center_failure(&r426, "1.0.49");
        assert_eq!(f.code, "UPGRADE_VERSION");
        assert!(f.message.contains("1.0.99"));
        assert!(!f.retryable);

        let r429 = Reply {
            status: 429,
            retry_after: Some(10),
            body: json!({}),
        };
        assert!(center_failure(&r429, "1.0.49").retryable);

        let r401 = Reply {
            status: 401,
            retry_after: None,
            body: json!({ "detail": "invalid ServerID" }),
        };
        assert_eq!(center_failure(&r401, "1.0.49").code, "UNAUTHORIZED");
    }

    #[test]
    fn cloud_search_flattens_versions_and_marks_dual_channels() {
        let payload = json!({
            "items": [
                {
                    "title": "Dune",
                    "tmdb_id": "438631",
                    "release_year": 2021,
                    "source_kind": "movie",
                    "versions": [
                        {
                            "source_id": "mov_share",
                            "source_kind": "movie",
                            "sha1": "A".repeat(40),
                            "size": 1000,
                            "resolution": "2160p",
                            "share_channel": { "status": "valid", "share_code": "sw123", "receive_code": "ab12" }
                        },
                        {
                            "source_id": "mov_rapid",
                            "source_kind": "movie",
                            "sha1": "B".repeat(40),
                            "size": 2000,
                            "resolution": "1080p",
                            "has_chinese_subtitle": true
                        },
                        {
                            "source_id": "mov_mine",
                            "source_kind": "movie",
                            "is_mine": true,
                            "sha1": "C".repeat(40),
                            "size": 3000
                        }
                    ]
                }
            ]
        });
        let found = parse_cloud_search(&payload, None, true, true);
        assert_eq!(found.len(), 2);
        let e0: Value = serde_json::from_str(&found[0].extra_json).unwrap();
        assert_eq!(e0["delivery"], "p115_share");
        assert_eq!(e0["unlock_points"], 0);
        let e1: Value = serde_json::from_str(&found[1].extra_json).unwrap();
        assert_eq!(e1["delivery"], "p115_rapid");
        assert_eq!(e1["unlock_points"], 1);
        assert_eq!(found[1].subtitle_tag.as_deref(), Some("中字"));
    }

    #[test]
    fn rapid_plan_builds_atomic_season_from_manifest() {
        let source = json!({
            "source_kind": "logical_season",
            "source_id": "svg_1",
            "title": "Show",
            "tmdb_id": "123",
            "release_year": "2025",
            "season_number": 1
        });
        let manifest = json!({
            "files": [
                { "asset_id": "a1", "file_name": "Show.S01E01.mkv", "sha1": "a".repeat(40), "size": 100, "episode_number": 1 },
                { "asset_id": "a2", "file_name": "Show.S01E02.mkv", "sha1": "b".repeat(40), "size": 200, "episode_number": 2 }
            ]
        });
        let files = extract_rapid_files(&manifest, "logical_episode");
        let plan = build_rapid_plan(&source, &files).unwrap();
        assert_eq!(plan["kind"], "p115_rapid");
        assert_eq!(plan["atomic"], true);
        assert_eq!(plan["folder_name"], "Show (2025) {tmdb=123} - Season 01");
        assert_eq!(plan["files"][0]["episode_number"], 1);
        assert_eq!(plan["files"][0]["points"], 1);
        assert_eq!(plan["files"][0]["token"]["source_kind"], "logical_episode");
        assert_eq!(plan["files"][0]["token"]["source_id"], "a1");
    }

    #[test]
    fn validates_sign_range_and_result() {
        let (s, e) = parse_sign_range("0-3", 20).unwrap();
        assert_eq!((s, e), (0, 3));
        assert!(parse_sign_range("0-20", 20).is_err());
        let ok = json!({
            "job_id": "j1",
            "status": "done",
            "receipt": "r1",
            "sign_val": "d".repeat(40),
            "byte_len": 4,
            "range_start": 0,
            "range_end": 3
        });
        assert_eq!(
            validate_sign_result(&ok, "j1", 0, 3).unwrap(),
            "D".repeat(40)
        );
        let bad_len = json!({
            "job_id": "j1",
            "status": "done",
            "receipt": "r1",
            "sign_val": "d".repeat(40),
            "byte_len": 5,
            "range_start": 0,
            "range_end": 3
        });
        assert!(validate_sign_result(&bad_len, "j1", 0, 3).is_err());
    }

    #[test]
    fn manifest_legacy_episode_uses_asset_id_and_ignores_summary_item() {
        let source = json!({
            "source_kind": "logical_season",
            "source_id": "svg_42",
            "title": "TestShow",
            "season_number": 1
        });
        let manifest = json!({
            "item": {
                "sha1": "F".repeat(40),
                "size": 999,
                "file_name": "Summary.mkv",
                "source_id": "svg_42"
            },
            "files": [
                {
                    "source_kind": "episode",
                    "source_id": "legacy-1",
                    "asset_id": "lea_1",
                    "file_name": "Show.S01E01.mkv",
                    "sha1": "a".repeat(40),
                    "size": 100
                }
            ]
        });
        let files = extract_manifest_files(&manifest);
        assert_eq!(files.len(), 1);
        let plan = build_rapid_plan(&source, &files).unwrap();
        assert_eq!(plan["files"].as_array().unwrap().len(), 1);
        assert_eq!(plan["files"][0]["token"]["source_kind"], "logical_episode");
        assert_eq!(plan["files"][0]["token"]["source_id"], "lea_1");
    }

    #[test]
    fn logical_season_prefers_svg_logical_group_id_over_hub_id() {
        let row = json!({
            "source_kind": "season_hub",
            "source_id": "hub_1",
            "logical_group_id": "svg_99"
        });
        let kind = normalize_source_kind(&row);
        assert_eq!(kind, "logical_season");
        assert_eq!(source_id_of_kind(&row, &kind), "svg_99");
    }

    #[test]
    fn validate_sign_result_accepts_object_receipt() {
        let base = |receipt: Value| {
            json!({
                "job_id": "j1",
                "status": "done",
                "receipt": receipt,
                "sign_val": "d".repeat(40),
                "byte_len": 4,
                "range_start": 0,
                "range_end": 3
            })
        };
        assert_eq!(
            validate_sign_result(&base(json!({ "sig": "ok" })), "j1", 0, 3).unwrap(),
            "D".repeat(40)
        );
        assert_eq!(
            validate_sign_result(&base(json!("r1")), "j1", 0, 3).unwrap(),
            "D".repeat(40)
        );
        assert!(validate_sign_result(&base(Value::Null), "j1", 0, 3).is_err());
        assert!(validate_sign_result(&base(json!("")), "j1", 0, 3).is_err());
        assert!(validate_sign_result(&base(json!({})), "j1", 0, 3).is_err());
    }
}
