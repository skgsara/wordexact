//! Graphics boxes and lines of WP 5.x (`0xDA`) and their options (`0xD2 0x05..=0x09`), written the
//! way WP 8.1's converter writes them. The tables were made by changing one field at a time and
//! converting the file with it; see `docs/re/23-native-graphics.md`.

use super::{put_token, word, Format, Stream, Translator};
use crate::codes::Token;
use crate::native_graphics::*;

/// Fixed part of a box body; the caption and the text follow.
const BOX_LEN: usize = 117;
/// Options of one kind of box, stored twice: before and after the change.
const OPTIONS_LEN: usize = 62;

/// Border, fill and spacing of one kind of box.
#[derive(Clone)]
pub(super) struct BoxOptions {
    caption_flags: u8,
    border: Border,
    fill: Option<[u8; 3]>,
}

const STYLES: [i16; 5] = [STYLE_FIGURE, STYLE_TABLE, STYLE_TEXT, STYLE_USER, STYLE_EQUATION];

/// What WP 5.x starts with: figure, table, text, user and equation boxes.
pub(super) fn default_options() -> [BoxOptions; 5] {
    let half = |head: [u8; 4], outside: u16, inside: u16| {
        let mut b = vec![head[0], head[1], head[2], head[3], 0, 0];
        b.extend([[outside; 4], [inside; 4]].concat().into_iter().flat_map(u16::to_le_bytes));
        BoxOptions::read(&b)
    };
    let mut equation = half([0x01, 0, 0, 0], 100, 100);
    equation.caption_flags = 0x65;
    [
        half([0x01, 0, 0x11, 0x11], 200, 0),
        half([0x11, 0, 0x55, 0], 200, 200),
        half([0x01, 10, 0x55, 0], 200, 200),
        half([0x01, 0, 0, 0], 200, 0),
        equation,
    ]
}

impl BoxOptions {
    /// Caption place, shade in percent, border lines (a nibble each for top, bottom, left and
    /// right), a word,
    /// then the space outside and inside.
    fn read(b: &[u8]) -> Self {
        let at = |i: usize| b.get(i).copied().unwrap_or(0);
        let spaces = |from: usize| [0, 2, 4, 6].map(|i| word(b, from + i).unwrap_or(0));
        // None, single, double, dashed, dotted, thick, extra thick.
        let line = |kind: u8| match kind {
            0 => None,
            5 | 6 => {
                let mut style = LineStyle::system(0);
                style.lines[0].width = if kind == 5 { 75 } else { 150 };
                Some(style)
            }
            _ => Some(LineStyle::system([0, 0, -1, -2, -3].get(usize::from(kind)).copied().unwrap_or(0))),
        };
        let (tb, lr) = (at(2), at(3));
        let edges = [line(lr >> 4), line(lr & 15), line(tb >> 4), line(tb & 15)];
        // Below, above, and inside the border at the bottom and the top.
        let caption_flags = [0x63, 0x62, 0x67, 0x66][usize::from(at(0) >> 4 & 3)];
        Self {
            caption_flags,
            border: Border { edges, inside: spaces(14), outside: spaces(6), exact_spacing: true, ..Border::default() },
            fill: (at(1) > 0).then(|| tint([0; 3], at(1).min(100))),
        }
    }
}

/// The pictures of packet 8: a count, the sizes, then the WPG 1.0 records of each.
pub(super) fn pictures(file: &[u8], at: usize) -> Vec<&[u8]> {
    let file = file.get(at..).unwrap_or(&[]);
    let count = usize::from(word(file, 0).unwrap_or(0));
    let mut data = 2 + count * 4;
    let mut out = Vec::new();
    for k in 0..count {
        let size_at = 2 + k * 4;
        let Some((lo, hi)) = word(file, size_at).zip(word(file, size_at + 2)) else { break };
        let end = usize::try_from(u32::from(lo) | u32::from(hi) << 16).ok().and_then(|n| data.checked_add(n));
        let Some((end, picture)) = end.and_then(|e| Some((e, file.get(data..e)?))) else { break };
        out.push(picture);
        data = end;
    }
    out
}

impl Translator<'_> {
    pub(super) fn box_options(&mut self, sub: u8, body: &[u8]) {
        let slot = self.box_options.get_mut(usize::from(sub).wrapping_sub(5));
        if let Some((slot, new)) = slot.zip(body.len().checked_sub(OPTIONS_LEN).and_then(|at| body.get(at..))) {
            *slot = BoxOptions::read(new);
        }
    }

    pub(super) fn graphics(&mut self, sub: u8, body: &[u8], st: &Stream, out: &mut Vec<u8>) {
        match sub {
            0..=4 if body.len() >= BOX_LEN => self.graphics_box(sub, body, &st.format, out),
            5 | 6 => self.graphics_line(sub == 6, body, out),
            _ => {}
        }
    }

    fn graphics_line(&mut self, vertical: bool, b: &[u8], out: &mut Vec<u8>) {
        let (Some(&v), Some(&h)) = (b.get(2), b.get(3)) else { return };
        let field = |at: usize| word(b, at).unwrap_or(0);
        let mut l = if vertical { LineSpec::vertical() } else { LineSpec::horizontal() };
        let v = usize::from(v >> 2 & 7);
        if vertical {
            (l.thickness, l.length) = (field(4), field(6));
            l.h_flags = [1, 5, 2, 0][usize::from(h & 3)];
            l.v_flags = [0x0D, 1, 9, 5, 0, 0, 0, 0][v];
            l.space[0] = 150;
        } else {
            (l.length, l.thickness) = (field(4), field(6));
            l.h_flags = [1, 5, 9, 0x0D, 0, 1, 1, 1][usize::from(h & 7)];
            l.v_flags = if v == 0 { 2 } else { 0 };
        }
        (l.h_offset, l.v_offset) = (field(8) as i16, field(10) as i16);
        (l.rgb, l.style_color) = (tint([0; 3], b.get(32).map_or(100, |&s| s.min(100))), false);
        if self.prefix.packets.len() < super::MAX_PACKETS {
            put_token(out, l.write(&mut self.prefix));
        }
    }

    fn graphics_box(&mut self, sub: u8, b: &[u8], at: &Format, out: &mut Vec<u8>) {
        if self.prefix.packets.len() + 8 > super::MAX_PACKETS {
            return;
        }
        let field = |at: usize| word(b, at).unwrap_or(0);
        let signed = |at: usize| field(at) as i16;
        let options = &self.box_options[usize::from(sub)];
        let mut s = BoxSpec::system(STYLES[usize::from(sub)]);
        (s.fill, s.caption_flags) = (options.fill, options.caption_flags);
        s.border = Some(options.border.clone());
        for edge in s.border.iter_mut().flat_map(|border| border.edges.iter_mut().flatten()) {
            // The widths of the document at the box: a single, a thick or an extra thick line.
            if let [line] = edge.lines.as_mut_slice() {
                match line.width {
                    16 => line.width = self.line_widths[0],
                    75 => line.width = self.line_widths[4],
                    150 => line.width = self.line_widths[5],
                    _ => {}
                }
            }
        }
        let percent = |at: usize| i32::from(field(at).clamp(1, 1000)) * 65_536 / 100;
        if field(40) > 0 && field(42) > 0 {
            s.scale = (percent(40), percent(42));
        }
        let above = options.border.outside[2] as i16;
        let usual_place = (s.h_flags, s.h_offset);

        let (place, v, h) = (b[2] & 3, usize::from(b[2] >> 2 & 7), b[3]);
        s.general = [1, 0, 2, 1][usize::from(place)];
        s.width = (h >> 4 & 1, field(4).max(1));
        // An automatic height keeps the value of the style.
        s.height = if h & 0x20 != 0 { (1, 3900) } else { (0, field(6).max(1)) };
        let (x, y) = (signed(28), signed(30));
        let side = [1, 5, 9, 0x0D][usize::from(h & 3)];
        match place {
            2 => {
                (s.h_flags, s.v_flags) = (5, [0x0D, 1, 9, 5, 0x0C, 3, 2, 7][v]);
                s.v_offset = if v == 1 { 0 } else { y };
            }
            1 => {
                (s.h_flags, s.h_offset) = if h & 8 != 0 { (0, x) } else { (side, 0) };
                s.v_flags = [0x0D, 1, 9, 5, 0, 3, 2, 7][v];
                s.v_offset = if v == 4 { y.saturating_add(above) } else { 0 };
            }
            _ => {
                (s.h_flags, s.h_offset) = (side, if h & 3 == 0 { x } else { 0 });
                (s.v_flags, s.v_offset) = (1, if y == 0 { 0 } else { y.saturating_add(above) });
            }
        }
        if (s.h_flags, s.h_offset) != usual_place {
            s.columns = [1, 1];
        }
        s.wrap = if h & 0x80 != 0 {
            6
        } else if s.h_flags & 3 == 0 && place == 1 {
            // Text goes on at the side with more room.
            let before = i32::from(x) - i32::from(at.left);
            let after = 10_200 - i32::from(at.right) - i32::from(x) - i32::from(field(4));
            if before > after.max(0) + 100 { 1 } else { 2 }
        } else {
            [2, 1, 0, 1][usize::from(h & 3)]
        };
        if place == 2 {
            s.wrap = 1;
        }

        let caption_len = usize::from(field(115)).min(b.len() - BOX_LEN);
        let (caption, text) = b[BOX_LEN..].split_at(caption_len);
        let mut picture = Vec::new();
        let mut equation = String::new();
        match b[48] {
            f if f & 0x80 != 0 => {
                if let Some(records) = self.src.pictures.get(usize::from(field(109))) {
                    picture = b"\xFFWPC\x10\0\0\0\x01\x16\x01\0\0\0\0\0".to_vec();
                    picture.extend_from_slice(records);
                }
            }
            f if f & 0x10 != 0 => {
                s.content = CONTENT_TEXT;
                s.text_pid = self.subdocument(text, at, super::Part::Box { caption: false }).unwrap_or(0);
                s.text_turns = b[46] & 3;
                if s.text_turns != 0 {
                    s.content_align = 8;
                }
            }
            f if f & 0x08 != 0 => {
                s.content = CONTENT_EQUATION;
                equation = self.equation_text(text, at);
                // The nested code says where the equation stands from left to right.
                let side = text.get(4).map_or(2, |f| f & 3);
                s.content_align = s.content_align & !3 | side;
            }
            _ => {}
        }
        if !caption.is_empty() {
            s.caption_pid = self.subdocument(caption, at, super::Part::Box { caption: true }).unwrap_or(0);
        }
        let content = if !picture.is_empty() {
            Some(NewContent::Image(&picture))
        } else if !equation.is_empty() {
            Some(NewContent::Equation(&equation))
        } else {
            None
        };
        // A picture that cannot be read leaves an empty box.
        let code = write_box(&mut self.prefix, s.clone(), content, &[], (0, 0))
            .or_else(|| write_box(&mut self.prefix, s, None, &[], (0, 0)));
        if let Some((code, _)) = code {
            put_token(out, code);
        }
    }

    /// Text of an equation: a `0xDF` code with its size, the length of the text, and the text.
    fn equation_text(&mut self, s: &[u8], at: &Format) -> String {
        let Some((super::Code::Var(0xDF, _, body), _)) = super::read_code(s) else { return String::new() };
        let len = usize::from(word(body, 6).unwrap_or(0));
        let text = body.get(8..).unwrap_or(&[]);
        let mut out = Vec::new();
        for part in text[..len.min(text.len())].split_inclusive(|&b| b == b'\n') {
            self.stream(part.trim_ascii_end(), &mut Stream::new(at, self.initial_line), &mut out);
            if part.ends_with(b"\n") {
                out.push(super::HRT);
            }
        }
        let tokens = crate::wpd::decode_document_area(&out).unwrap_or_default();
        tokens.iter().filter_map(|t| if matches!(t, Token::HardReturn) { Some('\n') } else { t.to_plain_text() }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codes::RawVariableFunction;
    use crate::wpd::{decode_document_area, WpdPrefix};

    fn var(code: u8, sub: u8, body: &[u8]) -> Vec<u8> {
        let size = (body.len() as u16 + 4).to_le_bytes();
        [&[code, sub], &size[..], body, &size[..], &[sub, code]].concat()
    }

    fn import(pictures: &[u8], area: &[u8]) -> (WpdPrefix, Vec<RawVariableFunction>) {
        let start = 36 + pictures.len();
        let mut f = vec![0xFF, b'W', b'P', b'C', start as u8, (start >> 8) as u8, 0, 0, 1, 10, 0, 1, 0, 0, 0, 0];
        f.extend([0xFB, 0xFF, 1, 0, 10, 0, 0, 0, 0, 0]);
        f.extend([8, 0]);
        f.extend((pictures.len() as u32).to_le_bytes());
        f.extend(36u32.to_le_bytes());
        f.extend(pictures);
        f.extend(area);
        let (prefix, out) = crate::wp5_import::translate(&f, start);
        let tokens = decode_document_area(&out).unwrap();
        let codes = tokens.into_iter().filter_map(|t| match t {
            Token::RawVariable(r) if is_graphics_code(&r) => Some(r),
            _ => None,
        });
        (prefix, codes.collect())
    }

    fn put(b: &mut [u8], at: usize, v: u16) {
        b[at..at + 2].copy_from_slice(&v.to_le_bytes());
    }

    /// A box of 1800 by 900 WPU with `place` (bytes 2 and 3), `kind` of content and its data.
    fn graphics_box(place: [u8; 2], kind: u8, caption: &[u8], text: &[u8]) -> Vec<u8> {
        let mut b = vec![0; BOX_LEN];
        b[2..4].copy_from_slice(&place);
        (put(&mut b, 4, 1800), put(&mut b, 6, 900));
        (put(&mut b, 28, 2400), put(&mut b, 30, 300));
        (put(&mut b, 40, 100), put(&mut b, 42, 100));
        b[48] = kind;
        put(&mut b, 115, caption.len() as u16);
        [&b, caption, text].concat()
    }

    fn text_of(prefix: &WpdPrefix, pid: u16) -> String {
        let tokens = decode_document_area(prefix.packet_by_id(pid).unwrap().subdocument_stream_bytes().unwrap());
        tokens.unwrap().iter().filter_map(Token::to_plain_text).collect()
    }

    #[test]
    fn lines() {
        let line = |v: u8, h: u8| {
            let mut b = vec![0; 109];
            (b[2], b[3], b[32]) = (v, h, 50);
            for (at, v) in [(4, 1500), (6, 20), (8, 1300), (10, 1400)] {
                put(&mut b, at, v);
            }
            b
        };
        let area = [var(0xDA, 5, &line(0, 2)), var(0xDA, 5, &line(16, 4)), var(0xDA, 6, &line(8, 1))].concat();
        let (prefix, codes) = import(&[], &area);
        let read: Vec<LineSpec> = codes.iter().map(|c| LineSpec::read(c, &prefix).unwrap()).collect();
        // Centered on the baseline; at a set place; vertical at the right margin.
        assert_eq!((read[0].h_flags, read[0].v_flags, read[0].length, read[0].thickness), (9, 2, 1500, 20));
        assert_eq!((read[1].h_flags, read[1].v_flags, read[1].h_offset, read[1].v_offset), (0, 0, 1300, 1400));
        assert_eq!((read[2].vertical, read[2].h_flags, read[2].length, read[2].thickness), (true, 5, 20, 1500));
        assert_eq!(read[0].rgb, [127; 3]);
    }

    #[test]
    fn text_box_with_caption_and_options() {
        let mut options = vec![0; 124];
        // Caption above; black at 50%; dashed at the top, nothing at the bottom, double at the right.
        options[62..66].copy_from_slice(&[0x11, 50, 0x30, 0x02]);
        put(&mut options, 62 + 6 + 4, 240);
        let boxed = graphics_box([0, 2], 0x10, b"Title", b"Inside");
        let area = [var(0xD2, 7, &options), var(0xDA, 2, &boxed)].concat();
        let (prefix, codes) = import(&[], &area);
        let b = BoxSpec::read(&codes[0], &prefix).unwrap();
        assert_eq!((b.style, codes[0].subgroup, b.content), (STYLE_TEXT, 1, CONTENT_TEXT));
        assert_eq!((text_of(&prefix, b.text_pid), text_of(&prefix, b.caption_pid)), ("Inside".into(), "Title".into()));
        assert_eq!((b.h_flags, b.v_flags, b.wrap), (9, 1, 0));
        assert_eq!((b.width, b.height, b.v_offset), ((0, 1800), (0, 900), 540));
        assert_eq!((b.fill, b.caption_flags), (Some([127; 3]), 0x62));
        let edges = b.border.unwrap().edges.map(|e| e.map(|l| (l.lines.len(), l.lines[0].dash)));
        assert_eq!(edges, [None, Some((2, 0)), Some((1, 4)), None]);
    }

    #[test]
    fn anchors() {
        let at = |place| {
            let (prefix, codes) = import(&[], &var(0xDA, 3, &graphics_box(place, 0, b"", b"")));
            let b = BoxSpec::read(&codes[0], &prefix).unwrap();
            (codes[0].subgroup, b.h_flags, b.h_offset, b.v_flags, b.v_offset, b.wrap)
        };
        // At the bottom right of the page; at a set place on it with text through the box; in the
        // text line, on the baseline.
        assert_eq!(at([1 | 3 << 2, 1]), (2, 5, 0, 5, 0, 1));
        assert_eq!(at([1 | 4 << 2, 0x88]), (2, 0, 2400, 0, 500, 6));
        assert_eq!(at([2 | 4 << 2, 0]), (0, 5, 0, 0x0C, 300, 1));
    }

    #[test]
    fn equation_and_picture() {
        let source = b"x OVER y";
        let mut inner = vec![0x12, 0, 0, 0, 0, 0, source.len() as u8, 0];
        inner.extend(source);
        let equation = graphics_box([0, 3], 8, b"", &var(0xDF, 0, &inner));
        // One picture: a start record of 1200 by 600, a black brush and a rectangle.
        let records = [
            &[0x0F, 6, 1, 0, 0xB0, 4, 0x58, 2][..],
            &[0x01, 3, 1, 4, 0],
            &[0x07, 8, 100, 0, 100, 0, 0x90, 1, 0xC8, 0],
            &[0x10, 0],
        ]
        .concat();
        let mut pictures = vec![1, 0];
        pictures.extend((records.len() as u32).to_le_bytes());
        pictures.extend(&records);
        let picture = graphics_box([0, 0], 0x80, b"", b"");
        let mut missing = picture.clone();
        put(&mut missing, 109, 7);
        let area = [var(0xDA, 4, &equation), var(0xDA, 0, &picture), var(0xDA, 0, &missing)].concat();
        let (prefix, codes) = import(&pictures, &area);
        let read: Vec<BoxSpec> = codes.iter().map(|c| BoxSpec::read(c, &prefix).unwrap()).collect();
        assert_eq!((read[0].content, read[0].h_flags), (CONTENT_EQUATION, 0x0D));
        assert_eq!(text_of(&prefix, read[0].text_pid), "x OVER y");
        assert_eq!((read[1].content, read[1].native_size), (CONTENT_IMAGE, (1200, 600)));
        // The place of a picture that is not in the file stays empty.
        assert_eq!((read[2].content, read[2].width), (0, (0, 1800)));
    }

    #[test]
    fn damaged_boxes_do_not_panic() {
        let whole = graphics_box([0, 0], 0x10, b"Title", b"Inside");
        for len in 0..whole.len() {
            import(&[9, 0, 255, 255, 255, 255], &var(0xDA, 2, &whole[..len]));
        }
        for at in 0..whole.len() {
            let mut b = whole.clone();
            b[at] = 0xFF;
            import(&[], &[var(0xD2, 7, &b), var(0xDA, 0, &b)].concat());
        }
    }
}
