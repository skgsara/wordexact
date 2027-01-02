//! Import of spreadsheets into a document, and links to them (Insert > Spreadsheet/Database).
//!
//! WP 8.1 puts a link between two codes, `D4 3A` and `D4 3B`, which share a packet `07` with the
//! name of the file in UTF-16. (WP 8.1 for Linux itself writes eight bytes of rubbish there and
//! cannot find the file again after a save; it does read the name from our files.) The first code
//! also holds the range as text and as numbers, and as what the cells came in.

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::codes::{RawVariableFunction, Token};
use crate::document::Document;
use crate::merge_codes::{cmd, merge_single};
use crate::native_table::{CellCode, CellJustify};
use crate::spreadsheet::{Book, CellAlign, Range};

pub const PACKET_LINK_NAME: u8 = 0x07;
const GROUP: u8 = 0xD4;
const BEGIN: u8 = 0x3A;
const END: u8 = 0x3B;
/// WP's tables have at most so many columns and rows.
const MAX_COLUMNS: usize = 64;
const MAX_ROWS: usize = 32_767;
/// Largest spreadsheet that is read.
pub const MAX_FILE: u64 = 64 << 20;

/// What the cells become ("Import As", "Link As").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SheetTarget {
    #[default]
    Table,
    Text,
    MergeData,
}

impl SheetTarget {
    fn code(self) -> u8 {
        match self {
            Self::Table => 1,
            Self::Text => 2,
            Self::MergeData => 3,
        }
    }
}

/// A link in the document: where its two codes are, and what they say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetLink {
    pub start: usize,
    pub end: usize,
    pub path: String,
    pub range: String,
    pub target: SheetTarget,
}

/// The name in a packet of a link.
pub fn packet_name(data: &[u8]) -> String {
    let units: Vec<u16> = data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|u| *u != 0).collect();
    String::from_utf16_lossy(&units)
}

fn begin_code(pid: u16, range: &str, r: &Range, target: SheetTarget) -> RawVariableFunction {
    let text: Vec<u8> = range.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    // Four bytes that hold an address in WP's files, the kind of the source (a spreadsheet), what
    // it becomes, 2, and the range.
    let mut d = vec![0, 0, 0, 0, 1, target.code(), 2];
    d.extend((text.len() as u16 / 2).to_le_bytes());
    d.extend(text);
    for n in [1, r.top.min(0xFFFF) as u16, r.left, 0, r.bottom.min(0xFFFF) as u16, r.right] {
        d.extend(n.to_le_bytes());
    }
    d.extend([0, 0x80, 0xC0, 0x01, 0xE0, 0]);
    let mut body = vec![0x81, 1];
    body.extend(pid.to_le_bytes());
    body.extend((d.len() as u16).to_le_bytes());
    body.extend(d);
    RawVariableFunction::new(GROUP, BEGIN, body)
}

fn end_code(pid: u16, target: SheetTarget) -> RawVariableFunction {
    let [a, b] = pid.to_le_bytes();
    let last = if target == SheetTarget::MergeData { 0x52 } else { 0x42 };
    RawVariableFunction::new(GROUP, END, vec![0x81, 1, a, b, 0, 0, 0xC0, 0x01, 0xE0, 0, last, 0, 0, 0])
}

impl RawVariableFunction {
    /// Range and kind of a link's first code.
    pub fn sheet_link_begin(&self) -> Option<(String, SheetTarget)> {
        if (self.group, self.subgroup) != (GROUP, BEGIN) {
            return None;
        }
        let d = self.body.get(4 + usize::from(self.body.get(1)?.checked_sub(1)?) * 2 + 2..)?;
        let target = match d.get(5)? {
            2 => SheetTarget::Text,
            3 => SheetTarget::MergeData,
            _ => SheetTarget::Table,
        };
        let n = usize::from(u16::from_le_bytes([*d.get(7)?, *d.get(8)?]));
        Some((packet_name(d.get(9..9 + 2 * n)?), target))
    }

    pub fn is_sheet_link_end(&self) -> bool {
        (self.group, self.subgroup) == (GROUP, END)
    }
}

/// The links of the text, in order.
pub fn links(doc: &Document) -> Vec<SheetLink> {
    let mut out = Vec::new();
    let mut open: Option<(usize, String, SheetTarget, String)> = None;
    for (i, t) in doc.tokens().iter().enumerate() {
        let Token::RawVariable(f) = t else { continue };
        if let Some((range, target)) = f.sheet_link_begin() {
            let packet = f.prefix_ids().first().and_then(|p| doc.wpd_prefix()?.packet_by_id(*p));
            let path = packet.filter(|p| p.packet_type == PACKET_LINK_NAME).map(|p| packet_name(&p.data)).unwrap_or_default();
            open = Some((i, range, target, path));
        } else if f.is_sheet_link_end() {
            if let Some((start, range, target, path)) = open.take() {
                out.push(SheetLink { start, end: i, path, range, target });
            }
        }
    }
    out
}

fn letters(s: &str, out: &mut Vec<Token>) {
    for c in s.chars() {
        out.push(match c {
            '\n' | '\r' => Token::HardReturn,
            '\t' => Token::Char(' '),
            c => Token::Char(c),
        });
    }
}

/// The codes for the cells of `r`.
fn cells(doc: &mut Document, book: &Book, r: &Range, target: SheetTarget) -> Result<Vec<Token>, String> {
    let columns = usize::from(r.right - r.left) + 1;
    let rows = (r.bottom - r.top) as usize + 1;
    if target == SheetTarget::Table && (columns > MAX_COLUMNS || rows > MAX_ROWS) {
        return Err(format!("{} has {columns} columns and {rows} rows; a table has at most {MAX_COLUMNS} and {MAX_ROWS}", r.name()));
    }
    if columns as u64 * rows as u64 > 2_000_000 {
        return Err(format!("{} is too large", r.name()));
    }
    let mut out = Vec::new();
    if target != SheetTarget::Table {
        for row in r.top..=r.bottom {
            for column in r.left..=r.right {
                if let Some(c) = book.cell(r, row, column) {
                    letters(&c.text, &mut out);
                }
                match target {
                    SheetTarget::MergeData => out.extend([merge_single(cmd::ENDFIELD), Token::HardReturn]),
                    _ if column < r.right => out.push(Token::Tab),
                    _ => {}
                }
            }
            match target {
                SheetTarget::MergeData => out.extend([merge_single(cmd::ENDRECORD), Token::HardPage]),
                _ if row < r.bottom => out.push(Token::HardReturn),
                _ => {}
            }
        }
        return Ok(out);
    }
    let mut content = vec![Vec::new(); columns * rows];
    for (i, cell) in content.iter_mut().enumerate() {
        if let Some(c) = book.cell(r, r.top + (i / columns) as u32, r.left + (i % columns) as u16) {
            letters(&c.text, cell);
        }
    }
    // WP makes a column of twelve letters 1540 units wide and one of nine 1136.
    let widths = &book.sheets[r.sheet].widths;
    let mut wide: Vec<i32> =
        (r.left..=r.right).map(|c| (i32::from(widths.get(&c).copied().unwrap_or(9)) * 135 - 76).clamp(300, 7800)).collect();
    let (sum, room) = (wide.iter().sum::<i32>(), doc.text_width_on_sheet().max(1200));
    if sum > room {
        wide.iter_mut().for_each(|w| *w = (i64::from(*w) * i64::from(room) / i64::from(sum)).max(120) as i32);
    }
    let prefix = doc.ensure_wpd_prefix_mut();
    let mut out = Document::table_tokens(prefix, &wide, rows, &content, None);
    let (mut row, mut column) = (0u32, 0u16);
    for t in &mut out {
        let Token::RawVariable(f) = t else { continue };
        if f.is_table_row() {
            column = 0;
            row += 1;
        } else if f.is_table_cell() {
            column += 1;
        } else {
            continue;
        }
        let align = book.cell(r, r.top + row - 1, r.left + column).map_or(CellAlign::Left, |c| c.align);
        if align != CellAlign::Left {
            if let Some(mut code) = CellCode::parse(f) {
                let mut look = code.text_format();
                look.justify = Some(if align == CellAlign::Right { CellJustify::Right } else { CellJustify::Center });
                code.set_text_format(&look);
                *f = code.to_code(f);
            }
        }
    }
    Ok(out)
}

/// Put the cells at the cursor; with `link`, between the codes that remember `link` as their file
/// and `range` as it was typed.
pub fn insert(doc: &mut Document, book: &Book, range: &str, target: SheetTarget, link: Option<&str>) -> Result<(), String> {
    let r = book.range(range).ok_or_else(|| format!("no range {range:?} in the spreadsheet"))?;
    if target == SheetTarget::Table && doc.is_inside_table(doc.cursor()) {
        return Err("there can be no table in a table".into());
    }
    let out = tokens(doc, book, &r, range, target, link)?;
    doc.insert_tokens(&out);
    Ok(())
}

/// The codes that [`insert`] puts in.
fn tokens(doc: &mut Document, book: &Book, r: &Range, range: &str, target: SheetTarget, link: Option<&str>) -> Result<Vec<Token>, String> {
    let mut out = cells(doc, book, r, target)?;
    if let Some(path) = link {
        let data = path.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        let pid = doc.ensure_wpd_prefix_mut().append_packet(0, PACKET_LINK_NAME, 2, data);
        let named = if range.trim().is_empty() { book.range_name(r) } else { range.trim().to_string() };
        out.insert(0, Token::RawVariable(begin_code(pid, &named, r, target)));
        out.push(Token::RawVariable(end_code(pid, target)));
    }
    Ok(out)
}

/// Replace what stands between the codes of link `at` by what the file holds now.
pub fn update(doc: &mut Document, at: usize, book: &Book) -> Result<(), String> {
    let link = links(doc).into_iter().nth(at).ok_or("there is no such link")?;
    change(doc, at, book, &link.path, &link.range, link.target)
}

/// Give link `at` another file, range or form, and read it again (Edit Link).
pub fn change(doc: &mut Document, at: usize, book: &Book, path: &str, range: &str, target: SheetTarget) -> Result<(), String> {
    let link = links(doc).into_iter().nth(at).ok_or("there is no such link")?;
    let r = book.range(range).ok_or_else(|| format!("no range {range:?} in the spreadsheet"))?;
    if target == SheetTarget::Table && doc.is_inside_table(link.start) {
        return Err("there can be no table in a table".into());
    }
    // Made before the old ones go: what cannot be read again stays as it is.
    let new = tokens(doc, book, &r, range, target, Some(path))?;
    let cursor = doc.cursor();
    doc.delete_range(link.start, link.end + 1);
    let before = doc.tokens().len();
    doc.set_cursor(link.start);
    doc.insert_tokens(&new);
    let added = doc.tokens().len() - before;
    doc.set_cursor(if cursor > link.end { cursor - (link.end + 1 - link.start) + added } else { cursor.min(link.start) });
    Ok(())
}

/// The link the cursor is in, or the next one behind it, else the last one.
pub fn link_at(doc: &Document) -> Option<usize> {
    let all = links(doc);
    let c = doc.cursor();
    all.iter().position(|l| l.end >= c).or_else(|| all.len().checked_sub(1))
}

/// Where a linked file may be read from. A document can name any file, and opening it must not make
/// the program talk to another machine or to a device: no addresses, no network shares, no
/// directories of devices and processes, only an ordinary file of bounded size. A name without a
/// directory belongs to the directory of the document.
pub fn link_file(name: &str, document: Option<&Path>) -> Result<PathBuf, String> {
    let name = name.trim();
    let refuse = |why: &str| Err(format!("{name}: {why}"));
    if name.is_empty() || name.contains('\0') {
        return Err("the link has no file name".into());
    }
    let scheme = name.split_once(':').is_some_and(|(s, _)| s.len() > 1 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b)));
    if name.starts_with("//") || name.starts_with("\\\\") || name.starts_with("\\??\\") || scheme {
        return refuse("links to other machines are not followed");
    }
    let mut path = PathBuf::from(name);
    if path.is_relative() {
        path = document.and_then(Path::parent).unwrap_or(Path::new("")).join(path);
    }
    let real = path.canonicalize().map_err(|_| format!("File not found -- {}", path.display()))?;
    #[cfg(windows)]
    if let Some(Component::Prefix(p)) = real.components().next() {
        use std::path::Prefix;
        if matches!(p.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..) | Prefix::DeviceNS(_)) {
            return refuse("links to other machines are not followed");
        }
    }
    let first = real.components().find_map(|c| match c {
        Component::Normal(n) => Some(n.to_string_lossy().into_owned()),
        _ => None,
    });
    // GNOME shows shares of other machines below `/run/user/1000/gvfs`.
    let share = real.components().any(|c| c.as_os_str() == "gvfs" || c.as_os_str() == ".gvfs");
    if cfg!(unix) && (share || matches!(first.as_deref(), Some("dev" | "proc" | "sys" | "net" | "afs"))) {
        return refuse("files of this directory are not read");
    }
    let about = std::fs::metadata(&real).map_err(|e| format!("{}: {e}", real.display()))?;
    if !about.is_file() {
        return refuse("not a file");
    }
    if about.len() > MAX_FILE {
        return refuse("the file is too large");
    }
    Ok(real)
}

/// Read the spreadsheet a link or a dialog names.
pub fn load(name: &str, document: Option<&Path>) -> Result<Book, String> {
    let path = link_file(name, document)?;
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    Book::read(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// Update every link; the messages are those of links that could not be read and stay as they were.
pub fn update_all(doc: &mut Document, document: Option<&Path>) -> (usize, Vec<String>) {
    let (mut done, mut problems) = (0, Vec::new());
    for (i, link) in links(doc).into_iter().enumerate() {
        match load(&link.path, document).and_then(|book| update(doc, i, &book)) {
            Ok(()) => done += 1,
            Err(e) => problems.push(e),
        }
    }
    (done, problems)
}
