//! Incremental Telnet option negotiation for TN5250 (RFC 854/855/856/885/1091/1572).

use crate::codes::{
    self, DO, DONT, ENV_IS, ENV_SEND, ENV_USERVAR, ENV_VALUE, ENV_VAR, IAC, OPT_BINARY, OPT_EOR,
    OPT_NEW_ENVIRON, OPT_SGA, OPT_TERMINAL_TYPE, SB, SE, TERM_IS, TERM_SEND, WILL, WONT,
};

/// Events emitted while feeding bytes into [`TelnetParser`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TelnetEvent {
    /// Raw application data (after IAC escaping), before EOR framing.
    Data(Vec<u8>),
    /// `IAC EOR` seen — end of a logical record in transparent mode.
    RecordEnd,
    TerminalType(String),
    /// Raw NEW-ENVIRON IS payload (for logging; not interpreted in the spike).
    NewEnviron(Vec<u8>),
    /// Bytes the server should write back immediately (option replies).
    Reply(Vec<u8>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Data,
    SawIac,
    SawWill,
    SawWont,
    SawDo,
    SawDont,
    SawSb,
    SbBody,
    SbSawIac,
}

/// Tracks which Telnet options are enabled in each direction.
#[derive(Debug, Default, Clone)]
pub struct OptionState {
    pub local_binary: bool,
    pub remote_binary: bool,
    pub local_eor: bool,
    pub remote_eor: bool,
    pub local_sga: bool,
    pub remote_sga: bool,
    pub terminal_type: Option<String>,
}

impl OptionState {
    /// True once terminal type is known and BINARY+EOR are enabled both ways.
    pub fn binary_eor_ready(&self) -> bool {
        self.terminal_type.is_some()
            && self.local_binary
            && self.remote_binary
            && self.local_eor
            && self.remote_eor
    }

    /// True once terminal type is known and BINARY+EOR are enabled both ways.
    pub fn negotiation_complete(&self) -> bool {
        self.binary_eor_ready()
    }
}

/// Incremental Telnet parser: feed arbitrary TCP chunks via [`TelnetParser::feed`].
#[derive(Debug)]
pub struct TelnetParser {
    state: State,
    sb_option: u8,
    sb_buf: Vec<u8>,
    pub options: OptionState,
    env_send_sent: bool,
    /// Server requested NEW-ENVIRON; wait for IS or WONT before first 5250.
    environ_requested: bool,
    /// NEW-ENVIRON finished (IS received) or declined (WONT) or never requested.
    pub environ_done: bool,
    sent_do_binary: bool,
    sent_will_binary: bool,
    sent_do_eor: bool,
    sent_will_eor: bool,
    sent_do_sga: bool,
    sent_will_sga: bool,
    post_term_sent: bool,
}

impl Default for TelnetParser {
    fn default() -> Self {
        Self::new()
    }
}

impl TelnetParser {
    pub fn new() -> Self {
        Self {
            state: State::Data,
            sb_option: 0,
            sb_buf: Vec::new(),
            options: OptionState::default(),
            env_send_sent: false,
            environ_requested: false,
            environ_done: true, // until we DO NEW-ENVIRON
            sent_do_binary: false,
            sent_will_binary: false,
            sent_do_eor: false,
            sent_will_eor: false,
            sent_do_sga: false,
            sent_will_sga: false,
            post_term_sent: false,
        }
    }

    /// Initial server greeting: `IAC DO TERMINAL-TYPE` (RFC 1205 / project spec).
    pub fn initial_negotiation() -> Vec<u8> {
        vec![IAC, DO, OPT_TERMINAL_TYPE]
    }

    /// Ready for first 5250: BINARY+EOR and NEW-ENVIRON settled (for Afterglow).
    pub fn ready_for_5250(&self) -> bool {
        self.options.binary_eor_ready() && self.environ_done
    }

    /// After the terminal type is known: enable EOR, BINARY, SGA, and NEW-ENVIRON.
    ///
    /// SGA is not listed in the spike draft but is required for transparent mode
    /// on many clients (RFC 4777); see `docs/protocol-notes.md`.
    /// NEW-ENVIRON is required so Afterglow clients can send AGVERSION/AGCAPS.
    pub fn post_terminal_type_negotiation(&mut self) -> Vec<u8> {
        self.post_term_sent = true;
        self.sent_do_eor = true;
        self.sent_will_eor = true;
        self.sent_do_binary = true;
        self.sent_will_binary = true;
        self.sent_do_sga = true;
        self.sent_will_sga = true;
        self.environ_requested = true;
        self.environ_done = false;
        // Optimistically mark local side enabled; remote confirms via WILL/DO.
        self.options.local_eor = true;
        self.options.local_binary = true;
        self.options.local_sga = true;
        vec![
            IAC,
            DO,
            OPT_EOR, //
            IAC,
            WILL,
            OPT_EOR, //
            IAC,
            DO,
            OPT_BINARY, //
            IAC,
            WILL,
            OPT_BINARY, //
            IAC,
            DO,
            OPT_SGA, //
            IAC,
            WILL,
            OPT_SGA, //
            IAC,
            DO,
            OPT_NEW_ENVIRON,
        ]
    }

    pub fn feed(&mut self, input: &[u8]) -> Vec<TelnetEvent> {
        let mut events = Vec::new();
        let mut data_buf = Vec::new();

        let flush_data = |data_buf: &mut Vec<u8>, events: &mut Vec<TelnetEvent>| {
            if !data_buf.is_empty() {
                events.push(TelnetEvent::Data(std::mem::take(data_buf)));
            }
        };

        for &b in input {
            match self.state {
                State::Data => {
                    if b == IAC {
                        self.state = State::SawIac;
                    } else {
                        data_buf.push(b);
                    }
                }
                State::SawIac => match b {
                    IAC => {
                        data_buf.push(IAC);
                        self.state = State::Data;
                    }
                    codes::EOR_CMD => {
                        flush_data(&mut data_buf, &mut events);
                        events.push(TelnetEvent::RecordEnd);
                        self.state = State::Data;
                    }
                    WILL => self.state = State::SawWill,
                    WONT => self.state = State::SawWont,
                    DO => self.state = State::SawDo,
                    DONT => self.state = State::SawDont,
                    SB => self.state = State::SawSb,
                    _ => self.state = State::Data,
                },
                State::SawWill => {
                    flush_data(&mut data_buf, &mut events);
                    if let Some(reply) = self.on_will(b) {
                        events.push(TelnetEvent::Reply(reply));
                    }
                    self.state = State::Data;
                }
                State::SawWont => {
                    flush_data(&mut data_buf, &mut events);
                    self.on_wont(b);
                    self.state = State::Data;
                }
                State::SawDo => {
                    flush_data(&mut data_buf, &mut events);
                    if let Some(reply) = self.on_do(b) {
                        events.push(TelnetEvent::Reply(reply));
                    }
                    self.state = State::Data;
                }
                State::SawDont => {
                    flush_data(&mut data_buf, &mut events);
                    self.on_dont(b);
                    self.state = State::Data;
                }
                State::SawSb => {
                    self.sb_option = b;
                    self.sb_buf.clear();
                    self.state = State::SbBody;
                }
                State::SbBody => {
                    if b == IAC {
                        self.state = State::SbSawIac;
                    } else {
                        // One extra byte marks an oversized frame until SE.
                        if self.sb_buf.len() <= 8192 {
                            self.sb_buf.push(b);
                        }
                    }
                }
                State::SbSawIac => {
                    if b == IAC {
                        // One extra byte marks an oversized frame until SE.
                        if self.sb_buf.len() <= 8192 {
                            self.sb_buf.push(IAC);
                        }
                        self.state = State::SbBody;
                    } else if b == SE {
                        flush_data(&mut data_buf, &mut events);
                        if self.sb_buf.len() <= 8192 {
                            self.finish_sb(&mut events);
                        }
                        self.state = State::Data;
                    } else {
                        // Unexpected byte after IAC inside SB; resync.
                        self.state = State::Data;
                    }
                }
            }
        }

        flush_data(&mut data_buf, &mut events);
        events
    }

    fn on_will(&mut self, opt: u8) -> Option<Vec<u8>> {
        match opt {
            OPT_TERMINAL_TYPE => Some(vec![IAC, SB, OPT_TERMINAL_TYPE, TERM_SEND, IAC, SE]),
            OPT_BINARY => {
                let already = self.options.remote_binary;
                self.options.remote_binary = true;
                if already || self.sent_do_binary {
                    None
                } else {
                    self.sent_do_binary = true;
                    Some(vec![IAC, DO, OPT_BINARY])
                }
            }
            OPT_EOR => {
                let already = self.options.remote_eor;
                self.options.remote_eor = true;
                if already || self.sent_do_eor {
                    None
                } else {
                    self.sent_do_eor = true;
                    Some(vec![IAC, DO, OPT_EOR])
                }
            }
            OPT_SGA => {
                let already = self.options.remote_sga;
                self.options.remote_sga = true;
                if already || self.sent_do_sga {
                    None
                } else {
                    self.sent_do_sga = true;
                    Some(vec![IAC, DO, OPT_SGA])
                }
            }
            OPT_NEW_ENVIRON => {
                if !self.env_send_sent {
                    self.env_send_sent = true;
                    Some(vec![IAC, SB, OPT_NEW_ENVIRON, ENV_SEND, IAC, SE])
                } else {
                    None
                }
            }
            _ => Some(vec![IAC, DONT, opt]),
        }
    }

    fn on_wont(&mut self, opt: u8) {
        match opt {
            OPT_BINARY => self.options.remote_binary = false,
            OPT_EOR => self.options.remote_eor = false,
            OPT_SGA => self.options.remote_sga = false,
            OPT_NEW_ENVIRON => {
                self.environ_done = true;
            }
            _ => {}
        }
    }

    fn on_do(&mut self, opt: u8) -> Option<Vec<u8>> {
        match opt {
            OPT_BINARY => {
                let already = self.options.local_binary;
                self.options.local_binary = true;
                if already || self.sent_will_binary {
                    None
                } else {
                    self.sent_will_binary = true;
                    Some(vec![IAC, WILL, OPT_BINARY])
                }
            }
            OPT_EOR => {
                let already = self.options.local_eor;
                self.options.local_eor = true;
                if already || self.sent_will_eor {
                    None
                } else {
                    self.sent_will_eor = true;
                    Some(vec![IAC, WILL, OPT_EOR])
                }
            }
            OPT_SGA => {
                let already = self.options.local_sga;
                self.options.local_sga = true;
                if already || self.sent_will_sga {
                    None
                } else {
                    self.sent_will_sga = true;
                    Some(vec![IAC, WILL, OPT_SGA])
                }
            }
            OPT_NEW_ENVIRON => {
                let mut reply = vec![IAC, WILL, OPT_NEW_ENVIRON];
                if !self.env_send_sent {
                    self.env_send_sent = true;
                    reply.extend([IAC, SB, OPT_NEW_ENVIRON, ENV_SEND, IAC, SE]);
                }
                Some(reply)
            }
            OPT_TERMINAL_TYPE => Some(vec![IAC, WONT, OPT_TERMINAL_TYPE]),
            _ => Some(vec![IAC, WONT, opt]),
        }
    }

    fn on_dont(&mut self, opt: u8) {
        match opt {
            OPT_BINARY => self.options.local_binary = false,
            OPT_EOR => self.options.local_eor = false,
            OPT_SGA => self.options.local_sga = false,
            _ => {}
        }
    }

    fn finish_sb(&mut self, events: &mut Vec<TelnetEvent>) {
        match self.sb_option {
            OPT_TERMINAL_TYPE => {
                if self.sb_buf.first() == Some(&TERM_IS) {
                    let name = String::from_utf8_lossy(&self.sb_buf[1..]).into_owned();
                    self.options.terminal_type = Some(name.clone());
                    events.push(TelnetEvent::TerminalType(name));
                }
            }
            OPT_NEW_ENVIRON => {
                if self.sb_buf.first() == Some(&ENV_IS) {
                    self.environ_done = true;
                    events.push(TelnetEvent::NewEnviron(self.sb_buf.clone()));
                }
                let _ = (ENV_VAR, ENV_VALUE, ENV_USERVAR);
            }
            _ => {}
        }
        self.sb_buf.clear();
    }
}

/// Escape `0xFF` bytes in a payload for Telnet transmission (`IAC IAC`).
pub fn escape_iacs(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    for &b in data {
        out.push(b);
        if b == IAC {
            out.push(IAC);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn iac_iac_is_single_ff() {
        let mut p = TelnetParser::new();
        let ev = p.feed(&[0x01, IAC, IAC, 0x02]);
        assert_eq!(ev, vec![TelnetEvent::Data(vec![0x01, 0xFF, 0x02])]);
    }

    #[test]
    fn fragmented_terminal_type() {
        let mut p = TelnetParser::new();
        let mut events = Vec::new();
        for chunk in [
            &[IAC][..],
            &[WILL, OPT_TERMINAL_TYPE][..],
            &[IAC, SB, OPT_TERMINAL_TYPE, TERM_IS][..],
            b"IBM-3179-2",
            &[IAC, SE][..],
        ] {
            events.extend(p.feed(chunk));
        }
        assert!(events
            .iter()
            .any(|e| matches!(e, TelnetEvent::TerminalType(t) if t == "IBM-3179-2")));
        assert!(events.iter().any(|e| matches!(e, TelnetEvent::Reply(_))));
    }

    #[test]
    fn record_end() {
        let mut p = TelnetParser::new();
        let ev = p.feed(&[0x12, IAC, codes::EOR_CMD, 0x34]);
        assert_eq!(
            ev,
            vec![
                TelnetEvent::Data(vec![0x12]),
                TelnetEvent::RecordEnd,
                TelnetEvent::Data(vec![0x34]),
            ]
        );
    }

    #[test]
    fn escape_doubles_ff() {
        assert_eq!(
            escape_iacs(&[0x01, 0xFF, 0x02]),
            vec![0x01, 0xFF, 0xFF, 0x02]
        );
    }

    #[test]
    fn unknown_option_refused() {
        let mut p = TelnetParser::new();
        let ev = p.feed(&[IAC, WILL, 0x63]);
        assert_eq!(ev, vec![TelnetEvent::Reply(vec![IAC, DONT, 0x63])]);
    }

    #[test]
    fn post_term_requests_new_environ_and_waits() {
        let mut server = TelnetParser::new();
        let mut client = crate::telnet_client::TelnetClient::new("IBM-3179-2", None);
        // Terminal type exchange
        let mut bytes = TelnetParser::initial_negotiation();
        for _ in 0..8 {
            let mut next = Vec::new();
            for ev in client.feed(&bytes) {
                if let crate::telnet_client::ClientTelnetEvent::Reply(r) = ev {
                    next.extend(r);
                }
            }
            bytes.clear();
            for ev in server.feed(&next) {
                match ev {
                    TelnetEvent::Reply(r) => bytes.extend(r),
                    TelnetEvent::TerminalType(_) => {
                        bytes.extend(server.post_terminal_type_negotiation());
                    }
                    _ => {}
                }
            }
            if server.ready_for_5250() {
                break;
            }
            if bytes.is_empty() {
                // drain client if server waiting on environ
                break;
            }
        }
        // Drive remaining NEW-ENVIRON
        for _ in 0..8 {
            if server.ready_for_5250() {
                break;
            }
            let mut next = Vec::new();
            for ev in client.feed(&bytes) {
                if let crate::telnet_client::ClientTelnetEvent::Reply(r) = ev {
                    next.extend(r);
                }
            }
            bytes.clear();
            for ev in server.feed(&next) {
                if let TelnetEvent::Reply(r) = ev {
                    bytes.extend(r);
                }
            }
            if bytes.is_empty() && !next.is_empty() {
                bytes = next;
            } else if bytes.is_empty() {
                break;
            }
        }
        assert!(
            server.ready_for_5250(),
            "environ_done={} binary={}",
            server.environ_done,
            server.options.binary_eor_ready()
        );
        assert!(server.environ_done);
    }

    #[test]
    fn post_term_then_will_does_not_loop() {
        let mut p = TelnetParser::new();
        let _ = p.post_terminal_type_negotiation();
        let ev = p.feed(&[IAC, WILL, OPT_EOR, IAC, WILL, OPT_BINARY]);
        assert!(ev.iter().all(|e| !matches!(e, TelnetEvent::Reply(_))));
        assert!(p.options.remote_eor);
        assert!(p.options.remote_binary);
    }

    proptest! {
        #[test]
        fn never_panics_on_arbitrary_bytes(data in prop::collection::vec(any::<u8>(), 0..256)) {
            let mut p = TelnetParser::new();
            let _ = p.feed(&data);
        }
    }
}
