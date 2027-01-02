//! The menus, in the order and with the names of WP 8.1 for Linux's own
//! (docs/re/30-menu-inventory.md). Commands WP has and wordexact lacks are left out; the few
//! wordexact has and WP's menus do not are marked `ours` below and listed in that note.

use crate::canvas::UiAction;
use crate::file_actions::FileAction as X;
use crate::edit_actions::EditAction as E;
use crate::format_actions::FormatAction as F;
use crate::tool_bar::BarKind;
use crate::tools_actions::ToolsAction as T;
use crate::graphics_actions::GraphicsAction as G;
use wp_core::draw_object::ShapeKind;
use fltk::enums::{Key, Shortcut};
use fltk::menu::MenuFlag;
use wp_core::style_contents::EditedStyle;
use wp_core::{
    CaseMode, InlineNumberKind, Justification, NoteKind, PartNumber,
    TabAction,
};

/// One menu command: its path, the key the menu shows, its kind and what it does.
pub struct MenuEntry {
    pub path: &'static str,
    pub key: Shortcut,
    pub flags: MenuFlag,
    pub action: UiAction,
}

fn f(n: u8) -> Shortcut {
    Shortcut::from_key(match n {
        1 => Key::F1,
        2 => Key::F2,
        3 => Key::F3,
        4 => Key::F4,
        5 => Key::F5,
        6 => Key::F6,
        7 => Key::F7,
        8 => Key::F8,
        9 => Key::F9,
        10 => Key::F10,
        11 => Key::F11,
        _ => Key::F12,
    })
}

/// The path of a command without the `&` marks.
pub fn plain_path(path: &str) -> String {
    path.replace('&', "")
}

/// The path a command was added under, for one written without `&` marks. `MenuBar::find_item`
/// compares the marks too, so a plain path finds nothing. Paths that are not in the table (the
/// document list of the Window menu) come back unchanged.
pub fn real_path(path: &str) -> String {
    thread_local! {
        static PATHS: std::collections::HashMap<String, &'static str> = menu_entries()
            .iter()
            .chain(web_menu_entries().iter())
            .map(|e| (plain_path(e.path), e.path))
            .collect();
    }
    PATHS.with(|m| m.get(path).map(|p| (*p).to_string()).unwrap_or_else(|| path.to_string()))
}

/// The menus while the document is a page of the Web: what such a page cannot have is gone, and WP's commands for
/// it are there.
pub fn web_menu_entries() -> Vec<MenuEntry> {
    use UiAction as A;
    use crate::web_forms::WebAction as W;
    const GONE: [&str; 20] = [
        "File/Page Setup/", "View/Two Pages", "View/Ruler", "View/Guidelines...", "View/Shadow Cursor", "View/Hidden Text",
        "View/Show Comments", "Insert/Floating Cell...", "Insert/Header", "Insert/Watermark...", "Insert/Shape/", "Insert/New Page",
        "Format/Line/", "Format/Paragraph/", "Format/Page/", "Format/Margins...", "Format/Make It Fit...", "Format/Keep Text",
        "Format/Typesetting/", "Format/Envelope...",
    ];
    const ALSO_GONE: [&str; 3] = ["Format/Labels...", "Format/QuickFormat...", "Format/Graphics Styles..."];
    let (none, normal) = (Shortcut::None, MenuFlag::Normal);
    let gone = |path: &str| GONE.iter().chain(&ALSO_GONE).any(|g| path.starts_with(g));
    let mut out = Vec::new();
    for entry in menu_entries().into_iter().filter(|e| !gone(&plain_path(e.path))) {
        let path = plain_path(entry.path);
        out.push(entry);
        let mut add = |path, key, flags, action| out.push(MenuEntry { path, key, flags, action });
        match &*path {
            "Format/Font..." => add("Fo&rmat/&Monospaced", none, MenuFlag::MenuDivider, A::Web(W::Monospaced)),
            "Format/Justification/All" => {
                add("Fo&rmat/Custom &HTML", none, normal, A::Web(W::CustomHtml));
                add("Fo&rmat/&Title...", none, normal, A::Web(W::Title));
                add("Fo&rmat/T&ext\\/Background Colors...", none, MenuFlag::MenuDivider, A::Web(W::Colors));
            }
            "View/Zoom..." => add("&View/View in Web &Browser", none, normal, A::Web(W::Browser)),
            "Insert/Graphics/Custom Box..." => {
                add("&Insert/&Horizontal Line", Shortcut::Ctrl | f(11), normal, A::InsertGraphicsLine(false));
            }
            _ => {}
        }
    }
    out
}

/// Every command of the menu bar, top to bottom. Help comes last and goes into its own bar at
/// the right edge, where WP has it.
pub fn menu_entries() -> Vec<MenuEntry> {
    let none = Shortcut::None;
    let ctrl = Shortcut::Ctrl;
    let shift = Shortcut::Shift;
    let sc = Shortcut::Shift | Shortcut::Ctrl;
    let normal = MenuFlag::Normal;
    let div = MenuFlag::MenuDivider;
    let toggle = MenuFlag::Toggle;
    let radio = MenuFlag::Radio;
    let mut v: Vec<MenuEntry> = Vec::new();
    let mut add = |path: &'static str, key: Shortcut, flags: MenuFlag, action: UiAction| {
        v.push(MenuEntry {
            path,
            key,
            flags,
            action,
        });
    };
    use UiAction as A;

    // File
    add("&File/&New", none, div, A::NewDoc);
    add("&File/E&xpressDocs...", none, normal, A::File(X::ExpressDocs));
    add("&File/&Open...", none, normal, A::OpenDoc);
    add("&File/&Close", ctrl | f(4), normal, A::CloseDoc);
    add("&File/&Save", ctrl | 's', normal, A::SaveDoc);
    add("&File/Save &As...", f(3), normal, A::SaveDocAs);
    // ours: WP asks for the password in its Save As dialog.
    add("&File/Save Password-Protected...", none, normal, A::SaveDocEncrypted);
    add("&File/Save A&ll", sc | 's', div, A::SaveAll);
    add("&File/Re&mote Open...", none, normal, A::File(X::RemoteOpen));
    add("&File/Remo&te Save...", none, div, A::File(X::RemoteSave));
    add("&File/P&roperties/Document Summar&y...", none, normal, A::ShowDocumentSummaryDialog);
    add("&File/P&roperties/Document &Info...", none, normal, A::ShowDocumentInfo);
    add("&File/&Version Control/&Save Current...", none, normal, A::File(X::VersionSave));
    add("&File/&Version Control/&Retrieve Current...", none, div, A::File(X::VersionRetrieve));
    add("&File/&Version Control/Retrieve &Document...", none, normal, A::File(X::VersionRetrieveDocument));
    add("&File/&Version Control/&Preferences...", none, normal, A::File(X::VersionPreferences));
    add("&File/&Document/&Subdocument...", none, normal, A::Tools(T::IncludeSubdocument));
    add("&File/&Document/&Expand Master...", none, normal, A::Tools(T::ExpandMaster));
    add("&File/&Document/&Condense Master...", none, div, A::Tools(T::CondenseMaster));
    add("&File/&Document/&Add Compare Markings...", none, normal, A::ShowCompareDialog);
    add("&File/&Document/&Remove Compare Markings...", none, normal, A::ShowRemoveCompareDialog);
    add("&File/&Document/Default &Font...", none, normal, A::Format(F::DefaultFont));
    add("&File/&Document/Current &Document Style...", none, normal, A::Tools(T::EditStyle(EditedStyle::Document)));
    add("&File/&Document/Redline &Method...", none, normal, A::Format(F::RedlineMethod));
    add("&File/Pa&ge Setup/Page &Size...", none, normal, A::ShowPageSizeDialog);
    add("&File/Pa&ge Setup/Subdi&vide Page...", none, normal, A::ShowSubdivideDialog);
    add("&File/Pa&ge Setup/&Margins...", ctrl | f(8), normal, A::ShowMarginsDialog);
    add("&File/Pa&ge Setup/&Two-Sided Printing...", none, normal, A::Format(F::TwoSided));
    add("&File/&Print...", f(5), normal, A::ShowPrintExportDialog);
    add("&File/Print Doc&ument", none, div, A::File(X::PrintDocument));
    add("&File/&Internet Publisher...", none, normal, A::File(X::InternetPublisher));
    add("&File/S&end to/&Mail...", none, normal, A::File(X::SendMail));
    add("&File/S&end to/&HTML...", none, normal, A::File(X::SendHtml));
    // ours: WP 8.1 for Linux has no PDF export, and its PostScript goes through Print.
    add("&File/Export PDF...", none, normal, A::ExportPdf);
    add("&File/Export PostScript...", none, div, A::ExportPostScript);
    // ours: in WP these two are in the control window (Preferences button, Program > Exit).
    // These are in the Program menu of WP's control window.
    add("&File/File Manager...", none, normal, A::File(X::FileManager));
    add("&File/Printer Control...", none, normal, A::File(X::PrinterControl));
    add("&File/Remote Window...", none, normal, A::File(X::RemoteWindow));
    add("&File/Preferences...", none, normal, A::ShowPreferencesDialog);
    add("&File/E&xit", sc | f(4), normal, A::ExitApp);

    // Edit
    add("&Edit/&Undo", none, normal, A::Undo);
    add("&Edit/&Redo", none, normal, A::Redo);
    add("&Edit/Undo\\/Redo &History...", none, div, A::ShowUndoHistoryDialog);
    add("&Edit/Cu&t", ctrl | 'x', normal, A::Cut);
    add("&Edit/&Copy", ctrl | 'c', normal, A::Copy);
    add("&Edit/&Paste", ctrl | 'v', normal, A::RequestPaste);
    add("&Edit/Paste &Special...", none, div, A::ShowPasteSpecialDialog);
    add("&Edit/&Append", none, normal, A::AppendToClipboard);
    add("&Edit/Repeat Ne&xt Action...", none, normal, A::ShowRepeatDialog);
    add("&Edit/Con&vert Case/&lowercase", none, normal, A::ConvertCase(CaseMode::Lower));
    add("&Edit/Con&vert Case/&UPPERCASE", none, normal, A::ConvertCase(CaseMode::Upper));
    add(
        "&Edit/Con&vert Case/&Initial Capitals",
        none,
        normal,
        A::ConvertCase(CaseMode::InitialCap),
    );
    add("&Edit/Se&lect/&Sentence", none, normal, A::SelectSentence);
    add("&Edit/Se&lect/P&aragraph", none, normal, A::SelectParagraph);
    add("&Edit/Se&lect/&Page", none, normal, A::SelectPage);
    add("&Edit/Se&lect/A&ll", none, div, A::SelectAll);
    add("&Edit/Se&lect/Tabular &Column", none, normal, A::Edit(E::SelectTabularColumn));
    add("&Edit/Se&lect/&Rectangle", none, normal, A::Edit(E::SelectRectangle));
    add("&Edit/Se&lect/&Table", none, normal, A::Edit(E::SelectTable));
    add("&Edit/&Edit Graphic Box...", shift | f(11), normal, A::EditBox(None));
    add("&Edit/E&dit Graphic Line...", none, div, A::Graphics(G::EditLine));
    add("&Edit/&Find and Replace...", ctrl | f(2), normal, A::ShowFindReplaceDialog);
    add("&Edit/&Go To...", ctrl | 'g', normal, A::ShowGoToDialog);

    // View
    add("&View/&Draft", ctrl | f(5), radio, A::SetDraftView);
    add("&View/&Page", sc | f(5), radio, A::SetPageDirectView);
    // ours: WP 8.1 for Linux has no two-page view.
    add("&View/We&b Page", none, radio, A::SetWebPageView);
    add("&View/Two Pages", none, radio | div, A::SetTwoPageView);
    add("&View/&Toolbars...", none, normal, A::ShowToolbarsDialog);
    add("&View/&Ruler", none, toggle | div, A::ToggleRulerBar);
    add("&View/G&uidelines...", none, normal, A::Format(F::Guidelines));
    add("&View/Shad&ow Cursor", none, toggle | div, A::Edit(E::ToggleShadowCursor));
    add("&View/&Graphics", none, toggle, A::Format(F::ToggleGraphics));
    add("&View/Tab&le Gridlines", none, toggle, A::Format(F::ToggleTableGridlines));
    add("&View/Hidden Te&xt", none, toggle, A::Format(F::ToggleHiddenText));
    // ours: WP shows comments always.
    add("&View/Show Comments", none, toggle, A::ToggleShowComments);
    add("&View/&Show \u{b6}", none, toggle, A::ToggleShowSymbols);
    add("&View/Reveal &Codes", sc | f(3), toggle | div, A::ToggleRevealCodes);
    add("&View/&Zoom...", none, normal, A::ShowZoomDialog);

    // Insert
    add("&Insert/S&ymbol...", ctrl | 'w', normal, A::ShowWpCharsDialog);
    add("&Insert/&Date\\/Time...", none, normal, A::ShowDateDialog);
    add("&Insert/Bullets && &Numbering...", none, normal, A::ShowOutlineBulletsDialog);
    add("&Insert/&Table...", f(12), normal, A::ShowCreateTableDialog);
    // ours: WP offers the floating cell as a choice of its Create Table dialog.
    add("&Insert/Floating Cell...", none, div, A::ShowFloatingCellDialog);
    add("&Insert/&Header\\/Footer...", none, normal, A::ShowHeaderFooterDialog);
    add("&Insert/&Footnote/&Create", none, normal, A::ShowFootnoteDialog);
    add("&Insert/&Footnote/&Edit...", none, normal, A::EditNoteDialog(NoteKind::Footnote));
    add("&Insert/&Footnote/&New Number...", none, normal, A::Format(F::NoteNumber(NoteKind::Footnote)));
    add("&Insert/&Footnote/&Options...", none, normal, A::Format(F::NoteOptions(NoteKind::Footnote)));
    add("&Insert/&Endnote/&Create", none, normal, A::ShowEndnoteDialog);
    add("&Insert/&Endnote/&Edit...", none, normal, A::EditNoteDialog(NoteKind::Endnote));
    add("&Insert/&Endnote/&New Number...", none, normal, A::Format(F::NoteNumber(NoteKind::Endnote)));
    add("&Insert/&Endnote/&Options...", none, normal, A::Format(F::NoteOptions(NoteKind::Endnote)));
    add("&Insert/&Endnote/&Placement...", none, normal, A::InsertEndnotePlacement);
    add("&Insert/&Watermark...", none, div, A::ShowWatermarkDialog);
    add("&Insert/&Graphics/&From File...", none, normal, A::ShowInsertImageBoxDialog);
    add("&Insert/&Graphics/&Draw Picture", none, normal, A::ShowVectorDrawDialog);
    add("&Insert/&Graphics/C&hart...", none, normal, A::ShowChartDialog);
    add("&Insert/&Graphics/Custom &Box...", none, normal, A::Graphics(G::CustomBox));
    add("&Insert/Sh&ape/&Draw Line", none, normal, A::Graphics(G::Draw(ShapeKind::Line)));
    add("&Insert/Sh&ape/&Horizontal Line", ctrl | f(11), normal, A::InsertGraphicsLine(false));
    add("&Insert/Sh&ape/&Vertical Line", none, normal, A::InsertGraphicsLine(true));
    add("&Insert/Sh&ape/Custom &Line...", none, normal, A::Graphics(G::CustomLine));
    add("&Insert/Sh&ape/&Polyline", none, div, A::Graphics(G::Draw(ShapeKind::Polyline)));
    add("&Insert/Sh&ape/Pol&ygon", none, normal, A::Graphics(G::Draw(ShapeKind::Polygon)));
    add("&Insert/Sh&ape/&Rectangle", none, normal, A::Graphics(G::Draw(ShapeKind::Rectangle)));
    add("&Insert/Sh&ape/Rou&nded Rectangle", none, div, A::Graphics(G::Draw(ShapeKind::RoundedRectangle)));
    add("&Insert/Sh&ape/&Circle", none, normal, A::Graphics(G::Draw(ShapeKind::Circle)));
    add("&Insert/Sh&ape/&Ellipse", none, div, A::Graphics(G::Draw(ShapeKind::Ellipse)));
    add("&Insert/Sh&ape/Arro&w", none, normal, A::Graphics(G::Draw(ShapeKind::Arrow)));
    add("&Insert/Te&xt Box", none, div, A::ShowTextBoxDialog);
    add("&Insert/Co&mment/&Create", none, normal, A::ShowCommentDialog);
    add("&Insert/Co&mment/&Edit", none, normal, A::EditCommentNear);
    add("&Insert/Co&mment/Convert to &Text", none, normal, A::ConvertCommentNear);
    add("&Insert/Eq&uation...", none, div, A::ShowEquationDialog);
    add("&Insert/Sp&readsheet\\/Database/&Import...", none, normal, A::File(X::SheetImport));
    add("&Insert/Sp&readsheet\\/Database/&Create Link...", none, normal, A::File(X::SheetLink));
    add("&Insert/Sp&readsheet\\/Database/&Edit Link...", none, normal, A::File(X::SheetEdit));
    add("&Insert/Sp&readsheet\\/Database/&Update...", none, normal, A::File(X::SheetUpdate));
    add("&Insert/Sp&readsheet\\/Database/&Options...", none, normal, A::File(X::SheetOptions));
    add("&Insert/&Other/&Filename", none, normal, A::InsertFilename(false));
    add("&Insert/&Other/&Path and Filename", none, normal, A::InsertFilename(true));
    add("&Insert/&Other/&Counter...", none, normal, A::ShowCounterDialog);
    add("&Insert/&Other/&Bar Code...", none, normal, A::Graphics(G::BarCode));
    add("&Insert/F&ile...", none, div, A::InsertFile);
    add("&Insert/New &Page", none, normal, A::InsertHardPage);

    // Format
    add("Fo&rmat/&Font...", f(9), normal, A::ShowFontDialog);
    add("Fo&rmat/&Line/&Tab Set...", none, normal, A::ShowTabSetDialog);
    add("Fo&rmat/&Line/&Height...", none, normal, A::ShowLineHeightDialog);
    add("Fo&rmat/&Line/&Spacing...", none, normal, A::ShowLineSpacingDialog);
    add("Fo&rmat/&Line/&Numbering...", none, div, A::Format(F::LineNumbering));
    add(
        "Fo&rmat/&Line/&Center",
        shift | f(7),
        normal,
        A::InsertTabAction(TabAction::CenterOnMargins { dot_leader: false }),
    );
    add(
        "Fo&rmat/&Line/&Flush Right",
        sc | f(7),
        normal,
        A::InsertTabAction(TabAction::FlushRight { dot_leader: false }),
    );
    add(
        "Fo&rmat/&Line/F&lush Right with Dot Leaders",
        none,
        normal,
        A::InsertTabAction(TabAction::FlushRight { dot_leader: true }),
    );
    add("Fo&rmat/&Line/&Other Codes...", ctrl | f(6), normal, A::ShowOtherCodesDialog);
    add("Fo&rmat/P&aragraph/&Format...", none, normal, A::ShowParagraphFormatDialog);
    add("Fo&rmat/P&aragraph/D&rop Cap", none, normal, A::Format(F::DropCap));
    add("Fo&rmat/P&aragraph/&Border\\/Fill...", none, div, A::Format(F::Border { page: false }));
    add(
        "Fo&rmat/P&aragraph/&Indent",
        f(7),
        normal,
        A::InsertTabAction(TabAction::LeftIndent),
    );
    add("Fo&rmat/P&aragraph/&Hanging Indent", ctrl | f(7), normal, A::InsertHangingIndent);
    add(
        "Fo&rmat/P&aragraph/&Double Indent",
        none,
        normal,
        A::InsertTabAction(TabAction::DoubleIndent),
    );
    add(
        "Fo&rmat/P&aragraph/Back &Tab",
        none,
        normal,
        A::InsertTabAction(TabAction::BackTab),
    );
    add("Fo&rmat/&Columns...", none, normal, A::ShowColumnsDialog);
    add("Fo&rmat/&Page/Pa&ge Setup/Page &Size...", none, normal, A::ShowPageSizeDialog);
    add("Fo&rmat/&Page/Pa&ge Setup/Subdi&vide Page...", none, normal, A::ShowSubdivideDialog);
    add("Fo&rmat/&Page/Pa&ge Setup/&Margins...", ctrl | f(8), normal, A::ShowMarginsDialog);
    add("Fo&rmat/&Page/Pa&ge Setup/&Two-Sided Printing...", none, normal, A::Format(F::TwoSided));
    add("Fo&rmat/&Page/&Center...", none, normal, A::ShowCenterPageDialog);
    add("Fo&rmat/&Page/S&uppress...", none, normal, A::ShowSuppressDialog);
    add("Fo&rmat/&Page/&Delay Codes...", none, normal, A::ShowDelayCodesDialog);
    add("Fo&rmat/&Page/&Force Page...", none, normal, A::ShowForcePageDialog);
    add("Fo&rmat/&Page/Page &Numbering/&Numbering...", none, normal, A::ShowPageNumberingDialog);
    // ours: WP sets the values inside its Numbering dialog.
    add("Fo&rmat/&Page/Page &Numbering/Number Values...", none, normal, A::ShowNumberValuesDialog);
    add(
        "Fo&rmat/&Page/Page &Numbering/&Insert Page Number/&Page Number",
        ctrl | 'p',
        normal,
        A::InsertNumber(InlineNumberKind::PageNumber),
    );
    add(
        "Fo&rmat/&Page/Page &Numbering/&Insert Page Number/&Secondary Number",
        none,
        normal,
        A::InsertNumber(InlineNumberKind::Part(PartNumber::SecondaryPage)),
    );
    add(
        "Fo&rmat/&Page/Page &Numbering/&Insert Page Number/&Chapter Number",
        none,
        normal,
        A::InsertNumber(InlineNumberKind::Part(PartNumber::Chapter)),
    );
    add(
        "Fo&rmat/&Page/Page &Numbering/&Insert Page Number/&Volume Number",
        none,
        normal,
        A::InsertNumber(InlineNumberKind::Part(PartNumber::Volume)),
    );
    add(
        "Fo&rmat/&Page/Page &Numbering/&Insert Page Number/&Total Pages",
        none,
        normal,
        A::InsertNumber(InlineNumberKind::TotalPages),
    );
    add("Fo&rmat/&Page/Page &Numbering/&Count Pages...", none, normal, A::Format(F::CountPages));
    add("Fo&rmat/&Page/&Border\\/Fill...", none, normal, A::Format(F::Border { page: true }));
    add(
        "Fo&rmat/&Justification/&Left",
        ctrl | 'l',
        normal,
        A::InsertJustification(Justification::Left),
    );
    add(
        "Fo&rmat/&Justification/&Right",
        ctrl | 'r',
        normal,
        A::InsertJustification(Justification::Right),
    );
    add(
        "Fo&rmat/&Justification/C&enter",
        ctrl | 'e',
        normal,
        A::InsertJustification(Justification::Center),
    );
    add(
        "Fo&rmat/&Justification/&Full",
        ctrl | 'j',
        normal,
        A::InsertJustification(Justification::Full),
    );
    add(
        "Fo&rmat/&Justification/&All",
        none,
        normal,
        A::InsertJustification(Justification::All),
    );
    add("Fo&rmat/&Margins...", ctrl | f(8), normal, A::ShowMarginsDialog);
    add("Fo&rmat/Make &It Fit...", none, normal, A::ShowMakeItFitDialog);
    add("Fo&rmat/&Keep Text Together...", none, normal, A::ShowKeepTogetherDialog);
    add("Fo&rmat/&Typesetting/&Advance...", none, normal, A::ShowAdvanceDialog);
    add("Fo&rmat/&Typesetting/&Overstrike...", none, normal, A::Format(F::Overstrike));
    add("Fo&rmat/&Typesetting/&Printer Command...", none, normal, A::Format(F::PrinterCommand));
    add("Fo&rmat/&Typesetting/&Word\\/Letter Spacing...", none, normal, A::Format(F::WordLetterSpacing));
    add("Fo&rmat/&Typesetting/&Manual Kerning...", none, div, A::Format(F::ManualKerning));
    add("Fo&rmat/En&velope...", none, normal, A::ShowEnvelopeDialog);
    add("Fo&rmat/La&bels...", none, div, A::ShowLabelsDialog);
    add("Fo&rmat/&QuickFormat...", none, normal, A::Format(F::QuickFormat));
    add("Fo&rmat/&Graphics Styles...", none, normal, A::Graphics(G::Styles));
    add("Fo&rmat/&Styles...", sc | f(8), div, A::ShowStylesDialog);
    // ours: in WP the table commands are on the table's QuickMenu and property bar.
    add("Fo&rmat/Table/Insert Row", none, normal, A::TableInsertRow);
    add("Fo&rmat/Table/Delete Row", none, normal, A::TableDeleteRow);
    add("Fo&rmat/Table/Insert Column", none, normal, A::TableInsertCol);
    add("Fo&rmat/Table/Delete Column", none, div, A::TableDeleteCol);
    add("Fo&rmat/Table/Join Cells", none, normal, A::TableMergeCells);
    add("Fo&rmat/Table/Split Cell", none, normal, A::TableSplitCell);
    add("Fo&rmat/Table/Header Row", none, div, A::TableToggleHeaderRow);
    add("Fo&rmat/Table/Format...", none, normal, A::ShowTableFormatDialog);
    add("Fo&rmat/Table/SpeedFormat...", none, normal, A::ShowSpeedFormat);
    add("Fo&rmat/Table/Borders\\/Fill...", none, normal, A::ShowTableBordersShadingDialog);
    add("Fo&rmat/Table/Formula...", none, normal, A::ShowTableFormulaDialog);
    add("Fo&rmat/Table/Calculate", none, normal, A::RecalculateTables);

    // Tools
    add("&Tools/&Spell Check...", ctrl | f(1), normal, A::ShowSpellCheckerDialog);
    add("&Tools/T&hesaurus...", sc | f(1), normal, A::ShowThesaurusDialog);
    add("&Tools/Grammati&k...", Shortcut::Alt | Shortcut::Shift | f(1), div, A::Tools(T::Grammatik));
    add("&Tools/&QuickCorrect...", none, normal, A::ShowQuickCorrectDialog);
    add("&Tools/Proo&fread/&Off", none, radio, A::Tools(T::Proofread(0)));
    add("&Tools/Proo&fread/Spell-&As-You-Go", none, radio, A::Tools(T::Proofread(1)));
    add("&Tools/Proo&fread/&Grammar-As-You-Go", none, radio | MenuFlag::MenuDivider, A::Tools(T::Proofread(2)));
    add("&Tools/Proo&fread/&Prompt-As-You-Go", none, MenuFlag::Toggle, A::Tools(T::TogglePrompt));
    add("&Tools/Lang&uage/&Settings...", none, normal, A::Tools(T::Language));
    add("&Tools/Lang&uage/&Hyphenation...", none, normal, A::ShowHyphenationDialog);
    add("&Tools/Lang&uage/&Character Mapping...", none, div, A::Tools(T::CharacterMap));
    add("&Tools/&Macro/&Play...", sc | f(10), normal, A::ShowMacroPlayDialog);
    add("&Tools/&Macro/&Record...", ctrl | f(10), normal, A::ShowMacroRecordDialog);
    add("&Tools/&Macro/Pa&use", none, MenuFlag::Inactive, A::ToggleMacroPause);
    add("&Tools/&Macro/&Edit...", none, div, A::Tools(T::EditMacro));
    add("&Tools/&Macro/&Macro Toolbar", none, normal, A::Tools(T::Bar(BarKind::Macro)));
    add("&Tools/&Address Book...", none, normal, A::Tools(T::AddressBook));
    add("&Tools/M&erge...", shift | f(9), normal, A::Tools(crate::tools_actions::ToolsAction::Merge(crate::merge_actions::MergeAction::Start)));
    add("&Tools/So&rt...", sc | f(9), normal, A::ShowSortDialog);
    add("&Tools/&Define Outline...", none, normal, A::Tools(T::DefineOutline));
    // ours: in WP these two are on the outline property bar.
    add("&Tools/Outline Promote", none, normal, A::PromoteOutline);
    add("&Tools/Outline Demote", none, normal, A::DemoteOutline);
    add("&Tools/&Highlight/&On", none, normal, A::Highlight);
    add("&Tools/&Highlight/&Print\\/Show", none, toggle, A::Format(F::ToggleHighlight));
    add("&Tools/&Highlight/&Remove", none, normal, A::RemoveHighlight);
    add("&Tools/&Highlight/&Color...", none, div, A::ShowHighlightColorDialog);
    add("&Tools/H&yperlink...", none, normal, A::ShowHyperlinkDialog);
    add("&Tools/&Bookmark...", none, normal, A::ShowBookmarkDialog);
    // ours: in WP the QuickMark is set and found from the Bookmark dialog and with these keys.
    add("&Tools/Set QuickMark", sc | 'q', normal, A::SetQuickMark);
    add("&Tools/Find QuickMark", ctrl | 'q', normal, A::FindQuickMark);
    add("&Tools/Referen&ce/&List", none, normal, A::Tools(T::Bar(BarKind::List)));
    add("&Tools/Referen&ce/&Index", none, normal, A::Tools(T::Bar(BarKind::Index)));
    add("&Tools/Referen&ce/&Cross-Reference", none, normal, A::Tools(T::Bar(BarKind::CrossReference)));
    add("&Tools/Referen&ce/&Table of Contents", none, normal, A::Tools(T::Bar(BarKind::Contents)));
    add("&Tools/Referen&ce/Table of &Authorities", none, div, A::Tools(T::Bar(BarKind::Authorities)));
    add("&Tools/Referen&ce/Ge&nerate...", ctrl | f(9), normal, A::Tools(T::Generate));

    // Window
    add("&Window/&New Window", none, normal, A::Edit(E::NewWindow));
    add("&Window/&Open Window...", none, div, A::Edit(E::OpenWindow));
    add("&Window/&Cascade", none, radio, A::SetMdiCascade);
    add("&Window/&Tile Top to Bottom", none, normal, A::TileWindows(false));
    add("&Window/Tile &Side by Side", none, div, A::TileWindows(true));
    add("&Window/&Minimize All", none, normal, A::MinimizeAll);
    add("&Window/C&lose All", none, div, A::CloseAll);
    // ours: one frame holds all documents, so these four have no counterpart in WP.
    add("&Window/Maximize", none, radio, A::SetMdiMaximized);
    add("&Window/Document Tabs", none, toggle, A::ToggleDocTabs);
    add("&Window/Ne&xt Document", none, normal, A::NextDocument);
    add("&Window/&Previous Document", none, normal, A::PrevDocument);
    add("&Window/Reset Layout", none, div, A::ResetView);

    // Help
    add("&Help/&Contents...", f(1), normal, A::ShowHelpContents);
    add("&Help/&Search for Help on...", none, normal, A::SearchHelp);
    add("&Help/Perfect&Expert", none, div, A::TogglePerfectExpert);
    add("&Help/&Macros...", none, div, A::ShowMacroHelp);
    // WP has a submenu with Corel's old web pages here.
    add("&Help/&Online Help...", none, div, A::OnlineHelp);
    add("&Help/&About wordexact...", none, normal, A::ShowAboutDialog);

    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key_of(entries: &[MenuEntry], path: &str) -> Option<Shortcut> {
        entries
            .iter()
            .find(|e| plain_path(e.path) == path)
            .map(|e| e.key)
    }

    #[test]
    fn the_menu_bar_has_wps_titles_in_wps_order() {
        let mut titles: Vec<String> = Vec::new();
        for e in menu_entries() {
            let top = plain_path(e.path.split('/').next().unwrap());
            if titles.last() != Some(&top) {
                titles.push(top);
            }
        }
        assert_eq!(
            titles,
            ["File", "Edit", "View", "Insert", "Format", "Tools", "Window", "Help"]
        );
    }

    /// The keys WP 8.1 shows in its menus, read from captures of the live program.
    #[test]
    fn the_menus_show_the_keys_wps_menus_show() {
        let entries = menu_entries();
        let ctrl = Shortcut::Ctrl;
        let sc = Shortcut::Shift | Shortcut::Ctrl;
        let rows = [
            ("File/Close", ctrl | f(4)),
            ("File/Save", ctrl | 's'),
            ("File/Save As...", f(3)),
            ("File/Page Setup/Margins...", ctrl | f(8)),
            ("File/Print...", f(5)),
            ("Edit/Cut", ctrl | 'x'),
            ("Edit/Edit Graphic Box...", Shortcut::Shift | f(11)),
            ("Edit/Find and Replace...", ctrl | f(2)),
            ("Edit/Go To...", ctrl | 'g'),
            ("View/Draft", ctrl | f(5)),
            ("View/Page", sc | f(5)),
            ("View/Reveal Codes", sc | f(3)),
            ("Insert/Symbol...", ctrl | 'w'),
            ("Insert/Table...", f(12)),
            ("Insert/Shape/Horizontal Line", ctrl | f(11)),
            ("Format/Font...", f(9)),
            ("Format/Line/Center", Shortcut::Shift | f(7)),
            ("Format/Line/Flush Right", sc | f(7)),
            ("Format/Paragraph/Indent", f(7)),
            ("Format/Paragraph/Hanging Indent", ctrl | f(7)),
            ("Format/Page/Page Numbering/Insert Page Number/Page Number", ctrl | 'p'),
            ("Format/Justification/Left", ctrl | 'l'),
            ("Format/Justification/Right", ctrl | 'r'),
            ("Format/Justification/Center", ctrl | 'e'),
            ("Format/Justification/Full", ctrl | 'j'),
            ("Format/Margins...", ctrl | f(8)),
            ("Format/Styles...", sc | f(8)),
            ("Tools/Spell Check...", ctrl | f(1)),
            ("Tools/Thesaurus...", sc | f(1)),
            ("Tools/Macro/Play...", sc | f(10)),
            ("Tools/Macro/Record...", ctrl | f(10)),
            ("Tools/Merge...", Shortcut::Shift | f(9)),
            ("Tools/Sort...", sc | f(9)),
            ("Tools/Reference/Generate...", ctrl | f(9)),
            ("File/Exit", sc | f(4)),
            ("Help/Contents...", f(1)),
        ];
        for (path, key) in rows {
            assert_eq!(key_of(&entries, path), Some(key), "{path}");
        }
        // WP's menus show no key for these.
        for path in ["File/New", "File/Open...", "Edit/Undo", "Tools/QuickCorrect...", "Insert/New Page"] {
            assert_eq!(key_of(&entries, path), Some(Shortcut::None), "{path}");
        }
    }

    /// Commands WP's menus do not have were moved out where a key, a bar or a dialog does the same.
    #[test]
    fn commands_wp_has_elsewhere_are_not_menu_items() {
        let entries = menu_entries();
        for gone in [
            "Insert/Hard Return",
            "Insert/Tab",
            "Format/Bold",
            "Format/Italic",
            "View/Toolbar",
            "View/Property Bar",
            "Tools/Word Count...",
            "Help/Keyboard Shortcuts...",
        ] {
            assert_eq!(key_of(&entries, gone), None, "{gone}");
        }
    }

    #[test]
    fn a_plain_path_finds_the_path_with_its_marks() {
        assert_eq!(real_path("View/Reveal Codes"), "&View/Reveal &Codes");
        assert_eq!(real_path("Tools/Proofread/Off"), "&Tools/Proo&fread/&Off");
        assert_eq!(real_path("&Window/1 Document1"), "&Window/1 Document1");
    }

    /// The paths whose check mark or grey state the window keeps up to date (`ChromeHandles::sync`).
    #[test]
    fn every_path_the_window_updates_is_in_the_table() {
        for path in [
            "Edit/Undo",
            "Edit/Redo",
            "Tools/Macro/Pause",
            "Tools/Proofread/Off",
            "Tools/Proofread/Spell-As-You-Go",
            "View/Draft",
            "View/Page",
            "View/Web Page",
            "View/Two Pages",
            "View/Ruler",
            "View/Graphics",
            "View/Table Gridlines",
            "View/Hidden Text",
            "Tools/Highlight/Print\\/Show",
            "View/Show Comments",
            "View/Reveal Codes",
            "Window/Cascade",
            "Window/Maximize",
            "Window/Document Tabs",
            "Window/Next Document",
            "Window/Previous Document",
        ] {
            assert!(real_path(path).contains('&'), "{path}");
        }
    }

    #[test]
    fn no_path_is_there_twice() {
        let mut seen = std::collections::BTreeSet::new();
        for e in menu_entries() {
            assert!(seen.insert(plain_path(e.path)), "{}", e.path);
        }
    }
}
