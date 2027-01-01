//! Commands of the Format menu and related ones: what their dialogs ask for, done to the document
//! and recorded as WP's macro commands. See docs/re/37-format-commands.md.

use crate::border_forms::{self, BorderChoice, DropCapChoice};
use crate::format_forms::{self as forms, LineNumberingChoice, NumberFont, OverstrikeAnswer, DocumentStyle, QuickFormatWhat, Typesetting};
use crate::note_forms::{self, NoteNumberChange};
use crate::wp_dialogs;
use crate::state::AppState;
use std::cell::RefCell;
use std::rc::Rc;
use wp_core::border_styles::{BorderFill, BorderStyle, FillStyle};
use wp_core::drop_cap::DropCap;
use wp_core::line_number::LineNumbering;
use wp_core::note_options::{NoteOptions, SeparatorPlace};
use wp_core::print::DuplexMode;
use wp_core::two_sided::TwoSided;
use wp_core::typesetting::PrinterCommand;
use wp_core::{line_styles, AdvanceKind, Attribute, Document, NoteKind, NoteNumbering, PageNumberMethod, RedlineMethod, Token, Wpu};
use wp_core::codes::{RawVariableFunction, StyleMarkerKind};

/// The look of text that QuickFormat gives to text selected next.
#[derive(Debug, Clone)]
pub struct QuickFormat {
    family: String,
    size_50pt: u32,
    attributes: Vec<Attribute>,
    style: Option<u16>,
    what: QuickFormatWhat,
}

/// Attributes that belong to the look of text.
const LOOKS: [Attribute; 10] = [
    Attribute::Bold,
    Attribute::Italic,
    Attribute::Underline,
    Attribute::DoubleUnderline,
    Attribute::Outline,
    Attribute::Shadow,
    Attribute::SmallCaps,
    Attribute::Strikeout,
    Attribute::Superscript,
    Attribute::Subscript,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormatAction {
    LineNumbering,
    /// Border/Fill of the page, or of the paragraph.
    Border { page: bool },
    DropCap,
    Overstrike,
    PrinterCommand,
    WordLetterSpacing,
    ManualKerning,
    DefaultFont,
    CurrentStyle,
    RedlineMethod,
    TwoSided,
    CountPages,
    NoteNumber(NoteKind),
    NoteOptions(NoteKind),
    QuickFormat,
    DefineOutline,
    Guidelines,
    ToggleHiddenText,
    ToggleGraphics,
    ToggleTableGridlines,
    ToggleHighlight,
}

/// Inches for a macro command, from WP units.
fn inches(wpu: i32) -> String {
    let text = format!("{:.4}", f64::from(wpu) / 1200.0);
    let text = text.trim_end_matches('0');
    format!("{}{}\"", text, if text.ends_with('.') { "0" } else { "" })
}

fn on_off(on: bool) -> &'static str {
    if on { "On!" } else { "Off!" }
}

impl AppState {
    /// One step for Undo, recorded as `command`.
    fn format_edit(&mut self, title: &str, command: String, change: impl FnOnce(&mut Document, &mut Option<usize>)) {
        self.apply_m1_edit(title, change);
        self.record_command(command);
    }

    fn line_numbering_choice(&self) -> LineNumberingChoice {
        let doc = self.document();
        let numbering = doc.line_numbering_at_cursor().unwrap_or_default();
        let name = |pid| doc.wpd_prefix().and_then(|p| p.packet_by_id(pid)).and_then(|p| p.desired_font_name());
        let font = numbering.font.clone().map(|font| NumberFont {
            family: name(font.face_pid).unwrap_or_else(|| self.initial_font().0),
            font,
        });
        LineNumberingChoice {
            numbering,
            method: doc.line_number_method_at_cursor(),
            start: doc.line_number_set_at_cursor(),
            font,
        }
    }

    pub fn set_line_numbering(&mut self, old: &LineNumberingChoice, new: LineNumberingChoice) {
        let command = line_numbering_command(&new);
        let (method, start) = (new.method, new.start);
        self.format_edit("Line Numbering", command, |doc, _| {
            let mut numbering = new.numbering;
            if let Some(mut f) = new.font {
                f.font.face_pid = doc.font_packet_for(&f.family);
                numbering.font = Some(f.font);
            }
            doc.set_line_numbering(&numbering);
            doc.set_line_number_method(method);
            if start != old.start {
                doc.set_line_number(start);
            }
        });
        if method != old.method {
            self.record_command(format!("LineNumberingMethod (NumberingMethod: {})", method_name(method)));
        }
        if start != old.start {
            self.record_command(format!("LineNumberSet (Number: {start})"));
        }
    }

    /// Where the page of the cursor starts.
    fn page_start(&self) -> usize {
        let at = self.document().cursor();
        let hard = self.document().hard_page_start();
        let pages = &self.rendered().document_layout.pages;
        let starts = pages.iter().filter_map(|p| p.lines.first()).map(|l| l.start_token);
        starts.filter(|s| *s <= at).max().unwrap_or(hard).max(hard)
    }

    fn set_border(&mut self, page: bool, choice: BorderChoice) {
        let start = self.page_start();
        let kind = if page { "Page" } else { "Paragraph" };
        let command = border_command(&choice.looks, page);
        self.format_edit(&format!("{kind} Border"), command, |doc, sel| {
            *sel = None;
            if page {
                doc.set_page_border(&choice.looks, start, choice.only_this);
            } else {
                doc.set_paragraph_border(&choice.looks, choice.only_this);
            }
        });
    }

    fn drop_cap_choice(&self) -> Option<DropCapChoice> {
        let doc = self.document();
        let (_, cap) = doc.drop_cap_at_cursor()?;
        let font = doc.wpd_prefix().and_then(|p| p.packet_by_id(cap.font_pid)).and_then(|p| p.desired_font_name());
        let looks = BorderFill::of_pids(doc, [cap.border_pid, cap.fill_pid], None);
        Some(DropCapChoice { cap, font: font.unwrap_or_default(), looks })
    }

    fn set_drop_cap(&mut self, choice: Option<DropCapChoice>) {
        let command = choice.as_ref().map(drop_cap_command);
        self.apply_m1_edit("Drop Cap", |doc, _| {
            let Some(DropCapChoice { mut cap, font, looks }) = choice else { return doc.set_drop_cap(None) };
            cap.font_pid = if font.is_empty() { 0 } else { doc.font_packet_for(&font) };
            cap.set_looks(doc, &looks);
            doc.set_drop_cap(Some(&cap));
        });
        command.into_iter().for_each(|c| self.record_command(c));
    }

    fn set_typesetting(&mut self, old: &Typesetting, new: &Typesetting) {
        let new = *new;
        self.apply_m1_edit("Word/Letter Spacing", |doc, _| {
            if new.spacing != old.spacing {
                doc.set_letter_word_spacing(new.spacing.0, new.spacing.1);
            }
            doc.set_justification_limits(new.limits.0, new.limits.1);
            doc.set_kerning(new.kerning);
            doc.set_leading(new.leading_wpu);
            doc.set_baseline_placement(new.baseline);
        });
        for command in typesetting_commands(old, &new) {
            self.record_command(command);
        }
    }

    /// Whether the cursor, or the start of the selected text, stands in hidden text.
    pub fn in_hidden_text(&self) -> bool {
        let at = self.normalized_selection().map_or(self.document().cursor(), |s| s.0 + 1);
        self.document().hidden_text_at(at).is_some()
    }

    /// File > Document > Default Font, and Initial Font of the Font dialog.
    pub fn set_default_font(&mut self, family: &str, size_pt: f64) {
        let size = (size_pt * 50.0).round().clamp(50.0, 60_000.0) as u16;
        let command = format!("DocInitialFont (Name: {}; PointSize: {})", quoted(family), size / 3);
        self.format_edit("Default Font", command, |doc, _| doc.set_initial_font(family, size));
    }

    /// Underline Options of the Font dialog: whether spaces and tabs are underlined.
    pub fn underline_options(&self) -> [bool; 2] {
        self.document().underline_gaps()
    }

    /// Set them from the cursor on, or for the selected text.
    pub fn set_underline_options(&mut self, new: [bool; 2]) {
        let (old, mut range) = (self.underline_options(), self.normalized_selection());
        for (tabs, name) in [(false, "UnderlineSpaces"), (true, "UnderlineTabs")] {
            let (on, before) = (new[usize::from(tabs)], old[usize::from(tabs)]);
            if on == before {
                continue;
            }
            self.format_edit("Underline Options", format!("{name} (State: {})", on_off(on)), |doc, _| {
                let Some((lo, hi)) = &mut range else { return doc.insert_underline_gaps(tabs, on) };
                let length = doc.tokens().len();
                doc.set_cursor(*lo);
                doc.insert_underline_gaps(tabs, on);
                *hi = (*hi + doc.tokens().len()).saturating_sub(length);
                doc.set_cursor(*hi);
                doc.insert_underline_gaps(tabs, before);
            });
        }
    }

    /// The Hidden box of the Font dialog.
    pub fn toggle_hidden_text(&mut self) {
        let range = self.normalized_selection();
        let begins = !self.in_hidden_text();
        let command = format!("HiddenText (State: {})", on_off(begins));
        self.format_edit("Hidden Text", command, |doc, _| match range {
            Some((lo, hi)) => doc.set_hidden_text(lo, hi, begins),
            None => doc.insert_token(Token::RawVariable(RawVariableFunction::hidden_text_code(begins))),
        });
    }

    /// Take the look of the text at the cursor.
    fn start_quick_format(&mut self, what: QuickFormatWhat) {
        let (family, size_50pt, _) = self.active_font_info();
        let attributes = LOOKS.into_iter().filter(|a| self.document().is_attribute_active(*a)).collect();
        let style = paragraph_style_at(self.document());
        self.quick_format = Some(QuickFormat { family, size_50pt, attributes, style, what });
        self.set_status_message("QuickFormat: select text to format, Esc to stop".to_string());
    }

    /// Give the selected text the look QuickFormat took. `true` if there was something to do.
    pub fn apply_quick_format(&mut self) -> bool {
        let Some(format) = self.quick_format.clone() else { return false };
        let Some((lo, hi)) = self.normalized_selection() else { return false };
        if format.what != QuickFormatWhat::Attributes {
            if let Some(pid) = format.style {
                self.apply_m1_edit("QuickFormat", |doc, _| {
                    doc.apply_style_to_range(pid, lo, hi);
                });
            }
        }
        if format.what != QuickFormatWhat::Styles {
            let Some((lo, hi)) = self.normalized_selection() else { return true };
            // The font behind the block stays what it was.
            let cursor = self.document().cursor();
            self.active_document_mut().set_cursor(hi);
            let (old_family, old_size, _) = self.active_font_info();
            self.active_document_mut().set_cursor(cursor);
            self.apply_m1_edit("QuickFormat", |doc, sel| {
                let now = |doc: &mut Document, a: Attribute| {
                    doc.set_cursor(first_letter(doc, lo, hi));
                    doc.is_attribute_active(a)
                };
                let (mut lo, mut hi) = (lo, hi);
                let other = (old_family.as_str(), old_size) != (format.family.as_str(), format.size_50pt);
                if other {
                    let new = (Some(format.family.as_str()), Some(format.size_50pt));
                    (lo, hi) = crate::block_format::set_font(doc, new, &(old_family, old_size), lo, hi);
                }
                for a in LOOKS {
                    if now(doc, a) != format.attributes.contains(&a) {
                        let len = doc.tokens().len();
                        doc.toggle_attribute_over(a, lo, hi);
                        hi = (hi + doc.tokens().len()).saturating_sub(len);
                    }
                }
                doc.set_cursor(hi);
                *sel = None;
            });
        }
        self.clear_selection();
        true
    }

    #[cfg(test)]
    fn select_tokens(&mut self, from: usize, to: usize) {
        self.apply_m1_edit("", |doc, sel| {
            doc.set_cursor(to);
            *sel = Some(from);
        });
    }

    /// Stop QuickFormat; `true` if it was on.
    pub fn stop_quick_format(&mut self) -> bool {
        let on = self.quick_format.take().is_some();
        if on {
            self.set_status_message("QuickFormat off".to_string());
        }
        on
    }
}

fn method_name(method: PageNumberMethod) -> &'static str {
    match method {
        PageNumberMethod::Arabic => "Numbers!",
        PageNumberMethod::LowerAlpha => "LowerLetters!",
        PageNumberMethod::UpperAlpha => "UpperLetters!",
        PageNumberMethod::LowerRoman => "LowerRoman!",
        PageNumberMethod::UpperRoman => "UpperRoman!",
    }
}

fn line_numbering_command(new: &LineNumberingChoice) -> String {
    let l: &LineNumbering = &new.numbering;
    let n = |on: bool| u8::from(on);
    let mut text = format!(
        "LineNumbering (State: {}; RestartAtNewPage: {}; CountBlankLines: {}; NumberColumns: {}; \
         PositionRelativeToLeftEdge: {}; Position: {}; FirstPrintingNumber: {}; NumberInterval: {}; Default: ",
        on_off(l.on),
        n(l.restart_each_page),
        n(l.count_blank_lines),
        n(l.all_columns),
        n(l.from_margin),
        inches(l.position_wpu.into()),
        l.first,
        l.interval,
    );
    match &new.font {
        Some(f) => {
            let [r, g, b] = f.font.rgb;
            text += &format!("DontUseDefaultValues!; FontFace: \"{}\"; FontSize: {}", f.family, f.font.size_50pt / 3);
            text += &format!("; Red: {r}; Green: {g}; Blue: {b}; Shading: {}", f.font.shade_pct);
            if f.font.has(Attribute::Bold) {
                text += "; AttributesOn: Bold!";
            }
        }
        None => text += "UseDefaultValues!",
    }
    text + ")"
}

/// The document style as far as its dialog shows it, and its other codes.
fn document_style(doc: &Document) -> (DocumentStyle, Vec<Token>) {
    let mut style = DocumentStyle { margins: [1200; 4], justification: 0, spacing_fp16: 65_536 };
    let mut other = Vec::new();
    for code in doc.initial_codes() {
        match &*code.typed() {
            Token::MarginLeft(w) => style.margins[0] = w.0,
            Token::MarginRight(w) => style.margins[1] = w.0,
            Token::MarginTop(w) => style.margins[2] = w.0,
            Token::MarginBottom(w) => style.margins[3] = w.0,
            Token::RawVariable(rv) => {
                if let Some(kind) = rv.justification_code() {
                    style.justification = kind;
                } else if let Some(spacing) = rv.line_spacing_fp16() {
                    style.spacing_fp16 = spacing;
                } else {
                    other.push(code);
                }
            }
            t if t.is_unseen_mark() => {}
            _ => other.push(code),
        }
    }
    (style, other)
}

/// Codes for what is not WP's default.
fn document_style_codes(style: &DocumentStyle) -> Vec<Token> {
    let [l, r, t, b] = style.margins.map(Wpu);
    let margins = [Token::MarginLeft(l), Token::MarginRight(r), Token::MarginTop(t), Token::MarginBottom(b)];
    let mut codes: Vec<Token> =
        margins.into_iter().zip(style.margins).filter(|(_, w)| *w != 1200).map(|(code, _)| code).collect();
    if style.justification != 0 {
        codes.push(Token::RawVariable(RawVariableFunction::justification(style.justification)));
    }
    if style.spacing_fp16 != 65_536 {
        codes.push(Token::RawVariable(RawVariableFunction::line_spacing(style.spacing_fp16)));
    }
    codes
}

fn first_letter(doc: &Document, lo: usize, hi: usize) -> usize {
    (lo..hi.min(doc.tokens().len())).find(|&i| matches!(&doc.tokens()[i], Token::Char(_))).unwrap_or(lo)
}

/// The paragraph style the cursor stands in.
fn paragraph_style_at(doc: &Document) -> Option<u16> {
    let mut open = None;
    for i in 0..doc.cursor().min(doc.tokens().len()) {
        let Token::RawVariable(rv) = &doc.tokens()[i] else { continue };
        match rv.style_marker() {
            Some((StyleMarkerKind::ParaBeginOn1, pid)) => open = pid,
            Some((StyleMarkerKind::ParaEndOff, _)) => open = None,
            _ => {}
        }
    }
    open.filter(|pid| doc.styles().iter().any(|s| s.pid == *pid))
}

fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

/// WP's macro names of its own styles are words; the others are named as in the list.
fn border_name(border: Option<&BorderStyle>) -> String {
    border.map_or_else(|| "NoBorder!".into(), |b| quoted(b.name))
}

fn fill_name(fill: Option<&FillStyle>) -> String {
    fill.map_or_else(|| "NoFill!".into(), |f| quoted(f.name))
}

fn border_command(looks: &BorderFill, page: bool) -> String {
    let mut text = format!(
        "TextBorderCreate (Style: {}; FillName: {}; BorderFunction: {})",
        border_name(looks.border),
        fill_name(looks.fill),
        if page { "PageBorder!" } else { "ParagraphBorder!" },
    );
    if let Some([r, g, b, s]) = looks.border_color {
        text += &format!("\nBorderColor (Red: {r}; Green: {g}; Blue: {b}; Shade: {s})");
    }
    if let Some([[r, g, b, s], [r2, g2, b2, s2]]) = looks.fill_colors {
        text += &format!(
            "\nFillColors (ForeRed: {r}; ForeGreen: {g}; ForeBlue: {b}; ForeShade: {s}; \
             BackRed: {r2}; BackGreen: {g2}; BackBlue: {b2}; BackShade: {s2})"
        );
    }
    text + "\nTextBorderEnd (State: Save!)"
}

fn drop_cap_command(choice: &DropCapChoice) -> String {
    let c: &DropCap = &choice.cap;
    let yes = |on: bool| if on { "Yes!" } else { "No!" };
    let mut text = format!(
        "DropCapBegin ()\nDropCapHorizontalAdjustment (Adjustment: {})\nDropCapVerticalAdjustment (Adjustment: {})\n\
         DropCapCharacterSize (Size: {})\nDropCapCharacters (Number: {})\nDropCapNoWrap (State: {})\n\
         DropCapIncludeDescender (State: {})\nDropCapIncludeDiacritic (State: {})",
        c.margin_percent(),
        c.text_down,
        c.lines,
        c.characters,
        yes(c.no_wrap),
        yes(c.allow_descender),
        yes(c.allow_diacritic),
    );
    if !choice.font.is_empty() {
        text += &format!("\nFont (Name: {})", quoted(&choice.font));
    }
    if choice.looks.border.is_some() {
        text += &format!("\nDropCapBorderStyle (BorderStyleName: {})", border_name(choice.looks.border));
    }
    if choice.looks.fill.is_some() {
        text += &format!("\nDropCapFillStyle (FillStyleName: {})", fill_name(choice.looks.fill));
    }
    text + "\nDropCapEnd (State: Save!)"
}

fn typesetting_commands(old: &Typesetting, new: &Typesetting) -> Vec<String> {
    let mut out = Vec::new();
    if new.spacing != old.spacing {
        let word = |n: u16| match n {
            0 => "Normal!".to_string(),
            100 => "Optimal!".to_string(),
            n => n.to_string(),
        };
        out.push(format!("WordLetterSpacing ({}; {})", word(new.spacing.0), word(new.spacing.1)));
    }
    if new.limits != old.limits {
        let (least, most) = new.limits;
        out.push(format!("WordSpacingJustificationLimits (Compression: {least}; Expansion: {most})"));
    }
    if new.kerning != old.kerning {
        out.push(format!("Kerning (State: {})", on_off(new.kerning)));
    }
    if new.leading_wpu != old.leading_wpu {
        out.push(format!("Leading (Adjustment: {})", inches(new.leading_wpu.into())));
    }
    if new.baseline != old.baseline {
        out.push(format!("BaselinePlacement (State: {})", on_off(new.baseline)));
    }
    out
}

fn note_options_command(kind: NoteKind, old: &NoteOptions, new: &NoteOptions) -> String {
    let (method, characters) = match new.numbering {
        NoteNumbering::Method(m) => (method_name(m), String::new()),
        other => ("Characters!", other.chars().collect()),
    };
    let foot = kind == NoteKind::Footnote;
    let mut text = format!(
        "{}Options (NumberingMethod: {method}; Characters: {}; BetweenSpacing: {}; MinimumHeight: {}",
        if foot { "Footnote" } else { "Endnote" },
        quoted(&characters),
        inches(new.space_wpu),
        inches(new.keep_together_wpu),
    );
    if !foot {
        return text + ")";
    }
    // WP's own recorder writes BottomOfPage! for notes below the text, and plays it so.
    text += &format!(
        "; Restart: {}; PrintContinued: {}; FootnotePosition: {})",
        on_off(new.restart_each_page),
        if new.continued_message { "Yes!" } else { "No!" },
        if new.below_text { "BottomOfPage!" } else { "AfterText!" },
    );
    if new.separator != old.separator {
        let s = &new.separator;
        let (place, at) = match s.place {
            SeparatorPlace::Left => ("Left!", 0),
            SeparatorPlace::Full => ("Full!", 0),
            SeparatorPlace::Center => ("Center!", 0),
            SeparatorPlace::Right => ("Right!", 0),
            SeparatorPlace::At(x) => ("SetPosition!", x.into()),
        };
        text += &format!(
            "\nFootnoteSeparatorLine (Style: {}; SpaceAboveLine: {}; SpaceBelowLine: {}; Alignment: {place}; Width: {}; \
             Position: {})",
            s.style.map_or_else(|| "NoLine!".into(), line_styles::macro_name),
            inches(s.above_wpu),
            inches(s.below_wpu),
            inches(s.width_wpu),
            inches(at),
        );
    }
    text
}

/// Run a command; `true` when the window has to be drawn again.
pub fn run(action: FormatAction, state: &Rc<RefCell<AppState>>) -> bool {
    match action {
        FormatAction::LineNumbering => {
            let (now, faces) = (state.borrow().line_numbering_choice(), state.borrow().font_faces());
            let (family, size) = state.borrow().initial_font();
            let Some(new) = forms::line_numbering(&now, &faces, (&family, size)) else { return false };
            state.borrow_mut().set_line_numbering(&now, new);
        }
        FormatAction::Border { page } => {
            let now = {
                let st = state.borrow();
                if page { st.document().page_border_at_cursor() } else { st.document().paragraph_border_at_cursor() }
            };
            let what = if page { "Page" } else { "Paragraph" };
            let Some(choice) = border_forms::border_fill(what, &now) else { return false };
            state.borrow_mut().set_border(page, choice);
        }
        FormatAction::DropCap => {
            let now = state.borrow().drop_cap_choice();
            let Some(now) = now else {
                // As in WP the command makes one at once; the settings come when it is there.
                let new = DropCapChoice { cap: DropCap::default(), font: String::new(), looks: BorderFill::default() };
                state.borrow_mut().set_drop_cap(Some(new));
                return true;
            };
            let faces = state.borrow().font_faces();
            let Some(answer) = border_forms::drop_cap(&now, &faces) else { return false };
            state.borrow_mut().set_drop_cap(answer);
        }
        FormatAction::Overstrike => {
            // The code right behind or before the cursor is shown; others with Previous and Next.
            let code_at = |at: Option<usize>| {
                let st = state.borrow();
                let chars = match st.document().tokens().get(at?) {
                    Some(Token::RawVariable(rv)) => rv.overstrike_chars()?.into_iter().collect::<String>(),
                    _ => return None,
                };
                Some((at?, chars))
            };
            let cursor = state.borrow().document().cursor();
            let mut shown = code_at(Some(cursor)).or_else(|| code_at(cursor.checked_sub(1)));
            loop {
                match forms::overstrike(shown.as_ref().map(|s| s.1.as_str())) {
                    None => return false,
                    Some(OverstrikeAnswer::Go { forward }) => {
                        let from = shown.as_ref().map_or(cursor, |s| if forward { s.0 + 1 } else { s.0 });
                        let next = state.borrow().document().overstrike_from(from, forward);
                        shown = code_at(next).or(shown);
                    }
                    Some(OverstrikeAnswer::Characters(text)) => {
                        let name = if shown.is_some() { "OverstrikeEdit" } else { "OverstrikeCreate" };
                        let command = format!("{name} (OvrstrkStrg: {})", quoted(&text));
                        state.borrow_mut().format_edit("Overstrike", command, |doc, _| match &shown {
                            Some((at, _)) => doc.replace_overstrike(*at, &text),
                            None => doc.insert_overstrike(&text),
                        });
                        break;
                    }
                }
            }
        }
        FormatAction::PrinterCommand => {
            let Some(command) = forms::printer_command() else { return false };
            let text = match &command {
                PrinterCommand::Text(t) => format!("PrinterCommand (Flag: Command!; Command: {})", quoted(t)),
                PrinterCommand::Pause => "PrinterPause ()".to_string(),
                PrinterCommand::File(f) => format!("PrinterCommand (Flag: File!; Command: {})", quoted(f)),
            };
            state.borrow_mut().format_edit("Printer Command", text, |doc, _| doc.insert_printer_command(&command));
        }
        FormatAction::WordLetterSpacing => {
            let now = {
                let st = state.borrow();
                let doc = st.document();
                Typesetting {
                    spacing: doc.letter_word_spacing_at_cursor(),
                    limits: doc.justification_limits_at_cursor(),
                    leading_wpu: doc.leading_at_cursor(),
                    kerning: doc.kerning_at_cursor(),
                    baseline: doc.baseline_placement(),
                }
            };
            let Some(new) = forms::word_letter_spacing(&now).filter(|new| *new != now) else { return false };
            state.borrow_mut().set_typesetting(&now, &new);
        }
        FormatAction::ManualKerning => {
            let Some((kind, wpu)) = forms::manual_kerning() else { return false };
            let amount = if kind == AdvanceKind::Left { -wpu } else { wpu };
            let command = format!("KerningSpacing (KerningSpacingValue: {})", inches(amount));
            state.borrow_mut().format_edit("Manual Kerning", command, |doc, _| doc.insert_advance(kind, wpu));
        }
        FormatAction::DefaultFont => {
            let (faces, (family, size)) = (state.borrow().font_faces(), state.borrow().initial_font());
            let Some(new) = wp_dialogs::show_font_dialog(&faces, &family, size, &[]) else { return false };
            state.borrow_mut().set_default_font(&new.family, new.size_pt);
        }
        FormatAction::CurrentStyle => {
            let (now, other) = document_style(state.borrow().document());
            let names: String = {
                let st = state.borrow();
                other.iter().filter_map(|t| st.document().reveal_label_for_token(t)).collect()
            };
            let Some(new) = forms::document_style(&now, &names).filter(|new| *new != now) else { return false };
            let codes = document_style_codes(&new).into_iter().chain(other).collect::<Vec<_>>();
            state.borrow_mut().apply_m1_edit("Current Document Style", |doc, _| {
                doc.set_initial_codes(&codes);
            });
        }
        FormatAction::RedlineMethod => {
            let now = state.borrow().document().redline_method();
            let Some((method, mark)) = forms::redline_method(now).filter(|new| *new != now) else { return false };
            let name = match method {
                RedlineMethod::PrinterDependent => "PrinterDependent!",
                RedlineMethod::MarkLeftMargin => "LeftMargin!",
                RedlineMethod::MarkAlternatingMargins => "Alternating!",
                RedlineMethod::MarkRightMargin => "RightMargin!",
            };
            let command = format!("RedlineMethod (RedlineMethod: {name})\nRedlineCharacter (Character: {})", quoted(&mark.to_string()));
            state.borrow_mut().format_edit("Redline Method", command, |doc, _| doc.set_redline_method(method, mark));
        }
        FormatAction::TwoSided => {
            let start = state.borrow().page_start();
            let now = state.borrow().document().two_sided_at(start);
            let Some(new) = forms::two_sided(now).filter(|new| *new != now) else { return false };
            let command = two_sided_command(&new);
            state.borrow_mut().format_edit("Two-Sided Printing", command, |doc, _| doc.set_two_sided(new, start));
        }
        FormatAction::CountPages => {
            let pages = {
                let mut st = state.borrow_mut();
                st.finish_layout();
                st.rendered().document_layout.page_count()
            };
            forms::count_pages(pages);
            return false;
        }
        FormatAction::NoteNumber(kind) => {
            let Some(change) = note_forms::note_number(kind) else { return false };
            let name = if kind == NoteKind::Footnote { "Footnote" } else { "Endnote" };
            let command = match change {
                NoteNumberChange::Increase => format!("{name}NumberIncrement ()"),
                NoteNumberChange::Decrease => format!("{name}NumberDecrement ()"),
                NoteNumberChange::Set(n) => format!("{name}NewNumber (\"{n}\")"),
            };
            state.borrow_mut().format_edit(&format!("{name} Number"), command, |doc, _| match change {
                NoteNumberChange::Increase => doc.step_note_number(kind, true),
                NoteNumberChange::Decrease => doc.step_note_number(kind, false),
                NoteNumberChange::Set(n) => doc.set_note_number(kind, n),
            });
        }
        FormatAction::NoteOptions(kind) => {
            let now = state.borrow().document().note_options_at_cursor(kind);
            let Some(new) = note_forms::note_options(kind, &now).filter(|new| *new != now) else { return false };
            let command = note_options_command(kind, &now, &new);
            let start = state.borrow().page_start();
            state.borrow_mut().format_edit("Note Options", command, |doc, _| doc.set_note_options(kind, &new, start));
        }
        FormatAction::QuickFormat => {
            if state.borrow_mut().stop_quick_format() {
                return false;
            }
            let Some(what) = forms::quick_format() else { return false };
            state.borrow_mut().start_quick_format(what);
            return state.borrow_mut().apply_quick_format();
        }
        FormatAction::DefineOutline => {
            let Some((preset, restart)) = forms::define_outline() else { return false };
            state.borrow_mut().apply_m1_edit("Define Outline", |doc, _| {
                let before = doc.cursor();
                doc.insert_outline_define(preset, None);
                if !restart && doc.cursor() == before + 2 {
                    doc.remove_code(before + 1);
                }
            });
        }
        FormatAction::Guidelines => {
            let now = state.borrow().config().show_margin_guides;
            if forms::guidelines(now).is_none_or(|new| new == now) {
                return false;
            }
            state.borrow_mut().toggle_margin_guides();
        }
        FormatAction::ToggleHiddenText => {
            let show = !state.borrow().document().shows_hidden_text();
            let command = format!("HiddenTextShowAll (State: {})", on_off(show));
            state.borrow_mut().format_edit("Hidden Text", command, |doc, _| doc.show_hidden_text(show));
        }
        FormatAction::ToggleGraphics => state.borrow_mut().change_view(|c| c.show_graphics = !c.show_graphics),
        FormatAction::ToggleTableGridlines => state.borrow_mut().change_view(|c| c.table_gridlines = !c.table_gridlines),
        FormatAction::ToggleHighlight => state.borrow_mut().change_view(|c| c.show_highlight = !c.show_highlight),
    }
    true
}

fn two_sided_command(new: &TwoSided) -> String {
    let edge = ["LeftEdge!", "RightEdge!", "TopEdge!", "BottomEdge!"][usize::from(new.edge.min(3))];
    let flags = match new.duplex {
        DuplexMode::Simplex => "None!",
        DuplexMode::LongEdge => "LongEdge!",
        DuplexMode::ShortEdge => "ShortEdge!",
    };
    format!("Binding (Edge: {edge}; Offset: {})\nDoubleSidedPrint (Flags: {flags})", inches(new.offset_wpu.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_are_written_for_macros_in_inches() {
        assert_eq!([720, 1200, 0, -100].map(inches), ["0.6\"", "1.0\"", "0.0\"", "-0.0833\""]);
    }
    fn state(text: &str) -> AppState {
        let mut doc = Document::new();
        doc.insert_str(text);
        AppState::new(doc, wp_render::RenderConfig::default())
    }

    #[test]
    fn quick_format_gives_the_look_to_the_next_block_and_keeps_the_rest() {
        let mut s = state("");
        s.apply_m1_edit("", |doc, _| {
            doc.toggle_attribute(Attribute::Bold);
            doc.insert_str("bold");
            doc.toggle_attribute(Attribute::Bold);
            doc.insert_str(" plain words");
            doc.set_cursor(doc.min_cursor() + 3);
        });
        assert!(!s.apply_quick_format());
        s.start_quick_format(QuickFormatWhat::Attributes);
        assert!(!s.apply_quick_format(), "nothing is selected");
        let at = s.document().tokens().len() - 5;
        s.select_tokens(at, at + 5);
        assert!(s.apply_quick_format());
        let codes = s.document().reveal_codes_string();
        assert!(codes.ends_with("[Bold On]bold[Bold Off] plain [Bold On]words[Bold Off]"), "{codes}");
        assert!(s.stop_quick_format() && !s.stop_quick_format());
    }

    #[test]
    fn quick_format_copies_paragraph_styles() {
        let mut s = state("heading\nplain text\nlast");
        s.apply_m1_edit("", |doc, _| {
            doc.set_cursor(doc.min_cursor() + 2);
        });
        s.apply_builtin_heading(1);
        s.start_quick_format(QuickFormatWhat::Styles);
        let text: Vec<usize> = (0..s.document().tokens().len())
            .filter(|&i| s.document().tokens()[i] == Token::Char('p'))
            .collect();
        s.select_tokens(text[0], text[0] + 5);
        assert!(s.apply_quick_format());
        let codes = s.document().reveal_codes_string();
        assert_eq!(codes.matches("[Para Style]").count(), 4, "{codes}");
    }

    /// What the dialogs record does the same when it is played.
    #[test]
    fn recorded_commands_do_what_the_dialogs_did() {
        let old = Document::new().note_options_at_cursor(NoteKind::Footnote);
        let mut notes = old.clone();
        (notes.below_text, notes.continued_message, notes.space_wpu) = (true, true, 360);
        notes.separator.style = Some("Triple 1");
        notes.separator.place = SeparatorPlace::At(3600);
        let looks = BorderFill {
            border: BorderStyle::by_name("Thick/Thin 2"),
            border_color: Some([255, 0, 0, 100]),
            fill: FillStyle::by_name("Waves"),
            fill_colors: Some([[0, 0, 255, 100], [255, 255, 255, 100]]),
        };
        let mut cap = DropCap { lines: 4, text_down: 1, no_wrap: true, ..DropCap::default() };
        cap.set_margin_percent(50);
        let cap = DropCapChoice { cap, font: "Helve-WP".into(), looks: BorderFill { border: looks.border, ..BorderFill::default() } };
        let plain = Typesetting { spacing: (100, 100), limits: (60, 400), leading_wpu: 0, kerning: false, baseline: false };
        let new = Typesetting { spacing: (120, 0), limits: (50, 300), leading_wpu: 120, kerning: true, baseline: true };
        let sides = TwoSided { edge: 2, offset_wpu: 300, duplex: DuplexMode::ShortEdge };
        let mut source = vec![
            note_options_command(NoteKind::Footnote, &old, &notes),
            border_command(&looks, false),
            drop_cap_command(&cap),
            two_sided_command(&sides),
        ];
        source.extend(typesetting_commands(&plain, &new));
        let mut s = state("one\ntwo");
        s.play_macro_source(&source.join("\n")).expect("the macro plays");
        let doc = s.document();
        assert_eq!(doc.note_options_at_cursor(NoteKind::Footnote), notes);
        assert_eq!(doc.paragraph_border_at_cursor(), looks);
        let made = s.drop_cap_choice().unwrap();
        assert_eq!((made.cap.lines, made.cap.text_down, made.cap.no_wrap, made.font.as_str()), (4, 1, true, "Helve-WP"));
        assert_eq!(made.looks.border, looks.border);
        assert_eq!(doc.two_sided_at(doc.hard_page_start()), sides);
        assert_eq!((doc.letter_word_spacing_at_cursor(), doc.justification_limits_at_cursor()), (new.spacing, new.limits));
        assert!(doc.kerning_at_cursor() && doc.baseline_placement() && doc.leading_at_cursor() == 120);
    }
}
