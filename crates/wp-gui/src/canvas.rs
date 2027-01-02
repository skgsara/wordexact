//! Custom FLTK `DocumentCanvas` widget blitting `wp-render`'s RGBA8 buffer via `fl_draw_image()`.

use crate::box_edit::{draw_handles, draw_outline, Grip};
use crate::state::{AppState, ShadowAlign, ShadowPlace};
use fltk::app;
use fltk::draw;
use fltk::enums::{Color, ColorDepth, Cursor, Damage, Event, FrameType, Key, Shortcut};
use fltk::prelude::*;
use fltk::widget::Widget;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wp_core::{Attribute, CaseMode, Justification, KeyboardProfile, TabAction, TabSetDef};
use wp_render::{CanvasHit, DirtyRect};

/// Motif sunken bevel width around the RGBA pixel canvas (used identically in draw and hit-test).
pub const CANVAS_BEZEL_PX: i32 = 2;

/// Maximum rows passed to each `fl_draw_image()` call so FLTK's internal static Xlib conversion
/// buffer (`Fl_Xlib_Graphics_Driver_image.cxx`) stays capped at ~106 KiB instead of a full frame.
const BLIT_STRIP_ROWS: i32 = 32;

/// High-level editor/window actions dispatched from keyboard, mouse, menus, and toolbar.
#[derive(Debug, Clone)]
pub enum UiAction {
    /// Commands of the Tools menu and its bars.
    Tools(crate::tools_actions::ToolsAction),
    NewDoc,
    OpenDoc,
    CloseDoc,
    CloseDocumentAt(usize),
    SwitchDocument(usize),
    NextDocument,
    PrevDocument,
    SetMdiCascade,
    /// Window > Tile Top to Bottom (`false`) or Tile Side by Side (`true`).
    TileWindows(bool),
    MinimizeAll,
    /// A click on a minimized document's title.
    RestoreDocument(usize),
    CloseAll,
    SetMdiMaximized,
    SaveDoc,
    SaveDocAs,
    ShowPrintExportDialog,
    ExportPostScript,
    ExportPdf,
    ShowDocumentSummaryDialog,
    ShowPreferencesDialog,
    ExitApp,
    /// This window ends, and not the others of File > Exit.
    CloseWindow,

    Undo,
    Redo,
    Cut,
    Copy,
    RequestPaste,
    PasteText(String),
    SelectAll,
    ClearSelection,
    /// F8 in WP: the cursor keys extend the selection until it is pressed again.
    ToggleSelectMode,
    SaveAll,
    /// Shift+F5 in WP: the whole page, and back.
    ToggleFullPageZoom,
    /// Ctrl+D in WP: today's date as text.
    InsertDateText,
    ShowHelpContents,
    SearchHelp,
    /// The panel of buttons of the Help menu.
    TogglePerfectExpert,
    ShowMacroHelp,
    OnlineHelp,
    SelectSentence,
    SelectParagraph,
    SelectPage,
    /// Edit > Append: add the selection to the clipboard.
    AppendToClipboard,
    ShowPasteSpecialDialog,
    ShowUndoHistoryDialog,
    ShowRepeatDialog,
    ShowZoomDialog,
    /// Commands of `format_actions`.
    Format(crate::format_actions::FormatAction),
    /// Commands of `file_actions`.
    File(crate::file_actions::FileAction),
    Edit(crate::edit_actions::EditAction),
    /// Commands of `graphics_actions`.
    Graphics(crate::graphics_actions::GraphicsAction),
    Web(crate::web_forms::WebAction),
    /// Show what has changed.
    Refresh,
    ShowLineHeightDialog,
    ShowForcePageDialog,
    ShowParagraphFormatDialog,
    ShowMakeItFitDialog,
    /// Insert > Other > Filename (`false`) or Path and Filename (`true`).
    InsertFilename(bool),
    /// Insert > File.
    InsertFile,
    /// View > Toolbars: choose which bars are shown.
    ShowToolbarsDialog,
    ShowFindReplaceDialog,
    ShowGoToDialog,
    ConvertCase(CaseMode),

    ToggleRevealCodes,
    ToggleRulerBar,
    ToggleDocTabs,
    SetPageDirectView,
    SetFitPageView,
    SetDraftView,
    SetWebPageView,
    SetTwoPageView,
    SetZoomPercent(u16),
    ResetView,

    ToggleTypeover,
    InsertText(String),
    InsertHardReturn,
    InsertTab,
    /// Ctrl+Tab: a tab where the line has no text yet, an indent code behind text, as in WP.
    InsertTabOrIndent,
    InsertTabAction(TabAction),
    InsertHangingIndent,
    InsertSoftHyphen,
    ShowOtherCodesDialog,
    /// Shift+Ctrl+Z: WP's Undelete bar.
    Undelete,
    /// Shift+Ctrl+B (a bullet) and Ctrl+H (a numbered item): the paragraph becomes an outline item.
    InsertOutlineItem { bullet: bool },
    ApplyTabSet(TabSetDef),
    InsertHardSpace,
    InsertHardPage,
    DeleteBackward,
    DeleteForward,

    MoveLeft(bool),
    MoveRight(bool),
    MoveWordLeft(bool),
    MoveWordRight(bool),
    MoveUp(bool),
    MoveDown(bool),
    MoveLineStart(bool),
    MoveLineEnd(bool),
    MoveDocStart(bool),
    MoveDocEnd(bool),
    MovePageUp(bool),
    MovePageDown(bool),
    PrevPage,
    NextPage,

    ToggleAttr(Attribute),
    Highlight,
    RemoveHighlight,
    ShowHighlightColorDialog,
    SetFontFace(String),
    SetFontSizePt(f64),
    ApplyQuickStyle(String),
    SetLeftMarginWpu(i32),
    SetRightMarginWpu(i32),
    ShowFontDialog,
    ShowMarginsDialog,
    ShowPageSizeDialog,
    ShowLineSpacingDialog,
    SetLineSpacing(f64),
    InsertJustification(Justification),
    ShowHeaderFooterDialog,
    ShowPageNumberingDialog,
    ShowNumberValuesDialog,
    InsertNumber(wp_core::InlineNumberKind),
    ShowSuppressDialog,
    ShowCreateTableDialog,
    ShowColumnsDialog,
    ShowStylesDialog,
    ShowWpCharsDialog,
    ShowTabSetDialog,
    ShowHyphenationDialog,
    ShowKeepTogetherDialog,
    ShowCenterPageDialog,
    ShowAdvanceDialog,
    ShowDelayCodesDialog,
    ShowFootnoteDialog,
    ShowEndnoteDialog,
    InsertEndnotePlacement,
    ShowWatermarkDialog,
    ShowCommentDialog,
    /// Insert > Footnote (Endnote) > Edit...
    EditNoteDialog(wp_core::NoteKind),
    /// Insert > Comment > Edit and Convert to Text, for the comment at or before the cursor.
    EditCommentNear,
    ConvertCommentNear,
    EditCommentAt(usize),
    ShowBookmarkDialog,
    SetQuickMark,
    FindQuickMark,
    ShowHyperlinkDialog,
    FollowHyperlink(wp_core::LayoutHyperlink),
    ShowOutlineBulletsDialog,
    PromoteOutline,
    DemoteOutline,
    ShowCounterDialog,
    ShowCompareDialog,
    ShowRemoveCompareDialog,
    InsertLastBullet,
    RemoveCompareMarkings(wp_core::RemoveMarkingsMode),
    ToggleShowComments,
    ToggleShowSymbols,
    ShowInsertImageBoxDialog,
    ShowTextBoxDialog,
    /// Horizontal, or vertical if `true`.
    InsertGraphicsLine(bool),
    ShowVectorDrawDialog,
    ShowChartDialog,
    ShowEquationDialog,
    TableNextCell,
    TablePrevCell,
    TableInsertRow,
    TableDeleteRow,
    TableInsertCol,
    TableDeleteCol,
    TableMergeCells,
    TableSplitCell,
    TableToggleHeaderRow,
    ShowTableFormatDialog,
    /// Format > Table > SpeedFormat.
    ShowSpeedFormat,
    ShowTableBordersShadingDialog,
    ShowTableFormulaDialog,
    ShowFloatingCellDialog,
    RecalculateTables,
    ShowMacroPlayDialog,
    ShowMacroRecordDialog,
    ToggleMacroPause,
    ShowDocumentInfo,
    ShowAboutDialog,

    SaveDocEncrypted,
    ShowSpellCheckerDialog,
    SpellReplace {
        start: usize,
        end: usize,
        replacement: String,
    },
    SpellAddWord(String),
    SpellIgnoreWord(String),
    ShowQuickCorrectDialog,
    ShowThesaurusDialog,
    ShowEnvelopeDialog,
    ShowSubdivideDialog,
    ShowDateDialog,
    ShowLabelsDialog,
    ShowSortDialog,
    /// The settings of a graphics box: that at a token, or else the selected or nearest one.
    EditBox(Option<usize>),
    DeleteSelectedBox,
    SyncChrome,
}

impl UiAction {
    /// Moves of the caret that need the picture only once they are done. Many of them may wait
    /// in the queue while a key is held, and they are drawn together in the next frame.
    pub fn waits_for_frame(&self) -> bool {
        matches!(
            self,
            UiAction::MoveLeft(_)
                | UiAction::MoveRight(_)
                | UiAction::MoveWordLeft(_)
                | UiAction::MoveWordRight(_)
                | UiAction::MoveUp(_)
                | UiAction::MoveDown(_)
                | UiAction::MoveDocStart(_)
                | UiAction::MoveDocEnd(_)
                | UiAction::MovePageUp(_)
                | UiAction::MovePageDown(_)
        )
    }
}

#[cfg(test)]
mod frame_tests {
    use super::UiAction;

    /// A held Page Down drew a whole picture for every key in the queue.
    #[test]
    fn page_keys_wait_for_the_frame_like_the_arrows() {
        for a in [
            UiAction::MovePageUp(false),
            UiAction::MovePageDown(true),
            UiAction::MoveDown(false),
            UiAction::MoveDocEnd(false),
        ] {
            assert!(a.waits_for_frame(), "{a:?}");
        }
        // These read the lines of the last picture, or change more than the caret.
        for a in [UiAction::MoveLineEnd(false), UiAction::SaveDoc] {
            assert!(!a.waits_for_frame(), "{a:?}");
        }
    }
}

/// Custom FLTK widget owning the Motif sunken canvas frame and blitting `wp-render`'s framebuffer.
#[derive(Clone)]
pub struct DocumentCanvas {
    inner: Widget,
}

fltk::widget_extends!(DocumentCanvas, Widget, inner);

// FLTK's own `fl_scroll()`, which `fltk-sys` does not bind: the C++ name as each compiler writes
// it (`clang++ -target <triple>` gives the three spellings for `void fl_scroll(int, int, int, int,
// int, int, void (*)(void*, int, int, int, int), void*)`).
extern "C" {
    #[cfg_attr(
        all(target_env = "msvc", target_pointer_width = "64"),
        link_name = "?fl_scroll@@YAXHHHHHHP6AXPEAXHHHH@Z0@Z"
    )]
    #[cfg_attr(
        all(target_env = "msvc", target_pointer_width = "32"),
        link_name = "?fl_scroll@@YAXHHHHHHP6AXPAXHHHH@Z0@Z"
    )]
    #[cfg_attr(not(target_env = "msvc"), link_name = "_Z9fl_scrolliiiiiiPFvPviiiiES_")]
    fn fl_scroll(
        x: std::ffi::c_int,
        y: std::ffi::c_int,
        w: std::ffi::c_int,
        h: std::ffi::c_int,
        dx: std::ffi::c_int,
        dy: std::ffi::c_int,
        draw_area: Option<
            unsafe extern "C" fn(
                *mut std::ffi::c_void,
                std::ffi::c_int,
                std::ffi::c_int,
                std::ffi::c_int,
                std::ffi::c_int,
            ),
        >,
        data: *mut std::ffi::c_void,
    );
}

/// Frames for which the window moved its rows instead of being sent all of them.
pub static FRAMES_MOVED_IN_WINDOW: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The picture of the canvas and where its top left corner is in the window.
struct BlitArea<'a> {
    src: &'a [u8],
    width: i32,
    height: i32,
    x: i32,
    y: i32,
    scratch: &'a RefCell<Vec<u8>>,
}

impl BlitArea<'_> {
    /// Send the pixels of `r` (in the picture) to the window.
    fn blit(&self, r: DirtyRect) {
        let r = r.clamp_to(self.width.max(0) as u32, self.height.max(0) as u32);
        if r.is_empty() {
            return;
        }
        let stride = (self.width as usize).checked_mul(4).expect("canvas stride overflow");
        let row_bytes = (r.w as usize).checked_mul(4).expect("dirty row bytes overflow");
        let x_byte_off = (r.x as usize).checked_mul(4).expect("dirty x byte offset overflow");
        let mut tmp = self.scratch.borrow_mut();
        draw::push_clip(self.x + r.x, self.y + r.y, r.w, r.h);
        let (mut sy, y_end) = (r.y, r.y + r.h);
        while sy < y_end {
            let sh = (y_end - sy).min(BLIT_STRIP_ROWS);
            tmp.clear();
            for row in sy..(sy + sh) {
                let start = (row as usize)
                    .checked_mul(stride)
                    .and_then(|s| s.checked_add(x_byte_off))
                    .expect("canvas blit offset overflow");
                tmp.extend_from_slice(&self.src[start..start + row_bytes]);
            }
            let _ = draw::draw_image(&tmp, self.x + r.x, self.y + sy, r.w, sh, ColorDepth::Rgba8);
            sy += sh;
        }
        draw::pop_clip();
    }
}

/// What `fl_scroll` calls for the parts of the window that it could not copy.
unsafe extern "C" fn blit_window_area(
    data: *mut std::ffi::c_void,
    x: std::ffi::c_int,
    y: std::ffi::c_int,
    w: std::ffi::c_int,
    h: std::ffi::c_int,
) {
    // SAFETY: `data` is the `BlitArea` that the caller of `fl_scroll` passed and still holds.
    let area = unsafe { &*(data as *const BlitArea) };
    area.blit(DirtyRect { x: x - area.x, y: y - area.y, w, h });
}

/// The shadow cursor as WP draws it: a blue line two pixels wide, with arrows to the sides to which
/// typed text will go.
fn draw_shadow(place: ShadowPlace, ox: i32, oy: i32) {
    draw::set_draw_color(Color::from_rgb(0, 0, 255));
    let (x, y) = (ox + place.x, oy + place.y);
    draw::draw_rectf(x, y, 2, place.height);
    let middle = y + place.height / 2;
    let arrow = |tip: i32, back: i32| {
        for i in 0..4 {
            draw::draw_rectf(tip + back * i, middle - i, 1, 2 * i + 1);
        }
        let from = if back < 0 { tip - 6 } else { tip + 4 };
        draw::draw_rectf(from, middle - 1, 3, 3);
    };
    if place.align == ShadowAlign::Mark {
        // Short strokes at both ends, as of an insertion mark.
        for end in [y, y + place.height - 1] {
            fltk::draw::draw_line(x - 2, end, x + 2, end);
        }
        return;
    }
    if place.align != ShadowAlign::Left {
        arrow(x + 10, -1);
    }
    if place.align != ShadowAlign::Right {
        arrow(x - 9, 1);
    }
}

impl DocumentCanvas {
    pub fn new(
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        state: Rc<RefCell<AppState>>,
        draw_counter: Rc<Cell<u64>>,
        dispatch: Rc<dyn Fn(UiAction)>,
    ) -> Self {
        let mut inner = Widget::new(x, y, w, h, "");
        inner.set_frame(FrameType::DownBox);
        inner.set_color(Color::from_rgb(211, 211, 211));
        inner.set_visible_focus();

        // The drag of a box with the mouse: what is dragged, from where, and where the mouse is.
        let box_drag: Rc<Cell<Option<(Grip, [i32; 4])>>> = Rc::new(Cell::new(None));
        // Where a click in empty space would put the cursor.
        let shadow: Rc<Cell<Option<ShadowPlace>>> = Rc::new(Cell::new(None));

        // Blit wp-render's RGBA8 pixel buffer (or only its dirty sub-rect on Damage::User1).
        {
            let draw_state = Rc::clone(&state);
            let counter = Rc::clone(&draw_counter);
            let scratch: Rc<RefCell<Vec<u8>>> = Rc::new(RefCell::new(Vec::new()));
            let box_drag = Rc::clone(&box_drag);
            let shadow = Rc::clone(&shadow);
            // The box whose handles are on the screen.
            let shown_box: Cell<Option<(usize, DirtyRect)>> = Cell::new(None);
            let shown_shadow: Cell<Option<ShadowPlace>> = Cell::new(None);
            inner.draw(move |wid| {
                let wx = wid.x();
                let wy = wid.y();
                let ww = wid.w();
                let wh = wid.h();
                let inner_w = (ww - CANVAS_BEZEL_PX * 2).max(1);
                let inner_h = (wh - CANVAS_BEZEL_PX * 2).max(1);
                let dmg = wid.damage_type();
                if let Ok(mut st) = draw_state.try_borrow_mut() {
                    st.flush_render();
                    let resized = st.framebuffer().width() != inner_w as u32
                        || st.framebuffer().height() != inner_h as u32;
                    if resized {
                        st.resize(inner_w as u32, inner_h as u32);
                    }
                    let moved = st.take_frame_move();
                    let dirty_opt = st.take_last_dirty_rect();
                    let selected = st.selected_box();
                    let old_box = shown_box.replace(selected);
                    if moved.is_some() {
                        // The mouse will find the place again.
                        shadow.set(None);
                    }
                    let clean = shown_shadow.replace(shadow.get()) == shadow.get();
                    if !resized && dmg == Damage::User1 && old_box == selected && selected.is_none() && clean {
                        if let Some(m) = moved.filter(|m| m.rows as i32 <= inner_h) {
                            // A scroll: the window moves the rows it shows (`fl_scroll` copies
                            // them on the side of the display and asks for what it could not
                            // copy), and gets only what else has changed.
                            let buf = st.framebuffer();
                            let area = BlitArea {
                                src: buf.as_bytes(),
                                width: buf.width() as i32,
                                height: buf.height() as i32,
                                x: wx + CANVAS_BEZEL_PX,
                                y: wy + CANVAS_BEZEL_PX,
                                scratch: &scratch,
                            };
                            // SAFETY: `area` outlives the call, which uses it only while it runs.
                            unsafe {
                                fl_scroll(
                                    area.x,
                                    area.y,
                                    inner_w.min(area.width),
                                    m.rows as i32,
                                    0,
                                    m.dy,
                                    Some(blit_window_area),
                                    &area as *const BlitArea as *mut std::ffi::c_void,
                                );
                            }
                            for r in m.then {
                                area.blit(r);
                            }
                            FRAMES_MOVED_IN_WINDOW.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            counter.set(counter.get().saturating_add(1));
                            return;
                        }
                        if let Some(r) = dirty_opt {
                            let clamped = r.clamp_to(inner_w as u32, inner_h as u32);
                            if !clamped.is_empty()
                                && (clamped.w < inner_w || clamped.h < inner_h)
                            {
                                let buf = st.framebuffer();
                                let src = buf.as_bytes();
                                let stride = (buf.width() as usize)
                                    .checked_mul(4)
                                    .expect("canvas stride overflow");
                                let row_bytes = (clamped.w as usize)
                                    .checked_mul(4)
                                    .expect("dirty row bytes overflow");
                                let strip_max_len = row_bytes
                                    .checked_mul(BLIT_STRIP_ROWS.min(clamped.h) as usize)
                                    .expect("dirty strip bytes overflow");
                                let x_byte_off = (clamped.x as usize)
                                    .checked_mul(4)
                                    .expect("dirty x byte offset overflow");
                                let mut tmp = scratch.borrow_mut();
                                tmp.clear();
                                tmp.reserve(strip_max_len);
                                draw::push_clip(
                                    wx + CANVAS_BEZEL_PX + clamped.x,
                                    wy + CANVAS_BEZEL_PX + clamped.y,
                                    clamped.w,
                                    clamped.h,
                                );
                                let mut sy = clamped.y;
                                let y_end = clamped.y + clamped.h;
                                while sy < y_end {
                                    let sh = (y_end - sy).min(BLIT_STRIP_ROWS);
                                    tmp.clear();
                                    for row in sy..(sy + sh) {
                                        let start = (row as usize)
                                            .checked_mul(stride)
                                            .and_then(|s| s.checked_add(x_byte_off))
                                            .expect("canvas blit offset overflow");
                                        tmp.extend_from_slice(&src[start..start + row_bytes]);
                                    }
                                    let _ = draw::draw_image(
                                        &tmp,
                                        wx + CANVAS_BEZEL_PX + clamped.x,
                                        wy + CANVAS_BEZEL_PX + sy,
                                        clamped.w,
                                        sh,
                                        ColorDepth::Rgba8,
                                    );
                                    sy += sh;
                                }
                                draw::pop_clip();
                                if let Some(place) = shadow.get() {
                                    draw_shadow(place, wx + CANVAS_BEZEL_PX, wy + CANVAS_BEZEL_PX);
                                }
                                counter.set(counter.get().saturating_add(1));
                                return;
                            }
                        }
                    }
                    draw::draw_box(
                        FrameType::DownBox,
                        wx,
                        wy,
                        ww,
                        wh,
                        Color::from_rgb(211, 211, 211),
                    );
                    let buf = st.framebuffer();
                    let bw = buf.width() as i32;
                    let bh = buf.height() as i32;
                    let stride = (buf.width() as usize)
                        .checked_mul(4)
                        .expect("canvas stride overflow");
                    let bytes = buf.as_bytes();
                    draw::push_clip(
                        wx + CANVAS_BEZEL_PX,
                        wy + CANVAS_BEZEL_PX,
                        inner_w,
                        inner_h,
                    );
                    let mut y0 = 0;
                    while y0 < bh {
                        let sh = (bh - y0).min(BLIT_STRIP_ROWS);
                        let start = (y0 as usize)
                            .checked_mul(stride)
                            .expect("canvas strip start overflow");
                        let strip_bytes = (sh as usize)
                            .checked_mul(stride)
                            .expect("canvas strip len overflow");
                        let end = start
                            .checked_add(strip_bytes)
                            .expect("canvas strip end overflow");
                        let _ = draw::draw_image(
                            &bytes[start..end],
                            wx + CANVAS_BEZEL_PX,
                            wy + CANVAS_BEZEL_PX + y0,
                            bw,
                            sh,
                            ColorDepth::Rgba8,
                        );
                        y0 += sh;
                    }
                    if let Some((at, r)) = selected {
                        // Not over the Reveal Codes pane.
                        let view = st.rendered();
                        let h = if view.show_reveal_codes { view.split_y_px as i32 } else { inner_h };
                        let (ox, oy) = (wx + CANVAS_BEZEL_PX, wy + CANVAS_BEZEL_PX);
                        draw::push_clip(ox, oy, inner_w, h.min(inner_h));
                        draw_handles(view.box_outline_px(at).unwrap_or(r), ox, oy);
                        if let Some((grip, [x0, y0, x, y])) = box_drag.get() {
                            draw_outline(grip.drag(r, x - x0, y - y0), ox, oy);
                        }
                        draw::pop_clip();
                    }
                    if let Some(place) = shadow.get() {
                        draw_shadow(place, wx + CANVAS_BEZEL_PX, wy + CANVAS_BEZEL_PX);
                    }
                    if let Some(shape) = &st.drawing {
                        shape.paint(wx + CANVAS_BEZEL_PX, wy + CANVAS_BEZEL_PX);
                    }
                    draw::pop_clip();
                    counter.set(counter.get().saturating_add(1));
                }
            });
        }

        // Mouse, focus, wheel, paste, and keyboard event handling.
        {
            let ev_state = Rc::clone(&state);
            let dispatch = Rc::clone(&dispatch);
            let shadow = Rc::clone(&shadow);
            let dragging_selection: Rc<Cell<Option<(usize, bool)>>> = Rc::new(Cell::new(None));
            let dragging_divider: Rc<Cell<bool>> = Rc::new(Cell::new(false));
            let doc_ctx_menu = fltk::menu::MenuItem::new(&[
                "Cut",
                "Copy",
                "Paste",
                "Select All",
                "Font...",
                "Margins...",
                "Page Size...",
                "Insert Table...",
                "Find and Replace...",
                "Reveal Codes",
            ]);
            let reveal_ctx_menu = fltk::menu::MenuItem::new(&[
                "Delete Forward",
                "Delete Backward",
                "Select All",
                "Hide Reveal Codes",
                "Preferences...",
            ]);
            let prev_grp = fltk::group::Group::try_current();
            fltk::group::Group::set_current(None::<&fltk::group::Group>);
            let dyn_spell_menu = Rc::new(RefCell::new(fltk::menu::MenuButton::new(0, 0, 0, 0, "")));
            fltk::group::Group::set_current(prev_grp.as_ref());

            inner.handle(move |wid, ev| {
                let local_x = app::event_x() - wid.x() - CANVAS_BEZEL_PX;
                let local_y = app::event_y() - wid.y() - CANVAS_BEZEL_PX;

                // Anything but typing acts on the picture of all that was typed.
                if matches!(
                    ev,
                    Event::Push
                        | Event::Drag
                        | Event::MouseWheel
                        | Event::Paste
                        | Event::Focus
                        | Event::Unfocus
                ) {
                    if let Ok(mut st) = ev_state.try_borrow_mut() {
                        st.flush_render();
                    }
                }
                match ev {
                    Event::Focus => {
                        if let Ok(mut st) = ev_state.try_borrow_mut() {
                            st.set_focus(true);
                        }
                        wid.redraw();
                        dispatch(UiAction::SyncChrome);
                        true
                    }
                    Event::Unfocus => {
                        if let Ok(mut st) = ev_state.try_borrow_mut() {
                            st.set_focus(false);
                        }
                        wid.redraw();
                        dispatch(UiAction::SyncChrome);
                        true
                    }
                    Event::Enter | Event::Move => {
                        let drawing = ev_state.try_borrow_mut().is_ok_and(|mut st| {
                            st.drawing_move(local_x, local_y);
                            st.drawing.is_some()
                        });
                        if drawing {
                            if let Some(mut win) = wid.top_window() {
                                win.set_cursor(Cursor::Cross);
                            }
                            wid.redraw();
                            return true;
                        }
                        let ctrl = app::event_state().contains(Shortcut::Ctrl);
                        let cursor = ev_state.try_borrow().ok().map(|st| {
                            if let Some(grip) = st.grip_at_px(local_x, local_y) {
                                return grip.cursor();
                            }
                            match st.hit_test(local_x, local_y) {
                                CanvasHit::SplitDivider => Cursor::NS,
                                CanvasHit::Document { .. } => {
                                    let rv = st.rendered();
                                    if rv.comment_at_px(local_x, local_y).is_some()
                                        || (ctrl && rv.hyperlink_at_px(local_x, local_y).is_some())
                                    {
                                        return Cursor::Hand;
                                    }
                                    // WP shows an arrow where a click takes the whole cell.
                                    if let Some((_, upper)) = st.cell_side_at_px(local_x, local_y) {
                                        return if upper { Cursor::N } else { Cursor::W };
                                    }
                                    let on_paper = rv.page_rects.iter().any(|r| {
                                        local_x >= r.x
                                            && local_x < r.x + r.w
                                            && local_y >= r.y
                                            && local_y < r.y + r.h
                                    });
                                    if on_paper {
                                        Cursor::Insert
                                    } else {
                                        Cursor::Default
                                    }
                                }
                                CanvasHit::RevealCodes { .. } => Cursor::Default,
                            }
                        });
                        if let (Some(cur), Some(mut win)) = (cursor, wid.top_window()) {
                            win.set_cursor(cur);
                        }
                        let place = ev_state.try_borrow().ok().and_then(|st| st.shadow_at_px(local_x, local_y));
                        if shadow.replace(place) != place {
                            wid.redraw();
                        }
                        true
                    }
                    Event::Leave => {
                        if shadow.take().is_some() {
                            wid.redraw();
                        }
                        if let Some(mut win) = wid.top_window() {
                            win.set_cursor(Cursor::Default);
                        }
                        true
                    }
                    Event::Push => {
                        let _ = wid.take_focus();
                        shadow.set(None);
                        if app::event_button() == 3 {
                            let on_box = ev_state.try_borrow().ok().and_then(|st| st.box_at_px(local_x, local_y, true));
                            if let Some(at) = on_box {
                                if let Ok(mut st) = ev_state.try_borrow_mut() {
                                    st.select_box(Some(at));
                                }
                                wid.redraw();
                                let spec = ev_state.try_borrow().ok().and_then(|st| st.document().box_at(at));
                                let commands: Vec<_> = crate::graphics_actions::BOX_MENU
                                    .iter()
                                    .filter(|c| spec.as_ref().is_some_and(|b| crate::graphics_actions::applies(c.1, b)))
                                    .collect();
                                let picked = {
                                    let mut menu = dyn_spell_menu.borrow_mut();
                                    menu.clear();
                                    for c in &commands {
                                        menu.add(c.0, Shortcut::None, fltk::menu::MenuFlag::Normal, |_| {});
                                    }
                                    menu.resize(app::event_x(), app::event_y(), 0, 0);
                                    menu.popup()
                                };
                                // Submenus have names of their own, so the last part tells the command.
                                let label = picked.and_then(|item| item.label());
                                let chosen = commands
                                    .iter()
                                    .find(|c| label.as_deref() == Some(&*crate::graphics_actions::last_part(c.0)));
                                if let Some(c) = chosen {
                                    let action = crate::graphics_actions::GraphicsAction::Box(c.1);
                                    dispatch(UiAction::Graphics(action));
                                }
                                return true;
                            }
                            let (in_reveal, moved, spell_issue) =
                                if let Ok(mut st) = ev_state.try_borrow_mut() {
                                    let hit = st.hit_test(local_x, local_y);
                                    match hit {
                                        CanvasHit::RevealCodes { .. } => (true, false, None),
                                        CanvasHit::Document { token_index } => {
                                            let iss = if st.show_spell_as_you_go() {
                                                st.spell_issue_at_token(token_index)
                                            } else {
                                                None
                                            };
                                            if st.selection_pair().is_none() {
                                                st.click_at(local_x, local_y, 0, false);
                                                (false, true, iss)
                                            } else {
                                                (false, false, iss)
                                            }
                                        }
                                        CanvasHit::SplitDivider => return true,
                                    }
                                } else {
                                    return false;
                                };
                            if moved {
                                wid.redraw();
                                dispatch(UiAction::SyncChrome);
                            }
                            let popup_x = app::event_x();
                            let popup_y = app::event_y();
                            let grammar = match &spell_issue {
                                None if !in_reveal => ev_state.try_borrow().ok().and_then(|st| {
                                    Some((st.marked_grammar_at_caret()?, (st.document().doc_id(), st.document().revision())))
                                }),
                                _ => None,
                            };
                            if let Some((issue, of)) = grammar {
                                let picked = {
                                    let mut menu = dyn_spell_menu.borrow_mut();
                                    menu.clear();
                                    menu.set_pos(popup_x, popup_y);
                                    let all = issue.suggestions.iter().map(|s| &s[..]).chain(["Grammatik..."]);
                                    for (i, text) in all.enumerate() {
                                        let last = i + 1 == issue.suggestions.len();
                                        let flag = if last { fltk::menu::MenuFlag::MenuDivider } else { fltk::menu::MenuFlag::Normal };
                                        menu.add(&text.replace('/', "\\/"), Shortcut::None, flag, |_| {});
                                    }
                                    menu.popup();
                                    menu.value()
                                };
                                let tools = |action| dispatch(UiAction::Tools(action));
                                match usize::try_from(picked).ok().map(|i| (i, issue.suggestions.get(i))) {
                                    Some((_, Some(text))) => tools(crate::tools_actions::ToolsAction::TakePrompt {
                                        of,
                                        start: issue.start_tok,
                                        end: issue.end_tok,
                                        text: text.clone(),
                                    }),
                                    Some((i, None)) if i == issue.suggestions.len() => tools(crate::tools_actions::ToolsAction::Grammatik),
                                    _ => {}
                                }
                                return true;
                            }
                            if let Some(iss) = spell_issue {
                                let suggs: Vec<String> =
                                    iss.suggestions.iter().take(5).cloned().collect();
                                let mut labels: Vec<String> = suggs.clone();
                                if labels.is_empty() {
                                    labels.push("(no suggestions)".to_string());
                                }
                                let sugg_count = labels.len();
                                labels.push("Add to Dictionary".to_string());
                                labels.push("Ignore in Document".to_string());
                                labels.push("Spell Check...".to_string());
                                labels.push("Cut".to_string());
                                labels.push("Copy".to_string());
                                labels.push("Paste".to_string());
                                labels.push("Select All".to_string());
                                let picked = {
                                    let mut menu_btn = dyn_spell_menu.borrow_mut();
                                    menu_btn.clear();
                                    menu_btn.set_pos(popup_x, popup_y);
                                    for (i, lbl) in labels.iter().enumerate() {
                                        let escaped = lbl.replace('\\', "\\\\").replace('/', "\\/");
                                        let flags = if i + 1 == sugg_count || lbl == "Spell Check..."
                                        {
                                            fltk::menu::MenuFlag::MenuDivider
                                        } else {
                                            fltk::menu::MenuFlag::Normal
                                        };
                                        menu_btn.add(&escaped, Shortcut::None, flags, |_| {});
                                    }
                                    menu_btn.popup()
                                };
                                if let Some(item) = picked {
                                    if let Some(lbl) = item.label() {
                                        let action = if suggs.iter().any(|s| s == &lbl) {
                                            Some(UiAction::SpellReplace {
                                                start: iss.start_tok,
                                                end: iss.end_tok,
                                                replacement: lbl,
                                            })
                                        } else {
                                            match lbl.as_str() {
                                                "Add to Dictionary" => {
                                                    Some(UiAction::SpellAddWord(iss.word.clone()))
                                                }
                                                "Ignore in Document" => {
                                                    Some(UiAction::SpellIgnoreWord(iss.word.clone()))
                                                }
                                                "Spell Check..." => {
                                                    Some(UiAction::ShowSpellCheckerDialog)
                                                }
                                                "Cut" => Some(UiAction::Cut),
                                                "Copy" => Some(UiAction::Copy),
                                                "Paste" => Some(UiAction::RequestPaste),
                                                "Select All" => Some(UiAction::SelectAll),
                                                _ => None,
                                            }
                                        };
                                        if let Some(act) = action {
                                            dispatch(act);
                                        }
                                    }
                                }
                                return true;
                            }
                            let picked = if in_reveal {
                                reveal_ctx_menu.popup(popup_x, popup_y)
                            } else {
                                doc_ctx_menu.popup(popup_x, popup_y)
                            };
                            if let Some(item) = picked {
                                if let Some(lbl) = item.label() {
                                    let action = match (in_reveal, lbl.as_str()) {
                                        (false, "Cut") => Some(UiAction::Cut),
                                        (false, "Copy") => Some(UiAction::Copy),
                                        (false, "Paste") => Some(UiAction::RequestPaste),
                                        (_, "Select All") => Some(UiAction::SelectAll),
                                        (false, "Font...") => Some(UiAction::ShowFontDialog),
                                        (false, "Margins...") => Some(UiAction::ShowMarginsDialog),
                                        (false, "Page Size...") => {
                                            Some(UiAction::ShowPageSizeDialog)
                                        }
                                        (false, "Insert Table...") => {
                                            Some(UiAction::ShowCreateTableDialog)
                                        }
                                        (false, "Find and Replace...") => {
                                            Some(UiAction::ShowFindReplaceDialog)
                                        }
                                        (false, "Reveal Codes")
                                        | (true, "Hide Reveal Codes") => {
                                            Some(UiAction::ToggleRevealCodes)
                                        }
                                        (true, "Delete Forward") => Some(UiAction::DeleteForward),
                                        (true, "Delete Backward") => Some(UiAction::DeleteBackward),
                                        (true, "Preferences...") => {
                                            Some(UiAction::ShowPreferencesDialog)
                                        }
                                        _ => None,
                                    };
                                    if let Some(act) = action {
                                        dispatch(act);
                                    }
                                }
                            }
                            return true;
                        }
                        if app::event_button() == 1 {
                            let clicks = app::event_clicks_num();
                            if let Ok(mut st) = ev_state.try_borrow_mut() {
                                if st.drawing.is_some() {
                                    if st.drawing_press(local_x, local_y, clicks > 0) {
                                        st.finish_drawing();
                                        drop(st);
                                        dispatch(UiAction::SyncChrome);
                                    }
                                    wid.redraw();
                                    return true;
                                }
                            }
                            let shift = app::event_state().contains(Shortcut::Shift);
                            let ctrl = app::event_state().contains(Shortcut::Ctrl);
                            // With active links a click follows one; the Ctrl key does in any case.
                            let follows = ev_state.try_borrow().is_ok_and(|st| st.preferences().file_menu.links_active);
                            if ctrl || (follows && !shift && clicks == 0) {
                                let hl = ev_state
                                    .try_borrow()
                                    .ok()
                                    .and_then(|st| st.rendered().hyperlink_at_px(local_x, local_y));
                                if let Some(target) = hl {
                                    dispatch(UiAction::FollowHyperlink(target));
                                    return true;
                                }
                            }
                            if !shift && clicks == 0 {
                                let cm = ev_state
                                    .try_borrow()
                                    .ok()
                                    .and_then(|st| st.rendered().comment_at_px(local_x, local_y));
                                if let Some(comment) = cm {
                                    dispatch(UiAction::EditCommentAt(comment.token_index));
                                    return true;
                                }
                            }
                            // WP selects a box with a click, moves it by dragging and opens it with
                            // a double click.
                            let mut open_box = None;
                            let mut selection_changed = false;
                            if let Ok(mut st) = ev_state.try_borrow_mut() {
                                // The text of a box is edited where it is clicked.
                                let in_text = !shift && st.over_part_text(local_x, local_y);
                                let mut grip = st.grip_at_px(local_x, local_y).filter(|_| !in_text);
                                if grip.is_none() {
                                    let at = st.box_at_px(local_x, local_y, false).filter(|_| !shift && !in_text);
                                    if at.is_some() || st.selected_box().is_some() {
                                        st.select_box(at);
                                        wid.redraw();
                                        selection_changed = true;
                                    }
                                    grip = at.map(|_| Grip::default());
                                }
                                if let Some(grip) = grip {
                                    if clicks > 0 {
                                        open_box = st.selected_box().map(|b| b.0);
                                    } else {
                                        box_drag.set(Some((grip, [local_x, local_y, local_x, local_y])));
                                    }
                                }
                            }
                            if selection_changed {
                                dispatch(UiAction::SyncChrome);
                            }
                            if box_drag.get().is_some() {
                                return true;
                            }
                            if open_box.is_some() {
                                dispatch(UiAction::EditBox(open_box));
                                return true;
                            }
                            if !shift {
                                if let Ok(mut st) = ev_state.try_borrow_mut() {
                                    let side = st.cell_side_at_px(local_x, local_y);
                                    if let Some((at, upper)) = side {
                                        // One click: the cell. Two: its row or column. Three: the table.
                                        let (row, column) = match clicks {
                                            0 => (false, false),
                                            1 => (!upper, upper),
                                            _ => (true, true),
                                        };
                                        if st.select_cells_at(at, row, column) {
                                            drop(st);
                                            dragging_selection.set((clicks == 0).then_some((at, false)));
                                            wid.redraw();
                                            dispatch(UiAction::SyncChrome);
                                            return true;
                                        }
                                    }
                                }
                            }
                            let mut start_sel_drag = None;
                            let mut start_div_drag = false;
                            if let Ok(mut st) = ev_state.try_borrow_mut() {
                                let free = clicks == 0 && !shift && !st.select_mode();
                                if let Some(place) = st.shadow_at_px(local_x, local_y).filter(|_| free) {
                                    st.go_to_shadow(place);
                                    drop(st);
                                    dragging_selection.set(None);
                                    wid.redraw();
                                    dispatch(UiAction::SyncChrome);
                                    return true;
                                }
                                let hit = st.click_at(local_x, local_y, clicks, shift);
                                match hit {
                                    CanvasHit::SplitDivider => {
                                        start_div_drag = true;
                                    }
                                    CanvasHit::Document { .. } if clicks == 0 => {
                                        let anchor = st
                                            .selection_pair()
                                            .map(|(a, _)| a)
                                            .unwrap_or_else(|| st.document().cursor());
                                        start_sel_drag = Some((anchor, false));
                                    }
                                    CanvasHit::RevealCodes { .. } if clicks == 0 => {
                                        let anchor = st
                                            .selection_pair()
                                            .map(|(a, _)| a)
                                            .unwrap_or_else(|| st.document().cursor());
                                        start_sel_drag = Some((anchor, true));
                                    }
                                    _ => {}
                                }
                            }
                            dragging_divider.set(start_div_drag);
                            dragging_selection.set(start_sel_drag);
                            wid.redraw();
                            dispatch(UiAction::SyncChrome);
                            return true;
                        }
                        false
                    }
                    Event::Drag => {
                        if ev_state.try_borrow_mut().is_ok_and(|mut st| st.drawing_move(local_x, local_y)) {
                            wid.redraw();
                            return true;
                        }
                        if let Some((grip, [x0, y0, ..])) = box_drag.get() {
                            box_drag.set(Some((grip, [x0, y0, local_x, local_y])));
                            wid.redraw();
                            return true;
                        }
                        if dragging_divider.get() {
                            if let Ok(mut st) = ev_state.try_borrow_mut() {
                                st.set_reveal_codes_ratio_from_y(local_y);
                            }
                            wid.redraw();
                            dispatch(UiAction::SyncChrome);
                            return true;
                        }
                        if let Some((anchor, in_reveal)) = dragging_selection.get() {
                            if let Ok(mut st) = ev_state.try_borrow_mut() {
                                st.drag_select_to(local_x, local_y, anchor, in_reveal);
                            }
                            wid.redraw();
                            dispatch(UiAction::SyncChrome);
                            return true;
                        }
                        false
                    }
                    Event::Released => {
                        if let Ok(mut st) = ev_state.try_borrow_mut() {
                            if st.drawing_ends_on_release() {
                                st.finish_drawing();
                                drop(st);
                                dispatch(UiAction::SyncChrome);
                                wid.redraw();
                                return true;
                            }
                            if st.drawing.is_some() {
                                return true;
                            }
                        }
                        if let Some((grip, [x0, y0, x, y])) = box_drag.take() {
                            // A click often moves the mouse a little.
                            if (x - x0).abs().max((y - y0).abs()) > 2 {
                                if let Ok(mut st) = ev_state.try_borrow_mut() {
                                    st.drag_selected_box(grip, x - x0, y - y0, x, y);
                                }
                                dispatch(UiAction::SyncChrome);
                            }
                            wid.redraw();
                            return true;
                        }
                        dragging_divider.set(false);
                        dragging_selection.set(None);
                        if ev_state.try_borrow_mut().is_ok_and(|mut st| st.apply_quick_format()) {
                            dispatch(UiAction::SyncChrome);
                            wid.redraw();
                        }
                        true
                    }
                    Event::MouseWheel => {
                        let dy = app::event_dy_value();
                        if dy != 0 {
                            let delta_px = match app::event_dy() {
                                app::MouseWheel::Up => -(dy.abs() * 36),
                                app::MouseWheel::Down => dy.abs() * 36,
                                _ => dy * 36,
                            };
                            if let Ok(mut st) = ev_state.try_borrow_mut() {
                                st.scroll_by(0, delta_px);
                            }
                            wid.set_damage_type(Damage::User1);
                            dispatch(UiAction::SyncChrome);
                            return true;
                        }
                        false
                    }
                    Event::Paste => {
                        let text = app::event_text();
                        dispatch(UiAction::PasteText(text));
                        true
                    }
                    Event::KeyDown => {
                        if shadow.take().is_some() {
                            wid.redraw();
                        }
                        // Window > Minimize All: no document is on the screen to type into.
                        let minimized = ev_state
                            .try_borrow()
                            .is_ok_and(|st| st.mdi_mode() == crate::state::MdiMode::Minimized);
                        if minimized {
                            return false;
                        }
                        if app::event_key() == Key::Escape
                            && ev_state.try_borrow_mut().is_ok_and(|mut st| st.cancel_drawing())
                        {
                            wid.redraw();
                            dispatch(UiAction::SyncChrome);
                            return true;
                        }
                        let selected = ev_state.try_borrow().ok().and_then(|st| st.selected_box());
                        if let Some((at, _)) = selected {
                            let action = match app::event_key() {
                                Key::Delete | Key::BackSpace => Some(UiAction::DeleteSelectedBox),
                                Key::Enter | Key::KPEnter => Some(UiAction::EditBox(Some(at))),
                                _ => None,
                            };
                            let done = action.is_some() || app::event_key() == Key::Escape;
                            // Commands from the keyboard are for the box; what moves or types is not.
                            let key = app::event_key().bits();
                            let command = key >= Key::ShiftL.bits()
                                || (Key::F1.bits()..=Key::F12.bits()).contains(&key)
                                || app::event_state().intersects(Shortcut::Ctrl | Shortcut::Alt);
                            if action.is_none() && (done || !command) {
                                if let Ok(mut st) = ev_state.try_borrow_mut() {
                                    st.select_box(None);
                                }
                                wid.redraw();
                            }
                            if let Some(action) = action {
                                dispatch(action);
                            }
                            if done {
                                return true;
                            }
                        }
                        let (profile, in_table) = ev_state
                            .try_borrow()
                            .map(|st| {
                                // Only Tab needs to know, and finding out costs a look at the
                                // whole document.
                                let tab = app::event_key() == Key::Tab;
                                (
                                    st.preferences().keyboard.profile,
                                    tab && st.document().is_in_table(),
                                )
                            })
                            .unwrap_or((KeyboardProfile::default(), false));
                        if let Some(action) = translate_keydown(
                            app::event_key(),
                            app::event_state(),
                            &app::event_text(),
                            profile,
                            in_table,
                        ) {
                            // Edit > Repeat Next Action counts for the next key.
                            let times = ev_state
                                .try_borrow_mut()
                                .map(|mut st| st.take_repeat_for(&action))
                                .unwrap_or(1);
                            for _ in 1..times {
                                dispatch(action.clone());
                            }
                            dispatch(action);
                            return true;
                        }
                        false
                    }
                    _ => false,
                }
            });
        }

        Self { inner }
    }

    /// Trigger an incremental dirty-rect blit (`Damage::User1`) without repainting the bezel.
    pub fn redraw_dirty(&mut self) {
        self.inner.set_damage_type(Damage::User1);
    }
}

/// The command of a key press. The default keyboard is WP 8.1 for Linux's own, as pressed in the
/// live program (docs/re/30-menu-inventory.md); the other profiles keep the keys of earlier
/// wordexact builds.
fn translate_keydown(
    key: Key,
    mods: Shortcut,
    text: &str,
    profile: KeyboardProfile,
    in_table: bool,
) -> Option<UiAction> {
    match profile {
        KeyboardProfile::Xwp8 => xwp8_keydown(key, mods, text, in_table),
        _ => legacy_keydown(key, mods, text, profile, in_table),
    }
}

/// WP 8.1 for Linux's keyboard. Alt+Fn and Shift+Ctrl+Fn are the same command there.
fn xwp8_keydown(key: Key, mods: Shortcut, text: &str, in_table: bool) -> Option<UiAction> {
    let shift = mods.contains(Shortcut::Shift);
    let alt = mods.contains(Shortcut::Alt);
    let meta = mods.contains(Shortcut::Meta);
    let ctrl = if cfg!(target_os = "macos") {
        meta || mods.contains(Shortcut::Ctrl)
    } else {
        mods.contains(Shortcut::Ctrl)
    };

    // Inside a table, Ctrl+Tab inserts a literal tab inside the cell rather than switching MDI docs.
    if in_table && ctrl && !alt && !shift && key == Key::Tab {
        return Some(UiAction::InsertTab);
    }

    let fkey = [
        Key::F1,
        Key::F2,
        Key::F3,
        Key::F4,
        Key::F5,
        Key::F6,
        Key::F7,
        Key::F8,
        Key::F9,
        Key::F10,
        Key::F11,
        Key::F12,
    ]
    .iter()
    .position(|&k| k == key)
    .map(|i| i + 1);
    if let Some(n) = fkey {
        // 0 plain, 1 Shift, 2 Ctrl, 3 Alt or Shift+Ctrl, 4 Alt+Shift.
        let level = match (shift, ctrl, alt) {
            (false, false, false) => 0,
            (true, false, false) => 1,
            (false, true, false) => 2,
            (false, false, true) | (true, true, false) => 3,
            (true, false, true) => 4,
            _ => return None,
        };
        let flush_right = UiAction::InsertTabAction(TabAction::FlushRight { dot_leader: false });
        let center = UiAction::InsertTabAction(TabAction::CenterOnMargins { dot_leader: false });
        return match (n, level) {
            (1, 0) => Some(UiAction::ShowHelpContents),
            (1, 2) => Some(UiAction::ShowSpellCheckerDialog),
            (1, 3) => Some(UiAction::ShowThesaurusDialog),
            (1, 4) => Some(UiAction::Tools(crate::tools_actions::ToolsAction::Grammatik)),
            (2, 0) | (2, 2) => Some(UiAction::ShowFindReplaceDialog),
            (3, 0) => Some(UiAction::SaveDocAs),
            (3, 1) => Some(UiAction::SaveDoc),
            (3, 3) => Some(UiAction::ToggleRevealCodes),
            (3, 4) => Some(UiAction::ToggleRulerBar),
            (4, 0) => Some(UiAction::OpenDoc),
            (4, 1) => Some(UiAction::NewDoc),
            (4, 2) => Some(UiAction::CloseDoc),
            (4, 3) if !alt => Some(UiAction::ExitApp),
            (5, 0) => Some(UiAction::ShowPrintExportDialog),
            (5, 1) => Some(UiAction::ToggleFullPageZoom),
            (5, 2) => Some(UiAction::SetDraftView),
            (5, 3) => Some(UiAction::SetPageDirectView),
            (6, 0) => Some(UiAction::ToggleAttr(Attribute::Bold)),
            (6, 1) => Some(center),
            (6, 2) => Some(UiAction::ShowOtherCodesDialog),
            (6, 3) => Some(flush_right),
            (7, 0) => Some(UiAction::InsertTabAction(TabAction::LeftIndent)),
            (7, 1) => Some(center),
            (7, 2) => Some(UiAction::InsertHangingIndent),
            (7, 3) => Some(flush_right),
            (7, 4) => Some(UiAction::InsertTabAction(TabAction::DecimalTab {
                dot_leader: false,
            })),
            (8, 0) => Some(UiAction::ToggleSelectMode),
            (8, 2) => Some(UiAction::ShowMarginsDialog),
            (8, 3) => Some(UiAction::ShowStylesDialog),
            (9, 0) => Some(UiAction::ShowFontDialog),
            (9, 1) => Some(UiAction::Tools(crate::tools_actions::ToolsAction::Merge(crate::merge_actions::MergeAction::Start))),
            (9, 2) => Some(UiAction::Tools(crate::tools_actions::ToolsAction::Generate)),
            (9, 3) => Some(UiAction::ShowSortDialog),
            (10, 0) => Some(UiAction::SaveDoc),
            (10, 1) | (10, 3) => Some(UiAction::ShowMacroPlayDialog),
            (10, 2) => Some(UiAction::ShowMacroRecordDialog),
            (11, 0) => Some(UiAction::ShowInsertImageBoxDialog),
            (11, 1) => Some(UiAction::EditBox(None)),
            (11, 2) => Some(UiAction::InsertGraphicsLine(false)),
            (11, 3) => Some(UiAction::ShowTextBoxDialog),
            (12, 0) => Some(UiAction::ShowCreateTableDialog),
            _ => None,
        };
    }

    if ctrl && !alt {
        if key == Key::Tab {
            // As in WP, where the key does what Tab does there: a tab in a line without text,
            // an indent code behind text. Documents are changed from the Window menu.
            return (!shift).then_some(UiAction::InsertTabOrIndent);
        }
        if key == Key::from_char(' ') {
            return Some(UiAction::InsertHardSpace);
        }
        if shift && matches!(key_ascii_lower(key), Some('-' | '_')) {
            return Some(UiAction::InsertSoftHyphen);
        }
        if matches!(key, Key::Enter | Key::KPEnter) {
            return Some(UiAction::InsertHardPage);
        }
        if key == Key::Home {
            return Some(UiAction::MoveDocStart(shift));
        }
        if key == Key::End {
            return Some(UiAction::MoveDocEnd(shift));
        }
        if key == Key::Left {
            return Some(UiAction::MoveWordLeft(shift));
        }
        if key == Key::Right {
            return Some(UiAction::MoveWordRight(shift));
        }
        let ch = key_ascii_lower(key)?;
        if shift {
            return match ch {
                'b' => Some(UiAction::InsertLastBullet),
                'z' => Some(UiAction::Undelete),
                'q' => Some(UiAction::SetQuickMark),
                'r' => Some(UiAction::Redo),
                's' => Some(UiAction::SaveAll),
                _ => None,
            };
        }
        return match ch {
            'a' => Some(UiAction::SelectAll),
            'b' => Some(UiAction::ToggleAttr(Attribute::Bold)),
            'c' => Some(UiAction::Copy),
            'd' => Some(UiAction::InsertDateText),
            'e' => Some(UiAction::InsertJustification(Justification::Center)),
            'f' => Some(UiAction::ShowFindReplaceDialog),
            'g' => Some(UiAction::ShowGoToDialog),
            'h' => Some(UiAction::InsertOutlineItem { bullet: false }),
            'i' => Some(UiAction::ToggleAttr(Attribute::Italic)),
            'j' => Some(UiAction::InsertJustification(Justification::Full)),
            'l' => Some(UiAction::InsertJustification(Justification::Left)),
            'n' | 't' => Some(UiAction::NewDoc),
            'p' => Some(UiAction::InsertNumber(wp_core::InlineNumberKind::PageNumber)),
            'q' => Some(UiAction::FindQuickMark),
            'r' => Some(UiAction::InsertJustification(Justification::Right)),
            's' => Some(UiAction::SaveDoc),
            'u' => Some(UiAction::ToggleAttr(Attribute::Underline)),
            'v' => Some(UiAction::RequestPaste),
            'w' => Some(UiAction::ShowWpCharsDialog),
            'x' => Some(UiAction::Cut),
            'z' => Some(UiAction::Undo),
            _ => None,
        };
    }

    if !alt && !meta {
        return editing_key(key, shift, text, in_table);
    }
    None
}

/// Cursor keys, deleting and typed text: the same on every keyboard.
fn editing_key(key: Key, shift: bool, text: &str, in_table: bool) -> Option<UiAction> {
    match key {
        Key::Left => return Some(UiAction::MoveLeft(shift)),
        Key::Right => return Some(UiAction::MoveRight(shift)),
        Key::Up => return Some(UiAction::MoveUp(shift)),
        Key::Down => return Some(UiAction::MoveDown(shift)),
        Key::Home => return Some(UiAction::MoveLineStart(shift)),
        Key::End => return Some(UiAction::MoveLineEnd(shift)),
        Key::PageUp => return Some(UiAction::MovePageUp(shift)),
        Key::PageDown => return Some(UiAction::MovePageDown(shift)),
        Key::BackSpace => return Some(UiAction::DeleteBackward),
        Key::Delete => return Some(UiAction::DeleteForward),
        Key::Enter | Key::KPEnter => return Some(UiAction::InsertHardReturn),
        Key::Tab if in_table && shift => return Some(UiAction::TablePrevCell),
        Key::Tab if in_table => return Some(UiAction::TableNextCell),
        Key::Tab if shift => return Some(UiAction::InsertTabAction(TabAction::BackTab)),
        Key::Tab => return Some(UiAction::InsertTab),
        Key::Insert if !shift => return Some(UiAction::ToggleTypeover),
        Key::Escape => return Some(UiAction::ClearSelection),
        _ => {}
    }
    let printable: String = text
        .chars()
        .filter(|&c| !c.is_control() && c != '\x7f')
        .collect();
    if !printable.is_empty() {
        return Some(UiAction::InsertText(printable));
    }
    None
}

/// The keys of wordexact builds before the default keyboard became WP 8.1 for Linux's.
fn legacy_keydown(
    key: Key,
    mods: Shortcut,
    text: &str,
    profile: KeyboardProfile,
    in_table: bool,
) -> Option<UiAction> {
    let shift = mods.contains(Shortcut::Shift);
    let alt = mods.contains(Shortcut::Alt);
    let ctrl = mods.contains(Shortcut::Ctrl);
    let meta = mods.contains(Shortcut::Meta);
    let accel = if cfg!(target_os = "macos") {
        meta || ctrl
    } else {
        ctrl
    };

    // Inside a table, Ctrl+Tab inserts a literal tab inside the cell rather than switching MDI docs.
    if in_table && accel && !alt && !shift && key == Key::Tab {
        return Some(UiAction::InsertTab);
    }

    // MDI document switching and close (Ctrl+F6, Ctrl+Tab, Ctrl+F4).
    if accel && !alt {
        if key == Key::F6 || key == Key::Tab {
            return Some(if shift {
                UiAction::PrevDocument
            } else {
                UiAction::NextDocument
            });
        }
        if key == Key::F4 {
            return Some(UiAction::CloseDoc);
        }
    }

    // Ruler Bar toggle (WP 8.1 Alt+Shift+F3).
    if key == Key::F3 && alt && shift && !accel {
        return Some(UiAction::ToggleRulerBar);
    }

    // Reveal Codes toggle (WP 8.1 Alt+F3 or Shift+Ctrl+F3).
    if key == Key::F3 && (alt || (accel && shift)) {
        return Some(UiAction::ToggleRevealCodes);
    }

    // Macro Play (Alt+F10 or Shift+Ctrl+F10).
    if key == Key::F10 && (alt || (accel && shift)) {
        return Some(UiAction::ShowMacroPlayDialog);
    }

    // Macro Record (Ctrl+F10).
    if key == Key::F10 && accel && !alt && !shift {
        return Some(UiAction::ShowMacroRecordDialog);
    }

    // Find & Replace (Ctrl+F2; WP60DOS also supports F2).
    if key == Key::F2 && accel && !alt {
        return Some(UiAction::ShowFindReplaceDialog);
    }

    // Phase 9 M1 classic WP 8.1 function-key bindings (plain F7 stays Italic).
    if key == Key::F7 && !meta {
        if accel && shift && !alt {
            return Some(UiAction::InsertTabAction(TabAction::DoubleIndent));
        }
        if accel && !alt && !shift {
            return Some(UiAction::InsertHangingIndent);
        }
        if alt && !accel && !shift {
            return Some(UiAction::InsertTabAction(TabAction::FlushRight {
                dot_leader: false,
            }));
        }
        if shift && !accel && !alt {
            return Some(UiAction::InsertTabAction(TabAction::CenterOnMargins {
                dot_leader: false,
            }));
        }
    }
    if key == Key::F5 && !meta && !shift {
        if accel && !alt {
            return Some(UiAction::ShowKeepTogetherDialog);
        }
        if alt && !accel {
            return Some(UiAction::ShowCenterPageDialog);
        }
    }

    // Classic WordPerfect 8.1 function keys.
    if !accel && !alt && !meta && !shift {
        match key {
            Key::F2 if profile == KeyboardProfile::Wp60Dos => {
                return Some(UiAction::ShowFindReplaceDialog);
            }
            Key::F4 => return Some(UiAction::InsertTabAction(TabAction::LeftIndent)),
            Key::F6 => return Some(UiAction::ToggleAttr(Attribute::Bold)),
            Key::F7 => return Some(UiAction::ToggleAttr(Attribute::Italic)),
            Key::F8 => return Some(UiAction::ToggleAttr(Attribute::Underline)),
            Key::F9 => return Some(UiAction::ShowFontDialog),
            _ => {}
        }
    }

    // Ctrl / Cmd shortcuts.
    if accel && !alt {
        if key == Key::from_char(' ') {
            return Some(UiAction::InsertHardSpace);
        }
        if shift && matches!(key_ascii_lower(key), Some('-' | '_')) {
            return Some(UiAction::InsertSoftHyphen);
        }
        if matches!(key, Key::Enter | Key::KPEnter) {
            return Some(UiAction::InsertHardPage);
        }
        if key == Key::Home {
            return Some(UiAction::MoveDocStart(shift));
        }
        if key == Key::End {
            return Some(UiAction::MoveDocEnd(shift));
        }
        if key == Key::Left {
            return Some(UiAction::MoveWordLeft(shift));
        }
        if key == Key::Right {
            return Some(UiAction::MoveWordRight(shift));
        }
        if let Some(ch) = key_ascii_lower(key) {
            return match ch {
                'n' => Some(UiAction::NewDoc),
                'o' => Some(UiAction::OpenDoc),
                'w' => Some(UiAction::ShowWpCharsDialog),
                'p' => Some(UiAction::ShowPrintExportDialog),
                's' if shift => Some(UiAction::SaveDocAs),
                's' => Some(UiAction::SaveDoc),
                'q' => Some(UiAction::ExitApp),
                'z' if shift => Some(UiAction::Redo),
                'z' => Some(UiAction::Undo),
                'y' => Some(UiAction::Redo),
                'x' => Some(UiAction::Cut),
                'c' => Some(UiAction::Copy),
                'v' => Some(UiAction::RequestPaste),
                'a' => Some(UiAction::SelectAll),
                'f' => Some(UiAction::ShowFindReplaceDialog),
                'g' => Some(UiAction::ShowGoToDialog),
                'b' => Some(UiAction::ToggleAttr(Attribute::Bold)),
                'i' => Some(UiAction::ToggleAttr(Attribute::Italic)),
                'u' => Some(UiAction::ToggleAttr(Attribute::Underline)),
                _ => None,
            };
        }
        return None;
    }

    // Navigation & editing keys (no Ctrl/Alt/Meta).
    if !alt && !meta {
        return editing_key(key, shift, text, in_table);
    }

    None
}

fn key_ascii_lower(key: Key) -> Option<char> {
    let bits = key.bits();
    if (0..=127).contains(&bits) {
        Some((bits as u8 as char).to_ascii_lowercase())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn xwp8(key: Key, mods: Shortcut) -> String {
        translate_keydown(key, mods, "", KeyboardProfile::Xwp8, false)
            .map(|a| format!("{a:?}"))
            .unwrap_or_else(|| "-".into())
    }

    /// Each row is a key as pressed in live WP 8.1 for Linux and what happened there
    /// (docs/re/30-menu-inventory.md).
    #[test]
    fn the_default_keyboard_is_wp_81_for_linux() {
        let none = Shortcut::None;
        let shift = Shortcut::Shift;
        let ctrl = Shortcut::Ctrl;
        let alt = Shortcut::Alt;
        let sc = Shortcut::Shift | Shortcut::Ctrl;
        let ch = Key::from_char;
        let rows: &[(Key, Shortcut, &str)] = &[
            (Key::F6, ctrl, "ShowOtherCodesDialog"),
            (Key::Tab, ctrl, "InsertTabOrIndent"),
            (ch('z'), sc, "Undelete"),
            (ch('b'), sc, "InsertLastBullet"),
            (ch('h'), ctrl, "InsertOutlineItem { bullet: false }"),
            (ch('k'), ctrl, "-"),
            (Key::F1, none, "ShowHelpContents"),
            (Key::F2, none, "ShowFindReplaceDialog"),
            (Key::F3, none, "SaveDocAs"),
            (Key::F4, none, "OpenDoc"),
            (Key::F5, none, "ShowPrintExportDialog"),
            (Key::F6, none, "ToggleAttr(Bold)"),
            (Key::F7, none, "InsertTabAction(LeftIndent)"),
            (Key::F8, none, "ToggleSelectMode"),
            (Key::F9, none, "ShowFontDialog"),
            (Key::F10, none, "SaveDoc"),
            (Key::F11, none, "ShowInsertImageBoxDialog"),
            (Key::F12, none, "ShowCreateTableDialog"),
            (Key::F4, shift, "NewDoc"),
            (Key::F5, shift, "ToggleFullPageZoom"),
            (Key::F7, shift, "InsertTabAction(CenterOnMargins { dot_leader: false })"),
            (Key::F9, shift, "Tools(Merge(Start))"),
            (Key::F11, shift, "EditBox(None)"),
            (Key::F1, ctrl, "ShowSpellCheckerDialog"),
            (Key::F2, ctrl, "ShowFindReplaceDialog"),
            (Key::F4, ctrl, "CloseDoc"),
            (Key::F5, ctrl, "SetDraftView"),
            (Key::F7, ctrl, "InsertHangingIndent"),
            (Key::F8, ctrl, "ShowMarginsDialog"),
            (Key::F9, ctrl, "Tools(Generate)"),
            (Key::F10, ctrl, "ShowMacroRecordDialog"),
            (Key::F11, ctrl, "InsertGraphicsLine(false)"),
            (Key::F1, sc, "ShowThesaurusDialog"),
            (Key::F3, sc, "ToggleRevealCodes"),
            (Key::F4, sc, "ExitApp"),
            (Key::F5, sc, "SetPageDirectView"),
            (Key::F7, sc, "InsertTabAction(FlushRight { dot_leader: false })"),
            (Key::F8, sc, "ShowStylesDialog"),
            (Key::F9, sc, "ShowSortDialog"),
            (Key::F10, sc, "ShowMacroPlayDialog"),
            (Key::F11, sc, "ShowTextBoxDialog"),
            (Key::F1, alt, "ShowThesaurusDialog"),
            (Key::F3, alt, "ToggleRevealCodes"),
            (Key::F5, alt, "SetPageDirectView"),
            (Key::F7, alt, "InsertTabAction(FlushRight { dot_leader: false })"),
            (Key::F9, alt, "ShowSortDialog"),
            (Key::F1, alt | shift, "Tools(Grammatik)"),
            (Key::F3, alt | shift, "ToggleRulerBar"),
            (Key::F7, alt | shift, "InsertTabAction(DecimalTab { dot_leader: false })"),
            (ch('l'), ctrl, "InsertJustification(Left)"),
            (ch('r'), ctrl, "InsertJustification(Right)"),
            (ch('e'), ctrl, "InsertJustification(Center)"),
            (ch('j'), ctrl, "InsertJustification(Full)"),
            (ch('d'), ctrl, "InsertDateText"),
            (ch('p'), ctrl, "InsertNumber(PageNumber)"),
            (ch('q'), ctrl, "FindQuickMark"),
            (ch('q'), sc, "SetQuickMark"),
            (ch('s'), ctrl, "SaveDoc"),
            (ch('s'), sc, "SaveAll"),
            (ch('r'), sc, "Redo"),
            (ch('z'), ctrl, "Undo"),
            (ch('w'), ctrl, "ShowWpCharsDialog"),
            (ch('n'), ctrl, "NewDoc"),
            // Not bound in WP: it looks for a macro named after the key.
            (ch('o'), ctrl, "-"),
            (ch('y'), ctrl, "-"),
            (ch('p'), sc, "-"),
        ];
        for &(key, mods, want) in rows {
            assert_eq!(xwp8(key, mods), want, "{key:?} with {mods:?}");
        }
    }

    #[test]
    fn the_other_keyboards_keep_their_keys() {
        let old = |key, mods| {
            translate_keydown(key, mods, "", KeyboardProfile::WpWin8, false)
                .map(|a| format!("{a:?}"))
        };
        assert_eq!(old(Key::from_char('o'), Shortcut::Ctrl).as_deref(), Some("OpenDoc"));
        assert_eq!(old(Key::from_char('q'), Shortcut::Ctrl).as_deref(), Some("ExitApp"));
        assert_eq!(old(Key::F8, Shortcut::None).as_deref(), Some("ToggleAttr(Underline)"));
    }
}
