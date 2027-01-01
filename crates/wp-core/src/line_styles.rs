//! The Line Style list of WP's dialogs, as its macro recorder wrote the styles down and its files
//! store them (docs/re/37-format-commands.md). Styles with a number of their own are known to every
//! WP; the others are stored by name with their lines.

use crate::native_graphics::{line_style_packet, name_field, style_name, LineStyle, StyleLine};
use crate::wpd::prefix::WpdPrefix;

const BLACK: [u8; 3] = [0; 3];
/// Width, space to the next line and colour.
type Line = (u16, u16, [u8; 3]);

enum Kind {
    System(i16),
    Named(&'static [Line]),
    Dashed(u8),
}

use Kind::{Dashed, Named, System};

/// The styles after `<None>`, in WP's order.
const STYLES: [(&str, Kind); 32] = [
    ("Single", System(0)),
    ("Thick Single", System(-10)),
    ("Extra Thick Single", System(-4)),
    ("Double", System(-1)),
    ("Heavy Double", System(-11)),
    ("Extra Thick Double", Named(&[(80, 16, BLACK); 2])),
    ("Button Top/Left", System(-8)),
    ("Triple", Named(&[(16, 30, BLACK); 3])),
    ("Thick Triple", Named(&[(32, 16, BLACK); 3])),
    ("Extra Thick Triple", Named(&[(80, 16, BLACK); 3])),
    ("Button Bottom/Right", System(-9)),
    ("Thick/Thin 1", System(-7)),
    ("Thick/Thin 2", Named(&[(16, 30, BLACK), (45, 30, BLACK)])),
    ("Thick/Thin 3", Named(&[(32, 16, BLACK), (60, 16, BLACK)])),
    ("Violet Mat", Named(&[(32, 0, BLACK), (60, 0, [128, 0, 128]), (16, 0, BLACK)])),
    ("Thin/Thick 1", System(-6)),
    ("Thin/Thick 2", Named(&[(45, 30, BLACK), (16, 30, BLACK)])),
    ("Thin/Thick 3", Named(&[(60, 16, BLACK), (32, 16, BLACK)])),
    ("Red Mat", Named(&[(16, 0, BLACK), (60, 0, [128, 0, 0]), (32, 0, BLACK)])),
    ("Triple 1", Named(&[(16, 30, BLACK), (32, 30, BLACK), (16, 30, BLACK)])),
    ("Triple 2", Named(&[(16, 30, BLACK), (45, 30, BLACK), (16, 30, BLACK)])),
    ("Triple 3", Named(&[(32, 16, BLACK), (60, 16, BLACK), (32, 16, BLACK)])),
    (
        "Cyan Mat",
        Named(&[(16, 0, BLACK), (32, 0, [0, 128, 128]), (32, 0, BLACK), (32, 0, [0, 128, 128]), (16, 0, BLACK)]),
    ),
    ("Quadruple 1", Named(&[(16, 16, BLACK), (32, 16, BLACK), (32, 16, BLACK), (16, 16, BLACK)])),
    ("Quadruple 2", Named(&[(32, 16, BLACK), (16, 16, BLACK), (16, 16, BLACK), (32, 16, BLACK)])),
    (
        "Quintuple",
        Named(&[(16, 16, BLACK), (32, 16, BLACK), (16, 16, BLACK), (32, 16, BLACK), (16, 16, BLACK)]),
    ),
    (
        "Gray Mat",
        Named(&[(16, 0, BLACK), (60, 0, [192; 3]), (16, 0, BLACK), (60, 0, [127; 3]), (16, 0, BLACK)]),
    ),
    ("Large Dashed", Dashed(2)),
    ("Dashed", System(-2)),
    ("Dotted", System(-3)),
    ("Hairline", Named(&[(1, 16, BLACK)])),
    ("Extra Thick", System(-5)),
];

/// The names of the list, in its order.
pub fn names() -> impl Iterator<Item = &'static str> {
    STYLES.iter().map(|s| s.0)
}

/// The name of the list that is written like `name`, whatever its capitals.
pub fn by_name(name: &str) -> Option<&'static str> {
    names().find(|n| n.eq_ignore_ascii_case(name.trim()))
}

/// The style of a number of WP's macro commands: 0 to 11, 127 for none.
pub fn by_number(number: i64) -> Option<&'static str> {
    STYLES.iter().find(|s| matches!(s.1, System(id) if i64::from(-id) == number)).map(|s| s.0)
}

/// How WP's macro commands name a style.
pub fn macro_name(name: &str) -> String {
    const WORDS: [&str; 10] = [
        "SingleLine!", "DoubleLine!", "DashedLine!", "DottedLine!", "ThickLine!", "ExtraThickLine!", "ThinThickLine!",
        "ThickThinLine!", "ButtonTopLeftLine!", "ButtonBottomRightLine!",
    ];
    match STYLES.iter().find(|s| s.0 == name) {
        Some((_, System(id))) => {
            WORDS.get(usize::from(id.unsigned_abs())).map_or_else(|| (-id).to_string(), |w| w.to_string())
        }
        _ => format!("\"{name}\""),
    }
}

fn style(kind: &Kind) -> LineStyle {
    let line = |&(width, gap, rgb): &Line| StyleLine { width, gap, rgb, dash: 0 };
    match kind {
        System(id) => LineStyle::system(*id),
        Named(lines) => LineStyle { lines: lines.iter().map(line).collect() },
        Dashed(dash) => LineStyle { lines: vec![StyleLine { dash: *dash, ..line(&(16, 16, BLACK)) }] },
    }
}

/// The lines of a style of the list.
pub(crate) fn look(name: &str) -> Option<LineStyle> {
    STYLES.iter().find(|s| s.0 == name).map(|s| style(&s.1))
}

/// The packet of a style of the list, added if the document does not have it.
pub(crate) fn packet(prefix: &mut WpdPrefix, name: &str) -> Option<u16> {
    let (name, kind) = STYLES.iter().find(|s| s.0.eq_ignore_ascii_case(name.trim()))?;
    Some(line_style_packet(prefix, &style(kind), name))
}

/// The name of a line style packet, if it is one of the list.
pub(crate) fn name_of(prefix: &WpdPrefix, pid: u16) -> Option<&'static str> {
    let stored = style_name(prefix, pid)?;
    let id = |kind: &Kind| if let System(id) = kind { Some(*id) } else { None };
    STYLES.iter().find(|(name, kind)| name_field(id(kind), name)[2..] == stored[2..]).map(|s| s.0)
}
