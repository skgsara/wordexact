//! Tools > Language: the language of the text, switching the writing tools off for a part of it,
//! and Character Mapping. Read from files made in live WP 8.1 (docs/re/40-tools-menu.md).

use crate::codes::{RawVariableFunction, Token};
use crate::document::Document;
use crate::wp_charsets::unicode_to_wp_extended_char;
use crate::wpd::byte_characters::PACKET_BYTE_CHARACTERS;
use crate::wpd::PACKET_SUBDOCUMENT;

/// A language: its name in WP's dialog, its code, and the names of free word lists for it (those
/// of hunspell, in the folder of the system or the person).
pub struct Language {
    pub name: &'static str,
    pub code: [u8; 2],
    pub lists: &'static [&'static str],
}

const fn language(name: &'static str, code: &[u8; 2], lists: &'static [&'static str]) -> Language {
    Language { name, code: *code, lists }
}

/// WP's list, in its order.
pub const LANGUAGES: [Language; 32] = [
    language("Afrikaans", b"AF", &["af_ZA", "af"]),
    language("Catalan", b"CA", &["ca_ES", "ca"]),
    language("Croatian", b"HR", &["hr_HR"]),
    language("Czech", b"CZ", &["cs_CZ"]),
    language("Danish", b"DK", &["da_DK"]),
    language("Dutch", b"NL", &["nl_NL", "nl"]),
    language("English-Australia", b"OZ", &["en_AU"]),
    language("English-Canada", b"CE", &["en_CA"]),
    language("English-U.K.", b"UK", &["en_GB"]),
    language("English-U.S.", b"US", &["en_US"]),
    language("Finnish", b"SU", &["fi_FI", "fi"]),
    language("French-Canada", b"CF", &["fr_CA", "fr_FR", "fr"]),
    language("French-National", b"FR", &["fr_FR", "fr"]),
    language("Galician", b"GA", &["gl_ES"]),
    language("German-National", b"DE", &["de_DE", "de_DE_frami"]),
    language("German-Switzerland", b"SD", &["de_CH", "de_CH_frami"]),
    language("Greek", b"GR", &["el_GR"]),
    language("Hungarian", b"MA", &["hu_HU"]),
    language("Icelandic", b"IS", &["is_IS", "is"]),
    language("Italian", b"IT", &["it_IT"]),
    language("Japanese", b"JP", &[]),
    language("Norwegian", b"NO", &["nb_NO", "no_NO"]),
    language("Polish", b"PL", &["pl_PL"]),
    language("Portuguese-Brazil", b"BR", &["pt_BR"]),
    language("Portuguese-Portugal", b"PO", &["pt_PT"]),
    language("Russian", b"RU", &["ru_RU"]),
    language("Slovak", b"SL", &["sk_SK"]),
    language("Slovenian", b"SO", &["sl_SI"]),
    language("Spanish", b"ES", &["es_ES", "es"]),
    language("Swedish", b"SV", &["sv_SE"]),
    language("Turkish", b"TR", &["tr_TR"]),
    language("Ukrainian", b"YK", &["uk_UA"]),
];

pub const US_ENGLISH: [u8; 2] = *b"US";

/// Whether the words of wordexact, and its rules for grammar and hyphenation, are for this language.
/// `XX` is WP's "other", which it treats like the language of the program.
pub fn is_english(code: [u8; 2]) -> bool {
    matches!(&code, b"US" | b"UK" | b"OZ" | b"CE" | b"XX")
}

pub fn language_by_code(code: &str) -> Option<&'static Language> {
    LANGUAGES.iter().find(|l| code.trim().eq_ignore_ascii_case(std::str::from_utf8(&l.code).unwrap_or_default()))
}

/// A two-letter code from what was typed.
pub fn code_from_text(text: &str) -> Option<[u8; 2]> {
    let text = text.trim().to_ascii_uppercase();
    <[u8; 2]>::try_from(text.as_bytes()).ok().filter(|c| c.iter().all(u8::is_ascii_alphabetic))
}

/// The signs for decimals and thousands.
fn number_signs(code: [u8; 2]) -> [u16; 2] {
    let (decimal, thousand) = match &code {
        b"US" | b"UK" | b"OZ" | b"CE" | b"JP" | b"XX" => ('.', ','),
        b"SD" => ('.', '\''),
        _ => (',', '.'),
    };
    [decimal as u16, thousand as u16]
}

/// The language from here on, `0xD4 0x1C`: the new code, then the old one with its number signs.
pub fn language_code(new: [u8; 2], old: [u8; 2]) -> RawVariableFunction {
    let mut body = vec![0, 2, 0, new[0], new[1], old[0], old[1]];
    body.extend(number_signs(old).into_iter().flat_map(u16::to_le_bytes));
    RawVariableFunction::new(0xD4, 0x1C, body)
}

/// Writing tools off (`true`) or on from here, `0xD4 0x2D`.
pub fn writing_tools_code(off: bool) -> RawVariableFunction {
    RawVariableFunction::new(0xD4, 0x2D, vec![0, 1, 0, u8::from(off), u8::from(!off)])
}

/// Language and writing tools at a place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Writing {
    pub language: [u8; 2],
    pub tools_off: bool,
}

impl Default for Writing {
    fn default() -> Self {
        Self { language: US_ENGLISH, tools_off: false }
    }
}

impl Writing {
    /// Go on behind `tok`.
    pub fn pass(&mut self, tok: &Token) {
        let Token::RawVariable(rv) = tok else { return };
        if let Some(language) = rv.language() {
            self.language = language;
        } else if let Some(off) = rv.writing_tools_off() {
            self.tools_off = off;
        }
    }
}

/// Which characters the single bytes of the text stand for in the file (Character Mapping). Greek
/// and Cyrillic letters then take one byte instead of four; what is shown stays the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CharacterMap {
    UsAscii,
    Cyrillic,
    Greek,
}

impl CharacterMap {
    pub const ALL: [Self; 3] = [Self::UsAscii, Self::Cyrillic, Self::Greek];

    pub fn name(self) -> &'static str {
        match self {
            Self::UsAscii => "US ASCII",
            Self::Cyrillic => "Cyrillic",
            Self::Greek => "Greek",
        }
    }

    /// Our own order of the characters: the letters first, then digits and marks. A file brings
    /// its table along, so any order can be read.
    fn packet(self) -> Option<Vec<u8>> {
        let letters: String = match self {
            Self::UsAscii => return None,
            Self::Greek => "ΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡΣΤΥΦΧΨΩαβγδεζηθικλμνξοπρστυφχψωςάέήίόύώΆΈΉΊΌΎΏϊϋ".into(),
            Self::Cyrillic => ('А'..='я').chain("ЁёЄєІіЇїЎўҐґЂђЃѓЅѕЈјЉљЊњЋћЌќЏџ".chars()).collect(),
        };
        let marks = "0123456789.,;:!?'\"()-/%&*+=«»";
        let mut table: Vec<[u8; 2]> = Vec::new();
        let others = marks.chars().chain('a'..='z').chain('A'..='Z').chain("@#$<>[]{}_|\\^~`".chars());
        for c in letters.chars().chain(others) {
            let Some(entry) = unicode_to_wp_extended_char(c).map(|(set, n)| [n, set]).or((c.is_ascii_graphic()).then_some([c as u8, 0])) else {
                continue;
            };
            if !table.contains(&entry) && table.len() < 127 {
                table.push(entry);
            }
        }
        table.resize(127, [b' ', 0]);
        let name: Vec<u8> = self.name().encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        let at = 7 + name.len();
        let mut data = ((at + 254) as u16).to_le_bytes().to_vec();
        data.extend([0, 7, 0]);
        data.extend((at as u16).to_le_bytes());
        data.extend(name);
        data.extend(table.into_iter().flatten());
        Some(data)
    }
}

impl Document {
    /// Language and writing tools in force at `at`.
    pub fn writing_at(&self, at: usize) -> Writing {
        let mut now = Writing::default();
        let (mut language, mut tools) = (false, false);
        for i in (0..at.min(self.tokens().len())).rev() {
            let Some(tok) = self.tokens().get(i) else { break };
            let Token::RawVariable(rv) = tok else { continue };
            if let (Some(l), false) = (rv.language(), language) {
                (now.language, language) = (l, true);
            }
            if let (Some(off), false) = (rv.writing_tools_off(), tools) {
                (now.tools_off, tools) = (off, true);
            }
            if language && tools {
                break;
            }
        }
        now
    }

    /// Tools > Language > Settings at the cursor, or for the tokens `selected`, behind which the
    /// old settings return as WP does it.
    pub fn set_writing(&mut self, new: Writing, selected: Option<(usize, usize)>) {
        let (from, mut to) = selected.unwrap_or((self.cursor(), self.cursor()));
        let (before, behind) = (self.writing_at(from), self.writing_at(to));
        let codes = |new: Writing, old: Writing| {
            let mut out = Vec::new();
            if new.language != old.language {
                out.push(Token::RawVariable(language_code(new.language, old.language)));
            }
            if new.tools_off != old.tools_off {
                out.push(Token::RawVariable(writing_tools_code(new.tools_off)));
            }
            out
        };
        if to > from {
            // Codes inside would end the new settings early. Where the writing tools stay as they
            // are, it is the language that was chosen, also if the block begins in it.
            let (tools, language) = (new.tools_off != before.tools_off, new.language != before.language);
            for at in (from..to).rev() {
                let inside = matches!(self.tokens().get(at), Some(Token::RawVariable(rv)) if ((language || !tools) && rv.language().is_some())
                    || (tools && rv.writing_tools_off().is_some()));
                if inside {
                    self.delete_range(at, at + 1);
                    to -= 1;
                }
            }
        }
        let start = codes(new, before);
        if to > from {
            self.set_cursor(to);
            self.insert_tokens(&codes(behind, new));
        }
        self.set_cursor(from);
        self.insert_tokens(&start);
    }

    /// The name of the table in Character Mapping.
    pub fn character_map(&self) -> String {
        let data = self.wpd_prefix().and_then(|p| p.packets.iter().find(|p| p.packet_type == PACKET_BYTE_CHARACTERS)).map(|p| &p.data[..]);
        let name = data.and_then(|d| {
            let at = usize::from(u16::from_le_bytes([*d.get(3)?, *d.get(4)?]));
            let units: Vec<u16> = d.get(at..)?.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|u| *u != 0).collect();
            String::from_utf16(&units).ok()
        });
        name.unwrap_or_else(|| CharacterMap::UsAscii.name().into())
    }

    /// Tools > Language > Character Mapping. The text of notes, headers and styles is written anew.
    pub fn set_character_map(&mut self, map: CharacterMap) {
        if self.character_map() == map.name() {
            return;
        }
        self.snapshot_prefix_replace_if_capturing();
        let prefix = self.ensure_wpd_prefix_mut();
        let pids = prefix.packets.iter().filter(|p| p.packet_type == PACKET_SUBDOCUMENT).map(|p| p.id);
        let texts: Vec<(u16, Vec<Token>)> = pids.filter_map(|pid| Some((pid, prefix.subdocument_tokens(pid)?))).collect();
        prefix.clear_packets(&[PACKET_BYTE_CHARACTERS]);
        if let Some(data) = map.packet() {
            prefix.append_packet(0, PACKET_BYTE_CHARACTERS, 1, data);
        }
        for (pid, tokens) in texts {
            prefix.update_subdocument_packet(pid, &tokens);
        }
        self.mark_prefix_dirty();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(doc: &Document) -> Vec<u8> {
        doc.to_wpd_bytes()
    }

    /// The bytes live WP 8.1 wrote for Language ("DE"), then ("US"), and for Disable Writing Tools.
    #[test]
    fn codes_are_those_of_wp() {
        let bytes = |v: RawVariableFunction| crate::wpd::encode_document_area(&[Token::RawVariable(v)]);
        let de = [0xD4, 0x1C, 0x12, 0, 0, 2, 0, 0x44, 0x45, 0x55, 0x53, 0x2E, 0, 0x2C, 0, 0x12, 0, 0xD4];
        let us = [0xD4, 0x1C, 0x12, 0, 0, 2, 0, 0x55, 0x53, 0x44, 0x45, 0x2C, 0, 0x2E, 0, 0x12, 0, 0xD4];
        assert_eq!(bytes(language_code(*b"DE", *b"US")), de);
        assert_eq!(bytes(language_code(*b"US", *b"DE")), us);
        assert_eq!(bytes(writing_tools_code(true)), [0xD4, 0x2D, 0x0C, 0, 0, 1, 0, 1, 0, 0x0C, 0, 0xD4]);
    }

    #[test]
    fn a_selection_gets_its_language_and_the_old_one_returns() {
        let mut doc = Document::new();
        doc.insert_str("one zwei three");
        let from = doc.min_cursor() + 4;
        doc.set_writing(Writing { language: *b"DE", tools_off: false }, Some((from, from + 4)));
        let doc = Document::from_wpd_bytes(&saved(&doc)).unwrap();
        assert!(doc.reveal_codes_string().ends_with("one [Lang]zwei[Lang] three"), "{}", doc.reveal_codes_string());
        let end = doc.tokens().len();
        assert_eq!((doc.writing_at(end - 8).language, doc.writing_at(end).language), (*b"DE", *b"US"));
    }

    #[test]
    fn greek_takes_one_byte_for_a_letter_and_reads_the_same() {
        let mut doc = Document::new();
        doc.insert_str(&"Καλημέρα κόσμε, 123 words. ".repeat(20));
        let text = doc.plain_text();
        let long = saved(&doc).len();
        doc.set_character_map(CharacterMap::Greek);
        let bytes = saved(&doc);
        assert!(bytes.len() + 300 < long, "{} {long}", bytes.len());
        let mut doc = Document::from_wpd_bytes(&bytes).unwrap();
        assert_eq!((doc.plain_text(), doc.character_map()), (text.clone(), "Greek".into()));
        doc.set_character_map(CharacterMap::UsAscii);
        assert!(saved(&doc).len() <= long + 14, "one empty entry may stay");
        assert_eq!(Document::from_wpd_bytes(&saved(&doc)).unwrap().plain_text(), text);
    }

    /// Foreign text is read with the list of its language, or not at all.
    #[test]
    fn the_writing_tools_follow_the_language() {
        let dir = std::env::temp_dir().join(format!("wx_lists_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("de_DE.dic"), "2\nhaus\nzwei\n").unwrap();
        let mut doc = Document::new();
        doc.insert_str("A hoouse. He have ");
        doc.set_writing(Writing { language: *b"DE", tools_off: false }, None);
        doc.move_cursor_doc_end();
        doc.insert_str("zwei hauss, he have ");
        doc.set_writing(Writing { language: *b"FR", tools_off: false }, None);
        doc.move_cursor_doc_end();
        doc.insert_str("maisson ");
        doc.set_writing(Writing { language: *b"US", tools_off: true }, None);
        doc.move_cursor_doc_end();
        doc.insert_str("hoouse");
        let words = |list: &crate::SpellDictionary| -> Vec<String> { list.check_document(&doc).into_iter().map(|i| i.word).collect() };
        let mut list = crate::SpellDictionary::new();
        assert_eq!(words(&list), ["hoouse"]);
        list = crate::SpellDictionary::new();
        list.list_folders.push(dir.clone());
        assert_eq!(words(&list), ["hoouse", "hauss", "he", "have"]);
        let found = crate::grammar::check_grammar(&doc, 0..usize::MAX, &Default::default());
        assert_eq!(found.iter().map(|i| &i.text[..]).collect::<Vec<_>>(), ["have"]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
