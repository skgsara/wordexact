//! Merge commands: WP 8.1's own `0xDE` codes.
//!
//! A command without parameters is one code; a command with parameters is an on code, the
//! parameters as ordinary text and codes, and an off code. See `docs/re/24-native-merge.md`.

use crate::codes::{RawVariableFunction, Token};
use crate::wpd::prefix::{WpdPrefix, DOCUMENT_SETTINGS, PACKET_DOCUMENT_SETTINGS};

const GROUP: u8 = 0xDE;
/// First subcode of the paired commands; the off code is the on code plus one.
const FIRST_PAIR: u8 = 0x30;
/// Byte of the document settings packet that tells how merge codes are displayed.
const DISPLAY_BYTE: usize = 7;
/// Stand-ins in codes that wordexact made, replaced when the document is encoded.
const NO_POSITION: [u8; 4] = [0xFF; 4];
const NO_COUNT: [u8; 2] = [0xFF; 2];

/// Codes that hide the parameters of a command inserted while merge codes were not shown.
pub(crate) const HIDDEN_TEXT_ON: u8 = 0x8D;
pub(crate) const HIDDEN_TEXT_OFF: u8 = 0x8E;

/// Subcodes of the commands that wordexact uses by name (of paired commands: the on code).
pub mod cmd {
    pub const BREAK: u8 = 0x01;
    pub const CONTINUE: u8 = 0x04;
    pub const DATE: u8 = 0x05;
    pub const DEFAULT: u8 = 0x06;
    pub const ELSE: u8 = 0x08;
    pub const ENDSWITCH: u8 = 0x09;
    pub const ENDFIELD: u8 = 0x0A;
    pub const ENDFOR: u8 = 0x0B;
    pub const ENDIF: u8 = 0x0C;
    pub const ENDRECORD: u8 = 0x0D;
    pub const ENDWHILE: u8 = 0x0E;
    pub const NEXT: u8 = 0x0F;
    pub const NEXTRECORD: u8 = 0x10;
    pub const PAGEOFF: u8 = 0x11;
    pub const PAGEON: u8 = 0x12;
    pub const PRINT: u8 = 0x13;
    pub const QUIT: u8 = 0x14;
    pub const RETURN: u8 = 0x16;
    pub const RETURNCANCEL: u8 = 0x17;
    pub const RETURNERROR: u8 = 0x18;
    pub const STOP: u8 = 0x1C;
    pub const ASSIGN: u8 = 0x30;
    pub const CALL: u8 = 0x32;
    pub const CAPS: u8 = 0x34;
    pub const SWITCH: u8 = 0x36;
    pub const CASEOF: u8 = 0x38;
    pub const CHAINMACRO: u8 = 0x3A;
    pub const CHAINDATA: u8 = 0x3C;
    pub const CHAINFORM: u8 = 0x3E;
    pub const CHAR: u8 = 0x40;
    pub const CODES: u8 = 0x42;
    pub const COMMENT: u8 = 0x44;
    pub const CTON: u8 = 0x46;
    pub const DOCUMENT: u8 = 0x48;
    pub const EMBEDMACRO: u8 = 0x4A;
    pub const FIELD: u8 = 0x4C;
    pub const FIELDNAMES: u8 = 0x4E;
    pub const FIRSTCAP: u8 = 0x50;
    pub const FORNEXT: u8 = 0x52;
    pub const FOREACH: u8 = 0x54;
    pub const GETSTRING: u8 = 0x56;
    pub const GO: u8 = 0x58;
    pub const IF: u8 = 0x5A;
    pub const IFBLANK: u8 = 0x5C;
    pub const IFEXISTS: u8 = 0x5E;
    pub const IFNOTBLANK: u8 = 0x60;
    pub const INSERT: u8 = 0x62;
    pub const KEYBOARD: u8 = 0x64;
    pub const LABEL: u8 = 0x66;
    pub const ASSIGNLOCAL: u8 = 0x68;
    pub const LOOK: u8 = 0x6A;
    pub const MRGCMND: u8 = 0x6C;
    pub const NESTDATA: u8 = 0x6E;
    pub const NESTFORM: u8 = 0x70;
    pub const NESTMACRO: u8 = 0x72;
    pub const NTOC: u8 = 0x74;
    pub const STRLEN: u8 = 0x7E;
    pub const STRPOS: u8 = 0x80;
    pub const SUBSTDATA: u8 = 0x82;
    pub const SUBSTFORM: u8 = 0x84;
    pub const SUBSTR: u8 = 0x86;
    pub const SYSTEM: u8 = 0x88;
    pub const TOLOWER: u8 = 0x8A;
    pub const TOUPPER: u8 = 0x8C;
    pub const VARIABLE: u8 = 0x8E;
    pub const WHILE: u8 = 0x92;
    pub const POSTNET: u8 = 0x94;
}

/// Names of the subcodes `0x00..=0x21`.
const SINGLE_NAMES: [&str; 34] = [
    "BEEP", "BREAK", "CANCELOFF", "CANCELON", "CONTINUE", "DATE", "DEFAULT", "DISPLAYSTOP",
    "ELSE", "ENDSWITCH", "ENDFIELD", "ENDFOR", "ENDIF", "ENDRECORD", "ENDWHILE", "NEXT",
    "NEXTRECORD", "PAGEOFF", "PAGEON", "PRINT", "QUIT", "PROCESSON", "RETURN", "RETURNCANCEL",
    "RETURNERROR", "REWRITE", "STEPOFF", "STEPON", "STOP", "PROCESSOFF", "FEPOFF", "FEPON",
    "REPEATROW", "REPEATROW",
];

/// Names of the pairs from `0x30`.
const PAIR_NAMES: [&str; 51] = [
    "ASSIGN", "CALL", "CAPS", "SWITCH", "CASEOF", "CHAINMACRO", "CHAINDATA", "CHAINFORM", "CHAR",
    "CODES", "COMMENT", "CTON", "DOCUMENT", "EMBEDMACRO", "FIELD", "FIELDNAMES", "FIRSTCAP",
    "FORNEXT", "FOREACH", "GETSTRING", "GO", "IF", "IFBLANK", "IFEXISTS", "IFNOTBLANK", "INSERT",
    "KEYBOARD", "LABEL", "ASSIGNLOCAL", "LOOK", "MRGCMND", "NESTDATA", "NESTFORM", "NESTMACRO",
    "NTOC", "ONCANCEL", "ONERROR", "PROMPT", "STATUSPROMPT", "STRLEN", "STRPOS", "SUBSTDATA",
    "SUBSTFORM", "SUBSTR", "SYSTEM", "TOLOWER", "TOUPPER", "VARIABLE", "WAIT", "WHILE", "POSTNET",
];

/// A merge code. Paired commands are identified by their on subcode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeCode {
    Single(u8),
    On(u8),
    Off(u8),
}

impl MergeCode {
    pub fn command(self) -> u8 {
        let (Self::Single(c) | Self::On(c) | Self::Off(c)) = self;
        c
    }
}

/// What WP 8.1 takes a merge file for. It shows the buttons for that kind above the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum MergeFileKind {
    Form = 1,
    TableData = 2,
    TextData = 4,
}

/// How merge codes appear in the document window (WP keeps this in the document).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MergeDisplay {
    #[default]
    Show,
    Hide,
    Marker,
}

/// What the document window shows for a token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MergeShown {
    /// The token has nothing to do with merge codes.
    NotMerge,
    Nothing,
    /// Text in [`MERGE_CODE_RGB`].
    Text(String),
}

/// WP's color for merge commands.
pub(crate) const MERGE_CODE_RGB: [u8; 3] = [0xFF, 0x00, 0x00];

/// Follows the tokens of a document to tell which merge codes and parameters are visible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct MergeView {
    display: MergeDisplay,
    hidden: u16,
    opening: bool,
    /// Text with the attribute Hidden is shown (View > Hidden Text).
    shows_hidden_text: bool,
    /// Inside text with that attribute.
    in_hidden_text: bool,
}

impl MergeView {
    pub(crate) fn new(prefix: Option<&WpdPrefix>) -> Self {
        Self {
            display: merge_display(prefix),
            shows_hidden_text: prefix.is_some_and(crate::document_settings::shows_hidden_text),
            ..Self::default()
        }
    }

    /// Nothing is hidden and no command is open, so plain characters are shown as they are.
    pub(crate) fn is_plain(&self) -> bool {
        self.hidden == 0 && !self.opening && (self.shows_hidden_text || !self.in_hidden_text)
    }

    /// Inside text with the attribute Hidden while such text is not shown. Notes in it are neither
    /// printed nor counted.
    pub(crate) fn hides_text(&self) -> bool {
        self.in_hidden_text && !self.shows_hidden_text
    }

    /// Follow `tok` for [`Self::hides_text`] alone, and say whether hidden text leaves it out.
    pub(crate) fn hides(&mut self, tok: &Token) -> bool {
        if let Token::RawVariable(rv) = tok {
            self.in_hidden_text = rv.hidden_text().unwrap_or(self.in_hidden_text);
        }
        self.hides_text()
    }

    pub(crate) fn show(&mut self, tok: &Token) -> MergeShown {
        let opening = std::mem::replace(&mut self.opening, false);
        if let Token::RawVariable(rv) = tok {
            if let Some(on) = rv.hidden_text() {
                self.in_hidden_text = on;
                return MergeShown::Nothing;
            }
        }
        if self.in_hidden_text {
            // WP's formatter encloses such text in its own marks for text that is not shown.
            let mark = matches!(tok, Token::RawSingleByte(HIDDEN_TEXT_ON | HIDDEN_TEXT_OFF));
            if mark || !self.shows_hidden_text && is_shown(tok) {
                return MergeShown::Nothing;
            }
        }
        match tok {
            // Outside merge codes this is text below the end of a row of fixed height.
            Token::RawSingleByte(HIDDEN_TEXT_ON) if opening || self.hidden == 0 => {
                self.hidden = self.hidden.saturating_add(1);
                MergeShown::Nothing
            }
            Token::RawSingleByte(HIDDEN_TEXT_OFF) if self.hidden > 0 => {
                self.hidden -= 1;
                MergeShown::Nothing
            }
            Token::RawVariable(rv) if rv.group == GROUP => {
                let code = rv.merge_code();
                self.opening = rv.merge_params_hidden() && matches!(code, Some(MergeCode::On(_)));
                let shown = code.filter(|_| self.hidden == 0);
                if self.display != MergeDisplay::Show {
                    // Without the names WP leaves out the parameters as well.
                    match code {
                        Some(MergeCode::On(_)) => self.hidden = self.hidden.saturating_add(1),
                        Some(MergeCode::Off(_)) => self.hidden = self.hidden.saturating_sub(1),
                        _ => {}
                    }
                }
                let Some(code) = shown else { return MergeShown::Nothing };
                let name = merge_command_name(code.command()).unwrap_or_default();
                match (self.display, code) {
                    (MergeDisplay::Hide, _) => MergeShown::Nothing,
                    (MergeDisplay::Marker, MergeCode::Off(_)) => MergeShown::Nothing,
                    (MergeDisplay::Marker, _) => MergeShown::Text("\u{2726}".into()),
                    // WP's names for these two appear in Reveal Codes only.
                    (_, MergeCode::Single(0x20 | 0x21)) => MergeShown::Nothing,
                    (_, MergeCode::Single(_)) => MergeShown::Text(format!("{name} ")),
                    (_, MergeCode::On(cmd::FIRSTCAP)) => MergeShown::Text("FRSTCAP(".into()),
                    (_, MergeCode::On(_)) => MergeShown::Text(format!("{name}(")),
                    (_, MergeCode::Off(_)) => MergeShown::Text(")".into()),
                }
            }
            _ if self.hidden > 0 && is_shown(tok) => MergeShown::Nothing,
            _ => MergeShown::NotMerge,
        }
    }
}

/// Text, line ends, tabs, notes and numbers: what hidden text takes from the page.
fn is_shown(tok: &Token) -> bool {
    tok.to_plain_text().is_some()
        || tok.is_line_break()
        || tok.is_tab()
        || matches!(tok, Token::RawVariable(rv) if rv.note_on().is_some() || rv.inline_number_on().is_some())
}

impl RawVariableFunction {
    /// The merge code in `self`, or `None` for other codes and for subcodes unknown to WP 8.1.
    pub fn merge_code(&self) -> Option<MergeCode> {
        if self.group != GROUP {
            return None;
        }
        let command = if self.subgroup < FIRST_PAIR { self.subgroup } else { self.subgroup & !1 };
        merge_command_name(command)?;
        Some(match self.subgroup {
            s if s < FIRST_PAIR => MergeCode::Single(s),
            s if s & 1 == 0 => MergeCode::On(s),
            _ => MergeCode::Off(command),
        })
    }

    /// `true` for the single command `command`.
    pub fn is_merge_single(&self, command: u8) -> bool {
        self.group == GROUP && self.subgroup == command && command < FIRST_PAIR
    }

    /// `true` for a code whose parameters are enclosed in hidden text.
    pub(crate) fn merge_params_hidden(&self) -> bool {
        self.group == GROUP && self.flags() == Some(0x03)
    }

    /// Reveal Codes name of a merge code.
    pub fn merge_reveal_label(&self) -> Option<String> {
        if self.group != GROUP {
            return None;
        }
        Some(match self.merge_code() {
            Some(code) if code.command() == cmd::MRGCMND => "MRG: MRGCOMMAND".to_string(),
            Some(code) => format!("MRG: {}", merge_command_name(code.command())?),
            None => "Unknown".to_string(),
        })
    }
}

/// Name of a command, by its subcode (of paired commands: the on code).
pub fn merge_command_name(command: u8) -> Option<&'static str> {
    if command < FIRST_PAIR {
        return SINGLE_NAMES.get(usize::from(command)).copied();
    }
    PAIR_NAMES.get(usize::from(command - FIRST_PAIR) / 2).copied()
}

/// Subcode of a command, by its name or the longer name used in macros.
pub fn merge_command_by_name(name: &str) -> Option<u8> {
    let name = name.trim().trim_end_matches('!').to_ascii_uppercase();
    let name = match name.as_str() {
        "MERGECOMMAND" | "MRGCOMMAND" => "MRGCMND",
        "FOR" => "FORNEXT",
        other => other,
    };
    let single = SINGLE_NAMES.iter().position(|n| *n == name).map(|i| i as u8);
    single.or_else(|| {
        PAIR_NAMES.iter().position(|n| *n == name).map(|i| FIRST_PAIR + 2 * i as u8)
    })
}

/// Names of all commands, in alphabetical order.
pub fn merge_command_names() -> Vec<&'static str> {
    let mut names: Vec<_> = SINGLE_NAMES.iter().chain(&PAIR_NAMES).copied().collect();
    names.sort_unstable();
    names.dedup();
    names
}

/// `true` for a command that takes parameters.
pub fn merge_command_has_params(command: u8) -> bool {
    command >= FIRST_PAIR
}

fn code(subgroup: u8, deletable: &[u8]) -> Token {
    // WP sets the low flag on both codes of a command with parameters.
    let mut body = vec![u8::from(subgroup >= FIRST_PAIR), 0x00, 0x00];
    body.extend_from_slice(deletable);
    Token::RawVariable(RawVariableFunction::new(GROUP, subgroup, body))
}

/// The code of a command without parameters.
pub fn merge_single(command: u8) -> Token {
    code(command, if command == cmd::ENDRECORD { &NO_COUNT } else { &[] })
}

/// The codes of a command, with its parameters. Commands without parameters ignore `params`.
pub fn merge_command(command: u8, params: Vec<Token>) -> Vec<Token> {
    if !merge_command_has_params(command) {
        return vec![merge_single(command)];
    }
    let mut out = Vec::with_capacity(params.len() + 2);
    out.push(code(command, &[]));
    out.extend(params);
    out.push(code(command + 1, &NO_POSITION));
    out
}

pub(crate) fn text_tokens(text: &str) -> Vec<Token> {
    text.chars()
        .filter(|c| *c != '\r')
        .map(|c| match c {
            '\n' => Token::HardReturn,
            '\t' => Token::Tab,
            c => Token::Char(c),
        })
        .collect()
}

/// `FIELD(name)`.
pub fn merge_field(name: &str) -> Vec<Token> {
    merge_command(cmd::FIELD, text_tokens(name))
}

/// The start of a data file as WP writes it: `FIELDNAMES(a;b)`, `ENDRECORD` and a hard page.
pub fn merge_field_names(names: &[&str]) -> Vec<Token> {
    let mut out = merge_command(cmd::FIELDNAMES, text_tokens(&names.join(";")));
    out.push(merge_single(cmd::ENDRECORD));
    out.push(Token::HardPage);
    out
}

/// Turn text such as `IF("FIELD(City)"="Rome")` into tokens, with the names of merge commands in
/// capitals that are followed by a parenthesis as codes.
pub fn merge_params_from_text(text: &str) -> Vec<Token> {
    let chars: Vec<char> = text.chars().collect();
    // Matching parentheses, so that nested commands need no second scan.
    let mut open = Vec::new();
    let mut close = vec![None; chars.len()];
    for (i, c) in chars.iter().enumerate() {
        match c {
            '(' => open.push(i),
            ')' => {
                if let Some(o) = open.pop() {
                    close[o] = Some(i);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::with_capacity(chars.len());
    let mut ends: Vec<(usize, u8)> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if let Some((end, command)) = ends.last().copied() {
            if end == i {
                out.push(code(command + 1, &NO_POSITION));
                ends.pop();
                i += 1;
                continue;
            }
        }
        if chars[i].is_ascii_uppercase() && (i == 0 || !chars[i - 1].is_alphanumeric()) {
            let len = chars[i..].iter().take(13).take_while(|c| c.is_ascii_uppercase()).count();
            let name: String = chars[i..i + len].iter().collect();
            let end = close.get(i + len).copied().flatten();
            if let (Some(end), Some(command)) = (end, merge_command_by_name(&name)) {
                if merge_command_has_params(command) {
                    out.push(code(command, &[]));
                    ends.push((end, command));
                    i += len + 1;
                    continue;
                }
            }
        }
        out.extend(text_tokens(&chars[i].to_string()));
        i += 1;
    }
    out
}

/// The condition of an `IF`. A bare name on the left of a comparison is a field, so that
/// `Tier=Gold` works as well as WP's `"FIELD(Tier)"="Gold"`.
pub fn merge_condition(expr: &str) -> Vec<Token> {
    merge_params_from_text(&native_condition(expr))
}

fn native_condition(expr: &str) -> String {
    if expr.contains("FIELD(") || expr.contains("VARIABLE(") {
        return expr.to_string();
    }
    let mut out = String::new();
    let mut rest = expr.trim();
    loop {
        let (part, op) = match find_unquoted(rest, &["&", "|"]) {
            Some((at, op)) => (&rest[..at], op),
            None => (rest, ""),
        };
        out.push_str(&native_comparison(part.trim()));
        out.push_str(op);
        if op.is_empty() {
            return out;
        }
        rest = &rest[part.len() + op.len()..];
    }
}

fn native_comparison(expr: &str) -> String {
    let is_number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let unquote = |s: &str| {
        let s = s.trim();
        let inner = ['"', '\''].iter().find_map(|q| s.strip_prefix(*q)?.strip_suffix(*q));
        inner.unwrap_or(s).to_string()
    };
    let upper = expr.to_ascii_uppercase();
    if let Some(at) = upper.find(" CONTAINS ") {
        let (field, text) = (unquote(&expr[..at]), unquote(&expr[at + 10..]));
        return format!("STRPOS(FIELD({field});{text})>0");
    }
    let Some((at, op)) = find_unquoted(expr, &["!=", "<>", "<=", ">=", "=", "<", ">"]) else {
        return match expr.strip_prefix('!') {
            Some(rest) => format!("!({})", native_comparison(rest.trim())),
            None if is_number(expr) || expr.is_empty() => expr.to_string(),
            None => format!("\"FIELD({})\"!=\"\"", unquote(expr)),
        };
    };
    let (lhs, rhs) = (expr[..at].trim(), expr[at + op.len()..].trim());
    if lhs.starts_with(['"', '\'']) || is_number(lhs) {
        return expr.to_string();
    }
    if is_number(rhs) {
        format!("FIELD({lhs}){op}{rhs}")
    } else {
        format!("\"FIELD({lhs})\"{op}\"{}\"", unquote(rhs))
    }
}

/// First place in `s`, outside quotes, where one of `ops` stands.
fn find_unquoted<'a>(s: &str, ops: &[&'a str]) -> Option<(usize, &'a str)> {
    let mut quote = None;
    for (i, c) in s.char_indices() {
        match quote {
            Some(q) if q == c => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None => {
                if let Some(op) = ops.iter().find(|op| s[i..].starts_with(**op)) {
                    return Some((i, op));
                }
            }
        }
    }
    None
}

/// Tokens of a command given by name and parameter text, as in the merge dialog.
pub fn merge_command_from_text(command: u8, params: &str) -> Vec<Token> {
    match command {
        cmd::IF => merge_command(command, merge_condition(params)),
        _ => merge_command(command, merge_params_from_text(params)),
    }
}

/// Fill in what WP stores next to merge codes: in an off code the position of its on code in the
/// document area, in `ENDRECORD` the number of `ENDFIELD`s since the last record plus one.
/// Only codes that wordexact made are changed.
pub(crate) fn complete_merge_codes(area: &mut [u8]) {
    if !area.contains(&GROUP) {
        return;
    }
    let mut open: Vec<(u8, usize)> = Vec::new();
    let mut fields = 0u16;
    let mut names_only = false;
    let mut at = 0;
    while at < area.len() {
        let byte = area[at];
        let len = match byte {
            0x00..=0xCF => 1,
            0xD0..=0xEF => match area.get(at + 2..at + 4) {
                Some(l) => usize::from(u16::from_le_bytes([l[0], l[1]])),
                None => return,
            },
            _ => match crate::wpd::stream::fixed_function_len(byte) {
                Some(len) => len,
                None => return,
            },
        };
        if len == 0 || at + len > area.len() {
            return;
        }
        if byte == GROUP {
            let sub = area[at + 1];
            match sub {
                cmd::ENDFIELD => fields = fields.saturating_add(1),
                cmd::ENDRECORD => {
                    // `DE 0D len16 flags nd16 count16 len16 0D DE`
                    if let Some(count) = area.get_mut(at + 7..at + 9).filter(|c| **c == NO_COUNT) {
                        let n = if names_only { 0 } else { fields.saturating_add(1).min(0xFFFE) };
                        count.copy_from_slice(&n.to_le_bytes());
                    }
                    fields = 0;
                    names_only = false;
                }
                s if s >= FIRST_PAIR && s & 1 == 0 => open.push((s, at)),
                s if s >= FIRST_PAIR => {
                    names_only |= s == cmd::FIELDNAMES + 1;
                    let on = open.iter().rposition(|(c, _)| *c == s - 1);
                    let start = on.map_or(0, |i| {
                        let start = open[i].1;
                        open.truncate(i);
                        start
                    });
                    if let Some(pos) = area.get_mut(at + 7..at + 11).filter(|p| **p == NO_POSITION) {
                        pos.copy_from_slice(&(start as u32).to_le_bytes());
                    }
                }
                _ => {}
            }
        }
        at += len;
    }
}

/// How WP displays the merge codes of a document with `prefix`.
pub fn merge_display(prefix: Option<&WpdPrefix>) -> MergeDisplay {
    let settings = prefix
        .and_then(|p| p.packets.iter().find(|p| p.packet_type == PACKET_DOCUMENT_SETTINGS));
    match settings.and_then(|p| p.data.get(DISPLAY_BYTE)) {
        Some(0x00) => MergeDisplay::Hide,
        Some(0x06) => MergeDisplay::Marker,
        _ => MergeDisplay::Show,
    }
}

/// Store how merge codes are displayed.
pub fn set_merge_display(prefix: &mut WpdPrefix, display: MergeDisplay) {
    if !prefix.packets.iter().any(|p| p.packet_type == PACKET_DOCUMENT_SETTINGS) {
        prefix.append_packet(0x08, PACKET_DOCUMENT_SETTINGS, 1, DOCUMENT_SETTINGS.to_vec());
    }
    let byte = prefix
        .packets
        .iter_mut()
        .find(|p| p.packet_type == PACKET_DOCUMENT_SETTINGS)
        .and_then(|p| p.data.get_mut(DISPLAY_BYTE));
    if let Some(byte) = byte {
        *byte = match display {
            MergeDisplay::Show => 0x02,
            MergeDisplay::Hide => 0x00,
            MergeDisplay::Marker => 0x06,
        };
    }
}

/// WP's codes for a merge code that older versions of wordexact wrote as `0xDB 0x90..=0x9B`.
pub(crate) fn upgrade_legacy_merge_code(rv: &RawVariableFunction) -> Option<Vec<Token>> {
    if rv.group != 0xDB || !(0x90..=0x9B).contains(&rv.subgroup) {
        return None;
    }
    let (nd, deletable) = rv.non_deletable_and_deletable()?;
    if !deletable.is_empty() {
        return None;
    }
    let text = std::str::from_utf8(nd).ok()?;
    Some(match rv.subgroup {
        0x90 => merge_field(text),
        0x91 => vec![merge_single(cmd::ENDFIELD)],
        0x92 => vec![merge_single(cmd::ENDRECORD)],
        0x93 => vec![merge_single(cmd::DATE)],
        0x94 => merge_command(cmd::IF, merge_condition(text)),
        0x95 => vec![merge_single(cmd::ELSE)],
        0x96 => vec![merge_single(cmd::ENDIF)],
        // Fields were named in these two; WP tests the text it is given.
        0x97 => merge_command(cmd::IFBLANK, text_tokens(text)),
        0x98 => merge_command(cmd::IFNOTBLANK, text_tokens(text)),
        0x99 => {
            let names: Vec<String> = serde_json::from_slice(nd).ok()?;
            let mut out = merge_command(cmd::FIELDNAMES, text_tokens(&names.join(";")));
            out.push(merge_single(cmd::ENDRECORD));
            out
        }
        0x9A => vec![merge_single(cmd::NEXTRECORD)],
        _ => merge_command(cmd::COMMENT, text_tokens(text)),
    })
}
