//! Tables of contents, lists and indexes of WP 5.x: their definitions and the text made from them
//! (`docs/re/22`, read from what WP's converter writes for 25 files).

use super::*;

/// Code of WP 5.x that ends the text of a generated list.
const GENERATED_END: u8 = 0x9B;
const LIST: u8 = 0x20;
const INDEX: u8 = 0x10;
const AUTHORITIES: u8 = 0x30;

/// Indents and back tabs that begin an entry.
fn entry_codes(line_before: bool, indents: usize, back_tabs: usize) -> Vec<u8> {
    let mut out = if line_before { vec![0xCC] } else { Vec::new() };
    for _ in 0..indents {
        put_var(&mut out, 0xE0, 0x30, &[0, 0, 0]);
    }
    for _ in 0..back_tabs {
        put_var(&mut out, 0xE0, 0x00, &[0, 0, 0]);
    }
    out
}

impl Translator<'_> {
    /// Paragraph Number Definition: 24 bytes for eight levels and the numbers to begin with, in an old and a new
    /// half. Three bytes say how a number looks: what stands before and behind it and the kind of number.
    /// The styles are numbered `1`, `2` and so on.
    pub(super) fn outline_definition(&mut self, body: &[u8], out: &mut Vec<u8>) {
        let Some(new) = body.get(40..80) else { return };
        let levels: &[[u8; 3]] = new[..24].as_chunks().0;
        let kinds: Vec<u8> = levels
            .iter()
            .map(|level| match level[1] {
                _ if level[0] == 0 => 0,
                b'a' => 1,
                b'A' => 2,
                b'i' => 3,
                b'I' => 4,
                _ => 0,
            })
            .collect();
        let pid = match self.outlines.iter().find(|o| o.0 == new[..24]) {
            Some(&(_, pid)) => pid,
            None => {
                let name = utf16z(&(self.outlines.len() + 1).to_string());
                // Empty text, then the looks of the levels.
                let mut texts = vec![vec![0, 0]];
                texts.extend(levels.iter().map(|&[before, number, behind]| {
                    // A WP character has its number and set there, a visible one stands for itself.
                    let mut text = match before {
                        0 => vec![number, behind],
                        _ => [before, number, behind].iter().filter(|&&b| b != b' ' && b != 0).flat_map(|&b| [b, 0]).collect(),
                    };
                    text.extend([0, 0]);
                    text
                }));
                let mut data = vec![0u8; 18];
                data[0] = 8;
                data.extend([0x24, 0xFF, 0xFF]);
                data.extend_from_slice(&kinds);
                let mut at = data.len() + 2 * texts.len() + name.len();
                for text in &texts {
                    data.extend((at as u16).to_le_bytes());
                    at += text.len();
                }
                data.extend(name);
                data.extend(texts.into_iter().flatten());
                let Some(pid) = self.packet(0x09, crate::wpd::prefix::PACKET_OUTLINE_STYLE, data) else { return };
                self.outlines.push((new[..24].to_vec(), pid));
                pid
            }
        };
        let mut pids = vec![9];
        for pid in std::iter::once(pid).chain([0; 8]) {
            pids.extend(pid.to_le_bytes());
        }
        let mut nd = vec![0, 0];
        nd.extend(kinds);
        nd.push(0x24);
        pids.extend((nd.len() as u16).to_le_bytes());
        pids.extend(nd);
        put_var(out, 0xD3, 0x0E, &[&[0x80], &pids[..]].concat());
        put_nd(out, 0xD8, 0x06, &[&[8, 0], &new[24..]].concat());
    }

    /// Definition of a table of contents, list, index or table of authorities, whose text is in `rest` if it was
    /// generated, which is the result.
    pub(super) fn list_definition(&mut self, body: &[u8], rest: &[u8], out: &mut Vec<u8>) -> bool {
        let Some((&what, modes)) = body.split_first() else { return false };
        let mode = |i: usize| modes.get(i).copied().unwrap_or(0);
        // The system styles of the entries, and what follows their numbers in the packet.
        let (styles, tail): (Vec<Option<(u8, Vec<u8>)>>, Vec<u8>) = match what {
            0..=4 => {
                let levels = usize::from(what) + 1;
                let style = |level: usize| Some((0x18 + level as u8, entry_codes(level == 0, level + 1, 1)));
                let mut tail = vec![0];
                tail.extend((0..levels).map(mode));
                tail.extend([0, 0, 0]);
                ((0..levels).map(style).chain([None]).collect(), tail)
            }
            LIST..=0x29 => {
                let mut tail = vec![1, mode(0), 0];
                tail.extend(utf16z(&(what - LIST + 1).to_string()));
                (vec![Some((0x1F, entry_codes(false, 1, 1))), None, None], tail)
            }
            INDEX => {
                let styles = vec![Some((0x1D, entry_codes(false, 2, 2))), Some((0x1E, entry_codes(false, 2, 1))), None, None];
                (styles, vec![2, mode(0), 2, 0, 0])
            }
            // One section: bit 0 underlines the authorities, bit 1 has dot leaders, bit 4 a line between entries.
            AUTHORITIES..=0x3F => {
                let codes = [if mode(0) & 0x10 != 0 { 0xCC } else { 0 }, 0];
                let mut tail = vec![3, 3 + (mode(0) >> 1 & 1), 2 + (mode(0) & 1)];
                tail.extend(utf16z(&(what - AUTHORITIES + 1).to_string()));
                (vec![None, Some((0x20, codes.to_vec()))], tail)
            }
            _ => return false,
        };
        let mut data = (styles.len() as u16).to_le_bytes().to_vec();
        for style in styles {
            let pid = style.map_or(0, |(number, codes)| self.system_style(number, 0x02, &codes));
            data.extend_from_slice(&pid.to_le_bytes());
        }
        data.extend(tail);
        let kind = match what {
            AUTHORITIES.. => 3,
            LIST.. => 1,
            INDEX => 2,
            _ => 0,
        };
        let Some(pid) = self.packet(0x0B, 0x0B, data) else { return false };
        put_pid(out, 0xD3, 0x16, 0x80, pid, &[kind]);
        let generated = generated(rest);
        if generated {
            put_nd(out, 0xD3, 0x08, &[0, 0]);
        }
        generated
    }
}

/// Whether the text made from a definition comes before the next definition.
fn generated(mut rest: &[u8]) -> bool {
    while let Some((code, len)) = read_code(rest) {
        rest = &rest[len..];
        match code {
            Code::Byte(GENERATED_END) => return true,
            Code::Var(0xD7, 0x02, _) => return false,
            _ => {}
        }
    }
    false
}

/// The end of a generated text.
pub(super) fn generated_end(out: &mut Vec<u8>) {
    put_nd(out, 0xD3, 0x09, &[0, 0]);
}
