//! Files that WP's converter wrote and WP 8.1 has not opened yet.
//!
//! The converter names WP's system styles (the document's initial style, those of headers, footers and
//! notes) with a hash of 0 and leaves the place for their codes empty: `DD 0A <packet> 00 00 <number>`,
//! `DD 0B`. Opening such a file WP puts the codes of the packet between the two, those of styles in
//! the style with them, and so does this. Without it the document would begin without its initial font,
//! justification and binding offset, and notes would have no number.
//!
//! WP also puts a return in front of some codes that stand inside a line, and drops attributes around nothing.

use super::prefix::{WpdPrefix, PACKET_SUBDOCUMENT};
use crate::codes::Token;
use std::collections::BTreeMap;
use std::rc::Rc;

/// Styles that call each other deeper than this are damaged.
const MAX_DEPTH: u8 = 4;
/// Most codes taken from one style with those it calls, and for a whole file. Only damaged files have more.
const MAX_CODES_OF_STYLE: usize = 4096;
const MAX_CODES: usize = 1 << 20;

/// What the styles of a file hold, read once for each.
#[derive(Default)]
struct Styles {
    read: BTreeMap<u16, Rc<Style>>,
    /// Codes put into the text so far.
    put_in: usize,
}

#[derive(Default)]
struct Style {
    /// Its start codes with those of the styles it calls, without the marks around them.
    codes: Vec<Token>,
    /// The end of Block Protect among its end codes.
    protection_end: Option<Token>,
    /// There is such a style.
    known: bool,
}

impl Styles {
    fn get(&mut self, prefix: &WpdPrefix, pid: u16, depth: u8) -> Rc<Style> {
        if let Some(style) = self.read.get(&pid) {
            return Rc::clone(style);
        }
        // One that calls itself finds nothing.
        self.read.insert(pid, Rc::default());
        let Some(style) = prefix.packet_by_id(pid).and_then(|p| p.parse_style_data()) else { return Rc::default() };
        let codes = [style.on_part1, style.on_part2].concat();
        let mut out = Style { known: true, ..Style::default() };
        for (at, tok) in codes.iter().enumerate() {
            if out.codes.len() >= MAX_CODES_OF_STYLE {
                break;
            }
            if let Some(inner) = unopened(&codes, at).filter(|_| depth < MAX_DEPTH) {
                out.codes.extend_from_slice(&self.get(prefix, inner, depth + 1).codes);
            } else if !matches!(tok, Token::RawVariable(v) if v.is_open_style_on() || v.is_open_style_off()) {
                out.codes.push(tok.clone());
            }
        }
        out.codes.truncate(MAX_CODES_OF_STYLE);
        out.protection_end = [style.off_part1, style.off_part2]
            .into_iter()
            .flatten()
            .find(|t| matches!(t, Token::RawVariable(v) if v.block_protect() == Some(false)));
        let out = Rc::new(out);
        self.read.insert(pid, Rc::clone(&out));
        out
    }
}

/// Packet of a style that begins at `tokens[at]` and was never given its codes.
fn unopened(tokens: &[Token], at: usize) -> Option<u16> {
    let (Some(Token::RawVariable(on)), Some(Token::RawVariable(off))) = (tokens.get(at), tokens.get(at + 1)) else {
        return None;
    };
    let (pid, hash) = on.style_pid_and_hash()?;
    (on.is_open_style_on() && off.is_open_style_off() && pid != 0 && hash == 0).then_some(pid)
}

/// `tokens` with the codes of the styles that lack them, or `None` if none does.
fn completed(styles: &mut Styles, prefix: &WpdPrefix, tokens: &[Token]) -> Option<Vec<Token>> {
    let mut out = Vec::new();
    let mut from = 0;
    for at in 0..tokens.len() {
        let Some(pid) = unopened(tokens, at) else { continue };
        let style = styles.get(prefix, pid, 0);
        if style.codes.is_empty() || styles.put_in + style.codes.len() > MAX_CODES {
            continue;
        }
        styles.put_in += style.codes.len();
        out.extend_from_slice(&tokens[from..=at]);
        out.extend_from_slice(&style.codes);
        from = at + 1;
    }
    if from == 0 {
        return None;
    }
    out.extend_from_slice(&tokens[from..]);
    Some(out)
}

/// The return WP 8.1 puts in by itself, `[THRt]`.
const TEMPORARY_RETURN: u8 = 0xB9;

/// The return that goes in front of a code inside a line: one that must stand at the start of a line gets a
/// temporary one. Read from 48 places in the files WP saved; codes for spacing, tabs and note options
/// stay in the line (docs/re/27-line-breaking.md). WP drops a code that changes nothing, without a return.
fn return_before(code: &Token) -> Option<Token> {
    match code {
        Token::MarginTop(_) | Token::MarginBottom(_) => Some(Token::RawSingleByte(TEMPORARY_RETURN)),
        Token::RawVariable(v) => match (v.group, v.subgroup) {
            (0xD3, 0x05) | (0xD1, 0x00 | 0x01 | 0x03) => Some(Token::RawSingleByte(TEMPORARY_RETURN)),
            // The definition of a generated list begins a paragraph.
            (0xD3, 0x16) => Some(Token::HardReturn),
            _ => None,
        },
        _ => None,
    }
}

/// Put in the returns of [`return_before`].
fn with_returns(tokens: Vec<Token>) -> Vec<Token> {
    let mut places = Vec::new();
    let mut in_line = false;
    // Values in force: justification, top and bottom margin.
    let mut now = [0, 1200, 1200];
    for (at, tok) in tokens.iter().enumerate() {
        let set = match tok {
            Token::RawVariable(v) if (v.group, v.subgroup) == (0xD3, 0x05) => v
                .non_deletable_and_deletable()
                .and_then(|(nd, _)| nd.first().map(|&b| (0, i32::from(b)))),
            Token::MarginTop(w) => Some((1, w.0)),
            Token::MarginBottom(w) => Some((2, w.0)),
            _ => None,
        };
        if let Some((what, value)) = set {
            if std::mem::replace(&mut now[what], value) == value {
                continue;
            }
        }
        let ends = tok.is_paragraph_end() || matches!(tok, Token::RawSingleByte(0x87 | TEMPORARY_RETURN));
        if ends {
            in_line = false;
        } else if in_line && return_before(tok).is_some() {
            places.push(at);
            in_line = false;
        } else if tok.is_tab() || matches!(tok, Token::RawVariable(v) if v.group == 0xE0) {
            // Centered and right-aligned text passes over tabs.
            in_line |= !matches!(now[0], 2 | 3);
        } else if tok.to_plain_text().is_some() || matches!(tok, Token::RawVariable(v) if (v.group, v.subgroup) == (0xDF, 0)) {
            // A letter or a character box.
            in_line = true;
        }
    }
    if places.is_empty() {
        return tokens;
    }
    let mut out = Vec::with_capacity(tokens.len() + places.len());
    let mut next = places.into_iter().peekable();
    for (at, tok) in tokens.into_iter().enumerate() {
        if next.next_if_eq(&at).is_some() {
            out.extend(return_before(&tok));
        }
        out.push(tok);
    }
    out
}

/// `tokens` with the end of Block Protect behind `DD 02 DD 03`, where a style ends whose codes for that have it. WP puts
/// the codes of the style's end between the two (194 of 233 places); only this one was missing for the layout.
fn with_ends_of_protection(styles: &mut Styles, prefix: &WpdPrefix, tokens: Vec<Token>) -> Vec<Token> {
    let code = |t: Option<&Token>, sub: u8| matches!(t, Some(Token::RawVariable(v)) if (v.group, v.subgroup) == (0xDD, sub));
    let mut out = Vec::with_capacity(tokens.len());
    for (at, tok) in tokens.iter().enumerate() {
        out.push(tok.clone());
        if at > 0 && code(Some(tok), 0x03) && code(tokens.get(at - 1), 0x02) {
            let Token::RawVariable(v) = &tokens[at - 1] else { continue };
            if let Some(&pid) = v.prefix_ids().first() {
                out.extend(styles.get(prefix, pid, 0).protection_end.clone());
            }
        }
    }
    out
}

/// `tokens` with the fonts of the style itself between `DD 00` and `DD 01`, where a file repeats the codes of a style.
/// WP goes by the style: fonts it does not have go (391 of 413 in the converted files), others take its values.
fn with_fonts_of_styles(styles: &mut Styles, prefix: &WpdPrefix, tokens: Vec<Token>) -> Vec<Token> {
    let font = |t: &Token| match t {
        Token::RawVariable(v) if v.group == 0xD4 && matches!(v.subgroup, 0x1A | 0x1B) => Some(v.subgroup),
        _ => None,
    };
    let mut out = Vec::with_capacity(tokens.len());
    let mut style: Option<Rc<Style>> = None;
    for tok in tokens {
        match &tok {
            Token::RawVariable(v) if (v.group, v.subgroup) == (0xDD, 0x00) => {
                let pid = v.prefix_ids().first().copied().unwrap_or(0);
                style = Some(styles.get(prefix, pid, 0)).filter(|s| s.known);
            }
            Token::RawVariable(v) if (v.group, v.subgroup) == (0xDD, 0x01) => style = None,
            _ => {}
        }
        match style.as_ref().filter(|_| font(&tok).is_some()) {
            Some(style) => out.extend(style.codes.iter().find(|t| font(t) == font(&tok)).cloned()),
            None => out.push(tok),
        }
    }
    out
}

/// `tokens` without attributes that are switched on and off, or off and on, with nothing between. WP drops
/// both codes; left in, they keep a return at the end of a page from going dormant.
fn without_empty_attributes(tokens: Vec<Token>) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::with_capacity(tokens.len());
    for tok in tokens {
        let undone = match (out.last(), &tok) {
            (Some(Token::AttrOn(a)), Token::AttrOff(b)) | (Some(Token::AttrOff(a)), Token::AttrOn(b)) => a == b,
            _ => false,
        };
        if undone {
            out.pop();
        } else {
            out.push(tok);
        }
    }
    out
}

/// `tokens` without the page ends that WP 5.x put in by itself (`B4`) in front of a return. WP drops such
/// a one when it opens the file for the first time; the others end the page (10 places in one file).
fn without_old_page_ends(tokens: Vec<Token>) -> Vec<Token> {
    let old = |t: &Token| *t == Token::RawSingleByte(crate::codes::HARD_PAGE_OF_WP5);
    if !tokens.iter().any(old) {
        return tokens;
    }
    let dropped = |at: usize| old(&tokens[at]) && matches!(tokens.get(at + 1), Some(Token::HardReturn));
    (0..tokens.len()).filter(|&at| !dropped(at)).map(|at| tokens[at].clone()).collect()
}

/// Give every system style of the document and of its headers, notes and other parts its codes.
pub(crate) fn complete_system_styles(prefix: &mut WpdPrefix, tokens: Vec<Token>) -> Vec<Token> {
    // WP writes the hash of the initial style when it opens the file.
    let new = matches!(tokens.first(), Some(Token::RawVariable(v))
        if v.is_open_style_on() && v.style_pid_and_hash().is_some_and(|(_, hash)| hash == 0));
    if !new {
        return tokens;
    }
    let parts: Vec<u16> = prefix.packets.iter().filter(|p| p.packet_type == PACKET_SUBDOCUMENT).map(|p| p.id).collect();
    let mut styles = Styles::default();
    let styles = &mut styles;
    for pid in parts {
        let Some(codes) = prefix.subdocument_tokens(pid) else { continue };
        let opened = completed(styles, prefix, &codes).unwrap_or_else(|| codes.clone());
        let opened = with_fonts_of_styles(styles, prefix, opened);
        let opened = with_returns(with_ends_of_protection(styles, prefix, opened));
        if opened != codes {
            prefix.update_subdocument_packet(pid, &opened);
        }
    }
    let tokens = completed(styles, prefix, &tokens).unwrap_or(tokens);
    let tokens = with_fonts_of_styles(styles, prefix, tokens);
    let tokens = with_ends_of_protection(styles, prefix, tokens);
    let mut tokens = with_returns(without_empty_attributes(without_old_page_ends(tokens)));
    // As WP does, say that this is done: the next time the file is opened it stays as it was saved. WP works out
    // its own number, and makes the same of 0 and of this one, which new documents have (4 files).
    if let Some(Token::RawVariable(v)) = tokens.first_mut() {
        if let Some(hash) = v.body.get_mut(6) {
            *hash = 2;
        }
    }
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codes::RawVariableFunction;
    use crate::wpd::prefix::{PrefixPacket, PACKET_STYLE_DATA};

    fn call(pid: u16) -> [Token; 2] {
        let [p0, p1] = pid.to_le_bytes();
        let code = |sub, body: &[u8]| Token::RawVariable(RawVariableFunction::new(0xDD, sub, body.to_vec()));
        [code(0x0A, &[0x83, 1, p0, p1, 3, 0, 0, 0, 0x21]), code(0x0B, &[3, 0, 0])]
    }

    fn style(id: u16, tokens: &[Token]) -> PrefixPacket {
        let codes = crate::wpd::encode_document_area(tokens);
        let mut data = vec![1, 0, 0, 0, 4, 0];
        for v in [40, 0, codes.len() as u32, 0, 0] {
            data.extend_from_slice(&v.to_le_bytes());
        }
        data.extend_from_slice(&[1, 0x22, 0, 0, 0x24, 0, 0xA1, 0, 0, 0, 0xA1, 0, 0, 0]);
        data.extend(codes);
        PrefixPacket { id, flags: 0x0B, packet_type: PACKET_STYLE_DATA, use_count: 1, hidden_count: 0, data }
    }

    /// Styles of a damaged file that call each other a hundred times made 100^5 codes of a few kilobytes.
    #[test]
    fn styles_that_call_each_other_do_not_multiply() {
        let mut prefix = WpdPrefix::minimal_wp81().0;
        for id in 10..20 {
            let next = call(if id == 19 { 10 } else { id + 1 });
            let mut codes: Vec<Token> = next.iter().cycle().take(200).cloned().collect();
            codes.push(Token::AttrOn(crate::codes::Attribute::Bold));
            prefix.packets.push(style(id, &codes));
        }
        let bytes = |tokens: &[Token]| crate::wpd::encode_document_area(tokens);
        let text: Vec<Token> = call(10).iter().cycle().take(20_000).cloned().collect();
        let out = complete_system_styles(&mut prefix, text.clone());
        assert!(out.len() > text.len(), "the codes are put in");
        assert!(out.len() <= text.len() + MAX_CODES, "{}", out.len());
        // A file that was opened once stays as it is.
        let again = complete_system_styles(&mut prefix, out.clone());
        assert!(bytes(&again) == bytes(&out));
    }
}
