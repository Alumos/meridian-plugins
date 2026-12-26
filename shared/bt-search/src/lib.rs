//! What the search plugins of public BT sites share: reading RSS feeds, turning a hash or a
//! `.torrent` into a magnet, and the plugin interface around a [`Site`](guest::Site).

pub mod bencode;
#[cfg(target_arch = "wasm32")]
pub mod guest;
pub mod names;
pub mod rss;

/// A release as a site lists it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Release {
    pub title: String,
    /// A magnet, or the `.torrent` it is made from once the release is taken.
    pub link: String,
    /// 40 lowercase hex digits.
    pub info_hash: Option<String>,
    pub size: Option<u64>,
    /// `None` when the site does not count them: Meridian skips releases with zero seeders.
    pub seeders: Option<u64>,
    /// RFC 3339, or RFC 2822 as in RSS feeds.
    pub published: Option<String>,
}

/// The hash as 40 lowercase hex digits.
pub fn info_hash(raw: &str) -> Option<String> {
    let raw = raw.trim();
    (raw.len() == 40 && raw.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| raw.to_ascii_lowercase())
}

/// The hash of a magnet that spells it in hex.
pub fn magnet_hash(magnet: &str) -> Option<String> {
    let at = magnet.find("urn:btih:")? + "urn:btih:".len();
    info_hash(magnet[at..].split('&').next()?)
}

pub fn magnet(hash: &str, title: &str) -> String {
    let title: String = url::form_urlencoded::byte_serialize(title.as_bytes())
        .collect::<String>()
        .replace('+', "%20");
    format!("magnet:?xt=urn:btih:{hash}&dn={title}")
}

/// Bytes in `7.6 GiB`, `7.6GB` or `568MB`; most sites count in powers of 1024 either way.
pub fn size(raw: &str) -> Option<u64> {
    bytes(raw, 1024.0)
}

/// Bytes in `7.6 GB` on a site that counts in powers of 1000.
pub fn decimal_size(raw: &str) -> Option<u64> {
    bytes(raw, 1000.0)
}

fn bytes(raw: &str, step: f64) -> Option<u64> {
    let raw = raw.trim();
    let unit = raw.find(|c: char| c.is_ascii_alphabetic())?;
    let number: f64 = raw[..unit].trim().parse().ok()?;
    let power = match raw[unit..].to_ascii_uppercase().as_str() {
        "B" => 0,
        "KB" | "KIB" => 1,
        "MB" | "MIB" => 2,
        "GB" | "GIB" => 3,
        "TB" | "TIB" => 4,
        _ => return None,
    };
    let bytes = number * step.powi(power);
    (bytes >= 1.0).then_some(bytes as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    fn magnets_keep_hash_and_title() {
        let link = magnet(HASH, "[组] 片名 & 01");
        assert_eq!(
            link,
            format!(
                "magnet:?xt=urn:btih:{HASH}&dn=%5B%E7%BB%84%5D%20%E7%89%87%E5%90%8D%20%26%2001"
            )
        );
        assert_eq!(magnet_hash(&link).as_deref(), Some(HASH));
        assert_eq!(info_hash(&HASH.to_uppercase()).as_deref(), Some(HASH));
        assert_eq!(magnet_hash("magnet:?xt=urn:btih:ABC"), None);
        assert_eq!(magnet_hash("magnet:?dn=x"), None);
    }

    #[test]
    fn sizes_are_read_in_every_spelling() {
        assert_eq!(size("1.5 GiB"), Some(1_610_612_736));
        assert_eq!(size("1.5GB"), Some(1_610_612_736));
        assert_eq!(size(" 568MB "), Some(595_591_168));
        assert_eq!(decimal_size("1.5 GB"), Some(1_500_000_000));
        assert_eq!(size("-"), None);
        assert_eq!(size("0 B"), None);
    }
}
