//! Help > PerfectExpert: WP 8.1's panel of buttons for the usual steps of a document.
//!
//! The pages, their order and their button names are those of the live program
//! (docs/re/35-help.md); the tips are ours. Buttons whose command wordexact does not have are
//! left out: add a line to [`pages`] when a command is built.

use crate::graphics_actions::GraphicsAction as G;
use wp_core::draw_object::ShapeKind;
use crate::canvas::UiAction;
use crate::edit_actions::EditAction;
use crate::file_actions::FileAction;
use crate::format_actions::FormatAction;
use crate::tool_bar::BarKind;
use crate::tools_actions::ToolsAction;
use fltk::app;
use fltk::button::Button;
use fltk::enums::{Align, Font, FrameType};
use fltk::frame::Frame;
use fltk::menu::MenuButton;
use fltk::prelude::*;
use fltk::window::Window;
use std::cell::RefCell;
use std::rc::Rc;
use wp_core::Justification;

type Dispatch = Rc<dyn Fn(UiAction)>;

const W: i32 = 220;
const H: i32 = 510;

#[derive(Clone)]
enum Does {
    Go(usize),
    Command(UiAction),
    /// A command, then a page.
    CommandAndGo(UiAction, usize),
    List(Vec<(&'static str, UiAction)>),
}

struct Page {
    title: &'static str,
    /// A line under the title, where WP has one.
    intro: &'static str,
    buttons: Vec<(&'static str, Does)>,
    tip: &'static str,
    /// The help page of the question mark.
    help: &'static str,
}

const HOME: usize = 0;
const DRAFT: usize = 1;
const SET_UP: usize = 2;
const TYPING: usize = 3;
const FORMAT: usize = 4;
const VISUAL: usize = 5;
const PROOFREAD: usize = 6;
const FINISH: usize = 7;
const OUTLINE: usize = 8;
const COLLABORATE: usize = 9;

fn pages() -> Vec<Page> {
    use Does::{Command, CommandAndGo, Go, List};
    use UiAction as A;
    vec![
        Page {
            title: "wordexact",
            intro: "",
            buttons: vec![
                ("Start", List(vec![("Blank Document", A::NewDoc), ("New Window", A::Edit(EditAction::NewWindow)), ("Open Window", A::Edit(EditAction::OpenWindow)), ("Open...", A::OpenDoc)])),
                ("Write a Draft", Go(DRAFT)),
                ("Set Up the Document", Go(SET_UP)),
                ("Typing", Go(TYPING)),
                ("Formatting", Go(FORMAT)),
                ("Add Visual Elements", Go(VISUAL)),
                ("Edit and Proofread", Go(PROOFREAD)),
                ("Finish", Go(FINISH)),
            ],
            tip: "These are the steps from an empty page to a finished document. You can go on typing while this panel is open.",
            help: "help.md#perfectexpert",
        },
        Page {
            title: "Write a Draft",
            intro: "",
            buttons: vec![(
                "Create an Outline",
                CommandAndGo(A::InsertOutlineItem { bullet: false }, OUTLINE),
            )],
            tip: "Write down the main points first. An outline puts them in order, and you can fill them in later.",
            help: "first-steps.md",
        },
        Page {
            title: "Set Up the Document",
            intro: "These hold from the place where the cursor is.",
            buttons: vec![
                (
                    "Change Page Size",
                    List(vec![
                        ("Envelopes", A::ShowEnvelopeDialog),
                        ("Labels", A::ShowLabelsDialog),
                        ("Other...", A::ShowPageSizeDialog),
                    ]),
                ),
                ("Change Margins", Command(A::ShowMarginsDialog)),
                (
                    "Change Justification",
                    List(vec![
                        ("Left", A::InsertJustification(Justification::Left)),
                        ("Center", A::InsertJustification(Justification::Center)),
                        ("Right", A::InsertJustification(Justification::Right)),
                        ("Full", A::InsertJustification(Justification::Full)),
                    ]),
                ),
                ("Add Page Numbers", Command(A::ShowPageNumberingDialog)),
                ("Add Headers and Footers", Command(A::ShowHeaderFooterDialog)),
                ("Guidelines On/Off", Command(A::Format(FormatAction::Guidelines))),
                (
                    "Zoom View",
                    List(vec![("Full Page", A::SetFitPageView), ("Other...", A::ShowZoomDialog)]),
                ),
            ],
            tip: "Press Ctrl+Home first if a setting is meant for the whole document.",
            help: "file.md#page-setup",
        },
        Page {
            title: "Typing",
            intro: "To change text you have typed, select it first.",
            buttons: vec![
                ("Change Font", Command(A::ShowFontDialog)),
                ("Insert a Document", Command(A::InsertFile)),
                ("Change Tab Settings", Command(A::ShowTabSetDialog)),
                ("Insert Symbols", Command(A::ShowWpCharsDialog)),
                ("Add Headings", Command(A::ShowStylesDialog)),
                ("Add Bullet/Number List", Command(A::ShowOutlineBulletsDialog)),
                (
                    "Insert a Foot/Endnote",
                    List(vec![("Footnote", A::ShowFootnoteDialog), ("Endnote", A::ShowEndnoteDialog)]),
                ),
                (
                    "Mark Text",
                    List(vec![
                        ("Cross-Reference", A::Tools(ToolsAction::Bar(BarKind::CrossReference))),
                        ("Table of Contents", A::Tools(ToolsAction::Bar(BarKind::Contents))),
                        ("List", A::Tools(ToolsAction::Bar(BarKind::List))),
                        ("Index", A::Tools(ToolsAction::Bar(BarKind::Index))),
                        ("Table of Authorities", A::Tools(ToolsAction::Bar(BarKind::Authorities))),
                    ]),
                ),
            ],
            tip: "Press Enter only at the end of a paragraph. Lines end by themselves.",
            help: "first-steps.md#write-a-letter",
        },
        Page {
            title: "Format",
            intro: "",
            buttons: vec![
                ("Add a Table", Command(A::ShowCreateTableDialog)),
                ("Make Columns", Command(A::ShowColumnsDialog)),
                ("Change Margins", Command(A::ShowMarginsDialog)),
                ("Add Bullet/Number List", Command(A::ShowOutlineBulletsDialog)),
                ("Change Line Spacing", Command(A::ShowLineSpacingDialog)),
                ("Make It Fit", Command(A::ShowMakeItFitDialog)),
                ("Guidelines On/Off", Command(A::Format(FormatAction::Guidelines))),
            ],
            tip: "Alt+F3 shows the codes behind the formatting. Delete a code to take its effect away.",
            help: "format.md",
        },
        Page {
            title: "Visual Elements",
            intro: "",
            buttons: vec![
                ("Add Graphics", Command(A::ShowInsertImageBoxDialog)),
                ("Create Watermarks", Command(A::ShowWatermarkDialog)),
                (
                    "Add Shapes & Lines",
                    List(vec![
                        ("Draw Line", A::Graphics(G::Draw(ShapeKind::Line))),
                        ("Horizontal Line", A::InsertGraphicsLine(false)),
                        ("Vertical Line", A::InsertGraphicsLine(true)),
                        ("Custom Line", A::Graphics(G::CustomLine)),
                        ("Polyline", A::Graphics(G::Draw(ShapeKind::Polyline))),
                        ("Polygon", A::Graphics(G::Draw(ShapeKind::Polygon))),
                        ("Rectangle", A::Graphics(G::Draw(ShapeKind::Rectangle))),
                        ("Rounded Rectangle", A::Graphics(G::Draw(ShapeKind::RoundedRectangle))),
                        ("Circle", A::Graphics(G::Draw(ShapeKind::Circle))),
                        ("Ellipse", A::Graphics(G::Draw(ShapeKind::Ellipse))),
                        ("Arrow", A::Graphics(G::Draw(ShapeKind::Arrow))),
                    ]),
                ),
                (
                    "Add Charts",
                    List(vec![("Data Chart", A::ShowChartDialog), ("Equation", A::ShowEquationDialog)]),
                ),
                (
                    "Add Borders & Fills",
                    List(vec![
                        ("Paragraph", A::Format(FormatAction::Border { page: false })),
                        ("Page", A::Format(FormatAction::Border { page: true })),
                    ]),
                ),
            ],
            tip: "Click a picture and press Shift+F11 to change its size, its place, or how text flows around it.",
            help: "insert.md#graphics",
        },
        Page {
            title: "Editing & Proofreading",
            intro: "",
            buttons: vec![
                ("Keep Text Together", Command(A::ShowKeepTogetherDialog)),
                ("Make It Fit", Command(A::ShowMakeItFitDialog)),
                ("Word Count", Command(A::ShowDocumentInfo)),
                (
                    "Proofread",
                    List(vec![
                        ("Find & Replace", A::ShowFindReplaceDialog),
                        ("Check Spelling", A::ShowSpellCheckerDialog),
                        ("Check Grammar", A::Tools(ToolsAction::Grammatik)),
                    ]),
                ),
                ("Collaborate", Go(COLLABORATE)),
            ],
            tip: "The spell checker knows words, not meanings. Read the document once more yourself.",
            help: "tools.md#spelling-and-words",
        },
        Page {
            title: "Finish",
            intro: "",
            buttons: vec![
                ("Save", Command(A::SaveDoc)),
                ("Update References", Command(A::Tools(ToolsAction::Generate))),
                ("Save as New File", Command(A::SaveDocAs)),
                (
                    "Print",
                    List(vec![("Entire Document", A::File(FileAction::PrintDocument)), ("Other...", A::ShowPrintExportDialog)]),
                ),
                ("Publish", Command(A::File(FileAction::SendHtml))),
                ("Collaborate", Go(COLLABORATE)),
            ],
            tip: "Update the references last, so that contents, index and cross-references have the final page numbers.",
            help: "file.md#print-and-export",
        },
        Page {
            title: "Outlining",
            intro: "",
            buttons: vec![
                (
                    "Move this List Item",
                    List(vec![("In", A::DemoteOutline), ("Out", A::PromoteOutline)]),
                ),
                ("Change Outline Style", Command(A::ShowOutlineBulletsDialog)),
                ("Save the Outline", Command(A::SaveDoc)),
            ],
            tip: "Enter starts the next item. Ctrl+H makes the paragraph with the cursor an item, or ordinary text again.",
            help: "insert.md#bullets-and-numbering",
        },
        Page {
            title: "Collaborate",
            intro: "",
            buttons: vec![
                ("Add a Comment", Command(A::ShowCommentDialog)),
                ("Compare Documents", Command(A::ShowCompareDialog)),
                ("Save in Another Format", Command(A::SaveDocAs)),
                ("Email this Document", Command(A::File(FileAction::SendMail))),
                ("Fill Document Summary", Command(A::ShowDocumentSummaryDialog)),
            ],
            tip: "Ask for the changed document back in the WordPerfect format, and compare it with yours.",
            help: "file.md#compare-documents",
        },
    ]
}

thread_local! {
    static PANEL: RefCell<Option<Window>> = const { RefCell::new(None) };
}

/// Show the panel beside the program's window, or close it if it is open, as the command does in WP.
pub fn toggle(owner: &impl WindowExt, dispatch: Dispatch) {
    let old = PANEL.take();
    if let Some(win) = old {
        let was_open = win.shown();
        win.clone().hide();
        Window::delete(win);
        if was_open {
            return;
        }
    }
    // To the left of the window, or to the right; over its left side, where WP has it, if there is
    // no room.
    let (sx, _, sw, _) = app::screen_work_area(owner.screen_num());
    let (left, right) = (owner.x() - W, owner.x() + owner.w());
    let x = if left >= sx {
        left
    } else if right + W <= sx + sw {
        right
    } else {
        owner.x()
    };
    let mut win = Window::new(x, owner.y(), W, H, "PerfectExpert");
    win.make_modal(false);
    win.end();
    show_page(&win, HOME, &dispatch);
    win.show();
    PANEL.set(Some(win));
}

fn show_page(win: &Window, at: usize, dispatch: &Dispatch) {
    let Some(page) = pages().into_iter().nth(at) else {
        return;
    };
    let mut win = win.clone();
    win.clear();
    win.begin();
    let later = |at: usize| {
        let (win, dispatch) = (win.clone(), Rc::clone(dispatch));
        // The button that was pressed goes with the old page: replace it after its callback.
        move || {
            let (win, dispatch) = (win.clone(), Rc::clone(&dispatch));
            app::add_timeout3(0.0, move |_| show_page(&win, at, &dispatch));
        }
    };

    let mut bar = Frame::new(0, 0, W, 32, "");
    bar.set_frame(FrameType::UpBox);
    let mut home = Button::new(W / 2 - 14, 4, 28, 24, "");
    home.set_tooltip("First page");
    home.draw(draw_house);
    let go_home = later(HOME);
    home.set_callback(move |_| go_home());
    let mut close = Button::new(W - 26, 6, 20, 20, "@1+");
    close.set_frame(FrameType::FlatBox);
    close.set_tooltip("Close");
    {
        let mut win = win.clone();
        close.set_callback(move |_| win.hide());
    }

    let mut y = 40;
    let text = |y: i32, h: i32, label: &str, font: Font| {
        let mut f = Frame::new(28, y, W - 36, h, None);
        f.set_label(&label.replace('@', "@@"));
        f.set_label_font(font);
        f.set_label_size(12);
        f.set_align(Align::Left | Align::Top | Align::Inside | Align::Wrap);
    };
    text(y, 18, page.title, Font::HelveticaBold);
    y += 20;
    if !page.intro.is_empty() {
        text(y, 30, page.intro, Font::Helvetica);
        y += 32;
    }
    for (label, does) in page.buttons {
        let caption = label.replace('&', "&&");
        match does {
            Does::List(entries) => {
                let mut b = MenuButton::new(30, y, 160, 22, None).with_label(&caption);
                style_button(&mut b);
                for (name, action) in entries {
                    let d = Rc::clone(dispatch);
                    b.add(
                        &name.replace('&', "&&"),
                        fltk::enums::Shortcut::None,
                        fltk::menu::MenuFlag::Normal,
                        move |_| run(&d, &action),
                    );
                }
            }
            does => {
                let mut b = Button::new(30, y, 160, 22, None).with_label(&caption);
                style_button(&mut b);
                let d = Rc::clone(dispatch);
                match does {
                    Does::Go(to) => {
                        let go = later(to);
                        b.set_callback(move |_| go());
                    }
                    Does::CommandAndGo(action, to) => {
                        let go = later(to);
                        b.set_callback(move |_| {
                            run(&d, &action);
                            go();
                        });
                    }
                    Does::Command(action) => b.set_callback(move |_| run(&d, &action)),
                    Does::List(_) => {}
                }
            }
        }
        y += 26;
    }

    y += 8;
    let mut f = Frame::new(6, y, 60, 18, "Tip");
    f.set_label_font(Font::HelveticaBold);
    f.set_label_size(12);
    f.set_align(Align::Left | Align::Inside);
    let mut ask = Button::new(W - 34, y - 4, 26, 22, "?");
    ask.set_label_font(Font::HelveticaBoldItalic);
    ask.set_label_size(16);
    ask.set_tooltip("Help");
    ask.set_callback(move |_| crate::help::show(page.help));
    let mut line = Frame::new(6, y + 19, W - 12, 2, "");
    line.set_frame(FrameType::EngravedBox);
    let mut tip = Frame::new(6, y + 24, W - 12, (H - y - 30).max(20), None);
    tip.set_label(page.tip);
    tip.set_label_size(12);
    tip.set_align(Align::Left | Align::Top | Align::Inside | Align::Wrap);
    win.end();
    win.redraw();
}

fn style_button<W: WidgetExt>(b: &mut W) {
    b.set_label_size(12);
    b.set_align(Align::Left | Align::Inside);
    b.visible_focus(false);
}

/// The program goes on with the command when the panel has finished with the click.
fn run(dispatch: &Dispatch, action: &UiAction) {
    let (dispatch, action) = (Rc::clone(dispatch), action.clone());
    app::add_timeout3(0.0, move |_| dispatch(action.clone()));
}

fn draw_house(b: &mut Button) {
    use fltk::draw;
    let (x, y) = (b.x() + b.w() / 2, b.y() + 4);
    draw::set_draw_color(fltk::enums::Color::Black);
    draw::draw_line(x - 8, y + 8, x, y);
    draw::draw_line(x, y, x + 8, y + 8);
    draw::draw_rect(x - 6, y + 7, 13, 9);
    draw::draw_rect(x - 1, y + 11, 4, 5);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_can_be_reached_and_fits() {
        let pages = pages();
        let mut reached = vec![HOME];
        let mut at = 0;
        while at < reached.len() {
            for (_, does) in &pages[reached[at]].buttons {
                if let Does::Go(to) | Does::CommandAndGo(_, to) = does {
                    if !reached.contains(to) {
                        reached.push(*to);
                    }
                }
            }
            at += 1;
        }
        assert_eq!(reached.len(), pages.len());
        for p in &pages {
            // Room for the tip below the last button.
            assert!(60 + 32 + 26 * p.buttons.len() as i32 + 120 < H, "{}", p.title);
        }
    }

    /// The same commands as in the menus, so that they behave the same.
    #[test]
    fn the_panel_has_the_commands_of_the_menus() {
        let menu: Vec<String> =
            crate::menus::menu_entries().iter().map(|e| format!("{:?}", e.action)).collect();
        let known = |a: &UiAction| {
            let a = format!("{a:?}");
            // On keys and bars only.
            menu.contains(&a) || a.starts_with("InsertOutlineItem") || a == "SetFitPageView"
        };
        for p in pages() {
            for (label, does) in p.buttons {
                match does {
                    Does::Command(a) | Does::CommandAndGo(a, _) => assert!(known(&a), "{label}"),
                    Does::List(l) => assert!(l.iter().all(|(_, a)| known(a)), "{label}"),
                    Does::Go(_) => {}
                }
            }
        }
    }
}
