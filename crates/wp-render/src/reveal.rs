//! What the Reveal Codes pane of WP 8.1's window calls a code. It tells the particulars of a code only while the cursor
//! stands before it; elsewhere it shows the name (docs/re/29-glyph-rasterizer.md, section 9.19).

use wp_core::{Document, Token};

/// The name of `token`, whose full label is `label`, as it shows away from the cursor.
pub(crate) fn short_label(doc: &Document, token: &Token, label: &str) -> String {
    if let Token::RawVariable(v) = token {
        if let Some(pid) = v.font_face_pid() {
            let name = doc.wpd_prefix().and_then(|p| p.packet_by_id(pid)).and_then(|p| p.desired_font_name());
            return name.map_or_else(|| "Font".to_string(), |name| format!("Font: {name}"));
        }
        if v.dot_leader_spec().is_some() {
            return "Dot Lead Char".to_string();
        }
    }
    // Styles and merge commands keep their names, and so does the size of a font.
    if let Some(size) = label.strip_prefix("Font Size:") {
        return format!("Font Size: {}", size.trim_start());
    }
    if label.contains(" Style: ") || label.starts_with("MRG") || label.starts_with("WP:") {
        return label.to_string();
    }
    for (ours, wp) in [("CTab", "Hd Center Tab"), ("RTab", "Hd Right Tab"), ("DTab", "Hd Dec Tab")] {
        if let Some(dots) = label.strip_suffix(ours).filter(|dots| dots.chars().all(|c| c == '.')) {
            return format!("{dots}{wp}");
        }
    }
    label.split(':').next().unwrap_or(label).to_string()
}

/// Whether WP ends the row of the pane behind `token` although the line goes on: at every cell, at
/// the end of a table, and where the style of a paragraph ends.
pub(crate) fn ends_row(token: &Token) -> bool {
    use wp_core::StyleMarkerKind::ParaEndOn;
    matches!(token, Token::RawVariable(v)
        if v.is_table_row() || v.is_table_cell() || v.is_table_off() || matches!(v.style_marker(), Some((ParaEndOn, _))))
}

/// The codes a style brings along: WP hides them, and shows `[Style]` for those of a paragraph.
#[derive(Default)]
pub(crate) struct StyleCodes {
    inside: bool,
}

pub(crate) enum Shown {
    Code,
    Nothing,
    StyleCodes,
}

impl StyleCodes {
    /// How to show `token`, which comes after all those asked for before.
    pub(crate) fn next(&mut self, token: &Token) -> Shown {
        use wp_core::StyleMarkerKind::*;
        let marker = match token {
            Token::RawVariable(v) => v.style_marker().map(|m| m.0),
            _ => None,
        };
        match marker {
            Some(CharBeginOn | CharEndOn | ParaBeginOn1 | ParaEndOn) => {
                self.inside = true;
                Shown::Code
            }
            // Here WP begins the second part of the style when it opens a file without one.
            Some(ParaBeginOff1) => {
                self.inside = false;
                Shown::StyleCodes
            }
            Some(ParaBeginOn2) => {
                self.inside = true;
                Shown::Nothing
            }
            Some(CharBeginOff | CharEndOff | ParaBeginOff2 | ParaEndOff) => {
                self.inside = false;
                Shown::Nothing
            }
            _ if self.inside && !matches!(token, Token::Char(_) | Token::ExtendedChar { .. }) => Shown::Nothing,
            _ => Shown::Code,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wp_core::Attribute;

    /// Seen in WP's window: names without particulars, and sizes with a space before the number.
    #[test]
    fn codes_away_from_the_cursor_show_their_name_only() {
        let doc = Document::new();
        let token = Token::AttrOn(Attribute::Bold);
        for (full, short) in [
            ("Just:Full", "Just"),
            ("Pg Num Pos:Bottom Right", "Pg Num Pos"),
            ("Color:#003399", "Color"),
            ("Def Mark: ToC,2", "Def Mark"),
            ("Font Size:12pt", "Font Size: 12pt"),
            ("Para Style: Heading 1", "Para Style: Heading 1"),
            ("MRG: FIELD", "MRG: FIELD"),
            ("...RTab", "...Hd Right Tab"),
            ("CTab", "Hd Center Tab"),
        ] {
            assert_eq!(short_label(&doc, &token, full), short);
        }
    }
}
