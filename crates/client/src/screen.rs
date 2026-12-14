//! Screen buffer: cells, fields, cursor, keyboard state (pure logic).

use proto5250::{
    encode_cp, ffw, CodePage, ATTR_BLUE, ATTR_GREEN, ATTR_GREEN_REVERSE, ATTR_GREEN_UNDERSCORE,
    ATTR_NON_DISPLAY, ATTR_RED, ATTR_WHITE,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadMode {
    None,
    Mdt,
    Input,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyboardState {
    Unlocked,
    Locked,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
    pub attr: u8,
    /// Raw presentation-space byte (attribute or EBCDIC) for Read Screen Immediate.
    pub raw: u8,
    pub field: Option<usize>,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            ch: ' ',
            attr: ATTR_GREEN,
            raw: 0x40, // EBCDIC space
            field: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// Content start row (1-based).
    pub row: u8,
    /// Content start column (1-based).
    pub col: u8,
    /// Leading attribute column (content_col - 1).
    pub attr_col: u8,
    pub length: u16,
    pub ffw: [u8; 2],
    pub fcw: Vec<u8>,
    pub attr: u8,
    pub mdt: bool,
    pub protected: bool,
}

impl Field {
    pub fn monocase(&self) -> bool {
        self.ffw[1] & ffw::FFW_MONOCASE != 0
    }

    pub fn shift(&self) -> u8 {
        self.ffw[0] & 0x07
    }

    pub fn accepts_char(&self, ch: char) -> bool {
        if self.protected {
            return false;
        }
        match self.shift() {
            ffw::FFW_SHIFT_NUMERIC_ONLY => {
                ch.is_ascii_digit() || ch == '.' || ch == ',' || ch == ' '
            }
            ffw::FFW_SHIFT_SIGNED_NUMERIC => {
                ch.is_ascii_digit() || ch == '+' || ch == '-' || ch == '.' || ch == ',' || ch == ' '
            }
            0x01 => ch.is_ascii_alphabetic() || ch == ' ', // alpha only
            0x02 => ch.is_ascii_alphanumeric() || " .,+-".contains(ch), // numeric shift
            0x05 => ch.is_ascii_digit(),                   // digits only
            _ => true,                                     // alphanumeric
        }
    }

    pub fn contains_pos(&self, row: u8, col: u8) -> bool {
        row == self.row && col >= self.col && (col as u16) < (self.col as u16 + self.length)
    }

    pub fn offset_in_field(&self, col: u8) -> Option<usize> {
        if col < self.col {
            return None;
        }
        let off = (col - self.col) as usize;
        if off < self.length as usize {
            Some(off)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone)]
pub struct Screen {
    pub cols: u32,
    pub rows: u32,
    pub cells: Vec<Cell>,
    pub fields: Vec<Field>,
    pub cursor_row: u8,
    pub cursor_col: u8,
    pub keyboard: KeyboardState,
    pub insert_mode: bool,
    pub read_mode: ReadMode,
    pub error_text: String,
    pub warning_text: String,
    pub codepage: CodePage,
    /// Current buffer address while parsing (1-based).
    pub addr_row: u8,
    pub addr_col: u8,
    /// RFC 1205 §5.2: WTD CC2 leave-cursor — skip IC after unlock.
    pub leave_cursor: bool,
    /// Last Save Screen image we returned (ESC Restore + body), for local restore.
    pub saved_image: Option<Vec<u8>>,
    /// Message-waiting indicator (GDS opcodes 0x0B / 0x0C).
    pub message_waiting: bool,
    /// Operator error line from SOH (1-based row); 0 = host default.
    pub error_line: u8,
}

impl Screen {
    pub fn new(cols: u32, rows: u32, codepage: CodePage) -> Self {
        let n = (cols * rows) as usize;
        Self {
            cols,
            rows,
            cells: vec![Cell::default(); n],
            fields: Vec::new(),
            cursor_row: 1,
            cursor_col: 1,
            keyboard: KeyboardState::Locked,
            insert_mode: false,
            read_mode: ReadMode::None,
            error_text: String::new(),
            warning_text: String::new(),
            codepage,
            addr_row: 1,
            addr_col: 1,
            leave_cursor: false,
            saved_image: None,
            message_waiting: false,
            error_line: 0,
        }
    }

    pub fn clear(&mut self) {
        for c in &mut self.cells {
            *c = Cell::default();
        }
        self.fields.clear();
        self.cursor_row = 1;
        self.cursor_col = 1;
        self.addr_row = 1;
        self.addr_col = 1;
        self.error_text.clear();
        self.warning_text.clear();
        self.read_mode = ReadMode::None;
        self.leave_cursor = false;
        self.error_line = 0;
    }

    /// Clear Format Table: drop fields/MDT links; keep presentation characters.
    pub fn clear_format_table(&mut self) {
        self.fields.clear();
        for c in &mut self.cells {
            c.field = None;
        }
        self.read_mode = ReadMode::None;
    }

    /// Resize presentation space (Clear Unit Alternate). Contents cleared.
    pub fn resize(&mut self, cols: u32, rows: u32) {
        self.cols = cols.max(1);
        self.rows = rows.max(1);
        self.cells = vec![Cell::default(); (self.cols * self.rows) as usize];
        self.fields.clear();
        self.cursor_row = 1;
        self.cursor_col = 1;
        self.addr_row = 1;
        self.addr_col = 1;
        self.error_text.clear();
        self.warning_text.clear();
        self.read_mode = ReadMode::None;
        self.leave_cursor = false;
        self.error_line = 0;
    }

    /// Flat EBCDIC/attribute buffer for Read Screen Immediate (rows×cols).
    pub fn read_screen_ebcdic(&self) -> Vec<u8> {
        self.cells.iter().map(|c| c.raw).collect()
    }

    /// Roll lines inside [top, bottom] inclusive (1-based).
    /// Positive `lines` = roll up (content moves toward top); negative = roll down.
    pub fn roll(&mut self, top: u8, bottom: u8, lines: i32) {
        if lines == 0 || top == 0 || bottom == 0 || top > bottom {
            return;
        }
        let top = (top as u32).min(self.rows);
        let bottom = (bottom as u32).min(self.rows);
        if top == 0 || bottom < top {
            return;
        }
        let height = (bottom - top + 1) as i32;
        let cols = self.cols as usize;
        let start = ((top - 1) * self.cols) as usize;
        let end = (bottom * self.cols) as usize;
        let region = self.cells[start..end].to_vec();
        // Positive lines: roll up — row r takes from r+lines; blanks at bottom.
        for r in 0..(height as usize) {
            let src = r as i32 + lines;
            for c in 0..cols {
                let dst_i = start + r * cols + c;
                if src >= 0 && src < height {
                    let src_i = (src as usize) * cols + c;
                    self.cells[dst_i] = region[src_i].clone();
                } else {
                    self.cells[dst_i] = Cell::default();
                }
            }
        }
        let _ = end;
    }

    /// Serialize a restore-able image: ESC Restore + rows/cols + cells (u32 char BE + attr).
    pub fn build_save_image(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(4 + self.cells.len() * 5);
        out.extend_from_slice(&[
            proto5250::ESC,
            proto5250::CMD_RESTORE_SCREEN,
            self.rows as u8,
            self.cols as u8,
        ]);
        for cell in &self.cells {
            out.extend_from_slice(&(cell.ch as u32).to_be_bytes());
            out.push(cell.attr);
        }
        out.extend_from_slice(&(self.fields.len() as u16).to_be_bytes());
        for f in &self.fields {
            out.push(f.row);
            out.push(f.col);
            out.push(f.attr_col);
            out.extend_from_slice(&f.length.to_be_bytes());
            out.extend_from_slice(&f.ffw);
            out.push(f.attr);
            out.push(u8::from(f.mdt));
            out.push(u8::from(f.protected));
        }
        out.push(self.cursor_row);
        out.push(self.cursor_col);
        out
    }

    pub fn restore_save_image(&mut self, image: &[u8]) -> Result<(), String> {
        if image.len() < 4
            || image[0] != proto5250::ESC
            || image[1] != proto5250::CMD_RESTORE_SCREEN
        {
            return Err("not a restore image".into());
        }
        let rows = image[2] as u32;
        let cols = image[3] as u32;
        if rows == 0 || cols == 0 || rows > 27 || cols > 132 {
            return Err("invalid dimensions".into());
        }
        let n = (rows * cols) as usize;
        let mut i = 4usize;
        if image.len() < i + n * 5 + 2 {
            return Err("truncated cell data".into());
        }
        self.resize(cols, rows);
        for idx in 0..n {
            let ch = u32::from_be_bytes([image[i], image[i + 1], image[i + 2], image[i + 3]]);
            let ch = char::from_u32(ch).unwrap_or(' ');
            let attr = image[i + 4];
            self.cells[idx].ch = ch;
            self.cells[idx].attr = attr;
            // Prefer attribute byte when cell looks like an attr marker.
            self.cells[idx].raw = if ch == ' ' && (0x20..=0x3F).contains(&attr) {
                attr
            } else {
                encode_cp(&ch.to_string(), self.codepage)
                    .bytes
                    .first()
                    .copied()
                    .unwrap_or(0x40)
            };
            i += 5;
        }
        if i + 2 > image.len() {
            return Err("truncated field count".into());
        }
        let nfields = u16::from_be_bytes([image[i], image[i + 1]]) as usize;
        i += 2;
        for _ in 0..nfields {
            if i + 10 > image.len() {
                return Err("truncated field".into());
            }
            let field = Field {
                row: image[i],
                col: image[i + 1],
                attr_col: image[i + 2],
                length: u16::from_be_bytes([image[i + 3], image[i + 4]]),
                ffw: [image[i + 5], image[i + 6]],
                fcw: vec![],
                attr: image[i + 7],
                mdt: image[i + 8] != 0,
                protected: image[i + 9] != 0,
            };
            i += 10;
            self.try_add_field(field)?;
        }
        if i + 2 <= image.len() {
            self.cursor_row = image[i].clamp(1, rows as u8);
            self.cursor_col = image[i + 1].clamp(1, cols as u8);
        }
        Ok(())
    }

    pub fn idx(&self, row: u8, col: u8) -> Option<usize> {
        if row == 0 || col == 0 {
            return None;
        }
        let r = (row as u32).saturating_sub(1);
        let c = (col as u32).saturating_sub(1);
        if r >= self.rows || c >= self.cols {
            return None;
        }
        Some((r * self.cols + c) as usize)
    }

    pub fn get(&self, row: u8, col: u8) -> Option<&Cell> {
        self.idx(row, col).map(|i| &self.cells[i])
    }

    pub fn get_mut(&mut self, row: u8, col: u8) -> Option<&mut Cell> {
        self.idx(row, col).map(|i| &mut self.cells[i])
    }

    pub fn set_addr(&mut self, row: u8, col: u8) {
        self.addr_row = row.max(1).min(self.rows as u8);
        self.addr_col = col.max(1).min(self.cols as u8);
    }

    pub fn advance_addr(&mut self) {
        if self.addr_col as u32 >= self.cols {
            self.addr_col = 1;
            if (self.addr_row as u32) < self.rows {
                self.addr_row += 1;
            }
        } else {
            self.addr_col += 1;
        }
    }

    pub fn write_attr_byte(&mut self, attr: u8) {
        if let Some(cell) = self.get_mut(self.addr_row, self.addr_col) {
            cell.ch = ' ';
            cell.attr = attr;
            cell.raw = attr;
            cell.field = None;
        }
        self.advance_addr();
    }

    pub fn reset_all_mdt(&mut self) {
        for f in &mut self.fields {
            f.mdt = false;
        }
    }

    pub fn field_at(&self, row: u8, col: u8) -> Option<usize> {
        self.fields.iter().position(|f| f.contains_pos(row, col))
    }

    pub fn active_field(&self) -> Option<usize> {
        self.field_at(self.cursor_row, self.cursor_col)
    }

    pub fn field_text(&self, field_idx: usize) -> String {
        let f = &self.fields[field_idx];
        let mut s = String::with_capacity(f.length as usize);
        for i in 0..f.length {
            let col = f.col as u16 + i;
            if let Some(cell) = self.get(f.row, col as u8) {
                s.push(cell.ch);
            } else {
                s.push(' ');
            }
        }
        s
    }

    pub fn set_field_char(&mut self, field_idx: usize, offset: usize, ch: char) {
        let f = &self.fields[field_idx];
        if offset >= f.length as usize {
            return;
        }
        let col = f.col as u16 + offset as u16;
        let attr = f.attr;
        let codepage = self.codepage;
        let raw = encode_cp(&ch.to_string(), codepage)
            .bytes
            .first()
            .copied()
            .unwrap_or(0x40);
        if let Some(cell) = self.get_mut(f.row, col as u8) {
            cell.ch = ch;
            cell.attr = attr;
            cell.raw = raw;
            cell.field = Some(field_idx);
        }
    }

    pub fn link_field_cells(&mut self, field_idx: usize) {
        let f = self.fields[field_idx].clone();
        for i in 0..f.length {
            let col = f.col as u16 + i;
            if let Some(cell) = self.get_mut(f.row, col as u8) {
                cell.field = Some(field_idx);
                if is_nondisplay(f.attr) {
                    cell.attr = f.attr;
                }
            }
        }
        // Place attribute at attr_col
        if let Some(cell) = self.get_mut(f.row, f.attr_col) {
            cell.attr = f.attr;
            cell.raw = f.attr;
            cell.ch = ' ';
            cell.field = None;
        }
    }

    pub fn try_add_field(&mut self, field: Field) -> Result<usize, String> {
        // This terminal represents each input field on a single row.
        if field.row == 0
            || field.row as u32 > self.rows
            || field.col == 0
            || field.length == 0
            || field.col as u32 + field.length as u32 > self.cols + 1
            || self
                .fields
                .iter()
                .any(|f| f.contains_pos(field.row, field.col) || field.contains_pos(f.row, f.col))
        {
            return Err("invalid or overlapping field".into());
        }
        let idx = self.fields.len();
        self.fields.push(field);
        self.link_field_cells(idx);
        Ok(idx)
    }

    pub fn load_test_pattern(&mut self) {
        self.clear();
        self.keyboard = KeyboardState::Unlocked;
        let printable: Vec<char> = (0x20u8..=0x7Eu8).map(|b| b as char).collect();
        let attrs = [
            ATTR_GREEN,
            ATTR_WHITE,
            ATTR_RED,
            ATTR_BLUE,
            ATTR_GREEN_UNDERSCORE,
            ATTR_GREEN_REVERSE,
            0x30, // turquoise-ish
            0x32, // yellow-ish
            0x38, // pink-ish
            ATTR_NON_DISPLAY,
        ];
        let mut pi = 0usize;
        for r in 1..=self.rows.min(24) {
            for c in 1..=self.cols.min(80) {
                let ch = printable[pi % printable.len()];
                pi += 1;
                let attr = attrs[(r as usize + c as usize) % attrs.len()];
                if let Some(cell) = self.get_mut(r as u8, c as u8) {
                    cell.ch = ch;
                    cell.attr = attr;
                }
            }
        }
        // Label row 1
        let label = "OPEN5250 — TEST PATTERN 24x80";
        for (i, ch) in label.chars().enumerate() {
            if let Some(cell) = self.get_mut(1, (i + 2) as u8) {
                cell.ch = ch;
                cell.attr = ATTR_WHITE;
            }
        }
        self.cursor_row = 2;
        self.cursor_col = 1;
    }
}

pub fn is_nondisplay(attr: u8) -> bool {
    (attr & 0x07) == 0x07 || attr == ATTR_NON_DISPLAY
}

pub fn is_underscore(attr: u8) -> bool {
    (attr & 0x04) != 0 && !is_nondisplay(attr)
}

pub fn is_reverse(attr: u8) -> bool {
    (attr & 0x01) != 0 && !is_nondisplay(attr)
}

/// Map attribute nibble/color bits to a palette index name.
pub fn attr_color_key(attr: u8) -> &'static str {
    // Classic 5250 color encoding on colour terminals (simplified).
    match attr & 0x3E {
        0x20 | 0x24 | 0x21 | 0x25 => "green",
        0x22 | 0x26 | 0x23 => "white",
        0x28 | 0x29 | 0x2C | 0x2D => "red",
        0x30 | 0x34 | 0x31 => "turquoise",
        0x32 | 0x36 | 0x33 => "yellow",
        0x38 | 0x3C | 0x39 => "pink",
        0x3A | 0x3E | 0x3B => "blue",
        _ => "green",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_and_write() {
        let mut s = Screen::new(80, 24, CodePage::Cp273);
        s.set_addr(1, 1);
        s.write_attr_byte(ATTR_GREEN);
        if let Some(cell) = s.get_mut(1, 2) {
            cell.ch = 'A';
            cell.attr = ATTR_GREEN;
        }
        assert_eq!(s.get(1, 1).unwrap().attr, ATTR_GREEN);
        assert_eq!(s.addr_col, 2);
    }

    #[test]
    fn field_contains() {
        let f = Field {
            row: 3,
            col: 27,
            attr_col: 26,
            length: 10,
            ffw: [0x40, 0x00],
            fcw: vec![],
            attr: ATTR_GREEN_UNDERSCORE,
            mdt: false,
            protected: false,
        };
        assert!(f.contains_pos(3, 27));
        assert!(f.contains_pos(3, 36));
        assert!(!f.contains_pos(3, 37));
        assert!(!f.contains_pos(4, 27));
    }
}
