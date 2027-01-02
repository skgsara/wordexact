//! Stateful JSON line-protocol session for `wp-cli json` and differential replay.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use wp_core::layout::FontStyle;
use wp_core::merge_codes;
use wp_core::{
    compare_documents, condense_master_document_with, CondenseOptions, decode_wcm_source, encode_wcm_bytes,
    execute_macro, expand_master_document, export_pdf_with_options,
    export_postscript_with_options, remove_compare_markings, sha256_hex,
    AdvanceKind, Attribute, CaseMode, CenterPageMode, ColumnType, CompareGranularity,
    CompareOptions, CounterAction, CounterPacketDef, CrossRefKind, DefList, DefToa, DefToc, Document,
    DocumentSummary, ExportMetadata, ExportOptions, FindOptions, FontEmbedMode, FootnoteOptions,
    HeaderFooterKind, HeaderFooterOccurrence, HyperlinkDef, InlineNumberKind, Justification,
    LayoutOptions, MacroHost, MacroRecorder, NoteKind, OutlinePreset, PageNumberMethod,
    PageNumberPosition, PageSubset, Preferences, RawVariableFunction, RecordedAction,
    RemoveMarkingsMode, StyleKind, SummaryDate, TabAction, TabAlign, TabSetDef, TabStop,
    TableCellSpan, TocPageFormat, Token, WatermarkKind, Wpu, DEFAULT_MAX_MACRO_STEPS,
};
use wp_render::{PageRenderer, RasterMode, RenderConfig, ViewMode};

/// Tab stop descriptor accepted by `set_tab_set`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabStopArg {
    pub pos_wpu: u16,
    #[serde(default = "default_tab_align")]
    pub align: String,
    #[serde(default)]
    pub dot_leader: bool,
}

fn default_tab_align() -> String {
    "left".to_string()
}

fn default_span_one() -> u8 {
    1
}

/// Optional cell merge descriptor accepted by `insert_table`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableSpanArg {
    #[serde(default = "default_span_one")]
    pub col_span: u8,
    #[serde(default = "default_span_one")]
    pub row_span: u8,
    #[serde(default)]
    pub covered_from_above: bool,
}

impl Default for TableSpanArg {
    fn default() -> Self {
        Self {
            col_span: 1,
            row_span: 1,
            covered_from_above: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutlineFamilyAction {
    Hide,
    Show,
    Up,
    Down,
    BodyText,
    Levels,
}


/// JSON command protocol accepted by `wp-cli json` (one JSON object per line).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    NewDoc,
    OpenWpd {
        path: PathBuf,
    },
    SaveWpd {
        path: PathBuf,
    },
    /// Backwards-compatible raw text insertion (`'-'` encodes as ASCII `0x2D`).
    InsertText {
        text: String,
    },
    /// Simulate live WP 8.1 keyboard typing (`'-'` encodes as breakable hyphen `0x84`).
    TypeText {
        text: String,
    },
    InsertTab,
    InsertHardSpace,
    InsertHardPage,
    ToggleAttr {
        attr: Attribute,
    },
    ApplyAttrRange {
        attr: Attribute,
        start: usize,
        end: usize,
    },
    InsertMargin {
        side: String,
        inches: f64,
    },
    InsertJustification {
        mode: String,
    },
    InsertLineSpacing {
        spacing: f64,
    },
    InsertHeaderFooter {
        kind: String,
        occurrence: String,
        text: String,
    },
    DiscontinueHeaderFooter {
        kind: String,
    },
    InsertHeaderDistance {
        inches: f64,
    },
    InsertFooterDistance {
        inches: f64,
    },
    InsertPageNumberPosition {
        position: String,
    },
    InsertPageNumberMethod {
        method: String,
    },
    InsertNewPageNumber {
        value: u16,
    },
    InsertPageNumberFormat {
        format: String,
    },
    /// Set (`value`) or step (`change`: 1 or -1) the `page`, `secondary_page`, `chapter` or `volume`
    /// number, or set how one of the last three or `total_pages` is written (`method`).
    SetPartNumber {
        part: String,
        #[serde(default)]
        value: Option<u16>,
        #[serde(default)]
        change: Option<i32>,
        #[serde(default)]
        method: Option<String>,
    },
    /// Show one of these numbers in the text.
    InsertNumber {
        part: String,
    },
    InsertSuppress {
        mask: u8,
    },
    InsertPaperSize {
        #[serde(default)]
        width_in: Option<f64>,
        #[serde(default)]
        height_in: Option<f64>,
        #[serde(default)]
        width_wpu: Option<i32>,
        #[serde(default)]
        height_wpu: Option<i32>,
    },
    /// Highlight `[start, end)`, or the selection.
    Highlight {
        #[serde(default)]
        start: Option<usize>,
        #[serde(default)]
        end: Option<usize>,
        #[serde(default)]
        rgb: Option<[u8; 3]>,
        #[serde(default)]
        shade: Option<u8>,
    },
    /// Take highlighting from `[start, end)`, the selection, or the highlighted text at the cursor.
    RemoveHighlight {
        #[serde(default)]
        start: Option<usize>,
        #[serde(default)]
        end: Option<usize>,
    },
    InsertTextColor {
        r: u8,
        g: u8,
        b: u8,
    },
    InsertFontFace {
        family: String,
        #[serde(default)]
        size_pt: Option<f64>,
    },
    InsertFontSize {
        size_pt: f64,
    },
    InsertTable {
        cols: usize,
        rows: usize,
        #[serde(default)]
        col_widths_wpu: Option<Vec<i32>>,
        #[serde(default)]
        cells: Vec<String>,
        #[serde(default)]
        cell_tokens: Option<Vec<Vec<serde_json::Value>>>,
        #[serde(default)]
        spans: Option<Vec<TableSpanArg>>,
    },
    InsertColumnsDefine {
        col_type: String,
        num_cols: u8,
        #[serde(default)]
        gutter_inches: Option<f64>,
        #[serde(default)]
        custom_widths_wpu: Option<Vec<i32>>,
        #[serde(default)]
        row_spacing: Option<f64>,
    },
    InsertColumnBreak,
    InsertColumnsOff,
    CreateStyle {
        name: String,
        kind: String,
        #[serde(default)]
        attrs: Vec<Attribute>,
        #[serde(default)]
        justification: Option<String>,
        #[serde(default)]
        center_on_margins: bool,
    },
    ApplyStyle {
        #[serde(default)]
        pid: Option<u16>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        heading_level: Option<u8>,
        #[serde(default)]
        start: Option<usize>,
        #[serde(default)]
        end: Option<usize>,
    },
    UpdateStyle {
        pid: u16,
        #[serde(default)]
        attrs: Vec<Attribute>,
        #[serde(default)]
        justification: Option<String>,
    },
    MoveCursor {
        direction: String,
        #[serde(default)]
        extend: bool,
    },
    SetCursor {
        pos: usize,
    },
    SetSelection {
        anchor: usize,
        cursor: usize,
    },
    ClearSelection,
    DeleteBackward,
    DeleteForward,
    PressKey {
        key: String,
    },
    ToggleRevealCodes,
    SetRenderConfig {
        #[serde(default)]
        width: Option<u32>,
        #[serde(default)]
        height: Option<u32>,
        #[serde(default)]
        dpi: Option<u32>,
        #[serde(default)]
        show_reveal_codes: Option<bool>,
        #[serde(default)]
        reveal_codes_ratio: Option<f32>,
        #[serde(default)]
        show_margin_guides: Option<bool>,
        #[serde(default)]
        show_comments: Option<bool>,
        #[serde(default)]
        show_cursor: Option<bool>,
        #[serde(default)]
        fit_page: Option<bool>,
        #[serde(default)]
        view_mode: Option<String>,
        #[serde(default)]
        raster_mode: Option<String>,
        #[serde(default)]
        page_origin_x: Option<Option<i32>>,
        #[serde(default)]
        page_origin_y: Option<Option<i32>>,
        #[serde(default)]
        page: Option<Option<usize>>,
        #[serde(default)]
        scroll_x: Option<i32>,
        #[serde(default)]
        scroll_y: Option<i32>,
        #[serde(default)]
        enable_kerning: Option<bool>,
    },
    RenderPng {
        out: PathBuf,
        #[serde(default)]
        reveal_codes: Option<bool>,
        #[serde(default)]
        width: Option<u32>,
        #[serde(default)]
        height: Option<u32>,
        #[serde(default)]
        dpi: Option<u32>,
        #[serde(default)]
        show_cursor: Option<bool>,
        #[serde(default)]
        page_origin_x: Option<Option<i32>>,
        #[serde(default)]
        page_origin_y: Option<Option<i32>>,
        #[serde(default)]
        page: Option<usize>,
        #[serde(default)]
        reveal_codes_ratio: Option<f32>,
    },
    ExportPs {
        out: PathBuf,
        #[serde(default)]
        embed_fonts: bool,
        #[serde(default)]
        pages: Option<String>,
        #[serde(default)]
        reverse: bool,
        /// Two pages beside each other on a sheet, in the order for folding.
        #[serde(default)]
        booklet: bool,
        /// Pages by the numbers they carry, as in Print > Multiple Pages.
        #[serde(default)]
        range: Option<wp_core::PrintRange>,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        author: Option<String>,
    },
    ExportPdf {
        out: PathBuf,
        #[serde(default)]
        embed_fonts: bool,
        #[serde(default)]
        pages: Option<String>,
        #[serde(default)]
        reverse: bool,
        /// Two pages beside each other on a sheet, in the order for folding.
        #[serde(default)]
        booklet: bool,
        /// Pages by the numbers they carry, as in Print > Multiple Pages.
        #[serde(default)]
        range: Option<wp_core::PrintRange>,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        author: Option<String>,
    },
    RecordMacroStart,
    RecordMacroPause,
    RecordMacroStop {
        #[serde(default)]
        out_wcm: Option<PathBuf>,
    },
    PlayMacro {
        #[serde(default)]
        path: Option<PathBuf>,
        #[serde(default)]
        source: Option<String>,
        /// Answers for the dialogs the macro shows, in their order.
        #[serde(default)]
        answers: Vec<wp_core::macro_dialogs::DialogAnswer>,
    },
    FindReplace {
        find: String,
        #[serde(default)]
        replace: Option<String>,
        #[serde(default)]
        replace_all: bool,
        #[serde(default)]
        case_sensitive: bool,
        #[serde(default)]
        whole_word: bool,
        #[serde(default)]
        backward: bool,
        #[serde(default)]
        wrap: bool,
    },
    ConvertCase {
        mode: String,
        #[serde(default)]
        start: Option<usize>,
        #[serde(default)]
        end: Option<usize>,
    },
    SetDocumentSummary {
        #[serde(default)]
        descriptive_name: Option<String>,
        #[serde(default)]
        descriptive_type: Option<String>,
        #[serde(default)]
        creation_date: Option<SummaryDate>,
        #[serde(default)]
        revision_date: Option<SummaryDate>,
        #[serde(default)]
        author: Option<String>,
        #[serde(default)]
        typist: Option<String>,
        #[serde(default)]
        subject: Option<String>,
        #[serde(default)]
        account: Option<String>,
        #[serde(default)]
        keywords: Option<String>,
        #[serde(default)]
        abstract_text: Option<String>,
    },
    GetDocumentSummary,
    SetPreferences {
        prefs: Preferences,
    },
    GetPreferences,
    SavePreferences {
        path: PathBuf,
    },
    LoadPreferences {
        path: PathBuf,
    },
    SetTabSet {
        #[serde(default)]
        relative: bool,
        #[serde(default)]
        origin_wpu: u16,
        #[serde(default)]
        stops: Vec<TabStopArg>,
        #[serde(default)]
        repeat_every_wpu: Option<u16>,
    },
    InsertTabAction {
        action: String,
    },
    InsertHangingIndent,
    SetDecimalAlignChar {
        ch: String,
    },
    SetDotLeader {
        ch: String,
        #[serde(default)]
        spaces: u8,
    },
    SetHyphenation {
        enabled: bool,
    },
    SetHzone {
        #[serde(default)]
        left_pct: Option<u8>,
        #[serde(default)]
        right_pct: Option<u8>,
    },
    InsertSoftHyphen,
    InsertHardHyphen,
    InsertHyphenationSoftReturn,
    InsertCancelHyphenation,
    SetWidowOrphan {
        enabled: bool,
    },
    InsertCondEop {
        lines: u8,
    },
    SetBlockProtect {
        on: bool,
    },
    SetCenterPage {
        mode: String,
    },
    InsertAdvance {
        kind: String,
        amount_wpu: i32,
    },
    /// Format > Typesetting > Overstrike: the characters printed over each other.
    InsertOverstrike {
        #[serde(alias = "text")]
        chars: String,
    },
    InsertDelayCodes {
        pages: u16,
        #[serde(default)]
        margin_left_wpu: Option<i32>,
        #[serde(default)]
        margin_right_wpu: Option<i32>,
        #[serde(default)]
        justification: Option<String>,
        #[serde(default)]
        center_page: Option<String>,
        #[serde(default)]
        hyphenation: Option<bool>,
        #[serde(default)]
        text: Option<String>,
    },
    InsertWpChar {
        set: u8,
        char_num: u8,
    },
    // Phase 9 M2: Notes, Watermarks, Comments, Bookmarks, Hyperlinks, Outlines/Counters, Generated Lists, Master/Subdocs, Compare.
    InsertFootnote {
        text: String,
    },
    InsertEndnote {
        text: String,
    },
    EditNoteSubdoc {
        pid: u16,
        text: String,
    },
    /// Text of the header, footer, watermark, note, comment or box whose code is at `token_index`.
    GetPartText {
        token_index: usize,
    },
    SetPartText {
        token_index: usize,
        text: String,
    },
    /// The chart in a box, WP's or ours.
    GetChart {
        token_index: usize,
    },
    /// Put a chart in the place of the one in a box.
    SetChart {
        token_index: usize,
        chart: wp_core::ChartSpec,
    },
    /// Format > Monospaced or Custom HTML in a page of the Web, for what is typed next.
    SetWebStyle {
        #[serde(default)]
        custom_html: bool,
    },
    /// Title, base address and background of a page of the Web.
    SetWebPageProperties {
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        base: String,
        #[serde(default)]
        background: Option<[u8; 3]>,
    },
    /// Table > SpeedFormat: one of WP's 40 looks by its place in the list.
    SpeedFormat {
        look: usize,
        #[serde(default)]
        clear: bool,
    },
    /// QuickSum: the sum of the numbers above the cell, or to its left.
    QuickSum,
    /// Hide, show or move the family of the outline item at the cursor. `levels` is for `action` `levels`.
    OutlineFamily {
        action: OutlineFamilyAction,
        #[serde(default)]
        levels: u8,
    },
    /// The drawing in a box as shapes.
    GetDrawing {
        token_index: usize,
    },
    SetDrawing {
        token_index: usize,
        drawing: wp_core::VectorScene,
    },
    /// Move and resize the graphics box at `token_index`; offsets are from where it is aligned.
    ChangeBox {
        token_index: usize,
        #[serde(default)]
        x_offset_wpu: Option<i16>,
        #[serde(default)]
        y_offset_wpu: Option<i16>,
        #[serde(default)]
        width_wpu: Option<u16>,
        #[serde(default)]
        height_wpu: Option<u16>,
        #[serde(default)]
        caption: Option<String>,
    },
    InsertEndnotePlacement {
        #[serde(default)]
        restart_numbering: bool,
    },
    SetNoteNumber {
        kind: String,
        value: u16,
    },
    SetNoteMethod {
        kind: String,
        /// `characters` takes the characters in `characters` in turn.
        method: String,
        #[serde(default)]
        characters: String,
    },
    SetFootnoteOptions {
        #[serde(default)]
        restart_each_page: bool,
        #[serde(default = "default_fn_sep")]
        separator_width_wpu: i32,
        #[serde(default = "default_fn_gap")]
        space_between_notes_wpu: i32,
    },
    InsertWatermark {
        kind: String,
        occurrence: String,
        text: String,
        #[serde(default)]
        shading_pct: Option<u8>,
    },
    DiscontinueWatermark {
        kind: String,
    },
    InsertComment {
        text: String,
    },
    EditComment {
        pid: u16,
        text: String,
    },
    ConvertCommentToText {
        token_index: usize,
    },
    InsertBookmark {
        name: String,
    },
    InsertSelectedBookmark {
        name: String,
        start: usize,
        end: usize,
    },
    SetQuickmark,
    GotoBookmark {
        name: String,
    },
    FindQuickmark,
    DeleteBookmark {
        name: String,
    },
    InsertHyperlink {
        #[serde(default)]
        target: String,
        #[serde(default)]
        bookmark: String,
        #[serde(default)]
        label: String,
        #[serde(default)]
        start: Option<usize>,
        #[serde(default)]
        end: Option<usize>,
    },
    RemoveHyperlink {
        #[serde(default)]
        pos: Option<usize>,
    },
    InsertOutlineDefine {
        preset: String,
        #[serde(default)]
        style_name: Option<String>,
    },
    InsertOutlineItem {
        level: u8,
        #[serde(default)]
        is_bullet: bool,
        #[serde(default)]
        marker: String,
    },
    InsertBulletItem {
        level: u8,
    },
    PromoteOutline,
    DemoteOutline,
    DefineCounter {
        name: String,
        levels: u8,
        #[serde(default)]
        method: Option<String>,
        #[serde(default)]
        initial: Option<Vec<u32>>,
    },
    InsertCounterOp {
        name: String,
        level: u8,
        action: String,
        #[serde(default)]
        value: Option<u32>,
    },
    MarkToc {
        level: u8,
        start: usize,
        end: usize,
    },
    MarkList {
        name: String,
        start: usize,
        end: usize,
    },
    InsertDefList {
        name: String,
        #[serde(default)]
        format: Option<String>,
    },
    InsertIndexMark {
        heading: String,
        #[serde(default)]
        subheading: String,
    },
    InsertToaFull {
        section: ToaSection,
        short_form: String,
        full_text: String,
    },
    InsertToaShort {
        short_form: String,
    },
    InsertCrossRefTarget {
        name: String,
    },
    InsertCrossRef {
        kind: String,
        #[serde(default)]
        counter_name: Option<String>,
        target: String,
    },
    InsertDefToc {
        #[serde(default = "default_toc_levels")]
        num_levels: u8,
        #[serde(default)]
        format: Option<String>,
        #[serde(default)]
        wrap_last_level: bool,
    },
    InsertDefIndex {
        #[serde(default)]
        format: Option<String>,
    },
    InsertDefToa {
        section: ToaSection,
        #[serde(default)]
        format: Option<String>,
        #[serde(default = "default_true")]
        underlining_allowed: bool,
        #[serde(default = "default_true")]
        combine: bool,
    },
    /// Write all lists, tables and references. `links`: the page numbers become links; `save_subdocuments`:
    /// subdocuments stay expanded.
    Generate {
        #[serde(default)]
        save_subdocuments: bool,
        #[serde(default)]
        links: bool,
    },
    InsertSubdocLink {
        path: String,
    },
    ExpandMaster {
        #[serde(default)]
        base_dir: Option<PathBuf>,
    },
    CondenseMaster {
        #[serde(default)]
        base_dir: Option<PathBuf>,
        #[serde(default)]
        save_subdocs: bool,
        /// Also replace files that were changed by something else since they were expanded.
        #[serde(default)]
        overwrite_changed: bool,
        /// Without `save_subdocs`: give up text that is not in the files.
        #[serde(default)]
        discard_unsaved: bool,
    },
    CompareWith {
        original: PathBuf,
        #[serde(default)]
        granularity: Option<String>,
        #[serde(default)]
        mark_moved_text: bool,
    },
    RemoveCompareMarkings {
        #[serde(default)]
        mode: Option<String>,
    },
    // Phase 9 M3: Graphics Boxes, Vector Scenes, Charts, Equations, Table Pro & Floating Cells.
    InsertImageBox {
        #[serde(default)]
        path: Option<PathBuf>,
        #[serde(default)]
        bytes_hex: Option<String>,
        #[serde(default)]
        synthetic: Option<String>,
        #[serde(default)]
        def: wp_core::GraphicsBoxDef,
        #[serde(default)]
        caption: Option<String>,
    },
    InsertTextBox {
        text: String,
        #[serde(default)]
        def: wp_core::GraphicsBoxDef,
        #[serde(default)]
        caption: Option<String>,
    },
    InsertVectorBox {
        scene: wp_core::VectorScene,
        #[serde(default)]
        def: wp_core::GraphicsBoxDef,
        #[serde(default)]
        caption: Option<String>,
    },
    InsertChartBox {
        chart: wp_core::ChartSpec,
        #[serde(default)]
        def: wp_core::GraphicsBoxDef,
        #[serde(default)]
        caption: Option<String>,
    },
    InsertEquationBox {
        source: String,
        #[serde(default)]
        def: wp_core::GraphicsBoxDef,
        #[serde(default)]
        inline: bool,
        #[serde(default)]
        caption: Option<String>,
    },
    /// A horizontal or vertical graphics line. Without a position it goes from margin to margin,
    /// horizontal lines on the baseline of the text line and vertical lines at the left margin.
    InsertGraphicsLine {
        #[serde(default)]
        vertical: bool,
        #[serde(default)]
        x_wpu: Option<i16>,
        #[serde(default)]
        y_wpu: Option<i16>,
        #[serde(default)]
        length_wpu: Option<u16>,
        #[serde(default)]
        thickness_wpu: Option<u16>,
        #[serde(default)]
        rgb: [u8; 3],
    },
    TableMoveCell {
        dir: String,
        #[serde(default)]
        auto_append_row: bool,
    },
    TableInsertRow {
        #[serde(default)]
        above: bool,
    },
    TableDeleteRow,
    TableInsertCol {
        #[serde(default)]
        left: bool,
    },
    TableDeleteCol,
    TableMergeCells {
        r0: usize,
        c0: usize,
        r1: usize,
        c1: usize,
    },
    TableSplitCell {
        #[serde(default = "default_split_cols")]
        split_cols: usize,
        #[serde(default = "default_split_rows")]
        split_rows: usize,
    },
    TableSetProMeta {
        meta: wp_core::TableProMeta,
    },
    TableSetRowHeader {
        is_header: bool,
    },
    /// Name, position, default line, border and fill of the cursor's table.
    TableSetFormat {
        format: wp_core::TableFormat,
    },
    /// Height, margins, header and page break attributes of a row.
    TableSetRowFormat {
        #[serde(default)]
        row: Option<usize>,
        format: wp_core::RowFormat,
    },
    /// Width, margins, alignment, attributes and number type of a column.
    TableSetColumnFormat {
        #[serde(default)]
        col: Option<usize>,
        format: wp_core::ColumnFormat,
    },
    /// Formats of the cursor's row, column and cell.
    TableGetFormat,
    TableSetCellStyle {
        #[serde(default)]
        row: Option<usize>,
        #[serde(default)]
        col: Option<usize>,
        style: wp_core::TableCellStyle,
    },
    TableSetCellFormula {
        #[serde(default)]
        row: Option<usize>,
        #[serde(default)]
        col: Option<usize>,
        formula: String,
        #[serde(default)]
        num_format: wp_core::CellNumberFormat,
    },
    InsertFloatingCell {
        name: String,
        formula: String,
        #[serde(default)]
        num_format: wp_core::CellNumberFormat,
    },
    RecalculateTables,
    // ---- Phase 9 M4: Proofing, QuickCorrect, Thesaurus, Merge, Envelopes, Labels, Sort, Converters, Print ----
    SpellCheck,
    SpellReplace {
        start: usize,
        end: usize,
        replacement: String,
    },
    SpellAddWord {
        word: String,
    },
    SpellLoadDict {
        dic_path: PathBuf,
        #[serde(default)]
        aff_path: Option<PathBuf>,
    },
    SetSpellAsYouGo {
        enabled: bool,
    },
    QuickCorrectAdd {
        from: String,
        to: String,
    },
    QuickCorrectApply,
    SetQuickCorrect {
        enabled: bool,
    },
    ThesaurusLookup {
        word: String,
    },
    InsertMergeField {
        name: String,
    },
    /// `kind`: `form`, `data` (text), `table_data` or `none`; `data_file`: the file merged with a form.
    SetMergeFile {
        kind: String,
        #[serde(default)]
        data_file: Option<String>,
    },
    InsertMergeEndField,
    InsertMergeEndRecord,
    InsertMergeFieldNames {
        names: Vec<String>,
    },
    InsertMergeCode {
        kind: String,
        #[serde(default)]
        arg: String,
    },
    ExecuteMailMerge {
        data_path: PathBuf,
        #[serde(default)]
        out_path: Option<PathBuf>,
        #[serde(default)]
        fixed_date: Option<String>,
        #[serde(default)]
        keep_blank_lines: bool,
        #[serde(default)]
        delimiter: Option<String>,
        /// What WP's Select Records chooses: `range`, `marked`, `fields`, `conditions`.
        #[serde(default)]
        selection: Option<wp_core::merge_select::RecordSelection>,
        #[serde(default)]
        copies: Option<usize>,
        /// `false` writes all records after one another without page breaks.
        #[serde(default)]
        separate_pages: Option<bool>,
        /// Play the macros of the form; they are looked for in this folder.
        #[serde(default)]
        macro_folder: Option<PathBuf>,
    },
    CreateEnvelope {
        #[serde(default)]
        size: Option<String>,
        #[serde(default)]
        return_address: String,
        #[serde(default)]
        mailing_address: String,
        #[serde(default = "default_true")]
        include_postnet: bool,
        #[serde(default)]
        append: bool,
    },
    /// Insert an automatic date (WP's Date Code).
    InsertDateCode,
    /// Set the date format from the cursor on, such as `[Month] [Day], [Year(4)]`.
    InsertDateFormat {
        format: String,
    },
    /// Bring automatic dates up to date, as WP does when it opens a document.
    RefreshDates,
    /// Give every paragraph the codes of its style as the style is now, as WP does on opening.
    RefreshStyles,
    /// Put labels on the pages from the current one; no preset ends them. With `file`, `preset` is
    /// the name of a label in that label file (`.lab`) of WP 8.1.
    InsertLabels {
        #[serde(default)]
        preset: Option<String>,
        #[serde(default)]
        file: Option<PathBuf>,
    },
    /// Names of the labels in a label file of WP 8.1.
    ListLabelFile {
        path: PathBuf,
    },
    /// Divide the pages from the current one; 1 by 1 ends it.
    SubdividePage {
        columns: u8,
        rows: u8,
    },
    CreateLabels {
        #[serde(default)]
        preset: Option<String>,
        entries: Vec<String>,
    },
    SortDocument {
        #[serde(default)]
        record_type: Option<String>,
        #[serde(default)]
        key_type: Option<String>,
        #[serde(default)]
        order: Option<String>,
        #[serde(default = "default_one_usize")]
        field: usize,
        #[serde(default = "default_one_usize")]
        word: usize,
        #[serde(default)]
        case_sensitive: bool,
    },
    ImportFile {
        path: PathBuf,
        #[serde(default)]
        format: Option<String>,
        #[serde(default)]
        password: Option<String>,
    },
    ExportFile {
        path: PathBuf,
        #[serde(default)]
        format: Option<String>,
        #[serde(default)]
        password: Option<String>,
    },
    PrintDocument {
        #[serde(default)]
        printer: Option<String>,
        #[serde(default = "default_one_u16")]
        copies: u16,
        #[serde(default)]
        dry_run: bool,
        #[serde(default)]
        spool_file: Option<PathBuf>,
        #[serde(default)]
        format: Option<String>,
    },
    ListPrinters,
    DumpRevealCodes,
    DumpLayout,
    GetState,
    /// Commands of the Format menu, read by [`Command::parse`].
    #[serde(skip)]
    Format(crate::format_commands::FormatCommand),
    /// Commands of the File menu and of linked spreadsheets.
    #[serde(skip)]
    File(crate::file_commands::FileCommand),
    /// Commands of the Tools menu, read by [`Command::parse`].
    #[serde(skip)]
    Tools(crate::tools_commands::ToolsCommand),
    /// Commands for cells, rectangles and tabular columns, read by [`Command::parse`].
    #[serde(skip)]
    Edit(crate::edit_commands::EditCommand),
    /// Commands for graphics, read by [`Command::parse`].
    #[serde(skip)]
    Graphics(crate::graphics_commands::GraphicsCommand),
}

impl Command {
    /// Read one line of JSON. The error is that of the command the line names.
    pub fn parse(json: &str) -> Result<Self, serde_json::Error> {
        fn other<T: serde::de::DeserializeOwned>(json: &str) -> Option<Result<T, serde_json::Error>> {
            let read = serde_json::from_str(json);
            (!matches!(&read, Err(e) if e.to_string().starts_with("unknown variant"))).then_some(read)
        }
        serde_json::from_str(json).or_else(|err| {
            if let Some(command) = other(json) {
                return command.map(Self::Format);
            }
            if let Some(command) = other(json) {
                return command.map(Self::File);
            }
            if let Some(command) = other(json) {
                return command.map(Self::Edit);
            }
            if let Some(command) = other(json) {
                return command.map(Self::Graphics);
            }
            other(json).map_or(Err(err), |command| command.map(Self::Tools))
        })
    }
}

fn default_one_usize() -> usize {
    1
}
fn default_one_u16() -> u16 {
    1
}
fn default_split_cols() -> usize {
    2
}
fn default_split_rows() -> usize {
    1
}

fn default_fn_sep() -> i32 {
    2400
}
fn default_fn_gap() -> i32 {
    100
}
fn default_toc_levels() -> u8 {
    3
}
fn default_true() -> bool {
    true
}

struct SessionMacroHost<'a> {
    doc: &'a mut Document,
    selection_anchor: &'a mut Option<usize>,
    show_reveal_codes: &'a mut bool,
    show_spell_as_you_go: &'a mut bool,
    spell_dict: &'a mut wp_core::SpellDictionary,
    quick_correct: &'a mut wp_core::QuickCorrectEngine,
    thesaurus: &'a wp_core::Thesaurus,
    fixed_date: Option<&'a str>,
    prefs: &'a Preferences,
    doc_path: &'a mut Option<String>,
    doc_password: &'a mut Option<String>,
    clipboard: &'a mut String,
    messages: &'a mut Vec<String>,
    layout: wp_core::MacroLayout<'a>,
    answers: std::collections::VecDeque<wp_core::macro_dialogs::DialogAnswer>,
}

impl MacroHost for SessionMacroHost<'_> {
    fn show_dialog(&mut self, dialog: &mut wp_core::macro_dialogs::MacroDialog) -> Option<String> {
        self.answers.pop_front().map(|answer| dialog.apply(&answer))
    }
    fn get_string(&mut self, _prompt: &str, _title: &str) -> Option<String> {
        self.answers.pop_front().map(|answer| answer.button)
    }
    fn laid_out(&self) -> Option<std::sync::Arc<wp_core::DocumentLayout>> {
        Some(self.layout.of(self.doc))
    }
    fn laid_out_for_print(&self) -> Option<wp_core::DocumentLayout> {
        Some(self.layout.printed(self.doc))
    }
    fn document(&self) -> &Document {
        self.doc
    }
    fn document_mut(&mut self) -> &mut Document {
        self.doc
    }
    fn selection_anchor(&self) -> Option<usize> {
        *self.selection_anchor
    }
    fn set_selection_anchor(&mut self, anchor: Option<usize>) {
        *self.selection_anchor = anchor;
    }
    fn show_reveal_codes(&self) -> bool {
        *self.show_reveal_codes
    }
    fn set_show_reveal_codes(&mut self, show: bool) {
        *self.show_reveal_codes = show;
    }
    fn preferences(&self) -> &Preferences {
        self.prefs
    }
    fn doc_path(&self) -> Option<&str> {
        self.doc_path.as_deref()
    }
    fn set_doc_path(&mut self, path: Option<String>) {
        *self.doc_path = path;
    }
    fn set_doc_password(&mut self, password: Option<String>) {
        *self.doc_password = password;
    }
    fn doc_password(&self) -> Option<&str> {
        self.doc_password.as_deref()
    }
    fn clipboard_get(&self) -> String {
        self.clipboard.clone()
    }
    fn clipboard_set(&mut self, text: &str) {
        *self.clipboard = text.to_string();
    }
    fn log_message(&mut self, msg: &str) {
        self.messages.push(msg.to_string());
    }
    fn spell_dictionary_mut(&mut self) -> Option<&mut wp_core::SpellDictionary> {
        Some(self.spell_dict)
    }
    fn quick_correct_mut(&mut self) -> Option<&mut wp_core::QuickCorrectEngine> {
        Some(self.quick_correct)
    }
    fn thesaurus(&self) -> Option<&wp_core::Thesaurus> {
        Some(self.thesaurus)
    }
    fn show_spell_as_you_go(&self) -> bool {
        *self.show_spell_as_you_go
    }
    fn set_spell_as_you_go(&mut self, on: bool) {
        *self.show_spell_as_you_go = on;
    }
    fn fixed_date(&self) -> Option<&str> {
        self.fixed_date
    }
}

/// Stateful headless editing/rendering/export session driven by `Command`s.
pub struct JsonSession {
    pub doc: Document,
    pub selection_anchor: Option<usize>,
    pub preferred_x_wpu: Option<i32>,
    pub config: RenderConfig,
    pub renderer: PageRenderer,
    pub preferences: Preferences,
    pub macro_recorder: MacroRecorder,
    pub clipboard: String,
    /// Cells or parts of lines, if the last cut or copy took those.
    pub block_clip: Option<crate::edit_commands::BlockClip>,
    pub macro_messages: Vec<String>,
    pub doc_path: Option<String>,
    /// Password of the file at `doc_path`, so that a macro's `FileSave` keeps it.
    pub doc_password: Option<String>,
    pub quick_correct: wp_core::QuickCorrectEngine,
    pub thesaurus: wp_core::Thesaurus,
    pub fixed_date: Option<String>,
}

impl JsonSession {
    pub fn new(config: RenderConfig, renderer: PageRenderer) -> Self {
        let mut quick_correct = wp_core::QuickCorrectEngine::new();
        // Disabled by default in headless JSON sessions so pre-M4 replay scripts stay verbatim.
        quick_correct.options.enabled = false;
        Self {
            doc: Document::new(),
            selection_anchor: None,
            preferred_x_wpu: None,
            config,
            renderer,
            preferences: Preferences::default(),
            macro_recorder: MacroRecorder::new(),
            clipboard: String::new(),
            block_clip: None,
            macro_messages: Vec::new(),
            doc_path: None,
            doc_password: None,
            quick_correct,
            thesaurus: wp_core::Thesaurus::new(),
            fixed_date: None,
        }
    }

    pub fn normalized_selection(&self) -> Option<(usize, usize)> {
        let anchor = self.selection_anchor?;
        let cursor = self.doc.cursor();
        if anchor == cursor {
            None
        } else {
            Some((anchor.min(cursor), anchor.max(cursor)))
        }
    }

    fn range_or_selection(&self, start: Option<usize>, end: Option<usize>) -> Option<(usize, usize)> {
        start.zip(end).or_else(|| self.normalized_selection())
    }

    fn delete_active_selection(&mut self) -> Option<usize> {
        let (lo, hi) = self.normalized_selection()?;
        let removed = self.doc.delete_range(lo, hi);
        self.selection_anchor = None;
        self.preferred_x_wpu = None;
        Some(removed.len())
    }

    fn sync_render_selection(&mut self) {
        self.config.selection = self.normalized_selection();
        self.config.selection_shape = wp_core::SelectShape::Text;
    }

    fn ensure_parent_dir(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        Ok(())
    }

    fn parse_justification(mode: &str) -> Result<Justification, Box<dyn std::error::Error>> {
        match mode.to_ascii_lowercase().as_str() {
            "left" => Ok(Justification::Left),
            "full" => Ok(Justification::Full),
            "center" | "centre" => Ok(Justification::Center),
            "right" => Ok(Justification::Right),
            "all" => Ok(Justification::All),
            other => Err(format!("unknown justification mode '{other}'").into()),
        }
    }

    fn parse_hf_kind(kind: &str) -> Result<HeaderFooterKind, Box<dyn std::error::Error>> {
        match kind.to_ascii_lowercase().as_str() {
            "header_a" | "headera" => Ok(HeaderFooterKind::HeaderA),
            "header_b" | "headerb" => Ok(HeaderFooterKind::HeaderB),
            "footer_a" | "footera" => Ok(HeaderFooterKind::FooterA),
            "footer_b" | "footerb" => Ok(HeaderFooterKind::FooterB),
            other => Err(format!("unknown header/footer kind '{other}'").into()),
        }
    }

    fn parse_hf_occ(occ: &str) -> Result<HeaderFooterOccurrence, Box<dyn std::error::Error>> {
        match occ.to_ascii_lowercase().as_str() {
            "every" | "all" => Ok(HeaderFooterOccurrence::Every),
            "odd" => Ok(HeaderFooterOccurrence::Odd),
            "even" => Ok(HeaderFooterOccurrence::Even),
            "discontinue" | "off" => Ok(HeaderFooterOccurrence::Discontinue),
            other => Err(format!("unknown header/footer occurrence '{other}'").into()),
        }
    }

    fn parse_pn_pos(pos: &str) -> Result<PageNumberPosition, Box<dyn std::error::Error>> {
        match pos.to_ascii_lowercase().as_str() {
            "none" | "no_page_numbers" => Ok(PageNumberPosition::None),
            "top_left" => Ok(PageNumberPosition::TopLeft),
            "top_center" => Ok(PageNumberPosition::TopCenter),
            "top_right" => Ok(PageNumberPosition::TopRight),
            "alternating_top" | "alt_top" => Ok(PageNumberPosition::AlternatingTop),
            "bottom_left" => Ok(PageNumberPosition::BottomLeft),
            "bottom_center" => Ok(PageNumberPosition::BottomCenter),
            "bottom_right" => Ok(PageNumberPosition::BottomRight),
            "alternating_bottom" | "alt_bottom" => Ok(PageNumberPosition::AlternatingBottom),
            other => Err(format!("unknown page number position '{other}'").into()),
        }
    }

    fn parse_pn_method(method: &str) -> Result<PageNumberMethod, Box<dyn std::error::Error>> {
        match method.to_ascii_lowercase().as_str() {
            "arabic" | "1,2,3" => Ok(PageNumberMethod::Arabic),
            "lower_alpha" | "alpha_lower" => Ok(PageNumberMethod::LowerAlpha),
            "upper_alpha" | "alpha_upper" => Ok(PageNumberMethod::UpperAlpha),
            "lower_roman" | "roman_lower" => Ok(PageNumberMethod::LowerRoman),
            "upper_roman" | "roman_upper" => Ok(PageNumberMethod::UpperRoman),
            other => Err(format!("unknown page number method '{other}'").into()),
        }
    }

    /// The Tab key outside a table: a tab or an indent, depending on the line.
    fn press_tab_key(&mut self) {
        let layout = self.renderer.layout_document(&self.doc, self.config.enable_kerning);
        self.doc.press_tab_key(wp_core::TabKeyPlace::of(&self.doc, &layout));
    }

    fn insert_typed_text(&mut self, text: &str) {
        self.delete_active_selection();
        let quick = self.quick_correct.options.enabled.then(|| self.quick_correct.clone());
        for ch in text.chars() {
            match ch {
                '\n' => {
                    if let Some(q) = &quick {
                        q.before_return(&mut self.doc);
                    }
                    self.doc.insert_token(Token::HardReturn);
                }
                '\t' if quick.as_ref().is_some_and(|q| q.before_tab(&mut self.doc)) => {}
                '\t' => {
                    if let Some(q) = &quick {
                        q.apply_to_word_before(&mut self.doc);
                    }
                    self.press_tab_key();
                }
                // Live WP 8.1 keyboard '-' emits breakable hyphen 0x84, not ASCII 0x2D.
                '-' => self.doc.insert_token(Token::RawSingleByte(0x84)),
                other => self.doc.insert_token(Token::Char(other)),
            }
            if let Some(q) = quick.as_ref().filter(|_| !matches!(ch, '\n' | '\t')) {
                q.after_typing(&mut self.doc, ch);
            }
        }
        self.preferred_x_wpu = None;
    }

    fn move_cursor(
        &mut self,
        direction: &str,
        extend: bool,
    ) -> Result<bool, Box<dyn std::error::Error>> {
        let before = self.doc.cursor();
        let min = self.doc.min_cursor();

        // Collapse active selection cleanly when moving left/right without Shift?
        // In WordPerfect, non-Shift navigation simply clears selection and moves.
        let moved = match direction {
            "left" => {
                self.preferred_x_wpu = None;
                self.doc.move_cursor_left()
            }
            "right" => {
                self.preferred_x_wpu = None;
                self.doc.move_cursor_right()
            }
            "home" => {
                self.preferred_x_wpu = None;
                let dl = self
                    .renderer
                    .layout_document(&self.doc, self.config.enable_kerning);
                let (line_start, _) = dl.visual_line_bounds(before, min);
                self.doc.set_cursor(line_start);
                self.doc.cursor() != before
            }
            "end" => {
                self.preferred_x_wpu = None;
                let dl = self
                    .renderer
                    .layout_document(&self.doc, self.config.enable_kerning);
                let (_, line_end) = dl.visual_line_bounds(before, min);
                self.doc.set_cursor(line_end);
                self.doc.cursor() != before
            }
            "doc_start" => {
                self.preferred_x_wpu = None;
                self.doc.move_cursor_doc_start();
                self.doc.cursor() != before
            }
            "doc_end" => {
                self.preferred_x_wpu = None;
                self.doc.move_cursor_doc_end();
                self.doc.cursor() != before
            }
            "word_left" => {
                self.preferred_x_wpu = None;
                self.doc.move_cursor_word_left()
            }
            "word_right" => {
                self.preferred_x_wpu = None;
                self.doc.move_cursor_word_right()
            }
            "up" | "down" => {
                let delta = if direction == "up" { -1 } else { 1 };
                let dl = self
                    .renderer
                    .layout_document(&self.doc, self.config.enable_kerning);
                if let Some((new_tok, target_x)) =
                    dl.move_cursor_vertical(before, delta, self.preferred_x_wpu, min)
                {
                    self.preferred_x_wpu = Some(target_x);
                    self.doc.set_cursor(new_tok);
                    self.doc.cursor() != before
                } else {
                    false
                }
            }
            other => return Err(format!("unknown cursor direction '{other}'").into()),
        };

        if extend {
            let anchor = self.selection_anchor.unwrap_or(before);
            if anchor == self.doc.cursor() {
                self.selection_anchor = None;
            } else {
                self.selection_anchor = Some(anchor);
            }
        } else {
            self.selection_anchor = None;
            let cmd = match direction {
                "left" => Some("PosCharPrevious"),
                "right" => Some("PosCharNext"),
                "up" => Some("PosLineUp"),
                "down" => Some("PosLineDown"),
                "home" => Some("PosLineBeg"),
                "end" => Some("PosLineEnd"),
                "doc_start" => Some("PosDocTop"),
                "doc_end" => Some("PosDocBottom"),
                "word_left" => Some("PosWordPrevious"),
                "word_right" => Some("PosWordNext"),
                _ => None,
            };
            if let Some(c) = cmd {
                self.macro_recorder.record(RecordedAction::CursorMove(c));
            }
        }
        Ok(moved)
    }

    fn press_key(&mut self, key: &str) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
        let lower = key.trim().to_ascii_lowercase();
        let cmd = match lower.as_str() {
            "return" | "enter" => {
                self.delete_active_selection();
                self.doc.press_enter_key();
                self.macro_recorder.record(RecordedAction::HardReturn);
                self.preferred_x_wpu = None;
                return Ok(self.state_json());
            }
            "tab" => {
                self.delete_active_selection();
                self.press_tab_key();
                self.macro_recorder.record(RecordedAction::Tab);
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                return Ok(self.state_json());
            }
            "backspace" => Command::DeleteBackward,
            "delete" => Command::DeleteForward,
            "left" => Command::MoveCursor {
                direction: "left".to_string(),
                extend: false,
            },
            "right" => Command::MoveCursor {
                direction: "right".to_string(),
                extend: false,
            },
            "up" => Command::MoveCursor {
                direction: "up".to_string(),
                extend: false,
            },
            "down" => Command::MoveCursor {
                direction: "down".to_string(),
                extend: false,
            },
            "home" => Command::MoveCursor {
                direction: "home".to_string(),
                extend: false,
            },
            "end" => Command::MoveCursor {
                direction: "end".to_string(),
                extend: false,
            },
            "ctrl+home" => Command::MoveCursor {
                direction: "doc_start".to_string(),
                extend: false,
            },
            "ctrl+end" => Command::MoveCursor {
                direction: "doc_end".to_string(),
                extend: false,
            },
            "ctrl+left" => Command::MoveCursor {
                direction: "word_left".to_string(),
                extend: false,
            },
            "ctrl+right" => Command::MoveCursor {
                direction: "word_right".to_string(),
                extend: false,
            },
            "shift+left" => Command::MoveCursor {
                direction: "left".to_string(),
                extend: true,
            },
            "shift+right" => Command::MoveCursor {
                direction: "right".to_string(),
                extend: true,
            },
            "shift+up" => Command::MoveCursor {
                direction: "up".to_string(),
                extend: true,
            },
            "shift+down" => Command::MoveCursor {
                direction: "down".to_string(),
                extend: true,
            },
            "shift+home" => Command::MoveCursor {
                direction: "home".to_string(),
                extend: true,
            },
            "shift+end" => Command::MoveCursor {
                direction: "end".to_string(),
                extend: true,
            },
            "ctrl+shift+home" => Command::MoveCursor {
                direction: "doc_start".to_string(),
                extend: true,
            },
            "ctrl+shift+end" => Command::MoveCursor {
                direction: "doc_end".to_string(),
                extend: true,
            },
            "ctrl+b" => Command::ToggleAttr {
                attr: Attribute::Bold,
            },
            "ctrl+i" => Command::ToggleAttr {
                attr: Attribute::Italic,
            },
            "ctrl+u" => Command::ToggleAttr {
                attr: Attribute::Underline,
            },
            "ctrl+l" => Command::InsertJustification {
                mode: "left".to_string(),
            },
            "ctrl+j" => Command::InsertJustification {
                mode: "full".to_string(),
            },
            "ctrl+e" => Command::InsertJustification {
                mode: "center".to_string(),
            },
            "ctrl+r" => Command::InsertJustification {
                mode: "right".to_string(),
            },
            "ctrl+space" => Command::InsertHardSpace,
            "ctrl+return" | "ctrl+enter" => Command::InsertHardPage,
            "alt+f3" => Command::ToggleRevealCodes,
            other => return Err(format!("unsupported key '{other}'").into()),
        };
        self.execute(cmd)
    }

    /// Layout used to store positions in a saved document.
    /// The fixed date of the session, or the present time.
    fn now(&self) -> wp_core::dates::DateTime {
        use wp_core::dates::DateTime;
        self.fixed_date.as_deref().and_then(DateTime::parse).unwrap_or_else(DateTime::now)
    }

    fn save_layout(&self) -> wp_core::DocumentLayout {
        self.renderer.layout_document_with_options(
            &self.doc,
            &LayoutOptions {
                enable_kerning: self.config.enable_kerning,
                size_ratios: self.config.size_ratios,
                ..LayoutOptions::default()
            },
        )
    }

    pub fn layout_json(&self) -> serde_json::Value {
        let doc_layout = self.save_layout();
        let page = doc_layout.first_page();
        let init_style = FontStyle {
            family: page.initial_font_family.as_str().into(),
            bold: false,
            italic: false,
            size_50pt: page.initial_size_50pt,
        };
        let resolved_font = self.renderer.catalog().resolved_font_name(&init_style);
        let dpi = self.config.dpi;
        let serialize_line = |line: &wp_core::LayoutLine| {
            serde_json::json!({
                "line_index": line.line_index,
                "text": line.text(),
                "x_start_wpu": line.x_start_wpu,
                "y_top_wpu": line.y_top_wpu,
                "baseline_y_wpu": line.baseline_y_wpu,
                "line_height_wpu": line.line_height_wpu,
                "width_wpu": line.width_wpu,
                "y_top_px": Wpu(line.y_top_wpu).to_pixels(dpi),
                "baseline_y_px": Wpu(line.baseline_y_wpu).to_pixels(dpi),
                "justification": line.justification,
                "ended_by": line.ended_by,
            })
        };
        let lines_json: Vec<serde_json::Value> = page.lines.iter().map(serialize_line).collect();
        let pages_json: Vec<serde_json::Value> = doc_layout
            .pages
            .iter()
            .map(|pg| {
                let mut obj = serde_json::json!({
                    "page_index": pg.page_index,
                    "displayed_page_number": pg.displayed_page_number,
                    "page_width_wpu": pg.page_width_wpu,
                    "page_height_wpu": pg.page_height_wpu,
                    "margin_left_wpu": pg.margin_left_wpu,
                    "margin_right_wpu": pg.margin_right_wpu,
                    "margin_top_wpu": pg.margin_top_wpu,
                    "margin_bottom_wpu": pg.margin_bottom_wpu,
                    "body_top_wpu": pg.body_top_wpu,
                    "body_bottom_wpu": pg.body_bottom_wpu,
                    "header_separator_y_wpu": pg.header_separator_y_wpu,
                    "footer_separator_y_wpu": pg.footer_separator_y_wpu,
                    "header_lines": pg.header_lines.iter().map(serialize_line).collect::<Vec<_>>(),
                    "footer_lines": pg.footer_lines.iter().map(serialize_line).collect::<Vec<_>>(),
                    "page_number_line": pg.page_number_line.as_ref().map(serialize_line),
                    "table_rule_count": pg.table_rules.len(),
                    "table_fill_count": pg.table_fills.len(),
                    "line_count": pg.lines.len(),
                    "lines": pg.lines.iter().map(serialize_line).collect::<Vec<_>>(),
                });
                if let Some(map) = obj.as_object_mut() {
                    if !pg.watermark_lines.is_empty() {
                        map.insert("watermark_line_count".into(), pg.watermark_lines.len().into());
                    }
                    if !pg.line_numbers.is_empty() {
                        let numbers: Vec<_> = pg.line_numbers.iter().map(serialize_line).collect();
                        map.insert("line_numbers".into(), numbers.into());
                    }
                    if !pg.footnote_lines.is_empty() {
                        map.insert("footnote_line_count".into(), pg.footnote_lines.len().into());
                    }
                    if !pg.footnote_rules.is_empty() {
                        map.insert("footnote_rule_count".into(), pg.footnote_rules.len().into());
                    }
                    if !pg.endnote_lines.is_empty() {
                        map.insert("endnote_line_count".into(), pg.endnote_lines.len().into());
                    }
                    if !pg.comments.is_empty() {
                        map.insert("comment_count".into(), pg.comments.len().into());
                        map.insert("comments".into(), serde_json::json!(pg.comments));
                    }
                    if !pg.hyperlinks.is_empty() {
                        map.insert("hyperlink_count".into(), pg.hyperlinks.len().into());
                        map.insert("hyperlinks".into(), serde_json::json!(pg.hyperlinks));
                    }
                    if !pg.bookmark_targets.is_empty() {
                        map.insert("bookmark_targets".into(), serde_json::json!(pg.bookmark_targets));
                    }
                    if !pg.graphics_boxes.is_empty() {
                        map.insert("graphics_box_count".into(), pg.graphics_boxes.len().into());
                    }
                }
                obj
            })
            .collect();
        serde_json::json!({
            "ok": true,
            "dpi": dpi,
            "loaded_faces": self.renderer.catalog().face_count(),
            "initial_font_family": page.initial_font_family,
            "initial_size_50pt": page.initial_size_50pt,
            "resolved_font": resolved_font,
            "page_width_wpu": page.page_width_wpu,
            "page_height_wpu": page.page_height_wpu,
            "margin_left_wpu": page.margin_left_wpu,
            "margin_right_wpu": page.margin_right_wpu,
            "margin_top_wpu": page.margin_top_wpu,
            "margin_bottom_wpu": page.margin_bottom_wpu,
            "cursor": page.cursor,
            "page_count": doc_layout.page_count(),
            "pages": pages_json,
            "line_count": page.lines.len(),
            "lines": lines_json,
        })
    }

    pub fn state_json(&self) -> serde_json::Value {
        let sel = self.normalized_selection().map(|(lo, hi)| [lo, hi]);
        let dl = self.renderer.layout_document_with_options(
            &self.doc,
            &LayoutOptions {
                enable_kerning: self.config.enable_kerning,
                size_ratios: self.config.size_ratios,
                ..LayoutOptions::default()
            },
        );
        let current_page = dl.cursor.map(|c| c.displayed_page_number).unwrap_or(1);
        let styles: Vec<serde_json::Value> = self
            .doc
            .styles()
            .into_iter()
            .map(|s| {
                let kind = match s.kind {
                    StyleKind::Open => "open",
                    StyleKind::Character => "character",
                    StyleKind::Paragraph => "paragraph",
                };
                serde_json::json!({
                    "pid": s.pid,
                    "name": s.name,
                    "kind": kind,
                })
            })
            .collect();
        serde_json::json!({
            "ok": true,
            "cursor": self.doc.cursor(),
            "min_cursor": self.doc.min_cursor(),
            "token_count": self.doc.tokens().len(),
            "page_count": dl.page_count(),
            "current_page": current_page,
            "selection": sel,
            "active_attributes": self.doc.active_attributes(),
            "show_reveal_codes": self.config.show_reveal_codes,
            "styles": styles,
            "macro_recording": self.macro_recorder.is_recording(),
            "macro_paused": self.macro_recorder.is_paused(),
        })
    }

    fn parse_col_type(col_type: &str) -> Result<ColumnType, Box<dyn std::error::Error>> {
        match col_type.to_ascii_lowercase().as_str() {
            "newspaper" => Ok(ColumnType::Newspaper),
            "balanced" | "balanced_newspaper" => Ok(ColumnType::BalancedNewspaper),
            "parallel" => Ok(ColumnType::Parallel),
            "parallel_block_protect" | "parallel_protect" => Ok(ColumnType::ParallelBlockProtect),
            other => Err(format!("unknown column type '{other}'").into()),
        }
    }

    fn parse_style_kind(kind: &str) -> Result<StyleKind, Box<dyn std::error::Error>> {
        match kind.to_ascii_lowercase().as_str() {
            "open" => Ok(StyleKind::Open),
            "character" | "char" => Ok(StyleKind::Character),
            "paragraph" | "para" => Ok(StyleKind::Paragraph),
            other => Err(format!("unknown style kind '{other}'").into()),
        }
    }

    fn parse_cell_text(text: &str) -> Vec<Token> {
        let mut out = Vec::new();
        let mut rest = text;
        while !rest.is_empty() {
            if let Some(after) = rest.strip_prefix("[Bold On]") {
                out.push(Token::AttrOn(Attribute::Bold));
                rest = after;
            } else if let Some(after) = rest.strip_prefix("[Bold Off]") {
                out.push(Token::AttrOff(Attribute::Bold));
                rest = after;
            } else if let Some(after) = rest.strip_prefix("[Italic On]") {
                out.push(Token::AttrOn(Attribute::Italic));
                rest = after;
            } else if let Some(after) = rest.strip_prefix("[Italic Off]") {
                out.push(Token::AttrOff(Attribute::Italic));
                rest = after;
            } else if let Some(after) = rest.strip_prefix("[Und On]") {
                out.push(Token::AttrOn(Attribute::Underline));
                rest = after;
            } else if let Some(after) = rest.strip_prefix("[Und Off]") {
                out.push(Token::AttrOff(Attribute::Underline));
                rest = after;
            } else {
                let ch = rest.chars().next().unwrap();
                match ch {
                    '\n' => out.push(Token::HardReturn),
                    '\t' => out.push(Token::Tab),
                    other => out.push(Token::Char(other)),
                }
                rest = &rest[ch.len_utf8()..];
            }
        }
        out
    }

    fn parse_style_tokens(
        attrs: &[Attribute],
        justification: Option<&str>,
        center_on_margins: bool,
    ) -> Result<Vec<Token>, Box<dyn std::error::Error>> {
        let mut on_tokens = Vec::new();
        if let Some(jmode) = justification {
            let j = Self::parse_justification(jmode)?;
            on_tokens.push(Token::RawVariable(RawVariableFunction::justification(
                j.to_wpd_code(),
            )));
        }
        if center_on_margins {
            on_tokens.push(Token::RawVariable(RawVariableFunction::center_on_margins()));
        }
        for &a in attrs {
            on_tokens.push(Token::AttrOn(a));
        }
        Ok(on_tokens)
    }

    /// The answer of a table command: when nothing was changed, the reason goes with it.
    fn table_outcome(&self, ok: bool, command: &str) -> serde_json::Value {
        if ok {
            return serde_json::json!({ "ok": true });
        }
        let why = match self.doc.table_context_at_cursor() {
            None => "the cursor is not in a table; move it into a cell first",
            Some(_) => "the table has no such cell, row or column, or the change is not possible there",
        };
        serde_json::json!({ "ok": false, "error": format!("{command}: {why}") })
    }

    pub fn execute(&mut self, cmd: Command) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
        match cmd {
            Command::NewDoc => {
                self.doc = Document::new();
                self.doc_path = None;
                self.doc_password = None;
                self.selection_anchor = None;
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(self.state_json())
            }
            Command::OpenWpd { path } => {
                let bytes = fs::read(&path)?;
                self.doc = Document::from_wpd_bytes(&bytes)?;
                wp_core::note_subdocument_files(&mut self.doc, path.parent().unwrap_or(Path::new("")));
                self.doc_path = Some(path.to_string_lossy().into_owned());
                self.doc_password = None;
                self.selection_anchor = None;
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                let packet_count = self.doc.wpd_prefix().map(|p| p.packets.len()).unwrap_or(0);
                Ok(serde_json::json!({
                    "ok": true,
                    "path": path,
                    "packet_count": packet_count,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::SaveWpd { path } => {
                let bytes = if self.doc.save_needs_layout() {
                    self.doc.to_wpd_bytes_with_layout(&self.save_layout())
                } else {
                    self.doc.to_wpd_bytes()
                };
                Self::ensure_parent_dir(&path)?;
                wp_core::atomic_write(&path, &bytes)?;
                self.doc_path = Some(path.to_string_lossy().into_owned());
                self.doc_password = None;
                let packet_count = self.doc.wpd_prefix().map(|p| p.packets.len()).unwrap_or(0);
                Ok(serde_json::json!({
                    "ok": true,
                    "path": path,
                    "bytes": bytes.len(),
                    "sha256": sha256_hex(&bytes),
                    "token_count": self.doc.tokens().len(),
                    "packet_count": packet_count,
                }))
            }
            Command::InsertText { text } => {
                self.delete_active_selection();
                self.doc.insert_str(&text);
                for seg in text.split_inclusive('\n') {
                    if let Some(body) = seg.strip_suffix('\n') {
                        if !body.is_empty() {
                            self.macro_recorder.record(RecordedAction::Type(body.to_string()));
                        }
                        self.macro_recorder.record(RecordedAction::HardReturn);
                    } else if !seg.is_empty() {
                        self.macro_recorder.record(RecordedAction::Type(seg.to_string()));
                    }
                }
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::TypeText { text } => {
                self.insert_typed_text(&text);
                for seg in text.split_inclusive('\n') {
                    if let Some(body) = seg.strip_suffix('\n') {
                        if !body.is_empty() {
                            self.macro_recorder.record(RecordedAction::Type(body.to_string()));
                        }
                        self.macro_recorder.record(RecordedAction::HardReturn);
                    } else if !seg.is_empty() {
                        self.macro_recorder.record(RecordedAction::Type(seg.to_string()));
                    }
                }
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::InsertTab => {
                self.delete_active_selection();
                self.press_tab_key();
                self.macro_recorder.record(RecordedAction::Tab);
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::InsertHardSpace => {
                self.delete_active_selection();
                self.doc.insert_token(Token::HardSpace);
                self.macro_recorder.record(RecordedAction::HardSpace);
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::InsertHardPage => {
                self.delete_active_selection();
                self.doc.insert_token(Token::HardPage);
                self.macro_recorder.record(RecordedAction::HardPageBreak);
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::ToggleAttr { attr } => {
                if let Some((lo, hi)) = self.normalized_selection() {
                    self.doc.toggle_attribute_over(attr, lo, hi);
                    self.macro_recorder.record(RecordedAction::ToggleAttr(attr));
                    self.selection_anchor = None;
                    self.sync_render_selection();
                    Ok(serde_json::json!({
                        "ok": true,
                        "attr": attr,
                        "wrapped_selection": [lo, hi],
                        "active": self.doc.is_attribute_active(attr),
                        "cursor": self.doc.cursor(),
                        "token_count": self.doc.tokens().len(),
                    }))
                } else {
                    self.doc.toggle_attribute(attr);
                    self.macro_recorder.record(RecordedAction::ToggleAttr(attr));
                    Ok(serde_json::json!({
                        "ok": true,
                        "attr": attr,
                        "active": self.doc.is_attribute_active(attr),
                        "cursor": self.doc.cursor(),
                        "token_count": self.doc.tokens().len(),
                    }))
                }
            }
            Command::ApplyAttrRange { attr, start, end } => {
                self.doc.apply_attribute_to_range(attr, start, end);
                self.selection_anchor = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "attr": attr,
                    "start": start,
                    "end": end,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::InsertMargin { side, inches } => {
                self.delete_active_selection();
                let wpu = Wpu::from_inches(inches);
                let (token, sc) = match side.as_str() {
                    "left" => (Token::MarginLeft(wpu), 'l'),
                    "right" => (Token::MarginRight(wpu), 'r'),
                    "top" => (Token::MarginTop(wpu), 't'),
                    "bottom" => (Token::MarginBottom(wpu), 'b'),
                    other => return Err(format!("unknown margin side '{other}'").into()),
                };
                self.doc.insert_margin(token);
                self.macro_recorder
                    .record(RecordedAction::Margin { side: sc, inches });
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "side": side,
                    "wpu": wpu.0,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::InsertJustification { mode } => {
                self.delete_active_selection();
                let just = Self::parse_justification(&mode)?;
                let code = just.to_wpd_code();
                self.doc
                    .insert_token(Token::RawVariable(RawVariableFunction::justification(code)));
                self.macro_recorder.record(RecordedAction::Justification(just));
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "mode": mode,
                    "code": code,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::InsertLineSpacing { spacing } => {
                if !spacing.is_finite() || spacing <= 0.0 {
                    return Err(format!("line spacing must be positive and finite, got {spacing}").into());
                }
                self.delete_active_selection();
                let fp16 = ((spacing * 65_536.0).round() as i64).clamp(1, u32::MAX as i64) as u32;
                self.doc
                    .insert_token(Token::RawVariable(RawVariableFunction::line_spacing(fp16)));
                self.macro_recorder.record(RecordedAction::LineSpacing(spacing));
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "spacing": spacing,
                    "fp16": fp16,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::InsertHeaderFooter {
                kind,
                occurrence,
                text,
            } => {
                self.delete_active_selection();
                let hf_kind = Self::parse_hf_kind(&kind)?;
                let hf_occ = Self::parse_hf_occ(&occurrence)?;
                if hf_occ == HeaderFooterOccurrence::Discontinue {
                    self.doc.discontinue_header_footer(hf_kind);
                    self.preferred_x_wpu = None;
                    self.sync_render_selection();
                    return Ok(serde_json::json!({
                        "ok": true,
                        "kind": kind,
                        "occurrence": occurrence,
                        "cursor": self.doc.cursor(),
                        "token_count": self.doc.tokens().len(),
                    }));
                }
                let tokens = wp_core::text_with_numbers(&text);
                let pid = self.doc.insert_header_footer(hf_kind, hf_occ, &tokens);
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "kind": kind,
                    "occurrence": occurrence,
                    "pid": pid,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::DiscontinueHeaderFooter { kind } => {
                self.delete_active_selection();
                let hf_kind = Self::parse_hf_kind(&kind)?;
                self.doc.discontinue_header_footer(hf_kind);
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "kind": kind,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::InsertHeaderDistance { inches } => {
                self.delete_active_selection();
                let wpu = Wpu::from_inches(inches.max(0.0));
                self.doc.insert_header_distance(wpu);
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "wpu": wpu.0,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::InsertFooterDistance { inches } => {
                self.delete_active_selection();
                let wpu = Wpu::from_inches(inches.max(0.0));
                self.doc.insert_footer_distance(wpu);
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "wpu": wpu.0,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::InsertPageNumberPosition { position } => {
                self.delete_active_selection();
                let pos = Self::parse_pn_pos(&position)?;
                self.doc.insert_page_number_position(pos);
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "position": position,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::InsertPageNumberMethod { method } => {
                self.delete_active_selection();
                let meth = Self::parse_pn_method(&method)?;
                self.doc.insert_page_number_method(meth);
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "method": method,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::InsertNewPageNumber { value } => {
                self.delete_active_selection();
                self.doc.insert_new_page_number(value);
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "value": value,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::SetPartNumber { part, value, change, method } => {
                use wp_core::PartNumberOp as Op;
                let method = method.as_deref().map(Self::parse_pn_method).transpose()?;
                let kind = parse_number_kind(&part)?;
                let part = match kind {
                    InlineNumberKind::Part(part) => Some(part),
                    _ => None,
                };
                let mut codes = Vec::new();
                if let Some(method) = method {
                    codes.push(match kind {
                        InlineNumberKind::TotalPages => RawVariableFunction::total_pages_method_code(method),
                        InlineNumberKind::Part(_) => RawVariableFunction::part_number_code(part, Op::Method(method)),
                        _ => RawVariableFunction::page_number_method_code(method),
                    });
                }
                if kind == InlineNumberKind::TotalPages && (value.is_some() || change.is_some()) {
                    return Err("the number of pages cannot be set".into());
                }
                if value == Some(0) && part.is_none() {
                    return Err("page numbers start at 1".into());
                }
                codes.extend(value.map(|n| RawVariableFunction::part_number_code(part, Op::Set(n))));
                let change = change.unwrap_or(0);
                if change.unsigned_abs() > 1000 {
                    return Err("a number can be changed by at most 1000".into());
                }
                let step = if change > 0 { Op::Increase } else { Op::Decrease };
                codes.extend((0..change.unsigned_abs()).map(|_| RawVariableFunction::part_number_code(part, step)));
                self.delete_active_selection();
                self.doc.insert_tokens(&codes.into_iter().map(Token::RawVariable).collect::<Vec<_>>());
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({"ok": true, "cursor": self.doc.cursor(), "token_count": self.doc.tokens().len()}))
            }
            Command::InsertNumber { part } => {
                let kind = parse_number_kind(&part)?;
                self.delete_active_selection();
                self.doc.insert_inline_number(kind);
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({"ok": true, "cursor": self.doc.cursor(), "token_count": self.doc.tokens().len()}))
            }
            Command::InsertPageNumberFormat { format } => {
                self.delete_active_selection();
                let pid = self.doc.insert_page_number_format(&format);
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "format": format,
                    "pid": pid,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::InsertSuppress { mask } => {
                self.delete_active_selection();
                self.doc.insert_suppress(mask);
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "mask": mask,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::InsertPaperSize {
                width_in,
                height_in,
                width_wpu,
                height_wpu,
            } => {
                self.delete_active_selection();
                let w = match (width_wpu, width_in) {
                    (Some(wu), _) => Wpu(wu),
                    (None, Some(wi)) => Wpu::from_inches(wi),
                    _ => return Err("insert_paper_size requires width_wpu or width_in".into()),
                };
                let h = match (height_wpu, height_in) {
                    (Some(hu), _) => Wpu(hu),
                    (None, Some(hi)) => Wpu::from_inches(hi),
                    _ => return Err("insert_paper_size requires height_wpu or height_in".into()),
                };
                self.doc.insert_paper_size(w, h);
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "width_wpu": w.0,
                    "height_wpu": h.0,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::Highlight { start, end, rgb, shade } => {
                let (lo, hi) = self.range_or_selection(start, end).ok_or("nothing is selected")?;
                let rgb = rgb.unwrap_or(wp_core::DEFAULT_HIGHLIGHT.0);
                let shade = shade.unwrap_or(wp_core::DEFAULT_HIGHLIGHT.1).min(100);
                self.doc.set_highlight(lo, hi, Some((rgb, shade)));
                self.selection_anchor = None;
                self.sync_render_selection();
                self.macro_recorder.record(RecordedAction::Highlight { rgb, shade });
                Ok(serde_json::json!({"ok": true, "cursor": self.doc.cursor(), "token_count": self.doc.tokens().len()}))
            }
            Command::RemoveHighlight { start, end } => {
                let at_cursor = || self.doc.highlight_at(self.doc.cursor()).map(|r| (r.start, r.end));
                let (lo, hi) = self
                    .range_or_selection(start, end)
                    .or_else(at_cursor)
                    .ok_or("the cursor is not in highlighted text")?;
                self.doc.set_highlight(lo, hi, None);
                self.selection_anchor = None;
                self.sync_render_selection();
                self.macro_recorder.record(RecordedAction::RemoveHighlight);
                Ok(serde_json::json!({"ok": true, "cursor": self.doc.cursor(), "token_count": self.doc.tokens().len()}))
            }
            Command::InsertTextColor { r, g, b } => {
                self.delete_active_selection();
                self.doc.insert_text_color(r, g, b);
                self.macro_recorder
                    .record(RecordedAction::TextColor { r, g, b });
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "rgb": [r, g, b],
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::InsertFontFace { family, size_pt } => {
                self.delete_active_selection();
                let size_50pt = size_pt.map(|pt| (pt * 50.0).round().max(50.0) as u32);
                let pid = self.doc.insert_font_face(&family, size_50pt);
                self.macro_recorder.record(RecordedAction::FontFace {
                    family: family.clone(),
                    size_pt,
                });
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "family": family,
                    "pid": pid,
                    "size_50pt": size_50pt,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::InsertFontSize { size_pt } => {
                self.delete_active_selection();
                let size_50pt = (size_pt * 50.0).round().max(50.0) as u32;
                self.doc.insert_font_size(size_50pt);
                self.macro_recorder.record(RecordedAction::FontSize(size_pt));
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "size_50pt": size_50pt,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::InsertTable {
                cols,
                rows,
                col_widths_wpu,
                cells,
                cell_tokens,
                spans,
            } => {
                self.delete_active_selection();
                let parsed_cells: Vec<Vec<Token>> = if let Some(ct_list) = cell_tokens {
                    let mut out = Vec::with_capacity(ct_list.len());
                    for toks in ct_list {
                        let mut row_toks = Vec::with_capacity(toks.len());
                        for val in toks {
                            if let Some(s) = val.as_str() {
                                row_toks.extend(Self::parse_cell_text(s));
                            } else {
                                row_toks.push(serde_json::from_value::<Token>(val)?);
                            }
                        }
                        out.push(row_toks);
                    }
                    out
                } else {
                    cells.iter().map(|s| Self::parse_cell_text(s)).collect()
                };
                let parsed_spans: Option<Vec<TableCellSpan>> = spans.map(|v| {
                    v.into_iter()
                        .map(|sp| TableCellSpan {
                            col_span: sp.col_span.max(1),
                            row_span: sp.row_span.max(1),
                            covered_from_above: sp.covered_from_above,
                        })
                        .collect()
                });
                let ok = self.doc.insert_table(
                    cols,
                    rows,
                    col_widths_wpu.as_deref(),
                    &parsed_cells,
                    parsed_spans.as_deref(),
                );
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": ok,
                    "cols": cols,
                    "rows": rows,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::InsertColumnsDefine {
                col_type,
                num_cols,
                gutter_inches,
                custom_widths_wpu,
                row_spacing,
            } => {
                self.delete_active_selection();
                let ct = Self::parse_col_type(&col_type)?;
                let gutter_wpu = Wpu::from_inches(gutter_inches.unwrap_or(0.50).max(0.0)).0;
                let row_fp16 = ((row_spacing.unwrap_or(1.0).max(0.0) * 65_536.0).round() as i64)
                    .clamp(0, u32::MAX as i64) as u32;
                self.doc.insert_columns_define(
                    ct,
                    num_cols,
                    gutter_wpu,
                    custom_widths_wpu.as_deref(),
                    row_fp16,
                );
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "col_type": col_type,
                    "num_cols": num_cols,
                    "gutter_wpu": gutter_wpu,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::InsertColumnBreak => {
                self.delete_active_selection();
                self.doc.insert_column_break();
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::InsertColumnsOff => {
                self.delete_active_selection();
                self.doc.insert_columns_off();
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::CreateStyle {
                name,
                kind,
                attrs,
                justification,
                center_on_margins,
            } => {
                let sk = Self::parse_style_kind(&kind)?;
                let on_tokens =
                    Self::parse_style_tokens(&attrs, justification.as_deref(), center_on_margins)?;
                let pid = self.doc.create_style(&name, sk, &on_tokens, &[]);
                Ok(serde_json::json!({
                    "ok": true,
                    "pid": pid,
                    "name": name,
                    "kind": kind,
                }))
            }
            Command::ApplyStyle {
                pid,
                name,
                heading_level,
                start,
                end,
            } => {
                let mut shift = 0;
                let target_pid = if let Some(p) = pid {
                    p
                } else if let Some(lvl) = heading_level {
                    shift = self.doc.ensure_initial_codes();
                    self.doc.ensure_builtin_heading_style(lvl)
                } else if let Some(ref nm) = name {
                    self.doc
                        .styles()
                        .into_iter()
                        .find(|s| s.name == *nm)
                        .map(|s| s.pid)
                        .ok_or_else(|| format!("style '{nm}' not found"))?
                } else {
                    return Err("apply_style requires pid, name, or heading_level".into());
                };
                let (lo, hi) = match (start, end) {
                    (Some(s), Some(e)) => (s.saturating_add(shift), e.saturating_add(shift)),
                    _ => match self.selection_anchor {
                        Some(anchor) => (anchor + shift, self.doc.cursor()),
                        None => (self.doc.cursor(), self.doc.cursor()),
                    },
                };
                let applied = self.doc.apply_style_to_range(target_pid, lo, hi);
                if !applied {
                    return Err(format!("failed to apply style pid {target_pid}").into());
                }
                self.selection_anchor = None;
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "pid": target_pid,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::UpdateStyle {
                pid,
                attrs,
                justification,
            } => {
                let on_tokens =
                    Self::parse_style_tokens(&attrs, justification.as_deref(), false)?;
                let updated = self.doc.update_style(pid, &on_tokens, &[]);
                if !updated {
                    return Err(format!("style pid {pid} not found").into());
                }
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "pid": pid,
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::MoveCursor { direction, extend } => {
                let moved = self.move_cursor(&direction, extend)?;
                self.sync_render_selection();
                let sel = self.normalized_selection().map(|(lo, hi)| [lo, hi]);
                Ok(serde_json::json!({
                    "ok": true,
                    "moved": moved,
                    "cursor": self.doc.cursor(),
                    "selection": sel,
                }))
            }
            Command::SetCursor { pos } => {
                self.doc.set_cursor(pos);
                self.selection_anchor = None;
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "cursor": self.doc.cursor(),
                }))
            }
            Command::SetSelection { anchor, cursor } => {
                let min = self.doc.min_cursor();
                let max = self.doc.tokens().len();
                let a = anchor.clamp(min, max);
                let c = cursor.clamp(min, max);
                self.doc.set_cursor(c);
                self.selection_anchor = if a == c { None } else { Some(a) };
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                let sel = self.normalized_selection().map(|(lo, hi)| [lo, hi]);
                Ok(serde_json::json!({
                    "ok": true,
                    "cursor": self.doc.cursor(),
                    "selection": sel,
                }))
            }
            Command::ClearSelection => {
                self.selection_anchor = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "cursor": self.doc.cursor(),
                    "selection": serde_json::Value::Null,
                }))
            }
            Command::DeleteBackward => {
                if let Some(count) = self.delete_active_selection() {
                    self.macro_recorder.record(RecordedAction::DeleteBackward);
                    self.sync_render_selection();
                    Ok(serde_json::json!({
                        "ok": true,
                        "deleted_selection_tokens": count,
                        "cursor": self.doc.cursor(),
                        "token_count": self.doc.tokens().len(),
                    }))
                } else {
                    let deleted = self.doc.delete_backward().map(|t| t.to_string());
                    self.macro_recorder.record(RecordedAction::DeleteBackward);
                    self.preferred_x_wpu = None;
                    Ok(serde_json::json!({
                        "ok": true,
                        "deleted": deleted,
                        "cursor": self.doc.cursor(),
                        "token_count": self.doc.tokens().len(),
                    }))
                }
            }
            Command::DeleteForward => {
                if let Some(count) = self.delete_active_selection() {
                    self.macro_recorder.record(RecordedAction::DeleteForward);
                    self.sync_render_selection();
                    Ok(serde_json::json!({
                        "ok": true,
                        "deleted_selection_tokens": count,
                        "cursor": self.doc.cursor(),
                        "token_count": self.doc.tokens().len(),
                    }))
                } else {
                    let deleted = self.doc.delete_forward().map(|t| t.to_string());
                    self.macro_recorder.record(RecordedAction::DeleteForward);
                    self.preferred_x_wpu = None;
                    Ok(serde_json::json!({
                        "ok": true,
                        "deleted": deleted,
                        "cursor": self.doc.cursor(),
                        "token_count": self.doc.tokens().len(),
                    }))
                }
            }
            Command::PressKey { key } => self.press_key(&key),
            Command::ToggleRevealCodes => {
                self.config.show_reveal_codes = !self.config.show_reveal_codes;
                self.macro_recorder
                    .record(RecordedAction::RevealCodes(self.config.show_reveal_codes));
                Ok(serde_json::json!({
                    "ok": true,
                    "show_reveal_codes": self.config.show_reveal_codes,
                }))
            }
            Command::SetRenderConfig {
                width,
                height,
                dpi,
                show_reveal_codes,
                reveal_codes_ratio,
                show_margin_guides,
                show_comments,
                show_cursor,
                fit_page,
                view_mode,
                raster_mode,
                page_origin_x,
                page_origin_y,
                page,
                scroll_x,
                scroll_y,
                enable_kerning,
            } => {
                if let Some(w) = width {
                    self.config.width_px = w;
                }
                if let Some(h) = height {
                    self.config.height_px = h;
                }
                if let Some(d) = dpi {
                    self.config.dpi = d;
                }
                if let Some(rc) = show_reveal_codes {
                    self.config.show_reveal_codes = rc;
                }
                if let Some(ratio) = reveal_codes_ratio {
                    self.config.reveal_codes_ratio_bps =
                        (ratio.clamp(0.10, 0.70) * 10_000.0).round() as u16;
                }
                if let Some(guides) = show_margin_guides {
                    self.config.show_margin_guides = guides;
                    let on = guides;
                    self.config.guides = wp_render::Guides { table: on, columns: on, header_footer: on };
                }
                if let Some(sc) = show_comments {
                    self.config.show_comments = sc;
                }
                if let Some(sc) = show_cursor {
                    self.config.show_cursor = sc;
                }
                if let Some(fp) = fit_page {
                    self.config.view_mode = if fp {
                        ViewMode::FitPage
                    } else {
                        ViewMode::PageDirect
                    };
                }
                if let Some(vm) = view_mode {
                    self.config.view_mode = match vm.to_ascii_lowercase().as_str() {
                        "page" | "page_direct" => ViewMode::PageDirect,
                        "fit_page" | "fit" => ViewMode::FitPage,
                        "draft" => ViewMode::Draft,
                        "two_page" | "twopage" => ViewMode::TwoPage,
                        "web_page" => ViewMode::WebPage,
                        other => return Err(format!("unknown view_mode '{other}'").into()),
                    };
                }
                if let Some(rm) = raster_mode {
                    self.config.raster_mode = match rm.to_ascii_lowercase().as_str() {
                        "mono" | "monochrome" => RasterMode::Monochrome,
                        "gray" | "grayscale" => RasterMode::Grayscale,
                        other => return Err(format!("unknown raster_mode '{other}'").into()),
                    };
                }
                if let Some(ox) = page_origin_x {
                    self.config.page_origin_x_px = ox;
                }
                if let Some(oy) = page_origin_y {
                    self.config.page_origin_y_px = oy;
                }
                if let Some(pg) = page {
                    self.config.page_index = pg.map(|p| p.saturating_sub(1));
                }
                if let Some(sx) = scroll_x {
                    self.config.scroll_x_px = sx;
                }
                if let Some(sy) = scroll_y {
                    self.config.scroll_y_px = sy;
                }
                if let Some(ek) = enable_kerning {
                    self.config.enable_kerning = ek;
                }
                Ok(serde_json::json!({
                    "ok": true,
                    "width": self.config.width_px,
                    "height": self.config.height_px,
                    "dpi": self.config.dpi,
                    "show_reveal_codes": self.config.show_reveal_codes,
                    "reveal_codes_ratio": self.config.reveal_codes_ratio_bps as f32 / 10_000.0,
                    "show_margin_guides": self.config.show_margin_guides,
                    "show_cursor": self.config.show_cursor,
                    "page_origin_x": self.config.page_origin_x_px,
                    "page_origin_y": self.config.page_origin_y_px,
                    "page": self.config.page_index.map(|i| i + 1),
                    "enable_kerning": self.config.enable_kerning,
                }))
            }
            Command::RenderPng {
                out,
                reveal_codes,
                width,
                height,
                dpi,
                show_cursor,
                page_origin_x,
                page_origin_y,
                page,
                reveal_codes_ratio,
            } => {
                let mut cfg = self.config;
                cfg.selection = self.normalized_selection();
                if let Some(rc) = reveal_codes {
                    cfg.show_reveal_codes = rc;
                }
                if let Some(w) = width {
                    cfg.width_px = w;
                }
                if let Some(h) = height {
                    cfg.height_px = h;
                }
                if let Some(d) = dpi {
                    cfg.dpi = d;
                }
                if let Some(sc) = show_cursor {
                    cfg.show_cursor = sc;
                }
                if let Some(ox) = page_origin_x {
                    cfg.page_origin_x_px = ox;
                }
                if let Some(oy) = page_origin_y {
                    cfg.page_origin_y_px = oy;
                }
                if let Some(p) = page {
                    cfg.page_index = Some(p.saturating_sub(1));
                }
                if let Some(r) = reveal_codes_ratio {
                    cfg.reveal_codes_ratio_bps =
                        (r.clamp(0.10, 0.70) * 10_000.0).round() as u16;
                }
                let view = self.renderer.render_with_metrics(&self.doc, &cfg);
                Self::ensure_parent_dir(&out)?;
                view.buffer.save_png(&out)?;
                let init_style = FontStyle {
                    family: view.layout.initial_font_family.as_str().into(),
                    bold: false,
                    italic: false,
                    size_50pt: view.layout.initial_size_50pt,
                };
                let resolved_font = self.renderer.catalog().resolved_font_name(&init_style);
                let ft_ver = self
                    .renderer
                    .freetype_version()
                    .map(|(ma, mi, pa)| format!("{ma}.{mi}.{pa}"));
                Ok(serde_json::json!({
                    "ok": true,
                    "out": out,
                    "width": view.buffer.width(),
                    "height": view.buffer.height(),
                    "rgba_sha256": sha256_hex(view.buffer.as_bytes()),
                    "resolved_font": resolved_font,
                    "freetype_version": ft_ver,
                }))
            }
            Command::ExportPs {
                out,
                embed_fonts,
                pages,
                reverse,
                booklet,
                range,
                title,
                author,
            } => {
                let doc_layout = self.renderer.layout_document_with_options(
                    &self.doc,
                    &LayoutOptions {
                        enable_kerning: self.config.enable_kerning,
                        size_ratios: self.config.size_ratios,
                        device: wp_core::OutputDevice::PostScriptPrinter,
                        ..LayoutOptions::default()
                    },
                );
                let page_subset = match (pages.as_deref(), range) {
                    (_, Some(range)) => PageSubset::Pages(range.choose(&self.doc, &doc_layout)?),
                    (Some(spec), _) => PageSubset::parse(spec)?,
                    _ => PageSubset::All,
                };
                let opts = ExportOptions {
                    font_embed_mode: if embed_fonts {
                        FontEmbedMode::EmbedType1
                    } else {
                        FontEmbedMode::Base14
                    },
                    page_subset,
                    reverse_order: reverse,
                    booklet: booklet.then_some(wp_core::Booklet::FrontsFirst),
                    emit_page_labels: true,
                    metadata: ExportMetadata {
                        title,
                        author,
                        ..ExportMetadata::default()
                    },
                };
                let exported_pages = opts
                    .page_subset
                    .select_indices(doc_layout.page_count(), opts.reverse_order)?
                    .len();
                let provider: Option<&dyn wp_core::FontEmbedProvider> = if embed_fonts {
                    Some(self.renderer.catalog())
                } else {
                    None
                };
                let bytes = export_postscript_with_options(&doc_layout, &opts, provider)?;
                Self::ensure_parent_dir(&out)?;
                wp_core::atomic_write(&out, &bytes)?;
                Ok(serde_json::json!({
                    "ok": true,
                    "out": out,
                    "bytes": bytes.len(),
                    "sha256": sha256_hex(&bytes),
                    "pages": doc_layout.page_count(),
                    "exported_pages": exported_pages,
                    "embed_fonts": embed_fonts,
                    "off_page_glyphs": doc_layout.off_page_glyphs().0,
                    "warnings": doc_layout.off_page_warning().into_iter().collect::<Vec<_>>(),
                }))
            }
            Command::ExportPdf {
                out,
                embed_fonts,
                pages,
                reverse,
                booklet,
                range,
                title,
                author,
            } => {
                let doc_layout = self.renderer.layout_document_with_options(
                    &self.doc,
                    &LayoutOptions {
                        enable_kerning: self.config.enable_kerning,
                        size_ratios: self.config.size_ratios,
                        device: wp_core::OutputDevice::PostScriptPrinter,
                        ..LayoutOptions::default()
                    },
                );
                let page_subset = match (pages.as_deref(), range) {
                    (_, Some(range)) => PageSubset::Pages(range.choose(&self.doc, &doc_layout)?),
                    (Some(spec), _) => PageSubset::parse(spec)?,
                    _ => PageSubset::All,
                };
                let opts = ExportOptions {
                    font_embed_mode: if embed_fonts {
                        FontEmbedMode::EmbedType1
                    } else {
                        FontEmbedMode::Base14
                    },
                    page_subset,
                    reverse_order: reverse,
                    booklet: booklet.then_some(wp_core::Booklet::FrontsFirst),
                    emit_page_labels: true,
                    metadata: ExportMetadata {
                        title,
                        author,
                        ..ExportMetadata::default()
                    },
                };
                let exported_pages = opts
                    .page_subset
                    .select_indices(doc_layout.page_count(), opts.reverse_order)?
                    .len();
                let provider: Option<&dyn wp_core::FontEmbedProvider> = if embed_fonts {
                    Some(self.renderer.catalog())
                } else {
                    None
                };
                let bytes = export_pdf_with_options(&doc_layout, &opts, provider)?;
                Self::ensure_parent_dir(&out)?;
                wp_core::atomic_write(&out, &bytes)?;
                Ok(serde_json::json!({
                    "ok": true,
                    "out": out,
                    "bytes": bytes.len(),
                    "sha256": sha256_hex(&bytes),
                    "pages": doc_layout.page_count(),
                    "exported_pages": exported_pages,
                    "embed_fonts": embed_fonts,
                    "off_page_glyphs": doc_layout.off_page_glyphs().0,
                    "warnings": doc_layout.off_page_warning().into_iter().collect::<Vec<_>>(),
                }))
            }
            Command::RecordMacroStart => {
                self.macro_recorder.start();
                Ok(serde_json::json!({
                    "ok": true,
                    "recording": true,
                    "paused": false,
                }))
            }
            Command::RecordMacroPause => {
                self.macro_recorder.toggle_pause();
                Ok(serde_json::json!({
                    "ok": true,
                    "recording": self.macro_recorder.is_recording(),
                    "paused": self.macro_recorder.is_paused(),
                }))
            }
            Command::RecordMacroStop { out_wcm } => {
                let source = self.macro_recorder.stop();
                let bytes = encode_wcm_bytes(&source);
                let sha = sha256_hex(&bytes);
                if let Some(ref path) = out_wcm {
                    Self::ensure_parent_dir(path)?;
                    wp_core::atomic_write(path, &bytes)?;
                }
                Ok(serde_json::json!({
                    "ok": true,
                    "recording": false,
                    "source": source,
                    "out_wcm": out_wcm,
                    "bytes": bytes.len(),
                    "sha256": sha,
                }))
            }
            Command::PlayMacro { path, source, answers } => {
                let src = match (path, source) {
                    (Some(p), _) => {
                        let bytes = fs::read(&p)?;
                        decode_wcm_source(&bytes)?
                    }
                    (None, Some(s)) => s,
                    (None, None) => {
                        return Err("play_macro requires either 'path' or 'source'".into());
                    }
                };
                self.macro_messages.clear();
                // The dictionary leaves the renderer, which lays out lines meanwhile.
                let mut spell_dict = std::mem::take(self.renderer.spell_dictionary_mut());
                let (renderer, kerning) = (&self.renderer, self.config.enable_kerning);
                let lay_out = |doc: &Document, device| {
                    let options = wp_core::LayoutOptions { enable_kerning: kerning, device, ..Default::default() };
                    renderer.layout_document_with_options(doc, &options)
                };
                let mut host = SessionMacroHost {
                    doc: &mut self.doc,
                    selection_anchor: &mut self.selection_anchor,
                    show_reveal_codes: &mut self.config.show_reveal_codes,
                    show_spell_as_you_go: &mut self.config.show_spell_as_you_go,
                    spell_dict: &mut spell_dict,
                    quick_correct: &mut self.quick_correct,
                    thesaurus: &self.thesaurus,
                    fixed_date: self.fixed_date.as_deref(),
                    prefs: &self.preferences,
                    doc_path: &mut self.doc_path,
                    doc_password: &mut self.doc_password,
                    clipboard: &mut self.clipboard,
                    messages: &mut self.macro_messages,
                    answers: answers.into(),
                    layout: wp_core::MacroLayout::new(&lay_out),
                };
                let run = execute_macro(&src, &mut host, DEFAULT_MAX_MACRO_STEPS);
                *self.renderer.spell_dictionary_mut() = spell_dict;
                let run = run?;
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "steps_executed": run.steps_executed,
                    "commands_executed": run.commands_executed,
                    "unknown_commands": run.unknown_commands,
                    "messages": run.messages,
                    "search_matches": run.search_matches,
                    "replacements": run.replacements,
                    "quit_early": run.quit_early,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::FindReplace {
                find,
                replace,
                replace_all,
                case_sensitive,
                whole_word,
                backward,
                wrap,
            } => {
                let opts = FindOptions {
                    case_sensitive,
                    whole_word,
                    backward,
                    wrap,
                };
                if replace_all {
                    let rep = replace.unwrap_or_default();
                    let count = self.doc.replace_all(&find, &rep, opts);
                    self.selection_anchor = None;
                    self.preferred_x_wpu = None;
                    self.sync_render_selection();
                    Ok(serde_json::json!({
                        "ok": true,
                        "replacements": count,
                        "cursor": self.doc.cursor(),
                        "token_count": self.doc.tokens().len(),
                    }))
                } else {
                    let start = if let Some((lo, hi)) = self.normalized_selection() {
                        if backward { lo } else { hi }
                    } else {
                        self.doc.cursor()
                    };
                    if let Some((lo, hi)) = self.doc.find_text(&find, start, opts) {
                        if let Some(rep) = replace {
                            let (ns, ne) = self.doc.replace_range_with_text(lo, hi, &rep);
                            self.selection_anchor = None;
                            self.preferred_x_wpu = None;
                            self.sync_render_selection();
                            Ok(serde_json::json!({
                                "ok": true,
                                "found": true,
                                "replaced": true,
                                "span": [ns, ne],
                                "cursor": self.doc.cursor(),
                            }))
                        } else {
                            self.selection_anchor = Some(lo);
                            self.doc.set_cursor(hi);
                            self.preferred_x_wpu = None;
                            self.sync_render_selection();
                            Ok(serde_json::json!({
                                "ok": true,
                                "found": true,
                                "replaced": false,
                                "span": [lo, hi],
                                "cursor": self.doc.cursor(),
                            }))
                        }
                    } else {
                        Ok(serde_json::json!({
                            "ok": true,
                            "found": false,
                            "replaced": false,
                        }))
                    }
                }
            }
            Command::ConvertCase { mode, start, end } => {
                let cm = match mode.to_ascii_lowercase().as_str() {
                    "upper" | "uppercase" => CaseMode::Upper,
                    "lower" | "lowercase" => CaseMode::Lower,
                    "initial" | "initial_cap" | "title" => CaseMode::InitialCap,
                    other => return Err(format!("unknown case mode '{other}'").into()),
                };
                let (lo, hi) = match (start, end) {
                    (Some(s), Some(e)) => (s, e),
                    _ => self
                        .normalized_selection()
                        .unwrap_or_else(|| self.doc.word_bounds_at(self.doc.cursor())),
                };
                let changed = self.doc.convert_case_range(lo, hi, cm);
                Ok(serde_json::json!({
                    "ok": true,
                    "changed": changed,
                    "span": [lo, hi],
                }))
            }
            Command::SetDocumentSummary {
                descriptive_name,
                descriptive_type,
                creation_date,
                revision_date,
                author,
                typist,
                subject,
                account,
                keywords,
                abstract_text,
            } => {
                let mut sum = self.doc.document_summary().unwrap_or_default();
                if let Some(v) = descriptive_name {
                    sum.descriptive_name = v;
                }
                if let Some(v) = descriptive_type {
                    sum.descriptive_type = v;
                }
                if let Some(v) = creation_date {
                    sum.creation_date = Some(v);
                }
                if let Some(v) = revision_date {
                    sum.revision_date = Some(v);
                }
                if let Some(v) = author {
                    sum.author = v;
                }
                if let Some(v) = typist {
                    sum.typist = v;
                }
                if let Some(v) = subject {
                    sum.subject = v;
                }
                if let Some(v) = account {
                    sum.account = v;
                }
                if let Some(v) = keywords {
                    sum.keywords = v;
                }
                if let Some(v) = abstract_text {
                    sum.abstract_text = v;
                }
                let pid = self.doc.set_document_summary(&sum);
                Ok(serde_json::json!({
                    "ok": true,
                    "pid": pid,
                    "summary": sum,
                }))
            }
            Command::GetDocumentSummary => {
                let sum: Option<DocumentSummary> = self.doc.document_summary();
                Ok(serde_json::json!({
                    "ok": true,
                    "summary": sum,
                }))
            }
            Command::SetPreferences { prefs } => {
                self.preferences = prefs;
                self.config.apply_preferences(&self.preferences);
                Ok(serde_json::json!({
                    "ok": true,
                    "preferences": self.preferences,
                }))
            }
            Command::GetPreferences => Ok(serde_json::json!({
                "ok": true,
                "preferences": self.preferences,
            })),
            Command::SavePreferences { path } => {
                let ini = self.preferences.to_ini_string();
                Self::ensure_parent_dir(&path)?;
                wp_core::atomic_write(&path, ini.as_bytes())?;
                Ok(serde_json::json!({
                    "ok": true,
                    "path": path,
                    "bytes": ini.len(),
                    "sha256": sha256_hex(ini.as_bytes()),
                }))
            }
            Command::LoadPreferences { path } => {
                let raw = fs::read_to_string(&path)?;
                let prefs = Preferences::from_ini_str(&raw)?;
                self.preferences = prefs;
                self.config.apply_preferences(&self.preferences);
                Ok(serde_json::json!({
                    "ok": true,
                    "path": path,
                    "preferences": self.preferences,
                }))
            }
            Command::SetTabSet {
                relative,
                origin_wpu,
                stops,
                repeat_every_wpu,
            } => {
                let mut parsed_stops = Vec::new();
                for s in stops {
                    let align = match s.align.to_ascii_lowercase().as_str() {
                        "left" | "l" => TabAlign::Left,
                        "center" | "c" => TabAlign::Center,
                        "right" | "r" => TabAlign::Right,
                        "decimal" | "d" => TabAlign::Decimal,
                        other => return Err(format!("unknown tab align '{other}'").into()),
                    };
                    parsed_stops.push(TabStop {
                        pos_wpu: s.pos_wpu,
                        align,
                        dot_leader: s.dot_leader,
                    });
                }
                if let Some(step) = repeat_every_wpu.filter(|&v| v > 0) {
                    let mut p = step;
                    while p <= 14_400 {
                        if !parsed_stops.iter().any(|s| s.pos_wpu == p) {
                            parsed_stops.push(TabStop {
                                pos_wpu: p,
                                align: TabAlign::Left,
                                dot_leader: false,
                            });
                        }
                        match p.checked_add(step) {
                            Some(n) => p = n,
                            None => break,
                        }
                    }
                }
                parsed_stops.sort_by_key(|s| s.pos_wpu);
                let def = TabSetDef {
                    relative,
                    origin_wpu,
                    stops: parsed_stops,
                };
                self.doc.insert_tab_set(&def);
                Ok(serde_json::json!({ "ok": true, "tab_set": def }))
            }
            Command::InsertTabAction { action } => {
                let act = match action.to_ascii_lowercase().as_str() {
                    "back_tab" | "backtab" => TabAction::BackTab,
                    "left_tab" | "left" => TabAction::LeftTab { dot_leader: false },
                    "left_tab_dot" | "left_dot" => TabAction::LeftTab { dot_leader: true },
                    "center_tab" => TabAction::CenterTab { dot_leader: false },
                    "center_tab_dot" => TabAction::CenterTab { dot_leader: true },
                    "right_tab" => TabAction::RightTab { dot_leader: false },
                    "right_tab_dot" => TabAction::RightTab { dot_leader: true },
                    "decimal_tab" | "decimal" => TabAction::DecimalTab { dot_leader: false },
                    "decimal_tab_dot" | "decimal_dot" => {
                        TabAction::DecimalTab { dot_leader: true }
                    }
                    "left_indent" | "indent" => TabAction::LeftIndent,
                    "double_indent" => TabAction::DoubleIndent,
                    "center_on_margins" | "center" => TabAction::CenterOnMargins {
                        dot_leader: false,
                    },
                    "center_on_margins_dot" | "center_dot" => TabAction::CenterOnMargins {
                        dot_leader: true,
                    },
                    "flush_right" | "right" => TabAction::FlushRight { dot_leader: false },
                    "flush_right_dot" | "right_dot" => TabAction::FlushRight { dot_leader: true },
                    other => return Err(format!("unknown tab action '{other}'").into()),
                };
                self.doc.insert_tab_action(act);
                Ok(serde_json::json!({ "ok": true, "action": action }))
            }
            Command::InsertHangingIndent => {
                self.doc.insert_hanging_indent();
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::SetDecimalAlignChar { ch } => {
                let c = ch
                    .chars()
                    .next()
                    .ok_or_else(|| "decimal align char must be non-empty".to_string())?;
                self.doc.insert_decimal_align_char(c);
                Ok(serde_json::json!({ "ok": true, "ch": c.to_string() }))
            }
            Command::SetDotLeader { ch, spaces } => {
                let c = ch
                    .chars()
                    .next()
                    .ok_or_else(|| "dot leader char must be non-empty".to_string())?;
                self.doc.insert_dot_leader(c, spaces);
                Ok(serde_json::json!({ "ok": true, "ch": c.to_string(), "spaces": spaces }))
            }
            Command::SetHyphenation { enabled } => {
                self.doc.insert_hyphenation(enabled);
                Ok(serde_json::json!({ "ok": true, "enabled": enabled }))
            }
            Command::SetHzone {
                left_pct,
                right_pct,
            } => {
                let lp = left_pct.unwrap_or(10);
                let rp = right_pct.unwrap_or(4);
                self.doc.insert_hzone(lp, rp);
                Ok(serde_json::json!({ "ok": true, "left_pct": lp, "right_pct": rp }))
            }
            Command::InsertSoftHyphen => {
                self.doc.insert_soft_hyphen();
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::InsertHardHyphen => {
                self.doc.insert_hard_hyphen();
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::InsertHyphenationSoftReturn => {
                self.doc.insert_hyphenation_soft_return();
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::InsertCancelHyphenation => {
                self.doc.insert_cancel_hyphenation();
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::SetWidowOrphan { enabled } => {
                self.doc.insert_widow_orphan(enabled);
                Ok(serde_json::json!({ "ok": true, "enabled": enabled }))
            }
            Command::InsertCondEop { lines } => {
                self.doc.insert_cond_eop(lines);
                Ok(serde_json::json!({ "ok": true, "lines": lines }))
            }
            Command::SetBlockProtect { on } => {
                self.doc.insert_block_protect(on);
                Ok(serde_json::json!({ "ok": true, "on": on }))
            }
            Command::SetCenterPage { mode } => {
                let m = match mode.to_ascii_lowercase().as_str() {
                    "current_on" | "current" => CenterPageMode::CurrentOn,
                    "current_off" => CenterPageMode::CurrentOff,
                    "pages_on" | "pages" => CenterPageMode::PagesOn,
                    "pages_off" | "off" => CenterPageMode::PagesOff,
                    other => return Err(format!("unknown center_page mode '{other}'").into()),
                };
                self.doc.insert_center_page(m);
                Ok(serde_json::json!({ "ok": true, "mode": mode }))
            }
            Command::File(command) => {
                let done = command.run(self)?;
                self.sync_render_selection();
                Ok(done)
            }
            Command::Format(command) => {
                let done = command.run(&mut self.doc)?;
                self.sync_render_selection();
                Ok(done)
            }
            Command::Tools(command) => {
                let done = command.run(self)?;
                self.sync_render_selection();
                Ok(done)
            }
            Command::Edit(command) => Ok(self.run_edit(command)?),
            Command::Graphics(command) => {
                let done = command.run(&mut self.doc)?;
                self.sync_render_selection();
                Ok(done)
            }
            Command::InsertOverstrike { chars } => {
                self.delete_active_selection();
                self.doc.insert_overstrike(&chars);
                Ok(serde_json::json!({ "ok": true, "chars": chars }))
            }
            Command::InsertAdvance { kind, amount_wpu } => {
                let k = match kind.to_ascii_lowercase().as_str() {
                    "left" => AdvanceKind::Left,
                    "right" => AdvanceKind::Right,
                    "from_left_edge" | "hpos" => AdvanceKind::FromLeftEdge,
                    "up" => AdvanceKind::Up,
                    "down" => AdvanceKind::Down,
                    "from_top_edge" | "vpos" => AdvanceKind::FromTopEdge,
                    other => return Err(format!("unknown advance kind '{other}'").into()),
                };
                self.doc.insert_advance(k, amount_wpu);
                Ok(serde_json::json!({ "ok": true, "kind": kind, "amount_wpu": amount_wpu }))
            }
            Command::InsertDelayCodes {
                pages,
                margin_left_wpu,
                margin_right_wpu,
                justification,
                center_page,
                hyphenation,
                text,
            } => {
                let mut deferred = Vec::new();
                if let Some(ml) = margin_left_wpu {
                    deferred.push(Token::MarginLeft(Wpu(ml)));
                }
                if let Some(mr) = margin_right_wpu {
                    deferred.push(Token::MarginRight(Wpu(mr)));
                }
                if let Some(j) = justification {
                    let jcode = match j.to_ascii_lowercase().as_str() {
                        "left" => 0,
                        "full" => 1,
                        "center" => 2,
                        "right" => 3,
                        "all" => 4,
                        other => return Err(format!("unknown justification '{other}'").into()),
                    };
                    deferred.push(Token::RawVariable(RawVariableFunction::justification(jcode)));
                }
                if let Some(cp) = center_page {
                    let m = match cp.to_ascii_lowercase().as_str() {
                        "current_on" | "current" => CenterPageMode::CurrentOn,
                        "current_off" => CenterPageMode::CurrentOff,
                        "pages_on" | "pages" => CenterPageMode::PagesOn,
                        "pages_off" | "off" => CenterPageMode::PagesOff,
                        other => return Err(format!("unknown center_page mode '{other}'").into()),
                    };
                    deferred.push(Token::RawVariable(RawVariableFunction::center_page_code(m)));
                }
                if let Some(h) = hyphenation {
                    deferred.push(Token::RawVariable(RawVariableFunction::hyphenation_code(h)));
                }
                if let Some(t) = text {
                    for ch in t.chars() {
                        deferred.push(Token::Char(ch));
                    }
                }
                let pid = self.doc.insert_delay_codes(pages, &deferred);
                Ok(serde_json::json!({ "ok": true, "pages": pages, "pid": pid }))
            }
            Command::InsertWpChar { set, char_num } => {
                self.doc.insert_wp_char(set, char_num);
                let ch = wp_core::wp_extended_char_to_unicode(set, char_num);
                Ok(serde_json::json!({
                    "ok": true,
                    "set": set,
                    "char_num": char_num,
                    "unicode": ch.map(|c| c.to_string()),
                }))
            }
            Command::InsertFootnote { text } => {
                let toks = wp_core::text_with_numbers(&text);
                let pid = self.doc.insert_footnote(&toks);
                Ok(serde_json::json!({ "ok": true, "pid": pid }))
            }
            Command::InsertEndnote { text } => {
                let toks = wp_core::text_with_numbers(&text);
                let pid = self.doc.insert_endnote(&toks);
                Ok(serde_json::json!({ "ok": true, "pid": pid }))
            }
            Command::EditNoteSubdoc { pid, text } => {
                let toks = wp_core::text_with_numbers(&text);
                let ok = self.doc.edit_note_subdoc(pid, &toks);
                Ok(serde_json::json!({ "ok": ok, "pid": pid }))
            }
            Command::GetChart { token_index } => {
                let chart = self.doc.box_chart(token_index).ok_or("no chart at that token")?;
                Ok(serde_json::json!({ "ok": true, "chart": chart }))
            }
            Command::SetChart { token_index, chart } => {
                // What WP set and wordexact has no name for stays.
                let old = self.doc.box_chart(token_index).ok_or("no chart at that token")?;
                let chart = wp_core::ChartSpec { wp_settings: old.wp_settings, ..chart };
                let ok = self.doc.set_box_picture(token_index, Some(&chart.to_wpg2_bytes()));
                Ok(serde_json::json!({ "ok": ok }))
            }
            Command::SetWebStyle { custom_html } => {
                let at = self.doc.cursor();
                let ok = self.doc.set_web_style(custom_html, at, at);
                Ok(serde_json::json!({ "ok": ok }))
            }
            Command::SetWebPageProperties { title, base, background } => {
                let now = self.doc.web_colors().filter(|_| self.doc.is_web_page()).ok_or("no page of the Web")?;
                self.doc.set_web_title(title.as_deref(), &base);
                self.doc.set_web_colors(&wp_core::web_page::WebColors { background: background.unwrap_or(now.background), ..now });
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::SpeedFormat { look, clear } => {
                let look = wp_core::document::table_styles::TABLE_LOOKS.get(look).ok_or("no such look")?;
                let ok = self.doc.set_table_look(look, clear);
                Ok(serde_json::json!({ "ok": ok }))
            }
            Command::QuickSum => {
                let formula = self.doc.quick_sum_formula().ok_or("no numbers above or to the left")?;
                let ok = self.doc.set_table_cell_formula(None, None, &formula, wp_core::CellNumberFormat::General);
                Ok(serde_json::json!({ "ok": ok, "formula": formula }))
            }
            Command::OutlineFamily { action, levels } => {
                use OutlineFamilyAction as A;
                let ok = match action {
                    A::Hide => self.doc.hide_outline_family(),
                    A::Show => self.doc.show_outline_family(),
                    A::Up => self.doc.move_outline_family(true),
                    A::Down => self.doc.move_outline_family(false),
                    A::BodyText => self.doc.toggle_outline_body_text(),
                    A::Levels => self.doc.show_outline_levels(levels),
                };
                Ok(serde_json::json!({ "ok": ok }))
            }
            Command::GetDrawing { token_index } => {
                let drawing = self.doc.box_drawing(token_index).ok_or("no drawing at that token")?;
                Ok(serde_json::json!({ "ok": true, "drawing": drawing }))
            }
            Command::SetDrawing { token_index, drawing } => {
                let ok = self.doc.set_box_picture(token_index, Some(&drawing.to_wpg2_bytes()));
                Ok(serde_json::json!({ "ok": ok }))
            }
            Command::GetPartText { token_index } => {
                let (kind, text) = self.doc.part_text(token_index).ok_or("no editable part at that token")?;
                let caption = self.doc.caption_text(token_index);
                Ok(serde_json::json!({ "ok": true, "kind": format!("{kind:?}"), "text": text, "caption": caption }))
            }
            Command::SetPartText { token_index, text } => {
                let ok = self.doc.set_part_text(token_index, &text);
                Ok(serde_json::json!({ "ok": ok }))
            }
            Command::ChangeBox { token_index, x_offset_wpu, y_offset_wpu, width_wpu, height_wpu, caption } => {
                let mut ok = self.doc.change_box(token_index, |b| {
                    b.h_offset = x_offset_wpu.unwrap_or(b.h_offset);
                    b.v_offset = y_offset_wpu.unwrap_or(b.v_offset);
                    b.width = width_wpu.map_or(b.width, |w| (0, w));
                    b.height = height_wpu.map_or(b.height, |h| (0, h));
                });
                if let Some(caption) = caption {
                    ok = ok && self.doc.set_box_caption(token_index, &caption);
                }
                Ok(serde_json::json!({ "ok": ok }))
            }
            Command::InsertEndnotePlacement { restart_numbering } => {
                self.doc.insert_endnote_placement(restart_numbering);
                Ok(serde_json::json!({ "ok": true, "restart_numbering": restart_numbering }))
            }
            Command::SetNoteNumber { kind, value } => {
                let k = parse_note_kind(&kind)?;
                self.doc.set_note_number(k, value);
                Ok(serde_json::json!({ "ok": true, "value": value }))
            }
            Command::SetNoteMethod { kind, method, characters } => {
                let k = parse_note_kind(&kind)?;
                let m = match method.as_str() {
                    "characters" => wp_core::NoteNumbering::characters(characters.chars())
                        .ok_or("no characters are given")?,
                    _ => parse_page_method(&method)?.into(),
                };
                self.doc.set_note_method(k, m);
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::SetFootnoteOptions {
                restart_each_page,
                separator_width_wpu,
                space_between_notes_wpu,
            } => {
                self.doc.set_footnote_options(FootnoteOptions {
                    restart_each_page,
                    separator_width_wpu,
                    space_between_notes_wpu,
                    ..FootnoteOptions::default()
                });
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::InsertWatermark {
                kind,
                occurrence,
                text,
                shading_pct,
            } => {
                let k = parse_wmk_kind(&kind)?;
                let occ = parse_occ(&occurrence)?;
                let toks = wp_core::text_with_numbers(&text);
                let pid = self.doc.insert_watermark(k, occ, &toks, shading_pct.or(Some(25)));
                Ok(serde_json::json!({ "ok": true, "pid": pid }))
            }
            Command::DiscontinueWatermark { kind } => {
                let k = parse_wmk_kind(&kind)?;
                self.doc.discontinue_watermark(k);
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::InsertComment { text } => {
                let toks = wp_core::text_with_numbers(&text);
                let pid = self.doc.insert_comment(&toks);
                Ok(serde_json::json!({ "ok": true, "pid": pid }))
            }
            Command::EditComment { pid, text } => {
                let toks = wp_core::text_with_numbers(&text);
                let ok = self.doc.edit_comment(pid, &toks);
                Ok(serde_json::json!({ "ok": ok, "pid": pid }))
            }
            Command::ConvertCommentToText { token_index } => {
                let ok = self.doc.convert_comment_to_text(token_index);
                Ok(serde_json::json!({ "ok": ok }))
            }
            Command::InsertBookmark { name } => {
                let pid = self.doc.insert_bookmark(&name);
                Ok(serde_json::json!({ "ok": true, "pid": pid, "name": name }))
            }
            Command::InsertSelectedBookmark { name, start, end } => {
                let pid = self.doc.insert_selected_bookmark(&name, start, end);
                Ok(serde_json::json!({
                    "ok": true,
                    "pid": pid,
                    "name": name,
                }))
            }
            Command::SetQuickmark => {
                let pid = self.doc.set_quickmark();
                Ok(serde_json::json!({ "ok": true, "pid": pid }))
            }
            Command::GotoBookmark { name } => {
                let found = self.doc.find_bookmark(&name);
                if let Some(p) = found {
                    self.selection_anchor = None;
                    self.doc.set_cursor(p);
                }
                Ok(serde_json::json!({ "ok": found.is_some(), "cursor": self.doc.cursor() }))
            }
            Command::FindQuickmark => {
                let found = self.doc.find_quickmark();
                if let Some(p) = found {
                    self.selection_anchor = None;
                    self.doc.set_cursor(p);
                }
                Ok(serde_json::json!({ "ok": found.is_some(), "cursor": self.doc.cursor() }))
            }
            Command::DeleteBookmark { name } => {
                let ok = self.doc.delete_bookmark(&name);
                Ok(serde_json::json!({ "ok": ok }))
            }
            Command::InsertHyperlink {
                target,
                bookmark,
                label,
                start,
                end,
            } => {
                let def = HyperlinkDef {
                    target,
                    bookmark,
                    };
                if let (Some(s), Some(e)) = (start, end) {
                    self.doc.apply_hyperlink_to_range(&def, s, e);
                } else {
                    let lbl = if label.is_empty() {
                        if !def.target.is_empty() {
                            def.target.as_str()
                        } else {
                            def.bookmark.as_str()
                        }
                    } else {
                        label.as_str()
                    };
                    self.doc.insert_hyperlink(&def, lbl);
                }
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::RemoveHyperlink { pos } => {
                let p = pos.unwrap_or_else(|| self.doc.cursor());
                let ok = self.doc.remove_hyperlink_at(p);
                Ok(serde_json::json!({ "ok": ok }))
            }
            Command::InsertOutlineDefine { preset, style_name } => {
                let p = OutlinePreset::from_name(&preset)
                    .ok_or_else(|| format!("unknown outline preset '{preset}'"))?;
                let pid = self.doc.insert_outline_define(p, style_name.as_deref());
                Ok(serde_json::json!({ "ok": true, "pid": pid }))
            }
            Command::InsertOutlineItem {
                level,
                is_bullet,
                marker,
            } => {
                let m = if marker.is_empty() {
                    if is_bullet {
                        OutlinePreset::bullet_for_level(level).to_string()
                    } else {
                        "1.".to_string()
                    }
                } else {
                    marker
                };
                self.doc.insert_outline_item(level, is_bullet, &m);
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::InsertBulletItem { level } => {
                self.doc.insert_bullet_item(level);
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::PromoteOutline => {
                let ok = self.doc.promote_outline_at_cursor();
                Ok(serde_json::json!({ "ok": ok }))
            }
            Command::DemoteOutline => {
                let ok = self.doc.demote_outline_at_cursor();
                Ok(serde_json::json!({ "ok": ok }))
            }
            Command::DefineCounter {
                name,
                levels,
                method,
                initial,
            } => {
                let m = match method {
                    Some(ms) => parse_page_method(&ms)?,
                    None => PageNumberMethod::Arabic,
                };
                let mut init = [1u32; 5];
                if let Some(vals) = initial {
                    for (i, v) in vals.into_iter().take(5).enumerate() {
                        init[i] = v;
                    }
                }
                let pid = self.doc.define_counter(&CounterPacketDef {
                    name,
                    levels: levels.clamp(1, 5),
                    methods: [m; 5],
                    initial_values: init,
                });
                Ok(serde_json::json!({ "ok": true, "pid": pid }))
            }
            Command::InsertCounterOp {
                name,
                level,
                action,
                value,
            } => {
                let act = match action.trim().to_ascii_lowercase().as_str() {
                    "set" => CounterAction::Set {
                        value: value.unwrap_or(1),
                    },
                    "increase" | "inc" => CounterAction::Increase,
                    "decrease" | "dec" => CounterAction::Decrease,
                    "display" | "disp" => CounterAction::Display,
                    "increase_and_display" | "inc_disp" | "inc+disp" => {
                        CounterAction::IncreaseAndDisplay
                    }
                    other => return Err(format!("unknown counter action '{other}'").into()),
                };
                self.doc.insert_counter_op(&name, level.clamp(1, 5), act);
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::MarkToc { level, start, end } => {
                self.doc.mark_toc_range(level.clamp(1, 5), start, end);
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::MarkList { name, start, end } => {
                self.doc.mark_list_range(&name, start, end);
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::InsertDefList { name, format } => {
                let format = parse_toc_fmt(format.as_deref())?;
                self.doc.insert_def_list(&DefList { name, format });
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::InsertIndexMark {
                heading,
                subheading,
            } => {
                self.doc.insert_index_mark(&heading, &subheading);
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::InsertToaFull {
                section,
                short_form,
                full_text,
            } => {
                let toks = wp_core::text_with_numbers(&full_text);
                let pid = self.doc.insert_toa_full(&section.name(), &short_form, &toks);
                Ok(serde_json::json!({ "ok": true, "pid": pid }))
            }
            Command::InsertToaShort { short_form } => {
                self.doc.insert_toa_short(&short_form);
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::InsertCrossRefTarget { name } => {
                self.doc.insert_cross_ref_target(&name);
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::InsertCrossRef {
                kind,
                counter_name,
                target,
            } => {
                let ck = match kind.trim().to_ascii_lowercase().as_str() {
                    "page" => CrossRefKind::Page,
                    "secondary_page" => CrossRefKind::SecondaryPage,
                    "chapter" => CrossRefKind::Chapter,
                    "volume" => CrossRefKind::Volume,
                    "paragraph" | "paragraph_number" => CrossRefKind::ParagraphNumber,
                    "footnote" | "footnote_number" => CrossRefKind::FootnoteNumber,
                    "endnote" | "endnote_number" => CrossRefKind::EndnoteNumber,
                    "counter" => CrossRefKind::Counter(counter_name.unwrap_or_default()),
                    "box" => CrossRefKind::Box(counter_name.unwrap_or_default()),
                    other => return Err(format!("unknown cross-ref kind '{other}'").into()),
                };
                self.doc.insert_cross_ref(&ck, &target);
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::InsertDefToc {
                num_levels,
                format,
                wrap_last_level,
            } => {
                let fmt = parse_toc_fmt(format.as_deref())?;
                self.doc.insert_def_toc(&DefToc {
                    num_levels: num_levels.clamp(1, 5),
                    formats: [fmt; 5],
                    wrap_last_level,
                });
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::InsertDefIndex { format } => {
                let fmt = parse_toc_fmt(format.as_deref())?;
                self.doc.insert_def_index(fmt);
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::InsertDefToa {
                section,
                format,
                underlining_allowed,
                combine,
            } => {
                let fmt = parse_toc_fmt(format.as_deref())?;
                self.doc.insert_def_toa(&DefToa {
                    section: section.name(),
                    format: fmt,
                    underlining_allowed,
                    combine,
                });
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::Generate { save_subdocuments, links } => {
                let opts = LayoutOptions {
                    enable_kerning: self.config.enable_kerning,
                    size_ratios: self.config.size_ratios,
                    ..LayoutOptions::default()
                };
                let dir = crate::tools_commands::document_directory(self);
                let (report, missing) =
                    wp_core::generate::generate_document_as(
                        &mut self.doc, self.renderer.catalog(), &opts, dir.as_deref(),
                        wp_core::generate::GenerateOptions { save_subdocuments, links },
                    );
                let mut done = serde_json::json!({ "ok": true, "report": report });
                if !missing.is_empty() {
                    done["concordance_not_found"] = missing.into();
                }
                Ok(done)
            }
            Command::InsertSubdocLink { path } => {
                self.doc.insert_subdoc_link(&path);
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::ExpandMaster { base_dir } => {
                let dir = base_dir
                    .or_else(|| {
                        self.doc_path
                            .as_deref()
                            .and_then(|s| Path::new(s).parent().map(Path::to_path_buf))
                    })
                    .unwrap_or_else(|| PathBuf::from("."));
                let rep = expand_master_document(&mut self.doc, &dir)?;
                Ok(serde_json::json!({ "ok": true, "report": rep }))
            }
            Command::CondenseMaster {
                base_dir,
                save_subdocs,
                overwrite_changed,
                discard_unsaved,
            } => {
                let dir = base_dir
                    .or_else(|| {
                        self.doc_path
                            .as_deref()
                            .and_then(|s| Path::new(s).parent().map(Path::to_path_buf))
                    })
                    .unwrap_or_else(|| PathBuf::from("."));
                let rep = condense_master_document_with(
                    &mut self.doc,
                    &dir,
                    CondenseOptions { save_subdocs, overwrite_changed, discard_unsaved, ..Default::default() },
                )?;
                Ok(serde_json::json!({ "ok": true, "report": rep }))
            }
            Command::CompareWith {
                original,
                granularity,
                mark_moved_text,
            } => {
                let bytes = fs::read(&original)?;
                let orig = Document::from_wpd_bytes(&bytes)?;
                let gran = match granularity {
                    Some(g) => CompareGranularity::from_name(&g)
                        .ok_or_else(|| format!("unknown granularity '{g}'"))?,
                    None => CompareGranularity::Word,
                };
                let (marked, summary) = compare_documents(
                    &orig,
                    &self.doc,
                    CompareOptions {
                        granularity: gran,
                        mark_moved_text,
                    },
                );
                let new_prefix = marked.wpd_prefix().cloned();
                let new_body = marked.tokens().to_vec();
                if let Some(p) = new_prefix {
                    self.doc.replace_wpd_prefix_and_body(p, new_body);
                } else {
                    self.doc.replace_body_tokens_preserving_prefix(new_body);
                }
                Ok(serde_json::json!({ "ok": true, "summary": summary }))
            }
            Command::RemoveCompareMarkings { mode } => {
                let m = match mode {
                    Some(s) => RemoveMarkingsMode::from_name(&s)
                        .ok_or_else(|| format!("unknown remove_compare_markings mode '{s}'"))?,
                    None => RemoveMarkingsMode::RemoveRedlineAndStrikeout,
                };
                remove_compare_markings(&mut self.doc, m);
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::InsertImageBox {
                path,
                bytes_hex,
                synthetic,
                def,
                caption,
            } => {
                let bytes = if let Some(p) = path {
                    fs::read(&p)?
                } else if let Some(hx) = bytes_hex {
                    decode_hex_str(&hx)?
                } else if let Some(kind) = synthetic {
                    synthetic_graphic_bytes(&kind)?
                } else {
                    return Err("insert_image_box requires path, bytes_hex, or synthetic".into());
                };
                let cap_toks: Option<Vec<Token>> = caption
                    .filter(|s| !s.is_empty())
                    .map(|s| s.chars().map(Token::Char).collect());
                let pid = self
                    .doc
                    .insert_image_box(&bytes, def, cap_toks.as_deref())?;
                Ok(serde_json::json!({ "ok": true, "content_pid": pid }))
            }
            Command::InsertTextBox { text, def, caption } => {
                let mut body = Vec::new();
                for (i, line) in text.split('\n').enumerate() {
                    if i > 0 {
                        body.push(Token::HardReturn);
                    }
                    for ch in line.chars().filter(|&c| c != '\r') {
                        body.push(Token::Char(ch));
                    }
                }
                let cap_toks: Option<Vec<Token>> = caption
                    .filter(|s| !s.is_empty())
                    .map(|s| s.chars().map(Token::Char).collect());
                let pid = self.doc.insert_text_box(&body, def, cap_toks.as_deref());
                Ok(serde_json::json!({ "ok": true, "content_pid": pid }))
            }
            Command::InsertVectorBox { scene, def, caption } => {
                let cap_toks: Option<Vec<Token>> = caption
                    .filter(|s| !s.is_empty())
                    .map(|s| s.chars().map(Token::Char).collect());
                let pid = self.doc.insert_vector_box(&scene, def, cap_toks.as_deref());
                Ok(serde_json::json!({ "ok": true, "content_pid": pid }))
            }
            Command::InsertChartBox { chart, def, caption } => {
                let cap_toks: Option<Vec<Token>> = caption
                    .filter(|s| !s.is_empty())
                    .map(|s| s.chars().map(Token::Char).collect());
                let pid = self.doc.insert_chart_box(&chart, def, cap_toks.as_deref());
                Ok(serde_json::json!({ "ok": true, "content_pid": pid }))
            }
            Command::InsertEquationBox {
                source,
                def,
                inline,
                caption,
            } => {
                let cap_toks: Option<Vec<Token>> = caption
                    .filter(|s| !s.is_empty())
                    .map(|s| s.chars().map(Token::Char).collect());
                let pid = self
                    .doc
                    .insert_equation_box(&source, def, inline, cap_toks.as_deref());
                Ok(serde_json::json!({ "ok": true, "content_pid": pid }))
            }
            Command::InsertGraphicsLine {
                vertical,
                x_wpu,
                y_wpu,
                length_wpu,
                thickness_wpu,
                rgb,
            } => {
                let line = wp_core::native_graphics::LineSpec::new(vertical, (x_wpu, y_wpu), length_wpu, thickness_wpu, rgb);
                self.doc.insert_graphics_line(&line);
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::TableMoveCell {
                dir,
                auto_append_row,
            } => {
                let ok = match dir.trim().to_ascii_lowercase().as_str() {
                    "prev" | "previous" | "back" => self.doc.table_move_prev_cell(),
                    _ => self.doc.table_move_next_cell(auto_append_row),
                };
                Ok(serde_json::json!({ "ok": ok, "cursor": self.doc.cursor() }))
            }
            Command::TableInsertRow { above } => {
                let ok = self.doc.insert_table_row(above);
                Ok(self.table_outcome(ok, "table_insert_row"))
            }
            Command::TableDeleteRow => {
                let ok = self.doc.delete_table_row();
                Ok(self.table_outcome(ok, "table_delete_row"))
            }
            Command::TableInsertCol { left } => {
                let ok = self.doc.insert_table_col(left);
                Ok(self.table_outcome(ok, "table_insert_col"))
            }
            Command::TableDeleteCol => {
                let ok = self.doc.delete_table_col();
                Ok(self.table_outcome(ok, "table_delete_col"))
            }
            Command::TableMergeCells { r0, c0, r1, c1 } => {
                let ok = self.doc.merge_table_cells(r0, c0, r1, c1);
                Ok(self.table_outcome(ok, "table_merge_cells"))
            }
            Command::TableSplitCell {
                split_cols,
                split_rows,
            } => {
                let ok = self.doc.split_table_cell(split_cols, split_rows);
                Ok(self.table_outcome(ok, "table_split_cell"))
            }
            Command::TableSetProMeta { meta } => {
                let ok = self.doc.set_table_pro_meta(meta);
                Ok(self.table_outcome(ok, "table_set_pro_meta"))
            }
            Command::TableSetRowHeader { is_header } => {
                let ok = self.doc.set_table_row_header(is_header);
                Ok(self.table_outcome(ok, "table_set_row_header"))
            }
            Command::TableSetFormat { format } => {
                let ok = self.doc.set_table_format(&format);
                Ok(self.table_outcome(ok, "table_set_format"))
            }
            Command::TableSetRowFormat { row, format } => {
                let ok = self.doc.set_table_row_format(row, &format);
                Ok(self.table_outcome(ok, "table_set_row_format"))
            }
            Command::TableSetColumnFormat { col, format } => {
                let ok = self.doc.set_table_column_format(col, &format);
                Ok(self.table_outcome(ok, "table_set_column_format"))
            }
            Command::TableGetFormat => Ok(serde_json::json!({
                "ok": self.doc.is_in_table(),
                "row": self.doc.table_row_format(None),
                "column": self.doc.table_column_format(None),
                "cell": self.doc.table_cell_style(None, None),
            })),
            Command::TableSetCellStyle { row, col, style } => {
                let ok = self.doc.set_table_cell_style(row, col, style);
                Ok(self.table_outcome(ok, "table_set_cell_style"))
            }
            Command::TableSetCellFormula {
                row,
                col,
                formula,
                num_format,
            } => {
                let ok = self
                    .doc
                    .set_table_cell_formula(row, col, &formula, num_format);
                Ok(self.table_outcome(ok, "table_set_cell_formula"))
            }
            Command::InsertFloatingCell {
                name,
                formula,
                num_format,
            } => {
                self.doc.insert_floating_cell(&name, &formula, num_format);
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::RecalculateTables => {
                let rep = self.doc.recalculate_tables();
                Ok(serde_json::json!({ "ok": true, "report": rep }))
            }
            Command::SpellCheck => {
                let issues = self.renderer.spell_dictionary().check_document(&self.doc);
                let arr: Vec<serde_json::Value> = issues
                    .into_iter()
                    .map(|iss| {
                        serde_json::json!({
                            "start": iss.start_tok,
                            "end": iss.end_tok,
                            "word": iss.word,
                            "kind": format!("{:?}", iss.kind),
                            "suggestions": iss.suggestions,
                        })
                    })
                    .collect();
                Ok(serde_json::json!({
                    "ok": true,
                    "issue_count": arr.len(),
                    "issues": arr,
                }))
            }
            Command::SpellReplace {
                start,
                end,
                replacement,
            } => {
                let lo = start.max(self.doc.min_cursor()).min(self.doc.tokens().len());
                let hi = end.max(lo).min(self.doc.tokens().len());
                self.doc.replace_range_with_text(lo, hi, &replacement);
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::SpellAddWord { word } => {
                let added = self.renderer.spell_dictionary_mut().add_user_word(&word);
                Ok(serde_json::json!({ "ok": true, "added": added }))
            }
            Command::SpellLoadDict { dic_path, aff_path } => {
                let dic_bytes = fs::read(&dic_path)?;
                let dic_txt = String::from_utf8_lossy(&dic_bytes);
                let aff_txt = match aff_path {
                    Some(ap) => Some(fs::read_to_string(ap)?),
                    None => None,
                };
                let loaded = self
                    .renderer
                    .spell_dictionary_mut()
                    .load_hunspell_dic_aff(&dic_txt, aff_txt.as_deref());
                Ok(serde_json::json!({ "ok": true, "loaded": loaded }))
            }
            Command::SetSpellAsYouGo { enabled } => {
                self.config.show_spell_as_you_go = enabled;
                Ok(serde_json::json!({ "ok": true, "enabled": enabled }))
            }
            Command::QuickCorrectAdd { from, to } => {
                self.quick_correct.add_entry(&from, &to);
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::QuickCorrectApply => {
                let was_enabled = self.quick_correct.options.enabled;
                self.quick_correct.options.enabled = true;
                let replaced = self.quick_correct.apply_to_document(&mut self.doc);
                self.quick_correct.options.enabled = was_enabled;
                Ok(serde_json::json!({ "ok": true, "replaced": replaced }))
            }
            Command::SetQuickCorrect { enabled } => {
                self.quick_correct.options.enabled = enabled;
                Ok(serde_json::json!({ "ok": true, "enabled": enabled }))
            }
            Command::ThesaurusLookup { word } => {
                let entries: Vec<serde_json::Value> = self
                    .thesaurus
                    .lookup(&word)
                    .into_iter()
                    .map(|e| {
                        serde_json::json!({
                            "headword": e.headword,
                            "pos": e.pos,
                            "gloss": e.gloss,
                            "synonyms": e.synonyms,
                            "antonyms": e.antonyms,
                        })
                    })
                    .collect();
                Ok(serde_json::json!({ "ok": true, "entries": entries }))
            }
            Command::InsertMergeField { name } => {
                self.doc.insert_merge_field(&name);
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::SetMergeFile { kind, data_file } => {
                use merge_codes::MergeFileKind as Kind;
                let kind = match kind.as_str() {
                    "form" => Some(Kind::Form),
                    "data" => Some(Kind::TextData),
                    "table_data" => Some(Kind::TableData),
                    "none" => None,
                    other => return Err(format!("unknown kind of merge file '{other}'").into()),
                };
                self.doc.set_merge_file(kind, data_file.as_deref());
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::InsertMergeEndField => {
                self.doc.insert_merge_end_field();
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::InsertMergeEndRecord => {
                self.doc.insert_merge_end_record();
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::InsertMergeFieldNames { names } => {
                let refs: Vec<&str> = names.iter().map(String::as_str).collect();
                self.doc.insert_merge_field_names(&refs);
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::InsertMergeCode { kind, arg } => {
                let command = merge_codes::merge_command_by_name(&kind.replace('_', ""))
                    .ok_or_else(|| format!("unknown merge code kind '{kind}'"))?;
                self.doc.insert_merge_command(command, &arg);
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::ExecuteMailMerge {
                data_path,
                out_path,
                fixed_date,
                keep_blank_lines,
                delimiter,
                selection,
                copies,
                separate_pages,
                macro_folder,
            } => {
                let bytes = fs::read(&data_path)?;
                let mut conv_prefs = self.preferences.convert.clone();
                if let Some(d) = delimiter {
                    conv_prefs.field_delimiter = d;
                }
                let ds = wp_core::MergeDataSource::from_file_bytes(&bytes, Some(&data_path), &conv_prefs);
                let opts = wp_core::MergeOptions {
                    remove_blank_lines_from_empty_fields: !keep_blank_lines,
                    fixed_date: fixed_date.or_else(|| self.fixed_date.clone()),
                    selection,
                    copies_per_record: copies.unwrap_or(1).clamp(1, 999),
                    separate_pages: separate_pages.unwrap_or(true),
                    ..wp_core::MergeOptions::default()
                };
                let (merged, report) = match macro_folder {
                    Some(folder) => {
                        let mut host = wp_core::merge_engine::MacroMergeHost(wp_core::merge_engine::FolderMergeHost(folder));
                        wp_core::execute_mail_merge_with_host(&self.doc, &ds, &opts, &mut host)?
                    }
                    None => wp_core::execute_mail_merge(&self.doc, &ds, &opts)?,
                };
                let wpd_bytes = merged.to_wpd_bytes_laid_out();
                let sha = sha256_hex(&wpd_bytes);
                if let Some(op) = out_path {
                    Self::ensure_parent_dir(&op)?;
                    wp_core::atomic_write(&op, &wpd_bytes)?;
                } else {
                    self.doc = merged;
                    self.selection_anchor = None;
                }
                Ok(serde_json::json!({
                    "ok": true,
                    "bytes": wpd_bytes.len(),
                    "sha256": sha,
                    "report": report,
                }))
            }
            Command::CreateEnvelope {
                size,
                return_address,
                mailing_address,
                include_postnet,
                append,
            } => {
                let spec = wp_core::EnvelopeSpec {
                    size: wp_core::EnvelopeSize::from_name(size.as_deref().unwrap_or("com10")),
                    return_address,
                    mailing_address,
                    include_postnet,
                    ..wp_core::EnvelopeSpec::default()
                };
                if append {
                    wp_core::append_envelope_to_document(&mut self.doc, &spec);
                } else {
                    self.doc = wp_core::build_envelope_document(&spec);
                    self.selection_anchor = None;
                }
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::InsertDateCode => {
                self.doc.insert_date_code(&self.now());
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::InsertDateFormat { format } => {
                let items = wp_core::dates::date_format_from_text(&format);
                if items.is_empty() {
                    return Err("empty date format".into());
                }
                self.doc.insert_date_format(&items);
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::RefreshDates => {
                let changed = self.doc.refresh_dates(&self.now());
                Ok(serde_json::json!({ "ok": true, "changed": changed }))
            }
            Command::RefreshStyles => {
                let changed = self.doc.refresh_styles();
                Ok(serde_json::json!({ "ok": true, "changed": changed }))
            }
            Command::ListLabelFile { path } => {
                let forms = read_label_file(&path)?;
                let names: Vec<_> = forms.iter().map(|f| &f.name).collect();
                Ok(serde_json::json!({ "ok": true, "labels": names }))
            }
            Command::InsertLabels { preset, file } => {
                let form = match (preset, file) {
                    (Some(name), Some(file)) => {
                        let forms = read_label_file(&file)?;
                        let found = forms.into_iter().find(|f| f.name.eq_ignore_ascii_case(&name));
                        Some(found.ok_or_else(|| format!("no label '{name}' in the file"))?)
                    }
                    (name, _) => name.map(|n| wp_core::LabelPreset::from_name(&n).spec().form()),
                };
                self.doc.insert_labels(form.as_ref());
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::SubdividePage { columns, rows } => {
                self.doc.insert_subdivided_page(columns, rows);
                Ok(serde_json::json!({ "ok": true }))
            }
            Command::CreateLabels { preset, entries } => {
                let lp = wp_core::LabelPreset::from_name(preset.as_deref().unwrap_or("avery5160"));
                self.doc = wp_core::build_labels_document(&lp.spec(), &entries)?;
                self.selection_anchor = None;
                Ok(serde_json::json!({ "ok": true, "entries": entries.len() }))
            }
            Command::SortDocument {
                record_type,
                key_type,
                order,
                field,
                word,
                case_sensitive,
            } => {
                let rt = match record_type
                    .as_deref()
                    .unwrap_or("line")
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "paragraph" | "para" => wp_core::SortRecordType::Paragraph,
                    "merge" | "merge_record" => wp_core::SortRecordType::MergeRecord,
                    "table" | "table_row" => wp_core::SortRecordType::TableRow,
                    _ => wp_core::SortRecordType::Line,
                };
                let kt = match key_type
                    .as_deref()
                    .unwrap_or("alpha")
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "numeric" | "num" => wp_core::SortKeyType::Numeric,
                    _ => wp_core::SortKeyType::Alpha,
                };
                let ord = match order
                    .as_deref()
                    .unwrap_or("asc")
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "desc" | "descending" => wp_core::SortOrder::Descending,
                    _ => wp_core::SortOrder::Ascending,
                };
                let opts = wp_core::SortOptions {
                    record_type: rt,
                    keys: vec![wp_core::SortKey {
                        key_type: kt,
                        order: ord,
                        field: field.max(1),
                        line: 1,
                        word: (word.max(1)).min(i32::MAX as usize) as i32,
                    }],
                    case_sensitive,
                    ..wp_core::SortOptions::default()
                };
                let sorted = wp_core::sort_document(&mut self.doc, &opts)?;
                Ok(serde_json::json!({ "ok": true, "records_sorted": sorted }))
            }
            Command::ImportFile {
                path,
                format,
                password,
            } => {
                let bytes = fs::read(&path)?;
                let fmt = format.as_deref().and_then(wp_core::DocumentFormat::from_name);
                let (doc, detected) =
                    wp_core::import_document(&bytes, fmt, Some(&path), password.as_deref())?;
                self.doc = doc;
                wp_core::note_subdocument_files(&mut self.doc, path.parent().unwrap_or(Path::new("")));
                self.selection_anchor = None;
                self.doc_path = Some(path.to_string_lossy().into_owned());
                self.doc_password =
                    password.filter(|_| detected == wp_core::DocumentFormat::WpdEncrypted);
                Ok(serde_json::json!({
                    "ok": true,
                    "format": format!("{detected:?}").to_lowercase(),
                    "plain_text": self.doc.plain_text(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::ExportFile {
                path,
                format,
                password,
            } => {
                let fmt = format
                    .as_deref()
                    .and_then(wp_core::DocumentFormat::from_name)
                    .or_else(|| {
                        path.extension()
                            .and_then(|e| e.to_str())
                            .and_then(wp_core::DocumentFormat::from_name)
                    })
                    .unwrap_or(wp_core::DocumentFormat::Wpd68);
                let bytes = wp_core::export_document(&self.doc, fmt, password.as_deref())?;
                Self::ensure_parent_dir(&path)?;
                wp_core::atomic_write(&path, &bytes)?;
                Ok(serde_json::json!({
                    "ok": true,
                    "format": format!("{fmt:?}").to_lowercase(),
                    "bytes": bytes.len(),
                    "sha256": sha256_hex(&bytes),
                }))
            }
            Command::PrintDocument {
                printer,
                copies,
                dry_run,
                spool_file,
                format,
            } => {
                let dl = self
                    .renderer
                    .layout_for_print(&self.doc, self.config.enable_kerning);
                let payload_format = match format.as_deref().unwrap_or("ps").to_ascii_lowercase().as_str() {
                    "pdf" => wp_core::PrintPayloadFormat::Pdf,
                    _ => wp_core::PrintPayloadFormat::PostScript,
                };
                let report = wp_core::print_document_layout(
                    &dl,
                    None,
                    &wp_core::PrintJobOptions {
                        printer_name: printer,
                        copies: copies.max(1),
                        dry_run,
                        spool_to_file: spool_file,
                        payload_format,
                        ..wp_core::PrintJobOptions::default()
                    },
                )?;
                Ok(serde_json::json!({
                    "ok": true,
                    "report": report,
                    "warnings": dl.off_page_warning().into_iter().collect::<Vec<_>>(),
                }))
            }
            Command::ListPrinters => {
                let printers = wp_core::list_printers();
                Ok(serde_json::json!({ "ok": true, "printers": printers }))
            }
            Command::DumpRevealCodes => {
                let sel = self.normalized_selection().map(|(lo, hi)| [lo, hi]);
                Ok(serde_json::json!({
                    "ok": true,
                    "plain_text": self.doc.plain_text(),
                    "reveal_codes": self.doc.reveal_codes_string(),
                    "cursor": self.doc.cursor(),
                    "selection": sel,
                    "token_count": self.doc.tokens().len(),
                    "active_attributes": self.doc.active_attributes(),
                }))
            }
            Command::DumpLayout => Ok(self.layout_json()),
            Command::GetState => Ok(self.state_json()),
        }
    }
}

fn read_label_file(path: &Path) -> Result<Vec<wp_core::sheet::LabelForm>, Box<dyn std::error::Error>> {
    wp_core::sheet::read_label_file(&std::fs::read(path)?)
        .ok_or_else(|| format!("{} is not a label file", path.display()).into())
}

fn parse_number_kind(part: &str) -> Result<InlineNumberKind, Box<dyn std::error::Error>> {
    use wp_core::PartNumber;
    Ok(match part {
        "page" => InlineNumberKind::PageNumber,
        "formatted_page" => InlineNumberKind::FormattedPage,
        "secondary_page" => InlineNumberKind::Part(PartNumber::SecondaryPage),
        "chapter" => InlineNumberKind::Part(PartNumber::Chapter),
        "volume" => InlineNumberKind::Part(PartNumber::Volume),
        "total_pages" => InlineNumberKind::TotalPages,
        other => return Err(format!("unknown number '{other}'").into()),
    })
}

fn parse_note_kind(s: &str) -> Result<NoteKind, Box<dyn std::error::Error>> {
    match s.trim().to_ascii_lowercase().as_str() {
        "footnote" | "fn" => Ok(NoteKind::Footnote),
        "endnote" | "en" => Ok(NoteKind::Endnote),
        other => Err(format!("unknown note kind '{other}'").into()),
    }
}

fn parse_wmk_kind(s: &str) -> Result<WatermarkKind, Box<dyn std::error::Error>> {
    match s.trim().to_ascii_lowercase().as_str() {
        "a" | "watermark_a" => Ok(WatermarkKind::WatermarkA),
        "b" | "watermark_b" => Ok(WatermarkKind::WatermarkB),
        other => Err(format!("unknown watermark kind '{other}'").into()),
    }
}

fn parse_occ(s: &str) -> Result<HeaderFooterOccurrence, Box<dyn std::error::Error>> {
    match s.trim().to_ascii_lowercase().as_str() {
        "every" | "all" => Ok(HeaderFooterOccurrence::Every),
        "odd" => Ok(HeaderFooterOccurrence::Odd),
        "even" => Ok(HeaderFooterOccurrence::Even),
        "discontinue" | "off" => Ok(HeaderFooterOccurrence::Discontinue),
        other => Err(format!("unknown occurrence '{other}'").into()),
    }
}

fn parse_page_method(s: &str) -> Result<PageNumberMethod, Box<dyn std::error::Error>> {
    match s.trim().to_ascii_lowercase().as_str() {
        "arabic" | "numbers" | "1" => Ok(PageNumberMethod::Arabic),
        "lower_alpha" | "lower_letters" | "a" => Ok(PageNumberMethod::LowerAlpha),
        "upper_alpha" | "upper_letters" | "A" => Ok(PageNumberMethod::UpperAlpha),
        "lower_roman" | "i" => Ok(PageNumberMethod::LowerRoman),
        "upper_roman" | "I" => Ok(PageNumberMethod::UpperRoman),
        other => Err(format!("unknown numbering method '{other}'").into()),
    }
}

/// Section of a table of authorities: its name, or a number as older scripts have it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ToaSection {
    Number(u8),
    Name(String),
}

impl ToaSection {
    fn name(self) -> String {
        match self {
            Self::Number(n) => DefToa::section_name(n),
            Self::Name(name) => name,
        }
    }
}

fn parse_toc_fmt(s: Option<&str>) -> Result<TocPageFormat, Box<dyn std::error::Error>> {
    match s.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        None | Some("flush_right_dot_leader" | "dot_leader" | "dots") => {
            Ok(TocPageFormat::FlushRightDotLeader)
        }
        Some("flush_right" | "right") => Ok(TocPageFormat::FlushRight),
        Some("follows_entry" | "follows") => Ok(TocPageFormat::FollowsEntry),
        Some("follows_entry_parens" | "parens") => Ok(TocPageFormat::FollowsEntryParens),
        Some("none") => Ok(TocPageFormat::None),
        Some(other) => Err(format!("unknown toc/index/toa format '{other}'").into()),
    }
}

fn decode_hex_str(s: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let clean: String = s.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    if clean.len() % 2 != 0 {
        return Err("bytes_hex length must be even".into());
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    for i in (0..clean.len()).step_by(2) {
        out.push(u8::from_str_radix(&clean[i..i + 2], 16)?);
    }
    Ok(out)
}

fn synthetic_graphic_bytes(kind: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    match kind.trim().to_ascii_lowercase().as_str() {
        "png_gradient" => {
            let (w, h) = (24u32, 16u32);
            let mut pb = wp_render::PixelBuffer::new(w, h);
            for y in 0..h {
                for x in 0..w {
                    let r = ((x * 220) / (w - 1) + 25) as u8;
                    let g = ((y * 190) / (h - 1) + 40) as u8;
                    let b = if ((x / 4) + (y / 4)) % 2 == 0 { 180u8 } else { 70u8 };
                    let a = if x == 0 || y == 0 || x == w - 1 || y == h - 1 { 255u8 } else { 235u8 };
                    pb.set_pixel(x, y, [r, g, b, a]);
                }
            }
            Ok(pb.encode_png()?)
        }
        "bmp_test" => {
            let (w, h) = (16usize, 12usize);
            let stride = (w * 3 + 3) & !3;
            let px_bytes = stride * h;
            let file_size = 54 + px_bytes;
            let mut bmp = vec![0u8; file_size];
            bmp[0..2].copy_from_slice(b"BM");
            bmp[2..6].copy_from_slice(&(file_size as u32).to_le_bytes());
            bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
            bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
            bmp[18..22].copy_from_slice(&(w as i32).to_le_bytes());
            bmp[22..26].copy_from_slice(&(h as i32).to_le_bytes());
            bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
            bmp[28..30].copy_from_slice(&24u16.to_le_bytes());
            bmp[34..38].copy_from_slice(&(px_bytes as u32).to_le_bytes());
            for y in 0..h {
                let row_off = 54 + (h - 1 - y) * stride;
                for x in 0..w {
                    let b = 40 + ((x * 200) / w) as u8;
                    let g = 180u8.saturating_sub(((y * 120) / h) as u8);
                    let r = 60 + ((y * 160) / h) as u8;
                    bmp[row_off + x * 3..row_off + x * 3 + 3].copy_from_slice(&[b, g, r]);
                }
            }
            Ok(bmp)
        }
        "jpeg_test" => {
            let (w, h) = (16u32, 16u32);
            let mut rgb = vec![0u8; (w * h * 3) as usize];
            for y in 0..h as usize {
                for x in 0..w as usize {
                    let o = (y * w as usize + x) * 3;
                    let color = match (x >= 8, y >= 8) {
                        (false, false) => [210, 60, 50],
                        (true, false) => [50, 160, 80],
                        (false, true) => [50, 95, 200],
                        (true, true) => [215, 170, 40],
                    };
                    rgb[o..o + 3].copy_from_slice(&color);
                }
            }
            Ok(wp_core::encode_baseline_jpeg_rgb(w, h, &rgb)?)
        }
        "tiff_test" => {
            let (w, h) = (8u32, 8u32);
            let mut tiff = Vec::new();
            tiff.extend_from_slice(b"II*\0");
            tiff.extend_from_slice(&8u32.to_le_bytes());
            tiff.extend_from_slice(&7u16.to_le_bytes());
            let px_off = 8u32 + 2 + 7 * 12 + 4;
            let add_e = |buf: &mut Vec<u8>, tag: u16, typ: u16, cnt: u32, val: u32| {
                buf.extend_from_slice(&tag.to_le_bytes());
                buf.extend_from_slice(&typ.to_le_bytes());
                buf.extend_from_slice(&cnt.to_le_bytes());
                buf.extend_from_slice(&val.to_le_bytes());
            };
            add_e(&mut tiff, 256, 4, 1, w);
            add_e(&mut tiff, 257, 4, 1, h);
            add_e(&mut tiff, 258, 3, 1, 8);
            add_e(&mut tiff, 259, 3, 1, 1);
            add_e(&mut tiff, 262, 3, 1, 2);
            add_e(&mut tiff, 273, 4, 1, px_off);
            add_e(&mut tiff, 277, 3, 1, 3);
            tiff.extend_from_slice(&0u32.to_le_bytes());
            for y in 0..h {
                for x in 0..w {
                    tiff.push((40 + x * 28) as u8);
                    tiff.push((60 + y * 24) as u8);
                    tiff.push(180);
                }
            }
            Ok(tiff)
        }
        "eps_vector" => Ok(
            b"%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 180 90\n0.16 0.38 0.66 setrgbcolor\n6 6 168 78 rectfill\n0.96 0.97 0.99 setrgbcolor\n12 12 156 66 rectfill\n0.77 0.29 0.21 setrgbcolor\n24 22 44 46 rectfill\n0.12 0.12 0.12 setrgbcolor\n/Helvetica findfont 12 scalefont setfont\n78 41 moveto (EPS OK) show\n".to_vec(),
        ),
        "wpg1_test" | "wpg2_test" => {
            let vg = wp_core::VectorGraphic {
                width_wpu: 2400,
                height_wpu: 1200,
                bg_rgb: Some([248, 250, 254]),
                primitives: vec![
                    wp_core::VectorPrimitive::Rect {
                        x: 120,
                        y: 120,
                        w: 960,
                        h: 960,
                        radius_wpu: 0,
                        fill_rgb: Some([42, 98, 168]),
                        stroke_rgb: Some([0, 0, 0]),
                        stroke_wpu: 18,
                    },
                    wp_core::VectorPrimitive::Ellipse {
                        cx: 1740,
                        cy: 600,
                        rx: 420,
                        ry: 360,
                        fill_rgb: Some([196, 74, 54]),
                        stroke_rgb: Some([0, 0, 0]),
                        stroke_wpu: 18,
                    },
                ],
                meta_json: None,
            };
            if kind.eq_ignore_ascii_case("wpg1_test") {
                Ok(wp_core::encode_wpg1(&vg))
            } else {
                Ok(wp_core::encode_wpg2(&vg))
            }
        }
        other => Err(format!("unknown synthetic graphic kind '{other}'").into()),
    }
}
