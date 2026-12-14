//! Afterglow record head (spec §4.1).

use thiserror::Error;

use crate::cbor;
use crate::msg::{Message, MsgType};

pub const RECORD_TYPE: u16 = 0xAF01;
pub const VERSION: u8 = 0x01;
pub const MAX_RECORD: usize = 65_535;
pub const HEADER_LEN: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgRecord {
    pub msg_type: u8,
    pub critical: bool,
    pub payload: Vec<u8>,
}

#[derive(Debug, Error)]
pub enum RecordError {
    #[error("record too short")]
    Truncated,
    #[error("length mismatch: header {header} actual {actual}")]
    Length { header: usize, actual: usize },
    #[error("bad record type 0x{0:04X}")]
    BadType(u16),
    #[error("unsupported version {0}")]
    BadVersion(u8),
    #[error("reserved byte must be 0")]
    Reserved,
    #[error("record exceeds 65535 bytes")]
    TooLarge,
    #[error(transparent)]
    Cbor(#[from] cbor::CborError),
    #[error(transparent)]
    Msg(#[from] crate::msg::MsgError),
}

/// Parse a logical Afterglow record (no Telnet escapes / IAC EOR).
pub fn parse_record(buf: &[u8]) -> Result<AgRecord, RecordError> {
    if buf.len() < HEADER_LEN {
        return Err(RecordError::Truncated);
    }
    let header_len = u16::from_be_bytes([buf[0], buf[1]]) as usize;
    if header_len != buf.len() {
        return Err(RecordError::Length {
            header: header_len,
            actual: buf.len(),
        });
    }
    if header_len > MAX_RECORD {
        return Err(RecordError::TooLarge);
    }
    let rtype = u16::from_be_bytes([buf[2], buf[3]]);
    if rtype != RECORD_TYPE {
        return Err(RecordError::BadType(rtype));
    }
    if buf[4] != VERSION {
        return Err(RecordError::BadVersion(buf[4]));
    }
    let msg_type = buf[5];
    let flags = buf[6];
    let critical = (flags & 0x01) != 0;
    if buf[7] != 0 {
        return Err(RecordError::Reserved);
    }
    Ok(AgRecord {
        msg_type,
        critical,
        payload: buf[HEADER_LEN..].to_vec(),
    })
}

pub fn build_record(msg_type: u8, critical: bool, payload: &[u8]) -> Result<Vec<u8>, RecordError> {
    let total = HEADER_LEN + payload.len();
    if total > MAX_RECORD {
        return Err(RecordError::TooLarge);
    }
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&(total as u16).to_be_bytes());
    out.extend_from_slice(&RECORD_TYPE.to_be_bytes());
    out.push(VERSION);
    out.push(msg_type);
    out.push(if critical { 0x01 } else { 0x00 });
    out.push(0x00);
    out.extend_from_slice(payload);
    Ok(out)
}

pub fn encode_message(msg: &Message) -> Result<Vec<u8>, RecordError> {
    let (ty, critical, payload) = msg.encode()?;
    build_record(ty as u8, critical, &payload)
}

pub fn decode_message(buf: &[u8]) -> Result<Message, RecordError> {
    let rec = parse_record(buf)?;
    Ok(Message::decode(rec.msg_type, rec.critical, &rec.payload)?)
}

/// Classify a logical Telnet payload by record type (caller strips IAC EOR).
pub fn peek_record_type(buf: &[u8]) -> Option<u16> {
    if buf.len() < 4 {
        return None;
    }
    Some(u16::from_be_bytes([buf[2], buf[3]]))
}

pub fn is_afterglow(buf: &[u8]) -> bool {
    peek_record_type(buf) == Some(RECORD_TYPE)
}

pub fn is_unknown_critical(rec: &AgRecord) -> bool {
    MsgType::from_u8(rec.msg_type).is_none() && rec.critical
}

pub fn should_ignore_unknown(rec: &AgRecord) -> bool {
    MsgType::from_u8(rec.msg_type).is_none() && !rec.critical
}
