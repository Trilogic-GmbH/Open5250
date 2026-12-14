//! Detect clickable hotspots on the 5250 screen (C-001 minimal).

use proto5250::{AID_ENTER, AID_F1};

use crate::screen::Screen;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hotspot {
    pub row: u8,
    pub col_start: u8,
    pub col_end: u8,
    pub aid: u8,
    pub label: String,
}

/// Scan visible screen text for `Fn=…` / `PFn` patterns and single-digit menu choices.
pub fn find_hotspots(screen: &Screen) -> Vec<Hotspot> {
    let mut out = Vec::new();
    for row in 1..=screen.rows as u8 {
        let line = row_text(screen, row);
        // F3=Ende / PF12=…
        for (cap_start, digits, rest_start) in find_fn_patterns(&line) {
            let col_start = (cap_start + 1) as u8;
            let col_end = (rest_start.min(line.len()) + 1) as u8;
            if let Ok(n) = digits.parse::<u8>() {
                if let Some(aid) = fn_aid(n) {
                    out.push(Hotspot {
                        row,
                        col_start,
                        col_end: col_end.max(col_start + 1),
                        aid,
                        label: format!("F{n}"),
                    });
                }
            }
        }
        // Leading menu number " 1." or "1=" at start of a run of digits then separator
        for (start, n) in find_menu_numbers(&line) {
            out.push(Hotspot {
                row,
                col_start: (start + 1) as u8,
                col_end: (start + 1 + n.to_string().len()) as u8,
                aid: AID_ENTER, // selection is typed; caller may type digit+Enter
                label: n.to_string(),
            });
        }
    }
    out
}

pub fn hotspot_at(hotspots: &[Hotspot], row: u8, col: u8) -> Option<&Hotspot> {
    hotspots
        .iter()
        .find(|h| h.row == row && col >= h.col_start && col < h.col_end)
}

fn row_text(screen: &Screen, row: u8) -> String {
    let mut s = String::with_capacity(screen.cols as usize);
    for col in 1..=screen.cols as u8 {
        let ch = screen
            .get(row, col)
            .filter(|c| !crate::screen::is_nondisplay(c.attr))
            .map(|c| c.ch)
            .unwrap_or(' ');
        s.push(ch);
    }
    s
}

fn fn_aid(n: u8) -> Option<u8> {
    if (1..=12).contains(&n) {
        Some(AID_F1.wrapping_add(n - 1))
    } else if (13..=24).contains(&n) {
        Some(0xB0 + (n - 12))
    } else {
        None
    }
}

/// Returns (byte_index of 'F'/'P', digits string, index after digits).
fn find_fn_patterns(line: &str) -> Vec<(usize, String, usize)> {
    let chars: Vec<char> = line.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let is_pf =
            chars[i] == 'P' && i + 1 < chars.len() && (chars[i + 1] == 'F' || chars[i + 1] == 'f');
        let is_f = chars[i] == 'F' || chars[i] == 'f';
        if is_pf || is_f {
            let start = i;
            let mut j = if is_pf { i + 2 } else { i + 1 };
            let digit_start = j;
            while j < chars.len() && chars[j].is_ascii_digit() {
                j += 1;
            }
            if j > digit_start
                && j < chars.len()
                && (chars[j] == '=' || chars[j] == '-' || chars[j] == ' ')
            {
                let digits: String = chars[digit_start..j].iter().collect();
                out.push((start, digits, j));
                i = j;
                continue;
            }
        }
        i += 1;
    }
    out
}

fn find_menu_numbers(line: &str) -> Vec<(usize, u8)> {
    let chars: Vec<char> = line.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let start = i;
            let mut j = i;
            while j < chars.len() && chars[j].is_ascii_digit() {
                j += 1;
            }
            if j < chars.len() && (chars[j] == '.' || chars[j] == '=') {
                let num: String = chars[start..j].iter().collect();
                if let Ok(n) = num.parse::<u8>() {
                    if (1..=99).contains(&n) {
                        // Only treat as menu if preceded by start or spaces
                        if start == 0 || chars[..start].iter().all(|c| c.is_whitespace()) {
                            out.push((start, n));
                        }
                    }
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use proto5250::CodePage;

    #[test]
    fn detects_f3_ende() {
        let mut s = Screen::new(80, 24, CodePage::Cp273);
        let text = "F3=Ende   F12=Abbrechen";
        for (i, ch) in text.chars().enumerate() {
            if let Some(cell) = s.get_mut(23, (i + 1) as u8) {
                cell.ch = ch;
            }
        }
        let hs = find_hotspots(&s);
        assert!(hs.iter().any(|h| h.label == "F3" && h.aid == AID_F1 + 2));
        assert!(hs.iter().any(|h| h.label == "F12"));
    }
}
