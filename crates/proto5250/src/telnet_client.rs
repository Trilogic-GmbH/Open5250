//! Telnet option negotiation as a **TN5250 client** (responds to server).

use crate::codes::{
    self, DO, DONT, ENV_IS, ENV_SEND, IAC, OPT_BINARY, OPT_EOR, OPT_NEW_ENVIRON, OPT_SGA,
    OPT_TERMINAL_TYPE, SB, SE, TERM_IS, TERM_SEND, WILL, WONT,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientTelnetEvent {
    Data(Vec<u8>),
    RecordEnd,
    Reply(Vec<u8>),
    Negotiated,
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

#[derive(Debug)]
pub struct TelnetClient {
    state: State,
    sb_option: u8,
    sb_buf: Vec<u8>,
    afterglow: bool,
    terminal_type: String,
    pub local_binary: bool,
    pub remote_binary: bool,
    pub local_eor: bool,
    pub remote_eor: bool,
    pub local_sga: bool,
    pub remote_sga: bool,
    terminal_acked: bool,
    announced: bool,
    device_name: Option<String>,
}

impl TelnetClient {
    pub fn new(terminal_type: impl Into<String>, device_name: Option<String>) -> Self {
        Self {
            state: State::Data,
            sb_option: 0,
            sb_buf: Vec::new(),
            afterglow: false,
            terminal_type: terminal_type.into(),
            local_binary: false,
            remote_binary: false,
            local_eor: false,
            remote_eor: false,
            local_sga: false,
            remote_sga: false,
            terminal_acked: false,
            announced: false,
            device_name,
        }
    }

    pub fn negotiation_complete(&self) -> bool {
        self.terminal_acked
            && self.local_binary
            && self.remote_binary
            && self.local_eor
            && self.remote_eor
    }

    pub fn feed(&mut self, input: &[u8]) -> Vec<ClientTelnetEvent> {
        let mut events = Vec::new();
        let mut data_buf = Vec::new();
        let flush = |data_buf: &mut Vec<u8>, events: &mut Vec<ClientTelnetEvent>| {
            if !data_buf.is_empty() {
                events.push(ClientTelnetEvent::Data(std::mem::take(data_buf)));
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
                        flush(&mut data_buf, &mut events);
                        events.push(ClientTelnetEvent::RecordEnd);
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
                    flush(&mut data_buf, &mut events);
                    if let Some(r) = self.on_will(b) {
                        events.push(ClientTelnetEvent::Reply(r));
                    }
                    self.state = State::Data;
                }
                State::SawWont => {
                    flush(&mut data_buf, &mut events);
                    self.on_wont(b);
                    self.state = State::Data;
                }
                State::SawDo => {
                    flush(&mut data_buf, &mut events);
                    if let Some(r) = self.on_do(b) {
                        events.push(ClientTelnetEvent::Reply(r));
                    }
                    self.state = State::Data;
                }
                State::SawDont => {
                    flush(&mut data_buf, &mut events);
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
                        flush(&mut data_buf, &mut events);
                        if let Some(r) = self.finish_sb() {
                            events.push(ClientTelnetEvent::Reply(r));
                        }
                        self.state = State::Data;
                    } else {
                        self.state = State::Data;
                    }
                }
            }
        }
        flush(&mut data_buf, &mut events);
        if self.negotiation_complete() && !self.announced {
            self.announced = true;
            events.push(ClientTelnetEvent::Negotiated);
        }
        events
    }

    fn on_will(&mut self, opt: u8) -> Option<Vec<u8>> {
        match opt {
            OPT_BINARY => {
                if self.remote_binary {
                    return None;
                }
                self.remote_binary = true;
                Some(vec![IAC, DO, OPT_BINARY])
            }
            OPT_EOR => {
                if self.remote_eor {
                    return None;
                }
                self.remote_eor = true;
                Some(vec![IAC, DO, OPT_EOR])
            }
            OPT_SGA => {
                if self.remote_sga {
                    return None;
                }
                self.remote_sga = true;
                Some(vec![IAC, DO, OPT_SGA])
            }
            _ => Some(vec![IAC, DONT, opt]),
        }
    }

    fn on_wont(&mut self, opt: u8) {
        match opt {
            OPT_BINARY => self.remote_binary = false,
            OPT_EOR => self.remote_eor = false,
            OPT_SGA => self.remote_sga = false,
            _ => {}
        }
    }

    fn on_do(&mut self, opt: u8) -> Option<Vec<u8>> {
        match opt {
            OPT_TERMINAL_TYPE => Some(vec![IAC, WILL, OPT_TERMINAL_TYPE]),
            OPT_BINARY => {
                if self.local_binary {
                    return None;
                }
                self.local_binary = true;
                Some(vec![IAC, WILL, OPT_BINARY])
            }
            OPT_EOR => {
                if self.local_eor {
                    return None;
                }
                self.local_eor = true;
                Some(vec![IAC, WILL, OPT_EOR])
            }
            OPT_SGA => {
                if self.local_sga {
                    return None;
                }
                self.local_sga = true;
                Some(vec![IAC, WILL, OPT_SGA])
            }
            OPT_NEW_ENVIRON => Some(vec![IAC, WILL, OPT_NEW_ENVIRON]),
            _ => Some(vec![IAC, WONT, opt]),
        }
    }

    fn on_dont(&mut self, opt: u8) {
        match opt {
            OPT_BINARY => self.local_binary = false,
            OPT_EOR => self.local_eor = false,
            OPT_SGA => self.local_sga = false,
            _ => {}
        }
    }

    pub fn with_afterglow(mut self, enabled: bool) -> Self {
        self.afterglow = enabled;
        self
    }

    fn finish_sb(&mut self) -> Option<Vec<u8>> {
        if self.sb_buf.len() > 8192 {
            return None;
        }
        match self.sb_option {
            OPT_TERMINAL_TYPE if self.sb_buf.first() == Some(&TERM_SEND) => {
                self.terminal_acked = true;
                let mut reply = vec![IAC, SB, OPT_TERMINAL_TYPE, TERM_IS];
                reply.extend(self.terminal_type.as_bytes());
                reply.extend([IAC, SE]);
                Some(reply)
            }
            OPT_NEW_ENVIRON if self.sb_buf.first() == Some(&ENV_SEND) => {
                let mut reply = vec![IAC, SB, OPT_NEW_ENVIRON, ENV_IS];
                if self.afterglow {
                    // Afterglow announcement (spec §3.1)
                    reply.push(0x03); // USERVAR
                    reply.extend(b"AGVERSION");
                    reply.push(0x01); // VALUE
                    reply.extend(b"1");
                    reply.push(0x03);
                    reply.extend(b"AGCAPS");
                    reply.push(0x01);
                    reply.extend(b"docs,refs,panel");
                }
                if let Some(name) = &self.device_name {
                    reply.push(0x03); // USERVAR
                    reply.extend(b"DEVNAME");
                    reply.push(0x01); // VALUE
                    reply.extend(name.as_bytes());
                }
                reply.extend([IAC, SE]);
                Some(reply)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn afterglow_requires_opt_in() {
        for enabled in [false, true] {
            let mut c = TelnetClient::new("IBM-3179-2", Some("ABC".into())).with_afterglow(enabled);
            let frames = c.feed(&[IAC, SB, OPT_NEW_ENVIRON, ENV_SEND, IAC, SE]);
            let reply = frames
                .iter()
                .find_map(|e| {
                    if let ClientTelnetEvent::Reply(buf) = e {
                        Some(buf)
                    } else {
                        None
                    }
                })
                .unwrap();
            assert!(reply.windows(7).any(|s| s == b"DEVNAME"));
            assert_eq!(reply.windows(9).any(|s| s == b"AGVERSION"), enabled);
        }
    }

    #[test]
    fn oversized_subnegotiation_is_discarded() {
        let mut c = TelnetClient::new("IBM-3179-2", None);
        c.feed(&[IAC, SB, OPT_NEW_ENVIRON, ENV_SEND]);
        c.feed(&[0; 65536]);
        assert!(c.sb_buf.len() <= 8193);
        assert!(c.feed(&[IAC, SE]).is_empty());
        assert!(!c
            .feed(&[IAC, SB, OPT_NEW_ENVIRON, ENV_SEND, IAC, SE])
            .is_empty());
    }

    #[test]
    fn responds_to_terminal_type() {
        let mut c = TelnetClient::new("IBM-3179-2", None);
        let ev = c.feed(&[IAC, DO, OPT_TERMINAL_TYPE]);
        assert!(ev.iter().any(
            |e| matches!(e, ClientTelnetEvent::Reply(r) if r == &[IAC, WILL, OPT_TERMINAL_TYPE])
        ));
        let ev = c.feed(&[IAC, SB, OPT_TERMINAL_TYPE, TERM_SEND, IAC, SE]);
        assert!(ev.iter().any(|e| matches!(e, ClientTelnetEvent::Reply(r) if r.windows(5).any(|w| w == [IAC, SB, OPT_TERMINAL_TYPE, TERM_IS, b'I']))));
        assert!(c.terminal_acked);
    }
}
