//! Custom-drawn menu bar model (pure logic; rendering in render/).

use std::time::{Duration, Instant};

/// How long top status banners stay visible.
pub const STATUS_TTL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    None,
    Redraw,
    Connect,
    Disconnect,
    Reconnect,
    Quit,
    Copy,
    Paste,
    TogglePanel,
    ToggleFullscreen,
    ToggleDeveloper,
    TestPattern,
    ToggleAfterglow,
    ToggleProtocolTrace,
    ShowShortcuts,
    About,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuItemKind {
    Action(MenuAction),
    Toggle {
        action: MenuAction,
        /// Index into runtime toggle state provided by the app when rendering.
        id: ToggleId,
    },
    Separator,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToggleId {
    Afterglow,
    ProtocolTrace,
    Panel,
    Fullscreen,
    Developer,
}

#[derive(Debug, Clone)]
pub struct MenuItem {
    pub label: &'static str,
    pub kind: MenuItemKind,
    /// Accelerator hint shown on the right (display only).
    pub shortcut: &'static str,
}

#[derive(Debug, Clone)]
pub struct Menu {
    pub title: &'static str,
    /// Alt+letter mnemonic (lowercase).
    pub mnemonic: char,
    pub items: Vec<MenuItem>,
}

#[derive(Debug, Clone)]
pub struct MenuBar {
    pub menus: Vec<Menu>,
    /// Open dropdown index, if any.
    pub open: Option<usize>,
    /// Focused item inside the open menu (keyboard + hover).
    pub item_focus: usize,
    /// Top-level title under the pointer (closed or open).
    pub hover_menu: Option<usize>,
    /// Transient status message (About / copy / paste / …).
    pub status_message: Option<String>,
    /// When `status_message` should clear (`None` = sticky until replaced).
    pub(crate) status_expires: Option<Instant>,
}

impl Default for MenuBar {
    fn default() -> Self {
        Self::new()
    }
}

impl MenuBar {
    pub fn new() -> Self {
        Self {
            menus: default_menus(),
            open: None,
            item_focus: 0,
            hover_menu: None,
            status_message: None,
            status_expires: None,
        }
    }

    /// Show a top banner that disappears after [`STATUS_TTL`].
    pub fn set_status(&mut self, msg: impl Into<String>) {
        self.status_message = Some(msg.into());
        self.status_expires = Some(Instant::now() + STATUS_TTL);
    }

    /// Clear an expired status banner. Returns `true` if UI should redraw.
    pub fn tick_status(&mut self) -> bool {
        let Some(until) = self.status_expires else {
            return false;
        };
        if Instant::now() < until {
            return false;
        }
        self.status_message = None;
        self.status_expires = None;
        true
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn close(&mut self) {
        self.open = None;
        self.item_focus = 0;
    }

    pub fn open_menu(&mut self, idx: usize) {
        if idx >= self.menus.len() {
            return;
        }
        self.open = Some(idx);
        self.item_focus = first_selectable(&self.menus[idx].items).unwrap_or(0);
    }

    /// Update hover from pointer position. Returns `true` if a redraw is needed.
    ///
    /// Classic menubar: while a menu is open, hovering another title switches to it;
    /// hovering a dropdown row moves the highlight.
    pub fn hover(&mut self, x: i32, y: i32, hits: &MenuHits, menu_h: i32) -> bool {
        let mut changed = false;

        let title_under = hits
            .title_ranges
            .iter()
            .enumerate()
            .find(|(_, (x0, x1))| y >= 0 && y < menu_h && x >= *x0 && x < *x1)
            .map(|(i, _)| i);

        if self.hover_menu != title_under {
            self.hover_menu = title_under;
            changed = true;
        }

        if self.is_open() {
            if let Some(i) = title_under {
                if self.open != Some(i) {
                    self.open_menu(i);
                    changed = true;
                }
            }

            let in_drop = matches!(
                (hits.dropdown_x, hits.dropdown_w),
                (Some(dx), Some(dw)) if x >= dx && x < dx + dw
            );
            if in_drop {
                if let Some(i) = hits
                    .item_rects
                    .iter()
                    .enumerate()
                    .find(|(_, (y0, y1))| y >= *y0 && y < *y1)
                    .map(|(i, _)| i)
                {
                    if let Some(open) = self.open {
                        if is_selectable(&self.menus[open].items[i].kind) && self.item_focus != i {
                            self.item_focus = i;
                            changed = true;
                        }
                    }
                }
            }
        }

        changed
    }

    pub fn toggle_menu(&mut self, idx: usize) {
        if self.open == Some(idx) {
            self.close();
        } else {
            self.open_menu(idx);
        }
    }

    /// Alt+mnemonic opens that menu.
    pub fn handle_mnemonic(&mut self, ch: char) -> MenuAction {
        let lower = ch.to_ascii_lowercase();
        if let Some(idx) = self.menus.iter().position(|m| m.mnemonic == lower) {
            self.toggle_menu(idx);
            return MenuAction::Redraw;
        }
        MenuAction::None
    }

    pub fn handle_key(&mut self, key: crate::input::KeyEvent, toggles: &ToggleState) -> MenuAction {
        use crate::input::KeyEvent;

        if !self.is_open() {
            return MenuAction::None;
        }

        let open = self.open.unwrap();
        match key {
            KeyEvent::Escape => {
                self.close();
                MenuAction::Redraw
            }
            KeyEvent::Left => {
                let next = if open == 0 {
                    self.menus.len() - 1
                } else {
                    open - 1
                };
                self.open_menu(next);
                MenuAction::Redraw
            }
            KeyEvent::Right => {
                let next = (open + 1) % self.menus.len();
                self.open_menu(next);
                MenuAction::Redraw
            }
            KeyEvent::Up => {
                self.item_focus = prev_selectable(&self.menus[open].items, self.item_focus);
                MenuAction::Redraw
            }
            KeyEvent::Down | KeyEvent::Tab => {
                self.item_focus = next_selectable(&self.menus[open].items, self.item_focus);
                MenuAction::Redraw
            }
            KeyEvent::BackTab => {
                self.item_focus = prev_selectable(&self.menus[open].items, self.item_focus);
                MenuAction::Redraw
            }
            KeyEvent::Enter | KeyEvent::NumpadEnter => self.activate_focused(toggles),
            _ => MenuAction::None,
        }
    }

    fn activate_focused(&mut self, toggles: &ToggleState) -> MenuAction {
        let Some(open) = self.open else {
            return MenuAction::None;
        };
        let Some(item) = self.menus[open].items.get(self.item_focus) else {
            return MenuAction::None;
        };
        let action = match item.kind {
            MenuItemKind::Action(a) => a,
            MenuItemKind::Toggle { action, .. } => action,
            MenuItemKind::Separator => {
                return MenuAction::Redraw;
            }
        };
        let _ = toggles; // checked state is applied by the app when rendering
        match action {
            MenuAction::ShowShortcuts => {
                self.set_status(SHORTCUTS_TEXT);
                self.close();
                MenuAction::Redraw
            }
            MenuAction::About => {
                self.set_status(ABOUT_TEXT);
                self.close();
                MenuAction::Redraw
            }
            other => {
                self.close();
                other
            }
        }
    }

    /// Hit-test top-level menu titles. `titles` are [x0, x1) ranges in physical px.
    pub fn click_bar(&mut self, x: i32, title_ranges: &[(i32, i32)]) -> MenuAction {
        for (i, (x0, x1)) in title_ranges.iter().enumerate() {
            if x >= *x0 && x < *x1 {
                self.toggle_menu(i);
                return MenuAction::Redraw;
            }
        }
        if self.is_open() {
            self.close();
            return MenuAction::Redraw;
        }
        MenuAction::None
    }

    /// Click inside an open dropdown. `item_rects` are [y0, y1) for each item.
    pub fn click_dropdown(
        &mut self,
        y: i32,
        item_rects: &[(i32, i32)],
        toggles: &ToggleState,
    ) -> MenuAction {
        if self.open.is_none() {
            return MenuAction::None;
        }
        for (i, (y0, y1)) in item_rects.iter().enumerate() {
            if y >= *y0 && y < *y1 {
                self.item_focus = i;
                return self.activate_focused(toggles);
            }
        }
        self.close();
        MenuAction::Redraw
    }
}

/// Hit-test geometry from the last menu paint (keeps hover/click logic free of render types).
#[derive(Debug, Clone, Default)]
pub struct MenuHits {
    pub title_ranges: Vec<(i32, i32)>,
    pub item_rects: Vec<(i32, i32)>,
    pub dropdown_x: Option<i32>,
    pub dropdown_w: Option<i32>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ToggleState {
    pub afterglow: bool,
    pub protocol_trace: bool,
    pub panel: bool,
    pub fullscreen: bool,
    pub developer: bool,
}

impl ToggleState {
    pub fn get(&self, id: ToggleId) -> bool {
        match id {
            ToggleId::Afterglow => self.afterglow,
            ToggleId::ProtocolTrace => self.protocol_trace,
            ToggleId::Panel => self.panel,
            ToggleId::Fullscreen => self.fullscreen,
            ToggleId::Developer => self.developer,
        }
    }
}

pub const MENU_BAR_LOGICAL_H: f64 = 26.0;

const SHORTCUTS_TEXT: &str = "Alt+D/B/N/E/H Menü · Alt+P Panel · Alt+Enter Vollbild · Strg+C/V · Strg+Umschalt+R · Esc Reset";
const ABOUT_TEXT: &str = "Open5250 — TN5250-Client";

fn default_menus() -> Vec<Menu> {
    vec![
        Menu {
            title: "Datei",
            mnemonic: 'd',
            items: vec![
                item("Verbinden…", MenuAction::Connect, "Ctrl+Shift+R"),
                item("Trennen", MenuAction::Disconnect, ""),
                item("Neu verbinden", MenuAction::Reconnect, ""),
                sep(),
                item("Beenden", MenuAction::Quit, ""),
            ],
        },
        Menu {
            title: "Bearbeiten",
            mnemonic: 'b',
            items: vec![
                item("Kopieren", MenuAction::Copy, "Ctrl+C"),
                item("Einfügen", MenuAction::Paste, "Ctrl+V"),
            ],
        },
        Menu {
            title: "Ansicht",
            mnemonic: 'n',
            items: vec![
                toggle("Panel", MenuAction::TogglePanel, ToggleId::Panel, "Alt+P"),
                toggle(
                    "Vollbild",
                    MenuAction::ToggleFullscreen,
                    ToggleId::Fullscreen,
                    "Alt+Enter",
                ),
                toggle(
                    "Entwickleransicht",
                    MenuAction::ToggleDeveloper,
                    ToggleId::Developer,
                    "",
                ),
                sep(),
                item("Testmuster", MenuAction::TestPattern, ""),
            ],
        },
        Menu {
            title: "Erweitert",
            mnemonic: 'e',
            items: vec![
                toggle(
                    "Afterglow",
                    MenuAction::ToggleAfterglow,
                    ToggleId::Afterglow,
                    "",
                ),
                toggle(
                    "Protokoll-Trace",
                    MenuAction::ToggleProtocolTrace,
                    ToggleId::ProtocolTrace,
                    "",
                ),
            ],
        },
        Menu {
            title: "Hilfe",
            mnemonic: 'h',
            items: vec![
                item("Tastaturkurzinfo", MenuAction::ShowShortcuts, ""),
                item("Über Open5250", MenuAction::About, ""),
            ],
        },
    ]
}

fn item(label: &'static str, action: MenuAction, shortcut: &'static str) -> MenuItem {
    MenuItem {
        label,
        kind: MenuItemKind::Action(action),
        shortcut,
    }
}

fn toggle(
    label: &'static str,
    action: MenuAction,
    id: ToggleId,
    shortcut: &'static str,
) -> MenuItem {
    MenuItem {
        label,
        kind: MenuItemKind::Toggle { action, id },
        shortcut,
    }
}

fn sep() -> MenuItem {
    MenuItem {
        label: "",
        kind: MenuItemKind::Separator,
        shortcut: "",
    }
}

fn is_selectable(kind: &MenuItemKind) -> bool {
    !matches!(kind, MenuItemKind::Separator)
}

fn first_selectable(items: &[MenuItem]) -> Option<usize> {
    items.iter().position(|i| is_selectable(&i.kind))
}

fn next_selectable(items: &[MenuItem], from: usize) -> usize {
    if items.is_empty() {
        return 0;
    }
    let mut i = from;
    for _ in 0..items.len() {
        i = (i + 1) % items.len();
        if is_selectable(&items[i].kind) {
            return i;
        }
    }
    from
}

fn prev_selectable(items: &[MenuItem], from: usize) -> usize {
    if items.is_empty() {
        return 0;
    }
    let mut i = from;
    for _ in 0..items.len() {
        i = if i == 0 { items.len() - 1 } else { i - 1 };
        if is_selectable(&items[i].kind) {
            return i;
        }
    }
    from
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::KeyEvent;

    #[test]
    fn mnemonic_opens_menu() {
        let mut bar = MenuBar::new();
        assert_eq!(bar.handle_mnemonic('d'), MenuAction::Redraw);
        assert_eq!(bar.open, Some(0));
    }

    #[test]
    fn enter_activates_connect() {
        let mut bar = MenuBar::new();
        bar.open_menu(0);
        // first item = Verbinden
        let toggles = ToggleState::default();
        assert_eq!(
            bar.handle_key(KeyEvent::Enter, &toggles),
            MenuAction::Connect
        );
        assert!(!bar.is_open());
    }

    #[test]
    fn arrows_move_between_menus() {
        let mut bar = MenuBar::new();
        bar.open_menu(0);
        let toggles = ToggleState::default();
        bar.handle_key(KeyEvent::Right, &toggles);
        assert_eq!(bar.open, Some(1));
    }

    #[test]
    fn escape_closes() {
        let mut bar = MenuBar::new();
        bar.open_menu(2);
        let toggles = ToggleState::default();
        bar.handle_key(KeyEvent::Escape, &toggles);
        assert!(!bar.is_open());
    }

    #[test]
    fn hover_switches_open_menu() {
        let mut bar = MenuBar::new();
        bar.open_menu(0);
        let hits = MenuHits {
            title_ranges: vec![(0, 40), (40, 80), (80, 120)],
            ..MenuHits::default()
        };
        let changed = bar.hover(50, 10, &hits, 28);
        assert!(changed);
        assert_eq!(bar.open, Some(1));
        assert_eq!(bar.hover_menu, Some(1));
    }

    #[test]
    fn hover_moves_item_focus() {
        let mut bar = MenuBar::new();
        bar.open_menu(0);
        let hits = MenuHits {
            title_ranges: vec![(0, 40)],
            item_rects: vec![(30, 50), (50, 70), (70, 90)],
            dropdown_x: Some(0),
            dropdown_w: Some(200),
        };
        let changed = bar.hover(10, 55, &hits, 28);
        assert!(changed);
        assert_eq!(bar.item_focus, 1);
    }

    #[test]
    fn status_expires_after_ttl() {
        let mut bar = MenuBar::new();
        bar.set_status("hello");
        assert!(bar.status_message.is_some());
        assert!(!bar.tick_status());
        bar.status_expires = Some(Instant::now() - Duration::from_millis(1));
        assert!(bar.tick_status());
        assert!(bar.status_message.is_none());
    }
}
