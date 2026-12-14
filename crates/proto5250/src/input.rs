//! Parse inbound Read-MDT / AID responses from the workstation.

use crate::codes::{
    AID_CLEAR, AID_ENTER, AID_F1, AID_F12, AID_F3, AID_F4, AID_F5, AID_F6, AID_F7, AID_F9,
    AID_HELP, AID_PRINT, AID_ROLL_DOWN, AID_ROLL_UP, ORDER_SBA,
};
use crate::ebcdic;
use thiserror::Error;

/// One modified field returned by the client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldData {
    pub row: u8,
    pub col: u8,
    pub raw: Vec<u8>,
    /// Decoded text with leading/trailing EBCDIC spaces and nulls removed.
    pub text: String,
}

/// Workstation response after an AID key (Enter, Fx, …).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AidResponse {
    pub cursor_row: u8,
    pub cursor_col: u8,
    pub aid: u8,
    pub fields: Vec<FieldData>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum InputError {
    #[error("AID payload too short ({0} bytes)")]
    TooShort(usize),
}

impl AidResponse {
    /// Human-readable AID name for logs.
    pub fn aid_name(&self) -> &'static str {
        aid_name(self.aid)
    }
}

pub fn aid_name(aid: u8) -> &'static str {
    match aid {
        AID_ENTER => "Enter",
        AID_F1 => "F1",
        0x32 => "F2",
        AID_F3 => "F3",
        AID_F4 => "F4",
        AID_F5 => "F5",
        AID_F6 => "F6",
        AID_F7 => "F7",
        0x38 => "F8",
        AID_F9 => "F9",
        0x3A => "F10",
        0x3B => "F11",
        AID_F12 => "F12",
        AID_HELP => "Help",
        AID_ROLL_DOWN => "RollDown",
        AID_ROLL_UP => "RollUp",
        AID_PRINT => "Print",
        AID_CLEAR => "Clear",
        _ => "Unknown",
    }
}

/// Parse the payload of an inbound GDS record (after the 10-byte header).
///
/// Layout (SA21-9247 Read MDT Fields response):
/// `row`, `col`, `AID`, then zero or more `SBA row col <field-bytes>`.
pub fn parse_aid_response(payload: &[u8]) -> Result<AidResponse, InputError> {
    if payload.len() < 3 {
        return Err(InputError::TooShort(payload.len()));
    }
    let cursor_row = payload[0];
    let cursor_col = payload[1];
    let aid = payload[2];
    let fields = parse_field_segments(&payload[3..]);
    Ok(AidResponse {
        cursor_row,
        cursor_col,
        aid,
        fields,
    })
}

fn parse_field_segments(mut buf: &[u8]) -> Vec<FieldData> {
    let mut fields = Vec::new();
    while !buf.is_empty() {
        if buf[0] != ORDER_SBA {
            // Skip unknown leading bytes rather than failing the whole parse.
            buf = &buf[1..];
            continue;
        }
        if buf.len() < 3 {
            break;
        }
        let row = buf[1];
        let col = buf[2];
        buf = &buf[3..];
        let next = buf
            .iter()
            .position(|&b| b == ORDER_SBA)
            .unwrap_or(buf.len());
        let raw = buf[..next].to_vec();
        buf = &buf[next..];
        let text = trim_field(&ebcdic::decode(&raw));
        fields.push(FieldData {
            row,
            col,
            raw,
            text,
        });
    }
    fields
}

/// Strip leading/trailing Unicode spaces that came from EBCDIC space/null.
fn trim_field(s: &str) -> String {
    s.trim_matches(|c: char| c == '\0' || c.is_whitespace())
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ebcdic;

    #[test]
    fn parse_enter_with_two_fields() {
        let mut payload = vec![3, 27, AID_ENTER];
        payload.extend_from_slice(&[ORDER_SBA, 3, 27]);
        payload.extend(ebcdic::encode("4711").bytes);
        payload.extend_from_slice(&[ORDER_SBA, 4, 27]);
        payload.extend(ebcdic::encode("10").bytes);

        let resp = parse_aid_response(&payload).unwrap();
        assert_eq!(resp.aid_name(), "Enter");
        assert_eq!(resp.cursor_row, 3);
        assert_eq!(resp.fields.len(), 2);
        assert_eq!(resp.fields[0].text, "4711");
        assert_eq!(resp.fields[1].text, "10");
    }

    #[test]
    fn trims_spaces_and_nulls() {
        let mut raw = vec![0x00];
        raw.extend(ebcdic::encode("  AB  ").bytes);
        raw.push(0x00);
        let mut payload = vec![1, 1, AID_ENTER, ORDER_SBA, 5, 27];
        payload.extend(raw);
        let resp = parse_aid_response(&payload).unwrap();
        assert_eq!(resp.fields[0].text, "AB");
    }

    #[test]
    fn too_short() {
        assert_eq!(parse_aid_response(&[1, 2]), Err(InputError::TooShort(2)));
    }
}
