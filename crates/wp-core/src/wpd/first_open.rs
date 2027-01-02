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

/// Styles that call each other deeper than this are damaged.
const MAX_DEPTH: u8 = 4;

/// Packet of a style that begins at `tokens[at]` and was never given its codes.
fn unopened(tokens: &[Token], at: usize) -> Option<u16> {
    let (Some(Token::RawVariable(on)), Some(Token::RawVariable(off))) = (tokens.get(at), tokens.get(at + 1)) else {
        return None;
    };
    let (pid, hash) = on.style_pid_and_hash()?;
    (on.is_open_style_on() && off.is_open_style_off() && pid != 0 && hash == 0).then_some(pid)
}

/// The codes of style `pid`, with those of the styles it calls and without the marks around them.
fn codes_of(prefix: &WpdPrefix, pid: u16, depth: u8) -> Vec<Token> {
    let Some(style) = prefix.packet_by_id(pid).and_then(|p| p.parse_style_data()) else { return Vec::new() };
    let codes = [style.on_part1, style.on_part2].concat();
    let mut out = Vec::with_capacity(codes.len());
    for (at, tok) in codes.iter().enumerate() {
        if let Some(inner) = unopened(&codes, at).filter(|_| depth < MAX_DEPTH) {
            out.extend(codes_of(prefix, inner, depth + 1));
        } else if !matches!(tok, Token::RawVariable(v) if v.is_open_style_on() || v.is_open_style_off()) {
            out.push(tok.clone());
        }
    }
    out
}

/// `tokens` with the codes of the styles that lack them, or `None` if none does.
fn completed(prefix: &WpdPrefix, tokens: &[Token]) -> Option<Vec<Token>> {
    let found: Vec<(usize, Vec<Token>)> = (0..tokens.len())
        .filter_map(|at| Some((at, unopened(tokens, at)?)))
        .map(|(at, pid)| (at, codes_of(prefix, pid, 0)))
        .filter(|(_, codes)| !codes.is_empty())
        .collect();
    if found.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(tokens.len() + found.iter().map(|f| f.1.len()).sum::<usize>());
    let mut from = 0;
    for (at, codes) in found {
        out.extend_from_slice(&tokens[from..=at]);
        out.extend(codes);
        from = at + 1;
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
fn with_ends_of_protection(prefix: &WpdPrefix, tokens: Vec<Token>) -> Vec<Token> {
    let code = |t: Option<&Token>, sub: u8| matches!(t, Some(Token::RawVariable(v)) if (v.group, v.subgroup) == (0xDD, sub));
    let protection_end = |t: &Token| matches!(t, Token::RawVariable(v) if v.block_protect() == Some(false));
    let mut out = Vec::with_capacity(tokens.len());
    for (at, tok) in tokens.iter().enumerate() {
        out.push(tok.clone());
        if at > 0 && code(Some(tok), 0x03) && code(tokens.get(at - 1), 0x02) {
            let Token::RawVariable(v) = &tokens[at - 1] else { continue };
            let style = v.prefix_ids().first().and_then(|&pid| prefix.packet_by_id(pid)).and_then(|p| p.parse_style_data());
            out.extend(style.iter().flat_map(|s| s.off_part1.iter().chain(&s.off_part2)).find(|t| protection_end(t)).cloned());
        }
    }
    out
}

/// `tokens` with the fonts of the style itself between `DD 00` and `DD 01`, where a file repeats the codes of a style.
/// WP goes by the style: fonts it does not have go (391 of 413 in the converted files), others take its values.
fn with_fonts_of_styles(prefix: &WpdPrefix, tokens: Vec<Token>) -> Vec<Token> {
    let font = |t: &Token| match t {
        Token::RawVariable(v) if v.group == 0xD4 && matches!(v.subgroup, 0x1A | 0x1B) => Some(v.subgroup),
        _ => None,
    };
    let mut out = Vec::with_capacity(tokens.len());
    let mut style: Option<Vec<Token>> = None;
    for tok in tokens {
        match &tok {
            Token::RawVariable(v) if (v.group, v.subgroup) == (0xDD, 0x00) => {
                let pid = v.prefix_ids().first().copied().unwrap_or(0);
                let known = prefix.packet_by_id(pid).and_then(|p| p.parse_style_data()).is_some();
                style = known.then(|| codes_of(prefix, pid, 0));
            }
            Token::RawVariable(v) if (v.group, v.subgroup) == (0xDD, 0x01) => style = None,
            _ => {}
        }
        match style.as_ref().filter(|_| font(&tok).is_some()) {
            Some(codes) => out.extend(codes.iter().find(|t| font(t) == font(&tok)).cloned()),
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
    for pid in parts {
        let Some(codes) = prefix.subdocument_tokens(pid) else { continue };
        let opened = with_returns(with_ends_of_protection(
            prefix,
            with_fonts_of_styles(prefix, completed(prefix, &codes).unwrap_or_else(|| codes.clone())),
        ));
        if opened != codes {
            prefix.update_subdocument_packet(pid, &opened);
        }
    }
    let tokens = completed(prefix, &tokens).unwrap_or(tokens);
    let tokens = with_ends_of_protection(prefix, with_fonts_of_styles(prefix, tokens));
    with_returns(without_empty_attributes(without_old_page_ends(tokens)))
}
