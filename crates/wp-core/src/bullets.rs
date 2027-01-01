//! The list of Insert > Bullets & Numbering: the paragraph styles WP 8.1 makes for a bullet or number,
//! read from the files it wrote for each entry (docs/re/42-menu-gate.md).

use crate::codes::{CounterCode, PageNumberMethod, RawVariableFunction, Token};
use crate::document::Document;
use crate::outline::OutlinePreset;
use crate::wpd::{CounterPacketDef, StyleKind};

/// What an entry puts in front of the paragraph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BulletKind {
    /// A character of WP's sets: set and number.
    Character(u8, u8),
    /// A number with the name of its style and counter.
    Number(PageNumberMethod, &'static str),
    /// The outline style Paragraph, `1.`, `a.`, `i.` and so on by level.
    Paragraph,
}

/// The entries behind `<None>`: name, sample, kind.
pub const BULLETS: [(&str, &str, BulletKind); 11] = [
    ("Small Circle", "\u{2022}", BulletKind::Character(6, 0x22)),
    ("Large Circle", "\u{25CF}", BulletKind::Character(4, 0x00)),
    ("Diamond", "\u{25C6}", BulletKind::Character(6, 0x60)),
    ("Square", "\u{25A0}", BulletKind::Character(4, 0x02)),
    ("Triangle", "\u{25B8}", BulletKind::Character(6, 0x1B)),
    ("Numbers", "1,2,3,...", BulletKind::Number(PageNumberMethod::Arabic, "1,2,3,")),
    ("Uppercase Roman", "I,II,...", BulletKind::Number(PageNumberMethod::UpperRoman, "I,II,")),
    ("Uppercase Letters", "A,B,...", BulletKind::Number(PageNumberMethod::UpperAlpha, "A,B,")),
    ("Lowercase Roman", "i,ii,iii,...", BulletKind::Number(PageNumberMethod::LowerRoman, "i,ii,iii,")),
    ("Lowercase Letters", "a,b,c,...", BulletKind::Number(PageNumberMethod::LowerAlpha, "a,b,c,")),
    ("Paragraph Numbers", "1.,2.,...", BulletKind::Paragraph),
];

impl Document {
    /// Give the paragraph at the cursor the entry `which` of [`BULLETS`]. `start` sets the number it begins
    /// with; `level` is for Paragraph Numbers. With `go_on` Enter begins the next item.
    pub fn insert_bullet_style(&mut self, which: usize, start: Option<u16>, level: u8, go_on: bool) {
        let Some(&(description, _, kind)) = BULLETS.get(which) else { return };
        let indent = Token::RawVariable(RawVariableFunction::hard_left_indent());
        if kind == BulletKind::Paragraph {
            self.insert_outline_define(OutlinePreset::Paragraph, None);
            return self.insert_outline_item(level.clamp(1, 8), false, "1.");
        }
        self.snapshot_prefix_replace_if_capturing();
        let prefix = self.ensure_wpd_prefix_mut();
        let (name, on, counter) = match kind {
            BulletKind::Number(method, name) => {
                let pid = prefix.counter_by_name(name).map(|c| c.0).unwrap_or_else(|| {
                    prefix.add_counter_packet(&CounterPacketDef {
                        name: name.to_string(),
                        levels: 1,
                        methods: [method; 5],
                        initial_values: [1; 5],
                    })
                });
                let mut on = RawVariableFunction::counter_display_tokens(pid, 1, "");
                // Here the counter goes up behind its number; in the lists that typing makes, at the end.
                let next = RawVariableFunction::counter_code(pid, &CounterCode::Increase(1));
                on.extend([Token::Char('.'), Token::RawVariable(next), indent]);
                (name.to_string(), on, Some(pid))
            }
            BulletKind::Character(set, char_num) => {
                let shown = crate::wp_charsets::wp_extended_char_to_unicode(set, char_num).unwrap_or('*');
                (shown.to_string(), vec![Token::ExtendedChar { set, char_num }, indent], None)
            }
            BulletKind::Paragraph => return,
        };
        let known = prefix.packets.iter().filter_map(|p| p.parse_style_data());
        let known = known.filter(|d| d.kind == StyleKind::Paragraph).find(|d| d.name == name).map(|d| d.pid);
        let style = known.unwrap_or_else(|| {
            let pid = prefix.add_list_style(&name, &on, &[]);
            prefix.set_style_description(pid, description);
            pid
        });
        prefix.set_goes_on_after_enter(style, go_on);
        self.note_prefix_mutated();
        if let Some((pid, value)) = counter.zip(start) {
            let set = CounterCode::set(5, &[u32::from(value), 1, 1, 1, 1]);
            self.insert_token(Token::RawVariable(RawVariableFunction::counter_code(pid, &set)));
        }
        let at = self.cursor();
        self.apply_style_to_range(style, at, at);
        self.enter_paragraph_style();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The style packets have the bytes of those WP 8.1 saved.
    #[test]
    fn styles_are_written_as_wp_writes_them() {
        let packet = |which: usize| {
            let mut doc = Document::new();
            doc.insert_str("Text");
            doc.insert_bullet_style(which, None, 1, true);
            let prefix = doc.wpd_prefix().unwrap();
            let style = prefix.packets.iter().find(|p| p.parse_style_data().is_some_and(|d| d.system_id.is_none())).unwrap();
            (style.style_description(), style.data.clone(), doc)
        };
        let (description, data, doc) = packet(1);
        assert_eq!(description, "Large Circle");
        assert_eq!(data[6..28], [0x3E, 0, 0, 0, 0, 0, 0, 0, 14, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 3, 0x1C]);
        assert_eq!(data[30..40], [0x24, 0, 0, 4, 0, 0, b'L', 0, b'a', 0]);
        // Two bytes less for the indent, where WP notes the place of the tab stop itself.
        assert_eq!(data.len(), 76);
        assert_eq!(doc.styles().iter().find(|s| s.system_id.is_none()).unwrap().name, "\u{2022}");
        let (description, data, _) = packet(5);
        assert_eq!((description.as_str(), data.len()), ("Numbers", 111));
        let again = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
        assert_eq!(again.reveal_codes_string(), doc.reveal_codes_string());
    }

    #[test]
    fn enter_goes_on_with_the_list_if_wanted() {
        let mut doc = Document::new();
        doc.insert_bullet_style(6, Some(4), 1, true);
        doc.insert_str("four");
        doc.insert_token(Token::HardReturn);
        doc.insert_str("five");
        let text = crate::layout::layout_document(&doc, &crate::layout::FallbackMetrics::default(), &Default::default()).lines.iter().map(|l| l.text()).collect::<Vec<_>>();
        assert!(text[0].starts_with("IV."), "{text:?}");
        assert!(text[1].starts_with("V."), "{text:?}");
    }
}
