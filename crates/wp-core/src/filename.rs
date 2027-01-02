//! The file name code of WP 8.1 (Insert > Other > Filename, Path and Filename).
//!
//! Read from files written by the live program (docs/re/31-filename-code.md): a `0xD4 0x2E`
//! code that holds the name, the name again as text, and a `0xD4 0x2F` end code. The first code
//! refers to a prefix packet of type `0x65` whose ten bytes were the same in every file made.
//! WP writes the current name into the pair whenever it opens or saves the document.

use crate::codes::{RawVariableFunction, Token};

/// Prefix packet the file name code refers to.
pub const PACKET_FILENAME: u8 = 0x65;

/// Content of that packet in every file WP 8.1 wrote.
pub const PACKET_FILENAME_DATA: [u8; 10] = [0x01, 0, 0x0A, 0, 0, 0, 0x01, 0, 0, 0];

const SUB_ON: u8 = 0x2E;
const SUB_OFF: u8 = 0x2F;

/// A name longer than this is not WP's; the pair is left alone.
const MAX_NAME_TOKENS: usize = 4096;

fn is_code(tok: &Token, subgroup: u8) -> bool {
    matches!(tok, Token::RawVariable(rv) if rv.group == 0xD4 && rv.subgroup == subgroup)
}

/// The code that starts a file name: the packet it refers to, whether the path is shown, and
/// the name as it stood when the file was written.
pub fn filename_on_code(pid: u16, with_path: bool, shown: &str) -> RawVariableFunction {
    let name: Vec<u8> = shown.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut body = vec![0x83, 0x01];
    body.extend(pid.to_le_bytes());
    body.extend(1u16.to_le_bytes());
    body.push(u8::from(with_path));
    body.extend((name.len() as u16).to_le_bytes());
    body.extend(name);
    RawVariableFunction::new(0xD4, SUB_ON, body)
}

/// The codes of a file name showing `shown`.
pub fn filename_tokens(pid: u16, with_path: bool, shown: &str) -> Vec<Token> {
    let mut out = vec![Token::RawVariable(filename_on_code(pid, with_path, shown))];
    out.extend(shown.chars().map(Token::Char));
    out.push(Token::RawVariable(RawVariableFunction::new(0xD4, SUB_OFF, vec![0x03, 0, 0])));
    out
}

/// What a file name code holds: whether it shows the path, and the stored name.
pub fn filename_code(rv: &RawVariableFunction) -> Option<(bool, String)> {
    if rv.group != 0xD4 || rv.subgroup != SUB_ON {
        return None;
    }
    let (nd, del) = rv.non_deletable_and_deletable()?;
    let with_path = *nd.first()? != 0;
    let len = usize::from(u16::from_le_bytes([*del.first()?, *del.get(1)?]));
    let units = del.get(2..2 + len)?.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c));
    Some((with_path, char::decode_utf16(units).map(|c| c.unwrap_or('\u{FFFD}')).collect()))
}

/// What a file name code shows for a document stored at `path`.
pub fn shown_name(path: &str, with_path: bool) -> &str {
    if with_path {
        path
    } else {
        path.rsplit(['/', '\\']).next().unwrap_or(path)
    }
}

/// File names in `tokens` that differ from `path`: the index of the start code, the range of
/// the shown text, and the code and text that belong there.
pub fn outdated_filenames<'a>(
    tokens: impl Iterator<Item = &'a Token>,
    path: &str,
) -> Vec<(usize, std::ops::Range<usize>, RawVariableFunction, String)> {
    let mut open: Option<(usize, bool, u16, String, String)> = None;
    let mut out = Vec::new();
    for (i, tok) in tokens.enumerate() {
        if let Token::RawVariable(rv) = tok {
            if let Some((with_path, stored)) = filename_code(rv) {
                let pid = rv.prefix_ids().first().copied().unwrap_or(0);
                open = Some((i, with_path, pid, stored, String::new()));
                continue;
            }
        }
        if is_code(tok, SUB_OFF) {
            if let Some((start, with_path, pid, stored, text)) = open.take() {
                let new = shown_name(path, with_path);
                if stored != new || text != new {
                    out.push((start, start + 1..i, filename_on_code(pid, with_path, new), new.to_string()));
                }
            }
        } else if let Some((start, .., text)) = &mut open {
            match tok.to_plain_text() {
                Some(c) if !tok.is_line_break() && i - *start <= MAX_NAME_TOKENS => text.push(c),
                // The end code belongs to the same line; anything else is a broken pair.
                _ => open = None,
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;

    /// The two codes as WP 8.1 wrote them into `/out/fn0.wpd` (the name alone, then with its
    /// path), without the code and size bytes around the body.
    const WP_NAME: &[u8] = &[
        0x83, 0x01, 0x0A, 0x00, 0x01, 0x00, 0x00, 0x0E, 0x00, 0x66, 0x00, 0x6E, 0x00, 0x30, 0x00,
        0x2E, 0x00, 0x77, 0x00, 0x70, 0x00, 0x64, 0x00,
    ];
    const WP_PATH: &[u8] = &[
        0x83, 0x01, 0x0A, 0x00, 0x01, 0x00, 0x01, 0x18, 0x00, 0x2F, 0x00, 0x6F, 0x00, 0x75, 0x00,
        0x74, 0x00, 0x2F, 0x00, 0x66, 0x00, 0x6E, 0x00, 0x30, 0x00, 0x2E, 0x00, 0x77, 0x00, 0x70,
        0x00, 0x64, 0x00,
    ];

    #[test]
    fn the_code_is_written_byte_for_byte_as_wp_writes_it() {
        assert_eq!(filename_on_code(10, false, "fn0.wpd").body, WP_NAME);
        assert_eq!(filename_on_code(10, true, "/out/fn0.wpd").body, WP_PATH);
        // In a document without a name WP writes both codes with an empty name (packet 4 there).
        assert_eq!(filename_on_code(4, false, "").body, [0x83, 0x01, 0x04, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00]);
        assert_eq!(filename_on_code(4, true, "").body, [0x83, 0x01, 0x04, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00]);
        let wp = RawVariableFunction::new(0xD4, 0x2E, WP_PATH.to_vec());
        assert_eq!(filename_code(&wp), Some((true, "/out/fn0.wpd".to_string())));
        assert_eq!(wp.prefix_ids(), [10]);
    }

    #[test]
    fn inserting_writes_the_pair_and_its_packet_once() {
        let mut doc = Document::new();
        doc.insert_str("Name: ");
        doc.insert_filename(false, Some("/home/u/letter.wpd"));
        doc.insert_str(" Path: ");
        doc.insert_filename(true, Some("/home/u/letter.wpd"));
        assert_eq!(doc.plain_text(), "Name: letter.wpd Path: /home/u/letter.wpd");
        let codes = doc.reveal_codes_string();
        assert!(codes.contains("[Filename]letter.wpd"), "{codes}");
        let packets: Vec<_> = doc
            .wpd_prefix()
            .expect("a prefix")
            .packets
            .iter()
            .filter(|p| p.packet_type == PACKET_FILENAME)
            .collect();
        assert_eq!(packets.len(), 1, "both codes share one packet, as in WP's file");
        assert_eq!(packets[0].data, PACKET_FILENAME_DATA);
        let pid = packets[0].id;
        let refs: Vec<u16> = doc
            .tokens()
            .iter()
            .filter_map(|t| match t {
                Token::RawVariable(rv) if filename_code(rv).is_some() => rv.prefix_ids().first().copied(),
                _ => None,
            })
            .collect();
        assert_eq!(refs, [pid, pid]);
    }

    #[test]
    fn the_name_follows_the_file_as_in_wp() {
        let mut doc = Document::new();
        doc.insert_filename(false, None);
        doc.insert_str(" | ");
        doc.insert_filename(true, None);
        assert_eq!(doc.plain_text(), " | ", "an unnamed document shows nothing");
        assert_eq!(doc.refresh_filenames("/work/renamed.wpd"), 2);
        assert_eq!(doc.plain_text(), "renamed.wpd | /work/renamed.wpd");
        assert_eq!(doc.refresh_filenames("/work/renamed.wpd"), 0, "nothing to do the second time");
        // Saved and read again, the codes are still found and still follow the name.
        let mut again = Document::from_wpd_bytes(&doc.to_wpd_bytes()).expect("the same file");
        assert_eq!(again.plain_text(), "renamed.wpd | /work/renamed.wpd");
        assert_eq!(again.refresh_filenames("C:\\docs\\b.wpd"), 2);
        assert_eq!(again.plain_text(), "b.wpd | C:\\docs\\b.wpd");
    }
}
