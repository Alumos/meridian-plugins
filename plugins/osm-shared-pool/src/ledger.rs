//! Host-independent ledger and quota formatting for Meridian's `PluginPointsPanel`.

use serde::de::{self, Deserializer, IgnoredAny, MapAccess, Visitor};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fmt;

const MAX_HISTORY: usize = 60;
const MAX_TITLE: usize = 80;

#[derive(Debug, Default, Clone)]
pub struct LedgerRow {
    pub event_type: String,
    pub event_label: String,
    pub subject: Option<String>,
    pub delta: i64,
    pub balance: Option<i64>,
    pub at: i64,
}

#[derive(Default)]
struct OptStr(Option<String>);

impl<'de> Deserialize<'de> for OptStr {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = OptStr;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("optional string")
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                let t = v.trim();
                Ok(OptStr((!t.is_empty()).then(|| t.to_owned())))
            }
            fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
                self.visit_str(&v)
            }
            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(OptStr(None))
            }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(OptStr(None))
            }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(OptStr(None))
            }
            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
                Ok(OptStr(None))
            }
            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
                Ok(OptStr(None))
            }
            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
                Ok(OptStr(None))
            }
            fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(OptStr(None))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(OptStr(None))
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
                f.write_str("optional integer")
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(OptI64(Some(v)))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(OptI64(i64::try_from(v).ok()))
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
                Ok(OptI64(v.is_finite().then_some(v as i64)))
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
            fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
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
struct OptTs(i64);

impl<'de> Deserialize<'de> for OptTs {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = OptTs;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("timestamp")
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(OptTs(if v > 10_000_000_000 { v / 1000 } else { v }))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                let n = i64::try_from(v).unwrap_or(0);
                Ok(OptTs(if n > 10_000_000_000 { n / 1000 } else { n }))
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
                let n = if v.is_finite() { v as i64 } else { 0 };
                Ok(OptTs(if n > 10_000_000_000 { n / 1000 } else { n }))
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(OptTs(parse_timestamp_str(v)))
            }
            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(OptTs(0))
            }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(OptTs(0))
            }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(OptTs(0))
            }
            fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(OptTs(0))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(OptTs(0))
            }
        }
        d.deserialize_any(V)
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawLedgerMeta {
    event_type: OptStr,
    reason: OptStr,
    title: OptStr,
    series_title: OptStr,
    media_title: OptStr,
    file_name: OptStr,
}

#[derive(Default)]
struct OptMeta(Option<RawLedgerMeta>);

impl<'de> Deserialize<'de> for OptMeta {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = OptMeta;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("optional ledger metadata object")
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                RawLedgerMeta::deserialize(de::value::MapAccessDeserializer::new(map))
                    .map(|m| OptMeta(Some(m)))
            }
            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(OptMeta(None))
            }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(OptMeta(None))
            }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(OptMeta(None))
            }
            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
                Ok(OptMeta(None))
            }
            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
                Ok(OptMeta(None))
            }
            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
                Ok(OptMeta(None))
            }
            fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
                Ok(OptMeta(None))
            }
            fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(OptMeta(None))
            }
        }
        d.deserialize_any(V)
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawLedgerItem {
    event_type: OptStr,
    event_label: OptStr,
    reason: OptStr,
    title: OptStr,
    series_title: OptStr,
    media_title: OptStr,
    file_name: OptStr,
    delta: OptI64,
    points: OptI64,
    amount: OptI64,
    balance_after: OptI64,
    balance: OptI64,
    occurred_at: OptTs,
    created_at: OptTs,
    raw_payload: OptMeta,
    raw_json: OptMeta,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawLedgerEnvelope {
    items: Vec<RawLedgerItem>,
}

/// Parses `/api/v1/credit/ledger` directly into compact rows, skipping unused JSON fields.
pub fn parse_ledger_items_bytes(raw: &[u8]) -> Vec<LedgerRow> {
    let Ok(env) = serde_json::from_slice::<RawLedgerEnvelope>(raw) else {
        return Vec::new();
    };
    env.items
        .into_iter()
        .take(MAX_HISTORY)
        .map(|it| {
            let meta = it.raw_payload.0.as_ref().or(it.raw_json.0.as_ref());
            let event_type = it
                .event_type
                .0
                .or_else(|| meta.and_then(|m| m.event_type.0.clone()))
                .or(it.reason.0)
                .or_else(|| meta.and_then(|m| m.reason.0.clone()))
                .unwrap_or_default();
            let subject = it
                .title
                .0
                .or(it.series_title.0)
                .or(it.media_title.0)
                .or(it.file_name.0)
                .or_else(|| {
                    meta.and_then(|m| {
                        m.title
                            .0
                            .clone()
                            .or_else(|| m.series_title.0.clone())
                            .or_else(|| m.media_title.0.clone())
                            .or_else(|| m.file_name.0.clone())
                    })
                });
            let delta = it.delta.0.or(it.points.0).or(it.amount.0).unwrap_or(0);
            let balance = it.balance_after.0.or(it.balance.0);
            let at = if it.occurred_at.0 != 0 {
                it.occurred_at.0
            } else {
                it.created_at.0
            };
            LedgerRow {
                event_type,
                event_label: it.event_label.0.unwrap_or_default(),
                subject,
                delta,
                balance,
                at,
            }
        })
        .collect()
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct QuotaSnapshot {
    pub quota_balance: Option<i64>,
    pub balance_cap: Option<i64>,
    pub credit: Option<i64>,
    pub tier_label: String,
    pub updated_at: i64,
}

fn first_i64(obj: &Value, keys: &[&str]) -> Option<i64> {
    keys.iter().find_map(|k| match obj.get(*k) {
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Some(Value::String(s)) => s.trim().parse::<i64>().ok(),
        _ => None,
    })
}

fn tier_label_of(quota: &Value) -> String {
    if let Some(label) = quota
        .get("pro_label")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return label.to_owned();
    }
    let tier = quota
        .get("pro_tier")
        .or_else(|| quota.get("tier"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_ascii_uppercase();
    match tier.as_str() {
        "PLUS" => "Plus 终身".to_owned(),
        "PRO" => "Pro 终身".to_owned(),
        "L" => "Pro 终身（旧）".to_owned(),
        "M" => "月卡（旧）".to_owned(),
        "Q" => "季卡（旧）".to_owned(),
        "Y" => "年卡（旧）".to_owned(),
        "C" => "体验卡".to_owned(),
        other => other.to_owned(),
    }
}

pub fn unwrap_quota(resp: &Value) -> &Value {
    resp.get("pro_quota")
        .or_else(|| resp.get("quota"))
        .unwrap_or(resp)
}

pub fn extract_snapshot(me: &Value, pro_quota_resp: &Value, now: i64) -> QuotaSnapshot {
    let quota = unwrap_quota(pro_quota_resp);
    let credit = first_i64(me, &["credit"]);
    let quota_balance = first_i64(
        quota,
        &["quota_balance", "remaining", "balance", "available"],
    );
    let balance_cap = first_i64(quota, &["balance_cap", "total", "quota", "cap", "limit"]);
    QuotaSnapshot {
        quota_balance,
        balance_cap,
        credit,
        tier_label: tier_label_of(quota),
        updated_at: now,
    }
}

pub fn summary_line(snap: &QuotaSnapshot, prev: Option<&QuotaSnapshot>) -> String {
    let mut parts = Vec::new();
    if !snap.tier_label.is_empty() {
        parts.push(snap.tier_label.clone());
    }
    if let Some(q) = snap.quota_balance {
        let mut s = match snap.balance_cap {
            Some(cap) => format!("每日额度 {q}/{cap}"),
            None => format!("每日额度 {q}"),
        };
        if let Some(old_q) = prev.and_then(|p| p.quota_balance) {
            let delta = q - old_q;
            if delta > 0 {
                s.push_str(&format!("（+{delta}）"));
            }
        }
        parts.push(s);
    }
    if let Some(c) = snap.credit {
        parts.push(format!("贡献点 {c}"));
    }
    if parts.is_empty() {
        "额度已同步".to_owned()
    } else {
        parts.join(" · ")
    }
}

fn event_label(raw_code: &str, fallback: &str) -> String {
    let code = raw_code
        .trim()
        .to_ascii_lowercase()
        .trim_start_matches("center_")
        .trim_end_matches("_group")
        .to_owned();
    let mapped = match code.as_str() {
        "initial_credit" => "基础贡献点",
        "source_registered" | "rapid_source_registered" => "共享资源登记入池",
        "backup_source_registered" => "备份共享入池",
        "shared_source_served" | "rapid_source_served" => "本机共享资源被他人秒传",
        "shared_source_consumed" | "rapid_source_consumed" => "从共享中心秒传资源",
        "intro_chapters_served" => "共享片头被消费",
        "intro_chapters_consumed" => "消费共享片头",
        "rapid_sign_success" | "rapid_sign_job_success" | "rapid_sign" => "响应中心秒传签名成功",
        "rapid_sign_failed" | "rapid_sign_job_failed" => "响应中心秒传签名失败",
        "rapid_sign_timeout" => "响应中心秒传签名超时",
        "rapid_raw_uploaded" | "rapid_raw_ffprobe_uploaded" => "上传媒体信息",
        "daily_grant" | "pro_quota_granted" => "Plus / Pro 每日赠送额度",
        "rapid_quota_consumed" | "pro_quota_consumed" => "Plus / Pro 额度抵扣",
        "tier_cap_adjust" => "Plus / Pro 等级上限调整",
        "pro_expired_clear" => "Plus / Pro 过期清空额度",
        "pro_inactive_clear" => "Plus / Pro 认证失效清空额度",
        "recharge" => "充值到账",
        "recharge_revoked" => "充值撤销回收",
        "gift_sent" => "赠送支出",
        "gift_received" => "收到赠送",
        "share_request_escrow" => "求共享冻结贡献点",
        "share_request_refund" => "求共享退回贡献点",
        "share_request_bounty_paid" => "求共享悬赏支付",
        "share_request_bounty_received" => "求共享悬赏收入",
        "share_request_service_fee" => "求共享服务费",
        _ if code.starts_with("rapid_sign:") => "响应中心秒传签名成功",
        _ => {
            return if !fallback.is_empty() {
                fallback.to_owned()
            } else if !code.is_empty() {
                code
            } else {
                "贡献点变动".to_owned()
            };
        }
    };
    mapped.to_owned()
}

/// Converts a civil date (Howard Hinnant's algorithm) into days since 1970-01-01.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400) as u64;
    let m = u64::from(month);
    let d = u64::from(day);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

/// Parses ISO-8601 (`YYYY-MM-DDTHH:MM:SS[.fff][Z|+HH:MM]`) or Unix seconds/millis.
pub fn parse_timestamp_str(raw: &str) -> i64 {
    let raw = raw.trim();
    if raw.is_empty() {
        return 0;
    }
    if let Ok(n) = raw.parse::<i64>() {
        return if n > 10_000_000_000 { n / 1000 } else { n };
    }
    if raw.len() < 10 {
        return 0;
    }
    let (date, rest) = raw.split_at(10);
    let mut dp = date.split('-');
    let (Some(y), Some(m), Some(d)) = (
        dp.next().and_then(|s| s.parse::<i64>().ok()),
        dp.next().and_then(|s| s.parse::<u32>().ok()),
        dp.next().and_then(|s| s.parse::<u32>().ok()),
    ) else {
        return 0;
    };
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return 0;
    }
    let days = days_from_civil(y, m, d);
    let rest = rest
        .strip_prefix('T')
        .or_else(|| rest.strip_prefix('t'))
        .or_else(|| rest.strip_prefix(' '))
        .unwrap_or("");
    if rest.len() < 8 {
        return days * 86_400;
    }
    let hour = rest[0..2].parse::<i64>().unwrap_or(0);
    let min = rest[3..5].parse::<i64>().unwrap_or(0);
    let sec = rest[6..8].parse::<i64>().unwrap_or(0);
    let tail = &rest[8..];
    let tz_start = tail.find(['Z', 'z', '+', '-']);
    let offset_secs = match tz_start {
        Some(idx) => {
            let tz = &tail[idx..];
            if tz.eq_ignore_ascii_case("Z") {
                0
            } else {
                let sign = if tz.starts_with('-') { -1 } else { 1 };
                let digits = tz[1..].replace(':', "");
                if digits.len() >= 4 {
                    let oh = digits[0..2].parse::<i64>().unwrap_or(0);
                    let om = digits[2..4].parse::<i64>().unwrap_or(0);
                    sign * (oh * 3600 + om * 60)
                } else {
                    0
                }
            }
        }
        None => 0,
    };
    days * 86_400 + hour * 3600 + min * 60 + sec - offset_secs
}

#[cfg(test)]
pub fn parse_timestamp(value: Option<&Value>) -> i64 {
    let Some(value) = value else { return 0 };
    if let Some(n) = value.as_i64() {
        return if n > 10_000_000_000 { n / 1000 } else { n };
    }
    if let Some(f) = value.as_f64() {
        let n = f as i64;
        return if n > 10_000_000_000 { n / 1000 } else { n };
    }
    value.as_str().map_or(0, parse_timestamp_str)
}

pub fn format_points_view_rows(
    me: Result<&Value, String>,
    pro_quota_resp: Option<&Value>,
    ledger_rows: &[LedgerRow],
) -> Value {
    let (account, balance, error) = match me {
        Ok(me_val) => {
            let snap = extract_snapshot(me_val, pro_quota_resp.unwrap_or(&Value::Null), 0);
            let total = match (snap.quota_balance, snap.credit) {
                (Some(q), Some(c)) => Some(q + c),
                (Some(q), None) => Some(q),
                (None, Some(c)) => Some(c),
                (None, None) => None,
            };
            let label = format!("OSM 共享池 · {}", summary_line(&snap, None));
            (Some(label), total, None)
        }
        Err(msg) => (None, None, Some(msg)),
    };

    let history: Vec<Value> = ledger_rows
        .iter()
        .take(MAX_HISTORY)
        .map(|row| {
            let label = event_label(&row.event_type, &row.event_label);
            let title = match row.subject.as_deref() {
                Some(subj) if subj != row.event_type && subj != label => {
                    format!("{label} · {subj}")
                }
                _ => label,
            };
            let title: String = title.chars().take(MAX_TITLE).collect();
            json!({
                "at": row.at,
                "title": title,
                "points": row.delta,
                "balance": row.balance,
            })
        })
        .collect();

    json!({
        "account": account,
        "balance": balance,
        "error": error,
        "history": history,
        "url": Value::Null,
    })
}

#[cfg(test)]
pub fn format_points_view(
    me: Result<&Value, String>,
    pro_quota_resp: Option<&Value>,
    ledger_items: &[Value],
) -> Value {
    let raw = serde_json::to_vec(&json!({ "items": ledger_items })).unwrap_or_default();
    let rows = parse_ledger_items_bytes(&raw);
    format_points_view_rows(me, pro_quota_resp, &rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_iso_and_unix_timestamps() {
        assert_eq!(
            parse_timestamp(Some(&json!("2026-12-21T00:00:00Z"))),
            1_797_811_200
        );
        assert_eq!(
            parse_timestamp(Some(&json!("2026-12-21T08:00:00+08:00"))),
            1_797_811_200
        );
        assert_eq!(
            parse_timestamp(Some(&json!(1_797_811_200_000_i64))),
            1_797_811_200
        );
        assert_eq!(
            parse_timestamp(Some(&json!(1_797_811_200_i64))),
            1_797_811_200
        );
        assert_eq!(parse_timestamp(None), 0);
    }

    #[test]
    fn formats_points_view_with_quota_and_ledger() {
        let me = json!({ "credit": 120 });
        let quota =
            json!({ "pro_quota": { "pro_tier": "PRO", "quota_balance": 45, "balance_cap": 50 } });
        let ledger = vec![json!({
            "event_type": "daily_grant",
            "delta": 50,
            "created_at": "2026-12-21T00:00:00Z"
        })];
        let view = format_points_view(Ok(&me), Some(&quota), &ledger);
        assert_eq!(view["balance"], 165);
        assert_eq!(
            view["account"],
            "OSM 共享池 · Pro 终身 · 每日额度 45/50 · 贡献点 120"
        );
        assert_eq!(view["history"][0]["title"], "Plus / Pro 每日赠送额度");
        assert_eq!(view["history"][0]["points"], 50);
    }

    #[test]
    fn summary_shows_quota_delta() {
        let prev = QuotaSnapshot {
            quota_balance: Some(10),
            balance_cap: Some(50),
            credit: Some(100),
            tier_label: "Pro 终身".to_owned(),
            updated_at: 1,
        };
        let curr = QuotaSnapshot {
            quota_balance: Some(50),
            balance_cap: Some(50),
            credit: Some(100),
            tier_label: "Pro 终身".to_owned(),
            updated_at: 2,
        };
        assert_eq!(
            summary_line(&curr, Some(&prev)),
            "Pro 终身 · 每日额度 50/50（+40） · 贡献点 100"
        );
    }
}
