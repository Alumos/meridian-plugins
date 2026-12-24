//! Host-independent protocol helpers for the OSM shared pool.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;

use serde::de::{self, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub const DEFAULT_CENTER: &str = "https://shared.55565576.xyz";
pub const DEFAULT_AUTH: &str = "https://auth.55565576.xyz";
pub const DEFAULT_VERSION: &str = "1.0.55";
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

/// The version sent to the center: the configured one, unless it is older than the version this
/// plugin was checked against (a saved old default would be refused as too low).
pub fn client_version(configured: Option<&str>) -> String {
    let parts = |v: &str| -> Option<Vec<u32>> { v.split('.').map(|p| p.parse().ok()).collect() };
    configured
        .map(str::trim)
        .filter(|v| parts(v) > parts(DEFAULT_VERSION))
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

const QR_SENTINEL: &str = "__MERIDIAN_QR_DATA_URL__";

/// Builds the `PluginInfoTab` JSON string, splicing a pre-encoded ASCII data URL without
/// running `serde_json` escaping across the ~166 KB payload.
#[cfg(test)]
pub fn build_purchase_info_json(pricing_body: Option<&Value>, qr_data_url: &str) -> String {
    let safe_ascii = qr_data_url
        .bytes()
        .all(|b| b.is_ascii() && !matches!(b, b'"' | b'\\' | 0..=0x1f));
    build_purchase_info_json_inner(pricing_body, qr_data_url, safe_ascii)
}

/// Same as [`build_purchase_info_json`], for compile-time validated ASCII QR data URLs.
#[cfg(any(test, target_arch = "wasm32"))]
pub fn build_purchase_info_json_trusted_qr(
    pricing_body: Option<&Value>,
    qr_data_url: &str,
) -> String {
    build_purchase_info_json_inner(pricing_body, qr_data_url, true)
}

fn build_purchase_info_json_inner(
    pricing_body: Option<&Value>,
    qr_data_url: &str,
    safe_ascii: bool,
) -> String {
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
    let mut payload = json!({
        "title": "获取 OSM 官方授权",
        "subtitle": "所有费用均直接归属 OSM 原作者，Meridian 插件不收取任何费用，也不经手任何交易。",
        "badges": ["原作者官方收款码", "支持微信扫码"],
        "tiers": [plus, pro],
        "qr": {
            "title": "微信扫码付款（原作者官方收款码）",
            "image_data_url": if safe_ascii { QR_SENTINEL } else { qr_data_url },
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
    });
    if !safe_ascii {
        return payload.to_string();
    }
    let shell = payload.to_string();
    let needle = "\"__MERIDIAN_QR_DATA_URL__\"";
    if let Some((before, after)) = shell.split_once(needle) {
        let mut out = String::with_capacity(shell.len() + qr_data_url.len() + 2);
        out.push_str(before);
        out.push('"');
        out.push_str(qr_data_url);
        out.push('"');
        out.push_str(after);
        out
    } else {
        payload["qr"]["image_data_url"] = json!(qr_data_url);
        payload.to_string()
    }
}

#[cfg(test)]
pub fn build_purchase_info(pricing_body: Option<&Value>, qr_data_url: &str) -> Value {
    serde_json::from_str(&build_purchase_info_json(pricing_body, qr_data_url)).unwrap()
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

fn truthy_str(s: &str) -> bool {
    matches!(
        s.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "y" | "on"
    )
}

fn parse_u64_str(s: &str) -> Option<u64> {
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

fn opt_u64(v: Option<&Value>) -> Option<u64> {
    match v? {
        Value::Number(n) => n
            .as_u64()
            .or_else(|| n.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64)),
        Value::String(s) => parse_u64_str(s),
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

fn is_hex_40(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn normalize_kind_str(raw: Option<&str>, group_id_hint: Option<&str>) -> String {
    let raw = raw
        .unwrap_or_default()
        .trim()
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
            if group_id_hint
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase()
                .starts_with("svg_")
            {
                "logical_season".to_owned()
            } else {
                "season_hub".to_owned()
            }
        }
        other => other.to_owned(),
    }
}

pub fn normalize_source_kind(item: &Value) -> String {
    let raw = text_field(item, &["source_kind", "kind", "item_type", "display_type"]);
    let id = text_field(
        item,
        &["group_id", "logical_group_id", "source_id", "source_ref_id"],
    );
    normalize_kind_str(raw.as_deref(), id.as_deref())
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

#[derive(Default)]
struct OptText(Option<String>);

impl OptText {
    fn as_deref(&self) -> Option<&str> {
        self.0.as_deref()
    }
}

impl<'de> Deserialize<'de> for OptText {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = OptText;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("optional text")
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                let t = v.trim();
                Ok(OptText((!t.is_empty()).then(|| t.to_owned())))
            }
            fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
                self.visit_str(&v)
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(OptText(Some(v.to_string())))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(OptText(Some(v.to_string())))
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
                Ok(OptText(v.is_finite().then(|| v.to_string())))
            }
            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(OptText(None))
            }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(OptText(None))
            }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(OptText(None))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(OptText(None))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(OptText(None))
            }
        }
        d.deserialize_any(V)
    }
}

#[derive(Default)]
struct OptU64(Option<u64>);

impl<'de> Deserialize<'de> for OptU64 {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = OptU64;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("optional u64 or size string")
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(OptU64(Some(v)))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(OptU64(u64::try_from(v).ok()))
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                Ok(OptU64((v.is_finite() && v >= 0.0).then_some(v as u64)))
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(OptU64(parse_u64_str(v)))
            }
            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(OptU64(None))
            }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(OptU64(None))
            }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(OptU64(None))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(OptU64(None))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(OptU64(None))
            }
        }
        d.deserialize_any(V)
    }
}

#[derive(Default)]
struct OptI64(Option<i64>);

impl<'de> Deserialize<'de> for OptI64 {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = OptI64;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("optional i64")
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(OptI64(Some(v)))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(OptI64(i64::try_from(v).ok()))
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(OptI64(v.trim().parse::<i64>().ok()))
            }
            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(OptI64(None))
            }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(OptI64(None))
            }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(OptI64(None))
            }
            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
                Ok(OptI64(None))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(OptI64(None))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(OptI64(None))
            }
        }
        d.deserialize_any(V)
    }
}

#[derive(Default)]
struct FlexBool(bool);

impl<'de> Deserialize<'de> for FlexBool {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = FlexBool;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("lenient bool")
            }
            fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
                Ok(FlexBool(v))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(FlexBool(v != 0))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(FlexBool(v != 0))
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(FlexBool(truthy_str(v)))
            }
            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(FlexBool(false))
            }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(FlexBool(false))
            }
            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
                Ok(FlexBool(false))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(FlexBool(false))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(FlexBool(false))
            }
        }
        d.deserialize_any(V)
    }
}

/// Counts top-level entries in a JSON object string with zero heap allocations and no nested serde pass.
fn count_json_object_keys(s: &str) -> usize {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= bytes.len() || bytes[i] != b'{' {
        return 0;
    }
    i += 1;
    let mut depth = 1usize;
    let mut in_str = false;
    let mut escaped = false;
    let mut count = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        i += 1;
        if in_str {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' | b'[' => depth += 1,
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return count;
                }
            }
            b':' if depth == 1 => count += 1,
            _ => {}
        }
    }
    0
}

fn write_decimal(buf: &mut [u8], pos: usize, mut val: usize) -> usize {
    if val == 0 {
        buf[pos] = b'0';
        return 1;
    }
    let mut tmp = [0u8; 20];
    let mut len = 0usize;
    while val > 0 {
        tmp[len] = b'0' + (val % 10) as u8;
        val /= 10;
        len += 1;
    }
    for (dst, &src) in buf[pos..pos + len].iter_mut().zip(tmp[..len].iter().rev()) {
        *dst = src;
    }
    len
}

#[inline]
fn has_byte(word: u64, byte: u8) -> bool {
    let x = word ^ u64::from_ne_bytes([byte; 8]);
    (x.wrapping_sub(0x0101_0101_0101_0101) & !x & 0x8080_8080_8080_8080) != 0
}

/// Advances `i` over runs of bytes containing neither `b'"'` nor `b'\\'`, 8 bytes at a time.
#[inline]
fn skip_plain_str_bytes(bytes: &[u8], i: usize) -> usize {
    let mut off = 0usize;
    for chunk in bytes[i..].chunks_exact(8) {
        let word = u64::from_ne_bytes([
            chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
        ]);
        if has_byte(word, b'"') || has_byte(word, b'\\') {
            break;
        }
        off += 8;
    }
    i + off
}

fn scan_raw_json_object_len(bytes: &[u8]) -> Option<(usize, usize)> {
    let mut i = 1usize;
    let mut depth = 1usize;
    let mut in_str = false;
    let mut escaped = false;
    let mut count = 0usize;
    while i < bytes.len() {
        if in_str {
            if !escaped {
                i = skip_plain_str_bytes(bytes, i);
                if i >= bytes.len() {
                    return None;
                }
            }
            let b = bytes[i];
            i += 1;
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        let b = bytes[i];
        i += 1;
        match b {
            b'"' => in_str = true,
            b'{' | b'[' => depth += 1,
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some((i, count));
                }
            }
            b':' if depth == 1 => count += 1,
            _ => {}
        }
    }
    None
}

/// Scans a JSON-encoded string literal starting at `bytes[0] == b'"'`, returning
/// `(bytes_consumed_including_quotes, top_level_object_key_count)` without unescaping to heap.
fn scan_escaped_json_object_len(bytes: &[u8]) -> Option<(usize, usize)> {
    let len = bytes.len();
    let mut i = 1usize;

    // 1) Skip leading whitespace; bail fast if first logical byte is not `{`.
    let first = loop {
        if i >= len {
            return None;
        }
        let b = bytes[i];
        i += 1;
        if b == b'"' {
            return Some((i, 0));
        }
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'\\' {
            if i >= len {
                return None;
            }
            let esc = bytes[i];
            i += 1;
            if matches!(esc, b'n' | b'r' | b't') {
                continue;
            }
            if esc == b'u' {
                if i + 4 > len {
                    return None;
                }
                i += 4;
                break b'x';
            }
            break match esc {
                b'"' => b'"',
                b'\\' => b'\\',
                _ => b'x',
            };
        }
        break b;
    };

    if first != b'{' {
        while i < len {
            i = skip_plain_str_bytes(bytes, i);
            if i >= len {
                return None;
            }
            let b = bytes[i];
            i += 1;
            if b == b'"' {
                return Some((i, 0));
            }
            if b == b'\\' {
                if i >= len {
                    return None;
                }
                i += 1;
            }
        }
        return None;
    }

    // 2) Scan top-level object key colons directly over escaped bytes.
    let mut depth = 1usize;
    let mut inner_in_str = false;
    let mut inner_escaped = false;
    let mut count = 0usize;
    while i < len {
        if inner_in_str {
            if !inner_escaped {
                i = skip_plain_str_bytes(bytes, i);
                if i >= len {
                    return None;
                }
            }
            let b = bytes[i];
            i += 1;
            if b == b'"' {
                // Unescaped quote closes the outer string prematurely.
                return Some((i, 0));
            }
            if b != b'\\' {
                if inner_escaped {
                    inner_escaped = false;
                }
                continue;
            }
            if i >= len {
                return None;
            }
            let esc = bytes[i];
            i += 1;
            if inner_escaped {
                inner_escaped = false;
            } else if esc == b'\\' {
                inner_escaped = true;
            } else if esc == b'"' {
                inner_in_str = false;
            }
            continue;
        }
        let b = bytes[i];
        i += 1;
        if b == b'"' {
            return Some((i, 0));
        }
        let logical = if b == b'\\' {
            if i >= len {
                return None;
            }
            let esc = bytes[i];
            i += 1;
            match esc {
                b'"' => b'"',
                b'\\' => b'\\',
                b'u' => {
                    if i + 4 > len {
                        return None;
                    }
                    i += 4;
                    b'x'
                }
                _ => b'x',
            }
        } else {
            b
        };
        match logical {
            b'"' => inner_in_str = true,
            b'{' | b'[' => depth += 1,
            b'}' | b']' => {
                depth -= 1;
                if depth == 0 {
                    // 3) Confirm only whitespace remains before the closing outer quote.
                    let mut valid = true;
                    while i < len {
                        let t = bytes[i];
                        i += 1;
                        if t == b'"' {
                            return Some((i, if valid { count } else { 0 }));
                        }
                        if t.is_ascii_whitespace() {
                            continue;
                        }
                        if t == b'\\' {
                            if i >= len {
                                return None;
                            }
                            let esc = bytes[i];
                            i += 1;
                            if !matches!(esc, b'n' | b'r' | b't') {
                                valid = false;
                            }
                        } else {
                            valid = false;
                        }
                    }
                    return None;
                }
            }
            b':' if depth == 1 => count += 1,
            _ => {}
        }
    }
    None
}

/// Rewrites every `"best_asset_map"` object or JSON-encoded object string in place to its
/// top-level key count integer so `serde_json` never unescapes or skips multi-KB episode maps.
fn compact_best_asset_map_in_place(buf: &mut Vec<u8>) {
    const KEY: &[u8] = b"\"best_asset_map\"";
    let len = buf.len();
    let mut r = 0usize;
    let mut w = 0usize;
    let mut in_str = false;
    let mut escaped = false;
    let mut last_non_ws = 0u8;
    while r < len {
        if in_str {
            if !escaped {
                let next = skip_plain_str_bytes(buf, r);
                if next > r {
                    if w != r {
                        buf.copy_within(r..next, w);
                    }
                    w += next - r;
                    r = next;
                    if r >= len {
                        break;
                    }
                }
            }
            let b = buf[r];
            if w != r {
                buf[w] = b;
            }
            r += 1;
            w += 1;
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
                last_non_ws = b'"';
            }
            continue;
        }
        let b = buf[r];
        if b == b'"' && matches!(last_non_ws, b'{' | b',') && buf[r..].starts_with(KEY) {
            let mut p = r + KEY.len();
            while p < len && buf[p].is_ascii_whitespace() {
                p += 1;
            }
            if p < len && buf[p] == b':' {
                p += 1;
                while p < len && buf[p].is_ascii_whitespace() {
                    p += 1;
                }
                if p < len {
                    let replacement = match buf[p] {
                        b'"' => scan_escaped_json_object_len(&buf[p..]),
                        b'{' => scan_raw_json_object_len(&buf[p..]),
                        b'0'..=b'9' | b'-' => {
                            let mut q = p;
                            while q < len
                                && matches!(buf[q], b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')
                            {
                                q += 1;
                            }
                            Some((q - p, 0))
                        }
                        _ => None,
                    };
                    if let Some((used, count)) = replacement {
                        let prefix_len = p - r;
                        if w != r {
                            buf.copy_within(r..p, w);
                        }
                        w += prefix_len;
                        w += write_decimal(buf, w, count);
                        r = p + used;
                        last_non_ws = b'0';
                        continue;
                    }
                }
            }
        }
        if w != r {
            buf[w] = b;
        }
        r += 1;
        w += 1;
        if b == b'"' {
            in_str = true;
            last_non_ws = b'"';
        } else if !b.is_ascii_whitespace() {
            last_non_ws = b;
        }
    }
    buf.truncate(w);
}

/// Counts entries in a JSON object (or JSON-encoded object string) with zero heap allocations.
#[derive(Default)]
struct MapLen(usize);

impl<'de> Deserialize<'de> for MapLen {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = MapLen;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("map, integer count, or JSON-encoded map string")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut count = 0usize;
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {
                    count += 1;
                }
                Ok(MapLen(count))
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(MapLen(count_json_object_keys(v)))
            }
            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(MapLen(0))
            }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(MapLen(0))
            }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(MapLen(0))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(MapLen(usize::try_from(v).unwrap_or(0)))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(MapLen(usize::try_from(v).unwrap_or(0)))
            }
            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
                Ok(MapLen(0))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(MapLen(0))
            }
        }
        d.deserialize_any(V)
    }
}

#[derive(Default)]
struct LenientTags(Vec<String>);

impl<'de> Deserialize<'de> for LenientTags {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = LenientTags;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("optional tag string array")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut out = Vec::new();
                while let Some(item) = seq.next_element::<OptText>()? {
                    if let Some(s) = item.0 {
                        out.push(s);
                    }
                }
                Ok(LenientTags(out))
            }
            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(LenientTags(Vec::new()))
            }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(LenientTags(Vec::new()))
            }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(LenientTags(Vec::new()))
            }
            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
                Ok(LenientTags(Vec::new()))
            }
            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
                Ok(LenientTags(Vec::new()))
            }
            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
                Ok(LenientTags(Vec::new()))
            }
            fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
                Ok(LenientTags(Vec::new()))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(LenientTags(Vec::new()))
            }
        }
        d.deserialize_any(V)
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct SummarySpecs {
    resolution: OptText,
    resolution_display: OptText,
    video_resolution: OptText,
    effect: OptText,
    effect_key: OptText,
    effect_display: OptText,
    hdr_effect: OptText,
    dynamic_range: OptText,
    video_codec: OptText,
    codec: OptText,
    codec_display: OptText,
    size: OptU64,
    file_size: OptU64,
    size_bytes: OptU64,
    total_size: OptU64,
}

impl SummarySpecs {
    fn resolution(&self) -> Option<&str> {
        self.resolution
            .as_deref()
            .or(self.resolution_display.as_deref())
            .or(self.video_resolution.as_deref())
    }
    fn effect(&self) -> Option<&str> {
        self.effect
            .as_deref()
            .or(self.effect_key.as_deref())
            .or(self.effect_display.as_deref())
            .or(self.hdr_effect.as_deref())
            .or(self.dynamic_range.as_deref())
    }
    fn codec(&self) -> Option<&str> {
        self.video_codec
            .as_deref()
            .or(self.codec.as_deref())
            .or(self.codec_display.as_deref())
    }
    fn size(&self) -> Option<u64> {
        self.size
            .0
            .or(self.file_size.0)
            .or(self.size_bytes.0)
            .or(self.total_size.0)
            .filter(|&s| s > 0)
    }
}

#[derive(Default)]
struct OptSpecs(Option<SummarySpecs>);

impl<'de> Deserialize<'de> for OptSpecs {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = OptSpecs;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("specs object or JSON-encoded string")
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                SummarySpecs::deserialize(de::value::MapAccessDeserializer::new(map))
                    .map(|s| OptSpecs(Some(s)))
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(OptSpecs(serde_json::from_str::<SummarySpecs>(v).ok()))
            }
            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(OptSpecs(None))
            }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(OptSpecs(None))
            }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(OptSpecs(None))
            }
            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
                Ok(OptSpecs(None))
            }
            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
                Ok(OptSpecs(None))
            }
            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
                Ok(OptSpecs(None))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(OptSpecs(None))
            }
        }
        d.deserialize_any(V)
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawShareChannel {
    status: OptText,
    share_code: OptText,
    receive_code: OptText,
    channel_id: OptText,
}

#[derive(Default)]
struct OptShareChannel(Option<RawShareChannel>);

impl<'de> Deserialize<'de> for OptShareChannel {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = OptShareChannel;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("optional share channel")
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                RawShareChannel::deserialize(de::value::MapAccessDeserializer::new(map))
                    .map(|c| OptShareChannel(Some(c)))
            }
            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(OptShareChannel(None))
            }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(OptShareChannel(None))
            }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(OptShareChannel(None))
            }
            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
                Ok(OptShareChannel(None))
            }
            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
                Ok(OptShareChannel(None))
            }
            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
                Ok(OptShareChannel(None))
            }
            fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
                Ok(OptShareChannel(None))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(OptShareChannel(None))
            }
        }
        d.deserialize_any(V)
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawLogicalGroup {
    logical_group_id: OptText,
    content_version_key: OptText,
    share_transfer_available: FlexBool,
    has_valid_share_channel: FlexBool,
    share_channel_status: OptText,
    share_channel: OptShareChannel,
    best_asset_map: MapLen,
}

#[derive(Default)]
struct OptLogicalGroup(Option<RawLogicalGroup>);

impl<'de> Deserialize<'de> for OptLogicalGroup {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = OptLogicalGroup;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("optional logical group")
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                RawLogicalGroup::deserialize(de::value::MapAccessDeserializer::new(map))
                    .map(|g| OptLogicalGroup(Some(g)))
            }
            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(OptLogicalGroup(None))
            }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(OptLogicalGroup(None))
            }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(OptLogicalGroup(None))
            }
            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
                Ok(OptLogicalGroup(None))
            }
            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
                Ok(OptLogicalGroup(None))
            }
            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
                Ok(OptLogicalGroup(None))
            }
            fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
                Ok(OptLogicalGroup(None))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(OptLogicalGroup(None))
            }
        }
        d.deserialize_any(V)
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawSearchRow {
    is_mine: FlexBool,
    source_kind: OptText,
    kind: OptText,
    item_type: OptText,
    display_type: OptText,
    source_id: OptText,
    source_ref_id: OptText,
    episode_source_id: OptText,
    asset_id: OptText,
    id: OptText,
    hub_id: OptText,
    logical_group_id: OptText,
    group_id: OptText,
    content_version_key: OptText,
    title: OptText,
    name: OptText,
    display_title: OptText,
    file_name: OptText,
    tmdb_id: OptText,
    release_year: OptText,
    year: OptText,
    season_number: OptI64,
    #[serde(rename = "_shared_pool_season_number")]
    shared_pool_season_number: OptI64,
    episode_number: OptI64,
    resolution: OptText,
    resolution_display: OptText,
    video_resolution: OptText,
    effect: OptText,
    effect_key: OptText,
    effect_display: OptText,
    hdr_effect: OptText,
    dynamic_range: OptText,
    video_codec: OptText,
    codec: OptText,
    codec_display: OptText,
    has_mandarin_audio: FlexBool,
    has_chinese_subtitle: FlexBool,
    has_special_effect_subtitle: FlexBool,
    has_bilingual_subtitle: FlexBool,
    tag_labels: LenientTags,
    progress_text: OptText,
    progress_current: OptU64,
    episode_available: OptU64,
    progress_total: OptU64,
    episode_total: OptU64,
    file_count: OptU64,
    season_resource_status: OptText,
    season_status: OptText,
    is_completed_certified: FlexBool,
    size: OptU64,
    total_size: OptU64,
    file_size: OptU64,
    size_bytes: OptU64,
    credit_cost: OptU64,
    sha1: OptText,
    file_sha1: OptText,
    preid: OptText,
    pre_sha1: OptText,
    share_transfer_available: FlexBool,
    has_valid_share_channel: FlexBool,
    preferred_transfer_mode: OptText,
    transfer_mode: OptText,
    share_channel_status: OptText,
    share_channel: OptShareChannel,
    logical_season_share_channel: OptShareChannel,
    logical_group: OptLogicalGroup,
    best_asset_map: MapLen,
    version_summary: OptSpecs,
    summary_json: OptSpecs,
    media_signature_json: OptSpecs,
    raw_summary_json: OptSpecs,
    rapid_meta_json: OptSpecs,
    versions: Vec<RawSearchRow>,
}

impl RawSearchRow {
    fn channel(&self) -> Option<&RawShareChannel> {
        self.share_channel
            .0
            .as_ref()
            .or(self.logical_season_share_channel.0.as_ref())
            .or_else(|| self.logical_group.0.as_ref()?.share_channel.0.as_ref())
    }

    fn has_valid_share(&self) -> bool {
        let ch_status = self
            .channel()
            .and_then(|c| c.status.as_deref())
            .or(self.share_channel_status.as_deref())
            .or_else(|| {
                self.logical_group
                    .0
                    .as_ref()?
                    .share_channel_status
                    .as_deref()
            })
            .unwrap_or_default();
        let mode = self
            .preferred_transfer_mode
            .as_deref()
            .or(self.transfer_mode.as_deref())
            .unwrap_or_default();
        let lg = self.logical_group.0.as_ref();
        self.share_transfer_available.0
            || self.has_valid_share_channel.0
            || lg.is_some_and(|g| g.share_transfer_available.0 || g.has_valid_share_channel.0)
            || mode.eq_ignore_ascii_case("share")
            || ch_status.eq_ignore_ascii_case("valid")
    }

    fn source_kind(&self) -> String {
        let raw = self
            .source_kind
            .as_deref()
            .or(self.kind.as_deref())
            .or(self.item_type.as_deref())
            .or(self.display_type.as_deref());
        let id = self
            .group_id
            .as_deref()
            .or(self.logical_group_id.as_deref())
            .or(self.source_id.as_deref())
            .or(self.source_ref_id.as_deref());
        normalize_kind_str(raw, id)
    }

    fn source_id_for<'a>(&'a self, kind: &str) -> &'a str {
        match kind {
            "logical_season" => self
                .logical_group_id
                .as_deref()
                .filter(|s| s.to_ascii_lowercase().starts_with("svg_"))
                .or_else(|| {
                    self.group_id
                        .as_deref()
                        .filter(|s| s.to_ascii_lowercase().starts_with("svg_"))
                })
                .or(self.source_id.as_deref())
                .or(self.source_ref_id.as_deref())
                .or(self.logical_group_id.as_deref())
                .or(self.group_id.as_deref())
                .or(self.id.as_deref())
                .or(self.hub_id.as_deref())
                .unwrap_or_default(),
            "logical_episode" => self
                .asset_id
                .as_deref()
                .or(self.source_id.as_deref())
                .or(self.source_ref_id.as_deref())
                .or(self.episode_source_id.as_deref())
                .or(self.id.as_deref())
                .unwrap_or_default(),
            _ => self
                .source_id
                .as_deref()
                .or(self.source_ref_id.as_deref())
                .or(self.episode_source_id.as_deref())
                .or(self.asset_id.as_deref())
                .or(self.id.as_deref())
                .or(self.hub_id.as_deref())
                .unwrap_or_default(),
        }
    }

    fn version_key(&self, idx: usize) -> String {
        if let Some(v) = self
            .logical_group_id
            .as_deref()
            .or_else(|| self.logical_group.0.as_ref()?.logical_group_id.as_deref())
        {
            return format!("lg:{v}");
        }
        if let Some(v) = self.content_version_key.as_deref().or_else(|| {
            self.logical_group
                .0
                .as_ref()?
                .content_version_key
                .as_deref()
        }) {
            return format!("cv:{v}");
        }
        if let Some(v) = self.sha1.as_deref().or(self.file_sha1.as_deref()) {
            return format!("sha1:{}", v.to_ascii_uppercase());
        }
        let kind = self.source_kind();
        let id = self.source_id_for(&kind);
        if !id.is_empty() {
            return format!("id:{id}");
        }
        format!("row:{idx}")
    }

    fn spec_containers(&self) -> [Option<&SummarySpecs>; 5] {
        [
            self.version_summary.0.as_ref(),
            self.summary_json.0.as_ref(),
            self.media_signature_json.0.as_ref(),
            self.raw_summary_json.0.as_ref(),
            self.rapid_meta_json.0.as_ref(),
        ]
    }

    fn resolution(&self) -> Option<&str> {
        self.resolution
            .as_deref()
            .or(self.resolution_display.as_deref())
            .or(self.video_resolution.as_deref())
            .or_else(|| {
                self.spec_containers()
                    .into_iter()
                    .flatten()
                    .find_map(SummarySpecs::resolution)
            })
    }

    fn effect(&self) -> Option<&str> {
        self.effect
            .as_deref()
            .or(self.effect_key.as_deref())
            .or(self.effect_display.as_deref())
            .or(self.hdr_effect.as_deref())
            .or(self.dynamic_range.as_deref())
            .or_else(|| {
                self.spec_containers()
                    .into_iter()
                    .flatten()
                    .find_map(SummarySpecs::effect)
            })
    }

    fn codec(&self) -> Option<&str> {
        self.video_codec
            .as_deref()
            .or(self.codec.as_deref())
            .or(self.codec_display.as_deref())
            .or_else(|| {
                self.spec_containers()
                    .into_iter()
                    .flatten()
                    .find_map(SummarySpecs::codec)
            })
    }

    fn file_count(&self) -> usize {
        if let Some(n) = self
            .file_count
            .0
            .or(self.progress_current.0)
            .or(self.episode_available.0)
            && n > 0
        {
            return usize::try_from(n).unwrap_or(1);
        }
        if self.best_asset_map.0 > 0 {
            return self.best_asset_map.0;
        }
        if let Some(lg) = self.logical_group.0.as_ref()
            && lg.best_asset_map.0 > 0
        {
            return lg.best_asset_map.0;
        }
        1
    }

    fn subtitle_summary(&self) -> Option<String> {
        let mut tags = Vec::new();
        if self.has_mandarin_audio.0 {
            tags.push("国语");
        }
        if self.has_chinese_subtitle.0 {
            tags.push("中字");
        }
        if self.has_special_effect_subtitle.0 {
            tags.push("特效字幕");
        }
        if self.has_bilingual_subtitle.0 {
            tags.push("双语");
        }
        for l in &self.tag_labels.0 {
            let t = l.trim();
            if matches!(t, "国语" | "中字" | "特效" | "特效字幕") && !tags.contains(&t) {
                tags.push(t);
            }
        }
        (!tags.is_empty()).then(|| tags.join(" "))
    }

    fn season_number(&self) -> Option<u32> {
        if let Some(s) = self.season_number.0.or(self.shared_pool_season_number.0)
            && s >= 0
        {
            return u32::try_from(s).ok();
        }
        None
    }
}

fn parse_season_from_title(text: &str) -> Option<u32> {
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

#[derive(Default)]
struct CloudSearchEnvelope(Vec<RawSearchRow>);

impl<'de> Deserialize<'de> for CloudSearchEnvelope {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = CloudSearchEnvelope;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("cloud-search array or envelope object")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut rows = Vec::new();
                while let Some(row) = seq.next_element::<RawSearchRow>()? {
                    rows.push(row);
                }
                Ok(CloudSearchEnvelope(rows))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut rows: Option<Vec<RawSearchRow>> = None;
                let mut nested: Option<Vec<RawSearchRow>> = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "items" | "results" | "resources" | "sources" if rows.is_none() => {
                            rows = Some(map.next_value()?);
                        }
                        "data" if nested.is_none() => {
                            nested = Some(map.next_value::<CloudSearchEnvelope>()?.0);
                        }
                        _ => {
                            let _ = map.next_value::<IgnoredAny>()?;
                        }
                    }
                }
                Ok(CloudSearchEnvelope(rows.or(nested).unwrap_or_default()))
            }
            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(CloudSearchEnvelope(Vec::new()))
            }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(CloudSearchEnvelope(Vec::new()))
            }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(CloudSearchEnvelope(Vec::new()))
            }
            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
                Ok(CloudSearchEnvelope(Vec::new()))
            }
            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
                Ok(CloudSearchEnvelope(Vec::new()))
            }
            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
                Ok(CloudSearchEnvelope(Vec::new()))
            }
            fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
                Ok(CloudSearchEnvelope(Vec::new()))
            }
        }
        d.deserialize_any(V)
    }
}

#[derive(Serialize)]
struct OsmSourcePayload<'a> {
    source_kind: &'a str,
    source_id: &'a str,
    hub_id: Option<&'a str>,
    tmdb_id: Option<&'a str>,
    item_type: Option<&'a str>,
    season_number: Option<u32>,
    episode_number: Option<u32>,
    title: &'a str,
    release_year: Option<&'a str>,
    sha1: Option<String>,
    size: Option<u64>,
    file_name: Option<&'a str>,
    preid: Option<&'a str>,
    content_version_key: Option<&'a str>,
    share_code: Option<&'a str>,
    receive_code: Option<&'a str>,
    share_channel_id: Option<&'a str>,
    share_valid: bool,
}

#[derive(Serialize)]
struct CandidateExtra<'a> {
    pan: &'static str,
    delivery: &'static str,
    unlock_points: u64,
    file_count: u64,
    expandable: bool,
    osm_source: OsmSourcePayload<'a>,
}

/// Parses `/api/v1/sources/cloud-search` directly from an owned byte buffer, compacting
/// `best_asset_map` in place before `serde_json` runs so large episode maps cost minimal fuel.
pub fn parse_cloud_search_bytes(
    mut raw: Vec<u8>,
    requested_season: Option<u32>,
    prefer_share_channel: bool,
    include_episodes: bool,
) -> Vec<Candidate> {
    compact_best_asset_map_in_place(&mut raw);
    let Ok(env) = serde_json::from_slice::<CloudSearchEnvelope>(&raw) else {
        return Vec::new();
    };
    let mut flattened: Vec<(&RawSearchRow, Option<&RawSearchRow>)> = Vec::new();
    for parent in &env.0 {
        if parent.versions.is_empty() {
            flattened.push((parent, None));
            continue;
        }
        let mut by_key: HashMap<String, usize> = HashMap::new();
        let mut picked: Vec<&RawSearchRow> = Vec::new();
        for (idx, ver) in parent.versions.iter().enumerate() {
            let key = ver.version_key(idx);
            if let Some(&slot) = by_key.get(&key) {
                if !picked[slot].has_valid_share() && ver.has_valid_share() {
                    picked[slot] = ver;
                }
            } else {
                by_key.insert(key, picked.len());
                picked.push(ver);
            }
        }
        for ver in picked {
            flattened.push((ver, Some(parent)));
        }
    }

    let mut out = Vec::with_capacity(flattened.len());
    for (item, parent) in flattened {
        if item.is_mine.0 {
            continue;
        }
        let source_kind = item.source_kind();
        let source_id = item.source_id_for(&source_kind);
        if source_id.is_empty() {
            continue;
        }
        if !include_episodes && matches!(source_kind.as_str(), "episode" | "logical_episode") {
            continue;
        }
        let base_title = item
            .title
            .as_deref()
            .or(item.name.as_deref())
            .or(item.display_title.as_deref())
            .or(item.file_name.as_deref())
            .or_else(|| parent.and_then(|p| p.title.as_deref().or(p.name.as_deref())));
        let title_fallback;
        let base_title = match base_title {
            Some(t) => t,
            None => {
                title_fallback = format!("共享资源 {source_id}");
                &title_fallback
            }
        };
        let season = item
            .season_number()
            .or_else(|| parent.and_then(RawSearchRow::season_number))
            .or_else(|| parse_season_from_title(base_title));
        if let Some(want_season) = requested_season
            && let Some(got_season) = season
            && got_season != want_season
        {
            continue;
        }
        let resolution = item.resolution();
        let effect = item.effect();
        let codec = item.codec();
        let subtitle_tag = item.subtitle_summary();
        let year = item
            .release_year
            .as_deref()
            .or(item.year.as_deref())
            .or_else(|| parent.and_then(|p| p.release_year.as_deref().or(p.year.as_deref())));
        let ep_num = item
            .episode_number
            .0
            .filter(|&e| e >= 0)
            .and_then(|e| u32::try_from(e).ok());

        let mut parts = vec![base_title.to_owned()];
        if source_kind == "movie"
            && let Some(y) = year
            && !base_title.contains(y)
        {
            parts.push(y.to_owned());
        }
        if let Some(s) = season {
            let tag = match ep_num {
                Some(e) => format!("S{s:02}E{e:02}"),
                None => format!("S{s:02}"),
            };
            if !base_title.to_ascii_uppercase().contains(&tag) {
                parts.push(tag);
            }
        }
        for spec in [resolution, effect, codec].into_iter().flatten() {
            if !spec.is_empty()
                && spec != "-"
                && !spec.eq_ignore_ascii_case("unknown")
                && !base_title
                    .to_ascii_lowercase()
                    .contains(&spec.to_ascii_lowercase())
            {
                parts.push(spec.to_owned());
            }
        }
        if let Some(pt) = item.progress_text.as_deref() {
            parts.push(format!("{pt}集"));
        } else if matches!(source_kind.as_str(), "logical_season" | "season_hub") {
            let cur = item.progress_current.0.or(item.episode_available.0);
            let tot = item.progress_total.0.or(item.episode_total.0);
            if let (Some(c), Some(t)) = (cur, tot)
                && t > 0
            {
                parts.push(format!("{c}/{t}集"));
            }
        }
        let is_consistent = item
            .season_resource_status
            .as_deref()
            .or(item.season_status.as_deref())
            .is_some_and(|s| s.eq_ignore_ascii_case("consistent"))
            || item.is_completed_certified.0;
        if is_consistent {
            parts.push("一致版".to_owned());
        }
        if let Some(st) = subtitle_tag.as_deref() {
            parts.push(st.to_owned());
        }

        let size_bytes = item
            .size
            .0
            .or(item.total_size.0)
            .or(item.file_size.0)
            .or(item.size_bytes.0);
        let share_valid = item.has_valid_share();
        let delivery = if prefer_share_channel && share_valid {
            "p115_share"
        } else {
            "p115_rapid"
        };
        let files_est = item.file_count().max(1) as u64;
        let unlock_points = if delivery == "p115_share" {
            0
        } else {
            item.credit_cost.0.unwrap_or(files_est)
        };
        let ch = item.channel();
        let extra = CandidateExtra {
            pan: "115",
            delivery,
            unlock_points,
            file_count: files_est,
            expandable: source_kind == "logical_season" || files_est > 1,
            osm_source: OsmSourcePayload {
                source_kind: &source_kind,
                source_id,
                hub_id: item.hub_id.as_deref(),
                tmdb_id: item
                    .tmdb_id
                    .as_deref()
                    .or_else(|| parent.and_then(|p| p.tmdb_id.as_deref())),
                item_type: item.item_type.as_deref().or(item.display_type.as_deref()),
                season_number: season,
                episode_number: ep_num,
                title: base_title,
                release_year: year,
                sha1: item
                    .sha1
                    .as_deref()
                    .or(item.file_sha1.as_deref())
                    .map(str::to_ascii_uppercase),
                size: size_bytes,
                file_name: item.file_name.as_deref().or(item.name.as_deref()),
                preid: item.preid.as_deref().or(item.pre_sha1.as_deref()),
                content_version_key: item.content_version_key.as_deref().or_else(|| {
                    item.logical_group
                        .0
                        .as_ref()?
                        .content_version_key
                        .as_deref()
                }),
                share_code: ch.and_then(|c| c.share_code.as_deref()),
                receive_code: ch.and_then(|c| c.receive_code.as_deref()),
                share_channel_id: ch.and_then(|c| c.channel_id.as_deref()),
                share_valid,
            },
        };
        out.push(Candidate {
            id: format!("{source_kind}:{source_id}"),
            title: parts.join(" "),
            size_bytes,
            resolution: resolution.map(str::to_owned),
            source_tag: effect.or(codec).map(str::to_owned),
            subtitle_tag,
            extra_json: serde_json::to_string(&extra).unwrap_or_else(|_| "{}".to_owned()),
        });
    }
    out
}

#[cfg(test)]
pub fn parse_cloud_search(
    payload: &Value,
    requested_season: Option<u32>,
    prefer_share_channel: bool,
    include_episodes: bool,
) -> Vec<Candidate> {
    let raw = serde_json::to_vec(payload).unwrap_or_default();
    parse_cloud_search_bytes(
        raw,
        requested_season,
        prefer_share_channel,
        include_episodes,
    )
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RapidFile {
    pub file_name: String,
    pub sha1: String,
    pub size_bytes: u64,
    pub pre_sha1: Option<String>,
    pub episode_number: Option<u32>,
    pub source_kind: String,
    pub source_id: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawManifestRow {
    sha1: OptText,
    file_sha1: OptText,
    size: OptU64,
    file_size: OptU64,
    size_bytes: OptU64,
    file_name: OptText,
    name: OptText,
    asset_id: OptText,
    source_id: OptText,
    source_ref_id: OptText,
    episode_source_id: OptText,
    preid: OptText,
    pre_sha1: OptText,
    episode_number: OptI64,
    ep_num: OptI64,
    rapid_meta_json: OptSpecs,
    media_signature_json: OptSpecs,
    summary_json: OptSpecs,
    raw_summary_json: OptSpecs,
    version_summary: OptSpecs,
}

impl RawManifestRow {
    fn size(&self) -> u64 {
        self.size
            .0
            .or(self.file_size.0)
            .or(self.size_bytes.0)
            .filter(|&s| s > 0)
            .or_else(|| {
                [
                    self.rapid_meta_json.0.as_ref(),
                    self.media_signature_json.0.as_ref(),
                    self.summary_json.0.as_ref(),
                    self.raw_summary_json.0.as_ref(),
                    self.version_summary.0.as_ref(),
                ]
                .into_iter()
                .flatten()
                .find_map(SummarySpecs::size)
            })
            .unwrap_or(0)
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawManifest {
    files: Vec<RawManifestRow>,
    items: Vec<RawManifestRow>,
}

/// Parses `/api/v1/logical-seasons/{id}/manifest` directly from bytes with zero `Value` cloning.
pub fn parse_manifest_bytes(raw: &[u8]) -> Vec<RapidFile> {
    let Ok(manifest) = serde_json::from_slice::<RawManifest>(raw) else {
        return Vec::new();
    };
    let rows = if !manifest.files.is_empty() {
        manifest.files
    } else {
        manifest.items
    };
    let mut found = Vec::with_capacity(rows.len());
    let mut seen: HashSet<(String, String)> = HashSet::new();
    for r in rows {
        let size_bytes = r.size();
        let Some(sha1) = r
            .sha1
            .0
            .or(r.file_sha1.0)
            .map(|s| s.to_ascii_uppercase())
            .filter(|s| is_hex_40(s))
        else {
            continue;
        };
        let Some(file_name) = r.file_name.0.or(r.name.0) else {
            continue;
        };
        let Some(source_id) = r
            .asset_id
            .0
            .or(r.source_id.0)
            .or(r.source_ref_id.0)
            .or(r.episode_source_id.0)
        else {
            continue;
        };
        if size_bytes == 0 || !seen.insert((sha1.clone(), file_name.clone())) {
            continue;
        }
        let pre_sha1 = r
            .preid
            .0
            .or(r.pre_sha1.0)
            .map(|s| s.to_ascii_uppercase())
            .filter(|s| is_hex_40(s));
        let episode_number = r
            .episode_number
            .0
            .or(r.ep_num.0)
            .filter(|&e| e > 0)
            .and_then(|e| u32::try_from(e).ok());
        found.push(RapidFile {
            file_name,
            sha1,
            size_bytes,
            pre_sha1,
            episode_number,
            source_kind: "logical_episode".to_owned(),
            source_id,
        });
    }
    found
}

#[cfg(test)]
pub fn extract_manifest_files(manifest: &Value) -> Vec<RapidFile> {
    parse_manifest_bytes(&serde_json::to_vec(manifest).unwrap_or_default())
}

/// Visitor methods for JSON scalars a structured field does not care about.
macro_rules! scalars_are_default {
    () => {
        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(Self::Value::default())
        }
        fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
            Ok(Self::Value::default())
        }
        fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
            Ok(Self::Value::default())
        }
        fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
            Ok(Self::Value::default())
        }
        fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
            Ok(Self::Value::default())
        }
    };
}

/// `rapid_meta_json`: the size it states, and the files nested in it when it is an object.
#[derive(Default)]
struct MetaNode {
    size: Option<u64>,
    files: Vec<RapidFile>,
}

impl<'de> Deserialize<'de> for MetaNode {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = MetaNode;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("metadata object or JSON-encoded string")
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let node = RawFileNode::deserialize(de::value::MapAccessDeserializer::new(map))?;
                Ok(MetaNode {
                    size: node.stated_size().or(node.total_size.0.filter(|&s| s > 0)),
                    files: node.into_files(),
                })
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(MetaNode {
                    size: serde_json::from_str::<SummarySpecs>(v)
                        .ok()
                        .and_then(|s| s.size()),
                    files: Vec::new(),
                })
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut files = Vec::new();
                while let Some(mut item) = seq.next_element::<FileTree>()? {
                    files.append(&mut item.files);
                }
                Ok(MetaNode { size: None, files })
            }
            scalars_are_default!();
        }
        d.deserialize_any(V)
    }
}

/// Files found in an object or a list of objects.
#[derive(Default)]
struct FileTree<'a> {
    files: Vec<RapidFile>,
    /// The object's own `best_asset_map`, unparsed.
    asset_map: Option<&'a RawValue>,
    /// Those of its `logical_group`, `item` and `detail`.
    inner_asset_maps: [Option<&'a RawValue>; 3],
}

impl<'de: 'a, 'a> Deserialize<'de> for FileTree<'a> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = FileTree<'de>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("file object or list of file objects")
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let node = RawFileNode::deserialize(de::value::MapAccessDeserializer::new(map))?;
                Ok(FileTree {
                    asset_map: node.best_asset_map,
                    inner_asset_maps: [
                        node.logical_group.asset_map,
                        node.item.asset_map,
                        node.detail.asset_map,
                    ],
                    files: node.into_files(),
                })
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut files = Vec::new();
                while let Some(mut item) = seq.next_element::<FileTree>()? {
                    files.append(&mut item.files);
                }
                Ok(FileTree {
                    files,
                    ..FileTree::default()
                })
            }
            fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
                Ok(FileTree::default())
            }
            scalars_are_default!();
        }
        d.deserialize_any(V)
    }
}

/// One object of a detail or children reply: only what can describe a video file is read, the
/// rest is skipped without being allocated.
#[derive(Default, Deserialize)]
#[serde(default)]
struct RawFileNode<'a> {
    source_kind: OptText,
    kind: OptText,
    item_type: OptText,
    display_type: OptText,
    group_id: OptText,
    logical_group_id: OptText,
    asset_id: OptText,
    source_id: OptText,
    source_ref_id: OptText,
    episode_source_id: OptText,
    id: OptText,
    sha1: OptText,
    file_sha1: OptText,
    size: OptU64,
    file_size: OptU64,
    size_bytes: OptU64,
    total_size: OptU64,
    file_name: OptText,
    name: OptText,
    preid: OptText,
    pre_sha1: OptText,
    episode_number: OptI64,
    ep_num: OptI64,
    rapid_meta_json: MetaNode,
    // Kept as text: long blobs repeated on every row, and only read for a row without a size.
    #[serde(borrow)]
    media_signature_json: Option<&'a RawValue>,
    #[serde(borrow)]
    summary_json: Option<&'a RawValue>,
    #[serde(borrow)]
    raw_summary_json: Option<&'a RawValue>,
    #[serde(borrow)]
    version_summary: Option<&'a RawValue>,
    // Also text: only the outermost ones are used.
    #[serde(borrow)]
    best_asset_map: Option<&'a RawValue>,
    #[serde(borrow)]
    logical_group: FileTree<'a>,
    #[serde(borrow)]
    files: FileTree<'a>,
    #[serde(borrow)]
    items: FileTree<'a>,
    #[serde(borrow)]
    item: FileTree<'a>,
    #[serde(borrow)]
    sources: FileTree<'a>,
    #[serde(borrow)]
    resources: FileTree<'a>,
    #[serde(borrow)]
    versions: FileTree<'a>,
    #[serde(borrow)]
    children: FileTree<'a>,
    #[serde(borrow)]
    pack_items: FileTree<'a>,
    #[serde(borrow)]
    data: FileTree<'a>,
    #[serde(borrow)]
    results: FileTree<'a>,
    #[serde(borrow)]
    detail: FileTree<'a>,
    #[serde(borrow)]
    manifest: FileTree<'a>,
    #[serde(borrow)]
    payload_json: FileTree<'a>,
}

impl RawFileNode<'_> {
    fn stated_size(&self) -> Option<u64> {
        self.size
            .0
            .or(self.file_size.0)
            .or(self.size_bytes.0)
            .filter(|&s| s > 0)
    }

    /// The file this object itself describes. `source_kind` stays empty when it names none, and
    /// `size_bytes` is 0 when no field that was read states it.
    fn own_file(&self) -> Option<RapidFile> {
        let hex = |a: &OptText, b: &OptText| {
            a.as_deref()
                .or(b.as_deref())
                .filter(|s| is_hex_40(s))
                .map(str::to_ascii_uppercase)
        };
        let sha1 = hex(&self.sha1, &self.file_sha1)?;
        let size_bytes = self
            .stated_size()
            .or(self.rapid_meta_json.size)
            .or_else(|| {
                [
                    self.media_signature_json,
                    self.summary_json,
                    self.raw_summary_json,
                    self.version_summary,
                ]
                .into_iter()
                .flatten()
                .find_map(|raw| serde_json::from_str::<OptSpecs>(raw.get()).ok()?.0?.size())
            })
            .unwrap_or(0);
        let first =
            |fields: &[&OptText]| fields.iter().find_map(|f| f.as_deref().map(str::to_owned));
        let kind = first(&[
            &self.source_kind,
            &self.kind,
            &self.item_type,
            &self.display_type,
        ]);
        let group = first(&[
            &self.group_id,
            &self.logical_group_id,
            &self.source_id,
            &self.source_ref_id,
        ]);
        Some(RapidFile {
            file_name: first(&[&self.file_name, &self.name])
                .unwrap_or_else(|| format!("{sha1}.mkv")),
            size_bytes,
            pre_sha1: hex(&self.preid, &self.pre_sha1),
            episode_number: self
                .episode_number
                .0
                .or(self.ep_num.0)
                .filter(|&e| e > 0)
                .and_then(|e| u32::try_from(e).ok()),
            source_kind: normalize_kind_str(kind.as_deref(), group.as_deref()),
            source_id: first(&[
                &self.asset_id,
                &self.source_id,
                &self.source_ref_id,
                &self.episode_source_id,
                &self.id,
            ])
            .unwrap_or_default(),
            sha1,
        })
    }

    fn into_files(self) -> Vec<RapidFile> {
        let mut found: Vec<RapidFile> = self.own_file().into_iter().collect();
        for tree in [
            self.files,
            self.items,
            self.item,
            self.sources,
            self.resources,
            self.versions,
            self.children,
            self.pack_items,
            self.data,
            self.results,
            self.detail,
            self.manifest,
            self.payload_json,
        ] {
            found.extend(tree.files);
        }
        found.extend(self.rapid_meta_json.files);
        found
    }
}

/// End of the JSON string opening at `bytes[i]`.
fn string_end(bytes: &[u8], mut i: usize) -> usize {
    i += 1;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => return i + 1,
            b'\\' => i += 2,
            _ => i += 1,
        }
    }
    bytes.len()
}

/// End of the JSON value starting at `bytes[i]`.
fn value_end(bytes: &[u8], mut i: usize) -> usize {
    let mut depth = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                i = string_end(bytes, i);
                if depth == 0 {
                    return i;
                }
                continue;
            }
            b'{' | b'[' => depth += 1,
            b'}' | b']' if depth <= 1 => return i + depth,
            b'}' | b']' => depth -= 1,
            b',' if depth == 0 => return i,
            _ => {}
        }
        i += 1;
    }
    bytes.len()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Text {
    Reply,
    /// A `best_asset_map`, whose own keys are episode numbers.
    AssetMap,
}

/// Copies `raw` with every value that says nothing about a file replaced by `0`. A plain byte
/// scan costs a fraction of the fuel `serde_json` needs to skip the same text, and most of a
/// reply is such text. `specs` keeps the metadata blobs that may state a missing size.
fn strip_unused(raw: &str, text: Text, specs: bool) -> String {
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len() / 4);
    let (mut i, mut kept, mut depth) = (0usize, 0usize, 0usize);
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {}
            b'{' | b'[' => {
                depth += 1;
                i += 1;
                continue;
            }
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                i += 1;
                continue;
            }
            _ => {
                i += 1;
                continue;
            }
        }
        let key_end = string_end(bytes, i);
        let key = bytes.get(i + 1..key_end - 1).unwrap_or_default();
        let blank = |mut at: usize| {
            while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
                at += 1;
            }
            at
        };
        i = blank(key_end);
        if bytes.get(i) != Some(&b':') {
            continue;
        }
        i = blank(i + 1);
        let keep = match key {
            _ if text == Text::AssetMap && depth == 1 => true,
            // Rows (depth 3 and up) repeat the map of their season; only the outer ones count.
            b"best_asset_map" => {
                if depth <= 2 {
                    i = value_end(bytes, i);
                    continue;
                }
                false
            }
            b"media_signature_json"
            | b"summary_json"
            | b"raw_summary_json"
            | b"version_summary" => {
                if specs {
                    i = value_end(bytes, i);
                    continue;
                }
                false
            }
            b"rapid_meta_json" => specs || bytes.get(i) != Some(&b'"'),
            b"source_kind" | b"kind" | b"item_type" | b"display_type" | b"group_id"
            | b"logical_group_id" | b"asset_id" | b"source_id" | b"source_ref_id"
            | b"episode_source_id" | b"id" | b"sha1" | b"file_sha1" | b"size" | b"file_size"
            | b"size_bytes" | b"total_size" | b"file_name" | b"name" | b"preid" | b"pre_sha1"
            | b"episode_number" | b"ep_num" | b"logical_group" | b"files" | b"items" | b"item"
            | b"sources" | b"resources" | b"versions" | b"children" | b"pack_items" | b"data"
            | b"results" | b"detail" | b"manifest" | b"payload_json" => true,
            _ => false,
        };
        if !keep {
            out.push_str(&raw[kept..i]);
            out.push('0');
            i = value_end(bytes, i);
            kept = i;
        }
    }
    out.push_str(&raw[kept..]);
    out
}

/// Every episode of a `best_asset_map` (an object or its JSON text) in order, or nothing when
/// one of them is not a usable file.
fn parse_asset_map(raw: &RawValue, specs: bool) -> Option<Vec<RapidFile>> {
    let text = raw.get();
    let decoded: String;
    let text = if text.starts_with('"') {
        decoded = serde_json::from_str(text).ok()?;
        &decoded
    } else {
        text
    };
    let text = strip_unused(text, Text::AssetMap, specs);
    let mut entries: Vec<(String, RawFileNode)> =
        serde_json::from_str::<BTreeMap<String, RawFileNode>>(&text)
            .ok()?
            .into_iter()
            .collect();
    entries.sort_by_key(|(k, _)| k.parse::<u32>().unwrap_or(u32::MAX));
    entries
        .iter()
        .map(|(_, e)| {
            e.file_name.as_deref().or(e.name.as_deref())?;
            e.own_file().filter(|f| f.size_bytes > 0 || !specs)
        })
        .collect()
}

/// Files named by a source, `display-detail` or `display-children` JSON text. Those replies can
/// be megabytes for one season, so they are never built as a `Value`: that alone exceeds the
/// sandbox fuel limit.
pub fn parse_rapid_files(raw: &str, default_kind: &str) -> Vec<RapidFile> {
    let mut files = read_files(raw, default_kind, false);
    if files.iter().any(|f| f.size_bytes == 0) {
        files = read_files(raw, default_kind, true);
        files.retain(|f| f.size_bytes > 0);
    }
    files
}

fn read_files(raw: &str, default_kind: &str, specs: bool) -> Vec<RapidFile> {
    let text = strip_unused(raw, Text::Reply, specs);
    let Ok(tree) = serde_json::from_str::<FileTree>(&text) else {
        return Vec::new();
    };
    let fixed = std::iter::once(tree.asset_map)
        .chain(tree.inner_asset_maps)
        .flatten()
        .filter_map(|map| parse_asset_map(map, specs))
        .find(|files| !files.is_empty());
    let from_map = fixed.is_some();
    let mut files = fixed.unwrap_or(tree.files);
    if !from_map {
        let mut seen = HashSet::new();
        files.retain(|f| {
            (f.size_bytes > 0 || !specs) && seen.insert((f.sha1.clone(), f.file_name.clone()))
        });
    }
    for f in &mut files {
        if f.source_kind.is_empty() || (from_map && default_kind == "logical_episode") {
            default_kind.clone_into(&mut f.source_kind);
        }
    }
    files
}

fn is_video_name(name: &str) -> bool {
    let Some((_, ext)) = name.rsplit_once('.') else {
        return false;
    };
    VIDEO_EXTS.contains(&ext.to_ascii_lowercase().as_str())
}

pub fn select_files_for_source(source: &Value, mut files: Vec<RapidFile>) -> Vec<RapidFile> {
    let kind = normalize_source_kind(source);
    let wanted_sha1 = text_field(source, &["sha1", "file_sha1"]).map(|s| s.to_ascii_uppercase());
    let wanted_id = source_id_of_kind(source, &kind);
    if matches!(kind.as_str(), "movie" | "episode" | "logical_episode")
        && let Some(sha1) = wanted_sha1.as_deref()
        && is_hex_40(sha1)
    {
        let mut fallback = None;
        for f in files {
            if f.sha1 != sha1 {
                continue;
            }
            if !wanted_id.is_empty() && f.source_id == wanted_id {
                return vec![f];
            }
            if fallback.is_none() {
                fallback = Some(f);
            }
        }
        return fallback.into_iter().collect();
    }
    files
        .drain(..)
        .filter(|f| f.file_name.is_empty() || is_video_name(&f.file_name))
        .collect()
}

#[derive(Serialize)]
struct RapidToken<'a> {
    source_kind: &'a str,
    source_id: &'a str,
}

#[derive(Serialize)]
struct RapidPlanFile<'a> {
    file_name: &'a str,
    sha1: &'a str,
    size_bytes: u64,
    pre_sha1: Option<&'a str>,
    points: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    episode_number: Option<u32>,
    token: RapidToken<'a>,
}

#[derive(Serialize)]
struct RapidPlan<'a> {
    kind: &'static str,
    folder_name: Option<String>,
    atomic: bool,
    files: Vec<RapidPlanFile<'a>>,
}

pub fn build_rapid_plan_json(source: &Value, files: &[RapidFile]) -> Result<String, Fail> {
    if files.is_empty() {
        return Err(fail(
            "NOT_FOUND",
            "共享中心没有返回可秒传的视频文件清单",
            false,
        ));
    }
    let source_kind = normalize_source_kind(source);
    let source_id = source_id_of_kind(source, &source_kind);
    let mut plan_files = Vec::with_capacity(files.len());
    for f in files {
        if !is_hex_40(&f.sha1) {
            return Err(fail(
                "BAD_RESPONSE",
                "共享中心返回的文件缺少有效 SHA-1",
                false,
            ));
        }
        if f.size_bytes == 0 {
            return Err(fail("BAD_RESPONSE", "共享中心返回的文件大小无效", false));
        }
        let f_kind = if f.source_kind.is_empty() {
            source_kind.as_str()
        } else {
            f.source_kind.as_str()
        };
        let f_id = if f.source_id.is_empty() {
            source_id.as_str()
        } else {
            f.source_id.as_str()
        };
        plan_files.push(RapidPlanFile {
            file_name: &f.file_name,
            sha1: &f.sha1,
            size_bytes: f.size_bytes,
            pre_sha1: f.pre_sha1.as_deref(),
            points: 1,
            episode_number: f.episode_number,
            token: RapidToken {
                source_kind: f_kind,
                source_id: f_id,
            },
        });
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
    let plan = RapidPlan {
        kind: "p115_rapid",
        folder_name,
        atomic,
        files: plan_files,
    };
    serde_json::to_string(&plan)
        .map_err(|e| fail("BAD_RESPONSE", format!("生成计划失败：{e}"), false))
}

#[cfg(test)]
pub fn build_rapid_plan(source: &Value, files: &[RapidFile]) -> Result<Value, Fail> {
    build_rapid_plan_json(source, files).and_then(|s| {
        serde_json::from_str(&s).map_err(|e| fail("BAD_RESPONSE", e.to_string(), false))
    })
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
    fn client_version_never_falls_below_the_built_in_one() {
        for low in [None, Some(""), Some("1.0.49"), Some("abc")] {
            assert_eq!(client_version(low), DEFAULT_VERSION);
        }
        assert_eq!(client_version(Some(" 1.0.100 ")), "1.0.100");
        assert_eq!(client_version(Some("1.1.0")), "1.1.0");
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
    fn compile_time_qr_data_url_is_valid_ascii_jpeg() {
        let data_url = include_str!(concat!(env!("OUT_DIR"), "/ptskm.dataurl"));
        assert!(data_url.starts_with("data:image/jpeg;base64,/9j/"));
        assert!(
            data_url
                .bytes()
                .all(|b| b.is_ascii() && b != b'"' && b != b'\\')
        );
        let info = build_purchase_info(None, data_url);
        assert_eq!(info["qr"]["image_data_url"], data_url);
    }

    #[test]
    fn cloud_search_counts_stringified_best_asset_map_and_reads_nested_specs() {
        let payload = json!({
            "items": [
                {
                    "title": "Series",
                    "tmdb_id": 77,
                    "versions": [
                        {
                            "source_kind": "logical_season",
                            "logical_group_id": "svg_77",
                            "best_asset_map": r#"{"1":{"sha1":"a"},"2":{"sha1":"b"},"3":{"sha1":"c"}}"#,
                            "version_summary": r#"{"resolution":"2160p","dynamic_range":"DoVi","video_codec":"HEVC"}"#,
                            "unused_blob": "x".repeat(4096)
                        }
                    ]
                }
            ]
        });
        let found = parse_cloud_search(&payload, None, true, true);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].resolution.as_deref(), Some("2160p"));
        assert_eq!(found[0].source_tag.as_deref(), Some("DoVi"));
        let extra: Value = serde_json::from_str(&found[0].extra_json).unwrap();
        assert_eq!(extra["file_count"], 3);
        assert_eq!(extra["unlock_points"], 3);
        assert_eq!(extra["expandable"], true);
    }

    #[test]
    fn compact_best_asset_map_handles_escaped_raw_numeric_and_value_lookalikes() {
        let raw = serde_json::to_vec(&json!({
            "items": [
                {
                    "title": r#"literal "best_asset_map":{"fake":1}"#,
                    "source_kind": "logical_season",
                    "logical_group_id": "svg_1",
                    "best_asset_map": r#"{"1":{"name":"a\\\"b\\c:d"},"2":{"sha1":"x"}}"#,
                },
                {
                    "title": "Raw object",
                    "source_kind": "logical_season",
                    "logical_group_id": "svg_2",
                    "best_asset_map": { "1": { "sha1": "a" }, "2": { "sha1": "b" } },
                },
                {
                    "title": "Numeric ignored",
                    "source_kind": "logical_season",
                    "logical_group_id": "svg_3",
                    "best_asset_map": 99,
                },
                {
                    "title": "Non-object string",
                    "source_kind": "logical_season",
                    "logical_group_id": "svg_4",
                    "best_asset_map": "not-json",
                },
                {
                    "title": "Trailing garbage",
                    "source_kind": "logical_season",
                    "logical_group_id": "svg_5",
                    "best_asset_map": r#"{"1":1}junk"#,
                }
            ]
        }))
        .unwrap();
        let before = raw.len();
        let mut compacted = raw.clone();
        compact_best_asset_map_in_place(&mut compacted);
        assert!(compacted.len() < before);
        let found = parse_cloud_search_bytes(raw, None, true, true);
        assert_eq!(found.len(), 5);
        let count_of = |idx: usize| {
            serde_json::from_str::<Value>(&found[idx].extra_json).unwrap()["file_count"]
                .as_u64()
                .unwrap()
        };
        assert_eq!(count_of(0), 2);
        assert_eq!(count_of(1), 2);
        assert_eq!(count_of(2), 1);
        assert_eq!(count_of(3), 1);
        assert_eq!(count_of(4), 1);
        assert!(found[0].title.contains(r#""best_asset_map""#));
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
        let files = parse_rapid_files(&manifest.to_string(), "logical_episode");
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

    #[test]
    fn season_hub_reply_yields_each_episode_once() {
        let sha = |i: u32| format!("{i:040x}");
        let row = |i: u32| {
            json!({
                "asset_id": format!("lea_{i}"),
                "source_kind": "logical_episode",
                "file_name": format!("Show.S01E{i:02}.mkv"),
                "sha1": sha(i),
                "size": 0,
                "rapid_meta_json": format!(r#"{{"file_size":{}}}"#, 1000 + i),
                "ep_num": i,
                "episode_number": null,
                "best_asset_map": { "1": { "sha1": "ignored on rows" } },
            })
        };
        let names = |files: &[RapidFile]| -> Vec<String> {
            files.iter().map(|f| f.file_name.clone()).collect()
        };

        let children = json!({ "items": [row(2), { "versions": [row(1), row(2)] }, null, "x"] });
        let files = parse_rapid_files(&children.to_string(), "season_hub");
        assert_eq!(names(&files), ["Show.S01E02.mkv", "Show.S01E01.mkv"]);
        assert_eq!(
            (files[0].size_bytes, files[0].episode_number),
            (1002, Some(2))
        );
        assert_eq!(files[0].source_kind, "logical_episode");

        // A complete map wins over loose rows and is ordered by episode, as text or object.
        let map = json!({ "10": row(10), "9": row(9) });
        for map in [json!(map.to_string()), map] {
            let detail = json!({ "item": { "best_asset_map": map, "files": [row(3)] } });
            let files = parse_rapid_files(&detail.to_string(), "season_hub");
            assert_eq!(names(&files), ["Show.S01E09.mkv", "Show.S01E10.mkv"]);
        }
        // One unusable entry drops the map.
        let broken = json!({ "best_asset_map": { "1": row(1), "2": {} }, "files": [row(3)] });
        let files = parse_rapid_files(&broken.to_string(), "season_hub");
        assert_eq!(names(&files), ["Show.S01E03.mkv"]);
        assert!(parse_rapid_files("not json", "movie").is_empty());

        // Text that looks like JSON stays text, and unused values do not leak files.
        let mut tricky = row(4);
        tricky["title"] = json!(r#"\"},"sha1":"x",{"files":["#);
        tricky["contributor"] = json!({ "files": [row(5)], "note": "]}" });
        let text = serde_json::to_string_pretty(&json!({ "items": [tricky, row(6)] })).unwrap();
        let files = parse_rapid_files(&text, "season_hub");
        assert_eq!(names(&files), ["Show.S01E04.mkv", "Show.S01E06.mkv"]);
        for cut in (0..text.len()).filter(|&i| text.is_char_boundary(i)) {
            assert!(parse_rapid_files(&text[..cut], "season_hub").is_empty());
        }
    }
}
