//! Parse inbound 5250 workstation data stream into screen buffer updates.

use proto5250::{
    build_query_reply, decode_cp, is_query_command, Record, ATTR_GREEN, CMD_CLEAR_FORMAT_TABLE,
    CMD_CLEAR_UNIT, CMD_CLEAR_UNIT_ALTERNATE, CMD_READ_IMMEDIATE, CMD_READ_INPUT_FIELDS,
    CMD_READ_MDT_FIELDS, CMD_READ_MDT_FIELDS_ALT, CMD_READ_SCREEN_IMMEDIATE, CMD_RESTORE_SCREEN,
    CMD_ROLL, CMD_SAVE_SCREEN, CMD_WRITE_ERROR_CODE, CMD_WRITE_STRUCTURED_FIELD,
    CMD_WRITE_TO_DISPLAY, ESC, OPCODE_CANCEL_INVITE, OPCODE_INVITE, OPCODE_NOOP,
    OPCODE_OUTPUT_ONLY, OPCODE_PUT_GET, OPCODE_RESTORE_SCREEN, OPCODE_SAVE_SCREEN,
    OPCODE_TURN_OFF_MSG_LIGHT, OPCODE_TURN_ON_MSG_LIGHT, ORDER_IC, ORDER_MC, ORDER_RA, ORDER_SBA,
    ORDER_SF, ORDER_SOH, WTD_CC1_RESET_ALL_MDT, WTD_CC2_LEAVE_CURSOR, WTD_CC2_UNLOCK,
};
use tracing::{debug, info, warn};

use crate::screen::{Field, KeyboardState, ReadMode, Screen};

#[derive(Debug, Default)]
pub struct ApplyResult {
    pub warnings: Vec<String>,
    /// Outbound GDS records that must be sent (e.g. Query Reply).
    pub outbound: Vec<Record>,
}

/// Apply a full GDS record (opcode + payload) to the screen.
pub fn apply_record(screen: &mut Screen, record: &Record, terminal_type: &str) -> ApplyResult {
    let mut result = ApplyResult::default();
    match record.opcode {
        OPCODE_NOOP => {
            apply_payload(screen, &record.payload, terminal_type, &mut result);
        }
        OPCODE_INVITE => {
            apply_payload(screen, &record.payload, terminal_type, &mut result);
            screen.keyboard = KeyboardState::Unlocked;
            if screen.read_mode == ReadMode::None {
                screen.read_mode = ReadMode::Mdt;
            }
        }
        OPCODE_OUTPUT_ONLY | OPCODE_PUT_GET => {
            apply_payload(screen, &record.payload, terminal_type, &mut result);
        }
        OPCODE_SAVE_SCREEN => {
            // RFC 1205 §4.3: reply with saved image, opcode Save Screen.
            apply_payload(screen, &record.payload, terminal_type, &mut result);
            let image = screen.build_save_image();
            screen.saved_image = Some(image.clone());
            result.outbound.push(Record::new(OPCODE_SAVE_SCREEN, image));
            info!("Save Screen — returned image snapshot");
        }
        OPCODE_RESTORE_SCREEN => {
            apply_payload(screen, &record.payload, terminal_type, &mut result);
        }
        OPCODE_CANCEL_INVITE => {
            // RFC 1205 §4.2: echo Cancel Invite; workstation no longer invited.
            screen.read_mode = ReadMode::None;
            screen.keyboard = KeyboardState::Locked;
            result
                .outbound
                .push(Record::new(OPCODE_CANCEL_INVITE, Vec::new()));
            info!("Cancel Invite — echoed");
        }
        OPCODE_TURN_ON_MSG_LIGHT => {
            screen.message_waiting = true;
            info!("Message light ON");
        }
        OPCODE_TURN_OFF_MSG_LIGHT => {
            screen.message_waiting = false;
            info!("Message light OFF");
        }
        other => {
            debug!(opcode = other, "unhandled record opcode; applying payload");
            apply_payload(screen, &record.payload, terminal_type, &mut result);
        }
    }
    result
}

pub fn apply_payload(
    screen: &mut Screen,
    payload: &[u8],
    terminal_type: &str,
    result: &mut ApplyResult,
) {
    let mut i = 0usize;
    while i < payload.len() {
        if payload[i] != ESC {
            // Stray byte — skip.
            i += 1;
            continue;
        }
        if i + 1 >= payload.len() {
            result
                .warnings
                .push("truncated ESC at end of payload".into());
            break;
        }
        let cmd = payload[i + 1];
        i += 2;
        match cmd {
            CMD_CLEAR_UNIT => {
                screen.clear();
                screen.keyboard = KeyboardState::Locked;
            }
            CMD_CLEAR_UNIT_ALTERNATE => {
                // Parm 0x00 → 27×132; other/0x80 → clear keeping size (common practice).
                let parm = payload.get(i).copied().unwrap_or(0x00);
                i += 1;
                if parm == 0x00 {
                    screen.resize(132, 27);
                } else {
                    screen.clear();
                }
                screen.keyboard = KeyboardState::Locked;
                debug!(
                    parm,
                    cols = screen.cols,
                    rows = screen.rows,
                    "Clear Unit Alternate"
                );
            }
            CMD_CLEAR_FORMAT_TABLE => {
                screen.clear_format_table();
                debug!("Clear Format Table");
            }
            CMD_SAVE_SCREEN => {
                // Data-stream Save inside another opcode: build reply image.
                let image = screen.build_save_image();
                screen.saved_image = Some(image.clone());
                result.outbound.push(Record::new(OPCODE_SAVE_SCREEN, image));
            }
            CMD_RESTORE_SCREEN => {
                // Remaining bytes are the image (may omit leading ESC/CMD if already consumed).
                let image = if payload[i.saturating_sub(2)] == ESC {
                    // include ESC RESTORE we already stepped past? rebuild
                    let mut v = vec![ESC, CMD_RESTORE_SCREEN];
                    v.extend_from_slice(&payload[i..]);
                    v
                } else {
                    payload[i..].to_vec()
                };
                // Prefer host-provided image; fall back to last saved.
                let to_restore = if image.len() > 4 {
                    image
                } else {
                    screen.saved_image.clone().unwrap_or(image)
                };
                if let Err(e) = screen.restore_save_image(&to_restore) {
                    result.warnings.push(format!("Restore Screen failed: {e}"));
                }
                i = payload.len();
            }
            CMD_WRITE_TO_DISPLAY => {
                if i + 1 >= payload.len() {
                    result.warnings.push("WTD missing CC bytes".into());
                    break;
                }
                let cc1 = payload[i];
                let cc2 = payload[i + 1];
                i += 2;
                apply_wtd_cc(screen, cc1, cc2);
                i = parse_orders(screen, payload, i, result);
            }
            CMD_WRITE_ERROR_CODE => {
                // Message text until next ESC or end; optional IC follows in some streams.
                let start = i;
                while i < payload.len() && payload[i] != ESC && payload[i] != ORDER_IC {
                    i += 1;
                }
                let msg = decode_cp(&payload[start..i], screen.codepage);
                screen.error_text = msg.trim().to_string();
                screen.keyboard = KeyboardState::Error;
                if i < payload.len() && payload[i] == ORDER_IC {
                    // fall through to order parser for IC
                    i = parse_orders(screen, payload, i, result);
                }
            }
            CMD_READ_MDT_FIELDS | CMD_READ_MDT_FIELDS_ALT => {
                if i + 1 < payload.len() {
                    let cc1 = payload[i];
                    let cc2 = payload[i + 1];
                    i += 2;
                    apply_wtd_cc(screen, cc1, cc2);
                }
                screen.read_mode = ReadMode::Mdt;
                screen.keyboard = KeyboardState::Unlocked;
            }
            CMD_READ_INPUT_FIELDS => {
                if i + 1 < payload.len() {
                    let cc1 = payload[i];
                    let cc2 = payload[i + 1];
                    i += 2;
                    apply_wtd_cc(screen, cc1, cc2);
                }
                screen.read_mode = ReadMode::Input;
                screen.keyboard = KeyboardState::Unlocked;
            }
            CMD_READ_SCREEN_IMMEDIATE => {
                // lib5250 / SA21-9247: reply with flat EBCDIC buffer, opcode No-Op.
                let image = screen.read_screen_ebcdic();
                result.outbound.push(Record::new(OPCODE_NOOP, image));
                info!(
                    bytes = screen.cols * screen.rows,
                    "Read Screen Immediate — returned presentation buffer"
                );
            }
            CMD_READ_IMMEDIATE => {
                // Immediate field snapshot with AID 0 (tn5250 / lib5250).
                // Send all unprotected fields (Read Input style).
                let prev = screen.read_mode;
                screen.read_mode = ReadMode::Input;
                let payload_out = crate::input::build_aid_payload(screen, 0);
                screen.read_mode = prev;
                result
                    .outbound
                    .push(Record::new(OPCODE_PUT_GET, payload_out));
                screen.keyboard = KeyboardState::Locked;
                screen.read_mode = ReadMode::None;
                info!("Read Immediate — returned fields");
            }
            CMD_ROLL => {
                if i + 2 >= payload.len() {
                    result.warnings.push("truncated Roll".into());
                    break;
                }
                let direction = payload[i];
                let top = payload[i + 1];
                let bottom = payload[i + 2];
                i += 3;
                let mut lines = (direction & 0x1F) as i32;
                if direction & 0x80 == 0 {
                    lines = -lines;
                }
                screen.roll(top, bottom, lines);
                debug!(direction, top, bottom, lines, "Roll");
            }
            CMD_WRITE_STRUCTURED_FIELD => {
                i = apply_wsf(screen, payload, i, terminal_type, result);
            }
            other => {
                let msg = format!("unknown command {other:#04X} at offset {}", i - 2);
                warn!(%msg);
                result.warnings.push(msg);
                screen.warning_text = "unbekanntes Kommando".into();
                // Discard rest of this command stream until next ESC.
                while i < payload.len() && payload[i] != ESC {
                    i += 1;
                }
            }
        }
    }
}

/// Parse one or more length-prefixed structured fields after ESC WSF.
fn apply_wsf(
    _screen: &mut Screen,
    payload: &[u8],
    mut i: usize,
    terminal_type: &str,
    result: &mut ApplyResult,
) -> usize {
    while i + 2 <= payload.len() {
        if payload[i] == ESC {
            break;
        }
        let len = u16::from_be_bytes([payload[i], payload[i + 1]]) as usize;
        if len < 2 || i + len > payload.len() {
            result
                .warnings
                .push(format!("WSF length {len} invalid at offset {i}"));
            return payload.len();
        }
        let sf = &payload[i..i + len];
        debug!(bytes = sf.len(), "structured field");
        if is_query_command(sf) {
            info!(terminal_type, "host Query — sending Query Reply (RFC 1205)");
            result.outbound.push(build_query_reply(terminal_type));
        } else {
            debug!(
                class = sf.get(2).copied().unwrap_or(0),
                typ = sf.get(3).copied().unwrap_or(0),
                "ignoring structured field"
            );
        }
        i += len;
    }
    i
}

fn apply_wtd_cc(screen: &mut Screen, cc1: u8, cc2: u8) {
    // CC1 values (Wireshark tn5250 / SA21-9247): lock on 0x20/40/60/80/A0/C0/E0.
    // 0x40 / 0xC0: reset MDT on non-bypass fields; 0x60 / 0xE0: reset all MDT.
    // Wireshark tn5250 CC1 table (values, not independent bits).
    match cc1 {
        0x00 | 0x01 => {}
        0x20 | 0x80 => {
            screen.keyboard = KeyboardState::Locked;
        }
        0x40 | 0xA0 | 0xC0 => {
            screen.keyboard = KeyboardState::Locked;
            reset_mdt_non_bypass(screen);
        }
        0x60 | 0xE0 => {
            screen.keyboard = KeyboardState::Locked;
            screen.reset_all_mdt();
        }
        _ => {
            if cc1 & 0x20 != 0 || cc1 & 0x40 != 0 {
                screen.keyboard = KeyboardState::Locked;
            }
            if (cc1 & WTD_CC1_RESET_ALL_MDT) == WTD_CC1_RESET_ALL_MDT {
                screen.reset_all_mdt();
            }
        }
    }

    screen.leave_cursor = cc2 & WTD_CC2_LEAVE_CURSOR != 0;
    if cc2 & WTD_CC2_UNLOCK != 0 {
        screen.keyboard = KeyboardState::Unlocked;
        screen.error_text.clear();
    }
}

fn reset_mdt_non_bypass(screen: &mut Screen) {
    for f in &mut screen.fields {
        if !f.protected {
            f.mdt = false;
        }
    }
}

fn parse_orders(
    screen: &mut Screen,
    payload: &[u8],
    mut i: usize,
    result: &mut ApplyResult,
) -> usize {
    let mut current_attr = ATTR_GREEN;
    while i < payload.len() {
        if payload[i] == ESC {
            return i;
        }
        match payload[i] {
            ORDER_SOH => {
                // Start of Header: length (0–7) then that many header bytes.
                // Clears format table (lib5250 / SA21-9247).
                i += 1;
                if i >= payload.len() {
                    result.warnings.push("truncated SOH".into());
                    return payload.len();
                }
                let n = payload[i] as usize;
                i += 1;
                if n > 7 || i + n > payload.len() {
                    result.warnings.push(format!("invalid SOH length {n}"));
                    return payload.len();
                }
                screen.clear_format_table();
                screen.keyboard = KeyboardState::Locked;
                if n >= 4 {
                    // Byte 4 of SOH data = operator error line (1-based).
                    screen.error_line = payload[i + 3];
                }
                i += n;
                debug!(n, error_line = screen.error_line, "SOH");
            }
            ORDER_SBA => {
                if i + 2 >= payload.len() {
                    result.warnings.push("truncated SBA".into());
                    return payload.len();
                }
                let row = payload[i + 1];
                let col = payload[i + 2];
                screen.set_addr(row, col);
                i += 3;
            }
            ORDER_IC | ORDER_MC => {
                let is_mc = payload[i] == ORDER_MC;
                if screen.leave_cursor && !is_mc {
                    // RFC 1205 §5.2: leave cursor — consume IC without moving.
                    if i + 2 < payload.len() && payload[i + 1] >= 1 && payload[i + 2] >= 1 {
                        i += 3;
                    } else {
                        i += 1;
                    }
                } else if i + 2 < payload.len()
                    && payload[i + 1] >= 1
                    && payload[i + 1] <= screen.rows as u8
                    && payload[i + 2] >= 1
                    && payload[i + 2] <= screen.cols as u8
                {
                    screen.cursor_row = payload[i + 1];
                    screen.cursor_col = payload[i + 2];
                    if is_mc {
                        screen.set_addr(screen.cursor_row, screen.cursor_col);
                    }
                    i += 3;
                } else {
                    // IC without address: use current buffer address.
                    screen.cursor_row = screen.addr_row;
                    screen.cursor_col = screen.addr_col;
                    i += 1;
                }
            }
            ORDER_RA => {
                if i + 3 >= payload.len() {
                    result.warnings.push("truncated RA".into());
                    return payload.len();
                }
                let end_row = payload[i + 1];
                let end_col = payload[i + 2];
                let ch_byte = payload[i + 3];
                i += 4;
                let ch = decode_cp(&[ch_byte], screen.codepage)
                    .chars()
                    .next()
                    .unwrap_or(' ');
                repeat_to_address(screen, end_row, end_col, ch, current_attr, ch_byte);
            }
            ORDER_SF => {
                i += 1;
                match parse_sf(screen, payload, i, current_attr) {
                    Ok((next, attr)) => {
                        i = next;
                        current_attr = attr;
                    }
                    Err(msg) => {
                        result.warnings.push(msg);
                        return payload.len();
                    }
                }
            }
            b if is_attribute_byte(b) => {
                current_attr = b;
                screen.write_attr_byte(b);
                i += 1;
            }
            b => {
                // EBCDIC data character.
                let ch = decode_cp(&[b], screen.codepage)
                    .chars()
                    .next()
                    .unwrap_or(' ');
                let field = screen.field_at(screen.addr_row, screen.addr_col);
                if let Some(cell) = screen.get_mut(screen.addr_row, screen.addr_col) {
                    cell.ch = ch;
                    cell.attr = current_attr;
                    cell.raw = b;
                    cell.field = field;
                } else {
                    screen.advance_addr();
                    i += 1;
                    continue;
                }
                screen.advance_addr();
                i += 1;
            }
        }
    }
    i
}

fn is_attribute_byte(b: u8) -> bool {
    // Screen attributes occupy 0x20..=0x3F classically.
    (0x20..=0x3F).contains(&b)
}

fn parse_sf(
    screen: &mut Screen,
    payload: &[u8],
    mut i: usize,
    _current_attr: u8,
) -> Result<(usize, u8), String> {
    if i + 1 >= payload.len() {
        return Err("truncated SF FFW".into());
    }
    let ffw = [payload[i], payload[i + 1]];
    i += 2;
    let mut fcw = Vec::new();
    // Optional FCWs: class bits 10xxxxxx.
    while i + 1 < payload.len() && (payload[i] & 0xC0) == 0x80 {
        fcw.push(payload[i]);
        fcw.push(payload[i + 1]);
        i += 2;
    }
    if i >= payload.len() {
        return Err("truncated SF attr".into());
    }
    let attr = payload[i];
    i += 1;
    if i + 1 >= payload.len() {
        return Err("truncated SF length".into());
    }
    let length = u16::from_be_bytes([payload[i], payload[i + 1]]);
    i += 2;

    // SBA pointed at leading attribute; content starts at next column.
    let attr_row = screen.addr_row;
    let attr_col = screen.addr_col;
    screen.write_attr_byte(attr);

    let content_row = screen.addr_row;
    let content_col = screen.addr_col;
    let protected = ffw[0] & proto5250::ffw::FFW_BYPASS != 0;
    let mdt = ffw[0] & proto5250::ffw::FFW_MDT != 0;

    let field = Field {
        row: content_row,
        col: content_col,
        attr_col,
        length,
        ffw,
        fcw,
        attr,
        mdt,
        protected,
    };
    screen.try_add_field(field)?;
    // Address stays at content start so following EBCDIC data fills the field.
    debug!(
        row = content_row,
        col = content_col,
        length,
        attr,
        protected,
        "SF field"
    );
    let _ = attr_row;
    Ok((i, attr))
}

fn repeat_to_address(screen: &mut Screen, end_row: u8, end_col: u8, ch: char, attr: u8, raw: u8) {
    let Some(end_idx) = screen.idx(end_row, end_col) else {
        return;
    };
    while let Some(cur) = screen.idx(screen.addr_row, screen.addr_col) {
        if cur >= end_idx {
            break;
        }
        if let Some(cell) = screen.get_mut(screen.addr_row, screen.addr_col) {
            cell.ch = ch;
            cell.attr = attr;
            cell.raw = raw;
        }
        screen.advance_addr();
        if screen.addr_row == 1 && screen.addr_col == 1 && cur > 0 {
            break; // wrapped
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proto5250::{CodePage, DataStream, ATTR_WHITE, WTD_CC1_RESET_ALL_MDT, WTD_CC2_UNLOCK};

    #[test]
    fn clear_and_wtd_text() {
        let mut screen = Screen::new(80, 24, CodePage::Cp273);
        let payload = DataStream::new()
            .clear_unit()
            .write_to_display(WTD_CC1_RESET_ALL_MDT, WTD_CC2_UNLOCK)
            .sba(1, 2)
            .attribute(ATTR_WHITE)
            .text("HELLO")
            .into_bytes();
        let mut result = ApplyResult::default();
        apply_payload(&mut screen, &payload, "IBM-3179-2", &mut result);
        assert!(result.warnings.is_empty());
        assert_eq!(screen.get(1, 3).unwrap().ch, 'H');
        assert_eq!(screen.keyboard, KeyboardState::Unlocked);
    }

    #[test]
    fn unknown_command_does_not_panic() {
        let mut screen = Screen::new(80, 24, CodePage::Cp273);
        let payload = [ESC, 0xEE, 0x01, 0x02, ESC, CMD_CLEAR_UNIT];
        let mut result = ApplyResult::default();
        apply_payload(&mut screen, &payload, "IBM-3179-2", &mut result);
        assert!(!result.warnings.is_empty());
    }

    #[test]
    fn oversized_field_is_rejected() {
        let mut screen = Screen::new(80, 24, CodePage::Cp273);
        let payload = DataStream::new()
            .write_to_display(0, 0)
            .start_of_field(proto5250::ffw_numeric_only(), ATTR_WHITE, u16::MAX)
            .into_bytes();
        let mut result = ApplyResult::default();
        apply_payload(&mut screen, &payload, "IBM-3179-2", &mut result);
        assert!(!result.warnings.is_empty());
        assert!(screen.fields.is_empty());
    }

    #[test]
    fn sf_creates_field() {
        let mut screen = Screen::new(80, 24, CodePage::Cp273);
        let payload = DataStream::new()
            .clear_unit()
            .write_to_display(WTD_CC1_RESET_ALL_MDT, WTD_CC2_UNLOCK)
            .sba(3, 26)
            .start_of_field(proto5250::ffw_numeric_only(), ATTR_GREEN, 10)
            .into_bytes();
        let mut result = ApplyResult::default();
        apply_payload(&mut screen, &payload, "IBM-3179-2", &mut result);
        assert_eq!(screen.fields.len(), 1);
        assert_eq!(screen.fields[0].col, 27);
        assert_eq!(screen.fields[0].length, 10);
        assert!(!screen.fields[0].protected);
    }

    #[test]
    fn query_produces_outbound_reply() {
        let mut screen = Screen::new(80, 24, CodePage::Cp273);
        // Same bytes PUB400 sends: ESC F3 + Query SF
        let payload = [
            ESC,
            CMD_WRITE_STRUCTURED_FIELD,
            0x00,
            0x05,
            0xD9,
            0x70,
            0x00,
        ];
        let mut result = ApplyResult::default();
        apply_payload(&mut screen, &payload, "IBM-3179-2", &mut result);
        assert_eq!(result.outbound.len(), 1);
        assert_eq!(result.outbound[0].opcode, OPCODE_NOOP);
        assert_eq!(result.outbound[0].payload[2], proto5250::AID_WSF);
    }

    #[test]
    fn roll_shifts_rows_up() {
        let mut screen = Screen::new(80, 24, CodePage::Cp273);
        if let Some(c) = screen.get_mut(5, 1) {
            c.ch = 'A';
            c.raw = 0xC1;
        }
        screen.roll(5, 7, 1);
        assert_eq!(screen.get(5, 1).unwrap().ch, ' ');
        // row 5 content came from row 6 (blank); original A moved off top of region
    }

    #[test]
    fn read_screen_immediate_returns_buffer() {
        let mut screen = Screen::new(80, 24, CodePage::Cp273);
        let payload = [ESC, CMD_READ_SCREEN_IMMEDIATE];
        let mut result = ApplyResult::default();
        apply_payload(&mut screen, &payload, "IBM-3179-2", &mut result);
        assert_eq!(result.outbound.len(), 1);
        assert_eq!(result.outbound[0].opcode, OPCODE_NOOP);
        assert_eq!(result.outbound[0].payload.len(), 80 * 24);
    }

    use proptest::prelude::*;

    proptest! {
        #[test]
        fn arbitrary_bytes_never_panic(data in prop::collection::vec(any::<u8>(), 0..256)) {
            let mut screen = Screen::new(80, 24, CodePage::Cp273);
            let mut result = ApplyResult::default();
            apply_payload(&mut screen, &data, "IBM-3179-2", &mut result);
            let rec = Record::new(OPCODE_PUT_GET, data.clone());
            let _ = apply_record(&mut screen, &rec, "IBM-3179-2");
        }
    }
}
