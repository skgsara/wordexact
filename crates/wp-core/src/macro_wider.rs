//! Commands of WP 8.1's macro language that are other names of commands the engine has, or small steps with the
//! cursor, the block and the clipboard. Each was played in the live program (docs/re/10-macros-and-preferences.md).

use crate::codes::{ForcedPage, RawVariableFunction, Token};
use crate::document::CaseMode;
use crate::macro_engine::{CallArg, Expr, Interpreter, MacroError, MacroHost, MacroValue, MacroView};
use crate::macro_format::Args;
use crate::units::Wpu;

/// A command, the one that does the same, and the word it gets.
const SAME: &[(&str, &str, &str)] = &[
    ("fontdoubleunderlinetoggle", "attributeappearancetoggle", "doubleunderline"),
    ("fontitalictoggle", "attributeappearancetoggle", "italics"),
    ("fontoutlinetoggle", "attributeappearancetoggle", "outline"),
    ("fontredlinetoggle", "attributeappearancetoggle", "redline"),
    ("fontshadowtoggle", "attributeappearancetoggle", "shadow"),
    ("fontsmallcapstoggle", "attributeappearancetoggle", "smallcaps"),
    ("fontstrikeouttoggle", "attributeappearancetoggle", "strikeout"),
    ("fontunderlinetoggle", "attributeappearancetoggle", "underline"),
    ("fontextralargetoggle", "attributerelativesizetoggle", "extralarge"),
    ("fontverylargetoggle", "attributerelativesizetoggle", "verylarge"),
    ("fontlargetoggle", "attributerelativesizetoggle", "large"),
    ("fontsmalltoggle", "attributerelativesizetoggle", "small"),
    ("fontfinetoggle", "attributerelativesizetoggle", "fine"),
    ("fontsuperscripttoggle", "attributepositiontoggle", "superscript"),
    ("fontsubscripttoggle", "attributepositiontoggle", "subscript"),
    ("copy", "editcopy", ""),
    ("cut", "editcut", ""),
    ("paste", "editpaste", ""),
    ("clipboardretrieve", "editpaste", ""),
    ("clipboardsaveto", "editcopy", ""),
    ("blockdelete", "selectdelete", ""),
    ("softspace", "type", " "),
    ("enterkey", "hardreturn", ""),
    ("hardreturninsert", "hardreturn", ""),
    ("hyphen", "hardhyphen", ""),
    ("marginreleaseinsert", "backtab", ""),
    ("paragraphdown", "posparagraphnext", ""),
    ("paragraphup", "posparagraphprevious", ""),
    ("posscreenleft", "poslinebeg", ""),
    ("posscreenright", "poslineend", ""),
    ("selectscreenleft", "selectlinebegin", ""),
    ("selectscreenright", "selectlineend", ""),
    ("selecttoggle", "selecton", ""),
    ("poscelldown", "postablecelldown", ""),
    ("poscellup", "postablecellup", ""),
    ("postabletopcellnext", "postablecellnext", ""),
    ("postabletopcellprevious", "postablecellprevious", ""),
    ("postablebeg", "postablebegin", ""),
    ("fileopendoc", "fileopen", ""),
    ("insertdefaultbullet", "bulletinsert", ""),
    ("footnotenumberdisplay", "", ""),
    ("endnotenumberdisplay", "", ""),
    ];

/// Commands about the window, the screen and the settings of the program, which change no document. A macro that
/// runs without a window has nothing to do for them.
const OF_THE_WINDOW: &[&str] = &[
    "appmaximize", "appminimize", "appmove", "apprestore", "appsize", "apptasklist", "blinkingcursor", "buttonbarsetfont",
    "buttonbarsetlocation", "buttonbarsetrows", "buttonbarsetstyle", "buttonbarshow", "buttonbarshowtoggle", "displaymode", 
    "docmaximize", "docminimize", "docmove", "docrestore", "docsize", "draftzoommargin", "equationpalette",
    "equationpalettetoggle", "featurebarpopdown", "horizontalscrollbarshow", "inhibitinput", "infoscreen", "powerbarshow", "redisplay",
    "resetkeyboardmenu", "rulerbarshow", "rulershow", "showboxes", "showgraphics", "showsymbols", "statusbarshow", "tablegridlinestoggle",
    "tableguides", "viewoutline", "windowcascade", "windowtile", "zoomtomarginwidth", "zoomtopagewidth", 
    "outlinebardisplay", "outlinebarsetup", "panenext", "paneprevious", "movemodeend", "wp51cursormovement", "wpactivate",
    "printerinitialize", "hypertextcontrolbar", "macroeditcontrolbar", "toaeditfullformcbar", "tableformulacbar",
];

/// Commands that choose the view or its size, and the size in per cent.
fn view_of(name: &str, args: &Args) -> Option<MacroView> {
    Some(match name {
        "viewdraft" => MacroView::Draft,
        "viewpage" => MacroView::Page,
        "zoomtofullpage" | "pagezoomfull" => MacroView::WholePage,
        "zoom50" => MacroView::Percent(50),
        "zoom75" => MacroView::Percent(75),
        "zoom100" | "draftzoom100" => MacroView::Percent(100),
        "zoom150" => MacroView::Percent(150),
        "zoom200" => MacroView::Percent(200),
        "displayzoom" => MacroView::Percent(args.int("percent", 0).unwrap_or(100).clamp(25, 400) as u16),
        _ => return None,
    })
}

/// Commands that open an editor of the program, as the dialog commands open a dialog.
pub(crate) const OPENS_EDITOR: &[&str] = &[
    "graphiccreatechart", "wpdraw", "graphiccreatebox", "wpspeller", "wpthesaurus", "wpgrammatik", "filemanager", "helpcontents", "helpmacromanual",
    "mail", "findfiles",
];

fn word(text: &str) -> CallArg {
    CallArg { name: None, expr: Expr::Literal(MacroValue::Str(text.to_string())) }
}

/// The token where the next word begins, as `DeleteWord` counts: the signs and spaces behind a word belong to it.
fn end_of_word(doc: &crate::Document, from: usize) -> usize {
    let at = |i: usize| doc.tokens().get(i).and_then(|t| t.to_plain_text()).filter(|c| *c != '\n');
    let mut i = from;
    while at(i).is_some_and(|c| c != ' ') {
        i += 1;
    }
    while at(i) == Some(' ') {
        i += 1;
    }
    i
}

/// The sentence around the cursor with the spaces behind it.
fn sentence(doc: &crate::Document) -> (usize, usize) {
    let (first, last) = doc.line_token_bounds(doc.cursor());
    let at = |i: usize| doc.tokens().get(i).and_then(|t| t.to_plain_text());
    let ends = |i: usize| i > first && at(i) != Some(' ') && at(i - 1) == Some(' ') && {
        let sign = (first..i).rev().find_map(|k| at(k).filter(|c| *c != ' '));
        matches!(sign, Some('.' | '!' | '?'))
    };
    let start = (first..=doc.cursor()).rev().find(|&i| ends(i)).unwrap_or(first);
    let end = (doc.cursor() + 1..last).find(|&i| ends(i)).unwrap_or(last);
    (start, end.max(start))
}

/// First and last token of the page the cursor is on.
fn page(host: &dyn MacroHost) -> Option<(usize, usize)> {
    let layout = match host.laid_out() {
        Some(layout) => layout,
        None => std::sync::Arc::new(crate::layout::layout_document_pages(host.document(), &crate::layout::FallbackMetrics, &Default::default())),
    };
    let at = host.document().cursor();
    let page = layout.pages.iter().find(|p| p.lines.iter().any(|l| l.start_token <= at && at <= l.end_token))?;
    let first = page.lines.iter().map(|l| l.start_token).min()?;
    Some((first.max(host.document().min_cursor()), page.lines.iter().map(|l| l.end_token).max()?))
}

/// Lines of text a screen of WP's window holds at its first size.
const SCREEN: usize = 40;

impl Interpreter {
    /// Carry out `name` if it is one of this module.
    pub(crate) fn wider(&mut self, name: &str, raw: &[CallArg], args: &[(Option<String>, MacroValue)], host: &mut dyn MacroHost) -> Result<bool, MacroError> {
        if let Some(view) = view_of(name, &Args(args)) {
            host.show_view(view);
            return Ok(true);
        }
        if OF_THE_WINDOW.contains(&name) {
            return Ok(true);
        }
        if let Some((_, same, given)) = SAME.iter().find(|s| s.0 == name) {
            if same.is_empty() {
                return Ok(true);
            }
            let own = [word(given)];
            self.exec_command(same, if given.is_empty() { raw } else { &own }, host)?;
            return Ok(true);
        }
        let all = Args(args);
        let again = |it: &mut Self, name: &str, host: &mut dyn MacroHost| it.exec_command(name, &[], host);
        match name {
            "minussign" => host.document_mut().insert_token(Token::Char('-')),
            "boldkey" => {
                let doc = host.document();
                let none = host.selection_anchor().is_none_or(|a| a == doc.cursor());
                let (lo, hi) = doc.word_bounds_at(doc.cursor());
                // Inside of a word the key takes the word.
                if none && lo < doc.cursor() && doc.cursor() < hi {
                    let at = doc.cursor();
                    host.document_mut().toggle_attribute_over(crate::Attribute::Bold, lo, hi);
                    host.document_mut().set_cursor(at + 1);
                } else {
                    self.exec_command("bold", &[], host)?;
                }
            }
            "attributenormal" => {
                let at = host.document().cursor();
                if let Some(anchor) = host.selection_anchor().filter(|a| *a != at) {
                    let (lo, hi) = (anchor.min(at), anchor.max(at));
                    host.document_mut().set_cursor(lo + 1);
                    for a in host.document().active_attributes() {
                        host.document_mut().toggle_attribute_over(a, lo, hi);
                    }
                } else {
                    let doc = host.document_mut();
                    // The cursor goes behind the codes that end the attributes.
                    while let Some(Token::AttrOff(_)) = doc.tokens().get(doc.cursor()) {
                        let next = doc.cursor() + 1;
                        doc.set_cursor(next);
                    }
                    for a in doc.active_attributes() {
                        doc.toggle_attribute(a);
                    }
                }
            }
            "convertcaseinitialcaps" | "convertcaselowercase" | "convertcaseuppercase" | "casetoggle" => {
                let doc = host.document();
                let (lo, hi) = match host.selection_anchor().filter(|a| *a != doc.cursor()) {
                    Some(a) => (a.min(doc.cursor()), a.max(doc.cursor())),
                    None => doc.word_bounds_at(doc.cursor()),
                };
                let small = (lo..hi).any(|i| doc.tokens().get(i).and_then(|t| t.to_plain_text()).is_some_and(char::is_lowercase));
                let mode = match name {
                    "convertcaseinitialcaps" => CaseMode::InitialCap,
                    "convertcaselowercase" => CaseMode::Lower,
                    "casetoggle" if !small => CaseMode::Lower,
                    _ => CaseMode::Upper,
                };
                host.document_mut().convert_case_range(lo, hi, mode);
                // The text is a block afterwards.
                host.set_selection_anchor((lo < hi).then_some(lo));
                host.document_mut().set_cursor(hi);
            }
            "deletetobeginningofword" => {
                let doc = host.document();
                let (at, lo) = (doc.cursor(), doc.word_bounds_at(doc.cursor()).0);
                host.document_mut().delete_range(lo.min(at), at);
            }
            "deletetoendofword" => {
                let at = host.document().cursor();
                let end = end_of_word(host.document(), at);
                host.document_mut().delete_range(at, end);
            }
            "deletetoendofpage" => {
                let at = host.document().cursor();
                if let Some((_, end)) = page(host).filter(|p| p.1 > at) {
                    host.document_mut().delete_range(at, end);
                }
            }
            "deleteword" => {
                let doc = host.document();
                let (lo, hi) = doc.word_bounds_at(doc.cursor());
                let lo = lo.min(doc.cursor());
                let end = end_of_word(doc, hi.max(doc.cursor()));
                host.set_selection_anchor(None);
                host.document_mut().delete_range(lo, end);
            }
            "pospagebottom" => {
                self.before_cursor_command(host);
                if let Some((_, end)) = page(host) {
                    host.document_mut().set_cursor(end);
                }
            }
            "posscreendown" | "posscreenup" => {
                let by = if name == "posscreendown" { "poslinedown" } else { "poslineup" };
                for _ in 0..SCREEN {
                    again(self, by, host)?;
                }
            }
            "posblockbeg" => {
                let at = host.document().cursor();
                if let Some(a) = host.selection_anchor() {
                    self.before_cursor_command(host);
                    host.document_mut().set_cursor(a.min(at));
                }
            }
            "posgoprevious" | "postablegoprevious" => {
                if let Some(at) = self.cursor_before {
                    self.before_cursor_command(host);
                    let end = host.document().tokens().len();
                    host.document_mut().set_cursor(at.min(end));
                }
            }
            "selectpagenext" | "selectpageprevious" | "selectscreendown" | "selectscreenup" | "selectcolumnbottom" | "selectcolumntop"
            | "selectcolumnnext" | "selectcolumnprevious" => {
                if name.starts_with("selectcolumn") && host.document().table_context_at_cursor().is_some() {
                    return self.select_cells(&name[12..], host).map(|()| true);
                }
                let anchor = host.selection_anchor().unwrap_or(host.document().cursor());
                host.set_selection_anchor(Some(anchor));
                let held = std::mem::replace(&mut self.select_mode, true);
                let done = match &name[6..] {
                    "pagenext" => again(self, "pospagebottom", host),
                    "pageprevious" => {
                        if let Some((first, _)) = page(host) {
                            host.document_mut().set_cursor(first);
                        }
                        Ok(())
                    }
                    rest => again(self, &format!("pos{}", rest.replace("column", "col")), host),
                };
                self.select_mode = held;
                done?;
            }
            "selectsentence" => {
                let all = sentence(host.document());
                select(host, all);
            }
            "selectsentencenext" | "selectsentenceprevious" => {
                let here = sentence(host.document());
                let doc = host.document();
                // The first time it takes the sentence of the cursor, then the one beside it.
                let begins = host.selection_anchor().is_some() && here.0 == doc.cursor();
                if host.selection_anchor().is_some() && !begins {
                    let next = if name.ends_with("next") { here.1.min(doc.tokens().len()) } else { here.0.saturating_sub(1).max(doc.min_cursor()) };
                    host.document_mut().set_cursor(next);
                }
                let all = sentence(host.document());
                select(host, all);
            }
            "reselectlastblock" => again(self, "reselectlastselection", host)?,
            "blockon" => {
                let at = host.document().cursor();
                host.set_selection_anchor(Some(at));
                self.select_mode = true;
            }
            "poscolbottom" | "postablecellbottom" | "postablecelltop" | "poscoltop" | "poscolnext" | "poscolprevious" | "postablecolumntop"
            | "postablecolumnbottom" | "postablecoltop" | "postablecolbottom" | "postablerowbegin" | "postablerowbeg" | "postablerowend" | "postablebegin"
            | "postableblockbeg" | "postableend" | "postablescreendown" | "postablescreenup" | "postablescreenleft" | "postablescreenright"
            | "poscolfirst" | "poscollast" => return self.move_in_table(name, host),
            "append" | "clipboardappendto" => self.append(host),
            "copyandpaste" => again(self, "editcopy", host)?,
            "cutandpaste" => again(self, "editcut", host)?,
            "blocksave" | "selectsave" | "appendtofile" => {
                let doc = host.document();
                let Some(a) = host.selection_anchor().filter(|a| *a != doc.cursor()) else { return self.not_found(name).map(|()| true) };
                let part = doc.only_range(a.min(doc.cursor()), a.max(doc.cursor()));
                let file = all.text("filename", 0).unwrap_or_default();
                let fail = |e: String| MacroError::RuntimeError(format!("{name}: {file}: {e}"));
                if host.file_in_use(&file) {
                    return Err(fail("the file is open".into()));
                }
                let whole = match std::fs::read(&file) {
                    Err(e) if name == "appendtofile" && e.kind() != std::io::ErrorKind::NotFound => return Err(fail(e.to_string())),
                    Ok(old) if name == "appendtofile" => {
                        let mut old = crate::convert::import_document(&old, None, Some(std::path::Path::new(&file)), None).map_err(|e| fail(e.to_string()))?.0;
                        old.set_cursor(old.tokens().len());
                        let text = part.copied_range(part.min_cursor(), part.tokens().len());
                        old.insert_copied_from(part.wpd_prefix(), &text);
                        old
                    }
                    _ => part,
                };
                crate::atomic_write(&file, &whole.to_wpd_bytes()).map_err(|e| fail(e.to_string()))?;
            }
            "fileinsert" => {
                let file = all.text("filename", 0).unwrap_or_default();
                let fail = |e: String| MacroError::RuntimeError(format!("{name}: {file}: {e}"));
                let bytes = std::fs::read(&file).map_err(|e| fail(e.to_string()))?;
                let doc = crate::convert::import_document(&bytes, None, Some(std::path::Path::new(&file)), None).map_err(|e| fail(e.to_string()))?.0;
                let text = doc.copied_range(doc.min_cursor(), doc.tokens().len());
                host.document_mut().insert_copied_from(doc.wpd_prefix(), &text);
            }
            "cleardoc" => {
                let doc = host.document_mut();
                let (first, last) = (doc.min_cursor(), doc.tokens().len());
                doc.delete_range(first, last);
                doc.replace_body_tokens_preserving_prefix(Vec::new());
                host.set_selection_anchor(None);
            }
            "forcepage" => {
                let force = match all.choice("evenoddnew", 0, &["even", "odd", "new"]) {
                    Some(0) => ForcedPage::Even,
                    Some(1) => ForcedPage::Odd,
                    _ => ForcedPage::New,
                };
                host.document_mut().insert_force_page(force);
            }
            "paragraphspacing" | "firstlineindent" | "marginadjustleft" | "marginadjustright" => {
                let doc = host.document_mut();
                let mut spec = doc.paragraph_format_at_cursor();
                let size = all.wpu("width", 0).or(all.wpu("amttoadjust", 0)).unwrap_or(0).clamp(-30_000, 30_000) as i16;
                match name {
                    "paragraphspacing" => spec.spacing_fp16 = (all.get("amtspc", 0).map_or(1.0, MacroValue::as_f64).clamp(0.5, 160.0) * 65536.0) as u32,
                    "firstlineindent" => spec.first_line_wpu = size,
                    "marginadjustleft" => spec.left_adjust_wpu = size,
                    _ => spec.right_adjust_wpu = size,
                }
                doc.set_paragraph_format(&spec);
            }
            "headerseparationdistance" | "footerseparationdistance" => {
                let size = Wpu(all.wpu("distance", 0).unwrap_or(200));
                let code = if name.starts_with("header") { RawVariableFunction::header_distance(size) } else { RawVariableFunction::footer_distance(size) };
                host.document_mut().insert_paragraph_code(code);
            }
            "bookmarkblock" | "bookmarkmove" | "bookmarkrename" => {
                let old = all.text(if name == "bookmarkrename" { "oldname" } else { "name" }, 0).unwrap_or_default();
                let at = host.document().cursor();
                if name == "bookmarkblock" {
                    let Some(a) = host.selection_anchor().filter(|a| *a != at) else { return self.not_found(name).map(|()| true) };
                    host.document_mut().insert_selected_bookmark(&old, a.min(at), a.max(at));
                    host.set_selection_anchor(None);
                    return Ok(true);
                }
                let Some(there) = host.document().find_bookmark(&old) else { return self.not_found(name).map(|()| true) };
                let doc = host.document_mut();
                let mut at = if name == "bookmarkmove" { at } else { there };
                doc.remove_code(there);
                at -= usize::from(there < at);
                doc.set_cursor(at);
                doc.insert_bookmark(&all.text("newname", 1).unwrap_or(old));
            }
            "commentconvert" => {
                let doc = host.document_mut();
                let comment = |i: &usize| matches!(&doc.tokens()[*i], Token::RawVariable(v) if v.comment_pid().is_some());
                // The one behind the cursor, or else the last one in front of it.
                let at = (doc.cursor()..doc.tokens().len()).find(comment).or_else(|| (doc.min_cursor()..doc.cursor()).rev().find(comment));
                let Some(at) = at else { return self.not_found(name).map(|()| true) };
                doc.convert_comment_to_text(at);
            }
            _ if name.starts_with("outline") && self.outline_command(name, host)? => {}
            "repeatvalue" | "repeatset" => self.repeat = all.int("value", 0).unwrap_or(1).clamp(1, 1000) as usize,
            "tablequicksum" => drop(host.document_mut().quick_sum()),
            "tabletexttoformula" => {
                let doc = host.document_mut();
                let Some(cell) = doc.cell_body_at_cursor() else { return Ok(true) };
                let text = doc.plain_text_range(cell.start, cell.end);
                let format = doc.table_cell_style(None, None).map(|s| s.num_format).unwrap_or_default();
                doc.set_table_cell_formula(None, None, text.trim(), format);
            }
            "tableconvertfrom" => {
                let at = host.document().cursor();
                let Some(a) = host.selection_anchor().filter(|a| *a != at) else { return self.not_found(name).map(|()| true) };
                host.set_selection_anchor(None);
                host.document_mut().tabular_to_table(a.min(at), a.max(at));
            }
            "pospage" => {
                let wanted = all.int("page", 2).unwrap_or(1).max(1) as u32;
                let layout = host.laid_out();
                let page = layout.as_ref().and_then(|l| l.pages.iter().find(|p| p.displayed_page_number == wanted));
                if let Some(first) = page.and_then(|p| p.lines.iter().map(|l| l.start_token).min()) {
                    self.before_cursor_command(host);
                    let first = first.max(host.document().min_cursor());
                    host.document_mut().set_cursor(first);
                }
            }
            "undelete" => {
                let which = all.int("which", 0).unwrap_or(1).clamp(1, 3) as usize;
                if let Some((text, prefix)) = self.deleted.iter().rev().nth(which - 1).cloned() {
                    host.document_mut().insert_copied_from(prefix.as_ref(), &text);
                }
            }
            "countercreate" | "counterdelete" | "countereditlevel" | "countereditlevelmethod" | "countereditmethod" | "countereditname"
            | "countersetmethod" | "countersetvalue" => self.counter_command(name, args, host),
            "mergeenvelope" => self.envelope.on = all.flag("state", 0, ["off", "on"]).unwrap_or(true),
            "mergeenvelopedefinitionbegin" => {
                if self.envelope.outer.is_none() {
                    host.set_selection_anchor(None);
                    self.envelope.outer = Some(std::mem::take(host.document_mut()));
                }
            }
            "mergeenvelopedefinitionend" => {
                if let Some(outer) = self.envelope.outer.take() {
                    host.set_selection_anchor(None);
                    self.envelope.form = Some(std::mem::replace(host.document_mut(), outer));
                }
            }
            "sorttype" | "sortkeys" | "sortaction" | "sortselectstring" | "sortcaseorder" => self.sort_setting(name, args),
            "tabadd" | "tabdelete" => {
                use crate::codes::{TabAlign, TabStop};
                let place = all.wpu("position", 0).unwrap_or(0).clamp(0, 60_000) as u16;
                let kind = all.choice("type", 1, &["tableft", "tabcenter", "tabright", "tabdecimal"]);
                let word = all.text("type", 1).unwrap_or_default().to_ascii_lowercase();
                let doc = host.document_mut();
                let mut set = doc.active_tab_set_at_cursor();
                set.stops.retain(|s| s.pos_wpu != place);
                if name == "tabadd" {
                    let align = match kind.map_or(&word[..], |k| ["tabl", "tabc", "tabr", "tabd"][k & 3]).get(..4) {
                        Some("tabc") => TabAlign::Center,
                        Some("tabr") => TabAlign::Right,
                        Some("tabd") => TabAlign::Decimal,
                        _ => TabAlign::Left,
                    };
                    let dot_leader = kind.is_some_and(|k| k >= 16) || word.trim_end_matches('!').ends_with("dot");
                    set.stops.push(TabStop { pos_wpu: place, align, dot_leader });
                }
                doc.insert_paragraph_code(RawVariableFunction::tab_set(&set));
            }
            "papersizeselect" => {
                let (w, h) = (all.wpu("width", 1).unwrap_or(10_200), all.wpu("height", 2).unwrap_or(13_200));
                host.document_mut().insert_paper_size(Wpu(w), Wpu(h));
            }
            "hypertextdelete" => {
                let at = host.document().cursor();
                if !host.document_mut().remove_hyperlink_at(at) {
                    self.not_found(name)?;
                }
            }
            "outlinesetparagraphnumber" => {
                let level: Vec<u32> = all.text("wordstring", 0).unwrap_or_default().split(['.', ',']).filter_map(|n| n.trim().parse().ok()).collect();
                host.document_mut().set_outline_numbers(&level);
            }
            "docsumset" | "docsumsetfull" => {
                let doc = host.document_mut();
                let mut sum = doc.document_summary().unwrap_or_default();
                let value = all.text("docsumfielddata", 1).unwrap_or_default();
                let field = match &all.text("docsumfieldname", 0).unwrap_or_default().trim_end_matches('!').to_ascii_lowercase()[..] {
                    "abstract" | "1" => &mut sum.abstract_text,
                    "account" | "2" => &mut sum.account,
                    "author" | "5" => &mut sum.author,
                    "descriptivename" | "17" => &mut sum.descriptive_name,
                    "keywords" | "26" => &mut sum.keywords,
                    "subject" | "46" => &mut sum.subject,
                    "typist" | "48" => &mut sum.typist,
                    other => {
                        let what = format!("DocSumSet ({other})");
                        self.say_unknown(what);
                        return Ok(true);
                    }
                };
                *field = value;
                doc.set_document_summary(&sum);
            }
            "directorycreate" | "filecopy" | "filemove" | "filedelete" | "fileremovedirectory" | "filechangedir" | "environmentset" => {
                let (from, to) = (args.first().map(|a| a.1.as_string()).unwrap_or_default(), args.get(1).map(|a| a.1.as_string()).unwrap_or_default());
                // A copy onto itself would empty the file.
                let same = |a: &str, b: &str| std::fs::canonicalize(a).ok().is_some_and(|a| std::fs::canonicalize(b).is_ok_and(|b| a == b));
                let done = match name {
                    "directorycreate" => std::fs::create_dir(&from),
                    "filecopy" if same(&from, &to) => Err(std::io::Error::other("the file cannot be copied onto itself")),
                    "filecopy" | "filemove" if host.file_in_use(&to) => Err(std::io::Error::other(format!("{to} is open"))),
                    "filemove" | "filedelete" if host.file_in_use(&from) => Err(std::io::Error::other("the file is open")),
                    "filecopy" => std::fs::copy(&from, &to).map(|_| ()),
                    "filemove" => std::fs::rename(&from, &to),
                    "filedelete" => std::fs::remove_file(&from),
                    "fileremovedirectory" => std::fs::remove_dir(&from),
                    // Names without a folder are looked for there from now on.
                    "filechangedir" => match std::fs::canonicalize(self.in_folder(&from)) {
                        Ok(folder) if folder.is_dir() => {
                            self.folder = Some(folder);
                            Ok(())
                        }
                        Ok(_) => Err(std::io::Error::other("is no folder")),
                        Err(e) => Err(e),
                    },
                    _ => {
                        self.messages.push("EnvironmentSet: a macro does not change the environment of the program; skipped".into());
                        Ok(())
                    }
                };
                done.map_err(|e| MacroError::RuntimeError(format!("{name}: {from}: {e}")))?;
            }
            "run" | "nest" | "macrofileplay" => self.play_other(name, &args.first().map(|a| a.1.as_string()).unwrap_or_default(), host)?,
            "chain" => self.chained = args.first().map(|a| a.1.as_string()),
            "varassign" => self.set_variable(&all.text("varname", 0).unwrap_or_default(), all.get("varvalue", 1).cloned().unwrap_or(MacroValue::Empty)),
            "vardiscard" => self.drop_variable(&all.text("varname", 0).unwrap_or_default()),
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// The commands of Insert > Other > Counter. Only the last two write a code.
    fn counter_command(&mut self, name: &str, args: &[(Option<String>, MacroValue)], host: &mut dyn MacroHost) {
        use crate::codes::{CounterCode, PageNumberMethod as M, RawVariableFunction, Token};
        let all = Args(args);
        let counter = all.get("countername", 0).or(all.get("oldname", 0)).map(MacroValue::as_string).unwrap_or_default();
        let method = |key: &str, at| {
            let word = all.get(key, at).map(MacroValue::as_string).unwrap_or_default().to_lowercase();
            let number = word.parse::<u8>().ok();
            number.and_then(M::from_wpd_code).unwrap_or(match word.trim_end_matches('!') {
                "lowletter" | "lowerletter" => M::LowerAlpha,
                "upletter" | "upperletter" => M::UpperAlpha,
                "lowroman" | "lowerroman" => M::LowerRoman,
                "uproman" | "upperroman" => M::UpperRoman,
                _ => M::Arabic,
            })
        };
        let known = host.document().wpd_prefix().and_then(|p| p.counter_by_name(&counter));
        let doc = host.document_mut();
        if name == "countercreate" {
            let methods = [method("method", 1); 5];
            doc.store_counter(Some(&counter), &crate::wpd::CounterPacketDef { name: crate::outline::counter_name(&counter), levels: 1, methods, initial_values: [1; 5] });
            return;
        }
        let Some((pid, mut def)) = known else {
            return host.log_message(&format!("{name}: there is no counter {counter}"));
        };
        let level = |key: &str| (all.int(key, 1).unwrap_or(1).clamp(1, 5) - 1) as usize;
        match name {
            "countereditlevel" => def.levels = all.int("newnumlvls", 1).unwrap_or(1).clamp(1, 5) as u8,
            "countereditlevelmethod" => def.methods[level("levelnum")] = method("newmethod", 2),
            "countereditmethod" => def.methods = [method("newmethod", 1); 5],
            "countereditname" => def.name = crate::outline::counter_name(&all.get("newname", 1).map(MacroValue::as_string).unwrap_or_default()),
            "counterdelete" => {
                doc.delete_counter(pid);
                return;
            }
            "countersetmethod" => {
                let op = CounterCode::Methods(level("counterlevel"), vec![method("method", 2)]);
                doc.insert_token(Token::RawVariable(RawVariableFunction::counter_code(pid, &op)));
                return;
            }
            _ => {
                let values: Vec<u16> = args.iter().skip(1).take(5).map(|a| a.1.as_i64().clamp(0, 0xFFFF) as u16).collect();
                doc.insert_token(Token::RawVariable(RawVariableFunction::counter_code(pid, &CounterCode::Set(0, values))));
                return;
            }
        }
        if !def.name.is_empty() {
            doc.store_counter(Some(&counter), &def);
        }
    }

    fn outline_command(&mut self, name: &str, host: &mut dyn MacroHost) -> Result<bool, MacroError> {
        let Some((what, family)) = name.strip_prefix("outlinefamily").map(|w| (w, true)).or(name.strip_prefix("outlineparagraph").map(|w| (w, false))) else {
            let down = match name {
                "outlineup" => false,
                "outlinedown" | "outlineright" => true,
                "outlinebodytext" | "outlinebodytexttoggle" => {
                    let doc = host.document_mut();
                    if !doc.outline_item_to_text() {
                        doc.insert_paragraph_number(1);
                    }
                    return Ok(true);
                }
                "outlineon" => {
                    // An empty paragraph becomes an item; text stays as it is.
                    let doc = host.document_mut();
                    let (start, end) = doc.line_token_bounds(doc.cursor());
                    if !doc.tokens().iter_range(start..end).any(|t| t.to_plain_text().is_some_and(|c| c != '\n')) {
                        doc.insert_outline_item(1, false, "");
                    }
                    return Ok(true);
                }
                "outlineoff" => return Ok(true),
                _ => return Ok(false),
            };
            self.to_outline_item(host, |items, at, cursor| if down { items.iter().position(|i| i.text > cursor) } else { at.checked_sub(1) });
            return Ok(true);
        };
        match what {
            "select" | "cut" | "copy" | "delete" => {
                let Some(part) = host.document().outline_part(family) else { return self.not_found(name).map(|()| true) };
                match what {
                    "select" => select(host, (part.start, part.end)),
                    "delete" => {}
                    _ => self.copy(host, part.start, part.end),
                }
                if matches!(what, "cut" | "delete") {
                    host.set_selection_anchor(None);
                    host.document_mut().delete_range(part.start, part.end);
                    host.document_mut().outline_changed();
                    let cursor = host.document().cursor();
                    if let Some(next) = host.document().outline_items().into_iter().find(|i| i.all.start == cursor) {
                        host.document_mut().set_cursor(next.text);
                    }
                }
            }
            "dragup" | "dragdown" if !family => drop(host.document_mut().move_outline_item(what == "dragdown")),
            "up" | "left" if family => self.to_outline_item(host, |items, at, cursor| {
                if items[at].text != cursor { Some(at) } else { (0..at).rev().find(|&i| items[i].level <= items[at].level) }
            }),
            "right" if family => self.to_outline_item(host, |items, _, cursor| items.iter().position(|i| i.text > cursor)),
            "down" if family => {
                let found = host.document().outline_item_here().is_some_and(|(items, at)| items[at + 1..].iter().any(|i| i.level <= items[at].level));
                if found {
                    self.to_outline_item(host, |items, at, _| (at + 1..items.len()).find(|&i| items[i].level <= items[at].level));
                } else {
                    self.exec_command("posdocbottom", &[], host)?;
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// The cursor goes to the text of the item that `choose` names: of all items, the one it is in, and its place.
    fn to_outline_item(&mut self, host: &mut dyn MacroHost, choose: impl Fn(&[crate::document::OutlineItem], usize, usize) -> Option<usize>) {
        let Some((items, at)) = host.document().outline_item_here() else { return };
        if let Some(to) = choose(&items, at, host.document().cursor()).and_then(|i| items.get(i)) {
            self.before_cursor_command(host);
            host.document_mut().set_cursor(to.text);
        }
    }

    fn sort_setting(&mut self, name: &str, args: &[(Option<String>, MacroValue)]) {
        use crate::merge::{SortKey, SortKeyType, SortOrder, SortRecordType};
        let all = Args(args);
        let sort = self.sort.get_or_insert_default();
        match name {
            "sorttype" => {
                sort.record_type = match all.choice("sorttype", 0, &["paragraphsort", "linesort", "columnsort", "tablesort", "mergesort"]) {
                    Some(0) => SortRecordType::Paragraph,
                    Some(3) => SortRecordType::TableRow,
                    Some(4) => SortRecordType::MergeRecord,
                    _ => SortRecordType::Line,
                };
            }
            "sortkeys" => {
                let word = |v: &MacroValue| v.as_string().trim_end_matches('!').to_ascii_lowercase();
                let keys = args.chunks(5).map(|k| {
                    let number = |i: usize| k.get(i).map_or(1, |a| a.1.as_i64());
                    let is = |i: usize, name: &str| k.get(i).is_some_and(|a| word(&a.1) == name || word(&a.1) == "1");
                    SortKey {
                        field: number(0).max(1) as usize,
                        line: number(1).max(1) as usize,
                        word: number(2) as i32,
                        key_type: if is(3, "numeric") { SortKeyType::Numeric } else { SortKeyType::Alpha },
                        order: if is(4, "descending") { SortOrder::Descending } else { SortOrder::Ascending },
                    }
                });
                sort.keys = keys.collect();
            }
            "sortselectstring" => sort.select_expr = all.text("selectstring", 0),
            _ => {}
        }
    }

    /// The text of the block goes behind what the clipboard holds.
    fn append(&mut self, host: &mut dyn MacroHost) {
        let doc = host.document();
        let Some(a) = host.selection_anchor().filter(|a| *a != doc.cursor()) else { return };
        let old = host.clipboard_get();
        let mut both = crate::Document::new();
        match &self.copied {
            Some((text, copied, prefix)) if *text == old => both.insert_copied_from(prefix.as_ref(), copied),
            _ => both.insert_str(&old),
        }
        let (lo, hi) = (a.min(doc.cursor()), a.max(doc.cursor()));
        both.insert_copied_from(doc.wpd_prefix(), &doc.copied_range(lo, hi));
        let text = both.plain_text();
        let copied = both.copied_range(both.min_cursor(), both.tokens().len());
        host.clipboard_set(&text);
        self.appended = true;
        self.copied = Some((text, copied, both.wpd_prefix().cloned()));
    }

    fn move_in_table(&mut self, name: &str, host: &mut dyn MacroHost) -> Result<bool, MacroError> {
        let Some(here) = host.document().table_context_at_cursor() else {
            // Outside of a table the commands for columns go to the page.
            let to = match name {
                "poscoltop" => page(host).map(|p| p.0),
                "poscolbottom" => page(host).map(|p| p.1),
                _ => None,
            };
            if let Some(to) = to {
                self.before_cursor_command(host);
                host.document_mut().set_cursor(to);
            }
            return Ok(true);
        };
        let at = host.document().cursor();
        let (mut row, mut col) = (here.row, here.col);
        match name {
            "poscolfirst" | "poscollast" => return Ok(true),
            "poscolbottom" | "postablecellbottom" => {
                self.before_cursor_command(host);
                let doc = host.document_mut();
                // The start of the last line of the cell.
                let last = (here.cell_body_start..here.cell_body_end).rev().find(|&i| doc.tokens()[i].is_paragraph_end());
                doc.set_cursor(last.map_or(here.cell_body_start, |i| i + 1));
                return Ok(true);
            }
            "poscoltop" | "postablecelltop" if at != here.cell_body_start || name == "postablecelltop" => {}
            "poscoltop" | "poscolprevious" => return self.exec_command("postablecellprevious", &[], host).map(|()| true),
            "poscolnext" => return self.exec_command("postablecellnext", &[], host).map(|()| true),
            "postablecolumntop" | "postablecoltop" | "postablescreenup" => row = 0,
            "postablecolumnbottom" | "postablecolbottom" => row = here.num_rows.saturating_sub(1),
            "postablerowbegin" | "postablerowbeg" | "postablescreenleft" => col = 0,
            "postablerowend" | "postablescreenright" => col = here.num_cols.saturating_sub(1),
            "postablebegin" | "postableblockbeg" => (row, col) = (0, 0),
            _ => (row, col) = (here.num_rows.saturating_sub(1), here.num_cols.saturating_sub(1)),
        }
        let cell = format!("{}{}", crate::macro_engine::col_idx_to_letters(col), row + 1);
        let in_this = |to: &usize| (here.table_start_tok..here.table_end_tok).contains(to);
        if let Some(to) = host.document().find_table_cell(&cell).filter(in_this) {
            self.before_cursor_command(host);
            host.document_mut().set_cursor(to);
            if name == "postablescreendown" {
                let end = host.document().cell_body_at_cursor().map_or(to, |c| c.end);
                host.document_mut().set_cursor(end);
            }
        }
        Ok(true)
    }

    /// `SelectColumnNext` and the like in a table: whole cells, from the one of the cursor.
    fn select_cells(&mut self, where_to: &str, host: &mut dyn MacroHost) -> Result<(), MacroError> {
        let Some(from) = host.document().cell_body_at_cursor() else { return Ok(()) };
        match where_to {
            "bottom" => {
                let at = host.document().cursor();
                select(host, (at, from.end));
            }
            "next" | "previous" => {
                self.exec_command(&format!("postablecell{where_to}"), &[], host)?;
                let to = host.document().cell_body_at_cursor().unwrap_or(from.clone());
                select(host, (from.start.min(to.start), from.end.max(to.end)));
            }
            _ => {}
        }
        Ok(())
    }
}

fn select(host: &mut dyn MacroHost, (from, to): (usize, usize)) {
    host.set_selection_anchor((from != to).then_some(from));
    host.document_mut().set_cursor(to);
}
