//! TCP connection and Telnet negotiation on a background thread.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::Duration;

use proto5250::{ClientTelnetEvent, Record, TelnetClient, RECORD_TYPE_AFTERGLOW, RECORD_TYPE_GDS};
use tracing::{debug, info, warn};

#[derive(Debug, Clone)]
pub struct NetConfig {
    pub host: String,
    pub port: u16,
    pub afterglow: bool,
    pub terminal_type: String,
    pub device_name: Option<String>,
}

#[derive(Debug)]
pub enum NetEvent {
    Connecting,
    Connected,
    Negotiated,
    Record(Record),
    /// Logical Afterglow record (no Telnet escapes).
    Afterglow(Vec<u8>),
    Disconnected(String),
    Error(String),
}

#[derive(Debug)]
pub enum NetCommand {
    Send(Vec<u8>),
    Disconnect,
}

pub struct NetHandle {
    pub events: Receiver<NetEvent>,
    cmd_tx: Sender<NetCommand>,
}

impl NetHandle {
    pub fn spawn(cfg: NetConfig) -> Self {
        let (event_tx, events) = mpsc::sync_channel(128);
        let (cmd_tx, cmd_rx) = mpsc::channel();
        thread::spawn(move || net_thread(cfg, event_tx, cmd_rx));
        Self { events, cmd_tx }
    }

    pub fn send_bytes(&self, bytes: Vec<u8>) {
        let _ = self.cmd_tx.send(NetCommand::Send(bytes));
    }

    pub fn send_record(&self, record: &Record) {
        self.send_bytes(record.encode_wire());
    }

    pub fn disconnect(&self) {
        let _ = self.cmd_tx.send(NetCommand::Disconnect);
    }

    pub fn try_recv(&self) -> Result<NetEvent, TryRecvError> {
        self.events.try_recv()
    }
}

fn net_thread(cfg: NetConfig, events: mpsc::SyncSender<NetEvent>, cmds: Receiver<NetCommand>) {
    let _ = events.send(NetEvent::Connecting);
    let addr = format!("{}:{}", cfg.host, cfg.port);
    info!(%addr, "connecting");
    use std::net::ToSocketAddrs;
    let connect = || {
        let mut last = std::io::Error::other("no addresses found");
        for address in (cfg.host.as_str(), cfg.port).to_socket_addrs()? {
            match TcpStream::connect_timeout(&address, Duration::from_secs(10)) {
                Ok(stream) => return Ok(stream),
                Err(err) => last = err,
            }
        }
        Err(last)
    };
    let mut stream = match connect() {
        Ok(s) => s,
        Err(e) => {
            let _ = events.send(NetEvent::Error(format!("connect failed: {e}")));
            return;
        }
    };

    if let Err(e) = stream.set_read_timeout(Some(Duration::from_millis(50))) {
        let _ = events.send(NetEvent::Error(format!("set_read_timeout: {e}")));
        return;
    }
    if let Err(e) = stream.set_write_timeout(Some(Duration::from_secs(10))) {
        let _ = events.send(NetEvent::Error(format!("set_write_timeout: {e}")));
        return;
    }

    let _ = events.send(NetEvent::Connected);
    let mut telnet =
        TelnetClient::new(cfg.terminal_type, cfg.device_name).with_afterglow(cfg.afterglow);
    let mut record_buf = Vec::new();
    let mut buf = [0u8; 8192];

    loop {
        // Outbound commands.
        loop {
            match cmds.try_recv() {
                Ok(NetCommand::Send(bytes)) => {
                    debug!(bytes = bytes.len(), "tcp write");
                    if let Err(e) = stream.write_all(&bytes) {
                        let _ = events.send(NetEvent::Disconnected(format!("write: {e}")));
                        let _ = stream.shutdown(Shutdown::Both);
                        return;
                    }
                }
                Ok(NetCommand::Disconnect) => {
                    let _ = stream.shutdown(Shutdown::Both);
                    let _ = events.send(NetEvent::Disconnected("client disconnect".into()));
                    return;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    let _ = stream.shutdown(Shutdown::Both);
                    return;
                }
            }
        }

        match stream.read(&mut buf) {
            Ok(0) => {
                let _ = events.send(NetEvent::Disconnected("peer closed".into()));
                return;
            }
            Ok(n) => {
                debug!(bytes = n, "tcp read");
                for ev in telnet.feed(&buf[..n]) {
                    match ev {
                        ClientTelnetEvent::Reply(r) => {
                            if let Err(e) = stream.write_all(&r) {
                                let _ = events
                                    .send(NetEvent::Disconnected(format!("telnet reply: {e}")));
                                return;
                            }
                        }
                        ClientTelnetEvent::Data(d) => {
                            if record_buf.len() + d.len() > u16::MAX as usize {
                                let _ = events.send(NetEvent::Error("oversized record".into()));
                                return;
                            }
                            record_buf.extend_from_slice(&d);
                        }
                        ClientTelnetEvent::RecordEnd => {
                            match Record::peek_type(&record_buf) {
                                Some(RECORD_TYPE_AFTERGLOW) if !cfg.afterglow => {}
                                Some(RECORD_TYPE_AFTERGLOW) => {
                                    debug!(bytes = record_buf.len(), "inbound Afterglow record");
                                    if events
                                        .send(NetEvent::Afterglow(record_buf.clone()))
                                        .is_err()
                                    {
                                        return;
                                    }
                                }
                                Some(RECORD_TYPE_GDS) => match Record::parse(&record_buf) {
                                    Ok(rec) => {
                                        debug!(
                                            opcode = rec.opcode,
                                            bytes = rec.payload.len(),
                                            "inbound record"
                                        );
                                        if events.send(NetEvent::Record(rec)).is_err() {
                                            return;
                                        }
                                    }
                                    Err(err) => {
                                        warn!(error = %err, bytes = record_buf.len(), "bad record");
                                    }
                                },
                                other => {
                                    warn!(?other, bytes = record_buf.len(), "unknown record type");
                                }
                            }
                            record_buf.clear();
                        }
                        ClientTelnetEvent::Negotiated => {
                            info!("telnet negotiation complete");
                            let _ = events.send(NetEvent::Negotiated);
                        }
                    }
                }
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                // Idle; loop for commands.
            }
            Err(e) => {
                let _ = events.send(NetEvent::Disconnected(format!("read: {e}")));
                return;
            }
        }
    }
}
