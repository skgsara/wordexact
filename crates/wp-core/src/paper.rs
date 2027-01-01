//! Paper definitions: the names, sizes and kinds WP 8.1 offers in its Paper Size dialog, and the code
//! `D1 11` it writes for one of them (docs/re/42-menu-gate.md).

use crate::codes::RawVariableFunction;

/// One entry of the Paper Size dialog. Width and height are those of the page as it is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paper {
    pub name: String,
    pub width_wpu: i32,
    pub height_wpu: i32,
    pub envelope: bool,
}

const MINIMUM: i32 = 1200;
const MAXIMUM: i32 = 0xFFFF;
/// The name has 36 places in the code.
const NAME_LENGTH: usize = 35;

impl Paper {
    pub fn new(name: &str, width_wpu: i32, height_wpu: i32, envelope: bool) -> Self {
        Self {
            name: name.chars().filter(|c| !matches!(c, ';' | '\n')).take(NAME_LENGTH).collect(),
            width_wpu: width_wpu.clamp(MINIMUM, MAXIMUM),
            height_wpu: height_wpu.clamp(MINIMUM, MAXIMUM),
            envelope,
        }
    }

    /// The definitions of WP's default printer, in its order.
    pub fn standard() -> Vec<Self> {
        let mut out = Vec::new();
        let mut both = |name: &str, w: i32, h: i32| {
            out.push(Self::new(&format!("{name} (Landscape)"), h, w, false));
            out.push(Self::new(&format!("{name} (Portrait)"), w, h, false));
        };
        both("A4", 9921, 14031);
        both("Carta", 10200, 13200);
        both("Executive", 8700, 12600);
        both("Legal", 10200, 16800);
        both("Letter", 10200, 13200);
        let envelopes = [("C5", 10819, 7654), ("COM 10", 11400, 4950), ("DL", 10394, 5197), ("Monarch", 9000, 4650)];
        let envelopes = envelopes.map(|(name, w, h)| Self::new(&format!("Envelope ({name})"), w, h, true));
        out.splice(4..4, envelopes);
        out
    }

    /// One line for the preferences.
    pub fn to_line(&self) -> String {
        format!("{};{};{};{}", self.name, self.width_wpu, self.height_wpu, u8::from(self.envelope))
    }

    pub fn from_line(line: &str) -> Option<Self> {
        let mut parts = line.split(';');
        let name = parts.next()?.trim();
        let (w, h) = (parts.next()?.trim().parse().ok()?, parts.next()?.trim().parse().ok()?);
        (!name.is_empty()).then(|| Self::new(name, w, h, parts.next().map(str::trim) == Some("1")))
    }

    pub fn is_landscape(&self) -> bool {
        self.width_wpu > self.height_wpu
    }

    /// The code for this paper; `old` is the width and height in force before it.
    pub fn code(&self, old: (i32, i32)) -> RawVariableFunction {
        let size = |w: i32, h: i32| {
            let ([a, b], [c, d]) = ((h as u16).to_le_bytes(), (w as u16).to_le_bytes());
            [a, b, c, d]
        };
        let place = size(self.width_wpu, self.height_wpu);
        let before = size(old.0.clamp(MINIMUM, MAXIMUM), old.1.clamp(MINIMUM, MAXIMUM));
        // Kind (1 standard, 5 envelope), orientation, length of the name in bytes, the name.
        let units: Vec<u16> = self.name.encode_utf16().take(NAME_LENGTH).collect();
        let mut named = vec![if self.envelope { 5 } else { 1 }, u8::from(self.is_landscape()), (units.len() * 2) as u8];
        named.extend(units.iter().flat_map(|u| u.to_le_bytes()));
        // Bytes 1 and 2 are a number WP makes from the definition; it has no effect when it differs.
        let sum = named.iter().chain(&place).fold(0u16, |s, b| s.rotate_left(3) ^ u16::from(*b));
        let mut nd = vec![0u8; 82];
        nd[1..3].copy_from_slice(&sum.to_le_bytes());
        nd[3..7].copy_from_slice(&place);
        nd[7..7 + named.len()].copy_from_slice(&named);
        let mut del = vec![0u8; 248];
        del[3..7].copy_from_slice(&before);
        del[7] = 1;
        del[84..88].copy_from_slice(&place);
        del[88..88 + named.len()].copy_from_slice(&named);
        del[163] = 0xFF;
        del[165..169].copy_from_slice(&before);
        del[169] = 1;
        let mut body = vec![0x00];
        body.extend((nd.len() as u16).to_le_bytes());
        body.extend(nd);
        body.extend(del);
        RawVariableFunction::new(0xD1, 0x11, body)
    }

    /// The name of the definition in a code, if it has one.
    pub fn name_in(code: &RawVariableFunction) -> Option<String> {
        code.paper_size_wpu()?;
        let (nd, _) = code.non_deletable_and_deletable()?;
        let length = usize::from(*nd.get(9)?);
        let units: Vec<u16> = nd.get(10..10 + length)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16(&units).ok().filter(|n| !n.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bytes read from a file WP 8.1 saved after Letter (Landscape) was chosen on a Letter page.
    #[test]
    fn the_code_is_laid_out_as_wps() {
        let paper = Paper::standard().into_iter().find(|p| p.name == "Letter (Landscape)").unwrap();
        let code = paper.code((10200, 13200));
        assert_eq!(code.paper_size_wpu(), Some((13200, 10200)));
        let (nd, del) = code.non_deletable_and_deletable().unwrap();
        assert_eq!((nd.len(), del.len()), (82, 248));
        assert_eq!(nd[3..14], [0xD8, 0x27, 0x90, 0x33, 1, 1, 0x24, b'L', 0, b'e', 0]);
        assert_eq!(del[..8], [0, 0, 0, 0x90, 0x33, 0xD8, 0x27, 1]);
        assert_eq!(del[84..93], [0xD8, 0x27, 0x90, 0x33, 1, 1, 0x24, b'L', 0]);
        assert_eq!(del[163..170], [0xFF, 0, 0x90, 0x33, 0xD8, 0x27, 1]);
        assert_eq!(Paper::name_in(&code).as_deref(), Some("Letter (Landscape)"));
    }

    #[test]
    fn a_line_of_the_preferences_gives_the_paper_back() {
        for paper in Paper::standard() {
            assert_eq!(Paper::from_line(&paper.to_line()), Some(paper));
        }
        assert_eq!(Paper::from_line("nothing"), None);
        assert_eq!(Paper::from_line("Card;6000;99999999;0").unwrap().height_wpu, 0xFFFF);
    }
}
