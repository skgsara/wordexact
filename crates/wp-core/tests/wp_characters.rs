//! WP character sets 1, 4, 5 and 6 as WP 8.1 prints them (`docs/re/14-typography-layout-charsets.md`).

use wp_core::{
    unicode_to_wp_extended_char as to_wp, wp_extended_char_to_unicode as from_wp, Document, Token,
};

#[test]
fn characters_match_the_wp_print() {
    for (set, first, expected) in [
        (1, 0, "`·˜ˆ-/´¨¯’’’‚’°˙˝¸˛ˇ/¯˘ßĸȷÁáÂâÄäÀàÅåÆæÇçÉéÊê"),
        (1, 76, "ÃãĐđØøÕõÝýÐðÞþĂăĀāĄąĆćČčĈĉĊċĎďĚěĖėĒēĘęǴǵĞğǦǧĢģĜĝĠġĤĥĦħİiĪīĮį"),
        (1, 144, "ĹĺĽľĻļĿŀŁłŃń"),
        (1, 158, "ŇňŅņŐőŌōŒœŔŕŘřŖŗŚśŠšŞşŜŝŤťŢţŦŧŬŭŰűŪūŲųŮůŨũŴŵŶŷŹźŽžŻżŊŋ"),
        (4, 25, "¾³‛’‘‟”“–—‹›○□†‡™℠℞●◦■▪□▫"),
        (4, 56, "…$₣₢₠₤‚„⅓⅔⅛⅜⅝⅞"),
        (4, 75, "‰№–¹"),
        (5, 37, "☎✆✇✈✉☛☞✌✍✎✏✐✑✒✓✔✕✖✗✘"),
        (5, 168, "♣♦♥♠①②③"),
        (5, 226, "➢➣➤"),
        (6, 93, "□■◇◆"),
        (6, 99, "≠≢∵∴"),
    ] {
        for (i, ch) in expected.chars().enumerate() {
            let code = first + i as u8;
            assert_eq!(from_wp(set, code), Some(ch), "character {set},{code}");
        }
    }
}

#[test]
fn typed_characters_get_the_code_wp_uses() {
    for (ch, code) in [
        ('“', (4, 32)),
        ('”', (4, 31)),
        ('‘', (4, 29)),
        ('’', (4, 28)),
        ('„', (4, 63)),
        ('°', (6, 36)),
        ('Œ', (1, 166)),
        ('Š', (1, 176)),
        ('Þ', (1, 88)),
        ('ł', (1, 153)),
        ('‰', (4, 75)),
        ('✓', (5, 51)),
    ] {
        assert_eq!(to_wp(ch), Some(code), "{ch}");
    }
    // Every code that is chosen for saving must come back as the same character.
    for set in 1..15 {
        for &(_, ch) in wp_core::wp_charset_entries(set) {
            if let Some((s, n)) = to_wp(ch).filter(|_| !ch.is_ascii() && !"☆♫▶◀¦".contains(ch)) {
                assert_eq!(from_wp(s, n), Some(ch), "{ch}");
            }
        }
    }
}

#[test]
fn accents_from_a_file_show_and_are_saved_unchanged() {
    let mut d = Document::new();
    d.insert_str("52");
    d.insert_token(Token::ExtendedChar { set: 1, char_num: 14 });
    d.insert_str(" C SHIP");
    d.insert_token(Token::ExtendedChar { set: 1, char_num: 6 });
    d.insert_str("S");
    assert_eq!(d.plain_text_range(0, usize::MAX), "52° C SHIP´S");
    let bytes = d.to_wpd_bytes();
    for code in [[0xF0, 14, 1, 0xF0], [0xF0, 6, 1, 0xF0]] {
        assert!(bytes.windows(4).any(|w| w == code));
    }
}

#[test]
fn unknown_character_shows_as_a_box() {
    let t = Token::ExtendedChar { set: 12, char_num: 167 };
    assert_eq!(t.to_plain_text(), Some('□'));
}
