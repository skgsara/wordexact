//! Parity with WordPerfect 8.1: the glyph bitmaps of `wp_render::t1` against the bitmaps that
//! WP itself made from the same fonts.
//!
//! `tests/data/wp_glyphs_texgyre.txt` holds what live WP 8.1 printed for the twelve bundled
//! TeX Gyre faces (characters 33 to 126, seven sizes from 12 to 50 pixels per em); how it was
//! made is in `docs/re/29-glyph-rasterizer.md`, section 11. Two bitmaps are equal when the
//! same pixels are set relative to the glyph origin.

use std::collections::BTreeSet;
use std::path::Path;

use wp_render::t1::{self, parse::wp_latin_glyph_name, Font, SizedFont};

/// Glyphs known to differ from WP, as (file stem and font name, size in 1/50 pt, character code). The test
/// fails when a listed glyph is equal after all, so this list can only shrink.
const KNOWN_DIFFERENCES: &[(&str, u32, u8)] = &[];

type Ink = BTreeSet<(i32, i32)>;

fn ink_of_rows(left: i32, top: i32, rows: &[&str]) -> Ink {
    let mut ink = Ink::new();
    for (r, row) in rows.iter().enumerate() {
        for (i, digit) in row.bytes().enumerate() {
            let v = (digit as char).to_digit(16).expect("hexadecimal row");
            for b in 0..4 {
                if v & (8 >> b) != 0 {
                    ink.insert((left + (i * 4 + b) as i32, top - 1 - r as i32));
                }
            }
        }
    }
    ink
}

fn ink_of_bitmap(bm: &t1::Bitmap) -> Ink {
    let mut ink = Ink::new();
    for r in 0..bm.height {
        for c in 0..bm.width {
            if bm.get(c, r) {
                ink.insert((bm.left + c as i32, bm.top - 1 - r as i32));
            }
        }
    }
    ink
}

/// Compare every glyph of a reference file; returns faces, glyphs compared, the glyphs that
/// differ and the glyphs the file itself lists as known to differ.
fn compare(file: &str) -> (u32, u32, BTreeSet<(String, u32, u8)>, BTreeSet<(String, u32, u8)>) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(root.join("tests/data").join(file)).expect("reference data");
    let mut font: Option<(String, Font, bool)> = None;
    let mut size = 0u32;
    let mut ppem = 0u32;
    let (mut faces, mut compared) = (0u32, 0u32);
    let mut differing: BTreeSet<(String, u32, u8)> = BTreeSet::new();
    let mut listed: BTreeSet<(String, u32, u8)> = BTreeSet::new();
    for line in text.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let words: Vec<&str> = line.split(' ').collect();
        match words[0] {
            "face" => {
                let stem = words[1];
                let bytes = std::fs::read(root.join(format!("assets/fonts/tex-gyre/{stem}.pfb"))).expect("bundled font");
                let mut parsed = Font::parse(&bytes).expect("bundled font parses");
                // What WP was given differs from the bundled file as the words after the name say.
                let mut slanted = false;
                for option in &words[3..] {
                    if let Some(list) = option.strip_prefix("family-blues=") {
                        parsed.private.family_blues =
                            list.split(',').map(|v| t1::fixed::from_int(v.parse().expect("a zone value"))).collect();
                    } else if let Some(v) = option.strip_prefix("language-group=") {
                        parsed.private.language_group = v.parse().expect("a number");
                    } else if *option == "slanted" {
                        slanted = true;
                    } else {
                        // WP's PostScript does not embolden a face that has no bold (note 29, 5.2).
                        assert_eq!(*option, "bold-attribute", "{line}");
                    }
                }
                if words.len() == 3 {
                    assert_eq!(parsed.font_name, words[2], "{stem}");
                }
                font = Some((words[1..].join(" "), parsed, slanted));
                faces += 1;
            }
            "size" => {
                size = words[1].parse().expect("size");
                ppem = words[2].parse().expect("pixels per em");
                // The size WP was asked for gives these pixels per em at 300 dpi (note 29, 2.1).
                assert_eq!(t1::hints::Scale::ppem_for(size, 300), ppem);
            }
            "differs" => {
                let (label, _, _) = font.as_ref().expect("a face line first");
                let at: u32 = words[1].parse().expect("size");
                for code in words[2].split(',') {
                    listed.insert((label.clone(), at, code.parse().expect("character code")));
                }
            }
            _ => {
                let (label, parsed, slanted) = font.as_ref().expect("a face line first");
                let code: u8 = words[0].parse().expect("character code");
                let left: i32 = words[1].parse().expect("left");
                let top: i32 = words[2].parse().expect("top");
                let rows: Vec<&str> = words.get(5).map_or(Vec::new(), |r| r.split('/').collect());
                assert_eq!(rows.len(), words[4].parse::<usize>().expect("height"), "{line}");
                let sized = SizedFont::new(parsed, ppem, *slanted).expect("size in range");
                let name = wp_latin_glyph_name(code).expect("a Latin character");
                let ours = sized.rasterize(name).map(|bm| ink_of_bitmap(&bm)).unwrap_or_default();
                compared += 1;
                if ours != ink_of_rows(left, top, &rows) {
                    differing.insert((label.clone(), size, code));
                }
            }
        }
    }
    (faces, compared, differing, listed)
}

#[test]
fn bitmaps_equal_the_ones_wordperfect_made_from_the_bundled_fonts() {
    let (faces, compared, differing, listed) = compare("wp_glyphs_texgyre.txt");
    assert_eq!(faces, 12);
    assert_eq!(compared, 12 * 7 * 94, "every glyph of the reference is compared");
    assert!(listed.is_empty());
    let known: BTreeSet<(String, u32, u8)> = KNOWN_DIFFERENCES.iter().map(|&(s, z, c)| (s.to_string(), z, c)).collect();
    let new: Vec<_> = differing.difference(&known).collect();
    let fixed: Vec<_> = known.difference(&differing).collect();
    assert!(new.is_empty(), "{} glyphs differ from WordPerfect's: {:?}", new.len(), new);
    assert!(fixed.is_empty(), "equal now, take them off the list: {fixed:?}");
}

/// Family zones, a slant made by WP for a family without an italic face, and the bold attribute
/// in print are equal to WP's throughout. `LanguageGroup 1` is not: WP spaces the stems of
/// such a font in a pass of its own that `t1` does not have; the glyphs it changes are listed
/// in the data file, and the list can only shrink.
#[test]
fn changed_copies_of_the_bundled_fonts_equal_wordperfect_except_for_language_group_1() {
    let (faces, compared, differing, listed) = compare("wp_glyphs_texgyre_variants.txt");
    assert_eq!(faces, 5);
    assert_eq!(compared, 5 * 7 * 94);
    assert!(listed.iter().all(|(face, _, _)| face.contains("language-group=1")), "only that face may have known differences");
    assert_eq!(listed.len(), 134);
    let new: Vec<_> = differing.difference(&listed).collect();
    let fixed: Vec<_> = listed.difference(&differing).collect();
    assert!(new.is_empty(), "{} glyphs differ from WordPerfect's: {:?}", new.len(), new);
    assert!(fixed.is_empty(), "equal now, take them off the `differs` lines: {fixed:?}");
}
