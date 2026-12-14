//! Connection dialog (GUI form for host/port/terminal/codepage).

use crate::config::ConnectionConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectField {
    Host,
    Port,
    Terminal,
    Codepage,
    Device,
    ConnectBtn,
    TestBtn,
}

const FIELD_ORDER: &[ConnectField] = &[
    ConnectField::Host,
    ConnectField::Port,
    ConnectField::Terminal,
    ConnectField::Codepage,
    ConnectField::Device,
    ConnectField::ConnectBtn,
    ConnectField::TestBtn,
];

const TERMINALS: &[&str] = &["IBM-3179-2", "IBM-3477-FC"];
const CODEPAGES: &[u16] = &[273, 37];

#[derive(Debug, Clone)]
pub struct ConnectForm {
    pub host: String,
    pub port: String,
    pub terminal_idx: usize,
    pub codepage_idx: usize,
    pub device: String,
    pub focus: ConnectField,
    pub caret: usize,
    pub error: String,
}

impl ConnectForm {
    pub fn from_config(c: &ConnectionConfig) -> Self {
        let terminal_idx = TERMINALS
            .iter()
            .position(|t| *t == c.terminal_type.as_str())
            .unwrap_or(0);
        let codepage_idx = CODEPAGES.iter().position(|p| *p == c.codepage).unwrap_or(0);
        let host = c.host.clone();
        let caret = host.chars().count();
        Self {
            host,
            port: c.port.to_string(),
            terminal_idx,
            codepage_idx,
            device: c.device_name.clone().unwrap_or_default(),
            focus: ConnectField::Host,
            caret,
            error: String::new(),
        }
    }

    pub fn terminal_type(&self) -> &'static str {
        TERMINALS[self.terminal_idx.min(TERMINALS.len() - 1)]
    }

    pub fn codepage(&self) -> u16 {
        CODEPAGES[self.codepage_idx.min(CODEPAGES.len() - 1)]
    }

    pub fn to_connection_config(&self) -> Result<ConnectionConfig, String> {
        let host = self.host.trim().to_string();
        if host.is_empty() {
            return Err("Host fehlt.".into());
        }
        let port: u16 = self
            .port
            .trim()
            .parse()
            .map_err(|_| "Port muss eine Zahl 1–65535 sein.".to_string())?;
        if port == 0 {
            return Err("Port muss eine Zahl 1–65535 sein.".into());
        }
        let device = self.device.trim();
        Ok(ConnectionConfig {
            host,
            port,
            terminal_type: self.terminal_type().to_string(),
            codepage: self.codepage(),
            device_name: if device.is_empty() {
                None
            } else {
                Some(device.to_string())
            },
        })
    }

    fn focused_text_mut(&mut self) -> Option<&mut String> {
        match self.focus {
            ConnectField::Host => Some(&mut self.host),
            ConnectField::Port => Some(&mut self.port),
            ConnectField::Device => Some(&mut self.device),
            _ => None,
        }
    }

    fn sync_caret_to_end(&mut self) {
        let len = match self.focus {
            ConnectField::Host => self.host.chars().count(),
            ConnectField::Port => self.port.chars().count(),
            ConnectField::Device => self.device.chars().count(),
            _ => 0,
        };
        self.caret = len;
    }

    pub fn focus_next(&mut self, reverse: bool) {
        let idx = FIELD_ORDER
            .iter()
            .position(|f| *f == self.focus)
            .unwrap_or(0);
        let next = if reverse {
            if idx == 0 {
                FIELD_ORDER.len() - 1
            } else {
                idx - 1
            }
        } else {
            (idx + 1) % FIELD_ORDER.len()
        };
        self.focus = FIELD_ORDER[next];
        self.sync_caret_to_end();
        self.error.clear();
    }

    pub fn cycle_choice(&mut self, forward: bool) {
        match self.focus {
            ConnectField::Terminal => {
                if forward {
                    self.terminal_idx = (self.terminal_idx + 1) % TERMINALS.len();
                } else {
                    self.terminal_idx = (self.terminal_idx + TERMINALS.len() - 1) % TERMINALS.len();
                }
            }
            ConnectField::Codepage => {
                if forward {
                    self.codepage_idx = (self.codepage_idx + 1) % CODEPAGES.len();
                } else {
                    self.codepage_idx = (self.codepage_idx + CODEPAGES.len() - 1) % CODEPAGES.len();
                }
            }
            _ => {}
        }
    }

    pub fn insert_char(&mut self, ch: char) {
        if self.focus == ConnectField::Port && !ch.is_ascii_digit() {
            return;
        }
        let caret = self.caret;
        let Some(text) = self.focused_text_mut() else {
            return;
        };
        if text.chars().count() >= 64 {
            return;
        }
        let byte_idx = text
            .char_indices()
            .nth(caret)
            .map(|(i, _)| i)
            .unwrap_or(text.len());
        text.insert(byte_idx, ch);
        self.caret = caret + 1;
        self.error.clear();
    }

    pub fn backspace(&mut self) {
        let caret = self.caret;
        if caret == 0 {
            return;
        }
        let Some(text) = self.focused_text_mut() else {
            return;
        };
        if let Some((byte_idx, _)) = text.char_indices().nth(caret - 1) {
            text.remove(byte_idx);
            self.caret = caret - 1;
        }
        self.error.clear();
    }

    pub fn delete_forward(&mut self) {
        let caret = self.caret;
        let Some(text) = self.focused_text_mut() else {
            return;
        };
        if let Some((byte_idx, _)) = text.char_indices().nth(caret) {
            text.remove(byte_idx);
        }
        self.error.clear();
    }

    pub fn move_caret(&mut self, delta: isize) {
        let len = match self.focus {
            ConnectField::Host => self.host.chars().count(),
            ConnectField::Port => self.port.chars().count(),
            ConnectField::Device => self.device.chars().count(),
            _ => return,
        };
        if delta < 0 {
            self.caret = self.caret.saturating_sub((-delta) as usize);
        } else {
            self.caret = (self.caret + delta as usize).min(len);
        }
    }

    /// Rows of label/value for rendering. `active` marks the focused control.
    pub fn rows(&self) -> Vec<DialogRow<'_>> {
        vec![
            DialogRow::Title("Open5250 — TN5250 (unverschlüsselt)"),
            DialogRow::Spacer,
            DialogRow::Field {
                id: ConnectField::Host,
                label: "Host",
                value: &self.host,
                hint: "",
            },
            DialogRow::Field {
                id: ConnectField::Port,
                label: "Port",
                value: &self.port,
                hint: "",
            },
            DialogRow::Choice {
                id: ConnectField::Terminal,
                label: "Terminal",
                value: self.terminal_type(),
                hint: "← → wechseln",
            },
            DialogRow::Choice {
                id: ConnectField::Codepage,
                label: "Codepage",
                value: match self.codepage() {
                    37 => "37 (USA)",
                    _ => "273 (DE/AT)",
                },
                hint: "← → wechseln",
            },
            DialogRow::Field {
                id: ConnectField::Device,
                label: "DEVNAME",
                value: &self.device,
                hint: "optional",
            },
            DialogRow::Spacer,
            DialogRow::Button {
                id: ConnectField::ConnectBtn,
                label: "Verbinden",
            },
            DialogRow::Button {
                id: ConnectField::TestBtn,
                label: "Testmuster",
            },
            DialogRow::Spacer,
            DialogRow::Hint("Tab = Feld   Enter = Aktion   Esc = Abbrechen"),
        ]
    }
}

#[derive(Debug, Clone, Copy)]
pub enum DialogRow<'a> {
    Title(&'a str),
    Spacer,
    Field {
        id: ConnectField,
        label: &'a str,
        value: &'a str,
        hint: &'a str,
    },
    Choice {
        id: ConnectField,
        label: &'a str,
        value: &'a str,
        hint: &'a str,
    },
    Button {
        id: ConnectField,
        label: &'a str,
    },
    Hint(&'a str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectAction {
    None,
    Redraw,
    Connect,
    TestPattern,
    Dismiss,
}

pub fn handle_connect_key(form: &mut ConnectForm, key: crate::input::KeyEvent) -> ConnectAction {
    use crate::input::KeyEvent;
    match key {
        KeyEvent::Tab => {
            form.focus_next(false);
            ConnectAction::Redraw
        }
        KeyEvent::BackTab => {
            form.focus_next(true);
            ConnectAction::Redraw
        }
        KeyEvent::Left => {
            if matches!(form.focus, ConnectField::Terminal | ConnectField::Codepage) {
                form.cycle_choice(false);
            } else {
                form.move_caret(-1);
            }
            ConnectAction::Redraw
        }
        KeyEvent::Right => {
            if matches!(form.focus, ConnectField::Terminal | ConnectField::Codepage) {
                form.cycle_choice(true);
            } else {
                form.move_caret(1);
            }
            ConnectAction::Redraw
        }
        KeyEvent::Up => {
            form.focus_next(true);
            ConnectAction::Redraw
        }
        KeyEvent::Down => {
            form.focus_next(false);
            ConnectAction::Redraw
        }
        KeyEvent::Backspace => {
            form.backspace();
            ConnectAction::Redraw
        }
        KeyEvent::Delete => {
            form.delete_forward();
            ConnectAction::Redraw
        }
        KeyEvent::Home => {
            form.caret = 0;
            ConnectAction::Redraw
        }
        KeyEvent::End => {
            form.sync_caret_to_end();
            ConnectAction::Redraw
        }
        KeyEvent::Char(ch) => match form.focus {
            ConnectField::Host | ConnectField::Port | ConnectField::Device => {
                form.insert_char(ch);
                ConnectAction::Redraw
            }
            ConnectField::Terminal | ConnectField::Codepage if ch == ' ' => {
                form.cycle_choice(true);
                ConnectAction::Redraw
            }
            _ => ConnectAction::None,
        },
        KeyEvent::Enter | KeyEvent::NumpadEnter => match form.focus {
            ConnectField::TestBtn => ConnectAction::TestPattern,
            ConnectField::ConnectBtn
            | ConnectField::Host
            | ConnectField::Port
            | ConnectField::Terminal
            | ConnectField::Codepage
            | ConnectField::Device => ConnectAction::Connect,
        },
        KeyEvent::Escape => ConnectAction::Dismiss,
        _ => ConnectAction::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_port() {
        let mut f = ConnectForm::from_config(&ConnectionConfig::default());
        f.port = "abc".into();
        assert!(f.to_connection_config().is_err());
        f.port = "2323".into();
        assert!(f.to_connection_config().is_ok());
    }

    #[test]
    fn cycles_terminal() {
        let mut f = ConnectForm::from_config(&ConnectionConfig::default());
        f.focus = ConnectField::Terminal;
        f.cycle_choice(true);
        assert_eq!(f.terminal_type(), "IBM-3477-FC");
    }
}
