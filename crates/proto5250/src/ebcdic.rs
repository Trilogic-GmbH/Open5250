//! EBCDIC encode/decode for CCSID 273 and CCSID 37.

use crate::cp273_table;
use crate::cp37_table;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CodePage {
    /// Germany/Austria.
    #[default]
    Cp273,
    /// USA / common on PUB400.
    Cp37,
}

impl CodePage {
    pub fn from_ccsid(n: u16) -> Option<Self> {
        match n {
            273 => Some(Self::Cp273),
            37 => Some(Self::Cp37),
            _ => None,
        }
    }

    pub fn ccsid(self) -> u16 {
        match self {
            Self::Cp273 => 273,
            Self::Cp37 => 37,
        }
    }

    fn to_unicode(self, b: u8) -> char {
        match self {
            Self::Cp273 => cp273_table::EBCDIC_TO_UNICODE[b as usize],
            Self::Cp37 => cp37_table::EBCDIC_TO_UNICODE[b as usize],
        }
    }

    /// Map a presentation-space byte to a glyph suitable for a 5250 display.
    ///
    /// Hosts commonly fill empty cells with EBCDIC null (`0x00`). The codec
    /// maps that to U+0000, which fonts render as tofu (□). Treat null and
    /// other non-printable controls as blanks — same as tn5250 / tn5250j.
    pub fn to_display_char(self, b: u8) -> char {
        // EBCDIC null / field pad → blank (do this before table lookup).
        if b == 0x00 {
            return ' ';
        }
        let ch = self.to_unicode(b);
        if ch.is_control() || ch == '\u{007f}' {
            return ' ';
        }
        // C1 controls (U+0080..=U+009F) also lack glyphs in terminal fonts.
        if ('\u{0080}'..='\u{009f}').contains(&ch) {
            return ' ';
        }
        ch
    }

    #[allow(clippy::wrong_self_convention)]
    fn from_unicode(self, c: char) -> Option<u8> {
        match self {
            Self::Cp273 => cp273_table::unicode_to_ebcdic(c),
            Self::Cp37 => cp37_table::unicode_to_ebcdic(c),
        }
    }
}

/// Decode EBCDIC bytes to Unicode (default CCSID 273).
pub fn decode(ebcdic: &[u8]) -> String {
    decode_cp(ebcdic, CodePage::Cp273)
}

pub fn decode_cp(ebcdic: &[u8], cp: CodePage) -> String {
    ebcdic.iter().map(|&b| cp.to_display_char(b)).collect()
}

/// Strict codec decode (keeps null/controls). Prefer [`decode_cp`] for screens.
pub fn decode_cp_raw(ebcdic: &[u8], cp: CodePage) -> String {
    ebcdic.iter().map(|&b| cp.to_unicode(b)).collect()
}

/// Encode Unicode to EBCDIC (default CCSID 273).
pub fn encode(text: &str) -> EncodeResult {
    encode_cp(text, CodePage::Cp273)
}

pub fn encode_cp(text: &str, cp: CodePage) -> EncodeResult {
    let question = cp.from_unicode('?').unwrap_or(0x6F);
    let mut out = Vec::with_capacity(text.len());
    let mut replaced = 0usize;
    for ch in text.chars() {
        match cp.from_unicode(ch) {
            Some(b) => out.push(b),
            None => {
                out.push(question);
                replaced += 1;
            }
        }
    }
    EncodeResult {
        bytes: out,
        replaced,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodeResult {
    pub bytes: Vec<u8>,
    pub replaced: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_umlauts_273() {
        let sample = "ÄÖÜäöüß";
        let enc = encode_cp(sample, CodePage::Cp273);
        assert_eq!(enc.replaced, 0);
        assert_eq!(decode_cp(&enc.bytes, CodePage::Cp273), sample);
    }

    #[test]
    fn ascii_roundtrip_both() {
        let sample = "ABCXYZ012";
        for cp in [CodePage::Cp273, CodePage::Cp37] {
            let enc = encode_cp(sample, cp);
            assert_eq!(enc.replaced, 0);
            assert_eq!(decode_cp(&enc.bytes, cp), sample);
        }
    }

    #[test]
    fn null_and_controls_display_as_space() {
        for cp in [CodePage::Cp273, CodePage::Cp37] {
            assert_eq!(cp.to_display_char(0x00), ' ');
            assert_eq!(decode_cp(&[0x00, 0x40, 0xC1], cp), "  A");
        }
    }
}
