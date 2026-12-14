//! 5250 logical record framing (RFC 1205 §3).

use crate::codes::{
    EOR_CMD, IAC, OPCODE_OUTPUT_ONLY, OPCODE_PUT_GET, RECORD_TYPE_GDS, VAR_HDR_LEN,
};
use crate::telnet::escape_iacs;
use thiserror::Error;

/// A decoded 5250 GDS record (header + payload, without Telnet escaping / EOR).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub flags: u16,
    pub opcode: u8,
    pub payload: Vec<u8>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum RecordError {
    #[error("record too short for header ({0} bytes)")]
    TooShort(usize),
    #[error("logical record length {declared} disagrees with buffer {actual}")]
    LengthMismatch { declared: usize, actual: usize },
    #[error("unexpected record type {0:#06X}, expected 0x12A0")]
    BadRecordType(u16),
    #[error("unexpected variable header length {0:#04X}, expected 0x04")]
    BadVarHdrLen(u8),
}

impl Record {
    pub fn new(opcode: u8, payload: impl Into<Vec<u8>>) -> Self {
        Self {
            flags: 0,
            opcode,
            payload: payload.into(),
        }
    }

    pub fn put_get(payload: impl Into<Vec<u8>>) -> Self {
        Self::new(OPCODE_PUT_GET, payload)
    }

    pub fn output_only(payload: impl Into<Vec<u8>>) -> Self {
        Self::new(OPCODE_OUTPUT_ONLY, payload)
    }

    /// Encode the logical record (length includes the 10-byte header, excludes IAC EOR).
    pub fn encode_logical(&self) -> Vec<u8> {
        let total = 10 + self.payload.len();
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(&(total as u16).to_be_bytes());
        out.extend_from_slice(&RECORD_TYPE_GDS.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes()); // reserved
        out.push(VAR_HDR_LEN);
        out.extend_from_slice(&self.flags.to_be_bytes());
        out.push(self.opcode);
        out.extend_from_slice(&self.payload);
        debug_assert_eq!(out.len(), total);
        out
    }

    /// Encode for the wire: logical record with IAC escaping, terminated by `IAC EOR`.
    pub fn encode_wire(&self) -> Vec<u8> {
        let logical = self.encode_logical();
        let mut wire = escape_iacs(&logical);
        wire.push(IAC);
        wire.push(EOR_CMD);
        wire
    }

    /// Record type field of a logical buffer (bytes 2–3), if long enough.
    pub fn peek_type(buf: &[u8]) -> Option<u16> {
        if buf.len() < 4 {
            return None;
        }
        Some(u16::from_be_bytes([buf[2], buf[3]]))
    }

    /// Parse one logical record from an already-de-IACed buffer (no trailing EOR).
    pub fn parse(buf: &[u8]) -> Result<Self, RecordError> {
        if buf.len() < 10 {
            return Err(RecordError::TooShort(buf.len()));
        }
        let declared = u16::from_be_bytes([buf[0], buf[1]]) as usize;
        if declared != buf.len() {
            return Err(RecordError::LengthMismatch {
                declared,
                actual: buf.len(),
            });
        }
        let record_type = u16::from_be_bytes([buf[2], buf[3]]);
        if record_type != RECORD_TYPE_GDS {
            return Err(RecordError::BadRecordType(record_type));
        }
        // bytes 4-5 reserved
        let var_len = buf[6];
        if var_len != VAR_HDR_LEN {
            return Err(RecordError::BadVarHdrLen(var_len));
        }
        let flags = u16::from_be_bytes([buf[7], buf[8]]);
        let opcode = buf[9];
        Ok(Self {
            flags,
            opcode,
            payload: buf[10..].to_vec(),
        })
    }
}

/// Hexdump helper for debug logging.
pub fn hexdump(data: &[u8]) -> String {
    data.iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codes::OPCODE_PUT_GET;

    #[test]
    fn encode_header_matches_rfc1205_example_shape() {
        // Empty Put/Get: length 10 → 00 0A 12 A0 00 00 04 00 00 03
        let rec = Record::put_get(Vec::new());
        assert_eq!(
            rec.encode_logical(),
            vec![
                0x00,
                0x0A,
                0x12,
                0xA0,
                0x00,
                0x00,
                0x04,
                0x00,
                0x00,
                OPCODE_PUT_GET
            ]
        );
    }

    #[test]
    fn wire_appends_iac_eor_and_escapes_ff() {
        let rec = Record::put_get(vec![0xFF, 0x01]);
        let wire = rec.encode_wire();
        // logical length = 12 (10 + 2)
        assert_eq!(
            &wire[..10],
            &[0x00, 0x0C, 0x12, 0xA0, 0x00, 0x00, 0x04, 0x00, 0x00, 0x03]
        );
        assert_eq!(&wire[10..], &[0xFF, 0xFF, 0x01, IAC, EOR_CMD]);
    }

    #[test]
    fn roundtrip_parse() {
        let original = Record {
            flags: 0x0000,
            opcode: OPCODE_PUT_GET,
            payload: vec![0x04, 0x40, 0x04, 0x11, 0x00, 0x08],
        };
        let logical = original.encode_logical();
        let parsed = Record::parse(&logical).unwrap();
        assert_eq!(parsed, original);
    }

    #[test]
    fn length_mismatch_detected() {
        let err = Record::parse(&[0x00, 0x0B, 0x12, 0xA0, 0x00, 0x00, 0x04, 0x00, 0x00, 0x03])
            .unwrap_err();
        assert!(matches!(err, RecordError::LengthMismatch { .. }));
    }
}
