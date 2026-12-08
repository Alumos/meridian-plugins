//! Parses Nuvio stream badge JSON packs into Meridian's canonical media badge map.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Raw filter item inside a Nuvio badge pack JSON (`{ "filters": [...] }`).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NuvioFilter {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub group_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(rename = "imageURL", default)]
    pub image_url: Option<String>,
    #[serde(default = "default_true")]
    pub is_enabled: bool,
    #[serde(default)]
    pub tag_color: Option<String>,
    #[serde(default)]
    pub text_color: Option<String>,
    #[serde(default)]
    pub border_color: Option<String>,
}

const fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
struct NuvioPackFile {
    #[serde(default)]
    filters: Vec<NuvioFilter>,
}

/// Canonical badge entry consumed by Meridian's `media-badges` host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanonicalBadge {
    pub label: String,
    pub group: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_color: Option<String>,
}

/// Compact parsed representation cached per pack URL in `host-kv`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedBadgePack {
    pub badges: BTreeMap<String, CanonicalBadge>,
    pub total_filters: usize,
    pub raster_count: usize,
}

#[derive(Debug, Clone, Copy)]
struct MatchTarget {
    key: &'static str,
    group: &'static str,
    default_label: &'static str,
    quality: u8,
}

/// Parses raw Nuvio JSON text (`{ "filters": [...] }`) into canonical Meridian badge entries.
pub fn parse_nuvio_pack(raw: &str) -> Result<ParsedBadgePack, String> {
    let pack: NuvioPackFile =
        serde_json::from_str(raw).map_err(|err| format!("Nuvio 徽章包 JSON 解析失败：{err}"))?;
    if pack.filters.is_empty() {
        return Err("该 JSON 中没有 filters 条目，不是有效的 Nuvio 徽章包".to_owned());
    }

    let total_filters = pack.filters.len();
    let mut best: BTreeMap<String, (u8, CanonicalBadge)> = BTreeMap::new();

    for filter in &pack.filters {
        if !filter.is_enabled {
            continue;
        }
        let Some(target) = classify_filter(filter) else {
            continue;
        };
        let image_url = filter
            .image_url
            .as_deref()
            .map(str::trim)
            .filter(|u| is_https_raster_url(u))
            .map(str::to_owned);

        // Prefer entries with a raster image and higher classification specificity.
        let score = target.quality + if image_url.is_some() { 100 } else { 0 };
        let label = sanitize_label(&filter.name, target.default_label);
        let entry = CanonicalBadge {
            label,
            group: target.group.to_owned(),
            image_url,
            bg_color: clean_hex_color(filter.tag_color.as_deref()),
            text_color: clean_hex_color(filter.text_color.as_deref()),
            border_color: clean_hex_color(filter.border_color.as_deref()),
        };

        match best.get(target.key) {
            Some((prev_score, _)) if *prev_score >= score => {}
            _ => {
                best.insert(target.key.to_owned(), (score, entry));
            }
        }
    }

    let badges: BTreeMap<String, CanonicalBadge> =
        best.into_iter().map(|(k, (_, v))| (k, v)).collect();
    let raster_count = badges.values().filter(|b| b.image_url.is_some()).count();

    if badges.is_empty() {
        return Err("未能从该徽章包识别出支持的媒体规格图标".to_owned());
    }

    Ok(ParsedBadgePack {
        badges,
        total_filters,
        raster_count,
    })
}

/// Builds the final `MediaBadgesSpec` JSON document returned by WIT `resolve-badges`.
#[must_use]
pub fn build_spec_json(pack_name: &str, cfg: &Value, pack: &ParsedBadgePack) -> String {
    let size = match cfg.get("badge_size").and_then(Value::as_str) {
        Some("compact") => "compact",
        Some("large") => "large",
        _ => "medium",
    };
    let bool_cfg =
        |key: &str, default: bool| cfg.get(key).and_then(Value::as_bool).unwrap_or(default);
    serde_json::json!({
        "pack_name": pack_name,
        "size": size,
        "probed_only": bool_cfg("probed_only", true),
        "show_on_cards": bool_cfg("show_on_cards", true),
        "show_on_hero": bool_cfg("show_on_hero", true),
        "show_on_episodes": bool_cfg("show_on_episodes", true),
        "show_on_player": bool_cfg("show_on_player", true),
        "badges": pack.badges,
    })
    .to_string()
}

fn classify_filter(filter: &NuvioFilter) -> Option<MatchTarget> {
    let id = norm_tokens(&filter.id);
    let name = norm_tokens(&filter.name);
    let group = norm_tokens(&filter.group_id);
    let combined = format!(" {id} {name} ");

    // Exclude streaming providers, debrid delivery tags, and audio/sub languages other than Chinese subs.
    if matches_any(
        &group,
        &[
            "provider",
            "streaming",
            "service",
            "debrid",
            "delivery",
            "language",
            "languages",
            "live",
            "flags",
        ],
    ) || id.starts_with("lang ")
        || id.starts_with("p ")
    {
        return None;
    }

    if contains_phrase(&combined, "fake hdr") {
        return None;
    }

    // Subtitles: only accept Chinese subtitles so `sub-en`/`sub-ja` never collide.
    if group.contains("subtitle") || id.starts_with("sub ") {
        if contains_phrase(&combined, "sub zh")
            || contains_phrase(&combined, "chinese")
            || id == "sub zh"
        {
            return Some(MatchTarget {
                key: "sub_zh",
                group: "subtitle",
                default_label: "中文字幕",
                quality: 90,
            });
        }
        return None;
    }

    // Audio + Vision combos (Xperience style, never match "without vision").
    if !contains_phrase(&combined, "without") {
        if contains_phrase(&combined, "atmos")
            && (contains_phrase(&combined, "vision") || id == "a atmos dv")
        {
            return Some(MatchTarget {
                key: "dv_atmos",
                group: "combo",
                default_label: "Atmos + Vision",
                quality: 95,
            });
        }
        if contains_phrase(&combined, "truehd")
            && (contains_phrase(&combined, "vision") || id == "a truehd dv")
        {
            return Some(MatchTarget {
                key: "dv_truehd",
                group: "combo",
                default_label: "TrueHD + Vision",
                quality: 95,
            });
        }
        if (contains_phrase(&combined, "digital") || id == "a dd dv")
            && contains_phrase(&combined, "vision")
        {
            return Some(MatchTarget {
                key: "dv_dd",
                group: "combo",
                default_label: "DD + Vision",
                quality: 95,
            });
        }
    }

    // Editions (check IMAX Enhanced before IMAX).
    if contains_phrase(&combined, "imax enhanced") {
        return Some(MatchTarget {
            key: "imax_enhanced",
            group: "edition",
            default_label: "IMAX Enhanced",
            quality: 90,
        });
    }
    if contains_phrase(&combined, "imax") {
        return Some(MatchTarget {
            key: "imax",
            group: "edition",
            default_label: "IMAX",
            quality: 85,
        });
    }

    // Resolution.
    if contains_phrase(&combined, "8k") || contains_phrase(&combined, "4320p") {
        return Some(MatchTarget {
            key: "8k",
            group: "resolution",
            default_label: "8K",
            quality: 90,
        });
    }
    if contains_phrase(&combined, "4k")
        || contains_phrase(&combined, "2160p")
        || id == "r 4k"
        || id == "res 4k"
    {
        return Some(MatchTarget {
            key: "4k",
            group: "resolution",
            default_label: "4K",
            quality: 90,
        });
    }
    if contains_phrase(&combined, "1440p") || contains_phrase(&combined, "2k") {
        return Some(MatchTarget {
            key: "1440p",
            group: "resolution",
            default_label: "1440p",
            quality: 85,
        });
    }
    if contains_phrase(&combined, "1080p") || id == "r 1080" || id == "res 1080p" {
        return Some(MatchTarget {
            key: "1080p",
            group: "resolution",
            default_label: "1080p",
            quality: 90,
        });
    }
    if contains_phrase(&combined, "720p") || id == "r 720" || id == "res 720p" {
        return Some(MatchTarget {
            key: "720p",
            group: "resolution",
            default_label: "720p",
            quality: 90,
        });
    }
    if contains_phrase(&combined, "576p") {
        return Some(MatchTarget {
            key: "576p",
            group: "resolution",
            default_label: "576p",
            quality: 80,
        });
    }
    if contains_phrase(&combined, "480p") {
        return Some(MatchTarget {
            key: "480p",
            group: "resolution",
            default_label: "480p",
            quality: 80,
        });
    }

    // Bit depth.
    if contains_phrase(&combined, "12 bit") || id.ends_with("12bit") {
        return Some(MatchTarget {
            key: "bit12",
            group: "bit_depth",
            default_label: "12-bit",
            quality: 85,
        });
    }
    if contains_phrase(&combined, "10 bit") || id.ends_with("10bit") {
        return Some(MatchTarget {
            key: "bit10",
            group: "bit_depth",
            default_label: "10-bit",
            quality: 85,
        });
    }

    // Dynamic range (order: combined DV+HDR10+ -> DV+HDR10 -> DV -> HDR10+ -> HDR10 -> HDR -> HLG -> SDR).
    let without_dv = contains_phrase(&combined, "without dv");
    let has_dv = !without_dv
        && (contains_phrase(&combined, "dolby vision")
            || contains_phrase(&combined, "dv")
            || id == "v dv");
    let has_hdr10plus = contains_phrase(&combined, "hdr10plus") || filter.name.contains("HDR10+");
    let has_hdr10 = !has_hdr10plus && contains_phrase(&combined, "hdr10");

    if has_dv && has_hdr10plus {
        return Some(MatchTarget {
            key: "dv_hdr10plus",
            group: "hdr",
            default_label: "DV HDR10+",
            quality: 90,
        });
    }
    if has_dv && has_hdr10 {
        return Some(MatchTarget {
            key: "dv_hdr10",
            group: "hdr",
            default_label: "DV HDR10",
            quality: 90,
        });
    }
    if has_dv {
        // Prefer general DV icon over profile-specific ones ("DV Profile 7" / "DV only").
        let penalty = u8::from(
            contains_phrase(&combined, "profile")
                || contains_phrase(&combined, "p7")
                || contains_phrase(&combined, "p8")
                || contains_phrase(&combined, "only")
                || contains_phrase(&combined, "hdr"),
        );
        return Some(MatchTarget {
            key: "dv",
            group: "hdr",
            default_label: "Dolby Vision",
            quality: if penalty == 0 { 90 } else { 70 },
        });
    }
    if has_hdr10plus {
        return Some(MatchTarget {
            key: "hdr10plus",
            group: "hdr",
            default_label: "HDR10+",
            quality: if without_dv { 80 } else { 90 },
        });
    }
    if has_hdr10 {
        return Some(MatchTarget {
            key: "hdr10",
            group: "hdr",
            default_label: "HDR10",
            quality: if without_dv { 80 } else { 90 },
        });
    }
    if contains_phrase(&combined, "hlg") {
        return Some(MatchTarget {
            key: "hlg",
            group: "hdr",
            default_label: "HLG",
            quality: 85,
        });
    }
    if contains_phrase(&combined, "hdr") {
        return Some(MatchTarget {
            key: "hdr",
            group: "hdr",
            default_label: "HDR",
            quality: 85,
        });
    }
    if contains_phrase(&combined, "sdr") {
        return Some(MatchTarget {
            key: "sdr",
            group: "hdr",
            default_label: "SDR",
            quality: 85,
        });
    }

    // Audio codecs.
    if contains_phrase(&combined, "atmos") {
        return Some(MatchTarget {
            key: "atmos",
            group: "audio",
            default_label: "Dolby Atmos",
            quality: if contains_phrase(&combined, "without") {
                80
            } else {
                90
            },
        });
    }
    if contains_phrase(&combined, "truehd") {
        return Some(MatchTarget {
            key: "truehd",
            group: "audio",
            default_label: "TrueHD",
            quality: 90,
        });
    }
    if contains_phrase(&combined, "dts x") || id == "a dtsx" || id == "acodec dtsx" {
        return Some(MatchTarget {
            key: "dtsx",
            group: "audio",
            default_label: "DTS:X",
            quality: 90,
        });
    }
    if contains_phrase(&combined, "dts hd ma") || contains_phrase(&combined, "dtshdma") {
        return Some(MatchTarget {
            key: "dtshdma",
            group: "audio",
            default_label: "DTS-HD MA",
            quality: 90,
        });
    }
    if contains_phrase(&combined, "dts hd") || id == "a dtshd" {
        return Some(MatchTarget {
            key: "dtshd",
            group: "audio",
            default_label: "DTS-HD",
            quality: 85,
        });
    }
    if contains_phrase(&combined, "dts") && !contains_phrase(&combined, "dts es") {
        return Some(MatchTarget {
            key: "dts",
            group: "audio",
            default_label: "DTS",
            quality: 85,
        });
    }
    if contains_phrase(&combined, "ddp")
        || filter.name.contains("DD+")
        || contains_phrase(&combined, "ddplus")
        || contains_phrase(&combined, "digital plus")
        || contains_phrase(&combined, "eac3")
    {
        return Some(MatchTarget {
            key: "ddp",
            group: "audio",
            default_label: "DD+",
            quality: 90,
        });
    }
    if id == "a dd"
        || id == "acodec dd"
        || name == "dd"
        || contains_phrase(&combined, "dolby digital")
        || contains_phrase(&combined, "ac3")
    {
        return Some(MatchTarget {
            key: "dd",
            group: "audio",
            default_label: "DD",
            quality: 85,
        });
    }
    if contains_phrase(&combined, "flac") {
        return Some(MatchTarget {
            key: "flac",
            group: "audio",
            default_label: "FLAC",
            quality: 85,
        });
    }
    if contains_phrase(&combined, "opus") {
        return Some(MatchTarget {
            key: "opus",
            group: "audio",
            default_label: "Opus",
            quality: 85,
        });
    }
    if contains_phrase(&combined, "aac") {
        return Some(MatchTarget {
            key: "aac",
            group: "audio",
            default_label: "AAC",
            quality: 85,
        });
    }
    if contains_phrase(&combined, "pcm") || contains_phrase(&combined, "lpcm") {
        return Some(MatchTarget {
            key: "pcm",
            group: "audio",
            default_label: "PCM",
            quality: 85,
        });
    }

    // Audio channels (check specific layouts cleanly; avoid matching 7.1.4 into 7.1 when plain 7.1 exists).
    let channel_exact = !contains_phrase(&combined, "7 1 4")
        && !contains_phrase(&combined, "7 1 2")
        && !contains_phrase(&combined, "5 1 4")
        && !contains_phrase(&combined, "5 1 2");
    if contains_phrase(&combined, "7 1") || id == "c 71" {
        return Some(MatchTarget {
            key: "ch_7_1",
            group: "channels",
            default_label: "7.1",
            quality: if channel_exact { 90 } else { 70 },
        });
    }
    if contains_phrase(&combined, "6 1") || id == "c 61" {
        return Some(MatchTarget {
            key: "ch_6_1",
            group: "channels",
            default_label: "6.1",
            quality: 85,
        });
    }
    if contains_phrase(&combined, "5 1") || id == "c 51" {
        return Some(MatchTarget {
            key: "ch_5_1",
            group: "channels",
            default_label: "5.1",
            quality: if channel_exact { 90 } else { 70 },
        });
    }
    if contains_phrase(&combined, "2 1") {
        return Some(MatchTarget {
            key: "ch_2_1",
            group: "channels",
            default_label: "2.1",
            quality: 80,
        });
    }
    if contains_phrase(&combined, "2 0") || contains_phrase(&combined, "stereo") {
        return Some(MatchTarget {
            key: "ch_2_0",
            group: "channels",
            default_label: "2.0",
            quality: 85,
        });
    }
    if contains_phrase(&combined, "1 0") || contains_phrase(&combined, "mono") {
        return Some(MatchTarget {
            key: "ch_1_0",
            group: "channels",
            default_label: "1.0",
            quality: 85,
        });
    }

    // Video codecs.
    if contains_phrase(&combined, "av1") {
        return Some(MatchTarget {
            key: "av1",
            group: "codec",
            default_label: "AV1",
            quality: 90,
        });
    }
    if contains_phrase(&combined, "hevc")
        || contains_phrase(&combined, "x265")
        || contains_phrase(&combined, "h265")
        || contains_phrase(&combined, "h 265")
    {
        return Some(MatchTarget {
            key: "hevc",
            group: "codec",
            default_label: "HEVC",
            quality: 90,
        });
    }
    if contains_phrase(&combined, "h264")
        || contains_phrase(&combined, "x264")
        || contains_phrase(&combined, "h 264")
        || contains_phrase(&combined, "avc")
    {
        return Some(MatchTarget {
            key: "h264",
            group: "codec",
            default_label: "H.264",
            quality: 90,
        });
    }
    if contains_phrase(&combined, "vp9") {
        return Some(MatchTarget {
            key: "vp9",
            group: "codec",
            default_label: "VP9",
            quality: 85,
        });
    }
    if contains_phrase(&combined, "vc1") || contains_phrase(&combined, "vc 1") {
        return Some(MatchTarget {
            key: "vc1",
            group: "codec",
            default_label: "VC-1",
            quality: 85,
        });
    }

    // Sources (prefer unranked / canonical source badges over Tier 1..8 rank tags).
    let ranked = has_rank_suffix(&name);
    if contains_phrase(&combined, "remux") {
        return Some(MatchTarget {
            key: "remux",
            group: "source",
            default_label: "REMUX",
            quality: if ranked { 60 } else { 90 },
        });
    }
    if contains_phrase(&combined, "uhd") && contains_phrase(&combined, "blu") {
        return Some(MatchTarget {
            key: "uhd_bluray",
            group: "source",
            default_label: "UHD Blu-ray",
            quality: if ranked { 60 } else { 90 },
        });
    }
    if contains_phrase(&combined, "bluray") || contains_phrase(&combined, "blu ray") {
        return Some(MatchTarget {
            key: "bluray",
            group: "source",
            default_label: "Blu-ray",
            quality: if ranked { 60 } else { 90 },
        });
    }
    if contains_phrase(&combined, "webdl") || contains_phrase(&combined, "web dl") {
        return Some(MatchTarget {
            key: "webdl",
            group: "source",
            default_label: "WEB-DL",
            quality: if ranked { 60 } else { 90 },
        });
    }
    if contains_phrase(&combined, "webrip") || contains_phrase(&combined, "web rip") {
        return Some(MatchTarget {
            key: "webrip",
            group: "source",
            default_label: "WEBRip",
            quality: if ranked { 60 } else { 90 },
        });
    }
    if contains_phrase(&combined, "hdtv") {
        return Some(MatchTarget {
            key: "hdtv",
            group: "source",
            default_label: "HDTV",
            quality: 85,
        });
    }
    if contains_phrase(&combined, "dvd") {
        return Some(MatchTarget {
            key: "dvd",
            group: "source",
            default_label: "DVD",
            quality: 80,
        });
    }

    None
}

fn norm_tokens(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = true;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    out.trim().to_owned()
}

fn contains_phrase(padded_haystack: &str, phrase: &str) -> bool {
    let needle = format!(" {phrase} ");
    padded_haystack.contains(&needle)
}

fn matches_any(group: &str, excluded: &[&str]) -> bool {
    group.split_whitespace().any(|tok| excluded.contains(&tok))
}

fn has_rank_suffix(norm_name: &str) -> bool {
    let last = norm_name.split_whitespace().last().unwrap_or("");
    matches!(last, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8") || norm_name.contains("tier")
}

fn is_https_raster_url(raw: &str) -> bool {
    if !raw.starts_with("https://") {
        return false;
    }
    let no_query = raw.split(['?', '#']).next().unwrap_or(raw);
    let lower = no_query.to_ascii_lowercase();
    !lower.ends_with(".svg")
}

fn sanitize_label(name: &str, fallback: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(32)
        .collect();
    if cleaned.is_empty() {
        fallback.to_owned()
    } else {
        cleaned
    }
}

fn clean_hex_color(raw: Option<&str>) -> Option<String> {
    let s = raw?.trim();
    let hex = s.strip_prefix('#')?;
    if !matches!(hex.len(), 3 | 4 | 6 | 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    // Skip fully transparent Nuvio defaults (#00000000).
    if hex.len() == 8 && &hex[6..8] == "00" {
        return None;
    }
    if hex.len() == 4 && &hex[3..4] == "0" {
        return None;
    }
    Some(s.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_xperience_prism_filters_accurately() {
        let json = r#"{
            "filters": [
                { "id": "r-4k", "groupId": "gr", "name": "4K", "imageURL": "https://cdn.xperience-app.com/badges/xp_prism/r-4k.webp?v=13", "isEnabled": true },
                { "id": "q-remux", "groupId": "gq", "name": "Remux", "imageURL": "https://cdn.xperience-app.com/badges/xp_prism/q-remux.webp?v=13", "isEnabled": true },
                { "id": "v-dv", "groupId": "gv", "name": "Dolby Vision", "imageURL": "https://cdn.xperience-app.com/badges/xp_prism/v-dv.webp?v=13", "isEnabled": true },
                { "id": "v-hdr10plus", "groupId": "gv", "name": "HDR10+", "imageURL": "https://cdn.xperience-app.com/badges/xp_prism/v-hdr10plus.webp?v=13", "isEnabled": true },
                { "id": "v-hdr10", "groupId": "gv", "name": "HDR10", "imageURL": "https://cdn.xperience-app.com/badges/xp_prism/v-hdr10.webp?v=13", "isEnabled": true },
                { "id": "v-imax-enhanced", "groupId": "gv", "name": "IMAX Enhanced", "imageURL": "https://cdn.xperience-app.com/badges/xp_prism/v-imax-enhanced.webp?v=13", "isEnabled": true },
                { "id": "a-atmos-dv", "groupId": "ga", "name": "Atmos + Vision", "imageURL": "https://cdn.xperience-app.com/badges/xp_prism/a-atmos-dv.webp?v=13", "isEnabled": true },
                { "id": "a-dtsx", "groupId": "ga", "name": "DTS:X", "imageURL": "https://cdn.xperience-app.com/badges/xp_prism/a-dtsx.webp?v=13", "isEnabled": true },
                { "id": "a-dtshdma", "groupId": "ga", "name": "DTS-HD MA", "imageURL": "https://cdn.xperience-app.com/badges/xp_prism/a-dtshdma.webp?v=13", "isEnabled": true },
                { "id": "a-ddp", "groupId": "ga", "name": "DD+", "imageURL": "https://cdn.xperience-app.com/badges/xp_prism/a-ddp.webp?v=13", "isEnabled": true },
                { "id": "a-dd", "groupId": "ga", "name": "DD", "imageURL": "https://cdn.xperience-app.com/badges/xp_prism/a-dd.webp?v=13", "isEnabled": true },
                { "id": "c-71", "groupId": "gc", "name": "7.1", "imageURL": "https://cdn.xperience-app.com/badges/xp_prism/c-71.webp?v=13", "isEnabled": true },
                { "id": "co-x265", "groupId": "gco", "name": "x265", "imageURL": "https://cdn.xperience-app.com/badges/xp_prism/co-x265.webp?v=13", "isEnabled": true },
                { "id": "p-netflix", "groupId": "gp", "name": "Netflix", "imageURL": "https://cdn.xperience-app.com/badges/xp_prism/p-netflix.webp?v=13", "isEnabled": true }
            ]
        }"#;
        let parsed = parse_nuvio_pack(json).expect("valid xperience pack");
        for expected in [
            "4k",
            "remux",
            "dv",
            "hdr10plus",
            "hdr10",
            "imax_enhanced",
            "dv_atmos",
            "dtsx",
            "dtshdma",
            "ddp",
            "dd",
            "ch_7_1",
            "hevc",
        ] {
            assert!(parsed.badges.contains_key(expected), "missing {expected}");
        }
        assert!(!parsed.badges.contains_key("netflix"));
        assert!(!parsed.badges.contains_key("imax"));
    }

    #[test]
    fn handles_fr_badges_and_badger_without_dv_without_collisions() {
        let json = r##"{
            "filters": [
                { "id": "sub-en", "groupId": "subtitles", "name": "English Subtitles", "imageURL": "https://raw.githubusercontent.com/farizmohd70/FR-Badges/main/Badges/sub-en.png" },
                { "id": "sub-zh", "groupId": "subtitles", "name": "Chinese Subtitles", "imageURL": "https://raw.githubusercontent.com/farizmohd70/FR-Badges/main/Badges/sub-zh.png" },
                { "id": "dr-10bit", "groupId": "dynamic-range", "name": "10-Bit Color", "imageURL": "https://raw.githubusercontent.com/farizmohd70/FR-Badges/main/Badges/10bit.png" },
                { "id": "source-uhd-bluray", "groupId": "source", "name": "UHD Blu-ray", "imageURL": "https://raw.githubusercontent.com/farizmohd70/FR-Badges/main/Badges/source-uhd-bluray.png" },
                { "id": "source-bluray", "groupId": "source", "name": "Blu-ray / BDRip", "imageURL": "https://raw.githubusercontent.com/farizmohd70/FR-Badges/main/Badges/source-bluray.png" },
                { "id": "uuid-1", "groupId": "6ba7", "name": "HDR10+ (Without DV)", "imageURL": "https://raw.githubusercontent.com/nobnobz/Omni-Template-Bot-Bid-Raiser/main/Other/hdr10plus-no-dv.png" },
                { "id": "uuid-2", "groupId": "7c21", "name": "REMUX 1", "imageURL": "https://raw.githubusercontent.com/nobnobz/Omni-Template-Bot-Bid-Raiser/main/Other/remux-1.png" },
                { "id": "uuid-3", "groupId": "7c21", "name": "REMUX Unranked", "imageURL": "https://raw.githubusercontent.com/nobnobz/Omni-Template-Bot-Bid-Raiser/main/Other/remux-unranked.png" },
                { "id": "svg-only", "groupId": "codec", "name": "AV1", "imageURL": "https://example.com/av1.svg", "tagColor": "#1e293b", "textColor": "#ffffff" }
            ]
        }"##;
        let parsed = parse_nuvio_pack(json).expect("parse mixed filters");
        assert!(parsed.badges.contains_key("sub_zh"));
        assert!(parsed.badges.contains_key("bit10"));
        assert!(parsed.badges.contains_key("uhd_bluray"));
        assert!(parsed.badges.contains_key("bluray"));
        assert!(parsed.badges.contains_key("hdr10plus"));
        assert!(!parsed.badges.contains_key("dv"));
        assert_eq!(
            parsed.badges["remux"].image_url.as_deref(),
            Some(
                "https://raw.githubusercontent.com/nobnobz/Omni-Template-Bot-Bid-Raiser/main/Other/remux-unranked.png"
            )
        );
        // SVG image URL is stripped in favor of safe pill fallback
        assert_eq!(parsed.badges["av1"].image_url, None);
        assert_eq!(parsed.badges["av1"].bg_color.as_deref(), Some("#1e293b"));
    }
}
