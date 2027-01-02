//! The toolbars of View > Toolbars, with the buttons of WP 8.1's own in their order
//! (docs/re/39-editing-selections.md, section 7). Buttons whose command wordexact does not have are
//! left out. The icons are wordexact's own; where it has none the button shows letters.

use crate::canvas::UiAction as A;
use crate::edit_actions::{EditAction as E, OutlineStep as O};
use crate::format_actions::FormatAction as F;
use crate::graphics_actions::GraphicsAction as G;
use crate::icons::{apply_icon, IconId as I};
use crate::tool_bar::BarKind;
use crate::tools_actions::ToolsAction as T;
use fltk::button::Button;
use fltk::enums::{Align, Color, Font, FrameType};
use fltk::frame::Frame;
use fltk::group::Group;
use fltk::menu::{Choice, MenuButton};
use fltk::prelude::*;
use std::rc::Rc;
use wp_core::draw_object::ShapeKind;
use wp_core::{Attribute, Justification, NoteKind, RemoveMarkingsMode, TabAction};

pub const ROW_H: i32 = 30;

/// WP shows at most ten bars at once, with the property bar.
pub const MOST: usize = 9;

/// What a button shows.
enum Face {
    Icon(I),
    Letters(&'static str),
}

enum Item {
    Button(Face, &'static str, A),
    /// A button that opens a menu.
    Menu(Face, &'static str, Vec<(&'static str, A)>),
    Gap,
    FontFace,
    FontSize,
}

pub struct Toolbar {
    pub name: &'static str,
    items: fn() -> Vec<Item>,
    /// Its buttons work only with the cursor in a table.
    in_table: bool,
}

fn icon(icon: I, tip: &'static str, action: A) -> Item {
    Item::Button(Face::Icon(icon), tip, action)
}

fn text(letters: &'static str, tip: &'static str, action: A) -> Item {
    Item::Button(Face::Letters(letters), tip, action)
}

fn menu(letters: &'static str, tip: &'static str, lines: Vec<(&'static str, A)>) -> Item {
    Item::Menu(Face::Letters(letters), tip, lines)
}

/// The shapes of Insert > Shape, as WP's Draw Object button lists them.
pub const SHAPES: [(&str, ShapeKind); 8] = [
    ("Line", ShapeKind::Line),
    ("Polyline", ShapeKind::Polyline),
    ("Polygon", ShapeKind::Polygon),
    ("Rectangle", ShapeKind::Rectangle),
    ("Rounded Rectangle", ShapeKind::RoundedRectangle),
    ("Circle", ShapeKind::Circle),
    ("Ellipse", ShapeKind::Ellipse),
    ("Arrow", ShapeKind::Arrow),
];

fn draw_object() -> Item {
    menu("Draw", "Draw an object on the document", SHAPES.map(|(name, kind)| (name, A::Graphics(G::Draw(kind)))).to_vec())
}

fn browser() -> Item {
    text("Web", "Launch your internet browser", A::File(crate::file_actions::FileAction::Browse))
}

/// New to Redo, which three of the bars begin with.
fn file_and_edit() -> Vec<Item> {
    vec![
        icon(I::New, "Create a blank document in a new window", A::NewDoc),
        icon(I::Open, "Open a document", A::OpenDoc),
        icon(I::Save, "Save the current document", A::SaveDoc),
        icon(I::Print, "Print a document", A::ShowPrintExportDialog),
        Item::Gap,
        icon(I::Cut, "Move the selected text to the clipboard", A::Cut),
        icon(I::Copy, "Copy the selected text to the clipboard", A::Copy),
        icon(I::Paste, "Insert the contents of the clipboard", A::RequestPaste),
        icon(I::Undo, "Reverse the last change", A::Undo),
        icon(I::Redo, "Reverse the last undo", A::Redo),
        Item::Gap,
    ]
}

fn looks() -> Vec<Item> {
    vec![
        icon(I::Bold, "Bold on or off", A::ToggleAttr(Attribute::Bold)),
        icon(I::Italic, "Italic on or off", A::ToggleAttr(Attribute::Italic)),
        icon(I::Underline, "Underline on or off", A::ToggleAttr(Attribute::Underline)),
    ]
}

fn quick_format() -> Item {
    text("QF", "QuickFormat: take the look of text and give it to other text", A::Format(F::QuickFormat))
}

fn bullets() -> Item {
    text("\u{2022}-", "Begin a list with bullets or numbers", A::ShowOutlineBulletsDialog)
}

fn make_it_fit() -> Item {
    text("Fit", "Shrink or expand the document to fill a number of pages", A::ShowMakeItFitDialog)
}

fn pictures() -> Vec<Item> {
    vec![
        icon(I::Image, "Put a picture into the document", A::ShowInsertImageBoxDialog),
        icon(I::FitPage, "Switch between Page and Full Page views", A::ToggleFullPageZoom),
        Item::Gap,
    ]
}

fn chart() -> Item {
    text("Chart", "Create a chart", A::ShowChartDialog)
}

fn paragraph() -> Item {
    text("\u{b6}", "Set paragraph spacing, first line indent and margin adjustments", A::ShowParagraphFormatDialog)
}

fn indent() -> Item {
    text("\u{2192}|", "Indent the current paragraph one tab stop", A::InsertTabAction(TabAction::LeftIndent))
}

fn margins() -> Item {
    text("|\u{2194}|", "Change the left, right, top and bottom margins", A::ShowMarginsDialog)
}

fn page_size() -> Item {
    text("Size", "Change the page size", A::ShowPageSizeDialog)
}

fn joined(parts: Vec<Vec<Item>>) -> Vec<Item> {
    parts.into_iter().flatten().collect()
}

fn wordperfect_7() -> Vec<Item> {
    joined(vec![
        file_and_edit(),
        looks(),
        vec![icon(I::Highlight, "Highlight on or off", A::Highlight), quick_format(), Item::Gap, bullets(), make_it_fit(), Item::Gap],
        pictures(),
        vec![
            icon(I::SpellCheck, "Check and correct spelling", A::ShowSpellCheckerDialog),
            text("Addr", "Open the address book", A::Tools(T::AddressBook)),
            Item::Gap,
            browser(),
            Item::Gap,
            text("?", "Find a page of the help", A::SearchHelp),
            text("PE", "Display the PerfectExpert", A::TogglePerfectExpert),
            Item::Gap,
            chart(),
            icon(I::DrawPicture, "Create a picture", A::ShowVectorDrawDialog),
            icon(I::TextBox, "Create a text box", A::ShowTextBoxDialog),
            Item::Gap,
            indent(),
            margins(),
            page_size(),
            paragraph(),
        ],
    ])
}

fn wordperfect_6() -> Vec<Item> {
    joined(vec![
        file_and_edit(),
        looks(),
        vec![quick_format(), Item::Gap, paragraph(), bullets(), make_it_fit(), Item::Gap],
        pictures(),
        vec![
            icon(I::SpellCheck, "Check and correct spelling", A::ShowSpellCheckerDialog),
            text("Gram", "Check grammar", A::Tools(T::Grammatik)),
            Item::Gap,
            chart(),
            icon(I::DrawPicture, "Create a picture", A::ShowVectorDrawDialog),
            icon(I::TextBox, "Create a text box", A::ShowTextBoxDialog),
            Item::Gap,
            indent(),
            margins(),
            page_size(),
        ],
    ])
}

fn font() -> Vec<Item> {
    joined(vec![
        vec![Item::FontFace, Item::FontSize],
        looks(),
        vec![
            Item::Gap,
            text("\u{2190}abc", "Find the previous occurrence of the current word", A::Edit(E::FindWord { backward: true })),
            text("abc\u{2192}", "Find the next occurrence of the current word", A::Edit(E::FindWord { backward: false })),
            Item::Gap,
            text("Fonts", "Select a font used recently", A::Edit(E::RecentFonts)),
            icon(I::FontDialog, "Change the font and its color", A::ShowFontDialog),
            icon(I::Symbols, "Insert WordPerfect symbols", A::ShowWpCharsDialog),
            Item::Gap,
            text("Prompt", "Display suggestions as you type", A::Tools(T::TogglePrompt)),
        ],
    ])
}

fn format() -> Vec<Item> {
    joined(vec![
        vec![Item::FontSize],
        looks(),
        vec![
            Item::Gap,
            text("Tabs", "Set or clear tabs and choose dot leaders", A::ShowTabSetDialog),
            indent(),
            text("\u{2192}|\u{2190}", "Indent the paragraph equally from both margins", A::InsertTabAction(TabAction::DoubleIndent)),
            text("\u{21e5}\u{2261}", "Indent all but the first line of the paragraph", A::InsertHangingIndent),
            margins(),
            Item::Gap,
            icon(I::AlignLeft, "Align text on the left margin", A::InsertJustification(Justification::Left)),
            icon(I::AlignCenter, "Center text between the margins", A::InsertJustification(Justification::Center)),
            icon(I::AlignRight, "Align text on the right margin", A::InsertJustification(Justification::Right)),
            icon(I::AlignFull, "Align text on both margins", A::InsertJustification(Justification::Full)),
            text("All", "Align text on both margins, the last line too", A::InsertJustification(Justification::All)),
            Item::Gap,
            text("Styles", "Create, edit and select styles", A::ShowStylesDialog),
            icon(I::Ruler, "Ruler on or off", A::ToggleRulerBar),
        ],
    ])
}

fn graphics() -> Vec<Item> {
    vec![
        icon(I::Image, "Put a picture into the document", A::ShowInsertImageBoxDialog),
        chart(),
        icon(I::DrawPicture, "Create a picture", A::ShowVectorDrawDialog),
        Item::Gap,
        icon(I::TextBox, "Create a text box", A::ShowTextBoxDialog),
        text("\u{221a}x", "Create an equation", A::ShowEquationDialog),
        text("Box", "Create a box of any style", A::Graphics(G::CustomBox)),
        Item::Gap,
        draw_object(),
        text("\u{2014}", "Create a horizontal line", A::InsertGraphicsLine(false)),
        text("|", "Create a vertical line", A::InsertGraphicsLine(true)),
        text("Line", "Create a line of any length and style", A::Graphics(G::CustomLine)),
        Item::Gap,
        text("Edit", "Change the selected box", A::EditBox(None)),
    ]
}

fn hyperlink_tools() -> Vec<Item> {
    vec![
        text("Back", "Return from the bookmark", A::Edit(E::GoBack)),
        text("|\u{25c4}", "Find the previous hyperlink", A::Edit(E::FindHyperlink { backward: true })),
        text("\u{25ba}|", "Find the next hyperlink", A::Edit(E::FindHyperlink { backward: false })),
        text("Off", "Remove the current hyperlink", A::Edit(E::RemoveHyperlink)),
        text("Link", "Create a hyperlink, or change the one at the cursor", A::ShowHyperlinkDialog),
        text("On/Off", "Activate or deactivate hyperlinks", A::Edit(E::ToggleLinks)),
        text("Mark", "Create, delete and go to bookmarks", A::ShowBookmarkDialog),
        text("Style", "Change how hyperlinks look", A::Edit(E::HyperlinkStyle)),
    ]
}

fn legal() -> Vec<Item> {
    vec![
        icon(I::Summary, "Summarize information about a document", A::ShowDocumentSummaryDialog),
        text("ToC", "Define and mark items for a table of contents", A::Tools(T::Bar(BarKind::Contents))),
        text("ToA", "Define and mark items for a table of authorities", A::Tools(T::Bar(BarKind::Authorities))),
        text("I.A.1.", "Create or edit an outline", A::ShowOutlineBulletsDialog),
        text("1:2:", "Line numbering and its appearance", A::Format(F::LineNumbering)),
        text("Redl", "Redline on or off", A::ToggleAttr(Attribute::Redline)),
        text("Strk", "Strikeout on or off", A::ToggleAttr(Attribute::Strikeout)),
        text("Cmp", "Compare two documents with redline and strikeout", A::ShowCompareDialog),
        text("Cmp-", "Remove the marks of comparing documents", A::RemoveCompareMarkings(RemoveMarkingsMode::RemoveRedlineAndStrikeout)),
        text("Wm", "Create a watermark", A::ShowWatermarkDialog),
    ]
}

fn macro_tools() -> Vec<Item> {
    vec![
        icon(I::MacroPlay, "Play back a recorded series of commands", A::ShowMacroPlayDialog),
        icon(I::MacroRecord, "Record a series of commands", A::ShowMacroRecordDialog),
        text("||", "Pause the macro that is recorded or played", A::ToggleMacroPause),
        Item::Gap,
        text("Edit", "Edit a macro in a file", A::Tools(T::EditMacro)),
    ]
}

fn outline_tools() -> Vec<Item> {
    vec![
        text("\u{2190}", "Change the outline item to the previous level", A::PromoteOutline),
        text("\u{2192}", "Change the outline item to the next level", A::DemoteOutline),
        text("\u{2191}", "Move the item with its family up; the level stays", A::Edit(E::Outline(O::Up))),
        text("\u{2193}", "Move the item with its family down; the level stays", A::Edit(E::Outline(O::Down))),
        Item::Gap,
        text("+", "Show the family of the outline item", A::Edit(E::Outline(O::ShowFamily))),
        text("\u{2212}", "Hide the family of the outline item", A::Edit(E::Outline(O::HideFamily))),
        text("Body", "Show or hide body text", A::Edit(E::Outline(O::BodyText))),
        text("#=", "Set the paragraph number to a value", A::ShowNumberValuesDialog),
        text("Def", "Select outline definitions", A::Tools(T::DefineOutline)),
        text("Levels", "Show outline levels", A::Edit(E::OutlineLevels)),
    ]
}

fn page() -> Vec<Item> {
    vec![
        text("Ctr", "Center the text vertically on the page", A::ShowCenterPageDialog),
        text("Supp", "Leave page numbers, headers and the like off this page", A::ShowSuppressDialog),
        text("Odd", "Make a page an odd or even page", A::ShowForcePageDialog),
        text("Keep", "Lines of text to be kept together on a page", A::ShowKeepTogetherDialog),
        Item::Gap,
        text("Brdr", "Page borders", A::Format(F::Border { page: true })),
        icon(I::PageNumber, "Position and appearance of page numbers", A::ShowPageNumberingDialog),
        Item::Gap,
        text("Div", "Divide the page into several pages", A::ShowSubdivideDialog),
        page_size(),
    ]
}

fn reference() -> Vec<Item> {
    vec![
        text("List", "Define and mark items for a list", A::Tools(T::Bar(BarKind::List))),
        text("Index", "Define and mark entries for an index", A::Tools(T::Bar(BarKind::Index))),
        text("X-Ref", "Mark cross-references", A::Tools(T::Bar(BarKind::CrossReference))),
        text("ToC", "Define and mark items for a table of contents", A::Tools(T::Bar(BarKind::Contents))),
        text("ToA", "Define and mark items for a table of authorities", A::Tools(T::Bar(BarKind::Authorities))),
        Item::Gap,
        text("Sub", "Include a subdocument", A::Tools(T::IncludeSubdocument)),
        text("Exp", "Expand the master document", A::Tools(T::ExpandMaster)),
        text("Cond", "Condense the master document", A::Tools(T::CondenseMaster)),
        Item::Gap,
        text("Gen", "Create the index, tables and lists anew", A::Tools(T::Generate)),
    ]
}

fn resume() -> Vec<Item> {
    joined(vec![
        file_and_edit(),
        looks(),
        vec![icon(I::Highlight, "Highlight on or off", A::Highlight), quick_format(), Item::Gap, bullets(), make_it_fit(), Item::Gap],
        pictures(),
        vec![
            icon(I::SpellCheck, "Check and correct spelling", A::ShowSpellCheckerDialog),
            Item::Gap,
            text("?", "Display the contents of the help", A::ShowHelpContents),
            Item::Gap,
            browser(),
            Item::Gap,
            chart(),
            icon(I::DrawPicture, "Create a picture", A::ShowVectorDrawDialog),
            icon(I::TextBox, "Create a text box", A::ShowTextBoxDialog),
            Item::Gap,
            indent(),
            margins(),
            page_size(),
            paragraph(),
        ],
    ])
}

fn shipping_macros() -> Vec<Item> {
    vec![
        text("Aa", "Change the first letter in a paragraph to a drop cap", A::Format(F::DropCap)),
        text("Wm", "Create a watermark", A::ShowWatermarkDialog),
        text("Brdr", "Page border and background", A::Format(F::Border { page: true })),
        text("A+", "Increase the font size by 2 points", A::Edit(E::FontSizeBy(2))),
        text("A-", "Reduce the font size by 2 points", A::Edit(E::FontSizeBy(-2))),
        text("E\u{2192}F", "Convert endnotes to footnotes", A::Edit(E::ConvertNotes(NoteKind::Endnote))),
        text("F\u{2192}E", "Convert footnotes to endnotes", A::Edit(E::ConvertNotes(NoteKind::Footnote))),
    ]
}

fn tables() -> Vec<Item> {
    joined(vec![
        vec![Item::FontFace, Item::FontSize],
        looks(),
        vec![
            Item::Gap,
            text("Cell", "Alignment and number format of cells, columns and rows", A::ShowTableFormatDialog),
            text("Fill", "Lines and fill of cells", A::ShowTableBordersShadingDialog),
            Item::Gap,
            text("Row+", "Insert a new row above the current row", A::TableInsertRow),
            Item::Gap,
            text("[Tbl]", "Select all cells in the current table", A::Edit(E::SelectTable)),
            text("[Row]", "Select all cells in the current row of a table", A::Edit(E::SelectRow)),
            text("[Col]", "Select all cells in the current column of a table", A::Edit(E::SelectColumn)),
            Item::Gap,
            text("fx", "View and edit formulas in a table", A::ShowTableFormulaDialog),
            text("\u{2211}", "Sum the cells above, or to the left", A::Edit(E::QuickSum)),
            text("Calc", "Calculate the formulas of the document", A::RecalculateTables),
        ],
    ])
}

/// WP's list, without the bar that is always there (`WordPerfect 8`).
pub const BARS: [Toolbar; 14] = [
    Toolbar { name: "WordPerfect 7", items: wordperfect_7, in_table: false },
    Toolbar { name: "WordPerfect 6", items: wordperfect_6, in_table: false },
    Toolbar { name: "Font", items: font, in_table: false },
    Toolbar { name: "Format", items: format, in_table: false },
    Toolbar { name: "Graphics", items: graphics, in_table: false },
    Toolbar { name: "Hyperlink Tools", items: hyperlink_tools, in_table: false },
    Toolbar { name: "Legal", items: legal, in_table: false },
    Toolbar { name: "Macro Tools", items: macro_tools, in_table: false },
    Toolbar { name: "Outline Tools", items: outline_tools, in_table: false },
    Toolbar { name: "Page", items: page, in_table: false },
    Toolbar { name: "Reference", items: reference, in_table: false },
    Toolbar { name: "Resume", items: resume, in_table: false },
    Toolbar { name: "Shipping Macros", items: shipping_macros, in_table: false },
    Toolbar { name: "Tables", items: tables, in_table: true },
];

/// The rows of the bars that are shown.
#[derive(Clone)]
pub struct Rows {
    pub group: Group,
    /// Rows whose buttons work only in a table.
    of_tables: Vec<Group>,
    shown: Vec<&'static str>,
    /// The lists for face and size.
    fonts: Vec<(Choice, bool)>,
    dispatch: Rc<dyn Fn(A)>,
}

impl Rows {
    pub fn new(x: i32, y: i32, w: i32, dispatch: Rc<dyn Fn(A)>) -> Self {
        let mut group = Group::new(x, y, w, 0, None);
        group.end();
        group.hide();
        Self { group, of_tables: Vec::new(), shown: Vec::new(), fonts: Vec::new(), dispatch }
    }

    /// Put up the bars with these names and return the height they take.
    pub fn show(&mut self, names: &[String], faces: &[&str], sizes: &[u32]) -> i32 {
        let bars: Vec<&Toolbar> = BARS.iter().filter(|b| names.iter().any(|n| n == b.name)).take(MOST).collect();
        let height = ROW_H * bars.len() as i32;
        let shown: Vec<&str> = bars.iter().map(|b| b.name).collect();
        if shown == self.shown {
            return height;
        }
        self.shown = shown;
        self.group.clear();
        self.of_tables.clear();
        self.fonts.clear();
        let (x, y, w) = (self.group.x(), self.group.y(), self.group.w().max(200));
        self.group.resize(x, y, w, height);
        self.group.begin();
        for (i, bar) in bars.iter().enumerate() {
            let row = self.row([x, y + ROW_H * i as i32, w], bar, faces, sizes);
            if bar.in_table {
                self.of_tables.push(row);
            }
        }
        self.group.end();
        height
    }

    pub fn has_table_buttons(&self) -> bool {
        !self.of_tables.is_empty()
    }

    fn row(&mut self, [x, y, w]: [i32; 3], bar: &Toolbar, faces: &[&str], sizes: &[u32]) -> Group {
        let dispatch = self.dispatch.clone();
        let mut row = Group::new(x, y, w, ROW_H, None);
        row.set_frame(FrameType::UpBox);
        row.set_color(Color::from_rgb(211, 211, 211));
        let (mut at, top, height) = (x + 4, y + 3, ROW_H - 6);
        for item in (bar.items)() {
            match item {
                Item::Gap => {
                    let mut line = Frame::new(at + 2, top + 1, 2, height - 2, None);
                    line.set_frame(FrameType::EngravedFrame);
                    at += 8;
                }
                Item::Button(face, tip, action) => {
                    let letters = match face {
                        Face::Letters(l) => l,
                        Face::Icon(_) => "",
                    };
                    fltk::draw::set_font(Font::Helvetica, 11);
                    let width = 24.max(fltk::draw::measure(letters, false).0 + 8);
                    let mut b = Button::new(at, top, width, height, None);
                    b.set_frame(FrameType::UpBox);
                    b.visible_focus(false);
                    b.set_tooltip(tip);
                    match face {
                        Face::Icon(icon) => {
                            b.set_align(Align::Center | Align::Inside | Align::ImageBackdrop);
                            apply_icon(&mut b, icon);
                        }
                        Face::Letters(l) => {
                            b.set_label_size(11);
                            b.set_label(l);
                        }
                    }
                    let run = dispatch.clone();
                    b.set_callback(move |_| run(action.clone()));
                    at += width + 2;
                }
                Item::Menu(face, tip, lines) => {
                    let Face::Letters(letters) = face else { continue };
                    fltk::draw::set_font(Font::Helvetica, 11);
                    let width = fltk::draw::measure(letters, false).0 + 26;
                    let mut b = MenuButton::new(at, top, width, height, letters);
                    b.set_label_size(11);
                    b.set_text_size(11);
                    b.visible_focus(false);
                    b.set_tooltip(tip);
                    lines.iter().for_each(|l| _ = b.add_choice(l.0));
                    let run = dispatch.clone();
                    b.set_callback(move |b| {
                        if let Some(line) = usize::try_from(b.value()).ok().and_then(|i| lines.get(i)) {
                            run(line.1.clone());
                        }
                    });
                    at += width + 2;
                }
                Item::FontFace => {
                    let mut c = Choice::new(at, top, 150, height, None);
                    c.set_text_size(11);
                    c.visible_focus(false);
                    c.set_tooltip("Change the font");
                    faces.iter().for_each(|f| _ = c.add_choice(f));
                    let run = dispatch.clone();
                    c.set_callback(move |c| c.choice().into_iter().for_each(|f| run(A::SetFontFace(f))));
                    self.fonts.push((c, true));
                    at += 154;
                }
                Item::FontSize => {
                    let mut c = Choice::new(at, top, 54, height, None);
                    c.set_text_size(11);
                    c.visible_focus(false);
                    c.set_tooltip("Change the font size");
                    sizes.iter().for_each(|s| _ = c.add_choice(&s.to_string()));
                    let run = dispatch.clone();
                    c.set_callback(move |c| {
                        if let Some(size) = c.choice().and_then(|s| s.parse().ok()) {
                            run(A::SetFontSizePt(size));
                        }
                    });
                    self.fonts.push((c, false));
                    at += 60;
                }
            }
        }
        row.end();
        row
    }

    /// Show the font at the cursor in the lists; a face or size that is not in them is added.
    pub fn show_font(&mut self, face: &str, size_50pt: u32) {
        let size = crate::wp_dialogs::size_text(size_50pt);
        for (list, is_face) in &mut self.fonts {
            let want = if *is_face { face } else { &size };
            if list.choice().as_deref() == Some(want) {
                continue;
            }
            let at = match (0..list.size()).find(|&i| list.text(i).as_deref() == Some(want)) {
                Some(i) => i,
                None => list.add_choice(want),
            };
            list.set_value(at);
        }
    }

    /// Gray the buttons that cannot be used here.
    pub fn sync(&mut self, in_table: bool) {
        for row in &mut self.of_tables {
            if in_table != row.active() {
                if in_table { row.activate() } else { row.deactivate() }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bar_of_wp_has_buttons_with_help() {
        let names: Vec<&str> = BARS.iter().map(|b| b.name).collect();
        assert_eq!(names.len(), 14);
        for bar in &BARS {
            let items = (bar.items)();
            assert!(items.iter().filter(|i| matches!(i, Item::Button(..))).count() >= 4, "{}", bar.name);
            for item in &items {
                if let Item::Button(face, tip, _) = item {
                    assert!(!tip.is_empty() && !matches!(face, Face::Letters("")), "{}", bar.name);
                }
            }
        }
    }
}
