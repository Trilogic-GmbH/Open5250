//! Screen selection, copy, and field-aware paste (C-003 / C-004 minimal).

use crate::input::{next_field_for_paste, type_char_for_paste};
use crate::screen::{KeyboardState, Screen};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellPos {
    pub row: u8,
    pub col: u8,
}

#[derive(Debug, Clone, Default)]
pub struct Selection {
    pub anchor: Option<CellPos>,
    pub focus: Option<CellPos>,
}

impl Selection {
    pub fn clear(&mut self) {
        self.anchor = None;
        self.focus = None;
    }

    pub fn is_active(&self) -> bool {
        self.anchor.is_some() && self.focus.is_some()
    }

    pub fn set_range(&mut self, a: CellPos, b: CellPos) {
        self.anchor = Some(a);
        self.focus = Some(b);
    }

    /// Inclusive rectangle bounds (1-based).
    pub fn rect(&self) -> Option<(u8, u8, u8, u8)> {
        let a = self.anchor?;
        let b = self.focus?;
        Some((
            a.row.min(b.row),
            a.col.min(b.col),
            a.row.max(b.row),
            a.col.max(b.col),
        ))
    }
}

/// Extract selected text as lines (rectangular).
pub fn copy_rect_text(screen: &Screen, sel: &Selection) -> String {
    let Some((r0, c0, r1, c1)) = sel.rect() else {
        return String::new();
    };
    let mut lines = Vec::new();
    for row in r0..=r1 {
        let mut line = String::new();
        for col in c0..=c1 {
            let ch = screen.get(row, col).map(|c| c.ch).unwrap_or(' ');
            // Skip non-display as spaces for copy safety (O-020 related).
            if crate::screen::is_nondisplay(screen.get(row, col).map(|c| c.attr).unwrap_or(0)) {
                line.push(' ');
            } else {
                line.push(ch);
            }
        }
        lines.push(line.trim_end().to_string());
    }
    lines.join("\n")
}

/// Copy whole screen (visible chars) when no selection.
pub fn copy_screen_text(screen: &Screen) -> String {
    let mut lines = Vec::new();
    for row in 1..=screen.rows as u8 {
        let mut line = String::new();
        for col in 1..=screen.cols as u8 {
            let cell = screen.get(row, col);
            let ch = cell.map(|c| c.ch).unwrap_or(' ');
            let attr = cell.map(|c| c.attr).unwrap_or(0);
            if crate::screen::is_nondisplay(attr) {
                line.push(' ');
            } else {
                line.push(ch);
            }
        }
        lines.push(line.trim_end().to_string());
    }
    lines.join("\n")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasteReport {
    Ok { written: usize },
    Partial { written: usize, message: String },
}

/// Field-aware paste: Tab → next field, newline → next field; stop on type violations.
pub fn paste_into_fields(screen: &mut Screen, text: &str) -> PasteReport {
    if screen.keyboard != KeyboardState::Unlocked {
        return PasteReport::Partial {
            written: 0,
            message: "Tastatur gesperrt — Einfügen abgebrochen.".into(),
        };
    }
    let mut written = 0usize;
    for ch in text.chars() {
        match ch {
            '\t' | '\n' | '\r' => {
                if ch == '\r' {
                    continue;
                }
                next_field_for_paste(screen, true);
            }
            c if !c.is_control() => {
                if !type_char_for_paste(screen, c) {
                    return PasteReport::Partial {
                        written,
                        message: format!("Feldverletzung bei '{c}' nach {written} Zeichen."),
                    };
                }
                written += 1;
            }
            _ => {}
        }
    }
    PasteReport::Ok { written }
}

/// Best-effort system clipboard (optional dependency).
pub fn clipboard_set(text: &str) -> Result<(), String> {
    arboard::Clipboard::new()
        .and_then(|mut c| c.set_text(text.to_string()))
        .map_err(|e| e.to_string())
}

pub fn clipboard_get() -> Result<String, String> {
    arboard::Clipboard::new()
        .and_then(|mut c| c.get_text())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::Field;
    use proto5250::{ffw_numeric_only, CodePage, ATTR_GREEN_UNDERSCORE};

    fn screen_with_fields() -> Screen {
        let mut s = Screen::new(80, 24, CodePage::Cp273);
        let f1 = Field {
            row: 3,
            col: 27,
            attr_col: 26,
            length: 10,
            ffw: ffw_numeric_only(),
            fcw: vec![],
            attr: ATTR_GREEN_UNDERSCORE,
            mdt: false,
            protected: false,
        };
        let f2 = Field {
            row: 4,
            col: 27,
            attr_col: 26,
            length: 7,
            ffw: ffw_numeric_only(),
            fcw: vec![],
            attr: ATTR_GREEN_UNDERSCORE,
            mdt: false,
            protected: false,
        };
        s.try_add_field(f1).unwrap();
        s.try_add_field(f2).unwrap();
        s.cursor_row = 3;
        s.cursor_col = 27;
        s.keyboard = KeyboardState::Unlocked;
        s
    }

    #[test]
    fn paste_tabs_across_fields() {
        let mut s = screen_with_fields();
        let report = paste_into_fields(&mut s, "4711\t5");
        assert_eq!(
            report,
            PasteReport::Ok { written: 5 },
            "fields0={:?} fields1={:?} cursor={}/{}",
            s.field_text(0),
            s.field_text(1),
            s.cursor_row,
            s.cursor_col
        );
        assert_eq!(s.field_text(0).replace(' ', "").trim(), "4711");
        assert_eq!(s.field_text(1).replace(' ', "").trim(), "5");
    }

    #[test]
    fn copy_rect() {
        let mut s = Screen::new(80, 24, CodePage::Cp273);
        for (i, ch) in "ABCD".chars().enumerate() {
            s.get_mut(1, (i + 1) as u8).unwrap().ch = ch;
        }
        let mut sel = Selection::default();
        sel.set_range(CellPos { row: 1, col: 1 }, CellPos { row: 1, col: 4 });
        assert_eq!(copy_rect_text(&s, &sel), "ABCD");
    }
}
