//! Afterglow protocol library (spec 0.2, protocol version 1).
//!
//! Pure message/record handling — no sockets. Telnet IAC escaping stays in the host stack.

#![forbid(unsafe_code)]

pub mod cbor;
pub mod doc_recv;
pub mod doc_send;
pub mod filename;
pub mod msg;
pub mod negotiate;
pub mod record;
pub mod refs;

pub use doc_recv::{DocRecv, DocRecvEvent, ReceivedDocument};
pub use doc_send::{DocSend, DocSendEvent};
pub use filename::sanitize_filename;
pub use msg::{Message, MsgType};
pub use negotiate::{Caps, Negotiated, AGCAPS, AGVERSION};
pub use record::{build_record, parse_record, AgRecord, RECORD_TYPE, VERSION};
pub use refs::{Hit, RefField, RefMap, Region};

/// Afterglow record type (big-endian on the wire).
pub const RECORD_TYPE_AG: u16 = 0xAF01;
