//! The border styles of WP's Border Style list and the codes Paragraph Border (`0xD3 0x0F`) and
//! Page Border (`0xD1 0x10`) that use them.
//!
//! WP stores some styles by a number and the others by their name, with every line spelled out.
//! Numbers, widths, gaps and colours below were read from a file saved by live WP 8.1 with each
//! style in turn (docs/re/35-format-commands.md).

use crate::native_graphics::{
    ensure_packet, line_style_packet, name_field, style_name, style_packet, LineStyle, StyleLine, PACKET_BORDER,
};
use crate::wpd::prefix::WpdPrefix;

/// The lines of an edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EdgeLines {
    /// One of WP's own line styles, by its number.
    System(i16),
    /// A line style with a name: width, gap to the next line and colour of each line.
    Named(&'static str, &'static [(u16, u16, [u8; 3])]),
}

/// A style of WP's Border Style list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BorderStyle {
    pub name: &'static str,
    /// WP's number for it; styles without one are stored by name.
    id: Option<i16>,
    /// Lines of the left and top edge, and of the right and bottom edge.
    lines: [EdgeLines; 2],
    /// Bits 0 to 4: left, right, top, bottom, between columns.
    edges: u8,
    color: Option<[u8; 3]>,
    shadow: Option<[u8; 3]>,
}

const BLACK: [u8; 3] = [0; 3];
const ALL: u8 = 0x0F;
const SIDES: u8 = 0x03;
const TOP_BOTTOM: u8 = 0x0C;
const SINGLE: i16 = 0;
const THICK: i16 = -4;
const HEAVY: i16 = -10;
/// Width of the shadow of the two styles that have one.
const SHADOW_WPU: u16 = 90;

const fn own(name: &'static str, id: i16, line: i16, edges: u8) -> BorderStyle {
    BorderStyle { name, id: Some(id), lines: [EdgeLines::System(line); 2], edges, color: None, shadow: None }
}

const fn named(name: &'static str, lines: EdgeLines, edges: u8) -> BorderStyle {
    BorderStyle { name, id: None, lines: [lines; 2], edges, color: None, shadow: None }
}

const fn colored(name: &'static str, rgb: [u8; 3]) -> BorderStyle {
    BorderStyle { color: Some(rgb), ..named(name, EdgeLines::System(SINGLE), ALL) }
}

const CYAN: [u8; 3] = [0, 0x80, 0x80];

/// WP's Border Style list after `<None>`, in its order.
pub const BORDER_STYLES: [BorderStyle; 30] = [
    named("Hairline", EdgeLines::Named("Hairline", &[(1, 16, BLACK)]), ALL),
    own("Single", -1, SINGLE, ALL),
    own("Heavy", -13, HEAVY, ALL),
    own("Thick", -5, THICK, ALL),
    BorderStyle { shadow: Some(BLACK), ..named("Shadow", EdgeLines::System(SINGLE), ALL) },
    BorderStyle { shadow: Some([0x7F; 3]), ..named("Heavy Shadow", EdgeLines::System(HEAVY), ALL) },
    own("Dashed", -3, -2, ALL),
    own("Dotted", -4, -3, ALL),
    named("Thin Right/Left", EdgeLines::System(SINGLE), SIDES),
    named("Thin Top/Bottom", EdgeLines::System(SINGLE), TOP_BOTTOM),
    named("Thick Right/Left", EdgeLines::System(THICK), SIDES),
    own("Thick Top/Bottom", -9, THICK, TOP_BOTTOM),
    named("Thin Bottom", EdgeLines::System(SINGLE), 0x08),
    own("Double", -2, -1, ALL),
    own("Heavy Double", -14, -11, ALL),
    own("Thick/Thin 1", -8, -7, ALL),
    named("Thick/Thin 2", EdgeLines::Named("Thick/Thin 2", &[(16, 30, BLACK), (45, 30, BLACK)]), ALL),
    own("Thin/Thick 1", -7, -6, ALL),
    named("Thin/Thick 2", EdgeLines::Named("Thin/Thick 2", &[(45, 30, BLACK), (16, 30, BLACK)]), ALL),
    named(
        "Triple",
        EdgeLines::Named("Triple 1", &[(16, 30, BLACK), (32, 30, BLACK), (16, 30, BLACK)]),
        ALL,
    ),
    BorderStyle { lines: [EdgeLines::System(-8), EdgeLines::System(-9)], ..own("Button", -10, -8, ALL) },
    colored("Single Blue", [0, 0, 255]),
    colored("Single Red", [255, 0, 0]),
    colored("Single Green", [0, 255, 0]),
    named(
        "Cyan Mat",
        EdgeLines::Named(
            "Cyan Mat",
            &[(16, 0, BLACK), (32, 0, CYAN), (32, 0, BLACK), (32, 0, CYAN), (16, 0, BLACK)],
        ),
        ALL,
    ),
    named(
        "Gray Mat",
        EdgeLines::Named(
            "Gray Mat",
            &[(16, 0, BLACK), (60, 0, [0xC0; 3]), (16, 0, BLACK), (60, 0, [0x7F; 3]), (16, 0, BLACK)],
        ),
        ALL,
    ),
    own("Extra Thick", -6, -5, ALL),
    own("Column All", -12, SINGLE, 0x1F),
    own("Spacing Only", 0, SINGLE, 0),
    own("Column Between", -11, SINGLE, 0x10),
];

impl BorderStyle {
    /// The style with this name in WP's list, whatever its capitals.
    pub fn by_name(name: &str) -> Option<&'static Self> {
        BORDER_STYLES.iter().find(|s| s.name.eq_ignore_ascii_case(name.trim()))
    }

    /// The style of a number of WP's macro command `TextBorderCreate`; 127 is none.
    pub fn by_macro_number(number: i64) -> Option<&'static Self> {
        let id = match number {
            0 => 0,
            1..=14 => -(number as i16),
            _ => return None,
        };
        BORDER_STYLES.iter().find(|s| s.id == Some(id))
    }

    /// The prefix packet of the style, added if the document does not have it.
    pub(crate) fn packet(&self, prefix: &mut WpdPrefix) -> u16 {
        let mut kids = Vec::new();
        for edge in 0..5 {
            if self.edges >> edge & 1 == 0 {
                continue;
            }
            kids.push(match self.lines[usize::from(matches!(edge, 1 | 3))] {
                EdgeLines::System(id) => line_style_packet(prefix, &LineStyle::system(id), ""),
                EdgeLines::Named(name, lines) => {
                    let lines = lines.iter().map(|&(width, gap, rgb)| StyleLine { width, gap, rgb, dash: 0 });
                    line_style_packet(prefix, &LineStyle { lines: lines.collect() }, name)
                }
            });
        }
        let mut body = vec![self.edges, u8::from(self.color.is_some()), 0, 0];
        // Styles with a name say a spacing of 16 although WP sets it by itself.
        for side in 0..8 {
            let space: u16 = match self.id {
                None => 16,
                Some(0) if side >= 4 => 200,
                Some(_) => 0,
            };
            body.extend(space.to_le_bytes());
        }
        body.extend(self.color.unwrap_or(BLACK));
        body.push(100);
        let (kind, width, rgb) = self.shadow.map_or((0, 0x78, BLACK), |rgb| (3, SHADOW_WPU, rgb));
        body.push(kind);
        body.extend(width.to_le_bytes());
        body.extend(rgb);
        body.push(100);
        let data = style_packet(&kids, &[name_field(self.id, self.name), body]);
        ensure_packet(prefix, PACKET_BORDER, 0x09, data)
    }

    /// The style of the border packet `pid`, if it is one of WP's list.
    pub fn of_packet(prefix: &WpdPrefix, pid: u16) -> Option<&'static Self> {
        let name = style_name(prefix, pid)?;
        BORDER_STYLES.iter().find(|s| name_field(s.id, s.name)[2..] == name[2..])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02X} ")).collect()
    }

    /// Packets of a file WP 8.1 saved. The second byte of a name field is not always the same.
    #[test]
    fn styles_are_written_as_wp_writes_them() {
        let mut doc = crate::document::Document::new();
        let prefix = doc.wpd_prefix_for_edit();
        let mut packets = |name: &str| {
            let pid = BorderStyle::by_name(name).unwrap().packet(prefix);
            let data = prefix.packet_by_id(pid).unwrap().data.clone();
            let kids = usize::from(data[0]);
            let first = (kids > 0).then(|| prefix.packet_by_id(u16::from_le_bytes([data[2], data[3]])).unwrap());
            (hex(&data[2 + 2 * kids..]), first.map(|p| hex(&p.data)).unwrap_or_default())
        };
        let (border, line) = packets("Triple");
        assert_eq!(
            border,
            "33 00 10 00 00 00 0C 00 54 00 72 00 69 00 70 00 6C 00 65 00 1F 00 0F 00 00 00 10 00 10 00 10 00 \
             10 00 10 00 10 00 10 00 10 00 00 00 00 64 00 78 00 00 00 00 64 "
        );
        assert_eq!(
            line,
            "00 00 43 00 14 00 00 00 10 00 54 00 72 00 69 00 70 00 6C 00 65 00 20 00 31 00 2B 00 00 7C 00 03 \
             0B 00 00 10 00 1E 00 00 00 00 64 00 00 0B 00 00 20 00 1E 00 00 00 00 64 00 00 0B 00 00 10 00 1E \
             00 00 00 00 64 00 00 "
        );
        let (border, line) = packets("Heavy Double");
        assert_eq!(
            border,
            "27 00 04 00 00 00 F2 FF 1F 00 0F 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 \
             00 64 00 78 00 00 00 00 64 "
        );
        assert_eq!(
            line,
            "00 00 26 00 04 00 00 00 F5 FF 1E 00 00 50 00 02 0B 00 00 20 00 10 00 00 00 00 64 00 00 0B 00 00 \
             20 00 10 00 00 00 00 64 00 00 "
        );
        assert!(packets("Heavy Shadow").0.ends_with("64 03 5A 00 7F 7F 7F 64 "));
        assert!(packets("Single Blue").0.contains("1F 00 0F 01 00 00 10 00"));
        assert!(packets("Spacing Only").0.ends_with(
            "00 00 1F 00 00 00 00 00 00 00 00 00 00 00 00 00 C8 00 C8 00 C8 00 C8 00 00 00 00 64 00 78 00 00 00 \
             00 64 "
        ));
    }

    #[test]
    fn every_style_is_found_again_by_its_packet() {
        let mut doc = crate::document::Document::new();
        let prefix = doc.wpd_prefix_for_edit();
        for style in &BORDER_STYLES {
            let pid = style.packet(prefix);
            assert_eq!(BorderStyle::of_packet(prefix, pid), Some(style));
            assert_eq!(style.packet(prefix), pid, "the packet is used again");
            let border = crate::native_graphics::read_border(prefix, pid).unwrap();
            let edges = (0..4).filter(|&i| border.edges[i].is_some()).fold(0u8, |m, i| m | 1 << i);
            assert_eq!(edges, style.edges & ALL, "{}", style.name);
        }
        assert_eq!(BorderStyle::by_macro_number(13).unwrap().name, "Heavy");
        assert_eq!(BorderStyle::by_macro_number(127), None);
    }
}
