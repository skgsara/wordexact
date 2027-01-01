//! Files that WP's converter wrote and WP 8.1 has not opened yet.
//!
//! The converter names WP's system styles (the document's initial style, those of headers, footers and
//! notes) with a hash of 0 and leaves the place for their codes empty: `DD 0A <packet> 00 00 <number>`,
//! `DD 0B`. Opening such a file WP puts the codes of the packet between the two, those of styles in
//! the style with them, and so does this. Without it the document would begin without its initial font,
//! justification and binding offset, and notes would have no number.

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
        if let Some(codes) = prefix.subdocument_tokens(pid).and_then(|t| completed(prefix, &t)) {
            prefix.update_subdocument_packet(pid, &codes);
        }
    }
    completed(prefix, &tokens).unwrap_or(tokens)
}
