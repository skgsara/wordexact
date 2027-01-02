//! WordPerfect 6/7/8 document-area streaming token decoder and encoder.

use super::WpdError;
use crate::codes::{
    unicode_to_wp_extended_char, Attribute, RawVariableFunction, Token, WP_INTL_SHORTHANDS,
};
use crate::units::Wpu;

/// Indices of expansion codes ([`RawVariableFunction::expansion_pair`]) without their other half,
/// in ascending order. WP 8.1 hangs on such codes, so they must not be written. Numbers and note
/// references never contain a paragraph end; WP would drop all text between halves that do, so
/// those count as unpaired too. Text that WP keeps for its own undo (between `0xF1 0x00` and
/// `0xF1 0x01`) is legitimately incomplete.
pub fn unpaired_expansion_codes<'a>(tokens: impl Iterator<Item = &'a Token>) -> Vec<usize> {
    unpaired_expansion_codes_at(tokens.enumerate())
}

/// `unpaired_expansion_codes` for tokens given with their places. Characters may be left out
/// if the text has no link code (`0xD4 0x34..=0x37`): only an open link looks at them.
pub(crate) fn unpaired_expansion_codes_at<'a>(tokens: impl Iterator<Item = (usize, &'a Token)>) -> Vec<usize> {
    let mut open = std::collections::BTreeMap::new();
    let mut unpaired = Vec::new();
    let mut links = LinkPairs::default();
    let mut undo_depth = 0usize;
    // The start codes of a paragraph style, and the list marks in them while it has no end codes.
    // WP 8.1 saves the heading that is typed last without end codes, so its mark has no other
    // half either (docs/re/18, section 9). A table made inside a heading leaves the reverse: end
    // codes without a start (section 10).
    let mut in_begin = false;
    let (mut para_open, mut lone_end) = (false, false);
    let mut unfinished: Vec<usize> = Vec::new();
    let mut kept: Vec<usize> = Vec::new();
    tokens.for_each(|(i, tok)| {
        // Nearly all tokens are text, and only an open link looks at text.
        if matches!(tok, Token::Char(_)) && links.current.is_none() {
            return;
        }
        if undo_depth == 0 {
            links.add(i, tok);
        }
        let v = match tok {
            Token::RawVariable(v) if undo_depth == 0 && !tok.is_paragraph_end() => v,
            Token::RawFixed { code: 0xF1, payload } => {
                match payload.first() {
                    Some(0) => undo_depth += 1,
                    Some(1) => undo_depth = undo_depth.saturating_sub(1),
                    _ => {}
                }
                return;
            }
            tok if undo_depth == 0 && tok.is_paragraph_end() => {
                open.retain(|&(group, on), &mut i| {
                    // Styles, marks for lists and generated text may hold paragraphs.
                    let keep = matches!((group, on), (0xDD, _) | (0xD4, 0x0A | 0x0C) | (0xD3, _));
                    if !keep {
                        unpaired.push(i);
                    }
                    keep
                });
                return;
            }
            _ => return,
        };
        match (v.group, v.subgroup) {
            (0xDD, sub @ 0x04..=0x07) => {
                if sub == 0x04 {
                    kept.append(&mut unfinished);
                }
                in_begin = sub & 1 == 0;
                para_open = true;
            }
            (0xDD, 0x08) => {
                unfinished.clear();
                lone_end = !std::mem::take(&mut para_open);
            }
            (0xDD, 0x09) => lone_end = false,
            (0xD4, 0x0B) if lone_end => kept.push(i),
            (0xD4, 0x0A) if in_begin => unfinished.push(i),
            _ => {}
        }
        match v.expansion_pair().or(v.mark_pair()) {
            Some((g, s, true)) => unpaired.extend(open.insert((g, s), i)),
            Some((g, s, false)) if open.remove(&(g, s)).is_none() => unpaired.push(i),
            _ => {}
        }
    });
    unpaired.extend(open.into_values());
    unpaired.extend(links.finish());
    kept.append(&mut unfinished);
    kept.sort_unstable();
    unpaired.retain(|i| kept.binary_search(i).is_err());
    unpaired.sort_unstable();
    unpaired.dedup();
    unpaired
}

/// Finds link ends (`0xD4 0x34`..`0x35` and `0x36`..`0x37`) without the other end of the link.
/// All codes in them go together, or the link's color would remain.
#[derive(Default)]
struct LinkPairs {
    begin: Vec<usize>,
    current: Option<(bool, Vec<usize>)>,
    orphans: Vec<usize>,
}

impl LinkPairs {
    fn add(&mut self, i: usize, tok: &Token) {
        let sub = match tok {
            Token::RawVariable(v) if v.group == 0xD4 => v.subgroup,
            _ => 0,
        };
        if matches!(sub, 0x34 | 0x36) {
            self.current = Some((sub == 0x34, Vec::new()));
        }
        // An end that is never closed is unpaired by itself.
        if tok.is_line_break() {
            self.current = None;
        }
        let Some((_, codes)) = &mut self.current else { return };
        codes.push(i);
        if !matches!(sub, 0x35 | 0x37) {
            return;
        }
        match self.current.take() {
            Some((true, codes)) => self.orphans.append(&mut std::mem::replace(&mut self.begin, codes)),
            Some((false, _)) if !self.begin.is_empty() => self.begin.clear(),
            Some((false, mut codes)) => self.orphans.append(&mut codes),
            None => {}
        }
    }

    fn finish(mut self) -> Vec<usize> {
        self.orphans.append(&mut self.begin);
        self.orphans
    }
}

/// Give every paragraph its own copy of a paragraph style (`0xDD 0x04`..`0x09`) that editing has
/// stretched over several, e.g. by pressing Enter inside a heading. WP 8.1 hangs on such a style or
/// drops text. A style that starts with visible text (a bullet) ends with its first paragraph.
fn split_paragraph_styles(tokens: Vec<&Token>) -> Vec<&Token> {
    let marker = |i: usize| match tokens.get(i) {
        Some(Token::RawVariable(v)) if v.group == 0xDD => Some(v.subgroup),
        _ => None,
    };
    let unit_end = |start: usize, off: u8| {
        (start..tokens.len())
            .find(|&i| marker(i) == Some(off))
            .map_or(tokens.len(), |i| i + 1)
    };
    let mut out: Vec<&Token> = Vec::with_capacity(tokens.len());
    // Begin codes of the current style and the paragraph ends since then.
    let mut open: Option<(std::ops::Range<usize>, Vec<usize>)> = None;
    let mut copied = 0usize;
    let mut undo_depth = 0usize;
    let mut i = 0usize;
    while i < tokens.len() {
        let mut next = i + 1;
        match tokens[i] {
            Token::RawFixed { code: 0xF1, payload } => match payload.first() {
                Some(0) => undo_depth += 1,
                Some(1) => undo_depth = undo_depth.saturating_sub(1),
                _ => {}
            },
            _ if undo_depth > 0 => {}
            tok if tok.is_paragraph_end() => {
                if let Some((_, breaks)) = &mut open {
                    breaks.push(i);
                }
            }
            _ if marker(i) == Some(0x04) => {
                next = unit_end(i, 0x05);
                if marker(next) == Some(0x06) {
                    next = unit_end(next, 0x07);
                }
                open = Some((i..next, Vec::new()));
            }
            _ if marker(i) == Some(0x08) => {
                next = unit_end(i, 0x09);
                if let Some((begin, breaks)) = open.take().filter(|(_, breaks)| !breaks.is_empty()) {
                    let has_text = |t: &[&Token]| t.iter().any(|t| t.to_plain_text().is_some());
                    let (begin, end) = (&tokens[begin], &tokens[i..next]);
                    // WP puts the last paragraph's own end between these codes.
                    let (par_end, close): (Vec<_>, Vec<_>) =
                        end.iter().partition(|t| t.is_paragraph_end());
                    out.extend(&tokens[copied..breaks[0]]);
                    out.extend(&close);
                    for (k, &from) in breaks.iter().enumerate() {
                        let last = k + 1 == breaks.len();
                        let to = if last { i } else { breaks[k + 1] };
                        let text = &tokens[from + 1..to];
                        out.push(tokens[from]);
                        if has_text(text) && !has_text(begin) {
                            out.extend(begin.iter().chain(text));
                            out.extend(if last { end } else { &close });
                        } else {
                            out.extend(text.iter().chain(par_end.iter().filter(|_| last)));
                        }
                    }
                    copied = next;
                }
            }
            _ => {}
        }
        i = next;
    }
    out.extend(&tokens[copied..]);
    out
}

/// Encode `tokens` for a file: without expansion codes that lost their other half through
/// editing, and with paragraph styles that stay within their paragraph.
pub fn encode_paired_document_area<'a>(tokens: impl Iterator<Item = &'a Token> + Clone) -> Vec<u8> {
    let kinds = crate::document::CodeKinds::of(tokens.clone());
    encode_paired_document_area_of(tokens, kinds)
}

/// `encode_paired_document_area` for tokens whose `kinds` are known already.
pub(crate) fn encode_paired_document_area_of<'a>(
    tokens: impl Iterator<Item = &'a Token> + Clone,
    kinds: crate::document::CodeKinds,
) -> Vec<u8> {
    // Most documents have no such codes at all.
    if !kinds.pairs {
        return encode_document_area_iter(tokens);
    }
    let unpaired = unpaired_expansion_codes(tokens.clone());
    encode_without_unpaired(tokens, unpaired, kinds.paragraph_styles)
}

/// Encode `tokens` without the codes at the places `unpaired`, which `unpaired_expansion_codes`
/// found for them.
pub(crate) fn encode_without_unpaired<'a>(
    tokens: impl Iterator<Item = &'a Token> + Clone,
    unpaired: Vec<usize>,
    paragraph_styles: bool,
) -> Vec<u8> {
    // Only a paragraph style needs the whole list at once.
    if unpaired.is_empty() && !paragraph_styles {
        return encode_document_area_iter(tokens);
    }
    let mut unpaired = unpaired.into_iter().peekable();
    let paired = tokens
        .enumerate()
        .filter(|(i, _)| unpaired.next_if_eq(i).is_none())
        .map(|(_, t)| t);
    if !paragraph_styles {
        return encode_document_area_iter(paired);
    }
    encode_document_area_iter(split_paragraph_styles(paired.collect()))
}

/// Return the total byte length of a fixed-length multi-byte function (`0xF0..=0xFE`).
///
/// `0xFF` is invalid/reserved and returns `None`.
pub fn fixed_function_len(code: u8) -> Option<usize> {
    match code {
        0xF0 => Some(4),
        0xF1 => Some(5),
        0xF2..=0xF5 => Some(3),
        0xF6..=0xF8 => Some(4),
        0xF9 | 0xFA => Some(5),
        0xFB | 0xFC => Some(6),
        0xFD | 0xFE => Some(8),
        _ => None,
    }
}

/// Decode a raw WordPerfect 6/7/8 document area into a linear `Token` stream.
pub fn decode_document_area(bytes: &[u8]) -> Result<Vec<Token>, WpdError> {
    decode::<true>(bytes)
}

/// Like [`decode_document_area`], but without the characters. A long text needs much more memory
/// as tokens than as bytes.
pub(crate) fn decode_codes(bytes: &[u8]) -> Result<Vec<Token>, WpdError> {
    decode::<false>(bytes)
}

/// The number of tokens in `bytes`, up to the first damaged code. Codes can be much longer than a
/// token.
fn token_count(bytes: &[u8]) -> usize {
    let (mut count, mut pos) = (0, 0);
    while let Some(&b) = bytes.get(pos) {
        let len = match b {
            0xD0..=0xEF => match bytes.get(pos + 2..pos + 4) {
                Some(&[lo, hi]) if u16::from_le_bytes([lo, hi]) >= 7 => usize::from(u16::from_le_bytes([lo, hi])),
                _ => break,
            },
            _ => fixed_function_len(b).unwrap_or(1),
        };
        count += 1;
        pos += len;
    }
    count
}

fn decode<const TEXT: bool>(bytes: &[u8]) -> Result<Vec<Token>, WpdError> {
    let mut tokens = Vec::with_capacity(if TEXT { token_count(bytes) } else { 0 });
    let mut pos = 0usize;

    while pos < bytes.len() {
        let b = bytes[pos];
        match b {
            0x00..=0x81 if !TEXT => pos += 1,
            0x00 => {
                tokens.push(Token::RawSingleByte(0x00));
                pos += 1;
            }
            0x01..=0x20 => {
                tokens.push(Token::Char(WP_INTL_SHORTHANDS[(b - 1) as usize]));
                pos += 1;
            }
            0x21..=0x7F => {
                tokens.push(Token::Char(b as char));
                pos += 1;
            }
            0x80 => {
                // Soft space (ASCII 0x20 is 'ß' in WP 6/7/8).
                tokens.push(Token::Char(' '));
                pos += 1;
            }
            0x81 => {
                tokens.push(Token::HardSpace);
                pos += 1;
            }
            0xC7 => {
                tokens.push(Token::HardPage);
                pos += 1;
            }
            0xCC => {
                tokens.push(Token::HardReturn);
                pos += 1;
            }
            0xCF => {
                tokens.push(Token::SoftReturn);
                pos += 1;
            }
            // Cell, Row and Table Off codes that carry nothing: `0xD0` minus the subgroup of the
            // full code. They stay one byte long as long as they have no body.
            0xBD..=0xC6 => {
                tokens.push(Token::RawVariable(RawVariableFunction::new(
                    0xD0,
                    0xD0 - b,
                    Vec::new(),
                )));
                pos += 1;
            }
            0x82..=0xCE => {
                tokens.push(Token::RawSingleByte(b));
                pos += 1;
            }
            0xD0..=0xEF => {
                if pos.checked_add(7).is_none_or(|end| end > bytes.len()) {
                    return Err(WpdError::TruncatedFunction {
                        offset: pos,
                        code: b,
                    });
                }
                let subgroup = bytes[pos + 1];
                let size = u16::from_le_bytes([bytes[pos + 2], bytes[pos + 3]]) as usize;
                let Some(func_end) = pos.checked_add(size) else {
                    return Err(WpdError::InvalidFunctionSize {
                        offset: pos,
                        code: b,
                        size,
                        remaining: bytes.len() - pos,
                    });
                };
                if size < 7 || func_end > bytes.len() {
                    return Err(WpdError::InvalidFunctionSize {
                        offset: pos,
                        code: b,
                        size,
                        remaining: bytes.len() - pos,
                    });
                }
                let end_size =
                    u16::from_le_bytes([bytes[func_end - 3], bytes[func_end - 2]]) as usize;
                let end_group = bytes[func_end - 1];
                if end_size != size || end_group != b {
                    return Err(WpdError::MismatchedGate {
                        offset: pos,
                        open_code: b,
                        close_code: end_group,
                        open_size: size,
                        close_size: end_size,
                    });
                }

                let raw =
                    RawVariableFunction::new(b, subgroup, bytes[pos + 4..func_end - 3].to_vec());
                tokens.push(decode_variable_token(raw));
                pos = func_end;
            }
            0xF0..=0xFE => {
                let len = fixed_function_len(b).expect("0xF0..=0xFE always have fixed lengths");
                let Some(func_end) = pos.checked_add(len) else {
                    return Err(WpdError::TruncatedFunction {
                        offset: pos,
                        code: b,
                    });
                };
                if func_end > bytes.len() {
                    return Err(WpdError::TruncatedFunction {
                        offset: pos,
                        code: b,
                    });
                }
                let close_code = bytes[func_end - 1];
                if close_code != b {
                    return Err(WpdError::MismatchedGate {
                        offset: pos,
                        open_code: b,
                        close_code,
                        open_size: len,
                        close_size: len,
                    });
                }
                let payload = &bytes[pos + 1..func_end - 1];
                if TEXT || b != 0xF0 {
                    tokens.push(decode_fixed_token(b, payload));
                }
                pos = func_end;
            }
            0xFF => {
                return Err(WpdError::InvalidDocumentCode {
                    offset: pos,
                    code: 0xFF,
                });
            }
        }
    }

    Ok(tokens)
}

fn decode_variable_token(raw: RawVariableFunction) -> Token {
    // A typed token may only stand for the exact bytes it is encoded to. Anything more (stored tab
    // position, previous margin value, flags) stays in the raw function; `Token::typed` still
    // shows such a function as a tab or margin.
    match raw.typed_equivalent() {
        Some(typed) if encodes_to(&typed, &raw) => typed,
        _ => Token::RawVariable(raw),
    }
}

fn encodes_to(token: &Token, raw: &RawVariableFunction) -> bool {
    match token {
        Token::Tab => (raw.group, raw.subgroup) == (0xE0, 0x11) && raw.body == TAB_BODY,
        Token::MarginLeft(w)
        | Token::MarginRight(w)
        | Token::MarginTop(w)
        | Token::MarginBottom(w) => raw.body == margin_body(*w),
        _ => false,
    }
}

fn decode_fixed_token(code: u8, payload: &[u8]) -> Token {
    match (code, payload) {
        // Extended character byte order is <0xF0> <char_num> <set> <0xF0>.
        (0xF0, &[char_num, set]) => Token::ExtendedChar { set, char_num },
        (0xF2, &[attr_byte]) if attr_byte < 18 => {
            if let Some(attr) = Attribute::from_wpd_code(attr_byte) {
                Token::AttrOn(attr)
            } else {
                Token::RawFixed {
                    code,
                    payload: Box::new(payload.to_vec()),
                }
            }
        }
        (0xF3, &[attr_byte]) if attr_byte < 18 => {
            if let Some(attr) = Attribute::from_wpd_code(attr_byte) {
                Token::AttrOff(attr)
            } else {
                Token::RawFixed {
                    code,
                    payload: Box::new(payload.to_vec()),
                }
            }
        }
        _ => Token::RawFixed {
            code,
            payload: Box::new(payload.to_vec()),
        },
    }
}

/// Encode a linear `Token` stream into a valid WordPerfect 6/7/8 document area byte buffer.
pub fn encode_document_area(tokens: &[Token]) -> Vec<u8> {
    encode_document_area_iter(tokens.iter())
}

/// Encode any borrowed `Token` iterator into a valid WP 6/7/8 document area byte buffer.
pub fn encode_document_area_iter<'a>(tokens: impl IntoIterator<Item = &'a Token>) -> Vec<u8> {
    let iter = tokens.into_iter();
    let (_, hint) = iter.size_hint();
    let mut out = Vec::with_capacity(hint.unwrap_or(0));
    iter.for_each(|token| encode_token(token, &mut out));
    crate::merge_codes::complete_merge_codes(&mut out);
    out
}

/// `encode_document_area_iter` for `first` followed by the tokens of a document.
pub(crate) fn encode_document_area_of(first: &[Token], tokens: &crate::token_buffer::TokenBuffer) -> Vec<u8> {
    let mut out = Vec::with_capacity(first.len() + tokens.len());
    first.iter().for_each(|token| encode_token(token, &mut out));
    tokens.encode_text(&mut out, encode_token);
    crate::merge_codes::complete_merge_codes(&mut out);
    out
}

#[inline(always)]
fn encode_token(token: &Token, out: &mut Vec<u8>) {
    match token {
        Token::Char(ch @ '!'..='~') => out.push(*ch as u8),
        Token::Char(' ') => out.push(0x80),
        Token::Char(ch) => encode_char(*ch, out),
        Token::HardReturn => out.push(0xCC),
        Token::SoftReturn => out.push(0xCF),
        Token::HardSpace => out.push(0x81),
        Token::HardPage => out.push(0xC7),
        Token::Tab => {
            push_variable(out, 0xE0, 0x11, &TAB_BODY);
        }
        Token::AttrOn(attr) => {
            out.extend_from_slice(&[0xF2, attr.to_wpd_code(), 0xF2]);
        }
        Token::AttrOff(attr) => {
            out.extend_from_slice(&[0xF3, attr.to_wpd_code(), 0xF3]);
        }
        Token::MarginLeft(wpu) => encode_margin(out, 0xD2, 0x00, *wpu),
        Token::MarginRight(wpu) => encode_margin(out, 0xD2, 0x01, *wpu),
        Token::MarginTop(wpu) => encode_margin(out, 0xD1, 0x00, *wpu),
        Token::MarginBottom(wpu) => encode_margin(out, 0xD1, 0x01, *wpu),
        Token::ExtendedChar { set, char_num } => {
            out.extend_from_slice(&[0xF0, *char_num, *set, 0xF0]);
        }
        Token::RawSingleByte(b) => out.push(*b),
        Token::RawFixed { code, payload } => {
            out.push(*code);
            out.extend_from_slice(payload);
            out.push(*code);
        }
        Token::RawVariable(raw)
            if raw.body.is_empty() && raw.group == 0xD0 && matches!(raw.subgroup, 0x0A..=0x13) =>
        {
            out.push(0xD0 - raw.subgroup);
        }
        Token::RawVariable(raw) => {
            push_variable(out, raw.group, raw.subgroup, &raw.body);
        }
    }
}

/// Whether WordPerfect's files have a place for a letter. Others, such as Chinese ones, become question marks.
pub fn has_a_place(ch: char) -> bool {
    ch.is_ascii() || WP_INTL_SHORTHANDS.contains(&ch) || unicode_to_wp_extended_char(ch).is_some()
}

fn encode_char(ch: char, out: &mut Vec<u8>) {
    if ch == ' ' {
        // Space MUST be encoded as 0x80 (Soft Space), never 0x20 ('ß').
        out.push(0x80);
    } else if ch == '\n' {
        out.push(0xCC);
    } else if ch == '\t' {
        push_variable(out, 0xE0, 0x11, &TAB_BODY);
    } else if ch.is_ascii() {
        let b = ch as u8;
        if (0x21..=0x7F).contains(&b) {
            out.push(b);
        } else {
            out.push(b'?');
        }
    } else if let Some(idx) = WP_INTL_SHORTHANDS.iter().position(|&c| c == ch) {
        out.push((idx + 1) as u8);
    } else if let Some((set, char_num)) = unicode_to_wp_extended_char(ch) {
        out.extend_from_slice(&[0xF0, char_num, set, 0xF0]);
    } else {
        // Never emit raw UTF-8 bytes >= 0x80 (they are interpreted as WP function codes).
        out.push(b'?');
    }
}

fn encode_margin(out: &mut Vec<u8>, group: u8, subgroup: u8, wpu: Wpu) {
    push_variable(out, group, subgroup, &margin_body(wpu));
}

/// Body of a soft left tab (`0xE0 0x11`): no flags, no non-deletable data, no stored position.
const TAB_BODY: [u8; 3] = [0x00, 0x00, 0x00];

fn margin_body(wpu: Wpu) -> [u8; 5] {
    let [lo, hi] = (wpu.0.clamp(0, i32::from(u16::MAX)) as u16).to_le_bytes();
    [0x00, 0x02, 0x00, lo, hi]
}

fn push_variable(out: &mut Vec<u8>, group: u8, subgroup: u8, body: &[u8]) {
    let size = u16::try_from(
        7usize
            .checked_add(body.len())
            .expect("variable function size overflow"),
    )
    .expect("variable function exceeds u16::MAX");
    out.push(group);
    out.push(subgroup);
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(body);
    out.extend_from_slice(&size.to_le_bytes());
    out.push(group);
}
