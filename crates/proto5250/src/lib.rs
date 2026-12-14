//! TN5250 protocol primitives: Telnet negotiation, record framing, EBCDIC, data stream.
//!
//! Pure functions on byte slices — no networking, no database.

pub mod codes;
pub mod cp273_table;
pub mod cp37_table;
pub mod ebcdic;
pub mod environ;
pub mod ffw;
pub mod input;
pub mod query;
pub mod record;
pub mod stream;
pub mod telnet;
pub mod telnet_client;

pub use codes::*;
pub use ebcdic::{
    decode as ebcdic_decode, decode_cp, encode as ebcdic_encode, encode_cp, CodePage, EncodeResult,
};
pub use environ::{environ_var, parse_new_environ};
pub use ffw::{ffw_alpha_upper, ffw_bypass, ffw_numeric_only};
pub use input::{aid_name, parse_aid_response, AidResponse, FieldData, InputError};
pub use query::{build_query_reply, is_query_command};
pub use record::{hexdump, Record, RecordError};
pub use stream::{build_example_heading, DataStream};
pub use telnet::{escape_iacs, OptionState, TelnetEvent, TelnetParser};
pub use telnet_client::{ClientTelnetEvent, TelnetClient};
