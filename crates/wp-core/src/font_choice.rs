//! The face WP 8.1 lays text out with for a font descriptor (packet `0x55`).
//!
//! A descriptor holds the font of the printer the file was made with, which is seldom installed. WP
//! takes the installed face that is nearest. Which one was read from the running program for every
//! descriptor in the test files; see `docs/re/27-line-breaking.md`. The scores WP gives the faces are not known, so
//! the choice for other names is a guess by kind of font.

use crate::layout::OutputDevice;

/// Fonts built into a printer. WP lays them out with widths of its own, and with these names it
/// does not matter which font draws them. A name can end in ` Bold`, ` Italic` or ` Bold Italic`.
pub const PRINTER_TIMES: &str = "Printer Times";
pub const PRINTER_UNIVERS: &str = "Printer Univers";
pub const PRINTER_COURIER: &str = "Printer Courier";
/// The narrow fixed-pitch face of line printers.
pub const LINE_PRINTER: &str = "Line Printer";

/// Narrow fixed-pitch fonts of a printer that are no line printer's (`Letter Gothic`): what follows is the average
/// width of the descriptor.
const PRINTER_GOTHIC: &str = "Printer Gothic ";

/// The face and size for text in a narrow fixed-pitch font of the printer. WP's window takes the one of its three
/// whose letters are nearest in width: 72, 100 or 120 WPU. Measured at 36 sizes for six average widths.
pub fn narrow_face(family: &str, size_50pt: u32) -> Option<(&'static str, u32)> {
    let average: u32 = family.strip_prefix(PRINTER_GOTHIC)?.parse().ok()?;
    Some(match average.saturating_mul(size_50pt) {
        ..=26_200 => (LINE_PRINTER, LINE_PRINTER_SIZE_50PT),
        ..=32_700 => (PRINTER_COURIER, 500),
        _ => (PRINTER_COURIER, 600),
    })
}

/// Size a printer's fixed-pitch face is laid out with when `size_50pt` is asked for. Such faces are
/// not scalable in WP 8.1: its Courier comes in 10 point (12 letters to the inch) and 12 point (10
/// to the inch), and its line printer face in 8.5 point only. Measured in WP's window with two font
/// descriptors; see `docs/re/27-line-breaking.md`. Both get the 10 point face from 5.92 to 10.54
/// point and from 4.1 to 4.72 point, and the 12 point one from 11.1 point on and up to 3.96 point;
/// between these the descriptors differ, and the sizes here are those of the first one.
pub fn printer_size(family: &str, size_50pt: u32) -> u32 {
    if OutputDevice::postscript_fonts() {
        return size_50pt;
    }
    match family {
        PRINTER_COURIER if matches!(size_50pt, 199..=236 | 296..=527) => 500,
        PRINTER_COURIER => 600,
        LINE_PRINTER => LINE_PRINTER_SIZE_50PT,
        _ => size_50pt,
    }
}

/// The one size of the line printer face. Its letters are 72 WPU wide (16.67 to the inch) and
/// its lines 149 WPU high.
pub const LINE_PRINTER_SIZE_50PT: u32 = 425;
pub const LINE_PRINTER_LINE_WPU: i32 = 149;

/// Full name of the face for the descriptor `data`, or `None` when it names no font at all.
pub fn layout_face(data: &[u8], name: Option<&str>) -> Option<String> {
    if data.len() < 24 {
        return name.map(str::to_owned);
    }
    let kind = data[17];
    let fixed = kind & 0x20 != 0;
    // A script font (0x0C) goes by its family. WP prints `Coronet`, of the family of Arial, in Helvetica.
    let sans = matches!(kind & 0x0F, 1 | 4 | 7) || kind & 0x0F == 0x0C && data[10..12] == [0x16, 0x41];
    let bold = data[15] >= 0x90;
    let italic = data[16] & 1 != 0;
    if data[10..12] == [0x07, 0x99] && data[20..22] == [0x00, 0x10] {
        // Pictures (`Wingdings`). WP has no such font and takes the nearest of its own by the measures.
        return Some("Aachen".to_owned());
    }
    if data[20..22] == [0x00, 0x10] {
        // One group of fonts 0.39 em wide on average is called bold but has the regular widths.
        let bold = bold && !(data[0] == 0x27 && data[10] != 0);
        if OutputDevice::postscript_fonts() {
            if data[15] == 0x20 && !matches!(kind, 0x21 | 0x24) || data[15] == 0x30 && kind & 0x0F == 0x0C {
                // Damaged descriptors of files of WP 5.x: the lightest weights with a wide or unknown letter form.
                // The nearest face is this one (8 descriptors in 12 files, printed).
                return Some("Aachen".to_owned());
            }
            // Class 5 is Courier's, also for a font that is not fixed-pitch (`Clarendon Cd Bold`).
            let face = match (fixed || data[18] & 0x0F == 5, sans) {
                (true, _) => PRINTER_COURIER,
                (false, true) => PRINTER_UNIVERS,
                (false, false) => PRINTER_TIMES,
            };
            // WP takes the nearest of its faces by the measures: upright bold needs the average width of a bold
            // face too (30 descriptors printed, docs/re/27), unless the font has no name. Courier and slanted
            // faces need only the weight.
            let wide = match face {
                PRINTER_UNIVERS => data[0] >= 0x30,
                PRINTER_TIMES => data[0] >= 0x2D,
                _ => data[0] >= 0x28,
            };
            let nameless = name.is_none_or(|name| name.trim().is_empty());
            let bold = data[15] >= 0x90 && (italic || wide || nameless);
            return Some(styled(face, bold, italic));
        }
        return Some(match (fixed, sans) {
            // Average width of 16.67 letters to the inch; Courier has 0x3C.
            (true, true) if data[0] < 0x3C && data[10..12] == [0x03, 0x61] => LINE_PRINTER.to_owned(),
            (true, true) if data[0] < 0x3C => format!("{PRINTER_GOTHIC}{}", data[0]),
            (true, _) => PRINTER_COURIER.to_owned(),
            (false, true) => styled(PRINTER_UNIVERS, false, italic),
            (false, false) => styled(PRINTER_TIMES, bold, italic),
        });
    }
    let name = name?;
    let lower = name.to_ascii_lowercase();
    let known = known_face(&lower, data[0]);
    // Without measures WP goes by the name alone, and knows fewer then.
    let by_name = known.is_some() && !["cg times", "garamond"].iter().any(|n| lower.starts_with(n)) && lower != "courier regular";
    if data[..20].iter().all(|&b| b == 0) && !by_name {
        return Some("Bank Gothic Medium".to_owned());
    }
    Some(known.map_or_else(|| name.to_owned(), str::to_owned))
}

/// The installed face in which WP's window draws text with the descriptor `data`, when that is not the face
/// `layout` by which it lays the text out. Read from the letters WP drew for the 90
/// descriptors that the test files use most; the limits between faces are fitted to these (note 29, section 9.13).
pub fn screen_face(data: &[u8], name: Option<&str>, layout: &str) -> Option<&'static str> {
    let name = name.unwrap_or("").to_ascii_lowercase();
    let word = |at: usize| data.get(at..at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
    let bold = data.get(15).is_some_and(|&weight| weight >= 0x90);
    if layout.starts_with(PRINTER_UNIVERS) {
        return Some(if bold { "Humanist 521 Bold" } else { "Humanist 521" });
    }
    if layout.starts_with(PRINTER_TIMES) || name.starts_with("cg times") {
        let roman = name.starts_with("times new roman")
            || data.first().is_some_and(|&b| b < 0x27)
            || data.get(12) == Some(&1)
            || word(4) < 0x0F00;
        if bold {
            return Some("Roman-WP Bold");
        }
        return Some(match (roman, word(4) < 0x1000) {
            (true, _) => "Roman-WP",
            (false, true) => "Dutch 823",
            (false, false) => "Dutch 766",
        });
    }
    // Arial of one printer driver after the other: in the window it depends on the depth of its letters.
    (name.starts_with("arial") && layout == "Helve-WP" && word(6) < 0x07B0).then_some("Zurich")
}

/// The face WP's window takes for bold or italic text when it draws upright text in `face`.
pub fn screen_variant(face: &str, bold: bool, italic: bool) -> Option<&'static str> {
    let faces = match face {
        // Bold italic text is drawn in Dutch 801 Semi-Bold Italic, whose widths were not measured.
        "Dutch 766" => ["Dutch 766", "Roman-WP Bold", "Roman-WP Italic", "Roman-WP BoldItalic"],
        "Dutch 823" => ["Dutch 823", "Roman-WP Bold", "Roman-WP Italic", "Roman-WP BoldItalic"],
        "Roman-WP" => ["Roman-WP", "Roman-WP Bold", "Roman-WP Italic", "Roman-WP BoldItalic"],
        "Roman-WP Bold" => ["Roman-WP Bold", "Roman-WP Bold", "Roman-WP BoldItalic", "Roman-WP BoldItalic"],
        "Humanist 521 Bold" => {
            ["Humanist 521 Bold", "Humanist 521 Bold", "Humanist 521 Bold Italic", "Humanist 521 Bold Italic"]
        }
        "Humanist 521" => ["Humanist 521", "Humanist 521 Bold", "Helve-WP Italic", "Humanist 521 Bold Italic"],
        "Zurich" if !bold && !italic => return Some("Zurich"),
        _ => return None,
    };
    Some(faces[usize::from(bold) + 2 * usize::from(italic)])
}

fn styled(face: &str, bold: bool, italic: bool) -> String {
    let style = match (bold, italic) {
        (false, false) => "",
        (true, false) => " Bold",
        (false, true) => " Italic",
        (true, true) => " Bold Italic",
    };
    format!("{face}{style}")
}

/// Installed face for a font name in small letters. `width` is the average character width that
/// the descriptor gives.
fn known_face(name: &str, width: u8) -> Option<&'static str> {
    let bold = name.contains("bold");
    let italic = name.contains("italic");
    let pick = |faces: [&'static str; 4]| Some(faces[usize::from(bold) + 2 * usize::from(italic)]);
    let starts = |prefix: &str| name.starts_with(prefix);
    if starts("times new roman") || starts("cg times") || starts("dutch 801") {
        pick(["Roman-WP", "Roman-WP Bold", "Roman-WP Italic", "Roman-WP BoldItalic"])
    } else if starts("courier") {
        pick(["Courier-WP", "Courier-WP Bold", "Courier-WP Italic", "Courier-WP BoldItalic"])
    } else if starts("humanst521 cn") || starts("humanist 521 condensed") {
        Some(if bold { "Humanist 521 Bold Condensed" } else { "Humanist 521 Condensed" })
    } else if starts("humanst521 lt") {
        Some("Humanist 521 Light")
    } else if starts("arrus") {
        pick(["Bitstream Arrus", "Bitstream Arrus Bold", "Bitstream Arrus Italic", "Bitstream Arrus Bold Italic"])
    } else if starts("arial") && !bold && (width == 0x2B || width == 0x2C) {
        Some(if italic { "Helve-WP Italic" } else { "Helve-WP" })
    } else if starts("arial") || name == "wp helv" {
        pick(["Zurich", "Zurich Bold", "Zurich Italic", "Zurich Bold Italic"])
    } else if starts("univers") && !starts("university") {
        Some("University Roman")
    } else if name == "times" || name == "times regular" || starts("ozhandicraft") {
        Some("Bitstream Oz Handicraft")
    } else if starts("garamond") {
        Some(match name {
            "garamond regular" => "Elegant Garamond",
            "garamond kursiv halbfett" => "Classical Garamond Bold Italic",
            _ => "American Garamond Bold",
        })
    } else if starts("cg omega") {
        Some("Baker Signet")
    } else if starts("bernhardmod") {
        Some(if bold { "Bernhard Modern Bold" } else { "Bernhard Modern" })
    } else {
        const OTHERS: [(&str, &str); 6] = [
            ("caslonopnface", "Caslon Openface"),
            ("brush738", "Brush 738"),
            ("onyx", "Onyx"),
            ("ribbon131", "Ribbon 131 Bold"),
            ("engraversgothic", "Engravers' Gothic"),
            ("shelley volante", "Park Avenue"),
        ];
        OTHERS.iter().find(|(prefix, _)| starts(prefix)).map(|&(_, face)| face)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// First 24 bytes of a descriptor: width, weight, italic, kind and source.
    fn data(width: u8, weight: u8, italic: bool, kind: u8, source: [u8; 2]) -> Vec<u8> {
        let mut d = vec![0u8; 24];
        (d[0], d[2], d[10], d[15], d[16], d[17]) = (width, 1, 0x11, weight, u8::from(italic), kind);
        d[20..22].copy_from_slice(&source);
        d
    }

    #[test]
    fn faces_match_live_wp() {
        const PRINTER: [u8; 2] = [0x00, 0x10];
        const WINDOWS: [u8; 2] = [0x8B, 0x14];
        for (width, weight, italic, kind, source, name, face) in [
            (0x2A, 0x60, false, 0x18, PRINTER, "CG Times", "Printer Times"),
            (0x2B, 0x90, false, 0x18, PRINTER, "CG Times", "Printer Times Bold"),
            (0x27, 0x90, false, 0x18, PRINTER, "Times New", "Printer Times"),
            (0x29, 0x60, true, 0x18, PRINTER, "CG Times", "Printer Times Italic"),
            (0x32, 0x90, false, 0x14, PRINTER, "Arial", "Printer Univers"),
            (0x29, 0x90, true, 0x14, PRINTER, "Arial", "Printer Univers Italic"),
            (0x3C, 0x60, false, 0x28, PRINTER, "Prestige Elite 10pt", "Printer Courier"),
            (0x33, 0x60, false, 0x24, PRINTER, "Line Printer 16.67cpi", "Line Printer"),
            (0x28, 0x5A, false, 0x1B, WINDOWS, "Times New Roman Regular", "Roman-WP"),
            (0x2B, 0xA0, false, 0x0B, WINDOWS, "Times New Roman Bold", "Roman-WP Bold"),
            (0x2C, 0x5A, false, 0x07, WINDOWS, "Arial Regular", "Helve-WP"),
            (0x2D, 0x5A, false, 0x07, WINDOWS, "Arial Regular", "Zurich"),
            (0x30, 0xA0, false, 0x07, WINDOWS, "Arial Bold", "Zurich Bold"),
            (0x27, 0xA0, false, 0x17, WINDOWS, "Humanst521 Cn BT Bold", "Humanist 521 Bold Condensed"),
            (0x27, 0x5A, false, 0x1B, WINDOWS, "Garamond Regular", "Elegant Garamond"),
            (0x27, 0x5A, false, 0x1B, WINDOWS, "ITC Galliard", "ITC Galliard"),
        ] {
            let mut d = data(width, weight, italic, kind, source);
            if name.starts_with("Line Printer") {
                d[10..12].copy_from_slice(&[0x03, 0x61]); // as in the files with this font
            }
            assert_eq!(layout_face(&d, Some(name)).as_deref(), Some(face), "{name}");
        }
        let empty = [0u8; 24];
        assert_eq!(layout_face(&empty, Some("Roman Regular")).as_deref(), Some("Bank Gothic Medium"));
        assert_eq!(layout_face(&empty, Some("CG Times Regular")).as_deref(), Some("Bank Gothic Medium"));
        assert_eq!(layout_face(&empty, Some("Courier Regular")).as_deref(), Some("Bank Gothic Medium"));
        assert_eq!(layout_face(&empty, Some("Times New Roman Regular")).as_deref(), Some("Roman-WP"));
        assert_eq!(layout_face(&empty, Some("Arrus BT Roman")).as_deref(), Some("Bitstream Arrus"));
    }

    /// WP's window has three narrow fixed-pitch faces of a printer and takes the nearest (live, 36 sizes).
    #[test]
    fn narrow_fonts_take_the_nearest_pitch() {
        let mut data = [0u8; 24];
        (data[0], data[17], data[21]) = (0x30, 0x24, 0x10);
        (data[10], data[11]) = (0x16, 0x41);
        let family = layout_face(&data, Some("Letter Gothic")).unwrap();
        let face = |size| narrow_face(&family, size).unwrap();
        assert_eq!([300, 540].map(face), [(LINE_PRINTER, 425); 2]);
        assert_eq!([560, 680].map(face), [(PRINTER_COURIER, 500); 2]);
        assert_eq!([700, 1200].map(face), [(PRINTER_COURIER, 600); 2]);
        (data[10], data[11]) = (0x03, 0x61);
        assert_eq!(layout_face(&data, Some("Line Printer")).as_deref(), Some(LINE_PRINTER));
        assert_eq!(narrow_face(LINE_PRINTER, 600), None);
    }

    /// Descriptors of the test files and the face whose letters were on WP's screen.
    #[test]
    fn letters_come_from_the_face_wp_shows() {
        let screen = |hex: &str, name: &str| {
            let d: Vec<u8> = (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap()).collect();
            let layout = layout_face(&d, Some(name)).unwrap();
            screen_face(&d, Some(name), &layout).map(|f| screen_variant(f, layout.contains("Bold"), layout.contains("Italic")))
        };
        for (hex, name, face) in [
            ("2a00cf19be10a60800001109000000600018110000102800", "CG Times", "Dutch 766"),
            ("1b00f41a5c121a0900001109000000600018110000102400", "Times New", "Roman-WP"),
            ("2700091b5b12000a00001109000000600018110000102800", "Times New", "Dutch 766"),
            ("2800c8196810480d000011090000005a001b010000103600", "Times New Roman Regular", "Roman-WP"),
            ("2c00611db212ae0900001109000000a0001b010000102200", "CG Times Bold", "Roman-WP Bold"),
            ("2900821a26125f08e2041109000000600118110000103400", "CG Times", "Roman-WP Italic"),
            ("27007e1a08123e0900001109000000900018110000103200", "Times New", "Roman-WP Bold"),
            ("2c007819d011f00500001641000000600014100000102600", "Univers", "Humanist 521"),
            ("2c00901ac012080700001641000000900014100000102e00", "Univers", "Humanist 521 Bold"),
            ("2800c8196810480d000011090000005a000b01008b142800", "CG Times Regular", "Dutch 766"),
            ("2900921eb80e7d08000011090000005a000b01008b142800", "CG Times Regular", "Roman-WP"),
            ("2a00741e3a0f9b08000011090000005a000b01008b142800", "CG Times Regular", "Dutch 823"),
            ("2c00861f72108907000016410000005a000708008b142200", "Arial Regular", "Zurich"),
        ] {
            assert_eq!(screen(hex, name), Some(Some(face)), "{hex} {name}");
        }
        assert_eq!(screen("2c005a1ffd10b507000016410000005a000708008b142200", "Arial Regular"), None);
        assert_eq!(screen("3c00fe153610580700000139000000600028150000102200", "Courier 12cpi"), None);
    }
}
