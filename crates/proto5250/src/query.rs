//! 5250 Query / Query Reply (RFC 1205 §4.1 / §5).

use crate::codes::{AID_WSF, OPCODE_NOOP, SF_CLASS_5250, SF_TYPE_QUERY};
use crate::record::Record;

/// Build a Query Reply GDS record for the given terminal type string
/// (e.g. `IBM-3179-2` or `IBM-3477-FC`).
///
/// Layout follows RFC 1205; values chosen for a colour PC emulator
/// (`controller class 0x0600`).
pub fn build_query_reply(terminal_type: &str) -> Record {
    let wide = terminal_type.contains("3477")
        || terminal_type.contains("3180")
        || terminal_type.contains("-FC");

    // EBCDIC device type (4) + model (3).
    let (dev, model, screen_byte): ([u8; 4], [u8; 3], u8) = if wide {
        // "3477" / "002", 27×132 colour → bits 0–3 = 0011, bits 6–7 = 01
        ([0xF3, 0xF4, 0xF7, 0xF7], [0xF0, 0xF0, 0xF2], 0x31)
    } else {
        // "3179" / "002", 24×80 colour → bits 0–3 = 0001, bits 6–7 = 01
        ([0xF3, 0xF1, 0xF7, 0xF9], [0xF0, 0xF0, 0xF2], 0x11)
    };

    let mut sf = Vec::with_capacity(0x3A);
    sf.extend_from_slice(&[0x00, 0x3A]); // length of SF including these two bytes
    sf.push(SF_CLASS_5250);
    sf.push(SF_TYPE_QUERY);
    sf.push(0x80); // flag: Query Reply
    sf.extend_from_slice(&[0x06, 0x00]); // controller hardware class: other WSF / emulator
    sf.extend_from_slice(&[0x01, 0x01, 0x00]); // code level 1.1.0
    sf.extend_from_slice(&[0u8; 16]); // reserved
    sf.push(0x01); // device type: 5250 display/emulation
    sf.extend_from_slice(&dev);
    sf.extend_from_slice(&model);
    sf.push(0x02); // standard keyboard
    sf.push(0x00); // extended keyboard id
    sf.push(0x00); // reserved
    sf.extend_from_slice(&[0x00, 0x00, 0x00, 0x01]); // display serial
    sf.extend_from_slice(&[0x01, 0x00]); // max input fields = 256
    sf.extend_from_slice(&[0x00, 0x00, 0x00]); // reserved
                                               // Controller/display capability (RFC 1205 §5, IBM bit0 = MSB):
                                               // bits 0–1 = B'01' → Row 1 / Col 1 support → 0x40.
    sf.push(0x40);
    sf.push(screen_byte);
    sf.push(0x00);
    sf.push(0x00); // no DBCS
    sf.push(0x00); // no graphics
    sf.extend_from_slice(&[0u8; 7]); // reserved 54–60
    debug_assert_eq!(sf.len(), 0x3A);

    let mut payload = Vec::with_capacity(3 + sf.len());
    payload.extend_from_slice(&[0x00, 0x00]); // cursor row/col
    payload.push(AID_WSF);
    payload.extend_from_slice(&sf);

    Record::new(OPCODE_NOOP, payload)
}

/// True if the structured-field body (after ESC WSF) is a Query command.
pub fn is_query_command(sf_bytes: &[u8]) -> bool {
    // LL(2) CLASS TYPE FLAGS …
    sf_bytes.len() >= 5
        && sf_bytes[2] == SF_CLASS_5250
        && sf_bytes[3] == SF_TYPE_QUERY
        && sf_bytes[4] & 0x80 == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codes::OPCODE_NOOP;

    #[test]
    fn query_reply_length_matches_rfc_example_shape() {
        let rec = build_query_reply("IBM-3179-2");
        assert_eq!(rec.opcode, OPCODE_NOOP);
        let logical = rec.encode_logical();
        // Header 10 + payload 61 = 71 = 0x47 (same as RFC 1205 example).
        assert_eq!(logical.len(), 0x47);
        assert_eq!(&rec.payload[0..3], &[0x00, 0x00, AID_WSF]);
        assert_eq!(
            &rec.payload[3..8],
            &[0x00, 0x3A, SF_CLASS_5250, SF_TYPE_QUERY, 0x80]
        );
        // Device type "3179" at SF offset 27 → payload offset 30
        assert_eq!(&rec.payload[30..34], &[0xF3, 0xF1, 0xF7, 0xF9]);
    }

    #[test]
    fn detects_query_command() {
        assert!(is_query_command(&[0x00, 0x05, 0xD9, 0x70, 0x00]));
        assert!(!is_query_command(&[0x00, 0x05, 0xD9, 0x70, 0x80]));
    }
}
