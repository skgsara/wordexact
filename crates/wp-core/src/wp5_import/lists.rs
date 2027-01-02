//! Tables of contents, lists and indexes of WP 5.x: their definitions and the text made from them
//! (`docs/re/22`, read from what WP's converter writes for 25 files).

use super::*;

/// Code of WP 5.x that ends the text of a generated list.
const GENERATED_END: u8 = 0x9B;
const LIST: u8 = 0x20;
const INDEX: u8 = 0x10;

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
    /// Definition of a table of contents, list or index, whose text is in `rest` if it was generated.
    pub(super) fn list_definition(&mut self, body: &[u8], rest: &[u8], out: &mut Vec<u8>) {
        let Some((&what, modes)) = body.split_first() else { return };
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
            _ => return,
        };
        let mut data = (styles.len() as u16).to_le_bytes().to_vec();
        for style in styles {
            let pid = style.map_or(0, |(number, codes)| self.system_style(number, 0x02, &codes));
            data.extend_from_slice(&pid.to_le_bytes());
        }
        data.extend(tail);
        let kind = match what {
            LIST.. => 1,
            INDEX => 2,
            _ => 0,
        };
        let Some(pid) = self.packet(0x0B, 0x0B, data) else { return };
        put_pid(out, 0xD3, 0x16, 0x80, pid, &[kind]);
        if generated(rest) {
            put_nd(out, 0xD3, 0x08, &[0, 0]);
        }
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
