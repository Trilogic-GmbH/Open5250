//! Connection dialog (GUI form for host/port/terminal/codepage).

use crate::config::{Config, ConnectionConfig};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectField {
    Profile,
    ProfileName,
    SaveProfile,
    DeleteProfile,
    Host,
    Port,
    Transport,
    Terminal,
    Codepage,
    Device,
    ConnectBtn,
    TestBtn,
}

/// A control's bounds in the same physical pixels used for painting.
#[derive(Debug, Clone, Copy)]
pub struct ConnectHit {
    pub field: ConnectField,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub text_origin: Option<(i32, i32)>,
}

impl ConnectHit {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        (self.x..self.x + self.width).contains(&x) && (self.y..self.y + self.height).contains(&y)
    }

    pub fn caret_at(&self, x: i32) -> Option<usize> {
        self.text_origin
            .map(|(origin, cell_width)| ((x - origin).max(0) / cell_width) as usize)
    }
}

const FIELD_ORDER: &[ConnectField] = &[
    ConnectField::Profile,
    ConnectField::ProfileName,
    ConnectField::Host,
    ConnectField::Port,
    ConnectField::Transport,
    ConnectField::Terminal,
    ConnectField::Codepage,
    ConnectField::Device,
    ConnectField::ConnectBtn,
    ConnectField::SaveProfile,
    ConnectField::DeleteProfile,
    ConnectField::TestBtn,
];

const TERMINALS: &[&str] = &["IBM-3179-2", "IBM-3477-FC"];
const CODEPAGES: &[u16] = &[273, 37];

#[derive(Debug, Clone)]
pub struct ConnectForm {
    pub profile: Option<String>,
    pub profile_name: String,
    pub delete_pending: bool,
    pub host: String,
    pub port: String,
    pub tls: bool,
    pub terminal_idx: usize,
    pub codepage_idx: usize,
    pub device: String,
    pub focus: ConnectField,
    pub caret: usize,
    pub error: String,
}

impl ConnectForm {
    pub fn from_last_connection(cfg: &Config) -> Self {
        let mut form = Self::from_config(&cfg.connection);
        if let Some((name, _)) = cfg
            .host_profiles
            .iter()
            .find(|(_, conn)| **conn == cfg.connection)
        {
            form.profile = Some(name.clone());
            form.profile_name = name.clone();
        }
        form
    }

    pub fn from_config(c: &ConnectionConfig) -> Self {
        let terminal_idx = TERMINALS
            .iter()
            .position(|t| *t == c.terminal_type.as_str())
            .unwrap_or(0);
        let codepage_idx = CODEPAGES.iter().position(|p| *p == c.codepage).unwrap_or(0);
        let host = c.host.clone();
        let caret = host.chars().count();
        Self {
            profile: None,
            profile_name: String::new(),
            delete_pending: false,
            host,
            port: c.port.to_string(),
            tls: c.tls,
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
            tls: self.tls,
            terminal_type: self.terminal_type().to_string(),
            codepage: self.codepage(),
            device_name: if device.is_empty() {
                None
            } else {
                Some(device.to_string())
            },
        })
    }

    pub fn focused_text(&self) -> Option<&str> {
        match self.focus {
            ConnectField::ProfileName => Some(&self.profile_name),
            ConnectField::Host => Some(&self.host),
            ConnectField::Port => Some(&self.port),
            ConnectField::Device => Some(&self.device),
            _ => None,
        }
    }

    pub fn paste_text(&mut self, value: &str) -> Result<(), &'static str> {
        let Some(current) = self.focused_text() else {
            return Ok(());
        };
        let value = value.trim();
        if value.is_empty() {
            return Ok(());
        }
        if value.chars().any(char::is_control) {
            return Err("Bitte nur eine Zeile einfügen.");
        }
        if self.focus == ConnectField::Port && !value.chars().all(|ch| ch.is_ascii_digit()) {
            return Err("Der Port darf nur Ziffern enthalten.");
        }
        if current.chars().count() + value.chars().count() > 64 {
            return Err("Der eingefügte Text ist zu lang.");
        }
        for ch in value.chars() {
            self.insert_char(ch);
        }
        Ok(())
    }

    pub fn click(&mut self, field: ConnectField, caret: Option<usize>) -> ConnectAction {
        self.focus = field;
        self.sync_caret_to_end();
        if let Some(caret) = caret {
            self.caret = caret.min(self.caret);
        }
        match field {
            ConnectField::Profile => ConnectAction::CycleProfile(true),
            ConnectField::SaveProfile => ConnectAction::SaveProfile,
            ConnectField::DeleteProfile => ConnectAction::DeleteProfile,
            ConnectField::ConnectBtn => ConnectAction::Connect,
            ConnectField::TestBtn => ConnectAction::TestPattern,
            ConnectField::Transport | ConnectField::Terminal | ConnectField::Codepage => {
                self.cycle_choice(true);
                ConnectAction::Redraw
            }
            _ => ConnectAction::Redraw,
        }
    }

    fn focused_text_mut(&mut self) -> Option<&mut String> {
        match self.focus {
            ConnectField::ProfileName => Some(&mut self.profile_name),
            ConnectField::Host => Some(&mut self.host),
            ConnectField::Port => Some(&mut self.port),
            ConnectField::Device => Some(&mut self.device),
            _ => None,
        }
    }

    fn sync_caret_to_end(&mut self) {
        let len = match self.focus {
            ConnectField::ProfileName => self.profile_name.chars().count(),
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
            ConnectField::Transport => self.tls = !self.tls,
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
            ConnectField::ProfileName => self.profile_name.chars().count(),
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
            DialogRow::Title("Open5250 — TN5250"),
            DialogRow::Spacer,
            DialogRow::Choice {
                id: ConnectField::Profile,
                label: "Hostprofil",
                value: self.profile.as_deref().unwrap_or("Ohne Profil / Neu"),
                hint: "← → wechseln",
            },
            DialogRow::Field {
                id: ConnectField::ProfileName,
                label: "Profilname",
                value: &self.profile_name,
                hint: "für Speichern",
            },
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
                id: ConnectField::Transport,
                label: "Transport",
                value: if self.tls {
                    "TLS (mit Zertifikatsprüfung)"
                } else {
                    "TCP (unverschlüsselt)"
                },
                hint: if self.tls {
                    "IBM i meist Port 992"
                } else {
                    "← → wechseln"
                },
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
            DialogRow::Button {
                id: ConnectField::SaveProfile,
                label: "Profil speichern",
            },
            DialogRow::Button {
                id: ConnectField::DeleteProfile,
                label: "Profil löschen",
            },
            DialogRow::Hint("Tab = Feld   Enter = Aktion   Esc = Zurücksetzen"),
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
    CycleProfile(bool),
    SaveProfile,
    DeleteProfile,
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
        KeyEvent::Left if form.focus == ConnectField::Profile => ConnectAction::CycleProfile(false),
        KeyEvent::Right if form.focus == ConnectField::Profile => ConnectAction::CycleProfile(true),
        KeyEvent::Left => {
            if matches!(
                form.focus,
                ConnectField::Transport | ConnectField::Terminal | ConnectField::Codepage
            ) {
                form.cycle_choice(false);
            } else {
                form.move_caret(-1);
            }
            ConnectAction::Redraw
        }
        KeyEvent::Right => {
            if matches!(
                form.focus,
                ConnectField::Transport | ConnectField::Terminal | ConnectField::Codepage
            ) {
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
        KeyEvent::Char(' ') if form.focus == ConnectField::Profile => {
            ConnectAction::CycleProfile(true)
        }
        KeyEvent::Char(ch) => match form.focus {
            ConnectField::ProfileName
            | ConnectField::Host
            | ConnectField::Port
            | ConnectField::Device => {
                form.insert_char(ch);
                ConnectAction::Redraw
            }
            ConnectField::Transport | ConnectField::Terminal | ConnectField::Codepage
                if ch == ' ' =>
            {
                form.cycle_choice(true);
                ConnectAction::Redraw
            }
            _ => ConnectAction::None,
        },
        KeyEvent::Enter | KeyEvent::NumpadEnter => match form.focus {
            ConnectField::Profile => ConnectAction::CycleProfile(true),
            ConnectField::SaveProfile | ConnectField::ProfileName => ConnectAction::SaveProfile,
            ConnectField::DeleteProfile => ConnectAction::DeleteProfile,
            ConnectField::TestBtn => ConnectAction::TestPattern,
            ConnectField::ConnectBtn
            | ConnectField::Host
            | ConnectField::Port
            | ConnectField::Transport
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
    fn click_edits_the_focused_field_at_the_selected_position() {
        let mut f = ConnectForm::from_config(&ConnectionConfig::default());
        f.host = "abcd".into();
        assert_eq!(f.click(ConnectField::Host, Some(2)), ConnectAction::Redraw);
        f.paste_text(" X ").unwrap();
        assert_eq!(f.host, "abXcd");
        assert_eq!(
            f.click(ConnectField::ConnectBtn, None),
            ConnectAction::Connect
        );
        assert_eq!(
            f.click(ConnectField::TestBtn, None),
            ConnectAction::TestPattern
        );
    }

    #[test]
    fn paste_does_not_partially_change_an_invalid_port_or_host() {
        let mut f = ConnectForm::from_config(&ConnectionConfig::default());
        f.click(ConnectField::Port, Some(0));
        let before = f.port.clone();
        assert!(f.paste_text("12ab").is_err());
        assert_eq!(f.port, before);
        f.click(ConnectField::Host, Some(0));
        let before = f.host.clone();
        assert!(f.paste_text("host\nother").is_err());
        assert_eq!(f.host, before);
    }

    #[test]
    fn hit_target_uses_half_open_bounds_and_clamps_label_clicks() {
        let hit = ConnectHit {
            field: ConnectField::Host,
            x: 10,
            y: 20,
            width: 200,
            height: 20,
            text_origin: Some((40, 10)),
        };
        assert!(hit.contains(10, 20));
        assert!(!hit.contains(210, 20));
        assert!(!hit.contains(10, 40));
        assert_eq!(hit.caret_at(10), Some(0));
        assert_eq!(hit.caret_at(64), Some(2));
    }

    #[test]
    fn validates_port() {
        let mut f = ConnectForm::from_config(&ConnectionConfig::default());
        f.port = "abc".into();
        assert!(f.to_connection_config().is_err());
        f.port = "2323".into();
        assert!(f.to_connection_config().is_ok());
    }

    #[test]
    fn transport_choice_persists_without_rewriting_port() {
        let config = ConnectionConfig {
            tls: true,
            port: 12345,
            ..ConnectionConfig::default()
        };
        let mut f = ConnectForm::from_config(&config);
        assert!(f.to_connection_config().unwrap().tls);
        assert_eq!(
            f.click(ConnectField::Transport, None),
            ConnectAction::Redraw
        );
        let config = f.to_connection_config().unwrap();
        assert!(!config.tls);
        assert_eq!(config.port, 12345);
    }

    #[test]
    fn cycles_terminal() {
        let mut f = ConnectForm::from_config(&ConnectionConfig::default());
        f.focus = ConnectField::Terminal;
        f.cycle_choice(true);
        assert_eq!(f.terminal_type(), "IBM-3477-FC");
    }
}
