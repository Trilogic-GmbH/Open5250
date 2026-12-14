//! Telnet and 5250 constants verified against RFCs / IBM SA21-9247.
//!
//! See `docs/protocol-notes.md` for sources and deviations from the spike draft.

// --- Telnet (RFC 854, RFC 855) ---
pub const IAC: u8 = 0xFF;
pub const SE: u8 = 0xF0;
pub const NOP: u8 = 0xF1;
pub const DM: u8 = 0xF2;
pub const BRK: u8 = 0xF3;
pub const IP: u8 = 0xF4;
pub const AO: u8 = 0xF5;
pub const AYT: u8 = 0xF6;
pub const EC: u8 = 0xF7;
pub const EL: u8 = 0xF8;
pub const GA: u8 = 0xF9;
pub const SB: u8 = 0xFA;
pub const WILL: u8 = 0xFB;
pub const WONT: u8 = 0xFC;
pub const DO: u8 = 0xFD;
pub const DONT: u8 = 0xFE;

/// Telnet End-of-Record *command* used as record terminator (RFC 885).
pub const EOR_CMD: u8 = 0xEF;

// --- Telnet options ---
pub const OPT_BINARY: u8 = 0x00; // RFC 856
pub const OPT_SGA: u8 = 0x03; // RFC 858 Suppress Go Ahead
pub const OPT_TERMINAL_TYPE: u8 = 0x18; // RFC 1091
pub const OPT_EOR: u8 = 0x19; // RFC 885
pub const OPT_NEW_ENVIRON: u8 = 0x27; // RFC 1572

// Terminal-type subnegotiation (RFC 1091)
pub const TERM_IS: u8 = 0x00;
pub const TERM_SEND: u8 = 0x01;

// NEW-ENVIRON subnegotiation (RFC 1572)
pub const ENV_IS: u8 = 0x00;
pub const ENV_SEND: u8 = 0x01;
pub const ENV_VAR: u8 = 0x00;
pub const ENV_VALUE: u8 = 0x01;
pub const ENV_ESC: u8 = 0x02;
pub const ENV_USERVAR: u8 = 0x03;

// --- 5250 record header (RFC 1205 §3) ---
pub const RECORD_TYPE_GDS: u16 = 0x12A0;
/// Afterglow document/panel records (spec 0.2).
pub const RECORD_TYPE_AFTERGLOW: u16 = 0xAF01;
pub const VAR_HDR_LEN: u8 = 0x04;

pub const OPCODE_NOOP: u8 = 0x00;
pub const OPCODE_INVITE: u8 = 0x01;
pub const OPCODE_OUTPUT_ONLY: u8 = 0x02;
pub const OPCODE_PUT_GET: u8 = 0x03;
pub const OPCODE_SAVE_SCREEN: u8 = 0x04;
pub const OPCODE_RESTORE_SCREEN: u8 = 0x05;
pub const OPCODE_READ_IMMEDIATE: u8 = 0x06;
pub const OPCODE_READ_SCREEN: u8 = 0x08;
pub const OPCODE_CANCEL_INVITE: u8 = 0x0A;
pub const OPCODE_TURN_ON_MSG_LIGHT: u8 = 0x0B;
pub const OPCODE_TURN_OFF_MSG_LIGHT: u8 = 0x0C;

// --- 5250 data stream (IBM SA21-9247 / Wireshark tn5250 / lib5250 codes5250.h) ---
pub const ESC: u8 = 0x04;
pub const CMD_CLEAR_UNIT: u8 = 0x40;
/// Clear Unit Alternate — parm `0x00` selects 27×132 (Wireshark / SA21-9247).
pub const CMD_CLEAR_UNIT_ALTERNATE: u8 = 0x20;
pub const CMD_WRITE_TO_DISPLAY: u8 = 0x11;
/// Save Screen Immediate (payload after ESC; reply uses ESC Restore).
pub const CMD_SAVE_SCREEN: u8 = 0x02;
/// Restore Screen image previously returned by the client.
pub const CMD_RESTORE_SCREEN: u8 = 0x12;
pub const CMD_WRITE_ERROR_CODE: u8 = 0x21;
/// Roll — direction/top/bottom (SA21-9247).
pub const CMD_ROLL: u8 = 0x23;
/// Clear Format Table — drop field definitions, keep presentation (SA21-9247).
pub const CMD_CLEAR_FORMAT_TABLE: u8 = 0x50;
pub const CMD_READ_INPUT_FIELDS: u8 = 0x42;
pub const CMD_READ_MDT_FIELDS: u8 = 0x52;
/// Read MDT Fields Alternate (lib5250 / SA21-9247).
pub const CMD_READ_MDT_FIELDS_ALT: u8 = 0x82;
/// Read Screen Immediate — client returns EBCDIC presentation buffer.
pub const CMD_READ_SCREEN_IMMEDIATE: u8 = 0x62;
/// Read Immediate — client returns field data with AID 0 without waiting.
pub const CMD_READ_IMMEDIATE: u8 = 0x72;
/// Write Structured Field (IBM SA21-9247 / RFC 1205 §5).
pub const CMD_WRITE_STRUCTURED_FIELD: u8 = 0xF3;

/// Structured-field class: 5250 emulation (RFC 1205).
pub const SF_CLASS_5250: u8 = 0xD9;
/// Structured-field type: Query / Query Reply (RFC 1205).
pub const SF_TYPE_QUERY: u8 = 0x70;
/// Inbound AID for Write Structured Field (Query Reply).
pub const AID_WSF: u8 = 0x88;

pub const ORDER_SOH: u8 = 0x01;
pub const ORDER_SBA: u8 = 0x11;
pub const ORDER_SF: u8 = 0x1D;
pub const ORDER_IC: u8 = 0x13;
/// Move Cursor (5494 / enhanced 5250).
pub const ORDER_MC: u8 = 0x14;
pub const ORDER_RA: u8 = 0x02;

/// Screen attribute: green / normal (SA21-9247).
pub const ATTR_GREEN: u8 = 0x20;
/// Screen attribute: white / high intensity.
pub const ATTR_WHITE: u8 = 0x22;
/// Screen attribute: green reverse.
pub const ATTR_GREEN_REVERSE: u8 = 0x21;
/// Screen attribute: green underscore.
pub const ATTR_GREEN_UNDERSCORE: u8 = 0x24;
/// Screen attribute: non-display.
pub const ATTR_NON_DISPLAY: u8 = 0x27;
/// Screen attribute: red / blink (colour terminals).
pub const ATTR_RED: u8 = 0x28;
/// Screen attribute: blue.
pub const ATTR_BLUE: u8 = 0x3A;

/// WTD CC2: unlock keyboard and reset pending AID (bit 0x08).
pub const WTD_CC2_UNLOCK: u8 = 0x08;
/// WTD CC2 bit 1 (0x40): do not move cursor to IC on lock→unlock (RFC 1205 §5.2).
pub const WTD_CC2_LEAVE_CURSOR: u8 = 0x40;
/// WTD CC1: reset MDT flags in all fields (+ lock).
pub const WTD_CC1_RESET_ALL_MDT: u8 = 0x60;

// AID codes (common 5250; to be confirmed against a capture for milestone 3+)
pub const AID_ENTER: u8 = 0xF1;
pub const AID_ROLL_DOWN: u8 = 0xF4;
pub const AID_ROLL_UP: u8 = 0xF5;
pub const AID_HELP: u8 = 0xF3;
pub const AID_PRINT: u8 = 0xF6;
pub const AID_CLEAR: u8 = 0xBD;
pub const AID_F1: u8 = 0x31;
pub const AID_F2: u8 = 0x32;
pub const AID_F3: u8 = 0x33;
pub const AID_F4: u8 = 0x34;
pub const AID_F5: u8 = 0x35;
pub const AID_F6: u8 = 0x36;
pub const AID_F7: u8 = 0x37;
pub const AID_F8: u8 = 0x38;
pub const AID_F10: u8 = 0x3A;
pub const AID_F11: u8 = 0x3B;
pub const AID_F9: u8 = 0x39;
pub const AID_F12: u8 = 0x3C;
