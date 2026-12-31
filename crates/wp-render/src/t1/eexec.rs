//! The two ciphers of Type 1 fonts: the `eexec` section and the charstrings.

const C1: u16 = 52845;
const C2: u16 = 22719;
/// Start key of the `eexec` section.
pub const EEXEC_KEY: u16 = 55665;
/// Start key of a charstring or subroutine.
pub const CHARSTRING_KEY: u16 = 4330;

/// Decrypt `cipher` with the start key `key`; the result still begins with the random bytes
/// (4 for `eexec`, `lenIV` for charstrings).
pub fn decrypt(cipher: &[u8], key: u16) -> Vec<u8> {
    let mut r = key;
    cipher
        .iter()
        .map(|&c| {
            let plain = c ^ (r >> 8) as u8;
            r = (c as u16).wrapping_add(r).wrapping_mul(C1).wrapping_add(C2);
            plain
        })
        .collect()
}

/// The `eexec` section as stored in a file: binary, or hexadecimal text when its first four
/// bytes are all hexadecimal digits or white space.
pub fn decrypt_eexec(section: &[u8]) -> Vec<u8> {
    let is_hex = section.len() >= 4
        && section[..4]
            .iter()
            .all(|b| b.is_ascii_hexdigit() || b.is_ascii_whitespace());
    let plain = if is_hex {
        let mut bytes = Vec::with_capacity(section.len() / 2);
        let mut high: Option<u8> = None;
        for &b in section {
            let v = match b {
                b'0'..=b'9' => b - b'0',
                b'a'..=b'f' => b - b'a' + 10,
                b'A'..=b'F' => b - b'A' + 10,
                _ => continue,
            };
            match high.take() {
                Some(h) => bytes.push(h << 4 | v),
                None => high = Some(v),
            }
        }
        decrypt(&bytes, EEXEC_KEY)
    } else {
        decrypt(section, EEXEC_KEY)
    };
    plain.get(4..).map(<[u8]>::to_vec).unwrap_or_default()
}

/// A charstring or subroutine without its `len_iv` leading bytes; `len_iv < 0` means not encrypted.
pub fn decrypt_charstring(cipher: &[u8], len_iv: i32) -> Vec<u8> {
    if len_iv < 0 {
        return cipher.to_vec();
    }
    let plain = decrypt(cipher, CHARSTRING_KEY);
    plain.get(len_iv as usize..).map(<[u8]>::to_vec).unwrap_or_default()
}

/// The parts of a font file: clear text and the encrypted section, from a `.pfb` (segments
/// marked `0x80`) or a `.pfa` (text with `eexec`).
pub fn split_font_file(data: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    if data.first() == Some(&0x80) {
        let (mut clear, mut cipher) = (Vec::new(), Vec::new());
        let mut pos = 0usize;
        while pos + 2 <= data.len() && data[pos] == 0x80 {
            let kind = data[pos + 1];
            if kind == 3 {
                break;
            }
            let len_bytes = data.get(pos + 2..pos + 6)?;
            let len = u32::from_le_bytes([len_bytes[0], len_bytes[1], len_bytes[2], len_bytes[3]]);
            let start = pos + 6;
            let end = start.checked_add(usize::try_from(len).ok()?)?;
            let body = data.get(start..end)?;
            match kind {
                1 if cipher.is_empty() => clear.extend_from_slice(body),
                1 => {} // the trailer of zeros and `cleartomark`
                2 => cipher.extend_from_slice(body),
                _ => return None,
            }
            pos = end;
        }
        return (!cipher.is_empty()).then_some((clear, cipher));
    }
    let at = find(data, b"eexec")?;
    let mut start = at + 5;
    while data.get(start).is_some_and(|b| b.is_ascii_whitespace()) {
        start += 1;
    }
    Some((data[..at].to_vec(), data[start..].to_vec()))
}

pub(crate) fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encrypt(plain: &[u8], key: u16) -> Vec<u8> {
        let mut r = key;
        plain
            .iter()
            .map(|&p| {
                let c = p ^ (r >> 8) as u8;
                r = (c as u16).wrapping_add(r).wrapping_mul(C1).wrapping_add(C2);
                c
            })
            .collect()
    }

    #[test]
    fn decryption_reverses_encryption_for_both_keys() {
        let text = b"\0\0\0\0/Private 8 dict dup begin";
        assert_eq!(decrypt(&encrypt(text, EEXEC_KEY), EEXEC_KEY), text);
        assert_eq!(decrypt_eexec(&encrypt(text, EEXEC_KEY)), &text[4..]);
        let cs = [0u8, 0, 0, 0, 139, 14];
        assert_eq!(decrypt_charstring(&encrypt(&cs, CHARSTRING_KEY), 4), &[139, 14]);
        assert_eq!(decrypt_charstring(&cs, -1), &cs);
    }

    #[test]
    fn hexadecimal_sections_are_recognised() {
        let text = b"\0\0\0\0dup /Private";
        let hex: String = encrypt(text, EEXEC_KEY).iter().map(|b| format!("{b:02x}\n")).collect();
        assert_eq!(decrypt_eexec(hex.as_bytes()), &text[4..]);
    }

    #[test]
    fn pfb_segments_are_joined() {
        let mut file = vec![0x80, 1, 3, 0, 0, 0, b'a', b'b', b'c'];
        file.extend([0x80, 2, 2, 0, 0, 0, 1, 2]);
        file.extend([0x80, 2, 1, 0, 0, 0, 3]);
        file.extend([0x80, 1, 1, 0, 0, 0, b'0', 0x80, 3]);
        assert_eq!(split_font_file(&file), Some((b"abc".to_vec(), vec![1, 2, 3])));
        assert_eq!(split_font_file(b"x eexec\nAB"), Some((b"x ".to_vec(), b"AB".to_vec())));
    }
}
