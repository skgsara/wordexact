//! Deterministic pure-Rust PostScript (Level 3 DSC) and PDF 1.4 exporters.
//!
//! Uses strictly exact integer math (`1 WPU = 0.06 pt = 6 centipt`;
//! `1/50 pt = 0.02 pt = 2 centipt`) with zero floating-point formatting,
//! zero timestamps, and zero random IDs so output bytes are bit-for-bit
//! identical across Linux, macOS, and Windows.

use crate::layout::{DocumentLayout, FontStyle, PageLayout, PositionedGlyph};
use std::collections::BTreeMap;
use std::fmt::Write;

/// Map a WP 1/50th-point font size (`600` = `12.00 pt`) to exact hundredths of a point.
#[inline]
fn size_50pt_to_centipt(size_50pt: u32) -> i64 {
    size_50pt as i64 * 2
}

/// Map a WPU coordinate (`1200 WPU` = `72.00 pt`) to exact hundredths of a point.
#[inline]
fn wpu_to_centipt(wpu: i32) -> i64 {
    wpu as i64 * 6
}

/// Format an integer number of hundredths of a point with exactly 2 decimal places.
///
/// Examples: `7200 -> "72.00"`, `-150 -> "-1.50"`, `5 -> "0.05"`, `0 -> "0.00"`.
pub fn fmt_centipt(c: i64) -> String {
    if c < 0 {
        let abs = c.unsigned_abs();
        format!("-{}.{:02}", abs / 100, abs % 100)
    } else {
        format!("{}.{:02}", c / 100, c % 100)
    }
}

/// Map a WordPerfect `FontStyle` to a deterministic PDF/PostScript Base-14 font name.
pub fn base14_font_name(style: &FontStyle) -> &'static str {
    let fam = style.family.to_ascii_lowercase();
    if fam.contains("courier") || fam.contains("mono") {
        match (style.bold, style.italic) {
            (false, false) => "Courier",
            (true, false) => "Courier-Bold",
            (false, true) => "Courier-Oblique",
            (true, true) => "Courier-BoldOblique",
        }
    } else if fam.contains("helve")
        || fam.contains("arial")
        || fam.contains("swiss")
        || fam.contains("univers")
        || fam.contains("sans")
    {
        match (style.bold, style.italic) {
            (false, false) => "Helvetica",
            (true, false) => "Helvetica-Bold",
            (false, true) => "Helvetica-Oblique",
            (true, true) => "Helvetica-BoldOblique",
        }
    } else {
        match (style.bold, style.italic) {
            (false, false) => "Times-Roman",
            (true, false) => "Times-Bold",
            (false, true) => "Times-Italic",
            (true, true) => "Times-BoldItalic",
        }
    }
}

/// Encode a Unicode character into a single WinAnsi (CP1252 / Latin-1) byte.
pub fn char_to_winansi(ch: char) -> u8 {
    let code = ch as u32;
    if (0x20..=0x7E).contains(&code) || (0xA0..=0xFF).contains(&code) {
        return code as u8;
    }
    match ch {
        '€' => 0x80,
        '‚' => 0x82,
        '„' => 0x84,
        '…' => 0x85,
        '‘' => 0x91,
        '’' => 0x92,
        '“' => 0x93,
        '”' => 0x94,
        '•' => 0x95,
        '–' => 0x96,
        '—' => 0x97,
        '™' => 0x99,
        _ => b'?',
    }
}

/// Append a single WinAnsi byte escaped for a PostScript/PDF literal string `(...)`.
fn push_escaped_winansi(out: &mut String, byte: u8) {
    match byte {
        b'(' => out.push_str("\\("),
        b')' => out.push_str("\\)"),
        b'\\' => out.push_str("\\\\"),
        0x20..=0x7E => out.push(byte as char),
        _ => {
            let _ = write!(out, "\\{byte:03o}");
        }
    }
}

/// Format a literal PostScript/PDF string for a single character.
fn format_glyph_string(ch: char) -> String {
    let mut s = String::with_capacity(6);
    s.push('(');
    push_escaped_winansi(&mut s, char_to_winansi(ch));
    s.push(')');
    s
}

/// Compute bottom-up page-space Y coordinate in centipt from top-down WPU `y_wpu`.
#[inline]
fn page_y_centipt(page_height_wpu: i32, y_wpu: i32) -> i64 {
    wpu_to_centipt(page_height_wpu - y_wpu)
}

/// Compute bounding-box bottom/height in centipt for a glyph's reverse-video background rect.
fn reverse_box_centipt(page_height_wpu: i32, g: &PositionedGlyph) -> (i64, i64, i64, i64) {
    let size_c = size_50pt_to_centipt(g.style.size_50pt);
    let x_c = wpu_to_centipt(g.x_wpu);
    let w_c = wpu_to_centipt(g.advance_wpu).max(0);
    let base_y_c = page_y_centipt(page_height_wpu, g.baseline_y_wpu);
    let desc_c = (size_c * 22) / 100;
    let h_c = size_c;
    (x_c, base_y_c - desc_c, w_c, h_c)
}

/// Decoration rule segment `(x_c, y_c, w_c, thickness_c)` in bottom-up centipt coordinates.
fn decoration_rules_centipt(
    page_height_wpu: i32,
    g: &PositionedGlyph,
) -> Vec<(i64, i64, i64, i64)> {
    let mut rules = Vec::new();
    let x_c = wpu_to_centipt(g.x_wpu);
    let w_c = wpu_to_centipt(g.advance_wpu);
    if w_c <= 0 {
        return rules;
    }
    let thick_c = wpu_to_centipt(g.underline_thickness_wpu.max(10));
    if g.underline || g.double_underline {
        let y_c = page_y_centipt(page_height_wpu, g.baseline_y_wpu + g.underline_offset_wpu);
        rules.push((x_c, y_c, w_c, thick_c));
        if g.double_underline {
            rules.push((x_c, y_c - 2 * thick_c, w_c, thick_c));
        }
    }
    if g.strikeout {
        let y_c = page_y_centipt(page_height_wpu, g.baseline_y_wpu - g.strikeout_offset_wpu);
        rules.push((x_c, y_c, w_c, thick_c));
    }
    rules
}

/// Export a single laid-out page as deterministic PostScript (DSC 3.0) bytes.
pub fn export_postscript(layout: &PageLayout) -> Vec<u8> {
    export_postscript_pages(&[layout])
}

/// Export all pages of a `DocumentLayout` as deterministic PostScript (DSC 3.0) bytes.
pub fn export_postscript_document(layout: &DocumentLayout) -> Vec<u8> {
    let refs: Vec<&PageLayout> = layout.pages.iter().collect();
    export_postscript_pages(&refs)
}

fn export_postscript_pages(pages: &[&PageLayout]) -> Vec<u8> {
    let first_w = pages.first().map(|p| p.page_width_wpu).unwrap_or(10_200);
    let first_h = pages.first().map(|p| p.page_height_wpu).unwrap_or(13_200);
    let max_w = pages
        .iter()
        .map(|p| p.page_width_wpu)
        .max()
        .unwrap_or(first_w);
    let max_h = pages
        .iter()
        .map(|p| p.page_height_wpu)
        .max()
        .unwrap_or(first_h);
    let pw_c = wpu_to_centipt(max_w);
    let ph_c = wpu_to_centipt(max_h);
    let bb_w = (pw_c + 99) / 100;
    let bb_h = (ph_c + 99) / 100;
    let setup_pw_c = wpu_to_centipt(first_w);
    let setup_ph_c = wpu_to_centipt(first_h);

    // Collect deterministic sorted list of used Base-14 font names across all pages.
    let mut fonts: BTreeMap<&'static str, ()> = BTreeMap::new();
    for page in pages {
        for line in page.all_drawable_lines() {
            for g in &line.glyphs {
                fonts.insert(base14_font_name(&g.style), ());
            }
        }
    }

    let mut ps = String::new();
    ps.push_str("%!PS-Adobe-3.0\n");
    ps.push_str("%%Creator: wordexact\n");
    ps.push_str("%%LanguageLevel: 3\n");
    let _ = writeln!(ps, "%%BoundingBox: 0 0 {bb_w} {bb_h}");
    let _ = writeln!(
        ps,
        "%%HiResBoundingBox: 0 0 {} {}",
        fmt_centipt(pw_c),
        fmt_centipt(ph_c)
    );
    let _ = writeln!(ps, "%%Pages: {}", pages.len());
    if !fonts.is_empty() {
        let names: Vec<&str> = fonts.keys().copied().collect();
        let _ = writeln!(ps, "%%DocumentNeededResources: font {}", names.join(" "));
    }
    ps.push_str("%%EndComments\n");

    ps.push_str("%%BeginProlog\n");
    ps.push_str("/WE_Dict 16 dict def\n");
    ps.push_str("WE_Dict begin\n");
    // Re-encode a Base-14 font using WinAnsiEncoding (ISOLatin1 + CP1252 punctuation).
    ps.push_str("/WE_MakeWinAnsi {\n");
    ps.push_str("  exch findfont dup length dict begin\n");
    ps.push_str("    { 1 index /FID ne { def } { pop pop } ifelse } forall\n");
    ps.push_str("    ISOLatin1Encoding dup length array copy\n");
    ps.push_str("    dup 45 /hyphen put\n");
    ps.push_str("    dup 128 /Euro put\n");
    ps.push_str("    dup 130 /quotesinglbase put\n");
    ps.push_str("    dup 132 /quotedblbase put\n");
    ps.push_str("    dup 133 /ellipsis put\n");
    ps.push_str("    dup 145 /quoteleft put\n");
    ps.push_str("    dup 146 /quoteright put\n");
    ps.push_str("    dup 147 /quotedblleft put\n");
    ps.push_str("    dup 148 /quotedblright put\n");
    ps.push_str("    dup 149 /bullet put\n");
    ps.push_str("    dup 150 /endash put\n");
    ps.push_str("    dup 151 /emdash put\n");
    ps.push_str("    dup 153 /trademark put\n");
    ps.push_str("    /Encoding exch def\n");
    ps.push_str("    currentdict\n");
    ps.push_str("  end definefont pop\n");
    ps.push_str("} bind def\n");
    ps.push_str("/SF { findfont exch scalefont setfont } bind def\n");
    ps.push_str("/T { moveto show } bind def\n");
    ps.push_str("/TO { moveto false charpath 0.30 setlinewidth stroke } bind def\n");
    let has_tables = pages
        .iter()
        .any(|p| !p.table_fills.is_empty() || !p.table_rules.is_empty());
    ps.push_str("/RF { rectfill } bind def\n");
    if has_tables {
        // Match PDF `re f` closed-path fill rasterization on 0.72 pt (1 px) table rules in Ghostscript.
        ps.push_str("/TF { 4 2 roll moveto 1 index 0 rlineto 0 exch rlineto neg 0 rlineto closepath fill } bind def\n");
    }
    ps.push_str("end\n");
    ps.push_str("%%EndProlog\n");

    ps.push_str("%%BeginSetup\n");
    let _ = writeln!(
        ps,
        "<< /PageSize [{} {}] >> setpagedevice",
        fmt_centipt(setup_pw_c),
        fmt_centipt(setup_ph_c)
    );
    ps.push_str("WE_Dict begin\n");
    for name in fonts.keys() {
        let _ = writeln!(ps, "/{name} /WE_{name} WE_MakeWinAnsi");
    }
    ps.push_str("end\n");
    ps.push_str("%%EndSetup\n");

    let mut prev_size = (first_w, first_h);
    for (i, layout) in pages.iter().enumerate() {
        let num = i + 1;
        let _ = writeln!(ps, "%%Page: {num} {num}");
        let cur_size = (layout.page_width_wpu, layout.page_height_wpu);
        if cur_size != prev_size {
            let _ = writeln!(
                ps,
                "<< /PageSize [{} {}] >> setpagedevice",
                fmt_centipt(wpu_to_centipt(cur_size.0)),
                fmt_centipt(wpu_to_centipt(cur_size.1))
            );
            prev_size = cur_size;
        }
        ps.push_str("gsave\n");
        ps.push_str("WE_Dict begin\n");
        render_ps_page_body(&mut ps, layout);
        ps.push_str("end\n");
        ps.push_str("grestore\n");
        ps.push_str("showpage\n");
    }
    ps.push_str("%%Trailer\n");
    ps.push_str("%%EOF\n");
    ps.into_bytes()
}

fn fmt_rgb_unit(v: u8) -> String {
    if v == 0 {
        "0".to_string()
    } else if v == 255 {
        "1".to_string()
    } else {
        let hundredths = ((v as i64) * 100 + 127) / 255;
        fmt_centipt(hundredths)
    }
}

fn rule_rect_centipt(page_height_wpu: i32, r: &crate::layout::LayoutRule) -> (i64, i64, i64, i64) {
    let t = r.thickness_wpu.max(12);
    if r.y0_wpu == r.y1_wpu {
        let x0 = r.x0_wpu.min(r.x1_wpu);
        let x1 = r.x0_wpu.max(r.x1_wpu);
        (
            wpu_to_centipt(x0),
            page_y_centipt(page_height_wpu, r.y0_wpu + t),
            wpu_to_centipt((x1 - x0) + t),
            wpu_to_centipt(t),
        )
    } else {
        let x0 = r.x0_wpu.min(r.x1_wpu);
        let x1 = r.x0_wpu.max(r.x1_wpu);
        let y0 = r.y0_wpu.min(r.y1_wpu);
        let y1 = r.y0_wpu.max(r.y1_wpu);
        (
            wpu_to_centipt(x0),
            page_y_centipt(page_height_wpu, y1 + t),
            wpu_to_centipt((x1 - x0).max(t)),
            wpu_to_centipt((y1 - y0) + t),
        )
    }
}

fn render_ps_page_body(ps: &mut String, layout: &PageLayout) {
    let mut cur_font: Option<(&'static str, i64)> = None;
    let mut cur_rgb: (u8, u8, u8) = (0, 0, 0);
    ps.push_str("0 0 0 setrgbcolor\n");

    for fill in &layout.table_fills {
        let rgb = (fill.rgb[0], fill.rgb[1], fill.rgb[2]);
        if cur_rgb != rgb {
            let _ = writeln!(
                ps,
                "{} {} {} setrgbcolor",
                fmt_rgb_unit(rgb.0),
                fmt_rgb_unit(rgb.1),
                fmt_rgb_unit(rgb.2)
            );
            cur_rgb = rgb;
        }
        let x_c = wpu_to_centipt(fill.x_wpu);
        let y_c = page_y_centipt(layout.page_height_wpu, fill.y_wpu + fill.height_wpu);
        let w_c = wpu_to_centipt(fill.width_wpu.max(0));
        let h_c = wpu_to_centipt(fill.height_wpu.max(0));
        let _ = writeln!(
            ps,
            "{} {} {} {} TF",
            fmt_centipt(x_c),
            fmt_centipt(y_c),
            fmt_centipt(w_c),
            fmt_centipt(h_c)
        );
    }
    for rule in &layout.table_rules {
        let rgb = (rule.rgb[0], rule.rgb[1], rule.rgb[2]);
        if cur_rgb != rgb {
            let _ = writeln!(
                ps,
                "{} {} {} setrgbcolor",
                fmt_rgb_unit(rgb.0),
                fmt_rgb_unit(rgb.1),
                fmt_rgb_unit(rgb.2)
            );
            cur_rgb = rgb;
        }
        let (rx, ry, rw, rh) = rule_rect_centipt(layout.page_height_wpu, rule);
        let _ = writeln!(
            ps,
            "{} {} {} {} TF",
            fmt_centipt(rx),
            fmt_centipt(ry),
            fmt_centipt(rw),
            fmt_centipt(rh)
        );
    }

    for line in layout.all_drawable_lines() {
        for g in &line.glyphs {
            let x_c = wpu_to_centipt(g.x_wpu);
            let y_c = page_y_centipt(layout.page_height_wpu, g.baseline_y_wpu);
            let font_name = base14_font_name(&g.style);
            let size_c = size_50pt_to_centipt(g.style.size_50pt);

            // Background reverse-video box.
            if g.reverse_video {
                let (bx, by, bw, bh) = reverse_box_centipt(layout.page_height_wpu, g);
                if cur_rgb != (0, 0, 0) {
                    ps.push_str("0 0 0 setrgbcolor\n");
                    cur_rgb = (0, 0, 0);
                }
                let _ = writeln!(
                    ps,
                    "{} {} {} {} RF",
                    fmt_centipt(bx),
                    fmt_centipt(by),
                    fmt_centipt(bw),
                    fmt_centipt(bh)
                );
            }

            let fg_rgb = if g.reverse_video {
                (255, 255, 255)
            } else if g.redline {
                (191, 0, 0)
            } else {
                (0, 0, 0)
            };

            // Draw glyph text (skip spaces unless reverse_video already painted backdrop).
            if !g.is_space {
                if cur_font != Some((font_name, size_c)) {
                    let _ = writeln!(ps, "{} /WE_{font_name} SF", fmt_centipt(size_c));
                    cur_font = Some((font_name, size_c));
                }
                let lit = format_glyph_string(g.ch);
                if g.shadow {
                    if cur_rgb != (128, 128, 128) {
                        ps.push_str("0.50 0.50 0.50 setrgbcolor\n");
                        cur_rgb = (128, 128, 128);
                    }
                    let _ = writeln!(
                        ps,
                        "{lit} {} {} T",
                        fmt_centipt(x_c + 60),
                        fmt_centipt(y_c - 60)
                    );
                }
                if cur_rgb != fg_rgb {
                    match fg_rgb {
                        (0, 0, 0) => ps.push_str("0 0 0 setrgbcolor\n"),
                        (255, 255, 255) => ps.push_str("1 1 1 setrgbcolor\n"),
                        _ => ps.push_str("0.75 0 0 setrgbcolor\n"),
                    }
                    cur_rgb = fg_rgb;
                }
                if g.outline {
                    let _ = writeln!(ps, "{lit} {} {} TO", fmt_centipt(x_c), fmt_centipt(y_c));
                } else {
                    let _ = writeln!(ps, "{lit} {} {} T", fmt_centipt(x_c), fmt_centipt(y_c));
                }
            }

            // Decorations (underline / double underline / strikeout).
            let rules = decoration_rules_centipt(layout.page_height_wpu, g);
            if !rules.is_empty() {
                if cur_rgb != fg_rgb {
                    match fg_rgb {
                        (0, 0, 0) => ps.push_str("0 0 0 setrgbcolor\n"),
                        (255, 255, 255) => ps.push_str("1 1 1 setrgbcolor\n"),
                        _ => ps.push_str("0.75 0 0 setrgbcolor\n"),
                    }
                    cur_rgb = fg_rgb;
                }
                for (rx, ry, rw, rh) in rules {
                    let _ = writeln!(
                        ps,
                        "{} {} {} {} RF",
                        fmt_centipt(rx),
                        fmt_centipt(ry),
                        fmt_centipt(rw),
                        fmt_centipt(rh)
                    );
                }
            }
        }
    }
}

/// Export a single laid-out page as deterministic PDF 1.4 bytes.
pub fn export_pdf(layout: &PageLayout) -> Vec<u8> {
    export_pdf_pages(&[layout])
}

/// Export all pages of a `DocumentLayout` as deterministic PDF 1.4 bytes.
pub fn export_pdf_document(layout: &DocumentLayout) -> Vec<u8> {
    let refs: Vec<&PageLayout> = layout.pages.iter().collect();
    export_pdf_pages(&refs)
}

fn render_pdf_page_stream(layout: &PageLayout, font_map: &BTreeMap<&'static str, String>) -> String {
    let mut content = String::new();
    let mut in_text = false;
    let mut cur_font: Option<(&'static str, i64)> = None;
    let mut cur_rgb: (u8, u8, u8) = (0, 0, 0);
    let mut cur_tr: u8 = 0;

    let set_rgb = |out: &mut String, cur: &mut (u8, u8, u8), rgb: (u8, u8, u8)| {
        if *cur != rgb {
            match rgb {
                (0, 0, 0) => out.push_str("0 0 0 rg 0 0 0 RG\n"),
                (255, 255, 255) => out.push_str("1 1 1 rg 1 1 1 RG\n"),
                (128, 128, 128) => out.push_str("0.50 0.50 0.50 rg 0.50 0.50 0.50 RG\n"),
                _ => out.push_str("0.75 0 0 rg 0.75 0 0 RG\n"),
            }
            *cur = rgb;
        }
    };

    content.push_str("0 0 0 rg 0 0 0 RG\n");
    for fill in &layout.table_fills {
        let rgb = (fill.rgb[0], fill.rgb[1], fill.rgb[2]);
        if cur_rgb != rgb {
            let _ = writeln!(
                content,
                "{} {} {} rg {} {} {} RG",
                fmt_rgb_unit(rgb.0),
                fmt_rgb_unit(rgb.1),
                fmt_rgb_unit(rgb.2),
                fmt_rgb_unit(rgb.0),
                fmt_rgb_unit(rgb.1),
                fmt_rgb_unit(rgb.2)
            );
            cur_rgb = rgb;
        }
        let x_c = wpu_to_centipt(fill.x_wpu);
        let y_c = page_y_centipt(layout.page_height_wpu, fill.y_wpu + fill.height_wpu);
        let w_c = wpu_to_centipt(fill.width_wpu.max(0));
        let h_c = wpu_to_centipt(fill.height_wpu.max(0));
        let _ = writeln!(
            content,
            "{} {} {} {} re f",
            fmt_centipt(x_c),
            fmt_centipt(y_c),
            fmt_centipt(w_c),
            fmt_centipt(h_c)
        );
    }
    for rule in &layout.table_rules {
        let rgb = (rule.rgb[0], rule.rgb[1], rule.rgb[2]);
        if cur_rgb != rgb {
            let _ = writeln!(
                content,
                "{} {} {} rg {} {} {} RG",
                fmt_rgb_unit(rgb.0),
                fmt_rgb_unit(rgb.1),
                fmt_rgb_unit(rgb.2),
                fmt_rgb_unit(rgb.0),
                fmt_rgb_unit(rgb.1),
                fmt_rgb_unit(rgb.2)
            );
            cur_rgb = rgb;
        }
        let (rx, ry, rw, rh) = rule_rect_centipt(layout.page_height_wpu, rule);
        let _ = writeln!(
            content,
            "{} {} {} {} re f",
            fmt_centipt(rx),
            fmt_centipt(ry),
            fmt_centipt(rw),
            fmt_centipt(rh)
        );
    }
    for line in layout.all_drawable_lines() {
        for g in &line.glyphs {
            let x_c = wpu_to_centipt(g.x_wpu);
            let y_c = page_y_centipt(layout.page_height_wpu, g.baseline_y_wpu);
            let font_name = base14_font_name(&g.style);
            let size_c = size_50pt_to_centipt(g.style.size_50pt);
            let fg_rgb = if g.reverse_video {
                (255, 255, 255)
            } else if g.redline {
                (191, 0, 0)
            } else {
                (0, 0, 0)
            };

            if g.reverse_video {
                if in_text {
                    content.push_str("ET\n");
                    in_text = false;
                }
                set_rgb(&mut content, &mut cur_rgb, (0, 0, 0));
                let (bx, by, bw, bh) = reverse_box_centipt(layout.page_height_wpu, g);
                let _ = writeln!(
                    content,
                    "{} {} {} {} re f",
                    fmt_centipt(bx),
                    fmt_centipt(by),
                    fmt_centipt(bw),
                    fmt_centipt(bh)
                );
            }

            if !g.is_space {
                if !in_text {
                    content.push_str("BT\n");
                    in_text = true;
                }
                if cur_font != Some((font_name, size_c)) {
                    let res_name = &font_map[font_name];
                    let _ = writeln!(content, "/{res_name} {} Tf", fmt_centipt(size_c));
                    cur_font = Some((font_name, size_c));
                }
                let lit = format_glyph_string(g.ch);
                if g.shadow {
                    if cur_tr != 0 {
                        content.push_str("0 Tr\n");
                        cur_tr = 0;
                    }
                    set_rgb(&mut content, &mut cur_rgb, (128, 128, 128));
                    let _ = writeln!(
                        content,
                        "1 0 0 1 {} {} Tm {lit} Tj",
                        fmt_centipt(x_c + 60),
                        fmt_centipt(y_c - 60)
                    );
                }
                let want_tr = if g.outline { 1 } else { 0 };
                if cur_tr != want_tr {
                    if want_tr == 1 {
                        content.push_str("0.30 w\n");
                    }
                    let _ = writeln!(content, "{want_tr} Tr");
                    cur_tr = want_tr;
                }
                set_rgb(&mut content, &mut cur_rgb, fg_rgb);
                let _ = writeln!(
                    content,
                    "1 0 0 1 {} {} Tm {lit} Tj",
                    fmt_centipt(x_c),
                    fmt_centipt(y_c)
                );
            }

            let rules = decoration_rules_centipt(layout.page_height_wpu, g);
            if !rules.is_empty() {
                if in_text {
                    content.push_str("ET\n");
                    in_text = false;
                }
                set_rgb(&mut content, &mut cur_rgb, fg_rgb);
                for (rx, ry, rw, rh) in rules {
                    let _ = writeln!(
                        content,
                        "{} {} {} {} re f",
                        fmt_centipt(rx),
                        fmt_centipt(ry),
                        fmt_centipt(rw),
                        fmt_centipt(rh)
                    );
                }
            }
        }
    }
    if in_text {
        content.push_str("ET\n");
    }
    content
}

fn export_pdf_pages(pages: &[&PageLayout]) -> Vec<u8> {
    // Deterministic sorted Base-14 fonts -> /F1, /F2, ... across all pages.
    let mut font_map: BTreeMap<&'static str, String> = BTreeMap::new();
    for page in pages {
        for line in page.all_drawable_lines() {
            for g in &line.glyphs {
                font_map.entry(base14_font_name(&g.style)).or_default();
            }
        }
    }
    let font_list: Vec<&'static str> = font_map.keys().copied().collect();
    for (idx, name) in font_list.iter().enumerate() {
        font_map.insert(*name, format!("F{}", idx + 1));
    }

    let n = pages.len();
    let font_base_id = 3 + 2 * n;

    // Assemble PDF 1.4 binary with exact byte-offset xref table.
    let mut pdf = Vec::<u8>::new();
    pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");

    let mut offsets = Vec::<usize>::new();
    let push_obj = |pdf: &mut Vec<u8>, offsets: &mut Vec<usize>, id: usize, body: &[u8]| {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
        pdf.extend_from_slice(body);
        if !body.ends_with(b"\n") {
            pdf.push(b'\n');
        }
        pdf.extend_from_slice(b"endobj\n");
    };

    // 1: Catalog
    push_obj(
        &mut pdf,
        &mut offsets,
        1,
        b"<< /Type /Catalog /Pages 2 0 R >>",
    );
    // 2: Pages (Kids: 3, 5, ..., 3 + 2*(N-1))
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 3 + 2 * i)).collect();
    let pages_dict = format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" "));
    push_obj(&mut pdf, &mut offsets, 2, pages_dict.as_bytes());

    let mut font_res = String::new();
    for (idx, name) in font_list.iter().enumerate() {
        let obj_id = font_base_id + idx;
        let res_name = &font_map[name];
        let _ = write!(font_res, " /{res_name} {obj_id} 0 R");
    }

    // 3 + 2*i: Page dict, 4 + 2*i: Content stream
    for (i, layout) in pages.iter().enumerate() {
        let page_obj_id = 3 + 2 * i;
        let content_obj_id = 4 + 2 * i;
        let pw_c = wpu_to_centipt(layout.page_width_wpu);
        let ph_c = wpu_to_centipt(layout.page_height_wpu);
        let page_dict = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << /Font <<{font_res} >> >> /Contents {content_obj_id} 0 R >>",
            fmt_centipt(pw_c),
            fmt_centipt(ph_c)
        );
        push_obj(&mut pdf, &mut offsets, page_obj_id, page_dict.as_bytes());

        let content = render_pdf_page_stream(layout, &font_map);
        let content_bytes = content.as_bytes();
        let mut stream_obj =
            format!("<< /Length {} >>\nstream\n", content_bytes.len()).into_bytes();
        stream_obj.extend_from_slice(content_bytes);
        stream_obj.extend_from_slice(b"endstream");
        push_obj(&mut pdf, &mut offsets, content_obj_id, &stream_obj);
    }

    // (3 + 2*N)..: Base-14 Type1 Font dictionaries
    for (idx, name) in font_list.iter().enumerate() {
        let obj_id = font_base_id + idx;
        let font_dict = format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding /WinAnsiEncoding >>"
        );
        push_obj(&mut pdf, &mut offsets, obj_id, font_dict.as_bytes());
    }

    let xref_offset = pdf.len();
    let total_objs = offsets.len() + 1;
    pdf.extend_from_slice(format!("xref\n0 {total_objs}\n").as_bytes());
    pdf.extend_from_slice(b"0000000000 65535 f \n");
    for off in offsets {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    let trailer = format!(
        "trailer\n<< /Size {total_objs} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n"
    );
    pdf.extend_from_slice(trailer.as_bytes());
    pdf
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codes::{Attribute, Token};
    use crate::document::Document;
    use crate::layout::{layout_document, FallbackMetrics, LayoutOptions};

    #[test]
    fn centipt_and_winansi_formatting_are_exact() {
        assert_eq!(fmt_centipt(0), "0.00");
        assert_eq!(fmt_centipt(5), "0.05");
        assert_eq!(fmt_centipt(7200), "72.00");
        assert_eq!(fmt_centipt(-150), "-1.50");
        assert_eq!(fmt_centipt(-7), "-0.07");

        assert_eq!(char_to_winansi('A'), b'A');
        assert_eq!(char_to_winansi('é'), 0xE9);
        assert_eq!(char_to_winansi('—'), 0x97);
        assert_eq!(char_to_winansi('€'), 0x80);
        assert_eq!(format_glyph_string('('), "(\\()");
        assert_eq!(format_glyph_string('\\'), "(\\\\)");
        assert_eq!(format_glyph_string('é'), "(\\351)");
    }

    #[test]
    fn export_ps_and_pdf_are_valid_and_deterministic() {
        let mut doc = Document::new();
        doc.insert_str("Plain (paren) \\ ");
        doc.toggle_attribute(Attribute::Bold);
        doc.insert_str("Bold");
        doc.toggle_attribute(Attribute::Italic);
        doc.insert_str(" BI");
        doc.toggle_attribute(Attribute::Italic);
        doc.toggle_attribute(Attribute::Bold);
        doc.insert_str("\n");
        doc.toggle_attribute(Attribute::Underline);
        doc.insert_str("Und");
        doc.toggle_attribute(Attribute::Underline);
        doc.insert_str(" ");
        doc.toggle_attribute(Attribute::DoubleUnderline);
        doc.insert_str("Dbl");
        doc.toggle_attribute(Attribute::DoubleUnderline);
        doc.insert_str(" ");
        doc.toggle_attribute(Attribute::Strikeout);
        doc.insert_str("Stk");
        doc.toggle_attribute(Attribute::Strikeout);
        doc.insert_str(" ");
        doc.toggle_attribute(Attribute::Redline);
        doc.insert_str("Red");
        doc.toggle_attribute(Attribute::Redline);
        doc.insert_str(" ");
        doc.toggle_attribute(Attribute::ReverseVideo);
        doc.insert_str("Rev");
        doc.toggle_attribute(Attribute::ReverseVideo);
        doc.insert_str(" ");
        doc.toggle_attribute(Attribute::Outline);
        doc.insert_str("Out");
        doc.toggle_attribute(Attribute::Outline);
        doc.insert_str(" ");
        doc.toggle_attribute(Attribute::Shadow);
        doc.insert_str("Shd");
        doc.toggle_attribute(Attribute::Shadow);
        doc.insert_token(Token::Char('—'));
        doc.insert_token(Token::Char('©'));

        let layout = layout_document(&doc, &FallbackMetrics, &LayoutOptions::default());

        let ps1 = export_postscript(&layout);
        let ps2 = export_postscript(&layout);
        assert_eq!(ps1, ps2);
        let ps_text = String::from_utf8(ps1).expect("PS is ASCII");
        assert!(ps_text.starts_with("%!PS-Adobe-3.0\n"));
        assert!(ps_text.contains("%%BeginProlog\n"));
        assert!(ps_text.contains("dup 45 /hyphen put\n"));
        assert!(ps_text.contains("%%Page: 1 1\n"));
        assert!(ps_text.contains("WE_Times-Roman"));
        assert!(ps_text.contains("WE_Times-BoldItalic"));
        assert!(ps_text.contains("(\\()"));
        assert!(ps_text.contains("(\\\\)"));
        assert!(ps_text.contains("(\\227)")); // emdash
        assert!(ps_text.contains("(\\251)")); // copyright
        assert!(ps_text.ends_with("showpage\n%%Trailer\n%%EOF\n"));

        let pdf1 = export_pdf(&layout);
        let pdf2 = export_pdf(&layout);
        assert_eq!(pdf1, pdf2);
        assert!(pdf1.starts_with(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n"));
        assert!(pdf1.ends_with(b"%%EOF\n"));

        // Verify every xref byte offset points directly to its matching "<id> 0 obj\n".
        let startxref_pos = pdf1
            .windows(b"startxref\n".len())
            .rposition(|w| w == b"startxref\n")
            .expect("startxref");
        let after_startxref = std::str::from_utf8(&pdf1[startxref_pos + 10..]).unwrap();
        let xref_off: usize = after_startxref
            .lines()
            .next()
            .unwrap()
            .parse()
            .expect("valid startxref offset");
        assert!(pdf1[xref_off..].starts_with(b"xref\n"));

        let xref_section = std::str::from_utf8(&pdf1[xref_off..startxref_pos]).unwrap();
        let xref_lines: Vec<&str> = xref_section.lines().collect();
        assert_eq!(xref_lines[0], "xref");
        let count: usize = xref_lines[1].split_whitespace().nth(1).unwrap().parse().unwrap();
        assert_eq!(xref_lines[2], "0000000000 65535 f ");
        for obj_id in 1..count {
            let entry = xref_lines[2 + obj_id];
            assert_eq!(entry.len(), 19, "xref entry must be 19 bytes (before LF)");
            let off: usize = entry[..10].parse().unwrap();
            let prefix = format!("{obj_id} 0 obj\n");
            assert!(
                pdf1[off..].starts_with(prefix.as_bytes()),
                "xref obj {obj_id} offset {off} mismatch"
            );
        }
    }
}
