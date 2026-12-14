//! Field Format Word helpers (SA21-9247 / Wireshark tn5250).

/// FFW identification bits in byte 1 must be `01xxxxxx` (`0x40` with mask `0xC0`).
pub const FFW_ID: u8 = 0x40;

pub const FFW_BYPASS: u8 = 0x20;
pub const FFW_DUP: u8 = 0x10;
pub const FFW_MDT: u8 = 0x08;

pub const FFW_SHIFT_ALPHA: u8 = 0x00;
pub const FFW_SHIFT_NUMERIC_ONLY: u8 = 0x03;
pub const FFW_SHIFT_SIGNED_NUMERIC: u8 = 0x07;

pub const FFW_AUTO_ENTER: u8 = 0x80;
pub const FFW_FER: u8 = 0x40;
pub const FFW_MONOCASE: u8 = 0x20;
pub const FFW_MANDATORY_ENTER: u8 = 0x08;

/// Alphanumeric input retaining the user's capitalization.
pub fn ffw_alpha_mixed() -> [u8; 2] {
    [FFW_ID | FFW_SHIFT_ALPHA, 0x00]
}

/// Alphanumeric input, monocase (force uppercase).
pub fn ffw_alpha_upper() -> [u8; 2] {
    [FFW_ID | FFW_SHIFT_ALPHA, FFW_MONOCASE]
}

/// Numeric-only input field.
pub fn ffw_numeric_only() -> [u8; 2] {
    [FFW_ID | FFW_SHIFT_NUMERIC_ONLY, 0x00]
}

/// Protected / bypass field (rarely used; prefer plain SBA text for output).
pub fn ffw_bypass() -> [u8; 2] {
    [FFW_ID | FFW_BYPASS, 0x00]
}
