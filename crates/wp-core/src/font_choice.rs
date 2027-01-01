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
    let sans = matches!(kind & 0x0F, 1 | 4 | 7);
    let bold = data[15] >= 0x90;
    let italic = data[16] & 1 != 0;
    if data[20..22] == [0x00, 0x10] {
        // One group of fonts 0.39 em wide on average is called bold but has the regular widths.
        let bold = bold && !(data[0] == 0x27 && data[10] != 0);
        if OutputDevice::postscript_fonts() {
            // Seen in WP's print: one font of class 5 (`Clarendon Cd Bold`) comes out in Courier Bold.
            let face = match (fixed || kind & 0x0F == 5, sans) {
                (true, _) => PRINTER_COURIER,
                (false, true) => PRINTER_UNIVERS,
                (false, false) => PRINTER_TIMES,
            };
            return Some(styled(face, bold, italic));
        }
        return Some(match (fixed, sans) {
            // Average width of 16.67 letters to the inch; Courier has 0x3C.
            (true, true) if data[0] < 0x3C => LINE_PRINTER.to_owned(),
            (true, _) => PRINTER_COURIER.to_owned(),
            (false, true) => styled(PRINTER_UNIVERS, false, italic),
            (false, false) => styled(PRINTER_TIMES, bold, italic),
        });
    }
    let name = name?;
    let lower = name.to_ascii_lowercase();
    let known = known_face(&lower, data[0]);
    if data[..20].iter().all(|&b| b == 0) && known.is_none() {
        return Some("Bank Gothic Medium".to_owned());
    }
    Some(known.map_or_else(|| name.to_owned(), str::to_owned))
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
            let d = data(width, weight, italic, kind, source);
            assert_eq!(layout_face(&d, Some(name)).as_deref(), Some(face), "{name}");
        }
        let empty = [0u8; 24];
        assert_eq!(layout_face(&empty, Some("Roman Regular")).as_deref(), Some("Bank Gothic Medium"));
        assert_eq!(layout_face(&empty, Some("Arrus BT Roman")).as_deref(), Some("Bitstream Arrus"));
    }
}
