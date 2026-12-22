//! Configuration file and CLI overrides.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::Parser;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Parser)]
#[command(name = "open5250", version, about = "Open5250 TN5250 desktop client")]
pub struct Cli {
    /// Host to connect to
    #[arg(long)]
    pub host: Option<String>,

    /// TCP port
    #[arg(long)]
    pub port: Option<u16>,

    /// Require TLS before starting TN5250 (IBM i normally uses port 992)
    #[arg(long)]
    pub tls: bool,

    /// Terminal type (IBM-3179-2 or IBM-3477-FC)
    #[arg(long)]
    pub terminal_type: Option<String>,

    /// EBCDIC code page CCSID (273 or 37)
    #[arg(long)]
    pub codepage: Option<u16>,

    /// Skip the connection dialog and show the test pattern
    #[arg(long, default_value_t = false)]
    pub test_pattern: bool,

    /// Skip the connection dialog and connect immediately with config/CLI values
    #[arg(long, default_value_t = false)]
    pub auto_connect: bool,

    /// Optional path to config file
    #[arg(long)]
    pub config: Option<PathBuf>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub connection: ConnectionConfig,
    pub host_profiles: std::collections::BTreeMap<String, ConnectionConfig>,
    pub display: DisplayConfig,
    pub colors: ColorConfig,
    pub window: WindowConfig,
    pub keys: KeysConfig,
    pub afterglow: AfterglowConfig,
    pub debug: DebugConfig,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AfterglowConfig {
    /// When false (default), Afterglow UI/capabilities stay off.
    pub enabled: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DebugConfig {
    /// When true, prefer verbose protocol logging (O-010 UI toggle).
    pub protocol_trace: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConnectionConfig {
    pub host: String,
    pub port: u16,
    pub tls: bool,
    pub terminal_type: String,
    pub codepage: u16,
    pub device_name: Option<String>,
}

impl Default for ConnectionConfig {
    fn default() -> Self {
        Self {
            host: "localhost".into(),
            port: 2323,
            tls: false,
            terminal_type: "IBM-3179-2".into(),
            codepage: 273,
            device_name: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DisplayConfig {
    pub font: String,
    pub panel_visible: bool,
    pub panel_ratio: f64,
    pub underline_input_fields: bool,
    pub highlight_active_field: bool,
    pub cursor_blink: bool,
}

impl Default for DisplayConfig {
    fn default() -> Self {
        Self {
            font: "builtin:IBM Plex Mono".into(),
            panel_visible: false,
            panel_ratio: 0.32,
            underline_input_fields: true,
            highlight_active_field: true,
            cursor_blink: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorConfig {
    pub background: String,
    pub green: String,
    pub white: String,
    pub red: String,
    pub blue: String,
    pub turquoise: String,
    pub yellow: String,
    pub pink: String,
    pub active_field_bg: String,
    pub panel_bg: String,
}

impl Default for ColorConfig {
    fn default() -> Self {
        Self {
            background: "#000000".into(),
            green: "#33FF66".into(),
            white: "#F2F2F2".into(),
            red: "#FF4040".into(),
            blue: "#5A8CFF".into(),
            turquoise: "#40E0E0".into(),
            yellow: "#FFE040".into(),
            pink: "#FF60C0".into(),
            active_field_bg: "#0F2A14".into(),
            panel_bg: "#0B0B0B".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowConfig {
    pub width: u32,
    pub height: u32,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub fullscreen: bool,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 800,
            x: None,
            y: None,
            fullscreen: false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct KeysConfig {
    // Reserved for key overrides; defaults live in input.rs.
}

impl Config {
    pub fn screen_dims(&self) -> (u32, u32) {
        if self.connection.terminal_type.contains("3477")
            || self.connection.terminal_type.contains("3180")
            || self.connection.terminal_type.contains("-FC")
        {
            (132, 27)
        } else {
            (80, 24)
        }
    }

    pub fn apply_cli(&mut self, cli: &Cli) {
        if cli.tls {
            self.connection.tls = true;
        }
        if let Some(host) = &cli.host {
            self.connection.host = host.clone();
        }
        if let Some(port) = cli.port {
            self.connection.port = port;
        }
        if let Some(tt) = &cli.terminal_type {
            self.connection.terminal_type = tt.clone();
        }
        if let Some(cp) = cli.codepage {
            self.connection.codepage = cp;
        }
    }
}

/// Platform config directory: `~/.config/open5250` or `%APPDATA%\Open5250`.
pub fn config_dir() -> PathBuf {
    if let Ok(override_dir) = std::env::var("OPEN5250_CONFIG_DIR") {
        return PathBuf::from(override_dir);
    }
    #[cfg(windows)]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            return PathBuf::from(appdata).join("Open5250");
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".config").join("open5250");
    }
    PathBuf::from(".config").join("open5250")
}

pub fn config_path() -> PathBuf {
    config_dir().join("open5250.toml")
}

pub fn load_config(path: Option<&Path>) -> Result<Config> {
    let path = path.map(Path::to_path_buf).unwrap_or_else(config_path);
    if !path.exists() {
        let cfg = Config::default();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).ok();
        }
        let text = toml::to_string_pretty(&cfg).unwrap_or_default();
        let _ = fs::write(&path, text);
        return Ok(cfg);
    }
    let text =
        fs::read_to_string(&path).with_context(|| format!("reading config {}", path.display()))?;
    let cfg: Config =
        toml::from_str(&text).with_context(|| format!("parsing config {}", path.display()))?;
    Ok(cfg)
}

pub fn save_config(cfg: &Config, path: Option<&Path>) -> Result<()> {
    let path = path.map(Path::to_path_buf).unwrap_or_else(config_path);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let text = toml::to_string_pretty(cfg)?;
    fs::write(&path, text)?;
    Ok(())
}

/// Parse `#RRGGBB` into 0xRRGGBB.
pub fn parse_hex_color(s: &str) -> u32 {
    let s = s.trim().trim_start_matches('#');
    u32::from_str_radix(s, 16).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_screen_dims() {
        let cfg = Config::default();
        assert_eq!(cfg.screen_dims(), (80, 24));
        let mut wide = cfg.clone();
        wide.connection.terminal_type = "IBM-3477-FC".into();
        assert_eq!(wide.screen_dims(), (132, 27));
    }

    #[test]
    fn afterglow_and_panel_defaults() {
        let cfg = Config::default();
        assert!(!cfg.afterglow.enabled);
        assert!(!cfg.display.panel_visible);
        assert!(!cfg.debug.protocol_trace);
    }

    #[test]
    fn parse_colors() {
        assert_eq!(parse_hex_color("#33FF66"), 0x33_FF_66);
        assert_eq!(parse_hex_color("000000"), 0);
    }
}

#[cfg(test)]
mod profile_tests {
    use super::*;

    #[test]
    fn legacy_connection_loads_without_named_profiles() {
        let cfg: Config =
            toml::from_str("[connection]\nhost = \"ibmi.local\"\nport = 23\n").unwrap();
        assert_eq!(cfg.connection.host, "ibmi.local");
        assert!(cfg.host_profiles.is_empty());
    }

    #[test]
    fn profiles_round_trip_without_changing_last_endpoint() {
        let mut cfg = Config::default();
        let host = ConnectionConfig {
            host: "ibmi.example".into(),
            port: 992,
            tls: true,
            device_name: Some("TERM01".into()),
            ..ConnectionConfig::default()
        };
        cfg.host_profiles.insert("Testsystem".into(), host.clone());
        let serialized = toml::to_string(&cfg).unwrap();
        let loaded: Config = toml::from_str(&serialized).unwrap();
        assert_eq!(loaded.connection, cfg.connection);
        assert_eq!(loaded.host_profiles["Testsystem"], host);
    }
}
