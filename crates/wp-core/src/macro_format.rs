//! WP 8.1's macro commands for the Format menu, with the names, parameters and enumerations of
//! WP's own macro language (read from macros WP recorded and from its command list; see
//! `docs/re/35-format-commands.md`).

use crate::codes::{Attribute, PageNumberMethod};
use crate::document::Document;
use crate::line_number::{LineNumberFont, LineNumbering};
use crate::macro_engine::{MacroHost, MacroValue};
use crate::units::Wpu;

/// Parameters of a command: by name as WP records them, or by place.
struct Args<'a>(&'a [(Option<String>, MacroValue)]);

impl Args<'_> {
    fn get(&self, name: &str, at: usize) -> Option<&MacroValue> {
        let named = self.0.iter().find(|(k, _)| k.as_deref() == Some(name)).map(|(_, v)| v);
        let by_place = || self.0.get(at).filter(|(k, _)| k.is_none()).map(|(_, v)| v);
        named.or_else(by_place).filter(|v| !matches!(v, MacroValue::Empty))
    }

    fn text(&self, name: &str, at: usize) -> Option<String> {
        self.get(name, at).map(MacroValue::as_string)
    }

    fn int(&self, name: &str, at: usize) -> Option<i64> {
        self.get(name, at).map(MacroValue::as_i64)
    }

    /// A measurement: inches as decimals, WP units as whole numbers from 100 on.
    fn wpu(&self, name: &str, at: usize) -> Option<i32> {
        self.get(name, at).map(|v| match v {
            MacroValue::Int(n) if n.abs() > 100 => *n as i32,
            v => Wpu::from_inches(v.as_f64()).0,
        })
    }

    /// One of WP's enumerated values: its number, or the name in `names`, which are in the order
    /// of the numbers.
    fn choice(&self, name: &str, at: usize, names: &[&str]) -> Option<usize> {
        let value = self.get(name, at)?;
        if let MacroValue::Int(n) = value {
            return usize::try_from(*n).ok();
        }
        let word = value.as_string().trim_end_matches('!').to_ascii_lowercase();
        names.iter().position(|n| *n == word)
    }

    /// Whether the second of two enumerated values was given.
    fn flag(&self, name: &str, at: usize, names: [&str; 2]) -> Option<bool> {
        let on = self.choice(name, at, &names);
        on.map(|n| n != 0).or_else(|| self.get(name, at).map(MacroValue::as_bool))
    }

    fn is_on(&self) -> bool {
        self.flag("state", 0, ["off", "on"]).unwrap_or(true)
    }

    fn rgb(&self, at: usize) -> Option<[u8; 3]> {
        let part = |name: &str, i: usize| self.int(name, i).map(|n| n.clamp(0, 255) as u8);
        Some([part("red", at)?, part("green", at + 1)?, part("blue", at + 2)?])
    }
}

const METHODS: [&str; 5] = ["numbers", "lowerletters", "upperletters", "lowerroman", "upperroman"];

fn method(args: &Args, name: &str) -> Option<PageNumberMethod> {
    args.choice(name, 0, &METHODS).and_then(|n| PageNumberMethod::from_wpd_code(n as u8))
}

/// Macros give font sizes in WP units (200 for 12 points) or as points with a `p`.
fn size_50pt(units: i64) -> u16 {
    (units.clamp(1, 10_000) * 3) as u16
}

fn line_numbering(args: &Args, doc: &mut Document, attribute: fn(&MacroValue) -> Option<Attribute>) {
    let old = doc.line_numbering_at_cursor().unwrap_or_default();
    let mut new = LineNumbering { on: args.is_on(), ..old };
    let set = |to: &mut bool, name: &str, at: usize, names: [&str; 2]| {
        if let Some(v) = args.flag(name, at, names) {
            *to = v;
        }
    };
    set(&mut new.restart_each_page, "restartatnewpage", 1, ["dontrestartnumberseachpage", "restartnumberseachpage"]);
    set(&mut new.count_blank_lines, "countblanklines", 2, ["dontcountblanklines", "countblanklines"]);
    set(&mut new.all_columns, "numbercolumns", 3, ["dontnumberallnewspapercolumns", "numberallnewspapercolumns"]);
    // The names say the opposite of what WP writes for them; the numbers and WP's own recordings
    // are followed here.
    set(
        &mut new.from_margin,
        "positionrelativetoleftedge",
        4,
        ["posnumberfromleftedgeofpaper", "posnumberfromleftmargin"],
    );
    if let Some(wpu) = args.wpu("position", 5) {
        new.position_wpu = wpu.clamp(0, 0xFFFF) as u16;
    }
    if let Some(n) = args.int("firstprintingnumber", 6) {
        new.first = n.clamp(1, 0xFFFF) as u16;
    }
    if let Some(n) = args.int("numberinterval", 7) {
        new.interval = n.clamp(1, 0xFF) as u8;
    }
    match args.flag("default", 8, ["usedefaultvalues", "dontusedefaultvalues"]) {
        Some(true) => {
            let face_pid = args.text("fontface", 9).map_or(0, |f| doc.font_packet_for(&f));
            let attributes = args.0.iter().skip(15).filter_map(|(_, v)| attribute(v));
            new.font = Some(LineNumberFont {
                face_pid,
                size_50pt: args.int("fontsize", 10).map_or(600, size_50pt),
                attributes: attributes.fold(0, |bits, a| bits | 1 << a.to_wpd_code()),
                rgb: args.rgb(11).unwrap_or_default(),
                shade_pct: args.int("shading", 14).unwrap_or(100).clamp(0, 100) as u8,
            });
        }
        Some(false) => new.font = None,
        None => {}
    }
    doc.set_line_numbering(&new);
}

/// Run `command` (in lower case) if it is one of the commands of this module.
pub(crate) fn run(
    command: &str,
    args: &[(Option<String>, MacroValue)],
    host: &mut dyn MacroHost,
    attribute: fn(&MacroValue) -> Option<Attribute>,
) -> bool {
    let args = Args(args);
    let doc = host.document_mut();
    match command {
        "linenumbering" => line_numbering(&args, doc, attribute),
        "linenumberingmethod" => {
            if let Some(m) = method(&args, "numberingmethod") {
                doc.set_line_number_method(m);
            }
        }
        "linenumberset" => {
            if let Some(n) = args.int("number", 0) {
                doc.set_line_number(n.clamp(1, 0xFFFF) as u16);
            }
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::macro_engine::{execute_macro, HeadlessMacroHost, DEFAULT_MAX_MACRO_STEPS};

    fn played(source: &str) -> Document {
        let mut doc = Document::new();
        doc.insert_str("one\ntwo");
        let mut host = HeadlessMacroHost::new(&mut doc);
        execute_macro(source, &mut host, DEFAULT_MAX_MACRO_STEPS).unwrap();
        drop(host);
        doc
    }

    #[test]
    fn line_numbering_reads_wps_parameters() {
        let doc = played(
            "LineNumbering (State: On!; RestartAtNewPage: DontRestartNumbersEachPage!; CountBlankLines: \
             DontCountBlankLines!; NumberColumns: NumberAllNewspaperColumns!; PositionRelativeToLeftEdge: 1; \
             Position: 0.5\"; FirstPrintingNumber: 2; NumberInterval: 5; Default: UseDefaultValues!)\n\
             LineNumberingMethod (LowerRoman!)\nLineNumberSet (Number: 9)",
        );
        assert!(doc.reveal_codes_string().ends_with("[HRt][Ln Num: On][Ln Num Meth][Ln Num Set]two"));
        let got = doc.line_numbering_at_cursor().unwrap();
        let want = LineNumbering {
            on: true,
            restart_each_page: false,
            count_blank_lines: false,
            all_columns: true,
            from_margin: true,
            position_wpu: 600,
            first: 2,
            interval: 5,
            font: None,
        };
        assert_eq!(got, want);
        assert_eq!(doc.line_number_method_at_cursor(), PageNumberMethod::LowerRoman);
        let doc = played("LineNumbering (1; 1; 1; 0; 0; 0.6\"; 1; 1; DontUseDefaultValues!; \"Courier\"; 150; 255; 0; 0; 80; Bold!)\nLineNumbering (Off!)");
        let off = doc.line_numbering_at_cursor().unwrap();
        let font = off.font.unwrap();
        assert!(!off.on && font.has(Attribute::Bold) && font.face_pid != 0);
        assert_eq!((font.size_50pt, font.rgb, font.shade_pct), (450, [255, 0, 0], 80));
    }
}
