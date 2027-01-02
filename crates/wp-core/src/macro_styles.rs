//! Macro commands that change styles. Between `StyleEditBegin` and `StyleEditEnd` live WP 8.1 takes the commands for
//! the name, the description, the type and the Enter key; commands that write codes go into the style only between
//! `StyleCodes` and `SubstructureExit`, otherwise into the document.

use crate::codes::Token;
use crate::macro_engine::{Interpreter, MacroError, MacroHost, MacroValue};
use crate::macro_format::Args;
use crate::style_contents::EditedStyle;
use crate::{StyleEnter, StyleKind, StyleProperties};

/// A style that is edited, as it was.
pub(crate) struct Edited {
    style: EditedStyle,
    properties: Option<StyleProperties>,
    contents: Vec<Token>,
}

fn named(host: &mut dyn MacroHost, wanted: &str, add: bool) -> Option<EditedStyle> {
    let plain = wanted.trim_end_matches('!').to_ascii_lowercase();
    if matches!(&plain[..], "docstyle" | "documentstyle" | "doc") {
        return Some(EditedStyle::Document);
    }
    let doc = host.document_mut();
    if let Some(s) = doc.styles().into_iter().find(|s| s.name.eq_ignore_ascii_case(wanted)) {
        return Some(EditedStyle::Style(s.pid));
    }
    let number = crate::system_styles::number_of(wanted).filter(|_| add)?;
    doc.system_style_packet(number).map(EditedStyle::Style)
}

impl Interpreter {
    pub(crate) fn style_command(&mut self, name: &str, args: &[(Option<String>, MacroValue)], host: &mut dyn MacroHost) -> Result<bool, MacroError> {
        let all = Args(args);
        let word = |name: &str, at: usize| all.text(name, at).unwrap_or_default();
        let plain = |name: &str, at: usize| word(name, at).trim_end_matches('!').to_ascii_lowercase();
        let change = |it: &Self, host: &mut dyn MacroHost, f: &dyn Fn(&mut StyleProperties)| {
            let Some(Edited { style: EditedStyle::Style(pid), .. }) = &it.edited_style else { return };
            if let Some(mut p) = host.document().style_properties(*pid) {
                f(&mut p);
                host.document_mut().set_style_properties(*pid, &p);
            }
        };
        match name {
            "styleeditbegin" => {
                let Some(style) = named(host, &word("style", 0), true) else { return self.not_found(name).map(|()| true) };
                let properties = if let EditedStyle::Style(pid) = style { host.document().style_properties(pid) } else { None };
                self.edited_style = Some(Edited { style, properties, contents: host.document().style_contents(style).unwrap_or_default() });
            }
            "initialcodesdoc" => drop(crate::macro_parts::enter_style(&mut self.parts, host, EditedStyle::Document)),
            "stylecodes" => {
                if let Some(style) = self.edited_style.as_ref().map(|e| e.style) {
                    crate::macro_parts::enter_style(&mut self.parts, host, style);
                }
            }
            "styleeditend" => {
                let keep = plain("state", 0) != "cancel" && word("state", 0) != "0";
                while crate::macro_parts::in_style(&self.parts) {
                    crate::macro_parts::leave(&mut self.parts, host, keep, &mut self.box_text);
                }
                if let Some(old) = self.edited_style.take().filter(|_| !keep) {
                    if let (EditedStyle::Style(pid), Some(p)) = (old.style, &old.properties) {
                        host.document_mut().set_style_properties(pid, p);
                    }
                    host.document_mut().set_style_contents(old.style, &old.contents);
                }
            }
            "styledescription" => change(self, host, &|p| p.description = word("description", 0)),
            "stylerename" => change(self, host, &|p| p.name = word("name", 0)),
            "styletype" => change(self, host, &|p| {
                p.kind = match &plain("type", 0)[..] {
                    "openstyle" | "1" => StyleKind::Open,
                    "characterstyle" | "2" => StyleKind::Character,
                    _ => StyleKind::Paragraph,
                };
            }),
            "styleenterkeysetting" => change(self, host, &|p| {
                p.enter = match &plain("action", 0)[..] {
                    "hardreturn" | "0" => StyleEnter::HardReturn,
                    "styleoff" | "4" => StyleEnter::Off,
                    _ => StyleEnter::Again,
                };
            }),
            "stylelinkto" => {
                if let Some(EditedStyle::Style(next)) = named(host, &word("style", 0), true) {
                    change(self, host, &|p| p.enter = StyleEnter::Other(next));
                }
            }
            "styledelete" => {
                let with_codes = !matches!(&plain("codes", 1)[..], "leavingcodes" | "5");
                match named(host, &word("style", 0), false) {
                    Some(EditedStyle::Style(pid)) => drop(host.document_mut().delete_style(pid, with_codes)),
                    _ => return self.not_found(name).map(|()| true),
                }
            }
            "stylesave" => {
                let file = word("filename", 0);
                let fail = |e: String| MacroError::RuntimeError(format!("StyleSave: {file}: {e}"));
                if host.file_in_use(&file) {
                    return Err(fail("the file is open".into()));
                }
                let all: Vec<u16> = host.document().own_styles().into_iter().map(|s| s.pid).collect();
                crate::atomic_write(&file, &host.document().style_file(&all).to_wpd_bytes()).map_err(|e| fail(e.to_string()))?;
            }
            "styleretrieve" => {
                let file = word("file", 0);
                let fail = |e: String| MacroError::RuntimeError(format!("StyleRetrieve: {file}: {e}"));
                let bytes = std::fs::read(&file).map_err(|e| fail(e.to_string()))?;
                let from = crate::Document::from_wpd_bytes(&bytes).map_err(|e| fail(e.to_string()))?;
                for s in from.own_styles() {
                    host.document_mut().copy_style_from(&from, s.pid);
                }
            }
            "stylecopy" => {
                let Some(EditedStyle::Style(pid)) = named(host, &word("style", 0), false) else { return self.not_found(name).map(|()| true) };
                let new = word("newname", 3);
                host.document_mut().duplicate_style(pid, &new);
            }
            "styleoff" => {
                // The cursor goes behind the end of the style.
                let doc = host.document_mut();
                let end = doc.end_of_style_here();
                if let Some(end) = end {
                    doc.set_cursor(end);
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}
