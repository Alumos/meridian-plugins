//! Traditional to Simplified Chinese with OpenCC's standard `t2s` dictionaries, compiled
//! into the plugin, so no model or network is involved.

use ferrous_opencc::OpenCC;
use ferrous_opencc::config::BuiltinConfig;

/// Converts every line to Simplified Chinese; non-Chinese text passes through unchanged.
pub fn to_simplified(lines: &[String]) -> Result<Vec<String>, String> {
    let cc = OpenCC::from_config(BuiltinConfig::T2s)
        .map_err(|err| format!("加载繁简词典失败：{err}"))?;
    Ok(lines.iter().map(|line| cc.convert(line)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_phrases_and_keeps_other_text() {
        let out = to_simplified(&["我們這裡說的話".to_owned(), "頭髮\nHello!".to_owned()]).unwrap();
        assert_eq!(out, vec!["我们这里说的话", "头发\nHello!"]);
    }
}
