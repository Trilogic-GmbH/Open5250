//! Builders for 5250 workstation data-stream commands (inside a record payload).

use crate::codes::{
    ATTR_WHITE, CMD_CLEAR_UNIT, CMD_READ_MDT_FIELDS, CMD_WRITE_TO_DISPLAY, ESC, ORDER_IC,
    ORDER_SBA, ORDER_SF, WTD_CC1_RESET_ALL_MDT, WTD_CC2_UNLOCK,
};
use crate::ebcdic;

/// Accumulate ESC-prefixed commands for one outbound record payload.
#[derive(Debug, Default, Clone)]
pub struct DataStream {
    bytes: Vec<u8>,
}

impl DataStream {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear_unit(mut self) -> Self {
        self.bytes.extend_from_slice(&[ESC, CMD_CLEAR_UNIT]);
        self
    }

    /// Write To Display with CC1/CC2, then orders/data appended via other helpers.
    pub fn write_to_display(mut self, cc1: u8, cc2: u8) -> Self {
        self.bytes
            .extend_from_slice(&[ESC, CMD_WRITE_TO_DISPLAY, cc1, cc2]);
        self
    }

    pub fn sba(mut self, row: u8, col: u8) -> Self {
        self.bytes.extend_from_slice(&[ORDER_SBA, row, col]);
        self
    }

    pub fn insert_cursor(mut self, row: u8, col: u8) -> Self {
        self.bytes.extend_from_slice(&[ORDER_IC, row, col]);
        self
    }

    pub fn attribute(mut self, attr: u8) -> Self {
        self.bytes.push(attr);
        self
    }

    /// Start of Field (SF): FFW (2), screen attribute, field length (2, big-endian).
    ///
    /// Call [`Self::sba`] first so the current buffer address is the **leading
    /// attribute** position. Field content begins at the next column
    /// (SA21-9247: start-of-field address = attribute address + 1).
    pub fn start_of_field(mut self, ffw: [u8; 2], attr: u8, length: u16) -> Self {
        self.bytes.push(ORDER_SF);
        self.bytes.extend_from_slice(&ffw);
        self.bytes.push(attr);
        self.bytes.extend_from_slice(&length.to_be_bytes());
        self
    }

    /// Append EBCDIC text (CCSID 273). Unmappable chars become `?`.
    pub fn text(mut self, text: &str) -> Self {
        let enc = ebcdic::encode(text);
        if enc.replaced > 0 {
            tracing::warn!(
                replaced = enc.replaced,
                "characters replaced with '?' during EBCDIC encode"
            );
        }
        self.bytes.extend_from_slice(&enc.bytes);
        self
    }

    /// Write field contents padded/truncated to `length` with EBCDIC nulls.
    pub fn field_value(mut self, text: &str, length: usize) -> Self {
        let enc = ebcdic::encode(text);
        if enc.replaced > 0 {
            tracing::warn!(
                replaced = enc.replaced,
                "characters replaced with '?' during EBCDIC encode"
            );
        }
        let mut bytes = enc.bytes;
        if bytes.len() > length {
            bytes.truncate(length);
        } else {
            bytes.resize(length, 0x00);
        }
        self.bytes.extend_from_slice(&bytes);
        self
    }

    pub fn read_mdt_fields(mut self, cc1: u8, cc2: u8) -> Self {
        self.bytes
            .extend_from_slice(&[ESC, CMD_READ_MDT_FIELDS, cc1, cc2]);
        self
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
}

/// Example screen: cleared unit with white heading `OPEN5250`.
///
/// Layout notes (SA21-9247):
/// - An attribute byte occupies one screen position; text begins at the next column.
/// - CC1 `0x60` resets MDT flags; CC2 `0x08` unlocks the keyboard.
/// - `Read MDT Fields` invites the workstation after the write (Put/Get style).
pub fn build_example_heading() -> Vec<u8> {
    DataStream::new()
        .clear_unit()
        .write_to_display(WTD_CC1_RESET_ALL_MDT, WTD_CC2_UNLOCK)
        .sba(1, 2)
        .attribute(ATTR_WHITE)
        .text("OPEN5250")
        .insert_cursor(1, 3)
        .read_mdt_fields(0x00, 0x00)
        .into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codes::{ATTR_WHITE, CMD_CLEAR_UNIT, CMD_WRITE_TO_DISPLAY, ESC, ORDER_SBA};
    use crate::ebcdic;

    #[test]
    fn heading_starts_with_clear_and_wtd() {
        let bytes = build_example_heading();
        assert_eq!(&bytes[..2], &[ESC, CMD_CLEAR_UNIT]);
        assert_eq!(&bytes[2..6], &[ESC, CMD_WRITE_TO_DISPLAY, 0x60, 0x08]);
        assert_eq!(&bytes[6..9], &[ORDER_SBA, 1, 2]);
        assert_eq!(bytes[9], ATTR_WHITE);
        let text = ebcdic::encode("OPEN5250").bytes;
        assert_eq!(&bytes[10..10 + text.len()], text.as_slice());
    }
}
