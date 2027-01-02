//! The macro commands for what an edit has done to boxes, tables, notes, headers and comments. The recorder of the
//! window asks for them after each edit, by comparing the document before and after it, so every way to the same
//! change records the same commands. They are the ones live WP 8.1's own recorder writes
//! (docs/re/10-macros-and-preferences.md, "Recording").

use crate::codes::{Attribute, HeaderFooterOccurrence, Token};
use crate::document::Document;
use crate::native_graphics::*;
use crate::native_table::{CellJustify, ColumnFormat, RowFormat};
use crate::table_formula::CellNumberFormat;
use crate::units::Wpu;

/// A measurement as WP writes it: `1.5"`.
pub(crate) fn inches(wpu: i32) -> String {
    let text = format!("{:.4}", Wpu(wpu).to_inches());
    let text = text.trim_end_matches('0');
    format!("{text}{}\"", if text.ends_with('.') { "0" } else { "" })
}

pub fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

/// The commands that type `text`.
fn typing(text: &str, out: &mut Vec<String>) {
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push("HardReturn ()".into());
        }
        for (k, part) in line.split('\t').enumerate() {
            if k > 0 {
                out.push("Tab ()".into());
            }
            if !part.is_empty() {
                out.push(format!("Type ({{Text: {}}})", quoted(part)));
            }
        }
    }
}

fn places(doc: &Document, is: impl Fn(&Document, usize) -> bool) -> Vec<usize> {
    (0..doc.tokens().len()).filter(|&i| matches!(&doc.tokens()[i], Token::RawVariable(_)) && is(doc, i)).collect()
}

fn group(doc: &Document, at: usize) -> Option<(u8, u8)> {
    match doc.tokens().get(at).as_deref() {
        Some(Token::RawVariable(v)) => Some((v.group, v.subgroup)),
        _ => None,
    }
}

/// The one place of `after` that `before` has not. `None` if there is none, or more than one.
fn new_one(before: &[usize], after: &[usize], first_change: usize) -> Option<usize> {
    (after.len() == before.len() + 1).then(|| after.iter().copied().find(|&i| i >= first_change)).flatten()
}

/// What changed from `before` to `after`, in WP's commands. `picture`: the file of a picture that was just inserted.
/// A part that is still empty is left open: what is typed next goes into it, and the window records `Close ()`.
pub fn commands_between(before: &Document, after: &Document, picture: Option<&str>) -> Vec<String> {
    let mut out = Vec::new();
    let (was, is) = (before.tokens().len(), after.tokens().len());
    let least = was.min(is);
    let first = (0..least).find(|&i| before.tokens().get(i) != after.tokens().get(i)).unwrap_or(least);
    let back = (1..=least - first).take_while(|&i| before.tokens().get(was - i) == after.tokens().get(is - i)).count();
    let code = |d: &Document, r: std::ops::Range<usize>| d.tokens().iter_range(r).any(|t| matches!(t, Token::RawVariable(_)));
    if !code(before, first..was - back) && !code(after, first..is - back) && before.wpd_prefix() == after.wpd_prefix() {
        return out; // only text
    }

    let is_box = |d: &Document, i: usize| d.box_at(i).is_some();
    let (old, new) = (places(before, is_box), places(after, is_box));
    if let Some(at) = new_one(&old, &new, first) {
        create_box(after, at, picture, &mut out);
        return out;
    }
    if old.len() == new.len() + 1 {
        let gone = old.iter().zip(&new).position(|(a, b)| before.box_at(*a) != after.box_at(*b)).unwrap_or(new.len());
        out.extend([format!("BoxEdit (BoxNumber: {})", gone + 1), "EditCut ()".into()]);
        return out;
    }
    if old.len() == new.len() {
        for (n, (a, b)) in old.iter().zip(&new).enumerate() {
            change_box(before, *a, after, *b, n + 1, picture, &mut out);
        }
        if !out.is_empty() {
            return out;
        }
    }

    for (subgroups, command) in [([0x00, 0x00], "FootnoteCreate"), ([0x02, 0x02], "EndnoteCreate")] {
        let is = |d: &Document, i: usize| group(d, i).is_some_and(|g| g.0 == 0xD7 && subgroups.contains(&g.1));
        if let Some(at) = new_one(&places(before, is), &places(after, is), first) {
            out.push(format!("{command} ()"));
            part(after, at, &mut out);
            return out;
        }
    }
    let is_comment = |d: &Document, i: usize| group(d, i) == Some((0xD4, 0x1D));
    if let Some(at) = new_one(&places(before, is_comment), &places(after, is_comment), first) {
        out.push("CommentCreate ()".into());
        part(after, at, &mut out);
        return out;
    }
    let names = ["HeaderA", "HeaderB", "FooterA", "FooterB", "WatermarkA", "WatermarkB"];
    for (subgroup, name) in (0u8..).zip(names) {
        let is = |d: &Document, i: usize| group(d, i) == Some((0xD6, subgroup));
        let (old, new) = (places(before, is), places(after, is));
        // One can also take the place of another.
        let other = || new.iter().copied().find(|&i| !old.iter().any(|&o| before.tokens().get(o) == after.tokens().get(i))).filter(|_| old.len() == new.len());
        if let Some(at) = new_one(&old, &new, first).or_else(other) {
            header(after, at, name, &mut out);
            return out;
        }
    }
    let is_mark = |d: &Document, i: usize| group(d, i) == Some((0xD4, 0x25));
    if let Some(at) = new_one(&places(before, is_mark), &places(after, is_mark), first) {
        if let Some((_, _, mark)) = after.bookmarks().into_iter().find(|b| b.0 == at && !b.2.is_quickmark && !b.2.generated) {
            out.push(format!("BookmarkCreate (Name: {})", quoted(&mark.name)));
        }
        return out;
    }
    table(before, after, &mut out);
    if out.is_empty() {
        out = crate::macro_record_codes::commands(before, first..was - back, after, first..is - back);
    }
    out
}

/// The text of a part that was made with text in it, and the command that leaves it.
fn part(doc: &Document, at: usize, out: &mut Vec<String>) {
    let text = doc.part_text(at).map(|p| p.1).unwrap_or_default();
    if !text.is_empty() {
        typing(&text, out);
        out.push("Close ()".into());
    }
}

fn header(doc: &Document, at: usize, name: &str, out: &mut Vec<String>) {
    let occurrence = match doc.tokens().get(at).as_deref() {
        Some(Token::RawVariable(v)) => v.header_footer_def().map(|d| d.1),
        _ => None,
    };
    if occurrence == Some(HeaderFooterOccurrence::Discontinue) || doc.part_at(at, false).is_none() {
        out.push(format!("{name} (Action: Off!)"));
        return;
    }
    let pages = match occurrence {
        Some(HeaderFooterOccurrence::Odd) => "; Occurrence: OddPages!",
        Some(HeaderFooterOccurrence::Even) => "; Occurrence: EvenPages!",
        _ => "",
    };
    out.push(format!("{name} (Action: Create!{pages})"));
    part(doc, at, out);
}

// ---- Boxes ----

fn style_word(style: i16) -> &'static str {
    match style {
        STYLE_TABLE => "Table",
        STYLE_TEXT => "Text",
        STYLE_USER => "User",
        STYLE_EQUATION => "Equation",
        STYLE_BUTTON => "Button",
        STYLE_WATERMARK => "WatermarkImage",
        STYLE_INLINE_EQUATION => "InlineEquation",
        STYLE_FIGURE => "Figure",
        _ => "Image",
    }
}

const SIDES: [&str; 4] = ["Left!", "Right!", "Center!", "FullAlign!"];
const LEVELS: [&str; 4] = ["Top!", "Bottom!", "Center!", "FullAlign!"];

/// The commands that make the settings of `old` those of `new`.
fn settings(old: &BoxSpec, new: &BoxSpec, out: &mut Vec<String>) {
    if old.general & 7 != new.general & 7 {
        let anchor = ["Page!", "Paragraph!", "Character!"][usize::from(new.general & 7).min(2)];
        out.push(format!("BoxAttachTo (Anchor: {anchor})"));
    }
    if (old.h_flags, old.h_offset, old.columns) != (new.h_flags, new.h_offset, new.columns) && new.general & 7 != 2 {
        out.push(match new.h_flags & 3 {
            0 => format!("BoxHorizontalPosition (Position: {})", inches(new.h_offset.into())),
            k => {
                let columns = if k == 2 { format!("; {}; {}", new.columns[0], new.columns[1]) } else { String::new() };
                let to = if k == 2 { "AlignColumns!" } else { "AlignMargins!" };
                let named = if k == 2 { ["", "", ""] } else { ["Alignment: ", "Position: ", "Offset: "] };
                let side = SIDES[usize::from(new.h_flags >> 2 & 3)];
                format!("BoxHorizontalAlignment ({}{to}; {}{side}; {}{}{columns})", named[0], named[1], named[2], inches(new.h_offset.into()))
            }
        });
    }
    if (old.v_flags & 0x1F, old.v_offset) != (new.v_flags & 0x1F, new.v_offset) {
        out.push(match (new.v_flags & 3, new.general & 7) {
            (0, _) | (_, 1) if new.v_flags >> 2 & 3 == 0 => format!("BoxVerticalPosition (Position: {})", inches(new.v_offset.into())),
            (_, anchor) => {
                let level = new.v_flags >> 2 & 3;
                let side = if anchor == 2 && level == 3 { "Baseline!" } else { LEVELS[usize::from(level)] };
                format!("BoxVerticalAlignment (Alignment: {side}; Offset: {})", inches(new.v_offset.into()))
            }
        });
    }
    for (name, old, new) in [("BoxWidth (Width: ", old.width, new.width), ("BoxHeight (Height: ", old.height, new.height)] {
        if old != new && !(old.0 == 1 && new.0 == 1) {
            out.push(if new.0 == 1 { format!("{name}Auto!)") } else { format!("{name}{})", inches(new.1.into())) });
        }
    }
    if old.wrap & 15 != new.wrap & 15 {
        let words = ["LargestSide!", "LeftSide!", "RightSide!", "NeitherSide!", "Columnar!", "BothSides!", "NoWrapping!"];
        out.push(format!("BoxTextFlow (Wrap: {})", words[usize::from(new.wrap & 15).min(6)]));
    }
    if old.wrap & 0x10 != new.wrap & 0x10 {
        out.push(if new.wrap & 0x10 != 0 { "BoxTextFlowContour ()" } else { "BoxTextFlowSquare ()" }.into());
    }
    if old.layer.0 != new.layer.0 && new.layer.0 != 0 {
        out.push(if new.layer.0 == crate::draw_object::LAYER_BEHIND { "BoxZOrderText (Location: Below!)" } else { "BoxZOrderText (Location: Above!)" }.into());
    }
    if old.text_turns != new.text_turns {
        out.push(format!("BoxTextAngle (Angle: {})", ["NoRotation!", "Degrees90!", "Degrees180!", "Degrees270!"][usize::from(new.text_turns & 3)]));
    }
    if old.content_align & 0x0F != new.content_align & 0x0F {
        let [h, v] = [new.content_align & 3, new.content_align >> 2 & 3].map(usize::from);
        out.push(format!("BoxContentPosition (Horizontal: {}; Vertical: {})", SIDES[h], LEVELS[v]));
    }
}

fn looks(old: Option<crate::graphics_styles::BoxLooks>, new: Option<crate::graphics_styles::BoxLooks>, out: &mut Vec<String>) {
    let (old, new) = (old.unwrap_or_default(), new.unwrap_or_default());
    for (command, old, new) in [("BoxBorder (Style", &old.border, &new.border), ("BoxFill (FillStyleName", &old.fill, &new.fill)] {
        if old != new {
            out.push(format!("{command}: {})", quoted(new.as_deref().unwrap_or_default())));
        }
    }
    if old.fill_colors != new.fill_colors {
        if let Some([front, back]) = new.fill_colors {
            let color = |c: [u8; 4]| format!("\"\"; {}; {}; {}; {}", c[0], c[1], c[2], c[3]);
            out.push(format!("FillColors ({}; {})", color(front), color(back)));
        }
    }
}

fn caption(doc: &Document, at: usize, out: &mut Vec<String>) {
    let text = doc.caption_text(at).unwrap_or_default();
    out.push("BoxCaptionEdit ()".into());
    typing(&text, out);
    out.push("Close ()".into());
}

fn picture_file(picture: Option<&str>, out: &mut Vec<String>) {
    out.push("BoxContentType (Content: Image!)".into());
    if let Some(file) = picture {
        out.push(format!("BoxImageRetrieve (Action: MakeInternal!; Filename: {})", quoted(file)));
    }
}

fn create_box(doc: &Document, at: usize, picture: Option<&str>, out: &mut Vec<String>) {
    let Some(spec) = doc.box_at(at) else { return };
    if spec.shape.is_some() {
        out.push("// WP has no macro command for a drawn shape, and its recorder leaves it out.".into());
        return;
    }
    if picture.is_none() && doc.box_chart(at).is_some() {
        out.push("GraphicCreateChart ()".into());
        return;
    }
    let text = if spec.content == CONTENT_TEXT { doc.part_text(at).map(|p| p.1).unwrap_or_default() } else { String::new() };
    let formula = (spec.content == CONTENT_EQUATION).then(|| doc.part_text(at)).flatten().map(|p| p.1).unwrap_or_default();
    let style = BoxSpec::system(spec.style);
    let has_caption = spec.caption_pid != 0 && doc.caption_text(at).is_some_and(|t| !t.is_empty());
    let mut changes = Vec::new();
    settings(&BoxSpec { general: style.general, ..style.clone() }, &spec, &mut changes);
    if spec.content == CONTENT_TEXT && text.is_empty() && !has_caption {
        // The window opens it, and `Close ()` follows.
        out.push("TextBoxCreate ()".into());
        return;
    }
    if spec.content == CONTENT_EQUATION && !has_caption {
        out.push("EquationCreate ()".into());
        typing(&formula, out);
        out.extend(["SubstructureExit ()".into(), "BoxEnd (State: Save!)".into()]);
        return;
    }
    out.push(format!("BoxCreate (BoxType: {})", quoted(style_word(spec.style))));
    match spec.content {
        CONTENT_TEXT => {
            out.extend(["BoxContentType (Content: Text!)".into(), "BoxTextEdit ()".into()]);
            typing(&text, out);
            out.push("Close ()".into());
        }
        CONTENT_EQUATION => {
            out.extend(["BoxContentType (Content: Equation!)".into(), "BoxContentEdit ()".into()]);
            typing(&formula, out);
            out.push("Close ()".into());
        }
        _ if spec.image_pid != 0 => picture_file(picture, out),
        _ => {}
    }
    out.append(&mut changes);
    if spec.border_pid != 0 || spec.fill_pid != 0 {
        looks(None, doc.box_looks(at), out);
    }
    if has_caption {
        caption(doc, at, out);
    }
    out.push("BoxEnd (State: Save!)".into());
}

fn change_box(before: &Document, a: usize, after: &Document, b: usize, number: usize, picture: Option<&str>, out: &mut Vec<String>) {
    let (Some(old), Some(new)) = (before.box_at(a), after.box_at(b)) else { return };
    let mut changes = Vec::new();
    settings(&old, &new, &mut changes);
    looks(before.box_looks(a), after.box_looks(b), &mut changes);
    if new.content != old.content || new.image_pid != old.image_pid {
        match new.content {
            CONTENT_TEXT => changes.push("BoxContentType (Content: Text!)".into()),
            CONTENT_EQUATION => changes.push("BoxContentType (Content: Equation!)".into()),
            _ if new.image_pid != 0 && picture.is_some() => picture_file(picture, &mut changes),
            _ => {}
        }
    }
    if before.caption_text(a) != after.caption_text(b) {
        caption(after, b, &mut changes);
    }
    if !changes.is_empty() {
        out.push(format!("BoxEdit (BoxNumber: {number})"));
        out.append(&mut changes);
        out.push("BoxEnd (State: Save!)".into());
    }
}

// ---- Tables ----

fn justify(j: CellJustify) -> &'static str {
    match j {
        CellJustify::Left => "Left!",
        CellJustify::Full => "Full!",
        CellJustify::Center => "Center!",
        CellJustify::Right => "Right!",
        CellJustify::FullAll => "FullAll!",
        CellJustify::Decimal => "DecAlign!",
    }
}

fn number(prefix: &str, format: CellNumberFormat, out: &mut Vec<String>) {
    use CellNumberFormat as N;
    let (word, digits) = match format {
        N::General => ("General!", None),
        N::Fixed(d) => ("Fixed2!", Some(d)),
        N::Currency(d) => ("Currency!", Some(d)),
        N::Commas(d) => ("Commas!", Some(d)),
        N::Percent(d) => ("Percent!", Some(d)),
        N::Integer => ("Integer!", None),
        N::Accounting(d) => ("Accounting!", Some(d)),
        N::Scientific(d) => ("Scientific!", Some(d)),
        N::Date(_) => ("DateFormat!", None),
        N::Text => ("TextOnly!", None),
    };
    out.push(format!("{prefix}NumberFormat (FormatType: {word})"));
    if let Some(d) = digits.filter(|d| *d != 2) {
        out.push(format!("{prefix}NumberDecimalDigits ({d})"));
    }
}

fn attributes(prefix: &str, old: &[Attribute], new: &[Attribute], out: &mut Vec<String>) {
    let word = |a: &Attribute| match a {
        Attribute::Italic => "Italics!",
        Attribute::SmallPrint => "Small!",
        Attribute::FinePrint => "Fine!",
        Attribute::Bold => "Bold!",
        Attribute::Underline => "Underline!",
        Attribute::DoubleUnderline => "DoubleUnderline!",
        Attribute::Outline => "Outline!",
        Attribute::Shadow => "Shadow!",
        Attribute::SmallCaps => "SmallCaps!",
        Attribute::Redline => "Redline!",
        Attribute::Strikeout => "Strikeout!",
        Attribute::Large => "Large!",
        Attribute::VeryLarge => "VeryLarge!",
        Attribute::ExtraLarge => "ExtraLarge!",
        Attribute::Superscript => "Superscript!",
        Attribute::Subscript => "Subscript!",
        _ => "",
    };
    for (command, a, b) in [("Off", old, new), ("On", new, old)] {
        for one in a.iter().filter(|x| !b.contains(x) && !word(x).is_empty()) {
            out.push(format!("{prefix}Attribute{command} ({{Attribute: {}}})", word(one)));
        }
    }
}

fn table(before: &Document, after: &Document, out: &mut Vec<String>) {
    let is_table = |d: &Document, i: usize| group(d, i) == Some((0xD4, 0x2A));
    let (old, new) = (places(before, is_table), places(after, is_table));
    let now = after.table_context_at_cursor();
    if new.len() == old.len() + 1 {
        let Some(at) = new.iter().find(|i| !old.contains(i) || before.tokens().get(**i) != after.tokens().get(**i)) else { return };
        let mut inside = after.clone();
        let cell = (*at..after.tokens().len()).find(|&i| group(after, i) == Some((0xD0, 0x0B))).unwrap_or(*at);
        inside.set_cursor(cell + 1);
        let Some(t) = inside.table_context_at_cursor() else { return };
        out.push(format!("TableCreate (Columns: {}; Rows: {})", t.num_cols, t.num_rows));
        out.push("TablePosition (PositionVal: AlignFull!)".into());
        return;
    }
    let (Some(a), Some(b)) = (before.table_context_at_cursor(), now) else { return };
    if old.len() != new.len() || a.table_index != b.table_index {
        return;
    }
    let side = |before: bool| if before { "Before!" } else { "After!" };
    let (rows, cols) = (b.num_rows as i64 - a.num_rows as i64, b.num_cols as i64 - a.num_cols as i64);
    match (rows, cols) {
        (0, 0) => {}
        (1.., 0) => out.push(format!("TableInsertRow (NumberOfRows: {rows}; InsertPosition: {})", side(b.row == a.row))),
        (..0, 0) => out.push(format!("TableDeleteRow (Number: {})", -rows)),
        (0, 1..) => out.push(format!("TableInsertColumn (Number: {cols}; InsertPos: {})", side(b.col == a.col))),
        (0, ..0) => out.push(format!("TableDeleteColumn (Number: {})", -cols)),
        _ => {}
    }
    if (rows, cols) != (0, 0) || (a.row, a.col) != (b.row, b.col) {
        return;
    }
    if let (Some(a), Some(b)) = (before.table_column_format(None), after.table_column_format(None)) {
        column(&a, &b, out);
    }
    if let (Some(a), Some(b)) = (before.table_row_format(None), after.table_row_format(None)) {
        row(&a, &b, out);
    }
    if let (Some(a), Some(b)) = (before.table_cell_style(None, None), after.table_cell_style(None, None)) {
        cell(&a, &b, out);
    }
}

fn column(a: &ColumnFormat, b: &ColumnFormat, out: &mut Vec<String>) {
    if a.width_wpu != b.width_wpu {
        out.push(format!("TableColumnWidth (ColumnWidth: {})", inches(b.width_wpu.into())));
    }
    if a.fixed_width != b.fixed_width {
        out.push(format!("TableColumnFixedWidth (State: {})", if b.fixed_width { "Yes!" } else { "No!" }));
    }
    for (command, a, b) in [("Left", a.margin_left_wpu, b.margin_left_wpu), ("Right", a.margin_right_wpu, b.margin_right_wpu)] {
        if a != b {
            out.push(format!("TableColumnMargin{command} (Margin: {})", inches(b.into())));
        }
    }
    if a.justify != b.justify {
        out.push(format!("TableColumnJustification (Justification: {})", justify(b.justify)));
    }
    attributes("TableColumn", &a.attributes, &b.attributes, out);
    if a.num_format != b.num_format {
        number("TableColumn", b.num_format, out);
    }
}

fn row(a: &RowFormat, b: &RowFormat, out: &mut Vec<String>) {
    if a.is_header != b.is_header {
        out.push(format!("TableHeader (State: {})", if b.is_header { "Yes!" } else { "No!" }));
    }
    if a.single_line != b.single_line {
        out.push(format!("TableRowNumberOfLines ({})", if b.single_line { "Single!" } else { "Multiple!" }));
    }
    if a.fixed_height_wpu != b.fixed_height_wpu {
        out.push(match b.fixed_height_wpu {
            Some(h) => format!("TableRowHeight (Fixed!; {})", inches(h.into())),
            None => "TableRowHeight (Auto!)".into(),
        });
    }
    for (command, a, b) in [("Top", a.margin_top_wpu, b.margin_top_wpu), ("Bottom", a.margin_bottom_wpu, b.margin_bottom_wpu)] {
        if let Some(b) = b.filter(|_| a != b) {
            out.push(format!("TableRowMargin{command} (Margin: {})", inches(b.into())));
        }
    }
}

fn cell(a: &crate::TableCellStyle, b: &crate::TableCellStyle, out: &mut Vec<String>) {
    if a.justify != b.justify {
        out.push(match b.justify {
            Some(j) => format!("TableCellJustification (Justification: {})", justify(j)),
            None => "TableCellUseColumnJust (State: Yes!)".into(),
        });
    }
    if a.vert_align != b.vert_align {
        out.push(format!("TableCellVerticalAlignment (Alignment: {:?}!)", b.vert_align));
    }
    attributes("TableCell", &a.attributes, &b.attributes, out);
    if a.num_format != b.num_format {
        number("TableCell", b.num_format, out);
    }
    if let Some(formula) = b.formula.as_ref().filter(|f| a.formula.as_ref() != Some(f)) {
        out.push(format!("TableFormula ({})", quoted(formula)));
    }
    if (a.fill_rgb, a.shading_pct) != (b.fill_rgb, b.shading_pct) {
        match b.fill_rgb {
            None => out.push("TableCellFillStyle (FillPattern: NoFill!)".into()),
            Some(rgb) => {
                // A grey is one of WP's fills: the document keeps the color it makes.
                let pct = if b.shading_pct == 0 { 100 } else { i32::from(b.shading_pct) };
                let mixed = rgb.map(|c| ((i32::from(c) * pct + 255 * (100 - pct) + 50) / 100) as u8);
                let grey = (1..=10).map(|p| p * 10).find(|p| mixed == [((255 * (100 - p) + 50) / 100) as u8; 3]);
                out.push(match (grey, rgb) {
                    (Some(p), _) => format!("TableCellFillStyle (FillPattern: Fill{p}!)"),
                    (None, [r, g, bl]) => format!("TableCellFillColors (\"\"; {r}; {g}; {bl}; {pct}; \"\"; {r}; {g}; {bl}; {pct})"),
                });
            }
        }
    }
    for (side, a, b) in [
        ("Left!", &a.border_left, &b.border_left),
        ("Right!", &a.border_right, &b.border_right),
        ("Top!", &a.border_top, &b.border_top),
        ("Bottom!", &a.border_bottom, &b.border_bottom),
    ] {
        if let Some(edge) = b.as_ref().filter(|_| a != b) {
            out.push(format!("TableCellLine (Position: {side}; Style: {})", crate::macro_tables::line_word(edge)));
        }
    }
    if a.ignore_calc != b.ignore_calc {
        out.push(format!("TableCellIgnoreCalculation (State: {})", if b.ignore_calc { "Yes!" } else { "No!" }));
    }
    // Last, because the cursor leaves a locked cell.
    if a.locked != b.locked {
        out.push(format!("TableCellLock (State: {})", if b.locked { "Yes!" } else { "No!" }));
    }
}

/// The command that goes into the part whose code is at `at`, for a window that opens it.
pub fn open_command(doc: &Document, at: usize, caption: bool) -> Vec<String> {
    let count = |sub: u8| places(&doc.clone(), |d, i| i <= at && group(d, i) == Some((0xD7, sub))).len();
    match group(doc, at) {
        Some((0xD7, 0x00)) => vec![format!("FootnoteEdit (FootnoteNumber: {})", count(0x00))],
        Some((0xD7, 0x02)) => vec![format!("EndnoteEdit (EndnoteNumber: {})", count(0x02))],
        Some((0xD6, s @ 0..=5)) => vec![format!("{} (Action: Edit!)", ["HeaderA", "HeaderB", "FooterA", "FooterB", "WatermarkA", "WatermarkB"][usize::from(s)])],
        Some(_) if doc.box_at(at).is_some() => {
            let number = places(doc, |d, i| i <= at && d.box_at(i).is_some()).len();
            vec![format!("BoxEdit (BoxNumber: {number})"), if caption { "BoxCaptionEdit ()" } else { "BoxContentEdit ()" }.into()]
        }
        _ => Vec::new(),
    }
}
