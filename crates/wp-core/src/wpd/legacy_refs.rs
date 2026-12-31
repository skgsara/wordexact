//! Upgrade of the private codes `0xDB 0x40..=0x72` that wordexact once wrote for links and
//! references to WP 8.1's own ([`crate::refs`]). WP showed them as `[Unknown]`.

use super::prefix::WpdPrefix;
use crate::codes::{
    CrossRefKind, DefToa, DefToc, HyperlinkDef, RawVariableFunction, TocPageFormat, Token,
};
use crate::refs::{self, RefCode, RefDefinition};

/// Reads the fields of a private code; strings have a length word and are UTF-8.
struct Fields<'a>(&'a [u8]);

impl Fields<'_> {
    fn byte(&mut self) -> Option<u8> {
        let (&b, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(b)
    }

    fn text(&mut self) -> Option<String> {
        let (len, rest) = self.0.split_first_chunk::<2>()?;
        let len = usize::from(u16::from_le_bytes(*len));
        let text = std::str::from_utf8(rest.get(..len)?).ok()?;
        self.0 = &rest[len..];
        Some(text.to_string())
    }
}

fn is_legacy(rv: &RawVariableFunction) -> bool {
    rv.group == 0xDB
        && matches!(rv.subgroup, 0x40 | 0x41 | 0x50..=0x54 | 0x58..=0x5A | 0x60..=0x62 | 0x68..=0x72)
}

pub(super) fn has_legacy_refs(tokens: &[Token]) -> bool {
    tokens.iter().any(|t| matches!(t, Token::RawVariable(rv) if is_legacy(rv)))
}

/// Replace the private codes in `tokens`; one that cannot be read stays as it is.
pub(super) fn upgrade_refs(prefix: &mut WpdPrefix, tokens: Vec<Token>) -> Vec<Token> {
    let mut out = Vec::with_capacity(tokens.len());
    let mut open_refs = Open::default();
    for tok in tokens {
        match &tok {
            Token::RawVariable(rv) if is_legacy(rv) => {
                match upgrade_code(prefix, rv, &mut open_refs) {
                    Some(codes) => out.extend(codes),
                    None => out.push(tok),
                }
            }
            _ => out.push(tok),
        }
    }
    out
}

/// End codes for what is open; the private end codes do not say.
#[derive(Default)]
struct Open {
    link: Vec<Token>,
    cross_ref: Vec<Token>,
    toc_level: u8,
    subdocs: Vec<Token>,
}

fn upgrade_code(
    prefix: &mut WpdPrefix,
    rv: &RawVariableFunction,
    open: &mut Open,
) -> Option<Vec<Token>> {
    let mut nd = Fields(rv.non_deletable_and_deletable()?.0);
    let section = |n: Option<u8>| Some(DefToa::section_name(n?));
    let format = |n: u8| TocPageFormat::from_u8(n).unwrap_or_default();
    let code = match rv.subgroup {
        0x40 => {
            nd.byte()?; // drawn as a button
            let def = HyperlinkDef { target: nd.text()?, bookmark: nd.text()? };
            let [begin, end] = prefix.hyperlink(&def);
            open.link = end;
            return Some(begin);
        }
        0x41 => return Some(std::mem::take(&mut open.link)),
        0x50 => {
            open.toc_level = nd.byte()?;
            let [begin, _] = refs::toc_mark(open.toc_level);
            return Some(vec![begin]);
        }
        0x51 => {
            let [_, end] = refs::toc_mark(open.toc_level);
            return Some(vec![end]);
        }
        0x52 => RefCode::IndexMark { heading: nd.text()?, subheading: nd.text()? },
        0x53 => RefCode::ToaFull {
            section: section(nd.byte())?,
            short_form: nd.text()?,
            text_pid: *rv.prefix_ids().first()?,
        },
        0x54 => RefCode::ToaShort(nd.text()?),
        0x58 => RefCode::Target(nd.text()?),
        0x59 => {
            let kind = nd.byte()?;
            let (target, counter) = (nd.text()?, nd.text()?);
            let kind = match kind {
                0 => CrossRefKind::Page,
                1 => CrossRefKind::SecondaryPage,
                2 => CrossRefKind::Chapter,
                3 => CrossRefKind::Volume,
                4 => CrossRefKind::ParagraphNumber,
                5 => CrossRefKind::FootnoteNumber,
                6 => CrossRefKind::EndnoteNumber,
                7 => CrossRefKind::Counter(counter),
                _ => return None,
            };
            let mut codes = prefix.cross_ref(&kind, &target, "");
            open.cross_ref = codes.split_off(1);
            return Some(codes);
        }
        0x5A => return Some(std::mem::take(&mut open.cross_ref)),
        0x60 => {
            let num_levels = nd.byte()?.clamp(1, 5);
            let mut formats = [TocPageFormat::default(); 5];
            for f in &mut formats {
                *f = format(nd.byte()?);
            }
            RefCode::Define(RefDefinition::Toc(DefToc {
                num_levels,
                formats,
                wrap_last_level: nd.byte()? != 0,
            }))
        }
        0x61 => RefCode::Define(RefDefinition::Index { format: format(nd.byte()?), combine: true }),
        0x62 => {
            let (section, format) = (section(nd.byte())?, format(nd.byte()?));
            nd.byte()?; // "passim", which WP does not have
            RefCode::Define(RefDefinition::Toa(DefToa {
                section,
                format,
                underlining_allowed: nd.byte()? != 0,
                combine: true,
            }))
        }
        0x68 => return Some(vec![refs::generated_begin()]),
        0x69 => return Some(vec![refs::generated_end()]),
        0x70 => RefCode::Subdoc(nd.text()?),
        0x71 => {
            let link = prefix.ref_code(&RefCode::Subdoc(nd.text()?))?;
            let [begin, end] = refs::subdoc_text(refs::packet_of(&link)?);
            open.subdocs.push(end);
            return Some(vec![begin]);
        }
        0x72 => return Some(open.subdocs.pop().into_iter().collect()),
        _ => return None,
    };
    Some(vec![prefix.ref_code(&code)?])
}
