use sha1::{Digest, Sha1};

fn bytes<'a>(input: &'a [u8], at: &mut usize) -> Option<&'a [u8]> {
    let start = *at;
    while input.get(*at).is_some_and(u8::is_ascii_digit) {
        *at += 1;
    }
    if *at == start || input.get(*at) != Some(&b':') {
        return None;
    }
    let len = std::str::from_utf8(&input[start..*at])
        .ok()?
        .parse::<usize>()
        .ok()?;
    let start = *at + 1;
    let end = start.checked_add(len)?;
    let data = input.get(start..end)?;
    *at = end;
    Some(data)
}

fn skip(input: &[u8], at: &mut usize, depth: u8) -> Option<()> {
    if depth > 32 {
        return None;
    }
    match *input.get(*at)? {
        b'i' => {
            *at += 1;
            if input.get(*at) == Some(&b'-') {
                *at += 1;
            }
            let from = *at;
            while input.get(*at).is_some_and(u8::is_ascii_digit) {
                *at += 1;
            }
            if from == *at || input.get(*at) != Some(&b'e') {
                return None;
            }
            *at += 1;
        }
        kind @ (b'd' | b'l') => {
            *at += 1;
            while *input.get(*at)? != b'e' {
                if kind == b'd' {
                    bytes(input, at)?;
                }
                skip(input, at, depth + 1)?;
            }
            *at += 1;
        }
        b'0'..=b'9' => {
            bytes(input, at)?;
        }
        _ => return None,
    }
    Some(())
}

pub fn info_hash(input: &[u8]) -> Option<String> {
    if input.first() != Some(&b'd') || input.len() > 1024 * 1024 {
        return None;
    }
    let mut at = 1;
    let mut info = None;
    while *input.get(at)? != b'e' {
        let key = bytes(input, &mut at)?;
        let start = at;
        skip(input, &mut at, 0)?;
        if key == b"info" {
            if info.is_some() || input[start] != b'd' {
                return None;
            }
            info = Some(&input[start..at]);
        }
    }
    if at + 1 != input.len() {
        return None;
    }
    Some(hex::encode(Sha1::digest(info?)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hashes_exact_original_info_dictionary() {
        assert_eq!(
            info_hash(b"d8:announce3:url4:infod4:name4:teste e").as_deref(),
            None
        );
        assert_eq!(
            info_hash(b"d8:announce3:url4:infod4:name4:testee").as_deref(),
            Some("1ade8a1a581f338e4fce4ce784da3f7d03f81f3a")
        );
        assert!(info_hash(b"d4:infode4:infodee").is_none());
    }
}
