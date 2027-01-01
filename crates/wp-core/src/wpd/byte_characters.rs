//! Which characters the bytes `0x01..=0x7F` of a text stand for.
//!
//! They normally mean ASCII and some accented letters. A file can give them other meanings in a
//! packet of type `0x06`; WP writes one for Cyrillic text, where `0x01` is character 0 of set 10
//! and ASCII takes four bytes. Checked against WP 8.1's print output, see
//! `docs/re/27-line-breaking.md`.

use super::prefix::WpdPrefix;
use crate::codes::{Token, WP_INTL_SHORTHANDS};
use crate::wp_charsets::unicode_to_wp_extended_char;
use std::borrow::Cow;

pub(crate) const PACKET_BYTE_CHARACTERS: u8 = 0x06;
const BYTES: usize = 0x7F;

/// Number and set of the character for each byte from `0x01`.
#[derive(Debug, Clone)]
pub struct ByteCharacters([[u8; 2]; BYTES]);

impl ByteCharacters {
    /// The table a file brings along.
    pub fn of(prefix: &WpdPrefix) -> Option<Self> {
        let data = &prefix.packets.iter().find(|p| p.packet_type == PACKET_BYTE_CHARACTERS)?.data;
        // Size, two bytes, a language, where the table starts, its name.
        let at = usize::from(u16::from_le_bytes([*data.get(5)?, *data.get(6)?]));
        let table = data.get(at..at + 2 * BYTES)?;
        let mut characters = [[0; 2]; BYTES];
        for (entry, bytes) in characters.iter_mut().zip(table.chunks_exact(2)) {
            entry.copy_from_slice(bytes);
        }
        Some(Self(characters))
    }

    /// Give freshly decoded text its meaning.
    pub fn decode(&self, tokens: &mut [Token]) {
        for tok in tokens {
            let Token::Char(ch) = *tok else { continue };
            if let Some([char_num, set]) = byte_of(ch).map(|b| self.0[usize::from(b) - 1]) {
                *tok = match char_num {
                    0x21..=0x7E if set == 0 => Token::Char(char::from(char_num)),
                    _ => Token::ExtendedChar { set, char_num },
                };
            }
        }
    }

    /// The token whose usual encoding stands for `tok` in this file.
    pub fn encode<'a>(&self, tok: &'a Token) -> Cow<'a, Token> {
        let character = match *tok {
            Token::ExtendedChar { set, char_num } => [char_num, set],
            Token::Char(ch) if ch.is_ascii_graphic() => [ch as u8, 0],
            Token::Char(ch) => match unicode_to_wp_extended_char(ch) {
                Some((set, char_num)) => [char_num, set],
                None => return Cow::Borrowed(tok),
            },
            _ => return Cow::Borrowed(tok),
        };
        Cow::Owned(match self.0.iter().position(|c| *c == character) {
            Some(at) => Token::Char(char_of(at as u8 + 1)),
            None => Token::ExtendedChar { set: character[1], char_num: character[0] },
        })
    }
}

fn char_of(byte: u8) -> char {
    match WP_INTL_SHORTHANDS.get(usize::from(byte) - 1) {
        Some(&ch) => ch,
        None => char::from(byte),
    }
}

fn byte_of(ch: char) -> Option<u8> {
    match WP_INTL_SHORTHANDS.iter().position(|&c| c == ch) {
        Some(at) => Some(at as u8 + 1),
        None => (ch > ' ' && ch.is_ascii()).then_some(ch as u8),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cyrillic_bytes_survive_and_ascii_is_written_in_full() {
        let mut table = [[0u8; 2]; BYTES];
        for (i, entry) in table.iter_mut().enumerate() {
            *entry = [i as u8, 10];
        }
        let map = ByteCharacters(table);
        let bytes = [0x2B, 0x0C, 0x80, 0x42, 0xF0, b'T', 0x00, 0xF0, 0xCC, 0x7F];
        let mut tokens = super::super::decode_document_area(&bytes).unwrap();
        map.decode(&mut tokens);
        assert_eq!(tokens[0], Token::ExtendedChar { set: 10, char_num: 0x2A });
        let encode = |tokens: &[Token]| {
            let tokens: Vec<Token> = tokens.iter().map(|t| map.encode(t).into_owned()).collect();
            super::super::encode_document_area(&tokens)
        };
        assert_eq!(encode(&tokens), bytes);
        assert_eq!(encode(&[Token::Char('T'), Token::Char('é')]), [0xF0, b'T', 0, 0xF0, 0xF0, 41, 1, 0xF0]);
    }

    /// Text typed into a note or header, or a date or number brought up to date, is ASCII in a file
    /// whose bytes are Cyrillic.
    #[test]
    fn new_text_of_notes_keeps_its_characters() {
        let mut doc = crate::document::Document::new();
        let mut data = vec![0, 0, 0, 0, 0, 7, 0];
        data.extend((0..BYTES).flat_map(|i| [i as u8, 10]));
        let prefix = doc.ensure_wpd_prefix_mut();
        prefix.append_packet(0, PACKET_BYTE_CHARACTERS, 1, data);
        let text = [Token::ExtendedChar { set: 10, char_num: 0x2A }, Token::Char('T')];
        let pid = prefix.add_subdocument_packet(&text);
        let read = |doc: &crate::document::Document| -> Vec<Option<String>> {
            doc.subdocument_tokens(pid).unwrap().iter().map(|t| t.to_plain_text().map(String::from)).collect()
        };
        let shown = read(&doc);
        assert_eq!(shown[1].as_deref(), Some("T"));
        let tokens = doc.subdocument_tokens(pid).unwrap();
        assert!(doc.ensure_wpd_prefix_mut().update_subdocument_packet(pid, &tokens));
        assert_eq!(read(&doc), shown);
    }
}
