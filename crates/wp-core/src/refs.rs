//! WP 8.1's own codes and packets for links and references: hypertext, marks for tables of
//! contents, lists, indexes and tables of authorities, their definitions and generated text,
//! cross-references and targets, and subdocument links. See `docs/re/26-native-refs.md`.

use crate::codes::{
    Attribute, CrossRefKind, DefList, DefToa, DefToc, HyperlinkDef, RawVariableFunction, TocPageFormat, Token,
};
use crate::wp_charsets::{unicode_to_wp_extended_char, wp_extended_char_to_unicode};
use crate::wpd::{StyleDefinition, WpdPrefix, PACKET_SUBDOCUMENT};

/// Document path, URL or macro name of a hypertext link.
pub const PACKET_LINK_TARGET: u8 = 0x07;
/// Definition of a table of contents, list, index or table of authorities.
pub const PACKET_REF_DEFINITION: u8 = 0x0B;
/// Path of a subdocument.
pub const PACKET_SUBDOC_PATH: u8 = 0x0C;
/// Table of authorities entry: full form with its section, or only a short form.
pub const PACKET_TOA_ENTRY: u8 = 0x0D;
/// Index heading and subheading.
pub const PACKET_INDEX_ENTRY: u8 = 0x0E;
/// Name of a cross-reference target.
pub const PACKET_XREF_TARGET: u8 = 0x0F;
/// Name of the bookmark a hypertext link goes to.
pub const PACKET_LINK_BOOKMARK: u8 = 0x17;

/// WP's system styles for links and generated text.
const STYLE_HYPERTEXT: u32 = 0x97;
/// The two character styles of Format in a page of the Web.
pub(crate) const STYLE_MONOSPACED: u32 = 0xCC;
pub(crate) const STYLE_CUSTOM_HTML: u32 = 0xCD;
const STYLE_TOC_1: u32 = 0x98;
const STYLE_INDEX_1: u32 = 0x9D;
const STYLE_INDEX_2: u32 = 0x9E;
const STYLE_LIST: u32 = 0x9F;
const STYLE_TOA: u32 = 0xA0;

const LINK_COLOR: [u8; 3] = [0, 0, 0xFF];

/// Names of the system styles above, as WP's Reveal Codes shows them.
pub(crate) fn system_style_name(id: u32) -> Option<&'static str> {
    Some(match id {
        STYLE_HYPERTEXT => "Hypertext",
        0x98 => "TableOfCont1",
        0x99 => "TableOfCont2",
        0x9A => "TableOfCont3",
        0x9B => "TableOfCont4",
        0x9C => "TableOfCont5",
        STYLE_INDEX_1 => "Index1",
        STYLE_INDEX_2 => "Index2",
        STYLE_LIST => "List",
        STYLE_TOA => "TableOfAuth",
        STYLE_MONOSPACED => "Monospaced",
        STYLE_CUSTOM_HTML => "Custom HTML",
        _ => return None,
    })
}

/// `text` as WP stores names in packets: one word per character (set and number), then 0.
pub(crate) fn name_bytes(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 * text.len() + 2);
    for ch in text.chars().filter(|&c| c != '\0') {
        let word = match (ch, unicode_to_wp_extended_char(ch)) {
            (' '..='~', _) => ch as u16,
            (_, Some((set, n))) => u16::from_le_bytes([n, set]),
            // Not in WP's sets; older versions wrote UTF-16 for all of these.
            _ => u16::try_from(u32::from(ch)).unwrap_or(u16::from(b'?')),
        };
        out.extend_from_slice(&word.to_le_bytes());
    }
    out.extend_from_slice(&[0, 0]);
    out
}

/// The name of a bookmark or of the one a link leads to. Generate gives its own ones a 1 and a number that is not
/// text; they are `_Page12` here, which can stand in any file format.
pub(crate) fn bookmark_name(bytes: &[u8]) -> String {
    match bytes {
        [1, 0, lo, hi, ..] => format!("_Page{}", u16::from_le_bytes([*lo, *hi])),
        mut text => take_name(&mut text),
    }
}

/// Read a name written like [`name_bytes`] from the front of `bytes` and skip it.
pub(crate) fn take_name(bytes: &mut &[u8]) -> String {
    let mut out = String::new();
    while let Some((&[n, set], rest)) = bytes.split_first_chunk::<2>() {
        *bytes = rest;
        if (n, set) == (0, 0) {
            break;
        }
        let ch = wp_extended_char_to_unicode(set, n)
            .or_else(|| char::from_u32(u32::from(u16::from_le_bytes([n, set]))));
        out.extend(ch);
    }
    out
}

/// What a definition mark generates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefDefinition {
    Toc(DefToc),
    List(DefList),
    Index { format: TocPageFormat, combine: bool },
    Toa(DefToa),
}

/// What a definition can name besides its numbering: see `docs/re/40-tools-menu.md`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DefinitionOptions {
    /// Name of the style of each level; empty for WP's own (`TableOfCont1`, `Index1`, ...).
    pub styles: Vec<String>,
    /// A page number format of its own (`U+F920` for the number); `None` uses that of the document.
    pub page_format: Option<String>,
    /// An index: the document with the words to look up. Empty for none.
    pub concordance: String,
    /// A list: take the captions of the boxes with this counter (`0x81` figure, `0x82` table,
    /// `0x83` text, `0x84` user, `0x85` equation).
    pub captions: Option<u8>,
}

/// A link or reference code with the contents of the packets it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefCode {
    TocMark(u8),
    TocMarkEnd,
    ListMark(String),
    ListMarkEnd,
    IndexMark { heading: String, subheading: String },
    /// The full form is the text of the subdocument packet `text_pid`.
    ToaFull { section: String, short_form: String, text_pid: u16 },
    ToaShort(String),
    Target(String),
    Subdoc(String),
    SubdocBegin(String),
    SubdocEnd,
    Define(RefDefinition),
    GeneratedBegin,
    GeneratedEnd,
    CrossRef(CrossRefKind, String),
    CrossRefEnd,
    LinkBegin(HyperlinkDef),
    LinkEnd,
}

fn packet_data(prefix: Option<&WpdPrefix>, pid: Option<u16>, packet_type: u8) -> &[u8] {
    prefix
        .zip(pid)
        .and_then(|(p, pid)| p.packet_by_id(pid))
        .filter(|p| p.packet_type == packet_type)
        .map_or(&[], |p| &p.data)
}

fn packet_name(prefix: Option<&WpdPrefix>, pid: Option<u16>, packet_type: u8) -> String {
    take_name(&mut packet_data(prefix, pid, packet_type))
}

/// Path of the subdocument that a `0xD4 0x09`, `0x0E` or `0x0F` code belongs to.
pub(crate) fn subdoc_path(prefix: Option<&WpdPrefix>, code: &RawVariableFunction) -> String {
    packet_name(prefix, code.prefix_ids().first().copied(), PACKET_SUBDOC_PATH)
}

/// Decode `code`, taking names from `prefix`.
pub fn decode(prefix: Option<&WpdPrefix>, code: &RawVariableFunction) -> Option<RefCode> {
    let nd = || Some(code.non_deletable_and_deletable()?.0);
    let ids = code.prefix_ids();
    let pid = ids.first().copied();
    Some(match (code.group, code.subgroup) {
        (0xD4, 0x0A) => RefCode::TocMark(nd()?.first()?.saturating_add(1).clamp(1, 5)),
        (0xD4, 0x0B) => RefCode::TocMarkEnd,
        (0xD4, 0x0C) => RefCode::ListMark(take_name(&mut nd()?)),
        (0xD4, 0x0D) => RefCode::ListMarkEnd,
        (0xD4, 0x06) => {
            let mut d = packet_data(prefix, pid, PACKET_INDEX_ENTRY).get(2..)?;
            RefCode::IndexMark {
                heading: take_name(&mut d),
                subheading: take_name(&mut d),
            }
        }
        (0xD4, 0x07) => {
            let entry = prefix?.packet_by_id(pid?)?;
            if entry.packet_type != PACKET_TOA_ENTRY {
                return None;
            }
            let mut d = &entry.data[..];
            match entry.child_ids() {
                Some(children) => {
                    d = &d[2 + 2 * children.len()..];
                    RefCode::ToaFull {
                        short_form: take_name(&mut d),
                        section: take_name(&mut d),
                        text_pid: children.first().copied().unwrap_or(0),
                    }
                }
                None => RefCode::ToaShort(take_name(&mut d)),
            }
        }
        (0xD4, 0x08) => RefCode::Target(packet_name(prefix, pid, PACKET_XREF_TARGET)),
        (0xD4, 0x09) => RefCode::Subdoc(packet_name(prefix, pid, PACKET_SUBDOC_PATH)),
        (0xD4, 0x0E) => RefCode::SubdocBegin(packet_name(prefix, pid, PACKET_SUBDOC_PATH)),
        (0xD4, 0x0F) => RefCode::SubdocEnd,
        (0xD3, 0x16) => RefCode::Define(decode_definition(prefix?, pid?)?),
        (0xD3, 0x08) => RefCode::GeneratedBegin,
        (0xD3, 0x09) => RefCode::GeneratedEnd,
        (0xD5, sub @ 0x00..=0x11) if sub & 1 == 1 => RefCode::CrossRefEnd,
        (0xD5, sub @ 0x00..=0x11) => {
            let counter = || {
                prefix
                    .zip(pid)
                    .and_then(|(p, pid)| p.counter_by_pid(pid))
                    .map(|c| c.name)
                    .unwrap_or_default()
            };
            let kind = match sub {
                0x00 => CrossRefKind::Counter(counter()),
                0x02 => CrossRefKind::Box(counter()),
                0x04 => CrossRefKind::Page,
                0x06 => CrossRefKind::SecondaryPage,
                0x08 => CrossRefKind::Chapter,
                0x0A => CrossRefKind::Volume,
                0x0C => CrossRefKind::ParagraphNumber,
                0x0E => CrossRefKind::FootnoteNumber,
                _ => CrossRefKind::EndnoteNumber,
            };
            // The code repeats the name of the target.
            RefCode::CrossRef(kind, take_name(&mut nd()?))
        }
        (0xD4, 0x34) => RefCode::LinkBegin(HyperlinkDef {
            target: match nd() {
                // 1: a document or bookmark, 2: a macro.
                Some([2, ..]) => format!("{MACRO_LINK}{}", packet_name(prefix, pid, PACKET_LINK_TARGET)),
                _ => packet_name(prefix, pid, PACKET_LINK_TARGET),
            },
            bookmark: bookmark_name(packet_data(prefix, ids.get(1).copied(), PACKET_LINK_BOOKMARK)),
        }),
        (0xD4, 0x36) => RefCode::LinkEnd,
        _ => return None,
    })
}

impl crate::document::Document {
    /// The style WP shows links in, once the document has one.
    pub fn hyperlink_style(&self) -> Option<u16> {
        self.styles().into_iter().find(|s| s.system_id == Some(STYLE_HYPERTEXT)).map(|s| s.pid)
    }
}

/// Stands in front of the name of a macro that a hypertext link plays.
pub const MACRO_LINK: &str = "macro:";

fn decode_definition(prefix: &WpdPrefix, pid: u16) -> Option<RefDefinition> {
    let pkt = prefix.packet_by_id(pid)?;
    if pkt.packet_type != PACKET_REF_DEFINITION {
        return None;
    }
    let children = pkt.child_ids().unwrap_or_default();
    let (&kind, d) = pkt.data.get(2 + 2 * children.len()..)?.split_first()?;
    let format = |i: usize| {
        let mode = d.get(i).copied().unwrap_or(4);
        TocPageFormat::from_u8(mode).unwrap_or_default()
    };
    let mut name = d.get(2..).unwrap_or(&[]);
    Some(match kind {
        0 => {
            let levels = children.len().saturating_sub(1).clamp(1, 5);
            RefDefinition::Toc(DefToc {
                num_levels: levels as u8,
                formats: std::array::from_fn(|i| format(i.min(levels - 1))),
                wrap_last_level: d.get(levels).is_some_and(|&w| w != 0),
            })
        }
        1 => RefDefinition::List(DefList {
            format: format(0),
            name: take_name(&mut name),
        }),
        2 => RefDefinition::Index {
            format: format(0),
            combine: d.get(1).is_some_and(|f| f & 2 != 0),
        },
        3 => RefDefinition::Toa(DefToa {
            format: format(0),
            underlining_allowed: d.get(1).is_some_and(|f| f & 1 != 0),
            combine: d.get(1).is_some_and(|f| f & 2 != 0),
            section: take_name(&mut name),
        }),
        _ => return None,
    })
}

/// The [`DefinitionOptions`] of the definition in packet `pid`.
pub(crate) fn definition_options(prefix: &WpdPrefix, pid: u16) -> Option<DefinitionOptions> {
    let children = prefix.packet_by_id(pid)?.child_ids().unwrap_or_default();
    let levels = match decode_definition(prefix, pid)? {
        RefDefinition::Toc(d) => usize::from(d.num_levels),
        RefDefinition::Index { .. } => 2,
        RefDefinition::List(_) | RefDefinition::Toa(_) => 1,
    };
    let child = |i: usize| children.get(i).copied().and_then(|pid| prefix.packet_by_id(pid));
    let is_index = levels == 2 && children.len() == 4 && child(2).is_none_or(|p| p.packet_type == PACKET_LINK_TARGET);
    let after = levels + usize::from(is_index);
    Some(DefinitionOptions {
        styles: (0..levels)
            .map(|i| child(i).and_then(|p| p.parse_style_data()).map(|s| s.name).unwrap_or_default())
            .collect(),
        page_format: child(after).and_then(|p| p.page_num_format_string()).filter(|f| !f.is_empty()),
        concordance: if is_index { packet_name(Some(prefix), children.get(2).copied(), PACKET_LINK_TARGET) } else { String::new() },
        captions: child(after + 1)
            .filter(|p| p.packet_type == crate::wpd::PACKET_COUNTERS_DATA)
            .and_then(|p| p.data.first().copied())
            .filter(|n| (0x81..=0x85).contains(n)),
    })
}

/// Styles of the levels of the definition a `0xD3 0x16` code refers to.
pub(crate) fn definition_styles(
    prefix: &WpdPrefix,
    code: &RawVariableFunction,
) -> Vec<Option<StyleDefinition>> {
    let packet = code.prefix_ids().first().and_then(|&pid| prefix.packet_by_id(pid));
    let children = packet.and_then(|p| p.child_ids()).unwrap_or_default();
    children
        .into_iter()
        .map(|pid| prefix.packet_by_id(pid)?.parse_style_data())
        .collect()
}

impl RawVariableFunction {
    pub fn is_gen_txt_begin(&self) -> bool {
        (self.group, self.subgroup) == (0xD3, 0x08)
    }

    pub fn is_gen_txt_end(&self) -> bool {
        (self.group, self.subgroup) == (0xD3, 0x09)
    }

    /// Reveal Codes name of a link or reference code, and which sides of its code point outward
    /// (`(starts, ends)`; neither for a single code).
    pub fn ref_reveal_name(&self) -> Option<(&'static str, bool, bool)> {
        let single = |name| (name, false, false);
        Some(match (self.group, self.subgroup) {
            (0xD4, 0x06) => single("Index"),
            (0xD4, 0x07) => single("ToA"),
            (0xD4, 0x08) => single("Target"),
            (0xD4, 0x09) => single("Subdoc"),
            (0xD4, sub @ (0x0A | 0x0B)) => ("Mrk Txt ToC", sub == 0x0A, sub == 0x0B),
            (0xD4, sub @ (0x0C | 0x0D)) => ("Mrk Txt List", sub == 0x0C, sub == 0x0D),
            (0xD4, 0x0E) => single("Subdoc Begin"),
            (0xD4, 0x0F) => single("Subdoc End"),
            (0xD4, sub @ (0x34 | 0x36)) => ("Hypertext", sub == 0x34, sub == 0x36),
            (0xD3, sub @ (0x08 | 0x09)) => ("Gen Txt", sub == 0x08, sub == 0x09),
            (0xD3, 0x16) => single("Def Mark"),
            (0xD5, sub @ 0x00..=0x11) if sub & 1 == 0 => {
                single(CROSS_REF_NAMES[usize::from(sub / 2)])
            }
            _ => return None,
        })
    }

    /// `(group, on subgroup, is_on)` of a code around text that WP needs to be paired. The text
    /// between them is the user's, unlike that of an `expansion_pair` unit.
    pub(crate) fn mark_pair(&self) -> Option<(u8, u8, bool)> {
        matches!((self.group, self.subgroup), (0xD4, 0x0A..=0x0D) | (0xD3, 0x08 | 0x09))
            .then_some((self.group, self.subgroup & !1, self.subgroup & 1 == 0))
    }

    /// Like `mark_pair`, also for the ends of links (`0xD4 0x34` and `0x36`) and subdocuments.
    pub(crate) fn enclosing_pair(&self) -> Option<(u8, u8, bool)> {
        match (self.group, self.subgroup) {
            (0xD4, sub @ (0x0E | 0x0F)) => Some((0xD4, 0x0E, sub == 0x0E)),
            (0xD4, sub @ (0x34 | 0x36)) => Some((0xD4, 0x34, sub == 0x34)),
            _ => self.mark_pair(),
        }
    }

    /// Code around or beside text, with flags 1 and `nd` as its contents.
    fn mark(group: u8, subgroup: u8, nd: &[u8], rest: &[u8]) -> Token {
        let mut body = vec![0x01];
        body.extend_from_slice(&(nd.len() as u16).to_le_bytes());
        body.extend_from_slice(nd);
        body.extend_from_slice(rest);
        Token::RawVariable(Self::new(group, subgroup, body))
    }

    /// Code that names packets.
    fn with_packets(group: u8, subgroup: u8, flags: u8, pids: &[u16], nd: &[u8], rest: &[u8]) -> Token {
        let mut body = vec![flags, pids.len() as u8];
        for pid in pids {
            body.extend_from_slice(&pid.to_le_bytes());
        }
        body.extend_from_slice(&(nd.len() as u16).to_le_bytes());
        body.extend_from_slice(nd);
        body.extend_from_slice(rest);
        Token::RawVariable(Self::new(group, subgroup, body))
    }
}

/// Reveal Codes names of `0xD5 0x00`, `0x02`, ..
const CROSS_REF_NAMES: [&str; 9] = [
    "Ref Count",
    "Ref Box",
    "Ref Pg",
    "Ref Sec Pg",
    "Ref Ch",
    "Ref Vol",
    "Ref Para",
    "Ref Footnote",
    "Ref Endnote",
];

/// Offset of the matching begin code; [`store_begin_offsets`] fills it in.
const NO_OFFSET: [u8; 4] = [0; 4];
/// Place of a subdocument's icon on its line; WP updates it.
const ICON_PLACE: [u8; 4] = [0xC0, 0x01, 0xE0, 0x00];

pub(crate) fn generated_begin() -> Token {
    RawVariableFunction::mark(0xD3, 0x08, &[0, 0], &[])
}

pub(crate) fn generated_end() -> Token {
    RawVariableFunction::mark(0xD3, 0x09, &[0, 0], &NO_OFFSET)
}

pub(crate) fn toc_mark(level: u8) -> [Token; 2] {
    let nd = [level.clamp(1, 5) - 1, 0, 0];
    [
        RawVariableFunction::mark(0xD4, 0x0A, &nd, &[]),
        RawVariableFunction::mark(0xD4, 0x0B, &nd, &NO_OFFSET),
    ]
}

pub(crate) fn cross_ref_end(kind: &CrossRefKind) -> Token {
    Token::RawVariable(RawVariableFunction::new(
        0xD5,
        cross_ref_code(kind) + 1,
        vec![3, 0, 0],
    ))
}

fn cross_ref_code(kind: &CrossRefKind) -> u8 {
    match kind {
        CrossRefKind::Counter(_) => 0x00,
        CrossRefKind::Box(_) => 0x02,
        CrossRefKind::Page => 0x04,
        CrossRefKind::SecondaryPage => 0x06,
        CrossRefKind::Chapter => 0x08,
        CrossRefKind::Volume => 0x0A,
        CrossRefKind::ParagraphNumber => 0x0C,
        CrossRefKind::FootnoteNumber => 0x0E,
        CrossRefKind::EndnoteNumber => 0x10,
    }
}

/// On and off parts of a system style: before the first code, before the text, after the text.
fn system_style_parts(id: u32) -> [Vec<Token>; 3] {
    let raw = |group: u8, subgroup: u8, nd: &[u8]| {
        let mut body = vec![0, 0, 0];
        body.extend_from_slice(nd);
        Token::RawVariable(RawVariableFunction::new(group, subgroup, body))
    };
    // Left indent to tab stop `n` (from half an inch right of the margin on).
    let indent = |n: u16| {
        let pos = |n: u16| (0x04B0 + 600 * n).to_le_bytes();
        let mut nd = pos(n).to_vec();
        if n > 1 {
            for _ in 0..2 {
                nd.extend_from_slice(&pos(n - 1));
                nd.extend_from_slice(&0x2328u16.to_le_bytes());
            }
        }
        raw(0xE0, 0x30, &nd)
    };
    let back = |n: u16| raw(0xE0, 0x00, &(0x04B0 + 600 * n).to_le_bytes());
    // Each entry hangs one tab stop; deeper levels start further right.
    let hanging = |level: u16| {
        let mut out: Vec<Token> = (1..=level).map(indent).collect();
        out.push(back(level - 1));
        out
    };
    match id {
        0x98..=0x9C => {
            let level = (id - 0x97) as u16;
            let before = if level == 1 { vec![Token::HardReturn] } else { Vec::new() };
            [before, hanging(level), Vec::new()]
        }
        STYLE_INDEX_1 => [Vec::new(), vec![indent(1), indent(2), back(1), back(0)], Vec::new()],
        STYLE_INDEX_2 => [Vec::new(), hanging(2), Vec::new()],
        STYLE_LIST => [Vec::new(), hanging(1), Vec::new()],
        STYLE_TOA => [Vec::new(), Vec::new(), vec![Token::HardReturn]],
        _ => [Vec::new(), Vec::new(), Vec::new()],
    }
}

fn system_style_hash(id: u32) -> [u8; 2] {
    match id {
        STYLE_HYPERTEXT => [0xCD, 0x4F],
        0x98 => [0x56, 0x6D],
        0x99 | 0x9E => [0x21, 0xF9],
        0x9A => [0x9B, 0x82],
        0x9B => [0xC5, 0xFE],
        0x9C => [0x4A, 0xED],
        0x9D => [0x0A, 0x63],
        0x9F => [0x48, 0xDD],
        STYLE_MONOSPACED => [0x8A, 0xA8],
        STYLE_CUSTOM_HTML => [0x86, 0xB7],
        _ => [0xC6, 0x0C],
    }
}

fn link_color(from: [u8; 3], to: [u8; 3]) -> Token {
    let mut body = vec![0, 3, 0];
    body.extend_from_slice(&to);
    body.extend_from_slice(&from);
    Token::RawVariable(RawVariableFunction::new(0xD4, 0x18, body))
}

fn link_style_on() -> [Token; 2] {
    [link_color([0; 3], LINK_COLOR), Token::AttrOn(Attribute::Underline)]
}

fn link_style_off() -> [Token; 2] {
    [Token::AttrOff(Attribute::Underline), link_color(LINK_COLOR, [0; 3])]
}

impl WpdPrefix {
    /// Packet with exactly this contents, new or existing.
    fn shared_packet(&mut self, flags: u8, packet_type: u8, data: Vec<u8>) -> u16 {
        let existing = self
            .packets
            .iter()
            .find(|p| p.packet_type == packet_type && p.flags == flags && p.data == data);
        match existing {
            Some(p) => p.id,
            None => self.append_packet(flags, packet_type, 1, data),
        }
    }

    /// WP's own system style `id`, with the contents WP 8.1 gives it.
    pub(crate) fn ensure_ref_style(&mut self, id: u32) -> StyleDefinition {
        self.ensure_style_with(id, 0)
    }

    /// [`Self::ensure_ref_style`]; `face` is the font of the style for letters of one width.
    pub(crate) fn ensure_style_with(&mut self, id: u32, face: u16) -> StyleDefinition {
        let find = |prefix: &Self| {
            prefix
                .packets
                .iter()
                .filter_map(|p| p.parse_style_data())
                .find(|d| d.system_id == Some(id))
        };
        if let Some(def) = find(self) {
            return def;
        }
        let encode = |t: &[Token]| crate::wpd::encode_document_area(t);
        let (parts, kind): ([Vec<u8>; 4], [u8; 2]) = if id == STYLE_HYPERTEXT {
            let (on, off) = (encode(&link_style_on()), encode(&link_style_off()));
            ([on, Vec::new(), Vec::new(), off], [2, 0x03])
        } else if id == STYLE_MONOSPACED {
            let face = encode(&[Token::RawVariable(RawVariableFunction::font_face(face, 600))]);
            ([face.clone(), Vec::new(), Vec::new(), face], [2, 0x03])
        } else if id == STYLE_CUSTOM_HTML {
            let all = [Attribute::Redline, Attribute::DoubleUnderline];
            ([encode(&all.map(Token::AttrOn)), Vec::new(), Vec::new(), encode(&all.map(Token::AttrOff))], [2, 0x13])
        } else {
            let [before, on, after] = system_style_parts(id).map(|t| encode(&t));
            ([before, on, after, Vec::new()], [3, 0x1F])
        };
        let mut data = vec![1, 0, 0, 0, 4, 0];
        data.extend_from_slice(&40u32.to_le_bytes());
        for part in &parts {
            data.extend_from_slice(&(part.len() as u32).to_le_bytes());
        }
        data.extend_from_slice(&kind);
        data.extend_from_slice(&system_style_hash(id));
        data.extend_from_slice(&[0x24, 0]);
        data.extend_from_slice(&id.to_le_bytes());
        data.extend_from_slice(&id.to_le_bytes());
        data.extend(parts.concat());
        self.append_packet(0x0B, crate::wpd::PACKET_STYLE_DATA, 1, data);
        find(self).expect("a style with valid contents was just added")
    }

    fn definition_packet(&mut self, children: &[u16], rest: &[u8]) -> u16 {
        let mut data = (children.len() as u16).to_le_bytes().to_vec();
        for pid in children {
            data.extend_from_slice(&pid.to_le_bytes());
        }
        data.extend_from_slice(rest);
        // With flags 9, which also occur, WP only finds the definition if a second use is counted.
        self.shared_packet(0x05, PACKET_REF_DEFINITION, data)
    }

    /// Packet of the list `name`: an existing definition, or a new one with `format`.
    fn list_packet(&mut self, name: &str, format: Option<TocPageFormat>) -> u16 {
        let existing = self.packets.iter().find(|p| {
            matches!(decode_definition(self, p.id), Some(RefDefinition::List(d))
                if d.name.eq_ignore_ascii_case(name) && format.is_none_or(|f| f == d.format))
        });
        if let Some(p) = existing {
            return p.id;
        }
        let style = self.ensure_ref_style(STYLE_LIST).pid;
        let mut rest = vec![1, format.unwrap_or_default().to_u8(), 0];
        rest.extend(name_bytes(name));
        self.definition_packet(&[style, 0, 0], &rest)
    }

    /// Begin and end code of the marks around an entry of the list `name`.
    pub(crate) fn list_mark(&mut self, name: &str) -> [Token; 2] {
        let pid = self.list_packet(name, None).to_le_bytes();
        let nd = name_bytes(name);
        [
            RawVariableFunction::mark(0xD4, 0x0C, &nd, &pid),
            RawVariableFunction::mark(0xD4, 0x0D, &nd, &[pid.as_slice(), &NO_OFFSET].concat()),
        ]
    }

    /// Code for a point mark, target, subdocument link or definition (`None` for the others,
    /// which come in pairs).
    pub(crate) fn ref_code(&mut self, code: &RefCode) -> Option<Token> {
        let mark = |sub, pid| RawVariableFunction::with_packets(0xD4, sub, 0x80, &[pid], &[], &[]);
        Some(match code {
            RefCode::IndexMark { heading, subheading } => {
                let mut data = vec![0, 0];
                data.extend(name_bytes(heading));
                data.extend(name_bytes(subheading));
                mark(0x06, self.shared_packet(0x02, PACKET_INDEX_ENTRY, data))
            }
            RefCode::ToaFull { section, short_form, text_pid } => {
                let mut data = vec![1, 0];
                data.extend_from_slice(&text_pid.to_le_bytes());
                data.extend(name_bytes(short_form));
                data.extend(name_bytes(section));
                mark(0x07, self.append_packet(0x05, PACKET_TOA_ENTRY, 1, data))
            }
            RefCode::ToaShort(name) => {
                mark(0x07, self.shared_packet(0, PACKET_TOA_ENTRY, name_bytes(name)))
            }
            RefCode::Target(name) => mark(0x08, self.target_packet(name)),
            RefCode::Subdoc(path) => {
                // WP 8.1 hangs when it saves two links that share a packet.
                subdoc_link(self.append_packet(0, PACKET_SUBDOC_PATH, 1, name_bytes(path)))
            }
            RefCode::Define(def) => {
                let (kind, pid) = self.definition(def);
                RawVariableFunction::with_packets(0xD3, 0x16, 0x80, &[pid], &[kind], &[0, 0])
            }
            _ => return None,
        })
    }

    /// The code `0xD3 0x16` for the definition in packet `pid`.
    pub(crate) fn definition_code(kind: u8, pid: u16) -> Token {
        RawVariableFunction::with_packets(0xD3, 0x16, 0x80, &[pid], &[kind], &[0, 0])
    }

    /// Packet of the style `name`: one of the document, or one of WP's own, which is made.
    fn style_named(&mut self, name: &str, standard: u32) -> u16 {
        let wanted = name.trim();
        if wanted.is_empty() {
            return self.ensure_ref_style(standard).pid;
        }
        let same = |n: &str| n.eq_ignore_ascii_case(wanted);
        if let Some(id) = (STYLE_TOC_1..=STYLE_TOA).find(|id| system_style_name(*id).is_some_and(same)) {
            return self.ensure_ref_style(id).pid;
        }
        let of_document = self.packets.iter().filter_map(|p| p.parse_style_data()).find(|d| same(&d.name)).map(|d| d.pid);
        of_document.unwrap_or_else(|| self.ensure_ref_style(standard).pid)
    }

    /// Packet of a definition with options. `old` is the packet it replaces, if any: a changed list
    /// keeps its packet, because marks name it.
    pub(crate) fn definition_with(&mut self, def: &RefDefinition, options: &DefinitionOptions, old: Option<u16>) -> (u8, u16) {
        if old.is_none() && *options == DefinitionOptions::default() {
            return self.definition(def);
        }
        let style = |prefix: &mut Self, i: usize, standard: u32| {
            prefix.style_named(options.styles.get(i).map_or("", |s| s), standard)
        };
        let (kind, mut children, rest): (u8, Vec<u16>, Vec<u8>) = match def {
            RefDefinition::Toc(d) => {
                let levels = d.num_levels.clamp(1, 5);
                let children = (0..levels).map(|i| style(self, i.into(), STYLE_TOC_1 + u32::from(i))).collect();
                let mut rest = vec![0];
                rest.extend(d.formats[..usize::from(levels)].iter().map(|f| f.to_u8()));
                rest.extend_from_slice(&[u8::from(d.wrap_last_level), 0, 0]);
                (0, children, rest)
            }
            RefDefinition::List(d) => {
                let mut rest = vec![1, d.format.to_u8(), 0];
                rest.extend(name_bytes(&d.name));
                (1, vec![style(self, 0, STYLE_LIST)], rest)
            }
            RefDefinition::Index { format, combine } => {
                let mut children = vec![style(self, 0, STYLE_INDEX_1), style(self, 1, STYLE_INDEX_2)];
                children.push(match &options.concordance[..] {
                    "" => 0,
                    path => self.shared_packet(0, PACKET_LINK_TARGET, name_bytes(path)),
                });
                (2, children, vec![2, format.to_u8(), 2 * u8::from(*combine), 0, 0])
            }
            RefDefinition::Toa(d) => {
                let flags = u8::from(d.underlining_allowed) | 2 * u8::from(d.combine);
                let mut rest = vec![3, d.format.to_u8(), flags];
                rest.extend(name_bytes(&d.section));
                (3, vec![style(self, 0, STYLE_TOA)], rest)
            }
        };
        children.push(match options.page_format.as_deref().filter(|f| !f.is_empty()) {
            Some(format) => self.add_page_num_format_packet(format),
            None => 0,
        });
        if matches!(def, RefDefinition::List(_)) {
            children.push(options.captions.map_or(0, |n| self.caption_counter(n)));
        }
        if let Some(pid) = old {
            let mut data = (children.len() as u16).to_le_bytes().to_vec();
            children.iter().for_each(|pid| data.extend_from_slice(&pid.to_le_bytes()));
            data.extend_from_slice(&rest);
            if let Some(p) = self.packets.iter_mut().find(|p| p.id == pid) {
                p.data = data;
            }
            return (kind, pid);
        }
        (kind, self.definition_packet(&children, &rest))
    }

    /// WP's counter for the captions of a kind of box.
    fn caption_counter(&mut self, counter: u8) -> u16 {
        crate::native_graphics::counter_packet(self, counter)
    }

    fn definition(&mut self, def: &RefDefinition) -> (u8, u16) {
        match def {
            RefDefinition::Toc(d) => {
                let levels = d.num_levels.clamp(1, 5);
                let mut children: Vec<u16> = (0..u32::from(levels))
                    .map(|i| self.ensure_ref_style(STYLE_TOC_1 + i).pid)
                    .collect();
                children.push(0);
                let mut rest = vec![0];
                rest.extend(d.formats[..usize::from(levels)].iter().map(|f| f.to_u8()));
                rest.extend_from_slice(&[u8::from(d.wrap_last_level), 0, 0]);
                (0, self.definition_packet(&children, &rest))
            }
            RefDefinition::List(d) => (1, self.list_packet(&d.name, Some(d.format))),
            RefDefinition::Index { format, combine } => {
                let head = self.ensure_ref_style(STYLE_INDEX_1).pid;
                let sub = self.ensure_ref_style(STYLE_INDEX_2).pid;
                let rest = [2, format.to_u8(), 2 * u8::from(*combine), 0, 0];
                (2, self.definition_packet(&[head, sub, 0, 0], &rest))
            }
            RefDefinition::Toa(d) => {
                let style = self.ensure_ref_style(STYLE_TOA).pid;
                let flags = u8::from(d.underlining_allowed) | 2 * u8::from(d.combine);
                let mut rest = vec![3, d.format.to_u8(), flags];
                rest.extend(name_bytes(&d.section));
                (3, self.definition_packet(&[style, 0], &rest))
            }
        }
    }

    fn target_packet(&mut self, name: &str) -> u16 {
        self.shared_packet(0, PACKET_XREF_TARGET, name_bytes(name))
    }

    /// Text of a full form, as the subdocument packet its mark refers to.
    pub(crate) fn toa_text_packet(&mut self, text: &[Token]) -> u16 {
        let pid = self.add_subdocument_packet(text);
        if let Some(p) = self.packets.last_mut().filter(|p| p.packet_type == PACKET_SUBDOCUMENT) {
            p.flags = 0x06;
        }
        pid
    }

    /// Cross-reference to `target` showing `value`.
    pub(crate) fn cross_ref(&mut self, kind: &CrossRefKind, target: &str, value: &str) -> Vec<Token> {
        let counter = match kind {
            CrossRefKind::Counter(name) | CrossRefKind::Box(name) => {
                let of_boxes = name.strip_prefix("System Counter ").and_then(|n| n.parse::<u8>().ok()).filter(|n| (1..=5).contains(n));
                match of_boxes {
                    Some(n) => self.caption_counter(0x80 + n),
                    None => self.counter_by_name(name).map_or(0, |(pid, _)| pid),
                }
            }
            _ => 0,
        };
        let pids = [counter, self.target_packet(target)];
        let (sub, nd) = (cross_ref_code(kind), name_bytes(target));
        let mut out = vec![RawVariableFunction::with_packets(0xD5, sub, 0x83, &pids, &nd, &[])];
        out.extend(value.chars().map(Token::Char));
        out.push(cross_ref_end(kind));
        out
    }

    /// Codes that begin and end a hypertext link, with the style WP shows links in.
    pub(crate) fn hyperlink(&mut self, def: &HyperlinkDef) -> [Vec<Token>; 2] {
        let mut name = |packet_type, text: &str| match text {
            "" => 0,
            text => self.shared_packet(0, packet_type, name_bytes(text)),
        };
        let pids = [
            name(PACKET_LINK_TARGET, def.target.strip_prefix(MACRO_LINK).unwrap_or(&def.target)),
            name(PACKET_LINK_BOOKMARK, &def.bookmark),
        ];
        let kind = if def.target.starts_with(MACRO_LINK) { 2 } else { 1 };
        self.link_codes(pids, kind)
    }

    /// A bookmark that Generate makes for a link, and its name for the link. WP names it with a 1 and a number that is
    /// not text, sets bit 4 and writes `kind` where the length of a name is: `0xFF` for a mark around text, 8 for a
    /// target, 0 for an index mark.
    pub(crate) fn numbered_bookmark(&mut self, number: u16, kind: u8) -> (u16, u16) {
        let [lo, hi] = number.to_le_bytes();
        let bookmark = self.shared_packet(0, crate::wpd::PACKET_BOOKMARK_DATA, vec![0, 0, 0x0C, kind, 1, 0, lo, hi, 0, 0]);
        (bookmark, self.shared_packet(0, PACKET_LINK_BOOKMARK, vec![1, 0, lo, hi, 0, 0]))
    }

    /// The codes of a link to the document and the bookmark in packets `pids`; `kind` 1, or 2 for a macro.
    pub(crate) fn link_codes(&mut self, pids: [u16; 2], kind: u8) -> [Vec<Token>; 2] {
        let style = self.ensure_ref_style(STYLE_HYPERTEXT);
        let raw = |subgroup: u8, body: &[u8]| {
            Token::RawVariable(RawVariableFunction::new(0xD4, subgroup, body.to_vec()))
        };
        let style_code = Token::RawVariable;
        let mut open = vec![
            RawVariableFunction::with_packets(0xD4, 0x34, 0x82, &pids, &[kind], &NO_OFFSET),
            style_code(RawVariableFunction::style_char_begin_on(style.pid, style.hash)),
        ];
        open.extend(link_style_on());
        open.push(style_code(RawVariableFunction::style_char_begin_off()));
        open.push(raw(0x35, &[2, 0, 0]));
        let mut close = vec![
            raw(0x36, &[2, 2, 0, 0, 0, 3, 0, 0, 0, 0]),
            style_code(RawVariableFunction::style_char_end_on(style.pid, style.hash)),
        ];
        close.extend(link_style_off());
        close.push(style_code(RawVariableFunction::style_char_end_off()));
        close.push(raw(0x37, &[2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
        [open, close]
    }

}

/// The first packet a code names.
pub(crate) fn packet_of(token: &Token) -> Option<u16> {
    match token {
        Token::RawVariable(rv) => rv.prefix_ids().first().copied(),
        _ => None,
    }
}

/// Link to the subdocument whose path is in packet `pid`.
pub(crate) fn subdoc_link(pid: u16) -> Token {
    RawVariableFunction::with_packets(0xD4, 0x09, 0x80, &[pid], &[0, 0], &ICON_PLACE)
}

/// Codes around the text of the subdocument whose path is in packet `pid`. They take the place of its link.
pub(crate) fn subdoc_text(pid: u16) -> [Token; 2] {
    let nd = [0; 3];
    let end = [&[0], &ICON_PLACE[..], &NO_OFFSET].concat();
    [
        RawVariableFunction::with_packets(0xD4, 0x0E, 0x81, &[pid, 0, 0], &nd, &ICON_PLACE),
        RawVariableFunction::with_packets(0xD4, 0x0F, 0x81, &[pid], &nd, &end),
    ]
}

/// Stands for a hyphen of a page number format in the text of page numbers.
pub(crate) const FORMAT_HYPHEN: char = '\u{2010}';

/// One paragraph of generated text in `style`: `text`, then the page numbers. `contents`: it
/// stands in a table of contents. `wrapped`: the last
/// level of contents that wraps. Its lines hang, and the number stands behind the text, in brackets
/// where it would stand at the margin.
pub(crate) fn generated_entry(
    style: Option<&StyleDefinition>,
    mut text: Vec<Token>,
    mut format: TocPageFormat,
    pages: &str,
    [contents, wrapped]: [bool; 2],
) -> Vec<Token> {
    let code = Token::RawVariable;
    if wrapped {
        text.splice(..0, [code(RawVariableFunction::new(0xE0, 0x00, vec![0, 0, 0])), code(RawVariableFunction::hard_left_indent())]);
        if matches!(format, TocPageFormat::FlushRight | TocPageFormat::FlushRightDotLeader) {
            format = TocPageFormat::FollowsEntryParens;
        }
    }
    let mut out = Vec::new();
    if let Some(s) = style {
        out.extend(RawVariableFunction::para_style_on_tokens(s));
    }
    out.extend(text);
    if !pages.is_empty() {
        let (before, after) = match format {
            // Contents keep the two codes around the number.
            TocPageFormat::None => (contents.then(Vec::new), None),
            TocPageFormat::FollowsEntry => (Some(vec![Token::Char(' ')]), None),
            TocPageFormat::FollowsEntryParens => {
                (Some(vec![Token::Char(' '), Token::Char('(')]), Some(Token::Char(')')))
            }
            TocPageFormat::FlushRight => (Some(vec![code(RawVariableFunction::flush_right())]), None),
            TocPageFormat::FlushRightDotLeader => {
                (Some(vec![code(RawVariableFunction::flush_right_dot())]), None)
            }
        };
        if let Some(before) = before {
            out.extend(before);
            // WP marks the page numbers with these two codes.
            out.push(Token::RawSingleByte(0x8A));
            // A hyphen of the page number format is WP's hyphen code, that of a range is a character.
            let pages = if format == TocPageFormat::None { "" } else { pages };
            out.extend(pages.chars().map(|c| if c == FORMAT_HYPHEN { Token::RawSingleByte(0x84) } else { Token::Char(c) }));
            out.push(Token::RawSingleByte(0x8B));
        }
        out.extend(after);
    }
    match style {
        Some(s) => {
            out.push(code(RawVariableFunction::style_para_end_on(s.pid, s.hash)));
            out.push(Token::HardReturn);
            out.extend(s.off_part1.iter().chain(&s.off_part2).cloned());
            out.push(code(RawVariableFunction::style_para_end_off()));
        }
        None => out.push(Token::HardReturn),
    }
    out
}

/// Tells which tokens are part of the codes at an end of a link (`0xD4 0x34`..`0x35` and
/// `0x36`..`0x37`), when it sees the tokens one after the other.
#[derive(Debug, Default)]
pub(crate) struct LinkCodes(bool);

impl LinkCodes {
    pub(crate) fn holds(&mut self, tok: &Token) -> bool {
        match tok {
            Token::RawVariable(v) if v.group == 0xD4 && (0x34..=0x37).contains(&v.subgroup) => {
                self.0 = v.subgroup & 1 == 0;
                true
            }
            // A line end cannot be in them: this one has lost its other half.
            tok => {
                self.0 &= !tok.is_line_break();
                self.0
            }
        }
    }
}

/// `0x88`: WP 8.1 writes it behind text that follows `[Hd Center on Marg]` or `[Hd Flush Right]`,
/// in front of the line end or the next such code (docs/re/18). Its converter writes it for the
/// "end of centring or alignment" code of WP 5.1. Reveal Codes shows nothing for it.
pub const END_OF_ALIGNED_TEXT: u8 = 0x88;

/// Tells which tokens Reveal Codes does not show because they belong to a code before them: WP
/// shows each end of a link, a whole cross-reference and a note as one code.
#[derive(Debug, Default)]
pub struct HiddenCodes {
    until: Option<(u8, u8)>,
    deleted: bool,
}

impl HiddenCodes {
    /// Whether `tok`, the next token of the document, is hidden.
    pub fn hides(&mut self, tok: &Token) -> bool {
        let code = match tok {
            // Around page numbers in generated text.
            Token::RawSingleByte(0x8A | 0x8B) => return true,
            // Text that WP keeps for its Undo, and the marks of inserted text.
            Token::RawFixed { code: 0xF1, payload } => {
                match payload.first() {
                    Some(0) => self.deleted = true,
                    Some(1) => self.deleted = false,
                    _ => {}
                }
                return true;
            }
            _ if self.deleted => return true,
            // The marks WP keeps for itself: the end of centred text, what its formatter
            // and its checks while typing leave behind (docs/re/22, section 4).
            tok if tok.is_unseen_mark() => return true,
            Token::RawVariable(v) => (v.group, v.subgroup),
            _ => (0, 0),
        };
        if let Some(end) = self.until {
            if code == end || tok.is_line_break() {
                self.until = None;
            }
            return !tok.is_line_break();
        }
        // The raised number of a footnote or endnote belongs to its code too.
        if matches!(code, (0xD4, 0x34 | 0x36) | (0xD5, 0x00..=0x11) | (0xD7, 0x00..=0x03)) && code.1 & 1 == 0 || code == (0xD1, 0x16) {
            self.until = Some((code.0, code.1 + 1));
        }
        // The end of a run of due delayed codes whose begin is gone.
        code == (0xD1, 0x17)
    }
}

/// Store in each end code of a mark, link, generated text or subdocument where in the encoded
/// document area its begin code is, as WP does. WP does not need it, so the end codes of loaded
/// files stay as they are.
pub(crate) fn store_begin_offsets(area: &mut [u8]) {
    let mut begins: std::collections::BTreeMap<(u8, u8), Vec<usize>> = Default::default();
    let mut at = 0;
    while let Some(&group) = area.get(at) {
        let len = match group {
            0xD0..=0xEF => match area.get(at + 2..at + 4) {
                Some(size) => usize::from(u16::from_le_bytes([size[0], size[1]])),
                None => return,
            },
            0xF0..=0xFF => crate::wpd::fixed_function_len(group).unwrap_or(1),
            _ => 1,
        };
        if len == 0 || at + len > area.len() {
            return;
        }
        // Codes of begin and end, and the least size of an end code that has the offset.
        let sub = if len > 4 { area[at + 1] } else { 0xFF };
        let pair = match (group, sub) {
            (0xD3, 0x08 | 0x09) => Some((sub & !1, 16)),
            (0xD4, 0x0A | 0x0B) => Some((sub & !1, 17)),
            (0xD4, 0x0C | 0x0D) => Some((sub & !1, 18)),
            (0xD4, 0x0E | 0x0F) => Some((sub & !1, 25)),
            (0xD4, 0x34 | 0x35) => Some((sub, 0)),
            (0xD4, 0x36) => Some((0x34, 17)),
            (0xD4, 0x37) => Some((0x35, 18)),
            _ => None,
        };
        if let Some((begin, min_len)) = pair {
            let open = begins.entry((group, begin)).or_default();
            if begin == sub {
                open.push(at);
            } else if let Some(offset) = open.pop().filter(|_| len >= min_len) {
                let end = at + len - 3;
                area[end - 4..end].copy_from_slice(&(offset as u32).to_le_bytes());
            }
        }
        at += len;
    }
}
