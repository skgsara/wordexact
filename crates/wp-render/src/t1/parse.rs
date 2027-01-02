//! Reading a Type 1 font program: encoding, the Private dictionary, subroutines and charstrings.
//!
//! Only what the rasterizer needs is read. PostScript in the font is not executed: values are
//! taken as literal numbers and arrays after their keys (note 29, section 2.2).

use std::collections::BTreeMap;

use super::eexec::{decrypt_charstring, decrypt_eexec, split_font_file};
use super::fixed::{parse_decimal, Fx};

/// The values of the Private dictionary that steer hinting. Lengths are font units as fixed point.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Private {
    pub blue_values: Vec<Fx>,
    pub other_blues: Vec<Fx>,
    pub family_blues: Vec<Fx>,
    pub family_other_blues: Vec<Fx>,
    /// As a fraction with 16 bits; `None` when the font does not give it.
    pub blue_scale: Option<Fx>,
    pub blue_shift: Option<Fx>,
    pub blue_fuzz: Option<Fx>,
    pub std_hw: Option<Fx>,
    pub std_vw: Option<Fx>,
    pub stem_snap_h: Vec<Fx>,
    pub stem_snap_v: Vec<Fx>,
    pub stroke_width: Option<Fx>,
    pub force_bold: bool,
    pub language_group: i32,
    pub len_iv: i32,
}

/// A parsed Type 1 font.
#[derive(Debug, Clone, Default)]
pub struct Font {
    pub font_name: String,
    /// Glyph name by character code, from the font's own `Encoding`.
    pub encoding: Vec<Option<String>>,
    pub private: Private,
    /// Decrypted subroutines by number.
    pub subrs: Vec<Vec<u8>>,
    /// Decrypted charstrings by glyph name.
    pub charstrings: BTreeMap<String, Vec<u8>>,
}

struct Scanner<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Scanner<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn skip_space(&mut self) {
        while let Some(&b) = self.data.get(self.pos) {
            if b == b'%' {
                while self.data.get(self.pos).is_some_and(|&c| c != b'\n' && c != b'\r') {
                    self.pos += 1;
                }
            } else if b.is_ascii_whitespace() || b == 0 {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    /// The next token: a name with its slash, a delimiter, or a run of other characters.
    fn token(&mut self) -> Option<&'a [u8]> {
        self.skip_space();
        let start = self.pos;
        let first = *self.data.get(start)?;
        self.pos += 1;
        match first {
            b'[' | b']' | b'{' | b'}' => {}
            b'(' => {
                let mut depth = 1;
                while depth > 0 {
                    match self.data.get(self.pos) {
                        Some(b'\\') => self.pos += 1,
                        Some(b'(') => depth += 1,
                        Some(b')') => depth -= 1,
                        None => break,
                        _ => {}
                    }
                    self.pos += 1;
                }
            }
            _ => {
                while let Some(&b) = self.data.get(self.pos) {
                    if b.is_ascii_whitespace() || matches!(b, b'[' | b']' | b'{' | b'}' | b'(' | b'/' | b'%' | 0) {
                        break;
                    }
                    self.pos += 1;
                }
            }
        }
        Some(&self.data[start..self.pos.min(self.data.len())])
    }

    fn peek(&mut self) -> Option<&'a [u8]> {
        let save = self.pos;
        let t = self.token();
        self.pos = save;
        t
    }

    fn number(&mut self) -> Option<Fx> {
        let save = self.pos;
        let n = self.token().and_then(|t| std::str::from_utf8(t).ok()).and_then(parse_decimal);
        if n.is_none() {
            self.pos = save;
        }
        n
    }

    fn integer(&mut self) -> Option<i32> {
        let save = self.pos;
        let n = self
            .token()
            .and_then(|t| std::str::from_utf8(t).ok())
            .and_then(|t| t.parse::<i32>().ok());
        if n.is_none() {
            self.pos = save;
        }
        n
    }

    /// A value given as a number or as the single number of an array (`[50]`).
    fn number_or_array(&mut self) -> Option<Fx> {
        match self.peek()? {
            b"[" | b"{" => self.array().first().copied(),
            _ => self.number(),
        }
    }

    /// The first literal array after a key; anything else leaves the position alone.
    fn array(&mut self) -> Vec<Fx> {
        let save = self.pos;
        match self.token() {
            Some(b"[") | Some(b"{") => {}
            _ => {
                self.pos = save;
                return Vec::new();
            }
        }
        let mut out = Vec::new();
        while let Some(t) = self.token() {
            if t == b"]" || t == b"}" {
                break;
            }
            match std::str::from_utf8(t).ok().and_then(parse_decimal) {
                Some(v) => out.push(v),
                None => break,
            }
        }
        out
    }

    /// `len` bytes of binary data after the token that announces them (`RD`, `-|`) and one space.
    fn binary(&mut self, len: usize) -> Option<&'a [u8]> {
        self.token()?;
        let start = self.pos.checked_add(1)?;
        let end = start.checked_add(len)?;
        let bytes = self.data.get(start..end)?;
        self.pos = end;
        Some(bytes)
    }
}

fn name_of(token: &[u8]) -> Option<String> {
    let t = token.strip_prefix(b"/")?;
    Some(String::from_utf8_lossy(t).into_owned())
}

impl Font {
    /// Parse a `.pfb` or `.pfa` file. `None` when it is not a readable Type 1 font.
    pub fn parse(data: &[u8]) -> Option<Font> {
        let (clear, cipher) = split_font_file(data)?;
        let private_text = decrypt_eexec(&cipher);
        let mut font = Font { encoding: vec![None; 256], ..Font::default() };
        font.private.len_iv = 4;
        font.read_clear(&clear);
        font.read_private(&private_text)?;
        (!font.charstrings.is_empty()).then_some(font)
    }

    fn read_clear(&mut self, clear: &[u8]) {
        let mut s = Scanner::new(clear);
        while let Some(t) = s.token() {
            match t {
                b"/FontName" => {
                    if let Some(n) = s.token().and_then(name_of) {
                        self.font_name = n;
                    }
                }
                b"/Encoding" => {
                    if s.peek() == Some(b"StandardEncoding") {
                        for (code, name) in STANDARD_ENCODING.iter() {
                            self.encoding[*code as usize] = Some((*name).to_string());
                        }
                        continue;
                    }
                    // `dup <code> /<name> put` until `def`.
                    while let Some(t) = s.token() {
                        if t == b"def" || t == b"readonly" {
                            break;
                        }
                        if t == b"dup" {
                            let code = s.integer();
                            let name = s.peek().and_then(name_of);
                            if let (Some(code @ 0..=255), Some(name)) = (code, name) {
                                s.token();
                                self.encoding[code as usize] = Some(name);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn read_private(&mut self, text: &[u8]) -> Option<()> {
        let mut s = Scanner::new(text);
        let mut raw_subrs: Vec<(usize, &[u8])> = Vec::new();
        let mut raw_chars: Vec<(String, &[u8])> = Vec::new();
        while let Some(t) = s.token() {
            let p = &mut self.private;
            match t {
                b"/BlueValues" => p.blue_values = s.array(),
                b"/OtherBlues" => p.other_blues = s.array(),
                b"/FamilyBlues" => p.family_blues = s.array(),
                b"/FamilyOtherBlues" => p.family_other_blues = s.array(),
                b"/BlueScale" => p.blue_scale = s.number(),
                b"/BlueShift" => p.blue_shift = s.number(),
                b"/BlueFuzz" => p.blue_fuzz = s.number(),
                b"/StdHW" => p.std_hw = s.number_or_array(),
                b"/StdVW" => p.std_vw = s.number_or_array(),
                b"/StemSnapH" => p.stem_snap_h = s.array(),
                b"/StemSnapV" => p.stem_snap_v = s.array(),
                b"/StrokeWidth" => p.stroke_width = s.number(),
                b"/ForceBold" => p.force_bold = s.peek() == Some(b"true"),
                b"/LanguageGroup" => p.language_group = s.integer().unwrap_or(0),
                b"/lenIV" => p.len_iv = s.integer().unwrap_or(4),
                b"/Subrs" => {
                    let count = s.integer().unwrap_or(0).max(0) as usize;
                    // `dup <n> <len> RD <bytes> NP`, in any order of n.
                    loop {
                        let save = s.pos;
                        match s.token() {
                            Some(b"dup") => {}
                            Some(b"/CharStrings") | None => {
                                s.pos = save;
                                break;
                            }
                            Some(t) if t.starts_with(b"/") => {
                                s.pos = save;
                                break;
                            }
                            Some(_) => continue,
                        }
                        let (Some(n), Some(len)) = (s.integer(), s.integer()) else { continue };
                        let bytes = s.binary(usize::try_from(len).ok()?)?;
                        if let Ok(n) = usize::try_from(n) {
                            if n < count.max(n + 1) && n < 65536 {
                                raw_subrs.push((n, bytes));
                            }
                        }
                    }
                }
                b"/CharStrings" => {
                    // `/<name> <len> RD <bytes> ND` until `end`.
                    while let Some(t) = s.token() {
                        if t == b"end" {
                            break;
                        }
                        let Some(name) = name_of(t) else { continue };
                        let Some(len) = s.integer() else { continue };
                        let bytes = s.binary(usize::try_from(len).ok()?)?;
                        raw_chars.push((name, bytes));
                    }
                }
                _ => {}
            }
        }
        let len_iv = self.private.len_iv;
        let size = raw_subrs.iter().map(|(n, _)| n + 1).max().unwrap_or(0);
        self.subrs = vec![Vec::new(); size];
        for (n, bytes) in raw_subrs {
            self.subrs[n] = decrypt_charstring(bytes, len_iv);
        }
        for (name, bytes) in raw_chars {
            self.charstrings.entry(name).or_insert_with(|| decrypt_charstring(bytes, len_iv));
        }
        Some(())
    }

    /// Glyph name for a code of Adobe's StandardEncoding (used by accented letters, `seac`).
    pub fn standard_name(code: u8) -> Option<&'static str> {
        STANDARD_ENCODING.iter().find(|(c, _)| *c == code).map(|(_, n)| *n)
    }
}

/// Glyph name of a character code as WP 8.1 prints Latin text: for ASCII these are the names
/// of Adobe's StandardEncoding, so 39 and 96 are the curved quotes (measured on WP's print
/// output: `quoteright` and `quoteleft` match, `quotesingle` and `grave` do not).
pub fn wp_latin_glyph_name(code: u8) -> Option<&'static str> {
    match code {
        32..=126 => Font::standard_name(code),
        _ => None,
    }
}

/// Adobe StandardEncoding: code and glyph name.
pub const STANDARD_ENCODING: &[(u8, &str)] = &[
    (32, "space"), (33, "exclam"), (34, "quotedbl"), (35, "numbersign"), (36, "dollar"),
    (37, "percent"), (38, "ampersand"), (39, "quoteright"), (40, "parenleft"), (41, "parenright"),
    (42, "asterisk"), (43, "plus"), (44, "comma"), (45, "hyphen"), (46, "period"), (47, "slash"),
    (48, "zero"), (49, "one"), (50, "two"), (51, "three"), (52, "four"), (53, "five"), (54, "six"),
    (55, "seven"), (56, "eight"), (57, "nine"), (58, "colon"), (59, "semicolon"), (60, "less"),
    (61, "equal"), (62, "greater"), (63, "question"), (64, "at"), (65, "A"), (66, "B"), (67, "C"),
    (68, "D"), (69, "E"), (70, "F"), (71, "G"), (72, "H"), (73, "I"), (74, "J"), (75, "K"),
    (76, "L"), (77, "M"), (78, "N"), (79, "O"), (80, "P"), (81, "Q"), (82, "R"), (83, "S"),
    (84, "T"), (85, "U"), (86, "V"), (87, "W"), (88, "X"), (89, "Y"), (90, "Z"),
    (91, "bracketleft"), (92, "backslash"), (93, "bracketright"), (94, "asciicircum"),
    (95, "underscore"), (96, "quoteleft"), (97, "a"), (98, "b"), (99, "c"), (100, "d"), (101, "e"),
    (102, "f"), (103, "g"), (104, "h"), (105, "i"), (106, "j"), (107, "k"), (108, "l"), (109, "m"),
    (110, "n"), (111, "o"), (112, "p"), (113, "q"), (114, "r"), (115, "s"), (116, "t"), (117, "u"),
    (118, "v"), (119, "w"), (120, "x"), (121, "y"), (122, "z"), (123, "braceleft"), (124, "bar"),
    (125, "braceright"), (126, "asciitilde"), (161, "exclamdown"), (162, "cent"),
    (163, "sterling"), (164, "fraction"), (165, "yen"), (166, "florin"), (167, "section"),
    (168, "currency"), (169, "quotesingle"), (170, "quotedblleft"), (171, "guillemotleft"),
    (172, "guilsinglleft"), (173, "guilsinglright"), (174, "fi"), (175, "fl"), (177, "endash"),
    (178, "dagger"), (179, "daggerdbl"), (180, "periodcentered"), (182, "paragraph"),
    (183, "bullet"), (184, "quotesinglbase"), (185, "quotedblbase"), (186, "quotedblright"),
    (187, "guillemotright"), (188, "ellipsis"), (189, "perthousand"), (191, "questiondown"),
    (193, "grave"), (194, "acute"), (195, "circumflex"), (196, "tilde"), (197, "macron"),
    (198, "breve"), (199, "dotaccent"), (200, "dieresis"), (202, "ring"), (203, "cedilla"),
    (205, "hungarumlaut"), (206, "ogonek"), (207, "caron"), (208, "emdash"), (225, "AE"),
    (227, "ordfeminine"), (232, "Lslash"), (233, "Oslash"), (234, "OE"), (235, "ordmasculine"),
    (241, "ae"), (245, "dotlessi"), (248, "lslash"), (249, "oslash"), (250, "oe"),
    (251, "germandbls"),
];
