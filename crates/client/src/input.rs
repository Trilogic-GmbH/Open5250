//! Keyboard → field editing and AID response construction.

use proto5250::{
    aid_name, encode_cp, Record, AID_ENTER, AID_F1, AID_ROLL_DOWN, AID_ROLL_UP, OPCODE_PUT_GET,
    ORDER_SBA,
};
use tracing::debug;

use crate::screen::{KeyboardState, ReadMode, Screen};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputAction {
    None,
    Redraw,
    TogglePanel,
    ToggleFullscreen,
    Reconnect,
    SendAid(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyEvent {
    Char(char),
    Enter,
    NumpadEnter,
    Tab,
    BackTab,
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Insert,
    Escape,
    PageUp,
    PageDown,
    Function { n: u8, shift: bool },
    AltP,
    AltEnter,
    AltPageUp,
    AltPageDown,
    AltZoomIn,
    AltZoomOut,
    CtrlShiftR,
    CtrlC,
    CtrlV,
}

pub fn handle_key(screen: &mut Screen, key: KeyEvent) -> InputAction {
    // Local UI keys always work.
    match key {
        KeyEvent::AltP => return InputAction::TogglePanel,
        KeyEvent::AltEnter => return InputAction::ToggleFullscreen,
        KeyEvent::AltPageUp
        | KeyEvent::AltPageDown
        | KeyEvent::AltZoomIn
        | KeyEvent::AltZoomOut => {
            return InputAction::None; // handled by App for Afterglow panel
        }
        KeyEvent::CtrlShiftR => return InputAction::Reconnect,
        KeyEvent::CtrlC => return InputAction::None, // handled by app chrome
        KeyEvent::CtrlV => return InputAction::None,
        KeyEvent::Escape if screen.keyboard == KeyboardState::Error => {
            screen.keyboard = KeyboardState::Unlocked;
            screen.error_text.clear();
            return InputAction::Redraw;
        }
        _ => {}
    }

    if screen.keyboard != KeyboardState::Unlocked {
        return InputAction::None;
    }

    match key {
        KeyEvent::Char(ch) => {
            let _ = type_char(screen, ch);
            InputAction::Redraw
        }
        KeyEvent::Backspace => {
            backspace(screen);
            InputAction::Redraw
        }
        KeyEvent::Delete => {
            delete_char(screen);
            InputAction::Redraw
        }
        KeyEvent::Left => {
            move_cursor(screen, 0, -1);
            InputAction::Redraw
        }
        KeyEvent::Right => {
            move_cursor(screen, 0, 1);
            InputAction::Redraw
        }
        KeyEvent::Up => {
            move_cursor(screen, -1, 0);
            InputAction::Redraw
        }
        KeyEvent::Down => {
            move_cursor(screen, 1, 0);
            InputAction::Redraw
        }
        KeyEvent::Tab => {
            next_field(screen, true);
            InputAction::Redraw
        }
        KeyEvent::BackTab => {
            next_field(screen, false);
            InputAction::Redraw
        }
        KeyEvent::Home => {
            if let Some(idx) = first_input_field(screen) {
                let f = &screen.fields[idx];
                screen.cursor_row = f.row;
                screen.cursor_col = f.col;
            }
            InputAction::Redraw
        }
        KeyEvent::End => {
            end_of_field(screen);
            InputAction::Redraw
        }
        KeyEvent::Insert => {
            screen.insert_mode = !screen.insert_mode;
            InputAction::Redraw
        }
        KeyEvent::Enter => InputAction::SendAid(AID_ENTER),
        KeyEvent::NumpadEnter => {
            field_exit(screen);
            InputAction::Redraw
        }
        KeyEvent::PageUp => InputAction::SendAid(AID_ROLL_DOWN),
        KeyEvent::PageDown => InputAction::SendAid(AID_ROLL_UP),
        KeyEvent::Function { n, shift } => {
            if let Some(aid) = function_aid(n, shift) {
                InputAction::SendAid(aid)
            } else {
                InputAction::None
            }
        }
        KeyEvent::Escape => InputAction::None,
        _ => InputAction::None,
    }
}

fn function_aid(n: u8, shift: bool) -> Option<u8> {
    if !(1..=12).contains(&n) {
        return None;
    }
    if shift {
        Some(0xB0 + n) // F13–F24: 0xB1..=0xBC
    } else {
        Some(AID_F1.wrapping_add(n - 1)) // 0x31..=0x3C
    }
}

/// Public wrappers for paste / automation (no keyboard-lock side effects beyond field rules).
pub fn type_char_for_paste(screen: &mut Screen, ch: char) -> bool {
    if screen.keyboard != KeyboardState::Unlocked {
        return false;
    }
    type_char(screen, ch)
}

pub fn next_field_for_paste(screen: &mut Screen, forward: bool) {
    next_field(screen, forward);
}

/// Move cursor to 1-based row/col if inside an unprotected field (or any cell).
pub fn click_set_cursor(screen: &mut Screen, row: u8, col: u8) -> bool {
    if row == 0 || col == 0 || row as u32 > screen.rows || col as u32 > screen.cols {
        return false;
    }
    if let Some(idx) = screen.field_at(row, col) {
        let f = &screen.fields[idx];
        if f.protected {
            return false;
        }
        screen.cursor_row = row;
        screen.cursor_col = col;
        return true;
    }
    // Allow placing cursor on non-field cells (read-only navigation).
    screen.cursor_row = row;
    screen.cursor_col = col;
    true
}

fn type_char(screen: &mut Screen, mut ch: char) -> bool {
    let Some(idx) = screen.active_field() else {
        return false;
    };
    let field = screen.fields[idx].clone();
    if field.protected {
        screen.keyboard = KeyboardState::Error;
        screen.error_text = "Feld geschützt".into();
        return false;
    }
    if field.monocase() {
        ch = ch.to_ascii_uppercase();
        // Also uppercase non-ascii via simple map for German
        ch = match ch {
            'ä' => 'Ä',
            'ö' => 'Ö',
            'ü' => 'Ü',
            _ => ch,
        };
    }
    if !field.accepts_char(ch) {
        screen.keyboard = KeyboardState::Error;
        screen.error_text = "Ungültiges Zeichen".into();
        return false;
    }
    let mut utf8 = [0; 4];
    if encode_cp(ch.encode_utf8(&mut utf8), screen.codepage).replaced != 0 {
        screen.keyboard = KeyboardState::Error;
        screen.error_text = "Zeichen im Zeichensatz nicht verfügbar".into();
        return false;
    }
    let Some(off) = field.offset_in_field(screen.cursor_col) else {
        return false;
    };
    if screen.insert_mode {
        // Shift right within field.
        let text = screen.field_text(idx);
        let chars: Vec<char> = text.chars().collect();
        if off < chars.len() {
            for i in (off + 1..field.length as usize).rev() {
                let prev = if i == 0 {
                    ' '
                } else {
                    chars.get(i - 1).copied().unwrap_or(' ')
                };
                // rebuild carefully
                let _ = prev;
            }
            let mut new_chars = chars;
            if off < new_chars.len() {
                new_chars.insert(off, ch);
                if new_chars.len() > field.length as usize {
                    new_chars.truncate(field.length as usize);
                }
            } else {
                new_chars.push(ch);
            }
            while new_chars.len() < field.length as usize {
                new_chars.push(' ');
            }
            for (i, c) in new_chars.iter().take(field.length as usize).enumerate() {
                screen.set_field_char(idx, i, *c);
            }
        } else {
            screen.set_field_char(idx, off, ch);
        }
    } else {
        screen.set_field_char(idx, off, ch);
    }
    screen.fields[idx].mdt = true;
    // Advance cursor within field.
    if (screen.cursor_col as u16) < field.col as u16 + field.length - 1 {
        screen.cursor_col += 1;
    }
    true
}

fn backspace(screen: &mut Screen) {
    let Some(idx) = screen.active_field() else {
        return;
    };
    let field = screen.fields[idx].clone();
    if field.protected {
        return;
    }
    if screen.cursor_col > field.col {
        screen.cursor_col -= 1;
    } else {
        return;
    }
    let Some(off) = field.offset_in_field(screen.cursor_col) else {
        return;
    };
    let text = screen.field_text(idx);
    let mut chars: Vec<char> = text.chars().collect();
    if off < chars.len() {
        chars.remove(off);
        chars.push(' ');
        for (i, c) in chars.iter().take(field.length as usize).enumerate() {
            screen.set_field_char(idx, i, *c);
        }
    }
    screen.fields[idx].mdt = true;
}

fn delete_char(screen: &mut Screen) {
    let Some(idx) = screen.active_field() else {
        return;
    };
    let field = screen.fields[idx].clone();
    if field.protected {
        return;
    }
    let Some(off) = field.offset_in_field(screen.cursor_col) else {
        return;
    };
    let text = screen.field_text(idx);
    let mut chars: Vec<char> = text.chars().collect();
    if off < chars.len() {
        chars.remove(off);
        chars.push(' ');
        for (i, c) in chars.iter().take(field.length as usize).enumerate() {
            screen.set_field_char(idx, i, *c);
        }
    }
    screen.fields[idx].mdt = true;
}

fn move_cursor(screen: &mut Screen, drow: i16, dcol: i16) {
    let mut r = screen.cursor_row as i16 + drow;
    let mut c = screen.cursor_col as i16 + dcol;
    r = r.clamp(1, screen.rows as i16);
    c = c.clamp(1, screen.cols as i16);
    screen.cursor_row = r as u8;
    screen.cursor_col = c as u8;
}

fn first_input_field(screen: &Screen) -> Option<usize> {
    screen.fields.iter().position(|f| !f.protected)
}

fn next_field(screen: &mut Screen, forward: bool) {
    let inputs: Vec<usize> = screen
        .fields
        .iter()
        .enumerate()
        .filter(|(_, f)| !f.protected)
        .map(|(i, _)| i)
        .collect();
    if inputs.is_empty() {
        return;
    }
    let current = screen.active_field();
    let pos = current.and_then(|c| inputs.iter().position(|&i| i == c));
    let next = match (pos, forward) {
        (Some(p), true) => inputs[(p + 1) % inputs.len()],
        (Some(p), false) => inputs[(p + inputs.len() - 1) % inputs.len()],
        (None, true) => inputs[0],
        (None, false) => *inputs.last().unwrap(),
    };
    let f = &screen.fields[next];
    screen.cursor_row = f.row;
    screen.cursor_col = f.col;
}

fn end_of_field(screen: &mut Screen) {
    let Some(idx) = screen.active_field() else {
        return;
    };
    let text = screen.field_text(idx);
    let f = &screen.fields[idx];
    let trimmed = text.trim_end();
    let end_off = trimmed.chars().count().min(f.length as usize);
    let col = f.col as u16 + end_off as u16;
    // Place after last char, or last cell if full.
    let max_col = f.col as u16 + f.length - 1;
    screen.cursor_col = col.min(max_col) as u8;
}

fn field_exit(screen: &mut Screen) {
    // Clear from cursor to end of field, then next field.
    if let Some(idx) = screen.active_field() {
        let field = screen.fields[idx].clone();
        if let Some(off) = field.offset_in_field(screen.cursor_col) {
            for i in off..field.length as usize {
                screen.set_field_char(idx, i, ' ');
            }
            screen.fields[idx].mdt = true;
        }
    }
    next_field(screen, true);
}

/// Build outbound AID response.
///
/// Normal field AIDs use GDS opcode Put/Get (`0x03`) — matching tn5250j / lib5250.
/// (Query Reply and Cancel Invite use other opcodes; see `proto5250::query`.)
pub fn build_aid_record(screen: &Screen, aid: u8) -> Record {
    let payload = build_aid_payload(screen, aid);
    debug!(aid = %aid_name(aid), bytes = payload.len(), "outbound AID");
    Record {
        flags: 0,
        opcode: OPCODE_PUT_GET,
        payload,
    }
}

pub fn build_aid_payload(screen: &Screen, aid: u8) -> Vec<u8> {
    let mut payload = vec![screen.cursor_row, screen.cursor_col, aid];
    let include_all = screen.read_mode == ReadMode::Input;
    for field in &screen.fields {
        if field.protected {
            continue;
        }
        if !include_all && !field.mdt {
            continue;
        }
        // SBA to content start (server mapper also accepts attr col).
        payload.push(ORDER_SBA);
        payload.push(field.row);
        payload.push(field.col);
        let text = {
            let mut s = String::new();
            for i in 0..field.length {
                let col = field.col as u16 + i;
                if let Some(cell) = screen.get(field.row, col as u8) {
                    s.push(cell.ch);
                } else {
                    s.push(' ');
                }
            }
            s
        };
        // Trailing spaces → often sent as-is; trim trailing nulls/spaces for MDT style.
        let trimmed = text.trim_end_matches([' ', '\0']);
        let enc = encode_cp(trimmed, screen.codepage);
        payload.extend_from_slice(&enc.bytes);
    }
    payload
}

pub fn lock_after_send(screen: &mut Screen) {
    screen.keyboard = KeyboardState::Locked;
    screen.read_mode = ReadMode::None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::Field;
    use proto5250::{ffw_alpha_upper, ffw_numeric_only, CodePage, AID_F12, ATTR_GREEN_UNDERSCORE};

    fn screen_with_field(numeric: bool) -> Screen {
        let mut s = Screen::new(80, 24, CodePage::Cp273);
        s.keyboard = KeyboardState::Unlocked;
        s.read_mode = ReadMode::Mdt;
        let ffw = if numeric {
            ffw_numeric_only()
        } else {
            ffw_alpha_upper()
        };
        let idx = s
            .try_add_field(Field {
                row: 3,
                col: 27,
                attr_col: 26,
                length: 10,
                ffw,
                fcw: vec![],
                attr: ATTR_GREEN_UNDERSCORE,
                mdt: false,
                protected: false,
            })
            .unwrap();
        for i in 0..10 {
            s.set_field_char(idx, i, ' ');
        }
        s.cursor_row = 3;
        s.cursor_col = 27;
        s
    }

    #[test]
    fn type_and_mdt() {
        let mut s = screen_with_field(false);
        assert!(matches!(
            handle_key(&mut s, KeyEvent::Char('a')),
            InputAction::Redraw
        ));
        assert_eq!(s.get(3, 27).unwrap().ch, 'A'); // monocase
        assert!(s.fields[0].mdt);
    }

    #[test]
    fn numeric_rejects_letter() {
        let mut s = screen_with_field(true);
        handle_key(&mut s, KeyEvent::Char('x'));
        assert_eq!(s.keyboard, KeyboardState::Error);
        assert_eq!(s.get(3, 27).unwrap().ch, ' ');
    }

    #[test]
    fn unencodable_character_is_rejected_without_writing() {
        for codepage in [CodePage::Cp273, CodePage::Cp37] {
            let mut s = screen_with_field(false);
            s.codepage = codepage;
            s.fields[0].ffw = [0; 2]; // unrestricted alphanumeric field
            handle_key(&mut s, KeyEvent::Char('€'));
            assert_eq!(s.keyboard, KeyboardState::Error);
            assert_eq!(s.get(3, 27).unwrap().ch, ' ');
            assert_eq!(s.cursor_col, 27);
            assert!(!s.fields[0].mdt);
        }
    }

    #[test]
    fn aid_uses_put_get_opcode() {
        let s = screen_with_field(false);
        let rec = build_aid_record(&s, AID_ENTER);
        assert_eq!(rec.opcode, OPCODE_PUT_GET);
        assert_eq!(rec.payload[2], AID_ENTER);
    }

    #[test]
    fn aid_payload_contains_sba() {
        let mut s = screen_with_field(false);
        handle_key(&mut s, KeyEvent::Char('A'));
        handle_key(&mut s, KeyEvent::Char('B'));
        let payload = build_aid_payload(&s, AID_ENTER);
        assert_eq!(&payload[..3], &[3, 29, AID_ENTER]); // cursor advanced twice
        assert_eq!(payload[3], ORDER_SBA);
        assert_eq!(&payload[4..6], &[3, 27]);
    }

    #[test]
    fn function_keys() {
        assert_eq!(function_aid(1, false), Some(AID_F1));
        assert_eq!(function_aid(12, false), Some(AID_F12));
        assert_eq!(function_aid(1, true), Some(0xB1));
    }
}
