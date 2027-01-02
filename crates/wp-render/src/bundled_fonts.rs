//! Freely licensed Type 1 fonts compiled into the binary, used where no font on disk will do.
//!
//! TeX Gyre Termes, Heros and Cursor (GUST Font License) share the advance widths of Times,
//! Helvetica and Courier, so text laid out with them also fits the Base-14 fonts named in
//! PostScript/PDF exports that embed nothing. Licence and provenance:
//! `assets/fonts/tex-gyre/README.md`.

use std::io::{BufReader, Read};
use wp_core::afm::{AfmHeader, AfmMetrics};
use wp_core::export::base14_font_name;
use wp_core::layout::FontStyle;

/// Family name that `face_index` maps to the bundled sans-serif face.
pub(crate) const SANS_FAMILY: &str = "helve-wp";

/// One bundled face: its raw `.pfb` outlines and gzip-compressed `.afm` metrics.
pub(crate) struct BundledFace {
    /// Base-14 font this face stands in for.
    base14: &'static str,
    pub(crate) pfb: &'static [u8],
    afm_gz: &'static [u8],
}

macro_rules! face {
    ($file:literal, $base14:literal) => {
        BundledFace {
            base14: $base14,
            pfb: include_bytes!(concat!("../assets/fonts/tex-gyre/", $file, ".pfb")),
            afm_gz: include_bytes!(concat!("../assets/fonts/tex-gyre/", $file, ".afm.gz")),
        }
    };
}

pub(crate) static FACES: [BundledFace; 12] = [
    face!("qtmr", "Times-Roman"),
    face!("qtmri", "Times-Italic"),
    face!("qtmb", "Times-Bold"),
    face!("qtmbi", "Times-BoldItalic"),
    face!("qhvr", "Helvetica"),
    face!("qhvri", "Helvetica-Oblique"),
    face!("qhvb", "Helvetica-Bold"),
    face!("qhvbi", "Helvetica-BoldOblique"),
    face!("qcrr", "Courier"),
    face!("qcrri", "Courier-Oblique"),
    face!("qcrb", "Courier-Bold"),
    face!("qcrbi", "Courier-BoldOblique"),
];

/// TeX Gyre glyph names that `wp_core::afm` does not map to Unicode itself.
const EXTRA_GLYPH_NAMES: &[(char, &str)] = &[
    // FreeType does not map these three either: it reads them as variants of the digits.
    ('¹', "one.superior"), ('²', "two.superior"), ('³', "three.superior"),
    ('ª', "ordfeminine"), ('º', "ordmasculine"), ('¼', "onequarter"), ('½', "onehalf"),
    ('¾', "threequarters"), ('⁄', "fraction"), ('¤', "currency"), ('¦', "brokenbar"),
    ('№', "numero"), ('¯', "macron"), ('¨', "dieresis"), ('´', "acute"), ('¸', "cedilla"),
    ('ﬀ', "ff"), ('ﬃ', "ffi"), ('ﬄ', "ffl"), ('ə', "schwa"), ('♪', "musicalnote"),
    ('−', "minus"), ('∓', "minusplus"), ('‖', "dblverticalbar"),
    ('Ā', "Amacron"), ('ā', "amacron"), ('Ă', "Abreve"), ('ă', "abreve"), ('Ą', "Aogonek"),
    ('ą', "aogonek"), ('Ć', "Cacute"), ('ć', "cacute"), ('Ĉ', "Ccircumflex"),
    ('ĉ', "ccircumflex"), ('Ċ', "Cdotaccent"), ('ċ', "cdotaccent"), ('Č', "Ccaron"),
    ('č', "ccaron"), ('Ď', "Dcaron"), ('ď', "dcaron"), ('Đ', "Dcroat"), ('đ', "dcroat"),
    ('Ē', "Emacron"), ('ē', "emacron"), ('Ĕ', "Ebreve"), ('ĕ', "ebreve"), ('Ė', "Edotaccent"),
    ('ė', "edotaccent"), ('Ę', "Eogonek"), ('ę', "eogonek"), ('Ě', "Ecaron"), ('ě', "ecaron"),
    ('Ĝ', "Gcircumflex"), ('ĝ', "gcircumflex"), ('Ğ', "Gbreve"), ('ğ', "gbreve"),
    ('Ġ', "Gdotaccent"), ('ġ', "gdotaccent"), ('Ģ', "Gcommaaccent"), ('ģ', "gcommaaccent"),
    ('Ĥ', "Hcircumflex"), ('ĥ', "hcircumflex"), ('Ħ', "Hbar"), ('ħ', "hbar"), ('Ĩ', "Itilde"),
    ('ĩ', "itilde"), ('Ī', "Imacron"), ('ī', "imacron"), ('Ĭ', "Ibreve"), ('ĭ', "ibreve"),
    ('Į', "Iogonek"), ('į', "iogonek"), ('İ', "Idotaccent"), ('ı', "dotlessi"), ('Ĳ', "IJ"),
    ('ĳ', "ij"), ('Ĵ', "Jcircumflex"), ('ĵ', "jcircumflex"), ('Ķ', "Kcommaaccent"),
    ('ķ', "kcommaaccent"), ('Ĺ', "Lacute"), ('ĺ', "lacute"), ('Ļ', "Lcommaaccent"),
    ('ļ', "lcommaaccent"), ('Ľ', "Lcaron"), ('ľ', "lcaron"), ('Ŀ', "Ldot"), ('ŀ', "ldot"),
    ('Ł', "Lslash"), ('ł', "lslash"), ('Ń', "Nacute"), ('ń', "nacute"), ('Ņ', "Ncommaaccent"),
    ('ņ', "ncommaaccent"), ('Ň', "Ncaron"), ('ň', "ncaron"), ('Ŋ', "Eng"), ('ŋ', "eng"),
    ('Ō', "Omacron"), ('ō', "omacron"), ('Ŏ', "Obreve"), ('ŏ', "obreve"), ('Ő', "Ohungarumlaut"),
    ('ő', "ohungarumlaut"), ('Œ', "OE"), ('œ', "oe"), ('Ŕ', "Racute"), ('ŕ', "racute"),
    ('Ŗ', "Rcommaaccent"), ('ŗ', "rcommaaccent"), ('Ř', "Rcaron"), ('ř', "rcaron"),
    ('Ś', "Sacute"), ('ś', "sacute"), ('Ŝ', "Scircumflex"), ('ŝ', "scircumflex"),
    ('Ş', "Scedilla"), ('ş', "scedilla"), ('Š', "Scaron"), ('š', "scaron"), ('Ţ', "Tcommaaccent"),
    ('ţ', "tcommaaccent"), ('Ť', "Tcaron"), ('ť', "tcaron"), ('Ũ', "Utilde"), ('ũ', "utilde"),
    ('Ū', "Umacron"), ('ū', "umacron"), ('Ŭ', "Ubreve"), ('ŭ', "ubreve"), ('Ů', "Uring"),
    ('ů', "uring"), ('Ű', "Uhungarumlaut"), ('ű', "uhungarumlaut"), ('Ų', "Uogonek"),
    ('ų', "uogonek"), ('Ŵ', "Wcircumflex"), ('ŵ', "wcircumflex"), ('Ŷ', "Ycircumflex"),
    ('ŷ', "ycircumflex"), ('Ÿ', "Ydieresis"), ('Ź', "Zacute"), ('ź', "zacute"),
    ('Ż', "Zdotaccent"), ('ż', "zdotaccent"), ('Ž', "Zcaron"), ('ž', "zcaron"), ('ſ', "longs"),
    ('Ș', "Scommaaccent"), ('ș', "scommaaccent"), ('Ț', "Tcommaaccent"), ('ț', "tcommaaccent"),
    ('Ǎ', "Acaron"), ('ǎ', "acaron"), ('Ǐ', "Icaron"), ('ǐ', "icaron"), ('Ǒ', "Ocaron"),
    ('ǒ', "ocaron"), ('Ǔ', "Ucaron"), ('ǔ', "ucaron"), ('Ǵ', "Gacute"), ('ǵ', "gacute"),
    ('Ẁ', "Wgrave"), ('ẁ', "wgrave"), ('Ẃ', "Wacute"), ('ẃ', "wacute"), ('Ẅ', "Wdieresis"),
    ('ẅ', "wdieresis"), ('Ỳ', "Ygrave"), ('ỳ', "ygrave"),
];

impl BundledFace {
    fn afm_reader(&self) -> impl Read {
        flate2::read::GzDecoder::new(self.afm_gz)
    }

    /// Read only the AFM header, leaving the character and kerning tables compressed.
    pub(crate) fn header(&self) -> Option<AfmHeader> {
        let reader = BufReader::with_capacity(1024, self.afm_reader());
        AfmMetrics::parse_header_from_reader(reader).ok()
    }

    pub(crate) fn metrics(&self) -> Option<AfmMetrics> {
        let mut text = String::new();
        self.afm_reader().read_to_string(&mut text).ok()?;
        let mut afm = AfmMetrics::parse(&text).ok()?;
        for &(ch, name) in EXTRA_GLYPH_NAMES {
            if let Some(&width) = afm.widths_by_name.get(name) {
                afm.widths_by_char.entry(ch).or_insert(width);
            }
        }
        Some(afm)
    }
}

/// Bundled-font glyph name of a character FreeType cannot look up by itself.
pub(crate) fn extra_glyph_name(ch: char) -> Option<&'static str> {
    EXTRA_GLYPH_NAMES
        .iter()
        .find_map(|&(c, name)| (c == ch).then_some(name))
}

/// Index in `FACES` of the stand-in for any style, matching the Base-14 choice made by exports.
pub(crate) fn face_index(style: &FontStyle) -> usize {
    let base14 = base14_font_name(style);
    FACES.iter().position(|f| f.base14 == base14).unwrap_or(0)
}

/// Whether the face at an index of `FACES` stands in for faces with serifs.
pub(crate) fn is_serif(index: usize) -> bool {
    FACES[index].base14.starts_with("Times")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FontCatalog, PageRenderer, RasterMode, RenderConfig};
    use wp_core::export::{ExportOptions, FontEmbedMode, FontEmbedProvider};
    use wp_core::layout::FontMetricsProvider;
    use wp_core::{Document, Token};

    fn style(family: &str, bold: bool, italic: bool) -> FontStyle {
        FontStyle {
            family: family.into(),
            bold,
            italic,
            size_50pt: 600,
        }
    }

    fn bundled() -> FontCatalog {
        let catalog = FontCatalog::from_dirs(&[]);
        assert!(catalog.uses_bundled_fonts());
        catalog
    }

    #[test]
    fn files_match_the_hashes_recorded_in_the_provenance_readme() {
        let readme = include_str!("../assets/fonts/tex-gyre/README.md");
        for face in &FACES {
            let mut afm = Vec::new();
            face.afm_reader().read_to_end(&mut afm).unwrap();
            for data in [face.pfb, afm.as_slice()] {
                let sha = wp_core::sha256_hex(data);
                assert!(readme.contains(&sha), "{}: {sha} not recorded", face.base14);
            }
        }
    }

    /// Live WP 8.1 lays its line printer face out 72 WPU a letter and 149 WPU a line, whatever
    /// size is asked for (`docs/re/27-line-breaking.md`).
    #[test]
    fn the_line_printer_face_has_one_size() {
        use wp_core::font_choice::{printer_size, LINE_PRINTER};
        use wp_core::FontMetricsProvider;
        let catalog = bundled();
        for asked in [250, 350, 425, 600, 800] {
            let style = FontStyle { size_50pt: printer_size(LINE_PRINTER, asked), ..style(LINE_PRINTER, false, false) };
            assert_eq!(catalog.char_advance_wpu(&style, 'M'), 72, "{asked}");
            assert_eq!(catalog.char_advance_wpu(&style, ' '), 72, "{asked}");
            let lm = catalog.line_metrics_wpu(&style);
            assert_eq!((lm.line_height_wpu, lm.ascender_wpu - lm.descender_wpu), (149, 149), "{asked}");
        }
    }

    #[test]
    fn every_style_resolves_to_a_distinct_bundled_face() {
        let catalog = bundled();
        assert_eq!(catalog.face_count(), 12);
        assert_eq!(catalog.loaded_afm_count(), 0, "metrics must stay lazy");
        for (family, face) in [
            ("Roman-WP", "TeXGyreTermes"),
            ("Some Unknown Font", "TeXGyreTermes"),
            ("Helve-WP", "TeXGyreHeros"),
            ("Arial", "TeXGyreHeros"),
            ("texgyreheros", "TeXGyreHeros"),
            ("Courier 10cpi", "TeXGyreCursor"),
            ("texgyrecursor", "TeXGyreCursor"),
        ] {
            for (bold, italic, suffix) in [
                (false, false, "Regular"),
                (false, true, "Italic"),
                (true, false, "Bold"),
                (true, true, "BoldItalic"),
            ] {
                assert_eq!(
                    catalog.resolved_font_name(&style(family, bold, italic)),
                    Some(format!("{face}-{suffix}")),
                    "{family}"
                );
            }
        }
    }

    #[test]
    fn every_face_draws_and_measures_accented_latin() {
        let catalog = bundled();
        for family in ["Roman-WP", "Helve-WP", "Courier-WP"] {
            for (bold, italic) in [(false, false), (false, true), (true, false), (true, true)] {
                let st = style(family, bold, italic);
                for ch in ('!'..='~').chain("éüñçßÆ€“”ąłŐřŞžſ¹²³½αΩ".chars()) {
                    let glyph = catalog
                        .rasterize_glyph(&st, 100, RasterMode::Monochrome, ch)
                        .unwrap_or_else(|| panic!("{family} lacks {ch:?}"));
                    assert!(glyph.coverage.contains(&255), "{family} {ch:?} is blank");
                }
                assert!(catalog.char_width_em(&st, '²') >= 300, "{family} ²");
                // Accented letters that WP's text fonts lack are as wide as in the font WP takes them from, which
                // is the same for every face (scripts/measure_symbol_widths.py).
                for (accented, width) in [('ą', 444), ('ń', 500), ('Ő', 722), ('ě', 444), ('ū', 500)] {
                    assert_eq!(catalog.char_width_em(&st, accented), width, "{family} {accented}");
                }
                // The others are as wide as their letter.
                for (accented, base) in [('é', 'e'), ('ü', 'u'), ('ñ', 'n')] {
                    assert_eq!(catalog.char_width_em(&st, accented), catalog.char_width_em(&st, base), "{family} {accented}");
                }
            }
        }
    }

    #[test]
    fn page_and_reveal_codes_text_is_not_solid_blocks_without_fonts() {
        let mut doc = Document::new();
        doc.insert_str("Hamburgefonstiv");
        doc.insert_token(Token::HardPage);
        let config = RenderConfig {
            show_reveal_codes: true,
            ..RenderConfig::default()
        };
        let buffer = PageRenderer::with_font_dirs(&[]).render(&doc, &config);
        let (w, h) = (buffer.width() as usize, buffer.height() as usize);
        let black = |x: usize, y: usize| buffer.as_bytes()[(y * w + x) * 4..][..4] == [0, 0, 0, 255];
        // Strokes of 12 pt text are 1 or 2 px thick.
        for y in 0..h - 5 {
            for x in 0..w - 5 {
                let solid = (0..25).all(|i| black(x + i % 5, y + i / 5));
                assert!(!solid, "solid black block at ({x}, {y})");
            }
        }
    }

    /// WP 8.1 slants the letters of a font without italics around the baseline, 15 to 64.
    #[test]
    fn italic_text_is_slanted_in_a_font_without_italics() {
        let dir = std::env::temp_dir().join(format!("wordexact-upright-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let regular = FACES.iter().find(|f| f.header().unwrap().font_name == "TeXGyreTermes-Regular").unwrap();
        let afm = "StartFontMetrics 2.0\nFontName Upright-Roman\nFullName Upright\nFamilyName Upright\nWeight Regular\n\
                   ItalicAngle 0\nCapHeight 662\nXHeight 450\nAscender 683\nDescender -217\nStartCharMetrics 1\n\
                   C 73 ; WX 333 ; N I ;\nEndCharMetrics\nEndFontMetrics\n";
        std::fs::write(dir.join("upright.pfb"), regular.pfb).unwrap();
        std::fs::write(dir.join("upright.afm"), afm).unwrap();

        let renderer = PageRenderer::with_font_dirs(std::slice::from_ref(&dir));
        let glyph = |italic| {
            let st = FontStyle { size_50pt: 5000, ..style("Upright", false, italic) };
            let g = renderer.catalog().rasterize_glyph(&st, 100, RasterMode::Monochrome, 'I').unwrap();
            let (w, h) = (g.width as usize, g.height as usize);
            let left = |y: usize| (0..w).find(|x| g.coverage[y * w + x] >= 128).unwrap() as i32 + g.bitmap_left;
            (left(0), left(h - 1), h as i32)
        };
        let ((top, bottom, height), (slanted_top, slanted_bottom, _)) = (glyph(false), glyph(true));
        assert!((slanted_top - top - height * 15 / 64).abs() <= 1, "{top} {slanted_top} of {height}");
        assert!((slanted_bottom - bottom).abs() <= 1);

        let mut doc = Document::new();
        doc.insert_font_face("Upright", None);
        doc.insert_str("I");
        doc.insert_token(Token::AttrOn(wp_core::Attribute::Italic));
        doc.insert_str("I");
        let options = ExportOptions { font_embed_mode: FontEmbedMode::EmbedType1, ..ExportOptions::default() };
        let slanted = |renderer: &PageRenderer| {
            let pdf = renderer.export_pdf_with_options(&doc, false, &options).unwrap();
            let ps = renderer.export_postscript_with_options(&doc, false, &options).unwrap();
            let count = |file: &[u8], what: &[u8]| file.windows(what.len()).filter(|w| *w == what).count();
            (count(&pdf, b"1 0 0.234375 1 "), count(&ps, b"_Slanted SF"))
        };
        assert_eq!(slanted(&renderer), (1, 1));
        assert_eq!(slanted(&PageRenderer::with_font_dirs(&[])), (0, 0));
        // Windows does not delete files in use.
        drop(renderer);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn exports_embed_the_bundled_faces() {
        let mut doc = Document::new();
        doc.insert_str("Café");
        let renderer = PageRenderer::with_font_dirs(&[]);
        let options = ExportOptions {
            font_embed_mode: FontEmbedMode::EmbedType1,
            ..ExportOptions::default()
        };
        let pdf = renderer
            .export_pdf_with_options(&doc, false, &options)
            .expect("PDF export");
        let needle = b"/TeXGyreTermes-Regular";
        assert!(pdf.windows(needle.len()).any(|w| w == needle));
        // TeX Gyre names superscript digits differently from the standard encodings.
        let needle = b"/Differences [39 /quoteright 96 /quoteleft 129 /quotesingle 178 /two.superior 179 /three.superior 185 /one.superior]";
        assert!(pdf.windows(needle.len()).any(|w| w == needle));
        for face in &FACES {
            let afm = face.metrics().unwrap();
            let st = style(&afm.family_name, afm.is_bold(), afm.is_italic());
            let font = bundled().resolve_type1_font(&st).unwrap();
            assert_eq!(font.font_name, afm.font_name);
            wp_core::export::parse_pfb_segments(&font.pfb_bytes).unwrap();
        }
    }

    /// The signs, pictures, mathematics and Greek of WP's sets 4, 5, 6 and 8 have a picture each: a hollow box stands only
    /// for those listed here. (Of phonetic signs, large mathematics and Hebrew, sets 2, 7 and 9, most are missing.)
    #[test]
    fn known_signs_of_wp_do_not_show_as_a_hollow_box() {
        let catalog = FontCatalog::from_dirs(&[]);
        let st = style("Roman-WP", false, false);
        let picture = |ch| catalog.with_cached_glyph(&st, 100, RasterMode::Monochrome, ch, |g| format!("{g:?}"));
        let missing = picture('\u{E000}');
        let mut boxes = String::new();
        for (set, number) in [4, 5, 6, 8].into_iter().flat_map(|set| (0..=255u8).map(move |n| (set, n))) {
            let Some(ch) = wp_core::wp_extended_char_to_unicode(set, number) else { continue };
            if picture(ch).is_none_or(|p| Some(p) == missing) {
                boxes.push(ch);
            }
        }
        assert_eq!(boxes, "⁎‛‟℞₣₢₠℆␉␌␍␊␤␋₦₨ℒℭℨ⋤⋥⋠⋡⋢⋣ℱℋ");
    }

    /// Letters the free fixed-pitch face lacks come from the one with serifs, as WP takes them from its own font.
    #[test]
    fn accented_letters_in_a_face_of_one_width_are_no_boxes() {
        let catalog = FontCatalog::from_dirs(&[]);
        let picture = |family, bold, ch| {
            catalog.with_cached_glyph(&style(family, bold, false), 100, RasterMode::Monochrome, ch, |g| format!("{g:?}")).unwrap()
        };
        for ch in "ąńŐěū".chars() {
            assert_ne!(picture("Courier-WP", false, ch), picture("Courier-WP", false, '\u{E000}'), "{ch}");
            assert_eq!(picture("Courier-WP", false, ch), picture("Roman-WP", false, ch), "{ch}");
            // And bold text has the regular letter, made thicker once.
            assert_eq!(picture("Helve-WP", true, ch), picture("Roman-WP", true, ch), "{ch}");
        }
    }
}
