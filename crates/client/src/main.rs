//! Open5250 TN5250 desktop client.
use open5250::{datastream, input, net, screen};

mod afterglow;
mod clipboard_ops;
mod config;
mod connect_ui;
mod hotspot;
mod layout;
mod menu;
mod panel;
mod panel_doc;
mod render;
mod typeahead;

use std::num::NonZeroU32;
use std::sync::Arc;

use anyhow::Result;
use clap::Parser;
use proto5250::CodePage;
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, KeyEvent, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
use winit::window::{Fullscreen, Window, WindowId};

use crate::afterglow::AfterglowClient;
use crate::clipboard_ops::{
    clipboard_get, clipboard_set, copy_rect_text, copy_screen_text, paste_into_fields, CellPos,
    PasteReport, Selection,
};
use crate::config::{config_dir, load_config, save_config, Cli, Config};
use crate::connect_ui::{handle_connect_key, ConnectAction, ConnectForm, ConnectHit};
use crate::datastream::apply_record;
use crate::hotspot::{find_hotspots, hotspot_at};
use crate::input::{
    build_aid_record, click_set_cursor, handle_key, lock_after_send, InputAction,
    KeyEvent as TermKey,
};
use crate::layout::{compute_layout, Layout, LayoutInput};
use crate::menu::{MenuAction, MenuBar, MenuHits, ToggleState};
use crate::net::{NetConfig, NetEvent, NetHandle};
use crate::panel::PanelState;
use crate::render::{pixel_to_cell, Renderer};
use crate::screen::{KeyboardState, Screen};
use crate::typeahead::TypeAhead;

fn main() -> Result<()> {
    let cli = Cli::parse();
    let config_path = cli.config.clone();
    let mut cfg = load_config(config_path.as_deref())?;
    cfg.apply_cli(&cli);

    let dir = config_dir();
    std::fs::create_dir_all(&dir).ok();
    let file_appender = tracing_appender::rolling::never(&dir, "open5250.log");
    let (non_blocking, _guard) = tracing_appender::non_blocking(file_appender);
    let default_level = if cfg.debug.protocol_trace {
        "open5250=debug"
    } else {
        "open5250=info"
    };
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env().add_directive(default_level.parse()?))
        .with_writer(non_blocking)
        .with_ansi(false)
        .init();

    info!(
        host = %cfg.connection.host,
        port = cfg.connection.port,
        tls = cfg.connection.tls,
        terminal = %cfg.connection.terminal_type,
        codepage = cfg.connection.codepage,
        afterglow = cfg.afterglow.enabled,
        "starting open5250"
    );

    let event_loop = EventLoop::new()?;

    let mut app = App::new(cfg, cli.test_pattern, cli.auto_connect, config_path)?;
    event_loop.run_app(&mut app)?;
    Ok(())
}

type SoftSurface = softbuffer::Surface<Arc<Window>, Arc<Window>>;
type SoftContext = softbuffer::Context<Arc<Window>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UiMode {
    Connect,
    Session,
    TestPattern,
}

struct App {
    cfg: Config,
    config_path: Option<std::path::PathBuf>,
    mode: UiMode,
    connect_form: ConnectForm,
    connect_hits: Vec<ConnectHit>,
    pending_auto_connect: bool,
    window: Option<Arc<Window>>,
    surface: Option<(SoftContext, SoftSurface)>,
    renderer: Renderer,
    screen: Screen,
    layout: Option<Layout>,
    last_font_size: u32,
    panel: PanelState,
    ag: AfterglowClient,
    menu: MenuBar,
    menu_hits: MenuHits,
    modifiers: ModifiersState,
    net: Option<NetHandle>,
    conn_status: String,
    last_aid: Option<u8>,
    recent_frames: Vec<String>,
    dirty: bool,
    fullscreen: bool,
    selection: Selection,
    selecting: bool,
    typeahead: TypeAhead,
    cursor_pos: (f64, f64),
    /// Mouse hover cell over the 5250 grid (for Afterglow ref underlines / F2 hint).
    hover_cell: Option<(u8, u8)>,
}

impl App {
    fn new(
        cfg: Config,
        test_pattern_only: bool,
        auto_connect: bool,
        config_path: Option<std::path::PathBuf>,
    ) -> Result<Self> {
        let (cols, rows) = cfg.screen_dims();
        let cp = CodePage::from_ccsid(cfg.connection.codepage).unwrap_or(CodePage::Cp273);
        let mut screen = Screen::new(cols, rows, cp);
        let mode = if test_pattern_only {
            screen.load_test_pattern();
            UiMode::TestPattern
        } else if auto_connect {
            UiMode::Session
        } else {
            UiMode::Connect
        };
        let connect_form = ConnectForm::from_last_connection(&cfg);
        let renderer = Renderer::new(&cfg.colors)?;
        let afterglow = cfg.afterglow.enabled;
        Ok(Self {
            panel: PanelState {
                developer: false,
                afterglow_enabled: afterglow,
            },
            ag: AfterglowClient::default(),
            fullscreen: cfg.window.fullscreen,
            cfg,
            config_path,
            mode,
            connect_form,
            connect_hits: Vec::new(),
            pending_auto_connect: auto_connect && !test_pattern_only,
            window: None,
            surface: None,
            renderer,
            screen,
            layout: None,
            last_font_size: 0,
            menu: MenuBar::new(),
            menu_hits: MenuHits::default(),
            modifiers: ModifiersState::empty(),
            net: None,
            conn_status: if test_pattern_only {
                "TEST PATTERN".into()
            } else {
                "GETRENNT".into()
            },
            last_aid: None,
            recent_frames: Vec::new(),
            dirty: true,
            selection: Selection::default(),
            selecting: false,
            typeahead: TypeAhead::default(),
            cursor_pos: (0.0, 0.0),
            hover_cell: None,
        })
    }

    fn toggles(&self) -> ToggleState {
        ToggleState {
            afterglow: self.cfg.afterglow.enabled,
            protocol_trace: self.cfg.debug.protocol_trace,
            panel: self.cfg.display.panel_visible,
            fullscreen: self.fullscreen,
            developer: self.panel.developer,
        }
    }

    fn persist_cfg(&mut self) {
        if let Err(e) = save_config(&self.cfg, self.config_path.as_deref()) {
            warn!(error = %e, "failed to save config");
        }
    }

    fn reset_session(&mut self) {
        self.net = None;
        self.ag.clear_on_disconnect();
        self.screen.clear();
        self.screen.keyboard = KeyboardState::Locked;
        self.selection.clear();
        self.typeahead.clear();
        self.recent_frames.clear();
        self.last_aid = None;
    }

    fn open_connect_dialog(&mut self) {
        self.reset_session();
        self.connect_form = ConnectForm::from_last_connection(&self.cfg);
        self.mode = UiMode::Connect;
        self.conn_status = "GETRENNT".into();
        self.typeahead.clear();
        self.dirty = true;
    }

    fn disconnect(&mut self) {
        self.reset_session();
        self.conn_status = "GETRENNT".into();
        self.typeahead.clear();
        self.dirty = true;
    }

    fn handle_connect_action(&mut self, action: ConnectAction) {
        if action != ConnectAction::DeleteProfile && self.connect_form.delete_pending {
            self.connect_form.delete_pending = false;
            self.connect_form.error.clear();
            self.dirty = true;
        }
        match action {
            ConnectAction::None => {}
            ConnectAction::Redraw => self.dirty = true,
            ConnectAction::Connect => self.apply_connection_and_connect(),
            ConnectAction::TestPattern => self.start_test_pattern(),
            ConnectAction::Dismiss => {
                self.connect_form = ConnectForm::from_last_connection(&self.cfg);
                self.menu.set_status("Verbindungseingaben zurückgesetzt");
                self.dirty = true;
            }
            ConnectAction::CycleProfile(forward) => {
                let names: Vec<_> = self.cfg.host_profiles.keys().cloned().collect();
                let index = self
                    .connect_form
                    .profile
                    .as_ref()
                    .and_then(|name| names.iter().position(|n| n == name))
                    .map_or(0, |i| i + 1);
                let count = names.len() + 1;
                let next = if forward {
                    (index + 1) % count
                } else {
                    (index + count - 1) % count
                };
                let name = next.checked_sub(1).map(|i| names[i].clone());
                let config = name
                    .as_ref()
                    .and_then(|n| self.cfg.host_profiles.get(n))
                    .unwrap_or(&self.cfg.connection);
                self.connect_form = ConnectForm::from_config(config);
                self.connect_form.focus = crate::connect_ui::ConnectField::Profile;
                self.connect_form.profile_name = name.clone().unwrap_or_default();
                self.connect_form.profile = name;
                self.dirty = true;
            }
            ConnectAction::SaveProfile => self.save_host_profile(),
            ConnectAction::DeleteProfile => self.delete_host_profile(),
        }
    }

    fn save_host_profile(&mut self) {
        let name = self.connect_form.profile_name.trim().to_owned();
        let result = (|| {
            if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
                anyhow::bail!("Bitte einen Profilnamen mit 1–64 Zeichen eingeben.");
            }
            if self.connect_form.profile.as_ref() != Some(&name)
                && self.cfg.host_profiles.contains_key(&name)
            {
                anyhow::bail!("Der Profilname existiert bereits.");
            }
            let conn = self
                .connect_form
                .to_connection_config()
                .map_err(anyhow::Error::msg)?;
            let mut cfg = self.cfg.clone();
            if let Some(old) = &self.connect_form.profile {
                cfg.host_profiles.remove(old);
            }
            cfg.host_profiles.insert(name.clone(), conn);
            save_config(&cfg, self.config_path.as_deref())?;
            self.cfg = cfg;
            self.connect_form.profile = Some(name.clone());
            self.connect_form.profile_name = name.clone();
            Ok(())
        })();
        self.show_profile_result(result, "Profil gespeichert");
    }

    fn delete_host_profile(&mut self) {
        if self.connect_form.profile.is_some() && !self.connect_form.delete_pending {
            self.connect_form.delete_pending = true;
            self.connect_form.error = "Zum Löschen erneut „Profil löschen“ wählen.".into();
            self.dirty = true;
            return;
        }
        self.connect_form.delete_pending = false;
        let result = (|| {
            let Some(name) = &self.connect_form.profile else {
                anyhow::bail!("Bitte zuerst ein gespeichertes Profil auswählen.");
            };
            let mut cfg = self.cfg.clone();
            cfg.host_profiles.remove(name);
            save_config(&cfg, self.config_path.as_deref())?;
            self.cfg = cfg;
            self.connect_form.profile = None;
            self.connect_form.profile_name.clear();
            Ok(())
        })();
        self.show_profile_result(result, "Profil gelöscht");
    }

    fn show_profile_result(&mut self, result: Result<()>, success: &str) {
        match result {
            Ok(()) => {
                self.connect_form.error.clear();
                self.menu.set_status(success);
            }
            Err(error) => self.connect_form.error = format!("{error}"),
        }
        self.dirty = true;
    }

    fn apply_connection_and_connect(&mut self) {
        match self.connect_form.to_connection_config() {
            Ok(conn) => {
                self.cfg.connection = conn;
                let (cols, rows) = self.cfg.screen_dims();
                let cp =
                    CodePage::from_ccsid(self.cfg.connection.codepage).unwrap_or(CodePage::Cp273);
                self.screen = Screen::new(cols, rows, cp);
                if let Some(window) = &self.window {
                    self.recompute_layout(window.inner_size(), window.scale_factor());
                }
                self.persist_cfg();
                self.mode = UiMode::Session;
                self.start_connect();
            }
            Err(msg) => {
                self.connect_form.error = msg;
                self.dirty = true;
            }
        }
    }

    fn start_test_pattern(&mut self) {
        self.reset_session();
        let (cols, rows) = self.cfg.screen_dims();
        let cp = CodePage::from_ccsid(self.cfg.connection.codepage).unwrap_or(CodePage::Cp273);
        self.screen = Screen::new(cols, rows, cp);
        self.screen.load_test_pattern();
        self.mode = UiMode::TestPattern;
        self.conn_status = "TEST PATTERN".into();
        if let Some(window) = &self.window {
            self.recompute_layout(window.inner_size(), window.scale_factor());
        }
        self.dirty = true;
    }

    fn start_connect(&mut self) {
        if self.mode == UiMode::TestPattern {
            return;
        }
        self.reset_session();
        self.conn_status = format!(
            "VERBINDE {} {}:{}",
            if self.cfg.connection.tls {
                "TLS"
            } else {
                "TCP"
            },
            self.cfg.connection.host,
            self.cfg.connection.port
        );
        self.dirty = true;
        let handle = NetHandle::spawn(NetConfig {
            afterglow: self.cfg.afterglow.enabled,
            host: self.cfg.connection.host.clone(),
            port: self.cfg.connection.port,
            tls: self.cfg.connection.tls,
            terminal_type: self.cfg.connection.terminal_type.clone(),
            device_name: self.cfg.connection.device_name.clone(),
        });
        self.net = Some(handle);
    }

    fn panel_should_show(&self) -> bool {
        if self.mode == UiMode::Connect {
            return false;
        }
        // Alt+P / menu toggle; Afterglow and developer views reuse the same panel.
        self.cfg.display.panel_visible
    }

    fn recompute_layout(&mut self, size: PhysicalSize<u32>, scale: f64) {
        self.connect_hits.clear();
        // Prefer live screen size (CUA may switch 24×80 ↔ 27×132).
        let cols = self.screen.cols;
        let rows = self.screen.rows;
        let input = LayoutInput {
            window_w: size.width,
            window_h: size.height,
            scale_factor: scale,
            cols,
            rows: rows + 1, // OIA
            panel_visible: self.panel_should_show(),
            panel_ratio: self.cfg.display.panel_ratio,
            panel_min_logical: 280.0,
            margin_logical: 8.0,
            menu_visible: true,
        };
        let layout = compute_layout(input, |fs| self.renderer.cell_metrics(fs));
        if layout.font_size != self.last_font_size {
            self.renderer.clear_glyph_cache();
            self.last_font_size = layout.font_size;
        }
        self.layout = Some(layout);
        self.dirty = true;
    }

    fn toggle_fullscreen(&mut self) {
        self.fullscreen = !self.fullscreen;
        if let Some(window) = &self.window {
            window.set_fullscreen(if self.fullscreen {
                Some(Fullscreen::Borderless(None))
            } else {
                None
            });
        }
        self.dirty = true;
    }

    fn toggle_panel(&mut self) {
        self.cfg.display.panel_visible = !self.cfg.display.panel_visible;
        // Opening panel without afterglow still allows developer view later.
        if self.cfg.display.panel_visible && !self.cfg.afterglow.enabled && !self.panel.developer {
            // Show panel stub text for afterglow-off state.
            self.panel.afterglow_enabled = false;
        }
        if let Some(window) = &self.window {
            self.recompute_layout(window.inner_size(), window.scale_factor());
        }
        self.persist_cfg();
        self.dirty = true;
    }

    fn apply_menu_action(&mut self, action: MenuAction, event_loop: &ActiveEventLoop) {
        match action {
            MenuAction::None => {}
            MenuAction::Redraw => self.dirty = true,
            MenuAction::Connect => self.open_connect_dialog(),
            MenuAction::Disconnect => self.disconnect(),
            MenuAction::Reconnect => {
                if self.mode == UiMode::Connect {
                    self.apply_connection_and_connect();
                } else {
                    self.start_connect();
                }
            }
            MenuAction::Quit => {
                self.persist_window();
                event_loop.exit();
            }
            MenuAction::Copy => self.do_copy(),
            MenuAction::Paste => self.do_paste(),
            MenuAction::TogglePanel => self.toggle_panel(),
            MenuAction::ToggleFullscreen => self.toggle_fullscreen(),
            MenuAction::ToggleDeveloper => {
                if !self.cfg.display.panel_visible {
                    self.cfg.display.panel_visible = true;
                }
                self.panel.developer = !self.panel.developer;
                if let Some(window) = &self.window {
                    self.recompute_layout(window.inner_size(), window.scale_factor());
                }
                self.dirty = true;
            }
            MenuAction::TestPattern => self.start_test_pattern(),
            MenuAction::ToggleAfterglow => {
                self.cfg.afterglow.enabled = !self.cfg.afterglow.enabled;
                self.panel.afterglow_enabled = self.cfg.afterglow.enabled;
                if self.cfg.afterglow.enabled && !self.cfg.display.panel_visible {
                    self.cfg.display.panel_visible = true;
                }
                if let Some(window) = &self.window {
                    self.recompute_layout(window.inner_size(), window.scale_factor());
                }
                self.persist_cfg();
                self.ag.clear_on_disconnect();
                self.menu
                    .set_status("Afterglow geändert – bitte neu verbinden");
                self.dirty = true;
            }
            MenuAction::ToggleProtocolTrace => {
                self.cfg.debug.protocol_trace = !self.cfg.debug.protocol_trace;
                self.persist_cfg();
                info!(
                    enabled = self.cfg.debug.protocol_trace,
                    "protocol trace toggled (takes effect on next start for default filter)"
                );
                self.menu.set_status(if self.cfg.debug.protocol_trace {
                    "Protokoll-Trace an (Config gespeichert; Log-Level ggf. neu starten)"
                } else {
                    "Protokoll-Trace aus"
                });
                self.dirty = true;
            }
            MenuAction::ShowShortcuts | MenuAction::About => self.dirty = true,
        }
    }

    fn do_copy(&mut self) {
        if self.mode == UiMode::Connect {
            if let Some(text) = self.connect_form.focused_text() {
                if let Err(e) = clipboard_set(text) {
                    self.connect_form.error = format!("Zwischenablage: {e}");
                } else {
                    self.menu.set_status("Feld kopiert");
                }
                self.dirty = true;
            }
            return;
        }
        let text = if self.selection.is_active() {
            copy_rect_text(&self.screen, &self.selection)
        } else {
            copy_screen_text(&self.screen)
        };
        match clipboard_set(&text) {
            Ok(()) => {
                self.menu
                    .set_status(format!("Kopiert ({} Zeichen)", text.len()));
            }
            Err(e) => {
                self.menu.set_status(format!("Clipboard: {e}"));
            }
        }
        self.dirty = true;
    }

    fn do_paste(&mut self) {
        if self.mode == UiMode::Connect {
            if self.connect_form.focused_text().is_some() {
                match clipboard_get() {
                    Ok(text) => {
                        if let Err(e) = self.connect_form.paste_text(&text) {
                            self.connect_form.error = e.into();
                        }
                    }
                    Err(e) => self.connect_form.error = format!("Zwischenablage: {e}"),
                }
                self.dirty = true;
            }
            return;
        }
        match clipboard_get() {
            Ok(text) => match paste_into_fields(&mut self.screen, &text) {
                PasteReport::Ok { written } => {
                    self.menu
                        .set_status(format!("Eingefügt: {written} Zeichen"));
                }
                PasteReport::Partial { written, message } => {
                    self.menu.set_status(format!("{message} ({written} ok)"));
                }
            },
            Err(e) => {
                self.menu.set_status(format!("Clipboard: {e}"));
            }
        }
        self.dirty = true;
    }

    fn send_aid(&mut self, aid: u8) {
        let rec = build_aid_record(&self.screen, aid);
        let bytes = rec.payload.len();
        info!(aid, bytes, "send AID");
        self.last_aid = Some(aid);
        self.recent_frames
            .push(format!("TX AID {aid:02X} {bytes} B"));
        if self.recent_frames.len() > 32 {
            self.recent_frames.remove(0);
        }
        if let Some(net) = &self.net {
            net.send_record(&rec);
        }
        // Later buffered keys belong to the next host-unlock cycle.
        lock_after_send(&mut self.screen);
        self.dirty = true;
    }

    fn poll_net(&mut self) {
        let Some(net) = &self.net else {
            return;
        };
        let mut need_layout = false;
        for _ in 0..64 {
            match net.try_recv() {
                Ok(NetEvent::Connecting) => {
                    self.conn_status = format!(
                        "VERBINDE {} {}:{}",
                        if self.cfg.connection.tls {
                            "TLS"
                        } else {
                            "TCP"
                        },
                        self.cfg.connection.host,
                        self.cfg.connection.port
                    );
                    self.dirty = true;
                }
                Ok(NetEvent::Connected) => {
                    self.conn_status = format!(
                        "VERBUNDEN · {} · {}:{}",
                        if self.cfg.connection.tls {
                            "TLS VERIFIZIERT"
                        } else {
                            "UNVERSCHLÜSSELT"
                        },
                        self.cfg.connection.host,
                        self.cfg.connection.port
                    );
                    self.dirty = true;
                }
                Ok(NetEvent::Negotiated) => {
                    info!("negotiated");
                    self.dirty = true;
                }
                Ok(NetEvent::Afterglow(buf)) => {
                    if !self.cfg.afterglow.enabled {
                        continue;
                    }
                    let replies = self.ag.on_logical(&buf);
                    if self.ag.active() {
                        self.panel.afterglow_enabled = true;
                        if self.ag.panel_doc.is_some() || self.ag.transfer.is_some() {
                            self.cfg.display.panel_visible = true;
                        }
                    }
                    if let Some(net) = &self.net {
                        for wire in replies {
                            net.send_bytes(wire);
                        }
                    }
                    self.dirty = true;
                }
                Ok(NetEvent::Record(rec)) => {
                    let dump = format!("RX {:02X} {} B", rec.opcode, rec.payload.len());
                    self.recent_frames.push(dump);
                    if self.recent_frames.len() > 32 {
                        self.recent_frames.remove(0);
                    }
                    let was_error = self.screen.keyboard == KeyboardState::Error;
                    let prev_dims = (self.screen.cols, self.screen.rows);
                    // Clear Unit clears Afterglow refs (spec §5.3).
                    if rec.payload.windows(2).any(|w| w == [0x04, 0x40]) {
                        self.ag.ref_map = None;
                    }
                    let result =
                        apply_record(&mut self.screen, &rec, &self.cfg.connection.terminal_type);
                    for w in result.warnings {
                        warn!(%w);
                        self.screen.warning_text = w;
                    }
                    for out in result.outbound {
                        info!(bytes = out.payload.len(), "send outbound record");
                        if let Some(net) = &self.net {
                            net.send_record(&out);
                        }
                    }
                    if (self.screen.cols, self.screen.rows) != prev_dims {
                        need_layout = true;
                    }
                    if self.screen.keyboard == KeyboardState::Error && !was_error {
                        self.typeahead.discard_on_error();
                        if self.typeahead.take_discarded_flag() {
                            self.menu.set_status("Type-Ahead verworfen (Fehler)");
                        }
                    }
                    self.dirty = true;
                }
                Ok(NetEvent::Disconnected(reason)) => {
                    warn!(%reason, "disconnected");
                    self.conn_status = format!("GETRENNT · {reason}");
                    self.reset_session();
                    self.dirty = true;
                    break;
                }
                Ok(NetEvent::Error(e)) => {
                    warn!(%e, "net error");
                    self.conn_status = "VERBINDUNGSFEHLER".into();
                    self.connect_form.error = format!("Verbindung fehlgeschlagen: {e}");
                    self.mode = UiMode::Connect;
                    self.reset_session();
                    self.dirty = true;
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.conn_status = "GETRENNT".into();
                    self.reset_session();
                    self.dirty = true;
                    break;
                }
            }
        }
        if need_layout {
            if let Some(window) = &self.window {
                self.recompute_layout(window.inner_size(), window.scale_factor());
            }
        }
        self.flush_typeahead();
    }

    fn flush_typeahead(&mut self) {
        if self.screen.keyboard != KeyboardState::Unlocked {
            return;
        }
        while self.screen.keyboard == KeyboardState::Unlocked {
            let Some(key) = self.typeahead.pop_front() else {
                break;
            };
            self.dispatch_term_key(key, None);
            if matches!(
                self.screen.keyboard,
                KeyboardState::Locked | KeyboardState::Error
            ) {
                break;
            }
        }
    }

    fn paint(&mut self) {
        let (Some(window), Some((_, surface))) = (&self.window, self.surface.as_mut()) else {
            return;
        };
        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        let w = NonZeroU32::new(size.width).unwrap();
        let h = NonZeroU32::new(size.height).unwrap();
        if surface.resize(w, h).is_err() {
            return;
        }
        let mut buffer = match surface.buffer_mut() {
            Ok(b) => b,
            Err(_) => return,
        };
        let stride = size.width as usize;
        let pixels: &mut [u32] = &mut buffer;
        let scale = window.scale_factor();
        let toggles = ToggleState {
            afterglow: self.cfg.afterglow.enabled || self.ag.active(),
            protocol_trace: self.cfg.debug.protocol_trace,
            panel: self.cfg.display.panel_visible,
            fullscreen: self.fullscreen,
            developer: self.panel.developer,
        };
        if self.ag.active() {
            self.panel.afterglow_enabled = true;
        }

        if let Some(layout) = &self.layout {
            if self.mode == UiMode::Connect {
                for px in pixels.iter_mut() {
                    *px = self.renderer.colors.background;
                }
                self.connect_hits = self.renderer.render_connect_dialog(
                    pixels,
                    stride,
                    size.width,
                    size.height,
                    layout.content_y,
                    scale,
                    &self.connect_form,
                    &self.conn_status,
                );
            } else {
                self.renderer.render(
                    pixels,
                    stride,
                    layout,
                    &self.screen,
                    &self.cfg.display,
                    &self.conn_status,
                    &self.cfg.connection.terminal_type,
                    &self.panel,
                    &mut self.ag,
                    self.hover_cell,
                    self.last_aid,
                    &self.recent_frames,
                    &self.selection,
                );
            }
            self.menu_hits = self
                .renderer
                .render_menu_bar(pixels, stride, layout, scale, &self.menu, &toggles);
        }
        let _ = buffer.present();
        self.dirty = false;
    }

    fn dispatch_term_key(&mut self, term_key: TermKey, event_loop: Option<&ActiveEventLoop>) {
        match term_key {
            TermKey::CtrlC => {
                self.do_copy();
                return;
            }
            TermKey::CtrlV => {
                self.do_paste();
                return;
            }
            _ => {}
        }

        if self.mode == UiMode::Connect {
            let action = handle_connect_key(&mut self.connect_form, term_key);
            self.handle_connect_action(action);
            match term_key {
                TermKey::AltEnter => self.toggle_fullscreen(),
                TermKey::AltP => self.toggle_panel(),
                _ => {}
            }
            return;
        }

        match term_key {
            TermKey::AltPageUp => {
                if self.ag.page_delta(-1) {
                    self.dirty = true;
                }
                return;
            }
            TermKey::AltPageDown => {
                if self.ag.page_delta(1) {
                    self.dirty = true;
                }
                return;
            }
            TermKey::AltZoomIn => {
                if self.ag.zoom_delta(1.25) {
                    self.dirty = true;
                }
                return;
            }
            TermKey::AltZoomOut => {
                if self.ag.zoom_delta(0.8) {
                    self.dirty = true;
                }
                return;
            }
            _ => {}
        }

        match handle_key(&mut self.screen, term_key) {
            InputAction::None => {}
            InputAction::Redraw => self.dirty = true,
            InputAction::TogglePanel => self.toggle_panel(),
            InputAction::ToggleFullscreen => self.toggle_fullscreen(),
            InputAction::Reconnect => self.open_connect_dialog(),
            InputAction::SendAid(aid) => {
                if aid == proto5250::AID_F2 && self.ag.panel_cap() {
                    self.handle_afterglow_f2();
                } else {
                    self.send_aid(aid);
                }
            }
        }
        let _ = event_loop;
    }

    fn handle_afterglow_f2(&mut self) {
        let row = self.screen.cursor_row as u16;
        let col = self.screen.cursor_col as u16;
        let field_value = self
            .screen
            .active_field()
            .filter(|&idx| !screen::is_nondisplay(self.screen.fields[idx].attr))
            .map(|idx| self.screen.field_text(idx));
        let (wires, toggle) = self.ag.on_display_key(row, col, field_value);
        if toggle {
            self.toggle_panel();
        }
        if !wires.is_empty() {
            self.cfg.display.panel_visible = true;
            if let Some(net) = &self.net {
                for w in wires {
                    net.send_bytes(w);
                }
            }
            self.dirty = true;
        }
    }

    fn on_key(&mut self, event: KeyEvent, event_loop: &ActiveEventLoop) {
        if event.state != ElementState::Pressed {
            return;
        }

        // Holding Enter must not count as a second deletion confirmation.
        if self.mode == UiMode::Connect
            && self.connect_form.focus == crate::connect_ui::ConnectField::DeleteProfile
            && event.repeat
            && matches!(
                event.physical_key,
                PhysicalKey::Code(KeyCode::Enter | KeyCode::NumpadEnter)
            )
        {
            return;
        }

        // Alt+mnemonic for menus (ASSUMPTION(MENU-D)).
        if let Some(ch) = alt_mnemonic(&event, self.modifiers) {
            let action = self.menu.handle_mnemonic(ch);
            if action != MenuAction::None {
                self.apply_menu_action(action, event_loop);
                return;
            }
        }

        let Some(term_key) = map_key(&event, self.modifiers) else {
            return;
        };

        if self.menu.is_open() {
            let toggles = self.toggles();
            let action = self.menu.handle_key(term_key, &toggles);
            self.apply_menu_action(action, event_loop);
            return;
        }

        // Type-ahead when locked (session only).
        if self.mode == UiMode::Session && self.screen.keyboard != KeyboardState::Unlocked {
            if matches!(
                term_key,
                TermKey::AltP
                    | TermKey::AltEnter
                    | TermKey::CtrlShiftR
                    | TermKey::CtrlC
                    | TermKey::CtrlV
            ) {
                self.dispatch_term_key(term_key, Some(event_loop));
                return;
            }
            if term_key == TermKey::Escape && self.screen.keyboard == KeyboardState::Error {
                self.dispatch_term_key(term_key, Some(event_loop));
                return;
            }
            if self.typeahead.push(term_key) {
                self.dirty = true;
            }
            return;
        }

        self.dispatch_term_key(term_key, Some(event_loop));
    }

    fn on_mouse_press(&mut self, button: MouseButton, event_loop: &ActiveEventLoop) {
        if button != MouseButton::Left {
            return;
        }
        let (x, y) = self.cursor_pos;
        let xi = x as i32;
        let yi = y as i32;

        // Menu bar hit.
        if let Some(layout) = &self.layout {
            if yi < layout.menu_h as i32 {
                let action = self.menu.click_bar(xi, &self.menu_hits.title_ranges);
                self.apply_menu_action(action, event_loop);
                return;
            }
            if self.menu.is_open() {
                if let (Some(dx), Some(dw)) = (self.menu_hits.dropdown_x, self.menu_hits.dropdown_w)
                {
                    if xi >= dx && xi < dx + dw {
                        let toggles = self.toggles();
                        let action =
                            self.menu
                                .click_dropdown(yi, &self.menu_hits.item_rects, &toggles);
                        self.apply_menu_action(action, event_loop);
                        return;
                    }
                }
                self.menu.close();
                self.dirty = true;
                return;
            }
        }

        if self.mode == UiMode::Connect {
            if let Some(hit) = self
                .connect_hits
                .iter()
                .find(|hit| hit.contains(xi, yi))
                .copied()
            {
                let action = self.connect_form.click(hit.field, hit.caret_at(xi));
                self.handle_connect_action(action);
            }
            return;
        }

        let Some(layout) = &self.layout else {
            return;
        };
        let Some((row, col)) = pixel_to_cell(layout, self.screen.rows, x, y) else {
            return;
        };

        // Hotspot click.
        let hotspots = find_hotspots(&self.screen);
        if let Some(hs) = hotspot_at(&hotspots, row, col) {
            if hs.label.chars().all(|c| c.is_ascii_digit()) {
                // Menu number: type digits then Enter.
                for ch in hs.label.chars() {
                    let _ = crate::input::type_char_for_paste(&mut self.screen, ch);
                }
                self.send_aid(proto5250::AID_ENTER);
                return;
            }
            self.send_aid(hs.aid);
            return;
        }

        if self.modifiers.shift_key() {
            let pos = CellPos { row, col };
            if let Some(anchor) = self.selection.anchor {
                self.selection.set_range(anchor, pos);
            } else {
                self.selection.set_range(pos, pos);
            }
            self.dirty = true;
            return;
        }

        self.selection.clear();
        if click_set_cursor(&mut self.screen, row, col) {
            self.selecting = true;
            self.selection.anchor = Some(CellPos { row, col });
            self.selection.focus = Some(CellPos { row, col });
            self.dirty = true;
        }
    }

    fn on_mouse_release(&mut self, button: MouseButton) {
        if button == MouseButton::Left {
            self.selecting = false;
        }
    }

    fn on_mouse_move(&mut self, x: f64, y: f64) {
        self.cursor_pos = (x, y);
        let xi = x as i32;
        let yi = y as i32;

        // Menubar hover / tracking (also while a dropdown is open).
        if let Some(layout) = &self.layout {
            if self
                .menu
                .hover(xi, yi, &self.menu_hits, layout.menu_h as i32)
            {
                self.dirty = true;
            }
            let cell = pixel_to_cell(layout, self.screen.rows, x, y);
            if cell != self.hover_cell {
                self.hover_cell = cell;
                if self.ag.ref_map.is_some() {
                    self.dirty = true;
                }
            }
        }

        if !self.selecting {
            return;
        }
        let Some(layout) = &self.layout else {
            return;
        };
        let Some((row, col)) = pixel_to_cell(layout, self.screen.rows, x, y) else {
            return;
        };
        if let Some(anchor) = self.selection.anchor {
            self.selection.set_range(anchor, CellPos { row, col });
            self.dirty = true;
        }
    }

    fn persist_window(&mut self) {
        if let Some(window) = &self.window {
            let size = window.inner_size();
            let scale = window.scale_factor();
            self.cfg.window.width = (size.width as f64 / scale).round() as u32;
            self.cfg.window.height = (size.height as f64 / scale).round() as u32;
            if let Ok(pos) = window.outer_position() {
                self.cfg.window.x = Some(pos.x);
                self.cfg.window.y = Some(pos.y);
            }
            self.cfg.window.fullscreen = self.fullscreen;
        }
        self.persist_cfg();
    }
}

fn alt_mnemonic(event: &KeyEvent, mods: ModifiersState) -> Option<char> {
    if !mods.alt_key() || mods.control_key() {
        return None;
    }
    match event.physical_key {
        PhysicalKey::Code(KeyCode::KeyD) => Some('d'),
        PhysicalKey::Code(KeyCode::KeyB) => Some('b'),
        PhysicalKey::Code(KeyCode::KeyN) => Some('n'),
        PhysicalKey::Code(KeyCode::KeyE) => Some('e'),
        PhysicalKey::Code(KeyCode::KeyH) => Some('h'),
        _ => None,
    }
}

fn map_key(event: &KeyEvent, mods: ModifiersState) -> Option<TermKey> {
    let alt = mods.alt_key();
    let ctrl = mods.control_key();
    let shift = mods.shift_key();
    let clipboard_modifier = ctrl || (cfg!(target_os = "macos") && mods.super_key());

    match event.physical_key {
        PhysicalKey::Code(KeyCode::AltLeft) | PhysicalKey::Code(KeyCode::AltRight) => None,
        PhysicalKey::Code(KeyCode::Enter) if alt => Some(TermKey::AltEnter),
        PhysicalKey::Code(KeyCode::KeyP) if alt => Some(TermKey::AltP),
        PhysicalKey::Code(KeyCode::PageUp) if alt => Some(TermKey::AltPageUp),
        PhysicalKey::Code(KeyCode::PageDown) if alt => Some(TermKey::AltPageDown),
        PhysicalKey::Code(KeyCode::Equal) | PhysicalKey::Code(KeyCode::NumpadAdd) if alt => {
            Some(TermKey::AltZoomIn)
        }
        PhysicalKey::Code(KeyCode::Minus) | PhysicalKey::Code(KeyCode::NumpadSubtract) if alt => {
            Some(TermKey::AltZoomOut)
        }
        PhysicalKey::Code(KeyCode::KeyC) if clipboard_modifier && !alt => Some(TermKey::CtrlC),
        PhysicalKey::Code(KeyCode::KeyV) if clipboard_modifier && !alt => Some(TermKey::CtrlV),
        PhysicalKey::Code(KeyCode::KeyR) if ctrl && shift => Some(TermKey::CtrlShiftR),
        PhysicalKey::Code(KeyCode::Enter) if !alt => Some(TermKey::Enter),
        PhysicalKey::Code(KeyCode::NumpadEnter) => Some(TermKey::NumpadEnter),
        PhysicalKey::Code(KeyCode::Tab) if shift => Some(TermKey::BackTab),
        PhysicalKey::Code(KeyCode::Tab) => Some(TermKey::Tab),
        PhysicalKey::Code(KeyCode::Backspace) => Some(TermKey::Backspace),
        PhysicalKey::Code(KeyCode::Delete) => Some(TermKey::Delete),
        PhysicalKey::Code(KeyCode::ArrowLeft) => Some(TermKey::Left),
        PhysicalKey::Code(KeyCode::ArrowRight) => Some(TermKey::Right),
        PhysicalKey::Code(KeyCode::ArrowUp) => Some(TermKey::Up),
        PhysicalKey::Code(KeyCode::ArrowDown) => Some(TermKey::Down),
        PhysicalKey::Code(KeyCode::Home) => Some(TermKey::Home),
        PhysicalKey::Code(KeyCode::End) => Some(TermKey::End),
        PhysicalKey::Code(KeyCode::Insert) => Some(TermKey::Insert),
        PhysicalKey::Code(KeyCode::Escape) => Some(TermKey::Escape),
        PhysicalKey::Code(KeyCode::PageUp) => Some(TermKey::PageUp),
        PhysicalKey::Code(KeyCode::PageDown) => Some(TermKey::PageDown),
        PhysicalKey::Code(code)
            if matches!(
                code,
                KeyCode::F1
                    | KeyCode::F2
                    | KeyCode::F3
                    | KeyCode::F4
                    | KeyCode::F5
                    | KeyCode::F6
                    | KeyCode::F7
                    | KeyCode::F8
                    | KeyCode::F9
                    | KeyCode::F10
                    | KeyCode::F11
                    | KeyCode::F12
            ) =>
        {
            let n = match code {
                KeyCode::F1 => 1,
                KeyCode::F2 => 2,
                KeyCode::F3 => 3,
                KeyCode::F4 => 4,
                KeyCode::F5 => 5,
                KeyCode::F6 => 6,
                KeyCode::F7 => 7,
                KeyCode::F8 => 8,
                KeyCode::F9 => 9,
                KeyCode::F10 => 10,
                KeyCode::F11 => 11,
                KeyCode::F12 => 12,
                _ => return None,
            };
            Some(TermKey::Function { n, shift })
        }
        _ => {
            if alt || ctrl {
                return None;
            }
            if let Some(text) = &event.text {
                let mut chars = text.chars();
                if let Some(ch) = chars.next() {
                    if chars.next().is_none() && !ch.is_control() {
                        return Some(TermKey::Char(ch));
                    }
                }
            }
            None
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("Open5250")
            .with_min_inner_size(LogicalSize::new(480, 400))
            .with_inner_size(LogicalSize::new(
                self.cfg.window.width.max(640),
                self.cfg.window.height.max(480),
            ))
            // Maximized window chrome (not borderless fullscreen).
            .with_maximized(!self.fullscreen);
        let window = Arc::new(event_loop.create_window(attrs).expect("create window"));
        if !self.fullscreen {
            if let (Some(x), Some(y)) = (self.cfg.window.x, self.cfg.window.y) {
                // Position only applies once the user restores from maximized.
                window.set_outer_position(PhysicalPosition::new(x, y));
            }
        }
        if self.fullscreen {
            window.set_fullscreen(Some(Fullscreen::Borderless(None)));
        }
        let context = softbuffer::Context::new(window.clone()).expect("softbuffer context");
        let surface =
            softbuffer::Surface::new(&context, window.clone()).expect("softbuffer surface");
        self.surface = Some((context, surface));
        let size = window.inner_size();
        let scale = window.scale_factor();
        self.window = Some(window);
        self.recompute_layout(size, scale);
        if self.pending_auto_connect {
            self.pending_auto_connect = false;
            self.start_connect();
        }
        self.dirty = true;
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                self.persist_window();
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                if let Some(window) = &self.window {
                    self.recompute_layout(size, window.scale_factor());
                }
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let Some(window) = &self.window {
                    self.recompute_layout(window.inner_size(), scale_factor);
                }
            }
            WindowEvent::RedrawRequested => {
                self.paint();
            }
            WindowEvent::ModifiersChanged(m) => {
                self.modifiers = m.state();
            }
            WindowEvent::KeyboardInput { event, .. } => {
                self.on_key(event, event_loop);
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.on_mouse_move(position.x, position.y);
            }
            WindowEvent::MouseInput { state, button, .. } => match state {
                ElementState::Pressed => self.on_mouse_press(button, event_loop),
                ElementState::Released => self.on_mouse_release(button),
            },
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        event_loop.set_control_flow(ControlFlow::wait_duration(
            std::time::Duration::from_millis(16),
        ));
        self.poll_net();
        if self.menu.tick_status() {
            self.dirty = true;
        }
        if self.dirty {
            if let Some(window) = &self.window {
                window.request_redraw();
            }
        }
    }
}

#[cfg(test)]
mod session_tests {
    use super::*;

    #[test]
    fn named_profiles_create_switch_rename_and_require_confirmed_delete() {
        let path = std::env::temp_dir().join(format!(
            "open5250-profile-test-{}-{}.toml",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let cfg = Config::default();
        let original_connection = cfg.connection.clone();
        let mut app = App::new(cfg, false, false, Some(path.clone())).unwrap();

        app.connect_form.profile_name = "Office".into();
        app.connect_form.host = "office.example".into();
        app.connect_form.tls = true;
        app.handle_connect_action(ConnectAction::SaveProfile);
        assert!(app.cfg.host_profiles["Office"].tls);
        app.handle_connect_action(ConnectAction::CycleProfile(true));
        assert!(app.connect_form.profile.is_none());
        assert_eq!(app.connect_form.host, original_connection.host);

        app.connect_form.profile_name = "Office".into();
        app.handle_connect_action(ConnectAction::SaveProfile);
        assert!(app.connect_form.error.contains("existiert"));
        app.handle_connect_action(ConnectAction::CycleProfile(true));
        assert_eq!(app.connect_form.host, "office.example");
        app.connect_form.profile_name = "Office renamed".into();
        app.connect_form.port = "992".into();
        app.handle_connect_action(ConnectAction::SaveProfile);
        let saved = load_config(Some(&path)).unwrap();
        assert_eq!(saved.connection, original_connection);
        assert!(!saved.host_profiles.contains_key("Office"));
        assert_eq!(saved.host_profiles["Office renamed"].port, 992);
        assert!(!std::fs::read_to_string(&path).unwrap().contains("password"));

        app.handle_connect_action(ConnectAction::DeleteProfile);
        assert!(load_config(Some(&path))
            .unwrap()
            .host_profiles
            .contains_key("Office renamed"));
        app.handle_connect_action(ConnectAction::Redraw);
        app.handle_connect_action(ConnectAction::DeleteProfile);
        assert!(load_config(Some(&path))
            .unwrap()
            .host_profiles
            .contains_key("Office renamed"));
        app.handle_connect_action(ConnectAction::DeleteProfile);
        let saved = load_config(Some(&path)).unwrap();
        assert_eq!(saved.connection, original_connection);
        assert!(saved.host_profiles.is_empty());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn escape_resets_unsaved_connection_form_edits() {
        let cfg = Config::default();
        let host = cfg.connection.host.clone();
        let mut app = App::new(cfg, false, false, None).unwrap();
        app.connect_form.host = "other.example".into();

        app.dispatch_term_key(TermKey::Escape, None);

        assert_eq!(app.connect_form.host, host);
        assert!(app.mode == UiMode::Connect);
    }

    #[test]
    fn buffered_keys_after_enter_wait_for_the_next_unlock() {
        let mut app = App::new(Config::default(), false, true, None).unwrap();
        app.screen.keyboard = KeyboardState::Locked;
        assert!(app.typeahead.push(TermKey::Enter));
        assert!(app.typeahead.push(TermKey::Char('b')));
        app.flush_typeahead();
        assert_eq!(app.last_aid, None);

        app.screen.keyboard = KeyboardState::Unlocked;
        app.flush_typeahead();

        assert_eq!(app.last_aid, Some(proto5250::AID_ENTER));
        assert_eq!(app.screen.keyboard, KeyboardState::Locked);
        assert!(matches!(
            app.typeahead.pop_front(),
            Some(TermKey::Char('b'))
        ));
        assert!(app.typeahead.pop_front().is_none());
    }
}
